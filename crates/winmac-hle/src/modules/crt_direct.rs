//! macOS port (`WINMAC_CRT_DIRECT=1`; off unless set): the title's `exp2f`, `expf`, `sinf`, `cosf` and `atan2f`, the
//! same to the bit as Wine's.
//!
//! The title calls these five some 130,000 times a frame while driving (`WINMAC_CALL_CENSUS`, run B13-03). Wine's are
//! plain C: they pass values through the stack to order them, round by a call into whole-number code, find the quadrant
//! of an angle by a row of branches and the interval of an arc tangent by five calls. Under Rosetta each call and each
//! wrong guess costs as much as a dozen of the sums themselves.
//!
//! Ours (`crt_direct/*.s`) do the same sums in the same order and leave out the rest, so the result is the same whatever
//! the rounding mode and the treatment of denormal numbers. What they do not take (numbers without an end, denormal
//! ones, results out of range with their error, angles past nine eighths of a circle) goes to Wine's as it came. The
//! exceptions left in the register are the same as well, but `cosf` may leave "inexact" where a cosine comes out exact.
//!
//! Before they are bound they are compared with Wine's on some 300,000 numbers ([`same`]); one difference and the title
//! keeps Wine's. `WINMAC_CRT_DIRECT=check` asks both at every call, hands the title Wine's result and logs every ten
//! seconds (`crt check:`) how many differed and how many came in another rounding mode.
//!
//! `WINMAC_CRT_DIRECT=x86` is for a Wine whose library computes otherwise (the ARM64 one fuses products and sums and
//! rounds once): ours are bound there too where they give what Wine's x86-64 library gives ([`RECORD`]). The title then
//! has the numbers it has under Rosetta. What ours leave to Wine's comes from the library that is there.
//!
//! The coefficients are those of Wine's functions, which are musl's: `exp2f`, `expf` (c) 2017-2018 Arm Limited, MIT;
//! `sinf`, `cosf`, `atan2f` (c) 1993 Sun Microsystems, free to use with this notice.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

use crate::{HleExport, HleModule};

/// Environment switch.
pub(crate) const SWITCH: &str = "WINMAC_CRT_DIRECT";

type One = unsafe extern "C" fn(f32) -> f32;
type Two = unsafe extern "C" fn(f32, f32) -> f32;

/// Wine's functions, read by ours for what they leave to them. Filled before one of ours is called.
static EXP2F: AtomicUsize = AtomicUsize::new(0);
static EXPF: AtomicUsize = AtomicUsize::new(0);
static SINF: AtomicUsize = AtomicUsize::new(0);
static COSF: AtomicUsize = AtomicUsize::new(0);
static ATAN2F: AtomicUsize = AtomicUsize::new(0);

/// The names, Wine's functions and ours, in this order everywhere.
const NAMES: [&str; 5] = ["exp2f", "expf", "sinf", "cosf", "atan2f"];
static HOSTS: [&AtomicUsize; 5] = [&EXP2F, &EXPF, &SINF, &COSF, &ATAN2F];

/// Powers of two and of e; the places are written out in `exp2f.s` and `expf.s`.
#[repr(C, align(64))]
struct Powers {
    /// 2^(i/32), less i in the exponent's place.
    roots: [u64; 32],
    shift_32nds: f64,
    shift: f64,
    /// The series' third and first, second and zeroth coefficient, for 2^r and for e^(r ln2/32).
    two: [[f64; 2]; 2],
    e: [[f64; 2]; 2],
    /// 32 / ln 2.
    steps: f64,
    /// The bits of a half, without the sign's place.
    half: u64,
}

const fn two_to(power: i64) -> f64 {
    f64::from_bits(((1023 + power) as u64) << 52)
}

const C3: f64 = f64::from_bits(0x3fac_6af8_4b91_2394);
const C2: f64 = f64::from_bits(0x3fce_bfce_50fa_c4f3);
const C1: f64 = f64::from_bits(0x3fe6_2e42_ff0c_52d6);

static POWERS: Powers = Powers {
    roots: [
        0x3ff0_0000_0000_0000, 0x3fef_d9b0_d315_8574, 0x3fef_b558_6cf9_890f, 0x3fef_9301_d012_5b51,
        0x3fef_72b8_3c7d_517b, 0x3fef_5487_3168_b9aa, 0x3fef_387a_6e75_6238, 0x3fef_1e9d_f51f_dee1,
        0x3fef_06fe_0a31_b715, 0x3fee_f1a7_373a_a9cb, 0x3fee_dea6_4c12_3422, 0x3fee_ce08_6061_892d,
        0x3fee_bfda_d536_2a27, 0x3fee_b42b_569d_4f82, 0x3fee_ab07_dd48_5429, 0x3fee_a47e_b03a_5585,
        0x3fee_a09e_667f_3bcd, 0x3fee_9f75_e8ec_5f74, 0x3fee_a114_73eb_0187, 0x3fee_a589_994c_ce13,
        0x3fee_ace5_422a_a0db, 0x3fee_b737_b0cd_c5e5, 0x3fee_c491_82a3_f090, 0x3fee_d503_b23e_255d,
        0x3fee_e89f_995a_d3ad, 0x3fee_ff76_f2fb_5e47, 0x3fef_199b_dd85_529c, 0x3fef_3720_dcef_9069,
        0x3fef_5818_dcfb_a487, 0x3fef_7c97_337b_9b5f, 0x3fef_a4af_a2a4_90da, 0x3fef_d076_5b6e_4540,
    ],
    shift_32nds: 1.5 * two_to(47),
    shift: 1.5 * two_to(52),
    two: [[C3, C1], [C2, 1.0]],
    e: [[C3 * two_to(-15), C1 * two_to(-5)], [C2 * two_to(-10), 1.0]],
    steps: f64::from_bits(0x4047_1547_652b_82fe),
    half: 0.5_f64.to_bits() << 1,
};

/// Sine and cosine; the places are written out in `angle*.s`, counted from `quarters[5]`.
#[repr(C, align(64))]
struct Angles {
    /// Quarters of the circle from -4 to 4; those outside only come in another rounding mode and fail the test after it.
    quarters: [f64; 11],
    /// 2 / pi.
    per_quarter: f64,
    /// The sine's second and fourth, first and third coefficient.
    sine: [[f64; 2]; 2],
    shift: f64,
    /// The cosine's, the last first.
    cosine: [f64; 6],
    /// Where Wine's short series end (|y| < 7.8175831586122513e-03) and how far it is from there to a quarter of pi: bits
    /// without the sign's place.
    short: u64,
    long: u64,
}

const PIO2: f64 = std::f64::consts::FRAC_PI_2;
const SHORT: u64 = 0x3f80_02aa_4000_0000;

static ANGLES: Angles = Angles {
    quarters: [0.0, -4.0 * PIO2, -3.0 * PIO2, -2.0 * PIO2, -PIO2, 0.0, PIO2, 2.0 * PIO2, 3.0 * PIO2, 4.0 * PIO2, 0.0],
    per_quarter: f64::from_bits(0x3fe4_5f30_6dc9_c883),
    sine: [
        [f64::from_bits(0x3f81_1111_1111_1111), f64::from_bits(0x3ec7_1de3_a556_c734)],
        [f64::from_bits(0xbfc5_5555_5555_5555), f64::from_bits(0xbf2a_01a0_1a01_a01a)],
    ],
    shift: 1.5 * two_to(52),
    cosine: [
        f64::from_bits(0xbe92_7e4f_b778_9f5c),
        f64::from_bits(0x3efa_01a0_1a01_a01a),
        f64::from_bits(0xbf56_c16c_16c1_6c17),
        f64::from_bits(0x3fa5_5555_5555_5555),
        -0.5,
        1.0,
    ],
    short: SHORT << 1,
    long: (std::f64::consts::FRAC_PI_4.to_bits() - SHORT) << 1,
};

/// The arc tangent; the places are written out in `atan2f.s`.
#[repr(C, align(64))]
struct Arcs {
    no_sign: [u32; 4],
    /// The series' coefficients: fourth and third, second and first, zeroth.
    series: [[f32; 4]; 3],
    /// By the signs of y (1) and x (2).
    halves: [Half; 4],
    /// By the interval of the quotient, from 7/16 on.
    intervals: [Interval; 4],
    /// The interval's place in `intervals`, in bytes, by the quotient's upper bits less 0xfb8.
    which: [u8; 80],
}

#[repr(C)]
struct Half {
    sign: [u32; 4],
    /// Added before the sign and after it.
    before: f32,
    after: f32,
    _pad: [u32; 2],
}

/// Reduced to (a t + b) / (c t + d); the arc tangent of what is taken off, in two parts.
#[repr(C)]
struct Interval {
    a: f32,
    c: f32,
    b: f32,
    d: f32,
    high: f32,
    low: f32,
    _pad: [u32; 2],
}

const fn half(sign: u32, before: f32, after: f32) -> Half {
    Half { sign: [sign, 0, 0, 0], before, after, _pad: [0; 2] }
}

const fn interval([a, b]: [f32; 2], [c, d]: [f32; 2], high: u32, low: u32) -> Interval {
    Interval { a, c, b, d, high: f32::from_bits(high), low: f32::from_bits(low), _pad: [0; 2] }
}

/// The interval of each quotient whose upper 14 bits are 0xfb8 (7/16) and more: 7/16 to 11/16, to 19/16, to 39/16, above.
const fn which() -> [u8; 80] {
    let mut table = [0; 80];
    let mut i = 0;
    while i < 80 {
        let from = (0xfb8 + i as u32) << 18;
        table[i] = 32 * ((from >= 0x3f30_0000) as u8 + (from >= 0x3f98_0000) as u8 + (from >= 0x401c_0000) as u8);
        i += 1;
    }
    table
}

const PI_LOW: f32 = f32::from_bits(0x33bb_bd2e);

// The places the code has in numbers.
const _: () = {
    use std::mem::offset_of;
    assert!(offset_of!(Powers, shift_32nds) == 0x100 && offset_of!(Powers, two) == 0x110 && offset_of!(Powers, e) == 0x130 && offset_of!(Powers, half) == 0x158);
    assert!(offset_of!(Angles, per_quarter) == 0x58 && offset_of!(Angles, sine) == 0x60 && offset_of!(Angles, shift) == 0x80 && offset_of!(Angles, long) == 0xc0);
    assert!(offset_of!(Arcs, halves) == 0x40 && offset_of!(Arcs, intervals) == 0xc0 && offset_of!(Arcs, which) == 0x140 && size_of::<Half>() == 32 && size_of::<Interval>() == 32);
};

static ARCS: Arcs = Arcs {
    no_sign: [0x7fff_ffff; 4],
    series: [
        [f32::from_bits(0x3d7c_ac25), f32::from_bits(0xbdda_1247), 0.0, 0.0],
        [f32::from_bits(0x3e11_f50d), f32::from_bits(0xbe4c_ca98), 0.0, 0.0],
        [f32::from_bits(0x3eaa_aaa9), 0.0, 0.0, 0.0],
    ],
    halves: [half(0, 0.0, 0.0), half(1 << 31, 0.0, 0.0), half(1 << 31, PI_LOW, std::f32::consts::PI), half(0, PI_LOW, -std::f32::consts::PI)],
    intervals: [
        interval([2.0, -1.0], [1.0, 2.0], 0x3eed_6338, 0x31ac_3769),
        interval([1.0, -1.0], [1.0, 1.0], 0x3f49_0fda, 0x3322_2168),
        interval([1.0, -1.5], [1.5, 1.0], 0x3f7b_985e, 0x3314_0fb4),
        interval([0.0, -1.0], [1.0, 0.0], 0x3fc9_0fda, 0x33a2_2168),
    ],
    which: which(),
};

/// # Safety
/// SSE3 ([`on`] asks for it) and Wine's functions in their places above; as the C runtime's else. So for all five.
#[unsafe(naked)]
unsafe extern "C" fn exp2f(x: f32) -> f32 {
    core::arch::naked_asm!(".p2align 6", include_str!("crt_direct/exp2f.s"), t = sym POWERS, host = sym EXP2F)
}

#[unsafe(naked)]
unsafe extern "C" fn expf(x: f32) -> f32 {
    core::arch::naked_asm!(".p2align 6", include_str!("crt_direct/expf.s"), t = sym POWERS, host = sym EXPF)
}

#[unsafe(naked)]
unsafe extern "C" fn sinf(x: f32) -> f32 {
    core::arch::naked_asm!(".p2align 6", include_str!("crt_direct/sinf.s"), t = sym ANGLES, host = sym SINF)
}

#[unsafe(naked)]
unsafe extern "C" fn cosf(x: f32) -> f32 {
    core::arch::naked_asm!(".p2align 6", include_str!("crt_direct/cosf.s"), t = sym ANGLES, host = sym COSF)
}

#[unsafe(naked)]
unsafe extern "C" fn atan2f(y: f32, x: f32) -> f32 {
    core::arch::naked_asm!(".p2align 6", include_str!("crt_direct/atan2f.s"), t = sym ARCS, host = sym ATAN2F)
}

const ONES: [One; 4] = [exp2f, expf, sinf, cosf];

/// Ours once more with nobody behind them: what they leave to Wine's gives [`alone::MARK`].
mod alone {
    use super::{ANGLES, ARCS, One, POWERS};

    /// The bits of no number that ours could give.
    pub(super) const MARK: u32 = 0x7fc0_4d4d;

    unsafe extern "C" fn nobody() -> f32 {
        f32::from_bits(MARK)
    }

    #[repr(transparent)]
    struct Behind(#[allow(dead_code)] unsafe extern "C" fn() -> f32);
    static NOBODY: Behind = Behind(nobody);

    macro_rules! alone {
        ($name:ident($($x:ident),+), $file:literal, $table:path) => {
            /// # Safety
            /// SSE3.
            #[unsafe(naked)]
            pub(super) unsafe extern "C" fn $name($($x: f32),+) -> f32 {
                core::arch::naked_asm!(include_str!($file), t = sym $table, host = sym NOBODY)
            }
        };
    }
    alone!(exp2f(x), "crt_direct/exp2f.s", POWERS);
    alone!(expf(x), "crt_direct/expf.s", POWERS);
    alone!(sinf(x), "crt_direct/sinf.s", ANGLES);
    alone!(cosf(x), "crt_direct/cosf.s", ANGLES);
    alone!(atan2f(y, x), "crt_direct/atan2f.s", ARCS);

    pub(super) const ONES: [One; 4] = [exp2f, expf, sinf, cosf];
}

/// What ours give without Wine's on the numbers of [`same`], as one number. The test `the_record_is_wines` holds each of
/// them against Wine's x86-64 library.
const RECORD: u64 = 0xce72_b78f_7385_c902;

fn record() -> u64 {
    let mut all = 0xcbf2_9ce4_8422_2325_u64;
    let mut add = |x: f32| all = (all ^ u64::from(x.to_bits())).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    for ours in alone::ONES {
        // SAFETY: SSE3 is there (`on`); every number is allowed.
        numbers(50_000).for_each(|x| add(unsafe { ours(x) }));
    }
    // SAFETY: as above.
    pairs(50_000).for_each(|(y, x)| add(unsafe { alone::atan2f(y, x) }));
    all
}

/// Puts Wine's functions in their places; whether all are there.
fn hosts() -> bool {
    // SAFETY: NUL-terminated names; only looks the functions up.
    let of = |name: &std::ffi::CStr| unsafe {
        let module = GetModuleHandleA(c"ucrtbase.dll".as_ptr().cast());
        if module.is_null() { None } else { GetProcAddress(module, name.as_ptr().cast()) }
    };
    let names = [c"exp2f", c"expf", c"sinf", c"cosf", c"atan2f"];
    names.iter().zip(HOSTS).all(|(name, place)| {
        let found = of(name).map_or(0, |f| f as *const () as usize);
        place.store(found, Relaxed);
        found != 0
    })
}

/// Wine's function of one number.
fn host_one(which: usize) -> One {
    // SAFETY: `hosts` found it, a function of this type.
    unsafe { std::mem::transmute::<usize, One>(HOSTS[which].load(Relaxed)) }
}

fn host_two() -> Two {
    // SAFETY: as above.
    unsafe { std::mem::transmute::<usize, Two>(ATAN2F.load(Relaxed)) }
}

/// The same bits, or no number from both.
fn equal(ours: f32, theirs: f32) -> bool {
    ours.to_bits() == theirs.to_bits() || ours.is_nan() && theirs.is_nan()
}

/// Where Wine's functions or ours change their way, as bits without the sign: zero, denormal numbers, the ends of the
/// short series, eighths of the circle, the arc tangent's intervals, the ends of the powers' ranges, no end.
const EDGES: [u32; 25] = [
    0, 0x0080_0000, 0x2000_0000, 0x3980_0000, 0x3c00_0000, 0x3c00_1552, 0x3ee0_0000, 0x3f30_0000, 0x3f49_0fda, 0x3f80_0000, 0x3f98_0000, 0x4016_cbe3, 0x401c_0000,
    0x407b_53d1, 0x40af_eddf, 0x40e2_31d5, 0x42b0_0000, 0x42b1_7218, 0x42cf_f1b5, 0x4300_0000, 0x4316_0000, 0x4c80_0000, 0x4dc9_0fdb, 0x6000_0000, 0x7f80_0000,
];

/// `count` numbers for a comparison: around the edges, any bits, and usual sizes.
fn numbers(count: usize) -> impl Iterator<Item = f32> {
    let edges = EDGES.iter().flat_map(|&e| (e.saturating_sub(40)..=e + 40).flat_map(|b| [b, b | 1 << 31]));
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    edges.map(f32::from_bits).chain((0..count).map(move |i| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let bits = (seed >> 20) as u32;
        if i % 4 == 0 { f32::from_bits(bits) } else { (f64::from(bits) / f64::from(1_u32 << 31) - 1.0) as f32 * [8.0, 1.0, 100.0][i % 4 - 1] }
    }))
}

/// Pairs for the arc tangent: each edge with each and their neighbours, then neighbours in `numbers`, any scaled.
fn pairs(count: usize) -> impl Iterator<Item = (f32, f32)> {
    let near = || EDGES.iter().flat_map(|&e| [e.saturating_sub(1), e, e + 1]).flat_map(|b| [f32::from_bits(b), f32::from_bits(b | 1 << 31)]);
    let mut last = 1.0;
    near().flat_map(move |y| near().map(move |x| (y, x))).chain(numbers(count).map(move |n| (std::mem::replace(&mut last, n), n)))
}

/// Whether `ours` give what Wine's give.
fn same(ones: [One; 4], two: Two) -> bool {
    // SAFETY: Wine's functions are in their places; every number is allowed.
    ones.iter().enumerate().all(|(i, ours)| {
        let theirs = host_one(i);
        numbers(50_000).all(|x| unsafe { equal(ours(x), theirs(x)) })
    }) && {
        let theirs = host_two();
        pairs(50_000).all(|(y, x)| unsafe { equal(two(y, x), theirs(y, x)) })
    }
}

/// Asked for, and to the bit what Wine's give (`=x86`: what Wine's x86-64 library gives).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = std::env::var_os(SWITCH).filter(|v| v != "0");
        if asked.is_none() || !std::arch::is_x86_feature_detected!("sse3") {
            return false;
        }
        let there = hosts();
        let same = there && same(ONES, atan2f);
        let bound = same || there && asked.is_some_and(|v| v == "x86") && record() == RECORD;
        tracing::info!(same, bound, "{SWITCH}: the title's exp2f, expf, sinf, cosf and atan2f without Wine");
        bound
    })
}

/// Calls, those that differed, those in another rounding mode, by function (`=check`).
static CHECKED: [[AtomicU64; 3]; 5] = [const { [const { AtomicU64::new(0) }; 3] }; 5];

fn note(which: usize, equal: bool, told: impl FnOnce() -> String) {
    let mut mode = 0_u32;
    // SAFETY: stores the four bytes of the register.
    unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &raw mut mode, options(nostack, preserves_flags)) };
    let [calls, differ, turned] = &CHECKED[which];
    calls.fetch_add(1, Relaxed);
    if mode & 0x6000 != 0 {
        turned.fetch_add(1, Relaxed);
    }
    if !equal && differ.fetch_add(1, Relaxed) < 20 {
        tracing::warn!("crt check: {} differs: {} (mxcsr {mode:#x})", NAMES[which], told());
    }
}

/// # Safety
/// As the function checked.
unsafe extern "C" fn checked_one<const N: usize>(x: f32) -> f32 {
    // SAFETY: the caller's promise.
    let (ours, theirs) = unsafe { (ONES[N](x), host_one(N)(x)) };
    note(N, equal(ours, theirs), || format!("{:#010x} gives {:#010x}, Wine's {:#010x}", x.to_bits(), ours.to_bits(), theirs.to_bits()));
    theirs
}

/// # Safety
/// As the function checked.
unsafe extern "C" fn checked_two(y: f32, x: f32) -> f32 {
    // SAFETY: the caller's promise.
    let (ours, theirs) = unsafe { (atan2f(y, x), host_two()(y, x)) };
    note(4, equal(ours, theirs), || format!("{:#010x}, {:#010x} gives {:#010x}, Wine's {:#010x}", y.to_bits(), x.to_bits(), ours.to_bits(), theirs.to_bits()));
    theirs
}

/// The check's line: calls, differing, in another rounding mode, since the start.
fn checked() -> String {
    let of = |(name, [calls, differ, turned]): (&&str, &[AtomicU64; 3])| format!("{name} {} calls {} differ {} in another rounding mode", calls.load(Relaxed), differ.load(Relaxed), turned.load(Relaxed));
    NAMES.iter().zip(&CHECKED).map(of).collect::<Vec<_>>().join(", ")
}

fn report_every_ten_seconds() {
    let _ = std::thread::Builder::new().name("winmac crt check".into()).spawn(|| {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(10));
            tracing::info!("crt check: since the start {}", checked());
        }
    });
}

pub(crate) fn module() -> HleModule {
    let checks = std::env::var_os(SWITCH).is_some_and(|v| v == "check");
    if checks {
        report_every_ten_seconds();
    }
    let addresses = if checks {
        [checked_one::<0> as *const (), checked_one::<1> as *const (), checked_one::<2> as *const (), checked_one::<3> as *const (), checked_two as *const ()]
    } else {
        [exp2f as *const (), expf as *const (), sinf as *const (), cosf as *const (), atan2f as *const ()]
    };
    let exports = NAMES.iter().zip(addresses).map(|(&name, address)| HleExport { name, address: address as usize }).collect();
    HleModule { name: "crt_direct", dlls: &["api-ms-win-crt-math-*", "ucrtbase.dll"], exports }
}

#[cfg(test)]
mod tests;
