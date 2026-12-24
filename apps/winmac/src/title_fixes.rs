//! Two fixes of the title's own races (ported from WinMac upstream `029764c`, GPL-3.0-or-later, hardened with one atomic
//! store of the rain's range and a way back to the title's own getter before the first one):
//!
//! - **Range allocator (`WINMAC_RANGE_FIX`, on unless `0`):** the function that gives a slot its range reads the slot's
//!   two sizes outside the allocator's lock, so two workers can both pass the size test and overwrite a live node (a
//!   cycle in the free list that hangs, or a link of -1 that is followed). Here it runs under the allocator's own
//!   recursive lock, and the test of a free node no longer takes -1 for one.
//! - **Rain height range (`WINMAC_RAIN_RANGE_FIX`, on unless `0`):** in rain the height map's build reads `[top, bottom]`
//!   when the render thread records it, after the next tick may have overwritten them (the ground fog jumps for one
//!   frame). Both floats are kept in one `AtomicU64` as the view is prepared, and the build's two reads get the kept
//!   ones (the title's own until the first view was prepared).
//!
//! Where these functions are and which bytes stand there is not part of WinMac: it comes from the user's title profile
//! (`[range_fix]`, `[rain_fix]`; `crate::tables`), whose BLAKE3 was compared with the executable's. Without the section
//! the title stays as it is, and a line says so. Every site is compared byte for byte before anything is written.
#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use crate::tables::Entry;

/// The range allocator's functions, lock and test, from the profile's `[range_fix]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangeFix {
    /// `(allocator, size, slot) -> slot's range`.
    pub slot_ensure: Entry,
    /// The allocator's recursive critical section, its lock and its unlock.
    pub lock_object: usize,
    pub lock: usize,
    pub unlock: usize,
    /// The free node's test: its offset, the bytes there and the bytes put there.
    pub free_node: (u32, Vec<u8>, Vec<u8>),
}

/// The rain view's functions, from the profile's `[rain_fix]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RainFix {
    /// `(view) -> byte`: writes the range into the view.
    pub prepare: Entry,
    /// The height map's two calls of the view's getter, each followed by a load of one of the two floats.
    pub reads: [(usize, [u8; 5]); 2],
    /// Top (`+0`) and bottom (`+4`) in the view.
    pub range_at: usize,
}

#[allow(dead_code)]
static SLOT_ENSURE_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
#[allow(dead_code)]
static LOCK_AT: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];
#[allow(dead_code)]
static RAIN_PREPARE_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
#[allow(dead_code)]
static RAIN_GETTER_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// [`RainFix::range_at`], kept before the hooks are placed.
#[allow(dead_code)]
static RANGE_AT: AtomicUsize = AtomicUsize::new(0);
/// Packed `[top: u32, bottom: u32]` in little-endian layout so both floats
/// update atomically in a single 64-bit store without torn reads.
#[allow(dead_code)]
static RANGE_PAIR: AtomicU64 = AtomicU64::new(0);
#[allow(dead_code)]
static RANGE_READY: AtomicBool = AtomicBool::new(false);

fn wanted(var: &str) -> bool {
    !matches!(
        std::env::var(var).ok().as_deref().map(str::trim),
        Some("0" | "off" | "false" | "no")
    )
}

/// Where the direct call `insn` at `rva` goes.
fn call_target_rva(rva: usize, insn: [u8; 5]) -> Option<usize> {
    if insn[0] != 0xE8 {
        return None;
    }
    let rel = i32::from_le_bytes([insn[1], insn[2], insn[3], insn[4]]);
    usize::try_from(rva as i64 + 5 + i64::from(rel)).ok()
}

/// The getter both reads of `rain` call, or why it is none.
fn rain_getter(rain: &RainFix) -> Result<usize, String> {
    let [first, second] = rain.reads.map(|(rva, insn)| call_target_rva(rva, insn));
    match (first, second) {
        (Some(a), Some(b)) if a == b => Ok(a),
        (Some(_), Some(_)) => Err("the two reads call different functions".to_owned()),
        _ => Err("a read is not a direct call".to_owned()),
    }
}

/// Places both fixes in the image at `base` where the title profile in use has their sections. On by default;
/// `WINMAC_RANGE_FIX=0` and `WINMAC_RAIN_RANGE_FIX=0` leave each out.
///
/// # Safety
/// `base` is the mapped title image; no title thread runs yet.
#[cfg(windows)]
pub unsafe fn install(base: usize) {
    if wanted("WINMAC_RANGE_FIX") {
        let line = match crate::tables::range_fix(None) {
            None => "left out: no [range_fix] in a title profile".to_owned(),
            // SAFETY: the caller's promise.
            Some(table) => match table.and_then(|t| unsafe { range_allocator(base, &t) }) {
                Ok(()) => "on (slot ensure under its lock, -1 never a free node)".to_owned(),
                Err(why) => format!("left out: {why}"),
            },
        };
        println!("range fix      {line}");
    }
    if wanted("WINMAC_RAIN_RANGE_FIX") {
        let line = match crate::tables::rain_fix(None) {
            None => "left out: no [rain_fix] in a title profile".to_owned(),
            // SAFETY: the caller's promise.
            Some(table) => match table.and_then(|t| unsafe { rain_range(base, &t) }) {
                Ok(()) => "on (height range snapshotted atomically with the rain view)".to_owned(),
                Err(why) => format!("left out: {why}"),
            },
        };
        println!("rain fix       {line}");
    }
}

#[cfg(not(windows))]
#[allow(dead_code)]
pub unsafe fn install(_base: usize) {}

#[cfg(windows)]
type LockFn = unsafe extern "system" fn(usize);
#[cfg(windows)]
type SlotEnsureFn = unsafe extern "system" fn(usize, u32, usize) -> usize;

#[cfg(windows)]
unsafe extern "system" fn slot_ensure_locked(this: usize, size: u32, slot: usize) -> usize {
    // SAFETY: stored before the detour was placed, never changed after.
    unsafe {
        let [object, lock, unlock] = [0, 1, 2].map(|i| LOCK_AT[i].load(Ordering::Relaxed));
        let lock: LockFn = std::mem::transmute(lock);
        let unlock: LockFn = std::mem::transmute(unlock);
        let original: SlotEnsureFn = std::mem::transmute(SLOT_ENSURE_ORIGINAL.load(Ordering::Acquire));
        lock(object);
        let out = original(this, size, slot);
        unlock(object);
        out
    }
}

#[cfg(windows)]
unsafe fn range_allocator(base: usize, t: &RangeFix) -> Result<(), String> {
    // Both sites compared before either is written.
    let (at, old, new) = &t.free_node;
    // SAFETY: inside the mapped image (the profile's check).
    let head = unsafe { std::slice::from_raw_parts((base + *at as usize) as *const u8, old.len()) };
    if head != &old[..] {
        return Err(format!("the free-node check at title+{at:#x} is not as expected"));
    }
    LOCK_AT[0].store(base + t.lock_object, Ordering::Relaxed);
    LOCK_AT[1].store(base + t.lock, Ordering::Relaxed);
    LOCK_AT[2].store(base + t.unlock, Ordering::Relaxed);
    // SAFETY: the image's slot ensure, its prologue compared by `detour`; no title thread runs.
    unsafe {
        winmac_loader::detour::detour(
            base + t.slot_ensure.rva,
            &t.slot_ensure.entry,
            &t.slot_ensure.rip_relative,
            slot_ensure_locked as *const () as usize,
            &SLOT_ENSURE_ORIGINAL,
        )
    }
    .map_err(|e| format!("slot ensure not hooked: {e}"))?;
    if !winmac_loader::patch_code(base as u64, *at, old, new) {
        return Err("slot ensure locked, but the free-node check not patched".to_owned());
    }
    Ok(())
}

#[cfg(windows)]
extern "system" fn rain_prepared(phase: usize) -> u64 {
    // SAFETY: the function as it was, with its own argument.
    let original: extern "system" fn(usize) -> u64 =
        unsafe { std::mem::transmute(RAIN_PREPARE_ORIGINAL.load(Ordering::Acquire)) };
    let result = original(phase);
    if phase != 0 {
        // SAFETY: two floats of the rain phase object, read as little-endian u64 bits.
        let packed = unsafe { ((phase + RANGE_AT.load(Ordering::Relaxed)) as *const u64).read_unaligned() };
        RANGE_PAIR.store(packed, Ordering::Release);
        RANGE_READY.store(true, Ordering::Release);
    }
    result
}

#[cfg(windows)]
extern "system" fn rain_range_read() -> usize {
    if !RANGE_READY.load(Ordering::Acquire) {
        let orig = RAIN_GETTER_ORIGINAL.load(Ordering::Acquire);
        if orig != 0 {
            // SAFETY: original rain phase getter, same zero-arg signature.
            let getter: extern "system" fn() -> usize = unsafe { std::mem::transmute(orig) };
            return getter();
        }
    }
    // Little-endian `[top, bottom]` live at `&RANGE_PAIR + 0` and `+ 4`,
    // so `[rax + range_at]` reads `top` and `[rax + range_at + 4]` reads `bottom`.
    (&RANGE_PAIR as *const AtomicU64 as usize).wrapping_sub(RANGE_AT.load(Ordering::Relaxed))
}

#[cfg(windows)]
unsafe fn rain_range(base: usize, t: &RainFix) -> Result<(), String> {
    let getter = rain_getter(t)?;
    for (rva, bytes) in t.reads {
        // SAFETY: inside the mapped image; only read.
        if unsafe { std::slice::from_raw_parts((base + rva) as *const u8, 5) } != bytes {
            return Err(format!("the height-map build's call at title+{rva:#x} is not as expected"));
        }
    }
    RANGE_AT.store(t.range_at, Ordering::Relaxed);
    RAIN_GETTER_ORIGINAL.store(base + getter, Ordering::Release);
    // SAFETY: the image's rain prepare, its prologue compared by `detour`.
    unsafe {
        winmac_loader::detour::detour(
            base + t.prepare.rva,
            &t.prepare.entry,
            &t.prepare.rip_relative,
            rain_prepared as *const () as usize,
            &RAIN_PREPARE_ORIGINAL,
        )
    }
    .map_err(|e| format!("rain prepare not hooked: {e}"))?;
    for (rva, bytes) in t.reads {
        // SAFETY: a direct call of this image, compared above; the hook has
        // the getter's signature; no title thread runs.
        unsafe {
            winmac_loader::detour::call_site(base + rva, &bytes, rain_range_read as *const () as usize)
        }
        // The first call already changed: both reads must agree.
        .unwrap_or_else(|e| panic!("rain fix: call at title+{rva:#x} not changed after it was compared: {e}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(from: usize, to: usize) -> (usize, [u8; 5]) {
        let [a, b, c, d] = ((to as i64 - from as i64 - 5) as i32).to_le_bytes();
        (from, [0xE8, a, b, c, d])
    }

    // Invented offsets.
    fn rain(reads: [(usize, [u8; 5]); 2]) -> RainFix {
        RainFix { prepare: Entry { rva: 0x1000, entry: vec![0x90; 6], rip_relative: Vec::new() }, reads, range_at: 0x40 }
    }

    #[test]
    fn the_rain_reads_are_calls_of_one_getter() {
        assert_eq!(rain_getter(&rain([call(0x3000, 0x1200), call(0x3013, 0x1200)])), Ok(0x1200));
        assert_eq!(rain_getter(&rain([call(0x100, 0x9000), call(0x9100, 0x9000)])), Ok(0x9000));
        assert!(rain_getter(&rain([call(0x3000, 0x1200), call(0x3013, 0x1201)])).is_err());
        let jump = (0x3013, [0xE9, 0, 0, 0, 0]);
        assert!(rain_getter(&rain([call(0x3000, 0x1200), jump])).is_err());
    }

    #[test]
    fn atomic_u64_pair_layout_matches_top_and_bottom_offsets() {
        for range_at in [0usize, 0x40, 0x1238] {
            let pair = AtomicU64::new(0);
            let top = 123.5f32.to_bits();
            let bot = (-42.25f32).to_bits();
            pair.store(u64::from(top) | (u64::from(bot) << 32), Ordering::Release);
            let base = (&pair as *const AtomicU64 as usize).wrapping_sub(range_at);
            // SAFETY: `base.wrapping_add(range_at)` points back to `pair` (8 bytes).
            let read_top = unsafe { *(base.wrapping_add(range_at) as *const u32) };
            let read_bot = unsafe { *(base.wrapping_add(range_at + 4) as *const u32) };
            assert_eq!((read_top, read_bot), (top, bot));
        }
    }
}
