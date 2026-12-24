//! mac: the two thunks of ours around functions of the title. One runs a state setter once more for every recording slot that was
//! added (`replay_install`), the other does something of ours after a call the title makes (`call_after`).
//!
//! Both are x86-64 code in every build and call functions of ours in the middle, which are ARM64 code in an ARM64EC build. What is
//! asked: every run of the title's function gets the registers and the stack as its caller set them, the caller gets what the
//! function returned and finds its own registers as they were, and each run goes to the slot it is for.
#![cfg(all(windows, any(target_arch = "x86_64", target_arch = "arm64ec")))]

mod bath;

use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst};

use bath::{RAX, RCX, Regs, code_page};
use winmac_loader::{call_after, replay_bytes, replay_dirty, replay_for, replay_install, replayed};

unsafe extern "C" {
    /// This program's index of static TLS, as the title has one.
    safe static _tls_index: u32;
}

/// The title's two bytes of the calling thread: 1 on a recording thread, and the slot it records for. They stand in the first word of
/// this program's static TLS, the C run time's mark of where that begins (`_tls_start`), which nobody reads.
fn bytes() -> *mut [u8; 2] {
    let array: usize;
    // SAFETY: reads the TEB's pointer to the calling thread's TLS array, and this program's entry of it.
    unsafe {
        #[cfg(target_arch = "x86_64")]
        std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags));
        #[cfg(target_arch = "arm64ec")]
        std::arch::asm!("ldr {}, [x18, #0x58]", out(reg) array, options(nostack, readonly, preserves_flags));
        *((array + _tls_index as usize * 8) as *const *mut [u8; 2])
    }
}

fn set_bytes(flag: u8, index: u8) {
    // SAFETY: the calling thread's own, and longer than two bytes.
    unsafe { bytes().write([flag, index]) };
}

// Stand-ins for the title's functions, written for this test, by their places in `CODE`:
// `setter` keeps what it is given in the slot of a recording thread, or in the three slots the title was built with; it answers how
// many runs there were before it, the thread's two bytes, and in xmm0 what it was given in xmm1. `outer` passes on what it is given
// to `setter` and calls it again with other values. `marker` answers a word of its data. `passes` passes all on to `first` (slot:
// r10), which calls `second`; both calls are to be replaced. All leave other values in every register they may.
const SETTER: usize = 0x0;
const OUTER: usize = 0x90;
const MARKER: usize = 0x12e;
const PASSES: usize = 0x13d;
const SITE_1: usize = 0x1a9;
const SITE_2: usize = 0x1d0;

/// The stand-ins for the title's functions, and behind them their data: its TLS index, where the bytes are in the block, the setter's runs, the
/// marker's runs, the marker's answer, and from 100h on the slots.
fn title() -> usize {
    code_page(&CODE, 0x2000)
}

fn word(page: usize, at: usize) -> &'static AtomicU64 {
    // SAFETY: inside the data behind the title's functions, which stays.
    unsafe { &*((page + 0x1000 + at) as *const AtomicU64) }
}

/// What the slot was given last (as `given` has it), and how often.
fn slot(page: usize, k: usize) -> ([u64; 22], u64) {
    let at = |i: usize| word(page, 0x100 + k * 0x100 + i * 8).load(SeqCst);
    (std::array::from_fn(at), at(22))
}

/// rcx, rdx, r8, r9, r10, nothing, xmm0 to xmm3, and the eight arguments on the stack.
fn given(r: &Regs) -> [u64; 22] {
    let mut g = [0; 22];
    g[..2].copy_from_slice(&r.gpr[1..3]);
    g[2..5].copy_from_slice(&r.gpr[8..11]);
    g[6..14].copy_from_slice(r.xmm[..4].as_flattened());
    g[14..].copy_from_slice(&r.stack);
    g
}

/// Calls the title's function at `function` with everything set from `seed`; both sides of the call.
fn run(function: usize, seed: u64) -> (Regs, Regs) {
    let before = Regs::filled(seed);
    let mut after = before;
    // SAFETY: a function of `CODE`, which takes any values.
    unsafe { after.run(function) };
    assert!(before.callers_are(&after), "{before:x?} {after:x?}");
    (before, after)
}

#[test]
fn a_setter_runs_once_more_for_every_added_slot() {
    const ADDED: [u8; 3] = [3, 4, 7];
    const DIRTY: u32 = 0x50;
    const ANSWER: u64 = 0x8765_4321;
    static ROWS: [[AtomicU32; 32]; 3] = [const { [const { AtomicU32::new(0) }; 32] }; 3];
    let page = title();
    word(page, 0).store(u64::from(_tls_index), SeqCst);
    word(page, 8).store(0, SeqCst);
    word(page, 0x20).store(ANSWER, SeqCst);
    replay_bytes(_tls_index, 0, 1);
    replay_dirty(ROWS.each_ref().map(|r| r.as_ptr() as usize));
    let [setter, outer, marker, end] = [SETTER, OUTER, MARKER, PASSES].map(|at| page + at);
    // SAFETY: whole functions of `CODE`, none of which has run.
    let failed = unsafe { replay_install(&[(setter, outer, 0), (outer, marker, 0), (marker, end, DIRTY)]) };
    assert!(failed.is_empty(), "{failed:?}");

    let counts = || -> [u64; 16] { std::array::from_fn(|k| slot(page, k).1) };
    let runs = || word(page, 0x10).load(SeqCst);
    // The slots written are `slots`, each `times` times, the last time with `last`.
    let written = |was: [u64; 16], slots: &[usize], times: u64, last: [u64; 22]| {
        for (k, was) in was.into_iter().enumerate() {
            let (got, count) = slot(page, k);
            let hit = slots.contains(&k);
            assert_eq!(count, was + if hit { times } else { 0 }, "slot {k}");
            assert!(!hit || got == last, "slot {k}: {got:x?} for {last:x?}");
        }
    };
    // `outer`'s second call.
    let second = |r: &Regs| {
        let rcx = r.gpr[RCX];
        let mut g = given(r);
        g[..5].copy_from_slice(&[rcx.wrapping_add(1), rcx, rcx, rcx, rcx]);
        g[6..14].copy_from_slice([[rcx, 0]; 4].as_flattened());
        g
    };
    for round in 0..200u64 {
        for (added, slots) in [(&ADDED[..], &[0, 1, 2, 3, 4, 7][..]), (&[], &[0, 1, 2])] {
            replay_for(added);
            let more = added.len() as u64;
            // On a thread that does not record: once for every added slot, then as the title called it.
            set_bytes(0, 0x2A);
            let (was, had, times) = (counts(), runs(), replayed());
            let (before, after) = run(setter, round);
            written(was, slots, 1, given(&before));
            assert_eq!((after.gpr[RAX], after.xmm[0]), ((had + more) << 16 | 0x2A00, before.xmm[1]));
            assert_eq!((runs(), replayed() - times), (had + more + 1, usize::from(more > 0)));
            // A setter that calls another: the other's runs are the outer one's.
            let (was, had, times) = (counts(), runs(), replayed());
            let (before, _) = run(outer, !round);
            written(was, slots, 2, second(&before));
            assert_eq!((runs(), replayed() - times), (had + 2 * (more + 1), usize::from(more > 0)));
            // A setter that marks every slot: runs once, and the added slots are marked for it.
            let (was, had, times) = (counts(), word(page, 0x18).load(SeqCst), replayed());
            let (_, after) = run(marker, round << 32);
            assert_eq!(after.gpr[RAX], ANSWER);
            assert_eq!((counts(), word(page, 0x18).load(SeqCst), replayed()), (was, had + 1, times));
            for row in &ROWS {
                for (k, w) in row.iter().enumerate() {
                    let marked = k > 0 && added.contains(&(k as u8 - 1));
                    assert_eq!(w.swap(0, SeqCst), if marked { DIRTY } else { 0 });
                }
            }
            // SAFETY: as in `set_bytes`.
            assert_eq!(unsafe { bytes().read() }, [0, 0x2A]);
        }
        // On recording threads: each its own slot, and nothing is run again.
        replay_for(&ADDED);
        let times = replayed();
        std::thread::scope(|s| {
            for k in 0..8u8 {
                s.spawn(move || {
                    set_bytes(1, k);
                    for i in 0..10 {
                        let was = slot(page, k.into()).1;
                        let (before, after) = run(setter, round << 8 | i);
                        assert_eq!((slot(page, k.into()), after.gpr[RAX] & 0xFFFF), ((given(&before), was + 1), u64::from(k) << 8 | 1));
                        let (before, _) = run(outer, round << 8 | i);
                        assert_eq!(slot(page, k.into()), (second(&before), was + 3));
                        run(marker, i);
                    }
                });
            }
        });
        assert_eq!(replayed(), times);
        assert!(ROWS.iter().flatten().all(|w| w.load(SeqCst) == 0));
    }
}

thread_local!(static SEEN: RefCell<Vec<(usize, usize)>> = const { RefCell::new(Vec::new()) });

/// Something of ours, with a caught panic of its own.
fn seen(first: usize, cookie: usize) {
    let caught = std::panic::catch_unwind(|| -> usize { std::panic::resume_unwind(Box::new(first)) });
    assert_eq!(*caught.unwrap_err().downcast::<usize>().unwrap(), first);
    SEEN.with_borrow_mut(|s| s.push((first, cookie)));
}

#[test]
fn something_of_ours_runs_after_a_call_of_the_titles() {
    let page = title();
    for (site, cookie) in [(SITE_1, 11), (SITE_2, 22)] {
        let old = CODE[site..site + 5].try_into().unwrap();
        // SAFETY: a call of `CODE`, which has not run; what it calls returns to it.
        unsafe { call_after(page + site, &old, seen, cookie) }.unwrap();
    }
    std::thread::scope(|s| {
        for t in 0..8u64 {
            s.spawn(move || {
                for round in 0..2000u64 {
                    let mut before = Regs::filled(t << 32 | round);
                    before.gpr[10] = t; // the slot
                    let mut after = before;
                    // SAFETY: a function of `CODE`, which takes any values.
                    unsafe { after.run(page + PASSES) };
                    assert!(before.callers_are(&after), "{before:x?} {after:x?}");
                    let rcx = before.gpr[RCX];
                    assert_eq!(slot(page, t as usize), (given(&before), round + 1));
                    assert_eq!(after.gpr[RAX], (!rcx.wrapping_add(1)).wrapping_add(rcx.wrapping_mul(2)));
                    assert_eq!(after.xmm[0], [rcx.wrapping_add(1); 2]);
                    assert_eq!(SEEN.take(), [(rcx.wrapping_add(1) as usize, 22), (rcx as usize, 11)]);
                }
            });
        }
    });
}

#[rustfmt::skip]
const CODE: [u8; 693] = [
    // setter:
    0x53, // push rbx
    0x56, // push rsi
    0x57, // push rdi
    0x48, 0x83, 0xec, 0x20, // sub rsp, 0x20
    0x65, 0x48, 0x8b, 0x04, 0x25, 0x58, 0x00, 0x00, 0x00, // mov rax, qword ptr gs:[0x58]
    0x8b, 0x35, 0xea, 0x0f, 0x00, 0x00, // mov esi, dword ptr [rip + 0xfea]
    0x48, 0x8b, 0x04, 0xf0, // mov rax, qword ptr [rax + 8*rsi]
    0x48, 0x03, 0x05, 0xe7, 0x0f, 0x00, 0x00, // add rax, qword ptr [rip + 0xfe7]
    0x48, 0x8d, 0x1d, 0xd8, 0x10, 0x00, 0x00, // lea rbx, [rip + 0x10d8]
    0x80, 0x38, 0x01, // cmp byte ptr [rax], 0x1
    0x75, 0x0b, // jne 0x38 <every>
    0x0f, 0xb6, 0x70, 0x01, // movzx esi, byte ptr [rax + 0x1]
    0xe8, 0xe2, 0x01, 0x00, 0x00, // call 0x218 <store>
    0xeb, 0x0e, // jmp 0x46 <stored>
    // every:
    0x31, 0xf6, // xor esi, esi
    // again:
    0xe8, 0xd9, 0x01, 0x00, 0x00, // call 0x218 <store>
    0xff, 0xc6, // inc esi
    0x83, 0xfe, 0x03, // cmp esi, 0x3
    0x72, 0xf4, // jb 0x3a <again>
    // stored:
    0x0f, 0xb7, 0x08, // movzx ecx, word ptr [rax]
    0xb8, 0x01, 0x00, 0x00, 0x00, // mov eax, 0x1
    0xf0, // lock
    0x48, 0x0f, 0xc1, 0x05, 0xb9, 0x0f, 0x00, 0x00, // xadd qword ptr [rip + 0xfb9], rax
    0x48, 0xc1, 0xe0, 0x10, // shl rax, 0x10
    0x48, 0x09, 0xc8, // or rax, rcx
    0x0f, 0x28, 0xc1, // movaps xmm0, xmm1
    0x48, 0x83, 0xc9, 0xff, // or rcx, -0x1
    0x48, 0x89, 0xca, // mov rdx, rcx
    0x49, 0x89, 0xc8, // mov r8, rcx
    0x49, 0x89, 0xc9, // mov r9, rcx
    0x49, 0x89, 0xca, // mov r10, rcx
    0x49, 0x89, 0xcb, // mov r11, rcx
    0x66, 0x0f, 0x76, 0xc9, // pcmpeqd xmm1, xmm1
    0x66, 0x0f, 0x76, 0xd2, // pcmpeqd xmm2, xmm2
    0x66, 0x0f, 0x76, 0xdb, // pcmpeqd xmm3, xmm3
    0x66, 0x0f, 0x76, 0xe4, // pcmpeqd xmm4, xmm4
    0x66, 0x0f, 0x76, 0xed, // pcmpeqd xmm5, xmm5
    0x48, 0x83, 0xc4, 0x20, // add rsp, 0x20
    0x5f, // pop rdi
    0x5e, // pop rsi
    0x5b, // pop rbx
    0xc3, // ret
    // outer:
    0x53, // push rbx
    0x48, 0x83, 0xec, 0x60, // sub rsp, 0x60
    0x48, 0x89, 0xcb, // mov rbx, rcx
    0x4c, 0x8b, 0x9c, 0x24, 0x90, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0x90]
    0x4c, 0x89, 0x5c, 0x24, 0x20, // mov qword ptr [rsp + 0x20], r11
    0x4c, 0x8b, 0x9c, 0x24, 0x98, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0x98]
    0x4c, 0x89, 0x5c, 0x24, 0x28, // mov qword ptr [rsp + 0x28], r11
    0x4c, 0x8b, 0x9c, 0x24, 0xa0, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0xa0]
    0x4c, 0x89, 0x5c, 0x24, 0x30, // mov qword ptr [rsp + 0x30], r11
    0x4c, 0x8b, 0x9c, 0x24, 0xa8, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0xa8]
    0x4c, 0x89, 0x5c, 0x24, 0x38, // mov qword ptr [rsp + 0x38], r11
    0x4c, 0x8b, 0x9c, 0x24, 0xb0, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0xb0]
    0x4c, 0x89, 0x5c, 0x24, 0x40, // mov qword ptr [rsp + 0x40], r11
    0x4c, 0x8b, 0x9c, 0x24, 0xb8, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0xb8]
    0x4c, 0x89, 0x5c, 0x24, 0x48, // mov qword ptr [rsp + 0x48], r11
    0x4c, 0x8b, 0x9c, 0x24, 0xc0, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0xc0]
    0x4c, 0x89, 0x5c, 0x24, 0x50, // mov qword ptr [rsp + 0x50], r11
    0x4c, 0x8b, 0x9c, 0x24, 0xc8, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0xc8]
    0x4c, 0x89, 0x5c, 0x24, 0x58, // mov qword ptr [rsp + 0x58], r11
    0xe8, 0xfb, 0xfe, 0xff, 0xff, // call 0x0 <setter>
    0x48, 0x8d, 0x4b, 0x01, // lea rcx, [rbx + 0x1]
    0x48, 0x89, 0xda, // mov rdx, rbx
    0x49, 0x89, 0xd8, // mov r8, rbx
    0x49, 0x89, 0xd9, // mov r9, rbx
    0x49, 0x89, 0xda, // mov r10, rbx
    0x66, 0x48, 0x0f, 0x6e, 0xc3, // movq xmm0, rbx
    0x0f, 0x28, 0xc8, // movaps xmm1, xmm0
    0x0f, 0x28, 0xd0, // movaps xmm2, xmm0
    0x0f, 0x28, 0xd8, // movaps xmm3, xmm0
    0xe8, 0xd8, 0xfe, 0xff, 0xff, // call 0x0 <setter>
    0x48, 0x83, 0xc4, 0x60, // add rsp, 0x60
    0x5b, // pop rbx
    0xc3, // ret
    // marker:
    0x8b, 0x05, 0xec, 0x0e, 0x00, 0x00, // mov eax, dword ptr [rip + 0xeec]
    0xf0, // lock
    0x48, 0xff, 0x05, 0xdc, 0x0e, 0x00, 0x00, // inc qword ptr [rip + 0xedc]
    0xc3, // ret
    // passes:
    0x48, 0x83, 0xec, 0x68, // sub rsp, 0x68
    0x4c, 0x8b, 0x9c, 0x24, 0x90, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0x90]
    0x4c, 0x89, 0x5c, 0x24, 0x20, // mov qword ptr [rsp + 0x20], r11
    0x4c, 0x8b, 0x9c, 0x24, 0x98, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0x98]
    0x4c, 0x89, 0x5c, 0x24, 0x28, // mov qword ptr [rsp + 0x28], r11
    0x4c, 0x8b, 0x9c, 0x24, 0xa0, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0xa0]
    0x4c, 0x89, 0x5c, 0x24, 0x30, // mov qword ptr [rsp + 0x30], r11
    0x4c, 0x8b, 0x9c, 0x24, 0xa8, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0xa8]
    0x4c, 0x89, 0x5c, 0x24, 0x38, // mov qword ptr [rsp + 0x38], r11
    0x4c, 0x8b, 0x9c, 0x24, 0xb0, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0xb0]
    0x4c, 0x89, 0x5c, 0x24, 0x40, // mov qword ptr [rsp + 0x40], r11
    0x4c, 0x8b, 0x9c, 0x24, 0xb8, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0xb8]
    0x4c, 0x89, 0x5c, 0x24, 0x48, // mov qword ptr [rsp + 0x48], r11
    0x4c, 0x8b, 0x9c, 0x24, 0xc0, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0xc0]
    0x4c, 0x89, 0x5c, 0x24, 0x50, // mov qword ptr [rsp + 0x50], r11
    0x4c, 0x8b, 0x9c, 0x24, 0xc8, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0xc8]
    0x4c, 0x89, 0x5c, 0x24, 0x58, // mov qword ptr [rsp + 0x58], r11
    // site_1:
    0xe8, 0x05, 0x00, 0x00, 0x00, // call 0x1b3 <first>
    0x48, 0x83, 0xc4, 0x68, // add rsp, 0x68
    0xc3, // ret
    // first:
    0x53, // push rbx
    0x56, // push rsi
    0x57, // push rdi
    0x48, 0x83, 0xec, 0x20, // sub rsp, 0x20
    0x48, 0x8d, 0x1d, 0x3f, 0x0f, 0x00, 0x00, // lea rbx, [rip + 0xf3f]
    0x44, 0x89, 0xd6, // mov esi, r10d
    0xe8, 0x4f, 0x00, 0x00, 0x00, // call 0x218 <store>
    0x48, 0x89, 0xce, // mov rsi, rcx
    0x48, 0x8d, 0x4e, 0x01, // lea rcx, [rsi + 0x1]
    // site_2:
    0xe8, 0x0c, 0x00, 0x00, 0x00, // call 0x1e1 <second>
    0x48, 0x8d, 0x04, 0x70, // lea rax, [rax + 2*rsi]
    0x48, 0x83, 0xc4, 0x20, // add rsp, 0x20
    0x5f, // pop rdi
    0x5e, // pop rsi
    0x5b, // pop rbx
    0xc3, // ret
    // second:
    0x48, 0x89, 0xc8, // mov rax, rcx
    0x48, 0xf7, 0xd0, // not rax
    0x66, 0x48, 0x0f, 0x6e, 0xc1, // movq xmm0, rcx
    0x66, 0x0f, 0x6c, 0xc0, // punpcklqdq xmm0, xmm0
    0x48, 0x83, 0xc9, 0xff, // or rcx, -0x1
    0x48, 0x89, 0xca, // mov rdx, rcx
    0x49, 0x89, 0xc8, // mov r8, rcx
    0x49, 0x89, 0xc9, // mov r9, rcx
    0x49, 0x89, 0xca, // mov r10, rcx
    0x49, 0x89, 0xcb, // mov r11, rcx
    0x66, 0x0f, 0x76, 0xc9, // pcmpeqd xmm1, xmm1
    0x66, 0x0f, 0x76, 0xd2, // pcmpeqd xmm2, xmm2
    0x66, 0x0f, 0x76, 0xdb, // pcmpeqd xmm3, xmm3
    0x66, 0x0f, 0x76, 0xe4, // pcmpeqd xmm4, xmm4
    0x66, 0x0f, 0x76, 0xed, // pcmpeqd xmm5, xmm5
    0xc3, // ret
    // store:
    0x89, 0xf7, // mov edi, esi
    0xc1, 0xe7, 0x08, // shl edi, 0x8
    0x48, 0x01, 0xdf, // add rdi, rbx
    0x48, 0x89, 0x0f, // mov qword ptr [rdi], rcx
    0x48, 0x89, 0x57, 0x08, // mov qword ptr [rdi + 0x8], rdx
    0x4c, 0x89, 0x47, 0x10, // mov qword ptr [rdi + 0x10], r8
    0x4c, 0x89, 0x4f, 0x18, // mov qword ptr [rdi + 0x18], r9
    0x4c, 0x89, 0x57, 0x20, // mov qword ptr [rdi + 0x20], r10
    0x0f, 0x11, 0x47, 0x30, // movups xmmword ptr [rdi + 0x30], xmm0
    0x0f, 0x11, 0x4f, 0x40, // movups xmmword ptr [rdi + 0x40], xmm1
    0x0f, 0x11, 0x57, 0x50, // movups xmmword ptr [rdi + 0x50], xmm2
    0x0f, 0x11, 0x5f, 0x60, // movups xmmword ptr [rdi + 0x60], xmm3
    0x4c, 0x8b, 0x5c, 0x24, 0x68, // mov r11, qword ptr [rsp + 0x68]
    0x4c, 0x89, 0x5f, 0x70, // mov qword ptr [rdi + 0x70], r11
    0x4c, 0x8b, 0x5c, 0x24, 0x70, // mov r11, qword ptr [rsp + 0x70]
    0x4c, 0x89, 0x5f, 0x78, // mov qword ptr [rdi + 0x78], r11
    0x4c, 0x8b, 0x5c, 0x24, 0x78, // mov r11, qword ptr [rsp + 0x78]
    0x4c, 0x89, 0x9f, 0x80, 0x00, 0x00, 0x00, // mov qword ptr [rdi + 0x80], r11
    0x4c, 0x8b, 0x9c, 0x24, 0x80, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0x80]
    0x4c, 0x89, 0x9f, 0x88, 0x00, 0x00, 0x00, // mov qword ptr [rdi + 0x88], r11
    0x4c, 0x8b, 0x9c, 0x24, 0x88, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0x88]
    0x4c, 0x89, 0x9f, 0x90, 0x00, 0x00, 0x00, // mov qword ptr [rdi + 0x90], r11
    0x4c, 0x8b, 0x9c, 0x24, 0x90, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0x90]
    0x4c, 0x89, 0x9f, 0x98, 0x00, 0x00, 0x00, // mov qword ptr [rdi + 0x98], r11
    0x4c, 0x8b, 0x9c, 0x24, 0x98, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0x98]
    0x4c, 0x89, 0x9f, 0xa0, 0x00, 0x00, 0x00, // mov qword ptr [rdi + 0xa0], r11
    0x4c, 0x8b, 0x9c, 0x24, 0xa0, 0x00, 0x00, 0x00, // mov r11, qword ptr [rsp + 0xa0]
    0x4c, 0x89, 0x9f, 0xa8, 0x00, 0x00, 0x00, // mov qword ptr [rdi + 0xa8], r11
    0x48, 0xff, 0x87, 0xb0, 0x00, 0x00, 0x00, // inc qword ptr [rdi + 0xb0]
    0xc3, // ret
    0xcc, // int3
];
