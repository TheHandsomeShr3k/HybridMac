//! mac (`WINMAC_COPY_FAST=1`): this program's own `memcpy` and `memmove`, for its own copies and the title's.
//!
//! Both were Wine's `ucrtbase` one, which first brings the target onto a 16 byte line with single `movsb`, `movsw` and
//! `movsd` and then takes a branch for every bit of the length. Under Rosetta that is 20 to 24 cycles a call at any
//! length up to 256 bytes, and 15 to 20 ns a call once lengths and places change from call to call. The own one
//! (`copy.s`) reads the head and the tail of a short source whole and writes them: 1.2 to 3 ns, 4 to 6 ns with changing
//! lengths; from 2 KiB on both are the same. It takes overlapping memory like `memmove`, as Wine's `memcpy` does. Like that one it
//! writes no byte twice where an element is copied (1, 2, 4, 8 or 16 bytes, here with one store): another thread may have
//! taken the element by then and have something else in its place.
//!
//! The names are defined here, so the linker takes them for every crate and library of the program. While the switch is
//! off they go on to the C runtime's (from [`choose`] on, which `main` calls first).

#[cfg(target_arch = "x86_64")]
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// The C runtime's `memcpy`, while the switch is off; 0: [`fast`].
static OLD: AtomicUsize = AtomicUsize::new(0);

/// The own copy.
///
/// # Safety
/// As `memmove`: `from` is readable and `to` writable for `n` bytes; they may overlap.
#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
pub(crate) unsafe extern "system-unwind" fn fast(to: *mut u8, from: *const u8, n: usize) -> *mut u8 {
    core::arch::naked_asm!(".p2align 6", include_str!("copy.s"))
}

// In an ARM64EC build this is the title's copy only and stays x86-64 code (an object file made of `copy.s`,
// `tools/macos/arm64ec/copy.s`): the title calls it from x86-64 code, and going over into ARM64EC code and back takes
// longer than a short copy. The program's own `memcpy` and `memmove` are ARM64 there (`tools/macos/arm64ec/runtime.c`).
#[cfg(target_arch = "arm64ec")]
unsafe extern "system-unwind" {
    #[link_name = "winmac_x64_fast"]
    pub(crate) fn fast(to: *mut u8, from: *const u8, n: usize) -> *mut u8;
}

/// The program's `memcpy` and `memmove`.
#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(to: *mut c_void, from: *const c_void, n: usize) -> *mut c_void {
    core::arch::naked_asm!("cmp qword ptr [rip + {old}], 0", "jne 77f", include_str!("copy.s"), "77: jmp qword ptr [rip + {old}]", old = sym OLD)
}

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
#[unsafe(no_mangle)]
unsafe extern "C" fn memmove(to: *mut c_void, from: *const c_void, n: usize) -> *mut c_void {
    core::arch::naked_asm!("cmp qword ptr [rip + {old}], 0", "jne 77f", include_str!("copy.s"), "77: jmp qword ptr [rip + {old}]", old = sym OLD)
}

/// Whether the own copy is in use.
#[inline]
pub(crate) fn on() -> bool {
    OLD.load(Relaxed) == 0
}

/// Reads the switch: without it the program's copies are the C runtime's, as before. Called first in `main`; until then
/// they are the own ones, whose result is the same.
pub fn choose() {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    let wanted = crate::switch::on("WINMAC_COPY_FAST");
    if !wanted {
        // SAFETY: names of a module this program imports from, and of an export of its own.
        let old = unsafe {
            let runtime = GetModuleHandleA(c"ucrtbase.dll".as_ptr().cast());
            if runtime.is_null() { None } else { GetProcAddress(runtime, c"memcpy".as_ptr().cast()) }
        };
        OLD.store(old.map_or(0, |f| f as usize), Relaxed);
    }
    if wanted {
        println!("copies         by the program's own memcpy and memmove (WINMAC_COPY_FAST=1), the title's too");
    }
}

#[cfg(test)]
mod tests {
    use super::fast;

    /// Every length to 600 at every place of a 16 byte line, and overlapping by every distance to 100 both ways, against
    /// a copy byte by byte.
    #[test]
    fn copies_as_memmove() {
        // ARM64EC: by its address, as the title calls it (`fmodf_direct::same` in winmac-hle says why).
        #[cfg(target_arch = "arm64ec")]
        let fast: unsafe extern "system-unwind" fn(*mut u8, *const u8, usize) -> *mut u8 = std::hint::black_box(fast);
        let source: Vec<u8> = (0..4096u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        for n in 0..=600usize {
            for (from, to) in [(0, 0), (1, 5), (8, 8), (15, 3), (3, 15)] {
                let mut got = vec![0xa5u8; 1024];
                let mut want = got.clone();
                // SAFETY: both hold more than `n` bytes from these places on.
                let back = unsafe { fast(got.as_mut_ptr().add(64 + to), source.as_ptr().add(from), n) };
                assert_eq!(back as usize, got.as_ptr() as usize + 64 + to);
                want[64 + to..64 + to + n].iter_mut().zip(&source[from..]).for_each(|(w, s)| *w = *s);
                assert!(got == want, "{n} bytes from {from} to {to}");
            }
        }
        for n in (0..=600usize).step_by(7) {
            for by in -100isize..=100 {
                let mut got = source[..1024].to_vec();
                let moved = got[200..200 + n].to_vec();
                let mut want = got.clone();
                let to = 200usize.checked_add_signed(by).unwrap();
                want[to..to + n].copy_from_slice(&moved);
                // SAFETY: inside the 1024 bytes.
                unsafe { fast(got.as_mut_ptr().add(to), got.as_ptr().add(200), n) };
                assert!(got == want, "{n} bytes moved by {by}");
            }
        }
    }
}
