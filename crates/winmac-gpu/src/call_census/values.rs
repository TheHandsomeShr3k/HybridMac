//! What the title hands its small runtime functions (`WINMAC_CALL_CENSUS=2`; a diagnostic, off unless set): the lengths
//! of its copies and fills, and what kind of numbers its sines and powers are.
//!
//! The calls themselves are counted as with `=1`. For the functions named here a function of ours stands between the
//! counting stub and the real one: it puts the arguments in a class, counts that, and calls on with the same arguments.
//! Only counts leave it, no contents. Every ten seconds one line for each function (`argument census:`), all numbers
//! since the line before.
//!
//! What it is for: whether a version of ours would pay, and for which lengths and angles it should be made. The plain
//! counts do not say (half the `fmodf` calls went on to Wine's, and nobody could see with what).

use std::cell::Cell;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

/// Lengths counted one by one; from here on by the power of two.
const EXACT: usize = 1024;

/// The lengths of one function's calls.
struct Lengths {
    name: &'static str,
    /// The function behind it, 0 before the import is bound.
    target: AtomicUsize,
    exact: [AtomicU64; EXACT],
    /// Calls and bytes from 2^10 on, by the power of two.
    long: [[AtomicU64; 2]; 22],
    /// Copies: the target begins inside the source, the source inside the target, both in one place. Fills: with
    /// something other than zero.
    kinds: [AtomicU64; 3],
    /// Targets that do not begin on 16 bytes.
    crooked: AtomicU64,
}

impl Lengths {
    const fn new(name: &'static str) -> Self {
        Lengths {
            name,
            target: AtomicUsize::new(0),
            exact: [const { AtomicU64::new(0) }; EXACT],
            long: [const { [const { AtomicU64::new(0) }; 2] }; 22],
            kinds: [const { AtomicU64::new(0) }; 3],
            crooked: AtomicU64::new(0),
        }
    }

    fn count(&self, to: usize, len: usize) {
        match self.exact.get(len) {
            Some(n) => _ = n.fetch_add(1, Relaxed),
            None => {
                let [calls, bytes] = &self.long[(len.ilog2() as usize - 10).min(21)];
                calls.fetch_add(1, Relaxed);
                bytes.fetch_add(len as u64, Relaxed);
            }
        }
        if to & 15 != 0 {
            self.crooked.fetch_add(1, Relaxed);
        }
    }

    fn copied(&self, to: usize, from: usize, len: usize) {
        self.count(to, len);
        if let Some(kind) = overlap(to, from, len) {
            self.kinds[kind].fetch_add(1, Relaxed);
        }
    }

    /// The line's text; `None` without a call since the last one.
    fn told(&self, kinds: &str) -> Option<String> {
        let take = |n: &AtomicU64| n.swap(0, Relaxed);
        let exact: Vec<(usize, u64)> = self.exact.iter().map(take).enumerate().filter(|&(_, n)| n != 0).collect();
        let long: Vec<(usize, u64, u64)> = self.long.iter().map(|[n, b]| (take(n), take(b))).enumerate().map(|(i, (n, b))| (i + 10, n, b)).filter(|&(_, n, _)| n != 0).collect();
        let calls = exact.iter().map(|e| e.1).sum::<u64>() + long.iter().map(|l| l.1).sum::<u64>();
        if calls == 0 {
            return None;
        }
        let bytes = exact.iter().map(|&(len, n)| len as u64 * n).sum::<u64>() + long.iter().map(|l| l.2).sum::<u64>();
        let [a, b, c] = self.kinds.each_ref().map(take);
        let mut line = format!("{} {calls} calls, {bytes} bytes, {} not on 16, {kinds} {a} {b} {c}; by length", self.name, take(&self.crooked));
        for (len, n) in exact {
            _ = write!(line, " {len}:{n}");
        }
        for (power, n, bytes) in long {
            _ = write!(line, " 2^{power}:{n}={bytes}");
        }
        Some(line)
    }
}

/// How a copy's two sides lie to each other: 0 the target begins inside the source, 1 the source inside the target, 2 in
/// one place.
fn overlap(to: usize, from: usize, len: usize) -> Option<usize> {
    if len == 0 {
        None
    } else if to == from {
        Some(2)
    } else if to.wrapping_sub(from) < len {
        Some(0)
    } else if from.wrapping_sub(to) < len {
        Some(1)
    } else {
        None
    }
}

/// Classes of the numbers a function gets.
const CLASSES: usize = 12;

/// The numbers of one function's calls.
struct Numbers {
    name: &'static str,
    target: AtomicUsize,
    /// What the classes mean, in order.
    classes: &'static str,
    counts: [AtomicU64; CLASSES],
    /// Calls with the numbers of the call before (same function, same thread), and such whose class differs from that
    /// call's: what a processor guesses wrong.
    again: AtomicU64,
    other: AtomicU64,
}

impl Numbers {
    const fn new(name: &'static str, classes: &'static str) -> Self {
        Numbers {
            name,
            target: AtomicUsize::new(0),
            classes,
            counts: [const { AtomicU64::new(0) }; CLASSES],
            again: AtomicU64::new(0),
            other: AtomicU64::new(0),
        }
    }

    fn count(&self, which: usize, numbers: u64, class: usize) {
        self.counts[class].fetch_add(1, Relaxed);
        LAST.with(|last| {
            let (old, old_class) = last[which].replace((numbers, class));
            if old == numbers {
                self.again.fetch_add(1, Relaxed);
            }
            if old_class != class {
                self.other.fetch_add(1, Relaxed);
            }
        });
    }

    fn told(&self) -> Option<String> {
        let counts = self.counts.each_ref().map(|n| n.swap(0, Relaxed));
        let calls: u64 = counts.iter().sum();
        let [again, other] = [&self.again, &self.other].map(|n| n.swap(0, Relaxed));
        (calls != 0).then(|| {
            let mut line = format!("{} {calls} calls, {again} as the one before, {other} of another class than it; {}:", self.name, self.classes);
            for n in counts {
                _ = write!(line, " {n}");
            }
            line
        })
    }
}

thread_local! {
    /// The numbers and the class of this thread's last call, by function.
    static LAST: [Cell<(u64, usize)>; 7] = const { [const { Cell::new((u64::MAX, CLASSES)) }; 7] };
}

const SIGN: u32 = 0x8000_0000;
const INFINITE: u32 = 0x7f80_0000;

/// Sines and cosines: the quarter of the circle Wine's sorts by.
fn angle(x: f32) -> usize {
    match x.to_bits() & !SIGN {
        0 => 0,
        ..0x3980_0000 => 1,
        ..=0x3f49_0fda => 2,
        ..=0x4016_cbe3 => 3,
        ..=0x407b_53d1 => 4,
        ..=0x40af_eddf => 5,
        ..=0x40e2_31d5 => 6,
        ..0x4dc9_0fdb => 7,
        ..INFINITE => 8,
        _ => 9,
    }
}
const ANGLES: &str = "zero, below 2^-12, to pi/4, 3pi/4, 5pi/4, 7pi/4, 9pi/4, 2^28 pi/2, above, no number";

/// Powers of two and of e.
fn exponent(x: f32) -> usize {
    match x {
        _ if x.is_nan() => 9,
        0.0 => 0,
        _ if x.fract() == 0.0 && x.abs() < 88.0 => 1,
        ..-126.0 => 2,
        ..-88.0 => 3,
        ..-16.0 => 4,
        ..-1.0 => 5,
        ..1.0 => 6,
        ..88.0 => 7,
        _ => 8,
    }
}
const EXPONENTS: &str = "zero, whole, below -126, -88, -16, -1, 1, 88, above, no number";

/// Angles of a vector: by the smaller side, then by the quotient as Wine's sorts it.
fn direction(y: f32, x: f32) -> usize {
    let (ay, ax) = (y.to_bits() & !SIGN, x.to_bits() & !SIGN);
    if ay > INFINITE || ax > INFINITE {
        return 11;
    }
    match (ay, ax) {
        (0, 0) => 0,
        (0, _) if x.to_bits() & SIGN == 0 => 1,
        (0, _) => 2,
        (_, 0) => 3,
        _ => match (f32::from_bits(ay) / f32::from_bits(ax)).to_bits() {
            ..0x3980_0000 => 4,
            ..0x3ee0_0000 => 5,
            ..0x3f30_0000 => 6,
            ..0x3f98_0000 => 7,
            ..0x401c_0000 => 8,
            ..0x4c80_0000 => 9,
            _ => 10,
        },
    }
}
const DIRECTIONS: &str = "both zero, y zero, y zero and x below, x zero, y/x below 2^-12, 7/16, 11/16, 19/16, 39/16, 2^26, above, no number";

/// Powers: by the exponent, then by the base.
fn power(x: f32, y: f32) -> usize {
    match (x, y) {
        _ if x.is_nan() || y.is_nan() || x.is_infinite() || y.is_infinite() => 11,
        (_, 0.0) => 0,
        (_, 1.0) => 1,
        (_, 2.0) => 2,
        (_, 0.5) => 3,
        (0.0, _) => 4,
        (1.0, _) => 5,
        (..0.0, _) => 6,
        _ if y.fract() == 0.0 => 7,
        (..1.0, _) => 8,
        _ => 9,
    }
}
const POWERS: &str = "to the 0, 1, 2, 1/2, zero, one, below zero, whole exponent, base below 1, above, -, no number";

static LENGTHS: [Lengths; 3] = [Lengths::new("memcpy"), Lengths::new("memmove"), Lengths::new("memset")];
static NUMBERS: [Numbers; 7] = [
    Numbers::new("exp2f", EXPONENTS),
    Numbers::new("expf", EXPONENTS),
    Numbers::new("sinf", ANGLES),
    Numbers::new("cosf", ANGLES),
    Numbers::new("tanf", ANGLES),
    Numbers::new("atan2f", DIRECTIONS),
    Numbers::new("powf", POWERS),
];

type Copy = unsafe extern "C" fn(*mut u8, *const u8, usize) -> *mut u8;
type Fill = unsafe extern "C" fn(*mut u8, i32, usize) -> *mut u8;
type One = unsafe extern "C" fn(f32) -> f32;
type Two = unsafe extern "C" fn(f32, f32) -> f32;

/// # Safety
/// As the C runtime's, for each of these: they count and call on.
unsafe extern "C" fn copied<const N: usize>(to: *mut u8, from: *const u8, len: usize) -> *mut u8 {
    LENGTHS[N].copied(to as usize, from as usize, len);
    // SAFETY: bound to a function of this type (`stand_in`), and the caller's promise.
    unsafe { std::mem::transmute::<usize, Copy>(LENGTHS[N].target.load(Relaxed))(to, from, len) }
}

unsafe extern "C" fn filled(to: *mut u8, value: i32, len: usize) -> *mut u8 {
    LENGTHS[2].count(to as usize, len);
    if value as u8 != 0 {
        LENGTHS[2].kinds[0].fetch_add(1, Relaxed);
    }
    // SAFETY: as above.
    unsafe { std::mem::transmute::<usize, Fill>(LENGTHS[2].target.load(Relaxed))(to, value, len) }
}

unsafe extern "C" fn one<const N: usize>(x: f32) -> f32 {
    NUMBERS[N].count(N, u64::from(x.to_bits()), if N < 2 { exponent(x) } else { angle(x) });
    // SAFETY: as above.
    unsafe { std::mem::transmute::<usize, One>(NUMBERS[N].target.load(Relaxed))(x) }
}

unsafe extern "C" fn two<const N: usize>(a: f32, b: f32) -> f32 {
    let class = if N == 5 { direction(a, b) } else { power(a, b) };
    NUMBERS[N].count(N, u64::from(a.to_bits()) << 32 | u64::from(b.to_bits()), class);
    // SAFETY: as above.
    unsafe { std::mem::transmute::<usize, Two>(NUMBERS[N].target.load(Relaxed))(a, b) }
}

/// What to bind for `name` in place of `function`: one of ours that looks at the arguments first, or `function` itself
/// for all other names and where the name already stands for another function.
pub(super) fn stand_in(name: &str, function: usize) -> usize {
    let (target, ours) = match name {
        "memcpy" => (&LENGTHS[0].target, copied::<0> as *const () as usize),
        "memmove" => (&LENGTHS[1].target, copied::<1> as *const () as usize),
        "memset" => (&LENGTHS[2].target, filled as *const () as usize),
        "exp2f" => (&NUMBERS[0].target, one::<0> as *const () as usize),
        "expf" => (&NUMBERS[1].target, one::<1> as *const () as usize),
        "sinf" => (&NUMBERS[2].target, one::<2> as *const () as usize),
        "cosf" => (&NUMBERS[3].target, one::<3> as *const () as usize),
        "tanf" => (&NUMBERS[4].target, one::<4> as *const () as usize),
        "atan2f" => (&NUMBERS[5].target, two::<5> as *const () as usize),
        "powf" => (&NUMBERS[6].target, two::<6> as *const () as usize),
        _ => return function,
    };
    match target.compare_exchange(0, function, Relaxed, Relaxed) {
        Ok(_) => ours,
        Err(bound) if bound == function => ours,
        Err(_) => function,
    }
}

/// The lines since the last call of this.
pub(super) fn lines() -> Vec<String> {
    let copies = "target inside the source, source inside the target, one place:";
    let lengths = LENGTHS.iter().map(|l| l.told(if l.name == "memset" { "not with zero:" } else { copies }));
    lengths.chain(NUMBERS.iter().map(Numbers::told)).flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sides_of_a_copy() {
        assert_eq!([(100, 90, 11), (90, 100, 11), (100, 100, 1)].map(|(to, from, n)| overlap(to, from, n)), [Some(0), Some(1), Some(2)]);
        assert_eq!([(100, 90, 10), (90, 100, 10), (100, 100, 0)].map(|(to, from, n)| overlap(to, from, n)), [None; 3]);
    }

    #[test]
    fn classes_as_wine_sorts() {
        use std::f32::consts::PI;
        assert_eq!([0.0, -1e-9, 0.7, -PI / 2.0, 3.0, -4.7, 6.2, 50.0, 1e20, f32::NAN].map(angle), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        assert_eq!([-0.0, 3.0, -127.5, -90.5, -20.5, -3.5, 0.5, 20.5, 200.0, f32::NAN].map(exponent), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        let d = [(0.0, 0.0), (0.0, 2.0), (-0.0, -2.0), (1.0, 0.0), (1e-9, 1.0), (0.1, -1.0), (0.5, 1.0), (-1.0, 1.0), (2.0, 1.0), (9.0, 1.0), (1e9, 1.0), (f32::NAN, 1.0)];
        assert_eq!(d.map(|(y, x)| direction(y, x)), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
        let p = [(3.0, 0.0), (3.0, 1.0), (3.0, 2.0), (3.0, 0.5), (0.0, 2.2), (1.0, 2.2), (-3.0, 2.2), (3.0, 3.0), (0.3, 2.2), (3.0, 2.2), (f32::INFINITY, 1.0)];
        assert_eq!(p.map(|(x, y)| power(x, y)), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11]);
    }

    /// The stand-ins hand on what they got and give back what they get, each call is in one class, and a second function
    /// of the same name is left alone. One test: the counters are the program's own.
    #[test]
    fn counts_and_calls_on() {
        unsafe extern "C" fn copy(to: *mut u8, from: *const u8, len: usize) -> *mut u8 {
            // SAFETY: the test's own buffers.
            unsafe { std::ptr::copy(from, to, len) };
            to
        }
        unsafe extern "C" fn fill(to: *mut u8, value: i32, len: usize) -> *mut u8 {
            // SAFETY: the test's own buffer.
            unsafe { std::ptr::write_bytes(to, value as u8, len) };
            to
        }
        unsafe extern "C" fn half(x: f32) -> f32 {
            x * 0.5
        }
        unsafe extern "C" fn less(a: f32, b: f32) -> f32 {
            a - b
        }
        assert_eq!(stand_in("strlen", 77), 77);
        let at = |name, f: usize| {
            let ours = stand_in(name, f);
            assert_ne!(ours, f, "{name}");
            assert_eq!(stand_in(name, f), ours, "{name}: bound twice");
            assert_eq!(stand_in(name, f + 1), f + 1, "{name}: another function");
            ours
        };
        // SAFETY: the stand-ins of functions of these types.
        let (c, m, s, f, g) = unsafe {
            (
                std::mem::transmute::<usize, Copy>(at("memcpy", copy as *const () as usize)),
                std::mem::transmute::<usize, Copy>(at("memmove", copy as *const () as usize)),
                std::mem::transmute::<usize, Fill>(at("memset", fill as *const () as usize)),
                std::mem::transmute::<usize, One>(at("sinf", half as *const () as usize)),
                std::mem::transmute::<usize, Two>(at("atan2f", less as *const () as usize)),
            )
        };
        #[repr(align(16))]
        struct Room([u8; 8192]);
        let mut room = Room(std::array::from_fn(|i| i as u8));
        let p = room.0.as_mut_ptr();
        // SAFETY: inside `room`.
        unsafe {
            assert_eq!(c(p, p.add(4096), 40), p);
            assert_eq!(c(p.add(8), p, 40), p.add(8));
            assert_eq!(c(p, p.add(4096), 3000), p);
            assert_eq!(m(p, p.add(1), 0), p);
            assert_eq!(s(p.add(16), 0, 64), p.add(16));
            assert_eq!(s(p.add(17), 0x1ff, 5), p.add(17));
            assert_eq!([f(3.0), f(3.0), f(0.0)], [1.5, 1.5, 0.0]);
            assert_eq!(g(3.0, 1.0), 2.0);
        }
        assert_eq!(room.0[16..24], [0, 0xff, 0xff, 0xff, 0xff, 0xff, 0, 0]);
        let lines = lines();
        let copies = "target inside the source, source inside the target, one place:";
        assert_eq!(
            lines[..3],
            [
                format!("memcpy 3 calls, 3080 bytes, 1 not on 16, {copies} 1 0 0; by length 40:2 2^11:1=3000"),
                format!("memmove 1 calls, 0 bytes, 0 not on 16, {copies} 0 0 0; by length 0:1"),
                "memset 2 calls, 69 bytes, 1 not on 16, not with zero: 1 0 0; by length 5:1 64:1".to_owned(),
            ]
        );
        assert_eq!(lines[3], format!("sinf 3 calls, 1 as the one before, 2 of another class than it; {ANGLES}: 1 0 0 0 2 0 0 0 0 0 0 0"));
        assert_eq!(lines[4], format!("atan2f 1 calls, 0 as the one before, 1 of another class than it; {DIRECTIONS}: 0 0 0 0 0 0 0 0 0 1 0 0"));
        assert!(super::lines().is_empty(), "each line starts from nothing");
    }
}
