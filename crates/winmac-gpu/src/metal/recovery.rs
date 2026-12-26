//! mac (`WINMAC_M4_ERHOLUNG=1`, off unless set): what is put right after a
//! command buffer ended in an error.
//!
//! macOS stops a command buffer that runs for too long and goes on with the
//! next. The bridge counts it and reports its submission as finished, error or
//! not, so what we store for the title once the GPU has run its lists
//! (bottom-of-pipe values, queries, fences: [`super::queue`]) is stored all
//! the same, after the buffer has ended. Lost is what the GPU itself was to
//! write. With the switch:
//!
//! - the locks of 64-bit image atomics, which lanes stopped half way hold for
//!   good, are freed once the GPU has nothing left to run ([`before_submit`]);
//! - staging memory the GPU may never have filled is not copied into the
//!   title's (`Owed::lost`);
//! - a copy of four or eight bytes, by which a title can tell that its work is
//!   done, is made by the CPU where it only moves a count on ([`Small`]);
//! - a wait for the GPU before memory is given back is not cut short from then
//!   on ([`super::memory`]): the GPU goes on, and so may its writes;
//! - the log says what the submission owed and what it was to write ([`tell`]);
//! - the bridge resets FSR 4's history and gives FSR 4 up at the third such
//!   error within less than 3,600 frames of the one before, not at the first.
//!
//! `WINMAC_M4_ERHOLUNG_TEST` (the bridge's; `<serial>`, `/<n>` for every n-th,
//! `b<n>` for the n-th that builds ray tracing structures, several with commas):
//! submissions are reported as failed that ran as ever, which takes the way
//! through here without any GPU error.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::Metal;
use crate::list::metal::Segment;
use crate::queue::Written;

/// The words the bridge writes errors to: how many (the only one without the
/// switch), [`MARK`], and the last submissions that had them.
pub(super) const WORDS: usize = 2 + 32;

/// Tells the bridge that the words behind the count are there.
const MARK: u64 = u64::from_le_bytes(*b"ERHOLUNG");

/// How long a submission waits for the GPU to run dry after an error.
const PATIENCE: Duration = Duration::from_millis(1500);

/// Submissions that only look whether it has, after one that waited for nothing: then one waits again.
const LOOKS: u32 = 2000;

/// Lost submissions told in full.
const TOLD: u64 = 16;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_M4_ERHOLUNG");
        if on {
            tracing::info!(
                "WINMAC_M4_ERHOLUNG=1: after a command buffer's error the locks of 64-bit image atomics are freed, \
                 what it owed is told and FSR 4 goes on with a new history"
            );
        }
        on
    })
}

/// Readies `words` before the bridge is given them.
pub(super) fn prepare(words: &[AtomicU64; WORDS]) {
    if on() {
        words[1].store(MARK, Ordering::Relaxed);
    }
}

fn failed_in(words: &[AtomicU64; WORDS], serial: u64) -> bool {
    serial != 0 && words[0].load(Ordering::Acquire) != 0 && words[2..].iter().any(|w| w.load(Ordering::Acquire) == serial)
}

/// Whether submission `serial`, which has finished, ended in an error.
pub(super) fn failed(serial: u64) -> bool {
    on() && failed_in(&super::ERRORS, serial)
}

/// Frees every lock of a 64-bit image atomic; how many were held. For a GPU that runs nothing: one freed under a lane that
/// holds it lets another in.
fn free_locks() -> usize {
    let held = super::pages::atomic_locks().iter().filter(|l| l.load(Ordering::Relaxed) != 0);
    held.map(|l| l.store(0, Ordering::Release)).count()
}

/// Before the submit thread hands the bridge the next work: after an error
/// it lets the GPU finish all of submissions up to `last` and frees the
/// locks. Nothing else submits, so none is held or taken while it does.
pub(super) fn before_submit(m: &Metal, last: u64) {
    static SEEN: AtomicU64 = AtomicU64::new(0);
    static LOOK: AtomicU32 = AtomicU32::new(0);
    if !on() {
        return;
    }
    let errors = m.errors();
    if errors == SEEN.load(Ordering::Relaxed) {
        return;
    }
    let began = Instant::now();
    let look = LOOK.load(Ordering::Relaxed);
    while m.completed() < last && look == 0 && began.elapsed() < PATIENCE {
        m.wait(last, Duration::from_millis(50));
    }
    let waited_ms = began.elapsed().as_millis() as u64;
    if m.completed() < last {
        LOOK.store(if look == 0 { LOOKS } else { look - 1 }, Ordering::Relaxed);
        if look == 0 {
            tracing::warn!(errors, last, done = m.completed(), waited_ms, "WINMAC_M4_ERHOLUNG: the GPU does not run dry; the locks wait");
        }
        return;
    }
    LOOK.store(0, Ordering::Relaxed);
    SEEN.store(errors, Ordering::Relaxed);
    let held = free_locks();
    tracing::warn!(errors, held, waited_ms, "WINMAC_M4_ERHOLUNG: the GPU ran dry after an error: every lock of a 64-bit image atomic is free");
}

/// A copy of four or eight bytes in the title's memory that the GPU makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Small {
    pub(crate) to: u64,
    pub(crate) from: u64,
    pub(crate) bytes: u8,
}

/// What became of a [`Small`] after its submission was lost: what lies at its
/// place, and what it was to bring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Made {
    /// It is there: the GPU got to it.
    Was(u64),
    /// Made now.
    Now { from: u64, to: u64 },
    /// Left alone.
    Not { has: u64, wants: u64 },
    /// No memory there.
    Nowhere,
}

/// Whether `wants` moves the count `has` on: a little more, as a number of
/// frames or lists is. A buffer behind the lost one may have stored a later
/// one, and a value set anew (a counter to zero) may be in use there.
fn moves_on(has: u64, wants: u64) -> bool {
    wants > has && wants - has <= 1024
}

impl Small {
    pub(crate) fn of(to: u64, from: u64, bytes: u64) -> Option<Small> {
        (matches!(bytes, 4 | 8) && to % bytes == 0 && from % bytes == 0).then_some(Small { to, from, bytes: bytes as u8 })
    }

    fn overlaps(&self, at: u64, len: u64) -> bool {
        self.to < at.saturating_add(len) && at < self.to + u64::from(self.bytes)
    }

    /// Makes it, if it moves a count on. Atomic: a buffer behind may store at that place right now.
    fn make(&self) -> Made {
        let (to, from, n) = (self.to as usize, self.from as usize, usize::from(self.bytes));
        if !crate::texture::committed(to as *const u8, n) || !crate::texture::committed(from as *const u8, n) {
            return Made::Nowhere;
        }
        let _writing = crate::watch::writing(to, n);
        // SAFETY: committed title memory, aligned ([`Small::of`]).
        let read = |at: usize| unsafe {
            if n == 4 {
                u64::from(AtomicU32::from_ptr(at as *mut u32).load(Ordering::Acquire))
            } else {
                AtomicU64::from_ptr(at as *mut u64).load(Ordering::Acquire)
            }
        };
        // SAFETY: as above.
        let store = |old: u64, new: u64| unsafe {
            if n == 4 {
                AtomicU32::from_ptr(to as *mut u32)
                    .compare_exchange(old as u32, new as u32, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
            } else {
                AtomicU64::from_ptr(to as *mut u64).compare_exchange(old, new, Ordering::AcqRel, Ordering::Acquire).is_ok()
            }
        };
        let (wants, has) = (read(from), read(to));
        if wants == has {
            Made::Was(has)
        } else if moves_on(has, wants) && store(has, wants) {
            Made::Now { from: has, to: wants }
        } else {
            Made::Not { has, wants }
        }
    }
}

/// Tells what lost submission `serial` owed, which is stored right after
/// this, and what the GPU was to write for it, and makes its small copies.
pub(super) fn tell(serial: u64, writes: &[(u64, Written, usize)], signals: &[(usize, u64)], segments: &[std::sync::Arc<Segment>], uploads: usize) {
    static LOST: AtomicU64 = AtomicU64::new(0);
    const MOST: usize = 32;
    let n = LOST.fetch_add(1, Ordering::Relaxed) + 1;
    let work: Vec<(u64, u64)> = segments.iter().flat_map(|s| s.gpu_work()).collect();
    let small: Vec<Small> = segments.iter().flat_map(|s| s.small_copies.iter().copied()).collect();
    // One that a later copy of the same submission writes over is not made.
    let last = |i: usize, c: &Small| !small[i + 1..].iter().any(|l| l.overlaps(c.to, u64::from(c.bytes)));
    let made: Vec<(Small, Made)> = small.iter().enumerate().filter(|(i, c)| last(*i, c)).map(|(_, c)| (*c, c.make())).collect();
    let now = made.iter().filter(|(_, m)| matches!(m, Made::Now { .. })).count();
    let not = made.iter().filter(|(_, m)| matches!(m, Made::Not { .. })).count();
    tracing::error!(
        serial,
        n,
        lists = segments.len(),
        marks = writes.len(),
        fences = signals.len(),
        gpu_writes = work.len(),
        gpu_bytes = work.iter().map(|w| w.1).sum::<u64>(),
        small_copies = small.len(),
        made_now = now,
        left_alone = not,
        texture_uploads = uploads,
        "WINMAC_M4_ERHOLUNG: a submission was lost; it has ended, and its marks and fences are stored now"
    );
    if n > TOLD {
        return;
    }
    for (address, what, bytes) in writes.iter().take(MOST) {
        tracing::warn!(serial, at = format_args!("{address:#x}"), ?what, bytes, "WINMAC_M4_ERHOLUNG: a mark of the lost submission");
    }
    for &(fence, value) in signals.iter().take(MOST) {
        let has = crate::fence::value(fence as crate::object::This);
        tracing::warn!(serial, fence = format_args!("{fence:#x}"), has, value, "WINMAC_M4_ERHOLUNG: a fence of the lost submission");
    }
    for (c, made) in made.iter().filter(|(_, m)| !matches!(m, Made::Was(_))).take(MOST) {
        tracing::warn!(serial, to = format_args!("{:#x}", c.to), from = format_args!("{:#x}", c.from), bytes = c.bytes, ?made, "WINMAC_M4_ERHOLUNG: a small copy of the lost submission");
    }
    let ranges: Vec<String> = work.iter().take(MOST).map(|(at, len)| format!("{at:#x}+{len:#x}")).collect();
    tracing::warn!(serial, ranges = ranges.join(" "), "WINMAC_M4_ERHOLUNG: title memory the lost submission was to write (may be old now)");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_submission_is_found_among_the_last_ones() {
        let words = [const { AtomicU64::new(0) }; WORDS];
        assert!(!failed_in(&words, 7));
        words[2 + 31].store(7, Ordering::Relaxed);
        // No error counted: nothing there means anything.
        assert!(!failed_in(&words, 7));
        words[0].store(1, Ordering::Relaxed);
        assert!(failed_in(&words, 7));
        assert!(!failed_in(&words, 6) && !failed_in(&words, 0));
        // The mark behind the count is no submission.
        words[1].store(MARK, Ordering::Relaxed);
        assert!(!failed_in(&words, MARK));
    }

    /// Runs with `WINMAC_M4_ERHOLUNG=1 WINMAC_M4_ERHOLUNG_TEST=/1`: every submission runs as ever and is reported as failed. No
    /// GPU error is made.
    #[test]
    fn a_submission_reported_as_failed_pays_its_marks_and_frees_the_locks() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
        let name = "a_submission_reported_as_failed_pays_its_marks_and_frees_the_locks";
        if !on() || std::env::var_os("WINMAC_M4_ERHOLUNG_TEST").is_none() {
            println!("SKIPPED {name}: needs WINMAC_M4_ERHOLUNG=1 WINMAC_M4_ERHOLUNG_TEST=/1");
            return;
        }
        let Some(m) = crate::metal::metal() else {
            println!("SKIPPED {name}: no Metal bridge (WINMAC_METAL_DLL, WINEDLLPATH)");
            return;
        };
        crate::metal::pages::view_writes().expect("the locks' buffer");
        // SAFETY: fresh pages, never freed.
        let at = unsafe { VirtualAlloc(std::ptr::null(), 1 << 16, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        let wrap = m.wrap(at as *mut u8, 1 << 16).expect("wrap");
        // SAFETY: aligned words of ours.
        let word = |i: usize| unsafe { AtomicU64::from_ptr((at + i * 8) as *mut u64) };
        let locks = crate::metal::pages::atomic_locks();
        let mut errors = m.errors();
        for round in 1..=4u64 {
            locks[5].store(1, Ordering::Relaxed);
            locks[locks.len() - 1].store(9, Ordering::Relaxed);
            word(8).store(100 + round, Ordering::Relaxed);
            let mut segment = Segment::default();
            segment.stream.fill(wrap.handle, 4096, 4096, round as u8);
            segment.after = vec![(at as u64, Written::Value(round), 8)];
            // The GPU never makes this one: a count at word 9 that is to become word 8's.
            word(9).store(99 + round, Ordering::Relaxed);
            segment.small_copies = Small::of(at as u64 + 72, at as u64 + 64, 8).into_iter().collect();
            crate::metal::queue::hold(at + 0x300, std::sync::Arc::new(segment));
            let began = Instant::now();
            while word(0).load(Ordering::Acquire) != round {
                assert!(began.elapsed() < Duration::from_secs(5), "round {round}: the mark was never stored");
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(m.errors() > errors, "round {round}: not reported as failed (is it an older bridge?)");
            errors = m.errors();
            // SAFETY: the page the GPU filled; it is done.
            let filled = unsafe { std::slice::from_raw_parts((at + 4096) as *const u8, 4096) };
            assert!(filled.iter().all(|&b| b == round as u8), "round {round}: the GPU's work is missing");
            assert_eq!(word(9).load(Ordering::Relaxed), 100 + round, "round {round}: the small copy");
            // Freed before the submission that follows an error, so not in the first round.
            let held = locks.iter().filter(|l| l.load(Ordering::Relaxed) != 0).count();
            assert_eq!(held, if round == 1 { 2 } else { 0 }, "round {round}: locks held");
            println!("round {round}: errors {errors}, mark, fill and small copy there, locks held {held}");
        }
    }

    /// Runs with `WINMAC_M4_NOTBREMSE=6 WINMAC_M4_WEITER=5 WINMAC_M4_ERHOLUNG=1 WINMAC_M4_ERHOLUNG_TEST=40`: one submission is
    /// taken for failed, and the bridge's watcher lets the process live. With `WINMAC_M4_WEITER=0` it ends it with code 97, which
    /// can only be seen from outside.
    #[test]
    fn the_process_outlives_one_error() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
        let name = "the_process_outlives_one_error";
        let played = std::env::var("WINMAC_M4_ERHOLUNG_TEST").unwrap_or_default();
        if !on() || !crate::switch::on("WINMAC_M4_NOTBREMSE") || !played.starts_with("40") {
            println!("SKIPPED {name}: needs WINMAC_M4_NOTBREMSE=6 WINMAC_M4_WEITER=5 WINMAC_M4_ERHOLUNG=1 WINMAC_M4_ERHOLUNG_TEST=40");
            return;
        }
        let Some(m) = crate::metal::metal() else {
            println!("SKIPPED {name}: no Metal bridge (WINMAC_METAL_DLL, WINEDLLPATH)");
            return;
        };
        // SAFETY: fresh pages, never freed.
        let at = unsafe { VirtualAlloc(std::ptr::null(), 1 << 16, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        let wrap = m.wrap(at as *mut u8, 1 << 16).expect("wrap");
        // SAFETY: an aligned word of ours.
        let mark = unsafe { AtomicU64::from_ptr(at as *mut u64) };
        let (began, before) = (Instant::now(), m.errors());
        for n in 1..=350u64 {
            let mut segment = Segment::default();
            segment.stream.fill(wrap.handle, 4096, 4096, n as u8);
            segment.after = vec![(at as u64, Written::Value(n), 8)];
            crate::metal::queue::hold(at + 0x300, std::sync::Arc::new(segment));
            let asked = Instant::now();
            while mark.load(Ordering::Acquire) != n {
                assert!(asked.elapsed() < Duration::from_secs(5), "submission {n}: the mark was never stored");
                std::thread::sleep(Duration::from_millis(1));
            }
            // SAFETY: the page the GPU filled; it is done.
            let filled = unsafe { std::slice::from_raw_parts((at + 4096) as *const u8, 4096) };
            assert!(filled.iter().all(|&b| b == n as u8), "submission {n}: the GPU's work is missing");
            std::thread::sleep(Duration::from_millis(9));
        }
        println!("{name}: errors {}, alive after {:.1} s", m.errors() - before, began.elapsed().as_secs_f64());
        assert_eq!(m.errors() - before, 1);
    }

    #[test]
    fn only_a_count_that_moves_on_is_made_later() {
        assert!(moves_on(41, 42) && moves_on(0, 1024));
        // The same, a later one there already, a counter set to zero, a value of another kind.
        for (has, wants) in [(42, 42), (43, 42), (500, 0), (0, 0xffff_ffff), (0, 1025)] {
            assert!(!moves_on(has, wants), "{has} {wants}");
        }
    }

    #[test]
    fn a_small_copy_is_made_only_where_it_moves_a_count_on() {
        let mut m = [AtomicU64::new(42), AtomicU64::new(41), AtomicU64::new(500), AtomicU64::new(0)];
        let at = |m: &[AtomicU64; 4], i: usize| &raw const m[i] as u64;
        let copy = |m: &[AtomicU64; 4], to, from, bytes| Small::of(at(m, to), at(m, from), bytes).unwrap().make();
        assert_eq!(copy(&m, 1, 0, 8), Made::Now { from: 41, to: 42 });
        assert_eq!(copy(&m, 1, 0, 8), Made::Was(42));
        // A counter that others use is not set to zero.
        assert_eq!(copy(&m, 2, 3, 8), Made::Not { has: 500, wants: 0 });
        // Four bytes leave the four beside them.
        *m[1].get_mut() = 7 << 32 | 41;
        assert_eq!(copy(&m, 1, 0, 4), Made::Now { from: 41, to: 42 });
        assert_eq!(*m[1].get_mut(), 7 << 32 | 42);
        assert_eq!(Small { to: 0x10, from: at(&m, 0), bytes: 8 }.make(), Made::Nowhere);
        assert!(Small::of(at(&m, 1), at(&m, 0), 16).is_none() && Small::of(at(&m, 1) + 2, at(&m, 0), 4).is_none());
    }
}
