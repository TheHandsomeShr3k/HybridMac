//! mac (`WINMAC_HEAP_ARENAS=1`, off unless set): tells the allocator of our own code (mimalloc, feature `mimalloc`) that
//! the process is up, and when a thread ends.
//!
//! mimalloc hears of both from callbacks it puts into the image's list of thread callbacks. It asks for the place with
//! `#pragma data_seg`, which the compiler of our cross build reads only with `-fms-extensions`: the callbacks lie in
//! read-only data and nobody calls them, so the allocator takes the whole run for the start of the process. In that state
//! it sets up no arenas. Every page of its heap and every block above 512 KiB is a `VirtualAlloc` of its own and goes back
//! with `VirtualFree` as soon as it is empty, so that the next one is made of fresh pages again. Each look at one of its
//! settings searches the environment, and what a thread held that has ended stays, with the blocks others free later.
//!
//! Told of both, it takes its pages from an arena and gives back what nobody used for a second (`MIMALLOC_PURGE_DELAY`, in
//! milliseconds, means something only then). No block changes its content or its alignment.

use std::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

// The crate brings the library these functions are in.
use mimalloc as _;
use windows_sys::Win32::System::Memory::{MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};

unsafe extern "C" {
    /// What mimalloc's own callback calls as the process starts (`init.c`).
    fn _mi_auto_process_init();
    /// Gives up the calling thread's heap: its empty pages go back, the others to whoever frees or needs them.
    fn mi_thread_done();
    /// Makes an arena of memory that is there already.
    fn mi_manage_os_memory_ex(
        start: *mut c_void,
        size: usize,
        committed: bool,
        pinned: bool,
        zero: bool,
        numa_node: c_int,
        exclusive: bool,
        arena: *mut *mut c_void,
    ) -> bool;
}

/// The arena's address space, more than our blocks ever take: only what is used of it is memory.
const ROOM: usize = 8 << 30;
/// Where it may begin. Left to itself the allocator has the lowest free gigabyte, and there `WINMAC_TITLE_LOW` puts the
/// title's images. Up here lies nothing of the title's or Metal's (below 1 TiB) and none of our views (from 2 TiB on).
const PLACES: std::ops::Range<usize> = 7 << 40..8 << 40;

static ON: AtomicBool = AtomicBool::new(false);

/// Reads the switch: called early in `main`, before another thread starts.
pub fn start() {
    if crate::switch::on("WINMAC_HEAP_ARENAS") {
        match told() {
            Some(at) => println!(
                "our heap       keeps its empty pages for a second, from {at:#x} on, and hears of threads that end (WINMAC_HEAP_ARENAS=1)"
            ),
            None => println!("our heap       as without WINMAC_HEAP_ARENAS=1: no address space for it"),
        }
    }
}

/// Where the arena begins; `None` if there is no place for it, and nothing has changed.
fn told() -> Option<usize> {
    // SAFETY: reserves free address space at a hint, or fails.
    let reserve = |at: usize| unsafe { VirtualAlloc(at as *const c_void, ROOM, MEM_RESERVE, PAGE_READWRITE) };
    let room = PLACES.step_by(ROOM).map(reserve).find(|room| !room.is_null())?;
    // SAFETY: the range just reserved, which is nobody else's, for good.
    if !unsafe { mi_manage_os_memory_ex(room, ROOM, false, false, true, -1, false, std::ptr::null_mut()) } {
        // SAFETY: as above; the allocator did not take it.
        unsafe { VirtualFree(room, 0, MEM_RELEASE) };
        return None;
    }
    // SAFETY: on the main thread, which made the allocator's first heap; what it does twice by then it does once only.
    unsafe { _mi_auto_process_init() };
    ON.store(true, Relaxed);
    Some(room as usize)
}

/// Runs after the thread's Rust destructors and the title's own callbacks (`.CRT$XLAV`).
#[used]
#[unsafe(link_section = ".CRT$XLY")]
static ON_THREAD: unsafe extern "system" fn(*mut c_void, u32, *mut c_void) = on_thread;

unsafe extern "system" fn on_thread(_: *mut c_void, reason: u32, _: *mut c_void) {
    const DLL_THREAD_DETACH: u32 = 3;
    if reason == DLL_THREAD_DETACH && ON.load(Relaxed) {
        // SAFETY: the thread runs nothing of ours after this; one that never allocated has nothing to give up.
        unsafe { mi_thread_done() };
    }
}

#[cfg(test)]
mod tests {
    use std::alloc::{GlobalAlloc, Layout};
    use std::ffi::{CStr, c_char};

    use mimalloc::MiMalloc;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_FREE, MEMORY_BASIC_INFORMATION, VirtualQuery};

    /// Where a block of a megabyte was, and the state of its memory once it was given back.
    fn after_free() -> (usize, u32) {
        let layout = Layout::from_size_align(1 << 20, 16).unwrap();
        // SAFETY: the block is written within its size and freed once; afterwards only its address is asked about.
        unsafe {
            let block = MiMalloc.alloc_zeroed(layout);
            assert!(!block.is_null());
            assert!((0..layout.size()).step_by(4096).all(|i| block.add(i).read() == 0));
            block.write_bytes(7, layout.size());
            MiMalloc.dealloc(block, layout);
            let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            assert_ne!(VirtualQuery(block.cast(), &mut info, size_of_val(&info)), 0);
            (block as usize, info.State)
        }
    }

    /// The allocator's own count of threads with a heap.
    fn heaps() -> i64 {
        unsafe extern "C" {
            fn mi_stats_get_json(size: usize, buffer: *mut c_char) -> *mut c_char;
        }
        let mut text = vec![0u8; 1 << 16];
        // SAFETY: the buffer and its size; the text ends in a zero.
        unsafe { mi_stats_get_json(text.len(), text.as_mut_ptr().cast()) };
        let text = CStr::from_bytes_until_nul(&text).unwrap().to_str().unwrap();
        let entry = text.split("\"threads\"").nth(1).unwrap();
        let count = entry.split("\"current\":").nth(1).unwrap().trim_start();
        count[..count.find(|c: char| c != '-' && !c.is_ascii_digit()).unwrap()].parse().unwrap()
    }

    /// Threads that each make a block and end, and whose block this one frees.
    fn threads_that_end(n: usize) {
        let layout = Layout::from_size_align(5000, 16).unwrap();
        for _ in 0..n {
            // SAFETY: a block of its own, handed over as its address and freed once.
            unsafe {
                let block = std::thread::spawn(move || MiMalloc.alloc(layout) as usize).join().unwrap();
                MiMalloc.dealloc(block as *mut u8, layout);
            }
        }
    }

    /// One test, as what is told cannot be taken back. Other tests' threads come and go, and take memory, meanwhile.
    #[test]
    fn an_allocator_told_of_the_start_keeps_blocks_and_drops_the_heaps_of_ended_threads() {
        assert!((0..5).any(|_| after_free().1 == MEM_FREE), "untold, a block goes back to the system at once");
        let before = heaps();
        threads_that_end(8);
        assert!(heaps() >= before + 8, "untold, the heap of an ended thread stays");
        let room = super::told().unwrap();
        assert!(super::PLACES.contains(&room));
        for _ in 0..5 {
            let (at, state) = after_free();
            assert_eq!(state, MEM_COMMIT, "a block given back is kept for the next");
            assert!((room..room + super::ROOM).contains(&at), "{at:#x} is where the title's images go");
        }
        let before = heaps();
        threads_that_end(64);
        assert!(heaps() < before + 32, "an ended thread has no heap left");
    }
}
