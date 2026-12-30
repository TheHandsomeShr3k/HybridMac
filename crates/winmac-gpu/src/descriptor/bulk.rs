//! mac: `WINMAC_SLOT_LATE=1` and `WINMAC_SLOT_BULK=1` (off unless set): a view heap's slots of buffer views made when a
//! submission needs them, not at each draw, and in one pass over the heap.
//!
//! D3D12 lets a title write a table's descriptors until the list that reads them is submitted (root signature 1.0;
//! `DESCRIPTORS_VOLATILE` in 1.1). So every submission makes all slots told of before it runs ([`super::super::reports`]),
//! and the draw that looked at the same slots before made them early for nothing but what it asks of a texture: whether
//! its depth or a texel copy is needed first. No constant buffer view and no plain buffer view is ever asked that.
//!
//! * `WINMAC_SLOT_LATE=1`: a draw passes such slots by, where the title's own stores tell of every slot they write.
//!   `check`: it makes them as before, and those it had to make are looked at: would the submission have made them? The
//!   number of those that nothing had told of by the next submission must stay 0.
//!   `close`: as `1`, and each list that closes makes what was told of so far ([`super::super::sync_closing`]), on its own
//!   thread: the submission, which the frame waits for, finds little left.
//!   With both a draw still looks at one slot in [`LOOKED_AT`], another each frame. If one is not made by the next
//!   submission and nothing told of it, a writer goes unheard: the whole heap is looked at, and draws make their slots
//!   again from there on ([`judge`]).
//! * `WINMAC_SLOT_BULK=1`: a submission makes them in [`MetalHeap::bulk`]: one look at a slot, one lock for 256 slots, one
//!   table of the wraps found, by 64 KiB page. Whatever does not fit goes the way it went, before anything was changed.
//!   `check`: they are made as before, then worked out this way too and compared, word by word (must not differ).
//!
//! A slot whose wrap went is null until it is made again. A draw that named it did that; with `WINMAC_SLOT_LATE=1` the
//! next submission does, whether a new wrap came or not ([`super::forget_uses`]).
//!
//! The words a slot gets are the same on both paths (`super::slotprobe`, `bulk`).

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Late {
    Off,
    Check,
    On,
    Close,
}

impl Late {
    /// Whether draws pass the slots by.
    #[inline]
    pub(crate) fn passes(self) -> bool {
        matches!(self, Late::On | Late::Close)
    }

    /// The switch's value.
    pub(crate) fn value(self) -> &'static str {
        match self {
            Late::Off => "0",
            Late::Check => "check",
            Late::On => "1",
            Late::Close => "close",
        }
    }
}

fn late_of(value: Option<&str>) -> Late {
    match value.map(str::trim) {
        Some("1") => Late::On,
        Some("check") => Late::Check,
        Some("close") => Late::Close,
        _ => Late::Off,
    }
}

/// What draws do with the slots of buffer views: `WINMAC_SLOT_LATE`, until a slot is found that nothing told of ([`judge`]).
#[inline]
pub(crate) fn late() -> Late {
    let set = late_set();
    if set.passes() && GAVE_UP.load(Ordering::Relaxed) { Late::Off } else { set }
}

/// `WINMAC_SLOT_LATE`, whatever was found since: lists recorded before still leave their slots to their submission. Needs
/// [`direct::on`], whose shapes say which records are of plain buffers.
pub(crate) fn late_set() -> Late {
    #[cfg(any(test, feature = "slotprobe"))]
    if let Some(forced) = FORCED_LATE.get() {
        return forced;
    }
    static MODE: std::sync::OnceLock<Late> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        let wanted = late_of(std::env::var("WINMAC_SLOT_LATE").ok().as_deref());
        let mode = if direct::on() { wanted } else { Late::Off };
        match (wanted, mode) {
            (Late::Off, _) => {}
            (_, Late::Off) => tracing::warn!("WINMAC_SLOT_LATE ignored: needs WINMAC_SLOT_DIRECT=1"),
            (_, Late::On) => tracing::info!("WINMAC_SLOT_LATE=1: heap slots of buffer views are made at the submission, not at the draw"),
            // (By the words in brackets a starter knows this program. The one before takes the switch too, and may lose a slot.)
            (_, Late::Close) => tracing::info!("WINMAC_SLOT_LATE=close: heap slots of buffer views are made as lists close, the rest at the submission (one closing list at a time)"),
            (_, Late::Check) => tracing::info!("WINMAC_SLOT_LATE=check: heap slots of buffer views made at the draw that nothing told of are counted"),
        }
        mode
    })
}

#[cfg(any(test, feature = "slotprobe"))]
thread_local! {
    /// `WINMAC_SLOT_LATE` as a test or `super::slotprobe` has it on its thread.
    pub(crate) static FORCED_LATE: std::cell::Cell<Option<Late>> = const { std::cell::Cell::new(None) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Bulk {
    Off,
    Check,
    On,
}

fn bulk_of(value: Option<&str>) -> Bulk {
    match value.map(str::trim) {
        Some("1") => Bulk::On,
        Some("check") => Bulk::Check,
        _ => Bulk::Off,
    }
}

/// `WINMAC_SLOT_BULK`. Needs [`direct::on`], whose words it writes.
pub(super) fn mode() -> Bulk {
    static MODE: std::sync::OnceLock<Bulk> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        let wanted = bulk_of(std::env::var("WINMAC_SLOT_BULK").ok().as_deref());
        let mode = if direct::on() { wanted } else { Bulk::Off };
        match (wanted, mode) {
            (Bulk::Off, _) => {}
            (_, Bulk::Off) => tracing::warn!("WINMAC_SLOT_BULK ignored: needs WINMAC_SLOT_DIRECT=1"),
            (_, Bulk::On) => tracing::info!("WINMAC_SLOT_BULK=1: told heap slots of buffer views are made in one pass"),
            (_, Bulk::Check) => tracing::info!("WINMAC_SLOT_BULK=check: told heap slots of buffer views are made as before and compared with what the one pass gives"),
        }
        mode
    })
}

/// `WINMAC_SLOT_BULK=1`.
pub(crate) fn on() -> bool {
    mode() == Bulk::On
}

/// Held by a submission from the taking of the told slots until they are made, with `WINMAC_SLOT_LATE`: a submission of
/// another thread's must not find the marks of its lists' slots taken and the slots not made yet.
pub(crate) static TAKING: Mutex<()> = Mutex::new(());

/// Slots made by [`MetalHeap::bulk`], given on to the other path, and wraps looked up.
static MADE: [AlignedAtomicU64; 3] = [const { AlignedAtomicU64::new(0) }; 3];

/// `WINMAC_SLOT_LATE=check`: slots draws would have passed by, and of those the ones they had to make: told of, null since
/// their wrap went, met while they were made elsewhere (a submission's marks are taken: nothing can be said), told of
/// between the draw and the next submission, told of by nothing.
static SEEN: [AlignedAtomicU64; 6] = [const { AlignedAtomicU64::new(0) }; 6];
const SEEN_ALL: usize = 0;
const SEEN_TOLD: usize = 1;
const SEEN_FORGOTTEN: usize = 2;
const SEEN_BUSY: usize = 3;
const SEEN_TOLD_AFTER: usize = 4;
const SEEN_UNTOLD: usize = 5;

/// Slots a draw found not made and that nothing had told of yet: the heap's first byte, the slot, its record's key and the
/// key of what it showed. The next submission judges them ([`judge`]).
static SUSPECTS: Mutex<Vec<(u64, u32, u64, u64)>> = Mutex::new(Vec::new());

/// With `WINMAC_SLOT_LATE`: the slots calls of ours are writing now, by the address of the first and of the one after the last.
/// `Create*View` and `CopyDescriptors*` write the records and then make the slots themselves (`super::super::record`,
/// `super::super::copy_simple`), and no mark tells of that. A draw of another thread may come between the two, the sooner the
/// more slots one call copies: it finds a slot that is not made, and nothing is lost.
static WRITING: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());

/// Held by a call of ours from before it writes the records of some slots until it has made them.
pub(crate) struct Writing(u64, u64);

/// `len` bytes of records from `at` on are about to be written by a call of ours.
#[inline]
pub(crate) fn writing(at: u64, len: u64) -> Option<Writing> {
    if late_set() == Late::Off {
        return None;
    }
    WRITING.lock().unwrap_or_else(|e| e.into_inner()).push((at, at + len));
    Some(Writing(at, at + len))
}

impl Drop for Writing {
    fn drop(&mut self) {
        let mut all = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(k) = all.iter().position(|&(from, to)| (from, to) == (self.0, self.1)) {
            all.swap_remove(k);
        }
    }
}

/// Whether a call of ours is writing the slot whose record is at `handle`, and makes it in a moment.
fn written_now(handle: u64) -> bool {
    WRITING.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|&(from, to)| (from..to).contains(&handle))
}

/// With `WINMAC_SLOT_LATE=1` and `close` a draw looks at one slot in this many it passes by, another one each frame.
const LOOKED_AT: u32 = 256;

/// Whether slot `index` is one draws look at in frame `frame` though they pass it by.
#[inline(always)]
pub(super) fn looks(index: u32, frame: u32) -> bool {
    index.wrapping_add(frame) & (LOOKED_AT - 1) == 0
}

/// Set for good once a slot was found that draws passed by and nothing told of: from then on draws make their slots.
static GAVE_UP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The submissions still to come that look at the whole heap for it: the one that found the slot, and the one after, for
/// draws that were passing slots by meanwhile.
static WHOLE_LOOKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Before a submission takes the marks of `twin`'s heap at `start`, `step` bytes a slot ([`TAKING`] held): the slots draws
/// found not made and with no mark. One that has its mark by now is made in time.
///
/// `check`: the draw made it; the others are counted. `1`, `close`: one that was made since is no matter either; any other
/// is of a writer that goes unheard, and ends the passing by. Whether the submission has to look at the whole heap.
pub(crate) fn judge(twin: &MetalHeap, start: u64, step: u64) -> bool {
    let late = late_set();
    let suspects = std::mem::take(&mut *SUSPECTS.lock().unwrap_or_else(|e| e.into_inner()));
    for (heap, index, wanted, found) in suspects {
        if heap == start && super::super::reports::marked(start, index) {
            SEEN[SEEN_TOLD_AFTER].fetch_add(1, Ordering::Relaxed);
            continue;
        }
        if late.passes() {
            // (Of another record since: its own store tells.)
            let handle = start + u64::from(index) * step;
            let same = heap == start
                && !written_now(handle)
                && crate::host::source_region(handle as usize).1
                && twin.not_made(index, handle).is_some_and(|(now, _)| now == wanted);
            if !same {
                continue;
            }
            if !GAVE_UP.swap(true, Ordering::Relaxed) {
                WHOLE_LOOKS.store(2, Ordering::Relaxed);
            }
        }
        SEEN[SEEN_UNTOLD].fetch_add(1, Ordering::Relaxed);
        static TOLD: AtomicU64 = AtomicU64::new(0);
        if TOLD.fetch_add(1, Ordering::Relaxed) < 16 {
            tracing::warn!(
                slot = index,
                record = format_args!("{wanted:#x}"),
                showed = format_args!("{found:#x}"),
                kind = super::super::inline::kind((wanted >> 32) as u32),
                "WINMAC_SLOT_LATE={}: {}",
                late.value(),
                if late.passes() {
                    "draws passed this slot of a buffer view by and nothing told of it: from here on they make their slots again"
                } else {
                    "a draw had to make this slot of a buffer view and nothing told of it: with =1 it would stay as it was"
                }
            );
        }
    }
    WHOLE_LOOKS.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1)).is_ok()
}

/// `WINMAC_SLOT_BULK=check`: slots compared, slots the one pass makes otherwise, slots made before their wrap came, and
/// slots that show their memory through another buffer than is found for it now.
static COMPARED: [AlignedAtomicU64; 4] = [const { AlignedAtomicU64::new(0) }; 4];

/// Closing lists that made slots, and how many ([`super::super::sync_closing`]).
static CLOSED: [AlignedAtomicU64; 2] = [const { AlignedAtomicU64::new(0) }; 2];

pub(crate) fn closed(runs: &[(u32, u32)]) {
    CLOSED[0].fetch_add(1, Ordering::Relaxed);
    CLOSED[1].fetch_add(runs.iter().map(|r| u64::from(r.1)).sum(), Ordering::Relaxed);
}

/// The lines with the frame summary.
pub(crate) fn log(frames: f64) {
    let each = |n: &AlignedAtomicU64| n.swap(0, Ordering::Relaxed) as f64 / frames.max(1.0);
    if late_set() == Late::Check {
        let [all, told, forgotten, busy] = [SEEN_ALL, SEEN_TOLD, SEEN_FORGOTTEN, SEEN_BUSY].map(|k| each(&SEEN[k]));
        let [after, untold] = [SEEN_TOLD_AFTER, SEEN_UNTOLD].map(|k| SEEN[k].swap(0, Ordering::Relaxed));
        tracing::info!(
            "metal slot late (WINMAC_SLOT_LATE=check): {untold} slots since the last line that =1 would have left as they were (must be 0); a frame: {all:.0} slots draws would pass by, \
             of them made here and told of {told:.0}, null since their wrap went {forgotten:.1}, met while they were made elsewhere {busy:.1}; {after} told of only after the draw"
        );
    } else if late_set() != Late::Off {
        let ([lists, early], looked) = ([0, 1].map(|k| each(&CLOSED[k])), each(&SEEN[SEEN_ALL]));
        let untold = SEEN[SEEN_UNTOLD].swap(0, Ordering::Relaxed);
        tracing::info!(
            "metal slot late (WINMAC_SLOT_LATE={}): draws {} slots of buffer views by; {early:.0} told slots a frame looked at by {lists:.1} closing lists; \
             {looked:.0} a frame looked at by draws to be sure, {untold} since the last line that nothing told of (must be 0)",
            late_set().value(),
            if GAVE_UP.load(Ordering::Relaxed) { "NO LONGER pass" } else { "pass" }
        );
    }
    match mode() {
        Bulk::Off => {}
        Bulk::On => {
            let [made, rest, looked] = [0, 1, 2].map(|k| each(&MADE[k]));
            tracing::info!("metal slot bulk (WINMAC_SLOT_BULK=1): {made:.0} slots a frame made in one pass, {rest:.0} left to the other path, {looked:.0} wraps looked up");
        }
        Bulk::Check => {
            let [compared, other, before, another] = [0, 1, 2, 3].map(|k| COMPARED[k].swap(0, Ordering::Relaxed));
            tracing::info!(
                "metal slot bulk (WINMAC_SLOT_BULK=check): {compared} slots made both ways since the last line, {other} differed (must be 0), {before} made before their wrap came, \
                 {another} through another buffer over the same memory"
            );
        }
    }
}

/// A wrap found before: its title addresses, GPU address and instance.
#[derive(Clone, Copy)]
struct Held {
    start: u64,
    end: u64,
    gpu: u64,
    wrap_id: u64,
    /// The 64 KiB page last named here, and the pass and chunk of slots it was named and the wrap's use noted in
    /// ([`HeldPages::settled`]).
    page: u64,
    noted: u64,
}

const HELD: usize = 1024;

/// The wraps a thread found last by the 64 KiB page asked for, while nothing moved ([`crate::metal::memory::move_epoch`]).
struct HeldPages {
    epoch: u64,
    /// The passes of [`MetalHeap::bulk`] on this thread so far.
    passes: u32,
    pages: Box<[Held; HELD]>,
}

thread_local! {
    static PAGES: std::cell::RefCell<Option<HeldPages>> = const { std::cell::RefCell::new(None) };
}

impl HeldPages {
    fn empty() -> HeldPages {
        let none = Held { start: 1, end: 0, gpu: 0, wrap_id: 0, page: u64::MAX, noted: u64::MAX };
        HeldPages { epoch: u64::MAX, passes: 0, pages: vec![none; HELD].into_boxed_slice().try_into().unwrap_or_else(|_| unreachable!()) }
    }

    /// Of the epoch the caller reads under `BUILDING.read()`: no wrap goes meanwhile.
    fn at_epoch(&mut self, epoch: u64) {
        if self.epoch != epoch {
            self.epoch = epoch;
            for h in self.pages.iter_mut() {
                (h.start, h.end) = (1, 0);
            }
        }
    }

    #[inline(always)]
    fn of(&mut self, va: u64) -> &mut Held {
        &mut self.pages[(va >> 16) as usize & (HELD - 1)]
    }

    /// The GPU address and wrap of `[va, va + len)` where one wrap (or, for `spans`, a span over several) has all of it.
    #[inline(always)]
    fn find(&mut self, va: u64, len: u32, spans: bool, looked: &mut u64) -> Option<(u64, u64)> {
        let h = self.of(va);
        if va >= h.start && va + u64::from(len) <= h.end {
            return Some((h.gpu + (va - h.start), h.wrap_id));
        }
        self.look(va, u64::from(len), spans, looked)
    }

    #[cold]
    #[inline(never)]
    fn look(&mut self, va: u64, len: u64, spans: bool, looked: &mut u64) -> Option<(u64, u64)> {
        *looked += 1;
        let (p, single) = crate::metal::memory::translate_checked(va, len).filter(|(p, _)| p.left as u64 >= len && p.wrap_id != 0 && p.handle != 0)?;
        if single {
            *self.of(va) = Held { start: va - p.wrap_offset, end: va + p.left as u64, gpu: p.gpu - p.wrap_offset, wrap_id: p.wrap_id, page: u64::MAX, noted: u64::MAX };
        } else if !spans {
            return None;
        }
        Some((p.gpu, p.wrap_id))
    }

    /// Whether the page of `va` was named and the use of wrap `wrap_id` noted in `pass`, a pass and a chunk of slots.
    #[inline(always)]
    fn settled(&mut self, va: u64, wrap_id: u64, pass: u64) -> bool {
        let h = self.of(va);
        h.noted == pass && h.page == va >> 16 && h.wrap_id == wrap_id
    }
}

/// Whether the record of key `key` (0: no view) is one a draw may leave to the submission: a constant buffer view, or a
/// placed view known to be of a plain buffer. (The first look at a shape is the other path's: it says no.)
#[inline]
pub(super) fn waits(key: u64) -> bool {
    use super::super::inline;
    let (i, generation) = (key as u32, (key >> 32) as u32);
    match inline::kind(generation) {
        inline::CONSTANT => true,
        inline::PLACED => direct::plain(i, generation),
        _ => false,
    }
}

/// What a slot of a buffer view gets.
#[derive(Clone, Copy)]
struct Made {
    /// Its entry: the GPU address, the stand-in for typed accesses (which it keeps when its wrap goes), the bytes shown.
    gpu: u64,
    view: u64,
    size: u32,
    /// Its view address words: 0 and 1, and 2 (3 is 0).
    shown: u64,
    records: u32,
    /// Its dword of the stride table.
    stride: u32,
    /// The wrap it is made from (0: none, a null constant buffer view), and the title address the page table names for it.
    wrap_id: u64,
    va: u64,
}

/// What a slot holds: its entry, its view address words, its dword of the stride table, the stand-in it keeps, its wrap.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Holds {
    entry: Entry,
    address: [u64; 2],
    stride: u32,
    null_view: u64,
    wrap_id: u64,
}

impl Made {
    #[inline(always)]
    fn holds(&self) -> Holds {
        Holds {
            entry: Entry { gpu: self.gpu, view: self.view, metadata: u64::from(self.size) },
            address: [self.shown, u64::from(self.records)],
            stride: self.stride,
            null_view: if self.wrap_id == 0 { 0 } else { self.view },
            wrap_id: self.wrap_id,
        }
    }
}

/// [`Made`] of the record of key `key`, `BUILDING` held; none where it is of no plain buffer view, or no wrap holds all of
/// it. `stand`: [`stand_in_default`].
#[inline(always)]
fn made_of(key: u64, stand: u64, held: &mut HeldPages, looked: &mut u64) -> Option<Made> {
    use super::super::inline;
    let (i, generation) = (key as u32, (key >> 32) as u32);
    match inline::kind(generation) {
        inline::CONSTANT => {
            let (va, size) = inline::constant_parts(i, generation);
            if va == 0 {
                return Some(Made { gpu: 0, view: stand, size: 0, shown: 0, records: 0, stride: 4, wrap_id: 0, va: 0 });
            }
            if size == 0 {
                return None;
            }
            let (gpu, wrap_id) = held.find(va, size, true, looked)?;
            given::mark(gpu, u64::from(size), Use::Constants);
            Some(Made { gpu, view: stand, size, shown: 0, records: 0, stride: 4, wrap_id, va })
        }
        inline::PLACED => {
            let (shape, base) = inline::placed_parts(i, generation);
            let raw = match direct::raw_of(shape, i, generation) {
                Ok(raw) if base != 0 => raw,
                _ => return None,
            };
            let va = base + raw.off;
            let (gpu, wrap_id) = held.find(va, raw.size, false, looked)?;
            given::mark(gpu, u64::from(raw.size), Use::view(raw.unordered));
            Some(Made { gpu, view: raw.stand, size: raw.size, shown: va & 0xffff_ffff_ffff, records: raw.records, stride: raw.stride, wrap_id, va })
        }
        _ => None,
    }
}

/// The key of the record at `handle` (0: no view).
///
/// # Safety
/// `handle` is a mapped descriptor slot in title memory.
#[inline(always)]
unsafe fn key_at(handle: u64) -> u64 {
    // SAFETY: the caller's; the tag is the record's first dword, the key's two halves are the two after it.
    let (tag, key) = unsafe { ((handle as *const u32).read_unaligned(), ((handle + 4) as *const u64).read_unaligned()) };
    if tag == VIEW_TAG { key } else { 0 }
}

/// The key a slot has when it shows the record at `handle` (0: no view).
#[inline]
fn wanted(handle: u64) -> u64 {
    // SAFETY: the callers pass a mapped descriptor slot in title memory.
    unsafe { key_at(handle) }
}

impl MetalHeap {
    /// Whether the record at `handle` is one a draw may leave to the submission ([`waits`]).
    #[inline]
    pub(crate) fn waits(&self, handle: u64) -> bool {
        waits(wanted(handle))
    }

    /// `WINMAC_SLOT_LATE` (`late`): whether a draw leaves slot `index` of the title heap at `start`, its record at `handle`,
    /// to the submission.
    #[inline]
    pub(crate) fn left(&self, late: Late, start: u64, index: u32, handle: u64) -> bool {
        if late == Late::Off || !super::super::reports::uses(start, self.count) || !self.waits(handle) {
            return false;
        }
        if late == Late::Check {
            self.checked(start, index, handle);
        } else if looks(index, crate::frame::current() as u32) {
            self.looked(start, index, handle);
        }
        late.passes()
    }

    /// The key of the record at `handle` and of what slot `index` shows, where they differ and the slot is not one that a
    /// submission makes since its wrap went ([`MetalHeap::sync_forgotten`]).
    fn not_made(&self, index: u32, handle: u64) -> Option<(u64, u64)> {
        let key = self.keys.get(index as usize)?;
        Some((wanted(handle), key.load(Ordering::Acquire))).filter(|&(wanted, found)| wanted != found && found != FORGOTTEN_KEY)
    }

    /// `WINMAC_SLOT_LATE=1` and `close`: a draw looks at slot `index`, which it passes by ([`looks`]). One that is not made
    /// and has no mark is judged by the next submission.
    #[cold]
    #[inline(never)]
    pub(super) fn looked(&self, start: u64, index: u32, handle: u64) {
        SEEN[SEEN_ALL].fetch_add(1, Ordering::Relaxed);
        if let Some((wanted, found)) = self.not_made(index, handle)
            && !super::super::reports::marked(start, index)
            && !written_now(handle)
        {
            SUSPECTS.lock().unwrap_or_else(|e| e.into_inner()).push((start, index, wanted, found));
        }
    }

    /// `WINMAC_SLOT_LATE=check`: a draw looks at slot `index`, which it would pass by. If it does not show its record:
    /// would the submission have made it?
    #[cold]
    #[inline(never)]
    pub(super) fn checked(&self, start: u64, index: u32, handle: u64) {
        SEEN[SEEN_ALL].fetch_add(1, Ordering::Relaxed);
        let Some(key) = self.keys.get(index as usize) else { return };
        let other = || Some((wanted(handle), key.load(Ordering::Acquire))).filter(|(wanted, found)| wanted != found);
        let marked = || super::super::reports::marked(start, index);
        let what = match other() {
            None => return,
            Some((_, FORGOTTEN_KEY)) => SEEN_FORGOTTEN,
            Some(_) if marked() => SEEN_TOLD,
            // A submission has the marks and may have this one's. (No waiting for it: this thread may hold a lock it takes.)
            Some(_) => match TAKING.try_lock() {
                Err(std::sync::TryLockError::WouldBlock) => SEEN_BUSY,
                _ => match other() {
                    None | Some((_, FORGOTTEN_KEY)) => SEEN_TOLD,
                    Some(_) if marked() => SEEN_TOLD,
                    // A call of ours writes a record and then makes its slot ([`WRITING`]): one met between the two is made in a
                    // moment. One whose call ended since we looked is made by now, or shows that it was written again.
                    Some(_) if written_now(handle) => SEEN_BUSY,
                    Some((wanted, found)) => {
                        if other().is_none_or(|(now, _)| now != wanted) {
                            SEEN[SEEN_BUSY].fetch_add(1, Ordering::Relaxed);
                        } else {
                            SUSPECTS.lock().unwrap_or_else(|e| e.into_inner()).push((start, index, wanted, found));
                        }
                        return;
                    }
                },
            },
        };
        SEEN[what].fetch_add(1, Ordering::Relaxed);
    }

    /// Makes the slots of `ranges` whose record is not the one they were made from; those not of buffer views, in another
    /// state than a plain slot or out of any wrap are added to `rest`, unchanged.
    pub(super) fn bulk(&self, ranges: &[(u32, u32)], start: u64, step: u64, rest: &mut Vec<(u32, u64)>) {
        let (Some((_, addresses, _)), Some(strides), false) = (&self.memory, &self.strides, self.slot_mip_idents.len() == 0) else {
            rest.extend(ranges.iter().flat_map(|&(a, b)| (a..b.min(self.count)).map(move |i| (i, start + u64::from(i) * step))));
            return;
        };
        let (words, strides) = (addresses.at.cast::<[u64; 2]>(), strides.at.cast::<u32>());
        let stand = stand_in_default();
        // Word `slot * row` of each, `slot` below our count: every one of them has a word for each slot (but for shadows,
        // which a heap may not keep).
        let (keys, row) = self.keys.words();
        let (nulls, null_row) = self.slot_nulls.words();
        let (mips, mip_row) = self.slot_mip_idents.words();
        let (shadows, shadow_row) = self.slot_shadows.words();
        let shadows = if self.slot_shadows.len() == 0 { std::ptr::null() } else { shadows };
        assert!(null_row == row && mip_row == row && (shadows.is_null() || shadow_row == row));
        assert!([self.keys.len(), self.slot_nulls.len(), self.slot_mip_idents.len(), self.slot_wraps.len()].iter().all(|&n| n >= self.count as usize));
        let mut uses: Vec<(u64, u32)> = Vec::new();
        // Textures the slots showed: released once the locks are gone.
        let mut drops: Vec<DeferredDrop> = Vec::new();
        let (mut other, mut looked, rest_before) = (0u64, 0u64, rest.len());
        let mut held = PAGES.take().unwrap_or_else(HeldPages::empty);
        held.passes = held.passes.wrapping_add(1);
        {
            let _building = crate::metal::memory::BUILDING.read().unwrap_or_else(|e| e.into_inner());
            held.at_epoch(crate::metal::memory::move_epoch());
            let mut stripe: Option<(u32, std::sync::MutexGuard<'_, SlotMap>)> = None;
            for &(first, end) in ranges {
                let end = end.min(self.count);
                let mut index = first;
                while index < end {
                    let (word, stop) = ((index >> 6) as usize, ((index | 63) + 1).min(end));
                    if stripe.as_ref().is_none_or(|(s, _)| *s != index >> 8) {
                        drop(stripe.take());
                        let sid = (index as usize >> 8) & (SLOT_LOCKS - 1);
                        stripe = Some((index >> 8, self.slot_locks[sid].lock().unwrap_or_else(|e| e.into_inner())));
                    }
                    // The slots of the word whose record is another.
                    let mut changed = 0u64;
                    for index in index..stop {
                        // SAFETY: the caller verified the region containing the slot is mapped; the slot is below our count.
                        let (key, shown) = unsafe { (key_at(start + u64::from(index) * step), (*keys.add(index as usize * row)).load(Ordering::Acquire)) };
                        changed |= u64::from(key != shown) << (index & 63);
                    }
                    (index, other) = (stop, other + u64::from(changed.count_ones()));
                    if changed == 0 {
                        continue;
                    }
                    // A depth texture's slot, a texback view's, one the GPU has yet to write: the other path.
                    let odd = self.depth_bits[word].load(Ordering::Relaxed)
                        | self.texback_bits[word].load(Ordering::Relaxed)
                        | self.late_bits[word].load(Ordering::Acquire);
                    let textures = self.tex_bits[word].load(Ordering::Relaxed);
                    let chunk = (word << 6 >> WRAP_CHUNK_SHIFT) as u32;
                    let pass = u64::from(held.passes) << 32 | u64::from(chunk);
                    while changed != 0 {
                        let bit = changed.trailing_zeros();
                        changed &= changed - 1;
                        let index = (word as u32) << 6 | bit;
                        let (idx, handle) = (index as usize, start + u64::from(index) * step);
                        // SAFETY: as above.
                        let key = unsafe { key_at(handle) };
                        // SAFETY: below our count.
                        let shadow = !shadows.is_null() && unsafe { (*shadows.add(idx * row)).load(Ordering::Relaxed) } != 0;
                        if key == 0 || shadow || odd >> bit & 1 != 0 {
                            rest.push((index, handle));
                            continue;
                        }
                        let Some(made) = made_of(key, stand, &mut held, &mut looked) else {
                            rest.push((index, handle));
                            continue;
                        };
                        if made.wrap_id != 0 && !held.settled(made.va, made.wrap_id, pass) {
                            self.settle(&mut held, made.va, made.size, made.wrap_id, pass, &mut uses);
                        }
                        // As `direct`'s `put`, in its order.
                        let new = made.holds();
                        new.entry.note_shown();
                        // SAFETY: below our count.
                        unsafe {
                            (*nulls.add(idx * row)).store(new.null_view, Ordering::Relaxed);
                            self.slot_wraps.get_unchecked(idx).store(new.wrap_id, Ordering::Relaxed);
                        }
                        if textures >> bit & 1 != 0
                            && let Some((_, stripe)) = &mut stripe
                        {
                            self.leave_texture(stripe, index, &mut drops);
                        }
                        // SAFETY: `index` is below our count: the entries hold as many, the view addresses 16 bytes and the
                        // stride table a dword a slot; the slot has no late entry (`odd`).
                        unsafe {
                            (*mips.add(idx * row)).store(0, Ordering::Relaxed);
                            write_entry(self.entries.add(idx), new.entry);
                            words.add(idx).write(new.address);
                            strides.add(idx).write_volatile(new.stride);
                            (*keys.add(idx * row)).store(key, Ordering::Release);
                        }
                    }
                }
            }
            drop(stripe);
            if !uses.is_empty() {
                self.note_uses_batch(&mut uses);
            }
        }
        drop(drops);
        PAGES.set(Some(held));
        let left = (rest.len() - rest_before) as u64;
        for (n, more) in MADE.iter().zip([other - left, left, looked]) {
            if more != 0 {
                n.fetch_add(more, Ordering::Relaxed);
            }
        }
    }

    /// Before a slot of chunk and pass `pass` shows `[va, va + size)` of wrap `wrap_id`: its page is named, and the wrap's
    /// use by the chunk is one to note (`uses`) if it is not noted yet. Once for a page, chunk and pass
    /// ([`HeldPages::settled`]).
    #[cold]
    #[inline(never)]
    fn settle(&self, held: &mut HeldPages, va: u64, size: u32, wrap_id: u64, pass: u64, uses: &mut Vec<(u64, u32)>) {
        pages::name_covered(va, u64::from(size));
        let chunk = pass as u32;
        if !self.chunk_has_wrap(chunk, wrap_id) && uses.last() != Some(&(wrap_id, chunk)) {
            uses.push((wrap_id, chunk));
        }
        let h = held.of(va);
        // (A span over several wraps is none of those held.)
        if h.wrap_id == wrap_id {
            (h.page, h.noted) = (va >> 16, pass);
        }
    }

    /// [`MetalHeap::sync_ranges`] with [`MetalHeap::bulk`] first.
    pub(super) fn bulk_ranges(&self, ranges: &[(u32, u32)], start: u64, step: u64) {
        let mut rest = CHANGED.take();
        self.bulk(ranges, start, step, &mut rest);
        if !rest.is_empty() {
            self.sync_changed(&rest);
        }
        recycle(&mut rest);
        CHANGED.set(rest);
    }

    /// `WINMAC_SLOT_BULK=check`: [`MetalHeap::sync_ranges`] as it was, and the slots of buffer views as it left them compared
    /// with what [`MetalHeap::bulk`] gives. How many were, and how many differ.
    pub(super) fn bulk_checked(&self, ranges: &[(u32, u32)], start: u64, step: u64) -> (u64, u64) {
        self.sync_ranges_each(ranges, start, step);
        let (Some((_, addresses, _)), Some(strides)) = (&self.memory, &self.strides) else {
            return (0, 0);
        };
        let (words, strides) = (addresses.at.cast::<[u64; 2]>(), strides.at.cast::<u32>());
        let (stand, mut looked) = (stand_in_default(), 0);
        let (mut compared, mut other, mut before, mut another) = (0u64, 0u64, 0u64, 0u64);
        let mut held = PAGES.take().unwrap_or_else(HeldPages::empty);
        {
            let _building = crate::metal::memory::BUILDING.read().unwrap_or_else(|e| e.into_inner());
            held.at_epoch(crate::metal::memory::move_epoch());
            for index in ranges.iter().flat_map(|&(first, end)| first..end.min(self.count)) {
                let (idx, bit) = (index as usize, 1u64 << (index & 63));
                let _stripe = self.slot_locks[(idx >> 8) & (SLOT_LOCKS - 1)].lock().unwrap_or_else(|e| e.into_inner());
                let key = wanted(start + u64::from(index) * step);
                // (Written again meanwhile, or no view: the other path's. One the GPU has yet to write is, too.)
                if key == 0 || self.keys[idx].load(Ordering::Acquire) != key || self.late_bits[idx >> 6].load(Ordering::Acquire) & bit != 0 {
                    continue;
                }
                let Some(made) = made_of(key, stand, &mut held, &mut looked) else { continue };
                let new = made.holds();
                compared += 1;
                // SAFETY: `index` is below our count: the entries hold as many, the view addresses 16 bytes and the stride
                // table a dword a slot; whoever writes them holds the slot's lock.
                let (entry, address, stride) = unsafe { (self.entries.add(idx).read_volatile(), words.add(idx).read(), strides.add(idx).read_volatile()) };
                let (null_view, wrap_id) = (self.slot_nulls[idx].load(Ordering::Relaxed), self.slot_wraps[idx].load(Ordering::Relaxed));
                let old = Holds { entry, address, stride, null_view, wrap_id };
                // It shows no texture, depth texture, texback view or shadow any more.
                let shows = [&self.tex_bits, &self.depth_bits, &self.texback_bits].iter().any(|bits| bits[idx >> 6].load(Ordering::Relaxed) & bit != 0)
                    || [self.slot_mip_idents.get(idx).map(|s| s.load(Ordering::Relaxed)), self.slot_shadows.get(idx).map(|s| s.load(Ordering::Relaxed) as u64)].iter().any(|s| s.is_some_and(|s| s != 0));
                if old == new && !shows {
                    continue;
                }
                if wrap_id == 0 && new.wrap_id != 0 && !shows {
                    // Made with no wrap there, and the wrap has come: the next submission makes it again.
                    before += 1;
                    continue;
                }
                // Over several wraps, and made from a span that is not the first found now: a longer one has come.
                let through = Holds { entry: Entry { gpu: entry.gpu, ..new.entry }, wrap_id, ..new };
                if old == through && !shows && new.wrap_id != 0 && crate::metal::memory::shown(made.va, &|p| p.3 == entry.gpu) {
                    another += 1;
                    continue;
                }
                other += 1;
                static TOLD: AtomicU64 = AtomicU64::new(0);
                if TOLD.fetch_add(1, Ordering::Relaxed) < 16 {
                    tracing::warn!(slot = index, record = format_args!("{key:#x}"), shows, "WINMAC_SLOT_BULK=check: the one pass makes this slot otherwise: {new:x?}, and it is {old:x?}");
                }
            }
        }
        PAGES.set(Some(held));
        for (n, more) in COMPARED.iter().zip([compared, other, before, another]) {
            n.fetch_add(more, Ordering::Relaxed);
        }
        (compared, other)
    }
}

#[cfg(test)]
#[path = "closing_tests.rs"]
mod closing_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_takes_one_and_check() {
        assert_eq!(
            [None, Some("0"), Some("1"), Some("check"), Some("close"), Some(" 1 ")].map(late_of),
            [Late::Off, Late::Off, Late::On, Late::Check, Late::Close, Late::On]
        );
        assert_eq!([None, Some("0"), Some("1"), Some("check"), Some("2")].map(bulk_of), [Bulk::Off, Bulk::Off, Bulk::On, Bulk::Check, Bulk::Off]);
    }

    const STEP: u64 = 32;

    /// 64 KiB of title memory with a wrap, and a title heap of 64 slots with a twin.
    struct World {
        block: u64,
        heap: u64,
        twin: Arc<MetalHeap>,
    }

    /// Fresh title memory with a buffer of the title's over it; the tests' process keeps it. (Without one, a slot's address
    /// in it names the 4 MiB around it, [`pages::name_holding`]: other tests' memory too, and one wants some with no name.)
    fn title_memory(len: usize) -> u64 {
        // SAFETY: a fresh allocation of ours.
        let at = unsafe { VirtualAlloc(std::ptr::null(), len, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as u64;
        assert_ne!(at, 0);
        pages::name_buffer(at, len as u64);
        at
    }

    impl World {
        fn new(test: &str) -> Option<World> {
            let Some(twin) = MetalHeap::new(false, 64) else {
                println!("SKIPPED {test}: no Metal bridge");
                return None;
            };
            let [block, heap] = [(); 2].map(|_| title_memory(1 << 16));
            crate::metal::memory::wrap(block as usize, 1 << 16);
            Some(World { block, heap, twin })
        }

        /// The title writes `view` into slot `index`.
        fn write(&self, index: u32, view: &View) {
            let [i, generation] = super::super::super::inline::words(view, true).expect("named whole");
            // SAFETY: inside the title heap.
            unsafe { ((self.heap + u64::from(index) * STEP) as *mut [u32; 3]).write([VIEW_TAG, i, generation]) };
        }

        /// A raw view of 4,096 bytes from `at` on, by a buffer placed there.
        fn raw(&self, at: u64) -> View {
            let mut desc = [0u32; 16];
            (desc[0], desc[1], desc[2], desc[6], desc[8], desc[10], desc[11]) = (39, 1, 0x1688, 1024, 1, at as u32, (at >> 32) as u32);
            View::Placed(false, [1, 0, 0, 0, 0x1_0000, 0, 1, 1 | 1 << 16, 0, 1, 0, 1, 0, 0], desc)
        }

        /// The entry, the view address words' slot and the stride of slot `index`.
        fn shows(&self, index: usize) -> (Entry, u32) {
            self.twin.peek(index).expect("a slot")
        }
    }

    /// `w`'s heap is the marked one, and no other test's submission takes marks, judges slots or holds [`TAKING`] meanwhile.
    fn alone(w: &World) -> (impl Sized + use<>, impl Sized + use<>) {
        (super::super::super::reports::tests::adopted(w.heap, 64), super::super::super::exclusive_sync())
    }

    /// The one pass makes what the other path makes, and the check says so; a word that is another is seen.
    #[test]
    fn the_check_compares_both_ways() {
        let Some(w) = World::new("the_check_compares_both_ways") else { return };
        for k in 0..20 {
            w.write(k, &View::Constant(w.block + 256 * u64::from(k), 256 * (1 + k % 5)));
            w.write(20 + k, &w.raw(w.block + 0x4000 + 1024 * u64::from(k)));
        }
        w.write(40, &View::Constant(0, 0));
        // (41 to 63 hold no view.)
        assert_eq!(w.twin.bulk_checked(&[(0, 64)], w.heap, STEP), (41, 0));
        assert!((0..40).all(|k| w.shows(k).0.gpu != 0));
        // The same by the one pass, in another twin.
        let other = MetalHeap::new(false, 64).expect("a heap");
        other.bulk_ranges(&[(0, 64)], w.heap, STEP);
        for k in 0..64 {
            assert_eq!(other.peek(k), w.twin.peek(k), "slot {k}");
        }
        // (Its view addresses too, which `peek` does not read.)
        assert_eq!(other.bulk_checked(&[(0, 64)], w.heap, STEP), (41, 0));
        // SAFETY: inside the stride table; no other thread uses it.
        unsafe { *w.twin.strides.as_ref().expect("strides").at.cast::<u32>().add(23) ^= 1 };
        assert_eq!(w.twin.bulk_checked(&[(0, 64)], w.heap, STEP), (41, 1));
    }

    /// The one pass makes no typed view: a draw makes its slot itself, whatever `WINMAC_SLOT_LATE` says. A raw one it leaves to
    /// the submission once its shape was looked at.
    #[test]
    fn a_typed_view_is_left_to_no_submission() {
        let Some(w) = World::new("a_typed_view_is_left_to_no_submission") else { return };
        let raw = w.raw(w.block + 0x1000);
        let View::Placed(written, place, mut desc) = w.raw(w.block + 0x2000) else { unreachable!() };
        (desc[0], desc[8]) = (41, 0);
        for (slot, view) in [&raw, &View::Placed(written, place, desc), &View::Constant(w.block, 256)].into_iter().enumerate() {
            w.write(slot as u32, view);
        }
        w.twin.bulk_ranges(&[(0, 3)], w.heap, STEP);
        assert!((0..3).all(|slot| !w.twin.needs_mirror(slot, w.heap + u64::from(slot) * STEP)));
        assert_eq!([0, 1, 2].map(|slot| w.twin.waits(w.heap + slot * STEP)), [true, false, true]);
    }

    /// A constant buffer view over two wraps is made from a span over them. A longer one from the same start, made since, is
    /// found first now: both show the view's memory, and the check says so. An address that is another is seen.
    #[test]
    fn a_slot_shown_through_another_buffer_is_no_difference() {
        use crate::metal::memory::{translate, wrap};
        let Some(w) = World::new("a_slot_shown_through_another_buffer_is_no_difference") else { return };
        let start = title_memory(3 << 16);
        for k in 0..3 {
            wrap(start as usize + (k << 16), 1 << 16);
        }
        let view = start + 0xff00;
        w.write(0, &View::Constant(view, 512));
        assert_eq!(w.twin.bulk_checked(&[(0, 1)], w.heap, STEP), (1, 0));
        let made = w.shows(0);
        translate(start, 3 << 16).expect("a longer span");
        assert_ne!(translate(view, 512).expect("a span").gpu, made.0.gpu, "the longer span is found first");
        assert_eq!(w.twin.bulk_checked(&[(0, 1)], w.heap, STEP), (1, 0));
        assert_eq!(w.shows(0), made);
        // SAFETY: the first of the twin's entries; no other thread uses it.
        unsafe { write_entry(w.twin.entries, Entry { gpu: made.0.gpu + 256, ..made.0 }) };
        assert_eq!(w.twin.bulk_checked(&[(0, 1)], w.heap, STEP), (1, 1));
    }

    /// A null constant buffer view that a draw makes in its slot is told from an address its list names (`metal::again`).
    #[test]
    fn a_null_constant_in_a_slot_is_not_its_lists() {
        use crate::metal::memory::{Pins, collecting, translate};
        let Some(w) = World::new("a_null_constant_in_a_slot_is_not_its_lists") else { return };
        for (index, late, own) in [(0, Late::Off, true), (1, Late::Check, false), (2, Late::On, false)] {
            let at = w.heap + u64::from(index) * STEP;
            w.write(index, &View::Constant(0, 256));
            FORCED_LATE.set(Some(late));
            let ((), slot) = collecting(|| w.twin.sync_indices(&mut [(index, at)]));
            let (_, root) = collecting(|| translate(0, 256));
            let (_, both) = collecting(|| {
                w.write(index, &View::Constant(0, 512));
                w.twin.sync_indices(&mut [(index, at)]);
                translate(0, 256)
            });
            FORCED_LATE.set(None);
            assert!(!w.twin.needs_mirror(index, at), "slot {index} is made");
            let missed = |pins: &Pins| (pins.had_miss, pins.own_miss);
            assert_eq!([&slot, &root, &both].map(missed), [(true, own), (true, true), (true, true)], "{late:?}");
            // Joined with another's, both stay known.
            let mut all = Pins::default();
            for (pins, now) in [(slot, (true, own)), (root, (true, true))] {
                all.extend_from(pins);
                assert_eq!(missed(&all), now, "{late:?}");
            }
        }
    }

    /// The submission looks a list's addresses up again where they can be elsewhere, and only there (`metal::again`). Each
    /// list fills 256 bytes at a place that is not where its address is: where the fill lands tells which it took.
    #[test]
    fn a_submission_looks_addresses_up_again_where_they_can_be_elsewhere() {
        use crate::metal::memory::{added_epoch, move_epoch, translate};
        let Some(w) = World::new("a_submission_looks_addresses_up_again_where_they_can_be_elsewhere") else { return };
        // (a miss, one of the list's own, memory added since it was begun, the switch), looked up again.
        let cases = [
            ((false, false, false, Late::Off), false),
            ((false, false, true, Late::Off), false),
            ((true, true, false, Late::Off), true),
            ((false, false, true, Late::Check), false),
            ((true, false, false, Late::Check), true),
            ((false, false, false, Late::On), false),
            ((false, false, true, Late::On), true),
            ((true, false, false, Late::On), true),
            ((true, true, false, Late::On), true),
            ((false, false, false, Late::Close), false),
            ((false, false, true, Late::Close), true),
        ];
        let done = w.block + 0xf000;
        // SAFETY: inside the test's own memory, which the GPU and the queue's worker write.
        let (read, clear) = (|at: u64| unsafe { (at as *const u64).read_volatile() }, |at: u64| unsafe { (at as *mut [u64; 32]).write_volatile([0; 32]) });
        for (k, ((had_miss, own_miss, added, late), looked_up)) in cases.into_iter().enumerate() {
            let [recorded, named] = [0, 0x100].map(|at| w.block + 0x200 * k as u64 + at);
            let (place, value) = (translate(recorded, 256).expect("wrapped"), k as u64 + 1);
            loop {
                let stands = (move_epoch(), added_epoch());
                let mut segment = crate::list::metal::Segment::default();
                segment.stream.fill(place.handle, place.offset, 256, value as u8);
                segment.stream.fix_place(0, 1, named, 256);
                segment.stream.sealed();
                (segment.pins.had_miss, segment.pins.own_miss) = (had_miss, own_miss);
                (segment.move_epoch, segment.added_epoch) = (stands.0, stands.1.wrapping_sub(u64::from(added)));
                segment.after = vec![(done, crate::queue::Written::Value(value), 8)];
                FORCED_LATE.set(Some(late));
                crate::metal::queue::hold(w.block as usize, Arc::new(segment));
                FORCED_LATE.set(None);
                let start = std::time::Instant::now();
                while read(done) != value {
                    assert!(start.elapsed().as_secs() < 5, "case {k}: the list never ended");
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                if (move_epoch(), added_epoch()) == stands {
                    assert_eq!([recorded, named].map(|at| read(at) != 0), [!looked_up, looked_up], "case {k}");
                    break;
                }
                // Another test added memory or took some away meanwhile: once more.
                for at in [recorded, named, done] {
                    clear(at);
                }
            }
        }
    }

    /// Every chunk of slots of every twin has the wraps noted its slots are made from, whatever the thread noted before: a
    /// wrap that goes looks for its slots there alone.
    #[test]
    fn the_one_pass_notes_each_wrap_for_each_chunk_and_twin() {
        let Some(w) = World::new("the_one_pass_notes_each_wrap_for_each_chunk_and_twin") else { return };
        let second = title_memory(1 << 16);
        crate::metal::memory::wrap(second as usize, 1 << 16);
        let slots = [(3, w.block), (4, w.block + 512), (1030, w.block), (1031, second), (1032, w.block + 1024), (1033, second + 256)];
        for (index, va) in slots {
            w.write(index, &View::Constant(va, 256));
        }
        for twin in [(); 2].map(|_| MetalHeap::new(false, 2048).expect("a heap")) {
            // (The title heap's 64 KiB hold as many slots.)
            twin.bulk_ranges(&[(0, 5), (1030, 1034)], w.heap, STEP);
            for (index, _) in slots {
                let wrap = twin.slot_wraps[index as usize].load(Ordering::Relaxed);
                assert_ne!(wrap, 0, "slot {index} is made");
                let uses = USES[wrap as usize & (USE_SHARDS - 1)].lock().unwrap_or_else(|e| e.into_inner());
                let noted = uses.as_ref().and_then(|map| map.get(&wrap)).is_some_and(|chunks| chunks.contains(&(Arc::as_ptr(&twin) as usize, index >> 10)));
                assert!(noted, "slot {index}'s wrap for its chunk");
            }
        }
    }

    /// With draws that pass slots by, a slot whose wrap went is made again by the next submission, though no new wrap
    /// came since the last.
    #[test]
    fn a_forgotten_slot_is_the_next_submissions() {
        let Some(w) = World::new("a_forgotten_slot_is_the_next_submissions") else { return };
        let _alone = alone(&w);
        w.write(5, &View::Constant(w.block + 512, 1024));
        w.twin.sync_ranges(&[(0, 64)], w.heap, STEP);
        w.twin.sync_forgotten(w.heap, STEP);
        let made = w.shows(5);
        assert_ne!(made.0.gpu, 0);
        FORCED_LATE.set(Some(Late::On));
        super::super::forget_uses(w.twin.slot_wraps[5].load(Ordering::Relaxed));
        assert_eq!(w.shows(5).0.gpu, 0, "null while no wrap holds it");
        w.twin.sync_forgotten(w.heap, STEP);
        FORCED_LATE.set(None);
        assert_eq!(w.shows(5), made);
    }

    /// While one submission makes the slots whose wrap went, another one whose draws passed them by does not go on.
    #[test]
    fn a_submission_waits_for_the_forgotten_slots_another_makes() {
        let Some(w) = World::new("a_submission_waits_for_the_forgotten_slots_another_makes") else { return };
        let _alone = alone(&w);
        w.write(5, &View::Constant(w.block + 512, 1024));
        w.twin.sync_ranges(&[(0, 64)], w.heap, STEP);
        w.twin.sync_forgotten(w.heap, STEP);
        let made = w.shows(5);
        FORCED_LATE.set(Some(Late::On));
        super::super::forget_uses(w.twin.slot_wraps[5].load(Ordering::Relaxed));
        FORCED_LATE.set(None);
        // The first is held up at the slot's lock, after it took the list of those slots.
        let mut held_up = Some(w.twin.slot_locks[0].lock().unwrap());
        // (Counted before the slot is looked at, which waits for its lock too.)
        let went_on = std::sync::atomic::AtomicU32::new(0);
        let (early, shown) = std::thread::scope(|s| {
            let submission = || {
                FORCED_LATE.set(Some(Late::On));
                w.twin.sync_forgotten(w.heap, STEP);
                went_on.fetch_add(1, Ordering::Relaxed);
                w.shows(5)
            };
            let first = s.spawn(submission);
            while !w.twin.forgotten.lock().unwrap().is_empty() {
                std::thread::yield_now();
            }
            let second = s.spawn(submission);
            std::thread::sleep(std::time::Duration::from_millis(100));
            let early = went_on.load(Ordering::Relaxed);
            held_up = None;
            (early, [first.join().unwrap(), second.join().unwrap()])
        });
        assert!(held_up.is_none());
        assert_eq!(early, 0, "the second went on before the slot was made");
        assert_eq!(shown, [made, made]);
    }

    /// Of the slots draws pass by and look at to be sure, one that is told of, made since or null since its wrap went is no
    /// matter. One that is not made and that nothing told of ends the passing by, and two submissions look at the whole heap.
    #[test]
    fn a_slot_nothing_told_of_ends_the_passing_by() {
        let Some(w) = World::new("a_slot_nothing_told_of_ends_the_passing_by") else { return };
        let _alone = alone(&w);
        let at = |index: u32| w.heap + u64::from(index) * STEP;
        // A slot in 256 is looked at, each of them once in 256 frames.
        assert!((0..2048).all(|index| (7..7 + 256).filter(|&frame| looks(index, frame)).count() == 1));
        FORCED_LATE.set(Some(Late::On));
        for index in 3..8 {
            w.write(index, &View::Constant(w.block + 256 * u64::from(index), 256));
        }
        // 3: told of before the draw; 4: after it; 5: made since, by a call of ours; 6: its wrap went; 8: written again since.
        w.write(8, &View::Constant(w.block + 4096, 256));
        super::super::super::reports::tests::store_marks(at(3));
        w.twin.keys[6].store(FORGOTTEN_KEY, Ordering::Release);
        for index in [3, 4, 5, 6, 8] {
            w.twin.looked(w.heap, index, at(index));
        }
        super::super::super::reports::tests::store_marks(at(4));
        w.twin.mirror(5, at(5));
        w.write(8, &View::Constant(w.block + 8192, 256));
        let untold = SEEN[SEEN_UNTOLD].load(Ordering::Relaxed);
        assert!(!judge(&w.twin, w.heap, STEP) && !GAVE_UP.load(Ordering::Relaxed));
        // 7, while a call of ours writes it: seen before the call began or during it, it is the call's.
        w.twin.looked(w.heap, 7, at(7));
        let call = writing(at(7), STEP);
        w.twin.looked(w.heap, 7, at(7));
        assert!(!judge(&w.twin, w.heap, STEP) && !GAVE_UP.load(Ordering::Relaxed));
        drop(call);
        // 7: told of by nothing.
        w.twin.looked(w.heap, 7, at(7));
        assert_eq!((late(), late_set()), (Late::On, Late::On));
        let looks_at_all = [(); 3].map(|_| judge(&w.twin, w.heap, STEP));
        // (Draws make their slots again; lists recorded before still count on their submission.)
        let after = (late(), late_set());
        GAVE_UP.store(false, Ordering::Relaxed);
        FORCED_LATE.set(None);
        assert_eq!((looks_at_all, after), ([true, true, false], (Late::Off, Late::On)));
        assert_eq!(SEEN[SEEN_UNTOLD].load(Ordering::Relaxed), untold + 1);
    }

    /// `WINMAC_SLOT_LATE=check` tells a slot nothing told of from one that was told of, even after the draw.
    #[test]
    fn the_check_finds_what_nothing_told_of() {
        let Some(w) = World::new("the_check_finds_what_nothing_told_of") else { return };
        let _alone = alone(&w);
        FORCED_LATE.set(Some(Late::Check));
        let seen = || SEEN.each_ref().map(|n| n.load(Ordering::Relaxed));
        let before = seen();
        let since = |now: [u64; 6]| std::array::from_fn::<u64, 6, _>(|k| now[k] - before[k]);
        let at = |index: u32| w.heap + u64::from(index) * STEP;
        for index in [3, 4, 5] {
            w.write(index, &View::Constant(w.block, 256));
        }
        super::super::super::reports::tests::store_marks(at(3));
        for index in [3, 4, 5] {
            assert!(!w.twin.left(Late::Check, w.heap, index, at(index)), "the draw makes it");
        }
        // Slot 4's store tells of it only now; slot 5's never does.
        super::super::super::reports::tests::store_marks(at(4));
        assert!(!judge(&w.twin, w.heap, STEP), "no look at the whole heap: the draws made them");
        assert_eq!(since(seen()), [3, 1, 0, 0, 1, 1], "all, told, forgotten, busy, told after, untold");
        // A call of ours has written 7 and 8 and is about to make them: nothing is missed. Told of by nothing once it is over.
        let call = writing(at(7), 2 * STEP);
        for index in [6, 7, 8, 9] {
            w.write(index, &View::Constant(w.block + 512, 256));
            assert!(!w.twin.left(Late::Check, w.heap, index, at(index)));
        }
        drop(call);
        assert!(!judge(&w.twin, w.heap, STEP) && WRITING.lock().unwrap().is_empty());
        assert_eq!(since(seen()), [7, 1, 0, 2, 1, 3], "6 and 9 are beside the call's slots");
        assert!(!w.twin.left(Late::Check, w.heap, 7, at(7)));
        judge(&w.twin, w.heap, STEP);
        assert_eq!(since(seen()), [8, 1, 0, 2, 1, 4]);
        // A slot that shows its record is no matter; with `=1` the draw passes by.
        w.twin.sync_ranges(&[(3, 6)], w.heap, STEP);
        assert!(!w.twin.left(Late::Check, w.heap, 5, at(5)) && w.twin.left(Late::On, w.heap, 5, at(5)));
        judge(&w.twin, w.heap, STEP);
        assert_eq!(since(seen())[1..], [1, 0, 2, 1, 4]);
        FORCED_LATE.set(Some(Late::Off));
        assert!(writing(at(7), STEP).is_none(), "off: nobody asks");
        FORCED_LATE.set(None);
        // Another heap at the same place, of another size, is not told of.
        assert!(!super::super::super::reports::uses(w.heap, 63) && super::super::super::reports::uses(w.heap, 64));
    }
}
