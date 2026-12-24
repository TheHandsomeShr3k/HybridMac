//! mac: `WINMAC_SLOT_RUN=1` (off unless set): the slots a draw stage's tables name, looked at and mirrored in one go.
//!
//! Some 9,000 draw stages a frame name about eight new slots each. Before, a stage's slots were looked at one by one,
//! the changed ones gathered and sorted, and then looked at again under the locks of `MetalHeap::sync_changed`, which
//! took its lists out of the thread and put them back, by way of values of 150 bytes and more. Here a [`Run`] takes the
//! locks at the first changed slot, keeps them until the stage has been gone through, and writes each changed slot where
//! it finds it.
//!
//! What else it does its own way, each with the same words written in the end (`super::slotprobe`):
//!
//! * a view of a texture is asked for among the kept texture entries first, not after three looks into the maps of kept
//!   buffer views, and in the thread's own copy of them ([`SHOWN`]);
//! * its texture is held once and moved into the slot, not held three times and let go twice;
//! * what the slot showed is kept in a word beside its key (`super::SlotMap::Rows`), not in a map;
//! * the slot builders' lock has a lane for each thread (`crate::metal::gate`), the stripes' locks a cache line each;
//! * the wraps' uses are kept under hashes of one multiplication (`super::UseBuild`);
//! * counts of all threads are added to every 64 runs, not at every slot;
//! * the cache lines of all the stage's slots are asked for before the first is looked at ([`ahead`]): the title goes
//!   round a ring of over a million slots, so what is kept for one has left the caches when it comes round again, and
//!   the lines came one after the other.

use super::*;
use crate::metal::gate::GateRead;
use crate::metal::texture::MetalTexture;
use std::cell::{Cell, RefCell};
use std::sync::MutexGuard;

/// Whether draw stages mirror their slots through a [`Run`]. Needs `WINMAC_SLOT_DIRECT`, whose writes it uses.
pub(crate) fn on() -> bool {
    #[cfg(any(test, feature = "slotprobe"))]
    if let Some(on) = FORCED.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let wanted = crate::switch::on("WINMAC_SLOT_RUN");
        let on = wanted && direct::on();
        if on {
            tracing::info!("WINMAC_SLOT_RUN=1: a draw stage's slots are looked at and mirrored in one go");
        } else if wanted {
            tracing::warn!("WINMAC_SLOT_RUN=1 ignored: needs WINMAC_SLOT_DIRECT=1");
        }
        on
    })
}

#[cfg(any(test, feature = "slotprobe"))]
thread_local! {
    pub(crate) static FORCED: Cell<Option<bool>> = const { Cell::new(None) };
}

/// A heap a table handle may lie in: its first slot's title address, the end, the bytes from slot to slot, its twin.
pub(crate) type Span<'a> = (u64, u64, u64, &'a MetalHeap);

/// One stage's going through its tables.
pub(crate) struct Run<'a, 'o> {
    /// Takes the depth textures the slots show, in the order `Recording::arguments_into` always took them: those of
    /// unchanged slots as they are met, those of changed ones by slot when their heap is done.
    depth: &'o mut Vec<(Arc<MetalTexture>, bool)>,
    /// Title resources of `crate::texback` views, in the same order.
    pub(crate) texback: Vec<This>,
    /// Changed slots of `heap` that show a depth texture or a texback view.
    later: Vec<u32>,
    /// The heap the locks are held for.
    heap: Option<&'a MetalHeap>,
    stripe: Option<MutexGuard<'a, SlotMap>>,
    sid: usize,
    wraps: Option<crate::metal::memory::WrapCacheGuard>,
    building: Option<GateRead<'static>>,
    /// Uses of wraps to note, textures and views to let go of once the locks are gone.
    noted: Vec<(u64, u32)>,
    gone: Vec<Arc<MetalTexture>>,
    drops: Vec<DeferredDrop>,
    batch: direct::Batch,
    shown: u32,
    changed: u32,
    timed: Option<direct::Timed>,
    /// `WINMAC_SLOT_LATE`.
    late: Late,
}

thread_local! {
    static NOTED: Cell<Vec<(u64, u32)>> = const { Cell::new(Vec::new()) };
    static GONE: Cell<Vec<Arc<MetalTexture>>> = const { Cell::new(Vec::new()) };
    /// Runs since the last addition to the shared counts, and slots written from [`SHOWN`] in them.
    static COUNTS: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
}

impl<'a, 'o> Run<'a, 'o> {
    #[inline]
    pub(crate) fn new(depth: &'o mut Vec<(Arc<MetalTexture>, bool)>) -> Run<'a, 'o> {
        Run {
            depth,
            texback: Vec::new(),
            later: Vec::new(),
            heap: None,
            stripe: None,
            sid: usize::MAX,
            wraps: None,
            building: None,
            noted: Vec::new(),
            gone: Vec::new(),
            drops: Vec::new(),
            batch: direct::Batch::for_run(),
            shown: 0,
            changed: 0,
            timed: None,
            late: late(),
        }
    }

    /// Looks at the slots `offsets` (bytes) past the table handle `handle` in the heap of `span`, which holds it.
    ///
    /// The heap's title memory is mapped from its first slot to its end.
    #[inline]
    pub(crate) fn table(&mut self, span: Span<'a>, handle: u64, offsets: &[u32]) {
        let (start, end, step, heap) = span;
        let shift = step.is_power_of_two().then(|| step.trailing_zeros());
        let count = heap.count as usize;
        if self.late != Late::Off && super::super::reports::uses(start, heap.count) {
            return self.table_late(span, handle, offsets);
        }
        for &offset in offsets {
            let at = handle + u64::from(offset);
            if at < start || at >= end {
                continue;
            }
            let index = match shift {
                Some(shift) => (at - start) >> shift,
                None => (at - start) / step,
            } as u32;
            let idx = index as usize;
            if idx >= count {
                continue;
            }
            // SAFETY: inside the title heap's memory (above).
            let wanted = unsafe { wanted(at) };
            if heap.keys[idx].load(Ordering::Acquire) != wanted {
                self.change(heap, index, at);
            } else if heap.special(idx) {
                self.met(heap, index);
            }
        }
    }

    /// [`Run::table`] with `WINMAC_SLOT_LATE`: the slots of buffer views are the submission's. The lines of the others are
    /// asked for before the first of them is looked at ([`ahead`] asked for the records alone).
    #[inline(never)]
    fn table_late(&mut self, span: Span<'a>, handle: u64, offsets: &[u32]) {
        let (start, end, step, heap) = span;
        let shift = step.is_power_of_two().then(|| step.trailing_zeros());
        let frame = crate::frame::current() as u32;
        for offsets in offsets.chunks(32) {
            let (mut left, mut n) = ([(0u32, 0u64, 0u64); 32], 0);
            for &offset in offsets {
                let at = handle + u64::from(offset);
                if at < start || at >= end {
                    continue;
                }
                let index = match shift {
                    Some(shift) => (at - start) >> shift,
                    None => (at - start) / step,
                } as u32;
                let idx = index as usize;
                if index >= heap.count {
                    continue;
                }
                // SAFETY: inside the title heap's memory (above).
                let wanted = unsafe { wanted(at) };
                if bulk::waits(wanted) {
                    if self.late.passes() {
                        if bulk::looks(index, frame) {
                            heap.looked(start, index, at);
                        }
                        continue;
                    }
                    heap.checked(start, index, at);
                }
                ask(heap.keys.place(idx));
                ask(heap.entries.wrapping_add(idx).cast());
                left[n] = (index, at, wanted);
                n += 1;
            }
            for &(index, at, wanted) in &left[..n] {
                if heap.keys[index as usize].load(Ordering::Acquire) != wanted {
                    self.change(heap, index, at);
                } else if heap.special(index as usize) {
                    self.met(heap, index);
                }
            }
        }
    }

    /// Slot `index`, up to date, shows a depth texture or a texback view. (One this run has just written waits for its
    /// heap's end, however often the tables name it.)
    #[cold]
    #[inline(never)]
    fn met(&mut self, heap: &MetalHeap, index: u32) {
        if !self.later.contains(&index) || !self.heap.is_some_and(|h| std::ptr::eq(h, heap)) {
            self.take(heap, index);
        }
    }

    /// The depth texture and texback view slot `index` shows.
    fn take(&mut self, heap: &MetalHeap, index: u32) {
        if heap.shows_depth(index) {
            if heap.twin_due(index) {
                // `WINMAC_DEPTH_TWIN_LAZY`: the twin is made under the slot's stripe lock, and a thread never holds two.
                self.stripe = None;
            }
            self.depth.extend(heap.depth_at(index));
        }
        self.texback.extend(heap.texback_at(index));
    }

    /// Slot `index`, whose record at `at` is not the one its entry was made from, is written.
    #[inline(never)]
    fn change(&mut self, heap: &'a MetalHeap, index: u32, at: u64) {
        if !self.heap.is_some_and(|h| std::ptr::eq(h, heap)) {
            self.open(heap);
        }
        self.changed += 1;
        let idx = index as usize;
        let sid = (idx >> 8) & (SLOT_LOCKS - 1);
        if self.sid != sid || self.stripe.is_none() {
            // The other stripe is let go first: a thread never holds two.
            self.stripe = None;
            self.stripe = Some(heap.slot_locks[sid].lock().unwrap_or_else(|e| e.into_inner()));
            self.sid = sid;
        }
        // Read again under the stripe's lock, so that a slower thread does not write over a newer record.
        // SAFETY: as in `table`.
        let wanted = unsafe { wanted(at) };
        if heap.keys[idx].load(Ordering::Acquire) != wanted {
            self.write(heap, index, wanted);
        }
        if heap.special(idx) {
            self.later.push(index);
        }
    }

    /// Writes slot `index` as record key `key` says (0: no view), its stripe's lock held.
    #[inline]
    fn write(&mut self, heap: &'a MetalHeap, index: u32, key: u64) {
        let Some(stripe) = self.stripe.as_deref_mut() else { return };
        if key == 0 {
            self.drops.extend(heap.clear_in_stripe(stripe, index));
            return;
        }
        let (i, generation) = (key as u32, (key >> 32) as u32);
        let table_view = super::super::inline::kind(generation) == 0;
        let mut buffer = false;
        if table_view || direct::no_buffer(i, generation) {
            match heap.write_shown(stripe, index, key, table_view, &mut self.gone) {
                Asked::Written => {
                    self.shown += 1;
                    return;
                }
                Asked::Buffer => buffer = true,
                Asked::Unknown => {}
            }
        }
        if !heap.sampler && heap.write_direct(stripe, index, key, &mut self.noted, &mut self.gone, &mut self.batch) {
            if table_view && !buffer {
                buffer_shown(key);
            }
            return;
        }
        self.write_other(heap, index, key, i, generation);
    }

    /// [`Run::write`] by the ways of `MetalHeap::sync_changed`.
    #[cold]
    #[inline(never)]
    fn write_other(&mut self, heap: &'a MetalHeap, index: u32, key: u64, i: u32, generation: u32) {
        let Some(stripe) = self.stripe.as_deref_mut() else { return };
        let cache = view_cache_on();
        let frame = if cache { crate::frame::current() } else { 0 };
        if let Some(hit) = heap.cached_view(cache, i, generation, frame)
            && let Some((drop, noted)) = heap.write_cached_in_stripe(stripe, index, key, hit, crate::metal::memory::is_collecting())
        {
            self.drops.extend(drop);
            self.noted.extend(noted);
            return;
        }
        let forgot_before = super::super::views_forgot();
        let view = view_at(i, generation);
        let (drop, noted, cached) = heap.write_view_in_stripe(stripe, index, key, generation, view, cache);
        self.drops.extend(drop);
        self.noted.extend(noted);
        if let Some(cached) = cached {
            // Kept with the stripe's lock let go, as `sync_changed` does; the next changed slot takes it again.
            self.stripe = None;
            keep_cached(std::iter::once((i, generation, cached)), forgot_before);
        }
    }

    /// Takes the locks for `heap`, and ends with the heap before.
    #[inline(never)]
    fn open(&mut self, heap: &'a MetalHeap) {
        if self.heap.is_some() {
            self.close();
        } else {
            self.noted = NOTED.take();
            self.gone = GONE.take();
        }
        self.building = Some(crate::metal::memory::BUILDING.read().unwrap_or_else(|e| e.into_inner()));
        self.wraps = Some(crate::metal::memory::WrapCacheGuard::enter());
        self.heap = Some(heap);
        if self.timed.is_none() {
            self.timed = Some(direct::Timed::start(0));
        }
    }

    /// Ends with the heap the locks are held for: the wraps' uses noted, the locks gone, what the slots showed let go.
    fn close(&mut self) {
        let Some(heap) = self.heap.take() else { return };
        self.stripe = None;
        if !self.noted.is_empty() {
            heap.note_uses_batch(&mut self.noted);
            self.noted.clear();
        }
        self.wraps = None;
        self.building = None;
        self.gone.clear();
        self.drops.clear();
        if !self.later.is_empty() {
            self.later.sort_unstable();
            self.later.dedup();
            for index in std::mem::take(&mut self.later) {
                self.take(heap, index);
            }
        }
    }

    /// Changed slots met.
    #[cfg(feature = "slotprobe")]
    pub(super) fn changed(&self) -> u32 {
        self.changed
    }

    /// Ends the run: the title resources whose `crate::texback` views its slots show.
    #[inline]
    pub(crate) fn finish(mut self) -> Vec<This> {
        self.end();
        std::mem::take(&mut self.texback)
    }

    #[inline]
    fn end(&mut self) {
        if self.heap.is_some() {
            self.close();
            recycle(&mut self.noted);
            recycle(&mut self.gone);
            NOTED.set(std::mem::take(&mut self.noted));
            GONE.set(std::mem::take(&mut self.gone));
            if let Some(timed) = &mut self.timed {
                timed.of(self.changed);
            }
            self.timed = None;
            std::mem::take(&mut self.batch).add();
            let (runs, shown) = COUNTS.get();
            if runs >= 63 {
                VIEW_CACHE_HITS.fetch_add(u64::from(shown + self.shown), Ordering::Relaxed);
                COUNTS.set((0, 0));
            } else {
                COUNTS.set((runs + 1, shown + self.shown));
            }
        }
    }
}

impl Drop for Run<'_, '_> {
    /// However the stage's going through ends, the uses are noted.
    #[inline]
    fn drop(&mut self) {
        self.end();
    }
}

/// Asks for the cache lines the slots `offsets` (bytes) past the table handle `handle` have words in, so that they come
/// together while the thread does something else. Nothing but time depends on it.
#[inline]
pub(crate) fn ahead(span: Span<'_>, handle: u64, offsets: &[u32]) {
    let (start, _, step, heap) = span;
    if !step.is_power_of_two() {
        return;
    }
    let shift = step.trailing_zeros();
    let mut group = u64::MAX;
    // mac (`WINMAC_SLOT_LATE`): most slots are the submission's to write, on another thread.
    let records_only = late().passes();
    for &offset in offsets {
        let at = handle + u64::from(offset);
        let slot = at.wrapping_sub(start) >> shift;
        ask(at as *const u8);
        if records_only {
            continue;
        }
        ask(heap.keys.place(slot as usize));
        ask(heap.entries.wrapping_add(slot as usize).cast());
        // Eight slots lie in a line of each of these, or more.
        if slot >> 3 != group {
            group = slot >> 3;
            ask(heap.slot_wraps.as_ptr().wrapping_add(slot as usize).cast());
            if let Some((_, addresses, _)) = &heap.memory {
                ask(addresses.at.cast::<[u32; 4]>().wrapping_add(slot as usize).cast());
            }
            if let Some(strides) = &heap.strides {
                ask(strides.at.cast::<u32>().wrapping_add(slot as usize).cast());
            }
        }
    }
}

/// Asks for the cache line at `at`.
#[inline(always)]
fn ask(at: *const u8) {
    // SAFETY: a hint; an address that is not mapped is let be.
    #[cfg(target_arch = "x86_64")]
    unsafe {
        std::arch::x86_64::_mm_prefetch::<{ std::arch::x86_64::_MM_HINT_T0 }>(at.cast());
    }
    // SAFETY: as above.
    #[cfg(any(target_arch = "aarch64", target_arch = "arm64ec"))]
    unsafe {
        std::arch::asm!("prfm pldl1keep, [{}]", in(reg) at, options(readonly, nostack, preserves_flags));
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64", target_arch = "arm64ec")))]
    let _ = at;
}

/// The key a slot whose record is at `at` has when its entry is up to date: the record's, 0 where it names no view.
///
/// # Safety
/// `at` is a mapped slot of a title heap.
#[inline(always)]
unsafe fn wanted(at: u64) -> u64 {
    // SAFETY: the caller's; a record is 32 bytes.
    let [tag, i, generation] = unsafe { (at as *const [u32; 3]).read_unaligned() };
    if tag == VIEW_TAG { u64::from(generation) << 32 | u64::from(i) } else { 0 }
}

/// Rows of [`SHOWN`].
const SHOWN_ROWS: usize = 1 << 10;

/// What a thread knows of a view that is no placed buffer's: its record key, how often table views of its bucket in
/// [`LET_GO`] had gone before the entry was copied (0 for a view its record names whole), and the entry as the thread
/// copied it from [`VIEW_CACHE`] or [`PLACED_CACHE`]; none for a table view of a buffer, which has none there.
struct Shown {
    key: u64,
    let_go: u32,
    kept: Option<CachedMetalView>,
}

#[inline]
fn shown_row(key: u64) -> usize {
    (key.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 54) as usize
}

/// Table view `key` was written as a buffer's: it is one as long as its record says so.
#[cold]
fn buffer_shown(key: u64) {
    SHOWN.with(|rows| {
        if let Some(row) = rows.borrow_mut().get_mut(shown_row(key)) {
            *row = Some(Shown { key, let_go: 0, kept: None });
        }
    });
}

thread_local! {
    static SHOWN: RefCell<Vec<Option<Shown>>> = const { RefCell::new(Vec::new()) };
}

/// By view index: how many views were let go ([`forget_cached_views`]), after [`VIEW_CACHE`] lost them.
static LET_GO: [std::sync::atomic::AtomicU32; 4096] = [const { std::sync::atomic::AtomicU32::new(0) }; 4096];

#[inline]
fn let_go(i: u32) -> &'static std::sync::atomic::AtomicU32 {
    &LET_GO[i as usize & (LET_GO.len() - 1)]
}

/// The threads' copies of the kept entries of views `indices` are not used again. Called once [`VIEW_CACHE`] has lost
/// them: whoever copies one of them read its count before.
pub(super) fn views_gone(indices: &[u32]) {
    for &i in indices {
        let_go(i).fetch_add(1, Ordering::Release);
    }
}

/// What came of asking for a view's kept texture entry.
enum Asked {
    /// The slot is written from it.
    Written,
    /// It is a buffer's view.
    Buffer,
    Unknown,
}

/// What came of writing a slot from a kept entry.
enum Put {
    Done,
    /// Its texture is gone.
    Dead,
    /// Nothing changed: it is one of those [`MetalHeap::write_cached_in_stripe`] writes.
    Not,
}

impl MetalHeap {
    /// Every slot is made again by the next command that names it.
    #[cfg(test)]
    pub(crate) fn forget_slots_for_test(&self) {
        self.keys.iter().for_each(|key| key.store(0, Ordering::Release));
    }

    /// Whether slot `idx` shows a depth texture or a texback view.
    #[inline(always)]
    fn special(&self, idx: usize) -> bool {
        (self.depth_bits[idx >> 6].load(Ordering::Acquire) | self.texback_bits[idx >> 6].load(Ordering::Acquire)) & (1u64 << (idx & 63)) != 0
    }

    /// Writes slot `index` with the kept texture entry of the view that record `key` names, a view of the title's table
    /// (`table_view`) or a placed one of no buffer, while holding `BUILDING.read()` and the slot's stripe lock. Nothing
    /// is changed where none is kept or the other ways have to write it.
    #[inline]
    fn write_shown(&self, stripe: &mut SlotMap, index: u32, key: u64, table_view: bool, gone: &mut Vec<Arc<MetalTexture>>) -> Asked {
        if !view_cache_on() {
            return Asked::Unknown;
        }
        let i = key as u32;
        SHOWN.with(|rows| {
            let mut rows = rows.borrow_mut();
            if rows.is_empty() {
                rows.resize_with(SHOWN_ROWS, || None);
            }
            let row = &mut rows[shown_row(key)];
            let count = if table_view { let_go(i).load(Ordering::Acquire) } else { 0 };
            if let Some(shown) = row
                && shown.key == key
            {
                match &shown.kept {
                    None => return Asked::Buffer,
                    Some(kept) if shown.let_go == count => match self.put_shown(stripe, index, key, kept, gone) {
                        Put::Done => return Asked::Written,
                        Put::Not => return Asked::Unknown,
                        Put::Dead => {}
                    },
                    Some(_) => {}
                }
            }
            let copied = if table_view {
                let shard = VIEW_CACHE[(i as usize) & (VIEW_CACHE_SHARDS - 1)].read().unwrap_or_else(|e| e.into_inner());
                shard.get((i as usize) >> 6).and_then(Option::as_ref).filter(|kept| kept.generation == (key >> 32) as u32).cloned()
            } else {
                let shard = PLACED_CACHE[placed_shard(key)].read().unwrap_or_else(|e| e.into_inner());
                shard.as_ref().and_then(|s| s.entries.get(&key)).filter(|kept| kept.mip.is_none()).cloned()
            };
            let Some(kept) = copied else { return Asked::Unknown };
            let put = self.put_shown(stripe, index, key, &kept, gone);
            *row = Some(Shown { key, let_go: count, kept: Some(kept) });
            if matches!(put, Put::Done) { Asked::Written } else { Asked::Unknown }
        })
    }

    /// The stores of `write_cached_in_stripe` for a kept entry of a texture, a sampler or no resource, in its order.
    #[inline]
    fn put_shown(&self, stripe: &mut SlotMap, index: u32, key: u64, kept: &CachedMetalView, gone: &mut Vec<Arc<MetalTexture>>) -> Put {
        let idx = index as usize;
        let (word, bit) = (idx >> 6, 1u64 << (idx & 63));
        if kept.sampler != self.sampler
            || kept.depth.is_some()
            || kept.wrap.is_some()
            || kept.mip.is_some()
            || (self.depth_bits[word].load(Ordering::Relaxed)
                | self.texback_bits[word].load(Ordering::Relaxed)
                | self.late_bits[word].load(Ordering::Acquire))
                & bit
                != 0
        {
            return Put::Not;
        }
        let new = match (&kept.owner, &kept.texture) {
            (None, None) => None,
            (Some(owner), texture) => {
                if texture.as_ref().is_some_and(|t| !Weak::ptr_eq(owner, t)) {
                    return Put::Not;
                }
                let Some(owner) = owner.upgrade().filter(|t| !t.is_evicted()) else { return Put::Dead };
                owner.touch(crate::frame::current());
                texture.is_some().then_some(owner)
            }
            (None, Some(_)) => return Put::Not,
        };
        let had = self.tex_bits[word].load(Ordering::Relaxed) & bit != 0;
        let before = if had { stripe.get(&index) } else { None };
        if let Some(before) = before {
            crate::metal::texture::note_slot_level(before, self.slot_levels[idx].load(Ordering::Relaxed), false);
        }
        self.slot_nulls[idx].store(kept.null_view, Ordering::Relaxed);
        self.slot_wraps[idx].store(0, Ordering::Relaxed);
        self.show_shadow(idx, None);
        if let Some(new) = &new {
            crate::metal::texture::note_slot_level(new, kept.level, true);
            self.slot_levels[idx].store(kept.level, Ordering::Relaxed);
        }
        let same = match (before, &new) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let mut late = false;
        if same {
            if let Some(t) = &new
                && late_entries()
            {
                late = crate::metal::texture::queue_upload(t);
            }
            self.set(index, kept.entry, late, None);
        } else {
            let old = match new {
                Some(t) => {
                    late = crate::metal::texture::add_slot(&t);
                    if !had {
                        self.tex_bits[word].fetch_or(bit, Ordering::Release);
                    }
                    stripe.insert(index, t)
                }
                None => {
                    self.tex_bits[word].fetch_and(!bit, Ordering::Release);
                    stripe.remove(&index)
                }
            };
            if let Some(old) = &old {
                crate::metal::texture::remove_slot(old);
            }
            self.set(index, kept.entry, late, old.as_ref());
            gone.extend(old);
        }
        if let Some((_, addresses, _)) = &self.memory {
            // SAFETY: the view addresses hold 16 bytes per slot.
            unsafe { addresses.at.cast::<[u32; 4]>().add(idx).write(kept.words) };
        }
        if let Some(strides) = &self.strides {
            // SAFETY: the stride table holds a dword per slot.
            unsafe { strides.at.cast::<u32>().add(idx).write_volatile(kept.stride_val) };
        }
        self.keys[idx].store(key, Ordering::Release);
        Put::Done
    }
}
