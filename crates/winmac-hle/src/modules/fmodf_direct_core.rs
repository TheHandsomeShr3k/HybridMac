use super::{NORMAL, NORMALS, SIGN};

/// The remainder where the number itself is it or one division gives it. Zeros and denormal numbers are left to Wine's
/// without `BELOW`.
#[cfg(target_arch = "x86_64")]
#[inline]
#[target_feature(enable = "sse4.1")]
pub(super) fn divided<const BELOW: bool>(x: f32, y: f32) -> Option<f32> {
    let (ax, ay) = (x.to_bits() & !SIGN, y.to_bits() & !SIGN);
    if ay.wrapping_sub(NORMAL) >= NORMALS || !BELOW && ax.wrapping_sub(NORMAL) >= NORMALS {
        return None;
    }
    // A zero and a denormal number too: Wine's compares the same bits and hands the number back.
    if ax < ay {
        return Some(x);
    }
    if ax >= NORMAL + NORMALS || ax.wrapping_sub(ay) >= 26 << 23 {
        return None;
    }
    let (dx, dy) = (f64::from(x), f64::from(y));
    // The exponent guard bounds the quotient below 2^26, so this truncates exactly toward zero.
    let quotient = (dx / dy) as i32;
    let rest = dx - f64::from(quotient) * dy;
    let short = rest as f32;
    if short.to_bits() & !SIGN >= NORMAL {
        Some(short)
    } else if rest == 0.0 {
        Some(f32::from_bits(x.to_bits() & SIGN))
    } else {
        None
    }
}

/// # Safety
/// SSE4.1, which Rosetta has and the title asks for (it needs AVX2).
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse4.1")]
pub(super) unsafe extern "C" fn fmodf<const BELOW: bool>(x: f32, y: f32) -> f32 {
    match divided::<BELOW>(x, y) {
        Some(rest) => rest,
        // SAFETY: the host's function of this type; it is there, or this one is not bound.
        None => super::host_fallback().map_or(f32::NAN, |host| unsafe { host(x, y) }),
    }
}

/// Calls with a zero, by the quotient: below 1, 2, 2^3, 2^9, 2^26, and those left to Wine's.
#[cfg_attr(target_arch = "arm64ec", allow(dead_code))]
pub(super) fn class<const BELOW: bool>(x: f32, y: f32) -> usize {
    let (ax, ay) = (x.to_bits() & !SIGN, y.to_bits() & !SIGN);
    if ay.wrapping_sub(NORMAL) >= NORMALS || ax >= NORMAL + NORMALS || !BELOW && ax < NORMAL {
        return 6;
    }
    match (ax < ay, ax.wrapping_sub(ay) >> 23) {
        _ if ax == 0 => 0,
        (true, _) => 1,
        (_, 0) => 2,
        (_, 1..=2) => 3,
        (_, 3..=8) => 4,
        (_, 9..=25) => 5,
        _ => 6,
    }
}

/// # Safety
/// As [`fmodf`].
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse4.1")]
pub(super) unsafe extern "C" fn counted<const BELOW: bool>(x: f32, y: f32) -> f32 {
    super::record_call(class::<BELOW>(x, y));
    // SAFETY: as this function.
    unsafe { fmodf::<BELOW>(x, y) }
}
