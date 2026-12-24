//! Mac (`WINMAC_M5_LIGHT_DESCALAR`, `emit::Options::m5_light_descalar`):
//! Bit-exact de-scalarization of wave-scalarized bitmask light loops
//! (`unionScan` -> `localScan`).
//!
//! A widely published way to write clustered lighting: every lane has a 32-bit
//! mask of its lights, `mine`, and the wave walks through all of them together:
//!   rem = waveActiveBitOr(mine);
//!   while (rem) {
//!     all  = waveReadLaneFirst(rem);
//!     pick = firstbitlow(all);
//!     bit  = 1u << (pick & 31);
//!     if ((bit & mine) != 0) { body(pick); }
//!     rem  = all ^ bit;
//!   }
//! When a 32-lane RT wave hits scattered geometry, `popcount(waveActiveBitOr(mine))`
//! is much larger than `max_lane(popcount(mine))`, so most lanes sit masked off
//! while iterating through lights they do not touch.
//!
//! When `body` is strictly pure per-lane math + uniform-handle loads (no stores,
//! atomics, barriers, cross-lane wave/quad/deriv ops, implicit-LOD samples,
//! dynamic `nonUniform=false` heap handles, or uses of `all`/`rem`/`bit`/loop-counter),
//! each lane can independently pop its OWN lowest remaining bit from
//! `avail = all & mine_cur`:
//!   mine_cur = phi [mine, pre], [mine_next, latch];
//!   avail    = all & mine_cur;
//!   if (avail != 0) { k = firstbitlow(avail); body(k); }
//!   mine_next = avail & (avail - 1);
//!
//! Correctness proof:
//! - On iteration 0, `avail_0 = rem_init & mine`.
//! - Since `mine_cur` is a subset of `rem_init` and each step clears the lowest
//!   remaining bit of `all` (`b_t`) and of `avail` (`k_t >= b_t`), `b_t` is
//!   already clear in `mine_next`, so `avail_t = all_t & mine_cur` visits the
//!   EXACT same set of bits `rem_init & mine` in the EXACT same strictly
//!   ascending order `k_0 < k_1 < ...` — 100% floating-point bit-identical!
//! - Once every lane exhausts its own bits (`t >= max_lane(popcount(rem_init & mine))`),
//!   all 32 lanes skip `body` in 1 branch instruction while `rem` drains uniformly.

use std::collections::{HashMap, HashSet};

use super::super::{Bin, Const, Inst, Module, Op, Term, V, for_each_operand, pred, successors};
use super::map_operands;

struct LightLoopPlan {
    hdr: usize,
    pre_bb: usize,
    body_bb: usize,
    latch_bb: usize,
    body_bbs: HashSet<usize>,
    mine_v: V,
    all_v: V,
    pick_v: V,
    and_inst: u32,
    unary_bits_fn: u32,
    unary_bits_ty: super::super::Ty,
    i32_ty: super::super::Ty,
    /// Dynamic `createHandleFromHeap(..., nonUniform=false)` calls inside `body_bbs`
    /// to upgrade to `nonUniform=true` in mode `2+` (`WINMAC_M5_LIGHT_DESCALAR=2|3`).
    upgrade_nonuniform_heaps: Vec<u32>,
    /// `pick`-uniform `dx.op.waveReadLaneFirst.{i32,f32}` calls inside `body_bbs` to
    /// elide in mode `3` (`WINMAC_M5_LIGHT_DESCALAR=3`, Pixel Shader `unionScan`).
    /// Each entry is `(wrlf_inst_id, arg_v)` — guaranteed wave-uniform across active
    /// non-helper lanes in original `unionScan`, so `waveReadLaneFirst(x) == x`.
    elide_body_wrlfs: Vec<u32>,
}

impl Module {
    fn is_call_opcode(&self, idx: u32, name: &str, opc: i64) -> bool {
        if let Op::Call(fid, args) = &self.insts[idx as usize].op {
            self.funcs[*fid as usize].name == name
                && args.first().and_then(|&a| self.int_value(a)) == Some(opc)
        } else {
            false
        }
    }

    fn is_wrlf_inst(&self, idx: u32) -> Option<V> {
        if let Op::Call(fid, args) = &self.insts[idx as usize].op {
            let name = self.funcs[*fid as usize].name.as_str();
            if matches!(
                name,
                "dx.op.waveReadLaneFirst.i32" | "dx.op.waveReadLaneFirst.f32"
            ) && args.first().and_then(|&a| self.int_value(a)) == Some(118)
            {
                return args.get(1).copied();
            }
        }
        None
    }

    /// Whether `v` is a proven read-only (non-UAV) buffer/cbuffer handle.
    fn is_ro_srv_or_cbv_handle(&self, v: V) -> bool {
        if self.host_tables.contains(&v) {
            return true;
        }
        let V::Inst(i) = v else { return false };
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return false;
        };
        let name = self.funcs[*f as usize].name.as_str();
        if name == "dx.op.annotateHandle" && args.len() == 3 {
            let V::Const(ci) = args[2] else { return false };
            let Const::Aggregate(fields) = &self.consts[ci as usize].1 else {
                return false;
            };
            let Some(&p0_id) = fields.first() else {
                return false;
            };
            return matches!(
                self.consts[p0_id as usize].1,
                Const::Int(p0) if (p0 as u32 & 0x1000) == 0
            );
        }
        if name == "dx.op.createHandleFromBinding" && args.len() >= 2 {
            // `ResBind` struct: field 3 is resClass (`0`=SRV, `1`=UAV, `2`=CBV, `3`=Sampler).
            if let V::Const(ci) = args[1]
                && let Const::Aggregate(fields) = &self.consts[ci as usize].1
                && let Some(&cls_id) = fields.get(3)
            {
                return matches!(self.consts[cls_id as usize].1, Const::Int(c) if c != 1);
            }
        }
        false
    }

    /// Whether `dx.op.unary.*` is a Pixel Shader quad derivative (`83..=86`:
    /// `DerivCoarseX/Y`, `DerivFineX/Y`).
    fn is_deriv_unary(&self, name: &str, args: &[V]) -> bool {
        name.starts_with("dx.op.unary.")
            && matches!(args.first().and_then(|&a| self.int_value(a)), Some(83..=86))
    }

    /// Conservative soundness check for `WINMAC_M5_LIGHT_DESCALAR=3`:
    /// returns `true` ONLY when `v` is provably wave-uniform across all active
    /// non-helper lanes inside `body_bbs` under the original `unionScan` loop
    /// (depending exclusively on constants, `pick_v`, uniform enclosing outer-loop
    /// induction PHIs whose natural loop contains `hdr`, wave-uniform values outside
    /// any exited loop, and read-only SRV/CBV loads at uniform offsets — with ZERO
    /// `Phi` inside `body_bbs`, ZERO `loadInput`/`textureLoad`/`sample`/`threadId`/
    /// quad-derivative ops, and ZERO UAV accesses).
    #[allow(clippy::too_many_arguments)]
    fn is_pick_uniform_in_body(
        &self,
        v: V,
        pick_v: V,
        hdr: usize,
        body_bbs: &HashSet<usize>,
        def_bb: &[usize],
        dominates: &dyn Fn(usize, usize) -> bool,
        nat_loops: &HashMap<usize, HashSet<usize>>,
        enclosing_loops: &[Vec<usize>],
        memo: &mut HashMap<u32, bool>,
        visiting: &mut HashSet<u32>,
        depth: u32,
    ) -> bool {
        if depth > 64 {
            return false;
        }
        if v == pick_v {
            return true;
        }
        let V::Inst(i) = v else {
            return matches!(v, V::Const(_));
        };
        if let Some(&cached) = memo.get(&i) {
            return cached;
        }
        let bb = def_bb[i as usize];
        if bb == usize::MAX {
            return false;
        }
        let in_body = body_bbs.contains(&bb);
        if !in_body && !dominates(bb, hdr) {
            return false;
        }
        // An instruction outside `body_bbs` is not inside an earlier exited loop iff
        // every natural loop enclosing `bb` also contains `hdr`.
        let not_in_exited_loop =
            !in_body && enclosing_loops[bb].iter().all(|lh| nat_loops[lh].contains(&hdr));
        if visiting.contains(&i) {
            // Only cycles through a validated 2-edge enclosing outer-loop induction PHI are allowed.
            return !in_body
                && nat_loops.get(&bb).is_some_and(|lbs| lbs.contains(&hdr))
                && matches!(self.insts[i as usize].op, Op::Phi(ref e) if e.len() == 2);
        }
        visiting.insert(i);
        let ok = match &self.insts[i as usize].op {
            Op::Bin(_, a, b) | Op::Cmp(_, a, b) => {
                self.is_pick_uniform_in_body(
                    *a, pick_v, hdr, body_bbs, def_bb, dominates, nat_loops, enclosing_loops, memo,
                    visiting, depth + 1,
                ) && self.is_pick_uniform_in_body(
                    *b, pick_v, hdr, body_bbs, def_bb, dominates, nat_loops, enclosing_loops, memo,
                    visiting, depth + 1,
                )
            }
            Op::Cast(_, a) | Op::Extract(a, _) => self.is_pick_uniform_in_body(
                *a, pick_v, hdr, body_bbs, def_bb, dominates, nat_loops, enclosing_loops, memo,
                visiting, depth + 1,
            ),
            Op::Select(c, t, f) => {
                // Peel `Lower::helper_reads_own`: `select(isHelperLane(), own, waveReadLaneFirst(own))`.
                if let (V::Inst(ci), V::Inst(fi)) = (*c, *f)
                    && self.is_call_opcode(ci, "dx.op.isHelperLane.i1", 221)
                    && self.is_wrlf_inst(fi) == Some(*t)
                {
                    if !in_body {
                        not_in_exited_loop
                    } else {
                        self.is_pick_uniform_in_body(
                            *t, pick_v, hdr, body_bbs, def_bb, dominates, nat_loops,
                            enclosing_loops, memo, visiting, depth + 1,
                        )
                    }
                } else {
                    self.is_pick_uniform_in_body(
                        *c, pick_v, hdr, body_bbs, def_bb, dominates, nat_loops, enclosing_loops,
                        memo, visiting, depth + 1,
                    ) && self.is_pick_uniform_in_body(
                        *t, pick_v, hdr, body_bbs, def_bb, dominates, nat_loops, enclosing_loops,
                        memo, visiting, depth + 1,
                    ) && self.is_pick_uniform_in_body(
                        *f, pick_v, hdr, body_bbs, def_bb, dominates, nat_loops, enclosing_loops,
                        memo, visiting, depth + 1,
                    )
                }
            }
            Op::Phi(edges) => {
                // Reject any Phi inside `body_bbs` (divergent per-pixel branches) or in an
                // already-exited earlier loop (LCSSA divergence across lanes!). Allow ONLY a
                // 2-edge header Phi of a natural loop that strictly encloses `hdr` (e.g. the
                // clustered-lighting `outer_word` counter) with strictly uniform entry & step.
                if in_body
                    || edges.len() != 2
                    || !not_in_exited_loop
                    || !nat_loops.get(&bb).is_some_and(|lbs| lbs.contains(&hdr))
                {
                    false
                } else {
                    let mut has_entry = false;
                    let mut has_back = false;
                    let mut all_ok = true;
                    for &(ev, pb) in edges {
                        if dominates(bb, pb) {
                            has_back = true;
                        } else {
                            has_entry = true;
                        }
                        if !self.is_pick_uniform_in_body(
                            ev, pick_v, hdr, body_bbs, def_bb, dominates, nat_loops,
                            enclosing_loops, memo, visiting, depth + 1,
                        ) {
                            all_ok = false;
                            break;
                        }
                    }
                    has_entry && has_back && all_ok
                }
            }
            Op::Call(fid, args) => {
                let name = self.funcs[*fid as usize].name.as_str();
                if matches!(
                    name,
                    "dx.op.waveReadLaneFirst.i32" | "dx.op.waveReadLaneFirst.f32"
                ) && args.first().and_then(|&a| self.int_value(a)) == Some(118)
                {
                    if !in_body {
                        not_in_exited_loop
                    } else if let Some(&arg) = args.get(1) {
                        self.is_pick_uniform_in_body(
                            arg, pick_v, hdr, body_bbs, def_bb, dominates, nat_loops,
                            enclosing_loops, memo, visiting, depth + 1,
                        )
                    } else {
                        false
                    }
                } else if name == "dx.op.groupId.i32"
                    || name == "dx.op.createHandleFromBinding"
                {
                    true
                } else if name == "dx.op.createHandleFromHeap"
                    || name == "dx.op.annotateHandle"
                    || name.starts_with("dx.op.cbufferLoadLegacy.")
                    || name.starts_with("dx.op.cbufferLoad.")
                    || (name.starts_with("dx.op.unary.") && !self.is_deriv_unary(name, args))
                    || name.starts_with("dx.op.unaryBits.")
                    || name.starts_with("dx.op.binary.")
                    || name.starts_with("dx.op.tertiary.")
                    || name.starts_with("dx.op.dot")
                    || name == "dx.op.legacyF16ToF32"
                    || name == "dx.op.legacyF32ToF16"
                    || name == "dx.op.makeDouble"
                    || name == "dx.op.splitDouble"
                {
                    args.iter().skip(1).all(|&a| {
                        self.is_pick_uniform_in_body(
                            a, pick_v, hdr, body_bbs, def_bb, dominates, nat_loops,
                            enclosing_loops, memo, visiting, depth + 1,
                        )
                    })
                } else if (name.starts_with("dx.op.rawBufferLoad.")
                    || name.starts_with("dx.op.bufferLoad."))
                    && args.get(1).is_some_and(|&h| self.is_ro_srv_or_cbv_handle(h))
                {
                    args.iter().skip(1).all(|&a| {
                        self.is_pick_uniform_in_body(
                            a, pick_v, hdr, body_bbs, def_bb, dominates, nat_loops,
                            enclosing_loops, memo, visiting, depth + 1,
                        )
                    })
                } else {
                    false
                }
            }
            _ => false,
        };
        visiting.remove(&i);
        memo.insert(i, ok);
        ok
    }

    /// De-scalarizes eligible wave-scalarized bitmask light loops:
    /// - `mode == 1`: pure compute loops only;
    /// - `mode == 2`: also textured-light compute loops by upgrading dynamic
    ///   `createHandleFromHeap` handles inside `body_bbs` to `nonUniform=true`;
    /// - `mode >= 3`: also Pixel Shader `unionScan` loops wrapped in
    ///   `select(isHelperLane(), rem, waveReadLaneFirst(rem))`, eliding proven
    ///   `pick`-uniform `waveReadLaneFirst` calls inside `body_bbs`.
    pub(crate) fn light_descalar(&mut self, mode: u8) -> bool {
        if mode == 0 || self.blocks.len() < 6 {
            return false;
        }
        let tree = self.dominator_tree();
        let n_blocks = self.blocks.len();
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
            a == 0 && b != usize::MAX && tree.idom[b] != usize::MAX
        };

        // Map every instruction to its defining block.
        let mut def_bb = vec![usize::MAX; self.insts.len()];
        for (bi, blk) in self.blocks.iter().enumerate() {
            if tree.idom[bi] == usize::MAX && bi != 0 {
                continue;
            }
            for &idx in blk.phis.iter().chain(&blk.body) {
                def_bb[idx as usize] = bi;
            }
        }

        // Compute natural loops once for mode >= 3 to guard against exited-loop LCSSA
        // divergence in `is_pick_uniform_in_body`.
        let mut nat_loops: HashMap<usize, HashSet<usize>> = HashMap::new();
        let mut enclosing_loops: Vec<Vec<usize>> = vec![Vec::new(); n_blocks];
        if mode >= 3 {
            for bi in 0..n_blocks {
                if tree.idom[bi] == usize::MAX && bi != 0 {
                    continue;
                }
                for &succ in successors(self.blocks[bi].term).iter() {
                    if dominates(succ, bi) {
                        let entry = nat_loops.entry(succ).or_default();
                        entry.insert(succ);
                        if entry.insert(bi) {
                            let mut stk = vec![bi];
                            while let Some(cur) = stk.pop() {
                                if cur == succ {
                                    continue;
                                }
                                for &p in &tree.preds[cur] {
                                    if (tree.idom[p] != usize::MAX || p == 0) && entry.insert(p) {
                                        stk.push(p);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            for (&lh, lbs) in &nat_loops {
                for &b in lbs {
                    enclosing_loops[b].push(lh);
                }
            }
        }

        let mut plans: Vec<LightLoopPlan> = Vec::new();
        let mut claimed_headers: HashSet<usize> = HashSet::new();

        for (hdr, blk) in self.blocks.iter().enumerate() {
            if (tree.idom[hdr] == usize::MAX && hdr != 0)
                || blk.body.len() < 6
                || blk.phis.is_empty()
            {
                continue;
            }
            let Some(Term::CondBr(V::Inst(cond_i), body_bb, skip_bb)) = blk.term else {
                continue;
            };
            // Match `cond = icmp ne 0, and_v` (or `icmp ne and_v, 0`).
            let Op::Cmp(pred::NE, ca, cb) = self.insts[cond_i as usize].op else {
                continue;
            };
            let V::Inst(and_i) = (if self.int_value(ca) == Some(0) {
                cb
            } else if self.int_value(cb) == Some(0) {
                ca
            } else {
                continue;
            }) else {
                continue;
            };
            let Op::Bin(Bin::And, aa, ab) = self.insts[and_i as usize].op else {
                continue;
            };

            // Identify `(bit_v, mine_v)` where `bit_v = shl 1, (pick & 31)`.
            let mut matched = None;
            for (cand_bit, cand_mine) in [(aa, ab), (ab, aa)] {
                if let V::Inst(bi) = cand_bit
                    && let Op::Bin(Bin::Shl, one_v, sh_v) = self.insts[bi as usize].op
                    && self.int_value(one_v) == Some(1)
                {
                    matched = Some((cand_bit, sh_v, cand_mine));
                    break;
                }
            }
            let Some((bit_v, mut sh_v, mine_v)) = matched else {
                continue;
            };

            // Peel up to 3 `and x, 31` masks to reach `pick = dx.op.unaryBits.i32(32, all)`.
            for _ in 0..3 {
                if let V::Inst(si) = sh_v
                    && let Op::Bin(Bin::And, sa, sb) = self.insts[si as usize].op
                {
                    if self.int_value(sb) == Some(31) {
                        sh_v = sa;
                        continue;
                    } else if self.int_value(sa) == Some(31) {
                        sh_v = sb;
                        continue;
                    }
                }
                break;
            }
            let V::Inst(pick_i) = sh_v else { continue };
            if !self.is_call_opcode(pick_i, "dx.op.unaryBits.i32", 32) {
                continue;
            }
            let Op::Call(unary_bits_fn, ref pick_args) = self.insts[pick_i as usize].op else {
                continue;
            };
            let unary_bits_ty = self.insts[pick_i as usize].ty;
            let Some(&all_v) = pick_args.get(1) else {
                continue;
            };
            let V::Inst(all_i) = all_v else { continue };
            // Compute shaders emit `all = waveReadLaneFirst(rem)`.
            // Pixel shaders (`Lower::helper_reads_own`, mode >= 3) emit
            // `all = select(isHelperLane(), rem, waveReadLaneFirst(rem))`.
            let (hdr_wrlf_i, rem_v) = if let Some(r) = self.is_wrlf_inst(all_i) {
                (all_i, r)
            } else if mode >= 3
                && let Op::Select(V::Inst(hlp_i), rem_cand, V::Inst(wrlf_i)) =
                    self.insts[all_i as usize].op
                && self.is_call_opcode(hlp_i, "dx.op.isHelperLane.i1", 221)
                && self.is_wrlf_inst(wrlf_i) == Some(rem_cand)
            {
                (wrlf_i, rem_cand)
            } else {
                continue;
            };
            let hdr_wrlf_v = V::Inst(hdr_wrlf_i);
            let V::Inst(rem_i) = rem_v else { continue };
            if def_bb[rem_i as usize] != hdr {
                continue;
            }
            let Op::Phi(ref rem_edges) = self.insts[rem_i as usize].op else {
                continue;
            };
            if rem_edges.len() != 2 {
                continue;
            }
            let mut pre_edge = None;
            let mut back_edge = None;
            for &(ev, pb) in rem_edges {
                if dominates(hdr, pb) {
                    back_edge = Some((ev, pb));
                } else {
                    pre_edge = Some((ev, pb));
                }
            }
            let (Some((_, pre_bb)), Some((V::Inst(rem_next_i), latch_bb))) =
                (pre_edge, back_edge)
            else {
                continue;
            };

            // Verify `rem_next = xor(bit_v, all_v)` in `merge_bb`.
            let Op::Bin(Bin::Xor, xa, xb) = self.insts[rem_next_i as usize].op else {
                continue;
            };
            if !((xa == bit_v && xb == all_v) || (xa == all_v && xb == bit_v)) {
                continue;
            }
            let merge_bb = def_bb[rem_next_i as usize];
            if merge_bb == usize::MAX || merge_bb == hdr {
                continue;
            }
            // Verify `skip_bb` jumps unconditionally straight to `merge_bb` with no body ops.
            if !self.blocks[skip_bb].body.is_empty()
                || !matches!(self.blocks[skip_bb].term, Some(Term::Br(dst)) if dst == merge_bb)
            {
                continue;
            }

            // Verify `mine_v` is loop-invariant (defined strictly outside the loop, dominating `hdr`).
            let mine_bb = match mine_v {
                V::Inst(mi) => def_bb[mi as usize],
                _ => 0,
            };
            if mine_bb == usize::MAX || mine_bb == hdr || !dominates(mine_bb, hdr) {
                continue;
            }

            // Collect body blocks reachable from `body_bb` stopping at `merge_bb`.
            let mut body_bbs: HashSet<usize> = HashSet::new();
            let mut stk = vec![body_bb];
            let mut body_valid = true;
            while let Some(bb) = stk.pop() {
                if bb == merge_bb || !body_bbs.insert(bb) {
                    continue;
                }
                if bb == hdr || bb == latch_bb || !dominates(body_bb, bb) {
                    body_valid = false;
                    break;
                }
                for &s in successors(self.blocks[bb].term).iter() {
                    if s != merge_bb {
                        stk.push(s);
                    }
                }
            }
            if !body_valid || body_bbs.is_empty() || body_bbs.contains(&mine_bb) {
                continue;
            }

            // Identify any loop-counter PHIs in `hdr` (PHIs updated directly in `latch_bb`
            // rather than via `merge_bb` accumulators) — body must not depend on them.
            let mut hdr_ctrl_phis: HashSet<V> = HashSet::new();
            hdr_ctrl_phis.insert(rem_v);
            for &pi in &blk.phis {
                if pi == rem_i {
                    continue;
                }
                if let Op::Phi(edges) = &self.insts[pi as usize].op
                    && edges.iter().any(|&(ev, pb)| {
                        pb == latch_bb
                            && matches!(ev, V::Inst(ei) if def_bb[ei as usize] == latch_bb)
                    })
                {
                    hdr_ctrl_phis.insert(V::Inst(pi));
                }
            }

            // Strict body safety audit.
            let pick_v = V::Inst(pick_i);
            let mut safe = true;
            let mut upgrade_nonuniform_heaps: Vec<u32> = Vec::new();
            let mut elide_body_wrlfs: Vec<u32> = Vec::new();
            let mut unif_memo: HashMap<u32, bool> = HashMap::new();
            for &bb in &body_bbs {
                for &idx in self.blocks[bb].phis.iter().chain(&self.blocks[bb].body) {
                    let op = &self.insts[idx as usize].op;
                    match op {
                        Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => {
                            safe = false;
                        }
                        Op::Call(fid, args) => {
                            let name = self.funcs[*fid as usize].name.as_str();
                            let lower = name.to_ascii_lowercase();
                            if mode >= 3
                                && let Some(warg) = self.is_wrlf_inst(idx)
                            {
                                // Mode 3 (`P10` Pixel Shader `unionScan`): allow `waveReadLaneFirst(x)`
                                // inside `body_bbs` ONLY when `x` is provably wave-uniform in the
                                // original `unionScan` body (purely derived from `pick_v`, constants,
                                // and uniform loop-invariant/RO values), then elide it to `x`!
                                let mut visiting = HashSet::new();
                                if self.is_pick_uniform_in_body(
                                    warg,
                                    pick_v,
                                    hdr,
                                    &body_bbs,
                                    &def_bb,
                                    &dominates,
                                    &nat_loops,
                                    &enclosing_loops,
                                    &mut unif_memo,
                                    &mut visiting,
                                    0,
                                ) {
                                    elide_body_wrlfs.push(idx);
                                } else {
                                    safe = false;
                                }
                            } else if lower.contains("wave")
                                || lower.contains("quad")
                                || lower.contains("store")
                                || lower.contains("atomic")
                                || lower.contains("barrier")
                                || lower.contains("deriv")
                                || lower.contains("calculatelod")
                                || self.is_deriv_unary(name, args)
                                || lower.contains("discard")
                                || lower.contains("eval")
                                || lower.contains("coverage")
                                || lower.contains("rendertarget")
                                || (lower.contains("sample")
                                    && !matches!(
                                        name,
                                        "dx.op.sampleLevel.f32"
                                            | "dx.op.sampleCmpLevelZero.f32"
                                            | "dx.op.sampleGrad.f32"
                                    ))
                            {
                                safe = false;
                            } else if name == "dx.op.createHandleFromHeap" {
                                // Mode 1 rejects dynamic nonUniform=false handles (textured lights);
                                // Mode 2+ (`P8-1`/`P10`) upgrades `args[3]` from `false -> true`
                                // (Apple10 bindless hardware has zero waterfall penalty).
                                let idx_arg = args.get(1).copied();
                                let nu_arg = args.get(3).copied();
                                let is_nonu = matches!(
                                    nu_arg.and_then(|v| self.int_value(v)),
                                    Some(n) if n != 0
                                );
                                let is_const_idx =
                                    idx_arg.and_then(|v| self.int_value(v)).is_some();
                                if !is_nonu && !is_const_idx {
                                    if mode >= 2 {
                                        upgrade_nonuniform_heaps.push(idx);
                                    } else {
                                        safe = false;
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                    if !safe {
                        break;
                    }
                    for_each_operand(op, |v| {
                        if v == all_v
                            || v == hdr_wrlf_v
                            || v == rem_v
                            || v == bit_v
                            || hdr_ctrl_phis.contains(&v)
                        {
                            safe = false;
                        }
                    });
                    if !safe {
                        break;
                    }
                }
                if !safe {
                    break;
                }
            }
            if !safe {
                continue;
            }

            // Ensure `and_i`, `all_i`, `hdr_wrlf_i`, `pick_i`, `bit_i` all live in `hdr`,
            // `and_i` is only used by `cond_i`, and `cond_i` only by `hdr`'s branch.
            let V::Inst(bit_i) = bit_v else { continue };
            if def_bb[all_i as usize] != hdr
                || def_bb[hdr_wrlf_i as usize] != hdr
                || def_bb[pick_i as usize] != hdr
                || def_bb[bit_i as usize] != hdr
                || def_bb[and_i as usize] != hdr
                || def_bb[cond_i as usize] != hdr
            {
                continue;
            }
            let mut single_use_ok = true;
            let and_v = V::Inst(and_i);
            let cond_v = V::Inst(cond_i);
            for (bi, b) in self.blocks.iter().enumerate() {
                if tree.idom[bi] == usize::MAX && bi != 0 {
                    continue;
                }
                for &idx in b.phis.iter().chain(&b.body) {
                    if idx == cond_i {
                        continue;
                    }
                    for_each_operand(&self.insts[idx as usize].op, |v| {
                        if v == and_v || v == cond_v {
                            single_use_ok = false;
                        }
                    });
                    if !single_use_ok {
                        break;
                    }
                }
                if bi != hdr
                    && let Some(Term::CondBr(c, _, _)) = b.term
                    && (c == and_v || c == cond_v)
                {
                    single_use_ok = false;
                }
                if !single_use_ok {
                    break;
                }
            }
            if !single_use_ok {
                continue;
            }

            // Ensure `pick_v` and any elided body `waveReadLaneFirst` calls do not escape
            // outside `body_bbs` (except `pick_v` in `hdr`'s bit mask).
            let elide_set: HashSet<V> = elide_body_wrlfs.iter().map(|&id| V::Inst(id)).collect();
            let mut escapes = false;
            for (bi, b) in self.blocks.iter().enumerate() {
                if body_bbs.contains(&bi) {
                    continue;
                }
                for &idx in b.phis.iter().chain(&b.body) {
                    for_each_operand(&self.insts[idx as usize].op, |v| {
                        if (bi != hdr && v == pick_v) || elide_set.contains(&v) {
                            escapes = true;
                        }
                    });
                    if escapes {
                        break;
                    }
                }
                if escapes {
                    break;
                }
            }
            if escapes || !claimed_headers.insert(hdr) {
                continue;
            }

            let i32_ty = self.insts[and_i as usize].ty;
            plans.push(LightLoopPlan {
                hdr,
                pre_bb,
                body_bb,
                latch_bb,
                body_bbs,
                mine_v,
                all_v,
                pick_v,
                and_inst: and_i,
                unary_bits_fn,
                unary_bits_ty,
                i32_ty,
                upgrade_nonuniform_heaps,
                elide_body_wrlfs,
            });
        }

        if plans.is_empty() {
            return false;
        }

        // Apply each verified `unionScan` -> `localScan` rewrite.
        for plan in plans {
            let neg_one = self.i32(u32::MAX);
            let opc32 = self.i32(32);

            // 1. In `latch_bb`, compute `mine_next = avail & (avail - 1)` right before terminator.
            let avail_v = V::Inst(plan.and_inst);
            let m1_id = self.insts.len() as u32;
            self.insts.push(Inst {
                ty: plan.i32_ty,
                op: Op::Bin(Bin::Add, avail_v, neg_one),
            });
            let mine_next_id = self.insts.len() as u32;
            self.insts.push(Inst {
                ty: plan.i32_ty,
                op: Op::Bin(Bin::And, avail_v, V::Inst(m1_id)),
            });
            self.blocks[plan.latch_bb].body.push(m1_id);
            self.blocks[plan.latch_bb].body.push(mine_next_id);

            // 2. In `hdr`, add `mine_cur = phi [mine_v, pre_bb], [mine_next, latch_bb]`.
            let mine_cur_id = self.insts.len() as u32;
            self.insts.push(Inst {
                ty: plan.i32_ty,
                op: Op::Phi(vec![
                    (plan.mine_v, plan.pre_bb),
                    (V::Inst(mine_next_id), plan.latch_bb),
                ]),
            });
            self.blocks[plan.hdr].phis.push(mine_cur_id);

            // 3. Rewrite `and_inst` in `hdr` from `bit & mine` -> `all & mine_cur` (`avail`).
            self.insts[plan.and_inst as usize].op =
                Op::Bin(Bin::And, plan.all_v, V::Inst(mine_cur_id));

            // 4. At start of `body_bb`, emit `k = dx.op.unaryBits.i32(32, avail)`
            //    and replace all uses of `pick_v` inside `body_bbs` with `k`.
            let k_id = self.insts.len() as u32;
            self.insts.push(Inst {
                ty: plan.unary_bits_ty,
                op: Op::Call(plan.unary_bits_fn, vec![opc32, avail_v]),
            });
            self.blocks[plan.body_bb].body.insert(0, k_id);
            let k_v = V::Inst(k_id);

            for &bb in &plan.body_bbs {
                for &idx in self.blocks[bb].phis.iter().chain(&self.blocks[bb].body) {
                    if idx == k_id {
                        continue;
                    }
                    map_operands(&mut self.insts[idx as usize].op, |v| {
                        if v == plan.pick_v { k_v } else { v }
                    });
                }
            }

            // 5. Mode 2+ (`P8-1`/`P10`): upgrade dynamic `createHandleFromHeap` inside `body_bbs`
            //    to `nonUniform = true` now that lanes evaluate distinct lights concurrently.
            if !plan.upgrade_nonuniform_heaps.is_empty() {
                let yes = self.bool(true);
                for heap_idx in plan.upgrade_nonuniform_heaps {
                    if let Op::Call(_, args) = &mut self.insts[heap_idx as usize].op
                        && args.len() > 3
                    {
                        args[3] = yes;
                    }
                }
            }

            // 6. Mode 3 (`P10` Pixel Shader `unionScan`): elide proven `pick`-uniform
            //    `waveReadLaneFirst(x)` calls inside `body_bbs` to `x` (which already had
            //    `pick_v -> k_v` applied in Step 4), collapse redundant `select(isHelperLane(), x, x)`
            //    wrappers, and drop the dead `waveReadLaneFirst` instructions from `body_bbs`.
            if !plan.elide_body_wrlfs.is_empty() {
                let mut wrlf_repl: HashMap<V, V> = HashMap::with_capacity(plan.elide_body_wrlfs.len());
                let elide_ids: HashSet<u32> = plan.elide_body_wrlfs.iter().copied().collect();
                for &w_id in &plan.elide_body_wrlfs {
                    if let Some(arg) = self.is_wrlf_inst(w_id) {
                        wrlf_repl.insert(V::Inst(w_id), arg);
                    }
                }
                let resolve = |mut v: V, map: &HashMap<V, V>| -> V {
                    for _ in 0..=map.len() {
                        match map.get(&v).copied() {
                            Some(next) if next != v => v = next,
                            _ => break,
                        }
                    }
                    v
                };
                for &bb in &plan.body_bbs {
                    for &idx in self.blocks[bb].phis.iter().chain(&self.blocks[bb].body) {
                        if elide_ids.contains(&idx) {
                            continue;
                        }
                        map_operands(&mut self.insts[idx as usize].op, |v| {
                            resolve(v, &wrlf_repl)
                        });
                    }
                }
                // Collapse `select(isHelperLane(), x, x)` wrappers inside `body_bbs` that do not escape.
                let mut dead_selects: HashMap<V, V> = HashMap::new();
                for &bb in &plan.body_bbs {
                    for &idx in &self.blocks[bb].body {
                        if let Op::Select(V::Inst(hi), t, f) = self.insts[idx as usize].op
                            && t == f
                            && self.is_call_opcode(hi, "dx.op.isHelperLane.i1", 221)
                        {
                            dead_selects.insert(V::Inst(idx), t);
                        }
                    }
                }
                if !dead_selects.is_empty() {
                    let mut escaped_sels: HashSet<V> = HashSet::new();
                    for (bi, b) in self.blocks.iter().enumerate() {
                        if plan.body_bbs.contains(&bi) {
                            continue;
                        }
                        for &idx in b.phis.iter().chain(&b.body) {
                            for_each_operand(&self.insts[idx as usize].op, |v| {
                                if dead_selects.contains_key(&v) {
                                    escaped_sels.insert(v);
                                }
                            });
                        }
                    }
                    dead_selects.retain(|k, _| !escaped_sels.contains(k));
                    if !dead_selects.is_empty() {
                        for &bb in &plan.body_bbs {
                            for &idx in self.blocks[bb].phis.iter().chain(&self.blocks[bb].body) {
                                if dead_selects.contains_key(&V::Inst(idx)) {
                                    continue;
                                }
                                map_operands(&mut self.insts[idx as usize].op, |v| {
                                    resolve(v, &dead_selects)
                                });
                            }
                        }
                    }
                }
                for &bb in &plan.body_bbs {
                    self.blocks[bb].body.retain(|idx| {
                        !elide_ids.contains(idx) && !dead_selects.contains_key(&V::Inst(*idx))
                    });
                }
            }
        }

        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{Attr, Bin, Module, Op, Term, V, pred};

    fn make_union_scan_module(with_dyn_heap_handle: bool) -> (Module, usize, usize, u32) {
        let mut m = Module::default();
        let void = m.void();
        let i1t = m.int(1);
        let i32t = m.int(32);
        let i8t = m.int(8);
        let i8p = m.ptr(i8t);
        let handle_ty = m.named_struct("dx.types.Handle", vec![i8p]);
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);

        let tid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function("dx.op.threadId.i32", tid_ty, Some(Attr::ReadNone), false);
        let wrlf_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(wrlf_ty);
        let wrlf_fn = m.function(
            "dx.op.waveReadLaneFirst.i32",
            wrlf_ty,
            Some(Attr::ReadOnly),
            false,
        );
        let ctz_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(ctz_ty);
        let ctz_fn = m.function("dx.op.unaryBits.i32", ctz_ty, Some(Attr::ReadNone), false);
        let heap_ty = m.func_ty(handle_ty, vec![i32t, i32t, i1t, i1t]);
        let _ = m.ptr(heap_ty);
        let heap_fn = m.function(
            "dx.op.createHandleFromHeap",
            heap_ty,
            Some(Attr::ReadNone),
            false,
        );
        let sink_ty = m.func_ty(void, vec![i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.rawBufferStore.i32", sink_ty, None, false);

        let b_pre = m.new_block();
        let b_hdr = m.new_block();
        let b_body = m.new_block();
        let b_skip = m.new_block();
        let b_merge = m.new_block();
        let b_latch = m.new_block();
        let b_exit = m.new_block();

        let c93 = m.i32(93);
        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c31 = m.i32(31);
        let c32 = m.i32(32);
        let c118 = m.i32(118);
        let c218 = m.i32(218);
        let f_false = m.bool(false);

        let mine = m.call(b_pre, tid_fn, vec![c93, c0]);
        let rem_init = m.call(b_pre, tid_fn, vec![c93, c1]);
        m.terminate(b_pre, Term::Br(b_hdr));

        let rem_phi = m.phi(b_hdr, i32t);
        let acc_phi = m.phi(b_hdr, i32t);
        let all = m.call(b_hdr, wrlf_fn, vec![c118, rem_phi]);
        let pick = m.call(b_hdr, ctz_fn, vec![c32, all]);
        let m31 = m.bin(b_hdr, Bin::And, pick, c31);
        let bit = m.bin(b_hdr, Bin::Shl, c1, m31);
        let hit = m.bin(b_hdr, Bin::And, bit, mine);
        let cond = m.cmp(b_hdr, pred::NE, c0, hit);
        m.terminate(b_hdr, Term::CondBr(cond, b_body, b_skip));

        if with_dyn_heap_handle {
            let _h = m.call(b_body, heap_fn, vec![c218, pick, f_false, f_false]);
        }
        let body_acc = m.bin(b_body, Bin::Add, acc_phi, pick);
        m.terminate(b_body, Term::Br(b_merge));

        m.terminate(b_skip, Term::Br(b_merge));

        let merge_acc = m.phi(b_merge, i32t);
        m.set_phi(merge_acc, vec![(acc_phi, b_skip), (body_acc, b_body)]);
        let rem_next = m.bin(b_merge, Bin::Xor, bit, all);
        let done = m.cmp(b_merge, pred::EQ, all, bit);
        m.terminate(b_merge, Term::CondBr(done, b_exit, b_latch));

        m.terminate(b_latch, Term::Br(b_hdr));
        m.set_phi(rem_phi, vec![(rem_init, b_pre), (rem_next, b_latch)]);
        m.set_phi(acc_phi, vec![(c0, b_pre), (merge_acc, b_latch)]);

        let _ = m.call(b_exit, sink_fn, vec![merge_acc]);
        m.terminate(b_exit, Term::Ret);

        let V::Inst(body_acc_i) = body_acc else { unreachable!() };
        (m, b_hdr, b_body, body_acc_i)
    }

    #[test]
    fn light_descalar_transforms_pure_union_scan_and_upgrades_textured_in_mode2() {
        let (mut m_pure, b_hdr, b_body, body_acc_i) = make_union_scan_module(false);
        let phis_before = m_pure.blocks[b_hdr].phis.len();
        assert!(m_pure.light_descalar(1));
        assert_eq!(m_pure.blocks[b_hdr].phis.len(), phis_before + 1);
        // Body head now computes lane-local `k = unaryBits.i32(32, avail)` and feeds `body_acc`.
        let k_id = m_pure.blocks[b_body].body[0];
        assert!(m_pure.is_call_opcode(k_id, "dx.op.unaryBits.i32", 32));
        let Op::Bin(Bin::Add, _, rhs) = m_pure.insts[body_acc_i as usize].op else {
            panic!("expected add");
        };
        assert_eq!(rhs, V::Inst(k_id));

        // Mode 1: Dynamic `createHandleFromHeap(..., nonUniform=false)` inside body MUST be rejected!
        let (mut m_dyn, b_hdr2, b_body2, _) = make_union_scan_module(true);
        let phis_before2 = m_dyn.blocks[b_hdr2].phis.len();
        assert!(!m_dyn.light_descalar(1));
        assert_eq!(m_dyn.blocks[b_hdr2].phis.len(), phis_before2);

        // Mode 2 (`P8-1`): unlocks textured-light loop AND upgrades `nonUniform` arg to `true`!
        assert!(m_dyn.light_descalar(2));
        assert_eq!(m_dyn.blocks[b_hdr2].phis.len(), phis_before2 + 1);
        let heap_call = m_dyn.blocks[b_body2]
            .body
            .iter()
            .copied()
            .find(|&id| m_dyn.is_call_opcode(id, "dx.op.createHandleFromHeap", 218))
            .expect("heap handle call");
        let Op::Call(_, ref args) = m_dyn.insts[heap_call as usize].op else {
            unreachable!()
        };
        assert!(matches!(m_dyn.int_value(args[3]), Some(n) if n != 0));
    }

    fn make_pixel_union_scan_module(body_kind: u8) -> (Module, usize, usize, u32) {
        let mut m = Module::default();
        let void = m.void();
        let i1t = m.int(1);
        let i8t = m.int(8);
        let i32t = m.int(32);
        let i8p = m.ptr(i8t);
        let handle_ty = m.named_struct("dx.types.Handle", vec![i8p]);
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);

        let load_in_ty = m.func_ty(i32t, vec![i32t, i32t, i32t, i8t, i32t]);
        let _ = m.ptr(load_in_ty);
        let load_in_fn = m.function("dx.op.loadInput.i32", load_in_ty, Some(Attr::ReadNone), false);
        let wrlf_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(wrlf_ty);
        let wrlf_fn = m.function("dx.op.waveReadLaneFirst.i32", wrlf_ty, Some(Attr::ReadOnly), false);
        let hlp_ty = m.func_ty(i1t, vec![i32t]);
        let _ = m.ptr(hlp_ty);
        let hlp_fn = m.function("dx.op.isHelperLane.i1", hlp_ty, Some(Attr::ReadOnly), false);
        let ctz_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(ctz_ty);
        let ctz_fn = m.function("dx.op.unaryBits.i32", ctz_ty, Some(Attr::ReadNone), false);
        let heap_ty = m.func_ty(handle_ty, vec![i32t, i32t, i1t, i1t]);
        let _ = m.ptr(heap_ty);
        let heap_fn = m.function("dx.op.createHandleFromHeap", heap_ty, Some(Attr::ReadNone), false);
        let quad_ty = m.func_ty(i32t, vec![i32t, i32t, i8t]);
        let _ = m.ptr(quad_ty);
        let quad_fn = m.function("dx.op.quadOp.i32", quad_ty, Some(Attr::ReadNone), false);
        let disc_ty = m.func_ty(void, vec![i32t, i1t]);
        let _ = m.ptr(disc_ty);
        let disc_fn = m.function("dx.op.discard", disc_ty, None, false);
        let f32t = m.float();
        let unary_f32_ty = m.func_ty(f32t, vec![i32t, f32t]);
        let _ = m.ptr(unary_f32_ty);
        let unary_f32_fn = m.function("dx.op.unary.f32", unary_f32_ty, Some(Attr::ReadNone), false);
        let calc_lod_ty = m.func_ty(f32t, vec![i32t, handle_ty, handle_ty, f32t, f32t, f32t, i1t]);
        let _ = m.ptr(calc_lod_ty);
        let calc_lod_fn = m.function("dx.op.calculateLOD.f32", calc_lod_ty, Some(Attr::ReadOnly), false);
        let store_out_ty = m.func_ty(void, vec![i32t, i32t, i32t, i8t, i32t]);
        let _ = m.ptr(store_out_ty);
        let store_out_fn = m.function("dx.op.storeOutput.i32", store_out_ty, None, false);

        let b_pre = m.new_block();
        let b_hdr = m.new_block();
        let b_body = m.new_block();
        let b_skip = m.new_block();
        let b_merge = m.new_block();
        let b_latch = m.new_block();
        let b_exit = m.new_block();

        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c4 = m.i32(4);
        let c5 = m.i32(5);
        let c7 = m.i32(7);
        let c31 = m.i32(31);
        let c32 = m.i32(32);
        let c81 = m.i32(81);
        let c82 = m.i32(82);
        let c83 = m.i32(83);
        let c118 = m.i32(118);
        let c123 = m.i32(123);
        let c218 = m.i32(218);
        let c221 = m.i32(221);
        let i8_0 = m.i8(0);
        let f0 = m.f32(0);
        let f_false = m.bool(false);
        let f_true = m.bool(true);
        let undef_i32 = m.undef(i32t);
        let undef_h = m.undef(handle_ty);

        let mine = m.call(b_pre, load_in_fn, vec![c4, c0, c0, i8_0, undef_i32]);
        let rem_init = m.call(b_pre, load_in_fn, vec![c4, c1, c0, i8_0, undef_i32]);
        let pixel_attr = m.call(b_pre, load_in_fn, vec![c4, c7, c0, i8_0, undef_i32]);
        m.terminate(b_pre, Term::Br(b_hdr));

        let rem_phi = m.phi(b_hdr, i32t);
        let acc_phi = m.phi(b_hdr, i32t);
        let all_w = m.call(b_hdr, wrlf_fn, vec![c118, rem_phi]);
        let hlp = m.call(b_hdr, hlp_fn, vec![c221]);
        let all = m.select(b_hdr, hlp, rem_phi, all_w);
        let pick = m.call(b_hdr, ctz_fn, vec![c32, all]);
        let m31 = m.bin(b_hdr, Bin::And, pick, c31);
        let bit = m.bin(b_hdr, Bin::Shl, c1, m31);
        let hit = m.bin(b_hdr, Bin::And, bit, mine);
        let cond = m.cmp(b_hdr, pred::NE, c0, hit);
        m.terminate(b_hdr, Term::CondBr(cond, b_body, b_skip));

        // body_kind: 0 = pick-uniform wrlf + helper select + dyn heap;
        // 1 = per-pixel wrlf; 2 = quadOp; 3 = discard; 4 = DerivCoarseX (unary 83); 5 = calculateLOD (81).
        let body_val = match body_kind {
            0 => {
                let idx_expr = m.bin(b_body, Bin::Add, pick, c7);
                let bw = m.call(b_body, wrlf_fn, vec![c118, idx_expr]);
                let bh = m.call(b_body, hlp_fn, vec![c221]);
                let bs = m.select(b_body, bh, idx_expr, bw);
                let _h = m.call(b_body, heap_fn, vec![c218, bs, f_false, f_false]);
                bs
            }
            1 => m.call(b_body, wrlf_fn, vec![c118, pixel_attr]),
            2 => m.call(b_body, quad_fn, vec![c123, pick, i8_0]),
            3 => {
                let _ = m.call(b_body, disc_fn, vec![c82, f_true]);
                pick
            }
            4 => {
                let _ = m.call(b_body, unary_f32_fn, vec![c83, f0]);
                pick
            }
            _ => {
                let _ = m.call(b_body, calc_lod_fn, vec![c81, undef_h, undef_h, f0, f0, f0, f_true]);
                pick
            }
        };
        let body_acc = m.bin(b_body, Bin::Add, acc_phi, body_val);
        m.terminate(b_body, Term::Br(b_merge));

        m.terminate(b_skip, Term::Br(b_merge));

        let merge_acc = m.phi(b_merge, i32t);
        m.set_phi(merge_acc, vec![(acc_phi, b_skip), (body_acc, b_body)]);
        let rem_next = m.bin(b_merge, Bin::Xor, bit, all);
        let done = m.cmp(b_merge, pred::EQ, all, bit);
        m.terminate(b_merge, Term::CondBr(done, b_exit, b_latch));

        m.terminate(b_latch, Term::Br(b_hdr));
        m.set_phi(rem_phi, vec![(rem_init, b_pre), (rem_next, b_latch)]);
        m.set_phi(acc_phi, vec![(c0, b_pre), (merge_acc, b_latch)]);

        let _ = m.call(b_exit, store_out_fn, vec![c5, c0, c0, i8_0, merge_acc]);
        m.terminate(b_exit, Term::Ret);

        let V::Inst(body_acc_i) = body_acc else { unreachable!() };
        (m, b_hdr, b_body, body_acc_i)
    }

    #[test]
    fn light_descalar_mode3_transforms_pixel_union_scan_and_elides_pick_uniform_wrlf() {
        // Mode 2 MUST NOT match helper-wrapped Pixel Shader unionScan.
        let (mut m2, b_hdr2, _, _) = make_pixel_union_scan_module(0);
        let phis_before2 = m2.blocks[b_hdr2].phis.len();
        assert!(!m2.light_descalar(2));
        assert_eq!(m2.blocks[b_hdr2].phis.len(), phis_before2);

        // Mode 3 unlocks it, elides body `waveReadLaneFirst` + `isHelperLane` select,
        // and upgrades dynamic `createHandleFromHeap` to `nonUniform=true`.
        let (mut m3, b_hdr3, b_body3, body_acc_i) = make_pixel_union_scan_module(0);
        let phis_before3 = m3.blocks[b_hdr3].phis.len();
        assert!(m3.light_descalar(3));
        assert_eq!(m3.blocks[b_hdr3].phis.len(), phis_before3 + 1);
        assert!(
            !m3.blocks[b_body3]
                .body
                .iter()
                .any(|&id| m3.is_wrlf_inst(id).is_some()),
            "body waveReadLaneFirst must be elided"
        );
        let heap_call = m3.blocks[b_body3]
            .body
            .iter()
            .copied()
            .find(|&id| m3.is_call_opcode(id, "dx.op.createHandleFromHeap", 218))
            .expect("heap handle call");
        let Op::Call(_, ref args) = m3.insts[heap_call as usize].op else {
            unreachable!()
        };
        assert!(matches!(m3.int_value(args[3]), Some(n) if n != 0));
        // `body_acc` must now consume the rewritten `add(k, 7)` directly (not the elided select/wrlf).
        let Op::Bin(Bin::Add, _, V::Inst(rhs_i)) = m3.insts[body_acc_i as usize].op else {
            panic!("expected add");
        };
        assert!(matches!(m3.insts[rhs_i as usize].op, Op::Bin(Bin::Add, _, _)));
    }

    #[test]
    fn light_descalar_mode3_rejects_per_pixel_wrlf_quad_deriv_and_discard() {
        for kind in [1u8, 2u8, 3u8, 4u8, 5u8] {
            let (mut m, b_hdr, _, _) = make_pixel_union_scan_module(kind);
            let phis_before = m.blocks[b_hdr].phis.len();
            assert!(!m.light_descalar(3), "body_kind={kind} must be rejected");
            assert_eq!(m.blocks[b_hdr].phis.len(), phis_before);
        }
    }
}
