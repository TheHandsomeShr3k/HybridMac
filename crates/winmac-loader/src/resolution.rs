//! The title's output size, set by the layer: `WINMAC_OUTPUT=<w>x<h>`, one of
//! the title's display modes. Off unless set. Its places in the title's code
//! come from the title profile's `[resolution]` (`winmac_game::profile::Resolution`),
//! else from [`built_in`]; every place is compared before anything is written.
//!
//! The title reads its output size from its saved settings and hands it to its
//! screen size in one block of code (`output`): it compares the saved width
//! with the screen's, and either calls the screen size's setter with the saved
//! size, or, when the size changed, calls the setter and then a function that
//! answers a change of height. On the Series S profile the saved size does not
//! decide the output (a smaller one saved stayed 1920x1080), so that block is
//! rewritten: write the size asked for into the settings, then the title's own
//! path for a changed size (the setter, and the height's function if the
//! height differs). Everything that reads the settings after it sees the same
//! size, and the title renders two thirds of it a side as before.
//!
//! Two more places change with it, all three written together or none:
//! - `pool_check`: after the back buffers are made in their pool the title
//!   stops (`int3`) unless less than 2 MB of the pool is left over; a smaller
//!   output leaves more, so the check's `jbe` becomes a `jmp` over it.
//! - `divide`: an upscaler's divide by a count that a smaller output can make
//!   zero (an integer divide by zero stops the title). It becomes a call to a
//!   guard written into unused `int3` padding (`padding`): the same divide,
//!   by 1 where the count is 0. The caller uses the remainder only; the guard
//!   uses `ecx`, which the caller does not read after the divide.
//!
//! Nothing here is a constant of the title's: the settings' fields and the
//! called functions are read from the block's own bytes, after its
//! instructions are checked to be the ones this is written for ([`fits`]),
//! and every site is compared with the image before anything is written.

#[cfg(windows)]
use winmac_pe::ImageInfo;
#[cfg(windows)]
use winmac_pe::layout::section_flags;

/// The switch.
pub const SWITCH: &str = "WINMAC_OUTPUT";

/// The places in the title's code (offsets in its image and the bytes found
/// there) and its display modes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub output: (u32, Vec<u8>),
    pub pool_check: (u32, Vec<u8>),
    pub divide: (u32, Vec<u8>),
    pub padding: (u32, Vec<u8>),
    pub modes: Vec<(u32, u32)>,
}

/// The table of the build this was written for, which the title profile's
/// `[resolution]` takes the place of (`apps/winmac` `tables.rs`): the output
/// block, the back buffers' pool check, the divide and the padding for its
/// guard, each with the bytes there, and the title's display modes.
pub fn built_in() -> Table {
    Table {
        output: (
            0x0224_352b,
            vec![
                0x8b, 0x0d, 0x9b, 0x03, 0x70, 0x08, 0x8b, 0x86, 0x04, 0x02, 0x00, 0x00, 0x39, 0xc1, 0x75, 0x0d, 0x8b,
                0x96, 0x08, 0x02, 0x00, 0x00, 0xe8, 0xea, 0x4b, 0x23, 0x00, 0xeb, 0x20, 0x8b, 0xbe, 0x08, 0x02, 0x00,
                0x00, 0x8b, 0x2d, 0x7c, 0x03, 0x70, 0x08, 0x89, 0xc1, 0x89, 0xfa, 0xe8, 0xd3, 0x4b, 0x23, 0x00, 0x39,
                0xfd, 0x74, 0x07, 0xb1, 0x01, 0xe8, 0x38, 0x8e, 0xb4, 0xfe,
            ],
        ),
        pool_check: (0x0247_af25, vec![0x48, 0x3d, 0xff, 0xff, 0x1f, 0x00, 0x76, 0x01, 0xcc]),
        divide: (0x028f_03e8, vec![0xf7, 0xb7, 0x0c, 0x01, 0x00, 0x00]),
        padding: (0x05f4_0966, vec![0xcc; 16]),
        modes: vec![(1280, 720), (1664, 936), (1920, 1080), (2560, 1440), (3840, 2160)],
    }
}

/// The length of the output block.
const OUTPUT_LEN: usize = 61;
/// The guard's length.
const GUARD_LEN: usize = 15;

/// What the output block's bytes say: the settings' width and height fields
/// (offsets from `rsi`) and the image offsets of the screen size's setter,
/// the screen's height and the function that answers a change of height.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Block {
    width_field: u32,
    height_field: u32,
    setter: u32,
    screen_height: u32,
    height_changed: u32,
}

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().expect("four bytes"))
}

/// The image offset a `rel32` ending at `end` of the block at `rva` leads to.
fn target(rva: u32, b: &[u8], end: usize) -> u32 {
    rva.wrapping_add(end as u32).wrapping_add(le32(b, end - 4))
}

/// The `rel32` from the end of an instruction at image offset `next` to `to`.
fn rel(to: u32, next: u32) -> [u8; 4] {
    to.wrapping_sub(next).to_le_bytes()
}

/// Reads the output block, if it holds the instructions this is written for:
/// ```text
///  0 mov ecx, [rip+d]        ; the screen's width
///  6 mov eax, [rsi+width]
/// 12 cmp ecx, eax ; jne 29
/// 16 mov edx, [rsi+height]
/// 22 call setter ; jmp 61
/// 29 mov edi, [rsi+height]
/// 35 mov ebp, [rip+d]        ; the screen's height, right after its width
/// 41 mov ecx, eax ; mov edx, edi
/// 45 call setter
/// 50 cmp ebp, edi ; je 61
/// 54 mov cl, 1 ; call height_changed
/// ```
fn block(rva: u32, b: &[u8]) -> Result<Block, &'static str> {
    let shape = b.len() == OUTPUT_LEN
        && b[0..2] == [0x8b, 0x0d]
        && b[6..8] == [0x8b, 0x86]
        && b[12..14] == [0x39, 0xc1]
        && (b[14], 16 + b[15] as usize) == (0x75, 29)
        && b[16..18] == [0x8b, 0x96]
        && b[22] == 0xe8
        && (b[27], 29 + b[28] as usize) == (0xeb, OUTPUT_LEN)
        && b[29..31] == [0x8b, 0xbe]
        && b[35..37] == [0x8b, 0x2d]
        && b[41..45] == [0x89, 0xc1, 0x89, 0xfa]
        && b[45] == 0xe8
        && b[50..52] == [0x39, 0xfd]
        && (b[52], 54 + b[53] as usize) == (0x74, OUTPUT_LEN)
        && b[54..57] == [0xb1, 0x01, 0xe8];
    if !shape {
        return Err("the output block is not the instructions it is written for");
    }
    let block = Block {
        width_field: le32(b, 8),
        height_field: le32(b, 18),
        setter: target(rva, b, 27),
        screen_height: target(rva, b, 41),
        height_changed: target(rva, b, OUTPUT_LEN),
    };
    if le32(b, 31) != block.height_field || target(rva, b, 50) != block.setter {
        return Err("the output block's two paths read different fields or call different setters");
    }
    if target(rva, b, 6) != block.screen_height.wrapping_sub(4) {
        return Err("the output block's screen width is not right before its height");
    }
    Ok(block)
}

/// Whether `table` is what this is written for (the image itself is compared
/// when the patch is placed).
pub fn fits(table: &Table) -> Result<(), &'static str> {
    block(table.output.0, &table.output.1)?;
    let p = &table.pool_check.1;
    if !(p.len() == 9 && p[0..2] == [0x48, 0x3d] && p[6..9] == [0x76, 0x01, 0xcc]) {
        return Err("the pool check is not `cmp rax, imm32 ; jbe +1 ; int3`");
    }
    let d = &table.divide.1;
    if !(d.len() == 6 && d[0..2] == [0xf7, 0xb7]) {
        return Err("the divide is not `div dword [rdi + disp32]`");
    }
    let pad = &table.padding.1;
    if pad.len() < GUARD_LEN || pad.iter().any(|&b| b != 0xcc) {
        return Err("the padding is not 15 or more int3 bytes");
    }
    if table.modes.is_empty() {
        return Err("no display mode");
    }
    Ok(())
}

/// The size the switch's value asks for: `<w>x<h>`, one of the title's modes,
/// and on the Series S profile at most 1920x1080 (its back buffers hold no
/// more). Says why where it is refused.
pub fn wanted(value: &str, table: &Table, series_s: bool) -> Result<(u32, u32), String> {
    let modes = || table.modes.iter().map(|(w, h)| format!("{w}x{h}")).collect::<Vec<_>>().join(", ");
    let size = value
        .trim()
        .split_once(['x', 'X'])
        .and_then(|(w, h)| Some((w.trim().parse::<u32>().ok()?, h.trim().parse::<u32>().ok()?)))
        .filter(|size| table.modes.contains(size))
        .ok_or_else(|| format!("{SWITCH}={value}: not one of the title's display modes ({})", modes()))?;
    if series_s && size.0 * size.1 > 1920 * 1080 {
        return Err(format!("{SWITCH}={value}: the Series S profile's back buffers hold 1920x1080 at most"));
    }
    Ok(size)
}

/// What goes at the output block for `width` x `height`: the size written
/// into the settings, then the title's own changed-size path.
fn output_code(rva: u32, b: Block, width: u32, height: u32) -> Vec<u8> {
    let mut c = Vec::with_capacity(OUTPUT_LEN);
    c.push(0xb8); // mov eax, width
    c.extend(width.to_le_bytes());
    c.extend([0x89, 0x86]); // mov [rsi+width], eax
    c.extend(b.width_field.to_le_bytes());
    c.push(0xbf); // mov edi, height
    c.extend(height.to_le_bytes());
    c.extend([0x89, 0xbe]); // mov [rsi+height], edi
    c.extend(b.height_field.to_le_bytes());
    title_path(&mut c, rva, b);
    c
}

/// The title's own path for a changed size, after the size is in `eax` and `edi`, up to the block's length.
fn title_path(c: &mut Vec<u8>, rva: u32, b: Block) {
    c.extend([0x8b, 0x2d]); // mov ebp, [the screen's height]
    c.extend(rel(b.screen_height, rva + c.len() as u32 + 4));
    c.extend([0x89, 0xc1, 0x89, 0xfa]); // mov ecx, eax ; mov edx, edi
    c.push(0xe8); // call setter
    c.extend(rel(b.setter, rva + c.len() as u32 + 4));
    c.extend([0x39, 0xfd, 0x74, (OUTPUT_LEN - (c.len() + 4)) as u8]); // cmp ebp, edi ; je end
    c.extend([0xb1, 0x01, 0xe8]); // mov cl, 1 ; call height_changed
    c.extend(rel(b.height_changed, rva + c.len() as u32 + 4));
    c.extend([0xeb, (OUTPUT_LEN - (c.len() + 2)) as u8]); // jmp end
    c.resize(OUTPUT_LEN, 0xcc);
}

/// The guard written into the padding: the divide, by 1 where the count is 0.
fn guard_code(divide: &[u8]) -> Vec<u8> {
    let mut c = vec![0x8b, 0x8f]; // mov ecx, [rdi+disp32]
    c.extend(&divide[2..6]);
    c.extend([0x85, 0xc9, 0x75, 0x02, 0xb1, 0x01]); // test ecx, ecx ; jnz +2 ; mov cl, 1
    c.extend([0xf7, 0xf1, 0xc3]); // div ecx ; ret
    c
}

/// A place to write: its offset, the bytes compared there and the bytes
/// written over them (as long).
pub type Site = (u32, Vec<u8>, Vec<u8>);

/// Every site with the bytes to write over it, for `width` x `height`.
pub fn sites(table: &Table, width: u32, height: u32) -> Result<Vec<Site>, &'static str> {
    fits(table)?;
    let (orva, obytes) = &table.output;
    let output = output_code(*orva, block(*orva, obytes)?, width, height);
    let mut pool = table.pool_check.1.clone();
    pool[6] = 0xeb; // jbe +1 -> jmp +1
    let (drva, dbytes) = &table.divide;
    let mut call = vec![0xe8];
    call.extend(rel(table.padding.0, drva + 5));
    call.push(0x90);
    let mut guard = guard_code(dbytes);
    guard.resize(table.padding.1.len(), 0xcc);
    Ok(vec![
        (*orva, obytes.clone(), output),
        (table.pool_check.0, table.pool_check.1.clone(), pool),
        (table.padding.0, table.padding.1.clone(), guard),
        (*drva, dbytes.clone(), call),
    ])
}

/// Sets the output size of the image mapped at `base` to `width` x `height`,
/// every site or none, before any title thread runs. Says why if nothing
/// was written.
#[cfg(windows)]
pub fn patch(base: u64, width: u32, height: u32, table: &Table) -> Result<(), String> {
    place(base, &sites(table, width, height)?)
}

/// Writes `sites` into the image mapped at `base`, every one or none, before any title thread runs.
#[cfg(windows)]
fn place(base: u64, sites: &[Site]) -> Result<(), String> {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let at = |rva: u32| (base + u64::from(rva)) as *mut u8;
    for (rva, old, _) in sites {
        // SAFETY: the image is mapped and the sites are in its code (the
        // profile's offsets, read before anything is written).
        let now = unsafe { std::slice::from_raw_parts(at(*rva), old.len()) };
        if now != &old[..] {
            return Err(format!("not the build the profile names (the bytes at {rva:#x} differ)"));
        }
    }
    // Every site is made writable before any is written, so a refusal leaves
    // the title as it was.
    let mut prot = vec![0u32; sites.len()];
    for (i, (rva, old, _)) in sites.iter().enumerate() {
        // SAFETY: the title's code; only its protection changes.
        if unsafe { VirtualProtect(at(*rva) as *const _, old.len(), PAGE_EXECUTE_READWRITE, &mut prot[i]) } == 0 {
            for j in (0..i).rev() {
                // SAFETY: as above; put back.
                unsafe { VirtualProtect(at(sites[j].0) as *const _, sites[j].1.len(), prot[j], &mut prot[j]) };
            }
            return Err("the title's code could not be made writable".into());
        }
    }
    // SAFETY: the sites are writable code of the title and no title thread
    // runs yet. Protections go back in reverse order (two sites may share a
    // page).
    unsafe {
        for (rva, _, new) in sites {
            std::ptr::copy_nonoverlapping(new.as_ptr(), at(*rva), new.len());
        }
        for (i, (rva, old, _)) in sites.iter().enumerate().rev() {
            VirtualProtect(at(*rva) as *const _, old.len(), prot[i], &mut prot[i]);
        }
        FlushInstructionCache(GetCurrentProcess(), std::ptr::null(), 0);
    }
    Ok(())
}

/// The switch of the interface's own plane (`1`: on; off by default).
///
/// The title lays its interface out for 3840x2160. On the Series S profile it shows it on a second plane of its own over
/// the world's; on the Series X profile, made for a 3840x2160 output, it draws it into the one plane, so that with a
/// smaller [`SWITCH`] the interface comes out larger than laid out, and parts of its menus lie over each other. With the
/// switch the title shows its interface on a second plane of 3840x2160 there too: its settings have a yes or no and a
/// size for that. The world's plane keeps its size, and the interface is laid over it after the upscale.
///
/// Where the settings keep the two, and the memory for both planes, are read from the title's own code ([`plane_fields`],
/// [`pool_choice`]), as the output size's fields are.
pub const HUD_1080P_SWITCH: &str = "WINMAC_HUD_1080P";

/// Whether [`HUD_1080P_SWITCH`] is `1`.
pub fn hud_1080p_wanted() -> bool {
    std::env::var(HUD_1080P_SWITCH).as_deref() == Ok("1")
}

/// How far back from [`Table::pool_check`] the choice of the shown planes' memory is looked for, in bytes.
const POOL_REACH: u32 = 1024;
/// The least memory that choice is about.
const POOL_LEAST: u32 = 16 << 20;

/// The title's choice of the shown planes' memory in the code before its pool check: one size for two planes and one for
/// a single plane, loaded one right after the other. Gives where the four bytes of each are and the larger size. `None`
/// unless there is exactly one such pair.
fn pool_choice(code: &[u8]) -> Option<([usize; 2], u32)> {
    let load = |at: usize| {
        let b = code.get(at..at + 5)?;
        let size = le32(b, 1);
        ((0xb8..=0xbf).contains(&b[0]) && size >= POOL_LEAST && size.trailing_zeros() >= 20).then_some(size)
    };
    let mut found = None;
    for at in 0..code.len() {
        let (Some(first), Some(second)) = (load(at), load(at + 5)) else { continue };
        if first == second || code[at] == code[at + 5] || found.is_some() {
            return None;
        }
        found = Some(([at + 1, at + 6], first.max(second)));
    }
    found
}

/// The memory for the interface's plane and a world of `width` x `height`: the title's own for two planes (`own`) has room
/// for a world of 1920x1080. A larger one gets what three pictures of it are larger, in steps of 8 MiB.
fn both_planes(own: u32, width: u32, height: u32) -> u32 {
    let more = (u64::from(width) * u64::from(height)).saturating_sub(1920 * 1080) * 4 * 3;
    own + (more.div_ceil(8 << 20) << 23) as u32
}

/// How far before the output size the settings keep the second plane's, in bytes, and the room its fields take.
const PLANE_REACH: std::ops::RangeInclusive<u32> = PLANE_FIELDS..=64;
const PLANE_FIELDS: u32 = 12;

/// Where the title's settings keep whether its interface has a plane of its own: one byte, and 4 bytes after it that
/// plane's width and height, four bytes each. One place in the title's code compares that byte with 0 and right after it
/// takes the addresses of the two numbers, by the same register. Gives the fields (offsets from the settings) of every
/// such place shortly before the output size's (`width_field`).
fn plane_fields(code: &[u8], width_field: u32) -> Vec<u32> {
    let field = |b: &[u8]| {
        // cmp byte ptr [r+field], 0
        if b[0] != 0x80 || b[1] & 0xf8 != 0xb8 || b[1] & 7 == 4 || b[6] != 0 {
            return None;
        }
        let field = le32(b, 2);
        // lea a, [r+field+4]; lea b, [r+field+8]
        let next = |at: usize, after: u32| {
            b[at] & 0xfb == 0x48
                && b[at + 1] == 0x8d
                && b[at + 2] & 0xc7 == 0x80 | b[1] & 7
                && le32(b, at + 3) == field.wrapping_add(after)
        };
        (next(7, 4) && next(14, 8) && PLANE_REACH.contains(&width_field.wrapping_sub(field))).then_some(field)
    };
    code.windows(21).filter_map(field).collect()
}

/// The size of the interface's plane.
const PLANE_SIZE: [u32; 2] = [3840, 2160];

/// Whether what the settings hold there ([`plane_fields`]) can be those two: a yes or no, and no size or a picture's.
fn plausible(shown: u8, size: [u32; 2]) -> bool {
    shown <= 1 && (size == [0, 0] || size.iter().all(|side| (480..=7680).contains(side)))
}

/// What goes at the output block to have `enter` write the settings: a call of it, then the title's own path for a
/// changed size, with the size read back from the settings.
fn calling_code(rva: u32, b: Block, enter: u64) -> Vec<u8> {
    let mut c = Vec::with_capacity(OUTPUT_LEN);
    c.extend([0x48, 0xb8]); // mov rax, enter
    c.extend(enter.to_le_bytes());
    c.extend([0xff, 0xd0]); // call rax
    c.extend([0x8b, 0x86]); // mov eax, [rsi+width]
    c.extend(b.width_field.to_le_bytes());
    c.extend([0x8b, 0xbe]); // mov edi, [rsi+height]
    c.extend(b.height_field.to_le_bytes());
    title_path(&mut c, rva, b);
    c
}

/// The title's own second plane, asked for in its settings.
#[cfg(windows)]
mod plane {
    use super::PLANE_SIZE;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU8, Ordering};

    /// The output size, and where the settings keep it and what they say of the plane ([`super::plane_fields`]).
    pub struct Asked {
        pub size: [u32; 2],
        pub at: [u32; 2],
        pub plane: u32,
    }
    pub static ASKED: OnceLock<Asked> = OnceLock::new();

    /// Called by the title's output block with its settings in `rsi`: keeps every register the block may still read.
    #[unsafe(naked)]
    pub unsafe extern "system" fn enter() {
        core::arch::naked_asm!(
            "push r8",
            "push r9",
            "push r10",
            "push r11",
            "sub rsp, 0x88",
            "movaps [rsp + 0x20], xmm0",
            "movaps [rsp + 0x30], xmm1",
            "movaps [rsp + 0x40], xmm2",
            "movaps [rsp + 0x50], xmm3",
            "movaps [rsp + 0x60], xmm4",
            "movaps [rsp + 0x70], xmm5",
            "mov rcx, rsi",
            "call {write}",
            "movaps xmm0, [rsp + 0x20]",
            "movaps xmm1, [rsp + 0x30]",
            "movaps xmm2, [rsp + 0x40]",
            "movaps xmm3, [rsp + 0x50]",
            "movaps xmm4, [rsp + 0x60]",
            "movaps xmm5, [rsp + 0x70]",
            "add rsp, 0x88",
            "pop r11",
            "pop r10",
            "pop r9",
            "pop r8",
            "ret",
            write = sym write,
        )
    }

    /// Writes the output size into the title's settings and says yes to its second plane.
    unsafe extern "system" fn write(settings: *mut u8) {
        let Some(asked) = ASKED.get() else { return };
        let at = |field: u32| settings.wrapping_add(field as usize);
        // SAFETY: the title's settings, which its output block has in `rsi`: it reads both fields itself.
        unsafe {
            at(asked.at[0]).cast::<u32>().write_unaligned(asked.size[0]);
            at(asked.at[1]).cast::<u32>().write_unaligned(asked.size[1]);
        }
        let (shown, size) = (at(asked.plane), at(asked.plane + 4).cast::<[u32; 2]>());
        // SAFETY: fields of the same settings, before the ones above.
        let done = unsafe {
            super::plausible(shown.read(), size.read_unaligned()) && {
                size.write_unaligned(PLANE_SIZE);
                shown.write(1);
                true
            }
        };
        // The title comes here more than once while it starts.
        static SAID: AtomicU8 = AtomicU8::new(0);
        let now = 1 + u8::from(done);
        if SAID.swap(now, Ordering::Relaxed) != now {
            let line = if done {
                "the title's settings now ask for it"
            } else {
                "left out: the title's settings do not hold it where they should, so the interface comes out larger"
            };
            println!("hud 1080p      {line} ({})", super::HUD_1080P_SWITCH);
        }
    }
}

/// Sets the output size of the image mapped at `base` to `width` x `height` as [`patch`] does, and has the title show its
/// interface on its own second plane of 3840x2160 over it: beside the output size it writes the title's own settings for
/// that, and it gives the shown planes the memory the title itself has for two. Every site or none, before any title
/// thread runs. Gives the planes' memory in MiB.
#[cfg(windows)]
pub fn patch_with_plane(base: u64, info: &ImageInfo, width: u32, height: u32, table: &Table) -> Result<u32, String> {
    // SAFETY: inside the mapped image, whose sections `info` lists.
    let mapped = |rva: u32, len: u32| unsafe {
        std::slice::from_raw_parts((base + u64::from(rva)) as *const u8, len as usize)
    };
    let mut sites = sites(table, width, height)?;
    let b = block(table.output.0, &table.output.1)?;
    let code = info.sections.iter().filter(|s| s.characteristics & section_flags::MEM_EXECUTE != 0);
    let fields: Vec<u32> =
        code.flat_map(|s| plane_fields(mapped(s.rva, s.virtual_size.min(s.file_size)), b.width_field)).collect();
    let [plane] = fields[..] else {
        return Err(format!("{} places in the title's code ask for the second plane, not one", fields.len()));
    };
    let first = table.pool_check.0.checked_sub(POOL_REACH).ok_or("the pool check is too near the image's start")?;
    let code = mapped(first, POOL_REACH);
    let (sizes, own) = pool_choice(code).ok_or("the title's choice of the planes' memory was not found")?;
    let bytes = both_planes(own, width, height);
    // Both of the choice's sizes: whichever the title takes now has room for a world larger than 1920x1080 too.
    for at in sizes {
        sites.push((first + at as u32, code[at..at + 4].to_vec(), bytes.to_le_bytes().to_vec()));
    }
    let asked = plane::Asked { size: [width, height], at: [b.width_field, b.height_field], plane };
    plane::ASKED.set(asked).map_err(|_| "asked for twice")?;
    sites[0].2 = calling_code(table.output.0, b, plane::enter as *const () as u64);
    place(base, &sites)?;
    Ok(bytes >> 20)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_table_fits() {
        assert_eq!(fits(&built_in()), Ok(()));
    }

    /// A made-up title: the block at 0x1000 with fields 0x30 and 0x34, the
    /// setter at 0x5000, the screen's width and height at 0x9000 and 0x9004,
    /// the height's function at 0x6000.
    fn table() -> Table {
        let rva = 0x1000u32;
        let mut b = vec![0x8b, 0x0d];
        b.extend(rel(0x9000, rva + 6));
        b.extend([0x8b, 0x86, 0x30, 0, 0, 0, 0x39, 0xc1, 0x75, 0x0d, 0x8b, 0x96, 0x34, 0, 0, 0, 0xe8]);
        b.extend(rel(0x5000, rva + 27));
        b.extend([0xeb, 0x20, 0x8b, 0xbe, 0x34, 0, 0, 0, 0x8b, 0x2d]);
        b.extend(rel(0x9004, rva + 41));
        b.extend([0x89, 0xc1, 0x89, 0xfa, 0xe8]);
        b.extend(rel(0x5000, rva + 50));
        b.extend([0x39, 0xfd, 0x74, 0x07, 0xb1, 0x01, 0xe8]);
        b.extend(rel(0x6000, rva + 61));
        Table {
            output: (rva, b),
            pool_check: (0x2000, vec![0x48, 0x3d, 0xff, 0xff, 0x1f, 0x00, 0x76, 0x01, 0xcc]),
            divide: (0x3000, vec![0xf7, 0xb7, 0x0c, 0x01, 0x00, 0x00]),
            padding: (0x4000, vec![0xcc; 16]),
            modes: vec![(1280, 720), (1664, 936), (1920, 1080), (2560, 1440), (3840, 2160)],
        }
    }

    #[test]
    fn the_block_is_read_from_its_bytes() {
        let t = table();
        let b = block(t.output.0, &t.output.1).unwrap();
        let want =
            Block { width_field: 0x30, height_field: 0x34, setter: 0x5000, screen_height: 0x9004, height_changed: 0x6000 };
        assert_eq!(b, want);
        assert_eq!(fits(&t), Ok(()));
    }

    #[test]
    fn other_instructions_are_refused() {
        let mut t = table();
        t.output.1[22] = 0x90;
        assert!(fits(&t).is_err());
        let mut t = table();
        t.output.1[31] = 0x38; // the else path reads another field
        assert!(fits(&t).is_err());
        let mut t = table();
        t.pool_check.1[8] = 0x90;
        assert!(fits(&t).is_err());
        let mut t = table();
        t.divide.1[1] = 0xb6;
        assert!(fits(&t).is_err());
        let mut t = table();
        t.padding.1.truncate(14);
        assert!(fits(&t).is_err());
    }

    #[test]
    fn the_new_block_writes_the_size_and_keeps_the_titles_path() {
        let t = table();
        let rva = t.output.0;
        let s = sites(&t, 1280, 720).unwrap();
        let (_, old, c) = &s[0];
        assert_eq!(c.len(), old.len());
        assert_eq!(c[0], 0xb8);
        assert_eq!(le32(c, 1), 1280);
        assert_eq!(c[5..7], [0x89, 0x86]);
        assert_eq!(le32(c, 7), 0x30);
        assert_eq!(c[11], 0xbf);
        assert_eq!(le32(c, 12), 720);
        assert_eq!(c[16..18], [0x89, 0xbe]);
        assert_eq!(le32(c, 18), 0x34);
        assert_eq!(c[22..24], [0x8b, 0x2d]);
        assert_eq!(target(rva, c, 28), 0x9004);
        assert_eq!(c[32], 0xe8);
        assert_eq!(target(rva, c, 37), 0x5000);
        assert_eq!(c[37..40], [0x39, 0xfd, 0x74]);
        assert_eq!(41 + c[40] as usize, OUTPUT_LEN, "je lands at the end");
        assert_eq!(c[41..44], [0xb1, 0x01, 0xe8]);
        assert_eq!(target(rva, c, 48), 0x6000);
        assert_eq!((c[48], 50 + c[49] as usize), (0xeb, OUTPUT_LEN), "jmp lands at the end");
        assert!(c[50..].iter().all(|&b| b == 0xcc));
    }

    #[test]
    fn the_check_jumps_and_the_divide_calls_its_guard() {
        let t = table();
        let s = sites(&t, 1280, 720).unwrap();
        assert_eq!(s[1].2, [0x48, 0x3d, 0xff, 0xff, 0x1f, 0x00, 0xeb, 0x01, 0xcc]);
        let guard = &s[2].2;
        assert_eq!(guard.len(), 16);
        let want = [0x8b, 0x8f, 0x0c, 0x01, 0, 0, 0x85, 0xc9, 0x75, 0x02, 0xb1, 0x01, 0xf7, 0xf1, 0xc3];
        assert_eq!(guard[..GUARD_LEN], want);
        assert_eq!(guard[GUARD_LEN], 0xcc);
        let call = &s[3].2;
        assert_eq!(call.len(), 6);
        assert_eq!(call[0], 0xe8);
        assert_eq!(target(0x3000, call, 5), 0x4000);
        assert_eq!(call[5], 0x90);
        for (_, old, new) in &s {
            assert_eq!(old.len(), new.len());
        }
    }

    #[test]
    fn the_switch_takes_a_display_mode() {
        let t = table();
        assert_eq!(wanted("1280x720", &t, true), Ok((1280, 720)));
        assert_eq!(wanted(" 1664X936 ", &t, true), Ok((1664, 936)));
        assert!(wanted("1600x900", &t, true).is_err());
        assert!(wanted("720p", &t, true).is_err());
        assert!(wanted("2560x1440", &t, true).is_err(), "more than a Series S holds");
        assert_eq!(wanted("2560x1440", &t, false), Ok((2560, 1440)));
    }

    /// The one place that asks for the second plane: a comparison of the byte at `field`, then two addresses.
    fn plane_code(field: u32, base: u8) -> Vec<u8> {
        let mut c = vec![0x80, 0xb8 | base];
        c.extend(field.to_le_bytes());
        c.push(0);
        for (modrm, after) in [(0x80 | base, 4), (0x88 | base, 8)] {
            c.extend([0x48, 0x8d, modrm]);
            c.extend((field + after).to_le_bytes());
        }
        c
    }

    #[test]
    fn the_second_planes_settings_are_found_by_the_code_that_asks_for_them() {
        let around = |c: &[u8]| [&[0x90; 5][..], c, &[0xc3; 9]].concat();
        let good = plane_code(0x120, 3);
        assert_eq!(plane_fields(&around(&good), 0x140), [0x120]);
        assert_eq!(plane_fields(&good, 0x140), [0x120], "nothing around it");
        assert_eq!(plane_fields(&[good.clone(), good.clone()].concat(), 0x140), [0x120, 0x120], "two are not one");
        assert_eq!(plane_fields(&good, 0x12c), [0x120], "right before the output size");
        // Too near for its three numbers, behind the output size, and too far before it.
        for width_field in [0x128, 0x120, 0x100, 0x120 + 65] {
            assert!(plane_fields(&good, width_field).is_empty(), "{width_field:#x}");
        }
        // Another number compared with, another register, another field, a stack address, a load for an address.
        for (at, byte) in [(6, 1), (9, 0x81), (16, 0x89), (10, 0x28), (17, 0x2c), (1, 0xbc), (8, 0x8b), (15, 0x8b)] {
            let mut other = good.clone();
            other[at] = byte;
            assert!(plane_fields(&around(&other), 0x140).is_empty(), "byte {at}");
        }
        assert!(plane_fields(&good[..20], 0x140).is_empty());
        assert!(plane_fields(&[], 0x140).is_empty());
    }

    /// The title's choice between the memory for two planes (`two` MiB) and for one.
    fn choice(two: u32, one: u32) -> Vec<u8> {
        let mut c = vec![0x84, 0xc0, 0xb9];
        c.extend((one << 20).to_le_bytes());
        c.push(0xbe);
        c.extend((two << 20).to_le_bytes());
        c.extend([0x0f, 0x44, 0xf1]);
        c
    }

    #[test]
    fn both_of_the_planes_memories_are_found_with_the_larger_ones_size() {
        assert_eq!(pool_choice(&choice(48, 32)), Some(([3, 8], 48 << 20)));
        assert_eq!(pool_choice(&choice(32, 48)), Some(([3, 8], 48 << 20)));
        assert_eq!(pool_choice(&choice(48, 48)), None, "nothing to choose");
        assert_eq!(pool_choice(&choice(48, 8)), None, "too little for a picture");
        assert_eq!(pool_choice(&[choice(48, 32), choice(48, 32)].concat()), None, "two choices");
        assert_eq!(pool_choice(&choice(48, 32)[..11]), None);
        let mut same_register = choice(48, 32);
        same_register[7] = 0xb9;
        assert_eq!(pool_choice(&same_register), None);
    }

    #[test]
    fn both_planes_have_room_for_a_larger_world() {
        let own = 48 << 20;
        for (w, h, want) in [(1280, 720, 48), (1920, 1080, 48), (2560, 1440, 72)] {
            assert_eq!(both_planes(own, w, h) >> 20, want, "{w}x{h}");
        }
    }

    #[test]
    fn only_settings_that_can_be_the_planes_are_written() {
        for (shown, size) in [(0, [0, 0]), (1, [3840, 2160]), (1, [1920, 1080]), (0, [640, 480])] {
            assert!(plausible(shown, size), "{shown} {size:?}");
        }
        for (shown, size) in [(2, [0, 0]), (0, [0, 2160]), (1, [3840, 0]), (0, [1, 1]), (1, [70000, 2160])] {
            assert!(!plausible(shown, size), "{shown} {size:?}");
        }
    }

    #[test]
    fn the_calling_block_reads_the_size_back_and_keeps_the_titles_path() {
        let t = table();
        let (rva, old) = &t.output;
        let b = block(*rva, old).unwrap();
        let c = calling_code(*rva, b, 0x1122_3344_5566_7788);
        assert_eq!(c.len(), OUTPUT_LEN);
        assert_eq!(c[..2], [0x48, 0xb8]);
        assert_eq!(c[2..10], 0x1122_3344_5566_7788u64.to_le_bytes());
        assert_eq!(c[10..14], [0xff, 0xd0, 0x8b, 0x86]);
        assert_eq!(le32(&c, 14), 0x30);
        assert_eq!(c[18..20], [0x8b, 0xbe]);
        assert_eq!(le32(&c, 20), 0x34);
        // From here on what `output_code` has after its two writes.
        let plain = sites(&t, 1280, 720).unwrap()[0].2.clone();
        assert_eq!((c[24], plain[22]), (0x8b, 0x8b));
        assert_eq!(target(*rva, &c, 30), target(*rva, &plain, 28));
        assert!(c[52..].iter().all(|&b| b == 0xcc));
    }

    /// A made-up image with the block and the code around it, patched and run.
    #[cfg(windows)]
    #[test]
    fn the_patched_block_writes_the_settings_and_goes_on() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};
        let t = table();
        // SAFETY: a fresh allocation of ours.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 0xa000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) };
        assert!(!base.is_null());
        let at = |rva: usize| base.cast::<u8>().wrapping_add(rva);
        // SAFETY: every place below is inside the allocation, which this test alone uses.
        let put = |rva: usize, bytes: &[u8]| unsafe { at(rva).copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
        // SAFETY: as above.
        let word = |rva: usize| unsafe { at(rva).cast::<u32>().read_unaligned() };
        for (rva, bytes) in [&t.output, &t.pool_check, &t.divide, &t.padding] {
            put(*rva as usize, bytes);
        }
        put(0x100, &plane_code(0x10, 3));
        put(0x1f00, &choice(48, 32));
        // A function around the block: push rsi, rdi, rbp ; sub rsp, 0x20 ; mov rsi, rcx ; jmp block. After it back again.
        let mut enter = vec![0x56, 0x57, 0x55, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xce, 0xe9];
        enter.extend(rel(0x1000, 0x200 + 15));
        put(0x200, &enter);
        put(0x1000 + OUTPUT_LEN, &[0x48, 0x83, 0xc4, 0x20, 0x5d, 0x5f, 0x5e, 0xc3]);
        // The setter: mov [0x9000], ecx ; mov [0x9004], edx ; ret. The height's function: mov [0x9008], cl ; ret.
        let mut setter = vec![0x89, 0x0d];
        setter.extend(rel(0x9000, 0x5006));
        setter.extend([0x89, 0x15]);
        setter.extend(rel(0x9004, 0x500c));
        setter.push(0xc3);
        put(0x5000, &setter);
        let mut height_changed = vec![0x88, 0x0d];
        height_changed.extend(rel(0x9008, 0x6006));
        height_changed.push(0xc3);
        put(0x6000, &height_changed);

        let info = crate::masked::tests::exec_info(0, 0x8000);
        assert_eq!(patch_with_plane(base as u64, &info, 2560, 1440, &t), Ok(72));
        assert_eq!((word(0x1f03) >> 20, word(0x1f08) >> 20), (72, 72), "the memory for both, whatever is chosen");

        // SAFETY: the function put together above, which takes the settings in `rcx`.
        let run: extern "system" fn(*mut u32) = unsafe { std::mem::transmute(at(0x200)) };
        let mut settings = [0u32; 16];
        settings[3] = 7; // before the plane's
        settings[12..14].copy_from_slice(&[3840, 2160]);
        run(settings.as_mut_ptr());
        let mut want = [0u32; 16];
        want[3] = 7;
        want[4..7].copy_from_slice(&[1, 3840, 2160]);
        want[12..14].copy_from_slice(&[2560, 1440]);
        assert_eq!(settings, want);
        assert_eq!((word(0x9000), word(0x9004), word(0x9008)), (2560, 1440, 1), "the title's own path");

        // Settings that hold something else there keep it, and the output size is set all the same.
        settings[4..7].copy_from_slice(&[5, 6, 7]);
        settings[12..14].copy_from_slice(&[3840, 2160]);
        run(settings.as_mut_ptr());
        assert_eq!(settings[4..7], [5, 6, 7]);
        assert_eq!(settings[12..14], [2560, 1440]);
    }
}
