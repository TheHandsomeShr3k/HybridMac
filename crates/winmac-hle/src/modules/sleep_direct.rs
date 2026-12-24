//! macOS port (`WINMAC_SLEEP_DIRECT`; off in the code, `1`, `audio` or `takt` turns it on):
//! the title's `Sleep` without Wine's pre-sleep `sched_yield` (20535cc).
//!
//! Wine's `NtDelayExecution` calls `sched_yield` before every sleep, and for
//! `Sleep(0)` does nothing else. On macOS a yield with every core busy
//! depresses the thread's priority for up to a scheduler quantum (10 ms),
//! real-time threads included. With this switch, timed sleeps wait with a time
//! limit on an event nobody sets (no yield on the way), and `Sleep(0)` on an
//! audio thread returns via `spin_loop` while non-audio `Sleep(0)` stays on
//! host `Sleep(0)` so spin-waiters never peg a core.
//!
//! The thread that paces the title's mixer sleeps two milliseconds at a time
//! and never calls us otherwise, so `audio` does not know it. `takt` picks
//! the threads the title itself runs at `THREAD_PRIORITY_TIME_CRITICAL`, and
//! leaves every other thread's `Sleep` to the host.
#![allow(non_snake_case)]
#![cfg_attr(not(windows), allow(dead_code))]

use std::cell::Cell;
use std::sync::OnceLock;

#[cfg(windows)]
use super::audio_watch;
#[cfg(windows)]
use crate::{HleModule, hle_export};

/// Environment switch (`0`/`off`, `takt`, `audio`, `1`/`all`).
pub(crate) const SWITCH: &str = "WINMAC_SLEEP_DIRECT";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Mode {
    Off,
    /// The title's time-critical threads.
    Critical,
    /// The threads that call our audio modules.
    Audio,
    All,
}

pub(crate) fn parse(value: Option<&str>) -> Mode {
    match value.map(str::trim) {
        Some("takt") => Mode::Critical,
        Some("audio") => Mode::Audio,
        Some("1") | Some("all") => Mode::All,
        _ => Mode::Off,
    }
}

pub(crate) fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = parse(std::env::var(SWITCH).ok().as_deref());
        if mode != Mode::Off {
            tracing::info!(?mode, "{SWITCH}: the title's Sleep waits without Wine's yield");
        }
        mode
    })
}

pub(crate) fn on() -> bool {
    mode() != Mode::Off
}

thread_local! {
    static AUDIO: Cell<bool> = const { Cell::new(false) };
}

/// Marks the calling thread as an audio mixer/decoder/output thread.
pub(crate) fn mark_audio_thread() {
    AUDIO.with(|a| a.set(true));
}

/// Whether a thread's `n`th sleep asks for its priority: the 1st, 2nd, 4th
/// and so on, then every 1024th. Asking is a call to Wine's server, and the
/// title may raise a thread after its first sleeps.
fn asks(n: u32) -> bool {
    n.is_multiple_of(1024) || (n < 1024 && n.is_power_of_two())
}

/// Whether the title runs the calling thread as time critical.
#[cfg(windows)]
fn critical() -> bool {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
    };
    thread_local! {
        static KNOWN: Cell<(u32, bool)> = const { Cell::new((0, false)) };
    }
    KNOWN.with(|known| {
        let (n, was) = known.get();
        let n = n.wrapping_add(1);
        let is = if asks(n) {
            // SAFETY: the calling thread's own priority.
            unsafe { GetThreadPriority(GetCurrentThread()) == THREAD_PRIORITY_TIME_CRITICAL }
        } else {
            was
        };
        known.set((n, is));
        is
    })
}

/// What a `Sleep(ms)` on this thread does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Action {
    Host,
    Return,
    Wait,
}

/// `audio`: the thread is one the mode is for (with `All`: one that calls our
/// audio modules).
pub(crate) fn action(mode: Mode, audio: bool, ms: u32) -> Action {
    match (mode, audio, ms) {
        (Mode::Off, ..) | (Mode::Audio | Mode::Critical, false, _) | (Mode::All, false, 0) => Action::Host,
        // INFINITE: a thread parking itself indefinitely.
        (_, _, u32::MAX) => Action::Host,
        (_, true, 0) => Action::Return,
        _ => Action::Wait,
    }
}

/// `Sleep(ms)` for the title: host `Sleep`, direct return, or yield-free timed wait.
#[cfg(windows)]
pub(crate) fn sleep(ms: u32) {
    use windows_sys::Win32::System::Threading::{CreateEventW, Sleep, WaitForSingleObject};
    let mode = mode();
    let critical = (mode == Mode::Critical || audio_watch::on()) && critical();
    let start = if critical && ms != u32::MAX { audio_watch::stamp() } else { 0 };
    let picked = if mode == Mode::Critical { critical } else { AUDIO.with(Cell::get) };
    match action(mode, picked, ms) {
        // SAFETY: the title's call, passed on.
        Action::Host => unsafe { Sleep(ms) },
        Action::Return => std::hint::spin_loop(),
        Action::Wait => {
            static NEVER: OnceLock<usize> = OnceLock::new();
            // SAFETY: an unnamed manual-reset event that nothing sets, kept for process lifetime.
            let event = *NEVER.get_or_init(|| unsafe {
                CreateEventW(std::ptr::null(), 1, 0, std::ptr::null())
            } as usize);
            if event == 0 {
                // SAFETY: fallback to host Sleep if CreateEventW failed.
                unsafe { Sleep(ms) }
            } else {
                // SAFETY: timed wait on our own live never-signaled event handle.
                unsafe { WaitForSingleObject(event as _, ms) };
            }
        }
    }
    if start != 0 {
        audio_watch::slept(ms, audio_watch::now().saturating_sub(start));
    }
}

#[cfg(windows)]
extern "system" fn Sleep(ms: u32) {
    sleep(ms);
}

#[cfg(windows)]
pub(crate) fn module() -> HleModule {
    HleModule {
        name: "sleep_direct",
        dlls: &["kernel32.dll", "kernelbase.dll", "api-ms-win-core-synch-*"],
        exports: vec![hle_export!(Sleep)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_values() {
        assert_eq!(parse(None), Mode::Off);
        assert_eq!(parse(Some("0")), Mode::Off);
        assert_eq!(parse(Some("takt")), Mode::Critical);
        assert_eq!(parse(Some("audio")), Mode::Audio);
        assert_eq!(parse(Some("1")), Mode::All);
        assert_eq!(parse(Some("all")), Mode::All);
    }

    #[test]
    fn only_asked_for_sleeps_change() {
        for ms in [0, 1, 2, 10, u32::MAX] {
            assert_eq!(action(Mode::Off, true, ms), Action::Host);
            assert_eq!(action(Mode::Audio, false, ms), Action::Host);
            assert_eq!(action(Mode::Critical, false, ms), Action::Host);
        }
        assert_eq!(action(Mode::Critical, true, 0), Action::Return);
        assert_eq!(action(Mode::Critical, true, 2), Action::Wait);
        assert_eq!(action(Mode::Critical, true, u32::MAX), Action::Host);
        assert_eq!(action(Mode::Audio, true, 0), Action::Return);
        assert_eq!(action(Mode::Audio, true, 2), Action::Wait);
        assert_eq!(action(Mode::All, false, 2), Action::Wait);
        // Non-audio threads spin on Sleep(0) and must keep host yield semantics.
        assert_eq!(action(Mode::All, false, 0), Action::Host);
        assert_eq!(action(Mode::All, true, u32::MAX), Action::Host);
    }

    #[test]
    fn a_priority_is_asked_for_often_at_first() {
        let asked: Vec<u32> = (1..=4096).filter(|&n| asks(n)).collect();
        assert_eq!(asked, [1, 2, 4, 8, 16, 32, 64, 128, 256, 512, 1024, 2048, 3072, 4096]);
    }

    /// A thread raised after it started sleeping is found, and one that is
    /// not raised never is.
    #[cfg(windows)]
    #[test]
    fn a_time_critical_thread_is_found() {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
        };
        std::thread::spawn(|| {
            assert!((0..100).all(|_| !critical()));
            // SAFETY: the calling thread's own priority.
            assert!(unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) } != 0);
            assert!((0..100).any(|_| critical()));
            assert!(critical());
        })
        .join()
        .unwrap();
    }
}
