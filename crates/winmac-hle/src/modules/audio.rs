//! The console's audio hardware (`AcpHal.dll`):
//!
//! * the APU heap: host memory with 32-bit device addresses;
//! * SHAPE context arrays allocated from it;
//! * the audio coprocessor's command and message queues, where every
//!   command completes at once and is acknowledged as the hardware would;
//! * the XMA decoder: enabled XMA contexts are decoded on a thread of ours
//!   into their output rings, like the hardware does.
//!
//! SHAPE's other units (rate conversion, EQ, filters, mixing through
//! flowgraphs) are not emulated, so voices that need them stay silent.
//! Mixed audio leaves through the host's WASAPI, which titles and
//! middleware reach through COM like on PC. fmod's console build sets up
//! the coprocessor inside `System_Create` and waits there for its first
//! command to be acknowledged. The title uses XMA contexts here;
//! its Opus audio goes through the decoder in `apu` (`xapu.dll`).
#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::alloc::Layout;
use std::collections::{BTreeMap, VecDeque};
use std::ffi::c_void;
use std::ops::Deref;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{
    Mutex, MutexGuard, OnceLock, RwLock, RwLockReadGuard, RwLockWriteGuard, TryLockError,
};
use std::time::Instant;

use super::audio_watch::{self, Ours, Ring, Shared, Start};
use super::lock;
use super::xasync::{E_FAIL, E_INVALIDARG, E_OUTOFMEMORY};
use super::xgameruntime::{HRESULT, S_OK};
use crate::{HleModule, hle_export};

/// What `audio_beat` feeds its XMA voices.
#[cfg(all(test, windows))]
pub(super) const PACKET: usize = xma::PACKET_BYTES;
#[cfg(all(test, windows))]
pub(super) use tests::noise_stream;

#[cfg(windows)]
mod bed;
#[cfg(all(windows, feature = "diagnostics"))]
pub mod capture;
mod record;
#[cfg(windows)]
pub(crate) mod silent;

/// Whether what the title's mixer shares with our decoders is kept out of the
/// decoders' locks (`WINMAC_AUDIO_LOCKS=1`; off unless set). A decoder that
/// loses its core while it holds a lock keeps the mixer waiting until it gets
/// one again: nothing hands it the mixer's priority meanwhile.
pub(crate) fn short_locks() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("WINMAC_AUDIO_LOCKS").is_some_and(|v| v == "1"))
}

/// `WINMAC_XMA_REUSE=1`: voices, their decoders and the buffers for samples are
/// used again, and an XMA command does not hold the coprocessor's messages.
/// A voice and its decoders are blocks of 14 KB, made and freed several hundred
/// times a second on the title's mixer thread and the decoder's. The allocator
/// (mimalloc) returns a page to the system as soon as its last block is freed and
/// gets the next one from there (`winmac_gpu::heap_arenas` says why): calls into
/// Wine, under its one lock for memory. The mixer was seen to stand in these
/// commands for up to 143 ms, as the frame did; `audio_watch` tells whether it is
/// this (`memory`).
fn reuse() -> bool {
    #[cfg(test)]
    if let Some(on) = tests::REUSE.get() {
        return on;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("WINMAC_XMA_REUSE").is_some_and(|v| v == "1"))
}

// The APU heap.

struct Block {
    size: usize,
    apu: u32,
    layout: Layout,
}

struct Heap {
    /// By host address.
    blocks: BTreeMap<usize, Block>,
    /// Host address by device address.
    by_apu: BTreeMap<u32, usize>,
    /// Free device address ranges, start to end, merged with neighbours.
    free: BTreeMap<u32, u32>,
    /// Set by `ApuCreateHeap` or the first allocation: the heap exists.
    created: bool,
}

static HEAP: RwLock<Heap> = RwLock::new(Heap {
    blocks: BTreeMap::new(),
    by_apu: BTreeMap::new(),
    free: BTreeMap::new(),
    created: false,
});

/// The heap, to change it.
fn heap() -> RwLockWriteGuard<'static, Heap> {
    HEAP.write().unwrap_or_else(|e| e.into_inner())
}

/// The heap with its blocks where they are for as long as this is held.
enum HeapView {
    Alone(RwLockWriteGuard<'static, Heap>),
    /// With others that only look (`WINMAC_AUDIO_LOCKS=1`), so that the
    /// title's mixer never waits for a decoder's copy.
    Shared(RwLockReadGuard<'static, Heap>),
}

impl Deref for HeapView {
    type Target = Heap;
    fn deref(&self) -> &Heap {
        match self {
            Self::Alone(heap) => heap,
            Self::Shared(heap) => heap,
        }
    }
}

fn heap_view() -> HeapView {
    fn held<T>(tried: Result<T, TryLockError<T>>) -> Option<T> {
        match tried {
            Ok(guard) => Some(guard),
            Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }
    if short_locks() {
        let wait = || HEAP.read().unwrap_or_else(|e| e.into_inner());
        HeapView::Shared(audio_watch::wait_for(Shared::Heap, || held(HEAP.try_read()), wait))
    } else {
        HeapView::Alone(audio_watch::wait_for(Shared::Heap, || held(HEAP.try_write()), heap))
    }
}

/// Device addresses start above 0, which means "none" to titles.
const APU_BASE: u32 = 0x0001_0000;

impl Heap {
    /// First fit in the free ranges.
    fn take(&mut self, size: u32, align: u32) -> Option<u32> {
        if self.free.is_empty() && !self.created {
            self.free.insert(APU_BASE, u32::MAX);
        }
        self.created = true;
        let (start, end, apu) = self.free.iter().find_map(|(&start, &end)| {
            let apu = start.checked_next_multiple_of(align)?;
            (apu.checked_add(size)? <= end).then_some((start, end, apu))
        })?;
        self.free.remove(&start);
        if start < apu {
            self.free.insert(start, apu);
        }
        if apu + size < end {
            self.free.insert(apu + size, end);
        }
        Some(apu)
    }

    fn give_back(&mut self, mut start: u32, mut end: u32) {
        if let Some((&before, &before_end)) = self.free.range(..start).next_back()
            && before_end == start
        {
            self.free.remove(&before);
            start = before;
        }
        if let Some(after_end) = self.free.remove(&end) {
            end = after_end;
        }
        self.free.insert(start, end);
    }
}

/// Why the APU heap could not give a block.
#[derive(Debug)]
enum HeapRefusal {
    /// No free device-address range fits the request.
    NoDeviceRange { size: usize, align: usize },
    /// The host allocator returned null for the block.
    HostAllocator { len_bytes: usize },
}

impl HeapRefusal {
    /// Reports the refusal. Called with no lock held: a host refusal is
    /// written to `crashes.log`, so its cause is on record if the title fails
    /// after it.
    fn report(&self) {
        match *self {
            Self::NoDeviceRange { size, align } => tracing::warn!(
                size,
                align,
                "no free APU device-address range fits the request"
            ),
            #[cfg(windows)]
            Self::HostAllocator { len_bytes } => super::xmem::report_allocator_refusal(len_bytes),
            // `xmem`, and the crash log's report of the host's commit, are
            // Windows only.
            #[cfg(not(windows))]
            Self::HostAllocator { len_bytes } => {
                tracing::warn!(len_bytes, "the host allocator refused APU heap memory")
            }
        }
    }
}

/// Zeroed host memory and its device address.
fn heap_alloc(size: usize, align: usize) -> Result<(*mut u8, u32), HeapRefusal> {
    let mut heap = heap();
    let fit = Layout::from_size_align(size.max(1), align.max(16))
        .ok()
        .and_then(|layout| {
            let apu = heap.take(u32::try_from(layout.size()).ok()?, align as u32)?;
            Some((layout, apu))
        });
    let Some((layout, apu)) = fit else {
        return Err(HeapRefusal::NoDeviceRange { size, align });
    };
    // The range is taken, so the heap can do without its lock while the host
    // finds the memory, which may take it a while for a large block.
    let ptr = if short_locks() {
        drop(heap);
        // SAFETY: non-zero size.
        let ptr = unsafe { std::alloc::alloc_zeroed(layout) };
        heap = self::heap();
        ptr
    } else {
        // SAFETY: non-zero size.
        unsafe { std::alloc::alloc_zeroed(layout) }
    };
    if ptr.is_null() {
        heap.give_back(apu, apu + layout.size() as u32);
        return Err(HeapRefusal::HostAllocator {
            len_bytes: layout.size(),
        });
    }
    heap.blocks
        .insert(ptr as usize, Block { size, apu, layout });
    heap.by_apu.insert(apu, ptr as usize);
    Ok((ptr, apu))
}

fn heap_free(ptr: *mut u8) {
    let mut heap = heap();
    let Some(block) = heap.blocks.remove(&(ptr as usize)) else {
        return;
    };
    heap.by_apu.remove(&block.apu);
    heap.give_back(block.apu, block.apu + block.layout.size() as u32);
    drop(heap);
    // SAFETY: allocated by `heap_alloc` with this layout.
    unsafe { std::alloc::dealloc(ptr, block.layout) };
}

/// Sizes the heap once, before anything is allocated from it. The console
/// reserves both parts up front; we allocate per block, so the sizes only
/// decide whether the call is valid.
// shortcut: the cached and non-cached sizes are not enforced as limits;
// enforce them if a title relies on running out.
pub extern "system" fn ApuCreateHeap(cached: u32, _non_cached: u32) -> HRESULT {
    const ALREADY_ALLOCATED: HRESULT = 0x8ACA_0001_u32 as i32;
    if cached == 0 {
        return E_INVALIDARG;
    }
    let mut heap = heap();
    if heap.created {
        return ALREADY_ALLOCATED;
    }
    heap.created = true;
    heap.free.insert(APU_BASE, u32::MAX);
    S_OK
}

/// The host address of a device address, null outside the heap.
pub extern "system" fn ApuMapApuAddress(apu: u32) -> *mut c_void {
    heap_unmap(apu).map_or(std::ptr::null_mut(), |p| p.cast())
}

/// The device address of any byte of a heap block, 0 elsewhere.
fn heap_map(ptr: usize) -> u32 {
    let heap = heap_view();
    match heap.blocks.range(..=ptr).next_back() {
        Some((&start, block)) if ptr < start + block.size.max(1) => {
            block.apu + (ptr - start) as u32
        }
        _ => 0,
    }
}

/// The host address of a device address, if a heap block holds it.
fn heap_unmap(apu: u32) -> Option<*mut u8> {
    let heap = heap_view();
    let (&start, &host) = heap.by_apu.range(..=apu).next_back()?;
    let block = &heap.blocks[&host];
    (apu < start.saturating_add(block.size.max(1) as u32))
        .then(|| (host + (apu - start) as usize) as *mut u8)
}

/// Runs `f` on `len` bytes of title memory at a device address, if one heap
/// block holds them all, with the heap locked throughout.
///
/// The blocks are host memory: the title's `ApuFree` on another thread
/// gives one back to the host allocator at once, and what the decoder
/// wrote there after that would land in whatever the allocator put there
/// next. With the heap locked, a block is either still the title's for the
/// whole of `f`, or already gone and not touched (`None`). `f` must not
/// call back into the heap.
fn with_heap_bytes<R>(apu: u32, len: usize, f: impl FnOnce(&mut [u8]) -> R) -> Option<R> {
    let heap = heap_view();
    let (&start, &host) = heap.by_apu.range(..=apu).next_back()?;
    let offset = (apu - start) as usize;
    if offset.checked_add(len)? > heap.blocks[&host].size {
        return None;
    }
    // SAFETY: inside a live heap block, which the title and the audio
    // hardware share like on the console; the lock keeps it allocated
    // until `f` returns.
    let bytes = unsafe { std::slice::from_raw_parts_mut((host + offset) as *mut u8, len) };
    Some(f(bytes))
}

pub extern "system" fn ApuAlloc(
    out: *mut *mut c_void,
    apu: *mut u32,
    size: u32,
    align: u32,
    _flags: u32,
) -> HRESULT {
    if out.is_null() || size == 0 || align < 4 || !align.is_power_of_two() {
        return E_INVALIDARG;
    }
    let (ptr, address) = match heap_alloc(size as usize, align as usize) {
        Ok(block) => block,
        Err(refusal) => {
            refusal.report();
            return E_OUTOFMEMORY;
        }
    };
    // SAFETY: checked non-null; optional out parameter checked below.
    unsafe {
        out.write(ptr.cast());
        if !apu.is_null() {
            apu.write(address);
        }
    }
    S_OK
}

pub extern "system" fn ApuFree(ptr: *mut c_void) {
    heap_free(ptr.cast());
}

pub extern "system" fn ApuMapVirtualAddress(ptr: *const c_void) -> u32 {
    heap_map(ptr as usize)
}

pub extern "system" fn ApuIsVirtualAddressValid(ptr: *const c_void, align: u32) -> bool {
    let apu = heap_map(ptr as usize);
    apu != 0 && (align == 0 || apu.is_multiple_of(align))
}

// SHAPE context arrays.

/// Six counts (rate conversion, EQ/compression, filter/volume, DMA, XMA,
/// PCM), then the six arrays and their device addresses.
#[repr(C, packed)]
pub struct ShapeContexts {
    counts: [u32; 6],
    arrays: [*mut c_void; 6],
    apu: [u32; 6],
}

/// Bytes per context: rate conversion, DMA and XMA as fmod clears them;
/// the others (not seen yet) get a generous upper bound.
const CONTEXT_BYTES: [usize; 6] = [32, 256, 256, 16, 64, 256];

static CONTEXTS: Mutex<Option<[usize; 6]>> = Mutex::new(None);

pub extern "system" fn AcpHalAllocateShapeContexts(contexts: *mut ShapeContexts) -> HRESULT {
    if contexts.is_null() {
        return E_INVALIDARG;
    }
    let mut allocated = lock(&CONTEXTS);
    if allocated.is_some() {
        return E_FAIL;
    }
    // SAFETY: the title passes its request; packed fields are copied out.
    let counts = unsafe { std::ptr::addr_of!((*contexts).counts).read_unaligned() };
    let mut arrays: [*mut c_void; 6] = [std::ptr::null_mut(); 6];
    let mut addresses = [0u32; 6];
    for i in 0..6 {
        if counts[i] == 0 {
            continue;
        }
        let (ptr, apu) = match heap_alloc(counts[i] as usize * CONTEXT_BYTES[i], 256) {
            Ok(block) => block,
            Err(refusal) => {
                arrays.iter().for_each(|&p| heap_free(p.cast()));
                drop(allocated);
                refusal.report();
                return E_OUTOFMEMORY;
            }
        };
        (arrays[i], addresses[i]) = (ptr.cast(), apu);
    }
    // SAFETY: as above.
    unsafe {
        std::ptr::addr_of_mut!((*contexts).arrays).write_unaligned(arrays);
        std::ptr::addr_of_mut!((*contexts).apu).write_unaligned(addresses);
    }
    *allocated = Some(arrays.map(|p| p as usize));
    let mut xma = XMA.write().unwrap_or_else(|e| e.into_inner());
    xma.array = arrays[4] as usize;
    xma.voices = (0..counts[4]).map(|_| Mutex::new(None)).collect();
    xma.kept = (0..counts[4]).map(|_| Mutex::new(None)).collect();
    xma.occupied = (0..counts[4].div_ceil(64))
        .map(|_| AtomicU64::new(0))
        .collect();
    S_OK
}

pub extern "system" fn AcpHalReleaseShapeContexts() -> HRESULT {
    match lock(&CONTEXTS).take() {
        Some(arrays) => {
            *XMA.write().unwrap_or_else(|e| e.into_inner()) = Xma::EMPTY;
            arrays.iter().for_each(|&p| heap_free(p as *mut u8));
            S_OK
        }
        None => E_FAIL,
    }
}

// The XMA decoder.
//
// An XMA context (16 words in the shared context array) names up to two
// input buffers of 2 KiB packets, a ring of 256-byte output blocks the
// hardware fills with 16-bit PCM, and the read offset the title advances
// by command. Words and bit fields, as titles write them:
// 0: input 0 size in packets (0-11), loop count (12-19, 255 forever),
//    valid inputs (20-21), output size in blocks (22-26), write block
//    (27-31, hardware);
// 1: input 1 size (0-11), loop end subframe (12-13), loop start subframes
//    to skip (17-19), subframes to skip at the start (24-26), sample rate
//    (27-28: 24, 32, 44.1, 48 kHz), stereo (29), output writable (31);
// 2: read position in bits (0-25), error status (26-30), error (31);
// 3: loop start in bits (0-25); 4: loop end in bits (0-25), current input
//    (31); 5, 6: input addresses; 7: output address; 8: overlap buffer;
//    9: read block (0-4).
// Titles read back only the write block, "writable" and the read block,
// and take whatever lies between read and write.
// shortcut: each enabled context decodes from a cold state and the overlap
// buffer is ignored (titles copy it between consecutive contexts of one
// voice), unless `WINMAC_XMA_KEEP=1` (`How::keep`, `Ticket`).

use crate::kerne::XmaDecoder;
use winmac_formats::xma;

const ENABLE_XMA: u32 = 5;
const ENABLE_XMAS: u32 = 6;
const DISABLE_XMA: u32 = 7;
const DISABLE_XMAS: u32 = 8;
const ADVANCE_XMA_READ: u32 = 18;

const BLOCK_BYTES: usize = 256;
const SAMPLES_PER_BLOCK: usize = BLOCK_BYTES / 2;
/// Error status: the input ran out.
const INPUT_INVALID: u32 = 4;

/// What a voice does beyond the first implementation, each off unless set.
#[derive(Clone, Copy, Default)]
struct How {
    /// Have the next frame decoded before the ring has room for it, so that
    /// room is filled at once, on the title's own command
    /// (`WINMAC_XMA_AHEAD=1`).
    ahead: bool,
    /// Give the title no block padded with silence while there is input, and
    /// read a frame on from one input into the other (`WINMAC_XMA_SEAMS=1`).
    seams: bool,
    /// Keep what a voice needs to go on where it stopped while the title has
    /// it off, or has given it no new input yet (`WINMAC_XMA_KEEP=1`). The
    /// hardware keeps that in the context and in memory of the title's, so a
    /// voice that is switched on for a few blocks at a time sounds as one
    /// that stays on: half of each frame is added to the next one's start.
    /// An input is the title's again when the last of its samples are in the
    /// ring, not when they are decoded: it may switch the voice off then.
    keep: bool,
}

/// What we leave in a context's memory for the overlap between frames, where
/// the hardware leaves the overlap itself: which voice's state it is. Our
/// decoder has more to keep than fits there, so that stays on our side
/// (`Xma::named`). A title that goes on with a voice on another context copies
/// that memory there, and clears it for a new sound.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Ticket {
    /// The voice, and the context it was on.
    id: u64,
    index: u32,
}

/// What a context's memory for the overlap holds.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Overlap {
    /// The title gave it none.
    Nowhere,
    /// Nothing of ours.
    Clear,
    Of(Ticket),
}

impl Ticket {
    const MAGIC: u32 = 0x584d_4157;
    const BYTES: usize = 16;

    fn leave(self, context: Context) {
        let mut bytes = [0; Self::BYTES];
        bytes[..4].copy_from_slice(&Self::MAGIC.to_le_bytes());
        bytes[4..8].copy_from_slice(&self.index.to_le_bytes());
        bytes[8..].copy_from_slice(&self.id.to_le_bytes());
        with_heap_bytes(context.get(8), Self::BYTES, |b| b.copy_from_slice(&bytes));
    }

    fn find(context: Context) -> Overlap {
        let read = |b: &mut [u8]| {
            let (magic, rest) = b.split_first_chunk::<4>()?;
            let (index, id) = rest.split_first_chunk::<4>()?;
            (u32::from_le_bytes(*magic) == Self::MAGIC).then_some(Ticket {
                id: u64::from_le_bytes(*id.first_chunk()?),
                index: u32::from_le_bytes(*index),
            })
        };
        match context.get(8) {
            0 => Overlap::Nowhere,
            at => match with_heap_bytes(at, Self::BYTES, read) {
                None => Overlap::Nowhere,
                Some(None) => Overlap::Clear,
                Some(Some(ticket)) => Overlap::Of(ticket),
            },
        }
    }
}

fn how() -> How {
    static HOW: OnceLock<How> = OnceLock::new();
    *HOW.get_or_init(|| {
        let on = |name| std::env::var_os(name).is_some_and(|v| v == "1");
        How { ahead: on("WINMAC_XMA_AHEAD"), seams: on("WINMAC_XMA_SEAMS"), keep: on("WINMAC_XMA_KEEP") }
    })
}

struct Voice {
    /// Tells the voice from others its context had or will have.
    id: u64,
    /// `None` before the first frame. What it has is boxed, as a frame
    /// decodes on a copy where the voice's lock is given back meanwhile.
    decoder: Option<XmaDecoder>,
    pcm: VecDeque<i16>,
    /// Samples per channel still to drop (start or loop subframe skips).
    skip: usize,
    ended: bool,
    /// The input that is used up once `pcm` is in the ring (`How::keep`).
    used: Option<u32>,
    /// The start of a frame whose end the title has not given yet
    /// (`frame_head`; `How::keep`).
    cut: Option<(Vec<u8>, usize)>,
    /// Frames decoded since the last block was written.
    barren: u32,
    trace: Trace,
    ring: Ring,
    /// Where it reads next, what the stream is, and since when it is off.
    place: Place,
    format: (usize, u32),
    stopped: Option<Instant>,
    /// Memory for the next decoders and the next frame's samples (`reuse`).
    idle: Vec<XmaDecoder>,
    buffer: Vec<i16>,
}

/// Voices that ended, for the next ones to begin in (`reuse`).
static SPARE: Mutex<Vec<Box<Voice>>> = Mutex::new(Vec::new());

/// Where a voice reads next: which input, that input's address and the bit in
/// it; and which of the inputs have something left, a bit each.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Place {
    current: u32,
    input: u32,
    read: u32,
    valid: u32,
}

impl Place {
    /// Whether the title filled the input that ran out before the other, full
    /// one was read, which then waits for its turn: the first implementation
    /// stays at an input until it needs the next frame.
    fn passed_over(self, now: Self) -> bool {
        self.valid == 1 << (1 - self.current) && now.current == self.current && now.valid == 3
    }
}

impl Voice {
    fn new(context: Context, skip: usize) -> Self {
        Self {
            id: Self::next_id(),
            decoder: None,
            pcm: VecDeque::new(),
            skip,
            ended: false,
            used: None,
            cut: None,
            barren: 0,
            trace: Trace::new(),
            ring: Ring::new(),
            place: context.place(),
            format: context.format(),
            stopped: None,
            idle: Vec::new(),
            buffer: Vec::new(),
        }
    }

    /// [`Voice::new`], in the memory of one that ended where there is one.
    fn begin(context: Context, skip: usize) -> Box<Self> {
        let spare = if reuse() { lock(&SPARE).pop() } else { None };
        match spare {
            Some(voice) => voice.over(context, skip),
            None => Box::new(Self::new(context, skip)),
        }
    }

    /// A new voice in this one's memory.
    fn over(mut self: Box<Self>, context: Context, skip: usize) -> Box<Self> {
        let mut idle = std::mem::take(&mut self.idle);
        idle.extend(self.decoder.take());
        let (mut pcm, buffer) = (std::mem::take(&mut self.pcm), std::mem::take(&mut self.buffer));
        pcm.clear();
        *self = Self { idle, buffer, pcm, ..Self::new(context, skip) };
        self
    }

    /// The title is done with the voice.
    fn end(self: Box<Self>) {
        /// More than a title has on at once.
        const SPARES: usize = 256;
        if reuse() {
            let mut spare = lock(&SPARE);
            if spare.capacity() == 0 {
                spare.reserve_exact(SPARES);
            }
            if spare.len() < SPARES {
                spare.push(self);
            }
        }
    }

    /// Decodes a frame of the voice's.
    fn decode(&mut self, context: Context, taken: &Taken) -> (Vec<i16>, Option<xma::Error>) {
        let idle = &mut self.idle;
        let decoder = self.decoder.get_or_insert_with(|| {
            audio_watch::timed(Shared::Memory, || new_decoder(context, idle.pop()))
        });
        decode_frame(decoder, taken, std::mem::take(&mut self.buffer))
    }

    fn next_id() -> u64 {
        static IDS: AtomicU64 = AtomicU64::new(0);
        IDS.fetch_add(1, Ordering::Relaxed)
    }

    /// What a voice enabled now, with `skip` samples to drop, goes on from, if
    /// this one is what its context did before and the title gave no memory
    /// for the overlap, which would say it.
    /// `skip` is `None` where it says nothing (`switch_on`).
    fn goes_on(&self, context: Context, skip: Option<usize>) -> Start {
        // A stretch of sound ends and the next begins within a few blocks.
        const SOON: std::time::Duration = std::time::Duration::from_millis(100);
        // Put there by us as it was used up (`put_frame`): any other number
        // is the title's, for a new sound.
        if skip.is_some_and(|s| s != self.skip) || self.format != context.format() {
            return Start::New;
        }
        self.seen_from_here(context, self.stopped.is_none_or(|s| s.elapsed() < SOON))
    }

    /// Where `context` reads, seen from where this voice stopped; `New` if it
    /// is no place that follows. `soon`: it was on until just now.
    fn seen_from_here(&self, context: Context, soon: bool) -> Start {
        let (was, now) = (self.place, context.place());
        if was.valid == 0 {
            return if soon { Start::Fed } else { Start::New };
        }
        if (was.current, was.input, was.read) == (now.current, now.input, now.read) {
            return Start::Same;
        }
        let read = with_heap_bytes(now.input, xma::PACKET_BYTES, |d| frame_start(d, now.read as usize));
        let packet = xma::PACKET_BYTES * 8;
        if soon && was.read >= 32 && read.is_some_and(|r| r % packet == was.read as usize % packet) {
            return Start::Moved;
        }
        Start::New
    }

    /// A new voice that decodes on from this one's last frame.
    fn from_state(&self, context: Context, skip: usize) -> Self {
        Self { decoder: self.decoder.clone(), cut: self.cut.clone(), ..Self::new(context, skip) }
    }

    /// The voice, switched on again with `skip` samples to drop.
    fn on_again(mut self: Box<Self>, context: Context, skip: usize) -> Box<Self> {
        // A frame of it that is being decoded was taken before the title
        // changed the context, and is taken again.
        self.id = Self::next_id();
        self.skip = skip;
        self.used = self.used.map(|_| context.field(4, 31, 1));
        (self.ended, self.stopped) = (false, None);
        (self.trace, self.ring, self.barren) = (Trace::new(), Ring::new(), 0);
        self
    }
}

/// What a voice did, for the debug log when it is disabled.
struct Trace {
    since: Instant,
    /// Samples per channel written to the ring.
    produced: usize,
    /// Blocks the title took (command 18), how often, and how often it
    /// found the ring less than full.
    taken: usize,
    takes: u32,
    partial_takes: u32,
    frames: u32,
    bad_frames: u32,
    /// The loudest sample written.
    peak: i16,
    /// Milliseconds after enabling when the input ran out.
    ended_ms: Option<u128>,
}

impl Trace {
    fn new() -> Self {
        Self {
            since: Instant::now(),
            produced: 0,
            taken: 0,
            takes: 0,
            partial_takes: 0,
            frames: 0,
            bad_frames: 0,
            peak: 0,
            ended_ms: None,
        }
    }
}

struct Xma {
    /// Host address of the context array.
    array: usize,
    /// One entry per context, `Some` while enabled. Each has its own lock,
    /// so a command for one voice never waits for others to decode (the
    /// title sends them from its time-critical mixer thread). A voice is
    /// boxed: it holds a decoder of about 14 KB, which would otherwise be
    /// resident for each of the 512 contexts a title asks for, enabled or not.
    voices: Vec<Mutex<Option<Box<Voice>>>>,
    /// Bit `index % 64` of word `index / 64` is set while `voices[index]` is
    /// `Some`, so a pass visits only the enabled voices. Changed only with
    /// the voice's lock held, which keeps the two in step.
    occupied: Vec<AtomicU64>,
    /// The voices last switched off, by context (`How::keep`; `None` without
    /// it), and the last ones whose context has another voice since. Only the
    /// title's calls lock these.
    kept: Vec<Mutex<Option<Box<Voice>>>>,
    parted: Mutex<VecDeque<Box<Voice>>>,
}

impl Xma {
    const EMPTY: Xma = Xma {
        array: 0,
        voices: Vec::new(),
        occupied: Vec::new(),
        kept: Vec::new(),
        parted: Mutex::new(VecDeque::new()),
    };
}

/// Written only when the context arrays are allocated or released.
static XMA: RwLock<Xma> = RwLock::new(Xma::EMPTY);

fn xma() -> RwLockReadGuard<'static, Xma> {
    XMA.read().unwrap_or_else(|e| e.into_inner())
}

/// A context's words in title memory.
#[derive(Clone, Copy)]
struct Context(*mut u32);

impl Context {
    /// A word the title reads and writes concurrently, like the hardware's.
    /// The samples of a block are written before the word that says so, and
    /// must be seen in that order (on x86-64 any two stores are).
    fn word(self, word: usize) -> &'static AtomicU32 {
        // SAFETY: inside the context array, which is aligned to 64 bytes.
        unsafe { AtomicU32::from_ptr(self.0.add(word)) }
    }

    fn get(self, word: usize) -> u32 {
        self.word(word).load(Ordering::Acquire)
    }

    fn set(self, word: usize, value: u32) {
        self.word(word).store(value, Ordering::Release)
    }

    fn field(self, word: usize, shift: u32, bits: u32) -> u32 {
        (self.get(word) >> shift) & ((1 << bits) - 1)
    }

    fn set_field(self, word: usize, shift: u32, bits: u32, value: u32) {
        let mask = ((1u32 << bits) - 1) << shift;
        self.set(word, (self.get(word) & !mask) | ((value << shift) & mask));
    }

    fn channels(self) -> usize {
        1 + self.field(1, 29, 1) as usize
    }

    /// Channels and the sample rate's code.
    fn format(self) -> (usize, u32) {
        (self.channels(), self.field(1, 27, 2))
    }

    fn place(self) -> Place {
        let current = self.field(4, 31, 1);
        Place {
            current,
            input: input(self, current).0,
            read: self.field(2, 0, 26),
            valid: self.field(0, 20, 2),
        }
    }
}

impl Xma {
    fn context(&self, index: u32) -> Option<Context> {
        ((index as usize) < self.voices.len() && self.array != 0)
            .then(|| Context((self.array + index as usize * 64) as *mut u32))
    }

    fn enable(&self, index: u32) {
        self.switch_on(index, how());
    }

    fn disable(&self, index: u32) {
        self.switch_off(index, how());
    }

    fn switch_on(&self, index: u32, how: How) {
        let Some(context) = self.context(index) else {
            return;
        };
        let mut slot = audio_watch::lock(&self.voices[index as usize], Shared::Voice);
        context.set_field(2, 26, 6, 0);
        tracing::debug!(
            index,
            words = ?(0..10).map(|w| format!("{:08x}", context.get(w))).collect::<Vec<_>>(),
            "XMA voice enabled"
        );
        #[cfg(feature = "diagnostics")]
        dump_input(index, context);
        let skip = context.field(1, 24, 3) as usize * xma::SUBFRAME_SAMPLES;
        let mut goes_on = None;
        if how.keep || audio_watch::on() {
            // Its lock is given back for what follows, which takes others'.
            let on = slot.take();
            self.occupied[index as usize / 64].fetch_and(!(1 << (index % 64)), Ordering::Release);
            drop(slot);
            let already = on.is_some();
            let before = on.or_else(|| lock(&self.kept[index as usize]).take());
            if before.as_ref().is_some_and(|v| v.place.passed_over(context.place())) {
                audio_watch::xma_passed_over();
            }
            let from;
            (from, goes_on) = self.continues(context, before, skip, how);
            // Without `keep` every start decodes from nothing, and drops as
            // much again as the title once said.
            let whole = matches!(from, Start::Same | Start::Moved | Start::Fed);
            let dropped = goes_on.take_if(|_| !how.keep).filter(|_| whole).map_or(0, |v| v.pcm.len() / v.format.0 + skip);
            audio_watch::xma_started(from, already, skip, dropped);
            slot = audio_watch::lock(&self.voices[index as usize], Shared::Voice);
        }
        let voice = goes_on.unwrap_or_else(|| audio_watch::timed(Shared::Memory, || Voice::begin(context, skip)));
        if how.keep || audio_watch::on() {
            Ticket { id: voice.id, index }.leave(context);
        }
        let before = slot.replace(voice);
        self.occupied[index as usize / 64].fetch_or(1 << (index % 64), Ordering::Release);
        drop(slot);
        if let Some(before) = before {
            before.end();
        }
        audio_watch::timed(Shared::Wake, wake_decoder);
    }

    /// What a voice enabled now goes on from, and that voice, ready to; the
    /// voice its context had `before` is kept if it is not that one.
    fn continues(&self, context: Context, before: Option<Box<Voice>>, skip: usize, how: How) -> (Start, Option<Box<Voice>>) {
        let overlap = Ticket::find(context);
        let format = context.format();
        match (overlap, before) {
            // The title gave no memory to tell by.
            (Overlap::Nowhere, Some(before)) => {
                // Without `keep` the count in the context stays what the
                // title put there.
                match before.goes_on(context, how.keep.then_some(skip)) {
                    Start::New => {
                        audio_watch::timed(Shared::Memory, || before.end());
                        (Start::New, None)
                    }
                    from => (from, Some(before.on_again(context, skip))),
                }
            }
            (Overlap::Of(ticket), Some(before)) if before.id == ticket.id && before.format == format => {
                match before.seen_from_here(context, true) {
                    Start::New => (Start::Jumped, Some(Box::new(before.from_state(context, skip)))),
                    from => (from, Some(before.on_again(context, skip))),
                }
            }
            (overlap, before) => {
                let named = match overlap {
                    Overlap::Of(ticket) => self.named(ticket, context, skip),
                    _ => None,
                };
                if let Some(before) = before {
                    /// Enough for a title that takes whichever context is free.
                    const PARTED: usize = 64;
                    let mut parted = lock(&self.parted);
                    while parted.len() >= PARTED {
                        if let Some(voice) = parted.pop_back() {
                            audio_watch::timed(Shared::Memory, || voice.end());
                        }
                    }
                    parted.push_front(before);
                }
                (if named.is_some() { Start::Carried } else { Start::New }, named)
            }
        }
    }

    /// The voice `ticket` names, which had another context, for `context` to go
    /// on from: all of it where it goes on at that voice's place, else a new
    /// one with that voice's decoder.
    fn named(&self, ticket: Ticket, context: Context, skip: usize) -> Option<Box<Voice>> {
        let is = |v: &Voice| v.id == ticket.id && v.format == context.format();
        let follows = |v: &Voice| matches!(v.seen_from_here(context, true), Start::Same | Start::Moved);
        // It may be on still, with its input used up.
        if let Some(v) = lock(self.voices.get(ticket.index as usize)?).as_deref().filter(|v| is(v)) {
            return Some(Box::new(v.from_state(context, skip)));
        }
        let mut kept = lock(&self.kept[ticket.index as usize]);
        if let Some(v) = kept.as_deref().filter(|v| is(v)) {
            return if follows(v) {
                kept.take().map(|v| v.on_again(context, skip))
            } else {
                Some(Box::new(v.from_state(context, skip)))
            };
        }
        drop(kept);
        let mut parted = lock(&self.parted);
        let at = parted.iter().position(|v| is(v))?;
        if follows(&parted[at]) {
            parted.remove(at).map(|v| v.on_again(context, skip))
        } else {
            Some(Box::new(parted[at].from_state(context, skip)))
        }
    }

    fn switch_off(&self, index: u32, how: How) {
        let Some(context) = self.context(index) else {
            return;
        };
        let mut slot = audio_watch::lock(&self.voices[index as usize], Shared::Voice);
        let Some(mut voice) = slot.take() else {
            return;
        };
        self.occupied[index as usize / 64].fetch_and(!(1 << (index % 64)), Ordering::Release);
        voice.place = context.place();
        drop(slot);
        let t = &voice.trace;
        tracing::debug!(
            index,
            ms = t.since.elapsed().as_millis(),
            produced = t.produced,
            taken = t.taken * SAMPLES_PER_BLOCK / context.channels(),
            takes = t.takes,
            partial_takes = t.partial_takes,
            frames = t.frames,
            bad_frames = t.bad_frames,
            peak = t.peak,
            input_ended_ms = ?t.ended_ms,
            read_bit = context.field(2, 0, 26),
            input_bits = context.field(0, 0, 12) * xma::PACKET_BYTES as u32 * 8,
            "XMA voice disabled"
        );
        if how.keep || audio_watch::on() {
            if voice.place.valid == 0 {
                audio_watch::xma_left(voice.pcm.len() / voice.format.0);
            }
            voice.stopped = Some(Instant::now());
            let before = lock(&self.kept[index as usize]).replace(voice);
            if let Some(before) = before {
                audio_watch::timed(Shared::Memory, || before.end());
            }
        } else {
            voice.end();
        }
    }

    /// Moves the title's read block on, which frees output space.
    fn advance_read(&self, index: u32, blocks: u32) {
        let Some(context) = self.context(index) else {
            return;
        };
        // The decoder writes the same words.
        let mut slot = audio_watch::lock(&self.voices[index as usize], Shared::Voice);
        let size = context.field(0, 22, 5).max(1);
        let had = ready_blocks(context, size);
        // The count is the title's: reduced first, so the sum stays small.
        let read = (context.field(9, 0, 5) + blocks % size) % size;
        context.set_field(9, 0, 5, read);
        if blocks > 0 {
            context.set_field(1, 31, 1, 1);
        }
        if let Some(voice) = &mut *slot {
            let t = &mut voice.trace;
            t.taken += blocks as usize;
            t.takes += 1;
            t.partial_takes += u32::from(blocks < size);
            voice.ring.taken(blocks, had, size, voice.ended);
            if how().ahead {
                give_ready(context, voice);
            }
        }
        drop(slot);
        audio_watch::timed(Shared::Wake, wake_decoder);
    }

    /// The indices of the enabled contexts, in ascending order.
    fn enabled(&self) -> impl Iterator<Item = u32> + '_ {
        self.occupied.iter().enumerate().flat_map(|(n, word)| {
            let mut bits = word.load(Ordering::Acquire);
            std::iter::from_fn(move || {
                (bits != 0).then(|| {
                    let index = n as u32 * 64 + bits.trailing_zeros();
                    bits &= bits - 1;
                    index
                })
            })
        })
    }

    /// Fills every enabled context's output as far as it has room; false
    /// when there was none to fill.
    fn pump(&self) -> bool {
        /// One pass at a time: with the voices' locks given back meanwhile
        /// (`pump_frame`), two would take the same frame.
        static PASS: Mutex<()> = Mutex::new(());
        let _pass = short_locks().then(|| lock(&PASS));
        let start = Instant::now();
        let entered = audio_watch::stamp();
        let mut active = 0;
        if short_locks() {
            active = self.pump_in_turn(how());
        } else {
            for index in self.enabled() {
                if let (Some(context), Some(voice)) = (
                    self.context(index),
                    &mut *lock(&self.voices[index as usize]),
                ) {
                    pump(context, voice, how());
                    active += 1;
                }
            }
        }
        audio_watch::xma_pass(entered, active);
        let took = start.elapsed();
        if took.as_millis() >= 4 {
            tracing::debug!(active, ms = took.as_millis(), "slow XMA decoding pass");
        }
        active > 0
    }

    /// [`pump`] for every enabled voice, a frame of each in turn: a pass over
    /// many voices takes milliseconds, and the first blocks of the last one,
    /// or of one enabled meanwhile, need not wait for the whole rings of the
    /// others. How many voices there were.
    fn pump_in_turn(&self, how: How) -> u32 {
        let mut most = 0;
        loop {
            let (mut enabled, mut more) = (0, false);
            for index in self.enabled() {
                let decoded = self.pump_frame(index, how);
                enabled += u32::from(decoded.is_some());
                more |= decoded == Some(true);
            }
            most = most.max(enabled);
            if !more {
                return most;
            }
        }
    }

    /// Fills a voice's ring with what is decoded, and decodes one frame more
    /// where it has room, with the voice's lock given back meanwhile, so that
    /// a command of the title's for it does not wait for that. Whether there
    /// was one to decode; `None` when the voice is not enabled.
    fn pump_frame(&self, index: u32, how: How) -> Option<bool> {
        let context = self.context(index)?;
        let mut slot = lock(&self.voices[index as usize]);
        let voice = slot.as_mut()?;
        let Some(taken) = fill(context, voice, how) else {
            voice.barren = 0;
            return Some(false);
        };
        let id = voice.id;
        // A copy, 14 KB: should the title switch the voice off before the
        // frame is back, what it keeps goes with where it reads next.
        let (idle, buffer) = (voice.idle.pop(), std::mem::take(&mut voice.buffer));
        let mut decoder = audio_watch::timed(Shared::Memory, || match (&voice.decoder, idle) {
            (Some(decoder), Some(mut memory)) => {
                memory.clone_from(decoder);
                memory
            }
            (Some(decoder), None) => decoder.clone(),
            (None, idle) => new_decoder(context, idle),
        });
        drop(slot);
        let pcm = decode_frame(&mut decoder, &taken, buffer);
        let mut slot = lock(&self.voices[index as usize]);
        // Otherwise the title disabled that voice meanwhile, and what is
        // there now is another: the frame was not this one's.
        if let Some(voice) = slot.as_mut().filter(|v| v.id == id) {
            let before = voice.decoder.replace(decoder);
            if reuse() {
                voice.idle.extend(before);
            } else {
                audio_watch::timed(Shared::Memory, || drop(before));
            }
            put_frame(context, voice, how, &taken, pcm);
            voice.barren += 1;
            give_ready(context, voice);
        }
        Some(true)
    }
}

/// How many blocks of a ring of `size` wait for the title.
fn ready_blocks(context: Context, size: u32) -> u32 {
    let (write, read) = (context.field(0, 27, 5) % size, context.field(9, 0, 5) % size);
    match (write + size - read) % size {
        0 if context.field(1, 31, 1) == 0 => size,
        blocks => blocks,
    }
}

/// Fills the voice's ring as far as it has room and there is input.
fn pump(context: Context, voice: &mut Voice, how: How) {
    voice.barren = 0;
    while let Some(taken) = fill(context, voice, how) {
        let pcm = voice.decode(context, &taken);
        put_frame(context, voice, how, &taken, pcm);
        voice.barren += 1;
    }
}

/// Fills the ring with what is decoded; the frame to decode next, or `None`
/// when the ring is full or the input has ended.
fn fill(context: Context, voice: &mut Voice, how: How) -> Option<Taken> {
    // A start skips up to seven subframes, which is the whole first frame and
    // part of the second. The first implementation wrote a block after each
    // frame whether it was full or not; past four without enough for one (a
    // loop that skips all of itself) so does this one.
    let patience = if how.seams { 4 } else { 1 };
    let size = context.field(0, 22, 5);
    if size == 0 {
        return None;
    }
    while context.field(1, 31, 1) == 1 {
        if voice.pcm.len() < SAMPLES_PER_BLOCK && voice.barren < patience {
            match take_frame(context, voice, how) {
                Input::Frame(taken) => return Some(taken),
                Input::Ended => return None,
                Input::Next if how.seams => {
                    voice.barren += 1;
                    continue;
                }
                Input::Next => {}
            }
        }
        if !write_block(context, voice, size) {
            return None;
        }
    }
    if how.ahead && voice.pcm.len() < SAMPLES_PER_BLOCK {
        return take_ahead(context, voice);
    }
    None
}

/// Writes one block of what is decoded to the ring; false when the title's
/// memory for it is gone.
fn write_block(context: Context, voice: &mut Voice, size: u32) -> bool {
    // The write block is the title's too: taken modulo the ring before
    // the first write, which would otherwise land past the ring's end.
    let write = context.field(0, 27, 5) % size;
    let address = context.get(7) as usize + write as usize * BLOCK_BYTES;
    if voice.pcm.len() < SAMPLES_PER_BLOCK && !voice.ended {
        audio_watch::xma_padded(SAMPLES_PER_BLOCK - voice.pcm.len());
    }
    let written = audio_watch::timed(Shared::Write, || {
        with_heap_bytes(address as u32, BLOCK_BYTES, |out| {
            write_pcm_block(&mut voice.pcm, &mut voice.trace.peak, out);
        })
    });
    if written.is_none() {
        return false;
    }
    voice.barren = 0;
    voice.trace.produced += SAMPLES_PER_BLOCK / context.channels();
    let write = (write + 1) % size;
    context.set_field(0, 27, 5, write);
    // The read block is the title's: taken modulo the ring like the
    // write block and `advance_read`'s. Compared as it is, one at or
    // past the end would never be met, and a stream that loops would
    // keep this voice (and its lock) filling forever.
    let full = write == context.field(9, 0, 5) % size;
    if full {
        // Full: nothing more until the title advances its read block.
        context.set_field(1, 31, 1, 0);
    }
    give_input_back(context, voice);
    voice.ring.written(full);
    true
}

/// Gives the title back an input that is used up, now that the last of its
/// samples are in the ring, but for less than a block.
fn give_input_back(context: Context, voice: &mut Voice) {
    if voice.pcm.len() < SAMPLES_PER_BLOCK
        && let Some(input) = voice.used.take()
    {
        turn_to_the_other(context, input);
        voice.place = context.place();
    }
}

/// `input` is used up, and the other one is next, as on the hardware: a title
/// that fills it again at once has it read after that.
fn turn_to_the_other(context: Context, input: u32) {
    context.set_field(4, 31, 1, 1 - input);
    context.set_field(2, 0, 26, 0);
    context.set_field(0, 20 + input, 1, 0);
}

/// Fills room in the ring with blocks that are decoded already. For what the
/// title just made (`How::ahead`) on its own thread: the decoder's may wait
/// for a core.
fn give_ready(context: Context, voice: &mut Voice) {
    let size = context.field(0, 22, 5);
    while size != 0
        && context.field(1, 31, 1) == 1
        && voice.pcm.len() >= SAMPLES_PER_BLOCK
        && write_block(context, voice, size)
    {}
}

/// Takes one output block from the queue, using its two contiguous runs.
fn write_pcm_block(pcm: &mut VecDeque<i16>, peak: &mut i16, out: &mut [u8]) {
    let samples = pcm.len().min(SAMPLES_PER_BLOCK);
    let (front, back) = pcm.as_slices();
    let front = &front[..samples.min(front.len())];
    let back = &back[..samples - front.len()];
    let (out, silence) = out.split_at_mut(samples * 2);
    let (out_front, out_back) = out.as_chunks_mut::<2>().0.split_at_mut(front.len());
    let mut loudest = *peak;
    for (input, output) in [(front, out_front), (back, out_back)] {
        for (&sample, bytes) in input.iter().zip(output) {
            *bytes = sample.to_le_bytes();
            loudest = loudest.max(sample.saturating_abs());
        }
    }
    *peak = loudest;
    silence.fill(0);
    drop(pcm.drain(..samples));
}

/// A frame taken out of a voice's input.
struct Taken {
    frame: xma::Frame,
    /// The bit of the input it was read at, and which input that was.
    at: usize,
    current: u32,
    channels: usize,
}

/// What a voice's input had.
enum Input {
    Frame(Taken),
    /// No frame, but there is more: the other input, or the last samples.
    Next,
    /// Nothing, and nothing to come.
    Ended,
}

/// In `idle`'s memory where there is one.
fn new_decoder(context: Context, idle: Option<XmaDecoder>) -> XmaDecoder {
    const RATES: [u32; 4] = [24_000, 32_000, 44_100, 48_000];
    let rate = RATES[context.field(1, 27, 2) as usize];
    XmaDecoder::new_in(context.channels(), rate, idle)
}

/// The address and packets of input 0 or 1.
fn input(context: Context, which: u32) -> (u32, usize) {
    let (address, packets) = match which {
        0 => (context.get(5), context.field(0, 0, 12)),
        _ => (context.get(6), context.field(1, 0, 12)),
    };
    (address & !0x7ff, packets as usize)
}

/// Where input `current` is read next, and the frame there (`None`: it does
/// not hold a whole one), copied out with the heap held; `None` when the
/// input's memory is gone.
fn frame_at(context: Context, current: u32) -> Option<(usize, Option<xma::Frame>)> {
    let (address, packets) = input(context, current);
    let read = context.field(2, 0, 26) as usize;
    with_heap_bytes(address, packets * xma::PACKET_BYTES, |data| {
        let at = frame_start(data, read);
        (at, xma::read_frame(data, at))
    })
}

/// The bit a frame begins at in an input that is read from bit `read` on: 0
/// stands for the first one that begins in it.
fn frame_start(data: &[u8], read: usize) -> usize {
    match read {
        0..32 => 32 + xma::packet(data, 0).map_or(0, |p| p.first_frame_bit as usize),
        _ => read,
    }
}

/// No frame is longer than this many packets (15 bits of length).
const LONGEST_FRAME: usize = 3;

/// The start of the frame at bit `at` of input `current`, which ends in
/// another input: the packets from there on, and the bit in them.
fn frame_head(context: Context, current: u32, at: usize) -> Option<(Vec<u8>, usize)> {
    let first = at / (xma::PACKET_BYTES * 8);
    let (address, packets) = input(context, current);
    let left = packets.checked_sub(first).filter(|n| (1..=LONGEST_FRAME).contains(n))?;
    let mut data = Vec::with_capacity((left + LONGEST_FRAME) * xma::PACKET_BYTES);
    let offset = u32::try_from(first * xma::PACKET_BYTES).ok()?;
    with_heap_bytes(address.checked_add(offset)?, left * xma::PACKET_BYTES, |d| {
        data.extend_from_slice(d);
    })?;
    Some((data, at - first * xma::PACKET_BYTES * 8))
}

/// The frame that starts with `head` and ends in input `which`, whose first
/// packet says how many of its bits finish the frame before.
fn frame_from((mut data, at): (Vec<u8>, usize), context: Context, which: u32) -> Option<xma::Frame> {
    let head = data.len() * 8;
    let (address, packets) = input(context, which);
    let first = with_heap_bytes(address, packets.min(LONGEST_FRAME) * xma::PACKET_BYTES, |d| {
        data.extend_from_slice(d);
        frame_start(d, 0)
    })?;
    // Another sound's input does not go on where this frame ends.
    xma::read_frame(&data, at).filter(|f| f.next.is_none_or(|n| n == head + first))
}

/// The frame at bit `at` of input `current` that ends in the other one: the
/// hardware reads on from one input into the next.
fn frame_across(context: Context, current: u32, at: usize) -> Option<xma::Frame> {
    if context.field(0, 20, 2) & (1 << (1 - current)) == 0 {
        return None;
    }
    let mut frame = frame_from(frame_head(context, current, at)?, context, 1 - current)?;
    // This input is used up with it.
    (frame.start, frame.next) = (at, None);
    Some(frame)
}

/// Whether `frame` is the last one of a loop.
fn ends_loop(context: Context, frame: &xma::Frame) -> bool {
    let loop_end = context.field(4, 0, 26) as usize;
    loop_end != 0
        && (frame.start == loop_end
            || (frame.start < loop_end && frame.next.is_none_or(|n| loop_end < n)))
}

/// The frame after the ones the ring has room for (`How::ahead`), if taking
/// it early changes nothing the title looks at: not the last one of its
/// input (its "valid" bit asks the title for more) or of a loop.
fn take_ahead(context: Context, voice: &Voice) -> Option<Taken> {
    let current = context.field(4, 31, 1);
    if voice.ended || voice.cut.is_some() || context.field(0, 20, 2) & (1 << current) == 0 {
        return None;
    }
    let (at, frame) = frame_at(context, current)?;
    let frame = frame.filter(|f| f.next.is_some_and(|n| n != 0) && !ends_loop(context, f))?;
    Some(Taken { frame, at, current, channels: context.channels() })
}

/// Takes the next frame out of the current input.
fn take_frame(context: Context, voice: &mut Voice, how: How) -> Input {
    let taken = audio_watch::timed(Shared::Read, || next_frame(context, voice, how));
    if !matches!(taken, Input::Frame(_)) {
        voice.place = context.place();
    }
    taken
}

fn next_frame(context: Context, voice: &mut Voice, how: How) -> Input {
    if voice.ended {
        if !how.keep || context.field(0, 20, 2) == 0 {
            return Input::Ended;
        }
        // The title gave it more while it was on.
        voice.ended = false;
        context.set_field(2, 26, 6, 0);
    }
    let channels = context.channels();
    let mut current = context.field(4, 31, 1);
    let valid = context.field(0, 20, 2);
    if valid & (1 << current) == 0 {
        if valid & (1 << (1 - current)) == 0 {
            // Out of input: the overlap tail, then nothing. The tail is for
            // the next frame if there is one yet (`keep`).
            if !how.keep
                && let Some(decoder) = &mut voice.decoder
            {
                let mut tail = Vec::new();
                decoder.flush(&mut tail);
                voice.pcm.extend(tail);
            }
            voice.ended = true;
            voice.ring.ended();
            voice.trace.ended_ms = Some(voice.trace.since.elapsed().as_millis());
            context.set_field(2, 26, 5, INPUT_INVALID);
            context.set_field(2, 31, 1, 1);
            return if voice.pcm.is_empty() { Input::Ended } else { Input::Next };
        }
        current = 1 - current;
        context.set_field(4, 31, 1, current);
        context.set_field(2, 0, 26, 0);
    }
    let Some((at, frame)) = frame_at(context, current) else {
        context.set_field(0, 20 + current, 1, 0);
        return Input::Next;
    };
    // The end of a frame that started in an input the title has back since.
    if let Some(head) = voice.cut.take()
        && context.field(2, 0, 26) < 32
        && let Some(mut frame) = frame_from(head, context, current)
    {
        (frame.start, frame.next) = (32, Some(at));
        return Input::Frame(Taken { frame, at: 32, current, channels });
    }
    let across = |f: Option<xma::Frame>| if how.seams { f.or_else(|| frame_across(context, current, at)) } else { f };
    if frame.is_none() {
        audio_watch::xma_cut();
    }
    let Some(frame) = across(frame) else {
        // This input is used up.
        if how.keep {
            voice.cut = frame_head(context, current, at);
            turn_to_the_other(context, current);
        } else {
            context.set_field(0, 20 + current, 1, 0);
        }
        return Input::Next;
    };
    Input::Frame(Taken { frame, at, current, channels })
}

/// Decodes a frame; what it could not decode is silence.
fn decode_frame(decoder: &mut XmaDecoder, taken: &Taken, mut pcm: Vec<i16>) -> (Vec<i16>, Option<xma::Error>) {
    pcm.clear();
    audio_watch::timed(Shared::Memory, || pcm.reserve(xma::FRAME_SAMPLES * taken.channels));
    let error = audio_watch::timed(Shared::Decode, || {
        decoder.decode(&taken.frame.data, taken.frame.bits, &mut pcm).err()
    });
    (pcm, error)
}

/// Queues a decoded frame's samples, without what a start or a loop skips of
/// them, and moves the read position on.
fn put_frame(
    context: Context,
    voice: &mut Voice,
    how: How,
    taken: &Taken,
    (mut pcm, error): (Vec<i16>, Option<xma::Error>),
) {
    let Taken { frame, at, current, channels } = taken;
    let (current, channels) = (*current, *channels);
    voice.trace.frames += 1;
    if let Some(e) = error {
        voice.trace.bad_frames += 1;
        audio_watch::xma_bad();
        if voice.trace.bad_frames <= 2 {
            tracing::debug!(
                at,
                bits = frame.bits,
                head = ?&frame.data[..frame.data.len().min(8)],
                %e,
                "XMA frame did not decode"
            );
        }
    }
    let mut next = frame.next.unwrap_or(0);
    let loops = context.field(0, 12, 8);
    let looping = loops > 0 && ends_loop(context, frame);
    if looping {
        let keep = (context.field(1, 12, 2) as usize + 1) * xma::SUBFRAME_SAMPLES * channels;
        pcm.truncate(keep);
        next = context.field(3, 0, 26) as usize;
        if loops != 255 {
            context.set_field(0, 12, 8, loops - 1);
        }
    }
    // What is still to skip is this frame's (the stream's first, or a
    // loop's first when it is its last too).
    let skip = (voice.skip * channels).min(pcm.len());
    voice.skip -= skip / channels;
    audio_watch::timed(Shared::Memory, || {
        voice.pcm.extend(&pcm[skip..]);
        if reuse() {
            voice.buffer = pcm;
        } else {
            drop(pcm);
        }
    });
    if looping {
        // The loop's own skip is of its first frame, decoded next: not of
        // this one, its last.
        voice.skip = context.field(1, 17, 3) as usize * xma::SUBFRAME_SAMPLES;
    }
    if next == 0 && how.keep {
        // Until then it is read from this frame on.
        voice.used = Some(current);
        give_input_back(context, voice);
    } else {
        if next == 0 {
            context.set_field(0, 20 + current, 1, 0);
        }
        context.set_field(2, 0, 26, next as u32);
    }
    if how.keep {
        // What is left to skip, so that a voice switched off and on again
        // does not skip it twice.
        context.set_field(1, 24, 3, (voice.skip / xma::SUBFRAME_SAMPLES) as u32);
    }
    voice.place = context.place();
}

/// `WINMAC_XMA_DUMP=<dir>`: saves the context words (`<n>-<index>.ctx`)
/// and input buffer 0 (`.xma`) of the first 32 voices enabled, to test
/// the decoder on a title's streams outside the title.
#[cfg(feature = "diagnostics")]
fn dump_input(index: u32, context: Context) {
    static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let Some(dir) = std::env::var_os("WINMAC_XMA_DUMP") else {
        return;
    };
    let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if n >= 32 {
        return;
    }
    let dir = std::path::PathBuf::from(dir);
    let words: Vec<u8> = (0..16).flat_map(|w| context.get(w).to_le_bytes()).collect();
    let input = with_heap_bytes(
        context.get(5) & !0x7ff,
        context.field(0, 0, 12) as usize * xma::PACKET_BYTES,
        |data| data.to_vec(),
    );
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join(format!("{n:02}-{index}.ctx")), words);
    let _ = std::fs::write(
        dir.join(format!("{n:02}-{index}.xma")),
        input.unwrap_or_default(),
    );
}

/// Starts the decoding thread on the first enabled voice, and has it fill
/// rings now: a voice just enabled or read from.
///
/// The thread parks with no timeout while no voice is enabled, so this is
/// what wakes it for the next one. Callers enable the voice first and the
/// thread looks for voices before it parks; an unpark that lands before the
/// park leaves a token that makes it return at once. So the thread either
/// sees the voice or is woken, and a wake-up is never missed.
fn wake_decoder() {
    static DECODER: OnceLock<std::thread::Thread> = OnceLock::new();
    DECODER
        .get_or_init(|| {
            std::thread::Builder::new()
                .name("winmac XMA decoder".into())
                .spawn(|| {
                    #[cfg(windows)]
                    super::apu::promote_audio_thread("xma-decoder");
                    loop {
                        if xma().pump() {
                            // A 256-byte output block lasts 2.7 ms at 48 kHz
                            // mono. Polling also sees what a title writes to
                            // a context without a command.
                            std::thread::park_timeout(std::time::Duration::from_millis(2));
                        } else {
                            std::thread::park();
                        }
                    }
                })
                .map_or_else(|_| std::thread::current(), |h| h.thread().clone())
        })
        .unpark();
}

/// Runs an XMA command; false for one this does not know.
fn xma_command(command: u32, word: impl Fn(usize) -> Option<u32>) -> bool {
    let xma = xma();
    match command {
        ENABLE_XMA => xma.enable(word(0).unwrap_or(u32::MAX)),
        DISABLE_XMA => xma.disable(word(0).unwrap_or(u32::MAX)),
        ENABLE_XMAS | DISABLE_XMAS => {
            for i in 0..xma.voices.len() as u32 {
                if word(i as usize / 32).unwrap_or(0) & (1 << (i % 32)) != 0 {
                    match command {
                        ENABLE_XMAS => xma.enable(i),
                        _ => xma.disable(i),
                    }
                }
            }
        }
        ADVANCE_XMA_READ => xma.advance_read(word(0).unwrap_or(u32::MAX), word(1).unwrap_or(0)),
        _ => return false,
    }
    true
}

// The audio coprocessor.

const LOAD_FLOWGRAPH: u32 = 1;
const REGISTER_MESSAGES: u32 = 2;
const UNREGISTER_MESSAGES: u32 = 3;

const FLOWGRAPH_COMPLETED: u32 = 0x02;
const COMMAND_COMPLETED: u32 = 0x10;
const DISCONNECTED: u32 = 0x80;

/// Audio frames of 128 samples at 48 kHz.
const FRAMES_PER_SECOND: u64 = 375;

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Message {
    kind: u32,
    dropped: u32,
    usec: u32,
    data: [u8; 16],
}

struct State {
    connected: bool,
    /// Message kinds the title registered for.
    mask: u32,
    messages: VecDeque<Message>,
    /// Queue size given to `connect`.
    capacity: usize,
    /// Messages lost to a full queue since the last one queued.
    dropped: u32,
    since: Instant,
}

impl State {
    fn usec(&self) -> u64 {
        self.since.elapsed().as_micros() as u64
    }

    fn frame(&self) -> u32 {
        (self.usec() * FRAMES_PER_SECOND / 1_000_000) as u32
    }

    /// Queues a registered message; a full queue drops it and counts it in
    /// the next one that fits.
    fn post(&mut self, kind: u32, data: &[u8]) {
        if self.mask & kind == 0 {
            return;
        }
        if self.messages.len() >= self.capacity {
            self.dropped = self.dropped.saturating_add(1);
            tracing::debug!(kind, dropped = self.dropped, "coprocessor message dropped");
            return;
        }
        let mut message = Message {
            kind,
            dropped: std::mem::take(&mut self.dropped),
            usec: self.usec() as u32,
            data: [0; 16],
        };
        message.data[..data.len()].copy_from_slice(data);
        self.messages.push_back(message);
    }
}

/// The interface object: its method table, then our state.
#[repr(C)]
pub struct Acp {
    vtable: &'static AcpMethods,
    state: Mutex<State>,
}

#[repr(C)]
struct AcpMethods {
    connect: extern "system" fn(*mut Acp, u32, u32) -> HRESULT,
    disconnect: extern "system" fn(*mut Acp) -> HRESULT,
    submit: extern "system" fn(*mut Acp, u32, u64, u32, *const c_void, u32) -> HRESULT,
    pop_message: extern "system" fn(*mut Acp, *mut Message) -> bool,
    message_count: extern "system" fn(*mut Acp) -> u32,
    release: extern "system" fn(*mut Acp),
}

static ACP_METHODS: AcpMethods = AcpMethods {
    connect,
    disconnect,
    submit,
    pop_message,
    message_count,
    release,
};

fn state(this: *mut Acp) -> MutexGuard<'static, State> {
    // SAFETY: title code calls methods on the object `AcpHalCreate` made,
    // which lives until `release`.
    audio_watch::lock(unsafe { &(*this).state }, Shared::Messages)
}

extern "system" fn connect(this: *mut Acp, commands: u32, messages: u32) -> HRESULT {
    if commands == 0 {
        return E_INVALIDARG;
    }
    let mut state = state(this);
    state.connected = true;
    state.capacity = messages as usize;
    S_OK
}

extern "system" fn disconnect(this: *mut Acp) -> HRESULT {
    let mut state = state(this);
    if !state.connected {
        return E_FAIL;
    }
    state.post(DISCONNECTED, &[]);
    state.connected = false;
    S_OK
}

/// Done at once: message registrations take effect, a flowgraph completes
/// unprocessed, a command with an id is acknowledged, and its notification
/// word is set.
extern "system" fn submit(
    this: *mut Acp,
    command: u32,
    id: u64,
    _frame: u32,
    data: *const c_void,
    notification: u32,
) -> HRESULT {
    static SEEN: Mutex<u64> = Mutex::new(0);
    if command < 64 && *lock(&SEEN) & 1 << command == 0 {
        *lock(&SEEN) |= 1 << command;
        tracing::info!(command, "first coprocessor command of this kind");
    }
    let _ours = Ours::enter();
    let word = |at: usize| -> Option<u32> {
        // SAFETY: the command's data starts with these u32 fields.
        (!data.is_null()).then(|| unsafe { data.cast::<u32>().add(at).read_unaligned() })
    };
    // Nothing in the messages changes with a voice's command.
    let done = reuse() && xma_command(command, word);
    if done && id == 0 {
        notify(notification);
        return S_OK;
    }
    let mut state = state(this);
    match command {
        _ if done => {}
        REGISTER_MESSAGES => state.mask |= word(0).unwrap_or(0),
        UNREGISTER_MESSAGES => state.mask &= !word(0).unwrap_or(0),
        LOAD_FLOWGRAPH => {
            let flowgraph = word(1).unwrap_or(0);
            state.post(FLOWGRAPH_COMPLETED, &flowgraph.to_le_bytes());
        }
        _ if xma_command(command, word) => {}
        // shortcut: context updates and the other SHAPE units' commands are
        // acknowledged but not carried out; add them when a title sends
        // them (each kind is logged once above).
        _ => {}
    }
    if id != 0 {
        let mut done = [0u8; 16];
        done[..4].copy_from_slice(&command.to_le_bytes());
        done[4..12].copy_from_slice(&id.to_le_bytes());
        done[12..].copy_from_slice(&state.frame().to_le_bytes());
        state.post(COMMAND_COMPLETED, &done);
    }
    notify(notification);
    S_OK
}

/// Sets a command's notification word, if it has one.
fn notify(notification: u32) {
    if notification != 0 {
        // A block freed meanwhile is left alone (`with_heap_bytes`).
        with_heap_bytes(notification, 4, |word| {
            // SAFETY: a u32 in a live heap block, which the title reads as
            // volatile.
            unsafe { word.as_mut_ptr().cast::<u32>().write_volatile(1) };
        });
    }
}

extern "system" fn pop_message(this: *mut Acp, out: *mut Message) -> bool {
    let Some(message) = state(this).messages.pop_front() else {
        return false;
    };
    if !out.is_null() {
        // SAFETY: the title passes room for one message.
        unsafe { out.write_unaligned(message) };
    }
    true
}

extern "system" fn message_count(this: *mut Acp) -> u32 {
    state(this).messages.len() as u32
}

extern "system" fn release(this: *mut Acp) {
    // SAFETY: made by `AcpHalCreate` with `Box::into_raw`; released once.
    drop(unsafe { Box::from_raw(this) });
}

pub extern "system" fn AcpHalCreate(out: *mut *mut Acp) -> HRESULT {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let acp = Box::new(Acp {
        vtable: &ACP_METHODS,
        state: Mutex::new(State {
            connected: false,
            mask: 0,
            messages: VecDeque::new(),
            capacity: 0,
            dropped: 0,
            since: Instant::now(),
        }),
    });
    // SAFETY: checked non-null.
    unsafe { out.write(Box::into_raw(acp)) };
    S_OK
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "audio",
        dlls: &["acphal.dll"],
        exports: vec![
            hle_export!(AcpHalAllocateShapeContexts),
            hle_export!(AcpHalReleaseShapeContexts),
            hle_export!(AcpHalCreate),
            hle_export!(ApuAlloc),
            hle_export!(ApuCreateHeap),
            hle_export!(ApuFree),
            hle_export!(ApuIsVirtualAddressValid),
            hle_export!(ApuMapApuAddress),
            hle_export!(ApuMapVirtualAddress),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    #[test]
    fn heap_maps_every_byte_of_a_block() {
        let _serial = lock(&CONTEXT_TESTS);
        let (mut ptr, mut apu) = (std::ptr::null_mut(), 0);
        assert_eq!(ApuAlloc(&mut ptr, &mut apu, 0x100, 128, 1), S_OK);
        assert!(apu != 0 && apu.is_multiple_of(128));
        let inner = ptr.cast::<u8>().wrapping_add(0x40).cast_const().cast();
        assert_eq!(ApuMapVirtualAddress(inner), apu + 0x40);
        assert!(ApuIsVirtualAddressValid(ptr, 128));
        assert_eq!(heap_unmap(apu + 4), Some(ptr.cast::<u8>().wrapping_add(4)));
        ApuFree(ptr);
        assert_eq!(ApuMapVirtualAddress(ptr), 0);
        assert_eq!(ApuAlloc(&mut ptr, &mut apu, 0x100, 6, 1), E_INVALIDARG);
    }

    /// A block the title freed is not touched: the decoder's write to an
    /// output ring (or a notification word) freed meanwhile is skipped,
    /// rather than landing in host memory the allocator has handed on.
    #[test]
    fn a_freed_block_is_not_written() {
        let _serial = lock(&CONTEXT_TESTS);
        let (mut ptr, mut apu) = (std::ptr::null_mut(), 0);
        assert_eq!(ApuAlloc(&mut ptr, &mut apu, 0x100, 256, 1), S_OK);
        assert_eq!(with_heap_bytes(apu, 0x100, |b| b.len()), Some(0x100));
        assert_eq!(
            with_heap_bytes(apu + 0xfc, 8, |_| ()),
            None,
            "past the block"
        );
        ApuFree(ptr);
        assert_eq!(
            with_heap_bytes(apu, 4, |_| unreachable!("a freed block's bytes")),
            None
        );
    }

    /// While the decoder uses a block's bytes the heap stays locked, so the
    /// title's `ApuFree` (which takes the same lock) waits until it is done:
    /// the free cannot fall between the lookup and the write.
    #[test]
    fn a_block_cannot_be_freed_while_its_bytes_are_used() {
        let _serial = lock(&CONTEXT_TESTS);
        let (mut ptr, mut apu) = (std::ptr::null_mut(), 0);
        assert_eq!(ApuAlloc(&mut ptr, &mut apu, 0x100, 256, 1), S_OK);
        let held = with_heap_bytes(apu, BLOCK_BYTES, |out| {
            out.fill(0x7f);
            HEAP.try_write().is_err()
        });
        assert_eq!(held, Some(true));
        ApuFree(ptr);
    }

    /// The context arrays and the heap exist once per process: tests that
    /// allocate from them run one at a time (a concurrent allocation could
    /// take a freed range a test expects back).
    static CONTEXT_TESTS: Mutex<()> = Mutex::new(());

    #[test]
    fn heap_reuses_freed_addresses() {
        let _serial = lock(&CONTEXT_TESTS);
        let (mut a, mut b, mut c) = (
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        let (mut apu_a, mut apu_b, mut apu_c) = (0, 0, 0);
        assert_eq!(ApuAlloc(&mut a, &mut apu_a, 0x1000, 0x1000, 1), S_OK);
        assert_eq!(ApuAlloc(&mut b, &mut apu_b, 0x1000, 0x1000, 1), S_OK);
        ApuFree(a);
        assert_eq!(ApuAlloc(&mut c, &mut apu_c, 0x800, 0x800, 1), S_OK);
        // The freed range is free again, whichever part `c` took.
        assert!(
            heap()
                .free
                .iter()
                .any(|(&s, &e)| s <= apu_a + 0x800 && apu_a + 0x1000 <= e)
                || apu_c == apu_a
        );
        assert_eq!(
            ApuMapApuAddress(apu_b + 8),
            b.cast::<u8>().wrapping_add(8).cast()
        );
        assert!(ApuMapApuAddress(0).is_null());
        assert_eq!(
            ApuCreateHeap(64 << 20, 0),
            0x8ACA_0001_u32 as i32,
            "too late"
        );
        ApuFree(b);
        ApuFree(c);
    }

    /// Decodes the voice's next frame, whether its ring has room or not.
    fn decode(context: Context, voice: &mut Voice, how: How) -> bool {
        let Input::Frame(taken) = take_frame(context, voice, how) else {
            return false;
        };
        let pcm = voice.decode(context, &taken);
        put_frame(context, voice, how, &taken, pcm);
        true
    }

    /// Two packets of three silent mono frames each: a fixed one-subframe
    /// layout, no transmitted coefficients.
    fn silent_stream() -> Vec<u8> {
        let mut data = vec![0xffu8; 2 * xma::PACKET_BYTES];
        let mut put = |at: usize, value: u32, width: usize| {
            for i in 0..width {
                let (p, bit) = (at + i, (value >> (width - 1 - i)) & 1);
                data[p / 8] = (data[p / 8] & !(0x80 >> (p % 8))) | ((bit as u8) << (7 - p % 8));
            }
        };
        for packet in 0..2 {
            let base = packet * xma::PACKET_BYTES * 8;
            put(base, 3 << 26, 32);
            for frame in 0..3 {
                let at = base + 32 + frame * 31;
                put(at, 31, 15); // length
                put(at + 15, 0b10, 2); // fixed layout, one 512-sample subframe
                put(at + 17, 0, 8 + 1 + 3 + 2); // gain, no trim, empty subframe
            }
        }
        data
    }

    #[test]
    fn pcm_blocks_read_both_runs_and_pad_only_the_short_block() {
        let mut pcm = VecDeque::with_capacity(SAMPLES_PER_BLOCK + 4);
        let capacity = pcm.capacity();
        pcm.extend((0..capacity).map(|i| i as i16));
        drop(pcm.drain(..capacity - 2));
        let added: Vec<_> = (0..SAMPLES_PER_BLOCK)
            .map(|i| if i == 11 { i16::MIN } else { -(i as i16) })
            .collect();
        pcm.extend(&added);
        assert_eq!(
            (pcm.as_slices().0.len(), pcm.as_slices().1.len()),
            (2, SAMPLES_PER_BLOCK)
        );

        let mut expected = vec![capacity as i16 - 2, capacity as i16 - 1];
        expected.extend(added);
        let mut peak = 0;
        let mut bytes = [0x55; BLOCK_BYTES];
        write_pcm_block(&mut pcm, &mut peak, &mut bytes);
        let to_samples = |block: &[u8]| {
            block
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&word| i16::from_le_bytes(word))
                .collect::<Vec<_>>()
        };
        assert_eq!(to_samples(&bytes), expected[..SAMPLES_PER_BLOCK]);
        assert_eq!(peak, i16::MAX);
        assert_eq!(pcm.len(), 2);

        write_pcm_block(&mut pcm, &mut peak, &mut bytes);
        let mut tail = vec![0; SAMPLES_PER_BLOCK];
        tail[..2].copy_from_slice(&expected[SAMPLES_PER_BLOCK..]);
        assert_eq!(to_samples(&bytes), tail);
        assert_eq!(peak, i16::MAX);
        assert!(pcm.is_empty());
    }

    #[test]
    #[ignore = "times complete XMA passes through synthetic APU rings"]
    fn benchmark_xma_pump() {
        const VOICES: u32 = 16;
        const PASSES: usize = 600;
        const RING: usize = 4 * BLOCK_BYTES;
        let (mut input, mut input_apu) = (std::ptr::null_mut(), 0);
        let (mut output, mut output_apu) = (std::ptr::null_mut(), 0);
        let stream = silent_stream();
        assert_eq!(
            ApuAlloc(&mut input, &mut input_apu, stream.len() as u32, 0x800, 1),
            S_OK
        );
        assert_eq!(
            ApuAlloc(&mut output, &mut output_apu, VOICES * RING as u32, 0x100, 2),
            S_OK
        );
        // SAFETY: the owned APU allocation has exactly this size.
        unsafe { std::ptr::copy_nonoverlapping(stream.as_ptr(), input.cast(), stream.len()) };

        let mut contexts = [[0u32; 16]; VOICES as usize];
        let xma = Xma {
            array: contexts.as_mut_ptr() as usize,
            voices: (0..VOICES).map(|_| Mutex::new(None)).collect(),
            occupied: vec![AtomicU64::new(0)],
            kept: (0..VOICES).map(|_| Mutex::new(None)).collect(),
            parted: Mutex::default(),
        };
        for index in 0..VOICES {
            let context = xma.context(index).unwrap();
            context.set(0, 2 | 255 << 12 | 1 << 20 | 4 << 22);
            context.set(1, 1 << 31 | 3 << 27 | 3 << 12);
            context.set(2, 32);
            context.set(3, 32);
            context.set(4, 32);
            context.set(5, input_apu);
            context.set(7, output_apu + index * RING as u32);
            xma.enable(index);
        }

        let refilled = |rounds| {
            for _ in 0..rounds {
                for index in 0..VOICES {
                    xma.advance_read(index, 4);
                }
                assert!(xma.pump());
            }
        };
        refilled(100);
        for i in 1..=7 {
            let start = Instant::now();
            refilled(PASSES);
            let elapsed = start.elapsed();
            for index in 0..VOICES {
                let guard = lock(&xma.voices[index as usize]);
                let trace = &guard.as_ref().unwrap().trace;
                assert_eq!(trace.bad_frames, 0);
                assert_eq!(trace.frames as usize, 100 + i * PASSES);
                assert_eq!(trace.produced, (100 + i * PASSES) * 4 * SAMPLES_PER_BLOCK);
            }
            // SAFETY: the owned APU ring has this length and no decoder is
            // running against these isolated contexts outside the test.
            let rings =
                unsafe { std::slice::from_raw_parts(output.cast::<u8>(), RING * VOICES as usize) };
            assert!(rings.iter().all(|&byte| byte == 0));
            eprintln!(
                "xma-pump sample={i} frames={} wall_ns={}",
                VOICES as usize * PASSES,
                elapsed.as_nanos()
            );
        }
        drop(xma);
        ApuFree(input);
        ApuFree(output);
    }

    /// A read block past the end of the ring (6 on a ring of four) is block
    /// 2 of it: a stream that loops forever fills blocks 0 and 1 and the
    /// pass ends. It used to fill the ring for good, holding the voice.
    #[test]
    fn xma_read_blocks_past_the_ring_end_wrap() {
        let _serial = lock(&CONTEXT_TESTS);
        let mut request = ShapeContexts {
            counts: [0, 0, 0, 0, 4, 0],
            arrays: [std::ptr::null_mut(); 6],
            apu: [0; 6],
        };
        assert_eq!(AcpHalAllocateShapeContexts(&mut request), S_OK);
        let context = Context(request.arrays[4].cast::<u32>().wrapping_add(16));
        let (mut input, mut input_apu) = (std::ptr::null_mut(), 0);
        assert_eq!(ApuAlloc(&mut input, &mut input_apu, 0x1000, 0x800, 1), S_OK);
        let stream = silent_stream();
        // SAFETY: two packets were allocated.
        unsafe { std::ptr::copy_nonoverlapping(stream.as_ptr(), input.cast(), stream.len()) };
        let (mut output, mut output_apu) = (std::ptr::null_mut(), 0);
        assert_eq!(
            ApuAlloc(&mut output, &mut output_apu, 0x400, 0x100, 2),
            S_OK
        );
        // SAFETY: the ring was just allocated.
        unsafe { output.cast::<u8>().write_bytes(0x55, 0x400) };

        // As in `xma_contexts_decode_into_their_output_rings`, but looping
        // forever from the first frame to the last, and read block 6.
        context.set(0, 2 | 255 << 12 | 1 << 20 | 4 << 22);
        context.set(1, 1 << 31 | 3 << 27);
        context.set(2, 32);
        context.set(3, 32);
        context.set(4, (xma::PACKET_BYTES * 8 + 32 + 2 * 31) as u32);
        context.set(5, input_apu);
        context.set(7, output_apu);
        context.set(9, 6);

        let mut acp = std::ptr::null_mut();
        assert_eq!(AcpHalCreate(&mut acp), S_OK);
        // SAFETY: just created.
        let m = unsafe { (*acp).vtable };
        assert_eq!((m.connect)(acp, 0x1000, 0x1000), S_OK);
        let submit = |command: u32, words: &[u32]| {
            assert_eq!(
                (m.submit)(acp, command, 0xf1, u32::MAX, words.as_ptr().cast(), 0),
                S_OK
            );
        };
        submit(ENABLE_XMA, &[1]);
        // A pass on a thread of its own (the decoding thread runs them too),
        // so that one that never ends fails this test instead of hanging it.
        let (done, passed) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            xma().pump();
            let _ = done.send(());
        });
        let five = std::time::Duration::from_secs(5);
        let wait = || passed.recv_timeout(five).is_ok();
        let ended = wait();
        if !ended {
            // End it as a full ring would, to release the contexts below.
            context.set_field(1, 31, 1, 0);
            assert!(wait(), "the XMA pass did not end on a full ring either");
        }
        let (write, writable) = (context.field(0, 27, 5), context.field(1, 31, 1));
        // SAFETY: the ring.
        let ring = unsafe { std::slice::from_raw_parts(output.cast::<u8>(), 0x400) }.to_vec();

        submit(DISABLE_XMA, &[1]);
        (m.release)(acp);
        ApuFree(input);
        ApuFree(output);
        assert_eq!(AcpHalReleaseShapeContexts(), S_OK);
        assert!(ended, "the XMA pass never ended");
        // Blocks 0 and 1 written (silence), 2 and 3 left for the title.
        assert_eq!((write, writable), (2, 0));
        assert!(ring[..0x200].iter().all(|&b| b == 0));
        assert!(ring[0x200..].iter().all(|&b| b == 0x55));
    }

    /// A write block past the end of the ring (6 on a ring of four) is block
    /// 2 of it: blocks 2, 3 and 0 are filled, up to the read block (1). It
    /// used to write block 6 first, past the ring's end.
    #[test]
    fn xma_write_blocks_past_the_ring_end_wrap() {
        let _serial = lock(&CONTEXT_TESTS);
        let mut request = ShapeContexts {
            counts: [0, 0, 0, 0, 4, 0],
            arrays: [std::ptr::null_mut(); 6],
            apu: [0; 6],
        };
        assert_eq!(AcpHalAllocateShapeContexts(&mut request), S_OK);
        let context = Context(request.arrays[4].cast::<u32>().wrapping_add(16));
        let (mut input, mut input_apu) = (std::ptr::null_mut(), 0);
        assert_eq!(ApuAlloc(&mut input, &mut input_apu, 0x1000, 0x800, 1), S_OK);
        let stream = silent_stream();
        // SAFETY: two packets were allocated.
        unsafe { std::ptr::copy_nonoverlapping(stream.as_ptr(), input.cast(), stream.len()) };
        let (mut output, mut output_apu) = (std::ptr::null_mut(), 0);
        assert_eq!(
            ApuAlloc(&mut output, &mut output_apu, 0x800, 0x100, 2),
            S_OK
        );
        // SAFETY: the allocation was just made: the ring (four blocks) and a guard
        // area after it, which the pass must not touch.
        unsafe { output.cast::<u8>().write_bytes(0x55, 0x800) };

        // As in `xma_contexts_decode_into_their_output_rings`, but looping
        // forever from the first frame to the last; write block 6, read block 1.
        context.set(0, 2 | 255 << 12 | 1 << 20 | 4 << 22 | 6 << 27);
        context.set(1, 1 << 31 | 3 << 27);
        context.set(2, 32);
        context.set(3, 32);
        context.set(4, (xma::PACKET_BYTES * 8 + 32 + 2 * 31) as u32);
        context.set(5, input_apu);
        context.set(7, output_apu);
        context.set(9, 1);

        let mut acp = std::ptr::null_mut();
        assert_eq!(AcpHalCreate(&mut acp), S_OK);
        // SAFETY: just created.
        let m = unsafe { (*acp).vtable };
        assert_eq!((m.connect)(acp, 0x1000, 0x1000), S_OK);
        let submit = |command: u32, words: &[u32]| {
            assert_eq!(
                (m.submit)(acp, command, 0xf1, u32::MAX, words.as_ptr().cast(), 0),
                S_OK
            );
        };
        submit(ENABLE_XMA, &[1]);
        // A pass on a thread of its own (the decoding thread runs them too),
        // so that one that never ends fails this test instead of hanging it.
        let (done, passed) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            xma().pump();
            let _ = done.send(());
        });
        let five = std::time::Duration::from_secs(5);
        let wait = || passed.recv_timeout(five).is_ok();
        let ended = wait();
        if !ended {
            // End it as a full ring would, to release the contexts below.
            context.set_field(1, 31, 1, 0);
            assert!(wait(), "the XMA pass did not end on a full ring either");
        }
        let (write, writable) = (context.field(0, 27, 5), context.field(1, 31, 1));
        // SAFETY: the ring.
        let ring = unsafe { std::slice::from_raw_parts(output.cast::<u8>(), 0x800) }.to_vec();

        submit(DISABLE_XMA, &[1]);
        (m.release)(acp);
        ApuFree(input);
        ApuFree(output);
        assert_eq!(AcpHalReleaseShapeContexts(), S_OK);
        assert!(ended, "the XMA pass never ended");
        // Blocks 2, 3 and 0 written (silence), 1 left for the title, and
        // nothing past the ring.
        assert_eq!((write, writable), (1, 0));
        assert!(ring[0x400..].iter().all(|&b| b == 0x55), "written past the ring");
        let block = |n: usize| &ring[n * 0x100..(n + 1) * 0x100];
        assert!([0, 2, 3].iter().all(|&n| block(n).iter().all(|&b| b == 0)));
        assert!(block(1).iter().all(|&b| b == 0x55));
    }

    #[test]
    fn xma_contexts_decode_into_their_output_rings() {
        let _serial = lock(&CONTEXT_TESTS);
        let mut request = ShapeContexts {
            counts: [0, 0, 0, 0, 4, 0],
            arrays: [std::ptr::null_mut(); 6],
            apu: [0; 6],
        };
        assert_eq!(AcpHalAllocateShapeContexts(&mut request), S_OK);
        let context = Context(request.arrays[4].cast::<u32>().wrapping_add(16));

        let (mut input, mut input_apu) = (std::ptr::null_mut(), 0);
        assert_eq!(ApuAlloc(&mut input, &mut input_apu, 0x1000, 0x800, 1), S_OK);
        let stream = silent_stream();
        // SAFETY: two packets were allocated.
        unsafe { std::ptr::copy_nonoverlapping(stream.as_ptr(), input.cast(), stream.len()) };
        let (mut output, mut output_apu) = (std::ptr::null_mut(), 0);
        assert_eq!(
            ApuAlloc(&mut output, &mut output_apu, 0x400, 0x100, 2),
            S_OK
        );
        // SAFETY: the ring was just allocated.
        unsafe { output.cast::<u8>().write_bytes(0x55, 0x400) };

        // As the title sets one up: two packets, input 0 valid, a ring of
        // four blocks, writable, 48 kHz mono, reading from the first frame.
        context.set(0, 2 | 1 << 20 | 4 << 22);
        context.set(1, 1 << 31 | 3 << 27);
        context.set(2, 32);
        context.set(5, input_apu);
        context.set(7, output_apu);

        let mut acp = std::ptr::null_mut();
        assert_eq!(AcpHalCreate(&mut acp), S_OK);
        // SAFETY: just created.
        let m = unsafe { (*acp).vtable };
        assert_eq!((m.connect)(acp, 0x1000, 0x1000), S_OK);
        let submit = |command: u32, words: &[u32]| {
            assert_eq!(
                (m.submit)(acp, command, 0xf1, u32::MAX, words.as_ptr().cast(), 0),
                S_OK
            );
        };
        submit(ENABLE_XMA, &[1]);
        xma().pump();
        // Full: all four blocks written (silence), the write block wrapped
        // onto the read block, and the ring no longer writable.
        assert_eq!(context.field(0, 27, 5), 0);
        assert_eq!(context.field(1, 31, 1), 0);
        // SAFETY: the ring.
        let ring = unsafe { std::slice::from_raw_parts(output.cast::<u8>(), 0x400) };
        assert!(ring.iter().all(|&b| b == 0));

        // Read four blocks at a time until the input has run out and the
        // ring keeps room (the decoding thread may fill it too).
        for _ in 0..20 {
            submit(ADVANCE_XMA_READ, &[1, 4]);
            xma().pump();
            if context.field(2, 31, 1) == 1 && context.field(1, 31, 1) == 1 {
                break;
            }
        }
        // Six frames and the flushed tail: 3,328 samples, 26 blocks (`keep`
        // has the tail wait for more input).
        let blocks = if how().keep { 24 } else { 26 };
        let produced = |x: &Xma| lock(&x.voices[1]).as_ref().map(|v| v.trace.produced);
        assert_eq!(produced(&xma()), Some(blocks * SAMPLES_PER_BLOCK));
        assert_eq!(context.field(0, 20, 2), 0, "input used up");
        assert_eq!(context.field(2, 26, 5), INPUT_INVALID);

        // A count near `u32::MAX` wraps the read block like any other
        // (3 + 0xffff_ffff blocks on a ring of four is block 2); the sum
        // used to overflow.
        context.set_field(9, 0, 5, 3);
        submit(ADVANCE_XMA_READ, &[1, u32::MAX]);
        assert_eq!(context.field(9, 0, 5), 2);

        submit(DISABLE_XMA, &[1]);
        assert_eq!(produced(&xma()), None);
        (m.release)(acp);
        ApuFree(input);
        ApuFree(output);
        assert_eq!(AcpHalReleaseShapeContexts(), S_OK);
    }

    /// A slot holds a pointer, not the voice (and its decoder of several KB):
    /// a title asks for 512 contexts, enabled or not.
    #[test]
    fn xma_slots_do_not_hold_voices_inline() {
        fn slot_size<T>(_: &[T]) -> usize {
            size_of::<T>()
        }
        assert!(size_of::<Voice>() + size_of::<xma::Decoder>() > 1024);
        assert!(slot_size(&Xma::EMPTY.voices) <= 32);
    }

    /// A pass visits the enabled voices and only those, in ascending order
    /// of context, from whichever word of the bitmap their bits are in; it
    /// reports whether there was one.
    #[test]
    fn xma_passes_visit_the_enabled_voices_in_order() {
        let _serial = lock(&CONTEXT_TESTS);
        let mut request = ShapeContexts {
            counts: [0, 0, 0, 0, 200, 0],
            arrays: [std::ptr::null_mut(); 6],
            apu: [0; 6],
        };
        assert_eq!(AcpHalAllocateShapeContexts(&mut request), S_OK);
        let enabled = || xma().enabled().collect::<Vec<_>>();
        assert!(enabled().is_empty());
        assert!(!xma().pump(), "nothing is enabled");

        let mut words = [0u32; 7];
        for index in [130, 3, 64, 199] {
            words[index / 32] |= 1 << (index % 32);
        }
        assert!(xma_command(ENABLE_XMAS, |i| words.get(i).copied()));
        assert_eq!(enabled(), [3, 64, 130, 199]);
        xma().enable(63);
        xma().enable(0);
        xma().enable(3);
        // Past the last context: nothing to enable (or to mark).
        xma().enable(200);
        xma().enable(u32::MAX);
        assert_eq!(enabled(), [0, 3, 63, 64, 130, 199]);
        assert!(xma().pump());

        xma().disable(5);
        xma().disable(63);
        xma().disable(130);
        assert_eq!(enabled(), [0, 3, 64, 199]);
        for index in [0, 3, 64, 199] {
            xma().disable(index);
        }
        assert!(enabled().is_empty());
        assert!(!xma().pump(), "nothing is enabled again");
        assert_eq!(AcpHalReleaseShapeContexts(), S_OK);
    }

    /// With no voice enabled the decoding thread sleeps with no timeout to
    /// wake it, so a voice enabled later (right after the last one, or while
    /// the thread is about to park, or long after) must wake it: this
    /// enables one at different moments after the last, and has only the
    /// thread decode it. A wake-up missed once leaves a ring empty for good.
    #[test]
    fn xma_voices_enabled_after_idle_are_decoded() {
        let _serial = lock(&CONTEXT_TESTS);
        let mut request = ShapeContexts {
            counts: [0, 0, 0, 0, 4, 0],
            arrays: [std::ptr::null_mut(); 6],
            apu: [0; 6],
        };
        assert_eq!(AcpHalAllocateShapeContexts(&mut request), S_OK);
        let context = Context(request.arrays[4].cast::<u32>().wrapping_add(16));
        let (mut input, mut input_apu) = (std::ptr::null_mut(), 0);
        assert_eq!(ApuAlloc(&mut input, &mut input_apu, 0x1000, 0x800, 1), S_OK);
        let stream = silent_stream();
        // SAFETY: two packets were allocated.
        unsafe { std::ptr::copy_nonoverlapping(stream.as_ptr(), input.cast(), stream.len()) };
        let (mut output, mut output_apu) = (std::ptr::null_mut(), 0);
        assert_eq!(
            ApuAlloc(&mut output, &mut output_apu, 0x400, 0x100, 2),
            S_OK
        );

        // Microseconds of idling after a voice, around the thread's 2 ms poll.
        let idle = [0, 100, 500, 1000, 1500, 1900, 2000, 2100, 2500, 3000, 5000];
        let mut filled = 0;
        for round in 0..220 {
            // SAFETY: the ring, which no voice is writing to.
            unsafe { output.cast::<u8>().write_bytes(0x55, 0x400) };
            // As in `xma_contexts_decode_into_their_output_rings`.
            context.set(0, 2 | 1 << 20 | 4 << 22);
            context.set(1, 1 << 31 | 3 << 27);
            context.set(2, 32);
            context.set(5, input_apu);
            context.set(7, output_apu);
            context.set(9, 0);
            xma().enable(1);
            // The thread fills the ring; this one only looks.
            let start = Instant::now();
            while context.field(1, 31, 1) == 1 && start.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_micros(20));
            }
            xma().disable(1);
            // SAFETY: the ring, again.
            let ring = unsafe { std::slice::from_raw_parts(output.cast::<u8>(), 0x400) };
            if context.field(1, 31, 1) == 1 || !ring.iter().all(|&b| b == 0) {
                break;
            }
            filled += 1;
            std::thread::sleep(Duration::from_micros(idle[round % idle.len()]));
        }

        ApuFree(input);
        ApuFree(output);
        assert_eq!(AcpHalReleaseShapeContexts(), S_OK);
        assert_eq!(filled, 220, "a voice enabled after idling was not decoded");
    }

    /// A loop over the first two frames, which ends after the second
    /// frame's second subframe and starts two subframes into the first.
    /// Each end of the loop is cut in its own frame.
    #[test]
    fn a_loop_skips_subframes_of_its_first_frame() {
        let _serial = lock(&CONTEXT_TESTS);
        let (mut input, mut input_apu) = (std::ptr::null_mut(), 0);
        assert_eq!(ApuAlloc(&mut input, &mut input_apu, 0x1000, 0x800, 1), S_OK);
        let stream = silent_stream();
        // SAFETY: two packets were allocated.
        unsafe { std::ptr::copy_nonoverlapping(stream.as_ptr(), input.cast(), stream.len()) };

        // Frames start at bits 32, 63 and 94 of each packet.
        let (first, second, third) = (32, 63, 94);
        let (end_subframe, skip_subframes) = (1, 2);
        let mut words = [0u32; 16];
        let context = Context(words.as_mut_ptr());
        // Two packets, one loop, input 0 valid; 48 kHz mono.
        context.set(0, 2 | 1 << 12 | 1 << 20 | 4 << 22);
        context.set(
            1,
            1 << 31 | 3 << 27 | end_subframe << 12 | skip_subframes << 17,
        );
        context.set(2, first);
        context.set(3, first);
        context.set(4, second);
        context.set(5, input_apu);
        let mut voice = Voice::new(context, 0);
        let mut step = |expect_next: u32| {
            let before = voice.pcm.len();
            assert!(decode(context, &mut voice, How::default()));
            assert_eq!(context.field(2, 0, 26), expect_next);
            voice.pcm.len() - before
        };
        let subframe = xma::SUBFRAME_SAMPLES;
        // Before the loop: the first frame whole.
        assert_eq!(step(second), 4 * subframe);
        // The loop's last frame: its first two subframes, then back.
        assert_eq!(step(first), 2 * subframe, "the loop's last frame");
        assert_eq!(context.field(0, 12, 8), 0, "one loop, taken");
        // The loop's first frame again: without its first two subframes.
        assert_eq!(step(second), 2 * subframe, "the loop's first frame");
        // No loops left: both frames whole, and on to the third.
        assert_eq!(step(third), 4 * subframe);
        ApuFree(input);
    }

    /// A voice in the memory of one that stopped in the middle of its sound
    /// (`WINMAC_XMA_REUSE`) decodes what a new one does.
    #[test]
    fn a_voice_in_used_memory_is_a_new_one() {
        let _serial = lock(&CONTEXT_TESTS);
        let (mut input, mut input_apu) = (std::ptr::null_mut(), 0);
        assert_eq!(ApuAlloc(&mut input, &mut input_apu, 0x4000, 0x800, 1), S_OK);
        let sound = |seed: u32, channels: u32| {
            let stream = noise_stream(seed, 6, 5000);
            // SAFETY: room for the stream was allocated.
            unsafe { std::ptr::copy_nonoverlapping(stream.as_ptr(), input.cast(), stream.len()) };
            let mut words = [0u32; 16];
            words[0] = (stream.len() / xma::PACKET_BYTES) as u32 | 1 << 20 | 4 << 22;
            words[1] = 1 << 31 | 3 << 27 | (channels - 1) << 29;
            words[5] = input_apu;
            words
        };
        let play = |context: Context, voice: &mut Voice, frames: usize| {
            (0..frames).filter(|_| decode(context, voice, How::default())).count()
        };
        for (first, second) in [(1, 2), (2, 1), (2, 2)] {
            // Not every noise is a sound.
            let (seed, frames, fresh) = (1..50)
                .find_map(|seed| {
                    let mut words = sound(seed, second);
                    let context = Context(words.as_mut_ptr());
                    let mut fresh = Voice::new(context, 256);
                    let frames = play(context, &mut fresh, 99);
                    fresh.pcm.iter().any(|&s| s != 0).then_some((seed, frames, fresh))
                })
                .unwrap();
            assert_eq!(frames, 6);

            let mut words = sound(seed + 1, first);
            let context = Context(words.as_mut_ptr());
            let mut used = Box::new(Voice::new(context, 0));
            assert_eq!(play(context, &mut used, 2), 2);
            used.idle.push(new_decoder(context, None));
            (used.ended, used.barren, used.used) = (true, 3, Some(1));
            used.cut = Some((vec![1], 2));
            let id = used.id;

            let mut words = sound(seed, second);
            let context = Context(words.as_mut_ptr());
            let mut again = used.over(context, 256);
            assert_eq!(again.idle.len(), 2, "both decoders are there to use again");
            assert!(again.id != id && again.decoder.is_none() && again.pcm.is_empty());
            assert!(!again.ended && again.barren == 0 && again.used.is_none() && again.cut.is_none());
            assert_eq!(play(context, &mut again, 99), frames);
            assert_eq!(again.pcm, fresh.pcm);
        }
        ApuFree(input);
    }

    thread_local! {
        /// The switch, for what a test does on its own thread.
        pub(super) static REUSE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    }

    /// Voices come and go several hundred times a second, and all threads of
    /// the title share the heap's locks: with `WINMAC_XMA_REUSE` no voice takes
    /// a large block from there, and all of them sound the same.
    #[test]
    fn voices_that_come_and_go_leave_the_heap_alone() {
        const VOICES: u32 = 8;
        const RING: u32 = 31;
        let _serial = lock(&CONTEXT_TESTS);
        let (mut input, mut input_apu) = (std::ptr::null_mut(), 0);
        let (mut output, mut output_apu) = (std::ptr::null_mut(), 0);
        let streams: Vec<_> = (1..=VOICES).map(|seed| noise_stream(seed, 6, 5000)).collect();
        let packets = streams[0].len() / xma::PACKET_BYTES;
        let size = (packets * xma::PACKET_BYTES) as u32;
        assert_eq!(ApuAlloc(&mut input, &mut input_apu, VOICES * size, 0x800, 1), S_OK);
        assert_eq!(ApuAlloc(&mut output, &mut output_apu, VOICES * RING * BLOCK_BYTES as u32, 0x100, 1), S_OK);
        for (i, stream) in streams.iter().enumerate() {
            // SAFETY: room for all of them was allocated.
            unsafe { std::ptr::copy_nonoverlapping(stream.as_ptr(), input.cast::<u8>().add(i * size as usize), stream.len()) };
        }
        let mut contexts = [[0u32; 16]; VOICES as usize];
        let xma = Xma {
            array: contexts.as_mut_ptr() as usize,
            voices: (0..VOICES).map(|_| Mutex::new(None)).collect(),
            occupied: vec![AtomicU64::new(0)],
            kept: (0..VOICES).map(|_| Mutex::new(None)).collect(),
            parted: Mutex::default(),
        };
        // SAFETY: the ring of all voices, which nothing writes but `pump` below.
        let rings = || unsafe { std::slice::from_raw_parts(output.cast::<u8>(), (VOICES * RING) as usize * BLOCK_BYTES) };
        let round = |mono: bool| {
            for index in 0..VOICES {
                let context = xma.context(index).unwrap();
                (0..16).for_each(|word| context.set(word, 0));
                context.set(0, packets as u32 | 1 << 20 | RING << 22);
                context.set(1, 1 << 31 | 3 << 27 | u32::from(!mono) << 29);
                context.set(2, 32);
                context.set(5, input_apu + index * size);
                context.set(7, output_apu + index * RING * BLOCK_BYTES as u32);
                xma.enable(index);
            }
            assert!(xma.pump());
            (0..VOICES).for_each(|index| xma.disable(index));
        };
        let play = |reused: bool| {
            REUSE.set(Some(reused));
            (0..6).for_each(|i| round(i % 2 == 0));
            let taken = crate::test_heap::taken(|| (0..10).for_each(|i| round(i % 2 == 0)));
            let heard = [true, false].map(|mono| (round(mono), rings().to_vec()).1);
            REUSE.set(None);
            (taken, heard)
        };
        let ((_, before), sound) = play(false);
        let ((all, large), same) = play(true);
        println!("{} voices: {before} large blocks before, now {large} and {} small ones", 10 * VOICES, all - large);
        assert!(sound == same && sound.iter().all(|s| s.iter().any(|&b| b != 0)));
        assert!(before >= 2 * 10 * u64::from(VOICES), "{before}");
        // With `WINMAC_XMA_FAST=check` each decoder makes its twin anew, and what
        // `WINMAC_KERNE_CHECK=1` compares with needs room of its own.
        let compared = xma::checked().0 > 0 || std::env::var_os("WINMAC_KERNE_CHECK").is_some_and(|v| v == "1");
        assert!(large == 0 || compared, "{large}");
        ApuFree(input);
        ApuFree(output);
    }

    #[test]
    fn full_message_queues_count_drops() {
        let mut acp = std::ptr::null_mut();
        assert_eq!(AcpHalCreate(&mut acp), S_OK);
        // SAFETY: just created.
        let m = unsafe { (*acp).vtable };
        assert_eq!((m.connect)(acp, 16, 2), S_OK);
        let mask = COMMAND_COMPLETED;
        assert_eq!(
            (m.submit)(
                acp,
                REGISTER_MESSAGES,
                0,
                u32::MAX,
                (&raw const mask).cast(),
                0
            ),
            S_OK
        );
        for id in 1..=4 {
            assert_eq!((m.submit)(acp, 12, id, u32::MAX, std::ptr::null(), 0), S_OK);
        }
        assert_eq!((m.message_count)(acp), 2);
        let mut message = Message {
            kind: 0,
            dropped: 0,
            usec: 0,
            data: [0; 16],
        };
        assert!((m.pop_message)(acp, &mut message) && (m.pop_message)(acp, &mut message));
        assert_eq!((m.submit)(acp, 12, 5, u32::MAX, std::ptr::null(), 0), S_OK);
        assert!((m.pop_message)(acp, &mut message));
        let dropped = message.dropped;
        assert_eq!(dropped, 2);
        (m.release)(acp);
    }

    #[test]
    fn startup_as_fmod_does_it() {
        let _serial = lock(&CONTEXT_TESTS);
        // Context arrays: rate conversion, DMA and XMA.
        let mut request = ShapeContexts {
            counts: [0x200, 0, 0, 0x400, 0x200, 0],
            arrays: [std::ptr::null_mut(); 6],
            apu: [0; 6],
        };
        assert_eq!(size_of::<ShapeContexts>(), 0x60);
        assert_eq!(AcpHalAllocateShapeContexts(&mut request), S_OK);
        let arrays = request.arrays;
        assert!(!arrays[0].is_null() && !arrays[3].is_null() && !arrays[4].is_null());
        assert!(arrays[1].is_null());
        // SAFETY: 0x200 rate-conversion contexts of 32 bytes were allocated.
        unsafe { arrays[0].cast::<u8>().write_bytes(0, 0x200 << 5) };

        // Connect, register every message but frame starts, then wait for
        // the registration to be acknowledged.
        let mut acp = std::ptr::null_mut();
        assert_eq!(AcpHalCreate(&mut acp), S_OK);
        // SAFETY: just created.
        let m = unsafe { (*acp).vtable };
        assert_eq!((m.connect)(acp, 0x804, 0x804), S_OK);
        let mask = 0xfe_u32;
        let data = (&raw const mask).cast();
        assert_eq!(
            (m.submit)(acp, REGISTER_MESSAGES, 1, u32::MAX, data, 0),
            S_OK
        );
        let mut message = Message {
            kind: 0,
            dropped: 0,
            usec: 0,
            data: [0; 16],
        };
        assert!((m.pop_message)(acp, &mut message));
        let (kind, dropped) = (message.kind, message.dropped);
        assert_eq!((kind, dropped), (COMMAND_COMPLETED, 0));
        assert_eq!(
            u64::from_le_bytes(message.data[4..12].try_into().unwrap()),
            1
        );
        assert!(!(m.pop_message)(acp, &mut message));
        assert_eq!((m.disconnect)(acp), S_OK);
        assert_eq!((m.message_count)(acp), 1, "disconnected");
        (m.release)(acp);
        assert_eq!(AcpHalReleaseShapeContexts(), S_OK);
    }

    /// `frames` frames of `bits` bits, noise after their length fields, one
    /// behind the other over as many packets as they take; each header names
    /// the first frame that begins in its packet.
    pub(in super::super) fn noise_stream(seed: u32, frames: usize, bits: usize) -> Vec<u8> {
        const PAYLOAD: usize = xma::PACKET_BYTES * 8 - 32;
        let packets = (frames * bits).div_ceil(PAYLOAD);
        let mut data = vec![0u8; packets * xma::PACKET_BYTES];
        let mut put = |at: usize, set: bool| {
            let mask = 0x80 >> (at % 8);
            data[at / 8] = if set { data[at / 8] | mask } else { data[at / 8] & !mask };
        };
        let mut state = seed.wrapping_mul(0x9e37_79b9) | 1;
        for q in 0..packets * PAYLOAD {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let set = match (q / bits, q % bits) {
                // Padding is ones.
                (frame, _) if frame >= frames => true,
                (_, at) if at < 15 => (bits >> (14 - at)) & 1 == 1,
                _ => state & 3 == 0,
            };
            put(q / PAYLOAD * (PAYLOAD + 32) + 32 + q % PAYLOAD, set);
        }
        for packet in 0..packets {
            let from = packet * PAYLOAD;
            let first = from.div_ceil(bits);
            let begin = (from + PAYLOAD).div_ceil(bits).min(frames).saturating_sub(first);
            let at = if begin > 0 { first * bits - from } else { 0x7fff };
            let header = (begin as u32) << 26 | (at as u32) << 11;
            for i in 0..32 {
                put(packet * (PAYLOAD + 32) + i, (header >> (31 - i)) & 1 == 1);
            }
        }
        data
    }

    /// All of a mono stream's samples, and the tail after the last frame.
    fn decoded(stream: &[u8]) -> Vec<i16> {
        let mut decoder = xma::Decoder::new(1, 48_000);
        let (mut pcm, mut at) = (Vec::new(), Some(32));
        while let Some(frame) = at.and_then(|at| xma::read_frame(stream, at)) {
            let _ = decoder.decode(&frame.data, frame.bits, &mut pcm);
            at = frame.next;
        }
        decoder.flush(&mut pcm);
        pcm
    }

    /// A stream of two packets and six frames, the fourth of which lies in
    /// both, that is not silent there.
    fn stream_with_a_seam() -> Vec<u8> {
        (1..500)
            .map(|seed| noise_stream(seed, 6, 5000))
            .find(|s| {
                let pcm = decoded(s);
                let fourth = &pcm[3 * xma::FRAME_SAMPLES..4 * xma::FRAME_SAMPLES];
                fourth.iter().filter(|&&v| v != 0).count() > 400 && pcm[..xma::FRAME_SAMPLES].iter().any(|&v| v != 0)
            })
            .expect("a stream that sounds")
    }

    struct Played {
        pcm: Vec<i16>,
        frames: u32,
        /// Rounds the title read something in, and those after which its own
        /// command filled the ring again.
        rounds: u32,
        at_once: u32,
    }

    /// How a title plays a voice.
    #[derive(Clone, Copy)]
    struct Title {
        /// Subframes the start drops, and blocks in the ring.
        skip: u32,
        ring: u32,
        /// The voice is on until the title has read what there is, and on
        /// again for the next stretch.
        stretches: bool,
        /// The decoder has its own thread, as it does for a title.
        at_once: bool,
    }

    const TITLE: Title = Title { skip: 0, ring: 4, stretches: false, at_once: false };

    /// What a title hears that takes all blocks there are after each pass of
    /// the decoder, of a voice with these inputs, to which it gives the ones
    /// in `later` as they run out. `apart`: the voice's lock is given back
    /// while it decodes.
    fn play(inputs: [&[u8]; 2], later: &[&[u8]], title: Title, how: How, apart: bool) -> Played {
        let mut words = [0u32; 16];
        let context = Context(words.as_mut_ptr());
        let mut blocks = Vec::new();
        let mut alloc = |size: usize, align: u32| {
            let (mut ptr, mut apu) = (std::ptr::null_mut(), 0);
            assert_eq!(ApuAlloc(&mut ptr, &mut apu, size as u32, align, 1), S_OK);
            blocks.push(ptr);
            (ptr.cast::<u8>(), apu)
        };
        let mut memory = [std::ptr::null_mut(); 2];
        for (i, memory) in memory.iter_mut().enumerate() {
            let (ptr, apu) = alloc(4 * xma::PACKET_BYTES, 0x800);
            *memory = ptr;
            context.set(5 + i, apu);
        }
        let give = |i: usize, input: &[u8]| {
            assert!(input.len() <= 4 * xma::PACKET_BYTES);
            // SAFETY: just allocated with room for it, and not being read: it
            // is not valid.
            unsafe { std::ptr::copy_nonoverlapping(input.as_ptr(), memory[i], input.len()) };
            context.set_field(i, 0, 12, (input.len() / xma::PACKET_BYTES) as u32);
            context.set_field(0, 20 + i as u32, 1, 1);
        };
        for (i, input) in inputs.iter().enumerate().filter(|(_, input)| !input.is_empty()) {
            give(i, input);
        }
        let mut later = later.iter();
        let (ring, ring_apu) = alloc(title.ring as usize * BLOCK_BYTES, 0x100);
        context.set(7, ring_apu);
        context.set_field(0, 22, 5, title.ring);
        context.set_field(1, 24, 3, title.skip);
        context.set_field(1, 27, 2, 3);
        context.set_field(1, 31, 1, 1);
        let xma = Xma {
            array: context.0 as usize,
            voices: vec![Mutex::new(None)],
            occupied: vec![AtomicU64::new(0)],
            kept: vec![Mutex::new(None)],
            parted: Mutex::default(),
        };
        xma.switch_on(0, how);
        let mut played = Played { pcm: Vec::new(), frames: 0, rounds: 0, at_once: 0 };
        let pass = || {
            if apart {
                xma.pump_in_turn(how);
            } else if let Some(voice) = lock(&xma.voices[0]).as_mut() {
                pump(xma.context(0).unwrap(), voice, how);
            }
        };
        /// Ends the decoder's thread, also when an assertion fails.
        struct Stop<'a>(&'a AtomicBool);
        impl Drop for Stop<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Relaxed);
            }
        }
        let (stop, start) = (AtomicBool::new(false), Instant::now());
        std::thread::scope(|scope| {
            let _stop = Stop(&stop);
            if title.at_once {
                scope.spawn(|| {
                    while !stop.load(Ordering::Relaxed) {
                        pass();
                        std::thread::yield_now();
                    }
                });
            }
            loop {
                assert!(start.elapsed().as_secs() < 20, "the voice never ended");
                if !title.at_once {
                    pass();
                }
                // Before the count: what is written until then is in it.
                let ended = lock(&xma.voices[0]).as_ref().is_some_and(|v| v.ended && v.pcm.is_empty());
                let (ready, read) = (ready_blocks(context, title.ring), context.field(9, 0, 5));
                for n in 0..ready {
                    let at = ((read + n) % title.ring) as usize * BLOCK_BYTES;
                    // SAFETY: a block of the ring, which only this thread uses
                    // until it moves the read block on.
                    let block = unsafe { std::slice::from_raw_parts(ring.add(at), BLOCK_BYTES) };
                    played.pcm.extend(block.as_chunks::<2>().0.iter().map(|&s| i16::from_le_bytes(s)));
                }
                if ready == 0 && !ended {
                    assert!(title.at_once, "nothing to read, though there is input");
                    std::thread::yield_now();
                    continue;
                }
                {
                    let mut slot = lock(&xma.voices[0]);
                    let voice = slot.as_mut().unwrap();
                    context.set_field(9, 0, 5, (read + ready) % title.ring);
                    context.set_field(1, 31, 1, 1);
                    if ready > 0 {
                        if how.ahead {
                            give_ready(context, voice);
                        }
                        played.rounds += 1;
                        played.at_once += u32::from(ready_blocks(context, title.ring) > 0);
                    }
                    played.frames += std::mem::take(&mut voice.trace.frames);
                }
                if ready == 0 {
                    let Some(more) = later.next() else {
                        break;
                    };
                    let _voice = lock(&xma.voices[0]);
                    context.set_field(4, 31, 1, 0);
                    context.set_field(2, 0, 26, 0);
                    give(0, more);
                }
                if title.stretches {
                    xma.switch_off(0, how);
                    xma.switch_on(0, how);
                }
            }
        });
        for ptr in blocks {
            ApuFree(ptr);
        }
        played
    }

    const WAYS: [(bool, bool); 4] = [(false, false), (false, true), (true, false), (true, true)];

    /// Decoding ahead and giving the voice's lock back meanwhile change
    /// nothing the title hears; decoding ahead has the ring full again when
    /// the title's own command returns.
    #[test]
    fn a_voice_sounds_the_same_whichever_way_it_is_decoded() {
        let _serial = lock(&CONTEXT_TESTS);
        let stream = stream_with_a_seam();
        let want = decoded(&stream);
        for seams in [false, true] {
            for (ahead, apart) in WAYS {
                let how = How { ahead, seams, keep: false };
                let played = play([&stream, &[]], &[], TITLE, how, apart);
                assert_eq!(played.frames, 6);
                assert!(played.pcm == want, "ahead {ahead}, seams {seams}, apart {apart}");
                if ahead {
                    // All but the last frame's rounds, and the tail's.
                    assert!(played.at_once + 3 >= played.rounds, "{} of {}", played.at_once, played.rounds);
                } else {
                    assert_eq!(played.at_once, 0);
                }
            }
        }
    }

    /// A start that drops the whole first frame gives the title no silent
    /// block with `seams`; without, it gives one, as the first
    /// implementation did.
    #[test]
    fn a_skipped_frame_leaves_no_silence_with_seams() {
        let _serial = lock(&CONTEXT_TESTS);
        let stream = stream_with_a_seam();
        let want = &decoded(&stream)[5 * xma::SUBFRAME_SAMPLES..];
        let title = Title { skip: 5, ..TITLE };
        for (ahead, apart) in WAYS {
            let play = |seams| play([&stream, &[]], &[], title, How { ahead, seams, keep: false }, apart);
            assert!(play(true).pcm == want, "ahead {ahead}, apart {apart}");
            let old = play(false);
            assert!(old.pcm[..SAMPLES_PER_BLOCK].iter().all(|&v| v == 0));
            assert!(old.pcm[SAMPLES_PER_BLOCK..] == *want, "ahead {ahead}, apart {apart}");
        }
    }

    /// A frame that begins in one input and ends in the other is played with
    /// `seams`; without, it is lost and a silent block comes in its place, as
    /// in the first implementation.
    #[test]
    fn a_frame_in_both_inputs_is_played_with_seams() {
        let _serial = lock(&CONTEXT_TESTS);
        let stream = stream_with_a_seam();
        let (first, second) = stream.split_at(xma::PACKET_BYTES);
        let want = decoded(&stream);
        for (ahead, apart) in WAYS {
            let play = |seams| play([first, second], &[], TITLE, How { ahead, seams, keep: false }, apart);
            let new = play(true);
            assert_eq!(new.frames, 6);
            assert!(new.pcm == want, "ahead {ahead}, apart {apart}");
            let old = play(false);
            assert_eq!(old.frames, 5);
            assert_eq!(old.pcm.len(), want.len() - xma::FRAME_SAMPLES + SAMPLES_PER_BLOCK);
            let seam = 3 * xma::FRAME_SAMPLES;
            assert!(old.pcm[..seam] == want[..seam]);
            assert!(old.pcm[seam..seam + SAMPLES_PER_BLOCK].iter().all(|&v| v == 0));
        }
    }

    /// A voice switched off and on again between stretches of its stream
    /// sounds as one that stays on with `keep`, whether a ring is a whole
    /// frame or not and also when it starts with samples to drop; without,
    /// what lies across each stretch's start is wrong or missing.
    #[test]
    fn a_voice_played_in_stretches_goes_on_with_keep() {
        let _serial = lock(&CONTEXT_TESTS);
        let stream = stream_with_a_seam();
        let whole = decoded(&stream);
        // The tail after the last frame waits for a next one.
        let whole = &whole[..whole.len() - xma::FRAME_SAMPLES / 2];
        for (ring, skip) in [(4, 0), (3, 0), (7, 0), (2, 3), (3, 6)] {
            let want = &whole[skip as usize * xma::SUBFRAME_SAMPLES..];
            for stretches in [false, true] {
                let title = Title { skip, ring, stretches, at_once: false };
                for (ahead, apart) in WAYS {
                    let how = How { ahead, seams: true, keep: true };
                    let new = play([&stream, &[]], &[], title, how, apart);
                    assert!(new.pcm == want, "ring {ring}, skip {skip}, stretches {stretches}, ahead {ahead}, apart {apart}");
                    assert_eq!(new.frames, 6);
                }
            }
            let old = play([&stream, &[]], &[], Title { skip, ring, stretches: true, at_once: false }, How::default(), false);
            let same = old.pcm.iter().zip(want).filter(|(a, b)| a == b).count();
            assert!(same < want.len() * 3 / 4, "{same} of {}", want.len());
        }
    }

    /// Input given in pieces, each when the last has run out, sounds as one
    /// stream with `keep`: the voice may be switched off for it or stay on.
    /// Without, it is silent from the second piece on when it stays on.
    #[test]
    fn a_voice_fed_in_pieces_goes_on_with_keep() {
        let _serial = lock(&CONTEXT_TESTS);
        // Three frames in each packet, none across: one stream of three.
        let pieces: Vec<_> = (1..=3).map(|seed| noise_stream(seed * 7, 3, 5000)).collect();
        let whole = decoded(&pieces.concat());
        let want = &whole[..whole.len() - xma::FRAME_SAMPLES / 2];
        assert_eq!(want.len(), 9 * xma::FRAME_SAMPLES);
        let later = [&pieces[1][..], &pieces[2][..]];
        for stretches in [false, true] {
            for (ahead, apart) in WAYS {
                let how = How { ahead, seams: true, keep: true };
                let new = play([&pieces[0], &[]], &later, Title { stretches, ..TITLE }, how, apart);
                assert!(new.pcm == want, "stretches {stretches}, ahead {ahead}, apart {apart}");
            }
        }
        let old = play([&pieces[0], &[]], &later, TITLE, How::default(), false);
        assert_eq!(old.frames, 3);
        // A frame that starts in the first piece and ends in the second.
        let stream = stream_with_a_seam();
        let (first, second) = stream.split_at(xma::PACKET_BYTES);
        let want = &decoded(&stream)[..6 * xma::FRAME_SAMPLES];
        for stretches in [false, true] {
            for (ahead, apart) in WAYS {
                let how = How { ahead, seams: true, keep: true };
                let new = play([first, &[]], &[second], Title { stretches, ..TITLE }, how, apart);
                assert_eq!(new.frames, 6);
                assert!(new.pcm == want, "across: stretches {stretches}, ahead {ahead}, apart {apart}");
            }
        }
        // What does not end there is another sound: nothing of it is played.
        let other = play([first, &[]], &[&pieces[1]], TITLE, KEEP, false);
        assert_eq!(other.frames, 6);
    }

    /// With the decoder on a thread of its own, as a title has it: the voice
    /// may be switched off, fed and read from at any moment of a frame's.
    #[test]
    fn a_voice_decoded_meanwhile_goes_on_with_keep() {
        let _serial = lock(&CONTEXT_TESTS);
        let pieces: Vec<_> = (1..=3).map(|seed| noise_stream(seed * 7, 12, 5000)).collect();
        let whole = decoded(&pieces[0]);
        assert_eq!(whole.len(), 12 * xma::FRAME_SAMPLES + xma::FRAME_SAMPLES / 2);
        let want = &whole[..12 * xma::FRAME_SAMPLES];
        let (first, second) = pieces[0].split_at(2 * xma::PACKET_BYTES);
        for round in 0..12 {
            let title = Title { skip: 0, ring: 2 + round % 5, stretches: round % 3 != 0, at_once: true };
            for (ahead, apart) in WAYS {
                let how = How { ahead, seams: true, keep: true };
                for inputs in [[&pieces[0][..], &[]], [first, second]] {
                    let new = play(inputs, &[], title, how, apart);
                    assert!(new.pcm == want, "round {round}, ahead {ahead}, apart {apart}");
                }
            }
        }
        // Without `keep`, where it stays on.
        for (ahead, apart) in WAYS {
            let how = How { ahead, seams: true, keep: false };
            let title = Title { at_once: true, ..TITLE };
            assert!(play([first, second], &[], title, how, apart).pcm == whole, "ahead {ahead}, apart {apart}");
        }
    }

    /// A title's memory for one voice, and its context's words while it is on
    /// none.
    struct Part {
        words: [u32; 16],
        input: [*mut u8; 2],
        ring: *mut u8,
        overlap: *mut u8,
    }

    /// A title that switches voices on and off, on whichever context.
    struct Stage {
        contexts: Box<[[u32; 16]]>,
        xma: Xma,
        parts: Vec<Part>,
        ring: u32,
        how: How,
        apart: bool,
        blocks: Vec<*mut c_void>,
    }

    impl Drop for Stage {
        fn drop(&mut self) {
            self.blocks.drain(..).for_each(|b| ApuFree(b));
        }
    }

    impl Stage {
        const OVERLAP: usize = 1024;

        fn new(contexts: usize, parts: usize, ring: u32, how: How, apart: bool) -> Self {
            let mut contexts = vec![[0u32; 16]; contexts].into_boxed_slice();
            let xma = Xma {
                array: contexts.as_mut_ptr() as usize,
                voices: contexts.iter().map(|_| Mutex::new(None)).collect(),
                occupied: vec![AtomicU64::new(0)],
                kept: contexts.iter().map(|_| Mutex::new(None)).collect(),
                parted: Mutex::default(),
            };
            let mut blocks = Vec::new();
            let mut alloc = |size: usize, align: u32| {
                let (mut ptr, mut apu) = (std::ptr::null_mut(), 0);
                assert_eq!(ApuAlloc(&mut ptr, &mut apu, size as u32, align, 1), S_OK);
                blocks.push(ptr);
                // SAFETY: just allocated with that size.
                unsafe { ptr.cast::<u8>().write_bytes(0, size) };
                (ptr.cast::<u8>(), apu)
            };
            let parts = (0..parts)
                .map(|_| {
                    let input = [(); 2].map(|_| alloc(4 * xma::PACKET_BYTES, 0x800));
                    let (out, out_apu) = alloc(ring as usize * BLOCK_BYTES, 0x100);
                    let (overlap, overlap_apu) = alloc(Self::OVERLAP, 0x100);
                    let mut words = [0; 16];
                    (words[5], words[6]) = (input[0].1, input[1].1);
                    (words[7], words[8]) = (out_apu, overlap_apu);
                    words[1] = 1 << 31 | 3 << 27;
                    Part { words, input: input.map(|i| i.0), ring: out, overlap }
                })
                .collect();
            Self { contexts, xma, parts, ring, how, apart, blocks }
        }

        fn overlap(&mut self, part: usize) -> &mut [u8] {
            // SAFETY: allocated with that size, and used on this thread alone.
            unsafe { std::slice::from_raw_parts_mut(self.parts[part].overlap, Self::OVERLAP) }
        }

        /// New input, read from its start.
        fn give(&mut self, part: usize, input: &[u8], skip: u32) {
            let part = &mut self.parts[part];
            assert!(input.len() <= 4 * xma::PACKET_BYTES);
            // SAFETY: allocated with room for it.
            unsafe { std::ptr::copy_nonoverlapping(input.as_ptr(), part.input[0], input.len()) };
            part.words[0] = (input.len() / xma::PACKET_BYTES) as u32 | 1 << 20 | self.ring << 22;
            part.words[1] = 1 << 31 | 3 << 27 | skip << 24;
            (part.words[2], part.words[9]) = (0, 0);
        }

        fn on(&mut self, part: usize, context: usize) {
            self.contexts[context] = self.parts[part].words;
            self.xma.switch_on(context as u32, self.how);
        }

        fn off(&mut self, part: usize, context: usize) {
            self.xma.switch_off(context as u32, self.how);
            self.parts[part].words = self.contexts[context];
        }

        /// One pass of the decoder; then the title looks whether the input is
        /// used up and takes what is in the ring.
        fn read(&mut self, part: usize, context: usize, pcm: &mut Vec<i16>) -> bool {
            let c = self.xma.context(context as u32).unwrap();
            if self.apart {
                self.xma.pump_in_turn(self.how);
            } else if let Some(voice) = lock(&self.xma.voices[context]).as_mut() {
                pump(c, voice, self.how);
            }
            let used_up = c.field(0, 20, 2) == 0;
            let (ready, read) = (ready_blocks(c, self.ring), c.field(9, 0, 5));
            for n in 0..ready {
                let at = ((read + n) % self.ring) as usize * BLOCK_BYTES;
                // SAFETY: a block of the ring, which only this thread uses.
                let block = unsafe { std::slice::from_raw_parts(self.parts[part].ring.add(at), BLOCK_BYTES) };
                pcm.extend(block.as_chunks::<2>().0.iter().map(|&s| i16::from_le_bytes(s)));
            }
            self.xma.advance_read(context as u32, ready);
            used_up
        }

        /// Reads until the input is used up and stops there.
        fn play(&mut self, part: usize, context: usize) -> Vec<i16> {
            let mut pcm = Vec::new();
            self.on(part, context);
            while !self.read(part, context, &mut pcm) {
                assert!(pcm.len() < 1 << 20);
            }
            pcm
        }
    }

    const KEEP: How = How { ahead: false, seams: true, keep: true };

    /// `n` pieces of three frames, none across, each with a tail that belongs
    /// into the next one's start; and the whole of them.
    fn pieces(n: usize) -> (Vec<Vec<u8>>, Vec<i16>) {
        const PIECE: usize = 3 * xma::FRAME_SAMPLES;
        let pieces: Vec<_> = (1..2000)
            .map(|seed| noise_stream(seed, 3, 5000))
            .filter(|p| decoded(p)[PIECE..].iter().filter(|&&v| v != 0).count() > 128)
            .take(n)
            .collect();
        assert_eq!(pieces.len(), n);
        let mut whole = decoded(&pieces.concat());
        whole.truncate(n * PIECE);
        (pieces, whole)
    }

    /// The pieces of a sound on two contexts in turn, the memory for the
    /// overlap copied to the next one, sound as one stream with `keep`, though
    /// the title stops at once when a piece is used up; without, each begins
    /// from nothing, and its last blocks are lost where the ring is short.
    #[test]
    fn a_voice_on_two_contexts_in_turn_goes_on_with_keep() {
        let _serial = lock(&CONTEXT_TESTS);
        let (pieces, want) = pieces(5);
        let play = |how: How, apart: bool, ring: u32, off_first: bool| {
            let mut stage = Stage::new(2, 2, ring, how, apart);
            let mut pcm = Vec::new();
            for (n, piece) in pieces.iter().enumerate() {
                let (now, last) = (n % 2, (n + 1) % 2);
                stage.give(now, piece, 0);
                if n > 0 {
                    if off_first {
                        stage.off(last, last);
                    }
                    let overlap = stage.overlap(last).to_vec();
                    stage.overlap(now).copy_from_slice(&overlap);
                }
                stage.on(now, now);
                if n > 0 && !off_first {
                    stage.off(last, last);
                }
                while !stage.read(now, now, &mut pcm) {}
            }
            pcm
        };
        for ring in [3, 4, 7, 31] {
            for off_first in [false, true] {
                for (ahead, apart) in WAYS {
                    let new = play(How { ahead, ..KEEP }, apart, ring, off_first);
                    assert!(new == want, "ring {ring}, off_first {off_first}, ahead {ahead}, apart {apart}");
                }
            }
        }
        let old = play(How::default(), false, 3, true);
        assert!(old.len() < want.len(), "{} of {}", old.len(), want.len());
        let old = play(How::default(), false, 31, true);
        let same = |n: usize| old[n * 3 * xma::FRAME_SAMPLES..][..256] == want[n * 3 * xma::FRAME_SAMPLES..][..256];
        assert!(same(0) && !(1..5).any(same));
    }

    /// Two voices that take whichever context is free for every few blocks,
    /// each with its own memory for the overlap, sound as two that stay on.
    #[test]
    fn voices_that_change_contexts_go_on_with_keep() {
        let _serial = lock(&CONTEXT_TESTS);
        let streams = [noise_stream(5, 9, 5000), noise_stream(11, 9, 5000)];
        let want = streams.each_ref().map(|s| decoded(s)[..9 * xma::FRAME_SAMPLES].to_vec());
        for ring in [2, 3, 7] {
            for (ahead, apart) in WAYS {
                let mut stage = Stage::new(3, 2, ring, How { ahead, ..KEEP }, apart);
                (0..2).for_each(|v| stage.give(v, &streams[v], 0));
                let mut pcm = [Vec::new(), Vec::new()];
                let mut done = [false; 2];
                for round in 0.. {
                    if done == [true; 2] {
                        break;
                    }
                    for v in (0..2).filter(|&v| !done[v]).collect::<Vec<_>>() {
                        // 0 1 2 0 ..., each just left by the other.
                        let context = (round + v) % 3;
                        stage.on(v, context);
                        done[v] = stage.read(v, context, &mut pcm[v]);
                        stage.off(v, context);
                    }
                }
                assert!(pcm == want, "ring {ring}, ahead {ahead}, apart {apart}");
            }
        }
    }

    /// A sound cut up by a title, by chance: how many packets it gives at a
    /// time, how often it has the voice off, on which context it goes on and
    /// whether that has overlap memory of its own to copy to.
    struct Cut {
        pcm: Vec<i16>,
        want: Vec<i16>,
        /// Fills both inputs, not one alone.
        both: bool,
        what: String,
    }

    fn cut_up(round: u32, keep: bool) -> Cut {
        let mut state = 0x9e37_79b9u32.wrapping_mul(round + 1) | 1;
        let mut random = |n: u32| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state % n
        };
        let frames = 4 + random(24) as usize;
        let stream = noise_stream(round + 1, frames, 1200 + random(4800) as usize);
        let packets: Vec<_> = stream.chunks(xma::PACKET_BYTES).collect();
        let want = decoded(&stream)[..frames * xma::FRAME_SAMPLES].to_vec();
        let (ring, contexts) = (2 + random(30), 1 + random(4) as usize);
        let (both, copies, often) = (random(2) == 0, random(2) == 0, 1 + random(4));
        let (ahead, apart) = WAYS[random(4) as usize];
        let how = if keep { How { ahead, ..KEEP } } else { How::default() };
        let mut stage = Stage::new(contexts, contexts, ring, how, apart);
        let overlaps: Vec<u32> = stage.parts.iter().map(|p| p.words[8]).collect();
        stage.parts[0].words[0] = ring << 22;
        let (mut context, mut given, mut pcm, mut used_up) = (0, 0, Vec::new(), true);
        loop {
            if given > 0 {
                stage.off(0, context);
            }
            // The input read next first, if it is free.
            let current = stage.parts[0].words[4] >> 31;
            for i in [current, 1 - current] {
                let part = &mut stage.parts[0];
                let n = (1 + random(4) as usize).min(packets.len() - given);
                if n == 0 || part.words[0] >> (20 + i) & 1 == 1 || (i != current && !both) {
                    continue;
                }
                for (k, packet) in packets[given..given + n].iter().enumerate() {
                    // SAFETY: allocated with room for four, and the voice is off.
                    unsafe {
                        let to = part.input[i as usize].add(k * xma::PACKET_BYTES);
                        std::ptr::copy_nonoverlapping(packet.as_ptr(), to, packet.len());
                    }
                }
                part.words[i as usize] = part.words[i as usize] & !0xfff | n as u32;
                part.words[0] |= 1 << (20 + i);
                if i == current {
                    part.words[2] = 0;
                }
                given += n;
            }
            let next = random(contexts as u32) as usize;
            if copies && next != context {
                let overlap = stage.overlap(context).to_vec();
                stage.overlap(next).copy_from_slice(&overlap);
                stage.parts[0].words[8] = overlaps[next];
            }
            context = next;
            stage.on(0, context);
            for _ in 0..1 + random(often) {
                used_up = stage.read(0, context, &mut pcm);
                if used_up {
                    break;
                }
            }
            if used_up && given == packets.len() {
                let what = format!("ring {ring}, contexts {contexts}, both {both}, copies {copies}, ahead {ahead}, apart {apart}");
                return Cut { pcm, want, both, what };
            }
        }
    }

    /// However a title cuts a sound up, with `keep` it is one sound. Without,
    /// hardly any of them is.
    #[test]
    fn a_sound_cut_up_by_chance_is_one_sound_with_keep() {
        let _serial = lock(&CONTEXT_TESTS);
        for round in 0..150 {
            let cut = cut_up(round, true);
            let same = cut.pcm.iter().zip(&cut.want).position(|(a, b)| a != b).unwrap_or(cut.pcm.len());
            assert!(cut.pcm == cut.want, "round {round}: {same} of {}, {}", cut.want.len(), cut.what);
        }
        let wrong = (0..150).filter(|&round| { let cut = cut_up(round, false); cut.pcm != cut.want }).count();
        assert!(wrong > 130, "{wrong}");
        assert!((0..150).any(|round| cut_up(round, true).both));
    }

    /// A sound that begins right after another on the same context: with its
    /// overlap memory cleared it is not the other's, with that memory as it
    /// was it is, as on the hardware, unless the first frame, which that
    /// changes, is dropped.
    #[test]
    fn a_new_sound_begins_where_the_title_cleared_the_overlap() {
        let _serial = lock(&CONTEXT_TESTS);
        let (pieces, whole) = pieces(2);
        let alone = decoded(&pieces[1]);
        let (half, piece) = (xma::FRAME_SAMPLES / 2, 3 * xma::FRAME_SAMPLES);
        assert!(alone[..half] != whole[piece..piece + half]);
        for (clear, skip) in [(true, 0), (false, 0), (true, 2), (false, 2), (false, 4), (false, 6)] {
            for (ahead, apart) in WAYS {
                let mut stage = Stage::new(1, 1, 5, How { ahead, ..KEEP }, apart);
                stage.give(0, &pieces[0], 0);
                assert!(stage.play(0, 0) == whole[..piece]);
                stage.off(0, 0);
                if clear {
                    stage.overlap(0).fill(0);
                }
                stage.give(0, &pieces[1], skip);
                let new = stage.play(0, 0);
                let from = skip as usize * xma::SUBFRAME_SAMPLES;
                let want = if clear || skip >= 4 { &alone[from..piece] } else { &whole[piece + from..] };
                assert!(new == want, "clear {clear}, skip {skip}, ahead {ahead}, apart {apart}");
            }
        }
    }

    /// Only what goes on where the last voice of a context stopped goes on
    /// from that voice.
    #[test]
    fn a_new_sound_does_not_go_on_from_the_last() {
        let _serial = lock(&CONTEXT_TESTS);
        let (mut ptr, mut apu) = (std::ptr::null_mut(), 0);
        assert_eq!(ApuAlloc(&mut ptr, &mut apu, 4 * xma::PACKET_BYTES as u32, 0x800, 1), S_OK);
        let stream = noise_stream(3, 9, 5000);
        // SAFETY: just allocated with room for the stream's three packets.
        unsafe { std::ptr::copy_nonoverlapping(stream.as_ptr(), ptr.cast::<u8>(), stream.len()) };
        let packet = (xma::PACKET_BYTES * 8) as u32;
        let second = 32 + xma::packet(&stream, 1).unwrap().first_frame_bit;
        // Mono at 48 kHz, input 0 valid, stopped at a frame in its second packet.
        let set = |words: &mut [u32; 16], input: u32, read: u32| {
            let context = Context(words.as_mut_ptr());
            context.set(0, 3 | 1 << 20 | 4 << 22);
            context.set(1, 1 << 31 | 3 << 27);
            context.set(2, read);
            context.set(4, 0);
            context.set(5, input);
            context
        };
        let mut words = [0u32; 16];
        let stopped = |ms: u64, more: bool| {
            let mut words = [0u32; 16];
            let mut voice = Voice::new(set(&mut words, apu, packet + second), 0);
            voice.stopped = Some(Instant::now() - std::time::Duration::from_millis(ms));
            voice.place.valid = u32::from(more);
            voice
        };
        let next = apu + xma::PACKET_BYTES as u32;
        for (from, input, read, ms, more) in [
            (Start::Same, apu, packet + second, 5_000, true),
            (Start::Moved, next, second, 10, true),
            // From the start of an input: the frame its first packet names.
            (Start::Moved, next, 0, 10, true),
            (Start::New, next, second, 5_000, true),
            (Start::New, apu, 0, 10, true),
            (Start::New, apu, packet + second + 1, 10, true),
            (Start::Fed, apu, 0, 10, false),
            (Start::New, apu, 0, 5_000, false),
        ] {
            let context = set(&mut words, input, read);
            assert_eq!(stopped(ms, more).goes_on(context, Some(0)), from, "{input:x} {read} {ms} {more}");
            assert_eq!(stopped(ms, more).goes_on(context, None), from);
            // With samples to drop, or in another format, it is another sound.
            assert_eq!(stopped(ms, more).goes_on(context, Some(128)), Start::New);
            context.set_field(1, 29, 1, 1);
            assert_eq!(stopped(ms, more).goes_on(context, Some(0)), Start::New);
        }
        ApuFree(ptr);
    }
}
