//! Mac (`WINMAC_M5_WRLF_OPT=1`, `emit::Options::m5_wrlf_opt`):
//! Wave 7 `W7-3` strictly 0-ULP `waveReadLaneFirst` & 32-thread single-wave algebraic
//! optimization pass, first for shaders with small groups
//! (screen probes, and shadow masks with groups of
//! `4x8x1`).
//!
//! Four exact, zero-speculation transformations:
//! 1. **Single-Wave (`wg <= 32`) `tid` & `WRLF(tid)` Algebraic Fold:** When the threadgroup
//!    fits in a single 32-lane Apple Metal SIMD group (`tx * ty * tz <= 32`), any value
//!    proven `< 32` (including `flattenedThreadIdInGroup`, `waveGetLaneIndex`, and
//!    `waveReadLaneFirst` of any `< 32` value) satisfies `v & -32 == 0`, `v >> 5 == 0`,
//!    `v < 32 == true`, and `v >= 32 == false`.
//! 2. **Wave-Uniform `WRLF(u) -> u` Elimination:** Fixed-point wave-uniformity analysis
//!    seeded from constants, `groupId`, uniform `cbufferLoadLegacy`, `waveReadLaneFirst`
//!    outputs, `waveActive*` outputs, and uniform-address RO `rawBufferLoad`s; any
//!    `dx.op.waveReadLaneFirst.*(118, u)` on a wave-uniform `u` collapses directly to `u`.
//! 3. **Same-Basic-Block `WRLF(x)` CSE:** Within a single basic block the active lane mask
//!    is invariant, so duplicate `dx.op.waveReadLaneFirst.*(118, x)` calls collapse to the
//!    first call.
//! 4. **Same-Basic-Block `WRLF` Commutation over Uniform-RHS Pure Integer Ops:** When
//!    `w_x = WRLF(x)` already exists earlier in the same basic block and `u` is wave-uniform,
//!    `WRLF(op(x, u))` rewrites in-place to `op(w_x, u)` for pure non-trapping integer ops
//!    (`Add | Sub | Mul | And | Or | Xor | Shl | LShr | AShr`), eliminating redundant
//!    cross-lane `simd_broadcast_first` shuffles.

use std::collections::{HashMap, HashSet};

use super::super::{Bin, Module, Op, Term, TypeDef, V, pred, successors};
use super::{DEAD, FOLD, Tree, map_operands, resolve};

impl Module {
    fn is_wrlf_call(&self, i: u32) -> Option<(u32, V)> {
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return None;
        };
        if args.len() == 2
            && self.int_value(args[0]) == Some(118)
            && self.funcs[*f as usize].name.starts_with("dx.op.waveReadLaneFirst")
        {
            Some((*f, args[1]))
        } else {
            None
        }
    }

    fn is_discard_call(&self, i: u32) -> bool {
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return false;
        };
        self.funcs[*f as usize].name == "dx.op.discard"
            && args.first().and_then(|&a| self.int_value(a)) == Some(82)
    }

    fn is_wave_broadcast_call(&self, i: u32) -> bool {
        let Op::Call(fid, args) = &self.insts[i as usize].op else {
            return false;
        };
        let name = self.funcs[*fid as usize].name.as_str();
        match args.first().and_then(|&a| self.int_value(a)) {
            Some(118) => name.starts_with("dx.op.waveReadLaneFirst"),
            Some(115 | 116 | 119 | 120 | 135) => name.starts_with("dx.op.wave"),
            _ => false,
        }
    }

    /// Computes natural loops (`in_loop[b]` and `(header, body_set)` per header) from
    /// dominator-tree backedges (`dom(h, u)`).
    fn compute_loops(&self, tree: &Tree) -> (Vec<bool>, HashMap<usize, HashSet<usize>>) {
        let n = self.blocks.len();
        let mut in_loop = vec![false; n];
        let mut loops_by_hdr: HashMap<usize, HashSet<usize>> = HashMap::new();
        let dominates = |a: usize, mut b: usize| -> bool {
            if a == b {
                return true;
            }
            if a >= tree.idom.len()
                || b >= tree.idom.len()
                || tree.idom[a] == usize::MAX
                || tree.idom[b] == usize::MAX
            {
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
        };
        for &u in &tree.order {
            for &h in successors(self.blocks[u].term).iter() {
                if dominates(h, u) {
                    let body = loops_by_hdr.entry(h).or_default();
                    let mut seen = vec![false; n];
                    seen[h] = true;
                    in_loop[h] = true;
                    body.insert(h);
                    let mut stk = vec![u];
                    while let Some(x) = stk.pop() {
                        if !seen[x] {
                            seen[x] = true;
                            in_loop[x] = true;
                            body.insert(x);
                            for &p in &tree.preds[x] {
                                if !seen[p] {
                                    stk.push(p);
                                }
                            }
                        }
                    }
                }
            }
        }
        (in_loop, loops_by_hdr)
    }

    fn is_inst_uniform_under(&self, idx: u32, b: usize, in_loop: &[bool], set: &HashSet<V>, allow_wave_bcast: bool) -> bool {
        let is_u = |v: V| -> bool { matches!(v, V::Const(_)) || set.contains(&v) };
        match &self.insts[idx as usize].op {
            Op::Bin(_, a, b_op) | Op::Cmp(_, a, b_op) => is_u(*a) && is_u(*b_op),
            Op::Cast(_, a) | Op::Extract(a, _) => is_u(*a),
            Op::Select(c, t, f) => is_u(*c) && is_u(*t) && is_u(*f),
            Op::Call(fid, args) => {
                let name = self.funcs[*fid as usize].name.as_str();
                let code = args.first().and_then(|&a| self.int_value(a));
                match code {
                    // groupId (94) is uniform across the entire workgroup (even in loops).
                    Some(94) if name == "dx.op.groupId.i32" => true,
                    // Wave broadcasts are globally uniform across their dominated region
                    // ONLY when defined outside natural loops (cannot reconverge across iterations).
                    Some(118)
                        if allow_wave_bcast
                            && !in_loop[b]
                            && name.starts_with("dx.op.waveReadLaneFirst") =>
                    {
                        true
                    }
                    Some(115 | 116 | 119 | 120 | 135)
                        if allow_wave_bcast && !in_loop[b] && name.starts_with("dx.op.wave") =>
                    {
                        true
                    }
                    // cbufferLoadLegacy (59) with uniform handle & row index
                    Some(59) if name.starts_with("dx.op.cbufferLoadLegacy") && args.len() == 3 => {
                        is_u(args[1]) && is_u(args[2])
                    }
                    // createHandleFromHeap (218) / annotateHandle (216) with uniform operands
                    Some(218) if name == "dx.op.createHandleFromHeap" && args.len() >= 2 => {
                        args[1..].iter().all(|&a| is_u(a))
                    }
                    Some(216) if name == "dx.op.annotateHandle" && args.len() == 3 => {
                        is_u(args[1]) && is_u(args[2])
                    }
                    // Read-only rawBufferLoad (139) with uniform handle & address
                    Some(139)
                        if name.starts_with("dx.op.rawBufferLoad")
                            && args.len() == 6
                            && self.is_ro_annotated_handle(args[1]) =>
                    {
                        is_u(args[1])
                            && is_u(args[2])
                            && (self.is_undef(args[3]) || is_u(args[3]))
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// Computes a sound fixed-point set of values guaranteed identical across every active
    /// lane within their dominated region. Under `propagate_loop_phis` (`WINMAC_M5_WRLF_OPT=2`,
    /// `W8-WRLF-PHI`), also proves natural-loop header `Phi` nodes uniform when:
    /// (a) the loop body contains zero `dx.op.discard`,
    /// (b) the header has a single backedge predecessor inside the loop,
    /// (c) every loop-entry incoming value of the `Phi` is already wave-uniform (and identical
    ///     if there are multiple entry edges),
    /// (d) the backedge value is wave-uniform given the surviving candidate `Phi`s (greatest
    ///     fixed point), and
    /// (e) every loop-exiting branch condition in the loop body is wave-uniform (lockstep).
    fn compute_wave_uniform(
        &self,
        reached: &[bool],
        in_loop: &[bool],
        loops_by_hdr: &HashMap<usize, HashSet<usize>>,
        propagate_loop_phis: bool,
    ) -> HashSet<V> {
        let mut uniform: HashSet<V> = HashSet::new();
        let is_u = |set: &HashSet<V>, v: V| -> bool {
            matches!(v, V::Const(_)) || set.contains(&v)
        };

        for _ in 0..8 {
            let mut changed = false;
            for (b, blk) in self.blocks.iter().enumerate() {
                if !reached[b] {
                    continue;
                }
                for &idx in &blk.body {
                    let v = V::Inst(idx);
                    if uniform.contains(&v) {
                        continue;
                    }
                    if self.is_inst_uniform_under(idx, b, in_loop, &uniform, true) {
                        uniform.insert(v);
                        changed = true;
                    }
                }
            }

            if propagate_loop_phis {
                let mut hdrs: Vec<usize> = loops_by_hdr.keys().copied().collect();
                hdrs.sort_unstable();
                for h in hdrs {
                    if !reached[h] || self.blocks[h].phis.is_empty() {
                        continue;
                    }
                    let body = &loops_by_hdr[&h];
                    // Reject loops containing `dx.op.discard` (active-lane mask mutation).
                    if body
                        .iter()
                        .any(|&bb| self.blocks[bb].body.iter().any(|&i| self.is_discard_call(i)))
                    {
                        continue;
                    }
                    // Collect candidate `Phi`s in header `h`: single backedge in `body`, all
                    // outside entry incoming values wave-uniform (and identical if >1 entry).
                    let mut cand_phis: Vec<(u32, V)> = Vec::new();
                    for &pid in &self.blocks[h].phis {
                        if uniform.contains(&V::Inst(pid)) {
                            continue;
                        }
                        let Op::Phi(inc) = &self.insts[pid as usize].op else {
                            continue;
                        };
                        let mut entry_val: Option<V> = None;
                        let mut back_val: Option<V> = None;
                        let mut ok = true;
                        for &(v_in, pred_b) in inc {
                            if !reached[pred_b] {
                                continue;
                            }
                            if body.contains(&pred_b) {
                                if back_val.is_some() {
                                    ok = false;
                                    break;
                                }
                                back_val = Some(v_in);
                            } else {
                                if !is_u(&uniform, v_in) {
                                    ok = false;
                                    break;
                                }
                                if let Some(prev) = entry_val {
                                    if prev != v_in {
                                        ok = false;
                                        break;
                                    }
                                } else {
                                    entry_val = Some(v_in);
                                }
                            }
                        }
                        if ok && entry_val.is_some() && let Some(bv) = back_val {
                            cand_phis.push((pid, bv));
                        }
                    }
                    if cand_phis.is_empty() {
                        continue;
                    }

                    // Greatest fixed point over `cand_phis`: optimistically assume surviving
                    // candidates are uniform, propagate pure/CBV/RO uniformity through `body`,
                    // and prune any `Phi` whose backedge value fails to be uniform.
                    let mut body_sorted: Vec<usize> = body.iter().copied().collect();
                    body_sorted.sort_unstable();
                    let mut final_cand_u: HashSet<V> = HashSet::new();
                    loop {
                        let mut cand_u = uniform.clone();
                        for &(pid, _) in &cand_phis {
                            cand_u.insert(V::Inst(pid));
                        }
                        for _ in 0..8 {
                            let mut inner_ch = false;
                            for &bb in &body_sorted {
                                for &idx in &self.blocks[bb].body {
                                    let v = V::Inst(idx);
                                    if cand_u.contains(&v) {
                                        continue;
                                    }
                                    if self.is_inst_uniform_under(idx, bb, in_loop, &cand_u, false) {
                                        cand_u.insert(v);
                                        inner_ch = true;
                                    }
                                }
                            }
                            if !inner_ch {
                                break;
                            }
                        }
                        let before_len = cand_phis.len();
                        cand_phis.retain(|&(_, bv)| is_u(&cand_u, bv));
                        if cand_phis.len() == before_len {
                            final_cand_u = cand_u;
                            break;
                        }
                        if cand_phis.is_empty() {
                            break;
                        }
                    }
                    if cand_phis.is_empty() {
                        continue;
                    }

                    // Lockstep exit proof: every exiting terminator in `body` MUST branch on a
                    // wave-uniform condition (zero divergent `break`/early exit!).
                    let mut lockstep_ok = true;
                    for &bb in &body_sorted {
                        if let Some(Term::CondBr(c, t, f)) = &self.blocks[bb].term
                            && body.contains(t) != body.contains(f)
                            && !is_u(&final_cand_u, *c)
                        {
                            lockstep_ok = false;
                            break;
                        }
                    }
                    if lockstep_ok {
                        for &(pid, _) in &cand_phis {
                            if uniform.insert(V::Inst(pid)) {
                                changed = true;
                            }
                        }
                    }
                }
            }

            if !changed {
                break;
            }
        }
        uniform
    }

    /// Computes values provably `< 32` unsigned for `wg <= 32` single-wave compute shaders.
    fn compute_lt32(&self, reached: &[bool], threads: Option<[u32; 3]>) -> HashSet<V> {
        let mut lt32: HashSet<V> = HashSet::new();
        let wg_le_32 = threads
            .and_then(|t| t[0].checked_mul(t[1]).and_then(|xy| xy.checked_mul(t[2])))
            .is_some_and(|wg| (1..=32).contains(&wg));
        if !wg_le_32 {
            return lt32;
        }
        let is_lt = |set: &HashSet<V>, v: V| -> bool {
            if set.contains(&v) {
                return true;
            }
            self.int_value(v)
                .is_some_and(|k| (0..32).contains(&k))
        };

        for _ in 0..6 {
            let mut changed = false;
            for (b, blk) in self.blocks.iter().enumerate() {
                if !reached[b] {
                    continue;
                }
                for &idx in &blk.body {
                    let v = V::Inst(idx);
                    if lt32.contains(&v)
                        || self.types[self.insts[idx as usize].ty.0 as usize] != TypeDef::Int(32)
                    {
                        continue;
                    }
                    let ok = match &self.insts[idx as usize].op {
                        Op::Call(fid, args) => {
                            let name = self.funcs[*fid as usize].name.as_str();
                            let code = args.first().and_then(|&a| self.int_value(a));
                            match code {
                                Some(96) if name == "dx.op.flattenedThreadIdInGroup.i32" => true,
                                Some(111) if name == "dx.op.waveGetLaneIndex" => true,
                                Some(118)
                                    if name == "dx.op.waveReadLaneFirst.i32" && args.len() == 2 =>
                                {
                                    is_lt(&lt32, args[1])
                                }
                                _ => false,
                            }
                        }
                        Op::Bin(Bin::And, a, b_op) => is_lt(&lt32, *a) || is_lt(&lt32, *b_op),
                        Op::Select(_, t, f) => is_lt(&lt32, *t) && is_lt(&lt32, *f),
                        _ => self.u32_bounds_with_threads(v, threads).0 < 32,
                    };
                    if ok {
                        lt32.insert(v);
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        lt32
    }

    /// Runs `WINMAC_M5_WRLF_OPT=1` (`W7-3`): `wg <= 32` single-wave folds + wave-uniform
    /// `WRLF(u) -> u` elimination + same-BB `WRLF` CSE & uniform-RHS commutation.
    #[cfg(test)]
    pub(crate) fn wrlf_opt(&mut self, threads: Option<[u32; 3]>) -> bool {
        self.wrlf_opt_with_mode(threads, 1)
    }

    /// Runs `WINMAC_M5_WRLF_OPT=1|2`:
    /// - `mode == 1`: exact Wave 7 `W7-3` behavior (byte-identical to `wrlf_opt`).
    /// - `mode >= 2`: Wave 8 `W8-WRLF-PHI` — adds sound lockstep uniform-loop `Phi`
    ///   uniformity propagation + `select(cond, u, u) -> u` fold (cleans up
    ///   `select(isHelperLane(), u, WRLF(u))` in a small glare filter & uniform loops).
    pub(crate) fn wrlf_opt_with_mode(&mut self, threads: Option<[u32; 3]>, mode: u8) -> bool {
        if mode == 0 || self.blocks.is_empty() {
            return false;
        }
        let reached = self.reached();
        let zero = self.i32(0);
        let t_val = self.bool(true);
        let f_val = self.bool(false);

        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut changed = false;

        // 1. Single-wave (`wg <= 32`) `< 32` algebraic folds (`WRLF(tid) & -32 -> 0`, `>> 5 -> 0`).
        let lt32 = self.compute_lt32(&reached, threads);
        if !lt32.is_empty() {
            for (b, blk) in self.blocks.iter().enumerate() {
                if !reached[b] {
                    continue;
                }
                for &idx in &blk.body {
                    match self.insts[idx as usize].op {
                        Op::Bin(Bin::And, a, b_op) => {
                            let a_lt = lt32.contains(&a);
                            let b_lt = lt32.contains(&b_op);
                            if (a_lt
                                && self
                                    .int_value(b_op)
                                    .is_some_and(|c| ((c as u32) & 0x1F) == 0))
                                || (b_lt
                                    && self
                                        .int_value(a)
                                        .is_some_and(|c| ((c as u32) & 0x1F) == 0))
                            {
                                repl[idx as usize] = Some(zero);
                                changed = true;
                            }
                        }
                        Op::Bin(Bin::LShr, a, sh_v) => {
                            if lt32.contains(&a)
                                && self
                                    .int_value(sh_v)
                                    .is_some_and(|s| (5..32).contains(&s))
                            {
                                repl[idx as usize] = Some(zero);
                                changed = true;
                            }
                        }
                        Op::Cmp(p @ (pred::IULT | pred::IUGE), a, c_v) => {
                            if lt32.contains(&a)
                                && self
                                    .int_value(c_v)
                                    .is_some_and(|c| (c as u32) >= 32)
                            {
                                repl[idx as usize] = Some(if p == pred::IULT { t_val } else { f_val });
                                changed = true;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        // 2-4. Wave-uniform `WRLF(u) -> u` + same-BB `WRLF` CSE + same-BB uniform-RHS commutation.
        let tree = self.dominator_tree();
        let (in_loop, loops_by_hdr) = self.compute_loops(&tree);
        let uniform = self.compute_wave_uniform(&reached, &in_loop, &loops_by_hdr, mode >= 2);
        let mut commute_rewrites: Vec<(u32, Op)> = Vec::new();

        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            let mut bb_wrlf: HashMap<(u32, V), V> = HashMap::new();
            let mut bb_wrlf_i32: HashMap<V, V> = HashMap::new();
            // Per-BB wave-uniform set (allows folding same-BB `WRLF(w)` inside loops without
            // leaking across loop exits, and clears on `dx.op.discard`).
            let mut bb_uniform: HashSet<V> = HashSet::new();

            for &idx in &blk.body {
                if repl[idx as usize].is_some() {
                    continue;
                }
                // `dx.op.discard` (opcode 82) changes the active lane mask mid-BB in Pixel Shaders.
                if self.is_discard_call(idx) {
                    bb_wrlf.clear();
                    bb_wrlf_i32.clear();
                    bb_uniform.clear();
                    continue;
                }
                let is_u_here = |v: V, bbu: &HashSet<V>| -> bool {
                    matches!(v, V::Const(_)) || uniform.contains(&v) || bbu.contains(&v)
                };
                if let Some((fid, raw_arg)) = self.is_wrlf_call(idx) {
                    let arg = resolve(&repl, raw_arg);

                    // Rule 2: `WRLF(uniform) -> uniform`.
                    if is_u_here(arg, &bb_uniform) {
                        repl[idx as usize] = Some(arg);
                        changed = true;
                        continue;
                    }

                    // Rule 3: Same-BB `WRLF(x)` CSE (strictly within same discard-free region).
                    if let Some(&prev) = bb_wrlf.get(&(fid, arg)) {
                        repl[idx as usize] = Some(prev);
                        changed = true;
                        continue;
                    }

                    // Rule 4: Same-BB `WRLF(op(x, uniform)) -> op(WRLF(x), uniform)` for pure i32 ops.
                    let is_i32_wrlf =
                        self.types[self.insts[idx as usize].ty.0 as usize] == TypeDef::Int(32);
                    if is_i32_wrlf
                        && let V::Inst(ai) = arg
                        && let Op::Bin(
                            bop @ (Bin::Add
                            | Bin::Sub
                            | Bin::Mul
                            | Bin::And
                            | Bin::Or
                            | Bin::Xor
                            | Bin::Shl
                            | Bin::LShr
                            | Bin::AShr),
                            lhs,
                            rhs,
                        ) = self.insts[ai as usize].op
                    {
                        let lhs_r = resolve(&repl, lhs);
                        let rhs_r = resolve(&repl, rhs);
                        if let Some(&w_lhs) = bb_wrlf_i32.get(&lhs_r)
                            && is_u_here(rhs_r, &bb_uniform)
                        {
                            commute_rewrites.push((idx, Op::Bin(bop, w_lhs, rhs_r)));
                            let cur = V::Inst(idx);
                            bb_wrlf.insert((fid, arg), cur);
                            bb_wrlf_i32.insert(arg, cur);
                            bb_uniform.insert(cur);
                            changed = true;
                            continue;
                        }
                        if let Some(&w_rhs) = bb_wrlf_i32.get(&rhs_r)
                            && is_u_here(lhs_r, &bb_uniform)
                        {
                            commute_rewrites.push((idx, Op::Bin(bop, lhs_r, w_rhs)));
                            let cur = V::Inst(idx);
                            bb_wrlf.insert((fid, arg), cur);
                            bb_wrlf_i32.insert(arg, cur);
                            bb_uniform.insert(cur);
                            changed = true;
                            continue;
                        }
                    }

                    let cur = V::Inst(idx);
                    bb_wrlf.insert((fid, arg), cur);
                    if is_i32_wrlf {
                        bb_wrlf_i32.insert(arg, cur);
                    }
                    bb_uniform.insert(cur);
                } else {
                    // Propagate per-BB wave-uniformity for non-WRLF wave broadcasts and pure ops
                    // inside loop blocks so same-BB expressions over them still simplify.
                    let cur = V::Inst(idx);
                    if mode >= 2
                        && let Op::Select(_, t_op, f_op) = self.insts[idx as usize].op
                    {
                        let tr = resolve(&repl, t_op);
                        let fr = resolve(&repl, f_op);
                        if tr == fr {
                            repl[idx as usize] = Some(tr);
                            changed = true;
                            continue;
                        }
                    }
                    if self.is_wave_broadcast_call(idx) {
                        bb_uniform.insert(cur);
                    } else if in_loop[b] && !bb_uniform.is_empty() {
                        let local_u = match &self.insts[idx as usize].op {
                            Op::Bin(_, a, b_op) | Op::Cmp(_, a, b_op) => {
                                is_u_here(*a, &bb_uniform) && is_u_here(*b_op, &bb_uniform)
                            }
                            Op::Cast(_, a) | Op::Extract(a, _) => is_u_here(*a, &bb_uniform),
                            Op::Select(c, t, f) => {
                                is_u_here(*c, &bb_uniform)
                                    && is_u_here(*t, &bb_uniform)
                                    && is_u_here(*f, &bb_uniform)
                            }
                            _ => false,
                        };
                        if local_u {
                            bb_uniform.insert(cur);
                        }
                    }
                }
            }
        }

        if !changed {
            return false;
        }
        for (idx, new_op) in commute_rewrites {
            self.insts[idx as usize].op = new_op;
        }
        if repl.iter().any(Option::is_some) {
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
        }
        self.optimise(FOLD | DEAD);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::bitcode::Attr;

    fn add_wrlf_helpers(m: &mut Module) -> (V, V, V, V, V) {
        let i32t = m.int(32);
        let void = m.void();
        let flat_ty = m.func_ty(i32t, vec![i32t]);
        let _ = m.ptr(flat_ty);
        let flat_fn = m.function("dx.op.flattenedThreadIdInGroup.i32", flat_ty, Some(Attr::ReadNone), false);
        let gid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(gid_ty);
        let gid_fn = m.function("dx.op.groupId.i32", gid_ty, Some(Attr::ReadNone), false);
        let wrlf_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(wrlf_ty);
        let wrlf_fn = m.function("dx.op.waveReadLaneFirst.i32", wrlf_ty, Some(Attr::NoUnwind), false);
        let lane_ty = m.func_ty(i32t, vec![i32t]);
        let _ = m.ptr(lane_ty);
        let lane_fn = m.function("dx.op.waveGetLaneIndex", lane_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.rawBufferStore.i32", sink_ty, None, false);
        (flat_fn, gid_fn, wrlf_fn, lane_fn, sink_fn)
    }

    #[test]
    fn wrlf_opt_folds_32_thread_tid_mask_and_preserves_64_thread_group() {
        let build = || -> (Module, u32, u32) {
            let mut m = Module::default();
            let b0 = m.new_block();
            let (flat_fn, _, wrlf_fn, lane_fn, sink_fn) = add_wrlf_helpers(&mut m);
            let c96 = m.i32(96);
            let c111 = m.i32(111);
            let c118 = m.i32(118);
            let c5 = m.i32(5);
            let neg32 = m.i32(0xFFFF_FFE0);

            let tid = m.call(b0, flat_fn, vec![c96]);
            let first = m.call(b0, wrlf_fn, vec![c118, tid]);
            let masked = m.bin(b0, Bin::And, first, neg32);
            let shifted = m.bin(b0, Bin::LShr, first, c5);
            let lane = m.call(b0, lane_fn, vec![c111]);
            let sum = m.bin(b0, Bin::Add, masked, lane);
            let out = m.bin(b0, Bin::Or, sum, shifted);
            let _ = m.call(b0, sink_fn, vec![out]);
            m.terminate(b0, Term::Ret);
            let V::Inst(mi) = masked else { unreachable!() };
            let V::Inst(si) = shifted else { unreachable!() };
            (m, mi, si)
        };

        // 4x8x1 = 32 threads: both `WRLF(tid) & -32` and `WRLF(tid) >> 5` fold to 0!
        let (mut m32, mi32, si32) = build();
        assert!(m32.wrlf_opt(Some([4, 8, 1])));
        assert!(!m32.blocks[0].body.contains(&mi32));
        assert!(!m32.blocks[0].body.contains(&si32));

        // 8x8x1 = 64 threads: MUST NOT fold `WRLF(tid) & -32`!
        let (mut m64, mi64, si64) = build();
        assert!(!m64.wrlf_opt(Some([8, 8, 1])));
        assert!(m64.blocks[0].body.contains(&mi64));
        assert!(m64.blocks[0].body.contains(&si64));
    }

    #[test]
    fn wrlf_opt_elides_uniform_cse_and_commutes_same_bb_without_cross_bb_cse() {
        let mut m = Module::default();
        let b0 = m.new_block();
        let b1 = m.new_block();
        let b2 = m.new_block();
        let (flat_fn, gid_fn, wrlf_fn, _, sink_fn) = add_wrlf_helpers(&mut m);
        let c94 = m.i32(94);
        let c96 = m.i32(96);
        let c118 = m.i32(118);
        let c0 = m.i32(0);
        let c7 = m.i32(7);

        let tid = m.call(b0, flat_fn, vec![c96]);
        let gid = m.call(b0, gid_fn, vec![c94, c0]);

        // 1. Wave-uniform `WRLF(gid + 7)` -> eliminated!
        let u_expr = m.bin(b0, Bin::Add, gid, c7);
        let w_u = m.call(b0, wrlf_fn, vec![c118, u_expr]);

        // 2. Duplicate same-BB `WRLF(tid)` -> CSE'd!
        let w1 = m.call(b0, wrlf_fn, vec![c118, tid]);
        let w2 = m.call(b0, wrlf_fn, vec![c118, tid]);

        // 3. `WRLF(w1)` (nested uniform) -> eliminated!
        let w_nested = m.call(b0, wrlf_fn, vec![c118, w1]);

        // 4. Same-BB `WRLF(tid + gid)` -> commuted in-place to `w1 + gid`!
        let tid_plus_gid = m.bin(b0, Bin::Add, tid, gid);
        let w_comm = m.call(b0, wrlf_fn, vec![c118, tid_plus_gid]);

        let s0 = m.bin(b0, Bin::Xor, w_u, w2);
        let s1 = m.bin(b0, Bin::Xor, s0, w_nested);
        let s2 = m.bin(b0, Bin::Xor, s1, w_comm);
        let _ = m.call(b0, sink_fn, vec![s2]);
        let cond = m.cmp(b0, pred::NE, tid, c0);
        m.terminate(b0, Term::CondBr(cond, b1, b2));

        // Divergent child block `b1`: `WRLF(tid)` has a DIFFERENT active lane mask -> MUST NOT CSE with `w1`!
        let w_div = m.call(b1, wrlf_fn, vec![c118, tid]);
        let _ = m.call(b1, sink_fn, vec![w_div]);
        m.terminate(b1, Term::Br(b2));
        m.terminate(b2, Term::Ret);

        let V::Inst(wu_i) = w_u else { unreachable!() };
        let V::Inst(w2_i) = w2 else { unreachable!() };
        let V::Inst(wn_i) = w_nested else { unreachable!() };
        let V::Inst(wc_i) = w_comm else { unreachable!() };
        let V::Inst(wdiv_i) = w_div else { unreachable!() };

        assert!(m.wrlf_opt(Some([8, 8, 1])));
        assert!(!m.blocks[b0].body.contains(&wu_i), "uniform WRLF must elide");
        assert!(!m.blocks[b0].body.contains(&w2_i), "same-BB duplicate WRLF must CSE");
        assert!(!m.blocks[b0].body.contains(&wn_i), "nested WRLF(WRLF) must elide");
        assert!(
            matches!(m.insts[wc_i as usize].op, Op::Bin(Bin::Add, a, b) if a == w1 && b == gid),
            "WRLF(tid + gid) must commute to Add(w1, gid)"
        );
        assert!(
            m.blocks[b1].body.contains(&wdiv_i) && m.is_wrlf_call(wdiv_i).is_some(),
            "cross-BB divergent WRLF must stay intact"
        );
    }

    #[test]
    fn wrlf_opt_does_not_leak_in_loop_wrlf_uniformity_past_loop_exit() {
        let mut m = Module::default();
        let entry = m.new_block();
        let loop_hdr = m.new_block();
        let after_loop = m.new_block();
        let (flat_fn, _, wrlf_fn, _, sink_fn) = add_wrlf_helpers(&mut m);
        let c96 = m.i32(96);
        let c118 = m.i32(118);

        let tid = m.call(entry, flat_fn, vec![c96]);
        m.terminate(entry, Term::Br(loop_hdr));

        // Inside `loop_hdr`: `%w = WRLF(%tid)`. Different lanes can exit on different iterations
        // with distinct values of `%w`! Same-BB `WRLF(%w)` may fold, but post-loop `WRLF(%w)` MUST NOT!
        let w = m.call(loop_hdr, wrlf_fn, vec![c118, tid]);
        let same_bb_nested = m.call(loop_hdr, wrlf_fn, vec![c118, w]);
        let done = m.cmp(loop_hdr, pred::EQ, tid, same_bb_nested);
        m.terminate(loop_hdr, Term::CondBr(done, after_loop, loop_hdr));

        // After loop reconvergence: `%w` is divergent across lanes -> `WRLF(%w)` MUST stay intact!
        let w_post = m.call(after_loop, wrlf_fn, vec![c118, w]);
        let _ = m.call(after_loop, sink_fn, vec![w_post]);
        m.terminate(after_loop, Term::Ret);

        let V::Inst(same_i) = same_bb_nested else { unreachable!() };
        let V::Inst(post_i) = w_post else { unreachable!() };

        assert!(m.wrlf_opt(Some([8, 8, 1])));
        assert!(!m.blocks[loop_hdr].body.contains(&same_i), "same-BB nested WRLF inside loop should fold");
        assert!(
            m.blocks[after_loop].body.contains(&post_i) && m.is_wrlf_call(post_i).is_some(),
            "post-loop WRLF of in-loop WRLF must stay intact after divergent loop reconvergence"
        );
    }

    #[test]
    fn wrlf_opt_clears_same_bb_cse_and_commutation_across_discard() {
        let mut m = Module::default();
        let b0 = m.new_block();
        let i32t = m.int(32);
        let i1t = m.int(1);
        let void = m.void();
        let (flat_fn, gid_fn, wrlf_fn, _, sink_fn) = add_wrlf_helpers(&mut m);
        let disc_ty = m.func_ty(void, vec![i32t, i1t]);
        let _ = m.ptr(disc_ty);
        let disc_fn = m.function("dx.op.discard", disc_ty, None, false);

        let c0 = m.i32(0);
        let c82 = m.i32(82);
        let c94 = m.i32(94);
        let c96 = m.i32(96);
        let c118 = m.i32(118);

        let tid = m.call(b0, flat_fn, vec![c96]);
        let gid = m.call(b0, gid_fn, vec![c94, c0]);
        let w1 = m.call(b0, wrlf_fn, vec![c118, tid]);
        let kill = m.cmp(b0, pred::EQ, tid, c0);
        let _ = m.call(b0, disc_fn, vec![c82, kill]);
        // Active lane mask changed across `discard`: neither commutation nor CSE may reuse `w1`!
        let sum = m.bin(b0, Bin::Add, tid, gid);
        let w3 = m.call(b0, wrlf_fn, vec![c118, sum]);
        let w2 = m.call(b0, wrlf_fn, vec![c118, tid]);
        let out = m.bin(b0, Bin::Xor, w1, w2);
        let out2 = m.bin(b0, Bin::Xor, out, w3);
        let _ = m.call(b0, sink_fn, vec![out2]);
        m.terminate(b0, Term::Ret);

        let V::Inst(w2_i) = w2 else { unreachable!() };
        let V::Inst(w3_i) = w3 else { unreachable!() };

        assert!(!m.wrlf_opt(None));
        assert!(m.blocks[b0].body.contains(&w2_i) && m.is_wrlf_call(w2_i).is_some());
        assert!(m.blocks[b0].body.contains(&w3_i) && m.is_wrlf_call(w3_i).is_some());
    }

    #[test]
    fn wrlf_opt_v2_propagates_lockstep_uniform_loop_phi_and_rejects_divergent_exit() {
        // The loop a small glare filter has:
        // - Lockstep loop (`i = phi [0, pre], [i+3, hdr]`, exit `i < gid` uniform):
        //   `mode == 1` leaves `WRLF(i)` + `select(isHelperLane(), i, WRLF(i))`;
        //   `mode == 2` eliminates BOTH `WRLF` and `select(isHelperLane)`!
        // - Divergent-exit loop (exit `i < tid`): `mode == 2` MUST keep `WRLF(i)`!
        let build_loop = |divergent_exit: bool| -> (Module, u32, u32) {
            let mut m = Module::default();
            let i1t = m.int(1);
            let i32t = m.int(32);
            let (flat_fn, gid_fn, wrlf_fn, _, sink_fn) = add_wrlf_helpers(&mut m);
            let hlp_ty = m.func_ty(i1t, vec![i32t]);
            let _ = m.ptr(hlp_ty);
            let hlp_fn = m.function("dx.op.isHelperLane.i1", hlp_ty, Some(Attr::ReadNone), false);

            let b_pre = m.new_block();
            let b_hdr = m.new_block();
            let b_exit = m.new_block();

            let c0 = m.i32(0);
            let c3 = m.i32(3);
            let c94 = m.i32(94);
            let c96 = m.i32(96);
            let c118 = m.i32(118);
            let c221 = m.i32(221);

            let bound = if divergent_exit {
                m.call(b_pre, flat_fn, vec![c96])
            } else {
                m.call(b_pre, gid_fn, vec![c94, c0])
            };
            m.terminate(b_pre, Term::Br(b_hdr));

            let iv = m.phi(b_hdr, i32t);
            let next_iv = m.bin(b_hdr, Bin::Add, iv, c3);
            let w_iv = m.call(b_hdr, wrlf_fn, vec![c118, iv]);
            let is_hlp = m.call(b_hdr, hlp_fn, vec![c221]);
            let sel_hlp = m.select(b_hdr, is_hlp, iv, w_iv);
            let _ = m.call(b_hdr, sink_fn, vec![sel_hlp]);
            let cond = m.cmp(b_hdr, pred::IULT, next_iv, bound);
            m.terminate(b_hdr, Term::CondBr(cond, b_hdr, b_exit));
            m.set_phi(iv, vec![(c0, b_pre), (next_iv, b_hdr)]);
            m.terminate(b_exit, Term::Ret);

            let V::Inst(w_i) = w_iv else { unreachable!() };
            let V::Inst(sel_i) = sel_hlp else { unreachable!() };
            (m, w_i, sel_i)
        };

        // Mode 1 leaves uniform-loop WRLF untouched; Mode 2 eliminates WRLF + select(isHelperLane)!
        let (mut m1, w1, s1) = build_loop(false);
        assert!(!m1.wrlf_opt_with_mode(None, 1));
        assert!(m1.blocks[1].body.contains(&w1) && m1.blocks[1].body.contains(&s1));

        let (mut m2, w2, s2) = build_loop(false);
        assert!(m2.wrlf_opt_with_mode(None, 2));
        assert!(!m2.blocks[1].body.contains(&w2), "mode 2 must fold uniform-loop WRLF(iv)");
        assert!(!m2.blocks[1].body.contains(&s2), "mode 2 must fold select(isHelperLane, iv, iv)");
        super::super::check::ssa(&m2).expect("wrlf_opt v2 must preserve valid SSA");

        // Divergent-exit loop MUST NOT mark `iv` uniform even under mode 2!
        let (mut m_div, wd, sd) = build_loop(true);
        assert!(!m_div.wrlf_opt_with_mode(None, 2));
        assert!(m_div.blocks[1].body.contains(&wd) && m_div.blocks[1].body.contains(&sd));
    }
}
