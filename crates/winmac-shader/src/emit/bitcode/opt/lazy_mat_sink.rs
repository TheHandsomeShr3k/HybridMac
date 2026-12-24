//! Mac (`WINMAC_M5_LAZY_MAT_SINK=1`, `emit::Options::m5_lazy_mat_sink`):
//! Strictly bit-exact high-pressure lazy material-table RO data-load sinking
//! (generalizing `r55d` / `r57d` across `CS_RaytracingResolve` and heavy shaders).
//!
//! Two orthogonal, 100%-lossless sub-passes (never touching `createHandle*` or
//! `annotateHandle`, keeping AGX Uniform Preamble `u0..u255` 100% intact):
//!
//! 1. **Dynamic Table-Mux Loop Materialization (`sink_table_mux_loops`):**
//!    Recognizes loops that mux over `K >= 3` rows x `W` (`1..=4`) lanes of
//!    pre-loaded, regular-strided RO `rawBufferLoad.{f32,i32}` (`mask=1, align=4`)
//!    values via a consecutive `icmp eq %idx, k` + `select` chain (`k = k_start..=k_end`),
//!    even when the hoisted table is shared across multiple loop headers (e.g.
//!    3 material arms in `CS_RaytracingResolve`). Replaces each mux chain with an
//!    in-loop `if (idx - k_start <u K)` dynamic `W`-lane scalar `mask=1, align=4`
//!    load at the exact original row address, and deletes the `K * W` hoisted loads
//!    once all their mux consumers are rewritten (saving 24-28 live VGPRs / 96-112 B
//!    register pressure per site with zero bounds-check assumptions).
//!
//! 2. **Single-Dominator Conditional / High-Pressure RO Data-Load Sinking
//!    (`sink_single_dom_ro_loads`):**
//!    On high-pressure shaders (`live_insts >= 3_000`), sinks read-only
//!    `rawBufferLoad` / `bufferLoad` data clusters (optional single-use `add`/`or`
//!    address + load + `extractvalue`s + optional single-use `bitcast`s) from a
//!    dominating block `def_b` into the lowest common dominator `target_b` of all
//!    effective uses whenever:
//!    - `target_b` is at the same or shallower loop nest (`loops(target_b) ⊆ loops(def_b)`),
//!    - zero buffer writes, atomics, or UAV-memory barriers intervene on any path,
//!    - Block-0 constant-offset preamble loads and `VIEW_STRIDES` loads are preserved,
//!    - sinking either avoids executing the load on a bypassed branch (`!post_dom`)
//!      or strictly shrinks live VGPR count across a distant span.

use std::collections::{HashMap, HashSet, VecDeque};

use super::super::{Bin, Cast, Inst, Module, Op, Term, Ty, TypeDef, V, for_each_operand, pred, successors};
use super::{DEAD, Tree, map_operands};

/// Minimum reachable instructions to activate Phase 2 (general conditional RO sinking).
const SINK_MIN_LIVE_INSTS: usize = 3_000;
/// Minimum linear span for non-conditional multi-use/shared-base sinking.
const SINK_MIN_SPAN_INSTS: usize = 64;
/// Maximum number of Phase 1 rounds (handles multiple distinct table-mux chains).
const MAX_MUX_ROUNDS: usize = 6;
/// Maximum number of `W4-6B` v2 Phase 1 rounds across loop + non-loop blocks.
const MAX_MUX_ROUNDS_V2: usize = 12;
/// Maximum lanes grouped into a single `W4-6B` v2 dynamic table-mux plan (`8 x float3 = 24 <= 32`).
const MAX_MUX_LANES_V2: usize = 32;
/// Minimum reachable instructions for `W4-6B` v2 Phase 2 conditional RO sinking (unlocks mid-size light gathering).
const SINK_V2_MIN_LIVE_INSTS: usize = 1_200;

/// Decoded single-lane RO `rawBufferLoad.{f32,i32}` (`mask=1, align=4`) table entry.
#[derive(Clone, Copy, Debug)]
struct TableEntry {
    load_inst: u32,
    extract_inst: u32,
    func_id: u32,
    handle: V,
    base: V,
    row_off: u32,
    lane_delta: u32,
    row_is_or: bool,
    cast_ty: Option<Ty>,
}

/// Planned rewrite for one loop block containing a `K x W` table-mux select chain.
struct MuxPlan {
    block: usize,
    idx_v: V,
    k_start: u32,
    k_count: u32,
    handle: V,
    base: V,
    row_off0: u32,
    stride: u32,
    row_is_or: bool,
    /// Per-lane metadata (`len == W`, `1..=4`).
    lanes: Vec<MuxLane>,
    /// All `icmp` + `select` instructions belonging to the mux chain in `block`.
    drop_set: HashSet<u32>,
    /// All pre-loaded table `(leaf_val, extract_inst, load_inst)` triples consumed by this mux chain (`K * W`).
    table_vals: Vec<(u32, u32, u32)>,
}

#[derive(Clone, Copy)]
struct MuxLane {
    seed: V,
    final_inst: u32,
    func_id: u32,
    lane_delta: u32,
    cast_ty: Option<Ty>,
}

/// Planned rewrite for one loop or non-loop block under `WINMAC_M5_LAZY_MAT_SINK_V2=1` (`W4-6B`).
struct MuxPlanV2 {
    block: usize,
    idx_v: V,
    k_start: u32,
    k_count: u32,
    handle: V,
    base: V,
    row_off0: u32,
    stride: u32,
    row_is_or: bool,
    /// True when `u32_bounds_with_threads` proves `idx_v` always hits `0..k_count`
    /// (including `k_start == 1` with Row-0 `seed` absorption), emitting `0` branches/BBs/PHIs.
    in_place: bool,
    lanes: Vec<MuxLane>,
    /// All `Select` instructions belonging to the mux chains (`icmp` predicates are cleaned by `DEAD`).
    drop_set: HashSet<u32>,
    /// All pre-loaded table `(leaf_val, extract_inst, load_inst)` triples consumed by `drop_set`.
    table_vals: Vec<(u32, u32, u32)>,
}

struct TracedChainV2 {
    k_start: u32,
    k_count: u32,
    handle: V,
    base: V,
    row_is_or: bool,
    stride: u32,
    row_off0: u32,
    lane_delta: u32,
    seed: V,
    seed_row0_load: Option<u32>,
    func_id: u32,
    cast_ty: Option<Ty>,
    first_sel_pos: usize,
    final_inst: u32,
    sels: Vec<u32>,
    table_vals: Vec<(u32, u32, u32)>,
}

/// Computes `dominates(a, b)` using `tree.idom`.
fn dom_check(tree: &Tree, a: usize, mut b: usize) -> bool {
    if a == b {
        return true;
    }
    let n = tree.idom.len();
    if a >= n || b >= n || tree.idom[a] == usize::MAX || tree.idom[b] == usize::MAX {
        return false;
    }
    while b != a && b != 0 {
        let p = tree.idom[b];
        if p == usize::MAX || p == b {
            return false;
        }
        b = p;
    }
    b == a
}

/// Lowest common ancestor of two reached blocks in `tree.idom`.
fn dom_lca(tree: &Tree, mut a: usize, b: usize) -> usize {
    if a == usize::MAX || b == usize::MAX {
        return usize::MAX;
    }
    if a == b {
        return a;
    }
    // Collect ancestors of `a`.
    let mut anc = HashSet::new();
    let mut cur = a;
    loop {
        anc.insert(cur);
        if cur == 0 {
            break;
        }
        let p = tree.idom[cur];
        if p == usize::MAX || p == cur {
            break;
        }
        cur = p;
    }
    a = b;
    loop {
        if anc.contains(&a) {
            return a;
        }
        if a == 0 {
            return usize::MAX;
        }
        let p = tree.idom[a];
        if p == usize::MAX || p == a {
            return usize::MAX;
        }
        a = p;
    }
}

/// Computes sorted list of natural loop headers enclosing each block.
fn compute_natural_loops(m: &Module, tree: &Tree) -> (Vec<Vec<usize>>, HashMap<usize, HashSet<usize>>) {
    let n = m.blocks.len();
    let mut loops_of: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut loop_bodies: HashMap<usize, HashSet<usize>> = HashMap::new();
    for &u in &tree.order {
        for &h in successors(m.blocks[u].term).iter() {
            if dom_check(tree, h, u) {
                let body = loop_bodies.entry(h).or_default();
                body.insert(h);
                let mut stk = vec![u];
                while let Some(x) = stk.pop() {
                    if body.insert(x) {
                        for &p in &tree.preds[x] {
                            stk.push(p);
                        }
                    }
                }
            }
        }
    }
    for (&h, body) in &loop_bodies {
        for &b in body {
            loops_of[b].push(h);
        }
    }
    for ls in &mut loops_of {
        ls.sort_unstable();
        ls.dedup();
    }
    (loops_of, loop_bodies)
}

/// Returns `true` if `def_b` can reach a `Term::Ret` (or any block with no successors)
/// without passing through `target_b` (i.e., `target_b` does NOT post-dominate `def_b`).
fn can_bypass_target(m: &Module, def_b: usize, target_b: usize) -> bool {
    if def_b == target_b {
        return false;
    }
    let n = m.blocks.len();
    let mut seen = vec![false; n];
    let mut q = VecDeque::new();
    seen[def_b] = true;
    seen[target_b] = true;
    q.push_back(def_b);
    while let Some(b) = q.pop_front() {
        let succs = successors(m.blocks[b].term);
        if succs.is_empty() {
            return true;
        }
        for &s in succs.iter() {
            if !seen[s] {
                seen[s] = true;
                q.push_back(s);
            }
        }
    }
    false
}

/// Backward-BFS buffer-write alias query between `(def_b, load_pos)` and `(target_b, insert_pos)`.
fn has_intervening_buf_write(
    tree: &Tree,
    blk_has_write: &[bool],
    first_write: &[usize],
    last_write: &[usize],
    def_b: usize,
    load_pos: usize,
    target_b: usize,
    insert_pos: usize,
) -> bool {
    if def_b == target_b {
        return blk_has_write[def_b]
            && first_write[def_b] < insert_pos
            && last_write[def_b] > load_pos;
    }
    if blk_has_write[target_b] && first_write[target_b] < insert_pos {
        return true;
    }
    if blk_has_write[def_b] && last_write[def_b] > load_pos {
        return true;
    }
    let n = tree.preds.len();
    let mut seen = vec![false; n];
    let mut q = VecDeque::new();
    for &p in &tree.preds[target_b] {
        if p != def_b && !seen[p] {
            seen[p] = true;
            q.push_back(p);
        }
    }
    while let Some(cur) = q.pop_front() {
        if blk_has_write[cur] {
            return true;
        }
        for &p in &tree.preds[cur] {
            if p != def_b && !seen[p] {
                seen[p] = true;
                q.push_back(p);
            }
        }
    }
    false
}

impl Module {
    /// Runs both lazy material-table sinking sub-passes:
    /// 1. Dynamic Table-Mux Loop Materialization (`r55d`/`r57d` generalization).
    /// 2. High-Pressure Single-Dominator RO Data-Load Sinking.
    /// Returns `(mux_loops_rewritten, ro_loads_sunk)`.
    pub(crate) fn lazy_mat_sink(&mut self) -> (usize, usize) {
        if self.blocks.is_empty() {
            return (0, 0);
        }
        let mux = self.sink_table_mux_loops();
        let sunk = self.sink_single_dom_ro_loads_with_min(SINK_MIN_LIVE_INSTS);
        (mux, sunk)
    }

    /// Wave 4 `W4-6B` (`WINMAC_M5_LAZY_MAT_SINK_V2=1`):
    /// Generalized bit-exact table-mux materialization + conditional RO data-load sinking:
    /// 1. Unlocks non-loop mux blocks (`CS_RaytracingResolve` non-loop arms + cross-block `all_dead`
    ///    when `bb=entry` 512B material records are shared between loop and non-loop arms).
    /// 2. Traces each `Select` chain individually (`W <= 32`, unlocking 6-8 lane 32B material layers
    ///    and 24-lane `8 x float3` LUTs even when `icmp eq` predicates have unrelated scalar users).
    /// 3. Recursive `Add` + known-zero `Or` address peeling (`peel_addr_v2`) + bare-`base` Row-0 normalization.
    /// 4. Same-block pre-loaded LUTs (`ld_b == b`) + zero-branch in-place dynamic materialization
    ///    whenever `u32_bounds_with_threads` proves `idx_v` always lands in the table (including
    ///    `k_start == 1` + Row-0 `seed` absorption on `UMin(7, x)` LUTs).
    pub(crate) fn lazy_mat_sink_v2(&mut self, threads: Option<[u32; 3]>) -> (usize, usize) {
        if self.blocks.is_empty() {
            return (0, 0);
        }
        let mux = self.sink_table_mux_v2(threads);
        let sunk = self.sink_single_dom_ro_loads_with_min(SINK_V2_MIN_LIVE_INSTS);
        (mux, sunk)
    }

    /// Whether `v` is `Add`/`Or` with one constant `i32` operand.
    fn is_add_or_const(&self, v: V) -> bool {
        let V::Inst(i) = v else { return false };
        matches!(
            self.insts[i as usize].op,
            Op::Bin(Bin::Or | Bin::Add, a, b)
                if self.int_value(a).is_some() || self.int_value(b).is_some()
        )
    }

    /// Decodes an address into `(base, row_off, lane_delta, row_is_or)` matching:
    /// - `add(or(base, row_off), lane_delta)`
    /// - `or(base, row_off)` (`lane_delta = 0`)
    /// - `add(add(base, row_off), lane_delta)`
    /// - `add(base, row_off)` (`lane_delta = 0`)
    fn decode_table_addr(&self, addr: V) -> Option<(V, u32, u32, bool)> {
        let V::Inst(ai) = addr else { return None };
        let mut lane_delta = 0u32;
        let inner = match self.insts[ai as usize].op {
            Op::Bin(Bin::Add, x, y) => {
                if let Some(c) = self.int_value(y) {
                    let c = c as u32;
                    if self.is_add_or_const(x) {
                        lane_delta = c;
                        x
                    } else {
                        return Some((x, c, 0, false));
                    }
                } else if let Some(c) = self.int_value(x) {
                    let c = c as u32;
                    if self.is_add_or_const(y) {
                        lane_delta = c;
                        y
                    } else {
                        return Some((y, c, 0, false));
                    }
                } else {
                    return None;
                }
            }
            Op::Bin(Bin::Or, _, _) => addr,
            _ => return None,
        };
        let V::Inst(ii) = inner else { return None };
        match self.insts[ii as usize].op {
            Op::Bin(Bin::Or, x, y) => {
                if let Some(c) = self.int_value(y) {
                    Some((x, c as u32, lane_delta, true))
                } else if let Some(c) = self.int_value(x) {
                    Some((y, c as u32, lane_delta, true))
                } else {
                    None
                }
            }
            Op::Bin(Bin::Add, x, y) => {
                if let Some(c) = self.int_value(y) {
                    Some((x, c as u32, lane_delta, false))
                } else if let Some(c) = self.int_value(x) {
                    Some((y, c as u32, lane_delta, false))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Decodes a pre-loaded table cell value (`[bitcast] -> extractvalue(ld, 0) -> rawBufferLoad(mask=1, align=4)`).
    fn decode_table_entry(&self, val: V, ro_handles: &HashSet<V>) -> Option<TableEntry> {
        let V::Inst(mut cur) = val else { return None };
        let mut cast_ty = None;
        if let Op::Cast(Cast::Bitcast, src) = self.insts[cur as usize].op {
            cast_ty = Some(self.insts[cur as usize].ty);
            let V::Inst(si) = src else { return None };
            cur = si;
        }
        let Op::Extract(V::Inst(ld), 0) = self.insts[cur as usize].op else {
            return None;
        };
        let Op::Call(fid, args) = &self.insts[ld as usize].op else {
            return None;
        };
        let name = self.funcs[*fid as usize].name.as_str();
        if (name != "dx.op.rawBufferLoad.f32" && name != "dx.op.rawBufferLoad.i32")
            || args.len() != 6
        {
            return None;
        }
        let handle = args[1];
        if !ro_handles.contains(&handle) {
            return None;
        }
        if !self.is_undef(args[3])
            || self.int_value(args[4]) != Some(1)
            || self.int_value(args[5]) != Some(4)
        {
            return None;
        }
        let (base, row_off, lane_delta, row_is_or) = self.decode_table_addr(args[2])?;
        Some(TableEntry {
            load_inst: ld,
            extract_inst: cur,
            func_id: *fid,
            handle,
            base,
            row_off,
            lane_delta,
            row_is_or,
            cast_ty,
        })
    }

    /// Phase 1: Dynamic Table-Mux Loop Materialization (`r55d`/`r57d` generalization).
    pub(crate) fn sink_table_mux_loops(&mut self) -> usize {
        let mut total_rewritten = 0usize;
        for _round in 0..MAX_MUX_ROUNDS {
            let tree = self.dominator_tree();
            let n_blocks = self.blocks.len();
            let (loops_of, loop_bodies) = compute_natural_loops(self, &tree);
            if loop_bodies.is_empty() {
                break;
            }

            let mut ro_handles = HashSet::new();
            for i in 0..self.insts.len() {
                let v = V::Inst(i as u32);
                if self.is_ro_raw_srv(v) {
                    ro_handles.insert(v);
                }
            }
            if ro_handles.is_empty() {
                break;
            }

            let mut def_bb = vec![usize::MAX; self.insts.len()];
            let mut def_pos = vec![0usize; self.insts.len()];
            let mut is_phi = vec![false; self.insts.len()];
            let mut users: Vec<Vec<u32>> = vec![Vec::new(); self.insts.len()];
            let mut term_used = vec![false; self.insts.len()];
            let mut blk_has_write = vec![false; n_blocks];
            let mut first_write = vec![usize::MAX; n_blocks];
            let mut last_write = vec![0usize; n_blocks];

            for &b in &tree.order {
                let blk = &self.blocks[b];
                for &p in &blk.phis {
                    def_bb[p as usize] = b;
                    is_phi[p as usize] = true;
                    for_each_operand(&self.insts[p as usize].op, |v| {
                        if let V::Inst(u) = v {
                            users[u as usize].push(p);
                        }
                    });
                }
                for (pos, &i) in blk.body.iter().enumerate() {
                    def_bb[i as usize] = b;
                    def_pos[i as usize] = pos;
                    if self.may_write_buffer_mem(i) {
                        blk_has_write[b] = true;
                        if first_write[b] == usize::MAX {
                            first_write[b] = pos;
                        }
                        last_write[b] = pos;
                    }
                    for_each_operand(&self.insts[i as usize].op, |v| {
                        if let V::Inst(u) = v {
                            users[u as usize].push(i);
                        }
                    });
                }
                if let Some(Term::CondBr(V::Inst(c), ..)) = blk.term {
                    term_used[c as usize] = true;
                }
            }

            // Collect candidate plans across all distinct loop blocks first so we can check
            // whether pre-loaded table entries shared across multiple arms become 100% dead.
            let mut candidates: Vec<MuxPlan> = Vec::new();
            for &b in &tree.order {
                if loops_of[b].is_empty() {
                    continue;
                }
                // Check that NONE of the enclosing loops for `b` contain any buffer write/atomic/UAV-barrier.
                let loop_clean = loops_of[b].iter().all(|h| {
                    loop_bodies[h].iter().all(|&lb| !blk_has_write[lb])
                });
                if !loop_clean {
                    continue;
                }

                // Group `icmp eq i32 %idx, k` (0 <= k <= 64) in `b.body` by `%idx`.
                let mut by_idx: HashMap<V, Vec<(u32, u32)>> = HashMap::new();
                for &i in &self.blocks[b].body {
                    let Op::Cmp(pred::EQ, lhs, rhs) = self.insts[i as usize].op else {
                        continue;
                    };
                    if term_used[i as usize] {
                        continue;
                    }
                    let (idx_v, k_opt) = if let Some(c) = self.int_value(rhs) {
                        (lhs, u32::try_from(c).ok())
                    } else if let Some(c) = self.int_value(lhs) {
                        (rhs, u32::try_from(c).ok())
                    } else {
                        continue;
                    };
                    let Some(k) = k_opt else { continue };
                    if k > 64 {
                        continue;
                    }
                    if self.types[self.type_of(idx_v).0 as usize] != TypeDef::Int(32) {
                        continue;
                    }
                    by_idx.entry(idx_v).or_default().push((k, i));
                }

                let mut found_for_b: Option<MuxPlan> = None;
                let mut idx_keys: Vec<V> = by_idx.keys().copied().collect();
                idx_keys.sort();
                'idx_loop: for idx_v in idx_keys {
                    let mut pairs = by_idx.remove(&idx_v).unwrap();
                    pairs.sort_by_key(|&(k, _)| k);
                    // Require unique `icmp` per key `k`.
                    let mut key_map: Vec<(u32, u32)> = Vec::new();
                    let mut dup = false;
                    for &(k, cmp_i) in &pairs {
                        if key_map.last().is_some_and(|&(pk, _)| pk == k) {
                            dup = true;
                            break;
                        }
                        key_map.push((k, cmp_i));
                    }
                    if dup || key_map.len() < 3 {
                        continue;
                    }

                    // Find the longest contiguous run of keys `k_start..=k_end` (`len >= 3`).
                    let mut run_start = 0usize;
                    while run_start < key_map.len() {
                        let mut run_end = run_start + 1;
                        while run_end < key_map.len()
                            && key_map[run_end].0 == key_map[run_end - 1].0 + 1
                        {
                            run_end += 1;
                        }
                        let run = &key_map[run_start..run_end];
                        run_start = run_end;
                        if run.len() < 3 {
                            continue;
                        }

                        if let Some(plan) = self.try_build_mux_plan(
                            b,
                            idx_v,
                            run,
                            &tree,
                            &loops_of,
                            &ro_handles,
                            &def_bb,
                            &def_pos,
                            &is_phi,
                            &users,
                            &term_used,
                            &blk_has_write,
                            &first_write,
                            &last_write,
                        ) {
                            found_for_b = Some(plan);
                            break 'idx_loop;
                        }
                    }
                }
                if let Some(plan) = found_for_b {
                    candidates.push(plan);
                }
            }

            if candidates.is_empty() {
                break;
            }

            // Filter candidates by profitability: keep plans whose pre-loaded table values
            // are ONLY used by the union of committed mux plans (so all hoisted loads die!).
            let mut active = vec![true; candidates.len()];
            loop {
                let mut mux_drops: HashSet<u32> = HashSet::new();
                for (ci, plan) in candidates.iter().enumerate() {
                    if active[ci] {
                        mux_drops.extend(plan.drop_set.iter().copied());
                    }
                }
                let mut changed = false;
                for (ci, plan) in candidates.iter().enumerate() {
                    if !active[ci] {
                        continue;
                    }
                    let all_dead = plan.table_vals.iter().all(|&(tv, ex_i, ld_i)| {
                        let tv_ok = !term_used[tv as usize]
                            && users[tv as usize].iter().all(|u| mux_drops.contains(u));
                        let ex_ok = ex_i == tv
                            || (!term_used[ex_i as usize]
                                && users[ex_i as usize]
                                    .iter()
                                    .all(|&u| u == tv || mux_drops.contains(&u)));
                        let ld_ok = !term_used[ld_i as usize]
                            && users[ld_i as usize].iter().all(|&u| u == ex_i);
                        tv_ok && ex_ok && ld_ok
                    });
                    if !all_dead {
                        active[ci] = false;
                        changed = true;
                    }
                }
                if !changed {
                    break;
                }
            }

            let committed: Vec<MuxPlan> = candidates
                .into_iter()
                .zip(active)
                .filter_map(|(p, ok)| ok.then_some(p))
                .collect();
            if committed.is_empty() {
                break;
            }

            // Apply each committed plan (all operate on distinct blocks `plan.block`),
            // threading `global_repl` in case an earlier plan's `final_inst` feeds a later plan.
            let mut global_repl: HashMap<u32, V> = HashMap::new();
            for mut plan in committed {
                let resolve_v = |v: V, map: &HashMap<u32, V>| -> V {
                    let mut cur = v;
                    while let V::Inst(i) = cur {
                        match map.get(&i) {
                            Some(&nv) => cur = nv,
                            None => break,
                        }
                    }
                    cur
                };
                plan.idx_v = resolve_v(plan.idx_v, &global_repl);
                plan.handle = resolve_v(plan.handle, &global_repl);
                plan.base = resolve_v(plan.base, &global_repl);
                for lane in &mut plan.lanes {
                    lane.seed = resolve_v(lane.seed, &global_repl);
                }
                let plan_repl = self.apply_mux_plan(plan, &def_bb, &def_pos, &is_phi);
                global_repl.extend(plan_repl);
                total_rewritten += 1;
            }
            self.optimise(DEAD);
        }
        total_rewritten
    }

    #[allow(clippy::too_many_arguments)]
    fn try_build_mux_plan(
        &self,
        b: usize,
        idx_v: V,
        run: &[(u32, u32)],
        tree: &Tree,
        loops_of: &[Vec<usize>],
        ro_handles: &HashSet<V>,
        def_bb: &[usize],
        def_pos: &[usize],
        is_phi: &[bool],
        users: &[Vec<u32>],
        term_used: &[bool],
        blk_has_write: &[bool],
        first_write: &[usize],
        last_write: &[usize],
    ) -> Option<MuxPlan> {
        let k_start = run[0].0;
        let k_count = run.len() as u32;
        let first_cmp = run[0].1;

        // Every user of every `cmp_k` in the run must be a `Select(V::Inst(cmp_k), t_v, f_v)` in `b`.
        let mut first_sels: Vec<(u32, V, V)> = Vec::new();
        for &u in &users[first_cmp as usize] {
            if def_bb[u as usize] != b || is_phi[u as usize] {
                return None;
            }
            let Op::Select(c, t_v, f_v) = self.insts[u as usize].op else {
                return None;
            };
            if c != V::Inst(first_cmp) {
                return None;
            }
            first_sels.push((u, t_v, f_v));
        }
        let width = first_sels.len();
        if width == 0 || width > 4 {
            return None;
        }
        // Sort initial lane selects by position in `b.body` for determinism.
        first_sels.sort_by_key(|&(u, _, _)| def_pos[u as usize]);

        let mut drop_set: HashSet<u32> = HashSet::new();
        drop_set.insert(first_cmp);
        let mut cur_sels: Vec<u32> = Vec::with_capacity(width);
        let mut seeds: Vec<V> = Vec::with_capacity(width);
        // `grid[k_off][j]` = `(raw_table_val, decoded_entry)`.
        let mut grid: Vec<Vec<(u32, TableEntry)>> = Vec::with_capacity(run.len());
        let mut row0 = Vec::with_capacity(width);
        for &(sel_u, t_v, f_v) in &first_sels {
            let V::Inst(tv_i) = t_v else { return None };
            let entry = self.decode_table_entry(t_v, ro_handles)?;
            drop_set.insert(sel_u);
            cur_sels.push(sel_u);
            seeds.push(f_v);
            row0.push((tv_i, entry));
        }
        grid.push(row0);

        // Trace remaining `k_off = 1..run.len()` along every lane `j in 0..width`.
        for &(_, cmp_k) in &run[1..] {
            if users[cmp_k as usize].len() != width {
                return None;
            }
            drop_set.insert(cmp_k);
            let mut next_sels = vec![u32::MAX; width];
            let mut row_entries = vec![None; width];
            for &u in &users[cmp_k as usize] {
                if def_bb[u as usize] != b || is_phi[u as usize] {
                    return None;
                }
                let Op::Select(c, t_v, f_v) = self.insts[u as usize].op else {
                    return None;
                };
                if c != V::Inst(cmp_k) {
                    return None;
                }
                let V::Inst(prev_u) = f_v else { return None };
                let lane_j = cur_sels.iter().position(|&s| s == prev_u)?;
                if next_sels[lane_j] != u32::MAX {
                    return None;
                }
                // Intermediate select `prev_u` must have NO other uses outside this chain.
                if term_used[prev_u as usize] || users[prev_u as usize] != [u] {
                    return None;
                }
                let V::Inst(tv_i) = t_v else { return None };
                let entry = self.decode_table_entry(t_v, ro_handles)?;
                next_sels[lane_j] = u;
                row_entries[lane_j] = Some((tv_i, entry));
                drop_set.insert(u);
            }
            if next_sels.contains(&u32::MAX) {
                return None;
            }
            cur_sels = next_sels;
            grid.push(row_entries.into_iter().map(Option::unwrap).collect());
        }

        // Validate uniform handle, base, `row_is_or`, affine `row_off`, per-lane `lane_delta`/`func_id`/`cast_ty`,
        // dominance, loop-invariance, and zero intervening buffer writes.
        let e00 = grid[0][0].1;
        let handle = e00.handle;
        let base = e00.base;
        let row_is_or = e00.row_is_or;
        let row_off0 = e00.row_off;
        let row_off1 = grid[1][0].1.row_off;
        let stride = row_off1.checked_sub(row_off0)?;
        if stride == 0 || stride > 4096 {
            return None;
        }
        // `handle` and `base` must dominate `b` (and NOT be defined inside `b.body` after split).
        if let V::Inst(hi) = handle
            && (def_bb[hi as usize] == b || !dom_check(tree, def_bb[hi as usize], b))
        {
            return None;
        }
        if let V::Inst(bi) = base
            && (def_bb[bi as usize] == b || !dom_check(tree, def_bb[bi as usize], b))
        {
            return None;
        }

        let mut table_vals = Vec::with_capacity(run.len() * width);
        let mut lanes = Vec::with_capacity(width);
        for j in 0..width {
            let e0j = grid[0][j].1;
            if e0j.lane_delta >= 256 {
                return None;
            }
            for (k_off, row) in grid.iter().enumerate() {
                let (tv_i, ent) = row[j];
                let expected_row_off = row_off0.checked_add(stride.checked_mul(k_off as u32)?)?;
                if ent.handle != handle
                    || ent.base != base
                    || ent.row_is_or != row_is_or
                    || ent.row_off != expected_row_off
                    || ent.lane_delta != e0j.lane_delta
                    || ent.func_id != e0j.func_id
                    || ent.cast_ty != e0j.cast_ty
                {
                    return None;
                }
                let ld_b = def_bb[ent.load_inst as usize];
                // Pre-loaded table entry must be defined strictly outside `b` and its enclosing loops.
                if ld_b == b
                    || ld_b == usize::MAX
                    || !dom_check(tree, ld_b, b)
                    || loops_of[b].iter().any(|h| loops_of[ld_b].contains(h))
                {
                    return None;
                }
                if has_intervening_buf_write(
                    tree,
                    blk_has_write,
                    first_write,
                    last_write,
                    ld_b,
                    def_pos[ent.load_inst as usize],
                    b,
                    0,
                ) {
                    return None;
                }
                table_vals.push((tv_i, ent.extract_inst, ent.load_inst));
            }
            lanes.push(MuxLane {
                seed: seeds[j],
                final_inst: cur_sels[j],
                func_id: e0j.func_id,
                lane_delta: e0j.lane_delta,
                cast_ty: e0j.cast_ty,
            });
        }

        // Verify clean partition of `b.body` into `prefix` + `drop_set` + `suffix`:
        // `prefix` must hold any definition of `idx_v` or `seeds[j]` that lives in `b.body`,
        // and NO instruction in `prefix` may depend on `drop_set` or `suffix`.
        let mut prefix_end = 0usize;
        for &v in std::iter::once(&idx_v).chain(seeds.iter()) {
            if let V::Inst(vi) = v {
                let vb = def_bb[vi as usize];
                if vb == b {
                    if !is_phi[vi as usize] {
                        if drop_set.contains(&vi) {
                            return None;
                        }
                        prefix_end = prefix_end.max(def_pos[vi as usize] + 1);
                    }
                } else if !dom_check(tree, vb, b) {
                    return None;
                }
            }
        }
        // Check no instruction in `0..prefix_end` is in `drop_set` or uses `drop_set`.
        for &inst_i in &self.blocks[b].body[..prefix_end] {
            if drop_set.contains(&inst_i) {
                return None;
            }
            let mut bad = false;
            for_each_operand(&self.insts[inst_i as usize].op, |v| {
                if let V::Inst(u) = v
                    && drop_set.contains(&u)
                {
                    bad = true;
                }
            });
            if bad {
                return None;
            }
        }

        Some(MuxPlan {
            block: b,
            idx_v,
            k_start,
            k_count,
            handle,
            base,
            row_off0,
            stride,
            row_is_or,
            lanes,
            drop_set,
            table_vals,
        })
    }

    fn apply_mux_plan(
        &mut self,
        plan: MuxPlan,
        def_bb: &[usize],
        def_pos: &[usize],
        is_phi: &[bool],
    ) -> HashMap<u32, V> {
        let b = plan.block;
        let orig_term = self.blocks[b].term.expect("mux block must have terminator");
        let orig_body = std::mem::take(&mut self.blocks[b].body);

        // Compute `prefix_end` (matches `try_build_mux_plan`).
        let mut prefix_end = 0usize;
        for v in std::iter::once(plan.idx_v).chain(plan.lanes.iter().map(|l| l.seed)) {
            if let V::Inst(vi) = v
                && (vi as usize) < def_bb.len()
                && def_bb[vi as usize] == b
                && !is_phi[vi as usize]
            {
                prefix_end = prefix_end.max(def_pos[vi as usize] + 1);
            }
        }

        let mut prefix = Vec::with_capacity(prefix_end);
        let mut suffix = Vec::with_capacity(orig_body.len().saturating_sub(prefix_end));
        for (pos, inst_i) in orig_body.into_iter().enumerate() {
            if plan.drop_set.contains(&inst_i) {
                continue;
            }
            if pos < prefix_end {
                prefix.push(inst_i);
            } else {
                suffix.push(inst_i);
            }
        }
        self.blocks[b].body = prefix;

        let bb_read = self.new_block();
        let bb_merge = self.new_block();

        // In `b`: compute `off = (k_start == 0) ? idx : sub(idx, k_start)` and `in_range = ult(off, k_count)`.
        let off_v = if plan.k_start == 0 {
            plan.idx_v
        } else {
            let ks_c = self.i32(plan.k_start);
            self.bin(b, Bin::Sub, plan.idx_v, ks_c)
        };
        let kc_c = self.i32(plan.k_count);
        let in_range = self.cmp(b, pred::IULT, off_v, kc_c);
        self.blocks[b].term = Some(Term::CondBr(in_range, bb_read, bb_merge));

        // In `bb_read`: compute exact dynamic `row_off_dyn` matching `row_off0 + stride * (idx - k_start)`.
        let row_off_dyn = if plan.stride.is_power_of_two()
            && (plan.row_off0 & (plan.stride - 1)) == 0
        {
            let sh = plan.stride.trailing_zeros();
            let base_step = plan.row_off0 >> sh;
            let step_v = if base_step == 0 {
                off_v
            } else if base_step == plan.k_start {
                plan.idx_v
            } else if base_step > plan.k_start {
                let adj = self.i32(base_step - plan.k_start);
                self.bin(bb_read, Bin::Add, plan.idx_v, adj)
            } else {
                let bs_c = self.i32(base_step);
                self.bin(bb_read, Bin::Add, off_v, bs_c)
            };
            if sh == 0 {
                step_v
            } else {
                let sh_c = self.i32(sh);
                self.bin(bb_read, Bin::Shl, step_v, sh_c)
            }
        } else {
            let scaled = if plan.stride == 1 {
                off_v
            } else if plan.stride.is_power_of_two() {
                let sh_c = self.i32(plan.stride.trailing_zeros());
                self.bin(bb_read, Bin::Shl, off_v, sh_c)
            } else {
                let st_c = self.i32(plan.stride);
                self.bin(bb_read, Bin::Mul, off_v, st_c)
            };
            if plan.row_off0 == 0 {
                scaled
            } else {
                let r0_c = self.i32(plan.row_off0);
                self.bin(bb_read, Bin::Add, scaled, r0_c)
            }
        };

        let row_addr = self.bin(
            bb_read,
            if plan.row_is_or { Bin::Or } else { Bin::Add },
            plan.base,
            row_off_dyn,
        );

        let i32t = self.int(32);
        let op139 = self.i32(139);
        let undef_i32 = self.undef(i32t);
        let mask1 = self.i8(1);
        let align4 = self.i32(4);

        let mut loaded_vals = Vec::with_capacity(plan.lanes.len());
        for lane in &plan.lanes {
            let addr_j = if lane.lane_delta == 0 {
                row_addr
            } else {
                let d_c = self.i32(lane.lane_delta);
                self.bin(bb_read, Bin::Add, row_addr, d_c)
            };
            let ld = self.call(
                bb_read,
                V::Func(lane.func_id),
                vec![op139, plan.handle, addr_j, undef_i32, mask1, align4],
            );
            let ex = self.extract(bb_read, ld, 0);
            let val = if let Some(cty) = lane.cast_ty {
                self.cast(bb_read, Cast::Bitcast, ex, cty)
            } else {
                ex
            };
            loaded_vals.push(val);
        }
        self.blocks[bb_read].term = Some(Term::Br(bb_merge));

        // In `bb_merge`: emit 1 PHI per lane replacing `lane.final_inst`, attach `suffix` and `orig_term`.
        let mut repl: HashMap<u32, V> = HashMap::with_capacity(plan.lanes.len());
        for (lane, loaded_v) in plan.lanes.iter().zip(loaded_vals) {
            let phi_ty = self.insts[lane.final_inst as usize].ty;
            let phi_idx = self.insts.len() as u32;
            self.insts.push(Inst {
                ty: phi_ty,
                op: Op::Phi(vec![(lane.seed, b), (loaded_v, bb_read)]),
            });
            self.blocks[bb_merge].phis.push(phi_idx);
            repl.insert(lane.final_inst, V::Inst(phi_idx));
        }
        self.blocks[bb_merge].body = suffix;
        self.blocks[bb_merge].term = Some(orig_term);

        // Update all PHI incoming predecessor labels `b -> bb_merge` in every successor of `orig_term`
        // (including `b` itself when `b` was a self-backedge loop!).
        for &succ in successors(Some(orig_term)).iter() {
            for &p in &self.blocks[succ].phis {
                if let Op::Phi(inc) = &mut self.insts[p as usize].op {
                    for (_, pred_b) in inc.iter_mut() {
                        if *pred_b == b {
                            *pred_b = bb_merge;
                        }
                    }
                }
            }
        }

        // Replace every use of each `lane.final_inst` with its new PHI across the module.
        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut self.insts[i as usize].op, |v| {
                    if let V::Inst(vi) = v
                        && let Some(&nv) = repl.get(&vi)
                    {
                        nv
                    } else {
                        v
                    }
                });
            }
        }
        for blk in &mut self.blocks {
            if let Some(Term::CondBr(V::Inst(c), t, f)) = blk.term
                && let Some(&nv) = repl.get(&c)
            {
                blk.term = Some(Term::CondBr(nv, t, f));
            }
        }
        repl
    }

    /// Phase 2: High-pressure single-dominator RO data-load sinking (`min_live_insts` gate).
    pub(crate) fn sink_single_dom_ro_loads_with_min(&mut self, min_live_insts: usize) -> usize {
        let tree = self.dominator_tree();
        let n_blocks = self.blocks.len();
        if n_blocks <= 1 {
            return 0;
        }
        let live_insts: usize = tree
            .order
            .iter()
            .map(|&b| self.blocks[b].phis.len() + self.blocks[b].body.len())
            .sum();
        if live_insts < min_live_insts {
            return 0;
        }

        let (loops_of, _) = compute_natural_loops(self, &tree);

        let mut ro_raw_handles = HashSet::new();
        let mut ro_any_handles = HashSet::new();
        for i in 0..self.insts.len() {
            let v = V::Inst(i as u32);
            if self.is_ro_raw_srv(v) {
                ro_raw_handles.insert(v);
                ro_any_handles.insert(v);
            } else if self.is_ro_annotated_handle(v) {
                ro_any_handles.insert(v);
            }
        }
        if ro_any_handles.is_empty() {
            return 0;
        }

        let mut def_bb = vec![usize::MAX; self.insts.len()];
        let mut def_pos = vec![0usize; self.insts.len()];
        let mut lin = vec![0usize; self.insts.len()];
        let mut is_phi = vec![false; self.insts.len()];
        let mut users: Vec<Vec<u32>> = vec![Vec::new(); self.insts.len()];
        let mut term_uses: Vec<Vec<usize>> = vec![Vec::new(); self.insts.len()];
        let mut blk_has_write = vec![false; n_blocks];
        let mut first_write = vec![usize::MAX; n_blocks];
        let mut last_write = vec![0usize; n_blocks];
        let mut blk_first_lin = vec![0usize; n_blocks];

        let mut cursor = 0usize;
        for &b in &tree.order {
            blk_first_lin[b] = cursor;
            let blk = &self.blocks[b];
            for &p in &blk.phis {
                def_bb[p as usize] = b;
                is_phi[p as usize] = true;
                lin[p as usize] = cursor;
                cursor += 1;
                for_each_operand(&self.insts[p as usize].op, |v| {
                    if let V::Inst(u) = v {
                        users[u as usize].push(p);
                    }
                });
            }
            for (pos, &i) in blk.body.iter().enumerate() {
                def_bb[i as usize] = b;
                def_pos[i as usize] = pos;
                lin[i as usize] = cursor;
                cursor += 1;
                if self.may_write_buffer_mem(i) {
                    blk_has_write[b] = true;
                    if first_write[b] == usize::MAX {
                        first_write[b] = pos;
                    }
                    last_write[b] = pos;
                }
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(u) = v {
                        users[u as usize].push(i);
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(c), ..)) = blk.term {
                term_uses[c as usize].push(b);
            }
        }

        // Cache `(def_b, target_b) -> can_bypass` queries.
        let mut bypass_cache: HashMap<(usize, usize), bool> = HashMap::new();
        let mut moved_from: HashMap<usize, HashSet<u32>> = HashMap::new();
        let mut insert_into: HashMap<usize, Vec<u32>> = HashMap::new();
        let mut claimed_addrs: HashSet<u32> = HashSet::new();
        let mut sunk_count = 0usize;

        for &def_b in &tree.order {
            for &ld in &self.blocks[def_b].body {
                let Op::Call(fid, args) = &self.insts[ld as usize].op else {
                    continue;
                };
                let name = self.funcs[*fid as usize].name.as_str();
                let is_raw = name == "dx.op.rawBufferLoad.f32" || name == "dx.op.rawBufferLoad.i32";
                let is_typed = !is_raw
                    && (name == "dx.op.bufferLoad.f32" || name == "dx.op.bufferLoad.i32");
                if (!is_raw || args.len() < 6) && (!is_typed || args.len() < 4) {
                    continue;
                }
                let handle = args[1];
                let addr = args[2];
                if is_raw && !ro_raw_handles.contains(&handle) {
                    continue;
                }
                if is_typed && !ro_any_handles.contains(&handle) {
                    continue;
                }
                // Dead-End N1 / Uniform Preamble & VIEW_STRIDES protection:
                // Never sink Block-0 constant-offset loads or `VIEW_STRIDES` table reads.
                if (def_b == 0 && self.int_value(addr).is_some()) || self.is_stride_table(handle) {
                    continue;
                }
                if term_uses[ld as usize].contains(&def_b) || users[ld as usize].is_empty() {
                    continue;
                }

                // Cluster: `ld` -> all `extractvalue(ld, _)` in `def_b` -> optional single-use `bitcast` in `def_b`.
                let mut extracts: Vec<u32> = Vec::new();
                let mut ok_cluster = true;
                for &u in &users[ld as usize] {
                    if def_bb[u as usize] != def_b
                        || is_phi[u as usize]
                        || !matches!(self.insts[u as usize].op, Op::Extract(V::Inst(src), _) if src == ld)
                    {
                        ok_cluster = false;
                        break;
                    }
                    extracts.push(u);
                }
                if !ok_cluster || extracts.is_empty() {
                    continue;
                }
                extracts.sort_by_key(|&u| def_pos[u as usize]);
                extracts.dedup();

                let mut casts: Vec<u32> = Vec::new();
                let mut outputs: Vec<u32> = Vec::new();
                for &ex in &extracts {
                    if term_uses[ex as usize].is_empty() && users[ex as usize].len() == 1 {
                        let u = users[ex as usize][0];
                        if def_bb[u as usize] == def_b
                            && !is_phi[u as usize]
                            && matches!(
                                self.insts[u as usize].op,
                                Op::Cast(Cast::Bitcast, V::Inst(src)) if src == ex
                            )
                        {
                            casts.push(u);
                            outputs.push(u);
                            continue;
                        }
                    }
                    outputs.push(ex);
                }
                casts.sort_by_key(|&u| def_pos[u as usize]);

                // Collect effective use blocks of all outputs (for PHI uses, use the incoming predecessor!).
                let mut eff_blocks: Vec<usize> = Vec::new();
                let mut used_in_def_b = false;
                for &out_i in &outputs {
                    for &tb in &term_uses[out_i as usize] {
                        if tb == def_b {
                            used_in_def_b = true;
                            break;
                        }
                        eff_blocks.push(tb);
                    }
                    if used_in_def_b {
                        break;
                    }
                    for &u in &users[out_i as usize] {
                        let ub = def_bb[u as usize];
                        if ub == usize::MAX {
                            continue;
                        }
                        if is_phi[u as usize] {
                            if let Op::Phi(inc) = &self.insts[u as usize].op {
                                for &(iv, pred_b) in inc {
                                    if iv == V::Inst(out_i) {
                                        if pred_b == def_b {
                                            used_in_def_b = true;
                                            break;
                                        }
                                        eff_blocks.push(pred_b);
                                    }
                                }
                            }
                        } else if ub == def_b {
                            used_in_def_b = true;
                            break;
                        } else {
                            eff_blocks.push(ub);
                        }
                        if used_in_def_b {
                            break;
                        }
                    }
                    if used_in_def_b {
                        break;
                    }
                }
                if used_in_def_b || eff_blocks.is_empty() {
                    continue;
                }

                // Compute lowest common dominator `target_b` of all effective use blocks.
                let mut target_b = eff_blocks[0];
                for &eb in &eff_blocks[1..] {
                    target_b = dom_lca(&tree, target_b, eb);
                    if target_b == usize::MAX || target_b == def_b {
                        break;
                    }
                }
                if target_b == usize::MAX
                    || target_b == def_b
                    || !dom_check(&tree, def_b, target_b)
                {
                    continue;
                }

                // Strictly NEVER sink into a deeper or sibling loop nest.
                if !loops_of[target_b].iter().all(|h| loops_of[def_b].contains(h)) {
                    continue;
                }

                // Alias guard: zero intervening buffer stores / atomics / UAV barriers.
                if has_intervening_buf_write(
                    &tree,
                    &blk_has_write,
                    &first_write,
                    &last_write,
                    def_b,
                    def_pos[ld as usize],
                    target_b,
                    0,
                ) {
                    continue;
                }

                // Optional single-use pure address offset `add(base, c)` / `or(base, c)` in `def_b`.
                let mut sink_addr: Option<(u32, V)> = None;
                if let V::Inst(ai) = addr
                    && def_bb[ai as usize] == def_b
                    && !is_phi[ai as usize]
                    && !claimed_addrs.contains(&ai)
                    && term_uses[ai as usize].is_empty()
                    && users[ai as usize] == [ld]
                    && let Op::Bin(Bin::Add | Bin::Or, x, y) = self.insts[ai as usize].op
                {
                    if self.int_value(y).is_some() {
                        sink_addr = Some((ai, x));
                    } else if self.int_value(x).is_some() {
                        sink_addr = Some((ai, y));
                    }
                }

                // Profitability guard: sink if genuinely conditional (`!post_dom`), OR multi-lane
                // (`extracts.len() >= 2`), OR distant shared-base address (`span >= 64`).
                let is_conditional = *bypass_cache
                    .entry((def_b, target_b))
                    .or_insert_with(|| can_bypass_target(self, def_b, target_b));
                let span = blk_first_lin[target_b].saturating_sub(lin[ld as usize]);
                let shared_base_win = sink_addr.is_some_and(|(_, base_v)| {
                    span >= SINK_MIN_SPAN_INSTS
                        && matches!(base_v, V::Inst(bi) if users[bi as usize].len() >= 2)
                });
                if !is_conditional && extracts.len() < 2 && !shared_base_win {
                    continue;
                }

                // Record cluster move (preserving exact dependency order: addr -> ld -> extracts -> casts).
                let rm = moved_from.entry(def_b).or_default();
                let ins = insert_into.entry(target_b).or_default();
                if let Some((ai, _)) = sink_addr {
                    claimed_addrs.insert(ai);
                    rm.insert(ai);
                    ins.push(ai);
                }
                rm.insert(ld);
                ins.push(ld);
                for &ex in &extracts {
                    rm.insert(ex);
                    ins.push(ex);
                }
                for &bc in &casts {
                    rm.insert(bc);
                    ins.push(bc);
                }
                sunk_count += 1;
            }
        }

        if sunk_count == 0 {
            return 0;
        }

        for (def_b, rm) in moved_from {
            self.blocks[def_b].body.retain(|i| !rm.contains(i));
        }
        for (target_b, mut ins) in insert_into {
            ins.extend(std::mem::take(&mut self.blocks[target_b].body));
            self.blocks[target_b].body = ins;
        }
        sunk_count
    }

    /// Recursive runtime address peel (`depth <= 8`): peels nested `Add(x, c)` and
    /// `u32_bounds_with_threads`-proven bit-disjoint `Or(x, c)` into `(base, offset)`.
    fn peel_addr_v2(&self, mut a: V, threads: Option<[u32; 3]>) -> Option<(V, u32)> {
        if self.int_value(a).is_some() {
            return None;
        }
        let mut total_off = 0u32;
        for _ in 0..8 {
            let V::Inst(idx) = a else { break };
            match self.insts[idx as usize].op {
                Op::Bin(Bin::Add, x, y) => {
                    if let Some(c) = self.int_value(y) {
                        total_off = total_off.wrapping_add(c as u32);
                        a = x;
                        continue;
                    }
                    if let Some(c) = self.int_value(x) {
                        total_off = total_off.wrapping_add(c as u32);
                        a = y;
                        continue;
                    }
                }
                Op::Bin(Bin::Or, x, y) => {
                    if let Some(c) = self.int_value(y) {
                        let c = c as u32;
                        if (self.u32_bounds_with_threads(x, threads).1 & c) == c {
                            total_off = total_off.wrapping_add(c);
                            a = x;
                            continue;
                        }
                    }
                    if let Some(c) = self.int_value(x) {
                        let c = c as u32;
                        if (self.u32_bounds_with_threads(y, threads).1 & c) == c {
                            total_off = total_off.wrapping_add(c);
                            a = y;
                            continue;
                        }
                    }
                }
                _ => {}
            }
            break;
        }
        Some((a, total_off))
    }

    /// Decodes a table cell address for `W4-6B` v2 into `(base, row_off, lane_delta, row_is_or)`:
    /// - Bare `base` (`row_off = 0, lane_delta = 0, row_is_or = false`),
    /// - Nested `Add` / bit-disjoint `Or` (`row_off = peeled_off, lane_delta = 0, row_is_or = false`),
    /// - `Add(Or(base, row_c), lane_delta)` with unproven `base` alignment (`row_is_or = true`).
    fn decode_table_addr_v2(
        &self,
        addr: V,
        threads: Option<[u32; 3]>,
    ) -> Option<(V, u32, u32, bool)> {
        let (rem, peeled_off) = self.peel_addr_v2(addr, threads)?;
        if let V::Inst(ri) = rem
            && let Op::Bin(Bin::Or, x, y) = self.insts[ri as usize].op
        {
            if let Some(c) = self.int_value(y) {
                if self.int_value(x).is_none() {
                    return Some((x, c as u32, peeled_off, true));
                }
            } else if let Some(c) = self.int_value(x)
                && self.int_value(y).is_none()
            {
                return Some((y, c as u32, peeled_off, true));
            }
        }
        Some((rem, peeled_off, 0, false))
    }

    /// Decodes `[bitcast] -> extractvalue(ld, 0) -> rawBufferLoad.{f32,i32}(mask=1, align=4)` using `decode_table_addr_v2`.
    fn decode_table_entry_v2(
        &self,
        val: V,
        ro_handles: &HashSet<V>,
        threads: Option<[u32; 3]>,
    ) -> Option<TableEntry> {
        let V::Inst(mut cur) = val else { return None };
        let mut cast_ty = None;
        if let Op::Cast(Cast::Bitcast, src) = self.insts[cur as usize].op {
            cast_ty = Some(self.insts[cur as usize].ty);
            let V::Inst(si) = src else { return None };
            cur = si;
        }
        let Op::Extract(V::Inst(ld), 0) = self.insts[cur as usize].op else {
            return None;
        };
        let Op::Call(fid, args) = &self.insts[ld as usize].op else {
            return None;
        };
        let name = self.funcs[*fid as usize].name.as_str();
        if (name != "dx.op.rawBufferLoad.f32" && name != "dx.op.rawBufferLoad.i32")
            || args.len() != 6
        {
            return None;
        }
        let handle = args[1];
        if !ro_handles.contains(&handle) {
            return None;
        }
        if !self.is_undef(args[3])
            || self.int_value(args[4]) != Some(1)
            || self.int_value(args[5]) != Some(4)
        {
            return None;
        }
        let (base, row_off, lane_delta, row_is_or) = self.decode_table_addr_v2(args[2], threads)?;
        Some(TableEntry {
            load_inst: ld,
            extract_inst: cur,
            func_id: *fid,
            handle,
            base,
            row_off,
            lane_delta,
            row_is_or,
            cast_ty,
        })
    }

    /// `W4-6B` Phase 1 v2: Generalized loop + non-loop + wide-layer (`W <= 32`) + zero-branch in-place table-mux sinking.
    pub(crate) fn sink_table_mux_v2(&mut self, threads: Option<[u32; 3]>) -> usize {
        let mut total_rewritten = 0usize;
        for _round in 0..MAX_MUX_ROUNDS_V2 {
            let tree = self.dominator_tree();
            let n_blocks = self.blocks.len();
            let (loops_of, loop_bodies) = compute_natural_loops(self, &tree);

            let mut ro_handles = HashSet::new();
            for i in 0..self.insts.len() {
                let v = V::Inst(i as u32);
                if self.is_ro_raw_srv(v) {
                    ro_handles.insert(v);
                }
            }
            if ro_handles.is_empty() {
                break;
            }

            let mut def_bb = vec![usize::MAX; self.insts.len()];
            let mut def_pos = vec![0usize; self.insts.len()];
            let mut is_phi = vec![false; self.insts.len()];
            let mut users: Vec<Vec<u32>> = vec![Vec::new(); self.insts.len()];
            let mut term_used = vec![false; self.insts.len()];
            let mut blk_has_write = vec![false; n_blocks];
            let mut first_write = vec![usize::MAX; n_blocks];
            let mut last_write = vec![0usize; n_blocks];
            let mut write_positions: Vec<Vec<usize>> = vec![Vec::new(); n_blocks];

            for &b in &tree.order {
                let blk = &self.blocks[b];
                for &p in &blk.phis {
                    def_bb[p as usize] = b;
                    is_phi[p as usize] = true;
                    for_each_operand(&self.insts[p as usize].op, |v| {
                        if let V::Inst(u) = v {
                            users[u as usize].push(p);
                        }
                    });
                }
                for (pos, &i) in blk.body.iter().enumerate() {
                    def_bb[i as usize] = b;
                    def_pos[i as usize] = pos;
                    if self.may_write_buffer_mem(i) {
                        blk_has_write[b] = true;
                        if first_write[b] == usize::MAX {
                            first_write[b] = pos;
                        }
                        last_write[b] = pos;
                        write_positions[b].push(pos);
                    }
                    for_each_operand(&self.insts[i as usize].op, |v| {
                        if let V::Inst(u) = v {
                            users[u as usize].push(i);
                        }
                    });
                }
                if let Some(Term::CondBr(V::Inst(c), ..)) = blk.term {
                    term_used[c as usize] = true;
                }
            }

            // Collect ALL valid mux plans across both loop and non-loop blocks so cross-block
            // shared tables (`bb=entry` -> loop + non-loop arms) see 100% of their consumers.
            let mut candidates: Vec<MuxPlanV2> = Vec::new();
            for &b in &tree.order {
                let mut by_idx: HashMap<V, Vec<(u32, u32)>> = HashMap::new();
                for &i in &self.blocks[b].body {
                    let Op::Cmp(pred::EQ, lhs, rhs) = self.insts[i as usize].op else {
                        continue;
                    };
                    let (idx_v, k_opt) = if let Some(c) = self.int_value(rhs) {
                        (lhs, u32::try_from(c).ok())
                    } else if let Some(c) = self.int_value(lhs) {
                        (rhs, u32::try_from(c).ok())
                    } else {
                        continue;
                    };
                    let Some(k) = k_opt else { continue };
                    if k > 64 {
                        continue;
                    }
                    if self.types[self.type_of(idx_v).0 as usize] != TypeDef::Int(32) {
                        continue;
                    }
                    by_idx.entry(idx_v).or_default().push((k, i));
                }
                if by_idx.is_empty() {
                    continue;
                }

                let mut claimed_sels_in_b: HashSet<u32> = HashSet::new();
                let mut idx_keys: Vec<V> = by_idx.keys().copied().collect();
                idx_keys.sort();
                for idx_v in idx_keys {
                    let mut pairs = by_idx.remove(&idx_v).unwrap();
                    pairs.sort_by_key(|&(k, cmp_i)| (k, def_pos[cmp_i as usize]));
                    // Deduplicate identical keys `k` by keeping the predicate with `Select` users in `b`.
                    let mut key_map: Vec<(u32, u32)> = Vec::new();
                    for (k, cmp_i) in pairs {
                        if let Some(last) = key_map.last_mut()
                            && last.0 == k
                        {
                            let prev_sels = users[last.1 as usize]
                                .iter()
                                .filter(|&&u| def_bb[u as usize] == b && !is_phi[u as usize])
                                .count();
                            let cur_sels = users[cmp_i as usize]
                                .iter()
                                .filter(|&&u| def_bb[u as usize] == b && !is_phi[u as usize])
                                .count();
                            if cur_sels > prev_sels {
                                last.1 = cmp_i;
                            }
                            continue;
                        }
                        key_map.push((k, cmp_i));
                    }
                    if key_map.len() < 3 {
                        continue;
                    }

                    let idx_ub = self.u32_bounds_with_threads(idx_v, threads).0;
                    let mut run_start = 0usize;
                    while run_start < key_map.len() {
                        let mut run_end = run_start + 1;
                        while run_end < key_map.len()
                            && key_map[run_end].0 == key_map[run_end - 1].0 + 1
                        {
                            run_end += 1;
                        }
                        let run = &key_map[run_start..run_end];
                        run_start = run_end;
                        if run.len() < 3 {
                            continue;
                        }

                        self.collect_mux_plans_for_run_v2(
                            b,
                            idx_v,
                            idx_ub,
                            run,
                            threads,
                            &tree,
                            &loops_of,
                            &loop_bodies,
                            &ro_handles,
                            &def_bb,
                            &def_pos,
                            &is_phi,
                            &users,
                            &term_used,
                            &blk_has_write,
                            &first_write,
                            &last_write,
                            &write_positions,
                            &mut claimed_sels_in_b,
                            &mut candidates,
                        );
                    }
                }
            }

            if candidates.is_empty() {
                break;
            }

            // Fixed-point `all_dead` filter across all candidates globally.
            let mut active = vec![true; candidates.len()];
            loop {
                let mut mux_drops: HashSet<u32> = HashSet::new();
                for (ci, plan) in candidates.iter().enumerate() {
                    if active[ci] {
                        mux_drops.extend(plan.drop_set.iter().copied());
                    }
                }
                let mut changed = false;
                for (ci, plan) in candidates.iter().enumerate() {
                    if !active[ci] {
                        continue;
                    }
                    let all_dead = plan.table_vals.iter().all(|&(tv, ex_i, ld_i)| {
                        let tv_ok = !term_used[tv as usize]
                            && users[tv as usize].iter().all(|u| mux_drops.contains(u));
                        let ex_ok = ex_i == tv
                            || (!term_used[ex_i as usize]
                                && users[ex_i as usize]
                                    .iter()
                                    .all(|&u| u == tv || mux_drops.contains(&u)));
                        let ld_ok = !term_used[ld_i as usize]
                            && users[ld_i as usize].iter().all(|&u| u == ex_i);
                        tv_ok && ex_ok && ld_ok
                    });
                    if !all_dead {
                        active[ci] = false;
                        changed = true;
                    }
                }
                if !changed {
                    break;
                }
            }

            let surviving: Vec<usize> = (0..candidates.len()).filter(|&i| active[i]).collect();
            if surviving.is_empty() {
                break;
            }

            // Group surviving plans into connected components of shared `load_inst`s so coupled
            // multi-arm plans commit atomically while applying at most 1 plan per block per round.
            let mut parent: Vec<usize> = (0..candidates.len()).collect();
            fn uf_find(p: &mut [usize], mut x: usize) -> usize {
                while p[x] != x {
                    p[x] = p[p[x]];
                    x = p[x];
                }
                x
            }
            let mut ld_owner: HashMap<u32, usize> = HashMap::new();
            for &ci in &surviving {
                for &(_, _, ld_i) in &candidates[ci].table_vals {
                    if let Some(&other) = ld_owner.get(&ld_i) {
                        let ra = uf_find(&mut parent, ci);
                        let rb = uf_find(&mut parent, other);
                        if ra != rb {
                            parent[rb] = ra;
                        }
                    } else {
                        ld_owner.insert(ld_i, ci);
                    }
                }
            }
            let mut comp_map: HashMap<usize, Vec<usize>> = HashMap::new();
            for &ci in &surviving {
                let r = uf_find(&mut parent, ci);
                comp_map.entry(r).or_default().push(ci);
            }
            let mut comps: Vec<Vec<usize>> = comp_map.into_values().collect();
            for c in &mut comps {
                c.sort_unstable();
            }
            // Prefer largest total eliminated table entries first, tie-broken deterministically.
            comps.sort_by(|a, b| {
                let wa: usize = a.iter().map(|&i| candidates[i].table_vals.len()).sum();
                let wb: usize = b.iter().map(|&i| candidates[i].table_vals.len()).sum();
                wb.cmp(&wa).then_with(|| a[0].cmp(&b[0]))
            });

            let mut chosen_set: HashSet<usize> = HashSet::new();
            let mut claimed_blocks: HashSet<usize> = HashSet::new();
            for comp in &comps {
                let mut comp_blocks: HashSet<usize> = HashSet::with_capacity(comp.len());
                let distinct_and_free = comp.iter().all(|&ci| {
                    let blk = candidates[ci].block;
                    !claimed_blocks.contains(&blk) && comp_blocks.insert(blk)
                });
                if distinct_and_free {
                    for &ci in comp {
                        claimed_blocks.insert(candidates[ci].block);
                        chosen_set.insert(ci);
                    }
                }
            }
            // Fallback when a single block contains >= 2 plans sharing the exact same hoisted loads:
            // pick 1 plan per block in the top component (preferring `in_place`, else latest position).
            if chosen_set.is_empty()
                && let Some(comp) = comps.first()
            {
                let mut by_blk: HashMap<usize, Vec<usize>> = HashMap::new();
                for &ci in comp {
                    by_blk.entry(candidates[ci].block).or_default().push(ci);
                }
                for (_, mut cis) in by_blk {
                    cis.sort_by_key(|&ci| {
                        let p = &candidates[ci];
                        let min_pos = p
                            .drop_set
                            .iter()
                            .map(|&s| def_pos[s as usize])
                            .min()
                            .unwrap_or(0);
                        (usize::from(p.in_place), min_pos)
                    });
                    if let Some(&best_ci) = cis.last() {
                        chosen_set.insert(best_ci);
                    }
                }
            }
            if chosen_set.is_empty() {
                break;
            }

            let committed: Vec<MuxPlanV2> = candidates
                .into_iter()
                .enumerate()
                .filter_map(|(ci, p)| chosen_set.contains(&ci).then_some(p))
                .collect();

            let mut global_repl: HashMap<u32, V> = HashMap::new();
            for mut plan in committed {
                let resolve_v = |v: V, map: &HashMap<u32, V>| -> V {
                    let mut cur = v;
                    while let V::Inst(i) = cur {
                        match map.get(&i) {
                            Some(&nv) => cur = nv,
                            None => break,
                        }
                    }
                    cur
                };
                plan.idx_v = resolve_v(plan.idx_v, &global_repl);
                plan.handle = resolve_v(plan.handle, &global_repl);
                plan.base = resolve_v(plan.base, &global_repl);
                for lane in &mut plan.lanes {
                    lane.seed = resolve_v(lane.seed, &global_repl);
                }
                let plan_repl = self.apply_mux_plan_v2(plan, &def_bb, &def_pos, &is_phi);
                global_repl.extend(plan_repl);
                total_rewritten += 1;
            }
            self.optimise(DEAD);
        }
        total_rewritten
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_mux_plans_for_run_v2(
        &self,
        b: usize,
        idx_v: V,
        idx_ub: u32,
        run: &[(u32, u32)],
        threads: Option<[u32; 3]>,
        tree: &Tree,
        loops_of: &[Vec<usize>],
        loop_bodies: &HashMap<usize, HashSet<usize>>,
        ro_handles: &HashSet<V>,
        def_bb: &[usize],
        def_pos: &[usize],
        is_phi: &[bool],
        users: &[Vec<u32>],
        term_used: &[bool],
        blk_has_write: &[bool],
        first_write: &[usize],
        last_write: &[usize],
        write_positions: &[Vec<usize>],
        claimed_sels_in_b: &mut HashSet<u32>,
        out_plans: &mut Vec<MuxPlanV2>,
    ) {
        let mut traced: Vec<TracedChainV2> = Vec::new();

        for start_m in 0..run.len() {
            if start_m + 3 > run.len() {
                break;
            }
            let (k_start, start_cmp) = run[start_m];
            let mut start_sels: Vec<(u32, V, V)> = Vec::new();
            for &u in &users[start_cmp as usize] {
                if def_bb[u as usize] != b || is_phi[u as usize] || claimed_sels_in_b.contains(&u) {
                    continue;
                }
                if let Op::Select(c, t_v, f_v) = self.insts[u as usize].op
                    && c == V::Inst(start_cmp)
                {
                    start_sels.push((u, t_v, f_v));
                }
            }
            start_sels.sort_by_key(|&(u, _, _)| def_pos[u as usize]);

            for (sel0, tv0, seed) in start_sels {
                if claimed_sels_in_b.contains(&sel0) {
                    continue;
                }
                let V::Inst(tv0_i) = tv0 else { continue };
                let Some(mut e0) = self.decode_table_entry_v2(tv0, ro_handles, threads) else {
                    continue;
                };
                if e0.lane_delta >= 4096 {
                    continue;
                }

                // Step 1 (`start_m + 1`) determines `stride` and optional `k=0` bare-`base` -> `Or` normalization.
                if term_used[sel0 as usize] || users[sel0 as usize].len() != 1 {
                    continue;
                }
                let sel1 = users[sel0 as usize][0];
                if def_bb[sel1 as usize] != b
                    || is_phi[sel1 as usize]
                    || claimed_sels_in_b.contains(&sel1)
                {
                    continue;
                }
                let Op::Select(c1, tv1, fv1) = self.insts[sel1 as usize].op else {
                    continue;
                };
                if c1 != V::Inst(run[start_m + 1].1) || fv1 != V::Inst(sel0) {
                    continue;
                }
                let V::Inst(tv1_i) = tv1 else { continue };
                let Some(e1) = self.decode_table_entry_v2(tv1, ro_handles, threads) else {
                    continue;
                };
                if e1.handle != e0.handle
                    || e1.base != e0.base
                    || e1.func_id != e0.func_id
                    || e1.cast_ty != e0.cast_ty
                    || e1.lane_delta >= 4096
                {
                    continue;
                }

                // Normalize `(k = 0: base + d, k >= 1: (base | stride*k) + d)` to `row_is_or = true, row_off0 = 0, lane_delta = d`.
                if k_start == 0
                    && !e0.row_is_or
                    && e0.lane_delta == 0
                    && e1.row_is_or
                    && e1.row_off > 0
                    && e0.row_off == e1.lane_delta
                {
                    e0.row_is_or = true;
                    e0.lane_delta = e0.row_off;
                    e0.row_off = 0;
                }

                if e1.row_is_or != e0.row_is_or || e1.lane_delta != e0.lane_delta {
                    continue;
                }
                let Some(stride) = e1.row_off.checked_sub(e0.row_off) else {
                    continue;
                };
                if stride == 0 || stride > 4096 {
                    continue;
                }

                let mut sels = vec![sel0, sel1];
                let mut table_vals = vec![
                    (tv0_i, e0.extract_inst, e0.load_inst),
                    (tv1_i, e1.extract_inst, e1.load_inst),
                ];

                // Greedily extend through `offset = 2 .. run.len() - start_m`.
                let mut cur_sel = sel1;
                for offset in 2..(run.len() - start_m) {
                    if term_used[cur_sel as usize] || users[cur_sel as usize].len() != 1 {
                        break;
                    }
                    let next_sel = users[cur_sel as usize][0];
                    if def_bb[next_sel as usize] != b
                        || is_phi[next_sel as usize]
                        || claimed_sels_in_b.contains(&next_sel)
                    {
                        break;
                    }
                    let Op::Select(cn, tvn, fvn) = self.insts[next_sel as usize].op else {
                        break;
                    };
                    if cn != V::Inst(run[start_m + offset].1) || fvn != V::Inst(cur_sel) {
                        break;
                    }
                    let V::Inst(tvn_i) = tvn else { break };
                    let Some(en) = self.decode_table_entry_v2(tvn, ro_handles, threads) else {
                        break;
                    };
                    let Some(expected_off) = stride
                        .checked_mul(offset as u32)
                        .and_then(|s| e0.row_off.checked_add(s))
                    else {
                        break;
                    };
                    if en.handle != e0.handle
                        || en.base != e0.base
                        || en.row_is_or != e0.row_is_or
                        || en.row_off != expected_off
                        || en.lane_delta != e0.lane_delta
                        || en.func_id != e0.func_id
                        || en.cast_ty != e0.cast_ty
                    {
                        break;
                    }
                    sels.push(next_sel);
                    table_vals.push((tvn_i, en.extract_inst, en.load_inst));
                    cur_sel = next_sel;
                }

                if sels.len() < 3 {
                    continue;
                }

                // Check whether `seed` decodes to Row 0 (`k = 0`) at `e0.row_off - stride` when `k_start == 1`.
                let mut seed_row0_load = None;
                if k_start == 1
                    && let Some(expected_seed_off) = e0.row_off.checked_sub(stride)
                    && let Some(se) = self.decode_table_entry_v2(seed, ro_handles, threads)
                    && se.handle == e0.handle
                    && se.base == e0.base
                    && se.func_id == e0.func_id
                    && se.cast_ty == e0.cast_ty
                {
                    let addr_matches = if !e0.row_is_or {
                        !se.row_is_or && se.lane_delta == 0 && se.row_off == expected_seed_off
                    } else {
                        (se.row_is_or
                            && se.row_off == expected_seed_off
                            && se.lane_delta == e0.lane_delta)
                            || (expected_seed_off == 0
                                && !se.row_is_or
                                && se.lane_delta == 0
                                && se.row_off == e0.lane_delta)
                    };
                    if addr_matches {
                        seed_row0_load = Some(se.load_inst);
                    }
                }

                for &s in &sels {
                    claimed_sels_in_b.insert(s);
                }
                let k_count = sels.len() as u32;
                traced.push(TracedChainV2 {
                    k_start,
                    k_count,
                    handle: e0.handle,
                    base: e0.base,
                    row_is_or: e0.row_is_or,
                    stride,
                    row_off0: e0.row_off,
                    lane_delta: e0.lane_delta,
                    seed,
                    seed_row0_load,
                    func_id: e0.func_id,
                    cast_ty: e0.cast_ty,
                    first_sel_pos: def_pos[sel0 as usize],
                    final_inst: cur_sel,
                    sels,
                    table_vals,
                });
            }
        }

        if traced.is_empty() {
            return;
        }

        // Bucket compatible chains sharing `(k_start, k_count, handle, base, row_is_or, stride, opt_or_off0, can_try_row0)`.
        type BucketKey = (u32, u32, V, V, bool, u32, Option<u32>, bool);
        let mut buckets: HashMap<BucketKey, Vec<TracedChainV2>> = HashMap::new();
        for c in traced {
            let can_try_row0 =
                c.k_start == 1 && idx_ub <= c.k_count && c.seed_row0_load.is_some();
            let key: BucketKey = (
                c.k_start,
                c.k_count,
                c.handle,
                c.base,
                c.row_is_or,
                c.stride,
                c.row_is_or.then_some(c.row_off0),
                can_try_row0,
            );
            buckets.entry(key).or_default().push(c);
        }

        let mut bucket_list: Vec<(BucketKey, Vec<TracedChainV2>)> = buckets.into_iter().collect();
        bucket_list.sort_by_key(|(_, cs)| cs.iter().map(|c| c.first_sel_pos).min().unwrap_or(0));

        for (_, mut cs) in bucket_list {
            if cs[0].row_is_or {
                cs.sort_by_key(|c| (c.first_sel_pos, c.lane_delta));
            } else {
                cs.sort_by_key(|c| (c.row_off0, c.first_sel_pos));
            }

            let mut idx = 0usize;
            while idx < cs.len() {
                let base_off0 = cs[idx].row_off0;
                let mut end = idx + 1;
                while end < cs.len() && (end - idx) < MAX_MUX_LANES_V2 {
                    if !cs[idx].row_is_or && cs[end].row_off0.saturating_sub(base_off0) >= 4096 {
                        break;
                    }
                    end += 1;
                }
                let chunk = &cs[idx..end];
                idx = end;

                if let Some(plan) = self.build_grouped_mux_plan_v2(
                    b,
                    idx_v,
                    idx_ub,
                    chunk,
                    tree,
                    loops_of,
                    loop_bodies,
                    def_bb,
                    def_pos,
                    is_phi,
                    blk_has_write,
                    first_write,
                    last_write,
                    write_positions,
                ) {
                    out_plans.push(plan);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_grouped_mux_plan_v2(
        &self,
        b: usize,
        idx_v: V,
        idx_ub: u32,
        chunk: &[TracedChainV2],
        tree: &Tree,
        loops_of: &[Vec<usize>],
        loop_bodies: &HashMap<usize, HashSet<usize>>,
        def_bb: &[usize],
        def_pos: &[usize],
        is_phi: &[bool],
        blk_has_write: &[bool],
        first_write: &[usize],
        last_write: &[usize],
        write_positions: &[Vec<usize>],
    ) -> Option<MuxPlanV2> {
        let c0 = &chunk[0];
        let orig_k_start = c0.k_start;
        let orig_k_count = c0.k_count;
        let handle = c0.handle;
        let base = c0.base;
        let row_is_or = c0.row_is_or;
        let stride = c0.stride;
        let min_off0 = if row_is_or {
            c0.row_off0
        } else {
            chunk.iter().map(|c| c.row_off0).min()?
        };

        let mut drop_set: HashSet<u32> = HashSet::with_capacity(chunk.len() * orig_k_count as usize);
        let mut table_vals: Vec<(u32, u32, u32)> =
            Vec::with_capacity(chunk.len() * orig_k_count as usize);
        let mut lanes: Vec<MuxLane> = Vec::with_capacity(chunk.len());
        for c in chunk {
            let lane_delta = if row_is_or {
                c.lane_delta
            } else {
                c.row_off0.checked_sub(min_off0)?
            };
            if lane_delta >= 4096 {
                return None;
            }
            drop_set.extend(c.sels.iter().copied());
            table_vals.extend(c.table_vals.iter().copied());
            lanes.push(MuxLane {
                seed: c.seed,
                final_inst: c.final_inst,
                func_id: c.func_id,
                lane_delta,
                cast_ty: c.cast_ty,
            });
        }

        // Helper checking whether moving/re-issuing `ld_inst` at `(b, exec_pos)` is dominance- & alias-safe.
        let load_safe_at = |ld_inst: u32, exec_pos: usize| -> bool {
            let ld_b = def_bb[ld_inst as usize];
            if ld_b == usize::MAX || !dom_check(tree, ld_b, b) {
                return false;
            }
            if !loops_of[ld_b].iter().all(|h| loops_of[b].contains(h)) {
                return false;
            }
            for h in &loops_of[b] {
                if !loops_of[ld_b].contains(h)
                    && let Some(body) = loop_bodies.get(h)
                    && !body.iter().all(|&lb| !blk_has_write[lb])
                {
                    return false;
                }
            }
            let ld_pos = def_pos[ld_inst as usize];
            if ld_b == b {
                let (lo, hi) = if ld_pos <= exec_pos {
                    (ld_pos, exec_pos)
                } else {
                    (exec_pos, ld_pos)
                };
                !write_positions[b].iter().any(|&w| w >= lo && w <= hi)
            } else {
                !has_intervening_buf_write(
                    tree,
                    blk_has_write,
                    first_write,
                    last_write,
                    ld_b,
                    ld_pos,
                    b,
                    exec_pos,
                )
            }
        };

        // Try zero-branch In-Place Mode first whenever `idx_ub` proves `idx_v` always lands in the table!
        let insert_pos = lanes
            .iter()
            .map(|l| def_pos[l.final_inst as usize])
            .min()?;
        let inputs_avail_before_insert = [idx_v, handle, base].into_iter().all(|v| match v {
            V::Inst(vi) => {
                let vb = def_bb[vi as usize];
                if vb == usize::MAX {
                    false
                } else if vb == b {
                    is_phi[vi as usize]
                        || (!drop_set.contains(&vi) && def_pos[vi as usize] < insert_pos)
                } else {
                    dom_check(tree, vb, b)
                }
            }
            _ => true,
        });

        if inputs_avail_before_insert
            && table_vals
                .iter()
                .all(|&(_, _, ld_i)| load_safe_at(ld_i, insert_pos))
        {
            if orig_k_start == 0 && idx_ub < orig_k_count {
                return Some(MuxPlanV2 {
                    block: b,
                    idx_v,
                    k_start: 0,
                    k_count: orig_k_count,
                    handle,
                    base,
                    row_off0: min_off0,
                    stride,
                    row_is_or,
                    in_place: true,
                    lanes,
                    drop_set,
                    table_vals,
                });
            }
            if orig_k_start == 1
                && idx_ub <= orig_k_count
                && let Some(eff_row_off0) = min_off0.checked_sub(stride)
                && chunk
                    .iter()
                    .all(|c| c.seed_row0_load.is_some_and(|sld| load_safe_at(sld, insert_pos)))
            {
                return Some(MuxPlanV2 {
                    block: b,
                    idx_v,
                    k_start: 0,
                    k_count: orig_k_count + 1,
                    handle,
                    base,
                    row_off0: eff_row_off0,
                    stride,
                    row_is_or,
                    in_place: true,
                    lanes,
                    drop_set,
                    table_vals,
                });
            }
        }

        // Guarded Diamond Mode (`b -> bb_read / bb_merge` at `prefix_end`).
        let mut prefix_end = 0usize;
        for v in [idx_v, handle, base]
            .into_iter()
            .chain(lanes.iter().map(|l| l.seed))
        {
            if let V::Inst(vi) = v {
                let vb = def_bb[vi as usize];
                if vb == usize::MAX {
                    return None;
                }
                if vb == b {
                    if !is_phi[vi as usize] {
                        if drop_set.contains(&vi) {
                            return None;
                        }
                        prefix_end = prefix_end.max(def_pos[vi as usize] + 1);
                    }
                } else if !dom_check(tree, vb, b) {
                    return None;
                }
            }
        }

        for &inst_i in &self.blocks[b].body[..prefix_end] {
            if drop_set.contains(&inst_i) {
                return None;
            }
            let mut bad = false;
            for_each_operand(&self.insts[inst_i as usize].op, |v| {
                if let V::Inst(u) = v
                    && drop_set.contains(&u)
                {
                    bad = true;
                }
            });
            if bad {
                return None;
            }
        }

        if !table_vals
            .iter()
            .all(|&(_, _, ld_i)| load_safe_at(ld_i, prefix_end))
        {
            return None;
        }

        Some(MuxPlanV2 {
            block: b,
            idx_v,
            k_start: orig_k_start,
            k_count: orig_k_count,
            handle,
            base,
            row_off0: min_off0,
            stride,
            row_is_or,
            in_place: false,
            lanes,
            drop_set,
            table_vals,
        })
    }

    fn emit_dynamic_mux_loads_v2(&mut self, emit_bb: usize, plan: &MuxPlanV2, off_v: V) -> Vec<V> {
        let row_off_dyn = if plan.stride.is_power_of_two()
            && (plan.row_off0 & (plan.stride - 1)) == 0
        {
            let sh = plan.stride.trailing_zeros();
            let base_step = plan.row_off0 >> sh;
            let step_v = if base_step == 0 {
                off_v
            } else if base_step == plan.k_start {
                plan.idx_v
            } else if base_step > plan.k_start {
                let adj = self.i32(base_step - plan.k_start);
                self.bin(emit_bb, Bin::Add, plan.idx_v, adj)
            } else {
                let bs_c = self.i32(base_step);
                self.bin(emit_bb, Bin::Add, off_v, bs_c)
            };
            if sh == 0 {
                step_v
            } else {
                let sh_c = self.i32(sh);
                self.bin(emit_bb, Bin::Shl, step_v, sh_c)
            }
        } else {
            let scaled = if plan.stride == 1 {
                off_v
            } else if plan.stride.is_power_of_two() {
                let sh_c = self.i32(plan.stride.trailing_zeros());
                self.bin(emit_bb, Bin::Shl, off_v, sh_c)
            } else {
                let st_c = self.i32(plan.stride);
                self.bin(emit_bb, Bin::Mul, off_v, st_c)
            };
            if plan.row_off0 == 0 {
                scaled
            } else {
                let r0_c = self.i32(plan.row_off0);
                self.bin(emit_bb, Bin::Add, scaled, r0_c)
            }
        };

        let row_addr = self.bin(
            emit_bb,
            if plan.row_is_or { Bin::Or } else { Bin::Add },
            plan.base,
            row_off_dyn,
        );

        let i32t = self.int(32);
        let op139 = self.i32(139);
        let undef_i32 = self.undef(i32t);
        let mask1 = self.i8(1);
        let align4 = self.i32(4);

        let mut loaded_vals = Vec::with_capacity(plan.lanes.len());
        for lane in &plan.lanes {
            let addr_j = if lane.lane_delta == 0 {
                row_addr
            } else {
                let d_c = self.i32(lane.lane_delta);
                self.bin(emit_bb, Bin::Add, row_addr, d_c)
            };
            let ld = self.call(
                emit_bb,
                V::Func(lane.func_id),
                vec![op139, plan.handle, addr_j, undef_i32, mask1, align4],
            );
            let ex = self.extract(emit_bb, ld, 0);
            let val = if let Some(cty) = lane.cast_ty {
                self.cast(emit_bb, Cast::Bitcast, ex, cty)
            } else {
                ex
            };
            loaded_vals.push(val);
        }
        loaded_vals
    }

    fn apply_mux_plan_v2(
        &mut self,
        plan: MuxPlanV2,
        def_bb: &[usize],
        def_pos: &[usize],
        is_phi: &[bool],
    ) -> HashMap<u32, V> {
        let b = plan.block;
        let mut repl: HashMap<u32, V> = HashMap::with_capacity(plan.lanes.len());

        if plan.in_place {
            let insert_pos = plan
                .lanes
                .iter()
                .map(|l| def_pos[l.final_inst as usize])
                .min()
                .unwrap_or(0);
            let orig_body = std::mem::take(&mut self.blocks[b].body);
            let mut before = Vec::with_capacity(orig_body.len() + plan.lanes.len() * 4);
            let mut after = Vec::with_capacity(orig_body.len().saturating_sub(insert_pos));
            for (pos, inst_i) in orig_body.into_iter().enumerate() {
                if plan.drop_set.contains(&inst_i) {
                    continue;
                }
                if pos < insert_pos {
                    before.push(inst_i);
                } else {
                    after.push(inst_i);
                }
            }
            self.blocks[b].body = before;
            let off_v = if plan.k_start == 0 {
                plan.idx_v
            } else {
                let ks_c = self.i32(plan.k_start);
                self.bin(b, Bin::Sub, plan.idx_v, ks_c)
            };
            let loaded_vals = self.emit_dynamic_mux_loads_v2(b, &plan, off_v);
            self.blocks[b].body.extend(after);
            for (lane, loaded_v) in plan.lanes.iter().zip(loaded_vals) {
                repl.insert(lane.final_inst, loaded_v);
            }
        } else {
            let orig_term = self.blocks[b].term.expect("mux block must have terminator");
            let orig_body = std::mem::take(&mut self.blocks[b].body);

            let mut prefix_end = 0usize;
            for v in [plan.idx_v, plan.handle, plan.base]
                .into_iter()
                .chain(plan.lanes.iter().map(|l| l.seed))
            {
                if let V::Inst(vi) = v
                    && (vi as usize) < def_bb.len()
                    && def_bb[vi as usize] == b
                    && !is_phi[vi as usize]
                {
                    prefix_end = prefix_end.max(def_pos[vi as usize] + 1);
                }
            }

            let mut prefix = Vec::with_capacity(prefix_end);
            let mut suffix = Vec::with_capacity(orig_body.len().saturating_sub(prefix_end));
            for (pos, inst_i) in orig_body.into_iter().enumerate() {
                if plan.drop_set.contains(&inst_i) {
                    continue;
                }
                if pos < prefix_end {
                    prefix.push(inst_i);
                } else {
                    suffix.push(inst_i);
                }
            }
            self.blocks[b].body = prefix;

            let bb_read = self.new_block();
            let bb_merge = self.new_block();

            let off_v = if plan.k_start == 0 {
                plan.idx_v
            } else {
                let ks_c = self.i32(plan.k_start);
                self.bin(b, Bin::Sub, plan.idx_v, ks_c)
            };
            let kc_c = self.i32(plan.k_count);
            let in_range = self.cmp(b, pred::IULT, off_v, kc_c);
            self.blocks[b].term = Some(Term::CondBr(in_range, bb_read, bb_merge));

            let loaded_vals = self.emit_dynamic_mux_loads_v2(bb_read, &plan, off_v);
            self.blocks[bb_read].term = Some(Term::Br(bb_merge));

            for (lane, loaded_v) in plan.lanes.iter().zip(loaded_vals) {
                let phi_ty = self.insts[lane.final_inst as usize].ty;
                let phi_idx = self.insts.len() as u32;
                self.insts.push(Inst {
                    ty: phi_ty,
                    op: Op::Phi(vec![(lane.seed, b), (loaded_v, bb_read)]),
                });
                self.blocks[bb_merge].phis.push(phi_idx);
                repl.insert(lane.final_inst, V::Inst(phi_idx));
            }
            self.blocks[bb_merge].body = suffix;
            self.blocks[bb_merge].term = Some(orig_term);

            for &succ in successors(Some(orig_term)).iter() {
                for &p in &self.blocks[succ].phis {
                    if let Op::Phi(inc) = &mut self.insts[p as usize].op {
                        for (_, pred_b) in inc.iter_mut() {
                            if *pred_b == b {
                                *pred_b = bb_merge;
                            }
                        }
                    }
                }
            }
        }

        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut self.insts[i as usize].op, |v| {
                    if let V::Inst(vi) = v
                        && let Some(&nv) = repl.get(&vi)
                    {
                        nv
                    } else {
                        v
                    }
                });
            }
        }
        for blk in &mut self.blocks {
            if let Some(Term::CondBr(V::Inst(c), t, f)) = blk.term
                && let Some(&nv) = repl.get(&c)
            {
                blk.term = Some(Term::CondBr(nv, t, f));
            }
        }
        repl
    }
}

#[cfg(test)]
mod tests {
    use super::super::check;
    use super::*;
    use crate::emit::bitcode::Attr;

    struct RawHelper {
        i32t: Ty,
        handle_ty: Ty,
        raw_fn: V,
        store_fn: V,
        sink_fn: V,
        handle: V,
    }

    fn setup_ro_raw_module(m: &mut Module) -> RawHelper {
        let i8t = m.int(8);
        let i32t = m.int(32);
        let f32t = m.float();
        let void = m.void();
        let i8p = m.ptr(i8t);
        let handle_ty = m.named_struct("dx.types.Handle", vec![i8p]);
        let props_ty = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
        let res_ret = m.named_struct("dx.types.ResRet.f32", vec![f32t, f32t, f32t, f32t, i32t]);
        let ann_ty = m.func_ty(handle_ty, vec![i32t, handle_ty, props_ty]);
        let _ = m.ptr(ann_ty);
        let ann_fn = m.function("dx.op.annotateHandle", ann_ty, Some(Attr::ReadNone), false);
        let raw_ty = m.func_ty(res_ret, vec![i32t, handle_ty, i32t, i32t, i8t, i32t]);
        let _ = m.ptr(raw_ty);
        let raw_fn = m.function("dx.op.rawBufferLoad.f32", raw_ty, Some(Attr::ReadOnly), false);
        let store_ty = m.func_ty(void, vec![i32t, handle_ty, i32t, i32t, f32t, f32t, f32t, f32t, i8t, i32t]);
        let _ = m.ptr(store_ty);
        let store_fn = m.function("dx.op.rawBufferStore.f32", store_ty, None, false);
        let sink_ty = m.func_ty(void, vec![i32t, i32t, i32t, i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink4", sink_ty, None, false);

        let b0 = m.new_block();
        let raw_h = m.undef(handle_ty);
        let p0 = m.i32(11); // RO RawBuffer SRV (bit 0x1000 clear, kind 11)
        let p1 = m.i32(0);
        let props = m.aggregate(props_ty, &[p0, p1]);
        let c216 = m.i32(216);
        let handle = m.call(b0, ann_fn, vec![c216, raw_h, props]);
        RawHelper { i32t, handle_ty, raw_fn, store_fn, sink_fn, handle }
    }

    fn emit_hoisted_row(
        m: &mut Module,
        bb: usize,
        h: &RawHelper,
        base: V,
        row_off: u32,
        row_is_or: bool,
    ) -> [V; 4] {
        let op139 = m.i32(139);
        let undef = m.undef(h.i32t);
        let mask1 = m.i8(1);
        let align4 = m.i32(4);
        let ro_c = m.i32(row_off);
        let row_addr = m.bin(bb, if row_is_or { Bin::Or } else { Bin::Add }, base, ro_c);
        let mut out = [V::Const(0); 4];
        for (j, slot) in out.iter_mut().enumerate() {
            let addr = if j == 0 {
                row_addr
            } else {
                let d = m.i32((j * 4) as u32);
                m.bin(bb, Bin::Add, row_addr, d)
            };
            let ld = m.call(bb, h.raw_fn, vec![op139, h.handle, addr, undef, mask1, align4]);
            let ex = m.extract(bb, ld, 0);
            *slot = m.cast(bb, Cast::Bitcast, ex, h.i32t);
        }
        out
    }

    fn count_raw_loads(m: &Module) -> usize {
        let mut n = 0;
        for blk in &m.blocks {
            for &i in &blk.body {
                if let Op::Call(f, _) = &m.insts[i as usize].op
                    && m.funcs[*f as usize].name.starts_with("dx.op.rawBufferLoad")
                {
                    n += 1;
                }
            }
        }
        n
    }

    #[test]
    fn table_mux_loop_sinks_r55d_row0_fallback_permuted_lanes() {
        let mut m = Module::default();
        let h = setup_ro_raw_module(&mut m);
        let b0 = 0usize;
        let b_loop = m.new_block();
        let b_exit = m.new_block();

        let rec = m.i32(3);
        let sh9 = m.i32(9);
        let base = m.bin(b0, Bin::Shl, rec, sh9);
        let seed = emit_hoisted_row(&mut m, b0, &h, base, 160, false);
        // Hoist 7 rows (k = 1..=7) at `base | (160 + 32*k)`.
        let mut rows = Vec::new();
        for k in 1u32..=7 {
            rows.push(emit_hoisted_row(&mut m, b0, &h, base, 160 + 32 * k, true));
        }
        m.terminate(b0, Term::Br(b_loop));

        let phi_i = m.phi(b_loop, h.i32t);
        let one = m.i32(1);
        // Permuted lane order `[0, 3, 2, 1]` (`+0, +12, +8, +4`), as some shaders have it!
        let perm = [0usize, 3, 2, 1];
        let mut cur = [seed[perm[0]], seed[perm[1]], seed[perm[2]], seed[perm[3]]];
        for (idx_r, row) in rows.iter().enumerate() {
            let kc = m.i32((idx_r + 1) as u32);
            let cmp = m.cmp(b_loop, pred::EQ, phi_i, kc);
            let mut next = cur;
            for j in 0..4 {
                next[j] = m.select(b_loop, cmp, row[perm[j]], cur[j]);
            }
            cur = next;
        }
        let _ = m.call(b_loop, h.sink_fn, vec![cur[0], cur[1], cur[2], cur[3]]);
        let next_i = m.bin(b_loop, Bin::Add, phi_i, one);
        let lim = m.i32(8);
        let done = m.cmp(b_loop, pred::IUGE, next_i, lim);
        m.set_phi(phi_i, vec![(one, b0), (next_i, b_loop)]);
        m.terminate(b_loop, Term::CondBr(done, b_exit, b_loop));
        m.terminate(b_exit, Term::Ret);

        assert_eq!(count_raw_loads(&m), 32); // 4 seed + 28 hoisted
        let (mux, _) = m.lazy_mat_sink();
        assert_eq!(mux, 1);
        assert_eq!(count_raw_loads(&m), 8); // 4 seed + 4 dynamic in-loop!
        check::ssa(&m).expect("module must remain valid SSA after table-mux sinking");
    }

    #[test]
    fn table_mux_loop_sinks_r57d_row1_fallback_and_multi_arm_shared() {
        let mut m = Module::default();
        let h = setup_ro_raw_module(&mut m);
        let b0 = 0usize;
        let b_arm_a = m.new_block();
        let b_arm_b = m.new_block();
        let b_exit = m.new_block();

        let rec = m.i32(5);
        let sh9 = m.i32(9);
        let base = m.bin(b0, Bin::Shl, rec, sh9);
        let row1 = emit_hoisted_row(&mut m, b0, &h, base, 192, true);
        let mut rows = Vec::new();
        for k in 2u32..=7 {
            rows.push(emit_hoisted_row(&mut m, b0, &h, base, 160 + 32 * k, true));
        }
        let z = m.i32(0);
        let cond = m.cmp(b0, pred::NE, rec, z);
        m.terminate(b0, Term::CondBr(cond, b_arm_a, b_arm_b));

        // Build TWO distinct arms sharing the EXACT same 24 hoisted table words (`k = 2..=7`).
        let one = m.i32(1);
        let lim = m.i32(8);
        for arm in [b_arm_a, b_arm_b] {
            let phi_i = m.phi(arm, h.i32t);
            let mut cur = row1;
            for (idx_r, row) in rows.iter().enumerate() {
                let kc = m.i32((idx_r + 2) as u32);
                let cmp = m.cmp(arm, pred::EQ, phi_i, kc);
                let mut next = cur;
                for j in 0..4 {
                    next[j] = m.select(arm, cmp, row[j], cur[j]);
                }
                cur = next;
            }
            let _ = m.call(arm, h.sink_fn, vec![cur[0], cur[1], cur[2], cur[3]]);
            let next_i = m.bin(arm, Bin::Add, phi_i, one);
            let done = m.cmp(arm, pred::IUGE, next_i, lim);
            m.set_phi(phi_i, vec![(one, b0), (next_i, arm)]);
            m.terminate(arm, Term::CondBr(done, b_exit, arm));
        }
        m.terminate(b_exit, Term::Ret);

        assert_eq!(count_raw_loads(&m), 28); // 4 row1 + 24 hoisted shared by both arms
        let mux = m.sink_table_mux_loops();
        assert_eq!(mux, 2);
        assert_eq!(count_raw_loads(&m), 12); // 4 row1 + 4 in arm A + 4 in arm B (all 24 hoisted gone!)
        check::ssa(&m).expect("multi-arm shared table-mux must remain valid SSA");
    }

    #[test]
    fn table_mux_loop_skips_when_loop_writes_buffer_mem() {
        let mut m = Module::default();
        let h = setup_ro_raw_module(&mut m);
        let b0 = 0usize;
        let b_loop = m.new_block();
        let b_exit = m.new_block();

        let rec = m.i32(3);
        let sh9 = m.i32(9);
        let base = m.bin(b0, Bin::Shl, rec, sh9);
        let seed = emit_hoisted_row(&mut m, b0, &h, base, 160, false);
        let mut rows = Vec::new();
        for k in 1u32..=4 {
            rows.push(emit_hoisted_row(&mut m, b0, &h, base, 160 + 32 * k, true));
        }
        m.terminate(b0, Term::Br(b_loop));

        let phi_i = m.phi(b_loop, h.i32t);
        let one = m.i32(1);
        let mut cur = seed;
        for (idx_r, row) in rows.iter().enumerate() {
            let kc = m.i32((idx_r + 1) as u32);
            let cmp = m.cmp(b_loop, pred::EQ, phi_i, kc);
            let mut next = cur;
            for j in 0..4 {
                next[j] = m.select(b_loop, cmp, row[j], cur[j]);
            }
            cur = next;
        }
        // Buffer store inside the loop must block sinking pre-loop loads into the loop!
        let op140 = m.i32(140);
        let uav = m.undef(h.handle_ty);
        let z = m.i32(0);
        let undef = m.undef(h.i32t);
        let zf = m.f32(0);
        let m1 = m.i8(1);
        let a4 = m.i32(4);
        let _ = m.call(b_loop, h.store_fn, vec![op140, uav, z, undef, zf, zf, zf, zf, m1, a4]);
        let _ = m.call(b_loop, h.sink_fn, vec![cur[0], cur[1], cur[2], cur[3]]);
        let next_i = m.bin(b_loop, Bin::Add, phi_i, one);
        let lim = m.i32(5);
        let done = m.cmp(b_loop, pred::IUGE, next_i, lim);
        m.set_phi(phi_i, vec![(one, b0), (next_i, b_loop)]);
        m.terminate(b_loop, Term::CondBr(done, b_exit, b_loop));
        m.terminate(b_exit, Term::Ret);

        assert_eq!(m.sink_table_mux_loops(), 0);
        assert_eq!(count_raw_loads(&m), 20);
    }

    #[test]
    fn single_dom_ro_load_sinks_conditional_and_preserves_block0_const_off() {
        let mut m = Module::default();
        let h = setup_ro_raw_module(&mut m);
        let b0 = 0usize;
        let b_then = m.new_block();
        let b_else = m.new_block();
        let b_join = m.new_block();

        let dyn_idx = m.i32(7);
        let sh4 = m.i32(4);
        let base = m.bin(b0, Bin::Shl, dyn_idx, sh4);
        let c16 = m.i32(16);
        let addr_dyn = m.bin(b0, Bin::Add, base, c16);
        let op139 = m.i32(139);
        let undef = m.undef(h.i32t);
        let m1 = m.i8(1);
        let a4 = m.i32(4);
        // Runtime-indexed load (SHOULD sink into `b_then`).
        let ld_dyn = m.call(b0, h.raw_fn, vec![op139, h.handle, addr_dyn, undef, m1, a4]);
        let ex_dyn = m.extract(b0, ld_dyn, 0);
        let bc_dyn = m.cast(b0, Cast::Bitcast, ex_dyn, h.i32t);
        // Block-0 constant-offset load (MUST stay in `b0` for Uniform Preamble!).
        let c64 = m.i32(64);
        let ld_const = m.call(b0, h.raw_fn, vec![op139, h.handle, c64, undef, m1, a4]);
        let ex_const = m.extract(b0, ld_const, 0);
        let bc_const = m.cast(b0, Cast::Bitcast, ex_const, h.i32t);

        let z = m.i32(0);
        let cond = m.cmp(b0, pred::NE, base, z);
        m.terminate(b0, Term::CondBr(cond, b_then, b_else));

        let _ = m.call(b_then, h.sink_fn, vec![bc_dyn, bc_const, z, z]);
        m.terminate(b_then, Term::Br(b_join));
        m.terminate(b_else, Term::Br(b_join));
        m.terminate(b_join, Term::Ret);

        let V::Inst(ld_dyn_i) = ld_dyn else { unreachable!() };
        let V::Inst(ld_const_i) = ld_const else { unreachable!() };
        let sunk = m.sink_single_dom_ro_loads_with_min(0);
        assert_eq!(sunk, 1);
        assert!(!m.blocks[b0].body.contains(&ld_dyn_i));
        assert!(m.blocks[b_then].body.contains(&ld_dyn_i));
        assert!(m.blocks[b0].body.contains(&ld_const_i));
        check::ssa(&m).expect("conditional RO load sinking must preserve valid SSA");
    }

    #[test]
    fn single_dom_ro_load_never_sinks_into_loop() {
        let mut m = Module::default();
        let h = setup_ro_raw_module(&mut m);
        let b0 = 0usize;
        let b_loop = m.new_block();
        let b_exit = m.new_block();

        let dyn_idx = m.i32(7);
        let sh4 = m.i32(4);
        let base = m.bin(b0, Bin::Shl, dyn_idx, sh4);
        let op139 = m.i32(139);
        let undef = m.undef(h.i32t);
        let m1 = m.i8(1);
        let a4 = m.i32(4);
        let ld = m.call(b0, h.raw_fn, vec![op139, h.handle, base, undef, m1, a4]);
        let ex = m.extract(b0, ld, 0);
        let bc = m.cast(b0, Cast::Bitcast, ex, h.i32t);
        m.terminate(b0, Term::Br(b_loop));

        let phi_i = m.phi(b_loop, h.i32t);
        let one = m.i32(1);
        let z = m.i32(0);
        let _ = m.call(b_loop, h.sink_fn, vec![bc, phi_i, z, z]);
        let ni = m.bin(b_loop, Bin::Add, phi_i, one);
        let lim = m.i32(4);
        let done = m.cmp(b_loop, pred::IUGE, ni, lim);
        m.set_phi(phi_i, vec![(z, b0), (ni, b_loop)]);
        m.terminate(b_loop, Term::CondBr(done, b_exit, b_loop));
        m.terminate(b_exit, Term::Ret);

        assert_eq!(m.sink_single_dom_ro_loads_with_min(0), 0);
    }

    #[test]
    fn v2_in_place_sinks_24_lane_same_block_umin7_lut_with_unrelated_cmp_user() {
        // A shape that spills a lot without the pass:
        // 8 parallel `float3` LUTs (`24` lanes, `stride = 12`, `192` loads + `168` selects) in the
        // SAME non-loop block `b0`, indexed by `UMin(7, raw_idx)` (`k = 1..=7` with Row-0 `seed`),
        // PLUS an unrelated scalar `select` sharing `cmp eq idx, 3`.
        let mut m = Module::default();
        let h = setup_ro_raw_module(&mut m);
        let b0 = 0usize;

        let bin_i32_ty = m.func_ty(h.i32t, vec![h.i32t, h.i32t, h.i32t]);
        let _ = m.ptr(bin_i32_ty);
        let bin_i32_fn = m.function("dx.op.binary.i32", bin_i32_ty, Some(Attr::ReadNone), false);

        // Runtime `base` and `idx = UMin(7, raw_idx)` (`u32_bounds` -> `ub = 7`).
        let undef = m.undef(h.i32t);
        let op139 = m.i32(139);
        let m1 = m.i8(1);
        let a4 = m.i32(4);
        let c16 = m.i32(16);
        let hdr_ld = m.call(b0, h.raw_fn, vec![op139, h.handle, c16, undef, m1, a4]);
        let hdr_ex = m.extract(b0, hdr_ld, 0);
        let raw_idx = m.cast(b0, Cast::Bitcast, hdr_ex, h.i32t);
        let sh10 = m.i32(10);
        let base = m.bin(b0, Bin::Shl, raw_idx, sh10);

        let op40 = m.i32(40);
        let c7 = m.i32(7);
        let idx = m.call(b0, bin_i32_fn, vec![op40, c7, raw_idx]);

        // Pre-load 8 rows (`k = 0..=7`) x 24 lanes (`8` tables at `+0, +100, ..., +700`, each `3` floats).
        let mut table_rows: Vec<Vec<V>> = Vec::with_capacity(8);
        for k in 0u32..8 {
            let mut row = Vec::with_capacity(24);
            for t in 0u32..8 {
                for comp in 0u32..3 {
                    let off = t * 100 + k * 12 + comp * 4;
                    let addr = if off == 0 {
                        base
                    } else {
                        let oc = m.i32(off);
                        m.bin(b0, Bin::Add, base, oc)
                    };
                    let ld = m.call(b0, h.raw_fn, vec![op139, h.handle, addr, undef, m1, a4]);
                    let ex = m.extract(b0, ld, 0);
                    row.push(m.cast(b0, Cast::Bitcast, ex, h.i32t));
                }
            }
            table_rows.push(row);
        }

        let mut cmps = Vec::with_capacity(7);
        for k in 1u32..=7 {
            let kc = m.i32(k);
            cmps.push(m.cmp(b0, pred::EQ, idx, kc));
        }

        let mut cur = table_rows[0].clone();
        for (step, &cmp_k) in cmps.iter().enumerate() {
            for lane in 0..24 {
                cur[lane] = m.select(b0, cmp_k, table_rows[step + 1][lane], cur[lane]);
            }
        }
        // Unrelated scalar select sharing `cmps[2]` (`k == 3`)!
        let c99 = m.i32(99);
        let c42 = m.i32(42);
        let extra_sel = m.select(b0, cmps[2], c99, c42);

        for chunk4 in cur.chunks(4) {
            let _ = m.call(b0, h.sink_fn, vec![chunk4[0], chunk4[1], chunk4[2], chunk4[3]]);
        }
        let z = m.i32(0);
        let _ = m.call(b0, h.sink_fn, vec![extra_sel, z, z, z]);
        m.terminate(b0, Term::Ret);

        // 1 header load + 192 LUT loads = 193 loads before v2.
        assert_eq!(count_raw_loads(&m), 193);
        // v1 must do nothing (`b0` is non-loop, `ld_b == b0`, `W = 24 > 4`, unrelated `cmp` user).
        assert_eq!(m.sink_table_mux_loops(), 0);

        // v2 collapses all 192 LUT loads + 168 selects IN-PLACE into 24 dynamic loads (`1 + 24 = 25`),
        // adding ZERO new basic blocks (`m.blocks.len() == 1`)!
        let (mux, _) = m.lazy_mat_sink_v2(Some([64, 1, 1]));
        assert_eq!(mux, 1);
        assert_eq!(m.blocks.len(), 1);
        assert_eq!(count_raw_loads(&m), 25);
        check::ssa(&m).expect("24-lane in-place UMin(7,x) LUT rewrite must preserve valid SSA");
    }

    #[test]
    fn v2_unlocks_cross_block_shared_loop_and_nonloop_7_lane_material_layer() {
        // A shape that a whole family of lighting shaders has:
        // `bb=0` hoists a 7-lane (`W = 7 > 4`) 32B-strided material layer (`base = shl rec, 9`,
        // bare `base` on Row 0 `+0`, `Or(base, 32*k)` on Rows `1..=6`), shared between ONE loop arm
        // (`b_loop`) AND ONE non-loop arm (`b_nonloop`).
        let mut m = Module::default();
        let h = setup_ro_raw_module(&mut m);
        let b0 = 0usize;
        let b_loop = m.new_block();
        let b_nonloop = m.new_block();
        let b_exit = m.new_block();

        let undef = m.undef(h.i32t);
        let op139 = m.i32(139);
        let m1 = m.i8(1);
        let a4 = m.i32(4);
        let c16 = m.i32(16);
        let hdr = m.call(b0, h.raw_fn, vec![op139, h.handle, c16, undef, m1, a4]);
        let hdr_ex = m.extract(b0, hdr, 0);
        let rec = m.cast(b0, Cast::Bitcast, hdr_ex, h.i32t);
        let sh9 = m.i32(9);
        let base = m.bin(b0, Bin::Shl, rec, sh9);

        // Hoist 7 rows (`k = 0..=6`) x 7 lanes (`+0..+24`): bare `base` at `(0, 0)`, `Or` for `k >= 1`.
        let mut rows: Vec<[V; 7]> = Vec::with_capacity(7);
        for k in 0u32..7 {
            let row_base = if k == 0 {
                base
            } else {
                let rk = m.i32(32 * k);
                m.bin(b0, Bin::Or, base, rk)
            };
            let mut r = [V::Const(0); 7];
            for (j, slot) in r.iter_mut().enumerate() {
                let addr = if j == 0 {
                    row_base
                } else {
                    let dj = m.i32((j * 4) as u32);
                    m.bin(b0, Bin::Add, row_base, dj)
                };
                let ld = m.call(b0, h.raw_fn, vec![op139, h.handle, addr, undef, m1, a4]);
                let ex = m.extract(b0, ld, 0);
                *slot = m.cast(b0, Cast::Bitcast, ex, h.i32t);
            }
            rows.push(r);
        }

        let z = m.i32(0);
        let branch_c = m.cmp(b0, pred::NE, rec, z);
        m.terminate(b0, Term::CondBr(branch_c, b_loop, b_nonloop));

        // Arm 1: `b_loop` muxes `k = 1..=6` with `rows[0]` as seed (`W = 7`).
        let phi_i = m.phi(b_loop, h.i32t);
        let mut cur_l = rows[0];
        for k in 1usize..7 {
            let kc = m.i32(k as u32);
            let cmp = m.cmp(b_loop, pred::EQ, phi_i, kc);
            for j in 0..7 {
                cur_l[j] = m.select(b_loop, cmp, rows[k][j], cur_l[j]);
            }
        }
        let _ = m.call(b_loop, h.sink_fn, vec![cur_l[0], cur_l[1], cur_l[2], cur_l[3]]);
        let _ = m.call(b_loop, h.sink_fn, vec![cur_l[4], cur_l[5], cur_l[6], z]);
        let one = m.i32(1);
        let next_i = m.bin(b_loop, Bin::Add, phi_i, one);
        let lim = m.i32(7);
        let done = m.cmp(b_loop, pred::IUGE, next_i, lim);
        m.set_phi(phi_i, vec![(one, b0), (next_i, b_loop)]);
        m.terminate(b_loop, Term::CondBr(done, b_exit, b_loop));

        // Arm 2: `b_nonloop` ALSO muxes the exact same hoisted `rows[1..7]` (`W = 7`).
        let mut cur_n = rows[0];
        for k in 1usize..7 {
            let kc = m.i32(k as u32);
            let cmp = m.cmp(b_nonloop, pred::EQ, rec, kc);
            for j in 0..7 {
                cur_n[j] = m.select(b_nonloop, cmp, rows[k][j], cur_n[j]);
            }
        }
        let _ = m.call(b_nonloop, h.sink_fn, vec![cur_n[0], cur_n[1], cur_n[2], cur_n[3]]);
        let _ = m.call(b_nonloop, h.sink_fn, vec![cur_n[4], cur_n[5], cur_n[6], z]);
        m.terminate(b_nonloop, Term::Br(b_exit));
        m.terminate(b_exit, Term::Ret);

        // 1 header + 49 hoisted (`7 x 7`) = 50 loads.
        assert_eq!(count_raw_loads(&m), 50);
        // v1 fails completely (`W = 7 > 4`, bare `base`, and `b_nonloop` blocks `all_dead`).
        assert_eq!(m.sink_table_mux_loops(), 0);

        // v2 rewrites BOTH `b_loop` and `b_nonloop`, deleting all 42 hoisted `k=1..=6` loads:
        // remaining = 1 header + 7 Row-0 seed + 7 dynamic in `b_loop` + 7 dynamic in `b_nonloop` = 22!
        let mux = m.sink_table_mux_v2(Some([64, 1, 1]));
        assert_eq!(mux, 2);
        assert_eq!(count_raw_loads(&m), 22);
        check::ssa(&m).expect("shared loop + non-loop 7-lane material layer must preserve valid SSA");
    }

    #[test]
    fn v2_uses_guarded_diamond_for_unbounded_idx_and_rejects_intervening_same_block_store() {
        // Part A: Unbounded `idx` (`ub == u32::MAX`) on a same-block table MUST use a guarded
        // `CondBr(idx - 1 <u 4)` diamond (never reading OOB in-place!).
        let mut m = Module::default();
        let h = setup_ro_raw_module(&mut m);
        let b0 = 0usize;

        let undef = m.undef(h.i32t);
        let op139 = m.i32(139);
        let m1 = m.i8(1);
        let a4 = m.i32(4);
        let c16 = m.i32(16);
        let hdr = m.call(b0, h.raw_fn, vec![op139, h.handle, c16, undef, m1, a4]);
        let hdr_ex = m.extract(b0, hdr, 0);
        let unbounded_idx = m.cast(b0, Cast::Bitcast, hdr_ex, h.i32t);
        let sh8 = m.i32(8);
        let base = m.bin(b0, Bin::Shl, unbounded_idx, sh8);

        let seed = emit_hoisted_row(&mut m, b0, &h, base, 0, false);
        let mut rows = Vec::new();
        for k in 1u32..=4 {
            rows.push(emit_hoisted_row(&mut m, b0, &h, base, 16 * k, false));
        }
        let mut cur = seed;
        for (r_i, row) in rows.iter().enumerate() {
            let kc = m.i32((r_i + 1) as u32);
            let cmp = m.cmp(b0, pred::EQ, unbounded_idx, kc);
            for j in 0..4 {
                cur[j] = m.select(b0, cmp, row[j], cur[j]);
            }
        }
        let _ = m.call(b0, h.sink_fn, vec![cur[0], cur[1], cur[2], cur[3]]);
        m.terminate(b0, Term::Ret);

        assert_eq!(m.sink_table_mux_v2(None), 1);
        // Must have split `b0` into `b0 -> bb_read / bb_merge` (3 blocks, NOT 1 in-place block!).
        assert_eq!(m.blocks.len(), 3);
        assert_eq!(count_raw_loads(&m), 9); // 1 header + 4 seed + 4 guarded dynamic
        check::ssa(&m).expect("unbounded same-block diamond split must preserve valid SSA");

        // Part B: An intervening UAV buffer store between same-block pre-loads and selects MUST reject!
        let mut m2 = Module::default();
        let h2 = setup_ro_raw_module(&mut m2);
        let sb = 0usize;
        let undef2 = m2.undef(h2.i32t);
        let op139_2 = m2.i32(139);
        let m1_2 = m2.i8(1);
        let a4_2 = m2.i32(4);
        let c16_2 = m2.i32(16);
        let hdr2 = m2.call(sb, h2.raw_fn, vec![op139_2, h2.handle, c16_2, undef2, m1_2, a4_2]);
        let hdr2_ex = m2.extract(sb, hdr2, 0);
        let idx2 = m2.cast(sb, Cast::Bitcast, hdr2_ex, h2.i32t);
        let sh8_2 = m2.i32(8);
        let base2 = m2.bin(sb, Bin::Shl, idx2, sh8_2);

        let mut rows2 = Vec::new();
        for k in 1u32..=4 {
            rows2.push(emit_hoisted_row(&mut m2, sb, &h2, base2, 16 * k, false));
        }
        // Intervening buffer store between `rows2` pre-loads and `seed2` (`ld_pos < store_pos < prefix_end`)!
        let op140 = m2.i32(140);
        let uav = m2.undef(h2.handle_ty);
        let z = m2.i32(0);
        let zf = m2.f32(0);
        let _ = m2.call(sb, h2.store_fn, vec![op140, uav, z, undef2, zf, zf, zf, zf, m1_2, a4_2]);
        let seed2 = emit_hoisted_row(&mut m2, sb, &h2, base2, 0, false);

        let mut cur2 = seed2;
        for (r_i, row) in rows2.iter().enumerate() {
            let kc = m2.i32((r_i + 1) as u32);
            let cmp = m2.cmp(sb, pred::EQ, idx2, kc);
            for j in 0..4 {
                cur2[j] = m2.select(sb, cmp, row[j], cur2[j]);
            }
        }
        let _ = m2.call(sb, h2.sink_fn, vec![cur2[0], cur2[1], cur2[2], cur2[3]]);
        m2.terminate(sb, Term::Ret);

        assert_eq!(m2.sink_table_mux_v2(None), 0);
        assert_eq!(count_raw_loads(&m2), 21);
    }
}
