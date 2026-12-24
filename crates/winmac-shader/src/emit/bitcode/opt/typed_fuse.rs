//! `VIEW_STRIDES` (`t255`) entry-block LICM and adjacent same-condition
//! typed-buffer diamond coalescing (`WINMAC_M5_STRIDE_LICM=1`).
//!
//! 1. **Entry-block `VIEW_STRIDES` hoist:** `t255` (`VIEW_STRIDES` in
//!    `ROOT_CBV_SPACE`) is a host-populated read-only metadata table covering
//!    the entire view heap. Whenever a `rawBufferLoad` from `t255` has an
//!    offset derived purely from entry-block values and constants, hoisting the
//!    offset chain, the load, and its pure `extract`/`bitcast`/`and`/`cmp`
//!    consumers to block 0 eliminates redundant in-loop device loads and
//!    exposes identical `is_integer` conditions across back-to-back typed
//!    buffer accesses.
//! 2. **Same-condition typed-buffer diamond coalescing:** Lowering emits an
//!    `if (is_int) { bufferLoad.i32 } else { bufferLoad.f32 }` 3-block diamond
//!    for every typed buffer load. Back-to-back typed loads from the same view
//!    share the exact same `CondBr` condition `c`; fusing adjacent pure/read
//!    same-condition diamonds collapses N sequential diamonds into 1 shared
//!    branch so AGX issues all typed loads concurrently in one basic block.

use std::collections::HashSet;

use super::super::{Bin, Cast, Module, Op, Term, V, for_each_operand};
use super::{DEAD, Effect, FOLD, REUSE};

impl Module {
    /// Hoists entry-invariant `VIEW_STRIDES` loads to block 0 and fuses
    /// adjacent same-condition pure/read branch diamonds. Exact.
    pub(crate) fn stride_licm_and_fuse_diamonds(&mut self) -> (usize, usize) {
        let hoisted = self.hoist_entry_view_strides();
        if hoisted > 0 {
            self.optimise(FOLD | REUSE | DEAD);
        }
        let fused = self.fuse_same_cond_diamonds();
        if fused > 0 {
            self.optimise(DEAD);
        }
        (hoisted, fused)
    }

    fn inst_effect(&self, idx: u32, effects: &[Effect]) -> Effect {
        match &self.insts[idx as usize].op {
            Op::Bin(..) | Op::Cast(..) | Op::Cmp(..) | Op::Select(..) | Op::Extract(..)
            | Op::Phi(..) | Op::Gep(..) => Effect::Pure,
            Op::Load(..) => Effect::Reads,
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => Effect::Writes,
            Op::Call(f, _) => effects[*f as usize],
        }
    }

    /// Hoists `rawBufferLoad`s from `VIEW_STRIDES` (`t255`) whose offset is
    /// computed purely from block-0 values and constants into block 0, along
    /// with their pure single-block `extract`/`bitcast`/`and`/`cmp` consumers.
    fn hoist_entry_view_strides(&mut self) -> usize {
        if self.blocks.len() <= 1 {
            return 0;
        }
        let mut reachable = vec![false; self.blocks.len()];
        let mut stack = vec![0usize];
        reachable[0] = true;
        while let Some(b) = stack.pop() {
            match self.term(b) {
                Some(Term::Br(t)) if !reachable[t] => {
                    reachable[t] = true;
                    stack.push(t);
                }
                Some(Term::CondBr(_, t, f)) => {
                    if !reachable[t] {
                        reachable[t] = true;
                        stack.push(t);
                    }
                    if !reachable[f] {
                        reachable[f] = true;
                        stack.push(f);
                    }
                }
                _ => {}
            }
        }
        let effects = self.effects();
        let mut def_bb = vec![usize::MAX; self.insts.len()];
        for (b, blk) in self.blocks.iter().enumerate() {
            for &i in blk.phis.iter().chain(&blk.body) {
                def_bb[i as usize] = b;
            }
        }

        let mut hoisted = 0usize;
        let mut to_move_all: Vec<(usize, u32)> = Vec::new();
        let mut already_entry: HashSet<u32> = self.blocks[0].body.iter().copied().collect();

        for b in 1..self.blocks.len() {
            if !reachable[b] {
                continue;
            }
            let body = self.blocks[b].body.clone();
            let mut moved_in_b: HashSet<u32> = HashSet::new();
            for &i in &body {
                let Op::Call(f, args) = &self.insts[i as usize].op else {
                    continue;
                };
                let name = self.funcs[*f as usize].name.as_str();
                if !name.starts_with("dx.op.rawBufferLoad") || args.len() < 6 {
                    continue;
                }
                let handle = args[1];
                if !self.is_stride_table(handle) {
                    continue;
                }
                // Handle itself must already be in block 0 (or constant/global).
                if let V::Inst(hi) = handle
                    && def_bb[hi as usize] != 0
                {
                    continue;
                }
                // Extra args (row/mask/align) must be constants or block-0.
                if args[3..].iter().any(|&a| {
                    matches!(a, V::Inst(ai) if def_bb[ai as usize] != 0 && !already_entry.contains(&ai))
                }) {
                    continue;
                }
                // Collect pure offset chain in block `b` (up to depth 4) whose leaves are in block 0.
                let mut chain = Vec::new();
                if !self.collect_pure_hoist_chain(
                    args[2],
                    b,
                    &def_bb,
                    &effects,
                    &already_entry,
                    &mut chain,
                    4,
                ) {
                    continue;
                }
                for ci in chain {
                    if already_entry.insert(ci) {
                        moved_in_b.insert(ci);
                        to_move_all.push((b, ci));
                    }
                }
                if already_entry.insert(i) {
                    moved_in_b.insert(i);
                    to_move_all.push((b, i));
                    hoisted += 1;
                }
            }
            if moved_in_b.is_empty() {
                continue;
            }
            // Also pull forward pure consumers in block `b` whose operands are all now in block 0
            // (specifically `extract`, `bitcast`, `and`, `lshr`, `cmp` forming the `VIEW_INTEGER` test).
            for &i in &body {
                if moved_in_b.contains(&i) {
                    continue;
                }
                let ok_op = matches!(
                    self.insts[i as usize].op,
                    Op::Extract(..)
                        | Op::Cast(Cast::Bitcast, _)
                        | Op::Bin(Bin::And | Bin::LShr, _, _)
                        | Op::Cmp(..)
                );
                if !ok_op {
                    continue;
                }
                let mut all_in_entry = true;
                let mut reads_moved = false;
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(oi) = v {
                        if moved_in_b.contains(&oi) {
                            reads_moved = true;
                        } else if def_bb[oi as usize] != 0 && !already_entry.contains(&oi) {
                            all_in_entry = false;
                        }
                    }
                });
                if reads_moved && all_in_entry && already_entry.insert(i) {
                    moved_in_b.insert(i);
                    to_move_all.push((b, i));
                }
            }
        }

        if hoisted == 0 {
            return 0;
        }
        let mut by_block: HashSet<(usize, u32)> = HashSet::with_capacity(to_move_all.len());
        for &(b, i) in &to_move_all {
            by_block.insert((b, i));
            self.blocks[0].body.push(i);
        }
        for b in 1..self.blocks.len() {
            self.blocks[b].body.retain(|&i| !by_block.contains(&(b, i)));
        }
        hoisted
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_pure_hoist_chain(
        &self,
        v: V,
        cur_b: usize,
        def_bb: &[usize],
        effects: &[Effect],
        already_entry: &HashSet<u32>,
        out: &mut Vec<u32>,
        depth: u32,
    ) -> bool {
        let V::Inst(i) = v else {
            return true;
        };
        if def_bb[i as usize] == 0 || already_entry.contains(&i) || out.contains(&i) {
            return true;
        }
        if depth == 0 || def_bb[i as usize] != cur_b {
            return false;
        }
        if self.inst_effect(i, effects) != Effect::Pure {
            return false;
        }
        if matches!(self.insts[i as usize].op, Op::Phi(..)) {
            return false;
        }
        let mut ok = true;
        for_each_operand(&self.insts[i as usize].op, |op| {
            if ok
                && !self.collect_pure_hoist_chain(
                    op,
                    cur_b,
                    def_bb,
                    effects,
                    already_entry,
                    out,
                    depth - 1,
                )
            {
                ok = false;
            }
        });
        if ok {
            out.push(i);
        }
        ok
    }

    /// Fuses consecutive same-condition pure/read control-flow diamonds:
    /// `head: CondBr(c, t1, f1) -> j1: (pure body independent of j1.phis); CondBr(c, t2, f2) -> j2`
    /// into a single diamond `head -> (t1+t2, f1+f2) -> j2`.
    fn fuse_same_cond_diamonds(&mut self) -> usize {
        let mut total_fused = 0usize;
        for _round in 0..16 {
            let n = self.blocks.len();
            let effects = self.effects();
            let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
            let mut reachable = vec![false; n];
            let mut stack = vec![0usize];
            reachable[0] = true;
            while let Some(b) = stack.pop() {
                match self.term(b) {
                    Some(Term::Br(t)) => {
                        preds[t].push(b);
                        if !reachable[t] {
                            reachable[t] = true;
                            stack.push(t);
                        }
                    }
                    Some(Term::CondBr(_, t, f)) => {
                        preds[t].push(b);
                        preds[f].push(b);
                        if !reachable[t] {
                            reachable[t] = true;
                            stack.push(t);
                        }
                        if !reachable[f] {
                            reachable[f] = true;
                            stack.push(f);
                        }
                    }
                    _ => {}
                }
            }

            let mut fused_this_round = 0usize;
            let mut consumed = vec![false; n];

            for head in 0..n {
                if !reachable[head] || consumed[head] {
                    continue;
                }
                let Some(Term::CondBr(c1, t1, f1)) = self.term(head) else {
                    continue;
                };
                if t1 == f1 || consumed[t1] || consumed[f1] {
                    continue;
                }
                if preds[t1].as_slice() != [head] || preds[f1].as_slice() != [head] {
                    continue;
                }
                if !self.blocks[t1].phis.is_empty() || !self.blocks[f1].phis.is_empty() {
                    continue;
                }
                let (Some(Term::Br(j1)), Some(Term::Br(j1_f))) = (self.term(t1), self.term(f1))
                else {
                    continue;
                };
                if j1 != j1_f || j1 == head || j1 == t1 || j1 == f1 || consumed[j1] {
                    continue;
                }
                if preds[j1].len() != 2
                    || !((preds[j1][0] == t1 && preds[j1][1] == f1)
                        || (preds[j1][0] == f1 && preds[j1][1] == t1))
                {
                    continue;
                }
                let Some(Term::CondBr(c2, t2, f2)) = self.term(j1) else {
                    continue;
                };
                if c2 != c1 || t2 == f2 || consumed[t2] || consumed[f2] {
                    continue;
                }
                if [head, t1, f1, j1].contains(&t2) || [head, t1, f1, j1].contains(&f2) {
                    continue;
                }
                if preds[t2].as_slice() != [j1] || preds[f2].as_slice() != [j1] {
                    continue;
                }
                if !self.blocks[t2].phis.is_empty() || !self.blocks[f2].phis.is_empty() {
                    continue;
                }
                let (Some(Term::Br(j2)), Some(Term::Br(j2_f))) = (self.term(t2), self.term(f2))
                else {
                    continue;
                };
                if j2 != j2_f || consumed[j2] || [head, t1, f1, j1, t2, f2].contains(&j2) {
                    continue;
                }
                if preds[j2].len() != 2
                    || !((preds[j2][0] == t2 && preds[j2][1] == f2)
                        || (preds[j2][0] == f2 && preds[j2][1] == t2))
                {
                    continue;
                }

                // All 4 diamond arms must be strictly Pure or Reads (no stores/atomics/barriers/wave ops).
                let arms_safe = [t1, f1, t2, f2].into_iter().all(|arm| {
                    self.blocks[arm].body.iter().all(|&i| {
                        matches!(self.inst_effect(i, &effects), Effect::Pure | Effect::Reads)
                    })
                });
                if !arms_safe {
                    continue;
                }

                // `j1.body` must be strictly Pure and independent of `j1.phis` (so it can hoist to `head`).
                let j1_phis: HashSet<u32> = self.blocks[j1].phis.iter().copied().collect();
                let mut forbidden: HashSet<u32> = j1_phis.clone();
                let j1_body_safe = self.blocks[j1].body.iter().all(|&i| {
                    if self.inst_effect(i, &effects) != Effect::Pure {
                        return false;
                    }
                    let mut uses_forbidden = false;
                    for_each_operand(&self.insts[i as usize].op, |v| {
                        if let V::Inst(oi) = v
                            && forbidden.contains(&oi)
                        {
                            uses_forbidden = true;
                        }
                    });
                    if uses_forbidden {
                        forbidden.insert(i);
                        false
                    } else {
                        true
                    }
                });
                if !j1_body_safe {
                    continue;
                }

                // `t2`, `f2`, and `j2.phis` must not reference any `j1.phis`
                // (moving `j1.phis` into `j2.phis` would otherwise form illegal same-block phi->phi).
                let arms2_indep = [t2, f2].into_iter().all(|arm| {
                    self.blocks[arm].body.iter().all(|&i| {
                        let mut ok = true;
                        for_each_operand(&self.insts[i as usize].op, |v| {
                            if let V::Inst(oi) = v
                                && j1_phis.contains(&oi)
                            {
                                ok = false;
                            }
                        });
                        ok
                    })
                });
                let j2_phis_indep = self.blocks[j2].phis.iter().all(|&pi| {
                    let mut ok = true;
                    for_each_operand(&self.insts[pi as usize].op, |v| {
                        if let V::Inst(oi) = v
                            && j1_phis.contains(&oi)
                        {
                            ok = false;
                        }
                    });
                    ok
                });
                if !arms2_indep || !j2_phis_indep {
                    continue;
                }

                // Perform the fusion!
                let j1_body = std::mem::take(&mut self.blocks[j1].body);
                let j1_phi_list = std::mem::take(&mut self.blocks[j1].phis);
                let t2_body = std::mem::take(&mut self.blocks[t2].body);
                let f2_body = std::mem::take(&mut self.blocks[f2].body);

                self.blocks[head].body.extend(j1_body);
                self.blocks[t1].body.extend(t2_body);
                self.blocks[f1].body.extend(f2_body);
                self.blocks[t1].term = Some(Term::Br(j2));
                self.blocks[f1].term = Some(Term::Br(j2));

                // Remap `j2`'s phi predecessors `t2 -> t1`, `f2 -> f1`.
                let j2_phis = self.blocks[j2].phis.clone();
                for pi in j2_phis {
                    if let Op::Phi(inc) = &mut self.insts[pi as usize].op {
                        for &mut (_, ref mut pb) in inc.iter_mut() {
                            if *pb == t2 {
                                *pb = t1;
                            } else if *pb == f2 {
                                *pb = f1;
                            }
                        }
                    }
                }
                // Prepend `j1`'s phis into `j2.phis` (their predecessors are already `t1`/`f1`).
                let mut combined = j1_phi_list;
                combined.extend(self.blocks[j2].phis.iter().copied());
                self.blocks[j2].phis = combined;

                self.blocks[j1].term = None;
                self.blocks[t2].term = None;
                self.blocks[f2].term = None;

                consumed[head] = true;
                consumed[t1] = true;
                consumed[f1] = true;
                consumed[j1] = true;
                consumed[t2] = true;
                consumed[f2] = true;
                consumed[j2] = true;
                fused_this_round += 1;
            }

            if fused_this_round == 0 {
                break;
            }
            total_fused += fused_this_round;
        }
        total_fused
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::bitcode::{Attr, pred};
    use crate::emit::shader::{Shader, VIEW_INTEGER, VIEW_STRIDES};

    #[test]
    fn fuses_three_consecutive_same_cond_typed_diamonds() {
        let mut s = Shader::new(false);
        s.threads = Some([32, 1, 1]);
        let i32t = s.t.i32;
        let f32t = s.t.f32;
        let b0 = s.entry;
        let zero = s.m.i32(0);
        let four = s.m.i32(4);
        let mask1 = s.m.i8(1);
        let idx = s.m.i32(7);
        let cond_src = s.op(b0, "threadIdInGroup.i32", Attr::ReadNone, i32t, 95, &[zero]);
        let cond = s.m.cmp(b0, pred::NE, cond_src, zero);
        let h_f = s.root_srv_handle(0);
        let h_i = s.root_srv_handle(1);
        let u = s.root_uav_handle(0, false);
        let iu = s.m.undef(i32t);
        let fu = s.m.undef(f32t);

        let mut cur = b0;
        let mut phis = Vec::new();
        for k in 0..3u32 {
            let bf = s.m.new_block();
            let bi = s.m.new_block();
            let j = s.m.new_block();
            let kv = s.m.i32(k);
            let elem = s.m.bin(cur, Bin::Add, idx, kv);
            s.m.terminate(cur, Term::CondBr(cond, bi, bf));

            let lf = s.op(bf, "bufferLoad.f32", Attr::ReadOnly, s.t.res_ret, 68, &[h_f, elem, iu]);
            let xf = s.m.extract(bf, lf, 0);
            let vf = s.m.cast(bf, Cast::Bitcast, xf, i32t);
            s.m.terminate(bf, Term::Br(j));

            let li = s.op(bi, "bufferLoad.i32", Attr::ReadOnly, s.t.res_ret_i32, 68, &[h_i, elem, iu]);
            let vi = s.m.extract(bi, li, 0);
            s.m.terminate(bi, Term::Br(j));

            let p = s.m.phi(j, i32t);
            s.m.set_phi(p, vec![(vi, bi), (vf, bf)]);
            phis.push(p);
            cur = j;
        }
        let sum01 = s.m.bin(cur, Bin::Add, phis[0], phis[1]);
        let sum = s.m.bin(cur, Bin::Add, sum01, phis[2]);
        let sum_f = s.m.cast(cur, Cast::Bitcast, sum, f32t);
        let _ = s.op(
            cur,
            "rawBufferStore.f32",
            Attr::NoUnwind,
            s.t.void,
            140,
            &[u, zero, iu, sum_f, fu, fu, fu, mask1, four],
        );
        s.m.terminate(cur, Term::Ret);

        let before = s.m.written_shape();
        assert_eq!(before.2, 3, "should start with 3 conditional branches");
        let (_, fused) = s.m.stride_licm_and_fuse_diamonds();
        assert_eq!(fused, 2, "3 back-to-back diamonds should fuse twice into 1");
        let after = s.m.written_shape();
        assert_eq!(after.2, 1, "should collapse to 1 conditional branch");
        let _ = s.finish();
    }

    #[test]
    fn hoists_in_loop_view_strides_load_to_entry() {
        let mut s = Shader::new(false);
        s.threads = Some([32, 1, 1]);
        let i32t = s.t.i32;
        let f32t = s.t.f32;
        let b0 = s.entry;
        let b_loop = s.m.new_block();
        let b_exit = s.m.new_block();
        let zero = s.m.i32(0);
        let one = s.m.i32(1);
        let four = s.m.i32(4);
        let mask1 = s.m.i8(1);
        let vi_bit = s.m.i32(VIEW_INTEGER);
        let table = s.root_srv_handle(VIEW_STRIDES);
        let slot = s.op(b0, "threadIdInGroup.i32", Attr::ReadNone, i32t, 95, &[zero]);
        let u = s.root_uav_handle(0, false);
        let iu = s.m.undef(i32t);
        let fu = s.m.undef(f32t);
        s.m.terminate(b0, Term::Br(b_loop));

        let iv = s.m.phi(b_loop, i32t);
        let acc = s.m.phi(b_loop, i32t);
        // In-loop VIEW_STRIDES load on entry-block `slot`.
        let off = s.m.bin(b_loop, Bin::Mul, slot, four);
        let ld = s.op(
            b_loop,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            s.t.res_ret,
            139,
            &[table, off, iu, mask1, four],
        );
        let w = s.m.extract(b_loop, ld, 0);
        let wi = s.m.cast(b_loop, Cast::Bitcast, w, i32t);
        let bit = s.m.bin(b_loop, Bin::And, wi, vi_bit);
        let next_acc = s.m.bin(b_loop, Bin::Add, acc, bit);
        let next_iv = s.m.bin(b_loop, Bin::Add, iv, one);
        let cont = s.m.cmp(b_loop, pred::IULT, next_iv, four);
        s.m.terminate(b_loop, Term::CondBr(cont, b_loop, b_exit));
        s.m.set_phi(iv, vec![(zero, b0), (next_iv, b_loop)]);
        s.m.set_phi(acc, vec![(zero, b0), (next_acc, b_loop)]);

        let out_f = s.m.cast(b_exit, Cast::Bitcast, next_acc, f32t);
        let _ = s.op(
            b_exit,
            "rawBufferStore.f32",
            Attr::NoUnwind,
            s.t.void,
            140,
            &[u, zero, iu, out_f, fu, fu, fu, mask1, four],
        );
        s.m.terminate(b_exit, Term::Ret);

        assert_eq!(s.m.written_call_blocks("dx.op.rawBufferLoad.f32"), vec![b_loop]);
        let (hoisted, _) = s.m.stride_licm_and_fuse_diamonds();
        assert_eq!(hoisted, 1);
        assert_eq!(s.m.written_call_blocks("dx.op.rawBufferLoad.f32"), vec![b0]);
        let _ = s.finish();
    }

    #[test]
    fn refuses_fusion_when_second_diamond_depends_on_first_phi() {
        let mut s = Shader::new(false);
        s.threads = Some([32, 1, 1]);
        let i32t = s.t.i32;
        let f32t = s.t.f32;
        let b0 = s.entry;
        let zero = s.m.i32(0);
        let four = s.m.i32(4);
        let mask1 = s.m.i8(1);
        let cond_src = s.op(b0, "threadIdInGroup.i32", Attr::ReadNone, i32t, 95, &[zero]);
        let cond = s.m.cmp(b0, pred::NE, cond_src, zero);
        let h_f = s.root_srv_handle(0);
        let h_i = s.root_srv_handle(1);
        let u = s.root_uav_handle(0, false);
        let iu = s.m.undef(i32t);
        let fu = s.m.undef(f32t);

        let (bf1, bi1, j1, bf2, bi2, j2) = (
            s.m.new_block(),
            s.m.new_block(),
            s.m.new_block(),
            s.m.new_block(),
            s.m.new_block(),
            s.m.new_block(),
        );
        s.m.terminate(b0, Term::CondBr(cond, bi1, bf1));
        let lf1 = s.op(bf1, "bufferLoad.f32", Attr::ReadOnly, s.t.res_ret, 68, &[h_f, zero, iu]);
        let ef1 = s.m.extract(bf1, lf1, 0);
        let vf1 = s.m.cast(bf1, Cast::Bitcast, ef1, i32t);
        s.m.terminate(bf1, Term::Br(j1));
        let li1 = s.op(bi1, "bufferLoad.i32", Attr::ReadOnly, s.t.res_ret_i32, 68, &[h_i, zero, iu]);
        let vi1 = s.m.extract(bi1, li1, 0);
        s.m.terminate(bi1, Term::Br(j1));
        let p1 = s.m.phi(j1, i32t);
        s.m.set_phi(p1, vec![(vi1, bi1), (vf1, bf1)]);
        s.m.terminate(j1, Term::CondBr(cond, bi2, bf2));

        // Second diamond uses `p1` as element index -> MUST NOT fuse!
        let lf2 = s.op(bf2, "bufferLoad.f32", Attr::ReadOnly, s.t.res_ret, 68, &[h_f, p1, iu]);
        let ef2 = s.m.extract(bf2, lf2, 0);
        let vf2 = s.m.cast(bf2, Cast::Bitcast, ef2, i32t);
        s.m.terminate(bf2, Term::Br(j2));
        let li2 = s.op(bi2, "bufferLoad.i32", Attr::ReadOnly, s.t.res_ret_i32, 68, &[h_i, p1, iu]);
        let vi2 = s.m.extract(bi2, li2, 0);
        s.m.terminate(bi2, Term::Br(j2));
        let p2 = s.m.phi(j2, i32t);
        s.m.set_phi(p2, vec![(vi2, bi2), (vf2, bf2)]);
        let out_f = s.m.cast(j2, Cast::Bitcast, p2, f32t);
        let _ = s.op(
            j2,
            "rawBufferStore.f32",
            Attr::NoUnwind,
            s.t.void,
            140,
            &[u, zero, iu, out_f, fu, fu, fu, mask1, four],
        );
        s.m.terminate(j2, Term::Ret);

        let (_, fused) = s.m.stride_licm_and_fuse_diamonds();
        assert_eq!(fused, 0, "dependent second diamond must not fuse");
        let _ = s.finish();
    }

    #[test]
    fn refuses_fusion_when_j2_phi_directly_reads_j1_phi() {
        let mut s = Shader::new(false);
        s.threads = Some([32, 1, 1]);
        let i32t = s.t.i32;
        let f32t = s.t.f32;
        let b0 = s.entry;
        let zero = s.m.i32(0);
        let one = s.m.i32(1);
        let two = s.m.i32(2);
        let three = s.m.i32(3);
        let four = s.m.i32(4);
        let mask1 = s.m.i8(1);
        let cond_src = s.op(b0, "threadIdInGroup.i32", Attr::ReadNone, i32t, 95, &[zero]);
        let cond = s.m.cmp(b0, pred::NE, cond_src, zero);
        let u = s.root_uav_handle(0, false);
        let iu = s.m.undef(i32t);
        let fu = s.m.undef(f32t);

        let (bf1, bi1, j1, bf2, bi2, j2) = (
            s.m.new_block(),
            s.m.new_block(),
            s.m.new_block(),
            s.m.new_block(),
            s.m.new_block(),
            s.m.new_block(),
        );
        s.m.terminate(b0, Term::CondBr(cond, bi1, bf1));
        s.m.terminate(bf1, Term::Br(j1));
        s.m.terminate(bi1, Term::Br(j1));
        let p1 = s.m.phi(j1, i32t);
        s.m.set_phi(p1, vec![(one, bi1), (two, bf1)]);
        s.m.terminate(j1, Term::CondBr(cond, bi2, bf2));
        s.m.terminate(bf2, Term::Br(j2));
        s.m.terminate(bi2, Term::Br(j2));
        // `p2` directly reads `p1` from `j1.phis` -> MUST NOT fuse!
        let p2 = s.m.phi(j2, i32t);
        s.m.set_phi(p2, vec![(p1, bi2), (three, bf2)]);
        let out_f = s.m.cast(j2, Cast::Bitcast, p2, f32t);
        let _ = s.op(
            j2,
            "rawBufferStore.f32",
            Attr::NoUnwind,
            s.t.void,
            140,
            &[u, zero, iu, out_f, fu, fu, fu, mask1, four],
        );
        s.m.terminate(j2, Term::Ret);

        let (_, fused) = s.m.stride_licm_and_fuse_diamonds();
        assert_eq!(fused, 0, "j2 phi reading j1 phi must not fuse");
        let _ = s.finish();
    }
}
