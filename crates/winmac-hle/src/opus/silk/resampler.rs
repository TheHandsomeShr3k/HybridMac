//! The resampler behind SILK, from its internal rate to the output's: a
//! doubling all-pass filter and, where that is not all, an interpolation with
//! eight taps on top. libopus's arithmetic in whole numbers, so exact however
//! it is grouped; here four interpolated samples are made at a time.
use crate::opus::silk::macros::*;

const UP2_HQ_0: [i32; 3] = [1746, 14986, 39083 - 65536];
const UP2_HQ_1: [i32; 3] = [6854, 25769, 55542 - 65536];

const FRAC_FIR_12: [[i16; 4]; 12] = [
    [189, -600, 617, 30567],
    [117, -159, -1070, 29704],
    [52, 221, -2392, 28276],
    [-4, 529, -3350, 26341],
    [-48, 758, -3956, 23973],
    [-80, 905, -4235, 21254],
    [-99, 972, -4222, 18278],
    [-107, 967, -3957, 15143],
    [-103, 896, -3487, 11950],
    [-91, 773, -2865, 8798],
    [-71, 611, -2143, 5784],
    [-46, 425, -1375, 2996],
];

const MAX_BATCH_MS: i32 = 10;
/// Input samples of a batch at 16 kHz, the highest internal rate.
const MAX_BATCH: usize = 16 * MAX_BATCH_MS as usize;
const ORDER: usize = 8;

/// A batch at twice its rate behind the taps' history, see
/// [`SilkResampler::process`]; nothing in it outlives a call.
pub type ResamplerScratch = [i16; 2 * MAX_BATCH + ORDER];

/// The eight taps of each fractional phase in the order of the samples they
/// are for.
static TAPS: [[i16; ORDER]; 12] = {
    let mut taps = [[0i16; ORDER]; 12];
    let mut phase = 0;
    while phase < 12 {
        let mut i = 0;
        while i < 4 {
            taps[phase][i] = FRAC_FIR_12[phase][i];
            taps[phase][7 - i] = FRAC_FIR_12[11 - phase][i];
            i += 1;
        }
        phase += 1;
    }
    taps
};

const DELAY_MATRIX_DEC: [[i8; 6]; 3] =
    [[4, 0, 2, 0, 0, 0], [0, 9, 4, 7, 4, 4], [0, 3, 12, 7, 7, 7]];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResamplerMode {
    Copy,
    Up2HQ,
    IirFir,
}

#[derive(Clone)]
pub struct SilkResampler {
    s_iir: [i32; 6],
    s_fir: [i16; ORDER],
    delay_buf: [i16; 16],
    input_delay: i32,
    fs_in_khz: i32,
    fs_out_khz: i32,
    batch_size: i32,
    inv_ratio_q16: i32,
    mode: ResamplerMode,
}

impl Default for SilkResampler {
    fn default() -> Self {
        Self {
            s_iir: [0; 6],
            s_fir: [0; ORDER],
            delay_buf: [0; 16],
            input_delay: 0,
            fs_in_khz: 0,
            fs_out_khz: 0,
            batch_size: 0,
            inv_ratio_q16: 0,
            mode: ResamplerMode::Copy,
        }
    }
}

fn rate_id(rate_hz: i32) -> usize {
    match rate_hz {
        8000 => 0,
        12000 => 1,
        16000 => 2,
        24000 => 3,
        48000 => 4,
        _ => 5,
    }
}

impl SilkResampler {
    pub fn init(&mut self, fs_hz_in: i32, fs_hz_out: i32) -> i32 {
        *self = Self::default();

        let in_id = rate_id(fs_hz_in);
        let out_id = rate_id(fs_hz_out);
        if in_id > 2 || out_id > 5 {
            return -1;
        }

        self.input_delay = DELAY_MATRIX_DEC[in_id][out_id] as i32;
        self.fs_in_khz = fs_hz_in / 1000;
        self.fs_out_khz = fs_hz_out / 1000;
        self.batch_size = self.fs_in_khz * MAX_BATCH_MS;

        self.mode = if fs_hz_out == fs_hz_in {
            ResamplerMode::Copy
        } else if fs_hz_out == fs_hz_in * 2 {
            ResamplerMode::Up2HQ
        } else {
            ResamplerMode::IirFir
        };

        let up2x = (self.mode == ResamplerMode::IirFir) as i32;
        self.inv_ratio_q16 = ((((fs_hz_in as i64) << (14 + up2x)) / fs_hz_out as i64) << 2) as i32;
        while silk_smulww(self.inv_ratio_q16, fs_hz_out) < (fs_hz_in << up2x) {
            self.inv_ratio_q16 += 1;
        }
        0
    }

    /// Output samples `process` will write for `in_len` input samples, `None`
    /// before [`Self::init`].
    fn output_len(&self, in_len: usize) -> Option<usize> {
        if self.fs_in_khz <= 0 || self.fs_out_khz <= 0 {
            return None;
        }
        Some(match self.mode {
            ResamplerMode::Copy => in_len,
            ResamplerMode::Up2HQ => in_len * 2,
            ResamplerMode::IirFir => in_len * self.fs_out_khz as usize / self.fs_in_khz as usize,
        })
    }

    /// Resample `input` into `out`, returning 0 on success and -1 if the call
    /// is inconsistent, which leaves `out` as it was.
    ///
    /// The length checks are load-bearing, not defensive padding: the decoder
    /// derives `out`'s length from the *packet's* declared bandwidth, so a
    /// malformed packet can disagree with how this resampler was configured.
    pub fn process(
        &mut self,
        out: &mut [i16],
        input: &[i16],
        scratch: &mut ResamplerScratch,
    ) -> i32 {
        let (khz_in, khz_out) = (self.fs_in_khz as usize, self.fs_out_khz as usize);
        if input.len() < khz_in {
            return -1;
        }
        match self.output_len(input.len()) {
            Some(need) if out.len() >= need && out.len() >= khz_out => {}
            _ => return -1,
        }

        // A millisecond out of the delay buffer, the rest straight from the
        // input but for the last `delay` samples, which wait for the next call.
        let delay = self.input_delay as usize;
        let (head, rest) = input.split_at(khz_in - delay);
        let mut first = self.delay_buf;
        first[delay..khz_in].copy_from_slice(head);
        let first = &first[..khz_in];
        let (rest, tail) = rest.split_at(input.len() - khz_in);

        match self.mode {
            ResamplerMode::Copy => {
                out[..khz_in].copy_from_slice(first);
                out[khz_out..khz_out + rest.len()].copy_from_slice(rest);
            }
            ResamplerMode::Up2HQ => {
                up2_hq(&mut self.s_iir, &mut out[..2 * khz_in], first);
                up2_hq(
                    &mut self.s_iir,
                    &mut out[khz_out..khz_out + 2 * rest.len()],
                    rest,
                );
            }
            ResamplerMode::IirFir => {
                let done = self.iir_fir(out, first, scratch);
                self.iir_fir(&mut out[done..], rest, scratch);
            }
        }
        self.delay_buf[..delay].copy_from_slice(tail);
        0
    }

    /// Resample one contiguous stretch to the front of `out`, returning how
    /// many samples that were.
    fn iir_fir(&mut self, out: &mut [i16], input: &[i16], scratch: &mut ResamplerScratch) -> usize {
        let mut done = 0;
        for input in input.chunks(self.batch_size as usize) {
            let n = input.len();
            scratch[..ORDER].copy_from_slice(&self.s_fir);
            up2_hq(&mut self.s_iir, &mut scratch[ORDER..ORDER + 2 * n], input);

            let end = (n as i32) << 17;
            let step = self.inv_ratio_q16;
            let wanted = ((end + step - 1) / step) as usize;
            let out = &mut out[done..];
            let wanted = wanted.min(out.len());
            interpolate(&mut out[..wanted], scratch, step);
            done += wanted;

            self.s_fir.copy_from_slice(&scratch[2 * n..2 * n + ORDER]);
        }
        done
    }
}

/// A sample for every `step` (16 bits behind the point) of `buf`.
fn interpolate(out: &mut [i16], buf: &ResamplerScratch, step: i32) {
    assert!(step > 0 && (out.len() as i64 - 1) * (step as i64) < ((2 * MAX_BATCH) as i64) << 16);
    // The window of the sample at `at` and its taps. SAFETY: `at` is no more
    // than the last sample's, so by the assertion the window ends inside
    // `buf`, and a phase is below twelve by its making.
    let window = |at: i32| unsafe {
        let taps = TAPS.get_unchecked((((at & 0xFFFF) * 12) >> 16) as usize);
        (buf.as_ptr().add((at >> 16) as usize), taps.as_ptr())
    };
    let mut at = 0;
    let mut out = out;
    #[cfg(target_arch = "x86_64")]
    {
        use crate::opus::x86_intrinsics::*;
        let (fours, rest) = out.as_chunks_mut::<4>();
        for four in fours {
            // SAFETY: eight samples behind each window and eight taps, as said
            // there; SSE2 belongs to the architecture.
            unsafe {
                let sums = |at: i32| {
                    let (samples, taps) = window(at);
                    _mm_madd_epi16(
                        _mm_loadu_si128(samples.cast()),
                        _mm_loadu_si128(taps.cast()),
                    )
                };
                let (a, b) = (sums(at), sums(at + step));
                let (c, d) = (sums(at + 2 * step), sums(at + 3 * step));
                let ab = _mm_add_epi32(_mm_unpacklo_epi32(a, b), _mm_unpackhi_epi32(a, b));
                let cd = _mm_add_epi32(_mm_unpacklo_epi32(c, d), _mm_unpackhi_epi32(c, d));
                let sum = _mm_add_epi32(_mm_unpacklo_epi64(ab, cd), _mm_unpackhi_epi64(ab, cd));
                let rounded = _mm_srai_epi32::<1>(_mm_add_epi32(
                    _mm_srai_epi32::<14>(sum),
                    _mm_set1_epi32(1),
                ));
                _mm_storel_epi64(four.as_mut_ptr().cast(), _mm_packs_epi32(rounded, rounded));
            }
            at += 4 * step;
        }
        out = rest;
    }
    #[cfg(any(target_arch = "aarch64", target_arch = "arm64ec"))]
    {
        use core::arch::aarch64::*;
        let (fours, rest) = out.as_chunks_mut::<4>();
        for four in fours {
            // SAFETY: as above; NEON belongs to the architecture.
            unsafe {
                let sums = |at: i32| {
                    let (samples, taps) = window(at);
                    let (s, t) = (vld1q_s16(samples.cast()), vld1q_s16(taps.cast()));
                    vmlal_high_s16(vmull_s16(vget_low_s16(s), vget_low_s16(t)), s, t)
                };
                let (a, b) = (sums(at), sums(at + step));
                let (c, d) = (sums(at + 2 * step), sums(at + 3 * step));
                let sum = vpaddq_s32(vpaddq_s32(a, b), vpaddq_s32(c, d));
                // `silk_rshift_round(sum, 15)` and `silk_sat16`.
                vst1_s16(four.as_mut_ptr(), vqrshrn_n_s32::<15>(sum));
            }
            at += 4 * step;
        }
        out = rest;
    }
    for out in out {
        let (samples, taps) = window(at);
        // SAFETY: as above.
        let sum = (0..ORDER).fold(0i32, |sum, j| unsafe {
            sum.wrapping_add(*samples.add(j) as i32 * *taps.add(j) as i32)
        });
        *out = silk_sat16(silk_rshift_round(sum, 15)) as i16;
        at += step;
    }
}

/// Twice the samples through two chains of three all-pass sections, one for
/// the even samples and one for the odd.
fn up2_hq(s: &mut [i32; 6], out: &mut [i16], input: &[i16]) {
    let [mut a0, mut a1, mut a2, mut b0, mut b1, mut b2] = *s;
    #[inline(always)]
    fn section(state: &mut i32, x: i32, by: impl Fn(i32) -> i32) -> i32 {
        let part = by(x.wrapping_sub(*state));
        let y = state.wrapping_add(part);
        *state = x.wrapping_add(part);
        y
    }
    for (out, &x) in out.as_chunks_mut::<2>().0.iter_mut().zip(input) {
        let x = (x as i32) << 10;
        let y = section(&mut a0, x, |d| silk_smulwb(d, UP2_HQ_0[0]));
        let y = section(&mut a1, y, |d| silk_smulwb(d, UP2_HQ_0[1]));
        let y = section(&mut a2, y, |d| silk_smlawb(d, d, UP2_HQ_0[2]));
        out[0] = silk_sat16(silk_rshift_round(y, 10)) as i16;
        let y = section(&mut b0, x, |d| silk_smulwb(d, UP2_HQ_1[0]));
        let y = section(&mut b1, y, |d| silk_smulwb(d, UP2_HQ_1[1]));
        let y = section(&mut b2, y, |d| silk_smlawb(d, d, UP2_HQ_1[2]));
        out[1] = silk_sat16(silk_rshift_round(y, 10)) as i16;
    }
    *s = [a0, a1, a2, b0, b1, b2];
}
