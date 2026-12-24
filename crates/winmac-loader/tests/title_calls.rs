//! mac: every shape of call there is between the title's x86-64 code and ours, with every value looked at.
//!
//! In an ARM64EC build the compiler writes a piece of code for each shape (what is a number, what a float, how many there are,
//! what comes back), which takes the values from where x86-64 code leaves them to where ARM64 code looks, and back. A title
//! calls some five hundred functions of ours, most of them through tables, and only a run of the title would call them all.
//! These are the shapes named in the program (`$ientry_thunk$cdecl$...` and `$iexit_thunk$cdecl$...` in its symbols), but for
//! results of odd sizes, which no function of a table has. Each is called from x86-64 code and calls x86-64 code. Bits that
//! belong to no value are noise, as they are in a title's registers.
#![cfg(all(windows, any(target_arch = "x86_64", target_arch = "arm64ec")))]

use std::any::TypeId;
use std::cell::RefCell;
use std::hint::black_box;

use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE, VirtualAlloc, VirtualProtect};

#[allow(dead_code)] // looked at as words
#[derive(Clone, Copy)]
#[repr(C)]
struct Words<const N: usize>([u64; N]);
#[allow(dead_code)] // looked at as words
#[derive(Clone, Copy)]
#[repr(C)]
struct Pair<T>(T, T);

/// A call of `ours` by x86-64 code: the first four of `args` in registers, as numbers and as floats, `more` on the stack.
#[allow(dead_code)] // read by the x86-64 code
#[repr(C)]
struct Call {
    ours: usize,
    args: *const u64,
    more: usize,
    rax: u64,
    xmm0: u64,
}

/// The title's side: a page of code, and one with what [`Title::note`] found and is to answer, in words.
struct Title {
    code: usize,
    data: *mut u64,
}

/// In [`Title::data`]: rcx, rdx, r8, r9; the low halves of xmm0 to xmm3; which of the four point to two words; those; the
/// stack; rax and xmm0 to answer with; or how many words to put where rcx points, and those.
const REGISTERS: usize = 0;
const FLOATS: usize = 4;
const POINT: usize = 8;
const POINTEES: usize = 12;
const STACK: usize = 20;
const RAX: usize = 52;
const XMM0: usize = 53;
const HIDDEN: usize = 54;

impl Title {
    fn new() -> Title {
        // `extern "system" fn(&mut Call)`
        const CALL: [u8; 109] = [
            0x53, // push rbx
            0x56, // push rsi
            0x57, // push rdi
            0x55, // push rbp
            0x48, 0x89, 0xe5, // mov rbp, rsp
            0x48, 0x89, 0xcb, // mov rbx, rcx
            0x48, 0x8b, 0x73, 0x08, // mov rsi, qword ptr [rbx + 8]
            0x48, 0x8b, 0x4b, 0x10, // mov rcx, qword ptr [rbx + 10h]
            0x48, 0x8d, 0x04, 0xcd, 0x2f, 0x00, 0x00, 0x00, // lea rax, [8*rcx + 2fh]
            0x48, 0x29, 0xc4, // sub rsp, rax
            0x48, 0x83, 0xe4, 0xf0, // and rsp, -10h
            0x31, 0xc0, // xor eax, eax
            0x48, 0x39, 0xc8, // cmp rax, rcx
            0x73, 0x0f, // jae 37h
            0x48, 0x8b, 0x54, 0xc6, 0x20, // mov rdx, qword ptr [rsi + 8*rax + 20h]
            0x48, 0x89, 0x54, 0xc4, 0x20, // mov qword ptr [rsp + 8*rax + 20h], rdx
            0x48, 0xff, 0xc0, // inc rax
            0xeb, 0xec, // jmp 23h
            0x48, 0x8b, 0x0e, // mov rcx, qword ptr [rsi]
            0x48, 0x8b, 0x56, 0x08, // mov rdx, qword ptr [rsi + 8]
            0x4c, 0x8b, 0x46, 0x10, // mov r8, qword ptr [rsi + 10h]
            0x4c, 0x8b, 0x4e, 0x18, // mov r9, qword ptr [rsi + 18h]
            0x66, 0x48, 0x0f, 0x6e, 0xc1, // movq xmm0, rcx
            0x66, 0x48, 0x0f, 0x6e, 0xca, // movq xmm1, rdx
            0x66, 0x49, 0x0f, 0x6e, 0xd0, // movq xmm2, r8
            0x66, 0x49, 0x0f, 0x6e, 0xd9, // movq xmm3, r9
            0xff, 0x13, // call qword ptr [rbx]
            0x48, 0x89, 0x43, 0x18, // mov qword ptr [rbx + 18h], rax
            0x66, 0x0f, 0xd6, 0x43, 0x20, // movq qword ptr [rbx + 20h], xmm0
            0x48, 0x89, 0xec, // mov rsp, rbp
            0x5d, // pop rbp
            0x5f, // pop rdi
            0x5e, // pop rsi
            0x5b, // pop rbx
            0xc3, // ret
        ];
        // Notes what it is called with.
        const NOTE: [u8; 189] = [
            0x4c, 0x8d, 0x15, 0x89, 0x0f, 0x00, 0x00, // lea r10, [data]
            0x49, 0x89, 0x0a, // mov qword ptr [r10], rcx
            0x49, 0x89, 0x52, 0x08, // mov qword ptr [r10 + 8], rdx
            0x4d, 0x89, 0x42, 0x10, // mov qword ptr [r10 + 10h], r8
            0x4d, 0x89, 0x4a, 0x18, // mov qword ptr [r10 + 18h], r9
            0x66, 0x41, 0x0f, 0xd6, 0x42, 0x20, // movq qword ptr [r10 + 20h], xmm0
            0x66, 0x41, 0x0f, 0xd6, 0x4a, 0x28, // movq qword ptr [r10 + 28h], xmm1
            0x66, 0x41, 0x0f, 0xd6, 0x52, 0x30, // movq qword ptr [r10 + 30h], xmm2
            0x66, 0x41, 0x0f, 0xd6, 0x5a, 0x38, // movq qword ptr [r10 + 38h], xmm3
            0x49, 0x83, 0x7a, 0x40, 0x00, // cmp qword ptr [r10 + 40h], 0
            0x74, 0x08, // je 3dh
            0x0f, 0x10, 0x21, // movups xmm4, xmmword ptr [rcx]
            0x41, 0x0f, 0x11, 0x62, 0x60, // movups xmmword ptr [r10 + 60h], xmm4
            0x49, 0x83, 0x7a, 0x48, 0x00, // cmp qword ptr [r10 + 48h], 0
            0x74, 0x08, // je 4ch
            0x0f, 0x10, 0x22, // movups xmm4, xmmword ptr [rdx]
            0x41, 0x0f, 0x11, 0x62, 0x70, // movups xmmword ptr [r10 + 70h], xmm4
            0x49, 0x83, 0x7a, 0x50, 0x00, // cmp qword ptr [r10 + 50h], 0
            0x74, 0x0c, // je 5fh
            0x41, 0x0f, 0x10, 0x20, // movups xmm4, xmmword ptr [r8]
            0x41, 0x0f, 0x11, 0xa2, 0x80, 0x00, 0x00, 0x00, // movups xmmword ptr [r10 + 80h], xmm4
            0x49, 0x83, 0x7a, 0x58, 0x00, // cmp qword ptr [r10 + 58h], 0
            0x74, 0x0c, // je 72h
            0x41, 0x0f, 0x10, 0x21, // movups xmm4, xmmword ptr [r9]
            0x41, 0x0f, 0x11, 0xa2, 0x90, 0x00, 0x00, 0x00, // movups xmmword ptr [r10 + 90h], xmm4
            0x41, 0xbb, 0x1f, 0x00, 0x00, 0x00, // mov r11d, 1fh
            0x4a, 0x8b, 0x44, 0xdc, 0x28, // mov rax, qword ptr [rsp + 8*r11 + 28h]
            0x4b, 0x89, 0x84, 0xda, 0xa0, 0x00, 0x00, 0x00, // mov qword ptr [r10 + 8*r11 + a0h], rax
            0x41, 0xff, 0xcb, // dec r11d
            0x79, 0xee, // jns 78h
            0x4d, 0x8b, 0x9a, 0xb0, 0x01, 0x00, 0x00, // mov r11, qword ptr [r10 + 1b0h]
            0x4d, 0x85, 0xdb, // test r11, r11
            0x74, 0x16, // je ach
            0x4b, 0x8b, 0x84, 0xda, 0xb0, 0x01, 0x00, 0x00, // mov rax, qword ptr [r10 + 8*r11 + 1b0h]
            0x4a, 0x89, 0x44, 0xd9, 0xf8, // mov qword ptr [rcx + 8*r11 - 8], rax
            0x49, 0xff, 0xcb, // dec r11
            0x75, 0xee, // jne 96h
            0x48, 0x89, 0xc8, // mov rax, rcx
            0xc3, // ret
            0x49, 0x8b, 0x82, 0xa0, 0x01, 0x00, 0x00, // mov rax, qword ptr [r10 + 1a0h]
            0xf3, 0x41, 0x0f, 0x7e, 0x82, 0xa8, 0x01, 0x00, 0x00, // movq xmm0, qword ptr [r10 + 1a8h]
            0xc3, // ret
        ];
        // SAFETY: two fresh pages; the first is filled with complete functions before it is made executable.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 8192, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE).cast::<u8>();
            assert!(!page.is_null());
            std::ptr::copy_nonoverlapping(CALL.as_ptr(), page, CALL.len());
            std::ptr::copy_nonoverlapping(NOTE.as_ptr(), page.add(Self::NOTE_AT), NOTE.len());
            assert_ne!(VirtualProtect(page.cast(), 4096, PAGE_EXECUTE_READ, &mut 0), 0);
            Title { code: page as usize, data: page.add(4096).cast() }
        }
    }

    const NOTE_AT: usize = 112;

    fn call(&self, call: &mut Call) {
        // SAFETY: the page holds this function.
        let f = unsafe { std::mem::transmute::<usize, extern "system" fn(&mut Call)>(self.code) };
        black_box(f)(call);
    }

    fn note(&self) -> usize {
        self.code + Self::NOTE_AT
    }

    fn data(&self, at: usize) -> u64 {
        assert!(at < 512);
        // SAFETY: within the page.
        unsafe { self.data.add(at).read_volatile() }
    }

    fn set(&self, at: usize, value: u64) {
        assert!(at < 512);
        // SAFETY: within the page.
        unsafe { self.data.add(at).write_volatile(value) }
    }
}

/// Does x86-64 code hand it over by its address?
fn by_pointer<T>() -> bool {
    !matches!(size_of::<T>(), 0 | 1 | 2 | 4 | 8)
}

/// Is it a result that ARM64 code returns in x0 and x1? No function that the title calls, and none of the title's that ours
/// call, may be declared with one: rustc 1.98.1 names the piece of code by the size alone (`$ientry_thunk$cdecl$m16$v`), so
/// the linker takes one for all functions that return as many bytes, and a second half of 32 bits (`Instant::now`) or an
/// answer written through x8 looks the same to it. Ours take the address of such an answer as an argument, which is how
/// x86-64 code hands it over.
fn in_two_registers<T: 'static>() -> bool {
    cfg!(target_arch = "arm64ec") && size_of::<T>() > 8 && size_of::<T>() <= 16 && TypeId::of::<T>() != TypeId::of::<Pair<f64>>()
}

fn float<T: 'static>() -> bool {
    [TypeId::of::<f32>(), TypeId::of::<f64>()].contains(&TypeId::of::<T>())
}

/// The value's bytes, with zeros up to a whole word.
fn words<T>(value: &T) -> Vec<u64> {
    let mut words = vec![0u64; size_of::<T>().div_ceil(8)];
    // SAFETY: no type here has bytes without a value.
    unsafe { std::ptr::copy_nonoverlapping((value as *const T).cast::<u8>(), words.as_mut_ptr().cast(), size_of::<T>()) };
    words
}

/// `raw` without what does not belong to a `T`.
fn cut<T>(raw: u64) -> Vec<u64> {
    match size_of::<T>() {
        0 => vec![],
        size => vec![raw & (u64::MAX >> (64 - 8 * size))],
    }
}

fn make<T: Copy>(next: &mut dyn FnMut() -> u64) -> T {
    let words: Vec<u64> = (0..size_of::<T>().div_ceil(8)).map(|_| next()).collect();
    // SAFETY: every pattern is a value of each type here.
    unsafe { words.as_ptr().cast::<T>().read_unaligned() }
}

/// What x86-64 code has in a register or on the stack for `value`: its address, or its bits among `noise`.
fn slot<T>(value: &T, noise: u64) -> u64 {
    if by_pointer::<T>() {
        return value as *const T as u64;
    }
    let all = u64::MAX >> (64 - 8 * size_of::<T>());
    words(value)[0] | noise & !all
}

thread_local!(static SEEN: RefCell<Vec<Vec<u64>>> = const { RefCell::new(Vec::new()) });

macro_rules! shapes {
    ($($name:ident($($a:ident: $t:ty),*) -> $r:ty;)*) => {
        $(#[allow(clippy::too_many_arguments, improper_ctypes_definitions, unused_assignments, unused_mut, unused_variables)]
        fn $name(title: &Title, next: &mut dyn FnMut() -> u64) {
            if in_two_registers::<$r>() {
                return;
            }
            thread_local!(static ANSWER: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) });
            extern "system" fn ours($($a: $t),*) -> $r {
                SEEN.set(vec![$(words(&$a)),*]);
                ANSWER.with_borrow(|a| { let mut a = a.iter(); make::<$r>(&mut || *a.next().unwrap()) })
            }
            let answer = make::<$r>(next);
            $(let $a = make::<$t>(next);)*
            let given: Vec<Vec<u64>> = vec![$(words(&$a)),*];

            // The title calls ours.
            ANSWER.set(words(&answer));
            let mut hidden = [0u64; 64];
            let mut slots: Vec<u64> = by_pointer::<$r>().then_some(hidden.as_mut_ptr() as u64).into_iter().collect();
            $(slots.push(slot(&$a, next()));)*
            let more = slots.len().saturating_sub(4);
            while slots.len() < 4 { slots.push(next()); }
            let mut call = Call { ours: ours as *const () as usize, args: slots.as_ptr(), more, rax: 0, xmm0: 0 };
            title.call(&mut call);
            assert_eq!(SEEN.take(), given, "what ours was called with");
            let back = if by_pointer::<$r>() {
                assert_eq!(call.rax, hidden.as_ptr() as u64, "where the answer is");
                black_box(&hidden)[..size_of::<$r>() / 8].to_vec()
            } else {
                cut::<$r>(if float::<$r>() { call.xmm0 } else { call.rax })
            };
            assert_eq!(back, words(&answer), "the answer of ours");

            // Ours calls the title.
            (0..512).for_each(|at| title.set(at, next()));
            let first = usize::from(by_pointer::<$r>());
            (0..4).for_each(|at| title.set(POINT + at, 0));
            let mut at = first;
            $(if by_pointer::<$t>() { title.set(POINT + at, 1); }
            at += 1;)*
            title.set(HIDDEN, if first == 1 { size_of::<$r>() as u64 / 8 } else { 0 });
            for (i, word) in words(&answer).into_iter().enumerate() {
                if first == 1 { title.set(HIDDEN + 1 + i, word); } else { title.set(if float::<$r>() { XMM0 } else { RAX }, slot(&answer, next())); let _ = word; }
            }
            // SAFETY: x86-64 code that keeps to the convention, whatever it is called with.
            let f = unsafe { std::mem::transmute::<usize, extern "system" fn($($t),*) -> $r>(title.note()) };
            let back = black_box(f)($($a),*);
            assert_eq!(words(&back), words(&answer), "the title's answer");
            let mut seen: Vec<Vec<u64>> = Vec::new();
            at = first;
            $(seen.push(if by_pointer::<$t>() {
                assert_eq!((size_of::<$t>(), at < 4), (16, true));
                vec![title.data(POINTEES + 2 * at), title.data(POINTEES + 2 * at + 1)]
            } else {
                cut::<$t>(title.data(if at >= 4 { STACK + at - 4 } else if float::<$t>() { FLOATS + at } else { REGISTERS + at }))
            });
            at += 1;)*
            assert!(at <= STACK + 4 + 32);
            assert_eq!(seen, given, "what the title was called with");
        })*
        const SHAPES: &[(&str, fn(&Title, &mut dyn FnMut() -> u64))] = &[$((stringify!($name), $name)),*];
    };
}

shapes! {
    none_from_none() -> ();
    none_from_d(a0: f64) -> ();
    none_from_i8(a0: u64) -> ();
    none_from_di8(a0: f64, a1: u32) -> ();
    none_from_i8d(a0: u64, a1: f64) -> ();
    none_from_i8f(a0: u64, a1: f32) -> ();
    none_from_i8i8(a0: u64, a1: u32) -> ();
    none_from_ddd(a0: f64, a1: f64, a2: f64) -> ();
    none_from_i8ff(a0: u64, a1: f32, a2: f32) -> ();
    none_from_i8fi8(a0: u64, a1: f32, a2: u8) -> ();
    none_from_i8i8d(a0: u64, a1: u32, a2: f64) -> ();
    none_from_i8i8f(a0: u64, a1: u32, a2: f32) -> ();
    none_from_i8i8i8(a0: u64, a1: u32, a2: u8) -> ();
    none_from_i8i8m16(a0: u64, a1: u32, a2: Words<2>) -> ();
    none_from_i8i8i8f(a0: u64, a1: u32, a2: u8, a3: f32) -> ();
    none_from_i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32) -> ();
    none_from_i8i8di8i8(a0: u64, a1: u32, a2: f64, a3: i32, a4: u16) -> ();
    none_from_i8i8i8i8f(a0: u64, a1: u32, a2: u8, a3: i32, a4: f32) -> ();
    none_from_i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16) -> ();
    none_from_i8i8ffff(a0: u64, a1: u32, a2: f32, a3: f32, a4: f32, a5: f32) -> ();
    none_from_i8i8i8i8fi8(a0: u64, a1: u32, a2: u8, a3: i32, a4: f32, a5: usize) -> ();
    none_from_i8i8i8i8i8f(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: f32) -> ();
    none_from_i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize) -> ();
    none_from_i8i8i8fi8i8i8(a0: u64, a1: u32, a2: u8, a3: f32, a4: u16, a5: usize, a6: u64) -> ();
    none_from_i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64) -> ();
    none_from_i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32) -> ();
    none_from_i8i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32, a8: u8) -> ();
    none_from_i8i8i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32, a8: u8, a9: i32) -> ();
    none_from_i8i8i8i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32, a8: u8, a9: i32, a10: u16) -> ();
    none_from_i8i8i8i8i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32, a8: u8, a9: i32, a10: u16, a11: usize) -> ();
    none_from_i8i8i8i8i8i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32, a8: u8, a9: i32, a10: u16, a11: usize, a12: u64) -> ();
    none_from_i8i8i8i8i8i8i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32, a8: u8, a9: i32, a10: u16, a11: usize, a12: u64, a13: u32) -> ();
    none_from_i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32, a8: u8, a9: i32, a10: u16, a11: usize, a12: u64, a13: u32, a14: u8, a15: i32, a16: u16, a17: usize, a18: u64, a19: u32, a20: u8, a21: i32, a22: u16, a23: usize, a24: u64, a25: u32, a26: u8, a27: i32) -> ();
    to_i8_from_none() -> u64;
    to_i8_from_d(a0: f64) -> u64;
    to_i8_from_f(a0: f32) -> usize;
    to_i8_from_i8(a0: u64) -> u8;
    to_i8_from_fi8(a0: f32, a1: u32) -> usize;
    to_i8_from_i8f(a0: u64, a1: f32) -> i32;
    to_i8_from_i8i8(a0: u64, a1: u32) -> u8;
    to_i8_from_i8i8i8(a0: u64, a1: u32, a2: u8) -> u8;
    to_i8_from_m16i8i8(a0: Words<2>, a1: u32, a2: u8) -> u32;
    to_i8_from_i8di8i8(a0: u64, a1: f64, a2: u8, a3: i32) -> u64;
    to_i8_from_i8fff(a0: u64, a1: f32, a2: f32, a3: f32) -> u16;
    to_i8_from_i8fi8i8(a0: u64, a1: f32, a2: u8, a3: i32) -> i32;
    to_i8_from_i8i8i8d(a0: u64, a1: u32, a2: u8, a3: f64) -> u8;
    to_i8_from_i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32) -> u8;
    to_i8_from_i8i8i8i8f(a0: u64, a1: u32, a2: u8, a3: i32, a4: f32) -> u32;
    to_i8_from_i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16) -> u8;
    to_i8_from_i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize) -> u8;
    to_i8_from_i8i8i8fi8i8i8(a0: u64, a1: u32, a2: u8, a3: f32, a4: u16, a5: usize, a6: u64) -> u16;
    to_i8_from_i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64) -> u8;
    to_i8_from_i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32) -> u8;
    to_i8_from_i8i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32, a8: u8) -> u8;
    to_i8_from_i8i8i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32, a8: u8, a9: i32) -> u8;
    to_i8_from_i8i8i8i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32, a8: u8, a9: i32, a10: u16) -> u8;
    to_i8_from_i8i8i8i8i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32, a8: u8, a9: i32, a10: u16, a11: usize) -> u8;
    to_i8_from_i8i8i8i8i8i8i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32, a8: u8, a9: i32, a10: u16, a11: usize, a12: u64, a13: u32) -> i32;
    to_i8_from_i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32, a8: u8, a9: i32, a10: u16, a11: usize, a12: u64, a13: u32, a14: u8, a15: i32, a16: u16, a17: usize, a18: u64) -> u8;
    to_i8_from_i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32, a8: u8, a9: i32, a10: u16, a11: usize, a12: u64, a13: u32, a14: u8, a15: i32, a16: u16, a17: usize, a18: u64, a19: u32, a20: u8, a21: i32, a22: u16) -> usize;
    to_i8_from_i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32, a8: u8, a9: i32, a10: u16, a11: usize, a12: u64, a13: u32, a14: u8, a15: i32, a16: u16, a17: usize, a18: u64, a19: u32, a20: u8, a21: i32, a22: u16, a23: usize) -> usize;
    to_f_from_none() -> f32;
    to_f_from_d(a0: f64) -> f32;
    to_f_from_f(a0: f32) -> f32;
    to_f_from_i8(a0: u64) -> f32;
    to_f_from_ff(a0: f32, a1: f32) -> f32;
    to_f_from_i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32) -> f32;
    to_d_from_d(a0: f64) -> f64;
    to_d_from_i8(a0: u64) -> f64;
    to_d_from_m16(a0: Words<2>) -> f64;
    to_d_from_dd(a0: f64, a1: f64) -> f64;
    to_d_from_di8(a0: f64, a1: u32) -> f64;
    to_d_from_i8i8(a0: u64, a1: u32) -> f64;
    to_d_from_i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32) -> f64;
    to_d_from_i8i8ddd(a0: u64, a1: u32, a2: f64, a3: f64, a4: f64) -> f64;
    to_m16_from_none() -> Words<2>;
    to_m16_from_i8(a0: u64) -> Words<2>;
    to_m16_from_i8i8(a0: u64, a1: u32) -> Words<2>;
    to_m16_from_m16m16(a0: Words<2>, a1: Words<2>) -> Words<2>;
    to_m16_from_i8i8d(a0: u64, a1: u32, a2: f64) -> Words<2>;
    to_m16_from_i8i8i8(a0: u64, a1: u32, a2: u8) -> Words<2>;
    to_m16_from_i8i8i8d(a0: u64, a1: u32, a2: u8, a3: f64) -> Words<2>;
    to_m16_from_i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32) -> Words<2>;
    to_m16_from_i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16) -> Words<2>;
    to_m16_from_i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize) -> Words<2>;
    to_m16_from_i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64) -> Words<2>;
    to_m16_from_i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32) -> Words<2>;
    to_m16_from_i8i8i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32, a8: u8, a9: i32) -> Words<2>;
    to_m16_from_i8i8i8i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32, a8: u8, a9: i32, a10: u16) -> Words<2>;
    to_m24_from_none() -> Words<3>;
    to_m24_from_d(a0: f64) -> Words<3>;
    to_m24_from_i8(a0: u64) -> Words<3>;
    to_m24_from_dd(a0: f64, a1: f64) -> Words<3>;
    to_m24_from_i8f(a0: u64, a1: f32) -> Words<3>;
    to_m24_from_i8i8(a0: u64, a1: u32) -> Words<3>;
    to_m24_from_i8fi8(a0: u64, a1: f32, a2: u8) -> Words<3>;
    to_m24_from_i8i8i8(a0: u64, a1: u32, a2: u8) -> Words<3>;
    to_m24_from_fi8fi8(a0: f32, a1: u32, a2: f32, a3: i32) -> Words<3>;
    to_m24_from_i8fi8i8(a0: u64, a1: f32, a2: u8, a3: i32) -> Words<3>;
    to_m24_from_i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32) -> Words<3>;
    to_m24_from_i8i8i8dd(a0: u64, a1: u32, a2: u8, a3: f64, a4: f64) -> Words<3>;
    to_m24_from_i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16) -> Words<3>;
    to_m24_from_ffi8i8i8i8(a0: f32, a1: f32, a2: u8, a3: i32, a4: u16, a5: usize) -> Words<3>;
    to_m24_from_i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize) -> Words<3>;
    to_m24_from_i8i8i8di8i8i8(a0: u64, a1: u32, a2: u8, a3: f64, a4: u16, a5: usize, a6: u64) -> Words<3>;
    to_m24_from_i8i8i8i8i8i8f(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: f32) -> Words<3>;
    to_m24_from_i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64) -> Words<3>;
    to_m24_from_fi8ffi8fi8f(a0: f32, a1: u32, a2: f32, a3: f32, a4: u16, a5: f32, a6: u64, a7: f32) -> Words<3>;
    to_m24_from_i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32) -> Words<3>;
    to_m24_from_i8i8i8i8i8i8i8i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32, a8: u8, a9: i32, a10: u16, a11: usize, a12: u64, a13: u32, a14: u8) -> Words<3>;
    to_m32_from_none() -> Words<4>;
    to_m32_from_i8(a0: u64) -> Words<4>;
    to_m32_from_i8i8(a0: u64, a1: u32) -> Words<4>;
    to_m32_from_m16m16(a0: Words<2>, a1: Words<2>) -> Words<4>;
    to_m32_from_i8i8i8(a0: u64, a1: u32, a2: u8) -> Words<4>;
    to_m32_from_i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32) -> Words<4>;
    to_m32_from_i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16) -> Words<4>;
    to_m32_from_i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize) -> Words<4>;
    to_m32_from_i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64) -> Words<4>;
    to_m32_from_i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32) -> Words<4>;
    to_m40_from_none() -> Words<5>;
    to_m40_from_i8(a0: u64) -> Words<5>;
    to_m40_from_i8i8(a0: u64, a1: u32) -> Words<5>;
    to_m40_from_i8i8i8(a0: u64, a1: u32, a2: u8) -> Words<5>;
    to_m40_from_i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32) -> Words<5>;
    to_m40_from_i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16) -> Words<5>;
    to_m40_from_i8i8i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize, a6: u64, a7: u32) -> Words<5>;
    to_m64_from_none() -> Words<8>;
    to_m64_from_i8(a0: u64) -> Words<8>;
    to_m64_from_i8i8(a0: u64, a1: u32) -> Words<8>;
    to_m64_from_i8i8i8(a0: u64, a1: u32, a2: u8) -> Words<8>;
    to_m64_from_i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32) -> Words<8>;
    to_m64_from_i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16) -> Words<8>;
    to_m64_from_i8i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16, a5: usize) -> Words<8>;
    to_m88_from_none() -> Words<11>;
    to_m88_from_i8(a0: u64) -> Words<11>;
    to_m88_from_m16(a0: Words<2>) -> Words<11>;
    to_m88_from_i8i8(a0: u64, a1: u32) -> Words<11>;
    to_m88_from_i8i8i8(a0: u64, a1: u32, a2: u8) -> Words<11>;
    to_m88_from_i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32) -> Words<11>;
    to_m88_from_i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16) -> Words<11>;
    to_m128_from_none() -> Words<16>;
    to_m128_from_i8(a0: u64) -> Words<16>;
    to_m128_from_i8i8(a0: u64, a1: u32) -> Words<16>;
    to_m128_from_i8i8i8(a0: u64, a1: u32, a2: u8) -> Words<16>;
    to_m128_from_i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32) -> Words<16>;
    to_m128_from_i8i8i8i8i8(a0: u64, a1: u32, a2: u8, a3: i32, a4: u16) -> Words<16>;
    to_m256_from_none() -> Words<32>;
    to_m512_from_i8i8(a0: u64, a1: u32) -> Words<64>;
    to_m512_from_i8i8i8(a0: u64, a1: u32, a2: u8) -> Words<64>;
    pair_of_integers(a0: u64, a1: Pair<i32>, a2: f32, a3: u8, a4: Pair<i32>) -> Pair<i32>;
    pair_of_floats(a0: u64, a1: Pair<f32>, a2: f32, a3: u8, a4: Pair<f32>) -> Pair<f32>;
    pair_of_doubles(a0: u64, a1: Pair<f64>, a2: f64, a3: u8) -> Pair<f64>;
    small_pair(a0: Pair<u16>, a1: f64, a2: u64, a3: u8, a4: Pair<u16>) -> Pair<u16>;
}

#[test]
fn every_shape_of_call_keeps_every_value() {
    let title = Title::new();
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut wrong = Vec::new();
    for (name, shape) in SHAPES {
        let round = std::panic::AssertUnwindSafe(|| (0..20).for_each(|_| shape(&title, &mut next)));
        if std::panic::catch_unwind(round).is_err() {
            wrong.push(*name);
        }
    }
    println!("{} shapes", SHAPES.len());
    assert!(wrong.is_empty(), "{wrong:?}");
}
