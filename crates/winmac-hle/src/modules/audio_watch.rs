//! macOS port, diagnostics (`WINMAC_AUDIO_WATCH=1`; off unless set): where
//! the title's sound falls behind.
//!
//! The title makes its sound on a chain of threads, each with a limit of its
//! own: a pacing thread that sleeps two milliseconds at a time, the mixer it
//! wakes (a block of 256 frames, 5.33 ms), our decoders the mixer takes its
//! input from (`apu`, `audio`, `dsp`), and the output, which asks for 10 ms at
//! a time. A gap can start at each of them, and the sound alone does not tell
//! which. Here each link counts how late it was and how often past its limit;
//! every five seconds one line gives all of them, written by a thread of its
//! own so that no audio thread waits for the log.
//!
//! It works with a silent endpoint (`WINMAC_SILENT_AUDIO=1`) too, and there
//! also looks at what the title wrote: stretches of exact zeros between loud
//! samples are gaps one would have heard.
//!
//! Everything here is a counter in an atomic: nothing the audio threads call
//! blocks, and with the switch off each call is one test of a flag.

#![cfg_attr(not(windows), allow(dead_code))]

use std::cell::Cell;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock, TryLockError};
use std::time::{Duration, Instant};

/// The switch.
pub(crate) const SWITCH: &str = "WINMAC_AUDIO_WATCH";

/// One of the mixer's blocks: 256 frames at 48 kHz.
pub(crate) const BLOCK_NS: u64 = 5_333_333;
const MS: u64 = 1_000_000;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os(SWITCH).is_some_and(|v| v == "1");
        if on {
            let _ = std::thread::Builder::new().name("winmac audio watch".into()).spawn(|| {
                let mut last = Instant::now();
                loop {
                    std::thread::sleep(Duration::from_secs(5));
                    let now = Instant::now();
                    let text = report(now.duration_since(last).as_secs_f64());
                    last = now;
                    // Asked for by the switch, so it is written whatever `WINMAC_LOG` lets through.
                    if tracing::enabled!(tracing::Level::INFO) {
                        tracing::info!("audio watch: {text}");
                    } else {
                        eprintln!("winmac audio watch: {text}");
                    }
                }
            });
        }
        on
    })
}

/// Nanoseconds since the first call, never 0 (which means "no time taken").
pub(crate) fn now() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_nanos() as u64 + 1
}

/// The time where the watch is on, 0 otherwise.
pub(crate) fn stamp() -> u64 {
    if on() { now() } else { 0 }
}

/// How often something happened, how long it took in all and at most, and
/// how often it ran past each of three limits.
struct Span {
    n: AtomicU64,
    sum: AtomicU64,
    max: AtomicU64,
    late: [AtomicU64; 3],
    limits: [u64; 3],
}

/// What a [`Span`] counted since it was last taken, in milliseconds.
struct Taken {
    n: u64,
    sum: f64,
    max: f64,
    late: [u64; 3],
}

impl Span {
    const fn new(limits: [u64; 3]) -> Self {
        Self {
            n: AtomicU64::new(0),
            sum: AtomicU64::new(0),
            max: AtomicU64::new(0),
            late: [const { AtomicU64::new(0) }; 3],
            limits,
        }
    }

    fn add(&self, ns: u64) {
        self.n.fetch_add(1, Relaxed);
        self.sum.fetch_add(ns, Relaxed);
        self.max.fetch_max(ns, Relaxed);
        for (late, limit) in self.late.iter().zip(self.limits) {
            if ns > limit {
                late.fetch_add(1, Relaxed);
            }
        }
    }

    fn take(&self) -> Taken {
        Taken {
            n: self.n.swap(0, Relaxed),
            sum: self.sum.swap(0, Relaxed) as f64 / 1e6,
            max: self.max.swap(0, Relaxed) as f64 / 1e6,
            late: std::array::from_fn(|i| self.late[i].swap(0, Relaxed)),
        }
    }
}

impl Taken {
    fn late(&self) -> String {
        format!("{}/{}/{}", self.late[0], self.late[1], self.late[2])
    }
}

// The mixer.

/// A gap is worth a time of its own from here on: three blocks.
const EVENT_NS: u64 = 3 * BLOCK_NS;
/// What an output that buffers this much would have run dry on.
const CUSHIONS_MS: [u64; 5] = [5, 10, 20, 30, 50];

static MIXER_LAST: AtomicU64 = AtomicU64::new(0);
static MIXER_GAPS: Span = Span::new([12 * MS, 16 * MS, 24 * MS]);
/// When a buffer of `CUSHIONS_MS[i]` runs dry if no further block comes.
static DUE: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
static DRY: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
static LOST: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// Where a thread of the title's spent its time since its last block.
#[derive(Clone, Copy, Default)]
struct Spent {
    /// In a call of ours, waiting or working.
    ours: u64,
    /// Waiting for an event, a condition or a sleep, and for one of its own
    /// locks: known only where `WINMAC_FRAME_WAITS=1` (and `_LOCKS=1`) hook
    /// these calls.
    waits: u64,
    locks: u64,
    /// Of `ours`, by [`Shared`].
    parts: [u64; PARTS],
}

/// Long gaps: when they ended, how long they were, and how that was spent.
static EVENTS: Mutex<Vec<(u64, u64, Spent)>> = Mutex::new(Vec::new());

thread_local! {
    static SPENT: Cell<Spent> = const { Cell::new(Spent { ours: 0, waits: 0, locks: 0, parts: [0; PARTS] }) };
}

fn spent(add: impl FnOnce(&mut Spent)) {
    SPENT.with(|s| {
        let mut spent = s.get();
        add(&mut spent);
        s.set(spent);
    });
}

/// Counts a call of ours one of the title's audio threads makes, until dropped.
pub(crate) struct Ours(u64);

impl Ours {
    pub(crate) fn enter() -> Self {
        Self(stamp())
    }
}

impl Drop for Ours {
    fn drop(&mut self) {
        if self.0 != 0 {
            let took = now().saturating_sub(self.0);
            spent(|s| s.ours += took);
        }
    }
}

/// `frame_waits` timed one of the title's own waits on this thread.
pub(crate) fn waited(on_a_lock: bool, ns: u64) {
    if on() {
        spent(|s| if on_a_lock { s.locks += ns } else { s.waits += ns });
    }
}

/// The mixer starts a block (it asks for the decoders' results once a block).
pub(crate) fn mixer_block() {
    if !on() {
        return;
    }
    let now = now();
    let last = MIXER_LAST.swap(now, Relaxed);
    let spent = SPENT.with(Cell::take);
    if last != 0 && last < now {
        let gap = now - last;
        MIXER_GAPS.add(gap);
        if gap > EVENT_NS
            && let Ok(mut events) = EVENTS.try_lock()
            && events.len() < 64
        {
            events.push((now, gap, spent));
        }
    }
    for i in 0..CUSHIONS_MS.len() {
        let (due, dry) = cushion(DUE[i].load(Relaxed), now, CUSHIONS_MS[i] * MS);
        DUE[i].store(due, Relaxed);
        if dry > 0 {
            DRY[i].fetch_add(1, Relaxed);
            LOST[i].fetch_add(dry, Relaxed);
        }
    }
}

/// A buffer that holds `cushion` when full and runs dry at `due`: when it
/// runs dry with one block more, made from `now` on, and how long it has been
/// dry until `now`. What was missing is gone: playing goes on from `now`.
fn cushion(due: u64, now: u64, cushion: u64) -> (u64, u64) {
    if due == 0 {
        return (now + cushion, 0);
    }
    let dry = now.saturating_sub(due);
    let due = due.max(now) + BLOCK_NS;
    (due.min(now + cushion + BLOCK_NS), dry)
}

// The pacing thread.

static PACE: Span = Span::new([MS, 3 * MS, 8 * MS]);

/// A time-critical thread of the title slept `ns` where it asked for `ms`.
pub(crate) fn slept(ms: u32, ns: u64) {
    PACE.add(ns.saturating_sub(u64::from(ms) * MS));
}

// The locks the title's threads share with our decoders.

#[derive(Clone, Copy)]
pub(crate) enum Shared {
    /// `apu`: queued commands and results.
    Results,
    /// `audio`: one XMA voice.
    Voice,
    /// `audio`: the APU heap.
    Heap,
    /// `audio`: the coprocessor's messages.
    Messages,
    /// No locks, but the parts of what we do for an XMA voice ([`timed`]):
    /// memory made and freed for it, the decoder woken, a frame read from the
    /// title's memory and a block written there, and the decoding itself. A
    /// thread that stands still does so in one of them: in `Decode`, which
    /// only computes, it lost its core; in `Read` or `Write` it waited for a
    /// page (`Read` also makes a small block for the frame).
    Memory,
    Wake,
    Read,
    Write,
    Decode,
}

const LOCK_NAMES: [&str; 4] = ["results", "voice", "heap", "messages"];
const PART_NAMES: [&str; 5] = ["memory", "wake", "read", "write", "decode"];
const PARTS: usize = LOCK_NAMES.len() + PART_NAMES.len();

static LOCKS: [Span; PARTS] = [const { Span::new([MS / 10, MS, BLOCK_NS]) }; PARTS];

/// Counts `ns` for `what`, and for the calling thread's block.
fn took(what: Shared, ns: u64) {
    LOCKS[what as usize].add(ns);
    spent(|s| s.parts[what as usize] += ns);
}

/// Counts how long `f` takes, each time.
pub(crate) fn timed<R>(what: Shared, f: impl FnOnce() -> R) -> R {
    if !on() {
        return f();
    }
    let start = now();
    let result = f();
    took(what, now().saturating_sub(start));
    result
}

/// Takes a lock with `wait`, counting the time that takes where `at_once`, which
/// does not wait, cannot have it.
pub(crate) fn wait_for<G>(which: Shared, at_once: impl FnOnce() -> Option<G>, wait: impl FnOnce() -> G) -> G {
    if !on() {
        return wait();
    }
    if let Some(guard) = at_once() {
        return guard;
    }
    let start = now();
    let guard = wait();
    took(which, now() - start);
    guard
}

/// Locks `mutex` for a call of the title's, counting the time it waits for
/// whoever holds it.
pub(crate) fn lock<'a, T>(mutex: &'a Mutex<T>, which: Shared) -> MutexGuard<'a, T> {
    let at_once = || match mutex.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    };
    wait_for(which, at_once, || mutex.lock().unwrap_or_else(|e| e.into_inner()))
}

// The Opus decoders.

static OPUS_WAIT: Span = Span::new([MS, BLOCK_NS, 2 * BLOCK_NS]);
static OPUS_DONE: Span = Span::new([BLOCK_NS, 2 * BLOCK_NS, 3 * BLOCK_NS]);

/// A worker takes up a command queued at `queued` (a [`stamp`]).
pub(crate) fn opus_started(queued: u64) {
    if queued != 0 {
        OPUS_WAIT.add(now().saturating_sub(queued));
    }
}

static OPUS_BAD: AtomicU64 = AtomicU64::new(0);

/// The result of a command queued at `queued` is there, and is an error or not.
pub(crate) fn opus_done(queued: u64, bad: bool) {
    if queued != 0 {
        OPUS_DONE.add(now().saturating_sub(queued));
        OPUS_BAD.fetch_add(u64::from(bad), Relaxed);
    }
}

// The XMA decoder.

static XMA_PASS: Span = Span::new([MS, BLOCK_NS, 2 * BLOCK_NS]);
static XMA_PASS_GAP: Span = Span::new([3 * MS, BLOCK_NS, 2 * BLOCK_NS]);
static XMA_VOICES: AtomicU32 = AtomicU32::new(0);
static XMA_FIRST: Span = Span::new([MS, BLOCK_NS, 2 * BLOCK_NS]);
static XMA_FULL: Span = Span::new([MS, BLOCK_NS, 2 * BLOCK_NS]);
static XMA_DRY: Span = Span::new([MS, BLOCK_NS, 2 * BLOCK_NS]);
static XMA_TAKES: AtomicU64 = AtomicU64::new(0);
static XMA_SHORT: AtomicU64 = AtomicU64::new(0);
static XMA_RING_MIN: AtomicU32 = AtomicU32::new(u32::MAX);

/// One voice's ring, as the title's reads and the decoder's writes meet.
pub(crate) struct Ring {
    /// Since when the voice is on, before its first block; since when the
    /// ring has had room, and since when it has been empty.
    begun: u64,
    room: u64,
    empty: u64,
}

impl Ring {
    /// The ring of a voice the title just enabled.
    pub(crate) fn new() -> Self {
        Self { begun: stamp(), room: 0, empty: 0 }
    }

    /// The title took `taken` of the `had` blocks in a ring of `size` blocks;
    /// `ended`: no more will come.
    pub(crate) fn taken(&mut self, taken: u32, had: u32, size: u32, ended: bool) {
        if !on() || taken == 0 {
            return;
        }
        XMA_TAKES.fetch_add(1, Relaxed);
        XMA_RING_MIN.fetch_min(size, Relaxed);
        if ended {
            return;
        }
        let now = now();
        if self.room == 0 {
            self.room = now;
        }
        if had <= taken && self.empty == 0 {
            self.empty = now;
        }
        if had < taken {
            XMA_SHORT.fetch_add(1, Relaxed);
        }
    }

    /// The decoder wrote a block, after which the ring was full or not.
    pub(crate) fn written(&mut self, full: bool) {
        if self.begun != 0 {
            XMA_FIRST.add(now().saturating_sub(self.begun));
            self.begun = 0;
        }
        if self.empty != 0 {
            XMA_DRY.add(now().saturating_sub(self.empty));
            self.empty = 0;
        }
        if full && self.room != 0 {
            XMA_FULL.add(now().saturating_sub(self.room));
            self.room = 0;
        }
    }

    /// The voice's input ran out: an empty ring is not late any more.
    pub(crate) fn ended(&mut self) {
        (self.room, self.empty) = (0, 0);
    }
}

// Seams: where a voice's sound may have a gap that no thread was late for.

/// What a voice the title enables goes on from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Start {
    /// Nothing: a new sound, as far as we can tell.
    New,
    /// The place it stopped at.
    Same,
    /// That place, its input having moved by whole packets.
    Moved,
    /// New input, the last having run out.
    Fed,
    /// Another place, with the memory for the overlap as it was left.
    Jumped,
    /// What another context left there.
    Carried,
}

static XMA_STARTS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
/// Of these, those of a voice that was on, and the new ones that drop no
/// samples: a sound begins with some to drop.
static XMA_AGAIN: AtomicU64 = AtomicU64::new(0);
static XMA_NO_SKIP: AtomicU64 = AtomicU64::new(0);
/// Voices switched off with all their input used up and samples of it not in
/// the ring yet, and how many samples per channel.
static XMA_LEFT: AtomicU64 = AtomicU64::new(0);
static XMA_LEFT_SAMPLES: AtomicU64 = AtomicU64::new(0);
static XMA_PASSED_OVER: AtomicU64 = AtomicU64::new(0);
/// Samples per channel decoded, not taken yet, and dropped by a start that
/// went on from there.
static XMA_DROPPED: AtomicU64 = AtomicU64::new(0);
static XMA_PADDED: AtomicU64 = AtomicU64::new(0);
static XMA_PAD_SAMPLES: AtomicU64 = AtomicU64::new(0);
static XMA_CUT: AtomicU64 = AtomicU64::new(0);
static XMA_BAD: AtomicU64 = AtomicU64::new(0);

/// The title enables a voice, which was on already or not, with `skip`
/// samples to drop.
pub(crate) fn xma_started(from: Start, already: bool, skip: usize, dropped: usize) {
    if on() {
        XMA_STARTS[from as usize].fetch_add(1, Relaxed);
        XMA_AGAIN.fetch_add(u64::from(already), Relaxed);
        XMA_NO_SKIP.fetch_add(u64::from(from == Start::New && skip == 0), Relaxed);
        XMA_DROPPED.fetch_add(dropped as u64, Relaxed);
    }
}

/// The title filled an input again before the other one was read, and it is
/// read first.
pub(crate) fn xma_passed_over() {
    if on() {
        XMA_PASSED_OVER.fetch_add(1, Relaxed);
    }
}

/// The title switches a voice off that has no input left, with `samples` per
/// channel of it decoded and not in the ring.
pub(crate) fn xma_left(samples: usize) {
    if on() && samples > 0 {
        XMA_LEFT.fetch_add(1, Relaxed);
        XMA_LEFT_SAMPLES.fetch_add(samples as u64, Relaxed);
    }
}

/// A block went to the title with its last `samples` silent, though the
/// voice's input goes on.
pub(crate) fn xma_padded(samples: usize) {
    if on() {
        XMA_PADDED.fetch_add(1, Relaxed);
        XMA_PAD_SAMPLES.fetch_add(samples as u64, Relaxed);
    }
}

/// An input ended without the whole of the frame it was read at.
pub(crate) fn xma_cut() {
    if on() {
        XMA_CUT.fetch_add(1, Relaxed);
    }
}

/// A frame did not decode.
pub(crate) fn xma_bad() {
    if on() {
        XMA_BAD.fetch_add(1, Relaxed);
    }
}

static XMA_LAST: AtomicU64 = AtomicU64::new(0);

/// The decoder went over `voices` enabled voices from `start` on.
pub(crate) fn xma_pass(start: u64, voices: u32) {
    if start == 0 {
        return;
    }
    // Without a voice the decoder sleeps, and the next pass is not late.
    let last = XMA_LAST.swap(if voices > 0 { start } else { 0 }, Relaxed);
    if voices > 0 {
        XMA_PASS.add(now().saturating_sub(start));
        XMA_VOICES.fetch_max(voices, Relaxed);
        if last != 0 {
            XMA_PASS_GAP.add(start.saturating_sub(last));
        }
    }
}

// The convolutions.

static DSP_CALL: Span = Span::new([MS / 10, MS, BLOCK_NS]);
static DSP_DONE: Span = Span::new([BLOCK_NS, 2 * BLOCK_NS, 3 * BLOCK_NS]);

/// The title's call that hands over a block, entered at `start`, returns.
pub(crate) fn dsp_call(start: u64) {
    if start != 0 {
        DSP_CALL.add(now().saturating_sub(start));
    }
}

/// The worker finished a block handed over at `queued`.
pub(crate) fn dsp_done(queued: u64) {
    if queued != 0 {
        DSP_DONE.add(now().saturating_sub(queued));
    }
}

// The silent endpoint: periods of 10 ms.

static TICK: Span = Span::new([MS, 5 * MS, 10 * MS]);
static ANSWER: Span = Span::new([2 * MS, 5 * MS, 10 * MS]);
static TICK_AT: AtomicU64 = AtomicU64::new(0);
static MISSED: AtomicU64 = AtomicU64::new(0);

/// The endpoint asks for a period, `late` after it was due.
pub(crate) fn asked(late: Duration) {
    if on() {
        TICK.add(late.as_nanos() as u64);
        if TICK_AT.swap(now(), Relaxed) != 0 {
            MISSED.fetch_add(1, Relaxed);
        }
    }
}

/// The title delivered the period.
pub(crate) fn delivered() {
    if on() {
        let asked = TICK_AT.swap(0, Relaxed);
        if asked != 0 {
            ANSWER.add(now().saturating_sub(asked));
        }
    }
}

static HOLES: AtomicU64 = AtomicU64::new(0);
static HOLE_SAMPLES: AtomicU64 = AtomicU64::new(0);
static HOLE_MAX: AtomicU64 = AtomicU64::new(0);
static REPEATS: AtomicU64 = AtomicU64::new(0);
static CLICKS: AtomicU64 = AtomicU64::new(0);
static PERIODS: AtomicU64 = AtomicU64::new(0);
static LOUDEST: AtomicU32 = AtomicU32::new(0);

/// Zeros in a row that are a gap and not the wave passing through zero, and
/// where they are a pause of the title's own: 1 ms and half a second.
const HOLE: u32 = 48;
const PAUSE: u32 = 24_000;
/// The edge of a gap: sound that ends of itself has faded below this.
const EDGE: f32 = 1e-3;

/// What one channel of the output held so far.
#[derive(Default)]
pub(crate) struct Listener {
    /// Zeros in a row, and the last sample before them.
    zeros: u32,
    edge: f32,
    /// The last sample and the mean step between samples.
    last: f32,
    step: f32,
    /// The last period's sum, to find a period played twice.
    sum: u64,
    heard: bool,
}

/// What a [`Listener`] found in one period.
#[derive(Default, PartialEq, Debug)]
pub(crate) struct Heard {
    pub(crate) holes: u32,
    pub(crate) hole_samples: u32,
    pub(crate) hole_max: u32,
    pub(crate) repeats: u32,
    pub(crate) clicks: u32,
    pub(crate) peak: f32,
}

impl Listener {
    /// Goes over one period of one channel.
    pub(crate) fn period(&mut self, samples: &[f32]) -> Heard {
        let mut heard = Heard::default();
        let mut sum = 0xcbf2_9ce4_8422_2325u64;
        for &x in samples {
            sum = (sum ^ u64::from(x.to_bits())).wrapping_mul(0x100_0000_01b3);
            heard.peak = heard.peak.max(x.abs());
            if x == 0.0 {
                if self.zeros == 0 {
                    self.edge = self.last;
                }
                self.zeros = self.zeros.saturating_add(1);
            } else {
                if self.zeros >= HOLE
                    && self.zeros < PAUSE
                    && (self.edge.abs() > EDGE || x.abs() > EDGE)
                    && self.heard
                {
                    heard.holes += 1;
                    heard.hole_samples += self.zeros;
                    heard.hole_max = heard.hole_max.max(self.zeros);
                } else if self.zeros < HOLE {
                    // A step far above the ones around it is a click.
                    let step = (x - self.last).abs();
                    if self.heard && step > 0.05 && step > 24.0 * self.step {
                        heard.clicks += 1;
                    }
                    self.step += (step - self.step) / 64.0;
                }
                self.zeros = 0;
                self.heard = true;
            }
            self.last = x;
        }
        if heard.peak > EDGE && sum == self.sum {
            heard.repeats = 1;
        }
        self.sum = sum;
        heard
    }
}

/// A period of one of the front channels, as the title wrote it.
pub(crate) fn heard(listener: &mut Listener, samples: &[f32]) {
    let heard = listener.period(samples);
    PERIODS.fetch_add(1, Relaxed);
    HOLES.fetch_add(u64::from(heard.holes), Relaxed);
    HOLE_SAMPLES.fetch_add(u64::from(heard.hole_samples), Relaxed);
    HOLE_MAX.fetch_max(u64::from(heard.hole_max), Relaxed);
    REPEATS.fetch_add(u64::from(heard.repeats), Relaxed);
    CLICKS.fetch_add(u64::from(heard.clicks), Relaxed);
    LOUDEST.fetch_max((heard.peak * 1e4) as u32, Relaxed);
}

/// The line for the last `seconds`. Times are milliseconds; `a/b/c` after
/// `late` are how often a time ran past three limits.
fn report(seconds: f64) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(1024);
    let end = now();
    let g = MIXER_GAPS.take();
    let want = seconds * 1e9 / BLOCK_NS as f64;
    let _ = write!(
        out,
        "{seconds:.2} s; mixer {:.1} blocks/s, {:.0} missing, longest gap {:.1}, late(12/16/24) {}",
        g.n as f64 / seconds,
        if g.n == 0 { 0.0 } else { (want - g.n as f64).max(0.0) },
        g.max,
        g.late()
    );
    let dry: [u64; 5] = std::array::from_fn(|i| DRY[i].swap(0, Relaxed));
    let lost: [u64; 5] = std::array::from_fn(|i| LOST[i].swap(0, Relaxed));
    let _ = write!(out, "; would run dry with a cushion of");
    for i in 0..CUSHIONS_MS.len() {
        let _ = write!(out, " {} ms: {} ({:.0})", CUSHIONS_MS[i], dry[i], lost[i] as f64 / 1e6);
    }
    let p = PACE.take();
    let _ = write!(
        out,
        "; pace {:.0} sleeps/s, over by {:.2} on average, {:.1} at most, late(1/3/8) {}",
        p.n as f64 / seconds,
        p.sum / p.n.max(1) as f64,
        p.max,
        p.late()
    );
    let (w, d) = (OPUS_WAIT.take(), OPUS_DONE.take());
    let _ = write!(
        out,
        "; opus {:.0}/s, start after {:.2} on average, {:.1} at most, late(1/5/11) {}, done after {:.2}, {:.1} at most, late(5/11/16) {}, bad {}",
        d.n as f64 / seconds,
        w.sum / w.n.max(1) as f64,
        w.max,
        w.late(),
        d.sum / d.n.max(1) as f64,
        d.max,
        d.late(),
        OPUS_BAD.swap(0, Relaxed)
    );
    let (a, b, f, e) = (XMA_PASS.take(), XMA_PASS_GAP.take(), XMA_FULL.take(), XMA_DRY.take());
    let first = XMA_FIRST.take();
    let ring = XMA_RING_MIN.swap(u32::MAX, Relaxed);
    let _ = write!(
        out,
        "; xma {} voices, {:.0} passes/s of {:.2}, {:.1} at most, {:.1} apart at most, late(3/5/11) {}; first block {} times, after {:.2}, {:.1} at most, late(1/5/11) {}; taken {:.0}/s from rings of {}+, full again after {:.2}, {:.1} at most, late(1/5/11) {}, empty {} times, for {:.1} at most, late(1/5/11) {}, short {}",
        XMA_VOICES.swap(0, Relaxed),
        a.n as f64 / seconds,
        a.sum / a.n.max(1) as f64,
        a.max,
        b.max,
        b.late(),
        first.n,
        first.sum / first.n.max(1) as f64,
        first.max,
        first.late(),
        XMA_TAKES.swap(0, Relaxed) as f64 / seconds,
        if ring == u32::MAX { 0 } else { ring },
        f.sum / f.n.max(1) as f64,
        f.max,
        f.late(),
        e.n,
        e.max,
        e.late(),
        XMA_SHORT.swap(0, Relaxed)
    );
    let starts: [u64; 6] = std::array::from_fn(|i| XMA_STARTS[i].swap(0, Relaxed));
    let _ = write!(
        out,
        "; xma seams: started {} ({} while on): new {} ({} without a skip), where it stopped {}, there after a move {}, with new input {}, at another place {}, from another context {}, dropped there {} samples; left behind {} times ({} samples), inputs passed over {}; blocks padded {} ({} samples), frames cut {}, bad {}",
        starts.iter().sum::<u64>(),
        XMA_AGAIN.swap(0, Relaxed),
        starts[0],
        XMA_NO_SKIP.swap(0, Relaxed),
        starts[1],
        starts[2],
        starts[3],
        starts[4],
        starts[5],
        XMA_DROPPED.swap(0, Relaxed),
        XMA_LEFT.swap(0, Relaxed),
        XMA_LEFT_SAMPLES.swap(0, Relaxed),
        XMA_PASSED_OVER.swap(0, Relaxed),
        XMA_PADDED.swap(0, Relaxed),
        XMA_PAD_SAMPLES.swap(0, Relaxed),
        XMA_CUT.swap(0, Relaxed),
        XMA_BAD.swap(0, Relaxed)
    );
    let (c, d) = (DSP_CALL.take(), DSP_DONE.take());
    let _ = write!(
        out,
        "; dsp {:.0}/s, {:.1} ms/s in the title's calls, {:.2} at most",
        c.n as f64 / seconds,
        c.sum / seconds,
        c.max
    );
    if d.n > 0 {
        let _ = write!(out, ", done after {:.2}, {:.1} at most, late(5/11/16) {}", d.sum / d.n as f64, d.max, d.late());
    }
    let _ = write!(out, "; waits for our locks");
    for (i, (name, lock)) in LOCK_NAMES.iter().chain(&PART_NAMES).zip(&LOCKS).enumerate() {
        let l = lock.take();
        if i == LOCK_NAMES.len() {
            let _ = write!(out, "; xma parts");
        }
        let _ = write!(out, " {name} {} ({:.2} ms, {:.2} at most, {} past 5)", l.n, l.sum, l.max, l.late[2]);
    }
    let (t, a) = (TICK.take(), ANSWER.take());
    if t.n > 0 {
        let _ = write!(
            out,
            "; output {:.0} periods/s, asked {:.1} late at most, late(1/5/10) {}, answered after {:.2}, {:.1} at most, late(2/5/10) {}, missed {}",
            t.n as f64 / seconds,
            t.max,
            t.late(),
            a.sum / a.n.max(1) as f64,
            a.max,
            a.late(),
            MISSED.swap(0, Relaxed)
        );
    }
    let periods = PERIODS.swap(0, Relaxed);
    if periods > 0 {
        let _ = write!(
            out,
            "; heard: holes {} ({:.1} ms, longest {:.1}), periods twice {}, clicks {}, peak {:.3}",
            HOLES.swap(0, Relaxed),
            HOLE_SAMPLES.swap(0, Relaxed) as f64 / 48.0,
            HOLE_MAX.swap(0, Relaxed) as f64 / 48.0,
            REPEATS.swap(0, Relaxed),
            CLICKS.swap(0, Relaxed),
            f64::from(LOUDEST.swap(0, Relaxed)) / 1e4
        );
    }
    let mut events = std::mem::take(&mut *EVENTS.lock().unwrap_or_else(|e| e.into_inner()));
    if !events.is_empty() {
        events.sort_by_key(|e| std::cmp::Reverse(e.1));
        let _ = write!(out, "; longest gaps");
        for (at, gap, spent) in events.iter().take(6) {
            let _ = write!(
                out,
                " {:.1} ({:.2} s ago: {:.1} in our calls",
                *gap as f64 / 1e6,
                end.saturating_sub(*at) as f64 / 1e9,
                spent.ours as f64 / 1e6
            );
            if let Some((name, ns)) = LOCK_NAMES.iter().chain(&PART_NAMES).zip(spent.parts).max_by_key(|p| p.1)
                && ns > MS
            {
                let _ = write!(out, ", {name} {:.1}", ns as f64 / 1e6);
            }
            if spent.waits + spent.locks > 0 {
                let _ = write!(
                    out,
                    ", {:.1} waiting, {:.1} at locks",
                    spent.waits as f64 / 1e6,
                    spent.locks as f64 / 1e6
                );
            }
            out.push(')');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_unless_asked_for() {
        let asked = std::env::var_os(SWITCH).is_some_and(|v| v == "1");
        assert_eq!(on(), asked);
        assert_eq!(stamp() != 0, asked);
    }

    /// A buffer of 10 ms under a mixer that keeps its pace never runs dry; a
    /// pause of 20 ms drains it for what it lacks, and playing goes on.
    #[test]
    fn a_cushion_runs_dry_for_what_it_lacks() {
        let full = 10 * MS;
        let (mut due, _) = cushion(0, 1, full);
        assert_eq!(due, 1 + full);
        let mut now = 1;
        for _ in 0..100 {
            now += BLOCK_NS;
            let (next, dry) = cushion(due, now, full);
            assert_eq!(dry, 0);
            due = next;
        }
        // Blocks made faster than they play do not fill it past its size.
        for _ in 0..10 {
            due = cushion(due, now, full).0;
        }
        assert_eq!(due, now + full + BLOCK_NS);
        now += 20 * MS;
        let (next, dry) = cushion(due, now, full);
        assert_eq!(dry, 20 * MS - full - BLOCK_NS);
        assert_eq!(next, now + BLOCK_NS);
    }

    #[test]
    fn spans_count_past_their_limits() {
        static S: Span = Span::new([10, 20, 30]);
        for ns in [5, 15, 25, 35] {
            S.add(ns);
        }
        let t = S.take();
        assert_eq!((t.n, t.late), (4, [3, 2, 1]));
        assert!((t.sum - 80e-6).abs() < 1e-12 && (t.max - 35e-6).abs() < 1e-12);
        assert_eq!(S.take().n, 0);
    }

    fn tone(from: usize, n: usize) -> Vec<f32> {
        (from..from + n).map(|i| 0.3 * (i as f32 * 0.057 + 0.4).sin()).collect()
    }

    #[test]
    fn a_hole_between_loud_samples_is_heard() {
        let mut l = Listener::default();
        // Silence before the first sound is no gap.
        assert_eq!(l.period(&[0.0; 480]), Heard::default());
        assert_eq!(l.period(&tone(0, 480)).holes, 0);
        // The last 5 ms of a period and the first 1 ms of the next.
        let mut a = tone(480, 480);
        a[240..].fill(0.0);
        let mut b = tone(960, 480);
        b[..48].fill(0.0);
        assert_eq!(l.period(&a).holes, 0, "not over yet");
        let h = l.period(&b);
        assert_eq!((h.holes, h.hole_samples, h.hole_max), (1, 288, 288));
        assert_eq!(l.period(&tone(1440, 480)).holes, 0);
        // A few zeros are the wave's own.
        let mut c = tone(1920, 480);
        c[100..120].fill(0.0);
        assert_eq!(l.period(&c).holes, 0);
    }

    #[test]
    fn sound_that_fades_out_leaves_no_hole() {
        let mut l = Listener::default();
        let mut a = tone(0, 480);
        for (i, x) in a.iter_mut().enumerate() {
            *x *= (-(i as f32) / 30.0).exp();
        }
        l.period(&a);
        l.period(&[0.0; 480]);
        let mut b = tone(0, 480);
        for (i, x) in b.iter_mut().enumerate() {
            *x *= (i as f32 / 48_000.0).min(1.0);
        }
        assert_eq!(l.period(&b).holes, 0);
    }

    #[test]
    fn a_period_played_twice_and_a_jump_are_heard() {
        let mut l = Listener::default();
        let a = tone(0, 480);
        assert_eq!(l.period(&a).repeats, 0);
        assert_eq!(l.period(&a).repeats, 1);
        // Silence twice is only silence.
        l.period(&[0.0; 480]);
        assert_eq!(l.period(&[0.0; 480]).repeats, 0);
        let mut l = Listener::default();
        assert_eq!(l.period(&tone(0, 480)).clicks, 0);
        assert_eq!(l.period(&tone(480, 480)).clicks, 0);
        let mut c = tone(960, 480);
        for x in &mut c[200..] {
            *x = -*x + 0.5;
        }
        assert_eq!(l.period(&c).clicks, 1);
    }

    #[test]
    fn the_line_has_every_part() {
        PACE.add(MS);
        XMA_DRY.add(BLOCK_NS + 1);
        timed(Shared::Memory, || ());
        let mut parts = [0; PARTS];
        parts[Shared::Memory as usize] = 7 * MS;
        EVENTS.lock().unwrap().push((1, 20 * MS, Spent { ours: 8 * MS, waits: 12 * MS, locks: 0, parts }));
        let line = report(5.0);
        println!("audio watch: {line}");
        for part in ["mixer", "cushion", "pace", "opus", "xma", "dsp", "locks results", "parts memory", "decode", "20.0", "8.0 in our calls, memory 7.0, 12.0 waiting"] {
            assert!(line.contains(part), "{part} in {line}");
        }
    }
}
