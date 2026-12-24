//! mac: helpers for the thread that brings heaps and textures up to date before a submission
//! (`WINMAC_SUBMIT_HELPERS`, off by default).
//!
//! That thread is one of the title's own. It handed the work to rayon's global pool, and a caller outside the pool
//! does none of it: it sleeps until the workers are done. On a full machine that wait is long for two reasons, both
//! measured. The workers run at priority 31, behind the title's 13 job threads at 40. And a worker out of work
//! yields 33 times before it sleeps; macOS drops a yielding thread to priority 0, so on a full machine it does not
//! come back for a millisecond, while rayon counts it as awake and wakes nobody else for new work.
//!
//! Here the caller works from the first piece on, and helpers take pieces of what is left:
//! - The caller waits only for pieces a helper has begun. With no core free for a helper it does all of it itself.
//! - A helper with nothing to do sleeps at once; it never spins or yields.
//! - The caller wakes one helper; a helper wakes the next while more than one piece is left. Small work ends before
//!   more than one got up.
//! - Helpers run above the job threads' level, as the title's frame waits for what they do (`WINMAC_SUBMIT_HELPER_PRIO`,
//!   or `WINMAC_THREAD_CLASS` with `helper=`).
//!
//! A piece may itself run pieces (a large texture's rows): whoever waits, waits only for pieces at work, and those
//! never wait for the one that waits. Nobody takes up other work while it waits, so no lock is asked for twice.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread::Thread;

/// How many helpers `WINMAC_SUBMIT_HELPERS` asks for: none at all (`None`, rayon as before) where it is unset or
/// `0`; `1` is the usual three; `2` to `6` that many; `serial` no helper, the caller does it all.
fn asked(value: Option<&str>) -> Option<usize> {
    match value?.trim() {
        "" | "0" => None,
        "serial" => Some(0),
        "1" => Some(3),
        n => Some(n.parse::<usize>().ok()?.clamp(2, 6)),
    }
}

/// A helper's Windows priority: `0`, `1`, `2` (highest, the default) or `15` (time critical).
fn priority(value: Option<&str>) -> i32 {
    match value.and_then(|v| v.trim().parse::<i32>().ok()) {
        Some(p @ (0 | 1 | 15)) => p,
        _ => 2,
    }
}

/// The helpers, if `WINMAC_SUBMIT_HELPERS` asks for them.
fn pool() -> Option<&'static Pool> {
    static POOL: OnceLock<Option<Pool>> = OnceLock::new();
    POOL.get_or_init(|| {
        let helpers = asked(std::env::var("WINMAC_SUBMIT_HELPERS").ok().as_deref())?;
        let priority = priority(std::env::var("WINMAC_SUBMIT_HELPER_PRIO").ok().as_deref());
        tracing::info!(
            helpers,
            priority,
            "WINMAC_SUBMIT_HELPERS: the submitting thread works along on heap slots and textures, helped by these \
             threads instead of rayon's"
        );
        Some(Pool::start(helpers, priority))
    })
    .as_ref()
}

/// Whether the helpers take the place of rayon's workers.
pub(crate) fn on() -> bool {
    pool().is_some()
}

/// Runs `piece(i)` once for every `i` below `pieces`, on this thread and the helpers; returns when all are done.
pub(crate) fn run(pieces: usize, piece: &(dyn Fn(usize) + Sync)) {
    match pool() {
        Some(pool) => pool.run(pieces, piece),
        None => (0..pieces).for_each(piece),
    }
}

/// What `make(i)` gives for every `i` below `n`, in order.
pub(crate) fn map<T: Send>(n: usize, make: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let out: Vec<Mutex<Option<T>>> = (0..n).map(|_| Mutex::new(None)).collect();
    run(n, &|i| {
        let made = make(i);
        *out[i].lock().unwrap_or_else(|e| e.into_inner()) = Some(made);
    });
    out.into_iter()
        .map(|m| m.into_inner().unwrap_or_else(|e| e.into_inner()).expect("every piece ran"))
        .collect()
}

/// `fill(k, part)` for every part of `chunk` bytes of `data` (the last may be shorter); the first error seen.
pub(crate) fn chunks_mut<E: Send>(
    data: &mut [u8],
    chunk: usize,
    fill: impl Fn(usize, &mut [u8]) -> Result<(), E> + Sync,
) -> Result<(), E> {
    let parts: Vec<Mutex<&mut [u8]>> = data.chunks_mut(chunk).map(Mutex::new).collect();
    let failed: Mutex<Option<E>> = Mutex::new(None);
    run(parts.len(), &|k| {
        let mut part = parts[k].lock().unwrap_or_else(|e| e.into_inner());
        if let Err(e) = fill(k, &mut part) {
            failed.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(e);
        }
    });
    match failed.into_inner().unwrap_or_else(|e| e.into_inner()) {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Slots of a heap one piece takes at least, but for the last: about 20 us of a sync.
const PIECE_SLOTS: u32 = 512;
/// A heap's slots share a lock in blocks of this many (`MetalHeap::slot_locks`): pieces end where a block does.
const LOCK_SLOTS: u32 = 256;
/// The most pieces a sync is cut into.
const MOST_PIECES: u32 = 64;

/// `ranges` of slots (`[first, last)`) cut and grouped into pieces of about [`PIECE_SLOTS`]: the same slots in the
/// same order. A range is cut only where a block of [`LOCK_SLOTS`] ends, and two pieces share no block unless
/// `ranges` themselves go back to one.
pub(crate) fn slot_pieces(ranges: &[(u32, u32)]) -> Vec<Vec<(u32, u32)>> {
    let slots: u64 = ranges.iter().map(|&(a, b)| u64::from(b.saturating_sub(a))).sum();
    let least = PIECE_SLOTS.max(u32::try_from(slots / u64::from(MOST_PIECES)).unwrap_or(u32::MAX));
    let mut out: Vec<Vec<(u32, u32)>> = Vec::with_capacity((slots / u64::from(least)) as usize + 1);
    let mut piece: Vec<(u32, u32)> = Vec::new();
    let mut has = 0u32;
    for &(first, last) in ranges {
        let mut at = first;
        while at < last {
            if has >= least && piece.last().is_none_or(|&(_, end)| (end - 1) / LOCK_SLOTS != at / LOCK_SLOTS) {
                out.push(std::mem::take(&mut piece));
                has = 0;
            }
            // To the end of the block in which the piece has enough.
            let enough = at.saturating_add(least.saturating_sub(has).max(1));
            let end = enough.checked_next_multiple_of(LOCK_SLOTS).unwrap_or(last).min(last);
            piece.push((at, end));
            has = has.saturating_add(end - at);
            at = end;
        }
    }
    if !piece.is_empty() {
        out.push(piece);
    }
    out
}

/// Since the last call: runs, pieces, pieces helpers did, ns callers waited for helpers at the end, runs that waited.
pub(crate) fn take_counts() -> [u64; 5] {
    [&COUNTS[0], &COUNTS[1], &COUNTS[2], &COUNTS[3], &COUNTS[4]].map(|c| c.swap(0, Ordering::Relaxed))
}

static COUNTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// One [`run`]: it lies on its caller's stack, and helpers reach it through the pool's list. The caller takes it off
/// the list and waits until no helper is inside before it returns.
struct Job {
    piece: *const (dyn Fn(usize) + Sync),
    pieces: usize,
    /// The next piece nobody has taken.
    next: AtomicUsize,
    /// Helpers at work on it. Raised only under the list's lock, so not once the job is off the list.
    inside: AtomicUsize,
    /// Whether a piece of a helper's panicked.
    failed: AtomicBool,
    caller: Thread,
}

/// A job on the list.
struct Listed(*const Job);

// SAFETY: a listed job outlives its place on the list and every helper inside (`Job`), and its piece is `Sync`.
unsafe impl Send for Listed {}

struct Helper {
    thread: Thread,
    /// Set by the helper before it sleeps, cleared by who wakes it.
    idle: AtomicBool,
}

struct Shared {
    jobs: Mutex<Vec<Listed>>,
    helpers: OnceLock<Vec<Helper>>,
}

pub(crate) struct Pool {
    shared: &'static Shared,
}

impl Pool {
    /// A pool of `helpers` threads that lives as long as the process.
    pub(crate) fn start(helpers: usize, priority: i32) -> Self {
        let shared: &'static Shared =
            Box::leak(Box::new(Shared { jobs: Mutex::new(Vec::with_capacity(8)), helpers: OnceLock::new() }));
        let mut started = Vec::with_capacity(helpers);
        for k in 0..helpers {
            let spawned = std::thread::Builder::new().name("winmac submit helper".into()).spawn(move || {
                raise(priority);
                // `WINMAC_THREAD_CLASS` with `helper=` has the last word.
                crate::thread_class::enter(crate::thread_class::Group::Helper);
                shared.help(k);
            });
            match spawned {
                Ok(handle) => started.push(Helper { thread: handle.thread().clone(), idle: AtomicBool::new(false) }),
                Err(error) => {
                    tracing::warn!(%error, "could not start a submit helper");
                    break;
                }
            }
        }
        // The helpers wait for this list before they look for work.
        let _ = shared.helpers.set(started);
        Self { shared }
    }

    pub(crate) fn run(&self, pieces: usize, piece: &(dyn Fn(usize) + Sync)) {
        COUNTS[0].fetch_add(1, Ordering::Relaxed);
        COUNTS[1].fetch_add(pieces as u64, Ordering::Relaxed);
        if pieces < 2 || self.shared.helpers.get().is_none_or(Vec::is_empty) {
            (0..pieces).for_each(piece);
            return;
        }
        // SAFETY: only the lifetime is dropped; `Leave` keeps this frame until no helper is inside.
        let piece: *const (dyn Fn(usize) + Sync) =
            unsafe { std::mem::transmute::<*const (dyn Fn(usize) + Sync + '_), *const (dyn Fn(usize) + Sync)>(piece) };
        let job = Job {
            piece,
            pieces,
            next: AtomicUsize::new(0),
            inside: AtomicUsize::new(0),
            failed: AtomicBool::new(false),
            caller: std::thread::current(),
        };
        self.shared.jobs.lock().unwrap_or_else(|e| e.into_inner()).push(Listed(&job));
        // Also when a piece of ours panics: the job leaves the list and its helpers before this frame goes.
        let leave = Leave { shared: self.shared, job: &job };
        self.shared.wake_one();
        job.work();
        drop(leave);
        assert!(!job.failed.load(Ordering::Relaxed), "a piece of a submit helper's panicked");
    }
}

/// Takes the job off the list and waits for the helpers inside.
struct Leave<'a> {
    shared: &'static Shared,
    job: &'a Job,
}

impl Drop for Leave<'_> {
    fn drop(&mut self) {
        let job = self.job;
        // Nobody takes another piece (a panic left some).
        job.next.fetch_max(job.pieces, Ordering::Relaxed);
        self.shared
            .jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|listed| !std::ptr::eq(listed.0, job));
        if job.inside.load(Ordering::Acquire) == 0 {
            return;
        }
        let started = std::time::Instant::now();
        let mut looks = 0u32;
        while job.inside.load(Ordering::Acquire) != 0 {
            // A piece's end is often near: 1 to 2 us of looking before a sleep, which costs more than that.
            if looks < SPINS {
                looks += 1;
                std::hint::spin_loop();
            } else {
                std::thread::park();
            }
        }
        COUNTS[3].fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
        COUNTS[4].fetch_add(1, Ordering::Relaxed);
    }
}

const SPINS: u32 = 1_000;

impl Job {
    /// Takes pieces until none is left; how many it did.
    fn work(&self) -> usize {
        // SAFETY: the caller's frame holds the closure while the job is listed or a helper is inside.
        let piece = unsafe { &*self.piece };
        let mut did = 0;
        loop {
            let i = self.next.fetch_add(1, Ordering::Relaxed);
            if i >= self.pieces {
                return did;
            }
            piece(i);
            did += 1;
        }
    }

    fn left(&self) -> usize {
        self.pieces.saturating_sub(self.next.load(Ordering::Relaxed))
    }
}

impl Shared {
    /// Wakes a sleeping helper, if there is one.
    fn wake_one(&self) {
        for h in self.helpers.get().into_iter().flatten() {
            if h.idle.load(Ordering::Relaxed) && h.idle.swap(false, Ordering::AcqRel) {
                h.thread.unpark();
                return;
            }
        }
    }

    /// The oldest job with a piece left, entered.
    fn enter(&self) -> Option<Listed> {
        let jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        jobs.iter().find_map(|listed| {
            // SAFETY: listed jobs are alive, and stay so while the list is locked.
            let job = unsafe { &*listed.0 };
            (job.left() > 0).then(|| {
                job.inside.fetch_add(1, Ordering::Relaxed);
                Listed(listed.0)
            })
        })
    }

    /// Helper `k`'s life.
    fn help(&'static self, k: usize) {
        let me = &self.helpers.wait()[k];
        loop {
            if let Some(listed) = self.enter() {
                // SAFETY: entered, so the caller keeps it until `inside` is lowered again.
                let job = unsafe { &*listed.0 };
                if job.left() > 1 {
                    self.wake_one();
                }
                let did = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job.work()));
                match did {
                    Ok(did) => {
                        COUNTS[2].fetch_add(did as u64, Ordering::Relaxed);
                    }
                    Err(_) => job.failed.store(true, Ordering::Relaxed),
                }
                // The job may be gone as soon as `inside` is lowered: the handle is taken before.
                let caller = job.caller.clone();
                if job.inside.fetch_sub(1, Ordering::AcqRel) == 1 {
                    caller.unpark();
                }
                continue;
            }
            // Announced under no lock, then looked again: a job listed after the first look either is seen now, or
            // its caller sees `idle` (both go through the list's lock).
            me.idle.store(true, Ordering::Release);
            if self.any_left() {
                me.idle.store(false, Ordering::Relaxed);
                continue;
            }
            while me.idle.load(Ordering::Acquire) {
                std::thread::park();
            }
        }
    }

    fn any_left(&self) -> bool {
        // SAFETY: as in `enter`.
        self.jobs.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|listed| unsafe { &*listed.0 }.left() > 0)
    }
}

/// The calling thread's Windows priority.
fn raise(priority: i32) {
    #[cfg(windows)]
    if priority != 0 {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority};
        // SAFETY: the calling thread's own pseudo handle.
        if unsafe { SetThreadPriority(GetCurrentThread(), priority) } == 0 {
            tracing::warn!(priority, "a submit helper's priority could not be set");
        }
    }
    #[cfg(not(windows))]
    let _ = priority;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_is_off_unless_asked() {
        assert_eq!(asked(None), None);
        assert_eq!(asked(Some("")), None);
        assert_eq!(asked(Some("0")), None);
        assert_eq!(asked(Some("nonsense")), None);
        assert_eq!(asked(Some("serial")), Some(0));
        assert_eq!(asked(Some("1")), Some(3));
        assert_eq!(asked(Some("2")), Some(2));
        assert_eq!(asked(Some("6")), Some(6));
        assert_eq!(asked(Some("40")), Some(6));
        assert_eq!([None, Some("0"), Some("1"), Some("2"), Some("15"), Some("7")].map(priority), [2, 0, 1, 2, 15, 2]);
    }

    /// Every piece once, whoever does it.
    fn each_once(pool: &Pool, pieces: usize, work: u64) {
        let ran: Vec<AtomicUsize> = (0..pieces).map(|_| AtomicUsize::new(0)).collect();
        pool.run(pieces, &|i| {
            let mut x = i as u64 | 1;
            for _ in 0..work {
                x = std::hint::black_box(x.wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(7));
            }
            ran[i].fetch_add(1, Ordering::Relaxed);
        });
        assert!(ran.iter().all(|r| r.load(Ordering::Relaxed) == 1), "{pieces} pieces");
    }

    #[test]
    fn every_piece_runs_once() {
        for helpers in [0, 1, 3, 6] {
            let pool = Pool::start(helpers, 0);
            for round in 0..400usize {
                each_once(&pool, round % 37, (round as u64 * 13) % 900);
            }
        }
    }

    #[test]
    fn several_callers_share_the_helpers() {
        let pool = Pool::start(3, 0);
        std::thread::scope(|s| {
            for t in 0..5usize {
                let pool = &pool;
                s.spawn(move || {
                    for round in 0..600usize {
                        each_once(pool, (round + t) % 23, ((round * 7 + t) % 300) as u64);
                    }
                });
            }
        });
    }

    #[test]
    fn a_piece_may_run_pieces() {
        let pool = Pool::start(3, 0);
        for _ in 0..200 {
            let sum = AtomicUsize::new(0);
            pool.run(7, &|a| {
                pool.run(5, &|b| {
                    sum.fetch_add(a * 100 + b, Ordering::Relaxed);
                });
            });
            assert_eq!(sum.load(Ordering::Relaxed), 5 * 2_100 + 7 * 10);
        }
    }

    #[test]
    fn a_panic_reaches_the_caller_and_the_pool_lives_on() {
        let pool = Pool::start(2, 0);
        for bad in [0usize, 9, 30] {
            let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                pool.run(31, &|i| {
                    std::thread::sleep(std::time::Duration::from_micros(200));
                    assert!(i != bad, "piece {bad} is the bad one");
                });
            }));
            assert!(ended.is_err(), "piece {bad} panicked");
            assert!(pool.shared.jobs.lock().unwrap().is_empty());
            each_once(&pool, 40, 100);
        }
    }

    #[test]
    fn helpers_help() {
        let pool = Pool::start(3, 0);
        let me = std::thread::current().id();
        let others = AtomicUsize::new(0);
        pool.run(24, &|_| {
            std::thread::sleep(std::time::Duration::from_millis(2));
            others.fetch_add(usize::from(std::thread::current().id() != me), Ordering::Relaxed);
        });
        assert!(others.load(Ordering::Relaxed) >= 6, "{others:?} of 24");
    }

    #[test]
    fn map_and_chunks_keep_their_places() {
        assert_eq!(map(100, |i| i * i), (0..100).map(|i| i * i).collect::<Vec<_>>());
        let mut data = vec![0u8; 1_000];
        chunks_mut(&mut data, 96, |k, part| -> Result<(), ()> {
            part.fill(k as u8 + 1);
            Ok(())
        })
        .unwrap();
        assert!(data.iter().enumerate().all(|(i, &b)| usize::from(b) == i / 96 + 1));
        assert_eq!(chunks_mut(&mut data, 96, |k, _| if k == 3 { Err(k) } else { Ok(()) }), Err(3));
    }

    #[test]
    fn slot_pieces_cover_the_same_slots_in_order() {
        let mut seed = 0x1234_5678_9abc_def1u64;
        let mut rnd = move |n: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 20) as u32 % n
        };
        for case in 0..300 {
            let mut ranges = Vec::new();
            let mut at = rnd(700);
            for _ in 0..rnd(60) {
                let n = if rnd(4) == 0 { rnd(9_000) } else { rnd(40) };
                ranges.push((at, at + n));
                at += n + rnd(500);
            }
            let pieces = slot_pieces(&ranges);
            let flat = |rs: &[(u32, u32)]| rs.iter().flat_map(|&(a, b)| a..b).collect::<Vec<u32>>();
            let joined: Vec<(u32, u32)> = pieces.concat();
            assert_eq!(flat(&joined), flat(&ranges), "case {case}");
            assert!(pieces.len() <= MOST_PIECES as usize + 1);
            for pair in pieces.windows(2) {
                let slots: u32 = pair[0].iter().map(|&(a, b)| b - a).sum();
                assert!(slots >= PIECE_SLOTS, "case {case}");
                let (end, next) = (pair[0].last().unwrap().1, pair[1][0].0);
                assert_ne!((end - 1) / LOCK_SLOTS, next / LOCK_SLOTS, "case {case}: two pieces share a lock's block");
            }
        }
        assert!(slot_pieces(&[]).is_empty());
        assert_eq!(slot_pieces(&[(5, 5)]), Vec::<Vec<(u32, u32)>>::new());
        // A range that ends at the last slot number there is.
        assert_eq!(slot_pieces(&[(u32::MAX - 3, u32::MAX)]), vec![vec![(u32::MAX - 3, u32::MAX)]]);
    }
}
