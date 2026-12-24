//! Mac (`WINMAC_M5_SKIN_UNORM8=1`, `emit::Options::m5_skin_unorm8`):
//! Strictly 0-ULP bit-exact structural SSA generalization of `skin0457` (`flags` mode)
//! for normalized `u8` / `u16` vertex-skinning weight sums across both compute
//! (people, including one shader where scheduled FMAs separate
//! `select` and `fdiv`) and mesh shaders.
//!
//! Pattern matched structurally via SSA def-use (no instruction-offset assumptions):
//! - `sum_v` = finite `fadd` tree of `2..=16` distinct `uitofp(b_k)` leaves where each
//!   `b_k` is a bounded unsigned integer in `0..=0xFFFF` (`and _, mask <= 0xFFFF`,
//!   `lshr _, shift >= 16`, or `dx.op.tertiary.i32(52 [UBfe], width <= 16, ...)`).
//!   Because `sum_v <= 16 * 65535 = 1_048_560 < 2^24`, every partial and total sum is
//!   exact in binary32 and `sum_v == +0.0` iff every `b_k == 0`.
//! - `raw_den = fmul(sc, sum_v)` for a positive normal constant `sc` in `[2^-63, 2^62)`
//!   (e.g. `1.0 / 255.0 = 0x3b808081`), kept intact (zero ULP drift from cancelling `sc`).
//! - `inv = fdiv(1.0, den)` where `den` is `raw_den` or `legacy_mul(sc, sum_v)`.
//! - Every user of `inv` is either:
//!   - `FAbs(inv)` used only by `fcmp olt _, 2^-126` (`m5z`), or
//!   - `prod_k = fmul(scaled_k, inv)` (`scaled_k` = `fmul(sc, leaf_k)` or `legacy_mul`)
//!     whose sole user is a `legacy_mul` select `sel_k`.
//!
//! Rewrite (0-ULP bit-exact for all `u8`/`u16` inputs, including all-zero weights):
//! 1. Insert `is_zero = fcmp oeq sum_v, +0.0` and `safe_denom = select is_zero, 1.0, raw_den`
//!    immediately before `inv`, and point `inv`'s divisor to `safe_denom`.
//!    - When `sum_v > 0`: `safe_denom == raw_den` bit-exact; `inv` and every `prod_k` are
//!      bit-exact and non-zero weights are `>= 1 / (16 * 65535) >> 2^-126` (`m5z == false`).
//!    - When `sum_v == 0`: every `b_k == 0`, so `scaled_k == +0.0` and `(+0.0) * 1.0 == +0.0`,
//!      bit-identical to `legacy_mul(+0.0, +Inf) == +0.0` without triggering GPU div-by-zero.
//! 2. Replace every `sel_k` with `prod_k` (dropping all per-weight `legacy_mul` guards).
//! 3. Rewrite downstream weight zero/non-zero predicates on `sel_k` directly to integer
//!    compares on `b_k` (`skin0457` `flags` mode):
//!    - `fcmp olt FAbs(w_k), 2^-126` -> `icmp eq i32 b_k, 0`
//!    - `(0.0 < w_k) || (0.0 > w_k)` / `w_k > 0.0` / `w_k != 0.0` -> `icmp ne i32 b_k, 0`
//!    - `w_k == 0.0` / `w_k <= 0.0` -> `icmp eq i32 b_k, 0`
//! 4. Run `drop_dead()` to erase dead `FAbs`, `fcmp`, `or`, and `select` chains.

use std::collections::{HashMap, HashSet};

use super::super::{Bin, Cast, Const, Module, Op, Term, TypeDef, V, for_each_operand, pred};
use super::{map_operands, resolve};

/// LLVM `fcmp one` predicate value (not exposed as a named constant in `pred`).
const FCMP_ONE: u8 = 6;

impl Module {
    fn su_float_const_bits(&self, v: V) -> Option<u32> {
        let V::Const(ci) = v else { return None };
        match self.consts[ci as usize].1 {
            Const::Float(bits) => Some(bits),
            _ => None,
        }
    }

    fn su_is_zero_float_const(&self, v: V) -> bool {
        self.su_float_const_bits(v)
            .is_some_and(|bits| (bits & 0x7FFF_FFFF) == 0)
    }

    fn su_is_m5z_input(&self, cond: V) -> Option<V> {
        let V::Inst(ci) = cond else { return None };
        let Op::Cmp(pred::OLT, lhs, rhs) = self.insts[ci as usize].op else {
            return None;
        };
        if self.su_float_const_bits(rhs) != Some(0x0080_0000) {
            return None;
        }
        let V::Inst(li) = lhs else { return None };
        if let Op::Call(fid, args) = &self.insts[li as usize].op
            && self.funcs[*fid as usize].name == "dx.op.unary.f32"
            && args.first().and_then(|&a| self.int_value(a)) == Some(6)
        {
            return args.get(1).copied();
        }
        None
    }

    /// Matches `select(or(m5z(a), m5z(b)), +0.0, fmul(a, b))` or `select(m5z(x), +0.0, fmul(a, b))`.
    /// Returns the underlying `fmul` instruction value `V`.
    fn su_match_legacy_mul(&self, idx: u32) -> Option<V> {
        let Op::Select(cond, t_v, f_v) = self.insts[idx as usize].op else {
            return None;
        };
        if self.su_float_const_bits(t_v) != Some(0) {
            return None;
        }
        let V::Inst(fi) = f_v else { return None };
        let Op::Bin(Bin::Mul, a, b) = self.insts[fi as usize].op else {
            return None;
        };
        if self.types[self.insts[fi as usize].ty.0 as usize] != TypeDef::Float {
            return None;
        }
        if let V::Inst(ci) = cond
            && let Op::Bin(Bin::Or, c0, c1) = self.insts[ci as usize].op
            && let (Some(x), Some(y)) = (self.su_is_m5z_input(c0), self.su_is_m5z_input(c1))
            && ((x == a && y == b) || (x == b && y == a))
        {
            return Some(f_v);
        }
        if let Some(x) = self.su_is_m5z_input(cond)
            && (x == a || x == b)
        {
            return Some(f_v);
        }
        None
    }

    /// True if `v` is an `i32` instruction provably bounded to `0..=0xFFFF`.
    fn su_is_bounded_u16(&self, v: V) -> bool {
        let V::Inst(id) = v else { return false };
        if self.types[self.insts[id as usize].ty.0 as usize] != TypeDef::Int(32) {
            return false;
        }
        match &self.insts[id as usize].op {
            Op::Bin(Bin::And, a, b) => {
                self.int_value(*b)
                    .is_some_and(|k| (1..=0xFFFF).contains(&k))
                    || self
                        .int_value(*a)
                        .is_some_and(|k| (1..=0xFFFF).contains(&k))
            }
            Op::Bin(Bin::LShr, _, shift) => self
                .int_value(*shift)
                .is_some_and(|s| (16..32).contains(&s)),
            Op::Call(fid, args)
                if self.funcs[*fid as usize].name == "dx.op.tertiary.i32"
                    && args.first().and_then(|&a| self.int_value(a)) == Some(52) =>
            {
                // `dx.op.tertiary.i32(52, width, offset, src)` = `UBfe`
                args.get(1)
                    .and_then(|&w| self.int_value(w))
                    .is_some_and(|w| (1..=16).contains(&w))
            }
            _ => false,
        }
    }

    /// Collects `(uitofp_leaf_f, bounded_i32)` leaves of a finite binary `fadd` tree.
    fn su_collect_leaves(
        &self,
        v: V,
        depth: usize,
        out: &mut Vec<(V, V)>,
    ) -> bool {
        if depth > 12 || out.len() > 16 {
            return false;
        }
        let V::Inst(id) = v else { return false };
        match self.insts[id as usize].op {
            Op::Cast(Cast::UiToFp, src) => {
                if self.su_is_bounded_u16(src) {
                    out.push((v, src));
                    true
                } else {
                    false
                }
            }
            Op::Bin(Bin::Add, a, b)
                if self.types[self.insts[id as usize].ty.0 as usize] == TypeDef::Float =>
            {
                self.su_collect_leaves(a, depth + 1, out)
                    && self.su_collect_leaves(b, depth + 1, out)
            }
            _ => false,
        }
    }

    /// Classifies a float comparison against `±0.0` on a known-finite non-negative weight `sel_v`:
    /// returns `Some(pred::NE)` if the compare holds iff `w > 0.0` (`b != 0`),
    /// `Some(pred::EQ)` if it holds iff `w == 0.0` (`b == 0`), or `None`.
    fn su_classify_weight_zero_cmp(&self, cmp_id: u32, sel_v: V) -> Option<u8> {
        let Op::Cmp(p, a, b) = self.insts[cmp_id as usize].op else {
            return None;
        };
        if a == sel_v && self.su_is_zero_float_const(b) {
            match p {
                pred::OGT | pred::UGT | FCMP_ONE | pred::UNE => Some(pred::NE),
                pred::OEQ | pred::UEQ | pred::OLE | pred::ULE => Some(pred::EQ),
                _ => None,
            }
        } else if b == sel_v && self.su_is_zero_float_const(a) {
            match p {
                pred::OLT | pred::ULT | FCMP_ONE | pred::UNE => Some(pred::NE),
                pred::OEQ | pred::UEQ | pred::OGE | pred::UGE => Some(pred::EQ),
                _ => None,
            }
        } else {
            None
        }
    }

    /// True if `cmp_id` tests `sel_v < ±0.0` (always false for non-negative finite weights;
    /// paired with `sel_v > ±0.0` via `or` by RDNA `v_cmp_lg_f32` / `v_cmp_neq_f32`).
    fn su_is_weight_lt_zero_cmp(&self, cmp_id: u32, sel_v: V) -> bool {
        let Op::Cmp(p, a, b) = self.insts[cmp_id as usize].op else {
            return false;
        };
        (a == sel_v && self.su_is_zero_float_const(b) && matches!(p, pred::OLT | pred::ULT))
            || (b == sel_v && self.su_is_zero_float_const(a) && matches!(p, pred::OGT | pred::UGT))
    }

    /// Runs strictly 0-ULP bit-exact `u8`/`u16` normalized skinning-weight reciprocal and
    /// weight-flag simplification across all reached blocks.
    pub(crate) fn skin_unorm8(&mut self) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let reached = self.reached();
        let mut users: Vec<Vec<u32>> = vec![Vec::new(); self.insts.len()];
        let mut term_used = vec![false; self.insts.len()];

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
            if let Some(Term::CondBr(V::Inst(c), _, _)) = blk.term {
                term_used[c as usize] = true;
            }
        }

        let is_pos_normal_scale = |v: V| -> Option<u32> {
            let bits = self.su_float_const_bits(v)?;
            let mag = bits & 0x7FFF_FFFF;
            // Positive normal constant in `[2^-63, 2^62)` so `sc * 1 >> FLT_MIN`
            // and `sc * (16 * 65535)` cannot overflow binary32.
            if (bits >> 31) == 0 && (0x2000_0000..0x5F00_0000).contains(&mag) {
                Some(bits)
            } else {
                None
            }
        };

        let match_scaled_leaf = |v: V, expected_bits: u32| -> Option<V> {
            let V::Inst(mut id) = v else { return None };
            if let Some(V::Inst(raw_id)) = self.su_match_legacy_mul(id) {
                id = raw_id;
            }
            let Op::Bin(Bin::Mul, a, b) = self.insts[id as usize].op else {
                return None;
            };
            if self.types[self.insts[id as usize].ty.0 as usize] != TypeDef::Float {
                return None;
            }
            if self.su_float_const_bits(a) == Some(expected_bits) {
                Some(b)
            } else if self.su_float_const_bits(b) == Some(expected_bits) {
                Some(a)
            } else {
                None
            }
        };

        struct WeightSite {
            sel_id: u32,
            fmul_id: u32,
            byte_i32: V,
        }
        struct SkinPlan {
            inv_id: u32,
            inv_bb: usize,
            sum_v: V,
            raw_den: V,
            weights: Vec<WeightSite>,
        }

        let mut plans: Vec<SkinPlan> = Vec::new();
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &inv_id in &blk.body {
                if self.types[self.insts[inv_id as usize].ty.0 as usize] != TypeDef::Float
                    || term_used[inv_id as usize]
                {
                    continue;
                }
                let Op::Bin(Bin::SDiv, num, den) = self.insts[inv_id as usize].op else {
                    continue;
                };
                if self.su_float_const_bits(num) != Some(1.0f32.to_bits()) {
                    continue;
                }
                // `den` may be `legacy_mul(sc, sum)` (pre-`float_clean`) or plain `fmul(sc, sum)`.
                let raw_den = if let V::Inst(di) = den
                    && let Some(fv) = self.su_match_legacy_mul(di)
                {
                    fv
                } else {
                    den
                };
                let V::Inst(raw_di) = raw_den else { continue };
                let Op::Bin(Bin::Mul, da, db) = self.insts[raw_di as usize].op else {
                    continue;
                };
                if self.types[self.insts[raw_di as usize].ty.0 as usize] != TypeDef::Float {
                    continue;
                }
                let (sc_bits, sum_v) = if let Some(bits) = is_pos_normal_scale(da) {
                    (bits, db)
                } else if let Some(bits) = is_pos_normal_scale(db) {
                    (bits, da)
                } else {
                    continue;
                };

                let mut leaves = Vec::new();
                if !self.su_collect_leaves(sum_v, 0, &mut leaves) || leaves.len() < 2 {
                    continue;
                }
                let mut leaf_to_int: HashMap<V, V> = HashMap::with_capacity(leaves.len());
                let mut all_distinct = true;
                for (lf, bi) in leaves {
                    if leaf_to_int.insert(lf, bi).is_some() {
                        all_distinct = false;
                        break;
                    }
                }
                if !all_distinct {
                    continue;
                }

                // Every user of `inv_id` MUST be either:
                // (a) `FAbs(inv_id)` feeding only `fcmp olt _, 2^-126` (`m5z`, false for both
                //     `+Inf` and `1.0`), or
                // (b) `prod = fmul(scaled_k, inv_id)` whose sole user is a `legacy_mul` select.
                let mut all_ok = true;
                let mut weights = Vec::new();
                for &u in &users[inv_id as usize] {
                    if let Op::Call(fid, args) = &self.insts[u as usize].op
                        && self.funcs[*fid as usize].name == "dx.op.unary.f32"
                        && args.first().and_then(|&a| self.int_value(a)) == Some(6)
                        && args.get(1).copied() == Some(V::Inst(inv_id))
                    {
                        let fabs_ok = !term_used[u as usize]
                            && users[u as usize]
                                .iter()
                                .all(|&cu| self.su_is_m5z_input(V::Inst(cu)).is_some());
                        if !fabs_ok {
                            all_ok = false;
                            break;
                        }
                        continue;
                    }
                    if let Op::Bin(Bin::Mul, ma, mb) = self.insts[u as usize].op
                        && self.types[self.insts[u as usize].ty.0 as usize] == TypeDef::Float
                    {
                        let other = if ma == V::Inst(inv_id) {
                            mb
                        } else if mb == V::Inst(inv_id) {
                            ma
                        } else {
                            all_ok = false;
                            break;
                        };
                        let Some(leaf_f) = match_scaled_leaf(other, sc_bits) else {
                            all_ok = false;
                            break;
                        };
                        let Some(&byte_i32) = leaf_to_int.get(&leaf_f) else {
                            all_ok = false;
                            break;
                        };
                        if term_used[u as usize] || users[u as usize].len() != 1 {
                            all_ok = false;
                            break;
                        }
                        let sel_id = users[u as usize][0];
                        if self.su_match_legacy_mul(sel_id) == Some(V::Inst(u)) {
                            weights.push(WeightSite {
                                sel_id,
                                fmul_id: u,
                                byte_i32,
                            });
                            continue;
                        }
                    }
                    all_ok = false;
                    break;
                }
                if all_ok && !weights.is_empty() {
                    plans.push(SkinPlan {
                        inv_id,
                        inv_bb: b,
                        sum_v,
                        raw_den,
                        weights,
                    });
                }
            }
        }
        if plans.is_empty() {
            return false;
        }

        // Collect bit-exact downstream flag rewrites (`skin0457` `flags` mode) before mutating IR.
        // `(inst_id, icmp_pred, byte_i32)` — target instruction always has `TypeDef::Int(1)`.
        let mut flag_rewrites: Vec<(u32, u8, V)> = Vec::new();
        let mut flag_seen: HashSet<u32> = HashSet::new();
        for plan in &plans {
            for w in &plan.weights {
                let sel_v = V::Inst(w.sel_id);
                for &ou in &users[w.sel_id as usize] {
                    // 1. `FAbs(w_k) < 2^-126` -> `icmp eq i32 byte_k, 0`.
                    if let Op::Call(fid, args) = &self.insts[ou as usize].op
                        && self.funcs[*fid as usize].name == "dx.op.unary.f32"
                        && args.first().and_then(|&a| self.int_value(a)) == Some(6)
                        && args.get(1).copied() == Some(sel_v)
                    {
                        for &cp in &users[ou as usize] {
                            if self.su_is_m5z_input(V::Inst(cp)) == Some(sel_v)
                                && flag_seen.insert(cp)
                            {
                                flag_rewrites.push((cp, pred::EQ, w.byte_i32));
                            }
                        }
                        continue;
                    }
                    // 2. `(0.0 < w_k) || (0.0 > w_k)` -> `icmp ne i32 byte_k, 0`, and direct
                    //    `w_k > 0.0` / `w_k != 0.0` / `w_k == 0.0` / `w_k <= 0.0` compares.
                    if let Some(ipred) = self.su_classify_weight_zero_cmp(ou, sel_v) {
                        if ipred == pred::NE {
                            for &qu in &users[ou as usize] {
                                if let Op::Bin(Bin::Or, qa, qb) = self.insts[qu as usize].op {
                                    let other_q = if qa == V::Inst(ou) {
                                        qb
                                    } else if qb == V::Inst(ou) {
                                        qa
                                    } else {
                                        continue;
                                    };
                                    if let V::Inst(oq) = other_q
                                        && self.su_is_weight_lt_zero_cmp(oq, sel_v)
                                        && flag_seen.insert(qu)
                                    {
                                        flag_rewrites.push((qu, pred::NE, w.byte_i32));
                                    }
                                }
                            }
                        }
                        if flag_seen.insert(ou) {
                            flag_rewrites.push((ou, ipred, w.byte_i32));
                        }
                    }
                }
            }
        }

        let zero_f = self.f32(0);
        let one_f = self.f32(1.0f32.to_bits());
        let zero_i = self.i32(0);
        let mut drops: Vec<(u32, V)> = Vec::new();

        for plan in plans {
            // Insert `is_zero = fcmp oeq sum_v, +0.0` and `safe_denom = select is_zero, 1.0, raw_den`
            // right BEFORE `inv_id` in `inv_bb`, then point `inv_id`'s divisor to `safe_denom`.
            let at = self.blocks[plan.inv_bb]
                .body
                .iter()
                .position(|&x| x == plan.inv_id)
                .unwrap();
            let base = self.blocks[plan.inv_bb].body.len();
            let is_zero = self.cmp(plan.inv_bb, pred::OEQ, plan.sum_v, zero_f);
            let safe_denom = self.select(plan.inv_bb, is_zero, one_f, plan.raw_den);
            let added = self.blocks[plan.inv_bb].body.split_off(base);
            self.blocks[plan.inv_bb].body.splice(at..at, added);

            if let Op::Bin(Bin::SDiv, _, den) = &mut self.insts[plan.inv_id as usize].op {
                *den = safe_denom;
            }
            for w in plan.weights {
                drops.push((w.sel_id, V::Inst(w.fmul_id)));
            }
        }

        for (inst_id, ipred, byte_i32) in flag_rewrites {
            self.insts[inst_id as usize].op = Op::Cmp(ipred, byte_i32, zero_i);
        }

        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        for (sel_id, fmul_v) in drops {
            repl[sel_id as usize] = Some(fmul_v);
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
        self.drop_dead();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{Attr, Bin, Cast, Module, Op, Term, V, pred};

    #[test]
    fn skin_unorm8_handles_scheduled_fma_between_select_and_fdiv_and_rewrites_flags() {
        let mut m = Module::default();
        let void = m.void();
        let i1t = m.int(1);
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
        let fma_ty = m.func_ty(f32t, vec![i32t, f32t, f32t, f32t]);
        let _ = m.ptr(fma_ty);
        let fma_fn = m.function("dx.op.tertiary.f32", fma_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![f32t, f32t, i1t, i1t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink4", sink_ty, None, false);

        let c0 = m.i32(0);
        let c6 = m.i32(6);
        let c24 = m.i32(24);
        let c46 = m.i32(46);
        let c93 = m.i32(93);
        let c255 = m.i32(255);
        let sc = m.f32((1.0f32 / 255.0f32).to_bits());
        let one = m.f32(1.0f32.to_bits());
        let min_p = m.f32(0x0080_0000);
        let z0 = m.f32(0);

        let packed = m.call(b0, tid_fn, vec![c93, c0]);
        let b_a = m.bin(b0, Bin::And, packed, c255);
        // Top byte via `lshr _, 24` (no `& 255` needed!)
        let b_b = m.bin(b0, Bin::LShr, packed, c24);
        let fa = m.cast(b0, Cast::UiToFp, b_a, f32t);
        let fb = m.cast(b0, Cast::UiToFp, b_b, f32t);
        let sum = m.bin(b0, Bin::Add, fa, fb);
        let raw_den = m.bin(b0, Bin::Mul, sc, sum);

        // Full 2-sided legacy_mul gate on denominator, PLUS a scheduled FMA before `fdiv`
        // (one skinning shader has them in that order!).
        let m_sc = m.call(b0, un_fn, vec![c6, sc]);
        let m_sum = m.call(b0, un_fn, vec![c6, sum]);
        let c_sc = m.cmp(b0, pred::OLT, m_sc, min_p);
        let c_sum = m.cmp(b0, pred::OLT, m_sum, min_p);
        let g_den = m.bin(b0, Bin::Or, c_sc, c_sum);
        let den_sel = m.select(b0, g_den, z0, raw_den);
        let sched_fma = m.call(b0, fma_fn, vec![c46, fa, fb, one]);
        let inv = m.bin(b0, Bin::SDiv, one, den_sel);

        let sa = m.bin(b0, Bin::Mul, sc, fa);
        let sb = m.bin(b0, Bin::Mul, sc, fb);
        let m_sa = m.call(b0, un_fn, vec![c6, sa]);
        let m_sb = m.call(b0, un_fn, vec![c6, sb]);
        let m_inv = m.call(b0, un_fn, vec![c6, inv]);
        let c_sa = m.cmp(b0, pred::OLT, m_sa, min_p);
        let c_sb = m.cmp(b0, pred::OLT, m_sb, min_p);
        let c_inv = m.cmp(b0, pred::OLT, m_inv, min_p);
        let ga = m.bin(b0, Bin::Or, c_sa, c_inv);
        let gb = m.bin(b0, Bin::Or, c_sb, c_inv);
        let pa = m.bin(b0, Bin::Mul, sa, inv);
        let pb = m.bin(b0, Bin::Mul, sb, inv);
        let wa = m.select(b0, ga, z0, pa);
        let wb = m.select(b0, gb, z0, pb);

        // Downstream flags (`skin0457` `flags` mode):
        // 1. `FAbs(wa) < FLT_MIN` -> `icmp eq b_a, 0`
        let wa_abs = m.call(b0, un_fn, vec![c6, wa]);
        let wa_tiny = m.cmp(b0, pred::OLT, wa_abs, min_p);
        // 2. `(0.0 < wb) || (0.0 > wb)` -> `icmp ne b_b, 0`
        let wb_lt = m.cmp(b0, pred::OLT, z0, wb);
        let wb_gt = m.cmp(b0, pred::OGT, z0, wb);
        let wb_nz = m.bin(b0, Bin::Or, wb_lt, wb_gt);

        let _ = m.call(b0, sink_fn, vec![sched_fma, wa, wa_tiny, wb_nz]);
        m.terminate(b0, Term::Ret);

        let V::Inst(den_sel_i) = den_sel else { unreachable!() };
        let V::Inst(wa_i) = wa else { unreachable!() };
        let V::Inst(wb_i) = wb else { unreachable!() };
        let V::Inst(wa_abs_i) = wa_abs else { unreachable!() };
        let V::Inst(wa_tiny_i) = wa_tiny else { unreachable!() };
        let V::Inst(wb_nz_i) = wb_nz else { unreachable!() };
        let V::Inst(inv_i) = inv else { unreachable!() };

        assert!(m.skin_unorm8());
        assert!(!m.blocks[0].body.contains(&den_sel_i));
        assert!(!m.blocks[0].body.contains(&wa_i));
        assert!(!m.blocks[0].body.contains(&wb_i));
        assert!(!m.blocks[0].body.contains(&wa_abs_i));

        // Verify `inv` now divides by `safe_denom = select(sum == 0.0, 1.0, raw_den)`!
        let Op::Bin(Bin::SDiv, _, V::Inst(safe_den_i)) = m.insts[inv_i as usize].op else {
            panic!("expected fdiv");
        };
        let Op::Select(V::Inst(is_z_i), t_v, f_v) = m.insts[safe_den_i as usize].op else {
            panic!("expected safe_denom select");
        };
        assert_eq!(t_v, one);
        assert_eq!(f_v, raw_den);
        assert!(matches!(m.insts[is_z_i as usize].op, Op::Cmp(pred::OEQ, s, z) if s == sum && z == z0));

        // Verify downstream flags became integer comparisons on `b_a` / `b_b`!
        assert!(matches!(m.insts[wa_tiny_i as usize].op, Op::Cmp(pred::EQ, x, z) if x == b_a && z == c0));
        assert!(matches!(m.insts[wb_nz_i as usize].op, Op::Cmp(pred::NE, x, z) if x == b_b && z == c0));
    }

    #[test]
    fn skin_unorm8_rejects_site_when_inv_escapes_to_observer() {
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
        let sink_fn = m.function("dx.op.sink2", sink_ty, None, false);

        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c6 = m.i32(6);
        let c93 = m.i32(93);
        let c255 = m.i32(255);
        let sc = m.f32((1.0f32 / 255.0f32).to_bits());
        let one = m.f32(1.0f32.to_bits());
        let min_p = m.f32(0x0080_0000);
        let z0 = m.f32(0);

        let t0 = m.call(b0, tid_fn, vec![c93, c0]);
        let t1 = m.call(b0, tid_fn, vec![c93, c1]);
        let b_a = m.bin(b0, Bin::And, t0, c255);
        let b_b = m.bin(b0, Bin::And, t1, c255);
        let fa = m.cast(b0, Cast::UiToFp, b_a, f32t);
        let fb = m.cast(b0, Cast::UiToFp, b_b, f32t);
        let sum = m.bin(b0, Bin::Add, fa, fb);
        let raw_den = m.bin(b0, Bin::Mul, sc, sum);
        let inv = m.bin(b0, Bin::SDiv, one, raw_den);

        let sa = m.bin(b0, Bin::Mul, sc, fa);
        let m_sa = m.call(b0, un_fn, vec![c6, sa]);
        let m_inv = m.call(b0, un_fn, vec![c6, inv]);
        let c_sa = m.cmp(b0, pred::OLT, m_sa, min_p);
        let c_inv = m.cmp(b0, pred::OLT, m_inv, min_p);
        let ga = m.bin(b0, Bin::Or, c_sa, c_inv);
        let pa = m.bin(b0, Bin::Mul, sa, inv);
        let wa = m.select(b0, ga, z0, pa);

        // `inv` escapes directly to `sink_fn`: changing `+Inf` -> `1.0` when `sum == 0`
        // would be observable, so `skin_unorm8` MUST leave this site untouched!
        let _ = m.call(b0, sink_fn, vec![wa, inv]);
        m.terminate(b0, Term::Ret);

        let V::Inst(wa_i) = wa else { unreachable!() };
        assert!(!m.skin_unorm8());
        assert!(m.blocks[0].body.contains(&wa_i));
    }
}
