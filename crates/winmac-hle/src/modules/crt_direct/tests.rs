use super::*;

/// Every rounding mode, and denormal numbers flushed in results, in arguments and in both: the register's values.
const MODES: [u32; 8] = [0x1f80, 0x9f80, 0x1fc0, 0x9fc0, 0x3f80, 0x5f80, 0x7f80, 0xffc0];

fn mode() -> u32 {
    let mut mode = 0_u32;
    // SAFETY: stores the four bytes of the register.
    unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &raw mut mode, options(nostack, preserves_flags)) };
    mode
}

fn set_mode(mode: u32) {
    // SAFETY: a value the register takes; each caller puts the old one back before it computes itself.
    unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &raw const mode, options(nostack, preserves_flags)) };
}

/// Where this thread's error number stands in Wine's library: a result out of range writes it.
fn errno() -> *mut i32 {
    // SAFETY: NUL-terminated names of a library that is loaded and of its function without arguments.
    unsafe {
        let found = GetProcAddress(GetModuleHandleA(c"ucrtbase.dll".as_ptr().cast()), c"_errno".as_ptr().cast()).expect("the library has it");
        std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "C" fn() -> *mut i32>(found)()
    }
}

/// The results in rounding mode `with`; with `flags` each result's exceptions and error number too.
fn results<A: Copy>(with: u32, of: &[A], flags: bool, f: impl Fn(A) -> f32) -> Vec<(u32, u32)> {
    let before = mode();
    let errno = errno();
    let mut all = Vec::with_capacity(of.len());
    set_mode(with);
    for &a in of {
        if flags {
            // SAFETY: this thread's.
            unsafe { *errno = 0 };
            set_mode(with);
        }
        let bits = f(a).to_bits();
        // SAFETY: this thread's.
        all.push((bits, if flags { mode() & 0x3f | (unsafe { *errno } as u32) << 8 } else { 0 }));
    }
    set_mode(before);
    all
}

const INEXACT: u32 = 0x20;

fn no_number(bits: u32) -> bool {
    bits << 1 > 0x7f80_0000 << 1
}

fn compare<A: Copy + std::fmt::Debug>(name: &str, with: u32, of: &[A], flags: bool, ours: impl Fn(A) -> f32, theirs: impl Fn(A) -> f32) {
    let (ours, theirs) = (results(with, of, flags, ours), results(with, of, flags, theirs));
    for ((a, o), t) in of.iter().zip(ours).zip(theirs) {
        // "Inexact" may come on top: the quarter of an angle is rounded where Wine's cosine of 2^-7 comes out exact.
        let same = (o.0 == t.0 || no_number(o.0) && no_number(t.0)) && (o.1 == t.1 || o.1 == t.1 | INEXACT && name == "cosf");
        assert!(same, "{name} of {a:?} with mxcsr {with:#x}: {:#010x} flags {:#x}, Wine's {:#010x} flags {:#x}", o.0, o.1, t.0, t.1);
    }
}

#[test]
fn to_the_bit_what_wine_gives_in_every_mode() {
    assert!(hosts());
    let (one, two): (Vec<f32>, Vec<(f32, f32)>) = (numbers(300_000).collect(), pairs(300_000).collect());
    for with in MODES {
        for (i, ours) in ONES.iter().enumerate() {
            let theirs = host_one(i);
            // SAFETY: SSE3 is there, Wine's functions are in their places, every number is allowed.
            unsafe { compare(NAMES[i], with, &one, false, |x| ours(x), |x| theirs(x)) };
        }
        let theirs = host_two();
        // SAFETY: as above.
        unsafe { compare(NAMES[4], with, &two, false, |(y, x)| atan2f(y, x), |(y, x)| theirs(y, x)) };
    }
}

/// The exceptions a result leaves in the register, and the error number of one out of range, are Wine's too.
#[test]
fn the_same_exceptions_and_errors() {
    assert!(hosts());
    let (one, two): (Vec<f32>, Vec<(f32, f32)>) = (numbers(60_000).collect(), pairs(60_000).collect());
    for (i, ours) in ONES.iter().enumerate() {
        let theirs = host_one(i);
        // SAFETY: as above.
        unsafe { compare(NAMES[i], 0x1f80, &one, true, |x| ours(x), |x| theirs(x)) };
    }
    // The error numbers are seen at all: ERANGE past the largest number, EDOM for an angle without an end.
    for (i, x, number) in [(0, 200.0, 34), (1, 200.0, 34), (2, f32::INFINITY, 33), (3, f32::INFINITY, 33), (0, 1.0, 0), (2, 1.0, 0)] {
        // SAFETY: as above.
        let told = results(0x1f80, &[x], true, |x| unsafe { ONES[i](x) })[0].1 >> 8;
        assert_eq!(told, number, "{} of {x}", NAMES[i]);
    }
    let theirs = host_two();
    // SAFETY: as above.
    unsafe { compare(NAMES[4], 0x1f80, &two, true, |(y, x)| atan2f(y, x), |(y, x)| theirs(y, x)) };
}

/// The usual numbers are answered here: with nobody to hand them to, the results are still Wine's.
#[test]
fn usual_numbers_need_no_wine() {
    use alone::{atan2f, cosf, exp2f, expf, sinf};
    assert!(hosts());
    let steps = |from: f32, to: f32| (0..=20_000).map(move |i| from + (to - from) * i as f32 / 20_000.0);
    // SAFETY: as above.
    unsafe {
        for x in steps(-127.9, 127.9) {
            assert_eq!(exp2f(x).to_bits(), host_one(0)(x).to_bits(), "exp2f {x}");
        }
        for x in steps(-87.9, 87.9) {
            assert_eq!(expf(x).to_bits(), host_one(1)(x).to_bits(), "expf {x}");
        }
        for x in steps(-7.0, 7.0).chain(steps(-0.0078, 0.0078)) {
            // The ends of the series near whole quarters, and what is under 2^-12, stay Wine's.
            let rest = (x / (PIO2 as f32)).round().mul_add(-(PIO2 as f32), x);
            if rest.abs() < 0.0079 && x.abs() > 0.0078 || x != 0.0 && x.abs() < 0.000_25 {
                continue;
            }
            assert_eq!(sinf(x).to_bits(), host_one(2)(x).to_bits(), "sinf {x}");
            assert_eq!(cosf(x).to_bits(), host_one(3)(x).to_bits(), "cosf {x}");
        }
        for (i, y) in steps(-3.0, 3.0).enumerate() {
            let x = (i % 173) as f32 / 40.0 - 2.1;
            if x.abs() > 0.01 && y.abs() > 0.01 && x != 1.0 {
                assert_eq!(atan2f(y, x).to_bits(), host_two()(y, x).to_bits(), "atan2f {y} {x}");
            }
        }
        assert_eq!([atan2f(0.0, 3.0).to_bits(), atan2f(-0.0, 0.5).to_bits()], [0, 1 << 31]);
        assert_eq!([sinf(0.0).to_bits(), sinf(-0.0).to_bits(), cosf(-0.0).to_bits(), exp2f(0.0).to_bits(), expf(-0.0).to_bits()], [0, 1 << 31, 0x3f80_0000, 0x3f80_0000, 0x3f80_0000]);
    }
}

/// `RECORD` is what ours give without Wine's, and each of these numbers is Wine's x86-64 library's: there is its other
/// half, the numbers ours leave to it.
#[test]
fn the_record_is_wines() {
    assert!(hosts());
    let (mut ours, mut left) = (0_u32, 0_u32);
    let mut hold = |o: f32, w: f32, what: &dyn std::fmt::Debug| {
        if o.to_bits() == alone::MARK {
            left += 1;
        } else {
            ours += 1;
            assert_eq!(o.to_bits(), w.to_bits(), "{what:?}");
        }
    };
    for (i, f) in alone::ONES.iter().enumerate() {
        // SAFETY: as above.
        numbers(50_000).for_each(|x| hold(unsafe { f(x) }, unsafe { host_one(i)(x) }, &(NAMES[i], x)));
    }
    // SAFETY: as above.
    pairs(50_000).for_each(|(y, x)| hold(unsafe { alone::atan2f(y, x) }, unsafe { host_two()(y, x) }, &(y, x)));
    assert!(ours > 100_000 && left > 10_000, "{ours} here, {left} left to Wine's");
    assert_eq!(record(), RECORD, "the record is {:#x}", record());
}

#[test]
fn other_functions_are_refused() {
    assert!(hosts());
    assert!(same(ONES, atan2f));
    unsafe extern "C" fn other(y: f32, x: f32) -> f32 {
        // SAFETY: as above.
        unsafe { atan2f(y, x) + 0.0 * x }
    }
    unsafe extern "C" fn nearly(x: f32) -> f32 {
        // SAFETY: as above.
        let y = unsafe { sinf(x) };
        if x == 1.0 { f32::from_bits(y.to_bits() + 1) } else { y }
    }
    assert!(!same(ONES, other), "no number where Wine's gives one");
    assert!(!same([exp2f, expf, nearly, cosf], atan2f), "the last bit of one number");
    assert!(!same([exp2f, expf, cosf, sinf], atan2f), "two exchanged");
}

/// The code changes only what a call may change: a function of the C runtime hands all other registers back.
#[test]
fn only_registers_a_call_may_change() {
    let codes = [include_str!("exp2f.s"), include_str!("expf.s"), include_str!("sinf.s"), include_str!("cosf.s"), include_str!("atan2f.s")];
    for code in codes {
        for line in code.lines().map(|l| l.split('#').next().unwrap_or_default()) {
            for word in line.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()) {
                let kept = matches!(word, "rbx" | "ebx" | "bl" | "rsi" | "esi" | "rdi" | "edi" | "rbp" | "ebp" | "rsp" | "esp" | "push" | "pop" | "call")
                    || word.strip_prefix("xmm").and_then(|n| n.parse::<u32>().ok()).is_some_and(|n| n > 5)
                    || word.strip_prefix('r').and_then(|n| n.trim_end_matches('d').parse::<u32>().ok()).is_some_and(|n| n > 11);
                assert!(!kept, "{line}");
            }
        }
    }
}

#[test]
fn a_check_counts_and_gives_wines() {
    assert!(hosts());
    // SAFETY: as above.
    unsafe {
        assert_eq!(checked_one::<3>(1.0).to_bits(), host_one(3)(1.0).to_bits());
        assert_eq!(checked_two(1.0, -2.0).to_bits(), host_two()(1.0, -2.0).to_bits());
    }
    note(3, false, String::new);
    assert!(checked().ends_with("cosf 2 calls 1 differ 0 in another rounding mode, atan2f 1 calls 0 differ 0 in another rounding mode"), "{}", checked());
}

#[test]
fn answers_for_the_math_library() {
    let module = module();
    assert!(module.serves("api-ms-win-crt-math-l1-1-0.dll") && module.serves("ucrtbase.dll"));
    assert!(!module.serves("api-ms-win-crt-stdio-l1-1-0.dll"));
    assert_eq!(module.exports.iter().map(|e| e.name).collect::<Vec<_>>(), NAMES);
}

/// All there are, for one function and mode: `WINMAC_TEST_CRT=sinf:3f80`; for `atan2f` a billion pairs of any bits and of
/// near sizes, `atan2f:1f80:7` with 7 as the seed.
#[test]
#[ignore = "takes a minute for each function and mode"]
fn every_number() {
    let asked = std::env::var("WINMAC_TEST_CRT").expect("WINMAC_TEST_CRT=function:mxcsr");
    let mut parts = asked.split(':');
    let name = parts.next().unwrap_or_default();
    let which = NAMES.iter().position(|n| *n == name).expect("one of the five");
    let with = parts.next().map_or(0x1f80, |m| u32::from_str_radix(m, 16).unwrap());
    let seed: u64 = parts.next().map_or(1, |s| s.parse().unwrap());
    assert!(hosts());
    const THREADS: u64 = 6;
    let (differ, handed) = (AtomicU64::new(0), AtomicU64::new(0));
    std::thread::scope(|s| {
        for t in 0..THREADS {
            let (differ, handed) = (&differ, &handed);
            s.spawn(move || {
                let told = |text: String| {
                    if differ.fetch_add(1, Relaxed) < 10 {
                        eprintln!("{text}");
                    }
                };
                let before = mode();
                set_mode(with);
                let mut n = 0_u64;
                if which < 4 {
                    let (ours, theirs) = (ONES[which], host_one(which));
                    for bits in ((1_u64 << 32) * t / THREADS)..((1_u64 << 32) * (t + 1) / THREADS) {
                        let x = f32::from_bits(bits as u32);
                        // SAFETY: as above.
                        let (o, w) = unsafe { (ours(x).to_bits(), theirs(x).to_bits()) };
                        n += 1;
                        if o != w && !(no_number(o) && no_number(w)) {
                            told(format!("{bits:#010x}: {o:#010x}, Wine's {w:#010x}"));
                        }
                    }
                } else {
                    let theirs = host_two();
                    let mut r = (seed << 8 | t + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                    for i in 0..1_000_000_000 / THREADS {
                        r ^= r << 13;
                        r ^= r >> 7;
                        r ^= r << 17;
                        let (a, mut b) = (r as u32, (r >> 32) as u32);
                        if i % 8 != 0 {
                            // The exponents within 8 of each other.
                            b = b & 0x807f_ffff | ((a >> 23 & 0xff) + (b >> 23 & 15)).saturating_sub(8).min(255) << 23;
                        }
                        let (y, x) = (f32::from_bits(a), f32::from_bits(b));
                        // SAFETY: as above.
                        let (o, w) = unsafe { (atan2f(y, x).to_bits(), theirs(y, x).to_bits()) };
                        n += 1;
                        if o != w && !(no_number(o) && no_number(w)) {
                            told(format!("{a:#010x}, {b:#010x}: {o:#010x}, Wine's {w:#010x}"));
                        }
                    }
                }
                set_mode(before);
                handed.fetch_add(n, Relaxed);
            });
        }
    });
    println!("{} with mxcsr {with:#x}: {} compared, {} differ", NAMES[which], handed.load(Relaxed), differ.load(Relaxed));
    assert_eq!(differ.load(Relaxed), 0);
}
