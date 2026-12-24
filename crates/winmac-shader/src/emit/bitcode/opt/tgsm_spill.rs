//! Mac (`WINMAC_M5_TGSM_SPILL`, `emit::Options::m5_tgsm_spill`):
//! Cost-gated zero-barrier per-lane `addrspace(3)` Threadgroup SRAM spill staging
//! (`P8-4`).
//!
//! For single-SIMDgroup (`32`-thread: `[32,1,1]` / `[8,4,1]`) spilling compute shaders
//! (ray-traced lighting, light gathering) that use `0 B` of Threadgroup SRAM and `0` barriers:
//! - Stages up to `K <= 48` (6,144 B TGSM = 5 waves/core on Apple10) long-lived 32-bit
//!   `i32`/`f32` values (`gap >= 2,000` IR ops crossing peak live pressure `>= 175`) into
//!   bank-conflict-free strided slots `retain[slot * 32 + lane_id]`.
//! - Because each of the 32 lanes exclusively owns `slot * 32 + lane_id` and never reads
//!   another lane's slot, **ZERO `dx.op.barrier` instructions are required**.
//! - Restricting both the definition block and all reload blocks to `loop_depth == 0`
//!   guarantees no TGSM loads inside hot loops and zero loop-iteration slot clobbering.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::super::{Attr, Bin, Cast, Module, Op, Term, TypeDef, V, for_each_operand, successors};

const TGSM_MIN_LIVE_INSTS: usize = 14_000;
const TGSM_COLOR_MIN_LIVE_INSTS: usize = 6_000;
const TGSM_COMPACT_MIN_LIVE_INSTS: usize = 2_500;
const TGSM_PEAK_THRESHOLD: usize = 175;
const TGSM_COMPACT_PEAK_THRESHOLD: usize = 120;
const TGSM_MIN_GAP: usize = 2_000;
const TGSM_COLOR_SMALL_MIN_GAP: usize = 800;
const TGSM_COMPACT_MIN_GAP: usize = 250;
const TGSM_MAX_USES: usize = 14;
const TGSM_MAX_RELOAD_BLOCKS: usize = 2;
const TGSM_V5_MAX_RELOAD_BLOCKS: usize = 3;
const TGSM_COLOR_MAX_VALUES: usize = 160;
const TGSM_COLOR_V5_MAX_VALUES: usize = 240;
const TGSM_COLOR_V5_INLOOP_MIN_GAP: usize = 400;
/// Maximum number of `G47` write-only loop-carried snapshot accumulators staged per shader (`color_mode >= 4`).
const TGSM_MAX_SNAP_SLOTS: usize = 12;

/// `W4-3` (`V8-2`, `color_mode >= 4`): Write-only loop-carried accumulator (`G47` / `snap0256`).
struct SnapCandidate {
    loop_id: usize,
    header_phi: u32,
    join_phi: u32,
    h_bb: usize,
    j_bb: usize,
    pre_bb: usize,
    update_bb: usize,
    seed: V,
    update_val: V,
    /// `(exit_pred_bb_in_loop, Vec<exit_phi_inst_ids>)` consuming `(join_phi, exit_pred_bb)`.
    exits: Vec<(usize, Vec<u32>)>,
}

struct SpillCandidate {
    score: u64,
    gap: usize,
    def_id: u32,
    def_bb: usize,
    is_phi: bool,
    /// `(block_idx, ordered_user_inst_ids)` for late uses (`pos >= r`).
    targets: Vec<(usize, Vec<u32>)>,
    /// Optional `Cast::Bitcast(f32 <-> i32)` alias of `def_id` whose late uses live in
    /// the same reload blocks (peeled onto the exact same TGSM slot with 0 extra loads!).
    bitcast_peels: Vec<(u32, Vec<(usize, Vec<u32>)>)>,
}

fn swap_operand(op: &mut Op, needle: V, repl: V) -> usize {
    let mut count = 0usize;
    let mut one = |slot: &mut V| {
        if *slot == needle {
            *slot = repl;
            count += 1;
        }
    };
    match op {
        Op::Bin(_, a, b) | Op::Cmp(_, a, b) | Op::Store(a, b) | Op::AtomicRmw(_, a, b) => {
            one(a);
            one(b);
        }
        Op::Cast(_, a) | Op::Extract(a, _) | Op::Load(a) => one(a),
        Op::Select(c, a, b) | Op::CmpXchg(c, a, b) => {
            one(c);
            one(a);
            one(b);
        }
        Op::Call(_, args) => {
            for v in args {
                one(v);
            }
        }
        Op::Gep(_, p, idx) => {
            one(p);
            for v in idx {
                one(v);
            }
        }
        Op::Phi(_) => {}
    }
    count
}

impl Module {
    fn tgsm_is_rematerializable(&self, id: u32) -> bool {
        match &self.insts[id as usize].op {
            Op::Call(fid, _) => {
                let name = self.funcs[*fid as usize].name.as_str();
                name.starts_with("dx.op.threadId")
                    || name.starts_with("dx.op.groupId")
                    || name.starts_with("dx.op.flattenedThreadId")
                    || name.starts_with("dx.op.createHandle")
                    || name.starts_with("dx.op.annotateHandle")
            }
            _ => false,
        }
    }

    fn tgsm_is_word_scalar(&self, id: u32) -> bool {
        let ty = &self.types[self.insts[id as usize].ty.0 as usize];
        if !matches!(ty, TypeDef::Int(32) | TypeDef::Float) {
            return false;
        }
        matches!(
            self.insts[id as usize].op,
            Op::Bin(..)
                | Op::Cast(..)
                | Op::Select(..)
                | Op::Phi(..)
                | Op::Call(..)
                | Op::Extract(..)
        )
    }

    fn tgsm_type_bytes(&self, ty: super::super::Ty, depth: usize) -> Option<usize> {
        if depth > 8 {
            return None;
        }
        match self.types.get(ty.0 as usize)? {
            TypeDef::Int(bits) => Some(((*bits as usize).max(8) + 7) / 8),
            TypeDef::Float => Some(4),
            TypeDef::Half => Some(2),
            TypeDef::Array(len, elem) => {
                self.tgsm_type_bytes(*elem, depth + 1)?.checked_mul(*len as usize)
            }
            TypeDef::Struct(_, fields) => {
                let mut total = 0usize;
                for f in fields {
                    let fsz = self.tgsm_type_bytes(*f, depth + 1)?;
                    let aligned = fsz.checked_add(3)? & !3;
                    total = total.checked_add(aligned)?;
                }
                Some(total)
            }
            TypeDef::Void | TypeDef::Ptr(..) | TypeDef::Func(..) => None,
        }
    }

    /// Computes conservative 16-byte-aligned total bytes of existing `addrspace(3)` globals
    /// (`W7-4A`, `WINMAC_M5_TGSM_COLOR=6`). Returns `None` if an existing spill global
    /// (`retain`/`tgsm_spill`) is already present or if any TGSM global has an unsized type.
    fn tgsm_existing_bytes(&self) -> Option<usize> {
        let mut total = 0usize;
        for g in &self.globals {
            if g.space != 3 {
                continue;
            }
            if g.name == "retain" || g.name == "tgsm_spill" {
                return None;
            }
            let sz = self.tgsm_type_bytes(g.ty, 0)?;
            let aligned = sz.checked_add(15)? & !15;
            total = total.checked_add(aligned)?;
        }
        Some(total)
    }

    /// Computes natural loops (`in_loop` bitset + per-block union of all enclosing loop blocks)
    /// using per-backedge `seen` DFS so nested loops never truncate outer-loop marking.
    fn tgsm_natural_loops(&self, tree: &super::Tree) -> (Vec<bool>, Vec<Vec<usize>>) {
        let n = self.blocks.len();
        let dominates = |a: usize, mut b: usize| -> bool {
            if a == b {
                return true;
            }
            if b >= n || tree.idom[b] == usize::MAX {
                return false;
            }
            while b != 0 && b != usize::MAX {
                let p = tree.idom[b];
                if p == a {
                    return true;
                }
                if p == b {
                    break;
                }
                b = p;
            }
            a == 0 && b < tree.idom.len() && tree.idom[b] != usize::MAX
        };

        let mut in_loop = vec![false; n];
        let mut loops: Vec<Vec<usize>> = Vec::new();
        for &u in &tree.order {
            for &h in successors(self.blocks[u].term).iter() {
                if dominates(h, u) {
                    let mut seen = vec![false; n];
                    seen[h] = true;
                    in_loop[h] = true;
                    let mut members = vec![h];
                    let mut stk = vec![u];
                    while let Some(x) = stk.pop() {
                        if !seen[x] {
                            seen[x] = true;
                            in_loop[x] = true;
                            members.push(x);
                            for &p in &tree.preds[x] {
                                stk.push(p);
                            }
                        }
                    }
                    loops.push(members);
                }
            }
        }
        (in_loop, loops)
    }

    /// Computes exact CFG block occupancy `Occ(cand)` from all reload targets (plus every
    /// enclosing natural loop of any in-loop reload block) backward to `def_bb`.
    fn tgsm_occupied_blocks(
        def_bb: usize,
        targets: &[(usize, Vec<u32>)],
        preds: &[Vec<usize>],
        loops_of: &[Vec<usize>],
        loops: &[Vec<usize>],
    ) -> HashSet<usize> {
        let mut occ: HashSet<usize> = HashSet::new();
        let mut stk: Vec<usize> = Vec::new();
        let push_blk = |b: usize, occ: &mut HashSet<usize>, stk: &mut Vec<usize>| {
            if occ.insert(b) && b != def_bb {
                stk.push(b);
            }
        };
        for &(tb, _) in targets {
            push_blk(tb, &mut occ, &mut stk);
            for &lid in &loops_of[tb] {
                if !loops_of[def_bb].contains(&lid) {
                    for &lb in &loops[lid] {
                        push_blk(lb, &mut occ, &mut stk);
                    }
                }
            }
        }
        while let Some(x) = stk.pop() {
            for &p in &preds[x] {
                if occ.insert(p) && p != def_bb {
                    stk.push(p);
                }
            }
        }
        occ.insert(def_bb);
        occ
    }

    /// Runs `P8-4`/`P9-V5.3`/`P10-V6.1`/Wave-2 zero-barrier per-lane `addrspace(3)` TGSM spill
    /// staging for 32-thread (`[32,1,1]`/`[8,4,1]`) or (`color_mode >= 3`) 64-thread
    /// (`[64,1,1]`/`[8,8,1]`/`[4,4,4]`) compute shaders with 0 barriers and 0 existing TGSM.
    /// - `max_slots`: physical TGSM slot cap `K` for 32-thread (up to `96`; `48` = 6 KiB = 5 waves/core);
    ///   for 64-thread (`lane_stride == 64`), capped at `(K / 2).min(32)` (`<= 8 KiB`, strictly below
    ///   Apple10's 10,922 B 3-wave Dynamic Caching cliff).
    /// - `color_mode`: `0` = v4/v5 1-to-1 slots (`>=14k` insts); `1` = exact CFG-interference
    ///   slot coloring (`<=160` values packed into `<= K` physical slots, `>=6k` insts unlocking
    ///   light gathering); `2` = mode `1` + pre-loop-def -> in-loop read-only TGSM reloads;
    ///   `3` = mode `2` + compact (`>=2.5k` insts, `peak >= 120`) & 64-thread severe-spill unlock.
    pub(crate) fn tgsm_spill(
        &mut self,
        max_slots: u8,
        color_mode: u8,
        lane_stride: u32,
        force: bool,
    ) -> bool {
        self.tgsm_spill_with(max_slots, color_mode, lane_stride, force, false)
    }

    pub(crate) fn tgsm_spill_with(
        &mut self,
        max_slots: u8,
        color_mode: u8,
        lane_stride: u32,
        force: bool,
        dup_fix: bool,
    ) -> bool {
        if lane_stride != 32 && lane_stride != 64 {
            return false;
        }
        let mut cap = if lane_stride == 64 {
            (usize::from(max_slots) / 2).min(32)
        } else {
            usize::from(max_slots).min(96)
        };
        if cap == 0 || self.blocks.is_empty() {
            return false;
        }
        // Wave 8 (`color_mode == 7`): 32T-ONLY 0-barrier existing-LDS coexist (`<= 6,144 B`).
        // 64T existing-LDS coexist was falsified by live B12.0 (`#649`/`#652`: `+0.22 ms` Water).
        let allow_existing_lds = color_mode == 6 || (color_mode == 7 && lane_stride == 32);
        if !allow_existing_lds {
            if self.globals.iter().any(|g| g.space == 3) {
                return false;
            }
        } else {
            let Some(existing_bytes) = self.tgsm_existing_bytes() else {
                return false;
            };
            // Strictly stay within Apple10's proven 5-wave TGSM sweet spot (`<= 6,144 B` total:
            // `<= 48` 32T slots / `<= 24` 64T slots; `#624/#625/#626` proved `> 6 KiB` regresses).
            const TGSM_V6_BUDGET_BYTES: usize = 6_144;
            let avail_bytes = TGSM_V6_BUDGET_BYTES.saturating_sub(existing_bytes);
            let avail_slots = avail_bytes / ((lane_stride as usize) * 4);
            cap = cap.min(avail_slots);
            if cap < 4 {
                return false;
            }
        }
        let tree = self.dominator_tree();
        let n_blocks = self.blocks.len();
        let mut reached = vec![false; n_blocks];
        for &b in &tree.order {
            reached[b] = true;
        }

        // Reject shaders with any barrier, existing addrspace(3) globals, or too few instructions.
        let mut live_insts = 0usize;
        let mut flat_tid: Option<u32> = None;
        let mut owner = vec![usize::MAX; self.insts.len()];
        let mut order_pos = vec![usize::MAX; self.insts.len()];
        let mut is_phi_inst = vec![false; self.insts.len()];
        let mut ignore = vec![false; self.insts.len()];

        for &b in &tree.order {
            for &id in &self.blocks[b].phis {
                owner[id as usize] = b;
                order_pos[id as usize] = live_insts;
                is_phi_inst[id as usize] = true;
                live_insts += 1;
                if matches!(self.types[self.insts[id as usize].ty.0 as usize], TypeDef::Struct(Some(ref s), _) if s == "dx.types.Handle") {
                    ignore[id as usize] = true;
                }
            }
            for &id in &self.blocks[b].body {
                owner[id as usize] = b;
                order_pos[id as usize] = live_insts;
                live_insts += 1;
                if matches!(self.types[self.insts[id as usize].ty.0 as usize], TypeDef::Struct(Some(ref s), _) if s == "dx.types.Handle") {
                    ignore[id as usize] = true;
                }
                if let Op::Call(fid, args) = &self.insts[id as usize].op {
                    let name = self.funcs[*fid as usize].name.as_str();
                    if name == "dx.op.barrier" && color_mode != 6 {
                        return false;
                    }
                    if b == 0
                        && flat_tid.is_none()
                        && name == "dx.op.flattenedThreadIdInGroup.i32"
                        && args.first().and_then(|&a| self.int_value(a)) == Some(96)
                    {
                        flat_tid = Some(id);
                    }
                }
            }
        }
        let min_live = if color_mode >= 3 {
            TGSM_COMPACT_MIN_LIVE_INSTS
        } else if color_mode != 0 {
            TGSM_COLOR_MIN_LIVE_INSTS
        } else {
            TGSM_MIN_LIVE_INSTS
        };
        if !force && live_insts < min_live {
            return false;
        }

        // Build per-block `defs`, `needed`, `edge_uses`, per-instruction `uses` & `val_ops`.
        let mut defs: Vec<HashSet<u32>> = vec![HashSet::new(); n_blocks];
        let mut needed: Vec<HashSet<u32>> = vec![HashSet::new(); n_blocks];
        let mut edge_uses: HashMap<(usize, usize), HashSet<u32>> = HashMap::new();
        let mut uses: Vec<Vec<u32>> = vec![Vec::new(); self.insts.len()];
        let mut term_uses: Vec<bool> = vec![false; self.insts.len()];
        let mut phi_used: Vec<bool> = vec![false; self.insts.len()];
        let mut inst_ops: Vec<Vec<u32>> = vec![Vec::new(); self.insts.len()];

        for &b in &tree.order {
            let blk = &self.blocks[b];
            for &id in &blk.phis {
                defs[b].insert(id);
                if let Op::Phi(inc) = &self.insts[id as usize].op {
                    for &(v, p) in inc {
                        if let V::Inst(u) = v {
                            edge_uses.entry((p, b)).or_default().insert(u);
                            phi_used[u as usize] = true;
                        }
                    }
                }
            }
            for &id in &blk.body {
                let mut ops = Vec::new();
                for_each_operand(&self.insts[id as usize].op, |v| {
                    if let V::Inst(u) = v {
                        ops.push(u);
                        uses[u as usize].push(id);
                        if !defs[b].contains(&u) {
                            needed[b].insert(u);
                        }
                    }
                });
                inst_ops[id as usize] = ops;
                defs[b].insert(id);
            }
            if let Some(Term::CondBr(V::Inst(c), _, _)) = blk.term {
                term_uses[c as usize] = true;
                if !defs[b].contains(&c) {
                    needed[b].insert(c);
                }
            }
        }

        // Exact backward dataflow liveness over RPO blocks.
        let mut lo: Vec<HashSet<u32>> = vec![HashSet::new(); n_blocks];
        let mut hi: Vec<HashSet<u32>> = vec![HashSet::new(); n_blocks];
        for _ in 0..256 {
            let mut changed = false;
            for &b in tree.order.iter().rev() {
                let mut end: HashSet<u32> = HashSet::new();
                for &s in successors(self.blocks[b].term).iter() {
                    if !reached[s] {
                        continue;
                    }
                    end.extend(&lo[s]);
                    if let Some(eu) = edge_uses.get(&(b, s)) {
                        end.extend(eu);
                    }
                }
                let mut start: HashSet<u32> = end.difference(&defs[b]).copied().collect();
                start.extend(&needed[b]);
                if start != lo[b] {
                    changed = true;
                    lo[b] = start;
                }
                hi[b] = end;
            }
            if !changed {
                break;
            }
        }

        // Compute peak live count per block (ignoring Handles).
        let mut peaks: Vec<(usize, usize, Vec<u32>)> = Vec::new();
        for &b in &tree.order {
            let mut live: HashSet<u32> =
                hi[b].iter().copied().filter(|&x| !ignore[x as usize]).collect();
            let mut best_cnt = live.len();
            let mut best_pos = self.blocks[b]
                .body
                .last()
                .or_else(|| self.blocks[b].phis.last())
                .map(|&id| order_pos[id as usize])
                .unwrap_or(0);
            let mut best_set = live.clone();

            if let Some(Term::CondBr(V::Inst(c), _, _)) = self.blocks[b].term
                && !ignore[c as usize]
            {
                live.insert(c);
                if live.len() > best_cnt {
                    best_cnt = live.len();
                    best_set = live.clone();
                }
            }
            for &id in self.blocks[b].body.iter().rev() {
                live.remove(&id);
                for &u in &inst_ops[id as usize] {
                    if !ignore[u as usize] {
                        live.insert(u);
                    }
                }
                if live.len() > best_cnt {
                    best_cnt = live.len();
                    best_pos = order_pos[id as usize];
                    best_set = live.clone();
                }
            }
            peaks.push((best_cnt, best_pos, best_set.into_iter().collect()));
        }
        peaks.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));

        let peak_thresh = if force {
            1
        } else if color_mode >= 3 && live_insts < TGSM_COLOR_MIN_LIVE_INSTS {
            TGSM_COMPACT_PEAK_THRESHOLD
        } else {
            TGSM_PEAK_THRESHOLD
        };
        let max_peak = peaks.first().map_or(0, |p| p.0);
        if !force && max_peak < peak_thresh {
            return false;
        }
        let min_gap = if force {
            1
        } else if color_mode >= 3 && live_insts < TGSM_COLOR_MIN_LIVE_INSTS {
            TGSM_COMPACT_MIN_GAP
        } else if color_mode != 0 && live_insts < TGSM_MIN_LIVE_INSTS {
            TGSM_COLOR_SMALL_MIN_GAP
        } else {
            TGSM_MIN_GAP
        };
        let (in_loop, nat_loops) = self.tgsm_natural_loops(&tree);
        let mut loops_of: Vec<Vec<usize>> = vec![Vec::new(); n_blocks];
        for (lid, members) in nat_loops.iter().enumerate() {
            for &b in members {
                loops_of[b].push(lid);
            }
        }
        for ls in &mut loops_of {
            ls.sort_unstable();
            ls.dedup();
        }
        let mut loop_latches: Vec<Vec<usize>> = vec![Vec::new(); nat_loops.len()];
        for (lid, members) in nat_loops.iter().enumerate() {
            let h = members[0];
            let mset: HashSet<usize> = members.iter().copied().collect();
            for &p in &tree.preds[h] {
                if mset.contains(&p) {
                    loop_latches[lid].push(p);
                }
            }
        }
        let allow_in_loop_reloads = color_mode >= 2;
        let allow_same_iter_in_loop = color_mode == 5;

        // Dominance helper for ensuring `def_bb` dominates all reload blocks.
        let dominates = |a: usize, mut b: usize| -> bool {
            if a == b {
                return true;
            }
            if b >= n_blocks || tree.idom[b] == usize::MAX {
                return false;
            }
            while b != 0 && b != usize::MAX {
                let p = tree.idom[b];
                if p == a {
                    return true;
                }
                if p == b {
                    break;
                }
                b = p;
            }
            a == 0 && b < tree.idom.len() && tree.idom[b] != usize::MAX
        };

        // Score long-lived candidates crossing high-pressure peaks (modeled on `retain0033/plan.py`).
        let mut marked_peaks: Vec<usize> = Vec::new();
        let mut scored: HashMap<(u32, usize, usize), SpillCandidate> = HashMap::new();
        let tid_pos = flat_tid.map(|t| order_pos[t as usize]).unwrap_or(0);

        for (peak_cnt, peak_pos, live_vec) in peaks {
            if peak_cnt < peak_thresh {
                break;
            }
            if !force && marked_peaks.iter().any(|&p| p.abs_diff(peak_pos) < min_gap) {
                continue;
            }
            marked_peaks.push(peak_pos);

            for i in live_vec {
                if !self.tgsm_is_word_scalar(i) || self.tgsm_is_rematerializable(i) {
                    continue;
                }
                if phi_used[i as usize] || term_uses[i as usize] {
                    continue;
                }
                let def_bb = owner[i as usize];
                if def_bb == usize::MAX {
                    continue;
                }
                let is_same_iter_loop = in_loop[def_bb];
                if is_same_iter_loop {
                    if !allow_same_iter_in_loop || def_bb == 0 || is_phi_inst[i as usize] {
                        continue;
                    }
                    // Strictly same-iteration proof: `i` must NOT be live-in at ANY enclosing
                    // loop header and must NOT be live-out along ANY enclosing loop backedge!
                    let crosses_iter = loops_of[def_bb].iter().any(|&lid| {
                        let h = nat_loops[lid][0];
                        lo[h].contains(&i)
                            || loop_latches[lid].iter().any(|&lb| hi[lb].contains(&i))
                    });
                    if crosses_iter {
                        continue;
                    }
                }
                let def_p = order_pos[i as usize];
                if def_bb == 0 && flat_tid.is_some() && def_p <= tid_pos {
                    continue;
                }

                // Find immediate gap `[l, r)` straddling `peak_pos`.
                let mut l = def_p;
                let mut r = usize::MAX;
                for &u in &uses[i as usize] {
                    let up = order_pos[u as usize];
                    if up < peak_pos {
                        if up > l {
                            l = up;
                        }
                    } else if up < r {
                        r = up;
                    }
                }
                let eff_min_gap = if is_same_iter_loop {
                    min_gap.min(TGSM_COLOR_V5_INLOOP_MIN_GAP)
                } else {
                    min_gap
                };
                if r == usize::MAX || r <= l || r - l < eff_min_gap {
                    continue;
                }
                let gap = r - l;

                // Collect all late uses (`pos >= r`) grouped by block.
                let mut late_users: Vec<u32> = uses[i as usize]
                    .iter()
                    .copied()
                    .filter(|&u| order_pos[u as usize] >= r)
                    .collect();
                late_users.sort_by_key(|&u| order_pos[u as usize]);
                late_users.dedup();
                if late_users.is_empty()
                    || late_users.len() > TGSM_MAX_USES
                    || late_users.iter().any(|&u| {
                        let ubb = owner[u as usize];
                        is_phi_inst[u as usize]
                            || order_pos[u as usize] <= def_p
                            || ubb == usize::MAX
                            || (is_same_iter_loop && loops_of[ubb] != loops_of[def_bb])
                            || (!is_same_iter_loop && !allow_in_loop_reloads && in_loop[ubb])
                            || !dominates(def_bb, ubb)
                    })
                {
                    continue;
                }
                let mut by_blk: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
                for u in late_users {
                    by_blk.entry(owner[u as usize]).or_default().push(u);
                }
                let max_reload_blks = if is_same_iter_loop {
                    TGSM_V5_MAX_RELOAD_BLOCKS
                } else {
                    TGSM_MAX_RELOAD_BLOCKS
                };
                if by_blk.len() > max_reload_blks {
                    continue;
                }

                let pts = ((peak_cnt.saturating_sub(148).max(1) * 200) / (by_blk.len() + 1)) as u64;
                let entry = scored.entry((i, l, r)).or_insert_with(|| {
                    // Check if any `Cast::Bitcast(f32 <-> i32)` of `i` has late uses in the
                    // SAME reload blocks (`by_blk`), so we can peel it onto the exact same TGSM
                    // reload with 0 extra TGSM stores/loads (`P9-V5.3`).
                    let mut bitcast_peels = Vec::new();
                    for &u in &uses[i as usize] {
                        if let Op::Cast(Cast::Bitcast, V::Inst(src)) = self.insts[u as usize].op
                            && src == i
                            && self.tgsm_is_word_scalar(u)
                            && !phi_used[u as usize]
                            && !term_uses[u as usize]
                        {
                            let mut bc_by_blk: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
                            let mut bc_ok = true;
                            for &bu in &uses[u as usize] {
                                if order_pos[bu as usize] < r {
                                    continue;
                                }
                                let bub = owner[bu as usize];
                                if is_phi_inst[bu as usize] || !by_blk.contains_key(&bub) {
                                    bc_ok = false;
                                    break;
                                }
                                bc_by_blk.entry(bub).or_default().push(bu);
                            }
                            if bc_ok && !bc_by_blk.is_empty() {
                                for list in bc_by_blk.values_mut() {
                                    list.sort_by_key(|&id| order_pos[id as usize]);
                                    list.dedup();
                                }
                                bitcast_peels.push((u, bc_by_blk.into_iter().collect()));
                            }
                        }
                    }
                    SpillCandidate {
                        score: 0,
                        gap,
                        def_id: i,
                        def_bb,
                        is_phi: is_phi_inst[i as usize],
                        targets: by_blk.into_iter().collect(),
                        bitcast_peels,
                    }
                });
                entry.score += pts;
            }
        }

        if scored.is_empty() && color_mode < 4 {
            return false;
        }
        let mut ranked: Vec<SpillCandidate> = scored.into_values().collect();
        ranked.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then(b.gap.cmp(&a.gap))
                .then(a.def_id.cmp(&b.def_id))
        });

        // `WINMAC_M5_TGSM_DUP_FIX=1` (opt-in, default off): pre-coloring bidirectional
        // canonicalization (`val -> bitcast` AND `bitcast -> val`) onto a common root origin.
        // Strictly forbids occupancy expansion (every reload block of the absorbed alias must
        // already be in `base.targets`, so `occ` never grows and never crosses an overwriting
        // store — cf. `4653_base` `%2835`/`%2839`). Never reserves alias IDs in `used_defs`
        // prior to actual slot assignment.
        if dup_fix && ranked.len() > 1 {
            let bitcast_origin = |mut id: u32| -> u32 {
                for _ in 0..16 {
                    if !self.tgsm_is_word_scalar(id) {
                        break;
                    }
                    if let Op::Cast(Cast::Bitcast, V::Inst(src)) = self.insts[id as usize].op
                        && src != id
                        && self.tgsm_is_word_scalar(src)
                    {
                        id = src;
                    } else {
                        break;
                    }
                }
                id
            };
            let merge_peel = |peels: &mut Vec<(u32, Vec<(usize, Vec<u32>)>)>,
                              bc_id: u32,
                              extra_targets: Vec<(usize, Vec<u32>)>,
                              order_pos: &[usize]| {
                if let Some((_, existing)) = peels.iter_mut().find(|(id, _)| *id == bc_id) {
                    for (bb, mut ds) in extra_targets {
                        if let Some((_, ed)) = existing.iter_mut().find(|(eb, _)| *eb == bb) {
                            ed.extend(ds);
                            ed.sort_by_key(|&id| order_pos[id as usize]);
                            ed.dedup();
                        } else {
                            ds.sort_by_key(|&id| order_pos[id as usize]);
                            ds.dedup();
                            existing.push((bb, ds));
                        }
                    }
                    existing.sort_by_key(|(bb, _)| *bb);
                } else {
                    peels.push((bc_id, extra_targets));
                }
            };
            let mut dom_depth = vec![usize::MAX; n_blocks];
            for &b in &tree.order {
                if b == 0 {
                    dom_depth[0] = 0;
                } else {
                    let mut d = 0usize;
                    let mut cur = b;
                    let mut steps = 0usize;
                    while cur != 0 && cur < n_blocks && steps < n_blocks {
                        let p = tree.idom[cur];
                        if p == usize::MAX || p == cur {
                            d = usize::MAX;
                            break;
                        }
                        d += 1;
                        cur = p;
                        steps += 1;
                    }
                    dom_depth[b] = if cur == 0 { d } else { usize::MAX };
                }
            }
            let mut by_origin: std::collections::BTreeMap<u32, Vec<usize>> =
                std::collections::BTreeMap::new();
            for (idx, cand) in ranked.iter().enumerate() {
                let orig = bitcast_origin(cand.def_id);
                by_origin.entry(orig).or_default().push(idx);
            }
            let mut absorbed = vec![false; ranked.len()];
            for (orig, mut group) in by_origin {
                if group.len() < 2 {
                    continue;
                }
                // Prefer the candidate whose `def_id == orig`; otherwise sort by a
                // strict total order: dominator-tree depth ascending (if `a` strictly
                // dominates `b` then `dom_depth[a] < dom_depth[b]`), then score/gap
                // descending and `def_id` ascending — guaranteed transitive even for
                // 3+ partially-ordered aliases without `orig` in `ranked`.
                let base_idx = if let Some(&oi) =
                    group.iter().find(|&&gi| ranked[gi].def_id == orig)
                {
                    oi
                } else {
                    group.sort_by(|&a, &b| {
                        let ca = &ranked[a];
                        let cb = &ranked[b];
                        dom_depth[ca.def_bb]
                            .cmp(&dom_depth[cb.def_bb])
                            .then_with(|| cb.score.cmp(&ca.score))
                            .then_with(|| cb.gap.cmp(&ca.gap))
                            .then_with(|| ca.def_id.cmp(&cb.def_id))
                    });
                    group[0]
                };
                let base_def = ranked[base_idx].def_id;
                let base_bb = ranked[base_idx].def_bb;
                let base_blks: HashSet<usize> =
                    ranked[base_idx].targets.iter().map(|&(b, _)| b).collect();
                for alias_idx in group {
                    if alias_idx == base_idx || absorbed[alias_idx] {
                        continue;
                    }
                    let alias_ok = {
                        let a = &ranked[alias_idx];
                        a.def_id != base_def
                            && !a.is_phi
                            && dominates(base_bb, a.def_bb)
                            && a.targets.iter().all(|(b, _)| base_blks.contains(b))
                            && a.bitcast_peels
                                .iter()
                                .all(|(_, bt)| bt.iter().all(|(b, _)| base_blks.contains(b)))
                    };
                    if !alias_ok {
                        continue;
                    }
                    let alias_def = ranked[alias_idx].def_id;
                    let alias_score = ranked[alias_idx].score;
                    let alias_targets = ranked[alias_idx].targets.clone();
                    let alias_peels = ranked[alias_idx].bitcast_peels.clone();
                    let base = &mut ranked[base_idx];
                    base.score = base.score.max(alias_score);
                    merge_peel(&mut base.bitcast_peels, alias_def, alias_targets, &order_pos);
                    for (pid, ptargets) in alias_peels {
                        merge_peel(&mut base.bitcast_peels, pid, ptargets, &order_pos);
                    }
                    absorbed[alias_idx] = true;
                }
            }
            let mut keep_idx = 0usize;
            ranked.retain(|_| {
                let keep = !absorbed[keep_idx];
                keep_idx += 1;
                keep
            });
            ranked.sort_by(|a, b| {
                b.score
                    .cmp(&a.score)
                    .then(b.gap.cmp(&a.gap))
                    .then(a.def_id.cmp(&b.def_id))
            });
        }

        let mut assignments: Vec<(usize, SpillCandidate)> = Vec::new();
        let mut snap_assignments: Vec<(usize, SnapCandidate)> = Vec::new();
        let mut used_defs: HashSet<u32> = HashSet::new();
        let phys_slots: usize;
        if color_mode == 0 {
            for mut cand in ranked {
                if !used_defs.insert(cand.def_id) {
                    continue;
                }
                // Never peel a Bitcast that is already staged as its own candidate, and reserve
                // peeled Bitcast IDs so they are not also allocated a duplicate TGSM slot.
                cand.bitcast_peels.retain(|(bc_id, _)| used_defs.insert(*bc_id));
                let slot = assignments.len();
                assignments.push((slot, cand));
                if assignments.len() == cap {
                    break;
                }
            }
            phys_slots = assignments.len();
        } else {
            // Exact CFG-interference graph coloring (`P10-V6.1` + `W6-1` `V10-1`): pack up to
            // `max_values` non-overlapping staged candidates into strictly `<= cap` physical TGSM slots!
            let max_val_cap = if color_mode == 5 {
                TGSM_COLOR_V5_MAX_VALUES
            } else {
                TGSM_COLOR_MAX_VALUES
            };
            let max_values = (cap * 3).min(max_val_cap);
            let mut slot_occ: Vec<HashSet<usize>> = Vec::new();

            // `W4-3` (`V8-2`, `color_mode >= 4`): Discover & color `G47` write-only loop-carried
            // snapshot accumulators (`header_phi -> join_phi -> exit_phi`) before regular spills
            // so hot raymarch loops (light gathering, ray-traced lighting) reclaim
            // live loop registers with 0 ops on the hot `keep` path and 0 barriers!
            if color_mode >= 4 && !nat_loops.is_empty() {
                let mut phi_users: Vec<Vec<u32>> = vec![Vec::new(); self.insts.len()];
                for &b in &tree.order {
                    for &pid in &self.blocks[b].phis {
                        if let Op::Phi(inc) = &self.insts[pid as usize].op {
                            for &(v, _) in inc {
                                if let V::Inst(u) = v {
                                    phi_users[u as usize].push(pid);
                                }
                            }
                        }
                    }
                }
                let mut seen_headers: HashSet<usize> = HashSet::new();
                let mut snaps: Vec<SnapCandidate> = Vec::new();
                for (lid, members) in nat_loops.iter().enumerate() {
                    let h_bb = members[0];
                    if tree.preds[h_bb].len() != 2 || !seen_headers.insert(h_bb) {
                        continue;
                    }
                    let loop_set: HashSet<usize> = members.iter().copied().collect();
                    for &hp in &self.blocks[h_bb].phis {
                        if !self.tgsm_is_word_scalar(hp)
                            || term_uses[hp as usize]
                            || !uses[hp as usize].is_empty()
                            || phi_users[hp as usize].len() != 1
                        {
                            continue;
                        }
                        let jp = phi_users[hp as usize][0];
                        if !is_phi_inst[jp as usize]
                            || term_uses[jp as usize]
                            || !uses[jp as usize].is_empty()
                        {
                            continue;
                        }
                        let j_bb = owner[jp as usize];
                        if j_bb == usize::MAX
                            || j_bb == h_bb
                            || !loop_set.contains(&j_bb)
                            || loops_of[j_bb] != loops_of[h_bb]
                        {
                            continue;
                        }
                        let Op::Phi(h_inc) = &self.insts[hp as usize].op else {
                            continue;
                        };
                        if h_inc.len() != 2 {
                            continue;
                        }
                        let (seed, pre_bb, latch_bb) =
                            if h_inc[0].0 == V::Inst(jp) && loop_set.contains(&h_inc[0].1) {
                                (h_inc[1].0, h_inc[1].1, h_inc[0].1)
                            } else if h_inc[1].0 == V::Inst(jp) && loop_set.contains(&h_inc[1].1) {
                                (h_inc[0].0, h_inc[0].1, h_inc[1].1)
                            } else {
                                continue;
                            };
                        if loop_set.contains(&pre_bb)
                            || !dominates(pre_bb, h_bb)
                            || !dominates(pre_bb, j_bb)
                            || !dominates(j_bb, latch_bb)
                            || successors(self.blocks[pre_bb].term).len() != 1
                            || successors(self.blocks[pre_bb].term)[0] != h_bb
                            || seed == V::Inst(hp)
                            || seed == V::Inst(jp)
                            || !loop_set.contains(&latch_bb)
                        {
                            continue;
                        }
                        if let V::Inst(si) = seed {
                            let sb = owner[si as usize];
                            if sb == usize::MAX || !dominates(sb, pre_bb) {
                                continue;
                            }
                        }
                        let Op::Phi(j_inc) = &self.insts[jp as usize].op else {
                            continue;
                        };
                        if j_inc.len() != 2 {
                            continue;
                        }
                        let (keep_bb, update_val, update_bb) =
                            if j_inc[0].0 == V::Inst(hp) && loop_set.contains(&j_inc[0].1) {
                                (j_inc[0].1, j_inc[1].0, j_inc[1].1)
                            } else if j_inc[1].0 == V::Inst(hp) && loop_set.contains(&j_inc[1].1) {
                                (j_inc[1].1, j_inc[0].0, j_inc[0].1)
                            } else {
                                continue;
                            };
                        if keep_bb == update_bb
                            || !loop_set.contains(&update_bb)
                            || loops_of[update_bb] != loops_of[h_bb]
                            || dominates(j_bb, update_bb)
                            || successors(self.blocks[update_bb].term).len() != 1
                            || successors(self.blocks[update_bb].term)[0] != j_bb
                            || update_val == V::Inst(hp)
                            || update_val == V::Inst(jp)
                        {
                            continue;
                        }
                        if let V::Inst(ui) = update_val {
                            let ub = owner[ui as usize];
                            if ub == usize::MAX || !dominates(ub, update_bb) {
                                continue;
                            }
                        }
                        // Confirm neither `update_bb` nor `j_bb` is reachable from `j_bb` without
                        // passing through `h_bb` (rules out irreducible intra-loop cycles!).
                        let mut re_seen = vec![false; n_blocks];
                        let mut re_stk: Vec<usize> = successors(self.blocks[j_bb].term)
                            .iter()
                            .copied()
                            .filter(|&s| s != h_bb && loop_set.contains(&s))
                            .collect();
                        let mut re_enters = false;
                        while let Some(cur) = re_stk.pop() {
                            if cur == j_bb || cur == update_bb {
                                re_enters = true;
                                break;
                            }
                            if re_seen[cur] {
                                continue;
                            }
                            re_seen[cur] = true;
                            for &s in successors(self.blocks[cur].term).iter() {
                                if s != h_bb && loop_set.contains(&s) && !re_seen[s] {
                                    re_stk.push(s);
                                }
                            }
                        }
                        if re_enters {
                            continue;
                        }
                        // Every PHI user of `jp` other than `hp` must be an exit `Phi` strictly
                        // outside `loop_set` receiving `(jp, ex_bb)` from `ex_bb ∈ loop_set`.
                        let mut exits_map: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
                        let mut ok_exits = true;
                        for &u in &phi_users[jp as usize] {
                            if u == hp {
                                continue;
                            }
                            let ub = owner[u as usize];
                            if ub == usize::MAX
                                || loop_set.contains(&ub)
                                || !is_phi_inst[u as usize]
                            {
                                ok_exits = false;
                                break;
                            }
                            let Op::Phi(e_inc) = &self.insts[u as usize].op else {
                                ok_exits = false;
                                break;
                            };
                            for &(ev, ep) in e_inc {
                                if ev == V::Inst(jp) {
                                    if !loop_set.contains(&ep) || !dominates(j_bb, ep) {
                                        ok_exits = false;
                                        break;
                                    }
                                    exits_map.entry(ep).or_default().push(u);
                                }
                            }
                            if !ok_exits {
                                break;
                            }
                        }
                        if !ok_exits || exits_map.is_empty() {
                            continue;
                        }
                        for v in exits_map.values_mut() {
                            v.sort_unstable();
                            v.dedup();
                        }
                        snaps.push(SnapCandidate {
                            loop_id: lid,
                            header_phi: hp,
                            join_phi: jp,
                            h_bb,
                            j_bb,
                            pre_bb,
                            update_bb,
                            seed,
                            update_val,
                            exits: exits_map.into_iter().collect(),
                        });
                    }
                }
                let snap_limit = TGSM_MAX_SNAP_SLOTS.min(cap);
                let mut snap_touched_phis: HashSet<u32> = HashSet::new();
                for snap in snaps {
                    if snap_assignments.len() >= snap_limit {
                        break;
                    }
                    if snap_touched_phis.contains(&snap.header_phi)
                        || snap_touched_phis.contains(&snap.join_phi)
                        || snap.exits.iter().any(|(_, eps)| {
                            eps.iter().any(|ep| used_defs.contains(ep))
                        })
                        || matches!(snap.seed, V::Inst(si) if used_defs.contains(&si))
                        || matches!(snap.update_val, V::Inst(ui) if used_defs.contains(&ui))
                    {
                        continue;
                    }
                    let mut occ: HashSet<usize> = nat_loops[snap.loop_id].iter().copied().collect();
                    occ.insert(snap.pre_bb);
                    for &enc in &loops_of[snap.pre_bb] {
                        occ.extend(nat_loops[enc].iter().copied());
                    }
                    let chosen_slot = slot_occ
                        .iter()
                        .position(|used| used.is_disjoint(&occ))
                        .or_else(|| {
                            if slot_occ.len() < cap {
                                slot_occ.push(HashSet::new());
                                Some(slot_occ.len() - 1)
                            } else {
                                None
                            }
                        });
                    if let Some(s) = chosen_slot {
                        slot_occ[s].extend(occ);
                        used_defs.insert(snap.header_phi);
                        used_defs.insert(snap.join_phi);
                        snap_touched_phis.insert(snap.header_phi);
                        snap_touched_phis.insert(snap.join_phi);
                        for (_, eps) in &snap.exits {
                            snap_touched_phis.extend(eps.iter().copied());
                        }
                        snap_assignments.push((s, snap));
                    }
                }
            }

            for mut cand in ranked {
                if assignments.len() >= max_values || !used_defs.insert(cand.def_id) {
                    continue;
                }
                let occ = Self::tgsm_occupied_blocks(
                    cand.def_bb,
                    &cand.targets,
                    &tree.preds,
                    &loops_of,
                    &nat_loops,
                );
                let chosen_slot = slot_occ
                    .iter()
                    .position(|used| used.is_disjoint(&occ))
                    .or_else(|| {
                        if slot_occ.len() < cap {
                            slot_occ.push(HashSet::new());
                            Some(slot_occ.len() - 1)
                        } else {
                            None
                        }
                    });
                if let Some(s) = chosen_slot {
                    slot_occ[s].extend(occ);
                    cand.bitcast_peels.retain(|(bc_id, _)| used_defs.insert(*bc_id));
                    assignments.push((s, cand));
                }
            }
            phys_slots = slot_occ.len();
        }
        if (assignments.is_empty() && snap_assignments.is_empty()) || phys_slots == 0 {
            return false;
        }

        // Ensure `lane = dx.op.flattenedThreadIdInGroup.i32(96)` exists at/near top of block 0.
        let i32t = self.int(32);
        let f32t = self.float();
        let lane_id = if let Some(tid) = flat_tid {
            tid
        } else {
            let fty = self.func_ty(i32t, vec![i32t]);
            let _ = self.ptr(fty);
            let f = self.function("dx.op.flattenedThreadIdInGroup.i32", fty, Some(Attr::ReadNone), false);
            let opc96 = self.i32(96);
            let base = self.blocks[0].body.len();
            let V::Inst(tid) = self.call(0, f, vec![opc96]) else {
                unreachable!()
            };
            let tail = self.blocks[0].body.split_off(base);
            self.blocks[0].body.splice(0..0, tail);
            tid
        };
        let lane = V::Inst(lane_id);

        // Allocate zero-barrier bank-conflict-free TGSM array `[lane_stride * phys_slots x i32]` in addrspace(3).
        let arr_ty = self.array(lane_stride * (phys_slots as u32), i32t);
        let global = self.global("retain", arr_ty, 3);

        for (slot, cand) in &assignments {
            let slot = *slot;
            let v = V::Inst(cand.def_id);
            let v_ty = self.insts[cand.def_id as usize].ty;
            let k = self.i32((slot as u32) * lane_stride);

            // 1. Insert store right after `def` (or at block 0/start for Phi).
            let start = if cand.is_phi {
                if cand.def_bb == 0 {
                    self.blocks[0]
                        .body
                        .iter()
                        .position(|&x| x == lane_id)
                        .unwrap()
                        + 1
                } else {
                    0
                }
            } else {
                self.blocks[cand.def_bb]
                    .body
                    .iter()
                    .position(|&x| x == cand.def_id)
                    .unwrap()
                    + 1
            };
            let base = self.blocks[cand.def_bb].body.len();
            let idx = if slot == 0 {
                lane
            } else {
                self.bin(cand.def_bb, Bin::Add, lane, k)
            };
            let ptr = self.element(cand.def_bb, global, idx);
            let scalar = if v_ty == f32t {
                self.cast(cand.def_bb, Cast::Bitcast, v, i32t)
            } else {
                v
            };
            self.store(cand.def_bb, ptr, scalar);
            let added = self.blocks[cand.def_bb].body.split_off(base);
            self.blocks[cand.def_bb].body.splice(start..start, added);

            // 2. Insert reload right before the earliest late use (of `v` or any peeled `Bitcast`)
            //    in each target block `u_bb`.
            for (u_bb, dests) in &cand.targets {
                let mut earliest_pos = self.blocks[*u_bb]
                    .body
                    .iter()
                    .position(|&x| x == dests[0])
                    .unwrap();
                for (_, bc_targets) in &cand.bitcast_peels {
                    if let Some((_, bc_dests)) = bc_targets.iter().find(|(b, _)| b == u_bb)
                        && let Some(p) = self.blocks[*u_bb]
                            .body
                            .iter()
                            .position(|&x| x == bc_dests[0])
                        && p < earliest_pos
                    {
                        earliest_pos = p;
                    }
                }
                let at = earliest_pos;
                let base = self.blocks[*u_bb].body.len();
                let idx = if slot == 0 {
                    lane
                } else {
                    self.bin(*u_bb, Bin::Add, lane, k)
                };
                let src_ptr = self.element(*u_bb, global, idx);
                let fresh = self.load(*u_bb, src_ptr);
                let mut f32_view: Option<V> = None;
                let repl = if v_ty == f32t {
                    let fv = self.cast(*u_bb, Cast::Bitcast, fresh, f32t);
                    f32_view = Some(fv);
                    fv
                } else {
                    fresh
                };
                for &d in dests {
                    let swapped = swap_operand(&mut self.insts[d as usize].op, v, repl);
                    debug_assert!(swapped > 0);
                }
                for (bc_id, bc_targets) in &cand.bitcast_peels {
                    let Some((_, bc_dests)) = bc_targets.iter().find(|(b, _)| b == u_bb) else {
                        continue;
                    };
                    let bc_ty = self.insts[*bc_id as usize].ty;
                    let bc_repl = if bc_ty == i32t {
                        fresh
                    } else if let Some(fv) = f32_view {
                        fv
                    } else {
                        let fv = self.cast(*u_bb, Cast::Bitcast, fresh, f32t);
                        f32_view = Some(fv);
                        fv
                    };
                    for &d in bc_dests {
                        swap_operand(&mut self.insts[d as usize].op, V::Inst(*bc_id), bc_repl);
                    }
                }
                let added = self.blocks[*u_bb].body.split_off(base);
                self.blocks[*u_bb].body.splice(at..at, added);
            }
        }

        // Emit `W4-3` (`V8-2`, `color_mode >= 4`) `G47` write-only loop-carried TGSM snapshots:
        // store `seed` at end of `pre_bb`, store `update_val` at end of `update_bb`, load at
        // end of each unique exit predecessor `ex_bb`, and remove `header_phi` + `join_phi`.
        for (slot, snap) in &snap_assignments {
            let slot = *slot;
            let v_ty = self.insts[snap.header_phi as usize].ty;
            let k = self.i32((slot as u32) * lane_stride);

            // 1. Seed store at end of `pre_bb` and update store at end of `update_bb`.
            for &(bb, val) in &[(snap.pre_bb, snap.seed), (snap.update_bb, snap.update_val)] {
                let idx = if slot == 0 {
                    lane
                } else {
                    self.bin(bb, Bin::Add, lane, k)
                };
                let ptr = self.element(bb, global, idx);
                let scalar = if v_ty == f32t {
                    self.cast(bb, Cast::Bitcast, val, i32t)
                } else {
                    val
                };
                self.store(bb, ptr, scalar);
            }

            // 2. Exit loads at end of each unique `ex_bb` feeding exit PHIs.
            for (ex_bb, exit_phis) in &snap.exits {
                let idx = if slot == 0 {
                    lane
                } else {
                    self.bin(*ex_bb, Bin::Add, lane, k)
                };
                let ptr = self.element(*ex_bb, global, idx);
                let fresh = self.load(*ex_bb, ptr);
                let repl = if v_ty == f32t {
                    self.cast(*ex_bb, Cast::Bitcast, fresh, f32t)
                } else {
                    fresh
                };
                for &ep in exit_phis {
                    if let Op::Phi(inc) = &mut self.insts[ep as usize].op {
                        for (ev, eb) in inc.iter_mut() {
                            if *ev == V::Inst(snap.join_phi) && *eb == *ex_bb {
                                *ev = repl;
                            }
                        }
                    }
                }
            }

            // 3. Remove the now-dead `header_phi` and `join_phi` pair.
            self.blocks[snap.h_bb].phis.retain(|&p| p != snap.header_phi);
            self.blocks[snap.j_bb].phis.retain(|&p| p != snap.join_phi);
        }

        self.drop_dead();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{Attr, Bin, Module, Op, Term};

    #[test]
    fn tgsm_spill_stages_long_lived_value_without_barriers() {
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);
        let b0 = m.new_block();

        let tid_ty = m.func_ty(i32t, vec![i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function(
            "dx.op.flattenedThreadIdInGroup.i32",
            tid_ty,
            Some(Attr::ReadNone),
            false,
        );
        let sink_ty = m.func_ty(void, vec![i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.rawBufferStore.i32", sink_ty, None, false);

        let c96 = m.i32(96);
        let c1 = m.i32(1);
        let c7 = m.i32(7);
        let lane = m.call(b0, tid_fn, vec![c96]);
        let early = m.bin(b0, Bin::Add, lane, c7);
        let mut cur = lane;
        for _ in 0..8 {
            cur = m.bin(b0, Bin::Add, cur, c1);
        }
        let combined = m.bin(b0, Bin::Xor, cur, early);
        let _ = m.call(b0, sink_fn, vec![combined]);
        m.terminate(b0, Term::Ret);

        assert!(m.globals.is_empty());
        assert!(m.tgsm_spill(4, 0, 32, true));
        assert_eq!(m.globals.len(), 1);
        assert_eq!(m.globals[0].space, 3);
        let has_store = m.blocks[0]
            .body
            .iter()
            .any(|&i| matches!(m.insts[i as usize].op, Op::Store(..)));
        let has_load = m.blocks[0]
            .body
            .iter()
            .any(|&i| matches!(m.insts[i as usize].op, Op::Load(..)));
        assert!(has_store && has_load);
        // Zero barriers inserted!
        let has_barrier = m.blocks[0].body.iter().any(|&i| {
            matches!(&m.insts[i as usize].op, Op::Call(fid, _) if m.funcs[*fid as usize].name == "dx.op.barrier")
        });
        assert!(!has_barrier);
    }

    #[test]
    fn tgsm_loop_blocks_marks_outer_loop_across_nested_inner_loop() {
        let mut m = Module::default();
        let void = m.void();
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);
        let b_entry = m.new_block();
        let b_outer_h = m.new_block();
        let b_outer_pre = m.new_block();
        let b_inner_h = m.new_block();
        let b_inner_latch = m.new_block();
        let b_outer_latch = m.new_block();
        let b_exit = m.new_block();
        let cond = m.bool(true);
        m.terminate(b_entry, Term::Br(b_outer_h));
        m.terminate(b_outer_h, Term::Br(b_outer_pre));
        m.terminate(b_outer_pre, Term::Br(b_inner_h));
        m.terminate(b_inner_h, Term::Br(b_inner_latch));
        m.terminate(b_inner_latch, Term::CondBr(cond, b_inner_h, b_outer_latch));
        m.terminate(b_outer_latch, Term::CondBr(cond, b_outer_h, b_exit));
        m.terminate(b_exit, Term::Ret);

        let tree = m.dominator_tree();
        let in_loop = m.tgsm_natural_loops(&tree).0;
        assert!(!in_loop[b_entry]);
        assert!(in_loop[b_outer_h]);
        assert!(in_loop[b_outer_pre], "outer loop block before inner header must be marked in_loop");
        assert!(in_loop[b_inner_h]);
        assert!(in_loop[b_inner_latch]);
        assert!(in_loop[b_outer_latch]);
        assert!(!in_loop[b_exit]);
    }

    #[test]
    fn tgsm_spill_coloring_packs_disjoint_blocks_into_one_physical_slot() {
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);
        let b0 = m.new_block();
        let b1 = m.new_block();
        let b2 = m.new_block();
        let b3 = m.new_block();

        let tid_ty = m.func_ty(i32t, vec![i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function(
            "dx.op.flattenedThreadIdInGroup.i32",
            tid_ty,
            Some(Attr::ReadNone),
            false,
        );
        let sink_ty = m.func_ty(void, vec![i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.rawBufferStore.i32", sink_ty, None, false);

        let c96 = m.i32(96);
        let c1 = m.i32(1);
        let c7 = m.i32(7);
        let c13 = m.i32(13);
        let lane = m.call(b0, tid_fn, vec![c96]);
        // Value A: defined in b0, reloaded in b1 (occ(A) = {b0, b1})
        let val_a = m.bin(b0, Bin::Add, lane, c7);
        let mut cur = lane;
        for _ in 0..6 {
            cur = m.bin(b0, Bin::Add, cur, c1);
        }
        m.terminate(b0, Term::Br(b1));
        let use_a = m.bin(b1, Bin::Xor, cur, val_a);
        let _ = m.call(b1, sink_fn, vec![use_a]);
        m.terminate(b1, Term::Br(b2));

        // Value B: defined in b2, reloaded in b3 (occ(B) = {b2, b3} -> disjoint from {b0, b1}!)
        let val_b = m.bin(b2, Bin::Add, lane, c13);
        let mut cur2 = lane;
        for _ in 0..6 {
            cur2 = m.bin(b2, Bin::Add, cur2, c1);
        }
        m.terminate(b2, Term::Br(b3));
        let use_b = m.bin(b3, Bin::Xor, cur2, val_b);
        let _ = m.call(b3, sink_fn, vec![use_b]);
        m.terminate(b3, Term::Ret);

        // Cap = 1 physical slot (32 dwords) must stage BOTH val_a AND val_b via coloring!
        assert!(m.tgsm_spill(1, 1, 32, true));
        assert_eq!(m.globals.len(), 1);
        assert_eq!(m.globals[0].space, 3);
        let stores: usize = m
            .blocks
            .iter()
            .map(|b| b.body.iter().filter(|&&i| matches!(m.insts[i as usize].op, Op::Store(..))).count())
            .sum();
        let loads: usize = m
            .blocks
            .iter()
            .map(|b| b.body.iter().filter(|&&i| matches!(m.insts[i as usize].op, Op::Load(..))).count())
            .sum();
        assert_eq!(stores, 2, "both disjoint values should share physical slot 0");
        assert_eq!(loads, 2, "both disjoint values should reload from physical slot 0");
    }

    #[test]
    fn tgsm_spill_w64_uses_64_lane_stride_and_caps_physical_slots_below_8kib() {
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);
        let b0 = m.new_block();

        let tid_ty = m.func_ty(i32t, vec![i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function(
            "dx.op.flattenedThreadIdInGroup.i32",
            tid_ty,
            Some(Attr::ReadNone),
            false,
        );
        let sink_ty = m.func_ty(void, vec![i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.rawBufferStore.i32", sink_ty, None, false);

        let c96 = m.i32(96);
        let c1 = m.i32(1);
        let c7 = m.i32(7);
        let c11 = m.i32(11);
        let lane = m.call(b0, tid_fn, vec![c96]);
        let v1 = m.bin(b0, Bin::Add, lane, c7);
        let v2 = m.bin(b0, Bin::Add, lane, c11);
        let mut cur = lane;
        for _ in 0..8 {
            cur = m.bin(b0, Bin::Add, cur, c1);
        }
        let s1 = m.bin(b0, Bin::Xor, cur, v1);
        let s2 = m.bin(b0, Bin::Xor, s1, v2);
        let _ = m.call(b0, sink_fn, vec![s2]);
        m.terminate(b0, Term::Ret);

        // With 64-lane stride and max_slots=48 -> cap_w64 = 24 slots (<= 6 KiB).
        // Two live values allocate `[128 x i32]` (`2 * 64` dwords = 512 B) with 0 barriers.
        assert!(m.tgsm_spill(48, 3, 64, true));
        assert_eq!(m.globals.len(), 1);
        assert_eq!(m.globals[0].space, 3);
        let arr_len = match &m.types[m.globals[0].ty.0 as usize] {
            super::super::super::TypeDef::Array(n, _) => *n,
            other => panic!("expected TGSM array global, got {other:?}"),
        };
        assert!(arr_len >= 64 && arr_len % 64 == 0, "expected 64-lane-strided array, got {arr_len}");
        assert!(arr_len <= 32 * 64, "64-thread TGSM must stay <= 8 KiB (32 slots)");
    }

    #[test]
    fn tgsm_spill_v4_snapshots_write_only_loop_carried_phi_zero_barriers() {
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let f32t = m.float();
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);

        let tid_ty = m.func_ty(i32t, vec![i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function(
            "dx.op.flattenedThreadIdInGroup.i32",
            tid_ty,
            Some(Attr::ReadNone),
            false,
        );
        let sink_ty = m.func_ty(void, vec![f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.rawBufferStore.f32", sink_ty, None, false);

        let b_pre = m.new_block();
        let b_hdr = m.new_block();
        let b_upd = m.new_block();
        let b_keep = m.new_block();
        let b_join = m.new_block();
        let b_exit = m.new_block();

        let c96 = m.i32(96);
        let c1 = m.i32(1);
        let z0 = m.f32(0);
        let one = m.f32(1.0f32.to_bits());
        let lane = m.call(b_pre, tid_fn, vec![c96]);
        let cond = m.cmp(b_pre, super::super::super::pred::NE, lane, c1);
        m.terminate(b_pre, Term::Br(b_hdr));

        // Write-only loop-carried snapshot accumulator `hp -> jp -> exit_phi`.
        let hp = m.phi(b_hdr, f32t);
        m.terminate(b_hdr, Term::CondBr(cond, b_upd, b_keep));

        let fresh_val = m.cast(b_upd, super::super::super::Cast::UiToFp, lane, f32t);
        let upd_val = m.bin(b_upd, Bin::Add, fresh_val, one);
        m.terminate(b_upd, Term::Br(b_join));

        m.terminate(b_keep, Term::Br(b_join));

        let jp = m.phi(b_join, f32t);
        m.set_phi(jp, vec![(upd_val, b_upd), (hp, b_keep)]);
        m.set_phi(hp, vec![(z0, b_pre), (jp, b_join)]);
        m.terminate(b_join, Term::CondBr(cond, b_hdr, b_exit));

        let exit_phi = m.phi(b_exit, f32t);
        m.set_phi(exit_phi, vec![(jp, b_join)]);
        let _ = m.call(b_exit, sink_fn, vec![exit_phi]);
        m.terminate(b_exit, Term::Ret);

        let super::super::super::V::Inst(hp_i) = hp else { unreachable!() };
        let super::super::super::V::Inst(jp_i) = jp else { unreachable!() };

        assert!(m.tgsm_spill(16, 4, 32, true));
        // Both `hp` and `jp` are removed from loop PHIs; `b_keep` stays 100% empty (0 ops)!
        assert!(!m.blocks[b_hdr].phis.contains(&hp_i));
        assert!(!m.blocks[b_join].phis.contains(&jp_i));
        assert!(m.blocks[b_keep].body.is_empty());
        // Seed store in `b_pre`, update store in `b_upd`, exit load in `b_join`, 0 barriers!
        assert!(m.blocks[b_pre].body.iter().any(|&i| matches!(m.insts[i as usize].op, Op::Store(..))));
        assert!(m.blocks[b_upd].body.iter().any(|&i| matches!(m.insts[i as usize].op, Op::Store(..))));
        assert!(m.blocks[b_join].body.iter().any(|&i| matches!(m.insts[i as usize].op, Op::Load(..))));
        super::super::check::ssa(&m).expect("tgsm_spill v4 snap must preserve valid SSA");
    }

    #[test]
    fn tgsm_spill_v4_rejects_loop_phi_read_inside_body() {
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let f32t = m.float();
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);

        let tid_ty = m.func_ty(i32t, vec![i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function(
            "dx.op.flattenedThreadIdInGroup.i32",
            tid_ty,
            Some(Attr::ReadNone),
            false,
        );
        let sink_ty = m.func_ty(void, vec![f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.rawBufferStore.f32", sink_ty, None, false);

        let b_pre = m.new_block();
        let b_hdr = m.new_block();
        let b_upd = m.new_block();
        let b_keep = m.new_block();
        let b_join = m.new_block();
        let b_exit = m.new_block();

        let c96 = m.i32(96);
        let c1 = m.i32(1);
        let z0 = m.f32(0);
        let one = m.f32(1.0f32.to_bits());
        let lane = m.call(b_pre, tid_fn, vec![c96]);
        let cond = m.cmp(b_pre, super::super::super::pred::NE, lane, c1);
        m.terminate(b_pre, Term::Br(b_hdr));

        let hp = m.phi(b_hdr, f32t);
        m.terminate(b_hdr, Term::CondBr(cond, b_upd, b_keep));

        // Reads `hp` in loop body (`hp + 1.0`): NOT write-only, must NOT snapshot!
        let upd_val = m.bin(b_upd, Bin::Add, hp, one);
        m.terminate(b_upd, Term::Br(b_join));
        m.terminate(b_keep, Term::Br(b_join));

        let jp = m.phi(b_join, f32t);
        m.set_phi(jp, vec![(upd_val, b_upd), (hp, b_keep)]);
        m.set_phi(hp, vec![(z0, b_pre), (jp, b_join)]);
        m.terminate(b_join, Term::CondBr(cond, b_hdr, b_exit));

        let exit_phi = m.phi(b_exit, f32t);
        m.set_phi(exit_phi, vec![(jp, b_join)]);
        let _ = m.call(b_exit, sink_fn, vec![exit_phi]);
        m.terminate(b_exit, Term::Ret);

        let super::super::super::V::Inst(hp_i) = hp else { unreachable!() };
        let super::super::super::V::Inst(jp_i) = jp else { unreachable!() };
        let _ = m.tgsm_spill(16, 4, 32, true);
        assert!(m.blocks[b_hdr].phis.contains(&hp_i));
        assert!(m.blocks[b_join].phis.contains(&jp_i));
    }

    #[test]
    fn tgsm_spill_v5_stages_same_iter_outer_loop_value_and_rejects_cross_iter() {
        // As in light gathering: a value defined in outer loop `b_hdr` and used
        // only later in the SAME outer-loop iteration (`b_tail`, after inner work `b_mid`) is
        // safely staged into zero-barrier TGSM under `color_mode == 5`, while a value live
        // across the backedge is strictly rejected!
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);

        let tid_ty = m.func_ty(i32t, vec![i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function(
            "dx.op.flattenedThreadIdInGroup.i32",
            tid_ty,
            Some(Attr::ReadNone),
            false,
        );
        let sink_ty = m.func_ty(void, vec![i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.rawBufferStore.i32", sink_ty, None, false);

        let b_pre = m.new_block();
        let b_hdr = m.new_block();
        let b_mid = m.new_block();
        let b_tail = m.new_block();
        let b_exit = m.new_block();

        let c96 = m.i32(96);
        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c7 = m.i32(7);
        let lane = m.call(b_pre, tid_fn, vec![c96]);
        m.terminate(b_pre, Term::Br(b_hdr));

        let iv = m.phi(b_hdr, i32t);
        let same_iter = m.bin(b_hdr, Bin::Add, iv, lane); // defined in loop, used only in b_tail!
        m.terminate(b_hdr, Term::Br(b_mid));

        // Simulate high-pressure work between `b_hdr` and `b_tail`.
        let mut cur = lane;
        for _ in 0..8 {
            cur = m.bin(b_mid, Bin::Xor, cur, c7);
        }
        m.terminate(b_mid, Term::Br(b_tail));

        let comb = m.bin(b_tail, Bin::Add, same_iter, cur);
        let _ = m.call(b_tail, sink_fn, vec![comb]);
        let next_iv = m.bin(b_tail, Bin::Add, iv, c1);
        let cond = m.cmp(b_tail, super::super::super::pred::IULT, next_iv, c7);
        m.terminate(b_tail, Term::CondBr(cond, b_hdr, b_exit));
        m.set_phi(iv, vec![(c0, b_pre), (next_iv, b_tail)]);
        m.terminate(b_exit, Term::Ret);

        // Mode 4 and Mode 6 strictly skip in-loop defs (`false`); Mode 5 stages `same_iter` cleanly!
        assert!(!m.tgsm_spill(48, 4, 32, true));
        assert!(!m.tgsm_spill(48, 6, 32, true));
        assert!(m.tgsm_spill(48, 5, 32, true));
        assert!(m.blocks[b_hdr].body.iter().any(|&i| matches!(m.insts[i as usize].op, Op::Store(..))));
        assert!(m.blocks[b_tail].body.iter().any(|&i| matches!(m.insts[i as usize].op, Op::Load(..))));
        super::super::check::ssa(&m).expect("tgsm_spill v5 must preserve valid SSA");
    }

    #[test]
    fn tgsm_spill_v6_coexists_with_existing_lds_and_barriers_within_budget() {
        // As in one shader for light under water (`520 B` existing `@exchange`)
        // and one for shadow masks (`2,832 B` existing LDS + barriers):
        // - Mode 5 rejects because of existing `addrspace(3)` / `dx.op.barrier`.
        // - Mode 6 allocates lane-private `@retain` strictly within Apple10's `<= 6,144 B` budget.
        // - Over-budget existing TGSM (`5,200 B` leaves `3 < 4` 64T slots) is strictly rejected!
        let make_mod = |existing_dwords: u32| -> (Module, usize, usize) {
            let mut m = Module::default();
            let void = m.void();
            let i32t = m.int(32);
            let main_ty = m.func_ty(void, vec![]);
            let _ = m.ptr(main_ty);
            let _main = m.function("main", main_ty, None, true);

            let lds_ty = m.array(existing_dwords, i32t);
            let _lds = m.global("exchange", lds_ty, 3);

            let tid_ty = m.func_ty(i32t, vec![i32t]);
            let _ = m.ptr(tid_ty);
            let tid_fn = m.function(
                "dx.op.flattenedThreadIdInGroup.i32",
                tid_ty,
                Some(Attr::ReadNone),
                false,
            );
            let bar_ty = m.func_ty(void, vec![i32t, i32t]);
            let _ = m.ptr(bar_ty);
            let bar_fn = m.function("dx.op.barrier", bar_ty, None, false);
            let sink_ty = m.func_ty(void, vec![i32t]);
            let _ = m.ptr(sink_ty);
            let sink_fn = m.function("dx.op.rawBufferStore.i32", sink_ty, None, false);

            let b0 = m.new_block();
            let b1 = m.new_block();
            let b2 = m.new_block();

            let c96 = m.i32(96);
            let c80 = m.i32(80);
            let c9 = m.i32(9);
            let c7 = m.i32(7);
            let lane = m.call(b0, tid_fn, vec![c96]);
            let pre_val = m.bin(b0, Bin::Add, lane, c7);
            let _ = m.call(b0, bar_fn, vec![c80, c9]);
            m.terminate(b0, Term::Br(b1));

            let mut cur = lane;
            for _ in 0..8 {
                cur = m.bin(b1, Bin::Xor, cur, c7);
            }
            m.terminate(b1, Term::Br(b2));

            let out = m.bin(b2, Bin::Add, pre_val, cur);
            let _ = m.call(b2, sink_fn, vec![out]);
            m.terminate(b2, Term::Ret);
            (m, b0, b2)
        };

        let (mut m_ok, b0, b2) = make_mod(130); // 520 B existing TGSM
        assert!(!m_ok.tgsm_spill(48, 5, 64, true), "mode 5 must reject existing LDS/barrier");
        assert!(m_ok.tgsm_spill(48, 6, 64, true), "mode 6 must coexist within 6,144 B budget");
        assert!(m_ok.globals.iter().any(|g| g.space == 3 && g.name == "retain"));
        assert!(m_ok.blocks[b0].body.iter().any(|&i| matches!(m_ok.insts[i as usize].op, Op::Store(..))));
        assert!(m_ok.blocks[b2].body.iter().any(|&i| matches!(m_ok.insts[i as usize].op, Op::Load(..))));
        super::super::check::ssa(&m_ok).expect("tgsm_spill v6 must preserve valid SSA");
        // Calling a second time must never double-stage `@retain`.
        assert!(!m_ok.tgsm_spill(48, 6, 64, true));

        let (mut m_full, _, _) = make_mod(1300); // 5,200 B existing TGSM -> only 3 slots (< 4) left under 6,144 B
        assert!(!m_full.tgsm_spill(48, 6, 64, true), "mode 6 must reject when < 4 slots remain under 6,144 B");
    }

    #[test]
    fn tgsm_spill_v7_allows_32t_zero_barrier_lds_coexist_and_rejects_64t_and_barriers() {
        let make_mod = |existing_dwords: u32, with_barrier: bool| -> Module {
            let mut m = Module::default();
            let void = m.void();
            let i32t = m.int(32);
            let main_ty = m.func_ty(void, vec![]);
            let _ = m.ptr(main_ty);
            let _main = m.function("main", main_ty, None, true);
            let lds_ty = m.array(existing_dwords, i32t);
            let _lds = m.global("lds", lds_ty, 3);

            let tid_ty = m.func_ty(i32t, vec![i32t]);
            let _ = m.ptr(tid_ty);
            let tid_fn = m.function("dx.op.flattenedThreadIdInGroup.i32", tid_ty, Some(Attr::ReadNone), false);
            let bar_ty = m.func_ty(void, vec![i32t, i32t]);
            let _ = m.ptr(bar_ty);
            let bar_fn = m.function("dx.op.barrier", bar_ty, None, false);
            let sink_ty = m.func_ty(void, vec![i32t]);
            let _ = m.ptr(sink_ty);
            let sink_fn = m.function("dx.op.rawBufferStore.i32", sink_ty, None, false);

            let b0 = m.new_block();
            let b1 = m.new_block();
            let b2 = m.new_block();
            let c96 = m.i32(96);
            let c80 = m.i32(80);
            let c9 = m.i32(9);
            let c7 = m.i32(7);
            let lane = m.call(b0, tid_fn, vec![c96]);
            let pre_val = m.bin(b0, Bin::Add, lane, c7);
            if with_barrier {
                let _ = m.call(b0, bar_fn, vec![c80, c9]);
            }
            m.terminate(b0, Term::Br(b1));
            let mut cur = lane;
            for _ in 0..8 {
                cur = m.bin(b1, Bin::Xor, cur, c7);
            }
            m.terminate(b1, Term::Br(b2));
            let out = m.bin(b2, Bin::Add, pre_val, cur);
            let _ = m.call(b2, sink_fn, vec![out]);
            m.terminate(b2, Term::Ret);
            m
        };

        // 32T, 512 B @lds, 0 barriers -> MUST coexist under mode 7!
        let mut m32 = make_mod(128, false);
        assert!(!m32.tgsm_spill(48, 4, 32, true), "mode 4 rejects existing LDS");
        assert!(m32.tgsm_spill(48, 7, 32, true), "mode 7 must allow 32T 0-barrier LDS coexist");
        assert!(m32.globals.iter().any(|g| g.space == 3 && g.name == "retain"));
        super::super::check::ssa(&m32).expect("tgsm_spill v7 must preserve valid SSA");

        // 64T with existing LDS -> MUST REJECT under mode 7!
        let mut m64 = make_mod(128, false);
        assert!(!m64.tgsm_spill(48, 7, 64, true), "mode 7 must reject 64T existing LDS");

        // 32T with barrier -> MUST REJECT under mode 7!
        let mut m32_bar = make_mod(128, true);
        assert!(!m32_bar.tgsm_spill(48, 7, 32, true), "mode 7 must reject any barrier");
    }

    fn build_bitcast_dup_module(
        bc_has_extra_late_block: bool,
        bc_outscores_val: bool,
    ) -> (Module, u32, u32) {
        use super::super::super::{Cast, V};
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let f32t = m.float();
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);

        let tid_ty = m.func_ty(i32t, vec![i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function(
            "dx.op.flattenedThreadIdInGroup.i32",
            tid_ty,
            Some(Attr::ReadNone),
            false,
        );
        let fsrc_ty = m.func_ty(f32t, vec![i32t]);
        let _ = m.ptr(fsrc_ty);
        let fsrc_fn = m.function("dx.op.src.f32", fsrc_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.rawBufferStore.i32", sink_ty, None, false);

        let b0 = m.new_block();
        let b1 = m.new_block();
        let b2 = m.new_block();
        let c96 = m.i32(96);
        let c1 = m.i32(1);
        let c7 = m.i32(7);
        let cond = m.bool(true);
        let lane = m.call(b0, tid_fn, vec![c96]);
        let val = m.call(b0, fsrc_fn, vec![lane]);
        let bc = m.cast(b0, Cast::Bitcast, val, i32t);
        let mut cur = lane;
        for step in 0..8 {
            cur = m.bin(b0, Bin::Add, cur, c1);
            if bc_outscores_val && step == 3 {
                // Early use of `val` moves `l(val)` forward so `gap(bc) > gap(val)` and
                // `bc` genuinely sorts before `val` in `ranked` (`bitcast -> val` order).
                let early_vi = m.cast(b0, Cast::Bitcast, val, i32t);
                cur = m.bin(b0, Bin::Xor, cur, early_vi);
            }
        }
        m.terminate(b0, Term::CondBr(cond, b1, b2));

        // Late uses in `b1` (give `bc` more late uses when `bc_outscores_val` is set).
        let val_i = m.cast(b1, Cast::Bitcast, val, i32t);
        let mut acc = m.bin(b1, Bin::Xor, cur, val_i);
        let bc_uses = if bc_outscores_val { 3 } else { 1 };
        for _ in 0..bc_uses {
            acc = m.bin(b1, Bin::Add, acc, bc);
        }
        let _ = m.call(b1, sink_fn, vec![acc]);
        m.terminate(b1, Term::Br(b2));

        if bc_has_extra_late_block {
            // Extra reload block `b2` uses ONLY `bc` (mimics `4653_base` `%2835`/`%2839`!).
            let extra = m.bin(b2, Bin::Xor, bc, c7);
            let _ = m.call(b2, sink_fn, vec![extra]);
        }
        m.terminate(b2, Term::Ret);
        let V::Inst(val_id) = val else { unreachable!() };
        let V::Inst(bc_id) = bc else { unreachable!() };
        (m, val_id, bc_id)
    }

    fn count_retain_stores(m: &Module) -> usize {
        m.blocks
            .iter()
            .flat_map(|b| b.body.iter())
            .filter(|&&i| matches!(m.insts[i as usize].op, Op::Store(..)))
            .count()
    }

    fn stored_values(m: &Module) -> Vec<u32> {
        use super::super::super::V;
        m.blocks
            .iter()
            .flat_map(|b| b.body.iter())
            .filter_map(|&i| match m.insts[i as usize].op {
                Op::Store(_, V::Inst(id)) => Some(id),
                _ => None,
            })
            .collect()
    }

    fn store_is_bitcast_of(m: &Module, stored_id: u32, target_id: u32) -> bool {
        use super::super::super::{Cast, V};
        matches!(m.insts[stored_id as usize].op, Op::Cast(Cast::Bitcast, V::Inst(s)) if s == target_id)
    }

    #[test]
    fn dup_fix_dedups_val_then_bitcast() {
        let (mut m, val_id, bc_id) = build_bitcast_dup_module(false, false);
        assert!(m.tgsm_spill_with(4, 4, 32, true, true));
        let stores = stored_values(&m);
        assert!(
            !stores.contains(&bc_id),
            "bc_id={bc_id} must NOT be stored separately (stores={stores:?})"
        );
        let val_stores = stores
            .iter()
            .filter(|&&s| s == val_id || store_is_bitcast_of(&m, s, val_id))
            .count();
        assert_eq!(val_stores, 1, "val and bitcast must share 1 TGSM store (stores={stores:?})");
        super::super::check::ssa(&m).expect("dup_fix val->bitcast must preserve valid SSA");
    }

    #[test]
    fn dup_fix_dedups_bitcast_then_val() {
        let (mut m_on, val_id, bc_id) = build_bitcast_dup_module(false, true);
        let (mut m_off, val_id_off, bc_id_off) = build_bitcast_dup_module(false, true);
        assert!(m_on.tgsm_spill_with(4, 4, 32, true, true));
        assert!(m_off.tgsm_spill_with(4, 4, 32, true, false));
        let on_s = stored_values(&m_on);
        let off_s = stored_values(&m_off);
        assert!(
            off_s.contains(&bc_id_off)
                && off_s.iter().any(|&s| s != bc_id_off && store_is_bitcast_of(&m_off, s, val_id_off)),
            "baseline off must spill both val and bc separately (off={off_s:?})"
        );
        assert!(
            !on_s.contains(&bc_id),
            "dup_fix must eliminate duplicate bc store when bc outscores val (on={on_s:?})"
        );
        // `val` is stored once via a fresh `bitcast(val) -> i32` in `b0` (note: unrelated
        // in-block `early_vi` stays separate because its reload block `b0` is not in `{b1}`).
        assert!(
            on_s.iter().any(|&s| s != bc_id && store_is_bitcast_of(&m_on, s, val_id)),
            "dup_fix must canonicalize onto val (on={on_s:?})"
        );
        super::super::check::ssa(&m_on).expect("dup_fix bitcast->val must preserve valid SSA");
    }

    #[test]
    fn dup_fix_refuses_merge_that_stretches_occupancy() {
        // `bc` has a late use in `b2` which is NOT in `val`'s reload blocks `{b1}`.
        // Merging would stretch occupancy (`4653_base` `%2835`/`%2839` hazard), so
        // `dup_fix` MUST keep `bc` separate from `val`.
        let (mut m_on, _, bc_id) = build_bitcast_dup_module(true, true);
        let (mut m_off, _, _) = build_bitcast_dup_module(true, true);
        assert!(m_on.tgsm_spill_with(4, 4, 32, true, true));
        assert!(m_off.tgsm_spill_with(4, 4, 32, true, false));
        assert_eq!(count_retain_stores(&m_on), count_retain_stores(&m_off));
        assert!(
            stored_values(&m_on).contains(&bc_id),
            "non-subset bitcast alias must keep its own TGSM store"
        );
        super::super::check::ssa(&m_on).expect("non-merged dup_fix must preserve valid SSA");
    }

    #[test]
    fn tgsm_color_v5_prevents_slot_alias_between_outer_and_inloop_values() {
        use super::super::super::{V, pred};
        // Opus Msg 161 #3: an outer value read inside the loop AND a same-iteration
        // in-loop value MUST NOT share the same TGSM slot offset, and a loop-carried
        // value live across the latch MUST NOT be staged.
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);

        let tid_ty = m.func_ty(i32t, vec![i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function(
            "dx.op.flattenedThreadIdInGroup.i32",
            tid_ty,
            Some(Attr::ReadNone),
            false,
        );
        let sink_ty = m.func_ty(void, vec![i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.rawBufferStore.i32", sink_ty, None, false);

        let b0 = m.new_block();
        let b_loop = m.new_block();
        let b_exit = m.new_block();

        let c96 = m.i32(96);
        let c1 = m.i32(1);
        let c3 = m.i32(3);
        let c5 = m.i32(5);
        let c10 = m.i32(10);
        let lane = m.call(b0, tid_fn, vec![c96]);
        let outer = m.bin(b0, Bin::Add, lane, c5);
        let mut filler0 = lane;
        for _ in 0..8 {
            filler0 = m.bin(b0, Bin::Add, filler0, c1);
        }
        m.terminate(b0, Term::Br(b_loop));

        // Loop header & body: `inner_same` is strictly same-iteration; `carried` crosses latch.
        let iter_phi = m.phi(b_loop, i32t);
        let inner_same = m.bin(b_loop, Bin::Add, iter_phi, c3);
        let carried = m.bin(b_loop, Bin::Add, iter_phi, c1);
        let mut cur = iter_phi;
        for _ in 0..10 {
            cur = m.bin(b_loop, Bin::Add, cur, c1);
        }
        let use_both = m.bin(b_loop, Bin::Xor, cur, outer);
        let use_both = m.bin(b_loop, Bin::Xor, use_both, inner_same);
        let _ = m.call(b_loop, sink_fn, vec![use_both]);
        let cond = m.cmp(b_loop, pred::IULT, carried, c10);
        m.set_phi(iter_phi, vec![(filler0, b0), (carried, b_loop)]);
        m.terminate(b_loop, Term::CondBr(cond, b_loop, b_exit));
        let _ = m.call(b_exit, sink_fn, vec![carried]);
        m.terminate(b_exit, Term::Ret);

        assert!(m.tgsm_spill(8, 5, 32, true));
        // Extract the slot offset (`0` or `k`) used by every `Store` to `@retain`.
        let mut store_slots: Vec<u32> = Vec::new();
        for blk in &m.blocks {
            for &id in &blk.body {
                if let Op::Store(ptr, _) = m.insts[id as usize].op
                    && let V::Inst(pi) = ptr
                    && let Op::Gep(_, _, idxs) = &m.insts[pi as usize].op
                    && let Some(&idx_v) = idxs.last()
                {
                    let slot_off = match idx_v {
                        V::Inst(ii) => match m.insts[ii as usize].op {
                            Op::Bin(Bin::Add, _, k) => m.int_value(k).unwrap_or(0) as u32,
                            _ => 0,
                        },
                        _ => 0,
                    };
                    store_slots.push(slot_off);
                }
            }
        }
        assert!(store_slots.len() >= 2, "expected outer and inner_same to be staged");
        let unique: std::collections::HashSet<u32> = store_slots.iter().copied().collect();
        assert_eq!(
            unique.len(),
            store_slots.len(),
            "outer and in-loop same-iter values MUST NOT share a TGSM slot offset"
        );
        // `carried` must NOT be stored to TGSM inside the loop!
        let V::Inst(carried_id) = carried else { unreachable!() };
        let carried_stored = m.blocks.iter().flat_map(|b| b.body.iter()).any(|&id| {
            matches!(m.insts[id as usize].op, Op::Store(_, val) if val == V::Inst(carried_id))
        });
        assert!(!carried_stored, "loop-carried value must NOT be staged by TGSM_COLOR=5");
        super::super::check::ssa(&m).expect("tgsm_color=5 must preserve valid SSA");
    }

    #[test]
    fn dup_fix_three_aliases_without_origin_strict_total_order() {
        // Construct 3 bitcast aliases of `orig` (which is NOT itself a spill candidate):
        // - `a` in `b1` (dom_depth 1), dominating `b` in `b2` (dom_depth 2)
        // - `c` in sibling branch `b3` (dom_depth 1), incomparable to `a` and `b`
        // With `score(c) > score(a) > score(b)`, the old partial-order `dominates` comparator
        // violated transitivity (`a < b < c < a`) and could panic in `slice::sort_by`.
        use super::super::super::{Cast, V};
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let f32t = m.float();
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);

        let tid_ty = m.func_ty(i32t, vec![i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function(
            "dx.op.flattenedThreadIdInGroup.i32",
            tid_ty,
            Some(Attr::ReadNone),
            false,
        );
        let fsrc_ty = m.func_ty(f32t, vec![i32t]);
        let _ = m.ptr(fsrc_ty);
        let fsrc_fn = m.function("dx.op.src.f32", fsrc_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.rawBufferStore.i32", sink_ty, None, false);

        let b0 = m.new_block();
        let b1 = m.new_block();
        let b2 = m.new_block();
        let b3 = m.new_block();
        let b4 = m.new_block();
        let c96 = m.i32(96);
        let c1 = m.i32(1);
        let cond = m.bool(true);
        let lane = m.call(b0, tid_fn, vec![c96]);
        // `orig` is used ONLY by the 3 aliases in child blocks (never directly late-used).
        let orig = m.call(b0, fsrc_fn, vec![lane]);
        m.terminate(b0, Term::CondBr(cond, b1, b3));

        // Branch 1 (`b1` -> `b2` -> `b4`): alias `a` in `b1` dominates alias `b` in `b2`.
        let alias_a = m.cast(b1, Cast::Bitcast, orig, i32t);
        let mut filler1 = lane;
        for _ in 0..8 {
            filler1 = m.bin(b1, Bin::Add, filler1, c1);
        }
        let use_a1 = m.bin(b1, Bin::Xor, filler1, alias_a);
        let _ = m.call(b1, sink_fn, vec![use_a1]);
        m.terminate(b1, Term::Br(b2));

        let alias_b = m.cast(b2, Cast::Bitcast, orig, i32t);
        let mut filler2 = use_a1;
        for _ in 0..8 {
            filler2 = m.bin(b2, Bin::Add, filler2, c1);
        }
        let use_ab = m.bin(b2, Bin::Xor, filler2, alias_a);
        let use_ab = m.bin(b2, Bin::Add, use_ab, alias_b);
        let _ = m.call(b2, sink_fn, vec![use_ab]);
        m.terminate(b2, Term::Br(b4));

        // Branch 2 (`b3` -> `b4`): sibling alias `c` with highest score (more late uses).
        let alias_c = m.cast(b3, Cast::Bitcast, orig, i32t);
        let mut filler3 = lane;
        for _ in 0..8 {
            filler3 = m.bin(b3, Bin::Add, filler3, c1);
        }
        let mut acc_c = filler3;
        for _ in 0..5 {
            acc_c = m.bin(b3, Bin::Add, acc_c, alias_c);
        }
        let _ = m.call(b3, sink_fn, vec![acc_c]);
        m.terminate(b3, Term::Br(b4));
        m.terminate(b4, Term::Ret);

        let _ = (V::Inst(0), m.tgsm_spill_with(8, 4, 32, true, true));
        super::super::check::ssa(&m).expect("3-alias dup_fix must preserve valid SSA and never panic");
    }
}
