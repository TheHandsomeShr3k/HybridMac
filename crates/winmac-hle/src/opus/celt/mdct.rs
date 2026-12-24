//! The inverse MDCT of the CELT layer: rotation, complex transform, rotation,
//! and the fold with the frame before, at 48 kHz in the four sizes a frame has
//! (480, 240, 120 and 60 complex points).
//!
//! Each value goes through the operations opus-pure's `mdct.rs` and
//! `kiss_fft.rs` put it through (the radices, their order and the twiddles are
//! libopus's), with the real and the imaginary parts apart and four butterflies
//! at a time. The first rotation, the radix-4 stage behind it and the digit
//! reversal are one pass over the coefficients.
use crate::opus::lanes::F4;
use std::f32::consts::PI;

/// Complex points of the longest transform.
const MAX_N4: usize = 480;

/// A stage behind the first: `groups` times `m` butterflies of `radix` legs,
/// and each leg's twiddles, real then imaginary parts, one leg after another.
struct Stage {
    radix: usize,
    m: usize,
    groups: usize,
    twiddles: Vec<f32>,
}

struct Plan {
    n4: usize,
    /// Where the radix-4 butterfly over the coefficients `i`, `i + n4 / 4`,
    /// ... puts its four results, for each `i` below `n4 / 4`.
    places: Vec<u16>,
    stages: Vec<Stage>,
    /// `cos` of the rotation, then what is a quarter turn on.
    trig: Vec<f32>,
}

pub struct MdctLookup {
    plans: Vec<Plan>,
}

/// `kf_factor`: the radices from the last stage to the first, each with the
/// distance `m` of its legs.
fn factors(n: usize) -> Vec<(usize, usize)> {
    let (mut p, mut rest) = (4usize, n);
    let mut radices = Vec::new();
    while rest > 1 {
        while rest % p != 0 {
            p = match p {
                4 => 2,
                2 => 3,
                _ => p + 2,
            };
            if p * p > rest && rest % p != 0 {
                p = rest;
            }
        }
        rest /= p;
        radices.push(p);
        if p == 2 && radices.len() > 2 {
            *radices.last_mut().unwrap() = 4;
            radices[1] = 2;
        }
    }
    radices.reverse();
    let mut m = n;
    radices
        .into_iter()
        .map(|p| {
            m /= p;
            (p, m)
        })
        .collect()
}

/// `compute_bitrev_table`: where coefficient `i` belongs.
fn reversal(
    out: usize,
    places: &mut [usize],
    stride: usize,
    at: usize,
    factors: &[(usize, usize)],
) {
    let (p, m) = factors[0];
    for leg in 0..p {
        if m == 1 {
            places[at + leg * stride] = out + leg;
        } else {
            reversal(
                out + leg * m,
                places,
                stride * p,
                at + leg * stride,
                &factors[1..],
            );
        }
    }
}

impl MdctLookup {
    pub fn new(n: usize, max_lm: usize) -> Self {
        // One table for the longest transform; the shorter ones step through
        // it, so theirs are its values and not some of their own.
        let longest = n / 4;
        let step = -2.0 * PI / longest as f32;
        let twiddle: Vec<(f32, f32)> = (0..longest)
            .map(|i| step * i as f32)
            .map(|phase| (phase.cos(), phase.sin()))
            .collect();
        let plans = (0..=max_lm)
            .map(|shift| {
                let (n, n4) = (n >> shift, longest >> shift);
                let factors = factors(n4);
                assert!(
                    factors.last() == Some(&(4, 1))
                        && factors.iter().all(|&(_, m)| m == 1 || m % 4 == 0)
                );
                let mut places = vec![0; n4];
                reversal(0, &mut places, 1, 0, &factors);
                let quarter = n4 / 4;
                for i in 0..quarter {
                    assert!((0..4).all(|leg| places[i + leg * quarter] == places[i] + leg));
                }
                let mut stages = Vec::new();
                let mut groups = 1;
                for &(radix, m) in &factors[..factors.len() - 1] {
                    let mut twiddles = Vec::with_capacity(2 * (radix - 1) * m);
                    for leg in 1..radix {
                        let at = |j: usize| twiddle[j * leg * (groups << shift)];
                        twiddles.extend((0..m).map(|j| at(j).0));
                        twiddles.extend((0..m).map(|j| at(j).1));
                    }
                    stages.push(Stage {
                        radix,
                        m,
                        groups,
                        twiddles,
                    });
                    groups *= radix;
                }
                stages.reverse();
                Plan {
                    n4,
                    places: places[..quarter].iter().map(|&at| at as u16).collect(),
                    stages,
                    trig: (0..n / 2)
                        .map(|i| (2.0 * PI * (i as f32 + 0.125) / n as f32).cos())
                        .collect(),
                }
            })
            .collect();
        Self { plans }
    }

    /// Every value of the tables ([`crate::opus::table_values`]).
    pub(crate) fn values(&self, add: &mut impl FnMut(f32)) {
        for plan in &self.plans {
            plan.trig.iter().chain(plan.stages.iter().flat_map(|s| &s.twiddles)).for_each(|&v| add(v));
        }
    }

    /// Takes the [`MdctLookup::values`] of another build.
    pub(crate) fn adopt(&mut self, values: &[f32]) {
        let own = self.plans.iter_mut().flat_map(|plan| {
            plan.trig.iter_mut().chain(plan.stages.iter_mut().flat_map(|s| &mut s.twiddles))
        });
        own.zip(values).for_each(|(own, &v)| *own = v);
    }

    /// The transform of size `n >> shift` over every `stride`-th coefficient of
    /// `input`, put behind the first half of the overlap in `output`; the
    /// overlap is folded with what the frame before left there.
    #[inline]
    pub fn backward(
        &self,
        input: &[f32],
        output: &mut [f32],
        window: &[f32],
        overlap: usize,
        shift: usize,
        stride: usize,
    ) {
        // A malformed frame can carry a `shift` or a `stride` the buffers do
        // not go with; like the original, that is no transform and no panic.
        let Some(plan) = self.plans.get(shift) else {
            return;
        };
        let n2 = 2 * plan.n4;
        if stride.saturating_mul(n2 - 1) >= input.len() {
            return;
        }
        let output = &mut output[..overlap / 2 + n2.max(overlap - overlap / 2)];
        let mut points = Points {
            re: [const { std::mem::MaybeUninit::uninit() }; MAX_N4],
            im: [const { std::mem::MaybeUninit::uninit() }; MAX_N4],
        };
        let (re, im) = (
            points.re.as_mut_ptr().cast::<f32>(),
            points.im.as_mut_ptr().cast::<f32>(),
        );
        // SAFETY: `first` writes all `n4` points before anything reads one:
        // its `places` are the starts of the `n4 / 4` groups of four (checked
        // when the plan was made). The stages stay inside `groups * radix * m
        // == n4` points, and the coefficients are inside `input` by the check
        // above, the results inside `output` by the slice.
        unsafe {
            if stride == 1 {
                first::<true>(plan, input.as_ptr(), 1, re, im);
            } else {
                first::<false>(plan, input.as_ptr(), stride, re, im);
            }
            for stage in &plan.stages {
                match stage.radix {
                    2 => radix2(stage, re, im),
                    3 => radix3(stage, re, im),
                    4 => radix4(stage, re, im),
                    _ => radix5(stage, re, im),
                }
            }
            last(plan, re, im, output[overlap / 2..].as_mut_ptr());
        }
        fold(&mut output[..overlap], &window[..overlap]);
    }
}

struct Points {
    re: [std::mem::MaybeUninit<f32>; MAX_N4],
    im: [std::mem::MaybeUninit<f32>; MAX_N4],
}

/// `a * b`, as `c_mul` does it.
#[inline(always)]
fn times(a: (F4, F4), b: (F4, F4)) -> (F4, F4) {
    (
        a.0.mul(b.0).sub(a.1.mul(b.1)),
        a.0.mul(b.1).add(a.1.mul(b.0)),
    )
}

#[inline(always)]
fn plus(a: (F4, F4), b: (F4, F4)) -> (F4, F4) {
    (a.0.add(b.0), a.1.add(b.1))
}

#[inline(always)]
fn minus(a: (F4, F4), b: (F4, F4)) -> (F4, F4) {
    (a.0.sub(b.0), a.1.sub(b.1))
}

#[inline(always)]
unsafe fn load(re: *const f32, im: *const f32, at: usize) -> (F4, F4) {
    unsafe { (F4::load(re.add(at)), F4::load(im.add(at))) }
}

#[inline(always)]
unsafe fn store(re: *mut f32, im: *mut f32, at: usize, v: (F4, F4)) {
    unsafe {
        v.0.store(re.add(at));
        v.1.store(im.add(at));
    }
}

/// The rotation before the transform and its first stage: radix 4, no
/// twiddles, the results in digit-reversed order.
#[inline(always)]
unsafe fn first<const DENSE: bool>(
    plan: &Plan,
    input: *const f32,
    stride: usize,
    re: *mut f32,
    im: *mut f32,
) {
    unsafe {
        let n4 = plan.n4;
        let (n2, quarter) = (2 * n4, n4 / 4);
        let (cos, sin) = (plan.trig.as_ptr(), plan.trig.as_ptr().add(n4));
        let rotated = |i: usize| -> (F4, F4) {
            let (x1, x2) = if DENSE {
                let up = input.add(2 * i);
                let down = input.add(n2 - 8 - 2 * i);
                let x1 = F4::unzip(F4::load(up), F4::load(up.add(4))).0;
                let x2 = F4::unzip(F4::load(down), F4::load(down.add(4))).1;
                (x1, x2.reversed())
            } else {
                let x1 = F4::gather(input.add(2 * i * stride), 2 * stride);
                let x2 = F4::gather(input.add(stride * (n2 - 7 - 2 * i)), 2 * stride);
                (x1, x2.reversed())
            };
            let (t0, t1) = (F4::load(cos.add(i)), F4::load(sin.add(i)));
            (x1.mul(t0).sub(x2.mul(t1)), x2.mul(t0).add(x1.mul(t1)))
        };
        let mut i = 0;
        loop {
            let f = [
                rotated(i),
                rotated(i + quarter),
                rotated(i + 2 * quarter),
                rotated(i + 3 * quarter),
            ];
            let (difference, sum) = (minus(f[0], f[2]), plus(f[0], f[2]));
            let (sum13, difference13) = (plus(f[1], f[3]), minus(f[1], f[3]));
            let (a, c) = (plus(sum, sum13), minus(sum, sum13));
            let b = (
                difference.0.add(difference13.1),
                difference.1.sub(difference13.0),
            );
            let d = (
                difference.0.sub(difference13.1),
                difference.1.add(difference13.0),
            );
            let rows = F4::transposed([a.0, b.0, c.0, d.0]);
            let columns = F4::transposed([a.1, b.1, c.1, d.1]);
            for v in 0..4 {
                store(re, im, plan.places[i + v] as usize, (rows[v], columns[v]));
            }
            if i + 4 >= quarter {
                return;
            }
            // The last four overlap the ones before where `quarter` is no
            // multiple of four: the same points again, to the same places.
            i = (i + 4).min(quarter - 4);
        }
    }
}

/// `kf_bfly2` behind a radix-4 stage: its four twiddles are eighths of a turn.
#[inline(always)]
unsafe fn radix2(stage: &Stage, re: *mut f32, im: *mut f32) {
    unsafe {
        let scale = F4::of([
            1.0,
            std::f32::consts::FRAC_1_SQRT_2,
            1.0,
            std::f32::consts::FRAC_1_SQRT_2,
        ]);
        for i in 0..stage.groups {
            let a = load(re, im, 8 * i);
            let b = load(re, im, 8 * i + 4);
            let (sum, difference) = (b.0.add(b.1), b.1.sub(b.0));
            // r: b0.r, s1, b2.i, d3; i: b0.i, d1, -b2.r, -s3.
            let (r_low, r_high) = (F4::even_odd(b.0, sum), F4::even_odd(b.1, difference));
            let (i_low, i_high) = (F4::even_odd(b.1, difference), F4::even_odd(b.0, sum).neg());
            let t = (
                F4::first_and_last(r_low, r_high).mul(scale),
                F4::first_and_last(i_low, i_high).mul(scale),
            );
            store(re, im, 8 * i, plus(a, t));
            store(re, im, 8 * i + 4, minus(a, t));
        }
    }
}

#[inline(always)]
unsafe fn radix3(stage: &Stage, re: *mut f32, im: *mut f32) {
    unsafe {
        let m = stage.m;
        let tw = stage.twiddles.as_ptr();
        let (half, turn) = (F4::all(0.5), F4::all(-0.866_025_4));
        for group in 0..stage.groups {
            let base = 3 * m * group;
            for j in (0..m).step_by(4) {
                let at = base + j;
                let a = load(re, im, at);
                let s1 = times(load(re, im, at + m), load(tw, tw.add(m), j));
                let s2 = times(
                    load(re, im, at + 2 * m),
                    load(tw.add(2 * m), tw.add(3 * m), j),
                );
                let (sum, difference) = (plus(s1, s2), minus(s1, s2));
                let middle = (a.0.sub(sum.0.mul(half)), a.1.sub(sum.1.mul(half)));
                let side = (difference.0.mul(turn), difference.1.mul(turn));
                store(re, im, at, plus(a, sum));
                store(re, im, at + m, (middle.0.sub(side.1), middle.1.add(side.0)));
                store(
                    re,
                    im,
                    at + 2 * m,
                    (middle.0.add(side.1), middle.1.sub(side.0)),
                );
            }
        }
    }
}

#[inline(always)]
unsafe fn radix4(stage: &Stage, re: *mut f32, im: *mut f32) {
    unsafe {
        let m = stage.m;
        let tw = stage.twiddles.as_ptr();
        for group in 0..stage.groups {
            let base = 4 * m * group;
            for j in (0..m).step_by(4) {
                let at = base + j;
                let a = load(re, im, at);
                let s0 = times(load(re, im, at + m), load(tw, tw.add(m), j));
                let s1 = times(
                    load(re, im, at + 2 * m),
                    load(tw.add(2 * m), tw.add(3 * m), j),
                );
                let s2 = times(
                    load(re, im, at + 3 * m),
                    load(tw.add(4 * m), tw.add(5 * m), j),
                );
                let (s5, a) = (minus(a, s1), plus(a, s1));
                let (s3, s4) = (plus(s0, s2), minus(s0, s2));
                store(re, im, at + 2 * m, minus(a, s3));
                store(re, im, at, plus(a, s3));
                store(re, im, at + m, (s5.0.add(s4.1), s5.1.sub(s4.0)));
                store(re, im, at + 3 * m, (s5.0.sub(s4.1), s5.1.add(s4.0)));
            }
        }
    }
}

#[inline(always)]
unsafe fn radix5(stage: &Stage, re: *mut f32, im: *mut f32) {
    unsafe {
        let m = stage.m;
        let tw = stage.twiddles.as_ptr();
        let (ya_r, ya_i) = (F4::all(0.309_017), F4::all(-0.95105652));
        let (yb_r, yb_i) = (F4::all(-0.809_017), F4::all(-0.58778525));
        for group in 0..stage.groups {
            let base = 5 * m * group;
            for j in (0..m).step_by(4) {
                let at = base + j;
                let s0 = load(re, im, at);
                let s1 = times(load(re, im, at + m), load(tw, tw.add(m), j));
                let s2 = times(
                    load(re, im, at + 2 * m),
                    load(tw.add(2 * m), tw.add(3 * m), j),
                );
                let s3 = times(
                    load(re, im, at + 3 * m),
                    load(tw.add(4 * m), tw.add(5 * m), j),
                );
                let s4 = times(
                    load(re, im, at + 4 * m),
                    load(tw.add(6 * m), tw.add(7 * m), j),
                );
                let (s7, s10) = (plus(s1, s4), minus(s1, s4));
                let (s8, s9) = (plus(s2, s3), minus(s2, s3));
                store(re, im, at, plus(plus(s0, s7), s8));
                let s5 = (
                    s0.0.add(s7.0.mul(ya_r)).add(s8.0.mul(yb_r)),
                    s0.1.add(s7.1.mul(ya_r)).add(s8.1.mul(yb_r)),
                );
                let s6 = (
                    s10.1.mul(ya_i).add(s9.1.mul(yb_i)),
                    s10.0.mul(ya_i).add(s9.0.mul(yb_i)).neg(),
                );
                store(re, im, at + m, minus(s5, s6));
                store(re, im, at + 4 * m, plus(s5, s6));
                let s11 = (
                    s0.0.add(s7.0.mul(yb_r)).add(s8.0.mul(ya_r)),
                    s0.1.add(s7.1.mul(yb_r)).add(s8.1.mul(ya_r)),
                );
                let s12 = (
                    s9.1.mul(ya_i).sub(s10.1.mul(yb_i)),
                    s10.0.mul(yb_i).sub(s9.0.mul(ya_i)),
                );
                store(re, im, at + 2 * m, plus(s11, s12));
                store(re, im, at + 3 * m, minus(s11, s12));
            }
        }
    }
}

/// The rotation behind the transform: point `i` gives the results `2 * i` and
/// `n2 - 1 - 2 * i`. From both ends at once, the middle twice where the half
/// is no multiple of four.
#[inline(always)]
unsafe fn last(plan: &Plan, re: *const f32, im: *const f32, out: *mut f32) {
    unsafe {
        let n4 = plan.n4;
        let (cos, sin) = (plan.trig.as_ptr(), plan.trig.as_ptr().add(n4));
        let rotated = |i: usize| -> (F4, F4) {
            let (r, i_) = load(re, im, i);
            let (t0, t1) = (F4::load(cos.add(i)), F4::load(sin.add(i)));
            (i_.mul(t0).add(r.mul(t1)), i_.mul(t1).sub(r.mul(t0)))
        };
        for i in (0..n4 / 2).step_by(4) {
            let j = n4 - 4 - i;
            let (up, down) = (rotated(i), rotated(j));
            let (a, b) = F4::zip(up.0, down.1.reversed());
            let (c, d) = F4::zip(down.0, up.1.reversed());
            a.store(out.add(2 * i));
            b.store(out.add(2 * i + 4));
            c.store(out.add(2 * j));
            d.store(out.add(2 * j + 4));
        }
    }
}

/// `mdct_tdac`: both ends of the overlap, each from the two under the window.
#[inline(always)]
fn fold(output: &mut [f32], window: &[f32]) {
    let overlap = output.len();
    assert!(window.len() == overlap && overlap % 8 == 0);
    let (out, win) = (output.as_mut_ptr(), window.as_ptr());
    for i in (0..overlap / 2).step_by(4) {
        let end = overlap - 4 - i;
        // SAFETY: `i + 4 <= overlap / 2 <= end`, and both slices have
        // `overlap` values.
        unsafe {
            let (x2, x1) = (F4::load(out.add(i)), F4::load(out.add(end)).reversed());
            let (w1, w2) = (F4::load(win.add(i)), F4::load(win.add(end)).reversed());
            x2.mul(w2).sub(x1.mul(w1)).store(out.add(i));
            x2.mul(w1).add(x1.mul(w2)).reversed().store(out.add(end));
        }
    }
}
