//! CELT layer, the music half of Opus (RFC 6716 §4.3), decoding only.
pub(crate) mod bands;
pub(crate) mod lpc;
pub(crate) mod mdct;
pub(crate) mod modes;
pub(crate) mod pitch;
#[cfg(any(target_arch = "aarch64", target_arch = "arm64ec"))]
mod exp2;
pub(crate) mod pvq;
pub(crate) mod quant_bands;
pub(crate) mod rate;

use crate::opus::celt::bands::{BandScratch, SPREAD_NORMAL, denormalise_bands, log2amp, quant_all_bands};
use crate::opus::celt::modes::{CeltMode, SPREAD_ICDF, TAPSET_ICDF, TF_SELECT_TABLE, TRIM_ICDF};
use crate::opus::celt::quant_bands::{
    unquant_coarse_energy, unquant_energy_finalise, unquant_fine_energy,
};
use crate::opus::celt::rate::clt_compute_allocation;
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64", target_arch = "arm64ec"))]
use crate::opus::cpu_features::FeatureCache;
use crate::opus::lanes::F4;
use crate::opus::range_coder::BITRES;
use crate::opus::range_coder::RangeCoder;

/// Runtime CPU-feature gates for the x86 kernels in this layer.
///
/// A dispatch test must name *every* feature the kernel it guards declares in
/// its `#[target_feature]` list. Testing only `avx` before calling a function
/// declared `avx,fma` runs FMA instructions on AVX-without-FMA hardware
/// (Sandy Bridge, Ivy Bridge), which is undefined behaviour. Routing the
/// combined tests through these two helpers keeps the guard and the kernel it
/// guards from drifting apart.
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64", target_arch = "arm64ec"))]
#[inline]
pub(crate) fn have_avx_fma() -> bool {
    static CACHE: FeatureCache = FeatureCache::new();
    CACHE.get(|| {
        crate::opus::has!("avx") && crate::opus::has!("fma")
    })
}

/// Companion to [`have_avx_fma`] for kernels declared `avx2,fma`, all of
/// which are x86-64 only.
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64", target_arch = "arm64ec"))]
#[inline]
pub(crate) fn have_avx2_fma() -> bool {
    static CACHE: FeatureCache = FeatureCache::new();
    CACHE.get(|| {
        crate::opus::has!("avx2") && crate::opus::has!("fma")
    })
}

/// Decoder history buffer, libopus `DEC_PITCH_BUF_SIZE` (modes.h). It holds the
/// last frame plus a full `COMBFILTER_MAXPERIOD` of postfilter history, and it
/// doubles as the window the packet-loss concealment searches for a pitch
/// period — so its size is not free to choose. A larger buffer would hand the
/// concealment a longer search window than the reference and let it settle on a
/// different lag.
const DECODE_BUFFER_SIZE: usize = 2048;
/// CELT packet-loss-concealment constants (celt_decoder.c).
const PLC_LPC_ORDER: usize = 24;
const PLC_PITCH_LAG_MAX: usize = 720;
const PLC_PITCH_LAG_MIN: usize = 100;

/// What the decoder produced for the previous frame (celt_decoder.c:67). The
/// concealment reads it to decide whether it is starting a burst — and so has to
/// search for a pitch period and fit an LPC filter — or continuing one, where it
/// reuses both and fades. A plain "consecutive losses" counter cannot express
/// `FRAME_NONE`, which is a fresh decoder rather than a run of losses.
const FRAME_NONE: i32 = 0;
const FRAME_NORMAL: i32 = 1;
const FRAME_PLC_NOISE: i32 = 2;
const FRAME_PLC_PERIODIC: i32 = 3;

/// A burst this long stops being extrapolated from the last pitch period and
/// becomes shaped noise instead: 40 units of 2.5 ms, i.e. 100 ms
/// (celt_decoder.c:724). Counting *duration* rather than lost frames is what
/// makes the switch happen at the same place whatever the frame size is.
const PLC_NOISE_AFTER: i32 = 40;

fn tf_decode(
    start: usize,
    end: usize,
    is_transient: bool,
    tf_res: &mut [i32],
    lm: i32,
    rc: &mut RangeCoder,
) {
    let mut curr = 0;
    let mut tf_changed = 0;
    let mut logp = if is_transient { 2 } else { 4 };
    let budget = rc.storage as i32 * 8;
    let mut tell = rc.tell();

    let tf_select_rsv = if lm > 0 && tell + logp < budget { 1 } else { 0 };
    let budget = budget - tf_select_rsv;

    for tf_res_i in tf_res[start..end].iter_mut() {
        if tell + logp <= budget {
            curr ^= if rc.decode_bit_logp(logp as u32) {
                1
            } else {
                0
            };
            tell = rc.tell();
            tf_changed |= curr;
        }
        *tf_res_i = curr;
        logp = if is_transient { 4 } else { 5 };
    }

    let mut tf_select = 0;
    let _budget = budget + tf_select_rsv;
    if tf_select_rsv > 0
        && TF_SELECT_TABLE[lm as usize][4 * (is_transient as usize) + (tf_changed as usize)]
            != TF_SELECT_TABLE[lm as usize][4 * (is_transient as usize) + 2 + (tf_changed as usize)]
    {
        tf_select = if rc.decode_bit_logp(1) { 1 } else { 0 };
    }

    for tf_res_i in tf_res[start..end].iter_mut() {
        *tf_res_i = TF_SELECT_TABLE[lm as usize]
            [4 * (is_transient as usize) + 2 * (tf_select as usize) + (*tf_res_i as usize)]
            as i32;
    }
}

const COMBFILTER_MINPERIOD: usize = 15;
const COMBFILTER_MAXPERIOD: usize = 1024;

const PREFILTER_GAINS: [[f32; 3]; 3] = [
    [0.306_640_6, 0.217_041, 0.129_638_7],
    [0.463_867_2, 0.268_066_4, 0.0],
    [0.799_804_7, 0.100_097_7, 0.0],
];

fn comb_filter_const(
    y: &mut [f32],
    x: &[f32],
    y_idx: usize,
    x_idx: usize,
    t: usize,
    n: usize,
    g10: f32,
    g11: f32,
    g12: f32,
) {
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64", target_arch = "arm64ec"))]
    unsafe {
        if have_avx_fma() {
            comb_filter_const_avx(y, x, y_idx, x_idx, t, n, g10, g11, g12);
            return;
        }
    }
    #[cfg(any(target_arch = "aarch64", target_arch = "arm64ec", all(target_arch = "x86_64", target_feature = "sse")))]
    unsafe {
        comb_filter_const_sse(y, x, y_idx, x_idx, t, n, g10, g11, g12);
        #[allow(clippy::needless_return)]
        return;
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "arm64ec", all(target_arch = "x86_64", target_feature = "sse"))))]
    {
        comb_filter_const_scalar(y, x, y_idx, x_idx, t, n, g10, g11, g12);
    }
}

#[inline]
#[allow(dead_code)]
fn comb_filter_const_scalar(
    y: &mut [f32],
    x: &[f32],
    y_idx: usize,
    x_idx: usize,
    t: usize,
    n: usize,
    g10: f32,
    g11: f32,
    g12: f32,
) {
    let mut x1;
    let mut x2;
    let mut x3;
    let mut x4;
    let mut x0;

    x4 = x[x_idx - t - 2];
    x3 = x[x_idx - t - 1];
    x2 = x[x_idx - t];
    x1 = x[x_idx - t + 1];

    for i in 0..n {
        x0 = x[x_idx + i - t + 2];
        y[y_idx + i] = x[x_idx + i] + g10 * x2 + g11 * (x1 + x3) + g12 * (x0 + x4);
        x4 = x3;
        x3 = x2;
        x2 = x1;
        x1 = x0;
    }
}

#[cfg(any(target_arch = "aarch64", target_arch = "arm64ec", all(target_arch = "x86_64", target_feature = "sse")))]
#[inline(always)]
#[allow(unsafe_op_in_unsafe_fn)]
unsafe fn comb_filter_const_sse(
    y: &mut [f32],
    x: &[f32],
    y_idx: usize,
    x_idx: usize,
    t: usize,
    n: usize,
    g10: f32,
    g11: f32,
    g12: f32,
) {
    use crate::opus::x86_intrinsics::*;

    let g10v = _mm_set1_ps(g10);
    let g11v = _mm_set1_ps(g11);
    let g12v = _mm_set1_ps(g12);

    // The taps reach two samples either side of the period, so the kernel
    // reads `x[x_idx - t - 2 .. x_idx + n]` and writes `y[y_idx .. y_idx + n]`.
    // Naming both spans is what keeps the pointer walk below inside the
    // buffers; nothing else here ties `n`, `t` and the indices to the lengths
    // this function was handed.
    assert!(
        t >= 2,
        "comb filter period {t} is shorter than the tap reach"
    );
    let xspan = &x[x_idx - t - 2..x_idx + n];
    let xbase = xspan.as_ptr().add(t + 2);
    let ybase = y[y_idx..y_idx + n].as_mut_ptr();
    let mut x0v = _mm_loadu_ps(xbase.sub(t + 2));

    let mut i = 0;
    while i + 4 <= n {
        let x4v = _mm_loadu_ps(xbase.add(i).sub(t - 2));

        let x2v = _mm_shuffle_ps(x0v, x4v, 0x4e);

        let x1v = _mm_shuffle_ps(x0v, x2v, 0x99);

        let x3v = _mm_shuffle_ps(x2v, x4v, 0x99);

        let xi = _mm_loadu_ps(xbase.add(i));

        let mut yi = xi;
        yi = _mm_add_ps(yi, _mm_mul_ps(g10v, x2v));
        let yi2 = _mm_add_ps(
            _mm_mul_ps(g11v, _mm_add_ps(x3v, x1v)),
            _mm_mul_ps(g12v, _mm_add_ps(x4v, x0v)),
        );
        yi = _mm_add_ps(yi, yi2);
        _mm_storeu_ps(ybase.add(i), yi);

        x0v = x4v;
        i += 4;
    }

    let x0v_arr: [f32; 4] = std::mem::transmute(x0v);
    let mut sx4 = x0v_arr[0];
    let mut sx3 = x0v_arr[1];
    let mut sx2 = x0v_arr[2];
    let mut sx1 = x0v_arr[3];

    while i < n {
        let sx0 = x[x_idx + i - t + 2];
        y[y_idx + i] = x[x_idx + i] + g10 * sx2 + g11 * (sx1 + sx3) + g12 * (sx0 + sx4);
        sx4 = sx3;
        sx3 = sx2;
        sx2 = sx1;
        sx1 = sx0;
        i += 1;
    }
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64", target_arch = "arm64ec"))]
#[cfg_attr(target_arch = "x86_64", target_feature(enable = "avx,fma"))]
#[allow(unsafe_op_in_unsafe_fn)]
unsafe fn comb_filter_const_avx(
    y: &mut [f32],
    x: &[f32],
    y_idx: usize,
    x_idx: usize,
    t: usize,
    n: usize,
    g10: f32,
    g11: f32,
    g12: f32,
) {
    use crate::opus::x86_intrinsics::*;

    let g10v = _mm256_set1_ps(g10);
    let g11v = _mm256_set1_ps(g11);
    let g12v = _mm256_set1_ps(g12);

    // The taps reach two samples either side of the period, so the kernel
    // reads `x[x_idx - t - 2 .. x_idx + n]` and writes `y[y_idx .. y_idx + n]`.
    // Naming both spans is what keeps the pointer walk below inside the
    // buffers; nothing else here ties `n`, `t` and the indices to the lengths
    // this function was handed.
    assert!(
        t >= 2,
        "comb filter period {t} is shorter than the tap reach"
    );
    let xspan = &x[x_idx - t - 2..x_idx + n];
    let xbase = xspan.as_ptr().add(t + 2);
    let ybase = y[y_idx..y_idx + n].as_mut_ptr();

    let mut i = 0;

    while i + 16 <= n {
        let xi_a = _mm256_loadu_ps(xbase.add(i));
        let x0_a = _mm256_loadu_ps(xbase.add(i).sub(t + 2));
        let x4_a = _mm256_loadu_ps(xbase.add(i).sub(t - 2));

        let x2_a = _mm256_loadu_ps(xbase.add(i).sub(t));
        let x1x3_a = _mm256_add_ps(
            _mm256_loadu_ps(xbase.add(i).sub(t + 1)),
            _mm256_loadu_ps(xbase.add(i).sub(t - 1)),
        );
        let x0x4_a = _mm256_add_ps(x0_a, x4_a);

        let mut yi_a = xi_a;
        yi_a = _mm256_fmadd_ps(g10v, x2_a, yi_a);
        yi_a = _mm256_fmadd_ps(g11v, x1x3_a, yi_a);
        yi_a = _mm256_fmadd_ps(g12v, x0x4_a, yi_a);
        _mm256_storeu_ps(ybase.add(i), yi_a);

        let j = i + 8;
        let xi_b = _mm256_loadu_ps(xbase.add(j));
        let x0_b = _mm256_loadu_ps(xbase.add(j).sub(t + 2));
        let x4_b = _mm256_loadu_ps(xbase.add(j).sub(t - 2));
        let x2_b = _mm256_loadu_ps(xbase.add(j).sub(t));
        let x1x3_b = _mm256_add_ps(
            _mm256_loadu_ps(xbase.add(j).sub(t + 1)),
            _mm256_loadu_ps(xbase.add(j).sub(t - 1)),
        );
        let x0x4_b = _mm256_add_ps(x0_b, x4_b);

        let mut yi_b = xi_b;
        yi_b = _mm256_fmadd_ps(g10v, x2_b, yi_b);
        yi_b = _mm256_fmadd_ps(g11v, x1x3_b, yi_b);
        yi_b = _mm256_fmadd_ps(g12v, x0x4_b, yi_b);
        _mm256_storeu_ps(ybase.add(j), yi_b);

        i += 16;
    }

    while i + 8 <= n {
        let xi = _mm256_loadu_ps(xbase.add(i));
        let x0 = _mm256_loadu_ps(xbase.add(i).sub(t + 2));
        let x4 = _mm256_loadu_ps(xbase.add(i).sub(t - 2));
        let x2 = _mm256_loadu_ps(xbase.add(i).sub(t));
        let x1x3 = _mm256_add_ps(
            _mm256_loadu_ps(xbase.add(i).sub(t + 1)),
            _mm256_loadu_ps(xbase.add(i).sub(t - 1)),
        );
        let x0x4 = _mm256_add_ps(x0, x4);

        let mut yi = xi;
        yi = _mm256_fmadd_ps(g10v, x2, yi);
        yi = _mm256_fmadd_ps(g11v, x1x3, yi);
        yi = _mm256_fmadd_ps(g12v, x0x4, yi);
        _mm256_storeu_ps(ybase.add(i), yi);

        i += 8;
    }

    if i + 4 <= n {
        comb_filter_const_sse_fma(y, x, y_idx + i, x_idx + i, t, n - i, g10, g11, g12);
        return;
    }

    let mut sx4 = x[x_idx + i - t - 2];
    let mut sx3 = x[x_idx + i - t - 1];
    let mut sx2 = x[x_idx + i - t];
    let mut sx1 = x[x_idx + i - t + 1];
    while i < n {
        let sx0 = x[x_idx + i - t + 2];
        y[y_idx + i] = x[x_idx + i] + g10 * sx2 + g11 * (sx1 + sx3) + g12 * (sx0 + sx4);
        sx4 = sx3;
        sx3 = sx2;
        sx2 = sx1;
        sx1 = sx0;
        i += 1;
    }
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64", target_arch = "arm64ec"))]
#[cfg_attr(target_arch = "x86_64", target_feature(enable = "avx,fma"))]
#[allow(unsafe_op_in_unsafe_fn)]
unsafe fn comb_filter_const_sse_fma(
    y: &mut [f32],
    x: &[f32],
    y_idx: usize,
    x_idx: usize,
    t: usize,
    n: usize,
    g10: f32,
    g11: f32,
    g12: f32,
) {
    use crate::opus::x86_intrinsics::*;

    let g10v = _mm_set1_ps(g10);
    let g11v = _mm_set1_ps(g11);
    let g12v = _mm_set1_ps(g12);

    // The taps reach two samples either side of the period, so the kernel
    // reads `x[x_idx - t - 2 .. x_idx + n]` and writes `y[y_idx .. y_idx + n]`.
    // Naming both spans is what keeps the pointer walk below inside the
    // buffers; nothing else here ties `n`, `t` and the indices to the lengths
    // this function was handed.
    assert!(
        t >= 2,
        "comb filter period {t} is shorter than the tap reach"
    );
    let xspan = &x[x_idx - t - 2..x_idx + n];
    let xbase = xspan.as_ptr().add(t + 2);
    let ybase = y[y_idx..y_idx + n].as_mut_ptr();
    let mut x0v = _mm_loadu_ps(xbase.sub(t + 2));

    let mut i = 0;
    while i + 4 <= n {
        let x4v = _mm_loadu_ps(xbase.add(i).sub(t - 2));
        let x2v = _mm_shuffle_ps(x0v, x4v, 0x4e);
        let x1v = _mm_shuffle_ps(x0v, x2v, 0x99);
        let x3v = _mm_shuffle_ps(x2v, x4v, 0x99);
        let xi = _mm_loadu_ps(xbase.add(i));

        let mut yi = xi;
        yi = _mm_fmadd_ps(g10v, x2v, yi);
        yi = _mm_fmadd_ps(g11v, _mm_add_ps(x1v, x3v), yi);
        yi = _mm_fmadd_ps(g12v, _mm_add_ps(x0v, x4v), yi);
        _mm_storeu_ps(ybase.add(i), yi);

        x0v = x4v;
        i += 4;
    }

    let x0v_arr: [f32; 4] = std::mem::transmute(x0v);
    let mut sx4 = x0v_arr[0];
    let mut sx3 = x0v_arr[1];
    let mut sx2 = x0v_arr[2];
    let mut sx1 = x0v_arr[3];
    while i < n {
        let sx0 = x[x_idx + i - t + 2];
        y[y_idx + i] = x[x_idx + i] + g10 * sx2 + g11 * (sx1 + sx3) + g12 * (sx0 + sx4);
        sx4 = sx3;
        sx3 = sx2;
        sx2 = sx1;
        sx1 = sx0;
        i += 1;
    }
}

fn comb_filter(
    y: &mut [f32],
    x: &[f32],
    y_idx: usize,
    x_idx: usize,
    t0: usize,
    t1: usize,
    n: usize,
    g0: f32,
    g1: f32,
    tapset0: i32,
    tapset1: i32,
    window: &[f32],
    overlap: usize,
) {
    if g0 == 0.0 && g1 == 0.0 {
        if x_idx != y_idx || !std::ptr::eq(x.as_ptr(), y.as_ptr()) {
            y[y_idx..y_idx + n].copy_from_slice(&x[x_idx..x_idx + n]);
        }
        return;
    }

    let t0 = t0.clamp(
        COMBFILTER_MINPERIOD,
        x_idx.saturating_sub(2).max(COMBFILTER_MINPERIOD),
    );
    let t1 = t1.clamp(
        COMBFILTER_MINPERIOD,
        x_idx.saturating_sub(2).max(COMBFILTER_MINPERIOD),
    );

    let g00 = g0 * PREFILTER_GAINS[tapset0 as usize][0];
    let g01 = g0 * PREFILTER_GAINS[tapset0 as usize][1];
    let g02 = g0 * PREFILTER_GAINS[tapset0 as usize][2];

    let g10 = g1 * PREFILTER_GAINS[tapset1 as usize][0];
    let g11 = g1 * PREFILTER_GAINS[tapset1 as usize][1];
    let g12 = g1 * PREFILTER_GAINS[tapset1 as usize][2];

    let mut x1 = x[x_idx - t1 + 1];
    let mut x2 = x[x_idx - t1];
    let mut x3 = x[x_idx - t1 - 1];
    let mut x4 = x[x_idx - t1 - 2];

    let mut inner_overlap = overlap;
    if g0 == g1 && t0 == t1 && tapset0 == tapset1 {
        inner_overlap = 0;
    }

    let mut i = 0;
    while i < inner_overlap && i < n {
        let x0 = x[x_idx + i - t1 + 2];
        let f = window[i] * window[i];
        y[y_idx + i] = x[x_idx + i]
            + (1.0 - f)
                * (g00 * x[x_idx + i - t0]
                    + g01 * (x[x_idx + i - t0 + 1] + x[x_idx + i - t0 - 1])
                    + g02 * (x[x_idx + i - t0 + 2] + x[x_idx + i - t0 - 2]))
            + f * (g10 * x2 + g11 * (x1 + x3) + g12 * (x0 + x4));

        x4 = x3;
        x3 = x2;
        x2 = x1;
        x1 = x0;
        i += 1;
    }

    if i < n {
        if g1 == 0.0 {
            y[y_idx + i..y_idx + n].copy_from_slice(&x[x_idx + i..x_idx + n]);
        } else {
            comb_filter_const(y, x, y_idx + i, x_idx + i, t1, n - i, g10, g11, g12);
        }
    }
}

/// libopus `prefilter_and_fold` (celt_decoder.c:576).
///
/// A concealed frame writes a whole MDCT window — frame plus overlap — into the
/// decode buffer and leaves the overlap tail *unfolded*, because it does not yet
/// know what the next frame will be. Whatever runs next, decode or concealment,
/// folds it first: the postfilter is undone over that tail (a negative gain,
/// since the decoder re-applies it after its own MDCT), and the result is
/// time-domain-alias-cancelled so it blends with the next frame's overlap-add
/// instead of stepping at the seam.
///
/// `n` is the *next* frame's length, and the tail sits at `DECODE_BUFFER_SIZE - n`
/// because the buffer has already been slid.
#[allow(clippy::too_many_arguments)]
fn prefilter_and_fold(
    decode_mem: &mut [f32],
    channels: usize,
    mem_size: usize,
    n: usize,
    window: &[f32],
    overlap: usize,
    period_old: usize,
    period: usize,
    gain_old: f32,
    gain: f32,
    tapset_old: i32,
    tapset: i32,
) {
    let mut etmp = [0.0f32; 120];
    for ch in 0..channels {
        let base = ch * mem_size + DECODE_BUFFER_SIZE - n;
        comb_filter(
            &mut etmp,
            decode_mem,
            0,
            base,
            period_old,
            period,
            overlap,
            -gain_old,
            -gain,
            tapset_old,
            tapset,
            &[],
            0,
        );
        for i in 0..overlap / 2 {
            decode_mem[base + i] =
                window[i] * etmp[overlap - 1 - i] + window[overlap - 1 - i] * etmp[i];
        }
    }
}

/// Added to the input rather than to the running sum, which keeps it off the
/// de-emphasis recursion's dependency chain. The reference makes the same note.
const VERY_SMALL: f32 = 1e-30f32;
/// `celt_decoder.c`'s `SIG2RES` for a float build: CELT carries the signal at
/// `CELT_SIG_SCALE`, and the caller wants it at unity.
const SIG2RES: f32 = 1.0 / 32768.0;

/// One channel of `celt_decoder.c`'s `deemphasis`: the de-emphasis recursion,
/// and the downsampling that follows it.
///
/// The recursion runs over every sample at 48 kHz whatever the output rate, and
/// only every `downsample`-th result reaches the caller. Which results those are
/// is decided outside the recursion, because `i % downsample` on a divisor the
/// compiler cannot see is an integer division per sample. The reference splits
/// the same way, into a `downsample == 1` loop and a second pass that picks
/// samples out of a scratch buffer.
///
/// The reference wraps each sum in `SATURATE(.., SIG_SAT)`, which `arch.h`
/// defines as the identity for a float build; see [`deemphasis_stereo`] for why
/// transcribing it anyway was worse than useless here.
///
/// `out` receives `input.len() / downsample` samples spaced `stride` apart, so a
/// caller can fill a planar buffer with `stride == 1` or interleave directly
/// with `stride == channels`. Returns the filter memory for the next frame.
fn deemphasis(
    input: &[f32],
    out: &mut [f32],
    stride: usize,
    downsample: usize,
    coef: f32,
    mem: f32,
) -> f32 {
    let mut m = mem;
    if downsample == 1 {
        // Each sum waits for the one before, so the time between them is what
        // this costs, and Rosetta makes that shorter for instructions on whole
        // vectors than for scalar ones, which have three lanes to look after.
        let (coef, small, scale) = (F4::all(coef), F4::all(VERY_SMALL), F4::all(SIG2RES));
        let mut sum = F4::one(m);
        for (o, &x) in out.iter_mut().step_by(stride).zip(input) {
            let val = F4::one(x).add(small).add(sum);
            sum = val.mul(coef);
            *o = val.mul(scale).first();
        }
        m = sum.first();
    } else {
        // The first sample of each group is the one the caller sees; the rest
        // only advance the filter. `chunks_exact` drops any partial group, as
        // the reference's `Nd = N/downsample` does.
        for (o, group) in out
            .iter_mut()
            .step_by(stride)
            .zip(input.chunks_exact(downsample))
        {
            let val = group[0] + VERY_SMALL + m;
            m = val * coef;
            *o = val * SIG2RES;
            for x in &group[1..] {
                m = (*x + VERY_SMALL + m) * coef;
            }
        }
    }
    m
}

/// Both channels of the de-emphasis recursion in one pass, at the output rate.
///
/// `celt_decoder.c`'s `deemphasis_stereo_simple`. Each output feeds the next
/// input, so one channel on its own runs at the latency of the filter rather
/// than the throughput of the machine, and the processor spends most of the loop
/// waiting. The two channels are independent, so interleaving them lets one fill
/// the other's stalls; that is the whole reason the reference keeps a separate
/// routine for the case, and stereo at the output rate is the common one.
///
/// The reference's `SATURATE(x, SIG_SAT)` is the identity in a float build
/// (`arch.h`), so it is absent here. Transcribing it cost more than the dead
/// work suggests: a `clamp` between the add and the multiply lands *on* the
/// recursion's dependency chain and roughly doubles its length. Measured
/// against libopus on fullband stereo, dropping it alone took 3.5 us off a
/// 47.9 us frame.
fn deemphasis_stereo(left: &[f32], right: &[f32], out: &mut [f32], coef: f32, mem: &mut [f32]) {
    // See `deemphasis` for why these are vectors, here with two lanes in use.
    let (coef, small, scale) = (F4::all(coef), F4::all(VERY_SMALL), F4::all(SIG2RES));
    let mut sum = F4::of([mem[0], mem[1], 0.0, 0.0]);
    for ((frame, &x0), &x1) in out.as_chunks_mut::<2>().0.iter_mut().zip(left).zip(right) {
        let val = F4::zip(F4::one(x0), F4::one(x1)).0.add(small).add(sum);
        sum = val.mul(coef);
        val.mul(scale).store_half(frame);
    }
    let mut last = [0.0; 2];
    sum.store_half(&mut last);
    mem[..2].copy_from_slice(&last);
}

/// In-place comb filter: buf[y_idx..y_idx+n] is both input and output.
/// Reference samples at buf[y_idx + i - T + offset] may already be filtered
/// if T < i, matching C libopus's in-place comb_filter(out, out, ...) behavior.
fn comb_filter_inplace(
    buf: &mut [f32],
    y_idx: usize,
    t0: usize,
    t1: usize,
    n: usize,
    g0: f32,
    g1: f32,
    tapset0: i32,
    tapset1: i32,
    window: &[f32],
    overlap: usize,
) {
    if g0 == 0.0 && g1 == 0.0 {
        // nothing to do; buf[y_idx..] already holds the input
        return;
    }

    let t0 = t0.clamp(COMBFILTER_MINPERIOD, y_idx - 2);
    let t1 = t1.clamp(COMBFILTER_MINPERIOD, y_idx - 2);

    let g00 = g0 * PREFILTER_GAINS[tapset0 as usize][0];
    let g01 = g0 * PREFILTER_GAINS[tapset0 as usize][1];
    let g02 = g0 * PREFILTER_GAINS[tapset0 as usize][2];

    let g10 = g1 * PREFILTER_GAINS[tapset1 as usize][0];
    let g11 = g1 * PREFILTER_GAINS[tapset1 as usize][1];
    let g12 = g1 * PREFILTER_GAINS[tapset1 as usize][2];

    let mut inner_overlap = overlap;
    if g0 == g1 && t0 == t1 && tapset0 == tapset1 {
        inner_overlap = 0;
    }

    // Both delays are longer than the six samples between the newest tap of a
    // group of four and its first result, so no group reads what it writes.
    let mut i = 0;
    let end = inner_overlap.min(n);
    assert!(y_idx >= t0.max(t1) + 2 && y_idx + n <= buf.len() && end <= window.len());
    while i + 4 <= end {
        // SAFETY: the reads start at `y_idx - t - 2`, everything ends at
        // `y_idx + n` at the latest, and the window has `end` values.
        unsafe {
            let p = buf.as_mut_ptr().add(y_idx + i);
            let taps = |t: usize, g: [F4; 3]| -> F4 {
                let at = |back: usize| F4::load(p.sub(back));
                g[0].mul(at(t))
                    .add(g[1].mul(at(t - 1).add(at(t + 1))))
                    .add(g[2].mul(at(t - 2).add(at(t + 2))))
            };
            let w = F4::load(window.as_ptr().add(i));
            let f = w.mul(w);
            let old = taps(t0, [F4::all(g00), F4::all(g01), F4::all(g02)]);
            let new = taps(t1, [F4::all(g10), F4::all(g11), F4::all(g12)]);
            F4::load(p)
                .add(F4::all(1.0).sub(f).mul(old))
                .add(f.mul(new))
                .store(p);
        }
        i += 4;
    }
    while i < end {
        let idx = y_idx + i;
        let f = window[i] * window[i];
        let s = buf[idx]; // original input (not yet overwritten at idx)
        let r0 = buf[idx - t0];
        let r0p1 = buf[idx - t0 + 1];
        let r0m1 = buf[idx - t0 - 1];
        let r0p2 = buf[idx - t0 + 2];
        let r0m2 = buf[idx - t0 - 2];
        let r1 = buf[idx - t1];
        let r1p1 = buf[idx - t1 + 1];
        let r1m1 = buf[idx - t1 - 1];
        let r1p2 = buf[idx - t1 + 2];
        let r1m2 = buf[idx - t1 - 2];
        buf[idx] = s
            + (1.0 - f) * (g00 * r0 + g01 * (r0p1 + r0m1) + g02 * (r0p2 + r0m2))
            + f * (g10 * r1 + g11 * (r1p1 + r1m1) + g12 * (r1p2 + r1m2));
        i += 1;
    }

    // Constant region: only the new filter, four at a time for the same reason.
    let g = [F4::all(g10), F4::all(g11), F4::all(g12)];
    while i + 4 <= n {
        // SAFETY: as above.
        unsafe {
            let p = buf.as_mut_ptr().add(y_idx + i);
            let at = |back: usize| F4::load(p.sub(back));
            let out = F4::load(p).add(g[0].mul(at(t1)));
            let out = out.add(g[1].mul(at(t1 - 1).add(at(t1 + 1))));
            out.add(g[2].mul(at(t1 - 2).add(at(t1 + 2)))).store(p);
        }
        i += 4;
    }
    while i < n {
        let idx = y_idx + i;
        let s = buf[idx];
        let r1 = buf[idx - t1];
        let r1p1 = buf[idx - t1 + 1];
        let r1m1 = buf[idx - t1 - 1];
        let r1p2 = buf[idx - t1 + 2];
        let r1m2 = buf[idx - t1 - 2];
        buf[idx] = s + g10 * r1 + g11 * (r1p1 + r1m1) + g12 * (r1p2 + r1m2);
        i += 1;
    }
}

/// What a frame is worked out in: its spectrum as shapes and at its level. No
/// frame reads what another left, so all decoders of a thread share one, which
/// stays in the cache where one in each decoder never was.
pub struct CeltScratch {
    x: [f32; MAX_SPECTRUM],
    freq: [f32; MAX_SPECTRUM],
    bands: BandScratch,
}

/// Two channels of the longest frame.
const MAX_SPECTRUM: usize = 2 * 960;

impl CeltScratch {
    pub const fn new() -> Self {
        Self {
            x: [0.0; MAX_SPECTRUM],
            freq: [0.0; MAX_SPECTRUM],
            bands: BandScratch::new(),
        }
    }
}

const NB_EBANDS: usize = 21;

pub struct CeltDecoder {
    mode: &'static CeltMode,
    channels: usize,
    /// 48 kHz samples per output sample — the mirror of the encoder's
    /// `upsample`. CELT always synthesises at 48 kHz; a lower API rate emits
    /// every `downsample`-th sample. The deemphasis recursion still runs over
    /// every 48 kHz sample, only the output is decimated (libopus `deemphasis`).
    downsample: usize,
    // Bitstream (coded) channels C; normally == channels (CC). A mono packet in a
    // stereo decoder sets this to 1 (C=1, CC=2) so the CELT inter-frame state stays
    // one continuous chain across mono<->stereo switches, matching libopus.
    stream_channels: usize,
    decode_mem: Vec<f32>,
    old_band_e: Vec<f32>,
    preemph_mem: Vec<f32>,
    prefilter_period: usize,
    prefilter_period_old: usize,
    prefilter_gain: f32,
    prefilter_gain_old: f32,
    prefilter_tapset: i32,
    prefilter_tapset_old: i32,
    old_band_e2: Vec<f32>,
    old_band_e3: Vec<f32>,
    rng: u32,
    /// How long the decoder has been concealing, in units of 2.5 ms, saturating
    /// at 10000 (celt_decode_lost's `loss_duration`). Zero on any decoded frame.
    /// The energy prediction on the first frame back is made safe in proportion
    /// to it, and the noise floor is allowed to rise by the whole gap at once.
    loss_duration: i32,
    /// The same count, but *not* cleared by a single good frame — only by the
    /// two consecutive ones that clear `skip_plc`. It is what decides when a
    /// burst stops being pitch-extrapolated and becomes noise.
    plc_duration: i32,
    /// Stay on the noise branch until two consecutive packets have arrived. A
    /// single good frame in the middle of a bad stretch is not enough history to
    /// extrapolate a pitch period from.
    skip_plc: bool,
    /// One of the `FRAME_*` constants: what the previous frame was.
    last_frame_type: i32,
    /// The concealed frame left its MDCT overlap un-folded, so the next frame
    /// must prefilter and TDAC-fold it before its own synthesis overlaps onto it.
    prefilter_and_fold: bool,
    /// Per-band noise floor, the level concealment decays *towards* rather than
    /// through (celt_decoder.c:764). Without it a long burst fades to silence
    /// instead of to the background the stream actually sat in.
    background_log_e: Vec<f32>,
    /// Pitch lag from the first lost frame, reused across a loss burst.
    last_pitch_index: i32,
    /// LPC coefficients (per channel, PLC_LPC_ORDER) computed at the first loss
    /// and reused for the rest of the burst (pitch-based PLC).
    plc_lpc: Vec<f32>,
}

impl Clone for CeltDecoder {
    fn clone(&self) -> Self {
        Self {
            decode_mem: self.decode_mem.clone(),
            old_band_e: self.old_band_e.clone(),
            preemph_mem: self.preemph_mem.clone(),
            old_band_e2: self.old_band_e2.clone(),
            old_band_e3: self.old_band_e3.clone(),
            background_log_e: self.background_log_e.clone(),
            plc_lpc: self.plc_lpc.clone(),
            // Only what can be copied as it is, or this would not compile.
            ..*self
        }
    }

    /// Takes no memory from the heap.
    fn clone_from(&mut self, from: &Self) {
        let own = |own: &mut Vec<f32>, from: &Vec<f32>| {
            own.clone_from(from);
            std::mem::take(own)
        };
        *self = Self {
            decode_mem: own(&mut self.decode_mem, &from.decode_mem),
            old_band_e: own(&mut self.old_band_e, &from.old_band_e),
            preemph_mem: own(&mut self.preemph_mem, &from.preemph_mem),
            old_band_e2: own(&mut self.old_band_e2, &from.old_band_e2),
            old_band_e3: own(&mut self.old_band_e3, &from.old_band_e3),
            background_log_e: own(&mut self.background_log_e, &from.background_log_e),
            plc_lpc: own(&mut self.plc_lpc, &from.plc_lpc),
            // Only what can be copied as it is, or this would not compile.
            ..*from
        };
    }
}

impl CeltDecoder {
    pub fn new(mode: &'static CeltMode, channels: usize) -> Self {
        let overlap = mode.overlap;
        let nb_ebands = mode.nb_ebands;
        // The band-energy state is two channels wide whatever the decoder is,
        // exactly as libopus allocates it (celt_decoder.c:202). A mono decoder
        // is not wasting the second half: it snapshots each decoded frame's
        // coarse energy there and merges it back on the next frame, which is how
        // the energy prediction survives a concealed frame having decayed it.
        let nb_x_ch = nb_ebands * 2;
        Self {
            mode,
            channels,
            stream_channels: channels,
            decode_mem: vec![0.0; channels * (DECODE_BUFFER_SIZE + overlap)],
            // libopus: oldBandE inits to 0 (OPUS_CLEAR); only oldLogE/oldLogE2 get
            // the -28 "very quiet" floor. Do NOT init old_band_e to -28 (it is the
            // coarse-energy prediction state; -28 makes the first frames too quiet).
            old_band_e: vec![0.0; nb_x_ch],
            downsample: 1,
            preemph_mem: vec![0.0; channels],
            prefilter_period: COMBFILTER_MINPERIOD,
            prefilter_period_old: COMBFILTER_MINPERIOD,
            prefilter_gain: 0.0,
            prefilter_gain_old: 0.0,
            prefilter_tapset: 0,
            prefilter_tapset_old: 0,
            // oldLogE / oldLogE2 in libopus: init -QCONST16(28,DB_SHIFT).
            old_band_e2: vec![-28.0; nb_x_ch],
            old_band_e3: vec![-28.0; nb_x_ch],
            rng: 0,
            loss_duration: 0,
            plc_duration: 0,
            // libopus resets a fresh decoder through OPUS_RESET_STATE, which
            // sets `skip_plc` (celt_decoder.c:1807): until two packets have been
            // decoded back to back there is no pitch history worth extrapolating.
            skip_plc: true,
            last_frame_type: FRAME_NONE,
            prefilter_and_fold: false,
            // backgroundLogE is zero-initialised, unlike oldLogE/oldLogE2.
            background_log_e: vec![0.0; nb_x_ch],
            last_pitch_index: 0,
            plc_lpc: vec![0.0; channels * PLC_LPC_ORDER],
        }
    }

    /// Channels coded in the next packet's bitstream. Independent of the
    /// decoder's own channel count: a mono packet in a stereo decoder is C=1/
    /// CC=2, and a stereo packet in a mono decoder is C=2/CC=1. Both keep the
    /// 2-channel inter-frame state continuous across mono<->stereo switches.
    pub fn set_stream_channels(&mut self, sc: usize) {
        self.stream_channels = sc.clamp(1, 2);
    }

    /// libopus OPUS_RESET_STATE for the decoder: clear everything from rng onward,
    /// then oldLogE/oldLogE2 = -28 (oldBandE stays 0).
    pub fn reset(&mut self) {
        self.decode_mem.fill(0.0);
        self.old_band_e.fill(0.0);
        self.old_band_e2.fill(-28.0);
        self.old_band_e3.fill(-28.0);
        self.preemph_mem.fill(0.0);
        self.prefilter_period = COMBFILTER_MINPERIOD;
        self.prefilter_period_old = COMBFILTER_MINPERIOD;
        self.prefilter_gain = 0.0;
        self.prefilter_gain_old = 0.0;
        self.prefilter_tapset = 0;
        self.prefilter_tapset_old = 0;
        self.rng = 0;
        self.background_log_e.fill(0.0);
        self.loss_duration = 0;
        self.plc_duration = 0;
        self.prefilter_and_fold = false;
        self.last_pitch_index = 0;
        self.plc_lpc.fill(0.0);
        // OPUS_RESET_STATE ends by re-arming these two (celt_decoder.c:1807).
        self.skip_plc = true;
        self.last_frame_type = FRAME_NONE;
    }

    /// Mirror of [`CeltEncoder::set_upsample`]: `frame_size` counts samples at
    /// the caller's rate, and CELT decimates its 48 kHz synthesis into it.
    pub fn set_downsample(&mut self, downsample: usize) {
        self.downsample = downsample.max(1);
    }

    /// Decode one CELT frame from `rc` into `pcm`, which receives
    /// `frame_size * channels` samples **interleaved** — the same layout the
    /// caller hands to its own caller, and the same one
    /// [`CeltDecoder::conceal_lost_bands`] writes, so a decoded frame and a
    /// concealed one can be summed or faded together without a repack.
    pub fn decode_from_range_coder_with_band_range(
        &mut self,
        rc: &mut RangeCoder,
        total_bits: i32,
        frame_size: usize,
        pcm: &mut [f32],
        start_band: usize,
        end_band: usize,
        scratch: &mut CeltScratch,
    ) -> usize {
        // The caller counts samples at its own rate; CELT synthesises at 48 kHz
        // and decimates on the way out.
        let frame_size = frame_size * self.downsample;
        let mode = self.mode;
        // CC = state/output channels; C (=`channels`) = channels coded in the
        // bitstream. The two are independent: energy/allocation/bands/denormalise
        // all use C, and synthesis renders C into CC outputs. Mono packet in a
        // stereo decoder (C=1, CC=2) writes the single decoded channel to both;
        // stereo packet in a mono decoder (C=2, CC=1) sums the two in the
        // frequency domain before the single inverse MDCT.
        let cc = self.channels;
        let channels = self.stream_channels.clamp(1, 2);
        let nb_ebands = mode.nb_ebands;
        let end_band = end_band.min(nb_ebands).max(start_band);
        let overlap = mode.overlap;
        let mem_size = DECODE_BUFFER_SIZE + overlap;

        // Two consecutive packets have to arrive before the pitch-based
        // concealment is trusted again (celt_decoder.c:1297): this frame follows
        // a decoded one only if the loss counter was already clear on entry.
        if self.loss_duration == 0 {
            self.skip_plc = false;
        }

        let mut lm = 0;
        while (mode.short_mdct_size << lm) != frame_size {
            lm += 1;
            if lm > mode.max_lm {
                break;
            }
        }
        if (mode.short_mdct_size << lm) != frame_size {
            lm = 0;
        }

        // libopus celt_decoder.c:953: `if (C==1) oldBandE[i]=MAX(oldBandE[i],
        // oldBandE[nbEBands+i])` before the coarse-energy decode — a mono packet in
        // a stereo decoder predicts its single channel from the MAX of both
        // channels' previous energy. (Only meaningful on the first mono frame after
        // stereo; after every mono frame ch0 is replicated to ch1 at frame end.)
        if channels == 1 {
            for i in 0..nb_ebands {
                self.old_band_e[i] = self.old_band_e[i].max(self.old_band_e[nb_ebands + i]);
            }
        }

        let tell = rc.tell();
        let mut silence = false;
        if tell >= total_bits {
            silence = true;
        } else if tell == 1 {
            silence = rc.decode_bit_logp(15);
        }
        if silence {
            // libopus: "Pretend we've read all the remaining bits" — every
            // downstream budget check then skips its entropy reads naturally, the
            // whole pipeline still runs (decode_mem shift, overlap fade-out via a
            // zeroed spectrum, postfilter/deemph, frame-end energy bookkeeping).
            // The old early-return left the decoder state one frame stale and the
            // energy prediction hot -> the next loud frame decoded ~2^15 too loud
            // and railed the output.
            rc.nbits_total += total_bits - rc.tell();
        }

        let mut pf_on = false;
        let mut pitch_index = COMBFILTER_MINPERIOD;
        let mut gain1 = 0.0f32;
        let mut prefilter_tapset = 0;

        if start_band == 0 && !silence && rc.tell() + 16 <= total_bits {
            pf_on = rc.decode_bit_logp(1);
            if pf_on {
                let octave = rc.dec_uint(6);
                pitch_index = ((16 << octave) + rc.dec_bits(4 + octave)) as usize - 1;
                let qg = rc.dec_bits(3);
                if rc.tell() + 2 <= total_bits {
                    prefilter_tapset = rc.decode_icdf(&TAPSET_ICDF, 2) as usize;
                }
                gain1 = 0.09375 * (qg as f32 + 1.0);
            }
        }
        if start_band != 0 {
            self.prefilter_gain = 0.0;
        }

        let mut is_transient = false;
        if lm > 0 && rc.tell() + 3 <= total_bits {
            is_transient = rc.decode_bit_logp(3);
        }
        let short_blocks = is_transient;

        let intra_ener = if rc.tell() + 3 <= total_bits {
            rc.decode_bit_logp(3)
        } else {
            false
        };

        // Coming back from a loss, the coarse energy is predicted from state the
        // concealment invented, so a band that was on its way down can be
        // predicted back up and arrive as a loud artefact. libopus makes the
        // prediction safe in proportion to how long the gap was
        // (celt_decoder.c:1362): a band already falling keeps falling along its
        // own slope, and one that is not falling is held to the quietest of the
        // last two frames.
        if !intra_ener && self.loss_duration != 0 {
            let missing = 10.min(self.loss_duration >> lm) as f32;
            let safety = match lm {
                0 => 1.5f32,
                1 => 0.5,
                _ => 0.0,
            };
            for c in 0..2 {
                for i in start_band..end_band {
                    let k = c * nb_ebands + i;
                    let (e1, e2) = (self.old_band_e2[k], self.old_band_e3[k]);
                    let mut e0 = self.old_band_e[k];
                    if e0 < e1.max(e2) {
                        let slope = (e1 - e0).max(0.5 * (e2 - e0)).min(2.0);
                        e0 -= ((1.0 + missing) * slope).max(0.0);
                        self.old_band_e[k] = e0.max(-20.0);
                    } else {
                        self.old_band_e[k] = e0.min(e1).min(e2);
                    }
                    // Shorter frames fluctuate more naturally — play it safe.
                    self.old_band_e[k] -= safety;
                }
            }
        }

        unquant_coarse_energy(
            mode,
            start_band,
            end_band,
            &mut self.old_band_e,
            intra_ener,
            rc,
            channels,
            lm,
        );
        let mut tf_res = [0; NB_EBANDS];
        tf_decode(
            start_band,
            end_band,
            is_transient,
            &mut tf_res,
            lm as i32,
            rc,
        );

        let spread_decision = if rc.tell() + 4 <= total_bits {
            rc.decode_icdf(&SPREAD_ICDF, 5)
        } else {
            SPREAD_NORMAL
        };

        let mut cap = [0; NB_EBANDS];
        for (i, cap_i) in cap.iter_mut().enumerate() {
            let n = (mode.e_bands[i + 1] - mode.e_bands[i]) << lm;
            *cap_i = ((mode.cache.caps[nb_ebands * (2 * lm + channels - 1) + i] as i32 + 64)
                * channels as i32
                * n as i32)
                >> 2;
        }

        let mut offsets = [0; NB_EBANDS];
        let mut dynalloc_logp = 6i32;
        let mut total_bits_bitres = total_bits << BITRES;
        let mut tell_frac = rc.tell_frac();
        for i in start_band..end_band {
            let width =
                channels as i32 * (mode.e_bands[i + 1] - mode.e_bands[i]) as i32 * (1 << lm);
            let quanta = (width << BITRES).min((6i32 << BITRES).max(width));
            let mut dynalloc_loop_logp = dynalloc_logp;
            let mut boost = 0i32;
            while tell_frac + (dynalloc_loop_logp << BITRES) < total_bits_bitres && boost < cap[i] {
                let flag = rc.decode_bit_logp(dynalloc_loop_logp as u32);
                tell_frac = rc.tell_frac();
                if !flag {
                    break;
                }
                boost += quanta;
                total_bits_bitres -= quanta;
                dynalloc_loop_logp = 1;
            }
            offsets[i] = boost;
            if boost > 0 {
                dynalloc_logp = dynalloc_logp.max(2) - 1;
                dynalloc_logp = dynalloc_logp.max(2);
            }
        }

        let alloc_trim = if rc.tell_frac() + (6 << BITRES) <= total_bits_bitres {
            rc.decode_icdf(&TRIM_ICDF, 7)
        } else {
            5
        };
        let anti_collapse_rsv = if is_transient && lm >= 2 {
            let remaining = (total_bits << BITRES) - rc.tell_frac() - 1;
            if remaining >= ((lm as i32 + 2) << BITRES) {
                1i32 << BITRES
            } else {
                0
            }
        } else {
            0
        };

        let mut intensity = 0;
        let mut dual_stereo_val = if channels == 2 { 1 } else { 0 };
        let mut balance = 0;
        let mut pulses = [0; NB_EBANDS];
        let mut fine_priority = [0; 2 * NB_EBANDS];
        let mut ebits = [0; 2 * NB_EBANDS];

        let alloc_bits = (total_bits << BITRES) - rc.tell_frac() - 1 - anti_collapse_rsv;
        let coded_bands = clt_compute_allocation(
            mode,
            start_band,
            end_band,
            &offsets,
            &cap,
            alloc_trim,
            &mut intensity,
            &mut dual_stereo_val,
            alloc_bits,
            &mut balance,
            &mut pulses,
            &mut ebits,
            &mut fine_priority,
            channels as i32,
            lm as i32,
            rc,
        );

        unquant_fine_energy(
            mode,
            start_band,
            end_band,
            &mut self.old_band_e,
            &ebits,
            rc,
            channels,
        );

        if frame_size > DECODE_BUFFER_SIZE + overlap {
            return 0;
        }

        // Slide every channel's decode buffer, then fold the MDCT overlap a
        // concealed frame left raw (celt_decoder.c:1482 and :1531). The fold has
        // to see the buffer already slid, and both have to happen before any
        // channel's synthesis overlap-adds onto that tail.
        for c in 0..cc {
            let base = c * mem_size;
            self.decode_mem
                .copy_within(base + frame_size..base + mem_size, base);
        }
        if self.prefilter_and_fold {
            prefilter_and_fold(
                &mut self.decode_mem,
                cc,
                mem_size,
                frame_size,
                mode.window,
                overlap,
                self.prefilter_period_old,
                self.prefilter_period,
                self.prefilter_gain_old,
                self.prefilter_gain,
                self.prefilter_tapset_old,
                self.prefilter_tapset,
            );
        }

        let x = &mut scratch.x[..frame_size * channels];
        let mut collapse_masks = [0; 2 * NB_EBANDS];
        let (x_split, y_split) = x.split_at_mut(frame_size);
        let y_opt = if channels == 2 { Some(y_split) } else { None };

        let mut dual_stereo = dual_stereo_val != 0;
        quant_all_bands(
            mode,
            start_band,
            end_band,
            x_split,
            y_opt,
            &mut collapse_masks,
            &pulses,
            short_blocks,
            spread_decision,
            &mut dual_stereo,
            intensity as usize,
            &tf_res,
            (total_bits << BITRES) - anti_collapse_rsv,
            &mut balance,
            rc,
            lm as i32,
            coded_bands,
            false,
            &mut self.rng,
            &mut scratch.bands,
        );
        let mut anti_collapse_on = false;
        if anti_collapse_rsv > 0 {
            anti_collapse_on = rc.dec_bits(1) != 0;
        }

        unquant_energy_finalise(
            mode,
            start_band,
            end_band,
            &mut self.old_band_e,
            &ebits,
            &fine_priority,
            total_bits - rc.tell(),
            rc,
            channels,
        );
        if anti_collapse_on {
            // libopus passes `end`, not nbEBands: for narrower bandwidths (e.g.
            // SWB end=19) anti-collapsing the uncoded bands would burn PRNG draws
            // and desync the noise-fill seed for every subsequent frame.
            self.rng = crate::opus::celt::bands::anti_collapse(
                mode,
                x,
                &collapse_masks,
                lm as i32,
                channels,
                frame_size,
                start_band,
                end_band,
                &self.old_band_e,
                &self.old_band_e2,
                &self.old_band_e3,
                &pulses,
                self.rng,
            );
        }

        // libopus celt_decoder.c:1107: silence floors the coded channels' energy to
        // -28 (so the next frame's inter prediction starts from "very quiet") and
        // renders a zero spectrum — the frame's output is just the MDCT overlap
        // fade-out of the previous frame.
        if silence {
            for i in 0..channels * nb_ebands {
                self.old_band_e[i] = -28.0;
            }
        }

        let freq = &mut scratch.freq[..frame_size * channels];
        if silence {
            freq.fill(0.0);
        } else {
            let mut band_amp = [0.0; 2 * NB_EBANDS];
            log2amp(mode, nb_ebands, &mut band_amp, &self.old_band_e, channels);
            denormalise_bands(
                mode,
                x,
                freq,
                &band_amp,
                start_band,
                end_band,
                channels,
                1 << lm,
            );
        }
        // Downmixing a stereo stream to a mono output (C=2, CC=1). libopus sums
        // the two denormalised spectra and runs a *single* inverse MDCT over the
        // sum (celt_decoder.c, `celt_synthesis`), so the decoder keeps one
        // overlap-add, prefilter and preemphasis history rather than averaging
        // two independently synthesised channels afterwards. The `fc` clamp in
        // the synthesis loop below then reads this summed channel 0.
        if cc == 1 && channels == 2 {
            let (ch0, ch1) = freq.split_at_mut(frame_size);
            for (a, b) in ch0.iter_mut().zip(ch1.iter()) {
                *a = 0.5 * *a + 0.5 * *b;
            }
        }
        let (shift, b) = if short_blocks {
            (mode.max_lm, 1 << lm)
        } else {
            (mode.max_lm - lm, 1)
        };
        let n = frame_size / b;

        let out_syn_idx = DECODE_BUFFER_SIZE - frame_size;
        for c in 0..cc {
            // A mono packet (C=1) in a stereo decoder (CC=2) renders its single
            // decoded channel into both outputs: re-run the iMDCT reading channel
            // 0's freq (fc clamps to C-1). Re-synthesis (not a decode_mem copy) is
            // required so the per-channel postfilter/deemph below run exactly once
            // each; denormalise_bands leaves freq unmodified so this is exact.
            let fc = c.min(channels - 1);
            let channel_mem_offset = c * mem_size;

            for i in 0..b {
                let block_freq_idx = fc * frame_size + i;
                // Stride between short-block MDCT outputs is short_mdct_size (not n).
                // In libopus: out_syn[c] + NB*b, where NB = mode->shortMdctSize.
                // For non-transient b=1, i*n == 0 either way.
                let block_stride = if short_blocks {
                    mode.short_mdct_size
                } else {
                    n
                };
                let block_out_idx = channel_mem_offset + out_syn_idx + i * block_stride;
                let available_len = self.decode_mem.len() - block_out_idx;
                if available_len < n + overlap {
                    panic!(
                        "MDCT backward buffer too small: need {}, have {} (out_syn_idx={}, n={}, overlap={})",
                        n + overlap,
                        available_len,
                        out_syn_idx,
                        n,
                        overlap
                    );
                }
                self.mode.mdct.backward(
                    &freq[block_freq_idx..],
                    &mut self.decode_mem[block_out_idx..],
                    mode.window,
                    overlap,
                    shift,
                    b,
                );
            }

            // The postfilter runs where the frame lies, as in libopus: what is
            // in front of it in the decode buffer is the history it reaches
            // back to, a decoded or a concealed frame, filtered already.
            if pf_on || self.prefilter_gain > 0.0 || self.prefilter_gain_old > 0.0 {
                let out = channel_mem_offset + out_syn_idx;
                let short_n = mode.short_mdct_size;
                // The first short_n samples go from the old to the current
                // parameters, the rest from the current to the new.
                comb_filter_inplace(
                    &mut self.decode_mem,
                    out,
                    self.prefilter_period_old,
                    self.prefilter_period,
                    short_n,
                    self.prefilter_gain_old,
                    self.prefilter_gain,
                    self.prefilter_tapset_old,
                    self.prefilter_tapset,
                    mode.window,
                    overlap,
                );
                if lm != 0 {
                    comb_filter_inplace(
                        &mut self.decode_mem,
                        out + short_n,
                        self.prefilter_period,
                        pitch_index,
                        frame_size - short_n,
                        self.prefilter_gain,
                        gain1,
                        self.prefilter_tapset,
                        prefilter_tapset as i32,
                        mode.window,
                        overlap,
                    );
                }
            }
        }

        // De-emphasis, once the whole frame exists for every channel. The
        // reference reaches this point the same way, with `out_syn[c]` pointing
        // into the decode buffer, writes the caller's buffer interleaved, and
        // takes the stereo case in one pass; see `deemphasis_stereo` for why
        // that is worth a separate routine.
        let downsample = self.downsample;
        let out_len = frame_size / downsample;
        let syn = out_syn_idx;
        if cc == 2 && downsample == 1 {
            let (mem_a, mem_b) = self.decode_mem.split_at(mem_size);
            deemphasis_stereo(
                &mem_a[syn..syn + frame_size],
                &mem_b[syn..syn + frame_size],
                &mut pcm[..2 * out_len],
                mode.preemph[0],
                &mut self.preemph_mem,
            );
        } else {
            for c in 0..cc {
                let src = c * mem_size + syn;
                self.preemph_mem[c] = deemphasis(
                    &self.decode_mem[src..src + frame_size],
                    &mut pcm[c..],
                    cc,
                    downsample,
                    mode.preemph[0],
                    self.preemph_mem[c],
                );
            }
        }

        self.prefilter_period_old = self.prefilter_period;
        self.prefilter_gain_old = self.prefilter_gain;
        self.prefilter_tapset_old = self.prefilter_tapset;

        if pf_on {
            self.prefilter_period = pitch_index;
            self.prefilter_gain = gain1;
            self.prefilter_tapset = prefilter_tapset as i32;
        } else {
            self.prefilter_period = COMBFILTER_MINPERIOD;
            self.prefilter_gain = 0.0;
            self.prefilter_tapset = 0;
        }

        if lm > 0 {
            self.prefilter_period_old = self.prefilter_period;
            self.prefilter_gain_old = self.prefilter_gain;
            self.prefilter_tapset_old = self.prefilter_tapset;
        }

        // libopus celt_decoder.c:1140: after a mono frame in a stereo decoder,
        // replicate channel 0's coarse energy to channel 1 — this keeps ch1's
        // prediction state current through mono runs (and is what makes the
        // pre-decode MAX-merge a first-frame-only event).
        if channels == 1 {
            let (ch0, ch1) = self.old_band_e.split_at_mut(nb_ebands);
            ch1[..nb_ebands].copy_from_slice(&ch0[..nb_ebands]);
        }

        // oldLogE/oldLogE2 updates run over ALL state channels (2*nbEBands in
        // libopus), not just the coded ones.
        if !is_transient {
            self.old_band_e3.copy_from_slice(&self.old_band_e2);
            self.old_band_e2.copy_from_slice(&self.old_band_e);
        } else {
            for i in 0..2 * nb_ebands {
                self.old_band_e2[i] = self.old_band_e2[i].min(self.old_band_e[i]);
            }
        }

        // The noise floor concealment decays towards. It may rise by only 2.4 dB
        // per second normally, but a gap gets the whole gap's worth at once, so a
        // stream that comes back from DTX does not conceal towards a floor that
        // belongs to what was playing before the silence.
        let max_background_increase = (160.min(self.loss_duration + (1 << lm)) as f32) * 0.001;
        for i in 0..2 * nb_ebands {
            self.background_log_e[i] =
                (self.background_log_e[i] + max_background_increase).min(self.old_band_e[i]);
        }

        // "In case start or end were to change" (celt_decoder.c:1162-1174): zero
        // the coarse energy outside [start, end) and floor the log history, for
        // BOTH state channels. Matters for hybrid (start=17) and narrower
        // bandwidths (end<21) mixing with full-band frames in one stream.
        for c in 0..2 {
            for i in 0..start_band {
                self.old_band_e[c * nb_ebands + i] = 0.0;
                self.old_band_e2[c * nb_ebands + i] = -28.0;
                self.old_band_e3[c * nb_ebands + i] = -28.0;
            }
            for i in end_band..nb_ebands {
                self.old_band_e[c * nb_ebands + i] = 0.0;
                self.old_band_e2[c * nb_ebands + i] = -28.0;
                self.old_band_e3[c * nb_ebands + i] = -28.0;
            }
        }

        self.rng = rc.rng;
        self.loss_duration = 0;
        self.plc_duration = 0;
        self.last_frame_type = FRAME_NORMAL;
        self.prefilter_and_fold = false;

        frame_size
    }

    /// Packet-loss concealment for a lost CELT frame — a port of libopus
    /// `celt_decode_lost` (celt_decoder.c). For the first 100 ms of a burst it
    /// uses the pitch-based branch (LPC-whitened excitation extrapolated at the
    /// last pitch period, resynthesized through the LPC filter — good for
    /// tonal/music content); beyond that it falls back to the noise-based branch
    /// (spectrally-shaped, energy-decayed random excitation). Both fill the
    /// decode buffer, then this deemphasises to `pcm` (interleaved, /32768).
    /// Real attenuating audio instead of silence.
    ///
    /// `start_band` / `end_band` are libopus's `st->start` / `st->end`: the
    /// hybrid layer conceals only its own high band (start 17), and
    /// `celt_decode_lost` forces the noise-based branch whenever `start != 0`,
    /// because the pitch-based branch extrapolates a full-band excitation it
    /// has no low band for.
    pub fn conceal_lost_bands(
        &mut self,
        frame_size: usize,
        pcm: &mut [f32],
        start_band: usize,
        end_band: usize,
        scratch: &mut CeltScratch,
    ) {
        let n = frame_size * self.downsample;
        let end_band = end_band.min(self.mode.nb_ebands);
        let lm = self.lm_for(n);
        let noise_based = self.plc_duration >= PLC_NOISE_AFTER || start_band != 0 || self.skip_plc;
        if noise_based {
            self.conceal_fill_noise(n, lm, start_band, end_band, scratch);
        } else {
            self.conceal_fill_pitch(n);
        }

        // Deemphasise the concealed frame (decode_mem out_syn) to interleaved pcm.
        let mode = self.mode;
        let c = self.channels;
        let overlap = mode.overlap;
        let mem_size = DECODE_BUFFER_SIZE + overlap;
        let out_syn_idx = DECODE_BUFFER_SIZE - n;
        let coef = mode.preemph[0];
        let downsample = self.downsample;
        for ch in 0..c {
            let src = ch * mem_size + out_syn_idx;
            self.preemph_mem[ch] = deemphasis(
                &self.decode_mem[src..src + n],
                &mut pcm[ch..],
                c,
                downsample,
                coef,
                self.preemph_mem[ch],
            );
        }

        // Saturate so a very long silence cannot wrap either counter.
        self.loss_duration = (self.loss_duration + (1 << lm)).min(10_000);
        self.plc_duration = (self.plc_duration + (1 << lm)).min(10_000);
        self.last_frame_type = if noise_based {
            FRAME_PLC_NOISE
        } else {
            FRAME_PLC_PERIODIC
        };
    }

    /// The frame's `LM`: which of the mode's frame sizes `n` is, as a power of
    /// two over the short-MDCT size.
    fn lm_for(&self, n: usize) -> usize {
        let mut lm = 0usize;
        while (self.mode.short_mdct_size << lm) != n && lm < self.mode.max_lm {
            lm += 1;
        }
        lm
    }

    /// Noise-based concealment branch (celt_decode_lost, `noise_based`): fill the
    /// decode buffer's out_syn region with an energy-decayed random spectrum.
    fn conceal_fill_noise(
        &mut self,
        n: usize,
        lm: usize,
        start: usize,
        end: usize,
        scratch: &mut CeltScratch,
    ) {
        let mode = self.mode;
        let nb_ebands = mode.nb_ebands;
        let overlap = mode.overlap;
        let c = self.channels;
        // libopus: effEnd = IMAX(start, IMIN(end, mode->effEBands)).
        let eff_end = end.min(mode.eff_ebands).max(start);
        let mem_size = DECODE_BUFFER_SIZE + overlap;

        // Slide the decode buffer first, then fold whatever a previous
        // concealment left unfolded, so the synthesis below overlap-adds onto a
        // tail that is already in the MDCT's domain.
        for ch in 0..c {
            let base = ch * mem_size;
            self.decode_mem
                .copy_within(base + n..base + DECODE_BUFFER_SIZE + overlap, base);
        }
        if self.prefilter_and_fold {
            prefilter_and_fold(
                &mut self.decode_mem,
                c,
                mem_size,
                n,
                mode.window,
                overlap,
                self.prefilter_period_old,
                self.prefilter_period,
                self.prefilter_gain_old,
                self.prefilter_gain,
                self.prefilter_tapset_old,
                self.prefilter_tapset,
            );
        }

        let decay = if self.loss_duration == 0 {
            1.5f32
        } else {
            0.5f32
        };
        for ch in 0..c {
            for i in start..end {
                let floor = self.background_log_e[ch * nb_ebands + i];
                let e = &mut self.old_band_e[ch * nb_ebands + i];
                *e = (*e - decay).max(floor);
            }
        }

        let mut seed = self.rng;
        for ch in 0..c {
            for i in start..eff_end {
                let boffs = n * ch + ((mode.e_bands[i] as usize) << lm);
                let blen = ((mode.e_bands[i + 1] - mode.e_bands[i]) as usize) << lm;
                for j in 0..blen {
                    seed = crate::opus::celt::bands::celt_lcg_rand(seed);
                    scratch.x[boffs + j] = ((seed as i32) >> 20) as f32;
                }
                crate::opus::celt::bands::renormalise_vector(
                    &mut scratch.x[boffs..boffs + blen],
                    blen,
                    1.0,
                );
            }
        }
        self.rng = seed;

        let mut band_amp = [0.0; 2 * NB_EBANDS];
        log2amp(mode, nb_ebands, &mut band_amp, &self.old_band_e, c);
        let freq = &mut scratch.freq[..n * c];
        denormalise_bands(
            mode,
            &scratch.x,
            freq,
            &band_amp,
            start,
            eff_end,
            c,
            1usize << lm,
        );

        let shift = mode.max_lm - lm;
        let out_syn_idx = DECODE_BUFFER_SIZE - n;
        const SIG_SAT: f32 = 536870911.0;
        for ch in 0..c {
            let out = ch * mem_size + out_syn_idx;
            self.mode.mdct.backward(
                &freq[ch * n..],
                &mut self.decode_mem[out..],
                mode.window,
                overlap,
                shift,
                1,
            );
            for i in 0..n {
                let v = &mut self.decode_mem[out + i];
                *v = v.clamp(-SIG_SAT, SIG_SAT);
            }
        }

        // Run the postfilter over the concealed frame with the parameters the
        // last decoded frame left, so the comb filtering does not stop dead at
        // the loss.
        self.prefilter_period = self.prefilter_period.max(COMBFILTER_MINPERIOD);
        self.prefilter_period_old = self.prefilter_period_old.max(COMBFILTER_MINPERIOD);
        let short_n = mode.short_mdct_size;
        for ch in 0..c {
            let out = ch * mem_size + out_syn_idx;
            comb_filter_inplace(
                &mut self.decode_mem,
                out,
                self.prefilter_period_old,
                self.prefilter_period,
                short_n,
                self.prefilter_gain_old,
                self.prefilter_gain,
                self.prefilter_tapset_old,
                self.prefilter_tapset,
                mode.window,
                overlap,
            );
            if lm != 0 {
                comb_filter_inplace(
                    &mut self.decode_mem,
                    out + short_n,
                    self.prefilter_period,
                    self.prefilter_period,
                    n - short_n,
                    self.prefilter_gain,
                    self.prefilter_gain,
                    self.prefilter_tapset,
                    self.prefilter_tapset,
                    mode.window,
                    overlap,
                );
            }
        }
        self.prefilter_period_old = self.prefilter_period;
        self.prefilter_gain_old = self.prefilter_gain;
        self.prefilter_tapset_old = self.prefilter_tapset;

        // The synthesis above already folded its own overlap, and a noise frame
        // is never followed by a pitch-extrapolated one until two good packets
        // have arrived.
        self.prefilter_and_fold = false;
        self.skip_plc = true;
    }

    /// Pitch-based concealment branch (celt_decode_lost, pitch-based): extrapolate
    /// the LPC-whitened excitation at the last pitch period with per-period decay,
    /// resynthesize through the LPC filter, then TDAC-fold the overlap.
    fn conceal_fill_pitch(&mut self, n: usize) {
        let mode = self.mode;
        let overlap = mode.overlap;
        let c = self.channels;
        let mem_size = DECODE_BUFFER_SIZE + overlap;
        const MAX_PERIOD: usize = COMBFILTER_MAXPERIOD;
        let ord = PLC_LPC_ORDER;
        let out_syn_idx = DECODE_BUFFER_SIZE - n;
        const SIG_SAT: f32 = 536870911.0;
        let window = mode.window;

        // Pitch lag: search when this is the first loss of a burst, reuse it
        // for the rest.
        let first = self.last_frame_type != FRAME_PLC_PERIODIC;
        let mut fade = 1.0f32;
        if first {
            let mut lp = vec![0.0f32; DECODE_BUFFER_SIZE >> 1];
            let slices: Vec<&[f32]> = (0..c)
                .map(|ch| &self.decode_mem[ch * mem_size..ch * mem_size + DECODE_BUFFER_SIZE])
                .collect();
            crate::opus::celt::pitch::pitch_downsample(&slices, &mut lp, DECODE_BUFFER_SIZE >> 1, c, 2);
            let pr = crate::opus::celt::pitch::pitch_search(
                &lp[PLC_PITCH_LAG_MAX >> 1..],
                &lp,
                DECODE_BUFFER_SIZE - PLC_PITCH_LAG_MAX,
                PLC_PITCH_LAG_MAX - PLC_PITCH_LAG_MIN,
            );
            self.last_pitch_index = (PLC_PITCH_LAG_MAX - pr) as i32;
        } else {
            fade = 0.8;
        }
        let pitch_index = (self.last_pitch_index.max(1) as usize).min(MAX_PERIOD - 1);
        let exc_length = (2 * pitch_index).min(MAX_PERIOD);

        for ch in 0..c {
            let base = ch * mem_size;
            // exc[k] = exc_buf[ord + k] for k in -ord..MAX_PERIOD.
            let mut exc_buf = vec![0.0f32; MAX_PERIOD + ord];
            for (i, v) in exc_buf.iter_mut().enumerate() {
                *v = self.decode_mem[base + DECODE_BUFFER_SIZE - MAX_PERIOD - ord + i];
            }
            if first {
                let mut ac = vec![0.0f32; ord + 1];
                crate::opus::celt::lpc::autocorr(
                    &exc_buf[ord..ord + MAX_PERIOD],
                    &mut ac,
                    Some(window),
                    overlap,
                    ord,
                    MAX_PERIOD,
                );
                ac[0] *= 1.0001; // -40 dB noise floor
                for i in 1..=ord {
                    // Written as two separate multiplies by `i`, the way the
                    // reference is, so the intermediate rounds identically.
                    ac[i] -= ac[i] * (0.008 * 0.008) * i as f32 * i as f32; // lag windowing
                }
                let mut lc = vec![0.0f32; ord];
                crate::opus::celt::lpc::lpc(&mut lc, &ac, ord);
                self.plc_lpc[ch * ord..ch * ord + ord].copy_from_slice(&lc);
            }
            let lc: Vec<f32> = self.plc_lpc[ch * ord..ch * ord + ord].to_vec();

            // Whiten the last exc_length excitation samples (celt_fir with history
            // — pass the ord preceding samples and read outputs at [ord..]).
            {
                let x = &exc_buf[MAX_PERIOD - exc_length..];
                let mut y = vec![0.0f32; ord + exc_length];
                crate::opus::celt::lpc::celt_fir(x, &lc, &mut y, ord + exc_length, ord);
                for i in 0..exc_length {
                    exc_buf[ord + MAX_PERIOD - exc_length + i] = y[ord + i];
                }
            }

            // Decay factor from the excitation energy ratio (avoid adding energy).
            let decay_length = exc_length >> 1;
            let mut e1 = 1.0f32;
            let mut e2 = 1.0f32;
            for i in 0..decay_length {
                let a = exc_buf[ord + MAX_PERIOD - decay_length + i];
                e1 += a * a;
                let b = exc_buf[ord + MAX_PERIOD - 2 * decay_length + i];
                e2 += b * b;
            }
            e1 = e1.min(e2);
            let decay = (e1 / e2).sqrt();

            // Shift decode buffer one frame left.
            self.decode_mem
                .copy_within(base + n..base + DECODE_BUFFER_SIZE, base);

            // Extrapolate at period `pitch_index`, attenuating each period.
            let extrapolation_offset = MAX_PERIOD - pitch_index;
            let extrapolation_len = n + overlap;
            let mut atten = fade * decay;
            let mut j = 0usize;
            let mut s1 = 0.0f32;
            for i in 0..extrapolation_len {
                if j >= pitch_index {
                    j -= pitch_index;
                    atten *= decay;
                }
                self.decode_mem[base + out_syn_idx + i] =
                    atten * exc_buf[ord + extrapolation_offset + j];
                let tmp = self.decode_mem
                    [base + (DECODE_BUFFER_SIZE - MAX_PERIOD - n) + extrapolation_offset + j];
                s1 += tmp * tmp;
                j += 1;
            }

            // Resynthesize: excitation -> signal through the LPC synthesis filter.
            let mut lpc_mem = [0.0f32; PLC_LPC_ORDER];
            for (i, v) in lpc_mem.iter_mut().enumerate().take(ord) {
                *v = self.decode_mem[base + DECODE_BUFFER_SIZE - n - 1 - i];
            }
            let extrap: Vec<f32> = self.decode_mem
                [base + out_syn_idx..base + out_syn_idx + extrapolation_len]
                .to_vec();
            crate::opus::celt::lpc::celt_iir(
                &extrap,
                &lc,
                &mut self.decode_mem[base + out_syn_idx..base + out_syn_idx + extrapolation_len],
                extrapolation_len,
                ord,
                &mut lpc_mem[..ord],
            );
            for i in 0..extrapolation_len {
                let v = &mut self.decode_mem[base + out_syn_idx + i];
                *v = v.clamp(-SIG_SAT, SIG_SAT);
            }

            // Explosion / NaN guard (the !(S1 > .2*S2) test also catches IIR NaNs).
            let mut s2 = 0.0f32;
            for i in 0..extrapolation_len {
                let t = self.decode_mem[base + out_syn_idx + i];
                s2 += t * t;
            }
            // Reversed so a NaN correlation takes the "no usable pitch" branch.
            #[allow(clippy::neg_cmp_op_on_partial_ord)]
            let no_pitch = !(s1 > 0.2 * s2);
            if no_pitch {
                for i in 0..extrapolation_len {
                    self.decode_mem[base + out_syn_idx + i] = 0.0;
                }
            } else if s1 < s2 {
                let ratio = ((s1 + 1.0) / (s2 + 1.0)).sqrt();
                for i in 0..overlap {
                    let g = 1.0 - window[i] * (1.0 - ratio);
                    self.decode_mem[base + out_syn_idx + i] *= g;
                }
                for i in overlap..extrapolation_len {
                    self.decode_mem[base + out_syn_idx + i] *= ratio;
                }
            }
        }

        // The MDCT window this wrote runs `overlap` samples past the frame and is
        // left unfolded: whatever decodes next folds it with its own postfilter
        // parameters, which are not known here.
        self.prefilter_and_fold = true;
    }
}
