//! The title's copies beside the marked view heap (`WINMAC_COPY_BESIDE`, off unless set; needs `WINMAC_COPY_FAST=1`).
//!
//! The title copies some 50,000 times a frame while driving, and hardly ever into the heap. For each of these
//! [`copied`](super::copied) saves five registers, calls the copy and finds by six choices that the two do not meet: some
//! fifty instructions beside the copy's own ten to twenty. Here two comparisons say so, and the copy follows.
//!
//! x86-64 only: the title calls it from x86-64 code.

use super::{MARKS, copy, tell_copy};
use std::sync::OnceLock;
#[cfg(not(target_arch = "x86_64"))]
use std::sync::atomic::Ordering::Acquire;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// What the title's `memcpy` and `memmove` are bound to: `ours` (marks after every copy), or one of these in front of it.
pub(super) fn bound(ours: usize) -> usize {
    match beside() {
        Beside::Off => ours,
        Beside::Use => copy_beside as *const () as usize,
        Beside::Check => copy_checked as *const () as usize,
    }
}

/// With `=check`, for the frame line: how many copies were the copy alone, and how many of those met the heap.
pub(super) fn checked() -> String {
    if beside() != Beside::Check {
        return String::new();
    }
    let [alone, met] = [0, 1].map(|i| CHECKED[i].load(Relaxed));
    format!("; WINMAC_COPY_BESIDE=check: {alone} copies were the copy alone since the start, {met} of them met the heap")
}

/// The switch.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Beside {
    Off,
    /// `=1`: the title's copies compare their target with the marked heap first and are the program's own copy alone where
    /// they write nothing of it ([`copy_beside`]).
    Use,
    /// `=check`: so too, and afterwards each is asked again as without the switch ([`copy_checked`]).
    Check,
}

/// The program's own copy is `WINMAC_COPY_FAST=1`'s: without it, off.
fn beside() -> Beside {
    static ON: OnceLock<Beside> = OnceLock::new();
    *ON.get_or_init(|| {
        let beside = beside_of(std::env::var("WINMAC_COPY_BESIDE").ok().as_deref(), crate::copy::on());
        if beside != Beside::Off {
            tracing::info!(?beside, "WINMAC_COPY_BESIDE: a copy of the title's that writes nothing of the marked view heap is the copy alone");
        }
        beside
    })
}

pub(super) fn beside_of(value: Option<&str>, own_copy: bool) -> Beside {
    match value {
        Some("1") if own_copy => Beside::Use,
        Some("check") if own_copy => Beside::Check,
        _ => Beside::Off,
    }
}

/// The code of [`copy_beside`]; a copy that meets the heap goes on to `$tell`.
#[cfg(target_arch = "x86_64")]
macro_rules! copy_beside_or {
    ($tell:path) => {
        core::arch::naked_asm!(
            ".p2align 6",
            "lea r10, [rip + {marks}]",
            "mov r11, qword ptr [r10 + 8]",
            "mov r9, rcx",
            "sub r9, qword ptr [r10]",
            // The target begins inside the heap.
            "cmp r9, r11",
            "jb 78f",
            // The heap begins inside the target.
            "neg r9",
            "cmp r9, r8",
            "jb 78f",
            include_str!("../../copy.s"),
            "78: jmp {tell}",
            marks = sym MARKS,
            tell = sym $tell,
        )
    };
}

/// Copies `[from..from+n)` to `to` with `memmove` overlap semantics if `[to..to+n)` does not meet the marked heap.
/// Loads `MARKS.len` (`Acquire`) before `MARKS.start` (`Relaxed`) so a heap published after its start is observed whole.
///
/// # Safety
/// As `memmove`.
#[cfg(not(target_arch = "x86_64"))]
#[inline]
unsafe fn copy_if_beside(to: *mut u8, from: *const u8, n: usize) -> Option<*mut u8> {
    let len = MARKS.len.load(Acquire);
    if len != 0 {
        let start = MARKS.start.load(Relaxed);
        let offset = (to as usize as u64).wrapping_sub(start);
        if offset < len || offset.wrapping_neg() < n as u64 {
            return None;
        }
    }
    // SAFETY: by the caller; `std::ptr::copy` preserves `memmove` overlap semantics.
    unsafe { std::ptr::copy(from, to, n) };
    Some(to)
}

/// The title's `memcpy` and `memmove` with `WINMAC_COPY_BESIDE=1`.
///
/// Two comparisons say whether the copy meets the heap; one that does goes to [`copy`], which marks. The heap's length is
/// read before its start, as it is written after it. A heap that gets marked while such a copy runs loses nothing: its
/// first sync looks at its written pages whole ([`ask_due`](super::ask_due)).
///
/// # Safety
/// As `memmove`.
#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
pub(super) unsafe extern "system-unwind" fn copy_beside(to: *mut u8, from: *const u8, n: usize) -> *mut u8 {
    copy_beside_or!(copy)
}

/// ARM64EC equivalent of [`copy_beside`]: checks heap overlap first and falls back to [`copy`] when the copy meets it.
///
/// # Safety
/// As `memmove`.
#[cfg(not(target_arch = "x86_64"))]
pub(super) unsafe extern "system-unwind" fn copy_beside(to: *mut u8, from: *const u8, n: usize) -> *mut u8 {
    // SAFETY: by the caller.
    unsafe { copy_if_beside(to, from, n).unwrap_or_else(|| copy(to, from, n)) }
}

/// With `WINMAC_COPY_BESIDE=check`: copies that were the copy alone, and those of them that met the heap after all.
pub(super) static CHECKED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

#[cfg(target_arch = "x86_64")]
unsafe extern "system-unwind" fn handed_on(_: *mut u8, _: *const u8, _: usize) -> *mut u8 {
    std::ptr::null_mut()
}

/// [`copy_beside`], but nothing is copied and null comes back where the copy meets the heap.
///
/// # Safety
/// As `memmove`.
#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
pub(super) unsafe extern "system-unwind" fn copy_beside_only(to: *mut u8, from: *const u8, n: usize) -> *mut u8 {
    copy_beside_or!(handed_on)
}

/// ARM64EC equivalent of [`copy_beside_only`]: copies when beside the heap, returns null when it meets the heap.
///
/// # Safety
/// As `memmove`.
#[cfg(not(target_arch = "x86_64"))]
pub(super) unsafe extern "system-unwind" fn copy_beside_only(to: *mut u8, from: *const u8, n: usize) -> *mut u8 {
    // SAFETY: by the caller.
    unsafe { copy_if_beside(to, from, n) }.unwrap_or(std::ptr::null_mut())
}

/// The title's `memcpy` and `memmove` with `WINMAC_COPY_BESIDE=check`: a copy that was the copy alone is asked once more
/// as [`copied`](super::copied) asks. One that met the heap is counted and marked (the heap may have been marked while it ran).
///
/// # Safety
/// As `memmove`.
pub(super) unsafe extern "system-unwind" fn copy_checked(to: *mut u8, from: *const u8, n: usize) -> *mut u8 {
    // SAFETY: by the caller.
    if unsafe { copy_beside_only(to, from, n) }.is_null() {
        // SAFETY: by the caller; nothing is copied yet.
        return unsafe { copy(to, from, n) };
    }
    CHECKED[0].fetch_add(1, Relaxed);
    // SAFETY: the copy is done.
    if unsafe { tell_copy(to, n) } {
        CHECKED[1].fetch_add(1, Relaxed);
    }
    to
}
