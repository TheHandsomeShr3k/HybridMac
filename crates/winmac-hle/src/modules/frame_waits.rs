//! macOS port, diagnostics (`WINMAC_FRAME_WAITS=1`; off unless set): where
//! The title's threads stand still, by the place in the title that called.
//!
//! Counts the title's `Sleep` calls by their return address: the title polls with
//! `Sleep` where its render thread ends a frame (a spin on the GPU fence of
//! the frame before) and where one of its pools has run out, and only the
//! place tells those apart. Here the same is done for the title's other
//! waits too (`WaitForSingleObject`, `WaitForSingleObjectEx`,
//! `WaitForMultipleObjects`, `SleepConditionVariableCS`), which are how its
//! threads wait for each other: a sampled profile of a slow stretch showed
//! no thread and not the GPU at its limit, every thread waiting for more
//! than half of each frame, and not for what.
//!
//! With the switch the five imports are bound here instead of to the host;
//! each call is passed on as it is and timed. Every five seconds a line
//! names the places that stood longest: calls, milliseconds a second (of
//! all threads together), the longest call, and how many threads called.
//! Places are offsets in the title's image; nothing of the title is kept.
#![allow(non_snake_case)]

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::{HleModule, hle_export, runtime};

/// The switch.
pub(crate) const SWITCH: &str = "WINMAC_FRAME_WAITS";
/// Dedicated opt-in switch (default 0): hooks contended CriticalSection/SRW locks with a `Try*` fast path.
/// Intentionally NOT enabled by `WINMAC_FRAME_WAITS=1`.
pub(crate) const LOCKS_SWITCH: &str = "WINMAC_FRAME_WAITS_LOCKS";
/// Opt-in switch (default 0): splits `Sleep` into `0 ms`, `1 ms`, `>1 ms`, and `INF` buckets.
pub(crate) const SLEEP_BUCKETS_SWITCH: &str = "WINMAC_FRAME_WAITS_SLEEP_BUCKETS";

/// Whether the title's waits are counted.
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os(SWITCH).is_some_and(|v| v != "0"))
}

/// Whether contended CriticalSection/SRW lock waits are counted (`WINMAC_FRAME_WAITS_LOCKS=1`, default 0).
pub(crate) fn locks_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os(LOCKS_SWITCH).is_some_and(|v| v != "0"))
}

/// Whether `Sleep` is split into `0 / 1 / >1 / INF` buckets (`WINMAC_FRAME_WAITS_SLEEP_BUCKETS=1`, default 0).
pub(crate) fn sleep_buckets_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os(SLEEP_BUCKETS_SWITCH).is_some_and(|v| v != "0"))
}

pub(crate) fn any_on() -> bool {
    on() || locks_on() || sleep_buckets_on()
}

pub(crate) fn hooks_sleep() -> bool {
    on() || sleep_buckets_on()
}

/// The calls counted, by their number in a place's key.
const NAMES: [&str; 13] = [
    "Sleep",
    "WaitForSingleObject",
    "WaitForSingleObjectEx",
    "WaitForMultipleObjects",
    "SleepConditionVariableCS",
    "Sleep(0)",
    "Sleep(1)",
    "Sleep(>1)",
    "Sleep(INF)",
    "EnterCriticalSection[cont]",
    "AcquireSRWLockExcl[cont]",
    "AcquireSRWLockShrd[cont]",
    "SleepConditionVariableSRW",
];

/// Places counted apart; the rest share one.
const PLACES: usize = 256;

/// Partitions `Sleep(ms)` into `0 => 0ms`, `1 => 1ms`, `2 => >1ms`, `3 => INFINITE`.
pub(crate) fn sleep_bucket(ms: u32) -> usize {
    match ms {
        0 => 0,
        1 => 1,
        u32::MAX => 3,
        _ => 2,
    }
}

/// Per-bucket 5s counters `[calls, nanos, longest]` for `Sleep(0/1/>1/INF)`.
static SLEEP_BUCKET_STATS: [[AtomicU64; 3]; 4] = [const { [const { AtomicU64::new(0) }; 3] }; 4];

struct Place {
    /// The call's number in the top byte, the return address's offset in the
    /// title's image below it, plus one (0: free).
    key: AtomicUsize,
    calls: AtomicU64,
    nanos: AtomicU64,
    longest: AtomicU64,
    /// A bit a thread, by its id's low six bits: how many threads called.
    threads: AtomicU64,
}

static COUNTED: [Place; PLACES + 1] = [const {
    Place { key: AtomicUsize::new(0), calls: AtomicU64::new(0), nanos: AtomicU64::new(0), longest: AtomicU64::new(0), threads: AtomicU64::new(0) }
}; PLACES + 1];

fn place(key: usize) -> &'static Place {
    for place in &COUNTED[..PLACES] {
        let at = match place.key.load(Relaxed) {
            0 => place.key.compare_exchange(0, key, Relaxed, Relaxed).err().unwrap_or(key),
            at => at,
        };
        if at == key {
            return place;
        }
    }
    &COUNTED[PLACES]
}

/// Call `call` (its number in [`NAMES`]) made from `caller` took `wait`; returns `(result, nanos)`.
fn counted_timed<R>(call: usize, caller: usize, wait: impl FnOnce() -> R) -> (R, u64) {
    // An address outside the image is a caller above the title, and reads as one.
    let offset = runtime::main_image().and_then(|base| caller.checked_sub(base)).filter(|&o| o < 1 << 40).unwrap_or(0);
    let place = place((call << 56 | offset) + 1);
    let began = Instant::now();
    let result = wait();
    let nanos = began.elapsed().as_nanos() as u64;
    super::audio_watch::waited(matches!(call, 9..=11), nanos);
    place.calls.fetch_add(1, Relaxed);
    place.nanos.fetch_add(nanos, Relaxed);
    place.longest.fetch_max(nanos, Relaxed);
    // SAFETY: no arguments.
    let thread = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    place.threads.fetch_or(1 << ((thread >> 2) & 63), Relaxed);
    (result, nanos)
}

/// Call `call` (its number in [`NAMES`]) made from `caller` took `wait`.
fn counted<R>(call: usize, caller: usize, wait: impl FnOnce() -> R) -> R {
    counted_timed(call, caller, wait).0
}

/// The line for the last `seconds`, longest standing first.
fn report(seconds: f64) {
    if sleep_buckets_on() {
        let b: [[u64; 3]; 4] = std::array::from_fn(|i| [
            SLEEP_BUCKET_STATS[i][0].swap(0, Relaxed),
            SLEEP_BUCKET_STATS[i][1].swap(0, Relaxed),
            SLEEP_BUCKET_STATS[i][2].swap(0, Relaxed),
        ]);
        if b.iter().any(|s| s[0] > 0) {
            tracing::info!(
                "title sleep buckets, last {seconds:.0} s ({SLEEP_BUCKETS_SWITCH}): \
                 0ms={:.0} calls/s ({:.1} ms/s, max {:.1} ms); \
                 1ms={:.0} calls/s ({:.1} ms/s, max {:.1} ms); \
                 >1ms={:.0} calls/s ({:.1} ms/s, max {:.1} ms); \
                 inf={:.0} calls/s ({:.1} ms/s, max {:.1} ms)",
                b[0][0] as f64 / seconds, b[0][1] as f64 / 1e6 / seconds, b[0][2] as f64 / 1e6,
                b[1][0] as f64 / seconds, b[1][1] as f64 / 1e6 / seconds, b[1][2] as f64 / 1e6,
                b[2][0] as f64 / seconds, b[2][1] as f64 / 1e6 / seconds, b[2][2] as f64 / 1e6,
                b[3][0] as f64 / seconds, b[3][1] as f64 / 1e6 / seconds, b[3][2] as f64 / 1e6,
            );
        }
    }
    let mut places: Vec<(usize, u64, u64, u64, u32)> = COUNTED
        .iter()
        .filter_map(|p| {
            let calls = p.calls.swap(0, Relaxed);
            let (nanos, longest, threads) = (p.nanos.swap(0, Relaxed), p.longest.swap(0, Relaxed), p.threads.swap(0, Relaxed));
            (calls > 0).then(|| (p.key.load(Relaxed), calls, nanos, longest, threads.count_ones()))
        })
        .collect();
    if places.is_empty() {
        return;
    }
    places.sort_by_key(|p| std::cmp::Reverse(p.2));
    let text: Vec<String> = places
        .iter()
        .take(18)
        .map(|&(key, calls, nanos, longest, threads)| {
            let (call, offset) = (key.wrapping_sub(1) >> 56, key.wrapping_sub(1) & ((1 << 56) - 1));
            let name = NAMES.get(call).copied().unwrap_or("?");
            let at = if key == 0 { "further places".to_owned() } else if offset == 0 { format!("{name} outside the title") } else { format!("{name} +{offset:#x}") };
            format!(
                "{at}: {:.0} calls/s, {:.1} ms/s, longest {:.1} ms, {threads} threads",
                calls as f64 / seconds,
                nanos as f64 / 1e6 / seconds,
                longest as f64 / 1e6
            )
        })
        .collect();
    tracing::info!("title waits, last {seconds:.0} s ({SWITCH}): {}", text.join("; "));
}

// ARM64EC: the same nine functions, assembled as x86-64 COFF (tools/macos/arm64ec/frame_waits.s).
#[cfg(target_arch = "arm64ec")]
unsafe extern "system" {
    #[link_name = "winmac_x64_Sleep"]
    fn Sleep(_ms: u32);
    #[link_name = "winmac_x64_WaitForSingleObject"]
    fn WaitForSingleObject(_handle: isize, _ms: u32) -> u32;
    #[link_name = "winmac_x64_WaitForSingleObjectEx"]
    fn WaitForSingleObjectEx(_handle: isize, _ms: u32, _alertable: i32) -> u32;
    #[link_name = "winmac_x64_WaitForMultipleObjects"]
    fn WaitForMultipleObjects(_count: u32, _handles: *const isize, _all: i32, _ms: u32) -> u32;
    #[link_name = "winmac_x64_SleepConditionVariableCS"]
    fn SleepConditionVariableCS(_variable: *mut core::ffi::c_void, _section: *mut core::ffi::c_void, _ms: u32) -> i32;
    #[link_name = "winmac_x64_EnterCriticalSection"]
    fn EnterCriticalSection(_cs: *mut core::ffi::c_void);
    #[link_name = "winmac_x64_AcquireSRWLockExclusive"]
    fn AcquireSRWLockExclusive(_srw: *mut core::ffi::c_void);
    #[link_name = "winmac_x64_AcquireSRWLockShared"]
    fn AcquireSRWLockShared(_srw: *mut core::ffi::c_void);
    #[link_name = "winmac_x64_SleepConditionVariableSRW"]
    fn SleepConditionVariableSRW(_cv: *mut core::ffi::c_void, _srw: *mut core::ffi::c_void, _ms: u32, _flags: u32) -> i32;
}

/// `Sleep(ms)`: the return address is the place, and it is on the stack only
/// here, before any frame of ours.
#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
extern "system" fn Sleep(_ms: u32) {
    core::arch::naked_asm!("mov rdx, [rsp]", "jmp {from}", from = sym sleep_from)
}

#[cfg_attr(target_arch = "arm64ec", unsafe(export_name = "winmac_x64_sleep_from"))]
extern "system" fn sleep_from(ms: u32, caller: usize) {
    // The title's call, passed on (through `WINMAC_SLEEP_DIRECT` where that is on).
    if sleep_buckets_on() {
        let b = sleep_bucket(ms);
        let (_, nanos) = counted_timed(5 + b, caller, || super::sleep_direct::sleep(ms));
        SLEEP_BUCKET_STATS[b][0].fetch_add(1, Relaxed);
        SLEEP_BUCKET_STATS[b][1].fetch_add(nanos, Relaxed);
        SLEEP_BUCKET_STATS[b][2].fetch_max(nanos, Relaxed);
    } else {
        counted(0, caller, || super::sleep_direct::sleep(ms));
    }
}

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
extern "system" fn WaitForSingleObject(_handle: isize, _ms: u32) -> u32 {
    core::arch::naked_asm!("mov r8, [rsp]", "jmp {from}", from = sym wait_one_from)
}

#[cfg_attr(target_arch = "arm64ec", unsafe(export_name = "winmac_x64_wait_one_from"))]
extern "system" fn wait_one_from(handle: isize, ms: u32, caller: usize) -> u32 {
    // SAFETY: the title's call, passed on.
    counted(1, caller, || unsafe { windows_sys::Win32::System::Threading::WaitForSingleObject(handle as _, ms) })
}

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
extern "system" fn WaitForSingleObjectEx(_handle: isize, _ms: u32, _alertable: i32) -> u32 {
    core::arch::naked_asm!("mov r9, [rsp]", "jmp {from}", from = sym wait_one_ex_from)
}

#[cfg_attr(target_arch = "arm64ec", unsafe(export_name = "winmac_x64_wait_one_ex_from"))]
extern "system" fn wait_one_ex_from(handle: isize, ms: u32, alertable: i32, caller: usize) -> u32 {
    // SAFETY: the title's call, passed on.
    counted(2, caller, || unsafe { windows_sys::Win32::System::Threading::WaitForSingleObjectEx(handle as _, ms, alertable) })
}

/// Four arguments in registers: the place goes on the stack as a fifth, in a
/// frame of this function's own (no unwind data: a stack walk from inside the
/// wait ends here).
#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
extern "system" fn WaitForMultipleObjects(_count: u32, _handles: *const isize, _all: i32, _ms: u32) -> u32 {
    core::arch::naked_asm!(
        "sub rsp, 0x38",
        "mov rax, [rsp + 0x38]",
        "mov [rsp + 0x20], rax",
        "call {from}",
        "add rsp, 0x38",
        "ret",
        from = sym wait_many_from
    )
}

#[cfg_attr(target_arch = "arm64ec", unsafe(export_name = "winmac_x64_wait_many_from"))]
extern "system" fn wait_many_from(count: u32, handles: *const isize, all: i32, ms: u32, caller: usize) -> u32 {
    // SAFETY: the title's call, passed on.
    counted(3, caller, || unsafe { windows_sys::Win32::System::Threading::WaitForMultipleObjects(count, handles.cast(), all, ms) })
}

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
extern "system" fn SleepConditionVariableCS(_variable: *mut core::ffi::c_void, _section: *mut core::ffi::c_void, _ms: u32) -> i32 {
    core::arch::naked_asm!("mov r9, [rsp]", "jmp {from}", from = sym sleep_condition_from)
}

#[cfg_attr(target_arch = "arm64ec", unsafe(export_name = "winmac_x64_sleep_condition_from"))]
extern "system" fn sleep_condition_from(variable: *mut core::ffi::c_void, section: *mut core::ffi::c_void, ms: u32, caller: usize) -> i32 {
    // SAFETY: the title's call, passed on.
    counted(4, caller, || unsafe { windows_sys::Win32::System::Threading::SleepConditionVariableCS(variable.cast(), section.cast(), ms) })
}

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
extern "system" fn EnterCriticalSection(_cs: *mut core::ffi::c_void) {
    core::arch::naked_asm!("mov rdx, [rsp]", "jmp {from}", from = sym enter_cs_from)
}

#[cfg_attr(target_arch = "arm64ec", unsafe(export_name = "winmac_x64_enter_cs_from"))]
extern "system" fn enter_cs_from(cs: *mut core::ffi::c_void, caller: usize) {
    // SAFETY: valid title CRITICAL_SECTION; TryEnterCriticalSection handles recursive same-thread acquisition.
    if unsafe { windows_sys::Win32::System::Threading::TryEnterCriticalSection(cs.cast()) } != 0 {
        return;
    }
    counted(9, caller, || unsafe { windows_sys::Win32::System::Threading::EnterCriticalSection(cs.cast()) });
}

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
extern "system" fn AcquireSRWLockExclusive(_srw: *mut core::ffi::c_void) {
    core::arch::naked_asm!("mov rdx, [rsp]", "jmp {from}", from = sym acquire_srw_excl_from)
}

#[cfg_attr(target_arch = "arm64ec", unsafe(export_name = "winmac_x64_acquire_srw_excl_from"))]
extern "system" fn acquire_srw_excl_from(srw: *mut core::ffi::c_void, caller: usize) {
    // SAFETY: valid title SRWLOCK; TryAcquireSRWLockExclusive avoids touching globals/clocks when uncontended.
    if unsafe { windows_sys::Win32::System::Threading::TryAcquireSRWLockExclusive(srw.cast()) } {
        return;
    }
    counted(10, caller, || unsafe { windows_sys::Win32::System::Threading::AcquireSRWLockExclusive(srw.cast()) });
}

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
extern "system" fn AcquireSRWLockShared(_srw: *mut core::ffi::c_void) {
    core::arch::naked_asm!("mov rdx, [rsp]", "jmp {from}", from = sym acquire_srw_shrd_from)
}

#[cfg_attr(target_arch = "arm64ec", unsafe(export_name = "winmac_x64_acquire_srw_shrd_from"))]
extern "system" fn acquire_srw_shrd_from(srw: *mut core::ffi::c_void, caller: usize) {
    // SAFETY: valid title SRWLOCK; TryAcquireSRWLockShared avoids touching globals/clocks when uncontended.
    if unsafe { windows_sys::Win32::System::Threading::TryAcquireSRWLockShared(srw.cast()) } {
        return;
    }
    counted(11, caller, || unsafe { windows_sys::Win32::System::Threading::AcquireSRWLockShared(srw.cast()) });
}

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
extern "system" fn SleepConditionVariableSRW(
    _cv: *mut core::ffi::c_void,
    _srw: *mut core::ffi::c_void,
    _ms: u32,
    _flags: u32,
) -> i32 {
    core::arch::naked_asm!(
        "sub rsp, 0x38",
        "mov rax, [rsp + 0x38]",
        "mov [rsp + 0x20], rax",
        "call {from}",
        "add rsp, 0x38",
        "ret",
        from = sym sleep_cv_srw_from
    )
}

#[cfg_attr(target_arch = "arm64ec", unsafe(export_name = "winmac_x64_sleep_cv_srw_from"))]
extern "system" fn sleep_cv_srw_from(
    cv: *mut core::ffi::c_void,
    srw: *mut core::ffi::c_void,
    ms: u32,
    flags: u32,
    caller: usize,
) -> i32 {
    // SAFETY: the title's call, passed on.
    counted(12, caller, || unsafe {
        windows_sys::Win32::System::Threading::SleepConditionVariableSRW(cv.cast(), srw.cast(), ms, flags)
    })
}

pub(crate) fn module() -> HleModule {
    // The report's thread, for the life of the process.
    let _ = std::thread::Builder::new().name("winmac frame waits".into()).spawn(|| {
        let mut last = Instant::now();
        loop {
            std::thread::sleep(Duration::from_secs(5));
            let now = Instant::now();
            report(now.duration_since(last).as_secs_f64());
            last = now;
        }
    });
    let mut exports = Vec::new();
    if on() {
        exports.extend([
            hle_export!(Sleep),
            hle_export!(WaitForSingleObject),
            hle_export!(WaitForSingleObjectEx),
            hle_export!(WaitForMultipleObjects),
            hle_export!(SleepConditionVariableCS),
        ]);
    } else if sleep_buckets_on() {
        exports.push(hle_export!(Sleep));
    }
    if locks_on() {
        exports.extend([
            hle_export!(EnterCriticalSection),
            hle_export!(AcquireSRWLockExclusive),
            hle_export!(AcquireSRWLockShared),
            hle_export!(SleepConditionVariableSRW),
        ]);
    }
    HleModule {
        name: "frame_waits",
        dlls: &["kernel32.dll", "kernelbase.dll", "api-ms-win-core-synch-*"],
        exports,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_bucket_partitions_zero_one_gt1_and_infinite() {
        assert_eq!(sleep_bucket(0), 0);
        assert_eq!(sleep_bucket(1), 1);
        assert_eq!(sleep_bucket(2), 2);
        assert_eq!(sleep_bucket(16), 2);
        assert_eq!(sleep_bucket(u32::MAX - 1), 2);
        assert_eq!(sleep_bucket(u32::MAX), 3);
    }

    #[test]
    fn frame_waits_switches_default_off() {
        assert!(!on());
        assert!(!locks_on());
        assert!(!sleep_buckets_on());
        assert!(!any_on());
        assert!(!hooks_sleep());
    }
}
