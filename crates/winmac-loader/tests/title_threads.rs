//! mac: threads that begin and end in the title's x86-64 code and run functions of ours in between, as the title's do.
//!
//! The code page below stands for the title: it takes a function of ours from a table, calls it and ends the thread, by
//! returning or by `ExitThread`. In an ARM64EC build each of these calls goes from x86-64 code over into ARM64 code. What
//! is asked: the values that go in and come out, thread-locals with a destructor (once for each thread, at its end), a
//! caught panic above frames of the title, memory given to another thread, and a small stack used almost to its end.
#![cfg(all(windows, any(target_arch = "x86_64", target_arch = "arm64ec")))]

use std::cell::Cell;
use std::hint::black_box;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE, VirtualAlloc, VirtualProtect};
use windows_sys::Win32::System::Threading::{
    CreateThread, ExitThread, GetExitCodeThread, INFINITE, STACK_SIZE_PARAM_IS_A_RESERVATION, WaitForSingleObject,
};

/// What the title's code is handed: a function of ours, its argument, and how to end (null: by returning).
#[repr(C)]
struct Table {
    ours: extern "system" fn(u64) -> u32,
    value: u64,
    exit: Option<unsafe extern "system" fn(u32) -> !>,
}

/// `Table`'s user, x86-64 code in fresh memory whatever this program is built for.
fn title() -> unsafe extern "system" fn(*mut core::ffi::c_void) -> u32 {
    const CODE: [u8; 35] = [
        0x53, // push rbx
        0x48, 0x83, 0xec, 0x20, // sub rsp, 20h
        0x48, 0x89, 0xcb, // mov rbx, rcx
        0x48, 0x8b, 0x4b, 0x08, // mov rcx, [rbx + 8]
        0xff, 0x13, // call [rbx]
        0x48, 0x83, 0x7b, 0x10, 0x00, // cmp qword ptr [rbx + 10h], 0
        0x74, 0x05, // je over the next two
        0x89, 0xc1, // mov ecx, eax
        0xff, 0x53, 0x10, // call [rbx + 10h]
        0x48, 0x83, 0xc4, 0x20, // add rsp, 20h
        0x5b, // pop rbx
        0xc3, // ret
        0xcc, 0xcc, 0xcc, // int3
    ];
    // SAFETY: a fresh page, filled with complete functions before it is made executable.
    unsafe {
        let page = VirtualAlloc(std::ptr::null(), 4096, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE).cast::<u8>();
        assert!(!page.is_null());
        std::ptr::copy_nonoverlapping(CODE.as_ptr(), page, CODE.len());
        assert_ne!(VirtualProtect(page.cast(), 4096, PAGE_EXECUTE_READ, &mut 0), 0);
        std::mem::transmute(page)
    }
}

static BEGUN: AtomicU32 = AtomicU32::new(0);
static ENDED: AtomicU32 = AtomicU32::new(0);
static GIVEN: Mutex<Vec<Vec<u64>>> = Mutex::new(Vec::new());

struct AtEnd(Cell<u64>);
impl Drop for AtEnd {
    fn drop(&mut self) {
        assert_ne!(self.0.get(), 0);
        ENDED.fetch_add(1, SeqCst);
    }
}
thread_local! {
    static HERE: AtEnd = {
        BEGUN.fetch_add(1, SeqCst);
        AtEnd(Cell::new(0))
    };
}

/// Uses most of a 128 KiB stack.
#[inline(never)]
fn deep(value: u64) -> u64 {
    let mut room = [0u8; 80 * 1024];
    for (i, b) in black_box(&mut room).iter_mut().enumerate().step_by(4096) {
        *b = (value + i as u64) as u8;
    }
    black_box(&room).iter().map(|&b| u64::from(b)).sum()
}

extern "system" fn ours(value: u64) -> u32 {
    HERE.with(|h| h.0.set(h.0.get() + value + 1));
    // As a panic of ours is caught, without the message the hook prints.
    let caught = std::panic::catch_unwind(|| -> u64 { std::panic::resume_unwind(Box::new(value * 3)) });
    let caught = *caught.unwrap_err().downcast::<u64>().unwrap();
    assert_eq!(caught, value * 3);
    assert_eq!(deep(value), deep(value));
    GIVEN.lock().unwrap().push(vec![value; 100 + value as usize % 1000]);
    HERE.with(|h| assert_eq!(h.0.get(), value + 1));
    (value as u32).wrapping_mul(0x9e37_79b9)
}

#[test]
fn threads_that_begin_and_end_in_the_titles_code_run_ours() {
    let title = title();
    let mut n = 0;
    for exit in [None, Some(ExitThread as unsafe extern "system" fn(u32) -> !)] {
        for _ in 0..25 {
            let tables: Vec<Table> = (0..8).map(|i| Table { ours, value: n + i, exit }).collect();
            n += 8;
            // SAFETY: `tables` outlives the threads, which are waited for below.
            let threads: Vec<HANDLE> = tables
                .iter()
                .map(|t| unsafe {
                    let at = std::ptr::from_ref(t).cast();
                    let h = CreateThread(std::ptr::null(), 128 << 10, Some(title), at, STACK_SIZE_PARAM_IS_A_RESERVATION, std::ptr::null_mut());
                    assert!(!h.is_null());
                    h
                })
                .collect();
            for (h, t) in threads.into_iter().zip(&tables) {
                let mut code = 0;
                // SAFETY: a thread's handle of ours, closed once.
                unsafe {
                    WaitForSingleObject(h, INFINITE);
                    assert_ne!(GetExitCodeThread(h, &mut code), 0);
                    CloseHandle(h);
                }
                assert_eq!(code, (t.value as u32).wrapping_mul(0x9e37_79b9));
            }
            assert_eq!((BEGUN.load(SeqCst), ENDED.load(SeqCst)), (n as u32, n as u32));
        }
    }
    // Threads of ours that call the title's code, which calls us.
    let threads: Vec<_> = (0..40u64)
        .map(|i| {
            std::thread::spawn(move || {
                let table = Table { ours, value: 1000 + i, exit: None };
                // SAFETY: the page takes a `Table`.
                unsafe { title((&raw const table).cast_mut().cast()) }
            })
        })
        .collect();
    for (i, t) in threads.into_iter().enumerate() {
        assert_eq!(t.join().unwrap(), (1000 + i as u32).wrapping_mul(0x9e37_79b9));
    }
    assert_eq!((BEGUN.load(SeqCst), ENDED.load(SeqCst)), (n as u32 + 40, n as u32 + 40));
    // Memory allocated on threads that are gone is read and freed here.
    let given = std::mem::take(&mut *GIVEN.lock().unwrap());
    assert_eq!(given.len(), n as usize + 40);
    assert!(given.iter().all(|v| v.len() == 100 + v[0] as usize % 1000 && v.iter().all(|&x| x == v[0])));
}
