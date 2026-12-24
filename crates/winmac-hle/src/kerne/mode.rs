//! The floating-point mode the decoders take for granted.

/// The plain floating-point mode, round to nearest with subnormals and
/// nothing of x86's ways, until dropped. It is what compiled code takes for
/// granted (a scalar result clears the rest of its register, say), and what
/// the decoders' own threads have on the Windows side. A thread of the
/// title's has another one wherever this code is ARM64 code: below the unix
/// line, and in an ARM64EC build. Writing FPCR costs some nanoseconds, so
/// only where it differs. In x86-64 code it is nothing.
#[must_use]
pub struct Mode(#[allow(dead_code)] u64);

#[cfg(any(target_arch = "aarch64", target_arch = "arm64ec"))]
impl Mode {
    pub fn plain() -> Mode {
        let was: u64;
        // SAFETY: reads and writes this thread's mode only.
        unsafe {
            std::arch::asm!("mrs {}, fpcr", out(reg) was, options(nomem, nostack, preserves_flags));
            if was != 0 {
                std::arch::asm!("msr fpcr, xzr", options(nostack, preserves_flags));
            }
        }
        Mode(was)
    }
}

#[cfg(any(target_arch = "aarch64", target_arch = "arm64ec"))]
impl Drop for Mode {
    fn drop(&mut self) {
        if self.0 != 0 {
            // SAFETY: the caller's own mode.
            unsafe { std::arch::asm!("msr fpcr, {}", in(reg) self.0, options(nostack, preserves_flags)) };
        }
    }
}

#[cfg(not(any(target_arch = "aarch64", target_arch = "arm64ec")))]
impl Mode {
    pub fn plain() -> Mode {
        Mode(0)
    }
}
