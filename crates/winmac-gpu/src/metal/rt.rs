//! mac (`WINMAC_METAL_RT=1`): Metal acceleration structures built from the title's own
//! builder calls, beside the console's structures (`docs/metal/ray-tracing-roadmap.md`,
//! Stage 1).
//!
//! The D3D12 approach does not carry to Metal: there a structure is bytes in a buffer at a
//! card address, the title's own address for it, and an instance names its bottom level by
//! that address. A Metal structure is an object with no address. So:
//!
//! - **The table** ([`MAP`], without a buffer placement): the
//!   title address a structure is built at (its name on the console) to the Metal structure
//!   built from the same description.
//! - **Bottom levels** are built from the title's vertex and index buffers where they lie:
//!   title memory is wrapped as Metal buffers (`super::memory`), so a geometry is a buffer and
//!   an offset, resolved again when its list is submitted like every title address a stream
//!   names. Geometry transforms are copied at the call into a
//!   layer buffer and given row-major.
//! - **Top levels** are indirect instance structures: each 72-byte record names its bottom
//!   level by resource ID. The title's addresses are not rewritten to host addresses in a
//!   compute pass; the title's descriptions are read at the call (`crate::rt`) and the records
//!   written on the CPU: the transform as it is, the user ID the title's 24-bit instance ID,
//!   the mask its mask, the options its four D3D12 flag bits (the same values in Metal).
//! - **Per top level** a layer buffer holds what a converted shader's structure slot will
//!   point at (Stage 5): the converter's header (the top level's resource ID and the address
//!   of one dword an instance, its `InstanceContributionToHitGroupIndex`), then the count and
//!   the instance records the build reads.
//! - **An instance that names nothing built** (a refused bottom level, an address nothing was
//!   built at, null, a bottom level with no triangle) names a stand-in bottom level with a
//!   mask of 0, so no ray meets it and the instances after it keep their indices (an indirect
//!   instance needs a structure; `Empty` stands in for a whole top level).
//!
//! - **The console's input formats** (the roadmap's Stage 2): a
//!   geometry's packed indices (index format 53) are decoded to 16-bit indices, and its
//!   quantised positions (vertex format 16) to packed float3, by compute passes of the
//!   layer's, recorded on the title's list ahead of the call's builds, into one layer buffer
//!   a call ([`Decoded`]). A pass reads title memory where it lies, as a build does, and the
//!   build then names the layer buffer. The kernels are `DECODE` and `POSITIONS` in
//!   Metal shading language, in the bridge (`K_RT_DECODE`). `WINMAC_METAL_RT_DECODE=0` leaves the
//!   passes out and refuses such geometry by format (`crate::rt`).
//!
//! Lifetimes: a Metal object is released when nothing names it ([`Object`]): the table, the
//! top levels built over it, and the lists whose commands name it. Nothing is freed when the
//! title frees structure memory yet (Stage 3): a structure leaves the table only when its
//! address is built at again or a build there is refused. An update is a full build; a copy
//! shares its source's structure (`crate::rt`).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use super::bridge::RtDesc;
use super::stream::{RT_BOTTOM_HEAD, RT_GEOMETRY, RT_POSITIONS_HEAD, RT_REFIT, RtGeometry, RtPass};
use super::{Handle, Metal, Stream};
use crate::rt::{
    C_BOTTOMS, C_CALL_BUILDS, C_CALL_COPIES, C_CALL_PREBUILDS, C_CALL_REHYDRATES, C_COPIES, C_COPY_WITHOUT, C_DECODED, C_EMPTY, C_ENDED,
    C_IN_PLACE, C_INSTANCES, C_MADE, C_NO_LIST, C_NO_MEMORY, C_NULL, C_POSITIONS, C_POSITION_VERTICES, C_PREBUILD_REFUSED, C_REFUSED, C_REHYDRATES, C_TOPS,
    C_TRANSFORMS, C_TRIANGLES, C_UNBUILT, C_UPDATES, Geometry, Job, Refusal, count,
};

#[path = "rt_top.rs"]
mod top;
#[path = "rt_late.rs"]
pub(crate) mod late;
#[path = "rt_tidy.rs"]
pub(crate) mod tidy;
#[path = "rt_sound.rs"]
mod sound;

/// Bytes of the Metal structures alive, and how many there are.
static BYTES: AtomicU64 = AtomicU64::new(0);
static LIVE: AtomicU64 = AtomicU64::new(0);
/// Bytes of the layer's buffers alive (top levels' headers, contributions and instance
/// records; a call's transforms).
static BUFFER_BYTES: AtomicU64 = AtomicU64::new(0);

/// A Metal acceleration structure: released, once no list may still name it, when the last
/// holder lets go.
pub(crate) struct Object {
    pub(crate) handle: Handle,
    /// Its `gpuResourceID`: what an indirect instance and a shader's header name it by.
    pub(crate) id: u64,
    /// The bytes it was made with.
    pub(crate) size: u64,
    /// The list segment that builds it (or copies into it) has been handed to the GPU's queue.
    submitted: std::sync::atomic::AtomicBool,
    /// Frame in which [`handed_over`] submitted the build/copy segment (0 until submitted).
    submitted_frame: AtomicU64,
    /// Monotonic counter incremented on every in-place build or refit into this `Object`
    /// so `WINMAC_METAL_RT_SMALL_TLAS_SKIP=1` never misses an in-place BLAS mutation.
    content_epoch: AtomicU64,
    /// The bridge's heap it lies in ([`tidy`]); 0: in none.
    pub(crate) heap: u64,
}

impl Object {
    fn new(m: &Metal, size: u64) -> Option<Arc<Object>> {
        Self::new_hint(m, size, false)
    }

    fn new_hint(m: &Metal, size: u64, dynamic: bool) -> Option<Arc<Object>> {
        Self::in_heap(m, size, dynamic, false)
    }

    /// `standing`: only where a heap other than the one being emptied has the room already ([`tidy`]).
    fn in_heap(m: &Metal, size: u64, dynamic: bool, standing: bool) -> Option<Arc<Object>> {
        let (made, heap) = m.structure_in_heap(size, dynamic, standing)?;
        BYTES.fetch_add(size, Ordering::Relaxed);
        LIVE.fetch_add(1, Ordering::Relaxed);
        count(C_MADE, 1);
        let object = Arc::new(Object {
            handle: made.handle,
            id: made.resource_id,
            size,
            submitted: std::sync::atomic::AtomicBool::new(false),
            submitted_frame: AtomicU64::new(0),
            content_epoch: AtomicU64::new(0),
            heap,
        });
        sound::made(&object);
        Some(object)
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        BYTES.fetch_sub(self.size, Ordering::Relaxed);
        LIVE.fetch_sub(1, Ordering::Relaxed);
        sound::sent(self);
        super::memory::bury(self.handle);
    }
}

/// Opt-in retired-frame [`Buffer`] recycle pool (`WINMAC_METAL_RT_BUF_POOL=1`, off by default):
/// recycles transient 64 KiB-stepped shared buffers (TLAS instance/header buffers, per-call
/// `Decoded` vertex/index scratch, and per-call geometry transform buffers) once at least
/// [`RESTING_FRAMES`] (`4`, matching [`super::memory::reap`]'s `GRAVE_FRAMES`) completed GPU
/// frames have elapsed, eliminating ~3.0–4.5 MiB/frame of synchronous `make_buffer` `memset(0)`
/// and `make_buffer` / `bury` / `release_handle` Wine Unix-call churn.
fn rt_buf_pool_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_RT_BUF_POOL");
        if on {
            tracing::info!(
                "WINMAC_METAL_RT_BUF_POOL=1: recycling retired 64 KiB-stepped transient RT layer buffers"
            );
        }
        on
    })
}

/// Opt-in zero-allocation direct-write TLAS [`instances`] builder (`WINMAC_METAL_RT_TLAS_FAST=1`,
/// off by default): writes contributions, 72-byte indirect instance records, and positions-pool
/// offsets directly into `data.cpu` in a single pass (eliminating ~2.5–3.6 MiB/frame of temporary
/// `Vec` allocations/copies), uses pre-sized `FxAddrHasher` for `held`, and computes `seen_top`
/// AABB bounds inline in registers without allocating `positions` when `!metal_rt_view()`.
fn rt_tlas_fast_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_RT_TLAS_FAST");
        if on {
            tracing::info!(
                "WINMAC_METAL_RT_TLAS_FAST=1: direct single-pass TLAS record writer and inline AABB reduction enabled"
            );
        }
        on
    })
}

const MAX_RT_BUF_POOL_ENTRIES: usize = 64;
const MAX_RT_BUF_POOL_BYTES: usize = 32 << 20;
const MAX_RT_BUF_POOL_SINGLE: usize = 4 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PooledRtBuf {
    retired_frame: u64,
    handle: Handle,
    gpu: u64,
    cpu: usize,
    len: usize,
}

#[derive(Default)]
struct RtBufPool {
    entries: Vec<PooledRtBuf>,
    total_bytes: usize,
}

static RT_BUF_POOL: Mutex<RtBufPool> = Mutex::new(RtBufPool {
    entries: Vec::new(),
    total_bytes: 0,
});

/// `[hits, misses, recycled_bytes]` telemetry for `WINMAC_METAL_RT_BUF_POOL=1`.
static RT_BUF_POOL_STATS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Selects and removes the best-fit retired buffer (`entry.len` in `need_len ..= need_len * 2`)
/// whose GPU retirement horizon (`retired_frame + RESTING_FRAMES <= finished`, or `!rests_on`)
/// has passed.
fn take_retired_rt_buf(
    pool: &mut RtBufPool,
    need_len: usize,
    rests_on: bool,
    finished: u64,
) -> Option<PooledRtBuf> {
    let max_fit = need_len.saturating_mul(2);
    let mut best: Option<(usize, usize)> = None;
    for (idx, e) in pool.entries.iter().enumerate() {
        if e.len < need_len || e.len > max_fit {
            continue;
        }
        if rests_on && e.retired_frame.saturating_add(RESTING_FRAMES) > finished {
            continue;
        }
        match best {
            None => best = Some((idx, e.len)),
            Some((_, best_len)) if e.len < best_len => best = Some((idx, e.len)),
            _ => {}
        }
        if e.len == need_len {
            break;
        }
    }
    let (idx, _) = best?;
    let taken = pool.entries.swap_remove(idx);
    pool.total_bytes = pool.total_bytes.saturating_sub(taken.len);
    Some(taken)
}

/// Inserts `entry` into `pool`, evicting oldest already-retired buffers into `evicted` when full
/// so callers bury evicted handles strictly outside `RT_BUF_POOL`'s lock. Returns `Err(handle)`
/// if `entry` cannot fit even after evicting retired entries.
fn recycle_rt_buf(
    pool: &mut RtBufPool,
    entry: PooledRtBuf,
    rests_on: bool,
    finished: u64,
    evicted: &mut Vec<Handle>,
) -> Result<(), Handle> {
    if entry.len == 0 || entry.len > MAX_RT_BUF_POOL_SINGLE || entry.cpu == 0 {
        return Err(entry.handle);
    }
    while pool.entries.len() >= MAX_RT_BUF_POOL_ENTRIES
        || pool.total_bytes.saturating_add(entry.len) > MAX_RT_BUF_POOL_BYTES
    {
        let Some(pos) = pool
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| !rests_on || e.retired_frame.saturating_add(RESTING_FRAMES) <= finished)
            .min_by_key(|(_, e)| e.retired_frame)
            .map(|(i, _)| i)
        else {
            return Err(entry.handle);
        };
        let old = pool.entries.remove(pos);
        pool.total_bytes = pool.total_bytes.saturating_sub(old.len);
        evicted.push(old.handle);
    }
    pool.total_bytes += entry.len;
    pool.entries.push(entry);
    Ok(())
}

/// A shared buffer of the layer's, zeroed: released as an [`Object`] is.
pub(crate) struct Buffer {
    pub(crate) handle: Handle,
    pub(crate) gpu: u64,
    cpu: usize,
    len: usize,
}

impl Buffer {
    /// At least `len` bytes, in whole steps of 64 KiB: such a buffer comes out of the
    /// library's buffer heaps, so making one a frame adds nothing to the residency set.
    fn new(m: &Metal, len: usize) -> Option<Arc<Buffer>> {
        let len = len.max(1).next_multiple_of(1 << 16);
        let b = m.new_buffer(len)?;
        BUFFER_BYTES.fetch_add(len as u64, Ordering::Relaxed);
        Some(Arc::new(Buffer { handle: b.handle, gpu: b.gpu, cpu: b.cpu, len }))
    }

    /// Transient per-frame buffer of at least `len` bytes whose caller overwrites every live
    /// payload slice beyond `zero_prefix` bytes. Falls back to [`Buffer::new`] when
    /// `WINMAC_METAL_RT_BUF_POOL` is off or on a pool miss.
    fn new_transient(m: &Metal, len: usize, zero_prefix: usize) -> Option<Arc<Buffer>> {
        if !rt_buf_pool_on() {
            return Self::new(m, len);
        }
        let need_len = len.max(1).next_multiple_of(1 << 16);
        if need_len <= MAX_RT_BUF_POOL_SINGLE {
            let rests_on = rests() && !cfg!(test);
            let finished = super::memory::finished_frame();
            let reused = {
                let mut pool = RT_BUF_POOL.lock().unwrap_or_else(|e| e.into_inner());
                take_retired_rt_buf(&mut pool, need_len, rests_on, finished)
            };
            if let Some(b) = reused {
                let zp = zero_prefix.min(b.len);
                if zp > 0 {
                    // SAFETY: `b` waited >= `RESTING_FRAMES` completed GPU frames after its last
                    // `Arc<Buffer>` dropped, and `zp <= b.len` lies inside its shared `cpu` mapping.
                    unsafe { std::ptr::write_bytes(b.cpu as *mut u8, 0, zp) };
                }
                BUFFER_BYTES.fetch_add(b.len as u64, Ordering::Relaxed);
                let hits = RT_BUF_POOL_STATS[0].fetch_add(1, Ordering::Relaxed) + 1;
                let saved = RT_BUF_POOL_STATS[2].fetch_add(b.len as u64, Ordering::Relaxed) + b.len as u64;
                if hits == 1 || hits == 500 || hits % 10_000 == 0 {
                    tracing::info!(
                        hits,
                        misses = RT_BUF_POOL_STATS[1].load(Ordering::Relaxed),
                        recycled_mib = saved >> 20,
                        "WINMAC_METAL_RT_BUF_POOL: transient RT layer buffer pool stats"
                    );
                }
                return Some(Arc::new(Buffer { handle: b.handle, gpu: b.gpu, cpu: b.cpu, len: b.len }));
            }
            RT_BUF_POOL_STATS[1].fetch_add(1, Ordering::Relaxed);
        }
        Self::new(m, need_len)
    }

    /// Writes `bytes` at `at`.
    fn write<T: Copy>(&self, at: usize, values: &[T]) {
        let n = std::mem::size_of_val(values);
        assert!(at + n <= self.len, "a write past a layer buffer's end");
        // SAFETY: inside the buffer's `len` shared bytes, which only its maker writes, before
        // any command that reads them is submitted.
        unsafe { std::ptr::copy_nonoverlapping(values.as_ptr().cast::<u8>(), (self.cpu as *mut u8).add(at), n) };
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        BUFFER_BYTES.fetch_sub(self.len as u64, Ordering::Relaxed);
        if rt_buf_pool_on() && self.len <= MAX_RT_BUF_POOL_SINGLE && self.cpu != 0 {
            let now_frame = crate::frame::current();
            let rests_on = rests() && !cfg!(test);
            let finished = super::memory::finished_frame();
            let mut evicted = Vec::new();
            let res = {
                let mut pool = RT_BUF_POOL.lock().unwrap_or_else(|e| e.into_inner());
                recycle_rt_buf(
                    &mut pool,
                    PooledRtBuf {
                        retired_frame: now_frame,
                        handle: self.handle,
                        gpu: self.gpu,
                        cpu: self.cpu,
                        len: self.len,
                    },
                    rests_on,
                    finished,
                    &mut evicted,
                )
            };
            for h in evicted {
                super::memory::bury(h);
            }
            if let Err(h) = res {
                super::memory::bury(h);
            }
            return;
        }
        super::memory::bury(self.handle);
    }
}

/// `Runs`: free runs of a range of bytes, taken first fit: offset to length, none
/// touching another.
struct Runs(BTreeMap<u64, u64>);

impl Runs {
    /// The first free run of `len` bytes.
    fn take(&mut self, len: u64) -> Option<u64> {
        let (&at, &free) = self.0.iter().find(|e| *e.1 >= len)?;
        self.0.remove(&at);
        if free > len {
            self.0.insert(at + len, free - len);
        }
        Some(at)
    }

    /// `len` bytes at `at` free again, joined with the free runs beside them.
    fn give(&mut self, at: u64, len: u64) {
        self.give_within(at, len, u64::MAX);
    }

    /// As [`Runs::give`], but no run ever lies across a multiple of `step`: what is taken lies in
    /// one part of `step` bytes whole ([`Parts`]).
    fn give_within(&mut self, at: u64, len: u64, step: u64) {
        let (mut from, mut n) = (at, len);
        if at % step != 0
            && let Some((&before, &l)) = self.0.range(..at).next_back()
            && before + l == at
        {
            self.0.remove(&before);
            from = before;
            n += l;
        }
        if (at + len) % step != 0
            && let Some(l) = self.0.remove(&(at + len))
        {
            n += l;
        }
        self.0.insert(from, n);
    }
}

/// The positions' pool (`WINMAC_METAL_RT_POSITIONS_MB=<MiB>`, off unless set; `Pool`
/// and `Range`): one buffer of the layer's in which each bottom level built has a copy of its
/// triangles' positions, for the replacements that read the hit triangle's vertices (a view
/// declared with `positions`: the reflections' trace). A copy: dword 0 the geometries G, dwords 1
/// to G the first triangle of each geometry, dword G + 1 the triangles; from byte 4 (G + 2) 36
/// bytes a triangle, its three vertices' float3 in the order of its indices, after the
/// geometry's transform. The header is written here on the CPU and the triangles by a pass of
/// the bridge's on the title's list ahead of the call's builds (`K_RT_POSITIONS`,
/// `TRIANGLES`). A top level's instance array (a dword an instance: its bottom
/// level's copy's offset, or [`NONE`]) is not in the pool but in the top level's own buffer,
/// written on the CPU with its records; and a build always takes a new range (not written in
/// place where the size is the same), so a list recorded before reads the copy it was bound to.
struct Pool {
    memory: PoolMemory,
    /// The replacements' ray counters (`u252 space1`): a replacement adds to 16 dwords from byte 34000.
    counts: super::pages::Ours,
    size: u64,
    state: Mutex<PoolState>,
}

/// The pool's memory: one buffer over all of it, or [`Parts`].
enum PoolMemory {
    Whole(super::pages::Ours),
    Parts(Parts),
}

/// `WINMAC_METAL_RT_POSITIONS_PARTS=<MiB>` (off unless set; 16 to 256, a power of two; 1 is 64):
/// a buffer of its own for each part of so many MiB, made without being resident, so without memory. A part
/// is made resident when the copies need it ([`Pool::open`]) and stays so, unless
/// `WINMAC_METAL_RT_POSITIONS_CLOSE=1` lets one go that stands empty ([`tidy`]). One buffer over the
/// whole pool is in memory whole from the start, also what no copy ever reaches (1024 MiB asked for, 332
/// to 724 MiB reached at most in the runs of 20 to 23 December). A copy lies in one part whole. The shaders are given the
/// lowest GPU address of all parts, and an instance's dword counts from there ([`Range::named`]).
/// Should the parts' addresses lie 2 GiB apart or more, the pool is one buffer as without the switch.
struct Parts {
    size: u64,
    step: u64,
    each: Vec<Part>,
    base: u64,
    /// Held while a part is made resident or let go: one at a time. For each part, the frame since which it is
    /// out of use and still has its buffer; [`GONE`]: it has none any more; 0: neither.
    opening: Mutex<Vec<u64>>,
}

const GONE: u64 = u64::MAX;

/// A part's buffer. Another one takes its place only while the part is not open and nothing names it ([`Parts::renew`]).
struct Part {
    handle: AtomicU64,
    gpu: AtomicU64,
    cpu: AtomicU64,
}

impl Part {
    fn new(b: &super::SharedBuffer) -> Part {
        Part { handle: AtomicU64::new(b.handle), gpu: AtomicU64::new(b.gpu), cpu: AtomicU64::new(b.cpu as u64) }
    }

    fn handle(&self) -> Handle {
        self.handle.load(Ordering::Acquire)
    }

    fn gpu(&self) -> u64 {
        self.gpu.load(Ordering::Acquire)
    }

    fn cpu(&self) -> usize {
        self.cpu.load(Ordering::Acquire) as usize
    }

    fn set(&self, handle: Handle, gpu: u64, cpu: u64) {
        self.gpu.store(gpu, Ordering::Release);
        self.cpu.store(cpu, Ordering::Release);
        self.handle.store(handle, Ordering::Release);
    }
}

/// A part's bytes asked for, 0 with the switch off.
fn part_bytes() -> u64 {
    static STEP: OnceLock<u64> = OnceLock::new();
    *STEP.get_or_init(|| {
        let mb = std::env::var("WINMAC_METAL_RT_POSITIONS_PARTS").ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0);
        match mb {
            1 => 64 << 20,
            16..=256 if mb.is_power_of_two() => mb << 20,
            _ => 0,
        }
    })
}

/// The lowest of the parts' GPU addresses, if an offset from it to any of their bytes keeps 31 bits.
fn parts_base(gpu: &[u64], step: u64) -> Option<u64> {
    let base = *gpu.iter().min()?;
    let end = gpu.iter().max()?.checked_add(step)?;
    (end - base < 1 << 31).then_some(base)
}

impl Parts {
    /// `size` bytes in parts of `step`, none of them resident yet.
    fn new(size: u64, step: u64) -> Option<Parts> {
        let m = super::metal()?;
        let each: Vec<_> = (0..size).step_by(step as usize).map_while(|from| m.new_buffer_deferred(step.min(size - from) as usize)).map(|b| Part::new(&b)).collect();
        let gpu: Vec<u64> = each.iter().map(Part::gpu).collect();
        let base = parts_base(&gpu, step).filter(|_| each.len() as u64 == size.div_ceil(step));
        let Some(base) = base else {
            tracing::warn!("WINMAC_METAL_RT_POSITIONS_PARTS: {} parts made at {gpu:x?}: not usable, the pool is one buffer", each.len());
            for w in each {
                m.release(w.handle());
            }
            return None;
        };
        let opening = Mutex::new(vec![0; each.len()]);
        Some(Parts { size, step, each, base, opening })
    }

    /// The bytes of part `i`: a step, but for the last one where the pool is no whole number of them.
    fn len(&self, i: usize) -> u64 {
        self.step.min(self.size - i as u64 * self.step)
    }

    /// A new buffer for part `i`, whose old one went back to the system. The instances' dwords count from
    /// `base`, so it has to lie as near to that as the first ones did. False: none of a few did; the part stays as it is.
    fn renew(&self, m: &Metal, i: usize) -> bool {
        let mut far = Vec::new();
        let near = loop {
            let Some(b) = m.new_buffer_deferred(self.len(i) as usize) else { break None };
            if b.gpu >= self.base && parts_base(&[self.base, b.gpu], self.step).is_some() {
                break Some(b);
            }
            // (kept until one is found: the next one lies elsewhere)
            far.push(b.handle);
            if far.len() == 4 {
                tracing::warn!("metal rt: positions' pool: no buffer for part {} near {:#x}, the last one at {:#x}", i + 1, self.base, b.gpu);
                break None;
            }
        };
        for handle in far {
            m.release(handle);
        }
        near.map(|b| self.each[i].set(b.handle, b.gpu, b.cpu as u64)).is_some()
    }
}

impl Pool {
    /// Where the CPU sees the pool's byte `at`; a copy's bytes follow one another there, as it lies in one part.
    fn cpu(&self, at: u64) -> *mut u8 {
        assert!(at < self.size, "outside the positions' pool");
        match &self.memory {
            // SAFETY: inside the pool (checked).
            PoolMemory::Whole(b) => unsafe { b.at.add(at as usize) },
            PoolMemory::Parts(p) => (p.each[(at / p.step) as usize].cpu() + (at % p.step) as usize) as *mut u8,
        }
    }

    /// The GPU address the shaders are given, which the instances' dwords count from.
    fn gpu(&self) -> u64 {
        match &self.memory {
            PoolMemory::Whole(b) => b.gpu,
            PoolMemory::Parts(p) => p.base,
        }
    }

    /// The buffer the pool's byte `at` lies in, and where in it.
    fn place(&self, at: u64) -> (Handle, u64) {
        match &self.memory {
            PoolMemory::Whole(b) => (b.handle(), at),
            PoolMemory::Parts(p) => (p.each[(at / p.step) as usize].handle(), at % p.step),
        }
    }

    /// The pool's byte `at` as an instance's dword names it: its offset from [`Pool::gpu`].
    fn named(&self, at: u64) -> u32 {
        match &self.memory {
            PoolMemory::Whole(_) => at as u32,
            PoolMemory::Parts(p) => (p.each[(at / p.step) as usize].gpu() - p.base + at % p.step) as u32,
        }
    }

    /// What a run of the pool never lies across.
    fn step(&self) -> u64 {
        match &self.memory {
            PoolMemory::Whole(_) => u64::MAX,
            PoolMemory::Parts(p) => p.step,
        }
    }

    /// The next part made resident, unless the open ones have room for `len` bytes (another
    /// thread's work meanwhile). False: no part is left, or none can hold as much.
    fn open(&self, len: u64, why: &str) -> bool {
        let PoolMemory::Parts(parts) = &self.memory else { return false };
        let mut opening = parts.opening.lock().unwrap_or_else(|e| e.into_inner());
        let shut: Vec<usize> = {
            let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if s.free.0.values().any(|&l| l >= len) {
                return true;
            }
            (0..parts.each.len()).filter(|&i| !s.is_open(i)).collect()
        };
        let Some(m) = super::metal().filter(|_| len <= parts.step) else { return false };
        let started = Instant::now();
        // The lowest one that has its buffer or gets one again. What was in it does not matter.
        let Some(next) = shut.into_iter().find(|&i| opening[i] != GONE || parts.renew(m, i)) else { return false };
        opening[next] = 0;
        // Back only when it is: the title's lists being recorded now may write and read it.
        m.make_resident(parts.each[next].handle());
        let at = next as u64 * parts.step;
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.free.give_within(at, parts.step.min(self.size - at), parts.step);
        s.opened |= 1 << next;
        s.ahead = false;
        tracing::info!(
            "metal rt: positions' pool: part {} of {} resident ({why}) in {:.2} ms; {} open, {:.1} MiB in use",
            next + 1, parts.each.len(), started.elapsed().as_secs_f64() * 1e3, s.open(), s.used as f64 / f64::from(1u32 << 20)
        );
        true
    }
}

struct PoolState {
    free: Runs,
    /// The parts that are resident, a bit each; whether the next one is on its way.
    opened: u128,
    ahead: bool,
    /// The part nothing new goes into ([`tidy`]).
    closing: Option<Closing>,
    used: u64,
    most: u64,
    peak_end: u64,
    copies: u64,
    triangles: u64,
    refused: u64,
}

/// A part being let go: its free runs, kept apart from the pool's, and their bytes.
struct Closing {
    part: usize,
    held: Runs,
    bytes: u64,
}

impl PoolState {
    fn is_open(&self, part: usize) -> bool {
        self.opened & 1 << part != 0
    }

    fn open(&self) -> u64 {
        u64::from(self.opened.count_ones())
    }

    /// `len` bytes at `at` that nothing names any more.
    fn give(&mut self, at: u64, len: u64, step: u64) {
        match &mut self.closing {
            Some(c) if (at / step) as usize == c.part => {
                c.held.give_within(at, len, step);
                c.bytes += len;
            }
            _ => self.free.give_within(at, len, step),
        }
    }

    /// Nothing new goes into `part` from here on. False: it is not open, or one is being let go already.
    fn close(&mut self, part: usize, step: u64) -> bool {
        if self.closing.is_some() || !self.is_open(part) {
            return false;
        }
        let from = part as u64 * step;
        let held: BTreeMap<u64, u64> = self.free.0.range(from..from + step).map(|(&at, &len)| (at, len)).collect();
        self.free.0.retain(|at, _| !held.contains_key(at));
        self.closing = Some(Closing { part, bytes: held.values().sum(), held: Runs(held) });
        true
    }

    /// The part being let go stays after all.
    fn keep(&mut self) {
        if let Some(c) = self.closing.take() {
            self.free.0.extend(c.held.0);
        }
    }
}

/// `WINMAC_METAL_RT_POSITIONS_CLOSE=1`: a part of the pool nothing lies in goes back to the system ([`tidy`]).
fn closes() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_METAL_RT_POSITIONS_CLOSE"))
}

/// No copy: an instance's dword where its bottom level has none.
const NONE: u32 = u32::MAX;

/// A copy's bytes in the pool, free again when nothing holds it: the bottom level's record, the
/// top levels built over it, and through them the lists that trace them.
pub(crate) struct Range {
    at: u64,
    /// `at` as the shaders are given it ([`Pool::named`]).
    named: u32,
    len: u64,
    triangles: u64,
    /// Its bottom level was built again into the same Metal object since: a top level built
    /// before then still names this copy, and traces the object's new triangles.
    stale: std::sync::atomic::AtomicBool,
}

/// Why a hit may find no copy, counted on the CPU while the pool is on: instances that name a
/// built bottom level; of them with no copy, the bottom level a copy's (named at two
/// addresses), and not; then structure views bound to a built top level, those of them with a
/// copy gone stale among their instances' ([`Range::stale`]), and those stale copies.
static WITHOUT: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// Monotonic non-zero generation counter incremented whenever any [`Range::stale`] flag flips,
/// allowing [`Built::stale_memo`] to serve [`traced`] in `O(1)` (`1` `Acquire` load instead of
/// chasing `~2,000` `Arc<Range>` pointers `~41–60x/frame` across 8 recording threads).
static STALE_EPOCH: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

fn bump_stale_epoch() {
    let next = STALE_EPOCH.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
    if next == 0 {
        let _ = STALE_EPOCH.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Relaxed);
    }
}

fn cached_stale_count(memo: &AtomicU64, cur_epoch: u32, compute: impl FnOnce() -> u64) -> u64 {
    let packed = memo.load(Ordering::Acquire);
    if cur_epoch != 0 && ((packed >> 32) as u32) == cur_epoch {
        return packed & 0xffff_ffff;
    }
    let count = compute();
    if cur_epoch != 0 {
        memo.store(((cur_epoch as u64) << 32) | count.min(u32::MAX as u64), Ordering::Release);
    }
    count
}

/// Copies nothing holds any more, with the frame they were let go in: their bytes are free for
/// another copy only once the GPU has run a frame [`RESTING_FRAMES`] later ([`settle`]), as a Metal
/// object is released ([`super::memory::bury`]): an instance array the GPU still has may name them.
/// `WINMAC_METAL_RT_POOL_REST=0` gives them back at once, as until 8 December.
static RESTING: Mutex<Vec<(u64, u64, u64, u64)>> = Mutex::new(Vec::new());
const RESTING_FRAMES: u64 = 4;

fn rests() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("WINMAC_METAL_RT_POOL_REST").is_ok_and(|v| v.trim() == "0"))
}

fn give_back(p: &Pool, ranges: &[(u64, u64, u64, u64)]) {
    let mut s = p.state.lock().unwrap_or_else(|e| e.into_inner());
    for &(_, at, len, triangles) in ranges {
        s.give(at, len, p.step());
        s.used -= len;
        s.copies -= 1;
        s.triangles -= triangles;
    }
}

/// The resting copies whose frames have run go back to the free ones (once a present).
fn settle() {
    let Some(p) = pool() else { return };
    let finished = super::memory::finished_frame();
    let done: Vec<(u64, u64, u64, u64)> = {
        let mut resting = RESTING.lock().unwrap_or_else(|e| e.into_inner());
        let (done, wait) = resting.drain(..).partition(|r| r.0 + RESTING_FRAMES <= finished);
        *resting = wait;
        done
    };
    give_back(p, &done);
}

impl Drop for Range {
    fn drop(&mut self) {
        let Some(p) = pool() else { return };
        let it = (crate::frame::current(), self.at, self.len, self.triangles);
        if rests() && !cfg!(test) {
            RESTING.lock().unwrap_or_else(|e| e.into_inner()).push(it);
        } else {
            give_back(p, &[it]);
        }
    }
}

/// The pool's size asked for: `WINMAC_METAL_RT_POSITIONS_MB` (1 to 4095: an offset is a dword),
/// under `WINMAC_METAL_RT=1`; a test's ([`positions_for_test`]).
static POOL_MB: AtomicU64 = AtomicU64::new(u64::MAX);
static POOL: OnceLock<Option<Pool>> = OnceLock::new();

fn pool_mb() -> u64 {
    let mut mb = POOL_MB.load(Ordering::Relaxed);
    if mb == u64::MAX {
        mb = std::env::var("WINMAC_METAL_RT_POSITIONS_MB").ok().and_then(|v| v.trim().parse::<u64>().ok()).filter(|mb| (1..=4095).contains(mb)).unwrap_or(0);
        if !crate::mac_switches::metal_rt() {
            mb = 0;
        }
        POOL_MB.store(mb, Ordering::Relaxed);
    }
    mb
}

fn pool() -> Option<&'static Pool> {
    let mb = pool_mb();
    if mb == 0 {
        return None;
    }
    POOL.get_or_init(|| {
        let size = mb << 20;
        let made = (|| {
            // (a part has a bit of `PoolState::opened`)
            let step = if part_bytes() > 0 { part_bytes().max((size / 128).next_power_of_two()) } else { 0 };
            let parts = if step > 0 && step < size { Parts::new(size, step) } else { None };
            if let Some(p) = &parts {
                tracing::info!(
                    "WINMAC_METAL_RT_POSITIONS_PARTS={}: {} parts, GPU addresses from {:#x} to {:#x}, each resident once the copies need it",
                    step >> 20, p.each.len(), p.base, p.each.iter().map(Part::gpu).max().unwrap_or(0) + step
                );
            }
            let free = if parts.is_some() { BTreeMap::new() } else { BTreeMap::from([(0, size)]) };
            Some(Pool {
                memory: match parts {
                    Some(p) => PoolMemory::Parts(p),
                    None => PoolMemory::Whole(super::pages::Ours::new(size as usize)?),
                },
                counts: super::pages::Ours::new(1 << 16)?,
                size,
                state: Mutex::new(PoolState { free: Runs(free), opened: 0, ahead: false, closing: None, used: 0, most: 0, peak_end: 0, copies: 0, triangles: 0, refused: 0 }),
            })
        })();
        match &made {
            Some(_) => tracing::info!("WINMAC_METAL_RT_POSITIONS_MB={mb}: each bottom level built has a copy of its triangles' positions in a pool of {mb} MiB"),
            None => tracing::warn!("WINMAC_METAL_RT_POSITIONS_MB={mb}: the pool could not be made; no positions are copied"),
        }
        made
    })
    .as_ref()
}

/// Whether bottom levels get copies of their triangles' positions: a replacement whose views
/// declare `positions` is taken only then (`crate::shader_replace`).
pub(crate) fn positions_on() -> bool {
    pool().is_some()
}

/// The GPU addresses a replacement that declares positions is given at `u254 space1` (the pool)
/// and `u252 space1` (the ray counters).
pub(crate) fn positions_views() -> Option<(u64, u64)> {
    pool().map(|p| (p.gpu(), p.counts.gpu))
}

/// The pool on for the tests of this process, `mb` MiB (unless it was made already).
#[cfg(test)]
pub(crate) fn positions_for_test(mb: u64) -> bool {
    POOL_MB.store(mb, Ordering::Relaxed);
    let Some(p) = pool() else { return false };
    // With parts the first one is taken whole and kept, so the tests' copies lie in a later one,
    // whose buffer is not the one the shaders' address comes from.
    if let PoolMemory::Parts(parts) = &p.memory {
        static FULL: std::sync::Once = std::sync::Once::new();
        FULL.call_once(|| {
            assert!(p.open(1, "test"));
            assert_eq!(p.state.lock().unwrap().free.take(parts.step), Some(0));
        });
    }
    true
}

/// The pool's bytes at `at`, for a test that reads a copy.
#[cfg(test)]
pub(crate) fn positions_read(at: u64, dwords: usize) -> Vec<u32> {
    let p = pool().expect("the pool");
    assert!(at + 4 * dwords as u64 <= p.size);
    // SAFETY: inside the pool (checked); the test reads when the GPU is done.
    unsafe { std::slice::from_raw_parts(p.cpu(at).cast::<u32>(), dwords) }.to_vec()
}

/// A bottom level's copy range: reserves a disjoint `[at .. at + len)` slice in `pool`
/// (`None` without room, counted). Callers sort allocated ranges by ascending `at` before
/// calling [`record_copy_passes`] so consecutive `K_RT_POSITIONS` writes remain monotonic.
fn alloc_copy_range(pool: &Pool, p: &Placed) -> Option<Arc<Range>> {
    let geometries = p.words.len() as u64;
    let header = 4 * (geometries + 2);
    let len = (header + 36 * p.triangles).next_multiple_of(16);
    let at = {
        let mut s = pool.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut taken = s.free.take(len);
        while taken.is_none() && matches!(pool.memory, PoolMemory::Parts(_)) {
            if s.closing.is_some() {
                // The part being let go is needed after all.
                s.keep();
                taken = s.free.take(len);
                continue;
            }
            drop(s);
            let opened = pool.open(len, "needed now");
            s = pool.state.lock().unwrap_or_else(|e| e.into_inner());
            taken = s.free.take(len);
            if !opened {
                break;
            }
        }
        let Some(at) = taken else {
            s.refused += 1;
            return None;
        };
        s.used += len;
        s.most = s.most.max(s.used);
        s.peak_end = s.peak_end.max(at + len);
        s.copies += 1;
        s.triangles += p.triangles;
        if let PoolMemory::Parts(parts) = &pool.memory {
            open_ahead(parts, &mut s);
        }
        at
    };
    Some(Arc::new(Range { at, named: pool.named(at), len, triangles: p.triangles, stale: std::sync::atomic::AtomicBool::new(false) }))
}

/// The room left in the resident parts under which the next one is made resident on a thread of
/// its own, so that no recording thread waits for it.
const PART_AHEAD: u64 = 12 << 20;

/// Starts that thread when the room left is under [`PART_AHEAD`] (called with the pool's state
/// held, after a copy took its range).
fn open_ahead(parts: &Parts, s: &mut PoolState) {
    let held = s.closing.as_ref().map_or(0, |c| c.bytes);
    if s.ahead || (s.open() * parts.step).saturating_sub(s.used + held) >= PART_AHEAD {
        return;
    }
    if s.closing.is_some() {
        s.keep();
        return;
    }
    if s.open() >= parts.each.len() as u64 {
        return;
    }
    // A part's worth: nothing has as much room but a part no copy lies in.
    let want = parts.step;
    s.ahead = std::thread::Builder::new()
        .name("winmac-positions".into())
        .spawn(move || {
            if let Some(p) = pool() {
                p.open(want, "ahead");
                p.state.lock().unwrap_or_else(|e| e.into_inner()).ahead = false;
            }
        })
        .is_ok();
}

/// The layer's record of a Metal structure, by its name in [`MAP`].
pub(crate) struct Built {
    pub(crate) object: Arc<Object>,
    pub(crate) top: bool,
    /// A bottom level with no triangle: `object` is the stand-in's, and an instance of it is
    /// masked out.
    empty: bool,
    /// Named at two addresses (a copy's source and destination): a build at either makes a
    /// new object.
    shared: bool,
    /// `MTLAccelerationStructureUsage` it was sized with.
    usage: u64,
    /// A top level: its header, count, contributions and instance records.
    data: Option<Arc<Buffer>>,
    /// A top level: the bottom levels its instances name, alive while it is.
    #[allow(dead_code)]
    holds: Vec<Arc<Object>>,
    /// A top level's instances, a bottom level's triangles.
    #[allow(dead_code)]
    pub(crate) members: u64,
    /// A bottom level: its copy in the positions' pool.
    pub(crate) positions: Option<Arc<Range>>,
    /// A top level: the copies its instance array names, alive while it is.
    #[allow(dead_code)]
    ranges: Vec<Arc<Range>>,
    /// A top level under `WINMAC_METAL_RT_ORDERED`: the buffer of its Metal object, kept through
    /// builds in place, with the header, the contributions and the instance array of as many
    /// instances as the number beside it; each build copies its own into it on the list.
    side: Option<(Arc<Buffer>, usize)>,
    /// Ordered bottom-level geometry layouts and Metal's size query result. Never
    /// retain pointers to the call's buffers or treat a layout match as unchanged vertices.
    shape: Vec<[u64; 6]>,
    sizes: [u64; 3],
    /// Consecutive eligible updates, including scheduled full builds.
    updates: u32,
    /// A bottom level built to allow compaction: where its compacted size is written.
    compacted: Option<Arc<SizeSlot>>,
    /// `WINMAC_METAL_RT_REFIT_CACHE=1`: persistent decoded 16-bit index buffer retained across
    /// topology-invariant `PERFORM_UPDATE` refits.
    cached_ib: Option<Arc<CachedIndices>>,
    /// `WINMAC_METAL_RT_REFIT_CACHE=1`: fixed-layout recycled `positions' pool` slots for this
    /// refittable bottom level.
    refit_pool: Option<Arc<Mutex<RefitPool>>>,
    /// `WINMAC_METAL_RT_AUTO_COMPACT=1`: compacted replacement published after GPU retirement;
    /// never compacted again or overwritten in place.
    auto_compacted: bool,
    /// Packed `(stale_epoch_u32 << 32) | stale_count_u32` memo for `O(1)` `WITHOUT[3..5]` accounting.
    stale_memo: AtomicU64,
    /// `WINMAC_METAL_RT_SMALL_TLAS_SKIP=1`: byte-exact fingerprint of the last small TLAS build
    /// (`top && members <= SMALL_TLAS_SKIP_MAX`) for lossless dirty-skip across unchanged frames.
    small_tlas_fp: Option<SmallTlasFingerprint>,
    /// `WINMAC_METAL_RT_DIAG=1`: `(address, generation)` identity for `blas_diag`, inherited across
    /// refits, copies, and compacted copies (`(0, 0)` when diagnostics are off or for empty/TLAS).
    diag_key: (u64, u64),
    /// Object-bound monotonic generation for TLAS structures (`0` for non-TLAS); preserved across
    /// in-place rebuilds into the same standing `Object`, incremented on new `Object` allocation.
    tlas_gen: u64,
    /// `WINMAC_RT_TABLE_LATE`: a top level's instance table as the build has it.
    table: Option<late::Table>,
    /// The frame in which the list that builds it was handed to the GPU's queue; 0 before ([`tidy`]).
    handed: AtomicU64,
}

static TLAS_GEN_NEXT: AtomicU64 = AtomicU64::new(0);

#[inline]
fn next_tlas_gen() -> u64 {
    TLAS_GEN_NEXT.fetch_add(1, Ordering::Relaxed) + 1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TlasDiffClass {
    First = 0,
    Gap = 1,
    UsageDiff = 2,
    NewGen = 3,
    CountDiff = 4,
    HashDiff = 5,
    Unchanged = 6,
}

#[derive(Clone, Copy, Debug)]
struct TlasLastRecord {
    tlas_gen: u64,
    usage: u64,
    count: usize,
    hash: [u8; 32],
    evicted: bool,
}

#[derive(Clone, Copy, Debug)]
struct TlasBucketStats {
    attempts: u64,
    pre_skipped: u64,
    failed: u64,
    recorded: u64,
    classes: [u64; 7],
    min_n: u64,
    max_n: u64,
    sum_n: u64,
}

impl TlasBucketStats {
    const fn new() -> Self {
        Self {
            attempts: 0,
            pre_skipped: 0,
            failed: 0,
            recorded: 0,
            classes: [0; 7],
            min_n: u64::MAX,
            max_n: 0,
            sum_n: 0,
        }
    }

    fn note_size(&mut self, n: u64) {
        self.attempts += 1;
        if n < self.min_n {
            self.min_n = n;
        }
        if n > self.max_n {
            self.max_n = n;
        }
        self.sum_n += n;
    }

    fn display_min(&self) -> u64 {
        if self.attempts == 0 { 0 } else { self.min_n }
    }
}

#[inline]
fn tlas_size_bucket(n: usize) -> usize {
    match n {
        0..=16 => 0,
        17..=256 => 1,
        257..=2500 => 2,
        _ => 3,
    }
}

#[inline]
fn classify_tlas_recorded(
    prev: Option<&TlasLastRecord>,
    tlas_gen: u64,
    usage: u64,
    count: usize,
    hash: [u8; 32],
) -> TlasDiffClass {
    match prev {
        None => TlasDiffClass::First,
        Some(p) if p.evicted => TlasDiffClass::Gap,
        Some(p) if p.usage != usage => TlasDiffClass::UsageDiff,
        Some(p) if p.tlas_gen != tlas_gen => TlasDiffClass::NewGen,
        Some(p) if p.count != count => TlasDiffClass::CountDiff,
        Some(p) if p.hash != hash => TlasDiffClass::HashDiff,
        Some(_) => TlasDiffClass::Unchanged,
    }
}

/// Shared checksum helper used identically by BOTH `instances()` branches (`fast` and `fallback`).
#[inline]
fn tlas_diag_hash_instance(
    h: &mut blake3::Hasher,
    record: &Record,
    d13_28: u32,
    bottom_content_epoch: u64,
    copy_offset: u32,
) {
    let mut buf = [0u8; 88];
    for (k, &w) in record.transform.iter().enumerate() {
        buf[k * 4..k * 4 + 4].copy_from_slice(&w.to_le_bytes());
    }
    buf[48..52].copy_from_slice(&record.options.to_le_bytes());
    buf[52..56].copy_from_slice(&record.mask.to_le_bytes());
    buf[56..60].copy_from_slice(&record.table.to_le_bytes());
    buf[60..64].copy_from_slice(&record.user.to_le_bytes());
    buf[64..72].copy_from_slice(&record.bottom.to_le_bytes());
    buf[72..76].copy_from_slice(&d13_28.to_le_bytes());
    buf[76..84].copy_from_slice(&bottom_content_epoch.to_le_bytes());
    buf[84..88].copy_from_slice(&copy_offset.to_le_bytes());
    h.update(&buf);
}

struct TlasUnchangedDiag {
    per_dest: HashMap<u64, TlasLastRecord>,
    buckets: [TlasBucketStats; 4],
    base_loop_ns: u64,
    hash_pass_ns: u64,
    timed_instances: u64,
}

impl TlasUnchangedDiag {
    fn new() -> Self {
        Self {
            per_dest: HashMap::new(),
            buckets: [TlasBucketStats::new(); 4],
            base_loop_ns: 0,
            hash_pass_ns: 0,
            timed_instances: 0,
        }
    }

    fn note_evicted(&mut self, dest: u64) {
        if let Some(rec) = self.per_dest.get_mut(&dest) {
            rec.evicted = true;
        }
    }

    fn note_pre_skipped(&mut self, n: usize) {
        let b = &mut self.buckets[tlas_size_bucket(n)];
        b.note_size(n as u64);
        b.pre_skipped += 1;
    }

    fn note_failed(&mut self, n: usize) {
        let b = &mut self.buckets[tlas_size_bucket(n)];
        b.note_size(n as u64);
        b.failed += 1;
    }

    fn note_recorded(
        &mut self,
        dest: u64,
        tlas_gen: u64,
        usage: u64,
        count: usize,
        hash: [u8; 32],
        base_ns: u64,
        hash_ns: u64,
    ) -> TlasDiffClass {
        let class = classify_tlas_recorded(self.per_dest.get(&dest), tlas_gen, usage, count, hash);
        self.per_dest.insert(
            dest,
            TlasLastRecord { tlas_gen, usage, count, hash, evicted: false },
        );
        let b = &mut self.buckets[tlas_size_bucket(count)];
        b.note_size(count as u64);
        b.recorded += 1;
        b.classes[class as usize] += 1;
        self.base_loop_ns = self.base_loop_ns.saturating_add(base_ns);
        self.hash_pass_ns = self.hash_pass_ns.saturating_add(hash_ns);
        self.timed_instances = self.timed_instances.saturating_add(count as u64);
        class
    }
}

static TLAS_UNCHANGED_DIAG: Mutex<Option<TlasUnchangedDiag>> = Mutex::new(None);

fn tlas_diag_evict(dest: u64) {
    if !crate::mac_switches::metal_rt_tlas_unchanged_diag() {
        return;
    }
    let mut g = TLAS_UNCHANGED_DIAG.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(st) = g.as_mut() {
        st.note_evicted(dest);
    }
}

fn tlas_diag_evict_range(from: u64, to: u64) {
    if !crate::mac_switches::metal_rt_tlas_unchanged_diag() {
        return;
    }
    let mut g = TLAS_UNCHANGED_DIAG.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(st) = g.as_mut() {
        for (&dest, rec) in st.per_dest.iter_mut() {
            if dest >= from && dest < to {
                rec.evicted = true;
            }
        }
    }
}

fn tlas_diag_pre_skipped(n: usize) {
    if !crate::mac_switches::metal_rt_tlas_unchanged_diag() {
        return;
    }
    let mut g = TLAS_UNCHANGED_DIAG.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(TlasUnchangedDiag::new).note_pre_skipped(n);
}

fn tlas_diag_failed(n: usize) {
    if !crate::mac_switches::metal_rt_tlas_unchanged_diag() {
        return;
    }
    let mut g = TLAS_UNCHANGED_DIAG.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(TlasUnchangedDiag::new).note_failed(n);
}

fn tlas_diag_recorded(
    dest: u64,
    tlas_gen: u64,
    usage: u64,
    count: usize,
    hash: [u8; 32],
    base_ns: u64,
    hash_ns: u64,
) {
    let mut g = TLAS_UNCHANGED_DIAG.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(TlasUnchangedDiag::new)
        .note_recorded(dest, tlas_gen, usage, count, hash, base_ns, hash_ns);
}

/// Computes the exact checksum across all `n` resolved instances (paired pass
/// with its own `map_read()` lock wait, identical for both `fast` and `fallback` `instances()` paths).
fn tlas_diag_compute_hash_paired(
    job_instances: &[[u32; 16]],
    records: &[Record],
    array_offsets: &[u32],
    stand_id: u64,
) -> ([u8; 32], u64) {
    let t0 = Instant::now();
    let mut hasher = blake3::Hasher::new();
    {
        let map = map_read();
        for i in 0..job_instances.len() {
            let d = &job_instances[i];
            let rec = &records[i];
            let d13_28 = d[13] & 0x0FFF_FFFF;
            let epoch = if rec.bottom == stand_id || rec.mask == 0 {
                0
            } else {
                let bottom_va = u64::from(d[14]) | (u64::from(d[15]) << 32);
                match map.get(&bottom_va) {
                    Some(b) if !b.top && !b.empty && b.object.id == rec.bottom => {
                        b.object.content_epoch.load(Ordering::Acquire)
                    }
                    _ => 0,
                }
            };
            tlas_diag_hash_instance(&mut hasher, rec, d13_28, epoch, array_offsets[i]);
        }
    }
    let dt = t0.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64;
    (*hasher.finalize().as_bytes(), dt)
}

/// `WINMAC_RT_TOP_ROOM=<percent>` (0 unless set, at most 300): the room a top level's object and its own buffer get
/// beyond what the build that makes them needs. With none, every new highest count of instances makes a new object with
/// a new header, while the lists recorded earlier in that frame name the old header ([`traced`] is asked as a list is
/// recorded): their rays meet the last frame's instances in the last frame's order, and the title's programs then read
/// this frame's table by those numbers. One frame of hits in the wrong material's bin, which the title answers with
/// black: dark squares in reflections that fade over the next twenty frames (seen on 23 December, series B15).
fn top_room() -> u64 {
    static PERCENT: OnceLock<u64> = OnceLock::new();
    *PERCENT.get_or_init(|| {
        let percent = std::env::var("WINMAC_RT_TOP_ROOM").ok().and_then(|v| v.trim().parse::<u64>().ok()).map_or(0, |p| p.min(300));
        if percent > 0 {
            tracing::info!(percent, "WINMAC_RT_TOP_ROOM: a top level's object is made with this much room, so that more instances do not need a new one");
        }
        percent
    })
}

/// `n` with [`top_room`]'s room.
fn with_room(n: u64, percent: u64) -> u64 {
    n.saturating_add(n.saturating_mul(percent) / 100)
}

/// `WINMAC_RT_TOP_LEAST=<instances>` (off unless set, at most 16384; under [`top_room`]): every top level's object and
/// own buffer have room for this many instances, however few the build that makes them has; without it for some 300. The
/// share [`top_room`] adds is next to nothing for the small levels, which begin with one instance: on 23 December one of
/// them grew to 327 in the title's world and got a new object once in twelve minutes. No drive had shown it (62 at most).
fn top_least() -> u64 {
    static LEAST: OnceLock<u64> = OnceLock::new();
    *LEAST.get_or_init(|| {
        let least = std::env::var("WINMAC_RT_TOP_LEAST").ok().and_then(|v| v.trim().parse::<u64>().ok()).map_or(0, |n| n.min(16_384));
        if least > 0 {
            tracing::info!(least, "WINMAC_RT_TOP_LEAST: a top level's object is made for this many instances at least");
            if top_room() == 0 {
                tracing::warn!("WINMAC_RT_TOP_LEAST does nothing without WINMAC_RT_TOP_ROOM");
            }
        }
        least
    })
}

/// Bytes a top level's object is given for each of the least instances: 217 and a thousand once were measured.
const LEAST_BYTES: u64 = 224;

/// The size of a top level's new object, for a build that needs `needs` bytes: as it was with no room asked for, else
/// with the room and never under 64 KiB (some 300 instances): the small levels grow one instance at a time from one.
fn top_object_size(needs: u64, percent: u64) -> u64 {
    object_size(needs, percent, top_least())
}

fn object_size(needs: u64, percent: u64, least: u64) -> u64 {
    if percent == 0 { needs } else { with_room(needs, percent).max(64 << 10).max(LEAST_BYTES * least).next_multiple_of(256) }
}

/// The instances a top level's own buffer is made for, for a build of `n`: by the same rule, never under 320.
fn top_capacity(n: usize, percent: u64) -> usize {
    capacity_for(n, percent, top_least())
}

fn capacity_for(n: usize, percent: u64, least: u64) -> usize {
    let n = if percent == 0 { n } else { (with_room(n as u64, percent) as usize).max(320).max(least as usize) };
    n.max(1).next_multiple_of(64)
}

/// Where the instance array begins in a top level's own buffer of `capacity` instances
/// ([`Built::side`]): after the header and the contributions, which are where a build's are.
fn side_array_at(capacity: usize) -> usize {
    (CONTRIBUTIONS_AT + 4 * capacity).next_multiple_of(16)
}

impl Range {
    /// The copy's offset in the pool.
    #[cfg(test)]
    pub(crate) fn at(&self) -> u64 {
        self.at
    }
}

impl Built {
    /// A top level's header for a converted shader's structure slot: the GPU address of 64
    /// bytes, the top level's resource ID and the address of its contributions (one dword an
    /// instance). Stage 5 binds it ([`traced`]).
    pub(crate) fn header(&self) -> Option<u64> {
        match &self.side {
            Some((side, _)) => Some(side.gpu),
            None => self.data.as_ref().filter(|_| self.top).map(|d| d.gpu),
        }
    }

    /// A top level's instance array (`u<248+k> space1`): the GPU address of a dword an instance,
    /// the offset of its bottom level's copy in the positions' pool, or all ones.
    pub(crate) fn array(&self) -> Option<u64> {
        match &self.side {
            Some((side, capacity)) => Some(side.gpu + side_array_at(*capacity) as u64),
            None => self.data.as_ref().filter(|_| self.top).map(|d| d.gpu + array_at(self.members as usize) as u64),
        }
    }
}

/// What a list's commands name, kept until the list has run.
#[allow(dead_code)]
pub(crate) enum Kept {
    /// A structure the list traces, or reads (a copy's source).
    Built(Arc<Built>),
    /// A structure the list builds, refits or copies into.
    Building(Arc<Built>),
    Buffer(Arc<Buffer>),
}

/// `WINMAC_METAL_RT_STREAM_OPT=1` (off by default):
/// 1. Gate `K_RT_SIZE` (`writeCompactedAccelerationStructureSize`) under `WINMAC_METAL_RT=only`
///    to BLAS builds that set `ALLOW_COMPACTION` (`flags & 2`) or appear in this call's `asks`.
/// 2. Pair the `BTreeMap` of live structures with an O(1) Fx-hashed `HashMap` for per-instance
///    TLAS lookups (`structure()` and `instances()`), keeping `BTreeMap` for `end_range(from..to)`.
fn rt_stream_opt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_METAL_RT_STREAM_OPT"))
}

/// Pure policy check for whether a BLAS build needs a compacted-size query (`K_RT_SIZE`).
fn needs_compacted_size(
    refit: bool,
    flags: u32,
    compact_on: bool,
    metal_rt_only: bool,
    stream_opt: bool,
    in_asks: bool,
) -> bool {
    if refit {
        return false;
    }
    let allow_compact = flags & 2 != 0 && compact_on;
    if stream_opt {
        allow_compact || in_asks
    } else {
        allow_compact || metal_rt_only
    }
}

/// Zero-dependency Fx-style 64-bit integer hasher for GPU virtual address keys.
#[derive(Default)]
struct FxAddrHasher(u64);

impl Hasher for FxAddrHasher {
    #[inline]
    fn finish(&self) -> u64 {
        // The structures' addresses are multiples of 256: the low bits, which the maps go by, would always be 0.
        if top::folded() { self.0 ^ (self.0 >> 32) } else { self.0 }
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut buf = [0u8; 8];
            buf[..chunk.len()].copy_from_slice(chunk);
            self.write_u64(u64::from_le_bytes(buf));
        }
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

type BuildFxAddrHasher = BuildHasherDefault<FxAddrHasher>;

/// Structure address map: `BTreeMap` for `end_range(from..to)` evictions paired with an
/// optional O(1) `FxAddrHasher` `HashMap` mirror when `WINMAC_METAL_RT_STREAM_OPT=1`.
struct RtMap<V> {
    ordered: BTreeMap<u64, V>,
    fast: Option<HashMap<u64, V, BuildFxAddrHasher>>,
}

impl<V: Clone> RtMap<V> {
    const fn new() -> Self {
        Self { ordered: BTreeMap::new(), fast: None }
    }

    fn ensure_fast(&mut self, use_fast: bool) {
        if use_fast && self.fast.is_none() {
            let mut m = HashMap::with_capacity_and_hasher(self.ordered.len(), BuildFxAddrHasher::default());
            for (&k, v) in &self.ordered {
                m.insert(k, v.clone());
            }
            self.fast = Some(m);
        }
    }

    #[inline]
    fn len(&self) -> usize {
        self.ordered.len()
    }

    #[inline]
    fn get(&self, key: &u64) -> Option<&V> {
        match &self.fast {
            Some(m) => m.get(key),
            None => self.ordered.get(key),
        }
    }

    fn insert(&mut self, key: u64, value: V) -> Option<V> {
        self.ensure_fast(rt_stream_opt());
        if let Some(m) = &mut self.fast {
            m.insert(key, value.clone());
        }
        self.ordered.insert(key, value)
    }

    fn remove(&mut self, key: &u64) -> Option<V> {
        if let Some(m) = &mut self.fast {
            m.remove(key);
        }
        self.ordered.remove(key)
    }

    fn remove_range(&mut self, from: u64, to: u64) -> Vec<V> {
        let names: Vec<u64> = self.ordered.range(from..to).map(|(&a, _)| a).collect();
        let mut out = Vec::with_capacity(names.len());
        for a in names {
            if let Some(m) = &mut self.fast {
                m.remove(&a);
            }
            if let Some(v) = self.ordered.remove(&a) {
                out.push(v);
            }
        }
        out
    }
}

/// The Metal structures by name: the title address the console's structure is built at.
static MAP: RwLock<RtMap<Arc<Built>>> = RwLock::new(RtMap::new());

fn map() -> std::sync::RwLockWriteGuard<'static, RtMap<Arc<Built>>> {
    MAP.write().unwrap_or_else(|e| e.into_inner())
}

fn map_read() -> std::sync::RwLockReadGuard<'static, RtMap<Arc<Built>>> {
    MAP.read().unwrap_or_else(|e| e.into_inner())
}

/// Inserts `built` at `dest` in [`MAP`] and drops any displaced `Arc<Built>` strictly outside
/// the `MAP.write()` lock so `Object` / `Range` / `Buffer` / `SizeSlot` destructors never run
/// while blocking concurrent RT readers or builders.
fn map_insert(dest: u64, built: Arc<Built>) {
    let displaced = { map().insert(dest, built) };
    drop(displaced);
}

/// The structure named `at`.
pub(crate) fn structure(at: u64) -> Option<Arc<Built>> {
    map_read().get(&at).cloned()
}

/// The structure named `at` ends: a build there was refused, so what stood there is not what
/// The title has there now.
pub(crate) fn ended(at: u64) {
    let removed = { map().remove(&at) };
    if removed.is_some() {
        count(C_ENDED, 1);
    }
    if let Some(ref b) = removed && b.top {
        tlas_diag_evict(at);
    }
    if rt_diag_on()
        && let Some(ref b) = removed
        && !b.top
        && !b.empty
    {
        let key = if b.diag_key != (0, 0) { b.diag_key } else { (at, 0) };
        diag_mark_ended(key);
    }
    drop(removed);
}

/// The blocks of structure memory the title's allocator made (`crate::bvh::structure_block`):
/// address to bytes.
static BLOCKS: Mutex<BTreeMap<u64, u64>> = Mutex::new(BTreeMap::new());

/// `WINMAC_METAL_RT_FREE`, since the start: the title's frees seen; structures ended by a free
/// of a range of the title's arena, by a free of a whole block, by a free of an address that is
/// neither, and with streamed memory taken back; frees at which nothing was named.
static FREED: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

pub(crate) fn block(at: u64, size: u64) {
    if at != 0 {
        BLOCKS.lock().unwrap_or_else(|e| e.into_inner()).insert(at, size);
    }
}

/// The structures named in `[from, to)` end; how many. What they held is let go with no lock of
/// this module held (an object's release and a copy's range take other locks).
fn end_range(from: u64, to: u64) -> u64 {
    let gone: Vec<Arc<Built>> = { map().remove_range(from, to) };
    let n = gone.len() as u64;
    count(C_ENDED, n);
    if gone.iter().any(|b| b.top) {
        tlas_diag_evict_range(from, to);
    }
    if rt_diag_on() {
        diag_mark_ended_range(&gone, from, to);
    }
    drop(gone);
    n
}

/// `rt::freed`: the title gives the structure memory at `at` back. A range its
/// arena handed out: the structure named there ends. A block of its allocator's: every
/// structure named in it ends (the arena's block has the address of the arena's first range:
/// the arena's size entry tells them apart, 0 for its base when nothing is handed out there).
/// Any other address: the structure named at it ends. The memory is the
/// title's in every case and its own function runs after this.
pub(crate) fn freed(at: u64) {
    if at == 0 {
        return;
    }
    FREED[0].fetch_add(1, Ordering::Relaxed);
    // The title's arena first: its entries take a lock of the title's, none of ours held.
    let handed = if crate::bvh::in_arena(at) { crate::bvh::handed_out(at) } else { 0 };
    let (ended, kind) = if handed != 0 {
        (end_range(at, at + handed), 1)
    } else {
        let block = BLOCKS.lock().unwrap_or_else(|e| e.into_inner()).remove(&at);
        match block {
            Some(len) => (end_range(at, at + len.max(1)), 2),
            None => (end_range(at, at + 1), 3),
        }
    };
    FREED[kind].fetch_add(ended, Ordering::Relaxed);
    if ended == 0 {
        FREED[5].fetch_add(1, Ordering::Relaxed);
    }
}

/// `rt::released`: the streaming allocator takes back `[at, at + len)` of its arena
/// (`crate::pager`, a block or a small page's slots): the structures named in it end. On the
/// console a prebuilt (rehydrated) structure is bytes of its resource's memory and goes with
/// it; the title frees none. Called under the pager's locks: this module's are taken one at a
/// time and no pager lock is taken under them.
pub(crate) fn released(at: usize, len: usize) {
    if len == 0 || !crate::mac_switches::metal_rt_free() {
        return;
    }
    let ended = end_range(at as u64, at as u64 + len as u64);
    FREED[4].fetch_add(ended, Ordering::Relaxed);
}

/// The title copied the structure named `source` to `dest`: both name one Metal structure
/// from here on, until either is built at again.
pub(crate) fn copied(list: usize, dest: u64, source: u64, compact: bool) {
    // Stage 3 (`WINMAC_METAL_RT_COPY`): a bottom level's copy is a structure of its own.
    if copy_on()
        && let Some(m) = super::metal()
        && structure(source).is_some_and(|from| !from.top && !from.empty)
    {
        let mut done = false;
        crate::list::metal::structures(list as crate::object::This, |stream| {
            let kept = copy_into(m, stream, dest, source, compact);
            done = !kept.is_empty();
            kept
        });
        if done {
            return;
        }
    }
    let (displaced_src, displaced_dst, from) = {
        let mut m = map();
        let Some(from) = m.get(&source).cloned() else {
            let old = m.remove(&dest);
            drop(m);
            count(C_COPY_WITHOUT, 1);
            if old.is_some() {
                count(C_ENDED, 1);
            }
            if old.as_ref().is_some_and(|b| b.top) {
                tlas_diag_evict(dest);
            }
            drop(old);
            return;
        };
        let shared = || {
            Arc::new(Built {
                object: from.object.clone(),
                top: from.top,
                empty: from.empty,
                shared: true,
                usage: from.usage,
                data: from.data.clone(),
                holds: from.holds.clone(),
                members: from.members,
                positions: from.positions.clone(),
                ranges: from.ranges.clone(),
                side: from.side.clone(),
                shape: from.shape.clone(),
                sizes: from.sizes,
                updates: from.updates,
                compacted: from.compacted.clone(),
                cached_ib: None,
                refit_pool: None,
                auto_compacted: from.auto_compacted,
                stale_memo: AtomicU64::new(0),
                handed: AtomicU64::new(0),
                small_tlas_fp: None,
                diag_key: from.diag_key,
                tlas_gen: if from.top { next_tlas_gen() } else { 0 },
                table: None,
            })
        };
        let d_src = if !from.shared { m.insert(source, shared()) } else { None };
        if from.top && copy_on() {
            STAGE3[6].fetch_add(1, Ordering::Relaxed);
        }
        let d_dst = m.insert(dest, shared());
        (d_src, d_dst, from)
    };
    if displaced_src.as_ref().is_some_and(|b| b.top) {
        tlas_diag_evict(source);
    }
    if displaced_dst.as_ref().is_some_and(|b| b.top) || from.top {
        tlas_diag_evict(dest);
    }
    count(C_COPIES, 1);
    drop((displaced_src, displaced_dst, from));
}

/// `MTLAttributeFormat` of a vertex format the builder takes, by DXGI number: the float,
/// half and normalised formats of two, three and four components Metal's builder accepts.
/// Format 16 is the console's quantised position, never given to Metal as it is.
fn attribute(format: u32) -> Option<u64> {
    Some(match format {
        6 => 30,  // R32G32B32_FLOAT: Float3
        24 => 41, // R10G10B10A2_UNORM: UInt1010102Normalized
        10 => 27, // R16G16B16A16_FLOAT: Half4
        34 => 25, // R16G16_FLOAT: Half2
        13 => 24, // R16G16B16A16_SNORM: Short4Normalized
        37 => 22, // R16G16_SNORM: Short2Normalized
        11 => 21, // R16G16B16A16_UNORM: UShort4Normalized
        35 => 19, // R16G16_UNORM: UShort2Normalized
        28 => 9,  // R8G8B8A8_UNORM: UChar4Normalized
        31 => 12, // R8G8B8A8_SNORM: Char4Normalized
        49 => 7,  // R8G8_UNORM: UChar2Normalized
        51 => 10, // R8G8_SNORM: Char2Normalized
        _ => return None,
    })
}

/// `MTLAttributeFormatFloat3`.
const FLOAT3: u64 = 30;

// The same policy must reach the size query, the build and size-reuse checks.
fn intersection_mode() -> u32 {
    static MODE: OnceLock<u32> = OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("WINMAC_METAL_RT_INTERSECTION").as_deref() {
        Ok("1") => 1,
        Ok("both") => 2,
        _ => 0,
    })
}

fn static_usage(flags: u32, top: bool, mode: u32) -> u64 {
    // PREFER_FAST_TRACE (4) may occur together with ALLOW_COMPACTION (2)
    // and MINIMIZE_MEMORY (16). Neither hint is set in the original path.
    // Restrict both experiments to static geometry that requests fast trace.
    if top || mode == 0 {
        return 0;
    }
    match flags {
        4 | 6 => 16,
        20 | 22 if mode == 2 => 16 | 32,
        20 | 22 => 16,
        _ => 0,
    }
}

fn count_flags() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("WINMAC_RT_FLAGS").as_deref() == Ok("1"))
}
static BUILD_COUNTS: [AtomicU64; 64] = [const { AtomicU64::new(0) }; 64];
static TRI_COUNTS: [AtomicU64; 64] = [const { AtomicU64::new(0) }; 64];

/// PreferFastBuild (2), Refit (1), PreferFastIntersection (16), MinimizeMemory (32).
fn usage(flags: u32, top: bool) -> u64 {
    let hint = static_usage(flags, top, intersection_mode());
    if hint != 0 {
        return hint;
    }
    (if flags & 8 != 0 { 2 } else { 0 }) | u64::from(!top && flags & 1 != 0 && refit_on())
}

thread_local! {
    /// Stage 3's switches as a test sets them for its own thread (bit 0 refit, 1 copy, 2 compact, 3 force refresh).
    static TEST_SWITCHES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn switches_for_test(bits: u64) {
    TEST_SWITCHES.with(|s| s.set(bits));
}

/// Stage 3's counts, for a test ([`STAGE3`]).
#[cfg(test)]
pub(crate) fn stage3() -> [u64; 7] {
    std::array::from_fn(|i| STAGE3[i].load(Ordering::Relaxed))
}

/// The structures named in a range end, for a test, as a free ends them.
#[cfg(test)]
pub(crate) fn end_for_test(from: u64, to: u64) -> u64 {
    end_range(from, to)
}

fn test_switch(bit: u64) -> bool {
    cfg!(test) && TEST_SWITCHES.with(|s| s.get()) & bit != 0
}

pub(crate) fn refit_on() -> bool {
    test_switch(1) || crate::mac_switches::metal_rt_refit()
}

fn copy_on() -> bool {
    test_switch(2) || crate::mac_switches::metal_rt_copy()
}

fn compact_on() -> bool {
    test_switch(4) || crate::mac_switches::metal_rt_compact()
}

/// `WINMAC_METAL_RT_REFIT_CACHE=1` (off by default):
/// 1. Retain decoded 16-bit index buffers for `ALLOW_UPDATE` (`usage & 1`) bottom-level structures
///    with packed format-53 index buffers and reuse them across topology-invariant `PERFORM_UPDATE`
///    (`flags & 0x20`) refits once wrap identity, address, byte length, counts, swap flag, and
///    packed 12-byte header match — eliding ~250–320 `K_RT_DECODE` GPU dispatches/frame in city scenes.
/// 2. Recycle fixed-layout `positions' pool` ranges per refittable BLAS once all prior BLAS/TLAS
///    records and in-flight GPU command lists referencing a slot have completed (`Arc::strong_count == 1`),
///    eliminating global `PoolState` free-list fragmentation and 4-frame `RESTING` bloat.
fn refit_cache_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    test_switch(16)
        || *ON.get_or_init(|| {
            let on = crate::switch::on("WINMAC_METAL_RT_REFIT_CACHE");
            if on {
                tracing::info!(
                    "WINMAC_METAL_RT_REFIT_CACHE=1: topology-invariant BLAS refits reuse cached decoded 16-bit index buffers and recycled positions-pool slots"
                );
            }
            on
        })
}

/// Telemetry for `WINMAC_METAL_RT_REFIT_CACHE=1`:
/// [0] format-53 `K_RT_DECODE` passes skipped by reusing cached 16-bit index buffers,
/// [1] refit `positions' pool` writes served from recycled per-BLAS slots.
static REFIT_CACHE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// `WINMAC_METAL_RT_AUTO_COMPACT=1` (off by default):
/// Opportunistically compacts completed static (`flags & 1 == 0`, `usage & 1 == 0`) bottom-level
/// structures (such as a city's ~2,000 static buildings, which come from the disk already
/// compact, so that the title never issues `CopyRaytracingAccelerationStructure(COMPACT)`
/// for them) in two GPU-safe, driving-throttled phases:
/// - Phase 1 (capped at `<= 2` BLASes/frame ahead of TLAS builds): once the original build + `K_RT_SIZE`
///   segment has matured for `>= 120` finished frames (~4.0 s at 30 FPS, filtering out ephemeral
///   drive-by BLASes evicted during fast driving) and saves >= 25% (>= 1 KiB), records up to `2`
///   `K_RT_COPY(compact=true)` commands on frames where total new (non-refit) BLAS builds `<= 4`
///   and smoothed frame wall time `<= 42 ms` (pausing completely whenever new BLAS builds `> 4`).
/// - Phase 2 (0 GPU cost): once the `K_RT_COPY` segment itself has retired (`submitted_frame + 2 <= finished_frame()`),
///   atomically swaps `MAP[dest]` via `Arc::ptr_eq` compare-and-swap so no recording thread can
///   ever bind an unbuilt compacted BLAS and prior TLASes/lists retain the old `Object` via `holds`/`bury`.
fn auto_compact_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    test_switch(32)
        || *ON.get_or_init(|| {
            let on = crate::switch::on("WINMAC_METAL_RT_AUTO_COMPACT");
            if on {
                tracing::info!(
                    cap = auto_compact_cap(),
                    idle_frames = auto_compact_idle_frames(),
                    max_new_blas = AUTO_COMPACT_MAX_NEW_BLAS_PER_FRAME,
                    "WINMAC_METAL_RT_AUTO_COMPACT=1: completed static BLASes are compacted (<=2/frame, >=120-frame idle maturity, paused when new BLAS builds > 4/frame)"
                );
            }
            on
        })
}

fn auto_compact_cap() -> usize {
    static CAP: OnceLock<usize> = OnceLock::new();
    *CAP.get_or_init(|| {
        std::env::var("WINMAC_METAL_RT_AUTO_COMPACT_CAP")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .map_or(AUTO_COMPACT_DEFAULT_CAP, |n| n.clamp(1, AUTO_COMPACT_MAX_CAP))
    })
}

fn auto_compact_idle_frames() -> u64 {
    static IDLE: OnceLock<u64> = OnceLock::new();
    *IDLE.get_or_init(|| {
        std::env::var("WINMAC_METAL_RT_AUTO_COMPACT_IDLE_FRAMES")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map_or(AUTO_COMPACT_IDLE_FRAMES, |n| n.clamp(2, 3_600))
    })
}

const AUTO_COMPACT_MIN_BYTES: u64 = 4096;
const AUTO_COMPACT_MIN_SAVE_BYTES: u64 = 1024;
const AUTO_COMPACT_DEFAULT_CAP: usize = 2;
const AUTO_COMPACT_MAX_CAP: usize = 8;
const AUTO_COMPACT_MAX_NEW_BLAS_PER_FRAME: u64 = 4;
const AUTO_COMPACT_QUEUE_CAP: usize = 16_384;
const AUTO_COMPACT_SCAN_CAP: usize = 64;
const AUTO_COMPACT_UNMATURED_STREAK_CAP: usize = 8;
/// Default idle residency maturity window (in finished GPU frames) before compacting a static BLAS
/// in Phase 1: 120 frames (~4.0 s at 30 FPS) ensures ephemeral drive-by BLASes expire at 0 GPU cost.
const AUTO_COMPACT_IDLE_FRAMES: u64 = 120;
/// GPU retirement window (in finished GPU frames) before publishing a staged `K_RT_COPY` in Phase 2.
const AUTO_COMPACT_PUBLISH_FRAMES: u64 = 2;
const AUTO_COMPACT_CRIT_BVH_BYTES: u64 = 512 << 20;

/// Telemetry for `WINMAC_METAL_RT_AUTO_COMPACT=1`:
/// [0] compacted static BLASes published into `MAP`,
/// [1] bytes saved (`old.size - new.size`),
/// [2] staged compactions superseded because `dest` changed or ended before Phase 2 swap,
/// [3] frames where Phase 1 paused compaction due to `> 4` new BLAS builds or `> 42 ms` frame load.
static AUTO_COMPACT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Smoothed wall-clock frame duration (ns, updated once per present in [`tick`]) and lock-free
/// packed `(frame_lo48 << 16) | new_blas_count_u16` tally across all recording threads.
static AUTO_COMPACT_FRAME_NS: AtomicU64 = AtomicU64::new(0);
static AUTO_COMPACT_FRAME_BUILDS: AtomicU64 = AtomicU64::new(0);

fn note_new_blas_builds_on_frame(now_frame: u64, add: u64) -> u64 {
    let want_tag = now_frame & 0xFFFF_FFFF_FFFF;
    let mut prev = AUTO_COMPACT_FRAME_BUILDS.load(Ordering::Relaxed);
    loop {
        let base = if (prev >> 16) == want_tag { prev & 0xFFFF } else { 0 };
        let next_cnt = base.saturating_add(add).min(0xFFFF);
        let next = (want_tag << 16) | next_cnt;
        match AUTO_COMPACT_FRAME_BUILDS.compare_exchange_weak(
            prev,
            next,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => return next_cnt,
            Err(actual) => prev = actual,
        }
    }
}

fn new_blas_builds_on_frame(now_frame: u64) -> u64 {
    let want_tag = now_frame & 0xFFFF_FFFF_FFFF;
    let cur = AUTO_COMPACT_FRAME_BUILDS.load(Ordering::Relaxed);
    if (cur >> 16) == want_tag { cur & 0xFFFF } else { 0 }
}

struct AutoCompactState {
    pending: VecDeque<(u64, std::sync::Weak<Built>)>,
    inflight: VecDeque<(u64, std::sync::Weak<Built>, Arc<Built>)>,
    last_batch_frame: u64,
}

static AUTO_COMPACT_STATE: Mutex<AutoCompactState> = Mutex::new(AutoCompactState {
    pending: VecDeque::new(),
    inflight: VecDeque::new(),
    last_batch_frame: u64::MAX,
});

/// Pure per-frame compaction budget (`0..=user_cap`, default `user_cap = 2`):
/// - Hard pause (`0`/frame) whenever `new_blas_builds_this_frame > 4` (any active streaming / driving / combat burst).
/// - When `new_blas_builds_this_frame <= 4` and `frame_ns > 42 ms`: `0`/frame while live BVH `< 512 MiB`,
///   or `1`/frame emergency relief at `>= 512 MiB`.
/// - Otherwise: `user_cap` (`<= 2` BLASes/frame by default).
fn auto_compact_frame_budget(
    frame_ns: u64,
    new_blas_builds_this_frame: u64,
    live_bvh_bytes: u64,
    user_cap: usize,
) -> usize {
    if new_blas_builds_this_frame > AUTO_COMPACT_MAX_NEW_BLAS_PER_FRAME {
        return 0;
    }
    if frame_ns > 42_000_000 {
        return if live_bvh_bytes >= AUTO_COMPACT_CRIT_BVH_BYTES {
            1.min(user_cap)
        } else {
            0
        };
    }
    user_cap
}

/// Pure eligibility check for queueing a newly built BLAS for background auto-compaction.
fn is_auto_compact_candidate(
    auto_compact: bool,
    top: bool,
    refit: bool,
    flags: u32,
    usage: u64,
    compact_on: bool,
    size: u64,
) -> bool {
    auto_compact
        && !top
        && !refit
        && (flags & 1 == 0)
        && (usage & 1 == 0)
        && !(flags & 2 != 0 && compact_on)
        && size >= AUTO_COMPACT_MIN_BYTES
}

/// Pure readiness and profitability check for a queued static BLAS:
/// - `Err(())`: build / `K_RT_SIZE` has not yet reached `idle_frames` finished GPU frames (keep in queue).
/// - `Ok(None)`: matured, but compacted size is 0 or saves < 25% / < 1 KiB (drop from queue).
/// - `Ok(Some(aligned))`: ready to compact into `aligned` bytes.
fn evaluate_auto_compact(
    submitted: bool,
    submitted_frame: u64,
    finished_frame: u64,
    idle_frames: u64,
    enforce_cooldown: bool,
    raw_compacted: u64,
    original_size: u64,
) -> Result<Option<u64>, ()> {
    if !submitted {
        return Err(());
    }
    if enforce_cooldown
        && (submitted_frame == 0
            || submitted_frame.saturating_add(idle_frames) > finished_frame)
    {
        return Err(());
    }
    if raw_compacted == 0 {
        return if enforce_cooldown { Ok(None) } else { Err(()) };
    }
    let aligned = raw_compacted.next_multiple_of(16);
    if aligned.saturating_add(AUTO_COMPACT_MIN_SAVE_BYTES) <= original_size
        && aligned.saturating_mul(4) <= original_size.saturating_mul(3)
    {
        Ok(Some(aligned))
    } else {
        Ok(None)
    }
}

fn enqueue_auto_compact(dest: u64, built: &Arc<Built>) {
    let mut st = AUTO_COMPACT_STATE.lock().unwrap_or_else(|e| e.into_inner());
    if st.pending.len() >= AUTO_COMPACT_QUEUE_CAP {
        st.pending.pop_front();
    }
    st.pending.push_back((dest, Arc::downgrade(built)));
}

/// `WINMAC_METAL_RT_AS_OPT=1` (off by default): enables three lossless Metal 4 RT scheduling
/// optimizations: (1) defers `stream.rt_size()` queries until after the BLAS loop (preventing
/// per-BLAS `m4_as_seen` AS-stage serialization); (2) sorts `K_RT_POSITIONS` writes by ascending
/// `range.at` (preserving `start >= run->end` in `rt_continue()`); (3) tunes `RefitPool` to
/// `cooldown=2` frames (after `Arc::strong_count == 1`) and `12` slots.
fn rt_as_opt() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_RT_AS_OPT");
        if on {
            tracing::info!(
                "WINMAC_METAL_RT_AS_OPT=1: deferred rt_size + monotonic K_RT_POSITIONS sort + RefitPool(cooldown=2, max=12) enabled"
            );
        }
        on
    })
}

/// `[sizes_deferred, pos_sorted]` telemetry for `WINMAC_METAL_RT_AS_OPT=1`.
static RT_AS_OPT_STATS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// `WINMAC_METAL_RT_TOP_BATCH=1` (off by default): hoists per-TLAS `side` buffer
/// `K_COPY` commands (`CONTRIBUTIONS_AT` + instance array) ahead of consecutive
/// disjoint `K_BUILD_TOP` commands inside [`record_jobs`] so Metal 4's `K_BUILD_TOP`
/// handler (`m4_rt_as_conc_n`) can overlap independent TLAS builds concurrently
/// instead of draining on every interleaved `Copy -> BuildTop -> Copy` transition.
fn rt_top_batch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_RT_TOP_BATCH");
        if on {
            tracing::info!(
                "WINMAC_METAL_RT_TOP_BATCH=1: hoisting TLAS side-buffer copies ahead of concurrent K_BUILD_TOP wave"
            );
        }
        on
    })
}

/// `[hoisted_batches, tops_overlapped, single_top_flushes]` telemetry for `WINMAC_METAL_RT_TOP_BATCH=1`.
static RT_TOP_BATCH_STATS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// `WINMAC_M4_RT_V6` (default ON; `=0` disables for ABBA): defers `RT_ORDERED` `side` buffer
/// `K_COPY` blits until AFTER the concurrent `K_BUILD_TOP` wave so Metal 4's `ce4` overlaps
/// `5x K_BUILD_TOP || 10x K_COPY` without a `Blit -> AS` stall, and enables deterministic
/// `(usage, count)` TLAS size memoization across `prebuild_sizes` and `record_jobs_with_asks`.
fn rt_v6_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = matches!(
            std::env::var("WINMAC_M4_RT_V6").ok().as_deref().map(str::trim),
            Some("1" | "on" | "true" | "yes")
        );
        if on {
            tracing::info!(
                "WINMAC_M4_RT_V6=1: post-TLAS parallel side-copy ordering + deterministic TLAS size cache active"
            );
        }
        on
    })
}

const MAX_TLAS_SIZE_CACHE_ENTRIES: usize = 1024;
static TLAS_SIZE_CACHE: Mutex<Option<HashMap<(u64, u64), [u64; 3]>>> = Mutex::new(None);

/// Maximum instance count eligible for `WINMAC_METAL_RT_SMALL_TLAS_SKIP=1` byte-exact dirty-skip.
const SMALL_TLAS_SKIP_MAX: usize = 16;

/// `WINMAC_METAL_RT_SMALL_TLAS_SKIP=1` (off by default):
/// 1. Byte-exact dirty-skip for small static TLASes (`job.top && n <= 16`) when `(usage, n,
///    records, contributions, array, [(blas_id, blas_handle, blas_epoch, blas_updates)...])`
///    matches the already-submitted standing `Built`, skipping `Buffer::new_transient`,
///    `K_BUILD_TOP`, and `side` `K_COPY`s with 0-bit loss.
/// 2. Enables the CPU-only `(usage, count)` `TLAS_SIZE_CACHE` even when `WINMAC_M4_RT_V6=0`.
fn small_tlas_skip_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_RT_SMALL_TLAS_SKIP");
        if on {
            tracing::info!(
                max_instances = SMALL_TLAS_SKIP_MAX,
                "WINMAC_METAL_RT_SMALL_TLAS_SKIP=1: byte-exact small-TLAS dirty-skip and CPU-only TLAS size cache enabled"
            );
        }
        on
    })
}

/// `[skipped, checked]` telemetry for `WINMAC_METAL_RT_SMALL_TLAS_SKIP=1`.
static SMALL_TLAS_SKIP_STATS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SmallTlasEntry {
    raw: [u32; 16],
    bottom_id: u64,
    bottom_handle: Handle,
    bottom_epoch: u64,
    bottom_updates: u32,
    mask: u32,
    copy: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SmallTlasFingerprint {
    hash: [u64; 2],
    usage: u64,
    entries: Vec<SmallTlasEntry>,
}

#[inline]
fn fp_mix(mut h0: u64, mut h1: u64, word: u64) -> (u64, u64) {
    h0 = (h0 ^ word).wrapping_mul(0x0000_0100_0000_01b3);
    h0 ^= h0 >> 29;
    h1 = (h1 ^ word.rotate_left(17)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h1 ^= h1 >> 31;
    (h0, h1)
}

fn compute_small_tlas_fingerprint_with(
    usage: u64,
    instances: &[[u32; 16]],
    stand_id: u64,
    mut lookup: impl FnMut(u64) -> Option<(u64, Handle, u64, u32, u32)>,
) -> SmallTlasFingerprint {
    let mut h0 = 0xcbf2_9ce4_8422_2325u64;
    let mut h1 = 0x8422_2325_cbf2_9ce4u64;
    (h0, h1) = fp_mix(h0, h1, usage);
    (h0, h1) = fp_mix(h0, h1, instances.len() as u64);
    let mut entries = Vec::with_capacity(instances.len());
    for d in instances {
        let bottom = u64::from(d[14]) | (u64::from(d[15]) << 32);
        let (bottom_id, bottom_handle, bottom_epoch, bottom_updates, mask, copy) = match bottom {
            0 => (stand_id, 0, 0, 0, 0, NONE),
            at => match lookup(at) {
                Some((id, handle, epoch, updates, copy)) => (id, handle, epoch, updates, d[12] >> 24, copy),
                None => (stand_id, 0, 0, 0, 0, NONE),
            },
        };
        for pair in d.chunks_exact(2) {
            let w = u64::from(pair[0]) | (u64::from(pair[1]) << 32);
            (h0, h1) = fp_mix(h0, h1, w);
        }
        (h0, h1) = fp_mix(h0, h1, bottom_id);
        (h0, h1) = fp_mix(h0, h1, bottom_handle);
        (h0, h1) = fp_mix(h0, h1, bottom_epoch);
        (h0, h1) = fp_mix(h0, h1, (u64::from(bottom_updates) << 32) | u64::from(mask));
        (h0, h1) = fp_mix(h0, h1, u64::from(copy));
        entries.push(SmallTlasEntry {
            raw: *d,
            bottom_id,
            bottom_handle,
            bottom_epoch,
            bottom_updates,
            mask,
            copy,
        });
    }
    SmallTlasFingerprint { hash: [h0, h1], usage, entries }
}

fn compute_small_tlas_fingerprint(
    usage: u64,
    instances: &[[u32; 16]],
    stand_id: u64,
    map: &RtMap<Arc<Built>>,
) -> SmallTlasFingerprint {
    compute_small_tlas_fingerprint_with(usage, instances, stand_id, |at| {
        let b = map.get(&at)?;
        if b.top || b.empty {
            return None;
        }
        Some((
            b.object.id,
            b.object.handle,
            b.object.content_epoch.load(Ordering::Acquire),
            b.updates,
            b.positions.as_ref().map_or(NONE, |r| r.named),
        ))
    })
}

fn tlas_size_lookup(usage: u64, count: u64) -> Option<[u64; 3]> {
    let guard = TLAS_SIZE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_ref().and_then(|m| m.get(&(usage, count)).copied())
}

fn tlas_size_store(usage: u64, count: u64, sizes: [u64; 3]) {
    if sizes[0] == 0 {
        return;
    }
    let mut guard = TLAS_SIZE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(|| HashMap::with_capacity(64));
    if map.len() >= MAX_TLAS_SIZE_CACHE_ENTRIES && !map.contains_key(&(usage, count)) {
        map.clear();
    }
    map.insert((usage, count), sizes);
}

/// One deferred `K_BUILD_TOP` (and optional post-build `side` copy + diagnostic `K_RT_VIEW`)
/// awaiting end-of-run emission.
struct PendingTop {
    dest: u64,
    object: Handle,
    usage: u64,
    scratch: u64,
    data: Handle,
    records_off: u64,
    count_off: u64,
    most: u64,
    side: Option<Handle>,
    /// Deferred `(side_handle, n, capacity)` `K_COPY` emitted after all `K_BUILD_TOP`s under `WINMAC_M4_RT_V6=1`.
    side_copy: Option<(Handle, u64, usize)>,
    view: Option<[f32; 6]>,
}

impl PendingTop {
    fn conflicts_with(&self, dest: u64, object: Handle, data: Handle, side: Option<Handle>) -> bool {
        self.dest == dest
            || self.object == object
            || self.data == data
            || self.view.is_some()
            || (side.is_some() && self.side == side)
    }
}

/// Emits all deferred `K_BUILD_TOP` commands in exact arrival order, followed by any
/// deferred `side` buffer `K_COPY` commands (so Metal 4 `ce4` overlaps `AS || Blit`),
/// returning `(hoisted_batches, tops_overlapped, single_top_flushes)`.
fn flush_pending_tops_into(stream: &mut Stream, pending: &mut Vec<PendingTop>) -> (u64, u64, u64) {
    if pending.is_empty() {
        return (0, 0, 0);
    }
    let count = pending.len() as u64;
    let drained: Vec<PendingTop> = pending.drain(..).collect();
    for top in &drained {
        stream.build_top(
            top.object,
            top.usage,
            top.scratch,
            (top.data, top.records_off),
            (top.data, top.count_off),
            top.most,
        );
    }
    for top in &drained {
        if let Some((side_h, n, capacity)) = top.side_copy.filter(|&(_, n, _)| n > 0) {
            stream.copy((top.data, CONTRIBUTIONS_AT as u64), (side_h, CONTRIBUTIONS_AT as u64), 4 * n);
            stream.copy((top.data, array_at(n as usize) as u64), (side_h, side_array_at(capacity) as u64), 4 * n);
        }
    }
    for top in &drained {
        if let Some(view) = top.view {
            stream.rt_view(top.object, None, VIEW_SIZE, view);
        }
    }
    if count >= 2 { (1, count - 1, 0) } else { (0, 0, 1) }
}

fn flush_pending_tops(stream: &mut Stream, pending: &mut Vec<PendingTop>) {
    let (batches, overlapped, singles) = flush_pending_tops_into(stream, pending);
    if batches > 0 {
        let prev = RT_TOP_BATCH_STATS[0].fetch_add(batches, Ordering::Relaxed);
        let total_ov = RT_TOP_BATCH_STATS[1].fetch_add(overlapped, Ordering::Relaxed) + overlapped;
        let total_s = RT_TOP_BATCH_STATS[2].load(Ordering::Relaxed);
        let now = prev + batches;
        if now == 1 || now == 200 || now % 5_000 == 0 {
            tracing::info!(
                hoisted_batches = now,
                tops_overlapped = total_ov,
                single_top_flushes = total_s,
                "WINMAC_METAL_RT_TOP_BATCH: concurrent TLAS wave stats"
            );
        }
    } else if singles > 0 {
        let total_s = RT_TOP_BATCH_STATS[2].fetch_add(singles, Ordering::Relaxed) + singles;
        if total_s == 1 || total_s == 500 || total_s % 5_000 == 0 {
            tracing::info!(
                hoisted_batches = RT_TOP_BATCH_STATS[0].load(Ordering::Relaxed),
                tops_overlapped = RT_TOP_BATCH_STATS[1].load(Ordering::Relaxed),
                single_top_flushes = total_s,
                "WINMAC_METAL_RT_TOP_BATCH: single-TLAS flush stats"
            );
        }
    }
}

static REFIT_POOL_MAX_SLOTS_SEEN: AtomicU64 = AtomicU64::new(0);
static REFIT_POOL_OVERFLOWS: AtomicU64 = AtomicU64::new(0);

const MAX_REFIT_POOL_SLOTS: usize = 8;
const MAX_REFIT_POOL_SLOTS_OPT: usize = 12;

fn parse_rt_refit_slots(raw: Option<&str>) -> usize {
    match raw.map(str::trim).and_then(|s| s.parse::<usize>().ok()) {
        Some(n) => n.max(4),
        None => MAX_REFIT_POOL_SLOTS_OPT,
    }
}

fn max_refit_pool_slots_opt() -> usize {
    static SLOTS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *SLOTS.get_or_init(|| {
        let slots = parse_rt_refit_slots(std::env::var("WINMAC_RT_REFIT_SLOTS").ok().as_deref());
        if slots < 5 {
            tracing::warn!(
                slots,
                "WINMAC_RT_REFIT_SLOTS < 5 may overflow every-frame refit pools during pipelined Metal 4 frames"
            );
        } else if slots != MAX_REFIT_POOL_SLOTS_OPT {
            tracing::info!(slots, "WINMAC_RT_REFIT_SLOTS: overriding opt refit pool cap");
        }
        slots
    })
}
/// Cooldown frames after `Arc::strong_count == 1` inside [`RefitPool`] under `WINMAC_METAL_RT_AS_OPT=1`:
/// external BLAS/TLAS/command-list holders (`Kept::Built`) have already retired once `strong_count == 1`,
/// so a 2-frame safety window (matching `AUTO_COMPACT_PUBLISH_FRAMES`) covers `side`'s overwritten array
/// without overflowing 8-slot refit rings into `PoolState` / `RESTING` during fast driving.
const REFIT_POOL_COOLDOWN_FRAMES: u64 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CachedIbGeom {
    index_format: u32,
    va: u64,
    len: u64,
    wrap_id: u64,
    source_handle: Handle,
    source_offset: u64,
    triangles: u32,
    vertices: u32,
    swap: bool,
    header: Option<[u32; 3]>,
    out: u64,
}

struct CachedIndices {
    buffer: Arc<Buffer>,
    geometries: Vec<CachedIbGeom>,
}

struct RefitPool {
    len: u64,
    triangles: u64,
    geometries: u64,
    /// `(slot, idle_since_frame)`: `idle_since_frame` is `None` while any external BLAS/TLAS/list
    /// holds `slot` (`Arc::strong_count > 1`), and stamped with `now_frame` on the first refit
    /// that observes `Arc::strong_count == 1`; recycled only once `!rests()` or
    /// `idle_since + REFIT_POOL_COOLDOWN_FRAMES <= finished_frame()`.
    slots: Vec<(Arc<Range>, Option<u64>)>,
}

#[cfg(test)]
thread_local! {
    static TEST_SANITIZE_FLOAT3: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static TEST_CLAMP_PLAIN: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Opt-in GPU `Float3` (`vertex_format == 6`) RT vertex sanitization (`WINMAC_METAL_RT_SANITIZE_FLOAT3=1`,
/// default `0`/off): rewrites non-finite or `|coord| > 100_000` vertices to `qNaN` (`0x7FC00000`)
/// into a recycled transient `RT_BUF_POOL` slice ahead of `K_BUILD_BOTTOM`.
fn sanitize_float3_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_SANITIZE_FLOAT3.with(std::cell::Cell::get) {
        return on;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_RT_SANITIZE_FLOAT3");
        if on {
            tracing::info!(
                "WINMAC_METAL_RT_SANITIZE_FLOAT3=1: sanitizing non-finite and |coord|>100000 Float3 RT vertices to qNaN"
            );
        }
        on
    })
}

/// Opt-in GPU plain `R16_UINT` / `R32_UINT` (`index_format == 57 | 42`) index clamping
/// (`WINMAC_METAL_RT_CLAMP_PLAIN=1`, default `0`/off): clamps `idx >= vertex_count` to `0`
/// into a recycled transient `RT_BUF_POOL` slice ahead of `K_BUILD_BOTTOM`.
fn clamp_plain_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_CLAMP_PLAIN.with(std::cell::Cell::get) {
        return on;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_RT_CLAMP_PLAIN");
        if on {
            tracing::info!(
                "WINMAC_METAL_RT_CLAMP_PLAIN=1: clamping plain R16_UINT/R32_UINT RT index buffers against vertex_count"
            );
        }
        on
    })
}

/// Opt-in CPU `3x4` geometry & TLAS instance transform validation (`WINMAC_METAL_RT_SANITIZE_TRANSFORM=1`,
/// default `0`/off): zero-scales (`[0u32; 12]`) any geometry transform or masks out any TLAS instance
/// whose `3x4` matrix contains non-finite or `|f| > 100_000.0` floats.
fn sanitize_transform_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_RT_SANITIZE_TRANSFORM");
        if on {
            tracing::info!(
                "WINMAC_METAL_RT_SANITIZE_TRANSFORM=1: validating 3x4 geometry and TLAS instance transforms"
            );
        }
        on
    })
}

/// Maximum finite coordinate/transform magnitude accepted for RT geometry & TLAS instance `3x4` matrices.
/// A world's own bounds are far smaller (tens of thousands of units); non-finite (`NaN`/`Inf`) or extreme finite (`1e34..1e37`)
/// elements construct universe-spanning BVH AABBs that trigger multi-second ray-traversal stalls.
const MAX_RT_TRANSFORM_ABS: f32 = 100_000.0;

/// Zero-mutation CPU transform diagnostic counters (ABI 31):
/// Per bank (`GEOM_TF_DIAG`, `INST_TF_DIAG`):
/// `[0]=checked, [1]=m<1e4, [2]=m[1e4,1e5), [3]=m[1e5,1e6), [4]=m>=1e6, [5]=m_nf,`
/// `[6]=t<1e4, [7]=t[1e4,1e5), [8]=t[1e5,1e6), [9]=t>=1e6, [10]=t_nf, [11]=t_zero, [12]=identity`.
static GEOM_TF_DIAG: [AtomicU64; 13] = [const { AtomicU64::new(0) }; 13];
static INST_TF_DIAG: [AtomicU64; 13] = [const { AtomicU64::new(0) }; 13];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TfClass {
    /// 0: `<1e4`, 1: `1e4..1e5`, 2: `1e5..1e6`, 3: `>=1e6`, 4: `nonfinite`.
    m_bucket: usize,
    /// 0: `<1e4`, 1: `1e4..1e5`, 2: `1e5..1e6`, 3: `>=1e6`, 4: `nonfinite`.
    t_bucket: usize,
    t_zero: bool,
    identity: bool,
    nonfinite: bool,
    gt_1e5: bool,
}

#[inline]
fn decade_bucket(max_abs: f32, nonfinite: bool) -> usize {
    if nonfinite {
        4
    } else if max_abs >= 1_000_000.0 {
        3
    } else if max_abs >= 100_000.0 {
        2
    } else if max_abs >= 10_000.0 {
        1
    } else {
        0
    }
}

/// Classifies a `3x4` row-major transform matrix in 12 scalar reads into decade buckets (matrix 3x3 vs
/// translation), `t_zero`, `identity`, plus the `nonfinite` / `> 1e5` validity flags.
#[inline]
fn classify_rt_transform_detailed(t: &[u32; 12]) -> TfClass {
    let mut m_nf = false;
    let mut m_max = 0.0f32;
    let mut t_nf = false;
    let mut t_max = 0.0f32;
    let mut gt_1e5 = false;
    let mut t_zero = true;
    let mut identity = true;
    for (idx, &bits) in t.iter().enumerate() {
        let f = f32::from_bits(bits);
        let is_trans = idx == 3 || idx == 7 || idx == 11;
        let expected = if idx == 0 || idx == 5 || idx == 10 { 1.0f32 } else { 0.0f32 };
        if f != expected {
            identity = false;
        }
        if !f.is_finite() {
            if is_trans {
                t_nf = true;
                t_zero = false;
            } else {
                m_nf = true;
            }
        } else {
            let a = f.abs();
            if a > MAX_RT_TRANSFORM_ABS {
                gt_1e5 = true;
            }
            if is_trans {
                if a != 0.0 {
                    t_zero = false;
                }
                if a > t_max {
                    t_max = a;
                }
            } else if a > m_max {
                m_max = a;
            }
        }
    }
    TfClass {
        m_bucket: decade_bucket(m_max, m_nf),
        t_bucket: decade_bucket(t_max, t_nf),
        t_zero,
        identity,
        nonfinite: m_nf || t_nf,
        gt_1e5,
    }
}

/// Classifies a `3x4` row-major transform matrix into `(has_nonfinite, has_huge)`.
#[inline]
fn classify_rt_transform_3x4(t: &[u32; 12]) -> (bool, bool) {
    let c = classify_rt_transform_detailed(t);
    (c.nonfinite, c.gt_1e5)
}

fn rt_diag_fast_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("WINMAC_RT_DIAG_FAST").is_some_and(|v| v == "1"))
}

fn rt_tf_diag_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("WINMAC_METAL_RT_TF_DIAG").is_some_and(|v| v == "1"))
}

/// `WINMAC_RT_TF_SKIP=1` (default: off): a transform is not looked at when nobody asks how it is. What
/// [`record_tf_diag_local`] answers is read only with `WINMAC_METAL_RT_SANITIZE_TRANSFORM=1`, and counted only with
/// `WINMAC_METAL_RT_TF_DIAG=1`; without both it was worked out for each matrix and thrown away.
fn tf_skipped() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = skips_tf(crate::switch::on("WINMAC_RT_TF_SKIP"), sanitize_transform_on(), rt_tf_diag_on());
        if on {
            tracing::info!("WINMAC_RT_TF_SKIP=1: the matrices of ray tracing geometry are not checked, nothing asks for the answer");
        }
        on
    })
}

/// [`tf_skipped`]'s rule: asked for, and nobody reads the answer.
fn skips_tf(asked: bool, sanitizes: bool, counts: bool) -> bool {
    asked && !sanitizes && !counts
}

/// Whether the transform `t` is a sound one, counted where [`rt_tf_diag_on`]; true unlooked at with [`tf_skipped`].
#[inline]
fn record_tf_diag_local(acc: &mut [u64; 13], t: &[u32; 12]) -> bool {
    if !rt_tf_diag_on() {
        return tf_skipped() || is_valid_rt_transform_3x4(t);
    }
    let c = classify_rt_transform_detailed(t);
    acc[0] += 1;
    acc[1 + c.m_bucket] += 1;
    acc[6 + c.t_bucket] += 1;
    if c.t_zero {
        acc[11] += 1;
    }
    if c.identity {
        acc[12] += 1;
    }
    !c.nonfinite && !c.gt_1e5
}

#[inline]
fn flush_tf_diag(bank: &[AtomicU64; 13], acc: &[u64; 13]) {
    if !rt_tf_diag_on() || acc[0] == 0 {
        return;
    }
    for (dst, &v) in bank.iter().zip(acc.iter()) {
        if v != 0 {
            dst.fetch_add(v, Ordering::Relaxed);
        }
    }
}

#[inline]
fn is_valid_rt_transform_3x4(t: &[u32; 12]) -> bool {
    let (nf, huge) = classify_rt_transform_3x4(t);
    !nf && !huge
}

/// Sanitizes a geometry `3x4` row-major transform: preserves valid matrices unchanged and
/// zero-scales (`[0u32; 12]`) any matrix containing non-finite or `|f| > 100_000.0` floats.
#[cfg(test)]
#[inline]
fn sanitize_geometry_transform_3x4(t: &[u32; 12]) -> [u32; 12] {
    if is_valid_rt_transform_3x4(t) { *t } else { [0u32; 12] }
}

/// Computes the exact 6-word [`layout`] key [`place`] will produce for `g`, or `None` if `g`
/// names an unsupported vertex/index format.
fn expected_layout(g: &Geometry) -> Option<[u64; 6]> {
    let d = &g.described;
    let opaque = u64::from(d.flags & 1 != 0);
    let triangles = g.triangles();
    if triangles == 0 {
        return Some([0, 0, FLOAT3, 12, opaque, 0]);
    }
    let (stride, format) = if d.vertex_format == 16 || (d.vertex_format == 6 && sanitize_float3_on()) {
        (12, FLOAT3)
    } else {
        (d.stride, attribute(d.vertex_format)?)
    };
    let kind = match d.index_format {
        0 => 0,
        53 | 57 => 1,
        42 => 2,
        _ => return None,
    };
    Some([u64::from(triangles), kind, format, stride, opaque, u64::from(g.transform.is_some())])
}

/// Pure per-geometry validation for reusing a cached format-53 decoded 16-bit index slice on refit.
fn ib_geom_matches(
    cg: &CachedIbGeom,
    g: &Geometry,
    packed: Option<super::memory::Place>,
    header: Option<[u32; 3]>,
) -> bool {
    let d = &g.described;
    let triangles = g.triangles();
    if cg.index_format != d.index_format || cg.triangles != triangles {
        return false;
    }
    if triangles == 0 || d.index_format != 53 {
        return true;
    }
    let Some(packed) = packed else {
        return false;
    };
    packed.left as u64 >= g.index_len
        && packed.offset % 4 == 0
        && cg.va == d.ib
        && cg.len == g.index_len
        && cg.wrap_id == packed.wrap_id
        && cg.source_handle == packed.handle
        && cg.source_offset == packed.offset
        && cg.vertices == d.vertices
        && cg.swap == d.swap
        && cg.header.is_some()
        && cg.header == header
}

/// Returns `prior.cached_ib` when `job` is an eligible topology-invariant `PERFORM_UPDATE` refit
/// of `prior` whose packed format-53 index buffers all remain live and unchanged.
fn reusable_cached_ib(
    prior: &Built,
    job: &Job,
    job_usage: u64,
    interval: u32,
) -> Option<(Arc<CachedIndices>, u64)> {
    if job.top
        || job.flags & 0x20 == 0
        || job_usage & 1 == 0
        || prior.top
        || prior.empty
        || prior.shared
        || prior.usage != job_usage
        || prior.sizes[0] == 0
        || prior.object.size < prior.sizes[0]
        || refresh_due(job.dest, prior.updates, interval)
    {
        return None;
    }
    let ci = prior.cached_ib.as_ref()?;
    if prior.shape.len() != job.geometries.len() || ci.geometries.len() != job.geometries.len() {
        return None;
    }
    let mut format53_hits = 0u64;
    for (i, g) in job.geometries.iter().enumerate() {
        if expected_layout(g) != Some(prior.shape[i]) {
            return None;
        }
        let cg = &ci.geometries[i];
        let triangles = g.triangles();
        if triangles > 0 && g.described.index_format == 53 {
            let packed = super::memory::translate(g.described.ib, g.index_len);
            let header = crate::bvh::cached_packed_header(g.described.ib)
                .or_else(|| crate::rt::read::<[u32; 3]>(g.described.ib));
            if !ib_geom_matches(cg, g, packed, header) {
                return None;
            }
            format53_hits += 1;
        } else if !ib_geom_matches(cg, g, None, None) {
            return None;
        }
    }
    (format53_hits > 0).then(|| (ci.clone(), format53_hits))
}

/// Sweeps `slots` to stamp `idle_since` on newly-idle (`Arc::strong_count == 1`) entries and
/// returns the first slot that has completed `cooldown_frames` since becoming idle
/// (or immediately when `!rests_on`), resetting its `idle_since` to `None`.
fn take_idle_refit_slot<T>(
    slots: &mut [(Arc<T>, Option<u64>)],
    rests_on: bool,
    cooldown_frames: u64,
    finished: u64,
    now_frame: u64,
) -> Option<Arc<T>> {
    let mut picked: Option<usize> = None;
    for (idx, (r, idle_since)) in slots.iter_mut().enumerate() {
        if Arc::strong_count(r) > 1 {
            *idle_since = None;
            continue;
        }
        if !rests_on {
            if picked.is_none() {
                picked = Some(idx);
            }
            continue;
        }
        let since = *idle_since.get_or_insert(now_frame);
        if picked.is_none() && since.saturating_add(cooldown_frames) <= finished {
            picked = Some(idx);
        }
    }
    if let Some(idx) = picked {
        slots[idx].1 = None;
        Some(slots[idx].0.clone())
    } else {
        None
    }
}

fn record_copy_passes(
    pool: &Pool,
    stream: &mut Stream,
    p: &Placed,
    unmapped: Handle,
    at: u64,
    header: u64,
) -> Vec<u32> {
    let geometries = p.words.len();
    let mut head = Vec::with_capacity(geometries + 2);
    head.push(geometries as u32);
    let mut first = 0u64;
    for (i, words) in p.words.iter().enumerate() {
        head.push(first as u32);
        if words[7] > 0 {
            stream.rt_positions(
                pool.place(at),
                header,
                first,
                p.job.geometries[i].described.vertices,
                unmapped,
                words,
            );
            let base = RT_BOTTOM_HEAD + RT_GEOMETRY * i;
            for &(operand, va, bytes) in p.fixes.iter().filter(|f| (base..base + RT_GEOMETRY).contains(&f.0)) {
                let operand = RT_POSITIONS_HEAD + operand - base;
                stream.fix_place(operand, operand + 1, va, bytes);
            }
        }
        first += words[7];
    }
    head.push(first as u32);
    head
}

/// Allocates or recycles a `positions' pool` [`Range`] without yet emitting `K_RT_POSITIONS`
/// so callers can sort all ranges in ascending `range.at` order before recording compute passes
/// (preserving monotonic `start >= run->end` in the Metal bridge's `rt_continue()` batcher).
/// Returns `(range, refit_pool, write_header)`.
fn alloc_or_recycle_copy(
    pool: &Pool,
    p: &Placed,
    refit_usage: bool,
    is_refit: bool,
    prior: Option<&Built>,
) -> (Option<Arc<Range>>, Option<Arc<Mutex<RefitPool>>>, bool) {
    if !refit_cache_on() || !refit_usage {
        return (alloc_copy_range(pool, p), None, true);
    }
    let geometries = p.words.len() as u64;
    let header = 4 * (geometries + 2);
    let len = (header + 36 * p.triangles).next_multiple_of(16);
    if is_refit
        && let Some(rp) = prior.and_then(|s| s.refit_pool.as_ref())
    {
        let now_frame = crate::frame::current();
        let rests_on = rests() && !cfg!(test);
        let as_opt = rt_as_opt();
        let cooldown = if as_opt { REFIT_POOL_COOLDOWN_FRAMES } else { RESTING_FRAMES };
        let max_slots = if as_opt { max_refit_pool_slots_opt() } else { MAX_REFIT_POOL_SLOTS };
        let finished = super::memory::finished_frame();
        let reused = {
            let mut ring = rp.lock().unwrap_or_else(|e| e.into_inner());
            if ring.len == len && ring.triangles == p.triangles && ring.geometries == geometries {
                take_idle_refit_slot(ring.slots.as_mut_slice(), rests_on, cooldown, finished, now_frame)
            } else {
                None
            }
        };
        if let Some(range) = reused {
            if range.stale.swap(false, Ordering::AcqRel) {
                bump_stale_epoch();
            }
            REFIT_CACHE[1].fetch_add(1, Ordering::Relaxed);
            return (Some(range), Some(rp.clone()), false);
        }
        let fresh = alloc_copy_range(pool, p);
        if let Some(ref r) = fresh {
            let mut ring = rp.lock().unwrap_or_else(|e| e.into_inner());
            if ring.len == len
                && ring.triangles == p.triangles
                && ring.geometries == geometries
            {
                if ring.slots.len() < max_slots {
                    ring.slots.push((r.clone(), None));
                    REFIT_POOL_MAX_SLOTS_SEEN.fetch_max(ring.slots.len() as u64, Ordering::Relaxed);
                } else {
                    REFIT_POOL_OVERFLOWS.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        return (fresh, Some(rp.clone()), true);
    }
    let fresh = alloc_copy_range(pool, p);
    let rp = fresh.as_ref().map(|r| {
        REFIT_POOL_MAX_SLOTS_SEEN.fetch_max(1, Ordering::Relaxed);
        Arc::new(Mutex::new(RefitPool {
            len,
            triangles: p.triangles,
            geometries,
            slots: vec![(r.clone(), None)],
        }))
    });
    (fresh, rp, true)
}

/// Stage 3, since the start: refits; updates asked where no refit could be (built in full);
/// copies made as structures of their own, and of them compacted; compacting copies made as
/// clones because the compacted size was not there yet; the bytes compaction saved; copies of
/// top levels (shared as before).
static STAGE3: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];

/// The compacted sizes (`WINMAC_METAL_RT_COMPACT`): a buffer of the layer's, a dword a bottom
/// level built to allow compaction, written by the library after the build
/// ([`Stream::rt_size`]) and read here when the title asks the compacting copy. 0: not written yet.
struct Sizes {
    buffer: super::pages::Ours,
    free: Mutex<Runs>,
}

const SIZES_BYTES: u64 = 1 << 20;

fn sizes() -> Option<&'static Sizes> {
    static MADE: OnceLock<Option<Sizes>> = OnceLock::new();
    MADE.get_or_init(|| Some(Sizes { buffer: super::pages::Ours::new(SIZES_BYTES as usize)?, free: Mutex::new(Runs(BTreeMap::from([(0, SIZES_BYTES)]))) }))
        .as_ref()
}

/// An 8-byte slot of [`Sizes`], free again when its structure's record goes (its build has run by
/// then: the list that built it kept the record). 8-byte stride holds both Metal 3's 4-byte
/// `MTLDataTypeUInt` write (little-endian low 32 bits, upper 32 bits remain zero) and Metal 4's
/// 8-byte `uint64_t` `writeCompactedAccelerationStructureSize:` write.
pub(crate) struct SizeSlot(u64);

impl SizeSlot {
    const STRIDE: u64 = 8;

    fn take() -> Option<Arc<SizeSlot>> {
        let s = sizes()?;
        if copy_safe() {
            let ready = SLOTS_RESTING.lock().unwrap_or_else(|e| e.into_inner()).ready(super::memory::finished_frame());
            let mut free = s.free.lock().unwrap_or_else(|e| e.into_inner());
            for at in ready {
                free.give(at, Self::STRIDE);
            }
        }
        let at = s.free.lock().unwrap_or_else(|e| e.into_inner()).take(Self::STRIDE)?;
        // SAFETY: the slot's own 8-byte aligned qword; no build writes it until this one's is recorded.
        unsafe { s.buffer.at.add(at as usize).cast::<u64>().write_volatile(0) };
        Some(Arc::new(SizeSlot(at)))
    }

    /// The size the library wrote, 0 before it did.
    fn read(&self) -> u64 {
        // SAFETY: the slot's own 8-byte aligned qword, which the GPU writes once.
        sizes().map_or(0, |s| unsafe { s.buffer.at.add(self.0 as usize).cast::<u64>().read_volatile() })
    }
}

impl Drop for SizeSlot {
    fn drop(&mut self) {
        if copy_safe() && rests() {
            SLOTS_RESTING.lock().unwrap_or_else(|e| e.into_inner()).put(crate::frame::current(), self.0);
        } else if let Some(s) = sizes() {
            s.free.lock().unwrap_or_else(|e| e.into_inner()).give(self.0, Self::STRIDE);
        }
    }
}

/// `WINMAC_RT_COPY_SAFE=1` (default: off): two safeties around compacting copies. (1) The compacted size is taken only while
/// nothing has refitted the structure since the full build it was written after ([`compacts`]): a refit writes none, and Metal
/// asks for a target of the compacted size or more (`copyAndCompactAccelerationStructure`), so a refitted source is copied at
/// its full size. (2) A [`SizeSlot`] is handed out again only [`RESTING_FRAMES`] frames the GPU has run after its record went,
/// as the positions' ranges are ([`RESTING`]).
fn copy_safe() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    test_switch(64)
        || *ON.get_or_init(|| {
            let on = crate::switch::on("WINMAC_RT_COPY_SAFE");
            if on {
                tracing::info!(
                    "WINMAC_RT_COPY_SAFE=1: a bottom level refitted since its build is copied at its full size, and the compacted sizes' slots rest {RESTING_FRAMES} frames"
                );
            }
            on
        })
}

/// Whether a copy can take the compacted size the library wrote after the source's full build: it is there, it is smaller
/// than the source's object, and with `safe` ([`copy_safe`]) no update came since (`updates`: refits, and full builds in their place).
fn compacts(written: u64, object: u64, updates: u32, safe: bool) -> bool {
    written > 0 && written < object && (!safe || updates == 0)
}

/// Compacting copies made at full size because the source had been refitted ([`copy_safe`]), since the start.
static COPIES_REFITTED: AtomicU64 = AtomicU64::new(0);

/// The [`SizeSlot`]s nothing holds any more, each with the frame it was let go in, the oldest first ([`copy_safe`]).
struct SlotsResting(VecDeque<(u64, u64)>);

static SLOTS_RESTING: Mutex<SlotsResting> = Mutex::new(SlotsResting(VecDeque::new()));

impl SlotsResting {
    fn put(&mut self, frame: u64, at: u64) {
        self.0.push_back((frame, at));
    }

    /// Those let go [`RESTING_FRAMES`] frames or more before `finished`, the newest frame the GPU has run whole.
    fn ready(&mut self, finished: u64) -> Vec<u64> {
        let mut out = Vec::new();
        while self.0.front().is_some_and(|&(frame, _)| frame + RESTING_FRAMES <= finished) {
            out.extend(self.0.pop_front().map(|(_, at)| at));
        }
        out
    }
}

/// Stage 3: the bottom level named `source` is copied into a Metal structure
/// of its own, named `dest`, by a command recorded into `stream`: compacted when `compact` and
/// its compacted size has been written (and is smaller), else a clone of the same size. The
/// copy has the source's triangles, so it shares the source's copy in the positions' pool.
/// What the command names, or nothing where no copy was recorded (the caller shares).
pub(crate) fn copy_into(m: &Metal, stream: &mut Stream, dest: u64, source: u64, compact: bool) -> Vec<Kept> {
    let Some(from) = structure(source).filter(|from| !from.top && !from.empty) else { return Vec::new() };
    if dest == source {
        return Vec::new();
    }
    let size = from.compacted.as_ref().map_or(0, |s| s.read());
    let compacting = compact && compact_on() && compacts(size, from.object.size, from.updates, copy_safe());
    if !compacting && compact && compact_on() && compacts(size, from.object.size, 0, true) {
        let n = COPIES_REFITTED.fetch_add(1, Ordering::Relaxed) + 1;
        if n.is_power_of_two() {
            tracing::info!(copies = n, "metal rt: compacting copies made at full size, their source was refitted after its build (WINMAC_RT_COPY_SAFE)");
        }
    }
    if compact && compact_on() && !compacting {
        STAGE3[4].fetch_add(1, Ordering::Relaxed);
    }
    let Some(object) = Object::new_hint(
        m,
        if compacting { size.next_multiple_of(16) } else { from.object.size },
        !compacting && (from.usage & 1 != 0),
    ) else {
        count(C_NO_MEMORY, 1);
        return Vec::new();
    };
    stream.rt_copy(object.handle, from.object.handle, compacting);
    STAGE3[2].fetch_add(1, Ordering::Relaxed);
    if compacting {
        STAGE3[3].fetch_add(1, Ordering::Relaxed);
        STAGE3[5].fetch_add(from.object.size - object.size, Ordering::Relaxed);
    }
    let built = Arc::new(Built {
        object,
        top: false,
        empty: false,
        shared: false,
        // A compacted structure is not refitted: its next update is a full build.
        usage: if compacting { from.usage & !1 } else { from.usage },
        data: None,
        holds: Vec::new(),
        members: from.members,
        positions: from.positions.clone(),
        ranges: Vec::new(),
        side: None,
        shape: from.shape.clone(),
        sizes: from.sizes,
        updates: from.updates,
        compacted: None,
        cached_ib: None,
        refit_pool: None,
        auto_compacted: false,
        stale_memo: AtomicU64::new(0),
        handed: AtomicU64::new(0),
        small_tlas_fp: None,
        diag_key: from.diag_key,
        tlas_gen: 0,
        table: None,
    });
    if rt_diag_on() && from.diag_key != (0, 0) {
        diag_note_copy(from.diag_key, dest, compacting);
    }
    map_insert(dest, built.clone());
    count(C_COPIES, 1);
    vec![Kept::Building(built), Kept::Built(from)]
}

/// Executes Phase 2 (publish retired compactions into `MAP`) and Phase 1 (record up to
/// `auto_compact_frame_budget(...)` background `K_RT_COPY` compactions ahead of a TLAS build).
/// Never nests `AUTO_COMPACT_STATE` and `MAP`, and never drops structures while holding `MAP`.
fn step_auto_compact(
    m: &Metal,
    stream: &mut Stream,
    placed: &[Placed],
    asks: &[(u64, u64)],
    frame_new_blas_builds: u64,
    kept: &mut Vec<Kept>,
) {
    let finished = super::memory::finished_frame();
    let now_frame = crate::frame::current();
    let enforce_cooldown = !cfg!(test);
    let idle_frames = auto_compact_idle_frames();
    let touches = |dest: u64| {
        placed.iter().any(|p| p.job.dest == dest) || asks.iter().any(|&(name, _)| name == dest)
    };

    // Phase 2 (0 GPU cost): publish any staged compactions whose `K_RT_COPY` segment retired on the GPU.
    let mut ready_publish: Vec<(u64, std::sync::Weak<Built>, Arc<Built>)> = Vec::new();
    let mut aborted_unsubmitted: Vec<Arc<Built>> = Vec::new();
    {
        let mut st = AUTO_COMPACT_STATE.lock().unwrap_or_else(|e| e.into_inner());
        let mut wait_inflight = VecDeque::with_capacity(st.inflight.len());
        while let Some((dest, weak_from, staged)) = st.inflight.pop_front() {
            if weak_from.strong_count() == 0 {
                aborted_unsubmitted.push(staged);
                AUTO_COMPACT[2].fetch_add(1, Ordering::Relaxed);
                continue;
            }
            let sub = staged.object.submitted.load(Ordering::Acquire);
            let sf = staged.object.submitted_frame.load(Ordering::Acquire);
            if sub && (!enforce_cooldown || (sf > 0 && sf.saturating_add(AUTO_COMPACT_PUBLISH_FRAMES) <= finished)) {
                ready_publish.push((dest, weak_from, staged));
            } else {
                wait_inflight.push_back((dest, weak_from, staged));
            }
        }
        st.inflight = wait_inflight;
    }
    drop(aborted_unsubmitted);
    if !ready_publish.is_empty() {
        let mut retired_from: Vec<Arc<Built>> = Vec::with_capacity(ready_publish.len());
        let mut superseded: Vec<Arc<Built>> = Vec::new();
        {
            let mut m_lock = map();
            for (dest, weak_from, staged) in ready_publish {
                if !touches(dest)
                    && let Some(from) = weak_from.upgrade()
                    && m_lock.get(&dest).is_some_and(|cur| Arc::ptr_eq(cur, &from))
                {
                    let saved = from.object.size.saturating_sub(staged.object.size);
                    if let Some(old) = m_lock.insert(dest, staged) {
                        retired_from.push(old);
                    }
                    retired_from.push(from);
                    AUTO_COMPACT[0].fetch_add(1, Ordering::Relaxed);
                    AUTO_COMPACT[1].fetch_add(saved, Ordering::Relaxed);
                } else {
                    superseded.push(staged);
                    AUTO_COMPACT[2].fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        drop(retired_from);
        drop(superseded);
    }

    // Phase 1: driving-throttled compaction (<= 2/frame default, paused when new BLAS builds > 4/frame).
    let budget = if enforce_cooldown {
        auto_compact_frame_budget(
            AUTO_COMPACT_FRAME_NS.load(Ordering::Relaxed),
            frame_new_blas_builds,
            BYTES.load(Ordering::Relaxed),
            auto_compact_cap(),
        )
    } else {
        AUTO_COMPACT_DEFAULT_CAP
    };

    let mut candidates: Vec<(u64, Arc<Built>, u64)> = Vec::new();
    {
        let mut st = AUTO_COMPACT_STATE.lock().unwrap_or_else(|e| e.into_inner());
        if enforce_cooldown && st.last_batch_frame == now_frame {
            return;
        }
        // Always prune dead weak pointers at the head of `pending` even when `budget == 0`.
        while st.pending.front().is_some_and(|(_, w)| w.strong_count() == 0) {
            st.pending.pop_front();
        }
        if budget == 0 {
            if !st.pending.is_empty() {
                st.last_batch_frame = now_frame;
                AUTO_COMPACT[3].fetch_add(1, Ordering::Relaxed);
            }
            return;
        }
        let mut deferred: Vec<(u64, std::sync::Weak<Built>)> = Vec::new();
        let mut scanned = 0usize;
        let mut unmatured_streak = 0usize;
        while candidates.len() < budget && scanned < AUTO_COMPACT_SCAN_CAP {
            let Some((dest, weak_from)) = st.pending.pop_front() else { break };
            scanned += 1;
            let Some(from) = weak_from.upgrade() else { continue };
            if from.top || from.empty || from.shared || from.auto_compacted || touches(dest) {
                continue;
            }
            let raw = from.compacted.as_ref().map_or(0, |s| s.read());
            match evaluate_auto_compact(
                from.object.submitted.load(Ordering::Acquire),
                from.object.submitted_frame.load(Ordering::Acquire),
                finished,
                idle_frames,
                enforce_cooldown,
                raw,
                from.object.size,
            ) {
                Ok(Some(aligned)) => {
                    unmatured_streak = 0;
                    candidates.push((dest, from, aligned));
                }
                Ok(None) => {
                    unmatured_streak = 0;
                }
                Err(()) => {
                    deferred.push((dest, weak_from));
                    unmatured_streak += 1;
                    // Tolerate up to 7 out-of-order recording-thread enqueues, then stop once we
                    // reach the chronologically unmatured (< 120 frames) tail.
                    if unmatured_streak >= AUTO_COMPACT_UNMATURED_STREAK_CAP {
                        break;
                    }
                }
            }
        }
        for item in deferred.into_iter().rev() {
            st.pending.push_front(item);
        }
        if !candidates.is_empty() {
            st.last_batch_frame = now_frame;
        }
    }
    if candidates.is_empty() {
        return;
    }

    let mut newly_staged: Vec<(u64, std::sync::Weak<Built>, Arc<Built>)> = Vec::with_capacity(candidates.len());
    for (dest, from, aligned) in candidates {
        let still_current = map_read().get(&dest).is_some_and(|cur| Arc::ptr_eq(cur, &from));
        if !still_current {
            continue;
        }
        let Some(new_obj) = Object::new(m, aligned) else {
            count(C_NO_MEMORY, 1);
            break;
        };
        stream.rt_copy(new_obj.handle, from.object.handle, true);
        let staged = Arc::new(Built {
            object: new_obj,
            top: false,
            empty: false,
            shared: false,
            usage: from.usage & !1,
            data: None,
            holds: Vec::new(),
            members: from.members,
            positions: from.positions.clone(),
            ranges: Vec::new(),
            side: None,
            shape: from.shape.clone(),
            sizes: from.sizes,
            updates: from.updates,
            compacted: None,
            cached_ib: None,
            refit_pool: None,
            auto_compacted: true,
            stale_memo: AtomicU64::new(0),
            handed: AtomicU64::new(0),
            small_tlas_fp: None,
            diag_key: from.diag_key,
            tlas_gen: 0,
            table: None,
        });
        kept.push(Kept::Building(staged.clone()));
        kept.push(Kept::Built(from.clone()));
        newly_staged.push((dest, Arc::downgrade(&from), staged));
    }
    if !newly_staged.is_empty() {
        let mut st = AUTO_COMPACT_STATE.lock().unwrap_or_else(|e| e.into_inner());
        st.inflight.extend(newly_staged);
    }
}

/// The stand-in bottom level (one triangle with all its corners at the origin, which no ray
/// meets) and its zeroed vertices, which a geometry with no triangle also names.
struct StandIn {
    object: Arc<Object>,
    vertices: Arc<Buffer>,
}

/// Made at the first build, in a submission of its own so that it is built before any top
/// level that names it.
fn stand_in(m: &Metal) -> Option<&'static StandIn> {
    static MADE: OnceLock<Option<StandIn>> = OnceLock::new();
    MADE.get_or_init(|| {
        let vertices = Buffer::new(m, 48)?;
        let words: RtGeometry = [vertices.handle, 0, 12, FLOAT3, 0, 0, 0, 1, 1, 0, 0, 36, 0];
        let mut desc = [RtDesc { top: 0, count: 1, geometries: words.as_ptr() as u64, ..Default::default() }];
        if !m.structure_sizes(&mut desc) || desc[0].size == 0 {
            tracing::warn!("metal rt: this device has no ray tracing; no Metal structure is built");
            return None;
        }
        let object = Object::new(m, desc[0].size)?;
        let mut s = Stream::default();
        s.build_bottom(object.handle, 0, desc[0].scratch, 0, &[words]);
        if let Err(at) = m.submit(&mut s) {
            tracing::warn!(at, "metal rt: the stand-in bottom level's build was refused; no Metal structure is built");
            return None;
        }
        object.submitted.store(true, Ordering::Relaxed);
        sound::sent(&object);
        tidy::stays(&object);
        Some(StandIn { object, vertices })
    })
    .as_ref()
}

/// `decoded_indices`: the bytes the indices' pass writes for `triangles`
/// triangles, on 256 bytes: 12 a pair.
fn decoded_indices(triangles: u32) -> u64 {
    (u64::from(triangles.div_ceil(2)) * 12).next_multiple_of(256)
}

/// `decoded_indices32`: the bytes the 32-bit plain index clamp pass writes for `triangles`
/// triangles, on 256 bytes: 12 bytes (3 `u32`s) per triangle.
fn decoded_indices32(triangles: u32) -> u64 {
    (u64::from(triangles) * 12).next_multiple_of(256)
}

/// The bytes of a call's transient decoded inputs that `g` takes ([`Decoded`]); `skip_format53`
/// omits format-53 index bytes when they are either reused from or written into [`CachedIndices`].
fn decoded_bytes_with(g: &Geometry, skip_format53: bool) -> u64 {
    let triangles = g.triangles();
    if triangles == 0 {
        return 0;
    }
    let indices = if !skip_format53 && g.described.index_format == 53 {
        decoded_indices(triangles)
    } else if clamp_plain_on() && g.described.index_format == 57 {
        decoded_indices(triangles)
    } else if clamp_plain_on() && g.described.index_format == 42 {
        decoded_indices32(triangles)
    } else {
        0
    };
    let positions = if g.described.vertex_format == 16
        || (sanitize_float3_on() && g.described.vertex_format == 6)
    {
        decoded_positions(g.described.vertices)
    } else {
        0
    };
    indices + positions
}

fn format53_bytes(job: &Job) -> u64 {
    job.geometries
        .iter()
        .map(|g| {
            let t = g.triangles();
            if t > 0 && g.described.index_format == 53 { decoded_indices(t) } else { 0 }
        })
        .sum()
}

/// The bytes the positions' pass writes for `vertices` vertices, on 256 bytes: 12 a vertex
/// (the step of the decode buffer).
fn decoded_positions(vertices: u32) -> u64 {
    (u64::from(vertices) * 12).next_multiple_of(256)
}

/// One decode pass of a call: from title memory at `va` (`len` bytes; `source` is where that
/// is now, resolved again at submission) into `dest` (`(buffer, byte_offset)`).
struct Pass {
    pass: RtPass,
    source: (Handle, u64),
    dest: (Handle, u64),
    va: u64,
    len: u64,
    count: u32,
    argument: u32,
    most: u32,
}

/// How [`place`] resolves packed format-53 index buffers for one job.
enum Format53Mode<'a> {
    /// Default: decode into the call's shared transient `Decoded` buffer.
    Transient,
    /// Refit hit: reuse an already-decoded 16-bit slice at `(buffer, offset)`.
    Reused((Handle, u64)),
    /// Refittable full build: decode into a persistent per-BLAS buffer and record metadata.
    Populate {
        buffer: Handle,
        at: &'a mut u64,
        passes: &'a mut Vec<Pass>,
        geoms: &'a mut Vec<CachedIbGeom>,
    },
}

/// A call's decoded inputs (one buffer for the call): the layer buffer the passes
/// write and the builds read, the bytes of it taken, and the passes in the builds' order.
/// The list keeps the buffer until it has run ([`Kept`]); it is then released as every layer
/// buffer is, once no submission may still name it.
struct Decoded {
    buffer: Arc<Buffer>,
    at: u64,
    passes: Vec<Pass>,
}

/// `WINMAC_METAL_RT_CHECK=1`: what the check found, since the start: geometries read,
/// plain index buffers with an index at or past the vertex count, packed buffers with one
/// (their triangles are made 0 0 0 by the pass), packed buffers with a triangle whose block
/// is past the block records or whose indices lie past the sized bytes, packed buffers asked
/// for more triangles than they hold, quantised headers with a number that is not finite,
/// index buffers that could not be read.
static CHECKED: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];

/// Reads `g`'s inputs on the CPU as the build and the passes will read them on the GPU, and
/// counts and says (the first twenty of a kind) what lies out of bounds.
fn check(dest: u64, index: usize, g: &Geometry) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    let d = &g.described;
    let triangles = g.triangles();
    if triangles == 0 {
        return;
    }
    CHECKED[0].fetch_add(1, Ordering::Relaxed);
    let say = |kind: usize, what: String| {
        CHECKED[kind].fetch_add(1, Ordering::Relaxed);
        if SAID.fetch_add(1, Ordering::Relaxed) < 60 {
            tracing::warn!(
                "metal rt check: structure {dest:#x} geometry {index}: {what} (index format {}, vertex format {}, {} indices, {} vertices, stride {}, ib {:#x}, vb {:#x})",
                d.index_format, d.vertex_format, d.indices, d.vertices, d.stride, d.ib, d.vb
            );
        }
    };
    let mut bytes = vec![0u8; g.index_len as usize];
    if d.index_format != 0 && !crate::host::read_into(d.ib as *const u8, &mut bytes) {
        say(6, format!("its {} index bytes cannot be read", g.index_len));
        return;
    }
    let dword = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    match d.index_format {
        57 | 42 => {
            let size = if d.index_format == 57 { 2 } else { 4 };
            let most = bytes.chunks_exact(size).take(3 * triangles as usize).map(|b| if size == 2 { u32::from(u16::from_le_bytes([b[0], b[1]])) } else { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) }).max().unwrap_or(0);
            if most >= d.vertices {
                say(1, format!("a plain index of {most}"));
            }
        }
        53 => {
            let (blocks, words) = (dword(0).unwrap_or(0) & 0x1_FFFF, dword(4).unwrap_or(0));
            let first = 12 + 16 * blocks as usize;
            let indices = first + 4 * words as usize;
            if triangles > words {
                say(4, format!("{triangles} triangles asked of a packed buffer of {words}"));
            }
            let (mut past, mut over) = (0u32, 0u32);
            for t in 0..triangles.min(words) as usize {
                let Some(tri) = dword(first + 4 * t) else {
                    past += 1;
                    continue;
                };
                let block = tri >> 21;
                let record = 12 + 16 * block as usize;
                let (Some(r0), Some(r1)) = (dword(record), dword(record + 4)) else {
                    past += 1;
                    continue;
                };
                if block >= blocks {
                    past += 1;
                }
                let base = ((((r0 >> 14) & 1) << 16) | (r1 & 0xFFFF)) as usize;
                for c in [tri & 0x7F, (tri >> 7) & 0x7F, (tri >> 14) & 0x7F] {
                    let at = indices + 2 * (base + c as usize);
                    match bytes.get(at..at + 2) {
                        Some(b) if u32::from(u16::from_le_bytes([b[0], b[1]])) >= d.vertices => over += 1,
                        Some(_) => {}
                        None => past += 1,
                    }
                }
            }
            if past > 0 {
                say(3, format!("{past} reads of a packed buffer past its {blocks} block records or its {} sized bytes ({words} triangle dwords)", g.index_len));
            }
            if over > 0 {
                say(2, format!("{over} packed indices at or past the vertex count"));
            }
        }
        _ => {}
    }
    if d.vertex_format == 16
        && let Some(header) = crate::rt::read::<[u32; 8]>(d.vb.wrapping_sub(crate::rt::HEADER))
        && [0, 1, 2, 4, 5, 6].iter().any(|i| !f32::from_bits(header[*i]).is_finite())
    {
        say(5, format!("a quantised header with a number that is not finite: {:?} mode {}", [0, 1, 2, 4, 5, 6].map(|i| f32::from_bits(header[i])), header[3]));
    }
}

/// One geometry as the library builds it, and the title addresses in it to resolve again at
/// submission: (the operand of the buffer among the geometry's eleven, the address, the
/// bytes). A geometry with no triangle keeps its place in the list (its index is its place)
/// over the stand-in's vertices. Refused: a buffer no wrap holds whole, a place Metal's
/// builder does not take (it asks a vertex offset and a stride on 4 bytes whatever the
/// format, and an index offset on the index's size: found with the validation layer on this
/// Mac; the header's "a multiple of the vertex stride" is not what it checks). Packed indices
/// and quantised positions each get a pass in `decoded` and the geometry names its output:
/// 16-bit indices, float3 positions 12 bytes apart, in the call's buffer. The packed buffer and the
/// positions' header must lie on 4 bytes.
fn place(
    g: &Geometry,
    zeros: &Buffer,
    transform: Option<(Handle, u64)>,
    mut decoded: Option<&mut Decoded>,
    fmt53: Format53Mode<'_>,
) -> Result<(RtGeometry, Vec<(usize, u64, u64)>), Refusal> {
    let d = &g.described;
    let opaque = u64::from(d.flags & 1 != 0);
    let triangles = g.triangles();
    if triangles == 0 {
        if let Format53Mode::Populate { geoms, .. } = fmt53 {
            geoms.push(CachedIbGeom {
                index_format: d.index_format,
                va: 0,
                len: 0,
                wrap_id: 0,
                source_handle: 0,
                source_offset: 0,
                triangles: 0,
                vertices: 0,
                swap: false,
                header: None,
                out: 0,
            });
        }
        return Ok(([zeros.handle, 0, 12, FLOAT3, 0, 0, 0, 0, opaque, 0, 0, 0, 0], Vec::new()));
    }
    let held = |at: u64, len: u64| -> Result<super::memory::Place, Refusal> {
        super::memory::translate(at, len).filter(|p| p.left as u64 >= len).ok_or(Refusal::NoCopy)
    };
    let mut fixes = Vec::new();
    // (buffer, offset, stride, format, the bytes the build reads)
    let vertices = if d.vertex_format == 16 {
        let out = decoded.as_deref_mut().ok_or(Refusal::Quantised)?;
        // The header before the vertex buffer is read with the vertices, from the same wrap.
        let header = d.vb.checked_sub(crate::rt::HEADER).ok_or(Refusal::Header)?;
        let len = crate::rt::HEADER + g.vertex_len;
        let source = held(header, len)?;
        if source.offset % 4 != 0 || d.stride % 4 != 0 {
            return Err(Refusal::Alignment);
        }
        let at = out.at;
        out.at += decoded_positions(d.vertices);
        let dest = (out.buffer.handle, at);
        out.passes.push(Pass { pass: RtPass::Positions, source: (source.handle, source.offset), dest, va: header, len, count: d.vertices, argument: d.stride as u32, most: 0 });
        (out.buffer.handle, at, 12, FLOAT3, 12 * u64::from(d.vertices))
    } else if d.vertex_format == 6 && sanitize_float3_on() {
        let out = decoded.as_deref_mut().ok_or(Refusal::VertexFormat)?;
        let source = held(d.vb, g.vertex_len)?;
        if source.offset % 4 != 0 || d.stride % 4 != 0 {
            return Err(Refusal::Alignment);
        }
        let at = out.at;
        out.at += decoded_positions(d.vertices);
        let dest = (out.buffer.handle, at);
        out.passes.push(Pass {
            pass: RtPass::Float3Positions,
            source: (source.handle, source.offset),
            dest,
            va: d.vb,
            len: g.vertex_len,
            count: d.vertices,
            argument: d.stride as u32,
            most: 0,
        });
        (out.buffer.handle, at, 12, FLOAT3, 12 * u64::from(d.vertices))
    } else {
        let format = attribute(d.vertex_format).ok_or(Refusal::VertexFormat)?;
        let vertices = held(d.vb, g.vertex_len)?;
        if vertices.offset % 4 != 0 || d.stride % 4 != 0 {
            return Err(Refusal::Alignment);
        }
        fixes.push((0, d.vb, g.vertex_len));
        (vertices.handle, vertices.offset, d.stride, format, g.vertex_len)
    };
    let (index, index_at, kind, index_bytes) = match d.index_format {
        0 => {
            if let Format53Mode::Populate { geoms, .. } = fmt53 {
                geoms.push(CachedIbGeom {
                    index_format: 0,
                    va: 0,
                    len: 0,
                    wrap_id: 0,
                    source_handle: 0,
                    source_offset: 0,
                    triangles,
                    vertices: 0,
                    swap: false,
                    header: None,
                    out: 0,
                });
            }
            (0, 0, 0, 0)
        }
        53 => match fmt53 {
            Format53Mode::Reused((buf_h, at)) => (buf_h, at, 1, 6 * u64::from(triangles)),
            Format53Mode::Populate { buffer, at, passes, geoms } => {
                let packed = held(d.ib, g.index_len)?;
                if packed.offset % 4 != 0 {
                    return Err(Refusal::Alignment);
                }
                let out_at = *at;
                *at += decoded_indices(triangles);
                passes.push(Pass {
                    pass: RtPass::Indices,
                    source: (packed.handle, packed.offset),
                    dest: (buffer, out_at),
                    va: d.ib,
                    len: g.index_len,
                    count: triangles,
                    argument: u32::from(d.swap),
                    most: d.vertices,
                });
                geoms.push(CachedIbGeom {
                    index_format: 53,
                    va: d.ib,
                    len: g.index_len,
                    wrap_id: packed.wrap_id,
                    source_handle: packed.handle,
                    source_offset: packed.offset,
                    triangles,
                    vertices: d.vertices,
                    swap: d.swap,
                    header: crate::bvh::cached_packed_header(d.ib)
                        .or_else(|| crate::rt::read::<[u32; 3]>(d.ib)),
                    out: out_at,
                });
                (buffer, out_at, 1, 6 * u64::from(triangles))
            }
            Format53Mode::Transient => {
                let out = decoded.as_deref_mut().ok_or(Refusal::Packed)?;
                let packed = held(d.ib, g.index_len)?;
                if packed.offset % 4 != 0 {
                    return Err(Refusal::Alignment);
                }
                let at = out.at;
                out.at += decoded_indices(triangles);
                let dest = (out.buffer.handle, at);
                // An index names one of the geometry's vertices: the pass keeps no other.
                out.passes.push(Pass { pass: RtPass::Indices, source: (packed.handle, packed.offset), dest, va: d.ib, len: g.index_len, count: triangles, argument: u32::from(d.swap), most: d.vertices });
                (out.buffer.handle, at, 1, 6 * u64::from(triangles))
            }
        },
        f => {
            let size = if f == 57 { 2 } else { 4 };
            let indices = held(d.ib, g.index_len)?;
            if indices.offset % size != 0 {
                return Err(Refusal::Alignment);
            }
            if let Format53Mode::Populate { geoms, .. } = fmt53 {
                geoms.push(CachedIbGeom {
                    index_format: f,
                    va: 0,
                    len: 0,
                    wrap_id: 0,
                    source_handle: 0,
                    source_offset: 0,
                    triangles,
                    vertices: 0,
                    swap: false,
                    header: None,
                    out: 0,
                });
            }
            if clamp_plain_on() && matches!(f, 57 | 42) {
                let out = decoded.as_deref_mut().ok_or(Refusal::IndexFormat)?;
                let at = out.at;
                let (pass, index_bytes) = if f == 57 {
                    out.at += decoded_indices(triangles);
                    (RtPass::PlainIndices16, 6 * u64::from(triangles))
                } else {
                    out.at += decoded_indices32(triangles);
                    (RtPass::PlainIndices32, 12 * u64::from(triangles))
                };
                let dest = (out.buffer.handle, at);
                out.passes.push(Pass {
                    pass,
                    source: (indices.handle, indices.offset),
                    dest,
                    va: d.ib,
                    len: g.index_len,
                    count: triangles,
                    argument: 0,
                    most: d.vertices,
                });
                (out.buffer.handle, at, size / 2, index_bytes)
            } else {
                fixes.push((4, d.ib, g.index_len));
                (indices.handle, indices.offset, size / 2, g.index_len)
            }
        }
    };
    let (matrix, matrix_at) = transform.unwrap_or((0, 0));
    Ok((
        [vertices.0, vertices.1, vertices.2, vertices.3, index, index_at, kind, u64::from(triangles), opaque, matrix, matrix_at, vertices.4, index_bytes],
        fixes,
    ))
}

/// The title's call is recorded on `list`: each job becomes a Metal build where the call
/// stands in the list. `rehydrate`: the jobs are a rehydrate call's.
/// `asks` (`WINMAC_METAL_RT=only`): the title's asks for a compacted size, (the structure's name,
/// The title address of the qword to answer).
pub(crate) fn record(list: usize, jobs: Vec<Job>, rehydrate: bool, asks: Vec<(u64, u64)>) {
    if jobs.is_empty() && asks.is_empty() {
        return;
    }
    let Some(m) = super::metal() else { return };
    let mut jobs = Some(jobs);
    let mut written = Vec::new();
    let done = crate::list::metal::structures(list as crate::object::This, |stream| {
        let mut kept = record_jobs_with_asks(m, stream, jobs.take().unwrap_or_default(), rehydrate, &asks);
        kept.extend(answer(stream, &asks, &mut written));
        kept
    });
    if !done {
        count(C_NO_LIST, 1);
    }
    // The answers the GPU writes into title memory, told to the list as its other writes there are.
    for at in written {
        crate::list::metal::title_written(list as crate::object::This, at, 4);
    }
}

/// `WINMAC_METAL_RT=only`, since the start: asks for a compacted size answered by the GPU from
/// the structure built; answered on the CPU with 0 (nothing was built at the name, or it has no
/// triangle, or the answer's memory is not wrapped); asks of another type, not answered.
static ASKS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

pub(crate) fn ask_of_another_type(kind: u32) {
    if ASKS[2].fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::warn!(kind, "metal rt: the title asks for post-build information of a type other than the compacted size; not answered");
    }
}

/// Answers the title's asks for a compacted size. The
/// qword is set to 0 on the CPU now; for a structure this call built, its compacted size (which
/// the library writes into the layer's sizes buffer once the build has run, [`Stream::rt_size`])
/// is then copied over its low dword on the list: the sizes first, then the copies, after the
/// call's builds. What the commands name, and the title addresses the GPU writes into `written`.
fn answer(stream: &mut Stream, asks: &[(u64, u64)], written: &mut Vec<u64>) -> Vec<Kept> {
    let mut kept = Vec::new();
    let Some(sizes) = sizes().filter(|_| !asks.is_empty()) else { return kept };
    let mut copies = Vec::new();
    for &(name, ask) in asks {
        // SAFETY: the title's qword for the answer, checked readable; the title's own thread is in the call.
        if crate::rt::read::<u64>(ask).is_none() {
            ASKS[1].fetch_add(1, Ordering::Relaxed);
            continue;
        }
        unsafe { (ask as *mut u64).write_unaligned(0) };
        let built = structure(name).filter(|b| !b.top && !b.empty);
        let place = super::memory::translate(ask, 4).filter(|p| p.left >= 4);
        // `WINMAC_METAL_RT_ASK_PERCENT=<n>` (a diagnostic): the answer is n hundredths of the Metal structure's
        // size as built, written now, and not its compacted size: how the title's streaming follows the answer.
        static PERCENT: OnceLock<u64> = OnceLock::new();
        let percent = *PERCENT.get_or_init(|| std::env::var("WINMAC_METAL_RT_ASK_PERCENT").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0));
        if let (Some(built), true) = (&built, percent > 0) {
            // SAFETY: as above.
            unsafe { (ask as *mut u64).write_unaligned((built.object.size * percent / 100).next_multiple_of(256)) };
            ASKS[0].fetch_add(1, Ordering::Relaxed);
            continue;
        }
        match (built, place) {
            (Some(built), Some(place)) if built.compacted.is_some() => {
                let slot = built.compacted.as_ref().map_or(0, |s| s.0);
                copies.push((slot, place, ask));
                ASKS[0].fetch_add(1, Ordering::Relaxed);
                kept.push(Kept::Built(built));
            }
            _ => {
                ASKS[1].fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    for (slot, place, ask) in copies {
        stream.copy((sizes.buffer.handle(), slot), (place.handle, place.offset), 4);
        stream.fix_place(2, 3, ask, 4);
        stream.note_answer(ask);
        written.push(ask);
    }
    kept
}

/// Metal's sizes (the structure, its build's scratch, a refit's scratch) of a structure
/// described without its buffers, for a prebuild (`crate::rt::prebuild`): a bottom level of
/// `described` geometries as [`place`] would give them to the build (the console's formats as
/// decoded), or a top level of `count` instances. `None` without the device or its ray tracing.
pub(crate) fn prebuild_sizes(top: bool, flags: u32, count: u32, described: &[crate::rt::Described]) -> Option<[u64; 3]> {
    let m = super::metal()?;
    let words: Vec<RtGeometry> = described
        .iter()
        .map(|d| {
            let triangles = if d.vertices == 0 || d.vb == 0 {
                0
            } else if d.index_format == 0 {
                d.vertices / 3
            } else {
                d.indices / 3
            };
            let (stride, format) = if d.vertex_format == 16 || (d.vertex_format == 6 && sanitize_float3_on()) {
                (12, FLOAT3)
            } else {
                (d.stride, attribute(d.vertex_format).unwrap_or(FLOAT3))
            };
            let kind = match d.index_format {
                0 => 0,
                42 => 2,
                _ => 1,
            };
            [0, 0, stride, format, 0, 0, kind, u64::from(triangles), u64::from(d.flags & 1 != 0), 0, 0, 0, 0]
        })
        .collect();
    if !top && words.iter().all(|w| w[7] == 0) {
        // No triangle: the stand-in is named in its place; the title is told a small structure.
        return Some([256, 256, 256]);
    }
    let u = usage(flags, top);
    let tlas_cache_on = rt_v6_on() || small_tlas_skip_on();
    if top && size_reuse() && tlas_cache_on {
        let key_count = u64::from(count.max(1));
        if let Some(cached) = tlas_size_lookup(u, key_count) {
            SIZE_HITS.fetch_add(1, Ordering::Relaxed);
            return Some(cached);
        }
    }
    let mut desc = [RtDesc {
        top: u64::from(top),
        count: if top { u64::from(count.max(1)) } else { words.len() as u64 },
        geometries: words.as_ptr() as u64,
        usage: u,
        ..Default::default()
    }];
    if m.structure_sizes(&mut desc) && desc[0].size > 0 {
        let out = [desc[0].size, desc[0].scratch, desc[0].refit_scratch];
        if top && size_reuse() && tlas_cache_on {
            tlas_size_store(u, desc[0].count, out);
        }
        Some(out)
    } else {
        None
    }
}

static SIZE_HITS: AtomicU64 = AtomicU64::new(0);
static REFRESHES: AtomicU64 = AtomicU64::new(0);

/// Fields that determine the triangle descriptor in the bridge's rt_bottom.
/// Offsets and buffer identities select data, not the size of the hierarchy.
fn layout(w: &RtGeometry) -> [u64; 6] {
    [w[7], w[6], w[3], w[2], w[8], u64::from(w[9] != 0)]
}

fn size_reuse() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("WINMAC_METAL_RT_REUSE_SIZES").is_ok_and(|v| v.trim() == "0"))
}

fn refresh_interval() -> u32 {
    if test_switch(1) {
        return u32::from(test_switch(8));
    }
    static EVERY: OnceLock<u32> = OnceLock::new();
    *EVERY.get_or_init(|| std::env::var("WINMAC_METAL_RT_REBUILD_EVERY").ok()
        .and_then(|v| v.trim().parse().ok()).unwrap_or(0))
}

/// Spread the first rebuild over the interval, then rebuild every N eligible
/// updates. An address only chooses the phase. Every update still reads fresh data.
fn refresh_due(dest: u64, previous: u32, interval: u32) -> bool {
    if interval == 0 {
        return false;
    }
    let phase = ((dest >> 8).wrapping_mul(0x9e3779b97f4a7c15) >> 32) as u32 % interval;
    (u64::from(previous) + u64::from(phase) + 1) % u64::from(interval) == 0
}

/// A job placed: its geometries' words and their fix-ups, its triangles, and any refit cache state.
struct Placed {
    job: Job,
    words: Vec<RtGeometry>,
    fixes: Vec<(usize, u64, u64)>,
    triangles: u64,
    prior: Option<Arc<Built>>,
    cached_ib: Option<Arc<CachedIndices>>,
}

/// Query only layouts without a previous result, keeping the build order intact.
fn query_missing(descs: &mut [RtDesc], query: impl FnOnce(&mut [RtDesc]) -> bool) -> bool {
    let hits = descs.iter().filter(|d| d.size != 0).count();
    if hits == 0 {
        return descs.is_empty() || query(descs);
    }
    SIZE_HITS.fetch_add(hits as u64, Ordering::Relaxed);
    if hits == descs.len() {
        return true;
    }
    let mut pending: Vec<_> = descs.iter().copied().filter(|d| d.size == 0).collect();
    if !query(&mut pending) {
        return false;
    }
    for (d, result) in descs.iter_mut().filter(|d| d.size == 0).zip(pending) {
        *d = result;
    }
    true
}

/// Records `jobs` into `stream` in their order, and maps what they build. Returns what the
/// commands name. Inside `memory::collecting`, the title memory the builds read is pinned
/// with the stream.
#[cfg(test)]
pub(crate) fn record_jobs(m: &Metal, stream: &mut Stream, jobs: Vec<Job>, rehydrate: bool) -> Vec<Kept> {
    record_jobs_with_asks(m, stream, jobs, rehydrate, &[])
}

fn record_jobs_with_asks(
    m: &Metal,
    stream: &mut Stream,
    jobs: Vec<Job>,
    rehydrate: bool,
    asks: &[(u64, u64)],
) -> Vec<Kept> {
    let mut kept = Vec::new();
    // Title memory that is no longer mapped when the list is submitted resolves to this
    // buffer (`memory::resolve`); the library builds a geometry that names it with no
    // triangle and reads a decode pass's source there as zeros.
    let unmapped = super::pages::scratch().map_or(0, |(handle, _)| handle);
    let refuse_all = |jobs: &[Job]| {
        count(C_NO_MEMORY, jobs.len() as u64);
        for j in jobs {
            ended(j.dest);
        }
    };
    let Some(stand) = stand_in(m) else {
        refuse_all(&jobs);
        return kept;
    };
    // The transforms of the call, 48 bytes each, in one buffer.
    let transforms = jobs.iter().flat_map(|j| &j.geometries).filter(|g| g.transform.is_some() && g.triangles() > 0).count();
    let matrices = if transforms > 0 {
        let Some(b) = Buffer::new_transient(m, 48 * transforms, 0) else {
            refuse_all(&jobs);
            return kept;
        };
        count(C_TRANSFORMS, transforms as u64);
        kept.push(Kept::Buffer(b.clone()));
        Some(b)
    } else {
        None
    };
    // Pre-plan per-job standing structures and persistent format-53 index caches when
    // `WINMAC_METAL_RT_REFIT_CACHE=1` is active (strictly untouched when off).
    let use_refit_cache = refit_cache_on();
    let use_ib_cache = use_refit_cache && size_reuse();
    let interval = refresh_interval();
    enum IbPlan {
        Transient,
        Reused(Arc<CachedIndices>, u64),
        Populate(Arc<Buffer>),
    }
    let mut seen_dests = HashSet::with_capacity(if use_refit_cache { jobs.len() } else { 0 });
    let mut job_plans: Vec<(Option<Arc<Built>>, IbPlan)> = Vec::with_capacity(jobs.len());
    let mut decoded_len = 0u64;
    for job in &jobs {
        let first_for_dest = !use_refit_cache || seen_dests.insert(job.dest);
        let prior = if use_refit_cache && first_for_dest && !job.top {
            structure(job.dest)
        } else {
            None
        };
        let job_usage = usage(job.flags, job.top);
        let plan = if use_ib_cache && first_for_dest && !job.top && (job_usage & 1 != 0) {
            if let Some((ci, hits)) = prior.as_deref().and_then(|s| reusable_cached_ib(s, job, job_usage, interval)) {
                IbPlan::Reused(ci, hits)
            } else {
                let ib_bytes = format53_bytes(job);
                match (ib_bytes > 0).then(|| Buffer::new(m, ib_bytes as usize)).flatten() {
                    Some(buf) => IbPlan::Populate(buf),
                    None => IbPlan::Transient,
                }
            }
        } else {
            IbPlan::Transient
        };
        let skip_fmt53 = !matches!(plan, IbPlan::Transient);
        decoded_len += job.geometries.iter().map(|g| decoded_bytes_with(g, skip_fmt53)).sum::<u64>();
        job_plans.push((prior, plan));
    }
    // Decoded indices ([`decoded_indices`]) and positions (12 bytes a vertex): one buffer for
    // the call's transient passes. Without one, the structures that need it get none.
    let mut jobs_with_plans: Vec<(Job, Option<Arc<Built>>, IbPlan)> = jobs
        .into_iter()
        .zip(job_plans)
        .map(|(j, (pr, pl))| (j, pr, pl))
        .collect();
    let mut decoded = if decoded_len > 0 {
        match Buffer::new_transient(m, decoded_len as usize, 0) {
            Some(buffer) => Some(Decoded { buffer, at: 0, passes: Vec::new() }),
            None => {
                jobs_with_plans.retain(|(j, _, pl)| {
                    let skip_fmt53 = !matches!(pl, IbPlan::Transient);
                    let needs = j.geometries.iter().any(|g| decoded_bytes_with(g, skip_fmt53) > 0);
                    if needs {
                        count(C_NO_MEMORY, 1);
                        ended(j.dest);
                    }
                    !needs
                });
                None
            }
        }
    } else {
        None
    };
    let mut extra_passes: Vec<Pass> = Vec::new();
    let mut matrix = 0usize;
    let mut placed = Vec::with_capacity(jobs_with_plans.len());
    for (job, prior, plan) in jobs_with_plans {
        let mut p = Placed { job, words: Vec::new(), fixes: Vec::new(), triangles: 0, prior, cached_ib: None };
        let mut refused = None;
        let passes = decoded.as_ref().map_or(0, |d| d.passes.len());
        let extra_mark = extra_passes.len();
        let mut pop_at = 0u64;
        let mut pop_geoms = Vec::new();
        let mut geom_tf_acc = [0u64; 13];
        for (i, g) in p.job.geometries.iter().enumerate() {
            let transform = match (&matrices, &g.transform) {
                (Some(b), Some((_, bytes))) if g.triangles() > 0 => {
                    let valid = record_tf_diag_local(&mut geom_tf_acc, bytes);
                    if sanitize_transform_on() && !valid {
                        b.write(48 * matrix, &[0u32; 12]);
                    } else {
                        b.write(48 * matrix, bytes);
                    }
                    matrix += 1;
                    Some((b.handle, 48 * (matrix as u64 - 1)))
                }
                _ => None,
            };
            if crate::mac_switches::metal_rt_check() {
                check(p.job.dest, i, g);
            }
            let fmt53 = match &plan {
                IbPlan::Transient => Format53Mode::Transient,
                IbPlan::Reused(ci, _) => Format53Mode::Reused((ci.buffer.handle, ci.geometries[i].out)),
                IbPlan::Populate(buf) => Format53Mode::Populate {
                    buffer: buf.handle,
                    at: &mut pop_at,
                    passes: &mut extra_passes,
                    geoms: &mut pop_geoms,
                },
            };
            match place(g, &stand.vertices, transform, decoded.as_mut(), fmt53) {
                Ok((words, fixes)) => {
                    p.triangles += words[7];
                    p.words.push(words);
                    // The operand of the geometry's first word in the command.
                    p.fixes.extend(fixes.into_iter().map(|(operand, at, len)| (RT_BOTTOM_HEAD + RT_GEOMETRY * i + operand, at, len)));
                }
                Err(r) => {
                    refused = Some(r);
                    break;
                }
            }
        }
        flush_tf_diag(&GEOM_TF_DIAG, &geom_tf_acc);
        match refused {
            Some(r) => {
                r.count();
                ended(p.job.dest);
                // A refused structure's passes are not run.
                if let Some(d) = decoded.as_mut() {
                    d.passes.truncate(passes);
                }
                extra_passes.truncate(extra_mark);
            }
            None => {
                match plan {
                    IbPlan::Transient => {}
                    IbPlan::Reused(ci, hits) => {
                        REFIT_CACHE[0].fetch_add(hits, Ordering::Relaxed);
                        kept.push(Kept::Buffer(ci.buffer.clone()));
                        p.cached_ib = Some(ci);
                    }
                    IbPlan::Populate(buf) => {
                        if p.triangles > 0 {
                            kept.push(Kept::Buffer(buf.clone()));
                            p.cached_ib = Some(Arc::new(CachedIndices { buffer: buf, geometries: pop_geoms }));
                        } else {
                            extra_passes.truncate(extra_mark);
                        }
                    }
                }
                placed.push(p);
            }
        }
    }
    // The device's sizes, one call for the call's structures. A bottom level with no triangle
    // is not built: the stand-in is named in its place.
    let mut descs: Vec<RtDesc> = placed
        .iter()
        .filter(|p| p.job.top || p.triangles > 0)
        .map(|p| {
            let usage = usage(p.job.flags, p.job.top);
            let mut desc = RtDesc {
                top: u64::from(p.job.top),
                count: if p.job.top { p.job.instances.len().max(1) as u64 } else { p.words.len() as u64 },
                geometries: p.words.as_ptr() as u64,
                usage,
                ..Default::default()
            };
            let cached_prior;
            let want_reuse = (p.job.top || (usage & 1 != 0 && p.job.flags & 0x20 != 0)) && size_reuse();
            let prior_ref = match &p.prior {
                Some(s) => Some(s.as_ref()),
                None if want_reuse => {
                    cached_prior = structure(p.job.dest);
                    cached_prior.as_deref()
                }
                None => None,
            };
            // `rt_top`'s only variable sizing inputs are `maxInstanceCount` and `usage` (cb7cbd6).
            if want_reuse
                && let Some(s) = prior_ref
                && s.top == p.job.top && s.usage == usage && s.sizes[0] > 0
                && match s.top {
                    true => s.members.max(1) == desc.count,
                    false => s.shape.iter().copied().eq(p.words.iter().map(layout)),
                }
            {
                [desc.size, desc.scratch, desc.refit_scratch] = s.sizes;
            } else if p.job.top && size_reuse() && (rt_v6_on() || small_tlas_skip_on())
                && let Some(cached) = tlas_size_lookup(usage, desc.count)
            {
                [desc.size, desc.scratch, desc.refit_scratch] = cached;
            }
            desc
        })
        .collect();
    if !query_missing(&mut descs, |pending| m.structure_sizes(pending)) {
        refuse_all(&placed.into_iter().map(|p| p.job).collect::<Vec<_>>());
        return kept;
    }
    if size_reuse() && (rt_v6_on() || small_tlas_skip_on()) {
        for d in &descs {
            if d.top != 0 && d.size > 0 {
                tlas_size_store(d.usage, d.count, [d.size, d.scratch, d.refit_scratch]);
            }
        }
    }
    // The passes go on the list ahead of the call's builds: the bridge runs them in a compute
    // encoder that ends before the builds' encoder begins, and each encoder waits for the one
    // before it, so a build reads what its pass wrote in the same submission.
    // The call's index passes first, then its position passes: one change of
    // pipeline a call.
    if decoded.is_some() || !extra_passes.is_empty() {
        let mut all_passes = extra_passes;
        if let Some(d) = decoded {
            all_passes.extend(d.passes);
            kept.push(Kept::Buffer(d.buffer));
        }
        all_passes.sort_by_key(|p| p.pass as u8);
        for p in &all_passes {
            match p.pass {
                RtPass::Indices | RtPass::Positions => {
                    stream.rt_decode(p.pass, p.source, p.dest, p.count, p.argument, p.most, unmapped);
                }
                RtPass::Float3Positions => {
                    stream.rt_float3_positions(p.source, p.dest, p.count, p.argument, unmapped);
                }
                RtPass::PlainIndices16 => {
                    stream.rt_plain_indices16(p.source, p.dest, p.count, p.most, unmapped);
                }
                RtPass::PlainIndices32 => {
                    stream.rt_plain_indices32(p.source, p.dest, p.count, p.most, unmapped);
                }
            }
            stream.fix_place(1, 2, p.va, p.len);
            match p.pass {
                RtPass::Indices | RtPass::PlainIndices16 | RtPass::PlainIndices32 => count(C_DECODED, 1),
                RtPass::Positions | RtPass::Float3Positions => {
                    count(C_POSITIONS, 1);
                    count(C_POSITION_VERTICES, u64::from(p.count));
                }
            }
        }
    }
    // B2a (`WINMAC_METAL_RT_DIAG=1`, default 0): count-only GPU RT geometry audit into 8192x128B ring,
    // emitted after `K_RT_DECODE` passes so decoded index buffers are visible; zero geometry mutation.
    let diag_keys = if rt_diag_on() {
        emit_rt_diag_passes(m, stream, &placed, rehydrate, unmapped, &mut kept)
    } else {
        Vec::new()
    };
    // The copies of the bottom levels' positions, after the decode passes whose output they read.
    // Allocate/recycle all disjoint pool ranges first, then sort ascending by `range.at` before
    // emitting `K_RT_POSITIONS` so `start >= run->end` holds 100% of the time in `rt_continue()`.
    let pool = pool();
    let mut desc_idx = 0usize;
    let mut copy_emits: Vec<(usize, u64, bool)> = Vec::new();
    let copies: Vec<(Option<Arc<Range>>, Option<Arc<Mutex<RefitPool>>>)> = placed
        .iter()
        .enumerate()
        .map(|(idx, p)| {
            if !p.job.top && p.triangles == 0 {
                return (None, None);
            }
            let desc = descs.get(desc_idx).copied().unwrap_or_default();
            desc_idx += 1;
            match pool {
                Some(pool) if !p.job.top && p.triangles > 0 => {
                    let is_refit = use_refit_cache
                        && p.job.flags & 0x20 != 0
                        && desc.usage & 1 != 0
                        && p.prior.as_ref().is_some_and(|s| {
                            !s.top
                                && !s.empty
                                && !s.shared
                                && s.usage == desc.usage
                                && s.object.size >= desc.size
                                && s.shape.iter().copied().eq(p.words.iter().map(layout))
                                && !refresh_due(p.job.dest, s.updates, interval)
                        });
                    let (range, rp, write_header) = alloc_or_recycle_copy(
                        pool,
                        p,
                        desc.usage & 1 != 0,
                        is_refit,
                        p.prior.as_deref(),
                    );
                    if let Some(ref r) = range {
                        copy_emits.push((idx, r.at, write_header));
                    }
                    (range, rp)
                }
                _ => (None, None),
            }
        })
        .collect();
    let as_opt = rt_as_opt();
    if let Some(pool) = pool
        && !copy_emits.is_empty()
    {
        if as_opt && copy_emits.len() > 1 {
            copy_emits.sort_unstable_by_key(|&(_, at, _)| at);
            RT_AS_OPT_STATS[1].fetch_add(copy_emits.len() as u64, Ordering::Relaxed);
        }
        for (idx, at, write_header) in copy_emits {
            let p = &placed[idx];
            let header = 4 * (p.words.len() as u64 + 2);
            let head = record_copy_passes(pool, stream, p, unmapped, at, header);
            if write_header {
                // SAFETY: `at` owns `[at .. at + header)` in the pool's memory, disjoint from every
                // other active range and untouched by the GPU copy passes (which write from `header`).
                unsafe {
                    std::ptr::copy_nonoverlapping(head.as_ptr().cast::<u8>(), pool.cpu(at), 4 * head.len());
                }
            }
        }
    }
    if auto_compact_on() {
        let now_frame = crate::frame::current();
        let batch_new_blas = placed
            .iter()
            .filter(|p| !p.job.top && p.triangles > 0 && (p.job.flags & 0x20 == 0))
            .count() as u64;
        let frame_new_blas = if batch_new_blas > 0 {
            note_new_blas_builds_on_frame(now_frame, batch_new_blas)
        } else {
            new_blas_builds_on_frame(now_frame)
        };
        if placed.iter().any(|p| p.job.top) {
            step_auto_compact(m, stream, &placed, asks, frame_new_blas, &mut kept);
        }
    }
    // mac (`WINMAC_METAL_RT_HEAP_TIDY`): beside the bottom levels' builds, which the top levels wait for anyway.
    if tidy::emptying() && placed.iter().any(|p| !p.job.top && p.triangles > 0) {
        tidy::copies(m, stream, |dest| placed.iter().any(|p| p.job.dest == dest) || asks.iter().any(|&(name, _)| name == dest), &mut kept);
    }
    let mut moved_out = 0;
    let mut sized = descs.into_iter();
    // Defer `stream.rt_size()` queries until AFTER all `K_BUILD_BOTTOM` commands in this batch so
    // Metal 4's `m4_as_seen` hazard check drains the AS stage ONCE instead of serializing every
    // streamed/rehydrated BLAS build behind a per-BLAS `M4_C_BARRIER(AccelerationStructure)`.
    let mut pending_sizes: Vec<(Handle, u64)> = Vec::new();
    let mut pending_size_handles: std::collections::HashSet<Handle> = std::collections::HashSet::new();
    let top_batch = rt_top_batch();
    let mut pending_tops: Vec<PendingTop> = Vec::new();
    for ((idx, p), (copy, refit_pool)) in placed.into_iter().enumerate().zip(copies) {
        let diag_key = diag_keys.get(idx).copied().unwrap_or((0, 0));
        let Placed { job, words, fixes, triangles, prior, cached_ib } = p;
        if !job.top && triangles == 0 {
            count(C_EMPTY, 1);
            let built = Arc::new(Built {
                object: stand.object.clone(),
                top: false,
                empty: true,
                shared: false,
                usage: 0,
                data: None,
                holds: Vec::new(),
                members: 0,
                positions: None,
                ranges: Vec::new(),
                side: None,
                shape: Vec::new(),
                sizes: [0; 3],
                updates: 0,
                compacted: None,
                cached_ib: None,
                refit_pool: None,
                auto_compacted: false,
                stale_memo: AtomicU64::new(0),
                handed: AtomicU64::new(0),
                small_tlas_fp: None,
                diag_key: (0, 0),
                tlas_gen: 0,
                table: None,
            });
            map_insert(job.dest, built);
            continue;
        }
        let Some(desc) = sized.next() else { break };
        // Into the object that stands at the address when it is this level's and large
        // enough, as the console builds in place; else a new one, and the old one goes when
        // nothing names it.
        let ordered = job.top && crate::mac_switches::metal_rt_ordered();
        let standing = prior
            .or_else(|| structure(job.dest))
            .filter(|s| s.top == job.top && !s.empty && !s.shared && !s.auto_compacted && s.usage == desc.usage && s.object.size >= desc.size)
            .filter(|s| !ordered || s.side.as_ref().is_some_and(|(_, capacity)| *capacity >= job.instances.len()));
        // mac (`WINMAC_METAL_RT_HEAP_TIDY`): not where it stands if that heap is being emptied and another has the room.
        let mut elsewhere = None;
        let standing = standing.filter(|s| {
            elsewhere = tidy::elsewhere(m, &s.object, desc.size, job.top, desc.usage & 1 != 0, &mut moved_out);
            elsewhere.is_none()
        });
        let mut side = standing.as_ref().and_then(|s| s.side.clone()).filter(|_| ordered);
        // `WINMAC_METAL_RT_SMALL_TLAS_SKIP=1`: byte-exact dirty-skip for small static TLASes
        // (`n <= SMALL_TLAS_SKIP_MAX`) whose resolved instance descriptors and referenced BLAS
        // identities/epochs/positions-offsets are 100% unchanged from the already-submitted standing TLAS.
        let small_tlas_fp = if job.top
            && small_tlas_skip_on()
            && job.instances.len() <= SMALL_TLAS_SKIP_MAX
            && !crate::mac_switches::metal_rt_view()
        {
            let fp = {
                let guard = map_read();
                compute_small_tlas_fingerprint(desc.usage, &job.instances, stand.object.id, &guard)
            };
            let checked = SMALL_TLAS_SKIP_STATS[1].fetch_add(1, Ordering::Relaxed) + 1;
            if let Some(ref s) = standing
                && s.members == job.instances.len() as u64
                && s.object.submitted.load(Ordering::Acquire)
                && s.data.is_some()
                && (!ordered || s.side.is_some())
                && s.small_tlas_fp.as_ref() == Some(&fp)
                && !pending_tops.iter().any(|pt| pt.dest == job.dest || pt.object == s.object.handle)
            {
                let skipped = SMALL_TLAS_SKIP_STATS[0].fetch_add(1, Ordering::Relaxed) + 1;
                if skipped == 1 || skipped == 500 || skipped % 10_000 == 0 {
                    tracing::info!(
                        skipped,
                        checked,
                        instances = job.instances.len(),
                        "WINMAC_METAL_RT_SMALL_TLAS_SKIP: byte-exact small-TLAS dirty-skip stats"
                    );
                }
                kept.push(Kept::Built(s.clone()));
                tlas_diag_pre_skipped(job.instances.len());
                continue;
            }
            Some(fp)
        } else {
            None
        };
        // Stage 3: an update where the structure stands, built to be refitted, of the same geometries.
        let shape: Vec<_> = words.iter().map(layout).collect();
        let eligible = job.flags & 0x20 != 0 && standing.as_ref().is_some_and(|s| s.usage & 1 != 0 && s.shape == shape);
        let previous = standing.as_ref().map_or(0, |s| s.updates);
        let refresh = eligible && refresh_due(job.dest, previous, interval);
        let refit = eligible && !refresh;
        let updates = if eligible { previous.wrapping_add(1) } else { 0 };
        if job.flags & 0x20 != 0 {
            if refit {
                STAGE3[0].fetch_add(1, Ordering::Relaxed);
            } else if refresh {
                REFRESHES.fetch_add(1, Ordering::Relaxed);
                count(C_UPDATES, 1);
            } else {
                STAGE3[1].fetch_add(1, Ordering::Relaxed);
                count(C_UPDATES, 1);
            }
        }
        fn cow_blas_enabled() -> bool {
            static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *ON.get_or_init(|| crate::switch::on("WINMAC_RT_COW_BLAS"))
        }
        let cow_blas = cow_blas_enabled()
            && !job.top
            && !refit
            && standing.as_ref().is_some_and(|s| Arc::strong_count(&s.object) > 1);
        let tlas_gen = if job.top {
            standing
                .as_ref()
                .map(|s| s.tlas_gen)
                .filter(|&g| g != 0)
                .unwrap_or_else(next_tlas_gen)
        } else {
            0
        };
        let standing_slot = (!cow_blas).then(|| standing.as_ref().and_then(|s| s.compacted.clone())).flatten();
        let object = match standing {
            Some(s) if !cow_blas => {
                count(C_IN_PLACE, 1);
                if let Some(r) = &s.positions
                    && !copy.as_ref().is_some_and(|c| Arc::ptr_eq(r, c))
                {
                    if !r.stale.swap(true, Ordering::AcqRel) {
                        bump_stale_epoch();
                    }
                }
                s.object.clone()
            }
            Some(_) | None => match elsewhere.take().or_else(|| {
                let size = if job.top { top_object_size(desc.size, top_room()) } else { desc.size };
                (desc.size > 0).then(|| Object::new_hint(m, size, job.top || (desc.usage & 1 != 0))).flatten()
            }) {
                Some(o) => {
                    if job.top {
                        // A line for each: the frame a list recorded before it still names the old one in.
                        tracing::info!(
                            frame = crate::frame::current(),
                            dest = format_args!("{:#x}", job.dest),
                            instances = job.instances.len(),
                            needs = desc.size,
                            size = o.size,
                            "metal rt: a top level's new object"
                        );
                    }
                    o
                }
                None => {
                    count(C_NO_MEMORY, 1);
                    if job.top {
                        tlas_diag_failed(job.instances.len());
                    }
                    ended(job.dest);
                    continue;
                }
            },
        };
        let built = if job.top {
            if !pending_sizes.is_empty()
                && let Some(sizes) = sizes()
            {
                let n = pending_sizes.len() as u64;
                for (handle, slot_off) in pending_sizes.drain(..) {
                    stream.rt_size(handle, (sizes.buffer.handle(), slot_off));
                }
                pending_size_handles.clear();
                RT_AS_OPT_STATS[0].fetch_add(n, Ordering::Relaxed);
            }
            let Some((data, holds, view, ranges, tlas_diag_info)) = instances(m, &job, &object, stand) else {
                count(C_NO_MEMORY, 1);
                tlas_diag_failed(job.instances.len());
                ended(job.dest);
                continue;
            };
            let n = job.instances.len() as u64;
            if ordered && side.is_none() {
                // The object's own buffer: the header once, here; the rest by each build's copies.
                let capacity = top_capacity(n as usize, top_room());
                let Some(made) = Buffer::new(m, side_array_at(capacity) + 4 * capacity) else {
                    count(C_NO_MEMORY, 1);
                    tlas_diag_failed(job.instances.len());
                    ended(job.dest);
                    continue;
                };
                made.write(0, &[object.id, made.gpu + CONTRIBUTIONS_AT as u64]);
                side = Some((made, capacity));
            }
            let side_h = side.as_ref().filter(|_| n > 0).map(|(s, _)| s.handle);
            let defer_side_copy = top_batch && rt_v6_on();
            if top_batch
                && pending_tops
                    .iter()
                    .any(|p| p.conflicts_with(job.dest, object.handle, data.handle, side_h))
            {
                flush_pending_tops(stream, &mut pending_tops);
            }
            if !defer_side_copy
                && let Some((side, capacity)) = side.as_ref().filter(|_| n > 0)
            {
                stream.copy((data.handle, CONTRIBUTIONS_AT as u64), (side.handle, CONTRIBUTIONS_AT as u64), 4 * n);
                stream.copy((data.handle, array_at(n as usize) as u64), (side.handle, side_array_at(*capacity) as u64), 4 * n);
            }
            if top_batch {
                pending_tops.push(PendingTop {
                    dest: job.dest,
                    object: object.handle,
                    usage: desc.usage,
                    scratch: desc.scratch,
                    data: data.handle,
                    records_off: records_at(n as usize) as u64,
                    count_off: COUNT_AT as u64,
                    most: n.max(1),
                    side: side_h,
                    side_copy: if defer_side_copy {
                        side.as_ref().filter(|_| n > 0).map(|(s, cap)| (s.handle, n, *cap))
                    } else {
                        None
                    },
                    view,
                });
                if view.is_some() {
                    flush_pending_tops(stream, &mut pending_tops);
                }
            } else {
                stream.build_top(object.handle, desc.usage, desc.scratch, (data.handle, records_at(n as usize) as u64), (data.handle, COUNT_AT as u64), n.max(1));
            }
            count(C_TOPS, 1);
            if let Some((hash, base_ns, hash_ns)) = tlas_diag_info {
                tlas_diag_recorded(
                    job.dest,
                    tlas_gen,
                    desc.usage,
                    job.instances.len(),
                    hash,
                    base_ns,
                    hash_ns,
                );
            }
            let built = Arc::new(Built { object, top: true, empty: false, shared: false, usage: desc.usage, data: Some(data), holds, members: n, positions: None, ranges, side, shape: Vec::new(), sizes: [desc.size, desc.scratch, desc.refit_scratch], updates: 0, compacted: None, cached_ib: None, refit_pool: None, auto_compacted: false, stale_memo: AtomicU64::new(0), handed: AtomicU64::new(0), small_tlas_fp, diag_key: (0, 0), tlas_gen, table: late::keep(&job) });
            if !top_batch
                && let Some(view) = view
            {
                stream.rt_view(built.object.handle, None, VIEW_SIZE, view);
            }
            built
        } else {
            flush_pending_tops(stream, &mut pending_tops);
            // Drain deferred `rt_size` queries before an in-place BLAS rebuild/refit of the
            // same handle so the earlier query never reads post-rebuild BVH state (`39d48def`).
            // Unrelated handles remain batched.
            if pending_size_handles.remove(&object.handle)
                && let Some(sizes) = sizes()
            {
                let mut drained = 0u64;
                let mut i = 0;
                while i < pending_sizes.len() {
                    if pending_sizes[i].0 == object.handle {
                        let (handle, slot_off) = pending_sizes.remove(i);
                        stream.rt_size(handle, (sizes.buffer.handle(), slot_off));
                        drained += 1;
                    } else {
                        i += 1;
                    }
                }
                if drained > 0 {
                    RT_AS_OPT_STATS[0].fetch_add(drained, Ordering::Relaxed);
                    let prev = RT_AS_OPT_STATS[2].fetch_add(1, Ordering::Relaxed);
                    if prev == 0 {
                        tracing::info!(
                            handle = format_args!("{:#x}", object.handle),
                            drained,
                            "rt_as_opt: drained matching pending_sizes before in-place BLAS rebuild/refit (39d48def)"
                        );
                    }
                }
            }
            if count_flags() {
                let i = (job.flags & 63) as usize;
                BUILD_COUNTS[i].fetch_add(1, Ordering::Relaxed);
                TRI_COUNTS[i].fetch_add(triangles as u64, Ordering::Relaxed);
            }
            object.content_epoch.fetch_add(1, Ordering::Release);
            if refit {
                stream.build_bottom(object.handle, desc.usage | RT_REFIT, desc.refit_scratch.max(256), unmapped, &words);
            } else {
                stream.build_bottom(object.handle, desc.usage, desc.scratch, unmapped, &words);
            }
            for (operand, at, len) in fixes {
                stream.fix_place(operand, operand + 1, at, len);
            }
            if super::memory::dual_va_diag_on() {
                let kind = if refit { 2 } else { 1 };
                for g in &job.geometries {
                    let d = &g.described;
                    if g.vertex_len > 0 && super::memory::has_owned_span(d.vb, g.vertex_len) {
                        super::memory::note_dual_va_hit(kind, job.dest, d.vb, g.vertex_len);
                    }
                    if d.index_format != 0 && g.index_len > 0 && super::memory::has_owned_span(d.ib, g.index_len) {
                        super::memory::note_dual_va_hit(kind, job.dest, d.ib, g.index_len);
                    }
                }
            }
            // Stage 3: a full build that allows compaction (D3D12's flag 2) has its compacted size written.
            // (`WINMAC_METAL_RT=only`: every full build unless `WINMAC_METAL_RT_STREAM_OPT=1` gates it to
            // `ALLOW_COMPACTION` or structures explicitly queried in `asks`; `WINMAC_METAL_RT_AUTO_COMPACT=1`
            // also queries static non-`ALLOW_UPDATE` BLAS builds >= 4 KiB once at initial build/rehydrate.)
            let in_asks = !asks.is_empty() && asks.iter().any(|&(name, _)| name == job.dest);
            let auto_cand = is_auto_compact_candidate(
                auto_compact_on(),
                false,
                refit,
                job.flags,
                desc.usage,
                compact_on(),
                desc.size,
            );
            let want_size = auto_cand
                || needs_compacted_size(
                    refit,
                    job.flags,
                    compact_on(),
                    crate::mac_switches::metal_rt_only(),
                    rt_stream_opt(),
                    in_asks,
                );
            let compacted = if want_size { SizeSlot::take() } else { None };
            if let Some(ref slot) = compacted {
                if as_opt {
                    pending_sizes.push((object.handle, slot.0));
                    pending_size_handles.insert(object.handle);
                } else if let Some(sizes) = sizes() {
                    stream.rt_size(object.handle, (sizes.buffer.handle(), slot.0));
                }
            }
            // (a refit keeps the size its build wrote)
            let compacted = compacted.or_else(|| standing_slot.clone().filter(|_| refit));
            count(C_BOTTOMS, 1);
            count(C_TRIANGLES, triangles);
            let built = Arc::new(Built { object, top: false, empty: false, shared: false, usage: desc.usage, data: None, holds: Vec::new(), members: triangles, positions: copy, ranges: Vec::new(), side: None, shape, sizes: [desc.size, desc.scratch, desc.refit_scratch], updates, compacted, cached_ib, refit_pool, auto_compacted: false, stale_memo: AtomicU64::new(0), handed: AtomicU64::new(0), small_tlas_fp: None, diag_key, tlas_gen: 0, table: None });
            if auto_cand && built.compacted.is_some() {
                enqueue_auto_compact(job.dest, &built);
            }
            built
        };
        if rehydrate {
            count(C_REHYDRATES, 1);
        }
        kept.push(Kept::Building(built.clone()));
        map_insert(job.dest, built);
    }
    flush_pending_tops(stream, &mut pending_tops);
    if !pending_sizes.is_empty()
        && let Some(sizes) = sizes()
    {
        let n = pending_sizes.len() as u64;
        for (handle, slot_off) in pending_sizes {
            stream.rt_size(handle, (sizes.buffer.handle(), slot_off));
        }
        let prev = RT_AS_OPT_STATS[0].fetch_add(n, Ordering::Relaxed);
        if prev == 0 || (prev + n) / 5_000 > prev / 5_000 {
            tracing::info!(
                sizes_deferred = prev + n,
                pos_sorted = RT_AS_OPT_STATS[1].load(Ordering::Relaxed),
                blas_rebuild_size_drains = RT_AS_OPT_STATS[2].load(Ordering::Relaxed),
                "rt_as_opt: deferred rt_size & monotonic K_RT_POSITIONS sort stats"
            );
        }
    }
    kept
}

/// A top level's buffer: the converter's header at 0 (64 bytes: the structure's resource ID,
/// the GPU address of the contributions), the instance count at [`COUNT_AT`], the
/// contributions at [`CONTRIBUTIONS_AT`] (a dword an instance), then the 72-byte records.
const COUNT_AT: usize = 64;
const CONTRIBUTIONS_AT: usize = 128;

/// Where the records of a top level of `n` instances begin: on 64 bytes, which Metal's
/// validation layer asks of an instance descriptor buffer's offset (found with it in the game;
/// they were on 16 until Stage 3).
fn records_at(n: usize) -> usize {
    (CONTRIBUTIONS_AT + 4 * n).next_multiple_of(64)
}

/// Where the instance array of a top level of `n` instances begins, after its records.
fn array_at(n: usize) -> usize {
    (records_at(n) + 72 * n.max(1)).next_multiple_of(16)
}

/// Metal's `MTLIndirectAccelerationStructureInstanceDescriptor`: a 3x4 transform (row-major
/// here, as D3D12 has it), options, mask, intersection function table offset, user ID, the
/// bottom level's resource ID.
#[repr(C)]
#[derive(Clone, Copy)]
struct Record {
    transform: [u32; 12],
    options: u32,
    mask: u32,
    table: u32,
    user: u32,
    bottom: u64,
}
const _: () = assert!(size_of::<Record>() == 72);

/// Validates a TLAS instance's `3x4` transform (`d[..12]`): when valid and `named_id` is `Some(id)`,
/// keeps the transform, `id`, and the title's 8-bit `mask` (`d[12] >> 24`); when invalid (any float
/// non-finite or `|f| > 100_000.0`) or `named_id` is `None`, zero-scales `transform` (`[0u32; 12]`),
/// binds `stand_id`, and clears `mask` to `0` so corrupted/inactive instances never poison or
/// universe-stretch the TLAS BVH.
#[inline]
fn sanitize_tlas_instance_record(
    d: &[u32; 16],
    named_id: Option<u64>,
    stand_id: u64,
) -> (Record, bool) {
    let mut raw_tf = [0u32; 12];
    raw_tf.copy_from_slice(&d[..12]);
    let valid_tf = is_valid_rt_transform_3x4(&raw_tf);
    let (transform, bottom, mask, active) = match (named_id, valid_tf) {
        (Some(id), true) => (raw_tf, id, d[12] >> 24, true),
        _ => ([0u32; 12], stand_id, 0, false),
    };
    (
        Record {
            transform,
            options: (d[13] >> 24) & 0xF,
            mask,
            table: 0,
            user: d[12] & 0x00FF_FFFF,
            bottom,
        },
        active,
    )
}

/// The buffer of the top level `job` describes, built into `top`: the header, the count, the
/// contributions and the records, each instance's bottom level looked up in the table as it
/// stands now (the bottom levels of the same call are in it already: a call's structures are
/// recorded in its order). With it the bottom levels named, and the view of the instances
/// that name one, if this is the top level the view shows.
#[allow(clippy::type_complexity)]
fn instances(
    m: &Metal,
    job: &Job,
    top: &Object,
    stand: &StandIn,
) -> Option<(
    Arc<Buffer>,
    Vec<Arc<Object>>,
    Option<[f32; 6]>,
    Vec<Arc<Range>>,
    Option<([u8; 32], u64, u64)>,
)> {
    let tlas_unchanged_diag = crate::mac_switches::metal_rt_tlas_unchanged_diag();
    let n = job.instances.len();
    let records = records_at(n);
    let array_off = array_at(n);
    let total_bytes = array_off + 4 * n.max(1);
    // 256-byte zeroed prefix covers the 64-byte converter header, `COUNT_AT`, and the 0-instance
    // fallback record/array region `[0..212)` whenever `Buffer::new_transient` recycles a buffer.
    let data = Buffer::new_transient(m, total_bytes, 256)?;
    // mac (`WINMAC_RT_TOP_ONCE`): each bottom level looked up once; not under the diagnostics that look at each instance.
    if top::on() && data.cpu != 0 && !tlas_unchanged_diag && !rt_diag_on() && !rt_tf_diag_on() && !crate::mac_switches::metal_rt_view() {
        return Some(top::fill(job, top, stand, data));
    }
    if rt_tlas_fast_on() && data.cpu != 0 {
        assert!(total_bytes <= data.len, "a write past a layer buffer's end");
        data.write(0, &[top.id, data.gpu + CONTRIBUTIONS_AT as u64]);
        data.write(COUNT_AT, &[n as u32]);
        let want_view = crate::mac_switches::metal_rt_view();
        let mut ranges: Vec<Arc<Range>> = Vec::new();
        let mut holds: Vec<Arc<Object>> = Vec::with_capacity(n.min(4096) + 1);
        holds.push(stand.object.clone());
        let mut held: HashSet<Handle, BuildFxAddrHasher> =
            HashSet::with_capacity_and_hasher(n.min(4096), BuildFxAddrHasher::default());
        let diag_on = rt_diag_on();
        let mut diag_blases: HashSet<(u64, u64), BuildFxAddrHasher> = if diag_on {
            HashSet::with_capacity_and_hasher(n.min(4096), BuildFxAddrHasher::default())
        } else {
            HashSet::with_hasher(BuildFxAddrHasher::default())
        };
        let mut positions = if want_view { Vec::with_capacity(n) } else { Vec::new() };
        let mut named_count = 0u64;
        let (mut low, mut high) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        let (mut unbuilt, mut null) = (0u64, 0u64);
        // SAFETY: `total_bytes <= data.len`, `CONTRIBUTIONS_AT` (128, 4-byte aligned),
        // `records` (64-byte aligned >= 8 == `align_of::<Record>()`), and `array_off`
        // (16-byte aligned, 4-byte aligned) form strictly non-overlapping slices inside
        // `data.cpu` exclusively owned by this thread prior to GPU submission.
        let (contrib_dst, records_dst, array_dst) = unsafe {
            let base = data.cpu as *mut u8;
            (
                std::slice::from_raw_parts_mut(base.add(CONTRIBUTIONS_AT).cast::<u32>(), n),
                std::slice::from_raw_parts_mut(base.add(records).cast::<Record>(), n),
                std::slice::from_raw_parts_mut(base.add(array_off).cast::<u32>(), n),
            )
        };
        let base_t0 = tlas_unchanged_diag.then(Instant::now);
        {
            let check_tf = sanitize_transform_on();
            let mut inst_tf_acc = [0u64; 13];
            let map = map_read();
            for (i, d) in job.instances.iter().enumerate() {
                let mut raw_tf = [0u32; 12];
                raw_tf.copy_from_slice(&d[..12]);
                let tf_ok = record_tf_diag_local(&mut inst_tf_acc, &raw_tf);
                let valid_tf = !check_tf || tf_ok;
                let bottom = u64::from(d[14]) | u64::from(d[15]) << 32;
                let mut copy = NONE;
                let named = if !valid_tf {
                    None
                } else {
                    match bottom {
                        0 => {
                            null += 1;
                            None
                        }
                        at => match map.get(&at) {
                            Some(b) if !b.top && !b.empty => {
                                WITHOUT[0].fetch_add(1, Ordering::Relaxed);
                                if b.positions.is_none() {
                                    WITHOUT[if b.shared { 1 } else { 2 }].fetch_add(1, Ordering::Relaxed);
                                }
                                if let Some(r) = &b.positions {
                                    copy = r.named;
                                    if !held.contains(&b.object.handle) {
                                        ranges.push(r.clone());
                                    }
                                }
                                if diag_on {
                                    let dk = if b.diag_key != (0, 0) { b.diag_key } else { (at, 0) };
                                    diag_blases.insert(dk);
                                }
                                Some(&b.object)
                            }
                            Some(b) if !b.top => None,
                            _ => {
                                unbuilt += 1;
                                None
                            }
                        },
                    }
                };
                let named_id = named.map(|object| {
                    if held.insert(object.handle) {
                        holds.push(object.clone());
                    }
                    let p = [f32::from_bits(d[3]), f32::from_bits(d[7]), f32::from_bits(d[11])];
                    named_count += 1;
                    if p[0].is_finite() && p[1].is_finite() && p[2].is_finite() {
                        for k in 0..3 {
                            low[k] = low[k].min(p[k]);
                            high[k] = high[k].max(p[k]);
                        }
                    }
                    if want_view {
                        positions.push(p);
                    }
                    object.id
                });
                let record = if check_tf {
                    sanitize_tlas_instance_record(d, named_id, stand.object.id).0
                } else {
                    let (id, mask) = match named_id {
                        Some(id) => (id, d[12] >> 24),
                        None => (stand.object.id, 0),
                    };
                    Record {
                        transform: raw_tf,
                        options: (d[13] >> 24) & 0xF,
                        mask,
                        table: 0,
                        user: d[12] & 0x00FF_FFFF,
                        bottom: id,
                    }
                };
                records_dst[i] = record;
                contrib_dst[i] = d[13] & 0x00FF_FFFF;
                array_dst[i] = copy;
            }
            flush_tf_diag(&INST_TF_DIAG, &inst_tf_acc);
        }
        let tlas_diag_info = base_t0.map(|t0| {
            let base_ns = t0.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64;
            let (hash, hash_ns) =
                tlas_diag_compute_hash_paired(&job.instances, records_dst, array_dst, stand.object.id);
            (hash, base_ns, hash_ns)
        });
        seen_top_bounds(job.dest, n as u64, named_count, low, high);
        if diag_on {
            diag_note_tlas_refs(job.dest, named_count, &diag_blases);
        }
        let most = VIEW_MOST.load(Ordering::Relaxed);
        let shown = named_count * 10 >= most * 9;
        let view = if shown && want_view { view_of(&mut positions) } else { None };
        count(C_INSTANCES, n as u64);
        count(C_UNBUILT, unbuilt);
        count(C_NULL, null);
        return Some((data, holds, view, ranges, tlas_diag_info));
    }
    let mut array = Vec::with_capacity(n);
    let mut ranges: Vec<Arc<Range>> = Vec::new();
    data.write(0, &[top.id, data.gpu + CONTRIBUTIONS_AT as u64]);
    data.write(COUNT_AT, &[n as u32]);
    let mut contributions = Vec::with_capacity(n);
    let mut written = Vec::with_capacity(n);
    let mut holds: Vec<Arc<Object>> = vec![stand.object.clone()];
    let mut held: HashSet<Handle> = HashSet::new();
    let diag_on = rt_diag_on();
    let mut diag_blases: HashSet<(u64, u64), BuildFxAddrHasher> = if diag_on {
        HashSet::with_capacity_and_hasher(n.min(4096), BuildFxAddrHasher::default())
    } else {
        HashSet::with_hasher(BuildFxAddrHasher::default())
    };
    let mut positions = Vec::new();
    let (mut unbuilt, mut null) = (0u64, 0u64);
    let base_t0 = tlas_unchanged_diag.then(Instant::now);
    {
        let check_tf = sanitize_transform_on();
        let mut inst_tf_acc = [0u64; 13];
        let map = map_read();
        for d in &job.instances {
            let mut raw_tf = [0u32; 12];
            raw_tf.copy_from_slice(&d[..12]);
            let tf_ok = record_tf_diag_local(&mut inst_tf_acc, &raw_tf);
            let valid_tf = !check_tf || tf_ok;
            let bottom = u64::from(d[14]) | u64::from(d[15]) << 32;
            let mut copy = NONE;
            let named = if !valid_tf {
                None
            } else {
                match bottom {
                    0 => {
                        null += 1;
                        None
                    }
                    at => match map.get(&at) {
                        Some(b) if !b.top && !b.empty => {
                            WITHOUT[0].fetch_add(1, Ordering::Relaxed);
                            if b.positions.is_none() {
                                WITHOUT[if b.shared { 1 } else { 2 }].fetch_add(1, Ordering::Relaxed);
                            }
                            if let Some(r) = &b.positions {
                                copy = r.named;
                                if !held.contains(&b.object.handle) {
                                    ranges.push(r.clone());
                                }
                            }
                            if diag_on {
                                let dk = if b.diag_key != (0, 0) { b.diag_key } else { (at, 0) };
                                diag_blases.insert(dk);
                            }
                            Some(&b.object)
                        }
                        Some(b) if !b.top => None,
                        _ => {
                            unbuilt += 1;
                            None
                        }
                    },
                }
            };
            let named_id = named.map(|object| {
                if held.insert(object.handle) {
                    holds.push(object.clone());
                }
                positions.push([f32::from_bits(d[3]), f32::from_bits(d[7]), f32::from_bits(d[11])]);
                object.id
            });
            let record = if check_tf {
                sanitize_tlas_instance_record(d, named_id, stand.object.id).0
            } else {
                let (id, mask) = match named_id {
                    Some(id) => (id, d[12] >> 24),
                    None => (stand.object.id, 0),
                };
                Record {
                    transform: raw_tf,
                    options: (d[13] >> 24) & 0xF,
                    mask,
                    table: 0,
                    user: d[12] & 0x00FF_FFFF,
                    bottom: id,
                }
            };
            written.push(record);
            contributions.push(d[13] & 0x00FF_FFFF);
            array.push(copy);
        }
        flush_tf_diag(&INST_TF_DIAG, &inst_tf_acc);
    }
    let tlas_diag_info = base_t0.map(|t0| {
        let base_ns = t0.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64;
        let (hash, hash_ns) = tlas_diag_compute_hash_paired(&job.instances, &written, &array, stand.object.id);
        (hash, base_ns, hash_ns)
    });
    data.write(CONTRIBUTIONS_AT, &contributions);
    data.write(records, &written);
    data.write(array_off, &array);
    seen_top(job.dest, n as u64, positions.len() as u64, &positions);
    if diag_on {
        diag_note_tlas_refs(job.dest, positions.len() as u64, &diag_blases);
    }
    // The view shows the scene's top level: the title builds several a frame (in the night
    // scene five: two of the scene, of 2,887 and 851 instances, one whose 70 instances are
    // all of packed geometry, and last two of one instance each), so the newest is not it.
    // The one with the most instances that name a built bottom level, as of the last line.
    let most = VIEW_MOST.load(Ordering::Relaxed);
    let shown = positions.len() as u64 * 10 >= most * 9;
    // Selecting the map bounds reorders thousands of points. Only the debug view uses them.
    let view = if shown && crate::mac_switches::metal_rt_view() { view_of(&mut positions) } else { None };
    count(C_INSTANCES, n as u64);
    count(C_UNBUILT, unbuilt);
    count(C_NULL, null);
    Some((data, holds, view, ranges, tlas_diag_info))
}

/// The top levels built since the counters' last line, by name: builds, the instances of the
/// newest build and those of them with a built bottom level, and the box of their positions.
type Seen = (u64, u64, u64, [f32; 3], [f32; 3]);

/// The most instances with a built bottom level that one top level had, among those built
/// before the counters' last line: the view's top level has nine tenths of it or more.
static VIEW_MOST: AtomicU64 = AtomicU64::new(0);
static TOPS: Mutex<BTreeMap<u64, Seen>> = Mutex::new(BTreeMap::new());

fn compute_positions_bounds(positions: &[[f32; 3]]) -> ([f32; 3], [f32; 3]) {
    let (mut low, mut high) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for p in positions.iter().filter(|p| p.iter().all(|c| c.is_finite())) {
        for k in 0..3 {
            low[k] = low[k].min(p[k]);
            high[k] = high[k].max(p[k]);
        }
    }
    (low, high)
}

fn seen_top_bounds(at: u64, instances: u64, named: u64, low: [f32; 3], high: [f32; 3]) {
    let mut tops = TOPS.lock().unwrap_or_else(|e| e.into_inner());
    let builds = tops.get(&at).map_or(0, |t| t.0) + 1;
    tops.insert(at, (builds, instances, named, low, high));
    drop(tops);
    if rt_diag_on() {
        diag_note_top_bounds(at, named, low[2], high[2]);
    }
}

// ================================================================================================
// B2a Count-Only GPU RT Geometry Audit (`WINMAC_METAL_RT_DIAG=1`, default 0, zero geometry mutation)
// ================================================================================================

const RT_DIAG_RING_SLOTS: usize = 8192;
const RT_DIAG_SLOT_WORDS: usize = 32;
const RT_DIAG_SLOT_BYTES: usize = RT_DIAG_SLOT_WORDS * 4;
const RT_DIAG_MAX_BLAS_RECORDS: usize = 65_536;
const RT_DIAG_MAX_BAD_LOGS_PRE_WORLD: usize = 40;
const RT_DIAG_MAX_BAD_LOGS_ALTITUDE: usize = 40;
const RT_DIAG_MAX_BAD_LOGS_GROUND: usize = 200;
const RT_DIAG_SLOW_CB_RING: usize = 16;

#[inline]
fn rt_diag_bad_log_cap(phase_idx: usize) -> usize {
    match phase_idx {
        0 => RT_DIAG_MAX_BAD_LOGS_PRE_WORLD,
        1 => RT_DIAG_MAX_BAD_LOGS_ALTITUDE,
        _ => RT_DIAG_MAX_BAD_LOGS_GROUND,
    }
}

/// Slow-CB threshold matching `metal-bridge.sh::m4_slow_cb_ms()` (`WINMAC_M4_SLOW_CB_MS`, default 500 ms, min 10 ms).
fn rt_diag_slow_cb_ns() -> u64 {
    static NS: OnceLock<u64> = OnceLock::new();
    *NS.get_or_init(|| {
        let ms = std::env::var("WINMAC_M4_SLOW_CB_MS")
            .ok()
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v >= 10.0)
            .unwrap_or(500.0);
        (ms * 1_000_000.0) as u64
    })
}

pub(crate) fn diag_on() -> bool {
    rt_diag_on()
}

static NEXT_DIAG_GEN: AtomicU64 = AtomicU64::new(1);

const TLAS_PHASE_ALT: u8 = 1 << 0;
const TLAS_PHASE_GND: u8 = 1 << 1;
const TLAS_PHASE_SMALL: u8 = 1 << 2;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DiagPhase {
    PreWorld = 0,
    Altitude = 1,
    Ground = 2,
}

static CURRENT_DIAG_PHASE: AtomicU8 = AtomicU8::new(DiagPhase::PreWorld as u8);

#[cfg(test)]
thread_local! {
    static TEST_RT_DIAG: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[inline]
fn rt_diag_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_RT_DIAG.with(std::cell::Cell::get) {
        return on;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_RT_DIAG");
        if on {
            tracing::info!(
                "WINMAC_METAL_RT_DIAG=1: enabling 8192x128B (1 MiB) count-only GPU RT audit ring (zero geometry mutation)"
            );
        }
        on
    })
}

#[inline]
fn ordered_to_f32(o: u32) -> f32 {
    let mask = if (o & 0x8000_0000) != 0 { 0x8000_0000 } else { 0xFFFF_FFFF };
    f32::from_bits(o ^ mask)
}

#[cfg(test)]
#[inline]
fn f32_to_ordered(f: f32) -> u32 {
    let u = f.to_bits();
    let mask = if (u & 0x8000_0000) != 0 { 0xFFFF_FFFF } else { 0x8000_0000 };
    u ^ mask
}

fn diag_phase_name(p: u8) -> &'static str {
    match p {
        0 => "pre_world",
        1 => "altitude",
        2 => "ground",
        _ => "?",
    }
}

fn diag_origin_name(o: u8) -> &'static str {
    match o {
        0 => "!refit",
        1 => "rehydrate",
        2 => "refit",
        _ => "?",
    }
}

#[derive(Clone, Copy, Default)]
struct DiagSlotMeta {
    occupied: bool,
    submitted_frame: u64,
    diag_key: (u64, u64),
    pos_va: u64,
    vb_stride: u32,
    geom_idx: u16,
    origin: u8,
    phase: u8,
    raw_vfmt: u8,
    vertices: u32,
    triangles: u32,
    dual_va: bool,
}

#[derive(Clone, Copy, Default)]
struct DiagBucketTotals {
    geoms: u64,
    dirty_geoms: u64,
    not_done: u64,
    nonfinite_verts: u64,
    verts_4600_1e5: u64,
    verts_1e5_1e6: u64,
    verts_ge_1e6: u64,
    oob_indices: u64,
    oob_buf_reads: u64,
    long_edge_tris: u64,
    bad_tris: u64,
    hdr_bad: u64,
}

#[derive(Clone, Default)]
struct BlasDiagRecord {
    triangles: u32,
    vertices: u32,
    geom_count: u16,
    origin_mask: u8,
    build_phase_mask: u8,
    tlas_phase_mask: u8,
    tlas_addrs: [u64; 4],
    tlas_addr_n: u8,
    audited_geoms: u32,
    not_done_geoms: u32,
    nonfinite_verts: u64,
    verts_4600_1e5: u64,
    verts_1e5_1e6: u64,
    verts_ge_1e6: u64,
    oob_indices: u64,
    oob_buf_reads: u64,
    long_edge_tris: u64,
    bad_tris: u64,
    hdr_bad: u32,
    max_abs: f32,
    max_ratio: f32,
    ratio_zero_extent: bool,
    peak_flags: u32,
    copied_to: u64,
    compacted_copies: u32,
    ended: bool,
}

/// Extracts `(first_bad_vtx, last_bad_vtx, raw_vtx, [raw0, raw1, raw2])` from a 32-word `RT_DIAG` slot.
/// The GPU kernel stores `first_bad_vtx` in `w[16]`, `last_bad_vtx` in `w[17]`, and up to 3
/// lock-free untorn `(vtx, raw0, raw1, raw2)` candidate tuples in `w[18..30]` with count in `w[30]`.
fn extract_bad_vtx_forensics(w: &[u32; RT_DIAG_SLOT_WORDS]) -> (Option<u32>, Option<u32>, Option<u32>, [u32; 3]) {
    let first = w[16];
    if first == u32::MAX {
        return (None, None, None, [0, 0, 0]);
    }
    let last = w[17];
    let cand_n = (w[30] as usize).min(3);
    let mut best_vtx: Option<u32> = None;
    let mut best_raw = [0u32; 3];
    for k in 0..cand_n {
        let base = 18 + 4 * k;
        let vtx = w[base];
        if best_vtx.is_none_or(|b| vtx <= b) {
            best_vtx = Some(vtx);
            best_raw = [w[base + 1], w[base + 2], w[base + 3]];
        }
    }
    (Some(first), Some(last), best_vtx, best_raw)
}

struct DiagRingState {
    slots: Vec<DiagSlotMeta>,
    head: usize,
    tail: usize,
    in_use: usize,
    overflows: u64,
    overflows_total: u64,
    totals: [[DiagBucketTotals; 3]; 3],
    ratio_decades: [u64; 6],
    blas_diag: HashMap<(u64, u64), BlasDiagRecord, BuildFxAddrHasher>,
    bad_logged: HashSet<(u64, u64, u16)>,
    bad_logged_by_phase: [usize; 3],
    bad_suppressed_by_phase: [u64; 3],
    bad_bypassed_slow_cb: u64,
    bad_log_seq: u64,
    slow_cb_frames: [u64; RT_DIAG_SLOW_CB_RING],
    slow_cb_frames_len: usize,
    slow_cb_frames_pos: usize,
    primary_tlas_max_named_win: u64,
    post_ground_builds_remaining: u32,
    altitude_frozen: bool,
    last_report: Option<Instant>,
}

impl DiagRingState {
    fn new() -> Self {
        Self {
            slots: vec![DiagSlotMeta::default(); RT_DIAG_RING_SLOTS],
            head: 0,
            tail: 0,
            in_use: 0,
            overflows: 0,
            overflows_total: 0,
            totals: [[DiagBucketTotals::default(); 3]; 3],
            ratio_decades: [0; 6],
            blas_diag: HashMap::with_hasher(BuildFxAddrHasher::default()),
            bad_logged: HashSet::new(),
            bad_logged_by_phase: [0; 3],
            bad_suppressed_by_phase: [0; 3],
            bad_bypassed_slow_cb: 0,
            bad_log_seq: 0,
            slow_cb_frames: [0; RT_DIAG_SLOW_CB_RING],
            slow_cb_frames_len: 0,
            slow_cb_frames_pos: 0,
            primary_tlas_max_named_win: 0,
            post_ground_builds_remaining: 0,
            altitude_frozen: false,
            last_report: None,
        }
    }

    fn note_slow_cb_frame(&mut self, frame: u64) {
        if self.slow_cb_frames_len > 0 {
            let prev = (self.slow_cb_frames_pos + RT_DIAG_SLOW_CB_RING - 1) % RT_DIAG_SLOW_CB_RING;
            if self.slow_cb_frames[prev] == frame {
                return;
            }
        }
        self.slow_cb_frames[self.slow_cb_frames_pos] = frame;
        self.slow_cb_frames_pos = (self.slow_cb_frames_pos + 1) % RT_DIAG_SLOW_CB_RING;
        if self.slow_cb_frames_len < RT_DIAG_SLOW_CB_RING {
            self.slow_cb_frames_len += 1;
        }
    }

    fn is_slow_cb_frame(&self, submitted_frame: u64) -> bool {
        let lookback = RESTING_FRAMES + 4;
        self.slow_cb_frames[..self.slow_cb_frames_len]
            .iter()
            .any(|&sf| submitted_frame.saturating_add(lookback) >= sf && submitted_frame <= sf.saturating_add(1))
    }

    fn alloc_slot(&mut self, meta: DiagSlotMeta) -> Option<usize> {
        if self.in_use >= RT_DIAG_RING_SLOTS {
            self.overflows += 1;
            self.overflows_total += 1;
            return None;
        }
        let idx = self.head;
        self.slots[idx] = DiagSlotMeta { occupied: true, ..meta };
        self.head = (self.head + 1) % RT_DIAG_RING_SLOTS;
        self.in_use += 1;
        Some(idx)
    }

    fn update_phase(&mut self, tlas_dest: u64, named: u64, low_z: f32, high_z: f32, view_most: u64) -> Option<(DiagPhase, DiagPhase)> {
        if named < 2000 || !low_z.is_finite() || !high_z.is_finite() {
            return None;
        }
        let ref_most = view_most.max(self.primary_tlas_max_named_win);
        if named.saturating_mul(10) < ref_most.saturating_mul(9) {
            return None;
        }
        self.primary_tlas_max_named_win = self.primary_tlas_max_named_win.max(named);
        let cur = match CURRENT_DIAG_PHASE.load(Ordering::Acquire) {
            1 => DiagPhase::Altitude,
            2 => DiagPhase::Ground,
            _ => DiagPhase::PreWorld,
        };
        let next = if cur == DiagPhase::Ground && self.altitude_frozen {
            // Freeze Altitude permanently once the FIRST Altitude -> Ground transition completes.
            DiagPhase::Ground
        } else if low_z < -50.0 {
            DiagPhase::Altitude
        } else if low_z >= -30.0 {
            DiagPhase::Ground
        } else if cur == DiagPhase::PreWorld {
            DiagPhase::Ground
        } else {
            cur
        };
        if next != cur {
            CURRENT_DIAG_PHASE.store(next as u8, Ordering::Release);
            if cur == DiagPhase::Altitude && next == DiagPhase::Ground {
                self.altitude_frozen = true;
                self.post_ground_builds_remaining = 10;
            }
            tracing::info!(
                frame = crate::frame::current(),
                tlas_dest = format_args!("{tlas_dest:#x}"),
                named,
                low_z = format_args!("{low_z:.1}"),
                high_z = format_args!("{high_z:.1}"),
                from = diag_phase_name(cur as u8),
                to = diag_phase_name(next as u8),
                altitude_frozen = self.altitude_frozen,
                "metal rt diag phase transition"
            );
            return Some((cur, next));
        }
        if cur == DiagPhase::Ground && self.post_ground_builds_remaining > 0 {
            self.post_ground_builds_remaining -= 1;
            if self.post_ground_builds_remaining == 0 {
                self.log_tlas_scope("post-ground-transition");
            }
        }
        None
    }

    fn note_tlas_refs(&mut self, tlas_dest: u64, named: u64, blases: &HashSet<(u64, u64), BuildFxAddrHasher>) {
        let phase_bit = if named >= 1000 {
            match CURRENT_DIAG_PHASE.load(Ordering::Acquire) {
                1 => TLAS_PHASE_ALT,
                2 => TLAS_PHASE_GND,
                _ => TLAS_PHASE_SMALL,
            }
        } else {
            TLAS_PHASE_SMALL
        };
        for &key in blases {
            let can_insert = self.blas_diag.len() < RT_DIAG_MAX_BLAS_RECORDS;
            let rec = match self.blas_diag.get_mut(&key) {
                Some(r) => r,
                None if can_insert => self.blas_diag.entry(key).or_default(),
                None => continue,
            };
            rec.tlas_phase_mask |= phase_bit;
            if named >= 1000 && (rec.tlas_addr_n as usize) < rec.tlas_addrs.len() {
                let n = rec.tlas_addr_n as usize;
                if !rec.tlas_addrs[..n].contains(&tlas_dest) {
                    rec.tlas_addrs[n] = tlas_dest;
                    rec.tlas_addr_n += 1;
                }
            }
        }
    }

    fn drain_with_reader(&mut self, finished_frame: u64, mut read_slot: impl FnMut(usize) -> [u32; RT_DIAG_SLOT_WORDS]) -> usize {
        let mut drained = 0usize;
        while self.in_use > 0 {
            let idx = self.tail;
            let m = self.slots[idx];
            if m.submitted_frame.saturating_add(RESTING_FRAMES) > finished_frame {
                break;
            }
            self.slots[idx].occupied = false;
            self.tail = (self.tail + 1) % RT_DIAG_RING_SLOTS;
            self.in_use -= 1;
            drained += 1;

            let w = read_slot(idx);
            let p_idx = (m.phase as usize).min(2);
            let o_idx = (m.origin as usize).min(2);
            let flags = w[15];
            let done = (flags & (1 << 9)) != 0;
            if !done {
                self.totals[p_idx][o_idx].not_done += 1;
                if let Some(rec) = self.blas_diag.get_mut(&m.diag_key) {
                    rec.not_done_geoms = rec.not_done_geoms.saturating_add(1);
                }
                continue;
            }

            let nf = u64::from(w[0]);
            let v4k = u64::from(w[1]);
            let v1e5 = u64::from(w[2]);
            let v1e6 = u64::from(w[3]);
            let oob_i = u64::from(w[4]);
            let oob_b = u64::from(w[5]);
            let long_e = u64::from(w[6]);
            let bad_t = u64::from(w[7]);
            let hdr_bad = (flags & (1 << 8)) != 0;
            let max_abs = f32::from_bits(w[8]);
            let has_clean = (flags & (1 << 16)) != 0;
            let (clean_extent, ratio, zero_ext) = if has_clean {
                let dx = (ordered_to_f32(w[10]) - ordered_to_f32(w[9])).max(0.0);
                let dy = (ordered_to_f32(w[12]) - ordered_to_f32(w[11])).max(0.0);
                let dz = (ordered_to_f32(w[14]) - ordered_to_f32(w[13])).max(0.0);
                let ext = dx.max(dy).max(dz);
                if ext > 1e-4 {
                    (ext, max_abs / ext, false)
                } else {
                    (ext, 0.0, true)
                }
            } else {
                (0.0, 0.0, true)
            };
            let ratio_bin = if zero_ext {
                5
            } else if ratio < 10.0 {
                0
            } else if ratio < 1e2 {
                1
            } else if ratio < 1e3 {
                2
            } else if ratio < 1e4 {
                3
            } else {
                4
            };
            self.ratio_decades[ratio_bin] += 1;

            let is_dirty = nf > 0
                || v1e5 > 0
                || v1e6 > 0
                || oob_i > 0
                || oob_b > 0
                || hdr_bad
                || (!zero_ext && ratio >= 100.0 && max_abs > 4600.0);

            let tb = &mut self.totals[p_idx][o_idx];
            tb.geoms += 1;
            if is_dirty {
                tb.dirty_geoms += 1;
            }
            tb.nonfinite_verts += nf;
            tb.verts_4600_1e5 += v4k;
            tb.verts_1e5_1e6 += v1e5;
            tb.verts_ge_1e6 += v1e6;
            tb.oob_indices += oob_i;
            tb.oob_buf_reads += oob_b;
            tb.long_edge_tris += long_e;
            tb.bad_tris += bad_t;
            if hdr_bad {
                tb.hdr_bad += 1;
            }

            let mut tlas_mask = 0u8;
            let mut tlas_addrs = [0u64; 4];
            let mut tlas_n = 0usize;
            let can_insert = self.blas_diag.len() < RT_DIAG_MAX_BLAS_RECORDS;
            if let Some(rec) = match self.blas_diag.get_mut(&m.diag_key) {
                Some(r) => Some(r),
                None if can_insert => Some(self.blas_diag.entry(m.diag_key).or_default()),
                None => None,
            } {
                rec.audited_geoms = rec.audited_geoms.saturating_add(1);
                rec.origin_mask |= 1u8 << o_idx;
                rec.build_phase_mask |= 1u8 << p_idx;
                rec.nonfinite_verts += nf;
                rec.verts_4600_1e5 += v4k;
                rec.verts_1e5_1e6 += v1e5;
                rec.verts_ge_1e6 += v1e6;
                rec.oob_indices += oob_i;
                rec.oob_buf_reads += oob_b;
                rec.long_edge_tris += long_e;
                rec.bad_tris += bad_t;
                if hdr_bad {
                    rec.hdr_bad = rec.hdr_bad.saturating_add(1);
                }
                if max_abs.is_finite() && max_abs > rec.max_abs {
                    rec.max_abs = max_abs;
                }
                if !zero_ext && ratio.is_finite() && ratio > rec.max_ratio {
                    rec.max_ratio = ratio;
                }
                if zero_ext {
                    rec.ratio_zero_extent = true;
                }
                rec.peak_flags |= flags;
                tlas_mask = rec.tlas_phase_mask;
                tlas_addrs = rec.tlas_addrs;
                tlas_n = rec.tlas_addr_n as usize;
            }

            if is_dirty {
                let bad_key = (m.diag_key.0, m.diag_key.1, m.geom_idx);
                let slow_bypass = self.is_slow_cb_frame(m.submitted_frame);
                let phase_cap = rt_diag_bad_log_cap(p_idx);
                let should_log = if slow_bypass {
                    self.bad_logged.insert(bad_key);
                    self.bad_bypassed_slow_cb += 1;
                    true
                } else if !self.bad_logged.contains(&bad_key) {
                    if self.bad_logged_by_phase[p_idx] < phase_cap {
                        self.bad_logged.insert(bad_key);
                        self.bad_logged_by_phase[p_idx] += 1;
                        true
                    } else {
                        self.bad_suppressed_by_phase[p_idx] += 1;
                        false
                    }
                } else {
                    false
                };
                if should_log {
                    self.bad_log_seq += 1;
                    let hit_n = self.bad_log_seq;
                    let phase_hit = self.bad_logged_by_phase[p_idx];
                    let tlas_list: Vec<String> = tlas_addrs[..tlas_n].iter().map(|a| format!("{a:#x}")).collect();
                    let (first_vtx, last_vtx, raw_vtx, raw) = extract_bad_vtx_forensics(&w);
                    let first_str = first_vtx.map_or_else(|| "none".to_string(), |v| v.to_string());
                    let last_str = last_vtx.map_or_else(|| "none".to_string(), |v| v.to_string());
                    let raw_vtx_str = raw_vtx.map_or_else(|| "none".to_string(), |v| v.to_string());
                    tracing::warn!(
                        "metal rt diag BAD (#{hit_n}, phase_hit={phase_hit}/{phase_cap}, slow_cb={}): dest={:#x} gen={} geom={} phase={} origin={} vfmt={} verts={} tris={} \
                         nf={} v_4600_1e5={} v_1e5_1e6={} v_ge_1e6={} oob_idx={} oob_buf={} long_e={} bad_t={} hdr_bad={} \
                         max_abs={:.3e} clean_extent={:.3} ratio={:.2} \
                         first_vtx={} last_vtx={} raw_vtx={} raw=[{:#010x},{:#010x},{:#010x}] pos_va={:#x} stride={} dual_va={} \
                         tlas_mask={:#x} tlas=[{}]",
                        u8::from(slow_bypass),
                        m.diag_key.0,
                        m.diag_key.1,
                        m.geom_idx,
                        diag_phase_name(m.phase),
                        diag_origin_name(m.origin),
                        m.raw_vfmt,
                        m.vertices,
                        m.triangles,
                        nf,
                        v4k,
                        v1e5,
                        v1e6,
                        oob_i,
                        oob_b,
                        long_e,
                        bad_t,
                        u8::from(hdr_bad),
                        max_abs,
                        clean_extent,
                        ratio,
                        first_str,
                        last_str,
                        raw_vtx_str,
                        raw[0],
                        raw[1],
                        raw[2],
                        m.pos_va,
                        m.vb_stride,
                        if m.dual_va { "ja" } else { "nein" },
                        tlas_mask,
                        tlas_list.join(","),
                    );
                }
            }
        }
        drained
    }

    fn tlas_scope_summary(&self) -> (ScopeAcc, ScopeAcc, ScopeAcc, u64) {
        let mut alt_only = ScopeAcc::default();
        let mut both = ScopeAcc::default();
        let mut gnd_only = ScopeAcc::default();
        let mut unaudited_alt_only = 0u64;
        for rec in self.blas_diag.values() {
            let in_alt = (rec.tlas_phase_mask & TLAS_PHASE_ALT) != 0;
            let in_gnd = (rec.tlas_phase_mask & TLAS_PHASE_GND) != 0;
            let target = match (in_alt, in_gnd) {
                (true, false) => {
                    if rec.audited_geoms == 0 {
                        unaudited_alt_only += 1;
                    }
                    &mut alt_only
                }
                (true, true) => &mut both,
                (false, true) => &mut gnd_only,
                (false, false) => continue,
            };
            target.add(rec);
        }
        (alt_only, both, gnd_only, unaudited_alt_only)
    }

    fn log_tlas_scope(&self, tag: &str) {
        let (alt_only, both, gnd_only, unaudited_alt_only) = self.tlas_scope_summary();
        tracing::info!(
            "metal rt diag tlas-scope ({tag}): alt_only({}) both({}) gnd_only({}) unaudited_alt_only={}",
            alt_only.fmt_line(),
            both.fmt_line(),
            gnd_only.fmt_line(),
            unaudited_alt_only,
        );
    }

    fn log_5s_report(&mut self) {
        let phase = diag_phase_name(CURRENT_DIAG_PHASE.load(Ordering::Acquire));
        let fmt_b = |name: &str, b: &DiagBucketTotals| -> String {
            format!(
                "{name}(g={},nf={},v4k={},v1e5={},v1e6={},oob_i={},oob_b={},long={},bad_t={},hdr={},dirty={},not_done={})",
                b.geoms,
                b.nonfinite_verts,
                b.verts_4600_1e5,
                b.verts_1e5_1e6,
                b.verts_ge_1e6,
                b.oob_indices,
                b.oob_buf_reads,
                b.long_edge_tris,
                b.bad_tris,
                b.hdr_bad,
                b.dirty_geoms,
                b.not_done,
            )
        };
        let fmt_p = |p: usize| -> String {
            format!(
                "{} {} {}",
                fmt_b("!refit", &self.totals[p][0]),
                fmt_b("rehydrate", &self.totals[p][1]),
                fmt_b("refit", &self.totals[p][2]),
            )
        };
        let r = self.ratio_decades;
        let sup_tot = self.bad_suppressed_by_phase[0]
            + self.bad_suppressed_by_phase[1]
            + self.bad_suppressed_by_phase[2];
        tracing::info!(
            "metal rt diag (5s, phase={phase}): pre_world[{}] altitude[{}] ground[{}] \
             ratio_decades[<10={},10..1e2={},1e2..1e3={},1e3..1e4={},>=1e4={},zero_ext={}] \
             bad_logged=[pre={}/{},alt={}/{},gnd={}/{}] bad_suppressed={}(pre={},alt={},gnd={}) slow_cb_bypass={} \
             ring_overflow={} (total={})",
            fmt_p(0),
            fmt_p(1),
            fmt_p(2),
            r[0],
            r[1],
            r[2],
            r[3],
            r[4],
            r[5],
            self.bad_logged_by_phase[0],
            RT_DIAG_MAX_BAD_LOGS_PRE_WORLD,
            self.bad_logged_by_phase[1],
            RT_DIAG_MAX_BAD_LOGS_ALTITUDE,
            self.bad_logged_by_phase[2],
            RT_DIAG_MAX_BAD_LOGS_GROUND,
            sup_tot,
            self.bad_suppressed_by_phase[0],
            self.bad_suppressed_by_phase[1],
            self.bad_suppressed_by_phase[2],
            self.bad_bypassed_slow_cb,
            self.overflows,
            self.overflows_total,
        );
        self.log_tlas_scope("cumulative");
        self.totals = [[DiagBucketTotals::default(); 3]; 3];
        self.ratio_decades = [0; 6];
        self.overflows = 0;
    }
}

#[derive(Default)]
struct ScopeAcc {
    blas: u64,
    audited: u64,
    nf_blas: u64,
    gt1e5_blas: u64,
    gt1e6_blas: u64,
    gt1e7_blas: u64,
    oob_i_blas: u64,
    oob_b_blas: u64,
    hdr_blas: u64,
    max_abs: f32,
    max_ratio: f32,
    dirty_tris: u64,
}

impl ScopeAcc {
    fn add(&mut self, rec: &BlasDiagRecord) {
        self.blas += 1;
        if rec.audited_geoms > 0 {
            self.audited += 1;
        }
        if rec.nonfinite_verts > 0 {
            self.nf_blas += 1;
        }
        if rec.verts_1e5_1e6 > 0 || rec.verts_ge_1e6 > 0 {
            self.gt1e5_blas += 1;
        }
        if rec.verts_ge_1e6 > 0 {
            self.gt1e6_blas += 1;
        }
        if (rec.peak_flags & (1 << 13)) != 0 {
            self.gt1e7_blas += 1;
        }
        if rec.oob_indices > 0 {
            self.oob_i_blas += 1;
        }
        if rec.oob_buf_reads > 0 {
            self.oob_b_blas += 1;
        }
        if rec.hdr_bad > 0 {
            self.hdr_blas += 1;
        }
        if rec.max_abs > self.max_abs {
            self.max_abs = rec.max_abs;
        }
        if rec.max_ratio > self.max_ratio {
            self.max_ratio = rec.max_ratio;
        }
        self.dirty_tris += rec.bad_tris;
    }

    fn fmt_line(&self) -> String {
        format!(
            "blas={}, audited={}, nf_blas={}, gt1e5_blas={}, gt1e6_blas={}, gt1e7_blas={}, \
             oob_i_blas={}, oob_b_blas={}, hdr_blas={}, max_abs={:.3e}, max_ratio={:.2}, dirty_tris={}",
            self.blas,
            self.audited,
            self.nf_blas,
            self.gt1e5_blas,
            self.gt1e6_blas,
            self.gt1e7_blas,
            self.oob_i_blas,
            self.oob_b_blas,
            self.hdr_blas,
            self.max_abs,
            self.max_ratio,
            self.dirty_tris,
        )
    }
}

static RT_DIAG_RING: OnceLock<Option<Arc<Buffer>>> = OnceLock::new();
static RT_DIAG_STATE: OnceLock<Mutex<DiagRingState>> = OnceLock::new();

fn diag_state() -> std::sync::MutexGuard<'static, DiagRingState> {
    RT_DIAG_STATE
        .get_or_init(|| Mutex::new(DiagRingState::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn diag_ring_buffer(m: &Metal) -> Option<&'static Arc<Buffer>> {
    RT_DIAG_RING
        .get_or_init(|| Buffer::new(m, RT_DIAG_RING_SLOTS * RT_DIAG_SLOT_BYTES))
        .as_ref()
}

fn diag_drain_live(st: &mut DiagRingState) {
    let Some(Some(buf)) = RT_DIAG_RING.get() else { return };
    if buf.cpu == 0 {
        return;
    }
    let finished = super::memory::finished_frame();
    st.drain_with_reader(finished, |slot_idx| {
        // SAFETY: `slot_idx < RT_DIAG_RING_SLOTS` and `buf` is `RT_DIAG_RING_SLOTS * 128` bytes,
        // retired >= `RESTING_FRAMES` completed GPU frames before reading.
        let base = unsafe { (buf.cpu as *const u32).add(slot_idx * RT_DIAG_SLOT_WORDS) };
        std::array::from_fn(|k| unsafe { base.add(k).read_volatile() })
    });
}

fn diag_note_top_bounds(tlas_dest: u64, named: u64, low_z: f32, high_z: f32) {
    let mut st = diag_state();
    st.update_phase(tlas_dest, named, low_z, high_z, VIEW_MOST.load(Ordering::Relaxed));
}

pub(crate) fn diag_note_slow_cb(frame: u64) {
    if !rt_diag_on() {
        return;
    }
    let mut st = diag_state();
    st.note_slow_cb_frame(frame);
}

pub(crate) fn note_frame_gpu_telemetry(frame: u64, delta_gpu_ns: u64, gpu_error: bool) {
    if gpu_error || delta_gpu_ns >= rt_diag_slow_cb_ns() {
        diag_note_slow_cb(frame);
    }
}

fn diag_note_tlas_refs(tlas_dest: u64, named: u64, blases: &HashSet<(u64, u64), BuildFxAddrHasher>) {
    let mut st = diag_state();
    st.note_tlas_refs(tlas_dest, named, blases);
}

fn diag_note_copy(src_key: (u64, u64), dest: u64, compacting: bool) {
    let Some(lock) = RT_DIAG_STATE.get() else { return };
    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(rec) = st.blas_diag.get_mut(&src_key) {
        rec.copied_to = dest;
        if compacting {
            rec.compacted_copies = rec.compacted_copies.saturating_add(1);
        }
    }
}

fn diag_mark_ended(key: (u64, u64)) {
    let Some(lock) = RT_DIAG_STATE.get() else { return };
    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(rec) = st.blas_diag.get_mut(&key) {
        rec.ended = true;
    }
}

fn diag_mark_ended_range(gone: &[Arc<Built>], from: u64, to: u64) {
    let Some(lock) = RT_DIAG_STATE.get() else { return };
    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut marked_any = false;
    for b in gone {
        if !b.top && !b.empty && b.diag_key != (0, 0) {
            if let Some(rec) = st.blas_diag.get_mut(&b.diag_key) {
                rec.ended = true;
            }
            marked_any = true;
        }
    }
    if !marked_any && !gone.is_empty() {
        for (&(addr, _), rec) in &mut st.blas_diag {
            if addr >= from && addr < to {
                rec.ended = true;
            }
        }
    }
}

fn diag_tick_report(now: Instant) {
    let Some(lock) = RT_DIAG_STATE.get() else { return };
    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
    diag_drain_live(&mut st);
    st.primary_tlas_max_named_win = 0;
    let prev = *st.last_report.get_or_insert(now);
    if now.duration_since(prev) >= Duration::from_secs(5) {
        st.last_report = Some(now);
        st.log_5s_report();
    }
}

fn emit_rt_diag_passes(
    m: &Metal,
    stream: &mut Stream,
    placed: &[Placed],
    rehydrate: bool,
    unmapped: Handle,
    kept: &mut Vec<Kept>,
) -> Vec<(u64, u64)> {
    let mut out_keys = vec![(0u64, 0u64); placed.len()];
    let Some(ring_buf) = diag_ring_buffer(m) else { return out_keys };
    if ring_buf.cpu == 0 {
        return out_keys;
    }
    let now_frame = crate::frame::current();
    let build_phase = CURRENT_DIAG_PHASE.load(Ordering::Acquire);
    let mut st = diag_state();
    diag_drain_live(&mut st);
    let mut emitted_any = false;
    for (p_idx, p) in placed.iter().enumerate() {
        if p.job.top || p.triangles == 0 {
            continue;
        }
        let origin: u8 = if rehydrate { 1 } else if p.job.flags & 0x20 != 0 { 2 } else { 0 };
        let standing_key = p
            .prior
            .as_ref()
            .filter(|s| !s.top && !s.empty && s.diag_key != (0, 0))
            .map(|s| s.diag_key);
        let key = if p.job.flags & 0x20 != 0 {
            if let Some(sk) = standing_key {
                sk
            } else {
                (p.job.dest, NEXT_DIAG_GEN.fetch_add(1, Ordering::Relaxed))
            }
        } else {
            if let Some(old_k) = standing_key
                && let Some(old_rec) = st.blas_diag.get_mut(&old_k)
            {
                old_rec.ended = true;
            }
            (p.job.dest, NEXT_DIAG_GEN.fetch_add(1, Ordering::Relaxed))
        };
        out_keys[p_idx] = key;
        let can_insert = st.blas_diag.len() < RT_DIAG_MAX_BLAS_RECORDS;
        if let Some(rec) = match st.blas_diag.get_mut(&key) {
            Some(r) => Some(r),
            None if can_insert => Some(st.blas_diag.entry(key).or_default()),
            None => None,
        } {
            rec.triangles = p.triangles.min(u64::from(u32::MAX)) as u32;
            rec.vertices = p.job.geometries.iter().map(|g| g.described.vertices).fold(0u32, u32::saturating_add);
            rec.geom_count = p.job.geometries.len().min(usize::from(u16::MAX)) as u16;
            rec.origin_mask |= 1u8 << (origin.min(2));
            rec.build_phase_mask |= 1u8 << (build_phase.min(2));
            rec.ended = false;
        }
        for (geom_idx, (g, words)) in p.job.geometries.iter().zip(p.words.iter()).enumerate() {
            let tris = g.triangles();
            if tris == 0 {
                continue;
            }
            let d = &g.described;
            // Raw VB: for quantized (fmt 16) or sanitized float3, audit the raw title vertex buffer directly.
            let (vb, vb_stride, vb_fmt, vb_fix) = if d.vertex_format == 16 {
                let Some(header) = d.vb.checked_sub(crate::rt::HEADER) else { continue };
                let len = crate::rt::HEADER + g.vertex_len;
                let Some(src) = super::memory::translate(header, len).filter(|pl| pl.left as u64 >= len) else { continue };
                ((src.handle, src.offset), d.stride as u32, 16u32, Some((header, len)))
            } else if d.vertex_format == 6 && sanitize_float3_on() {
                let Some(src) = super::memory::translate(d.vb, g.vertex_len).filter(|pl| pl.left as u64 >= g.vertex_len) else { continue };
                ((src.handle, src.offset), d.stride as u32, 30u32, Some((d.vb, g.vertex_len)))
            } else {
                ((words[0], words[1]), words[2] as u32, words[3] as u32, Some((d.vb, g.vertex_len)))
            };
            let ib = (words[4], words[5]);
            let ib_kind = words[6] as u32;
            let ib_fix = if d.index_format != 0
                && d.index_format != 53
                && !(clamp_plain_on() && matches!(d.index_format, 57 | 42))
            {
                Some((d.ib, g.index_len))
            } else {
                None
            };
            let Some(slot_idx) = st.alloc_slot(DiagSlotMeta {
                occupied: true,
                submitted_frame: now_frame,
                diag_key: key,
                pos_va: d.vb,
                vb_stride,
                geom_idx: geom_idx.min(usize::from(u16::MAX)) as u16,
                origin,
                phase: build_phase,
                raw_vfmt: d.vertex_format.min(63) as u8,
                vertices: d.vertices,
                triangles: tris,
                dual_va: (g.vertex_len > 0 && super::memory::has_owned_span(d.vb, g.vertex_len))
                    || (d.index_format != 0 && g.index_len > 0 && super::memory::has_owned_span(d.ib, g.index_len)),
            }) else {
                continue;
            };
            let meta_flags = u32::from(origin & 3)
                | (u32::from((d.vertex_format & 0x3F) as u8) << 2)
                | (u32::from(build_phase & 3) << 17);
            let mut init_words = [0u32; RT_DIAG_SLOT_WORDS];
            init_words[9] = 0xFFFF_FFFF;
            init_words[11] = 0xFFFF_FFFF;
            init_words[13] = 0xFFFF_FFFF;
            init_words[15] = meta_flags;
            init_words[16] = 0xFFFF_FFFF; // first_bad_vtx sentinel
            let byte_off = slot_idx * RT_DIAG_SLOT_BYTES;
            ring_buf.write(byte_off, &init_words);
            stream.rt_diag(
                vb,
                vb_stride,
                vb_fmt,
                d.vertices,
                ib,
                ib_kind,
                tris,
                (ring_buf.handle, byte_off as u64),
                meta_flags,
                unmapped,
            );
            if let Some((va, len)) = vb_fix {
                stream.fix_place(0, 1, va, len);
            }
            if let Some((va, len)) = ib_fix {
                stream.fix_place(5, 6, va, len);
            }
            emitted_any = true;
        }
    }
    drop(st);
    if emitted_any {
        kept.push(Kept::Buffer(ring_buf.clone()));
    }
    out_keys
}

fn seen_top(at: u64, instances: u64, named: u64, positions: &[[f32; 3]]) {
    let (low, high) = compute_positions_bounds(positions);
    seen_top_bounds(at, instances, named, low, high);
}

#[cfg(test)]
mod rt_tlas_fast_and_bufpool_tests {
    use super::*;

    #[test]
    fn rt_buf_pool_respects_resting_horizon_best_fit_and_eviction() {
        let mut pool = RtBufPool::default();
        let mut evicted = Vec::new();
        assert!(
            recycle_rt_buf(
                &mut pool,
                PooledRtBuf { retired_frame: 10, handle: 101, gpu: 0x1000, cpu: 0x2000, len: 128 << 10 },
                true,
                10,
                &mut evicted,
            )
            .is_ok()
        );
        assert!(
            recycle_rt_buf(
                &mut pool,
                PooledRtBuf { retired_frame: 10, handle: 102, gpu: 0x3000, cpu: 0x4000, len: 64 << 10 },
                true,
                10,
                &mut evicted,
            )
            .is_ok()
        );
        assert!(evicted.is_empty());
        // Before `10 + RESTING_FRAMES (14)`, neither buffer is eligible when `rests_on == true`.
        assert_eq!(take_retired_rt_buf(&mut pool, 64 << 10, true, 13), None);
        // At `finished == 14`, best-fit picks the exact 64 KiB buffer (`102`) over 128 KiB (`101`).
        let picked = take_retired_rt_buf(&mut pool, 64 << 10, true, 14).expect("64 KiB fit");
        assert_eq!(picked.handle, 102);
        assert_eq!(pool.total_bytes, 128 << 10);
        // 128 KiB is within `2x` of 64 KiB -> reused next; > 2x (32 KiB ask vs 128 KiB) is skipped.
        assert_eq!(take_retired_rt_buf(&mut pool, 32 << 10, true, 14), None);
        let picked2 = take_retired_rt_buf(&mut pool, 64 << 10, true, 14).expect("128 KiB 2x fit");
        assert_eq!(picked2.handle, 101);
        assert_eq!(pool.total_bytes, 0);

        // Oversized (> 4 MiB) or null-cpu buffers are rejected back to caller for normal burial.
        assert_eq!(
            recycle_rt_buf(
                &mut pool,
                PooledRtBuf { retired_frame: 1, handle: 999, gpu: 1, cpu: 1, len: (4 << 20) + 65536 },
                false,
                100,
                &mut evicted,
            ),
            Err(999)
        );
        assert_eq!(
            recycle_rt_buf(
                &mut pool,
                PooledRtBuf { retired_frame: 1, handle: 998, gpu: 1, cpu: 0, len: 64 << 10 },
                false,
                100,
                &mut evicted,
            ),
            Err(998)
        );

        // Fill up to `MAX_RT_BUF_POOL_BYTES` (`32 MiB` = 8 x 4 MiB) and verify oldest retired
        // entry is evicted into `evicted` (outside the lock) when a 9th 4 MiB buffer arrives.
        for i in 0..8u64 {
            assert!(
                recycle_rt_buf(
                    &mut pool,
                    PooledRtBuf {
                        retired_frame: 20 + i,
                        handle: 200 + i,
                        gpu: 0x10000 * (i + 1),
                        cpu: 0x20000 * (i as usize + 1),
                        len: 4 << 20,
                    },
                    true,
                    25, // frames 20 and 21 are retired (`+ 4 <= 25`)
                    &mut evicted,
                )
                .is_ok()
            );
        }
        assert_eq!(pool.total_bytes, 32 << 20);
        assert!(evicted.is_empty());
        assert!(
            recycle_rt_buf(
                &mut pool,
                PooledRtBuf {
                    retired_frame: 28,
                    handle: 299,
                    gpu: 0x99000,
                    cpu: 0x88000,
                    len: 4 << 20,
                },
                true,
                25,
                &mut evicted,
            )
            .is_ok()
        );
        assert_eq!(evicted, vec![200]);
        assert_eq!(pool.total_bytes, 32 << 20);
    }

    #[test]
    fn inline_aabb_matches_compute_positions_bounds_and_non_overlapping_tlas_layout() {
        let pts = [
            [-12.5f32, 40.0, 3.25],
            [f32::NAN, 999.0, -999.0],
            [105.0, -8.0, f32::INFINITY],
            [88.0, -4.5, 19.0],
        ];
        let (mut low, mut high) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for p in &pts {
            if p[0].is_finite() && p[1].is_finite() && p[2].is_finite() {
                for k in 0..3 {
                    low[k] = low[k].min(p[k]);
                    high[k] = high[k].max(p[k]);
                }
            }
        }
        assert_eq!((low, high), compute_positions_bounds(&pts));
        assert_eq!(low, [-12.5, -4.5, 3.25]);
        assert_eq!(high, [88.0, 40.0, 19.0]);

        for n in [0usize, 1, 15, 16, 17, 4096] {
            let rec_off = records_at(n);
            let arr_off = array_at(n);
            let total = arr_off + 4 * n.max(1);
            assert!(CONTRIBUTIONS_AT + 4 * n <= rec_off, "n={n}");
            assert_eq!(rec_off % 64, 0, "n={n}");
            assert!(rec_off + 72 * n.max(1) <= arr_off, "n={n}");
            assert_eq!(arr_off % 16, 0, "n={n}");
            if n == 0 {
                assert!(total <= 256, "256-byte zero prefix must cover entire 0-instance layout");
            }
        }
    }

    #[test]
    fn stale_memo_caches_within_epoch_and_recomputes_on_epoch_bump() {
        let memo = AtomicU64::new(0);
        let calls = std::cell::Cell::new(0u32);
        let v1 = cached_stale_count(&memo, 7, || {
            calls.set(calls.get() + 1);
            3
        });
        assert_eq!(v1, 3);
        assert_eq!(calls.get(), 1);
        let v2 = cached_stale_count(&memo, 7, || {
            calls.set(calls.get() + 1);
            99
        });
        assert_eq!(v2, 3);
        assert_eq!(calls.get(), 1);
        let v3 = cached_stale_count(&memo, 8, || {
            calls.set(calls.get() + 1);
            5
        });
        assert_eq!(v3, 5);
        assert_eq!(calls.get(), 2);
    }
}

/// The view's texture, in texels.
const VIEW_SIZE: [u32; 2] = [384, 384];

/// Half the side of the square the view shows, in the title's units (metres):
/// `WINMAC_METAL_RT_VIEW_SPAN`, 150 unless set.
fn view_span() -> f32 {
    static SPAN: OnceLock<f32> = OnceLock::new();
    *SPAN.get_or_init(|| {
        std::env::var("WINMAC_METAL_RT_VIEW_SPAN").ok().and_then(|v| v.trim().parse::<f32>().ok()).filter(|s| *s > 0.0).unwrap_or(150.0)
    })
}

/// The map of a top level whose instances with a built bottom level stand at `positions`
/// (their transforms' translations): centred on the median instance in x and y (the title's
/// structures hold what is streamed around the player, and WinMac does not know the title's
/// view matrix), rays from above the highest instance, the brightness over the heights from
/// a little under the 5th hundredth of the instances to well over the 95th.
fn view_of(positions: &mut Vec<[f32; 3]>) -> Option<[f32; 6]> {
    positions.retain(|p| p.iter().all(|c| c.is_finite()));
    if positions.is_empty() {
        return None;
    }
    let n = positions.len();
    let mut nth = |axis: usize, k: usize| -> f32 {
        let k = k.min(n - 1);
        positions.select_nth_unstable_by(k, |a, b| a[axis].total_cmp(&b[axis]));
        positions[k][axis]
    };
    let (x, y) = (nth(0, n / 2), nth(1, n / 2));
    let (low, high, most) = (nth(2, n / 20), nth(2, n - 1 - n / 20), nth(2, n - 1));
    Some([x, y, view_span(), most + 1000.0, low - 5.0, high + 60.0])
}

/// A top level with no instance, for a structure view that names nothing built: its header's buffer, as a built top level's, with a count of 0.
struct Empty {
    #[allow(dead_code)]
    object: Arc<Object>,
    data: Arc<Buffer>,
}

/// Made at the first trace through a view that names nothing, in a submission of its own.
fn empty(m: &Metal) -> Option<&'static Empty> {
    static MADE: OnceLock<Option<Empty>> = OnceLock::new();
    MADE.get_or_init(|| {
        let stand = stand_in(m)?;
        let mut desc = [RtDesc { top: 1, count: 1, ..Default::default() }];
        if !m.structure_sizes(&mut desc) || desc[0].size == 0 {
            return None;
        }
        let object = Object::new(m, desc[0].size)?;
        let records = records_at(1);
        let data = Buffer::new(m, array_at(1) + 4)?;
        data.write(array_at(1), &[NONE]);
        data.write(0, &[object.id, data.gpu + CONTRIBUTIONS_AT as u64]);
        // The count stays 0; the one record names the stand-in, masked out.
        data.write(records, &[Record { transform: [0; 12], options: 0, mask: 0, table: 0, user: 0, bottom: stand.object.id }]);
        let mut s = Stream::default();
        s.build_top(object.handle, 0, desc[0].scratch, (data.handle, records as u64), (data.handle, COUNT_AT as u64), 1);
        if let Err(at) = m.submit(&mut s) {
            tracing::warn!(at, "metal rt: the empty top level's build was refused");
            return None;
        }
        object.submitted.store(true, Ordering::Relaxed);
        sound::sent(&object);
        tidy::stays(&object);
        Some(Empty { object, data })
    })
    .as_ref()
}

/// Structures used ahead of their build, by the order the lists reach the GPU's queue: segments
/// handed over; top levels built in them one of whose bottom levels' builds had not been handed
/// over (and such bottom levels); structures traced or copied from whose own build had not.
static AHEAD: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// A list's segment is handed to the GPU's queue with what its commands name (`kept`): its
/// builds count as on the GPU from here, and what it uses that is not is counted. A record
/// names an object when it is recorded, so a list recorded later and submitted earlier could
/// name an object nothing has built yet (counted 0 in every run of 8 December).
pub(crate) fn handed_over(kept: &[Kept]) {
    if kept.is_empty() {
        return;
    }
    late::handed_over(kept);
    let diag_fast = rt_diag_fast_on();
    if !diag_fast {
        AHEAD[0].fetch_add(1, Ordering::Relaxed);
    }
    let submit_frame = crate::frame::current().max(1);
    for k in kept {
        if let Kept::Building(b) = k {
            let _ = b.object.submitted_frame.compare_exchange(
                0,
                submit_frame,
                Ordering::Release,
                Ordering::Relaxed,
            );
            b.object.submitted.store(true, Ordering::Release);
            b.handed.store(submit_frame, Ordering::Release);
        }
    }
    sound::handed_over(kept);
    if diag_fast {
        return;
    }
    for k in kept {
        match k {
            Kept::Building(b) if b.top => {
                let unbuilt = b.holds.iter().filter(|o| !o.submitted.load(Ordering::Relaxed)).count() as u64;
                if unbuilt > 0 {
                    AHEAD[1].fetch_add(1, Ordering::Relaxed);
                    AHEAD[2].fetch_add(unbuilt, Ordering::Relaxed);
                }
            }
            Kept::Built(b) if !b.object.submitted.load(Ordering::Relaxed) => {
                AHEAD[3].fetch_add(1, Ordering::Relaxed);
            }
            _ => {}
        }
    }
}

/// `WINMAC_METAL_RT=only`: dispatches dropped because their program still walks the console's
/// structures, and the programs they were of.
static WALKS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// A dispatch of program `hash`, which walks and has no replacement taken, is dropped: counted,
/// and the program said once.
pub(crate) fn walk_dropped(hash: &str) {
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    WALKS[0].fetch_add(1, Ordering::Relaxed);
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.iter().any(|h| h == hash) {
        said.push(hash.to_owned());
        WALKS[1].fetch_add(1, Ordering::Relaxed);
        tracing::warn!(hash, "metal rt: only: a program that walks the console's structures has no replacement taken (WINMAC_SHADER_REPLACE); its dispatches are dropped");
    }
}

/// Structure views bound for a replacement's query since the start: to the top level built at
/// the address the view names, and to the empty one (no view, or nothing built there).
static TRACED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Stage 5: the GPU address a replacement's structure slot
/// `t248+k space1` is given for the title's structure view that names `title`: the header of
/// the Metal top level built there, with what the list must keep while its dispatch may run;
/// the empty top level's where the view names nothing or nothing is built there. `None` on a
/// device with no ray tracing: the dispatch is dropped.
pub(crate) fn traced(title: Option<u64>, k: u8) -> Option<(u64, u64, Option<Kept>)> {
    // `WINMAC_METAL_RT_TRACE_EMPTY` (a diagnostic): `1`: every structure slot gets the empty top level, so every
    // query misses; `k0` to `k3`: only slot `t248+k` does. Against a run without it, this shows whether a
    // replacement's rays hit anything, and through which of its views.
    static ALWAYS_EMPTY: OnceLock<u8> = OnceLock::new();
    let always_empty = *ALWAYS_EMPTY.get_or_init(|| {
        let mask = match std::env::var("WINMAC_METAL_RT_TRACE_EMPTY").ok().as_deref().map(str::trim) {
            Some("1") => 0xF,
            Some(v) => v.strip_prefix('k').and_then(|k| k.parse::<u8>().ok()).filter(|k| *k < 4).map_or(0, |k| 1 << k),
            None => 0,
        };
        if mask != 0 {
            tracing::warn!("WINMAC_METAL_RT_TRACE_EMPTY: replacements' queries through structure slots of mask {mask:#x} trace an empty top level; their rays miss");
        }
        mask
    });
    if always_empty & (1 << (k & 3)) == 0
        && let Some(built) = title.and_then(structure).filter(|b| b.top)
        && let Some(header) = built.header()
    {
        TRACED[0].fetch_add(1, Ordering::Relaxed);
        if !built.ranges.is_empty() {
            let stale = if rt_tlas_fast_on() {
                cached_stale_count(
                    &built.stale_memo,
                    STALE_EPOCH.load(Ordering::Acquire),
                    || built.ranges.iter().filter(|r| r.stale.load(Ordering::Relaxed)).count() as u64,
                )
            } else {
                built.ranges.iter().filter(|r| r.stale.load(Ordering::Relaxed)).count() as u64
            };
            WITHOUT[3].fetch_add(1, Ordering::Relaxed);
            WITHOUT[4].fetch_add(u64::from(stale > 0), Ordering::Relaxed);
            WITHOUT[5].fetch_add(stale, Ordering::Relaxed);
        }
        let array = built.array().unwrap_or(header);
        return Some((header, array, Some(Kept::Built(built))));
    }
    let e = empty(super::metal()?)?;
    TRACED[1].fetch_add(1, Ordering::Relaxed);
    // (its instance array is not read: it has no instance and so no hit)
    Some((e.data.gpu, e.data.gpu + array_at(1) as u64, None))
}

/// The counters' line, once a second while the hooks are in place (called at each present).
pub(crate) fn tick() {
    if !crate::bvh::hooked() {
        return;
    }
    if auto_compact_on() {
        static PREV_PRESENT: Mutex<Option<Instant>> = Mutex::new(None);
        let now_p = Instant::now();
        let mut g = PREV_PRESENT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = g.replace(now_p) {
            let ns = now_p.duration_since(prev).as_nanos().min(u128::from(u64::MAX)) as u64;
            // Ignore > 500 ms menu/boot gaps so smoothed gameplay pacing is not skewed by pauses.
            if ns <= 500_000_000 {
                let old = AUTO_COMPACT_FRAME_NS.load(Ordering::Relaxed);
                let smoothed = if old == 0 { ns } else { (old.saturating_mul(3).saturating_add(ns)) / 4 };
                AUTO_COMPACT_FRAME_NS.store(smoothed, Ordering::Relaxed);
            }
        }
        drop(g);
    }
    settle();
    tidy::look();
    static LAST: Mutex<Option<(Instant, Vec<u64>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let c = crate::rt::counts();
    let Some((at, before)) = last.as_ref() else {
        *last = Some((now, c.to_vec()));
        return;
    };
    if now.duration_since(*at) < Duration::from_secs(1) {
        return;
    }
    let d = |i: usize| c[i] - before[i];
    let by_why = |base: usize| -> String {
        let named: Vec<String> = Refusal::ALL.iter().enumerate().filter(|(i, _)| c[base + i] > 0).map(|(i, r)| format!("{} {}", r.name(), c[base + i])).collect();
        if named.is_empty() { "none".to_owned() } else { named.join(", ") }
    };
    if count_flags() {
        let flags: Vec<_> = (0..64).filter_map(|i| {
            let n = BUILD_COUNTS[i].load(Ordering::Relaxed);
            (n > 0).then(|| (i, n, TRI_COUNTS[i].load(Ordering::Relaxed), usage(i as u32, false)))
        }).collect();
        tracing::info!(?flags, "BLAS distribution");
    }
    tracing::info!(
        "metal rt: builds: bottom {} (+{}), top {} (+{}); of them updates built in full {}, of rehydrates {}, into the object standing {}; \
         refused: {}; instances {} (+{}): {} name no built bottom level (+{}), {} name none; \
         decoded: {} index buffers, {} geometries' positions ({} vertices); \
         {} structures hold {:.1} MiB ({} bytes), their buffers {:.1} MiB; {} triangles, {} bottom levels with none, {} transforms; \
         copies shared {} ({} with no source); ended {}; objects made {}; no list {}, no memory {}; \
         calls: prebuild {}, build {}, rehydrate {}, copy {}; prebuilds a build would refuse: {}",
        c[C_BOTTOMS],
        d(C_BOTTOMS),
        c[C_TOPS],
        d(C_TOPS),
        c[C_UPDATES],
        c[C_REHYDRATES],
        c[C_IN_PLACE],
        by_why(C_REFUSED),
        c[C_INSTANCES],
        d(C_INSTANCES),
        c[C_UNBUILT],
        d(C_UNBUILT),
        c[C_NULL],
        c[C_DECODED],
        c[C_POSITIONS],
        c[C_POSITION_VERTICES],
        LIVE.load(Ordering::Relaxed),
        BYTES.load(Ordering::Relaxed) as f64 / f64::from(1u32 << 20),
        BYTES.load(Ordering::Relaxed),
        BUFFER_BYTES.load(Ordering::Relaxed) as f64 / f64::from(1u32 << 20),
        c[C_TRIANGLES],
        c[C_EMPTY],
        c[C_TRANSFORMS],
        c[C_COPIES],
        c[C_COPY_WITHOUT],
        c[C_ENDED],
        c[C_MADE],
        c[C_NO_LIST],
        c[C_NO_MEMORY],
        c[C_CALL_PREBUILDS],
        c[C_CALL_BUILDS],
        c[C_CALL_REHYDRATES],
        c[C_CALL_COPIES],
        by_why(C_PREBUILD_REFUSED),
    );
    *last = Some((now, c.to_vec()));
    if rt_tf_diag_on() {
        static LAST_TF: Mutex<Option<Instant>> = Mutex::new(None);
        let mut g_tf = LAST_TF.lock().unwrap_or_else(|e| e.into_inner());
        let prev = *g_tf.get_or_insert(now);
        if now.duration_since(prev) >= Duration::from_secs(5) {
            *g_tf = Some(now);
            let gt: [u64; 13] = std::array::from_fn(|i| GEOM_TF_DIAG[i].swap(0, Ordering::Relaxed));
            let it: [u64; 13] = std::array::from_fn(|i| INST_TF_DIAG[i].swap(0, Ordering::Relaxed));
            if gt[0] + it[0] > 0 {
                tracing::info!(
                    "metal rt transforms (5s): geom(n={}, m[<1e4={},1e4..1e5={},1e5..1e6={},>=1e6={},nf={}], t[<1e4={},1e4..1e5={},1e5..1e6={},>=1e6={},nf={}], t0={}, id={}) \
                     inst(n={}, m[<1e4={},1e4..1e5={},1e5..1e6={},>=1e6={},nf={}], t[<1e4={},1e4..1e5={},1e5..1e6={},>=1e6={},nf={}], t0={}, id={})",
                    gt[0], gt[1], gt[2], gt[3], gt[4], gt[5], gt[6], gt[7], gt[8], gt[9], gt[10], gt[11], gt[12],
                    it[0], it[1], it[2], it[3], it[4], it[5], it[6], it[7], it[8], it[9], it[10], it[11], it[12],
                );
            }
        }
    }
    if crate::mac_switches::metal_rt_tlas_unchanged_diag() {
        static LAST_TLAS_DIAG: Mutex<Option<Instant>> = Mutex::new(None);
        let mut g_t = LAST_TLAS_DIAG.lock().unwrap_or_else(|e| e.into_inner());
        let prev = *g_t.get_or_insert(now);
        if now.duration_since(prev) >= Duration::from_secs(5) {
            *g_t = Some(now);
            let snap = TLAS_UNCHANGED_DIAG
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .map(|st| (st.buckets, st.base_loop_ns, st.hash_pass_ns, st.timed_instances));
            if let Some((buckets, base_ns, hash_ns, timed_inst)) = snap {
                let mut tot_att = 0u64;
                let mut tot_pre = 0u64;
                let mut tot_fail = 0u64;
                let mut tot_rec = 0u64;
                let mut tot_cls = [0u64; 7];
                for b in &buckets {
                    tot_att += b.attempts;
                    tot_pre += b.pre_skipped;
                    tot_fail += b.failed;
                    tot_rec += b.recorded;
                    for k in 0..7 {
                        tot_cls[k] += b.classes[k];
                    }
                }
                let ns_per_inst = if timed_inst > 0 { hash_ns as f64 / timed_inst as f64 } else { 0.0 };
                let fmt_b = |label: &str, b: &TlasBucketStats| -> String {
                    format!(
                        "{label}[att={},pre={},fail={},rec={},1st={},gap={},usg={},gen={},cnt={},hsh={},unch={},min={},max={}]",
                        b.attempts, b.pre_skipped, b.failed, b.recorded,
                        b.classes[0], b.classes[1], b.classes[2], b.classes[3],
                        b.classes[4], b.classes[5], b.classes[6],
                        b.display_min(), b.max_n
                    )
                };
                tracing::info!(
                    target: "winmac_gpu::metal",
                    c_tops = c[C_TOPS],
                    attempts = tot_att,
                    pre_skipped = tot_pre,
                    failed = tot_fail,
                    recorded = tot_rec,
                    first = tot_cls[0],
                    gap = tot_cls[1],
                    usage_diff = tot_cls[2],
                    new_gen = tot_cls[3],
                    count_diff = tot_cls[4],
                    hash_diff = tot_cls[5],
                    unchanged = tot_cls[6],
                    base_loop_ms = format_args!("{:.3}", base_ns as f64 / 1e6),
                    hash_pass_ms = format_args!("{:.3}", hash_ns as f64 / 1e6),
                    hash_ns_per_inst = format_args!("{:.2}", ns_per_inst),
                    b0 = %fmt_b("<=16", &buckets[0]),
                    b1 = %fmt_b("17..256", &buckets[1]),
                    b2 = %fmt_b("257..2500", &buckets[2]),
                    b3 = %fmt_b(">2500", &buckets[3]),
                    "WINMAC_METAL_RT_TLAS_UNCHANGED_DIAG stats"
                );
            }
        }
    }
    if crate::mac_switches::metal_rt_check() {
        let k: [u64; 7] = std::array::from_fn(|i| CHECKED[i].load(Ordering::Relaxed));
        tracing::info!(
            "metal rt check: {} geometries read; a plain index past the vertices {}; packed: an index past the vertices {}, a read past the buffer {}, \
             more triangles asked than held {}; a quantised header not finite {}; indices unreadable {}",
            k[0], k[1], k[2], k[3], k[4], k[5], k[6]
        );
    }
    if crate::mac_switches::metal_rt_free() {
        let f: [u64; 6] = std::array::from_fn(|i| FREED[i].load(Ordering::Relaxed));
        tracing::info!(
            "metal rt: frees (WINMAC_METAL_RT_FREE): the title's frees {}; structures ended by a free of an arena range {}, of a block {}, of another address {}, with streamed memory taken back {}; frees that named nothing {}; in the table now {}",
            f[0], f[1], f[2], f[3], f[4], f[5], map_read().len()
        );
    }
    let pre: [u64; 3] = std::array::from_fn(|i| crate::rt::PREBUILT[i].load(Ordering::Relaxed));
    if crate::mac_switches::metal_rt_only() {
        let a: [u64; 3] = std::array::from_fn(|i| ASKS[i].load(Ordering::Relaxed));
        let w: [u64; 2] = std::array::from_fn(|i| WALKS[i].load(Ordering::Relaxed));
        tracing::info!(
            "metal rt: only: prebuilds answered with Metal's sizes, {:.1} MiB of results told since the start; compacted sizes asked: {} answered from the structure, {} with 0, {} of another type; \
             the title's failed structure allocations {}; dispatches of programs that still walk the console's structures, dropped: {} (of {} programs)",
            pre[1] as f64 / f64::from(1u32 << 20), a[0], a[1], a[2],
            crate::bvh::alloc_failures().map_or_else(|| "not known".to_owned(), |n| n.to_string()), w[0], w[1]
        );
    }
    if pre[2] > 0 {
        tracing::info!(
            "metal rt: prebuild sizes (WINMAC_METAL_RT_SIZES): {} prebuilds; the console builder told {:.1} MiB of results, Metal would tell {:.1} MiB; the title's failed structure allocations {}",
            pre[2], pre[0] as f64 / f64::from(1u32 << 20), pre[1] as f64 / f64::from(1u32 << 20),
            crate::bvh::alloc_failures().map_or_else(|| "not known".to_owned(), |n| n.to_string())
        );
    }
    let ra = crate::bvh::rehydrate_answers();
    tracing::info!("metal rt: rehydrate calls {}, of them not answered with success by the console builder {} (the last such answer {:#x})", ra[0], ra[1], ra[2]);
    let ahead: [u64; 4] = std::array::from_fn(|i| AHEAD[i].load(Ordering::Relaxed));
    tracing::info!(
        "metal rt: order: {} segments with structures handed to the queue; top levels built ahead of a bottom level's build {} ({} such bottom levels); structures traced or copied from ahead of their own build {}",
        ahead[0], ahead[1], ahead[2], ahead[3]
    );
    let s3: [u64; 7] = std::array::from_fn(|i| STAGE3[i].load(Ordering::Relaxed));
    if s3.iter().any(|&n| n != 0) || refit_on() || copy_on() {
        tracing::info!(
            "metal rt: size queries reused {}, periodic rebuilds {} (interval {})",
            SIZE_HITS.load(Ordering::Relaxed), REFRESHES.load(Ordering::Relaxed), refresh_interval()
        );
        tracing::info!(
            "metal rt: stage 3: refits {}, updates built in full where no refit could be {}; copies as structures of their own {}, of them compacted {} \
             ({:.1} MiB saved), compacting copies cloned for want of the size {}; top levels' copies shared {}",
            s3[0], s3[1], s3[2], s3[3], s3[5] as f64 / f64::from(1u32 << 20), s3[4], s3[6]
        );
    }
    let rc = [REFIT_CACHE[0].load(Ordering::Relaxed), REFIT_CACHE[1].load(Ordering::Relaxed)];
    if rc != [0, 0] || refit_cache_on() {
        tracing::info!(
            "metal rt: refit cache (WINMAC_METAL_RT_REFIT_CACHE): {} format-53 index decodes reused, {} positions' pool slots recycled, max slots seen {}, overflows {}",
            rc[0],
            rc[1],
            REFIT_POOL_MAX_SLOTS_SEEN.load(Ordering::Relaxed),
            REFIT_POOL_OVERFLOWS.load(Ordering::Relaxed)
        );
    }
    let ac = [
        AUTO_COMPACT[0].load(Ordering::Relaxed),
        AUTO_COMPACT[1].load(Ordering::Relaxed),
        AUTO_COMPACT[2].load(Ordering::Relaxed),
        AUTO_COMPACT[3].load(Ordering::Relaxed),
    ];
    if ac != [0, 0, 0, 0] || auto_compact_on() {
        tracing::info!(
            "metal rt: auto-compact (WINMAC_METAL_RT_AUTO_COMPACT): {} static BLASes compacted ({:.1} MiB saved), {} superseded before swap, {} heavy-frame deferrals",
            ac[0],
            ac[1] as f64 / f64::from(1u32 << 20),
            ac[2],
            ac[3]
        );
    }
    if let Some(p) = pool() {
        let s = p.state.lock().unwrap_or_else(|e| e.into_inner());
        tracing::info!(
            "metal rt: positions' pool: {} copies of {} triangles in {:.1} MiB of {} (the most {:.1}, peak_end {:.1} MiB); {} copies refused for room",
            s.copies, s.triangles, s.used as f64 / f64::from(1u32 << 20), p.size >> 20, s.most as f64 / f64::from(1u32 << 20), s.peak_end as f64 / f64::from(1u32 << 20), s.refused
        );
        if let PoolMemory::Parts(parts) = &p.memory {
            tracing::info!(
                "metal rt: positions' pool: {} of {} parts resident, {} MiB of {}",
                s.open(), parts.each.len(), (s.open() * parts.step).min(p.size) >> 20, p.size >> 20
            );
        }
        let w: [u64; 6] = std::array::from_fn(|i| WITHOUT[i].load(Ordering::Relaxed));
        tracing::info!(
            "metal rt: positions' copies by instance: {} instances named a built bottom level; of them with no copy {} of a copied structure and {} others;              {} structure views bound to a top level with copies, {} of them with a copy whose bottom level was built again in place since ({} such copies)",
            w[0], w[1], w[2], w[3], w[4], w[5]
        );
        // The ray counters, as a replacement adds to them (16 dwords from byte 34000): per position block lanes at
        // its position test, lanes with positions, normals of length 0; then lanes at the facing test and passing it.
        // SAFETY: inside the counters' 64 KiB; the GPU adds to them while this reads, for a log.
        let c: [u32; 14] = std::array::from_fn(|i| unsafe { p.counts.at.add(34000 + 4 * i).cast::<u32>().read_volatile() });
        if c.iter().any(|&n| n != 0) {
            tracing::info!(
                "metal rt: positions read by replacements since the start (wrapping): blocks' lanes at the position test / with positions / normals of length 0: {}/{}/{}, {}/{}/{}, {}/{}/{}, {}/{}/{}; lanes at the facing test {}, passing it {}",
                c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7], c[8], c[9], c[10], c[11], c[12], c[13]
            );
        }
    }
    let traced = [TRACED[0].load(Ordering::Relaxed), TRACED[1].load(Ordering::Relaxed)];
    if traced != [0, 0] {
        tracing::info!(
            "metal rt: structure views bound for replacements' queries: {} to the top level built at the view's address, {} to the empty one",
            traced[0], traced[1]
        );
    }
    let tops = std::mem::take(&mut *TOPS.lock().unwrap_or_else(|e| e.into_inner()));
    VIEW_MOST.store(tops.values().map(|t| t.2).max().unwrap_or(0), Ordering::Relaxed);
    if rt_diag_on() {
        diag_tick_report(now);
    }
    let text: Vec<String> = tops
        .iter()
        .map(|(at, (builds, n, named, low, high))| {
            format!("{at:#x}: {builds} builds, {n} instances, {named} with a bottom level, from ({:.0}, {:.0}, {:.0}) to ({:.0}, {:.0}, {:.0})", low[0], low[1], low[2], high[0], high[1], high[2])
        })
        .collect();
    tracing::info!("metal rt: top levels built since the last line ({}): {}", tops.len(), text.join("; "));
}

/// Bytes of the Metal structures alive, how many there are, and the bytes of their buffers.
#[cfg(test)]
pub(crate) fn held() -> (u64, u64, u64) {
    (BYTES.load(Ordering::Relaxed), LIVE.load(Ordering::Relaxed), BUFFER_BYTES.load(Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With no room asked for, a top level's object and buffer are what they were; with it, the small ones have the
    /// least, the large ones the share, and neither is ever under what the build needs.
    #[test]
    fn a_top_levels_room() {
        for n in [0usize, 1, 63, 64, 65, 3504, 6655] {
            assert_eq!(top_capacity(n, 0), n.max(1).next_multiple_of(64));
            assert_eq!(top_object_size(216 * n as u64 + 704, 0), 216 * n as u64 + 704);
            for percent in [1, 100, 300] {
                assert!(top_capacity(n, percent) >= (n + n * percent as usize / 100).max(320));
                assert!(top_object_size(216 * n as u64 + 704, percent) >= (216 * n as u64 + 704).max(64 << 10));
                assert_eq!(top_object_size(216 * n as u64 + 704, percent) % 256, 0);
            }
        }
        assert_eq!((top_capacity(3504, 300), top_object_size(758_720, 300)), (14_016, 3_034_880));
    }

    /// `WINMAC_RT_TOP_LEAST`: a small level that is made for one instance takes the 306 it had in picture 8732 of the
    /// mission, and as many as asked for; without it there was no room. The large ones and those with no room asked for
    /// are as before.
    #[test]
    fn a_small_top_levels_least_room() {
        // Instances and the bytes Metal asked for them, as the drives' lines had them.
        let measured = [(1usize, 704u64), (57, 12_864), (306, 66_752), (1478, 320_256), (3504, 758_720), (6319, 1_367_808)];
        assert!(object_size(704, 300, 0) < 66_752, "64 KiB are not enough for 306 instances");
        for least in [320u64, 4096, 16_384] {
            let (size, room) = (object_size(704, 300, least), capacity_for(1, 300, least));
            assert!(size % 256 == 0 && room % 64 == 0 && room >= least as usize);
            for (n, needs) in measured.into_iter().filter(|(n, _)| *n as u64 <= least) {
                assert!(size >= needs && room >= n, "made for one instance, {least} at least: {size} bytes, {room} instances; {n} need {needs}");
            }
        }
        for least in [0, 4096] {
            assert_eq!((capacity_for(3504, 300, least), object_size(758_720, 300, least)), (14_016, 3_034_880));
            assert_eq!((capacity_for(1, 0, least), object_size(704, 0, least)), (64, 704));
        }
        assert_eq!((capacity_for(1, 300, 0), object_size(704, 300, 0)), (320, 64 << 10));
    }

    #[test]
    fn rt_update_layout_ignores_locations_but_checks_all_descriptor_fields() {
        let words = [7, 16, 12, 30, 8, 4, 1, 2, 1, 0, 0, 36, 12];
        for i in 0..words.len() {
            let mut changed = words;
            changed[i] += 1;
            assert_eq!(layout(&words) != layout(&changed), matches!(i, 2 | 3 | 6 | 7 | 8 | 9), "word {i}");
        }
    }

    #[test]
    fn rt_update_sizes_preserve_order_and_failure() {
        let hit = RtDesc { size: 10, scratch: 11, refit_scratch: 12, ..Default::default() };
        let miss = RtDesc::default();
        assert!(query_missing(&mut [], |_| panic!("empty batch")));
        assert!(query_missing(&mut [hit], |_| panic!("already sized")));
        assert!(!query_missing(&mut [miss], |_| false));
        let mut batch = [miss, hit, miss];
        assert!(!query_missing(&mut batch, |_| false));
        assert!(query_missing(&mut batch, |pending| {
            assert_eq!(pending.len(), 2);
            pending[0].size = 20;
            pending[1].size = 30;
            true
        }));
        assert_eq!(batch.map(|d| d.size), [20, 10, 30]);
        assert_eq!((batch[1].scratch, batch[1].refit_scratch), (11, 12));
    }

    #[test]
    fn rt_update_rebuild_schedule_is_staggered_and_optional() {
        let mut phases = HashSet::new();
        for dest in (1..=64).map(|i| i * 256) {
            assert!(!refresh_due(dest, 0, 0));
            assert!(refresh_due(dest, 0, 1));
            let due: Vec<_> = (0..96).filter(|&n| refresh_due(dest, n, 32)).collect();
            assert_eq!(due.len(), 3);
            assert_eq!(due, [due[0], due[0] + 32, due[0] + 64]);
            phases.insert(due[0]);
        }
        assert!(phases.len() > 1);
    }

    #[test]
    fn a_top_levels_records_start_on_64_bytes_after_its_contributions() {
        assert_eq!(records_at(0), 128);
        assert_eq!(records_at(1), 192);
        assert_eq!(records_at(16), 192);
        assert_eq!(records_at(17), 256);
        assert_eq!(std::mem::offset_of!(Record, user), 60);
        assert_eq!(std::mem::offset_of!(Record, bottom), 64);
    }

    #[test]
    fn every_vertex_format_stage_1_builds_has_a_metal_format_of_its_size() {
        // (DXGI number, MTLAttributeFormat, the bytes Metal reads of a vertex)
        let formats = [(6, 30, 12), (24, 41, 4), (10, 27, 8), (34, 25, 4), (13, 24, 8), (37, 22, 4), (11, 21, 8), (35, 19, 4), (28, 9, 4), (31, 12, 4), (49, 7, 2), (51, 10, 2)];
        for (dxgi, metal, bytes) in formats {
            assert_eq!(attribute(dxgi), Some(metal), "format {dxgi}");
            assert_eq!(crate::rt::vertex_bytes(dxgi), bytes, "format {dxgi}");
        }
        // The console's quantised position has none, nor has a format the builder refuses.
        assert_eq!(attribute(16), None);
        assert_eq!(attribute(41), None);
    }

    #[test]
    fn size_slot_stride_is_8_bytes_for_metal3_and_metal4() {
        let mut runs = Runs(BTreeMap::from([(0, SIZES_BYTES)]));
        let a = runs.take(SizeSlot::STRIDE).expect("first 8-byte slot");
        let b = runs.take(SizeSlot::STRIDE).expect("second 8-byte slot");
        assert_eq!(a, 0);
        assert_eq!(b, 8);
        assert_eq!(a % 8, 0);
        assert_eq!(b % 8, 0);
        // Little-endian Metal 3 (u32 write into zeroed u64) and Metal 4 (u64 write) both read back identically.
        let mut mem: u64 = 0;
        let ptr = &mut mem as *mut u64;
        unsafe {
            ptr.cast::<u32>().write_volatile(0x1234_5678);
            assert_eq!(ptr.read_volatile(), 0x1234_5678u64);
            ptr.write_volatile(0x0000_0001_2345_6789u64);
            assert_eq!(ptr.read_volatile(), 0x0000_0001_2345_6789u64);
        }
        runs.give(a, SizeSlot::STRIDE);
        runs.give(b, SizeSlot::STRIDE);
        assert_eq!(runs.take(SIZES_BYTES), Some(0));
    }

    /// `WINMAC_RT_COPY_SAFE`: off, the old rule whatever happened to the source; on, no size from before a refit.
    #[test]
    fn a_compacted_size_from_before_a_refit_is_not_taken() {
        for written in [0, 1, 4096, 8191, 8192, 8193] {
            for updates in [0, 1, 2, 63, u32::MAX] {
                let before = written > 0 && written < 8192;
                assert_eq!(compacts(written, 8192, updates, false), before, "off: {written} {updates}");
                assert_eq!(compacts(written, 8192, updates, true), before && updates == 0, "on: {written} {updates}");
            }
        }
    }

    /// `WINMAC_RT_COPY_SAFE`: a slot comes back once, in the order it went, and never before the GPU has run
    /// [`RESTING_FRAMES`] frames more, over 100,000 random steps.
    #[test]
    fn a_compacted_sizes_slot_rests_four_finished_frames() {
        let mut r = SlotsResting(VecDeque::new());
        r.put(10, 0);
        r.put(10, 8);
        r.put(11, 16);
        assert!(r.ready(0).is_empty() && r.ready(13).is_empty());
        assert_eq!(r.ready(14), [0, 8]);
        assert_eq!(r.ready(15), [16]);
        assert!(r.ready(u64::MAX - 8).is_empty());
        let (mut seed, mut frame, mut finished) = (0x9E37_79B9_7F4A_7C15u64, 1u64, 0u64);
        let (mut runs, mut held, mut let_go) = (Runs(BTreeMap::from([(0, 1 << 12)])), Vec::new(), HashMap::new());
        let mut again = 0;
        for _ in 0..100_000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            match seed % 8 {
                0 => frame += 1,
                1 => finished = (finished + 1 + seed / 8 % 3).min(frame - 1),
                2..=4 => {
                    for at in r.ready(finished) {
                        runs.give(at, SizeSlot::STRIDE);
                    }
                    if let Some(at) = runs.take(SizeSlot::STRIDE) {
                        assert!(!held.contains(&at));
                        if let Some(gone) = let_go.remove(&at) {
                            assert!(gone + RESTING_FRAMES <= finished, "slot {at} let go in {gone}, {finished} finished");
                            again += 1;
                        }
                        held.push(at);
                    }
                }
                _ if !held.is_empty() => {
                    let at = held.swap_remove((seed / 8) as usize % held.len());
                    r.put(frame, at);
                    let_go.insert(at, frame);
                }
                _ => {}
            }
        }
        assert!(again > 10_000, "{again}");
        for at in r.ready(frame + RESTING_FRAMES).into_iter().chain(held) {
            runs.give(at, SizeSlot::STRIDE);
        }
        assert_eq!(runs.take(1 << 12), Some(0));
    }

    /// The positions' pool in parts: whatever is taken and given back, a range lies in one part
    /// whole, no two overlap, and once all are back each part is one free run again.
    #[test]
    fn a_pools_ranges_never_lie_across_its_parts() {
        const STEP: u64 = 1 << 16;
        const PARTS: u64 = 5;
        let mut runs = Runs(BTreeMap::new());
        for i in [0, 2, 1, 4, 3] {
            runs.give_within(i * STEP, STEP, STEP);
        }
        assert_eq!(runs.0.len(), PARTS as usize, "each part a run of its own");
        assert_eq!(runs.take(STEP + 16), None, "more than a part");
        let mut held: Vec<(u64, u64)> = Vec::new();
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut refused = 0;
        for _ in 0..20_000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            if seed % 5 < 3 {
                let len = (16 + (seed >> 8) % 9000).next_multiple_of(16);
                match runs.take(len) {
                    Some(at) => {
                        assert_eq!(at / STEP, (at + len - 1) / STEP, "{at:#x}+{len:#x} in one part");
                        assert!(at + len <= PARTS * STEP);
                        assert!(held.iter().all(|&(a, l)| at + len <= a || a + l <= at), "{at:#x}+{len:#x} overlaps");
                        held.push((at, len));
                    }
                    None => refused += 1,
                }
            } else if !held.is_empty() {
                let (at, len) = held.swap_remove((seed >> 8) as usize % held.len());
                runs.give_within(at, len, STEP);
            }
        }
        assert!(refused > 0, "it was full at times");
        for (at, len) in held {
            runs.give_within(at, len, STEP);
        }
        assert_eq!(runs.0.iter().map(|(&a, &l)| (a, l)).collect::<Vec<_>>(), (0..PARTS).map(|i| (i * STEP, STEP)).collect::<Vec<_>>());
    }

    #[test]
    fn a_pools_parts_need_gpu_addresses_an_offset_reaches() {
        const S: u64 = 64 << 20;
        let near: Vec<u64> = (0..16).map(|i| 0x11_0000_0000 + (i * 7 % 16) * (S + (1 << 14))).collect();
        assert_eq!(parts_base(&near, S), Some(0x11_0000_0000), "in any order, with gaps");
        assert_eq!(parts_base(&[0x11_0000_0000, 0x11_0000_0000 + (1 << 31) - S - 1], S), Some(0x11_0000_0000));
        assert_eq!(parts_base(&[0x11_0000_0000, 0x11_0000_0000 + (1 << 31) - S], S), None, "2 GiB apart");
        assert_eq!(parts_base(&[], S), None);
    }

    /// With parts (`WINMAC_METAL_RT_POSITIONS_PARTS`) the memory of a part no copy needed is not
    /// there, a range's dword leads from the shaders' address to the byte the CPU sees it at, and the parts
    /// open one after another. Without the switch the pool is one buffer and a dword is the offset.
    #[test]
    fn a_pools_parts_open_as_its_ranges_need_them() {
        let Some(m) = crate::metal::metal() else {
            println!("SKIPPED a_pools_parts_open_as_its_ranges_need_them: no bridge");
            return;
        };
        assert!(positions_for_test(64), "the positions' pool");
        let p = pool().expect("the pool");
        let step = part_bytes();
        if step == 0 || step >= p.size {
            assert!(matches!(p.memory, PoolMemory::Whole(_)));
            assert_eq!((p.named(12345), p.place(12345).1, p.step()), (12345, 12345, u64::MAX));
            return;
        }
        let PoolMemory::Parts(parts) = &p.memory else { panic!("no parts") };
        assert_eq!(parts.each.len() as u64, p.size / step);
        for (i, w) in parts.each.iter().enumerate() {
            let at = i as u64 * step + 0x1230;
            assert_eq!(p.gpu() + u64::from(p.named(at)), w.gpu() + 0x1230, "part {i}: the dword's GPU address");
            assert_eq!(p.place(at), (w.handle(), 0x1230));
        }
        let there = |i: usize| m.probe_mincore(parts.each[i].cpu() as *const u8, step as usize).expect("mincore").0;
        let last = parts.each.len() - 1;
        if !p.state.lock().unwrap().is_open(last) {
            assert_eq!(there(last), 0, "no page of a part that is not open");
        }
        while p.state.lock().unwrap().open() <= last as u64 {
            let before = p.state.lock().unwrap().open();
            assert!(p.open(step, "test"));
            let s = p.state.lock().unwrap();
            assert!(s.open() == before + 1 || s.free.0.values().any(|&l| l >= step));
            if s.open() == before {
                break;
            }
        }
        println!("parts: {} of {} open, pages of the last one: {} KiB", p.state.lock().unwrap().open(), parts.each.len(), there(last) >> 10);
    }

    #[test]
    fn the_view_is_centred_on_the_median_instance_and_starts_above_the_highest() {
        let mut p: Vec<[f32; 3]> = (0..101).map(|i| [i as f32, 1000.0 - i as f32, 0.1 * i as f32]).collect();
        p.push([f32::NAN, 0.0, 0.0]);
        // One far instance does not move the centre.
        p.push([1.0e6, -1.0e6, 500.0]);
        let v = view_of(&mut p).expect("a view");
        assert!((v[0] - 51.0).abs() <= 1.0 && (v[1] - 949.0).abs() <= 1.0, "{v:?}");
        assert_eq!(v[3], 1500.0);
        assert!(v[4] < 1.0 && v[5] > 60.0 && v[5] < 80.0, "{v:?}");
        assert!(view_of(&mut Vec::new()).is_none());
    }

    #[test]
    fn intersection_policy_excludes_top_levels_and_dynamic_geometry() {
        for flags in 0..=127 {
            assert_eq!(static_usage(flags, false, 0), 0);
            for mode in [1, 2] {
                assert_eq!(static_usage(flags, true, mode), 0);
                let eligible = flags & !0x12 == 4;
                let actual = static_usage(flags, false, mode);
                assert_eq!(actual & 16 != 0, eligible);
                assert_eq!(actual & 32 != 0, eligible && mode == 2 && flags & 16 != 0);
            }
        }
        assert_eq!(usage(0, true), 0);
        assert_eq!(usage(8, true), 2);
        assert_eq!(usage(1 | 2 | 4 | 16, true), 0);
        assert_eq!(usage(1 | 8, false), 2, "a refit is asked for only under its switch");
    }

    #[test]
    fn stream_opt_gates_compacted_size_queries_to_allow_compaction_or_asks() {
        // Legacy mode (stream_opt=false): metal_rt_only always queries size on full builds.
        assert!(needs_compacted_size(false, 0, true, true, false, false));
        assert!(!needs_compacted_size(true, 2, true, true, false, true));
        // Optimized mode (stream_opt=true): skip non-compactable builds unless explicitly in `asks`.
        assert!(!needs_compacted_size(false, 0, true, true, true, false));
        assert!(!needs_compacted_size(false, 1 | 8, true, true, true, false));
        assert!(needs_compacted_size(false, 2, true, true, true, false));
        assert!(needs_compacted_size(false, 0, true, true, true, true));
        assert!(!needs_compacted_size(true, 2, true, true, true, true));
    }

    #[test]
    fn rt_map_fast_mirror_matches_btree_across_inserts_and_range_evictions() {
        let mut map = RtMap::<u64>::new();
        map.ensure_fast(true);
        for i in 0..512u64 {
            let addr = 0x1_0000_0000 + i * 256;
            map.insert(addr, i);
        }
        for i in 0..512u64 {
            let addr = 0x1_0000_0000 + i * 256;
            assert_eq!(map.get(&addr), Some(&i));
        }
        // Evict middle range [100..200) and verify exact parity between fast and ordered maps.
        let evicted = map.remove_range(0x1_0000_0000 + 100 * 256, 0x1_0000_0000 + 200 * 256);
        assert_eq!(evicted.len(), 100);
        for i in 0..512u64 {
            let addr = 0x1_0000_0000 + i * 256;
            let expected = (!(100..200).contains(&i)).then_some(&i);
            assert_eq!(map.get(&addr), expected);
            assert_eq!(map.ordered.get(&addr), expected);
        }
        assert_eq!(map.remove(&(0x1_0000_0000 + 50 * 256)), Some(50));
        assert_eq!(map.get(&(0x1_0000_0000 + 50 * 256)), None);
        assert_eq!(map.ordered.len(), map.fast.as_ref().unwrap().len());
    }

    #[test]
    fn expected_layout_matches_built_geometry_layout_for_all_formats() {
        use crate::rt::Described;
        // Empty geometry falls back to stand-in float3 stride 12.
        let empty = Geometry {
            described: Described {
                flags: 1,
                index_format: 53,
                vertex_format: 6,
                transform: 0,
                indices: 30,
                vertices: 0,
                ib: 0x2000,
                vb: 0x1000,
                stride: 16,
                swap: false,
            },
            vertex_len: 0,
            index_len: 64,
            transform: None,
        };
        assert_eq!(expected_layout(&empty), Some([0, 0, FLOAT3, 12, 1, 0]));

        // Quantised positions (format 16) + format-53 packed indices + transform.
        let quant_packed = Geometry {
            described: Described {
                flags: 0,
                index_format: 53,
                vertex_format: 16,
                transform: 0x3000,
                indices: 120,
                vertices: 64,
                ib: 0x2000,
                vb: 0x1000,
                stride: 8,
                swap: true,
            },
            vertex_len: 512,
            index_len: 128,
            transform: Some((0x3000, [0; 12])),
        };
        let words_qp: RtGeometry = [1, 0, 12, FLOAT3, 2, 0, 1, 40, 0, 3, 0, 768, 240];
        assert_eq!(expected_layout(&quant_packed), Some(layout(&words_qp)));

        // Plain 32-bit indices (format 42) + Half4 vertices (format 10).
        let plain32 = Geometry {
            described: Described {
                flags: 1,
                index_format: 42,
                vertex_format: 10,
                transform: 0,
                indices: 30,
                vertices: 20,
                ib: 0x4000,
                vb: 0x5000,
                stride: 16,
                swap: false,
            },
            vertex_len: 320,
            index_len: 120,
            transform: None,
        };
        let words_p32: RtGeometry = [1, 0, 16, 27, 2, 0, 2, 10, 1, 0, 0, 320, 120];
        assert_eq!(expected_layout(&plain32), Some(layout(&words_p32)));
    }

    #[test]
    fn ib_geom_matches_enforces_wrap_identity_alignment_bounds_and_header() {
        use crate::rt::Described;
        let g = Geometry {
            described: Described {
                flags: 1,
                index_format: 53,
                vertex_format: 6,
                transform: 0,
                indices: 60,
                vertices: 40,
                ib: 0x10_0000,
                vb: 0x20_0000,
                stride: 12,
                swap: true,
            },
            vertex_len: 480,
            index_len: 256,
            transform: None,
        };
        let base_place = super::super::memory::Place {
            handle: 7,
            offset: 128,
            wrap_offset: 128,
            gpu: 0x9000_0080,
            left: 512,
            id: None,
            wrap_id: 42,
        };
        let hdr = Some([12u32, 20u32, 0u32]);
        let cg = CachedIbGeom {
            index_format: 53,
            va: 0x10_0000,
            len: 256,
            wrap_id: 42,
            source_handle: 7,
            source_offset: 128,
            triangles: 20,
            vertices: 40,
            swap: true,
            header: hdr,
            out: 512,
        };
        assert!(ib_geom_matches(&cg, &g, Some(base_place), hdr));

        // Any change in wrap_id, handle, offset, alignment, remaining bytes, header, swap, or vertex count invalidates.
        assert!(!ib_geom_matches(&cg, &g, None, hdr));
        assert!(!ib_geom_matches(&cg, &g, Some(super::super::memory::Place { wrap_id: 43, ..base_place }), hdr));
        assert!(!ib_geom_matches(&cg, &g, Some(super::super::memory::Place { handle: 8, ..base_place }), hdr));
        assert!(!ib_geom_matches(&cg, &g, Some(super::super::memory::Place { offset: 132, ..base_place }), hdr));
        assert!(!ib_geom_matches(&CachedIbGeom { source_offset: 130, ..cg }, &g, Some(super::super::memory::Place { offset: 130, ..base_place }), hdr));
        assert!(!ib_geom_matches(&cg, &g, Some(super::super::memory::Place { left: 255, ..base_place }), hdr));
        assert!(!ib_geom_matches(&cg, &g, Some(base_place), Some([12, 21, 0])));
        assert!(!ib_geom_matches(&cg, &g, Some(base_place), None));
        assert!(!ib_geom_matches(&CachedIbGeom { header: None, ..cg }, &g, Some(base_place), None));
        assert!(!ib_geom_matches(&CachedIbGeom { swap: false, ..cg }, &g, Some(base_place), hdr));
        assert!(!ib_geom_matches(&CachedIbGeom { vertices: 41, ..cg }, &g, Some(base_place), hdr));
    }

    #[test]
    fn refit_pool_recycles_only_unheld_slots_past_resting_frames() {
        let r0 = Arc::new(0u64);
        let r1 = Arc::new(256u64);
        let mut slots = vec![(r0.clone(), None), (r1.clone(), None)];

        // Parked-car scenario: allocated at frame 100, still externally held at frame 200 -> not idle.
        assert!(take_idle_refit_slot(slots.as_mut_slice(), true, REFIT_POOL_COOLDOWN_FRAMES, 198, 200).is_none());
        assert_eq!(slots[0].1, None);

        // External holder drops at frame 200; first refit check at frame 201 stamps idle_since = Some(201).
        // Under default cooldown (RESTING_FRAMES=4), refuses until finished >= 205;
        // under WINMAC_METAL_RT_AS_OPT=1 (REFIT_POOL_COOLDOWN_FRAMES=2), refuses at 202 and recycles at 203.
        drop(r0);
        assert!(take_idle_refit_slot(slots.as_mut_slice(), true, RESTING_FRAMES, 199, 201).is_none());
        assert_eq!(slots[0].1, Some(201));
        assert!(take_idle_refit_slot(slots.as_mut_slice(), true, RESTING_FRAMES, 204, 205).is_none());
        assert!(take_idle_refit_slot(slots.as_mut_slice(), true, REFIT_POOL_COOLDOWN_FRAMES, 202, 203).is_none());
        assert_eq!(slots[0].1, Some(201));

        // Once finished >= 203 (opt cooldown=2), r0 is recycled and its idle_since resets to None while externally held.
        let picked = take_idle_refit_slot(slots.as_mut_slice(), true, REFIT_POOL_COOLDOWN_FRAMES, 203, 204)
            .expect("r0 rested since idle");
        assert_eq!(*picked, 0);
        assert_eq!(slots[0].1, None);
        drop(picked);

        // With rests_on=false (WINMAC_METAL_RT_POOL_REST=0), idle slots recycle without cooldown.
        let immediate = take_idle_refit_slot(slots.as_mut_slice(), false, RESTING_FRAMES, 203, 205)
            .expect("rest=0 immediate");
        assert_eq!(*immediate, 0);
        assert_eq!(slots[0].1, None);
        drop(immediate);
        drop(r1);
    }

    #[test]
    fn auto_compact_policy_targets_only_static_nontrivial_blases_and_paces_heavy_driving() {
        // Off by default -> never eligible.
        assert!(!is_auto_compact_candidate(false, false, false, 4, 0, true, 65536));
        // Top-level, refits, ALLOW_UPDATE (flags & 1 or usage & 1), title-compacted (flags & 2 && compact_on),
        // and tiny (< 4 KiB) structures are all excluded.
        assert!(!is_auto_compact_candidate(true, true, false, 4, 0, true, 65536));
        assert!(!is_auto_compact_candidate(true, false, true, 4, 0, true, 65536));
        assert!(!is_auto_compact_candidate(true, false, false, 1 | 4, 0, true, 65536));
        assert!(!is_auto_compact_candidate(true, false, false, 4, 1, true, 65536));
        assert!(!is_auto_compact_candidate(true, false, false, 2 | 4, 0, true, 65536));
        assert!(!is_auto_compact_candidate(true, false, false, 4, 0, true, 4095));
        // Rehydrated / static PREFER_FAST_TRACE BLASes >= 4 KiB ARE eligible (and flags & 2 when compact_on=false).
        assert!(is_auto_compact_candidate(true, false, false, 4, 16, true, 4096));
        assert!(is_auto_compact_candidate(true, false, false, 0, 0, true, 131072));
        assert!(is_auto_compact_candidate(true, false, false, 2 | 4, 0, false, 131072));

        // 120-frame idle maturity & profitability checks:
        // 1. Unsubmitted or within 120-frame idle window -> Err(()) (stay queued; filters drive-by churn).
        assert_eq!(evaluate_auto_compact(false, 100, 250, AUTO_COMPACT_IDLE_FRAMES, true, 32768, 131072), Err(()));
        assert_eq!(evaluate_auto_compact(true, 0, 250, AUTO_COMPACT_IDLE_FRAMES, true, 32768, 131072), Err(()));
        assert_eq!(evaluate_auto_compact(true, 100, 219, AUTO_COMPACT_IDLE_FRAMES, true, 32768, 131072), Err(()));
        // 2. Once finished_frame >= submitted_frame + 120, 16-byte aligned compacted size saving >= 25% and >= 1 KiB succeeds.
        assert_eq!(evaluate_auto_compact(true, 100, 220, AUTO_COMPACT_IDLE_FRAMES, true, 32760, 131072), Ok(Some(32768)));
        // 3. Exact 25% boundary passes (96 KiB <= 75% of 128 KiB), > 75% or < 1 KiB savings drops cleanly (Ok(None)).
        assert_eq!(evaluate_auto_compact(true, 100, 220, AUTO_COMPACT_IDLE_FRAMES, true, 98304, 131072), Ok(Some(98304)));
        assert_eq!(evaluate_auto_compact(true, 100, 220, AUTO_COMPACT_IDLE_FRAMES, true, 98305, 131072), Ok(None));
        assert_eq!(evaluate_auto_compact(true, 100, 220, AUTO_COMPACT_IDLE_FRAMES, true, 3200, 4096), Ok(None));
        // 4. Zero compacted size after maturity drops cleanly instead of stalling queue head.
        assert_eq!(evaluate_auto_compact(true, 100, 220, AUTO_COMPACT_IDLE_FRAMES, true, 0, 131072), Ok(None));
        assert_eq!(evaluate_auto_compact(true, 100, 100, AUTO_COMPACT_IDLE_FRAMES, false, 0, 131072), Err(()));

        // Driving throttle & per-frame new-BLAS build tally checks:
        // <= 4 new BLAS builds and <= 42 ms frame -> capped at <= 2 compactions/frame by default.
        assert_eq!(AUTO_COMPACT_DEFAULT_CAP, 2);
        assert_eq!(AUTO_COMPACT_IDLE_FRAMES, 120);
        assert_eq!(auto_compact_frame_budget(0, 0, 250 << 20, AUTO_COMPACT_DEFAULT_CAP), 2);
        assert_eq!(auto_compact_frame_budget(33_300_000, 4, 250 << 20, AUTO_COMPACT_DEFAULT_CAP), 2);
        assert_eq!(auto_compact_frame_budget(38_000_000, 4, 250 << 20, AUTO_COMPACT_DEFAULT_CAP), 2);
        // Any frame with > 4 new BLAS builds pauses Phase 1 unconditionally (even at high BVH bytes).
        assert_eq!(auto_compact_frame_budget(30_000_000, 5, 250 << 20, AUTO_COMPACT_DEFAULT_CAP), 0);
        assert_eq!(auto_compact_frame_budget(30_000_000, 25, 600 << 20, AUTO_COMPACT_DEFAULT_CAP), 0);
        // Heavy GPU frame (> 42 ms) with <= 4 new BLAS builds pauses at 0 (< 512 MiB), or 1 emergency (>= 512 MiB).
        assert_eq!(auto_compact_frame_budget(46_000_000, 2, 250 << 20, AUTO_COMPACT_DEFAULT_CAP), 0);
        assert_eq!(auto_compact_frame_budget(46_000_000, 2, 540 << 20, AUTO_COMPACT_DEFAULT_CAP), 1);

        // Lock-free per-frame packed tally rolls over cleanly across frame numbers.
        assert_eq!(note_new_blas_builds_on_frame(9_001, 2), 2);
        assert_eq!(note_new_blas_builds_on_frame(9_001, 3), 5);
        assert_eq!(new_blas_builds_on_frame(9_001), 5);
        assert_eq!(new_blas_builds_on_frame(9_002), 0);
        assert_eq!(note_new_blas_builds_on_frame(9_002, 1), 1);
    }

    #[test]
    fn tlas_top_batch_hoists_disjoint_copies_ahead_of_concurrent_build_tops() {
        let mut stream = Stream::default();
        let mut pending = Vec::new();
        for i in 0..3u64 {
            let dest = 0x1000 + i * 0x100;
            let object = 100 + i;
            let data = 200 + i;
            let side = 300 + i;
            let n = 1024 + i * 64;
            assert!(!pending.iter().any(|p: &PendingTop| p.conflicts_with(dest, object, data, Some(side))));
            stream.copy((data, CONTRIBUTIONS_AT as u64), (side, CONTRIBUTIONS_AT as u64), 4 * n);
            stream.copy((data, array_at(n as usize) as u64), (side, side_array_at(n as usize) as u64), 4 * n);
            pending.push(PendingTop {
                dest,
                object,
                usage: 0,
                scratch: 4096 + i * 256,
                data,
                records_off: records_at(n as usize) as u64,
                count_off: COUNT_AT as u64,
                most: n,
                side: Some(side),
                side_copy: None,
                view: None,
            });
        }
        let stats = flush_pending_tops_into(&mut stream, &mut pending);
        assert_eq!(stats, (1, 2, 0));
        assert!(pending.is_empty());
        // Expect 6 K_COPY (6 words each = 36 words) followed by 3 K_BUILD_TOP (9 words each = 27 words) = 63 words.
        let w = stream.sealed();
        assert_eq!(w.len(), 63);
        let copy_hdr = crate::metal::stream::Kind::Copy as u64 | (6u64 << 16);
        let top_hdr = crate::metal::stream::Kind::BuildTop as u64 | (9u64 << 16);
        for c in 0..6 {
            assert_eq!(w[c * 6], copy_hdr, "copy #{c}");
        }
        for t in 0..3 {
            let base = 36 + t * 9;
            assert_eq!(w[base], top_hdr, "top #{t}");
            assert_eq!(w[base + 1], 100 + t as u64, "top #{t} object preserved in arrival order");
            assert_eq!(w[base + 4], 200 + t as u64, "top #{t} data handle preserved");
        }
    }

    #[test]
    fn tlas_top_batch_detects_all_aliasing_and_view_conflicts() {
        let base = PendingTop {
            dest: 0x1000,
            object: 10,
            usage: 0,
            scratch: 1024,
            data: 20,
            records_off: 192,
            count_off: 64,
            most: 16,
            side: Some(30),
            side_copy: None,
            view: None,
        };
        // Disjoint handles & dest -> safe to batch.
        assert!(!base.conflicts_with(0x2000, 11, 21, Some(31)));
        assert!(!base.conflicts_with(0x2000, 11, 21, None));
        // Any collision on dest, object, data, or side forces a flush.
        assert!(base.conflicts_with(0x1000, 11, 21, Some(31)));
        assert!(base.conflicts_with(0x2000, 10, 21, Some(31)));
        assert!(base.conflicts_with(0x2000, 11, 20, Some(31)));
        assert!(base.conflicts_with(0x2000, 11, 21, Some(30)));
        // Two unordered TLASes (side=None) do NOT falsely conflict on side.
        let no_side = PendingTop { side: None, ..base };
        assert!(!no_side.conflicts_with(0x2000, 11, 21, None));
        // Diagnostic rt_view on a pending TLAS forces immediate flush.
        let with_view = PendingTop { view: Some([0.0; 6]), ..no_side };
        assert!(with_view.conflicts_with(0x2000, 11, 21, None));
    }

    #[test]
    fn tlas_top_batch_v6_emits_side_copies_after_concurrent_build_tops() {
        let mut stream = Stream::default();
        let mut pending = Vec::new();
        for i in 0..3u64 {
            let dest = 0x1000 + i * 0x100;
            let object = 100 + i;
            let data = 200 + i;
            let side = 300 + i;
            let n = 64 + i * 64;
            pending.push(PendingTop {
                dest,
                object,
                usage: 2,
                scratch: 4096 + i * 256,
                data,
                records_off: records_at(n as usize) as u64,
                count_off: COUNT_AT as u64,
                most: n,
                side: Some(side),
                side_copy: Some((side, n, n as usize)),
                view: None,
            });
        }
        let stats = flush_pending_tops_into(&mut stream, &mut pending);
        assert_eq!(stats, (1, 2, 0));
        assert!(pending.is_empty());
        // Expect 3 K_BUILD_TOP (27 words) FIRST, followed by 6 K_COPY (36 words) = 63 words.
        let w = stream.sealed();
        assert_eq!(w.len(), 63);
        let top_hdr = crate::metal::stream::Kind::BuildTop as u64 | (9u64 << 16);
        let copy_hdr = crate::metal::stream::Kind::Copy as u64 | (6u64 << 16);
        for t in 0..3 {
            assert_eq!(w[t * 9], top_hdr, "top #{t}");
            assert_eq!(w[t * 9 + 1], 100 + t as u64);
        }
        for c in 0..6 {
            assert_eq!(w[27 + c * 6], copy_hdr, "post-TLAS copy #{c}");
        }
    }

    #[test]
    fn tlas_size_cache_reuses_deterministic_usage_count_entries() {
        tlas_size_store(2, 9501, [1_048_576, 524_288, 0]);
        assert_eq!(tlas_size_lookup(2, 9501), Some([1_048_576, 524_288, 0]));
        assert_eq!(tlas_size_lookup(0, 9501), None);
        // Zero-sized entry is never stored.
        tlas_size_store(2, 99999, [0, 0, 0]);
        assert_eq!(tlas_size_lookup(2, 99999), None);
    }

    #[test]
    fn small_tlas_fingerprint_is_byte_exact_and_detects_every_instance_or_blas_mutation() {
        let blas_addr = 0x1_2000_0000u64;
        let mut blas_table: HashMap<u64, (u64, Handle, u64, u32, u32)> = HashMap::new();
        blas_table.insert(blas_addr, (0xAAAA_0001, 101, 1, 0, 256));

        let inst0: [u32; 16] = [
            1.0f32.to_bits(), 0, 0, 10.0f32.to_bits(),
            0, 1.0f32.to_bits(), 0, 20.0f32.to_bits(),
            0, 0, 1.0f32.to_bits(), 30.0f32.to_bits(),
            (0xFFu32 << 24) | 0x1234,
            (0x03u32 << 24) | 0x0042,
            blas_addr as u32,
            (blas_addr >> 32) as u32,
        ];
        let fp_base = compute_small_tlas_fingerprint_with(2, &[inst0], 0xDEAD, |a| blas_table.get(&a).copied());
        let fp_same = compute_small_tlas_fingerprint_with(2, &[inst0], 0xDEAD, |a| blas_table.get(&a).copied());
        assert_eq!(fp_base, fp_same, "identical inputs must match byte-for-byte");

        // 1. Usage change invalidates.
        assert_ne!(fp_base, compute_small_tlas_fingerprint_with(0, &[inst0], 0xDEAD, |a| blas_table.get(&a).copied()));
        // 2. Transform / contribution / mask / user / options changes invalidate.
        let mut inst_xform = inst0;
        inst_xform[3] = 10.001f32.to_bits();
        assert_ne!(fp_base, compute_small_tlas_fingerprint_with(2, &[inst_xform], 0xDEAD, |a| blas_table.get(&a).copied()));
        let mut inst_contrib = inst0;
        inst_contrib[13] = (0x03u32 << 24) | 0x0043;
        assert_ne!(fp_base, compute_small_tlas_fingerprint_with(2, &[inst_contrib], 0xDEAD, |a| blas_table.get(&a).copied()));
        let mut inst_mask = inst0;
        inst_mask[12] = (0xFEu32 << 24) | 0x1234;
        assert_ne!(fp_base, compute_small_tlas_fingerprint_with(2, &[inst_mask], 0xDEAD, |a| blas_table.get(&a).copied()));
        // 3. In-place BLAS refit/rebuild (incrementing `content_epoch` on the same `Object`) invalidates.
        blas_table.insert(blas_addr, (0xAAAA_0001, 101, 2, 1, 256));
        let fp_after_refit = compute_small_tlas_fingerprint_with(2, &[inst0], 0xDEAD, |a| blas_table.get(&a).copied());
        assert_ne!(fp_base, fp_after_refit, "in-place BLAS refit must invalidate small TLAS");
        // 4. Compacted / replaced BLAS (new `Object` id/handle) invalidates.
        blas_table.insert(blas_addr, (0xAAAA_0002, 102, 2, 1, 256));
        let fp_compact = compute_small_tlas_fingerprint_with(2, &[inst0], 0xDEAD, |a| blas_table.get(&a).copied());
        assert_ne!(fp_after_refit, fp_compact);
        // 5. Positions-pool copy offset change invalidates.
        blas_table.insert(blas_addr, (0xAAAA_0002, 102, 2, 1, 1024));
        assert_ne!(fp_compact, compute_small_tlas_fingerprint_with(2, &[inst0], 0xDEAD, |a| blas_table.get(&a).copied()));
        // 6. BLAS evicted (`ended`) invalidates (falls back to stand-in with mask 0).
        blas_table.remove(&blas_addr);
        let fp_unbuilt = compute_small_tlas_fingerprint_with(2, &[inst0], 0xDEAD, |a| blas_table.get(&a).copied());
        assert_ne!(fp_compact, fp_unbuilt);
        assert_eq!(fp_unbuilt.entries[0].bottom_id, 0xDEAD);
        assert_eq!(fp_unbuilt.entries[0].mask, 0);
        // 7. Null instance (bottom == 0) hashes stand-in with mask 0.
        let mut inst_null = inst0;
        inst_null[14] = 0;
        inst_null[15] = 0;
        let fp_null = compute_small_tlas_fingerprint_with(2, &[inst_null], 0xDEAD, |a| blas_table.get(&a).copied());
        assert_ne!(fp_unbuilt, fp_null);
        assert_eq!(fp_null.entries[0].bottom_id, 0xDEAD);
        assert_eq!(fp_null.entries[0].mask, 0);
    }

    /// `WINMAC_RT_TF_SKIP`: the matrices are looked at as soon as somebody asks how they are.
    #[test]
    fn transforms_are_skipped_only_when_nobody_asks() {
        for bits in 0..8 {
            let [asked, sanitizes, counts] = [1, 2, 4].map(|bit| bits & bit != 0);
            assert_eq!(skips_tf(asked, sanitizes, counts), bits == 1, "{bits}");
        }
    }

    #[test]
    fn rt_transform_3x4_validation_rejects_nonfinite_and_world_escaped_matrices() {
        let valid: [u32; 12] = [
            1.0f32.to_bits(), 0.0f32.to_bits(), 0.0f32.to_bits(), 24_500.0f32.to_bits(),
            0.0f32.to_bits(), 1.0f32.to_bits(), 0.0f32.to_bits(), (-99_999.5f32).to_bits(),
            0.0f32.to_bits(), 0.0f32.to_bits(), 100_000.0f32.to_bits(), (-100_000.0f32).to_bits(),
        ];
        assert_eq!(classify_rt_transform_3x4(&valid), (false, false));
        assert!(is_valid_rt_transform_3x4(&valid));
        assert_eq!(sanitize_geometry_transform_3x4(&valid), valid);
        let mut nf_tf = valid;
        nf_tf[2] = f32::NAN.to_bits();
        assert_eq!(classify_rt_transform_3x4(&nf_tf), (true, false));
        let mut huge_tf = valid;
        huge_tf[3] = (-6.85e37f32).to_bits();
        assert_eq!(classify_rt_transform_3x4(&huge_tf), (false, true));
        let mut both_tf = nf_tf;
        both_tf[7] = 1.66e34f32.to_bits();
        assert_eq!(classify_rt_transform_3x4(&both_tf), (true, true));

        // Decade-split matrix vs translation classification + t_zero + identity.
        let identity: [u32; 12] = [
            1.0f32.to_bits(), 0, 0, 0,
            0, 1.0f32.to_bits(), 0, 0,
            0, 0, 1.0f32.to_bits(), 0,
        ];
        let cid = classify_rt_transform_detailed(&identity);
        assert_eq!((cid.m_bucket, cid.t_bucket, cid.t_zero, cid.identity), (0, 0, true, true));

        let mut dec1 = identity;
        dec1[0] = 25_000.0f32.to_bits(); // m in [1e4, 1e5)
        dec1[3] = 250_000.0f32.to_bits(); // t in [1e5, 1e6)
        let c1 = classify_rt_transform_detailed(&dec1);
        assert_eq!((c1.m_bucket, c1.t_bucket, c1.t_zero, c1.identity, c1.gt_1e5), (1, 2, false, false, true));

        let mut dec2 = identity;
        dec2[5] = 2_500_000.0f32.to_bits(); // m >= 1e6
        dec2[11] = (-0.0f32).to_bits(); // t_zero stays true on -0.0
        let c2 = classify_rt_transform_detailed(&dec2);
        assert_eq!((c2.m_bucket, c2.t_bucket, c2.t_zero, c2.identity), (3, 0, true, false));

        let mut dec_nf = identity;
        dec_nf[7] = f32::INFINITY.to_bits(); // t nonfinite, m < 1e4
        let c_nf = classify_rt_transform_detailed(&dec_nf);
        assert_eq!((c_nf.m_bucket, c_nf.t_bucket, c_nf.t_zero, c_nf.nonfinite), (0, 4, false, true));

        for bad in [
            f32::NAN.to_bits(),
            f32::INFINITY.to_bits(),
            f32::NEG_INFINITY.to_bits(),
            100_000.5f32.to_bits(),
            (-100_001.0f32).to_bits(),
            (-1.66e34f32).to_bits(),
            (-6.85e37f32).to_bits(),
        ] {
            for slot in 0..12 {
                let mut corrupted = valid;
                corrupted[slot] = bad;
                assert!(!is_valid_rt_transform_3x4(&corrupted), "slot {slot} bits {bad:#x}");
                assert_eq!(sanitize_geometry_transform_3x4(&corrupted), [0u32; 12]);
            }
        }

        // Valid TLAS instance keeps transform, mask, and resolved BLAS resource ID.
        let mut inst = [0u32; 16];
        inst[..12].copy_from_slice(&valid);
        inst[12] = (0xFEu32 << 24) | 0x00AB_CDEF;
        inst[13] = (0x05u32 << 24) | 0x0000_0017;
        let (rec_ok, active_ok) = sanitize_tlas_instance_record(&inst, Some(0xBEEF_1111), 0xDEAD_0000);
        assert!(active_ok);
        assert_eq!(rec_ok.transform, valid);
        assert_eq!(rec_ok.bottom, 0xBEEF_1111);
        assert_eq!(rec_ok.mask, 0xFE);
        assert_eq!(rec_ok.options, 0x05);
        assert_eq!(rec_ok.user, 0x00AB_CDEF);

        // Corrupted TLAS transform zero-scales matrix, binds stand-in BLAS, and zeros mask.
        let mut bad_inst = inst;
        bad_inst[3] = (-6.85e37f32).to_bits();
        let (rec_bad, active_bad) = sanitize_tlas_instance_record(&bad_inst, Some(0xBEEF_1111), 0xDEAD_0000);
        assert!(!active_bad);
        assert_eq!(rec_bad.transform, [0u32; 12]);
        assert_eq!(rec_bad.bottom, 0xDEAD_0000);
        assert_eq!(rec_bad.mask, 0);
        assert_eq!(rec_bad.user, 0x00AB_CDEF);

        // Unbuilt / null instance also zero-scales transform on stand-in BLAS so garbage coordinates cannot stretch TLAS AABB.
        let (rec_null, active_null) = sanitize_tlas_instance_record(&inst, None, 0xDEAD_0000);
        assert!(!active_null);
        assert_eq!(rec_null.transform, [0u32; 12]);
        assert_eq!(rec_null.bottom, 0xDEAD_0000);
        assert_eq!(rec_null.mask, 0);
    }

    #[test]
    fn rt_float3_and_plain_index_sanitization_respect_switches_and_size_transient_pool() {
        use crate::rt::Described;
        let g16 = Geometry {
            described: Described {
                flags: 1,
                index_format: 57,
                vertex_format: 6,
                transform: 0,
                indices: 33, // 11 triangles -> 6 pairs -> 72 B -> 256 B aligned
                vertices: 20, // 240 B -> 256 B aligned
                ib: 0x1002,
                vb: 0x2000,
                stride: 32,
                swap: false,
            },
            vertex_len: 19 * 32 + 12,
            index_len: 66,
            transform: None,
        };
        let g32 = Geometry {
            described: Described {
                flags: 0,
                index_format: 42,
                vertex_format: 6,
                transform: 0,
                indices: 90, // 30 triangles -> 360 B -> 512 B aligned
                vertices: 50, // 600 B -> 768 B aligned
                ib: 0x3000,
                vb: 0x4000,
                stride: 16,
                swap: false,
            },
            vertex_len: 49 * 16 + 12,
            index_len: 360,
            transform: None,
        };

        // Default OFF (`0`): 0 transient decode bytes and original interleaved vertex stride preserved.
        TEST_SANITIZE_FLOAT3.with(|c| c.set(Some(false)));
        TEST_CLAMP_PLAIN.with(|c| c.set(Some(false)));
        assert_eq!(decoded_bytes_with(&g16, false), 0);
        assert_eq!(decoded_bytes_with(&g32, false), 0);
        assert_eq!(expected_layout(&g16), Some([11, 1, FLOAT3, 32, 1, 0]));

        // Opt-in ON (`=1`): transient `Decoded` pool sizing & packed stride-12 layout match `K_RT_DECODE` `kind=2,3,4`.
        TEST_SANITIZE_FLOAT3.with(|c| c.set(Some(true)));
        TEST_CLAMP_PLAIN.with(|c| c.set(Some(true)));
        assert_eq!(decoded_bytes_with(&g16, false), 256 + 256);
        assert_eq!(decoded_bytes_with(&g32, false), 512 + 768);
        assert_eq!(expected_layout(&g16), Some([11, 1, FLOAT3, 12, 1, 0]));
        assert_eq!(expected_layout(&g32), Some([30, 2, FLOAT3, 12, 0, 0]));

        TEST_SANITIZE_FLOAT3.with(|c| c.set(None));
        TEST_CLAMP_PLAIN.with(|c| c.set(None));
    }

    #[test]
    fn rt_diag_ring_fifo_overflow_not_done_and_tlas_scope() {
        // Default switch is OFF.
        assert!(!rt_diag_on());

        // 1. f32_to_ordered / ordered_to_f32 roundtrip and strict monotonicity.
        let vals = [-1e5f32, -100.0, -1.0, -0.0, 0.0, 1.0, 100.0, 1e5];
        let mut prev_o = 0u32;
        for &v in &vals {
            let o = f32_to_ordered(v);
            assert!(o > 0 && o < u32::MAX, "ordered value {o:#x} must not collide with sentinels");
            assert!(o >= prev_o, "monotonic ordering broken at {v}: {o:#x} < {prev_o:#x}");
            prev_o = o;
            let back = ordered_to_f32(o);
            assert_eq!(back.to_bits(), v.to_bits(), "bit-exact roundtrip for {v}");
        }

        // 2. Non-overwrite FIFO 8192-slot ring + overflow counter.
        let mut st = DiagRingState::new();
        for i in 0..RT_DIAG_RING_SLOTS {
            let slot = st.alloc_slot(DiagSlotMeta {
                occupied: true,
                submitted_frame: 10,
                diag_key: (0x1000_0000 + i as u64, 1),
                pos_va: 0x2000_0000 + i as u64,
                vb_stride: 12,
                geom_idx: 0,
                origin: 0,
                phase: DiagPhase::Altitude as u8,
                raw_vfmt: 6,
                vertices: 100,
                triangles: 50,
                dual_va: false,
            });
            assert_eq!(slot, Some(i));
        }
        assert_eq!(st.in_use, RT_DIAG_RING_SLOTS);
        // 8193rd allocation on unretired frame 10 must return None and increment overflows.
        assert_eq!(
            st.alloc_slot(DiagSlotMeta {
                occupied: true,
                submitted_frame: 10,
                diag_key: (0x9999, 1),
                ..Default::default()
            }),
            None
        );
        assert_eq!(st.overflows, 1);
        assert_eq!(st.overflows_total, 1);
        // Draining before frame 10 + RESTING_FRAMES (14) drains 0 slots.
        assert_eq!(st.drain_with_reader(13, |_| [0u32; RT_DIAG_SLOT_WORDS]), 0);
        assert_eq!(st.in_use, RT_DIAG_RING_SLOTS);

        // 3. Clean slot, dirty slot (nf=1, v_ge_1e6=2, max_abs=2.5e7, extent=10 -> ratio=2.5e6,
        //    plus out-of-order raw forensics candidates verifying minimum vtx selection),
        //    and not_done slot (done=0 must NOT count as clean/audited).
        let mut st2 = DiagRingState::new();
        let k1 = (0xA001, 1);
        let k2_g1 = (0xA002, 1);
        let k2_g2 = (0xA002, 2); // Address reuse with new generation!
        let k3 = (0xA003, 1);
        let s_clean = st2.alloc_slot(DiagSlotMeta {
            occupied: true,
            submitted_frame: 20,
            diag_key: k1,
            pos_va: 0x3000_0000,
            vb_stride: 12,
            geom_idx: 0,
            origin: 0,
            phase: DiagPhase::Altitude as u8,
            raw_vfmt: 6,
            vertices: 64,
            triangles: 32,
            dual_va: false,
        }).unwrap();
        let s_dirty = st2.alloc_slot(DiagSlotMeta {
            occupied: true,
            submitted_frame: 20,
            diag_key: k2_g1,
            pos_va: 0x3000_4000,
            vb_stride: 12,
            geom_idx: 0,
            origin: 1,
            phase: DiagPhase::Altitude as u8,
            raw_vfmt: 6,
            vertices: 128,
            triangles: 64,
            dual_va: false,
        }).unwrap();
        let s_reused_clean = st2.alloc_slot(DiagSlotMeta {
            occupied: true,
            submitted_frame: 20,
            diag_key: k2_g2,
            pos_va: 0x3000_8000,
            vb_stride: 12,
            geom_idx: 0,
            origin: 0,
            phase: DiagPhase::Ground as u8,
            raw_vfmt: 6,
            vertices: 64,
            triangles: 32,
            dual_va: false,
        }).unwrap();
        let s_skip = st2.alloc_slot(DiagSlotMeta {
            occupied: true,
            submitted_frame: 20,
            diag_key: k3,
            pos_va: 0x3000_C000,
            vb_stride: 8,
            geom_idx: 0,
            origin: 2,
            phase: DiagPhase::Ground as u8,
            raw_vfmt: 16,
            vertices: 32,
            triangles: 16,
            dual_va: false,
        }).unwrap();
        let mut dirty_slot = [0u32; RT_DIAG_SLOT_WORDS];
        dirty_slot[0] = 1;
        dirty_slot[3] = 2;
        dirty_slot[7] = 3;
        dirty_slot[8] = 2.5e7f32.to_bits();
        dirty_slot[9] = f32_to_ordered(0.0);
        dirty_slot[10] = f32_to_ordered(10.0);
        dirty_slot[11] = f32_to_ordered(0.0);
        dirty_slot[12] = f32_to_ordered(5.0);
        dirty_slot[13] = f32_to_ordered(0.0);
        dirty_slot[14] = f32_to_ordered(2.0);
        dirty_slot[15] = (1 << 9) | (1 << 13) | (1 << 16);
        dirty_slot[16] = 17; // first_bad_vtx
        dirty_slot[17] = 91; // last_bad_vtx
        // Out-of-order candidate arrival: cand 0 = vtx 64, cand 1 = vtx 17 (0x7BC00000 pattern!)
        dirty_slot[18..22].copy_from_slice(&[64, 0x7FC0_0001, 0x0000_0000, 0x3F80_0000]);
        dirty_slot[22..26].copy_from_slice(&[17, 0x7BC0_0000, 0x7BC0_0001, 0x0000_0000]);
        dirty_slot[30] = 2;
        assert_eq!(
            extract_bad_vtx_forensics(&dirty_slot),
            (Some(17), Some(91), Some(17), [0x7BC0_0000, 0x7BC0_0001, 0x0000_0000])
        );
        // Verify >3 candidate race where first_vtx (5) did not win one of the 3 raw candidate slots:
        // raw_vtx MUST report 17 (exact owner of raw[0..3]), NOT 5!
        let mut raced_slot = dirty_slot;
        raced_slot[16] = 5;
        raced_slot[26..30].copy_from_slice(&[42, 0x1111_1111, 0x2222_2222, 0x3333_3333]);
        raced_slot[30] = 7; // >3 candidates raced (3 slots populated: vtx 64, 17, 42)
        assert_eq!(
            extract_bad_vtx_forensics(&raced_slot),
            (Some(5), Some(91), Some(17), [0x7BC0_0000, 0x7BC0_0001, 0x0000_0000])
        );
        // Verify vtx=0 corner case works cleanly too:
        let mut vtx0_slot = [0u32; RT_DIAG_SLOT_WORDS];
        vtx0_slot[16] = 0;
        vtx0_slot[17] = 0;
        vtx0_slot[18..22].copy_from_slice(&[0, 0x7BC0_1234, 0xDEAD_BEEF, 0x1122_3344]);
        vtx0_slot[30] = 1;
        assert_eq!(
            extract_bad_vtx_forensics(&vtx0_slot),
            (Some(0), Some(0), Some(0), [0x7BC0_1234, 0xDEAD_BEEF, 0x1122_3344])
        );
        // Verify zero candidates reports raw_vtx = None:
        let mut nocand_slot = vtx0_slot;
        nocand_slot[30] = 0;
        assert_eq!(extract_bad_vtx_forensics(&nocand_slot), (Some(0), Some(0), None, [0, 0, 0]));

        let mut clean_slot = [0u32; RT_DIAG_SLOT_WORDS];
        clean_slot[8] = 12.0f32.to_bits();
        clean_slot[9] = f32_to_ordered(-5.0);
        clean_slot[10] = f32_to_ordered(5.0);
        clean_slot[11] = f32_to_ordered(-2.0);
        clean_slot[12] = f32_to_ordered(2.0);
        clean_slot[13] = f32_to_ordered(-1.0);
        clean_slot[14] = f32_to_ordered(1.0);
        clean_slot[15] = (1 << 9) | (1 << 16);
        clean_slot[16] = u32::MAX;

        let drained = st2.drain_with_reader(20 + RESTING_FRAMES, |idx| {
            if idx == s_clean || idx == s_reused_clean {
                clean_slot
            } else if idx == s_dirty {
                dirty_slot
            } else {
                assert_eq!(idx, s_skip);
                [0u32; RT_DIAG_SLOT_WORDS] // done bit 9 NOT set!
            }
        });
        assert_eq!(drained, 4);
        assert_eq!(st2.totals[1][0].geoms, 1);
        assert_eq!(st2.totals[1][0].dirty_geoms, 0);
        assert_eq!(st2.totals[1][1].geoms, 1);
        assert_eq!(st2.totals[1][1].dirty_geoms, 1);
        assert_eq!(st2.totals[1][1].nonfinite_verts, 1);
        assert_eq!(st2.totals[1][1].verts_ge_1e6, 2);
        assert_eq!(st2.totals[2][0].geoms, 1, "reused address gen=2 counted cleanly in ground");
        assert_eq!(st2.totals[2][0].dirty_geoms, 0);
        assert_eq!(st2.totals[2][2].geoms, 0, "not_done slot must NOT count as audited");
        assert_eq!(st2.totals[2][2].not_done, 1);
        let dirty_rec = st2.blas_diag.get(&k2_g1).expect("dirty record gen=1");
        assert!((dirty_rec.max_abs - 2.5e7).abs() < 1.0);
        assert!((dirty_rec.max_ratio - 2.5e6).abs() < 10.0);
        let clean_reused = st2.blas_diag.get(&k2_g2).expect("reused clean record gen=2");
        assert_eq!(clean_reused.nonfinite_verts, 0, "gen=2 at reused addr must NOT collide with gen=1");
        assert_eq!(st2.ratio_decades[0], 2, "two clean ratios 1.2 -> <10 bin");
        assert_eq!(st2.ratio_decades[4], 1, "dirty ratio 2.5e6 -> >=1e4 bin");

        // 4. Phase transitions PreWorld -> Altitude -> Ground, PERMANENT Altitude freeze after first
        //    Altitude -> Ground (even on a primary TLAS dip with named=5000, low_z=-200!),
        //    and (addr, gen) alt_only / both / gnd_only scope accounting including address reuse.
        CURRENT_DIAG_PHASE.store(DiagPhase::PreWorld as u8, Ordering::Release);
        let t1 = st2.update_phase(0x1_0000u64, 2700, -166.0, 58.0, 0);
        assert_eq!(t1, Some((DiagPhase::PreWorld, DiagPhase::Altitude)));
        assert!(!st2.altitude_frozen);
        let alt_set: HashSet<(u64, u64), BuildFxAddrHasher> = [k1, k2_g1].into_iter().collect();
        st2.note_tlas_refs(0x1_0000, 2700, &alt_set);
        // Simulate k2_g1 ended when cutting to ground — must remain in alt_only even after addr 0xA002 is reused by k2_g2!
        st2.blas_diag.get_mut(&k2_g1).unwrap().ended = true;

        let t2 = st2.update_phase(0x1_0000, 4700, -8.0, 220.0, 2700);
        assert_eq!(t2, Some((DiagPhase::Altitude, DiagPhase::Ground)));
        assert!(st2.altitude_frozen, "first Altitude -> Ground must permanently freeze Altitude");
        // Secondary TLAS at ground with low.z = -291, named = 1770 must NOT flip back to Altitude!
        let t_sec = st2.update_phase(0x2_0000, 1770, -291.0, 40.0, 4700);
        assert_eq!(t_sec, None);
        // Even a PRIMARY TLAS transient mid-drive dip (named = 5000, low_z = -200) must NOT flip back to Altitude!
        let t_dip = st2.update_phase(0x1_0000, 5000, -200.0, 220.0, 4700);
        assert_eq!(t_dip, None);
        assert_eq!(CURRENT_DIAG_PHASE.load(Ordering::Acquire), DiagPhase::Ground as u8);
        let gnd_set: HashSet<(u64, u64), BuildFxAddrHasher> = [k1, k2_g2, k3].into_iter().collect();
        st2.note_tlas_refs(0x1_0000, 4700, &gnd_set);

        let (alt_only, both, gnd_only, unaudited_alt) = st2.tlas_scope_summary();
        assert_eq!(alt_only.blas, 1, "ended k2_g1 remains in alt_only, separate from reused k2_g2");
        assert_eq!(alt_only.audited, 1);
        assert_eq!(alt_only.nf_blas, 1);
        assert_eq!(alt_only.gt1e6_blas, 1);
        assert_eq!(alt_only.gt1e7_blas, 1);
        assert_eq!(both.blas, 1, "k1 is in both Altitude and Ground");
        assert_eq!(both.audited, 1);
        assert_eq!(both.nf_blas, 0);
        assert_eq!(gnd_only.blas, 2, "k2_g2 (clean reused addr) + k3 (not_done) are in gnd_only");
        assert_eq!(gnd_only.audited, 1, "k2_g2 audited, k3 not_done");
        assert_eq!(gnd_only.nf_blas, 0, "k2_g2 must NOT inherit k2_g1's dirty counts");
        assert_eq!(unaudited_alt, 0);
        CURRENT_DIAG_PHASE.store(DiagPhase::PreWorld as u8, Ordering::Release);
    }

    #[test]
    fn rt_diag_split_bad_caps_suppressed_and_slow_cb_bypass() {
        let mut st = DiagRingState::new();
        let mut dirty = [0u32; RT_DIAG_SLOT_WORDS];
        dirty[0] = 1; // 1 nonfinite vertex -> is_dirty = true
        dirty[8] = 1.0e8f32.to_bits();
        dirty[15] = 1 << 9; // done bit
        dirty[16] = 3;
        dirty[17] = 9;
        dirty[18..22].copy_from_slice(&[7, 0x7BC0_0000, 0x0000_0000, 0x0000_0000]);
        dirty[30] = 5;

        // 1. Altitude gets 50 distinct dirty geometries: 40 logged, 10 suppressed.
        for i in 0..50u64 {
            assert!(st.alloc_slot(DiagSlotMeta {
                occupied: true,
                submitted_frame: 100,
                diag_key: (0x1000 + i, 1),
                geom_idx: 0,
                origin: 0,
                phase: DiagPhase::Altitude as u8,
                raw_vfmt: 6,
                vertices: 32,
                triangles: 16,
                ..Default::default()
            }).is_some());
        }
        assert_eq!(st.drain_with_reader(100 + RESTING_FRAMES, |_| dirty), 50);
        assert_eq!(st.bad_logged_by_phase[1], RT_DIAG_MAX_BAD_LOGS_ALTITUDE);
        assert_eq!(st.bad_suppressed_by_phase[1], 10);
        assert_eq!(st.bad_log_seq, 40);

        // 2. Ground STILL gets its full independent 200-line quota (205 submitted -> 200 logged, 5 suppressed).
        for i in 0..205u64 {
            assert!(st.alloc_slot(DiagSlotMeta {
                occupied: true,
                submitted_frame: 200,
                diag_key: (0x2000 + i, 1),
                geom_idx: 0,
                origin: 2,
                phase: DiagPhase::Ground as u8,
                raw_vfmt: 6,
                vertices: 32,
                triangles: 16,
                ..Default::default()
            }).is_some());
        }
        assert_eq!(st.drain_with_reader(200 + RESTING_FRAMES, |_| dirty), 205);
        assert_eq!(st.bad_logged_by_phase[2], RT_DIAG_MAX_BAD_LOGS_GROUND);
        assert_eq!(st.bad_suppressed_by_phase[2], 5);
        assert_eq!(st.bad_log_seq, 240);

        // 3. Slow CB at frame 302 bypasses the exhausted Ground cap for submitted_frame=300,
        //    while frame 350 (outside window) stays capped and increments bad_suppressed.
        st.note_slow_cb_frame(302);
        assert!(st.alloc_slot(DiagSlotMeta {
            occupied: true,
            submitted_frame: 300,
            diag_key: (0x3000, 1),
            geom_idx: 0,
            origin: 2,
            phase: DiagPhase::Ground as u8,
            raw_vfmt: 6,
            vertices: 32,
            triangles: 16,
            ..Default::default()
        }).is_some());
        assert!(st.alloc_slot(DiagSlotMeta {
            occupied: true,
            submitted_frame: 350,
            diag_key: (0x3001, 1),
            geom_idx: 0,
            origin: 2,
            phase: DiagPhase::Ground as u8,
            raw_vfmt: 6,
            vertices: 32,
            triangles: 16,
            ..Default::default()
        }).is_some());
        assert_eq!(st.drain_with_reader(350 + RESTING_FRAMES, |_| dirty), 2);
        assert_eq!(st.bad_bypassed_slow_cb, 1, "slow-CB frame must bypass exhausted cap");
        assert_eq!(st.bad_log_seq, 241, "only the slow-CB geometry emitted");
        assert_eq!(st.bad_suppressed_by_phase[2], 6, "non-slow frame 350 remains suppressed");
    }

    #[test]
    fn parse_rt_refit_slots_defaults_and_clamps_minimum() {
        assert_eq!(parse_rt_refit_slots(None), MAX_REFIT_POOL_SLOTS_OPT);
        assert_eq!(parse_rt_refit_slots(Some("")), MAX_REFIT_POOL_SLOTS_OPT);
        assert_eq!(parse_rt_refit_slots(Some("invalid")), MAX_REFIT_POOL_SLOTS_OPT);
        assert_eq!(parse_rt_refit_slots(Some("0")), 4);
        assert_eq!(parse_rt_refit_slots(Some("2")), 4);
        assert_eq!(parse_rt_refit_slots(Some("4")), 4);
        assert_eq!(parse_rt_refit_slots(Some("6")), 6);
        assert_eq!(parse_rt_refit_slots(Some(" 12 ")), 12);
    }

    #[test]
    fn tlas_unchanged_diag_enforces_seven_disjoint_classes_buckets_and_hash_sensitivity() {
        let make_rec = |bottom: u64, user: u32, options: u32, mask: u32| Record {
            transform: [1.0f32.to_bits(), 0, 0, 0, 0, 1.0f32.to_bits(), 0, 0, 0, 0, 1.0f32.to_bits(), 0],
            options,
            mask,
            table: 0,
            user,
            bottom,
        };
        let hash_one = |rec: &Record, d13_28: u32, epoch: u64, copy: u32| -> [u8; 32] {
            let mut h = blake3::Hasher::new();
            tlas_diag_hash_instance(&mut h, rec, d13_28, epoch, copy);
            *h.finalize().as_bytes()
        };

        // Sensitivity checks:
        let r0 = make_rec(0x1111, 7, 1, 0xFF);
        let h_base = hash_one(&r0, 0x0100_0005, 10, 64);
        assert_ne!(h_base, hash_one(&r0, 0x0200_0005, 10, 64), "d[13] upper 4 flag bits (0x0FFF_FFFF) must change hash");
        assert_ne!(h_base, hash_one(&r0, 0x0100_0005, 11, 64), "bottom content_epoch must change hash");
        assert_ne!(h_base, hash_one(&r0, 0x0100_0005, 10, 128), "positions copy offset must change hash");
        // Empty/stand-in instance: user/options/contrib remain relevant
        let r_empty_a = make_rec(0x9999, 1, 0, 0);
        let r_empty_b = make_rec(0x9999, 2, 0, 0);
        assert_ne!(hash_one(&r_empty_a, 0, 0, NONE), hash_one(&r_empty_b, 0, 0, NONE));

        // 7 disjoint classes + buckets + min_n initialized to u64::MAX (rule 3 & 4):
        let mut st = TlasUnchangedDiag::new();
        assert_eq!(st.buckets[0].min_n, u64::MAX);
        assert_eq!(st.buckets[0].display_min(), 0);

        let dest = 0xecd960000u64;
        assert_eq!(st.note_recorded(dest, 1, 4, 1772, h_base, 100, 40), TlasDiffClass::First);
        assert_eq!(st.note_recorded(dest, 1, 4, 1772, h_base, 100, 40), TlasDiffClass::Unchanged);
        let h_diff = hash_one(&r0, 0x0100_0006, 10, 64);
        assert_eq!(st.note_recorded(dest, 1, 4, 1772, h_diff, 100, 40), TlasDiffClass::HashDiff);
        assert_eq!(st.note_recorded(dest, 1, 4, 1773, h_diff, 100, 40), TlasDiffClass::CountDiff);
        assert_eq!(st.note_recorded(dest, 2, 4, 1773, h_diff, 100, 40), TlasDiffClass::NewGen);
        // Usage change takes priority over NewGen even if gen also changed!
        assert_eq!(st.note_recorded(dest, 3, 5, 1773, h_diff, 100, 40), TlasDiffClass::UsageDiff);
        // Eviction + failed attempt -> next recorded is Gap, no double count!
        st.note_evicted(dest);
        st.note_failed(1773);
        st.note_pre_skipped(4);
        assert_eq!(st.note_recorded(dest, 4, 5, 1773, h_diff, 100, 40), TlasDiffClass::Gap);

        // Verify disjoint sums across all buckets:
        let b2 = &st.buckets[2]; // 257..=2500
        assert_eq!(b2.attempts, b2.pre_skipped + b2.failed + b2.recorded);
        assert_eq!(b2.recorded, b2.classes.iter().sum::<u64>());
        assert_eq!(b2.classes, [1, 1, 1, 1, 1, 1, 1], "all 7 classes hit exactly once");
        assert_eq!(b2.failed, 1);
        assert_eq!(b2.min_n, 1772);
        assert_eq!(b2.max_n, 1773);

        let b0 = &st.buckets[0]; // <=16
        assert_eq!(b0.attempts, 1);
        assert_eq!(b0.pre_skipped, 1);
        assert_eq!(b0.recorded, 0);
        assert_eq!(b0.min_n, 4);
    }
}
