//! Mac (`WINMAC_M5_LDS_OPT=1`, `emit::Options::m5_lds_opt`):
//! Provable LDS bounds-check elision + straight-line `ds_write` CFG-diamond
//! unshattering (`P10-V6.3`).
//!
//! `lower.rs` emits `index = lshr(add(a, o), 2); inside = icmp ult index, lds_dwords`
//! and wraps every individual dword of `ds_write_b64/b96/b128` in its own
//! `begin_guarded(inside)` branch diamond (8 basic blocks per 128-bit store!),
//! preventing Apple10 AGX from coalescing `tg_store.v2/v4` across `1,229` Mesh
//! shaders and LDS Compute shaders.
//!
//! When thread-aware `u32_bounds_with_threads(index, threads)` mathematically proves
//! `ub < lds_dwords`, `inside` folds statically to `true`, `opt::FOLD | opt::DEAD`
//! collapses the conditional branches into `Br(store_bb)`, and `merge_linear_blocks()`
//! merges the straight-line chain into a single basic block with adjacent stores.
//!
//! Soundness:
//! - `u32_bounds_with_threads` is a strict over-approximation (`forall runtime val: val <= ub`),
//!   so `ub < K` implies `IULT(x, K) == true` and `IUGT/IUGE` fold symmetrically for 100% of inputs.
//! - `merge_linear_blocks` only merges `A -> B` when `A` ends in unconditional `Term::Br(B)`,
//!   `B != A`, `B != 0`, `preds[B] == [A]`, and `B.phis.is_empty()`, rewriting successor `Phi`
//!   incoming labels `B -> A` — an exact SSA isomorphism.

use super::super::{Module, Op, Term, TypeDef, V, pred, successors};
use super::{map_operands, resolve};

impl Module {
    /// Merges every linear unconditional edge `A -> B` where `B` has `A` as its sole
    /// predecessor and no `Phi` nodes, updating successor `Phi` labels `B -> A`.
    pub(super) fn merge_linear_blocks(&mut self) -> bool {
        let mut changed = false;
        loop {
            let n = self.blocks.len();
            let reached = self.reached();
            let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
            for (a, blk) in self.blocks.iter().enumerate() {
                if !reached[a] {
                    continue;
                }
                for &s in successors(blk.term).iter() {
                    if s < n {
                        preds[s].push(a);
                    }
                }
            }
            let mut merged_any = false;
            for a in 0..n {
                if !reached[a] {
                    continue;
                }
                let Some(Term::Br(b)) = self.blocks[a].term else {
                    continue;
                };
                if b == a
                    || b == 0
                    || b >= n
                    || preds[b].len() != 1
                    || preds[b][0] != a
                    || !self.blocks[b].phis.is_empty()
                {
                    continue;
                }
                let b_body = std::mem::take(&mut self.blocks[b].body);
                let b_term = self.blocks[b].term.take();
                self.blocks[a].body.extend(b_body);
                self.blocks[a].term = b_term;
                for &s in successors(b_term).iter() {
                    if s < n {
                        for &p in &self.blocks[s].phis {
                            if let Op::Phi(inc) = &mut self.insts[p as usize].op {
                                for (_, from) in inc.iter_mut() {
                                    if *from == b {
                                        *from = a;
                                    }
                                }
                            }
                        }
                    }
                }
                merged_any = true;
                changed = true;
                break;
            }
            if !merged_any {
                break;
            }
        }
        changed
    }

    /// Runs `P10-V6.3` (`WINMAC_M5_LDS_OPT=1`): folds provable unsigned 32-bit bounds
    /// comparisons using thread-aware `u32_bounds_with_threads`, collapses the resulting
    /// trivial branches (`opt::FOLD | opt::DEAD`), and merges straight-line block chains.
    pub(crate) fn lds_bounds_opt(&mut self, threads: Option<[u32; 3]>) -> bool {
        if self.blocks.is_empty() || !self.globals.iter().any(|g| g.space == 3) {
            return false;
        }
        let reached = self.reached();
        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut folded_any = false;
        let t_val = self.bool(true);
        let f_val = self.bool(false);

        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in &blk.body {
                let Op::Cmp(p, a, b_op) = self.insts[idx as usize].op else {
                    continue;
                };
                if self.types[self.type_of(a).0 as usize] != TypeDef::Int(32) {
                    continue;
                }
                let folded = match p {
                    pred::IULT => {
                        if let Some(k) = self.int_value(b_op).map(|x| x as u32) {
                            let (ub, _, ko) = self.u32_bounds_with_threads(a, threads);
                            if ub < k {
                                Some(t_val)
                            } else if ko >= k {
                                Some(f_val)
                            } else {
                                None
                            }
                        } else if let Some(k) = self.int_value(a).map(|x| x as u32) {
                            let (ub, _, ko) = self.u32_bounds_with_threads(b_op, threads);
                            if k < ko {
                                Some(t_val)
                            } else if ub <= k {
                                Some(f_val)
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    }
                    pred::IULE => {
                        if let Some(k) = self.int_value(b_op).map(|x| x as u32) {
                            let (ub, _, ko) = self.u32_bounds_with_threads(a, threads);
                            if ub <= k {
                                Some(t_val)
                            } else if ko > k {
                                Some(f_val)
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    }
                    pred::IUGT => {
                        if let Some(k) = self.int_value(b_op).map(|x| x as u32) {
                            let (ub, _, ko) = self.u32_bounds_with_threads(a, threads);
                            if ko > k {
                                Some(t_val)
                            } else if ub <= k {
                                Some(f_val)
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    }
                    pred::IUGE => {
                        if let Some(k) = self.int_value(b_op).map(|x| x as u32) {
                            let (ub, _, ko) = self.u32_bounds_with_threads(a, threads);
                            if ko >= k {
                                Some(t_val)
                            } else if ub < k {
                                Some(f_val)
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                if let Some(fv) = folded {
                    repl[idx as usize] = Some(fv);
                    folded_any = true;
                }
            }
        }

        if !folded_any {
            return false;
        }
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut self.insts[idx as usize].op, |v| resolve(&repl, v));
            }
        }
        for (b, blk) in self.blocks.iter_mut().enumerate() {
            if !reached[b] {
                continue;
            }
            if let Some(Term::CondBr(c, _, _)) = &mut blk.term {
                *c = resolve(&repl, *c);
            }
        }
        self.optimise(super::FOLD | super::DEAD);
        self.merge_linear_blocks();
        self.drop_dead();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{Attr, Bin, Module, Op, Term, pred};

    #[test]
    fn lds_bounds_opt_unshatters_provable_ds_write_b64_diamonds() {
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
        let arr_ty = m.array(64, i32t);
        let lds = m.global("lds", arr_ty, 3);

        let b0 = m.new_block();
        let b_s0 = m.new_block();
        let b_j0 = m.new_block();
        let b_s1 = m.new_block();
        let b_j1 = m.new_block();

        let c96 = m.i32(96);
        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c4 = m.i32(4);
        let c8 = m.i32(8);
        let c2 = m.i32(2);
        let c64 = m.i32(64);
        let tid = m.call(b0, tid_fn, vec![c96]); // 0..=31
        let byte0 = m.bin(b0, Bin::Mul, tid, c8); // 0..=248 (dword 0..=62 < 64)
        let idx0 = m.bin(b0, Bin::LShr, byte0, c2);
        let in0 = m.cmp(b0, pred::IULT, idx0, c64);
        let sel0 = m.select(b0, in0, idx0, c0);
        let p0 = m.element(b0, lds, sel0);
        m.terminate(b0, Term::CondBr(in0, b_s0, b_j0));

        m.store(b_s0, p0, tid);
        m.terminate(b_s0, Term::Br(b_j0));

        let byte1 = m.bin(b_j0, Bin::Add, byte0, c4); // 4..=252 (dword 1..=63 < 64)
        let idx1 = m.bin(b_j0, Bin::LShr, byte1, c2);
        let in1 = m.cmp(b_j0, pred::IULT, idx1, c64);
        let sel1 = m.select(b_j0, in1, idx1, c0);
        let p1 = m.element(b_j0, lds, sel1);
        m.terminate(b_j0, Term::CondBr(in1, b_s1, b_j1));

        let v1 = m.bin(b_s1, Bin::Add, tid, c1);
        m.store(b_s1, p1, v1);
        m.terminate(b_s1, Term::Br(b_j1));
        m.terminate(b_j1, Term::Ret);

        assert!(m.lds_bounds_opt(Some([32, 1, 1])));
        // All 5 blocks collapsed into block 0 ending in Ret with 2 adjacent stores!
        assert!(matches!(m.blocks[0].term, Some(Term::Ret)));
        let stores = m.blocks[0]
            .body
            .iter()
            .filter(|&&i| matches!(m.insts[i as usize].op, Op::Store(..)))
            .count();
        assert_eq!(stores, 2);
        let cmps = m.blocks[0]
            .body
            .iter()
            .filter(|&&i| matches!(m.insts[i as usize].op, Op::Cmp(..)))
            .count();
        assert_eq!(cmps, 0);
    }
}
