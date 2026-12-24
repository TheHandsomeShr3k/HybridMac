//! Mac (`WINMAC_M5_GATHER_OPT=1|2`, `emit::Options::m5_gather_opt`):
//! Strictly bit-exact light-gathering + general volumetric/lighting shader
//! control-flow and cross-block vector-load optimization (generalizing
//! `early0430/density.py` and `early0430/six.py`).
//!
//! - **Mode 1 (`gather_opt >= 1`, 100% pure algebraic, zero memory assumptions):**
//!   1. *Dominated Disjunctive Select-Chain Collapse:* Whenever a branch edge
//!      `entry_b -> dom_root` (unique predecessor) proves `OR(c_1, ..., c_k) == true`
//!      (e.g., `skip = select(c_1, false, select(c_2, false, ... xor(c_k, true)))`
//!      taken on its `false` arm, or `or(c_1, ...)` taken on its `true` arm),
//!      any uniform-true select chain `select(c_p1, X, select(c_p2, X, ...))`
//!      (including `and(c_pm, X)` leaf) in a block dominated by `dom_root` whose
//!      predicates cover `{c_1, ..., c_k}` evaluates identically to `X`.
//!   2. *Negated-Condition Branch Flip:* Replaces `CondBr(xor(c, true), T, F)`
//!      with `CondBr(c, F, T)` (identical CFG edges, kills dead `xor`).
//!   3. *Dominated Diamond-Phi Redundant Constant Select Collapse:* Eliminates
//!      `select(cond, K, phi)` (or `select(cond, phi, K)`) when `phi` merges a
//!      2-arm diamond split on `cond` (or `!cond`) whose matching arm already
//!      supplies the bit-identical constant `K`.
//!   Eliminates all 36 redundant boolean/select ops per march step in both
//!   of the light-gathering programs it was first written for, and generalizes
//!   to any shader with multi-channel positive-gate guards.
//!
//! - **Mode 2 (`gather_opt >= 2`, gated by caller on Metal bounds checks OFF):**
//!   Mode 1 plus *Control-Flow-Equivalent Cross-Block RO `float4` Coalescing*:
//!   merges 4 contiguous runtime-indexed RO `mask=1, align=4` `rawBufferLoad.{f32,i32}`
//!   words (`base+off+{0,4,8,12}`) spanning multiple blocks `(B_leader, B_2, ...)`
//!   into a single `mask=15, align=4` load at `B_leader` whenever `B_leader`
//!   dominates every merged block, every merged block post-dominates `B_leader`,
//!   all merged blocks share the exact same natural loop nest, zero buffer writes /
//!   atomics / UAV barriers intervene on any path, and `u32_bounds_with_threads`
//!   proves `base + off + 12` cannot wrap 32-bit unsigned addressing. Collapses
//!   `26 -> 6` scalar RO loads inside one large light loop (`-20` loads,
//!   `-18` address adds, `-2` duplicate extracts per iteration).

use std::collections::{HashMap, HashSet, VecDeque};

use super::super::{Bin, Const, Inst, Module, Op, Term, TypeDef, V, for_each_operand, pred, successors};
use super::{DEAD, Effect, FOLD, Tree, map_operands, resolve};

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

/// Computes natural loop header set for each block.
fn compute_loops_of(m: &Module, tree: &Tree) -> Vec<Vec<usize>> {
    let n = m.blocks.len();
    let mut loops_of: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut bodies: HashMap<usize, HashSet<usize>> = HashMap::new();
    for &u in &tree.order {
        for &h in successors(m.blocks[u].term).iter() {
            if dom_check(tree, h, u) {
                let body = bodies.entry(h).or_default();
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
    for (&h, body) in &bodies {
        for &b in body {
            loops_of[b].push(h);
        }
    }
    for ls in &mut loops_of {
        ls.sort_unstable();
        ls.dedup();
    }
    loops_of
}

/// Exact iterative 3-color DFS proof that EVERY execution leaving `leader_bb`
/// MUST reach `target_bb` in finitely many steps within the EXACT same iteration
/// of every enclosing loop (never hitting `Ret`, never taking a `continue` or
/// inner-loop backedge/cycle, and never exiting an enclosing loop before `target_bb`).
fn must_reach_same_iter(
    m: &Module,
    tree: &Tree,
    loops_of: &[Vec<usize>],
    leader_bb: usize,
    target_bb: usize,
) -> bool {
    if leader_bb == target_bb
        || !dom_check(tree, leader_bb, target_bb)
        || loops_of[leader_bb] != loops_of[target_bb]
    {
        return false;
    }
    let req_loops = &loops_of[leader_bb];
    let mut state: HashMap<usize, u8> = HashMap::new(); // 1 = on-stack, 2 = verified
    let mut stack: Vec<(usize, usize)> = vec![(leader_bb, 0)];
    state.insert(leader_bb, 1);

    while let Some((cur, idx)) = stack.last_mut() {
        let cur_b = *cur;
        let succs = successors(m.blocks[cur_b].term);
        if succs.is_empty() {
            return false; // Can exit shader (`Ret`) without reaching `target_bb`.
        }
        if *idx < succs.len() {
            let s = succs[*idx];
            *idx += 1;
            if s == target_bb {
                continue;
            }
            if s == leader_bb || dom_check(tree, s, cur_b) {
                return false; // `continue` backedge or inner cycle before `target_bb`.
            }
            if !req_loops.iter().all(|h| loops_of[s].contains(h)) {
                return false; // Exits an enclosing loop before `target_bb`.
            }
            match state.get(&s).copied() {
                Some(1) => return false, // Cycle in intermediate subgraph (e.g. non-exiting arm).
                Some(2) => {}            // Already verified to reach `target_bb` on all paths.
                _ => {
                    state.insert(s, 1);
                    stack.push((s, 0));
                }
            }
        } else {
            state.insert(cur_b, 2);
            stack.pop();
        }
    }
    true
}

fn has_intervening_buf_write(
    tree: &Tree,
    blk_has_write: &[bool],
    first_write: &[usize],
    last_write: &[usize],
    def_b: usize,
    load_pos: usize,
    target_b: usize,
    target_pos: usize,
) -> bool {
    if def_b == target_b {
        return blk_has_write[def_b]
            && first_write[def_b] < target_pos
            && last_write[def_b] > load_pos;
    }
    if blk_has_write[target_b] && first_write[target_b] < target_pos {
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
    /// Returns `Some(true)` / `Some(false)` if `v` is an `i1` constant.
    fn i1_const(&self, v: V) -> Option<bool> {
        let V::Const(ci) = v else { return None };
        let (ty, c) = &self.consts[ci as usize];
        if self.types[ty.0 as usize] != TypeDef::Int(1) {
            return None;
        }
        match *c {
            Const::Int(k) => Some((k & 1) != 0),
            _ => None,
        }
    }

    /// Unwraps `xor i1 %x, true` (or `xor true, %x`), returning `Some(%x)`.
    fn unwrap_not(&self, v: V) -> Option<V> {
        let V::Inst(i) = v else { return None };
        let Op::Bin(Bin::Xor, a, b) = self.insts[i as usize].op else {
            return None;
        };
        if self.i1_const(b) == Some(true) {
            Some(a)
        } else if self.i1_const(a) == Some(true) {
            Some(b)
        } else {
            None
        }
    }

    /// Matches a boolean expression `v` such that `v == false` iff `OR(preds) == true`
    /// (e.g., `select(c1, false, select(c2, false, ... xor(ck, true)))` or
    /// `and(xor(c1, true), ...)`). Returns `Some(preds)` with `preds.len() >= 2`.
    fn extract_disjunction_on_false(&self, mut v: V) -> Option<Vec<V>> {
        let mut preds = Vec::new();
        let mut complete = false;
        for _ in 0..16 {
            let V::Inst(i) = v else { return None };
            match self.insts[i as usize].op {
                Op::Select(c, t_v, f_v) if self.i1_const(t_v) == Some(false) => {
                    preds.push(c);
                    if self.i1_const(f_v) == Some(true) {
                        complete = true;
                        break;
                    }
                    v = f_v;
                }
                Op::Bin(Bin::Xor, a, b) if self.i1_const(b) == Some(true) => {
                    preds.push(a);
                    complete = true;
                    break;
                }
                Op::Bin(Bin::Xor, a, b) if self.i1_const(a) == Some(true) => {
                    preds.push(b);
                    complete = true;
                    break;
                }
                Op::Bin(Bin::And, a, b) => {
                    if let Some(na) = self.unwrap_not(a) {
                        preds.push(na);
                        v = b;
                    } else if let Some(nb) = self.unwrap_not(b) {
                        preds.push(nb);
                        v = a;
                    } else {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        preds.sort();
        preds.dedup();
        (complete && preds.len() >= 2).then_some(preds)
    }

    /// Matches a boolean expression `v` such that `v == true` iff `OR(preds) == true`
    /// (e.g., `select(c1, true, select(c2, true, ... ck))` or `or(c1, or(c2, ...))`).
    fn extract_disjunction_on_true(&self, mut v: V) -> Option<Vec<V>> {
        let mut preds = Vec::new();
        let mut complete = false;
        for _ in 0..16 {
            let V::Inst(i) = v else {
                return None;
            };
            match self.insts[i as usize].op {
                Op::Select(c, t_v, f_v) if self.i1_const(t_v) == Some(true) => {
                    preds.push(c);
                    if self.i1_const(f_v) == Some(false) {
                        complete = true;
                        break;
                    }
                    if let V::Inst(fi) = f_v
                        && matches!(
                            self.insts[fi as usize].op,
                            Op::Select(..) | Op::Bin(Bin::Or, _, _)
                        )
                    {
                        v = f_v;
                    } else {
                        preds.push(f_v);
                        complete = true;
                        break;
                    }
                }
                Op::Bin(Bin::Or, a, b) => {
                    preds.push(a);
                    if let V::Inst(bi) = b
                        && matches!(
                            self.insts[bi as usize].op,
                            Op::Select(..) | Op::Bin(Bin::Or, _, _)
                        )
                    {
                        v = b;
                    } else {
                        preds.push(b);
                        complete = true;
                        break;
                    }
                }
                _ => return None,
            }
        }
        preds.sort();
        preds.dedup();
        (complete && preds.len() >= 2).then_some(preds)
    }

    /// Matches a uniform-true select chain rooted at `idx`:
    /// `select(c_1, X, select(c_2, X, ... [and(c_k, X) | select(c_k, X, Y)]))`
    /// returning `(X, covered_predicates)` when at least 2 predicates are chained.
    fn match_uniform_true_select_chain(&self, idx: u32) -> Option<(V, HashSet<V>)> {
        let Op::Select(c0, x_val, mut cur) = self.insts[idx as usize].op else {
            return None;
        };
        let mut seen = HashSet::new();
        seen.insert(c0);
        for _ in 0..16 {
            let V::Inst(ci) = cur else { break };
            match self.insts[ci as usize].op {
                Op::Select(c, t_v, f_v) if t_v == x_val => {
                    seen.insert(c);
                    cur = f_v;
                }
                Op::Bin(Bin::And, a, b) if a == x_val => {
                    seen.insert(b);
                    break;
                }
                Op::Bin(Bin::And, a, b) if b == x_val => {
                    seen.insert(a);
                    break;
                }
                Op::Bin(Bin::Or, a, b) if self.i1_const(x_val) == Some(true) => {
                    seen.insert(a);
                    cur = b;
                }
                _ => break,
            }
        }
        (seen.len() >= 2).then_some((x_val, seen))
    }

    /// Bit-exact constant equality (same type and exact bit pattern, distinguishing `+0.0` vs `-0.0`).
    fn same_const_exact(&self, a: V, b: V) -> bool {
        let (V::Const(ca), V::Const(cb)) = (a, b) else {
            return false;
        };
        if ca == cb {
            return true;
        }
        self.consts[ca as usize] == self.consts[cb as usize]
    }

    /// Returns `true` iff `v` is literal `i32 0` or `f32 +0.0` (strictly excluding `-0.0`).
    fn is_exact_zero_const(&self, v: V) -> bool {
        let V::Const(ci) = v else { return false };
        match (&self.types[self.consts[ci as usize].0.0 as usize], &self.consts[ci as usize].1) {
            (TypeDef::Int(32), Const::Int(0)) => true,
            (TypeDef::Float, Const::Float(0)) => true,
            _ => false,
        }
    }

    /// Runs `WINMAC_M5_GATHER_OPT`:
    /// - `mode >= 1`: pure algebraic disjunctive select-chain + diamond-phi collapse.
    /// - `mode == 2 || mode == 3 || mode == 5`: also control-flow-equivalent cross-block RO `float4` coalescing (bounds-off).
    /// - `mode >= 3`: also `W4-3` (`V8-3` / `SKY116`) volumetric empty-density zero-edge jump-threading
    ///   (`mode == 4` runs Mode 1 + zero-edge ONLY when bounds checks are ON).
    /// - `mode >= 5`: also `W5-1` (`V9-3B/C`) spill-capped (`<= 8` live-outs/loop) single-entry
    ///   preheader pure-ALU LICM + repeated-predicate pure/explicit-LOD RO texture arm sinking
    ///   (`mode == 6` runs Mode 5 without `float4` coalescing when bounds checks are ON).
    pub(crate) fn gather_opt(&mut self, mode: u8, threads: Option<[u32; 3]>) -> bool {
        if mode == 0 || self.blocks.is_empty() {
            return false;
        }
        let mut changed = self.gather_bool_and_phi_collapse();
        let z_changed = if mode >= 3 {
            self.gather_zero_join_thread()
        } else {
            false
        };
        changed |= z_changed;
        if mode == 2 || mode == 3 || mode == 5 {
            changed |= self.coalesce_postdom_ro_float4(threads);
        }
        if mode >= 5 {
            changed |= self.gather_preheader_licm();
            changed |= self.gather_sink_branch_arm();
        }
        if changed {
            self.optimise(if z_changed { FOLD | DEAD } else { DEAD });
        }
        changed
    }

    /// Returns `true` iff `inst_i` is a strictly lane-independent, side-effect-free,
    /// trap-free pure scalar ALU instruction safe for speculative LICM or branch sinking.
    fn is_strict_pure_alu(&self, effects: &[Effect], inst_i: u32) -> bool {
        let inst = &self.insts[inst_i as usize];
        let is_float = self.types[inst.ty.0 as usize] == TypeDef::Float;
        match &inst.op {
            Op::Bin(bin, _, _) => {
                is_float || !matches!(bin, Bin::SDiv | Bin::UDiv | Bin::URem)
            }
            Op::Cast(..) | Op::Cmp(..) | Op::Select(..) => true,
            Op::Call(fid, args) if effects[*fid as usize] == Effect::Pure => {
                let name = self.funcs[*fid as usize].name.as_str();
                let opc = args.first().and_then(|&a| self.int_value(a));
                match name {
                    // Explicitly exclude `DerivCoarse/Fine` (83..=86).
                    "dx.op.unary.f32" => matches!(opc, Some(6..=34)),
                    "dx.op.unary.i32" | "dx.op.unaryBits.i32" => matches!(opc, Some(30..=34)),
                    "dx.op.binary.f32" | "dx.op.binary.i32" => matches!(opc, Some(35..=40)),
                    "dx.op.tertiary.f32" | "dx.op.tertiary.i32" => matches!(opc, Some(46..=53)),
                    "dx.op.legacyF16ToF32"
                    | "dx.op.legacyF32ToF16"
                    | "dx.op.dot2"
                    | "dx.op.dot3"
                    | "dx.op.dot4" => true,
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// `W5-1` (`V9-3B`, `mode >= 5`, generalizing `gatherplus2231::lift`):
    /// Spill-capped (`<= 8` live-out values/loop) single-entry dedicated-preheader pure-ALU LICM.
    fn gather_preheader_licm(&mut self) -> bool {
        const MAX_LIVE_OUTS_PER_LOOP: usize = 8;
        let tree = self.dominator_tree();
        if self.blocks.len() < 3 {
            return false;
        }
        let effects = self.effects();

        // Discover natural loops keyed by header block.
        let mut loop_bodies: HashMap<usize, HashSet<usize>> = HashMap::new();
        for &u in &tree.order {
            for &h in successors(self.blocks[u].term).iter() {
                if dom_check(&tree, h, u) {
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
        if loop_bodies.is_empty() {
            return false;
        }

        let mut def_bb = vec![usize::MAX; self.insts.len()];
        let mut users: Vec<Vec<u32>> = vec![Vec::new(); self.insts.len()];
        let mut term_used = vec![false; self.insts.len()];
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                def_bb[i as usize] = b;
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(u) = v {
                        users[u as usize].push(i);
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(c), ..)) = self.blocks[b].term {
                term_used[c as usize] = true;
            }
        }

        // Process innermost (smallest body) loops first so values hoisted out of an
        // inner loop can cascade out of an enclosing loop in the same pass.
        let mut headers: Vec<usize> = loop_bodies.keys().copied().collect();
        headers.sort_by_key(|&h| (loop_bodies[&h].len(), h));

        let mut changed = false;
        for h in headers {
            if h == 0 {
                continue;
            }
            let body = &loop_bodies[&h];
            let outside_preds: Vec<usize> = tree.preds[h]
                .iter()
                .copied()
                .filter(|p| !body.contains(p))
                .collect();
            if outside_preds.len() != 1 {
                continue;
            }
            let pre = outside_preds[0];
            // Require a dedicated preheader branching unconditionally to `h` (zero speculation!).
            if !matches!(self.blocks[pre].term, Some(Term::Br(t)) if t == h)
                || !dom_check(&tree, pre, h)
            {
                continue;
            }

            let ordered_body: Vec<usize> = tree
                .order
                .iter()
                .copied()
                .filter(|b| body.contains(b))
                .collect();

            let mut inv: HashSet<u32> = HashSet::new();
            for _ in 0..4 {
                let mut grew = false;
                for &b in &ordered_body {
                    for &i in &self.blocks[b].body {
                        if inv.contains(&i) || !self.is_strict_pure_alu(&effects, i) {
                            continue;
                        }
                        let mut all_inv = true;
                        for_each_operand(&self.insts[i as usize].op, |v| {
                            if let V::Inst(op_i) = v {
                                let ob = def_bb[op_i as usize];
                                if ob == usize::MAX {
                                    all_inv = false;
                                } else if body.contains(&ob) {
                                    if !inv.contains(&op_i) {
                                        all_inv = false;
                                    }
                                } else if !dom_check(&tree, ob, pre) {
                                    all_inv = false;
                                }
                            }
                        });
                        if all_inv {
                            inv.insert(i);
                            grew = true;
                        }
                    }
                }
                if !grew {
                    break;
                }
            }
            if inv.is_empty() {
                continue;
            }

            // Require at least one non-Bitcast ALU op and respect the per-loop live-out spill cap.
            let has_real_alu = inv.iter().any(|&i| {
                !matches!(
                    self.insts[i as usize].op,
                    Op::Cast(super::super::Cast::Bitcast, _)
                )
            });
            if !has_real_alu {
                continue;
            }
            let live_outs = inv
                .iter()
                .filter(|&&i| {
                    term_used[i as usize]
                        || users[i as usize].iter().any(|u| !inv.contains(u))
                })
                .count();
            if live_outs == 0 || live_outs > MAX_LIVE_OUTS_PER_LOOP {
                continue;
            }

            // Emit hoisted instructions in guaranteed topological SSA order.
            let mut remaining: Vec<u32> = Vec::with_capacity(inv.len());
            for &b in &ordered_body {
                for &i in &self.blocks[b].body {
                    if inv.contains(&i) {
                        remaining.push(i);
                    }
                }
            }
            let mut placed: HashSet<u32> = HashSet::new();
            let mut hoist_order: Vec<u32> = Vec::with_capacity(remaining.len());
            loop {
                let mut progress = false;
                for &i in &remaining {
                    if placed.contains(&i) {
                        continue;
                    }
                    let mut ready = true;
                    for_each_operand(&self.insts[i as usize].op, |v| {
                        if let V::Inst(op_i) = v
                            && inv.contains(&op_i)
                            && !placed.contains(&op_i)
                        {
                            ready = false;
                        }
                    });
                    if ready {
                        placed.insert(i);
                        hoist_order.push(i);
                        progress = true;
                    }
                }
                if !progress {
                    break;
                }
            }
            if hoist_order.len() != remaining.len() {
                continue;
            }

            for &b in &ordered_body {
                self.blocks[b].body.retain(|i| !inv.contains(i));
            }
            for &i in &hoist_order {
                def_bb[i as usize] = pre;
                self.blocks[pre].body.push(i);
            }
            changed = true;
        }
        changed
    }

    /// `W5-1` (`V9-3C`, `mode >= 5`, generalizing `cones0414`, first for the scattering of clouds):
    /// Sinks pure ALU and explicit-LOD read-only texture/raw-SRV loads from a branching
    /// block `pred_b` into a unique-predecessor branch arm `arm` whenever EVERY use is
    /// strictly dominated by `arm`, zero writes/barriers/wave-ops intervene, and sinking
    /// skips at least one call or `>= 2` ALU ops on the untaken arm.
    fn gather_sink_branch_arm(&mut self) -> bool {
        let tree = self.dominator_tree();
        if self.blocks.len() < 3 {
            return false;
        }
        let effects = self.effects();
        let loops_of = compute_loops_of(self, &tree);

        let mut ro_handles = HashSet::new();
        for i in 0..self.insts.len() {
            let v = V::Inst(i as u32);
            if self.is_ro_raw_srv(v) {
                ro_handles.insert(v);
            }
        }

        let mut def_bb = vec![usize::MAX; self.insts.len()];
        let mut is_phi = vec![false; self.insts.len()];
        let mut users: Vec<Vec<u32>> = vec![Vec::new(); self.insts.len()];
        let mut term_used_in: Vec<Vec<usize>> = vec![Vec::new(); self.insts.len()];
        for &b in &tree.order {
            for &p in &self.blocks[b].phis {
                def_bb[p as usize] = b;
                is_phi[p as usize] = true;
                for_each_operand(&self.insts[p as usize].op, |v| {
                    if let V::Inst(u) = v {
                        users[u as usize].push(p);
                    }
                });
            }
            for &i in &self.blocks[b].body {
                def_bb[i as usize] = b;
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(u) = v {
                        users[u as usize].push(i);
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(c), ..)) = self.blocks[b].term {
                term_used_in[c as usize].push(b);
            }
        }

        fn is_ro_explicit_tex_or_buf(m: &Module, ro_handles: &HashSet<V>, inst_i: u32) -> bool {
            let Op::Call(fid, args) = &m.insts[inst_i as usize].op else {
                return false;
            };
            let name = m.funcs[*fid as usize].name.as_str();
            match name {
                "dx.op.sampleLevel.f32"
                | "dx.op.sampleCmpLevelZero.f32"
                | "dx.op.textureLoad.f32"
                | "dx.op.textureLoad.i32"
                | "dx.op.textureGather.f32"
                | "dx.op.textureGatherCmp.f32" => true,
                "dx.op.rawBufferLoad.f32" | "dx.op.rawBufferLoad.i32" => {
                    args.get(1).is_some_and(|h| ro_handles.contains(h))
                }
                _ => false,
            }
        }

        let mut changed = false;
        for &pred_b in &tree.order {
            let Some(Term::CondBr(cond_v, t_bb, f_bb)) = self.blocks[pred_b].term else {
                continue;
            };
            if t_bb == f_bb {
                continue;
            }
            let mut arms: Vec<usize> = Vec::with_capacity(2);
            for cand in [t_bb, f_bb] {
                if cand != 0
                    && tree.preds[cand] == [pred_b]
                    && loops_of[cand].len() <= loops_of[pred_b].len()
                {
                    arms.push(cand);
                }
            }
            if arms.is_empty() || self.blocks[pred_b].body.is_empty() {
                continue;
            }

            let mut sunk_to: HashMap<u32, usize> = HashMap::new();
            let mut sunk_lists: HashMap<usize, Vec<u32>> = HashMap::new();
            let mut saw_mem_or_lane_barrier = false;

            for &i in self.blocks[pred_b].body.iter().rev() {
                let is_barrier = match &self.insts[i as usize].op {
                    Op::Call(fid, _) => {
                        matches!(effects[*fid as usize], Effect::Writes | Effect::Lanes)
                            || self.may_write_buffer_mem(i)
                    }
                    Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => true,
                    _ => false,
                };
                if is_barrier {
                    saw_mem_or_lane_barrier = true;
                    continue;
                }
                if cond_v == V::Inst(i) || users[i as usize].is_empty() {
                    continue;
                }
                let is_pure_or_extract = self.is_strict_pure_alu(&effects, i)
                    || matches!(self.insts[i as usize].op, Op::Extract(..));
                let is_ro_load = is_ro_explicit_tex_or_buf(self, &ro_handles, i);
                if !is_pure_or_extract && !(is_ro_load && !saw_mem_or_lane_barrier) {
                    continue;
                }

                // Check if every use of `i` is strictly dominated by one unique-pred arm.
                let mut target_arm: Option<usize> = None;
                for &arm in &arms {
                    let term_ok = term_used_in[i as usize]
                        .iter()
                        .all(|&tb| tb != pred_b && dom_check(&tree, arm, tb));
                    if !term_ok {
                        continue;
                    }
                    let users_ok = users[i as usize].iter().all(|&u| {
                        if sunk_to.get(&u) == Some(&arm) {
                            return true;
                        }
                        let ub = def_bb[u as usize];
                        if ub == usize::MAX {
                            return false;
                        }
                        if is_phi[u as usize] {
                            // Never sink past a Phi in `arm` itself (Phi reads from `pred_b`!).
                            if ub == arm {
                                return false;
                            }
                            let Op::Phi(inc) = &self.insts[u as usize].op else {
                                return false;
                            };
                            inc.iter()
                                .filter(|&&(iv, _)| iv == V::Inst(i))
                                .all(|&(_, inc_p)| dom_check(&tree, arm, inc_p))
                        } else {
                            dom_check(&tree, arm, ub)
                        }
                    });
                    if users_ok {
                        target_arm = Some(arm);
                        break;
                    }
                }
                if let Some(arm) = target_arm {
                    sunk_to.insert(i, arm);
                    sunk_lists.entry(arm).or_default().push(i);
                }
            }

            // Only commit arms whose sunk slice saves at least one Call or >= 2 non-Extract ALU ops.
            let mut committed: HashSet<u32> = HashSet::new();
            for (arm, mut list) in sunk_lists {
                let has_call = list
                    .iter()
                    .any(|&i| matches!(self.insts[i as usize].op, Op::Call(..)));
                let alu_cnt = list
                    .iter()
                    .filter(|&&i| {
                        !matches!(
                            self.insts[i as usize].op,
                            Op::Extract(..) | Op::Cast(super::super::Cast::Bitcast, _)
                        )
                    })
                    .count();
                if !has_call && alu_cnt < 2 {
                    continue;
                }
                list.reverse();
                for &i in &list {
                    committed.insert(i);
                    def_bb[i as usize] = arm;
                }
                let old_arm = std::mem::take(&mut self.blocks[arm].body);
                list.extend(old_arm);
                self.blocks[arm].body = list;
                changed = true;
            }
            if !committed.is_empty() {
                self.blocks[pred_b].body.retain(|i| !committed.contains(i));
            }
        }
        changed
    }

    /// `W4-3` (`V8-3`, `mode >= 3`, generalizing `early0430/zero.py` / `SKY116`):
    /// Empty-density zero-edge jump-threading via an exact 3-value `{Z, T, U}` abstract
    /// interpreter over pure effect-free `join` blocks. Redirects `skip -> join` directly
    /// to `alt` (`alt -> out`, supplying literal `0` to all of `out`'s PHIs) whenever
    /// abstract evaluation of `join` from `phi_in = 0` proves every value exported to `out`
    /// is bit-exact `+0.0` / `0` regardless of any external NaN/Inf operands.
    fn gather_zero_join_thread(&mut self) -> bool {
        let tree = self.dominator_tree();
        if self.blocks.len() < 4 {
            return false;
        }
        let effects = self.effects();
        let mut def_bb = vec![usize::MAX; self.insts.len()];
        let mut users: Vec<Vec<u32>> = vec![Vec::new(); self.insts.len()];
        let mut term_used = vec![false; self.insts.len()];
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                def_bb[i as usize] = b;
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(u) = v {
                        users[u as usize].push(i);
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(c), ..)) = self.blocks[b].term {
                term_used[c as usize] = true;
            }
        }

        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Abs {
            Z, // exact +0.0 (f32) or 0 (i32)
            T, // exact true (i1)
            U, // unknown (may be NaN, Inf, -0.0, anything)
        }

        let mut edits: Vec<(usize, usize, usize, u32)> = Vec::new(); // (skip, join, alt, phi_in)
        let mut touched_blocks: HashSet<usize> = HashSet::new();

        for &skip in &tree.order {
            if touched_blocks.contains(&skip)
                || !self.blocks[skip].phis.is_empty()
                || !self.blocks[skip].body.is_empty()
            {
                continue;
            }
            let Some(Term::Br(join)) = self.blocks[skip].term else {
                continue;
            };
            if join == skip || touched_blocks.contains(&join) {
                continue;
            }
            let Some(Term::Br(out)) = self.blocks[join].term else {
                continue;
            };
            if out == join || out == skip || self.blocks[join].phis.len() != 1 {
                continue;
            }
            let phi_in = self.blocks[join].phis[0];
            let Op::Phi(j_inc) = &self.insts[phi_in as usize].op else {
                continue;
            };
            if j_inc.len() < 2 || !tree.preds[join].iter().any(|&p| p != skip) {
                continue;
            }
            let Some(&(skip_in_v, _)) = j_inc.iter().find(|&&(_, p)| p == skip) else {
                continue;
            };
            if !self.is_exact_zero_const(skip_in_v) {
                continue;
            }
            if self.blocks[out].phis.is_empty() {
                continue;
            }

            // Find a reachable empty forwarding predecessor `alt` of `out` whose incoming for
            // EVERY PHI in `out` is literal `0` (and not dominated by `join`, so `join` cannot
            // dominate `out`).
            let alt_opt = tree.preds[out].iter().copied().find(|&cand| {
                cand != join
                    && cand != skip
                    && cand != out
                    && !touched_blocks.contains(&cand)
                    && (cand == 0 || tree.idom[cand] != usize::MAX)
                    && !dom_check(&tree, join, cand)
                    && !dom_check(&tree, cand, skip)
                    && self.blocks[cand].phis.is_empty()
                    && self.blocks[cand].body.is_empty()
                    && matches!(self.blocks[cand].term, Some(Term::Br(t)) if t == out)
                    && self.blocks[out].phis.iter().all(|&op| {
                        let Op::Phi(o_inc) = &self.insts[op as usize].op else {
                            return false;
                        };
                        o_inc
                            .iter()
                            .find(|&&(_, p)| p == cand)
                            .is_some_and(|&(av, _)| self.is_exact_zero_const(av))
                    })
            });
            let Some(alt) = alt_opt else {
                continue;
            };

            // Verify `join.body` is strictly pure and NO value defined in `join` escapes
            // anywhere outside `join` except into `out.phis` on incoming edge `join`.
            let out_phi_set: HashSet<u32> = self.blocks[out].phis.iter().copied().collect();
            let mut join_ok = !term_used[phi_in as usize];
            if join_ok {
                for &u in &users[phi_in as usize] {
                    if def_bb[u as usize] != join {
                        if !out_phi_set.contains(&u) {
                            join_ok = false;
                            break;
                        }
                        let Op::Phi(o_inc) = &self.insts[u as usize].op else {
                            join_ok = false;
                            break;
                        };
                        if o_inc
                            .iter()
                            .any(|&(ov, opred)| ov == V::Inst(phi_in) && opred != join)
                        {
                            join_ok = false;
                            break;
                        }
                    }
                }
            }
            for &inst_i in &self.blocks[join].body {
                if !join_ok || term_used[inst_i as usize] {
                    join_ok = false;
                    break;
                }
                let is_pure = match &self.insts[inst_i as usize].op {
                    Op::Bin(..) | Op::Cast(..) | Op::Cmp(..) | Op::Select(..) | Op::Extract(..) => {
                        true
                    }
                    Op::Call(fid, _) => effects[*fid as usize] == Effect::Pure,
                    _ => false,
                };
                if !is_pure {
                    join_ok = false;
                    break;
                }
                for &u in &users[inst_i as usize] {
                    if def_bb[u as usize] != join {
                        if !out_phi_set.contains(&u) {
                            join_ok = false;
                            break;
                        }
                        let Op::Phi(o_inc) = &self.insts[u as usize].op else {
                            join_ok = false;
                            break;
                        };
                        if o_inc
                            .iter()
                            .any(|&(ov, opred)| ov == V::Inst(inst_i) && opred != join)
                        {
                            join_ok = false;
                            break;
                        }
                    }
                }
            }
            if !join_ok {
                continue;
            }

            // Abstractly evaluate `join` starting from `phi_in = Abs::Z`.
            let mut env: HashMap<u32, Abs> = HashMap::new();
            env.insert(phi_in, Abs::Z);
            let eval_v = |v: V, env: &HashMap<u32, Abs>| -> Abs {
                if self.is_exact_zero_const(v) {
                    Abs::Z
                } else if self.i1_const(v) == Some(true) {
                    Abs::T
                } else if let V::Inst(vi) = v {
                    env.get(&vi).copied().unwrap_or(Abs::U)
                } else {
                    Abs::U
                }
            };
            for &inst_i in &self.blocks[join].body {
                let res = match &self.insts[inst_i as usize].op {
                    Op::Cast(super::super::Cast::Bitcast, x)
                        if matches!(
                            self.types[self.insts[inst_i as usize].ty.0 as usize],
                            TypeDef::Float | TypeDef::Int(32)
                        ) =>
                    {
                        if eval_v(*x, &env) == Abs::Z {
                            Abs::Z
                        } else {
                            Abs::U
                        }
                    }
                    Op::Bin(Bin::And, x, y)
                        if self.types[self.insts[inst_i as usize].ty.0 as usize]
                            == TypeDef::Int(32) =>
                    {
                        if eval_v(*x, &env) == Abs::Z || eval_v(*y, &env) == Abs::Z {
                            Abs::Z
                        } else {
                            Abs::U
                        }
                    }
                    Op::Bin(Bin::Or, x, y)
                        if self.types[self.insts[inst_i as usize].ty.0 as usize]
                            == TypeDef::Int(32) =>
                    {
                        if eval_v(*x, &env) == Abs::Z && eval_v(*y, &env) == Abs::Z {
                            Abs::Z
                        } else {
                            Abs::U
                        }
                    }
                    Op::Bin(Bin::Or, x, y)
                        if self.types[self.insts[inst_i as usize].ty.0 as usize]
                            == TypeDef::Int(1) =>
                    {
                        if eval_v(*x, &env) == Abs::T || eval_v(*y, &env) == Abs::T {
                            Abs::T
                        } else {
                            Abs::U
                        }
                    }
                    Op::Cmp(pred::EQ, x, y) => {
                        if eval_v(*x, &env) == Abs::Z && eval_v(*y, &env) == Abs::Z {
                            Abs::T
                        } else {
                            Abs::U
                        }
                    }
                    Op::Cmp(pred::OLT, x, y) => {
                        let is_flt_min = matches!(
                            *y,
                            V::Const(ci) if matches!(self.consts[ci as usize].1, Const::Float(0x0080_0000))
                        );
                        if eval_v(*x, &env) == Abs::Z && is_flt_min {
                            Abs::T
                        } else {
                            Abs::U
                        }
                    }
                    Op::Select(c, tv, fv) => {
                        if eval_v(*c, &env) == Abs::T {
                            eval_v(*tv, &env)
                        } else if eval_v(*tv, &env) == Abs::Z && eval_v(*fv, &env) == Abs::Z {
                            Abs::Z
                        } else {
                            Abs::U
                        }
                    }
                    Op::Call(fid, args) => {
                        let name = self.funcs[*fid as usize].name.as_str();
                        let opc = args.first().and_then(|&a| self.int_value(a));
                        match (name, opc) {
                            ("dx.op.unary.f32", Some(6 | 7)) => {
                                if args.get(1).is_some_and(|&x| eval_v(x, &env) == Abs::Z) {
                                    Abs::Z
                                } else {
                                    Abs::U
                                }
                            }
                            ("dx.op.binary.f32", Some(35 | 36)) => {
                                if args.get(1).is_some_and(|&x| eval_v(x, &env) == Abs::Z)
                                    && args.get(2).is_some_and(|&y| eval_v(y, &env) == Abs::Z)
                                {
                                    Abs::Z
                                } else {
                                    Abs::U
                                }
                            }
                            _ => Abs::U,
                        }
                    }
                    _ => Abs::U,
                };
                env.insert(inst_i, res);
            }

            // Confirm EVERY `out` PHI receives `Abs::Z` from `join` (matching `alt`'s `0`!).
            let all_out_zero = self.blocks[out].phis.iter().all(|&op| {
                let Op::Phi(o_inc) = &self.insts[op as usize].op else {
                    return false;
                };
                o_inc
                    .iter()
                    .find(|&&(_, p)| p == join)
                    .is_some_and(|&(jv, _)| eval_v(jv, &env) == Abs::Z)
            });
            if all_out_zero {
                touched_blocks.insert(skip);
                touched_blocks.insert(join);
                touched_blocks.insert(alt);
                edits.push((skip, join, alt, phi_in));
            }
        }

        if edits.is_empty() {
            return false;
        }
        for (skip, _join, alt, phi_in) in edits {
            self.blocks[skip].term = Some(Term::Br(alt));
            if let Op::Phi(inc) = &mut self.insts[phi_in as usize].op {
                inc.retain(|&(_, p)| p != skip);
            }
        }
        true
    }

    /// Mode 1: Dominated disjunctive select-chain collapse + negated branch flip +
    /// dominated diamond-phi redundant constant select collapse.
    fn gather_bool_and_phi_collapse(&mut self) -> bool {
        let tree = self.dominator_tree();
        let mut changed = false;

        // 1. Collect branch-proven disjunctions `(dom_root, OR-predicates)`.
        let mut facts: Vec<(usize, Vec<V>)> = Vec::new();
        for &b in &tree.order {
            let Some(Term::CondBr(cond_v, t_bb, f_bb)) = self.blocks[b].term else {
                continue;
            };
            if t_bb == f_bb {
                continue;
            }
            if tree.preds[f_bb] == [b]
                && let Some(preds) = self.extract_disjunction_on_false(cond_v)
            {
                facts.push((f_bb, preds));
            }
            if tree.preds[t_bb] == [b]
                && let Some(preds) = self.extract_disjunction_on_true(cond_v)
            {
                facts.push((t_bb, preds));
            }
        }

        // 2. Collapse uniform-true select chains in dominated blocks.
        if !facts.is_empty() {
            let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
            let mut any_repl = false;
            for (dom_root, disj) in &facts {
                // Walk dominator subtree of `dom_root`.
                let mut stack = vec![*dom_root];
                while let Some(b) = stack.pop() {
                    for &c in &tree.children[b] {
                        stack.push(c);
                    }
                    for &i in &self.blocks[b].body {
                        if repl[i as usize].is_some() {
                            continue;
                        }
                        if let Some((x_val, covered)) = self.match_uniform_true_select_chain(i)
                            && disj.iter().all(|p| covered.contains(p))
                        {
                            repl[i as usize] = Some(x_val);
                            any_repl = true;
                        }
                    }
                }
            }
            if any_repl {
                for &b in &tree.order {
                    for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                        map_operands(&mut self.insts[i as usize].op, |v| resolve(&repl, v));
                    }
                    if let Some(Term::CondBr(c, t, f)) = self.blocks[b].term {
                        let nc = resolve(&repl, c);
                        if nc != c {
                            self.blocks[b].term = Some(Term::CondBr(nc, t, f));
                        }
                    }
                }
                changed = true;
            }
        }

        // 3. Flip `CondBr(xor(c, true), T, F)` -> `CondBr(c, F, T)`.
        for &b in &tree.order {
            if let Some(Term::CondBr(cond_v, t_bb, f_bb)) = self.blocks[b].term
                && let Some(inner) = self.unwrap_not(cond_v)
            {
                self.blocks[b].term = Some(Term::CondBr(inner, f_bb, t_bb));
                changed = true;
            }
        }

        // 4. Dominated diamond-phi redundant constant select collapse.
        let mut phi_repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut any_phi = false;
        for &m_bb in &tree.order {
            if tree.preds[m_bb].len() != 2 {
                continue;
            }
            let phi_set: HashSet<u32> = self.blocks[m_bb].phis.iter().copied().collect();
            if phi_set.is_empty() {
                continue;
            }
            // Walk up immediate dominators of `m_bb` (depth <= 4) to find a splitting `CondBr` block.
            let mut split_doms: Vec<(usize, V, usize, usize)> = Vec::new();
            let mut cur = tree.idom[m_bb];
            for _ in 0..4 {
                if cur == usize::MAX {
                    break;
                }
                if let Some(Term::CondBr(br_c, dt, df)) = self.blocks[cur].term
                    && dt != df
                    && tree.preds[dt] == [cur]
                    && tree.preds[df] == [cur]
                {
                    split_doms.push((cur, br_c, dt, df));
                }
                if cur == 0 {
                    break;
                }
                let p = tree.idom[cur];
                if p == cur {
                    break;
                }
                cur = p;
            }
            if split_doms.is_empty() {
                continue;
            }

            for &i in &self.blocks[m_bb].body {
                let Op::Select(cond, t_v, f_v) = self.insts[i as usize].op else {
                    continue;
                };
                let (k_is_true_arm, k_v, phi_i) = match (t_v, f_v) {
                    (V::Const(_), V::Inst(pi)) if phi_set.contains(&pi) => (true, t_v, pi),
                    (V::Inst(pi), V::Const(_)) if phi_set.contains(&pi) => (false, f_v, pi),
                    _ => continue,
                };
                let Op::Phi(inc) = &self.insts[phi_i as usize].op else {
                    continue;
                };
                if inc.len() != 2 {
                    continue;
                }
                let [(v0, p0), (v1, p1)] = [inc[0], inc[1]];
                if p0 == p1 {
                    continue;
                }

                let (base_cond, cond_neg) = match self.unwrap_not(cond) {
                    Some(inner) => (inner, true),
                    None => (cond, false),
                };

                for &(_, br_c, dt, df) in &split_doms {
                    let (br_base, br_neg) = match self.unwrap_not(br_c) {
                        Some(inner) => (inner, true),
                        None => (br_c, false),
                    };
                    if br_base != base_cond {
                        continue;
                    }
                    // Map `(p0, v0)` and `(p1, v1)` to `(true_arm_val, false_arm_val)` of `br_c`.
                    let (val_on_dt, val_on_df) =
                        if dom_check(&tree, dt, p0) && dom_check(&tree, df, p1) {
                            (v0, v1)
                        } else if dom_check(&tree, dt, p1) && dom_check(&tree, df, p0) {
                            (v1, v0)
                        } else {
                            continue;
                        };
                    // `cond == br_c` iff `cond_neg == br_neg`.
                    let effective_neg = cond_neg ^ br_neg;
                    let k_chosen_when_br_c_true = if effective_neg {
                        !k_is_true_arm
                    } else {
                        k_is_true_arm
                    };
                    let matched_val = if k_chosen_when_br_c_true {
                        val_on_dt
                    } else {
                        val_on_df
                    };
                    if self.same_const_exact(matched_val, k_v) {
                        phi_repl[i as usize] = Some(V::Inst(phi_i));
                        any_phi = true;
                        break;
                    }
                }
            }
        }
        if any_phi {
            for &b in &tree.order {
                for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                    map_operands(&mut self.insts[i as usize].op, |v| resolve(&phi_repl, v));
                }
                if let Some(Term::CondBr(c, t, f)) = self.blocks[b].term {
                    let nc = resolve(&phi_repl, c);
                    if nc != c {
                        self.blocks[b].term = Some(Term::CondBr(nc, t, f));
                    }
                }
            }
            changed = true;
        }
        changed
    }

    /// Mode 2: Control-flow-equivalent (dominates + post-dominates, same loop nest,
    /// zero intervening buffer writes, wrap-free) cross-block RO `float4` coalescing.
    fn coalesce_postdom_ro_float4(&mut self, threads: Option<[u32; 3]>) -> bool {
        let tree = self.dominator_tree();
        let n_blocks = self.blocks.len();
        if n_blocks <= 1 {
            return false;
        }
        let loops_of = compute_loops_of(self, &tree);
        let mut must_reach_cache: HashMap<(usize, usize), bool> = HashMap::new();

        let mut ro_handles = HashSet::new();
        for i in 0..self.insts.len() {
            let v = V::Inst(i as u32);
            if self.is_ro_raw_srv(v) {
                ro_handles.insert(v);
            }
        }
        if ro_handles.is_empty() {
            return false;
        }

        let mut def_bb = vec![usize::MAX; self.insts.len()];
        let mut def_pos = vec![0usize; self.insts.len()];
        let mut users: Vec<Vec<u32>> = vec![Vec::new(); self.insts.len()];
        let mut term_used = vec![false; self.insts.len()];
        let mut blk_has_write = vec![false; n_blocks];
        let mut first_write = vec![usize::MAX; n_blocks];
        let mut last_write = vec![0usize; n_blocks];

        for &b in &tree.order {
            let blk = &self.blocks[b];
            for &p in &blk.phis {
                def_bb[p as usize] = b;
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

        #[derive(Clone, Copy)]
        struct ScalarLoad {
            inst: u32,
            bb: usize,
            pos: usize,
            addr: V,
            off: u32,
        }

        // Group RO `mask=1, align=4` runtime-indexed loads by `(func_id, handle, base)`.
        let mut groups: HashMap<(u32, V, V), Vec<ScalarLoad>> = HashMap::new();
        for &b in &tree.order {
            for (pos, &i) in self.blocks[b].body.iter().enumerate() {
                let Op::Call(fid, args) = &self.insts[i as usize].op else {
                    continue;
                };
                let name = self.funcs[*fid as usize].name.as_str();
                if (name != "dx.op.rawBufferLoad.f32" && name != "dx.op.rawBufferLoad.i32")
                    || args.len() != 6
                {
                    continue;
                }
                let handle = args[1];
                if !ro_handles.contains(&handle) {
                    continue;
                }
                if !self.is_undef(args[3])
                    || self.int_value(args[4]) != Some(1)
                    || self.int_value(args[5]) != Some(4)
                {
                    continue;
                }
                // Every user of this scalar load must be `extractvalue(ld, 0)`.
                if term_used[i as usize]
                    || users[i as usize].is_empty()
                    || !users[i as usize].iter().all(|&u| {
                        matches!(self.insts[u as usize].op, Op::Extract(V::Inst(src), 0) if src == i)
                    })
                {
                    continue;
                }
                let Some((base, off)) = self.split_runtime_addr_v2(args[2], threads) else {
                    continue;
                };
                groups.entry((*fid, handle, base)).or_default().push(ScalarLoad {
                    inst: i,
                    bb: b,
                    pos,
                    addr: args[2],
                    off,
                });
            }
        }

        struct MergePlan {
            leader: ScalarLoad,
            base: V,
            base_off: u32,
            /// Existing address value for `base + base_off` dominating `leader.bb`, if any.
            existing_base_addr: Option<V>,
            /// `(orig_load_inst, lane_index 0..4)` for every load in the 4-word row (including duplicates).
            members: Vec<(u32, u32)>,
        }

        let mut plans: Vec<MergePlan> = Vec::new();
        let mut used_loads: HashSet<u32> = HashSet::new();

        let mut group_keys: Vec<(u32, V, V)> = groups.keys().copied().collect();
        group_keys.sort();
        for key in group_keys {
            let (_fid, handle, base) = key;
            let loads = groups.remove(&key).unwrap();
            if loads.len() < 4 {
                continue;
            }
            let base_ub = self.u32_bounds_with_threads(base, threads).0;
            // Collect sorted unique starting offsets `base_off`.
            let mut by_off: HashMap<u32, Vec<ScalarLoad>> = HashMap::new();
            for ld in &loads {
                by_off.entry(ld.off).or_default().push(*ld);
            }
            let mut starts: Vec<u32> = by_off.keys().copied().collect();
            starts.sort_unstable();

            for base_off in starts {
                // Must have all 4 consecutive dwords `base_off + {0, 4, 8, 12}` and prove wrap-free.
                let Some(end_off) = base_off.checked_add(12) else {
                    continue;
                };
                if base_ub.checked_add(end_off).is_none() {
                    continue;
                }
                let lane_offs = [base_off, base_off + 4, base_off + 8, base_off + 12];
                if !lane_offs.iter().all(|o| by_off.contains_key(o)) {
                    continue;
                }

                // Try finding a valid leader among all unused loads in the 4 lanes.
                let mut candidates: Vec<(u32, ScalarLoad)> = Vec::new();
                for (lane, &off) in lane_offs.iter().enumerate() {
                    for &ld in &by_off[&off] {
                        if !used_loads.contains(&ld.inst) {
                            candidates.push((lane as u32, ld));
                        }
                    }
                }
                // Pick a leader `L` that dominates every other candidate in the 4 lanes
                // and whose block is post-dominated by every other candidate's block (same loop nest).
                // Note: if multiple disjoint regions exist for the same `(base, base_off)`, restrict
                // to loads in the SAME loop nest and control-flow-equivalent to `L`.
                let mut chosen: Option<MergePlan> = None;
                for &(_l_lane, leader) in &candidates {
                    // `handle` and `base` must dominate `leader.bb` (and precede `leader.pos` if in `leader.bb`).
                    let dom_ok = |v: V| -> bool {
                        let V::Inst(vi) = v else { return true };
                        let vb = def_bb[vi as usize];
                        vb != usize::MAX
                            && (if vb == leader.bb {
                                def_pos[vi as usize] < leader.pos
                            } else {
                                dom_check(&tree, vb, leader.bb)
                            })
                    };
                    if !dom_ok(handle) || !dom_ok(base) {
                        continue;
                    }

                    // Collect all members across lanes `0..4` that are control-flow-equivalent to `leader`
                    // (leader dominates member, member post-dominates leader, same loop nest, no intervening write).
                    let mut members: Vec<(u32, u32)> = Vec::new();
                    let mut lane_hit = [false; 4];
                    let mut spans_blocks = false;
                    let mut existing_base_addr: Option<V> = None;

                    for &(lane, ld) in &candidates {
                        if ld.inst == leader.inst {
                            members.push((ld.inst, lane));
                            lane_hit[lane as usize] = true;
                            if lane == 0 {
                                existing_base_addr = Some(ld.addr);
                            }
                            continue;
                        }
                        if loops_of[ld.bb] != loops_of[leader.bb] {
                            continue;
                        }
                        let after_leader = if ld.bb == leader.bb {
                            ld.pos > leader.pos
                        } else {
                            *must_reach_cache
                                .entry((leader.bb, ld.bb))
                                .or_insert_with(|| {
                                    must_reach_same_iter(self, &tree, &loops_of, leader.bb, ld.bb)
                                })
                        };
                        if !after_leader {
                            continue;
                        }
                        if has_intervening_buf_write(
                            &tree,
                            &blk_has_write,
                            &first_write,
                            &last_write,
                            leader.bb,
                            leader.pos,
                            ld.bb,
                            ld.pos,
                        ) {
                            continue;
                        }
                        if ld.bb != leader.bb {
                            spans_blocks = true;
                        }
                        if lane == 0 && existing_base_addr.is_none() && dom_ok(ld.addr) {
                            existing_base_addr = Some(ld.addr);
                        }
                        members.push((ld.inst, lane));
                        lane_hit[lane as usize] = true;
                    }
                    // Require all 4 lanes present AND strictly cross-block (same-block is `wide_window_v2`'s job).
                    if lane_hit.iter().all(|&h| h) && spans_blocks {
                        chosen = Some(MergePlan {
                            leader,
                            base,
                            base_off,
                            existing_base_addr,
                            members,
                        });
                        break;
                    }
                }
                if let Some(plan) = chosen {
                    for &(m_inst, _) in &plan.members {
                        used_loads.insert(m_inst);
                    }
                    plans.push(plan);
                }
            }
        }

        if plans.is_empty() {
            return false;
        }

        let mask15 = self.i8(15);
        let i32t = self.int(32);
        // Track new address instructions to insert right before each `leader.inst`.
        let mut insert_before: HashMap<(usize, u32), Vec<u32>> = HashMap::new();

        for plan in plans {
            let base_addr = if let Some(addr_v) = plan.existing_base_addr {
                addr_v
            } else if plan.base_off == 0 {
                plan.base
            } else {
                let off_c = self.i32(plan.base_off);
                let add_idx = self.insts.len() as u32;
                self.insts.push(Inst {
                    ty: i32t,
                    op: Op::Bin(Bin::Add, plan.base, off_c),
                });
                insert_before
                    .entry((plan.leader.bb, plan.leader.inst))
                    .or_default()
                    .push(add_idx);
                V::Inst(add_idx)
            };

            // Widen `leader.inst` in place: `addr = base_addr`, `mask = 15`.
            if let Op::Call(_, args) = &mut self.insts[plan.leader.inst as usize].op {
                args[2] = base_addr;
                args[4] = mask15;
            }

            // Rewire every `extractvalue(member_ld, 0)` -> `extractvalue(leader.inst, lane)`.
            for &(m_inst, lane) in &plan.members {
                for &ex_u in &users[m_inst as usize] {
                    self.insts[ex_u as usize].op = Op::Extract(V::Inst(plan.leader.inst), lane);
                }
            }
        }

        // Splice any newly synthesized `base + base_off` instructions immediately before their leader.
        if !insert_before.is_empty() {
            let mut by_bb: HashMap<usize, Vec<(u32, Vec<u32>)>> = HashMap::new();
            for ((bb, leader_inst), adds) in insert_before {
                by_bb.entry(bb).or_default().push((leader_inst, adds));
            }
            for (bb, entries) in by_bb {
                let map: HashMap<u32, Vec<u32>> = entries.into_iter().collect();
                let old_body = std::mem::take(&mut self.blocks[bb].body);
                let mut new_body = Vec::with_capacity(old_body.len() + map.len());
                for inst_i in old_body {
                    if let Some(adds) = map.get(&inst_i) {
                        new_body.extend_from_slice(adds);
                    }
                    new_body.push(inst_i);
                }
                self.blocks[bb].body = new_body;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::check;
    use super::*;
    use crate::emit::bitcode::{Attr, pred};

    #[test]
    fn gather_opt_collapses_positive_channel_chains_and_diamond_phis() {
        // The positive-density control flow that `early0430/early.py` was written for.
        let mut m = Module::default();
        let i32t = m.int(32);
        let f32t = m.float();
        let void = m.void();
        let sink_ty = m.func_ty(void, vec![i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink1", sink_ty, None, false);
        let src_ty = m.func_ty(f32t, vec![i32t]);
        let _ = m.ptr(src_ty);
        let src_fn = m.function("dx.op.src", src_ty, Some(Attr::ReadNone), false);

        let b_entry = m.new_block();
        let b_pos = m.new_block();
        let b_arm_t = m.new_block();
        let b_arm_f = m.new_block();
        let b_join = m.new_block();
        let b_exit = m.new_block();

        let zf = m.f32(0);
        let mut ch = Vec::new();
        for k in 0u32..4 {
            let kc = m.i32(k);
            let v = m.call(b_entry, src_fn, vec![kc]);
            ch.push(m.cmp(b_entry, pred::OLT, zf, v));
        }
        let t1 = m.bool(true);
        let f1 = m.bool(false);
        // `skip = select(ch0, false, select(ch1, false, select(ch2, false, xor(ch3, true))))`
        let s0 = m.bin(b_entry, Bin::Xor, ch[3], t1);
        let s1 = m.select(b_entry, ch[2], f1, s0);
        let s2 = m.select(b_entry, ch[1], f1, s1);
        let skip = m.select(b_entry, ch[0], f1, s2);
        m.terminate(b_entry, Term::CondBr(skip, b_exit, b_pos));

        // Inside `b_pos` (where `OR(ch0..ch3) == true`), build negated gate chain!
        let c4 = m.i32(4);
        let qv = m.call(b_pos, src_fn, vec![c4]);
        let local_p = m.cmp(b_pos, pred::OLT, zf, qv);
        let not_p = m.bin(b_pos, Bin::Xor, local_p, t1);
        let g0 = m.select(b_pos, ch[3], not_p, t1);
        let g1 = m.select(b_pos, ch[2], not_p, g0);
        let g2 = m.select(b_pos, ch[1], not_p, g1);
        let g3 = m.select(b_pos, ch[0], not_p, g2);
        // Original: `br i1 g3, label b_arm_f (skip/zero), label b_arm_t (compute)`.
        m.terminate(b_pos, Term::CondBr(g3, b_arm_f, b_arm_t));

        let computed = m.i32(42);
        let zero = m.i32(0);
        m.terminate(b_arm_f, Term::Br(b_join));
        m.terminate(b_arm_t, Term::Br(b_join));

        // 7th chain (`and(ch3, not_p)` + 3 selects) + redundant zero-select over diamond phi!
        let phi_v = m.phi(b_join, i32t);
        m.set_phi(phi_v, vec![(zero, b_arm_f), (computed, b_arm_t)]);
        let a0 = m.bin(b_join, Bin::And, ch[3], not_p);
        let a1 = m.select(b_join, ch[2], not_p, a0);
        let a2 = m.select(b_join, ch[1], not_p, a1);
        let a3 = m.select(b_join, ch[0], not_p, a2);
        let red_sel = m.select(b_join, a3, zero, phi_v);
        let _ = m.call(b_join, sink_fn, vec![red_sel]);
        m.terminate(b_join, Term::Br(b_exit));
        m.terminate(b_exit, Term::Ret);

        assert!(m.gather_opt(1, None));
        // `b_pos` branch should be flipped to `CondBr(local_p, b_arm_t, b_arm_f)`.
        match m.blocks[b_pos].term {
            Some(Term::CondBr(c, tb, fb)) => {
                assert_eq!(c, local_p);
                assert_eq!(tb, b_arm_t);
                assert_eq!(fb, b_arm_f);
            }
            other => panic!("unexpected terminator: {other:?}"),
        }
        // `sink_fn` in `b_join` should now consume `phi_v` directly (all 10 redundant ops dead!).
        assert_eq!(m.blocks[b_join].body.len(), 1);
        let Op::Call(_, args) = &m.insts[m.blocks[b_join].body[0] as usize].op else {
            unreachable!()
        };
        assert_eq!(args[0], phi_v);
        check::ssa(&m).expect("gather_opt mode 1 must preserve valid SSA");
    }

    #[test]
    fn gather_opt_preserves_incomplete_disjunction_and_signed_zero_diamond() {
        let mut m = Module::default();
        let f32t = m.float();
        let void = m.void();
        let sink_ty = m.func_ty(void, vec![f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sinkf", sink_ty, None, false);
        let src_ty = m.func_ty(f32t, vec![]);
        let _ = m.ptr(src_ty);
        let src_fn = m.function("dx.op.srcf", src_ty, Some(Attr::ReadNone), false);

        let b0 = m.new_block();
        let b_pos = m.new_block();
        let b_t = m.new_block();
        let b_f = m.new_block();
        let b_join = m.new_block();
        let b_exit = m.new_block();

        let zf = m.f32(0);
        let neg_zf = m.f32(0x8000_0000);
        let x0 = m.call(b0, src_fn, vec![]);
        let x1 = m.call(b0, src_fn, vec![]);
        let c0 = m.cmp(b0, pred::OLT, zf, x0);
        let c1 = m.cmp(b0, pred::OLT, zf, x1);
        let t1 = m.bool(true);
        let f1 = m.bool(false);
        let s0 = m.bin(b0, Bin::Xor, c1, t1);
        let skip = m.select(b0, c0, f1, s0);
        m.terminate(b0, Term::CondBr(skip, b_exit, b_pos));

        // Incomplete chain (only checks `c0`, misses `c1`) must NOT collapse!
        let p = m.cmp(b_pos, pred::OLT, zf, x0);
        let incomplete = m.select(b_pos, c0, p, t1);
        m.terminate(b_pos, Term::CondBr(incomplete, b_t, b_f));
        m.terminate(b_t, Term::Br(b_join));
        m.terminate(b_f, Term::Br(b_join));

        // Diamond phi has `-0.0` on `b_t`, select has `+0.0` on `b_t`: must NOT collapse!
        let phi_v = m.phi(b_join, f32t);
        m.set_phi(phi_v, vec![(neg_zf, b_t), (x1, b_f)]);
        let sel = m.select(b_join, incomplete, zf, phi_v);
        let _ = m.call(b_join, sink_fn, vec![sel]);
        m.terminate(b_join, Term::Br(b_exit));
        m.terminate(b_exit, Term::Ret);

        assert!(!m.gather_opt(1, None));
    }

    #[test]
    fn gather_opt_mode2_coalesces_postdom_cross_block_float4_row3() {
        // Mirrors `early0430/six.py` Row 3: leader in `b_a` is lane w (+12), lanes x/y/z + duplicate w
        // live in post-dominated `b_b` and `b_c` across an inner diamond!
        let mut m = Module::default();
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
        let tid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function("dx.op.threadIdInGroup.i32", tid_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![f32t, f32t, f32t, f32t, f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink5", sink_ty, None, false);

        let b_a = m.new_block();
        let b_side = m.new_block();
        let b_b = m.new_block();
        let b_c = m.new_block();

        let raw_h = m.undef(handle_ty);
        let p0 = m.i32(11);
        let p1 = m.i32(0);
        let props = m.aggregate(props_ty, &[p0, p1]);
        let c216 = m.i32(216);
        let h = m.call(b_a, ann_fn, vec![c216, raw_h, props]);
        let c95 = m.i32(95);
        let z = m.i32(0);
        let tid = m.call(b_a, tid_fn, vec![c95, z]); // bounded in 0..31 under threads=[32,1,1]
        let c4 = m.i32(4);
        let base = m.bin(b_a, Bin::Shl, tid, c4); // max 31*16 = 496 -> wrap-free!

        let op139 = m.i32(139);
        let undef = m.undef(i32t);
        let m1 = m.i8(1);
        let a4 = m.i32(4);
        let c32 = m.i32(32);
        let row_base = m.bin(b_a, Bin::Add, base, c32);
        let c12 = m.i32(12);
        let addr_w = m.bin(b_a, Bin::Add, row_base, c12);
        // Leader in `b_a` is lane 3 (+12)!
        let ld_w0 = m.call(b_a, raw_fn, vec![op139, h, addr_w, undef, m1, a4]);
        let ex_w0 = m.extract(b_a, ld_w0, 0);
        let cond = m.cmp(b_a, pred::NE, tid, z);
        m.terminate(b_a, Term::CondBr(cond, b_side, b_b));
        m.terminate(b_side, Term::Br(b_b));

        // `b_b` post-dominates `b_a`: loads lane 1 (+4) and duplicate lane 3 (+12).
        let addr_y = m.bin(b_b, Bin::Add, row_base, c4);
        let ld_y = m.call(b_b, raw_fn, vec![op139, h, addr_y, undef, m1, a4]);
        let ex_y = m.extract(b_b, ld_y, 0);
        let ld_w1 = m.call(b_b, raw_fn, vec![op139, h, addr_w, undef, m1, a4]);
        let ex_w1 = m.extract(b_b, ld_w1, 0);
        m.terminate(b_b, Term::Br(b_c));

        // `b_c` post-dominates `b_a`: loads lane 0 (+0) and lane 2 (+8).
        let ld_x = m.call(b_c, raw_fn, vec![op139, h, row_base, undef, m1, a4]);
        let ex_x = m.extract(b_c, ld_x, 0);
        let c8 = m.i32(8);
        let addr_z = m.bin(b_c, Bin::Add, row_base, c8);
        let ld_z = m.call(b_c, raw_fn, vec![op139, h, addr_z, undef, m1, a4]);
        let ex_z = m.extract(b_c, ld_z, 0);
        let _ = m.call(b_c, sink_fn, vec![ex_x, ex_y, ex_z, ex_w0, ex_w1]);
        m.terminate(b_c, Term::Ret);

        assert!(m.gather_opt(2, Some([32, 1, 1])));
        // All 5 scalar loads across 3 blocks must collapse into 1 `mask=15` load in `b_a`!
        let mut raw_loads = Vec::new();
        for (bi, blk) in m.blocks.iter().enumerate() {
            for &i in &blk.body {
                if let Op::Call(f, args) = &m.insts[i as usize].op
                    && m.funcs[*f as usize].name == "dx.op.rawBufferLoad.f32"
                {
                    raw_loads.push((bi, i, m.int_value(args[4]), args[2]));
                }
            }
        }
        assert_eq!(raw_loads.len(), 1);
        assert_eq!(raw_loads[0].0, b_a);
        assert_eq!(raw_loads[0].2, Some(15));
        assert_eq!(raw_loads[0].3, row_base);
        check::ssa(&m).expect("gather_opt mode 2 must preserve valid SSA");
    }

    #[test]
    fn gather_opt_mode2_skips_non_postdominated_branch() {
        let mut m = Module::default();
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
        let tid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function("dx.op.threadIdInGroup.i32", tid_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![f32t, f32t, f32t, f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink4", sink_ty, None, false);

        let b_a = m.new_block();
        let b_cond = m.new_block();
        let b_exit = m.new_block();

        let raw_h = m.undef(handle_ty);
        let p0 = m.i32(11);
        let p1 = m.i32(0);
        let props = m.aggregate(props_ty, &[p0, p1]);
        let c216 = m.i32(216);
        let h = m.call(b_a, ann_fn, vec![c216, raw_h, props]);
        let c95 = m.i32(95);
        let z = m.i32(0);
        let tid = m.call(b_a, tid_fn, vec![c95, z]);
        let c4 = m.i32(4);
        let base = m.bin(b_a, Bin::Shl, tid, c4);
        let op139 = m.i32(139);
        let undef = m.undef(i32t);
        let m1 = m.i8(1);
        let a4 = m.i32(4);
        let ld0 = m.call(b_a, raw_fn, vec![op139, h, base, undef, m1, a4]);
        let ex0 = m.extract(b_a, ld0, 0);
        let cond = m.cmp(b_a, pred::NE, tid, z);
        // `b_cond` does NOT post-dominate `b_a` (b_a can jump straight to b_exit)!
        m.terminate(b_a, Term::CondBr(cond, b_cond, b_exit));

        let a1 = m.bin(b_cond, Bin::Add, base, c4);
        let c8 = m.i32(8);
        let a2 = m.bin(b_cond, Bin::Add, base, c8);
        let c12 = m.i32(12);
        let a3 = m.bin(b_cond, Bin::Add, base, c12);
        let ld1 = m.call(b_cond, raw_fn, vec![op139, h, a1, undef, m1, a4]);
        let ex1 = m.extract(b_cond, ld1, 0);
        let ld2 = m.call(b_cond, raw_fn, vec![op139, h, a2, undef, m1, a4]);
        let ex2 = m.extract(b_cond, ld2, 0);
        let ld3 = m.call(b_cond, raw_fn, vec![op139, h, a3, undef, m1, a4]);
        let ex3 = m.extract(b_cond, ld3, 0);
        let _ = m.call(b_cond, sink_fn, vec![ex0, ex1, ex2, ex3]);
        m.terminate(b_cond, Term::Br(b_exit));
        m.terminate(b_exit, Term::Ret);

        assert!(!m.gather_opt(2, Some([32, 1, 1])));
    }

    #[test]
    fn gather_opt_mode2_skips_loop_continue_backedge() {
        // Counterexample: `b_hdr -> b_leader -> CondBr(skip, b_hdr, b_late); b_late -> CondBr(done, b_exit, b_hdr)`.
        // `b_late` post-dominates `b_leader` globally and shares loop `[b_hdr]`, yet `skip == true`
        // loops back to `b_hdr` WITHOUT executing `b_late` in the same iteration! Must NOT hoist!
        let mut m = Module::default();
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
        let tid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function("dx.op.threadIdInGroup.i32", tid_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![f32t, f32t, f32t, f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink4", sink_ty, None, false);

        let b_entry = m.new_block();
        let b_hdr = m.new_block();
        let b_leader = m.new_block();
        let b_late = m.new_block();
        let b_exit = m.new_block();

        let raw_h = m.undef(handle_ty);
        let p0 = m.i32(11);
        let p1 = m.i32(0);
        let props = m.aggregate(props_ty, &[p0, p1]);
        let c216 = m.i32(216);
        let h = m.call(b_entry, ann_fn, vec![c216, raw_h, props]);
        let c95 = m.i32(95);
        let z = m.i32(0);
        let tid = m.call(b_entry, tid_fn, vec![c95, z]);
        let c4 = m.i32(4);
        let base = m.bin(b_entry, Bin::Shl, tid, c4);
        m.terminate(b_entry, Term::Br(b_hdr));

        let phi_i = m.phi(b_hdr, i32t);
        m.terminate(b_hdr, Term::Br(b_leader));

        let op139 = m.i32(139);
        let undef = m.undef(i32t);
        let m1 = m.i8(1);
        let a4 = m.i32(4);
        let ld0 = m.call(b_leader, raw_fn, vec![op139, h, base, undef, m1, a4]);
        let ex0 = m.extract(b_leader, ld0, 0);
        let one = m.i32(1);
        let next_skip = m.bin(b_leader, Bin::Add, phi_i, one);
        let skip = m.cmp(b_leader, pred::EQ, phi_i, z);
        // `continue` backedge to `b_hdr` when `skip == true`!
        m.terminate(b_leader, Term::CondBr(skip, b_hdr, b_late));

        let a1 = m.bin(b_late, Bin::Add, base, c4);
        let c8 = m.i32(8);
        let a2 = m.bin(b_late, Bin::Add, base, c8);
        let c12 = m.i32(12);
        let a3 = m.bin(b_late, Bin::Add, base, c12);
        let ld1 = m.call(b_late, raw_fn, vec![op139, h, a1, undef, m1, a4]);
        let ex1 = m.extract(b_late, ld1, 0);
        let ld2 = m.call(b_late, raw_fn, vec![op139, h, a2, undef, m1, a4]);
        let ex2 = m.extract(b_late, ld2, 0);
        let ld3 = m.call(b_late, raw_fn, vec![op139, h, a3, undef, m1, a4]);
        let ex3 = m.extract(b_late, ld3, 0);
        let _ = m.call(b_late, sink_fn, vec![ex0, ex1, ex2, ex3]);
        let lim = m.i32(4);
        let done = m.cmp(b_late, pred::IUGE, next_skip, lim);
        m.set_phi(phi_i, vec![(z, b_entry), (next_skip, b_leader), (next_skip, b_late)]);
        m.terminate(b_late, Term::CondBr(done, b_exit, b_hdr));
        m.terminate(b_exit, Term::Ret);

        assert!(!m.gather_opt(2, Some([32, 1, 1])));
    }

    #[test]
    fn gather_opt_mode2_skips_non_exiting_sibling_arm() {
        // `b_a -> CondBr(c, b_b, b_inf); b_inf -> b_inf`: `b_b` is NOT guaranteed to run!
        let mut m = Module::default();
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
        let tid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function("dx.op.threadIdInGroup.i32", tid_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![f32t, f32t, f32t, f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink4", sink_ty, None, false);

        let b_a = m.new_block();
        let b_inf = m.new_block();
        let b_b = m.new_block();

        let raw_h = m.undef(handle_ty);
        let p0 = m.i32(11);
        let p1 = m.i32(0);
        let props = m.aggregate(props_ty, &[p0, p1]);
        let c216 = m.i32(216);
        let h = m.call(b_a, ann_fn, vec![c216, raw_h, props]);
        let c95 = m.i32(95);
        let z = m.i32(0);
        let tid = m.call(b_a, tid_fn, vec![c95, z]);
        let c4 = m.i32(4);
        let base = m.bin(b_a, Bin::Shl, tid, c4);
        let op139 = m.i32(139);
        let undef = m.undef(i32t);
        let m1 = m.i8(1);
        let a4 = m.i32(4);
        let ld0 = m.call(b_a, raw_fn, vec![op139, h, base, undef, m1, a4]);
        let ex0 = m.extract(b_a, ld0, 0);
        let cond = m.cmp(b_a, pred::NE, tid, z);
        m.terminate(b_a, Term::CondBr(cond, b_b, b_inf));
        m.terminate(b_inf, Term::Br(b_inf));

        let a1 = m.bin(b_b, Bin::Add, base, c4);
        let c8 = m.i32(8);
        let a2 = m.bin(b_b, Bin::Add, base, c8);
        let c12 = m.i32(12);
        let a3 = m.bin(b_b, Bin::Add, base, c12);
        let ld1 = m.call(b_b, raw_fn, vec![op139, h, a1, undef, m1, a4]);
        let ex1 = m.extract(b_b, ld1, 0);
        let ld2 = m.call(b_b, raw_fn, vec![op139, h, a2, undef, m1, a4]);
        let ex2 = m.extract(b_b, ld2, 0);
        let ld3 = m.call(b_b, raw_fn, vec![op139, h, a3, undef, m1, a4]);
        let ex3 = m.extract(b_b, ld3, 0);
        let _ = m.call(b_b, sink_fn, vec![ex0, ex1, ex2, ex3]);
        m.terminate(b_b, Term::Ret);

        assert!(!m.gather_opt(2, Some([32, 1, 1])));
    }

    #[test]
    fn gather_opt_mode3_threads_empty_density_zero_join_to_alt() {
        // Mirrors `SKY116` / `early0430/zero.py`: empty `b_skip` feeds `+0.0` into `b_join`
        // whose pure `ftz` + `FMax` + `Saturate` + `legacy_mul` chain always outputs `+0.0`!
        let mut m = Module::default();
        let i32t = m.int(32);
        let f32t = m.float();
        let void = m.void();
        let src_ty = m.func_ty(f32t, vec![i32t]);
        let _ = m.ptr(src_ty);
        let src_fn = m.function("dx.op.src", src_ty, Some(Attr::ReadNone), false);
        let un_ty = m.func_ty(f32t, vec![i32t, f32t]);
        let _ = m.ptr(un_ty);
        let un_fn = m.function("dx.op.unary.f32", un_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![f32t, f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink2", sink_ty, None, false);

        let b_entry = m.new_block();
        let b_mid = m.new_block();
        let b_alt = m.new_block();
        let b_skip = m.new_block();
        let b_comp = m.new_block();
        let b_join = m.new_block();
        let b_out = m.new_block();

        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c6 = m.i32(6);
        let c7 = m.i32(7);
        let z0 = m.f32(0);
        let min_p = m.f32(0x0080_0000);
        let x = m.call(b_entry, src_fn, vec![c0]);
        let ext = m.call(b_entry, src_fn, vec![c1]); // may be NaN/Inf!
        let c_a = m.cmp(b_entry, pred::OLT, z0, x);
        m.terminate(b_entry, Term::CondBr(c_a, b_mid, b_alt));

        let c_b = m.cmp(b_mid, pred::OLT, z0, ext);
        m.terminate(b_mid, Term::CondBr(c_b, b_comp, b_skip));

        m.terminate(b_alt, Term::Br(b_out));
        m.terminate(b_skip, Term::Br(b_join));
        let dense = m.bin(b_comp, Bin::Add, x, ext);
        m.terminate(b_comp, Term::Br(b_join));

        let phi_in = m.phi(b_join, f32t);
        m.set_phi(phi_in, vec![(z0, b_skip), (dense, b_comp)]);
        let sat = m.call(b_join, un_fn, vec![c7, phi_in]);
        let fa = m.call(b_join, un_fn, vec![c6, sat]);
        let m5z_sat = m.cmp(b_join, pred::OLT, fa, min_p);
        let fa_ext = m.call(b_join, un_fn, vec![c6, ext]);
        let m5z_ext = m.cmp(b_join, pred::OLT, fa_ext, min_p);
        let guard = m.bin(b_join, Bin::Or, m5z_sat, m5z_ext);
        let raw_mul = m.bin(b_join, Bin::Mul, sat, ext);
        let lmul = m.select(b_join, guard, z0, raw_mul);
        m.terminate(b_join, Term::Br(b_out));

        let out_p0 = m.phi(b_out, f32t);
        let out_p1 = m.phi(b_out, f32t);
        m.set_phi(out_p0, vec![(z0, b_alt), (sat, b_join)]);
        m.set_phi(out_p1, vec![(z0, b_alt), (lmul, b_join)]);
        let _ = m.call(b_out, sink_fn, vec![out_p0, out_p1]);
        m.terminate(b_out, Term::Ret);

        // Mode 4 (bounds-on degraded mode) must ALSO run zero-edge jump-threading!
        assert!(m.gather_opt(4, None));
        assert!(matches!(m.blocks[b_skip].term, Some(Term::Br(t)) if t == b_alt));
        check::ssa(&m).expect("gather_opt mode 3/4 zero-edge thread must preserve valid SSA");
    }

    #[test]
    fn gather_opt_mode3_rejects_neg_zero_and_non_zero_output() {
        let mut m = Module::default();
        let i32t = m.int(32);
        let f32t = m.float();
        let void = m.void();
        let src_ty = m.func_ty(f32t, vec![i32t]);
        let _ = m.ptr(src_ty);
        let src_fn = m.function("dx.op.src", src_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink1", sink_ty, None, false);

        let b_entry = m.new_block();
        let b_mid = m.new_block();
        let b_alt = m.new_block();
        let b_skip = m.new_block();
        let b_comp = m.new_block();
        let b_join = m.new_block();
        let b_out = m.new_block();

        let c0 = m.i32(0);
        let z0 = m.f32(0);
        let neg_z0 = m.f32(0x8000_0000);
        let x = m.call(b_entry, src_fn, vec![c0]);
        let c_a = m.cmp(b_entry, pred::OLT, z0, x);
        m.terminate(b_entry, Term::CondBr(c_a, b_mid, b_alt));
        m.terminate(b_mid, Term::CondBr(c_a, b_comp, b_skip));
        m.terminate(b_alt, Term::Br(b_out));
        m.terminate(b_skip, Term::Br(b_join));
        m.terminate(b_comp, Term::Br(b_join));

        // `-0.0` on `b_skip` must NOT redirect to `b_alt` (`+0.0`)!
        let phi_in = m.phi(b_join, f32t);
        m.set_phi(phi_in, vec![(neg_z0, b_skip), (x, b_comp)]);
        m.terminate(b_join, Term::Br(b_out));

        let out_p = m.phi(b_out, f32t);
        m.set_phi(out_p, vec![(z0, b_alt), (phi_in, b_join)]);
        let _ = m.call(b_out, sink_fn, vec![out_p]);
        m.terminate(b_out, Term::Ret);

        assert!(!m.gather_opt(3, None));
        assert!(matches!(m.blocks[b_skip].term, Some(Term::Br(t)) if t == b_join));
    }

    #[test]
    fn gather_opt_mode5_hoists_invariant_alu_with_spill_cap_and_sinks_sample_level() {
        // Tests both `V9-3B` (dedicated-preheader pure-ALU LICM) and `V9-3C`
        // (explicit-LOD `sampleLevel` + extracts + coord ALU sunk into unique-pred arm).
        let mut m = Module::default();
        let i32t = m.int(32);
        let f32t = m.float();
        let void = m.void();
        let i8t = m.int(8);
        let i8p = m.ptr(i8t);
        let handle_ty = m.named_struct("dx.types.Handle", vec![i8p]);
        let res_ret = m.named_struct("dx.types.ResRet.f32", vec![f32t, f32t, f32t, f32t, i32t]);

        let src_ty = m.func_ty(f32t, vec![i32t]);
        let _ = m.ptr(src_ty);
        let src_fn = m.function("dx.op.src", src_ty, Some(Attr::ReadNone), false);
        let hsrc_ty = m.func_ty(handle_ty, vec![i32t]);
        let _ = m.ptr(hsrc_ty);
        let hsrc_fn = m.function("dx.op.hsrc", hsrc_ty, Some(Attr::ReadNone), false);
        let samp_ty = m.func_ty(
            res_ret,
            vec![i32t, handle_ty, handle_ty, f32t, f32t, f32t, f32t, i32t, i32t, i32t, f32t],
        );
        let _ = m.ptr(samp_ty);
        let samp_fn = m.function("dx.op.sampleLevel.f32", samp_ty, Some(Attr::ReadOnly), false);
        let sink_ty = m.func_ty(void, vec![f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink1", sink_ty, None, false);

        let b_pre = m.new_block();
        let b_hdr = m.new_block();
        let b_arm = m.new_block();
        let b_join = m.new_block();
        let b_exit = m.new_block();

        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c62 = m.i32(62);
        let z0 = m.f32(0);
        let one = m.f32(1.0f32.to_bits());
        let two = m.f32(2.0f32.to_bits());
        let inv_a = m.call(b_pre, src_fn, vec![c0]);
        let inv_b = m.call(b_pre, src_fn, vec![c1]);
        let tex_h = m.call(b_pre, hsrc_fn, vec![c0]);
        let smp_h = m.call(b_pre, hsrc_fn, vec![c1]);
        m.terminate(b_pre, Term::Br(b_hdr));

        // Loop header: invariant `inv_sum = (inv_a + inv_b) * 2.0`, PLUS a `sampleLevel`
        // only consumed inside `b_arm`!
        let acc = m.phi(b_hdr, f32t);
        let inv_add = m.bin(b_hdr, Bin::Add, inv_a, inv_b);
        let inv_mul = m.bin(b_hdr, Bin::Mul, inv_add, two);
        let u_coord = m.bin(b_hdr, Bin::Add, acc, inv_mul);
        let tex_call = m.call(
            b_hdr,
            samp_fn,
            vec![c62, tex_h, smp_h, u_coord, z0, z0, z0, c0, c0, c0, z0],
        );
        let tex_x = m.extract(b_hdr, tex_call, 0);
        let cond = m.cmp(b_hdr, pred::OGT, acc, z0);
        m.terminate(b_hdr, Term::CondBr(cond, b_arm, b_join));

        let arm_val = m.bin(b_arm, Bin::Add, acc, tex_x);
        m.terminate(b_arm, Term::Br(b_join));

        let next_acc = m.phi(b_join, f32t);
        m.set_phi(next_acc, vec![(arm_val, b_arm), (acc, b_hdr)]);
        let keep_going = m.cmp(b_join, pred::OLT, next_acc, one);
        m.terminate(b_join, Term::CondBr(keep_going, b_hdr, b_exit));
        m.set_phi(acc, vec![(z0, b_pre), (next_acc, b_join)]);

        let _ = m.call(b_exit, sink_fn, vec![next_acc]);
        m.terminate(b_exit, Term::Ret);

        let V::Inst(inv_add_i) = inv_add else { unreachable!() };
        let V::Inst(inv_mul_i) = inv_mul else { unreachable!() };
        let V::Inst(tex_call_i) = tex_call else { unreachable!() };
        let V::Inst(tex_x_i) = tex_x else { unreachable!() };

        // Mode 6 (bounds-on degraded Mode 5) runs BOTH LICM and arm sinking!
        assert!(m.gather_opt(6, None));
        assert!(m.blocks[b_pre].body.contains(&inv_add_i), "inv_add must hoist to preheader");
        assert!(m.blocks[b_pre].body.contains(&inv_mul_i), "inv_mul must hoist to preheader");
        assert!(!m.blocks[b_hdr].body.contains(&tex_call_i), "sampleLevel must sink out of header");
        assert!(m.blocks[b_arm].body.contains(&tex_call_i), "sampleLevel must land in b_arm");
        assert!(m.blocks[b_arm].body.contains(&tex_x_i), "extract must land in b_arm");
        check::ssa(&m).expect("gather_opt mode 5/6 must preserve valid SSA");
    }

    #[test]
    fn gather_opt_mode5_rejects_int_div_licm_and_sink_past_uav_write() {
        // Soundness guards:
        // 1. Integer `SDiv` inside loop must NOT hoist (avoid potential div-by-0 speculation).
        // 2. `sampleLevel` followed by a UAV write before `CondBr` must NOT sink past the write!
        let mut m = Module::default();
        let i32t = m.int(32);
        let f32t = m.float();
        let void = m.void();
        let i8t = m.int(8);
        let i8p = m.ptr(i8t);
        let handle_ty = m.named_struct("dx.types.Handle", vec![i8p]);
        let res_ret = m.named_struct("dx.types.ResRet.f32", vec![f32t, f32t, f32t, f32t, i32t]);

        let isrc_ty = m.func_ty(i32t, vec![i32t]);
        let _ = m.ptr(isrc_ty);
        let isrc_fn = m.function("dx.op.isrc", isrc_ty, Some(Attr::ReadNone), false);
        let hsrc_ty = m.func_ty(handle_ty, vec![i32t]);
        let _ = m.ptr(hsrc_ty);
        let hsrc_fn = m.function("dx.op.hsrc", hsrc_ty, Some(Attr::ReadNone), false);
        let samp_ty = m.func_ty(
            res_ret,
            vec![i32t, handle_ty, handle_ty, f32t, f32t, f32t, f32t, i32t, i32t, i32t, f32t],
        );
        let _ = m.ptr(samp_ty);
        let samp_fn = m.function("dx.op.sampleLevel.f32", samp_ty, Some(Attr::ReadOnly), false);
        let barrier_ty = m.func_ty(void, vec![i32t]);
        let _ = m.ptr(barrier_ty);
        let barrier_fn = m.function("dx.op.barrier", barrier_ty, None, false);
        let sink_ty = m.func_ty(void, vec![i32t, f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink2", sink_ty, None, false);

        let b_pre = m.new_block();
        let b_hdr = m.new_block();
        let b_arm = m.new_block();
        let b_exit = m.new_block();

        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c62 = m.i32(62);
        let z0 = m.f32(0);
        let num = m.call(b_pre, isrc_fn, vec![c0]);
        let den = m.call(b_pre, isrc_fn, vec![c1]);
        let tex_h = m.call(b_pre, hsrc_fn, vec![c0]);
        let smp_h = m.call(b_pre, hsrc_fn, vec![c1]);
        m.terminate(b_pre, Term::Br(b_hdr));

        let idx = m.phi(b_hdr, i32t);
        let q = m.bin(b_hdr, Bin::SDiv, num, den); // int sdiv: MUST NOT hoist!
        let tex_call = m.call(
            b_hdr,
            samp_fn,
            vec![c62, tex_h, smp_h, z0, z0, z0, z0, c0, c0, c0, z0],
        );
        let tex_x = m.extract(b_hdr, tex_call, 0);
        let _ = m.call(b_hdr, barrier_fn, vec![c1]); // side-effect barrier blocks sinking!
        let cond = m.cmp(b_hdr, pred::NE, idx, c0);
        m.terminate(b_hdr, Term::CondBr(cond, b_arm, b_exit));

        let _ = m.call(b_arm, sink_fn, vec![q, tex_x]);
        let next_idx = m.bin(b_arm, Bin::Add, idx, c1);
        m.terminate(b_arm, Term::Br(b_hdr));
        m.set_phi(idx, vec![(c0, b_pre), (next_idx, b_arm)]);

        m.terminate(b_exit, Term::Ret);

        let V::Inst(q_i) = q else { unreachable!() };
        let V::Inst(tex_call_i) = tex_call else { unreachable!() };
        assert!(!m.gather_opt(5, None));
        assert!(m.blocks[b_hdr].body.contains(&q_i), "int sdiv must stay in loop");
        assert!(m.blocks[b_hdr].body.contains(&tex_call_i), "sampleLevel must not cross barrier");
    }
}
