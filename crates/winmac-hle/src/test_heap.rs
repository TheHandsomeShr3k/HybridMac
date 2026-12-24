//! For tests: how many blocks a thread takes from the heap. All threads of the title share the heap's locks, and an
//! audio thread that waits for one there, or for the system to give memory, is late with its sound.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counted;

#[global_allocator]
static HEAP: Counted = Counted;

/// A block from this size on is large: the Wine heap hands those out under one lock.
const LARGE: usize = 1 << 10;

thread_local! {
    /// Blocks this thread has asked for, and the large ones of them.
    static TAKEN: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

fn count(size: usize) {
    TAKEN.set((TAKEN.get().0 + 1, TAKEN.get().1 + u64::from(size >= LARGE)));
}

// SAFETY: every call goes to the system's allocator as it came.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: the caller's layout.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: as above.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size);
        // SAFETY: a block of ours, which is the system's.
        unsafe { System.realloc(block, layout, size) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // SAFETY: as above.
        unsafe { System.dealloc(block, layout) }
    }
}

/// How many blocks this thread takes in `f`: all of them, and the large ones.
pub(crate) fn taken(f: impl FnOnce()) -> (u64, u64) {
    let before = TAKEN.get();
    f();
    let after = TAKEN.get();
    (after.0 - before.0, after.1 - before.1)
}

#[test]
fn blocks_are_counted() {
    let block = |n: usize| drop(std::hint::black_box(Vec::<u8>::with_capacity(n)));
    assert_eq!(taken(|| ()), (0, 0));
    assert_eq!(taken(|| (block(10), block(LARGE), block(LARGE - 1)).0), (3, 1));
}
