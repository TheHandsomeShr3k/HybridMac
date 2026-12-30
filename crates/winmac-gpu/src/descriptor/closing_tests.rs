// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
//! mac: `WINMAC_SLOT_LATE=close` beside what goes on at the same time: other lists that close, submissions, the title's
//! stores, calls of ours, a heap that goes. All of it through the functions a run calls. Needs the Metal bridge, no GPU.

use std::sync::atomic::{AtomicBool, AtomicU32};
use std::time::{Duration, Instant};

use super::*;
use crate::descriptor::reports::tests::{ONE, adopted, mark_of, store_marks, store_marks_the_slot};
use crate::descriptor::reports::{MAKING, STORE};
use crate::descriptor::tests::at_seen_made;
use crate::descriptor::{
    EXCLUSIVE_SYNC, HEAP_IIDS, HeapDesc, Placement, SHADER_HEAPS, SHADER_VISIBLE, VIEWS_KIND, copy_simple, create_heap, exclusive_sync, heap, inline, may_be_shown, record, reports,
    spans, sync_closing, sync_heaps,
};
use crate::object::This;

const SLOTS: u32 = 1024;
const STEP: u64 = 32;
const NOBODY: This = std::ptr::null();

/// Fresh title memory with a buffer of the title's over it; the tests' process keeps it.
fn memory(len: usize) -> u64 {
    // SAFETY: a fresh allocation of ours.
    let at = unsafe { VirtualAlloc(std::ptr::null(), len, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as u64;
    assert_ne!(at, 0);
    pages::name_buffer(at, len as u64);
    at
}

/// The record of `view`.
fn words(view: &View) -> [u32; 3] {
    let [i, generation] = inline::words(view, true).expect("named whole");
    [VIEW_TAG, i, generation]
}

/// Waits until `done`, 5 s at the most: whether it was.
fn until(done: impl Fn() -> bool) -> bool {
    within(5_000, done)
}

/// Waits until `done`, `ms` milliseconds at the most: whether it was.
fn within(ms: u64, done: impl Fn() -> bool) -> bool {
    let begin = Instant::now();
    while !done() {
        if begin.elapsed() > Duration::from_millis(ms) {
            return false;
        }
        std::thread::yield_now();
    }
    true
}

/// `f` as a thread of a run with `WINMAC_SLOT_LATE=close` runs it, in the test that has the closing lists and submissions to
/// itself ([`World::alone`]).
fn late<R>(f: impl FnOnce() -> R) -> R {
    let before = (FORCED_LATE.replace(Some(Late::Close)), EXCLUSIVE_SYNC.replace(true));
    let r = f();
    FORCED_LATE.set(before.0);
    EXCLUSIVE_SYNC.set(before.1);
    r
}

fn release(heap: This) {
    crate::object::slot::<extern "system" fn(This) -> u32>(heap, 0x10)(heap);
}

/// A view heap of the title's in its own memory, as its call makes it, and 64 KiB for its views to show.
struct World {
    heap: This,
    start: u64,
    count: u32,
    block: u64,
    twin: Arc<MetalHeap>,
}

// SAFETY: the title uses a heap from every thread.
unsafe impl Sync for World {}

impl World {
    fn new(test: &str) -> Option<World> {
        World::of(test, SLOTS)
    }

    /// A world whose heap has `count` slots.
    fn of(test: &str, count: u32) -> Option<World> {
        #[repr(C)]
        struct Extended(HeapDesc, Placement);
        let [start, block] = [count as usize * STEP as usize, 1 << 16].map(memory);
        let desc = HeapDesc { kind: VIEWS_KIND, count, flags: SHADER_VISIBLE, nodes: 1 };
        let desc = Extended(desc, Placement { address: start, size: u64::from(count) * STEP });
        let mut this = NOBODY;
        {
            // (The first such heap is the marked one, whoever makes it: not beside a test that marks its own.)
            let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
            assert_eq!(create_heap(NOBODY, &desc.0, &HEAP_IIDS[0], &mut this), crate::object::S_OK);
            reports::let_go(start);
        }
        let Some(_) = heap(this).metal() else {
            println!("SKIPPED {test}: no Metal bridge");
            release(this);
            return None;
        };
        let twin = heap(this).metal.get().cloned().flatten().expect("made just now");
        crate::metal::memory::wrap(block as usize, 1 << 16);
        Some(World { heap: this, start, count, block, twin })
    }

    /// Its heap is the marked one, and no other test's lists close and no other's submission runs meanwhile.
    fn alone(&self) -> (impl Sized + use<>, impl Sized + use<>) {
        (adopted(self.start, self.count), exclusive_sync())
    }

    fn at(&self, slot: u32) -> u64 {
        self.start + u64::from(slot) * STEP
    }

    /// The view of 256 bytes number `k` of the block.
    fn view(&self, k: u32) -> View {
        View::Constant(self.block + 256 * u64::from(k), 256)
    }

    fn write(&self, slot: u32, view: u32) {
        // SAFETY: inside the title heap.
        unsafe { (self.at(slot) as *mut [u32; 3]).write_volatile(words(&self.view(view))) };
    }

    /// The title's store of view `view` into slot `slot`, and what it tells.
    fn store(&self, slot: u32, view: u32) {
        self.write(slot, view);
        store_marks(self.at(slot));
    }

    /// Whether the GPU finds view `view` in slot `slot`, and the slot counts as made from its record.
    fn shows(&self, slot: u32, view: u32) -> bool {
        let gpu = crate::metal::memory::translate(self.block + 256 * u64::from(view), 256).expect("wrapped").gpu;
        self.twin.peek(slot as usize).expect("a slot").0.gpu == gpu && !self.twin.needs_mirror(slot, self.at(slot))
    }

    /// Whoever makes a slot of the 256 around `slot` waits until this goes.
    fn held_up(&self, slot: u32) -> std::sync::MutexGuard<'_, SlotMap> {
        self.twin.slot_locks[slot as usize >> 8].lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A submission takes the marks and makes slot `slot`; `meanwhile` runs when it has read the record, and the slot still
    /// shows the one before.
    fn makes(&self, slot: u32, meanwhile: impl FnOnce()) {
        let _taking = TAKING.lock().unwrap_or_else(|e| e.into_inner());
        assert_ne!(reports::take(self.start), []);
        let _building = crate::metal::memory::BUILDING.read().unwrap_or_else(|e| e.into_inner());
        let (mut held, key) = (self.held_up(slot), wanted(self.at(slot)));
        meanwhile();
        let (mut noted, mut drops) = (Vec::new(), Vec::<DeferredDrop>::new());
        assert!(self.twin.write_direct(&mut held, slot, key, &mut noted, &mut drops, &mut direct::Batch::default()));
        drop(held);
        noted.into_iter().for_each(|(wrap, chunk)| self.twin.note_use_chunk(wrap, chunk));
    }
}

/// Two lists close at once, and the title stores into a slot again that the first has just seen made and is about to take the
/// mark of. Were the second to set that mark once more, the first would take it for its own, and a submission would pass the
/// slot by while the second still makes it.
#[test]
fn a_slot_stored_into_again_between_two_closing_lists_is_not_lost() {
    static AGAIN: AtomicBool = AtomicBool::new(false);
    static BACK: AtomicBool = AtomicBool::new(false);
    let Some(w) = World::new("a_slot_stored_into_again_between_two_closing_lists_is_not_lost") else { return };
    // (The hook's work outlives what it borrows as far as the compiler knows.)
    let w: &'static World = Box::leak(Box::new(w));
    let _alone = w.alone();
    let [closed, submitted] = [const { AtomicBool::new(false) }; 2];
    w.store(7, 1);
    let shown = std::thread::scope(|s| {
        s.spawn(|| {
            until(|| AGAIN.load(Ordering::SeqCst));
            late(sync_closing);
            BACK.store(true, Ordering::SeqCst);
        });
        s.spawn(|| {
            let held = std::rc::Rc::new(std::cell::RefCell::new(None));
            let hold = held.clone();
            at_seen_made(
                7,
                Box::new(move || {
                    w.store(7, 2);
                    *hold.borrow_mut() = Some(w.held_up(7));
                    AGAIN.store(true, Ordering::SeqCst);
                    // The second list is back, or on its way to the slot.
                    until(|| BACK.load(Ordering::SeqCst) || mark_of(7) & MAKING != 0);
                }),
            );
            late(sync_closing);
            closed.store(true, Ordering::SeqCst);
            // A submission that makes the slot has to wait for this thread; one that passes it by is through before.
            let begin = Instant::now();
            while !submitted.load(Ordering::SeqCst) && begin.elapsed() < Duration::from_millis(100) {
                std::thread::yield_now();
            }
            drop(held.take());
        });
        until(|| closed.load(Ordering::SeqCst));
        late(sync_heaps);
        let shown = w.shows(7, 2);
        submitted.store(true, Ordering::SeqCst);
        shown
    });
    assert!(AGAIN.load(Ordering::SeqCst), "the first list has seen the slot made");
    assert!(shown, "the submission went on with the slot as it was before the title's last store");
    release(w.heap);
}

/// A list that closes while another makes slots does not wait for it and touches none: what was told of since is there for
/// the next list, or the submission. A list closed again finds nothing to do.
#[test]
fn a_closing_list_waits_for_no_other() {
    let Some(w) = World::new("a_closing_list_waits_for_no_other") else { return };
    let _alone = w.alone();
    // (A list looks for told slots from the heap's start on: once it is at 1000, it is past 7.)
    w.store(1000, 1);
    std::thread::scope(|s| {
        let held = w.held_up(1000);
        let first = s.spawn(|| late(sync_closing));
        assert!(until(|| mark_of(1000) & MAKING != 0), "the first list is at the slot");
        // Of other 256 slots: only the first list is in the second's way.
        w.store(7, 2);
        let second = s.spawn(|| late(sync_closing));
        assert!(until(|| second.is_finished()), "the second list waits");
        assert_eq!((mark_of(7), w.shows(7, 2)), (STORE, false));
        assert!(!first.is_finished());
        drop(held);
    });
    assert_eq!((mark_of(1000), w.shows(1000, 1)), (0, true));
    late(sync_closing);
    assert_eq!((mark_of(7), w.shows(7, 2)), (0, true));
    let closed = CLOSED[0].load(Ordering::Relaxed);
    late(sync_closing);
    assert_eq!(CLOSED[0].load(Ordering::Relaxed), closed, "nothing was told of since");
    release(w.heap);
}

/// While a submission makes a slot from what the title stored, the view it showed before is written back: until the submission
/// is through, the slot counts as showing it. A call of ours, which no mark tells of, has to wait and make the slot again, and a
/// list that closes after a store of the title's must not take the slot for made.
#[test]
fn a_view_written_back_into_a_slot_that_is_being_made_is_not_lost() {
    let Some(w) = World::new("a_view_written_back_into_a_slot_that_is_being_made_is_not_lost") else { return };
    let _alone = w.alone();
    // A record of the title's in no heap.
    let mut own = [0u32; 8];
    own[..3].copy_from_slice(&words(&w.view(1)));
    let from = own.as_ptr() as u64;
    let call = || copy_simple(NOBODY, 1, w.at(7), from, VIEWS_KIND);
    let list = || {
        w.store(7, 1);
        sync_closing();
    };
    let ways: [(&str, &(dyn Fn() + Sync)); 2] = [("a call of ours", &call), ("a store and a list that closes", &list)];
    for (way, back) in ways {
        w.store(7, 1);
        late(sync_heaps);
        assert!(w.shows(7, 1));
        let first = wanted(w.at(7));
        w.store(7, 2);
        std::thread::scope(|s| {
            w.makes(7, || {
                let writing = s.spawn(|| late(back));
                assert!(until(|| wanted(w.at(7)) == first), "it is written back");
                // The other is through, or waits for the slot.
                within(50, || writing.is_finished());
            });
        });
        late(sync_heaps);
        assert!(w.shows(7, 1), "{way}: the slot shows what it was made from meanwhile");
    }
    release(w.heap);
}

/// Memory that went and came again is another buffer, wherever the GPU has it. What a thread keeps of the buffers it found is
/// of the one that went: a slot made from that would stay as it is when the new one goes too.
#[test]
fn memory_that_comes_again_is_another_buffer() {
    let Some(w) = World::new("memory_that_comes_again_is_another_buffer") else { return };
    let _alone = w.alone();
    let goes = || crate::metal::memory::unwrap(w.block as usize, 1 << 16);
    let null = |slot: usize| w.twin.peek(slot).expect("a slot").0.gpu == 0;
    w.store(7, 1);
    late(sync_heaps);
    assert!(w.shows(7, 1));
    goes();
    assert!(null(7), "no buffer has the memory");
    crate::metal::memory::wrap(w.block as usize, 1 << 16);
    w.store(8, 2);
    late(sync_heaps);
    assert!(w.shows(7, 1) && w.shows(8, 2));
    goes();
    assert!(null(7) && null(8), "both were the new buffer's");
    release(w.heap);
}

/// A heap need not end where 128 slots of marks or 64 of the one pass do: its last slots are made as the others are, by a list that
/// closes and by a submission. A record of the title's right behind it is none of its slots.
#[test]
fn the_last_slots_of_a_heap_are_made_too() {
    const COUNT: u32 = 1_000;
    let Some(w) = World::of("the_last_slots_of_a_heap_are_made_too", COUNT) else { return };
    let _alone = w.alone();
    let ways: [(&str, fn(), u32); 2] = [("a list that closes", sync_closing, 0), ("a submission", sync_heaps, 100)];
    for (way, make, view) in ways {
        (930..COUNT + 1).for_each(|slot| w.store(slot, view + slot - 930));
        late(make);
        for slot in 930..COUNT {
            assert!(w.shows(slot, view + slot - 930), "{way}: slot {slot}");
            assert_eq!(mark_of(slot), 0, "{way}: slot {slot}");
        }
    }
    release(w.heap);
}

/// The title writes something over a record that is no view: the slot shows nothing from then on, whoever makes it.
#[test]
fn a_slot_whose_record_is_no_view_any_more_shows_nothing() {
    let Some(w) = World::new("a_slot_whose_record_is_no_view_any_more_shows_nothing") else { return };
    let _alone = w.alone();
    let ways: [(&str, fn()); 2] = [("a list that closes", sync_closing), ("a submission", sync_heaps)];
    for (way, make) in ways {
        (6..9).for_each(|slot| w.store(slot, slot));
        late(make);
        assert!((6..9).all(|slot| w.shows(slot, slot)), "{way}");
        // SAFETY: inside the title heap.
        unsafe { (w.at(7) as *mut [u32; 3]).write_volatile([0; 3]) };
        store_marks(w.at(7));
        late(make);
        let (entry, stride) = w.twin.peek(7).expect("a slot");
        assert_eq!((entry.gpu, stride, w.twin.needs_mirror(7, w.at(7)), mark_of(7)), (0, 0, false, 0), "{way}");
        assert!(w.shows(6, 6) && w.shows(8, 8), "{way}: the slots beside it");
    }
    release(w.heap);
}

/// A slot whose mark is set and its chunk's is not is one no submission finds. A draw that passed it by has it judged: were
/// the slot's mark enough, the slot would stay as it was.
#[test]
fn a_slot_whose_chunk_has_no_mark_is_made_all_the_same() {
    let Some(w) = World::new("a_slot_whose_chunk_has_no_mark_is_made_all_the_same") else { return };
    let _alone = w.alone();
    w.write(300, 3);
    store_marks_the_slot(300);
    let (shown, draws) = late(|| {
        w.twin.looked(w.start, 300, w.at(300));
        sync_heaps();
        (w.shows(300, 3), super::late())
    });
    GAVE_UP.store(false, Ordering::Relaxed);
    WHOLE_LOOKS.store(0, Ordering::Relaxed);
    assert_eq!((shown, draws), (true, Late::Off), "the whole heap is looked at, and draws make their slots again");
    release(w.heap);
}

/// A heap the title lets go of while a closing list makes its slots goes when the list is through, and its marks with it.
#[test]
fn a_heap_goes_after_the_list_that_makes_its_slots() {
    let Some(w) = World::new("a_heap_goes_after_the_list_that_makes_its_slots") else { return };
    let alone = w.alone();
    for slot in [7, 200] {
        w.store(slot, slot);
    }
    std::thread::scope(|s| {
        let w = &w;
        let held = w.held_up(7);
        let closing = s.spawn(|| late(sync_closing));
        assert!(until(|| mark_of(7) & MAKING != 0));
        let going = s.spawn(move || release(w.heap));
        std::thread::sleep(Duration::from_millis(50));
        assert!(!closing.is_finished() && !going.is_finished());
        drop(held);
    });
    // (The twin is the test's too.)
    assert!([7, 200].iter().all(|&slot| w.shows(slot, slot)));
    assert!(!reports::uses(w.start, SLOTS));
    late(|| {
        sync_closing();
        sync_heaps();
    });
    drop(alone);
    // Another heap of that size gets the same maps, with no mark in them.
    let _next = adopted(w.start, SLOTS);
    assert_eq!(reports::take(w.start), []);
}

/// `Create*View` and `CopyDescriptors*` into a heap that shaders see name the slots from before they write the records until
/// the slots are made: a draw that comes between misses nothing. Elsewhere they name none.
#[test]
fn calls_of_ours_name_their_slots_until_they_are_made() {
    let Some(w) = World::new("calls_of_ours_name_their_slots_until_they_are_made") else { return };
    let _alone = w.alone();
    // Three records of the title's in no heap.
    let mut own = [[0u32; 8]; 3];
    for (k, record) in (20..).zip(&mut own) {
        record[..3].copy_from_slice(&words(&w.view(k)));
    }
    let from = own.as_ptr() as u64;
    // (Lists all tests share: only what is of this heap.)
    let named = || WRITING.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|&&(from, to)| from < w.at(SLOTS) && to > w.start).count();
    let suspects = || SUSPECTS.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|s| s.0 == w.start).count();
    let one = || record(w.at(9), w.view(10));
    let three = || copy_simple(NOBODY, 3, w.at(40), from, VIEWS_KIND);
    let calls: [(u32, u32, u32, &(dyn Fn() + Sync)); 2] = [(9, 1, 10, &one), (40, 3, 20, &three)];
    for (first, n, view, call) in calls {
        std::thread::scope(|s| {
            let held = w.held_up(first);
            let calling = s.spawn(|| late(call));
            assert!(until(|| w.twin.needs_mirror(first + n - 1, w.at(first + n - 1))), "the records are written, and nothing is made");
            assert!((first..first + n).all(|slot| written_now(w.at(slot))) && !written_now(w.at(first - 1)) && !written_now(w.at(first + n)));
            late(|| (first..first + n).for_each(|slot| w.twin.looked(w.start, slot, w.at(slot))));
            assert_eq!((calling.is_finished(), suspects()), (false, 0));
            drop(held);
        });
        assert_eq!(named(), 0, "the call is over");
        assert!((0..n).all(|k| w.shows(first + k, view + k)));
    }
    assert!(may_be_shown(w.at(0)) && may_be_shown(w.at(SLOTS - 1)));
    {
        // (Beside the heaps of other tests: with more than four of them every address may lie in one.)
        let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
        assert_eq!(may_be_shown(from), !spans::on() || heaps.len() > 4, "in no heap");
    }
    release(w.heap);
}

/// With `WINMAC_M4_VIS_ALIAS=3` every address a slot gets is noted, all of the view and with what the view is for, whoever makes the slot
/// and in whichever way (`crate::metal::given`). Bytes with two addresses that are written through one not noted would need no more than
/// any others at a barrier.
#[test]
fn every_address_a_slot_gets_is_noted_whoever_makes_it() {
    use crate::metal::given::{self, Use};
    let _one = given::alone();
    let Some(w) = World::new("every_address_a_slot_gets_is_noted_whoever_makes_it") else { return };
    let _alone = w.alone();
    // The bytes of the block have a second address, as under a span. Neither was given to anybody.
    let (own, other) = (crate::metal::memory::translate(w.block, 1 << 16).expect("wrapped").gpu, 0xa01_0000_0000u64);
    given::fresh(own, 1 << 16);
    given::fresh(other, 1 << 16);
    given::shown_twice(778, other, std::iter::once((own, 1 << 16)));
    let raw = |at: u64, writes: bool| {
        let (mut desc, at) = ([0u32; 16], w.block + at);
        (desc[0], desc[1], desc[8], desc[10], desc[11]) = (39, 1, 1, at as u32, (at >> 32) as u32);
        // (Its number of elements; a view that only reads says before what it shows of them.)
        if writes { desc[4] = 0x300 / 4 } else { (desc[2], desc[6]) = (0x1688, 0x300 / 4) }
        View::Placed(writes, [1, 0, 0, 0, 0x1_0000, 0, 1, 1 | 1 << 16, 0, 1, 0, 1, 0, 0], desc)
    };
    let store = |slot: u32, view: &View| {
        // SAFETY: inside the title heap.
        unsafe { (w.at(slot) as *mut [u32; 3]).write_volatile(words(view)) };
        store_marks(w.at(slot));
    };
    // As in a run with `WINMAC_SLOT_DIRECT=1`.
    let straight = |make: &dyn Fn()| {
        let before = direct::FORCED.replace(Some(true));
        make();
        direct::FORCED.set(before);
    };
    let ways: [(&str, &dyn Fn(u32)); 7] = [
        ("a list that closes", &|_| late(sync_closing)),
        ("a submission", &|_| late(sync_heaps)),
        ("a draw", &|first| late(|| w.twin.sync_indices(&mut [0, 1, 2].map(|k| (first + k, w.at(first + k)))))),
        ("one pass", &|first| w.twin.bulk_ranges(&[(first, first + 3)], w.start, STEP)),
        ("slot by slot", &|first| w.twin.sync_ranges_each(&[(first, first + 3)], w.start, STEP)),
        ("a call of ours", &|first| (first..first + 3).for_each(|slot| w.twin.mirror(slot, w.at(slot)))),
        ("straight from the records", &|first| straight(&|| w.twin.sync_ranges_each(&[(first, first + 3)], w.start, STEP))),
    ];
    for (k, (way, make)) in (0u32..).zip(ways) {
        let (first, base) = (8 * k, 0x2000 * u64::from(k));
        let views = [
            (base + 0x100, false, View::Constant(w.block + base + 0x100, 0x300)),
            (base + 0x800, false, raw(base + 0x800, false)),
            (base + 0x1000, true, raw(base + 0x1000, true)),
        ];
        (first..).zip(&views).for_each(|(slot, (_, _, view))| store(slot, view));
        let before = given::changed();
        make(first);
        assert_eq!(given::changed(), before, "{way}: one address alone needs nothing");
        for (slot, &(at, writes, _)) in (first as usize..).zip(&views) {
            assert_eq!(w.twin.peek(slot).expect("a slot").0.gpu, own + at, "{way}: slot {slot}");
            let noted = [at - 1, at, at + 0x100, at + 0x2ff, at + 0x300].map(|at| given::seen(own + at));
            assert_eq!(noted, [false, true, true, true, false], "{way}: slot {slot}");
            // Reading through the other address matters where the view writes, writing in any case.
            given::mark(other + at + 0x2ff, 1, Use::View);
            assert_eq!(given::clash(own + at + 0x200, 0x100), writes, "{way}: slot {slot}");
            given::mark(other + at + 0x100, 1, Use::To);
            assert!(given::clash(own + at + 0x100, 0x100) && !given::clash(own + at, 0x100), "{way}: slot {slot}");
        }
        // The slots are looked through: they have these addresses, and none has the other one, which a copy was given as well.
        given::look(|name| {
            each_buffer_view(name);
            true
        });
        assert!(views.iter().all(|v| given::clash(own + v.0 + 0x100, 0x100) && !given::clash(own + v.0 + 0x200, 0x100)), "{way}");
        // Were they in none, their marks would go. The same views in other slots, from what is kept of them, bring them back.
        given::look(|_| true);
        assert!(views.iter().all(|v| !given::seen(own + v.0 + 0x100) && !given::clash(own + v.0, 0x300)), "{way}");
        (first + 4..).zip(&views).for_each(|(slot, (_, _, view))| store(slot, view));
        make(first + 4);
        for (slot, (at, ..)) in (first as usize + 4..).zip(&views) {
            assert_eq!(w.twin.peek(slot).expect("a slot").0.gpu, own + at, "{way}: slot {slot}");
            assert!(given::seen(own + at + 0x100) && given::clash(own + at + 0x100, 0x100), "{way}: slot {slot}");
        }
    }
    // A constant view whose record alone says all of it (`WINMAC_BUFFER_CACHE_CONST_DIRECT=1`).
    let [i, generation] = inline::words(&View::Constant(w.block + 0xe000, 0x300), true).expect("named whole");
    assert_eq!(try_const_direct(i, generation).expect("wrapped").2.entry.gpu, own + 0xe000);
    assert_eq!([0xdfff, 0xe000, 0xe2ff, 0xe300].map(|at| given::seen(own + at)), [false, true, true, false]);
    // What a list said of its barriers does not count any more if a slot made as it closes brings the second address.
    given::mark(other + 0xf000, 0x100, Use::ViewWrites);
    let said = given::changed();
    store(100, &View::Constant(w.block + 0xf000, 0x100));
    late(sync_closing);
    assert!(given::changed() != said && given::clash(own + 0xf000, 0x100));
    given::shown_once(778);
    release(w.heap);
}

/// The title stores, calls of ours write and copy, into some slots right after a store of the title's, draws pass slots by, three
/// lists close at a time and one submission comes after the other: what was written before a submission began is there after it.
/// No draw finds a slot nobody told of.
#[test]
fn a_submission_leaves_no_slot_as_it_was_whoever_closes_meanwhile() {
    let Some(w) = World::new("a_submission_leaves_no_slot_as_it_was_whoever_closes_meanwhile") else { return };
    let _alone = w.alone();
    fn next(seed: &mut u64, n: u32) -> u32 {
        *seed = seed.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
        (*seed >> 33) as u32 % n
    }
    (0..SLOTS).for_each(|slot| w.store(slot, slot % 200));
    late(sync_heaps);
    // Of each slot: its writes begun, those that ended, and the view last written.
    let slots: Vec<[AtomicU32; 3]> = (0..SLOTS).map(|_| [const { AtomicU32::new(0) }; 3]).collect();
    // Views `view` and the ones after it go into `n` slots from `first` on by `write`.
    let written = |first: u32, n: u32, view: u32, write: &dyn Fn()| {
        let of = |k: usize| slots[first as usize..(first + n) as usize].iter().map(move |slot| &slot[k]);
        of(0).for_each(|begun| _ = begun.fetch_add(1, Ordering::SeqCst));
        write();
        of(2).zip(view..).for_each(|(last, view)| last.store(view, Ordering::SeqCst));
        of(1).for_each(|ended| _ = ended.fetch_add(1, Ordering::SeqCst));
    };
    // Records of the title's in no heap: number `k` is of view `k`.
    let own: Vec<[u32; 8]> = (0..250).map(|k| std::array::from_fn(|i| words(&w.view(k)).get(i).copied().unwrap_or(0))).collect();
    // A draw comes after the stores it needs: no store is between its record and its mark while one looks.
    let storing = std::sync::RwLock::new(());
    let (done, passed, untold) = (AtomicBool::new(false), AtomicU32::new(0), SEEN[SEEN_UNTOLD].load(Ordering::Relaxed));
    let going = || !done.load(Ordering::Relaxed);
    let (submissions, looked_at, lost) = std::thread::scope(|s| {
        // The title's stores: slots 0 to 511.
        s.spawn(|| {
            let mut seed = 3;
            while going() {
                let (first, n, view) = (next(&mut seed, 480), 1 + next(&mut seed, 32), next(&mut seed, 200));
                let _storing = storing.write().unwrap();
                written(first, n, view, &|| (0..n).for_each(|k| w.store(first + k, view + k)));
            }
        });
        // Calls of ours: slots 512 to 1023.
        s.spawn(|| {
            late(|| {
                let mut seed = 5;
                while going() {
                    let (first, n, view) = (512 + next(&mut seed, 480), 1 + next(&mut seed, 32), next(&mut seed, 200));
                    match next(&mut seed, 4) {
                        0 => written(first, 1, view, &|| record(w.at(first), w.view(view))),
                        1 => written(first, n, view, &|| copy_simple(NOBODY, n, w.at(first), &raw const own[view as usize] as u64, VIEWS_KIND)),
                        // Slots 512 to 711 mostly show view 0 to 199: the title stores another, and the call writes that back.
                        _ => {
                            let home = view.min(200 - n);
                            written(512 + home, n, home, &|| {
                                {
                                    let _storing = storing.write().unwrap();
                                    (0..n).for_each(|k| w.store(512 + home + k, 200 + k));
                                }
                                copy_simple(NOBODY, n, w.at(512 + home), &raw const own[home as usize] as u64, VIEWS_KIND);
                            });
                        }
                    }
                }
            });
        });
        for seed in [11, 12] {
            let (w, storing, going, passed) = (&w, &storing, &going, &passed);
            s.spawn(move || {
                late(|| {
                    let mut seed = seed;
                    while going() {
                        let _storing = storing.read().unwrap();
                        for _ in 0..64 {
                            let slot = next(&mut seed, SLOTS);
                            if w.twin.left(super::late(), w.start, slot, w.at(slot)) {
                                passed.fetch_add(1, Ordering::Relaxed);
                            } else if w.twin.needs_mirror(slot, w.at(slot)) {
                                // (`record` writes no inline view without `WINMAC_VIEW_INLINE`: one that no draw passes by.)
                                w.twin.sync_indices(&mut [(slot, w.at(slot))]);
                            }
                        }
                    }
                });
            });
        }
        for _ in 0..3 {
            s.spawn(|| {
                late(|| {
                    while going() {
                        sync_closing();
                    }
                });
            });
        }
        let (begin, mut submissions, mut looked_at, mut lost) = (Instant::now(), 0, 0, None);
        while lost.is_none() && begin.elapsed() < Duration::from_millis(400) {
            crate::frame::advance_for_test();
            // Slots nobody writes now, by the number of their writes.
            let before: Vec<Option<u32>> = slots
                .iter()
                .map(|[begun, ended, _]| Some(ended.load(Ordering::SeqCst)).filter(|&n| n != 0 && begun.load(Ordering::SeqCst) == n))
                .collect();
            late(sync_heaps);
            submissions += 1;
            for (slot, n) in (0..).zip(before) {
                let [begun, _, last] = &slots[slot as usize];
                let view = last.load(Ordering::SeqCst);
                let shown = w.shows(slot, view);
                // (One written again meanwhile says nothing.)
                if Some(begun.load(Ordering::SeqCst)) == n {
                    looked_at += 1;
                    if !shown {
                        lost.get_or_insert((submissions, slot, view));
                    }
                }
            }
        }
        done.store(true, Ordering::Relaxed);
        (submissions, looked_at, lost)
    });
    println!("{submissions} submissions, {looked_at} slots looked at after them");
    let given_up = GAVE_UP.swap(false, Ordering::Relaxed);
    WHOLE_LOOKS.store(0, Ordering::Relaxed);
    assert_eq!(lost, None, "the submission, the slot and its view");
    assert!(submissions > 10 && looked_at > 1000 && passed.into_inner() > 1000);
    assert_eq!((given_up, SEEN[SEEN_UNTOLD].load(Ordering::Relaxed) - untold), (false, 0), "slots nothing told of");
    release(w.heap);
}
