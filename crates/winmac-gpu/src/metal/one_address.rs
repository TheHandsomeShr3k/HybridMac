//! mac (`WINMAC_M4_VIS_ALIAS=2`): which of the title's barriers are about memory the GPU has one address for.
//!
//! With `WINMAC_M4_VIS_ALIAS=1` every barrier of the Metal library carries `MTL4VisibilityOptionResourceAlias`: the GPU's
//! caches are emptied, so that memory it has two addresses for reads the same through both. Memory has two only under a span
//! that is a buffer of its own ([`super::memory`], an `owned` one in its spans): the wraps under it show the same pages
//! already. A barrier that names all it is about, none of it such memory, does not need the option.
//!
//! With `=2` such a barrier's word gets [`super::Stream::BARRIER_NARROW`], and the library sends it without the option. No
//! barrier is left out or moved. In doubt a barrier stays as it was:
//! - a record about everything, an access or a stage that may be an indirect argument's read or any, contents given up,
//!   ray tracing structures, a buffer with a second address or one not known ([`record`], [`super::memory::second_address`]);
//! - a barrier of ours, or one that became one with it;
//! - all of a submission in which one was looked up before some memory got a second address, or lost it ([`changed`],
//!   [`widen`]).

use super::stream::{Handle, Kind, Stream};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

/// Whether the title's barriers are looked at. Only with `WINMAC_ECL_BARRIER=1`: without it, work of two ExecuteCommandLists
/// may run in one piece with nothing between them, and there the title need not name what it wrote.
#[inline]
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = std::env::var("WINMAC_M4_VIS_ALIAS").is_ok_and(|v| v.trim() == "2");
        let on = asked && crate::hold::borders();
        if asked {
            tracing::info!(
                target: "winmac_gpu::metal",
                on,
                "WINMAC_M4_VIS_ALIAS=2: the title's barriers about memory with one GPU address go without MTL4VisibilityOptionResourceAlias (needs WINMAC_ECL_BARRIER=1)"
            );
        }
        on
    })
}

/// What a barrier needs the option for, as bits.
pub(crate) mod why {
    /// A record about everything, or a group that is not read.
    pub(crate) const GLOBAL: u32 = 1;
    /// A stage that may be any, none, split, or one that reads indirect arguments.
    pub(crate) const SYNC: u32 = 1 << 1;
    /// An access that may be any, an indirect argument's, none at all, or one not known here.
    pub(crate) const ACCESS: u32 = 1 << 2;
    /// Ray tracing: its stages, or an access to a structure.
    pub(crate) const RAYS: u32 = 1 << 3;
    /// A texture whose contents are given up (another may have had its place), or one with a depth twin to bring up to date.
    pub(crate) const DISCARD: u32 = 1 << 4;
    /// A buffer whose memory is in no wrap, or in several that do not follow each other in one Metal buffer.
    pub(crate) const UNKNOWN: u32 = 1 << 5;
    /// A span with a buffer of its own lies over some of a buffer, or shows some of its pages from elsewhere.
    pub(crate) const TWICE: u32 = 1 << 6;
    pub(crate) const NAMES: [&str; 7] = ["global", "sync", "access", "rays", "discard", "unknown", "twice"];
}

/// `D3D12_BARRIER_SYNC` bits of stages that read and write what is bound to them: draws, input, vertices, pixels, depth,
/// targets, compute, copies, resolves, all shading, shading but pixels. Not in it: `ALL`, `EXECUTE_INDIRECT`, `SPLIT`.
const SYNC_PLAIN: u32 = 0x2 | 0x4 | 0x8 | 0x10 | 0x20 | 0x40 | 0x80 | 0x200 | 0x400 | 0x1000 | 0x2000;
/// `RAYTRACING`, `EMIT_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO`, `BUILD_` and `COPY_RAYTRACING_ACCELERATION_STRUCTURE`.
const SYNC_RAYS: u32 = 0x100 | 0x4000 | 0x80_0000 | 0x100_0000;
/// `D3D12_BARRIER_ACCESS` bits of vertices, constants, indices, targets, unordered access, depth, shader resources, copies
/// and resolves. Not in it: `COMMON` (0), `INDIRECT_ARGUMENT`, `NO_ACCESS`.
const ACCESS_PLAIN: u32 = 0x1 | 0x2 | 0x4 | 0x8 | 0x10 | 0x20 | 0x40 | 0x80 | 0x400 | 0x800 | 0x1000 | 0x2000;
/// `RAYTRACING_ACCELERATION_STRUCTURE_READ` and `_WRITE`.
const ACCESS_RAYS: u32 = 0x4000 | 0x8000;

/// What in a record's stages and accesses (before, after) needs the option.
pub(crate) fn record(syncs: [u32; 2], accesses: [u32; 2]) -> u32 {
    let mut needs = 0;
    for sync in syncs {
        if sync & SYNC_RAYS != 0 {
            needs |= why::RAYS;
        }
        if sync == 0 || sync & !(SYNC_PLAIN | SYNC_RAYS) != 0 {
            needs |= why::SYNC;
        }
    }
    for access in accesses {
        if access & ACCESS_RAYS != 0 {
            needs |= why::RAYS;
        }
        if access == 0 || access & !(ACCESS_PLAIN | ACCESS_RAYS) != 0 {
            needs |= why::ACCESS;
        }
    }
    needs
}

/// The page second addresses are kept by: the size the title's physical pages come in.
const PAGE: usize = 64 << 10;

/// What the spans with a buffer of their own show a second time.
#[derive(Default)]
struct Shown {
    /// Of each Metal buffer under one: how many of them show each of its pages.
    pages: HashMap<Handle, Vec<u16>>,
    /// Of each span (its `wrap_id`) the pieces it shows: a buffer, the first page and the one behind the last.
    spans: HashMap<u64, Vec<(Handle, usize, usize)>>,
}

impl Shown {
    fn add(&mut self, id: u64, pieces: impl Iterator<Item = (Handle, usize, usize)>) {
        let mut all: Vec<(Handle, usize, usize)> = Vec::new();
        for (handle, from, len) in pieces {
            let (first, end) = (from / PAGE, (from + len).div_ceil(PAGE));
            match all.last_mut() {
                Some(last) if last.0 == handle && last.2 == first => last.2 = end,
                _ => all.push((handle, first, end)),
            }
        }
        for &(handle, first, end) in &all {
            let pages = self.pages.entry(handle).or_default();
            if pages.len() < end {
                pages.resize(end, 0);
            }
            for n in &mut pages[first..end] {
                *n = n.saturating_add(1);
            }
        }
        self.spans.insert(id, all);
    }

    /// Whether there was one.
    fn remove(&mut self, id: u64) -> bool {
        let Some(all) = self.spans.remove(&id) else { return false };
        for (handle, first, end) in all {
            let Some(pages) = self.pages.get_mut(&handle) else { continue };
            for n in &mut pages[first..end] {
                *n = n.saturating_sub(1);
            }
            if pages.iter().all(|&n| n == 0) {
                self.pages.remove(&handle);
            }
        }
        true
    }

    fn any(&self, handle: Handle, from: usize, end: usize) -> bool {
        self.pages.get(&handle).is_some_and(|pages| {
            let end = end.div_ceil(PAGE).min(pages.len());
            pages.get(from / PAGE..end).is_some_and(|p| p.iter().any(|&n| n != 0))
        })
    }
}

/// Taken last: under the locks of the wraps and the spans.
static SHOWN: RwLock<Option<Shown>> = RwLock::new(None);
/// Counts up whenever some memory gets a second address or loses it, or a page that has one is seen at another place.
static CHANGED: AtomicU64 = AtomicU64::new(1);

/// The span or wrap `id`, a buffer of its own, is about to be found: it shows `pieces` (a Metal buffer, the first byte in
/// it, bytes) at a second address. Called before anything can find it.
pub(crate) fn shown_twice(id: u64, pieces: impl Iterator<Item = (Handle, usize, usize)>) {
    if !on() {
        return;
    }
    SHOWN.write().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Shown::default).add(id, pieces);
    CHANGED.fetch_add(1, Ordering::AcqRel);
}

/// The span or wrap `id` is gone.
pub(crate) fn shown_once(id: u64) {
    if !on() {
        return;
    }
    if let Some(shown) = SHOWN.write().unwrap_or_else(|e| e.into_inner()).as_mut()
        && shown.remove(id)
    {
        CHANGED.fetch_add(1, Ordering::AcqRel);
    }
}

/// The title sees `[from, from + len)` of the Metal buffer `handle` at a new place.
pub(crate) fn placed(handle: Handle, from: usize, len: usize) {
    if on() && is_shown_twice(handle, from, from + len) {
        CHANGED.fetch_add(1, Ordering::AcqRel);
    }
}

/// Whether a span with a buffer of its own shows any page of `[from, end)` of the Metal buffer `handle`.
pub(crate) fn is_shown_twice(handle: Handle, from: usize, end: usize) -> bool {
    SHOWN.read().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|s| s.any(handle, from, end))
}

/// Differs from an earlier one if any memory got a second address or lost it since. Asked before a barrier's buffers are
/// looked up, and again once every address of a submission is.
pub(crate) fn changed() -> u64 {
    CHANGED.load(Ordering::Acquire)
}

/// A buffer looked up, and what stood before.
#[derive(Clone, Copy, Default)]
struct Asked {
    va: u64,
    len: u64,
    stood: u64,
    needs: u32,
}

/// How many a thread keeps.
const KEPT: usize = 1024;

thread_local! {
    static ASKED: std::cell::RefCell<Vec<Asked>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// What the title's buffer `[va, va + len)` needs the option for. The title names the same buffers over and over: an answer
/// is kept as long as no memory is wrapped, unwrapped or spanned (each part of `stood` only counts up).
pub(crate) fn buffer(va: u64, len: u64) -> u32 {
    let stood = changed().wrapping_add(super::memory::added_epoch()).wrapping_add(super::memory::move_epoch());
    kept(va, len, stood, super::memory::second_address)
}

fn kept(va: u64, len: u64, stood: u64, look: impl FnOnce(u64, u64) -> u32) -> u32 {
    ASKED.with_borrow_mut(|all| {
        if all.is_empty() {
            all.resize(KEPT, Asked::default());
        }
        let a = &mut all[(va.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 54) as usize % KEPT];
        if va == 0 || (a.va, a.len, a.stood) != (va, len, stood) {
            *a = Asked { va, len, stood, needs: look(va, len) };
        }
        a.needs
    })
}

/// Takes [`Stream::BARRIER_NARROW`] off every barrier in the `words` of a submission.
pub(crate) fn widen(words: &mut [u64]) {
    let mut at = 0;
    while let Some(word) = words.get_mut(at) {
        if *word & 0xffff == Kind::Barrier as u64 {
            *word &= !Stream::BARRIER_NARROW;
        }
        let len = (*word >> 16 & 0xffff) as usize;
        if len == 0 {
            return;
        }
        at += len;
    }
}

/// The title's barriers since the last line, those that go without the option, and those that need it by [`why`]; and the
/// submissions [`widen`] was for.
static SEEN: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static NEEDED: [AtomicU64; why::NAMES.len()] = [const { AtomicU64::new(0) }; why::NAMES.len()];
static WIDENED: AtomicU64 = AtomicU64::new(0);

/// Counts a barrier of the title's.
pub(crate) fn count(needs: u32) {
    SEEN[usize::from(needs == 0)].fetch_add(1, Ordering::Relaxed);
    for (i, n) in NEEDED.iter().enumerate().filter(|(i, _)| needs >> i & 1 != 0) {
        debug_assert!(i < why::NAMES.len());
        n.fetch_add(1, Ordering::Relaxed);
    }
}

pub(crate) fn count_widened() {
    WIDENED.fetch_add(1, Ordering::Relaxed);
}

/// Once a minute, with the frame summary.
pub(crate) fn log() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    if !on() {
        return;
    }
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if now.duration_since(*last.get_or_insert(now)) < Duration::from_secs(60) {
            return;
        }
        *last = Some(now);
    }
    let [with, without] = SEEN.each_ref().map(|n| n.swap(0, Ordering::Relaxed));
    let needs: String =
        NEEDED.iter().zip(why::NAMES).map(|(n, name)| format!(" {name}={}", n.swap(0, Ordering::Relaxed))).collect();
    let (spans, pages) = SHOWN.read().unwrap_or_else(|e| e.into_inner()).as_ref().map_or((0, 0), |s| {
        (s.spans.len(), s.pages.values().map(|p| p.iter().filter(|&&n| n != 0).count()).sum::<usize>())
    });
    tracing::info!(
        target: "winmac_gpu::metal",
        "metal barriers by address (WINMAC_M4_VIS_ALIAS=2), as recorded: {without} of the title's are about memory with one GPU address, {with} are not, or may not be:{needs}; submissions with all as before because memory got a second address meanwhile: {}; {} MiB have two, by {spans} spans",
        WIDENED.swap(0, Ordering::Relaxed),
        pages * PAGE >> 20,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_about_a_shaders_reads_and_writes_does_not_need_the_option() {
        // Compute writes, compute or pixels read; constants, vertices, indices, targets, copies.
        for (syncs, accesses) in [
            ([0x80, 0x80], [0x10, 0x10]),
            ([0x80, 0x1000], [0x10, 0x80]),
            ([0x80, 0x2000], [0x10, 0x82]),
            ([0x80, 0xc], [0x10, 0x5]),
            ([0x40, 0x10], [0x8, 0x80]),
            ([0x200, 0x80], [0x400, 0x80]),
        ] {
            assert_eq!(record(syncs, accesses), 0, "{syncs:x?} {accesses:x?}");
        }
        // Everything, nothing, split, an indirect argument's read, a bit not known.
        for sync in [0, 1, 0x800, 0x8000_0000, 0x880, 0x8000, 0x10_0000] {
            assert_eq!(record([0x80, sync], [0x10, 0x80]), why::SYNC, "{sync:#x}");
            assert_eq!(record([sync, 0x80], [0x10, 0x80]), why::SYNC, "{sync:#x}");
        }
        for access in [0, 0x200, 0x280, 0x8000_0000, 0x100, 0x1_0000, 0x20_0000] {
            assert_eq!(record([0x80, 0x80], [0x10, access]), why::ACCESS, "{access:#x}");
            assert_eq!(record([0x80, 0x80], [access, 0x80]), why::ACCESS, "{access:#x}");
        }
        for sync in [0x100, 0x4000, 0x80_0000, 0x100_0000] {
            assert_eq!(record([0x80, sync], [0x10, 0x80]), why::RAYS);
        }
        assert_eq!(record([0x80, 0x80], [0x10, 0x4000]), why::RAYS);
        assert_eq!(record([0x80, 0x801], [0x8000, 0]), why::RAYS | why::SYNC | why::ACCESS);
    }

    #[test]
    fn pages_shown_twice_are_known_by_their_buffer() {
        let mut s = Shown::default();
        // Two views that follow each other in one buffer, and one of another.
        s.add(1, [(7, 0, PAGE), (7, PAGE, 2 * PAGE), (8, 5 * PAGE, PAGE)].into_iter());
        assert_eq!(s.spans[&1], [(7, 0, 3), (8, 5, 6)]);
        assert!(s.any(7, 0, 4) && s.any(7, 3 * PAGE - 1, 3 * PAGE) && !s.any(7, 3 * PAGE, 9 * PAGE));
        assert!(!s.any(8, 0, 5 * PAGE) && s.any(8, 0, 5 * PAGE + 1) && !s.any(8, 6 * PAGE, 7 * PAGE) && !s.any(9, 0, PAGE));
        // A second span over some of the same: the pages stay known until both are gone.
        s.add(2, [(7, 2 * PAGE, PAGE)].into_iter());
        assert!(s.remove(1));
        assert!(!s.any(7, 0, 2 * PAGE) && s.any(7, 2 * PAGE, 3 * PAGE) && !s.any(8, 0, 9 * PAGE));
        assert!(s.remove(2) && !s.remove(2) && !s.remove(3));
        assert!(s.pages.is_empty() && s.spans.is_empty());
    }

    #[test]
    fn an_answer_is_kept_while_nothing_changed() {
        let looks = std::cell::Cell::new(0);
        let ask = |va, len, stood, answer| {
            kept(va, len, stood, |_, _| {
                looks.set(looks.get() + 1);
                answer
            })
        };
        assert_eq!((ask(0x1000, 16, 3, 0), looks.get()), (0, 1));
        assert_eq!((ask(0x1000, 16, 3, 9), looks.get()), (0, 1));
        assert_eq!((ask(0x1000, 32, 3, 9), looks.get()), (9, 2));
        assert_eq!((ask(0x1000, 32, 4, 0), looks.get()), (0, 3));
        // Address 0 is never kept.
        assert_eq!((ask(0, 0, 0, 1), ask(0, 0, 0, 2)), (1, 2));
    }

    #[test]
    fn a_submission_is_widened_command_by_command() {
        let (w, n) = (Stream::BARRIER_WORD, Stream::BARRIER_NARROW);
        // A copy whose operand looks like a narrow barrier keeps it.
        let copy = Kind::Copy as u64 | 6 << 16;
        let mut words = [w | n, copy, w | n, 1, 2, 3, 4, Stream::BARRIER_FRAG_WORD | n, w];
        widen(&mut words);
        assert_eq!(words, [w, copy, w | n, 1, 2, 3, 4, Stream::BARRIER_FRAG_WORD, w]);
        widen(&mut []);
        widen(&mut [0, w | n]);
    }
}
