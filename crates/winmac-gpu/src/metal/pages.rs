//! mac: the title-memory page table on Metal (`WINMAC_GPU=metal`), to the
//! contract of `winmac_shader::emit` ("Title memory"): per 64 KiB page
//! below 2^40, the resource-heap index of a pair of raw views (SRV, then
//! UAV) of the memory holding the page, and the low dword of that memory's
//! title address; level 1 names a block of pages per 256 MiB region.
//!
//! On Metal the memory holding a page is title memory itself, through its
//! wrap (`super::memory`): the GPU reads and writes it with no copy, so
//! nothing is brought up to date before a submission or copied back after
//! one, and the written-pages bitmap shaders mark is scratch nobody reads
//! ([`bitmap`]). Each wrap has an id; each view heap's twin keeps a pair of
//! entries per id after the title's slots (`first + 2 id`, both the wrap's
//! GPU address and length) and the null pair after them, and has a table
//! ([`Table`]) naming them. Which wrap holds each page changes as wraps
//! come and go ([`added`], [`unmap`], under the wraps' lock), and every
//! table is written in place then: a page's entry changes only where memory
//! was committed or released, which no GPU work in flight reads.
//!
//! A page is named only where a title buffer draws and dispatches use
//! covers it (one with a view in a heap, a root view, a root address read
//! as user data), or a window made for such an address outside buffers
//! ([`name_holding`]): the memory the D3D12 path makes copies of
//! (`crate::shadow`, on first use). Other memory reads 0 and takes no
//! writes, as there. Naming whole commits, then every buffer, would let
//! shaders following stale or garbage pointers overwrite the title's own data.
//!
//! shortcut: a page two wraps share is the one's that holds more of it, as
//! with the D3D12 path's copies; the other's part reads as missing.
//! shortcut: a named page is named whole and its view is its wrap's: a
//! buffer's 64 KiB pages are reachable, not just its bytes.
//! shortcut: at most [`IDS`] wraps and `CAPACITY` 256 MiB regions are
//! named; past that, memory reads as missing.

use std::sync::atomic::{AtomicU16, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use winmac_formats::pagetable::{BLOCK, CAPACITY, LEVEL1};
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};

use super::Handle;
use crate::descriptor::metal::Entry;

/// Wraps a table can name.
pub(crate) const IDS: u32 = 1 << 18;
/// Entries a view heap's twin keeps after the title's slots: a pair per
/// id, then the null pair.
pub(crate) const PAIR_ENTRIES: u32 = 2 * IDS + 2;
/// A table's dwords: level 1, then the null block and `CAPACITY` more, two
/// dwords an entry.
const TABLE_DWORDS: usize = LEVEL1 + (CAPACITY + 1) * BLOCK * 2;
/// The written-pages bitmap: a bit per entry of every block.
const BITMAP_BYTES: usize = ((CAPACITY + 1) * BLOCK / 8).next_multiple_of(1 << 16);
const PAGE_SHIFT: u32 = 16;
const TOP: u64 = 1 << 40;

/// Memory of ours the GPU reads: committed, zeroed, wrapped.
pub(crate) struct Ours {
    pub(crate) at: *mut u8,
    handle: Handle,
    pub(crate) gpu: u64,
}

// SAFETY: plain memory of ours and a retained Metal object.
unsafe impl Send for Ours {}
// SAFETY: as above.
unsafe impl Sync for Ours {}

impl Ours {
    /// The wrap's handle.
    pub(crate) fn handle(&self) -> Handle {
        self.handle
    }

    pub(crate) fn new(bytes: usize) -> Option<Ours> {
        let m = super::metal()?;
        // SAFETY: a fresh, zeroed allocation of ours.
        let at = unsafe { VirtualAlloc(std::ptr::null(), bytes, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) }.cast::<u8>();
        if at.is_null() {
            return None;
        }
        match m.wrap(at, bytes) {
            Some(w) => Some(Ours { at, handle: w.handle, gpu: w.gpu }),
            None => {
                // SAFETY: ours, unused.
                unsafe { VirtualFree(at.cast(), 0, MEM_RELEASE) };
                None
            }
        }
    }
}

impl Drop for Ours {
    // The GPU may still read it: released and freed frames on.
    fn drop(&mut self) {
        super::memory::bury(self.handle);
        super::memory::bury_memory(self.at);
    }
}

/// A view heap twin's page table: its dwords, and where the twin's pairs
/// start among its entries.
pub(crate) struct Table {
    dwords: Ours,
    entries: *mut Entry,
    first: u32,
}

// SAFETY: plain memory, written only under [`OWNERS`]' lock; the entries
// outlive the table's registration ([`forget`]).
unsafe impl Send for Table {}
// SAFETY: as above.
unsafe impl Sync for Table {}

/// The heap index of wrap `id`'s pair (its raw SRV; the UAV is next) in a
/// view heap twin whose pairs start at `first`, else of its null pair.
pub(crate) fn pair_index_of(first: u32, id: Option<u32>) -> u32 {
    match id {
        Some(id) if id < IDS => first + 2 * id,
        _ => first + 2 * IDS,
    }
}

impl Table {
    /// Where this table's pairs start in its view heap twin.
    pub(crate) fn first(&self) -> u32 {
        self.first
    }

    /// The table's GPU address (the root SRV `t0` in the memory space).
    pub(crate) fn gpu(&self) -> u64 {
        self.dwords.gpu
    }

    /// The heap index of wrap `id`'s pair (its raw SRV; the UAV is next),
    /// or of the null pair, which reads 0 and takes no writes.
    pub(crate) fn pair_index(&self, id: Option<u32>) -> u32 {
        pair_index_of(self.first, id)
    }

    fn null(&self) -> u32 {
        self.first + 2 * IDS
    }

    fn set(&self, at: usize, value: u32) {
        debug_assert!(at < TABLE_DWORDS);
        // SAFETY: inside the table.
        unsafe { self.dwords.at.cast::<u32>().add(at).write_volatile(value) };
    }

    /// Entry `entry` (block × BLOCK + page) names wrap `id` at title
    /// address `va`, or nothing.
    fn name(&self, entry: usize, owner: Option<(u32, u64)>) {
        let (index, low) = owner.map_or((self.null(), 0), |(id, va)| (self.first + 2 * id, va as u32));
        self.set(LEVEL1 + 2 * entry, index);
        self.set(LEVEL1 + 2 * entry + 1, low);
    }

    /// Id `id`'s pair: `len` bytes at GPU address `gpu` (0: null).
    fn pair(&self, id: u32, gpu: u64, len: u64) {
        let view = crate::descriptor::metal::stand_in_default();
        let e = if gpu == 0 {
            Entry { gpu: 0, view, metadata: 0 }
        } else {
            Entry { gpu, view, metadata: len.min(u64::from(u32::MAX)) }
        };
        // SAFETY: the twin keeps PAIR_ENTRIES entries from `first`.
        unsafe {
            crate::descriptor::metal::write_entry(self.entries.add((self.first + 2 * id) as usize), e);
            crate::descriptor::metal::write_entry(self.entries.add((self.first + 2 * id + 1) as usize), e);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExposeOutcome {
    Ready,
    Materialized { gpu: u64, len: u64 },
    Unresolved,
}

/// A wrap the tables name.
#[derive(Clone)]
struct Named {
    va: u64,
    gpu: u64,
    len: u64,
    /// True once at least one page owned by this wrap was exposed in a page table.
    exposed: bool,
    /// mac: the wrap's buffer while it is not resident
    /// (`super::memory::lazy_residency`): made so when a page of it is
    /// exposed, the moment a shader can reach it by an address it computes.
    lazy: Option<Handle>,
    /// mac (`WINMAC_METAL_LAZY_MAT=1`): deferred `MTLBuffer` backing for a
    /// 32 MiB `LAZY_STEP` whose buffer is created only on first GPU exposure.
    backing: Option<Arc<super::memory::LazyBacking>>,
}

impl Named {
    /// A page of this wrap is named in the page tables.
    fn expose(&mut self) -> ExposeOutcome {
        if let Some(backing) = self.backing.as_ref() {
            let Some(w) = backing.materialize_whole_resident() else {
                return ExposeOutcome::Unresolved;
            };
            backing.mark_pair_published();
            self.backing = None;
            self.exposed = true;
            if self.gpu != w.gpu {
                self.gpu = w.gpu;
                return ExposeOutcome::Materialized { gpu: w.gpu, len: self.len };
            }
            return ExposeOutcome::Ready;
        }
        self.exposed = true;
        if let Some(handle) = self.lazy.take() {
            super::memory::section_pages_used(handle, self.gpu, self.len as usize);
            super::memory::resident_now(handle, 1);
        }
        ExposeOutcome::Ready
    }
}

/// One block's pages past the null block: who holds each, and how many
/// buffers and windows cover it.
struct Block {
    /// 0 none, else (wrap id + 1) | the bytes of the page it holds << 32.
    owner: Box<[u64]>,
    covered: Box<[u32]>,
}

/// Which wrap holds each page, the same for every table.
struct Owners {
    /// The block of each 256 MiB region (0: none).
    level1: Vec<u32>,
    blocks: Vec<Block>,
    /// Windows made for root addresses outside buffers, by start.
    windows: std::collections::BTreeSet<u64>,
    /// Title buffers named, by (start, length).
    named: std::collections::BTreeSet<(u64, u64)>,
    /// Wraps by id, and the ids free (FIFO so a freshly unmapped id is not
    /// reused immediately).
    ids: Vec<Option<Named>>,
    free: std::collections::VecDeque<u32>,
    tables: Vec<Weak<Table>>,
}

/// Lock-free reverse map from 1-based block index to 256 MiB region index,
/// so [`drain_bitmap`] can convert set bits to title addresses without locking
/// [`OWNERS`].
static BLOCK_REGION: [AtomicU16; CAPACITY + 1] = [const { AtomicU16::new(0) }; CAPACITY + 1];
static BLOCK_COUNT: AtomicUsize = AtomicUsize::new(0);

/// Lock-free 2 MiB bitset of covered 64 KiB pages below `TOP` (`1 << 24` pages),
/// updated under [`OWNERS`] in `Owners::cover` so `name_holding` skips locking
/// `OWNERS` for already-covered pages (called on every mirrored buffer view).
const COVERED_WORDS: usize = (1 << 24) / 64;
static COVERED: OnceLock<Box<[AtomicU64]>> = OnceLock::new();

fn covered_bits() -> &'static [AtomicU64] {
    COVERED.get_or_init(|| (0..COVERED_WORDS).map(|_| AtomicU64::new(0)).collect())
}

#[inline]
fn is_page_covered(address: u64) -> bool {
    let page = (address >> PAGE_SHIFT) as usize;
    let Some(bits) = COVERED.get() else { return false };
    (bits[page >> 6].load(Ordering::Acquire) & (1u64 << (page & 63))) != 0
}

static OWNERS: Mutex<Owners> = Mutex::new(Owners {
    level1: Vec::new(),
    blocks: Vec::new(),
    windows: std::collections::BTreeSet::new(),
    named: std::collections::BTreeSet::new(),
    ids: Vec::new(),
    free: std::collections::VecDeque::new(),
    tables: Vec::new(),
});

/// The bytes of a window made for a root address outside buffers, as the
/// D3D12 path's (`crate::shadow`, loose windows).
const WINDOW: u64 = 4 << 20;

fn owners() -> std::sync::MutexGuard<'static, Owners> {
    let mut o = OWNERS.lock().unwrap_or_else(|e| e.into_inner());
    if o.level1.is_empty() {
        o.level1 = vec![0; LEVEL1];
    }
    o
}

/// The pages `[va, va + len)` touches below 2^40, each with the bytes of it
/// the range holds.
fn pages(va: u64, len: u64) -> impl Iterator<Item = (u64, u32)> {
    let end = va.saturating_add(len).min(TOP);
    let (first, last) = (va >> PAGE_SHIFT, end.saturating_sub(1) >> PAGE_SHIFT);
    (first..=last).filter(move |_| va < end).map(move |page| {
        let (start, stop) = ((page << PAGE_SHIFT).max(va), ((page + 1) << PAGE_SHIFT).min(end));
        (page, (stop - start) as u32)
    })
}

impl Owners {
    fn live(&self) -> impl Iterator<Item = Arc<Table>> + '_ {
        self.tables.iter().filter_map(Weak::upgrade)
    }

    /// Page `page`'s entry (block × BLOCK + page in block), its block made
    /// if `make`.
    fn entry(&mut self, page: u64, make: bool) -> Option<usize> {
        let region = (page >> 12) as usize;
        let mut block = self.level1[region];
        if block == 0 {
            if !make {
                return None;
            }
            if self.blocks.len() >= CAPACITY {
                return None;
            }
            self.blocks.push(Block { owner: vec![0; BLOCK].into_boxed_slice(), covered: vec![0; BLOCK].into_boxed_slice() });
            block = self.blocks.len() as u32;
            BLOCK_REGION[block as usize].store(region as u16, Ordering::Release);
            BLOCK_COUNT.store(block as usize, Ordering::Release);
            self.level1[region] = block;
            for t in self.live() {
                t.set(region, block);
            }
        }
        Some(block as usize * BLOCK + (page as usize & (BLOCK - 1)))
    }

    fn owner(&self, entry: usize) -> u64 {
        self.blocks[entry / BLOCK - 1].owner[entry % BLOCK]
    }

    fn covered(&self, entry: usize) -> bool {
        self.blocks[entry / BLOCK - 1].covered[entry % BLOCK] != 0
    }

    /// Whether a buffer or window covers the page of `address`.
    #[cfg(test)]
    fn covered_at(&self, address: u64) -> bool {
        let page = address >> PAGE_SHIFT;
        let block = self.level1.get((page >> 12) as usize).copied().unwrap_or(0);
        block != 0 && self.covered(block as usize * BLOCK + (page as usize & (BLOCK - 1)))
    }

    /// What the tables name at `entry`: its owner, where the page is covered.
    fn named(&self, entry: usize) -> Option<(u32, u64)> {
        let word = self.owner(entry);
        if word == 0 || !self.covered(entry) {
            return None;
        }
        let id = (word & 0xffff_ffff) as u32 - 1;
        self.ids[id as usize].as_ref().map(|n| (id, n.va))
    }

    fn expose_named(&mut self, named: Option<(u32, u64)>) -> (Option<(u32, u64)>, Option<(u32, u64, u64)>) {
        let Some((id, va)) = named else {
            return (None, None);
        };
        let Some(Some(n)) = self.ids.get_mut(id as usize) else {
            return (None, None);
        };
        match n.expose() {
            ExposeOutcome::Ready => (Some((id, va)), None),
            ExposeOutcome::Materialized { gpu, len } => (Some((id, va)), Some((id, gpu, len))),
            ExposeOutcome::Unresolved => (None, None),
        }
    }

    fn own(&mut self, entry: usize, owner: Option<(u32, u32)>) {
        let word = owner.map_or(0, |(id, bytes)| u64::from(id + 1) | u64::from(bytes) << 32);
        self.blocks[entry / BLOCK - 1].owner[entry % BLOCK] = word;
        let raw_named = self.named(entry);
        let (eff_named, pair_up) = self.expose_named(raw_named);
        for t in self.live() {
            if let Some((id, gpu, len)) = pair_up {
                t.pair(id, gpu, len);
            }
            t.name(entry, eff_named);
        }
    }

    /// Adds `delta` to the cover of the pages `[start, start + len)` touches,
    /// naming or unnaming those it changes.
    fn cover(&mut self, start: u64, len: u64, delta: i32) {
        for (page, _) in pages(start, len) {
            let Some(entry) = self.entry(page, delta > 0) else { continue };
            let count = &mut self.blocks[entry / BLOCK - 1].covered[entry % BLOCK];
            let before = *count != 0;
            *count = count.saturating_add_signed(delta);
            let after = *count != 0;
            if before != after {
                let bits = covered_bits();
                let p = page as usize;
                let mask = 1u64 << (p & 63);
                if after {
                    bits[p >> 6].fetch_or(mask, Ordering::Release);
                } else {
                    bits[p >> 6].fetch_and(!mask, Ordering::Release);
                }
                let raw_named = self.named(entry);
                let (eff_named, pair_up) = self.expose_named(raw_named);
                for t in self.live() {
                    if let Some((id, gpu, len)) = pair_up {
                        t.pair(id, gpu, len);
                    }
                    t.name(entry, eff_named);
                }
            }
        }
    }
}

/// A title buffer of `len` bytes at `start` is used: its pages are named
/// (once).
pub(crate) fn name_buffer(start: u64, len: u64) {
    let mut o = owners();
    if o.named.insert((start, len)) {
        o.cover(start, len, 1);
    }
}

/// A title buffer was released (`crate::shadow::unregister`): its pages,
/// if it was named, no longer.
pub(crate) fn buffer_released(start: u64, len: u64) {
    let mut o = owners();
    if o.named.remove(&(start, len)) {
        o.cover(start, len, -1);
    }
}

#[cfg(test)]
thread_local! {
    static TEST_PAGES_RANGE_DIAG: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Opt-in count-only multi-page coverage audit in [`name_holding`] (`WINMAC_PAGES_NAME_RANGE_DIAG=1`,
/// default 0): uses 64-bit word scans (`1` atomic load per `4 MiB`) to count early-return misses
/// where page 0 is covered but a later 64 KiB page in `[address, address + len)` is uncovered.
pub(crate) fn pages_range_diag_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_PAGES_RANGE_DIAG.with(std::cell::Cell::get) {
        return on;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_PAGES_NAME_RANGE_DIAG");
        if on {
            tracing::info!(
                "WINMAC_PAGES_NAME_RANGE_DIAG=1: enabling count-only 64-bit word-scan range audit in pages::name_holding"
            );
        }
        on
    })
}

/// `[multipage_early_checks, early_return_misses, cross_32m_step_misses, same_32m_step_misses, max_miss_len]` (5s window).
static NH_DIAG: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
static NH_CUMULATIVE_MISSES: AtomicU64 = AtomicU64::new(0);
static NH_LOGGED: AtomicU64 = AtomicU64::new(0);

/// Returns the first uncovered 64 KiB page index in `[address, address + len.max(1))` (clamped to `TOP`),
/// or `None` if every page in the range is covered in [`COVERED`].
/// Uses 64-bit word scans (`1` atomic load per `4 MiB`).
#[inline]
fn first_uncovered_page_in_range(address: u64, len: u64) -> Option<u64> {
    let end = address.saturating_add(len.max(1)).min(TOP);
    if address >= end {
        return None;
    }
    let first = (address >> PAGE_SHIFT) as usize;
    let last = ((end - 1) >> PAGE_SHIFT) as usize;
    let Some(bits) = COVERED.get() else {
        return Some(first as u64);
    };
    let w_first = first >> 6;
    let b_first = first & 63;
    let w_last = last >> 6;
    let b_last = last & 63;

    if w_first == w_last {
        let count = b_last - b_first + 1; // 1..=64
        let mask = if count == 64 { u64::MAX } else { ((1u64 << count) - 1) << b_first };
        let missing = mask & !bits[w_first].load(Ordering::Acquire);
        return (missing != 0).then(|| ((w_first << 6) + missing.trailing_zeros() as usize) as u64);
    }

    // 1. Head partial word [b_first..=63]
    let head_mask = u64::MAX << b_first;
    let head_missing = head_mask & !bits[w_first].load(Ordering::Acquire);
    if head_missing != 0 {
        return Some(((w_first << 6) + head_missing.trailing_zeros() as usize) as u64);
    }

    // 2. Interior full 64-bit words (4 MiB per load)
    for w in (w_first + 1)..w_last {
        let word = bits[w].load(Ordering::Acquire);
        if word != u64::MAX {
            let missing = !word;
            return Some(((w << 6) + missing.trailing_zeros() as usize) as u64);
        }
    }

    // 3. Tail partial word [0..=b_last]
    let tail_mask = u64::MAX >> (63 - b_last);
    let tail_missing = tail_mask & !bits[w_last].load(Ordering::Acquire);
    if tail_missing != 0 {
        return Some(((w_last << 6) + tail_missing.trailing_zeros() as usize) as u64);
    }
    None
}

/// Logs the 5-second `WINMAC_PAGES_NAME_RANGE_DIAG=1` summary (no-op when off).
pub(crate) fn log_name_holding_diag() {
    if !pages_range_diag_on() {
        return;
    }
    let checked = NH_DIAG[0].swap(0, Ordering::Relaxed);
    let misses = NH_DIAG[1].swap(0, Ordering::Relaxed);
    let cross_step = NH_DIAG[2].swap(0, Ordering::Relaxed);
    let same_step = NH_DIAG[3].swap(0, Ordering::Relaxed);
    let max_len = NH_DIAG[4].swap(0, Ordering::Relaxed);
    let cum = NH_CUMULATIVE_MISSES.load(Ordering::Relaxed);
    tracing::info!(
        "pages::name_holding diag (5s): multipage_checked={checked} misses={misses} \
         (cross_32m_step={cross_step}, same_step={same_step}, max_len={max_len}) | cumulative_misses={cum}"
    );
}

/// Names the memory draws use at `address` (`len` bytes), as the D3D12 path
/// copies it on first use: the title buffer holding it, else a window of
/// [`WINDOW`] bytes around it, kept for the run.
#[track_caller]
pub(crate) fn name_holding(address: u64, len: u64) {
    if address < 0x10000 || address >= TOP {
        return;
    }
    if is_page_covered(address) {
        if pages_range_diag_on() && len > 1 {
            let end = address.saturating_add(len).min(TOP);
            if (address >> PAGE_SHIFT) < ((end - 1) >> PAGE_SHIFT) {
                NH_DIAG[0].fetch_add(1, Ordering::Relaxed);
                if let Some(miss_page) = first_uncovered_page_in_range(address, len) {
                    let miss_va = miss_page << PAGE_SHIFT;
                    let cross_step = (miss_va >> 25) != (address >> 25);
                    NH_DIAG[1].fetch_add(1, Ordering::Relaxed);
                    NH_DIAG[if cross_step { 2 } else { 3 }].fetch_add(1, Ordering::Relaxed);
                    NH_DIAG[4].fetch_max(len, Ordering::Relaxed);
                    NH_CUMULATIVE_MISSES.fetch_add(1, Ordering::Relaxed);
                    let hit_n = NH_LOGGED.fetch_add(1, Ordering::Relaxed);
                    if hit_n < 20 {
                        let caller = std::panic::Location::caller();
                        tracing::warn!(
                            hit = hit_n + 1,
                            address = format_args!("{address:#x}"),
                            len,
                            end = format_args!("{end:#x}"),
                            miss_va = format_args!("{miss_va:#x}"),
                            cross_step,
                            caller = format_args!("{}:{}", caller.file(), caller.line()),
                            "pages::name_holding early-return miss: first page covered, later page uncovered"
                        );
                    }
                }
            }
        }
        return;
    }
    if let Some((start, len)) = crate::shadow::buffer_holding(address, len) {
        name_buffer(start, len);
        return;
    }
    let mut o = owners();
    let start = address & !(WINDOW - 1);
    if o.windows.insert(start) {
        o.cover(start, WINDOW, 1);
    }
}

/// [`name_holding`], without the call where it has nothing to do: the first page is covered, as nearly always.
#[inline]
#[track_caller]
pub(crate) fn name_covered(address: u64, len: u64) {
    if address >= TOP || !is_page_covered(address) || pages_range_diag_on() {
        name_holding(address, len);
    }
}

/// A wrap of `len` bytes of title memory at `va`, GPU address `gpu`: its
/// id (none: past [`IDS`]); it takes the pages it holds more of than their
/// owners.
pub(crate) fn added(va: u64, len: u64, gpu: u64, lazy: Option<Handle>) -> Option<u32> {
    added_inner(va, len, gpu, lazy, None)
}

/// Registers a deferred `LazyBacking` step `[va, va + len)` whose `MTLBuffer`
/// will be materialized only on first GPU lookup or page-table exposure.
pub(crate) fn added_lazy(va: u64, len: u64, backing: Arc<super::memory::LazyBacking>) -> Option<u32> {
    added_inner(va, len, 0, None, Some(backing))
}

fn added_inner(
    va: u64,
    len: u64,
    gpu: u64,
    lazy: Option<Handle>,
    backing: Option<Arc<super::memory::LazyBacking>>,
) -> Option<u32> {
    let mut o = owners();
    let id = match o.free.pop_front() {
        Some(id) => id,
        None if (o.ids.len() as u32) < IDS => {
            o.ids.push(None);
            o.ids.len() as u32 - 1
        }
        None => return None,
    };
    o.ids[id as usize] = Some(Named { va, gpu, len, exposed: false, lazy, backing });
    for t in o.live() {
        t.pair(id, gpu, len);
    }
    for (page, bytes) in pages(va, len) {
        let Some(entry) = o.entry(page, true) else { continue };
        if o.owner(entry) >> 32 < u64::from(bytes) {
            o.own(entry, Some((id, bytes)));
        }
    }
    Some(id)
}

/// Publishes the materialized GPU address of a `LazyBacking` wrap into `id`'s
/// pair slot across all live view-heap tables.
pub(crate) fn publish_lazy_pair(id: u32, gpu: u64, len: u64) {
    if gpu == 0 {
        return;
    }
    let mut o = owners();
    if let Some(Some(n)) = o.ids.get_mut(id as usize) {
        n.backing = None;
        if n.gpu != gpu {
            n.gpu = gpu;
            for t in o.live() {
                t.pair(id, gpu, len);
            }
        }
    }
}

/// Atomically transitions an unexposed eager wrap slot `id` to an on-demand
/// `LazyBacking` under a single [`OWNERS`] lock acquisition (`WINMAC_WRAP_COLD_REAP=1`).
///
/// Returns `false` WITHOUT mutating `OWNERS` or any live view-heap table if `id`
/// is missing or has already been exposed (`n.exposed == true`), eliminating any
/// live GPU zero-window on `pair[id]`.
pub(crate) fn replace_if_unexposed(id: u32, backing: Arc<super::memory::LazyBacking>) -> bool {
    let mut o = owners();
    let Some(Some(n)) = o.ids.get_mut(id as usize) else {
        return false;
    };
    if n.exposed {
        return false;
    }
    n.gpu = 0;
    n.lazy = None;
    n.backing = Some(backing);
    for t in o.live() {
        t.pair(id, 0, 0);
    }
    true
}

/// Wrap `id` (`len` bytes at `va`) is gone: the pages it held go to the
/// wrap `best` finds holding most of each (page start and end, from the
/// wraps left: its id and the bytes of the page it holds), else to none,
/// and its pair is cleared. Returns `(was_live, was_exposed)`: `was_live`
/// means the caller must return `id` via [`free_ids`]; `was_exposed` means
/// at least one page of this wrap was named in a page table so in-flight
/// GPU shaders may have indexed it.
pub(crate) fn unmap(id: u32, va: u64, len: u64, best: impl Fn(u64, u64) -> Option<(u32, u32)>) -> (bool, bool) {
    let mut o = owners();
    let was_exposed = match o.ids.get(id as usize) {
        Some(Some(n)) => n.exposed,
        _ => return (false, false),
    };
    for (page, _) in pages(va, len) {
        let Some(entry) = o.entry(page, false) else { continue };
        if o.owner(entry) & 0xffff_ffff == u64::from(id + 1) {
            let start = page << PAGE_SHIFT;
            let next = best(start, start + (1 << PAGE_SHIFT)).filter(|(other, _)| o.ids.get(*other as usize).is_some_and(Option::is_some));
            o.own(entry, next);
        }
    }
    o.ids[id as usize] = None;
    for t in o.live() {
        t.pair(id, 0, 0);
    }
    (true, was_exposed)
}

/// Allocates a descriptor-heap pair slot (`len` bytes at GPU address `gpu`)
/// for a multi-wrap span backing a root SRV/UAV, without altering page-table
/// ownership of the constituent 64 KiB pages.
pub(crate) fn add_pair(gpu: u64, len: u64) -> Option<u32> {
    let mut o = owners();
    let id = match o.free.pop_front() {
        Some(id) => id,
        None if (o.ids.len() as u32) < IDS => {
            o.ids.push(None);
            o.ids.len() as u32 - 1
        }
        None => return None,
    };
    o.ids[id as usize] = Some(Named { va: 0, gpu, len, exposed: true, lazy: None, backing: None });
    for t in o.live() {
        t.pair(id, gpu, len);
    }
    Some(id)
}

/// Clears a pair slot allocated by [`add_pair`]; returns `true` when the
/// caller must return `id` via [`free_ids`] once in-flight GPU work finishes.
pub(crate) fn unmap_pair(id: u32) -> bool {
    let mut o = owners();
    if o.ids.get(id as usize).and_then(Option::as_ref).is_none() {
        return false;
    }
    o.ids[id as usize] = None;
    for t in o.live() {
        t.pair(id, 0, 0);
    }
    true
}

/// Returns unmapped wrap ids to the free pool once no in-flight GPU work
/// may still index their pairs.
pub(crate) fn free_ids(ids: &[u32]) {
    if ids.is_empty() {
        return;
    }
    let mut o = owners();
    o.free.extend(ids.iter().copied());
}

/// A page table for a view heap twin whose entries are at `entries`, with
/// [`PAIR_ENTRIES`] of them from `first` for the pairs: written with every
/// wrap named now, and kept up to date until [`forget`].
pub(crate) fn table(entries: *mut Entry, first: u32) -> Option<Arc<Table>> {
    let dwords = Ours::new((TABLE_DWORDS * 4).next_multiple_of(1 << 16))?;
    let t = Arc::new(Table { dwords, entries, first });
    let mut o = owners();
    for entry in 0..(CAPACITY + 1) * BLOCK {
        t.name(entry, None);
    }
    for (region, &block) in o.level1.iter().enumerate() {
        t.set(region, block);
    }
    for (id, named) in o.ids.iter().enumerate() {
        if let Some(n) = named.as_ref() {
            t.pair(id as u32, n.gpu, n.len);
        } else {
            t.pair(id as u32, 0, 0);
        }
    }
    for b in 0..o.blocks.len() {
        for page in 0..BLOCK {
            let entry = (b + 1) * BLOCK + page;
            if let Some(raw_named) = o.named(entry) {
                let (eff_named, pair_up) = o.expose_named(Some(raw_named));
                if let Some((id, gpu, len)) = pair_up {
                    t.pair(id, gpu, len);
                    for live_t in o.live() {
                        live_t.pair(id, gpu, len);
                    }
                }
                t.name(entry, eff_named);
            }
        }
    }
    o.tables.retain(|w| w.strong_count() > 0);
    o.tables.push(Arc::downgrade(&t));
    Some(t)
}

/// Stops writing `table` (before its twin's entries go).
pub(crate) fn forget(table: &Arc<Table>) {
    let mut o = owners();
    o.tables.retain(|w| w.strong_count() > 0 && !std::ptr::eq(w.as_ptr(), Arc::as_ptr(table)));
}

static BITMAP_BUF: OnceLock<Option<Ours>> = OnceLock::new();

/// The written-pages bitmap every shader marks (the root UAV `u0` in the
/// memory space): drained via [`drain_bitmap`] so tracked textures and heaps
/// over GPU-written title memory see the changes.
pub(crate) fn bitmap() -> Option<u64> {
    BITMAP_BUF.get_or_init(|| Ours::new(BITMAP_BYTES)).as_ref().map(|b| b.gpu)
}

/// Drains every 64 KiB page marked in [`BITMAP_BUF`] by GPU shaders writing
/// through the title-memory page table and notifies `crate::watch` so tracked
/// textures and descriptor heaps over those pages refresh.
pub(crate) fn drain_bitmap() -> u64 {
    let Some(Some(b)) = BITMAP_BUF.get() else { return 0 };
    let n_blocks = BLOCK_COUNT.load(Ordering::Acquire).min(CAPACITY);
    if n_blocks == 0 {
        return 0;
    }
    const WORDS_PER_BLOCK: usize = BLOCK / 64;
    let total_words = (n_blocks + 1) * WORDS_PER_BLOCK;
    // SAFETY: `b.at` holds `BITMAP_BYTES` bytes of shared memory (`>= (CAPACITY+1)*BLOCK/8`),
    // 64 KiB aligned; `AtomicU64` shares the layout of `u64`.
    let words = unsafe { std::slice::from_raw_parts(b.at.cast::<AtomicU64>(), total_words) };
    let mut marked = 0u64;
    for blk in 1..=n_blocks {
        let region = u64::from(BLOCK_REGION[blk].load(Ordering::Acquire)) << 28;
        let base_word = blk * WORDS_PER_BLOCK;
        let mut run: Option<(usize, usize)> = None;
        for w in 0..WORDS_PER_BLOCK {
            let slot = &words[base_word + w];
            if slot.load(Ordering::Relaxed) == 0 {
                if let Some((from, to)) = run.take() {
                    crate::watch::notify_written(from, to - from);
                }
                continue;
            }
            let mut bits = slot.swap(0, Ordering::AcqRel);
            while bits != 0 {
                let bit = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let page = w * 64 + bit;
                let from = (region | ((page as u64) << 16)) as usize;
                let to = from + (1 << 16);
                marked += 1;
                match run {
                    Some((r_from, r_to)) if r_to == from => run = Some((r_from, to)),
                    Some((r_from, r_to)) => {
                        crate::watch::notify_written(r_from, r_to - r_from);
                        run = Some((from, to));
                    }
                    None => run = Some((from, to)),
                }
            }
        }
        if let Some((from, to)) = run.take() {
            crate::watch::notify_written(from, to - from);
        }
    }
    marked
}

/// The view writes every shader with view marks takes (`winmac_shader::emit`,
/// "Write marks" and "Atomic locks"; the root UAV `VIEW_WRITES` in the
/// memory space), zeroed: its marks are scratch on Metal, where nothing is
/// copied back; its lock words are free again when each shader ends.
static VIEW_WRITES_BUF: OnceLock<Option<Ours>> = OnceLock::new();

pub(crate) fn view_writes() -> Option<u64> {
    let bytes = (winmac_shader::emit::VIEW_WRITES_BYTES as usize).next_multiple_of(1 << 16);
    VIEW_WRITES_BUF.get_or_init(|| Ours::new(bytes)).as_ref().map(|w| w.gpu)
}

/// `0AM` read-only counter: reads the cumulative `ATOMIC_LOCKS_GAVE_UP_AT` dword from
/// `VIEW_WRITES_BUF` without ever writing to it (no `free_atomic_locks()` on Metal 4!).
pub(crate) fn atomic_locks_gave_up_total() -> u32 {
    const _: () = assert!(winmac_shader::emit::ATOMIC_LOCKS_GAVE_UP_AT % 4 == 0);
    const _: () = assert!(
        winmac_shader::emit::ATOMIC_LOCKS_GAVE_UP_AT + 4 <= winmac_shader::emit::VIEW_WRITES_BYTES
    );
    let Some(w) = VIEW_WRITES_BUF.get().and_then(|o| o.as_ref()) else {
        return 0;
    };
    let off = winmac_shader::emit::ATOMIC_LOCKS_GAVE_UP_AT as usize;
    // SAFETY: `VIEW_WRITES_BUF` is `VirtualAlloc`-backed (64 KiB aligned) and at least
    // `VIEW_WRITES_BYTES` long; `ATOMIC_LOCKS_GAVE_UP_AT` is 4-byte aligned inside it.
    unsafe {
        let p = w.at.add(off).cast::<u32>();
        std::sync::atomic::AtomicU32::from_ptr(p).load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// mac (`WINMAC_M4_ERHOLUNG`): the locks of the 64-bit image atomics; none before a program with locks was bound.
pub(super) fn atomic_locks() -> &'static [std::sync::atomic::AtomicU32] {
    let Some(w) = VIEW_WRITES_BUF.get().and_then(|o| o.as_ref()) else {
        return &[];
    };
    // SAFETY: the lock words lie in the buffer, aligned (asserted in `scan_held_atomic_locks`); it is never freed.
    unsafe {
        let first = w.at.add(winmac_shader::emit::ATOMIC_LOCKS_AT as usize);
        std::slice::from_raw_parts(first.cast(), winmac_shader::emit::ATOMIC_LOCKS as usize)
    }
}

/// `0AM` read-only diagnostic (`WINMAC_METAL_LOCK_SCAN=1`): scans all `ATOMIC_LOCKS`
/// (65,536) lock words without writing a single byte. Returns `(total_nonzero, sample)`.
pub(crate) fn scan_held_atomic_locks(limit: usize) -> (usize, Vec<(u32, u32)>) {
    const _: () = assert!(winmac_shader::emit::ATOMIC_LOCKS_AT % 4 == 0);
    const _: () = assert!(
        winmac_shader::emit::ATOMIC_LOCKS_AT + 4 * winmac_shader::emit::ATOMIC_LOCKS
            <= winmac_shader::emit::VIEW_WRITES_BYTES
    );
    let Some(w) = VIEW_WRITES_BUF.get().and_then(|o| o.as_ref()) else {
        return (0, Vec::new());
    };
    let base = winmac_shader::emit::ATOMIC_LOCKS_AT as usize;
    let count = winmac_shader::emit::ATOMIC_LOCKS as usize;
    let mut total = 0usize;
    let mut sample = Vec::new();
    // SAFETY: read-only relaxed loads over the `ATOMIC_LOCKS` 32-bit words in `VIEW_WRITES_BUF`.
    unsafe {
        let p = w.at.add(base).cast::<u32>();
        for i in 0..count {
            let v = std::sync::atomic::AtomicU32::from_ptr(p.add(i))
                .load(std::sync::atomic::Ordering::Relaxed);
            if v != 0 {
                total += 1;
                if sample.len() < limit {
                    sample.push((i as u32, v));
                }
            }
        }
    }
    (total, sample)
}

/// A zeroed buffer nothing writes: what a vertex buffer slot the title left
/// unbound reads (D3D12 reads zeros there).
pub(crate) fn zeros() -> Option<Handle> {
    static ZEROS: OnceLock<Option<Ours>> = OnceLock::new();
    ZEROS.get_or_init(|| Ours::new(1 << 16)).as_ref().map(|z| z.handle)
}

/// What a root view with no memory of the title's behind it is bound to:
/// 1 MiB of ours (as much as the root views' ranges take), zeros for
/// reads; a root UAV's writes there are lost, as D3D12 drops writes
/// through a null view. A root view is a raw GPU address the shader reads
/// with no bounds, so 0 there faults the GPU.
pub(crate) fn no_memory(unordered: bool) -> Option<u64> {
    static ZEROS: OnceLock<Option<Ours>> = OnceLock::new();
    static SCRATCH: OnceLock<Option<Ours>> = OnceLock::new();
    let at = if unordered { &SCRATCH } else { &ZEROS };
    at.get_or_init(|| Ours::new(1 << 20)).as_ref().map(|z| z.gpu)
}

/// What a recorded command naming title memory no longer mapped is given
/// at submission (`memory::resolve`): 1 MiB of ours, its handle and GPU
/// address; reads find what earlier such writes left.
pub(crate) fn scratch() -> Option<(Handle, u64)> {
    scratch_buffer().map(|s| (s.handle(), s.gpu))
}

fn scratch_buffer() -> Option<&'static Ours> {
    static SCRATCH: OnceLock<Option<Ours>> = OnceLock::new();
    SCRATCH.get_or_init(|| Ours::new(1 << 20)).as_ref()
}

/// [`scratch`]'s 1 MiB on the CPU, for a test that fills it.
#[cfg(test)]
pub(crate) fn scratch_cpu() -> Option<*mut u8> {
    scratch_buffer().map(|s| s.at)
}

/// A view heap twin's view marks (the root SRV `VIEW_MARKS`): two dwords
/// per heap index, title slots and pairs, every one "mark nothing".
pub(crate) fn unmarked(slots: usize) -> Option<Ours> {
    let marks = Ours::new((slots * 8).next_multiple_of(1 << 16))?;
    for i in 0..slots {
        // SAFETY: inside the marks, 8 bytes a slot.
        unsafe { marks.at.cast::<[u32; 2]>().add(i).write([winmac_shader::emit::VIEW_MARK_NONE, 0]) };
    }
    Some(marks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_touches_its_pages_with_the_bytes_it_holds() {
        let got: Vec<_> = pages(0x1_8000, 0x2_0000).collect();
        assert_eq!(got, [(1, 0x8000), (2, 0x1_0000), (3, 0x8000)]);
        assert_eq!(pages(0x3_0000, 0x1_0000).collect::<Vec<_>>(), [(3, 0x1_0000)]);
        assert_eq!(pages(TOP, 0x1_0000).count(), 0, "at or above 2^40: block 0");
        assert_eq!(pages(0x5_0000, 0).count(), 0);
    }

    #[test]
    fn a_root_address_outside_buffers_gets_a_window_and_buffers_name_their_pages() {
        // Addresses no other test uses: the page state is the process's.
        let at = 0x77_1234_5678u64;
        name_holding(at, 1);
        let named = |a: u64| owners().covered_at(a);
        assert!(named(at) && named(0x77_1200_0000) && named(0x77_123f_0000), "the 4 MiB window around it");
        assert!(!named(0x77_1240_0000), "not past the window");
        name_buffer(0x77_5000_8000, 0x1_0000);
        assert!(named(0x77_5000_0000) && named(0x77_5001_0000), "both pages the buffer touches");
        assert!(!named(0x77_5002_0000));
        buffer_released(0x77_5000_8000, 0x1_0000);
        assert!(!named(0x77_5000_0000) && !named(0x77_5001_0000), "unnamed once released");
    }

    #[test]
    fn view_marks_mark_nothing_and_view_writes_start_zeroed() {
        let Some(marks) = unmarked(3) else {
            println!("SKIPPED view_marks_mark_nothing_and_view_writes_start_zeroed: no Metal bridge");
            return;
        };
        // SAFETY: the first three slots' 8 bytes each.
        let words = unsafe { std::slice::from_raw_parts(marks.at.cast::<u32>(), 6) };
        let none = winmac_shader::emit::VIEW_MARK_NONE;
        assert_eq!(words, [none, 0, none, 0, none, 0]);
        assert!(view_writes().is_some());
    }

    #[test]
    fn lazy_backing_named_entry_publishes_pair_idempotently_and_withholds_unmaterialized_zero_gpu() {
        let at = 0x78_4000_0000u64;
        let len = 0x20_0000u64;
        let backing = Arc::new(super::super::memory::LazyBacking::new(at as usize, len as usize));
        let id = added_lazy(at, len, backing.clone()).expect("allocated page-table id");
        {
            let o = owners();
            let n = o.ids[id as usize].as_ref().expect("named slot present");
            assert_eq!(n.gpu, 0);
            assert!(!n.exposed);
            assert!(n.backing.is_some());
        }
        // Without a live Metal bridge in host unit tests, repeated `expose_named` calls
        // must keep `backing` intact and never fall through to exposing `gpu == 0`.
        if super::super::metal().is_none() {
            for _ in 0..2 {
                let (eff, pair_up) = owners().expose_named(Some((id, at)));
                assert_eq!(eff, None);
                assert_eq!(pair_up, None);
            }
            let o = owners();
            let n = o.ids[id as usize].as_ref().expect("named slot still present");
            assert!(n.backing.is_some());
            assert!(!n.exposed);
        }
        // Explicit `publish_lazy_pair` clears `backing` and updates `gpu` idempotently.
        publish_lazy_pair(id, 0x9_8000_0000, len);
        publish_lazy_pair(id, 0x9_8000_0000, len);
        {
            let o = owners();
            let n = o.ids[id as usize].as_ref().expect("named slot still present");
            assert_eq!(n.gpu, 0x9_8000_0000);
            assert!(n.backing.is_none());
        }
        let (was_live, was_exposed) = unmap(id, at, len, |_, _| None);
        assert!(was_live);
        assert!(!was_exposed);
        free_ids(&[id]);
    }

    #[test]
    fn replace_if_unexposed_is_atomic_and_leaves_exposed_slots_untouched() {
        let at_cold = 0x78_6000_0000u64;
        let at_hot = 0x78_6400_0000u64;
        let len = 0x20_0000u64;
        let id_cold = added(at_cold, len, 0xB_0000_0000, Some(0x1111)).expect("cold id");
        let id_hot = added(at_hot, len, 0xB_0400_0000, Some(0x2222)).expect("hot id");

        // Unexposed slot transitions atomically in-place without changing `id`.
        let backing_cold = Arc::new(super::super::memory::LazyBacking::new_cold_reaped(at_cold as usize, len as usize));
        assert!(replace_if_unexposed(id_cold, backing_cold));
        {
            let o = owners();
            let n = o.ids[id_cold as usize].as_ref().expect("cold slot still present");
            assert_eq!(n.gpu, 0);
            assert!(!n.exposed);
            assert!(n.lazy.is_none());
            assert!(n.backing.is_some());
        }

        // Exposed slot must return `false` and keep `gpu`, `exposed`, and `backing == None` intact.
        name_buffer(at_hot, 1 << 16);
        let backing_hot = Arc::new(super::super::memory::LazyBacking::new_cold_reaped(at_hot as usize, len as usize));
        assert!(!replace_if_unexposed(id_hot, backing_hot));
        {
            let o = owners();
            let n = o.ids[id_hot as usize].as_ref().expect("hot slot still present");
            assert_eq!(n.gpu, 0xB_0400_0000);
            assert!(n.exposed);
            assert!(n.backing.is_none());
        }

        buffer_released(at_hot, 1 << 16);
        let (l1, _) = unmap(id_cold, at_cold, len, |_, _| None);
        let (l2, _) = unmap(id_hot, at_hot, len, |_, _| None);
        assert!(l1 && l2);
        free_ids(&[id_cold, id_hot]);
    }

    #[test]
    fn pages_first_uncovered_word_scan_edge_cases() {
        // Default switch is OFF.
        assert!(!pages_range_diag_on());

        // Single-word partial mask (b_first=3..=17) inside 4 MiB block 0x79_0000_0000.
        let base_single = 0x79_0000_0000u64;
        let b3 = base_single + (3 << PAGE_SHIFT);
        let span_15 = 15u64 << PAGE_SHIFT; // pages 3..=17
        name_buffer(b3, span_15);
        assert_eq!(first_uncovered_page_in_range(b3, span_15), None);
        // Extend by 1 page past page 17 -> page 18 is uncovered.
        assert_eq!(
            first_uncovered_page_in_range(b3, 16u64 << PAGE_SHIFT),
            Some((base_single >> PAGE_SHIFT) + 18)
        );
        buffer_released(b3, span_15);

        // Single-word full mask (b_first=0..=63): entire 4 MiB word covered.
        let base_full = 0x79_0040_0000u64;
        name_buffer(base_full, 64u64 << PAGE_SHIFT);
        assert_eq!(first_uncovered_page_in_range(base_full, 64u64 << PAGE_SHIFT), None);
        buffer_released(base_full, 64u64 << PAGE_SHIFT);

        // Multi-word scan spanning 3 words (12 MiB) at 0x79_0100_0000:
        // gap in head, gap in middle, gap in tail, then fully covered -> None.
        let mbase = 0x79_0100_0000u64;
        let mlen = 12u64 << 20;
        // 1. Cover middle + tail, leave page 10 in head uncovered.
        name_buffer(mbase + (4u64 << 20), 8u64 << 20);
        name_buffer(mbase, 10u64 << PAGE_SHIFT);
        assert_eq!(
            first_uncovered_page_in_range(mbase, mlen),
            Some((mbase >> PAGE_SHIFT) + 10)
        );
        buffer_released(mbase, 10u64 << PAGE_SHIFT);
        buffer_released(mbase + (4u64 << 20), 8u64 << 20);

        // 2. Cover head + tail, leave middle word uncovered.
        name_buffer(mbase, 4u64 << 20);
        name_buffer(mbase + (8u64 << 20), 4u64 << 20);
        assert_eq!(
            first_uncovered_page_in_range(mbase, mlen),
            Some((mbase + (4u64 << 20)) >> PAGE_SHIFT)
        );
        // 3. Cover middle too -> fully covered.
        name_buffer(mbase + (4u64 << 20), 4u64 << 20);
        assert_eq!(first_uncovered_page_in_range(mbase, mlen), None);
        // Extend into tail partial gap (page 0 of word 3 uncovered).
        assert_eq!(
            first_uncovered_page_in_range(mbase, mlen + (1u64 << PAGE_SHIFT)),
            Some((mbase + mlen) >> PAGE_SHIFT)
        );
        buffer_released(mbase, 4u64 << 20);
        buffer_released(mbase + (4u64 << 20), 4u64 << 20);
        buffer_released(mbase + (8u64 << 20), 4u64 << 20);

        // 32 MiB step boundary: address = 0x79_01FF_0000 (last page of 32 MiB step 0),
        // len = 0x2_0000 (crosses into 0x79_0200_0000, step 1).
        let step_edge = 0x79_01FF_0000u64;
        name_buffer(step_edge, 1u64 << PAGE_SHIFT);
        TEST_PAGES_RANGE_DIAG.with(|c| c.set(Some(true)));
        let before_misses = NH_DIAG[1].load(Ordering::Relaxed);
        let before_cross = NH_DIAG[2].load(Ordering::Relaxed);
        name_holding(step_edge, 0x2_0000);
        assert_eq!(NH_DIAG[1].load(Ordering::Relaxed), before_misses + 1);
        assert_eq!(NH_DIAG[2].load(Ordering::Relaxed), before_cross + 1);

        // len=0 and len=1 never trigger a multipage miss.
        let after_misses = NH_DIAG[1].load(Ordering::Relaxed);
        name_holding(step_edge, 0);
        name_holding(step_edge, 1);
        assert_eq!(NH_DIAG[1].load(Ordering::Relaxed), after_misses);
        TEST_PAGES_RANGE_DIAG.with(|c| c.set(None));
        buffer_released(step_edge, 1u64 << PAGE_SHIFT);

        // TOP clamping: address = TOP - 0x10000, len = 0x4_0000 -> no panic / OOB.
        let top_edge = TOP - (1u64 << PAGE_SHIFT);
        let _ = first_uncovered_page_in_range(top_edge, 0x4_0000);
        assert_eq!(first_uncovered_page_in_range(TOP, 0x1_0000), None);
    }
}
