//! The DSP's convolution, computed on the CPU.
//!
//! The title hands over each impulse response already in the coprocessor's
//! layout. Read from the responses the retail title passes to `XDspActivate`
//! (every block below checked against its neighbours): blocks of 2048 floats, each
//! the unscaled 2048-point FFT of a 2048-sample window of the response that
//! starts one block (1024 samples) before that block's own 1024 samples
//! (window k covers samples (k-1)*1024 .. (k+1)*1024, zeros before 0). The
//! bins are interleaved re/im, 0 to 1023 in natural order; bin 0's imaginary
//! slot is 0 (the Nyquist bin is not kept). A last block that starts with
//! the word 0xFFFFACE1 holds the hardware's schedule and is not response data.
//!
//! With windows like that, an input block zero-padded to 2048 samples and
//! multiplied with window k gives, in the second half of the inverse FFT,
//! that block's part of the output k blocks later: each output block is the
//! second half of IFFT(sum over k of X[t-k] * H[k]) / 2048. How the hardware
//! scales its result is not known; `dsp::GAIN` makes up for it.

mod fast;

/// mac: who does a block's arithmetic: [`fast`] (`WINMAC_DSP_FAST=1`), here,
/// as before (unset or anything else), or both (`check`): then what is done
/// here counts, and `apu::check` says whether the other was the same.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Plain,
    Fast,
    Check,
}

fn way() -> Way {
    static WAY: std::sync::OnceLock<Way> = std::sync::OnceLock::new();
    *WAY.get_or_init(|| {
        let set = std::env::var("WINMAC_DSP_FAST").ok();
        tracing::info!(WINMAC_DSP_FAST = ?set, "DSP convolution (1: the fast transform, check: both)");
        match set.as_deref() {
            Some("1") => Way::Fast,
            Some("check") => Way::Check,
            _ => Way::Plain,
        }
    })
}

const N: usize = 2048;
const B: usize = 1024;
const TRAILER: u32 = 0xFFFF_ACE1;

/// A complex radix-2 FFT of 2048 points.
struct Fft {
    cos: Vec<f32>,
    sin: Vec<f32>,
    rev: Vec<u16>,
}

fn fft() -> &'static Fft {
    static FFT: std::sync::OnceLock<Fft> = std::sync::OnceLock::new();
    FFT.get_or_init(|| {
        let bits = N.trailing_zeros();
        let rev = (0..N).map(|i| (i.reverse_bits() >> (usize::BITS - bits)) as u16).collect();
        let (cos, sin) = (0..N / 2)
            .map(|k| {
                let a = -2.0 * std::f64::consts::PI * k as f64 / N as f64;
                (a.cos() as f32, a.sin() as f32)
            })
            .unzip();
        Fft { cos, sin, rev }
    })
}

impl Fft {
    /// In place; `inverse` flips the sign of the exponent and does not scale.
    fn run(&self, re: &mut [f32; N], im: &mut [f32; N], inverse: bool) {
        for i in 0..N {
            let j = self.rev[i] as usize;
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let sign = if inverse { -1.0 } else { 1.0 };
        let mut len = 2;
        while len <= N {
            let half = len / 2;
            let step = N / len;
            for start in (0..N).step_by(len) {
                for k in 0..half {
                    let (wr, wi) = (self.cos[k * step], sign * self.sin[k * step]);
                    let (a, b) = (start + k, start + k + half);
                    let (br, bi) = (re[b] * wr - im[b] * wi, re[b] * wi + im[b] * wr);
                    re[b] = re[a] - br;
                    im[b] = im[a] - bi;
                    re[a] += br;
                    im[a] += bi;
                }
            }
            len *= 2;
        }
    }
}

/// One mono convolution stream's state.
pub(super) struct Convolver {
    /// The response's windows: `parts` blocks of 1024 bins, split re/im.
    h_re: Vec<f32>,
    h_im: Vec<f32>,
    parts: usize,
    /// The last `parts` input spectra, a ring; `head` is the newest.
    x_re: Vec<f32>,
    x_im: Vec<f32>,
    head: usize,
    /// Input blocks in a row that were silent: once the ring holds only
    /// silence, the output is silence without any arithmetic.
    quiet: usize,
    /// mac: with `WINMAC_DSP_FAST=1` the response and the ring are here, and
    /// the fields above for them stay empty.
    fast: Option<fast::Windows>,
    /// mac: with `WINMAC_DSP_FAST=check`, one that does the same that way.
    twin: Option<Box<Convolver>>,
}

impl Convolver {
    /// `None` when the response is not in the layout described above.
    pub(super) fn new(ir: &[f32]) -> Option<Self> {
        let mut new = Self::with(ir, way() == Way::Fast)?;
        if way() == Way::Check {
            new.twin = Self::with(ir, true).map(Box::new);
        }
        Some(new)
    }

    fn with(ir: &[f32], fast_on: bool) -> Option<Self> {
        if ir.is_empty() || !ir.len().is_multiple_of(N) {
            return None;
        }
        let mut blocks = ir.len() / N;
        if ir[(blocks - 1) * N].to_bits() == TRAILER {
            blocks -= 1;
        }
        // trailing windows of zeros add nothing
        while blocks > 0 && ir[(blocks - 1) * N..blocks * N].iter().all(|&v| v == 0.0) {
            blocks -= 1;
        }
        let parts = blocks.max(1);
        let mut h_re = vec![0f32; parts * B];
        let mut h_im = vec![0f32; parts * B];
        for k in 0..blocks {
            let block = &ir[k * N..(k + 1) * N];
            for bin in 0..B {
                let (r, i) = (block[2 * bin], block[2 * bin + 1]);
                // a non-finite value is not response data; leave it out
                h_re[k * B + bin] = if r.is_finite() { r } else { 0.0 };
                h_im[k * B + bin] = if i.is_finite() { i } else { 0.0 };
            }
        }
        let fast = fast_on.then(|| fast::Windows::new(&h_re, &h_im));
        if fast.is_some() {
            (h_re, h_im) = (Vec::new(), Vec::new());
        }
        let ring = if fast.is_some() { 0 } else { parts * B };
        Some(Self {
            h_re,
            h_im,
            parts,
            x_re: vec![0f32; ring],
            x_im: vec![0f32; ring],
            head: 0,
            quiet: usize::MAX,
            fast,
            twin: None,
        })
    }

    /// One block: 1024 input samples in, 1024 output samples out, times `gain`.
    pub(super) fn process(&mut self, input: &[f32], output: &mut [f32], gain: f32) {
        self.block(input, output, gain);
        #[cfg(windows)] // the comparison's counters are in a module of the Windows program
        if let Some(twin) = &mut self.twin {
            use crate::modules::apu::check;
            let mut own = [0f32; B];
            twin.block(input, &mut own, gain);
            check::REVERB.note(check::same(&own, output));
        }
    }

    fn block(&mut self, input: &[f32], output: &mut [f32], gain: f32) {
        let silent = input.iter().all(|&v| v == 0.0 || !v.is_finite());
        self.quiet = if silent { self.quiet.saturating_add(1) } else { 0 };
        if let Some(fast) = &mut self.fast {
            // The only blocks there are have 1024 samples (`XDspActivate`).
            fast.take((!silent).then(|| input.try_into().expect("a block of input")));
            let output: &mut [f32; B] = output.try_into().expect("a block of output");
            if self.quiet >= self.parts {
                output.fill(0.0);
            } else {
                fast.output(gain / N as f32, output);
            }
            return;
        }
        self.head = (self.head + 1) % self.parts;
        let slot = self.head * B;
        if silent {
            self.x_re[slot..slot + B].fill(0.0);
            self.x_im[slot..slot + B].fill(0.0);
            if self.quiet >= self.parts {
                output.fill(0.0);
                return;
            }
        } else {
            let mut re = [0f32; N];
            let mut im = [0f32; N];
            for (r, &v) in re.iter_mut().zip(input) {
                *r = if v.is_finite() { v } else { 0.0 };
            }
            fft().run(&mut re, &mut im, false);
            self.x_re[slot..slot + B].copy_from_slice(&re[..B]);
            self.x_im[slot..slot + B].copy_from_slice(&im[..B]);
        }
        // sum over k of X[t-k] * H[k]
        let mut yr = [0f32; N];
        let mut yi = [0f32; N];
        for k in 0..self.parts {
            let x = ((self.head + self.parts - k) % self.parts) * B;
            let h = k * B;
            let (xr, xi) = (&self.x_re[x..x + B], &self.x_im[x..x + B]);
            let (hr, hi) = (&self.h_re[h..h + B], &self.h_im[h..h + B]);
            for bin in 0..B {
                yr[bin] += xr[bin] * hr[bin] - xi[bin] * hi[bin];
                yi[bin] += xr[bin] * hi[bin] + xi[bin] * hr[bin];
            }
        }
        // the spectrum of a real signal: the upper half mirrors the lower (Nyquist bin stays 0)
        for bin in 1..B {
            yr[N - bin] = yr[bin];
            yi[N - bin] = -yi[bin];
        }
        yi[0] = 0.0;
        fft().run(&mut yr, &mut yi, true);
        let scale = gain / N as f32;
        for (o, &v) in output.iter_mut().zip(&yr[B..]) {
            *o = v * scale;
        }
    }
}

/// Builds a response in the hardware layout from time-domain samples, as
/// The title's responses were found to be laid out.
#[cfg(test)]
pub(super) fn layout(ir: &[f32]) -> Vec<f32> {
    // one window more than the response has blocks: its first half holds the last block
    let blocks = ir.len().div_ceil(B) + 1;
    let mut out = vec![0f32; (blocks + 1) * N];
    for k in 0..blocks {
        let mut re = [0f32; N];
        let mut im = [0f32; N];
        for (i, r) in re.iter_mut().enumerate() {
            let t = (k * B + i) as isize - B as isize;
            if t >= 0 && (t as usize) < ir.len() {
                *r = ir[t as usize];
            }
        }
        fft().run(&mut re, &mut im, false);
        for bin in 0..B {
            out[k * N + 2 * bin] = re[bin];
            out[k * N + 2 * bin + 1] = if bin == 0 { 0.0 } else { im[bin] };
        }
    }
    out[blocks * N] = f32::from_bits(TRAILER);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_a_direct_convolution_across_blocks() {
        let ir: Vec<f32> = (0..2500).map(|i| ((i * 37 % 101) as f32 - 50.0) / 400.0 * (-(i as f32) / 900.0).exp()).collect();
        let mut c = Convolver::new(&layout(&ir)).unwrap();
        let input: Vec<f32> = (0..B * 5).map(|i| ((i * 13 % 29) as f32 - 14.0) / 20.0).collect();
        let mut got = vec![0f32; B * 5];
        for (i, o) in input.chunks(B).zip(got.chunks_mut(B)) {
            c.process(i, o, 1.0);
        }
        for n in 0..B * 5 {
            let want: f32 = (0..=n).filter(|&m| n - m < ir.len()).map(|m| input[m] * ir[n - m]).sum();
            assert!((got[n] - want).abs() < 2e-3, "sample {n}: {} vs {want}", got[n]);
        }
    }

    /// Two convolvers for the same response, the plain one and [`fast`]'s.
    fn both(ir: &[f32]) -> [Convolver; 2] {
        [false, true].map(|fast| Convolver::with(ir, fast).unwrap())
    }

    struct Noise(u64);

    impl Noise {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn unit(&mut self) -> f32 {
            (self.next() >> 40) as f32 / (1u64 << 23) as f32 - 1.0
        }
    }

    /// mac: `WINMAC_DSP_FAST` changes no bit, whatever the response's length,
    /// for loud, quiet, silent, sparse and broken blocks, zeros' signs included.
    #[test]
    fn the_fast_way_gives_the_same_bits() {
        let mut noise = Noise(0x2545_f491_4f6c_dd1d);
        let (mut blocks, mut loud, mut minus) = (0, 0, 0);
        for (run, len) in [1usize, 700, 1024, 1025, 3000, 4096, 5000, 9000, 20_000, 48_000].into_iter().enumerate() {
            let ir: Vec<f32> = (0..len).map(|i| noise.unit() * (-(i as f32) / 6000.0).exp()).collect();
            let ir = if run % 3 == 2 {
                // Not the transform of anything: bins as random as they come.
                (0..(len / B + 2) * N).map(|_| noise.unit() * 30.0).collect()
            } else {
                layout(&ir)
            };
            let [mut plain, mut fast] = both(&ir);
            for block in 0..60 {
                let kind = noise.next() >> 32 & 15;
                let size = [1.0, 1e-3, 1e-20, 1e-38, 1e-42, 100.0][(noise.next() >> 30) as usize % 6];
                let input: Vec<f32> = (0..B)
                    .map(|i| match kind {
                        0 | 1 => 0.0,
                        2 => -0.0,
                        3 => f32::NAN,
                        4 => if i == block * 17 % B { 1.0 } else { 0.0 },
                        5 => if i % 7 == 0 { f32::INFINITY } else { noise.unit() },
                        6 => if i > 900 { noise.unit() } else { -0.0 },
                        7 => (i as f32 * 0.05).sin(),
                        8 => 1.0,
                        _ => noise.unit() * size,
                    })
                    .collect();
                let gain = [2.0, 0.0, -1.0, 0.37][(noise.next() >> 33) as usize % 4];
                let (mut want, mut got) = (vec![7.0f32; B], vec![9.0f32; B]);
                plain.process(&input, &mut want, gain);
                fast.process(&input, &mut got, gain);
                for (i, (w, g)) in want.iter().zip(&got).enumerate() {
                    assert_eq!(w.to_bits(), g.to_bits(), "{len} samples, block {block} (kind {kind}), sample {i}: {w:e}, {g:e}");
                }
                let newest = plain.x_re[plain.head * B..][..B].iter().zip(&plain.x_im[plain.head * B..][..B]);
                for ((re, im), (r, i)) in newest.zip(fast.fast.as_ref().unwrap().bins(0)) {
                    assert_eq!((re.to_bits(), im.to_bits()), (r.to_bits(), i.to_bits()));
                }
                blocks += 1;
                loud += usize::from(want.iter().any(|v| v.abs() > 1e-4));
                minus += want.iter().filter(|v| v.to_bits() == 1 << 31).count();
            }
        }
        println!("{blocks} blocks, {loud} of them loud, {minus} samples of -0");
        assert!(loud * 3 > blocks);
    }

    /// mac: `WINMAC_DSP_FAST=check` leaves the output as it is, finds the two
    /// ways alike, and notices when they are not.
    #[test]
    fn a_twin_checks_the_blocks() {
        use crate::modules::apu::check::REVERB;
        let mut noise = Noise(0x2545_f491_4f6c_dd1d);
        let ir = layout(&(0..3000).map(|_| noise.unit()).collect::<Vec<_>>());
        let [mut plain, twin] = both(&ir);
        let [mut checked, _] = both(&ir);
        checked.twin = Some(Box::new(twin));
        let before = REVERB.so_far();
        for block in 0..20 {
            let input: Vec<f32> = (0..B).map(|_| if block % 6 == 5 { 0.0 } else { noise.unit() }).collect();
            let (mut want, mut got) = (vec![7.0f32; B], vec![9.0f32; B]);
            if block == 19 {
                // Another response.
                checked.twin.as_mut().unwrap().fast = Some(fast::Windows::new(&vec![1.0; 4 * B], &vec![0.0; 4 * B]));
            }
            plain.process(&input, &mut want, 0.5);
            checked.process(&input, &mut got, 0.5);
            assert!(want.iter().zip(&got).all(|(a, b)| a.to_bits() == b.to_bits()));
            let now = REVERB.so_far();
            assert_eq!((now.0 - before.0, now.1 - before.1), (block + 1, u64::from(block == 19)));
        }
    }

    /// `the_cost_of_a_block --ignored --nocapture`: what a block costs each way.
    #[test]
    #[ignore]
    fn the_cost_of_a_block() {
        let mut noise = Noise(0x9e37_79b9_7f4a_7c15);
        let input: Vec<f32> = (0..B).map(|_| noise.unit()).collect();
        for parts in [1, 4, 8, 16, 24, 32, 48, 64, 96] {
            let ir: Vec<f32> = (0..(parts - 1).max(1) * B).map(|_| noise.unit() * 0.1).collect();
            let mut out = vec![0f32; B];
            let mut low = [f64::MAX; 2];
            let mut pair = both(&layout(&ir));
            for _ in 0..12 {
                for (low, c) in low.iter_mut().zip(&mut pair) {
                    let t = std::time::Instant::now();
                    for _ in 0..200 {
                        c.process(std::hint::black_box(&input), &mut out, 2.0);
                        std::hint::black_box(&mut out);
                    }
                    *low = low.min(t.elapsed().as_secs_f64() * 1e6 / 200.0);
                }
            }
            println!("{:3} windows: {:6.1} -> {:6.1} us per block ({:.1} times as fast)", pair[0].parts, low[0], low[1], low[0] / low[1]);
        }
    }

    #[test]
    fn a_silent_ring_gives_silence() {
        let mut c = Convolver::new(&layout(&[1.0, 0.5])).unwrap();
        let mut out = vec![1f32; B];
        for _ in 0..4 {
            c.process(&[0.0; B], &mut out, 1.0);
        }
        assert!(out.iter().all(|&v| v == 0.0));
    }
}
