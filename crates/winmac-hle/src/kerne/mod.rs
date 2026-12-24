//! mac: `WINMAC_KERNE`: arithmetic that costs the title's process milliseconds
//! a frame, run as native ARM64 code: Opus and XMA decoding, and BCPack.
//!
//! The process is x86-64 and translated; what Wine calls the unix side of a
//! DLL is not, where Wine itself is native (the hybrid runtime). There
//! `winmac_kerne.so` does the work. It is built from the same source as this
//! crate (tools/macos/kerne): [`crate::opus`], `winmac_formats`' `xma` and
//! `bcpack`, and `unix.rs` here, its entries. This file finds the library
//! and calls it.
//!
//! Wine binds `winmac_kerne.so` to the stub `winmac_kerne.dll` as it binds
//! the Metal bridge's to its own (crates/winmac-gpu/src/metal/bridge.rs):
//! the stub lies beside the bridge's, the library in the unix folder beside
//! the stub's. A call goes over ntdll's `__wine_unix_call`. Built for macOS,
//! which only the test programs do, this end opens the library itself.
//!
//! Nothing depends on it being there. `WINMAC_KERNE` says what may use it
//! (off when unset); without the library, with another version of it, where
//! it is not native, or where its tables are not bit for bit the ones this
//! side has, the callers go on as before.
//!
//! An ARM64EC build of this crate is native code itself, made of the same
//! files, and has no use for a library: there `WINMAC_APU_FAST`,
//! `WINMAC_XMA_FAST` and `WINMAC_BCPACK_WIDE` choose the same code.
#![allow(dead_code)] // some of it only the test programs call
use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use winmac_formats::{bcpack, xma};

use abi::*;
use mode::Mode;

pub mod abi;
mod mode;
#[cfg(target_os = "macos")]
pub mod unix;

type UnixCall = unsafe extern "system" fn(u64, u32, *mut c_void) -> i32;

/// The library, and what may use it.
pub struct Kernels {
    handle: u64,
    unix_call: UnixCall,
    pub opus: bool,
    pub xma: bool,
    pub bcpack: bool,
    /// `WINMAC_KERNE_CHECK=1`: the callers do everything both ways, use
    /// their own result and count where the library's differs.
    pub check: bool,
}

/// `WINMAC_KERNE`: unset, empty or `0` nothing, `1` everything, else names
/// out of `opus`, `xma`, `bcpack`, with commas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Wanted {
    opus: bool,
    xma: bool,
    bcpack: bool,
}

impl Wanted {
    fn parse(value: &str) -> Wanted {
        let has = |name: &str| value.split(',').any(|v| v.trim() == name || v.trim() == "1");
        Wanted { opus: has("opus"), xma: has("xma"), bcpack: has("bcpack") }
    }
}

/// Where the stub is: `WINMAC_KERNE_DLL`, else beside the Metal bridge's.
fn stub() -> String {
    const NAME: &str = "winmac_kerne.dll";
    if let Ok(path) = std::env::var("WINMAC_KERNE_DLL") {
        return path;
    }
    match std::env::var("WINMAC_METAL_DLL") {
        Ok(path) => match path.rfind(['\\', '/']) {
            Some(end) => format!("{}{NAME}", &path[..=end]),
            None => NAME.into(),
        },
        Err(_) => NAME.into(),
    }
}

/// A line of the layer's log.
fn say(warning: bool, text: std::fmt::Arguments) {
    if warning {
        tracing::warn!("WINMAC_KERNE: {text}");
    } else {
        tracing::info!("WINMAC_KERNE: {text}");
    }
}

/// The library where `WINMAC_KERNE` asks for it and it is fit for use.
pub fn kernels() -> Option<&'static Kernels> {
    static FOUND: OnceLock<Option<Kernels>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            let wanted = Wanted::parse(&std::env::var("WINMAC_KERNE").unwrap_or_default());
            if wanted == Wanted::default() {
                return None;
            }
            if cfg!(target_arch = "arm64ec") {
                say(false, format_args!("this side is native code itself, with the code WINMAC_APU_FAST, WINMAC_XMA_FAST and WINMAC_BCPACK_WIDE choose"));
                return None;
            }
            Kernels::load(&stub(), wanted)
                .inspect_err(|why| say(true, format_args!("{why}; everything is decoded here as before")))
                .ok()
        })
        .as_ref()
}

impl Kernels {
    fn load(path: &str, wanted: Wanted) -> Result<Kernels, String> {
        let (handle, unix_call) = library::find(path)?;
        let mut k = Kernels {
            handle,
            unix_call,
            opus: wanted.opus,
            xma: wanted.xma,
            bcpack: wanted.bcpack,
            check: std::env::var_os("WINMAC_KERNE_CHECK").is_some_and(|v| v == "1"),
        };
        // A sample is the product of values from `cos` and `pow`: one that
        // rounds another way on the other side would be heard by nobody and
        // still be a difference, so both sides work with ours.
        let (mut opus, mut waves) = (Vec::new(), Vec::new());
        crate::opus::table_values(&mut |v| opus.push(v));
        xma::table_values(&mut |v| waves.push(v));
        let mut init = Init {
            version: VERSION,
            opus_tables: opus.as_ptr() as u64,
            opus_values: opus.len() as u64,
            xma_tables: waves.as_ptr() as u64,
            xma_values: waves.len() as u64,
            ..Default::default()
        };
        k.call(Call::Init, &mut init);
        if init.ok != 1 {
            return Err(format!("{path} is another version than {VERSION}"));
        }
        if init.machine != ARM64 && std::env::var_os("WINMAC_KERNE_ANY").is_none_or(|v| v != "1") {
            return Err("the library is not native here, which would gain nothing".into());
        }
        if k.xma && init.xma_ok != 1 {
            say(true, format_args!("the library does not take our XMA tables, XMA stays here"));
            k.xma = false;
        }
        if k.opus && init.opus_ok != 1 {
            say(true, format_args!("the library does not take our Opus tables, Opus stays here"));
            k.opus = false;
        }
        // Natively the decoder takes the steps opus-pure takes with AVX and
        // FMA; without them it rounds otherwise here.
        #[cfg(target_arch = "x86_64")]
        if k.opus && !(std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma")) {
            say(true, format_args!("no AVX2 and FMA here, Opus stays here"));
            k.opus = false;
        }
        let Kernels { opus, xma, bcpack, check, .. } = k;
        say(
            false,
            format_args!("native code decodes: opus {opus}, xma {xma}, bcpack {bcpack}; compared: {check}"),
        );
        Ok(k)
    }

    fn call<T>(&self, call: Call, args: &mut T) {
        // SAFETY: every caller below passes the entry's struct, whose
        // addresses are those of slices that outlive the call.
        unsafe { (self.unix_call)(self.handle, call as u32, (args as *mut T).cast()) };
    }

    /// The cost of a call.
    pub fn nop(&self) {
        self.call(Call::Nop, &mut Handle { handle: 0 });
    }

    /// BCPack of format `bc` with the built-in tables; `Err` says why not,
    /// and `dst` is undefined then.
    pub fn bc_unpack(&self, bc: u8, src: &[u8], dst: &mut [u8]) -> Result<(), &'static str> {
        let mut a = BcUnpack {
            bc: bc.into(),
            src: src.as_ptr() as u64,
            src_bytes: src.len() as u64,
            dst: dst.as_mut_ptr() as u64,
            dst_bytes: dst.len() as u64,
            ..Default::default()
        };
        self.call(Call::BcUnpack, &mut a);
        if a.ok == 1 { Ok(()) } else { Err(text(a.why, a.why_bytes)) }
    }
}

/// The library through Wine.
#[cfg(windows)]
mod library {
    use super::UnixCall;
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn LoadLibraryW(path: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *const c_void;
    }

    type QueryMemory = unsafe extern "system" fn(*mut c_void, *const c_void, i32, *mut c_void, usize, *mut usize) -> i32;

    /// Wine's `MemoryWineUnixFuncs`: a module's unix library.
    const WINE_UNIX_FUNCS: i32 = 1000;

    pub(super) fn find(path: &str) -> Result<(u64, UnixCall), String> {
        let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        // SAFETY: plain loader calls with NUL-ended names; the function
        // pointers have the types of Wine's exports.
        unsafe {
            let module = LoadLibraryW(wide(path).as_ptr());
            if module.is_null() {
                return Err(format!("{path} did not load"));
            }
            let ntdll = GetModuleHandleW(wide("ntdll.dll").as_ptr());
            let query = GetProcAddress(ntdll, c"NtQueryVirtualMemory".as_ptr().cast());
            let call = GetProcAddress(ntdll, c"__wine_unix_call".as_ptr().cast());
            if query.is_null() || call.is_null() {
                return Err("ntdll has no __wine_unix_call".into());
            }
            let query: QueryMemory = std::mem::transmute(query);
            let mut handle = 0u64;
            let status = query(
                -1isize as *mut c_void,
                module.cast_const(),
                WINE_UNIX_FUNCS,
                (&raw mut handle).cast(),
                size_of::<u64>(),
                std::ptr::null_mut(),
            );
            if status != 0 || handle == 0 {
                return Err(format!("{path} has no unix library (status {status:#x})"));
            }
            Ok((handle, std::mem::transmute::<_, UnixCall>(call)))
        }
    }
}

/// The library without Wine, for tests: `WINMAC_KERNE_DLL` is its own path.
#[cfg(target_os = "macos")]
mod library {
    use super::{Call, ENTRIES, UnixCall};
    use super::unix::Entry;
    use std::ffi::{CString, c_char, c_int, c_void};

    unsafe extern "C" {
        fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    unsafe extern "system" fn call(handle: u64, code: u32, args: *mut c_void) -> i32 {
        // SAFETY: the handle is the library's table, as `find` got it.
        let table = unsafe { &*(handle as *const [Entry; ENTRIES]) };
        // SAFETY: the caller's word, as for Wine's call.
        unsafe { table[code as usize](args) }
    }

    pub(super) fn find(path: &str) -> Result<(u64, UnixCall), String> {
        let name = CString::new(path).map_err(|e| e.to_string())?;
        // SAFETY: NUL-ended names; the library stays loaded.
        let table = unsafe {
            let library = dlopen(name.as_ptr(), 2);
            if library.is_null() {
                return Err(format!("{path} did not load"));
            }
            dlsym(library, c"__wine_unix_call_funcs".as_ptr())
        };
        if table.is_null() {
            return Err(format!("{path} has no table"));
        }
        let _ = Call::Init;
        Ok((table as u64, call))
    }
}

/// The library's own words, which live as long as it does: for good.
fn text(at: u64, len: u64) -> &'static str {
    if at == 0 {
        return "the native decoder gave up";
    }
    // SAFETY: a `&'static str` of the library's, taken apart by `unix::say`.
    unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(at as *const u8, len as usize)) }
}

/// A decoder of the library's; one thread at a time decodes with it.
struct Held {
    kernels: &'static Kernels,
    handle: u64,
    free: Call,
}

impl Held {
    fn new(kernels: &'static Kernels, new: Call, free: Call, rate: u32, channels: usize) -> Option<Held> {
        let mut a = New { rate: rate.into(), channels: channels as u64, handle: 0 };
        kernels.call(new, &mut a);
        (a.handle != 0).then_some(Held { kernels, handle: a.handle, free })
    }

    fn reset(&self, reset: Call) {
        self.kernels.call(reset, &mut Handle { handle: self.handle });
    }

    /// Another decoder that goes on from where this one is.
    fn another(&self, clone: Call) -> Held {
        let Held { kernels, handle, free } = *self;
        let mut a = Another { handle, other: 0 };
        kernels.call(clone, &mut a);
        Held { kernels, handle: a.other, free }
    }

    /// Has this one go on from where `from` is, one of the same kind.
    fn follow(&mut self, clone: Call, from: &Held) {
        let mut a = Another { handle: from.handle, other: self.handle };
        self.kernels.call(clone, &mut a);
        self.handle = a.other;
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.kernels.call(self.free, &mut Handle { handle: self.handle });
    }
}

/// Comparisons of `WINMAC_KERNE_CHECK=1`, and those that found a difference.
struct Compared {
    what: &'static str,
    all: AtomicU64,
    unlike: AtomicU64,
}

impl Compared {
    const fn new(what: &'static str) -> Compared {
        Compared { what, all: AtomicU64::new(0), unlike: AtomicU64::new(0) }
    }

    /// Counts one, and says so at the 1st, 2nd, 4th ... difference and at
    /// the 1024th, 2048th ... comparison.
    fn add(&self, alike: bool) {
        let all = self.all.fetch_add(1, Ordering::Relaxed) + 1;
        let unlike = self.unlike.fetch_add(u64::from(!alike), Ordering::Relaxed) + u64::from(!alike);
        if !alike && unlike.is_power_of_two() || all >= 1024 && all.is_power_of_two() {
            say(!alike, format_args!("{}: {unlike} of {all} results differ from native code's", self.what));
        }
    }
}

static OPUS: Compared = Compared::new("Opus");
static XMA: Compared = Compared::new("XMA");
static BCPACK: Compared = Compared::new("BCPack");

/// [`bcpack::decode`], in native code where `WINMAC_KERNE` names `bcpack`.
/// What the library gives up on is decoded here again: that has today's
/// error, and today's bytes up to it. The library has the built-in tables;
/// what needs others (`WINMAC_BCPACK_TABLES`) stays here.
pub fn bcpack_decode(bc: u8, src: &[u8], dst: &mut [u8], tables: &bcpack::Tables) -> Result<(), bcpack::Error> {
    let kernels = kernels().filter(|k| k.bcpack && tables.are_native());
    if let Some(k) = kernels.filter(|k| !k.check)
        && k.bc_unpack(bc, src, dst).is_ok()
    {
        return Ok(());
    }
    let own = bcpack::decode(bc, src, dst, tables);
    if let Some(k) = kernels.filter(|k| k.check) {
        let mut other = vec![0u8; dst.len()];
        let theirs = k.bc_unpack(bc, src, &mut other);
        BCPACK.add(own.is_ok() == theirs.is_ok() && (own.is_err() || *dst == other));
    }
    own
}

/// A decoder of ours, the same one in native code, or both to compare them. A
/// copy goes on from where the first one is.
pub enum Decoder<O, N> {
    Here(Box<O>),
    Native(N),
    Both(Box<O>, N),
}

impl<O: Clone, N: Clone> Clone for Decoder<O, N> {
    fn clone(&self) -> Self {
        match self {
            Decoder::Here(own) => Decoder::Here(own.clone()),
            Decoder::Native(native) => Decoder::Native(native.clone()),
            Decoder::Both(own, native) => Decoder::Both(own.clone(), native.clone()),
        }
    }

    /// In the memory this one has: nothing from the heap, as far as `O` and
    /// `N` see to that.
    fn clone_from(&mut self, from: &Self) {
        match (self, from) {
            (Decoder::Here(own), Decoder::Here(from)) => own.clone_from(from),
            (Decoder::Native(native), Decoder::Native(from)) => native.clone_from(from),
            (Decoder::Both(own, native), Decoder::Both(from, other)) => {
                own.clone_from(from);
                native.clone_from(other);
            }
            (this, _) => *this = from.clone(),
        }
    }
}

/// A voice's XMA decoder: [`xma::Decoder`], or the same in native code where
/// `WINMAC_KERNE` names `xma`, or both to compare them.
pub type XmaDecoder = Decoder<xma::Decoder, Xma>;

impl XmaDecoder {
    pub fn new(channels: usize, rate: u32) -> XmaDecoder {
        XmaDecoder::new_in(channels, rate, None)
    }

    /// [`XmaDecoder::new`], in the memory of a decoder nobody needs any more
    /// where that one is ours.
    pub fn new_in(channels: usize, rate: u32, idle: Option<XmaDecoder>) -> XmaDecoder {
        let _mode = Mode::plain();
        let kernels = kernels().filter(|k| k.xma);
        let here = |idle: Option<XmaDecoder>| {
            let own = xma::Decoder::new(channels, rate);
            match idle {
                Some(Decoder::Here(mut memory) | Decoder::Both(mut memory, _)) => {
                    *memory = own;
                    memory
                }
                _ => Box::new(own),
            }
        };
        match kernels.and_then(|k| Some((k, Xma::new(k, channels, rate)?))) {
            Some((k, native)) if k.check => XmaDecoder::Both(here(idle), native),
            Some((_, native)) => XmaDecoder::Native(native),
            None => XmaDecoder::Here(here(idle)),
        }
    }

    /// See [`xma::Decoder::decode`].
    pub fn decode(&mut self, data: &[u8], bits: usize, out: &mut Vec<i16>) -> Result<(), xma::Error> {
        let _mode = Mode::plain();
        match self {
            XmaDecoder::Here(d) => d.decode(data, bits, out),
            XmaDecoder::Native(d) => d.decode(data, bits, out).map_err(xma::Error),
            XmaDecoder::Both(d, native) => {
                let (at, mut other) = (out.len(), Vec::new());
                let own = d.decode(data, bits, out);
                let theirs = native.decode(data, bits, &mut other).map_err(xma::Error);
                XMA.add(own == theirs && out[at..] == other);
                own
            }
        }
    }

    /// See [`xma::Decoder::flush`].
    pub fn flush(&mut self, out: &mut Vec<i16>) {
        let _mode = Mode::plain();
        match self {
            XmaDecoder::Here(d) => d.flush(out),
            XmaDecoder::Native(d) => d.flush(out),
            XmaDecoder::Both(d, native) => {
                let (at, mut other) = (out.len(), Vec::new());
                d.flush(out);
                native.flush(&mut other);
                XMA.add(out[at..] == other);
            }
        }
    }
}

/// A stream's Opus decoder: [`crate::opus::OpusDecoder`], or the same in
/// native code where `WINMAC_KERNE` names `opus`, or both to compare them. It
/// stands in for the first one, with its methods.
pub type OpusDecoder = Decoder<crate::opus::OpusDecoder, Opus>;

impl OpusDecoder {
    /// Whether [`OpusDecoder::new`] gives one of native code.
    pub fn native() -> bool {
        kernels().is_some_and(|k| k.opus)
    }

    pub fn new(rate: i32, channels: usize) -> crate::opus::Result<OpusDecoder> {
        let _mode = Mode::plain();
        let here = || crate::opus::OpusDecoder::new(rate, channels).map(Box::new);
        let kernels = kernels().filter(|k| k.opus);
        Ok(match kernels.and_then(|k| Opus::new(k, rate as u32, channels)) {
            Some(native) if native.compares() => OpusDecoder::Both(here()?, native),
            Some(native) => OpusDecoder::Native(native),
            None => OpusDecoder::Here(here()?),
        })
    }

    pub fn channels(&self) -> usize {
        match self {
            OpusDecoder::Here(d) => d.channels(),
            OpusDecoder::Native(d) | OpusDecoder::Both(_, d) => d.channels(),
        }
    }

    pub fn reset_state(&mut self) -> crate::opus::Result<()> {
        match self {
            OpusDecoder::Here(d) => d.reset_state(),
            OpusDecoder::Native(d) => {
                d.reset();
                Ok(())
            }
            OpusDecoder::Both(d, native) => {
                native.reset();
                d.reset_state()
            }
        }
    }

    /// The frames decoded into `pcm`, at most `frames`.
    pub fn decode(&mut self, packet: &[u8], frames: usize, pcm: &mut [f32]) -> crate::opus::Result<usize> {
        let _mode = Mode::plain();
        match self {
            OpusDecoder::Here(d) => d.decode(packet, frames, pcm),
            OpusDecoder::Native(d) => {
                const WHY: crate::opus::Error = crate::opus::Error::InvalidPacket("says native code");
                d.decode(packet, frames, pcm).ok_or(WHY)
            }
            OpusDecoder::Both(d, native) => {
                let own = d.decode(packet, frames, pcm);
                native.compare(packet, frames, own.as_ref().ok().copied(), pcm);
                own
            }
        }
    }
}

/// An Opus decoder with the samples of `opus_pure::OpusDecoder`.
pub struct Opus {
    held: Held,
    channels: usize,
    /// The packet, copied: it is the title's memory, and a fault below the
    /// unix line would not reach the handler of our page watch.
    packet: Vec<u8>,
    /// What [`Opus::compare`] decodes into.
    pcm: Vec<f32>,
}

impl Clone for Opus {
    fn clone(&self) -> Opus {
        let held = self.held.another(Call::OpusClone);
        Opus { held, channels: self.channels, packet: Vec::new(), pcm: Vec::new() }
    }

    /// Over the state of this one, with nothing from the heap.
    fn clone_from(&mut self, from: &Opus) {
        self.held.follow(Call::OpusClone, &from.held);
        self.channels = from.channels;
    }
}

impl Opus {
    pub fn new(kernels: &'static Kernels, rate: u32, channels: usize) -> Option<Opus> {
        let held = Held::new(kernels, Call::OpusNew, Call::OpusFree, rate, channels)?;
        Some(Opus { held, channels, packet: Vec::new(), pcm: Vec::new() })
    }

    /// Whether it is there for [`Opus::compare`] (`WINMAC_KERNE_CHECK=1`).
    pub fn compares(&self) -> bool {
        self.held.kernels.check
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn reset(&mut self) {
        self.held.reset(Call::OpusReset);
    }

    /// The frames decoded into `pcm`, at most `frames`; `None` for a packet
    /// that is none.
    pub fn decode(&mut self, packet: &[u8], frames: usize, pcm: &mut [f32]) -> Option<usize> {
        let mut copy = std::mem::take(&mut self.packet);
        copy.clear();
        copy.extend_from_slice(packet);
        let decoded = self.decode_there(&copy, frames, pcm);
        self.packet = copy;
        decoded
    }

    /// [`Opus::decode`] of a packet in memory of ours.
    pub fn decode_there(&mut self, packet: &[u8], frames: usize, pcm: &mut [f32]) -> Option<usize> {
        let mut a = OpusDecode {
            handle: self.held.handle,
            packet: packet.as_ptr() as u64,
            packet_bytes: packet.len() as u64,
            frames: frames as u64,
            pcm: pcm.as_mut_ptr() as u64,
            room: pcm.len() as u64,
            ..Default::default()
        };
        self.held.kernels.call(Call::OpusDecode, &mut a);
        (a.ok == 1).then_some(a.decoded as usize)
    }

    /// Decodes what our own decoder made `own` frames at `pcm` of, and
    /// counts whether both are alike.
    pub fn compare(&mut self, packet: &[u8], frames: usize, own: Option<usize>, pcm: &[f32]) {
        let mut other = std::mem::take(&mut self.pcm);
        other.resize(pcm.len(), 0.0);
        let theirs = self.decode(packet, frames, &mut other);
        let n = own.unwrap_or(0) * self.channels;
        let alike = |(a, b): (&f32, &f32)| a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan();
        OPUS.add(own == theirs && n <= pcm.len() && pcm[..n].iter().zip(&other[..n]).all(alike));
        self.pcm = other;
    }
}

/// An XMA decoder with the samples of [`xma::Decoder`].
pub struct Xma {
    held: Held,
    channels: usize,
}

impl Clone for Xma {
    fn clone(&self) -> Xma {
        Xma { held: self.held.another(Call::XmaClone), channels: self.channels }
    }

    /// Over the state of this one, with nothing from the heap.
    fn clone_from(&mut self, from: &Xma) {
        self.held.follow(Call::XmaClone, &from.held);
        self.channels = from.channels;
    }
}

impl Xma {
    pub fn new(kernels: &'static Kernels, channels: usize, rate: u32) -> Option<Xma> {
        let channels = channels.clamp(1, 2);
        let held = Held::new(kernels, Call::XmaNew, Call::XmaFree, rate, channels)?;
        Some(Xma { held, channels })
    }

    pub fn reset(&mut self) {
        self.held.reset(Call::XmaReset);
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    /// The samples written at `out`, which has room for `room`, and why the
    /// frame did not decode if it did not.
    ///
    /// # Safety
    /// `out` is valid for writes of `room` samples.
    unsafe fn call(&mut self, call: Call, data: &[u8], bits: usize, out: *mut i16, room: usize) -> (usize, Result<(), &'static str>) {
        let mut a = XmaDecode {
            handle: self.held.handle,
            data: data.as_ptr() as u64,
            data_bytes: data.len() as u64,
            bits: bits as u64,
            pcm: out as u64,
            room: room as u64,
            ..Default::default()
        };
        self.held.kernels.call(call, &mut a);
        let result = if a.ok == 1 { Ok(()) } else { Err(text(a.why, a.why_bytes)) };
        ((a.samples as usize).min(room), result)
    }

    fn append(&mut self, call: Call, data: &[u8], bits: usize, frames: usize, out: &mut Vec<i16>) -> Result<(), &'static str> {
        let room = frames * self.channels;
        out.reserve(room);
        // SAFETY: the room was just reserved, and the library wrote the
        // first `n` samples of it.
        unsafe {
            let (n, result) = self.call(call, data, bits, out.as_mut_ptr().add(out.len()), room);
            out.set_len(out.len() + n);
            result
        }
    }

    /// One frame's samples behind `out`'s, also where it does not decode.
    pub fn decode(&mut self, data: &[u8], bits: usize, out: &mut Vec<i16>) -> Result<(), &'static str> {
        self.append(Call::XmaDecode, data, bits, xma::FRAME_SAMPLES, out)
    }

    /// The overlap a stream ends with.
    pub fn flush(&mut self, out: &mut Vec<i16>) {
        let _ = self.append(Call::XmaFlush, &[], 0, xma::FRAME_SAMPLES / 2, out);
    }

    /// [`Xma::decode`] into memory there already is, for tests: the samples
    /// written, and whether the frame decoded.
    pub fn decode_into(&mut self, data: &[u8], bits: usize, out: &mut [i16]) -> (usize, bool) {
        // SAFETY: the slice.
        let (n, result) = unsafe { self.call(Call::XmaDecode, data, bits, out.as_mut_ptr(), out.len()) };
        (n, result.is_ok())
    }

    /// [`Xma::flush`] likewise.
    pub fn flush_into(&mut self, out: &mut [i16]) -> (usize, bool) {
        // SAFETY: the slice.
        let (n, result) = unsafe { self.call(Call::XmaFlush, &[], 0, out.as_mut_ptr(), out.len()) };
        (n, result.is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_names_what_it_turns_on() {
        assert_eq!(Wanted::parse(""), Wanted::default());
        assert_eq!(Wanted::parse("0"), Wanted::default());
        let all = Wanted { opus: true, xma: true, bcpack: true };
        assert_eq!(Wanted::parse("1"), all);
        assert_eq!(Wanted::parse("opus, xma"), Wanted { opus: true, xma: true, ..Default::default() });
        assert_eq!(Wanted::parse("bcpack"), Wanted { bcpack: true, ..Default::default() });
    }
}
