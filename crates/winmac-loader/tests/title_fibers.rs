//! mac: fibers whose x86-64 code runs functions of ours and changes to another fiber in between, as a title's jobs may.
//!
//! In an ARM64EC build each round goes from x86-64 code over into ARM64 code and back twice, and the stack changes under it.
//! What is asked: every fiber comes back to its registers (rbx, rsi, xmm6), its stack and its values, and what belongs to the
//! thread is the same on all its fibers. Once the title's code calls `SwitchToFiber`, once a function of ours does.
#![cfg(all(windows, any(target_arch = "x86_64", target_arch = "arm64ec")))]

use std::cell::Cell;
use std::ffi::c_void;
use std::hint::black_box;

use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE, VirtualAlloc, VirtualProtect};
use windows_sys::Win32::System::Threading::{ConvertFiberToThread, ConvertThreadToFiber, CreateFiber, DeleteFiber, SwitchToFiber};

/// What the title's code is handed.
#[repr(C)]
struct Table {
    ours: extern "system" fn(u64) -> u64,
    switch: unsafe extern "system" fn(*const c_void),
    other: Cell<*mut c_void>,
    value: Cell<u64>,
    rounds: u32,
}

/// `rounds` times: `value += ours(value)`, then `switch(other)`. `ud2` if xmm6 is another one after it.
fn title() -> unsafe extern "system" fn(*mut c_void) {
    const CODE: [u8; 65] = [
        0x53, // push rbx
        0x56, // push rsi
        0x48, 0x83, 0xec, 0x38, // sub rsp, 38h
        0x0f, 0x29, 0x74, 0x24, 0x20, // movaps [rsp + 20h], xmm6
        0x48, 0x89, 0xcb, // mov rbx, rcx
        0x8b, 0x73, 0x20, // mov esi, [rbx + 20h]
        0x66, 0x0f, 0x6e, 0xf6, // movd xmm6, esi
        0x48, 0x8b, 0x4b, 0x18, // again: mov rcx, [rbx + 18h]
        0xff, 0x13, // call [rbx]
        0x48, 0x01, 0x43, 0x18, // add [rbx + 18h], rax
        0x48, 0x8b, 0x4b, 0x10, // mov rcx, [rbx + 10h]
        0xff, 0x53, 0x08, // call [rbx + 8]
        0x66, 0x0f, 0x7e, 0xf0, // movd eax, xmm6
        0x3b, 0x43, 0x20, // cmp eax, [rbx + 20h]
        0x75, 0x10, // jne wrong
        0xff, 0xce, // dec esi
        0x75, 0xe2, // jnz again
        0x0f, 0x28, 0x74, 0x24, 0x20, // movaps xmm6, [rsp + 20h]
        0x48, 0x83, 0xc4, 0x38, // add rsp, 38h
        0x5e, // pop rsi
        0x5b, // pop rbx
        0xc3, // ret
        0x0f, 0x0b, // wrong: ud2
    ];
    // SAFETY: a fresh page, filled with a complete function before it is made executable.
    unsafe {
        let page = VirtualAlloc(std::ptr::null(), 4096, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE).cast::<u8>();
        assert!(!page.is_null());
        std::ptr::copy_nonoverlapping(CODE.as_ptr(), page, CODE.len());
        assert_ne!(VirtualProtect(page.cast(), 4096, PAGE_EXECUTE_READ, &mut 0), 0);
        std::mem::transmute(page)
    }
}

thread_local!(static CALLS: Cell<u64> = const { Cell::new(0) });

fn step(value: u64) -> u64 {
    value.rotate_left(7) ^ 0x9e37_79b9_7f4a_7c15
}

/// A function of ours with a stack and a caught panic of its own.
extern "system" fn ours(value: u64) -> u64 {
    CALLS.with(|c| c.set(c.get() + 1));
    let mut room = [0u8; 20 * 1024];
    black_box(&mut room).iter_mut().step_by(1024).for_each(|b| *b = value as u8);
    assert_eq!(black_box(&room).iter().map(|&b| u64::from(b)).sum::<u64>(), 20 * (value & 0xff));
    let caught = std::panic::catch_unwind(|| -> u64 { std::panic::resume_unwind(Box::new(step(value))) });
    *caught.unwrap_err().downcast::<u64>().unwrap()
}

/// `SwitchToFiber` from a function of ours, with something of its own on the stack.
unsafe extern "system" fn ours_switches(to: *const c_void) {
    let own = black_box([to as usize; 64]);
    // SAFETY: the caller's.
    unsafe { SwitchToFiber(to) };
    assert!(black_box(own).iter().all(|&x| x == to as usize));
}

#[test]
fn fibers_in_the_titles_code_run_ours_and_change_places() {
    const ROUNDS: u32 = 1500;
    let title = title();
    let expected = |start: u64| (0..ROUNDS).fold(start, |v, _| v.wrapping_add(step(v)));
    std::thread::scope(|s| {
        for t in 0..6u64 {
            s.spawn(move || {
                for switch in [SwitchToFiber as unsafe extern "system" fn(*const c_void), ours_switches] {
                    CALLS.with(|c| c.set(0));
                    let table = |value: u64, rounds: u32| Table { ours, switch, other: Cell::new(std::ptr::null_mut()), value: Cell::new(value), rounds };
                    // Three fibers in a ring: this thread's first, which ends after its rounds, and two that never do.
                    let ring = [table(t + 1, ROUNDS), table(t + 100, u32::MAX), table(t + 200, u32::MAX)];
                    // SAFETY: the page takes a `Table`; the fibers are not run any more when they are deleted, and `ring` outlives them.
                    unsafe {
                        let first = ConvertThreadToFiber(std::ptr::null());
                        assert!(!first.is_null());
                        let fibers = [1, 2].map(|i| CreateFiber(256 << 10, Some(title), (&raw const ring[i]).cast()));
                        assert!(fibers.iter().all(|f| !f.is_null()));
                        ring[0].other.set(fibers[0]);
                        ring[1].other.set(fibers[1]);
                        ring[2].other.set(first);
                        title((&raw const ring[0]).cast_mut().cast());
                        fibers.iter().for_each(|&f| DeleteFiber(f));
                        assert_ne!(ConvertFiberToThread(), 0);
                    }
                    assert_eq!(ring.each_ref().map(|r| r.value.get()), [t + 1, t + 100, t + 200].map(expected));
                    assert_eq!(CALLS.with(Cell::get), 3 * u64::from(ROUNDS));
                }
            });
        }
    });
}
