//! Static TLS of an executable mapped as a DLL.
//!
//! An exe always gets TLS index 0, so title code reaches its thread-local
//! block as `mov r64, gs:[0x58]` (the thread's TLS array) followed by
//! `[r64]`, without reading `_tls_index`. Mapped as a DLL, the image gets
//! another index. Every such load is turned into a call to a thunk that
//! yields `&array[index]` instead, and the image's `_tls_index` (which CRT
//! code does read, and adds to the array pointer) is set to 0.
//!
//! mac: with `WINMAC_TLS_DIRECT=1` (off by default) the loads stay loads
//! and only read another word: `mov r64, gs:[0x17F8]`, as long as the
//! instruction it takes the place of. On macOS the gs base of a Wine
//! thread is not its TEB but the 768 words macOS keeps for the thread
//! (`pthread_getspecific`), in which Wine keeps copies of the three TEB
//! fields Windows code reads through gs (0x30, 0x58, 0x60). The last of
//! those words, which `pthread_key_create` would hand out last (it starts
//! near 256), holds what the thunk would yield, `&array[index]`; each
//! thread gets it before it runs any title code ([`thread_started`]), and
//! the ones there already when the image is mapped get it then ([`direct`]).
//! The title has some 53,000 of these loads. Under Rosetta the call and the
//! return cost about 0.5 ns each time in a small loop and about 4 ns where
//! thousands of different loads take turns (measured, `tests::time`).

use std::ffi::c_void;

use anyhow::{Result, bail};
use winmac_pe::ImageInfo;
use winmac_pe::layout::section_flags;
use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_READWRITE,
    VirtualAlloc, VirtualProtect,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const TLS64_ADDRESS_OF_INDEX: usize = 16;
/// `mov r64, gs:[0x58]` is `65 REX 8B ModRM 25 58 00 00 00`.
const LOAD_LEN: usize = 9;
const THUNK_SIZE: usize = 32;

/// The TLS index the OS gave the title's image (`u32::MAX`: none yet).
/// For `crate::replay` and the recording threads it adds.
static TITLE_INDEX: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(u32::MAX);

/// The slot of the thread's TLS array that holds the title's static TLS
/// block (`gs:[0x58]` then `[index]`): what the title's `[gs:58h][0]`
/// reads once its loads are redirected. `None` before the image is mapped,
/// or if it has no static TLS.
pub fn title_tls_index() -> Option<u32> {
    let index = TITLE_INDEX.load(std::sync::atomic::Ordering::Relaxed);
    (index != u32::MAX).then_some(index)
}

/// Where the title's loads read with `WINMAC_TLS_DIRECT=1`, from the gs
/// base: the last of the thread's words, `pthread` key 767.
const DIRECT: u32 = 767 * 8;

/// The title's TLS index while its loads read [`DIRECT`]; 0: they do not
/// (0 is our own exe's index, never a mapped image's).
static DIRECT_INDEX: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Loads made to read [`DIRECT`], for the start-up report.
static DIRECT_LOADS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// `WINMAC_TLS_DIRECT=1`: what became of it, for the start-up report.
/// `None` without the switch; `Some(0)`: asked for, but the loads go
/// through the thunks as without it (not Wine on macOS).
pub fn direct_loads() -> Option<usize> {
    wanted().then(|| DIRECT_LOADS.load(std::sync::atomic::Ordering::Relaxed))
}

fn wanted() -> bool {
    std::env::var("WINMAC_TLS_DIRECT").as_deref() == Ok("1")
}

/// First on every thread that starts (`crate::threads`), before it runs any
/// title code: its [`DIRECT`] word, if the title's loads read it.
#[inline]
pub(crate) fn thread_started() {
    let index = DIRECT_INDEX.load(std::sync::atomic::Ordering::SeqCst);
    if index != 0 {
        // SAFETY: `direct` found this process's gs bases to be macOS's
        // thread words, 768 of them; the array is this thread's own.
        unsafe {
            #[cfg(target_arch = "arm64ec")]
            std::arch::asm!(
                "ldr {array}, [x18, #0x58]",
                "add {array}, {array}, {index}, lsl #3",
                "str {array}, [x18, #{at}]",
                array = out(reg) _,
                index = in(reg) u64::from(index),
                at = const DIRECT,
                options(nostack, preserves_flags)
            );
            #[cfg(target_arch = "x86_64")]
            std::arch::asm!(
                "mov {array}, gs:[0x58]",
                "lea {array}, [{array} + {index} * 8]",
                "mov gs:[{at}], {array}",
                array = out(reg) _,
                index = in(reg) u64::from(index),
                at = const DIRECT,
                options(nostack, preserves_flags)
            );
        }
    }
}

/// Offsets in the TEB: its own address, the thread's TLS array, and the
/// word in which Wine on macOS notes the thread's gs base (`Instrumentation[0]`,
/// "macOS-specific hack": `alloc_tls_slot` finds other threads' words with it).
const TEB_SELF: usize = 0x30;
const TEB_TLS: usize = 0x58;
const TEB_GS_BASE: usize = 0x16B8;

/// Whether this is an ARM64 Wine: x86-64 code runs in Apple's CrossArchitecture
/// there, not under Rosetta.
fn arm_wine() -> bool {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    use windows_sys::Win32::System::SystemInformation::IMAGE_FILE_MACHINE_ARM64;
    use windows_sys::Win32::System::Threading::IsWow64Process2;
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let (mut process, mut native) = (0, 0);
        // SAFETY: the pseudo handle of this process and two out values; ntdll
        // is always loaded and the names end with a NUL.
        unsafe {
            IsWow64Process2(GetCurrentProcess(), &mut process, &mut native) != 0
                && native == IMAGE_FILE_MACHINE_ARM64
                && GetProcAddress(GetModuleHandleA(c"ntdll.dll".as_ptr().cast()), c"wine_get_version".as_ptr().cast()).is_some()
        }
    })
}

/// A word of this process's memory; an error, not a fault, where none is.
fn word_at(address: usize) -> Result<usize, &'static str> {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut word = 0usize;
    // SAFETY: the system copies the eight bytes, or says that it cannot.
    let read = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            address as *const c_void,
            (&raw mut word).cast(),
            size_of::<usize>(),
            std::ptr::null_mut(),
        )
    };
    if read == 0 { Err("a thread's words cannot be read") } else { Ok(word) }
}

/// The words of the thread whose TEB is at `teb` and its TLS array, if the
/// TEB says where the words are and they are what Wine on macOS makes them;
/// `Ok(None)` for a thread that has no TLS array yet or no longer (it runs
/// no title code now, and one that starts takes its word itself).
fn words_of(teb: usize) -> Result<Option<(usize, usize)>, &'static str> {
    let array = word_at(teb + TEB_TLS)?;
    if array == 0 {
        return Ok(None);
    }
    let mut base = word_at(teb + TEB_GS_BASE)?;
    if (base == 0 || base == teb) && arm_wine() {
        // gs is the TEB itself there, as on Windows. What lies DIRECT bytes on is then `TxnScopeExitCallback`,
        // which Wine never uses and starts every thread with as 0.
        base = teb;
    } else if base == 0 || base == teb || base % 8 != 0 {
        return Err("a thread's gs base is not noted in its TEB");
    }
    if word_at(base + TEB_SELF)? != teb || word_at(base + TEB_TLS)? != array {
        return Err("a thread's words do not hold Wine's copies of its TEB's");
    }
    Ok(Some((base, array)))
}

/// Gives every thread there is its [`DIRECT`] word for the title's `index`
/// and has the ones that start from now on take it ([`thread_started`]).
/// An error (and nothing is different then): the loads must go through the thunks.
fn direct(index: u32) -> Result<usize, &'static str> {
    use std::sync::atomic::Ordering::SeqCst;
    if index == 0 {
        return Err("the image has our own TLS index");
    }
    // No thread starts, ends or gets another TLS array meanwhile.
    let _lock = LoaderLock::take().ok_or("the loader lock cannot be taken")?;
    let own: usize;
    // SAFETY: reads the TEB's own address.
    #[cfg(target_arch = "x86_64")]
    unsafe { std::arch::asm!("mov {}, gs:[0x30]", out(reg) own, options(nostack, readonly, preserves_flags)) };
    // SAFETY: as above.
    #[cfg(target_arch = "arm64ec")]
    unsafe { std::arch::asm!("ldr {}, [x18, #0x30]", out(reg) own, options(nostack, readonly, preserves_flags)) };
    // This thread first: what it writes through gs must be there through
    // the base its TEB names, in the word nobody uses.
    let (base, array) = words_of(own)?.ok_or("this thread has no TLS array")?;
    let mine = array + index as usize * 8;
    let word = (base + DIRECT as usize) as *mut usize;
    let was = word_at(word as usize)?;
    if was != 0 && was != mine {
        return Err("the thread word is in use");
    }
    let probe = was ^ 0x5A5A_0000_5A5A_0008;
    let seen: usize;
    // SAFETY: this thread's word, put back right after.
    #[cfg(target_arch = "x86_64")]
    unsafe {
        std::arch::asm!("mov gs:[{at}], {probe}", at = const DIRECT, probe = in(reg) probe, options(nostack, preserves_flags));
        seen = word.read_volatile();
        std::arch::asm!("mov gs:[{at}], {was}", at = const DIRECT, was = in(reg) was, options(nostack, preserves_flags));
    }
    // SAFETY: as above.
    #[cfg(target_arch = "arm64ec")]
    unsafe {
        std::arch::asm!("str {probe}, [x18, #{at}]", at = const DIRECT, probe = in(reg) probe, options(nostack, preserves_flags));
        seen = word.read_volatile();
        std::arch::asm!("str {was}, [x18, #{at}]", at = const DIRECT, was = in(reg) was, options(nostack, preserves_flags));
    }
    if seen != probe {
        return Err("gs does not reach the words the TEB names");
    }
    let tebs = tebs()?;
    let mut found = Vec::with_capacity(tebs.len());
    for teb in tebs {
        let Some((base, array)) = words_of(teb)? else { continue };
        let word = (base + DIRECT as usize) as *mut usize;
        let value = array + index as usize * 8;
        let was = word_at(word as usize)?;
        if was != 0 && was != value {
            return Err("another thread's word is in use");
        }
        found.push((word, value));
    }
    if !found.iter().any(|&(w, _)| w == word) {
        return Err("the list of threads lacks this one");
    }
    // Before the lock goes: a thread that starts then sees it.
    DIRECT_INDEX.store(index, SeqCst);
    for &(word, value) in &found {
        // SAFETY: read a moment ago, and its thread cannot end while the
        // loader lock is held; an aligned word only the title's loads read.
        unsafe { word.write_volatile(value) };
    }
    Ok(found.len())
}

/// The TEB of every thread of this process.
fn tebs() -> Result<Vec<usize>, &'static str> {
    use windows_sys::Wdk::System::Threading::{NtQueryInformationThread, ThreadBasicInformation};
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, GetLastError, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcessId, OpenThread, THREAD_QUERY_INFORMATION};
    /// `THREAD_BASIC_INFORMATION`.
    #[repr(C)]
    #[derive(Default)]
    struct Basic {
        status: i32,
        teb: usize,
        client: [usize; 2],
        affinity: usize,
        priority: [i32; 2],
    }
    let mut out = Vec::new();
    // SAFETY: a snapshot of every thread, walked with a sized entry; a
    // query of each of ours that writes a structure of the size it is given.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return Err("no list of threads");
        }
        let process = GetCurrentProcessId();
        let mut entry = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..std::mem::zeroed() };
        let mut failed = None;
        let mut more = Thread32First(snapshot, &mut entry) != 0;
        while more && failed.is_none() {
            if entry.th32OwnerProcessID == process {
                let thread = OpenThread(THREAD_QUERY_INFORMATION, 0, entry.th32ThreadID);
                if thread.is_null() {
                    // Gone since the snapshot, or not ours to look at.
                    if GetLastError() != ERROR_INVALID_PARAMETER {
                        failed = Some("a thread cannot be opened");
                    }
                } else {
                    let mut basic = Basic::default();
                    let status = NtQueryInformationThread(
                        thread,
                        ThreadBasicInformation,
                        (&raw mut basic).cast(),
                        size_of::<Basic>() as u32,
                        std::ptr::null_mut(),
                    );
                    CloseHandle(thread);
                    if status != 0 {
                        failed = Some("a thread's TEB cannot be asked for");
                    } else if basic.teb != 0 {
                        out.push(basic.teb);
                    }
                }
            }
            more = Thread32Next(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
        failed.map_or(Ok(out), Err)
    }
}

/// The loader lock, held: thread starts and ends wait, and so does a load
/// of another module with static TLS.
struct LoaderLock(usize);

impl LoaderLock {
    fn functions() -> Option<(unsafe extern "system" fn(u32, *mut u32, *mut usize) -> i32, unsafe extern "system" fn(u32, usize) -> i32)> {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
        // SAFETY: names of the system's own module and two of its exports,
        // cast to their documented signatures.
        unsafe {
            let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
            if ntdll.is_null() {
                return None;
            }
            let take = GetProcAddress(ntdll, c"LdrLockLoaderLock".as_ptr().cast())?;
            let give = GetProcAddress(ntdll, c"LdrUnlockLoaderLock".as_ptr().cast())?;
            Some((
                std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(u32, *mut u32, *mut usize) -> i32>(take),
                std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(u32, usize) -> i32>(give),
            ))
        }
    }

    fn take() -> Option<LoaderLock> {
        let (take, _) = Self::functions()?;
        let (mut state, mut cookie) = (0u32, 0usize);
        // SAFETY: waits for the lock and writes the two.
        (unsafe { take(0, &mut state, &mut cookie) } == 0).then_some(LoaderLock(cookie))
    }
}

impl Drop for LoaderLock {
    fn drop(&mut self) {
        if let Some((_, give)) = Self::functions() {
            // SAFETY: the cookie the lock was taken with, on this thread.
            unsafe { give(0, self.0) };
        }
    }
}

/// What a load of the TLS array becomes.
#[derive(Clone, Copy)]
enum Way {
    /// `call thunks[r]; nop4`, the thunks at this address.
    Thunks(usize),
    /// `mov r64, gs:[DIRECT]`.
    Direct,
}

/// Redirects the image's TLS-array loads if the OS gave it an index other
/// than 0. Returns the number of loads patched.
///
/// # Safety
/// `base` is the image `info` describes, mapped and not yet running.
pub(crate) unsafe fn redirect(base: usize, info: &ImageInfo) -> Result<usize> {
    // SAFETY: the caller's word.
    unsafe { redirect_as(base, info, wanted()) }
}

/// [`redirect`], straight to the threads' [`DIRECT`] words if `straight`
/// and they can be had, else through thunks.
///
/// # Safety
/// As for [`redirect`].
unsafe fn redirect_as(base: usize, info: &ImageInfo, straight: bool) -> Result<usize> {
    let Some(tls) = &info.tls else { return Ok(0) };
    // SAFETY: the TLS directory and the index it points to are in the image;
    // the OS relocated the pointer and wrote the index.
    let index_at = unsafe {
        ((base + tls.directory_rva as usize + TLS64_ADDRESS_OF_INDEX) as *const usize).read()
    } as *mut u32;
    // SAFETY: as above.
    let index = unsafe { index_at.read() };
    TITLE_INDEX.store(index, std::sync::atomic::Ordering::Relaxed);
    if index == 0 {
        return Ok(0);
    }
    let mut way = None;
    if straight {
        match direct(index) {
            Ok(threads) => {
                tracing::info!(index, threads, "WINMAC_TLS_DIRECT=1: the title's TLS loads read a word of the thread's own");
                way = Some(Way::Direct);
            }
            Err(why) => tracing::warn!(index, "WINMAC_TLS_DIRECT=1: {why}; the title's TLS loads go through thunks"),
        }
    }
    let way = match way {
        Some(way) => way,
        None => Way::Thunks(thunks(near(base, info.size_of_image as usize)?, index)?),
    };
    let mut patched = 0;
    for section in info
        .sections
        .iter()
        .filter(|s| s.characteristics & section_flags::MEM_EXECUTE != 0)
    {
        let start = base + section.rva as usize;
        let len = section.virtual_size as usize;
        let mut old = 0;
        // SAFETY: the section is part of the mapped image.
        if unsafe { VirtualProtect(start as _, len, PAGE_EXECUTE_READWRITE, &mut old) } == 0 {
            bail!(
                "VirtualProtect(code) failed: {}",
                std::io::Error::last_os_error()
            );
        }
        // SAFETY: writable now, and no title code runs yet.
        let code = unsafe { std::slice::from_raw_parts_mut(start as *mut u8, len) };
        patched += patch(code, start, way);
        // SAFETY: restoring the protection we changed; flushing our own code.
        unsafe {
            VirtualProtect(start as _, len, old, &mut old);
            FlushInstructionCache(GetCurrentProcess(), start as _, len);
        }
    }
    // SAFETY: see `index_at`; `.data` is writable.
    unsafe { index_at.write(0) };
    if matches!(way, Way::Direct) {
        DIRECT_LOADS.store(patched, std::sync::atomic::Ordering::Relaxed);
    }
    tracing::info!(index, patched, "static TLS redirected");
    Ok(patched)
}

/// Rewrites each `mov r64, gs:[0x58]` in `code` (at address `at`) as
/// `call thunks[r]; nop4` (the thunks must be within 2 GiB of `code`), or
/// as the same load of the thread's [`DIRECT`] word.
fn patch(code: &mut [u8], at: usize, way: Way) -> usize {
    let mut count = 0;
    let mut i = 0;
    while i + LOAD_LEN <= code.len() {
        let c = &code[i..i + LOAD_LEN];
        let rex = c[1];
        let reg = usize::from((c[3] >> 3) & 7) | if rex & 4 != 0 { 8 } else { 0 };
        // shortcut: a byte match, not a decode. In the title all
        // 53,246 hits are instruction starts and none is missed (checked
        // against a full disassembly); decode .text if a title shows one.
        if c[0] == 0x65
            && (rex == 0x48 || rex == 0x4C)
            && c[2] == 0x8B
            && c[3] & 0xC7 == 0x04
            && c[4..] == [0x25, 0x58, 0, 0, 0]
            && reg != 4
        {
            match way {
                Way::Thunks(thunks) => {
                    let rel = (thunks + reg * THUNK_SIZE) as i64 - (at + i + 5) as i64;
                    code[i] = 0xE8;
                    code[i + 1..i + 5].copy_from_slice(&(rel as i32).to_le_bytes());
                    code[i + 5..i + 9].copy_from_slice(&[0x0F, 0x1F, 0x40, 0x00]);
                }
                // Only the displacement: the same instruction and register.
                Way::Direct => code[i + 5..i + 9].copy_from_slice(&DIRECT.to_le_bytes()),
            }
            count += 1;
            i += LOAD_LEN;
        } else {
            i += 1;
        }
    }
    count
}

/// Fills `block` with one thunk per register: `mov r, gs:[0x58];
/// lea r, [r + index * 8]; ret` (flags untouched, like the load it replaces).
fn thunks(block: *mut u8, index: u32) -> Result<usize> {
    let disp = (index * 8).to_le_bytes();
    for reg in 0..16u8 {
        let (r, low) = (reg >> 3, reg & 7);
        let mut code = vec![0x65, 0x48 | r << 2, 0x8B, low << 3 | 4, 0x25, 0x58, 0, 0, 0];
        code.extend([0x48 | r << 2 | r, 0x8D, 0x80 | low << 3 | low]);
        if low == 4 {
            code.push(0x24); // SIB: [r12 + disp32]
        }
        code.extend(disp);
        code.push(0xC3);
        // SAFETY: `block` holds 16 thunks and is still writable.
        unsafe {
            std::ptr::copy_nonoverlapping(
                code.as_ptr(),
                block.add(usize::from(reg) * THUNK_SIZE),
                code.len(),
            )
        };
    }
    let mut old = 0;
    // SAFETY: `block` is our allocation of one page.
    if unsafe { VirtualProtect(block as _, 4096, PAGE_EXECUTE_READ, &mut old) } == 0 {
        bail!(
            "VirtualProtect(TLS thunks) failed: {}",
            std::io::Error::last_os_error()
        );
    }
    Ok(block as usize)
}

/// One writable page within `rel32` reach of `[base, base + size)`. Leaked:
/// title code calls into it for the life of the process.
fn near(base: usize, size: usize) -> Result<*mut u8> {
    near_image(base, size, 4096)
}

/// Writable storage within the reach of a relative branch from the image.
pub(crate) fn near_image(base: usize, size: usize, bytes: usize) -> Result<*mut u8> {
    const GRANULE: usize = 0x1_0000;
    // The search spans 1 GiB each side, so every call site stays in reach.
    if size >= 1 << 30 {
        bail!("image too large for TLS thunks within rel32 reach");
    }
    let above = (base + size).next_multiple_of(GRANULE);
    for k in 0..(1usize << 14) {
        for hint in [
            base.checked_sub((k + 1) * GRANULE),
            Some(above + k * GRANULE),
        ] {
            let Some(hint) = hint else { continue };
            // SAFETY: a fresh allocation at a free address, or null.
            let p = unsafe {
                VirtualAlloc(
                    hint as *const c_void,
                    bytes,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_READWRITE,
                )
            };
            if !p.is_null() {
                return Ok(p.cast());
            }
        }
    }
    bail!("no free page near the image for TLS thunks")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads the thread's TLS array pointer the way title code does.
    fn tls_array() -> usize {
        let array: usize;
        // SAFETY: reads TEB.ThreadLocalStoragePointer.
        #[cfg(target_arch = "x86_64")]
        unsafe { std::arch::asm!("mov {}, gs:[0x58]", out(reg) array) };
        #[cfg(target_arch = "arm64ec")]
        unsafe { std::arch::asm!("ldr {}, [x18, #0x58]", out(reg) array) };
        array
    }

    const COUNT_BEGINS: u64 = 0x1234_5678_9ABC_DEF0;
    thread_local! {
        static COUNT: std::cell::Cell<u64> = const { std::cell::Cell::new(COUNT_BEGINS) };
    }

    /// Counts in static TLS, with no call out of its image.
    #[inline(never)]
    extern "system" fn count(add: u64) -> u64 {
        COUNT.with(|c| {
            c.set(c.get().rotate_left(5) ^ add);
            c.get()
        })
    }

    /// An ARM64EC program holds no x86-64 loads of its TLS array, so there the copy is of this small image: `count` as
    /// x86-64 code, at RVA 0x1000, with static TLS of its own that begins as `COUNT` does.
    #[cfg(target_arch = "arm64ec")]
    fn small_title() -> Vec<u8> {
        const BASE: u64 = 0x1_8000_0000;
        let count = [
            0x65, 0x48, 0x8B, 0x04, 0x25, 0x58, 0, 0, 0, // mov rax, gs:[58h]
            0x48, 0x8B, 0x00, // mov rax, [rax]
            0x48, 0x8B, 0x50, 0x08, // mov rdx, [rax + 8]
            0x48, 0xC1, 0xC2, 0x05, // rol rdx, 5
            0x48, 0x31, 0xCA, // xor rdx, rcx
            0x48, 0x89, 0x50, 0x08, // mov [rax + 8], rdx
            0x48, 0x89, 0xD0, // mov rax, rdx
            0xC3u8, // ret
        ];
        let mut d = vec![0u8; 0x800];
        let mut put = |at: usize, bytes: &[u8]| d[at..at + bytes.len()].copy_from_slice(bytes);
        let (file, opt) = (0x44, 0x58);
        put(0, b"MZ");
        put(0x3C, &0x40u32.to_le_bytes());
        put(0x40, b"PE\0\0");
        put(file, &winmac_pe::MACHINE_AMD64.to_le_bytes());
        put(file + 2, &3u16.to_le_bytes()); // sections
        put(file + 16, &240u16.to_le_bytes()); // size of the optional header
        put(file + 18, &0x22u16.to_le_bytes()); // executable, addresses above 2 GiB
        put(opt, &0x20Bu16.to_le_bytes());
        put(opt + 24, &BASE.to_le_bytes());
        put(opt + 32, &0x1000u32.to_le_bytes()); // alignment in memory and in the file
        put(opt + 36, &0x200u32.to_le_bytes());
        put(opt + 40, &6u16.to_le_bytes()); // versions of the system and the subsystem
        put(opt + 48, &6u16.to_le_bytes());
        put(opt + 56, &0x4000u32.to_le_bytes()); // size of the image and of its headers
        put(opt + 60, &0x200u32.to_le_bytes());
        put(opt + 68, &3u16.to_le_bytes()); // console
        put(opt + 70, &0x160u16.to_le_bytes()); // mapped anywhere, data does not run
        for (i, size) in [0x10_0000u64, 0x1000, 0x10_0000, 0x1000].into_iter().enumerate() {
            put(opt + 72 + i * 8, &size.to_le_bytes()); // stack and heap
        }
        put(opt + 108, &16u32.to_le_bytes()); // directories: 5 relocations, 9 TLS
        put(opt + 112 + 5 * 8, &[0x3000u32.to_le_bytes(), 16u32.to_le_bytes()].concat());
        put(opt + 112 + 9 * 8, &[0x2000u32.to_le_bytes(), 40u32.to_le_bytes()].concat());
        for (i, (name, flags)) in [(b".text\0\0\0", 0x6000_0020u32), (b".data\0\0\0", 0xC000_0040), (b".reloc\0\0", 0x4200_0040)].into_iter().enumerate() {
            let (at, i) = (opt + 240 + i * 40, i as u32);
            put(at, name);
            put(at + 8, &[0x200, 0x1000 * (i + 1), 0x200, 0x200 * (i + 1)].map(u32::to_le_bytes).concat());
            put(at + 36, &flags.to_le_bytes());
        }
        put(0x200, &count);
        // The TLS directory: its template from 2080h to 2090h, its index at 2040h.
        put(0x400, &[BASE + 0x2080, BASE + 0x2090, BASE + 0x2040].map(u64::to_le_bytes).concat());
        put(0x488, &COUNT_BEGINS.to_le_bytes());
        // Relocations: the first three words of page 2000h.
        put(0x600, &[0x2000u32.to_le_bytes(), 16u32.to_le_bytes()].concat());
        put(0x608, &[0xA000u16, 0xA008, 0xA010].map(u16::to_le_bytes).concat());
        d
    }

    /// A second copy of this test program as an image of its own with its
    /// own TLS index, as the title is one, its loads redirected `straight`
    /// or not: its `count`, and its index.
    fn copy(straight: bool) -> (extern "system" fn(u64) -> u64, u32) {
        use winmac_pe::layout;
        #[cfg(target_arch = "x86_64")]
        let mut original = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        #[cfg(target_arch = "arm64ec")]
        let mut original = small_title();
        // Loaded as a DLL, so that `load` leaves its loads alone; and each
        // copy a file (an image) of its own.
        let flags = layout::file_header_offset(&original).unwrap() + layout::FILE_HEADER_CHARACTERISTICS;
        let was = u16::from_le_bytes([original[flags], original[flags + 1]]);
        original[flags..flags + 2].copy_from_slice(&(was | layout::file_flags::DLL).to_le_bytes());
        original.extend([u8::from(straight); 16]);
        let prepared = crate::prepare(&original).unwrap();
        let folder = std::env::temp_dir().join(format!("tls-{}-{straight}", std::process::id()));
        let image = crate::load(&prepared, &folder).unwrap();
        // SAFETY: just mapped, and none of its code has run.
        let patched = unsafe { redirect_as(image.base(), image.info(), straight) }.unwrap();
        assert!(patched > 0);
        let index = title_tls_index().unwrap();
        // SAFETY: a null name asks for the program's own base.
        let own = unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleA(std::ptr::null()) } as usize;
        let at = image.base() + if cfg!(target_arch = "arm64ec") { 0x1000 } else { count as *const () as usize - own };
        // SAFETY: the copy's `count`, which is as long as ours at least.
        let code = unsafe { std::slice::from_raw_parts(at as *const u8, 48) };
        let direct = code.windows(9).any(|w| w[0] == 0x65 && w[5..9] == DIRECT.to_le_bytes());
        let called = code.windows(9).any(|w| w[0] == 0xE8 && w[5..9] == [0x0F, 0x1F, 0x40, 0x00]);
        assert_eq!((direct, called), (straight, !straight), "{code:02x?}");
        // SAFETY: the same function in the copy; it needs nothing bound.
        (unsafe { std::mem::transmute::<usize, extern "system" fn(u64) -> u64>(at) }, index)
    }

    /// The copy with direct loads, and with it the process's one index for
    /// them (`direct` is for one image).
    fn title() -> (extern "system" fn(u64) -> u64, u32) {
        static TITLE: std::sync::OnceLock<(extern "system" fn(u64) -> u64, u32)> = std::sync::OnceLock::new();
        *TITLE.get_or_init(|| copy(true))
    }

    fn index() -> u32 {
        title().1
    }

    /// The registers a load can have: all but rsp.
    fn registers() -> impl Iterator<Item = u8> {
        (0..16u8).filter(|&r| r != 4)
    }

    /// `mov r64, gs:[0x58]`, as the title has it.
    fn load(reg: u8) -> [u8; 9] {
        [0x65, 0x48 | (reg >> 3) << 2, 0x8B, (reg & 7) << 3 | 4, 0x25, 0x58, 0, 0, 0]
    }

    /// A page of ours that code can run in, and its bytes.
    fn page() -> &'static mut [u8] {
        let page = near(tls_array as *const () as usize, 0).unwrap();
        let mut old = 0;
        // SAFETY: a fresh page of ours, nothing else holds it.
        unsafe {
            assert!(VirtualProtect(page as _, 4096, PAGE_EXECUTE_READWRITE, &mut old) != 0);
            std::slice::from_raw_parts_mut(page, 4096)
        }
    }

    /// Runs the load of `reg`, made what `way` makes it, with every register
    /// and the arithmetic flags set to known values, and gives all of them
    /// as they are right after (rsp apart).
    fn after_load(reg: u8, flags: u32, way: Way) -> [u64; 17] {
        const OUT: usize = 2048;
        let page = page();
        let at = page.as_ptr() as usize;
        // push rbx, rbp, rsi, rdi, r12 to r15; push flags; popfq
        let mut code = vec![0x53, 0x55, 0x56, 0x57, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57, 0x68];
        code.extend(flags.to_le_bytes());
        code.push(0x9D);
        for r in registers() {
            code.extend([0x48 | r >> 3, 0xB8 | r & 7]);
            code.extend((0x1111_2222_3333_0000u64 + u64::from(r)).to_le_bytes());
        }
        let site = code.len();
        code.extend(load(reg));
        let store = |code: &mut Vec<u8>, r: u8, i: usize| {
            code.extend([0x48 | (r >> 3) << 2, 0x89, (r & 7) << 3 | 5]);
            let to = (OUT + i * 8) as i32 - (code.len() + 4) as i32;
            code.extend(to.to_le_bytes());
        };
        for r in registers() {
            store(&mut code, r, usize::from(r));
        }
        code.extend([0x9C, 0x58]); // pushfq; pop rax
        store(&mut code, 0, 16);
        code.extend([0x41, 0x5F, 0x41, 0x5E, 0x41, 0x5D, 0x41, 0x5C, 0x5F, 0x5E, 0x5D, 0x5B, 0xC3]);
        page[..code.len()].copy_from_slice(&code);
        assert_eq!(patch(&mut page[site..site + 9], at + site, way), 1);
        assert_ne!(page[site..site + 9], load(reg));
        // SAFETY: our own code, which keeps what a callee has to keep.
        unsafe { std::mem::transmute::<*const u8, extern "system" fn()>(page.as_ptr())() };
        // SAFETY: what the code wrote.
        unsafe { page.as_ptr().add(OUT).cast::<[u64; 17]>().read_volatile() }
    }

    fn some_thunks() -> Way {
        Way::Thunks(thunks(near(tls_array as *const () as usize, 0).unwrap(), index()).unwrap())
    }

    /// Both ways leave the same in every register and in the flags, for
    /// every register a load can name.
    #[test]
    fn a_direct_load_leaves_what_the_thunk_leaves() {
        assert!(direct(index()).unwrap() >= 1);
        let old = some_thunks();
        for reg in registers() {
            // Interrupts on; none and all of CF, PF, AF, ZF, SF and OF.
            for flags in [0x202, 0xAD7] {
                let (thunk, new) = (after_load(reg, flags, old), after_load(reg, flags, Way::Direct));
                assert_eq!(thunk, new, "register {reg}, flags {flags:#x}");
                assert_eq!(new[usize::from(reg)] as usize, tls_array() + index() as usize * 8);
                assert_eq!(new[16] as u32 & 0x8D5, flags & 0x8D5);
            }
        }
    }

    /// The word is right on a thread there before, on one Rust starts after,
    /// and on one only Windows knows of.
    #[test]
    fn every_thread_has_its_word() {
        fn right() -> bool {
            let got = after_load(0, 0x202, Way::Direct)[0] as usize;
            got == tls_array() + index() as usize * 8
        }
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let before = std::thread::spawn(move || {
            wait.recv().unwrap();
            (right(), tls_array())
        });
        // It has its TLS array once it runs its own code.
        std::thread::sleep(std::time::Duration::from_millis(20));
        direct(index()).unwrap();
        go.send(()).unwrap();
        let (ok, its) = before.join().unwrap();
        assert!(ok && its != tls_array());
        let many: Vec<_> = (0..16).map(|_| std::thread::spawn(right)).collect();
        assert!(many.into_iter().all(|t| t.join().unwrap()));

        unsafe extern "system" fn plain(_: *mut c_void) -> u32 {
            u32::from(right())
        }
        use windows_sys::Win32::System::Threading::{CreateThread, GetExitCodeThread, INFINITE, WaitForSingleObject};
        // SAFETY: a thread with a start routine of ours, waited for.
        unsafe {
            let thread = CreateThread(std::ptr::null(), 0, Some(plain), std::ptr::null(), 0, std::ptr::null_mut());
            assert!(!thread.is_null());
            WaitForSingleObject(thread, INFINITE);
            let mut code = 0;
            GetExitCodeThread(thread, &mut code);
            assert_eq!(code, 1);
        }
    }

    /// A whole image: the same function in this program, in a copy whose
    /// loads go through thunks and in one whose loads are direct, each with
    /// its own TLS, gives the same on every thread: this one, one there
    /// before the copies, many at once after, with changes of thread between.
    #[test]
    fn an_image_counts_the_same_either_way() {
        fn run(ways: [extern "system" fn(u64) -> u64; 3], seed: u64) -> bool {
            let mut x = seed;
            (0..20_000).all(|i| {
                x = x.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(i);
                if i % 4096 == 0 {
                    std::thread::yield_now();
                }
                let [own, thunk, new] = ways.map(|f| f(x));
                own == thunk && own == new
            })
        }
        let (go, wait) = std::sync::mpsc::channel::<[extern "system" fn(u64) -> u64; 3]>();
        let before = std::thread::spawn(move || run(wait.recv().unwrap(), 7));
        std::thread::sleep(std::time::Duration::from_millis(20));
        // Its own copy; and a thread's word is for one image, so the thunks'
        // copy must not change it.
        let new = title().0;
        let ways = [count as extern "system" fn(u64) -> u64, copy(false).0, new];
        go.send(ways).unwrap();
        assert!(before.join().unwrap(), "a thread there before");
        assert!(run(ways, 1), "this thread");
        let many: Vec<_> = (0..16).map(|s| std::thread::spawn(move || run(ways, s))).collect();
        assert!(many.into_iter().all(|t| t.join().unwrap()), "threads started after");
    }

    /// Threads that start and end while the words are given out.
    #[test]
    fn threads_come_and_go_while_the_words_are_given() {
        let stop = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                        std::thread::spawn(|| std::hint::black_box(tls_array())).join().unwrap();
                    }
                });
            }
            for _ in 0..50 {
                assert!(direct(index()).unwrap() >= 1);
            }
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
        });
    }

    /// Words that are not Wine's copies on macOS are not touched.
    #[test]
    fn other_layouts_are_refused() {
        let mut teb = vec![0usize; 0x1800 / 8];
        let mut words = vec![0usize; 768];
        let at = teb.as_ptr() as usize;
        let base = words.as_ptr() as usize;
        assert_eq!(words_of(at), Ok(None), "no TLS array yet");
        teb[TEB_TLS / 8] = 0x1000;
        assert!(words_of(at).is_err(), "no base noted (another system)");
        teb[TEB_GS_BASE / 8] = at;
        assert!(words_of(at).is_err(), "the base is the TEB (Windows, Linux)");
        teb[TEB_GS_BASE / 8] = 0x10;
        assert!(words_of(at).is_err(), "nothing can be read there");
        teb[TEB_GS_BASE / 8] = base;
        assert!(words_of(at).is_err(), "no copies there");
        words[TEB_SELF / 8] = at;
        assert!(words_of(at).is_err());
        words[TEB_TLS / 8] = 0x1000;
        assert_eq!(words_of(at), Ok(Some((base, 0x1000))));
        words[TEB_TLS / 8] = 0x2000;
        assert!(words_of(at).is_err());
        assert!(direct(0).is_err());
        // Another image's index, while the words hold the title's.
        assert!(direct(index() + 1).is_err());
    }

    /// `cargo test ... tls::tests::time -- --ignored --nocapture`: what a
    /// load and the two loads after it cost, in ns, with the thunks and
    /// without, over loops of ever more different loads.
    #[test]
    #[ignore]
    fn time() {
        direct(index()).unwrap();
        let old = some_thunks();
        let block = Box::leak(Box::new([1u64; 8]));
        // SAFETY: the copy's slot of this thread's TLS array; none of the copy's code runs meanwhile.
        let was = unsafe { ((tls_array() as *mut usize).add(index() as usize)).replace(block.as_ptr() as usize) };
        for sites in [16usize, 64, 1024, 4096, 16384] {
            let mut ns = [[0f64; 7]; 2];
            let rounds = 40_000_000 / sites as u64;
            let code = [old, Way::Direct].map(|way| {
                let len = 32 + sites * 15 + 32;
                let at = near_image(tls_array as *const () as usize, 0, len).unwrap();
                // xor edx, edx
                let mut code = vec![0x31, 0xD2];
                let top = code.len();
                for _ in 0..sites {
                    code.extend(load(0));
                    code.extend([0x4C, 0x8B, 0x00, 0x49, 0x03, 0x10]); // mov r8, [rax]; add rdx, [r8]
                }
                code.extend([0x48, 0xFF, 0xC9, 0x0F, 0x85]); // dec rcx; jnz top
                code.extend((top as i32 - (code.len() + 4) as i32).to_le_bytes());
                code.extend([0x48, 0x89, 0xD0, 0xC3]); // mov rax, rdx; ret
                assert_eq!(patch(&mut code, at as usize, way), sites);
                let mut old = 0;
                // SAFETY: our own fresh memory, long enough.
                unsafe {
                    std::ptr::copy_nonoverlapping(code.as_ptr(), at, code.len());
                    VirtualProtect(at as _, len, PAGE_EXECUTE_READ, &mut old);
                    std::mem::transmute::<*mut u8, extern "system" fn(u64) -> u64>(at)
                }
            });
            for round in 0..7 {
                for (way, f) in code.iter().enumerate() {
                    f(2);
                    let t = std::time::Instant::now();
                    assert_eq!(f(rounds), rounds * sites as u64);
                    ns[way][round] = t.elapsed().as_nanos() as f64 / (rounds * sites as u64) as f64;
                }
            }
            for n in &mut ns {
                n.sort_by(f64::total_cmp);
            }
            println!("{sites:6} loads: thunk {:.3} ns, direct {:.3} ns, saved {:.3} ns", ns[0][3], ns[1][3], ns[0][3] - ns[1][3]);
        }
        // SAFETY: as above.
        unsafe { (tls_array() as *mut usize).add(index() as usize).write(was) };
    }

    #[test]
    fn loads_become_calls_that_yield_the_title_slot() {
        let page = near(tls_array as *const () as usize, 0).unwrap();
        let thunks = thunks(near(page as usize, 4096).unwrap(), 3).unwrap();
        // (before the load, REX, ModRM, after the load): each case returns
        // the loaded register in rax; r12 is saved, being callee-saved.
        let cases: [(&[u8], u8, u8, &[u8]); 3] = [
            (&[], 0x48, 0x04, &[0xC3]),                   // rax
            (&[], 0x4C, 0x04, &[0x4C, 0x89, 0xC0, 0xC3]), // r8
            (
                &[0x41, 0x54],
                0x4C,
                0x24,
                &[0x4C, 0x89, 0xE0, 0x41, 0x5C, 0xC3],
            ), // r12
        ];
        for (before, rex, modrm, after) in cases {
            let mut code = before.to_vec();
            code.extend([0x65, rex, 0x8B, modrm, 0x25, 0x58, 0, 0, 0]);
            code.extend(after);
            // SAFETY: the page is ours and writable.
            let bytes = unsafe { std::slice::from_raw_parts_mut(page, code.len()) };
            bytes.copy_from_slice(&code);
            assert_eq!(patch(bytes, page as usize, Way::Thunks(thunks)), 1);
            let mut old = 0;
            // SAFETY: our page, made executable to run the patched code.
            unsafe { VirtualProtect(page as _, 4096, PAGE_EXECUTE_READ, &mut old) };
            // SAFETY: the page holds the patched load and a return.
            let f: extern "system" fn() -> usize = unsafe { std::mem::transmute(page) };
            assert_eq!(f(), tls_array() + 3 * 8, "REX {rex:#x} ModRM {modrm:#x}");
            // SAFETY: our page again.
            unsafe { VirtualProtect(page as _, 4096, PAGE_READWRITE, &mut old) };
        }
    }
}
