//! Mac (`WINMAC_M5_NARROW16`, `emit::Options::m5_narrow16`):
//! Native M5 Pro AGX FP16 unlocking & dead NaN-payload fixup elimination for
//! `Lower::narrow16` (`lower.rs:3085-3112`).
//!
//! Under `M5_EXACT`, `Lower::narrow16` already emits DXIL SM 6.2
//! `fptrunc float -> half`, `bitcast half -> i16`, `zext i16 -> i32`, but wraps
//! every site in an 11-instruction integer `bitcast(f -> i32)` NaN-payload
//! preservation `select`. That dual float/int use prevents Apple's M5 Pro AGX
//! backend from auto-demoting RDNA2 `v_*_f16` / `v_pk_*_f16` ops into native
//! hardware `FP16` ALU, and bloats provably non-NaN `v_med3_f32`-clamped SH
//! packs by 17-21% AGX instructions.
//!
//! Modes:
//! - `0`: off (default; byte-for-byte identical DXIL).
//! - `1` (`nonan` / `strict`): 100% strictly bit-exact (zero NaN-payload delta).
//!   Folds `dx.op.legacyF16ToF32(non-NaN CONST)` to its exact `f32` constant,
//!   drops the 11-op `narrow16` NaN-payload fixup ONLY when the input `f32` is
//!   mathematically proven non-NaN (propagating through `FMin`/`FMax` with a
//!   non-NaN operand, `max_min_flushed` signed-zero `select`, `med3` `UNO`
//!   `select`, `Saturate`, `FAbs`, `UiToFp`/`SiToFp`, and VGPR `bitcast`
//!   round-trips), and strips redundant `and i32 %narrow16, 0xFFFF`.
//! - `2` (`safe` / `auto`, recommended): Everything in mode `1`, plus drops
//!   `narrow16` NaN-payload fixups (canonical quiet NaN `0x7e00`, bit-exact for
//!   all finite, subnormal, signed-zero, and infinite values) whenever the
//!   shader passes the spill-safety gate (`live_insts <= 12_000` or
//!   `narrow_sites >= 25 && f16_alu_sites >= 10`). Unlocks native AGX `FP16`
//!   ALU on two shaders of a temporal filter (-9.8%, -10.1%), one for a
//!   matrix product (-40.8%) and one for lighting (-1.4%),
//!   while cleanly skipping spill-sensitive giant low-`narrow16` shaders like
//!   one with 9 sites and 0 f16 ALU.
//! - `3` (`all` / `force`): Unguarded mode `2` for A/B testing.

use std::collections::{HashMap, HashSet};

use super::super::{Bin, Cast, Const, Module, Op, Term, TypeDef, V, for_each_operand, pred};
use super::{map_operands, resolve};

/// Shaders with at most this many live IR instructions are below the AGX
/// 126-TReg spill cliff and safely enable mode `2` on all `narrow16` sites.
const SPILL_GUARD_MAX_INSTS: usize = 12_000;
/// Giant shaders above [`SPILL_GUARD_MAX_INSTS`] only enable mode `2` when
/// they carry dense native RDNA2 `f16` ALU (e.g. 45 sites, 26 ALU;
/// cleanly excludes one with 9 sites, 0 ALU).
const SPILL_GUARD_MIN_SITES: usize = 25;
const SPILL_GUARD_MIN_F16_ALU: usize = 10;
/// Mode `5` (`dense`/`v5`): uncap compute shaders in `12_001..=16_000` live ops
/// when they carry dense `f16` packing (`>= 32` `narrow16` sites, e.g.
/// one that prefilters light probes: 13,357 ops, 140 sites),
/// while keeping low-site spill-sensitive giants (9 sites) skipped.
const DENSE_PACK_MAX_INSTS: usize = 16_000;
const DENSE_PACK_MIN_SITES: usize = 32;

/// Exact IEEE-754 binary16 -> binary32 bit conversion for non-NaN values
/// (`(h & 0x7FFF) <= 0x7C00`: ±0, subnormals, normals, and ±Inf).
pub(super) fn f16_non_nan_to_f32_bits(h: u16) -> u32 {
    let sign = u32::from(h & 0x8000) << 16;
    let exp = u32::from((h >> 10) & 0x1F);
    let mant = u32::from(h & 0x03FF);
    if exp == 0 {
        if mant == 0 {
            sign
        } else {
            let shift = mant.leading_zeros() - 21; // 1..=10
            let norm_mant = (mant << shift) & 0x03FF;
            let f32_exp = (127 - 14) - shift;
            sign | (f32_exp << 23) | (norm_mant << 13)
        }
    } else if exp == 0x1F {
        sign | 0x7F80_0000
    } else {
        sign | ((exp + (127 - 15)) << 23) | (mant << 13)
    }
}

impl Module {
    fn float_const_bits(&self, v: V) -> Option<u32> {
        let V::Const(ci) = v else { return None };
        match self.consts[ci as usize].1 {
            Const::Float(bits) => Some(bits),
            _ => None,
        }
    }

    fn is_call_named(&self, i: u32, target: &str) -> bool {
        matches!(&self.insts[i as usize].op, Op::Call(f, _) if self.funcs[*f as usize].name == target)
    }

    fn is_legacy_f16_to_f32(&self, v: V) -> bool {
        matches!(v, V::Inst(i) if self.is_call_named(i, "dx.op.legacyF16ToF32"))
    }

    /// Matches `Lower::narrow16`'s `M5_EXACT` idiom (`lower.rs:3085-3112`):
    ///   %rounded = fptrunc float %f to half
    ///   %raw     = bitcast half %rounded to i16
    ///   %native  = zext i16 %raw to i32
    ///   %special = icmp ugt (and (bitcast float %f to i32), 0x7fff_ffff), 0x7f80_0000
    ///   %out     = select i1 %special, i32 %quiet, i32 %native
    /// Returns `Some((f, native))` when matched.
    fn match_narrow16(&self, idx: u32) -> Option<(V, V)> {
        let Op::Select(cond, _quiet, native) = self.insts[idx as usize].op else {
            return None;
        };
        let V::Inst(ni) = native else { return None };
        let Op::Cast(Cast::ZExt, raw) = self.insts[ni as usize].op else {
            return None;
        };
        if self.types[self.insts[ni as usize].ty.0 as usize] != TypeDef::Int(32) {
            return None;
        }
        let V::Inst(ri) = raw else { return None };
        let Op::Cast(Cast::Bitcast, rounded) = self.insts[ri as usize].op else {
            return None;
        };
        if self.types[self.insts[ri as usize].ty.0 as usize] != TypeDef::Int(16) {
            return None;
        }
        let V::Inst(hi) = rounded else { return None };
        let Op::Cast(Cast::FpTrunc, f) = self.insts[hi as usize].op else {
            return None;
        };
        if self.types[self.insts[hi as usize].ty.0 as usize] != TypeDef::Half {
            return None;
        }

        // Verify `cond` is `icmp ugt (and (bitcast %f), 0x7fff_ffff), 0x7f80_0000`.
        let V::Inst(ci) = cond else { return None };
        let Op::Cmp(pred::IUGT, abs_v, inf_v) = self.insts[ci as usize].op else {
            return None;
        };
        if self.int_value(inf_v) != Some(0x7F80_0000) {
            return None;
        }
        let V::Inst(ai) = abs_v else { return None };
        let Op::Bin(Bin::And, bits_v, mask_v) = self.insts[ai as usize].op else {
            return None;
        };
        let bits = if self.int_value(mask_v) == Some(0x7FFF_FFFF) {
            bits_v
        } else if self.int_value(bits_v) == Some(0x7FFF_FFFF) {
            mask_v
        } else {
            return None;
        };
        let peel_bitcast = |mut v: V| -> V {
            for _ in 0..4 {
                if let V::Inst(idx) = v
                    && let Op::Cast(Cast::Bitcast, inner) = self.insts[idx as usize].op
                {
                    v = inner;
                } else {
                    break;
                }
            }
            v
        };
        if peel_bitcast(bits) != peel_bitcast(f) {
            return None;
        }
        Some((f, native))
    }

    /// Whether `f` is directly produced by a float ALU op consuming at least one
    /// `dx.op.legacyF16ToF32` input (true RDNA2 `v_*_f16` / `v_pk_*_f16`).
    fn is_f16_alu_input(&self, f: V) -> bool {
        let V::Inst(i) = f else { return false };
        match &self.insts[i as usize].op {
            Op::Bin(Bin::Add | Bin::Sub | Bin::Mul | Bin::SDiv, a, b) => {
                self.is_legacy_f16_to_f32(*a) || self.is_legacy_f16_to_f32(*b)
            }
            Op::Call(fid, args) => {
                let name = self.funcs[*fid as usize].name.as_str();
                matches!(
                    name,
                    "dx.op.tertiary.f32" | "dx.op.binary.f32" | "dx.op.unary.f32"
                ) && args.iter().skip(1).any(|&a| self.is_legacy_f16_to_f32(a))
            }
            _ => false,
        }
    }

    /// Sound fixpoint set of `f32` values provably never NaN (and `i32` values
    /// holding non-NaN `f32` bit patterns across VGPR `bitcast` round-trips).
    fn compute_non_nan(&self, reached: &[bool]) -> HashSet<V> {
        let mut non_nan_f: HashSet<V> = HashSet::new();
        let mut non_nan_i: HashSet<V> = HashSet::new();

        for (ci, (ty, c)) in self.consts.iter().enumerate() {
            let v = V::Const(ci as u32);
            match (&self.types[ty.0 as usize], c) {
                (TypeDef::Float, Const::Float(bits)) if (bits & 0x7FFF_FFFF) <= 0x7F80_0000 => {
                    non_nan_f.insert(v);
                }
                (TypeDef::Int(32), Const::Int(val))
                    if ((*val as u32) & 0x7FFF_FFFF) <= 0x7F80_0000 =>
                {
                    non_nan_i.insert(v);
                }
                _ => {}
            }
        }

        // Helper: matches WinMac's signed-zero fixup in `max_min_flushed`
        // (`lower.rs:3046-3060`):
        //   cond = icmp eq (and (or ia, ib), 0x7fff_ffff), 0
        //   t    = bitcast (and/or ia, ib) to float
        // Whenever `cond` is true, both `ia` and `ib` have zero magnitude, so
        // `t` is strictly +0.0 or -0.0 (never NaN).
        let is_signed_zero_select_true = |cond: V, t: V| -> bool {
            let V::Inst(ci) = cond else { return false };
            let Op::Cmp(pred::EQ, mag_v, zero_v) = self.insts[ci as usize].op else {
                return false;
            };
            let mag = if self.int_value(zero_v) == Some(0) {
                mag_v
            } else if self.int_value(mag_v) == Some(0) {
                zero_v
            } else {
                return false;
            };
            let V::Inst(mi) = mag else { return false };
            let Op::Bin(Bin::And, or_v, mask_v) = self.insts[mi as usize].op else {
                return false;
            };
            let either = if self.int_value(mask_v) == Some(0x7FFF_FFFF) {
                or_v
            } else if self.int_value(or_v) == Some(0x7FFF_FFFF) {
                mask_v
            } else {
                return false;
            };
            let V::Inst(ei) = either else { return false };
            let Op::Bin(Bin::Or, ia, ib) = self.insts[ei as usize].op else {
                return false;
            };

            let V::Inst(ti) = t else { return false };
            let Op::Cast(Cast::Bitcast, sign_v) = self.insts[ti as usize].op else {
                return false;
            };
            let V::Inst(si) = sign_v else { return false };
            match self.insts[si as usize].op {
                Op::Bin(Bin::And | Bin::Or, x, y) => {
                    (x == ia && y == ib) || (x == ib && y == ia)
                }
                _ => false,
            }
        };

        for _ in 0..8 {
            let mut changed = false;
            for (b, blk) in self.blocks.iter().enumerate() {
                if !reached[b] {
                    continue;
                }
                for &idx in blk.phis.iter().chain(&blk.body) {
                    let v = V::Inst(idx);
                    let inst = &self.insts[idx as usize];
                    let ty = &self.types[inst.ty.0 as usize];

                    if *ty == TypeDef::Float && !non_nan_f.contains(&v) {
                        let ok = match &inst.op {
                            Op::Cast(Cast::UiToFp | Cast::SiToFp, _) => true,
                            Op::Cast(Cast::Bitcast, src) => non_nan_i.contains(src),
                            Op::Call(fid, args) => {
                                let name = self.funcs[*fid as usize].name.as_str();
                                let opc = args.first().and_then(|&a| self.int_value(a));
                                match (name, opc) {
                                    // Saturate clamps NaN -> +0.0.
                                    ("dx.op.unary.f32", Some(7)) => true,
                                    // FAbs preserves non-NaN.
                                    ("dx.op.unary.f32", Some(6)) => {
                                        args.get(1).is_some_and(|a| non_nan_f.contains(a))
                                    }
                                    // FMax(35) / FMin(36): returns the non-NaN operand if either is non-NaN.
                                    ("dx.op.binary.f32", Some(35 | 36)) => {
                                        args.get(1).is_some_and(|a| non_nan_f.contains(a))
                                            || args.get(2).is_some_and(|a| non_nan_f.contains(a))
                                    }
                                    ("dx.op.legacyF16ToF32", _) => args
                                        .get(1)
                                        .and_then(|&a| self.int_value(a))
                                        .is_some_and(|c| (c as u32 & 0x7FFF) <= 0x7C00),
                                    _ => false,
                                }
                            }
                            Op::Select(cond, t, f) => {
                                if non_nan_f.contains(t) && non_nan_f.contains(f) {
                                    true
                                } else if non_nan_f.contains(f) && is_signed_zero_select_true(*cond, *t) {
                                    true
                                } else if non_nan_f.contains(t)
                                    && let V::Inst(ci) = *cond
                                    && let Op::Cmp(pred::UNO, x, y) = self.insts[ci as usize].op
                                {
                                    // When `uno(x, y)` is false, neither x nor y is NaN.
                                    *f == x || *f == y
                                } else {
                                    false
                                }
                            }
                            // Float negation (`fsub -0.0, x`) preserves non-NaN.
                            Op::Bin(Bin::Sub, a, b) => {
                                self.float_const_bits(*a) == Some(0x8000_0000)
                                    && non_nan_f.contains(b)
                            }
                            Op::Phi(edges) => {
                                !edges.is_empty()
                                    && edges.iter().all(|&(ev, _)| ev == v || non_nan_f.contains(&ev))
                            }
                            _ => false,
                        };
                        if ok {
                            non_nan_f.insert(v);
                            changed = true;
                        }
                    } else if *ty == TypeDef::Int(32) && !non_nan_i.contains(&v) {
                        let ok = match &inst.op {
                            Op::Cast(Cast::Bitcast, src) => non_nan_f.contains(src),
                            Op::Select(_, t, f) => non_nan_i.contains(t) && non_nan_i.contains(f),
                            Op::Phi(edges) => {
                                !edges.is_empty()
                                    && edges.iter().all(|&(ev, _)| ev == v || non_nan_i.contains(&ev))
                            }
                            _ => false,
                        };
                        if ok {
                            non_nan_i.insert(v);
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        non_nan_f
    }

    /// Runs `WINMAC_M5_NARROW16` (`mode`: `0` off, `1` strictly non-NaN proven,
    /// `2` safe spill-gated all-`narrow16`, `3` force-all, `4` stage-aware uncapped Pixel).
    pub(crate) fn narrow16_opt(&mut self, mode: u8, pixel: bool) -> bool {
        if mode == 0 || self.blocks.is_empty() {
            return false;
        }
        let reached = self.reached();

        // Count live instructions and scan all `narrow16` & `legacyF16ToF32(CONST)` sites.
        let mut live_insts: usize = 0;
        let mut narrow_sites: Vec<(u32, V, V)> = Vec::new();
        let mut f16_const_sites: Vec<(u32, u16)> = Vec::new();
        let mut f16_alu_sites: usize = 0;

        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            live_insts += blk.phis.len() + blk.body.len();
            for &idx in &blk.body {
                if let Some((f, native)) = self.match_narrow16(idx) {
                    if self.is_f16_alu_input(f) {
                        f16_alu_sites += 1;
                    }
                    narrow_sites.push((idx, f, native));
                } else if self.is_call_named(idx, "dx.op.legacyF16ToF32")
                    && let Op::Call(_, args) = &self.insts[idx as usize].op
                    && let Some(c) = args.get(1).and_then(|&a| self.int_value(a))
                    && (c as u32 & 0x7FFF) <= 0x7C00
                {
                    f16_const_sites.push((idx, c as u16));
                }
            }
        }

        if narrow_sites.is_empty() && f16_const_sites.is_empty() {
            return false;
        }

        let drop_all_nan = match mode {
            1 => false,
            2 => {
                live_insts <= SPILL_GUARD_MAX_INSTS
                    || (narrow_sites.len() >= SPILL_GUARD_MIN_SITES
                        && f16_alu_sites >= SPILL_GUARD_MIN_F16_ALU)
            }
            4 => {
                pixel
                    || live_insts <= SPILL_GUARD_MAX_INSTS
                    || (narrow_sites.len() >= SPILL_GUARD_MIN_SITES
                        && f16_alu_sites >= SPILL_GUARD_MIN_F16_ALU)
            }
            5 => {
                pixel
                    || live_insts <= SPILL_GUARD_MAX_INSTS
                    || (live_insts <= DENSE_PACK_MAX_INSTS
                        && narrow_sites.len() >= DENSE_PACK_MIN_SITES)
                    || (narrow_sites.len() >= SPILL_GUARD_MIN_SITES
                        && f16_alu_sites >= SPILL_GUARD_MIN_F16_ALU)
            }
            _ => true,
        };

        let non_nan = if drop_all_nan {
            HashSet::new()
        } else {
            self.compute_non_nan(&reached)
        };

        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut changed = false;

        // 1. Constant-fold `dx.op.legacyF16ToF32(non-NaN CONST)` -> exact `f32` constant.
        for (idx, h) in f16_const_sites {
            let bits = f16_non_nan_to_f32_bits(h);
            let fc = self.f32(bits);
            repl[idx as usize] = Some(fc);
            changed = true;
        }

        // 2. Drop 11-op NaN-payload fixups on eligible `narrow16` sites.
        let mut narrow_u16_outputs: HashSet<V> = HashSet::new();
        for (idx, f, native) in narrow_sites {
            let sel_v = V::Inst(idx);
            narrow_u16_outputs.insert(sel_v);
            narrow_u16_outputs.insert(native);
            if drop_all_nan || non_nan.contains(&f) {
                repl[idx as usize] = Some(native);
                changed = true;
            }
        }

        // 3. Strip redundant `and i32 %x, 0xFFFF` on `narrow16` outputs (already 0..=0xFFFF).
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in &blk.body {
                if let Op::Bin(Bin::And, a, b_op) = self.insts[idx as usize].op {
                    let a_res = resolve(&repl, a);
                    let b_res = resolve(&repl, b_op);
                    if self.int_value(b_res) == Some(0xFFFF) && narrow_u16_outputs.contains(&a_res) {
                        repl[idx as usize] = Some(a_res);
                        changed = true;
                    } else if self.int_value(a_res) == Some(0xFFFF)
                        && narrow_u16_outputs.contains(&b_res)
                    {
                        repl[idx as usize] = Some(b_res);
                        changed = true;
                    }
                }
            }
        }

        let mut any_changed = changed;
        if changed {
            self.apply_narrow16_repl(&reached, &repl);
            self.drop_dead();
        }
        if mode >= 5 && self.narrow16_v5_clamp_and_ftz_opt() {
            any_changed = true;
        }
        any_changed
    }

    fn finite_f32_const(&self, v: V) -> Option<f32> {
        let bits = self.float_const_bits(v)?;
        let f = f32::from_bits(bits);
        f.is_finite().then_some(f)
    }

    fn match_fbin(&self, v: V, opcode: i64) -> Option<(V, V)> {
        let V::Inst(i) = v else { return None };
        let Op::Call(fid, args) = &self.insts[i as usize].op else {
            return None;
        };
        if self.funcs[*fid as usize].name == "dx.op.binary.f32"
            && args.len() == 3
            && self.int_value(args[0]) == Some(opcode)
        {
            Some((args[1], args[2]))
        } else {
            None
        }
    }

    /// Unwrap `Lower::max_min_flushed`'s signed-zero fixup `select`:
    /// `select(icmp eq (and (or a_bits b_bits) 0x7FFF_FFFF) 0, bitcast(...), raw_call)`.
    fn peel_max_min_flushed(&self, v: V) -> V {
        let V::Inst(i) = v else { return v };
        if let Op::Select(V::Inst(ci), V::Inst(bi), raw) = self.insts[i as usize].op
            && let Op::Cmp(pred::EQ, V::Inst(ai), z) = self.insts[ci as usize].op
            && self.int_value(z) == Some(0)
            && let Op::Bin(Bin::And, _, mask) = self.insts[ai as usize].op
            && self.int_value(mask) == Some(0x7FFF_FFFF)
            && matches!(self.insts[bi as usize].op, Op::Cast(Cast::Bitcast, _))
            && (self.match_fbin(raw, 35).is_some() || self.match_fbin(raw, 36).is_some())
        {
            raw
        } else {
            v
        }
    }

    /// Match `Lower::ftz(x)`: `bitcast(select(den, and(bits(x), 0x8000_0000), bits(x))) -> x`.
    fn match_ftz_input(&self, v: V) -> Option<V> {
        let V::Inst(i) = v else { return None };
        let Op::Cast(Cast::Bitcast, V::Inst(si)) = self.insts[i as usize].op else {
            return None;
        };
        let Op::Select(V::Inst(ci), V::Inst(sign_i), raw_bits) = self.insts[si as usize].op else {
            return None;
        };
        let Op::Bin(Bin::And, sa, sb) = self.insts[sign_i as usize].op else {
            return None;
        };
        let sign_src = if self.int_value(sb).map(|k| k as u32) == Some(0x8000_0000) {
            sa
        } else if self.int_value(sa).map(|k| k as u32) == Some(0x8000_0000) {
            sb
        } else {
            return None;
        };
        if sign_src != raw_bits {
            return None;
        }
        // Recover the original `float` value from `raw_bits = bitcast float %x to i32` first
        // so the `OLT(FAbs(orig), FLT_MIN)` guard verifies it checks the exact same operand.
        let V::Inst(ri) = raw_bits else { return None };
        let Op::Cast(Cast::Bitcast, orig) = self.insts[ri as usize].op else {
            return None;
        };
        if self.types[self.type_of(orig).0 as usize] != TypeDef::Float {
            return None;
        }
        // Check `den`: either `icmp eq (and bits 0x7F80_0000) 0` or `fcmp olt (fabs orig) FLT_MIN`.
        let den_ok = match self.insts[ci as usize].op {
            Op::Cmp(pred::EQ, V::Inst(ei), z) if self.int_value(z) == Some(0) => {
                matches!(
                    self.insts[ei as usize].op,
                    Op::Bin(Bin::And, a, b)
                        if (a == raw_bits && self.int_value(b) == Some(0x7F80_0000))
                            || (b == raw_bits && self.int_value(a) == Some(0x7F80_0000))
                )
            }
            Op::Cmp(pred::OLT, V::Inst(fi), min_v) => {
                self.float_const_bits(min_v) == Some(f32::MIN_POSITIVE.to_bits())
                    && matches!(
                        &self.insts[fi as usize].op,
                        Op::Call(fid, args)
                            if self.funcs[*fid as usize].name == "dx.op.unary.f32"
                                && args.len() == 2
                                && self.int_value(args[0]) == Some(6)
                                && args[1] == orig
                    )
            }
            _ => false,
        };
        den_ok.then_some(orig)
    }

    /// Sound finite interval analysis (`f64` outward-rounded bounds, guaranteeing non-NaN
    /// and exact containment of the IEEE-754 `f32` value) for `WINMAC_M5_NARROW16=5`.
    fn compute_finite_bounds(&self, reached: &[bool]) -> HashMap<V, (f64, f64)> {
        let mut fbounds: HashMap<V, (f64, f64)> = HashMap::new();
        let mut ibounds: HashMap<V, (f64, f64)> = HashMap::new();
        let get_f = |map: &HashMap<V, (f64, f64)>, v: V| -> Option<(f64, f64)> {
            if let Some(&b) = map.get(&v) {
                return Some(b);
            }
            let f = self.finite_f32_const(v)? as f64;
            Some((f, f))
        };
        let outward = |lo: f64, hi: f64| -> Option<(f64, f64)> {
            if !lo.is_finite() || !hi.is_finite() || lo.abs() > 1e30 || hi.abs() > 1e30 || lo > hi {
                return None;
            }
            let slack = lo.abs().max(hi.abs()) * 1e-6 + 1e-30;
            Some((lo - slack, hi + slack))
        };

        for _ in 0..8 {
            let mut changed = false;
            for (b, blk) in self.blocks.iter().enumerate() {
                if !reached[b] {
                    continue;
                }
                for &idx in &blk.body {
                    let v = V::Inst(idx);
                    let inst = &self.insts[idx as usize];
                    let ty = &self.types[inst.ty.0 as usize];
                    if *ty == TypeDef::Float {
                        if fbounds.contains_key(&v) {
                            continue;
                        }
                        let next_b: Option<(f64, f64)> = match &inst.op {
                            Op::Cast(Cast::Bitcast, src) => ibounds.get(src).copied(),
                            Op::Cast(Cast::UiToFp, src) => {
                                if let V::Inst(si) = *src {
                                    match self.insts[si as usize].op {
                                        Op::Bin(Bin::And, a, b_op) => {
                                            let mask = self.int_value(a).or_else(|| self.int_value(b_op));
                                            mask.filter(|m| (0..=65_535).contains(m)).map(|m| (0.0, m as f64))
                                        }
                                        Op::Cast(Cast::ZExt, inner) => match self.types[self.type_of(inner).0 as usize] {
                                            TypeDef::Int(1) => Some((0.0, 1.0)),
                                            TypeDef::Int(8) => Some((0.0, 255.0)),
                                            TypeDef::Int(16) => Some((0.0, 65_535.0)),
                                            _ => None,
                                        },
                                        _ => None,
                                    }
                                } else {
                                    None
                                }
                            }
                            Op::Call(fid, args) => {
                                let name = self.funcs[*fid as usize].name.as_str();
                                if name == "dx.op.unary.f32" && args.len() == 2 {
                                    match self.int_value(args[0]) {
                                        Some(7) => Some((0.0, 1.0)), // Saturate
                                        Some(6) => get_f(&fbounds, args[1]).map(|(a, b)| {
                                            let lo = if a <= 0.0 && b >= 0.0 { 0.0 } else { a.abs().min(b.abs()) };
                                            (lo, a.abs().max(b.abs()))
                                        }),
                                        _ => None,
                                    }
                                } else if name == "dx.op.binary.f32" && args.len() == 3 {
                                    match self.int_value(args[0]) {
                                        Some(35) => {
                                            // FMax
                                            if let (Some((a0, a1)), Some((b0, b1))) =
                                                (get_f(&fbounds, args[1]), get_f(&fbounds, args[2]))
                                            {
                                                Some((a0.max(b0), a1.max(b1)))
                                            } else {
                                                None
                                            }
                                        }
                                        Some(36) => {
                                            // FMin — also recognize clamped `FMin(FMax(x, c_lo), c_hi)`
                                            if let (Some((a0, a1)), Some((b0, b1))) =
                                                (get_f(&fbounds, args[1]), get_f(&fbounds, args[2]))
                                            {
                                                Some((a0.min(b0), a1.min(b1)))
                                            } else if let Some(c_hi) = self.finite_f32_const(args[2])
                                                && let Some((ma, mb)) = self.match_fbin(args[1], 35)
                                                && let Some(c_lo) = self.finite_f32_const(ma).or_else(|| self.finite_f32_const(mb))
                                                && c_lo <= c_hi
                                            {
                                                Some((c_lo as f64, c_hi as f64))
                                            } else if let Some(c_hi) = self.finite_f32_const(args[1])
                                                && let Some((ma, mb)) = self.match_fbin(args[2], 35)
                                                && let Some(c_lo) = self.finite_f32_const(ma).or_else(|| self.finite_f32_const(mb))
                                                && c_lo <= c_hi
                                            {
                                                Some((c_lo as f64, c_hi as f64))
                                            } else {
                                                None
                                            }
                                        }
                                        _ => None,
                                    }
                                } else if name == "dx.op.tertiary.f32"
                                    && args.len() == 4
                                    && self.int_value(args[0]) == Some(46)
                                {
                                    // FMad(a, b, c)
                                    if let (Some((a0, a1)), Some((b0, b1)), Some((c0, c1))) = (
                                        get_f(&fbounds, args[1]),
                                        get_f(&fbounds, args[2]),
                                        get_f(&fbounds, args[3]),
                                    ) {
                                        let p = [a0 * b0, a0 * b1, a1 * b0, a1 * b1];
                                        let plo = p.iter().copied().fold(f64::INFINITY, f64::min);
                                        let phi = p.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                                        outward(plo + c0, phi + c1)
                                    } else {
                                        None
                                    }
                                } else {
                                    None
                                }
                            }
                            Op::Bin(Bin::Add, a, b_op) => {
                                if let (Some((a0, a1)), Some((b0, b1))) =
                                    (get_f(&fbounds, *a), get_f(&fbounds, *b_op))
                                {
                                    outward(a0 + b0, a1 + b1)
                                } else {
                                    None
                                }
                            }
                            Op::Bin(Bin::Sub, a, b_op) => {
                                if self.float_const_bits(*a) == Some(0x8000_0000) {
                                    get_f(&fbounds, *b_op).map(|(b0, b1)| (-b1, -b0))
                                } else if let (Some((a0, a1)), Some((b0, b1))) =
                                    (get_f(&fbounds, *a), get_f(&fbounds, *b_op))
                                {
                                    outward(a0 - b1, a1 - b0)
                                } else {
                                    None
                                }
                            }
                            Op::Bin(Bin::Mul, a, b_op) => {
                                if let (Some((a0, a1)), Some((b0, b1))) =
                                    (get_f(&fbounds, *a), get_f(&fbounds, *b_op))
                                {
                                    let p = [a0 * b0, a0 * b1, a1 * b0, a1 * b1];
                                    let plo = p.iter().copied().fold(f64::INFINITY, f64::min);
                                    let phi = p.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                                    outward(plo, phi)
                                } else {
                                    None
                                }
                            }
                            Op::Select(_, t_v, f_v) => {
                                if let (Some((t0, t1)), Some((f0, f1))) =
                                    (get_f(&fbounds, *t_v), get_f(&fbounds, *f_v))
                                {
                                    Some((t0.min(f0), t1.max(f1)))
                                } else {
                                    None
                                }
                            }
                            _ => None,
                        };
                        let next_b = next_b.or_else(|| {
                            self.match_ftz_input(v)
                                .and_then(|orig| get_f(&fbounds, orig))
                                .map(|(a, b)| (a.min(0.0), b.max(0.0)))
                        });
                        if let Some(iv) = next_b {
                            fbounds.insert(v, iv);
                            changed = true;
                        }
                    } else if *ty == TypeDef::Int(32) && !ibounds.contains_key(&v) {
                        let next_b = match &inst.op {
                            Op::Cast(Cast::Bitcast, src) => get_f(&fbounds, *src),
                            Op::Select(_, t_v, f_v) => {
                                if let (Some((t0, t1)), Some((f0, f1))) =
                                    (ibounds.get(t_v).copied(), ibounds.get(f_v).copied())
                                {
                                    Some((t0.min(f0), t1.max(f1)))
                                } else {
                                    None
                                }
                            }
                            _ => None,
                        };
                        if let Some(iv) = next_b {
                            ibounds.insert(v, iv);
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        fbounds
    }

    /// Mode `5` (`WINMAC_M5_NARROW16=5`) exact 0-ULP post-pass:
    /// 1. Collapses `v_med3_f32(x, lo, hi)` (both 34-op signed-zero-wrapped and 7-op
    ///    post-`float_clean` forms) with finite non-zero ordered constants `lo < hi`
    ///    into exact 2-op `FMin(FMax(x, lo), hi)` (bit-identical over all `2^32` `f32`s).
    /// 2. Elides redundant `FMax(lo, v)` / `FMin(v, hi)` clamps whenever `v` is proven
    ///    finite and already inside `[lo, hi]` (strict on zero bounds to preserve `-0.0`).
    /// 3. Strips `ftz(x)` directly feeding `fptrunc float -> half` (or a single-use
    ///    `FMin(FMax(ftz(x), lo), hi)` feeding `fptrunc` with `lo < -1e-6 && hi > 1e-6`),
    ///    since `fptrunc` already flushes all `|x| < 2^-25` to signed zero.
    fn narrow16_v5_clamp_and_ftz_opt(&mut self) -> bool {
        let reached = self.reached();
        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut changed = false;

        // 1. Exact 0-ULP `v_med3_f32(x, lo, hi)` -> `FMin(FMax(x, lo), hi)` for finite non-zero lo < hi.
        let mut rewire_fmin_arg: Vec<(u32, V, V)> = Vec::new();
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in &blk.body {
                let Op::Select(V::Inst(ci), least_v, median_v) = self.insts[idx as usize].op else {
                    continue;
                };
                // Unwrap `uno_cond`: either `fcmp uno x, lo` or `or(fcmp uno x, lo, fcmp uno hi, hi)`.
                let (ux, ulo) = match self.insts[ci as usize].op {
                    Op::Cmp(pred::UNO, a, b_op) => (a, b_op),
                    Op::Bin(Bin::Or, V::Inst(ab_i), V::Inst(c_i)) => {
                        if let Op::Cmp(pred::UNO, a, b_op) = self.insts[ab_i as usize].op
                            && let Op::Cmp(pred::UNO, c1, c2) = self.insts[c_i as usize].op
                            && c1 == c2
                        {
                            (a, b_op)
                        } else {
                            continue;
                        }
                    }
                    _ => continue,
                };
                let (x, lo_v, lo_f) = if let Some(f) = self.finite_f32_const(ulo) {
                    (ux, ulo, f)
                } else if let Some(f) = self.finite_f32_const(ux) {
                    (ulo, ux, f)
                } else {
                    continue;
                };
                if lo_f == 0.0 {
                    continue;
                }
                let median_raw = self.peel_max_min_flushed(median_v);
                let Some((ma, mb)) = self.match_fbin(median_raw, 35) else {
                    continue;
                };
                // Identify `lo_node = FMin(x, lo)` and `t_node = FMin(hi_node, hi)`.
                let is_min_x_lo = |v: V| -> bool {
                    let raw = self.peel_max_min_flushed(v);
                    self.match_fbin(raw, 36)
                        .is_some_and(|(a, b_op)| (a == x && b_op == lo_v) || (a == lo_v && b_op == x))
                };
                let (lo_node, t_node) = if is_min_x_lo(ma) {
                    (ma, mb)
                } else if is_min_x_lo(mb) {
                    (mb, ma)
                } else {
                    continue;
                };
                let t_raw = self.peel_max_min_flushed(t_node);
                let Some((ta, tb)) = self.match_fbin(t_raw, 36) else {
                    continue;
                };
                let (hi_node, hi_v, hi_f) = if let Some(f) = self.finite_f32_const(tb) {
                    (ta, tb, f)
                } else if let Some(f) = self.finite_f32_const(ta) {
                    (tb, ta, f)
                } else {
                    continue;
                };
                if hi_f == 0.0 || !(lo_f < hi_f) {
                    continue;
                }
                let hi_raw = self.peel_max_min_flushed(hi_node);
                let hi_ok = self
                    .match_fbin(hi_raw, 35)
                    .is_some_and(|(a, b_op)| (a == x && b_op == lo_v) || (a == lo_v && b_op == x));
                if !hi_ok {
                    continue;
                }
                let least_raw = self.peel_max_min_flushed(least_v);
                let least_ok = self
                    .match_fbin(least_raw, 36)
                    .is_some_and(|(a, b_op)| (a == lo_node && b_op == hi_v) || (a == hi_v && b_op == lo_node));
                if !least_ok {
                    continue;
                }
                if let V::Inst(t_idx) = t_raw {
                    if hi_node != hi_raw {
                        rewire_fmin_arg.push((t_idx, hi_node, hi_raw));
                    }
                    repl[idx as usize] = Some(t_raw);
                    changed = true;
                }
            }
        }
        for (t_idx, old_v, new_v) in rewire_fmin_arg {
            map_operands(&mut self.insts[t_idx as usize].op, |v| {
                if v == old_v { new_v } else { v }
            });
        }
        if changed {
            self.apply_narrow16_repl(&reached, &repl);
            self.drop_dead();
        }

        // 2. Proven-bounded clamp elision (`FMax(lo, v)` / `FMin(v, hi)` -> `v`) + `fptrunc` FTZ strip.
        let reached = self.reached();
        let fbounds = self.compute_finite_bounds(&reached);
        let mut repl2: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut changed2 = false;

        // Count instruction uses for single-use checks on `FMin`/`FMax` feeding `fptrunc`.
        let mut uses = vec![0u32; self.insts.len()];
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in blk.phis.iter().chain(&blk.body) {
                for_each_operand(&self.insts[idx as usize].op, |v| {
                    if let V::Inst(u) = v {
                        uses[u as usize] = uses[u as usize].saturating_add(1);
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(u), _, _)) = blk.term {
                uses[u as usize] = uses[u as usize].saturating_add(1);
            }
        }

        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in &blk.body {
                let v = V::Inst(idx);
                if let Some((a, b_op)) = self.match_fbin(v, 35) {
                    // FMax(a, b)
                    if let Some(lo_f) = self.finite_f32_const(a)
                        && let Some(&(v0, _)) = fbounds.get(&b_op)
                        && (v0 > lo_f as f64 || (v0 == lo_f as f64 && lo_f != 0.0))
                    {
                        repl2[idx as usize] = Some(b_op);
                        changed2 = true;
                    } else if let Some(lo_f) = self.finite_f32_const(b_op)
                        && let Some(&(v0, _)) = fbounds.get(&a)
                        && (v0 > lo_f as f64 || (v0 == lo_f as f64 && lo_f != 0.0))
                    {
                        repl2[idx as usize] = Some(a);
                        changed2 = true;
                    }
                } else if let Some((a, b_op)) = self.match_fbin(v, 36) {
                    // FMin(a, b)
                    if let Some(hi_f) = self.finite_f32_const(a)
                        && let Some(&(_, v1)) = fbounds.get(&b_op)
                        && (v1 < hi_f as f64 || (v1 == hi_f as f64 && hi_f != 0.0))
                    {
                        repl2[idx as usize] = Some(b_op);
                        changed2 = true;
                    } else if let Some(hi_f) = self.finite_f32_const(b_op)
                        && let Some(&(_, v1)) = fbounds.get(&a)
                        && (v1 < hi_f as f64 || (v1 == hi_f as f64 && hi_f != 0.0))
                    {
                        repl2[idx as usize] = Some(a);
                        changed2 = true;
                    }
                }
            }
        }

        // Strip `ftz(x)` feeding `fptrunc` directly or through a single-use `FMin(FMax(ftz(x), lo), hi)`.
        let mut ftz_rewires: Vec<(u32, V, V)> = Vec::new();
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in &blk.body {
                let Op::Cast(Cast::FpTrunc, src) = self.insts[idx as usize].op else {
                    continue;
                };
                let src_res = resolve(&repl2, src);
                if let Some(orig) = self.match_ftz_input(src_res) {
                    ftz_rewires.push((idx, src_res, orig));
                } else if let V::Inst(min_i) = src_res
                    && uses[min_i as usize] == 1
                    && let Some((ma, mb)) = self.match_fbin(src_res, 36)
                {
                    let (inner_v, hi_f) = if let Some(f) = self.finite_f32_const(mb) {
                        (ma, f)
                    } else if let Some(f) = self.finite_f32_const(ma) {
                        (mb, f)
                    } else {
                        continue;
                    };
                    if hi_f <= 1e-6 {
                        continue;
                    }
                    let inner_res = resolve(&repl2, inner_v);
                    if let V::Inst(max_i) = inner_res
                        && uses[max_i as usize] == 1
                        && let Some((xa, xb)) = self.match_fbin(inner_res, 35)
                    {
                        let (ftz_v, lo_f) = if let Some(f) = self.finite_f32_const(xa) {
                            (xb, f)
                        } else if let Some(f) = self.finite_f32_const(xb) {
                            (xa, f)
                        } else {
                            continue;
                        };
                        let ftz_res = resolve(&repl2, ftz_v);
                        if lo_f < -1e-6
                            && let Some(orig) = self.match_ftz_input(ftz_res)
                        {
                            ftz_rewires.push((max_i, ftz_res, orig));
                        }
                    }
                }
            }
        }

        if changed2 {
            self.apply_narrow16_repl(&reached, &repl2);
        }
        let rewired_ftz = !ftz_rewires.is_empty();
        for (inst_idx, old_v, new_v) in ftz_rewires {
            map_operands(&mut self.insts[inst_idx as usize].op, |v| {
                if v == old_v { new_v } else { v }
            });
        }
        if changed2 || rewired_ftz {
            self.drop_dead();
        }
        changed || changed2 || rewired_ftz
    }

    fn apply_narrow16_repl(&mut self, reached: &[bool], repl: &[Option<V>]) {
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut self.insts[idx as usize].op, |v| resolve(repl, v));
            }
        }
        for (b, blk) in self.blocks.iter_mut().enumerate() {
            if !reached[b] {
                continue;
            }
            if let Some(Term::CondBr(c, _, _)) = &mut blk.term {
                *c = resolve(repl, *c);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::bitcode::Attr;

    fn emit_m5_narrow16(m: &mut Module, b: usize, f: V) -> (V, V) {
        let h = m.half();
        let i16t = m.int(16);
        let i32t = m.int(32);
        let rounded = m.cast(b, Cast::FpTrunc, f, h);
        let raw = m.cast(b, Cast::Bitcast, rounded, i16t);
        let native = m.cast(b, Cast::ZExt, raw, i32t);

        let bits = m.cast(b, Cast::Bitcast, f, i32t);
        let mag = m.i32(0x7FFF_FFFF);
        let abs = m.bin(b, Bin::And, bits, mag);
        let inf = m.i32(f32::INFINITY.to_bits());
        let special = m.cmp(b, pred::IUGT, abs, inf);
        let k13 = m.i32(13);
        let upper = m.bin(b, Bin::LShr, bits, k13);
        let k1ff = m.i32(0x01FF);
        let payload = m.bin(b, Bin::And, upper, k1ff);
        let k16 = m.i32(16);
        let high = m.bin(b, Bin::LShr, bits, k16);
        let k8000 = m.i32(0x8000);
        let sign = m.bin(b, Bin::And, high, k8000);
        let qnan = m.i32(0x7E00);
        let signed = m.bin(b, Bin::Or, sign, qnan);
        let quiet = m.bin(b, Bin::Or, signed, payload);
        let sel = m.select(b, special, quiet, native);
        (sel, native)
    }

    #[test]
    fn f16_non_nan_to_f32_bits_exact_edge_cases() {
        let cases: &[(u16, u32)] = &[
            (0x0000, 0.0f32.to_bits()),
            (0x8000, (-0.0f32).to_bits()),
            (0x0001, 2.0f32.powi(-24).to_bits()),
            (0x8001, (-2.0f32.powi(-24)).to_bits()),
            (0x03FF, (1023.0f32 / 1024.0 * 2.0f32.powi(-14)).to_bits()),
            (0x0400, 2.0f32.powi(-14).to_bits()),
            (0x3C00, 1.0f32.to_bits()),
            (0x4000, 2.0f32.to_bits()),
            (0xBC00, (-1.0f32).to_bits()),
            (0x7BFF, 65504.0f32.to_bits()),
            (0xFBFF, (-65504.0f32).to_bits()),
            (0x7C00, f32::INFINITY.to_bits()),
            (0xFC00, f32::NEG_INFINITY.to_bits()),
        ];
        for &(h, expected) in cases {
            assert_eq!(f16_non_nan_to_f32_bits(h), expected, "h=0x{h:04x}");
        }
    }

    #[test]
    fn narrow16_mode1_drops_provably_non_nan_med3_and_keeps_unknown() {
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
        let bin_ty = m.func_ty(f32t, vec![i32t, f32t, f32t]);
        let _ = m.ptr(bin_ty);
        let bin_fn = m.function("dx.op.binary.f32", bin_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![i32t, i32t, f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.rawBufferStore.i32", sink_ty, None, false);

        let c93 = m.i32(93);
        let c0 = m.i32(0);
        let raw_i = m.call(b0, tid_fn, vec![c93, c0]);
        let unknown_f = m.cast(b0, Cast::Bitcast, raw_i, f32t);

        // 1. Constant legacyF16ToF32(0x4000 = 2.0h) -> should fold to 2.0f32.
        let c131 = m.i32(131);
        let h2 = m.i32(0x4000);
        let f2 = m.call(b0, f16_fn, vec![c131, h2]);

        // 2. WinMac `max_min_flushed` (FMin with finite 65504.0 + signed-zero select)
        //    + VGPR bitcast float -> i32 -> float round-trip: provably non-NaN!
        let c36 = m.i32(36);
        let hi_f = m.f32(65504.0f32.to_bits());
        let fmin = m.call(b0, bin_fn, vec![c36, unknown_f, hi_f]);
        let ia = m.cast(b0, Cast::Bitcast, unknown_f, i32t);
        let ib = m.cast(b0, Cast::Bitcast, hi_f, i32t);
        let either = m.bin(b0, Bin::Or, ia, ib);
        let k7fff = m.i32(0x7FFF_FFFF);
        let mag = m.bin(b0, Bin::And, either, k7fff);
        let zeros = m.cmp(b0, pred::EQ, mag, c0);
        let sign_i = m.bin(b0, Bin::Or, ia, ib);
        let signed_z = m.cast(b0, Cast::Bitcast, sign_i, f32t);
        let clamped = m.select(b0, zeros, signed_z, fmin);
        let vgpr_i = m.cast(b0, Cast::Bitcast, clamped, i32t);
        let vgpr_f = m.cast(b0, Cast::Bitcast, vgpr_i, f32t);

        let (sel_clamped, native_clamped) = emit_m5_narrow16(&mut m, b0, vgpr_f);
        let kffff = m.i32(0xFFFF);
        let masked_clamped = m.bin(b0, Bin::And, sel_clamped, kffff);

        // 3. Unknown-input narrow16 -> MUST keep NaN fixup in mode 1!
        let (sel_unknown, _native_unknown) = emit_m5_narrow16(&mut m, b0, unknown_f);

        let _ = m.call(b0, sink_fn, vec![masked_clamped, sel_unknown, f2]);
        m.terminate(b0, Term::Ret);

        let V::Inst(sel_clamped_i) = sel_clamped else { unreachable!() };
        let V::Inst(sel_unknown_i) = sel_unknown else { unreachable!() };
        let V::Inst(masked_i) = masked_clamped else { unreachable!() };
        let V::Inst(f2_i) = f2 else { unreachable!() };

        assert!(m.narrow16_opt(1, false));
        // Provably non-NaN select, redundant mask, and f16 const call are gone!
        assert!(!m.blocks[0].body.contains(&sel_clamped_i));
        assert!(!m.blocks[0].body.contains(&masked_i));
        assert!(!m.blocks[0].body.contains(&f2_i));
        // Unknown-input NaN fixup select is strictly preserved in mode 1!
        assert!(m.blocks[0].body.contains(&sel_unknown_i));
        // Sink now directly consumes `native_clamped`, `sel_unknown`, and `2.0f32`!
        let &sink_idx = m.blocks[0].body.last().unwrap();
        let Op::Call(_, args) = &m.insts[sink_idx as usize].op else {
            panic!("expected sink call");
        };
        assert_eq!(args[0], native_clamped);
        assert_eq!(args[1], sel_unknown);
        assert_eq!(m.float_const_bits(args[2]), Some(2.0f32.to_bits()));
    }

    #[test]
    fn narrow16_mode2_drops_unknown_and_respects_giant_shader_spill_guard() {
        let make = |pad_insts: usize| {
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
            let sink_ty = m.func_ty(void, vec![i32t, i32t]);
            let _ = m.ptr(sink_ty);
            let sink_fn = m.function("dx.op.rawBufferStore.i32", sink_ty, None, false);
            let c93 = m.i32(93);
            let c0 = m.i32(0);
            let c1 = m.i32(1);
            let mut acc = m.call(b0, tid_fn, vec![c93, c0]);
            for _ in 0..pad_insts {
                acc = m.bin(b0, Bin::Add, acc, c1);
            }
            let f = m.cast(b0, Cast::Bitcast, acc, f32t);
            let (sel, native) = emit_m5_narrow16(&mut m, b0, f);
            let _ = m.call(b0, sink_fn, vec![sel, acc]);
            m.terminate(b0, Term::Ret);
            let V::Inst(sel_i) = sel else { unreachable!() };
            (m, sel_i, native)
        };

        // Small shader: mode 2 drops unknown-input NaN fixup!
        let (mut m_small, sel_i, _native) = make(10);
        assert!(m_small.narrow16_opt(2, false));
        assert!(!m_small.blocks[0].body.contains(&sel_i));

        // Giant shader (> 12_000 live insts, only 1 narrow16 site, 0 f16 ALU):
        // mode 2 & mode 4 (compute) cleanly skip it (protects spill-saturated shaders)!
        let (mut m_giant, sel_g, _) = make(SPILL_GUARD_MAX_INSTS + 64);
        assert!(!m_giant.narrow16_opt(2, false));
        assert!(!m_giant.narrow16_opt(4, false));
        assert!(m_giant.blocks[0].body.contains(&sel_g));

        // Mode 4 on Pixel stage (`pixel == true`) uncaps giant G-Buffer/lighting PS!
        let (mut m_giant_ps, sel_ps, _) = make(SPILL_GUARD_MAX_INSTS + 64);
        assert!(m_giant_ps.narrow16_opt(4, true));
        assert!(!m_giant_ps.blocks[0].body.contains(&sel_ps));

        // Mode 3 (force-all) overrides the spill guard for A/B experiments.
        assert!(m_giant.narrow16_opt(3, false));
        assert!(!m_giant.blocks[0].body.contains(&sel_g));
    }

    #[test]
    fn narrow16_matches_peeled_vgpr_bitcast_as_int() {
        // A case that shaders with spherical harmonics have:
        // `f = bitcast i32 %vgpr_i to float`, while `Lower::as_int(f)` peels
        // the bitcast and passes `%vgpr_i` directly into `and %vgpr_i, 0x7fff_ffff`.
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let i16t = m.int(16);
        let f32t = m.float();
        let half = m.half();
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
        let sink_ty = m.func_ty(void, vec![i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.rawBufferStore.i32", sink_ty, None, false);

        let c93 = m.i32(93);
        let c0 = m.i32(0);
        let raw_i = m.call(b0, tid_fn, vec![c93, c0]);
        let raw_f = m.cast(b0, Cast::Bitcast, raw_i, f32t);
        let c7 = m.i32(7);
        let sat = m.call(b0, un_fn, vec![c7, raw_f]); // Saturate: provably non-NaN
        let vgpr_i = m.cast(b0, Cast::Bitcast, sat, i32t);
        let vgpr_f = m.cast(b0, Cast::Bitcast, vgpr_i, f32t);

        let rounded = m.cast(b0, Cast::FpTrunc, vgpr_f, half);
        let raw = m.cast(b0, Cast::Bitcast, rounded, i16t);
        let native = m.cast(b0, Cast::ZExt, raw, i32t);

        // `bits` is peeled `vgpr_i` directly (not `bitcast vgpr_f to i32`).
        let mag = m.i32(0x7FFF_FFFF);
        let abs = m.bin(b0, Bin::And, vgpr_i, mag);
        let inf = m.i32(f32::INFINITY.to_bits());
        let special = m.cmp(b0, pred::IUGT, abs, inf);
        let qnan = m.i32(0x7E00);
        let sel = m.select(b0, special, qnan, native);
        let _ = m.call(b0, sink_fn, vec![sel]);
        m.terminate(b0, Term::Ret);

        let V::Inst(sel_i) = sel else { unreachable!() };
        assert!(m.narrow16_opt(1, false));
        assert!(!m.blocks[0].body.contains(&sel_i));
    }

    #[test]
    fn narrow16_mode5_uncaps_dense_pack_compute_and_protects_low_site_giant() {
        let build = |n_sites: usize, pad_insts: usize| -> (Module, Vec<u32>) {
            let mut m = Module::default();
            let b0 = m.new_block();
            let i32t = m.int(32);
            let f32t = m.float();
            let void = m.void();
            let tid_ty = m.func_ty(i32t, vec![i32t, i32t]);
            let _ = m.ptr(tid_ty);
            let tid_fn = m.function("dx.op.threadId.i32", tid_ty, Some(Attr::ReadNone), false);
            let sink_ty = m.func_ty(void, vec![i32t]);
            let _ = m.ptr(sink_ty);
            let sink_fn = m.function("dx.op.rawBufferStore.i32", sink_ty, None, false);

            let c93 = m.i32(93);
            let c0 = m.i32(0);
            let mut acc = m.call(b0, tid_fn, vec![c93, c0]);
            let c1 = m.i32(1);
            for _ in 0..pad_insts {
                acc = m.bin(b0, Bin::Add, acc, c1);
            }
            let mut sels = Vec::with_capacity(n_sites);
            for _ in 0..n_sites {
                let f = m.cast(b0, Cast::Bitcast, acc, f32t);
                let (sel, _) = emit_m5_narrow16(&mut m, b0, f);
                let V::Inst(si) = sel else { unreachable!() };
                sels.push(si);
                acc = m.bin(b0, Bin::Xor, acc, sel);
            }
            let _ = m.call(b0, sink_fn, vec![acc]);
            m.terminate(b0, Term::Ret);
            (m, sels)
        };

        // Dense-pack compute shader (`12_500+` live insts, 36 narrow16 sites, 0 f16 ALU):
        // skipped by mode 4, unlocked by mode 5!
        let (mut m4, sels4) = build(36, 12_100);
        assert!(!m4.narrow16_opt(4, false));
        assert!(sels4.iter().all(|s| m4.blocks[0].body.contains(s)));

        let (mut m5, sels5) = build(36, 12_100);
        assert!(m5.narrow16_opt(5, false));
        assert!(sels5.iter().all(|s| !m5.blocks[0].body.contains(s)));

        // Giant low-site shader (12_500+ live insts, 9 sites, 0 f16 ALU):
        // remains safely skipped in mode 5!
        let (mut m_giant, sels_g) = build(9, 12_400);
        assert!(!m_giant.narrow16_opt(5, false));
        assert!(sels_g.iter().all(|s| m_giant.blocks[0].body.contains(s)));
    }

    #[test]
    fn narrow16_mode5_collapses_med3_65504_and_elides_saturate_clamp_preserving_zero_bound() {
        let mut m = Module::default();
        let b0 = m.new_block();
        let i32t = m.int(32);
        let f32t = m.float();
        let void = m.void();
        let tid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function("dx.op.threadId.i32", tid_ty, Some(Attr::ReadNone), false);
        let un_ty = m.func_ty(f32t, vec![i32t, f32t]);
        let _ = m.ptr(un_ty);
        let un_fn = m.function("dx.op.unary.f32", un_ty, Some(Attr::ReadNone), false);
        let bin_ty = m.func_ty(f32t, vec![i32t, f32t, f32t]);
        let _ = m.ptr(bin_ty);
        let bin_fn = m.function("dx.op.binary.f32", bin_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.rawBufferStore.i32", sink_ty, None, false);

        let c93 = m.i32(93);
        let c0 = m.i32(0);
        let c7 = m.i32(7);
        let c35 = m.i32(35);
        let c36 = m.i32(36);
        let lo = m.f32((-65504.0f32).to_bits());
        let hi = m.f32(65504.0f32.to_bits());
        let z0 = m.f32(0.0f32.to_bits());

        let raw = m.call(b0, tid_fn, vec![c93, c0]);
        let x = m.cast(b0, Cast::Bitcast, raw, f32t);

        // 1. 7-op `v_med3_f32(x, -65504, +65504)` -> 2-op `FMin(FMax(x, -65504), +65504)`.
        let min1 = m.call(b0, bin_fn, vec![c36, x, lo]);
        let max1 = m.call(b0, bin_fn, vec![c35, x, lo]);
        let min2 = m.call(b0, bin_fn, vec![c36, max1, hi]);
        let max2 = m.call(b0, bin_fn, vec![c35, min1, min2]);
        let min3 = m.call(b0, bin_fn, vec![c36, min1, hi]);
        let uno = m.cmp(b0, pred::UNO, x, lo);
        let med = m.select(b0, uno, min3, max2);
        let (n_med, _) = emit_m5_narrow16(&mut m, b0, med);

        // 2. Proven-bounded `Saturate(x)` clamped to `[-65504, +65504]` -> both clamps elided!
        let sat = m.call(b0, un_fn, vec![c7, x]);
        let sat_lo = m.call(b0, bin_fn, vec![c35, lo, sat]);
        let sat_hi = m.call(b0, bin_fn, vec![c36, sat_lo, hi]);
        let (n_sat, _) = emit_m5_narrow16(&mut m, b0, sat_hi);

        // 3. Zero-bound `FMax(0.0, sat)` MUST stay intact to preserve `-0.0` semantics!
        let sat_z = m.call(b0, bin_fn, vec![c35, z0, sat]);
        let (n_z, _) = emit_m5_narrow16(&mut m, b0, sat_z);

        let a = m.bin(b0, Bin::Xor, n_med, n_sat);
        let b = m.bin(b0, Bin::Xor, a, n_z);
        let _ = m.call(b0, sink_fn, vec![b]);
        m.terminate(b0, Term::Ret);

        let V::Inst(med_i) = med else { unreachable!() };
        let V::Inst(min2_i) = min2 else { unreachable!() };
        let V::Inst(sat_lo_i) = sat_lo else { unreachable!() };
        let V::Inst(sat_hi_i) = sat_hi else { unreachable!() };
        let V::Inst(sat_z_i) = sat_z else { unreachable!() };

        assert!(m.narrow16_opt(5, false));
        assert!(!m.blocks[0].body.contains(&med_i), "med3 select must collapse");
        assert!(m.blocks[0].body.contains(&min2_i), "2-op FMin(FMax(x, -65504), +65504) must remain");
        assert!(!m.blocks[0].body.contains(&sat_lo_i), "redundant -65504 clamp on saturate must elide");
        assert!(!m.blocks[0].body.contains(&sat_hi_i), "redundant +65504 clamp on saturate must elide");
        assert!(m.blocks[0].body.contains(&sat_z_i), "zero-bound FMax(0.0, sat) must stay intact");
    }

    #[test]
    fn narrow16_mode5_ftz_strip_and_rejects_negative_mask_or_mismatched_olt() {
        let mut m = Module::default();
        let b0 = m.new_block();
        let i32t = m.int(32);
        let f32t = m.float();
        let void = m.void();
        let tid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function("dx.op.threadId.i32", tid_ty, Some(Attr::ReadNone), false);
        let un_ty = m.func_ty(f32t, vec![i32t, f32t]);
        let _ = m.ptr(un_ty);
        let un_fn = m.function("dx.op.unary.f32", un_ty, Some(Attr::ReadNone), false);
        let bin_ty = m.func_ty(f32t, vec![i32t, f32t, f32t]);
        let _ = m.ptr(bin_ty);
        let bin_fn = m.function("dx.op.binary.f32", bin_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.rawBufferStore.i32", sink_ty, None, false);

        let c93 = m.i32(93);
        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c6 = m.i32(6);
        let c35 = m.i32(35);
        let c36 = m.i32(36);
        let sign_mask = m.i32(0x8000_0000);
        let flt_min = m.f32(f32::MIN_POSITIVE.to_bits());
        let lo = m.f32((-65504.0f32).to_bits());
        let hi = m.f32(65504.0f32.to_bits());

        let tid0 = m.call(b0, tid_fn, vec![c93, c0]);
        let tid1 = m.call(b0, tid_fn, vec![c93, c1]);
        let x = m.cast(b0, Cast::Bitcast, tid0, f32t);
        let y = m.cast(b0, Cast::Bitcast, tid1, f32t);

        // 1. Valid `ftz(x)` (`OLT(FAbs(x), FLT_MIN)`) inside single-use `[-65504, +65504]` clamp -> stripped!
        let x_bits = m.cast(b0, Cast::Bitcast, x, i32t);
        let x_abs = m.call(b0, un_fn, vec![c6, x]);
        let x_den = m.cmp(b0, pred::OLT, x_abs, flt_min);
        let x_sign = m.bin(b0, Bin::And, x_bits, sign_mask);
        let x_ftz_i = m.select(b0, x_den, x_sign, x_bits);
        let x_ftz = m.cast(b0, Cast::Bitcast, x_ftz_i, f32t);
        let cl_lo = m.call(b0, bin_fn, vec![c35, lo, x_ftz]);
        let cl_hi = m.call(b0, bin_fn, vec![c36, cl_lo, hi]);
        let (n_ok, _) = emit_m5_narrow16(&mut m, b0, cl_hi);

        // 2. Mismatched `OLT(FAbs(y), FLT_MIN)` guarding `x_bits` -> MUST NOT strip!
        let y_abs = m.call(b0, un_fn, vec![c6, y]);
        let y_den = m.cmp(b0, pred::OLT, y_abs, flt_min);
        let bad_ftz_i = m.select(b0, y_den, x_sign, x_bits);
        let bad_ftz = m.cast(b0, Cast::Bitcast, bad_ftz_i, f32t);
        let (n_bad_ftz, _) = emit_m5_narrow16(&mut m, b0, bad_ftz);

        // 3. `UiToFp(And(tid0, 0x8000_0000))` has negative sign-extended i32 mask -> MUST NOT elide FMin!
        let neg_masked = m.bin(b0, Bin::And, tid0, sign_mask);
        let big_f = m.cast(b0, Cast::UiToFp, neg_masked, f32t);
        let big_cl = m.call(b0, bin_fn, vec![c36, big_f, hi]);
        let (n_big, _) = emit_m5_narrow16(&mut m, b0, big_cl);

        let r0 = m.bin(b0, Bin::Xor, n_ok, n_bad_ftz);
        let r1 = m.bin(b0, Bin::Xor, r0, n_big);
        let _ = m.call(b0, sink_fn, vec![r1]);
        m.terminate(b0, Term::Ret);

        let V::Inst(x_ftz_idx) = x_ftz else { unreachable!() };
        let V::Inst(bad_ftz_idx) = bad_ftz else { unreachable!() };
        let V::Inst(big_cl_idx) = big_cl else { unreachable!() };

        assert!(m.narrow16_opt(5, false));
        assert!(!m.blocks[0].body.contains(&x_ftz_idx), "valid ftz(x) under [-65504,+65504] fptrunc must strip");
        assert!(m.blocks[0].body.contains(&bad_ftz_idx), "mismatched OLT(FAbs(y)) must not strip");
        assert!(m.blocks[0].body.contains(&big_cl_idx), "sign-extended 0x8000_0000 UiToFp mask must not elide FMin");
    }
}
