//! The bands of a CELT frame: the split of each into partitions, their shapes
//! out of the range decoder, and what fills a band that got no bits. Decoding
//! only; the arithmetic is opus-pure's, value for value.
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64", target_arch = "arm64ec"))]
use super::have_avx2_fma;
use crate::opus::celt::modes::CeltMode;
use crate::opus::celt::pvq::*;
use crate::opus::celt::rate::{bits2pulses, get_pulses, pulses2bits};
use crate::opus::lanes::F4;
use crate::opus::range_coder::BITRES;
use crate::opus::range_coder::RangeCoder;
use crate::opus::range_coder::tell_frac_inline;
use std::mem::MaybeUninit;

/// Coefficients the folding can reach back to: all bands but the last, at the
/// longest frame.
const MAX_NORM_SIZE: usize = 800;

/// What [`quant_all_bands`] works in. Nothing in it outlives a frame and
/// nothing is read before the frame wrote it, so nobody has to clear it.
pub struct BandScratch {
    norm: [f32; MAX_NORM_SIZE],
    norm2: [f32; MAX_NORM_SIZE],
    lowband: [f32; MAX_PVQ_N],
    pulses: [i32; MAX_PVQ_N],
}

impl BandScratch {
    pub const fn new() -> Self {
        Self {
            norm: [0.0; MAX_NORM_SIZE],
            norm2: [0.0; MAX_NORM_SIZE],
            lowband: [0.0; MAX_PVQ_N],
            pulses: [0; MAX_PVQ_N],
        }
    }
}

struct BandCtx<'a, 'b> {
    m: &'a CeltMode,
    i: usize,
    rc: &'a mut RangeCoder<'b>,
    spread: i32,
    remaining_bits: i32,
    tf_change: i32,
    intensity: usize,
    disable_inv: bool,
    seed: u32,
    /// Room for PVQ's pulse vector.
    pulses: &'a mut [i32],
}

#[inline]
fn bitexact_cos(x: i16) -> i16 {
    #[inline(always)]
    fn frac_mul16(a: i16, b: i16) -> i16 {
        ((16384i32 + (a as i32) * (b as i32)) >> 15) as i16
    }

    let tmp = (4096i32 + (x as i32) * (x as i32)) >> 13;
    let x2 = tmp as i16;
    let x2 = (32767 - x2 as i32
        + frac_mul16(x2, -7651 + frac_mul16(x2, 8277 + frac_mul16(-626, x2))) as i32)
        as i16;
    1 + x2
}

#[inline]
pub fn bitexact_log2tan(isin: i32, icos: i32) -> i32 {
    let ec_ilog = |x: u32| -> i32 {
        if x == 0 {
            0
        } else {
            32 - x.leading_zeros() as i32
        }
    };
    let lc = ec_ilog(icos.max(0) as u32);
    let ls = ec_ilog(isin.max(0) as u32);
    let icos_shifted = if lc > 0 {
        icos.max(0) << (15 - lc).max(0)
    } else {
        0
    };
    let isin_shifted = if ls > 0 {
        isin.max(0) << (15 - ls).max(0)
    } else {
        0
    };
    let fract_mul = |a: i32, b: i32| -> i32 { (a * b + 16384) >> 15 };
    (ls - lc) * (1 << 11) + fract_mul(isin_shifted, fract_mul(isin_shifted, -2597) + 7932)
        - fract_mul(icos_shifted, fract_mul(icos_shifted, -2597) + 7932)
}

#[inline(always)]
fn celt_sudiv(n: i32, d: i32) -> i32 {
    n / d
}

/// The whole part of `val`'s root. An f64 has room for every 32-bit number,
/// and one below a square its root is far enough below the whole number.
#[inline]
fn isqrt32(val: u32) -> u32 {
    f64::from(val).sqrt() as u32
}

pub const SPREAD_NORMAL: i32 = 2;
const SPREAD_AGGRESSIVE: i32 = 3;

/// In-place Haar transform over `stride`-interleaved sub-vectors (libopus
/// `haar1`): blocks of `stride` in pairs, each pair to its scaled sum and
/// difference.
fn haar1(x: &mut [f32], n0: usize, stride: usize) {
    let pairs = n0 >> 1;
    let x = &mut x[..2 * stride * pairs];
    let scale = std::f32::consts::FRAC_1_SQRT_2;
    let v = F4::all(scale);
    let mut done = 0;
    if stride < 4 {
        // Two pairs of blocks of one, or one pair of blocks of two, a half.
        while done + 8 <= x.len() {
            let p = x[done..done + 8].as_mut_ptr();
            // SAFETY: eight values behind `p`, by the slice.
            unsafe {
                let (a, b) = (F4::load(p), F4::load(p.add(4)));
                let (a, b) = if stride == 1 {
                    F4::unzip(a, b)
                } else {
                    F4::halves(a, b)
                };
                let (a, b) = (v.mul(a), v.mul(b));
                let (sum, difference) = (a.add(b), a.sub(b));
                let (a, b) = if stride == 1 {
                    F4::zip(sum, difference)
                } else {
                    F4::halves(sum, difference)
                };
                a.store(p);
                b.store(p.add(4));
            }
            done += 8;
        }
    } else {
        debug_assert!(stride % 4 == 0);
        while done + 2 * stride <= x.len() {
            for i in (0..stride).step_by(4) {
                let p = x[done + i..done + i + stride + 4].as_mut_ptr();
                // SAFETY: four values behind each pointer, by the slice.
                unsafe {
                    let (a, b) = (v.mul(F4::load(p)), v.mul(F4::load(p.add(stride))));
                    a.add(b).store(p);
                    a.sub(b).store(p.add(stride));
                }
            }
            done += 2 * stride;
        }
    }
    for block in x[done..].chunks_exact_mut(2 * stride) {
        let (a, b) = block.split_at_mut(stride);
        for (a, b) in a.iter_mut().zip(b) {
            let (tmp1, tmp2) = (scale * *a, scale * *b);
            *a = tmp1 + tmp2;
            *b = tmp1 - tmp2;
        }
    }
}

#[inline(always)]
pub fn compute_qn(n: usize, b: i32, offset: i32, pulse_cap: i32, stereo: bool) -> i32 {
    static EXP2_TABLE8: [i16; 8] = [16384, 17866, 19483, 21247, 23170, 25267, 27554, 30048];
    let mut n2 = (2 * n as i32) - 1;
    if stereo && n == 2 {
        n2 -= 1;
    }
    let mut qb = celt_sudiv(b + n2 * offset, n2);
    qb = qb.min(b - pulse_cap - (4 << BITRES));
    qb = qb.min(8 << BITRES);
    if qb < (1i32 << BITRES >> 1) {
        1
    } else {
        let val = EXP2_TABLE8[(qb & 0x7) as usize] as i32;
        let shift = 14 - (qb >> BITRES);
        let raw = if (0..32).contains(&shift) {
            val >> shift
        } else {
            0
        };
        let qn = (raw + 1) >> 1 << 1;
        qn.min(256)
    }
}

#[derive(Default)]
struct SplitCtx {
    inv: bool,
    imid: i32,
    iside: i32,
    delta: i32,
    itheta: i32,
    qalloc: i32,
}

#[inline(always)]
fn compute_theta(
    ctx: &mut BandCtx,
    n: usize,
    b: &mut i32,
    b_blocks: i32,
    b0: i32,
    lm: i32,
    stereo: bool,
    fill: &mut u32,
) -> SplitCtx {
    let mut sctx = SplitCtx::default();
    let pulse_cap = ctx.m.log_n[ctx.i] as i32 + (lm << BITRES);
    let offset = (pulse_cap >> 1) - if stereo && n == 2 { 16 } else { 4 };
    let mut qn = compute_qn(n, *b, offset, pulse_cap, stereo);

    if stereo && ctx.i >= ctx.intensity {
        qn = 1;
    }

    let mut itheta = 0;
    let tell_start = tell_frac_inline!(ctx.rc);

    if qn != 1 {
        if stereo && n > 2 {
            let p0 = 3;
            let x0 = qn / 2;
            let ft = p0 * (x0 + 1) + x0;
            let fs = ctx.rc.decode(ft as u32);
            if fs < (x0 + 1) as u32 * p0 as u32 {
                itheta = fs as i32 / p0;
            } else {
                itheta = (x0 + 1) + (fs as i32 - (x0 + 1) * p0);
            }
            let (fl, fh) = if itheta <= x0 {
                (p0 * itheta, p0 * (itheta + 1))
            } else {
                (
                    (itheta - 1 - x0) + (x0 + 1) * p0,
                    (itheta - x0) + (x0 + 1) * p0,
                )
            };
            ctx.rc.update(fl as u32, fh as u32, ft as u32);
        } else if b0 > 1 || stereo {
            itheta = ctx.rc.dec_uint((qn + 1) as u32) as i32;
        } else {
            let ft = ((qn >> 1) + 1) * ((qn >> 1) + 1);
            let fm = ctx.rc.decode(ft as u32) as i32;
            if fm < (((qn >> 1) * ((qn >> 1) + 1)) >> 1) {
                itheta = (isqrt32((8 * fm + 1) as u32) as i32 - 1) >> 1;
                let fl = (itheta * (itheta + 1)) >> 1;
                let fs = itheta + 1;
                ctx.rc.update(fl as u32, (fl + fs) as u32, ft as u32);
            } else {
                itheta = (2 * (qn + 1) - isqrt32((8 * (ft - fm - 1) + 1) as u32) as i32) >> 1;
                let fs = qn + 1 - itheta;
                let fl = ft - (((qn + 1 - itheta) * (qn + 2 - itheta)) >> 1);
                ctx.rc.update(fl as u32, (fl + fs) as u32, ft as u32);
            }
        }
        itheta = (itheta as u32 * 16384 / qn as u32) as i32;
    } else if stereo && *b > (2 << BITRES) && ctx.remaining_bits > (2 << BITRES) {
        sctx.inv = ctx.rc.decode_bit_logp(2) && !ctx.disable_inv;
    }

    sctx.itheta = itheta;

    sctx.qalloc = tell_frac_inline!(ctx.rc) - tell_start;
    *b -= sctx.qalloc;

    if itheta == 0 {
        sctx.imid = 32767;
        sctx.iside = 0;
        sctx.delta = -16384;
        *fill &= (1 << b_blocks) - 1;
    } else if itheta == 16384 {
        sctx.imid = 0;
        sctx.iside = 32767;
        sctx.delta = 16384;
        *fill &= ((1 << b_blocks) - 1) << b_blocks;
    } else {
        let imid = bitexact_cos(itheta as i16);
        sctx.imid = imid as i32;
        let iside = bitexact_cos((16384 - itheta) as i16);
        sctx.iside = iside as i32;
        sctx.delta =
            (((n as i32 - 1) << 7) * bitexact_log2tan(sctx.iside, sctx.imid) + 16384) >> 15;
    }
    sctx
}

fn quant_partition(
    ctx: &mut BandCtx,
    x: &mut [f32],
    n: usize,
    b: i32,
    b_blocks: i32,
    lowband: Option<&[f32]>,
    lm: i32,
    gain: f32,
    fill: u32,
) -> u32 {
    let should_split = if lm >= 0 && n > 2 {
        let cache_base = ctx.m.cache.index[(lm + 1) as usize * ctx.m.nb_ebands + ctx.i];
        if cache_base >= 0 {
            let cache = &ctx.m.cache.bits[cache_base as usize..];
            let max_q = cache[0] as usize;
            b > (cache[max_q] as i32) + 12
        } else {
            false
        }
    } else {
        false
    };
    if !should_split {
        return quant_leaf(ctx, x, n, b, b_blocks, lowband, lm, gain, fill);
    }

    let mut b = b;
    let mut fill = fill;
    let mid = n / 2;
    let lm = lm - 1;
    let b0 = b_blocks;
    if b_blocks == 1 {
        fill = (fill & 1) | (fill << 1);
    }
    let b_blocks = (b_blocks + 1) >> 1;

    let sctx = compute_theta(ctx, mid, &mut b, b_blocks, b0, lm, false, &mut fill);

    ctx.remaining_bits -= sctx.qalloc;
    let mut delta = sctx.delta;
    // Give more bits to low-energy MDCTs than they would otherwise deserve.
    if b0 > 1 && (sctx.itheta & 0x3fff) != 0 {
        if sctx.itheta > 8192 {
            delta -= delta >> (4 - lm);
        } else {
            delta = 0.min(delta + ((mid as i32) << BITRES >> (5 - lm)));
        }
    }
    let mut mbits = (0).max((b - delta) / 2).min(b);
    let mut sbits = b - mbits;

    let before = ctx.remaining_bits;
    let (x_mid, x_side) = x.split_at_mut(mid);
    let (low_mid, low_side) = match lowband {
        Some(low) => {
            let (mid, side) = low.split_at(mid);
            (Some(mid), Some(side))
        }
        None => (None, None),
    };
    let mid_gain = gain * (sctx.imid as f32 / 32768.0);
    let side_gain = gain * (sctx.iside as f32 / 32768.0);
    if mbits >= sbits {
        let cm = quant_partition(
            ctx, x_mid, mid, mbits, b_blocks, low_mid, lm, mid_gain, fill,
        );
        let rebalance = mbits - (before - ctx.remaining_bits);
        if rebalance > (3 << 3) && sctx.itheta != 0 {
            sbits += rebalance - (3 << 3);
        }
        cm | quant_partition(
            ctx,
            x_side,
            mid,
            sbits,
            b_blocks,
            low_side,
            lm,
            side_gain,
            fill >> b_blocks,
        ) << (b0 >> 1)
    } else {
        let cm = quant_partition(
            ctx,
            x_side,
            mid,
            sbits,
            b_blocks,
            low_side,
            lm,
            side_gain,
            fill >> b_blocks,
        ) << (b0 >> 1);
        let rebalance = sbits - (before - ctx.remaining_bits);
        if rebalance > (3 << 3) && sctx.itheta != 16384 {
            mbits += rebalance - (3 << 3);
        }
        cm | quant_partition(
            ctx, x_mid, mid, mbits, b_blocks, low_mid, lm, mid_gain, fill,
        )
    }
}

/// A partition that is not split any further: its pulses, or what stands in
/// for them.
#[inline(always)]
fn quant_leaf(
    ctx: &mut BandCtx,
    x: &mut [f32],
    n: usize,
    b: i32,
    b_blocks: i32,
    lowband: Option<&[f32]>,
    lm: i32,
    gain: f32,
    fill: u32,
) -> u32 {
    let mut q = bits2pulses(ctx.m, ctx.i, lm, b);
    let mut curr_bits = pulses2bits(ctx.m, ctx.i, lm, q);
    ctx.remaining_bits -= curr_bits;

    while ctx.remaining_bits < 0 && q > 0 {
        ctx.remaining_bits += curr_bits;
        q -= 1;
        curr_bits = pulses2bits(ctx.m, ctx.i, lm, q);
        ctx.remaining_bits -= curr_bits;
    }

    if q != 0 {
        let k = get_pulses(q);
        return alg_unquant(
            ctx.pulses,
            x,
            n,
            k,
            ctx.spread,
            b_blocks as usize,
            ctx.rc,
            gain,
        );
    }
    let cm_mask = (1u32 << b_blocks) - 1;
    let fill = fill & cm_mask;
    let x = &mut x[..n];
    if fill == 0 {
        x.fill(0.0);
        return 0;
    }
    let mut seed = ctx.seed;
    let cm = if let Some(low) = lowband {
        for (x, &low) in x.iter_mut().zip(&low[..n]) {
            seed = celt_lcg_rand(seed);
            // 1/256, negative where bit 15 is clear.
            *x = low + f32::from_bits((1.0f32 / 256.0).to_bits() | (!seed & 0x8000) << 16);
        }
        fill
    } else {
        for x in x.iter_mut() {
            seed = celt_lcg_rand(seed);
            *x = ((seed as i32 >> 20) as f32) / 16384.0;
        }
        cm_mask
    };
    ctx.seed = seed;
    renormalise_vector(x, n, gain);
    cm
}

/// For each number of interleaved blocks, which place a block goes to.
fn order(stride: usize, hadamard: bool) -> &'static [u8] {
    static ORDERY: [u8; 30] = [
        1, 0, 3, 0, 2, 1, 7, 0, 4, 3, 6, 1, 5, 2, 15, 0, 8, 7, 12, 3, 11, 4, 14, 1, 9, 6, 13, 2,
        10, 5,
    ];
    static PLAIN: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
    if !hadamard {
        return &PLAIN[..stride];
    }
    let offset = match stride {
        4 => 2,
        8 => 6,
        16 => 14,
        _ => 0,
    };
    &ORDERY[offset..offset + stride]
}

/// `n0` rows of `stride` values to `stride` runs of `n0`, the runs in
/// [`order`], or back (`BACK`).
#[inline(always)]
fn turn<const BACK: bool>(x: &mut [f32], n0: usize, stride: usize, hadamard: bool) {
    let n = n0 * stride;
    let x = &mut x[..n];
    let order = order(stride, hadamard);
    let mut tmp = [const { MaybeUninit::<f32>::uninit() }; MAX_PVQ_N];
    let tmp = &mut tmp[..n];
    let mut j = 0;
    // SAFETY: `row + i < n` and `run + j < n` for every `i < stride` and
    // `j < n0`, `order` holding each number below `stride` once: so every
    // value of `tmp` is written before the copy reads it, and inside.
    unsafe {
        let (from, to) = (x.as_ptr(), tmp.as_mut_ptr().cast::<f32>());
        if stride % 4 == 0 {
            while j + 4 <= n0 {
                for i in (0..stride).step_by(4) {
                    let row = |r: usize| (j + r) * stride + i;
                    let run = |c: usize| *order.get_unchecked(i + c) as usize * n0 + j;
                    if BACK {
                        let v = [run(0), run(1), run(2), run(3)].map(|at| F4::load(from.add(at)));
                        for (r, v) in F4::transposed(v).into_iter().enumerate() {
                            v.store(to.add(row(r)));
                        }
                    } else {
                        let v = [row(0), row(1), row(2), row(3)].map(|at| F4::load(from.add(at)));
                        for (c, v) in F4::transposed(v).into_iter().enumerate() {
                            v.store(to.add(run(c)));
                        }
                    }
                }
                j += 4;
            }
        }
        for j in j..n0 {
            for i in 0..stride {
                let (row, run) = (j * stride + i, *order.get_unchecked(i) as usize * n0 + j);
                let (a, b) = if BACK { (run, row) } else { (row, run) };
                *to.add(b) = *from.add(a);
            }
        }
        std::ptr::copy_nonoverlapping(to, x.as_mut_ptr(), n);
    }
}

fn deinterleave_hadamard(x: &mut [f32], n0: usize, stride: usize, hadamard: bool) {
    turn::<false>(x, n0, stride, hadamard);
}

fn interleave_hadamard(x: &mut [f32], n0: usize, stride: usize, hadamard: bool) {
    turn::<true>(x, n0, stride, hadamard);
}

fn quant_band_n1(
    ctx: &mut BandCtx,
    x: &mut [f32],
    y: Option<&mut [f32]>,
    lowband_out: Option<&mut [f32]>,
) -> u32 {
    let mut sign = || {
        let mut sign = 0;
        if ctx.remaining_bits >= 1 << BITRES {
            sign = ctx.rc.dec_bits(1);
            ctx.remaining_bits -= 1 << BITRES;
        }
        if sign != 0 { -1.0 } else { 1.0 }
    };
    x[0] = sign();
    if let Some(y) = y {
        y[0] = sign();
    }
    if let Some(out) = lowband_out {
        out[0] = x[0];
    }
    1
}

#[inline(always)]
fn quant_band(
    ctx: &mut BandCtx,
    x: &mut [f32],
    n: usize,
    b: i32,
    b_blocks: i32,
    lowband: Option<&mut [f32]>,
    lm: i32,
    lowband_out: Option<&mut [f32]>,
    gain: f32,
    fill: u32,
) -> u32 {
    let n0 = n;
    let long_blocks = b_blocks == 1;

    if n == 1 {
        return quant_band_n1(ctx, x, None, lowband_out);
    }

    let mut b_blocks = b_blocks;
    let mut n_b = n / b_blocks as usize;
    let mut time_divide = 0;
    let mut tf_change = ctx.tf_change;
    let recombine = tf_change.max(0);
    let mut fill = fill;
    let mut lowband = lowband;

    static BIT_INTERLEAVE_TABLE: [u8; 16] = [0, 1, 1, 1, 2, 3, 3, 3, 2, 3, 3, 3, 2, 3, 3, 3];

    for k in 0..recombine {
        if let Some(low) = lowband.as_deref_mut() {
            haar1(low, n >> k, 1 << k);
        }
        fill = (BIT_INTERLEAVE_TABLE[(fill & 0xF) as usize] as u32)
            | ((BIT_INTERLEAVE_TABLE[(fill >> 4) as usize] as u32) << 2);
    }
    b_blocks >>= recombine;
    n_b <<= recombine;

    while n_b & 1 == 0 && tf_change < 0 {
        if let Some(low) = lowband.as_deref_mut() {
            haar1(low, n_b, b_blocks as usize);
        }
        fill |= fill << b_blocks;
        b_blocks <<= 1;
        n_b >>= 1;
        time_divide += 1;
        tf_change += 1;
    }

    let (blocks, length) = ((b_blocks << recombine) as usize, n_b >> recombine as usize);
    if b_blocks > 1
        && let Some(low) = lowband.as_deref_mut()
    {
        deinterleave_hadamard(low, length, blocks, long_blocks);
    }

    let mut cm = quant_partition(ctx, x, n, b, b_blocks, lowband.as_deref(), lm, gain, fill);

    if b_blocks > 1 {
        interleave_hadamard(x, length, blocks, long_blocks);
    }

    for _ in 0..time_divide {
        b_blocks >>= 1;
        n_b <<= 1;
        cm |= cm >> b_blocks;
        haar1(x, n_b, b_blocks as usize);
    }

    static BIT_DEINTERLEAVE_TABLE: [u8; 16] = [
        0x00, 0x03, 0x0C, 0x0F, 0x30, 0x33, 0x3C, 0x3F, 0xC0, 0xC3, 0xCC, 0xCF, 0xF0, 0xF3, 0xFC,
        0xFF,
    ];
    for k in 0..recombine {
        cm = BIT_DEINTERLEAVE_TABLE[cm as usize & 0xF] as u32;
        haar1(x, n0 >> k, 1 << k);
    }
    b_blocks <<= recombine;

    if let Some(out) = lowband_out {
        let scale = (n0 as f32).sqrt();
        for (out, &x) in out[..n0].iter_mut().zip(&x[..n0]) {
            *out = scale * x;
        }
    }
    cm & ((1u32 << b_blocks) - 1)
}

fn stereo_merge(x: &mut [f32], y: &mut [f32], mid: f32, n: usize) {
    let (x, y) = (&mut x[..n], &mut y[..n]);
    let mut xp = 0.0f32;
    let mut side_e = 0.0f32;
    for (&x, &y) in x.iter().zip(y.iter()) {
        xp += y * x;
        side_e += y * y;
    }

    xp *= mid;
    let el = mid * mid + side_e - 2.0 * xp;
    let er = mid * mid + side_e + 2.0 * xp;

    if er < 6e-4f32 || el < 6e-4f32 {
        y.copy_from_slice(x);
        return;
    }

    let lgain = 1.0 / el.sqrt();
    let rgain = 1.0 / er.sqrt();

    for (x, y) in x.iter_mut().zip(y) {
        let l = mid * *x;
        let r = *y;
        *x = lgain * (l - r);
        *y = rgain * (l + r);
    }
}

#[inline(always)]
fn special_hybrid_folding(m: &CeltMode, norm: &mut [f32], start: usize, m_val: usize) {
    if start + 2 >= m.e_bands.len() {
        return;
    }
    let n1 = m_val * (m.e_bands[start + 1] - m.e_bands[start]) as usize;
    let n2 = m_val * (m.e_bands[start + 2] - m.e_bands[start + 1]) as usize;
    if n2 <= n1 {
        return;
    }
    let len = n2 - n1;
    let src_start = 2 * n1 - n2;
    if src_start + len <= norm.len() && n1 + len <= norm.len() {
        norm.copy_within(src_start..src_start + len, n1);
    }
}

/// Carve the two lowband views a band needs out of `norm`, the one it folds
/// from as a copy in `scratch` where the band changes it (`copied`): the last
/// band may work on the original.
fn lowband_views<'a>(
    norm: &'a mut [f32],
    scratch: &'a mut [f32],
    copied: bool,
    effective_lowband: i32,
    norm_pos: usize,
    n: usize,
    want_out: bool,
) -> (Option<&'a mut [f32]>, Option<&'a mut [f32]>) {
    let len = norm.len();
    let out = (want_out && norm_pos + n <= len).then_some(norm_pos..norm_pos + n);
    let from = effective_lowband.max(0) as usize;
    if effective_lowband < 0 || from + n > len {
        return (None, out.map(|out| &mut norm[out]));
    }
    if copied {
        let scratch = &mut scratch[..n];
        scratch.copy_from_slice(&norm[from..from + n]);
        return (Some(scratch), out.map(|out| &mut norm[out]));
    }
    // Only the last band comes here, and it leaves nothing for others.
    debug_assert!(out.is_none());
    (Some(&mut norm[from..from + n]), None)
}

#[inline(always)]
fn quant_band_stereo(
    ctx: &mut BandCtx,
    x: &mut [f32],
    y: &mut [f32],
    n: usize,
    b: i32,
    b_blocks: i32,
    lowband: Option<&mut [f32]>,
    lm: i32,
    lowband_out: Option<&mut [f32]>,
    fill: u32,
) -> u32 {
    if n == 1 {
        return quant_band_n1(ctx, x, Some(y), lowband_out);
    }

    let orig_fill = fill;
    let mut fill = fill;
    let mut b = b;
    let sctx = compute_theta(ctx, n, &mut b, b_blocks, b_blocks, lm, true, &mut fill);

    let mid_gain = sctx.imid as f32 / 32768.0;
    let side_gain = sctx.iside as f32 / 32768.0;

    if n == 2 {
        let mut mbits = b;
        let mut sbits = 0;
        if sctx.itheta != 0 && sctx.itheta != 16384 {
            sbits = 1 << BITRES;
        }
        mbits -= sbits;
        ctx.remaining_bits -= sctx.qalloc + sbits;

        let sign = if sbits != 0 {
            ctx.rc.dec_bits(1) as i32
        } else {
            0
        };
        let sign = (1 - 2 * sign) as f32;
        let (coded, other) = if sctx.itheta > 8192 {
            (&mut *y, &mut *x)
        } else {
            (&mut *x, &mut *y)
        };
        let cm = quant_band(
            ctx,
            coded,
            n,
            mbits,
            b_blocks,
            lowband,
            lm,
            lowband_out,
            1.0,
            orig_fill,
        );
        other[0] = -sign * coded[1];
        other[1] = sign * coded[0];

        let (mx0, mx1) = (mid_gain * x[0], mid_gain * x[1]);
        let (sy0, sy1) = (side_gain * y[0], side_gain * y[1]);
        x[0] = mx0 - sy0;
        x[1] = mx1 - sy1;
        y[0] = mx0 + sy0;
        y[1] = mx1 + sy1;
        if sctx.inv {
            y[0] = -y[0];
            y[1] = -y[1];
        }
        return cm;
    }

    ctx.remaining_bits -= sctx.qalloc;
    let mut mbits = (0).max((b - sctx.delta) / 2).min(b);
    let mut sbits = b - mbits;

    let before = ctx.remaining_bits;
    let mut cm;
    if mbits >= sbits {
        cm = quant_band(
            ctx,
            x,
            n,
            mbits,
            b_blocks,
            lowband,
            lm,
            lowband_out,
            1.0,
            fill,
        );
        let rebalance = mbits - (before - ctx.remaining_bits);
        if rebalance > (3 << 3) && sctx.itheta != 0 {
            sbits += rebalance - (3 << 3);
        }
        cm |= quant_band(
            ctx,
            y,
            n,
            sbits,
            b_blocks,
            None,
            lm,
            None,
            side_gain,
            fill >> b_blocks,
        );
    } else {
        cm = quant_band(
            ctx,
            y,
            n,
            sbits,
            b_blocks,
            None,
            lm,
            None,
            side_gain,
            fill >> b_blocks,
        );
        let rebalance = sbits - (before - ctx.remaining_bits);
        if rebalance > (3 << 3) && sctx.itheta != 16384 {
            mbits += rebalance - (3 << 3);
        }
        cm |= quant_band(
            ctx,
            x,
            n,
            mbits,
            b_blocks,
            lowband,
            lm,
            lowband_out,
            1.0,
            fill,
        );
    }

    stereo_merge(x, y, mid_gain, n);
    if sctx.inv {
        for y in y[..n].iter_mut() {
            *y = -*y;
        }
    }
    cm
}

pub fn quant_all_bands(
    m: &CeltMode,
    start: usize,
    end: usize,
    x: &mut [f32],
    mut y: Option<&mut [f32]>,
    collapse_masks: &mut [u32],
    pulses: &[i32],
    short_blocks: bool,
    spread: i32,
    dual_stereo: &mut bool,
    intensity: usize,
    tf_res: &[i32],
    total_bits: i32,
    balance: &mut i32,
    rc: &mut RangeCoder,
    lm: i32,
    coded_bands: i32,
    disable_inv: bool,
    seed: &mut u32,
    scratch: &mut BandScratch,
) {
    let mut balance_val = *balance;
    let b_blocks = if short_blocks { 1 << lm } else { 1 };
    let c_channels = if y.is_some() { 2 } else { 1 };
    let m_val = 1usize << lm as usize;

    let e_bands = &m.e_bands;
    let norm_offset = m_val * (e_bands[start] as usize);
    let norm_size = m_val * (e_bands[m.nb_ebands - 1] as usize) - norm_offset;
    let norm = &mut scratch.norm[..norm_size];
    let norm2 = &mut scratch.norm2[..norm_size];

    let mut lowband_offset: usize = 0;
    let mut update_lowband = true;
    let mut ctx = BandCtx {
        m,
        i: start,
        rc,
        spread,
        remaining_bits: 0,
        tf_change: 0,
        intensity,
        disable_inv,
        seed: *seed,
        pulses: &mut scratch.pulses,
    };

    for i in start..end {
        let offset = m_val * e_bands[i] as usize;
        let n = m_val * (e_bands[i + 1] - e_bands[i]) as usize;
        // A malformed frame (inconsistent LM / band layout vs the buffer) can push
        // this band past the frequency buffer; bail instead of slicing out of
        // bounds (decode-path DoS). Valid streams never exceed it, so it's inert.
        let y_len = y.as_deref().map_or(usize::MAX, <[f32]>::len);
        if offset + n > x.len() || offset + n > y_len {
            break;
        }
        let last = i == end - 1;

        let tell = tell_frac_inline!(ctx.rc);
        if i != start {
            balance_val -= tell;
        }
        let remaining_bits = total_bits - tell - 1;

        let mut b = 0i32;
        if i < coded_bands as usize {
            let curr_balance = celt_sudiv(balance_val, 3i32.min(coded_bands - i as i32));
            b = 0i32.max(16383i32.min((remaining_bits + 1).min(pulses[i] + curr_balance)));
        }

        let norm_pos = offset - norm_offset;
        let tf_change = tf_res[i];

        if (offset as isize - n as isize >= norm_offset as isize || i == start + 1)
            && (update_lowband || lowband_offset == 0)
        {
            lowband_offset = i;
        }

        if i == start + 1 {
            special_hybrid_folding(m, norm, start, m_val);
            if *dual_stereo {
                special_hybrid_folding(m, norm2, start, m_val);
            }
        }

        let mut effective_lowband: i32 = -1;
        let (mut x_cm, mut y_cm);
        if lowband_offset != 0 && (spread != SPREAD_AGGRESSIVE || b_blocks > 1 || tf_change < 0) {
            effective_lowband = 0i32.max(
                (m_val * e_bands[lowband_offset] as usize) as i32 - norm_offset as i32 - n as i32,
            );
            let el_abs = effective_lowband as usize + norm_offset;

            let mut fold_start = lowband_offset;
            while fold_start > 0 {
                fold_start -= 1;
                if m_val * (e_bands[fold_start] as usize) <= el_abs {
                    break;
                }
            }

            let mut fold_end = lowband_offset.saturating_sub(1);
            loop {
                fold_end += 1;
                if fold_end >= i || m_val * (e_bands[fold_end] as usize) >= el_abs + n {
                    break;
                }
            }

            x_cm = 0;
            y_cm = 0;
            let mut fi = fold_start;
            loop {
                x_cm |= collapse_masks[fi * c_channels];
                y_cm |= collapse_masks[fi * c_channels + c_channels - 1];
                fi += 1;
                if fi >= fold_end {
                    break;
                }
            }
        } else {
            x_cm = (1u32 << b_blocks) - 1;
            y_cm = (1u32 << b_blocks) - 1;
        }

        ctx.i = i;
        ctx.remaining_bits = remaining_bits;
        ctx.tf_change = tf_change;

        let x_band = &mut x[offset..offset + n];
        let copied = !(i >= m.eff_ebands || last);
        if *dual_stereo && i == intensity {
            *dual_stereo = false;
            for (norm, &norm2) in norm[..norm_pos].iter_mut().zip(&norm2[..norm_pos]) {
                *norm = 0.5 * (*norm + norm2);
            }
        }

        let low = &mut scratch.lowband;
        if *dual_stereo {
            let y_band = &mut y.as_mut().unwrap()[offset..offset + n];
            let (from, out) =
                lowband_views(norm, low, copied, effective_lowband, norm_pos, n, !last);
            x_cm = quant_band(
                &mut ctx,
                x_band,
                n,
                b / 2,
                b_blocks,
                from,
                lm,
                out,
                1.0,
                x_cm,
            );
            let (from, out) =
                lowband_views(norm2, low, copied, effective_lowband, norm_pos, n, !last);
            y_cm = quant_band(
                &mut ctx,
                y_band,
                n,
                b / 2,
                b_blocks,
                from,
                lm,
                out,
                1.0,
                y_cm,
            );
        } else {
            let (from, out) =
                lowband_views(norm, low, copied, effective_lowband, norm_pos, n, !last);
            x_cm = if let Some(y) = y.as_mut() {
                let y_band = &mut y[offset..offset + n];
                quant_band_stereo(
                    &mut ctx,
                    x_band,
                    y_band,
                    n,
                    b,
                    b_blocks,
                    from,
                    lm,
                    out,
                    x_cm | y_cm,
                )
            } else {
                quant_band(&mut ctx, x_band, n, b, b_blocks, from, lm, out, 1.0, x_cm)
            };
            y_cm = x_cm;
        }

        collapse_masks[i * c_channels] = x_cm & 0xFF;
        if c_channels == 2 {
            collapse_masks[i * c_channels + 1] = y_cm & 0xFF;
        }

        balance_val += pulses[i] + tell;
        update_lowband = b > ((n as i32) << BITRES);
    }
    *balance = balance_val;
    *seed = ctx.seed;
}

pub fn log2amp(m: &CeltMode, end: usize, band_e: &mut [f32], band_log_e: &[f32], channels: usize) {
    for c in 0..channels {
        for i in 0..end {
            band_e[c * m.nb_ebands + i] = band_log_e[c * m.nb_ebands + i] + m.e_means[i];
        }
    }
}

/// A gain from its logarithm.
#[inline(always)]
pub(crate) fn exp2_db(x: f32) -> f32 {
    #[cfg(any(target_arch = "aarch64", target_arch = "arm64ec"))]
    return super::exp2::exp2(x);
    #[cfg(not(any(target_arch = "aarch64", target_arch = "arm64ec")))]
    (2.0f32).powf(x)
}

/// The same from another function of the system's.
#[inline(always)]
pub(crate) fn exp2(x: f32) -> f32 {
    #[cfg(any(target_arch = "aarch64", target_arch = "arm64ec"))]
    return super::exp2::exp2(x);
    #[cfg(not(any(target_arch = "aarch64", target_arch = "arm64ec")))]
    x.exp2()
}

/// The bands `start..end` of `x` at their energies, and zero around them.
pub fn denormalise_bands(
    m: &CeltMode,
    x: &[f32],
    freq: &mut [f32],
    band_e: &[f32],
    start: usize,
    end: usize,
    channels: usize,
    m_val: usize,
) {
    let lm = m_val.trailing_zeros() as usize;
    let frame_size = m.short_mdct_size << lm;
    for c in 0..channels {
        let (x, freq) = (
            &x[c * frame_size..][..frame_size],
            &mut freq[c * frame_size..][..frame_size],
        );
        let edge = |i: usize| (m.e_bands[i] as usize) << lm;
        freq[..edge(start)].fill(0.0);
        for i in start..end {
            // Match C: celt_exp2_db(MIN32(32.f, lg)), the gain capped to prevent overflow.
            let g = exp2_db(band_e[c * m.nb_ebands + i].min(32.0));
            for (to, &from) in freq[edge(i)..edge(i + 1)]
                .iter_mut()
                .zip(&x[edge(i)..edge(i + 1)])
            {
                *to = from * g;
            }
        }
        freq[edge(end)..].fill(0.0);
    }
}

pub fn celt_lcg_rand(seed: u32) -> u32 {
    seed.wrapping_mul(1664525).wrapping_add(1013904223)
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64", target_arch = "arm64ec"))]
#[cfg_attr(target_arch = "x86_64", target_feature(enable = "avx2,fma"))]
unsafe fn renormalise_vector_avx2(x: &mut [f32], n: usize, gain: f32) {
    use crate::opus::x86_intrinsics::*;

    // The loads and stores below walk `n` elements; trimming to `n` here is
    // what puts them in bounds.
    let x = &mut x[..n];

    let mut i = 0usize;

    let mut acc0 = _mm256_setzero_ps();
    let mut acc1 = _mm256_setzero_ps();

    while i + 16 <= n {
        let v0 = _mm256_loadu_ps(x.as_ptr().add(i));
        let v1 = _mm256_loadu_ps(x.as_ptr().add(i + 8));
        acc0 = _mm256_fmadd_ps(v0, v0, acc0);
        acc1 = _mm256_fmadd_ps(v1, v1, acc1);
        i += 16;
    }

    if i + 8 <= n {
        let v0 = _mm256_loadu_ps(x.as_ptr().add(i));
        acc0 = _mm256_fmadd_ps(v0, v0, acc0);
        i += 8;
    }

    let acc = _mm256_add_ps(acc0, acc1);
    let hi = _mm256_extractf128_ps(acc, 1);
    let lo = _mm256_castps256_ps128(acc);
    let s4 = _mm_add_ps(lo, hi);
    let t1 = _mm_movehl_ps(s4, s4);
    let s2 = _mm_add_ps(s4, t1);
    let t2 = _mm_shuffle_ps(s2, s2, 0x55);
    let mut e = 1e-15f32 + _mm_cvtss_f32(_mm_add_ss(s2, t2));

    for &v in &x[i..n] {
        e += v * v;
    }

    let norm = gain / e.sqrt();
    let vnorm = _mm256_set1_ps(norm);

    i = 0;
    while i + 16 <= n {
        let v0 = _mm256_loadu_ps(x.as_ptr().add(i));
        let v1 = _mm256_loadu_ps(x.as_ptr().add(i + 8));
        _mm256_storeu_ps(x.as_mut_ptr().add(i), _mm256_mul_ps(v0, vnorm));
        _mm256_storeu_ps(x.as_mut_ptr().add(i + 8), _mm256_mul_ps(v1, vnorm));
        i += 16;
    }
    while i + 8 <= n {
        let v = _mm256_loadu_ps(x.as_ptr().add(i));
        _mm256_storeu_ps(x.as_mut_ptr().add(i), _mm256_mul_ps(v, vnorm));
        i += 8;
    }
    for v in &mut x[i..n] {
        *v *= norm;
    }
}

/// `x` to the length `gain`. Which sums go into the length's rounding is what
/// opus-pure does on the same processor: lanes with fused additions where there
/// is AVX2 and the vector is long enough, plain ones else.
pub fn renormalise_vector(x: &mut [f32], n: usize, gain: f32) {
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64", target_arch = "arm64ec"))]
    if n >= 16 && have_avx2_fma() {
        // SAFETY: the processor has both, as just asked.
        unsafe { renormalise_vector_avx2(x, n, gain) };
        return;
    }
    let x = &mut x[..n];
    let mut e = 1e-15f32;
    for &x in x.iter() {
        e += x * x;
    }
    let norm = gain / e.sqrt();
    for x in x.iter_mut() {
        *x *= norm;
    }
}

pub fn anti_collapse(
    m: &CeltMode,
    x_buf: &mut [f32],
    collapse_masks: &[u32],
    lm: i32,
    channels: usize,
    size: usize,
    start: usize,
    end: usize,
    log_e: &[f32],
    prev1_log_e: &[f32],
    prev2_log_e: &[f32],
    pulses: &[i32],
    mut seed: u32,
) -> u32 {
    for i in start..end {
        let n0 = (m.e_bands[i + 1] - m.e_bands[i]) as usize;
        let depth = if n0 > 0 {
            ((1 + pulses[i]) / n0 as i32) >> lm
        } else {
            0
        };

        let thresh = 0.5 * exp2(-(0.125 * depth as f32));
        let sqrt_1 = 1.0 / ((n0 << lm) as f32).sqrt();

        for c in 0..channels {
            let p1 = prev1_log_e[c * m.nb_ebands + i];
            let p2 = prev2_log_e[c * m.nb_ebands + i];

            let (p1_adj, p2_adj) = if channels == 1 && prev1_log_e.len() >= 2 * m.nb_ebands {
                (
                    p1.max(prev1_log_e[m.nb_ebands + i]),
                    p2.max(prev2_log_e[m.nb_ebands + i]),
                )
            } else {
                (p1, p2)
            };

            let e_diff = log_e[c * m.nb_ebands + i] - p1_adj.min(p2_adj);
            let e_diff = e_diff.max(0.0);

            let mut r = 2.0 * exp2(-e_diff);
            if lm == 3 {
                r *= std::f32::consts::SQRT_2;
            }
            r = r.min(thresh);
            r *= sqrt_1;

            let x_offset = c * size + ((m.e_bands[i] as usize) << lm);
            let mut renormalize = false;
            for k in 0..(1 << lm) {
                if (collapse_masks[i * channels + c] & (1 << k)) == 0 {
                    for j in 0..n0 {
                        seed = celt_lcg_rand(seed);
                        x_buf[x_offset + (j << lm) + k] = if (seed & 0x8000) != 0 { r } else { -r };
                    }
                    renormalize = true;
                }
            }
            if renormalize {
                renormalise_vector(&mut x_buf[x_offset..x_offset + (n0 << lm)], n0 << lm, 1.0);
            }
        }
    }
    seed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roots_are_whole_and_rounded_down() {
        let right = |v: u32| {
            let root = u64::from(isqrt32(v));
            root * root <= u64::from(v) && (root + 1) * (root + 1) > u64::from(v)
        };
        assert!((0..1 << 20).all(right));
        assert!(
            (1..=u32::from(u16::MAX)).all(|r| right(r * r - 1) && right(r * r) && right(r * r + 1))
        );
        assert!(right(u32::MAX));
    }
}
