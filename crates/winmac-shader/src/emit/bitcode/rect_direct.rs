//! Direct 1-stage `VS+PS` `RECTANGLE_LIST` completion (`R14`, `WINMAC_RECT_DIRECT_VS=1`).
//!
//! Rewrites an eligible pure, side-effect-free, no-vertex-buffer console vertex
//! shader into a standard 6-vertex-per-rectangle `MTLPrimitiveTypeTriangle`
//! vertex shader right before `Module::optimise()`, eliminating Metal Shader
//! Converter's 2-stage `Object -> Payload -> Mesh` geometry-shader emulation on
//! draws that cover the screen in tiles (tiled lighting, for example):
//!
//!   rect = SV_VertexID / 6;
//!   k    = SV_VertexID % 6;
//!   base = rect * 3;
//!   c0   = body(base + 0);
//!   c1   = body(base + 1);
//!   c2   = body(base + 2);
//!   (va, vb, vc) = right_angle(c0.pos.xy, c1.pos.xy, c2.pos.xy);
//!   v3 = flat ? va : (va + vb - vc);
//!   emit [c0, c1, c2, va, vb, v3][k];
//!
//! Bit-exactness:
//! - Triangle 0 (`k = 0, 1, 2`) is `(c0, c1, c2)` — exact original triangle,
//!   winding, and provoking vertex `c0`.
//! - Triangle 1 (`k = 3, 4, 5`) is `(va, vb, v3)` — exact completing triangle
//!   of `emit::rect::rectangle_gs`, identical winding, shared diagonal `va <-> vb`,
//!   and exact provoking vertex `va` (`v3 = va` for integer and `PSV0`
//!   `nointerpolation` float outputs).

use std::collections::{HashMap, HashSet};

use super::super::container::SigElement;
use super::{Bin, Block, Inst, Module, Op, Term, V, for_each_operand, pred, successors};

/// Maximum reachable basic blocks in an acyclic no-VB `RECTANGLE_LIST` vertex
/// shader eligible for direct 1-stage `VS+PS` completion. Covers tiled lighting
/// (`22` blocks), tiled weathering (`19..61` blocks), and larger acyclic
/// screen/tile blits (`66..108` blocks) while keeping 3-corner cloning bounded.
const MAX_RECT_DIRECT_BLOCKS: usize = 128;

/// Single-invocation draw-stamp guard on a pure `dx.op.rawBufferStore.*` block.
#[derive(Clone, Copy, PartialEq, Eq)]
enum StoreZeroGuard {
    /// `SV_VertexID == 0` (executes once per instance on vertex `0`).
    VidOnly,
    /// `(SV_VertexID | SV_InstanceID) == 0` (executes once per draw on `(0, 0)`).
    VidAndIid,
}

impl Module {
    /// Attempts to rewrite `self` in-place from a 3-corner-per-rectangle console
    /// vertex shader into a 6-vertex-per-rectangle triangle-list vertex shader.
    ///
    /// Returns `Ok(())` if `self` was eligible and rewritten; returns `Err(why)`
    /// leaving `self` completely untouched so the caller falls back cleanly to
    /// `rectangle_gs_strip` / `rectangle_gs` and can log the exact skip reason.
    pub(crate) fn rewrite_rect_direct_vs(
        &mut self,
        inputs: &[SigElement],
        outputs: &[SigElement],
        flat_outputs: &[bool],
    ) -> Result<(), &'static str> {
        if self.blocks.is_empty() || flat_outputs.len() != outputs.len() {
            return Err("empty_or_flat_len");
        }
        // 1. Every used input must be strictly `SV_VertexID` (kind 1) or `SV_InstanceID` (kind 2).
        if inputs
            .iter()
            .any(|e| e.usage != 0 && !matches!(e.kind, 1 | 2))
        {
            return Err("vb_input");
        }
        // Must have a float `SV_Position` output with at least x, y.
        let Some(pos_id) = outputs
            .iter()
            .position(|e| e.kind == 3 && e.cols >= 2 && e.comp == 9 && e.row.is_some())
        else {
            return Err("no_pos_output");
        };
        // Only allow read-only constant-table globals (`init.is_some()`).
        let globals_all_const = self.globals.iter().all(|g| g.init.is_some());

        // 2. Reachable CFG check: strictly acyclic (0 loops), `1..=128` blocks,
        //    every reachable block terminated, and EXACTLY ONE `Term::Ret` block.
        let n_blocks = self.blocks.len();
        let mut color = vec![0u8; n_blocks]; // 0 = unvisited, 1 = on-stack, 2 = done
        let mut postorder = Vec::new();
        let mut dfs: Vec<(usize, usize)> = vec![(0, 0)];
        color[0] = 1;
        while let Some((bb, edge_i)) = dfs.pop() {
            let Some(term) = self.blocks[bb].term else {
                return Err("unterminated");
            };
            let succs = successors(Some(term));
            if edge_i < succs.len() {
                dfs.push((bb, edge_i + 1));
                let s = succs[edge_i];
                if s >= n_blocks {
                    return Err("bad_succ");
                }
                match color[s] {
                    1 => return Err("loop"), // Cycle / loop detected.
                    0 => {
                        color[s] = 1;
                        dfs.push((s, 0));
                    }
                    _ => {}
                }
            } else {
                color[bb] = 2;
                postorder.push(bb);
            }
        }
        if postorder.is_empty() || postorder.len() > MAX_RECT_DIRECT_BLOCKS {
            return Err("too_many_blocks");
        }
        postorder.reverse();
        let topo = postorder;
        let reach_set: HashSet<usize> = topo.iter().copied().collect();

        let mut ret_bb = None;
        for &bb in &topo {
            if matches!(self.blocks[bb].term, Some(Term::Ret)) {
                if ret_bb.is_some() {
                    return Err("multi_ret"); // Multiple return blocks.
                }
                ret_bb = Some(bb);
            }
        }
        let Some(ret_bb) = ret_bb else {
            return Err("no_ret");
        };

        // 2b. Dense topological index, reachable predecessor edges, and exact
        //     post-dominators (`u128` bitmasks, exact in 1 reverse-topo pass on a DAG).
        let n_topo = topo.len();
        let mut topo_idx = vec![usize::MAX; n_blocks];
        for (ti, &bb) in topo.iter().enumerate() {
            topo_idx[bb] = ti;
        }
        let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n_blocks];
        for &bb in &topo {
            for &s in successors(self.blocks[bb].term).iter() {
                preds[s].push(bb);
            }
        }
        let all_mask: u128 = if n_topo == 128 {
            u128::MAX
        } else {
            (1u128 << n_topo) - 1
        };
        let mut postdom = vec![0u128; n_topo];
        postdom[topo_idx[ret_bb]] = 1u128 << topo_idx[ret_bb];
        for ti in (0..n_topo).rev() {
            let bb = topo[ti];
            if bb == ret_bb {
                continue;
            }
            let mut inter = all_mask;
            for &s in successors(self.blocks[bb].term).iter() {
                inter &= postdom[topo_idx[s]];
            }
            postdom[ti] = inter | (1u128 << ti);
        }

        // Helper: `cand` dominates `ret_bb` iff `ret_bb` is unreachable from `0`
        // in the CFG with `cand` removed (strictly acyclic DAG, <= 128 blocks).
        let dominates_ret = |cand: usize| -> bool {
            if cand == 0 || cand == ret_bb {
                return true;
            }
            let mut seen = vec![false; n_blocks];
            let mut stack = vec![0usize];
            seen[0] = true;
            while let Some(u) = stack.pop() {
                for &s in successors(self.blocks[u].term).iter() {
                    if s == cand || seen[s] {
                        continue;
                    }
                    if s == ret_bb {
                        return false;
                    }
                    seen[s] = true;
                    stack.push(s);
                }
            }
            true
        };

        // 3. Audit every reachable instruction: pure read-only (plus strictly audited
        //    draw-uniform `waveReadLaneFirst` and single-invocation `vid == 0` /
        //    `(vid | iid) == 0` `rawBufferStore` diamonds), only `SV_VertexID` /
        //    `SV_InstanceID` `loadInput`, and every `storeOutput` dominating `ret_bb`
        //    with unique `(id, col)`.
        let vid_sig_ids: HashSet<i64> = inputs
            .iter()
            .enumerate()
            .filter(|(_, e)| e.kind == 1)
            .map(|(i, _)| i as i64)
            .collect();
        let iid_sig_ids: HashSet<i64> = inputs
            .iter()
            .enumerate()
            .filter(|(_, e)| e.kind == 2)
            .map(|(i, _)| i as i64)
            .collect();

        // 3a. Pre-scan `SV_VertexID` / `SV_InstanceID` loads and compute joint
        //     data + control draw-uniformity (`non_unif_v`, `non_unif_b`).
        //     Any value/block NOT in these sets is strictly invariant across all
        //     vertices and all instances of the draw.
        let mut vid_loads: HashSet<u32> = HashSet::new();
        let mut iid_loads: HashSet<u32> = HashSet::new();
        for &bb in &topo {
            for &idx in &self.blocks[bb].body {
                if let Op::Call(fid, args) = &self.insts[idx as usize].op
                    && self.funcs[*fid as usize].name == "dx.op.loadInput.i32"
                    && args.len() == 5
                    && self.int_value(args[0]) == Some(4)
                    && let Some(sig_id) = self.int_value(args[1])
                {
                    if vid_sig_ids.contains(&sig_id) {
                        vid_loads.insert(idx);
                    } else if iid_sig_ids.contains(&sig_id) {
                        iid_loads.insert(idx);
                    }
                }
            }
        }
        let mut non_unif_v: HashSet<u32> = vid_loads.union(&iid_loads).copied().collect();
        let mut non_unif_b: HashSet<usize> = HashSet::new();
        loop {
            let mut changed = false;
            for &bb in &topo {
                if let Some(Term::CondBr(cond, t_bb, f_bb)) = self.blocks[bb].term {
                    let br_non_unif = non_unif_b.contains(&bb)
                        || matches!(cond, V::Inst(ci) if non_unif_v.contains(&ci));
                    if br_non_unif {
                        let stop_mask = postdom[topo_idx[bb]];
                        let mut stack = vec![t_bb, f_bb];
                        while let Some(x) = stack.pop() {
                            if ((stop_mask >> topo_idx[x]) & 1) != 0 {
                                continue;
                            }
                            if non_unif_b.insert(x) {
                                changed = true;
                                for &nxt in successors(self.blocks[x].term).iter() {
                                    if ((stop_mask >> topo_idx[nxt]) & 1) == 0
                                        && !non_unif_b.contains(&nxt)
                                    {
                                        stack.push(nxt);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            for &bb in &topo {
                for &pi in &self.blocks[bb].phis {
                    if non_unif_v.contains(&pi) {
                        continue;
                    }
                    let mut dep = non_unif_b.contains(&bb);
                    if !dep && let Op::Phi(edges) = &self.insts[pi as usize].op {
                        for &(ev, pb) in edges {
                            if !reach_set.contains(&pb) {
                                continue;
                            }
                            if non_unif_b.contains(&pb)
                                || matches!(ev, V::Inst(vi) if non_unif_v.contains(&vi))
                                || matches!(
                                    self.blocks[pb].term,
                                    Some(Term::CondBr(V::Inst(ci), ..)) if non_unif_v.contains(&ci)
                                )
                            {
                                dep = true;
                                break;
                            }
                        }
                    }
                    if dep && non_unif_v.insert(pi) {
                        changed = true;
                    }
                }
                for &idx in &self.blocks[bb].body {
                    if non_unif_v.contains(&idx) {
                        continue;
                    }
                    let mut dep = non_unif_b.contains(&bb);
                    if !dep {
                        for_each_operand(&self.insts[idx as usize].op, |v| {
                            if let V::Inst(src) = v && non_unif_v.contains(&src) {
                                dep = true;
                            }
                        });
                    }
                    if dep && non_unif_v.insert(idx) {
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }

        vid_loads.clear();
        iid_loads.clear();
        let mut vid_call_proto: Option<(u32, Vec<V>)> = None;
        let mut iid_call_proto: Option<(u32, Vec<V>)> = None;
        let mut store_ids: HashSet<u32> = HashSet::new();
        // `(elem_id, col) -> (store_fid, stored_val)`
        let mut stores: HashMap<(usize, u8), (u32, V)> = HashMap::new();
        let mut raw_store_ids: HashSet<u32> = HashSet::new();
        let mut raw_store_blocks: HashSet<usize> = HashSet::new();
        let mut raw_store_handles: HashSet<V> = HashSet::new();
        let mut loaded_handles: HashSet<V> = HashSet::new();

        for &bb in &topo {
            for &pi in &self.blocks[bb].phis {
                let Op::Phi(edges) = &self.insts[pi as usize].op else {
                    return Err("bad_phi");
                };
                if !edges.iter().any(|&(_, pb)| reach_set.contains(&pb)) {
                    return Err("bad_phi");
                }
            }
            for &idx in &self.blocks[bb].body {
                match &self.insts[idx as usize].op {
                    Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => {
                        return Err("side_effect_op");
                    }
                    Op::Load(..) if !globals_all_const => return Err("non_const_load"),
                    Op::Call(fid, args) => {
                        let name = self.funcs[*fid as usize].name.as_str();
                        if name == "dx.op.loadInput.i32"
                            && args.len() == 5
                            && self.int_value(args[0]) == Some(4)
                        {
                            let Some(sig_id) = self.int_value(args[1]) else {
                                return Err("bad_load_input");
                            };
                            if self.int_value(args[2]) != Some(0)
                                || self.int_value(args[3]) != Some(0)
                                || !args.iter().all(|a| matches!(a, V::Const(_)))
                            {
                                return Err("bad_load_input");
                            }
                            if vid_sig_ids.contains(&sig_id) {
                                vid_loads.insert(idx);
                                vid_call_proto.get_or_insert((*fid, args.clone()));
                            } else if iid_sig_ids.contains(&sig_id) {
                                iid_loads.insert(idx);
                                iid_call_proto.get_or_insert((*fid, args.clone()));
                            } else {
                                return Err("bad_load_input");
                            }
                        } else if matches!(name, "dx.op.storeOutput.f32" | "dx.op.storeOutput.i32")
                            && args.len() == 5
                            && self.int_value(args[0]) == Some(5)
                        {
                            if !dominates_ret(bb) {
                                return Err("store_not_dom_ret");
                            }
                            let Some(id_i64) = self.int_value(args[1]) else {
                                return Err("bad_store_output");
                            };
                            let Some(row_i64) = self.int_value(args[2]) else {
                                return Err("bad_store_output");
                            };
                            let Some(col_i64) = self.int_value(args[3]) else {
                                return Err("bad_store_output");
                            };
                            if row_i64 != 0 || id_i64 < 0 || col_i64 < 0 {
                                return Err("bad_store_output");
                            }
                            let (id, col) = (id_i64 as usize, col_i64 as u8);
                            let Some(el) = outputs.get(id) else {
                                return Err("bad_store_output");
                            };
                            if el.row.is_none() || col >= el.cols {
                                return Err("bad_store_output");
                            }
                            let is_f32 = name == "dx.op.storeOutput.f32";
                            if is_f32 != (el.comp == 9) {
                                return Err("bad_store_output");
                            }
                            if stores.insert((id, col), (*fid, args[4])).is_some() {
                                return Err("dup_store_output"); // Duplicate output write.
                            }
                            store_ids.insert(idx);
                        } else if name.starts_with("dx.op.waveReadLaneFirst.")
                            && args.len() == 2
                            && self.int_value(args[0]) == Some(118)
                        {
                            // Strictly draw-uniform scalarization (`v_readfirstlane_b32`):
                            // both the block and operand are invariant across all vertices
                            // and instances, so `waveReadLaneFirst(x) === x` in uniform CF.
                            if non_unif_b.contains(&bb)
                                || matches!(args[1], V::Inst(a) if non_unif_v.contains(&a))
                            {
                                return Err("forbidden_call");
                            }
                        } else if name.starts_with("dx.op.rawBufferStore.")
                            && args.len() == 10
                            && self.int_value(args[0]) == Some(140)
                        {
                            // Candidate single-invocation draw-stamp store (`vid == 0` or
                            // `(vid | iid) == 0`); all operands must be draw-uniform and
                            // its enclosing block must pass the 1-sided diamond audit below.
                            if args
                                .iter()
                                .any(|a| matches!(a, V::Inst(vi) if non_unif_v.contains(vi)))
                            {
                                return Err("forbidden_call");
                            }
                            raw_store_ids.insert(idx);
                            raw_store_blocks.insert(bb);
                            raw_store_handles.insert(args[1]);
                        } else {
                            if args.len() >= 2
                                && matches!(
                                    self.int_value(args[0]),
                                    Some(66 | 68 | 139)
                                )
                            {
                                loaded_handles.insert(args[1]);
                            }
                            let lower = name.to_ascii_lowercase();
                            if lower.contains("loadinput")
                                || lower.contains("store")
                                || lower.contains("atomic")
                                || lower.contains("barrier")
                                || lower.contains("wave")
                                || lower.contains("quad")
                                || lower.contains("deriv")
                                || lower.contains("calculatelod")
                                || (name.starts_with("dx.op.unary.")
                                    && matches!(
                                        args.first().and_then(|&a| self.int_value(a)),
                                        Some(83..=86)
                                    ))
                                || lower.contains("discard")
                                || lower.contains("emit")
                                || lower.contains("cut")
                                || lower.contains("counter")
                                || (lower.contains("sample")
                                    && !matches!(
                                        name,
                                        "dx.op.sampleLevel.f32"
                                            | "dx.op.sampleCmpLevelZero.f32"
                                            | "dx.op.sampleGrad.f32"
                                    ))
                            {
                                return Err("forbidden_call");
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        // 3b. Verify every `rawBufferStore` block is a pure one-sided single-invocation
        //     diamond (`if (SV_VertexID == 0)` or `if ((SV_VertexID | SV_InstanceID) == 0)`)
        //     with no same-handle read-back, no escaping defs, no `else` work, and no
        //     `merge_bb` `Phi` referencing the store or trampoline edge.
        let mut store_guard_branches: HashMap<usize, (StoreZeroGuard, bool)> = HashMap::new();
        if !raw_store_blocks.is_empty() {
            if raw_store_handles.iter().any(|h| loaded_handles.contains(h)) {
                return Err("forbidden_call");
            }
            for &sbb in &raw_store_blocks {
                if sbb == 0 || !self.blocks[sbb].phis.is_empty() {
                    return Err("forbidden_call");
                }
                if !self.blocks[sbb]
                    .body
                    .iter()
                    .all(|id| raw_store_ids.contains(id))
                {
                    return Err("forbidden_call");
                }
                let Some(Term::Br(merge_bb)) = self.blocks[sbb].term else {
                    return Err("forbidden_call");
                };
                if preds[sbb].len() != 1 {
                    return Err("forbidden_call");
                }
                let pb = preds[sbb][0];
                if non_unif_b.contains(&pb) {
                    return Err("forbidden_call");
                }
                let Some(Term::CondBr(cond, t_bb, f_bb)) = self.blocks[pb].term else {
                    return Err("forbidden_call");
                };
                if t_bb == f_bb || (sbb != t_bb && sbb != f_bb) {
                    return Err("forbidden_call");
                }
                let store_on_true = sbb == t_bb;
                let other_bb = if store_on_true { f_bb } else { t_bb };
                let other_is_noop = other_bb == merge_bb
                    || (self.blocks[other_bb].phis.is_empty()
                        && self.blocks[other_bb].body.is_empty()
                        && matches!(self.blocks[other_bb].term, Some(Term::Br(t)) if t == merge_bb));
                if !other_is_noop {
                    return Err("forbidden_call");
                }
                for &pi in &self.blocks[merge_bb].phis {
                    if let Op::Phi(edges) = &self.insts[pi as usize].op
                        && edges.iter().any(|&(_, ep)| {
                            ep == sbb || (other_bb != merge_bb && ep == other_bb)
                        })
                    {
                        return Err("forbidden_call");
                    }
                }
                let V::Inst(ci) = cond else {
                    return Err("forbidden_call");
                };
                let Op::Cmp(cmp_pred, ca, cb) = &self.insts[ci as usize].op else {
                    return Err("forbidden_call");
                };
                let (cmp_pred, ca, cb) = (*cmp_pred, *ca, *cb);
                let pred_ok = (store_on_true && cmp_pred == pred::EQ)
                    || (!store_on_true && cmp_pred == pred::NE);
                if !pred_ok {
                    return Err("forbidden_call");
                }
                let tested = if self.int_value(ca) == Some(0) {
                    cb
                } else if self.int_value(cb) == Some(0) {
                    ca
                } else {
                    return Err("forbidden_call");
                };
                let V::Inst(ti) = tested else {
                    return Err("forbidden_call");
                };
                let guard = if vid_loads.contains(&ti) {
                    StoreZeroGuard::VidOnly
                } else if let Op::Bin(Bin::Or, oa, ob) = &self.insts[ti as usize].op
                    && ((matches!(oa, V::Inst(x) if vid_loads.contains(x))
                        && matches!(ob, V::Inst(y) if iid_loads.contains(y)))
                        || (matches!(ob, V::Inst(x) if vid_loads.contains(x))
                            && matches!(oa, V::Inst(y) if iid_loads.contains(y))))
                {
                    StoreZeroGuard::VidAndIid
                } else {
                    return Err("forbidden_call");
                };
                if store_guard_branches
                    .insert(pb, (guard, store_on_true))
                    .is_some()
                {
                    return Err("forbidden_call");
                }
            }
        }

        // Must read `SV_VertexID` and write `SV_Position.xy` for `right_angle`.
        let Some((vid_fid, vid_args)) = vid_call_proto else {
            return Err("no_vid");
        };
        if !stores.contains_key(&(pos_id, 0)) || !stores.contains_key(&(pos_id, 1)) {
            return Err("no_pos_xy");
        }

        // 4. Verified eligible! Snapshot original IR and rebuild in-place.
        let orig_blocks: Vec<Block> = std::mem::take(&mut self.blocks);
        let orig_insts: Vec<Inst> = std::mem::take(&mut self.insts);
        let orig_host_tables: HashSet<V> = self.host_tables.iter().copied().collect();
        self.host_tables.clear();
        self.chosen.clear();
        self.tails.clear();

        let entry = self.new_block();
        debug_assert_eq!(entry, 0);

        let vid = self.call(entry, V::Func(vid_fid), vid_args);
        let iid = iid_call_proto.map(|(fid, args)| self.call(entry, V::Func(fid), args));
        let c0 = self.i32(0);
        let c1 = self.i32(1);
        let c2 = self.i32(2);
        let c3 = self.i32(3);
        let c4 = self.i32(4);
        let c5 = self.i32(5);
        let c6 = self.i32(6);
        let rect = self.bin(entry, Bin::UDiv, vid, c6);
        let k = self.bin(entry, Bin::URem, vid, c6);
        let base = self.bin(entry, Bin::Mul, rect, c3);
        let vid_corners = [
            base,
            self.bin(entry, Bin::Add, base, c1),
            self.bin(entry, Bin::Add, base, c2),
        ];

        let remap = |v: V, vmap: &HashMap<u32, V>| -> V {
            match v {
                V::Inst(i) => vmap.get(&i).copied().unwrap_or(v),
                other => other,
            }
        };
        let clone_op = |op: &Op, vmap: &HashMap<u32, V>| -> Op {
            match op {
                Op::Bin(op, a, b) => Op::Bin(*op, remap(*a, vmap), remap(*b, vmap)),
                Op::Cast(op, a) => Op::Cast(*op, remap(*a, vmap)),
                Op::Cmp(p, a, b) => Op::Cmp(*p, remap(*a, vmap), remap(*b, vmap)),
                Op::Select(c, t, f) => {
                    Op::Select(remap(*c, vmap), remap(*t, vmap), remap(*f, vmap))
                }
                Op::Extract(a, f) => Op::Extract(remap(*a, vmap), *f),
                Op::Call(fid, args) => {
                    Op::Call(*fid, args.iter().map(|&a| remap(a, vmap)).collect())
                }
                Op::Gep(ty, ptr, idxs) => Op::Gep(
                    *ty,
                    remap(*ptr, vmap),
                    idxs.iter().map(|&x| remap(x, vmap)).collect(),
                ),
                Op::Load(ptr) => Op::Load(remap(*ptr, vmap)),
                Op::Phi(_) | Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => {
                    unreachable!("audited above")
                }
            }
        };

        // 4b. Hoist `SV_VertexID`-independent pure/read-only entry-block instructions
        //     ONCE into `entry` before cloning the 3 corners (eliminates 2/3 of
        //     cbufferLoadLegacy, createHandleFromHeap, rawBufferLoad, and tile-grid
        //     reciprocal math of tiled weathering and tiled lighting).
        let mut hoisted_ids: HashSet<u32> = HashSet::new();
        let mut hoisted_vmap: HashMap<u32, V> = HashMap::new();
        if let Some(iid_v) = iid {
            for &id in &iid_loads {
                hoisted_vmap.insert(id, iid_v);
            }
        }
        if orig_blocks[0].phis.is_empty() {
            let mut vid_dep: HashSet<u32> = vid_loads.clone();
            for &idx in &orig_blocks[0].body {
                if vid_loads.contains(&idx)
                    || iid_loads.contains(&idx)
                    || store_ids.contains(&idx)
                    || raw_store_ids.contains(&idx)
                {
                    continue;
                }
                let inst = &orig_insts[idx as usize];
                let mut depends = false;
                for_each_operand(&inst.op, |v| {
                    if let V::Inst(src) = v
                        && (vid_dep.contains(&src) || !hoisted_vmap.contains_key(&src))
                    {
                        depends = true;
                    }
                });
                if depends {
                    vid_dep.insert(idx);
                } else {
                    let new_op = clone_op(&inst.op, &hoisted_vmap);
                    let new_v = self.push(entry, inst.ty, new_op);
                    hoisted_vmap.insert(idx, new_v);
                    hoisted_ids.insert(idx);
                    if orig_host_tables.contains(&V::Inst(idx)) {
                        self.host_tables.push(new_v);
                    }
                }
            }
        }

        // 5. Clone the remaining `SV_VertexID`-dependent acyclic VS body 3 times (`corner = 0, 1, 2`).
        let mut cur_tail = entry;
        let mut corner_outs: [HashMap<(usize, u8), V>; 3] = Default::default();
        let single_block = topo.len() == 1;

        for (corner, &vid_c) in vid_corners.iter().enumerate() {
            let mut bmap: HashMap<usize, usize> = HashMap::with_capacity(topo.len());
            if single_block {
                bmap.insert(topo[0], entry);
            } else {
                for &old_bb in &topo {
                    bmap.insert(old_bb, self.new_block());
                }
                self.terminate(cur_tail, Term::Br(bmap[&0]));
            }

            let mut vmap: HashMap<u32, V> = hoisted_vmap.clone();
            vmap.reserve(orig_insts.len().saturating_sub(hoisted_vmap.len()));
            for &id in &vid_loads {
                vmap.insert(id, vid_c);
            }

            // Emit PHI stubs first so forward/topological references resolve cleanly.
            let mut pending_phis: Vec<(V, Vec<(V, usize)>)> = Vec::new();
            for &old_bb in &topo {
                let new_bb = bmap[&old_bb];
                for &pi in &orig_blocks[old_bb].phis {
                    let inst = &orig_insts[pi as usize];
                    let new_phi = self.phi(new_bb, inst.ty);
                    vmap.insert(pi, new_phi);
                    if let Op::Phi(edges) = &inst.op {
                        pending_phis.push((new_phi, edges.clone()));
                    }
                }
            }

            for &old_bb in &topo {
                let new_bb = bmap[&old_bb];
                for &idx in &orig_blocks[old_bb].body {
                    if vid_loads.contains(&idx)
                        || iid_loads.contains(&idx)
                        || store_ids.contains(&idx)
                        || (old_bb == 0 && hoisted_ids.contains(&idx))
                        || (corner != 0 && raw_store_ids.contains(&idx))
                    {
                        continue;
                    }
                    let inst = &orig_insts[idx as usize];
                    let new_op = clone_op(&inst.op, &vmap);
                    let new_v = self.push(new_bb, inst.ty, new_op);
                    vmap.insert(idx, new_v);
                    if orig_host_tables.contains(&V::Inst(idx)) {
                        self.host_tables.push(new_v);
                    }
                }
                if !single_block && old_bb != ret_bb {
                    let new_term = match orig_blocks[old_bb].term.expect("terminated") {
                        Term::Br(t) => Term::Br(bmap[&t]),
                        Term::CondBr(c, t, f) => {
                            if let Some(&(guard_kind, store_on_true)) =
                                store_guard_branches.get(&old_bb)
                            {
                                let cond_v = if corner == 0 {
                                    let lhs = match guard_kind {
                                        StoreZeroGuard::VidOnly => vid,
                                        StoreZeroGuard::VidAndIid => {
                                            let iid_v = iid.expect("iid for VidAndIid guard");
                                            self.bin(new_bb, Bin::Or, vid, iid_v)
                                        }
                                    };
                                    let p = if store_on_true { pred::EQ } else { pred::NE };
                                    self.cmp(new_bb, p, lhs, c0)
                                } else {
                                    self.bool(!store_on_true)
                                };
                                Term::CondBr(cond_v, bmap[&t], bmap[&f])
                            } else {
                                Term::CondBr(remap(c, &vmap), bmap[&t], bmap[&f])
                            }
                        }
                        Term::Ret => unreachable!("single ret_bb"),
                    };
                    self.terminate(new_bb, new_term);
                }
            }

            // Populate remapped PHI incoming edges (dropping unreachable predecessors).
            for (new_phi, edges) in pending_phis {
                let remapped: Vec<(V, usize)> = edges
                    .into_iter()
                    .filter_map(|(ev, pb)| {
                        bmap.get(&pb).copied().map(|nb| (remap(ev, &vmap), nb))
                    })
                    .collect();
                self.set_phi(new_phi, remapped);
            }

            for (&key, &(_, val)) in &stores {
                corner_outs[corner].insert(key, remap(val, &vmap));
            }
            cur_tail = bmap[&ret_bb];
        }

        // 6. Complete the rectangle in `cur_tail` using the exact `right_angle`
        //    rule of `emit::rect::rectangle_gs`.
        let side = |m: &mut Self, i: usize, j: usize| -> V {
            let dx = m.bin(
                cur_tail,
                Bin::Sub,
                corner_outs[i][&(pos_id, 0)],
                corner_outs[j][&(pos_id, 0)],
            );
            let dx2 = m.bin(cur_tail, Bin::Mul, dx, dx);
            let dy = m.bin(
                cur_tail,
                Bin::Sub,
                corner_outs[i][&(pos_id, 1)],
                corner_outs[j][&(pos_id, 1)],
            );
            let dy2 = m.bin(cur_tail, Bin::Mul, dy, dy);
            m.bin(cur_tail, Bin::Add, dx2, dy2)
        };
        let (d12, d20, d01) = (side(self, 1, 2), side(self, 2, 0), side(self, 0, 1));
        let longest = |m: &mut Self, d: V, o0: V, o1: V| -> V {
            let x = m.cmp(cur_tail, pred::OGT, d, o0);
            let y = m.cmp(cur_tail, pred::OGT, d, o1);
            m.bin(cur_tail, Bin::And, x, y)
        };
        let at0 = longest(self, d12, d20, d01);
        let at2 = longest(self, d01, d12, d20);
        let pick = |m: &mut Self, [x0, x1, x2]: [V; 3]| -> V {
            let x = m.select(cur_tail, at2, x2, x1);
            m.select(cur_tail, at0, x0, x)
        };

        let is1 = self.cmp(cur_tail, pred::EQ, k, c1);
        let is2 = self.cmp(cur_tail, pred::EQ, k, c2);
        let is3 = self.cmp(cur_tail, pred::EQ, k, c3);
        let is4 = self.cmp(cur_tail, pred::EQ, k, c4);
        let is5 = self.cmp(cur_tail, pred::EQ, k, c5);

        // Emit channel stores stably sorted by `(id, col)` so Metal's DXIL
        // converter groups every element's vector stores side-by-side.
        let mut sorted_outs: Vec<((usize, u8), u32)> =
            stores.iter().map(|(&k, &(fid, _))| (k, fid)).collect();
        sorted_outs.sort_by_key(|&(key, _)| key);

        for ((id, col), store_fid) in sorted_outs {
            let v0 = corner_outs[0][&(id, col)];
            let v1 = corner_outs[1][&(id, col)];
            let v2 = corner_outs[2][&(id, col)];
            let va = pick(self, [v2, v0, v1]);
            let vb = pick(self, [v1, v2, v0]);
            let v3 = if flat_outputs[id] {
                va
            } else {
                let vc = pick(self, [v0, v1, v2]);
                let sum = self.bin(cur_tail, Bin::Add, va, vb);
                self.bin(cur_tail, Bin::Sub, sum, vc)
            };
            let mut out = v0;
            out = self.select(cur_tail, is1, v1, out);
            out = self.select(cur_tail, is2, v2, out);
            out = self.select(cur_tail, is3, va, out);
            out = self.select(cur_tail, is4, vb, out);
            out = self.select(cur_tail, is5, v3, out);

            let id_v = self.i32(id as u32);
            let col_v = self.i8(col);
            self.call(cur_tail, V::Func(store_fid), vec![c5, id_v, c0, col_v, out]);
        }

        self.terminate(cur_tail, Term::Ret);
        Ok(())
    }
}
