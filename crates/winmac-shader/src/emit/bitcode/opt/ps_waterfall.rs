//! Nested 2D and standalone 1D Pixel Shader descriptor waterfall elimination
//! (`WINMAC_M5_PS_WATERFALL_OPT=1`).
//!
//! When RDNA2 pixel shaders index texture and/or sampler descriptors per-lane
//! inside nested loops (`resource.rs` `SPLIT`), WinMac emits 2D (`BB_outer ->
//! BB_inner -> BB_latch -> BB_exit`) or 1D (`BB_inner -> BB_inner | BB_exit`)
//! software waterfall loops using `dx.op.waveReadLaneFirst.i32` +
//! `select(isHelperLane(), own, first)` + `createHandleFromHeap(..., nonUniform=false)`.
//!
//! On Apple M5 Pro (`Apple10`), hardware bindless handles natively support
//! `nonUniform = true` (`+0` Inst / `+0` ALU / `+0 B` spill). For read-only,
//! side-effect-free PS waterfall loops:
//! - Explicit-LOD / load operations collapse directly to single-shot
//!   `createHandleFromHeap(own_idx, is_samp, /*nonUniform=*/true)`.
//! - Implicit-LOD `dx.op.sample.f32` (`60`) pre-computes coarse 2x2 quad
//!   gradients (`dx.op.unary.f32` opcodes `83`/`84`, matching `lower.rs`) in
//!   straight-line uniform quad control flow and emits one
//!   `dx.op.sampleGrad.f32` (`63`) with `nonUniform = true`.

use std::collections::{HashMap, HashSet};

use super::super::{Attr, Bin, Const, Module, Op, Term, TypeDef, V, for_each_operand, pred};
use super::{DEAD, Effect, FOLD, map_operands, resolve};

struct WaterfallVar {
    wrlf_inst: u32,
    first_val: V,
    own_val: V,
    match_inst: u32,
}

struct InnerMatch {
    bb: usize,
    pre: usize,
    exit: usize,
    var: WaterfallVar,
    iter_phi: u32,
    /// `Some((active_phi, init_active))` for Form B; `None` for 1D Form A (`or(match, iter >= cap)`).
    active_phi: Option<(u32, V)>,
    /// `(phi_inst, init_val_from_pre, acc_next_inst)`
    accs: Vec<(u32, V, u32)>,
    /// `sample.f32` calls to convert to `DerivCoarseX/Y` + `sampleGrad.f32`: `(inst_idx, spatial_dims)`
    samples: Vec<(u32, usize)>,
}

struct EqMuxChain {
    idx_v: V,
    seed: V,
    keys: Vec<u32>,
}

struct Outer2DMatch {
    outer: usize,
    pre: usize,
    latch: usize,
    exit: usize,
    var: WaterfallVar,
    iter_phi: Option<u32>,
    active_phi: Option<(u32, V)>,
    /// `(outer_phi, init_val_from_pre)`
    outer_accs: Vec<(u32, V)>,
    inner: InnerMatch,
}

impl Module {
    /// Collapses read-only 2D nested and 1D standalone Pixel Shader descriptor
    /// waterfall loops into single-shot `nonUniform = true` fetches. Exact.
    pub(crate) fn ps_waterfall_opt(&mut self) -> usize {
        self.waterfall_opt_core(true, false)
    }

    /// Wave 5 `W5-5A` (`WINMAC_M5_WATERFALL_V2=1`):
    /// Cross-stage 2D + 1D (Form-A `or(match, iter >= cap)` and Form-B `active_phi`)
    /// read-only `waveReadLaneFirst` waterfall dissolution across Compute, Pixel, Mesh,
    /// and Vertex shaders, followed by `u32_bounds_with_threads` `pred::EQ | pred::NE`
    /// known-bits / upper-bound folding, seed-identity RDNA2 `M0` `v_movrels` select-chain
    /// pruning, and straight-line block merging. 100% 0-ULP bit-exact.
    pub(crate) fn waterfall_opt_v2(
        &mut self,
        is_pixel: bool,
        threads: Option<[u32; 3]>,
    ) -> usize {
        let collapsed = self.waterfall_opt_core(is_pixel, true);
        let pruned = self.fold_eq_ne_bounds_and_prune_mux(threads);
        if (collapsed > 0 || pruned > 0) && self.merge_linear_blocks() {
            self.drop_dead();
        }
        collapsed
    }

    fn waterfall_opt_core(&mut self, is_pixel: bool, allow_form_a_1d: bool) -> usize {
        let mut collapsed = 0usize;
        for _round in 0..32 {
            let n = self.blocks.len();
            let preds = self.compute_reachable_preds();
            let mut did_any = false;

            // Pass 1: 2D nested waterfall (`outer -> inner -> latch -> exit`, `outer != 0`).
            for outer in 1..n {
                if let Some(m2d) = self.match_2d_waterfall(outer, &preds, is_pixel) {
                    self.apply_2d_waterfall(m2d);
                    collapsed += 1;
                    did_any = true;
                    break;
                }
            }
            if did_any {
                self.optimise(FOLD | DEAD);
                continue;
            }

            // Pass 2: 1D standalone waterfall (`inner -> inner | exit`, `inner_bb != 0`).
            for inner_bb in 1..n {
                if let Some(m1d) =
                    self.match_1d_waterfall(inner_bb, &preds, is_pixel, allow_form_a_1d)
                {
                    self.apply_1d_waterfall(m1d);
                    collapsed += 1;
                    did_any = true;
                    break;
                }
            }
            if !did_any {
                break;
            }
            self.optimise(FOLD | DEAD);
        }
        collapsed
    }

    fn compute_reachable_preds(&self) -> Vec<Vec<usize>> {
        let n = self.blocks.len();
        let mut preds = vec![Vec::new(); n];
        let mut seen = vec![false; n];
        if n == 0 {
            return preds;
        }
        let mut stack = vec![0usize];
        seen[0] = true;
        while let Some(b) = stack.pop() {
            match self.term(b) {
                Some(Term::Br(t)) => {
                    preds[t].push(b);
                    if !seen[t] {
                        seen[t] = true;
                        stack.push(t);
                    }
                }
                Some(Term::CondBr(_, t, f)) => {
                    preds[t].push(b);
                    preds[f].push(b);
                    if !seen[t] {
                        seen[t] = true;
                        stack.push(t);
                    }
                    if !seen[f] {
                        seen[f] = true;
                        stack.push(f);
                    }
                }
                _ => {}
            }
        }
        preds
    }

    fn def_blocks(&self) -> Vec<usize> {
        let mut def_bb = vec![usize::MAX; self.insts.len()];
        for (b, blk) in self.blocks.iter().enumerate() {
            for &i in blk.phis.iter().chain(&blk.body) {
                def_bb[i as usize] = b;
            }
        }
        def_bb
    }

    fn is_dx_call(&self, inst_idx: u32, name: &str, opcode: i64) -> bool {
        let Op::Call(f, args) = &self.insts[inst_idx as usize].op else {
            return false;
        };
        self.funcs[*f as usize].name == name
            && args.first().and_then(|&a| self.int_value(a)) == Some(opcode)
    }

    fn find_waterfall_var(
        &self,
        bb: usize,
        loop_bbs: &HashSet<usize>,
        def_bb: &[usize],
        is_pixel: bool,
    ) -> Option<WaterfallVar> {
        let mut wrlf_inst = None;
        let mut own_val = None;
        for &i in &self.blocks[bb].body {
            if self.is_dx_call(i, "dx.op.waveReadLaneFirst.i32", 118) {
                if wrlf_inst.is_some() {
                    return None; // More than one waveReadLaneFirst in this header.
                }
                let Op::Call(_, args) = &self.insts[i as usize].op else {
                    return None;
                };
                let own = *args.get(1)?;
                // `own` must be defined outside the waterfall loop.
                if let V::Inst(oi) = own
                    && loop_bbs.contains(&def_bb[oi as usize])
                {
                    return None;
                }
                wrlf_inst = Some(i);
                own_val = Some(own);
            }
        }
        let wrlf_inst = wrlf_inst?;
        let own_val = own_val?;
        let wrlf_v = V::Inst(wrlf_inst);

        // Optional Pixel Shader `select(isHelperLane(), own, wrlf)` wrapper.
        let mut first_val = wrlf_v;
        if is_pixel {
            for &i in &self.blocks[bb].body {
                if let Op::Select(V::Inst(hi), t, f) = self.insts[i as usize].op
                    && self.is_dx_call(hi, "dx.op.isHelperLane.i1", 221)
                    && t == own_val
                    && f == wrlf_v
                {
                    first_val = V::Inst(i);
                    break;
                }
            }
        }

        // Match `cmp(EQ, first_val, own_val)` (either operand order).
        let mut match_inst = None;
        for &i in &self.blocks[bb].body {
            if let Op::Cmp(pred::EQ, a, b) = self.insts[i as usize].op
                && ((a == first_val && b == own_val) || (a == own_val && b == first_val))
            {
                match_inst = Some(i);
                break;
            }
        }
        let match_inst = match_inst?;
        Some(WaterfallVar {
            wrlf_inst,
            first_val,
            own_val,
            match_inst,
        })
    }

    /// Checks whether `v` is `iter + 1` where `iter` is `V::Inst(iter_phi)`.
    fn is_iter_inc(&self, v: V, iter_phi: u32) -> bool {
        let V::Inst(i) = v else { return false };
        let Op::Bin(Bin::Add, a, b) = self.insts[i as usize].op else {
            return false;
        };
        let target = V::Inst(iter_phi);
        (a == target && self.int_value(b) == Some(1))
            || (b == target && self.int_value(a) == Some(1))
    }

    /// Checks whether `cmp_v` is `iter_next < cap` (with `cap >= min_cap`) if `want_continue`,
    /// or `iter_next >= cap` (with `cap >= min_cap`) if `!want_continue`, returning the `Cmp`
    /// instruction index.
    fn is_watchdog_cmp_min(
        &self,
        cmp_v: V,
        iter_next: V,
        want_continue: bool,
        min_cap: i64,
    ) -> Option<u32> {
        let V::Inst(i) = cmp_v else { return None };
        let Op::Cmp(p, a, b) = self.insts[i as usize].op else {
            return None;
        };
        let ok = if want_continue {
            (p == pred::IULT && a == iter_next && self.int_value(b).is_some_and(|c| c >= min_cap))
                || (p == pred::IUGT
                    && b == iter_next
                    && self.int_value(a).is_some_and(|c| c >= min_cap))
        } else {
            (p == pred::IUGE && a == iter_next && self.int_value(b).is_some_and(|c| c >= min_cap))
                || (p == pred::IULE
                    && b == iter_next
                    && self.int_value(a).is_some_and(|c| c >= min_cap))
        };
        ok.then_some(i)
    }

    /// Checks whether `cmp_v` is `iter_next < cap` (with `cap >= 32`) if `want_continue`,
    /// or `iter_next >= cap` (with `cap >= 32`) if `!want_continue`.
    fn is_watchdog_cmp(&self, cmp_v: V, iter_next: V, want_continue: bool) -> bool {
        self.is_watchdog_cmp_min(cmp_v, iter_next, want_continue, 32)
            .is_some()
    }

    /// Recognises `next_active` clearing `active_phi` whenever `match_v` is true.
    fn is_active_clear(&self, next_v: V, active_v: V, match_v: V) -> bool {
        let V::Inst(i) = next_v else { return false };
        match self.insts[i as usize].op {
            // `select(active, select(match, false, active), active)` (WinMac structurizer)
            Op::Select(c, V::Inst(inner), f) if c == active_v && f == active_v => {
                matches!(
                    self.insts[inner as usize].op,
                    Op::Select(cm, ft, ff)
                        if cm == match_v && self.int_value(ft) == Some(0) && ff == active_v
                )
            }
            // `select(match, false, active)`
            Op::Select(cm, ft, ff)
                if cm == match_v && self.int_value(ft) == Some(0) && ff == active_v =>
            {
                true
            }
            // `and(active, xor(match, true))`
            Op::Bin(Bin::And, a, b) => {
                let is_not_match = |x: V| match x {
                    V::Inst(xi) => match self.insts[xi as usize].op {
                        Op::Bin(Bin::Xor, p, q) => {
                            (p == match_v && self.int_value(q).is_some_and(|k| k != 0))
                                || (q == match_v && self.int_value(p).is_some_and(|k| k != 0))
                        }
                        _ => false,
                    },
                    _ => false,
                };
                (a == active_v && is_not_match(b)) || (b == active_v && is_not_match(a))
            }
            _ => false,
        }
    }

    fn is_and_of(&self, v: V, x: V, y: V) -> bool {
        let V::Inst(i) = v else { return false };
        matches!(
            self.insts[i as usize].op,
            Op::Bin(Bin::And, a, b) if (a == x && b == y) || (a == y && b == x)
        )
    }

    /// Spatial coordinate count for `dx.op.sample.f32` (`60`) from the handle's
    /// `annotateHandle` properties (`props.0 & 0xFF`).
    fn sample_spatial_dims(&self, srv_handle: V) -> Option<usize> {
        let V::Inst(hi) = srv_handle else {
            return None;
        };
        let Op::Call(f, args) = &self.insts[hi as usize].op else {
            return None;
        };
        if self.funcs[*f as usize].name != "dx.op.annotateHandle" || args.len() < 3 {
            return None;
        }
        // Require the underlying handle to come from `createHandleFromHeap`.
        let V::Inst(inner_i) = args[1] else {
            return None;
        };
        if !self.is_dx_call(inner_i, "dx.op.createHandleFromHeap", 218) {
            return None;
        }
        let V::Const(ci) = args[2] else {
            return None;
        };
        let Const::Aggregate(fields) = &self.consts[ci as usize].1 else {
            return None;
        };
        let p0 = self.int_value(V::Const(*fields.first()?))? as u32;
        match p0 & 0xFF {
            1 | 6 => Some(1), // Texture1D, Texture1DArray
            2 | 7 => Some(2), // Texture2D, Texture2DArray
            3 | 5 => Some(3), // Texture3D, TextureCube
            _ => None,
        }
    }

    /// Whether `v` is loop-invariant (transitively depends on no instruction in
    /// `loop_bbs` other than pure ops over values defined outside `loop_bbs`,
    /// never touching any phi or `waveReadLaneFirst` inside `loop_bbs`).
    fn is_loop_invariant_pure(
        &self,
        v: V,
        loop_bbs: &HashSet<usize>,
        def_bb: &[usize],
        effects: &[Effect],
        depth: u32,
    ) -> bool {
        let V::Inst(i) = v else {
            return true;
        };
        if !loop_bbs.contains(&def_bb[i as usize]) {
            return true;
        }
        if depth == 0 {
            return false;
        }
        if matches!(self.insts[i as usize].op, Op::Phi(..)) {
            return false;
        }
        if let Op::Call(f, _) = self.insts[i as usize].op
            && effects[f as usize] != Effect::Pure
        {
            return false;
        }
        if matches!(
            self.insts[i as usize].op,
            Op::Load(..) | Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..)
        ) {
            return false;
        }
        let mut ok = true;
        for_each_operand(&self.insts[i as usize].op, |op| {
            if ok && !self.is_loop_invariant_pure(op, loop_bbs, def_bb, effects, depth - 1) {
                ok = false;
            }
        });
        ok
    }

    fn phi_pair(&self, phi_inst: u32, b0: usize, b1: usize) -> Option<(V, V)> {
        let Op::Phi(inc) = &self.insts[phi_inst as usize].op else {
            return None;
        };
        if inc.len() != 2 {
            return None;
        }
        if inc[0].1 == b0 && inc[1].1 == b1 {
            Some((inc[0].0, inc[1].0))
        } else if inc[0].1 == b1 && inc[1].1 == b0 {
            Some((inc[1].0, inc[0].0))
        } else {
            None
        }
    }

    fn is_forbidden_waterfall_call(name: &str, opcode: Option<i64>) -> bool {
        let has_wave_or_quad = name
            .as_bytes()
            .windows(4)
            .any(|w| w.eq_ignore_ascii_case(b"wave") || w.eq_ignore_ascii_case(b"quad"));
        has_wave_or_quad
            || matches!(opcode, Some(61 | 64 | 81 | 83..=86 | 110..=124))
            || (opcode == Some(60) && name != "dx.op.sample.f32")
    }

    /// Verifies that the Form-A iteration-counter chain (`iter_phi -> iter_next -> wd -> bc`)
    /// has zero computational users anywhere in reachable blocks (inside or outside `bb`).
    fn verify_form_a_ctrl_isolated(
        &self,
        bb: usize,
        iter_phi: u32,
        iter_next_i: u32,
        wd_i: u32,
        bc_i: u32,
        nm_i: Option<u32>,
    ) -> bool {
        let reached = self.reached();
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &i in blk.phis.iter().chain(&blk.body) {
                let mut bad = false;
                for_each_operand(&self.insts[i as usize].op, |v| {
                    let V::Inst(oi) = v else { return };
                    if (oi == iter_phi && i != iter_next_i)
                        || (oi == iter_next_i && i != iter_phi && i != wd_i)
                        || (oi == wd_i && i != bc_i)
                        || (nm_i == Some(oi) && i != bc_i)
                        || oi == bc_i
                    {
                        bad = true;
                    }
                });
                if bad {
                    return false;
                }
            }
            if b != bb
                && let Some(Term::CondBr(V::Inst(ci), ..)) = self.term(b)
                && (ci == iter_phi
                    || ci == iter_next_i
                    || ci == wd_i
                    || ci == bc_i
                    || nm_i == Some(ci))
            {
                return false;
            }
        }
        true
    }

    fn match_inner_block(
        &self,
        bb: usize,
        pre: usize,
        loop_bbs: &HashSet<usize>,
        preds: &[Vec<usize>],
        def_bb: &[usize],
        is_nested_2d: bool,
        is_pixel: bool,
        allow_form_a_1d: bool,
    ) -> Option<InnerMatch> {
        if bb == 0
            || preds[bb].len() != 2
            || !((preds[bb][0] == pre && preds[bb][1] == bb)
                || (preds[bb][0] == bb && preds[bb][1] == pre))
        {
            return None;
        }
        let Some(Term::CondBr(br_cond, t, f)) = self.term(bb) else {
            return None;
        };
        let (exit, branch_on_continue) = if t == bb && f != bb {
            (f, true)
        } else if f == bb && t != bb {
            (t, false)
        } else {
            return None;
        };

        let var = self.find_waterfall_var(bb, loop_bbs, def_bb, is_pixel)?;
        let match_v = V::Inst(var.match_inst);

        // Classify phis in `bb`: 1 iter counter, optional active mask (Form B), N accumulators.
        let mut iter_phi: Option<(u32, V)> = None;
        let mut active_phi: Option<(u32, V, V)> = None;
        let mut acc_candidates: Vec<(u32, V, V)> = Vec::new();
        for &pi in &self.blocks[bb].phis {
            let (from_pre, from_back) = self.phi_pair(pi, pre, bb)?;
            let ty = &self.types[self.insts[pi as usize].ty.0 as usize];
            if *ty == TypeDef::Int(32)
                && self.int_value(from_pre) == Some(0)
                && self.is_iter_inc(from_back, pi)
                && iter_phi.is_none()
            {
                iter_phi = Some((pi, from_back));
            } else if *ty == TypeDef::Int(1)
                && self.is_active_clear(from_back, V::Inst(pi), match_v)
                && active_phi.is_none()
            {
                active_phi = Some((pi, from_pre, from_back));
            } else {
                acc_candidates.push((pi, from_pre, from_back));
            }
        }
        let (iter_phi, iter_next) = iter_phi?;
        let V::Inst(iter_next_i) = iter_next else {
            return None;
        };
        let V::Inst(bc_i) = br_cond else {
            return None;
        };
        let min_cap = if is_pixel { 32 } else { 64 };

        let mut accs = Vec::with_capacity(acc_candidates.len());
        let active_phi_out = if let Some((act_phi, init_active, next_active)) = active_phi {
            // Form B: verify terminator condition is `next_active && (iter_next < cap)` (or negated).
            let term_ok = if branch_on_continue {
                match self.insts[bc_i as usize].op {
                    Op::Bin(Bin::And, a, b) => {
                        (a == next_active
                            && self
                                .is_watchdog_cmp_min(b, iter_next, true, min_cap)
                                .is_some())
                            || (b == next_active
                                && self
                                    .is_watchdog_cmp_min(a, iter_next, true, min_cap)
                                    .is_some())
                    }
                    _ => false,
                }
            } else {
                match self.insts[bc_i as usize].op {
                    Op::Bin(Bin::Or, a, b) => {
                        let is_not_active = |x: V| match x {
                            V::Inst(xi) => matches!(
                                self.insts[xi as usize].op,
                                Op::Bin(Bin::Xor, p, q)
                                    if (p == next_active && self.int_value(q).is_some_and(|k| k != 0))
                                        || (q == next_active && self.int_value(p).is_some_and(|k| k != 0))
                            ),
                            _ => false,
                        };
                        (is_not_active(a)
                            && self
                                .is_watchdog_cmp_min(b, iter_next, false, min_cap)
                                .is_some())
                            || (is_not_active(b)
                                && self
                                    .is_watchdog_cmp_min(a, iter_next, false, min_cap)
                                    .is_some())
                    }
                    _ => false,
                }
            };
            if !term_ok {
                return None;
            }

            // Bare `guard == match_v` (without `active_v & match_v`) is ONLY sound when `init_active`
            // is constant true in a 1D standalone waterfall (never in 2D or dynamic-init 1D).
            let allow_bare_match =
                !is_nested_2d && self.int_value(init_active).is_some_and(|x| x != 0);
            let active_v = V::Inst(act_phi);
            for (pi, init_v, next_v) in acc_candidates {
                let V::Inst(ni) = next_v else {
                    return None;
                };
                let Op::Select(guard, _new_val, old_val) = self.insts[ni as usize].op else {
                    return None;
                };
                if old_val != V::Inst(pi) {
                    return None;
                }
                if !self.is_and_of(guard, active_v, match_v)
                    && !(allow_bare_match && guard == match_v)
                {
                    return None;
                }
                accs.push((pi, init_v, ni));
            }
            Some((act_phi, init_active))
        } else {
            // Form A (1D per-lane exit: `CondBr(or(match_v, iter_next >= cap), exit, bb)` or negated).
            if !allow_form_a_1d || is_nested_2d {
                return None;
            }
            let (wd_i, nm_i) = if !branch_on_continue {
                match self.insts[bc_i as usize].op {
                    Op::Bin(Bin::Or, a, b) => {
                        if a == match_v
                            && let Some(w) = self.is_watchdog_cmp_min(b, iter_next, false, min_cap)
                        {
                            (w, None)
                        } else if b == match_v
                            && let Some(w) = self.is_watchdog_cmp_min(a, iter_next, false, min_cap)
                        {
                            (w, None)
                        } else {
                            return None;
                        }
                    }
                    _ => return None,
                }
            } else {
                let match_not = |x: V| -> Option<u32> {
                    let V::Inst(xi) = x else { return None };
                    match self.insts[xi as usize].op {
                        Op::Bin(Bin::Xor, p, q)
                            if (p == match_v && self.int_value(q).is_some_and(|k| k != 0))
                                || (q == match_v && self.int_value(p).is_some_and(|k| k != 0)) =>
                        {
                            Some(xi)
                        }
                        _ => None,
                    }
                };
                match self.insts[bc_i as usize].op {
                    Op::Bin(Bin::And, a, b) => {
                        if let Some(nm) = match_not(a)
                            && let Some(w) = self.is_watchdog_cmp_min(b, iter_next, true, min_cap)
                        {
                            (w, Some(nm))
                        } else if let Some(nm) = match_not(b)
                            && let Some(w) = self.is_watchdog_cmp_min(a, iter_next, true, min_cap)
                        {
                            (w, Some(nm))
                        } else {
                            return None;
                        }
                    }
                    _ => return None,
                }
            };

            if !self.verify_form_a_ctrl_isolated(bb, iter_phi, iter_next_i, wd_i, bc_i, nm_i) {
                return None;
            }
            for (pi, init_v, next_v) in acc_candidates {
                if let V::Inst(ii) = init_v
                    && def_bb[ii as usize] == bb
                {
                    return None;
                }
                let V::Inst(ni) = next_v else {
                    return None;
                };
                let Op::Select(guard, _new_val, old_val) = self.insts[ni as usize].op else {
                    return None;
                };
                if old_val != V::Inst(pi) || guard != match_v {
                    return None;
                }
                accs.push((pi, init_v, ni));
            }
            None
        };

        // Strict body safety audit: Pure/Reads only (plus matched `wrlf` & pixel `isHelperLane`),
        // validate any pixel `sample.f32`, forbid `sampleBias`/`sampleCmp`/`sample.f16`/`deriv`/`quad`/`wave`/writes.
        let effects = self.effects();
        let mut samples = Vec::new();
        for &i in &self.blocks[bb].body {
            if i == var.wrlf_inst {
                continue;
            }
            match &self.insts[i as usize].op {
                Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => return None,
                Op::Call(f, args) => {
                    let name = self.funcs[*f as usize].name.as_str();
                    if name == "dx.op.isHelperLane.i1" {
                        if !is_pixel {
                            return None;
                        }
                        continue;
                    }
                    let eff = effects[*f as usize];
                    if !matches!(eff, Effect::Pure | Effect::Reads) {
                        return None;
                    }
                    let opcode = args.first().and_then(|&a| self.int_value(a));
                    if Self::is_forbidden_waterfall_call(name, opcode) {
                        return None;
                    }
                    if name == "dx.op.sample.f32" && opcode == Some(60) {
                        if !is_pixel || args.len() != 11 {
                            return None;
                        }
                        let spatial = self.sample_spatial_dims(args[1])?;
                        // Spatial coords must not be undef, and all non-handle args must be loop-invariant pure.
                        for &c_arg in &args[3..3 + spatial] {
                            if self.is_undef(c_arg) {
                                return None;
                            }
                        }
                        for &c_arg in &args[3..11] {
                            if !self.is_loop_invariant_pure(c_arg, loop_bbs, def_bb, &effects, 8) {
                                return None;
                            }
                        }
                        samples.push((i, spatial));
                    }
                }
                _ => {}
            }
        }

        Some(InnerMatch {
            bb,
            pre,
            exit,
            var,
            iter_phi,
            active_phi: active_phi_out,
            accs,
            samples,
        })
    }

    fn verify_only_allowed_escapes(&self, loop_bbs: &HashSet<usize>, allowed: &HashSet<u32>) -> bool {
        let mut def_in_loop = HashSet::new();
        for &b in loop_bbs {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                def_in_loop.insert(i);
            }
        }
        for (b, blk) in self.blocks.iter().enumerate() {
            if loop_bbs.contains(&b) {
                continue;
            }
            for &i in blk.phis.iter().chain(&blk.body) {
                let mut bad = false;
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(oi) = v
                        && def_in_loop.contains(&oi)
                        && !allowed.contains(&oi)
                    {
                        bad = true;
                    }
                });
                if bad {
                    return false;
                }
            }
            if let Some(Term::CondBr(V::Inst(ci), ..)) = self.term(b)
                && def_in_loop.contains(&ci)
                && !allowed.contains(&ci)
            {
                return false;
            }
        }
        true
    }

    fn match_2d_waterfall(
        &self,
        outer: usize,
        preds: &[Vec<usize>],
        is_pixel: bool,
    ) -> Option<Outer2DMatch> {
        if outer == 0 || preds[outer].len() != 2 {
            return None;
        }
        let Some(Term::Br(inner_bb)) = self.term(outer) else {
            return None;
        };
        if inner_bb == 0 || inner_bb == outer {
            return None;
        }
        let def_bb = self.def_blocks();
        // Identify `latch` as the predecessor of `outer` reached from `inner_bb`.
        let Some(Term::CondBr(_, it, if_)) = self.term(inner_bb) else {
            return None;
        };
        let latch = if it == inner_bb {
            if_
        } else if if_ == inner_bb {
            it
        } else {
            return None;
        };
        if latch == 0 || latch == outer || latch == inner_bb || preds[latch].as_slice() != [inner_bb]
        {
            return None;
        }
        if !self.blocks[latch].phis.is_empty() {
            return None;
        }
        let pre = if preds[outer][0] == latch {
            preds[outer][1]
        } else if preds[outer][1] == latch {
            preds[outer][0]
        } else {
            return None;
        };
        if pre == outer || pre == inner_bb || pre == latch {
            return None;
        }

        let Some(Term::CondBr(l_cond, lt, lf)) = self.term(latch) else {
            return None;
        };
        let (exit, latch_on_done) = if lf == outer && lt != outer {
            (lt, true)
        } else if lt == outer && lf != outer {
            (lf, false)
        } else {
            return None;
        };
        if exit == inner_bb || exit == latch {
            return None;
        }

        let loop_bbs: HashSet<usize> = [outer, inner_bb, latch].into_iter().collect();

        // Outer body must be strictly Pure (plus matched `wrlf_out` and pixel `isHelperLane`).
        let var = self.find_waterfall_var(outer, &loop_bbs, &def_bb, is_pixel)?;
        let effects = self.effects();
        for &i in &self.blocks[outer].body {
            if i == var.wrlf_inst {
                continue;
            }
            match &self.insts[i as usize].op {
                Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) | Op::Load(..) => return None,
                Op::Call(f, args) => {
                    let name = self.funcs[*f as usize].name.as_str();
                    if name == "dx.op.isHelperLane.i1" {
                        if !is_pixel {
                            return None;
                        }
                        continue;
                    }
                    let opcode = args.first().and_then(|&a| self.int_value(a));
                    if effects[*f as usize] != Effect::Pure
                        || Self::is_forbidden_waterfall_call(name, opcode)
                    {
                        return None;
                    }
                }
                _ => {}
            }
        }
        // Latch body must be strictly Pure (counter increment + exit check only).
        for &i in &self.blocks[latch].body {
            match &self.insts[i as usize].op {
                Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) | Op::Load(..) => return None,
                Op::Call(f, args) => {
                    let name = self.funcs[*f as usize].name.as_str();
                    let opcode = args.first().and_then(|&a| self.int_value(a));
                    if effects[*f as usize] != Effect::Pure
                        || Self::is_forbidden_waterfall_call(name, opcode)
                    {
                        return None;
                    }
                }
                _ => {}
            }
        }

        let inner = self.match_inner_block(
            inner_bb, outer, &loop_bbs, preds, &def_bb, true, is_pixel, false,
        )?;
        if inner.exit != latch {
            return None;
        }
        let Some((_, inner_init_active)) = inner.active_phi else {
            return None;
        };

        // Classify `outer` phis: optional iter, optional active_out, and outer accumulators.
        let match_out_v = V::Inst(var.match_inst);
        let mut iter_phi: Option<(u32, V)> = None;
        let mut active_phi: Option<(u32, V, V)> = None;
        let mut outer_accs: Vec<(u32, V, V)> = Vec::new();
        for &pi in &self.blocks[outer].phis {
            let (from_pre, from_latch) = self.phi_pair(pi, pre, latch)?;
            let ty = &self.types[self.insts[pi as usize].ty.0 as usize];
            if *ty == TypeDef::Int(32)
                && self.int_value(from_pre) == Some(0)
                && self.is_iter_inc(from_latch, pi)
                && iter_phi.is_none()
            {
                iter_phi = Some((pi, from_latch));
            } else if *ty == TypeDef::Int(1)
                && self.is_active_clear(from_latch, V::Inst(pi), match_out_v)
                && active_phi.is_none()
            {
                active_phi = Some((pi, from_pre, from_latch));
            } else {
                outer_accs.push((pi, from_pre, from_latch));
            }
        }

        // Verify latch exit condition matches Form A (`match_out || iter >= cap`)
        // or Form B (`next_active_out && iter < cap`).
        let latch_ok = if let Some((_, iter_next)) = iter_phi {
            if latch_on_done {
                if let V::Inst(ci) = l_cond
                    && let Op::Bin(Bin::Or, a, b) = self.insts[ci as usize].op
                {
                    (a == match_out_v && self.is_watchdog_cmp(b, iter_next, false))
                        || (b == match_out_v && self.is_watchdog_cmp(a, iter_next, false))
                } else {
                    false
                }
            } else if let Some((_, _, next_act_out)) = active_phi {
                if let V::Inst(ci) = l_cond
                    && let Op::Bin(Bin::And, a, b) = self.insts[ci as usize].op
                {
                    (a == next_act_out && self.is_watchdog_cmp(b, iter_next, true))
                        || (b == next_act_out && self.is_watchdog_cmp(a, iter_next, true))
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            latch_on_done && l_cond == match_out_v
        };
        if !latch_ok {
            return None;
        }

        // Verify inner's `init_active` matches `match_out` (Form A) or `active_out & match_out` (Form B).
        let init_ok = if let Some((act_p, init_act_out, _)) = active_phi {
            self.is_and_of(inner_init_active, V::Inst(act_p), match_out_v)
                || (self.int_value(init_act_out).is_some_and(|x| x != 0)
                    && inner_init_active == match_out_v)
        } else {
            inner_init_active == match_out_v
        };
        if !init_ok {
            return None;
        }

        // Verify every outer accumulator phi pairs with an inner accumulator returning the same `acc_next`,
        // and every inner accumulator's initial value is either an outer accumulator phi or loop-invariant.
        let outer_acc_set: HashSet<V> = outer_accs.iter().map(|&(pi, _, _)| V::Inst(pi)).collect();
        for &(_, init_v, _) in &inner.accs {
            if !outer_acc_set.contains(&init_v) {
                if let V::Inst(ii) = init_v
                    && loop_bbs.contains(&def_bb[ii as usize])
                {
                    return None;
                }
            }
        }
        let inner_by_init: HashMap<V, u32> = inner
            .accs
            .iter()
            .map(|&(_, init_v, acc_next)| (init_v, acc_next))
            .collect();
        let mut clean_outer_accs = Vec::with_capacity(outer_accs.len());
        for (pi, init_pre, back_latch) in outer_accs {
            let expected_next = *inner_by_init.get(&V::Inst(pi))?;
            if back_latch != V::Inst(expected_next) {
                return None;
            }
            clean_outer_accs.push((pi, init_pre));
        }

        // Only inner accumulator updates (`acc_next`) may escape outside `{outer, inner, latch}`.
        let allowed_escapes: HashSet<u32> = inner.accs.iter().map(|&(_, _, ni)| ni).collect();
        if !self.verify_only_allowed_escapes(&loop_bbs, &allowed_escapes) {
            return None;
        }

        Some(Outer2DMatch {
            outer,
            pre,
            latch,
            exit,
            var,
            iter_phi: iter_phi.map(|(p, _)| p),
            active_phi: active_phi.map(|(p, init, _)| (p, init)),
            outer_accs: clean_outer_accs,
            inner,
        })
    }

    fn match_1d_waterfall(
        &self,
        bb: usize,
        preds: &[Vec<usize>],
        is_pixel: bool,
        allow_form_a_1d: bool,
    ) -> Option<InnerMatch> {
        if bb == 0 || preds[bb].len() != 2 {
            return None;
        }
        let pre = if preds[bb][0] == bb {
            preds[bb][1]
        } else if preds[bb][1] == bb {
            preds[bb][0]
        } else {
            return None;
        };
        if pre == bb {
            return None;
        }
        let loop_bbs: HashSet<usize> = [bb].into_iter().collect();
        let def_bb = self.def_blocks();
        let inner = self.match_inner_block(
            bb,
            pre,
            &loop_bbs,
            preds,
            &def_bb,
            false,
            is_pixel,
            allow_form_a_1d,
        )?;
        // In Form B (`active_phi.is_some()`), only masked accumulator updates (`acc_next`)
        // may escape `bb`. In Form A (`active_phi.is_none()`), every lane exits `bb` on the
        // exact iteration where `match_v == true`, and `verify_form_a_ctrl_isolated` proved
        // the `iter_phi` control chain has zero computational uses, so direct pure/read-only
        // SSA values defined in `bb` (e.g. bindless `getDimensions` extracts) also match 0-ULP.
        if inner.active_phi.is_some() {
            let allowed_escapes: HashSet<u32> = inner.accs.iter().map(|&(_, _, ni)| ni).collect();
            if !self.verify_only_allowed_escapes(&loop_bbs, &allowed_escapes) {
                return None;
            }
        } else {
            // Ensure no raw `acc_phi` escapes directly outside `bb` without passing through `bb`'s body.
            let acc_phis: HashSet<u32> = inner.accs.iter().map(|&(pi, _, _)| pi).collect();
            if !acc_phis.is_empty() {
                for (b, blk) in self.blocks.iter().enumerate() {
                    if b == bb {
                        continue;
                    }
                    for &i in blk.phis.iter().chain(&blk.body) {
                        let mut bad = false;
                        for_each_operand(&self.insts[i as usize].op, |v| {
                            if let V::Inst(oi) = v
                                && acc_phis.contains(&oi)
                            {
                                bad = true;
                            }
                        });
                        if bad {
                            return None;
                        }
                    }
                    if let Some(Term::CondBr(V::Inst(ci), ..)) = self.term(b)
                        && acc_phis.contains(&ci)
                    {
                        return None;
                    }
                }
            }
        }
        Some(inner)
    }

    fn upgrade_nonuniform_handles(&mut self, bbs: &[usize]) {
        let yes = self.bool(true);
        for &b in bbs {
            let body = self.blocks[b].body.clone();
            for i in body {
                if self.is_dx_call(i, "dx.op.createHandleFromHeap", 218)
                    && let Op::Call(_, args) = &mut self.insts[i as usize].op
                    && args.len() >= 4
                    && !matches!(args[1], V::Const(_))
                {
                    args[3] = yes;
                }
            }
        }
    }

    /// Rewrites `dx.op.sample.f32` (`60`) instructions in `bb` to pre-sample
    /// `DerivCoarseX`/`DerivCoarseY` (`83`/`84`) + `dx.op.sampleGrad.f32` (`63`).
    fn rewrite_samples_to_grad(&mut self, bb: usize, samples: &[(u32, usize)]) {
        if samples.is_empty() {
            return;
        }
        let i32t = self.int(32);
        let f32t = self.float();
        let fu = self.undef(f32t);
        let op83 = self.i32(83);
        let op84 = self.i32(84);
        let op63 = self.i32(63);
        let unary_ty = self.func_ty(f32t, vec![i32t, f32t]);
        let _ = self.ptr(unary_ty);
        let V::Func(unary_fn) = self.function("dx.op.unary.f32", unary_ty, Some(Attr::ReadNone), false)
        else {
            unreachable!()
        };

        let sample_map: HashMap<u32, usize> = samples.iter().copied().collect();
        let old_body = std::mem::take(&mut self.blocks[bb].body);
        let mut new_body = Vec::with_capacity(old_body.len() + samples.len() * 6);

        for i in old_body {
            let Some(&spatial) = sample_map.get(&i) else {
                new_body.push(i);
                continue;
            };
            let ret_ty = self.insts[i as usize].ty;
            let Op::Call(_, args) = self.insts[i as usize].op.clone() else {
                new_body.push(i);
                continue;
            };
            let handle_ty = self.type_of(args[1]);
            let sg_ty = self.func_ty(
                ret_ty,
                vec![
                    i32t, handle_ty, handle_ty, f32t, f32t, f32t, f32t, i32t, i32t, i32t, f32t,
                    f32t, f32t, f32t, f32t, f32t, f32t,
                ],
            );
            let _ = self.ptr(sg_ty);
            let V::Func(sg_fn) =
                self.function("dx.op.sampleGrad.f32", sg_ty, Some(Attr::ReadOnly), false)
            else {
                unreachable!()
            };

            let mut ddx = [fu; 3];
            let mut ddy = [fu; 3];
            for k in 0..spatial {
                let c_k = args[3 + k];
                let dx_i = self.insts.len() as u32;
                self.insts.push(super::super::Inst {
                    ty: f32t,
                    op: Op::Call(unary_fn, vec![op83, c_k]),
                });
                new_body.push(dx_i);
                ddx[k] = V::Inst(dx_i);

                let dy_i = self.insts.len() as u32;
                self.insts.push(super::super::Inst {
                    ty: f32t,
                    op: Op::Call(unary_fn, vec![op84, c_k]),
                });
                new_body.push(dy_i);
                ddy[k] = V::Inst(dy_i);
            }

            let sg_args = vec![
                op63, args[1], args[2], args[3], args[4], args[5], args[6], args[7], args[8],
                args[9], ddx[0], ddx[1], ddx[2], ddy[0], ddy[1], ddy[2], args[10],
            ];
            self.insts[i as usize].op = Op::Call(sg_fn, sg_args);
            new_body.push(i);
        }
        self.blocks[bb].body = new_body;
    }

    fn apply_replacements(&mut self, repl: &[Option<V>]) {
        for inst in &mut self.insts {
            map_operands(&mut inst.op, |v| resolve(repl, v));
        }
        for blk in &mut self.blocks {
            if let Some(Term::CondBr(c, t, f)) = blk.term {
                blk.term = Some(Term::CondBr(resolve(repl, c), t, f));
            }
        }
    }

    fn apply_2d_waterfall(&mut self, m: Outer2DMatch) {
        let zero = self.i32(0);
        let yes = self.bool(true);
        let mut repl = vec![None; self.insts.len()];

        // Outer replacements.
        if let Some(ip) = m.iter_phi {
            repl[ip as usize] = Some(zero);
        }
        let outer_act = if let Some((ap, init)) = m.active_phi {
            repl[ap as usize] = Some(init);
            init
        } else {
            yes
        };
        for &(op, init_pre) in &m.outer_accs {
            repl[op as usize] = Some(init_pre);
        }
        if let V::Inst(fi) = m.var.first_val {
            repl[fi as usize] = Some(m.var.own_val);
        }
        repl[m.var.wrlf_inst as usize] = Some(m.var.own_val);
        repl[m.var.match_inst as usize] = Some(yes);

        // Inner replacements.
        repl[m.inner.iter_phi as usize] = Some(zero);
        if let Some((ap, _)) = m.inner.active_phi {
            repl[ap as usize] = Some(outer_act);
        }
        for &(ip, init_from_outer, _) in &m.inner.accs {
            repl[ip as usize] = Some(resolve(&repl, init_from_outer));
        }
        if let V::Inst(fi) = m.inner.var.first_val {
            repl[fi as usize] = Some(m.inner.var.own_val);
        }
        repl[m.inner.var.wrlf_inst as usize] = Some(m.inner.var.own_val);
        repl[m.inner.var.match_inst as usize] = Some(yes);

        self.apply_replacements(&repl);
        self.blocks[m.outer].phis.clear();
        self.blocks[m.inner.bb].phis.clear();
        self.upgrade_nonuniform_handles(&[m.outer, m.inner.bb]);
        self.rewrite_samples_to_grad(m.inner.bb, &m.inner.samples);
        self.blocks[m.inner.bb].term = Some(Term::Br(m.latch));
        self.blocks[m.latch].term = Some(Term::Br(m.exit));
        let _ = m.pre;
    }

    fn apply_1d_waterfall(&mut self, m: InnerMatch) {
        let zero = self.i32(0);
        let yes = self.bool(true);
        let mut repl = vec![None; self.insts.len()];

        repl[m.iter_phi as usize] = Some(zero);
        if let Some((ap, init_active)) = m.active_phi {
            repl[ap as usize] = Some(init_active);
        }
        for &(ip, init_pre, _) in &m.accs {
            repl[ip as usize] = Some(init_pre);
        }
        if let V::Inst(fi) = m.var.first_val {
            repl[fi as usize] = Some(m.var.own_val);
        }
        repl[m.var.wrlf_inst as usize] = Some(m.var.own_val);
        repl[m.var.match_inst as usize] = Some(yes);

        self.apply_replacements(&repl);
        self.blocks[m.bb].phis.clear();
        self.upgrade_nonuniform_handles(&[m.bb]);
        self.rewrite_samples_to_grad(m.bb, &m.samples);
        self.blocks[m.bb].term = Some(Term::Br(m.exit));
        let _ = m.pre;
    }

    fn match_eq_i32_const(&self, cond: V, repl: &[Option<V>]) -> Option<(V, u32)> {
        let V::Inst(ci) = resolve(repl, cond) else {
            return None;
        };
        let Op::Cmp(pred::EQ, raw_a, raw_b) = self.insts[ci as usize].op else {
            return None;
        };
        let a = resolve(repl, raw_a);
        let b = resolve(repl, raw_b);
        if self.types[self.type_of(a).0 as usize] != TypeDef::Int(32) {
            return None;
        }
        match (self.int_value(a), self.int_value(b)) {
            (None, Some(c)) => Some((a, c as u32)),
            (Some(c), None) => Some((b, c as u32)),
            _ => None,
        }
    }

    /// Folds provably impossible `i32` `pred::EQ | pred::NE` comparisons via
    /// `u32_bounds_with_threads` (`k > ub || (kz & k) != 0`), then prunes
    /// redundant seed-identity `select(idx == k, seed, prev)` arms on distinct-key
    /// `icmp eq` chains rooted at `seed` (such as RDNA2 `v_movrels_b32` ladders).
    fn fold_eq_ne_bounds_and_prune_mux(&mut self, threads: Option<[u32; 3]>) -> usize {
        if self.blocks.is_empty() {
            return 0;
        }
        let reached = self.reached();
        let t_val = self.bool(true);
        let f_val = self.bool(false);
        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut folded_eq = 0usize;

        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in &blk.body {
                let Op::Cmp(p @ (pred::EQ | pred::NE), a, b_op) = self.insts[idx as usize].op
                else {
                    continue;
                };
                if self.types[self.type_of(a).0 as usize] != TypeDef::Int(32) {
                    continue;
                }
                let var_k = match (self.int_value(a), self.int_value(b_op)) {
                    (None, Some(c)) => Some((a, c as u32)),
                    (Some(c), None) => Some((b_op, c as u32)),
                    _ => None,
                };
                let Some((var_v, k)) = var_k else {
                    continue;
                };
                let (ub, kz, _) = self.u32_bounds_with_threads(var_v, threads);
                if k > ub || (kz & k) != 0 {
                    repl[idx as usize] = Some(if p == pred::EQ { f_val } else { t_val });
                    folded_eq += 1;
                }
            }
        }
        if folded_eq > 0 {
            self.apply_replacements(&repl);
            self.optimise(FOLD | DEAD);
        }

        // Seed-identity distinct-key `icmp eq` select-chain pruning in dominator preorder.
        let tree = self.dominator_tree();
        let mut mux_repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut chains: HashMap<u32, Option<EqMuxChain>> = HashMap::new();
        let mut mux_pruned = 0usize;

        for &b in &tree.order {
            for &si in &self.blocks[b].body {
                let Op::Select(cond, t_raw, f_raw) = self.insts[si as usize].op else {
                    continue;
                };
                let t_v = resolve(&mux_repl, t_raw);
                let f_v = resolve(&mux_repl, f_raw);
                if t_v == f_v {
                    mux_repl[si as usize] = Some(f_v);
                    mux_pruned += 1;
                    continue;
                }
                let Some((idx_v, k)) = self.match_eq_i32_const(cond, &mux_repl) else {
                    continue;
                };
                if let V::Inst(prev_i) = f_v
                    && let Some(prev_opt) = chains.get(&prev_i)
                {
                    let Some(prev) = prev_opt else {
                        // Overflowed chain: poison downstream links so they never restart as fresh seeds.
                        chains.insert(si, None);
                        continue;
                    };
                    if prev.idx_v == idx_v {
                        if !prev.keys.contains(&k) && t_v == prev.seed {
                            mux_repl[si as usize] = Some(f_v);
                            mux_pruned += 1;
                        } else if prev.keys.len() >= 512 {
                            chains.insert(si, None);
                        } else {
                            let mut keys = prev.keys.clone();
                            if !keys.contains(&k) {
                                keys.push(k);
                            }
                            chains.insert(
                                si,
                                Some(EqMuxChain {
                                    idx_v,
                                    seed: prev.seed,
                                    keys,
                                }),
                            );
                        }
                        continue;
                    }
                }
                chains.insert(
                    si,
                    Some(EqMuxChain {
                        idx_v,
                        seed: f_v,
                        keys: vec![k],
                    }),
                );
            }
        }
        if mux_pruned > 0 {
            self.apply_replacements(&mux_repl);
            self.optimise(FOLD | DEAD);
        }

        folded_eq + mux_pruned
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::bitcode::Cast;
    use crate::emit::shader::Shader;

    fn build_2d_ps_waterfall(with_side_effect: bool) -> Shader {
        let mut s = Shader::new(true);
        let i32t = s.t.i32;
        let f32t = s.t.f32;
        let i1t = s.t.i1;
        let fu = s.m.undef(f32t);
        let iu = s.m.undef(i32t);
        let zero = s.m.i32(0);
        let one = s.m.i32(1);
        let four = s.m.i32(4);
        let five = s.m.i32(5);
        let cap = s.m.i32(16384);
        let b8_0 = s.m.i8(0);
        let b8_1 = s.m.i8(1);
        let b_false = s.m.bool(false);
        let b0 = s.entry;
        let b_out = s.m.new_block();
        let b_in = s.m.new_block();
        let b_latch = s.m.new_block();
        let b_exit = s.m.new_block();

        let own_samp = s.op(b0, "loadInput.i32", Attr::ReadNone, i32t, 4, &[zero, zero, b8_0, iu]);
        let own_tex = s.op(b0, "loadInput.i32", Attr::ReadNone, i32t, 4, &[zero, zero, b8_1, iu]);
        let u_coord = s.op(b0, "loadInput.f32", Attr::ReadNone, f32t, 4, &[one, zero, b8_0, iu]);
        let v_coord = s.op(b0, "loadInput.f32", Attr::ReadNone, f32t, 4, &[one, zero, b8_1, iu]);
        s.m.terminate(b0, Term::Br(b_out));

        // Outer waterfall header (sampler).
        let iter_out = s.m.phi(b_out, i32t);
        let acc_out = s.m.phi(b_out, i32t);
        let wrlf_out = s.op(b_out, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[own_samp]);
        let hlp_out = s.op(b_out, "isHelperLane.i1", Attr::ReadOnly, i1t, 221, &[]);
        let first_out = s.m.select(b_out, hlp_out, own_samp, wrlf_out);
        let match_out = s.m.cmp(b_out, pred::EQ, first_out, own_samp);
        s.m.terminate(b_out, Term::Br(b_in));

        // Inner waterfall loop (texture).
        let iter_in = s.m.phi(b_in, i32t);
        let acc_in = s.m.phi(b_in, i32t);
        let act_in = s.m.phi(b_in, i1t);
        let wrlf_in = s.op(b_in, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[own_tex]);
        let hlp_in = s.op(b_in, "isHelperLane.i1", Attr::ReadOnly, i1t, 221, &[]);
        let first_in = s.m.select(b_in, hlp_in, own_tex, wrlf_in);
        let match_in = s.m.cmp(b_in, pred::EQ, first_in, own_tex);
        let tex_idx = s.m.bin(b_in, Bin::LShr, first_in, five);
        let h_tex = s.heap_handle(b_in, tex_idx, false, false, (2, 0));
        let both = s.m.bin(b_in, Bin::And, act_in, match_in);
        let samp_idx = s.m.bin(b_in, Bin::LShr, first_out, four);
        let h_samp = s.heap_handle(b_in, samp_idx, true, false, (14, 0));
        if with_side_effect {
            let uav = s.root_uav_handle(0, false);
            let _ = s.op(
                b_in,
                "rawBufferStore.f32",
                Attr::NoUnwind,
                s.t.void,
                140,
                &[uav, zero, iu, u_coord, fu, fu, fu, b8_1, four],
            );
        }
        let sampled = s.op(
            b_in,
            "sample.f32",
            Attr::ReadOnly,
            s.t.res_ret,
            60,
            &[h_tex, h_samp, u_coord, v_coord, fu, fu, zero, zero, iu, fu],
        );
        let ch0 = s.m.extract(b_in, sampled, 0);
        let ch0_i = s.m.cast(b_in, Cast::Bitcast, ch0, i32t);
        let acc_next = s.m.select(b_in, both, ch0_i, acc_in);
        let clr = s.m.select(b_in, match_in, b_false, act_in);
        let act_next = s.m.select(b_in, act_in, clr, act_in);
        let iter_in_next = s.m.bin(b_in, Bin::Add, iter_in, one);
        let in_lt = s.m.cmp(b_in, pred::IULT, iter_in_next, cap);
        let cont_in = s.m.bin(b_in, Bin::And, act_next, in_lt);
        s.m.terminate(b_in, Term::CondBr(cont_in, b_in, b_latch));

        s.m.set_phi(iter_in, vec![(zero, b_out), (iter_in_next, b_in)]);
        s.m.set_phi(acc_in, vec![(acc_out, b_out), (acc_next, b_in)]);
        s.m.set_phi(act_in, vec![(match_out, b_out), (act_next, b_in)]);

        // Outer latch.
        let iter_out_next = s.m.bin(b_latch, Bin::Add, iter_out, one);
        let out_ge = s.m.cmp(b_latch, pred::IUGE, iter_out_next, cap);
        let done_out = s.m.bin(b_latch, Bin::Or, match_out, out_ge);
        s.m.terminate(b_latch, Term::CondBr(done_out, b_exit, b_out));

        s.m.set_phi(iter_out, vec![(zero, b0), (iter_out_next, b_latch)]);
        s.m.set_phi(acc_out, vec![(zero, b0), (acc_next, b_latch)]);

        let out_f = s.m.cast(b_exit, Cast::Bitcast, acc_next, f32t);
        let _ = s.op(b_exit, "storeOutput.f32", Attr::NoUnwind, s.t.void, 5, &[zero, zero, b8_0, out_f]);
        s.m.terminate(b_exit, Term::Ret);
        s
    }

    #[test]
    fn collapses_nested_2d_ps_waterfall_with_sample_to_sample_grad() {
        let mut s = build_2d_ps_waterfall(false);
        assert_eq!(s.m.written_calls("dx.op.waveReadLaneFirst.i32"), 2);
        assert_eq!(s.m.written_calls("dx.op.sample.f32"), 1);

        let n = s.m.ps_waterfall_opt();
        assert_eq!(n, 1, "2D nested PS waterfall should collapse");
        assert_eq!(s.m.written_calls("dx.op.waveReadLaneFirst.i32"), 0);
        assert_eq!(s.m.written_calls("dx.op.sample.f32"), 0);
        assert_eq!(s.m.written_calls("dx.op.sampleGrad.f32"), 1);
        assert_eq!(s.m.written_calls("dx.op.unary.f32"), 4, "2D ddx/ddy coarse derivs");
        assert_eq!(s.m.written_shape().2, 0, "no loop branches left");
        // Both heap handles must now have `nonUniform = true` (-1 as i1).
        let nonu = s.m.int_call_args("dx.op.createHandleFromHeap", 3);
        assert_eq!(nonu, vec![Some(-1), Some(-1)]);
        let _ = s.finish();
    }

    #[test]
    fn rejects_ps_waterfall_with_side_effect() {
        let mut s = build_2d_ps_waterfall(true);
        let n = s.m.ps_waterfall_opt();
        assert_eq!(n, 0, "waterfall with store must be rejected");
        assert_eq!(s.m.written_calls("dx.op.waveReadLaneFirst.i32"), 2);
        assert_eq!(s.m.written_calls("dx.op.sample.f32"), 1);
        let _ = s.finish();
    }

    #[test]
    fn collapses_1d_ps_explicit_lod_waterfall_directly() {
        let mut s = Shader::new(true);
        let i32t = s.t.i32;
        let f32t = s.t.f32;
        let i1t = s.t.i1;
        let fu = s.m.undef(f32t);
        let iu = s.m.undef(i32t);
        let zero = s.m.i32(0);
        let one = s.m.i32(1);
        let cap = s.m.i32(16384);
        let b8_0 = s.m.i8(0);
        let b8_1 = s.m.i8(1);
        let f0 = s.m.f32(0);
        let b_false = s.m.bool(false);
        let b_true = s.m.bool(true);
        let b0 = s.entry;
        let b_in = s.m.new_block();
        let b_exit = s.m.new_block();

        let own_tex = s.op(b0, "loadInput.i32", Attr::ReadNone, i32t, 4, &[zero, zero, b8_0, iu]);
        let u_coord = s.op(b0, "loadInput.f32", Attr::ReadNone, f32t, 4, &[one, zero, b8_0, iu]);
        let v_coord = s.op(b0, "loadInput.f32", Attr::ReadNone, f32t, 4, &[one, zero, b8_1, iu]);
        let h_samp = s.heap_handle(b0, zero, true, false, (14, 0));
        s.m.terminate(b0, Term::Br(b_in));

        let iter = s.m.phi(b_in, i32t);
        let acc = s.m.phi(b_in, i32t);
        let act = s.m.phi(b_in, i1t);
        let wrlf = s.op(b_in, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[own_tex]);
        let hlp = s.op(b_in, "isHelperLane.i1", Attr::ReadOnly, i1t, 221, &[]);
        let first = s.m.select(b_in, hlp, own_tex, wrlf);
        let m_in = s.m.cmp(b_in, pred::EQ, first, own_tex);
        let h_tex = s.heap_handle(b_in, first, false, false, (2, 0));
        let sl = s.op(
            b_in,
            "sampleLevel.f32",
            Attr::ReadOnly,
            s.t.res_ret,
            62,
            &[h_tex, h_samp, u_coord, v_coord, fu, fu, zero, zero, iu, f0],
        );
        let ex0 = s.m.extract(b_in, sl, 0);
        let ch0 = s.m.cast(b_in, Cast::Bitcast, ex0, i32t);
        let guard = s.m.bin(b_in, Bin::And, act, m_in);
        let acc_next = s.m.select(b_in, guard, ch0, acc);
        let act_next = s.m.select(b_in, m_in, b_false, act);
        let iter_next = s.m.bin(b_in, Bin::Add, iter, one);
        let lt = s.m.cmp(b_in, pred::IULT, iter_next, cap);
        let cont = s.m.bin(b_in, Bin::And, act_next, lt);
        s.m.terminate(b_in, Term::CondBr(cont, b_in, b_exit));

        s.m.set_phi(iter, vec![(zero, b0), (iter_next, b_in)]);
        s.m.set_phi(acc, vec![(zero, b0), (acc_next, b_in)]);
        s.m.set_phi(act, vec![(b_true, b0), (act_next, b_in)]);

        let out_f = s.m.cast(b_exit, Cast::Bitcast, acc_next, f32t);
        let _ = s.op(b_exit, "storeOutput.f32", Attr::NoUnwind, s.t.void, 5, &[zero, zero, b8_0, out_f]);
        s.m.terminate(b_exit, Term::Ret);

        let n = s.m.ps_waterfall_opt();
        assert_eq!(n, 1, "1D explicit-LOD PS waterfall should collapse");
        assert_eq!(s.m.written_calls("dx.op.waveReadLaneFirst.i32"), 0);
        assert_eq!(s.m.written_calls("dx.op.sampleLevel.f32"), 1);
        assert_eq!(s.m.written_calls("dx.op.sampleGrad.f32"), 0);
        assert_eq!(s.m.written_shape().2, 0);
        let _ = s.finish();
    }

    #[test]
    fn rejects_1d_waterfall_with_dynamic_init_active_and_bare_match_guard() {
        let mut s = Shader::new(true);
        let i32t = s.t.i32;
        let f32t = s.t.f32;
        let i1t = s.t.i1;
        let fu = s.m.undef(f32t);
        let iu = s.m.undef(i32t);
        let zero = s.m.i32(0);
        let one = s.m.i32(1);
        let cap = s.m.i32(16384);
        let b8_0 = s.m.i8(0);
        let f0 = s.m.f32(0);
        let b_false = s.m.bool(false);
        let b0 = s.entry;
        let b_in = s.m.new_block();
        let b_exit = s.m.new_block();

        let own_tex = s.op(b0, "loadInput.i32", Attr::ReadNone, i32t, 4, &[zero, zero, b8_0, iu]);
        let dyn_act = s.m.cmp(b0, pred::NE, own_tex, zero);
        let h_samp = s.heap_handle(b0, zero, true, false, (14, 0));
        s.m.terminate(b0, Term::Br(b_in));

        let iter = s.m.phi(b_in, i32t);
        let acc = s.m.phi(b_in, i32t);
        let act = s.m.phi(b_in, i1t);
        let wrlf = s.op(b_in, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[own_tex]);
        let m_in = s.m.cmp(b_in, pred::EQ, wrlf, own_tex);
        let h_tex = s.heap_handle(b_in, wrlf, false, false, (2, 0));
        let sl = s.op(
            b_in,
            "sampleLevel.f32",
            Attr::ReadOnly,
            s.t.res_ret,
            62,
            &[h_tex, h_samp, f0, f0, fu, fu, zero, zero, iu, f0],
        );
        let ex0 = s.m.extract(b_in, sl, 0);
        let ch0 = s.m.cast(b_in, Cast::Bitcast, ex0, i32t);
        // Bare `m_in` guard despite dynamic `dyn_act` -> MUST NOT collapse!
        let acc_next = s.m.select(b_in, m_in, ch0, acc);
        let act_next = s.m.select(b_in, m_in, b_false, act);
        let iter_next = s.m.bin(b_in, Bin::Add, iter, one);
        let lt = s.m.cmp(b_in, pred::IULT, iter_next, cap);
        let cont = s.m.bin(b_in, Bin::And, act_next, lt);
        s.m.terminate(b_in, Term::CondBr(cont, b_in, b_exit));

        s.m.set_phi(iter, vec![(zero, b0), (iter_next, b_in)]);
        s.m.set_phi(acc, vec![(zero, b0), (acc_next, b_in)]);
        s.m.set_phi(act, vec![(dyn_act, b0), (act_next, b_in)]);

        let out_f = s.m.cast(b_exit, Cast::Bitcast, acc_next, f32t);
        let _ = s.op(b_exit, "storeOutput.f32", Attr::NoUnwind, s.t.void, 5, &[zero, zero, b8_0, out_f]);
        s.m.terminate(b_exit, Term::Ret);

        assert_eq!(s.m.ps_waterfall_opt(), 0);
        let _ = s.finish();
    }

    #[test]
    fn rejects_ps_waterfall_with_quad_op() {
        let mut s = build_2d_ps_waterfall(false);
        // Inject a ReadNone `dx.op.quadOp.f32` (opcode 123) inside the inner waterfall block (BB2).
        let f32t = s.t.f32;
        let zero_f = s.m.f32(0);
        let b8_0 = s.m.i8(0);
        let q = s.op(2, "quadOp.f32", Attr::ReadNone, f32t, 123, &[zero_f, b8_0]);
        let _ = q;
        assert_eq!(s.m.ps_waterfall_opt(), 0, "quadOp inside waterfall must be rejected");
        let _ = s.finish();
    }

    #[test]
    fn collapses_compute_form_a_movrels_mux_and_prunes_known_zero_and_seed_arms() {
        let mut s = Shader::new(false);
        s.threads = Some([32, 1, 1]);
        let i32t = s.t.i32;
        let iu = s.m.undef(i32t);
        let zero = s.m.i32(0);
        let one = s.m.i32(1);
        let two = s.m.i32(2);
        let three = s.m.i32(3);
        let four = s.m.i32(4);
        let five = s.m.i32(5);
        let eight = s.m.i32(8);
        let k52 = s.m.i32(52);
        let cap = s.m.i32(16384);
        let b8_1 = s.m.i8(1);

        let b0 = s.entry;
        let b_loop = s.m.new_block();
        let b_exit = s.m.new_block();

        // `own_idx = groupId(0) << 2`: unbounded u32 (`ub > 52`) with bottom 2 bits known zero (`kz = 3`).
        let grp = s.op(b0, "groupId.i32", Attr::ReadNone, i32t, 94, &[zero]);
        let tid = s.op(b0, "threadIdInGroup.i32", Attr::ReadNone, i32t, 95, &[zero]);
        let own_idx = s.m.bin(b0, Bin::Shl, grp, two);
        let val0 = s.m.bin(b0, Bin::Add, tid, one);
        let val4 = s.m.bin(b0, Bin::Add, tid, four);
        let val8 = s.m.bin(b0, Bin::Add, tid, eight);
        // Also verify thread-aware `k > ub` `pred::NE` folding (`tid <= 31`, so `tid != 64` -> `true`).
        let k64 = s.m.i32(64);
        let ne_ub = s.m.cmp(b0, pred::NE, tid, k64);
        let val8_guarded = s.m.select(b0, ne_ub, val8, zero);
        s.m.terminate(b0, Term::Br(b_loop));

        // 1D Form-A RDNA2 `v_movrels_b32` waterfall loop (no `active_phi`, `or(match, iter >= 16384)`).
        let iter = s.m.phi(b_loop, i32t);
        let acc = s.m.phi(b_loop, i32t);
        let wrlf = s.op(b_loop, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[own_idx]);
        let m_eq = s.m.cmp(b_loop, pred::EQ, wrlf, own_idx);

        let mut r = zero;
        for (k_c, arm_v) in [
            (zero, val0),          // live (k=0, k & 3 == 0)
            (one, val4),           // impossible (k=1, kz & 1 != 0)
            (two, val8_guarded),   // impossible (k=2, kz & 2 != 0)
            (three, zero),         // impossible & seed-identity
            (four, val4),          // live (k=4, k & 3 == 0)
            (five, val0),          // impossible (k=5, kz & 1 != 0)
            (eight, val8_guarded), // live (k=8, k & 3 == 0)
            (k52, zero),           // seed-identity (`k=52` is a multiple of 4 <= ub, pruned by EqMuxChain!)
        ] {
            let is_k = s.m.cmp(b_loop, pred::EQ, wrlf, k_c);
            r = s.m.select(b_loop, is_k, arm_v, r);
        }

        let acc_next = s.m.select(b_loop, m_eq, r, acc);
        let iter_next = s.m.bin(b_loop, Bin::Add, iter, one);
        let ge = s.m.cmp(b_loop, pred::IUGE, iter_next, cap);
        let done = s.m.bin(b_loop, Bin::Or, m_eq, ge);
        s.m.terminate(b_loop, Term::CondBr(done, b_exit, b_loop));

        s.m.set_phi(iter, vec![(zero, b0), (iter_next, b_loop)]);
        s.m.set_phi(acc, vec![(zero, b0), (acc_next, b_loop)]);

        let uav = s.root_uav_handle(0, false);
        let _ = s.op(
            b_exit,
            "rawBufferStore.i32",
            Attr::NoUnwind,
            s.t.void,
            140,
            &[uav, zero, iu, acc_next, iu, iu, iu, b8_1, four],
        );
        s.m.terminate(b_exit, Term::Ret);

        // `ps_waterfall_opt` (Form-B only) must NOT match Form-A.
        assert_eq!(s.m.ps_waterfall_opt(), 0);

        let n = s.m.waterfall_opt_v2(false, s.threads);
        assert_eq!(n, 1, "Form-A compute v_movrels waterfall must collapse");
        assert!(super::super::check::ssa(&s.m).is_ok());
        assert_eq!(s.m.written_calls("dx.op.waveReadLaneFirst.i32"), 0);
        // `b0 -> b_loop -> b_exit` must merge into 1 single straight-line block with 0 branches.
        let (bbs, _, cond_brs) = s.m.written_shape();
        assert_eq!(bbs, 1, "collapsed Form-A blocks must merge into entry block");
        assert_eq!(cond_brs, 0);
        assert!(matches!(s.m.term(0), Some(Term::Ret)));

        // Count remaining live `Op::Select` instructions: only `k = 0, 4, 8` (3 selects) may remain!
        let live = s.m.live();
        let live_selects = s.m.blocks[0]
            .body
            .iter()
            .filter(|&&i| live[i as usize] && matches!(s.m.insts[i as usize].op, Op::Select(..)))
            .count();
        assert_eq!(live_selects, 3, "5 impossible/seed-identity arms + ne_ub select must all fold away");
        let _ = s.finish();
    }

    #[test]
    fn collapses_compute_form_a_get_dimensions_with_direct_escape_and_upgrades_nonuniform() {
        let mut s = Shader::new(false);
        s.threads = Some([64, 1, 1]);
        let i32t = s.t.i32;
        let iu = s.m.undef(i32t);
        let zero = s.m.i32(0);
        let one = s.m.i32(1);
        let four = s.m.i32(4);
        let five = s.m.i32(5);
        let mask31 = s.m.i32(31);
        let cap = s.m.i32(16384);
        let b8_1 = s.m.i8(1);
        let dims_ty = s.m.named_struct("dx.types.Dimensions", vec![i32t, i32t, i32t, i32t]);

        let b0 = s.entry;
        let b_loop = s.m.new_block();
        let b_exit = s.m.new_block();

        let tid = s.op(b0, "flattenedThreadIdInGroup.i32", Attr::ReadNone, i32t, 96, &[]);
        let own = s.m.bin(b0, Bin::Shl, tid, five);
        s.m.terminate(b0, Term::Br(b_loop));

        // Direct-escape Form-A bindless `getDimensions` loop (`465394.chain.local:41478-41497`): no `acc_phi`!
        let iter = s.m.phi(b_loop, i32t);
        let wrlf = s.op(b_loop, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[own]);
        let m_eq = s.m.cmp(b_loop, pred::EQ, wrlf, own);
        let slot = s.m.bin(b_loop, Bin::LShr, wrlf, five);
        let h_tex = s.heap_handle(b_loop, slot, false, false, (2, 0));
        let dims = s.op(b_loop, "getDimensions", Attr::ReadOnly, dims_ty, 72, &[h_tex, zero]);
        let mips = s.m.extract(b_loop, dims, 3);
        let iter_next = s.m.bin(b_loop, Bin::Add, iter, one);
        let ge = s.m.cmp(b_loop, pred::IUGE, iter_next, cap);
        let done = s.m.bin(b_loop, Bin::Or, m_eq, ge);
        s.m.terminate(b_loop, Term::CondBr(done, b_exit, b_loop));
        s.m.set_phi(iter, vec![(zero, b0), (iter_next, b_loop)]);

        // `mips` escapes `b_loop` directly without an accumulator phi.
        let masked = s.m.bin(b_exit, Bin::And, mips, mask31);
        let uav = s.root_uav_handle(0, false);
        let _ = s.op(
            b_exit,
            "rawBufferStore.i32",
            Attr::NoUnwind,
            s.t.void,
            140,
            &[uav, zero, iu, masked, iu, iu, iu, b8_1, four],
        );
        s.m.terminate(b_exit, Term::Ret);

        let n = s.m.waterfall_opt_v2(false, s.threads);
        assert_eq!(n, 1);
        assert!(super::super::check::ssa(&s.m).is_ok());
        assert_eq!(s.m.written_calls("dx.op.waveReadLaneFirst.i32"), 0);
        assert_eq!(s.m.written_calls("dx.op.getDimensions"), 1);
        assert_eq!(s.m.int_call_args("dx.op.createHandleFromHeap", 3), vec![Some(-1)]);
        let _ = s.finish();
    }

    #[test]
    fn rejects_compute_waterfall_with_implicit_lod_sample_or_iter_use_or_small_cap() {
        // Case 1: implicit-LOD `sample.f32(60)` in non-pixel (`is_pixel = false`) must be rejected.
        {
            let mut s = Shader::new(false);
            s.threads = Some([32, 1, 1]);
            let i32t = s.t.i32;
            let f32t = s.t.f32;
            let fu = s.m.undef(f32t);
            let iu = s.m.undef(i32t);
            let zero = s.m.i32(0);
            let one = s.m.i32(1);
            let four = s.m.i32(4);
            let cap = s.m.i32(16384);
            let f0 = s.m.f32(0);
            let b8_1 = s.m.i8(1);
            let b0 = s.entry;
            let b_loop = s.m.new_block();
            let b_exit = s.m.new_block();

            let own = s.op(b0, "threadIdInGroup.i32", Attr::ReadNone, i32t, 95, &[zero]);
            let h_samp = s.heap_handle(b0, zero, true, false, (14, 0));
            s.m.terminate(b0, Term::Br(b_loop));

            let iter = s.m.phi(b_loop, i32t);
            let wrlf = s.op(b_loop, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[own]);
            let m_eq = s.m.cmp(b_loop, pred::EQ, wrlf, own);
            let h_tex = s.heap_handle(b_loop, wrlf, false, false, (2, 0));
            let smp = s.op(
                b_loop,
                "sample.f32",
                Attr::ReadOnly,
                s.t.res_ret,
                60,
                &[h_tex, h_samp, f0, f0, fu, fu, zero, zero, iu, fu],
            );
            let ex0 = s.m.extract(b_loop, smp, 0);
            let iter_next = s.m.bin(b_loop, Bin::Add, iter, one);
            let ge = s.m.cmp(b_loop, pred::IUGE, iter_next, cap);
            let done = s.m.bin(b_loop, Bin::Or, m_eq, ge);
            s.m.terminate(b_loop, Term::CondBr(done, b_exit, b_loop));
            s.m.set_phi(iter, vec![(zero, b0), (iter_next, b_loop)]);

            let uav = s.root_uav_handle(0, false);
            let _ = s.op(
                b_exit,
                "rawBufferStore.f32",
                Attr::NoUnwind,
                s.t.void,
                140,
                &[uav, zero, iu, ex0, fu, fu, fu, b8_1, four],
            );
            s.m.terminate(b_exit, Term::Ret);

            assert_eq!(s.m.waterfall_opt_v2(false, s.threads), 0);
            assert!(super::super::check::ssa(&s.m).is_ok());
        }

        // Case 2: computational use of `iter_phi` or `cap < 64` in compute Form-A must be rejected.
        for &(use_iter, cap_val) in &[(true, 16384u32), (false, 32u32)] {
            let mut s = Shader::new(false);
            s.threads = Some([64, 1, 1]);
            let i32t = s.t.i32;
            let iu = s.m.undef(i32t);
            let zero = s.m.i32(0);
            let one = s.m.i32(1);
            let four = s.m.i32(4);
            let cap = s.m.i32(cap_val);
            let b8_1 = s.m.i8(1);
            let b0 = s.entry;
            let b_loop = s.m.new_block();
            let b_exit = s.m.new_block();

            let own = s.op(b0, "threadIdInGroup.i32", Attr::ReadNone, i32t, 95, &[zero]);
            s.m.terminate(b0, Term::Br(b_loop));

            let iter = s.m.phi(b_loop, i32t);
            let wrlf = s.op(b_loop, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[own]);
            let m_eq = s.m.cmp(b_loop, pred::EQ, wrlf, own);
            let val = if use_iter {
                s.m.bin(b_loop, Bin::Add, wrlf, iter)
            } else {
                wrlf
            };
            let iter_next = s.m.bin(b_loop, Bin::Add, iter, one);
            let ge = s.m.cmp(b_loop, pred::IUGE, iter_next, cap);
            let done = s.m.bin(b_loop, Bin::Or, m_eq, ge);
            s.m.terminate(b_loop, Term::CondBr(done, b_exit, b_loop));
            s.m.set_phi(iter, vec![(zero, b0), (iter_next, b_loop)]);

            let uav = s.root_uav_handle(0, false);
            let _ = s.op(
                b_exit,
                "rawBufferStore.i32",
                Attr::NoUnwind,
                s.t.void,
                140,
                &[uav, zero, iu, val, iu, iu, iu, b8_1, four],
            );
            s.m.terminate(b_exit, Term::Ret);

            assert_eq!(s.m.waterfall_opt_v2(false, s.threads), 0);
            assert!(super::super::check::ssa(&s.m).is_ok());
        }
    }

    #[test]
    fn seed_identity_mux_prune_preserves_duplicate_key_override_to_seed() {
        let mut s = Shader::new(false);
        s.threads = Some([32, 1, 1]);
        let i32t = s.t.i32;
        let iu = s.m.undef(i32t);
        let zero = s.m.i32(0);
        let four = s.m.i32(4);
        let nine = s.m.i32(9);
        let b8_1 = s.m.i8(1);
        let b0 = s.entry;

        let idx = s.op(b0, "groupId.i32", Attr::ReadNone, i32t, 94, &[zero]);
        let eq4_a = s.m.cmp(b0, pred::EQ, idx, four);
        let s1 = s.m.select(b0, eq4_a, nine, zero);
        // Duplicate key `idx == 4` overriding `s1` back to `seed = 0` -> MUST NOT be pruned!
        let eq4_b = s.m.cmp(b0, pred::EQ, idx, four);
        let s2 = s.m.select(b0, eq4_b, zero, s1);
        let uav = s.root_uav_handle(0, false);
        let _ = s.op(
            b0,
            "rawBufferStore.i32",
            Attr::NoUnwind,
            s.t.void,
            140,
            &[uav, zero, iu, s2, iu, iu, iu, b8_1, four],
        );
        s.m.terminate(b0, Term::Ret);

        let before = super::super::check::before(&s.m);
        let _ = s.m.waterfall_opt_v2(false, s.threads);
        assert!(super::super::check::ssa(&s.m).is_ok());
        let bc = s.m.write();
        super::super::check::after(&s.m, before, &bc, true);

        let live = s.m.live();
        let live_selects = s.m.blocks[0]
            .body
            .iter()
            .filter(|&&i| live[i as usize] && matches!(s.m.insts[i as usize].op, Op::Select(..)))
            .count();
        assert_eq!(live_selects, 2, "duplicate-key override to seed must stay intact");
    }
}
