//! BCPack in native code (`WINMAC_KERNE`) into memory the GPU side's page
//! watch guards. A byte the watch does not hear of is a texture that keeps
//! showing what was there before, so these go the way of a request
//! (`into_destination`) with the watch's own guards on the pages, and compare
//! what a texture's copy would hold with the memory.
//!
//! The streams are those of tools/macos/kerne/pruefung (`WINMAC_KERNE_JOBS`
//! names the file), and the watch has to be on (`WINMAC_FAULT_TRACKING=1`);
//! without either there is nothing to test. Without the library the same goes
//! through this side's decoder.
use super::*;
use winmac_formats::bcpack::{self, native_tables};
use winmac_gpu::WatchedForTests;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_READONLY, PAGE_READWRITE, VirtualAlloc, VirtualQuery,
};

/// Tests here guard and write the same few pages, one after the other.
static ALONE: Mutex<()> = Mutex::new(());

struct Stream {
    bc: u8,
    data: Vec<u8>,
    want: Vec<u8>,
}

/// Streams that decode, to at most `most` bytes each.
fn streams(most: usize, count: usize) -> Option<Vec<Stream>> {
    let Some(path) = std::env::var_os("WINMAC_KERNE_JOBS").filter(|_| winmac_gpu::fault_tracking()) else {
        eprintln!("native_writes: not tested (WINMAC_KERNE_JOBS=file and WINMAC_FAULT_TRACKING=1)");
        return None;
    };
    let file = std::fs::read(path).unwrap();
    let (mut rest, mut out) = (&file[..], Vec::new());
    while let Some((head, after)) = rest.split_first_chunk::<13>()
        && out.len() < count
    {
        let word = |i: usize| u32::from_le_bytes(head[i..i + 4].try_into().unwrap()) as usize;
        let (data, after) = after.split_at(word(9));
        rest = after;
        let (bc, len) = (word(1) as u8, word(5));
        if head[0] == 8 && (1..=most).contains(&len) {
            let mut want = vec![0; len];
            if bcpack::decode(bc, data, &mut want, native_tables()).is_ok() {
                out.push(Stream { bc, data: data.to_vec(), want });
            }
        }
    }
    assert!(!out.is_empty());
    Some(out)
}

/// Unpacks as a request to `destination` does it. Whether native code wrote it.
fn unpack(s: &Stream, options: u64, destination: *mut c_void, page_offset: u64) -> bool {
    let request = Request {
        options: options | u64::from(s.bc) << 1,
        destination,
        page_offset,
        destination_size: s.want.len() as u32,
        source: s.data.as_ptr().cast(),
        offset: 0,
        source_size: s.data.len() as u32,
        intermediate_size: 0,
        tag: 0,
        name: std::ptr::null(),
    };
    let mut native = false;
    let done = into_destination(&request, s.want.len(), false, |out| {
        native = crate::kerne::kernels().is_some_and(|k| k.bc_unpack(s.bc, &s.data, out).is_ok());
        if !native {
            crate::kerne::bcpack_decode(s.bc, &s.data, out, native_tables()).unwrap();
        }
        Ok(out.len())
    });
    assert_eq!(done, Ok(()));
    native
}

/// Memory as the title's pools are, for the process's life.
fn pool(pages: usize) -> usize {
    const MEM_WRITE_WATCH: u32 = 0x20_0000;
    // SAFETY: a fresh allocation.
    let at = unsafe {
        VirtualAlloc(std::ptr::null(), pages * PAGE, MEM_RESERVE | MEM_COMMIT | MEM_WRITE_WATCH, PAGE_READWRITE)
    } as usize;
    assert!(at != 0 && at.is_multiple_of(PAGE));
    at
}

/// Bytes at `at`, whoever writes them meanwhile.
fn bytes(at: usize, len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    // SAFETY: committed memory of the test's, and room for it.
    unsafe {
        std::ptr::copy_nonoverlapping(at as *const u8, out.as_mut_ptr(), len);
        out.set_len(len);
    }
    out
}

/// Whether every page of `[at, at + len)` is write-protected.
fn guarded(at: usize, len: usize) -> bool {
    let mut p = at;
    while p < at + len {
        // SAFETY: plain data filled in by the query.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a valid out pointer of the right size.
        unsafe { VirtualQuery(p as *const _, &mut info, size_of_val(&info)) };
        if info.Protect != PAGE_READONLY {
            return false;
        }
        p = info.BaseAddress as usize + info.RegionSize;
    }
    true
}

/// A texture over `[at, at + len)`: the watch, and the copy it keeps right.
struct Texture {
    at: usize,
    watch: WatchedForTests,
    copy: Vec<u8>,
}

impl Texture {
    fn new(at: usize, len: usize) -> Texture {
        let mut t = Texture { at, watch: WatchedForTests::new(at, len).expect("guarded memory"), copy: vec![0; len] };
        t.refresh();
        t
    }

    /// Copies what was written since the last time, which it returns.
    fn refresh(&mut self) -> Vec<(usize, usize)> {
        let written = self.watch.take(self.at, self.copy.len());
        for &(a, b) in &written {
            self.copy[a - self.at..b - self.at].copy_from_slice(&bytes(a, b - a));
        }
        written
    }

    fn is_right(&self) -> bool {
        self.copy == bytes(self.at, self.copy.len())
    }
}

#[test]
fn what_native_code_writes_to_guarded_pages_is_seen() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(streams) = streams(6 * PAGE, 400) else { return };
    let kernels = crate::kerne::kernels();
    const PAGES: usize = 8;
    let mut texture = Texture::new(pool(PAGES), PAGES * PAGE);
    let (mut native, mut refused, mut pages) = (0, 0, 0);
    for (i, s) in streams.iter().enumerate() {
        let len = s.want.len();
        let at = texture.at + i * 7919 % (PAGES * PAGE - len);
        let block = |p: usize| p / PAGE * PAGE;
        let held = (block(at), block(at + len - 1) + PAGE - block(at));
        assert!(guarded(held.0, held.1), "stream {i}: just taken, so guarded");
        pages += held.1 / PAGE;
        if i % 4 == 0 {
            if let Some(k) = kernels {
                // Not opened first: the call comes back without a result and
                // the pages stay shut, with what they held.
                // SAFETY: the test's own memory.
                let out = unsafe { std::slice::from_raw_parts_mut(at as *mut u8, len) };
                assert!(k.bc_unpack(s.bc, &s.data, out).is_err(), "stream {i}");
                assert!(guarded(held.0, held.1) && texture.is_right(), "stream {i}");
                refused += 1;
            }
            // SAFETY: as above.
            let out = unsafe { std::slice::from_raw_parts_mut(at as *mut u8, len) };
            crate::kerne::bcpack_decode(s.bc, &s.data, out, native_tables()).unwrap();
        } else {
            native += usize::from(unpack(s, 0, at as *mut c_void, 0));
        }
        assert!(bytes(at, len) == s.want, "stream {i}");
        let written = texture.refresh();
        let mut seen = at;
        for (a, b) in written {
            if a <= seen {
                seen = seen.max(b);
            }
        }
        assert!(seen >= at + len, "stream {i}: written up to {:#x}, seen up to {seen:#x}", at + len);
        assert!(texture.is_right(), "stream {i}");
    }
    let requests = streams.len() - streams.len().div_ceil(4);
    assert_eq!(native, if kernels.is_some() { requests } else { 0 });
    eprintln!(
        "native_writes: {} streams into {pages} guarded pages, {native} by native code, {refused} refused as they were shut; every byte seen",
        streams.len()
    );
}

/// As in the title: two DirectStorage threads unpack, the title writes to the
/// same pages beside them, and the GPU side looks at them, which guards them
/// again, as fast as it can.
#[test]
fn nothing_is_lost_while_the_pages_are_guarded_again() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(streams) = streams(3 * PAGE, 200) else { return };
    let (streams, kernels) = (&streams, crate::kerne::kernels());
    const PART: usize = 4 * PAGE;
    const ROUNDS: usize = 40;
    let at = pool(8);
    let mut texture = Texture::new(at, 2 * PART);
    let (mut native, mut looks, mut runs, mut stores) = (0, 0, 0, 0u64);
    for round in 0..ROUNDS {
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let done = &done;
            let texture = &mut texture;
            let gpu = scope.spawn(move || {
                let (mut looks, mut runs) = (0, 0);
                while !done.load(Ordering::Acquire) {
                    runs += texture.refresh().len();
                    looks += 1;
                }
                (looks, runs)
            });
            // The first 64 bytes of both parts, which no stream gets.
            let title = scope.spawn(move || {
                let mut n = 0u64;
                while !done.load(Ordering::Acquire) {
                    for part in [at, at + PART] {
                        // SAFETY: the test's own memory; stores to its
                        // guarded pages go to the watch's handler.
                        unsafe { ((part + n as usize % 8 * 8) as *mut u64).write_volatile(n) };
                    }
                    n += 1;
                }
                n
            });
            let threads = [0, 1].map(|part| {
                scope.spawn(move || {
                    let mut native = 0;
                    for i in 0..10 {
                        let s = &streams[(round * 20 + i * 2 + part) % streams.len()];
                        let to = at + part * PART + 64 + i * 4099 % (PART - 64 - s.want.len());
                        native += usize::from(unpack(s, 0, to as *mut c_void, 0));
                        assert!(bytes(to, s.want.len()) == s.want, "round {round}, part {part}, stream {i}");
                    }
                    native
                })
            });
            native += threads.map(|t| t.join().unwrap()).iter().sum::<usize>();
            done.store(true, Ordering::Release);
            let (n, r) = gpu.join().unwrap();
            looks += n;
            runs += r;
            stores += title.join().unwrap();
        });
        texture.refresh();
        assert!(texture.is_right(), "round {round}: a write was not seen");
    }
    // One refused would be a page that was shut while it was written.
    assert_eq!(native, if kernels.is_some() { ROUNDS * 20 } else { 0 });
    eprintln!("native_writes: {} requests, {native} by native code, {stores} stores of the title's, {looks} looks with {runs} runs; none lost", ROUNDS * 20);
}

/// A request to physical pages: written through a view of our own, which the
/// watch does not guard, and told to it.
#[test]
fn what_native_code_writes_to_physical_pages_is_seen() {
    use crate::modules::xmem;
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    const PAGES: usize = 8;
    let Some(streams) = streams(6 * PAGE, 200) else { return };
    let (mut numbers, mut n) = ([0usize; PAGES], PAGES);
    assert_eq!(xmem::XMemAllocatePhysicalPages(0, &mut n, numbers.as_mut_ptr()), 1);
    let at = xmem::XMemVirtualAlloc(std::ptr::null_mut(), PAGES * PAGE, 0x2000 | 0x2040_0000, 0, 0x04);
    assert_eq!(xmem::XMemMapPhysicalPages(at, PAGES, numbers.as_ptr()), at);
    let at = at as usize;
    let mut texture = Texture::new(at, PAGES * PAGE);
    let mut native = 0;
    for (i, s) in streams.iter().enumerate() {
        let len = s.want.len();
        let offset = i * 7919 % (PAGES * PAGE - len);
        assert!(guarded(at + offset, len), "stream {i}: just taken, so guarded");
        let list = numbers[offset / PAGE..].as_ptr();
        native += usize::from(unpack(s, PAGE_DESTINATION, list.cast_mut().cast(), (offset % PAGE) as u64));
        assert!(bytes(at + offset, len) == s.want, "stream {i}");
        texture.refresh();
        assert!(texture.is_right(), "stream {i}: a write was not seen");
    }
    assert_eq!(native, if crate::kerne::kernels().is_some() { streams.len() } else { 0 });
    eprintln!("native_writes: {} streams to physical pages, {native} by native code; every byte seen", streams.len());
}
