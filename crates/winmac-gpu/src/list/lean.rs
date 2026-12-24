// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
//! mac: fewer instructions for a draw or dispatch whose surroundings stand (`WINMAC_DRAW_LEAN=1`, off unless set). What is
//! recorded is the same, word by word.
//!
//! Two things were done again for every call though nothing they depend on had changed since the call before:
//!
//! - The open render pass was compared with the targets by building a key of all eight of them and the depth target, of
//!   some 440 bytes. [`Recording::pass`] now keeps that the two agree until the targets, the viewports, the scissors or
//!   the pass change ([`Recording::pass_stands`]).
//! - A root view's address was looked up among the title's buffers, among the named pages and among the wraps, by every
//!   stage of every draw. The answer is kept with the recording ([`Rows`]) as long as the ones it was made of are good:
//!   the title's buffers' epoch, and the wraps the current segment holds (forgotten where `Recording::wrap_cache` is).
//!
//! `check` does each the old way too, uses that, and says how often the two differed (must be 0). `=1` does so for one in
//! [`PROBE`] of them, so that every run that uses it says whether it is right.
//!
//! `WINMAC_DRAW_LEAN_WECHSEL=N`, for measuring: this and `WINMAC_STREAM_ROOM=1` work off, on, on, off, ... for N seconds each
//! (-N: on first); every change is told, with the host's clock in nanoseconds. A list may change sides while it is recorded:
//! what is kept with a recording is dropped where it ends to be true whether this works or not.

use std::sync::atomic::{AtomicBool, AtomicU8};

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lean {
    Off,
    On,
    Check,
}

/// `WINMAC_DRAW_LEAN=0|1|check`.
#[inline]
pub(crate) fn mode() -> Lean {
    #[cfg(any(test, feature = "slotprobe"))]
    if let Some(mode) = FORCED.get() {
        return mode;
    }
    match NOW.load(Ordering::Relaxed) {
        0 => Lean::Off,
        1 => Lean::On,
        2 => Lean::Check,
        _ => start(),
    }
}

/// The mode that works now ([`Lean`]'s number); [`UNREAD`] until it is asked for.
static NOW: AtomicU8 = AtomicU8::new(UNREAD);
const UNREAD: u8 = 3;

/// The mode that is set.
fn set() -> Lean {
    static SET: std::sync::OnceLock<Lean> = std::sync::OnceLock::new();
    *SET.get_or_init(read)
}

#[cold]
fn start() -> Lean {
    let mode = set();
    let _ = NOW.compare_exchange(UNREAD, mode as u8, Ordering::Relaxed, Ordering::Relaxed);
    mode
}

/// `WINMAC_DRAW_LEAN_WECHSEL`: whether it is the turn of the way before.
static RESTS: AtomicBool = AtomicBool::new(false);

/// Whether `WINMAC_STREAM_ROOM` rests now.
#[inline]
pub(crate) fn rests() -> bool {
    RESTS.load(Ordering::Relaxed)
}

/// `WINMAC_DRAW_LEAN_WECHSEL`: seconds a turn, 0 for none.
fn every() -> i64 {
    static EVERY: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    *EVERY.get_or_init(|| std::env::var("WINMAC_DRAW_LEAN_WECHSEL").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0))
}

/// Whether the switches work `ns` after the start: off, on, on, off, ... `every` seconds each, the other way round if negative.
fn works(ns: u64, every: i64) -> bool {
    (((ns / 1_000_000_000 / every.unsigned_abs() + 1) >> 1) & 1 == 1) != (every < 0)
}

/// Looks at the clock, once a frame, where a segment closes.
#[inline]
fn take_turns() {
    let every = every();
    if every != 0 {
        take_turn(every);
    }
}

#[cold]
fn take_turn(every: i64) {
    static FRAME: AtomicU64 = AtomicU64::new(u64::MAX);
    static BEGAN: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    static LAST: AtomicU8 = AtomicU8::new(2);
    let frame = crate::frame::current();
    if FRAME.swap(frame, Ordering::Relaxed) == frame {
        return;
    }
    let now = crate::metal::submit_trace::now();
    let on = works(now.saturating_sub(*BEGAN.get_or_init(|| now)), every);
    if LAST.swap(u8::from(on), Ordering::SeqCst) != u8::from(on) {
        RESTS.store(!on, Ordering::SeqCst);
        if set() == Lean::On {
            NOW.store((if on { Lean::On } else { Lean::Off }) as u8, Ordering::SeqCst);
        }
        println!("winmac draw lean: pid {} wechsel an={} uptime {now} ns", std::process::id(), u32::from(on));
    }
}

#[cold]
fn read() -> Lean {
    let mode = match std::env::var("WINMAC_DRAW_LEAN").ok().as_deref().map(str::trim) {
        None | Some("" | "0") => Lean::Off,
        Some("check") => Lean::Check,
        Some(_) => Lean::On,
    };
    if mode != Lean::Off && crate::metal::pages::pages_range_diag_on() {
        tracing::warn!("WINMAC_DRAW_LEAN ignored: WINMAC_PAGES_NAME_RANGE_DIAG looks at every use of a page");
        return Lean::Off;
    }
    match mode {
        Lean::Off => {}
        Lean::On => tracing::info!(target: "winmac_gpu::metal", "WINMAC_DRAW_LEAN=1: draws whose pass, root views and tables stand are recorded with fewer instructions"),
        Lean::Check => tracing::info!(target: "winmac_gpu::metal", "WINMAC_DRAW_LEAN=check: draws are recorded both ways and compared"),
    }
    mode
}

#[cfg(any(test, feature = "slotprobe"))]
thread_local! {
    pub(crate) static FORCED: std::cell::Cell<Option<Lean>> = const { std::cell::Cell::new(None) };
}

/// Calls a list counted, added up when a segment closes: passes that stood and were looked at, root views kept and
/// looked up, differences (`check`).
#[derive(Clone, Copy, Default)]
pub(super) struct Counts {
    /// Counts on from segment to segment.
    probe: u32,
    pub(super) probed: u32,
    pub(super) stood: u32,
    pub(super) looked: u32,
    pub(super) kept: u32,
    pub(super) sought: u32,
    pub(super) wrong: u32,
}

static TOTAL: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// One in so many kept answers is looked at again.
const PROBE: u32 = 256;

impl Counts {
    /// Whether a kept answer is to be looked at again: all of them (`check`), or one in [`PROBE`].
    #[inline]
    pub(super) fn probes(&mut self, mode: Lean) -> bool {
        self.probe = self.probe.wrapping_add(1);
        let probes = mode == Lean::Check || self.probe % PROBE == 0;
        self.probed += u32::from(probes);
        probes
    }

    /// Where a segment closes.
    pub(super) fn flush(&mut self) {
        take_turns();
        let c = std::mem::replace(self, Counts { probe: self.probe, ..Counts::default() });
        for (total, n) in TOTAL.iter().zip([c.stood, c.looked, c.kept, c.sought, c.wrong, c.probed]) {
            if n != 0 {
                total.fetch_add(u64::from(n), Ordering::Relaxed);
            }
        }
    }
}

/// The line with the frame summary.
pub(crate) fn log(frames: f64) {
    let mode = set();
    if mode == Lean::Off {
        return;
    }
    let n = TOTAL.each_ref().map(|n| n.swap(0, Ordering::Relaxed));
    let a_frame = |n: u64| n as f64 / frames.max(1.0);
    // (By the frame summary's name, which every log setting of ours lets through.)
    tracing::info!(
        target: "winmac_gpu::metal",
        "metal lean draws (WINMAC_DRAW_LEAN={}): a frame {:.0} calls whose pass stood, {:.0} whose pass was looked at; {:.0} root views kept, {:.0} looked up{}; {:.0} kept answers looked at again, {} differed since the last line (must be 0)",
        if mode == Lean::Check { "check" } else { "1" },
        a_frame(n[0]),
        a_frame(n[1]),
        a_frame(n[2]),
        a_frame(n[3]),
        if every() != 0 { " (takes turns: counted only while it works)" } else { "" },
        a_frame(n[5]),
        n[4],
    );
}

/// The counts since the last line, for tests.
#[cfg(test)]
pub(crate) fn totals() -> [u64; 6] {
    TOTAL.each_ref().map(|n| n.load(Ordering::Relaxed))
}

/// Differences since the last line, for tests.
#[cfg(test)]
pub(crate) fn wrong() -> u64 {
    totals()[4]
}

/// Where root view `va` of kind `kind` was found.
#[derive(Clone, Copy, Default)]
struct Row {
    /// 0: nothing kept.
    va: u64,
    len: u64,
    gpu: u64,
    /// The title's buffers' epoch before it was looked up.
    buffers: u64,
    kind: u8,
}

/// A recording's root views, by address.
#[derive(Clone, Copy, Default)]
pub(super) struct Rows([Row; 16]);

#[inline]
fn row_of(va: u64) -> usize {
    ((va >> 8) ^ (va >> 14)) as usize & 15
}

#[inline]
fn tag(kind: ParamKind) -> u8 {
    match kind {
        ParamKind::Uav => 2,
        ParamKind::Cbv => 1,
        _ => 0,
    }
}

impl Rows {
    /// The length and GPU address of root view `va` (not 0), if they were kept at the title's buffers' epoch `buffers`.
    #[inline]
    pub(super) fn get(&self, va: u64, kind: ParamKind, buffers: u64) -> Option<(u64, u64)> {
        let row = &self.0[row_of(va)];
        (row.va == va && row.buffers == buffers && row.kind == tag(kind)).then_some((row.len, row.gpu))
    }

    #[inline]
    pub(super) fn keep(&mut self, va: u64, kind: ParamKind, buffers: u64, len: u64, gpu: u64) {
        self.0[row_of(va)] = Row { va, len, gpu, buffers, kind: tag(kind) };
    }

    #[inline]
    pub(super) fn forget(&mut self) {
        for row in &mut self.0 {
            row.va = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn turns_are_off_on_on_off() {
        let at = |every, s: u64| super::works(s * 1_000_000_000 + 1, every);
        assert_eq!([0, 9, 10, 19, 20, 29, 30, 39, 40, 50, 60, 70].map(|s| at(10, s)), [false, false, true, true, true, true, false, false, false, true, true, false]);
        assert_eq!([0, 10, 20, 30, 40].map(|s| at(-10, s)), [true, false, false, true, true]);
    }

    /// The two switches really take turns while frames go by: alone in its process, `WINMAC_DRAW_LEAN=1 WINMAC_DRAW_LEAN_WECHSEL=1`.
    #[test]
    #[ignore = "seven seconds, with WINMAC_DRAW_LEAN=1 WINMAC_DRAW_LEAN_WECHSEL=1"]
    fn turns_are_taken_as_frames_go_by() {
        use super::*;
        assert_eq!((set(), every()), (Lean::On, 1));
        let began = std::time::Instant::now();
        let mut seen = Vec::new();
        while began.elapsed().as_millis() < 6900 {
            crate::frame::advance_for_test();
            // Every recording thread closes its segments.
            std::thread::scope(|s| (0..4).for_each(|_| { s.spawn(|| Counts::default().flush()); }));
            let now = (mode(), rests());
            if seen.last().is_none_or(|&(last, _)| last != now) {
                seen.push((now, began.elapsed().as_millis()));
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        println!("{seen:?}");
        let (on, off) = ((Lean::On, false), (Lean::Off, true));
        assert_eq!(seen.iter().map(|s| s.0).collect::<Vec<_>>(), [off, on, off, on]);
        for ((_, at), should) in seen.iter().zip([0, 1000, 3000, 5000]) {
            assert!(at.abs_diff(should) < 400, "{seen:?}");
        }
    }
}
