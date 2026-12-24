//! Four f32 at a time: SSE2, which every x86-64 has and Rosetta runs best, or
//! NEON. Every operation is the IEEE one on each lane, so a loop over lanes
//! gives the bits of the loop over values it stands for.
pub(crate) use arch::F4;

#[cfg(target_arch = "x86_64")]
mod arch {
    use core::arch::x86_64::*;

    #[derive(Clone, Copy)]
    pub(crate) struct F4(pub(crate) __m128);

    // SAFETY, for every block below: SSE2 is part of x86-64, and where a
    // pointer comes in, the caller has four values behind it.
    impl F4 {
        #[inline(always)]
        pub(crate) unsafe fn load(p: *const f32) -> F4 {
            unsafe { F4(_mm_loadu_ps(p)) }
        }
        #[inline(always)]
        pub(crate) unsafe fn store(self, p: *mut f32) {
            unsafe { _mm_storeu_ps(p, self.0) }
        }
        /// `p[0]`, `p[step]`, `p[2 * step]`, `p[3 * step]`.
        #[inline(always)]
        pub(crate) unsafe fn gather(p: *const f32, step: usize) -> F4 {
            unsafe {
                let a = _mm_unpacklo_ps(_mm_load_ss(p), _mm_load_ss(p.add(step)));
                let b = _mm_unpacklo_ps(_mm_load_ss(p.add(2 * step)), _mm_load_ss(p.add(3 * step)));
                F4(_mm_movelh_ps(a, b))
            }
        }
        #[inline(always)]
        pub(crate) fn all(v: f32) -> F4 {
            unsafe { F4(_mm_set1_ps(v)) }
        }
        #[inline(always)]
        pub(crate) fn of(v: [f32; 4]) -> F4 {
            unsafe { F4(_mm_loadu_ps(v.as_ptr())) }
        }
        /// `v 0 0 0`.
        #[inline(always)]
        pub(crate) fn one(v: f32) -> F4 {
            unsafe { F4(_mm_set_ss(v)) }
        }
        #[inline(always)]
        pub(crate) fn first(self) -> f32 {
            unsafe { _mm_cvtss_f32(self.0) }
        }
        #[inline(always)]
        pub(crate) fn store_half(self, to: &mut [f32; 2]) {
            unsafe { _mm_storel_epi64(to.as_mut_ptr().cast(), _mm_castps_si128(self.0)) }
        }
        #[inline(always)]
        pub(crate) fn add(self, o: F4) -> F4 {
            unsafe { F4(_mm_add_ps(self.0, o.0)) }
        }
        #[inline(always)]
        pub(crate) fn sub(self, o: F4) -> F4 {
            unsafe { F4(_mm_sub_ps(self.0, o.0)) }
        }
        #[inline(always)]
        pub(crate) fn mul(self, o: F4) -> F4 {
            unsafe { F4(_mm_mul_ps(self.0, o.0)) }
        }
        #[inline(always)]
        pub(crate) fn neg(self) -> F4 {
            unsafe { F4(_mm_xor_ps(self.0, _mm_set1_ps(-0.0))) }
        }
        #[inline(always)]
        pub(crate) fn reversed(self) -> F4 {
            unsafe { F4(_mm_shuffle_ps::<0b00_01_10_11>(self.0, self.0)) }
        }
        /// `a.0 a.2 b.0 b.2` and `a.1 a.3 b.1 b.3`.
        #[inline(always)]
        pub(crate) fn unzip(a: F4, b: F4) -> (F4, F4) {
            unsafe {
                (
                    F4(_mm_shuffle_ps::<0b10_00_10_00>(a.0, b.0)),
                    F4(_mm_shuffle_ps::<0b11_01_11_01>(a.0, b.0)),
                )
            }
        }
        /// `a.0 b.0 a.1 b.1` and `a.2 b.2 a.3 b.3`.
        #[inline(always)]
        pub(crate) fn zip(a: F4, b: F4) -> (F4, F4) {
            unsafe { (F4(_mm_unpacklo_ps(a.0, b.0)), F4(_mm_unpackhi_ps(a.0, b.0))) }
        }
        /// `a.0 a.1 b.0 b.1` and `a.2 a.3 b.2 b.3`.
        #[inline(always)]
        pub(crate) fn halves(a: F4, b: F4) -> (F4, F4) {
            unsafe { (F4(_mm_movelh_ps(a.0, b.0)), F4(_mm_movehl_ps(b.0, a.0))) }
        }
        /// `a.0 a.1 b.2 b.3`.
        #[inline(always)]
        pub(crate) fn first_and_last(a: F4, b: F4) -> F4 {
            unsafe { F4(_mm_shuffle_ps::<0b11_10_01_00>(a.0, b.0)) }
        }
        /// `a.0 b.1 a.2 b.3`.
        #[inline(always)]
        pub(crate) fn even_odd(a: F4, b: F4) -> F4 {
            unsafe {
                let odd = _mm_castsi128_ps(_mm_set_epi32(-1, 0, -1, 0));
                F4(_mm_or_ps(_mm_andnot_ps(odd, a.0), _mm_and_ps(odd, b.0)))
            }
        }
    }
}

#[cfg(any(target_arch = "aarch64", target_arch = "arm64ec"))]
mod arch {
    use core::arch::aarch64::*;

    #[derive(Clone, Copy)]
    pub(crate) struct F4(pub(crate) float32x4_t);

    // SAFETY, for every block below: NEON is part of ARM64, and where a
    // pointer comes in, the caller has four values behind it.
    impl F4 {
        #[inline(always)]
        pub(crate) unsafe fn load(p: *const f32) -> F4 {
            unsafe { F4(vld1q_f32(p)) }
        }
        #[inline(always)]
        pub(crate) unsafe fn store(self, p: *mut f32) {
            unsafe { vst1q_f32(p, self.0) }
        }
        /// `p[0]`, `p[step]`, `p[2 * step]`, `p[3 * step]`.
        #[inline(always)]
        pub(crate) unsafe fn gather(p: *const f32, step: usize) -> F4 {
            unsafe {
                let v = vld1q_dup_f32(p);
                let v = vld1q_lane_f32::<1>(p.add(step), v);
                let v = vld1q_lane_f32::<2>(p.add(2 * step), v);
                F4(vld1q_lane_f32::<3>(p.add(3 * step), v))
            }
        }
        #[inline(always)]
        pub(crate) fn all(v: f32) -> F4 {
            unsafe { F4(vdupq_n_f32(v)) }
        }
        #[inline(always)]
        pub(crate) fn of(v: [f32; 4]) -> F4 {
            unsafe { F4(vld1q_f32(v.as_ptr())) }
        }
        /// `v 0 0 0`.
        #[inline(always)]
        pub(crate) fn one(v: f32) -> F4 {
            unsafe { F4(vsetq_lane_f32::<0>(v, vdupq_n_f32(0.0))) }
        }
        #[inline(always)]
        pub(crate) fn first(self) -> f32 {
            unsafe { vgetq_lane_f32::<0>(self.0) }
        }
        #[inline(always)]
        pub(crate) fn store_half(self, to: &mut [f32; 2]) {
            unsafe { vst1_f32(to.as_mut_ptr(), vget_low_f32(self.0)) }
        }
        #[inline(always)]
        pub(crate) fn add(self, o: F4) -> F4 {
            unsafe { F4(vaddq_f32(self.0, o.0)) }
        }
        #[inline(always)]
        pub(crate) fn sub(self, o: F4) -> F4 {
            unsafe { F4(vsubq_f32(self.0, o.0)) }
        }
        #[inline(always)]
        pub(crate) fn mul(self, o: F4) -> F4 {
            unsafe { F4(vmulq_f32(self.0, o.0)) }
        }
        #[inline(always)]
        pub(crate) fn neg(self) -> F4 {
            unsafe { F4(vnegq_f32(self.0)) }
        }
        #[inline(always)]
        pub(crate) fn reversed(self) -> F4 {
            unsafe {
                let pairs = vrev64q_f32(self.0);
                F4(vextq_f32::<2>(pairs, pairs))
            }
        }
        /// `a.0 a.2 b.0 b.2` and `a.1 a.3 b.1 b.3`.
        #[inline(always)]
        pub(crate) fn unzip(a: F4, b: F4) -> (F4, F4) {
            unsafe { (F4(vuzp1q_f32(a.0, b.0)), F4(vuzp2q_f32(a.0, b.0))) }
        }
        /// `a.0 b.0 a.1 b.1` and `a.2 b.2 a.3 b.3`.
        #[inline(always)]
        pub(crate) fn zip(a: F4, b: F4) -> (F4, F4) {
            unsafe { (F4(vzip1q_f32(a.0, b.0)), F4(vzip2q_f32(a.0, b.0))) }
        }
        /// `a.0 a.1 b.0 b.1` and `a.2 a.3 b.2 b.3`.
        #[inline(always)]
        pub(crate) fn halves(a: F4, b: F4) -> (F4, F4) {
            unsafe {
                let (a, b) = (vreinterpretq_f64_f32(a.0), vreinterpretq_f64_f32(b.0));
                (
                    F4(vreinterpretq_f32_f64(vzip1q_f64(a, b))),
                    F4(vreinterpretq_f32_f64(vzip2q_f64(a, b))),
                )
            }
        }
        /// `a.0 a.1 b.2 b.3`.
        #[inline(always)]
        pub(crate) fn first_and_last(a: F4, b: F4) -> F4 {
            unsafe {
                F4(vreinterpretq_f32_f64(vcopyq_laneq_f64::<1, 1>(
                    vreinterpretq_f64_f32(a.0),
                    vreinterpretq_f64_f32(b.0),
                )))
            }
        }
        /// `a.0 b.1 a.2 b.3`.
        #[inline(always)]
        pub(crate) fn even_odd(a: F4, b: F4) -> F4 {
            unsafe {
                let odd = vreinterpretq_u32_u64(vdupq_n_u64(0xffff_ffff_0000_0000));
                F4(vbslq_f32(odd, b.0, a.0))
            }
        }
    }
}

impl F4 {
    /// Four rows of four become four columns.
    #[inline(always)]
    pub(crate) fn transposed(r: [F4; 4]) -> [F4; 4] {
        let (a, b) = F4::zip(r[0], r[1]);
        let (c, d) = F4::zip(r[2], r[3]);
        let (p, q) = F4::halves(a, c);
        let (s, t) = F4::halves(b, d);
        [p, q, s, t]
    }
}
