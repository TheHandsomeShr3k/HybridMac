//! mac: `WINMAC_SLOT_DIRECT=1` (off unless set): heap slots of buffer views written straight from their records.
//!
//! Some 60,000 to 90,000 slots a frame are given a constant buffer view or a view of a buffer in placed memory
//! (`super::super::inline`: the record's 64 bits are the whole view). Such a slot's entry is an address, a length and
//! four small numbers. The path of `cached_view`, `write_cached_in_stripe` and `write_view_in_stripe` carries them
//! through values of 130 to 230 bytes that also have room for textures, copied several times a slot (each copy a call
//! into Wine's `memmove`), and through a map of up to 28,672 records a thread. Here
//!
//! * a constant view's address and length are taken from its record, as `try_const_direct` does;
//! * a placed buffer view's length, stride and record count depend on its shape alone: they are kept once a shape
//!   ([`Row`]), worked out by the very functions the other path uses ([`derive`]);
//! * the place comes from the thread's wrap cache ([`crate::metal::memory::translate_held`]);
//! * a typed or table buffer view is written from its kept entry where that stands, without copying it out.
//!
//! Whatever does not fit (a range no wrap holds whole, a slot that shows a depth texture or a shadow, a late entry to
//! write) is left to the other path, before anything was changed. The words a slot gets are the same on both paths
//! (`crate::slotprobe`).

use super::*;
use std::sync::atomic::AtomicPtr;

/// Whether slots of buffer views are written straight from their records. Needs the switches whose results it
/// reproduces; off while the makings are timed by kind ([`make_kinds_on`]), which this path does not do.
pub(super) fn on() -> bool {
    #[cfg(any(test, feature = "slotprobe"))]
    if let Some(on) = FORCED.with(std::cell::Cell::get) {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let wanted = crate::switch::on("WINMAC_SLOT_DIRECT");
        let on = wanted
            && view_cache_on()
            && buffer_cache_on()
            && buffer_cache_v2_active()
            && const_direct_mode() == ConstDirectMode::On
            && !make_kinds_on();
        if on {
            tracing::info!("WINMAC_SLOT_DIRECT=1: slots of constant and placed buffer views are written straight from their records");
        } else if wanted {
            tracing::warn!(
                "WINMAC_SLOT_DIRECT=1 ignored: needs WINMAC_METAL_VIEW_CACHE, WINMAC_METAL_BUFFER_CACHE, WINMAC_BUFFER_CACHE_V2, \
                 WINMAC_CITY_HITCH_OPT and WINMAC_BUFFER_CACHE_CONST_DIRECT at 1, and WINMAC_METAL_MAKE_KINDS off"
            );
        }
        on
    })
}

#[cfg(any(test, feature = "slotprobe"))]
thread_local! {
    pub(super) static FORCED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// What a placed buffer view's shape says of its slot, whatever the view's address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Raw {
    /// From the view's address to the first byte it shows, and how many it shows.
    pub(super) off: u64,
    pub(super) size: u32,
    /// Dword 2 of its view address words, and its dword of the view-stride table.
    pub(super) records: u32,
    pub(super) stride: u32,
    /// The stand-in for typed accesses.
    pub(super) stand: u64,
    /// Whether it is an unordered view.
    pub(super) unordered: bool,
}

/// [`Raw`] of a shape, or that it has none. Written once, the head last; racing writers write the same.
struct Row {
    /// Bits 0-1: 0 not looked at yet, [`DIRECT`], [`KEPT`], [`OTHER`]; bit 2: [`UNORDERED`]; bits 32-63: the stride.
    head: AtomicU64,
    /// Bits 0-31: the size; bits 32-63: the records.
    sizes: AtomicU64,
    off: AtomicU64,
    stand: AtomicU64,
}

const DIRECT: u64 = 1;
/// A buffer view that needs more than its shape and address (typed ones): written from its kept entry.
const KEPT: u64 = 2;
/// No buffer view.
const OTHER: u64 = 3;
/// Beside [`DIRECT`]: an unordered view.
const UNORDERED: u64 = 4;

const ROWS: usize = 256;
const BLOCKS: usize = super::super::inline::SHAPES / ROWS;
/// The rows by shape number, a block of [`ROWS`] made when one of its shapes is first looked at, and never freed.
static SHAPE_ROWS: [AtomicPtr<[Row; ROWS]>; BLOCKS] = [const { AtomicPtr::new(std::ptr::null_mut()) }; BLOCKS];

fn row(shape: usize) -> Option<&'static Row> {
    let block = SHAPE_ROWS.get(shape / ROWS)?.load(Ordering::Acquire);
    // SAFETY: a published block is a leaked box.
    (!block.is_null()).then(|| unsafe { &(&*block)[shape % ROWS] })
}

/// [`Raw`] of the view of `resource` through `desc`, or [`KEPT`] or [`OTHER`]. The same functions the other path calls
/// give the numbers; that the address words move with the address and nothing else does is checked at two addresses.
fn derive(unordered: bool, resource: &[u32; 14], desc: &[u32; 16]) -> Result<Raw, u64> {
    if resource[0] != 1 {
        return Err(OTHER);
    }
    let len = u64::from(resource[4]) | u64::from(resource[5]) << 32;
    let d: &[u32; 10] = desc[..10].try_into().map_err(|_| KEPT)?;
    let at = if unordered { 2 } else { 4 };
    let typed = d[1] == 1 && d[0] != 0 && d[8] & 1 == 0 && d[at + 3] == 0;
    let (off, size) = buffer_range(d, unordered, len);
    let size = u32::try_from(size).map_err(|_| KEPT)?;
    if typed || size == 0 {
        return Err(KEPT);
    }
    let placed = |base: u64| {
        let mut desc = *desc;
        (desc[10], desc[11]) = (base as u32, (base >> 32) as u32);
        View::Placed(unordered, *resource, desc)
    };
    let mut records = None;
    for base in [0x10_0000_0000u64, 0x2f_5a5a_0100] {
        let words = super::super::host::address_words(Some(&placed(base)), crate::shader_cache::descriptor_as_data());
        let va = base + off;
        if words != [va as u32, (va >> 32) as u32 & 0xffff, *records.get_or_insert(words[2]), 0] {
            return Err(KEPT);
        }
    }
    let view = placed(0x10_0000_0000);
    Ok(Raw {
        off,
        size,
        records: records.unwrap_or(0),
        stride: super::super::host::view_stride(&view) | super::super::host::view_kind(&view),
        stand: stand_in(d[0]).unwrap_or(0),
        unordered,
    })
}

/// Looks at shape `shape` of the placed record `(i, generation)` for the first time.
#[cold]
#[inline(never)]
fn learn(shape: usize, i: u32, generation: u32) -> Result<Raw, u64> {
    let Some(View::Placed(unordered, resource, desc)) = super::super::inline::view_of(i, generation) else {
        return Err(OTHER);
    };
    let raw = derive(unordered, &resource, &desc);
    let Some(block) = SHAPE_ROWS.get(shape / ROWS) else {
        return raw;
    };
    if block.load(Ordering::Acquire).is_null() {
        // (No array on the stack: the title's threads come here.)
        let empty = || Row { head: AtomicU64::new(0), sizes: AtomicU64::new(0), off: AtomicU64::new(0), stand: AtomicU64::new(0) };
        let Ok(rows) = std::iter::repeat_with(empty).take(ROWS).collect::<Box<[Row]>>().try_into() else { return raw };
        let fresh: *mut [Row; ROWS] = Box::into_raw(rows);
        if block.compare_exchange(std::ptr::null_mut(), fresh, Ordering::AcqRel, Ordering::Acquire).is_err() {
            // SAFETY: made above, never published.
            drop(unsafe { Box::from_raw(fresh) });
        }
    }
    if let Some(row) = row(shape) {
        let head = match &raw {
            Ok(r) => {
                row.sizes.store(u64::from(r.records) << 32 | u64::from(r.size), Ordering::Relaxed);
                row.off.store(r.off, Ordering::Relaxed);
                row.stand.store(r.stand, Ordering::Relaxed);
                u64::from(r.stride) << 32 | DIRECT | if r.unordered { UNORDERED } else { 0 }
            }
            Err(kind) => *kind,
        };
        row.head.store(head, Ordering::Release);
    }
    raw
}

#[inline]
pub(super) fn raw_of(shape: usize, i: u32, generation: u32) -> Result<Raw, u64> {
    if let Some(row) = row(shape) {
        let head = row.head.load(Ordering::Acquire);
        match head & 3 {
            DIRECT => {
                let sizes = row.sizes.load(Ordering::Relaxed);
                return Ok(Raw {
                    off: row.off.load(Ordering::Relaxed),
                    size: sizes as u32,
                    records: (sizes >> 32) as u32,
                    stride: (head >> 32) as u32,
                    stand: row.stand.load(Ordering::Relaxed),
                    unordered: head & UNORDERED != 0,
                });
            }
            0 => {}
            kind => return Err(kind),
        }
    }
    learn(shape, i, generation)
}

/// Whether the record is known to be a placed view of no buffer: none is kept in the buffer cache.
#[inline]
pub(super) fn no_buffer(i: u32, generation: u32) -> bool {
    super::super::inline::kind(generation) == super::super::inline::PLACED
        && row(super::super::inline::placed_parts(i, generation).0).is_some_and(|r| r.head.load(Ordering::Acquire) & 3 == OTHER)
}

/// Whether the record is known to be a placed view of a plain buffer (raw or structured): one [`Raw`] says all of.
#[inline]
pub(super) fn plain(i: u32, generation: u32) -> bool {
    row(super::super::inline::placed_parts(i, generation).0).is_some_and(|r| r.head.load(Ordering::Acquire) & 3 == DIRECT)
}

/// Slots written here, by kind, since the last line; what a thread has yet to add is in [`MINE`].
static WRITTEN: [AlignedAtomicU64; 5] = [const { AlignedAtomicU64::new(0) }; 5];
const CONSTANTS: usize = 0;
const PLACED: usize = 1;
const FROM_KEPT: usize = 2;
const NULL_CONSTANTS: usize = 3;
/// Buffer views neither whose place the thread's wrap cache held nor whose entry was kept: looked up among all wraps.
const NOT_HELD: usize = 4;

thread_local! {
    static MINE: std::cell::Cell<([u32; 5], u32)> = const { std::cell::Cell::new(([0; 5], 0)) };
}

/// What a sync keeps from one slot to the next, under the `BUILDING.read()` it holds throughout: no wrap goes meanwhile.
#[derive(Default)]
pub(super) struct Batch {
    /// Its slots by kind.
    n: [u32; 5],
    /// The wrap the last view was found in: its title addresses, GPU address and instance.
    start: u64,
    end: u64,
    gpu: u64,
    wrap_id: u64,
    /// The object pinned last ([`crate::metal::memory::pin`]).
    pinned: Handle,
    /// `WINMAC_SLOT_RUN=1`: the object pinned last is not pinned again when a view is found in another wrap of it, and
    /// null constants after the first are counted as misses together ([`Batch::add`]).
    run: bool,
}

impl Batch {
    #[inline]
    pub(super) fn for_run() -> Batch {
        Batch { run: true, ..Batch::default() }
    }

    /// The GPU address and wrap of `[va, va + len)` (`len` not 0) where the wrap found last or one the thread's wrap
    /// cache holds has all of it, pinned.
    #[inline]
    fn held(&mut self, va: u64, len: u64) -> Option<(u64, u64)> {
        if va >= self.start && va + len <= self.end {
            return Some((self.gpu + (va - self.start), self.wrap_id));
        }
        let p = crate::metal::memory::translate_held(va, len, if self.run { self.pinned } else { 0 })?;
        self.found(va, &p);
        Some((p.gpu, p.wrap_id))
    }

    /// Notes that `va` is at `p`, in one wrap and pinned.
    #[inline]
    fn found(&mut self, va: u64, p: &crate::metal::memory::Place) {
        (self.start, self.end) = (va - p.wrap_offset, va + p.left as u64);
        (self.gpu, self.wrap_id, self.pinned) = (p.gpu - p.wrap_offset, p.wrap_id, p.handle);
    }

    /// Adds the sync's counts to the thread's, and those to the shared ones every 64 syncs.
    #[inline]
    pub(super) fn add(self) {
        if self.run && self.n[NULL_CONSTANTS] > 1 {
            crate::metal::memory::count_misses(u64::from(self.n[NULL_CONSTANTS] - 1));
        }
        let (mut mine, n) = MINE.get();
        for (a, b) in mine.iter_mut().zip(self.n) {
            *a += b;
        }
        if n >= 63 {
            for (shared, m) in WRITTEN.iter().zip(mine) {
                if m != 0 {
                    shared.fetch_add(u64::from(m), Ordering::Relaxed);
                }
            }
            MINE.set(([0; 5], 0));
        } else {
            MINE.set((mine, n + 1));
        }
    }
}

/// `WINMAC_SLOT_TIME=1` (off unless set): how long the threads are in `sync_changed`, on either path, in a line with the
/// frame summary. One pair of time stamps a sync, none a slot, so that both paths can be compared in the title.
fn timed() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_SLOT_TIME");
        if on {
            CLOCK.get_or_init(|| (stamp(), std::time::Instant::now()));
            tracing::info!("WINMAC_SLOT_TIME=1: the time in heap slot syncs is said with the frame summary");
        }
        on
    })
}

/// The time stamp counter, and the clock, at the start: the counter's rate is worked out from both when it is needed.
static CLOCK: std::sync::OnceLock<(u64, std::time::Instant)> = std::sync::OnceLock::new();

#[inline]
fn stamp() -> u64 {
    // SAFETY: every x86-64 processor has it, and Rosetta.
    #[cfg(target_arch = "x86_64")]
    unsafe {
        std::arch::x86_64::_rdtsc()
    }
    // SAFETY: the ARM64 system counter, which programs may read.
    #[cfg(not(target_arch = "x86_64"))]
    unsafe {
        let ticks: u64;
        std::arch::asm!("mrs {}, cntvct_el0", out(reg) ticks, options(nomem, nostack, preserves_flags));
        ticks
    }
}

/// Counter ticks, syncs and slots since the last line; what a thread has yet to add is in [`MY_TIME`].
static TIME: [AlignedAtomicU64; 3] = [const { AlignedAtomicU64::new(0) }; 3];

thread_local! {
    static MY_TIME: std::cell::Cell<[u64; 3]> = const { std::cell::Cell::new([0; 3]) };
}

/// The time of one sync of so many slots, until it is dropped ([`timed`]).
pub(super) struct Timed(u64, u32);

impl Timed {
    #[inline]
    pub(super) fn start(slots: usize) -> Timed {
        Timed(if timed() { stamp() } else { 0 }, slots as u32)
    }

    /// It was `slots` slots.
    #[inline]
    pub(super) fn of(&mut self, slots: u32) {
        self.1 = slots;
    }
}

/// Takes the textures slots stop showing, to let go of them once the locks are gone.
pub(super) trait Gone {
    fn gone(&mut self, t: Arc<crate::metal::texture::MetalTexture>);
}

impl Gone for Vec<DeferredDrop> {
    fn gone(&mut self, t: Arc<crate::metal::texture::MetalTexture>) {
        self.push((None, Some(t), None));
    }
}

impl Gone for Vec<Arc<crate::metal::texture::MetalTexture>> {
    fn gone(&mut self, t: Arc<crate::metal::texture::MetalTexture>) {
        self.push(t);
    }
}

impl Drop for Timed {
    #[inline]
    fn drop(&mut self) {
        if self.0 == 0 {
            return;
        }
        let mut mine = MY_TIME.get();
        mine[0] += stamp().saturating_sub(self.0);
        mine[1] += 1;
        mine[2] += u64::from(self.1);
        if mine[1] >= 64 {
            for (shared, m) in TIME.iter().zip(mine) {
                shared.fetch_add(m, Ordering::Relaxed);
            }
            mine = [0; 3];
        }
        MY_TIME.set(mine);
    }
}

/// Counter ticks in the making of stages' root arguments, their tables' slots with them, and the stages, since the last
/// line; what a thread has yet to add is in [`MY_STAGES`].
static STAGES: [AlignedAtomicU64; 2] = [const { AlignedAtomicU64::new(0) }; 2];

thread_local! {
    static MY_STAGES: std::cell::Cell<[u64; 2]> = const { std::cell::Cell::new([0; 2]) };
}

/// The time of making one stage's root arguments, until it is dropped ([`timed`]).
pub(crate) struct StageTimed(u64);

impl StageTimed {
    #[inline]
    pub(crate) fn start() -> StageTimed {
        StageTimed(if timed() { stamp() } else { 0 })
    }
}

impl Drop for StageTimed {
    #[inline]
    fn drop(&mut self) {
        if self.0 == 0 {
            return;
        }
        let mut mine = MY_STAGES.get();
        mine[0] += stamp().saturating_sub(self.0);
        mine[1] += 1;
        if mine[1] >= 64 {
            for (shared, m) in STAGES.iter().zip(mine) {
                shared.fetch_add(m, Ordering::Relaxed);
            }
            mine = [0; 2];
        }
        MY_STAGES.set(mine);
    }
}

/// One lookup in this many of a placed view's shape is timed.
const SAMPLED: u32 = 61;
/// Counter ticks of the lookups timed, and their number, since the last line.
static SHAPE_TIME: [AlignedAtomicU64; 2] = [const { AlignedAtomicU64::new(0) }; 2];

thread_local! {
    /// The thread's lookups of shapes, up to [`SAMPLED`].
    static ASKED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The time of one lookup of a shape's number, until it is dropped, if it is one of those timed ([`timed`]).
pub(crate) struct ShapeTimed(u64);

impl ShapeTimed {
    #[inline]
    pub(crate) fn start() -> ShapeTimed {
        if !timed() {
            return ShapeTimed(0);
        }
        let n = (ASKED.get() + 1) % SAMPLED;
        ASKED.set(n);
        ShapeTimed(if n == 0 { stamp() } else { 0 })
    }
}

impl Drop for ShapeTimed {
    #[inline]
    fn drop(&mut self) {
        if self.0 != 0 {
            SHAPE_TIME[0].fetch_add(stamp().saturating_sub(self.0), Ordering::Relaxed);
            SHAPE_TIME[1].fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// What a pair of time stamps with nothing between them says, in ticks.
fn stamps_alone() -> f64 {
    static TICKS: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *TICKS.get_or_init(|| {
        const PAIRS: u32 = 1000;
        (0..PAIRS).map(|_| (stamp(), stamp())).map(|(a, b)| b.saturating_sub(a)).sum::<u64>() as f64 / f64::from(PAIRS)
    })
}

/// The lines of [`timed`], per frame over `frames`.
fn time_log(frames: f64) {
    if !timed() {
        return;
    }
    let Some(&(ticks0, at0)) = CLOCK.get() else { return };
    let rate = stamp().saturating_sub(ticks0) as f64 / (at0.elapsed().as_nanos() as f64).max(1.0);
    let [shape_ticks, sampled] = std::array::from_fn(|k| SHAPE_TIME[k].swap(0, Ordering::Relaxed) as f64);
    let each = (shape_ticks / sampled.max(1.0) - stamps_alone()).max(0.0) / rate.max(1e-9);
    let asked = sampled * f64::from(SAMPLED);
    tracing::info!(
        "metal shape time (WINMAC_SLOT_TIME=1): {:.2} ms a frame over all threads for the shapes of {:.0} placed views ({each:.0} ns each, from one in {SAMPLED}); {} shapes so far",
        asked * each / 1e6 / frames,
        asked / frames,
        super::super::inline::shapes()
    );
    let [ticks, stages] = std::array::from_fn(|k| STAGES[k].swap(0, Ordering::Relaxed) as f64);
    tracing::info!(
        "metal bind time (WINMAC_SLOT_TIME=1): {:.2} ms a frame over all threads to make the root arguments of {:.0} draw and dispatch stages, their slots' syncs with them ({:.0} ns a stage)",
        ticks / rate.max(1e-9) / 1e6 / frames,
        stages / frames,
        ticks / rate.max(1e-9) / stages.max(1.0)
    );
    let [ticks, syncs, slots] = std::array::from_fn(|k| TIME[k].swap(0, Ordering::Relaxed) as f64);
    let ns = ticks / rate.max(1e-9);
    tracing::info!(
        "metal slot time (WINMAC_SLOT_TIME=1): {:.2} ms a frame over all threads in {:.0} heap slot syncs of {:.0} slots ({:.0} ns a slot)",
        ns / 1e6 / frames,
        syncs / frames,
        slots / frames,
        ns / slots.max(1.0)
    );
}

/// The slots by kind since the last line, this thread's too.
#[cfg(feature = "slotprobe")]
pub(super) fn written() -> [u64; 5] {
    let (mine, _) = MINE.replace(([0; 5], 0));
    std::array::from_fn(|k| WRITTEN[k].swap(0, Ordering::Relaxed) + u64::from(mine[k]))
}

/// The line with the frame summary.
pub(crate) fn log(frames: f64) {
    time_log(frames.max(1.0));
    if !on() {
        return;
    }
    let n: [f64; 5] = std::array::from_fn(|k| WRITTEN[k].swap(0, Ordering::Relaxed) as f64 / frames.max(1.0));
    tracing::info!(
        "metal slot direct (WINMAC_SLOT_DIRECT=1): slots a frame written from their records: {:.0} constant, {:.0} placed buffer, {:.0} null constant; {:.0} from kept entries in place; {:.0} of the views looked up among all wraps",
        n[CONSTANTS],
        n[PLACED],
        n[NULL_CONSTANTS],
        n[FROM_KEPT],
        n[NOT_HELD]
    );
}

/// The place of `[va, va + len)` where a wrap or a span holds all of it, and whether it is one wrap.
fn whole(va: u64, len: u64) -> Option<(crate::metal::memory::Place, bool)> {
    crate::metal::memory::translate_checked(va, len).filter(|(p, _)| p.left as u64 >= len && p.wrap_id != 0 && p.handle != 0)
}

/// A buffer view's slot, whole.
struct Put {
    entry: Entry,
    words: [u32; 4],
    stride: u32,
    null_view: u64,
    wrap_id: u64,
}

impl MetalHeap {
    /// Writes slot `index` with the buffer view that record `key` names, while holding `BUILDING.read()` and the slot's
    /// stripe lock; `false`, with nothing changed, where the other path has to.
    #[inline]
    pub(super) fn write_direct(
        &self,
        stripe: &mut SlotMap,
        index: u32,
        key: u64,
        noted: &mut Vec<(u64, u32)>,
        drops: &mut impl Gone,
        batch: &mut Batch,
    ) -> bool {
        use super::super::inline;
        let idx = index as usize;
        let (word, bit) = (idx >> 6, 1u64 << (idx & 63));
        // A depth texture, a texback view, an entry the GPU has yet to write, a shown shadow: the other path.
        if (self.depth_bits[word].load(Ordering::Relaxed)
            | self.texback_bits[word].load(Ordering::Relaxed)
            | self.late_bits[word].load(Ordering::Acquire))
            & bit
            != 0
            || self.slot_shadows.get(idx).is_some_and(|s| s.load(Ordering::Relaxed) != 0)
        {
            return false;
        }
        let (i, generation) = (key as u32, (key >> 32) as u32);
        let put = match inline::kind(generation) {
            inline::CONSTANT => {
                let (va, size) = inline::constant_parts(i, generation);
                let stand = stand_in_default();
                if va == 0 {
                    // As `buffer` for address 0: counted as a miss, and the segment that names it as having one.
                    if !batch.run || batch.n[NULL_CONSTANTS] == 0 {
                        let _ = crate::metal::memory::translate(0, u64::from(size));
                    }
                    batch.n[NULL_CONSTANTS] += 1;
                    Put { entry: Entry { gpu: 0, view: stand, metadata: 0 }, words: [0; 4], stride: 4, null_view: 0, wrap_id: 0 }
                } else {
                    if size == 0 {
                        return false;
                    }
                    let (gpu, wrap_id) = match batch.held(va, u64::from(size)) {
                        Some(at) => at,
                        None => {
                            batch.n[NOT_HELD] += 1;
                            match whole(va, u64::from(size)) {
                                Some((p, _)) => (p.gpu, p.wrap_id),
                                None => return false,
                            }
                        }
                    };
                    pages::name_covered(va, u64::from(size));
                    given::mark(gpu, u64::from(size), Use::Constants);
                    batch.n[CONSTANTS] += 1;
                    Put {
                        entry: Entry { gpu, view: stand, metadata: u64::from(size) },
                        words: [0; 4],
                        stride: 4,
                        null_view: stand,
                        wrap_id,
                    }
                }
            }
            inline::PLACED => {
                let (shape, address) = inline::placed_parts(i, generation);
                let raw = match raw_of(shape, i, generation) {
                    Ok(raw) if address != 0 => raw,
                    Ok(_) | Err(OTHER) => return false,
                    Err(_) => return self.write_kept(stripe, index, key, noted, drops, batch),
                };
                let va = address + raw.off;
                let (gpu, wrap_id) = match batch.held(va, u64::from(raw.size)) {
                    Some(at) => at,
                    None => {
                        if self.write_kept(stripe, index, key, noted, drops, batch) {
                            return true;
                        }
                        batch.n[NOT_HELD] += 1;
                        match whole(va, u64::from(raw.size)) {
                            Some((p, true)) => (p.gpu, p.wrap_id),
                            // A span over several wraps: the other path keeps its entry for the next slot.
                            _ => return false,
                        }
                    }
                };
                pages::name_covered(va, u64::from(raw.size));
                given::mark(gpu, u64::from(raw.size), Use::view(raw.unordered));
                batch.n[PLACED] += 1;
                Put {
                    entry: Entry { gpu, view: raw.stand, metadata: u64::from(raw.size) },
                    words: [va as u32, (va >> 32) as u32 & 0xffff, raw.records, 0],
                    stride: raw.stride,
                    null_view: raw.stand,
                    wrap_id,
                }
            }
            0 => return self.write_kept(stripe, index, key, noted, drops, batch),
            _ => return false,
        };
        self.put(stripe, index, key, &put, noted, drops);
        true
    }

    /// [`write_direct`] of a view kept in the thread's buffer cache, from where it stands. A record found in the older
    /// generation, or whose wrap is gone, is left to `lookup_buffer_cache`, which moves or drops it.
    fn write_kept(
        &self,
        stripe: &mut SlotMap,
        index: u32,
        key: u64,
        noted: &mut Vec<(u64, u32)>,
        drops: &mut impl Gone,
        batch: &mut Batch,
    ) -> bool {
        let now_forgot = super::super::views_forgot();
        BUFFER_CACHE.with(|c| {
            let c = c.borrow();
            let Some(hit) = c.as_ref().and_then(|shard| shard.entries_v2.get(&key)).filter(|hit| hit.wrap_live(now_forgot)) else {
                return false;
            };
            if hit.handle != batch.pinned {
                crate::metal::memory::pin(hit.handle);
                batch.pinned = hit.handle;
            }
            pages::name_covered(hit.named.0, hit.named.1);
            batch.n[FROM_KEPT] += 1;
            let put = Put { entry: hit.entry, words: hit.words, stride: hit.stride_val, null_view: hit.null_view, wrap_id: hit.wrap_id };
            self.put(stripe, index, key, &put, noted, drops);
            true
        })
    }

    /// The stores of `write_cached_in_stripe` for a view of a buffer, in its order.
    #[inline(always)]
    fn put(&self, stripe: &mut SlotMap, index: u32, key: u64, put: &Put, noted: &mut Vec<(u64, u32)>, drops: &mut impl Gone) {
        let idx = index as usize;
        let had_tex = self.tex_bits[idx >> 6].load(Ordering::Relaxed) & (1u64 << (idx & 63)) != 0;
        put.entry.note_shown();
        self.slot_nulls[idx].store(put.null_view, Ordering::Relaxed);
        if put.wrap_id != 0 {
            let chunk = index >> WRAP_CHUNK_SHIFT;
            if !self.chunk_has_wrap(chunk, put.wrap_id) {
                noted.push((put.wrap_id, chunk));
            }
        }
        self.slot_wraps[idx].store(put.wrap_id, Ordering::Relaxed);
        if had_tex {
            self.leave_texture(stripe, index, drops);
        }
        if let Some(s) = self.slot_mip_idents.get(idx) {
            s.store(0, Ordering::Relaxed);
        }
        // SAFETY: inside our entries (the callers check `index`); the slot has no late entry (`write_direct`).
        unsafe { write_entry(self.entries.add(idx), put.entry) };
        if let Some((_, addresses, _)) = &self.memory {
            // SAFETY: the view addresses hold 16 bytes per slot.
            unsafe { addresses.at.cast::<[u32; 4]>().add(idx).write(put.words) };
        }
        if let Some(strides) = &self.strides {
            // SAFETY: the stride table holds a dword per slot.
            unsafe { strides.at.cast::<u32>().add(idx).write_volatile(put.stride) };
        }
        self.keys[idx].store(key, Ordering::Release);
    }

    /// Slot `index` stops showing its texture, which is released with `drops`.
    #[cold]
    #[inline(never)]
    pub(super) fn leave_texture(&self, stripe: &mut SlotMap, index: u32, drops: &mut impl Gone) {
        let idx = index as usize;
        if let Some(old) = stripe.get(&index) {
            crate::metal::texture::note_slot_level(old, self.slot_levels[idx].load(Ordering::Relaxed), false);
        }
        self.tex_bits[idx >> 6].fetch_and(!(1u64 << (idx & 63)), Ordering::Release);
        if let Some(old) = stripe.remove(&index) {
            crate::metal::texture::remove_slot(&old);
            drops.gone(old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{host, inline};
    use super::*;

    /// The numbers taken from a record's words are those of the view it names.
    #[test]
    fn parts_of_a_record_are_those_of_its_view() {
        for address in [0u64, 0x100, 0x2602_0000, 0xd_6b60_0000, (1 << 47) - 1] {
            for size in [0u32, 1, 256, 4000, (1 << 14) - 1, 1 << 14, 65536, (1 << 22) - 256] {
                let [i, generation] = inline::words(&View::Constant(address, size), true).unwrap();
                assert_eq!(inline::constant_parts(i, generation), (address, size));
            }
        }
        for address in [0u64, 0x10, 0xd_6b60_0004, (1 << 40) - 1] {
            let mut desc = [0u32; 16];
            (desc[1], desc[6], desc[8], desc[10], desc[11]) = (1, 64, 1, address as u32, (address >> 32) as u32);
            let view = View::Placed(false, [1, 0, 0, 0, 4096, 0, 1, 1 | 1 << 16, 0, 1, 0, 1, 0, 0], desc);
            let [i, generation] = inline::words(&view, true).unwrap();
            assert_eq!(inline::placed_parts(i, generation).1, address);
            assert_eq!(inline::view_of(i, generation), Some(view));
        }
    }

    /// What is kept of a shape gives, at any address, the range, words and stride the other path works out from the
    /// whole view; typed views, empty ones and views of no buffer are left to it.
    #[test]
    fn a_shapes_numbers_are_those_of_its_views() {
        let mut state = 7u64;
        let mut below = |n: u64| {
            state = state.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
            (state >> 33) % n
        };
        let (mut direct, mut left) = (0, 0);
        for _ in 0..60_000 {
            let unordered = below(3) == 0;
            let width = [0u64, 16, 100, 256, 4096, 1 << 20, 1 << 33][below(7) as usize];
            let mut resource = [1u32, 0, 0, 0, width as u32, (width >> 32) as u32, 1, 1 | 1 << 16, 0, 1, 0, 1, 0, 0];
            if below(20) == 0 {
                resource[0] = 3;
            }
            let mut desc = [0u32; 16];
            desc[0] = [0u32, 2, 6, 10, 28, 39, 41, 42, 43, 62][below(10) as usize];
            desc[1] = if below(12) == 0 { below(12) as u32 } else { 1 };
            let at = if unordered { 2 } else { 4 };
            let first = [0u64, 1, 3, 64, 1 << 20, 1 << 32][below(6) as usize];
            (desc[at], desc[at + 1]) = (first as u32, (first >> 32) as u32);
            desc[at + 2] = [0u32, 1, 7, 1024, 100_000, u32::MAX][below(6) as usize];
            desc[at + 3] = [0u32, 0, 1, 4, 12, 16, 100, 2048][below(8) as usize];
            desc[8] = below(3) as u32;
            let raw = match derive(unordered, &resource, &desc) {
                Ok(raw) => raw,
                Err(kind) => {
                    assert_eq!(kind == OTHER, resource[0] != 1);
                    left += 1;
                    continue;
                }
            };
            direct += 1;
            let words: &[u32; 10] = desc[..10].try_into().unwrap();
            assert!(!(words[1] == 1 && words[0] != 0 && words[8] & 1 == 0 && words[at + 3] == 0), "a typed view");
            for address in [0x10_0000u64, 0x7_1234_5678, 0xe0_ffff_fff0] {
                (desc[10], desc[11]) = (address as u32, (address >> 32) as u32);
                let view = View::Placed(unordered, resource, desc);
                assert_eq!((raw.off, u64::from(raw.size)), buffer_range(desc[..10].try_into().unwrap(), unordered, width));
                let va = address + raw.off;
                assert_eq!(
                    [va as u32, (va >> 32) as u32 & 0xffff, raw.records, 0],
                    host::address_words(Some(&view), crate::shader_cache::descriptor_as_data())
                );
                assert_eq!(raw.stride, host::view_stride(&view) | host::view_kind(&view));
            }
        }
        assert!(direct > 10_000 && left > 10_000, "{direct} {left}");
    }

    /// A shape is worked out once and found again, across blocks of rows.
    #[test]
    fn shapes_are_kept_by_number() {
        let resource = [1u32, 0, 0, 0, 1 << 20, 0, 1, 1 | 1 << 16, 0, 1, 0, 1, 0, 0];
        let mut words = Vec::new();
        for k in 0..600u32 {
            let mut desc = [0u32; 16];
            (desc[1], desc[6], desc[7], desc[10]) = (1, 1 + k, 48, 0x40_0000);
            words.push((k, inline::words(&View::Placed(false, resource, desc), true).unwrap()));
        }
        for turn in 0..2 {
            for &(k, [i, generation]) in &words {
                let (shape, _) = inline::placed_parts(i, generation);
                let known = row(shape).is_some_and(|r| r.head.load(Ordering::Acquire) & 3 == DIRECT);
                assert!(turn == 0 || known);
                let raw = raw_of(shape, i, generation).unwrap();
                assert_eq!((raw.off, raw.size, raw.stride), (0, (1 + k) * 48, 48));
                assert!(!no_buffer(i, generation));
            }
        }
    }
}
