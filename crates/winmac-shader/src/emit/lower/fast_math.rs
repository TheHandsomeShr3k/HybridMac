//! Exact shortcuts in the float lowering ([`Mac::fast_math`],
//! `emit::Options::fast_math`, `WINMAC_FAST_MATH=1`): `max_min` and
//! `legacy_mul`, for this line's float mode.
//!
//! The console runs with IEEE mode off and reads 32-bit denormals as zeros.
//! The host does neither, so [`Lower::max_min`] flushes both operands and
//! orders -0 below +0 (a compare and a select on the bits), and
//! [`Lower::legacy_mul`] tests both operands' exponent bits for a zero
//! (`0 × anything = +0`). Where an operand is known, part of that cannot
//! change the result, and is left out:
//!
//! * the same value twice ([`Lower::same_sources`]: both sources the same
//!   operand with the same modifiers, the title's `v_max_f32 x, x clamp`
//!   saturate): a minimum or maximum then sees two zeros of one sign, so
//!   the fix-up for zeros of opposite signs gives what the host's
//!   operation gives; a legacy square is the plain square, which is +0
//!   wherever the operand's exponent bits are 0 (the square of a zero, or
//!   of a denormal, at most 2^-252, rounds to +0 in any denormal mode);
//! * a minimum or maximum with a constant whose exponent bits are not all 0
//!   (a normal number, an infinity, a NaN): no zero after the flush, so the
//!   fix-up never applies. Where that constant beats every denormal (a
//!   maximum with a positive one, a minimum with a negative one), the other
//!   operand's flush is left out too: a denormal and the zero it flushes to
//!   both give the constant, and so does a NaN;
//! * a legacy multiply with a constant whose exponent bits are 0: +0;
//! * a legacy multiply of a positive normal constant and a value converted
//!   from an integer ([`Known::from_int`]: +0, or finite and at least 1 in
//!   size, never -0): the plain product is +0 exactly where the integer is
//!   0, and the legacy test says the same.
//!
//! Constants are known as the lowering makes float operands of literals and
//! inline constants: an integer constant cast to a float
//! ([`Lower::as_float`]). Nothing else is assumed of the host: its
//! minimum, maximum and product are used as before, on the same operands
//! wherever the result could differ.
//!
//! A float compare would treat a denormal constant as no zero; here a
//! constant's exponent bits decide, as
//! the lowering's own tests do.
//!
//! # Values known flushed
//!
//! Mac ([`Mac::fast_flush`], `emit::Options::fast_flush`,
//! `WINMAC_FAST_FLUSH=1`; this line's, in the same spirit). The flush
//! ([`Lower::ftz`]: five instructions on the bits) is the identity on a
//! value that is no denormal, and some values the lowering makes cannot
//! be one ([`Known::flushed`]):
//!
//! * what the flush itself gives;
//! * a minimum or maximum ([`Lower::max_min`], with or without the
//!   shortcuts above) and a median ([`Lower::med3`]): the host's operation
//!   gives one of its operands, which are flushed, or a NaN, or the
//!   fix-up's zero; where a shortcut keeps an operand unflushed, the
//!   constant beats it and a denormal gives the constant;
//! * a result after the output modifier, which flushes ([`Lower::write_f`]),
//!   and a clamp to [0, 1] of a flushed value (it gives the value, 0 or 1);
//! * a value converted from an integer ([`Known::from_int`]);
//! * a constant: its flush is worked out here, as a constant.
//!
//! So `v_max3_f32` flushes its first result no more, nor does a minimum of
//! a maximum (`min(max(x, 0), 1)` written as two instructions) or a
//! median of a clamp.

use super::*;

/// 32-bit float exponent bits.
const EXP: u32 = 0x7F80_0000;

/// What the lowering knows of float values it made ([`Mac::fast_math`]).
#[derive(Default)]
pub(super) struct Known {
    /// Float casts of integer constants, by their bits.
    pub consts: Map<V, u32>,
    /// Values converted from integers (`v_cvt_f32_*`): +0, or finite and at
    /// least 1 in size.
    pub from_int: Set<V>,
    /// Values that are no denormal ([`Mac::fast_flush`]; the module notes).
    pub flushed: Set<V>,
    /// Values whose sign bit is guaranteed 0 (never `-0.0` or negative),
    /// tracked under [`Mac::m5_float_basic`].
    pub nonneg: Set<V>,
    /// Integer bitcast representations (`as_int`) of values known flushed
    /// (`Mac::m5_flush_prod_on`).
    pub int_flushed: Set<V>,
    /// Integer bitcast representations (`as_int`) of values known non-negative
    /// (`Mac::m5_flush_prod_on`).
    pub int_nonneg: Set<V>,
    /// Integer bitcast representations (`as_int`) of values converted from
    /// integers (`Mac::m5_flush_prod_on`).
    pub int_from_int: Set<V>,
}

impl Lower<'_> {
    /// Notes that `f`, a float cast of `x`, is a constant where `x` is one.
    pub(super) fn note_float_const(&mut self, x: V, f: V) {
        if let Some(k) = self.s.m.int_value(x) {
            self.known.consts.insert(f, k as u32);
        }
    }

    /// Notes that `f` is a value converted from an integer (`v_cvt_f32_*`).
    pub(super) fn note_from_int(&mut self, f: V) {
        self.known.from_int.insert(f);
    }

    /// Notes that `f` is no denormal (the module notes, "Values known
    /// flushed"), with [`Mac::fast_flush`].
    pub(super) fn note_flushed(&mut self, f: V) {
        if self.x.mac.fast_flush {
            self.known.flushed.insert(f);
        }
    }

    /// Notes that `f` has sign bit 0 (never `-0.0` or negative).
    pub(super) fn note_nonneg(&mut self, f: V) {
        if self.x.mac.m5_float_basic() {
            self.known.nonneg.insert(f);
        }
    }

    /// Whether `f` is known not to be a 32-bit denormal (either flushed,
    /// from integer, or a non-denormal constant).
    pub(super) fn is_known_flushed(&self, f: V) -> bool {
        self.known.flushed.contains(&f)
            || self.known.from_int.contains(&f)
            || self
                .known
                .consts
                .get(&f)
                .is_some_and(|&k| k & EXP != 0 || k & 0x7FFF_FFFF == 0)
    }

    /// Whether `f` is known to have sign bit 0 (never `-0.0` or negative).
    pub(super) fn is_known_nonneg(&self, f: V) -> bool {
        self.known.nonneg.contains(&f) || self.known.consts.get(&f).is_some_and(|&k| k >> 31 == 0)
    }

    /// Whether integer bit-pattern `x` is known not to represent a binary32
    /// denormal (`Mac::m5_flush_prod_on`).
    pub(super) fn is_int_known_flushed(&self, x: V) -> bool {
        self.known.int_flushed.contains(&x)
            || self.known.int_from_int.contains(&x)
            || self.s.m.int_value(x).is_some_and(|k| {
                let u = k as u32;
                u & EXP != 0 || u & 0x7FFF_FFFF == 0
            })
    }

    /// Whether integer bit-pattern `x` is known to have sign bit 0
    /// (`Mac::m5_flush_prod_on`).
    pub(super) fn is_int_known_nonneg(&self, x: V) -> bool {
        self.known.int_nonneg.contains(&x)
            || self.s.m.int_value(x).is_some_and(|k| (k as u32) >> 31 == 0)
    }

    /// Propagates float flushed/nonneg/from_int facts onto `x = bitcast(f -> i32)`
    /// (`Mac::m5_flush_prod_on`).
    pub(super) fn note_int_from_float(&mut self, f: V, x: V) {
        if !self.x.mac.m5_flush_prod_on() {
            return;
        }
        if self.is_known_flushed(f) {
            self.known.int_flushed.insert(x);
        }
        if self.is_known_nonneg(f) {
            self.known.int_nonneg.insert(x);
        }
        if self.known.from_int.contains(&f) {
            self.known.int_from_int.insert(x);
        }
    }

    /// Restores float flushed/nonneg/from_int facts onto `f = bitcast(x -> f32)`
    /// (`Mac::m5_flush_prod_on`).
    pub(super) fn note_float_from_int(&mut self, x: V, f: V) {
        if !self.x.mac.m5_flush_prod_on() {
            return;
        }
        if self.known.int_from_int.contains(&x) {
            self.note_from_int(f);
        }
        if self.known.int_flushed.contains(&x) {
            self.note_flushed(f);
        }
        if self.known.int_nonneg.contains(&x) {
            self.note_nonneg(f);
        }
    }

    /// Whether `v` is a known float constant whose exponent bits are nonzero.
    pub(super) fn known_nonzero_const(&self, v: V) -> bool {
        self.known.consts.get(&v).is_some_and(|&k| k & EXP != 0)
    }

    /// [`Lower::ftz`] of a value known: itself, or a constant's flush as a
    /// constant; `None` otherwise, or without [`Mac::fast_flush`].
    pub(super) fn ftz_known(&mut self, f: V) -> Option<V> {
        if !self.x.mac.fast_flush {
            return None;
        }
        if self.known.flushed.contains(&f) || self.known.from_int.contains(&f) {
            return Some(f);
        }
        let k = *self.known.consts.get(&f)?;
        if k & EXP != 0 {
            self.known.flushed.insert(f);
            return Some(f);
        }
        let zero = self.s.m.i32(k & 0x8000_0000);
        let r = self.as_float(zero);
        self.known.flushed.insert(r);
        Some(r)
    }

    /// The output modifier `clamp` (DXIL `saturate`) of `f`: no denormal
    /// where `f` is none ([`Mac::fast_flush`]).
    pub(super) fn saturate_known(&mut self, f: V) -> V {
        let r = self.unary(7, f);
        if self.known.flushed.contains(&f) || self.known.from_int.contains(&f) {
            self.note_flushed(r);
        }
        r
    }

    /// The bits of a float constant operand, with [`Mac::fast_math`].
    fn known_bits(&self, v: V) -> Option<u32> {
        self.x
            .mac
            .fast_math
            .then(|| self.known.consts.get(&v).copied())
            .flatten()
    }

    /// Whether sources 0 and 1 of `inst` are one value: the same operand,
    /// the same modifiers, no DPP or SDWA, with [`Mac::fast_math`].
    pub(super) fn same_sources(&self, inst: &Inst) -> bool {
        let Fields::Valu(v) = &inst.fields else {
            return false;
        };
        let bit = |m: u8, k: u8| m >> k & 1;
        self.x.mac.fast_math
            && self.src0.is_none()
            && v.dpp.is_none()
            && v.sdwa.is_none()
            && v.src.len() >= 2
            && v.src[0] == v.src[1]
            && bit(v.abs, 0) == bit(v.abs, 1)
            && bit(v.neg, 0) == bit(v.neg, 1)
    }

    /// [`Lower::max_min`] where an operand makes part of it unnecessary (the
    /// module notes); `None`: as before.
    pub(super) fn max_min_known(&mut self, max: bool, a: V, b: V) -> Option<V> {
        if !self.x.mac.fast_math {
            return None;
        }
        let op = if max { 35 } else { 36 };
        if a == b {
            let f = self.ftz(a);
            return Some(self.binary(op, f, f));
        }
        // A constant that beats every denormal: positive for a maximum,
        // negative for a minimum (infinities included, NaNs not).
        let beats = |k: u32| {
            let size = k & 0x7FFF_FFFF;
            (0x0080_0000..=EXP).contains(&size) && (k >> 31 == 0) == max
        };
        // The operands keep their order (a NaN's payload is the host's choice).
        for constant_second in [true, false] {
            let (constant, other) = if constant_second { (b, a) } else { (a, b) };
            if self.x.mac.m5_float_basic()
                && let Some(k) = self.known.consts.get(&constant).copied()
                && k & EXP == 0
            {
                // max(x, +0.0/+denorm) = select(x >= +2^-126, x, +0.0) (ordered: false on NaN).
                if max && k >> 31 == 0 {
                    let c = self.cur;
                    let normal = self.s.m.f32(f32::MIN_POSITIVE.to_bits());
                    let pos = self.s.m.cmp(c, pred::OGE, other, normal);
                    let zero = self.s.m.f32(0);
                    let r = self.s.m.select(c, pos, other, zero);
                    self.note_nonneg(r);
                    return Some(r);
                }
                // min(x, -0.0/-denorm) = select(x <= -2^-126, x, -0.0) (ordered: false on NaN).
                if !max && k >> 31 == 1 {
                    let c = self.cur;
                    let neg_normal = self.s.m.f32(0x8080_0000);
                    let neg = self.s.m.cmp(c, pred::OLE, other, neg_normal);
                    let nzero = self.s.m.f32(0x8000_0000);
                    return Some(self.s.m.select(c, neg, other, nzero));
                }
            }
        }
        if self.x.mac.m5_float_basic()
            && self.is_known_flushed(a)
            && self.is_known_flushed(b)
            && self.is_known_nonneg(a)
            && self.is_known_nonneg(b)
        {
            let r = self.binary(op, a, b);
            self.note_nonneg(r);
            return Some(r);
        }
        for constant_second in [true, false] {
            let (constant, other) = if constant_second { (b, a) } else { (a, b) };
            let Some(k) = self.known_bits(constant).filter(|k| k & EXP != 0) else {
                continue;
            };
            let other = if beats(k) { other } else { self.ftz(other) };
            let (x, y) = if constant_second { (other, constant) } else { (constant, other) };
            return Some(self.binary(op, x, y));
        }
        None
    }

    /// Bit-exact M5 lowering of `v_med3_f32(a, b, third)` (`Mac::m5_med3`):
    /// 1. Where two operands are non-NaN constants `lo <= hi` (with `-0 < +0`),
    ///    lowers directly to a 2-3 op clamp (skipping `ftz` when bounds exclude
    ///    denormals, or folding to `lo` when `lo == hi`).
    /// 2. Otherwise uses 5 plain IEEE `FMin`/`FMax` calls plus a single final
    ///    zero-sign fixup (sign-majority when `!nan`, any `-0.0` when `nan`),
    ///    replacing 5 calls to `max_min_flushed`.
    pub(super) fn med3_m5(&mut self, a: V, b: V, third: V) -> V {
        let c = self.cur;
        let is_non_nan_const = |l: &Self, v: V| -> Option<u32> {
            let k = *l.known.consts.get(&v)?;
            ((k & 0x7FFF_FFFF) <= EXP).then_some(k)
        };
        let flush_const = |k: u32| if k & EXP == 0 { k & 0x8000_0000 } else { k };
        let ordered_le = |u: u32, v: u32| {
            let (fu, fv) = (f32::from_bits(u), f32::from_bits(v));
            if fu != fv {
                fu < fv
            } else if (u & 0x7FFF_FFFF) == 0 && (v & 0x7FFF_FFFF) == 0 {
                (u >> 31) >= (v >> 31)
            } else {
                true
            }
        };

        // Check all 3 choices for which operand is dynamic `x` and which two are non-NaN constants.
        let triples = [(a, b, third), (b, a, third), (third, a, b)];
        for (x, c1, c2) in triples {
            if let (Some(k1), Some(k2)) = (is_non_nan_const(self, c1), is_non_nan_const(self, c2)) {
                let (f1, f2) = (flush_const(k1), flush_const(k2));
                let (lo_b, hi_b) = if ordered_le(f1, f2) { (f1, f2) } else { (f2, f1) };
                if lo_b == hi_b {
                    return self.s.m.f32(lo_b);
                }
                let lo_pos_norm = (lo_b >> 31) == 0 && (lo_b & EXP) != 0;
                let lo_neg_norm = (lo_b >> 31) == 1 && (lo_b & EXP) != 0;
                let hi_pos_norm = (hi_b >> 31) == 0 && (hi_b & EXP) != 0;
                let hi_neg_norm = (hi_b >> 31) == 1 && (hi_b & EXP) != 0;
                // Positive or negative interval excluding zero: no `ftz(x)` needed!
                if lo_pos_norm || hi_neg_norm {
                    let lo_v = self.s.m.f32(lo_b);
                    let hi_v = self.s.m.f32(hi_b);
                    let m = self.binary(35, lo_v, x);
                    return self.binary(36, m, hi_v);
                }
                // Straddles zero with normal bounds (e.g. [-65504.0, +65504.0]):
                if lo_neg_norm && hi_pos_norm {
                    let xf = self.ftz(x);
                    let lo_v = self.s.m.f32(lo_b);
                    let hi_v = self.s.m.f32(hi_b);
                    let m = self.binary(35, lo_v, xf);
                    return self.binary(36, m, hi_v);
                }
                // [+0.0, hi] with positive normal/Inf `hi`: 3 ops, handles NaN & -0 & denormals!
                if lo_b == 0 && hi_pos_norm {
                    let min_n = self.s.m.f32(f32::MIN_POSITIVE.to_bits());
                    let pos = self.s.m.cmp(c, pred::OGE, x, min_n);
                    let zero = self.s.m.f32(0);
                    let t = self.s.m.select(c, pos, x, zero);
                    let hi_v = self.s.m.f32(hi_b);
                    return self.binary(36, t, hi_v);
                }
                // [lo, -0.0] with negative normal/Inf `lo`: 3 ops!
                if lo_neg_norm && hi_b == 0x8000_0000 {
                    let lo_v = self.s.m.f32(lo_b);
                    let t = self.binary(35, lo_v, x);
                    let neg_min_n = self.s.m.f32(0x8080_0000);
                    let neg = self.s.m.cmp(c, pred::OLE, t, neg_min_n);
                    let nzero = self.s.m.f32(0x8000_0000);
                    return self.s.m.select(c, neg, t, nzero);
                }
                break;
            }
        }

        // General 3-operand M5 median: 5 plain FMin/FMax + single zero-sign fixup.
        let (a, b, third) = (self.ftz(a), self.ftz(b), self.ftz(third));
        let lo = self.binary(36, a, b);
        let hi = self.binary(35, a, b);
        let t = self.binary(36, hi, third);
        let med = self.binary(35, lo, t);
        let least = self.binary(36, lo, third);
        let ab = self.s.m.cmp(c, pred::UNO, a, b);
        let nan3 = self.s.m.cmp(c, pred::UNO, third, third);
        let nan = self.s.m.bin(c, Bin::Or, ab, nan3);
        let r = self.s.m.select(c, nan, least, med);
        let ir = self.as_int(r);
        let abs_mask = self.s.m.i32(0x7FFF_FFFF);
        let sign_mask = self.s.m.i32(0x8000_0000);
        let izero = self.s.m.i32(0);
        let r_mag = self.s.m.bin(c, Bin::And, ir, abs_mask);
        let r_zero = self.s.m.cmp(c, pred::EQ, r_mag, izero);
        let (ia, ib, ic) = (self.as_int(a), self.as_int(b), self.as_int(third));
        // Non-NaN zero median: sign bit is MAJ(sign(a), sign(b), sign(c)).
        let ab_and = self.s.m.bin(c, Bin::And, ia, ib);
        let ab_or = self.s.m.bin(c, Bin::Or, ia, ib);
        let c_and = self.s.m.bin(c, Bin::And, ic, ab_or);
        let maj = self.s.m.bin(c, Bin::Or, ab_and, c_and);
        let maj_sign = self.s.m.bin(c, Bin::And, maj, sign_mask);
        // NaN zero least: -0.0 iff any operand is exact -0.0 (0x8000_0000).
        let za = self.s.m.cmp(c, pred::EQ, ia, sign_mask);
        let zb = self.s.m.cmp(c, pred::EQ, ib, sign_mask);
        let zc = self.s.m.cmp(c, pred::EQ, ic, sign_mask);
        let zab = self.s.m.bin(c, Bin::Or, za, zb);
        let any_nz = self.s.m.bin(c, Bin::Or, zab, zc);
        let nan_sign = self.s.m.select(c, any_nz, sign_mask, izero);
        let fixed_zero = self.s.m.select(c, nan, nan_sign, maj_sign);
        let fixed_i = self.s.m.select(c, r_zero, fixed_zero, ir);
        self.as_float(fixed_i)
    }

    /// [`Lower::legacy_mul`] where an operand decides it (the module notes);
    /// `None`: as before.
    pub(super) fn legacy_mul_known(&mut self, a: V, b: V) -> Option<V> {
        if !self.x.mac.fast_math {
            return None;
        }
        let zero_exp = |l: &Self, v: V| l.known_bits(v).is_some_and(|k| k & EXP == 0);
        if zero_exp(self, a) || zero_exp(self, b) {
            return Some(self.s.m.f32(0));
        }
        let positive_normal = |l: &Self, v: V| l.known_bits(v).is_some_and(|k| (0x0080_0000..EXP).contains(&k));
        let int = |l: &Self, v: V| l.known.from_int.contains(&v);
        if a == b || positive_normal(self, a) && int(self, b) || positive_normal(self, b) && int(self, a) {
            return Some(self.s.m.bin(self.cur, Bin::Mul, a, b));
        }
        None
    }
}
