//! mac: `WINMAC_XMA_FAST=1` (off by default): the arithmetic of the XMA
//! decoder again, for the same samples bit for bit at a fraction of the
//! time. The build has no SSE4.1, so `f32::round` is a call a sample
//! (`roundf`, a fifth of the decoder thread in the game) and the inverse
//! transform ran its butterflies one stage and mostly one value at a time.
//!
//! Here every operation is the one [`super::imdct_half`], [`super::to_i16`]
//! and [`super::window_overlap`] do, on the same operands and with the same
//! rounding; only the order between values that do not depend on each other
//! is another, two (f64) or four (f32) are done at once, and two stages of
//! the transform run in one pass over the points. The one thing left out is
//! the first stage's multiplication by the rotation `1 + 0i`, which changes
//! no finite value but the sign of a zero, and no zero's sign reaches a
//! sample; coefficients that are not finite take the plain way ([`imdct_half`]).
//!
//! The lanes are SSE2 (part of x86-64, and what Rosetta runs best) or NEON.
#![allow(clippy::needless_range_loop)]

use super::{FRAME_SAMPLES, Rotations};

#[cfg(target_arch = "x86_64")]
mod lanes {
    use core::arch::x86_64::*;

    /// Two f64.
    #[derive(Clone, Copy)]
    pub(super) struct D2(__m128d);
    /// Four f32.
    #[derive(Clone, Copy)]
    pub(super) struct F4(__m128);

    impl D2 {
        #[inline(always)]
        pub(super) unsafe fn load(p: *const f64) -> D2 {
            // SAFETY: the caller's pointer has two values.
            unsafe { D2(_mm_loadu_pd(p)) }
        }
        #[inline(always)]
        pub(super) unsafe fn store(self, p: *mut f64) {
            // SAFETY: the caller's pointer has room for two values.
            unsafe { _mm_storeu_pd(p, self.0) }
        }
        /// Each lane to a place of its own.
        #[inline(always)]
        pub(super) unsafe fn scatter(self, a: *mut f64, b: *mut f64) {
            // SAFETY: the caller's pointers have room for a value each.
            unsafe {
                _mm_storel_pd(a, self.0);
                _mm_storeh_pd(b, self.0);
            }
        }
        #[inline(always)]
        pub(super) fn add(self, o: D2) -> D2 {
            // SAFETY: SSE2 is part of x86-64.
            unsafe { D2(_mm_add_pd(self.0, o.0)) }
        }
        #[inline(always)]
        pub(super) fn sub(self, o: D2) -> D2 {
            // SAFETY: as above.
            unsafe { D2(_mm_sub_pd(self.0, o.0)) }
        }
        #[inline(always)]
        pub(super) fn mul(self, o: D2) -> D2 {
            // SAFETY: as above.
            unsafe { D2(_mm_mul_pd(self.0, o.0)) }
        }
        /// `(a.0, b.0)` and `(a.1, b.1)`.
        #[inline(always)]
        pub(super) fn zip(a: D2, b: D2) -> (D2, D2) {
            // SAFETY: as above.
            unsafe { (D2(_mm_unpacklo_pd(a.0, b.0)), D2(_mm_unpackhi_pd(a.0, b.0))) }
        }
        /// Rounded to f32: the lanes of `a`, then those of `b`.
        #[inline(always)]
        pub(super) fn narrow(a: D2, b: D2) -> F4 {
            // SAFETY: as above.
            unsafe { F4(_mm_movelh_ps(_mm_cvtpd_ps(a.0), _mm_cvtpd_ps(b.0))) }
        }
    }

    impl F4 {
        #[inline(always)]
        pub(super) unsafe fn load(p: *const f32) -> F4 {
            // SAFETY: the caller's pointer has four values.
            unsafe { F4(_mm_loadu_ps(p)) }
        }
        #[inline(always)]
        pub(super) unsafe fn store(self, p: *mut f32) {
            // SAFETY: the caller's pointer has room for four values.
            unsafe { _mm_storeu_ps(p, self.0) }
        }
        #[inline(always)]
        pub(super) fn all(v: f32) -> F4 {
            // SAFETY: SSE2 is part of x86-64.
            unsafe { F4(_mm_set1_ps(v)) }
        }
        #[inline(always)]
        pub(super) fn add(self, o: F4) -> F4 {
            // SAFETY: as above.
            unsafe { F4(_mm_add_ps(self.0, o.0)) }
        }
        #[inline(always)]
        pub(super) fn sub(self, o: F4) -> F4 {
            // SAFETY: as above.
            unsafe { F4(_mm_sub_ps(self.0, o.0)) }
        }
        #[inline(always)]
        pub(super) fn mul(self, o: F4) -> F4 {
            // SAFETY: as above.
            unsafe { F4(_mm_mul_ps(self.0, o.0)) }
        }
        #[inline(always)]
        pub(super) fn neg(self) -> F4 {
            // SAFETY: as above.
            unsafe { F4(_mm_xor_ps(self.0, _mm_set1_ps(-0.0))) }
        }
        #[inline(always)]
        pub(super) fn reversed(self) -> F4 {
            // SAFETY: as above.
            unsafe { F4(_mm_shuffle_ps::<0b00_01_10_11>(self.0, self.0)) }
        }
        /// `a.0 b.0 a.1 b.1` and `a.2 b.2 a.3 b.3`.
        #[inline(always)]
        pub(super) fn zip(a: F4, b: F4) -> (F4, F4) {
            // SAFETY: as above.
            unsafe { (F4(_mm_unpacklo_ps(a.0, b.0)), F4(_mm_unpackhi_ps(a.0, b.0))) }
        }
        /// Lanes 0 and 2 as f64, and lanes 3 and 1.
        #[inline(always)]
        pub(super) fn even_and_odd_from_the_end(self) -> (D2, D2) {
            // SAFETY: as above.
            unsafe {
                (
                    D2(_mm_cvtps_pd(_mm_shuffle_ps::<0b00_00_10_00>(self.0, self.0))),
                    D2(_mm_cvtps_pd(_mm_shuffle_ps::<0b00_00_01_11>(self.0, self.0))),
                )
            }
        }
    }

    /// [`super::super::to_i16`] of eight values: scaled to 16 bits, rounded
    /// half away from zero, clamped, and 0 for what is not a number.
    ///
    /// The clamp comes first: its bounds are whole numbers, so rounding
    /// before or after it gives the same. Then the value less its whole
    /// part is exact, and says by itself whether to go one further.
    #[inline(always)]
    pub(super) unsafe fn samples(p: *const f32) -> __m128i {
        // SAFETY: the caller's pointer has eight values; SSE2 is part of x86-64.
        unsafe {
            let four = |v: __m128| {
                let v = _mm_mul_ps(v, _mm_set1_ps(32768.0));
                let v = _mm_and_ps(v, _mm_cmpord_ps(v, v));
                let v = _mm_min_ps(_mm_max_ps(v, _mm_set1_ps(-32768.0)), _mm_set1_ps(32767.0));
                let whole = _mm_cvttps_epi32(v);
                let rest = _mm_sub_ps(v, _mm_cvtepi32_ps(whole));
                let up = _mm_castps_si128(_mm_cmpge_ps(rest, _mm_set1_ps(0.5)));
                let down = _mm_castps_si128(_mm_cmple_ps(rest, _mm_set1_ps(-0.5)));
                _mm_add_epi32(_mm_sub_epi32(whole, up), down)
            };
            _mm_packs_epi32(four(_mm_loadu_ps(p)), four(_mm_loadu_ps(p.add(4))))
        }
    }

    #[inline(always)]
    pub(super) unsafe fn put(v: __m128i, to: *mut i16) {
        // SAFETY: the caller's pointer has room for eight values.
        unsafe { _mm_storeu_si128(to.cast(), v) }
    }

    /// `l` and `r` value by value.
    #[inline(always)]
    pub(super) unsafe fn put_pairs(l: __m128i, r: __m128i, to: *mut i16) {
        // SAFETY: the caller's pointer has room for sixteen values.
        unsafe {
            _mm_storeu_si128(to.cast(), _mm_unpacklo_epi16(l, r));
            _mm_storeu_si128(to.add(8).cast(), _mm_unpackhi_epi16(l, r));
        }
    }
}

#[cfg(any(target_arch = "aarch64", target_arch = "arm64ec"))]
mod lanes {
    use core::arch::aarch64::*;

    /// Two f64.
    #[derive(Clone, Copy)]
    pub(super) struct D2(float64x2_t);
    /// Four f32.
    #[derive(Clone, Copy)]
    pub(super) struct F4(float32x4_t);

    // SAFETY (all of it): NEON is part of AArch64, and the pointers have the
    // lanes their callers say. No fused multiply-add anywhere: it rounds
    // once where the plain decoder rounds twice.
    impl D2 {
        #[inline(always)]
        pub(super) unsafe fn load(p: *const f64) -> D2 {
            unsafe { D2(vld1q_f64(p)) }
        }
        #[inline(always)]
        pub(super) unsafe fn store(self, p: *mut f64) {
            unsafe { vst1q_f64(p, self.0) }
        }
        #[inline(always)]
        pub(super) unsafe fn scatter(self, a: *mut f64, b: *mut f64) {
            unsafe {
                vst1q_lane_f64::<0>(a, self.0);
                vst1q_lane_f64::<1>(b, self.0);
            }
        }
        #[inline(always)]
        pub(super) fn add(self, o: D2) -> D2 {
            unsafe { D2(vaddq_f64(self.0, o.0)) }
        }
        #[inline(always)]
        pub(super) fn sub(self, o: D2) -> D2 {
            unsafe { D2(vsubq_f64(self.0, o.0)) }
        }
        #[inline(always)]
        pub(super) fn mul(self, o: D2) -> D2 {
            unsafe { D2(vmulq_f64(self.0, o.0)) }
        }
        #[inline(always)]
        pub(super) fn zip(a: D2, b: D2) -> (D2, D2) {
            unsafe { (D2(vzip1q_f64(a.0, b.0)), D2(vzip2q_f64(a.0, b.0))) }
        }
        #[inline(always)]
        pub(super) fn narrow(a: D2, b: D2) -> F4 {
            unsafe { F4(vcombine_f32(vcvt_f32_f64(a.0), vcvt_f32_f64(b.0))) }
        }
    }

    impl F4 {
        #[inline(always)]
        pub(super) unsafe fn load(p: *const f32) -> F4 {
            unsafe { F4(vld1q_f32(p)) }
        }
        #[inline(always)]
        pub(super) unsafe fn store(self, p: *mut f32) {
            unsafe { vst1q_f32(p, self.0) }
        }
        #[inline(always)]
        pub(super) fn all(v: f32) -> F4 {
            unsafe { F4(vdupq_n_f32(v)) }
        }
        #[inline(always)]
        pub(super) fn add(self, o: F4) -> F4 {
            unsafe { F4(vaddq_f32(self.0, o.0)) }
        }
        #[inline(always)]
        pub(super) fn sub(self, o: F4) -> F4 {
            unsafe { F4(vsubq_f32(self.0, o.0)) }
        }
        #[inline(always)]
        pub(super) fn mul(self, o: F4) -> F4 {
            unsafe { F4(vmulq_f32(self.0, o.0)) }
        }
        #[inline(always)]
        pub(super) fn neg(self) -> F4 {
            unsafe { F4(vnegq_f32(self.0)) }
        }
        #[inline(always)]
        pub(super) fn reversed(self) -> F4 {
            unsafe {
                let v = vrev64q_f32(self.0);
                F4(vextq_f32::<2>(v, v))
            }
        }
        #[inline(always)]
        pub(super) fn zip(a: F4, b: F4) -> (F4, F4) {
            unsafe { (F4(vzip1q_f32(a.0, b.0)), F4(vzip2q_f32(a.0, b.0))) }
        }
        #[inline(always)]
        pub(super) fn even_and_odd_from_the_end(self) -> (D2, D2) {
            unsafe {
                let even = vget_low_f32(vuzp1q_f32(self.0, self.0));
                let odd = vrev64_f32(vget_low_f32(vuzp2q_f32(self.0, self.0)));
                (D2(vcvt_f64_f32(even)), D2(vcvt_f64_f32(odd)))
            }
        }
    }

    #[inline(always)]
    pub(super) unsafe fn samples(p: *const f32) -> int16x8_t {
        unsafe {
            // `fcvtas` rounds half away from zero, gives 0 for what is not a
            // number and stops at the ends of i32; the narrowing at those of i16.
            let four = |v: float32x4_t| vcvtaq_s32_f32(vmulq_f32(v, vdupq_n_f32(32768.0)));
            vcombine_s16(vqmovn_s32(four(vld1q_f32(p))), vqmovn_s32(four(vld1q_f32(p.add(4)))))
        }
    }

    #[inline(always)]
    pub(super) unsafe fn put(v: int16x8_t, to: *mut i16) {
        unsafe { vst1q_s16(to, v) }
    }

    #[inline(always)]
    pub(super) unsafe fn put_pairs(l: int16x8_t, r: int16x8_t, to: *mut i16) {
        unsafe { vst2q_s16(to, int16x8x2_t(l, r)) }
    }
}

use lanes::{D2, F4};

/// The build may be for a machine without these lanes: then there is no fast way.
pub(super) const HERE: bool =
    cfg!(any(target_arch = "x86_64", target_arch = "aarch64", target_arch = "arm64ec"));

/// The exponents [`QUANTS`] has: beyond them every `pow` says 0 or infinity.
const QUANT_FIRST: i32 = -1100;
pub(super) const QUANT_COUNT: usize = 2200;
pub(super) static QUANTS: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();

#[inline(never)]
fn quant_worked_out(exp: i32) -> f32 {
    10f32.powf(exp as f32 / 20.0)
}

pub(super) fn quants() -> &'static [f32] {
    QUANTS.get_or_init(|| {
        (QUANT_FIRST..).take(QUANT_COUNT).map(|e| quant_worked_out(std::hint::black_box(e))).collect()
    })
}

/// `10^(exp / 20)` as [`super::Decoder::subframe`] works it out for each
/// scale factor band, from a table filled once by the same expression.
pub(super) fn quant(exp: i32) -> f32 {
    match quants().get(exp.wrapping_sub(QUANT_FIRST) as usize) {
        Some(&q) => q,
        None => quant_worked_out(exp),
    }
}

/// Appends the first `FRAME_SAMPLES` values of each of `channels` as 16-bit
/// samples, channel after channel.
pub(super) fn append(channels: &[&[f32]], count: usize, out: &mut Vec<i16>) {
    let start = out.len();
    let each = channels.len();
    if !count.is_multiple_of(8) || !(1..=2).contains(&each) {
        for i in 0..count {
            for c in channels {
                out.push(super::to_i16(c[i]));
            }
        }
        return;
    }
    out.reserve(count * each);
    let to = out.spare_capacity_mut().as_mut_ptr().cast::<i16>();
    let first = &channels[0][..count];
    // SAFETY: every eight values read are inside slices of `count`, and the
    // `count * each` values written are inside the capacity reserved, all of
    // them written before the length says so.
    unsafe {
        match channels.get(1) {
            Some(second) => {
                let second = &second[..count];
                for i in (0..count).step_by(8) {
                    lanes::put_pairs(
                        lanes::samples(first.as_ptr().add(i)),
                        lanes::samples(second.as_ptr().add(i)),
                        to.add(2 * i),
                    );
                }
            }
            None => {
                for i in (0..count).step_by(8) {
                    lanes::put(lanes::samples(first.as_ptr().add(i)), to.add(i));
                }
            }
        }
        out.set_len(start + count * each);
    }
}

/// [`super::window_overlap`].
pub(super) fn window_overlap(block: &mut [f32], window: &[f32]) {
    let n = block.len();
    if n % 8 != 0 || window.len() < n {
        return super::window_overlap(block, window);
    }
    let half = n / 2;
    let (b, w) = (block.as_mut_ptr(), window.as_ptr());
    let mut k = 0;
    while k < half {
        // SAFETY: `k + 4 <= half`, so the four values from `k` and the four
        // that end at `n - k` are apart and inside both slices.
        unsafe {
            let end = n - 4 - k;
            let (s0, s1) = (F4::load(b.add(k)), F4::load(b.add(end)).reversed());
            let (wi, wj) = (F4::load(w.add(k)), F4::load(w.add(end)).reversed());
            s0.mul(wj).sub(s1.mul(wi)).store(b.add(k));
            s0.mul(wi).add(s1.mul(wj)).reversed().store(b.add(end));
        }
        k += 4;
    }
}

/// `a + w b` and `a - w b`.
#[inline(always)]
fn butterfly(ar: D2, ai: D2, br: D2, bi: D2, wr: D2, wi: D2) -> (D2, D2, D2, D2) {
    let tr = br.mul(wr).sub(bi.mul(wi));
    let ti = br.mul(wi).add(bi.mul(wr));
    (ar.add(tr), ai.add(ti), ar.sub(tr), ai.sub(ti))
}

/// Room for one transform's points, not filled in before use.
pub(super) struct Points {
    re: [std::mem::MaybeUninit<f64>; FRAME_SAMPLES / 2],
    im: [std::mem::MaybeUninit<f64>; FRAME_SAMPLES / 2],
}

impl Points {
    #[inline(always)]
    fn new() -> Points {
        Points {
            re: [std::mem::MaybeUninit::uninit(); FRAME_SAMPLES / 2],
            im: [std::mem::MaybeUninit::uninit(); FRAME_SAMPLES / 2],
        }
    }
}

/// Whether every value is finite.
fn finite(values: &[f32]) -> bool {
    // A value times zero is zero unless it is infinite or no number.
    let (fours, rest) = values.as_chunks::<4>();
    let mut sum = F4::all(0.0);
    for four in fours {
        // SAFETY: four values.
        sum = sum.add(unsafe { F4::load(four.as_ptr()) }.mul(F4::all(0.0)));
    }
    let mut lanes = [0f32; 4];
    // SAFETY: room for four values.
    unsafe { sum.store(lanes.as_mut_ptr()) };
    lanes.iter().chain(rest).all(|v| v.is_finite())
}

/// [`super::imdct_half`] of 128, 256 or 512 coefficients.
pub(super) fn imdct_half(input: &[f32], out: &mut [f32], scale: f32) {
    let n = input.len();
    let rotations = match n {
        128 => &super::rotations()[0],
        256 => &super::rotations()[1],
        512 => &super::rotations()[2],
        _ => return super::imdct_half(input, out, scale),
    };
    if !HERE || out.len() < n || !finite(input) {
        return super::imdct_half(input, out, scale);
    }
    // SAFETY: the tables are those of `n`, checked again by `transform`.
    unsafe { transform(rotations, input, &mut out[..n], scale) }
}

/// The transform.
///
/// # Safety
/// `rotations` is that of `input.len()`, a power of two from 16 to
/// `FRAME_SAMPLES`, and `out` is as long.
unsafe fn transform(r: &Rotations, input: &[f32], out: &mut [f32], scale: f32) {
    let n = input.len();
    let m = n / 2;
    assert!(
        n.is_power_of_two()
            && (16..=FRAME_SAMPLES).contains(&n)
            && out.len() == n
            && r.pre_re.len() == m
            && r.pre_im.len() == m
            && r.post_re.len() == m
            && r.post_im.len() == m
            && r.reversed.len() == m
            && r.twiddle_re.len() == m - 1
            && r.twiddle_im.len() == m - 1
    );
    let mut points = Points::new();
    let (re, im) = (points.re.as_mut_ptr().cast::<f64>(), points.im.as_mut_ptr().cast::<f64>());
    // SAFETY: every index below is under `m` (points, rotations), or under
    // `n` (coefficients, output); `reversed` is a permutation of `0..m`, so
    // the first loop writes every point before any is read.
    unsafe {
        let x = input.as_ptr();
        let mut k = 0;
        while k < m {
            // Coefficients 2k and 2k+2, and n-1-2k and n-3-2k.
            let (a, _) = F4::load(x.add(2 * k)).even_and_odd_from_the_end();
            let (_, b) = F4::load(x.add(n - 4 - 2 * k)).even_and_odd_from_the_end();
            let (c, s) = (D2::load(r.pre_re.as_ptr().add(k)), D2::load(r.pre_im.as_ptr().add(k)));
            let (to, next) = (*r.reversed.get_unchecked(k) as usize, *r.reversed.get_unchecked(k + 1) as usize);
            debug_assert!(to < m && next < m);
            a.mul(c).sub(b.mul(s)).scatter(re.add(to), re.add(next));
            a.mul(s).add(b.mul(c)).scatter(im.add(to), im.add(next));
            k += 2;
        }
        let (tr, ti) = (r.twiddle_re.as_ptr(), r.twiddle_im.as_ptr());
        // Stages of 2 and 4 points: the rotation 1, then 1 and `w`.
        let (w_re, w_im) = (D2::load(tr.add(1)), D2::load(ti.add(1)));
        let mut k = 0;
        while k < m {
            let (r01, r23) = (D2::load(re.add(k)), D2::load(re.add(k + 2)));
            let (i01, i23) = (D2::load(im.add(k)), D2::load(im.add(k + 2)));
            // Points 0 and 2, and 1 and 3, side by side.
            let ((r02, r13), (i02, i13)) = (D2::zip(r01, r23), D2::zip(i01, i23));
            // Sums are points 0 and 2 of the next stage, differences 1 and 3.
            let ((ar, br), (ai, bi)) =
                (D2::zip(r02.add(r13), r02.sub(r13)), D2::zip(i02.add(i13), i02.sub(i13)));
            let (pr, pi, qr, qi) = butterfly(ar, ai, br, bi, w_re, w_im);
            pr.store(re.add(k));
            pi.store(im.add(k));
            qr.store(re.add(k + 2));
            qi.store(im.add(k + 2));
            k += 4;
        }
        // Two stages in a pass, of `len` and `2 len` points.
        let mut len = 8;
        while 2 * len <= m {
            let half = len / 2;
            let (w1r, w1i) = (tr.add(half - 1), ti.add(half - 1));
            let (w2r, w2i) = (tr.add(len - 1), ti.add(len - 1));
            let mut block = 0;
            while block < m {
                let mut k = 0;
                while k < half {
                    let at = [block + k, block + k + half, block + k + len, block + k + len + half];
                    let (wr, wi) = (D2::load(w1r.add(k)), D2::load(w1i.add(k)));
                    let (ar, ai, br, bi) = butterfly(
                        D2::load(re.add(at[0])),
                        D2::load(im.add(at[0])),
                        D2::load(re.add(at[1])),
                        D2::load(im.add(at[1])),
                        wr,
                        wi,
                    );
                    let (cr, ci, dr, di) = butterfly(
                        D2::load(re.add(at[2])),
                        D2::load(im.add(at[2])),
                        D2::load(re.add(at[3])),
                        D2::load(im.add(at[3])),
                        wr,
                        wi,
                    );
                    let (pr, pi, qr, qi) = butterfly(ar, ai, cr, ci, D2::load(w2r.add(k)), D2::load(w2i.add(k)));
                    pr.store(re.add(at[0]));
                    pi.store(im.add(at[0]));
                    qr.store(re.add(at[2]));
                    qi.store(im.add(at[2]));
                    let (pr, pi, qr, qi) =
                        butterfly(br, bi, dr, di, D2::load(w2r.add(k + half)), D2::load(w2i.add(k + half)));
                    pr.store(re.add(at[1]));
                    pi.store(im.add(at[1]));
                    qr.store(re.add(at[3]));
                    qi.store(im.add(at[3]));
                    k += 2;
                }
                block += 2 * len;
            }
            len *= 4;
        }
        // The last stage alone where their number is odd.
        if len <= m {
            let half = len / 2;
            let (wr, wi) = (tr.add(half - 1), ti.add(half - 1));
            let mut block = 0;
            while block < m {
                let mut k = 0;
                while k < half {
                    let (a, b) = (block + k, block + k + half);
                    let (pr, pi, qr, qi) = butterfly(
                        D2::load(re.add(a)),
                        D2::load(im.add(a)),
                        D2::load(re.add(b)),
                        D2::load(im.add(b)),
                        D2::load(wr.add(k)),
                        D2::load(wi.add(k)),
                    );
                    pr.store(re.add(a));
                    pi.store(im.add(a));
                    qr.store(re.add(b));
                    qi.store(im.add(b));
                    k += 2;
                }
                block += len;
            }
        }
        // Post-rotation, the points from both ends: outputs 2k are points
        // from the front, outputs 2k+1 points from the back.
        let (c, s) = (r.post_re.as_ptr(), r.post_im.as_ptr());
        let rotated = |k: usize| {
            let (re, im) = (D2::load(re.add(k)), D2::load(im.add(k)));
            let (c, s) = (D2::load(c.add(k)), D2::load(s.add(k)));
            (re.mul(c).sub(im.mul(s)), re.mul(s).add(im.mul(c)))
        };
        let scale = F4::all(scale);
        let y = out.as_mut_ptr();
        let mut k = 0;
        while k < m / 2 {
            let ((r0, i0), (r1, i1)) = (rotated(k), rotated(k + 2));
            let ((r2, i2), (r3, i3)) = (rotated(m - 4 - k), rotated(m - 2 - k));
            let (front_re, front_im) = (D2::narrow(r0, r1).mul(scale), D2::narrow(i0, i1).neg().mul(scale));
            let (back_re, back_im) = (D2::narrow(r2, r3).mul(scale), D2::narrow(i2, i3).neg().mul(scale));
            let (a, b) = F4::zip(front_im, back_re.reversed());
            a.store(y.add(2 * k));
            b.store(y.add(2 * k + 4));
            let (a, b) = F4::zip(back_im, front_re.reversed());
            a.store(y.add(n - 8 - 2 * k));
            b.store(y.add(n - 4 - 2 * k));
            k += 4;
        }
    }
}

/// The rest of [`super::read_frame`]'s whole bytes: appends the `left` bytes
/// from bit `pos` on as far as they lie in this packet, and gives how many.
/// 0 where the plain way is needed: at a packet's edge and the data's end.
pub(super) fn bytes_in_packet(data: &[u8], pos: usize, left: usize, out: &mut Vec<u8>) -> usize {
    let in_packet = pos % super::PACKET_BITS;
    if in_packet == 0 {
        return 0;
    }
    let (at, shift) = (pos / 8, pos % 8);
    let count = left.min((super::PACKET_BITS - in_packet) / 8);
    let Some(from) = data.get(at..at + count + usize::from(shift != 0)) else {
        return 0;
    };
    if shift == 0 {
        out.extend_from_slice(from);
        return count;
    }
    let mut i = 0;
    while let Some(nine) = from.get(i..i + 9) {
        let eight = u64::from_be_bytes([nine[0], nine[1], nine[2], nine[3], nine[4], nine[5], nine[6], nine[7]]);
        out.extend_from_slice(&(eight << shift | u64::from(nine[8] >> (8 - shift))).to_be_bytes());
        i += 8;
    }
    for i in i..count {
        out.push(from[i] << shift | from[i + 1] >> (8 - shift));
    }
    count
}
