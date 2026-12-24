//! Mac (`WINMAC_M5_FLOAT_CLEAN`, `emit::Options::m5_float_clean`):
//! Strictly bit-exact global post-lowering redundancy elimination for:
//!
//! 1. Redundant `ftz(x)` (`Lower::ftz` / `Lower::write_f`, both i32 and f32
//!    forms): eliminates the 5-op `select(FAbs(x) < 2^-126, ±0, x)` when global
//!    fixpoint analysis proves `x` can never be a binary32 subnormal
//!    (`legacyF16ToF32` [min nonzero 2^-24 >> 2^-126], `Sqrt`, `Rsqrt`, `Log2`,
//!    `UiToFp`/`SiToFp`, `FAbs(flushed)`, `-flushed`, `Saturate(flushed)`,
//!    `FMin`/`FMax`, `Select`, `Phi`, VGPR `Bitcast`, and non-subnormal constants).
//! 2. Redundant `max_min_flushed` signed-zero fixups (`lower.rs:3046-3060`):
//!    eliminates the 9-op `(ia | ib) & 0x7fff_ffff == 0 ? bitcast(ia &/| ib) : FMax/FMin`
//!    wrapper whenever EITHER operand is provably nonzero (`!= ±0.0`) OR BOTH
//!    operands are provably non-negative (`>= +0.0`, so `(+0.0, -0.0)` is impossible).

use std::collections::{HashMap, HashSet};

use super::super::{Bin, Cast, Const, Module, Op, Term, TypeDef, V, pred, successors};
use super::{Tree, map_operands, resolve};

#[derive(Clone, Copy, Default)]
struct DomFacts {
    /// Strictly `> +0.0` (ordered, non-NaN, non-negative, `!= ±0.0`).
    pos_nz: bool,
    /// Strictly `>= FLT_MIN` (ordered, non-NaN, non-negative, flushed, `!m5z`).
    pos_normal: bool,
    /// Bit-magnitude `(ix & 0x7fff_ffff) != 0` (`!= ±0.0`; may be subnormal or NaN).
    mag_nz: bool,
    /// Strictly `!(FAbs(x) < FLT_MIN)`, i.e. `(ix & 0x7fff_ffff) >= 0x0080_0000` (`m5z(x) == false`,
    /// bit-exact even for `NaN` and `±Inf`).
    not_m5z: bool,
}

fn fc_dom_check(tree: &Tree, a: usize, mut b: usize) -> bool {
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum FtzKind {
    /// `i32` form (`Lower::write_f`): preserves sign of `x` (`and(bitcast(x), 0x8000_0000)`).
    I32Sign,
    /// `f32` form (`Lower::ftz`): preserves sign of `x` (`bitcast(and(bitcast(x), 0x8000_0000))`).
    F32Sign,
    /// `f32` form with constant `+0.0` (`select(m5z(x), +0.0, x)`): turns `-0.0` into `+0.0`!
    F32PosZero,
    /// `f32` form with constant `-0.0` (`select(m5z(x), -0.0, x)`): turns `+0.0` into `-0.0`!
    F32NegZero,
}

/// Conservative finite magnitude cap (`<< f32::MAX ≈ 3.4e38`) so sum/product bounds
/// tracked in `f64` can never overflow binary32 to `±Inf`.
const FC_MAX_FINITE: f64 = 1.0e30;
/// Exact `±0.0` is an exact integer multiple of every dyadic grid `2^g`.
const FC_GRID_ZERO: i16 = 200;
/// Strict positive lower-bound threshold (`2^-60`): any `a` on a dyadic grid `>= -60`
/// multiplied by `b >= 2^-60` has magnitude `0` or `>= 2^-120 >> 2^-126 = FLT_MIN`.
const FC_MIN_POS_FLOOR: f64 = 8.673617379884035e-19; // 2^-60

/// Returns `(abs_magnitude, dyadic_grid_exp)` for a finite binary32 bit pattern whose
/// magnitude is `<= FC_MAX_FINITE`. A `Some(g)` grid exponent (`g >= -126`) proves the
/// value is an exact integer multiple of `2^g` (never subnormal).
fn fc_const_grid_and_mag(bits: u32) -> Option<(f64, Option<i16>)> {
    let mag = bits & 0x7FFF_FFFF;
    if mag >= 0x7F80_0000 {
        return None;
    }
    if mag == 0 {
        return Some((0.0, Some(FC_GRID_ZERO)));
    }
    let abs_v = f32::from_bits(mag) as f64;
    if abs_v > FC_MAX_FINITE {
        return None;
    }
    if mag < 0x0080_0000 {
        return Some((abs_v, None));
    }
    let exp = ((mag >> 23) as i16) - 127;
    let mant24 = (mag & 0x007F_FFFF) | 0x0080_0000;
    let tz = mant24.trailing_zeros() as i16;
    let g = exp - 23 + tz;
    let grid = (g >= -126).then_some(g.min(FC_GRID_ZERO));
    Some((abs_v, grid))
}

impl Module {
    fn fc_float_const_bits(&self, v: V) -> Option<u32> {
        let V::Const(ci) = v else { return None };
        match self.consts[ci as usize].1 {
            Const::Float(bits) => Some(bits),
            _ => None,
        }
    }

    fn fc_bounded_uint_max(&self, v: V) -> f64 {
        if let Some(k) = self.int_value(v) {
            return (k as u32) as f64;
        }
        let V::Inst(id) = v else {
            return u32::MAX as f64;
        };
        if self.types[self.insts[id as usize].ty.0 as usize] != TypeDef::Int(32) {
            return u32::MAX as f64;
        }
        match &self.insts[id as usize].op {
            Op::Bin(Bin::And, a, b) => {
                if let Some(k) = self.int_value(*b) {
                    (k as u32) as f64
                } else if let Some(k) = self.int_value(*a) {
                    (k as u32) as f64
                } else {
                    u32::MAX as f64
                }
            }
            Op::Bin(Bin::LShr, _, shift) => self
                .int_value(*shift)
                .filter(|&s| (0..32).contains(&s))
                .map_or(u32::MAX as f64, |s| (u32::MAX >> (s as u32)) as f64),
            Op::Call(fid, args)
                if self.funcs[*fid as usize].name == "dx.op.tertiary.i32"
                    && args.first().and_then(|&a| self.int_value(a)) == Some(52) =>
            {
                // `dx.op.tertiary.i32(52, width, offset, src)` = `UBfe`
                args.get(1)
                    .and_then(|&w| self.int_value(w))
                    .filter(|&w| (1..=31).contains(&w))
                    .map_or(u32::MAX as f64, |w| ((1u64 << (w as u32)) - 1) as f64)
            }
            _ => u32::MAX as f64,
        }
    }

    fn fc_bounded_sint_max(&self, v: V) -> f64 {
        if let Some(k) = self.int_value(v) {
            return ((k as i32) as i64).abs() as f64;
        }
        let V::Inst(id) = v else {
            return 2_147_483_648.0;
        };
        if self.types[self.insts[id as usize].ty.0 as usize] != TypeDef::Int(32) {
            return 2_147_483_648.0;
        }
        match &self.insts[id as usize].op {
            Op::Bin(Bin::AShr, _, shift) => self
                .int_value(*shift)
                .filter(|&s| (1..32).contains(&s))
                .map_or(2_147_483_648.0, |s| (1u64 << (31 - s as u32)) as f64),
            Op::Call(fid, args)
                if self.funcs[*fid as usize].name == "dx.op.tertiary.i32"
                    && args.first().and_then(|&a| self.int_value(a)) == Some(51) =>
            {
                // `dx.op.tertiary.i32(51, width, offset, src)` = `IBfe`
                args.get(1)
                    .and_then(|&w| self.int_value(w))
                    .filter(|&w| (1..=31).contains(&w))
                    .map_or(2_147_483_648.0, |w| (1u64 << ((w as u32) - 1)) as f64)
            }
            _ => 2_147_483_648.0,
        }
    }

    fn fc_is_m5_zero_input(&self, cond: V) -> Option<V> {
        let V::Inst(ci) = cond else { return None };
        let Op::Cmp(pred::OLT, lhs, rhs) = self.insts[ci as usize].op else {
            return None;
        };
        if self.fc_float_const_bits(rhs) != Some(0x0080_0000) {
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

    /// Matches `Lower::write_f` (i32) or `Lower::ftz` (f32) flush-to-zero selects.
    /// Returns `(kind, x_f32, passthrough_val)`.
    fn match_ftz_select(&self, idx: u32) -> Option<(FtzKind, V, V)> {
        let Op::Select(cond, t_v, f_v) = self.insts[idx as usize].op else {
            return None;
        };
        let x = self.fc_is_m5_zero_input(cond)?;
        let is_sign_mask = |v: V| self.int_value(v).map(|k| k as u32) == Some(0x8000_0000);
        // Form A (i32): select(m5z(x), and(bitcast(x), 0x8000_0000), bitcast(x))
        if let V::Inst(ti) = t_v
            && let Op::Bin(Bin::And, a, b) = self.insts[ti as usize].op
            && ((a == f_v && is_sign_mask(b)) || (b == f_v && is_sign_mask(a)))
            && let V::Inst(fi) = f_v
            && let Op::Cast(Cast::Bitcast, bx) = self.insts[fi as usize].op
            && bx == x
        {
            return Some((FtzKind::I32Sign, x, f_v));
        }
        // Form B (f32): select(m5z(x), bitcast(and(bitcast(x), 0x8000_0000)) | ±0.0, x)
        if f_v == x {
            if let V::Inst(ti) = t_v
                && let Op::Cast(Cast::Bitcast, V::Inst(ai)) = self.insts[ti as usize].op
                && let Op::Bin(Bin::And, a, b) = self.insts[ai as usize].op
            {
                let other = if is_sign_mask(b) {
                    Some(a)
                } else if is_sign_mask(a) {
                    Some(b)
                } else {
                    None
                };
                if let Some(other) = other
                    && self.fc_matches_as_int(other, x)
                {
                    return Some((FtzKind::F32Sign, x, f_v));
                }
            }
            match self.fc_float_const_bits(t_v) {
                Some(0) => return Some((FtzKind::F32PosZero, x, f_v)),
                Some(0x8000_0000) => return Some((FtzKind::F32NegZero, x, f_v)),
                _ => {}
            }
        }
        None
    }

    fn fc_matches_as_int(&self, iv: V, fv: V) -> bool {
        if let V::Inst(ii) = iv
            && let Op::Cast(Cast::Bitcast, src) = self.insts[ii as usize].op
            && src == fv
        {
            return true;
        }
        if let (Some(i_val), Some(f_bits)) = (self.int_value(iv), self.fc_float_const_bits(fv)) {
            return (i_val as u32) == f_bits;
        }
        false
    }

    /// Bidirectional `i32 <-> f32` bitcast match: accepts both `iv = bitcast(fv)` and
    /// `fv = bitcast(iv)` (which DXIL emits when `max_min_sz` consumes an `I32Sign` `ftz` result).
    fn fc_matches_as_int_either(&self, iv: V, fv: V) -> bool {
        if self.fc_matches_as_int(iv, fv) {
            return true;
        }
        if let V::Inst(fi) = fv
            && let Op::Cast(Cast::Bitcast, src) = self.insts[fi as usize].op
            && src == iv
        {
            return true;
        }
        false
    }

    /// Matches `Lower::max_min_flushed` (`(ia | ib) & 0x7fff_ffff == 0`) or
    /// `Lower::max_min` under `m5_exact` (`FAbs(bitcast(ia | ib)) < 2^-126`).
    /// Returns `(is_m5z, a, b, fmax_or_fmin_val)`.
    fn match_max_min_sz(&self, idx: u32) -> Option<(bool, V, V, V)> {
        self.match_max_min_sz_with(idx, false)
    }

    fn match_max_min_sz_with(&self, idx: u32, bidir_bitcast: bool) -> Option<(bool, V, V, V)> {
        let Op::Select(cond, t_v, f_v) = self.insts[idx as usize].op else {
            return None;
        };
        let V::Inst(fi) = f_v else { return None };
        let Op::Call(fid, args) = &self.insts[fi as usize].op else {
            return None;
        };
        if self.funcs[*fid as usize].name != "dx.op.binary.f32" {
            return None;
        }
        let opc = args.first().and_then(|&a| self.int_value(a))?;
        if !matches!(opc, 35 | 36) {
            return None;
        }
        let (&a, &b) = (args.get(1)?, args.get(2)?);

        // Extract `(is_m5z, either_v)` from `cond`.
        let (is_m5z, either_v) = if let Some(any_v) = self.fc_is_m5_zero_input(cond) {
            // Form B (`Lower::max_min` under `m5_exact`): `m5z(bitcast(ia | ib))`.
            let V::Inst(ai) = any_v else { return None };
            let Op::Cast(Cast::Bitcast, ev) = self.insts[ai as usize].op else {
                return None;
            };
            (true, ev)
        } else {
            // Form A (`Lower::max_min_flushed`): `icmp eq (and (or ia, ib), 0x7fff_ffff), 0`.
            let V::Inst(ci) = cond else { return None };
            let Op::Cmp(pred::EQ, ca, cb) = self.insts[ci as usize].op else {
                return None;
            };
            let V::Inst(mi) = (if self.int_value(cb) == Some(0) {
                ca
            } else if self.int_value(ca) == Some(0) {
                cb
            } else {
                return None;
            }) else {
                return None;
            };
            let Op::Bin(Bin::And, ma, mb) = self.insts[mi as usize].op else {
                return None;
            };
            let ev = if self.int_value(mb) == Some(0x7FFF_FFFF) {
                ma
            } else if self.int_value(ma) == Some(0x7FFF_FFFF) {
                mb
            } else {
                return None;
            };
            (false, ev)
        };

        let V::Inst(ei) = either_v else { return None };
        let Op::Bin(Bin::Or, ia, ib) = self.insts[ei as usize].op else {
            return None;
        };
        let eq_int = |iv: V, fv: V| -> bool {
            if bidir_bitcast {
                self.fc_matches_as_int_either(iv, fv)
            } else {
                self.fc_matches_as_int(iv, fv)
            }
        };
        let pair_matches = (eq_int(ia, a) && eq_int(ib, b)) || (eq_int(ia, b) && eq_int(ib, a));
        if !pair_matches {
            return None;
        }

        // Verify `t_v = bitcast(ia & ib)` for FMax(35), or `bitcast(either_v)` for FMin(36).
        let V::Inst(ti) = t_v else { return None };
        let Op::Cast(Cast::Bitcast, pair_v) = self.insts[ti as usize].op else {
            return None;
        };
        if opc == 36 {
            if pair_v != either_v {
                return None;
            }
        } else {
            let V::Inst(pi) = pair_v else { return None };
            let Op::Bin(Bin::And, pa, pb) = self.insts[pi as usize].op else {
                return None;
            };
            if !((pa == ia && pb == ib) || (pa == ib && pb == ia)) {
                return None;
            }
        }
        Some((is_m5z, a, b, f_v))
    }

    /// Matches `legacy_mul`: `select(or(m5z(a), m5z(b)), +0.0, fmul(a, b))`
    /// or single-guard `select(m5z(a), +0.0, fmul(a, b))`.
    /// Returns `(cond_v, Option<(c0, a0, c1, a1)>, a, b, fmul_v)`.
    fn match_legacy_mul(&self, idx: u32) -> Option<(V, Option<(V, V, V, V)>, V, V, V)> {
        let Op::Select(cond, t_v, f_v) = self.insts[idx as usize].op else {
            return None;
        };
        if self.fc_float_const_bits(t_v) != Some(0) {
            return None;
        }
        let V::Inst(fi) = f_v else { return None };
        let Op::Bin(Bin::Mul, a, b) = self.insts[fi as usize].op else {
            return None;
        };
        if self.types[self.insts[fi as usize].ty.0 as usize] != TypeDef::Float {
            return None;
        }
        // Form 1: `cond = or(m5z(x), m5z(y))` matching `(a, b)`.
        if let V::Inst(ci) = cond
            && let Op::Bin(Bin::Or, c0, c1) = self.insts[ci as usize].op
            && let (Some(x), Some(y)) = (self.fc_is_m5_zero_input(c0), self.fc_is_m5_zero_input(c1))
            && ((x == a && y == b) || (x == b && y == a))
        {
            return Some((cond, Some((c0, x, c1, y)), a, b, f_v));
        }
        // Form 2: `cond = m5z(x)` where `x` is `a` or `b`.
        if let Some(x) = self.fc_is_m5_zero_input(cond)
            && (x == a || x == b)
        {
            return Some((cond, None, a, b, f_v));
        }
        None
    }

    /// Matches `select(m5z(x), +0.0, dx.op.binary.f32(35, x, +0.0))` (either arg order for `FMax`).
    /// Returns `Some((x, pos_zero_const))`.
    fn match_fmax_pos_zero_m5z(&self, idx: u32) -> Option<(V, V)> {
        let Op::Select(cond, t_v, f_v) = self.insts[idx as usize].op else {
            return None;
        };
        if self.fc_float_const_bits(t_v) != Some(0) {
            return None;
        }
        let x = self.fc_is_m5_zero_input(cond)?;
        let V::Inst(fi) = f_v else { return None };
        let Op::Call(fid, args) = &self.insts[fi as usize].op else {
            return None;
        };
        if self.funcs[*fid as usize].name != "dx.op.binary.f32"
            || args.len() < 3
            || args.first().and_then(|&a| self.int_value(a)) != Some(35)
        {
            return None;
        }
        let (a, b) = (args[1], args[2]);
        let ok = (a == x && self.fc_float_const_bits(b) == Some(0))
            || (b == x && self.fc_float_const_bits(a) == Some(0));
        ok.then_some((x, t_v))
    }

    /// `W4-3` (`V8-1A`, `mode >= 6`): Strictly 0-ULP bit-exact fold of
    /// `select(m5z(x), +0.0, FMax(x, +0.0))` into `select(fcmp oge x, FLT_MIN, x, +0.0)`.
    /// Returns `(folded_select_values, original_inputs)` so the lattice immediately seeds
    /// every folded select as `flushed_f + nonneg_f` (cascading to drop trailing 5-op `ftz`).
    fn fold_fmax_pos_zero(&mut self, reached: &[bool]) -> Vec<(V, V)> {
        let mut sites: Vec<(usize, u32, V, V)> = Vec::new();
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in &blk.body {
                if let Some((x, pz)) = self.match_fmax_pos_zero_m5z(idx) {
                    sites.push((b, idx, x, pz));
                }
            }
        }
        if sites.is_empty() {
            return Vec::new();
        }
        let i1t = self.int(1);
        let flt_min = self.f32(0x0080_0000);
        let mut by_bb: HashMap<usize, HashMap<u32, u32>> = HashMap::new();
        let mut folded = Vec::with_capacity(sites.len());
        for (b, idx, x, pz) in sites {
            let oge_idx = self.insts.len() as u32;
            self.insts.push(super::super::Inst {
                ty: i1t,
                op: Op::Cmp(pred::OGE, x, flt_min),
            });
            self.insts[idx as usize].op = Op::Select(V::Inst(oge_idx), x, pz);
            by_bb.entry(b).or_default().insert(idx, oge_idx);
            folded.push((V::Inst(idx), x));
        }
        for (b, map) in by_bb {
            let old = std::mem::take(&mut self.blocks[b].body);
            let mut new_body = Vec::with_capacity(old.len() + map.len());
            for inst_i in old {
                if let Some(&oge_idx) = map.get(&inst_i) {
                    new_body.push(oge_idx);
                }
                new_body.push(inst_i);
            }
            self.blocks[b].body = new_body;
        }
        folded
    }

    /// Runs strictly bit-exact global `ftz`, `max_min_sz`, and (when `mode >= 2`, `P8-3`)
    /// `legacy_mul` redundancy elimination via a global SSA fixpoint.
    /// `mode >= 6` (`W4-3` `V8-1A/B`): also folds `FMax(x, +0.0)+m5z` -> `fcmp oge x, FLT_MIN`
    /// and eliminates multi-hop `>= 2^-100` SOZ/subnormal-insensitive `FMax`/`FMin`+`ftz` wrappers.
    /// `mode >= 7` (`W5-1` `V9-3A`): also propagates dominated single-pred branch nonzero/`!m5z`
    /// facts (`fcmp ogt/oge/one/olt/ole`, `!m5z`, `icmp ne/eq (and(bitcast(x), 0x7fff_ffff), 0)`)
    /// into dominated `ftz`, `max_min_sz`, and `legacy_mul` sites.
    pub(crate) fn float_clean(&mut self, mode: u8) -> bool {
        self.float_clean_with(mode, false)
    }

    pub(crate) fn float_clean_with(&mut self, mode: u8, fc_chain: bool) -> bool {
        if mode == 0 || self.blocks.is_empty() {
            return false;
        }
        let reached = self.reached();
        let fmax0_folded = if mode >= 6 {
            self.fold_fmax_pos_zero(&reached)
        } else {
            Vec::new()
        };

        let mut ftz_sites: HashMap<u32, (FtzKind, V, V)> = HashMap::new();
        let mut sz_sites: Vec<(u32, bool, V, V, V)> = Vec::new();
        let mut lmul_sites: Vec<(u32, V, Option<(V, V, V, V)>, V, V, V)> = Vec::new();
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in &blk.body {
                if let Some(hit) = self.match_ftz_select(idx) {
                    ftz_sites.insert(idx, hit);
                } else if let Some((is_m5z, a, b_op, fv)) = self.match_max_min_sz(idx) {
                    sz_sites.push((idx, is_m5z, a, b_op, fv));
                } else if mode >= 2
                    && let Some((cond, pair, a, b_op, fv)) = self.match_legacy_mul(idx)
                {
                    lmul_sites.push((idx, cond, pair, a, b_op, fv));
                }
            }
        }
        if ftz_sites.is_empty() && sz_sites.is_empty() && lmul_sites.is_empty() {
            if !fmax0_folded.is_empty() {
                self.drop_dead();
                return true;
            }
            return false;
        }

        let mut flushed_f: HashSet<V> = HashSet::new();
        let mut flushed_i: HashSet<V> = HashSet::new();
        let mut nonneg_f: HashSet<V> = HashSet::new();
        let mut nonneg_i: HashSet<V> = HashSet::new();
        let mut nonzero_f: HashSet<V> = HashSet::new();
        let mut nonzero_i: HashSet<V> = HashSet::new();
        let mut finite_f: HashSet<V> = HashSet::new();
        let mut finite_i: HashSet<V> = HashSet::new();
        // `mode >= 5` (`W3-3B`): exact dyadic-grid (`grid_f/i`, multiple of `2^g` with `g >= -126`)
        // and acyclic finite magnitude bound (`max_abs_f/i <= FC_MAX_FINITE`), plus strict positive
        // lower bound (`min_pos_f >= 2^-60`) for `skin_unorm8` `safe_denom` reciprocals.
        let mut max_abs_f: HashMap<V, f64> = HashMap::new();
        let mut max_abs_i: HashMap<V, f64> = HashMap::new();
        let mut grid_f: HashMap<V, i16> = HashMap::new();
        let mut grid_i: HashMap<V, i16> = HashMap::new();
        let mut min_pos_f: HashMap<V, f64> = HashMap::new();

        // Seed `V8-1A` folded `select(fcmp oge x, FLT_MIN, x, +0.0)` outputs directly as
        // `flushed_f + nonneg_f` (always `>= +0.0`, never `-0.0`, never subnormal, never NaN).
        for &(fv, _) in &fmax0_folded {
            flushed_f.insert(fv);
            nonneg_f.insert(fv);
        }

        for (ci, (ty, c)) in self.consts.iter().enumerate() {
            let v = V::Const(ci as u32);
            match (&self.types[ty.0 as usize], c) {
                (TypeDef::Float, Const::Float(bits)) => {
                    let mag = bits & 0x7FFF_FFFF;
                    if mag == 0 || mag >= 0x0080_0000 {
                        flushed_f.insert(v);
                    }
                    if mag < 0x7F80_0000 {
                        finite_f.insert(v);
                    }
                    if mag <= 0x7F80_0000 {
                        if (bits >> 31) == 0 {
                            nonneg_f.insert(v);
                        }
                        if mag >= 0x0080_0000 {
                            nonzero_f.insert(v);
                        }
                    }
                    if mode >= 5
                        && let Some((abs_v, g)) = fc_const_grid_and_mag(*bits)
                    {
                        max_abs_f.insert(v, abs_v);
                        if let Some(ge) = g {
                            grid_f.insert(v, ge);
                        }
                        if (bits >> 31) == 0 && abs_v >= FC_MIN_POS_FLOOR {
                            min_pos_f.insert(v, abs_v);
                        }
                    }
                }
                (TypeDef::Int(32), Const::Int(val)) => {
                    let u = *val as u32;
                    let mag = u & 0x7FFF_FFFF;
                    if mag == 0 || mag >= 0x0080_0000 {
                        flushed_i.insert(v);
                    }
                    if mag < 0x7F80_0000 {
                        finite_i.insert(v);
                    }
                    if mag <= 0x7F80_0000 {
                        if (u >> 31) == 0 {
                            nonneg_i.insert(v);
                        }
                        if mag >= 0x0080_0000 {
                            nonzero_i.insert(v);
                        }
                    }
                    if mode >= 5
                        && let Some((abs_v, g)) = fc_const_grid_and_mag(u)
                    {
                        max_abs_i.insert(v, abs_v);
                        if let Some(ge) = g {
                            grid_i.insert(v, ge);
                        }
                    }
                }
                _ => {}
            }
        }

        let mut term_used = vec![false; self.insts.len()];
        let mut users: Vec<Vec<u32>> = if mode >= 4 {
            vec![Vec::new(); self.insts.len()]
        } else {
            Vec::new()
        };
        if mode >= 4 {
            for (b, blk) in self.blocks.iter().enumerate() {
                if !reached[b] {
                    continue;
                }
                for &idx in blk.phis.iter().chain(&blk.body) {
                    super::super::for_each_operand(&self.insts[idx as usize].op, |v| {
                        if let V::Inst(u) = v {
                            users[u as usize].push(idx);
                        }
                    });
                }
                if let Some(Term::CondBr(V::Inst(c), _, _)) = blk.term {
                    term_used[c as usize] = true;
                }
            }
        }

        let max_iters = if mode >= 5 { 12 } else { 8 };
        for _ in 0..max_iters {
            let mut ch = false;
            for (b, blk) in self.blocks.iter().enumerate() {
                if !reached[b] {
                    continue;
                }
                for &idx in blk.phis.iter().chain(&blk.body) {
                    let v = V::Inst(idx);
                    if let Some(&(kind, x, _)) = ftz_sites.get(&idx) {
                        match kind {
                            FtzKind::I32Sign => {
                                ch |= flushed_i.insert(v);
                                if nonneg_f.contains(&x) {
                                    ch |= nonneg_i.insert(v);
                                }
                            }
                            FtzKind::F32Sign | FtzKind::F32PosZero => {
                                ch |= flushed_f.insert(v);
                                if nonneg_f.contains(&x) {
                                    ch |= nonneg_f.insert(v);
                                }
                            }
                            FtzKind::F32NegZero => {
                                ch |= flushed_f.insert(v);
                            }
                        }
                    }

                    let inst = &self.insts[idx as usize];
                    let ty = &self.types[inst.ty.0 as usize];

                    if *ty == TypeDef::Float {
                        if !flushed_f.contains(&v) {
                            let ok = match &inst.op {
                                Op::Cast(Cast::UiToFp | Cast::SiToFp, _) => true,
                                Op::Cast(Cast::Bitcast, src) => flushed_i.contains(src),
                                Op::Call(fid, args) => {
                                    let name = self.funcs[*fid as usize].name.as_str();
                                    let opc = args.first().and_then(|&a| self.int_value(a));
                                    match (name, opc) {
                                        // Min nonzero f16 = 2^-24 >> 2^-126; Log2/Sqrt/Rsqrt never subnormal.
                                        ("dx.op.legacyF16ToF32", _) => true,
                                        ("dx.op.unary.f32", Some(23 | 24 | 25)) => true,
                                        ("dx.op.unary.f32", Some(6 | 7)) => {
                                            args.get(1).is_some_and(|a| flushed_f.contains(a))
                                        }
                                        ("dx.op.binary.f32", Some(35 | 36)) => {
                                            let both = args
                                                .get(1)
                                                .is_some_and(|a| flushed_f.contains(a))
                                                && args
                                                    .get(2)
                                                    .is_some_and(|b| flushed_f.contains(b));
                                            let clamped = args.iter().skip(1).take(2).any(|&opnd| {
                                                self.fc_float_const_bits(opnd).is_some_and(|bits| {
                                                    let mag = bits & 0x7FFF_FFFF;
                                                    let is_pos = (bits >> 31) == 0;
                                                    (0x0080_0000..=0x7F80_0000).contains(&mag)
                                                        && is_pos == (opc == Some(35))
                                                })
                                            });
                                            both || clamped
                                        }
                                        ("dx.op.tertiary.f32", Some(46)) if mode >= 8 => {
                                            match (args.get(1), args.get(2), args.get(3)) {
                                                (Some(a), Some(b), Some(c)) => {
                                                    (a == b
                                                        || (nonneg_f.contains(a)
                                                            && nonneg_f.contains(b)))
                                                        && nonneg_f.contains(c)
                                                        && nonzero_f.contains(c)
                                                }
                                                _ => false,
                                            }
                                        }
                                        _ => false,
                                    }
                                }
                                Op::Bin(Bin::Add, a, b) => {
                                    // `mode >= 4`: sum of two non-negative values where at least
                                    // one is `>= 2^-126` is in `[2^-126, +Inf]` (never subnormal!).
                                    mode >= 4
                                        && nonneg_f.contains(a)
                                        && nonneg_f.contains(b)
                                        && (nonzero_f.contains(a) || nonzero_f.contains(b))
                                }
                                Op::Bin(Bin::Sub, a, b) => {
                                    self.fc_float_const_bits(*a) == Some(0x8000_0000)
                                        && flushed_f.contains(b)
                                }
                                Op::Select(_, t, f) => {
                                    flushed_f.contains(t) && flushed_f.contains(f)
                                }
                                Op::Phi(edges) => {
                                    !edges.is_empty()
                                        && edges
                                            .iter()
                                            .all(|&(ev, _)| ev == v || flushed_f.contains(&ev))
                                }
                                _ => false,
                            };
                            if ok {
                                flushed_f.insert(v);
                                ch = true;
                            }
                        }

                        if !nonneg_f.contains(&v) {
                            let ok = match &inst.op {
                                Op::Cast(Cast::UiToFp, _) => true,
                                Op::Cast(Cast::Bitcast, src) => nonneg_i.contains(src),
                                Op::Call(fid, args) => {
                                    let name = self.funcs[*fid as usize].name.as_str();
                                    let opc = args.first().and_then(|&a| self.int_value(a));
                                    match (name, opc) {
                                        // FAbs(6), Saturate(7), Exp(21): strictly >= +0.0 (never -0.0 or negative).
                                        // (Excluded: Sqrt(-0.0) = -0.0, Rsqrt(-0.0) = -Inf!)
                                        ("dx.op.unary.f32", Some(6 | 7 | 21)) => true,
                                        // `mode >= 4`: Sqrt(x >= +0.0) >= +0.0; Rsqrt(x >= 2^-126) in [+0.0, 2^63].
                                        ("dx.op.unary.f32", Some(24)) if mode >= 4 => {
                                            args.get(1).is_some_and(|a| nonneg_f.contains(a))
                                        }
                                        ("dx.op.unary.f32", Some(25)) if mode >= 4 => {
                                            args.get(1).is_some_and(|a| {
                                                nonneg_f.contains(a) && nonzero_f.contains(a)
                                            })
                                        }
                                        ("dx.op.binary.f32", Some(35)) => {
                                            let both = args
                                                .get(1)
                                                .is_some_and(|a| nonneg_f.contains(a))
                                                && args
                                                    .get(2)
                                                    .is_some_and(|b| nonneg_f.contains(b));
                                            let pos_const = args.iter().skip(1).take(2).any(|&opnd| {
                                                self.fc_float_const_bits(opnd).is_some_and(|bits| {
                                                    let mag = bits & 0x7FFF_FFFF;
                                                    (bits >> 31) == 0
                                                        && (0x0080_0000..=0x7F80_0000).contains(&mag)
                                                })
                                            });
                                            both || pos_const
                                        }
                                        ("dx.op.binary.f32", Some(36)) => {
                                            args.get(1).is_some_and(|a| nonneg_f.contains(a))
                                                && args.get(2).is_some_and(|b| nonneg_f.contains(b))
                                        }
                                        ("dx.op.tertiary.f32", Some(46)) if mode >= 8 => {
                                            match (args.get(1), args.get(2), args.get(3)) {
                                                (Some(a), Some(b), Some(c)) => {
                                                    (a == b
                                                        || (nonneg_f.contains(a)
                                                            && nonneg_f.contains(b)))
                                                        && nonneg_f.contains(c)
                                                }
                                                _ => false,
                                            }
                                        }
                                        _ => false,
                                    }
                                }
                                Op::Bin(Bin::Mul, a, b) => {
                                    a == b || (nonneg_f.contains(a) && nonneg_f.contains(b))
                                }
                                Op::Bin(Bin::Add, a, b) => {
                                    nonneg_f.contains(a) && nonneg_f.contains(b)
                                }
                                Op::Select(_, t, f) => nonneg_f.contains(t) && nonneg_f.contains(f),
                                Op::Phi(edges) => {
                                    !edges.is_empty()
                                        && edges
                                            .iter()
                                            .all(|&(ev, _)| ev == v || nonneg_f.contains(&ev))
                                }
                                _ => false,
                            };
                            if ok {
                                nonneg_f.insert(v);
                                ch = true;
                            }
                        }

                        if !nonzero_f.contains(&v) {
                            let ok = match &inst.op {
                                Op::Cast(Cast::Bitcast, src) => nonzero_i.contains(src),
                                Op::Call(fid, args) => {
                                    let name = self.funcs[*fid as usize].name.as_str();
                                    let opc = args.first().and_then(|&a| self.int_value(a));
                                    match (name, opc) {
                                        // FMax with positive normal/Inf const or FMin with negative normal/Inf const
                                        // always has |result| >= 2^-126 (never zero or subnormal).
                                        ("dx.op.binary.f32", Some(35 | 36)) => {
                                            args.iter().skip(1).take(2).any(|&opnd| {
                                                self.fc_float_const_bits(opnd).is_some_and(|bits| {
                                                    let mag = bits & 0x7FFF_FFFF;
                                                    let is_pos = (bits >> 31) == 0;
                                                    (0x0080_0000..=0x7F80_0000).contains(&mag)
                                                        && is_pos == (opc == Some(35))
                                                })
                                            })
                                        }
                                        // `mode >= 4`: Sqrt(x >= 2^-126) >= 2^-63; Rsqrt(finite) never ±0.0/subnormal.
                                        ("dx.op.unary.f32", Some(24)) if mode >= 4 => {
                                            args.get(1).is_some_and(|a| {
                                                nonneg_f.contains(a) && nonzero_f.contains(a)
                                            })
                                        }
                                        ("dx.op.unary.f32", Some(25)) if mode >= 4 => {
                                            args.get(1).is_some_and(|a| {
                                                nonneg_f.contains(a) && finite_f.contains(a)
                                            })
                                        }
                                        ("dx.op.tertiary.f32", Some(46)) if mode >= 8 => {
                                            match (args.get(1), args.get(2), args.get(3)) {
                                                (Some(a), Some(b), Some(c)) => {
                                                    (a == b
                                                        || (nonneg_f.contains(a)
                                                            && nonneg_f.contains(b)))
                                                        && nonneg_f.contains(c)
                                                        && nonzero_f.contains(c)
                                                }
                                                _ => false,
                                            }
                                        }
                                        _ => false,
                                    }
                                }
                                Op::Bin(Bin::Add, a, b) if mode >= 4 => {
                                    nonneg_f.contains(a)
                                        && nonneg_f.contains(b)
                                        && (nonzero_f.contains(a) || nonzero_f.contains(b))
                                }
                                Op::Select(_, t, f) => {
                                    nonzero_f.contains(t) && nonzero_f.contains(f)
                                }
                                Op::Phi(edges) => {
                                    !edges.is_empty()
                                        && edges
                                            .iter()
                                            .all(|&(ev, _)| ev == v || nonzero_f.contains(&ev))
                                }
                                _ => false,
                            };
                            if ok {
                                nonzero_f.insert(v);
                                ch = true;
                            }
                        }

                        if mode >= 2 && !finite_f.contains(&v) {
                            let ok = match &inst.op {
                                Op::Cast(Cast::UiToFp | Cast::SiToFp, _) => true,
                                Op::Cast(Cast::Bitcast, src) => finite_i.contains(src),
                                Op::Call(fid, args) => {
                                    let name = self.funcs[*fid as usize].name.as_str();
                                    let opc = args.first().and_then(|&a| self.int_value(a));
                                    match (name, opc) {
                                        // Saturate(7) maps every input (incl. NaN/Inf) to [0.0, 1.0].
                                        ("dx.op.unary.f32", Some(7)) => true,
                                        ("dx.op.unary.f32", Some(6)) => {
                                            args.get(1).is_some_and(|a| finite_f.contains(a))
                                        }
                                        // `mode >= 4`: Sqrt(nonneg & finite) <= 2^64;
                                        // Rsqrt(nonneg & nonzero) in [+0.0, 2^63] (always finite!).
                                        ("dx.op.unary.f32", Some(24)) if mode >= 4 => {
                                            args.get(1).is_some_and(|a| {
                                                nonneg_f.contains(a) && finite_f.contains(a)
                                            })
                                        }
                                        ("dx.op.unary.f32", Some(25)) if mode >= 4 => {
                                            args.get(1).is_some_and(|a| {
                                                nonneg_f.contains(a) && nonzero_f.contains(a)
                                            })
                                        }
                                        ("dx.op.binary.f32", Some(35 | 36)) => {
                                            args.get(1).is_some_and(|a| finite_f.contains(a))
                                                && args
                                                    .get(2)
                                                    .is_some_and(|b| finite_f.contains(b))
                                        }
                                        _ => false,
                                    }
                                }
                                Op::Bin(Bin::Sub, a, b) => {
                                    self.fc_float_const_bits(*a) == Some(0x8000_0000)
                                        && finite_f.contains(b)
                                }
                                Op::Select(_, t, f) => finite_f.contains(t) && finite_f.contains(f),
                                Op::Phi(edges) => {
                                    !edges.is_empty()
                                        && edges
                                            .iter()
                                            .all(|&(ev, _)| ev == v || finite_f.contains(&ev))
                                }
                                _ => false,
                            };
                            if ok {
                                finite_f.insert(v);
                                ch = true;
                            }
                        }

                        if mode >= 5 {
                            // 1. Acyclic finite magnitude bound `max_abs_f` (<= FC_MAX_FINITE).
                            //    Note: `Phi` NEVER allows self-edges `ev == v`, so loop-carried
                            //    recurrences cannot enter `max_abs_f` and every inserted bound is
                            //    exact on first insertion!
                            if !max_abs_f.contains_key(&v) {
                                let mag_opt: Option<f64> = match &inst.op {
                                    Op::Cast(Cast::UiToFp, src) => Some(self.fc_bounded_uint_max(*src)),
                                    Op::Cast(Cast::SiToFp, src) => Some(self.fc_bounded_sint_max(*src)),
                                    Op::Cast(Cast::Bitcast, src) => max_abs_i.get(src).copied(),
                                    Op::Call(fid, args) => {
                                        let name = self.funcs[*fid as usize].name.as_str();
                                        let opc = args.first().and_then(|&a| self.int_value(a));
                                        match (name, opc) {
                                            ("dx.op.unary.f32", Some(7)) => Some(1.0),
                                            ("dx.op.unary.f32", Some(6)) => {
                                                args.get(1).and_then(|a| max_abs_f.get(a).copied())
                                            }
                                            ("dx.op.unary.f32", Some(24)) => args.get(1).and_then(|a| {
                                                if nonneg_f.contains(a) {
                                                    max_abs_f
                                                        .get(a)
                                                        .map(|&m| m.sqrt() * 1.0001)
                                                        .filter(|&m| m <= FC_MAX_FINITE)
                                                } else {
                                                    None
                                                }
                                            }),
                                            ("dx.op.unary.f32", Some(25)) => args.get(1).and_then(|a| {
                                                min_pos_f
                                                    .get(a)
                                                    .map(|&lo| (1.0 / lo.sqrt()) * 1.0001)
                                                    .filter(|&m| m <= FC_MAX_FINITE)
                                            }),
                                            ("dx.op.binary.f32", Some(35 | 36)) => {
                                                match (
                                                    args.get(1).and_then(|a| max_abs_f.get(a)),
                                                    args.get(2).and_then(|b| max_abs_f.get(b)),
                                                ) {
                                                    (Some(&ma), Some(&mb)) => Some(ma.max(mb)),
                                                    _ => None,
                                                }
                                            }
                                            ("dx.op.tertiary.f32", Some(46)) => {
                                                match (
                                                    args.get(1).and_then(|a| max_abs_f.get(a)),
                                                    args.get(2).and_then(|b| max_abs_f.get(b)),
                                                    args.get(3).and_then(|c| max_abs_f.get(c)),
                                                ) {
                                                    (Some(&ma), Some(&mb), Some(&mc)) => {
                                                        let m = ma * mb + mc;
                                                        (m <= FC_MAX_FINITE).then_some(m)
                                                    }
                                                    _ => None,
                                                }
                                            }
                                            _ => None,
                                        }
                                    }
                                    Op::Bin(Bin::Add | Bin::Sub, a, b) => {
                                        match (max_abs_f.get(a), max_abs_f.get(b)) {
                                            (Some(&ma), Some(&mb)) => {
                                                let m = ma + mb;
                                                (m <= FC_MAX_FINITE).then_some(m)
                                            }
                                            _ => None,
                                        }
                                    }
                                    Op::Bin(Bin::Mul, a, b) => {
                                        match (max_abs_f.get(a), max_abs_f.get(b)) {
                                            (Some(&ma), Some(&mb)) => {
                                                let m = ma * mb;
                                                (m <= FC_MAX_FINITE).then_some(m)
                                            }
                                            _ => None,
                                        }
                                    }
                                    Op::Bin(Bin::SDiv, num, den) => {
                                        match (max_abs_f.get(num), min_pos_f.get(den)) {
                                            (Some(&mn), Some(&lo_d)) => {
                                                let m = (mn / lo_d) * 1.0001;
                                                (m <= FC_MAX_FINITE).then_some(m)
                                            }
                                            _ => None,
                                        }
                                    }
                                    Op::Select(_, t, f) => {
                                        match (max_abs_f.get(t), max_abs_f.get(f)) {
                                            (Some(&mt), Some(&mf)) => Some(mt.max(mf)),
                                            _ => None,
                                        }
                                    }
                                    Op::Phi(edges) => {
                                        if !edges.is_empty()
                                            && edges.iter().all(|&(ev, _)| max_abs_f.contains_key(&ev))
                                        {
                                            let mut m = 0.0f64;
                                            for &(ev, _) in edges {
                                                m = m.max(max_abs_f[&ev]);
                                            }
                                            Some(m)
                                        } else {
                                            None
                                        }
                                    }
                                    _ => None,
                                };
                                if let Some(m) = mag_opt {
                                    max_abs_f.insert(v, m);
                                    finite_f.insert(v);
                                    ch = true;
                                }
                            }

                            // 2. Dyadic grid exponent `grid_f` (`g >= -126`, requires finite `max_abs_f`).
                            //    Proves every representable binary32 value is an exact integer multiple
                            //    of `2^g` (so `±0.0` or normal `>= 2^-126`, NEVER subnormal!).
                            if max_abs_f.contains_key(&v) && !grid_f.contains_key(&v) {
                                let grid_opt: Option<i16> = match &inst.op {
                                    Op::Cast(Cast::UiToFp | Cast::SiToFp, _) => Some(0),
                                    Op::Cast(Cast::Bitcast, src) => grid_i.get(src).copied(),
                                    Op::Call(fid, args) => {
                                        let name = self.funcs[*fid as usize].name.as_str();
                                        let opc = args.first().and_then(|&a| self.int_value(a));
                                        match (name, opc) {
                                            ("dx.op.unary.f32", Some(6)) => {
                                                args.get(1).and_then(|a| grid_f.get(a).copied())
                                            }
                                            ("dx.op.unary.f32", Some(7)) => args
                                                .get(1)
                                                .and_then(|a| grid_f.get(a).map(|&g| g.min(0))),
                                            ("dx.op.binary.f32", Some(35 | 36)) => {
                                                match (
                                                    args.get(1).and_then(|a| grid_f.get(a)),
                                                    args.get(2).and_then(|b| grid_f.get(b)),
                                                ) {
                                                    (Some(&ga), Some(&gb)) => Some(ga.min(gb)),
                                                    _ => None,
                                                }
                                            }
                                            ("dx.op.tertiary.f32", Some(46)) => {
                                                match (
                                                    args.get(1).and_then(|a| grid_f.get(a)),
                                                    args.get(2).and_then(|b| grid_f.get(b)),
                                                    args.get(3).and_then(|c| grid_f.get(c)),
                                                ) {
                                                    (Some(&ga), Some(&gb), Some(&gc)) => {
                                                        let g_ab = if max_abs_f
                                                            .get(args.get(1).unwrap())
                                                            == Some(&0.0)
                                                            || max_abs_f
                                                                .get(args.get(2).unwrap())
                                                                == Some(&0.0)
                                                        {
                                                            FC_GRID_ZERO as i32
                                                        } else {
                                                            (ga as i32 + gb as i32)
                                                                .min(FC_GRID_ZERO as i32)
                                                        };
                                                        let g = g_ab.min(gc as i32);
                                                        (g >= -126).then_some(g as i16)
                                                    }
                                                    _ => None,
                                                }
                                            }
                                            _ => None,
                                        }
                                    }
                                    Op::Bin(Bin::Add | Bin::Sub, a, b) => {
                                        match (grid_f.get(a), grid_f.get(b)) {
                                            (Some(&ga), Some(&gb)) => Some(ga.min(gb)),
                                            _ => None,
                                        }
                                    }
                                    Op::Bin(Bin::Mul, a, b) => {
                                        if max_abs_f[&v] == 0.0 {
                                            Some(FC_GRID_ZERO)
                                        } else {
                                            match (grid_f.get(a), grid_f.get(b)) {
                                                (Some(&ga), Some(&gb)) => {
                                                    let g = (ga as i32 + gb as i32)
                                                        .min(FC_GRID_ZERO as i32);
                                                    (g >= -126).then_some(g as i16)
                                                }
                                                _ => None,
                                            }
                                        }
                                    }
                                    Op::Select(_, t, f) => match (grid_f.get(t), grid_f.get(f)) {
                                        (Some(&gt), Some(&gf)) => Some(gt.min(gf)),
                                        _ => None,
                                    },
                                    Op::Phi(edges) => {
                                        if !edges.is_empty()
                                            && edges.iter().all(|&(ev, _)| grid_f.contains_key(&ev))
                                        {
                                            let mut g = FC_GRID_ZERO;
                                            for &(ev, _) in edges {
                                                g = g.min(grid_f[&ev]);
                                            }
                                            Some(g)
                                        } else {
                                            None
                                        }
                                    }
                                    _ => None,
                                };
                                if let Some(g) = grid_opt {
                                    grid_f.insert(v, g);
                                    flushed_f.insert(v);
                                    ch = true;
                                }
                            }

                            // 3. Strict positive lower bound `min_pos_f` (`>= 2^-60`): recognizes
                            //    `skin_unorm8`'s `safe_denom = select(sum == 0.0, 1.0, sc * sum)`,
                            //    its finite reciprocal `inv = 1.0 / safe_denom`, and normalized
                            //    weights `w_k = scaled_k * inv` (flushed + finite + nonneg!).
                            if !min_pos_f.contains_key(&v) {
                                let lo_opt: Option<f64> = match &inst.op {
                                    Op::Select(cond, t, f) => {
                                        if let (Some(&pt), Some(&pf)) =
                                            (min_pos_f.get(t), min_pos_f.get(f))
                                        {
                                            Some(pt.min(pf))
                                        } else if let V::Inst(ci) = *cond
                                            && let Op::Cmp(pred::OEQ, ca, cb) =
                                                self.insts[ci as usize].op
                                            && let Some(&pt) = min_pos_f.get(t)
                                        {
                                            let sum_cand = if self
                                                .fc_float_const_bits(cb)
                                                .is_some_and(|b| (b & 0x7FFF_FFFF) == 0)
                                            {
                                                Some(ca)
                                            } else if self
                                                .fc_float_const_bits(ca)
                                                .is_some_and(|b| (b & 0x7FFF_FFFF) == 0)
                                            {
                                                Some(cb)
                                            } else {
                                                None
                                            };
                                            sum_cand.and_then(|sum_v| {
                                                if !nonneg_f.contains(&sum_v)
                                                    || grid_f.get(&sum_v).copied().unwrap_or(-1) < 0
                                                    || max_abs_f.get(&sum_v).copied().unwrap_or(f64::INFINITY)
                                                        > 1.0e7
                                                {
                                                    return None;
                                                }
                                                let V::Inst(fi) = *f else { return None };
                                                let Op::Bin(Bin::Mul, ma, mb) =
                                                    self.insts[fi as usize].op
                                                else {
                                                    return None;
                                                };
                                                let sc = if ma == sum_v {
                                                    mb
                                                } else if mb == sum_v {
                                                    ma
                                                } else {
                                                    return None;
                                                };
                                                let ps = *min_pos_f.get(&sc)?;
                                                let lo = pt.min(ps);
                                                (lo >= FC_MIN_POS_FLOOR).then_some(lo)
                                            })
                                        } else {
                                            None
                                        }
                                    }
                                    Op::Bin(Bin::SDiv, num, den) => {
                                        if let (Some(&lo_n), Some(&hi_d)) =
                                            (min_pos_f.get(num), max_abs_f.get(den))
                                            && min_pos_f.contains_key(den)
                                            && hi_d > 0.0
                                        {
                                            let lo_q = (lo_n / hi_d) * 0.999;
                                            (lo_q >= FC_MIN_POS_FLOOR).then_some(lo_q)
                                        } else {
                                            None
                                        }
                                    }
                                    Op::Bin(Bin::Mul, a, b) => {
                                        if let (Some(&pa), Some(&pb)) =
                                            (min_pos_f.get(a), min_pos_f.get(b))
                                        {
                                            let lo = (pa * pb) * 0.999;
                                            (lo >= FC_MIN_POS_FLOOR).then_some(lo)
                                        } else {
                                            None
                                        }
                                    }
                                    Op::Bin(Bin::Add, a, b) => {
                                        if nonneg_f.contains(a)
                                            && nonneg_f.contains(b)
                                            && max_abs_f.contains_key(a)
                                            && max_abs_f.contains_key(b)
                                        {
                                            match (min_pos_f.get(a), min_pos_f.get(b)) {
                                                (Some(&pa), Some(&pb)) => Some(pa + pb),
                                                (Some(&p), None) | (None, Some(&p)) => Some(p),
                                                (None, None) => None,
                                            }
                                        } else {
                                            None
                                        }
                                    }
                                    Op::Phi(edges) => {
                                        if !edges.is_empty()
                                            && edges.iter().all(|&(ev, _)| min_pos_f.contains_key(&ev))
                                        {
                                            let mut lo = f64::INFINITY;
                                            for &(ev, _) in edges {
                                                lo = lo.min(min_pos_f[&ev]);
                                            }
                                            (lo >= FC_MIN_POS_FLOOR).then_some(lo)
                                        } else {
                                            None
                                        }
                                    }
                                    _ => None,
                                };
                                if let Some(lo) = lo_opt {
                                    min_pos_f.insert(v, lo);
                                    nonneg_f.insert(v);
                                    nonzero_f.insert(v);
                                    flushed_f.insert(v);
                                    ch = true;
                                }
                            }

                            // 4. `SDiv` non-negativity + `Mul(grid >= -60, min_pos >= 2^-60)` flushed
                            //    (proves `w_k = scaled_k * inv` is flushed even though `inv` is not
                            //    on a dyadic grid: `w_k == 0 || |w_k| >= 2^-120 >> FLT_MIN`!).
                            if let Op::Bin(Bin::SDiv, num, den) = &inst.op
                                && nonneg_f.contains(num)
                                && finite_f.contains(num)
                                && min_pos_f.contains_key(den)
                                && !nonneg_f.contains(&v)
                            {
                                nonneg_f.insert(v);
                                ch = true;
                            }
                            if let Op::Bin(Bin::Mul, a, b) = &inst.op
                                && !flushed_f.contains(&v)
                                && max_abs_f.contains_key(&v)
                            {
                                let a_grid_ok = grid_f.get(a).is_some_and(|&g| g >= -60);
                                let b_grid_ok = grid_f.get(b).is_some_and(|&g| g >= -60);
                                let a_pos_ok = min_pos_f.contains_key(a);
                                let b_pos_ok = min_pos_f.contains_key(b);
                                if (a_grid_ok && b_pos_ok)
                                    || (b_grid_ok && a_pos_ok)
                                    || (a_pos_ok && b_pos_ok)
                                {
                                    flushed_f.insert(v);
                                    ch = true;
                                }
                            }
                        }
                    } else if *ty == TypeDef::Int(32) {
                        let sign_only_src = |op: &Op| -> Option<(V, bool)> {
                            if mode < 3 {
                                return None;
                            }
                            match *op {
                                Op::Bin(Bin::And, a, b) => {
                                    if self.int_value(b) == Some(0x7FFF_FFFF) {
                                        Some((a, true))
                                    } else if self.int_value(a) == Some(0x7FFF_FFFF) {
                                        Some((b, true))
                                    } else {
                                        None
                                    }
                                }
                                Op::Bin(Bin::Xor | Bin::Or, a, b) => {
                                    if self.int_value(b).map(|k| k as u32) == Some(0x8000_0000) {
                                        Some((a, false))
                                    } else if self.int_value(a).map(|k| k as u32)
                                        == Some(0x8000_0000)
                                    {
                                        Some((b, false))
                                    } else {
                                        None
                                    }
                                }
                                _ => None,
                            }
                        };
                        if !flushed_i.contains(&v) {
                            let ok = match &inst.op {
                                Op::Cast(Cast::Bitcast, src) => flushed_f.contains(src),
                                Op::Select(_, t, f) => {
                                    flushed_i.contains(t) && flushed_i.contains(f)
                                }
                                Op::Phi(edges) => {
                                    !edges.is_empty()
                                        && edges
                                            .iter()
                                            .all(|&(ev, _)| ev == v || flushed_i.contains(&ev))
                                }
                                other => sign_only_src(other)
                                    .is_some_and(|(s, _)| flushed_i.contains(&s)),
                            };
                            if ok {
                                flushed_i.insert(v);
                                ch = true;
                            }
                        }
                        if !nonneg_i.contains(&v) {
                            let ok = match &inst.op {
                                Op::Cast(Cast::Bitcast, src) => nonneg_f.contains(src),
                                Op::Select(_, t, f) => nonneg_i.contains(t) && nonneg_i.contains(f),
                                Op::Phi(edges) => {
                                    !edges.is_empty()
                                        && edges
                                            .iter()
                                            .all(|&(ev, _)| ev == v || nonneg_i.contains(&ev))
                                }
                                other => sign_only_src(other)
                                    .is_some_and(|(s, clears_sign)| clears_sign && finite_i.contains(&s)),
                            };
                            if ok {
                                nonneg_i.insert(v);
                                ch = true;
                            }
                        }
                        if !nonzero_i.contains(&v) {
                            let ok = match &inst.op {
                                Op::Cast(Cast::Bitcast, src) => nonzero_f.contains(src),
                                Op::Select(_, t, f) => {
                                    nonzero_i.contains(t) && nonzero_i.contains(f)
                                }
                                Op::Phi(edges) => {
                                    !edges.is_empty()
                                        && edges
                                            .iter()
                                            .all(|&(ev, _)| ev == v || nonzero_i.contains(&ev))
                                }
                                other => sign_only_src(other)
                                    .is_some_and(|(s, _)| nonzero_i.contains(&s)),
                            };
                            if ok {
                                nonzero_i.insert(v);
                                ch = true;
                            }
                        }
                        if mode >= 2 && !finite_i.contains(&v) {
                            let ok = match &inst.op {
                                Op::Cast(Cast::Bitcast, src) => finite_f.contains(src),
                                Op::Select(_, t, f) => finite_i.contains(t) && finite_i.contains(f),
                                Op::Phi(edges) => {
                                    !edges.is_empty()
                                        && edges
                                            .iter()
                                            .all(|&(ev, _)| ev == v || finite_i.contains(&ev))
                                }
                                other => sign_only_src(other)
                                    .is_some_and(|(s, _)| finite_i.contains(&s)),
                            };
                            if ok {
                                finite_i.insert(v);
                                ch = true;
                            }
                        }
                        if mode >= 5 {
                            if !max_abs_i.contains_key(&v) {
                                let mag_opt = match &inst.op {
                                    Op::Cast(Cast::Bitcast, src) => max_abs_f.get(src).copied(),
                                    Op::Select(_, t, f) => {
                                        match (max_abs_i.get(t), max_abs_i.get(f)) {
                                            (Some(&mt), Some(&mf)) => Some(mt.max(mf)),
                                            _ => None,
                                        }
                                    }
                                    Op::Phi(edges) => {
                                        if !edges.is_empty()
                                            && edges.iter().all(|&(ev, _)| max_abs_i.contains_key(&ev))
                                        {
                                            let mut m = 0.0f64;
                                            for &(ev, _) in edges {
                                                m = m.max(max_abs_i[&ev]);
                                            }
                                            Some(m)
                                        } else {
                                            None
                                        }
                                    }
                                    other => sign_only_src(other)
                                        .and_then(|(s, _)| max_abs_i.get(&s).copied()),
                                };
                                if let Some(m) = mag_opt {
                                    max_abs_i.insert(v, m);
                                    finite_i.insert(v);
                                    ch = true;
                                }
                            }
                            if max_abs_i.contains_key(&v) && !grid_i.contains_key(&v) {
                                let grid_opt = match &inst.op {
                                    Op::Cast(Cast::Bitcast, src) => grid_f.get(src).copied(),
                                    Op::Select(_, t, f) => match (grid_i.get(t), grid_i.get(f)) {
                                        (Some(&gt), Some(&gf)) => Some(gt.min(gf)),
                                        _ => None,
                                    },
                                    Op::Phi(edges) => {
                                        if !edges.is_empty()
                                            && edges.iter().all(|&(ev, _)| grid_i.contains_key(&ev))
                                        {
                                            let mut g = FC_GRID_ZERO;
                                            for &(ev, _) in edges {
                                                g = g.min(grid_i[&ev]);
                                            }
                                            Some(g)
                                        } else {
                                            None
                                        }
                                    }
                                    other => sign_only_src(other)
                                        .and_then(|(s, _)| grid_i.get(&s).copied()),
                                };
                                if let Some(g) = grid_opt {
                                    grid_i.insert(v, g);
                                    flushed_i.insert(v);
                                    ch = true;
                                }
                            }
                        }
                    }
                }
            }
            if !ch {
                break;
            }
        }

        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut changed = !fmax0_folded.is_empty();

        // `W5-1` (`V9-3A`, `mode >= 7`): Collect dominated branch nonzero / `!m5z` facts
        // on unique-predecessor branch target edges (`tree.preds[target] == [b]`).
        let mut dom_tree_opt: Option<Tree> = None;
        let mut owner: Vec<usize> = Vec::new();
        let mut dom_facts: HashMap<V, Vec<(usize, DomFacts)>> = HashMap::new();
        if mode >= 7 {
            let tree = self.dominator_tree();
            owner = vec![usize::MAX; self.insts.len()];
            for &b in &tree.order {
                for &idx in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                    owner[idx as usize] = b;
                }
            }
            let record_fact = |facts: &mut HashMap<V, Vec<(usize, DomFacts)>>,
                               v: V,
                               root: usize,
                               f: DomFacts| {
                if !(f.pos_nz || f.pos_normal || f.mag_nz || f.not_m5z) {
                    return;
                }
                facts.entry(v).or_default().push((root, f));
                // If `v = ftz(orig_y)` and `not_m5z` holds for `v`, then `m5z(orig_y)` MUST
                // be false (otherwise `v` would be `±0.0`), so `orig_y === v` bit-for-bit!
                if f.not_m5z
                    && let V::Inst(vi) = v
                    && let Some(&(kind, orig_y, _)) = ftz_sites.get(&vi)
                    && !matches!(kind, FtzKind::I32Sign)
                {
                    facts.entry(orig_y).or_default().push((root, f));
                }
            };
            let is_i1_true = |v: V| -> bool {
                let V::Const(ci) = v else { return false };
                self.types[self.consts[ci as usize].0.0 as usize] == TypeDef::Int(1)
                    && matches!(self.consts[ci as usize].1, Const::Int(k) if (k & 1) != 0)
            };
            let extract_cond_facts = |cond: V,
                                      want_true: bool,
                                      root: usize,
                                      facts: &mut HashMap<V, Vec<(usize, DomFacts)>>| {
                let mut stack: Vec<(V, bool, u8)> = vec![(cond, want_true, 0)];
                while let Some((cur, wt, depth)) = stack.pop() {
                    if depth > 4 {
                        continue;
                    }
                    let V::Inst(ci) = cur else { continue };
                    // 1. Direct `m5z(x)` (`fcmp olt FAbs(x), FLT_MIN`): on false edge, `!m5z(x)`.
                    if !wt
                        && let Some(x) = self.fc_is_m5_zero_input(cur)
                    {
                        record_fact(
                            facts,
                            x,
                            root,
                            DomFacts {
                                not_m5z: true,
                                mag_nz: true,
                                ..DomFacts::default()
                            },
                        );
                        continue;
                    }
                    match self.insts[ci as usize].op {
                        Op::Bin(Bin::Xor, a, b) => {
                            if is_i1_true(b) {
                                stack.push((a, !wt, depth + 1));
                            } else if is_i1_true(a) {
                                stack.push((b, !wt, depth + 1));
                            }
                        }
                        Op::Bin(Bin::And, a, b) if wt => {
                            stack.push((a, true, depth + 1));
                            stack.push((b, true, depth + 1));
                        }
                        Op::Bin(Bin::Or, a, b) if !wt => {
                            stack.push((a, false, depth + 1));
                            stack.push((b, false, depth + 1));
                        }
                        Op::Cmp(p, lhs, rhs) => {
                            // Float comparisons (`fcmp`).
                            let handle_fcmp = |pred_code: u8,
                                               x: V,
                                               k_bits: u32,
                                               facts: &mut HashMap<V, Vec<(usize, DomFacts)>>| {
                                let mag = k_bits & 0x7FFF_FFFF;
                                let is_pos = (k_bits >> 31) == 0;
                                let is_zero = mag == 0;
                                let is_pos_norm = is_pos && (0x0080_0000..=0x7F80_0000).contains(&mag);
                                let is_neg_norm = !is_pos && (0x0080_0000..=0x7F80_0000).contains(&mag);
                                let is_pos_sub = is_pos && mag > 0 && mag < 0x0080_0000;
                                let mut f = DomFacts::default();
                                match pred_code {
                                    pred::OGT => {
                                        if is_pos_norm {
                                            f.pos_nz = true;
                                            f.pos_normal = true;
                                            f.mag_nz = true;
                                            f.not_m5z = true;
                                        } else if is_zero || is_pos_sub {
                                            f.pos_nz = true;
                                            f.mag_nz = true;
                                            if flushed_f.contains(&x) {
                                                f.pos_normal = true;
                                                f.not_m5z = true;
                                            }
                                        }
                                    }
                                    pred::OGE => {
                                        if is_pos_norm {
                                            f.pos_nz = true;
                                            f.pos_normal = true;
                                            f.mag_nz = true;
                                            f.not_m5z = true;
                                        }
                                        // Under DAZ, `x >= +subnormal` holds for `±0.0` and
                                        // `-subnormal`; do not infer `pos_nz`/`mag_nz`/`not_m5z`.
                                    }
                                    pred::OLT | pred::OLE => {
                                        if is_neg_norm {
                                            f.mag_nz = true;
                                            f.not_m5z = true;
                                        }
                                    }
                                    // LLVM `FCMP_ONE = 6` (not emitted by AMD lowering, may appear in bitcode).
                                    6 => {
                                        if is_zero {
                                            f.mag_nz = true;
                                            if flushed_f.contains(&x) {
                                                f.not_m5z = true;
                                            }
                                        }
                                    }
                                    pred::UNE | pred::UGT => {
                                        // Includes `NaN`, which has `(ix & 0x7fff_ffff) > 0x7f80_0000 >= FLT_MIN`,
                                        // so `m5z(NaN) == false` and `mag != 0`!
                                        if is_zero {
                                            f.mag_nz = true;
                                            if flushed_f.contains(&x) {
                                                f.not_m5z = true;
                                            }
                                        } else if pred_code == pred::UGT && is_pos_norm {
                                            f.mag_nz = true;
                                            f.not_m5z = true;
                                        }
                                    }
                                    pred::UGE => {
                                        if is_pos_norm {
                                            f.mag_nz = true;
                                            f.not_m5z = true;
                                        }
                                    }
                                    pred::ULT | pred::ULE => {
                                        if is_neg_norm {
                                            f.mag_nz = true;
                                            f.not_m5z = true;
                                        }
                                    }
                                    _ => {}
                                }
                                record_fact(facts, x, root, f);
                            };

                            if p <= pred::TRUE {
                                // Invert predicate when on the `false` branch (`!wt`).
                                let eff_p = if wt {
                                    p
                                } else {
                                    match p {
                                        pred::OEQ => pred::UNE,
                                        pred::OGT => pred::ULE,
                                        pred::OGE => pred::ULT,
                                        pred::OLT => pred::UGE,
                                        pred::OLE => pred::UGT,
                                        6 => pred::UEQ,
                                        pred::UEQ => 6,
                                        pred::UGT => pred::OLE,
                                        pred::UGE => pred::OLT,
                                        pred::ULT => pred::OGE,
                                        pred::ULE => pred::OGT,
                                        pred::UNE => pred::OEQ,
                                        _ => pred::FALSE,
                                    }
                                };
                                let swap_p = |q: u8| -> u8 {
                                    match q {
                                        pred::OGT => pred::OLT,
                                        pred::OGE => pred::OLE,
                                        pred::OLT => pred::OGT,
                                        pred::OLE => pred::OGE,
                                        pred::UGT => pred::ULT,
                                        pred::UGE => pred::ULE,
                                        pred::ULT => pred::UGT,
                                        pred::ULE => pred::UGE,
                                        other => other,
                                    }
                                };
                                if let Some(kb) = self.fc_float_const_bits(rhs) {
                                    handle_fcmp(eff_p, lhs, kb, facts);
                                } else if let Some(kb) = self.fc_float_const_bits(lhs) {
                                    handle_fcmp(swap_p(eff_p), rhs, kb, facts);
                                }
                            } else {
                                // Integer `icmp ne/eq` against 0 on `and(bitcast(x), 0x7fff_ffff)`
                                // or `bitcast(x)` (only when `nonneg_f.contains(&x)`!).
                                let is_ne_zero =
                                    (wt && p == pred::NE) || (!wt && p == pred::EQ);
                                if is_ne_zero {
                                    let other = if self.int_value(rhs) == Some(0) {
                                        Some(lhs)
                                    } else if self.int_value(lhs) == Some(0) {
                                        Some(rhs)
                                    } else {
                                        None
                                    };
                                    if let Some(V::Inst(oi)) = other {
                                        match self.insts[oi as usize].op {
                                            Op::Bin(Bin::And, ma, mb) => {
                                                let masked = if self.int_value(mb) == Some(0x7FFF_FFFF) {
                                                    Some(ma)
                                                } else if self.int_value(ma) == Some(0x7FFF_FFFF) {
                                                    Some(mb)
                                                } else {
                                                    None
                                                };
                                                if let Some(V::Inst(bi)) = masked
                                                    && let Op::Cast(Cast::Bitcast, fx) =
                                                        self.insts[bi as usize].op
                                                    && self.types[self.insts[bi as usize].ty.0 as usize]
                                                        == TypeDef::Int(32)
                                                {
                                                    let f = DomFacts {
                                                        mag_nz: true,
                                                        not_m5z: flushed_f.contains(&fx),
                                                        ..DomFacts::default()
                                                    };
                                                    record_fact(facts, fx, root, f);
                                                }
                                            }
                                            Op::Cast(Cast::Bitcast, fx)
                                                if self.types[self.insts[oi as usize].ty.0 as usize]
                                                    == TypeDef::Int(32)
                                                    && nonneg_f.contains(&fx) =>
                                            {
                                                // Safe ONLY because `nonneg_f` rules out `-0.0` (`0x8000_0000`)!
                                                let f = DomFacts {
                                                    mag_nz: true,
                                                    not_m5z: flushed_f.contains(&fx),
                                                    ..DomFacts::default()
                                                };
                                                record_fact(facts, fx, root, f);
                                            }
                                            _ => {}
                                        }
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
            };

            for &b in &tree.order {
                let Some(Term::CondBr(cond_v, t_bb, f_bb)) = self.blocks[b].term else {
                    continue;
                };
                if t_bb == f_bb {
                    continue;
                }
                if t_bb != 0 && tree.preds[t_bb] == [b] {
                    extract_cond_facts(cond_v, true, t_bb, &mut dom_facts);
                }
                if f_bb != 0 && tree.preds[f_bb] == [b] {
                    extract_cond_facts(cond_v, false, f_bb, &mut dom_facts);
                }
            }
            dom_tree_opt = Some(tree);
        }

        let dom_query = |v: V, site_idx: u32| -> DomFacts {
            let Some(tree) = dom_tree_opt.as_ref() else {
                return DomFacts::default();
            };
            let bb = owner[site_idx as usize];
            if bb == usize::MAX {
                return DomFacts::default();
            }
            let mut acc = DomFacts::default();
            if let Some(entries) = dom_facts.get(&v) {
                for &(root, f) in entries {
                    if fc_dom_check(tree, root, bb) {
                        acc.pos_nz |= f.pos_nz;
                        acc.pos_normal |= f.pos_normal;
                        acc.mag_nz |= f.mag_nz;
                        acc.not_m5z |= f.not_m5z;
                    }
                }
            }
            acc
        };

        for (&idx, &(kind, x, fv)) in &ftz_sites {
            let df = dom_query(x, idx);
            let can_drop = df.not_m5z
                || match kind {
                    FtzKind::I32Sign | FtzKind::F32Sign => flushed_f.contains(&x),
                    FtzKind::F32PosZero => {
                        flushed_f.contains(&x)
                            && (nonneg_f.contains(&x) || nonzero_f.contains(&x) || df.pos_nz)
                    }
                    FtzKind::F32NegZero => flushed_f.contains(&x) && nonzero_f.contains(&x),
                };
            if can_drop {
                repl[idx as usize] = Some(fv);
                changed = true;
            }
        }
        // `W4-3` (`V8-1B`, `mode >= 6`): Multi-hop SOZ + subnormal-insensitive consumer check
        // for `FMax`/`FMin` `max_min_sz` (+ optional single-use trailing `ftz`).
        // Tracks any `legacy_mul` whose `m5z` guard we relied upon so `lmul_sites` does not
        // also drop that guard in the same pass!
        let mut protected_lmuls: HashSet<u32> = HashSet::new();
        let fc_is_large_finite = |bits: u32| -> bool {
            let mag = bits & 0x7FFF_FFFF;
            // `2^-100 = 0x0D80_0000` (`0.5 * ulp(2^-100) = 2^-124 > 2^-126 = FLT_MIN`), `< +Inf`.
            (0x0D80_0000..0x7F80_0000).contains(&mag)
        };
        // Map `x_f32 -> ftz_idx` for `ftz` sites whose `x` is a `max_min_sz` result.
        let mut ftz_by_src: HashMap<u32, Vec<u32>> = HashMap::new();
        if mode >= 6 {
            for (&fidx, &(_, x, _)) in &ftz_sites {
                if let V::Inst(xi) = x {
                    ftz_by_src.entry(xi).or_default().push(fidx);
                }
            }
        }
        let check_subnormal_soz_insensitive =
            |start_idx: u32,
             users: &[Vec<u32>],
             term_used: &[bool],
             used_lmuls: &mut Vec<u32>|
             -> bool {
                if term_used[start_idx as usize] || users[start_idx as usize].is_empty() {
                    return false;
                }
                let mut visited: HashSet<u32> = HashSet::new();
                let mut todo: Vec<(u32, bool)> = vec![(start_idx, false)];
                visited.insert(start_idx);
                while let Some((cur_i, is_fabs)) = todo.pop() {
                    if term_used[cur_i as usize] {
                        return false;
                    }
                    let cur_v = V::Inst(cur_i);
                    for &u in &users[cur_i as usize] {
                        match &self.insts[u as usize].op {
                            Op::Cast(Cast::Bitcast, _)
                                if !is_fabs
                                    && matches!(
                                        self.types[self.insts[u as usize].ty.0 as usize],
                                        TypeDef::Float | TypeDef::Int(32)
                                    ) =>
                            {
                                if visited.insert(u) {
                                    if visited.len() > 64 {
                                        return false;
                                    }
                                    todo.push((u, false));
                                }
                            }
                            Op::Phi(_) if !is_fabs => {
                                if visited.insert(u) {
                                    if visited.len() > 64 {
                                        return false;
                                    }
                                    todo.push((u, false));
                                }
                            }
                            Op::Select(c, _, _) if !is_fabs && *c != cur_v => {
                                if visited.insert(u) {
                                    if visited.len() > 64 {
                                        return false;
                                    }
                                    todo.push((u, false));
                                }
                            }
                            Op::Bin(Bin::Add | Bin::Sub, x, y)
                                if !is_fabs
                                    && self.types[self.insts[u as usize].ty.0 as usize]
                                        == TypeDef::Float =>
                            {
                                let other = if *x == cur_v && *y != cur_v {
                                    *y
                                } else if *y == cur_v && *x != cur_v {
                                    *x
                                } else {
                                    return false;
                                };
                                if !self
                                    .fc_float_const_bits(other)
                                    .is_some_and(fc_is_large_finite)
                                {
                                    return false;
                                }
                            }
                            Op::Cmp(p, x, y) if *p <= pred::TRUE => {
                                if is_fabs
                                    && *p == pred::OLT
                                    && *x == cur_v
                                    && self.fc_float_const_bits(*y) == Some(0x0080_0000)
                                {
                                    continue;
                                }
                                if is_fabs {
                                    return false;
                                }
                                let other = if *x == cur_v && *y != cur_v {
                                    *y
                                } else if *y == cur_v && *x != cur_v {
                                    *x
                                } else {
                                    return false;
                                };
                                if !self
                                    .fc_float_const_bits(other)
                                    .is_some_and(fc_is_large_finite)
                                {
                                    return false;
                                }
                            }
                            Op::Bin(Bin::Mul, _, _)
                                if !is_fabs
                                    && self.types[self.insts[u as usize].ty.0 as usize]
                                        == TypeDef::Float =>
                            {
                                if term_used[u as usize] || users[u as usize].len() != 1 {
                                    return false;
                                }
                                let sel = users[u as usize][0];
                                let Some((_, pair, _, _, _)) = self.match_legacy_mul(sel) else {
                                    return false;
                                };
                                let guarded = match pair {
                                    Some((_, x0, _, x1)) => x0 == cur_v || x1 == cur_v,
                                    None => {
                                        let Op::Select(sc, _, _) = self.insts[sel as usize].op
                                        else {
                                            return false;
                                        };
                                        self.fc_is_m5_zero_input(sc) == Some(cur_v)
                                    }
                                };
                                if !guarded {
                                    return false;
                                }
                                used_lmuls.push(sel);
                            }
                            Op::Call(fid, args)
                                if !is_fabs
                                    && self.funcs[*fid as usize].name == "dx.op.unary.f32"
                                    && args.first().and_then(|&a| self.int_value(a)) == Some(6) =>
                            {
                                if visited.insert(u) {
                                    if visited.len() > 64 {
                                        return false;
                                    }
                                    todo.push((u, true));
                                }
                            }
                            _ => return false,
                        }
                    }
                }
                true
            };

        for &(idx, is_m5z, a, b_op, fv) in &sz_sites {
            let da = dom_query(a, idx);
            let db = dom_query(b_op, idx);
            let a_nonneg = nonneg_f.contains(&a) || da.pos_nz;
            let b_nonneg = nonneg_f.contains(&b_op) || db.pos_nz;
            let a_flushed = flushed_f.contains(&a) || da.pos_normal;
            let b_flushed = flushed_f.contains(&b_op) || db.pos_normal;
            let can_drop = if is_m5z {
                nonzero_f.contains(&a)
                    || nonzero_f.contains(&b_op)
                    || da.not_m5z
                    || db.not_m5z
                    || (a_flushed && b_flushed && a_nonneg && b_nonneg)
            } else {
                nonzero_f.contains(&a)
                    || nonzero_f.contains(&b_op)
                    || da.not_m5z
                    || db.not_m5z
                    || da.mag_nz
                    || db.mag_nz
                    || (a_nonneg && b_nonneg)
            };
            if can_drop {
                repl[idx as usize] = Some(fv);
                changed = true;
            } else if mode >= 6 {
                let mut dropped_with_ftz = false;
                if let Some(ftzs) = ftz_by_src.get(&idx)
                    && ftzs.len() == 1
                {
                    let ftz_idx = ftzs[0];
                    let (_, _, passthrough) = ftz_sites[&ftz_idx];
                    // Verify EVERY user of `idx` is strictly internal to `ftz_idx` (no escaping
                    // external users of `idx`, its `Bitcast`, or its `FAbs`) so replacing
                    // `idx -> fv` and `ftz_idx -> passthrough` only affects `ftz_idx`'s consumers.
                    let ftz_only = !term_used[idx as usize]
                        && users[idx as usize].iter().all(|&u| {
                            if u == ftz_idx {
                                return true;
                            }
                            if term_used[u as usize] {
                                return false;
                            }
                            match &self.insts[u as usize].op {
                                Op::Call(fid, args)
                                    if self.funcs[*fid as usize].name == "dx.op.unary.f32"
                                        && args.first().and_then(|&a| self.int_value(a))
                                            == Some(6) =>
                                {
                                    !users[u as usize].is_empty()
                                        && users[u as usize].iter().all(|&cu| {
                                            !term_used[cu as usize]
                                                && self.fc_is_m5_zero_input(V::Inst(cu))
                                                    == Some(V::Inst(idx))
                                                && !users[cu as usize].is_empty()
                                                && users[cu as usize]
                                                    .iter()
                                                    .all(|&su| su == ftz_idx)
                                        })
                                }
                                Op::Cast(Cast::Bitcast, _)
                                    if self.types[self.insts[u as usize].ty.0 as usize]
                                        == TypeDef::Int(32) =>
                                {
                                    !users[u as usize].is_empty()
                                        && users[u as usize].iter().all(|&bu| {
                                            if bu == ftz_idx {
                                                return true;
                                            }
                                            if term_used[bu as usize] {
                                                return false;
                                            }
                                            if let Op::Bin(Bin::And, aa, ab) =
                                                self.insts[bu as usize].op
                                                && (self.int_value(aa).map(|k| k as u32)
                                                    == Some(0x8000_0000)
                                                    || self.int_value(ab).map(|k| k as u32)
                                                        == Some(0x8000_0000))
                                            {
                                                return !users[bu as usize].is_empty()
                                                    && users[bu as usize].iter().all(|&su| {
                                                        if su == ftz_idx {
                                                            return true;
                                                        }
                                                        !term_used[su as usize]
                                                            && matches!(
                                                                self.insts[su as usize].op,
                                                                Op::Cast(Cast::Bitcast, _)
                                                            )
                                                            && !users[su as usize].is_empty()
                                                            && users[su as usize]
                                                                .iter()
                                                                .all(|&fu| fu == ftz_idx)
                                                    });
                                            }
                                            false
                                        })
                                }
                                _ => false,
                            }
                        });
                    let mut ftz_lmuls = Vec::new();
                    if ftz_only
                        && check_subnormal_soz_insensitive(
                            ftz_idx,
                            &users,
                            &term_used,
                            &mut ftz_lmuls,
                        )
                    {
                        protected_lmuls.extend(ftz_lmuls);
                        repl[idx as usize] = Some(fv);
                        repl[ftz_idx as usize] = Some(passthrough);
                        changed = true;
                        dropped_with_ftz = true;
                    }
                }
                if !dropped_with_ftz {
                    let mut local_lmuls = Vec::new();
                    if check_subnormal_soz_insensitive(idx, &users, &term_used, &mut local_lmuls) {
                        protected_lmuls.extend(local_lmuls);
                        repl[idx as usize] = Some(fv);
                        changed = true;
                    }
                }
            }
        }
        // `WINMAC_M5_FC_CHAIN=1` (opt-in, default off): narrow 0-ULP elision of a
        // sign-preserving intermediate `ftz` (`FtzKind::F32Sign` OR `FtzKind::I32Sign`)
        // sitting between an unreplaced `max_min_sz` (`is_m5z == true`) producer and
        // unreplaced `max_min_sz` (`is_m5z == true`) consumer(s) whose every exit reaches
        // a final `ftz` (with its exact helper ops validated).
        // Leaves existing `mode >= 6` handling above 100% untouched.
        if fc_chain && mode >= 6 {
            let mut sz_m5z_map: HashSet<u32> = sz_sites
                .iter()
                .filter(|&&(idx, is_m5z, _, _, _)| is_m5z && repl[idx as usize].is_none())
                .map(|&(idx, _, _, _, _)| idx)
                .collect();
            for (b, blk) in self.blocks.iter().enumerate() {
                if !reached[b] {
                    continue;
                }
                for &idx in &blk.body {
                    if repl[idx as usize].is_none()
                        && let Some((true, _, _, _)) = self.match_max_min_sz_with(idx, true)
                    {
                        sz_m5z_map.insert(idx);
                    }
                }
            }
            let collect_or_and_sz_targets = |bu: u32, targets: &mut Vec<u32>| -> bool {
                if term_used[bu as usize]
                    || !matches!(
                        self.insts[bu as usize].op,
                        Op::Bin(Bin::Or | Bin::And, _, _)
                    )
                    || users[bu as usize].is_empty()
                {
                    return false;
                }
                for &cu in &users[bu as usize] {
                    if term_used[cu as usize]
                        || !matches!(
                            self.insts[cu as usize].op,
                            Op::Cast(Cast::Bitcast, _)
                        )
                        || self.types[self.insts[cu as usize].ty.0 as usize] != TypeDef::Float
                        || users[cu as usize].is_empty()
                    {
                        return false;
                    }
                    for &du in &users[cu as usize] {
                        if term_used[du as usize] {
                            return false;
                        }
                        if sz_m5z_map.contains(&du) {
                            targets.push(du);
                        } else if let Op::Call(fid, args) = &self.insts[du as usize].op
                            && self.funcs[*fid as usize].name == "dx.op.unary.f32"
                            && args.first().and_then(|&a| self.int_value(a)) == Some(6)
                            && !users[du as usize].is_empty()
                            && users[du as usize].iter().all(|&eu| {
                                !term_used[eu as usize]
                                    && self.fc_is_m5_zero_input(V::Inst(eu)) == Some(V::Inst(cu))
                                    && !users[eu as usize].is_empty()
                                    && users[eu as usize].iter().all(|&su| {
                                        !term_used[su as usize] && sz_m5z_map.contains(&su)
                                    })
                            })
                        {
                            for &eu in &users[du as usize] {
                                targets.extend(users[eu as usize].iter().copied());
                            }
                        } else {
                            return false;
                        }
                    }
                }
                true
            };
            let collect_sz_targets = |val_idx: u32, targets: &mut Vec<u32>| -> bool {
                if term_used[val_idx as usize] || users[val_idx as usize].is_empty() {
                    return false;
                }
                for &u in &users[val_idx as usize] {
                    if term_used[u as usize] {
                        return false;
                    }
                    match &self.insts[u as usize].op {
                        Op::Call(fid, args)
                            if self.funcs[*fid as usize].name == "dx.op.binary.f32"
                                && matches!(
                                    args.first().and_then(|&a| self.int_value(a)),
                                    Some(35 | 36)
                                ) =>
                        {
                            if users[u as usize].is_empty()
                                || !users[u as usize].iter().all(|&su| {
                                    !term_used[su as usize] && sz_m5z_map.contains(&su)
                                })
                            {
                                return false;
                            }
                            targets.extend(users[u as usize].iter().copied());
                        }
                        Op::Cast(Cast::Bitcast, _)
                            if self.types[self.insts[u as usize].ty.0 as usize]
                                == TypeDef::Int(32) =>
                        {
                            if users[u as usize].is_empty() {
                                return false;
                            }
                            for &bu in &users[u as usize] {
                                if !collect_or_and_sz_targets(bu, targets) {
                                    return false;
                                }
                            }
                        }
                        _ => return false,
                    }
                }
                targets.sort_unstable();
                targets.dedup();
                !targets.is_empty()
            };
            let collect_i32_ftz_sz_targets = |ftz_idx: u32, targets: &mut Vec<u32>| -> bool {
                if term_used[ftz_idx as usize] || users[ftz_idx as usize].is_empty() {
                    return false;
                }
                for &u in &users[ftz_idx as usize] {
                    if term_used[u as usize] {
                        return false;
                    }
                    match &self.insts[u as usize].op {
                        Op::Cast(Cast::Bitcast, _)
                            if self.types[self.insts[u as usize].ty.0 as usize]
                                == TypeDef::Float =>
                        {
                            if !collect_sz_targets(u, targets) {
                                return false;
                            }
                        }
                        Op::Bin(Bin::Or | Bin::And, _, _) => {
                            if !collect_or_and_sz_targets(u, targets) {
                                return false;
                            }
                        }
                        _ => return false,
                    }
                }
                targets.sort_unstable();
                targets.dedup();
                !targets.is_empty()
            };
            let is_active_ftz = |id: u32| -> bool {
                !term_used[id as usize]
                    && ftz_sites.contains_key(&id)
                    && repl[id as usize].is_none()
            };
            // Validates that EVERY user of `cur` (`f32` `max_min_sz` result) belongs
            // strictly to active `ftz` site(s) — including their helper `FAbs`, `cmp olt FLT_MIN`,
            // `Bitcast -> i32`, `And 0x8000_0000`, and `Bitcast -> f32` ops — with NO escaping exit.
            let sz_reaches_ftz_only = |cur: u32| -> bool {
                if term_used[cur as usize] || users[cur as usize].is_empty() {
                    return false;
                }
                for &u in &users[cur as usize] {
                    if is_active_ftz(u) {
                        continue;
                    }
                    if term_used[u as usize] {
                        return false;
                    }
                    match &self.insts[u as usize].op {
                        Op::Call(fid, args)
                            if self.funcs[*fid as usize].name == "dx.op.unary.f32"
                                && args.first().and_then(|&a| self.int_value(a)) == Some(6) =>
                        {
                            if users[u as usize].is_empty()
                                || !users[u as usize].iter().all(|&cu| {
                                    !term_used[cu as usize]
                                        && self.fc_is_m5_zero_input(V::Inst(cu))
                                            == Some(V::Inst(cur))
                                        && !users[cu as usize].is_empty()
                                        && users[cu as usize].iter().all(|&su| is_active_ftz(su))
                                })
                            {
                                return false;
                            }
                        }
                        Op::Cast(Cast::Bitcast, _)
                            if self.types[self.insts[u as usize].ty.0 as usize]
                                == TypeDef::Int(32) =>
                        {
                            if users[u as usize].is_empty() {
                                return false;
                            }
                            for &bu in &users[u as usize] {
                                if is_active_ftz(bu) {
                                    continue;
                                }
                                if term_used[bu as usize] {
                                    return false;
                                }
                                let is_sign_and = matches!(
                                    self.insts[bu as usize].op,
                                    Op::Bin(Bin::And, aa, ab)
                                        if self.int_value(aa).map(|k| k as u32) == Some(0x8000_0000)
                                            || self.int_value(ab).map(|k| k as u32) == Some(0x8000_0000)
                                );
                                if !is_sign_and || users[bu as usize].is_empty() {
                                    return false;
                                }
                                for &su in &users[bu as usize] {
                                    if is_active_ftz(su) {
                                        continue;
                                    }
                                    if !term_used[su as usize]
                                        && matches!(
                                            self.insts[su as usize].op,
                                            Op::Cast(Cast::Bitcast, _)
                                        )
                                        && self.types[self.insts[su as usize].ty.0 as usize]
                                            == TypeDef::Float
                                        && !users[su as usize].is_empty()
                                        && users[su as usize].iter().all(|&fu| is_active_ftz(fu))
                                    {
                                        continue;
                                    }
                                    return false;
                                }
                            }
                        }
                        _ => return false,
                    }
                }
                true
            };
            fn sz_has_final_flush(
                cur: u32,
                repl: &[Option<V>],
                sz_m5z_map: &HashSet<u32>,
                users: &[Vec<u32>],
                term_used: &[bool],
                sz_reaches_ftz_only: &dyn Fn(u32) -> bool,
                collect_sz_targets: &dyn Fn(u32, &mut Vec<u32>) -> bool,
                memo: &mut HashMap<u32, bool>,
                visiting: &mut HashSet<u32>,
            ) -> bool {
                if !sz_m5z_map.contains(&cur)
                    || repl[cur as usize].is_some()
                    || term_used[cur as usize]
                    || users[cur as usize].is_empty()
                {
                    return false;
                }
                if let Some(&ok) = memo.get(&cur) {
                    return ok;
                }
                if !visiting.insert(cur) {
                    return false;
                }
                let ok = if sz_reaches_ftz_only(cur) {
                    true
                } else {
                    let mut next = Vec::new();
                    collect_sz_targets(cur, &mut next)
                        && next.iter().all(|&nxt| {
                            sz_has_final_flush(
                                nxt,
                                repl,
                                sz_m5z_map,
                                users,
                                term_used,
                                sz_reaches_ftz_only,
                                collect_sz_targets,
                                memo,
                                visiting,
                            )
                        })
                };
                visiting.remove(&cur);
                memo.insert(cur, ok);
                ok
            }
            let mut memo: HashMap<u32, bool> = HashMap::new();
            let mut visiting: HashSet<u32> = HashSet::new();
            let mut chain_drops: Vec<(u32, V)> = Vec::new();
            for (&ftz_idx, &(kind, x, passthrough)) in &ftz_sites {
                if !matches!(kind, FtzKind::F32Sign | FtzKind::I32Sign)
                    || repl[ftz_idx as usize].is_some()
                {
                    continue;
                }
                let V::Inst(src_sz) = x else { continue };
                if !sz_m5z_map.contains(&src_sz) {
                    continue;
                }
                let mut targets = Vec::new();
                let ok_targets = if kind == FtzKind::I32Sign {
                    collect_i32_ftz_sz_targets(ftz_idx, &mut targets)
                } else {
                    collect_sz_targets(ftz_idx, &mut targets)
                };
                if !ok_targets {
                    continue;
                }
                if targets.iter().all(|&sz2| {
                    sz_has_final_flush(
                        sz2,
                        &repl,
                        &sz_m5z_map,
                        &users,
                        &term_used,
                        &sz_reaches_ftz_only,
                        &collect_sz_targets,
                        &mut memo,
                        &mut visiting,
                    )
                }) {
                    chain_drops.push((ftz_idx, passthrough));
                }
            }
            for (ftz_idx, passthrough) in chain_drops {
                repl[ftz_idx as usize] = Some(passthrough);
                changed = true;
            }
        }
        // `P8-3` (`mode >= 2`): Global bit-exact `legacy_mul` elimination (zero FMin!).
        // `P10` (`mode >= 4`): Sign-of-zero-insensitive `legacy_mul -> fmul` when inputs are
        // flushed and cannot produce `0 * Inf = NaN` and all users are bit-identical for `±0.0`.
        let is_soz_safe_user = |sel_v: V, u_id: u32| -> bool {
            let u_inst = &self.insts[u_id as usize];
            match &u_inst.op {
                Op::Cmp(p, _, _) => *p <= pred::TRUE,
                Op::Cast(Cast::FpToUi | Cast::FpToSi, _) => true,
                Op::Call(fid, args) => {
                    let name = self.funcs[*fid as usize].name.as_str();
                    let opc = args.first().and_then(|&a| self.int_value(a));
                    match (name, opc) {
                        ("dx.op.unary.f32", Some(6 | 7 | 21)) => true,
                        ("dx.op.binary.f32", Some(35)) => {
                            let other = match (args.get(1).copied(), args.get(2).copied()) {
                                (Some(oa), Some(ob)) if oa == sel_v && ob != sel_v => Some(ob),
                                (Some(oa), Some(ob)) if ob == sel_v && oa != sel_v => Some(oa),
                                _ => None,
                            };
                            // `FMax(±0.0, o)` is SOZ-invariant iff `o > 0` (non-NaN).
                            other.is_some_and(|o| nonneg_f.contains(&o) && nonzero_f.contains(&o))
                        }
                        ("dx.op.binary.f32", Some(36)) => {
                            let other = match (args.get(1).copied(), args.get(2).copied()) {
                                (Some(oa), Some(ob)) if oa == sel_v && ob != sel_v => Some(ob),
                                (Some(oa), Some(ob)) if ob == sel_v && oa != sel_v => Some(oa),
                                _ => None,
                            };
                            // `FMin(±0.0, o)` is SOZ-invariant iff `o < 0` (non-NaN).
                            other.is_some_and(|o| {
                                self.fc_float_const_bits(o).is_some_and(|bits| {
                                    let mag = bits & 0x7FFF_FFFF;
                                    (bits >> 31) != 0 && (0x0080_0000..=0x7F80_0000).contains(&mag)
                                })
                            })
                        }
                        ("dx.op.tertiary.f32", Some(46)) if mode >= 5 => {
                            // `fma(a, b, c)` is bit-exact SOZ-invariant for `sel_v = ±0.0`:
                            // - as `c`: iff `a*b` cannot be `-0.0`;
                            // - as `a` or `b`: iff the other multiplicand is finite (so `±0.0 * o = ±0.0`)
                            //   and `c` is non-negative or non-zero (so `(±0.0) + c` has fixed zero sign).
                            match (args.get(1).copied(), args.get(2).copied(), args.get(3).copied()) {
                                (Some(a), Some(b), Some(c)) if c == sel_v && a != sel_v && b != sel_v => {
                                    (nonneg_f.contains(&a) && nonneg_f.contains(&b))
                                        || (nonzero_f.contains(&a) && nonzero_f.contains(&b))
                                }
                                (Some(a), Some(b), Some(c)) if a == sel_v && b != sel_v && c != sel_v => {
                                    finite_f.contains(&b)
                                        && (nonneg_f.contains(&c) || nonzero_f.contains(&c))
                                }
                                (Some(a), Some(b), Some(c)) if b == sel_v && a != sel_v && c != sel_v => {
                                    finite_f.contains(&a)
                                        && (nonneg_f.contains(&c) || nonzero_f.contains(&c))
                                }
                                _ => false,
                            }
                        }
                        _ => false,
                    }
                }
                Op::Bin(Bin::Add, x, y) => {
                    let other = if *x == sel_v && *y != sel_v {
                        Some(*y)
                    } else if *y == sel_v && *x != sel_v {
                        Some(*x)
                    } else {
                        None
                    };
                    other.is_some_and(|o| nonneg_f.contains(&o) || nonzero_f.contains(&o))
                }
                Op::Bin(Bin::Sub, x, y) => {
                    if *x == sel_v && *y != sel_v {
                        nonzero_f.contains(y)
                    } else if *y == sel_v && *x != sel_v {
                        nonneg_f.contains(x) || nonzero_f.contains(x)
                    } else {
                        false
                    }
                }
                _ => false,
            }
        };
        let mut tighten_select_cond: Vec<(u32, V)> = Vec::new();
        for (idx, cond, pair, a, b_op, fv) in lmul_sites {
            if protected_lmuls.contains(&idx) {
                continue;
            }
            let da = dom_query(a, idx);
            let db = dom_query(b_op, idx);
            let a_not_m5z = nonzero_f.contains(&a) || da.not_m5z;
            let b_not_m5z = nonzero_f.contains(&b_op) || db.not_m5z;
            let single_guard_drop = pair.is_none()
                && self
                    .fc_is_m5_zero_input(cond)
                    .is_some_and(|gx| nonzero_f.contains(&gx) || dom_query(gx, idx).not_m5z);
            let both_nz = single_guard_drop || (a_not_m5z && b_not_m5z);
            let a_flushed = flushed_f.contains(&a) || da.pos_normal;
            let b_flushed = flushed_f.contains(&b_op) || db.pos_normal;
            let a_nonneg = nonneg_f.contains(&a) || da.pos_nz;
            let b_nonneg = nonneg_f.contains(&b_op) || db.pos_nz;
            let rule_2a = a_flushed
                && a_nonneg
                && finite_f.contains(&a)
                && b_flushed
                && b_nonneg
                && finite_f.contains(&b_op);
            let rule_2b_ab = a_flushed
                && a_nonneg
                && b_flushed
                && b_nonneg
                && (nonzero_f.contains(&b_op) || db.pos_normal)
                && finite_f.contains(&b_op);
            let rule_2b_ba = b_flushed
                && b_nonneg
                && a_flushed
                && a_nonneg
                && (nonzero_f.contains(&a) || da.pos_normal)
                && finite_f.contains(&a);
            let rule_4_soz = mode >= 4
                && !term_used[idx as usize]
                && !users[idx as usize].is_empty()
                && a_flushed
                && b_flushed
                && ((finite_f.contains(&a) && finite_f.contains(&b_op))
                    || (finite_f.contains(&a) && a_not_m5z)
                    || (finite_f.contains(&b_op) && b_not_m5z))
                && users[idx as usize]
                    .iter()
                    .all(|&u| is_soz_safe_user(V::Inst(idx), u));
            let rule_8_fptoi = mode >= 8
                && pair.is_none()
                && !term_used[idx as usize]
                && !users[idx as usize].is_empty()
                && self.fc_is_m5_zero_input(cond).is_some_and(|gx| {
                    let other = if gx == a {
                        b_op
                    } else if gx == b_op {
                        a
                    } else {
                        return false;
                    };
                    self.fc_float_const_bits(other).is_some_and(|bits| {
                        let mag = bits & 0x7FFF_FFFF;
                        // Finite normal constant:
                        // - `mode == 8`: `0 < |K| <= 2^120` (`|K| * FLT_MIN <= 2^-6 << 1.0`).
                        // - `mode >= 9`: `0 < |K| <= 2^124` (`|K| * FLT_MIN <= 0.25 < 0.5`).
                        let max_mag = if mode >= 9 { 0x7D80_0000 } else { 0x7B80_0000 };
                        if !(0x0080_0000..=max_mag).contains(&mag) {
                            return false;
                        }
                        let k_pos = (bits >> 31) == 0;
                        let gx_nonneg = nonneg_f.contains(&gx) || dom_query(gx, idx).pos_nz;
                        users[idx as usize].iter().all(|&u| match &self.insts[u as usize].op {
                            Op::Cast(Cast::FpToSi, src) if *src == V::Inst(idx) => true,
                            Op::Cast(Cast::FpToUi, src)
                                if *src == V::Inst(idx) && k_pos && gx_nonneg =>
                            {
                                true
                            }
                            // Wave 8 (`mode >= 9`): strictly 0-ULP `Round_*` & `Saturate` on `cLmul`:
                            // - `Round_ne(26)` / `Round_z(29)`: exact `+0.0` when `k_pos && gx_nonneg`,
                            //   or `±0.0` exact across all `2^32` inputs when all users are SOZ-safe.
                            // - `Round_ni(27)` (`floor`): strictly `k_pos && gx_nonneg` (`floor(-eps)=-1`!).
                            // - `Saturate(7)`: strictly `k_neg && gx_nonneg` (`Sat(<= -0.0) == +0.0`!).
                            // - `Round_pi(28)` (`ceil`): excluded (`ceil(+eps) == +1.0 != +0.0`!).
                            Op::Call(fid, cargs)
                                if mode >= 9
                                    && self.funcs[*fid as usize].name == "dx.op.unary.f32"
                                    && cargs.get(1) == Some(&V::Inst(idx)) =>
                            {
                                match cargs.first().and_then(|&opv| self.int_value(opv)) {
                                    Some(26 | 29) => {
                                        (k_pos && gx_nonneg)
                                            || (!term_used[u as usize]
                                                && !users[u as usize].is_empty()
                                                && users[u as usize]
                                                    .iter()
                                                    .all(|&uu| is_soz_safe_user(V::Inst(u), uu)))
                                    }
                                    Some(27) => k_pos && gx_nonneg,
                                    Some(7) => !k_pos && gx_nonneg,
                                    _ => false,
                                }
                            }
                            _ => false,
                        })
                    })
                });
            if both_nz || rule_2a || rule_2b_ab || rule_2b_ba || rule_4_soz || rule_8_fptoi {
                repl[idx as usize] = Some(fv);
                changed = true;
            } else if let Some((c0, x0, c1, x1)) = pair {
                // Rule 1: Drop provably-false `m5z(x)` arm from `or(c0, c1)`.
                let x0_nz = nonzero_f.contains(&x0) || dom_query(x0, idx).not_m5z;
                let x1_nz = nonzero_f.contains(&x1) || dom_query(x1, idx).not_m5z;
                if x0_nz {
                    tighten_select_cond.push((idx, c1));
                    changed = true;
                } else if x1_nz {
                    tighten_select_cond.push((idx, c0));
                    changed = true;
                }
            }
        }

        if changed {
            for (idx, new_cond) in tighten_select_cond {
                if let Op::Select(c, _, _) = &mut self.insts[idx as usize].op {
                    *c = new_cond;
                }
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
        }

        if mode >= 3 {
            let s_ch = self.fc_skin_weight_clean();
            let w_ch = self.fc_uniform_wave_first_clean();
            changed |= s_ch || w_ch;
        }
        changed
    }

    /// `P9-V5.4` (`sk104w`, generalized `skin0457`): Eliminates `legacy_mul` guards on
    /// normalized non-negative byte-weight sums (`w_i = sc * byte_i`, `inv = 1.0 / (sc * sum)`).
    /// Replacing `inv` with `select(sum == +0.0, 1.0, inv)` guarantees `0.0 * 1.0 == +0.0` when
    /// `sum == 0` (every `byte_i == 0`), and strictly finite normal `inv` when `sum > 0`.
    fn fc_skin_weight_clean(&mut self) -> bool {
        let reached = self.reached();
        let mut owner = vec![usize::MAX; self.insts.len()];
        let mut users: Vec<Vec<u32>> = vec![Vec::new(); self.insts.len()];
        let mut term_used = vec![false; self.insts.len()];
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in blk.phis.iter().chain(&blk.body) {
                owner[idx as usize] = b;
            }
        }
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in blk.phis.iter().chain(&blk.body) {
                super::super::for_each_operand(&self.insts[idx as usize].op, |v| {
                    if let V::Inst(u) = v {
                        users[u as usize].push(idx);
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(c), _, _)) = blk.term {
                term_used[c as usize] = true;
            }
        }

        // Helper: collect `UIToFp(And(x, mask <= 0xFFFF))` leaves of a finite `FAdd` tree.
        fn collect_byte_leaves(
            m: &Module,
            v: V,
            depth: usize,
            out: &mut Vec<(V, V)>,
        ) -> bool {
            if depth > 8 || out.len() > 16 {
                return false;
            }
            let V::Inst(id) = v else { return false };
            match m.insts[id as usize].op {
                Op::Cast(Cast::UiToFp, V::Inst(src)) => {
                    if let Op::Bin(Bin::And, a, b) = m.insts[src as usize].op {
                        let ok = m
                            .int_value(b)
                            .is_some_and(|k| (1..=0xFFFF).contains(&k))
                            || m.int_value(a)
                                .is_some_and(|k| (1..=0xFFFF).contains(&k));
                        if ok {
                            out.push((v, V::Inst(src)));
                            return true;
                        }
                    }
                    false
                }
                Op::Bin(Bin::Add, a, b)
                    if m.types[m.insts[id as usize].ty.0 as usize] == TypeDef::Float =>
                {
                    collect_byte_leaves(m, a, depth + 1, out)
                        && collect_byte_leaves(m, b, depth + 1, out)
                }
                _ => false,
            }
        }

        let is_pos_normal_const = |v: V| -> Option<u32> {
            let bits = self.fc_float_const_bits(v)?;
            let mag = bits & 0x7FFF_FFFF;
            // Strictly positive normal finite constant whose product with 1..=2040 stays normal.
            if (bits >> 31) == 0 && (0x2000_0000..0x5F00_0000).contains(&mag) {
                Some(bits)
            } else {
                None
            }
        };

        let match_scaled = |v: V, expected_bits: u32| -> Option<V> {
            let V::Inst(id) = v else { return None };
            let Op::Bin(Bin::Mul, a, b) = self.insts[id as usize].op else {
                return None;
            };
            if self.types[self.insts[id as usize].ty.0 as usize] != TypeDef::Float {
                return None;
            }
            if self.fc_float_const_bits(a) == Some(expected_bits) {
                Some(b)
            } else if self.fc_float_const_bits(b) == Some(expected_bits) {
                Some(a)
            } else {
                None
            }
        };

        struct SkinPlan {
            inv_id: u32,
            inv_bb: usize,
            sum_v: V,
            // `(legacy_mul_select_id, raw_fmul_id)`
            weight_drops: Vec<(u32, u32)>,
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
                if self.fc_float_const_bits(num) != Some(1.0f32.to_bits()) {
                    continue;
                }
                // `den` is either `fmul(sc, sum)` directly (already simplified by Mode 2)
                // or `legacy_mul(sc, sum)`.
                let raw_den = if let V::Inst(di) = den
                    && let Some((_, _, _, _, fv)) = self.match_legacy_mul(di)
                {
                    fv
                } else {
                    den
                };
                let V::Inst(raw_di) = raw_den else { continue };
                let Op::Bin(Bin::Mul, da, db) = self.insts[raw_di as usize].op else {
                    continue;
                };
                let (sc_bits, sum_v) = if let Some(bits) = is_pos_normal_const(da) {
                    (bits, db)
                } else if let Some(bits) = is_pos_normal_const(db) {
                    (bits, da)
                } else {
                    continue;
                };
                let mut leaves = Vec::new();
                if !collect_byte_leaves(self, sum_v, 0, &mut leaves) || leaves.len() < 2 {
                    continue;
                }
                let leaf_set: HashSet<V> = leaves.iter().map(|&(lv, _)| lv).collect();

                // Verify EVERY user of `inv_id` is either `FAbs(inv_id)` feeding only `m5z` cmp
                // or `fmul(scaled_leaf, inv_id)` feeding a `legacy_mul` select!
                let mut all_ok = true;
                let mut weight_drops = Vec::new();
                for &u in &users[inv_id as usize] {
                    if let Op::Call(fid, args) = &self.insts[u as usize].op
                        && self.funcs[*fid as usize].name == "dx.op.unary.f32"
                        && args.first().and_then(|&a| self.int_value(a)) == Some(6)
                        && args.get(1).copied() == Some(V::Inst(inv_id))
                    {
                        // Safe as long as FAbs only feeds m5z compares for our weight selects.
                        let fabs_ok = !term_used[u as usize]
                            && users[u as usize]
                                .iter()
                                .all(|&cu| self.fc_is_m5_zero_input(V::Inst(cu)).is_some());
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
                        let Some(leaf_v) = match_scaled(other, sc_bits) else {
                            all_ok = false;
                            break;
                        };
                        if !leaf_set.contains(&leaf_v)
                            || term_used[u as usize]
                            || users[u as usize].len() != 1
                        {
                            all_ok = false;
                            break;
                        }
                        let sel_id = users[u as usize][0];
                        if let Some((_, _, _, _, fv)) = self.match_legacy_mul(sel_id)
                            && fv == V::Inst(u)
                        {
                            weight_drops.push((sel_id, u));
                            continue;
                        }
                    }
                    all_ok = false;
                    break;
                }
                if all_ok && !weight_drops.is_empty() {
                    plans.push(SkinPlan {
                        inv_id,
                        inv_bb: b,
                        sum_v,
                        weight_drops,
                    });
                }
            }
        }
        if plans.is_empty() {
            return false;
        }

        let zero_f = self.f32(0);
        let one_f = self.f32(1.0f32.to_bits());
        let mut drops: Vec<(u32, V)> = Vec::new();

        for plan in plans {
            // Insert `is_z = fcmp oeq sum_v, +0.0` and `inv_safe = select is_z, 1.0, inv`
            // right after `inv_id` in `inv_bb`.
            let at = self.blocks[plan.inv_bb]
                .body
                .iter()
                .position(|&x| x == plan.inv_id)
                .unwrap()
                + 1;
            let base = self.blocks[plan.inv_bb].body.len();
            let is_z = self.cmp(plan.inv_bb, pred::OEQ, plan.sum_v, zero_f);
            let inv_safe = self.select(plan.inv_bb, is_z, one_f, V::Inst(plan.inv_id));
            let added = self.blocks[plan.inv_bb].body.split_off(base);
            self.blocks[plan.inv_bb].body.splice(at..at, added);

            // Rewrite each `raw_fmul` to multiply by `inv_safe`, and drop `legacy_mul` select!
            for (sel_id, fmul_id) in plan.weight_drops {
                map_operands(&mut self.insts[fmul_id as usize].op, |v| {
                    if v == V::Inst(plan.inv_id) {
                        inv_safe
                    } else {
                        v
                    }
                });
                drops.push((sel_id, V::Inst(fmul_id)));
            }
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

    /// `P9-V5.4` (`fg107c`, generalized `fog0504`): Fixpoint wave-uniformity analysis that
    /// elides redundant `dx.op.waveReadLaneFirst(x)` calls when `x` is already wave-uniform.
    fn fc_uniform_wave_first_clean(&mut self) -> bool {
        let reached = self.reached();
        let mut has_wave_first = false;
        let mut has_buf_write = false;
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in &blk.body {
                if let Op::Call(fid, _) = &self.insts[idx as usize].op {
                    let nm = self.funcs[*fid as usize].name.as_str();
                    if nm.starts_with("dx.op.waveReadLaneFirst") {
                        has_wave_first = true;
                    } else if nm.starts_with("dx.op.rawBufferStore")
                        || nm.starts_with("dx.op.bufferStore")
                        || nm.starts_with("dx.op.atomic")
                    {
                        has_buf_write = true;
                    }
                }
            }
        }
        if !has_wave_first {
            return false;
        }

        // Compute natural loop blocks (per-backedge `seen` DFS so nested loops never truncate
        // outer-loop marking): `waveActive*` / `waveReadLaneFirst` inside a loop are NOT marked
        // globally uniform because divergent loop exits can leave lanes holding values from
        // different iterations (LCSSA).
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
            a == 0 && b < n_blocks && tree.idom[b] != usize::MAX
        };
        let mut in_loop = vec![false; n_blocks];
        for &u in &tree.order {
            for &h in successors(self.blocks[u].term).iter() {
                if dominates(h, u) {
                    let mut seen = vec![false; n_blocks];
                    seen[h] = true;
                    in_loop[h] = true;
                    let mut stk = vec![u];
                    while let Some(x) = stk.pop() {
                        if !seen[x] {
                            seen[x] = true;
                            in_loop[x] = true;
                            for &p in &tree.preds[x] {
                                stk.push(p);
                            }
                        }
                    }
                }
            }
        }

        let mut uniform: HashSet<V> = HashSet::new();
        for _ in 0..16 {
            let mut ch = false;
            for (b, blk) in self.blocks.iter().enumerate() {
                if !reached[b] {
                    continue;
                }
                for &idx in &blk.body {
                    let v = V::Inst(idx);
                    if uniform.contains(&v) {
                        continue;
                    }
                    let is_u = |x: V| matches!(x, V::Const(_) | V::Global(_)) || uniform.contains(&x);
                    let ok = match &self.insts[idx as usize].op {
                        Op::Bin(_, a, b) | Op::Cmp(_, a, b) => is_u(*a) && is_u(*b),
                        Op::Cast(_, a) | Op::Extract(a, _) => is_u(*a),
                        Op::Select(c, t, f) => is_u(*c) && is_u(*t) && is_u(*f),
                        Op::Call(fid, args) => {
                            let nm = self.funcs[*fid as usize].name.as_str();
                            if nm == "dx.op.groupId.i32" || nm == "dx.op.createHandleFromBinding" {
                                true
                            } else if !in_loop[b]
                                && (nm.starts_with("dx.op.waveReadLaneFirst")
                                    || nm.starts_with("dx.op.waveActive"))
                            {
                                true
                            } else if nm == "dx.op.createHandleFromHeap"
                                || nm == "dx.op.annotateHandle"
                                || nm.starts_with("dx.op.cbufferLoadLegacy")
                                || nm.starts_with("dx.op.unary.")
                                || nm.starts_with("dx.op.unaryBits.")
                                || nm.starts_with("dx.op.binary.")
                                || nm.starts_with("dx.op.tertiary.")
                                || nm == "dx.op.legacyF16ToF32"
                                || nm == "dx.op.legacyF32ToF16"
                            {
                                args.iter().all(|&a| is_u(a))
                            } else if !has_buf_write && nm.starts_with("dx.op.rawBufferLoad") {
                                args.iter().all(|&a| is_u(a))
                            } else {
                                false
                            }
                        }
                        _ => false,
                    };
                    if ok {
                        uniform.insert(v);
                        ch = true;
                    }
                }
            }
            if !ch {
                break;
            }
        }

        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut changed = false;
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in &blk.body {
                if let Op::Call(fid, args) = &self.insts[idx as usize].op
                    && self.funcs[*fid as usize]
                        .name
                        .starts_with("dx.op.waveReadLaneFirst")
                    && let Some(&arg) = args.get(1)
                    && (matches!(arg, V::Const(_)) || uniform.contains(&arg))
                {
                    repl[idx as usize] = Some(arg);
                    changed = true;
                }
            }
        }
        if !changed {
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
        self.drop_dead();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{Attr, Bin, Cast, Module, Op, Term, V, pred};

    #[test]
    fn float_clean_drops_redundant_f16_ftz_and_nonzero_max_min_sz() {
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
        let f16_ty = m.func_ty(f32t, vec![i32t, i32t]);
        let _ = m.ptr(f16_ty);
        let f16_fn = m.function("dx.op.legacyF16ToF32", f16_ty, Some(Attr::ReadNone), false);
        let un_ty = m.func_ty(f32t, vec![i32t, f32t]);
        let _ = m.ptr(un_ty);
        let un_fn = m.function("dx.op.unary.f32", un_ty, Some(Attr::ReadNone), false);
        let bin_ty = m.func_ty(f32t, vec![i32t, f32t, f32t]);
        let _ = m.ptr(bin_ty);
        let bin_fn = m.function("dx.op.binary.f32", bin_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![i32t, f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.rawBufferStore.i32", sink_ty, None, false);

        let c0 = m.i32(0);
        let c6 = m.i32(6);
        let c35 = m.i32(35);
        let c93 = m.i32(93);
        let c131 = m.i32(131);
        let raw = m.call(b0, tid_fn, vec![c93, c0]);

        // 1. legacyF16ToF32 cannot be an f32 subnormal -> i32 ftz select is redundant!
        let f16v = m.call(b0, f16_fn, vec![c131, raw]);
        let f16i = m.cast(b0, Cast::Bitcast, f16v, i32t);
        let fabs = m.call(b0, un_fn, vec![c6, f16v]);
        let min_p = m.f32(0x0080_0000);
        let is_z = m.cmp(b0, pred::OLT, fabs, min_p);
        let smask = m.i32(0x8000_0000);
        let sbit = m.bin(b0, Bin::And, f16i, smask);
        let ftz_sel = m.select(b0, is_z, sbit, f16i);

        // 2. max_min_flushed with strictly positive constant 1.0 -> signed-zero select is redundant!
        let one = m.f32(1.0f32.to_bits());
        let fmax = m.call(b0, bin_fn, vec![c35, f16v, one]);
        let ib = m.cast(b0, Cast::Bitcast, one, i32t);
        let either = m.bin(b0, Bin::Or, f16i, ib);
        let k7fff = m.i32(0x7FFF_FFFF);
        let mag = m.bin(b0, Bin::And, either, k7fff);
        let zeros = m.cmp(b0, pred::EQ, mag, c0);
        let s_and = m.bin(b0, Bin::And, f16i, ib);
        let sz_f = m.cast(b0, Cast::Bitcast, s_and, f32t);
        let sz_sel = m.select(b0, zeros, sz_f, fmax);

        let _ = m.call(b0, sink_fn, vec![ftz_sel, sz_sel]);
        m.terminate(b0, Term::Ret);

        let V::Inst(ftz_i) = ftz_sel else { unreachable!() };
        let V::Inst(sz_i) = sz_sel else { unreachable!() };
        assert!(m.float_clean(1));
        assert!(!m.blocks[0].body.contains(&ftz_i));
        assert!(!m.blocks[0].body.contains(&sz_i));
        let &sink_idx = m.blocks[0].body.last().unwrap();
        let Op::Call(_, args) = &m.insts[sink_idx as usize].op else {
            panic!("expected sink");
        };
        assert_eq!(args[0], f16i);
        assert_eq!(args[1], fmax);
    }

    #[test]
    fn float_clean_handles_m5z_max_min_and_preserves_sqrt_signed_zero() {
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
        let bin_ty = m.func_ty(f32t, vec![i32t, f32t, f32t]);
        let _ = m.ptr(bin_ty);
        let bin_fn = m.function("dx.op.binary.f32", bin_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![f32t, f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.rawBufferStore.f32", sink_ty, None, false);

        let c0 = m.i32(0);
        let c6 = m.i32(6);
        let c24 = m.i32(24);
        let c35 = m.i32(35);
        let c36 = m.i32(36);
        let c93 = m.i32(93);
        let min_p = m.f32(0x0080_0000);
        let raw = m.call(b0, tid_fn, vec![c93, c0]);
        let xf = m.cast(b0, Cast::Bitcast, raw, f32t);

        // Form B (m5z): FMin(fabs(x), fabs(x)) where both are flushed? No, fabs(uitofp) IS flushed & nonneg!
        let u = m.cast(b0, Cast::UiToFp, raw, f32t);
        let ui = m.cast(b0, Cast::Bitcast, u, i32t);
        let one = m.f32(1.0f32.to_bits());
        let one_i = m.cast(b0, Cast::Bitcast, one, i32t);
        let fmin = m.call(b0, bin_fn, vec![c36, u, one]);
        let e1 = m.bin(b0, Bin::Or, ui, one_i);
        let e1_f = m.cast(b0, Cast::Bitcast, e1, f32t);
        let e1_abs = m.call(b0, un_fn, vec![c6, e1_f]);
        let e1_both = m.cmp(b0, pred::OLT, e1_abs, min_p);
        let sz_drop = m.select(b0, e1_both, e1_f, fmin);

        // Negative test: sqrt(-0.0) == -0.0, so FMax(sqrt(x), +0.0) MUST keep signed-zero select!
        let sq = m.call(b0, un_fn, vec![c24, xf]);
        let sq_i = m.cast(b0, Cast::Bitcast, sq, i32t);
        let pz = m.f32(0);
        let pz_i = m.cast(b0, Cast::Bitcast, pz, i32t);
        let fmax = m.call(b0, bin_fn, vec![c35, sq, pz]);
        let e2 = m.bin(b0, Bin::Or, sq_i, pz_i);
        let e2_f = m.cast(b0, Cast::Bitcast, e2, f32t);
        let e2_abs = m.call(b0, un_fn, vec![c6, e2_f]);
        let e2_both = m.cmp(b0, pred::OLT, e2_abs, min_p);
        let s_and = m.bin(b0, Bin::And, sq_i, pz_i);
        let s_and_f = m.cast(b0, Cast::Bitcast, s_and, f32t);
        let sz_keep = m.select(b0, e2_both, s_and_f, fmax);

        let _ = m.call(b0, sink_fn, vec![sz_drop, sz_keep]);
        m.terminate(b0, Term::Ret);

        let V::Inst(drop_i) = sz_drop else { unreachable!() };
        let V::Inst(keep_i) = sz_keep else { unreachable!() };
        assert!(m.float_clean(1));
        assert!(!m.blocks[0].body.contains(&drop_i));
        assert!(m.blocks[0].body.contains(&keep_i));
    }

    #[test]
    fn float_clean_v2_eliminates_bit_exact_legacy_mul_and_guards_inf() {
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
        let sink_fn = m.function("dx.op.rawBufferStore.f32", sink_ty, None, false);

        let c0 = m.i32(0);
        let c6 = m.i32(6);
        let c7 = m.i32(7);
        let c93 = m.i32(93);
        let min_p = m.f32(0x0080_0000);
        let z0 = m.f32(0);
        let raw = m.call(b0, tid_fn, vec![c93, c0]);
        let xf = m.cast(b0, Cast::Bitcast, raw, f32t);

        // Rule 2A: UiToFp (flushed, nonneg, finite) * Saturate(UiToFp) (flushed, nonneg, finite) -> fmul!
        let u = m.cast(b0, Cast::UiToFp, raw, f32t);
        let sat = m.call(b0, un_fn, vec![c7, u]);
        let ma1 = m.call(b0, un_fn, vec![c6, u]);
        let mb1 = m.call(b0, un_fn, vec![c6, sat]);
        let ca1 = m.cmp(b0, pred::OLT, ma1, min_p);
        let cb1 = m.cmp(b0, pred::OLT, mb1, min_p);
        let g1 = m.bin(b0, Bin::Or, ca1, cb1);
        let p1 = m.bin(b0, Bin::Mul, u, sat);
        let sel_drop = m.select(b0, g1, z0, p1);

        // Negative test: `FAbs(xf)` may be `+Inf`, so `legacy_mul(FAbs(xf), u)` MUST stay!
        let ax = m.call(b0, un_fn, vec![c6, xf]);
        let ma2 = m.call(b0, un_fn, vec![c6, ax]);
        let ca2 = m.cmp(b0, pred::OLT, ma2, min_p);
        let g2 = m.bin(b0, Bin::Or, ca2, ca1);
        let p2 = m.bin(b0, Bin::Mul, ax, u);
        let sel_keep = m.select(b0, g2, z0, p2);

        let _ = m.call(b0, sink_fn, vec![sel_drop, sel_keep]);
        m.terminate(b0, Term::Ret);

        let V::Inst(drop_i) = sel_drop else { unreachable!() };
        let V::Inst(keep_i) = sel_keep else { unreachable!() };
        assert!(m.float_clean(2));
        assert!(!m.blocks[0].body.contains(&drop_i));
        assert!(m.blocks[0].body.contains(&keep_i));
    }

    #[test]
    fn float_clean_v3_elides_uniform_wave_first_and_skinning_weight_legacy_mul() {
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let f32t = m.float();
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);
        let b0 = m.new_block();

        let gid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(gid_ty);
        let gid_fn = m.function("dx.op.groupId.i32", gid_ty, Some(Attr::ReadNone), false);
        let tid_fn = m.function("dx.op.threadId.i32", gid_ty, Some(Attr::ReadNone), false);
        let wrlf_fn = m.function(
            "dx.op.waveReadLaneFirst.i32",
            gid_ty,
            Some(Attr::ReadNone),
            false,
        );
        let un_ty = m.func_ty(f32t, vec![i32t, f32t]);
        let _ = m.ptr(un_ty);
        let un_fn = m.function("dx.op.unary.f32", un_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![i32t, f32t, f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink3", sink_ty, None, false);

        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c6 = m.i32(6);
        let c93 = m.i32(93);
        let c94 = m.i32(94);
        let c118 = m.i32(118);
        let c255 = m.i32(255);
        let sc = m.f32((1.0f32 / 255.0f32).to_bits());
        let one = m.f32(1.0f32.to_bits());
        let min_p = m.f32(0x0080_0000);
        let z0 = m.f32(0);

        // 1. Uniform `waveReadLaneFirst(groupId + 1)` -> elided to `groupId + 1`.
        let g = m.call(b0, gid_fn, vec![c94, c0]);
        let gp1 = m.bin(b0, Bin::Add, g, c1);
        let wf = m.call(b0, wrlf_fn, vec![c118, gp1]);
        let V::Inst(wf_i) = wf else { unreachable!() };

        // 2. Skinning byte-weight reciprocal normalization (`sk104w`).
        let t0 = m.call(b0, tid_fn, vec![c93, c0]);
        let t1 = m.call(b0, tid_fn, vec![c93, c1]);
        let b_a = m.bin(b0, Bin::And, t0, c255);
        let b_b = m.bin(b0, Bin::And, t1, c255);
        let fa = m.cast(b0, Cast::UiToFp, b_a, f32t);
        let fb = m.cast(b0, Cast::UiToFp, b_b, f32t);
        let sum = m.bin(b0, Bin::Add, fa, fb);
        let raw_sum = m.bin(b0, Bin::Mul, sc, sum);
        let inv = m.bin(b0, Bin::SDiv, one, raw_sum);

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
        let V::Inst(wa_i) = wa else { unreachable!() };
        let V::Inst(wb_i) = wb else { unreachable!() };

        let _ = m.call(b0, sink_fn, vec![wf, wa, wb]);
        m.terminate(b0, Term::Ret);

        assert!(m.float_clean(3));
        assert!(!m.blocks[0].body.contains(&wf_i));
        assert!(!m.blocks[0].body.contains(&wa_i));
        assert!(!m.blocks[0].body.contains(&wb_i));
    }

    #[test]
    fn float_clean_v3_keeps_post_loop_wave_first_of_in_loop_wave_op() {
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);
        let b_entry = m.new_block();
        let b_loop = m.new_block();
        let b_exit = m.new_block();

        let gid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(gid_ty);
        let tid_fn = m.function("dx.op.threadId.i32", gid_ty, Some(Attr::ReadNone), false);
        let wrlf_fn = m.function(
            "dx.op.waveReadLaneFirst.i32",
            gid_ty,
            Some(Attr::ReadNone),
            false,
        );
        let sink_ty = m.func_ty(void, vec![i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink1", sink_ty, None, false);

        let c0 = m.i32(0);
        let c93 = m.i32(93);
        let c118 = m.i32(118);
        let cond = m.bool(true);
        m.terminate(b_entry, Term::Br(b_loop));

        // Inside loop: `wf_in = waveReadLaneFirst(tid)` (could differ across divergent exit iters!)
        let tid = m.call(b_loop, tid_fn, vec![c93, c0]);
        let wf_in = m.call(b_loop, wrlf_fn, vec![c118, tid]);
        m.terminate(b_loop, Term::CondBr(cond, b_loop, b_exit));

        // After loop: `wf_out = waveReadLaneFirst(wf_in)` MUST NOT be elided!
        let wf_out = m.call(b_exit, wrlf_fn, vec![c118, wf_in]);
        let V::Inst(wf_out_i) = wf_out else { unreachable!() };
        let _ = m.call(b_exit, sink_fn, vec![wf_out]);
        m.terminate(b_exit, Term::Ret);

        assert!(!m.float_clean(3));
        assert!(m.blocks[b_exit].body.contains(&wf_out_i));
    }

    #[test]
    fn float_clean_v4_proves_rsqrt_normalize_and_soz_legacy_mul() {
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
        let c6 = m.i32(6);
        let c7 = m.i32(7);
        let c25 = m.i32(25);
        let c93 = m.i32(93);
        let eps = m.f32(1e-6f32.to_bits());
        let two = m.f32(2.0f32.to_bits());
        let min_p = m.f32(0x0080_0000);
        let z0 = m.f32(0);

        // 1. `normalize`: `inv = Rsqrt(x*x + 1e-6)` -> finite + nonneg + flushed!
        //    Then `legacy_mul(sat(x), inv)` collapses to `fmul` under mode 4!
        let r0 = m.call(b0, tid_fn, vec![c93, c0]);
        let x = m.cast(b0, Cast::SiToFp, r0, f32t);
        let xx = m.bin(b0, Bin::Mul, x, x);
        let len2 = m.bin(b0, Bin::Add, xx, eps);
        let inv = m.call(b0, un_fn, vec![c25, len2]);
        let sx = m.call(b0, un_fn, vec![c7, x]);
        let m_sx = m.call(b0, un_fn, vec![c6, sx]);
        let m_inv = m.call(b0, un_fn, vec![c6, inv]);
        let c_sx = m.cmp(b0, pred::OLT, m_sx, min_p);
        let c_inv = m.cmp(b0, pred::OLT, m_inv, min_p);
        let g1 = m.bin(b0, Bin::Or, c_sx, c_inv);
        let p1 = m.bin(b0, Bin::Mul, sx, inv);
        let sel1 = m.select(b0, g1, z0, p1);
        let V::Inst(sel1_i) = sel1 else { unreachable!() };

        // 2. SOZ-insensitive `legacy_mul(x, 2.0)` fed ONLY into `FAbs`:
        //    `x` is signed (`SiToFp`, so not nonneg_f), but flushed & finite;
        //    `FAbs(±0.0) == +0.0`, so mode 4 drops the `legacy_mul` select!
        let m_x = m.call(b0, un_fn, vec![c6, x]);
        let c_x = m.cmp(b0, pred::OLT, m_x, min_p);
        let p2 = m.bin(b0, Bin::Mul, x, two);
        let sel2 = m.select(b0, c_x, z0, p2);
        let V::Inst(sel2_i) = sel2 else { unreachable!() };
        let abs2 = m.call(b0, un_fn, vec![c6, sel2]);

        let _ = m.call(b0, sink_fn, vec![sel1, abs2]);
        m.terminate(b0, Term::Ret);

        assert!(m.float_clean(4));
        assert!(!m.blocks[0].body.contains(&sel1_i));
        assert!(!m.blocks[0].body.contains(&sel2_i));
    }

    #[test]
    fn float_clean_v5_proves_bounded_int_dyadic_grid_and_skin_unorm8_chain() {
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
        let ubfe_ty = m.func_ty(i32t, vec![i32t, i32t, i32t, i32t]);
        let _ = m.ptr(ubfe_ty);
        let ubfe_fn = m.function("dx.op.tertiary.i32", ubfe_ty, Some(Attr::ReadNone), false);
        let un_ty = m.func_ty(f32t, vec![i32t, f32t]);
        let _ = m.ptr(un_ty);
        let un_fn = m.function("dx.op.unary.f32", un_ty, Some(Attr::ReadNone), false);
        let fma_ty = m.func_ty(f32t, vec![i32t, f32t, f32t, f32t]);
        let _ = m.ptr(fma_ty);
        let fma_fn = m.function("dx.op.tertiary.f32", fma_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![i32t, f32t, f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink3", sink_ty, None, false);

        let c0 = m.i32(0);
        let c6 = m.i32(6);
        let c10 = m.i32(10);
        let c20 = m.i32(20);
        let c46 = m.i32(46);
        let c52 = m.i32(52);
        let c93 = m.i32(93);
        let c255 = m.i32(255);
        let smask = m.i32(0x8000_0000);
        let sc = m.f32((1.0f32 / 255.0f32).to_bits());
        let bias = m.f32((-128.0f32 / 255.0f32).to_bits());
        let two_over_1023 = m.f32((2.0f32 / 1023.0f32).to_bits());
        let neg_one = m.f32((-1.0f32).to_bits());
        let one = m.f32(1.0f32.to_bits());
        let neg_zero = m.f32(0x8000_0000);
        let z0 = m.f32(0);
        let min_p = m.f32(0x0080_0000);

        let raw = m.call(b0, tid_fn, vec![c93, c0]);

        // 1. Octahedral `UBfe(10)` -> `fma(2/1023, u10, -1.0)` -> `1 - |x|` -> `-z` -> `ftz`
        //    Exact dyadic grid `g = -32 >= -126`: `ftz` select MUST be dropped!
        let u10 = m.call(b0, ubfe_fn, vec![c52, c10, c20, raw]);
        let fu10 = m.cast(b0, Cast::UiToFp, u10, f32t);
        let ox = m.call(b0, fma_fn, vec![c46, two_over_1023, fu10, neg_one]);
        let aox = m.call(b0, un_fn, vec![c6, ox]);
        let oz = m.bin(b0, Bin::Sub, one, aox);
        let noz = m.bin(b0, Bin::Sub, neg_zero, oz);
        let noz_i = m.cast(b0, Cast::Bitcast, noz, i32t);
        let noz_abs = m.call(b0, un_fn, vec![c6, noz]);
        let noz_z = m.cmp(b0, pred::OLT, noz_abs, min_p);
        let noz_s = m.bin(b0, Bin::And, noz_i, smask);
        let ftz_drop = m.select(b0, noz_z, noz_s, noz_i);

        // 2. Signed `fma(1/255, u8, -128/255)` * `u8` (`legacy_mul`) fed into `fma(_, 1.0, 1.0)`
        //    (SOZ-safe FMA user!): `legacy_mul` select MUST be dropped in mode 5!
        let u8a = m.bin(b0, Bin::And, raw, c255);
        let fu8 = m.cast(b0, Cast::UiToFp, u8a, f32t);
        let snorm = m.call(b0, fma_fn, vec![c46, sc, fu8, bias]);
        let m_sn = m.call(b0, un_fn, vec![c6, snorm]);
        let m_u8 = m.call(b0, un_fn, vec![c6, fu8]);
        let c_sn = m.cmp(b0, pred::OLT, m_sn, min_p);
        let c_u8 = m.cmp(b0, pred::OLT, m_u8, min_p);
        let g_sn = m.bin(b0, Bin::Or, c_sn, c_u8);
        let p_sn = m.bin(b0, Bin::Mul, snorm, fu8);
        let lmul_drop = m.select(b0, g_sn, z0, p_sn);
        let fma_use = m.call(b0, fma_fn, vec![c46, lmul_drop, one, one]);

        // 3. `skin_unorm8` `safe_denom` -> `inv` -> `w_0` -> downstream `legacy_mul(w_0, 1.0)`:
        //    proves `w_0` is finite + nonneg + flushed so downstream `legacy_mul` drops too!
        let sum = m.bin(b0, Bin::Add, fu8, fu8);
        let raw_den = m.bin(b0, Bin::Mul, sc, sum);
        let is_z = m.cmp(b0, pred::OEQ, sum, z0);
        let safe_den = m.select(b0, is_z, one, raw_den);
        let inv = m.bin(b0, Bin::SDiv, one, safe_den);
        let scaled = m.bin(b0, Bin::Mul, sc, fu8);
        let w0 = m.bin(b0, Bin::Mul, scaled, inv);
        let m_w0 = m.call(b0, un_fn, vec![c6, w0]);
        let c_w0 = m.cmp(b0, pred::OLT, m_w0, min_p);
        let p_w0 = m.bin(b0, Bin::Mul, w0, one);
        let w0_lmul_drop = m.select(b0, c_w0, z0, p_w0);

        let _ = m.call(b0, sink_fn, vec![ftz_drop, fma_use, w0_lmul_drop]);
        m.terminate(b0, Term::Ret);

        let V::Inst(ftz_i) = ftz_drop else { unreachable!() };
        let V::Inst(lmul_i) = lmul_drop else { unreachable!() };
        let V::Inst(w0_lmul_i) = w0_lmul_drop else { unreachable!() };

        assert!(m.float_clean(5));
        assert!(!m.blocks[0].body.contains(&ftz_i));
        assert!(!m.blocks[0].body.contains(&lmul_i));
        assert!(!m.blocks[0].body.contains(&w0_lmul_i));
    }

    #[test]
    fn float_clean_v5_rejects_loop_phi_recurrence_and_underflow_grid() {
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let f32t = m.float();
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);
        let b_entry = m.new_block();
        let b_loop = m.new_block();
        let b_exit = m.new_block();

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
        let c6 = m.i32(6);
        let c93 = m.i32(93);
        let one = m.f32(1.0f32.to_bits());
        let z0 = m.f32(0);
        let min_p = m.f32(0x0080_0000);
        // `2^-80`: normal, `grid = -80`, so `2^-80 * 2^-80 = 2^-160` CAN underflow to subnormal/zero!
        let tiny_c = m.f32(0x1780_0000);
        let cond = m.bool(true);

        let raw = m.call(b_entry, tid_fn, vec![c93, c0]);
        let u = m.cast(b_entry, Cast::UiToFp, raw, f32t);
        m.terminate(b_entry, Term::Br(b_loop));

        // 1. Loop-carried recurrence `acc = phi [1.0, entry], [acc + 1.0, loop]` could overflow
        //    to `+Inf`, so `legacy_mul(acc, u)` MUST NOT be dropped!
        let acc = m.phi(b_loop, f32t);
        let acc_next = m.bin(b_loop, Bin::Add, acc, one);
        m.set_phi(acc, vec![(one, b_entry), (acc_next, b_loop)]);
        m.terminate(b_loop, Term::CondBr(cond, b_loop, b_exit));

        let m_acc = m.call(b_exit, un_fn, vec![c6, acc]);
        let m_u = m.call(b_exit, un_fn, vec![c6, u]);
        let c_acc = m.cmp(b_exit, pred::OLT, m_acc, min_p);
        let c_u = m.cmp(b_exit, pred::OLT, m_u, min_p);
        let g_acc = m.bin(b_exit, Bin::Or, c_acc, c_u);
        let p_acc = m.bin(b_exit, Bin::Mul, acc, u);
        let keep_loop = m.select(b_exit, g_acc, z0, p_acc);

        // 2. Product `p = (u * 2^-80) * 2^-80`: grid `-80 + -80 = -160 < -126`, so `ftz(p)`
        //    MUST be preserved!
        let s1 = m.bin(b_exit, Bin::Mul, u, tiny_c);
        let s2 = m.bin(b_exit, Bin::Mul, s1, tiny_c);
        let m_s2 = m.call(b_exit, un_fn, vec![c6, s2]);
        let c_s2 = m.cmp(b_exit, pred::OLT, m_s2, min_p);
        let keep_sub = m.select(b_exit, c_s2, z0, s2);

        let _ = m.call(b_exit, sink_fn, vec![keep_loop, keep_sub]);
        m.terminate(b_exit, Term::Ret);

        let V::Inst(keep_loop_i) = keep_loop else { unreachable!() };
        let V::Inst(keep_sub_i) = keep_sub else { unreachable!() };
        let _ = m.float_clean(5);
        assert!(m.blocks[b_exit].body.contains(&keep_loop_i));
        assert!(m.blocks[b_exit].body.contains(&keep_sub_i));
    }

    #[test]
    fn float_clean_v6_folds_fmax_pos_zero_and_shield_consumers() {
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let f32t = m.float();
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);
        let b0 = m.new_block();

        let src_ty = m.func_ty(f32t, vec![i32t]);
        let _ = m.ptr(src_ty);
        let src_fn = m.function("dx.op.src", src_ty, Some(Attr::ReadNone), false);
        let un_ty = m.func_ty(f32t, vec![i32t, f32t]);
        let _ = m.ptr(un_ty);
        let un_fn = m.function("dx.op.unary.f32", un_ty, Some(Attr::ReadNone), false);
        let bin_ty = m.func_ty(f32t, vec![i32t, f32t, f32t]);
        let _ = m.ptr(bin_ty);
        let bin_fn = m.function("dx.op.binary.f32", bin_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![f32t, f32t, f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink3", sink_ty, None, false);

        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c2 = m.i32(2);
        let c6 = m.i32(6);
        let c35 = m.i32(35);
        let smask = m.i32(0x8000_0000);
        let z0 = m.f32(0);
        let one = m.f32(1.0f32.to_bits());
        let min_p = m.f32(0x0080_0000);

        let x = m.call(b0, src_fn, vec![c0]);
        let y = m.call(b0, src_fn, vec![c1]);
        let w = m.call(b0, src_fn, vec![c2]);

        // 1. `V8-1A`: `select(m5z(x), +0.0, FMax(x, +0.0))` + trailing `ftz` -> `fcmp oge x, FLT_MIN` + select!
        let fmx = m.call(b0, bin_fn, vec![c35, x, z0]);
        let ax = m.call(b0, un_fn, vec![c6, x]);
        let zx = m.cmp(b0, pred::OLT, ax, min_p);
        let clamp0 = m.select(b0, zx, z0, fmx);
        let acl = m.call(b0, un_fn, vec![c6, clamp0]);
        let zcl = m.cmp(b0, pred::OLT, acl, min_p);
        let clamp_ftz = m.select(b0, zcl, z0, clamp0);

        // 2. `V8-1B`: `max_min_sz(x, y)` + trailing `I32Sign` `ftz` -> `bitcast f32` -> `fadd(1.0)`!
        let ix = m.cast(b0, Cast::Bitcast, x, i32t);
        let iy = m.cast(b0, Cast::Bitcast, y, i32t);
        let or_xy = m.bin(b0, Bin::Or, ix, iy);
        let or_f = m.cast(b0, Cast::Bitcast, or_xy, f32t);
        let or_abs = m.call(b0, un_fn, vec![c6, or_f]);
        let or_z = m.cmp(b0, pred::OLT, or_abs, min_p);
        let and_xy = m.bin(b0, Bin::And, ix, iy);
        let and_f = m.cast(b0, Cast::Bitcast, and_xy, f32t);
        let raw_fmax = m.call(b0, bin_fn, vec![c35, x, y]);
        let sz_sel = m.select(b0, or_z, and_f, raw_fmax);
        let sz_i = m.cast(b0, Cast::Bitcast, sz_sel, i32t);
        let sz_abs = m.call(b0, un_fn, vec![c6, sz_sel]);
        let sz_z = m.cmp(b0, pred::OLT, sz_abs, min_p);
        let sz_sgn = m.bin(b0, Bin::And, sz_i, smask);
        let sz_ftz = m.select(b0, sz_z, sz_sgn, sz_i);
        let sz_f = m.cast(b0, Cast::Bitcast, sz_ftz, f32t);
        let shielded = m.bin(b0, Bin::Add, sz_f, one);

        // 3. `V8-1B` via `legacy_mul`: `max_min_sz(x, w)` -> `legacy_mul(_, w)` drops `sz` while
        //    preserving `legacy_mul` in `protected_lmuls`!
        let iw = m.cast(b0, Cast::Bitcast, w, i32t);
        let or_xw = m.bin(b0, Bin::Or, ix, iw);
        let or_wf = m.cast(b0, Cast::Bitcast, or_xw, f32t);
        let or_wabs = m.call(b0, un_fn, vec![c6, or_wf]);
        let or_wz = m.cmp(b0, pred::OLT, or_wabs, min_p);
        let and_xw = m.bin(b0, Bin::And, ix, iw);
        let and_wf = m.cast(b0, Cast::Bitcast, and_xw, f32t);
        let raw_fmax_w = m.call(b0, bin_fn, vec![c35, x, w]);
        let sz_w = m.select(b0, or_wz, and_wf, raw_fmax_w);
        let sz_wa = m.call(b0, un_fn, vec![c6, sz_w]);
        let sz_wz = m.cmp(b0, pred::OLT, sz_wa, min_p);
        let prod = m.bin(b0, Bin::Mul, sz_w, w);
        let lmul_keep = m.select(b0, sz_wz, z0, prod);

        let _ = m.call(b0, sink_fn, vec![clamp_ftz, shielded, lmul_keep]);
        m.terminate(b0, Term::Ret);

        let V::Inst(clamp0_i) = clamp0 else { unreachable!() };
        let V::Inst(clamp_ftz_i) = clamp_ftz else { unreachable!() };
        let V::Inst(sz_sel_i) = sz_sel else { unreachable!() };
        let V::Inst(sz_ftz_i) = sz_ftz else { unreachable!() };
        let V::Inst(sz_w_i) = sz_w else { unreachable!() };
        let V::Inst(lmul_i) = lmul_keep else { unreachable!() };

        assert!(m.float_clean(6));
        // `clamp0` became `select(fcmp oge x, FLT_MIN, x, +0.0)` and trailing `clamp_ftz` died!
        assert!(m.blocks[0].body.contains(&clamp0_i));
        assert!(!m.blocks[0].body.contains(&clamp_ftz_i));
        if let Op::Select(V::Inst(ci), tv, fv) = m.insts[clamp0_i as usize].op {
            assert!(matches!(m.insts[ci as usize].op, Op::Cmp(pred::OGE, a, _) if a == x));
            assert_eq!(tv, x);
            assert_eq!(fv, z0);
        } else {
            panic!("expected folded OGE select for clamp0");
        }
        // `sz_sel` and `sz_ftz` both dropped directly to `raw_fmax`!
        assert!(!m.blocks[0].body.contains(&sz_sel_i));
        assert!(!m.blocks[0].body.contains(&sz_ftz_i));
        // `sz_w` dropped while `lmul_keep` stayed protected!
        assert!(!m.blocks[0].body.contains(&sz_w_i));
        assert!(m.blocks[0].body.contains(&lmul_i));
        super::super::check::ssa(&m).expect("float_clean v6 must preserve valid SSA");
    }

    #[test]
    fn float_clean_v6_rejects_tiny_const_add_and_escaping_ftz_bitcast() {
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let f32t = m.float();
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);
        let b0 = m.new_block();

        let src_ty = m.func_ty(f32t, vec![i32t]);
        let _ = m.ptr(src_ty);
        let src_fn = m.function("dx.op.src", src_ty, Some(Attr::ReadNone), false);
        let un_ty = m.func_ty(f32t, vec![i32t, f32t]);
        let _ = m.ptr(un_ty);
        let un_fn = m.function("dx.op.unary.f32", un_ty, Some(Attr::ReadNone), false);
        let bin_ty = m.func_ty(f32t, vec![i32t, f32t, f32t]);
        let _ = m.ptr(bin_ty);
        let bin_fn = m.function("dx.op.binary.f32", bin_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![f32t, f32t, i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink3", sink_ty, None, false);

        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c6 = m.i32(6);
        let c35 = m.i32(35);
        let smask = m.i32(0x8000_0000);
        let one = m.f32(1.0f32.to_bits());
        let min_p = m.f32(0x0080_0000);
        // `2^-120` (`0x0380_0000 < 0x0D80_0000 = 2^-100`): subnormal DOES alter rounding!
        let tiny = m.f32(0x0380_0000);

        let x = m.call(b0, src_fn, vec![c0]);
        let y = m.call(b0, src_fn, vec![c1]);
        let ix = m.cast(b0, Cast::Bitcast, x, i32t);
        let iy = m.cast(b0, Cast::Bitcast, y, i32t);
        let or_xy = m.bin(b0, Bin::Or, ix, iy);
        let or_f = m.cast(b0, Cast::Bitcast, or_xy, f32t);
        let or_abs = m.call(b0, un_fn, vec![c6, or_f]);
        let or_z = m.cmp(b0, pred::OLT, or_abs, min_p);
        let and_xy = m.bin(b0, Bin::And, ix, iy);
        let and_f = m.cast(b0, Cast::Bitcast, and_xy, f32t);

        // Case 1: `fadd(_, 2^-120)` must NOT drop `sz1`.
        let raw1 = m.call(b0, bin_fn, vec![c35, x, y]);
        let sz1 = m.select(b0, or_z, and_f, raw1);
        let add_tiny = m.bin(b0, Bin::Add, sz1, tiny);

        // Case 2: `sz2` feeds `I32Sign` `ftz` -> `fadd(1.0)`, BUT `bitcast(sz2)` ALSO escapes to `sink_fn`!
        let raw2 = m.call(b0, bin_fn, vec![c35, x, y]);
        let sz2 = m.select(b0, or_z, and_f, raw2);
        let sz2_i = m.cast(b0, Cast::Bitcast, sz2, i32t);
        let sz2_abs = m.call(b0, un_fn, vec![c6, sz2]);
        let sz2_z = m.cmp(b0, pred::OLT, sz2_abs, min_p);
        let sz2_sgn = m.bin(b0, Bin::And, sz2_i, smask);
        let sz2_ftz = m.select(b0, sz2_z, sz2_sgn, sz2_i);
        let sz2_f = m.cast(b0, Cast::Bitcast, sz2_ftz, f32t);
        let add_one = m.bin(b0, Bin::Add, sz2_f, one);

        let _ = m.call(b0, sink_fn, vec![add_tiny, add_one, sz2_i]);
        m.terminate(b0, Term::Ret);

        let V::Inst(sz1_i) = sz1 else { unreachable!() };
        let V::Inst(sz2_i_id) = sz2 else { unreachable!() };
        let _ = m.float_clean(6);
        assert!(m.blocks[0].body.contains(&sz1_i), "tiny constant add must keep max_min_sz");
        assert!(m.blocks[0].body.contains(&sz2_i_id), "escaping bitcast user must keep max_min_sz");
    }

    #[test]
    fn float_clean_v7_propagates_dominated_nonzero_branch_facts() {
        // Mirrors `gather2207`: inside `b_pos` dominated by `fcmp ogt ftz(x), 0.0` (and
        // `fcmp oge y, FLT_MIN`), trailing `ftz(x)`, `max_min_sz(x, y)`, and `legacy_mul(x, y)`
        // all fold directly without changing `b_else` or `mode == 6`!
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let f32t = m.float();
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);

        let src_ty = m.func_ty(f32t, vec![i32t]);
        let _ = m.ptr(src_ty);
        let src_fn = m.function("dx.op.src", src_ty, Some(Attr::ReadNone), false);
        let un_ty = m.func_ty(f32t, vec![i32t, f32t]);
        let _ = m.ptr(un_ty);
        let un_fn = m.function("dx.op.unary.f32", un_ty, Some(Attr::ReadNone), false);
        let bin_ty = m.func_ty(f32t, vec![i32t, f32t, f32t]);
        let _ = m.ptr(bin_ty);
        let bin_fn = m.function("dx.op.binary.f32", bin_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![f32t, f32t, f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink3", sink_ty, None, false);

        let b0 = m.new_block();
        let b_pos = m.new_block();
        let b_exit = m.new_block();

        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c6 = m.i32(6);
        let c35 = m.i32(35);
        let smask = m.i32(0x8000_0000);
        let z0 = m.f32(0);
        let min_p = m.f32(0x0080_0000);

        let x = m.call(b0, src_fn, vec![c0]);
        let y = m.call(b0, src_fn, vec![c1]);
        // `x_ftz = ftz(x)` -> `fcmp ogt x_ftz, 0.0` AND `fcmp oge y, FLT_MIN`.
        let xi = m.cast(b0, Cast::Bitcast, x, i32t);
        let x_abs = m.call(b0, un_fn, vec![c6, x]);
        let x_m5z = m.cmp(b0, pred::OLT, x_abs, min_p);
        let x_sgn = m.bin(b0, Bin::And, xi, smask);
        let x_sgn_f = m.cast(b0, Cast::Bitcast, x_sgn, f32t);
        let x_ftz = m.select(b0, x_m5z, x_sgn_f, x);
        let c_x = m.cmp(b0, pred::OGT, x_ftz, z0);
        let c_y = m.cmp(b0, pred::OGE, y, min_p);
        let both = m.bin(b0, Bin::And, c_x, c_y);
        m.terminate(b0, Term::CondBr(both, b_pos, b_exit));

        // Inside `b_pos`, both `x` and `y` are provably `not_m5z` (`>= FLT_MIN`)!
        let y_abs = m.call(b_pos, un_fn, vec![c6, y]);
        let y_m5z = m.cmp(b_pos, pred::OLT, y_abs, min_p);
        let x_abs2 = m.call(b_pos, un_fn, vec![c6, x]);
        let x_m5z2 = m.cmp(b_pos, pred::OLT, x_abs2, min_p);
        let x_ftz2 = m.select(b_pos, x_m5z2, z0, x);
        let yi = m.cast(b_pos, Cast::Bitcast, y, i32t);
        let or_xy = m.bin(b_pos, Bin::Or, xi, yi);
        let or_f = m.cast(b_pos, Cast::Bitcast, or_xy, f32t);
        let or_abs = m.call(b_pos, un_fn, vec![c6, or_f]);
        let or_z = m.cmp(b_pos, pred::OLT, or_abs, min_p);
        let and_xy = m.bin(b_pos, Bin::And, xi, yi);
        let and_f = m.cast(b_pos, Cast::Bitcast, and_xy, f32t);
        let raw_max = m.call(b_pos, bin_fn, vec![c35, x, y]);
        let sz_sel = m.select(b_pos, or_z, and_f, raw_max);
        let guard = m.bin(b_pos, Bin::Or, x_m5z2, y_m5z);
        let raw_mul = m.bin(b_pos, Bin::Mul, x, y);
        let lmul = m.select(b_pos, guard, z0, raw_mul);
        let _ = m.call(b_pos, sink_fn, vec![x_ftz2, sz_sel, lmul]);
        m.terminate(b_pos, Term::Br(b_exit));
        m.terminate(b_exit, Term::Ret);

        let V::Inst(x_ftz2_i) = x_ftz2 else { unreachable!() };
        let V::Inst(sz_sel_i) = sz_sel else { unreachable!() };
        let V::Inst(lmul_i) = lmul else { unreachable!() };

        assert!(m.float_clean(7));
        assert!(!m.blocks[b_pos].body.contains(&x_ftz2_i));
        assert!(!m.blocks[b_pos].body.contains(&sz_sel_i));
        assert!(!m.blocks[b_pos].body.contains(&lmul_i));
        super::super::check::ssa(&m).expect("float_clean v7 must preserve valid SSA");
    }

    #[test]
    fn float_clean_v7_rejects_neg_zero_icmp_and_unflushed_ogt_zero() {
        // Soundness guards:
        // 1. `icmp ne bitcast(x), 0` without `nonneg_f(x)` MUST NOT drop `max_min_sz` (`-0.0` has bitcast `0x8000_0000 != 0`!).
        // 2. `fcmp ogt x, 0.0` on an UNFLUSHED `x` MUST NOT drop `ftz(x)` (positive subnormals satisfy `x > 0.0`!).
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let f32t = m.float();
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);

        let src_ty = m.func_ty(f32t, vec![i32t]);
        let _ = m.ptr(src_ty);
        let src_fn = m.function("dx.op.src", src_ty, Some(Attr::ReadNone), false);
        let un_ty = m.func_ty(f32t, vec![i32t, f32t]);
        let _ = m.ptr(un_ty);
        let un_fn = m.function("dx.op.unary.f32", un_ty, Some(Attr::ReadNone), false);
        let bin_ty = m.func_ty(f32t, vec![i32t, f32t, f32t]);
        let _ = m.ptr(bin_ty);
        let bin_fn = m.function("dx.op.binary.f32", bin_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![f32t, f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink2", sink_ty, None, false);

        let b0 = m.new_block();
        let b1 = m.new_block();
        let b_exit = m.new_block();

        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c2 = m.i32(2);
        let c6 = m.i32(6);
        let c35 = m.i32(35);
        let z0 = m.f32(0);
        let min_p = m.f32(0x0080_0000);
        let mask7f = m.i32(0x7FFF_FFFF);

        let x = m.call(b0, src_fn, vec![c0]);
        let y = m.call(b0, src_fn, vec![c1]);
        let z = m.call(b0, src_fn, vec![c2]);
        let ix = m.cast(b0, Cast::Bitcast, x, i32t);
        let c_x_raw = m.cmp(b0, pred::NE, ix, c0); // `-0.0` passes this!
        let c_y_pos = m.cmp(b0, pred::OGT, y, z0); // positive subnormal `y` passes this!
        let both = m.bin(b0, Bin::And, c_x_raw, c_y_pos);
        m.terminate(b0, Term::CondBr(both, b1, b_exit));

        let iz = m.cast(b1, Cast::Bitcast, z, i32t);
        let or_xz = m.bin(b1, Bin::Or, ix, iz);
        let masked = m.bin(b1, Bin::And, or_xz, mask7f);
        let is_z = m.cmp(b1, pred::EQ, masked, c0);
        let and_xz = m.bin(b1, Bin::And, ix, iz);
        let and_f = m.cast(b1, Cast::Bitcast, and_xz, f32t);
        let raw_max = m.call(b1, bin_fn, vec![c35, x, z]);
        let sz_sel = m.select(b1, is_z, and_f, raw_max);

        let y_abs = m.call(b1, un_fn, vec![c6, y]);
        let y_m5z = m.cmp(b1, pred::OLT, y_abs, min_p);
        let y_ftz = m.select(b1, y_m5z, z0, y);

        let _ = m.call(b1, sink_fn, vec![sz_sel, y_ftz]);
        m.terminate(b1, Term::Br(b_exit));
        m.terminate(b_exit, Term::Ret);

        let V::Inst(sz_i) = sz_sel else { unreachable!() };
        let V::Inst(y_ftz_i) = y_ftz else { unreachable!() };
        assert!(!m.float_clean(7));
        assert!(m.blocks[b1].body.contains(&sz_i));
        assert!(m.blocks[b1].body.contains(&y_ftz_i));
    }

    #[test]
    fn float_clean_v8_handles_fma_normalize_and_fptoi_legacy_mul() {
        // Tests `V10-4` (`mode >= 8`):
        // 1. `d = fma(x, x, 1.0e-6)` -> `nonneg_f + nonzero_f + flushed_f`, so `rsqrt(d)` is
        //    `nonneg_f + nonzero_f + finite_f` -> drops `m5z(rsqrt)` from `legacy_mul`!
        // 2. `fptosi(select(m5z(y), +0.0, 63.0 * y))` drops `m5z` guard directly to `fmul`!
        // 3. `fptoui(select(m5z(y), +0.0, 63.0 * y))` with unconstrained signed `y` MUST KEEP guard!
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let f32t = m.float();
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);
        let b0 = m.new_block();

        let src_ty = m.func_ty(f32t, vec![i32t]);
        let _ = m.ptr(src_ty);
        let src_fn = m.function("dx.op.src", src_ty, Some(Attr::ReadNone), false);
        let un_ty = m.func_ty(f32t, vec![i32t, f32t]);
        let _ = m.ptr(un_ty);
        let un_fn = m.function("dx.op.unary.f32", un_ty, Some(Attr::ReadNone), false);
        let ter_ty = m.func_ty(f32t, vec![i32t, f32t, f32t, f32t]);
        let _ = m.ptr(ter_ty);
        let ter_fn = m.function("dx.op.tertiary.f32", ter_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![f32t, i32t, i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink3", sink_ty, None, false);

        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c6 = m.i32(6);
        let c25 = m.i32(25);
        let c46 = m.i32(46);
        let z0 = m.f32(0);
        let min_p = m.f32(0x0080_0000);
        let eps = m.f32(1.0e-6f32.to_bits());
        let k63 = m.f32(63.0f32.to_bits());

        let x = m.call(b0, src_fn, vec![c0]);
        let y = m.call(b0, src_fn, vec![c1]);

        // Case 1: `d = fma(x, x, eps)` -> `r = rsqrt(d)` -> `legacy_mul(r, r)` drops completely!
        let d = m.call(b0, ter_fn, vec![c46, x, x, eps]);
        let r = m.call(b0, un_fn, vec![c25, d]);
        let r_abs = m.call(b0, un_fn, vec![c6, r]);
        let r_m5z = m.cmp(b0, pred::OLT, r_abs, min_p);
        let r_sq = m.bin(b0, Bin::Mul, r, r);
        let r_lmul = m.select(b0, r_m5z, z0, r_sq);

        // Case 2: `fptosi(select(m5z(y), +0.0, 63.0 * y))` -> drops `m5z`!
        let y_abs = m.call(b0, un_fn, vec![c6, y]);
        let y_m5z = m.cmp(b0, pred::OLT, y_abs, min_p);
        let y_mul = m.bin(b0, Bin::Mul, k63, y);
        let y_lmul_si = m.select(b0, y_m5z, z0, y_mul);
        let y_si = m.cast(b0, Cast::FpToSi, y_lmul_si, i32t);

        // Case 3: `fptoui` with possibly-negative `y` MUST KEEP `y_lmul_ui`!
        let y_lmul_ui = m.select(b0, y_m5z, z0, y_mul);
        let y_ui = m.cast(b0, Cast::FpToUi, y_lmul_ui, i32t);

        let _ = m.call(b0, sink_fn, vec![r_lmul, y_si, y_ui]);
        m.terminate(b0, Term::Ret);

        let V::Inst(r_lmul_i) = r_lmul else { unreachable!() };
        let V::Inst(y_lmul_si_i) = y_lmul_si else { unreachable!() };
        let V::Inst(y_lmul_ui_i) = y_lmul_ui else { unreachable!() };

        assert!(m.float_clean(8));
        assert!(!m.blocks[0].body.contains(&r_lmul_i), "fma(x,x,eps) -> rsqrt must drop lmul");
        assert!(!m.blocks[0].body.contains(&y_lmul_si_i), "fptosi(lmul(63.0, y)) must drop guard");
        assert!(m.blocks[0].body.contains(&y_lmul_ui_i), "fptoui with signed y must keep guard");
        super::super::check::ssa(&m).expect("float_clean v8 must preserve valid SSA");
    }

    #[test]
    fn float_clean_v9_handles_round_and_saturate_with_strict_soz_guards() {
        // Wave 8 (`mode >= 9`):
        // 1. `Round_ne(255.0 * signed_x) -> fptosi` (SOZ-safe user) -> DROPS `m5z`!
        // 2. `Round_ni(20.0 * abs_x)` (`k_pos && gx_nonneg`) -> DROPS `m5z`!
        // 3. `Saturate(-4.0 * abs_x)` (`k_neg && gx_nonneg`) -> DROPS `m5z`!
        // 4. `Round_z(0.159155 * signed_x) -> bitcast i32` (`-0.0` observable!) -> MUST KEEP!
        // 5. `Round_pi(20.0 * abs_x)` (`ceil(+eps)=1 != 0`) -> MUST KEEP!
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let f32t = m.float();
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);
        let b0 = m.new_block();

        let src_ty = m.func_ty(f32t, vec![i32t]);
        let _ = m.ptr(src_ty);
        let src_fn = m.function("dx.op.src", src_ty, Some(Attr::ReadNone), false);
        let un_ty = m.func_ty(f32t, vec![i32t, f32t]);
        let _ = m.ptr(un_ty);
        let un_fn = m.function("dx.op.unary.f32", un_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![i32t, f32t, f32t, i32t, f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink5", sink_ty, None, false);

        let c0 = m.i32(0);
        let c6 = m.i32(6);
        let c7 = m.i32(7);
        let c26 = m.i32(26);
        let c27 = m.i32(27);
        let c28 = m.i32(28);
        let c29 = m.i32(29);
        let min_p = m.f32(0x0080_0000);
        let z0 = m.f32(0);
        let k255 = m.f32(255.0f32.to_bits());
        let k20 = m.f32(20.0f32.to_bits());
        let kn4 = m.f32((-4.0f32).to_bits());
        let kinv2pi = m.f32(0x3E22_F983);

        let sx = m.call(b0, src_fn, vec![c0]);
        let ax = m.call(b0, un_fn, vec![c6, sx]); // strictly `nonneg_f`!
        let m5z_sx = m.cmp(b0, pred::OLT, ax, min_p);
        let ax_abs = m.call(b0, un_fn, vec![c6, ax]);
        let m5z_ax = m.cmp(b0, pred::OLT, ax_abs, min_p);

        // 1. Round_ne(255 * sx) -> fptosi
        let mul1 = m.bin(b0, Bin::Mul, k255, sx);
        let sel1 = m.select(b0, m5z_sx, z0, mul1);
        let rnd1 = m.call(b0, un_fn, vec![c26, sel1]);
        let out1 = m.cast(b0, Cast::FpToSi, rnd1, i32t);

        // 2. Round_ni(20 * ax)
        let mul2 = m.bin(b0, Bin::Mul, k20, ax);
        let sel2 = m.select(b0, m5z_ax, z0, mul2);
        let out2 = m.call(b0, un_fn, vec![c27, sel2]);

        // 3. Saturate(-4 * ax)
        let mul3 = m.bin(b0, Bin::Mul, kn4, ax);
        let sel3 = m.select(b0, m5z_ax, z0, mul3);
        let out3 = m.call(b0, un_fn, vec![c7, sel3]);

        // 4. Round_z(inv2pi * sx) -> bitcast i32 (MUST KEEP!)
        let mul4 = m.bin(b0, Bin::Mul, kinv2pi, sx);
        let sel4 = m.select(b0, m5z_sx, z0, mul4);
        let rnd4 = m.call(b0, un_fn, vec![c29, sel4]);
        let out4 = m.cast(b0, Cast::Bitcast, rnd4, i32t);

        // 5. Round_pi(20 * ax) (MUST KEEP!)
        let sel5 = m.select(b0, m5z_ax, z0, mul2);
        let out5 = m.call(b0, un_fn, vec![c28, sel5]);

        let _ = m.call(b0, sink_fn, vec![out1, out2, out3, out4, out5]);
        m.terminate(b0, Term::Ret);

        let V::Inst(s1) = sel1 else { unreachable!() };
        let V::Inst(s2) = sel2 else { unreachable!() };
        let V::Inst(s3) = sel3 else { unreachable!() };
        let V::Inst(s4) = sel4 else { unreachable!() };
        let V::Inst(s5) = sel5 else { unreachable!() };

        assert!(m.float_clean(9));
        assert!(!m.blocks[0].body.contains(&s1), "Round_ne -> fptosi must drop cLmul");
        assert!(!m.blocks[0].body.contains(&s2), "Round_ni(pos * nonneg) must drop cLmul");
        assert!(!m.blocks[0].body.contains(&s3), "Saturate(neg * nonneg) must drop cLmul");
        assert!(m.blocks[0].body.contains(&s4), "Round_z -> bitcast on signed input must keep cLmul");
        assert!(m.blocks[0].body.contains(&s5), "Round_pi on positive input must keep cLmul");
        super::super::check::ssa(&m).expect("float_clean v9 must preserve valid SSA");
    }

    #[test]
    fn float_clean_v7_oge_pos_sub_does_not_prove_nonzero_under_daz() {
        // Under DAZ, `fcmp oge x, +subnormal` (`0x0000_0001` or max subnormal `0x007F_FFFF`)
        // holds for `+0.0`, `-0.0`, and `-subnormal`. Even for flushed `x` (and dynamic `-0.0`),
        // `float_clean(7/8)` MUST NOT drop `max_min_sz` or `ftz(x)` based on that branch.
        for sub_bits in [0x0000_0001u32, 0x007F_FFFFu32] {
            for neg_zero_input in [false, true] {
                let mut m = Module::default();
                let void = m.void();
                let i32t = m.int(32);
                let f32t = m.float();
                let main_ty = m.func_ty(void, vec![]);
                let _ = m.ptr(main_ty);
                let _main = m.function("main", main_ty, None, true);

                let src_ty = m.func_ty(f32t, vec![i32t]);
                let _ = m.ptr(src_ty);
                let src_fn = m.function("dx.op.src", src_ty, Some(Attr::ReadNone), false);
                let un_ty = m.func_ty(f32t, vec![i32t, f32t]);
                let _ = m.ptr(un_ty);
                let un_fn = m.function("dx.op.unary.f32", un_ty, Some(Attr::ReadNone), false);
                let bin_ty = m.func_ty(f32t, vec![i32t, f32t, f32t]);
                let _ = m.ptr(bin_ty);
                let bin_fn = m.function("dx.op.binary.f32", bin_ty, Some(Attr::ReadNone), false);
                let sink_ty = m.func_ty(void, vec![f32t, f32t]);
                let _ = m.ptr(sink_ty);
                let sink_fn = m.function("dx.op.sink2", sink_ty, None, false);

                let b0 = m.new_block();
                let b1 = m.new_block();
                let b_exit = m.new_block();

                let c0 = m.i32(0);
                let c1 = m.i32(1);
                let c6 = m.i32(6);
                let c35 = m.i32(35);
                let z0 = m.f32(0);
                let nz0 = m.f32(0x8000_0000);
                let min_p = m.f32(0x0080_0000);
                let pos_sub = m.f32(sub_bits);
                let mask7f = m.i32(0x7FFF_FFFF);

                let x_raw = m.call(b0, src_fn, vec![c0]);
                let y = m.call(b0, src_fn, vec![c1]);
                // Flush `x_raw` so `x` is in `flushed_f` (using `-0.0` arm when `neg_zero_input`).
                let xr_abs = m.call(b0, un_fn, vec![c6, x_raw]);
                let xr_m5z = m.cmp(b0, pred::OLT, xr_abs, min_p);
                let x = m.select(b0, xr_m5z, if neg_zero_input { nz0 } else { z0 }, x_raw);
                let cond = m.cmp(b0, pred::OGE, x, pos_sub);
                m.terminate(b0, Term::CondBr(cond, b1, b_exit));

                let ix = m.cast(b1, Cast::Bitcast, x, i32t);
                let iy = m.cast(b1, Cast::Bitcast, y, i32t);
                let or_xy = m.bin(b1, Bin::Or, ix, iy);
                let masked = m.bin(b1, Bin::And, or_xy, mask7f);
                let is_z = m.cmp(b1, pred::EQ, masked, c0);
                let and_xy = m.bin(b1, Bin::And, ix, iy);
                let and_f = m.cast(b1, Cast::Bitcast, and_xy, f32t);
                let raw_max = m.call(b1, bin_fn, vec![c35, x, y]);
                let sz_sel = m.select(b1, is_z, and_f, raw_max);

                let x_abs = m.call(b1, un_fn, vec![c6, x]);
                let x_m5z = m.cmp(b1, pred::OLT, x_abs, min_p);
                let x_ftz = m.select(b1, x_m5z, z0, x);

                let _ = m.call(b1, sink_fn, vec![sz_sel, x_ftz]);
                m.terminate(b1, Term::Br(b_exit));
                m.terminate(b_exit, Term::Ret);

                let V::Inst(sz_i) = sz_sel else { unreachable!() };
                let V::Inst(x_ftz_i) = x_ftz else { unreachable!() };
                let _ = m.float_clean(8);
                assert!(
                    m.blocks[b1].body.contains(&sz_i),
                    "oge {sub_bits:#x} (neg_zero={neg_zero_input}) must NOT drop max_min_sz"
                );
                assert!(
                    m.blocks[b1].body.contains(&x_ftz_i),
                    "oge {sub_bits:#x} (neg_zero={neg_zero_input}) must NOT drop ftz(x, +0.0)"
                );
            }
        }
    }

    #[test]
    fn float_clean_v8_oge_daz_edge_cases_zero_subnormal_nan_and_normal() {
        // Verify DAZ semantics of `fcmp oge x, K` across all edge constants:
        // - `+0.0`, `-0.0`, `-subnormal`, `+subnormal`, `NaN`: MUST NOT drop `max_min_sz` / `ftz(x)`
        // - `+normal` (`1.0f32` = `0x3F80_0000`): safely proves `pos_nz` & `not_m5z` so `ftz(x)` drops!
        let cases: &[(u32, bool, &str)] = &[
            (0x0000_0000, false, "+0.0"),
            (0x8000_0000, false, "-0.0"),
            (0x8000_0001, false, "-subnormal"),
            (0x0000_0001, false, "+subnormal min"),
            (0x007F_FFFF, false, "+subnormal max"),
            (0x7FC0_0000, false, "qNaN"),
            (0x3F80_0000, true, "+1.0 normal"),
        ];
        for &(k_bits, may_drop_ftz, label) in cases {
            let mut m = Module::default();
            let void = m.void();
            let i32t = m.int(32);
            let f32t = m.float();
            let main_ty = m.func_ty(void, vec![]);
            let _ = m.ptr(main_ty);
            let _main = m.function("main", main_ty, None, true);

            let src_ty = m.func_ty(f32t, vec![i32t]);
            let _ = m.ptr(src_ty);
            let src_fn = m.function("dx.op.src", src_ty, Some(Attr::ReadNone), false);
            let un_ty = m.func_ty(f32t, vec![i32t, f32t]);
            let _ = m.ptr(un_ty);
            let un_fn = m.function("dx.op.unary.f32", un_ty, Some(Attr::ReadNone), false);
            let bin_ty = m.func_ty(f32t, vec![i32t, f32t, f32t]);
            let _ = m.ptr(bin_ty);
            let bin_fn = m.function("dx.op.binary.f32", bin_ty, Some(Attr::ReadNone), false);
            let sink_ty = m.func_ty(void, vec![f32t, f32t]);
            let _ = m.ptr(sink_ty);
            let sink_fn = m.function("dx.op.sink2", sink_ty, None, false);

            let b0 = m.new_block();
            let b1 = m.new_block();
            let b_exit = m.new_block();

            let c0 = m.i32(0);
            let c1 = m.i32(1);
            let c6 = m.i32(6);
            let c35 = m.i32(35);
            let z0 = m.f32(0);
            let min_p = m.f32(0x0080_0000);
            let k_const = m.f32(k_bits);
            let mask7f = m.i32(0x7FFF_FFFF);

            let x = m.call(b0, src_fn, vec![c0]);
            let y = m.call(b0, src_fn, vec![c1]);
            let cond = m.cmp(b0, pred::OGE, x, k_const);
            m.terminate(b0, Term::CondBr(cond, b1, b_exit));

            let ix = m.cast(b1, Cast::Bitcast, x, i32t);
            let iy = m.cast(b1, Cast::Bitcast, y, i32t);
            let or_xy = m.bin(b1, Bin::Or, ix, iy);
            let masked = m.bin(b1, Bin::And, or_xy, mask7f);
            let is_z = m.cmp(b1, pred::EQ, masked, c0);
            let and_xy = m.bin(b1, Bin::And, ix, iy);
            let and_f = m.cast(b1, Cast::Bitcast, and_xy, f32t);
            let raw_max = m.call(b1, bin_fn, vec![c35, x, y]);
            let sz_sel = m.select(b1, is_z, and_f, raw_max);

            let x_abs = m.call(b1, un_fn, vec![c6, x]);
            let x_m5z = m.cmp(b1, pred::OLT, x_abs, min_p);
            let x_ftz = m.select(b1, x_m5z, z0, x);

            let _ = m.call(b1, sink_fn, vec![sz_sel, x_ftz]);
            m.terminate(b1, Term::Br(b_exit));
            m.terminate(b_exit, Term::Ret);

            let V::Inst(sz_i) = sz_sel else { unreachable!() };
            let V::Inst(x_ftz_i) = x_ftz else { unreachable!() };
            let _ = m.float_clean(8);
            if may_drop_ftz {
                assert!(!m.blocks[b1].body.contains(&x_ftz_i), "oge {label} should drop ftz(x)");
            } else {
                assert!(m.blocks[b1].body.contains(&sz_i), "oge {label} must NOT drop max_min_sz");
                assert!(m.blocks[b1].body.contains(&x_ftz_i), "oge {label} must NOT drop ftz(x)");
            }
            super::super::check::ssa(&m).expect("pred::OGE DAZ test must preserve valid SSA");
        }
    }

    #[test]
    fn fc_chain_handles_sign_preserving_and_rejects_forced_pos_zero_and_unflushed() {
        let build_chain = |mid_kind: u8, with_final_ftz: bool, extra_user: bool| {
            // `mid_kind`: 0 = F32Sign, 1 = I32Sign (real DXIL form: `write_f -> I32Sign -> bitcast -> sz2 -> I32Sign`), 2 = F32PosZero.
            let mut m = Module::default();
            let void = m.void();
            let i32t = m.int(32);
            let f32t = m.float();
            let main_ty = m.func_ty(void, vec![]);
            let _ = m.ptr(main_ty);
            let _main = m.function("main", main_ty, None, true);

            let src_ty = m.func_ty(f32t, vec![i32t]);
            let _ = m.ptr(src_ty);
            let src_fn = m.function("dx.op.src", src_ty, Some(Attr::ReadNone), false);
            let un_ty = m.func_ty(f32t, vec![i32t, f32t]);
            let _ = m.ptr(un_ty);
            let un_fn = m.function("dx.op.unary.f32", un_ty, Some(Attr::ReadNone), false);
            let bin_ty = m.func_ty(f32t, vec![i32t, f32t, f32t]);
            let _ = m.ptr(bin_ty);
            let bin_fn = m.function("dx.op.binary.f32", bin_ty, Some(Attr::ReadNone), false);
            let sink_ty = m.func_ty(void, vec![f32t, f32t]);
            let _ = m.ptr(sink_ty);
            let sink_fn = m.function("dx.op.sink2", sink_ty, None, false);

            let b0 = m.new_block();
            let c0 = m.i32(0);
            let c1 = m.i32(1);
            let c2 = m.i32(2);
            let c6 = m.i32(6);
            let c36 = m.i32(36);
            let z0 = m.f32(0);
            let min_p = m.f32(0x0080_0000);
            let sign_mask = m.i32(0x8000_0000);

            let a = m.call(b0, src_fn, vec![c0]);
            let b = m.call(b0, src_fn, vec![c1]);
            let c = m.call(b0, src_fn, vec![c2]);

            let make_sz_min = |m: &mut Module, x: V, y: V| {
                let ix = m.cast(b0, Cast::Bitcast, x, i32t);
                let iy = m.cast(b0, Cast::Bitcast, y, i32t);
                let or_xy = m.bin(b0, Bin::Or, ix, iy);
                let or_f = m.cast(b0, Cast::Bitcast, or_xy, f32t);
                let or_abs = m.call(b0, un_fn, vec![c6, or_f]);
                let is_m5z = m.cmp(b0, pred::OLT, or_abs, min_p);
                let raw = m.call(b0, bin_fn, vec![c36, x, y]);
                m.select(b0, is_m5z, or_f, raw)
            };
            let make_ftz_f32_sign = |m: &mut Module, x: V| {
                let ix = m.cast(b0, Cast::Bitcast, x, i32t);
                let s = m.bin(b0, Bin::And, ix, sign_mask);
                let sf = m.cast(b0, Cast::Bitcast, s, f32t);
                let xa = m.call(b0, un_fn, vec![c6, x]);
                let xm = m.cmp(b0, pred::OLT, xa, min_p);
                m.select(b0, xm, sf, x)
            };
            let make_ftz_i32_sign = |m: &mut Module, x: V| {
                let ix = m.cast(b0, Cast::Bitcast, x, i32t);
                let s = m.bin(b0, Bin::And, ix, sign_mask);
                let xa = m.call(b0, un_fn, vec![c6, x]);
                let xm = m.cmp(b0, pred::OLT, xa, min_p);
                m.select(b0, xm, s, ix)
            };
            let make_ftz_pos0 = |m: &mut Module, x: V| {
                let xa = m.call(b0, un_fn, vec![c6, x]);
                let xm = m.cmp(b0, pred::OLT, xa, min_p);
                m.select(b0, xm, z0, x)
            };

            let sz1 = make_sz_min(&mut m, a, b);
            let (ftz1, ftz1_f) = match mid_kind {
                0 => {
                    let f = make_ftz_f32_sign(&mut m, sz1);
                    (f, f)
                }
                1 => {
                    let i = make_ftz_i32_sign(&mut m, sz1);
                    let f = m.cast(b0, Cast::Bitcast, i, f32t);
                    (i, f)
                }
                _ => {
                    let f = make_ftz_pos0(&mut m, sz1);
                    (f, f)
                }
            };
            let sz2 = make_sz_min(&mut m, ftz1_f, c);
            let out1 = if with_final_ftz {
                if mid_kind == 1 {
                    let fin_i = make_ftz_i32_sign(&mut m, sz2);
                    m.cast(b0, Cast::Bitcast, fin_i, f32t)
                } else {
                    make_ftz_f32_sign(&mut m, sz2)
                }
            } else {
                sz2
            };
            let out2 = if extra_user { ftz1_f } else { z0 };
            let _ = m.call(b0, sink_fn, vec![out1, out2]);
            m.terminate(b0, Term::Ret);
            let V::Inst(ftz1_i) = ftz1 else { unreachable!() };
            let V::Inst(sz1_i) = sz1 else { unreachable!() };
            let V::Inst(sz2_i) = sz2 else { unreachable!() };
            (m, ftz1_i, sz1_i, sz2_i)
        };

        // 1. Default off (`fc_chain == false`) keeps intermediate `ftz1` (both F32Sign & I32Sign).
        for mid_kind in [0u8, 1u8] {
            let (mut m_off, ftz1, sz1, sz2) = build_chain(mid_kind, true, false);
            assert!(!m_off.float_clean_with(8, false));
            assert!(m_off.blocks[0].body.contains(&ftz1));
            assert!(m_off.blocks[0].body.contains(&sz1) && m_off.blocks[0].body.contains(&sz2));
        }

        // 2. Opt-in (`fc_chain == true`) drops `F32Sign` intermediate `ftz1`, keeps `sz1`/`sz2`/final `ftz`.
        let (mut m_f32, ftz1, sz1, sz2) = build_chain(0, true, false);
        assert!(m_f32.float_clean_with(8, true));
        assert!(!m_f32.blocks[0].body.contains(&ftz1), "intermediate F32Sign ftz must be dropped");
        assert!(m_f32.blocks[0].body.contains(&sz1) && m_f32.blocks[0].body.contains(&sz2));
        super::super::check::ssa(&m_f32).expect("fc_chain F32Sign must preserve valid SSA");

        // 3. Real DXIL `I32Sign` chain (`sz1 -> I32Sign -> bitcast f32 -> sz2 -> I32Sign`)!
        let (mut m_i32, ftz1, sz1, sz2) = build_chain(1, true, false);
        assert!(m_i32.float_clean_with(8, true));
        assert!(!m_i32.blocks[0].body.contains(&ftz1), "intermediate I32Sign ftz must be dropped");
        assert!(m_i32.blocks[0].body.contains(&sz1) && m_i32.blocks[0].body.contains(&sz2));
        super::super::check::ssa(&m_i32).expect("fc_chain I32Sign must preserve valid SSA");

        // 4. Counterexample: `-0 -> forced +0 (F32PosZero) -> FMin(+0)` MUST KEEP `ftz1`!
        let (mut m_pos0, ftz1, _, _) = build_chain(2, true, false);
        assert!(!m_pos0.float_clean_with(8, true));
        assert!(m_pos0.blocks[0].body.contains(&ftz1), "forced +0 intermediate ftz must NOT be dropped");

        // 5. Unflushed exit & external user of `ftz1` MUST KEEP `ftz1` (both F32Sign & I32Sign)!
        for mid_kind in [0u8, 1u8] {
            let (mut m_unflushed, ftz1, _, _) = build_chain(mid_kind, false, false);
            assert!(!m_unflushed.float_clean_with(8, true));
            assert!(m_unflushed.blocks[0].body.contains(&ftz1));

            let (mut m_esc, ftz1, _, _) = build_chain(mid_kind, true, true);
            assert!(!m_esc.float_clean_with(8, true));
            assert!(m_esc.blocks[0].body.contains(&ftz1));
        }
    }
}
