//! The library's end: what each entry does. An entry gets one pointer to its
//! struct of [`super::abi`] and returns 0; how it went is in the struct.
//!
//! An entry touches the memory it is given and nothing beside it. That is
//! memory of ours (packets, samples), with one exception, a DirectStorage
//! request's destination: a title page can be write-protected by our own
//! watch, and a fault below the unix line does not reach the handler that
//! would lift the protection, so the caller opens those pages first
//! (`winmac_gpu::kernel_will_write`), as it does for the kernel's writes and
//! for the Metal bridge's `inflate`.
//!
//! The thread keeps x86's memory order below the unix line (measured with
//! Apple's CrossArchitecture 4.0b4). For one that would not, each entry ends
//! with a barrier, so that who learns of the result by a later store of the
//! caller's finds the result there. The floating-point mode comes along too
//! (Wine's call leaves FPCR alone, and a translator sets it up as x86 has
//! it): each entry that computes with it works in the plain mode ([`Mode`]).
//! BCPack has whole numbers only and stays in the caller's: where a fault
//! ends its entry, Wine returns from there with the mode of that moment, and
//! translated code in another mode than its own computes wrongly.
//!
//! The thread is the caller's, on Wine's stack for unix calls (1 MiB), and a
//! panic must not unwind into Wine: it is caught, and the entry says "not
//! ok", which the caller takes for a packet or stream that does not decode.
use super::abi::*;
use super::mode::Mode;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};

pub type Entry = unsafe extern "C" fn(*mut c_void) -> i32;

/// What Wine looks for in the library.
#[unsafe(no_mangle)]
#[allow(non_upper_case_globals)]
pub static __wine_unix_call_funcs: [Entry; ENTRIES] = [
    init,
    nop,
    opus_new,
    opus_decode,
    opus_reset,
    opus_free,
    xma_new,
    xma_decode,
    xma_flush,
    xma_reset,
    xma_free,
    bc_unpack,
    xma_clone,
    opus_clone,
];

/// Runs `work` on the entry's struct, in the plain floating-point mode.
///
/// # Safety
/// `args` is null or the struct of the entry, valid for the call.
unsafe fn with<T>(args: *mut c_void, work: impl FnOnce(&mut T)) -> i32 {
    let _mode = Mode::plain();
    // SAFETY: the caller's word.
    unsafe { in_any_mode(args, work) }
}

/// [`with`], in the mode the thread has.
///
/// # Safety
/// As [`with`].
unsafe fn in_any_mode<T>(args: *mut c_void, work: impl FnOnce(&mut T)) -> i32 {
    // SAFETY: the caller's word.
    if let Some(args) = unsafe { args.cast::<T>().as_mut() } {
        let _ = catch_unwind(AssertUnwindSafe(|| work(args)));
    }
    std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
    0
}

/// # Safety
/// `at` is null (then the slice is empty) or has `len` numbers.
unsafe fn values<'a, T: Copy>(at: u64, len: u64) -> &'a [T] {
    if at == 0 {
        return &[];
    }
    // SAFETY: the caller's word.
    unsafe { std::slice::from_raw_parts(at as *const T, len as usize) }
}

/// # Safety
/// As [`values`].
unsafe fn bytes<'a>(at: u64, len: u64) -> &'a [u8] {
    unsafe { values(at, len) }
}

fn say(why: &'static str, to: &mut u64, len: &mut u64) {
    *to = why.as_ptr() as u64;
    *len = why.len() as u64;
}

unsafe extern "C" fn init(args: *mut c_void) -> i32 {
    unsafe {
        with(args, |a: &mut Init| {
            (a.machine, a.opus_ok, a.xma_ok, a.ok) = (0, 0, 0, 0);
            if a.version != VERSION {
                return;
            }
            a.machine = if cfg!(target_arch = "aarch64") { ARM64 } else { X86_64 };
            let opus = values::<f32>(a.opus_tables, a.opus_values);
            let xma = values::<u64>(a.xma_tables, a.xma_values);
            a.opus_ok = crate::opus::adopt_tables(opus).into();
            a.xma_ok = winmac_formats::xma::adopt_tables(xma).into();
            a.ok = 1;
        })
    }
}

unsafe extern "C" fn nop(args: *mut c_void) -> i32 {
    unsafe { with(args, |_: &mut Handle| ()) }
}

unsafe extern "C" fn opus_new(args: *mut c_void) -> i32 {
    unsafe {
        with(args, |a: &mut New| {
            a.handle = 0;
            if let Ok(d) = crate::opus::OpusDecoder::new(a.rate as i32, a.channels as usize) {
                a.handle = Box::into_raw(Box::new(d)) as u64;
            }
        })
    }
}

/// # Safety
/// `handle` is 0 or a decoder of this kind that is not freed yet, and nobody
/// else uses it during the call.
unsafe fn decoder<'a, T>(handle: u64) -> Option<&'a mut T> {
    unsafe { (handle as *mut T).as_mut() }
}

unsafe extern "C" fn opus_decode(args: *mut c_void) -> i32 {
    unsafe {
        with(args, |a: &mut OpusDecode| {
            (a.decoded, a.ok) = (0, 0);
            let Some(d) = decoder::<crate::opus::OpusDecoder>(a.handle) else { return };
            if a.pcm == 0 {
                return;
            }
            let pcm = std::slice::from_raw_parts_mut(a.pcm as *mut f32, a.room as usize);
            if let Ok(n) = d.decode(bytes(a.packet, a.packet_bytes), a.frames as usize, pcm) {
                (a.decoded, a.ok) = (n as u64, 1);
            }
        })
    }
}

unsafe extern "C" fn opus_reset(args: *mut c_void) -> i32 {
    unsafe {
        with(args, |a: &mut Handle| {
            if let Some(d) = decoder::<crate::opus::OpusDecoder>(a.handle) {
                let _ = d.reset_state();
            }
        })
    }
}

/// # Safety
/// `handle` is 0 or a decoder of this kind that is not freed yet, and nobody
/// changes it during the call; others may read it.
unsafe fn shared<'a, T>(handle: u64) -> Option<&'a T> {
    unsafe { (handle as *const T).as_ref() }
}

unsafe extern "C" fn opus_clone(args: *mut c_void) -> i32 {
    unsafe {
        with(args, |a: &mut Another| {
            let Some(from) = shared::<crate::opus::OpusDecoder>(a.handle) else { return };
            match decoder::<crate::opus::OpusDecoder>(a.other) {
                Some(to) => to.clone_from(from),
                None => a.other = Box::into_raw(Box::new(from.clone())) as u64,
            }
        })
    }
}

/// # Safety
/// As [`decoder`]; the handle is no longer used afterwards.
unsafe fn free<T>(handle: u64) {
    if handle != 0 {
        drop(unsafe { Box::from_raw(handle as *mut T) });
    }
}

unsafe extern "C" fn opus_free(args: *mut c_void) -> i32 {
    unsafe { with(args, |a: &mut Handle| free::<crate::opus::OpusDecoder>(std::mem::take(&mut a.handle))) }
}

/// An XMA decoder and room for what one call gives.
struct Xma {
    decoder: winmac_formats::xma::Decoder,
    pcm: Vec<i16>,
}

unsafe extern "C" fn xma_new(args: *mut c_void) -> i32 {
    unsafe {
        with(args, |a: &mut New| {
            let decoder = winmac_formats::xma::Decoder::with_fast(a.channels as usize, a.rate as u32, true);
            a.handle = Box::into_raw(Box::new(Xma { decoder, pcm: Vec::new() })) as u64;
        })
    }
}

/// # Safety
/// As [`decoder`] and [`bytes`]; `a.pcm` has room for `a.room` samples.
unsafe fn xma(a: &mut XmaDecode, work: impl FnOnce(&mut Xma, &[u8]) -> Result<(), winmac_formats::xma::Error>) {
    (a.samples, a.ok, a.why, a.why_bytes) = (0, 0, 0, 0);
    let Some(x) = (unsafe { decoder::<Xma>(a.handle) }) else { return };
    x.pcm.clear();
    match work(x, unsafe { bytes(a.data, a.data_bytes) }) {
        Ok(()) => a.ok = 1,
        Err(e) => say(e.0, &mut a.why, &mut a.why_bytes),
    }
    let n = x.pcm.len().min(a.room as usize);
    if a.pcm != 0 {
        unsafe { std::ptr::copy_nonoverlapping(x.pcm.as_ptr(), a.pcm as *mut i16, n) };
        a.samples = n as u64;
    }
}

unsafe extern "C" fn xma_decode(args: *mut c_void) -> i32 {
    unsafe {
        with(args, |a: &mut XmaDecode| {
            let bits = a.bits as usize;
            xma(a, |x, data| x.decoder.decode(data, bits, &mut x.pcm))
        })
    }
}

unsafe extern "C" fn xma_flush(args: *mut c_void) -> i32 {
    unsafe {
        with(args, |a: &mut XmaDecode| {
            xma(a, |x, _| {
                x.decoder.flush(&mut x.pcm);
                Ok(())
            })
        })
    }
}

unsafe extern "C" fn xma_reset(args: *mut c_void) -> i32 {
    unsafe {
        with(args, |a: &mut Handle| {
            if let Some(x) = decoder::<Xma>(a.handle) {
                x.decoder.reset();
            }
        })
    }
}

unsafe extern "C" fn xma_clone(args: *mut c_void) -> i32 {
    unsafe {
        with(args, |a: &mut Another| {
            let Some(from) = shared::<Xma>(a.handle) else { return };
            match decoder::<Xma>(a.other) {
                Some(to) => to.decoder.clone_from(&from.decoder),
                None => {
                    let other = Xma { decoder: from.decoder.clone(), pcm: Vec::new() };
                    a.other = Box::into_raw(Box::new(other)) as u64;
                }
            }
        })
    }
}

unsafe extern "C" fn xma_free(args: *mut c_void) -> i32 {
    unsafe { with(args, |a: &mut Handle| free::<Xma>(std::mem::take(&mut a.handle))) }
}

unsafe extern "C" fn bc_unpack(args: *mut c_void) -> i32 {
    use winmac_formats::bcpack::{decode_wide, native_tables};
    unsafe {
        in_any_mode(args, |a: &mut BcUnpack| {
            (a.ok, a.why, a.why_bytes) = (0, 0, 0);
            if a.dst == 0 {
                return;
            }
            let dst = std::slice::from_raw_parts_mut(a.dst as *mut u8, a.dst_bytes as usize);
            match decode_wide(a.bc as u8, bytes(a.src, a.src_bytes), dst, native_tables()) {
                Ok(()) => a.ok = 1,
                Err(e) => say(e.0, &mut a.why, &mut a.why_bytes),
            }
        })
    }
}
