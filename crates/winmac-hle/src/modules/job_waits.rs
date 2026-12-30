//! mac: the title's job threads, met on their way into a wait
//! (`WINMAC_THREAD_CLASS` with `job=`, `winmac_gpu::thread_class`; not bound
//! without it).
//!
//! Only the thread itself can be told apart cheaply and set safely, and the
//! job threads call almost nothing of ours, but they wait hundreds of times
//! a frame. So the waits' imports are bound here: each call looks at its
//! thread now and then and is passed on as it is. So is the title's
//! `SetThreadPriority`, which it calls again on threads that already work,
//! but for a priority at which macOS starves a thread (`at_least`).
#![allow(non_snake_case)]

use core::ffi::c_void;

use windows_sys::Win32::System::Threading as host;
use winmac_gpu::thread_class::{Group, at_least, enter, names, titles_call};

use crate::{HleModule, hle_export};

#[link(name = "kernel32")]
unsafe extern "system" {
    /// `windows-sys` has it only with the kernel's structures.
    #[link_name = "SleepConditionVariableCS"]
    fn host_sleep_in_section(variable: *mut c_void, section: *mut c_void, ms: u32) -> i32;
}

/// Whether the waits are to be bound here.
pub(crate) fn on() -> bool {
    names(Group::Job)
}

extern "system" fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32 {
    enter(Group::Job);
    // SAFETY: the title's call, passed on.
    unsafe { host::WaitForSingleObject(handle, ms) }
}

extern "system" fn WaitForSingleObjectEx(handle: *mut c_void, ms: u32, alertable: i32) -> u32 {
    enter(Group::Job);
    // SAFETY: the title's call, passed on.
    unsafe { host::WaitForSingleObjectEx(handle, ms, alertable) }
}

extern "system" fn WaitForMultipleObjects(count: u32, handles: *const *mut c_void, all: i32, ms: u32) -> u32 {
    enter(Group::Job);
    // SAFETY: the title's call, passed on.
    unsafe { host::WaitForMultipleObjects(count, handles, all, ms) }
}

extern "system" fn SleepConditionVariableCS(variable: *mut c_void, section: *mut c_void, ms: u32) -> i32 {
    enter(Group::Job);
    // SAFETY: the title's call, passed on.
    unsafe { host_sleep_in_section(variable, section, ms) }
}

extern "system" fn SleepConditionVariableSRW(
    variable: *mut host::CONDITION_VARIABLE,
    lock: *mut host::SRWLOCK,
    ms: u32,
    flags: u32,
) -> i32 {
    enter(Group::Job);
    // SAFETY: the title's call, passed on.
    unsafe { host::SleepConditionVariableSRW(variable, lock, ms, flags) }
}

extern "system" fn SetThreadPriority(thread: *mut c_void, priority: i32) -> i32 {
    // SAFETY: the title's call, passed on.
    let set = unsafe { host::SetThreadPriority(thread, at_least(thread, priority)) };
    if set != 0 {
        titles_call(thread);
    }
    set
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "job_waits",
        dlls: &["kernel32.dll", "kernelbase.dll", "api-ms-win-core-synch-*", "api-ms-win-core-processthreads-*"],
        exports: vec![
            hle_export!(WaitForSingleObject),
            hle_export!(WaitForSingleObjectEx),
            hle_export!(WaitForMultipleObjects),
            hle_export!(SleepConditionVariableCS),
            hle_export!(SleepConditionVariableSRW),
            hle_export!(SetThreadPriority),
        ],
    }
}

#[cfg(test)]
mod tests {
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_TIMEOUT, GetLastError, WAIT_OBJECT_0, WAIT_TIMEOUT};

    use super::*;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn InitializeCriticalSection(section: *mut c_void);
        fn EnterCriticalSection(section: *mut c_void);
        fn LeaveCriticalSection(section: *mut c_void);
    }

    /// Without the switch and with it, each call answers as the host's does.
    #[test]
    fn the_waits_answer_as_the_hosts() {
        // SAFETY: plain calls on objects of this test's.
        unsafe {
            let (never, set) = (host::CreateEventW(null(), 1, 0, null()), host::CreateEventW(null(), 1, 1, null()));
            assert!(!never.is_null() && !set.is_null());
            assert_eq!(WaitForSingleObject(never, 1), WAIT_TIMEOUT);
            assert_eq!(WaitForSingleObject(set, 1), WAIT_OBJECT_0);
            assert_eq!(WaitForSingleObjectEx(never, 1, 1), WAIT_TIMEOUT);
            assert_eq!(WaitForSingleObjectEx(set, 1, 0), WAIT_OBJECT_0);
            let both = [never, set];
            assert_eq!(WaitForMultipleObjects(2, both.as_ptr(), 0, 1), WAIT_OBJECT_0 + 1);
            assert_eq!(WaitForMultipleObjects(2, both.as_ptr(), 1, 1), WAIT_TIMEOUT);
            assert_eq!(WaitForSingleObject(null_mut(), 1), u32::MAX, "no object");

            let mut variable = host::CONDITION_VARIABLE::default();
            let mut lock = host::SRWLOCK::default();
            host::AcquireSRWLockExclusive(&mut lock);
            assert_eq!(SleepConditionVariableSRW(&mut variable, &mut lock, 1, 0), 0);
            assert_eq!(GetLastError(), ERROR_TIMEOUT);
            host::ReleaseSRWLockExclusive(&mut lock);
            // A CRITICAL_SECTION is 40 bytes.
            let mut section = [0u64; 5];
            let section = section.as_mut_ptr().cast::<c_void>();
            InitializeCriticalSection(section);
            EnterCriticalSection(section);
            assert_eq!(SleepConditionVariableCS((&raw mut variable).cast(), section, 1), 0);
            assert_eq!(GetLastError(), ERROR_TIMEOUT);
            LeaveCriticalSection(section);
            CloseHandle(never);
            CloseHandle(set);
        }
    }

    #[test]
    fn a_priority_is_set_as_the_host_sets_it_down_to_the_floor() {
        std::thread::spawn(|| {
            // SAFETY: plain calls on the calling thread; the last handle is none.
            unsafe {
                let this = host::GetCurrentThread();
                for priority in [1, 2, 0, -1, 15] {
                    assert_ne!(SetThreadPriority(this, priority), 0);
                    assert_eq!(host::GetThreadPriority(this), priority);
                }
                for low in [-2, -15] {
                    assert_ne!(SetThreadPriority(this, low), 0);
                    assert_eq!(host::GetThreadPriority(this), -1, "macOS would starve it");
                }
                assert_eq!(SetThreadPriority(null_mut(), 0), 0);
            }
        })
        .join()
        .unwrap();
    }

    #[test]
    fn the_module_binds_the_waits_and_the_priority() {
        let module = module();
        assert_eq!(module.exports.len(), 6);
        assert!(!on(), "off without the switch");
    }
}
