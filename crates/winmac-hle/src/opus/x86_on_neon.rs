//! The x86 vector instructions this module's kernels are written in, on
//! NEON. Each gives the bits the instruction gives: the operations are the
//! IEEE ones, a fused step stays one step, and a value of eight lanes is two
//! of four. So a kernel written for AVX and FMA gives, natively, the samples
//! it gives under translation (tools/macos/kerne/pruefung compares them).
#![allow(non_camel_case_types)]
use core::arch::aarch64::*;

pub(crate) type __m128 = float32x4_t;

#[derive(Clone, Copy)]
pub(crate) struct __m256(float32x4_t, float32x4_t);

#[derive(Clone, Copy)]
pub(crate) struct __m256i(int32x4_t, int32x4_t);

#[inline(always)]
pub(crate) unsafe fn _mm_setzero_ps() -> __m128 {
    vdupq_n_f32(0.0)
}
#[inline(always)]
pub(crate) unsafe fn _mm_set1_ps(v: f32) -> __m128 {
    vdupq_n_f32(v)
}
#[inline(always)]
pub(crate) unsafe fn _mm_loadu_ps(p: *const f32) -> __m128 {
    vld1q_f32(p)
}
#[inline(always)]
pub(crate) unsafe fn _mm_storeu_ps(p: *mut f32, v: __m128) {
    vst1q_f32(p, v)
}
#[inline(always)]
pub(crate) unsafe fn _mm_add_ps(a: __m128, b: __m128) -> __m128 {
    vaddq_f32(a, b)
}
#[inline(always)]
pub(crate) unsafe fn _mm_mul_ps(a: __m128, b: __m128) -> __m128 {
    vmulq_f32(a, b)
}
/// `a * b + c`, rounded once.
#[inline(always)]
pub(crate) unsafe fn _mm_fmadd_ps(a: __m128, b: __m128, c: __m128) -> __m128 {
    vfmaq_f32(c, a, b)
}
/// The lowest lanes added, the others `a`'s.
#[inline(always)]
pub(crate) unsafe fn _mm_add_ss(a: __m128, b: __m128) -> __m128 {
    vsetq_lane_f32::<0>(vgetq_lane_f32::<0>(a) + vgetq_lane_f32::<0>(b), a)
}
#[inline(always)]
pub(crate) unsafe fn _mm_cvtss_f32(a: __m128) -> f32 {
    vgetq_lane_f32::<0>(a)
}
/// `b.2 b.3 a.2 a.3`.
#[inline(always)]
pub(crate) unsafe fn _mm_movehl_ps(a: __m128, b: __m128) -> __m128 {
    vreinterpretq_f32_f64(vzip2q_f64(vreinterpretq_f64_f32(b), vreinterpretq_f64_f32(a)))
}
/// Two lanes of `a`, then two of `b`, by the four pairs of bits of `which`.
/// `which` is a constant everywhere, so this comes down to a shuffle.
#[inline(always)]
pub(crate) unsafe fn _mm_shuffle_ps(a: __m128, b: __m128, which: i32) -> __m128 {
    let (a, b): ([f32; 4], [f32; 4]) = (core::mem::transmute(a), core::mem::transmute(b));
    let at = |n: i32| (which >> (2 * n) & 3) as usize;
    core::mem::transmute([a[at(0)], a[at(1)], b[at(2)], b[at(3)]])
}

#[inline(always)]
pub(crate) unsafe fn _mm256_setzero_ps() -> __m256 {
    __m256(vdupq_n_f32(0.0), vdupq_n_f32(0.0))
}
#[inline(always)]
pub(crate) unsafe fn _mm256_set1_ps(v: f32) -> __m256 {
    __m256(vdupq_n_f32(v), vdupq_n_f32(v))
}
#[inline(always)]
pub(crate) unsafe fn _mm256_loadu_ps(p: *const f32) -> __m256 {
    __m256(vld1q_f32(p), vld1q_f32(p.add(4)))
}
#[inline(always)]
pub(crate) unsafe fn _mm256_storeu_ps(p: *mut f32, v: __m256) {
    vst1q_f32(p, v.0);
    vst1q_f32(p.add(4), v.1);
}
#[inline(always)]
pub(crate) unsafe fn _mm256_add_ps(a: __m256, b: __m256) -> __m256 {
    __m256(vaddq_f32(a.0, b.0), vaddq_f32(a.1, b.1))
}
#[inline(always)]
pub(crate) unsafe fn _mm256_mul_ps(a: __m256, b: __m256) -> __m256 {
    __m256(vmulq_f32(a.0, b.0), vmulq_f32(a.1, b.1))
}
/// `a * b + c`, rounded once.
#[inline(always)]
pub(crate) unsafe fn _mm256_fmadd_ps(a: __m256, b: __m256, c: __m256) -> __m256 {
    __m256(vfmaq_f32(c.0, a.0, b.0), vfmaq_f32(c.1, a.1, b.1))
}
#[inline(always)]
pub(crate) unsafe fn _mm256_castps256_ps128(v: __m256) -> __m128 {
    v.0
}
#[inline(always)]
pub(crate) unsafe fn _mm256_extractf128_ps(v: __m256, half: i32) -> __m128 {
    if half & 1 == 0 { v.0 } else { v.1 }
}
#[inline(always)]
pub(crate) unsafe fn _mm256_loadu_si256(p: *const __m256i) -> __m256i {
    let p = p.cast::<i32>();
    __m256i(vld1q_s32(p), vld1q_s32(p.add(4)))
}
#[inline(always)]
pub(crate) unsafe fn _mm256_cvtepi32_ps(v: __m256i) -> __m256 {
    __m256(vcvtq_f32_s32(v.0), vcvtq_f32_s32(v.1))
}
