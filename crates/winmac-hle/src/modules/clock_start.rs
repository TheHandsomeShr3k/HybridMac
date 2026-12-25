// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
//! mac: the title's calendar starts at a given moment (`WINMAC_CLOCK_START=<seconds since 1970>`; nothing is bound
//! without it) and runs on from there at the host's pace.
//!
//! A title can look at how old a save is and go on from another place when that is weeks. A benchmark with one save
//! for everybody then measures something else from one day to the next. With a fixed start the save never gets older.
//!
//! Only dates are moved: what the functions below say, and the date of a save (`xgamesave`). The performance counter,
//! the tick count, waits, our own log and the times of files stay the host's. A due time by the calendar is one the
//! title worked out from its own clock, so it is turned back into the host's before the host waits for it.
//!
//! A program can also read the date from the page Windows shares with every process. That is not seen here, and it
//! would get the host's.
#![allow(non_snake_case)]
#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(windows)]
pub(crate) use imports::{host_due, module};
#[cfg(windows)]
pub use imports::line;

/// Environment switch.
pub(crate) const SWITCH: &str = "WINMAC_CLOCK_START";

/// Dates are counted as Windows does, in steps of 100 ns since 1601.
const SECOND: i64 = 10_000_000;
const IN_1970: i64 = 11_644_473_600 * SECOND;

/// The year 3000: the C runtime knows no later date.
const LAST: i64 = 32_503_680_000;

/// The start: one moment by both calendars.
#[derive(Clone, Copy, Debug)]
struct Clock {
    title: i64,
    host: i64,
}

impl Clock {
    /// The title's date when the host's is `host`.
    fn at(self, host: i64) -> i64 {
        host + (self.title - self.host)
    }

    /// The date the title sees on what was made at `host`. What it makes itself moves with its clock. What was there
    /// at the start keeps its date, or a save would get older from day to day after all, but is not from the future.
    fn made(self, host: i64) -> i64 {
        if host < self.host { host.min(self.title) } else { self.at(host) }
    }

    /// The host's date for one the title waits for. 0 (at once) and less (from now on) are no dates.
    fn due(self, title: i64) -> i64 {
        if title <= 0 { title } else { title.saturating_sub(self.title - self.host).max(0) }
    }
}

/// The start `value` names, in seconds since 1970.
fn start(value: &str) -> Option<i64> {
    value.trim().parse().ok().filter(|s| (1..=LAST).contains(s))
}

/// `None`: the title's calendar is the host's.
fn clock() -> Option<Clock> {
    static CLOCK: OnceLock<Option<Clock>> = OnceLock::new();
    *CLOCK.get_or_init(|| {
        let value = std::env::var_os(SWITCH)?.to_string_lossy().into_owned();
        if matches!(value.trim(), "" | "0") {
            return None;
        }
        let Some(start) = start(&value) else {
            tracing::warn!(value, "{SWITCH} ignored: not a number of seconds since 1970 (up to the year 3000)");
            return None;
        };
        Some(Clock { title: start * SECOND + IN_1970, host: steps(SystemTime::now()) })
    })
}

pub(crate) fn on() -> bool {
    clock().is_some()
}

fn steps(time: SystemTime) -> i64 {
    IN_1970 + time.duration_since(UNIX_EPOCH).map_or(0, |d| (d.as_nanos() / 100) as i64)
}

fn seconds(steps: i64) -> i64 {
    (steps - IN_1970).div_euclid(SECOND)
}

/// The title's date now.
fn now() -> i64 {
    let host = steps(SystemTime::now());
    clock().map_or(host, |c| c.at(host))
}

/// The date the title sees on something of ours that the host dates `time`, in seconds since 1970. Not later than its
/// now, also where this computer's clock was set back since.
pub(crate) fn title_date(time: SystemTime) -> i64 {
    let host = steps(time);
    seconds(clock().map_or(host, |c| c.made(host).min(now())))
}

#[cfg(windows)]
mod imports {
    use core::ffi::c_void;
    use std::ptr::null;

    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::Globalization;
    use windows_sys::Win32::System::Threading;
    use windows_sys::Win32::System::Time::{
        FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime, TIME_ZONE_INFORMATION,
    };

    use super::*;
    use crate::modules::files::host;
    use crate::{HleExport, HleModule, hle_export};

    /// What the start-up line says; `None`: the title's calendar is the host's.
    pub fn line() -> Option<String> {
        let clock = clock()?;
        let (title, host) = (text(utc(clock.title)), text(utc(clock.host)));
        Some(format!("starts at {title} UTC, the host's at {host} UTC ({SWITCH})"))
    }

    fn text(t: SYSTEMTIME) -> String {
        format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
    }

    fn filetime(steps: i64) -> FILETIME {
        FILETIME { dwLowDateTime: steps as u32, dwHighDateTime: (steps >> 32) as u32 }
    }

    fn steps_in(time: &FILETIME) -> i64 {
        i64::from(time.dwHighDateTime) << 32 | i64::from(time.dwLowDateTime)
    }

    fn utc(steps: i64) -> SYSTEMTIME {
        let mut out = SYSTEMTIME::default();
        // SAFETY: valid places.
        unsafe { FileTimeToSystemTime(&filetime(steps), &mut out) };
        out
    }

    /// `utc` on the wall clock of `zone` (null: the user's), with the summer time of that date and not of today.
    fn local(utc: &SYSTEMTIME, zone: *const TIME_ZONE_INFORMATION) -> SYSTEMTIME {
        let mut out = *utc;
        // SAFETY: valid places, and a zone or null.
        unsafe { SystemTimeToTzSpecificLocalTime(zone, utc, &mut out) };
        out
    }

    fn wall(steps: i64) -> SYSTEMTIME {
        local(&utc(steps), null())
    }

    extern "system" fn GetSystemTimeAsFileTime(out: *mut FILETIME) {
        // SAFETY: the title's call: a place for the time.
        unsafe { out.write_unaligned(filetime(now())) };
    }

    extern "system" fn GetSystemTime(out: *mut SYSTEMTIME) {
        // SAFETY: as above.
        unsafe { out.write_unaligned(utc(now())) };
    }

    extern "system" fn GetLocalTime(out: *mut SYSTEMTIME) {
        // SAFETY: as above.
        unsafe { out.write_unaligned(wall(now())) };
    }

    extern "C" fn _Xtime_get_ticks() -> i64 {
        now() - IN_1970
    }

    extern "C" fn _time64(out: *mut i64) -> i64 {
        let time = seconds(now());
        if !out.is_null() {
            // SAFETY: a place for the time.
            unsafe { out.write_unaligned(time) };
        }
        time
    }

    /// The C runtime's `struct __timeb64`.
    #[repr(C)]
    #[derive(Debug, Default, PartialEq)]
    struct Timeb {
        time: i64,
        millitm: u16,
        /// Minutes from the wall clock to UTC, without summer time.
        timezone: i16,
        /// Whether it is summer time.
        dstflag: i16,
    }

    /// The host's, which has the zone, on the date of `steps`.
    fn timeb(steps: i64) -> Timeb {
        let (mut out, mut tm) = (Timeb::default(), [0; 9]);
        host!("ucrtbase.dll", "_ftime64": extern "C" fn(*mut Timeb))(&mut out);
        out.time = seconds(steps);
        out.millitm = utc(steps).wMilliseconds;
        host!("ucrtbase.dll", "_localtime64_s": extern "C" fn(*mut [i32; 9], *const i64) -> i32)(&mut tm, &out.time);
        out.dstflag = tm[8] as i16;
        out
    }

    extern "C" fn _ftime64(out: *mut Timeb) {
        // SAFETY: the title's call: a place for the time.
        unsafe { out.write_unaligned(timeb(now())) };
    }

    // The next two take the date of today where the title names none.
    extern "system" fn GetDateFormatEx(
        locale: *const u16,
        flags: u32,
        date: *const SYSTEMTIME,
        format: *const u16,
        out: *mut u16,
        length: i32,
        calendar: *const u16,
    ) -> i32 {
        let today = wall(now());
        let date = if date.is_null() { &today } else { date };
        // SAFETY: the title's call, passed on.
        unsafe { Globalization::GetDateFormatEx(locale, flags, date, format, out, length, calendar) }
    }

    extern "system" fn GetTimeFormatEx(
        locale: *const u16,
        flags: u32,
        time: *const SYSTEMTIME,
        format: *const u16,
        out: *mut u16,
        length: i32,
    ) -> i32 {
        let today = wall(now());
        let time = if time.is_null() { &today } else { time };
        // SAFETY: the title's call, passed on.
        unsafe { Globalization::GetTimeFormatEx(locale, flags, time, format, out, length) }
    }

    /// `call` with the title's due time as the host means it.
    pub(crate) fn host_due(due: *const FILETIME, call: impl FnOnce(*const FILETIME)) {
        match clock() {
            // SAFETY: the title's time.
            Some(clock) if !due.is_null() => call(&filetime(clock.due(steps_in(&unsafe { due.read_unaligned() })))),
            _ => call(due),
        }
    }

    extern "system" fn SetThreadpoolTimer(timer: isize, due: *const FILETIME, period: u32, window: u32) {
        // SAFETY: the title's call, passed on.
        host_due(due, |due| unsafe { Threading::SetThreadpoolTimer(timer, due, period, window) });
    }

    // `own_events` has this one too and is asked before.
    extern "system" fn SetThreadpoolWait(wait: isize, object: *mut c_void, due: *const FILETIME) {
        // SAFETY: the title's call, passed on.
        host_due(due, |due| unsafe { Threading::SetThreadpoolWait(wait, object, due) });
    }

    pub(crate) fn module() -> HleModule {
        HleModule {
            name: "clock_start",
            dlls: &[
                "kernel32.dll",
                "kernelbase.dll",
                "ucrtbase.dll",
                "msvcp140.dll",
                "api-ms-win-core-sysinfo-*",
                "api-ms-win-core-datetime-*",
                "api-ms-win-core-threadpool-*",
                "api-ms-win-crt-time-*",
            ],
            exports: vec![
                hle_export!(GetSystemTimeAsFileTime),
                // The host's two differ only in how fine they are, and ours is as fine as the finer.
                HleExport {
                    name: "GetSystemTimePreciseAsFileTime",
                    address: GetSystemTimeAsFileTime as *const () as usize,
                },
                hle_export!(GetSystemTime),
                hle_export!(GetLocalTime),
                hle_export!(GetDateFormatEx),
                hle_export!(GetTimeFormatEx),
                hle_export!(SetThreadpoolTimer),
                hle_export!(SetThreadpoolWait),
                hle_export!(_time64),
                hle_export!(_ftime64),
                hle_export!(_Xtime_get_ticks),
            ],
        }
    }

    #[cfg(test)]
    mod tests {
        use std::time::{Duration, Instant};

        use windows_sys::Win32::System::Threading::{
            CreateEventW, CreateThreadpoolTimer, CreateThreadpoolWait, PTP_CALLBACK_INSTANCE, SetEvent,
            WaitForSingleObject,
        };
        use windows_sys::Win32::System::Time::SystemTimeToFileTime;

        use super::super::tests::{again, in_child};
        use super::*;
        use crate::registry::{lookup, registry};

        /// The function a title's import of this name is bound to.
        macro_rules! title {
            ($name:literal: $ty:ty) => {
                // SAFETY: the type of the function of this name.
                unsafe { std::mem::transmute::<usize, $ty>(lookup("kernel32.dll", $name).expect($name)) }
            };
        }

        fn at(seconds: i64) -> i64 {
            seconds * SECOND + IN_1970
        }

        fn count(time: &SYSTEMTIME) -> i64 {
            let mut out = filetime(0);
            // SAFETY: valid places.
            unsafe { SystemTimeToFileTime(time, &mut out) };
            steps_in(&out)
        }

        /// How far the wall clock is ahead of UTC on that date.
        fn ahead(steps: i64) -> i64 {
            count(&wall(steps)) - count(&utc(steps))
        }

        #[test]
        fn nothing_is_bound_without_the_switch() {
            assert!(!on() && line().is_none());
            // Not whether a function is bound at all: `own_events` has one of them too.
            assert!(registry().iter().all(|m| m.name != module().name));
            if !in_child() {
                // Asked for off, and what names no start.
                for value in ["", "0", "-5", "tomorrow", "1796126400000"] {
                    again("clock_start::imports::tests::nothing_is_bound_without_the_switch", &[(SWITCH, value)]);
                }
            }
        }

        #[test]
        fn a_titles_clock_starts_there_and_runs_on() {
            // The last second that 32 bits hold: the clock runs on past it.
            const START: i64 = u32::MAX as i64;
            if !in_child() {
                let name = "clock_start::imports::tests::a_titles_clock_starts_there_and_runs_on";
                return again(name, &[(SWITCH, &START.to_string())]);
            }
            let line = line().unwrap();
            assert!(line.starts_with("starts at 2106-02-07 06:28:15 UTC, the host's at 20"), "{line}");

            let coarse = title!("GetSystemTimeAsFileTime": extern "system" fn(*mut FILETIME));
            let fine = title!("GetSystemTimePreciseAsFileTime": extern "system" fn(*mut FILETIME));
            // How far the title's clock is from the host's: between these two.
            let away = |ask: extern "system" fn(*mut FILETIME)| {
                let mut out = filetime(0);
                let before = steps(SystemTime::now());
                ask(&mut out);
                let after = steps(SystemTime::now());
                (steps_in(&out) - after, steps_in(&out) - before, seconds(steps_in(&out)))
            };
            let first = away(coarse);
            assert!((START..START + 60).contains(&first.2), "{first:?}");
            std::thread::sleep(Duration::from_millis(1100));
            let last = away(fine);
            assert!(last.2 > START, "{last:?}");
            assert!(first.0 <= last.1 && last.0 <= first.1, "{first:?} {last:?}");

            // Each of the others tells the same time.
            let same = |name: &str, steps: i64| {
                let late = now() - steps;
                assert!((0..5 * SECOND).contains(&late), "{name}: {late}");
            };
            let time = title!("_time64": extern "C" fn(*mut i64) -> i64);
            let mut there = 0;
            let given = time(&mut there);
            assert_eq!(there, given);
            same("_time64", at(given));
            same("_time64 of nothing", at(time(std::ptr::null_mut())));
            same("_Xtime_get_ticks", title!("_Xtime_get_ticks": extern "C" fn() -> i64)() + IN_1970);
            let mut out = Timeb::default();
            title!("_ftime64": extern "C" fn(*mut Timeb))(&mut out);
            same("_ftime64", at(out.time) + i64::from(out.millitm) * 10_000);
            let mut out = SYSTEMTIME::default();
            title!("GetSystemTime": extern "system" fn(*mut SYSTEMTIME))(&mut out);
            same("GetSystemTime", count(&out));
            title!("GetLocalTime": extern "system" fn(*mut SYSTEMTIME))(&mut out);
            same("GetLocalTime", count(&out) - ahead(now()));

            // No date is today's, and a date is that date.
            type Date =
                extern "system" fn(*const u16, u32, *const SYSTEMTIME, *const u16, *mut u16, i32, *const u16) -> i32;
            type Time = extern "system" fn(*const u16, u32, *const SYSTEMTIME, *const u16, *mut u16, i32) -> i32;
            let (date, time) = (title!("GetDateFormatEx": Date), title!("GetTimeFormatEx": Time));
            let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
            let shown = |of: *const SYSTEMTIME| {
                let (mut day, mut hour) = ([0; 32], [0; 32]);
                let n = date(null(), 0, of, wide("yyyy'-'MM'-'dd").as_ptr(), day.as_mut_ptr(), 32, null());
                let m = time(null(), 0, of, wide("HH").as_ptr(), hour.as_mut_ptr(), 32);
                assert!(n == 11 && m == 3, "{n} {m}");
                format!("{} {}", String::from_utf16_lossy(&day[..10]), String::from_utf16_lossy(&hour[..2]))
            };
            assert_eq!(shown(null()), text(wall(now()))[..13]);
            assert_eq!(shown(&utc(at(1_000_000_000))), "2001-09-09 01");

            // All that went by kernel32's name. A title has these for them too, and each gives it the same function.
            for (names, dlls) in [
                (&["_time64", "_ftime64"][..], &["ucrtbase.dll", "api-ms-win-crt-time-l1-1-0.dll"][..]),
                (&["_Xtime_get_ticks"], &["MSVCP140.dll"]),
                (
                    &["GetSystemTimeAsFileTime", "GetSystemTimePreciseAsFileTime", "GetSystemTime", "GetLocalTime"],
                    &["kernelbase.dll", "api-ms-win-core-sysinfo-l1-1-0.dll", "api-ms-win-core-sysinfo-l1-2-0.dll"],
                ),
                (&["GetDateFormatEx", "GetTimeFormatEx"], &["kernelbase.dll", "api-ms-win-core-datetime-l1-1-1.dll"]),
                (
                    &["SetThreadpoolTimer", "SetThreadpoolWait"],
                    &["kernelbase.dll", "api-ms-win-core-threadpool-l1-2-0.dll"],
                ),
            ] {
                for name in names {
                    let bound = lookup("kernel32.dll", name).expect(name);
                    for dll in dlls {
                        assert_eq!(lookup(dll, name), Some(bound), "{name} of {dll}");
                    }
                }
            }
        }

        /// A title adds a while to its date and has the host wait until then. That works with its clock behind the
        /// host's (that date is long over there) and ahead of it (years to come), and with events kept in the process.
        #[test]
        fn a_due_time_of_the_titles_comes_when_it_should() {
            if !in_child() {
                for start in ["1000000000", "4300000000"] {
                    for events in ["0", "1"] {
                        again(
                            "clock_start::imports::tests::a_due_time_of_the_titles_comes_when_it_should",
                            &[(SWITCH, start), ("WINMAC_OWN_EVENTS", events)],
                        );
                    }
                }
                return;
            }
            unsafe extern "system" fn timer(_: PTP_CALLBACK_INSTANCE, done: *mut c_void, _: isize) {
                // SAFETY: the event below.
                unsafe { SetEvent(done) };
            }
            unsafe extern "system" fn wait(_: PTP_CALLBACK_INSTANCE, done: *mut c_void, _: isize, _: u32) {
                // SAFETY: as above.
                unsafe { SetEvent(done) };
            }
            let set_timer = title!("SetThreadpoolTimer": extern "system" fn(isize, *const FILETIME, u32, u32));
            let set_wait = title!("SetThreadpoolWait": extern "system" fn(isize, *mut c_void, *const FILETIME));
            // SAFETY: plain calls; the events live as long as this process.
            let event = || unsafe { CreateEventW(null(), 0, 0, null()) };
            let (done, never) = (event(), event());
            // SAFETY: as above.
            let (timer, wait) = unsafe {
                (CreateThreadpoolTimer(Some(timer), done, null()), CreateThreadpoolWait(Some(wait), done, null()))
            };
            // By the title's date, and from now on, which has no date.
            for relative in [false, true] {
                for (name, set) in [
                    ("timer", &(|due: &FILETIME| set_timer(timer, due, 0, 0)) as &dyn Fn(&FILETIME)),
                    ("wait", &|due: &FILETIME| set_wait(wait, never, due)),
                ] {
                    let from = Instant::now();
                    let due = if relative { -SECOND / 5 } else { now() + SECOND / 5 };
                    set(&filetime(due));
                    // SAFETY: a plain wait.
                    let came = unsafe { WaitForSingleObject(done, 10_000) };
                    let after = from.elapsed();
                    assert!(came == 0 && after.as_millis() >= 190, "{name}, relative {relative}: {came}, {after:?}");
                }
            }
        }

        #[test]
        fn the_wall_clock_has_the_summer_time_of_its_date() {
            // Central Europe: an hour ahead, two between the last Sundays of March and October.
            let last_sunday = |month, hour| SYSTEMTIME { wMonth: month, wDay: 5, wHour: hour, ..Default::default() };
            let zone = TIME_ZONE_INFORMATION {
                Bias: -60,
                StandardDate: last_sunday(10, 3),
                DaylightDate: last_sunday(3, 2),
                DaylightBias: -60,
                ..Default::default()
            };
            for (seconds, shown) in [
                (1_796_126_400, "2026-12-01 13:00:00"),
                (1_806_195_599, "2027-03-28 01:59:59"),
                (1_806_195_600, "2027-03-28 03:00:00"),
                (1_814_481_000, "2027-07-02 00:30:00"),
                (1_824_944_399, "2027-10-31 02:59:59"),
                (1_824_944_400, "2027-10-31 02:00:00"),
            ] {
                assert_eq!(text(local(&utc(at(seconds)), &zone)), shown);
            }
        }

        /// In the zone this computer is in.
        #[test]
        fn the_wall_clock_is_the_hosts() {
            let mut theirs = SYSTEMTIME::default();
            host!("kernel32.dll", "GetLocalTime": extern "system" fn(*mut SYSTEMTIME))(&mut theirs);
            let late = count(&wall(steps(SystemTime::now()))) - count(&theirs);
            assert!((0..5 * SECOND).contains(&late), "{late}");

            // The C runtime works it out on its own, but takes TZ for the zone where that is set.
            if std::env::var_os("TZ").is_some() {
                return;
            }
            let mut theirs = Timeb::default();
            host!("ucrtbase.dll", "_ftime64": extern "C" fn(*mut Timeb))(&mut theirs);
            assert_eq!(timeb(at(theirs.time) + i64::from(theirs.millitm) * 10_000), theirs);
            let runtime = host!("ucrtbase.dll", "_localtime64_s": extern "C" fn(*mut [i32; 9], *const i64) -> i32);
            // Winter and summer; 2050 and 2106 are past what 32 bits hold.
            for seconds in [1_796_126_400, 1_814_481_000, 2_147_483_648, 2_540_376_000, 4_294_967_296, 4_307_515_200] {
                let mut tm = [0; 9];
                assert_eq!(runtime(&mut tm, &seconds), 0);
                let [second, minute, hour, day, month, year, ..] = tm;
                let (year, month) = (year + 1900, month + 1);
                let shown = format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}");
                assert_eq!(text(wall(at(seconds))), shown);
                // Who reckons with `_ftime64` gets there too.
                let time = timeb(at(seconds));
                let minutes = 60 * i64::from(time.dstflag) - i64::from(time.timezone);
                assert_eq!(ahead(at(seconds)), minutes * 60 * SECOND, "{shown}");
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const CHILD: &str = "WINMAC_CLOCK_START_CHILD";

    /// Whether this process was started by [`again`].
    pub(crate) fn in_child() -> bool {
        std::env::var_os(CHILD).is_some()
    }

    /// Runs the test `name` (below `modules`) in a process of its own with these variables: a switch is read once.
    pub(crate) fn again(name: &str, variables: &[(&str, &str)]) {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &format!("modules::{name}"), "--nocapture"])
            .env(CHILD, "1")
            .envs(variables.iter().copied())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&child.stdout);
        assert!(
            child.status.success() && said.contains("1 passed"),
            "{variables:?}: {said}{}",
            String::from_utf8_lossy(&child.stderr)
        );
    }

    const DAY: i64 = 86_400 * SECOND;
    const SAVED: i64 = 1_796_126_400 * SECOND + IN_1970;

    #[test]
    fn a_start_is_a_number_of_seconds() {
        assert_eq!(start("1796126400"), Some(1_796_126_400));
        assert_eq!(start(" 4300000000 "), Some(4_300_000_000));
        for wrong in ["", "0", "-1", "12.5", "0x10", "2026-12-01", "1796126400000", "99999999999999999999"] {
            assert_eq!(start(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn the_clock_starts_there_and_keeps_the_pace() {
        for host in [SAVED - 400 * DAY, SAVED, SAVED + 400 * DAY] {
            let clock = Clock { title: SAVED, host };
            for passed in [0, 1, SECOND, 1 << 32, DAY] {
                assert_eq!(clock.at(host + passed), SAVED + passed);
            }
        }
    }

    #[test]
    fn a_save_is_not_from_the_future_and_gets_no_older() {
        for days in [1, 30, 3000] {
            let clock = Clock { title: SAVED + DAY, host: SAVED + days * DAY };
            // The one everybody has: with its date, and copied without it.
            assert_eq!(clock.made(SAVED), SAVED);
            assert_eq!(clock.made(clock.host - 1), if days == 1 { clock.title - 1 } else { clock.title });
            // Made by the title itself.
            assert_eq!(clock.made(clock.host), clock.title);
            assert_eq!(clock.made(clock.host + SECOND), clock.at(clock.host + SECOND));
        }
        // With the clock ahead of the host's too, what was there keeps its date.
        let clock = Clock { title: SAVED + 30 * DAY, host: SAVED + DAY };
        assert_eq!(clock.made(SAVED), SAVED);
        assert_eq!(clock.made(clock.host + SECOND), clock.title + SECOND);
    }

    #[test]
    fn a_due_time_is_the_hosts_again() {
        for host in [SAVED - 400 * DAY, SAVED + 400 * DAY] {
            let clock = Clock { title: SAVED, host };
            assert_eq!(clock.due(SAVED + SECOND), host + SECOND);
            // At once, from now on, long over, and never.
            assert_eq!(clock.due(0), 0);
            assert_eq!(clock.due(-SECOND), -SECOND);
            assert!((0..host).contains(&clock.due(1)));
            assert!(clock.due(i64::MAX) > i64::MAX / 2);
        }
    }
}
