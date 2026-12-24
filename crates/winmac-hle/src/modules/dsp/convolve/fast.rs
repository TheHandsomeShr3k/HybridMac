//! mac: `WINMAC_DSP_FAST=1` (off by default): the arithmetic of one block of
//! the convolution again, for the same samples bit for bit at a fraction of
//! the time. It runs on the title's mixer thread, which has none to spare
//! once the machine is hot.
//!
//! The transform here does the butterflies [`super::Fft::run`] does, each
//! with the same operands, rotations and roundings; only the order between
//! butterflies that do not depend on each other is another. Four are done at
//! once, the first four stages of the eleven without going back to memory
//! and then two stages in every pass over the points, the rotations of a
//! stage lie next to each other, and the last stage computes only the half
//! of its results that somebody reads. The sum over the response's windows
//! adds in the same order as well, four windows in every pass; here it is
//! memory that takes the time, so what one pass reads lies in a row.
use std::mem::MaybeUninit;

use super::{B, N, fft};
use lanes::F4;

#[cfg(target_arch = "x86_64")]
mod lanes {
    use core::arch::x86_64::*;

    /// Four f32.
    #[derive(Clone, Copy)]
    pub(super) struct F4(__m128);

    // SAFETY, for every block below: SSE2 is part of x86-64, and where a
    // pointer comes in, the caller has four values behind it.
    impl F4 {
        #[inline(always)]
        pub(super) unsafe fn load(p: *const f32) -> F4 {
            unsafe { F4(_mm_loadu_ps(p)) }
        }
        #[inline(always)]
        pub(super) unsafe fn store(self, p: *mut f32) {
            unsafe { _mm_storeu_ps(p, self.0) }
        }
        #[inline(always)]
        pub(super) fn all(v: f32) -> F4 {
            unsafe { F4(_mm_set1_ps(v)) }
        }
        #[inline(always)]
        pub(super) fn add(self, o: F4) -> F4 {
            unsafe { F4(_mm_add_ps(self.0, o.0)) }
        }
        #[inline(always)]
        pub(super) fn sub(self, o: F4) -> F4 {
            unsafe { F4(_mm_sub_ps(self.0, o.0)) }
        }
        #[inline(always)]
        pub(super) fn mul(self, o: F4) -> F4 {
            unsafe { F4(_mm_mul_ps(self.0, o.0)) }
        }
        #[inline(always)]
        pub(super) fn neg(self) -> F4 {
            unsafe { F4(_mm_xor_ps(self.0, _mm_set1_ps(-0.0))) }
        }
        #[inline(always)]
        pub(super) fn reversed(self) -> F4 {
            unsafe { F4(_mm_shuffle_ps::<0b00_01_10_11>(self.0, self.0)) }
        }
        /// Four rows of four become four columns.
        #[inline(always)]
        pub(super) fn transposed(r: [F4; 4]) -> [F4; 4] {
            unsafe {
                let (a, b) = (_mm_unpacklo_ps(r[0].0, r[1].0), _mm_unpackhi_ps(r[0].0, r[1].0));
                let (c, d) = (_mm_unpacklo_ps(r[2].0, r[3].0), _mm_unpackhi_ps(r[2].0, r[3].0));
                [
                    F4(_mm_movelh_ps(a, c)),
                    F4(_mm_movehl_ps(c, a)),
                    F4(_mm_movelh_ps(b, d)),
                    F4(_mm_movehl_ps(d, b)),
                ]
            }
        }
    }
}

#[cfg(any(target_arch = "aarch64", target_arch = "arm64ec"))]
mod lanes {
    use core::arch::aarch64::*;

    /// Four f32.
    #[derive(Clone, Copy)]
    pub(super) struct F4(float32x4_t);

    // SAFETY, for every block below: NEON is part of ARM64, and where a
    // pointer comes in, the caller has four values behind it. No fused
    // multiply-add: it rounds once where the plain transform rounds twice.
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
                let pairs = vrev64q_f32(self.0);
                F4(vextq_f32::<2>(pairs, pairs))
            }
        }
        /// Four rows of four become four columns.
        #[inline(always)]
        pub(super) fn transposed(r: [F4; 4]) -> [F4; 4] {
            unsafe {
                let (a, b) = (vzip1q_f32(r[0].0, r[2].0), vzip2q_f32(r[0].0, r[2].0));
                let (c, d) = (vzip1q_f32(r[1].0, r[3].0), vzip2q_f32(r[1].0, r[3].0));
                [
                    F4(vzip1q_f32(a, c)),
                    F4(vzip2q_f32(a, c)),
                    F4(vzip1q_f32(b, d)),
                    F4(vzip2q_f32(b, d)),
                ]
            }
        }
    }
}

type Points = [f32; N];
type Bins = [f32; B];

/// Four complex values.
type C4 = (F4, F4);

/// The rotations of every stage, one behind the other: those of the stage
/// that joins blocks of `half` points are `half .. 2 * half`.
struct Turns {
    cos: Box<Points>,
    sin: Box<Points>,
}

fn turns() -> &'static Turns {
    static TURNS: std::sync::OnceLock<Turns> = std::sync::OnceLock::new();
    TURNS.get_or_init(|| {
        let plain = fft();
        let mut t = Turns { cos: Box::new([0.0; N]), sin: Box::new([0.0; N]) };
        for half in (0..N.trailing_zeros()).map(|s| 1usize << s) {
            for k in 0..half {
                t.cos[half + k] = plain.cos[k * (N / 2 / half)];
                t.sin[half + k] = plain.sin[k * (N / 2 / half)];
            }
        }
        t
    })
}

/// `v` times the rotation `w`, or, for the inverse, times its mirror image.
/// (The plain transform negates the sine and then does what the forward one
/// does, which is this to the bit: `x - -y` is `x + y`.)
#[inline(always)]
fn turned<const INVERSE: bool>(v: C4, w: C4) -> C4 {
    if INVERSE {
        (v.0.mul(w.0).add(v.1.mul(w.1)), v.1.mul(w.0).sub(v.0.mul(w.1)))
    } else {
        (v.0.mul(w.0).sub(v.1.mul(w.1)), v.0.mul(w.1).add(v.1.mul(w.0)))
    }
}

/// One stage's butterfly on four pairs of points.
#[inline(always)]
fn join<const INVERSE: bool>(a: C4, b: C4, w: C4) -> (C4, C4) {
    let b = turned::<INVERSE>(b, w);
    ((a.0.add(b.0), a.1.add(b.1)), (a.0.sub(b.0), a.1.sub(b.1)))
}

/// The points between two stages: real parts, imaginary parts.
struct Work {
    re: Points,
    im: Points,
}

/// The first four stages, which write every one of the points: `at(i)` is
/// points `i .. i + 4` of the input in its natural order. What each stage
/// joins lies 128 points apart there, so four neighbours make four of the
/// 128 blocks of sixteen points at once.
///
/// `HALF`: the input is real and its second half zeros. Then half of the
/// first two stages' operands are zeros, and what is left of the work is
/// written out; adding 0 stays where it makes a 0 of a -0.
#[inline(always)]
fn first_stages<'a, const INVERSE: bool, const HALF: bool>(
    at: impl Fn(usize) -> C4,
    work: &'a mut MaybeUninit<Work>,
) -> &'a mut Work {
    let t = turns();
    let w = |half: usize, k: usize| (F4::all(t.cos[half + k]), F4::all(t.sin[half + k]));
    let w1 = w(1, 0);
    let w2: [C4; 2] = std::array::from_fn(|k| w(2, k));
    let w4: [C4; 4] = std::array::from_fn(|k| w(4, k));
    let w8: [C4; 8] = std::array::from_fn(|k| w(8, k));
    let zero = F4::all(0.0);
    let (re, im) = {
        let to = work.as_mut_ptr();
        // SAFETY: only places inside `work` are made.
        unsafe { ((&raw mut (*to).re).cast::<f32>(), (&raw mut (*to).im).cast::<f32>()) }
    };
    for r in (0..128).step_by(4) {
        let mut p = [(zero, zero); 16];
        let place = |i: usize| r + 128 * ((i as u8).reverse_bits() >> 4) as usize;
        if HALF {
            for i in (0..16).step_by(4) {
                let (a, b) = (at(place(i)).0, at(place(i + 2)).0);
                let (a0, b0) = (a.add(zero), b.add(zero));
                (p[i], p[i + 2]) = ((a0.add(b0), zero), (a0.sub(b0), zero));
                let b1 = (b.mul(w2[1].0).add(zero), b.mul(w2[1].1).add(zero));
                (p[i + 1], p[i + 3]) = ((a.add(b1.0), zero.add(b1.1)), (a.sub(b1.0), zero.sub(b1.1)));
            }
        } else {
            for (i, p) in p.iter_mut().enumerate() {
                *p = at(place(i));
            }
            for i in 0..8 {
                (p[2 * i], p[2 * i + 1]) = join::<INVERSE>(p[2 * i], p[2 * i + 1], w1);
            }
            for i in 0..4 {
                for k in 0..2 {
                    (p[4 * i + k], p[4 * i + k + 2]) = join::<INVERSE>(p[4 * i + k], p[4 * i + k + 2], w2[k]);
                }
            }
        }
        for i in 0..2 {
            for k in 0..4 {
                (p[8 * i + k], p[8 * i + k + 4]) = join::<INVERSE>(p[8 * i + k], p[8 * i + k + 4], w4[k]);
            }
        }
        for k in 0..8 {
            (p[k], p[k + 8]) = join::<INVERSE>(p[k], p[k + 8], w8[k]);
        }
        // Each of the four neighbours is the start of another block.
        let block: [usize; 4] = std::array::from_fn(|lane| ((r + lane) as u8).reverse_bits() as usize >> 1);
        for q in (0..16).step_by(4) {
            let rows_re = F4::transposed([p[q].0, p[q + 1].0, p[q + 2].0, p[q + 3].0]);
            let rows_im = F4::transposed([p[q].1, p[q + 1].1, p[q + 2].1, p[q + 3].1]);
            for lane in 0..4 {
                let to = 16 * block[lane] + q;
                // SAFETY: `block` is below 128 and `q` at most 12.
                unsafe {
                    rows_re[lane].store(re.add(to));
                    rows_im[lane].store(im.add(to));
                }
            }
        }
    }
    // SAFETY: `block` took every value below 128 once, so every one of the
    // 128 blocks of sixteen points has been written, and floats are all of it.
    unsafe { work.assume_init_mut() }
}

/// The stage that joins blocks of `half` points and the one after it.
#[inline(always)]
fn two_stages<const INVERSE: bool>(half: usize, work: &mut Work) {
    let t = turns();
    let len = 2 * half;
    assert!(half >= 4 && 2 * len <= N && N.is_multiple_of(2 * len));
    let (c, s) = (t.cos.as_ptr(), t.sin.as_ptr());
    let (re, im) = (work.re.as_mut_ptr(), work.im.as_mut_ptr());
    for start in (0..N).step_by(2 * len) {
        for k in (0..half).step_by(4) {
            // SAFETY: `start + 2 * len` is at most N, and so is the end of
            // the second stage's rotations, `len + len`.
            unsafe {
                let w = |at: usize| (F4::load(c.add(at)), F4::load(s.add(at)));
                let at = |i: usize| (F4::load(re.add(start + k + i)), F4::load(im.add(start + k + i)));
                let put = |v: C4, i: usize| {
                    v.0.store(re.add(start + k + i));
                    v.1.store(im.add(start + k + i));
                };
                let first = w(half + k);
                let (a, b) = join::<INVERSE>(at(0), at(half), first);
                let (c, d) = join::<INVERSE>(at(len), at(len + half), first);
                let (a, c) = join::<INVERSE>(a, c, w(len + k));
                put(a, 0);
                put(c, len);
                let (b, d) = join::<INVERSE>(b, d, w(len + half + k));
                put(b, half);
                put(d, len + half);
            }
        }
    }
}

/// The two halves' points `k .. k + 4` and the last stage's rotation.
#[inline(always)]
fn last_pair(work: &Work, k: usize) -> (C4, C4, C4) {
    let t = turns();
    assert!(k + 4 <= B);
    // SAFETY: every array has 1024 values from the place it is read at.
    let at = |re: &Points, im: &Points, i: usize| unsafe { (F4::load(re.as_ptr().add(i)), F4::load(im.as_ptr().add(i))) };
    (at(&work.re, &work.im, k), at(&work.re, &work.im, B + k), at(&t.cos, &t.sin, B + k))
}

/// 1024 bins: four real parts, their four imaginary parts, and so on.
#[repr(C, align(128))]
#[derive(Clone)]
struct Spectrum([[f32; 8]; B / 4]);

/// Four windows of the response: for every four bins the values of the first
/// window as in [`Spectrum`], then those of the second, the third, the fourth.
#[repr(C, align(128))]
struct FourWindows([[[f32; 8]; 4]; B / 4]);

/// The spectrum of a block of input followed by as many zeros, bins 0 to
/// 1023 of 2048. What is not finite counts as 0.
fn spectrum(input: &Bins, to: &mut Spectrum) {
    let mut clean = [0f32; B];
    for (c, &v) in clean.iter_mut().zip(input) {
        *c = if v.is_finite() { v } else { 0.0 };
    }
    let mut work = MaybeUninit::uninit();
    // SAFETY: the slice has four values.
    let at = |i: usize| (unsafe { F4::load(clean[i..i + 4].as_ptr()) }, F4::all(0.0));
    let work = first_stages::<false, true>(at, &mut work);
    two_stages::<false>(16, work);
    two_stages::<false>(64, work);
    two_stages::<false>(256, work);
    for (i, to) in to.0.iter_mut().enumerate() {
        let (a, b, w) = last_pair(work, 4 * i);
        let (low, _) = join::<false>(a, b, w);
        // SAFETY: `to` has room for eight values.
        unsafe {
            low.0.store(to.as_mut_ptr());
            low.1.store(to.as_mut_ptr().add(4));
        }
    }
}

/// What a convolution stream keeps when this is on: [`super::Convolver`]'s
/// response and ring in the order the sum reads them.
pub(super) struct Windows {
    h: Vec<FourWindows>,
    /// The newest spectrum is at `head`, the one before it behind it.
    x: Vec<Spectrum>,
    /// Which of them are all zeros.
    silent: Vec<bool>,
    head: usize,
    /// Stands for what is before the ring's oldest in the last four windows.
    zeros: Box<Spectrum>,
}

impl Windows {
    /// From windows of 1024 real and 1024 imaginary parts.
    pub(super) fn new(h_re: &[f32], h_im: &[f32]) -> Self {
        let count = h_re.len() / B;
        let h = (0..count.div_ceil(4))
            .map(|four| {
                let mut w = FourWindows([[[0.0; 8]; 4]; B / 4]);
                for (i, row) in w.0.iter_mut().enumerate() {
                    for (j, of_window) in row.iter_mut().enumerate() {
                        let from = (4 * four + j) * B + 4 * i;
                        if from < h_re.len() {
                            of_window[..4].copy_from_slice(&h_re[from..from + 4]);
                            of_window[4..].copy_from_slice(&h_im[from..from + 4]);
                        }
                    }
                }
                w
            })
            .collect();
        let zeros = Spectrum([[0.0; 8]; B / 4]);
        Self { h, x: vec![zeros.clone(); count], silent: vec![true; count], head: 0, zeros: Box::new(zeros) }
    }

    /// The next block of input; `None` for one that is silent.
    pub(super) fn take(&mut self, input: Option<&Bins>) {
        self.head = self.head.checked_sub(1).unwrap_or(self.x.len() - 1);
        self.silent[self.head] = input.is_none();
        match input {
            Some(input) => spectrum(input, &mut self.x[self.head]),
            None => self.x[self.head].0.fill([0.0; 8]),
        }
    }

    /// The sum over the windows, newest input first: low half of the bins.
    ///
    /// Four silent blocks in a row are left out: what they add is 0 or -0,
    /// and the sum, which begins with 0, is never the -0 that a 0 changes.
    fn sum(&self, re: &mut Bins, im: &mut Bins) {
        let count = self.x.len();
        let mut begun = false;
        for (four, h) in self.h.iter().enumerate() {
            let place = |j: usize| (self.head + 4 * four + j) % count;
            let there = |j: usize| 4 * four + j < count;
            if (0..4).all(|j| !there(j) || self.silent[place(j)]) {
                continue;
            }
            let x: [&Spectrum; 4] = std::array::from_fn(|j| if there(j) { &self.x[place(j)] } else { &*self.zeros });
            if begun {
                add_products::<false>(x, h, re, im);
            } else {
                add_products::<true>(x, h, re, im);
            }
            begun = true;
        }
        if !begun {
            re.fill(0.0);
            im.fill(0.0);
        }
    }

    /// The second half of the sum's inverse transform, times `scale`.
    pub(super) fn output(&self, scale: f32, to: &mut Bins) {
        let (mut yr, mut yi) = ([0f32; N], [0f32; N]);
        {
            let (low_re, high_re) = yr.split_at_mut(B);
            let (low_im, high_im) = yi.split_at_mut(B);
            let low_re: &mut Bins = low_re.try_into().expect("half of the points");
            let low_im: &mut Bins = low_im.try_into().expect("half of the points");
            self.sum(low_re, low_im);
            // The spectrum of a real signal: the upper half mirrors the lower,
            // and the bin between them stays 0.
            for bin in 1..4 {
                high_re[B - bin] = low_re[bin];
                high_im[B - bin] = -low_im[bin];
            }
            for k in (4..B).step_by(4) {
                // SAFETY: the slices have four values each.
                unsafe {
                    let (r, i) = (F4::load(low_re[k..k + 4].as_ptr()), F4::load(low_im[k..k + 4].as_ptr()));
                    r.reversed().store(high_re[B - k - 3..][..4].as_mut_ptr());
                    i.reversed().neg().store(high_im[B - k - 3..][..4].as_mut_ptr());
                }
            }
            low_im[0] = 0.0;
        }
        let mut work = MaybeUninit::uninit();
        // SAFETY: the slices have four values.
        let at = |i: usize| unsafe { (F4::load(yr[i..i + 4].as_ptr()), F4::load(yi[i..i + 4].as_ptr())) };
        let work = first_stages::<true, false>(at, &mut work);
        two_stages::<true>(16, work);
        two_stages::<true>(64, work);
        two_stages::<true>(256, work);
        let scale = F4::all(scale);
        for (i, to) in to.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (a, b, w) = last_pair(work, 4 * i);
            let b = turned::<true>(b, w);
            // SAFETY: `to` has room for four values.
            unsafe { a.0.sub(b.0).mul(scale).store(to.as_mut_ptr()) };
        }
    }

    /// The spectrum of the input `age` blocks back, for the tests.
    #[cfg(test)]
    pub(super) fn bins(&self, age: usize) -> impl Iterator<Item = (f32, f32)> {
        let x = &self.x[(self.head + age) % self.x.len()];
        (0..B).map(|bin| (x.0[bin / 4][bin % 4], x.0[bin / 4][4 + bin % 4]))
    }
}

/// Four products added to the sum (to 0 for the `FIRST` four), one after the
/// other in each bin.
#[inline(always)]
fn add_products<const FIRST: bool>(x: [&Spectrum; 4], h: &FourWindows, re: &mut Bins, im: &mut Bins) {
    let (re, _) = re.as_chunks_mut::<4>();
    let (im, _) = im.as_chunks_mut::<4>();
    for (i, ((re, im), h)) in re.iter_mut().zip(im).zip(&h.0).enumerate() {
        // SAFETY: arrays of four and of eight values, and `i` is below B / 4.
        unsafe {
            let (mut yr, mut yi) =
                if FIRST { (F4::all(0.0), F4::all(0.0)) } else { (F4::load(re.as_ptr()), F4::load(im.as_ptr())) };
            for (x, h) in x.iter().zip(h) {
                let x = x.0.get_unchecked(i).as_ptr();
                let (xr, xi) = (F4::load(x), F4::load(x.add(4)));
                let (hr, hi) = (F4::load(h.as_ptr()), F4::load(h.as_ptr().add(4)));
                yr = yr.add(xr.mul(hr).sub(xi.mul(hi)));
                yi = yi.add(xr.mul(hi).add(xi.mul(hr)));
            }
            yr.store(re.as_mut_ptr());
            yi.store(im.as_mut_ptr());
        }
    }
}
