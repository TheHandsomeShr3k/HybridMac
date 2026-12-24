//! Translate the known console cache-line clearing loops before the title starts.
//! A CLZERO clears the 64-byte line containing RAX, even if RAX is unaligned.
use winmac_pe::{ImageInfo, layout::section_flags::MEM_EXECUTE};
use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{MEM_RELEASE, PAGE_EXECUTE_READ, VirtualFree, VirtualProtect};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

pub(crate) const LOOP_BYTES: usize = 12;
pub(crate) const SHAPE2_BYTES: usize = 15;
const CODE_PER_LOOP: usize = 8192;

/// A console `clzero` cache-line clearing loop recognized for AOT translation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClearLoop {
    /// `top: clzero; add rax, 64; cmp rax, limit; jb top` (12 bytes).
    Shape1 { compare: [u8; 3] },
    /// `top: mov rax, a; add a, 64; clzero; cmp a, b; jb top` (15 bytes).
    Shape2 { load: [u8; 3], add: [u8; 4], compare: [u8; 3] },
}

impl ClearLoop {
    pub(crate) fn len(self) -> usize {
        match self {
            ClearLoop::Shape1 { .. } => LOOP_BYTES,
            ClearLoop::Shape2 { .. } => SHAPE2_BYTES,
        }
    }
}

pub(crate) fn limit_compare(code: &[u8; LOOP_BYTES]) -> Option<[u8; 3]> {
    let &[0x0f, 0x01, 0xfc, 0x48, 0x83, 0xc0, 0x40, rex @ (0x48 | 0x4c), 0x39, m, 0x72, 0xf4] = code else {
        return None;
    };
    (m & 0xc7 == 0xc0 && !(m == 0xc0 && rex == 0x48)).then_some([rex, 0x39, m])
}

/// Decodes a Shape-2 console clearing loop (`mov rax, a; add a, 64; clzero; cmp a, b; jb -15`)
/// where `a` and `b` are distinct GPRs other than `rax` (and `a != rsp`).
pub(crate) fn decode_shape2(code: &[u8; SHAPE2_BYTES]) -> Option<ClearLoop> {
    let &[
        load_rex @ (0x48 | 0x4c), 0x89, load_m,
        add_rex @ (0x48 | 0x49), 0x83, add_m, 0x40,
        0x0f, 0x01, 0xfc,
        cmp_rex @ 0x48..=0x4f, 0x39, cmp_m,
        0x72, 0xf1,
    ] = code
    else {
        return None;
    };
    if load_m & 0xc7 != 0xc0 || add_m & 0xf8 != 0xc0 || cmp_m >> 6 != 3 {
        return None;
    }
    let a = ((load_m >> 3) & 7) | ((load_rex & 4) << 1);
    let add_reg = (add_m & 7) | ((add_rex & 1) << 3);
    let cmp_rm = (cmp_m & 7) | ((cmp_rex & 1) << 3);
    let b = ((cmp_m >> 3) & 7) | ((cmp_rex & 4) << 1);
    if a == 0 || a == 4 || b == 0 || a == b || add_reg != a || cmp_rm != a {
        return None;
    }
    Some(ClearLoop::Shape2 {
        load: [load_rex, 0x89, load_m],
        add: [add_rex, 0x83, add_m, 0x40],
        compare: [cmp_rex, 0x39, cmp_m],
    })
}

pub(crate) fn decode_loop(code: &[u8]) -> Option<ClearLoop> {
    if let Some(w) = code.get(..LOOP_BYTES)
        && let Ok(arr) = <&[u8; LOOP_BYTES]>::try_from(w)
        && let Some(compare) = limit_compare(arr)
    {
        return Some(ClearLoop::Shape1 { compare });
    }
    if let Some(w) = code.get(..SHAPE2_BYTES)
        && let Ok(arr) = <&[u8; SHAPE2_BYTES]>::try_from(w)
    {
        return decode_shape2(arr);
    }
    None
}

/// RAX advances by 64 each pass. Choose its byte displacement once. Each
/// path then clears the entire aligned line with ordinary stores, using
/// only RAX for addressing. No temporary register or stack space is needed.
fn emit_alignment(code: &mut Vec<u8>, bit: u8, low: u8, compare: [u8; 3], start: u64, resume: u64) -> Option<()> {
    if bit != 0 {
        code.extend([0xa8, bit, 0x0f, 0x85]); // test al, bit; jnz upper half
        let displacement = code.len();
        code.extend([0; 4]);
        emit_alignment(code, bit / 2, low, compare, start, resume)?;
        let offset = i32::try_from(code.len() - (displacement + 4)).ok()?;
        code[displacement..displacement + 4].copy_from_slice(&offset.to_le_bytes());
        return emit_alignment(code, bit / 2, low | bit, compare, start, resume);
    }
    let top = code.len();
    for offset in (0i8..64).step_by(8) {
        // mov qword ptr [rax + displacement], 0
        code.extend([0x48, 0xc7, 0x40, (offset - low as i8) as u8, 0, 0, 0, 0]);
    }
    code.extend([0x48, 0x83, 0xc0, 0x40]); // add rax, 64
    code.extend(compare);
    let back = i8::try_from(top as isize - (code.len() + 2) as isize).ok()?;
    code.extend([0x72, back as u8]); // jb top
    code.extend(crate::masked::jump(start + code.len() as u64, 5, resume)?);
    Some(())
}

/// Shape-2 equivalent of [`emit_alignment`]: `load` (`mov rax, a`) runs once before the
/// alignment tree so `al` holds `a & 63` (invariant across `+64` steps), then each leaf runs
/// `mov rax, a; add a, 64; 8x mov qword [rax + off - low], 0; cmp a, b; jb top; jmp resume`.
fn emit_shape2(
    code: &mut Vec<u8>,
    load: [u8; 3],
    add: [u8; 4],
    compare: [u8; 3],
    start: u64,
    resume: u64,
) -> Option<()> {
    code.extend(load);
    emit_alignment_shape2(code, 32, 0, load, add, compare, start, resume)
}

fn emit_alignment_shape2(
    code: &mut Vec<u8>,
    bit: u8,
    low: u8,
    load: [u8; 3],
    add: [u8; 4],
    compare: [u8; 3],
    start: u64,
    resume: u64,
) -> Option<()> {
    if bit != 0 {
        code.extend([0xa8, bit, 0x0f, 0x85]); // test al, bit; jnz upper half
        let displacement = code.len();
        code.extend([0; 4]);
        emit_alignment_shape2(code, bit / 2, low, load, add, compare, start, resume)?;
        let offset = i32::try_from(code.len() - (displacement + 4)).ok()?;
        code[displacement..displacement + 4].copy_from_slice(&offset.to_le_bytes());
        return emit_alignment_shape2(code, bit / 2, low | bit, load, add, compare, start, resume);
    }
    let top = code.len();
    code.extend(load);
    code.extend(add);
    for offset in (0i8..64).step_by(8) {
        // mov qword ptr [rax + displacement], 0
        code.extend([0x48, 0xc7, 0x40, (offset - low as i8) as u8, 0, 0, 0, 0]);
    }
    code.extend(compare);
    let back = i8::try_from(top as isize - (code.len() + 2) as isize).ok()?;
    code.extend([0x72, back as u8]); // jb top
    code.extend(crate::masked::jump(start + code.len() as u64, 5, resume)?);
    Some(())
}

pub fn translate_clear_loops(base: usize, info: &ImageInfo, sites: &[u32]) -> usize {
    let checked: Vec<(u32, usize)> = sites.iter().copied().filter_map(|rva| {
        let avail = info.sections.iter().find_map(|s| {
            let len = s.virtual_size.min(s.file_size);
            (s.characteristics & MEM_EXECUTE != 0)
                .then(|| rva.checked_sub(s.rva))
                .flatten()
                .filter(|&offset| u64::from(offset) + LOOP_BYTES as u64 <= u64::from(len))
                .map(|offset| (len - offset) as usize)
        })?;
        Some((rva, avail))
    }).collect();
    // SAFETY: the loader supplies its own mapped image before any title thread runs.
    unsafe { install(base, info.size_of_image as usize, &checked) }
}

unsafe fn install(base: usize, image_size: usize, sites: &[(u32, usize)]) -> usize {
    if sites.is_empty() { return 0; }
    let Some(bytes) = sites.len().checked_mul(CODE_PER_LOOP) else { return 0 };
    let Ok(pool) = crate::tls::near_image(base, image_size, bytes) else { return 0 };
    let mut pending = Vec::new();
    for (index, &(rva, avail)) in sites.iter().enumerate() {
        let site = base + rva as usize;
        let read_len = avail.min(SHAPE2_BYTES);
        // SAFETY: the caller verified that `read_len` bytes from `site` lie in an executable section.
        let slice = unsafe { std::slice::from_raw_parts(site as *const u8, read_len) };
        let Some(lp) = decode_loop(slice) else { continue };
        let loop_len = lp.len();
        let original = slice[..loop_len].to_vec();
        let start = pool as usize + index * CODE_PER_LOOP;
        let mut code = Vec::with_capacity(CODE_PER_LOOP);
        let emitted = match lp {
            ClearLoop::Shape1 { compare } => {
                emit_alignment(&mut code, 32, 0, compare, start as u64, (site + loop_len) as u64)
            }
            ClearLoop::Shape2 { load, add, compare } => {
                emit_shape2(&mut code, load, add, compare, start as u64, (site + loop_len) as u64)
            }
        };
        if emitted.is_none() || code.len() > CODE_PER_LOOP { continue; }
        let Some(branch) = crate::masked::jump(site as u64, loop_len, start as u64) else { continue };
        // SAFETY: this slot is ours, writable, and has room for all the emitted instructions.
        unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), start as *mut u8, code.len()) };
        pending.push((rva, original, branch));
    }
    let mut protection = 0;
    // SAFETY: change and flush all new code before publishing a branch to it.
    let ready = !pending.is_empty() && unsafe {
        VirtualProtect(pool.cast(), bytes, PAGE_EXECUTE_READ, &mut protection) != 0
            && FlushInstructionCache(GetCurrentProcess(), pool.cast(), bytes) != 0
    };
    let patched = if ready { pending.iter().filter(|(rva, original, branch)|
        crate::patch_code(base as u64, *rva, original, branch)).count() } else { 0 };
    if patched == 0 {
        // SAFETY: no title instruction references this allocation.
        unsafe { VirtualFree(pool.cast(), 0, MEM_RELEASE) };
    }
    patched
}

#[cfg(all(test, any(target_arch = "x86_64", target_arch = "arm64ec")))]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};

    #[test]
    fn only_complete_console_clear_loops_are_translated() {
        let original = [0x0f, 0x01, 0xfc, 0x48, 0x83, 0xc0, 0x40, 0x4c, 0x39, 0xd0, 0x72, 0xf4];
        assert_eq!(limit_compare(&original), Some([0x4c, 0x39, 0xd0]));
        for (i, byte) in [(2, 0xfb), (6, 32), (7, 0x40), (9, 0x10), (10, 0x76), (11, 0xf5)] {
            let mut wrong = original;
            wrong[i] = byte;
            assert_eq!(limit_compare(&wrong), None);
        }
        let mut same = original;
        same[7..10].copy_from_slice(&[0x48, 0x39, 0xc0]);
        assert_eq!(limit_compare(&same), None);
    }

    #[test]
    fn translated_loops_preserve_every_byte_alignment_end_pointer_and_compare_flags() {
        #[repr(align(64))]
        struct Lines([u8; 384]);
        let mut lines = Lines([0; 384]);
        for (rex, m, limit_mov) in [(0x4c, 0xd0, [0x49, 0x89, 0xd2]), (0x4c, 0xc8, [0x49, 0x89, 0xd1]),
                                    (0x4c, 0xc0, [0x49, 0x89, 0xd0]), (0x48, 0xd0, [0x48, 0x89, 0xd2])] {
            // Win64 arguments are the address, limit, and where to put the flags.
            // Keep that third argument in R11 before preparing the limit register.
            let mut program: Vec<u8> = vec![0x4d, 0x89, 0xc3, 0x48, 0x89, 0xc8];
            program.extend(limit_mov);
            let rva = program.len() as u32;
            program.extend([0x0f, 0x01, 0xfc, 0x48, 0x83, 0xc0, 0x40, rex, 0x39, m, 0x72, 0xf4]);
            program.extend([0x9c, 0x59, 0x49, 0x89, 0x0b, 0xc3]); // pushfq; pop rcx; mov [r11], rcx; ret
            // SAFETY: our complete synthetic function is mapped before its first call.
            unsafe {
                let page = VirtualAlloc(std::ptr::null(), 4096, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
                assert!(!page.is_null());
                std::ptr::copy_nonoverlapping(program.as_ptr(), page.cast(), program.len());
                let mut old = 0;
                assert_ne!(VirtualProtect(page, 4096, PAGE_EXECUTE_READ, &mut old), 0);
                assert_eq!(install(page as usize, 4096, &[(rva, 4096 - rva as usize)]), 1);
                let execute: extern "system" fn(usize, usize, &mut usize) -> usize = std::mem::transmute(page);
                for low in 0..64 {
                    for distance in [-1isize, 0, 1, 64, 65, 128, 129] {
                        lines.0.fill(0xa5);
                        let start = lines.0.as_ptr() as usize + 64 + low;
                        let limit = start.wrapping_add_signed(distance);
                        let count = (distance.max(1) as usize).div_ceil(64);
                        let end = start + count * 64;
                        let mut flags = 0;
                        assert_eq!(execute(start, limit, &mut flags), end);
                        let expected_flags: usize;
                        #[cfg(target_arch = "x86_64")]
                        std::arch::asm!("cmp {a}, {b}", "pushfq", "pop {f}", a=in(reg) end, b=in(reg) limit, f=lateout(reg) expected_flags);
                        #[cfg(target_arch = "arm64ec")]
                        {
                            expected_flags = crate::rewrite::tests::compare_flags(end as u64, limit as u64) as usize;
                        }
                        assert_eq!(flags & 0x8d5, expected_flags & 0x8d5);
                        for (i, &byte) in lines.0.iter().enumerate() {
                            assert_eq!(byte, if (64..64+count*64).contains(&i) { 0 } else { 0xa5 });
                        }
                    }
                }
                let branch = page.cast::<u8>().add(rva as usize);
                let displacement = branch.add(1).cast::<i32>().read_unaligned() as isize;
                let code = branch.add(5).wrapping_offset(displacement);
                assert_ne!(VirtualFree(page, 0, MEM_RELEASE), 0);
                assert_ne!(VirtualFree(code.cast(), 0, MEM_RELEASE), 0);
            }
        }
    }

    /// The registers the made-up loops use, by number: the volatile ones but `rax` (the loop's own) and `rcx`.
    const REGS: [u8; 5] = [2, 8, 9, 10, 11];

    /// `mov rax, a ; add a, 64 ; clzero ; cmp a, b ; jb` back to its first byte.
    fn shape2(a: u8, b: u8) -> [u8; SHAPE2_BYTES] {
        let (ah, al, bh, bl) = (a >> 3, a & 7, b >> 3, b & 7);
        [
            0x48 | ah << 2, 0x89, 0xc0 | al << 3, // mov rax, a
            0x48 | ah, 0x83, 0xc0 | al, 64, // add a, 64
            0x0f, 0x01, 0xfc, // clzero
            0x48 | bh << 2 | ah, 0x39, 0xc0 | bl << 3 | al, // cmp a, b
            0x72, 0xf1,
        ]
    }

    fn pairs() -> impl Iterator<Item = (u8, u8)> {
        REGS.into_iter().flat_map(|a| REGS.into_iter().filter(move |&b| b != a).map(move |b| (a, b)))
    }

    #[test]
    fn shape2_decoder_accepts_only_valid_loops() {
        let valid: Vec<[u8; SHAPE2_BYTES]> = pairs().map(|(a, b)| shape2(a, b)).collect();
        assert_eq!(valid.len(), 20);
        for &bytes in &valid {
            assert_eq!(
                decode_shape2(&bytes),
                Some(ClearLoop::Shape2 {
                    load: [bytes[0], bytes[1], bytes[2]],
                    add: [bytes[3], bytes[4], bytes[5], bytes[6]],
                    compare: [bytes[10], bytes[11], bytes[12]],
                })
            );
            assert!(decode_loop(&bytes).is_some());
        }
        // Reject mismatched add reg, a == b, a == rsp, b == rax, wrong jb rel8.
        let mut bad_add = shape2(10, 11);
        bad_add[5] = 0xc1; // add r9, 64 instead of r10
        assert_eq!(decode_shape2(&bad_add), None);
        assert_eq!(decode_shape2(&shape2(10, 10)), None);
        assert_eq!(decode_shape2(&shape2(4, 8)), None, "rsp");
        assert_eq!(decode_shape2(&shape2(2, 0)), None, "the limit in rax");
        let mut bad_jb = valid[0];
        bad_jb[14] = 0xf4;
        assert_eq!(decode_shape2(&bad_jb), None);
    }

    #[test]
    fn translated_shape2_loops_preserve_memory_registers_and_flags() {
        #[repr(align(64))]
        struct Lines([u8; 384]);
        let mut lines = Lines([0; 384]);
        // Win64 args: rcx = start (a0), rdx = limit (b), r8 = &mut [end_a, end_rax, flags].
        for (a, b) in pairs() {
            // The results' address waits in a register the loop leaves alone.
            let out = REGS.into_iter().find(|r| ![a, b].contains(r)).unwrap();
            let pop = |r: u8| if r < 8 { vec![0x58 | r] } else { vec![0x41, 0x58 | (r & 7)] };
            let store = |r: u8, at: u8| vec![0x48 | (r >> 3) << 2 | out >> 3, 0x89, 0x40 | (r & 7) << 3 | (out & 7), at];
            let mut program = vec![0x41, 0x50, 0x52, 0x51]; // push r8 ; push rdx ; push rcx
            program.extend([pop(a), pop(b), pop(out)].concat());
            let rva = program.len() as u32;
            program.extend(shape2(a, b));
            program.extend([0x9c, 0x59]); // pushfq ; pop rcx
            program.extend([store(a, 0), store(0, 8), store(1, 16)].concat());
            program.push(0xc3);
            // SAFETY: synthetic function mapped before its first call.
            unsafe {
                let page = VirtualAlloc(std::ptr::null(), 4096, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
                assert!(!page.is_null());
                std::ptr::copy_nonoverlapping(program.as_ptr(), page.cast(), program.len());
                let mut old = 0;
                assert_ne!(VirtualProtect(page, 4096, PAGE_EXECUTE_READ, &mut old), 0);
                assert_eq!(install(page as usize, 4096, &[(rva, 4096 - rva as usize)]), 1);
                let execute: extern "system" fn(usize, usize, &mut [usize; 3]) = std::mem::transmute(page);
                for low in 0..64 {
                    for distance in [-1isize, 0, 1, 64, 65, 128, 129] {
                        lines.0.fill(0xa5);
                        let start = lines.0.as_ptr() as usize + 64 + low;
                        let limit = start.wrapping_add_signed(distance);
                        let count = (distance.max(1) as usize).div_ceil(64);
                        let end_a = start + count * 64;
                        let end_rax = start + (count - 1) * 64;
                        let mut out = [0usize; 3];
                        execute(start, limit, &mut out);
                        assert_eq!(out[0], end_a, "final a register");
                        assert_eq!(out[1], end_rax, "final rax register");
                        let expected_flags: usize;
                        #[cfg(target_arch = "x86_64")]
                        std::arch::asm!("cmp {a}, {b}", "pushfq", "pop {f}", a=in(reg) end_a, b=in(reg) limit, f=lateout(reg) expected_flags);
                        #[cfg(target_arch = "arm64ec")]
                        {
                            expected_flags = crate::rewrite::tests::compare_flags(end_a as u64, limit as u64) as usize;
                        }
                        assert_eq!(out[2] & 0x8d5, expected_flags & 0x8d5, "cmp flags");
                        for (i, &byte) in lines.0.iter().enumerate() {
                            assert_eq!(byte, if (64..64 + count * 64).contains(&i) { 0 } else { 0xa5 });
                        }
                    }
                }
                let branch = page.cast::<u8>().add(rva as usize);
                let displacement = branch.add(1).cast::<i32>().read_unaligned() as isize;
                let code = branch.add(5).wrapping_offset(displacement);
                assert_ne!(VirtualFree(page, 0, MEM_RELEASE), 0);
                assert_ne!(VirtualFree(code.cast(), 0, MEM_RELEASE), 0);
            }
        }
    }
}
