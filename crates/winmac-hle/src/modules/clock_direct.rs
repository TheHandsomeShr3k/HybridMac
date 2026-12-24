//! macOS port (`WINMAC_CLOCK_DIRECT=1`; off unless set): the title's
//! `QueryPerformanceCounter` from the time stamp counter, without Wine.
//!
//! Wine's function is a call into its Unix side. Measured under Rosetta it
//! takes 75 ns, and some 140 ns when made a few calls deep: Wine returns to
//! another place than it was called from, which costs Rosetta its prediction
//! of every return on the way out. The time stamp counter is the same clock:
//! Rosetta gives `rdtsc` as the hardware clock in nanoseconds,
//! `mach_continuous_time` counts that clock too, and Wine's count is the
//! latter divided by 100. Reading it here takes 9 ns.
//!
//! Whether the two are one clock is looked at once, when the switch is on: a
//! hundred times the host's count has to lie between two of ours. Where it
//! does not (an Intel Mac, another Wine), the title keeps the host's function.
//!
//! Only the title's import is bound here. Our own `Instant::now` goes to the
//! host as before; both count the same steps, so they can be compared.
#![allow(non_snake_case)]

use std::sync::OnceLock;

use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

use crate::{HleModule, hle_export};

/// Environment switch.
pub(crate) const SWITCH: &str = "WINMAC_CLOCK_DIRECT";

/// Steps of the time stamp counter (nanoseconds) in one of the host's count.
const STEP: u64 = 100;

type Counter = unsafe extern "system" fn(*mut i64) -> i32;

/// The host's count, read without the host.
#[cfg(target_arch = "x86_64")]
#[inline]
fn count() -> i64 {
    // SAFETY: rdtsc is on every x86-64 CPU.
    (unsafe { std::arch::x86_64::_rdtsc() } / STEP) as i64
}

// ARM64EC: the counter is asked by x86-64 code, so that this side has what the title has (`tools/macos/arm64ec/helpers.s`).
#[cfg(target_arch = "arm64ec")]
fn count() -> i64 {
    unsafe extern "C" {
        fn winmac_x64_rdtsc() -> u64;
    }
    // SAFETY: as above; the function takes nothing.
    (unsafe { winmac_x64_rdtsc() } / STEP) as i64
}

/// Whether each of a hundred counts of `host` lies between two of ours.
fn same_clock(host: impl Fn() -> i64) -> bool {
    (0..100).all(|_| {
        let before = count();
        let theirs = host();
        let after = count();
        before <= theirs && theirs <= after
    })
}

/// The host's count.
fn host_count(host: Counter) -> i64 {
    let mut count = 0;
    // SAFETY: a valid out pointer.
    unsafe { host(&mut count) };
    count
}

fn host() -> Option<Counter> {
    // SAFETY: NUL-terminated names; kernel32 is loaded in every process, and
    // this is the type of its function.
    unsafe {
        let module = GetModuleHandleA(c"kernel32.dll".as_ptr().cast());
        let address = GetProcAddress(module, c"QueryPerformanceCounter".as_ptr().cast())?;
        Some(std::mem::transmute::<*const (), Counter>(
            address as *const (),
        ))
    }
}

/// Asked for, and the two clocks are one.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        if std::env::var_os(SWITCH).is_none_or(|v| v == "0") {
            return false;
        }
        let same = host().is_some_and(|host| same_clock(|| host_count(host)));
        tracing::info!(
            same,
            "{SWITCH}: the title's clock from the time stamp counter"
        );
        same
    })
}

#[cfg(target_arch = "x86_64")]
extern "system" fn QueryPerformanceCounter(out: *mut i64) -> i32 {
    // SAFETY: the title's call: a place for the count.
    unsafe { out.write_unaligned(count()) };
    1
}

// ARM64EC: the title's function stays x86-64 code, the two above compiled for it (`tools/macos/arm64ec/stubs.py`): going
// over into ARM64EC code and back takes longer than all it does.
#[cfg(target_arch = "arm64ec")]
unsafe extern "system" {
    #[link_name = "winmac_x64_QueryPerformanceCounter"]
    safe fn QueryPerformanceCounter(out: *mut i64) -> i32;
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "clock_direct",
        dlls: &[
            "kernel32.dll",
            "kernelbase.dll",
            "api-ms-win-core-profile-*",
        ],
        exports: vec![hle_export!(QueryPerformanceCounter)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lies_between_two_counts_of_the_host() {
        let host = host().expect("kernel32 has it");
        if !same_clock(|| host_count(host)) {
            // Not Wine under Rosetta: the switch leaves the host's function.
            return;
        }
        // ARM64EC: by its address, as the title calls it (`fmodf_direct::same` says why).
        #[cfg(target_arch = "arm64ec")]
        let QueryPerformanceCounter: extern "system" fn(*mut i64) -> i32 = std::hint::black_box(QueryPerformanceCounter);
        let mut last = 0;
        for _ in 0..200_000 {
            let before = host_count(host);
            let mut ours = 0;
            assert_eq!(QueryPerformanceCounter(&mut ours), 1);
            let after = host_count(host);
            assert!(before <= ours && ours <= after, "{before} {ours} {after}");
            assert!(ours >= last);
            last = ours;
        }
    }

    #[test]
    fn another_clock_is_refused() {
        assert!(!same_clock(|| 0));
        assert!(!same_clock(|| count() + 10_000));
        assert!(!same_clock(|| count() / 2));
        assert!(same_clock(count));
    }

    #[test]
    fn answers_for_every_name_of_the_dll() {
        let module = module();
        for dll in [
            "KERNEL32.dll",
            "kernelbase.dll",
            "api-ms-win-core-profile-l1-1-0.dll",
        ] {
            assert!(module.serves(dll));
        }
        assert!(!module.serves("api-ms-win-core-processthreads-l1-1-0.dll"));
    }
}
