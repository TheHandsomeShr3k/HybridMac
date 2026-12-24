//! mac: `WINMAC_SUBMIT_TRACE=1` (off unless set): when a frame's work passes each stage between the title's `Close`
//! and the commit, to tell which stage leaves the GPU with nothing to do in the middle of a frame.
//!
//! A stage writes one event into memory reserved at the start ([`note`]); nothing waits for the log. A thread of its
//! own takes the events out twice a second and writes them to the log as `SUBTRACE` lines. The clock is the time stamp
//! counter, which Rosetta gives as the hardware clock in nanoseconds: the clock of the bridge's `GPUCLOCK` lines (a
//! measuring build of the bridge) apart from the time the Mac slept. Those lines tell the GPU's side: commit, start,
//! end and callback of every command buffer. Put on one clock, the two name the late stage of every gap.
//!
//! A line is `SUBTRACE <lost> <base> <event> ...`, an event `<stage><extra>:<thread>:<ns since base>:<number>:<value>`,
//! every number in hexadecimal but the base. What `extra`, `number` and `value` tell is with each [`Stage`].

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering, fence};

/// The stages, by the letter the log names them with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Stage {
    /// The last `Close` of the lists one `ExecuteCommandLists` brings. Extra: lists; number: the call's; value: ns
    /// since the first `Close`.
    Closed = b'L',
    /// `ExecuteCommandLists` begins. Number: the call's; value: steps (page bitmap, heaps, typed shadow, textures).
    Execute = b'E',
    /// `ExecuteCommandLists` returns. Number: the call's; value: steps (paying what is finished, the queues' lock,
    /// taking the segments, the pump).
    Executed = b'F',
    /// Viewed textures are brought up to date. Extra: 1 for a frame's full pass; number: frame; value: steps (the
    /// queues' lock, viewed or untried textures, mips, late entries).
    Textures = b'U',
    /// A job joins the submit thread's queue. Extra: job kind; number: its sequence, pending id or frame; value: words.
    Queued = b'Q',
    /// The submit thread takes a job and what it merges into it. Extra: job kind; number: the last one's sequence,
    /// pending id or frame; value: ns it had nothing to do before | ns it took to merge << 32.
    Taken = b'P',
    /// The call into the bridge that encodes and commits. Extra: job kind; number: serial (0 if refused); value: ns it
    /// took | sequence << 32.
    Submitted = b'S',
    /// The submit thread presents. Number: frame; value: ns it took.
    Presented = b'D',
    /// `PresentX` hands its frame over. Extra: 1 if it ran on the title's thread; number: frame; value: ns it waited
    /// for the frame before.
    Present = b'X',
    /// Work begins (1) or ceases (0) to wait for a fence or a value in memory. Number: 1 or 0.
    Held = b'H',
    /// The completion thread learns that the GPU finished a submission. Number: serial; value: ns to pay for it.
    Paid = b'C',
}

/// Events kept: some ten seconds of a heavy scene. A power of two.
const EVENTS: usize = 1 << 16;
/// Events in one line of the log.
const LINE: usize = 96;
/// How often the events go to the log.
const EVERY: std::time::Duration = std::time::Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Event {
    at: u64,
    /// Stage, extra (8 bits each), thread (16) and number (32), from the top.
    what: u64,
    value: u64,
}

/// One event's memory. `turn` is the event's place in the row of all events plus one once the rest is written.
#[derive(Default)]
struct Slot {
    turn: AtomicU64,
    at: AtomicU64,
    what: AtomicU64,
    value: AtomicU64,
}

/// A ring any thread writes to and one reads.
struct Ring {
    slots: Box<[Slot]>,
    next: AtomicU64,
}

impl Ring {
    fn new(slots: usize) -> Self {
        assert!(slots.is_power_of_two());
        Ring { slots: (0..slots).map(|_| Slot::default()).collect(), next: AtomicU64::new(0) }
    }

    #[inline]
    fn put(&self, e: Event) {
        let turn = self.next.fetch_add(1, Ordering::Relaxed);
        let s = &self.slots[turn as usize & (self.slots.len() - 1)];
        s.turn.store(0, Ordering::Relaxed);
        fence(Ordering::Release);
        s.at.store(e.at, Ordering::Relaxed);
        s.what.store(e.what, Ordering::Relaxed);
        s.value.store(e.value, Ordering::Relaxed);
        s.turn.store(turn + 1, Ordering::Release);
    }

    /// Hands every finished event from place `from` on to `each`, in order; how many were written over unread.
    fn take(&self, from: &mut u64, mut each: impl FnMut(Event)) -> u64 {
        let (end, len) = (self.next.load(Ordering::Acquire), self.slots.len() as u64);
        let mut lost = 0;
        if end - *from > len {
            lost = end - *from - len;
            *from = end - len;
        }
        while *from < end {
            let s = &self.slots[*from as usize & (self.slots.len() - 1)];
            let turn = s.turn.load(Ordering::Acquire);
            if turn <= *from {
                break; // its writer is not done
            }
            let e = Event {
                at: s.at.load(Ordering::Relaxed),
                what: s.what.load(Ordering::Relaxed),
                value: s.value.load(Ordering::Relaxed),
            };
            fence(Ordering::Acquire);
            if turn == *from + 1 && s.turn.load(Ordering::Relaxed) == turn { each(e) } else { lost += 1 }
            *from += 1;
        }
        lost
    }
}

fn ring() -> &'static Ring {
    static RING: OnceLock<Ring> = OnceLock::new();
    RING.get_or_init(|| Ring::new(EVENTS))
}

/// The hardware clock in nanoseconds.
#[cfg(target_arch = "x86_64")]
#[inline]
pub(crate) fn now() -> u64 {
    // SAFETY: rdtsc is on every x86-64 CPU.
    unsafe { std::arch::x86_64::_rdtsc() }
}

// ARM64EC: x86-64 code asks, so that this is the clock the title has (`tools/macos/arm64ec/helpers.s`).
#[cfg(target_arch = "arm64ec")]
pub(crate) fn now() -> u64 {
    unsafe extern "C" {
        fn winmac_x64_rdtsc() -> u64;
    }
    // SAFETY: as above; the function takes nothing.
    unsafe { winmac_x64_rdtsc() }
}

/// Whether the trace is on (`WINMAC_SUBMIT_TRACE`); the first call starts it.
#[inline]
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    #[cfg(test)]
    if tests::FORCED.load(Ordering::Relaxed) {
        return true;
    }
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_SUBMIT_TRACE");
        if on {
            ring();
            let writer = std::thread::Builder::new().name("winmac submit trace".into()).spawn(write_out);
            tracing::info!(
                events = EVENTS,
                writer = writer.is_ok(),
                "WINMAC_SUBMIT_TRACE=1: the stages of every submission go to the log as SUBTRACE lines"
            );
        }
        on
    })
}

/// [`now`], or 0 while the trace is off.
#[inline]
pub(crate) fn start() -> u64 {
    if on() { now() } else { 0 }
}

/// Keeps one event of time `at`. Only while [`on`].
#[inline]
pub(crate) fn note(at: u64, stage: Stage, extra: u8, number: u64, value: u64) {
    // SAFETY: no conditions.
    let thread = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    let what = (stage as u64) << 56 | u64::from(extra) << 48 | u64::from((thread >> 2) as u16) << 32 | number & 0xffff_ffff;
    ring().put(Event { at, what, value });
}

/// Two times in one value, each up to 4 s.
#[inline]
pub(crate) fn pair(low: u64, high: u64) -> u64 {
    low.min(0xffff_ffff) | high.min(0xffff_ffff) << 32
}

/// The times between the steps of one call, taken only while the trace is on.
pub(crate) struct Steps {
    on: bool,
    n: usize,
    at: [u64; 9],
}

impl Steps {
    #[inline]
    pub(crate) fn begin() -> Self {
        let on = on();
        Steps { on, n: 1, at: [if on { now() } else { 0 }; 9] }
    }

    /// A step ends here.
    #[inline]
    pub(crate) fn step(&mut self) {
        if self.on && self.n < self.at.len() {
            self.at[self.n] = now();
            self.n += 1;
        }
    }

    /// Four steps from number `from` on, 16 bits each in units of 256 ns, the first one lowest.
    fn four(&self, from: usize) -> u64 {
        (0..4).fold(0, |all, i| {
            let ns = if from + i + 1 < self.n { self.at[from + i + 1].saturating_sub(self.at[from + i]) } else { 0 };
            all | (ns >> 8).min(0xffff) << (16 * i)
        })
    }

    /// The texture steps of `frame` ended.
    #[inline]
    pub(crate) fn textures(&self, full: bool, frame: u64) {
        if self.on {
            note(self.at[0], Stage::Textures, u8::from(full), frame, self.four(0));
        }
    }

    /// `ExecuteCommandLists` ended; the lists it brought were closed at `closed` (0: not known).
    pub(crate) fn executed(&self, lists: usize, closed: impl Iterator<Item = u64>) {
        if !self.on {
            return;
        }
        static CALLS: AtomicU64 = AtomicU64::new(0);
        let call = CALLS.fetch_add(1, Ordering::Relaxed);
        let (first, last) = closed.filter(|&t| t != 0).fold((u64::MAX, 0), |(a, b), t| (a.min(t), b.max(t)));
        if last != 0 {
            note(last, Stage::Closed, lists.min(255) as u8, call, last - first);
        }
        note(self.at[0], Stage::Execute, lists.min(255) as u8, call, self.four(0));
        note(self.at[self.n - 1], Stage::Executed, 0, call, self.four(4));
    }
}

fn hex(line: &mut Vec<u8>, value: u64) {
    let digits = (16 - value.leading_zeros() as usize / 4).max(1);
    line.extend((0..digits).rev().map(|i| b"0123456789abcdef"[(value >> (4 * i)) as usize & 15]));
}

/// The log's line for some events, `lost` of which were written over unread before them.
fn line(out: &mut Vec<u8>, lost: u64, events: &[Event]) {
    let base = events.iter().map(|e| e.at).min().unwrap_or(0);
    out.extend_from_slice(format!("SUBTRACE {lost} {base}").as_bytes());
    for e in events {
        out.extend_from_slice(&[b' ', (e.what >> 56) as u8]);
        hex(out, e.what >> 48 & 0xff);
        for part in [e.what >> 32 & 0xffff, e.at - base, e.what & 0xffff_ffff, e.value] {
            out.push(b':');
            hex(out, part);
        }
    }
    out.push(b'\n');
}

fn write_out() {
    // SAFETY: the calling thread's own handle.
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST};
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
    }
    let (mut from, mut events, mut out) = (0, Vec::with_capacity(4096), Vec::with_capacity(1 << 16));
    loop {
        std::thread::sleep(EVERY);
        events.clear();
        let mut lost = ring().take(&mut from, |e| events.push(e));
        for some in events.chunks(LINE) {
            out.clear();
            line(&mut out, std::mem::take(&mut lost), some);
            let _ = std::io::Write::write_all(&mut std::io::stderr(), &out);
        }
    }
}

/// Tests: from here on the trace is on, and the test takes its events with [`tests::events`].
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    pub(super) static FORCED: AtomicBool = AtomicBool::new(false);

    /// Turns the trace on for this process and gives the place of the next event.
    pub(crate) fn force() -> u64 {
        FORCED.store(true, Ordering::Relaxed);
        ring().next.load(Ordering::Acquire)
    }

    /// The events since `from`: stage, extra, number, value, time, thread.
    pub(crate) fn events(mut from: u64) -> Vec<(char, u8, u32, u64, u64, u16)> {
        let mut out = Vec::new();
        ring().take(&mut from, |e| {
            out.push(((e.what >> 56) as u8 as char, (e.what >> 48) as u8, e.what as u32, e.value, e.at, (e.what >> 32) as u16));
        });
        out
    }

    fn event(at: u64, value: u64) -> Event {
        Event { at, what: at, value }
    }

    #[test]
    fn events_come_out_once_and_in_order_while_others_write() {
        let ring = Ring::new(1 << 12);
        const EACH: u64 = 20_000;
        let mut seen: Vec<Vec<u64>> = vec![Vec::new(); 4];
        let mut lost = 0;
        std::thread::scope(|scope| {
            let ring = &ring;
            for writer in 0..4u64 {
                scope.spawn(move || {
                    for i in 0..EACH {
                        // The three words of an event belong together.
                        ring.put(Event { at: i, what: writer, value: i * 4 + writer });
                        if i % 512 == 0 {
                            std::thread::yield_now();
                        }
                    }
                });
            }
            let (mut from, began) = (0, std::time::Instant::now());
            while seen.iter().map(Vec::len).sum::<usize>() as u64 + lost < 4 * EACH {
                lost += ring.take(&mut from, |e| {
                    assert_eq!(e.value, e.at * 4 + e.what, "a half-written event");
                    seen[e.what as usize].push(e.at);
                });
                assert!(began.elapsed().as_secs() < 60, "{lost} lost, {:?} seen", seen.iter().map(Vec::len).collect::<Vec<_>>());
            }
        });
        for one in &seen {
            assert!(one.windows(2).all(|w| w[0] < w[1]), "a writer's events out of order or twice");
        }
    }

    #[test]
    fn a_full_ring_counts_what_it_lost_and_keeps_the_newest() {
        let ring = Ring::new(8);
        (0..20).for_each(|i| ring.put(event(i, i)));
        let (mut from, mut got) = (0, Vec::new());
        assert_eq!(ring.take(&mut from, |e| got.push(e.at)), 12);
        assert_eq!(got, (12..20).collect::<Vec<_>>());
        assert_eq!(ring.take(&mut from, |_| panic!("nothing new")), 0);
        ring.put(event(20, 0));
        assert_eq!(ring.take(&mut from, |e| assert_eq!(e.at, 20)), 0);
        assert_eq!(from, 21);
    }

    #[test]
    fn an_event_still_being_written_waits_for_the_next_round() {
        let ring = Ring::new(8);
        ring.put(event(0, 0));
        ring.put(event(1, 1));
        ring.slots[1].turn.store(0, Ordering::Relaxed); // as if its writer was held up
        let (mut from, mut got) = (0, Vec::new());
        assert_eq!(ring.take(&mut from, |e| got.push(e.at)), 0);
        assert_eq!((got.as_slice(), from), (&[0][..], 1));
        ring.slots[1].turn.store(2, Ordering::Relaxed);
        ring.take(&mut from, |e| got.push(e.at));
        assert_eq!(got, [0, 1]);
    }

    #[test]
    fn a_line_names_stage_extra_thread_time_number_and_value() {
        let what = |stage: Stage, extra: u64, thread: u64, number: u64| (stage as u64) << 56 | extra << 48 | thread << 32 | number;
        let mut out = Vec::new();
        line(&mut out, 3, &[
            Event { at: 1_000_255, what: what(Stage::Submitted, 0, 0x2a, 77), value: pair(5_000, 9) },
            Event { at: 1_000_000, what: what(Stage::Queued, 1, 7, 0), value: 0 },
        ]);
        assert_eq!(String::from_utf8(out).unwrap(), "SUBTRACE 3 1000000 S0:2a:ff:4d:900001388 Q1:7:0:0:0\n");
    }

    #[test]
    fn steps_are_packed_in_units_of_256_ns() {
        let s = Steps { on: true, n: 9, at: [0, 256, 1280, 1280, 1535, 100_000_000, 100_000_512, 100_000_512, 100_001_024] };
        assert_eq!(s.four(0), 1 | 4 << 16); // 256, 1024, 0 and 255 ns
        assert_eq!(s.four(4), 0xffff | 2 << 16 | 2 << 48); // 16.7 ms is the most one step shows
        assert_eq!(Steps { n: 3, ..s }.four(0), 1 | 4 << 16, "steps not taken are 0");
    }

    #[test]
    fn off_means_no_clock_and_no_event() {
        // Only where nothing turned the trace on in this process before (libtest runs each test's thread in it).
        let steps = Steps { on: false, n: 1, at: [0; 9] };
        let from = ring().next.load(Ordering::Acquire);
        steps.textures(true, 1);
        steps.executed(1, std::iter::once(5));
        let mine = u64::from((unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() } >> 2) as u16);
        assert!(events(from).iter().all(|e| u64::from(e.5) != mine), "an event while off");
    }

    /// What one event costs; `--ignored` with `--nocapture`.
    #[test]
    #[ignore = "a measurement"]
    fn cost_of_an_event() {
        const N: u64 = 2_000_000;
        ring();
        let t = std::time::Instant::now();
        for i in 0..N {
            note(now(), Stage::Queued, 0, i, i);
        }
        println!("one event: {:.1} ns", t.elapsed().as_nanos() as f64 / N as f64);
        let mut steps = Steps { on: false, n: 1, at: [0; 9] };
        let t = std::time::Instant::now();
        for _ in 0..N {
            std::hint::black_box(&mut steps).step();
        }
        println!("one step while off: {:.2} ns", t.elapsed().as_nanos() as f64 / N as f64);
        let events: Vec<Event> = (0..LINE as u64).map(|i| Event { at: i * 1000, what: i << 56 | 0x1234_5678_9abc, value: i << 33 }).collect();
        let mut out = Vec::new();
        let t = std::time::Instant::now();
        for _ in 0..2_000 {
            out.clear();
            line(&mut out, 0, &events);
        }
        println!("one event's text: {:.1} ns, {:.1} bytes", t.elapsed().as_nanos() as f64 / (2_000 * LINE) as f64, out.len() as f64 / LINE as f64);
    }
}
