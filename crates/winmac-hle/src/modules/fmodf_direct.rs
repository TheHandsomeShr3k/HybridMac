//! macOS port (`WINMAC_FMODF_DIRECT=1`; off unless set): the title's `fmodf`, the same to the bit as Wine's.
//!
//! The title calls it some 39,000 times a frame while driving (`WINMAC_CALL_CENSUS`, run B8-01).
//! Wine's takes one step for every bit that lies between its arguments. Measured under Rosetta:
//! 8 ns for an angle of a few turns, 30 ns for numbers up to 3,600 taken by 1, 56 ns for quotients
//! from 2^17 on. This one divides once: 3.4 to 5.6 ns.
//!
//! In run B13-03 half of all calls had a number below the divisor and needed no division. The other
//! half went on to Wine's, most likely with a zero (`WINMAC_FMODF_DIRECT=count` tells them apart),
//! and a zero is below the divisor too. With `WINMAC_FMODF_BELOW=1` (off unless set) both come
//! first, with the number itself.
//!
//! Why the result is the same: both arguments have 24 bits, the quotient here stays below 2^26. A
//! quotient that is no whole number lies at least 2^-25 away from the next one, more than a
//! division in doubles is off, so cutting it off gives the true whole number. That number times
//! the divisor fits a double (26 + 24 bits), and the difference is exact. What does not fit
//! (denormal, infinite or no numbers, larger quotients, a denormal result) goes to Wine's.
//!
//! `WINMAC_FMODF_DIRECT=count` counts besides, by the power of two of the quotient, and logs every
//! ten seconds (`fmodf census:`): with the prices above that gives the time gained.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

use crate::{HleExport, HleModule};

/// Environment switch.
pub(crate) const SWITCH: &str = "WINMAC_FMODF_DIRECT";
/// And the one for zeros and denormal numbers: answered here too, not by Wine's.
const BELOW_SWITCH: &str = "WINMAC_FMODF_BELOW";

type Fmodf = unsafe extern "C" fn(f32, f32) -> f32;

const SIGN: u32 = 0x8000_0000;
/// The smallest number that is not denormal, and how many bit patterns there are from it to infinity.
const NORMAL: u32 = 0x0080_0000;
const NORMALS: u32 = 0x7f00_0000;

/// Wine's function.
static HOST: OnceLock<Fmodf> = OnceLock::new();

// ARM64EC: `divided`, `fmodf` and `counted` below stay x86-64 code, compiled for it from this text
// (`tools/macos/arm64ec/stubs.py`), once without zeros and denormal numbers and once with them: the title calls them from
// x86-64 code, and going over into ARM64EC code and back takes longer than a division. They find Wine's function here.
#[cfg(target_arch = "arm64ec")]
#[unsafe(export_name = "winmac_x64_FMODF_HOST")]
static X64_HOST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(target_arch = "arm64ec")]
unsafe extern "C" {
    #[link_name = "winmac_x64_fmodf"]
    fn fmodf(x: f32, y: f32) -> f32;
    #[link_name = "winmac_x64_counted"]
    fn counted(x: f32, y: f32) -> f32;
    #[link_name = "winmac_x64_fmodf_below"]
    fn fmodf_below(x: f32, y: f32) -> f32;
    #[link_name = "winmac_x64_counted_below"]
    fn counted_below(x: f32, y: f32) -> f32;
}

fn host() -> Option<Fmodf> {
    // SAFETY: NUL-terminated names; this is the type of the C runtime's function.
    unsafe {
        let module = GetModuleHandleA(c"ucrtbase.dll".as_ptr().cast());
        if module.is_null() {
            return None;
        }
        let address = GetProcAddress(module, c"fmodf".as_ptr().cast())?;
        #[cfg(target_arch = "arm64ec")]
        X64_HOST.store(address as usize, Relaxed);
        Some(std::mem::transmute::<*const (), Fmodf>(
            address as *const (),
        ))
    }
}

/// The remainder where the number itself is it or one division gives it. Zeros and denormal numbers are left to Wine's
/// without `BELOW`.
#[cfg(target_arch = "x86_64")]
#[inline]
#[target_feature(enable = "sse4.1")]
fn divided<const BELOW: bool>(x: f32, y: f32) -> Option<f32> {
    let (ax, ay) = (x.to_bits() & !SIGN, y.to_bits() & !SIGN);
    if ay.wrapping_sub(NORMAL) >= NORMALS || !BELOW && ax.wrapping_sub(NORMAL) >= NORMALS {
        return None;
    }
    // A zero and a denormal number too: Wine's compares the same bits and hands the number back.
    if ax < ay {
        return Some(x);
    }
    if ax >= NORMAL + NORMALS || ax - ay >= 26 << 23 {
        return None;
    }
    let (dx, dy) = (f64::from(x), f64::from(y));
    let rest = dx - (dx / dy).trunc() * dy;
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
unsafe extern "C" fn fmodf<const BELOW: bool>(x: f32, y: f32) -> f32 {
    match divided::<BELOW>(x, y) {
        Some(rest) => rest,
        // SAFETY: the host's function of this type; it is there, or this one is not bound.
        None => HOST.get().map_or(f32::NAN, |host| unsafe { host(x, y) }),
    }
}

/// Calls with a zero, by the quotient: below 1, 2, 2^3, 2^9, 2^26, and those left to Wine's.
#[cfg_attr(target_arch = "arm64ec", unsafe(export_name = "winmac_x64_CALLS"))]
static CALLS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];

#[cfg_attr(target_arch = "arm64ec", allow(dead_code))] // tests only: `counted` has it compiled into x86-64 code
fn class<const BELOW: bool>(x: f32, y: f32) -> usize {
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
unsafe extern "C" fn counted<const BELOW: bool>(x: f32, y: f32) -> f32 {
    CALLS[class::<BELOW>(x, y)].fetch_add(1, Relaxed);
    // SAFETY: as this function.
    unsafe { fmodf::<BELOW>(x, y) }
}

fn report_every_ten_seconds() {
    let _ = std::thread::Builder::new().name("winmac fmodf census".into()).spawn(|| {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(10));
            let n = CALLS.each_ref().map(|c| c.swap(0, Relaxed));
            let all: u64 = n.iter().sum();
            tracing::info!("fmodf census: {all} calls in 10 s; a zero, quotient below 1, 2, 8, 2^9, 2^26, left to Wine: {n:?}");
        }
    });
}

/// Whether `ours` gives what `host` gives, for ordinary and for awkward numbers.
fn same(ours: Fmodf, host: Fmodf) -> bool {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let awkward = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        6.283_185_5,
        360.0,
        f32::MIN_POSITIVE,
        f32::MAX,
        f32::INFINITY,
        f32::NAN,
        1e-45,
    ];
    let pairs = awkward
        .iter()
        .flat_map(|&x| awkward.iter().map(move |&y| (x, y)));
    pairs
        .chain((0..20_000).map(move |i| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let (a, b) = (seed as u32, (seed >> 32) as u32);
            // Every other pair within 2^32 of each other.
            let b = if i % 2 == 0 {
                b
            } else {
                b & 0x807f_ffff | ((a >> 23 & 0xff).saturating_sub(b >> 23 & 31) << 23)
            };
            (f32::from_bits(a), f32::from_bits(b))
        }))
        .all(|(x, y)| {
            // SAFETY: SSE4.1 as above; the host's function of this type.
            let (ours, theirs) = unsafe { (ours(x, y), host(x, y)) };
            ours.to_bits() == theirs.to_bits() || ours.is_nan() && theirs.is_nan()
        })
}

/// Ours and the one that counts: without zeros and denormal numbers, and with them.
fn both() -> [[Fmodf; 2]; 2] {
    #[cfg(target_arch = "x86_64")]
    {
        [[fmodf::<false>, counted::<false>], [fmodf::<true>, counted::<true>]]
    }
    // By their addresses, as the title calls them. A direct call can be linked past its exit thunk when another object only
    // takes the address: lld keeps the first of the two weak aliases they bring (`tools/macos/arm64ec/jumps.py` looks for that).
    #[cfg(target_arch = "arm64ec")]
    {
        let there: [[Fmodf; 2]; 2] = [[fmodf, counted], [fmodf_below, counted_below]];
        std::hint::black_box(there)
    }
}

/// Ours, with zeros and denormal numbers or without, and the one that counts.
fn ours() -> (bool, [Fmodf; 2]) {
    let below = std::env::var_os(BELOW_SWITCH).is_some_and(|v| v == "1");
    (below, both()[usize::from(below)])
}

/// Asked for, and to the bit what the host gives.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        if std::env::var_os(SWITCH).is_none_or(|v| v == "0") {
            return false;
        }
        // CrossArchitecture has SSE4.1: the title needs AVX2.
        #[cfg(target_arch = "x86_64")]
        if !std::arch::is_x86_feature_detected!("sse4.1") {
            return false;
        }
        let (below, [ours, _]) = ours();
        let same = host().is_some_and(|host| same(ours, *HOST.get_or_init(|| host)));
        tracing::info!(same, "{SWITCH}: the title's fmodf by one division");
        if below {
            tracing::info!(same, "{BELOW_SWITCH}: zeros and denormal numbers without Wine too");
        }
        same
    })
}

pub(crate) fn module() -> HleModule {
    let counts = std::env::var_os(SWITCH).is_some_and(|v| v == "count");
    if counts {
        report_every_ten_seconds();
    }
    let address = ours().1[usize::from(counts)] as *const () as usize;
    HleModule {
        name: "fmodf_direct",
        dlls: &["api-ms-win-crt-math-*", "ucrtbase.dll"],
        exports: vec![HleExport {
            name: "fmodf",
            address,
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_the_bit_what_wine_gives() {
        let host = *HOST.get_or_init(|| host().expect("the C runtime has it"));
        let [[plain, _], [below, _]] = both();
        assert!(same(below, host) && same(plain, host));
        // Usual divisors, whole multiples of them and their neighbours.
        for y in [
            std::f32::consts::TAU,
            std::f32::consts::PI,
            1.0,
            360.0,
            0.1,
            24.0,
            1e-3,
        ] {
            for k in 0..60_000_u32 {
                let middle = (k as f32 * y).to_bits();
                for bits in [middle.saturating_sub(1), middle, middle + 1] {
                    for x in [f32::from_bits(bits), -f32::from_bits(bits)] {
                        // SAFETY: as in `same`.
                        let (ours, without, theirs) = unsafe { (below(x, y), plain(x, y), host(x, y)) };
                        assert_eq!([ours, without].map(f32::to_bits), [theirs.to_bits(); 2], "{x} by {y}");
                    }
                }
            }
        }
    }

    #[test]
    fn another_function_is_refused() {
        unsafe extern "C" fn other(x: f32, y: f32) -> f32 {
            x - (x / y).floor() * y
        }
        HOST.get_or_init(|| host().expect("the C runtime has it"));
        assert!(both().iter().all(|&[ours, _]| !same(ours, other)));
    }

    /// Zeros and denormal numbers as well: answered here, not by Wine's, and with the same bits.
    #[cfg(target_arch = "x86_64")] // `divided` is only there; in an ARM64EC build it is inside the x86-64 code
    #[test]
    fn a_number_below_the_divisor_needs_no_host() {
        let host = *HOST.get_or_init(|| host().expect("the C runtime has it"));
        let denormal = f32::from_bits(NORMAL - 1);
        for y in [1.0, 360.0, -std::f32::consts::TAU, f32::MIN_POSITIVE, f32::MAX] {
            for x in [0.0, -0.0, 1e-45, -1e-45, denormal, -denormal] {
                // SAFETY: as in `same`.
                let (ours, without, theirs) = unsafe { (divided::<true>(x, y), divided::<false>(x, y), host(x, y)) };
                assert_eq!(ours.map(f32::to_bits), Some(x.to_bits()), "{x:e} by {y:e}");
                assert_eq!(without, None, "{x:e} by {y:e}, without {BELOW_SWITCH}");
                assert_eq!(theirs.to_bits(), x.to_bits(), "{x:e} by {y:e}, Wine's");
            }
        }
    }

    /// Divisors that are no normal numbers, and dividends without an end, stay with Wine's.
    #[cfg(target_arch = "x86_64")] // as above
    #[test]
    fn awkward_ones_are_left_to_the_host() {
        for y in [0.0, -0.0, 1e-45, f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
            for x in [0.0, 0.5, 1e-45, f32::INFINITY, f32::NAN] {
                // SAFETY: as in `same`.
                assert_eq!(unsafe { (divided::<true>(x, y), divided::<false>(x, y)) }, (None, None), "{x:e} by {y:e}");
            }
        }
        for x in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN, -f32::NAN] {
            for y in [1.0, 1e30, f32::MAX] {
                // SAFETY: as in `same`.
                assert_eq!(unsafe { (divided::<true>(x, y), divided::<false>(x, y)) }, (None, None), "{x:e} by {y:e}");
            }
        }
    }

    #[test]
    fn classes_by_the_quotient() {
        let of = |x: f32| class::<true>(x, 1.0);
        assert_eq!(
            [0.0, -0.0, 0.5, 1.5, 3.0, 300.0, 70_000.0, 3e7, 1e9].map(of),
            [0, 0, 1, 2, 3, 4, 5, 5, 6]
        );
        assert_eq!([class::<true>(f32::NAN, 1.0), class::<true>(0.0, 0.0), class::<true>(f32::INFINITY, f32::MAX)], [6; 3]);
        assert_eq!([0.0, 1e-45, 0.5, 1.5].map(|x| class::<false>(x, 1.0)), [6, 6, 1, 2]);
    }

    #[test]
    fn answers_for_the_math_library() {
        let module = module();
        assert!(module.serves("api-ms-win-crt-math-l1-1-0.dll") && module.serves("ucrtbase.dll"));
        assert!(!module.serves("api-ms-win-crt-stdio-l1-1-0.dll"));
    }
}
