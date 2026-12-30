//! mac: the title's own descriptor stores report the slots they write
//! (`WINMAC_HEAP_REPORTS`, off by default).
//!
//! What the title does (the measured title; `winmac-loader`'s
//! `descriptor_sites` has the code): its placed shader-visible view heap is
//! the memory of its frame allocator, and the descriptor tables of draws
//! and dispatches are filled there one 32-byte record at a time by six
//! stores in two functions; other records arrive through the runtime's
//! `memcpy` and `memmove`. Views made by calls (`Create*View`,
//! `CopyDescriptors*`) are made on the host where they are written
//! (`super::mirror`) and need no report.
//!
//! What this line does without the switch: the heap's memory is guarded,
//! a write to a guarded 64 KiB page faults once and marks the page, and
//! before each submission (about twenty a frame) `sync_heaps` takes the
//! marked pages, which guards them again, and looks at every slot on them.
//! The look is cheap here; the cost is the guarding (a protection call a
//! page taken) and the write fault each taken page costs the next title
//! thread that writes it, on Wine and Rosetta far dearer than on Windows.
//!
//! With the switch the loader patches the six stores (byte-checked) to
//! jump to code that does the store and then sets a byte for the slot and
//! one for its 128 slots in maps of ours ([`Marks`]): about twenty plain
//! instructions more a record, no call, no lock and nothing that can
//! fault (the maps are committed and written when made). The title's
//! `memcpy` and `memmove` imports go through [`import`], which after the
//! copy marks each slot of the heap whose first word now is a view
//! record's.
//!
//! Two forms:
//!
//! - `WINMAC_HEAP_REPORTS=check`: nothing changes in what the sync does
//!   (the watch is asked, every slot of the written pages looked at, as
//!   before). For each slot the look finds changed, the marks say whether
//!   a store or a copy told of it. The frame line "heap reports" gives
//!   the counts: a view record that nothing told of is a writer the
//!   patches miss, logged with the place in the title's code that last
//!   faulted on its 64 KiB block. A run with this form says whether the
//!   next one is safe on this build.
//! - `WINMAC_HEAP_REPORTS=1`: the sync takes the told slots ([`take`]) in
//!   place of the written pages and looks at those alone. The watch is the
//!   fallback: every [`every`] frames (8; `WINMAC_HEAP_REPORTS_EVERY`) the
//!   sync before a submission asks it and looks at the written pages
//!   whole, as before, and what it finds that nothing told of is made
//!   then, counted and logged. Only with all six stores patched; else the
//!   sync stays as it was and the line says so.
//!
//! What `=1` changes besides the cost. A slot whose view record the title
//! overwrites with other data (its allocator's memory is reused) is not
//! told of: the host slot keeps its old view, and what it holds, until
//! the next fallback look makes it null (before: at the next sync). No
//! shader reads such a slot as a descriptor (the title wrote none there),
//! and what the slot holds stays alive as for any slot. A view record
//! written by a writer the patches miss shows up to [`every`] frames late:
//! that is what the `check` form is for.
//!
//! Plain std but for the import wrappers, so that the tests run on any
//! host.

#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::atomic::{
    AtomicPtr, AtomicU8, AtomicU64, AtomicUsize,
    Ordering::{AcqRel, Acquire, Relaxed, Release},
};
use std::sync::{Mutex, OnceLock, RwLock};

use super::VIEW_TAG;

#[cfg(any(target_arch = "x86_64", target_arch = "arm64ec"))]
mod beside;

/// The switch's forms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    /// The reports are compared with what the look at written pages finds.
    Check,
    /// The reports are what the sync looks at.
    Use,
}

/// `WINMAC_HEAP_REPORTS`, read once. Defaults on under `WINMAC_GPU=metal`
/// unless explicitly set (e.g. `WINMAC_HEAP_REPORTS=0`).
pub fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let var = std::env::var("WINMAC_HEAP_REPORTS").ok();
        #[cfg(windows)]
        if var.is_none() && crate::metal::on() {
            return Mode::Use;
        }
        mode_of(var.as_deref())
    })
}

/// The switch's rule: unset, empty or `0` off; `check`; anything else on.
fn mode_of(value: Option<&str>) -> Mode {
    match value {
        None | Some("" | "0") => Mode::Off,
        Some("check") => Mode::Check,
        Some(_) => Mode::Use,
    }
}

/// Whether the switch is on in either form (for the launcher).
pub fn wanted() -> bool {
    mode() != Mode::Off
}

/// Frames between the fallback's askings of the write watch
/// (`WINMAC_HEAP_REPORTS_EVERY=<frames>`, 8 if not given, 30 on Metal, 1 at least).
fn every() -> u64 {
    static N: OnceLock<u64> = OnceLock::new();
    *N.get_or_init(|| {
        let var = std::env::var("WINMAC_HEAP_REPORTS_EVERY").ok();
        #[cfg(windows)]
        if var.is_none() && crate::metal::on() {
            return 30;
        }
        every_of(var.as_deref())
    })
}

fn every_of(value: Option<&str>) -> u64 {
    value.and_then(|v| v.trim().parse().ok()).unwrap_or(8u64).max(1)
}

/// Whether the title's `memcpy` and `memmove` report too
/// (`WINMAC_HEAP_REPORTS_COPIES=0`: not, to see in the `check` form what
/// they are needed for).
fn copies() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("WINMAC_HEAP_REPORTS_COPIES").as_deref() != Ok("0"))
}

/// What the patched stores read (`winmac_loader::descriptor_sites`,
/// [`MARKS_LEN`] bytes): the heap's first byte, its length in bytes (0:
/// none, nothing is marked), the map of slots (a byte each), the map of
/// chunks (a byte for [`CHUNK`] slots).
#[repr(C)]
pub struct Marks {
    start: AtomicU64,
    len: AtomicU64,
    slots: AtomicPtr<AtomicU8>,
    chunks: AtomicPtr<AtomicU8>,
}

/// The size of [`Marks`], as the loader's code assumes it.
pub const MARKS_LEN: usize = 32;
const _: () = assert!(size_of::<Marks>() == MARKS_LEN);

static MARKS: Marks = Marks {
    start: AtomicU64::new(0),
    len: AtomicU64::new(0),
    slots: AtomicPtr::new(std::ptr::null_mut()),
    chunks: AtomicPtr::new(std::ptr::null_mut()),
};

/// Slots a byte of the map of chunks stands for (4 KiB of records).
const CHUNK: usize = 128;

/// What a slot's byte says: a patched store of the title's wrote it, or
/// one of its copies did.
pub const STORE: u8 = 1;
const COPY: u8 = 2;
/// Set in a slot's byte, and the byte of its chunk then, while a list that closes makes the slot ([`early`]): the next
/// store clears it.
pub(super) const MAKING: u8 = 4;

/// Where the stores' cells are, for `descriptor_sites::apply`.
pub fn marks_address() -> usize {
    std::ptr::from_ref(&MARKS) as usize
}

/// The title's image (base, size), how many of its stores were patched and
/// how many there are.
static IMAGE: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];

/// Told by the launcher: `patched` of the title's `sites` record stores in
/// the image at `base` (`size` bytes) mark their slots.
pub fn hooked(base: usize, size: usize, patched: usize, sites: usize) {
    for (cell, value) in IMAGE.iter().zip([base, size, patched, sites]) {
        cell.store(value, Relaxed);
    }
}

/// Whether every store of the title's was patched: only then do the
/// reports stand for the written pages.
fn all_patched() -> bool {
    let [patched, sites] = [2, 3].map(|i| IMAGE[i].load(Relaxed));
    sites > 0 && patched == sites
}

/// The heap whose slots are marked: its maps, and the places in the
/// title's code that last faulted on each of its 64 KiB blocks.
struct Adopted {
    start: u64,
    count: usize,
    slots: &'static [AtomicU8],
    chunks: &'static [AtomicU8],
    writers: &'static [AtomicUsize],
    /// What the sync does with it.
    told: Told,
}

static ADOPTED: RwLock<Option<Adopted>> = RwLock::new(None);

/// The first byte of the marked heap and its slots while its told slots stand for the written pages ([`Told::Use`]), else
/// 0.
static USED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn set_used(start: u64, count: usize) {
    USED[1].store(count as u64, Relaxed);
    USED[0].store(start, Release);
}

/// Whether every slot the title writes of the heap of `count` slots at `start` is told of. No lock: asked at every table
/// of a draw.
#[inline]
pub(crate) fn uses(start: u64, count: u32) -> bool {
    start != 0 && USED[0].load(Relaxed) == start && USED[1].load(Relaxed) == u64::from(count)
}

/// The heap of `count` slots at `start` counts as one whose slots are told of ([`uses`]): for `super::metal::slotprobe`.
#[cfg(feature = "slotprobe")]
pub(crate) fn pretend(start: u64, count: u32) {
    set_used(start, count as usize);
}

/// The heap of `count` slots at `start` is the marked one, for `super::metal::slotprobe`, which tells of its slots itself.
#[cfg(feature = "slotprobe")]
pub(crate) fn adopt_for_probe(start: u64, count: u32) -> bool {
    adopt_as(start, count, Mode::Use, true)
}

/// Slot `index` of the marked heap is told of as a patched store of the title's does.
#[cfg(feature = "slotprobe")]
#[inline]
pub(crate) fn tell(index: u32) {
    mark_slot(index as usize, STORE);
}

/// Whether slot `index` of the marked heap at `start` is told of and not taken yet: its mark and its chunk's, without which
/// no submission looks at it ([`take`]).
pub(crate) fn marked(start: u64, index: u32) -> bool {
    let adopted = ADOPTED.read().unwrap_or_else(|e| e.into_inner());
    let index = index as usize;
    adopted.as_ref().filter(|a| a.start == start && index < a.count).is_some_and(|a| a.slots[index].load(Acquire) != 0 && a.chunks[index / CHUNK].load(Acquire) != 0)
}

/// Maps of heaps that went, by slot count: never freed (a store of the
/// title's may be marking while its heap goes), used again by a heap of
/// the same size.
type Maps = (&'static [AtomicU8], &'static [AtomicU8], &'static [AtomicUsize]);
static SPARE: Mutex<Vec<Maps>> = Mutex::new(Vec::new());

/// What a heap sync does with a heap's reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Told {
    /// Nothing: not the marked heap, or the switch is off.
    No,
    /// Compares them with what it finds on the written pages.
    Check,
    /// Looks at the told slots in place of the written pages.
    Use,
}

/// A placed shader-visible view heap of `count` records at `start` is
/// made: with the switch on, the first such is the one whose slots are
/// marked. Whether it is.
pub(crate) fn adopt(start: u64, count: u32) -> bool {
    match mode() {
        Mode::Off => false,
        mode => adopt_as(start, count, mode, all_patched()),
    }
}

fn adopt_as(start: u64, count: u32, mode: Mode, all_patched: bool) -> bool {
    let mut adopted = ADOPTED.write().unwrap_or_else(|e| e.into_inner());
    if adopted.is_some() {
        tracing::info!(
            start = format_args!("{start:#x}"),
            count,
            "heap reports: another placed view heap, looked at by its written pages as before"
        );
        return false;
    }
    let count = count as usize;
    let (slots, chunks, writers) = {
        let mut spare = SPARE.lock().unwrap_or_else(|e| e.into_inner());
        match spare.iter().position(|m| m.0.len() == count) {
            Some(at) => spare.swap_remove(at),
            None => {
                // Every byte written here: the memory is there before a
                // store of the title's marks in it.
                let bytes = |n: usize| -> &'static [AtomicU8] { Box::leak((0..n).map(|_| AtomicU8::new(0)).collect()) };
                let blocks = (count * 32).div_ceil(1 << 16);
                (bytes(count), bytes(count.div_ceil(CHUNK)), &*Box::leak((0..blocks).map(|_| AtomicUsize::new(0)).collect()))
            }
        }
    };
    for byte in slots.iter().chain(chunks) {
        byte.store(0, Relaxed);
    }
    let told = match mode {
        Mode::Use if all_patched => Told::Use,
        Mode::Off => Told::No,
        // Not every store tells: the reports are only compared.
        _ => Told::Check,
    };
    // Its first sync before a submission looks at the written pages whole.
    ASKED.store(0, Relaxed);
    MARKS.slots.store(slots.as_ptr().cast_mut(), Release);
    MARKS.chunks.store(chunks.as_ptr().cast_mut(), Release);
    MARKS.start.store(start, Release);
    // Last: a store that sees a length sees the rest.
    MARKS.len.store(count as u64 * 32, Release);
    *adopted = Some(Adopted { start, count, slots, chunks, writers, told });
    set_used(if told == Told::Use && copies() { start } else { 0 }, count);
    let [patched, sites] = [2, 3].map(|i| IMAGE[i].load(Relaxed));
    match (mode, told) {
        (Mode::Use, Told::Use) => tracing::info!(
            start = format_args!("{start:#x}"),
            count,
            every = every(),
            "WINMAC_HEAP_REPORTS=1: the title's view heap's slots are told by its {patched} patched record stores \
             and its memcpy/memmove; heap syncs look at the told slots, and at the written pages every `every` \
             frames (the frame line's \"heap reports\")"
        ),
        (Mode::Use, _) => tracing::warn!(
            start = format_args!("{start:#x}"),
            count,
            "WINMAC_HEAP_REPORTS=1: only {patched} of the title's {sites} record stores are patched, so the \
             reports are compared, not used: heap syncs look at the written pages as before"
        ),
        _ => tracing::info!(
            start = format_args!("{start:#x}"),
            count,
            "WINMAC_HEAP_REPORTS=check: heap syncs look at the written pages as before, and what they find is \
             compared with what the title's {patched} patched record stores (of {sites}) and its memcpy/memmove \
             told (the frame line's \"heap reports\")"
        ),
    }
    true
}

/// The heap at `start` goes: nothing more is marked for it.
pub(crate) fn let_go(start: u64) {
    // (No heap is marked without the switch.)
    if MARKS.len.load(Relaxed) == 0 {
        return;
    }
    let mut adopted = ADOPTED.write().unwrap_or_else(|e| e.into_inner());
    if adopted.as_ref().is_some_and(|a| a.start == start) {
        MARKS.len.store(0, Release);
        set_used(0, 0);
        if let Some(a) = adopted.take() {
            SPARE.lock().unwrap_or_else(|e| e.into_inner()).push((a.slots, a.chunks, a.writers));
        }
        tracing::info!(start = format_args!("{start:#x}"), "heap reports: the marked view heap went");
    }
}

/// What a heap sync does with the reports of the heap of `count` slots at
/// `start`.
pub(crate) fn told(start: u64, count: u32) -> Told {
    // (No heap is marked without the switch: one load, then.)
    if MARKS.len.load(Relaxed) == 0 {
        return Told::No;
    }
    let adopted = ADOPTED.read().unwrap_or_else(|e| e.into_inner());
    adopted.as_ref().filter(|a| a.start == start && a.count == count as usize).map_or(Told::No, |a| a.told)
}

/// Marks slot `slot` of the marked heap (inside it: checked by the caller).
#[inline]
fn mark_slot(slot: usize, by: u8) {
    // SAFETY: the maps are leaked and as long as the length the caller
    // checked the slot against.
    unsafe {
        (*MARKS.slots.load(Relaxed).add(slot)).store(by, Release);
        (*MARKS.chunks.load(Relaxed).add(slot / CHUNK)).store(1, Release);
    }
}

/// The told slots of the heap at `start`, each mark cleared, as runs of
/// slots `(first, count)` in order; empty if it is not the marked heap.
///
/// A store writes its record first and its mark after: a mark taken here
/// is of a record that is there to read, and a record whose mark comes
/// after this taking is found by the next.
pub(crate) fn take(start: u64) -> Vec<(u32, u32)> {
    let adopted = ADOPTED.read().unwrap_or_else(|e| e.into_inner());
    let Some(a) = adopted.as_ref().filter(|a| a.start == start) else {
        return Vec::new();
    };
    let mut runs: Vec<(u32, u32)> = Vec::new();
    let mut by = [0u64; 2];
    for (c, chunk) in a.chunks.iter().enumerate() {
        // Cleared before its slots are read: a mark set meanwhile sets it again.
        if chunk.load(Relaxed) == 0 || chunk.swap(0, AcqRel) == 0 {
            continue;
        }
        let first = c * CHUNK;
        let slots = &a.slots[first..(first + CHUNK).min(a.count)];
        if by_eights() {
            take_eights(slots, first as u32, &mut runs, &mut by);
            continue;
        }
        for (i, slot) in slots.iter().enumerate() {
            take_one(slot, (first + i) as u32, &mut runs, &mut by);
        }
    }
    COUNTS[TOLD_BY_STORE].fetch_add(by[0], Relaxed);
    COUNTS[TOLD_BY_COPY].fetch_add(by[1], Relaxed);
    COUNTS[TAKINGS].fetch_add(1, Relaxed);
    runs
}

/// The slots told of that no closing list has looked at, as [`take`]'s runs, for one that closes now. Their marks stay
/// until [`made_early`]: a submission that comes before looks at them itself and waits for nobody.
pub(crate) fn early(start: u64) -> Vec<(u32, u32)> {
    let adopted = ADOPTED.read().unwrap_or_else(|e| e.into_inner());
    let Some(a) = adopted.as_ref().filter(|a| a.start == start) else {
        return Vec::new();
    };
    let mut runs: Vec<(u32, u32)> = Vec::new();
    let mut by = [0u64; 2];
    // Eight chunks looked at together where nothing is told: every list that closes goes through all of them.
    // SAFETY: eight `AtomicU8` in a row have the size and layout of an `AtomicU64`; `align_to` sees to its alignment.
    let (head, words, _) = unsafe { a.chunks.align_to::<AtomicU64>() };
    let mut c = 0;
    while c < a.chunks.len() {
        let (word, rest) = (c.wrapping_sub(head.len()) / 8, c.wrapping_sub(head.len()) % 8);
        if c >= head.len() && rest == 0 && words.get(word).is_some_and(|w| w.load(Relaxed) == 0) {
            c += 8;
            continue;
        }
        let (chunk, first) = (&a.chunks[c], c * CHUNK);
        c += 1;
        // Set before its slots are read: a store meanwhile sets it back.
        if chunk.load(Relaxed) != 1 || chunk.compare_exchange(1, MAKING, AcqRel, Relaxed).is_err() {
            continue;
        }
        for (i, slot) in a.slots[first..(first + CHUNK).min(a.count)].iter().enumerate() {
            let mark = slot.load(Relaxed);
            if mark == 0 || mark & MAKING != 0 || slot.compare_exchange(mark, mark | MAKING, AcqRel, Relaxed).is_err() {
                continue;
            }
            by[usize::from(mark != STORE)] += 1;
            let index = (first + i) as u32;
            match runs.last_mut() {
                Some((at, len)) if *at + *len == index => *len += 1,
                _ => runs.push((index, 1)),
            }
        }
    }
    COUNTS[TOLD_BY_STORE].fetch_add(by[0], Relaxed);
    COUNTS[TOLD_BY_COPY].fetch_add(by[1], Relaxed);
    runs
}

/// A closing list made the slots of `runs`: the marks go of those that are `made` and that no store told of since.
pub(crate) fn made_early(start: u64, runs: &[(u32, u32)], made: impl Fn(u32) -> bool) {
    let adopted = ADOPTED.read().unwrap_or_else(|e| e.into_inner());
    let Some(a) = adopted.as_ref().filter(|a| a.start == start) else {
        return;
    };
    for index in runs.iter().flat_map(|&(first, n)| first..first + n) {
        let Some(slot) = a.slots.get(index as usize) else { break };
        let mark = slot.load(Relaxed);
        if mark & MAKING != 0 && made(index) {
            let _ = slot.compare_exchange(mark, 0, AcqRel, Relaxed);
        }
    }
}

/// Slot `index`'s mark taken: the slot joins `runs`, counted in `by` as told by a store or a copy.
#[inline(always)]
fn take_one(slot: &AtomicU8, index: u32, runs: &mut Vec<(u32, u32)>, by: &mut [u64; 2]) {
    if slot.load(Relaxed) == 0 {
        return;
    }
    let mark = slot.swap(0, AcqRel);
    if mark == 0 {
        return;
    }
    // (One that a closing list looked at is counted.)
    if mark & MAKING == 0 {
        by[usize::from(mark != STORE)] += 1;
    }
    match runs.last_mut() {
        Some((at, len)) if *at + *len == index => *len += 1,
        _ => runs.push((index, 1)),
    }
}

/// `WINMAC_SUBMIT_HELPERS`: the marks are taken eight at a time ([`take_eights`]). The submitting thread does this
/// alone, and the locked exchange is most of it.
fn by_eights() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_SUBMIT_HELPERS"))
}

/// [`take_one`] of every slot of `slots`, the first of them slot `first`: one exchange takes the marks of eight
/// slots, whole as one of each would. A mark set meanwhile is taken with them or stays for the next taking.
fn take_eights(slots: &[AtomicU8], first: u32, runs: &mut Vec<(u32, u32)>, by: &mut [u64; 2]) {
    const STORES: u64 = u64::from_ne_bytes([STORE; 8]);
    // SAFETY: eight `AtomicU8` in a row have the size and layout of an `AtomicU64`; `align_to` sees to its alignment.
    let (head, words, tail) = unsafe { slots.align_to::<AtomicU64>() };
    let mut index = first;
    for slot in head {
        take_one(slot, index, runs, by);
        index += 1;
    }
    for word in words {
        let marks = if word.load(Relaxed) == 0 { 0 } else { word.swap(0, AcqRel) };
        if marks == STORES {
            by[0] += 8;
            match runs.last_mut() {
                Some((at, len)) if *at + *len == index => *len += 8,
                _ => runs.push((index, 8)),
            }
        } else if marks != 0 {
            for (i, mark) in marks.to_ne_bytes().into_iter().enumerate().filter(|&(_, mark)| mark != 0) {
                if mark & MAKING == 0 {
                    by[usize::from(mark != STORE)] += 1;
                }
                let index = index + i as u32;
                match runs.last_mut() {
                    Some((at, len)) if *at + *len == index => *len += 1,
                    _ => runs.push((index, 1)),
                }
            }
        }
        index += 8;
    }
    for slot in tail {
        take_one(slot, index, runs, by);
        index += 1;
    }
}

/// Slots `first..first + count` of the heap at `start` are told again: a
/// round ahead of a submission took them and ended before it looked.
pub(crate) fn put_back(start: u64, first: u32, count: u32) {
    let adopted = ADOPTED.read().unwrap_or_else(|e| e.into_inner());
    let Some(a) = adopted.as_ref().filter(|a| a.start == start) else {
        return;
    };
    for slot in (first as usize..(first + count) as usize).take_while(|&s| s < a.count) {
        // Not over a mark set since.
        let _ = a.slots[slot].compare_exchange(0, STORE, AcqRel, Relaxed);
        a.chunks[slot / CHUNK].store(1, Release);
    }
    COUNTS[PUT_BACK].fetch_add(u64::from(count), Relaxed);
}

/// A sync looked at slots told of the heap: `changed` of them had another
/// record than the host slot was made from.
pub(crate) fn changed(changed: usize) {
    COUNTS[TOLD_CHANGED].fetch_add(changed as u64, Relaxed);
}

/// A look at slots `first..last` of a written page of the heap at `start`
/// found the slots `stale` changed (`is_view` says whether a slot's record
/// now is a view record): each is counted by what told of it, and the
/// marks of the page's slots are cleared (they stood for this look). A
/// view record nothing told of is said, with the place in the title's
/// code that last faulted on its block.
pub(crate) fn looked(start: u64, first: u32, last: u32, stale: &[u32], is_view: impl Fn(u32) -> bool) {
    let adopted = ADOPTED.read().unwrap_or_else(|e| e.into_inner());
    let Some(a) = adopted.as_ref().filter(|a| a.start == start) else {
        return;
    };
    COUNTS[PAGES].fetch_add(1, Relaxed);
    let mut found = [0u64; 5];
    for &index in stale {
        let Some(slot) = a.slots.get(index as usize) else {
            continue;
        };
        let mark = slot.swap(0, AcqRel);
        let kind = match (is_view(index), mark) {
            (true, STORE) => FOUND_BY_STORE,
            (true, 0) => FOUND_UNTOLD,
            (true, _) => FOUND_BY_COPY,
            (false, 0) => FOUND_OTHER,
            (false, _) => FOUND_OTHER_TOLD,
        };
        found[kind - FOUND_BY_STORE] += 1;
        if kind == FOUND_UNTOLD {
            missed(a, index);
        }
    }
    for (kind, n) in found.into_iter().enumerate() {
        COUNTS[FOUND_BY_STORE + kind].fetch_add(n, Relaxed);
    }
    // The rest of the page's marks: of slots made already (by a draw, or
    // rewritten with the record they had).
    let mut same = 0;
    for slot in a.slots.get(first as usize..(last as usize).min(a.count)).unwrap_or_default() {
        if slot.load(Relaxed) != 0 && slot.swap(0, AcqRel) != 0 {
            same += 1;
        }
    }
    COUNTS[TOLD_SAME].fetch_add(same, Relaxed);
}

/// The `check` form, after a sync before a submission has looked at the
/// written pages of the heap at `start`: marks left are of slots on pages
/// the watch did not give. Counted and cleared.
pub(crate) fn clear_rest(start: u64) {
    let rest: u64 = take_quietly(start);
    COUNTS[TOLD_ELSEWHERE].fetch_add(rest, Relaxed);
}

/// [`take`] without its counts: how many marks were cleared.
fn take_quietly(start: u64) -> u64 {
    let adopted = ADOPTED.read().unwrap_or_else(|e| e.into_inner());
    let Some(a) = adopted.as_ref().filter(|a| a.start == start) else {
        return 0;
    };
    let mut n = 0;
    for (c, chunk) in a.chunks.iter().enumerate() {
        if chunk.load(Relaxed) == 0 || chunk.swap(0, AcqRel) == 0 {
            continue;
        }
        let first = c * CHUNK;
        for slot in &a.slots[first..(first + CHUNK).min(a.count)] {
            n += u64::from(slot.load(Relaxed) != 0 && slot.swap(0, AcqRel) != 0);
        }
    }
    n
}

/// A view record at slot `index` that nothing told of: counted by the
/// place in the title's code that last faulted on its block, and said
/// (the first twenty, then at every doubling).
fn missed(a: &Adopted, index: u32) {
    let n = MISSED_ALL.fetch_add(1, Relaxed);
    let rip = a.writers.get((index as usize * 32) >> 16).map_or(0, |w| w.load(Relaxed));
    let (base, size) = (IMAGE[0].load(Relaxed), IMAGE[1].load(Relaxed));
    let writer = if rip >= base && rip < base + size {
        format!("title+{:#x}", rip - base)
    } else if rip != 0 {
        format!("{rip:#x} (not the title's code)")
    } else {
        "not known (no fault on its block)".into()
    };
    if n < 20 || n.is_power_of_two() {
        tracing::warn!(
            slot = index,
            %writer,
            "heap reports: a view record in the title's heap that no store or copy told of; the last write fault \
             on its 64 KiB block came from `writer`"
        );
    }
    *WRITERS.lock().unwrap_or_else(|e| e.into_inner()).entry(writer).or_default() += 1;
}

/// A write fault of the title's at `at`, from its instruction at `rip`:
/// if in the marked heap, who wrote its block last (for [`missed`]).
#[inline]
pub(crate) fn faulted(at: usize, rip: usize) {
    if MARKS.len.load(Relaxed) == 0 {
        return;
    }
    // Not waited for: this runs in the write-fault handler.
    let Ok(adopted) = ADOPTED.try_read() else { return };
    if let Some(a) = adopted.as_ref()
        && let Some(writer) = a.writers.get(((at as u64).wrapping_sub(a.start) >> 16) as usize)
    {
        writer.store(rip, Relaxed);
    }
}

/// The frame the fallback last asked the write watch in, plus one (0: never).
static ASKED: AtomicU64 = AtomicU64::new(0);

/// Whether the sync before a submission in frame `frame` asks the write
/// watch of the marked heap and looks at its written pages whole (the
/// `=1` form's fallback): the first time, then every [`every`] frames.
pub(crate) fn ask_due(frame: u64) -> bool {
    ask_due_every(frame, every())
}

fn ask_due_every(frame: u64, every: u64) -> bool {
    let asked = ASKED.load(Relaxed);
    if asked != 0 && frame + 1 < asked + every {
        return false;
    }
    ASKED.store(frame + 1, Relaxed);
    true
}

/// The runtime's own `memcpy` and `memmove` ([`import`]).
static REAL: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];

/// What the title's import of `name` (bound to `address`) is bound to:
/// with the switch on, its `memcpy` and `memmove` mark the view records
/// they copy into the marked heap.
pub fn import(name: &str, address: usize) -> usize {
    let (which, ours) = match name {
        "memcpy" => (0, copy as *const () as usize),
        "memmove" => (1, shift as *const () as usize),
        _ => return address,
    };
    if mode() == Mode::Off || !copies() {
        return if crate::copy::on() { crate::copy::fast as *const () as usize } else { address };
    }
    REAL[which].store(address, Relaxed);
    IMPORTS.fetch_add(1, Relaxed);
    #[cfg(any(target_arch = "x86_64", target_arch = "arm64ec"))]
    let ours = beside::bound(ours);
    ours
}

type Copy = unsafe extern "system-unwind" fn(*mut u8, *const u8, usize) -> *mut u8;

unsafe extern "system-unwind" fn copy(to: *mut u8, from: *const u8, n: usize) -> *mut u8 {
    // SAFETY: the title's copy, by the function it asked for.
    unsafe { copied(to, from, n, REAL[0].load(Relaxed)) }
}

unsafe extern "system-unwind" fn shift(to: *mut u8, from: *const u8, n: usize) -> *mut u8 {
    // SAFETY: as above.
    unsafe { copied(to, from, n, REAL[1].load(Relaxed)) }
}

fn misc_diag_fast() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_MISC_DIAG_FAST"))
}

/// The copy, then the marks: each slot of the marked heap the copy wrote
/// into that now holds a view record's tag.
///
/// # Safety
/// `real` copies as `memcpy` does; the rest are the title's arguments.
#[inline]
unsafe fn copied(to: *mut u8, from: *const u8, n: usize, real: usize) -> *mut u8 {
    let out = if crate::copy::on() {
        // SAFETY: by the caller.
        #[cfg(not(target_arch = "arm64ec"))]
        unsafe {
            crate::copy::fast(to, from, n)
        }
        // SAFETY: by the caller. `fast` is x86-64 code there, and this is not.
        #[cfg(target_arch = "arm64ec")]
        unsafe {
            std::ptr::copy(from, to, n);
            to
        }
    } else {
        // SAFETY: the host's function, noted by `import` before the title ran.
        let real: Copy = unsafe { std::mem::transmute(real) };
        // SAFETY: by the caller.
        unsafe { real(to, from, n) }
    };
    // SAFETY: the copy is done.
    unsafe { tell_copy(to, n) };
    out
}

/// Marks each slot of the marked heap that `n` bytes copied to `to` wrote
/// into and that now holds a view record's tag; whether they met the heap.
///
/// # Safety
/// The bytes are written.
#[inline]
unsafe fn tell_copy(to: *mut u8, n: usize) -> bool {
    let len = MARKS.len.load(Acquire);
    if len != 0 && n >= 4 {
        let start = MARKS.start.load(Relaxed);
        let (lo, hi) = ((to as u64).max(start), (to as u64).saturating_add(n as u64).min(start + len));
        if lo < hi {
            if !misc_diag_fast() || mode() == Mode::Check {
                COUNTS[COPIES].fetch_add(1, Relaxed);
            }
            // Every slot the copy wrote a byte of (not only
            // those whose first word it wrote: a copy that starts inside a
            // record's first word and writes the rest of it would go
            // untold; one slot more at each end costs a look).
            for slot in (lo - start) / 32..=(hi - 1 - start) / 32 {
                // SAFETY: a slot of the heap, whose memory the copy just
                // wrote a byte of (a slot does not cross a page).
                if unsafe { ((start + slot * 32) as *const u32).read_unaligned() } == VIEW_TAG {
                    mark_slot(slot as usize, COPY);
                }
            }
            return true;
        }
    }
    false
}

/// The counts of the frame line, since the last one.
const TOLD_BY_STORE: usize = 0;
const TOLD_BY_COPY: usize = 1;
const TAKINGS: usize = 2;
const TOLD_CHANGED: usize = 3;
const PUT_BACK: usize = 4;
const PAGES: usize = 5;
/// What a look at a written page found changed: view records a store told
/// of, a copy told of, nothing told of; records that are no view, untold
/// and told.
const FOUND_BY_STORE: usize = 6;
const FOUND_BY_COPY: usize = 7;
const FOUND_UNTOLD: usize = 8;
const FOUND_OTHER: usize = 9;
const FOUND_OTHER_TOLD: usize = 10;
/// Marks of a looked-at page's slots that had not changed; marks on pages
/// the watch did not give (`check`); the title's copies into the heap.
const TOLD_SAME: usize = 11;
const TOLD_ELSEWHERE: usize = 12;
const COPIES: usize = 13;
static COUNTS: [AtomicU64; 14] = [const { AtomicU64::new(0) }; 14];

/// Since the start: view records nothing told of, by the place that last
/// faulted on their block; the title's imports bound to our copies.
static MISSED_ALL: AtomicU64 = AtomicU64::new(0);
static WRITERS: Mutex<std::collections::BTreeMap<String, u64>> = Mutex::new(std::collections::BTreeMap::new());
static IMPORTS: AtomicU64 = AtomicU64::new(0);

/// With the frame line (`frames` since the last one): what the reports
/// told and what the looks at written pages found. Nothing without the
/// switch.
pub(crate) fn log(frames: f64) {
    let mode = mode();
    if mode == Mode::Off {
        return;
    }
    let c: [f64; 14] = std::array::from_fn(|i| COUNTS[i].swap(0, Relaxed) as f64 / frames);
    let [patched, sites] = [2, 3].map(|i| IMAGE[i].load(Relaxed));
    let told = ADOPTED.read().unwrap_or_else(|e| e.into_inner()).as_ref().map(|a| a.told);
    let writers = {
        let by = WRITERS.lock().unwrap_or_else(|e| e.into_inner());
        let mut most: Vec<(&String, &u64)> = by.iter().collect();
        most.sort_by(|a, b| b.1.cmp(a.1));
        let text = most.iter().take(6).map(|(w, n)| format!("{w} {n}")).collect::<Vec<_>>().join(", ");
        if text.is_empty() { "none".to_owned() } else { text }
    };
    let found = format!(
        "{:.1} written heap pages/frame looked at whole; slots/frame found changed there: to a view record \
         {:.0} told by a patched store, {:.0} told by a copy, {:.1} told by nothing; to no view {:.0} ({:.0} of \
         them told); {:.0} told slots/frame there had not changed",
        c[PAGES],
        c[FOUND_BY_STORE],
        c[FOUND_BY_COPY],
        c[FOUND_UNTOLD],
        c[FOUND_OTHER] + c[FOUND_OTHER_TOLD],
        c[FOUND_OTHER_TOLD],
        c[TOLD_SAME],
    );
    #[cfg(any(target_arch = "x86_64", target_arch = "arm64ec"))]
    let checked = beside::checked();
    #[cfg(not(any(target_arch = "x86_64", target_arch = "arm64ec")))]
    let checked = "";
    let since = format!(
        "since the start {} view records told by nothing, the last write faults on their blocks from: {writers}; \
         {patched} of {sites} stores patched, {} memcpy/memmove imports bound, {:.0} copies/frame into the heap{checked}",
        MISSED_ALL.load(Relaxed),
        IMPORTS.load(Relaxed),
        c[COPIES],
    );
    match told {
        None => tracing::info!("heap reports (WINMAC_HEAP_REPORTS): no placed view heap is marked yet; {since}"),
        Some(Told::Use) => tracing::info!(
            "heap reports (WINMAC_HEAP_REPORTS=1, the reports decide): {:.0} slots/frame told ({:.0} by patched \
             stores, {:.0} by copies) in {:.1} takings/frame, {:.0} of them changed and made, {:.0} put back by \
             rounds cut short; the fallback, every {} frames: {found}; {since}",
            c[TOLD_BY_STORE] + c[TOLD_BY_COPY],
            c[TOLD_BY_STORE],
            c[TOLD_BY_COPY],
            c[TAKINGS],
            c[TOLD_CHANGED],
            c[PUT_BACK],
            every(),
        ),
        Some(_) => tracing::info!(
            "heap reports (WINMAC_HEAP_REPORTS={}, the look at written pages decides, as before): {found}; \
             {:.0} slots/frame told on pages the watch did not give; {since}",
            if mode == Mode::Check { "check" } else { "1, but not every store is patched" },
            c[TOLD_ELSEWHERE],
        ),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The marks are the process's: one test at a time adopts a heap.
    pub(crate) static ONE: Mutex<()> = Mutex::new(());

    #[test]
    fn the_switch_is_off_unless_asked_and_has_two_forms() {
        assert_eq!(mode_of(None), Mode::Off);
        assert_eq!(mode_of(Some("")), Mode::Off);
        assert_eq!(mode_of(Some("0")), Mode::Off);
        assert_eq!(mode_of(Some("check")), Mode::Check);
        assert_eq!(mode_of(Some("1")), Mode::Use);
        assert_eq!((every_of(None), every_of(Some("x")), every_of(Some("0")), every_of(Some(" 3 "))), (8, 8, 1, 3));
    }

    #[test]
    fn marks_layout_is_what_the_stores_read() {
        assert_eq!(size_of::<Marks>(), MARKS_LEN);
        assert_eq!(std::mem::offset_of!(Marks, start), 0);
        assert_eq!(std::mem::offset_of!(Marks, len), 8);
        assert_eq!(std::mem::offset_of!(Marks, slots), 16);
        assert_eq!(std::mem::offset_of!(Marks, chunks), 24);
        assert_eq!(STORE, 1, "the byte the stores write");
    }

    /// What a patched store does after its store, as the loader's code
    /// does it: the address against the heap's start and length, then the
    /// slot's and the chunk's byte.
    pub(crate) fn store_marks(address: u64) {
        let at = address.wrapping_sub(MARKS.start.load(Relaxed));
        if at < MARKS.len.load(Relaxed) {
            mark_slot((at >> 5) as usize, STORE);
        }
    }

    /// A patched store caught between its two marks: the slot's is set, its chunk's not yet.
    pub(crate) fn store_marks_the_slot(slot: u32) {
        // SAFETY: as in `mark_slot`; the caller's heap is the marked one and has the slot.
        unsafe { (*MARKS.slots.load(Relaxed).add(slot as usize)).store(STORE, Release) };
    }

    /// The mark of slot `slot` of the marked heap.
    pub(crate) fn mark_of(slot: u32) -> u8 {
        let adopted = ADOPTED.read().unwrap_or_else(|e| e.into_inner());
        adopted.as_ref().expect("a marked heap").slots[slot as usize].load(Acquire)
    }

    /// Releases `ADOPTED` on scope exit (including panic) so a failing test
    /// cannot poison subsequent `reports` tests.
    struct AdoptedGuard(u64);

    impl Drop for AdoptedGuard {
        fn drop(&mut self) {
            let_go_now(self.0);
        }
    }

    /// The marked heap of a test elsewhere, and that no other test has one meanwhile (let go of in this order).
    pub(crate) struct OnlyHeap(#[allow(dead_code)] AdoptedGuard, #[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

    /// The heap of `count` slots at `start` is the marked one until this goes.
    pub(crate) fn adopted(start: u64, count: u32) -> OnlyHeap {
        let one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        assert!(adopt_as(start, count, Mode::Use, true));
        OnlyHeap(AdoptedGuard(start), one)
    }

    /// Marks taken eight at a time come out as those taken one at a time, wherever the slots start and end.
    #[test]
    fn eight_marks_at_once_are_the_same_runs() {
        let mut state = 5u64;
        let mut below = |n: usize| {
            state = state.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
            (state >> 33) as usize % n
        };
        for case in 0..3_000 {
            let dense = below(4);
            let marks: Vec<u8> = (0..200)
                .map(|_| match dense {
                    0 => 0,
                    1 => STORE,
                    2 => [0, 0, 0, STORE, COPY][below(5)],
                    _ => [STORE, STORE, STORE, STORE, STORE, STORE, STORE, STORE, STORE, COPY, 0][below(11)],
                })
                .collect();
            let (from, to) = (below(20), 200 - below(20));
            let set = || marks.iter().map(|&m| AtomicU8::new(m)).collect::<Vec<_>>();
            let (one, eight) = (set(), set());
            let (mut a, mut b) = ((vec![(3u32, 4u32)], [0u64; 2]), (vec![(3u32, 4u32)], [0u64; 2]));
            for (i, slot) in one[from..to].iter().enumerate() {
                take_one(slot, 7 + i as u32, &mut a.0, &mut a.1);
            }
            take_eights(&eight[from..to], 7, &mut b.0, &mut b.1);
            assert_eq!(a, b, "case {case}");
            let left = |v: &[AtomicU8]| v.iter().map(|m| m.load(Relaxed)).collect::<Vec<_>>();
            assert_eq!(left(&one), left(&eight), "case {case}: what is left");
        }
    }

    /// What taking 8,000 marks costs, one at a time and eight at a time (the measured frame: 9 takings, 72,000 marks).
    #[test]
    #[ignore = "a timing"]
    fn taking_timing() {
        for (name, every) in [("every slot told", 1usize), ("one slot in three told", 3)] {
            let slots: Vec<AtomicU8> = (0..8_000 * every).map(|_| AtomicU8::new(0)).collect();
            let mut best = [u128::MAX; 2];
            let mut runs = Vec::with_capacity(8_000);
            for round in 0..400 {
                slots.iter().step_by(every).for_each(|s| s.store(STORE, Relaxed));
                runs.clear();
                let mut by = [0u64; 2];
                let started = std::time::Instant::now();
                if round % 2 == 0 {
                    slots.iter().enumerate().for_each(|(i, s)| take_one(s, i as u32, &mut runs, &mut by));
                } else {
                    take_eights(&slots, 0, &mut runs, &mut by);
                }
                best[round % 2] = best[round % 2].min(started.elapsed().as_nanos());
                assert_eq!(by, [8_000, 0]);
            }
            eprintln!("taking 8,000 marks, {name}: one at a time {} ns, eight at a time {} ns", best[0], best[1]);
        }
    }

    /// Slots marked as the stores mark them come out once each, as runs in
    /// order; outside the heap nothing is marked; slots put back come out
    /// again; a heap that went is marked no more, and its maps serve the
    /// next heap of its size, cleared.
    #[test]
    fn told_slots_are_taken_once_as_runs() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let start = 0x1000_0000u64;
        assert!(adopt_as(start, 1000, Mode::Use, true));
        let guard = AdoptedGuard(start);
        assert_eq!((told(start, 1000), told(start + 32, 1000), told(start, 999)), (Told::Use, Told::No, Told::No));
        for slot in [5u64, 6, 300, 999] {
            store_marks(start + slot * 32 + if slot == 6 { 7 } else { 0 });
        }
        store_marks(start - 32);
        store_marks(start + 1000 * 32);
        assert_eq!(take(start), [(5, 2), (300, 1), (999, 1)]);
        assert_eq!(take(start), []);
        assert_eq!(take(start + 32), [], "not the marked heap");
        // A round cut short puts back what it took and did not look at; a
        // mark set since stays what it was.
        mark_slot(301, COPY);
        put_back(start, 300, 3);
        put_back(start, 998, 5);
        assert_eq!(take(start), [(300, 3), (998, 2)]);
        // Another placed view heap is not marked.
        assert!(!adopt_as(start + 0x10_0000, 64, Mode::Use, true));
        store_marks(start + 5 * 32);
        let maps = MARKS.slots.load(Relaxed);
        drop(guard);
        store_marks(start + 5 * 32);
        assert_eq!(MARKS.len.load(Relaxed), 0);
        assert_eq!(take(start), []);
        // The next heap of that size gets the same maps, cleared.
        assert!(adopt_as(start + 0x20_0000, 1000, Mode::Check, false));
        let _guard2 = AdoptedGuard(start + 0x20_0000);
        assert_eq!(MARKS.slots.load(Relaxed), maps);
        assert_eq!(take(start + 0x20_0000), [], "the mark of slot 5 went with the heap");
    }

    /// A list that closes looks at each told slot once; a submission finds those it has not finished and those told of
    /// again meanwhile, whatever the closing list does after.
    #[test]
    fn a_closing_list_leaves_the_submission_what_it_has_not_made() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let start = 0x3000_0000u64;
        assert!(adopt_as(start, 1000, Mode::Use, true));
        let _guard = AdoptedGuard(start);
        let tell = |slots: &[u64]| slots.iter().for_each(|s| store_marks(start + s * 32));
        tell(&[3, 4, 5, 200]);
        mark_slot(6, COPY);
        let runs = early(start);
        assert_eq!(runs, [(3, 4), (200, 1)]);
        assert_eq!(early(start), [], "another closing list");
        // Told of again before it is made, and one that could not be made: the submission's.
        tell(&[4]);
        made_early(start, &runs, |index| index != 200);
        assert_eq!(take(start), [(4, 1), (200, 1)]);
        assert_eq!(take(start), []);
        // A submission between the look and the end of it takes them all; the end changes nothing then, and a mark set
        // since stays.
        tell(&[7, 8]);
        let runs = early(start);
        assert_eq!((runs.as_slice(), take(start).as_slice()), ([(7, 2)].as_slice(), [(7, 2)].as_slice()));
        tell(&[8]);
        made_early(start, &runs, |_| true);
        assert_eq!(early(start), [(8, 1)], "told of again: the next closing list's");
        assert_eq!(take(start), [(8, 1)]);
    }

    /// The same with a thread that tells, one that closes and one that submits: a value a thread told of is in the "made"
    /// copy at every submission after it.
    #[test]
    fn nothing_told_of_is_lost_between_closing_lists_and_submissions() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        const SLOTS: usize = 1000;
        let start = 0x4000_0000u64;
        assert!(adopt_as(start, SLOTS as u32, Mode::Use, true));
        let _guard = AdoptedGuard(start);
        let cells = || (0..SLOTS).map(|_| AtomicU64::new(0)).collect::<Vec<_>>();
        let (records, made, done) = (cells(), cells(), std::sync::atomic::AtomicBool::new(false));
        // As the twin does: one lock (it has 256) for looking and making.
        let lock = Mutex::new(());
        let make = |runs: &[(u32, u32)]| {
            for index in runs.iter().flat_map(|&(first, n)| first as usize..(first + n) as usize) {
                let _held = lock.lock().unwrap();
                made[index].store(records[index].load(Acquire), Release);
            }
        };
        // As `sync_closing` does: one list at a time, and the others go on.
        let closing = Mutex::new(());
        std::thread::scope(|s| {
            for _ in 0..2 {
                s.spawn(|| {
                    while !done.load(Relaxed) {
                        let Ok(_closing) = closing.try_lock() else { continue };
                        let runs = early(start);
                        make(&runs);
                        made_early(start, &runs, |i| made[i as usize].load(Acquire) == records[i as usize].load(Acquire));
                    }
                });
            }
            let (mut x, mut lost) = (1u64, None);
            for round in 1..4000u64 {
                for _ in 0..40 {
                    x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    let slot = (x >> 33) as usize % SLOTS;
                    records[slot].store(round, Release);
                    store_marks(start + slot as u64 * 32);
                }
                make(&take(start));
                let old = records.iter().zip(&made).position(|(record, made)| made.load(Acquire) != record.load(Relaxed));
                if let Some(slot) = old {
                    lost = Some((round, slot));
                    break;
                }
            }
            // (Before the check: the closing threads go on until then.)
            done.store(true, Relaxed);
            assert_eq!(lost, None, "the round and the slot");
        });
    }

    use super::let_go as let_go_now;

    #[test]
    fn the_fallback_asks_the_first_time_and_then_every_so_many_frames() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        ASKED.store(0, Relaxed);
        let asked: Vec<u64> = (0..30).filter(|&frame| ask_due_every(frame, 8)).collect();
        assert_eq!(asked, [0, 8, 16, 24]);
        // Several syncs of a frame: one asking.
        assert!(!ask_due_every(24, 8) && !ask_due_every(31, 8) && ask_due_every(32, 8));
        ASKED.store(0, Relaxed);
        assert!((5..9).all(|frame| ask_due_every(frame, 1)), "every frame");
        ASKED.store(0, Relaxed);
    }

    unsafe extern "system-unwind" fn plain_copy(to: *mut u8, from: *const u8, n: usize) -> *mut u8 {
        // SAFETY: by the caller, as `memmove`.
        unsafe { std::ptr::copy(from, to, n) };
        to
    }

    /// Wherever a copy lies to the heap, `copy_beside` copies and marks as `copied` does, and hands on the copies that
    /// meet the heap and no others.
    #[cfg(any(target_arch = "x86_64", target_arch = "arm64ec"))]
    #[test]
    fn a_copy_beside_the_heap_is_the_copy_alone() {
        use beside::{Beside, CHECKED, beside_of, copy_beside, copy_beside_only, copy_checked};
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        const SLOTS: usize = 64;
        let record = [VIEW_TAG, 1, 2, 3, 4, 5, 6, 7];
        let source = [record; SLOTS + 8];
        let from = source.as_ptr().cast::<u8>();
        // The heap in the middle of a room: 16 slots before and after it.
        let mut room = vec![[0u32; 8]; SLOTS + 32];
        let base = room.as_mut_ptr().cast::<u8>();
        let start = base as u64 + 16 * 32;
        let taken = |to: usize, n: usize, f: Copy| {
            // SAFETY: inside the room and the source.
            unsafe {
                std::ptr::write_bytes(base, 0, (SLOTS + 32) * 32);
                assert_eq!(f(base.add(to), from, n), base.add(to));
                assert_eq!(std::slice::from_raw_parts(base.add(to), n), std::slice::from_raw_parts(from, n), "{n} bytes to {to}");
            }
            take(start)
        };
        for marked in [false, true] {
            let _guard = marked.then(|| {
                assert!(adopt_as(start, SLOTS as u32, Mode::Use, true));
                AdoptedGuard(start)
            });
            let mut met = 0;
            for to in (0..(16 + SLOTS + 8) * 32).step_by(28) {
                for n in [0, 1, 3, 4, 20, 32, 64, 100, 200, 256] {
                    let (told, plain) = (taken(to, n, copy_beside), taken(to, n, copy));
                    assert_eq!(told, plain, "{n} bytes to {to}, marked: {marked}");
                    met += told.len();
                }
            }
            assert_eq!(met != 0, marked);
        }
        assert!(adopt_as(start, SLOTS as u32, Mode::Use, true));
        let _guard = AdoptedGuard(start);
        let heap = 16 * 32..(16 + SLOTS) * 32;
        for to in (0..(16 + SLOTS + 8) * 32).step_by(4) {
            for n in [1, 4, 32, 256] {
                // SAFETY: inside the room and the source.
                let back = unsafe { copy_beside_only(base.add(to), from, n) };
                assert_eq!(back.is_null(), to < heap.end && to + n > heap.start, "{n} bytes to {to}");
            }
        }
        // The check copies and marks as they do and finds none that met the heap.
        let before = [0, 1].map(|i| CHECKED[i].load(Relaxed));
        for (to, n) in [(0, 200), (16 * 32 - 8, 40), (17 * 32, 64), ((16 + SLOTS) * 32, 32)] {
            assert_eq!(taken(to, n, copy_checked), taken(to, n, copy), "{n} bytes to {to}");
        }
        assert_eq!([0, 1].map(|i| CHECKED[i].load(Relaxed) - before[i]), [2, 0]);
        assert_eq!([None, Some("0"), Some("1"), Some("check")].map(|v| beside_of(v, true)), [Beside::Off, Beside::Off, Beside::Use, Beside::Check]);
        assert_eq!(beside_of(Some("1"), false), Beside::Off, "not without the program's own copy");
    }

    /// Overlapping memory is copied as `memmove` does, both ways: Wine's `memcpy` is its `memmove`, so the title may count on it.
    #[cfg(any(target_arch = "x86_64", target_arch = "arm64ec"))]
    #[test]
    fn a_copy_beside_the_heap_may_overlap() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let bytes: Vec<u8> = (0..1600u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        for n in (0..=700usize).step_by(7) {
            for to in 200..=400usize {
                let (mut got, mut want) = (bytes.clone(), bytes.clone());
                // SAFETY: inside the 1600 bytes.
                let back = unsafe { beside::copy_beside(got.as_mut_ptr().add(to), got.as_ptr().add(300), n) };
                assert_eq!(back as usize, got.as_ptr() as usize + to);
                want.copy_within(300..300 + n, to);
                assert!(got == want, "{n} bytes from 300 to {to}");
            }
        }
    }

    /// The model of a title heap for the test below: its records, and the
    /// record each host slot was last made from (as `HostHeap` keeps it).
    struct Model {
        records: Vec<[u32; 8]>,
        made: Vec<u64>,
    }

    impl Model {
        fn start(&self) -> u64 {
            self.records.as_ptr() as u64
        }

        fn key(&self, slot: usize) -> u64 {
            u64::from(self.records[slot][2]) << 32 | u64::from(self.records[slot][1])
        }

        fn is_view(&self, slot: usize) -> bool {
            self.records[slot][0] == VIEW_TAG
        }

        /// The slots of `slots` a heap sync finds changed
        /// (`super::super::slots::stale`, the rule of `HostHeap::sync_slots`).
        fn stale(&self, slots: impl Iterator<Item = usize>) -> Vec<usize> {
            slots
                .filter(|&s| {
                    let [_, view, generation, ..] = self.records[s];
                    crate::descriptor::slots::stale(self.is_view(s), view, generation, Some(self.made[s]))
                })
                .collect()
        }

        /// A sync makes slot `slot` from its record (none for no view).
        fn make(&mut self, slot: usize) {
            self.made[slot] = if self.is_view(slot) { self.key(slot) } else { 0 };
        }
    }

    /// The equivalence the `=1` form stands on, on generated writes: with
    /// every writer of view records telling (the stores, the copies; our
    /// own calls make their slot at once), the slots a sync finds changed
    /// among the told ones are exactly the slots a look at every slot finds
    /// changed to a view record; what the look finds besides are records
    /// that are no view (the fallback's). Two heaps made each way from the
    /// same writes show the same views after every sync, and the same
    /// everything after a fallback look.
    #[test]
    fn the_told_slots_are_the_ones_a_look_at_every_slot_finds() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        const SLOTS: usize = 5000;
        let mut scan = Model { records: vec![[0; 8]; SLOTS], made: vec![0; SLOTS] };
        let mut told_made = vec![0u64; SLOTS];
        let start = scan.start();
        assert!(adopt_as(start, SLOTS as u32, Mode::Use, true));
        let _guard = AdoptedGuard(start);
        let mut x = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let view = |n: u64| -> [u32; 8] { [VIEW_TAG, (n % 97) as u32, 1 + (n >> 8) as u32 % 3, 0, 5, 6, 7, 8] };
        let mut source: Vec<[u32; 8]> = vec![[0; 8]; 40];
        let (mut views_found, mut others_found) = (0, 0);
        for round in 0..400 {
            // The title's writes of this stretch.
            for _ in 0..next() % 60 {
                let slot = (next() % SLOTS as u64) as usize;
                match next() % 10 {
                    // A table filler's store: the record, then its mark.
                    0..=3 => {
                        scan.records[slot] = view(next());
                        store_marks(start + slot as u64 * 32);
                    }
                    // A copy of some records through the runtime's memcpy,
                    // from any byte to any byte: slots whose first word it
                    // did not write are not its to tell.
                    4..=5 => {
                        for (k, record) in source.iter_mut().enumerate() {
                            *record = if (next() + k as u64) % 5 == 0 { [0x1111_1111; 8] } else { view(next()) };
                        }
                        let records = 1 + (next() % 30) as usize;
                        let (lead, tail) = ((next() % 32) as usize, (next() % 32) as usize);
                        let slot = slot.min(SLOTS - records - 2);
                        let bytes = (records * 32 + tail).saturating_sub(lead);
                        // SAFETY: inside `source` and inside the model's records.
                        unsafe {
                            let to = (start as *mut u8).add(slot * 32 + lead);
                            copied(to, source.as_ptr().cast::<u8>().add(lead), bytes, plain_copy as *const () as usize);
                        }
                    }
                    // A view made by a call of ours: made at once on both hosts.
                    6 => {
                        scan.records[slot] = view(next());
                        scan.make(slot);
                        told_made[slot] = scan.made[slot];
                    }
                    // The allocator's other data over a slot: told by nothing.
                    7..=8 => scan.records[slot] = [next() as u32 | 1, next() as u32, 0, 0, 0, 0, 0, 0],
                    // The record the slot has, stored again.
                    _ => {
                        if scan.is_view(slot) {
                            store_marks(start + slot as u64 * 32);
                        }
                    }
                }
            }
            // The sync both ways, from the same state of the title's heap.
            let by_look = scan.stale(0..SLOTS);
            let told_model = Model { records: std::mem::take(&mut scan.records), made: std::mem::take(&mut told_made) };
            let told: Vec<usize> =
                take(start).into_iter().flat_map(|(first, n)| first as usize..(first + n) as usize).collect();
            let by_report = told_model.stale(told.iter().copied());
            let views: Vec<usize> = by_look.iter().copied().filter(|&s| told_model.is_view(s)).collect();
            let view_reports: Vec<usize> = by_report.iter().copied().filter(|&s| told_model.is_view(s)).collect();
            (scan.records, told_made) = (told_model.records, told_model.made);
            // On the second host's own state: the told slots that changed
            // are exactly the slots a look at every slot would find changed
            // to a view record.
            let pending: Vec<usize> =
                (0..SLOTS).filter(|&s| scan.is_view(s) && told_made[s] != scan.key(s)).collect();
            assert_eq!(view_reports, pending, "round {round}: found by report, found by a look at every slot");
            // The first host's look finds them all, and besides only view
            // records the second host still shows from before they were
            // overwritten (a record stored again where other data had been).
            assert!(pending.iter().all(|s| views.contains(s)), "round {round}");
            assert!(views.iter().all(|&s| pending.contains(&s) || told_made[s] == scan.key(s)), "round {round}");
            views_found += view_reports.len();
            for &slot in &by_look {
                scan.make(slot);
            }
            for &slot in &by_report {
                told_made[slot] = if scan.is_view(slot) { scan.key(slot) } else { 0 };
            }
            // Both hosts show the same view in every slot that holds a
            // view record.
            for slot in 0..SLOTS {
                if scan.is_view(slot) {
                    assert_eq!(told_made[slot], scan.made[slot], "round {round}, slot {slot}");
                }
            }
            // What differs: slots whose record is no view any more, which
            // the second host still shows the old view in until a fallback
            // look (here every 8th round) makes them null.
            let stale_others: Vec<usize> = (0..SLOTS).filter(|&s| told_made[s] != scan.made[s]).collect();
            assert!(stale_others.iter().all(|&s| !scan.is_view(s) && scan.made[s] == 0));
            if round % 8 == 7 {
                others_found += stale_others.len();
                for slot in stale_others {
                    told_made[slot] = 0;
                }
                assert_eq!(told_made, scan.made, "round {round}: after a fallback look the hosts are the same");
            }
        }
        assert!(views_found > 2000 && others_found > 100, "the test met both kinds: {views_found}, {others_found}");
    }

    /// The `check` form's counts: a look at a written page sorts the slots
    /// it found changed by what told of them, and clears the page's marks.
    #[test]
    fn a_look_sorts_what_it_found_by_who_told() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let start = 0x7000_0000u64;
        assert!(adopt_as(start, 4096, Mode::Check, true));
        let _guard = AdoptedGuard(start);
        for count in &COUNTS {
            count.store(0, Relaxed);
        }
        let missed_before = MISSED_ALL.load(Relaxed);
        // On the page of slots 2048..4096: 2050 by a store, 2051 by a
        // copy, 2052 and 2053 by nothing, 2054 told and unchanged; slot 7
        // told on another page.
        mark_slot(2050, STORE);
        mark_slot(2051, COPY);
        mark_slot(2054, STORE);
        mark_slot(2055, COPY);
        mark_slot(7, STORE);
        // A write fault on that page's block, from the title's code.
        hooked(0x1_4000_0000, 0x1000_0000, 6, 6);
        faulted((start + 2052 * 32) as usize, 0x1_4000_1234);
        let views = [2050, 2051, 2052];
        looked(start, 2048, 4096, &[2050, 2051, 2052, 2053, 2055], |i| views.contains(&i));
        let c = |i: usize| COUNTS[i].load(Relaxed);
        assert_eq!((c(PAGES), c(FOUND_BY_STORE), c(FOUND_BY_COPY), c(FOUND_UNTOLD)), (1, 1, 1, 1));
        assert_eq!((c(FOUND_OTHER), c(FOUND_OTHER_TOLD), c(TOLD_SAME)), (1, 1, 1));
        assert_eq!(MISSED_ALL.load(Relaxed), missed_before + 1);
        assert_eq!(WRITERS.lock().unwrap().get("title+0x1234"), Some(&1), "the untold record's last writer");
        // The page's marks are gone; the other page's is the rest.
        clear_rest(start);
        assert_eq!(c(TOLD_ELSEWHERE), 1);
        assert_eq!(take(start), []);
        hooked(0, 0, 0, 0);
        WRITERS.lock().unwrap().clear();
    }

    /// The real sync with the reports deciding, on a placed view heap of
    /// the host's: a record copied in as bytes and told of is made at the
    /// next sync; one that nothing told of waits for the fallback's look
    /// at the written pages, and so does a record overwritten with other
    /// data, which keeps its view until then. In the `check` form every
    /// record is made at the next sync, as without the switch.
    #[cfg(windows)]
    #[test]
    fn a_sync_makes_the_told_slots_and_the_fallback_the_rest() {
        use crate::descriptor::{
            HEAP_IIDS, HeapDesc, Placement, SHADER_VISIBLE, VIEWS_KIND, create_cbv, create_heap,
            exclusive_sync, heap, sync_heaps,
        };
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        if crate::host::host().is_none() {
            return; // no host GPU here
        }
        const SLOTS: u32 = 2048;
        let memory = crate::watch::tests::pool(1);
        #[repr(C)]
        struct Extended(HeapDesc, Placement);
        let desc = HeapDesc { kind: VIEWS_KIND, count: SLOTS, flags: SHADER_VISIBLE, nodes: 1 };
        let extended = Extended(desc, Placement { address: memory as u64, size: u64::from(SLOTS) * 32 });
        let mut h = std::ptr::null();
        assert_eq!(create_heap(std::ptr::null(), &extended.0, &HEAP_IIDS[0], &mut h), crate::object::S_OK);
        let start = memory as u64;
        let at = |slot: u32| start + 32 * u64::from(slot);
        let release = |h| crate::object::slot::<extern "system" fn(crate::object::This) -> u32>(h, 0x10)(h);
        let Some(host) = heap(h).host() else {
            release(h);
            crate::watch::tests::free(memory);
            return;
        };
        // The syncs to ourselves from here on, and only now: making the
        // host heap above waits for the submission lock (`Host::quiet`),
        // which a submission holds while its own sync waits for this.
        let _sync = exclusive_sync();
        // A record of ours, written where no heap sees it, copied in as
        // bytes the way the title copies records (the heap's page is
        // guarded: our handler opens it).
        let write = |slot: u32, n: u32| {
            let mut elsewhere = [0u64; 4];
            create_cbv(std::ptr::null(), &[0x1000 * (n + 1), 1, 256, 0], elsewhere.as_mut_ptr() as u64);
            // SAFETY: 32 bytes of each, ours.
            unsafe { std::ptr::copy_nonoverlapping(elsewhere.as_ptr().cast::<u8>(), at(slot) as *mut u8, 32) };
        };
        let ask_again = || ASKED.store(0, Relaxed);
        assert!(adopt_as(start, SLOTS, Mode::Use, true));
        let _adopted = AdoptedGuard(start);
        assert_eq!(told(start, SLOTS), Told::Use);
        // The first sync of a run asks the watch: done with here.
        ask_again();
        sync_heaps();
        for count in &COUNTS {
            count.store(0, Relaxed);
        }
        let c = |i: usize| COUNTS[i].load(Relaxed);
        write(5, 0);
        write(6, 1);
        write(700, 2);
        store_marks(at(5));
        store_marks(at(700));
        sync_heaps();
        assert!(host.made(5) && host.made(700), "told and made at the sync");
        assert!(!host.made(6), "told by nothing: not looked at");
        assert_eq!((c(TOLD_BY_STORE), c(TOLD_CHANGED), c(PAGES)), (2, 2, 0));
        // The same record told again: looked at, nothing to make.
        store_marks(at(5));
        sync_heaps();
        assert_eq!((c(TOLD_BY_STORE), c(TOLD_CHANGED)), (3, 2));
        // The fallback finds what nothing told of.
        ask_again();
        sync_heaps();
        assert!(host.made(6), "made by the fallback's look at the written page");
        assert_eq!((c(PAGES), c(FOUND_UNTOLD)), (1, 1));
        // Other data over a record: the slot keeps its view until the
        // fallback looks.
        // SAFETY: slot 5 of the heap's memory.
        unsafe { std::ptr::write_bytes(at(5) as *mut u8, 0x11, 32) };
        sync_heaps();
        assert!(host.made(5), "still showing its view");
        ask_again();
        sync_heaps();
        assert!(!host.made(5), "made null by the fallback");
        assert_eq!(c(FOUND_OTHER), 1);
        // The `check` form: the look at written pages decides, as before.
        let_go_now(start);
        assert_eq!(told(start, SLOTS), Told::No);
        assert!(adopt_as(start, SLOTS, Mode::Check, true));
        write(9, 3);
        write(10, 4);
        store_marks(at(10));
        sync_heaps();
        assert!(host.made(9) && host.made(10), "made at the next sync, told or not");
        assert_eq!((c(FOUND_UNTOLD), c(FOUND_BY_STORE)), (2, 1));
        drop(_adopted);
        ask_again();
        release(h);
        crate::watch::tests::free(memory);
    }
}
