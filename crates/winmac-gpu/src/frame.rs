//! Frame pacing: the title sets a frame interval and waits for each frame
//! to begin. Ours is a clock started by the first interval set, ticking
//! once per interval; the token is the frame number. Each event kind
//! (origin, vblank, flip) happens once per tick, so two waits for the same
//! kind never end on the same tick: the title polls the origin
//! with "token on time-out" (starting its next frame at once) and is paced
//! by a blocking wait for the flip before each present.
//!
//! shortcut: event offsets are ignored (every event is at the tick); tie
//! the clock to presentation if a title paces by them.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::object::{HRESULT, S_FALSE, S_OK, This};

/// What a wait returns when its time is up first.
const TIMEOUT: HRESULT = S_FALSE;
/// The frame-origin event: the one that starts frames and makes tokens.
const ORIGIN: u32 = 0;
/// The flip event: the one a present waits for.
const FLIP: u32 = 2;
/// Make the frame's token even if the wait times out (the title starts the
/// frame early).
const TOKEN_ON_TIMEOUT: u32 = 2;
const SIXTIETH: Duration = Duration::from_micros(16_667);

struct Clock {
    start: Instant,
    interval: Duration,
    /// The title's interval; `interval` is another one while `WINMAC_FRAME_HZ` counts.
    own: Duration,
    /// The tick number at `start` (ticks go on across interval changes).
    first: u64,
}

static CLOCK: Mutex<Option<Clock>> = Mutex::new(None);
static FRAME: AtomicU64 = AtomicU64::new(0);

fn clock() -> std::sync::MutexGuard<'static, Option<Clock>> {
    CLOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// mac: tests: held by [`tests`]' tick-timing test and by every D3D12 host
/// test in `shadow::copy_back_bench` (two keep a title thread writing flat
/// out), so none of them makes a wait miss its tick.
#[cfg(test)]
pub(crate) fn timing_tests() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Ticks a second for `WINMAC_FRAME_HZ=max`: more than any screen shows, and still a tick, so that no
/// wait of the title's turns into a loop without a pause.
const MOST_HZ: u32 = 240;

/// The interval a value of `WINMAC_FRAME_HZ` asks for: `<n>` ticks a second, or `max`. `None` for the
/// title's own.
fn asked_interval(hz: Option<&str>) -> Option<Duration> {
    let hz = hz.map(str::trim)?;
    let hz = if hz == "max" { MOST_HZ } else { hz.parse().ok()? };
    Duration::from_secs(1).checked_div(hz).filter(|interval| !interval.is_zero())
}

/// `WINMAC_FRAME_HZ=<n>` or `max` gives the frame clock another rate than the title asks for. A
/// faster one counts while the world is on the screen ([`pace`]): menus and loading keep the title's
/// rate. `WINMAC_FRAME_HZ_NOW=1`: from the first frame on. Unset, the title's interval.
fn asked() -> Option<(Duration, bool)> {
    static ASKED: std::sync::OnceLock<Option<(Duration, bool)>> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| Some((asked_interval(std::env::var("WINMAC_FRAME_HZ").ok().as_deref())?, crate::switch::on("WINMAC_FRAME_HZ_NOW"))))
}

/// The interval a value of `WINMAC_FRAME_HZ_SHOWN` asks for: so many real and made pictures a second
/// together. The frame multiplier ([`fg_pictures`]) draws one real for every `pictures` shown, so the
/// title's own interval is `pictures` times `1 s / n`: half at 2×, a third at 3×, a quarter at 4×.
fn shown_interval(hz: Option<&str>, pictures: u32) -> Option<Duration> {
    let hz = hz.map(str::trim)?.parse().ok()?;
    Duration::from_secs(pictures.into()).checked_div(hz).filter(|interval| !interval.is_zero())
}

/// `WINMAC_FG_PICTURES`: the frame multiplier — how many shown pictures per real one at most, 2 unless
/// set to 3 or 4 (only AMD Redstone makes more than two). The Metal bridge reads the same variable.
fn fg_pictures() -> u32 {
    static N: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *N.get_or_init(|| match std::env::var("WINMAC_FG_PICTURES").ok().as_deref() {
        Some("3") => 3,
        Some("4") => 4,
        _ => 2,
    })
}

/// `WINMAC_FRAME_HZ_SHOWN=<n>`: while frame generation is on and the world on the screen, no more than
/// `n` pictures a second, the real and the made ones together. It only holds the title back: what
/// `WINMAC_FRAME_HZ` or the title itself allows still counts. Unset, there is no such limit.
fn shown() -> Option<Duration> {
    static SHOWN: std::sync::OnceLock<Option<Duration>> = std::sync::OnceLock::new();
    *SHOWN.get_or_init(|| shown_interval(std::env::var("WINMAC_FRAME_HZ_SHOWN").ok().as_deref(), fg_pictures()))
}

/// `interval`, or the longer one that the limit of `shown` pictures needs while some are `made`.
fn together(interval: Duration, shown: Option<Duration>, made: bool) -> Duration {
    shown.filter(|_| made).map_or(interval, |least| interval.max(least))
}

/// Whether pictures are made between the title's, as the bridge last said.
fn made() -> bool {
    crate::live::state(crate::live::Live::FrameGeneration).is_some_and(|(kind, _)| kind != 0)
}

/// Whether the limit of [`shown`] counts, as [`pace`] last found: with pictures [`made`], and only with
/// the world on the screen. A menu or loading gets none in between and would run at half its rate.
static SHARED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether `WINMAC_FRAME_HZ` asks for another rate.
pub fn rate_asked() -> bool {
    asked().is_some()
}

/// Where the title keeps the shortest step its timers take in a frame, 1/30 s; 0: not known. The title
/// takes that step for every shorter frame, so with more frames than that a second it runs faster than
/// the clock. The clock's rate and this step go up and down together ([`pace`]), or not at all.
static LEAST_STEP: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Says where the title's least step is (`winmac_loader::time_step::least_step`).
///
/// # Safety
/// `at` is a readable and writable, aligned `f32` of the title's that lives as long as the process.
pub unsafe fn title_least_step(at: usize) {
    LEAST_STEP.store(at, Ordering::Release);
}

/// The shortest step the title's timers take in a frame now, in seconds: what stands there, or its own
/// 1/30 where the place is not known.
pub fn least_step() -> f32 {
    match LEAST_STEP.load(Ordering::Acquire) {
        0 => 1.0 / 30.0,
        // SAFETY: `title_least_step`'s global; read as the 32 bits the title stores.
        at => f32::from_bits(unsafe { (at as *const u32).read_volatile() }),
    }
}

/// The shortest step the title gets, a rate it could have on its own.
const SHORTEST_STEP: Duration = Duration::from_micros(8_333);

/// What stands in the title's least step.
#[derive(Debug, Default, PartialEq)]
struct Least {
    /// The title's own value and ours over it.
    held: Option<(f32, f32)>,
}

impl Least {
    /// What to write over the value `found` there, if anything: with a `fast` interval the shortest step,
    /// else the title's own again. A value that is not ours is the title's; one that is no step is left.
    /// Not the interval itself: after a slow frame the clock catches up with frames shorter than that, and
    /// the title would count a whole step for each.
    fn look(&mut self, found: f32, fast: bool) -> Option<f32> {
        let own = match self.held {
            Some((own, ours)) if ours.to_bits() == found.to_bits() => own,
            _ if found > 0.0 && found <= 1.0 / 15.0 => found,
            _ => return None,
        };
        let ours = fast.then_some(SHORTEST_STEP.as_secs_f32()).filter(|&ours| ours < own);
        self.held = ours.map(|ours| (own, ours));
        let want = ours.unwrap_or(own);
        (want.to_bits() != found.to_bits()).then_some(want)
    }
}

/// Lets the title take short steps while the interval is a `fast` one, or its own least one again.
fn hold_least_step(fast: bool) {
    static HELD: Mutex<Least> = Mutex::new(Least { held: None });
    let at = LEAST_STEP.load(Ordering::Acquire);
    if at == 0 {
        return;
    }
    // SAFETY: `title_least_step`'s global; read and written as the 32 bits the title stores.
    let found = f32::from_bits(unsafe { (at as *const u32).read_volatile() });
    if let Some(want) = HELD.lock().unwrap_or_else(|e| e.into_inner()).look(found, fast) {
        // SAFETY: as above.
        unsafe { (at as *mut u32).write_volatile(want.to_bits()) };
        tracing::info!(found, want, "the title's least step");
    }
}

/// The interval that counts: the one asked for if it is no faster than the title's `own`, at once with
/// `now`, else while the `world` is on the screen.
fn interval_of(own: Duration, asked: Option<(Duration, bool)>, world: bool) -> Duration {
    asked.filter(|&(wish, now)| now || world || wish >= own).map_or(own, |(wish, _)| wish)
}

/// A frame of the world has thousands of draws, one of a menu or of loading a few hundred at most.
const WORLD_DRAWS: u64 = 1000;
/// So many frames in a row until the world counts as there, and until it counts as gone.
const WORLD_AFTER: u32 = 60;
const GONE_AFTER: u32 = 10;

/// Whether the world is on the screen, told from the draws of the frames.
#[derive(Debug, Default)]
struct World {
    there: bool,
    /// Frames in a row that say otherwise.
    against: u32,
}

impl World {
    /// The next frame, by its `draws`; whether the world is on the screen now.
    fn frame(&mut self, draws: u64) -> bool {
        self.against = if (draws >= WORLD_DRAWS) == self.there { 0 } else { self.against + 1 };
        if self.against >= if self.there { GONE_AFTER } else { WORLD_AFTER } {
            *self = World { there: !self.there, against: 0 };
        }
        self.there
    }
}

static WORLD: Mutex<World> = Mutex::new(World { there: false, against: 0 });

/// A picture while the title loads has fewer draws than this, and so has black. In 129 logs, once the world had come, the
/// pictures while loading had 16 at most, and those of the menu and of all else that stands still 77 or more, each time as the
/// mean of five seconds.
const LOADING_DRAWS: u64 = 32;
/// So many pictures in a row with more in them end loading, unless it is the world: that does it at once. The logs do not say
/// whether one among those of loading has more, and the bars would go and come back with it.
const LOADED_AFTER: u32 = 3;

/// What a picture shows, told from its draws: bits of `PresentArgs.refit` ([`refit_word`]). The bridge goes by them where the
/// title draws in another shape than 16:9 (`winmac_loader::shape`; `picture_follow` in tools/macos/metal-bridge.sh).
#[derive(Debug, Default)]
pub(crate) struct Shows {
    world: World,
    loading: bool,
    /// Pictures in a row that say otherwise.
    against: u32,
}

impl Shows {
    /// The world, for [`WORLD_AFTER`] pictures in a row.
    pub(crate) const WORLD: u64 = 1 << 1;
    /// Loading, for [`GONE_AFTER`] pictures in a row, up to the first of the world or [`LOADED_AFTER`] others.
    pub(crate) const LOADING: u64 = 1 << 2;

    /// The next picture, by its `draws`.
    pub(crate) fn frame(&mut self, draws: u64) -> u64 {
        self.against = if (draws < LOADING_DRAWS) == self.loading { 0 } else { self.against + 1 };
        if self.against >= if !self.loading { GONE_AFTER } else if draws < WORLD_DRAWS { LOADED_AFTER } else { 1 } {
            (self.loading, self.against) = (!self.loading, 0);
        }
        let loading = if self.loading { Self::LOADING } else { 0 };
        loading | if self.world.frame(draws) { Self::WORLD } else { 0 }
    }
}

/// `PresentArgs.refit`: whether the bridge is to look at the window's size again, what the picture `shows` ([`Shows`]) and which
/// of its planes hold PQ codes (`marks`, `crate::hdr`).
pub(crate) fn refit_word(look: bool, shows: u64, marks: u64) -> u64 {
    u64::from(look) | shows | marks << 8
}

/// A frame with this many draws was presented: the clock's rate for the next ones (`WINMAC_FRAME_HZ`,
/// `WINMAC_FRAME_HZ_SHOWN`).
/// `ready`: what is counted in frames after the start is over (`metal::memory`, the sweep of unused
/// memory), so a faster clock cannot shorten it.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn pace(draws: u64, ready: bool) {
    if asked().is_none() && shown().is_none() {
        return;
    }
    let world = WORLD.lock().unwrap_or_else(|e| e.into_inner()).frame(draws);
    let mut clock = clock();
    let Some(c) = clock.as_mut() else { return };
    let made = made() && world;
    SHARED.store(made, Ordering::Relaxed);
    let interval = together(interval_of(c.own, known(c.own), world && ready), shown(), made);
    hold_least_step(interval < c.own);
    if let Some(least) = shown().filter(|_| made) {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::info!(?least, "real and made pictures together have a limit"));
    }
    if interval != c.interval {
        let what = if interval == c.own {
            "the title's own again"
        } else if interval < c.interval {
            "raised"
        } else {
            "longer, for the made pictures"
        };
        tracing::info!(?interval, own = ?c.own, draws, "frame interval {what}");
        *c = Clock { start: Instant::now(), interval, own: c.own, first: handed_out() };
    }
}

/// What is asked for, as far as it can be had: no faster rate than the title's `own` without its least step.
fn known(own: Duration) -> Option<(Duration, bool)> {
    asked().filter(|&(wish, _)| wish >= own || LEAST_STEP.load(Ordering::Acquire) != 0)
}

/// The last tick handed out: a new interval starts from now, after it.
fn handed_out() -> u64 {
    LAST.iter().map(|t| t.load(Ordering::Relaxed)).max().unwrap_or(0)
}

/// Device method: a frame every `length` microseconds. The period is how
/// many intervals a frame may take to reach the display (pipeline depth),
/// not part of the rate.
pub(crate) extern "system" fn set_interval(
    _: This,
    _output: This,
    length: u32,
    _period: u32,
    _flags: u32,
) -> HRESULT {
    let requested = match length {
        0 => SIXTIETH,
        us => Duration::from_micros(u64::from(us)),
    };
    let interval = together(interval_of(requested, known(requested), false), shown(), SHARED.load(Ordering::Relaxed));
    if interval != requested {
        tracing::info!(?interval, ?requested, "frame interval override");
    } else {
        tracing::info!(?interval, "frame interval");
    }
    *clock() = Some(Clock {
        start: Instant::now(),
        interval,
        own: requested,
        first: handed_out(),
    });
    S_OK
}

/// Device method: events are scheduled at every tick.
pub(crate) extern "system" fn schedule(
    _: This,
    _kind: u32,
    _offset: u32,
    _list: *const u8,
    _flags: u32,
) -> HRESULT {
    S_OK
}

/// Frames begun so far (frame waits that ended).
pub(crate) fn current() -> u64 {
    FRAME.load(Ordering::Relaxed)
}

/// The next frame, for a test of what counts by frames.
#[cfg(test)]
pub(crate) fn advance_for_test() {
    FRAME.fetch_add(1, Ordering::Relaxed);
}

/// Per event kind (origin, vblank, flip and later kinds): the last tick a
/// wait for it ended on.
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn last(kind: u32) -> &'static AtomicU64 {
    &LAST[(kind as usize).min(LAST.len() - 1)]
}

/// The tick a wait for `kind` ends on, and how long until it: the first
/// one after the last a wait for `kind` took (an event happens once per
/// tick: a wait woken a little early must not let the next one end on the
/// same tick), the latest one passed if that is later. A wait begun after
/// its tick passed (a frame slower than the interval) so ends at once, as
/// an event signalled at the tick and left signalled until a wait takes it
/// would (assumed: nothing we have says what a late wait does); waiting for
/// the next tick instead cost the cutscene's frames 0-33 ms each (4 % of
/// the frame thread, run perf3). A wait that
/// comes within `limit` takes the tick here, under the clock's lock, so two
/// threads waiting for one kind never take the same tick.
fn reanchor_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_FRAME_REANCHOR");
        if on {
            tracing::info!("WINMAC_FRAME_REANCHOR=1: late frame ticks re-anchor clock to avoid catch-up ping-pong");
        }
        on
    })
}

/// The tick a wait for `kind` that begins `elapsed` ns after the clock's start ends on, and when that is.
fn upcoming(c: &Clock, kind: u32, elapsed: u128) -> (u64, u128) {
    let interval = c.interval.as_nanos().max(1);
    let last_t = last(kind).load(Ordering::Relaxed);
    let tick = (c.first + (elapsed / interval) as u64).max(last_t + 1);
    (tick, u128::from(tick - c.first) * interval)
}

/// mac: when the last tick was that a wait for the flip took, and how far apart they are.
fn flip_tick() -> Option<(Instant, Duration)> {
    let clock = clock();
    let c = clock.as_ref()?;
    let ticks = last(FLIP).load(Ordering::Relaxed).checked_sub(c.first)?;
    Some((c.start + c.interval.checked_mul(ticks.try_into().ok()?)?, c.interval))
}

fn next_tick(kind: u32, limit: Duration) -> (u64, Duration) {
    let mut clock = clock();
    let c = clock.get_or_insert_with(|| Clock {
        start: Instant::now(),
        interval: SIXTIETH,
        own: SIXTIETH,
        first: 0,
    });
    let elapsed = c.start.elapsed().as_nanos();
    let (tick, at) = upcoming(c, kind, elapsed);
    let wait = Duration::from_nanos(at.saturating_sub(elapsed) as u64);
    if wait <= limit {
        // O3: When an ORIGIN frame arrives after its deadline (wait == 0 and elapsed > at + 4 ms),
        // re-anchor the clock to `now` so the following frame spaces evenly instead of snapping early
        // into a bimodal 16-19 ms catch-up ping-pong.
        if kind == ORIGIN && wait.is_zero() && reanchor_on() && elapsed > at + 4_000_000 {
            c.start = Instant::now();
            c.first = tick;
        }
        last(kind).fetch_max(tick, Ordering::Relaxed);
    }
    (tick, wait)
}

/// Device method: blocks until the next tick (or the time-out); an origin
/// wait then hands out the new frame's token. Other events keep the token
/// The title passes. Ticks are absolute (start plus whole intervals), so
/// lateness never accumulates.
pub(crate) extern "system" fn wait(
    _: This,
    kind: u32,
    timeout_ms: u32,
    _list: *const u8,
    flags: u32,
    token: *mut u64,
) -> HRESULT {
    let origin = kind == ORIGIN;
    let limit = Duration::from_millis(u64::from(timeout_ms));
    // The tick is only logged (diagnostics); taking it is what counts.
    #[cfg_attr(not(feature = "diagnostics"), allow(unused_variables))]
    let (tick, wait) = next_tick(kind, limit);
    if kind == FLIP && crate::anti_lag::on() && let Some((tick, apart)) = flip_tick() {
        crate::anti_lag::waits(tick, apart);
    }
    let hr = if wait > limit {
        std::thread::sleep(limit);
        TIMEOUT
    } else {
        std::thread::sleep(wait);
        S_OK
    };
    #[cfg(feature = "diagnostics")]
    {
        WAITS[0].fetch_add(1, Ordering::Relaxed);
        if hr == S_OK && wait.is_zero() {
            WAITS[1].fetch_add(1, Ordering::Relaxed);
        }
    }
    // A frame begun on a time-out takes no tick: its flip still does.
    if origin && (hr == S_OK || flags & TOKEN_ON_TIMEOUT != 0) {
        // Tokens count frames (consecutive), not ticks.
        let frame = FRAME.fetch_add(1, Ordering::Relaxed) + 1;
        crate::anti_lag::begins(frame);
        if !token.is_null() {
            // SAFETY: checked non-null; the title passes its token.
            unsafe { token.write(frame) };
        }
    }
    #[cfg(feature = "diagnostics")]
    tracing::debug!(
        kind,
        timeout_ms,
        flags,
        hr,
        tick,
        wait_us = wait.as_micros() as u64,
        frame = current(),
        "frame wait"
    );
    hr
}

/// Diagnostics: frame waits, and those that ended at once (their tick had
/// passed); presents whose flip tick was the previous present's.
#[cfg(feature = "diagnostics")]
static WAITS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
#[cfg(feature = "diagnostics")]
static PRESENT_TICK: AtomicU64 = AtomicU64::new(0);

/// Diagnostics: a frame was presented (counts presents sharing a flip tick).
#[cfg(feature = "diagnostics")]
pub(crate) fn presented() {
    let flip = LAST[2].load(Ordering::Relaxed);
    if flip != 0 && PRESENT_TICK.swap(flip, Ordering::Relaxed) == flip {
        WAITS[2].fetch_add(1, Ordering::Relaxed);
    }
}

/// Diagnostics: logs [`WAITS`] since the last call.
#[cfg(feature = "diagnostics")]
pub(crate) fn log() {
    let [waits, at_once, shared] = [0, 1, 2].map(|i| WAITS[i].swap(0, Ordering::Relaxed));
    tracing::info!("frame waits: {waits}, {at_once} of them ended at once; presents sharing a flip tick: {shared}");
}

/// Device method: no statistics are kept, so none are returned.
pub(crate) extern "system" fn statistics(
    _: This,
    _token: u64,
    _kinds: u32,
    count: *mut u32,
    _out: *mut u8,
) -> HRESULT {
    if !count.is_null() {
        // SAFETY: checked non-null.
        unsafe { count.write(0) };
    }
    S_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_frame_rate_counts_only_when_valid_and_in_the_world() {
        let own = Duration::from_micros(33_333);
        assert_eq!(asked_interval(Some("60")), Some(Duration::from_nanos(16_666_666)));
        assert_eq!(asked_interval(Some(" max ")), Some(Duration::from_secs(1) / MOST_HZ));
        for value in [None, Some(""), Some("0"), Some("invalid"), Some("1000000001")] {
            assert_eq!(asked_interval(value), None);
            for world in [false, true] {
                assert_eq!(interval_of(own, asked_interval(value).map(|i| (i, true)), world), own);
            }
        }
        let (fast, slow) = (Duration::from_millis(16), Duration::from_millis(50));
        for (wish, now, world, counts) in [
            (fast, false, false, own),
            (fast, false, true, fast),
            (fast, true, false, fast),
            (slow, false, false, slow),
            (slow, false, true, slow),
        ] {
            assert_eq!(interval_of(own, Some((wish, now)), world), counts, "{wish:?} {now} {world}");
        }
    }

    #[test]
    fn real_and_made_pictures_share_a_limit_while_some_are_made() {
        let us = Duration::from_micros;
        let (title, sixty) = (us(33_333), us(16_667));
        // 2×: 80 are 40 real ones and 40 made ones.
        assert_eq!(shown_interval(Some(" 80 "), 2), Some(Duration::from_millis(25)));
        assert_eq!(together(sixty, shown_interval(Some("80"), 2), true), Duration::from_millis(25));
        // 3×: the title draws a third, so 60 shown are 20 real ones; 4×: a quarter, 15 real ones.
        assert_eq!(shown_interval(Some("60"), 3), Some(Duration::from_millis(50)));
        assert_eq!(shown_interval(Some("60"), 4).unwrap().as_micros(), 66_666);
        // No more than the title or the other limit allows.
        assert_eq!(together(title, shown_interval(Some("80"), 2), true), title);
        // Less than the title's own rate counts too, for a slow Mac.
        assert_eq!(together(title, shown_interval(Some("50"), 2), true), Duration::from_millis(40));
        assert_eq!(together(title, shown_interval(Some("30"), 2), true).as_micros(), 66_666);
        // Nothing made, or no limit: as before.
        assert_eq!(together(sixty, shown_interval(Some("30"), 2), false), sixty);
        assert_eq!(together(sixty, None, true), sixty);
        for no in [None, Some(""), Some("0"), Some("-60"), Some("max"), Some("60 Hz")] {
            assert_eq!(shown_interval(no, 2), None, "{no:?}");
        }
    }

    #[test]
    fn the_least_step_follows_the_clock_and_comes_back() {
        let (own, ours) = (1.0 / 30.0, SHORTEST_STEP.as_secs_f32());
        let mut least = Least::default();
        assert_eq!(least.look(own, false), None, "nothing asked");
        assert_eq!(least.look(own, true), Some(ours));
        assert_eq!(least.look(ours, true), None, "it stands");
        assert_eq!(least.look(own, true), Some(ours), "the title wrote its own again");
        assert_eq!(least.look(ours, false), Some(own), "back in a menu");
        assert_eq!(least.look(own, false), None);
        // The title's own is shorter, or no step at all: left.
        for other in [0.001, 0.0, -1.0, 1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(Least::default().look(other, true), None, "{other}");
        }
    }

    #[test]
    fn the_world_is_told_from_the_draws_of_many_frames() {
        let mut world = World::default();
        let mut frames = |draws: u64, n: u32| (0..n).map(|_| world.frame(draws)).last().unwrap();
        assert!(!frames(6, 500), "a menu");
        assert!(!frames(4_000, WORLD_AFTER - 1), "one frame too few");
        assert!(!frames(6, 1) && !frames(4_000, WORLD_AFTER - 1), "a menu's frame between them: from the start again");
        assert!(frames(4_000, 1));
        assert!(frames(6, GONE_AFTER - 1), "a cut to black");
        assert!(frames(4_000, 1) && frames(6, GONE_AFTER - 1));
        assert!(!frames(6, 1), "a menu again");
        assert!(!frames(WORLD_DRAWS - 1, 500));
        assert!(frames(WORLD_DRAWS, WORLD_AFTER));
    }

    #[test]
    fn the_bridge_hears_with_every_picture_what_it_shows() {
        let mut shows = Shows::default();
        let mut pictures = |draws: u64, n: u32| (0..n).map(|_| shows.frame(draws)).last().unwrap();
        // The start, then the title's menu and its map.
        assert_eq!(pictures(4, GONE_AFTER - 1), 0);
        for draws in [0, 4, 16, 30] {
            assert_eq!(pictures(draws, 500), Shows::LOADING, "{draws}");
        }
        for draws in [77, 86, 870] {
            // Up to two among them with more in them do not have the bars go and come back.
            for n in [1, 2] {
                assert_eq!(pictures(draws, n), Shows::LOADING, "{n} of {draws}");
                assert_eq!(pictures(12, 1), Shows::LOADING, "after {n} of {draws}");
            }
            assert_eq!(pictures(draws, LOADED_AFTER), 0, "{draws}");
            assert_eq!(pictures(draws, 500), 0, "{draws}");
            assert_eq!(pictures(12, GONE_AFTER), Shows::LOADING);
        }
        assert_eq!(pictures(77, LOADED_AFTER), 0);
        // The world, whether anything of it is scaled up or not. A cut to black in it is none, nor is a menu loading.
        assert_eq!(pictures(2_700, WORLD_AFTER - 1), 0);
        assert_eq!(pictures(2_700, 1), Shows::WORLD);
        assert_eq!(pictures(3, GONE_AFTER - 1), Shows::WORLD);
        assert_eq!(pictures(2_700, 1), Shows::WORLD);
        assert_eq!(pictures(86, GONE_AFTER), 0);
        // Loading again later, and the world's first picture ends it.
        assert_eq!(pictures(11, GONE_AFTER - 1), 0);
        assert_eq!(pictures(11, 1), Shows::LOADING);
        assert_eq!(pictures(2_700, 1), 0);

        // Each has its own bits of the word, and the bridge has the same.
        for (look, shows, marks) in [(false, 0, 0), (true, Shows::WORLD, 0), (false, Shows::LOADING, 3), (true, Shows::LOADING, 2)] {
            let word = refit_word(look, shows, marks);
            assert_eq!((word & 1, word & 0xfe, word >> 8), (u64::from(look), shows, marks));
        }
        let (present, bridge) = (include_str!("metal/mod.rs"), include_str!("../../../tools/macos/metal-bridge.sh"));
        let places = [
            (present, "let shows = p.shows.frame(crate::queue::last_presented().1);"),
            (present, "refit: crate::frame::refit_word(!event_refit() && frame % REFIT == 0, shows, marks),"),
            (bridge, "enum { SHOWS_WORLD = 1 << 1, SHOWS_LOADING = 1 << 2 };"),
            (bridge, "if ((a->refit & 1) && !event_refit_on()) fit_layer();"),
            (bridge, "if (shape_asked()) picture_follow(a->texture ? OBJ(a->texture) : nil, a->overlay ? OBJ(a->overlay) : nil, a->refit);"),
            (bridge, "hdr_layer_for(a->refit >> 8);"),
        ];
        for (source, place) in places {
            assert_eq!(source.matches(place).count(), 1, "{place}");
        }
    }

    #[test]
    fn waits_end_on_ticks_and_count_frames() {
        let _timing = timing_tests();
        let null = std::ptr::null();
        // 50 ms ticks: with 2 ms ticks a thread woken a few ms late finds the
        // next tick ready, and a wait with no time-out does not time out.
        assert_eq!(set_interval(null, null, 50_000, 1, 0), S_OK);
        let mut first = 0;
        assert_eq!(wait(null, 0, 1_000, std::ptr::null(), 0, &mut first), S_OK);
        let before = Instant::now();
        let mut second = 0;
        assert_eq!(wait(null, 0, 1_000, std::ptr::null(), 0, &mut second), S_OK);
        assert!(second > first);
        // A wait that ended on its tick, not on its 1 s time-out. The
        // bound is wide because a busy CI host can wake a thread late.
        assert!(before.elapsed() < Duration::from_millis(500), "{:?}", before.elapsed());
        assert_eq!(wait(null, 0, 0, std::ptr::null(), 0, &mut second), TIMEOUT);
        // Tokens count frames, a frame started early on a time-out too.
        let mut early = 0;
        let flags = TOKEN_ON_TIMEOUT;
        assert_eq!(
            wait(null, 0, 0, std::ptr::null(), flags, &mut early),
            TIMEOUT
        );
        let mut next = 0;
        assert_eq!(wait(null, 0, 1_000, std::ptr::null(), 0, &mut next), S_OK);
        assert!(early == second + 1 && next == early + 1);
        assert!(LAST[0].load(Ordering::Relaxed) >= 2);

        // The title's loop (the clock is global, so in the same test): an
        // origin poll that times out (and starts the frame), then a
        // blocking flip wait. Each flip takes its own tick.
        // 50 ms ticks: a thread woken 15-30 ms late on a busy host (seen with
        // 5 ms ticks) still makes its tick.
        assert_eq!(set_interval(null, null, 50_000, 3, 0), S_OK);
        let mut token = 0;
        let flips: Vec<u64> = (0..4)
            .map(|_| {
                let _ = wait(null, 0, 0, std::ptr::null(), TOKEN_ON_TIMEOUT, &mut token);
                assert_eq!(
                    wait(null, FLIP, u32::MAX, std::ptr::null(), 0, &mut token),
                    S_OK
                );
                LAST[2].load(Ordering::Relaxed)
            })
            .collect();
        assert!(flips.windows(2).all(|w| w[1] == w[0] + 1), "{flips:?}");
        // Even when a flip wait begins on the tick another just ended on.
        let (tick, _) = next_tick(FLIP, Duration::ZERO);
        assert!(tick > flips[3]);
        // A flip wait begun after its tick passed (two ticks missed) ends at
        // once, on the latest tick passed; the next one waits for the next.
        std::thread::sleep(Duration::from_millis(110));
        let before = Instant::now();
        assert_eq!(wait(null, FLIP, u32::MAX, std::ptr::null(), 0, &mut token), S_OK);
        // The next tick is about 40 ms away, so 30 ms still tells "at once" from "waited".
        assert!(before.elapsed() < Duration::from_millis(30), "{:?}", before.elapsed());
        let late = LAST[2].load(Ordering::Relaxed);
        assert!(late >= flips[3] + 2, "{late} after {}", flips[3]);
        assert_eq!(wait(null, FLIP, u32::MAX, std::ptr::null(), 0, &mut token), S_OK);
        assert_eq!(LAST[2].load(Ordering::Relaxed), late + 1);
    }

    /// Two waits for one kind that begin together (two threads) take two
    /// ticks: the first takes its tick before it sleeps. A time-out takes
    /// none. The old code marked the tick after the sleep, so both got it.
    #[test]
    fn waits_begun_together_take_different_ticks() {
        const VBLANK: u32 = 1;
        let long = Duration::from_secs(1);
        let (first, _) = next_tick(VBLANK, long);
        let (second, _) = next_tick(VBLANK, long);
        assert!(second > first, "{second} after {first}");
        next_tick(VBLANK, Duration::ZERO);
        assert_eq!(last(VBLANK).load(Ordering::Relaxed), second);
    }
}
