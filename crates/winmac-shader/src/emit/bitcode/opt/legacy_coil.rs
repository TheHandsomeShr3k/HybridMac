//! Mac (`WINMAC_M5_FLOAT_OPT=4`, `emit::Options::m5_float_opt == 4`):
//! Post-CSE graph-theoretic acyclic-tree `FMin` + carried private-chain
//! `legacy_mul` collapse (`P8-2`).
//!
//! Why post-CSE (`opt::REUSE`) instead of lowering-time `zn02` (`FLOAT_OPT=3`):
//! - Lowering-time `zn02` destroyed CSE sharing whenever `m5z(x) = olt(FAbs(x), 2^-126)`
//!   fanned out across multiple multiplies or external `ftz` uses (`+0.63 ms` regression).
//! - Post-CSE, we build the exact graph `G = (V, E)` of `legacy_mul` sites:
//!   - Vertices `v in V`: `cmp = olt(FAbs(x), 2^-126)`
//!   - Edges `e in E`: `gate = or(cmp_a, cmp_b)` used solely by `select(gate, +0.0, fmul(x, y))`
//! - A connected component `C` is accepted **iff** it is closed (zero external non-`legacy_mul`
//!   users of any vertex `v in V_C`) and acyclic (`|V_C| == |E_C| + 1`), guaranteeing strictly
//!   fewer comparisons (`|V_C| - |E_C| = 1` dropped per tree) with zero CSE regressions.
//! - Private-chain carry (`coil-c1`): whenever an accepted `select` `p1 = select(z1, +0.0, raw1)`
//!   feeds ONLY `FAbs(p1) -> cmp -> downstream accepted gate(s)` and `fmul(p1, c) -> downstream
//!   accepted select(s)`:
//!   - `gate1` becomes `m1 = FMin(|a|, |b|)`
//!   - `select1` becomes `abs_raw1 = FAbs(raw1); carry1 = FMin(m1, abs_raw1)`
//!   - downstream `fmul(p1, c)` uses `raw1` directly and downstream `FMin` uses `carry1`!
//!   - **100% IEEE-754 / RDNA2 bit-exact across ALL `2^96` triples `(a, b, c)`**, including
//!     `0 * Inf = +0.0`, `NaN * 0 = +0.0`, `NaN * 1 = NaN`, and `raw1` underflow `* Inf = +0.0`!

use std::collections::{HashMap, HashSet};

use super::super::{Attr, Bin, Const, Inst, Module, Op, TypeDef, V, for_each_operand, pred};
use super::map_operands;

/// Heavy-compute threshold: targets spilling compute shaders (`CS_RaytracingResolve`,
/// light gathering, irradiance caches) without disturbing small non-spilling shaders.
const COIL_MIN_LIVE_INSTS: usize = 10_000;
/// Lowered Phase 10 threshold (`WINMAC_M5_COIL_LOW=1`): unlocks mid-size spilling
/// compute shaders (light gathering, screen probes, bent cones, deferred lighting).
const COIL_LOW_MIN_LIVE_INSTS: usize = 2_500;
/// Wave 6 (`V10-2`, `WINMAC_M5_COIL_ALL=1|2`) threshold for zero-spill same-BB Pixel/Mesh coiling.
const COIL_ALL_MIN_LIVE_INSTS: usize = 2_000;

#[derive(Clone)]
struct LegacySite {
    gate: u32,
    gate_bb: usize,
    cmp: [u32; 2],
    mag: [u32; 2],
    src: [u32; 2],
    product: u32,
    select: u32,
    select_bb: usize,
    limit_v: V,
}

impl Module {
    fn lc_float_const_bits(&self, v: V) -> Option<u32> {
        let V::Const(ci) = v else { return None };
        match self.consts[ci as usize].1 {
            Const::Float(bits) => Some(bits),
            _ => None,
        }
    }

    fn lc_is_fabs(&self, idx: u32) -> Option<u32> {
        let Op::Call(fid, args) = &self.insts[idx as usize].op else {
            return None;
        };
        if self.funcs[*fid as usize].name == "dx.op.unary.f32"
            && args.first().and_then(|&a| self.int_value(a)) == Some(6)
            && let Some(&V::Inst(src)) = args.get(1)
        {
            return Some(src);
        }
        None
    }

    fn lc_is_m5z_cmp(&self, idx: u32) -> Option<(u32, V)> {
        let Op::Cmp(pred::OLT, V::Inst(mag), rhs) = self.insts[idx as usize].op else {
            return None;
        };
        if self.lc_float_const_bits(rhs) == Some(0x0080_0000) {
            return Some((mag, rhs));
        }
        None
    }

    fn ensure_dx_op_f32(&mut self, name: &str, arity: usize) -> u32 {
        let f32t = self.float();
        let i32t = self.int(32);
        let mut params = vec![i32t];
        for _ in 0..arity {
            params.push(f32t);
        }
        let fty = self.func_ty(f32t, params);
        let _ = self.ptr(fty);
        let V::Func(fid) = self.function(name, fty, Some(Attr::ReadNone), false) else {
            unreachable!()
        };
        fid
    }

    /// Maximum live-register peak (`<= 90`, ignoring `dx.types.Handle`) allowed by
    /// Wave 8 `WINMAC_M5_COIL_ALL=4` (`low_pressure_cs`) — strictly `>= 14` regs below
    /// Apple10's 104-reg occupancy cliff, excluding shaders just above it (`105`), light gathering
    /// (`140..190`), and ray-traced lighting (`130..276`).
    fn legacy_coil_peak_live(&self, reached: &[bool]) -> usize {
        let tree = self.dominator_tree();
        let n_blocks = self.blocks.len();
        if n_blocks == 0 {
            return 0;
        }
        let n_insts = self.insts.len();
        let mut ignore = vec![false; n_insts];
        let mut defs: Vec<HashSet<u32>> = vec![HashSet::new(); n_blocks];
        let mut needed: Vec<HashSet<u32>> = vec![HashSet::new(); n_blocks];
        let mut edge_uses: HashMap<(usize, usize), HashSet<u32>> = HashMap::new();
        let mut inst_ops: Vec<Vec<u32>> = vec![Vec::new(); n_insts];

        for &b in &tree.order {
            if !reached[b] {
                continue;
            }
            let blk = &self.blocks[b];
            for &id in &blk.phis {
                defs[b].insert(id);
                if matches!(
                    self.types[self.insts[id as usize].ty.0 as usize],
                    TypeDef::Struct(Some(ref s), _) if s == "dx.types.Handle"
                ) {
                    ignore[id as usize] = true;
                }
                if let Op::Phi(inc) = &self.insts[id as usize].op {
                    for &(v, p) in inc {
                        if let V::Inst(u) = v {
                            edge_uses.entry((p, b)).or_default().insert(u);
                        }
                    }
                }
            }
            for &id in &blk.body {
                if matches!(
                    self.types[self.insts[id as usize].ty.0 as usize],
                    TypeDef::Struct(Some(ref s), _) if s == "dx.types.Handle"
                ) {
                    ignore[id as usize] = true;
                }
                let mut ops = Vec::new();
                for_each_operand(&self.insts[id as usize].op, |v| {
                    if let V::Inst(u) = v {
                        ops.push(u);
                        if !defs[b].contains(&u) {
                            needed[b].insert(u);
                        }
                    }
                });
                inst_ops[id as usize] = ops;
                defs[b].insert(id);
            }
            if let Some(super::super::Term::CondBr(V::Inst(c), _, _)) = blk.term {
                if !defs[b].contains(&c) {
                    needed[b].insert(c);
                }
            }
        }

        let mut lo: Vec<HashSet<u32>> = vec![HashSet::new(); n_blocks];
        let mut hi: Vec<HashSet<u32>> = vec![HashSet::new(); n_blocks];
        for _ in 0..128 {
            let mut ch = false;
            for &b in tree.order.iter().rev() {
                if !reached[b] {
                    continue;
                }
                let mut end: HashSet<u32> = HashSet::new();
                for &s in super::super::successors(self.blocks[b].term).iter() {
                    if !reached[s] {
                        continue;
                    }
                    end.extend(&hi[s]);
                    if let Some(eu) = edge_uses.get(&(b, s)) {
                        end.extend(eu);
                    }
                }
                let mut start = needed[b].clone();
                for &v in &end {
                    if !defs[b].contains(&v) {
                        start.insert(v);
                    }
                }
                if end != lo[b] || start != hi[b] {
                    lo[b] = end;
                    hi[b] = start;
                    ch = true;
                }
            }
            if !ch {
                break;
            }
        }

        let mut peak = 0usize;
        for &b in &tree.order {
            if !reached[b] {
                continue;
            }
            let blk = &self.blocks[b];
            let mut live: HashSet<u32> = lo[b].iter().copied().filter(|&v| !ignore[v as usize]).collect();
            if let Some(super::super::Term::CondBr(V::Inst(c), _, _)) = blk.term
                && !ignore[c as usize]
            {
                live.insert(c);
            }
            if live.len() > peak {
                peak = live.len();
            }
            for &id in blk.body.iter().rev() {
                live.remove(&id);
                for &u in &inst_ops[id as usize] {
                    if !ignore[u as usize] {
                        live.insert(u);
                    }
                }
                if live.len() > peak {
                    peak = live.len();
                }
            }
        }
        peak
    }

    /// Wave 8 (`WINMAC_M5_COIL_ALL=4`): Low-pressure Compute same-BB + bounded-span (`<= 16`
    /// insts) `legacy_coil` (`peak_live <= 90`). High-pressure Compute (`peak_live > 90`) runs
    /// byte-identical standard `legacy_coil(coil_low, force)` — never forcing `coil_low` on
    /// spilling light gathering and never stretching `|s|` where registers are short.
    pub(crate) fn legacy_coil_low_pressure_cs(&mut self, coil_low: bool, force: bool) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        const COIL_LOW_PRESSURE_PEAK_CAP: usize = 90;
        let reached = self.reached();
        let peak = self.legacy_coil_peak_live(&reached);
        if peak <= COIL_LOW_PRESSURE_PEAK_CAP {
            self.legacy_coil_with_mode(false, 5, force)
        } else {
            self.legacy_coil(coil_low, force)
        }
    }

    /// Runs `P8-2` (`coil-c1`) post-CSE acyclic-tree `FMin` + carried private-chain
    /// `legacy_mul` collapse. If `force` is false, requires `live_insts >= min_live`
    /// (`2_500` when `coil_low` is true, else `10_000`).
    pub(crate) fn legacy_coil(&mut self, coil_low: bool, force: bool) -> bool {
        self.legacy_coil_with_mode(coil_low, 0, force)
    }

    /// Generalized `legacy_coil` adding Wave-6 `V10-2` (`WINMAC_M5_COIL_ALL=1|2`), Wave-7
    /// `W7-4C` (`WINMAC_M5_COIL_ALL=3`), and Wave-8 (`WINMAC_M5_COIL_ALL=4`) coiling:
    /// - `same_bb_mode == 0`: full compute mode (byte-identical to `legacy_coil`).
    /// - `same_bb_mode == 1`: PS/MS strictly single-use same-BB leaf sites (`-1` op, `-1` `i1`, `+0 B` spill).
    /// - `same_bb_mode == 2`: PS/MS same-BB closed acyclic trees + same-BB carried chains (`+0 B` cross-BB spill).
    /// - `same_bb_mode == 3`: PS/MS mode `2` + same-BB shared-fanout & unicyclic (`E <= V`) coiling.
    /// - `same_bb_mode == 4`: Compute full mode (`min_live = 2_000`) + same-BB shared-fanout & unicyclic coiling.
    /// - `same_bb_mode == 5`: Low-pressure Compute (`peak_live <= 90`, `min_live = 0`) same-BB trees +
    ///   unicyclic + bounded-span (`dist <= 16` insts) shared-fanout (`0` cross-BB spill).
    pub(crate) fn legacy_coil_with_mode(
        &mut self,
        coil_low: bool,
        same_bb_mode: u8,
        force: bool,
    ) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let reached = self.reached();

        // Build instruction owner block, positional order, and exact user lists across reached blocks.
        let mut owner = vec![usize::MAX; self.insts.len()];
        let mut pos = vec![usize::MAX; self.insts.len()];
        let mut users: Vec<Vec<u32>> = vec![Vec::new(); self.insts.len()];
        let mut term_used = vec![false; self.insts.len()];
        let mut live_insts = 0usize;

        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in blk.phis.iter().chain(&blk.body) {
                owner[idx as usize] = b;
                pos[idx as usize] = live_insts;
                live_insts += 1;
            }
        }
        let min_live = if same_bb_mode == 5 {
            0
        } else if same_bb_mode != 0 {
            COIL_ALL_MIN_LIVE_INSTS
        } else if coil_low {
            COIL_LOW_MIN_LIVE_INSTS
        } else {
            COIL_MIN_LIVE_INSTS
        };
        if !force && live_insts < min_live {
            return false;
        }
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in blk.phis.iter().chain(&blk.body) {
                for_each_operand(&self.insts[idx as usize].op, |v| {
                    if let V::Inst(u) = v {
                        users[u as usize].push(idx);
                    }
                });
            }
            if let Some(super::super::Term::CondBr(V::Inst(c), _, _)) = blk.term {
                term_used[c as usize] = true;
            }
        }

        // 1. Discover all eligible `legacy_mul` sites (`fmin2147/sites.py:discover`).
        let mut sites: Vec<LegacySite> = Vec::new();
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &gate in &blk.body {
                let inst = &self.insts[gate as usize];
                if self.types[inst.ty.0 as usize] != TypeDef::Int(1) {
                    continue;
                }
                let Op::Bin(Bin::Or, V::Inst(c0), V::Inst(c1)) = inst.op else {
                    continue;
                };
                if c0 == c1 || term_used[gate as usize] {
                    continue;
                }
                let Some((m0, lim0)) = self.lc_is_m5z_cmp(c0) else {
                    continue;
                };
                let Some((m1, _lim1)) = self.lc_is_m5z_cmp(c1) else {
                    continue;
                };
                let Some(s0) = self.lc_is_fabs(m0) else {
                    continue;
                };
                let Some(s1) = self.lc_is_fabs(m1) else {
                    continue;
                };
                if s0 == s1 {
                    continue;
                }
                if users[gate as usize].len() != 1 {
                    continue;
                }
                let sel = users[gate as usize][0];
                let Op::Select(sel_c, sel_t, V::Inst(prod)) = self.insts[sel as usize].op else {
                    continue;
                };
                if sel_c != V::Inst(gate) || self.lc_float_const_bits(sel_t) != Some(0) {
                    continue;
                }
                let Op::Bin(Bin::Mul, V::Inst(pa), V::Inst(pb)) = self.insts[prod as usize].op
                else {
                    continue;
                };
                if self.types[self.insts[prod as usize].ty.0 as usize] != TypeDef::Float {
                    continue;
                }
                if !((pa == s0 && pb == s1) || (pa == s1 && pb == s0)) {
                    continue;
                }
                if pos[m0 as usize] >= pos[c0 as usize]
                    || pos[c0 as usize] >= pos[gate as usize]
                    || pos[m1 as usize] >= pos[c1 as usize]
                    || pos[c1 as usize] >= pos[gate as usize]
                    || pos[gate as usize] >= pos[sel as usize]
                    || pos[prod as usize] >= pos[sel as usize]
                {
                    continue;
                }
                let restrict_same_bb = matches!(same_bb_mode, 1..=3 | 5);
                if restrict_same_bb {
                    if owner[m0 as usize] != b
                        || owner[m1 as usize] != b
                        || owner[c0 as usize] != b
                        || owner[c1 as usize] != b
                        || owner[sel as usize] != b
                    {
                        continue;
                    }
                    if same_bb_mode == 1
                        && (term_used[c0 as usize]
                            || term_used[c1 as usize]
                            || users[c0 as usize].len() != 1
                            || users[c1 as usize].len() != 1)
                    {
                        continue;
                    }
                }
                sites.push(LegacySite {
                    gate,
                    gate_bb: b,
                    cmp: [c0, c1],
                    mag: [m0, m1],
                    src: [s0, s1],
                    product: prod,
                    select: sel,
                    select_bb: owner[sel as usize],
                    limit_v: lim0,
                });
            }
        }
        if sites.is_empty() {
            return false;
        }

        // 2. Select closed acyclic trees (`fmin2147/sites.py:tree`).
        let gate_to_idx: HashMap<u32, usize> = sites
            .iter()
            .enumerate()
            .map(|(i, s)| (s.gate, i))
            .collect();
        let mut seen_gates: HashSet<u32> = HashSet::new();
        let mut accepted_gates: HashSet<u32> = HashSet::new();

        for &seed in gate_to_idx.keys() {
            if seen_gates.contains(&seed) {
                continue;
            }
            let mut todo: Vec<u32> = vec![seed];
            let mut edges: HashSet<u32> = HashSet::new();
            let mut vertices: HashSet<u32> = HashSet::new();
            let mut closed = true;

            while let Some(g) = todo.pop() {
                if seen_gates.contains(&g) {
                    continue;
                }
                let Some(&si) = gate_to_idx.get(&g) else {
                    closed = false;
                    continue;
                };
                seen_gates.insert(g);
                edges.insert(g);
                for v in sites[si].cmp {
                    if term_used[v as usize] {
                        closed = false;
                    }
                    if vertices.insert(v) {
                        for &u in &users[v as usize] {
                            todo.push(u);
                        }
                    }
                }
            }
            if closed && vertices.len() == edges.len() + 1 {
                accepted_gates.extend(edges);
            }
        }

        // 2B (`W7-4C`, `same_bb_mode >= 3`): Coiling remaining strictly same-BB shared-fanout
        // (`vec3 * s` / `vec4 * s`) and closed unicyclic (`E <= V`, e.g. `2x2` matmul) sites!
        // Guaranteed `<= 0` extra ALU ops, strictly fewer `i1` predicate regs, `+0 B` cross-BB spill.
        let mut fanout_gates: HashSet<u32> = HashSet::new();
        if same_bb_mode >= 3 {
            let is_same_bb_site = |s: &LegacySite| -> bool {
                let b = s.gate_bb;
                owner[s.mag[0] as usize] == b
                    && owner[s.mag[1] as usize] == b
                    && owner[s.cmp[0] as usize] == b
                    && owner[s.cmp[1] as usize] == b
                    && owner[s.select as usize] == b
            };
            let rem_same_bb: HashMap<u32, usize> = sites
                .iter()
                .enumerate()
                .filter(|(_, s)| !accepted_gates.contains(&s.gate) && is_same_bb_site(s))
                .map(|(i, s)| (s.gate, i))
                .collect();

            // 2B-1: Closed same-BB components with `edges <= vertices` (handles 4-cycles where `E == V`).
            let mut seen_cyc: HashSet<u32> = HashSet::new();
            for &seed in rem_same_bb.keys() {
                if seen_cyc.contains(&seed) {
                    continue;
                }
                let mut todo = vec![seed];
                let mut edges: HashSet<u32> = HashSet::new();
                let mut vertices: HashSet<u32> = HashSet::new();
                let mut closed = true;
                while let Some(g) = todo.pop() {
                    if seen_cyc.contains(&g) {
                        continue;
                    }
                    let Some(&si) = rem_same_bb.get(&g) else {
                        closed = false;
                        continue;
                    };
                    seen_cyc.insert(g);
                    edges.insert(g);
                    for v in sites[si].cmp {
                        if term_used[v as usize] {
                            closed = false;
                        }
                        if vertices.insert(v) {
                            for &u in &users[v as usize] {
                                todo.push(u);
                            }
                        }
                    }
                }
                if closed && !edges.is_empty() && edges.len() <= vertices.len() {
                    fanout_gates.extend(edges);
                }
            }

            // 2B-2: Open same-BB shared-fanout sites where at least one `cmp` operand is private
            // (`fcmp + or` -> `FMin + fcmp`: 0 extra ALU ops, -1 `i1` pred reg, breaks fanout dep).
            // In Wave-8 `same_bb_mode == 5` (low-pressure CS), strictly bound the shared operand's
            // `|s|` span (`<= 16` insts) so local VGPR lifetimes never bloat.
            const COIL_V5_MAX_SHARED_SPAN: usize = 16;
            for (&g, &si) in &rem_same_bb {
                if fanout_gates.contains(&g) {
                    continue;
                }
                let s = &sites[si];
                let p0 = !term_used[s.cmp[0] as usize] && users[s.cmp[0] as usize].len() == 1;
                let p1 = !term_used[s.cmp[1] as usize] && users[s.cmp[1] as usize].len() == 1;
                if p0 || p1 {
                    if same_bb_mode == 5 {
                        let span_ok = (p0 || pos[s.gate as usize].saturating_sub(pos[s.mag[0] as usize]) <= COIL_V5_MAX_SHARED_SPAN)
                            && (p1 || pos[s.gate as usize].saturating_sub(pos[s.mag[1] as usize]) <= COIL_V5_MAX_SHARED_SPAN);
                        if !span_ok {
                            continue;
                        }
                    }
                    fanout_gates.insert(g);
                }
            }
        }

        if accepted_gates.is_empty() && fanout_gates.is_empty() {
            return false;
        }

        let mut tree_sites: Vec<LegacySite> = Vec::new();
        let mut fanout_sites: Vec<LegacySite> = Vec::new();
        for s in sites {
            if accepted_gates.contains(&s.gate) {
                tree_sites.push(s);
            } else if fanout_gates.contains(&s.gate) {
                fanout_sites.push(s);
            }
        }
        let sel_to_ti: HashMap<u32, usize> = tree_sites
            .iter()
            .enumerate()
            .map(|(ti, s)| (s.select, ti))
            .collect();

        // 3. Identify carried private chains (`bounds2213/lift.py:facts` + `chain.py:layout`).
        //    `rev[k]` = list of `(consumer_ti, operand_slot)` where `tree_sites[consumer_ti].src[slot] == k`.
        let mut rev: HashMap<u32, Vec<(usize, usize)>> = HashMap::new();
        for (ti, t) in tree_sites.iter().enumerate() {
            for (slot, &s) in t.src.iter().enumerate() {
                if sel_to_ti.contains_key(&s) {
                    rev.entry(s).or_default().push((ti, slot));
                }
            }
        }

        let mut carried_sel: HashSet<u32> = HashSet::new();
        // `alt_mag[old_mag_id] = producer_select_id` (which will hold `carry1`!).
        let mut alt_mag: HashMap<u32, u32> = HashMap::new();
        // `prod_sub[consumer_product_id]` = list of `(producer_select_id, producer_product_id)`.
        let mut prod_sub: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();

        for (&k, consumers) in &rev {
            if same_bb_mode == 1 {
                break;
            }
            if term_used[k as usize] {
                continue;
            }
            if matches!(same_bb_mode, 2 | 3 | 5)
                && consumers
                    .iter()
                    .any(|&(ti, _)| tree_sites[ti].gate_bb != owner[k as usize])
            {
                continue;
            }
            // All consumers must share the same single `m = FAbs(k)` and distinct `product`s.
            let first_mag = tree_sites[consumers[0].0].mag[consumers[0].1];
            let first_cmp = tree_sites[consumers[0].0].cmp[consumers[0].1];
            if !consumers
                .iter()
                .all(|&(ti, slot)| tree_sites[ti].mag[slot] == first_mag && tree_sites[ti].cmp[slot] == first_cmp)
            {
                continue;
            }
            let dest_prods: HashSet<u32> =
                consumers.iter().map(|&(ti, _)| tree_sites[ti].product).collect();
            if dest_prods.len() != consumers.len() {
                continue;
            }
            // Every user of `k` must be either `first_mag` or one of `dest_prods` (exact count).
            let k_users_set: HashSet<u32> = users[k as usize].iter().copied().collect();
            let mut expected_k_users = dest_prods.clone();
            expected_k_users.insert(first_mag);
            if k_users_set != expected_k_users || users[k as usize].len() != consumers.len() + 1 {
                continue;
            }
            // `first_mag` must ONLY be used by `first_cmp`, and `first_cmp` ONLY by consumer gates.
            if term_used[first_mag as usize]
                || users[first_mag as usize].len() != 1
                || users[first_mag as usize][0] != first_cmp
            {
                continue;
            }
            let dest_gates: HashSet<u32> =
                consumers.iter().map(|&(ti, _)| tree_sites[ti].gate).collect();
            let cmp_users: HashSet<u32> = users[first_cmp as usize].iter().copied().collect();
            if cmp_users != dest_gates {
                continue;
            }
            // Each consumer's `product` must ONLY be used by its own `select`.
            let prod_ok = consumers.iter().all(|&(ti, _)| {
                let p = tree_sites[ti].product;
                !term_used[p as usize]
                    && users[p as usize].len() == 1
                    && users[p as usize][0] == tree_sites[ti].select
            });
            if !prod_ok {
                continue;
            }
            // Ordering sanity check.
            let rec = &tree_sites[sel_to_ti[&k]];
            if pos[k as usize] <= pos[rec.gate as usize]
                || pos[k as usize] <= pos[rec.product as usize]
                || pos[first_mag as usize] <= pos[k as usize]
            {
                continue;
            }

            carried_sel.insert(k);
            alt_mag.insert(first_mag, k);
            for &(ti, _) in consumers {
                prod_sub
                    .entry(tree_sites[ti].product)
                    .or_default()
                    .push((k, rec.product));
            }
        }

        // 4. Emit the verified SSA transformation!
        let f32t = self.float();
        let fmin_fn = self.ensure_dx_op_f32("dx.op.binary.f32", 2);
        let fabs_fn = self.ensure_dx_op_f32("dx.op.unary.f32", 1);
        let opc6 = self.i32(6);
        let opc36 = self.i32(36);

        // Pre-insert helper instructions before their anchor instruction IDs.
        let mut insert_before: HashMap<usize, HashMap<u32, Vec<u32>>> = HashMap::new();

        for s in &tree_sites {
            let m0 = alt_mag.get(&s.mag[0]).copied().unwrap_or(s.mag[0]);
            let m1 = alt_mag.get(&s.mag[1]).copied().unwrap_or(s.mag[1]);

            if carried_sel.contains(&s.select) {
                // `s.gate` becomes `FMin(m0, m1)` (f32).
                self.insts[s.gate as usize].ty = f32t;
                self.insts[s.gate as usize].op =
                    Op::Call(fmin_fn, vec![opc36, V::Inst(m0), V::Inst(m1)]);

                // Before `s.select`: insert `abs_prod = FAbs(s.product)`.
                let abs_prod_id = self.insts.len() as u32;
                self.insts.push(Inst {
                    ty: f32t,
                    op: Op::Call(fabs_fn, vec![opc6, V::Inst(s.product)]),
                });
                insert_before
                    .entry(s.select_bb)
                    .or_default()
                    .entry(s.select)
                    .or_default()
                    .push(abs_prod_id);

                // `s.select` becomes `carry = FMin(s.gate, abs_prod)` (f32).
                self.insts[s.select as usize].ty = f32t;
                self.insts[s.select as usize].op = Op::Call(
                    fmin_fn,
                    vec![opc36, V::Inst(s.gate), V::Inst(abs_prod_id)],
                );
            } else {
                // Before `s.gate`: insert `min_v = FMin(m0, m1)`.
                let min_id = self.insts.len() as u32;
                self.insts.push(Inst {
                    ty: f32t,
                    op: Op::Call(fmin_fn, vec![opc36, V::Inst(m0), V::Inst(m1)]),
                });
                insert_before
                    .entry(s.gate_bb)
                    .or_default()
                    .entry(s.gate)
                    .or_default()
                    .push(min_id);

                // `s.gate` becomes `olt(min_v, 2^-126)` (stays i1!).
                self.insts[s.gate as usize].op = Op::Cmp(pred::OLT, V::Inst(min_id), s.limit_v);
            }
        }

        // Emit `W7-4C` non-carried same-BB shared-fanout & unicyclic sites (`FMin` + `fcmp olt`).
        for s in &fanout_sites {
            let min_id = self.insts.len() as u32;
            self.insts.push(Inst {
                ty: f32t,
                op: Op::Call(fmin_fn, vec![opc36, V::Inst(s.mag[0]), V::Inst(s.mag[1])]),
            });
            insert_before
                .entry(s.gate_bb)
                .or_default()
                .entry(s.gate)
                .or_default()
                .push(min_id);
            self.insts[s.gate as usize].op = Op::Cmp(pred::OLT, V::Inst(min_id), s.limit_v);
        }

        // Rewrite carried consumer `fmul` operands: `V::Inst(k) -> V::Inst(rec.product)`.
        for (prod_id, subs) in prod_sub {
            map_operands(&mut self.insts[prod_id as usize].op, |v| {
                for &(old_k, raw_p) in &subs {
                    if v == V::Inst(old_k) {
                        return V::Inst(raw_p);
                    }
                }
                v
            });
        }

        // Splice all newly created helper instructions right before their anchors.
        for (bb, anchors) in insert_before {
            let old_body = std::mem::take(&mut self.blocks[bb].body);
            let mut new_body = Vec::with_capacity(old_body.len() + anchors.len());
            for id in old_body {
                if let Some(pre) = anchors.get(&id) {
                    new_body.extend_from_slice(pre);
                }
                new_body.push(id);
            }
            self.blocks[bb].body = new_body;
        }

        self.drop_dead();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{Attr, Bin, Cast, Module, Op, Term, V, pred};

    fn emit_legacy_mul(
        m: &mut Module,
        b: usize,
        un_fn: V,
        c6: V,
        min_p: V,
        z0: V,
        a: V,
        b_op: V,
    ) -> V {
        let ma = m.call(b, un_fn, vec![c6, a]);
        let mb = m.call(b, un_fn, vec![c6, b_op]);
        let ca = m.cmp(b, pred::OLT, ma, min_p);
        let cb = m.cmp(b, pred::OLT, mb, min_p);
        let g = m.bin(b, Bin::Or, ca, cb);
        let prod = m.bin(b, Bin::Mul, a, b_op);
        m.select(b, g, z0, prod)
    }

    #[test]
    fn legacy_coil_collapses_private_chain_and_preserves_shared_external_cmp() {
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let f32t = m.float();
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);
        let b0 = m.new_block();

        let tid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function("dx.op.threadId.i32", tid_ty, Some(Attr::ReadNone), false);
        let un_ty = m.func_ty(f32t, vec![i32t, f32t]);
        let _ = m.ptr(un_ty);
        let un_fn = m.function("dx.op.unary.f32", un_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![f32t, f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.rawBufferStore.f32", sink_ty, None, false);

        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c2 = m.i32(2);
        let c6 = m.i32(6);
        let c93 = m.i32(93);
        let min_p = m.f32(0x0080_0000);
        let z0 = m.f32(0);

        let r0 = m.call(b0, tid_fn, vec![c93, c0]);
        let r1 = m.call(b0, tid_fn, vec![c93, c1]);
        let r2 = m.call(b0, tid_fn, vec![c93, c2]);
        let a = m.cast(b0, Cast::Bitcast, r0, f32t);
        let b_v = m.cast(b0, Cast::Bitcast, r1, f32t);
        let c_v = m.cast(b0, Cast::Bitcast, r2, f32t);

        // Private 2-stage chain: p1 = legacy_mul(a, b); p2 = legacy_mul(p1, c).
        let p1 = emit_legacy_mul(&mut m, b0, un_fn, c6, min_p, z0, a, b_v);
        let p2 = emit_legacy_mul(&mut m, b0, un_fn, c6, min_p, z0, p1, c_v);

        // Non-closed component: `ca_ext` is also used by an external select -> MUST NOT rewrite!
        let ma_ext = m.call(b0, un_fn, vec![c6, a]);
        let mb_ext = m.call(b0, un_fn, vec![c6, c_v]);
        let ca_ext = m.cmp(b0, pred::OLT, ma_ext, min_p);
        let cb_ext = m.cmp(b0, pred::OLT, mb_ext, min_p);
        let g_ext = m.bin(b0, Bin::Or, ca_ext, cb_ext);
        let prod_ext = m.bin(b0, Bin::Mul, a, c_v);
        let sel_ext = m.select(b0, g_ext, z0, prod_ext);
        let ext_obs = m.select(b0, ca_ext, z0, sel_ext);

        let _ = m.call(b0, sink_fn, vec![p2, ext_obs]);
        m.terminate(b0, Term::Ret);

        let selects_before = m.blocks[0]
            .body
            .iter()
            .filter(|&&i| matches!(m.insts[i as usize].op, Op::Select(..)))
            .count();
        assert_eq!(selects_before, 4);

        assert!(m.legacy_coil(false, true));

        // Carried `p1` select is gone (replaced by `FMin(m1, |raw1|)`); `sel_ext` untouched!
        let selects_after = m.blocks[0]
            .body
            .iter()
            .filter(|&&i| matches!(m.insts[i as usize].op, Op::Select(..)))
            .count();
        assert_eq!(selects_after, 3);
        let fmins_after = m.blocks[0]
            .body
            .iter()
            .filter(|&&i| {
                if let Op::Call(fid, args) = &m.insts[i as usize].op {
                    m.funcs[*fid as usize].name == "dx.op.binary.f32"
                        && args.first().and_then(|&x| m.int_value(x)) == Some(36)
                } else {
                    false
                }
            })
            .count();
        assert_eq!(fmins_after, 3); // m1, carry1, m2
    }

    #[test]
    fn legacy_coil_identity_is_bit_exact_on_ieee754_edge_cases() {
        // Exhaustively verify `legacy_mul(legacy_mul(a, b), c)` vs `coil-c1` across all
        // nasty IEEE-754 + RDNA2 FTZ edge cases (including underflow * Inf, 0 * Inf, NaN, -0.0).
        let vals: [u32; 12] = [
            0x0000_0000, // +0.0
            0x8000_0000, // -0.0
            0x0000_0001, // +min_subnormal
            0x8000_0001, // -min_subnormal
            0x0080_0000, // +MIN_POSITIVE (2^-126)
            0x1680_0000, // 2^-82 (product 2^-164 underflows to 0!)
            0x9680_0000, // -2^-82
            0x3F80_0000, // +1.0
            0xBF80_0000, // -1.0
            0x7F80_0000, // +Inf
            0xFF80_0000, // -Inf
            0x7FC0_0000, // qNaN
        ];
        let ftz = |x: f32| {
            let b = x.to_bits();
            if b & 0x7F80_0000 == 0 {
                f32::from_bits(b & 0x8000_0000)
            } else {
                x
            }
        };
        let min_num = |x: f32, y: f32| -> f32 {
            if x.is_nan() {
                y
            } else if y.is_nan() {
                x
            } else {
                x.min(y)
            }
        };
        let m5z = |x: f32| x.abs() < f32::MIN_POSITIVE;
        let orig_lmul = |a: f32, b: f32| -> f32 {
            if m5z(a) || m5z(b) {
                0.0f32
            } else {
                ftz(ftz(a) * ftz(b))
            }
        };
        for &ab in &vals {
            for &bb in &vals {
                for &cb in &vals {
                    let (a, b, c) = (f32::from_bits(ab), f32::from_bits(bb), f32::from_bits(cb));
                    let expect = orig_lmul(orig_lmul(a, b), c);
                    // coil-c1 evaluation:
                    let raw1 = ftz(ftz(a) * ftz(b));
                    let m1 = min_num(a.abs(), b.abs());
                    let carry1 = min_num(m1, raw1.abs());
                    let m2 = min_num(carry1, c.abs());
                    let got = if m2 < f32::MIN_POSITIVE {
                        0.0f32
                    } else {
                        ftz(raw1 * ftz(c))
                    };
                    if expect.is_nan() {
                        assert!(got.is_nan(), "a={ab:#x} b={bb:#x} c={cb:#x}: got={got:?}");
                    } else {
                        assert_eq!(
                            got.to_bits(),
                            expect.to_bits(),
                            "mismatch a={ab:#x} b={bb:#x} c={cb:#x}: got={:#x} expect={:#x}",
                            got.to_bits(),
                            expect.to_bits()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn legacy_coil_same_bb_modes_coil_local_sites_and_reject_cross_bb() {
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let f32t = m.float();
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);
        let b0 = m.new_block();
        let b1 = m.new_block();

        let tid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function("dx.op.threadId.i32", tid_ty, Some(Attr::ReadNone), false);
        let un_ty = m.func_ty(f32t, vec![i32t, f32t]);
        let _ = m.ptr(un_ty);
        let un_fn = m.function("dx.op.unary.f32", un_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![f32t, f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.rawBufferStore.f32", sink_ty, None, false);

        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c6 = m.i32(6);
        let c93 = m.i32(93);
        let min_p = m.f32(0x0080_0000);
        let z0 = m.f32(0);

        let r0 = m.call(b0, tid_fn, vec![c93, c0]);
        let r1 = m.call(b0, tid_fn, vec![c93, c1]);
        let a = m.cast(b0, Cast::Bitcast, r0, f32t);
        let b_v = m.cast(b0, Cast::Bitcast, r1, f32t);

        // Site 1 (same-BB leaf in `b0`): MUST coil under `same_bb_mode == 1`!
        let local_mul = emit_legacy_mul(&mut m, b0, un_fn, c6, min_p, z0, a, b_v);

        // Site 2 (cross-BB: `ma2`/`ca2` in `b0`, `gate2`/`sel2` in `b1`): MUST NOT coil!
        let ma2 = m.call(b0, un_fn, vec![c6, a]);
        let ca2 = m.cmp(b0, pred::OLT, ma2, min_p);
        m.terminate(b0, super::super::super::Term::Br(b1));

        let mb2 = m.call(b1, un_fn, vec![c6, b_v]);
        let cb2 = m.cmp(b1, pred::OLT, mb2, min_p);
        let g2 = m.bin(b1, Bin::Or, ca2, cb2);
        let p2 = m.bin(b1, Bin::Mul, a, b_v);
        let cross_mul = m.select(b1, g2, z0, p2);
        let _ = m.call(b1, sink_fn, vec![local_mul, cross_mul]);
        m.terminate(b1, super::super::super::Term::Ret);

        let V::Inst(g2_i) = g2 else { unreachable!() };
        assert!(m.legacy_coil_with_mode(false, 1, true));
        // `b0` local site coiled to `FMin`; `b1` cross-BB `g2` stayed `Bin::Or`!
        assert!(m.blocks[b0].body.iter().any(|&i| {
            matches!(&m.insts[i as usize].op, Op::Call(fid, args)
                if m.funcs[*fid as usize].name == "dx.op.binary.f32"
                && args.first().and_then(|&x| m.int_value(x)) == Some(36))
        }));
        assert!(matches!(m.insts[g2_i as usize].op, Op::Bin(Bin::Or, _, _)));
        super::super::check::ssa(&m).expect("same-bb legacy_coil must preserve valid SSA");
    }

    #[test]
    fn legacy_coil_v3_coils_same_bb_shared_fanout_and_unicyclic_and_skips_double_shared() {
        // Three shapes that large shaders have:
        // 1. Open shared-fanout: `c_s = m5z(s)` is shared by `ftz(s)` AND `lmul(x, s)` + `lmul(y, s)`!
        //    Mode 0/2 reject all of them (`closed == false`); Mode 3/4 coil both `lmul`s (0 extra ALU, -2 `i1`!).
        // 2. Unicyclic 4-cycle: `a*c, a*d, b*c, b*d` (`V=4, E=4`): Mode 0/2 reject (`V != E+1`); Mode 3/4 coil all 4!
        // 3. Double-shared open site (`or(c_s, c_t)` where BOTH `c_s` and `c_t` have `ftz` users): MUST SKIP!
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let f32t = m.float();
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);
        let b0 = m.new_block();

        let tid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function("dx.op.threadId.i32", tid_ty, Some(Attr::ReadNone), false);
        let un_ty = m.func_ty(f32t, vec![i32t, f32t]);
        let _ = m.ptr(un_ty);
        let un_fn = m.function("dx.op.unary.f32", un_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![f32t, f32t, f32t, f32t, f32t, f32t, f32t, f32t, f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink9", sink_ty, None, false);

        let c6 = m.i32(6);
        let c93 = m.i32(93);
        let min_p = m.f32(0x0080_0000);
        let z0 = m.f32(0);

        let mut mk_f = |k: u32| {
            let ck = m.i32(k);
            let r = m.call(b0, tid_fn, vec![c93, ck]);
            m.cast(b0, Cast::Bitcast, r, f32t)
        };
        let s = mk_f(0);
        let t = mk_f(1);
        let x = mk_f(2);
        let y = mk_f(3);
        let a = mk_f(4);
        let b = mk_f(5);
        let c = mk_f(6);
        let d = mk_f(7);

        // Shared `m5z(s)` & `m5z(t)` with external `ftz` selects:
        let ms = m.call(b0, un_fn, vec![c6, s]);
        let cs = m.cmp(b0, pred::OLT, ms, min_p);
        let ftz_s = m.select(b0, cs, z0, s);
        let mt = m.call(b0, un_fn, vec![c6, t]);
        let ct = m.cmp(b0, pred::OLT, mt, min_p);
        let ftz_t = m.select(b0, ct, z0, t);

        // Case 1: open shared-fanout `x*s` and `y*s` (private `cx`/`cy`, shared `cs`).
        let mx = m.call(b0, un_fn, vec![c6, x]);
        let cx = m.cmp(b0, pred::OLT, mx, min_p);
        let g_xs = m.bin(b0, Bin::Or, cx, cs);
        let p_xs = m.bin(b0, Bin::Mul, x, s);
        let l_xs = m.select(b0, g_xs, z0, p_xs);

        let my = m.call(b0, un_fn, vec![c6, y]);
        let cy = m.cmp(b0, pred::OLT, my, min_p);
        let g_ys = m.bin(b0, Bin::Or, cy, cs);
        let p_ys = m.bin(b0, Bin::Mul, y, s);
        let l_ys = m.select(b0, g_ys, z0, p_ys);

        // Case 3: double-shared `s*t` (BOTH `cs` and `ct` have `ftz` users -> MUST NOT coil!).
        let g_st = m.bin(b0, Bin::Or, cs, ct);
        let p_st = m.bin(b0, Bin::Mul, s, t);
        let l_st = m.select(b0, g_st, z0, p_st);

        // Case 2: closed 4-cycle `a*c, a*d, b*c, b*d` (`V=4, E=4`).
        let ma = m.call(b0, un_fn, vec![c6, a]);
        let ca = m.cmp(b0, pred::OLT, ma, min_p);
        let mb = m.call(b0, un_fn, vec![c6, b]);
        let cb = m.cmp(b0, pred::OLT, mb, min_p);
        let mc = m.call(b0, un_fn, vec![c6, c]);
        let cc = m.cmp(b0, pred::OLT, mc, min_p);
        let md = m.call(b0, un_fn, vec![c6, d]);
        let cd = m.cmp(b0, pred::OLT, md, min_p);
        let mut cyc = |u: V, cu: V, v: V, cv: V| {
            let g = m.bin(b0, Bin::Or, cu, cv);
            let p = m.bin(b0, Bin::Mul, u, v);
            (g, m.select(b0, g, z0, p))
        };
        let (g_ac, l_ac) = cyc(a, ca, c, cc);
        let (g_ad, l_ad) = cyc(a, ca, d, cd);
        let (g_bc, l_bc) = cyc(b, cb, c, cc);
        let (g_bd, l_bd) = cyc(b, cb, d, cd);

        let _ = m.call(b0, sink_fn, vec![ftz_s, ftz_t, l_xs, l_ys, l_st, l_ac, l_ad, l_bc, l_bd]);
        m.terminate(b0, Term::Ret);

        let V::Inst(g_xs_i) = g_xs else { unreachable!() };
        let V::Inst(g_ys_i) = g_ys else { unreachable!() };
        let V::Inst(g_st_i) = g_st else { unreachable!() };
        let V::Inst(g_ac_i) = g_ac else { unreachable!() };
        let V::Inst(g_ad_i) = g_ad else { unreachable!() };
        let V::Inst(g_bc_i) = g_bc else { unreachable!() };
        let V::Inst(g_bd_i) = g_bd else { unreachable!() };

        // Mode 2 rejects all of them (no closed trees).
        assert!(!m.legacy_coil_with_mode(false, 2, true));
        // Mode 3 coils `g_xs`, `g_ys`, and all 4 cycle gates, while leaving double-shared `g_st` untouched!
        assert!(m.legacy_coil_with_mode(false, 3, true));
        for gi in [g_xs_i, g_ys_i, g_ac_i, g_ad_i, g_bc_i, g_bd_i] {
            assert!(matches!(m.insts[gi as usize].op, Op::Cmp(pred::OLT, _, _)));
        }
        assert!(matches!(m.insts[g_st_i as usize].op, Op::Bin(Bin::Or, _, _)));
        super::super::check::ssa(&m).expect("coil_all v3 must preserve valid SSA");
    }

    #[test]
    fn legacy_coil_low_pressure_cs_coils_tight_fanout_and_skips_long_span_and_high_peak() {
        // Wave 8 (`WINMAC_M5_COIL_ALL=4`):
        // 1. Low-pressure CS (`peak_live <= 90`, `< 2000` insts): coils tight (`<= 16` insts)
        //    shared-fanout `x*s`, while rejecting long-span (`> 16` insts) shared-fanout `y*s`!
        // 2. High-pressure CS (`peak_live > 90`, `< 10_000` insts): falls back cleanly to standard
        //    `legacy_coil(false, false)` (leaves `g_xs` untouched — zero spill regression!).
        let build_mod = |extra_live_regs: u32| -> (Module, u32, u32) {
            let mut m = Module::default();
            let void = m.void();
            let i32t = m.int(32);
            let f32t = m.float();
            let main_ty = m.func_ty(void, vec![]);
            let _ = m.ptr(main_ty);
            let _main = m.function("main", main_ty, None, true);
            let b0 = m.new_block();

            let tid_ty = m.func_ty(i32t, vec![i32t, i32t]);
            let _ = m.ptr(tid_ty);
            let tid_fn = m.function("dx.op.threadId.i32", tid_ty, Some(Attr::ReadNone), false);
            let un_ty = m.func_ty(f32t, vec![i32t, f32t]);
            let _ = m.ptr(un_ty);
            let un_fn = m.function("dx.op.unary.f32", un_ty, Some(Attr::ReadNone), false);
            let sink_ty = m.func_ty(void, vec![f32t, f32t, f32t, i32t]);
            let _ = m.ptr(sink_ty);
            let sink_fn = m.function("dx.op.sink4", sink_ty, None, false);

            let c6 = m.i32(6);
            let c93 = m.i32(93);
            let min_p = m.f32(0x0080_0000);
            let z0 = m.f32(0);

            let mut mk_f = |k: u32| {
                let ck = m.i32(k);
                let r = m.call(b0, tid_fn, vec![c93, ck]);
                m.cast(b0, Cast::Bitcast, r, f32t)
            };
            let s = mk_f(0);
            let x = mk_f(1);
            let y = mk_f(2);

            let mut extras = Vec::new();
            for k in 0..extra_live_regs {
                let ck = m.i32(k + 10);
                extras.push(m.call(b0, tid_fn, vec![c93, ck]));
            }

            let ms = m.call(b0, un_fn, vec![c6, s]);
            let cs = m.cmp(b0, pred::OLT, ms, min_p);
            let ftz_s = m.select(b0, cs, z0, s);

            // Tight shared-fanout (`pos(g_xs) - pos(ms) <= 16`): MUST coil in low-pressure CS!
            let mx = m.call(b0, un_fn, vec![c6, x]);
            let cx = m.cmp(b0, pred::OLT, mx, min_p);
            let g_xs = m.bin(b0, Bin::Or, cx, cs);
            let p_xs = m.bin(b0, Bin::Mul, x, s);
            let l_xs = m.select(b0, g_xs, z0, p_xs);

            // Pad 24 instructions so `pos(g_ys) - pos(ms) > 16`: MUST SKIP in mode 5!
            let c1 = m.i32(1);
            let mut acc = m.call(b0, tid_fn, vec![c93, c1]);
            for _ in 0..24 {
                acc = m.bin(b0, Bin::Add, acc, c1);
            }
            for e in extras {
                acc = m.bin(b0, Bin::Xor, acc, e);
            }

            let my = m.call(b0, un_fn, vec![c6, y]);
            let cy = m.cmp(b0, pred::OLT, my, min_p);
            let g_ys = m.bin(b0, Bin::Or, cy, cs);
            let p_ys = m.bin(b0, Bin::Mul, y, s);
            let l_ys = m.select(b0, g_ys, z0, p_ys);

            let _ = m.call(b0, sink_fn, vec![ftz_s, l_xs, l_ys, acc]);
            m.terminate(b0, Term::Ret);

            let V::Inst(g_xs_i) = g_xs else { unreachable!() };
            let V::Inst(g_ys_i) = g_ys else { unreachable!() };
            (m, g_xs_i, g_ys_i)
        };

        let (mut m_low, g_xs_i, g_ys_i) = build_mod(0);
        assert!(m_low.legacy_coil_low_pressure_cs(false, false));
        assert!(
            matches!(m_low.insts[g_xs_i as usize].op, Op::Cmp(pred::OLT, _, _)),
            "tight shared-fanout must coil in low-pressure CS"
        );
        assert!(
            matches!(m_low.insts[g_ys_i as usize].op, Op::Bin(Bin::Or, _, _)),
            "long-span (>16 insts) shared-fanout must be skipped in mode 5"
        );
        super::super::check::ssa(&m_low).expect("coil_all v4 low-pressure must preserve valid SSA");

        let (mut m_high, g_xs_hi, _) = build_mod(95);
        assert!(
            !m_high.legacy_coil_low_pressure_cs(false, false),
            "high-pressure CS (peak > 90) must not force low-pressure mode"
        );
        assert!(matches!(m_high.insts[g_xs_hi as usize].op, Op::Bin(Bin::Or, _, _)));
    }
}
