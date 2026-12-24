//! mac: the slot builders' lock ([`super::memory::BUILDING`]), in lanes of its own for each thread with
//! `WINMAC_SLOT_RUN=1` (off unless set: one lock, as before).
//!
//! It is read for every draw stage that names new heap slots, some 9,000 times a frame by eight threads and more, and
//! written when wraps go: hardly ever once a scene stands. Every reader of one lock writes the same word twice, and that
//! word's cache line goes from core to core each time. A reader here takes its thread's lane; a writer takes all of
//! them, in their order, and so waits for every reader as before.

use std::sync::{LockResult, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// Lanes: threads past these share them.
const LANES: usize = 16;

/// A lock in cache lines of its own (128 bytes on Apple's cores).
#[repr(align(128))]
struct Lane(RwLock<()>);

pub(crate) struct Gate {
    lanes: [Lane; LANES],
}

/// A reader's hold.
pub(crate) struct GateRead<'a>(#[allow(dead_code)] RwLockReadGuard<'a, ()>);

/// A writer's hold on every lane in use.
pub(crate) struct GateWrite<'a>(#[allow(dead_code)] [Option<RwLockWriteGuard<'a, ()>>; LANES]);

/// `slotprobe`: 1 or 2 where a run has the lanes off or on. Changed only while no thread is inside.
#[cfg(feature = "slotprobe")]
static FORCED: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// The lanes on or off for the runs from here on ([`FORCED`]).
#[cfg(feature = "slotprobe")]
pub(crate) fn force_spread(on: bool) {
    FORCED.store(1 + u8::from(on), std::sync::atomic::Ordering::SeqCst);
}

/// Whether each thread reads a lane of its own. Read once: a gate that changed its mind would let a writer in beside a
/// reader.
fn spread() -> bool {
    #[cfg(feature = "slotprobe")]
    match FORCED.load(std::sync::atomic::Ordering::Relaxed) {
        0 => {}
        forced => return forced == 2,
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_SLOT_RUN"))
}

/// The calling thread's lane.
#[inline]
fn lane() -> usize {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    thread_local! {
        static MINE: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
    }
    let mine = MINE.get();
    if mine != usize::MAX {
        return mine;
    }
    let mine = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % LANES;
    MINE.set(mine);
    mine
}

impl Gate {
    pub(crate) const fn new() -> Gate {
        Gate { lanes: [const { Lane(RwLock::new(())) }; LANES] }
    }

    #[inline]
    pub(crate) fn read(&self) -> LockResult<GateRead<'_>> {
        let at = if spread() { lane() } else { 0 };
        match self.lanes[at].0.read() {
            Ok(guard) => Ok(GateRead(guard)),
            Err(e) => Err(PoisonError::new(GateRead(e.into_inner()))),
        }
    }

    pub(crate) fn write(&self) -> LockResult<GateWrite<'_>> {
        self.write_lanes(if spread() { LANES } else { 1 })
    }

    fn write_lanes(&self, lanes: usize) -> LockResult<GateWrite<'_>> {
        let mut poisoned = false;
        let guards = std::array::from_fn(|k| {
            (k < lanes).then(|| {
                self.lanes[k].0.write().unwrap_or_else(|e| {
                    poisoned = true;
                    e.into_inner()
                })
            })
        });
        if poisoned { Err(PoisonError::new(GateWrite(guards))) } else { Ok(GateWrite(guards)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// No reader of any lane is inside while a writer is, and no second writer.
    #[test]
    fn a_writer_is_alone_whatever_lane_the_readers_take() {
        static GATE: Gate = Gate::new();
        static READERS: AtomicU64 = AtomicU64::new(0);
        static WRITERS: AtomicU64 = AtomicU64::new(0);
        std::thread::scope(|s| {
            for t in 0..LANES + 3 {
                s.spawn(move || {
                    for _ in 0..2000 {
                        let _hold = GATE.lanes[t % LANES].0.read().unwrap();
                        READERS.fetch_add(1, Ordering::SeqCst);
                        assert_eq!(WRITERS.load(Ordering::SeqCst), 0);
                        READERS.fetch_sub(1, Ordering::SeqCst);
                    }
                });
            }
            for _ in 0..2 {
                s.spawn(|| {
                    for _ in 0..200 {
                        let _hold = GATE.write_lanes(LANES).unwrap();
                        assert_eq!(WRITERS.fetch_add(1, Ordering::SeqCst), 0);
                        assert_eq!(READERS.load(Ordering::SeqCst), 0);
                        WRITERS.fetch_sub(1, Ordering::SeqCst);
                    }
                });
            }
        });
    }

    /// Threads take the lanes in turn, each always its own.
    #[test]
    fn each_thread_keeps_its_lane() {
        let lanes: Vec<usize> = (0..LANES)
            .map(|_| {
                std::thread::spawn(|| {
                    let first = lane();
                    assert!((0..100).all(|_| lane() == first));
                    first
                })
                .join()
                .unwrap()
            })
            .collect();
        assert!(lanes.iter().all(|&l| l < LANES));
    }
}
