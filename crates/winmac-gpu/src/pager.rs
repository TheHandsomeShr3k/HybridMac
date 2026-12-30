//! macOS port: the layer's allocator of streamed memory, in place of the
//! title's pager (`WINMAC_PAGER_ARENA=1`, with `WINMAC_MIPS_ON_CARD`; off
//! unless set).
//!
//! **What it replaces.** The title's pager hands streamed resources
//! address ranges in two windows (A for the CPU, B for the GPU) and maps
//! pool pages under them with page-mapping calls on its own copy queue.
//! Here the pool is one section of physical pages, 3,977 MiB as a Series S,
//! that the Metal backend wraps and keeps wired whole. With this the
//! windows are one arena of ordinary title memory and no pool is made: the
//! front end replaces the pager's entry points whole (`apps/winmac`
//! `pager.rs`) and they call this module. `xmem_pager_init` publishes the
//! arena as both windows, so every address the title derives from them
//! (window B to A and back) is the arena address itself; the title's own
//! windows stay reserved and idle. It can only stand with the title's mip
//! streaming replaced (`crate::mips`), which otherwise asks the pager's
//! allocator for ranges and maps pool pages under them.
//!
//! **The shapes.** As the title's pager hands them out:
//! - A chunk of over 61441 bytes gets a block of its own: 64 KiB pages, a
//!   power of two of them, aligned to the block's size, from a buddy
//!   allocator over its half's pages ([`Buddy`]); the lowest free address
//!   that fits is taken.
//! - A smaller chunk gets 4 KiB slots in a small page (one 64 KiB page of 16
//!   slots); a chunk of the CPU (a resource map's virtual chunk) and one of
//!   the GPU (a physical chunk) never share a page. The first run of free
//!   slots that fits is taken, in the lowest page that has one.
//! - A map with a page count (`small_pages`, the trim of its last virtual
//!   chunk) gives back all of that chunk but its first slots: its page
//!   becomes a small page whose first `small_pages` slots stay handed out.
//!
//! **The budget.** The title's counter `g_mem_stream_pool_used` is kept as
//! The title's pager keeps it, under the title's own lock
//! (`g_xmem_pager_lock`, through the title's lock functions): a block adds
//! its chunk's size rounded to 64 KiB at the map's success, a new small
//! page adds 64 KiB, a small page emptied takes it back. A map whose
//! estimate does not fit under `g_mem_stream_pool_budget` is refused and
//! sets `g_mem_stream_starved`; a new small page is refused when the
//! counter stands at the budget. The peak is kept.
//!
//! **Reads in flight.** The title's pager counts a block's users: a storage
//! read into a block holds it from its enqueue to its batch's poll, so a
//! block released meanwhile is not handed out again until the read is done.
//! Here a block or an emptied small page that a read the layer serves still
//! writes ([`read_enqueued`], [`read_finished`], told by the storage queue)
//! rests until it does not, and is looked at again before the next block is
//! taken.
//!
//! **Checks.** A wrong hand-out corrupts memory silently. Every hand-out is
//! taken from free space only, so two live ones cannot overlap; every
//! release is checked against what is live there (a block of that shape, or
//! slots all handed out), and one that does not match is refused and said
//! loudly ([`breach`]).
//!
//! **On Metal: the steps and the halves.** A D3D12 backend can
//! commit a block's pages at its hand-out and decommit them at its
//! release, where the card never reads the arena (its buffers there have
//! pieces of the layer's own). On Metal the GPU reads title memory in
//! place, through a Metal buffer over its pages, and a buffer per hand-out
//! would be ten thousand and more. So the arena is cut in steps of 32 MiB,
//! as `WINMAC_METAL_LAZY_RESIDENCY` cuts a large commit of the title's: a
//! step is made memory whole when the first page in it is handed out, and
//! when its last page has gone back and it has stood empty for [`IDLE`] it
//! goes back to the system, on a thread of the allocator's ([`reaper`]),
//! under no lock of the title's ([`commit_step`], [`decommit_step`]). Fresh
//! pages mapped over a range are the one way pages go back here: Wine makes
//! `MEM_RESET` and `DiscardVirtualMemory` a `madvise(MADV_DONTNEED)`, which
//! on macOS under Rosetta frees nothing.
//!
//! The CPU's chunks come from the arena's lower half and the GPU's from its
//! upper half, each half with a buddy allocator of its own, not
//! one over all of it. A step of the GPU's half shows the pages of a Metal
//! buffer of its own, as the pool's pages were shown in the title's
//! windows. A step of the CPU's half is the title's own pages under a wrap
//! that is never handed to GPU work and never resident: ordinary memory,
//! not wired.
//!
//! Not here: pieces and texture events at a release for textures the title
//! fills (this line reads buffers in place and learns of such a texture's
//! end from the title's release of its resource), and the automatic budget
//! for small cards. Ray-tracing structures (`crate::metal::rt::released`)
//! and textures the GPU writes (`crate::metal::ended`) end with their block.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// The pager's page and a small page's slot.
pub const PAGE: usize = 64 << 10;
const SLOT: usize = 4 << 10;
/// The smallest chunk that gets a block of its own (the title's
/// `xmem_pager_alloc_resource_map`: a chunk of 0 to 61441 bytes gets slots).
const BIG: u64 = 61442;
/// Orders of the buddy allocator: blocks of 1 to 2^MAX_ORDER pages.
const MAX_ORDER: usize = 20;

/// Where the title keeps what the allocator works with: offsets resolved to
/// addresses in its image.
#[derive(Clone, Copy, Debug)]
pub struct Title {
    /// `g_xmem_pager_lock` and the title's functions that take and give
    /// it (`fn(&lock)`).
    pub lock: usize,
    pub lock_fn: usize,
    pub unlock_fn: usize,
    /// `g_mem_stream_pool_used`, `g_mem_stream_pool_budget` (eight bytes
    /// each), `g_mem_stream_starved` (a byte) and the peak of the used
    /// count (eight bytes).
    pub used: usize,
    pub budget: usize,
    pub starved: usize,
    pub peak: usize,
    /// `g_mem_stream_category_budgets`: [`CATEGORIES`] budgets of eight
    /// bytes each.
    pub categories: usize,
}

/// The title's streaming categories, each with a budget of its own.
const CATEGORIES: usize = 10;

/// Where the title keeps the allocator's lock and counters ([`install`]).
static TITLE: OnceLock<Title> = OnceLock::new();
/// The pool budget the launch asked for, in bytes; 0 for the title's own
/// ([`install`], [`lower_budget`]).
static ASKED: AtomicU64 = AtomicU64::new(0);
/// The address destinations in the arena of the storage reads enqueued and
/// not finished (`winmac_hle` dstorage tells: [`read_enqueued`],
/// [`read_finished`]), and how many: with none nothing is locked.
// shortcut: a read dropped unrun (its queue closed) stays here, and a block
// it named rests for the run; the title closes no queue with reads waiting.
static READS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
static READS_NOW: AtomicUsize = AtomicUsize::new(0);

/// The storage queue took a read whose destination is `len` bytes at the
/// address `at`.
pub fn read_enqueued(at: usize, len: usize) {
    if !in_arena(at, len) {
        return;
    }
    READS.lock().unwrap_or_else(|e| e.into_inner()).push((at, len));
    READS_NOW.fetch_add(1, Relaxed);
}

/// That read has run (or failed).
pub fn read_finished(at: usize, len: usize) {
    if READS_NOW.load(Relaxed) == 0 || !in_arena(at, len) {
        return;
    }
    let mut reads = READS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = reads.iter().position(|&r| r == (at, len)) {
        reads.swap_remove(i);
        READS_NOW.fetch_sub(1, Relaxed);
    }
}

/// Whether a storage read not finished writes `[at, at + len)`.
fn in_flight(at: usize, len: usize) -> bool {
    if READS_NOW.load(Relaxed) == 0 {
        return false;
    }
    let end = at.saturating_add(len.max(1));
    READS.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|&(a, n)| a < end && at < a.saturating_add(n.max(1)))
}

/// Single-lock exact bitmask of which 4 KiB slots in `mask` of the 64 KiB page
/// at `page_base` currently overlap an in-flight storage read (`vodka #4232`).
/// Takes at most ONE `READS` lock (never 17× per `unslot`) and short-circuits
/// lock-free when `READS_NOW == 0`.
fn in_flight_slots(page_base: usize, mask: u16) -> u16 {
    if mask == 0 || READS_NOW.load(Relaxed) == 0 {
        return 0;
    }
    add(IN_FLIGHT_ASKS, 1);
    let page_end = page_base.saturating_add(PAGE);
    let reads = READS.lock().unwrap_or_else(|e| e.into_inner());
    let mut busy = 0u16;
    for &(a, n) in reads.iter() {
        let r_end = a.saturating_add(n.max(1));
        if a >= page_end || r_end <= page_base {
            continue;
        }
        let lo = a.saturating_sub(page_base) / SLOT;
        let hi = (r_end.min(page_end) - page_base).div_ceil(SLOT).min(16);
        if lo < hi {
            let bits = (((1u32 << (hi - lo)) - 1) as u16) << lo;
            busy |= bits & mask;
            if busy == mask {
                break;
            }
        }
    }
    busy
}
/// The arena's start and length, from [`open`].
static ARENA: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];
/// The length of the reservation [`open`] was given, which the title is told as its windows'
/// size (the arena is its whole 64 KiB pages).
static RESERVED: AtomicUsize = AtomicUsize::new(0);

/// Whether `[at, at + len)` lies in the arena (none before [`open`]).
/// `Acquire` on `ARENA[1]` pairs with `Release` in [`open`] after `ARENA[0]` is stored.
pub(crate) fn in_arena(at: usize, len: usize) -> bool {
    let size = ARENA[1].load(std::sync::atomic::Ordering::Acquire);
    if size == 0 {
        return false;
    }
    let base = ARENA[0].load(Relaxed);
    at >= base && at.checked_add(len).is_some_and(|end| end <= base + size)
}

/// The front end replaced the pager's entry points; `title` is where the
/// title keeps its lock and counters, `budget` the pool budget the launch
/// asked for in place of the title's ([`lower_budget`]). Call before the
/// title runs.
pub fn install(title: Title, budget: Option<u64>) {
    let _ = TITLE.set(title);
    ASKED.store(budget.unwrap_or(0), Relaxed);
    INSTALLED.store(true, Relaxed);
}

/// Whether the allocator stands in the pager's place ([`install`]).
pub fn on() -> bool {
    INSTALLED.load(Relaxed)
}
static INSTALLED: AtomicBool = AtomicBool::new(false);

/// Where the title's pool budget came from: [`BUDGET_TITLES`] until
/// [`lower_budget`] lowers it.
static BUDGET_FROM: AtomicU8 = AtomicU8::new(BUDGET_TITLES);
const BUDGET_TITLES: u8 = 0;
const BUDGET_ASKED: u8 = 1;

/// [`BUDGET_FROM`] in words, for the refusal line.
fn budget_from(from: u8) -> &'static str {
    match from {
        BUDGET_ASKED => "asked for at launch",
        _ => "the title's own",
    }
}

/// The budget the launch asked for (`WINMAC_STREAM_BUDGET`) takes the place
/// of the title's, with the category budgets lowered in its ratio (as
/// `winmac_loader::stream_budget` does at the title's own pager init, which
/// is not run here). Called from [`open`]: the title's init calls the
/// pager's init right after it has set the budgets, and no hand-out comes
/// before it. Only lower: one at or above the title's leaves the title's.
fn lower_budget() {
    let asked = ASKED.load(Relaxed) & !0xFFFF;
    if asked == 0 {
        return;
    }
    let t = title();
    // SAFETY: the title's pool budget, eight bytes in its mapped image.
    let own = unsafe { (t.budget as *const u64).read_volatile() };
    if own == 0 || asked >= own {
        tracing::warn!(
            asked_mb = asked >> 20,
            title_mb = own >> 20,
            "streamed memory: the budget asked for (WINMAC_STREAM_BUDGET) is not below the title's, which stays"
        );
        return;
    }
    for i in 0..CATEGORIES {
        let at = (t.categories + i * 8) as *mut u64;
        // SAFETY: the title's ten budgets, eight bytes each, in its mapped
        // image; its init thread is in the pager's init and nothing reads
        // them before a hand-out.
        unsafe { at.write_volatile(((u128::from(at.read_volatile()) * u128::from(asked) / u128::from(own)) as u64) & !0xFFFF) };
    }
    // SAFETY: the title's pool budget, as above.
    unsafe { (t.budget as *mut u64).write_volatile(asked) };
    BUDGET_FROM.store(BUDGET_ASKED, Relaxed);
    tracing::info!(
        "streamed memory: the title's pool budget lowered from {} MB to {} MB (WINMAC_STREAM_BUDGET), its category \
         budgets in the same ratio",
        own >> 20,
        asked >> 20
    );
}

/// The arena `[base, base + len)` was reserved (in place of
/// `xmem_pager_init`): hand-outs come from it from now on.
///
/// mac: `direct`: the reservation is one the runtime committed whole for
/// Metal buffers' pages to be shown in; then the GPU's half shows such
/// buffers ([`commit_step`]). Else it is only reserved, and every step is
/// The title's own pages committed and wrapped.
///
/// mac: `window_b`: a second reservation of the same kind and size, which
/// The title is told as its GPU window (0: none, the arena is both
/// windows). A step of the GPU's half then shows its Metal
/// buffer at both addresses, as the pool's pages were shown in both
/// windows. With one window for both the title runs in a mode this line
/// had never run it in (its code tests whether the windows are one in more
/// places than the replaced functions), and it went to a black screen again
/// and again.
pub fn open(base: usize, len: usize, direct: bool, window_b: usize) {
    DIRECT.store(direct, Relaxed);
    WINDOW_B.store(if direct { window_b } else { 0 }, Relaxed);
    let pages = (len / PAGE) as u32;
    RESERVED.store(len, Relaxed);
    ARENA[0].store(base, Relaxed);
    ARENA[1].store(pages as usize * PAGE, std::sync::atomic::Ordering::Release);
    let mut st = State::new(base, pages);
    st.auto_prewarm = true;
    st.groups = gpu_groups();
    *state() = Some(st);
    lower_budget();
    if let Err(e) = std::thread::Builder::new().name("winmac pager steps".into()).spawn(reaper) {
        tracing::error!(%e, "streamed memory: no thread to give the arena's empty steps back; they stay committed");
    }
    if prewarm_on() {
        kick_prewarm();
    }
    tracing::info!(
        base = format_args!("{base:#x}"),
        len = format_args!("{:#x}", pages as usize * PAGE),
        direct,
        "streamed memory: the layer's allocator serves the pager's hand-outs from this arena (both of the pager's \
         windows; WINMAC_PAGER_ARENA), the CPU's chunks from its lower half, the GPU's from its upper; no pool is made"
    );
}

/// The arena of `len` bytes could not be reserved: the pager's windows
/// stay unset (said).
pub fn not_reserved(len: usize) {
    tracing::error!(
        len = format_args!("{len:#x}"),
        "streamed memory: the arena could not be reserved; the pager's windows stay unset"
    );
}

fn title() -> &'static Title {
    TITLE.get().expect("the allocator is installed before the title runs")
}

/// The title's lock, held while this lives.
struct Locked(&'static Title);

impl Locked {
    fn take() -> Locked {
        Locked::of(title())
    }

    /// The lock of `t`, taken (none where it names no lock function: tests).
    fn of(t: &'static Title) -> Locked {
        if t.lock_fn != 0 {
            // SAFETY: the title's lock function on its lock, as its pager calls it.
            let lock: extern "system" fn(usize) = unsafe { std::mem::transmute(t.lock_fn) };
            lock(t.lock);
        }
        Locked(t)
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        if self.0.unlock_fn != 0 {
            // SAFETY: as above.
            let unlock: extern "system" fn(usize) = unsafe { std::mem::transmute(self.0.unlock_fn) };
            unlock(self.0.lock);
        }
    }
}

impl Locked {
    fn used(&self) -> u64 {
        // SAFETY: the title's counter, eight bytes in its image; written
        // under the lock this holds.
        unsafe { (self.0.used as *const u64).read_volatile() }
    }
    fn set_used(&self, v: u64) {
        // SAFETY: as above.
        unsafe { (self.0.used as *mut u64).write_volatile(v) }
    }
    fn budget(&self) -> u64 {
        // SAFETY: as above.
        unsafe { (self.0.budget as *const u64).read_volatile() }
    }
    fn starve(&self) {
        // SAFETY: the title's flag, a byte in its image.
        unsafe { (self.0.starved as *mut u8).write_volatile(1) }
    }
    fn peak(&self) {
        let used = self.used();
        // SAFETY: the title's peak, eight bytes in its image.
        unsafe {
            let peak = self.0.peak as *mut u64;
            if peak.read_volatile() < used {
                peak.write_volatile(used);
            }
        }
    }
}

/// What a block was handed out for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// A resource map's virtual chunk: the CPU's.
    Cpu,
    /// A physical chunk: the GPU's.
    Gpu,
}

#[derive(Clone, Copy, Debug)]
struct Block {
    order: u8,
    kind: Kind,
    /// Its first pages that are committed: its chunk's.
    committed: u32,
}

/// A small page: whether it holds GPU chunks, which of its 16 slots are
/// handed out (`used`), and which freed slots still rest behind an in-flight
/// storage read (`resting`, `vodka #4232`).
#[derive(Clone, Copy, Debug)]
struct Small {
    gpu: bool,
    used: u16,
    resting: u16,
}

impl Small {
    #[inline]
    fn occupied(self) -> u16 {
        self.used | self.resting
    }
}

/// The longest run of free slots in a small page's bitmap: its start and
/// length.
fn longest_free(used: u16) -> (u32, u32) {
    let (mut best, mut at, mut run) = ((0, 0), 0, 0);
    for slot in 0..16 {
        if used >> slot & 1 == 0 {
            if run == 0 {
                at = slot;
            }
            run += 1;
            if run > best.1 {
                best = (at, run);
            }
        } else {
            run = 0;
        }
    }
    best
}

/// The first run of `n` free slots in a small page's bitmap.
fn first_fit(used: u16, n: u32) -> Option<u32> {
    let mask = ((1u32 << n) - 1) as u16;
    (0..=16 - n).find(|&slot| used & (mask << slot) == 0)
}

/// The buddy allocator over the arena's pages: free blocks by order, each
/// at a page aligned to its size.
struct Buddy {
    free: Vec<BTreeSet<u32>>,
}

impl Buddy {
    fn new(pages: u32) -> Buddy {
        let mut free = vec![BTreeSet::new(); MAX_ORDER + 1];
        let mut at = 0u32;
        while at < pages {
            let order = (0..=MAX_ORDER as u32)
                .rev()
                .find(|&k| at % (1 << k) == 0 && at as u64 + (1u64 << k) <= pages as u64)
                .unwrap_or(0);
            free[order as usize].insert(at);
            at += 1 << order;
        }
        Buddy { free }
    }

    /// A block of 2^`order` pages: the lowest free one that fits.
    fn take(&mut self, order: usize) -> Option<u32> {
        let (mut k, at) =
            (order..=MAX_ORDER).filter_map(|k| Some((k, *self.free[k].first()?))).min_by_key(|&(_, at)| at)?;
        self.free[k].remove(&at);
        while k > order {
            k -= 1;
            self.free[k].insert(at + (1 << k));
        }
        Some(at)
    }

    fn give(&mut self, mut at: u32, mut order: usize) {
        while order < MAX_ORDER {
            let buddy = at ^ (1 << order);
            if !self.free[order].remove(&buddy) {
                break;
            }
            at = at.min(buddy);
            order += 1;
        }
        self.free[order].insert(at);
    }
}

/// Rounded reservation size under `WINMAC_PAGER_RUNS=1`: blocks `<= 32 MiB`
/// take their exact 64 KiB page count; blocks `> 32 MiB` are rounded up to
/// whole 32 MiB steps so no neighbor can share a step with a multi-step block.
#[inline]
fn runs_alloc_pages(pages: u32) -> u32 {
    if pages > STEP_PAGES {
        pages.next_multiple_of(STEP_PAGES)
    } else {
        pages
    }
}

/// Coalescing 64 KiB-page free-list allocator (`WINMAC_PAGER_RUNS=1`, default OFF).
///
/// Tracks free contiguous runs `(start_page -> len_pages)` in ascending address
/// order within one arena half. Blocks `<= STEP_PAGES` (32 MiB) never cross a
/// `STEP_PAGES` edge; blocks `> STEP_PAGES` start on a `STEP_PAGES` edge and
/// reserve whole 32 MiB steps so zero neighbors share any step with them.
struct PageRuns {
    free: BTreeMap<u32, u32>,
}

impl PageRuns {
    fn new(pages: u32) -> Self {
        let free = if pages > 0 { BTreeMap::from([(0, pages)]) } else { BTreeMap::new() };
        Self { free }
    }

    /// Hands out the lowest-addressed free run for `pages` contiguous pages.
    /// Requests `<= STEP_PAGES` stay strictly inside one 32 MiB step; requests
    /// `> STEP_PAGES` are rounded up to whole steps and start on a step edge.
    fn take(&mut self, pages: u32) -> Option<u32> {
        if pages == 0 {
            return None;
        }
        let need = runs_alloc_pages(pages);
        let chosen = self.free.iter().find_map(|(&start, &len)| {
            let rem = start % STEP_PAGES;
            let fit_start = if need <= STEP_PAGES {
                if rem == 0 || rem + need <= STEP_PAGES {
                    start
                } else {
                    start.checked_add(STEP_PAGES - rem)?
                }
            } else if rem == 0 {
                start
            } else {
                start.checked_add(STEP_PAGES - rem)?
            };
            let end = start.checked_add(len)?;
            let fit_end = fit_start.checked_add(need)?;
            (fit_end <= end).then_some((start, len, fit_start, fit_end))
        })?;
        let (start, len, fit_start, fit_end) = chosen;
        self.cut(start, len, fit_start, fit_end);
        Some(fit_start)
    }

    /// Takes `[from, to)` out of the free run of `len` pages at `start`.
    fn cut(&mut self, start: u32, len: u32, from: u32, to: u32) {
        let end = start + len;
        self.free.remove(&start);
        if from > start {
            self.free.insert(start, from - start);
        }
        if to < end {
            self.free.insert(to, end - to);
        }
    }

    /// [`PageRuns::take`] by class (`WINMAC_PAGER_GPU_GROUPS`; `steps` are this half's): the lowest place in a step
    /// whose first block since it stood empty was of the same class (at most `small` pages, or more), else the first
    /// empty step, else where the plain search finds room. Only where a block goes is another; it is never moved.
    fn take_grouped(&mut self, pages: u32, small: u32, steps: &[Step]) -> Option<u32> {
        if pages == 0 || pages > STEP_PAGES {
            return self.take(pages);
        }
        let (mut same, mut empty) = (None, None);
        'runs: for (&start, &len) in &self.free {
            if len < pages {
                continue;
            }
            let end = start + len;
            // Only the steps at a free run's two ends can hold blocks; the first of those between stands for them all.
            let mut before = None;
            for at in [start, start.next_multiple_of(STEP_PAGES), ((end - 1) / STEP_PAGES * STEP_PAGES).max(start)] {
                if before == Some(at) || at > end - pages || at % STEP_PAGES + pages > STEP_PAGES {
                    continue;
                }
                before = Some(at);
                let Some(step) = steps.get((at / STEP_PAGES) as usize) else { continue };
                if step.live == 0 {
                    empty = empty.or(Some((start, len, at)));
                } else if step.small == (pages <= small) {
                    same = Some((start, len, at));
                    break 'runs;
                }
            }
        }
        let Some((start, len, at)) = same.or(empty) else { return self.take(pages) };
        self.cut(start, len, at, at + pages);
        Some(at)
    }

    /// Returns `[start, start + runs_alloc_pages(pages))` and coalesces with adjacent free runs.
    fn give(&mut self, mut start: u32, pages: u32) {
        let mut len = runs_alloc_pages(pages);
        if len == 0 {
            return;
        }
        if let Some((&prev_start, &prev_len)) = self.free.range(..start).next_back()
            && prev_start.saturating_add(prev_len) == start
        {
            self.free.remove(&prev_start);
            start = prev_start;
            len = len.saturating_add(prev_len);
        }
        let end = start.saturating_add(len);
        if let Some(&next_len) = self.free.get(&end) {
            self.free.remove(&end);
            len = len.saturating_add(next_len);
        }
        self.free.insert(start, len);
    }
}

#[cfg(test)]
static TEST_PAGER_RUNS: AtomicU8 = AtomicU8::new(0);

fn runs_on() -> bool {
    #[cfg(test)]
    match TEST_PAGER_RUNS.load(std::sync::atomic::Ordering::Acquire) {
        1 => return false,
        2 => return true,
        _ => {}
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_PAGER_RUNS");
        if on {
            tracing::info!(
                "WINMAC_PAGER_RUNS=1: coalescing 64 KiB page-run allocator enabled (0 Buddy waste; blocks <= 32 MiB stay inside one step)"
            );
        }
        on
    })
}

/// `WINMAC_PAGER_GPU_GROUPS=1` (off unless set; needs `WINMAC_PAGER_RUNS=1`): in the GPU's half, blocks of at most 4
/// pages (256 KiB) and larger ones fill steps of their own ([`PageRuns::take_grouped`]). Taken as they come, a small
/// block that lives long keeps the whole 32 MiB step of a large one that has gone, wired as it is. A number from 2 to
/// 256 is another line between the two, in pages. 0: off.
fn gpu_groups() -> u32 {
    static PAGES: OnceLock<u32> = OnceLock::new();
    *PAGES.get_or_init(|| {
        let asked = std::env::var("WINMAC_PAGER_GPU_GROUPS").ok().and_then(|v| v.trim().parse::<u32>().ok());
        let pages = match asked {
            Some(1) => 4,
            Some(n @ 2..=256) => n,
            _ => 0,
        };
        if pages != 0 {
            tracing::info!(
                "WINMAC_PAGER_GPU_GROUPS={}: the GPU half's blocks of at most {} KiB and its larger ones fill 32 MiB steps of their own{}",
                asked.unwrap_or(0),
                pages * 64,
                if runs_on() { "" } else { " (without effect: WINMAC_PAGER_RUNS=1 is not set)" }
            );
        }
        pages
    })
}

/// The order of the block for `bytes`: the power of two of pages that holds
/// them.
fn order_for(bytes: u64) -> usize {
    let pages = bytes.div_ceil(PAGE as u64).max(1);
    pages.next_power_of_two().trailing_zeros() as usize
}

fn round64k(bytes: u64) -> u64 {
    bytes.wrapping_add(0xFFFF) & !0xFFFF
}

/// mac: what is committed and wrapped at once, in bytes and in pages.
const STEP: usize = 32 << 20;
const STEP_PAGES: u32 = (STEP / PAGE) as u32;
/// mac: how long a step stands with no page handed out before it goes back
/// to the system ([`tick`]).
const IDLE: std::time::Duration = std::time::Duration::from_secs(2);

/// Spare 32 MiB steps kept pre-committed per arena half under `WINMAC_PAGER_PREWARM=1`
/// (2 GPU-half `MetalPhysicalHeap` steps = 64 MiB wired + 2 CPU-half virtual-only steps).
const PREWARM_SPARE_PER_HALF: usize = 2;

#[cfg(test)]
static TEST_PAGER_PREWARM: AtomicU8 = AtomicU8::new(0);

fn prewarm_on() -> bool {
    #[cfg(test)]
    match TEST_PAGER_PREWARM.load(std::sync::atomic::Ordering::Acquire) {
        1 => return false,
        2 => return true,
        _ => {}
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_PAGER_PREWARM");
        if on {
            tracing::info!(
                "WINMAC_PAGER_PREWARM=1: background worker keeps {PREWARM_SPARE_PER_HALF} spare 32 MiB steps warm per arena half off-lock"
            );
        }
        on
    })
}

/// Completion latch for an off-lock background step commit so foreground allocations touching
/// other steps never block, while a rare frontier collision waits only on this leaf latch
/// (`g_xmem_pager_lock` -> `STATE` -> `InflightCommit::done`, cycle-free).
struct InflightCommit {
    done: Mutex<Option<bool>>,
    cv: Condvar,
}

impl InflightCommit {
    fn new() -> Self {
        Self { done: Mutex::new(None), cv: Condvar::new() }
    }

    fn finish(&self, ok: bool) {
        let mut g = self.done.lock().unwrap_or_else(|e| e.into_inner());
        *g = Some(ok);
        drop(g);
        self.cv.notify_all();
    }

    fn wait(&self) -> bool {
        let mut g = self.done.lock().unwrap_or_else(|e| e.into_inner());
        while g.is_none() {
            g = self.cv.wait(g).unwrap_or_else(|e| e.into_inner());
        }
        g.unwrap_or(false)
    }
}

static NEXT_ARENA_GEN: AtomicU64 = AtomicU64::new(1);

/// mac: a step of the arena: its pages handed out (or resting), whether it
/// is committed (or being pre-committed off-lock), and since when it has had none handed out.
#[derive(Clone, Default)]
struct Step {
    live: u32,
    /// Whether the first block since it stood empty was a small one ([`gpu_groups`]); says nothing while none is live.
    small: bool,
    committed: bool,
    inflight: Option<Arc<InflightCommit>>,
    idle: Option<std::time::Instant>,
    /// When it last went back to the system ([`known_at`]).
    gone: Option<std::time::Instant>,
}

struct State {
    arena_gen: u64,
    auto_prewarm: bool,
    base: usize,
    pages: u32,
    /// mac: the first page of the GPU's half; the CPU's is `[0, half)`.
    half: u32,
    /// The halves' allocators (CPU, GPU), each over its own pages from 0.
    buddy: [Buddy; 2],
    /// Coalescing 64 KiB page-run allocators (`WINMAC_PAGER_RUNS=1`).
    page_runs: [PageRuns; 2],
    runs_mode: bool,
    /// The most pages of a small block of the GPU's half, whose steps large ones avoid; 0: no classes ([`gpu_groups`];
    /// [`open`] sets it).
    groups: u32,
    /// mac: the steps, by `page / STEP_PAGES`.
    steps: Vec<Step>,
    /// mac: how a step is committed and wrapped, and unwrapped and
    /// decommitted ([`commit_step`], [`decommit_step`]; tests count instead).
    committer: fn(usize, usize, bool) -> bool,
    decommitter: fn(usize, usize) -> bool,
    /// Live blocks by first page.
    blocks: BTreeMap<u32, Block>,
    /// Small pages by page, and per class (CPU 0, GPU 1) and longest free
    /// run (1 to 16) the pages that have it.
    small: BTreeMap<u32, Small>,
    runs: [[BTreeSet<u32>; 17]; 2],
    /// Blocks given back while a storage read still wrote them (first
    /// page, order and committed pages): free again once it does not
    /// ([`State::settle`]).
    resting: Vec<(u32, usize, u32)>,
    /// Small pages that currently hold one or more `resting` 4 KiB slots
    /// (`vodka #4232`): reclaimed in [`State::settle_small`].
    resting_small: Vec<u32>,
    /// What is handed out, by the allocator's own count: blocks of chunks
    /// (their chunks' bytes rounded to 64 KiB), small pages (64 KiB each).
    counted: u64,
}

/// Settles resting blocks in place, keeping the vector's allocation for later waits.
fn settle_resting(
    resting: &mut Vec<(u32, usize, u32)>,
    mut written: impl FnMut(u32, u32) -> bool,
    mut release: impl FnMut(u32, usize, u32),
) {
    let mut i = 0;
    while i < resting.len() {
        let (page, order, committed) = resting[i];
        if written(page, committed) {
            i += 1;
        } else {
            // Resting ranges are independent; their order does not affect release.
            resting.swap_remove(i);
            release(page, order, committed);
        }
    }
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

impl State {
    fn new(base: usize, pages: u32) -> State {
        // The halves meet on a step's edge.
        let half = (pages / 2) / STEP_PAGES * STEP_PAGES;
        State {
            arena_gen: NEXT_ARENA_GEN.fetch_add(1, Relaxed),
            auto_prewarm: false,
            base,
            pages,
            half,
            buddy: [Buddy::new(half), Buddy::new(pages - half)],
            page_runs: [PageRuns::new(half), PageRuns::new(pages - half)],
            runs_mode: runs_on(),
            groups: 0,
            steps: vec![Step::default(); pages.div_ceil(STEP_PAGES) as usize],
            committer: commit_step,
            decommitter: decommit_step,
            blocks: BTreeMap::new(),
            small: BTreeMap::new(),
            runs: std::array::from_fn(|_| std::array::from_fn(|_| BTreeSet::new())),
            resting: Vec::new(),
            resting_small: Vec::new(),
            counted: 0,
        }
    }

    #[inline]
    fn block_span(&self, b: Block) -> u32 {
        if self.runs_mode {
            runs_alloc_pages(b.committed)
        } else {
            1u32 << b.order
        }
    }

    /// A block of `pages` (or 2^`order` under Buddy) pages of the half (the
    /// GPU's or the CPU's): the lowest free one that fits.
    fn take(&mut self, order: usize, pages: u32, gpu: bool) -> Option<u32> {
        let idx = usize::from(gpu);
        let at = if self.runs_mode && gpu && self.groups != 0 {
            let first = self.half_step();
            self.page_runs[idx].take_grouped(pages, self.groups, &self.steps[first..])?
        } else if self.runs_mode {
            self.page_runs[idx].take(pages)?
        } else {
            self.buddy[idx].take(order)?
        };
        Some(if gpu { at + self.half } else { at })
    }

    /// The block at `page` goes back to its half's free ones.
    fn free(&mut self, page: u32, order: usize, pages: u32) {
        if page >= self.half {
            if self.runs_mode {
                self.page_runs[1].give(page - self.half, pages);
            } else {
                self.buddy[1].give(page - self.half, order);
            }
        } else if self.runs_mode {
            self.page_runs[0].give(page, pages);
        } else {
            self.buddy[0].give(page, order);
        }
    }

    fn address(&self, page: u32) -> usize {
        self.base + page as usize * PAGE
    }

    /// The arena page of `address`, if it lies in the arena.
    fn page_of(&self, address: usize) -> Option<u32> {
        let off = address.checked_sub(self.base)?;
        let page = (off / PAGE) as u32;
        (page < self.pages).then_some(page)
    }

    /// [`known_at`] for an address of the arena.
    fn known_at(&self, address: usize) -> Option<String> {
        let page = self.page_of(address)?;
        let slot = (address - self.address(page)) / SLOT;
        let block = self.blocks.range(..=page).next_back().filter(|&(&first, b)| page - first < self.block_span(*b));
        let rests = || self.resting.iter().any(|&(first, _, pages)| (first..first + pages).contains(&page));
        let held = match (self.small.get(&page), block) {
            (Some(s), _) if s.used >> slot & 1 != 0 => "handed out",
            (Some(s), _) if s.resting >> slot & 1 != 0 => "given back while it was still loaded",
            (None, Some((&first, b))) if page - first < b.committed => "handed out",
            (None, Some(_)) => "behind the end of what was handed out",
            (None, None) if rests() => "given back while it was still loaded",
            _ => "not handed out",
        };
        let step = &self.steps[(page / STEP_PAGES) as usize];
        let state = if step.committed { "" } else { ", its step is not committed" };
        let gone = step.gone.map_or(String::new(), |t| format!(", the step last went back to the system {} ms ago", t.elapsed().as_millis()));
        Some(format!("streamed memory, {held}{state}{gone}"))
    }

    /// Whether a storage read still writes the block's exact `committed` pages
    /// at `page` (never Buddy's rounded `PAGE << order`, which could overlap a
    /// neighbor under `WINMAC_PAGER_RUNS=1`).
    fn written(&self, page: u32, committed: u32) -> bool {
        Self::written_at(self.base, page, committed)
    }

    fn written_at(base: usize, page: u32, committed: u32) -> bool {
        add(IN_FLIGHT_ASKS, 1);
        in_flight(base + page as usize * PAGE, committed as usize * PAGE)
    }

    /// A block nothing holds any more, its first `committed` pages
    /// committed, goes back to the free ones and its pages to the system,
    /// unless a storage read still writes it: then it rests as it is.
    fn give(&mut self, page: u32, order: usize, committed: u32) {
        if self.written(page, committed) {
            self.resting.push((page, order, committed));
            add(RESTED, 1);
        } else {
            self.decommit(page, committed);
            self.free(page, order, committed);
        }
    }

    /// Reclaims `resting` 4 KiB slots on shared small pages whose in-flight
    /// storage reads have finished (`vodka #4232`).
    fn settle_small(&mut self) {
        if self.resting_small.is_empty() {
            return;
        }
        let base = self.base;
        let mut i = 0;
        while i < self.resting_small.len() {
            let page = self.resting_small[i];
            let Some(mut s) = self.small.get(&page).copied() else {
                self.resting_small.swap_remove(i);
                continue;
            };
            if s.resting == 0 {
                self.resting_small.swap_remove(i);
                continue;
            }
            let still_busy = in_flight_slots(base + page as usize * PAGE, s.resting);
            if still_busy != s.resting {
                s.resting = still_busy;
                self.set_small(page, s);
            }
            if s.resting == 0 {
                self.resting_small.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }

    /// The resting blocks and small-page slots whose reads are done go back to the free ones.
    fn settle(&mut self) {
        self.settle_small();
        if self.resting.is_empty() {
            return;
        }
        let base = self.base;
        let mut resting = std::mem::take(&mut self.resting);
        let mut done = Vec::new();
        settle_resting(
            &mut resting,
            |page, committed| Self::written_at(base, page, committed),
            |page, order, committed| done.push((page, order, committed)),
        );
        self.resting = resting;
        for (page, order, committed) in done {
            self.decommit(page, committed);
            self.free(page, order, committed);
        }
    }

    /// The steps `pages` pages from `page` lie in, with the pages of each.
    fn steps_of(page: u32, pages: u32) -> impl Iterator<Item = (usize, u32)> {
        let end = page + pages;
        (page / STEP_PAGES..end.div_ceil(STEP_PAGES)).map(move |s| {
            let (from, to) = ((s * STEP_PAGES).max(page), ((s + 1) * STEP_PAGES).min(end));
            (s as usize, to - from)
        })
    }

    /// A step's range in the arena.
    fn step_range(&self, step: usize) -> (usize, usize) {
        let from = step * STEP;
        (self.base + from, STEP.min(self.pages as usize * PAGE - from))
    }

    /// Counts `pages` pages from `page`, which a hand-out takes from the
    /// free ones, as handed out, their steps committed and wrapped that are
    /// not (mac: not the pages themselves); false if the host
    /// refused, and then nothing is counted.
    fn half_step(&self) -> usize {
        ((self.half / STEP_PAGES) as usize).min(self.steps.len())
    }

    fn warm_spares_in_half(&self, gpu: bool) -> usize {
        let hs = self.half_step();
        let range = if gpu { hs..self.steps.len() } else { 0..hs };
        self.steps[range]
            .iter()
            .filter(|s| (s.committed && s.live == 0) || s.inflight.is_some())
            .count()
    }

    fn needs_prewarm(&self) -> bool {
        self.auto_prewarm
            && prewarm_on()
            && (self.warm_spares_in_half(true) < PREWARM_SPARE_PER_HALF
                || self.warm_spares_in_half(false) < PREWARM_SPARE_PER_HALF)
    }

    fn commit(&mut self, page: u32, pages: u32) -> bool {
        for (step, _) in Self::steps_of(page, pages) {
            if self.steps[step].committed {
                continue;
            }
            let (at, len) = self.step_range(step);
            let gpu = step as u32 * STEP_PAGES >= self.half;
            if let Some(latch) = self.steps[step].inflight.take()
                && latch.wait()
            {
                self.steps[step].committed = true;
                add(COMMITS, 1);
                COMMITTED.fetch_add(len as u64, Relaxed);
                PREWARMED_STEPS.fetch_add(1, Relaxed);
                continue;
            }
            if !(self.committer)(at, len, gpu) {
                return false;
            }
            self.steps[step].committed = true;
            add(COMMITS, 1);
            COMMITTED.fetch_add(len as u64, Relaxed);
        }
        let small = pages <= self.groups;
        for (step, n) in Self::steps_of(page, pages) {
            let s = &mut self.steps[step];
            if s.live == 0 && s.idle.take().is_some() {
                IDLE_STEPS.fetch_sub(1, Relaxed);
            }
            if s.live == 0 {
                s.small = small;
            }
            s.live += n;
        }
        for edge in edges_across(page, pages) {
            if let Some(c) = CROSSING.get(edge) {
                c.fetch_add(1, Relaxed);
            }
        }
        true
    }

    /// The `pages` pages from `page`, of a block that goes back to the free
    /// ones, are handed out no more; a step left with none stands idle from
    /// now, and goes back to the system after [`IDLE`] ([`reaper`]).
    fn decommit(&mut self, page: u32, pages: u32) {
        for edge in edges_across(page, pages) {
            if let Some(c) = CROSSING.get(edge) {
                c.fetch_sub(1, Relaxed);
            }
        }
        for (step, n) in Self::steps_of(page, pages) {
            let s = &mut self.steps[step];
            s.live = s.live.saturating_sub(n);
            if s.live == 0 && s.committed && s.idle.is_none() {
                s.idle = Some(std::time::Instant::now());
                IDLE_STEPS.fetch_add(1, Relaxed);
            }
        }
    }

    /// mac: the steps that have stood empty since before `before` go back
    /// to the system: unwrapped, then decommitted (the allocator's lock
    /// held, so that no hand-out commits one meanwhile). How many went.
    fn reap(&mut self, before: std::time::Instant) -> usize {
        let keep_spares = if self.auto_prewarm && prewarm_on() { PREWARM_SPARE_PER_HALF } else { 0 };
        let hs = self.half_step();
        let mut empty = [
            self.steps[..hs].iter().filter(|s| s.committed && s.live == 0).count(),
            self.steps[hs..].iter().filter(|s| s.committed && s.live == 0).count(),
        ];
        let has_expired = [
            self.steps[..hs].iter().any(|s| s.committed && s.live == 0 && s.idle.is_some_and(|t| t <= before)),
            self.steps[hs..].iter().any(|s| s.committed && s.live == 0 && s.idle.is_some_and(|t| t <= before)),
        ];
        let mut gone = 0;
        // Walk from highest step downward when retaining warm spares so the lowest-addressed
        // empty steps (which `Buddy::take` hands out first) stay warm while higher excess steps
        // (including unused speculative higher prewarms) reap first.
        let total = self.steps.len();
        for k in 0..total {
            let step = if keep_spares > 0 { total - 1 - k } else { k };
            let half_idx = usize::from(step >= hs);
            if !has_expired[half_idx] {
                continue;
            }
            let is_eligible = {
                let s = &self.steps[step];
                s.committed
                    && s.inflight.is_none()
                    && s.live == 0
                    && (s.idle.is_some_and(|since| since <= before) || (keep_spares > 0 && s.idle.is_none()))
            };
            if !is_eligible {
                continue;
            }
            if empty[half_idx] <= keep_spares {
                if self.steps[step].idle.take().is_some() {
                    IDLE_STEPS.fetch_sub(1, Relaxed);
                }
                continue;
            }
            let (at, len) = self.step_range(step);
            if !(self.decommitter)(at, len) {
                // Refused (said): it stays committed and is not asked again.
                if self.steps[step].idle.take().is_some() {
                    IDLE_STEPS.fetch_sub(1, Relaxed);
                }
                continue;
            }
            let was_idle = self.steps[step].idle.is_some();
            self.steps[step] = Step { gone: Some(std::time::Instant::now()), ..Step::default() };
            empty[half_idx] = empty[half_idx].saturating_sub(1);
            if was_idle {
                IDLE_STEPS.fetch_sub(1, Relaxed);
            }
            add(DECOMMITS, 1);
            COMMITTED.fetch_sub(len as u64, Relaxed);
            gone += 1;
            // By class a peak leaves several steps empty at once: they go one by one, half a second apart ([`reaper`]),
            // for a hand-out waits while they go.
            if self.groups != 0 {
                break;
            }
        }
        gone
    }

    /// A block that holds `bytes`, handed out as `kind`: it counts `bytes`
    /// (a multiple of 64 KiB).
    fn block(&mut self, bytes: u64, kind: Kind) -> Option<usize> {
        let order = order_for(bytes);
        let committed = (round64k(bytes) / PAGE as u64) as u32;
        self.settle();
        let Some(page) = self.take(order, committed, kind == Kind::Gpu) else {
            refuse(REFUSED_ROOM, round64k(bytes));
            return None;
        };
        if !self.commit(page, committed) {
            self.free(page, order, committed);
            refuse(REFUSED_ROOM, round64k(bytes));
            return None;
        }
        self.blocks.insert(page, Block { order: order as u8, kind, committed });
        self.counted += round64k(bytes);
        Some(self.address(page))
    }

    /// Gives back the block at `address` that was handed out as `kind` for
    /// `bytes`: its bytes counted, or None (said) if no such block is live.
    fn unblock(&mut self, address: usize, bytes: u64, kind: Kind, what: &str) -> Option<Block> {
        let page = self.page_of(address).filter(|&p| self.address(p) == address);
        let Some((page, b)) = page.and_then(|p| Some((p, *self.blocks.get(&p)?))) else {
            breach(format_args!("{what}: {address:#x}+{bytes:#x} is no block handed out; nothing is given back"));
            return None;
        };
        let span_bytes = self.block_span(b) as usize * PAGE;
        if b.kind != kind || span_bytes < round64k(bytes) as usize {
            breach(format_args!(
                "{what}: {address:#x}+{bytes:#x} does not match the block handed out there ({:?}, {:#x} bytes); \
                 nothing is given back",
                b.kind,
                span_bytes
            ));
            return None;
        }
        self.blocks.remove(&page);
        self.give(page, b.order as usize, b.committed);
        self.counted = self.counted.saturating_sub(round64k(bytes));
        // The Metal ray-tracing structures named in the block end (`WINMAC_METAL_RT_FREE`).
        // Use exact `committed` length (never Buddy's rounded `PAGE << b.order`).
        crate::metal::rt::released(address, b.committed as usize * PAGE);
        // And what the GPU wrote into textures there (`WINMAC_METAL_TARGET_EVICT`).
        crate::metal::texture::memory_ended(address, b.committed as usize * PAGE);
        Some(b)
    }

    fn index(&mut self, page: u32, s: Small, on: bool) {
        let occ = s.occupied();
        let run = if occ == u16::MAX { 0 } else { longest_free(occ).1 } as usize;
        if run == 0 {
            return;
        }
        let set = &mut self.runs[usize::from(s.gpu)][run];
        if on {
            set.insert(page);
        } else {
            set.remove(&page);
        }
    }

    fn set_small(&mut self, page: u32, s: Small) {
        if let Some(old) = self.small.insert(page, s) {
            self.index(page, old, false);
        }
        self.index(page, s, true);
    }

    /// `n` slots (1 to 16) in a small page of the class, from an existing
    /// page if one has them; a new page adds 64 KiB to the title's count,
    /// unless it stands at the budget.
    fn slots(&mut self, t: &Locked, n: u32, gpu: bool) -> Option<usize> {
        if n <= 15 {
            let mut found = (n as usize..=16)
                .filter_map(|run| self.runs[usize::from(gpu)][run].first().copied())
                .min();
            if found.is_none() && !self.resting_small.is_empty() {
                self.settle_small();
                found = (n as usize..=16)
                    .filter_map(|run| self.runs[usize::from(gpu)][run].first().copied())
                    .min();
            }
            if let Some(page) = found {
                let mut s = self.small[&page];
                let slot = first_fit(s.occupied(), n).expect("a page indexed by its longest free run has it");
                s.used |= (((1u32 << n) - 1) as u16) << slot;
                self.set_small(page, s);
                return Some(self.address(page) + slot as usize * SLOT);
            }
        }
        let asked = u64::from(n) * SLOT as u64;
        if t.used() == t.budget() {
            refuse(REFUSED_BUDGET, asked);
            return None;
        }
        self.settle();
        let Some(page) = self.take(0, 1, gpu) else {
            refuse(REFUSED_ROOM, asked);
            return None;
        };
        if !self.commit(page, 1) {
            self.free(page, 0, 1);
            refuse(REFUSED_ROOM, asked);
            return None;
        }
        t.set_used(t.used() + PAGE as u64);
        self.counted += PAGE as u64;
        self.set_small(page, Small { gpu, used: ((1u32 << n) - 1) as u16, resting: 0 });
        add(SMALL_PAGES, 1);
        Some(self.address(page))
    }

    /// Gives back `n` slots from `address` (the title's
    /// `xmem_pager_free_small`): a page handed out as a one-page block
    /// becomes a small page first, all of its slots handed out; a small page
    /// emptied goes back, and takes 64 KiB from the title's count.
    fn unslot(&mut self, t: &Locked, address: usize, n: u32, what: &str) {
        self.unslot_with(t, address, n, what, true);
    }

    fn unslot_with(&mut self, t: &Locked, address: usize, n: u32, what: &str, published: bool) {
        let Some(page) = self.page_of(address) else {
            breach(format_args!("{what}: {address:#x} is outside the arena; nothing is given back"));
            return;
        };
        let slot = ((address - self.address(page)) / SLOT) as u32;
        if n == 0 || slot + n > 16 || address % SLOT != 0 {
            breach(format_args!(
                "{what}: {n} slots from {address:#x} do not lie in one small page; nothing is given back"
            ));
            return;
        }
        if !self.small.contains_key(&page) {
            match self.blocks.get(&page) {
                Some(b) if self.block_span(*b) == 1 => {
                    let gpu = b.kind == Kind::Gpu;
                    self.blocks.remove(&page);
                    // Its 64 KiB stay counted, as the small page's.
                    self.set_small(page, Small { gpu, used: u16::MAX, resting: 0 });
                    add(MADE_SMALL, 1);
                }
                _ => {
                    breach(format_args!(
                        "{what}: {n} slots from {address:#x}, a page that is no small page; nothing is given back"
                    ));
                    return;
                }
            }
        }
        let mut s = self.small[&page];
        let mask = (((1u32 << n) - 1) as u16) << slot;
        if s.used & mask != mask {
            breach(format_args!(
                "{what}: {n} slots from {address:#x}, of which some were not handed out (page {:#06x}); nothing is \
                 given back",
                s.used
            ));
            return;
        }
        s.used &= !mask;
        // The Metal ray-tracing structures named in the slots end (`WINMAC_METAL_RT_FREE`).
        crate::metal::rt::released(address, (n as usize) << 12);
        if s.used != 0 {
            if published {
                let busy = in_flight_slots(self.address(page), mask);
                if busy != 0 {
                    let was_resting = s.resting != 0;
                    s.resting |= busy;
                    if !was_resting {
                        self.resting_small.push(page);
                    }
                    add(RESTED_SLOTS, u64::from(busy.count_ones()));
                }
            }
            self.set_small(page, s);
            return;
        }
        if s.resting != 0
            && let Some(pos) = self.resting_small.iter().position(|&p| p == page)
        {
            self.resting_small.swap_remove(pos);
        }
        self.index(page, self.small[&page], false);
        self.small.remove(&page);
        self.give(page, 0, 1);
        t.set_used(t.used().wrapping_sub(PAGE as u64));
        self.counted = self.counted.saturating_sub(PAGE as u64);
        add(SMALL_EMPTIED, 1);
    }
}

/// A chunk of a resource map, 24 bytes from +16: `{source, destination,
/// size}`; the virtual chunks first.
///
/// # Safety
/// `map` is a live resource map with at least `i + 1` chunks.
unsafe fn chunk(map: *mut u8, i: usize) -> *mut u64 {
    // SAFETY: by the contract.
    unsafe { map.add(16 + 24 * i).cast::<u64>() }
}

/// In place of `xmem_pager_alloc_resource_map(cmds, map)`: every chunk of
/// the map gets its memory (the destination of each written in the map,
/// the map's base the first chunk's), or none does. True if they did.
///
/// # Safety
/// `map` is the title's resource map (`virtual_count` at +0,
/// `physical_count` at +1, the base at +8, the chunks from +16), alive and
/// the caller's for the call.
pub unsafe fn alloc_map(map: *mut u8) -> bool {
    // SAFETY: by the contract.
    unsafe { alloc_map_locked(map, Locked::take()) }
}

/// [`alloc_map`] with the title's lock taken.
unsafe fn alloc_map_locked(map: *mut u8, t: Locked) -> bool {
    // SAFETY: the map's header and chunks, by the contract.
    let (virtuals, physicals) = unsafe { (usize::from(map.read()), usize::from(map.add(1).read())) };
    let count = virtuals + physicals;
    // SAFETY: as above.
    let size = |i: usize| unsafe { chunk(map, i).add(2).read_unaligned() };
    // The title's estimate before any hand-out: blocks by their 64 KiB, the
    // slots of the small chunks (4 KiB each, summed in 32 bits) by the 64
    // KiB pages they would fill together.
    let (mut slots, mut blocks) = (0u32, 0u64);
    for i in 0..count {
        let s = size(i);
        if s.wrapping_add(4095) < 0x10000 {
            slots = slots.wrapping_add((s.wrapping_add(4095) & 0xF000) as u32);
        } else {
            blocks = blocks.wrapping_add(round64k(s));
        }
    }
    let total = blocks.wrapping_add(u64::from(slots.wrapping_add(0xFFFF) & 0xFFFF_0000));
    if t.used().wrapping_add(total) > t.budget() {
        t.starve();
        refuse(REFUSED_BUDGET, total);
        return false;
    }
    let mut g = state();
    let Some(st) = g.as_mut() else {
        breach(format_args!("a resource map's hand-out before the arena was opened; it is refused"));
        return false;
    };
    let mut done = 0;
    for i in 0..count {
        let s = size(i);
        let gpu = i >= virtuals;
        let at = if s < BIG {
            st.slots(&t, slots_for(s), gpu)
        } else {
            st.block(round64k(s), if gpu { Kind::Gpu } else { Kind::Cpu })
        };
        let Some(at) = at else { break };
        // SAFETY: as above.
        unsafe { chunk(map, i).add(1).write_unaligned(at as u64) };
        done += 1;
    }
    if done < count {
        // What was handed out goes back, the last first; the title's count
        // keeps only what its small pages did.
        for i in (0..done).rev() {
            let s = size(i);
            // SAFETY: as above.
            let at = unsafe { chunk(map, i).add(1).read_unaligned() } as usize;
            if s < BIG {
                st.unslot_with(&t, at, slots_for(s), "a refused map's hand-out back", false);
            } else {
                let kind = if i >= virtuals { Kind::Gpu } else { Kind::Cpu };
                let _ = st.unblock(at, round64k(s), kind, "a refused map's hand-out back");
            }
        }
        add(REFUSED_MAPS, 1);
        return false;
    }
    let kick = st.needs_prewarm();
    drop(g);
    for i in 0..count {
        let s = size(i);
        let gpu = i >= virtuals;
        if s >= BIG {
            t.set_used(t.used().wrapping_add(round64k(s)));
            add(if gpu { BLOCKS_GPU } else { BLOCKS_CPU }, 1);
        } else {
            add(if gpu { SLOTS_GPU } else { SLOTS_CPU }, 1);
        }
    }
    t.peak();
    // SAFETY: as above; the title's map takes its first chunk's address as
    // its base (whatever +24 holds when the map is empty).
    unsafe { map.add(8).cast::<u64>().write_unaligned(map.add(24).cast::<u64>().read_unaligned()) };
    drop(t);
    if kick {
        kick_prewarm();
    }
    true
}

/// The slots of a small chunk of `size` bytes; a chunk of no bytes takes
/// one, so that its address is its own.
fn slots_for(size: u64) -> u32 {
    (size.wrapping_add(4095) >> 12).clamp(1, 16) as u32
}

/// In place of `xmem_pager_free_resource_map(cmds, map)`: the map's chunks
/// go back, but with a page count at +2 (`small_pages`) the last virtual
/// chunk keeps its first `small_pages` slots (as a small page), and the
/// title's loop then walks one chunk fewer from the first.
///
/// # Safety
/// As [`alloc_map`].
pub unsafe fn free_map(map: *mut u8) {
    // SAFETY: by the contract.
    unsafe { free_map_locked(map, Locked::take()) }
}

/// [`free_map`] with the title's lock taken.
unsafe fn free_map_locked(map: *mut u8, t: Locked) {
    // SAFETY: the map's header, by the contract.
    let (mut virtuals, physicals, kept) =
        unsafe { (usize::from(map.read()), usize::from(map.add(1).read()), map.add(2).cast::<u16>().read_unaligned()) };
    // SAFETY: the map's chunks.
    let field = |i: usize, f: usize| unsafe { chunk(map, i).add(f).read_unaligned() };
    let mut g = state();
    let Some(st) = g.as_mut() else {
        breach(format_args!("a resource map's release before the arena was opened; nothing is given back"));
        return;
    };
    // The first physical chunk, as the header says.
    let first_physical = virtuals;
    if kept != 0 && virtuals != 0 {
        let i = virtuals - 1;
        let (at, size) = (field(i, 1) as usize, field(i, 2));
        trim(st, &t, at, size, kept);
        virtuals -= 1;
    } else if kept != 0 {
        breach(format_args!("a map with a page count and no virtual chunk; the count is not read"));
    }
    if kept != 0 && physicals != 0 {
        breach(format_args!(
            "a map with a page count and {physicals} physical chunks: the title's release walks its chunks from the \
             first to one before the last, as here"
        ));
    }
    for i in 0..virtuals + physicals {
        let (at, size) = (field(i, 1) as usize, field(i, 2));
        let gpu = i >= first_physical;
        if size < BIG {
            st.unslot(&t, at, slots_for(size), "a map's small chunk");
            add(if gpu { FREED_SLOTS_GPU } else { FREED_SLOTS_CPU }, 1);
            continue;
        }
        let bytes = round64k(size);
        if st.unblock(at, bytes, if gpu { Kind::Gpu } else { Kind::Cpu }, "a map's chunk").is_none() {
            continue;
        }
        t.set_used(t.used().wrapping_sub(bytes));
        add(if gpu { FREED_GPU } else { FREED_CPU }, 1);
    }
}

/// The trim of the chunk at `at`, `size` bytes, to its first `kept` slots
/// (the title's release of a map with a page count): the 64 KiB pages past
/// the kept slots' go back (and leave the title's count), and the kept
/// slots' last page becomes a small page whose slots past them go back.
fn trim(st: &mut State, t: &Locked, at: usize, size: u64, kept: u16) {
    add(TRIMS, 1);
    let keep = (u64::from(kept) << 12).wrapping_add(0xFFFF) & 0x1FFF_0000;
    let gone = (size.wrapping_add(4095) & !0xFFFF).wrapping_sub(keep);
    if size >= BIG {
        let Some(page) = st.page_of(at).filter(|&p| st.address(p) == at) else {
            breach(format_args!("a trim of {at:#x}+{size:#x}, which is no block; nothing is given back"));
            return;
        };
        let Some(b) = st.blocks.get(&page).copied() else {
            breach(format_args!("a trim of {at:#x}+{size:#x}, which is no block; nothing is given back"));
            return;
        };
        if st.block_span(b) != 1 || gone != 0 {
            // The title's trim writer trims chunks of at most 64 KiB, which
            // are one page.
            breach(format_args!(
                "a trim of {at:#x}+{size:#x} to {kept} slots, a block of {} pages: not a shape the title makes; the \
                 chunk is kept whole",
                st.block_span(b)
            ));
            return;
        }
        if kept & 0xF != 0 {
            st.unslot(t, at + (usize::from(kept) << 12), 16 - u32::from(kept & 0xF), "a trim");
        }
        return;
    }
    // A chunk of slots: the slots past the kept ones go back. Under 61441
    // bytes the title's own arithmetic would also give back a range of
    // pages that is not there (its 64 KiB rounding of the size is 0 and of
    // the kept slots is not).
    if gone != 0 {
        breach(format_args!(
            "a trim of the small chunk {at:#x}+{size:#x} to {kept} slots, which the title's release would mishandle; \
             its slots past those go back"
        ));
    }
    let n = slots_for(size);
    if u32::from(kept) < n {
        st.unslot(t, at + (usize::from(kept) << 12), n - u32::from(kept), "a trim of a small chunk");
    }
}

/// Something the allocator was asked that does not match what it holds:
/// said loudly (the first [`SAID`] of them), counted for the report.
fn breach(what: std::fmt::Arguments) {
    const SAID: u64 = 64;
    let n = BREACHES.fetch_add(1, Relaxed);
    if n < SAID {
        tracing::error!("streamed memory: {what} (an invariant of the allocator broken; {} so far)", n + 1);
    } else if n == SAID {
        tracing::error!("streamed memory: further broken invariants are counted in the report only");
    }
}

// Per-frame counts.
const BLOCKS_CPU: usize = 0;
const BLOCKS_GPU: usize = 1;
const SLOTS_CPU: usize = 2;
const SLOTS_GPU: usize = 3;
const FREED_CPU: usize = 5;
const FREED_GPU: usize = 6;
const FREED_SLOTS_CPU: usize = 7;
const FREED_SLOTS_GPU: usize = 8;
const SMALL_PAGES: usize = 10;
const SMALL_EMPTIED: usize = 11;
const MADE_SMALL: usize = 12;
const TRIMS: usize = 13;
const REFUSED_BUDGET: usize = 14;
const REFUSED_MAPS: usize = 15;
const REFUSED_ROOM: usize = 16;
const RESTED: usize = 21;
const COMMITS: usize = 22;
const DECOMMITS: usize = 23;
/// Nanoseconds in the system's commits and decommits.
const SYSTEM_NS: usize = 24;
/// Asks whether a storage read writes a block ([`State::written`]).
const IN_FLIGHT_ASKS: usize = 25;
/// The bytes asked for by the hand-outs refused for the budget and for room
/// (a refused map's estimate; a refused chunk's blocks or slots).
const REFUSED_BUDGET_BYTES: usize = 27;
const REFUSED_ROOM_BYTES: usize = 28;
const RESTED_SLOTS: usize = 29;
const COUNTS: usize = 30;

static FRAME: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
static BREACHES: AtomicU64 = AtomicU64::new(0);
/// Bytes of the arena committed now.
static COMMITTED: AtomicU64 = AtomicU64::new(0);

fn add(i: usize, n: u64) {
    FRAME[i].fetch_add(n, Relaxed);
}

/// Hand-outs refused since the start: for the title's budget, for room.
static REFUSED_SO_FAR: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// mac: for a fault's report ([`crate::fault_report`]): what the allocator holds the memory at `address` for, if it is its own.
pub(crate) fn known_at(address: usize) -> Option<String> {
    if !in_arena(address, 1) {
        return None;
    }
    let Some(state) = crate::fault_report::free(STATE.try_lock()) else { return Some("streamed memory (busy right now)".into()) };
    let said = state.as_ref()?.known_at(address)?;
    let reads = crate::fault_report::free(READS.try_lock());
    let read = reads.is_some_and(|r| r.iter().any(|&(at, n)| address.wrapping_sub(at) < n));
    Some(if read { format!("{said}, a loading request for it is on its way") } else { said })
}

/// mac: likewise, how the allocator stands. The counters are the title's, read without its lock.
pub(crate) fn stands() -> Option<String> {
    if ARENA[1].load(Relaxed) == 0 {
        return None;
    }
    let mb = |b: u64| b >> 20;
    let (used, budget) = title_use();
    let [refused, no_room] = [0, 1].map(|i| REFUSED_SO_FAR[i].load(Relaxed));
    Some(format!(
        "streamed memory: {} of {} MB in use, {} MB committed; refused since the start {refused} for the budget and {no_room} for room; {} broken invariants",
        mb(used),
        mb(budget),
        mb(COMMITTED.load(Relaxed)),
        BREACHES.load(Relaxed)
    ))
}

/// A hand-out of `bytes` refused for the reason `i` ([`REFUSED_BUDGET`] or
/// [`REFUSED_ROOM`]): counted, and its bytes summed.
fn refuse(i: usize, bytes: u64) {
    REFUSED_SO_FAR[usize::from(i != REFUSED_BUDGET)].fetch_add(1, Relaxed);
    add(i, 1);
    add(if i == REFUSED_BUDGET { REFUSED_BUDGET_BYTES } else { REFUSED_ROOM_BYTES }, bytes);
}

/// The shortest time between two INFO lines of refused hand-outs.
const REFUSALS_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// Hand-outs refused for the title's budget and for room in the arena: how
/// many, and the bytes they asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Refused {
    budget: u64,
    budget_bytes: u64,
    room: u64,
    room_bytes: u64,
}

/// Hand-outs refused since the last INFO line about them, so a pool held at
/// its budget shows in the log of every build (the frame line below is DEBUG
/// only) without a line each frame.
struct Refusals {
    /// When the last line was said; `None` before the first.
    said: Option<std::time::Instant>,
    sum: Refused,
}

impl Refusals {
    const fn new() -> Self {
        Self {
            said: None,
            sum: Refused { budget: 0, budget_bytes: 0, room: 0, room_bytes: 0 },
        }
    }

    /// Adds the refusals of one report. Returns the refusals to say now and
    /// the time since the last line (`None` for the first), at most once a
    /// [`REFUSALS_EVERY`]; the sums start again from zero once said.
    fn note(
        &mut self,
        now: std::time::Instant,
        r: Refused,
    ) -> Option<(Refused, Option<std::time::Duration>)> {
        let sum = &mut self.sum;
        // Saturating: a garbage estimate must not panic a debug build.
        sum.budget = sum.budget.saturating_add(r.budget);
        sum.budget_bytes = sum.budget_bytes.saturating_add(r.budget_bytes);
        sum.room = sum.room.saturating_add(r.room);
        sum.room_bytes = sum.room_bytes.saturating_add(r.room_bytes);
        if sum.budget == 0 && sum.room == 0 {
            return None;
        }
        let since = self.said.map(|s| now.saturating_duration_since(s));
        if since.is_some_and(|d| d < REFUSALS_EVERY) {
            return None;
        }
        self.said = Some(now);
        Some((std::mem::take(&mut self.sum), since))
    }

    /// Whether refusals are summed but not said yet.
    fn held(&self) -> bool {
        self.sum != Refused::default()
    }
}

/// Whether a report must take [`REFUSALS`]' lock: it has refusals (or their
/// bytes) to add, or some are held for a later line.
fn must_note(r: Refused, held: bool) -> bool {
    held || r != Refused::default()
}

/// The INFO line of the refusals `r` said `since` the last (`None`: since
/// the start), with the title's pool's use and budget in bytes and where
/// the budget came from ([`budget_from`]).
fn refusals_line(
    r: Refused,
    since: Option<std::time::Duration>,
    used: u64,
    budget: u64,
    from: &str,
) -> String {
    let mb = |b: u64| b as f64 / (1 << 20) as f64;
    let since = since.map_or_else(
        || "since the start".to_owned(),
        |d| format!("in the last {} s", d.as_secs()),
    );
    let refusals = if r.budget == 1 { "refusal" } else { "refusals" };
    format!(
        "streamed memory: {} {refusals} of {:.1} MB in all for the title's budget and {} of {:.1} MB \
         for room in the arena {since} (in use {:.1} MB of a {:.1} MB budget, {from}); while \
         refused, the title may show lower-detail or missing streamed models and textures",
        r.budget,
        mb(r.budget_bytes),
        r.room,
        mb(r.room_bytes),
        mb(used),
        mb(budget),
    )
}

static REFUSALS: Mutex<Refusals> = Mutex::new(Refusals::new());
/// [`Refusals::held`] as of the last report, so a report with nothing
/// refused and nothing held skips the lock.
static REFUSALS_HELD: AtomicBool = AtomicBool::new(false);

/// The title's streamed pool's use and budget, in bytes.
fn title_use() -> (u64, u64) {
    let t = title();
    // SAFETY: the title's counters, eight bytes each in its image; read
    // without its lock, for the log.
    unsafe {
        (
            (t.used as *const u64).read_volatile(),
            (t.budget as *const u64).read_volatile(),
        )
    }
}

/// The allocator's frame line, in every build, beside the line of changes
/// of title memory's mapping (`crate::host`).
pub(crate) fn line(frames: f64) {
    if ARENA[1].load(Relaxed) == 0 {
        return;
    }
    let n: [u64; COUNTS] = std::array::from_fn(|i| FRAME[i].swap(0, Relaxed));
    let c: [f64; COUNTS] = n.map(|n| n as f64 / frames);
    let mb = |b: u64| b as f64 / (1 << 20) as f64;
    let refused = Refused {
        budget: n[REFUSED_BUDGET],
        budget_bytes: n[REFUSED_BUDGET_BYTES],
        room: n[REFUSED_ROOM],
        room_bytes: n[REFUSED_ROOM_BYTES],
    };
    let said = if must_note(refused, REFUSALS_HELD.load(Relaxed)) {
        let mut r = REFUSALS.lock().unwrap_or_else(|e| e.into_inner());
        let said = r.note(std::time::Instant::now(), refused);
        REFUSALS_HELD.store(r.held(), Relaxed);
        said
    } else {
        None
    };
    if let Some((r, since)) = said {
        let (used, budget) = title_use();
        let from = budget_from(BUDGET_FROM.load(Relaxed));
        tracing::info!("{}", refusals_line(r, since, used, budget, from));
    }
    // Not waited for: the thread that gives steps back holds the lock while it waits for the GPU.
    let Ok(g) = STATE.try_lock() else { return };
    #[derive(Clone, Copy)]
    struct HalfDiag {
        committed_pages: u64,
        waste_pages: u64,
        small_pages: u64,
        small_used_slots: u64,
        small_free_slots: u64,
        small_only_steps: usize,
        lt25_steps: usize,
        max_order: usize,
        orders: [u32; MAX_ORDER + 1],
    }
    impl Default for HalfDiag {
        fn default() -> Self {
            Self {
                committed_pages: 0,
                waste_pages: 0,
                small_pages: 0,
                small_used_slots: 0,
                small_free_slots: 0,
                small_only_steps: 0,
                lt25_steps: 0,
                max_order: 0,
                orders: [0; MAX_ORDER + 1],
            }
        }
    }
    let (counted, resting, steps, hd, alloc_name) = g.as_ref().map_or((0, 0, [0usize; 5], [HalfDiag::default(); 2], "buddy"), |s| {
        let mut steps = [0usize; 5];
        let mut hd = [HalfDiag::default(); 2];
        let mut step_has_block = vec![false; s.steps.len()];
        let mut step_has_small = vec![false; s.steps.len()];
        for (&page, b) in &s.blocks {
            let h = usize::from(b.kind == Kind::Gpu);
            let ord = (b.order as usize).min(MAX_ORDER);
            let span = u64::from(s.block_span(*b));
            hd[h].committed_pages += u64::from(b.committed);
            hd[h].waste_pages += span.saturating_sub(u64::from(b.committed));
            hd[h].orders[ord] += 1;
            if ord > hd[h].max_order {
                hd[h].max_order = ord;
            }
            if b.committed > 0 {
                let first_s = (page / STEP_PAGES) as usize;
                let last_s = ((page + b.committed - 1) / STEP_PAGES) as usize;
                for flag in step_has_block.iter_mut().take((last_s + 1).min(s.steps.len())).skip(first_s) {
                    *flag = true;
                }
            }
        }
        for (&page, sm) in &s.small {
            let h = usize::from(sm.gpu);
            let used = u64::from(sm.used.count_ones());
            let occ = u64::from(sm.occupied().count_ones());
            hd[h].small_pages += 1;
            hd[h].small_used_slots += used;
            hd[h].small_free_slots += 16 - occ;
            let st_idx = (page / STEP_PAGES) as usize;
            if let Some(flag) = step_has_small.get_mut(st_idx) {
                *flag = true;
            }
        }
        for (i, step) in s.steps.iter().enumerate() {
            let gpu = usize::from(i as u32 * STEP_PAGES >= s.half);
            if step.committed {
                steps[gpu] += 1;
                if step.live == 0 {
                    steps[2 + gpu] += 1;
                } else {
                    if step_has_small[i] && !step_has_block[i] {
                        hd[gpu].small_only_steps += 1;
                    }
                    if step.live * 4 < STEP_PAGES {
                        hd[gpu].lt25_steps += 1;
                    }
                }
                if gpu == 0 && !crate::metal::memory::step_waits(s.step_range(i).0) {
                    steps[4] += 1;
                }
            }
        }
        (s.counted, s.resting.len(), steps, hd, if s.runs_mode { "runs" } else { "buddy" })
    });
    drop(g);
    let fmt_orders = |orders: &[u32; MAX_ORDER + 1]| -> String {
        let parts: Vec<String> = orders
            .iter()
            .enumerate()
            .filter(|&(_, &c)| c > 0)
            .map(|(o, &c)| format!("o{o}:{c}"))
            .collect();
        if parts.is_empty() { "none".to_string() } else { parts.join(",") }
    };
    let (used, budget) = title_use();
    tracing::info!(
        "streamed memory per frame (the layer's allocator, WINMAC_PAGER_ARENA): handed out {:.1} CPU blocks, {:.1} GPU \
         blocks, {:.1} CPU slot runs, {:.1} GPU slot runs ({:.1} new small pages); given back {:.1} CPU blocks, {:.1} GPU \
         blocks, {:.1} CPU slot runs, {:.1} GPU slot runs ({:.1} small pages emptied, {:.2} trims, {:.2} blocks made \
         small pages); refused {:.2} for the budget, {:.2} maps undone, {:.2} for room in the arena; blocks given back \
         under a read {:.2} (resting now {}, {:.1} asks whether a read writes a block); now in use {:.1} MB by its \
         count, {:.1} MB by the title's (g_mem_stream_pool_used, budget {:.1} MB); the arena's steps of 32 MiB \
         committed now: {} of the CPU's half ({} of them empty, {} resident because GPU work was handed them), {} of the \
         GPU's half ({} empty), {:.0} MB in all; \
         since the last line {} steps committed and {} given back, {:.1} ms in the system's and the bridge's calls; \
         broken invariants since the start {}; \
         {} CPU [comm={}p waste={}p small={}p ({}u/{}f slots) small_only={}s lt25={}s max_o={} {}] \
         GPU [comm={}p waste={}p small={}p ({}u/{}f slots) small_only={}s lt25={}s max_o={} {}]",
        c[BLOCKS_CPU],
        c[BLOCKS_GPU],
        c[SLOTS_CPU],
        c[SLOTS_GPU],
        c[SMALL_PAGES],
        c[FREED_CPU],
        c[FREED_GPU],
        c[FREED_SLOTS_CPU],
        c[FREED_SLOTS_GPU],
        c[SMALL_EMPTIED],
        c[TRIMS],
        c[MADE_SMALL],
        c[REFUSED_BUDGET],
        c[REFUSED_MAPS],
        c[REFUSED_ROOM],
        c[RESTED],
        resting,
        c[IN_FLIGHT_ASKS],
        mb(counted),
        mb(used),
        mb(budget),
        steps[0],
        steps[2],
        steps[4],
        steps[1],
        steps[3],
        mb(COMMITTED.load(Relaxed)),
        n[COMMITS],
        n[DECOMMITS],
        n[SYSTEM_NS] as f64 / 1e6,
        BREACHES.load(Relaxed),
        alloc_name,
        hd[0].committed_pages,
        hd[0].waste_pages,
        hd[0].small_pages,
        hd[0].small_used_slots,
        hd[0].small_free_slots,
        hd[0].small_only_steps,
        hd[0].lt25_steps,
        hd[0].max_order,
        fmt_orders(&hd[0].orders),
        hd[1].committed_pages,
        hd[1].waste_pages,
        hd[1].small_pages,
        hd[1].small_used_slots,
        hd[1].small_free_slots,
        hd[1].small_only_steps,
        hd[1].lt25_steps,
        hd[1].max_order,
        fmt_orders(&hd[1].orders),
    );
    if prewarm_on() {
        let total = PREWARMED_STEPS.load(Relaxed);
        let prev = PREWARMED_REPORTED.swap(total, Relaxed);
        if total != prev {
            tracing::info!(
                "streamed memory prewarm (WINMAC_PAGER_PREWARM): +{} steps pre-committed off-lock ({} total)",
                total.saturating_sub(prev),
                total
            );
        }
    }
}

/// mac: by step's edge, the hand-outs standing now whose committed pages
/// lie across it (blocks of over 32 MiB): with none, nothing the title was
/// handed lies across that edge ([`within_step`]).
static CROSSING: [AtomicU32; EDGES] = [const { AtomicU32::new(0) }; EDGES];
/// The steps' edges there are counts for: an arena of 64 GiB.
const EDGES: usize = 2048;

/// The edges (by the step that begins at each) that `pages` pages from
/// `page` lie across.
fn edges_across(page: u32, pages: u32) -> std::ops::Range<usize> {
    if pages == 0 {
        return 0..0;
    }
    (page / STEP_PAGES + 1) as usize..((page + pages - 1) / STEP_PAGES + 1) as usize
}

/// mac: the window `[lo, hi)` the Metal backend would look for wraps in
/// around the address `at` of a view whose length it does not know
/// (`crate::metal::memory::translate_root_view`), cut to the step `at` lies
/// in: for an address in the arena, at each of the step's two edges that no
/// hand-out lies across. Otherwise as it came. The steps are buffers of their own, wrapped
/// side by side, and a window that ran over two had a third buffer made
/// over both: 64 MiB each, made and released as the wraps changed, which
/// the GPU's driver answered by unwiring and wiring gigabytes (the picture
/// went black or white, and command buffers faulted).
pub(crate) fn within_step(at: usize, lo: usize, hi: usize) -> (usize, usize) {
    let (mut base, size) = (ARENA[0].load(Relaxed), ARENA[1].load(Relaxed));
    // An address in the GPU window is cut the same way, there.
    let b = WINDOW_B.load(Relaxed);
    if b != 0 && at >= b && at - b < size {
        base = b;
    }
    if size == 0 || at < base || at - base >= size {
        return (lo, hi);
    }
    let step = (at - base) / STEP;
    let clean = |edge: usize| CROSSING.get(edge).is_some_and(|c| c.load(Relaxed) == 0);
    let from = base + step * STEP;
    (if clean(step) { lo.max(from) } else { lo }, if clean(step + 1) { hi.min(from + STEP) } else { hi })
}

/// mac (diagnostics): the Metal backend makes a buffer over the run of
/// wraps `[first, first + run)` for a range of `len` bytes at `at` that one
/// wrap does not hold. In the arena that is a range across a step's edge:
/// the first 48 are said, with what the allocator handed out there.
pub(crate) fn span_made(at: usize, len: usize, first: usize, run: usize) {
    static SAID: AtomicUsize = AtomicUsize::new(0);
    if ARENA[1].load(Relaxed) == 0 || run < STEP || SAID.fetch_add(1, Relaxed) >= 48 {
        return;
    }
    if !in_arena(at, 1) {
        tracing::warn!(
            at = format_args!("{at:#x}"),
            len = format_args!("{len:#x}"),
            run = format_args!("{first:#x}+{run:#x}"),
            "streamed memory: a buffer of 32 MiB or more made over a run of wraps outside the arena"
        );
        return;
    }
    // Not waited for: the caller holds the wraps' lock, which a hand-out
    // takes with the allocator's held.
    let Ok(g) = STATE.try_lock() else { return };
    let (held, gpu_half) = g.as_ref().map_or_else(|| (String::new(), false), |s| {
        let Some(page) = s.page_of(at) else { return ("no page".into(), false) };
        let held = if let Some(small) = s.small.get(&page) {
            format!("a small page (GPU {}, slots {:#06x}, resting {:#06x})", small.gpu, small.used, small.resting)
        } else {
            match s.blocks.range(..=page).next_back() {
                Some((&p, b)) if page - p < s.block_span(*b) => format!(
                    "a block of {:?} at {:#x}, {} pages of which {} are its chunk's",
                    b.kind,
                    s.address(p),
                    s.block_span(*b),
                    b.committed
                ),
                _ => "nothing handed out (free, or resting)".into(),
            }
        };
        (held, page >= s.half)
    });
    drop(g);
    tracing::warn!(
        at = format_args!("{at:#x}"),
        len = format_args!("{len:#x}"),
        run = format_args!("{first:#x}+{run:#x}"),
        gpu_half,
        "streamed memory: a range that runs over a step's edge of the arena got a buffer of its own over both steps; \
         at its start lies {held}"
    );
}

/// mac: steps standing idle now ([`State::decommit`]): with none [`reaper`]
/// takes no lock.
static IDLE_STEPS: AtomicUsize = AtomicUsize::new(0);

/// mac: the thread that gives steps back: twice a second, the steps that
/// have stood empty for [`IDLE`] go back to the system. A thread of its own,
/// under no lock of the title's: the unwrap waits for the GPU's work that
/// names the step, and on the presenting thread that wait never ended (the
/// work it waited for is submitted by that thread). The allocator's lock is
/// held meanwhile, so a hand-out waits for it; the frame line does not
/// ([`line`]).
fn reaper() {
    loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        if IDLE_STEPS.load(Relaxed) == 0 {
            continue;
        }
        let Some(before) = std::time::Instant::now().checked_sub(IDLE) else { continue };
        let started = std::time::Instant::now();
        let gone = state().as_mut().map_or(0, |s| s.reap(before));
        if gone != 0 {
            add(SYSTEM_NS, started.elapsed().as_nanos() as u64);
        }
    }
}

static PREWARMED_STEPS: AtomicU64 = AtomicU64::new(0);
static PREWARMED_REPORTED: AtomicU64 = AtomicU64::new(0);
static PREWARM_WAKE: (Mutex<u64>, Condvar) = (Mutex::new(0), Condvar::new());

fn ensure_prewarmer() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        if let Err(e) = std::thread::Builder::new()
            .name("winmac pager prewarm".into())
            .spawn(prewarmer)
        {
            tracing::error!(%e, "streamed memory: no thread to prewarm arena steps; synchronous commit fallback stays");
        }
    });
}

fn kick_prewarm() {
    if !prewarm_on() {
        return;
    }
    ensure_prewarmer();
    let (lock, cv) = &PREWARM_WAKE;
    let mut seq = lock.lock().unwrap_or_else(|e| e.into_inner());
    *seq = seq.wrapping_add(1);
    drop(seq);
    cv.notify_one();
}

/// Pre-commits at most one needed spare step completely outside `STATE` and `g_xmem_pager_lock`.
fn prewarm_one_step() -> bool {
    if !prewarm_on() {
        return false;
    }
    let job = {
        let mut g = state();
        let Some(st) = g.as_mut() else { return false };
        if !st.auto_prewarm {
            return false;
        }
        let hs = st.half_step();
        let mut picked: Option<(usize, bool)> = None;
        for gpu in [true, false] {
            if st.warm_spares_in_half(gpu) >= PREWARM_SPARE_PER_HALF {
                continue;
            }
            let range = if gpu { hs..st.steps.len() } else { 0..hs };
            if let Some(idx) = range.into_iter().find(|&i| !st.steps[i].committed && st.steps[i].inflight.is_none()) {
                picked = Some((idx, gpu));
                break;
            }
        }
        let Some((idx, gpu)) = picked else { return false };
        let latch = Arc::new(InflightCommit::new());
        st.steps[idx].inflight = Some(latch.clone());
        let (at, len) = st.step_range(idx);
        (st.arena_gen, idx, at, len, gpu, st.committer, st.decommitter, latch)
    };
    let (job_gen, idx, at, len, gpu, committer, decommitter, latch) = job;
    let ok = committer(at, len, gpu);
    latch.finish(ok);
    let mut orphan_decommit = false;
    {
        let mut g = state();
        match g.as_mut() {
            Some(st) if st.arena_gen == job_gen => {
                if st.steps.get(idx).and_then(|s| s.inflight.as_ref()).is_some_and(|cur| Arc::ptr_eq(cur, &latch)) {
                    st.steps[idx].inflight = None;
                    if ok {
                        st.steps[idx].committed = true;
                        add(COMMITS, 1);
                        COMMITTED.fetch_add(len as u64, Relaxed);
                        PREWARMED_STEPS.fetch_add(1, Relaxed);
                    }
                }
            }
            _ => {
                orphan_decommit = ok;
            }
        }
    }
    if orphan_decommit {
        let _ = decommitter(at, len);
        return false;
    }
    ok
}

fn prewarmer() {
    let (lock, cv) = &PREWARM_WAKE;
    let mut seen = 0u64;
    loop {
        {
            let mut seq = lock.lock().unwrap_or_else(|e| e.into_inner());
            while *seq == seen {
                seq = cv.wait(seq).unwrap_or_else(|e| e.into_inner());
            }
            seen = *seq;
        }
        while prewarm_one_step() {}
    }
}

/// mac: whether the arena is a reservation the runtime committed whole for
/// Metal buffers' pages to be shown in (`winmac_hle` xmem's direct
/// reservation, as the title's own windows are; [`open`]).
static DIRECT: AtomicBool = AtomicBool::new(false);
/// mac: the title's GPU window where it is a reservation of its own
/// ([`open`]); 0 where the arena is both windows.
static WINDOW_B: AtomicUsize = AtomicUsize::new(0);

/// mac: where the step at `at` is shown in the GPU window, if that is a
/// reservation of its own.
fn in_window_b(at: usize) -> Option<usize> {
    let b = WINDOW_B.load(Relaxed);
    (b != 0).then(|| b + (at - ARENA[0].load(Relaxed)))
}

/// mac: [`in_window_b`] for any address.
pub(crate) fn second_address(at: usize) -> Option<usize> {
    if in_arena(at, 1) { in_window_b(at) } else { None }
}

/// mac: the Metal buffers whose pages the committed steps of the GPU's half
/// show, by the step's address.
static HEAPS: Mutex<BTreeMap<usize, crate::alias::MetalPhysicalHeap>> = Mutex::new(BTreeMap::new());

/// mac: makes the step `[at, at + len)` of the arena memory the title and
/// the GPU can use; false if the host refused (said).
///
/// One of the GPU's half (`gpu`), in a direct reservation: a Metal buffer of
/// the step's size is made, resident for its life, and its pages are shown
/// in the step, as the pool's pages were shown in the title's windows; the
/// GPU reads the buffer, not a wrap of the title's pages. (As first built
/// every step was the title's own committed pages under a wrap. With 1.5
/// GiB of such wraps for the GPU's half, macOS took them out of memory for
/// seconds at a time in every run, 3.3 GiB at once, and the picture was
/// black meanwhile.)
///
/// One of the CPU's half: its pages committed (they are, in a direct
/// reservation) and wrapped, not resident until something hands it to GPU
/// work, which most never are.
fn commit_step(at: usize, len: usize, gpu: bool) -> bool {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, PAGE_READWRITE, VirtualAlloc};
    let started = std::time::Instant::now();
    let direct = DIRECT.load(Relaxed);
    if gpu && direct {
        let Some(heap) = crate::alias::MetalPhysicalHeap::new(len) else {
            tracing::error!(len, "streamed memory: no Metal buffer for a step of the arena; the hand-out is refused");
            return false;
        };
        // SAFETY: the step lies in the arena's reservation, which is ours and committed, and nothing is handed
        // out in it; the buffer lives in `HEAPS` while its pages are shown.
        if !unsafe { heap.alias_view(at, 0, len) } {
            tracing::error!(
                at = format_args!("{at:#x}"),
                "streamed memory: a Metal buffer's pages could not be shown in a step of the arena; the hand-out is \
                 refused"
            );
            return false;
        }
        crate::watch::title_memory_remapped(at, len);
        let (handle, offset, gpu_at) = heap.slice(0);
        crate::metal::memory::wrap_slice(at, len, handle, offset, gpu_at);
        // The same pages in the GPU window, and the write watch told that each is shown twice.
        if let Some(b) = in_window_b(at) {
            // SAFETY: as above, in the second reservation.
            if !unsafe { heap.alias_view(b, 0, len) } {
                tracing::error!(
                    at = format_args!("{b:#x}"),
                    "streamed memory: a Metal buffer's pages could not be shown in the GPU window; the hand-out is refused"
                );
                let _ = crate::metal::memory::unwrap_deferred(at, len);
                // SAFETY: the step shown just above, ours.
                unsafe { crate::alias::metal_detach_view(at, len) };
                return false;
            }
            crate::watch::title_memory_remapped(b, len);
            crate::metal::memory::wrap_slice(b, len, handle, offset, gpu_at);
            let twice: Vec<(usize, Vec<usize>)> = (0..len / PAGE).map(|i| (b + i * PAGE, vec![at + i * PAGE])).collect();
            crate::watch::title_memory_aliased_many(&twice);
        }
        HEAPS.lock().unwrap_or_else(|e| e.into_inner()).insert(at, heap);
        add(SYSTEM_NS, started.elapsed().as_nanos() as u64);
        return true;
    }
    if !direct {
        // SAFETY: inside the arena's reservation, which is ours.
        let done = unsafe { VirtualAlloc(at as *const _, len, MEM_COMMIT, PAGE_READWRITE) };
        if done.is_null() {
            tracing::error!(
                at = format_args!("{at:#x}"),
                len = format_args!("{len:#x}"),
                error = std::io::Error::last_os_error().to_string(),
                "streamed memory: the host refused to commit a step of the arena; the hand-out is refused"
            );
            return false;
        }
    }
    crate::metal::memory::wrap_step(at, len, !gpu);
    add(SYSTEM_NS, started.elapsed().as_nanos() as u64);
    true
}

/// mac: the step `[at, at + len)`, in which nothing is handed out and no
/// storage read writes, goes back to the system. One that shows a Metal
/// buffer's pages: no new GPU work finds it from now, fresh pages take its
/// place in the reservation, and the buffer is released once the GPU's work
/// is past it. One of the title's own pages: its wrap goes (after the GPU's
/// work that names it), then its pages. False if the host refused (said):
/// it stays as it is.
fn decommit_step(at: usize, len: usize) -> bool {
    use windows_sys::Win32::System::Memory::{MEM_DECOMMIT, VirtualFree};
    let heap = HEAPS.lock().unwrap_or_else(|e| e.into_inner()).remove(&at);
    if heap.is_some() {
        let _ = crate::metal::memory::unwrap_deferred(at, len);
        if let Some(b) = in_window_b(at) {
            let _ = crate::metal::memory::unwrap_deferred(b, len);
            crate::watch::title_memory_remapped(b, len);
            // SAFETY: the step's place in the second reservation, ours.
            unsafe { crate::alias::metal_detach_view(b, len) };
        }
    } else {
        crate::metal_memory_unmapping(at, len);
    }
    crate::watch::title_memory_remapped(at, len);
    let done = if DIRECT.load(Relaxed) {
        // SAFETY: a step of the arena's committed reservation that nothing is handed out in.
        unsafe { crate::alias::metal_detach_view(at, len) }
    } else {
        // SAFETY: as above, of the arena's reservation.
        unsafe { VirtualFree(at as *mut _, len, MEM_DECOMMIT) != 0 }
    };
    drop(heap);
    if !done {
        tracing::error!(
            at = format_args!("{at:#x}"),
            len = format_args!("{len:#x}"),
            "streamed memory: the host refused to give a step of the arena back; it stays committed"
        );
    }
    done
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// The allocator's state is the process's: the tests that use it take turns.
    static TURN: Mutex<()> = Mutex::new(());

    /// For tests of other modules: `[base, base + size)` is the arena, and nothing lies across an edge of its steps. Its memory is
    /// the caller's.
    pub(crate) fn arena_at(base: usize, size: usize) -> impl Drop {
        struct Until(#[expect(dead_code)] std::sync::MutexGuard<'static, ()>);
        impl Drop for Until {
            fn drop(&mut self) {
                ARENA[1].store(0, Relaxed);
            }
        }
        let until = Until(TURN.lock().unwrap_or_else(|e| e.into_inner()));
        CROSSING.iter().for_each(|c| c.store(0, Relaxed));
        ARENA[0].store(base, Relaxed);
        ARENA[1].store(size, Relaxed);
        until
    }
    static STEPS_COMMITTED: AtomicUsize = AtomicUsize::new(0);
    static STEPS_GONE: AtomicUsize = AtomicUsize::new(0);

    fn counted_commit(_: usize, _: usize, _: bool) -> bool {
        STEPS_COMMITTED.fetch_add(1, Relaxed);
        true
    }

    fn counted_decommit(_: usize, _: usize) -> bool {
        STEPS_GONE.fetch_add(1, Relaxed);
        true
    }

    /// An arena of 1 GiB at an address nothing is read at, its steps counted
    /// instead of committed, and a title whose counters are ours, with a
    /// budget of `budget` bytes and no lock.
    fn arena(budget: u64) -> (&'static Title, usize) {
        const BASE: usize = 0x70_0000_0000;
        let counters: &'static mut [u64; 3] = Box::leak(Box::new([0, budget, 0]));
        let starved: &'static mut u8 = Box::leak(Box::new(0));
        let at = counters.as_mut_ptr() as usize;
        let title: &'static Title = Box::leak(Box::new(Title {
            lock: 0,
            lock_fn: 0,
            unlock_fn: 0,
            used: at,
            budget: at + 8,
            starved: starved as *mut u8 as usize,
            peak: at + 16,
            categories: 0,
        }));
        let mut st = State::new(BASE, (1 << 30) / PAGE as u32);
        (st.committer, st.decommitter) = (counted_commit, counted_decommit);
        ARENA[0].store(BASE, Relaxed);
        ARENA[1].store(1 << 30, Relaxed);
        *state() = Some(st);
        IDLE_STEPS.store(0, Relaxed);
        CROSSING.iter().for_each(|c| c.store(0, Relaxed));
        STEPS_COMMITTED.store(0, Relaxed);
        STEPS_GONE.store(0, Relaxed);
        (title, BASE)
    }

    /// A resource map of the title's shape: the chunks' sizes, the virtual
    /// ones first.
    fn map(virtuals: &[u64], physicals: &[u64]) -> Vec<u8> {
        let mut m = vec![0u8; 16 + 24 * (virtuals.len() + physicals.len())];
        m[0] = virtuals.len() as u8;
        m[1] = physicals.len() as u8;
        for (i, size) in virtuals.iter().chain(physicals).enumerate() {
            m[16 + 24 * i + 16..16 + 24 * i + 24].copy_from_slice(&size.to_le_bytes());
        }
        m
    }

    fn destination(m: &[u8], i: usize) -> usize {
        u64::from_le_bytes(m[16 + 24 * i + 8..16 + 24 * i + 16].try_into().unwrap()) as usize
    }

    fn used(t: &Title) -> u64 {
        // SAFETY: the test's own counter.
        unsafe { (t.used as *const u64).read() }
    }

    /// mac: the CPU's chunks come from the lower half and the GPU's from the
    /// upper, a step is committed when its first page is handed out, and the
    /// title's count is kept as its pager keeps it.
    #[test]
    fn chunks_come_from_their_halves_and_commit_their_steps() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let (title, base) = arena(64 << 20);
        let half = base + (512 << 20);
        // A virtual block of 100 KiB and a small one; a physical block of 40 MiB and a small one.
        let mut m = map(&[100 << 10, 5000], &[40 << 20, 9000]);
        // SAFETY: a map of the title's shape, ours.
        assert!(unsafe { alloc_map_locked(m.as_mut_ptr(), Locked::of(title)) });
        let at: Vec<usize> = (0..4).map(|i| destination(&m, i)).collect();
        assert!(at[0] >= base && at[0] < half && at[1] >= base && at[1] < half, "the CPU's chunks in the lower half");
        assert!(at[2] >= half && at[3] >= half, "the GPU's chunks in the upper half");
        assert_eq!(at[2], half, "the lowest free block that fits");
        // The 40 MiB block lies across the edge between its two steps: a window there is cut at the step's
        // start and left as it comes at that edge; past the block, at the edge it does not reach.
        assert_eq!(within_step(half + 100, half - (8 << 20), half + (48 << 20)), (half, half + (48 << 20)));
        assert_eq!(within_step(half + STEP + 100, half - (8 << 20), half + (80 << 20)), (half - (8 << 20), half + 2 * STEP));
        assert_eq!(destination(&m, 0), u64::from_le_bytes(m[8..16].try_into().unwrap()) as usize, "the map's base");
        // Blocks by their 64 KiB, a small page each for the two classes.
        assert_eq!(used(title), (128 << 10) + (40 << 20) + 2 * (64 << 10));
        // One step for the CPU's two; for the GPU's the block's two (40 MiB
        // of the 64 MiB block are committed) and the small page's, which
        // lies after the block.
        assert_eq!(STEPS_COMMITTED.load(Relaxed), 4);
        // Given back: the count goes to nothing and every step stands idle.
        // SAFETY: as above.
        unsafe { free_map_locked(m.as_mut_ptr(), Locked::of(title)) };
        assert_eq!(used(title), 0);
        assert_eq!(IDLE_STEPS.load(Relaxed), 4);
        let now = std::time::Instant::now();
        let st_reaped = |before| state().as_mut().unwrap().reap(before);
        assert_eq!(st_reaped(now - Duration::from_secs(3600)), 0, "not before they have stood idle");
        assert_eq!(st_reaped(now + Duration::from_secs(1)), 4);
        assert_eq!((STEPS_GONE.load(Relaxed), IDLE_STEPS.load(Relaxed)), (4, 0));
        assert_eq!(BREACHES.load(Relaxed), 0);
        *state() = None;
        ARENA[1].store(0, Relaxed);
    }

    /// A step handed out of again before it went back stays, a map over the
    /// budget is refused whole, and a block a storage read still writes
    /// rests until the read is done.
    #[test]
    fn a_step_in_use_again_stays_and_a_block_under_a_read_rests() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let (title, base) = arena(8 << 20);
        let half = base + (512 << 20);
        let mut a = map(&[], &[1 << 20]);
        // SAFETY: maps of the title's shape, ours.
        unsafe {
            assert!(alloc_map_locked(a.as_mut_ptr(), Locked::of(title)));
            free_map_locked(a.as_mut_ptr(), Locked::of(title));
        }
        assert_eq!(IDLE_STEPS.load(Relaxed), 1);
        let mut b = map(&[], &[2 << 20]);
        // SAFETY: as above.
        assert!(unsafe { alloc_map_locked(b.as_mut_ptr(), Locked::of(title)) });
        assert_eq!((destination(&b, 0), IDLE_STEPS.load(Relaxed), STEPS_COMMITTED.load(Relaxed)), (half, 0, 1));
        // No hand-out lies across a step's edge: a window around an address in the arena ends with its step.
        assert_eq!(within_step(half + 100, half - (8 << 20), half + (48 << 20)), (half, half + STEP));
        assert_eq!(within_step(base - 1, 0, usize::MAX), (0, usize::MAX), "outside the arena as it came");
        assert_eq!(state().as_mut().unwrap().reap(std::time::Instant::now() + Duration::from_secs(60)), 0);
        // Over the budget: refused, the title told, nothing handed out.
        let mut over = map(&[4 << 20], &[4 << 20]);
        // SAFETY: as above.
        assert!(!unsafe { alloc_map_locked(over.as_mut_ptr(), Locked::of(title)) });
        // SAFETY: the test's own flag.
        assert_eq!(unsafe { (title.starved as *const u8).read() }, 1);
        assert_eq!(used(title), 2 << 20);
        // A read into the block, not finished: given back, it rests.
        read_enqueued(half + 4096, 65536);
        // SAFETY: as above.
        unsafe { free_map_locked(b.as_mut_ptr(), Locked::of(title)) };
        assert_eq!(used(title), 0, "The title's count leaves at the release");
        let mut c = map(&[], &[2 << 20]);
        // SAFETY: as above.
        assert!(unsafe { alloc_map_locked(c.as_mut_ptr(), Locked::of(title)) });
        assert_ne!(destination(&c, 0), half, "not handed out again under the read");
        read_finished(half + 4096, 65536);
        let mut d = map(&[], &[2 << 20]);
        // SAFETY: as above.
        assert!(unsafe { alloc_map_locked(d.as_mut_ptr(), Locked::of(title)) });
        assert_eq!(destination(&d, 0), half, "free again once the read is done");
        assert_eq!(BREACHES.load(Relaxed), 0);
        *state() = None;
        ARENA[1].store(0, Relaxed);
    }

    /// What a fault's report says of an address in the arena, from its hand-out until its step has gone.
    #[test]
    fn a_report_says_what_streamed_memory_is_held_for() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let (title, base) = arena(8 << 20);
        let half = base + (512 << 20);
        let known = |at: usize| known_at(at).unwrap();
        assert_eq!((known_at(base - 1), known_at(base + (1 << 30))), (None, None), "not the arena's");
        assert_eq!(known(half), "streamed memory, not handed out, its step is not committed");
        let mut m = map(&[8 << 10], &[1 << 20]);
        // SAFETY: a map of the title's shape, ours.
        assert!(unsafe { alloc_map_locked(m.as_mut_ptr(), Locked::of(title)) });
        let small = destination(&m, 0);
        assert_eq!((known(small).as_str(), known(small + 0x1fff).as_str()), ("streamed memory, handed out", "streamed memory, handed out"));
        assert_eq!(known(small + 0x2000), "streamed memory, not handed out");
        assert_eq!((known(half + 0xf_ffff).as_str(), known(half + (1 << 20)).as_str()), ("streamed memory, handed out", "streamed memory, not handed out"));
        read_enqueued(half + 4096, 4096);
        assert_eq!(known(half + 4096), "streamed memory, handed out, a loading request for it is on its way");
        // SAFETY: as above.
        unsafe { free_map_locked(m.as_mut_ptr(), Locked::of(title)) };
        assert_eq!(known(half), "streamed memory, given back while it was still loaded");
        read_finished(half + 4096, 4096);
        state().as_mut().unwrap().settle();
        assert_eq!(known(half), "streamed memory, not handed out");
        state().as_mut().unwrap().reap(Instant::now() + Duration::from_secs(1));
        assert!(known(half).starts_with("streamed memory, not handed out, its step is not committed, the step last went back to the system "));
        let before = REFUSED_SO_FAR[0].load(Relaxed);
        let mut over = map(&[], &[9 << 20]);
        // SAFETY: as above.
        assert!(!unsafe { alloc_map_locked(over.as_mut_ptr(), Locked::of(title)) });
        assert_eq!(REFUSED_SO_FAR[0].load(Relaxed), before + 1);
        // While another thread has the allocator, a report does not wait for it.
        let held = state();
        assert_eq!(std::thread::spawn(move || known_at(half)).join().unwrap().unwrap(), "streamed memory (busy right now)");
        drop(held);
        *state() = None;
        ARENA[1].store(0, Relaxed);
    }

    fn refused(budget: u64, budget_bytes: u64, room: u64, room_bytes: u64) -> Refused {
        Refused { budget, budget_bytes, room, room_bytes }
    }

    #[test]
    fn settling_resting_entries_reuses_capacity_while_reads_remain_in_flight() {
        let mut resting = Vec::with_capacity(8);
        resting.extend([(1u32, 0usize, 1u32), (2, 0, 1), (3, 0, 1), (4, 0, 1)]);
        let capacity = resting.capacity();
        let mut released = [0u32; 2];
        let mut released_count = 0;

        settle_resting(
            &mut resting,
            |page, _| page % 2 == 0,
            |page, _, _| {
                released[released_count] = page;
                released_count += 1;
            },
        );

        released.sort_unstable();
        assert_eq!(released, [1, 3]);
        assert_eq!(resting.len(), 2);
        assert!(resting.iter().all(|(page, _, _)| page % 2 == 0));
        assert_eq!(resting.capacity(), capacity);

        for _ in 0..32 {
            settle_resting(
                &mut resting,
                |_, _| true,
                |_, _, _| panic!("in-flight entries must remain"),
            );
            assert_eq!(resting.capacity(), capacity);
        }
    }

    #[test]
    fn refusals_quiet_until_a_hand_out_is_refused() {
        let mut r = Refusals::new();
        let t0 = Instant::now();
        assert_eq!(r.note(t0, Refused::default()), None);
        assert_eq!(r.note(t0 + Duration::from_secs(600), Refused::default()), None);
    }

    #[test]
    fn first_refusal_said_at_once_then_at_most_once_a_period() {
        let mut r = Refusals::new();
        let t0 = Instant::now();
        assert_eq!(
            r.note(t0, refused(3, 3 << 20, 1, 64 << 10)),
            Some((refused(3, 3 << 20, 1, 64 << 10), None))
        );
        // Within the period: counted and summed, not said.
        assert_eq!(
            r.note(t0 + Duration::from_secs(1), refused(5, 5 << 20, 0, 0)),
            None
        );
        assert_eq!(
            r.note(
                t0 + REFUSALS_EVERY - Duration::from_millis(1),
                refused(2, 8 << 10, 4, 4 << 20)
            ),
            None
        );
        // At the period: the sums since the last line, per reason, and the time since it.
        assert_eq!(
            r.note(t0 + REFUSALS_EVERY, Refused::default()),
            Some((refused(7, (5 << 20) + (8 << 10), 4, 4 << 20), Some(REFUSALS_EVERY)))
        );
        // Counts and bytes start again from zero.
        assert_eq!(r.note(t0 + 3 * REFUSALS_EVERY, Refused::default()), None);
        assert_eq!(
            r.note(t0 + 3 * REFUSALS_EVERY, refused(0, 0, 2, 128 << 10)),
            Some((refused(0, 0, 2, 128 << 10), Some(2 * REFUSALS_EVERY)))
        );
    }

    #[test]
    fn refusals_line_says_the_bytes_refused_per_reason() {
        let line = refusals_line(
            refused(12, 48 << 20, 3, 1_258_291),
            Some(REFUSALS_EVERY),
            1998 << 20,
            2000 << 20,
            budget_from(BUDGET_ASKED),
        );
        assert_eq!(
            line,
            "streamed memory: 12 refusals of 48.0 MB in all for the title's budget and 3 of 1.2 MB \
             for room in the arena in the last 60 s (in use 1998.0 MB of a 2000.0 MB budget, \
             asked for at launch); while refused, the title may show lower-detail or \
             missing streamed models and textures"
        );
        let first = refusals_line(
            refused(1, 64 << 10, 0, 0),
            None,
            0,
            0,
            budget_from(BUDGET_TITLES),
        );
        assert!(first.contains(
            "1 refusal of 0.1 MB in all for the title's budget and 0 of 0.0 MB for room in the \
             arena since the start (in use 0.0 MB of a 0.0 MB budget, the title's own)"
        ));
        assert_eq!(budget_from(BUDGET_ASKED), "asked for at launch");
    }

    #[test]
    fn the_lock_is_taken_only_with_refusals_new_or_held() {
        assert!(!must_note(Refused::default(), false));
        assert!(must_note(Refused::default(), true));
        assert!(must_note(refused(0, 0, 1, 0), false));
        // Bytes swapped in the report after their count still go in.
        assert!(must_note(refused(0, 64 << 10, 0, 0), false));
        let mut r = Refusals::new();
        let t0 = Instant::now();
        assert!(!r.held());
        assert!(r.note(t0, refused(1, 1, 0, 0)).is_some());
        assert!(!r.held());
        assert_eq!(r.note(t0, refused(0, 0, 1, 1)), None);
        assert!(r.held());
        assert!(r.note(t0 + REFUSALS_EVERY, Refused::default()).is_some());
        assert!(!r.held());
    }

    #[test]
    fn refusal_sums_saturate() {
        let mut r = Refusals::new();
        let t0 = Instant::now();
        assert!(r.note(t0, refused(1, 1, 0, 0)).is_some());
        assert_eq!(r.note(t0, refused(1, u64::MAX, 0, 0)), None);
        assert_eq!(
            r.note(t0 + REFUSALS_EVERY, Refused::default()),
            Some((refused(1, u64::MAX, 0, 0), Some(REFUSALS_EVERY)))
        );
    }

    #[test]
    fn prewarmer_commits_spares_off_lock_retains_lowest_spares_and_hands_off_inflight_latch() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        struct ResetPrewarm;
        impl Drop for ResetPrewarm {
            fn drop(&mut self) {
                TEST_PAGER_PREWARM.store(0, std::sync::atomic::Ordering::Release);
                *state() = None;
                ARENA[1].store(0, Relaxed);
            }
        }
        let _reset = ResetPrewarm;
        TEST_PAGER_PREWARM.store(2, std::sync::atomic::Ordering::Release);

        let (title, base) = arena(256 << 20);
        let half = base + (512 << 20);
        {
            let mut g = state();
            g.as_mut().unwrap().auto_prewarm = true;
        }

        // Prewarm fills 2 GPU-half steps + 2 CPU-half steps = 4 steps off-lock.
        let mut prewarmed = 0;
        while prewarm_one_step() {
            prewarmed += 1;
        }
        assert_eq!(prewarmed, 4);
        assert_eq!(STEPS_COMMITTED.load(Relaxed), 4);

        // Foreground hand-out in CPU step 0 and GPU step 16 hits already-committed steps (0 new synchronous commits!).
        let mut m1 = map(&[4 << 20], &[4 << 20]);
        assert!(unsafe { alloc_map_locked(m1.as_mut_ptr(), Locked::of(title)) });
        assert_eq!(destination(&m1, 0), base);
        assert_eq!(destination(&m1, 1), half);
        assert_eq!(STEPS_COMMITTED.load(Relaxed), 4, "zero synchronous commits on prewarmed steps");

        // Allocate 2 more GPU steps and free everything so >= 3 GPU steps stand empty;
        // reap() retains the LOWEST 2 GPU steps (16 and 17) warm and reaps excess higher steps!
        let mut m2 = map(&[], &[32 << 20, 32 << 20]);
        assert!(unsafe { alloc_map_locked(m2.as_mut_ptr(), Locked::of(title)) });
        unsafe {
            free_map_locked(m1.as_mut_ptr(), Locked::of(title));
            free_map_locked(m2.as_mut_ptr(), Locked::of(title));
        }
        std::thread::sleep(Duration::from_millis(20));
        while prewarm_one_step() {}
        let future = Instant::now() + Duration::from_secs(60);
        {
            let mut g = state();
            let st = g.as_mut().unwrap();
            let hs = st.half_step();
            let gpu_committed_before = st.steps[hs..].iter().filter(|s| s.committed).count();
            assert!(gpu_committed_before >= 3);
            let reaped = st.reap(future);
            assert_eq!(reaped, gpu_committed_before - PREWARM_SPARE_PER_HALF);
            assert!(st.steps[hs].committed && st.steps[hs + 1].committed, "lowest 2 GPU steps retained warm");
            assert!(!st.steps[hs + 2].committed, "excess higher GPU step reaped");
        }
        assert_eq!(IDLE_STEPS.load(Relaxed), 0, "retained warm spares clear IDLE_STEPS so reaper sleeps lock-free");

        // Frontier collision test: simulate an in-flight background commit on GPU step `hs + 2` and verify
        // foreground `State::commit` waits safely on the leaf latch without double-committing.
        let latch = Arc::new(InflightCommit::new());
        let hs = {
            let mut g = state();
            let st = g.as_mut().unwrap();
            let hs = st.half_step();
            st.steps[hs + 2].inflight = Some(latch.clone());
            hs
        };
        let signaler = latch.clone();
        let bg = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            signaler.finish(true);
        });
        let before_commits = STEPS_COMMITTED.load(Relaxed);
        {
            let mut g = state();
            let st = g.as_mut().unwrap();
            assert!(st.commit((hs as u32 + 2) * STEP_PAGES, 1));
            assert!(st.steps[hs + 2].committed);
            assert!(st.steps[hs + 2].inflight.is_none());
        }
        bg.join().unwrap();
        assert_eq!(STEPS_COMMITTED.load(Relaxed), before_commits, "foreground claimed latch without double-committing");
        assert_eq!(BREACHES.load(Relaxed), 0);
    }

    #[test]
    fn page_runs_splits_coalesces_and_respects_step_boundaries() {
        let total = 4 * STEP_PAGES;
        let mut r = PageRuns::new(total);

        // First 300 pages inside step 0 [0..300).
        let a = r.take(300).expect("a");
        assert_eq!(a, 0);
        // Second 300 pages would cross step 0 edge (300+300 > 512), so it jumps to step 1 edge (512).
        let b = r.take(300).expect("b");
        assert_eq!(b, STEP_PAGES);
        // Smaller 200-page block packs into remaining [300..500) inside step 0.
        let c = r.take(200).expect("c");
        assert_eq!(c, 300);
        // Request larger than STEP_PAGES (600 pages) starts on a step edge and reserves whole steps (1024 pages).
        let d = r.take(600).expect("d");
        assert_eq!(d, 2 * STEP_PAGES);
        assert_eq!(d % STEP_PAGES, 0);
        // Remaining tail [812..1024) of step 1 stays usable for small/<=32 MiB blocks, never touched by `d`.
        let e = r.take(100).expect("e");
        assert_eq!(e, STEP_PAGES + 300);

        // Out-of-order returns coalesce cleanly back to a single full interval.
        r.give(b, 300);
        r.give(a, 300);
        r.give(d, 600);
        r.give(e, 100);
        r.give(c, 200);
        assert_eq!(r.free, BTreeMap::from([(0, total)]));
    }

    #[test]
    fn page_runs_fuzz_matches_bitmap_and_step_invariants() {
        let total = 16 * STEP_PAGES;
        let mut r = PageRuns::new(total);
        let mut bitmap = vec![false; total as usize];
        let mut live: Vec<(u32, u32)> = Vec::new();
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..2500 {
            let do_alloc = live.is_empty() || (next() % 100 < 55 && live.len() < 120);
            if do_alloc {
                let kind = next() % 10;
                let pages = match kind {
                    0..=3 => 1,                                 // small pages (64 KiB)
                    4..=7 => (next() % STEP_PAGES as u64) as u32 + 1, // <= 32 MiB
                    _ => STEP_PAGES + (next() % (2 * STEP_PAGES) as u64) as u32 + 1, // > 32 MiB
                };
                let need = runs_alloc_pages(pages);
                if let Some(start) = r.take(pages) {
                    assert!(start + need <= total, "out of bounds start={start} need={need}");
                    if pages <= STEP_PAGES {
                        assert_eq!(
                            start / STEP_PAGES,
                            (start + need - 1) / STEP_PAGES,
                            "block <= 32 MiB crossed step edge: start={start} need={need}"
                        );
                    } else {
                        assert_eq!(start % STEP_PAGES, 0, "block > 32 MiB must start on step edge: start={start}");
                        assert_eq!(need % STEP_PAGES, 0, "block > 32 MiB must reserve whole steps: need={need}");
                    }
                    for p in start..(start + need) {
                        assert!(!bitmap[p as usize], "double allocation at page {p}");
                        bitmap[p as usize] = true;
                    }
                    live.push((start, pages));
                }
            } else {
                let idx = (next() as usize) % live.len();
                let (start, pages) = live.swap_remove(idx);
                let need = runs_alloc_pages(pages);
                for p in start..(start + need) {
                    assert!(bitmap[p as usize], "double free at page {p}");
                    bitmap[p as usize] = false;
                }
                r.give(start, pages);
            }
        }
        for (start, pages) in live.drain(..) {
            let need = runs_alloc_pages(pages);
            for p in start..(start + need) {
                assert!(bitmap[p as usize]);
                bitmap[p as usize] = false;
            }
            r.give(start, pages);
        }
        assert!(bitmap.iter().all(|&b| !b));
        assert_eq!(r.free, BTreeMap::from([(0, total)]), "all pages must coalesce back to one free run");
    }

    /// `WINMAC_PAGER_GPU_GROUPS`: random blocks handed out by class lie where nothing else does, inside one step, and
    /// come back to one free run; a small block goes into a step of large ones, or the other way, only when no step of
    /// its own class has room and none is empty.
    #[test]
    fn runs_in_groups_lie_apart_and_come_back_whole() {
        const STEPS: u32 = 24;
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move |n: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 20) as u32 % n
        };
        // Each block: when it comes, its pages, when it goes. Small ones live long, large ones shortly, as a stream has them.
        let blocks: Vec<(u32, u32, u32)> = (0..12_000)
            .map(|t| {
                let pages = match next(10) {
                    0..=5 => 1 + next(4),
                    6..=8 => 5 + next(60),
                    _ => 64 + next(200),
                };
                (t, pages, t + 1 + if pages <= 4 { next(1600) } else { next(260) })
            })
            .collect();
        let mut used = [0u64; 2];
        for (kind, small) in [0u32, 4].into_iter().enumerate() {
            let mut runs = PageRuns::new(STEPS * STEP_PAGES);
            let mut steps = vec![Step::default(); STEPS as usize];
            let mut taken = vec![false; (STEPS * STEP_PAGES) as usize];
            let mut live: Vec<(u32, u32, u32)> = Vec::new();
            let mut refused = 0;
            for &(now, pages, gone) in &blocks {
                live.retain(|&(at, n, until)| {
                    if until > now {
                        return true;
                    }
                    runs.give(at, n);
                    steps[(at / STEP_PAGES) as usize].live -= n;
                    taken[at as usize..(at + n) as usize].iter_mut().for_each(|p| assert!(std::mem::take(p)));
                    false
                });
                // What the rule may choose from, asked of the pages themselves.
                let fits = |step: u32| {
                    let of = &taken[(step * STEP_PAGES) as usize..((step + 1) * STEP_PAGES) as usize];
                    of.chunk_by(|a, b| a == b).any(|run| !run[0] && run.len() >= pages as usize)
                };
                let own = |s: u32| steps[s as usize].live != 0 && steps[s as usize].small == (pages <= small) && fits(s);
                let best = (0..STEPS).find(|&s| own(s)).or_else(|| (0..STEPS).find(|&s| steps[s as usize].live == 0));
                let at = if small == 0 { runs.take(pages) } else { runs.take_grouped(pages, small, &steps) };
                let Some(at) = at else {
                    assert!(!(0..STEPS).any(fits), "refused with room");
                    refused += 1;
                    continue;
                };
                let step = at / STEP_PAGES;
                assert_eq!(step, (at + pages - 1) / STEP_PAGES, "across a step's edge");
                taken[at as usize..(at + pages) as usize].iter_mut().for_each(|p| assert!(!std::mem::replace(p, true)));
                if small != 0 && let Some(best) = best {
                    assert_eq!(step, best, "{pages} pages");
                }
                let s = &mut steps[step as usize];
                if s.live == 0 {
                    s.small = pages <= small;
                }
                s.live += pages;
                live.push((at, pages, gone));
                used[kind] += steps.iter().filter(|s| s.live != 0).count() as u64;
            }
            assert!(refused < 100, "{refused} refused");
            for (at, n, _) in live {
                runs.give(at, n);
            }
            assert_eq!(runs.free, BTreeMap::from([(0, STEPS * STEP_PAGES)]), "all pages come back to one run");
        }
        let mean = used.map(|u| u as f64 / blocks.len() as f64);
        println!("steps in use on the average: {:.2} as they come, {:.2} by class", mean[0], mean[1]);
    }

    /// What the classes are for: when the large blocks of a peak have gone, the small ones that stay hold one step and
    /// not most steps of the peak; and the steps left empty go back one by one.
    #[test]
    fn runs_in_groups_let_a_peaks_steps_go() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        struct ResetRuns;
        impl Drop for ResetRuns {
            fn drop(&mut self) {
                TEST_PAGER_RUNS.store(0, std::sync::atomic::Ordering::Release);
                *state() = None;
                ARENA[1].store(0, Relaxed);
            }
        }
        let _reset = ResetRuns;
        TEST_PAGER_RUNS.store(2, std::sync::atomic::Ordering::Release);
        for (groups, peak, after) in [(0u32, 14, 12), (4, 15, 1)] {
            let _ = arena(256 << 20);
            let mut g = state();
            let st = g.as_mut().unwrap();
            st.groups = groups;
            let large = 100 * PAGE as u64;
            let mut gone = Vec::new();
            for _ in 0..70 {
                st.block(2 * PAGE as u64, Kind::Gpu).unwrap();
                gone.push(st.block(large, Kind::Gpu).unwrap());
            }
            let held = |st: &State| st.steps[st.half_step()..].iter().filter(|s| s.live != 0).count();
            assert_eq!(held(st), peak, "groups {groups}");
            for at in gone {
                assert!(st.unblock(at, large, Kind::Gpu, "test").is_some());
            }
            assert_eq!(held(st), after, "groups {groups}");
            // The steps left empty go back one by one with classes, all at once without.
            let later = Instant::now() + Duration::from_secs(60);
            let went: Vec<usize> = (0..20).map(|_| st.reap(later)).take_while(|&n| n != 0).collect();
            assert_eq!(went, if groups == 0 { vec![peak - after] } else { vec![1; peak - after] }, "groups {groups}");
            assert_eq!(st.steps[st.half_step()..].iter().filter(|s| s.committed).count(), after, "groups {groups}");
            drop(g);
        }
        assert_eq!(BREACHES.load(Relaxed), 0);
    }

    /// The same through the allocator itself: the classes hold in the GPU's half only, a step that stood empty takes
    /// the class of the next block, and without the switch a block goes where it always went.
    #[test]
    fn runs_in_groups_only_in_the_gpus_half() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        struct ResetRuns;
        impl Drop for ResetRuns {
            fn drop(&mut self) {
                TEST_PAGER_RUNS.store(0, std::sync::atomic::Ordering::Release);
                *state() = None;
                ARENA[1].store(0, Relaxed);
            }
        }
        let _reset = ResetRuns;
        TEST_PAGER_RUNS.store(2, std::sync::atomic::Ordering::Release);
        for groups in [0u32, 4] {
            let (_, base) = arena(256 << 20);
            let mut g = state();
            let st = g.as_mut().unwrap();
            st.groups = groups;
            let half = base + st.half as usize * PAGE;
            let page = PAGE as u64;
            let mut block = |pages: u64, kind: Kind| st.block(pages * page, kind).unwrap();
            // The CPU's half: one after the other, with and without.
            assert_eq!((block(1, Kind::Cpu), block(100, Kind::Cpu)), (base, base + PAGE));
            let (small, large) = (block(1, Kind::Gpu), block(100, Kind::Gpu));
            assert_eq!(small, half);
            assert_eq!(large, if groups == 0 { half + PAGE } else { half + STEP });
            let (small2, large2) = (block(4, Kind::Gpu), block(5, Kind::Gpu));
            assert_eq!(small2, if groups == 0 { half + 101 * PAGE } else { half + PAGE });
            assert_eq!(large2, if groups == 0 { half + 105 * PAGE } else { half + STEP + 100 * PAGE });
            // A block of more than a step takes whole steps, after the ones in use.
            let whole = block(600, Kind::Gpu);
            assert_eq!(whole, half + if groups == 0 { STEP } else { 2 * STEP });
            // The first step empties: the next block, a large one, may have it, or finds room with its like.
            let _ = st.unblock(small, page, Kind::Gpu, "test");
            let _ = st.unblock(small2, 4 * page, Kind::Gpu, "test");
            let next = st.block(500 * page, Kind::Gpu).unwrap();
            assert_eq!(next, if groups == 0 { half + 3 * STEP } else { half });
            assert!(!st.steps[st.half_step()].small);
            drop(g);
            assert_eq!(BREACHES.load(Relaxed), 0);
        }
    }

    #[test]
    fn runs_allocator_zero_waste_and_neighbor_safe_unblock_and_written() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        struct ResetRuns;
        impl Drop for ResetRuns {
            fn drop(&mut self) {
                TEST_PAGER_RUNS.store(0, std::sync::atomic::Ordering::Release);
                READS.lock().unwrap_or_else(|e| e.into_inner()).clear();
                READS_NOW.store(0, Relaxed);
                *state() = None;
                ARENA[1].store(0, Relaxed);
            }
        }
        let _reset = ResetRuns;
        TEST_PAGER_RUNS.store(2, std::sync::atomic::Ordering::Release);

        let (title, _base) = arena(256 << 20);
        let a_bytes = (16 << 20) + (PAGE as u64); // 257 pages (Buddy would round to 512!)
        let b_bytes = 4 << 20; // 64 pages
        let mut ma = map(&[], &[a_bytes]);
        let mut mb = map(&[], &[b_bytes]);
        assert!(unsafe { alloc_map_locked(ma.as_mut_ptr(), Locked::of(title)) });
        assert!(unsafe { alloc_map_locked(mb.as_mut_ptr(), Locked::of(title)) });
        let addr_a = destination(&ma, 0);
        let addr_b = destination(&mb, 0);

        // Block B packs directly at `addr_a + 257 * PAGE` (zero Buddy waste!).
        assert_eq!(addr_b, addr_a + 257 * PAGE);
        {
            let g = state();
            let st = g.as_ref().unwrap();
            assert!(st.runs_mode);
            let mut waste = 0u64;
            for b in st.blocks.values() {
                waste += u64::from(st.block_span(*b)).saturating_sub(u64::from(b.committed));
            }
            assert_eq!(waste, 0, "WINMAC_PAGER_RUNS=1 must have 0 Buddy waste");
        }

        // An in-flight read covering ONLY Block B (inside Block A's former 2^order Buddy tail!)
        // must NOT cause `written()` on Block A to return true.
        read_enqueued(addr_b, b_bytes as usize);
        {
            let g = state();
            let st = g.as_ref().unwrap();
            let pa = st.page_of(addr_a).unwrap();
            let pb = st.page_of(addr_b).unwrap();
            assert!(!st.written(pa, st.blocks[&pa].committed), "neighbor B read must not pin A");
            assert!(st.written(pb, st.blocks[&pb].committed), "B read must pin B");
        }
        // Freeing A must release A immediately without resting and leave B intact!
        unsafe { free_map_locked(ma.as_mut_ptr(), Locked::of(title)) };
        {
            let g = state();
            let st = g.as_ref().unwrap();
            assert!(st.resting.is_empty(), "A must not rest for neighbor B's read");
            let pb = st.page_of(addr_b).unwrap();
            assert!(st.blocks.contains_key(&pb), "neighbor B must stay live");
            assert_eq!(st.blocks[&pb].committed, 64);
        }
        read_finished(addr_b, b_bytes as usize);

        // Now test resting & settling on B itself.
        read_enqueued(addr_b, b_bytes as usize);
        unsafe { free_map_locked(mb.as_mut_ptr(), Locked::of(title)) };
        assert_eq!(state().as_ref().unwrap().resting.len(), 1);
        read_finished(addr_b, b_bytes as usize);
        state().as_mut().unwrap().settle();
        assert!(state().as_ref().unwrap().resting.is_empty());
        assert_eq!(BREACHES.load(Relaxed), 0);
    }

    #[test]
    fn runs_allocator_supports_small_pages_and_trim() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        struct ResetRuns;
        impl Drop for ResetRuns {
            fn drop(&mut self) {
                TEST_PAGER_RUNS.store(0, std::sync::atomic::Ordering::Release);
                *state() = None;
                ARENA[1].store(0, Relaxed);
            }
        }
        let _reset = ResetRuns;
        TEST_PAGER_RUNS.store(2, std::sync::atomic::Ordering::Release);

        let (title, _base) = arena(256 << 20);
        let t = Locked::of(title);
        // Allocate small slots and a 1-page block, then trim the 1-page block into a small page.
        let s1 = state().as_mut().unwrap().slots(&t, 4, true).expect("small slots");
        let blk = state().as_mut().unwrap().block(PAGE as u64, Kind::Cpu).expect("1-page block");
        trim(state().as_mut().unwrap(), &t, blk, PAGE as u64, 5);
        let pg = state().as_ref().unwrap().page_of(blk).unwrap();
        assert!(state().as_ref().unwrap().small.contains_key(&pg));
        state().as_mut().unwrap().unslot(&t, s1, 4, "test");
        state().as_mut().unwrap().unslot(&t, blk, 5, "test");
        assert!(state().as_ref().unwrap().small.is_empty());
        assert_eq!(BREACHES.load(Relaxed), 0);
    }

    #[test]
    fn vodka_4232_small_slots_rest_while_in_flight_under_runs_mode() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                TEST_PAGER_RUNS.store(0, std::sync::atomic::Ordering::Release);
                READS.lock().unwrap_or_else(|e| e.into_inner()).clear();
                READS_NOW.store(0, Relaxed);
                *state() = None;
                ARENA[1].store(0, Relaxed);
            }
        }
        let _reset = Reset;
        TEST_PAGER_RUNS.store(2, std::sync::atomic::Ordering::Release);

        let (title, _base) = arena(256 << 20);
        let t = Locked::of(title);
        // Allocate two adjacent 4-slot runs on the SAME 64 KiB small page.
        let a = state().as_mut().unwrap().slots(&t, 4, true).expect("slot a");
        let b = state().as_mut().unwrap().slots(&t, 4, true).expect("slot b");
        assert_eq!(b, a + 4 * SLOT, "a and b share one small page");
        let pg = state().as_ref().unwrap().page_of(a).unwrap();

        // Mark slot 1..3 inside `a` as having an in-flight storage read.
        read_enqueued(a + SLOT, 2 * SLOT);
        // Free `a` while `b` is still live -> slots 1..3 MUST enter `resting` and NOT be reused!
        state().as_mut().unwrap().unslot(&t, a, 4, "test");
        {
            let g = state();
            let sm = g.as_ref().unwrap().small[&pg];
            assert_eq!(sm.used, 0x00F0, "only b remains used");
            assert_eq!(sm.resting, 0x0006, "only overlapping in-flight slots 1..3 rest");
            assert_eq!(g.as_ref().unwrap().resting_small, vec![pg]);
        }
        // Requesting 4 slots must NOT collide with resting slots 1..3 (must land at slot 8..12!).
        let c = state().as_mut().unwrap().slots(&t, 4, true).expect("slot c");
        assert_eq!(c, a + 8 * SLOT, "must skip resting slots 1..3 and allocate at slot 8");

        // Emptying all live slots (`b` + `c`) while slots 1..3 still rest must move the whole
        // 64 KiB page to `resting` and keep its 32 MiB step's `live >= 1`!
        state().as_mut().unwrap().unslot(&t, b, 4, "test");
        state().as_mut().unwrap().unslot(&t, c, 4, "test");
        {
            let g = state();
            let st = g.as_ref().unwrap();
            assert!(!st.small.contains_key(&pg));
            assert!(st.resting_small.is_empty());
            assert_eq!(st.resting.len(), 1, "whole page rests behind in-flight read");
            assert!(st.steps[(pg / STEP_PAGES) as usize].live >= 1, "step stays pinned while resting");
        }

        // Finish read and settle -> whole page returns cleanly and step live drops to 0.
        read_finished(a + SLOT, 2 * SLOT);
        state().as_mut().unwrap().settle();
        {
            let g = state();
            let st = g.as_ref().unwrap();
            assert!(st.resting.is_empty());
            assert_eq!(st.steps[(pg / STEP_PAGES) as usize].live, 0);
        }

        // Also test slot-level settle on a STILL-SHARED small page.
        let x = state().as_mut().unwrap().slots(&t, 4, false).expect("x");
        let y = state().as_mut().unwrap().slots(&t, 12, false).expect("y");
        let pg2 = state().as_ref().unwrap().page_of(x).unwrap();
        read_enqueued(x, 4 * SLOT);
        state().as_mut().unwrap().unslot(&t, x, 4, "test");
        assert_eq!(state().as_ref().unwrap().small[&pg2].resting, 0x000F);
        read_finished(x, 4 * SLOT);
        // Next `slots(4)` automatically calls `settle_small()` and reuses `x` without opening a new page!
        let z = state().as_mut().unwrap().slots(&t, 4, false).expect("z");
        assert_eq!(z, x, "settled resting slots must become allocatable again on same page");
        state().as_mut().unwrap().unslot(&t, z, 4, "test");
        state().as_mut().unwrap().unslot(&t, y, 12, "test");
        assert_eq!(BREACHES.load(Relaxed), 0);
    }
}
