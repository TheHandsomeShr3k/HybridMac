//! mac: the title's command lists recorded for Metal (`WINMAC_GPU=metal`).
//!
//! A list gets its own method table here ([`table`]): the same slots as
//! [`super::list_table`], the commands recorded into plain command streams
//! (`crate::metal::Stream`) instead of a host D3D12 list. A list is cut
//! into segments where it waits for a memory value after commands, as on
//! the D3D12 path; the queues run segments in order once their waits hold
//! (`crate::queue`, `crate::hold`).
//!
//! What each draw or dispatch binds is worked out when it is recorded, from
//! the pipeline's layout (`crate::pipeline::layout`): each stage's root
//! arguments (user data by the D3D12 path's rules, root views as GPU
//! addresses of title memory) and the view and sampler heaps' Metal twins
//! (`crate::descriptor::metal`), whose view heap twin holds the page table
//! and view addresses of shaders reading title memory at addresses they
//! compute (`crate::metal::pages`). Render passes follow the render targets.
//!
//! Not recorded yet, and counted ([`dropped`]): indirect calls of other
//! signatures, texture copies of depth, resolves, unordered-access clears,
//! draws in topologies Metal has not, and what needs a page table where a
//! view heap's twin has none (root views read through the heap, title
//! memory).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D12::D3D12_VIEWPORT;

use super::{List, list_table};
use crate::descriptor::RtvRecord;
use crate::draw::{IndexView, VertexView};
use crate::hold::ValueWait;
use crate::metal::answers::{self, Freed};
use crate::metal::stream::{Attachment, RenderStage};
use crate::metal::texture::{MetalTexture, PoolHeapSpan};
use crate::metal::given::{self, Use};
use crate::metal::one_address;
use crate::metal::{Handle, Stream, format};
use crate::object::This;
use crate::queue::Written;
use winmac_shader::emit::root::{ParamKind, Visibility};
use winmac_shader::native::RootType;

#[path = "bind.rs"]
pub(crate) mod bind;
#[path = "lean.rs"]
pub(crate) mod lean;
#[path = "movie_place.rs"]
mod movie_place;

/// Expanded vertex buffer for a rectangle-list draw with an input layout:
/// filled at submission time via `crate::primitive::expand_rects` so updates
/// written by the title between recording and submission are seen.
pub(crate) struct RectExpand {
    src_va: u64,
    dst_ptr: *mut u8,
    rects: usize,
    stride: usize,
    elements: Vec<(u32, u32)>,
    handle: Handle,
}

// SAFETY: `dst_ptr` points into the Metal shared buffer `handle`, owned here.
unsafe impl Send for RectExpand {}
unsafe impl Sync for RectExpand {}

impl Drop for RectExpand {
    fn drop(&mut self) {
        if self.handle != 0
            && let Some(m) = crate::metal::metal()
        {
            m.release(self.handle);
        }
    }
}

/// A temporary Metal buffer kept alive until its owning segment finishes on the GPU.
struct TempBuffer(Handle);

impl Drop for TempBuffer {
    fn drop(&mut self) {
        if self.0 != 0
            && let Some(m) = crate::metal::metal()
        {
            m.release(self.0);
        }
    }
}

/// CPU-to-GPU staging copy for a `CopyTextureRegion` whose source title buffer
/// lives outside wrapped memory: filled from title memory at submission time.
pub(crate) struct BufferUpload {
    src_va: u64,
    dst_ptr: *mut u8,
    len: usize,
    handle: Handle,
}

// SAFETY: `dst_ptr` points into the Metal shared buffer `handle`, owned here.
unsafe impl Send for BufferUpload {}
unsafe impl Sync for BufferUpload {}

impl Drop for BufferUpload {
    fn drop(&mut self) {
        if self.handle != 0
            && let Some(m) = crate::metal::metal()
        {
            m.release(self.handle);
        }
    }
}

/// GPU-to-CPU staging copy for a `CopyTextureRegion` whose destination title
/// buffer lives outside wrapped memory: copied into title memory on completion.
pub(crate) struct BufferDownload {
    dst_va: u64,
    src_ptr: *const u8,
    len: usize,
    handle: Handle,
}

// SAFETY: `src_ptr` points into the Metal shared buffer `handle`, owned here.
unsafe impl Send for BufferDownload {}
unsafe impl Sync for BufferDownload {}

impl Drop for BufferDownload {
    fn drop(&mut self) {
        if self.handle != 0
            && let Some(m) = crate::metal::metal()
        {
            m.release(self.handle);
        }
    }
}

/// A depth texture's use in a segment: which side its first use needs,
/// an optional second side needed before any write in the segment, and
/// which side the segment left newer (`None`: unchanged).
pub(crate) struct TwinUse {
    pub(crate) depth: Arc<MetalTexture>,
    pub(crate) first: u8,
    pub(crate) late: Option<u8>,
    pub(crate) last: Option<u8>,
}

/// Submission-order depth-twin transition (matches `crate::twin::submitted`):
/// returns `(Some(to_depth), after_newer)` when a prelude sync is needed.
pub(crate) fn twin_submitted(first: u8, late: Option<u8>, last: Option<u8>, newer: u8) -> (Option<bool>, u8) {
    use crate::metal::texture::{BOTH, DEPTH, TWIN};
    let copy = if newer == DEPTH && (first == TWIN || late == Some(TWIN)) {
        Some(false)
    } else if newer == TWIN && (first == DEPTH || late == Some(DEPTH)) {
        Some(true)
    } else {
        None
    };
    let start = if copy.is_some() { BOTH } else { newer };
    (copy, last.unwrap_or(start))
}

/// What a list has recorded and keeps until the queue has run it.
#[derive(Default)]
pub(crate) struct Segment {
    pub(crate) stream: Stream,
    /// The waits at its start.
    pub(crate) waits: Vec<ValueWait>,
    /// Bottom-of-pipe writes and query values, stored once the GPU has run it.
    pub(crate) after: Vec<(u64, Written, usize)>,
    /// Depth/stencil textures used in this segment, synced at submission in order.
    pub(crate) twin_uses: Vec<TwinUse>,
    /// What its commands name, kept alive until then.
    keep: Vec<Arc<MetalTexture>>,
    /// Staging memory of the uploads it records (copy sources brought up
    /// to date), kept until then.
    staging: Vec<crate::metal::texture::Staging>,
    /// Rectangle-list vertex expansions to run before submission.
    rect_expands: Vec<RectExpand>,
    /// Unwrapped buffer-to-texture staging uploads populated before submission.
    buffer_uploads: Vec<BufferUpload>,
    /// mac (`crate::vignette`): the colours of its copies of constants, put in before submission.
    vignettes: Vec<crate::vignette::Colour>,
    /// Unwrapped texture-to-buffer staging downloads copied back on completion.
    buffer_downloads: Vec<BufferDownload>,
    /// `WINMAC_TEXTURE_BACK` GPU->CPU texture copy-backs tiled into title memory on completion.
    pub(crate) texbacks: Vec<Arc<crate::texback::MetalBack>>,
    /// Title memory ranges written directly on the GPU (`copy_memory`, `t2b`),
    /// notified to `crate::watch` once the segment finishes.
    gpu_writes: Vec<(usize, usize)>,
    /// `WINMAC_M4_ERHOLUNG`: its copies of four or eight bytes in title memory.
    pub(crate) small_copies: Vec<crate::metal::recovery::Small>,
    /// Temporary GPU buffers (e.g. uncompressed <-> BC texture copies).
    temp_buffers: Vec<TempBuffer>,
    /// List upload allocations (0x4a0) kept alive until this segment finishes on the GPU.
    uploads: Vec<Arc<super::Upload>>,
    /// `WINMAC_METAL_RT`: the Metal structures and layer buffers its build and view commands
    /// name, kept alive until it finishes on the GPU.
    structures: Vec<crate::metal::rt::Kept>,
    /// The wraps and spans its commands name, kept alive while it lives.
    pub(crate) pins: crate::metal::memory::Pins,
    /// `memory::move_epoch()` captured before the first command in this segment
    /// was recorded (0: no commands yet). When unchanged at submission and
    /// `!pins.had_miss`, no title address in `stream` could have moved.
    pub(crate) move_epoch: u64,
    /// mac: `memory::added_epoch()` captured with it (`metal::again`).
    pub(crate) added_epoch: u64,
    /// `WINMAC_WIRE_OVERLAY`: the wire draws it recorded, drawn again after the next upscale in submission
    /// order (`metal::queue`).
    pub(crate) wire_captures: Vec<Arc<crate::metal::wire_overlay::Capture>>,
    /// `WINMAC_WIRE_OVERLAY`: it ends with an upscale; the wires kept so far are drawn over its output.
    pub(crate) wire_replay: Option<crate::metal::wire_overlay::Target>,
}

impl Segment {
    /// No commands: what the lists before it in a call answered (`metal::answers`) may be read from here on.
    pub(crate) fn end_of_call() -> Arc<Self> {
        let mut s = Self::default();
        s.stream.note_free(Freed::All);
        Arc::new(s)
    }

    /// Expands any recorded rectangle-list input-layout vertex buffers and fills
    /// any unwrapped buffer-to-texture staging uploads (and the colours of
    /// [`crate::vignette`]) from live title memory before submission.
    pub(crate) fn expand_rects(&self) {
        // `WINMAC_METAL_RT`: the segment's structure builds are on their way to the GPU from here.
        crate::metal::rt::handed_over(&self.structures);
        for r in &self.rect_expands {
            let in_bytes = r.rects.saturating_mul(3).saturating_mul(r.stride);
            let out_bytes = r.rects.saturating_mul(6).saturating_mul(r.stride);
            if in_bytes == 0 || out_bytes == 0 {
                continue;
            }
            let mut src = vec![0u8; in_bytes];
            if crate::host::read_into(r.src_va as *const u8, &mut src) {
                // SAFETY: `dst_ptr` points to a shared Metal buffer of at least `out_bytes`.
                let dst = unsafe { std::slice::from_raw_parts_mut(r.dst_ptr, out_bytes) };
                crate::primitive::expand_rects(&src, dst, r.stride, &r.elements);
            }
        }
        for u in &self.buffer_uploads {
            if u.len == 0 {
                continue;
            }
            // SAFETY: `dst_ptr` points to a shared Metal buffer of at least `u.len` bytes.
            let dst = unsafe { std::slice::from_raw_parts_mut(u.dst_ptr, u.len) };
            let _ = crate::host::read_into(u.src_va as *const u8, dst);
        }
        for v in &self.vignettes {
            v.fill();
        }
    }

    /// Copies any unwrapped texture-to-buffer staging downloads back into title
    /// memory once the GPU has finished running this segment, and notifies
    /// `crate::watch` of any GPU writes into title memory. `lost`: the GPU may
    /// have filled none of them (`WINMAC_M4_ERHOLUNG`), so none is copied.
    pub(crate) fn finish_downloads(&self, lost: bool) {
        for d in &self.buffer_downloads {
            if d.len > 0 && !lost {
                let _writing = crate::watch::writing(d.dst_va as usize, d.len);
                crate::host::copy_mapped(d.dst_va as *mut u8, d.src_ptr, d.len, true);
            }
        }
        if !lost {
            crate::metal::rt::late::handed_back(&self.structures);
        }
        for &(at, len) in &self.gpu_writes {
            crate::watch::notify_written(at, len);
        }
    }

    /// The GPU lost it (`WINMAC_M4_ERHOLUNG`): the title's textures it was to upload are uploaded anew. How many.
    pub(crate) fn feed_anew(&self) -> usize {
        self.staging.iter().map(crate::metal::texture::Staging::feed_anew).sum()
    }

    /// Title memory the GPU writes by its copies, fills, clears and downloads: address and length.
    pub(crate) fn gpu_work(&self) -> impl Iterator<Item = (u64, u64)> + '_ {
        let direct = self.gpu_writes.iter().map(|&(at, len)| (at as u64, len as u64));
        direct.chain(self.buffer_downloads.iter().map(|d| (d.dst_va, d.len as u64)))
    }
}

/// Root views a stage's argument bytes hold ([`Recording::arguments`]):
/// resolved again at submission (`metal::stream::Stream::fix_bytes`).
type ArgFixes = Vec<crate::metal::stream::ArgFix>;

// SAFETY: the stream's words and bytes are plain memory; textures are shared.
unsafe impl Send for Segment {}
// SAFETY: as above.
unsafe impl Sync for Segment {}

/// A root argument the title set.
#[derive(Clone, Debug, Default)]
enum Root {
    #[default]
    None,
    Table(u64),
    Constants(Vec<u32>),
    View(u64),
}

/// The open render pass: its colour and depth records, and size for targetless passes.
#[derive(Clone, Copy, PartialEq)]
struct PassKey {
    colors: [Option<(usize, [u32; 7])>; 8],
    depth: Option<(usize, [u32; 7])>,
    no_target_size: (u32, u32),
}

/// A full-target `ClearRenderTargetView` / `ClearDepthStencilView` deferred so
/// the next `pass()` targeting the same subresource can merge it into
/// `MTLLoadActionClear` instead of opening an empty store+reload render pass.
struct PendingClear {
    resource: This,
    a: Attachment,
    tex: Arc<MetalTexture>,
    size: (u32, u32),
    slice_count: u32,
    view_format: u64,
    depth: bool,
    flags: u32,
    color: [f32; 4],
    dval: f32,
    sval: u8,
}

// SAFETY: `resource` is only used for pointer identity comparison, never dereferenced.
unsafe impl Send for PendingClear {}

/// A texture subresource range whose contents were explicitly discarded
/// (`DiscardResource` or Enhanced Barrier `DISCARD`/`LAYOUT_UNDEFINED`),
/// eligible for `MTLLoadActionDontCare` (`load = 2`) on the next render pass.
#[derive(Clone, Copy, Debug)]
struct DiscardedTarget {
    resource: usize,
    handle: Handle,
    mip_start: u16,
    mip_end: u16,
    slice_start: u16,
    slice_end: u16,
    /// Bit 0 = color or depth plane, bit 1 = stencil plane.
    planes: u8,
}

/// An attachment written by the most recently opened `K_PASS` in the current segment,
/// eligible for retroactive `MTLStoreActionDontCare` (`store = 1`) if discarded or
/// full-cleared before any subsequent draw, dispatch, copy, depth-twin sync, or close.
#[derive(Clone, Copy, Debug)]
struct PassStoreRecord {
    resource: usize,
    handle: Handle,
    level: u16,
    slice: u16,
    slice_count: u32,
    action_word_idx: usize,
    /// Bit 0 = color or depth plane, bit 1 = stencil plane.
    plane_bit: u8,
}

/// Decoded discard range from `DiscardResource` or `D3D12_TEXTURE_BARRIER`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DiscardRange {
    resource: usize,
    mip_start: u16,
    mip_end: u16,
    slice_start: u16,
    slice_end: u16,
    planes: u8,
}

/// `WINMAC_TBDR_DISCARD_OPT=1` (off by default): lossless Apple Silicon TBDR tile-bandwidth
/// elision using explicit D3D12 discard/clear contracts:
/// 1. `DiscardResource` (slot 55) + Enhanced Barrier `DISCARD`/`LAYOUT_UNDEFINED` ->
///    `MTLLoadActionDontCare` (`load = 2`) on the next render pass.
/// 2. Scoped `PendingClear` survival across `Barrier()` (avoids 0-draw `Clear+Store+Reload`
///    passes without relaxing any barrier).
/// 3. Retroactive intra-segment `MTLStoreActionDontCare` (`store = 1`) when a prior `K_PASS`
///    attachment is discarded or full-cleared before any read/draw/dispatch/copy/close.
fn tbdr_discard_opt() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_TBDR_DISCARD_OPT");
        if on {
            tracing::info!(
                "WINMAC_TBDR_DISCARD_OPT=1: TBDR LoadActionDontCare + retroactive StoreActionDontCare + scoped PendingClear survival enabled"
            );
        }
        on
    })
}

/// `WINMAC_METAL4_TBDR_OVERLAP=1` (off by default): Tier 1B `SyncAfter`-aware fragment-only
/// `K_BARRIER` (`BARRIER_FRAG_WORD`, bit 32 = 1) when D3D12 `SyncAfter` excludes all vertex,
/// mesh, index, indirect, and all-stage consumers — enabling Metal 4 TBDR `TA || 3D` overlap.
fn tbdr_overlap_opt() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL4_TBDR_OVERLAP");
        if on {
            tracing::info!(
                "WINMAC_METAL4_TBDR_OVERLAP=1: emitting SyncAfter-scoped fragment-only K_BARRIER (BARRIER_FRAG_WORD) for TBDR TA || 3D overlap"
            );
        }
        on
    })
}

/// `WINMAC_M4_CLAMP_HOIST_DIAG=1` (off by default): tags `K_BARRIER` headers (bits 36..63)
/// with D3D12 origin, `SyncAfter` union, and `AccessAfter` allowlist status so
/// Metal 4's `clamp_hoist` scanner counts exact stop reasons without altering any barrier behavior.
fn clamp_hoist_diag_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_M4_CLAMP_HOIST_DIAG");
        if on {
            tracing::info!(
                "WINMAC_M4_CLAMP_HOIST_DIAG=1: tagging K_BARRIER headers (bits 36..63) for clamp_hoist stop-reason profiling"
            );
        }
        on
    })
}

/// Counters: `[loads_dont_care, stores_dont_care, frag_only_barriers]`.
static TBDR_STATS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn note_tbdr_stat(idx: usize) {
    let n = TBDR_STATS[idx].fetch_add(1, Ordering::Relaxed) + 1;
    let report = if idx < 2 {
        matches!(n, 1 | 10 | 100 | 1_000 | 10_000 | 50_000)
    } else {
        matches!(n, 1 | 1_000 | 50_000)
    };
    if report {
        tracing::info!(
            loads_dont_care = TBDR_STATS[0].load(Ordering::Relaxed),
            stores_dont_care = TBDR_STATS[1].load(Ordering::Relaxed),
            frag_only_barriers = TBDR_STATS[2].load(Ordering::Relaxed),
            "TBDR opt stats"
        );
    }
}

/// Lock-free pre-filter: returns `true` only if `resource` can possibly own a depth/stencil
/// twin (`ALLOW_DEPTH_STENCIL` flag for typeless depth, or explicit depth pixel format).
/// Eliminates `TEXTURES.read()` lock acquisitions on color UAV barriers (`99%+` of calls).
#[inline]
fn resource_may_have_depth_twin(resource: This) -> bool {
    const ALLOW_DEPTH_STENCIL: u32 = 0x2;
    crate::resource::texture_memory(resource).is_some_and(|(_, desc)| {
        desc.flags & ALLOW_DEPTH_STENCIL != 0
            || format::has_depth(format::pixel(crate::resource::pc_format(desc.format)))
    })
}

/// `WINMAC_METAL_GPU_TIMES=3`: says what made a clear of a large target run
/// as a pass of its own.
fn big_clear_log() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        std::env::var("WINMAC_METAL_GPU_TIMES").is_ok_and(|v| v == "3")
    });
    *ON
}

/// Reserve zeroed root constants directly in the stage's argument bytes.
/// Four-byte arrays work at any alignment and leave unassigned words zero.
fn append_constants(out: &mut Vec<u8>, dwords: u32) -> &mut [[u8; 4]] {
    let base = out.len();
    let len = dwords as usize * 4;
    // Copy just the requested prefix for common blocks, including sparse bindings.
    if len <= 256 {
        out.extend_from_slice(&[0u8; 256][..len]);
    } else {
        out.resize(base + len, 0);
    }
    out[base..].as_chunks_mut::<4>().0
}

/// The blend factor of a list: ones until the title sets one, as D3D12 has it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct BlendFactor([f32; 4]);

impl Default for BlendFactor {
    fn default() -> BlendFactor {
        BlendFactor([1.0; 4])
    }
}

/// One list's recording.
#[derive(Default)]
pub(crate) struct Recording {
    /// Segments closed before the current one (cut at waits), in order.
    done: Vec<Arc<Segment>>,
    current: Segment,
    /// `WINMAC_STREAM_ROOM`: the room the current segment's stream started with, and the one the next recording's first
    /// segment gets, by what this recording's first held.
    room: [crate::metal::stream::room::Room; 2],
    /// The root views the last [`Recording::arguments`] put in its bytes.
    arg_fixes: ArgFixes,
    pipeline: usize,
    /// Graphics (0) and compute (1) root arguments.
    roots: [Vec<Root>; 2],
    /// The view and sampler heaps.
    heaps: [usize; 2],
    /// Cached `(start, end, step, twin)` for bound `[view, sampler]` heaps.
    heap_spans: [Option<(u64, u64, u64, &'static crate::descriptor::metal::MetalHeap)>; 2],
    /// mac (`crate::vignette`): what is put back into the title's table when the open pass ends. With no pass open there is none.
    lent: Option<crate::vignette::Back>,
    /// Reusable scratch buffers for `arguments_into` (avoiding per-draw/dispatch Vec allocs).
    arg_buf: Vec<u8>,
    // Cleared for each user-data block. Retain only the allocation across recordings.
    arg_places: Vec<(u64, Option<crate::metal::memory::Place>)>,
    stage_args: Vec<(RenderStage, Vec<u8>, ArgFixes)>,
    colors: Vec<Option<RtvRecord>>,
    depth: Option<RtvRecord>,
    viewports: Vec<[f32; 6]>,
    scissors: Vec<[u32; 4]>,
    topology: u32,
    blend: BlendFactor,
    stencil: u32,
    index: Option<(u64, u32, u32)>,
    pass: Option<PassKey>,
    /// `WINMAC_DRAW_LEAN`: `pass` is the targets' key ([`Recording::pass_key`]); false wherever either could change.
    pass_stands: bool,
    /// `WINMAC_DRAW_LEAN`: root views' places, good while `wrap_cache` is.
    root_rows: lean::Rows,
    lean: lean::Counts,
    /// Thread counts of the dispatch being bound (`DispatchX` counted in threads).
    thread_counts: [u32; 3],
    /// The title's vertex buffers by slot (pipelines with input layouts).
    vertex: [Option<VertexView>; 16],
    /// Depth/stencil textures used in the current segment (keyed by `Arc::as_ptr`).
    twin_uses: crate::map_fold::FoldMap<usize, TwinUse>,
    /// Depth/stencil table descriptors discovered in `arguments()` for the current call.
    pending_twin_uses: Vec<(Arc<MetalTexture>, bool)>,
    /// `WINMAC_TEXTURE_BACK` textures written in the current segment, downloaded on segment close.
    texback_targets: Vec<crate::texback::MetalTarget>,
    /// Deferred full-target RTV/DSV clears merged into the next matching render pass.
    pending_clears: Vec<PendingClear>,
    /// Explicitly discarded texture subresources eligible for `MTLLoadActionDontCare`.
    discarded_targets: Vec<DiscardedTarget>,
    /// Attachments written by the most recently emitted `K_PASS`, eligible for retroactive
    /// `MTLStoreActionDontCare` if discarded or full-cleared before any read/draw/dispatch/copy.
    last_pass_stores: Vec<PassStoreRecord>,
    /// The open pass holds draws whose programs keep locks others go without (`crate::hair_atomic`, `crate::hair_order`).
    locks_alone: bool,
    /// The shown picture this list has told the bridge to keep ([`Recording::keep_world`]; 0: none yet).
    world_kept: usize,
    /// The open pass's colour targets, for the pipelines that draw into it (`crate::pipeline::targets`).
    pass_targets: crate::pipeline::targets::Bound,
    /// Render state already emitted in the open pass (reset when a pass opens/ends).
    pass_rpipe: Option<(Handle, Handle)>,
    pass_raster: Option<(u64, u64, u64, [u32; 3], u64)>,
    pass_vp_dirty: bool,
    pass_sc_dirty: bool,
    pass_blend_dirty: bool,
    pass_sref_dirty: bool,
    /// Bitmask of vertex buffer slots already emitted in the open render pass.
    pass_vb_valid: u32,
    /// `WINMAC_M4_MESH_PASSES`: whether the open pass holds mesh draws or others (`None`: no draw yet).
    pass_mesh: Option<bool>,
    /// Epoch-validated per-segment wrap & root-view translation caches (cleared
    /// on segment close or `move_epoch` change so every hit is already pinned
    /// in `self.current.pins`).
    cache_epoch: u64,
    wrap_cache: [Option<(u64, u64, crate::metal::memory::Place)>; 8],
    wrap_cache_next: usize,
    root_cache: [Option<(u64, crate::metal::memory::Place)>; 16],
    root_cache_next: usize,
    /// Non-atomic per-list draw & dispatch counters (`WINMAC_LOCAL_DRAW_COUNTS=1`),
    /// flushed in `close_with` and `reset`.
    draws: u64,
    dispatches: u64,
    /// `WINMAC_ALIAS_UAV_DISCARD_DIAG=1`: strictly separate from `discarded_targets` / TBDR!
    pending_uav_discards: Vec<TrackedUavDiscard>,
    /// `WINMAC_DEPTH_BOUNDS_DIAG=1`: last `OMSetDepthBounds(min, max)` set on this list.
    cur_depth_bounds: Option<(f32, f32)>,
    /// `WINMAC_DRAIN_SCOPE_DIAG=1`: per-list producer state since last cut (`0=start, 1=cut4fb4, 2=render, 3=compute/copy`).
    drain_scope_state: u8,
    /// `WINMAC_DRAIN_SCOPE_DIAG=1`: `(records_va, len, count_va)` of the preceding `4fb4` cut.
    last_4fb4_indirect: (u64, u64, Option<u64>),
    /// The compute pipeline this list called last (0: none yet), and whether all calls since the last barrier need none between them
    /// (`crate::pipeline::metal::ordered_at_change`).
    last_compute: (Handle, bool),
    /// `WINMAC_SUBMIT_TRACE=1`: when the title closed the list (0: not traced).
    closed: u64,
    /// The same for `WINMAC_ANTI_LAG`, and which thread did.
    recorded: crate::anti_lag::Closed,
}

impl Recording {
    #[inline]
    fn flush_counts(&mut self) {
        let draws = std::mem::take(&mut self.draws);
        let dispatches = std::mem::take(&mut self.dispatches);
        if draws != 0 {
            super::add_title_draws(draws);
        }
        if dispatches != 0 {
            super::add_dispatches(dispatches);
        }
    }
}

/// Root views by what went wrong (no wrap holds the address, its wrap ends
/// before the view's range does, a null view), and the shaders of the
/// first few: what the GPU would fault on (a root view has no bounds).
static ROOT_VIEW_MISSES: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn root_view_note(hash: &str, why: usize, address: u64, len: u64, left: u64) {
    if ROOT_VIEW_MISSES[why].fetch_add(1, Ordering::Relaxed) < 8 {
        let what = ["no wrap holds it", "its wrap ends first", "null"][why];
        tracing::warn!(hash, address = format_args!("{address:#x}"), len, left, "metal: a root view {what}");
    }
}

/// Whether mesh draws and others get passes of their own (`crate::mac_switches::mesh_passes`).
fn mesh_passes() -> bool {
    #[cfg(test)]
    if let Some(on) = MESH_PASSES.get() {
        return on;
    }
    crate::mac_switches::mesh_passes()
}

#[cfg(test)]
thread_local! {
    static MESH_PASSES: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with list `this`'s recording for state-only methods (never calls
/// `memory::translate`, so skips `collecting_into` and timing overhead).
#[inline]
fn with_state(this: This, f: impl FnOnce(&mut Recording)) {
    // SAFETY: called from the list's own methods.
    let list = unsafe { &*this.cast::<List>() };
    let mut r = list.metal.lock().unwrap_or_else(|e| e.into_inner());
    let r = r.get_or_insert_with(Recording::default);
    f(&mut *r);
}

/// Runs `f` with list `this`'s recording for command methods that may resolve
/// title memory, pinning wraps directly into the current segment's `Pins`.
fn with(this: This, f: impl FnOnce(&mut Recording)) {
    // SAFETY: called from the list's own methods.
    let list = unsafe { &*this.cast::<List>() };
    let mut r = list.metal.lock().unwrap_or_else(|e| e.into_inner());
    let r = r.get_or_insert_with(Recording::default);
    let epoch = crate::metal::memory::move_epoch();
    if r.current.move_epoch == 0 {
        r.current.move_epoch = epoch;
        r.current.added_epoch = crate::metal::memory::added_epoch();
        r.cache_epoch = epoch;
    } else if r.cache_epoch != epoch {
        r.wrap_cache = [None; 8];
        r.root_cache = [None; 16];
        r.root_rows.forget();
        r.cache_epoch = epoch;
    }
    // Pin directly into `r.current.pins` so wraps already pinned by this
    // segment never touch `PIN_STATE` again.
    let mut pins = std::mem::take(&mut r.current.pins);
    crate::metal::memory::collecting_into(&mut pins, || f(&mut *r));
    r.current.pins = pins;
}

/// The list's segments to submit: those it closed, in order.
pub(crate) fn segments(this: This) -> Vec<Arc<Segment>> {
    // SAFETY: the queue passes lists the title submits.
    let list = unsafe { &*this.cast::<List>() };
    let r = list.metal.lock().unwrap_or_else(|e| e.into_inner());
    r.as_ref().map(|r| r.done.clone()).unwrap_or_default()
}

/// When the title closed the list, for `WINMAC_SUBMIT_TRACE` (0: not traced).
pub(crate) fn closed_at(this: This) -> u64 {
    // SAFETY: the queue passes lists the title submits.
    let list = unsafe { &*this.cast::<List>() };
    let r = list.metal.lock().unwrap_or_else(|e| e.into_inner());
    r.as_ref().map_or(0, |r| r.closed)
}

/// When the title closed the list and by which thread, for [`crate::anti_lag`]; `None` where it is handed over again
/// without having been recorded anew.
pub(crate) fn newly_recorded(this: This) -> crate::anti_lag::Closed {
    // SAFETY: the queue passes lists the title submits.
    let list = unsafe { &*this.cast::<List>() };
    let mut r = list.metal.lock().unwrap_or_else(|e| e.into_inner());
    r.as_mut().and_then(|r| r.recorded.take())
}

/// `WINMAC_RAGE_SYNC_CLEAR_OPT=1` (off by default): two changes of the draw stream that lose nothing: (1) console
/// syncs at the top of the pipe whose flags only renew caches are left out (the flags: the title profile's
/// `[console_sync]`; Apple GPUs share memory with the CPU, whose writes they see at the next pass); (2) adjacent
/// `PendingClear`s of distinct textures with matching `(size, layers)` become one pass with several attachments (up to
/// 8 color + 1 depth).
fn rage_sync_clear_opt() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_RAGE_SYNC_CLEAR_OPT");
        if on {
            tracing::info!(
                sync_flags = format_args!("{:#x}", crate::title_programs::lists().sync_top_cache_only),
                "WINMAC_RAGE_SYNC_CLEAR_OPT=1: cache-only top-of-pipe syncs left out + clears bundled into one pass"
            );
        }
        on
    })
}

/// `[passes_saved, clears_bundled, sync_top_elided]` telemetry for `WINMAC_RAGE_SYNC_CLEAR_OPT=1`.
static RAGE_OPT_STATS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Pure predicate: whether a `PendingClear` with `(size, layers, handle, depth)` can join an
/// open multi-attachment clear pass without exceeding 8 color targets, 1 depth target, or
/// aliasing an already-bound base texture handle.
#[cfg_attr(not(test), allow(dead_code))]
#[allow(clippy::too_many_arguments)]
#[inline]
fn clear_fits_batch(
    batch_count: usize,
    batch_size: (u32, u32),
    batch_layers: u32,
    color_count: usize,
    has_depth: bool,
    seen_handles: &[Handle],
    size: (u32, u32),
    layers: u32,
    handle: Handle,
    depth: bool,
) -> bool {
    batch_count == 0
        || (size == batch_size
            && layers == batch_layers
            && !seen_handles.contains(&handle)
            && if depth { !has_depth } else { color_count < 8 })
}

fn clear_can_bundle(c: &PendingClear) -> bool {
    c.tex.kind != crate::metal::texture::kind::THREE
        && c.tex.samples <= 1
        && c.slice_count >= 1
        && (c.slice_count == 1 || c.a.slice == 0)
}

/// `[deferred_compute, deferred_pass, merged_load_clear, flushed_conflict]` telemetry
/// for `WINMAC_M4_DEFER_CLEARS=1`.
static DEFER_CLEAR_STATS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

fn note_defer_clear_stat(idx: usize, delta: u64) {
    if delta == 0 {
        return;
    }
    let n = DEFER_CLEAR_STATS[idx].fetch_add(delta, Ordering::Relaxed) + delta;
    if idx == 2 && (n == delta || n == 256 || n % 25_000 < delta) {
        tracing::info!(
            merged_load_clear = n,
            deferred_compute = DEFER_CLEAR_STATS[0].load(Ordering::Relaxed),
            deferred_pass = DEFER_CLEAR_STATS[1].load(Ordering::Relaxed),
            flushed_conflict = DEFER_CLEAR_STATS[3].load(Ordering::Relaxed),
            "WINMAC_M4_DEFER_CLEARS: D3D12 barrier-aware pending-clear deferral stats"
        );
    }
}

/// Returns `true` iff two non-empty half-open guest virtual-memory byte spans `[a.0, a.1)`
/// and `[b.0, b.1)` overlap.
#[inline]
fn byte_spans_overlap(a: (usize, usize), b: (usize, usize)) -> bool {
    a.0 < a.1 && b.0 < b.1 && a.0 < b.1 && b.0 < a.1
}

/// Half-open byte range overlap inside the SAME `PoolHeap` (`a.0 == b.0 && a.0 != 0`).
#[inline]
fn pool_heap_spans_overlap(a: Option<PoolHeapSpan>, b: Option<PoolHeapSpan>) -> bool {
    match (a, b) {
        (Some((ha, sa, ea)), Some((hb, sb, eb))) => {
            ha != 0 && ha == hb && sa < ea && sb < eb && sa < eb && sb < ea
        }
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum TargetConflictWay {
    None = 0,
    VaOnly = 1,
    HeapOnly = 2,
    BothVaAndHeap = 3,
    SameResOrHandle = 4,
}

impl TargetConflictWay {
    /// Whether this classification triggers a flush under stage `mode` (`0`, `1`, or `2`).
    #[inline]
    fn triggers_flush(self, mode: u8, both_in_pool_heap: bool) -> bool {
        match self {
            Self::None => false,
            Self::SameResOrHandle | Self::BothVaAndHeap => true,
            Self::VaOnly => !(mode >= 2 && both_in_pool_heap),
            Self::HeapOnly => mode >= 1,
        }
    }

    #[inline]
    fn stat_index(self) -> Option<usize> {
        match self {
            Self::None => None,
            Self::SameResOrHandle => Some(0),
            Self::VaOnly => Some(1),
            Self::HeapOnly => Some(2),
            Self::BothVaAndHeap => Some(3),
        }
    }
}

/// Pure 4-way classifier for `(PendingClear, Target)`:
/// 1. `SameResOrHandle` | 2. `VaOnly` | 3. `HeapOnly` | 4. `BothVaAndHeap` (or `None`).
#[allow(clippy::too_many_arguments)]
#[inline]
fn classify_clear_conflict(
    c_res: usize,
    c_handle: Handle,
    c_va_span: (usize, usize),
    c_heap_span: Option<PoolHeapSpan>,
    t_res: usize,
    t_handle: Handle,
    t_va_span: (usize, usize),
    t_heap_span: Option<PoolHeapSpan>,
) -> TargetConflictWay {
    if (t_res != 0 && c_res == t_res) || (c_handle != 0 && c_handle == t_handle) {
        return TargetConflictWay::SameResOrHandle;
    }
    let va = byte_spans_overlap(c_va_span, t_va_span);
    let heap = pool_heap_spans_overlap(c_heap_span, t_heap_span);
    match (va, heap) {
        (false, false) => TargetConflictWay::None,
        (true, false) => TargetConflictWay::VaOnly,
        (false, true) => TargetConflictWay::HeapOnly,
        (true, true) => TargetConflictWay::BothVaAndHeap,
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn clear_conflicts_target_staged(
    mode: u8,
    c_res: usize,
    c_handle: Handle,
    c_va_span: (usize, usize),
    c_heap_span: Option<PoolHeapSpan>,
    t_res: usize,
    t_handle: Handle,
    t_va_span: (usize, usize),
    t_heap_span: Option<PoolHeapSpan>,
) -> (bool, TargetConflictWay) {
    let way = classify_clear_conflict(
        c_res,
        c_handle,
        c_va_span,
        c_heap_span,
        t_res,
        t_handle,
        t_va_span,
        t_heap_span,
    );
    let both_in_pool = c_heap_span.is_some() && t_heap_span.is_some();
    (way.triggers_flush(mode, both_in_pool), way)
}

/// Pure `R13` batch predicate with optional `PoolHeap` overlap enforcement (`enforce_heap = mode >= 1`).
/// Returns `(fits, had_pool_heap_overlap)`.
#[allow(clippy::too_many_arguments)]
#[inline]
fn clear_fits_batch_staged(
    enforce_heap: bool,
    batch_count: usize,
    batch_size: (u32, u32),
    batch_layers: u32,
    color_count: usize,
    has_depth: bool,
    seen_handles: &[Handle],
    seen_pool_spans: &[PoolHeapSpan],
    size: (u32, u32),
    layers: u32,
    handle: Handle,
    pool_span: Option<PoolHeapSpan>,
    depth: bool,
) -> (bool, bool) {
    if batch_count == 0 {
        return (true, false);
    }
    let shape_and_handle_ok = size == batch_size
        && layers == batch_layers
        && !seen_handles.contains(&handle)
        && if depth { !has_depth } else { color_count < 8 };
    if !shape_and_handle_ok {
        return (false, false);
    }
    let heap_overlap = pool_span.is_some_and(|sp| {
        seen_pool_spans
            .iter()
            .copied()
            .any(|prev| pool_heap_spans_overlap(Some(prev), Some(sp)))
    });
    let fits = !(enforce_heap && heap_overlap);
    (fits, heap_overlap)
}

#[derive(Clone, Copy)]
struct ClearTargetKey {
    res: usize,
    handle: Handle,
    va_span: (usize, usize),
    heap_span: Option<PoolHeapSpan>,
    fmt: u64,
    dims: (u32, u32),
    mips: u32,
}

impl ClearTargetKey {
    fn from_resource(res: This) -> Self {
        let tex = crate::metal::texture::texture(res);
        match tex.as_ref() {
            Some(t) => Self {
                res: res as usize,
                handle: t.handle,
                va_span: t.byte_span(),
                heap_span: t.pool_heap_span(),
                fmt: t.format,
                dims: (t.width, t.height),
                mips: t.mips,
            },
            None => Self {
                res: res as usize,
                handle: 0,
                va_span: (0, 0),
                heap_span: None,
                fmt: 0,
                dims: (0, 0),
                mips: 0,
            },
        }
    }

    fn from_tex(res: usize, t: &MetalTexture) -> Self {
        Self {
            res,
            handle: t.handle,
            va_span: t.byte_span(),
            heap_span: t.pool_heap_span(),
            fmt: t.format,
            dims: (t.width, t.height),
            mips: t.mips,
        }
    }
}

/// `[same_res_handle, va_only, heap_only, both]` pair counts (each checked pair counted once).
static POOL_CLEAR_PAIR_WAYS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// `[same_res_handle, va_only, heap_only, both]` per affected `PendingClear` by highest `TargetConflictWay`.
static POOL_CLEAR_AFFECTED_WAYS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static R13_POOL_HEAP_OVERLAPS: AtomicU64 = AtomicU64::new(0);
static HEAP_ONLY_DETAIL_SAMPLES: AtomicU64 = AtomicU64::new(0);

/// Pure predicate (kept for existing unit tests): whether a deferred `PendingClear` conflicts
/// with a target resource by pointer, Metal handle, or overlapping guest VA byte spans.
#[cfg_attr(not(test), allow(dead_code))]
#[allow(clippy::too_many_arguments)]
#[inline]
fn clear_conflicts_target(
    c_res: usize,
    c_handle: Handle,
    _c_pool: bool,
    c_span: (usize, usize),
    t_res: usize,
    t_handle: Handle,
    _t_pool: bool,
    t_span: (usize, usize),
) -> bool {
    (t_res != 0 && c_res == t_res)
        || (c_handle != 0 && c_handle == t_handle)
        || byte_spans_overlap(c_span, t_span)
}

/// Strictly the 2 `PengVIn` pool-UAV classes (one of skin, one of lens flares).
/// Never includes full-res HDR buffers (`> 960x540`) and never touches `TBDR_DISCARD_OPT`.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PengvinUavClass {
    Rgba16fMip4 = 1,
    Rg11b10fQuarterMip1 = 2,
}

impl PengvinUavClass {
    #[inline]
    fn idx(self) -> usize {
        match self {
            Self::Rgba16fMip4 => 0,
            Self::Rg11b10fQuarterMip1 => 1,
        }
    }

    #[inline]
    fn name(self) -> &'static str {
        match self {
            Self::Rgba16fMip4 => "rgba16f_mip4",
            Self::Rg11b10fQuarterMip1 => "rg11b10f_q_mip1",
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn classify_pengvin_uav_fields(
    in_pool_heap: bool,
    kind: u64,
    samples: u32,
    usage: u64,
    mtl_format: u64,
    mips: u32,
    width: u32,
    height: u32,
) -> (Option<PengvinUavClass>, bool) {
    if !in_pool_heap || kind != crate::metal::texture::kind::TWO || samples > 1 || (usage & 2) == 0 {
        return (None, false);
    }
    match (mtl_format, mips) {
        (format::mtl::RGBA16_FLOAT, 4) => (Some(PengvinUavClass::Rgba16fMip4), false),
        (format::mtl::RG11B10_FLOAT, 1) if width <= 960 && height <= 540 => {
            (Some(PengvinUavClass::Rg11b10fQuarterMip1), false)
        }
        (format::mtl::RG11B10_FLOAT, 1) => (None, true),
        _ => (None, false),
    }
}

#[inline]
fn classify_pengvin_pool_uav(t: &MetalTexture) -> Option<(PengvinUavClass, PoolHeapSpan)> {
    let span = t.pool_heap_span()?;
    let (cls, fullres_rg11) = classify_pengvin_uav_fields(
        true,
        t.kind,
        t.samples,
        t.usage,
        t.format,
        t.mips,
        t.width,
        t.height,
    );
    if fullres_rg11 {
        RG11B10F_FULLRES_SEEN.fetch_add(1, Ordering::Relaxed);
    }
    cls.map(|c| (c, span))
}

struct TrackedUavDiscard {
    resource: usize,
    handle: Handle,
    class: PengvinUavClass,
    dims: (u32, u32),
    mips: u8,
    discarded_mip_mask: u8,
    cleared_mip_mask: u8,
    uav_written: bool,
    heap_span: PoolHeapSpan,
    via_barrier: bool,
}

static RG11B10F_FULLRES_SEEN: AtomicU64 = AtomicU64::new(0);
static UAV_DISCARD_SEEN: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static UAV_DISCARD_ZEROED_CALLS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static UAV_DISCARD_ZEROED_MIPS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// `[cleared_before_read, uav_write_first, srv_read_unwritten, late_clear, unconsumed_at_close]`
static UAV_DISCARD_SEQ: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
static UAV_DISCARD_LOG_SAMPLES: AtomicU64 = AtomicU64::new(0);

static ZERO_GROUP_SKIPS: AtomicU64 = AtomicU64::new(0);

/// `[calls_total, calls_non01, draws_total, draws_non01, draws_non01_with_dsv]`
static DEPTH_BOUNDS_DIAG_STATS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
static DEPTH_BOUNDS_DIAG_SAMPLES: AtomicU64 = AtomicU64::new(0);

/// `[stream_start, b2b_disjoint_va, b2b_overlap_va, after_render_only, after_compute_producer, with_wait]`
static DRAIN_SCOPE_STATS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// Checks all 4 pairwise overlaps between `(records_va, len, count_va)` of two consecutive
/// `WINMAC_DRAIN_BEFORE` indirect dispatches (`rec↔rec`, `rec↔cnt`, `cnt↔rec`, `cnt↔cnt`).
#[inline]
fn drain_va_ranges_overlap(prev: (u64, u64, Option<u64>), curr: (u64, u64, Option<u64>)) -> bool {
    let ov = |a: (u64, u64), b: (u64, u64)| -> bool {
        a.1 > 0 && b.1 > 0 && a.0 < b.0.saturating_add(b.1) && b.0 < a.0.saturating_add(a.1)
    };
    let p_rec = (prev.0, prev.1);
    let c_rec = (curr.0, curr.1);
    let p_cnt = prev.2.map(|a| (a, 4u64));
    let c_cnt = curr.2.map(|a| (a, 4u64));
    ov(p_rec, c_rec)
        || c_cnt.is_some_and(|cc| ov(p_rec, cc))
        || p_cnt.is_some_and(|pc| ov(pc, c_rec))
        || match (p_cnt, c_cnt) {
            (Some(pc), Some(cc)) => ov(pc, cc),
            _ => false,
        }
}

/// Periodic `B.3c` diagnostic summary (called from `poolheap::frame` every 1500 frames).
/// Emits only active diagnostics under `target: "winmac_gpu::metal"`.
pub(crate) fn report_b3c_diag_stats(frame: u64) {
    let heap_mode = crate::mac_switches::m4_defer_clears_heap_mode();
    let p_same = POOL_CLEAR_PAIR_WAYS[0].load(Ordering::Relaxed);
    let p_va = POOL_CLEAR_PAIR_WAYS[1].load(Ordering::Relaxed);
    let p_heap = POOL_CLEAR_PAIR_WAYS[2].load(Ordering::Relaxed);
    let p_both = POOL_CLEAR_PAIR_WAYS[3].load(Ordering::Relaxed);
    let r13_ov = R13_POOL_HEAP_OVERLAPS.load(Ordering::Relaxed);
    if heap_mode > 0 || p_heap > 0 || r13_ov > 0 || (crate::mac_switches::m4_defer_clears() && (p_same | p_va | p_both) > 0) {
        tracing::info!(
            target: "winmac_gpu::metal",
            frame,
            mode = heap_mode,
            pair_same = p_same,
            pair_va_only = p_va,
            pair_heap_only = p_heap,
            pair_both = p_both,
            aff_same = POOL_CLEAR_AFFECTED_WAYS[0].load(Ordering::Relaxed),
            aff_va_only = POOL_CLEAR_AFFECTED_WAYS[1].load(Ordering::Relaxed),
            aff_heap_only = POOL_CLEAR_AFFECTED_WAYS[2].load(Ordering::Relaxed),
            aff_both = POOL_CLEAR_AFFECTED_WAYS[3].load(Ordering::Relaxed),
            r13_pool_heap_overlaps = r13_ov,
            "DEFER_CLEARS_HEAP stats"
        );
    }
    if crate::mac_switches::alias_uav_discard_diag() || crate::mac_switches::alias_uav_discard_zero() != 0 {
        tracing::info!(
            target: "winmac_gpu::metal",
            frame,
            diag = crate::mac_switches::alias_uav_discard_diag(),
            zero_mask = crate::mac_switches::alias_uav_discard_zero(),
            seen_rgba16f_m4 = UAV_DISCARD_SEEN[0].load(Ordering::Relaxed),
            seen_rg11b10f_q1 = UAV_DISCARD_SEEN[1].load(Ordering::Relaxed),
            fullres_rg11b10f_seen_untouched = RG11B10F_FULLRES_SEEN.load(Ordering::Relaxed),
            zero_calls_rgba16f = UAV_DISCARD_ZEROED_CALLS[0].load(Ordering::Relaxed),
            zero_mips_rgba16f = UAV_DISCARD_ZEROED_MIPS[0].load(Ordering::Relaxed),
            zero_calls_rg11b10f = UAV_DISCARD_ZEROED_CALLS[1].load(Ordering::Relaxed),
            zero_mips_rg11b10f = UAV_DISCARD_ZEROED_MIPS[1].load(Ordering::Relaxed),
            seq_cleared_before_read = UAV_DISCARD_SEQ[0].load(Ordering::Relaxed),
            seq_uav_write_first = UAV_DISCARD_SEQ[1].load(Ordering::Relaxed),
            seq_srv_read_unwritten = UAV_DISCARD_SEQ[2].load(Ordering::Relaxed),
            seq_late_clear = UAV_DISCARD_SEQ[3].load(Ordering::Relaxed),
            seq_unconsumed_at_close = UAV_DISCARD_SEQ[4].load(Ordering::Relaxed),
            "ALIAS_UAV_DISCARD stats"
        );
    }
    if crate::mac_switches::metal_zero_group_skip() {
        tracing::info!(
            target: "winmac_gpu::metal",
            frame,
            zero_group_skips = ZERO_GROUP_SKIPS.load(Ordering::Relaxed),
            "WINMAC_METAL_ZERO_GROUP_SKIP stats"
        );
    }
    if crate::mac_switches::depth_bounds_diag() {
        tracing::info!(
            target: "winmac_gpu::metal",
            frame,
            calls_total = DEPTH_BOUNDS_DIAG_STATS[0].load(Ordering::Relaxed),
            calls_non01 = DEPTH_BOUNDS_DIAG_STATS[1].load(Ordering::Relaxed),
            draws_total = DEPTH_BOUNDS_DIAG_STATS[2].load(Ordering::Relaxed),
            draws_non01 = DEPTH_BOUNDS_DIAG_STATS[3].load(Ordering::Relaxed),
            draws_non01_with_dsv = DEPTH_BOUNDS_DIAG_STATS[4].load(Ordering::Relaxed),
            "WINMAC_DEPTH_BOUNDS_DIAG stats"
        );
    }
    if crate::mac_switches::drain_scope_diag() {
        tracing::info!(
            target: "winmac_gpu::metal",
            frame,
            stream_start = DRAIN_SCOPE_STATS[0].load(Ordering::Relaxed),
            b2b_disjoint_va = DRAIN_SCOPE_STATS[1].load(Ordering::Relaxed),
            b2b_overlap_va = DRAIN_SCOPE_STATS[2].load(Ordering::Relaxed),
            after_render_only = DRAIN_SCOPE_STATS[3].load(Ordering::Relaxed),
            after_compute_producer = DRAIN_SCOPE_STATS[4].load(Ordering::Relaxed),
            with_wait = DRAIN_SCOPE_STATS[5].load(Ordering::Relaxed),
            "WINMAC_DRAIN_SCOPE_DIAG stats"
        );
    }
}

impl Recording {
    fn reset_pass_state(&mut self) {
        self.pass_rpipe = None;
        self.pass_raster = None;
        self.pass_vp_dirty = true;
        self.pass_sc_dirty = true;
        self.pass_blend_dirty = true;
        self.pass_sref_dirty = true;
        self.pass_vb_valid = 0;
        self.pass_mesh = None;
    }

    fn translate_cached(&mut self, va: u64, len: u64) -> Option<crate::metal::memory::Place> {
        self.translate_in_one(va, len).map(|(place, _)| place)
    }

    /// [`Recording::translate_cached`], and whether one wrap holds it, which `wrap_cache` has now.
    #[inline]
    fn translate_in_one(&mut self, va: u64, len: u64) -> Option<(crate::metal::memory::Place, bool)> {
        if va != 0
            && let Some(end_need) = va.checked_add(len.max(1))
        {
            for entry in &self.wrap_cache {
                if let Some((start, end, base)) = *entry
                    && va >= start
                    && end_need <= end
                {
                    let d = va - start;
                    let place = crate::metal::memory::Place {
                        handle: base.handle,
                        offset: base.offset + d,
                        wrap_offset: d,
                        gpu: base.gpu + d,
                        left: (end - va) as usize,
                        id: base.id,
                        wrap_id: base.wrap_id,
                    };
                    return Some((place, true));
                }
            }
        }
        let (p, is_single) = crate::metal::memory::translate_checked(va, len)?;
        let mut kept = false;
        if is_single && va != 0 && (p.left as u64) >= len && p.offset >= p.wrap_offset && p.gpu >= p.wrap_offset {
            let start = va - p.wrap_offset;
            let end = va + p.left as u64;
            let base = crate::metal::memory::Place {
                handle: p.handle,
                offset: p.offset - p.wrap_offset,
                wrap_offset: 0,
                gpu: p.gpu - p.wrap_offset,
                left: (end - start) as usize,
                id: p.id,
                wrap_id: p.wrap_id,
            };
            let slot = self.wrap_cache_next & 7;
            self.wrap_cache[slot] = Some((start, end, base));
            self.wrap_cache_next = self.wrap_cache_next.wrapping_add(1);
            kept = true;
        }
        Some((p, kept))
    }

    fn translate_root_view_cached(&mut self, va: u64) -> Option<crate::metal::memory::Place> {
        if va == 0 {
            return None;
        }
        for entry in &self.root_cache {
            if let Some((cached_va, place)) = *entry
                && cached_va == va
            {
                return Some(place);
            }
        }
        let p = crate::metal::memory::translate_root_view(va)?;
        let slot = self.root_cache_next & 15;
        self.root_cache[slot] = Some((va, p));
        self.root_cache_next = self.root_cache_next.wrapping_add(1);
        Some(p)
    }

    fn end_pass(&mut self) {
        self.pass_stands = false;
        if self.pass.take().is_some() {
            self.current.stream.end_pass();
            self.reset_pass_state();
            if std::mem::take(&mut self.locks_alone) {
                self.current.stream.barrier();
            }
            self.put_back();
        }
    }

    /// mac (`crate::vignette`): what was lent for a draw of the pass that has just ended, or could not begin, is put back.
    #[inline]
    fn put_back(&mut self) {
        if let Some(lent) = self.lent.take() {
            lent.record(&mut self.current.stream);
        }
    }

    /// `WINMAC_M4_MESH_PASSES`: ends the open pass, for a draw of the other kind to go on with the same targets in a pass of
    /// its own.
    ///
    /// Nothing is lost between the two. What the first cleared or discarded was used up when it opened
    /// ([`Recording::pass_looked`]), so the second loads every target, multisampled ones as they are, and the first stores
    /// every one: a store is only taken back in the last pass before a discard (`last_pass_stores`). No barrier lies
    /// between them, and after a pass without one the bridge starts the next behind all of its stages; a barrier here would
    /// only keep it from working out the counts of both passes' indirect draws at once. Queries do not end with a pass:
    /// their answers are fixed (`resolve_queries`).
    fn part_pass(&mut self) {
        static PARTED: AtomicU64 = AtomicU64::new(0);
        self.end_pass();
        let n = PARTED.fetch_add(1, Ordering::Relaxed) + 1;
        if n.is_power_of_two() {
            tracing::info!(target: "winmac_gpu::metal", n, frame = crate::frame::current(), "WINMAC_M4_MESH_PASSES: passes parted between mesh draws and others");
        }
    }

    /// Closes the current segment (its pass ended, its stream sealed) into
    /// `done`.
    #[cfg_attr(not(test), allow(dead_code))]
    fn close(&mut self) {
        self.close_with(Vec::new());
    }

    fn note_texback(&mut self, resource: This) {
        if !crate::texback::wanted(resource)
            || self.texback_targets.iter().any(|t| t.owner() == resource as usize && t.valid())
        {
            return;
        }
        if let Some(target) = crate::texback::MetalTarget::new(resource) {
            self.texback_targets.push(target);
        }
    }

    fn emit_clear(&mut self, c: PendingClear, why: &'static str) {
        if c.size.0 >= 1280 && big_clear_log() {
            static N: AtomicU64 = AtomicU64::new(0);
            if N.fetch_add(1, Ordering::Relaxed) < 24 {
                tracing::info!(why, depth = c.depth, size = ?c.size, format = c.tex.format, frame = crate::frame::current(), "metal: a large clear ran as its own pass");
            }
        }
        let mut a = c.a;
        let first = a.slice;
        let layered = c.slice_count > 1 && c.tex.kind != crate::metal::texture::kind::THREE;
        if c.depth {
            if crate::mac_switches::m4_defer_clears() {
                self.use_depth_twin(&c.tex, crate::metal::texture::DEPTH, true);
            }
            let has_stencil = format::has_stencil(c.tex.format);
            let emit = |stream: &mut crate::metal::Stream, base: Attachment, layers: u32| {
                let d = Attachment { load: if c.flags & 1 != 0 { 1 } else { 0 }, ..base };
                let s = Attachment { load: if c.flags & 2 != 0 { 1 } else { 0 }, ..base };
                stream.pass(&[], Some((d, c.dval)), has_stencil.then_some((s, c.sval)), c.size, 1, layers);
                stream.end_pass();
            };
            if layered && first == 0 {
                emit(&mut self.current.stream, a, c.slice_count);
            } else if layered
                && let Some(v) = c.tex.view((c.view_format, c.tex.kind, 0, c.tex.mips, u32::from(first), c.slice_count, 0))
            {
                a.texture = v.handle;
                a.slice = 0;
                emit(&mut self.current.stream, a, c.slice_count);
            } else {
                for s in 0..c.slice_count {
                    a.slice = first + s as u16;
                    emit(&mut self.current.stream, a, 1);
                }
            }
        } else {
            a.load = 1;
            if layered && first == 0 {
                self.current.stream.pass(&[(a, c.color)], None, None, c.size, 1, c.slice_count);
                self.current.stream.end_pass();
            } else if layered
                && let Some(v) = c.tex.view((c.view_format, c.tex.kind, 0, c.tex.mips, u32::from(first), c.slice_count, 0))
            {
                a.texture = v.handle;
                a.slice = 0;
                self.current.stream.pass(&[(a, c.color)], None, None, c.size, 1, c.slice_count);
                self.current.stream.end_pass();
            } else {
                for s in 0..c.slice_count {
                    a.slice = first + s as u16;
                    self.current.stream.pass(&[(a, c.color)], None, None, c.size, 1, 1);
                    self.current.stream.end_pass();
                }
            }
        }
        self.current.keep.push(c.tex);
    }

    /// `WINMAC_DEPTH_TWIN_LAZY`: whole slices of one level of depth/stencil texture `t` cleared to `bits` (`float`: a
    /// float's) through an unordered view while `t` has no writable twin: the texture itself is cleared, as by
    /// `ClearDepthStencilView`, and no twin is made. False, with nothing done: the clear is to go to the twin.
    fn clear_without_twin(
        &mut self,
        resource: This,
        t: &Arc<MetalTexture>,
        plane: usize,
        (level, first, count): (u32, u32, u32),
        bits: u32,
        float: bool,
    ) -> bool {
        if t.usage & 4 == 0 || !t.twin_missing() {
            return false;
        }
        let (flags, dval, sval) = match (plane, t.cleared_depth(bits, float)) {
            (0, Some(depth)) => (1, depth, 0),
            (1, _) if format::has_stencil(t.format) => (2, 0.0, bits as u8),
            _ => return false,
        };
        let (level, slices) = (level.min(t.mips.max(1) - 1), t.depth_or_layers.max(1));
        let first = first.min(slices - 1);
        self.use_depth_twin(t, crate::metal::texture::DEPTH, true);
        // The title orders a write of a compute shader's stage here, and this is a render pass's.
        self.current.stream.barrier_own();
        self.emit_clear(
            PendingClear {
                resource,
                a: Attachment { texture: t.handle, level: level as u16, slice: first as u16, load: 0, store: 0 },
                tex: t.clone(),
                size: ((t.width >> level).max(1), (t.height >> level).max(1)),
                slice_count: count.min(slices - first).max(1),
                view_format: t.format,
                depth: true,
                flags,
                color: [0.0; 4],
                dval,
                sval,
            },
            "an unordered clear of a depth texture without a twin",
        );
        self.current.stream.barrier_own();
        crate::metal::texture::CLEARED_WITHOUT_TWIN.fetch_add(1, Ordering::Relaxed);
        true
    }

    fn emit_clear_batch(&mut self, clears: Vec<PendingClear>, why: &'static str) {
        if clears.is_empty() {
            return;
        }
        if !rage_sync_clear_opt() || clears.len() == 1 {
            for c in clears {
                self.emit_clear(c, why);
            }
            return;
        }
        if crate::mac_switches::m4_defer_clears() {
            for c in &clears {
                if c.depth {
                    self.use_depth_twin(&c.tex, crate::metal::texture::DEPTH, true);
                }
            }
        }
        let mut batch_size: (u32, u32) = (0, 0);
        let mut batch_layers: u32 = 0;
        let mut colors: Vec<(Attachment, [f32; 4])> = Vec::with_capacity(8);
        let mut depth: Option<((Attachment, f32), Option<(Attachment, u8)>)> = None;
        let mut seen_handles: Vec<Handle> = Vec::with_capacity(9);
        let mut seen_pool_spans: Vec<PoolHeapSpan> = Vec::with_capacity(9);
        let mut kept: Vec<Arc<MetalTexture>> = Vec::with_capacity(9);
        let mut batch_count: usize = 0;
        let heap_mode = crate::mac_switches::m4_defer_clears_heap_mode();

        let flush_batch = |stream: &mut crate::metal::Stream,
                           keep: &mut Vec<Arc<MetalTexture>>,
                           colors: &mut Vec<(Attachment, [f32; 4])>,
                           depth: &mut Option<((Attachment, f32), Option<(Attachment, u8)>)>,
                           seen_handles: &mut Vec<Handle>,
                           seen_pool_spans: &mut Vec<PoolHeapSpan>,
                           kept: &mut Vec<Arc<MetalTexture>>,
                           batch_size: (u32, u32),
                           batch_layers: u32,
                           batch_count: &mut usize| {
            if *batch_count == 0 {
                return;
            }
            stream.pass(
                colors,
                depth.map(|(d, _)| d),
                depth.and_then(|(_, s)| s),
                batch_size,
                1,
                batch_layers,
            );
            stream.end_pass();
            keep.append(kept);
            if *batch_count > 1 {
                let delta = (*batch_count - 1) as u64;
                let saved = RAGE_OPT_STATS[0].fetch_add(delta, Ordering::Relaxed) + delta;
                let bundled = RAGE_OPT_STATS[1].fetch_add(*batch_count as u64, Ordering::Relaxed)
                    + *batch_count as u64;
                if saved == delta || saved % 10_000 < delta {
                    tracing::info!(
                        passes_saved = saved,
                        clears_bundled = bundled,
                        sync_top_elided = RAGE_OPT_STATS[2].load(Ordering::Relaxed),
                        "WINMAC_RAGE_SYNC_CLEAR_OPT: multi-attachment clear bundling & sync_top stats"
                    );
                }
            }
            colors.clear();
            *depth = None;
            seen_handles.clear();
            seen_pool_spans.clear();
            *batch_count = 0;
        };

        for c in clears {
            if !clear_can_bundle(&c) {
                flush_batch(
                    &mut self.current.stream,
                    &mut self.current.keep,
                    &mut colors,
                    &mut depth,
                    &mut seen_handles,
                    &mut seen_pool_spans,
                    &mut kept,
                    batch_size,
                    batch_layers,
                    &mut batch_count,
                );
                self.emit_clear(c, why);
                continue;
            }
            let layers = c.slice_count.max(1);
            let c_pool_span = c.tex.pool_heap_span();
            let (fits, heap_ov) = clear_fits_batch_staged(
                heap_mode >= 1,
                batch_count,
                batch_size,
                batch_layers,
                colors.len(),
                depth.is_some(),
                &seen_handles,
                &seen_pool_spans,
                c.size,
                layers,
                c.tex.handle,
                c_pool_span,
                c.depth,
            );
            if heap_ov {
                R13_POOL_HEAP_OVERLAPS.fetch_add(1, Ordering::Relaxed);
                if HEAP_ONLY_DETAIL_SAMPLES.fetch_add(1, Ordering::Relaxed) < 8 {
                    tracing::info!(
                        target: "winmac_gpu::metal",
                        why,
                        mode = heap_mode,
                        c_fmt = c.tex.format,
                        c_size = ?c.size,
                        c_mips = c.tex.mips,
                        c_va = ?c.tex.byte_span(),
                        c_heap = ?c_pool_span,
                        seen_pool_spans = ?seen_pool_spans,
                        "DEFER_CLEARS_HEAP R13 batch PoolHeap overlap sample"
                    );
                }
            }
            if !fits {
                flush_batch(
                    &mut self.current.stream,
                    &mut self.current.keep,
                    &mut colors,
                    &mut depth,
                    &mut seen_handles,
                    &mut seen_pool_spans,
                    &mut kept,
                    batch_size,
                    batch_layers,
                    &mut batch_count,
                );
            }
            if c.size.0 >= 1280 && big_clear_log() {
                static N: AtomicU64 = AtomicU64::new(0);
                if N.fetch_add(1, Ordering::Relaxed) < 24 {
                    tracing::info!(why, depth = c.depth, size = ?c.size, format = c.tex.format, frame = crate::frame::current(), "metal: a large clear ran in a bundled pass");
                }
            }
            if batch_count == 0 {
                batch_size = c.size;
                batch_layers = layers;
            }
            seen_handles.push(c.tex.handle);
            if let Some(sp) = c_pool_span {
                seen_pool_spans.push(sp);
            }
            let mut a = c.a;
            if c.depth {
                let has_stencil = format::has_stencil(c.tex.format);
                let d = Attachment { load: if c.flags & 1 != 0 { 1 } else { 0 }, ..a };
                let s = Attachment { load: if c.flags & 2 != 0 { 1 } else { 0 }, ..a };
                depth = Some(((d, c.dval), has_stencil.then_some((s, c.sval))));
            } else {
                a.load = 1;
                colors.push((a, c.color));
            }
            kept.push(c.tex);
            batch_count += 1;
        }
        flush_batch(
            &mut self.current.stream,
            &mut self.current.keep,
            &mut colors,
            &mut depth,
            &mut seen_handles,
            &mut seen_pool_spans,
            &mut kept,
            batch_size,
            batch_layers,
            &mut batch_count,
        );
    }

    fn flush_pending_clears(&mut self, why: &'static str) {
        if self.pending_clears.is_empty() {
            return;
        }
        self.end_pass();
        let pending = std::mem::take(&mut self.pending_clears);
        self.emit_clear_batch(pending, why);
    }

    /// Single-pass staged conflict classifier & flusher for `WINMAC_M4_DEFER_CLEARS=1`.
    /// Counts every `(PendingClear, target)` pair and affected clear exactly once (never double-counted).
    fn flush_conflicting_clears(&mut self, targets: &[ClearTargetKey], why: &'static str, close_open_pass: bool) {
        if self.pending_clears.is_empty() || targets.is_empty() {
            return;
        }
        let mode = crate::mac_switches::m4_defer_clears_heap_mode();
        let n = self.pending_clears.len();
        let mut mask64: u64 = 0;
        let mut mask_vec: Vec<bool> = if n > 64 { vec![false; n] } else { Vec::new() };
        let mut any_flush = false;

        for (i, c) in self.pending_clears.iter().enumerate() {
            let c_res = c.resource as usize;
            let c_handle = c.tex.handle;
            let c_va = c.tex.byte_span();
            let c_heap = c.tex.pool_heap_span();
            let mut max_way = TargetConflictWay::None;
            let mut should_flush = false;
            let mut sample_target: Option<ClearTargetKey> = None;

            for &t in targets {
                let (flush, way) = clear_conflicts_target_staged(
                    mode,
                    c_res,
                    c_handle,
                    c_va,
                    c_heap,
                    t.res,
                    t.handle,
                    t.va_span,
                    t.heap_span,
                );
                if let Some(idx) = way.stat_index() {
                    POOL_CLEAR_PAIR_WAYS[idx].fetch_add(1, Ordering::Relaxed);
                }
                if way > max_way {
                    max_way = way;
                    if way == TargetConflictWay::HeapOnly {
                        sample_target = Some(t);
                    }
                }
                should_flush |= flush;
            }
            if let Some(idx) = max_way.stat_index() {
                POOL_CLEAR_AFFECTED_WAYS[idx].fetch_add(1, Ordering::Relaxed);
            }
            if max_way == TargetConflictWay::HeapOnly
                && let Some(t) = sample_target
                && HEAP_ONLY_DETAIL_SAMPLES.fetch_add(1, Ordering::Relaxed) < 8
            {
                tracing::info!(
                    target: "winmac_gpu::metal",
                    why,
                    mode,
                    c_fmt = c.tex.format,
                    c_size = ?c.size,
                    c_mips = c.tex.mips,
                    c_va = ?c_va,
                    c_heap = ?c_heap,
                    t_fmt = t.fmt,
                    t_size = ?t.dims,
                    t_mips = t.mips,
                    t_va = ?t.va_span,
                    t_heap = ?t.heap_span,
                    "DEFER_CLEARS_HEAP HeapOnly conflict sample"
                );
            }
            if should_flush {
                any_flush = true;
                if n <= 64 {
                    mask64 |= 1u64 << i;
                } else {
                    mask_vec[i] = true;
                }
            }
        }
        if !any_flush {
            return;
        }
        if close_open_pass {
            self.end_pass();
        }
        let mut flushed = Vec::new();
        let mut keep = Vec::new();
        for (i, c) in std::mem::take(&mut self.pending_clears).into_iter().enumerate() {
            let hit = if n <= 64 { (mask64 & (1u64 << i)) != 0 } else { mask_vec[i] };
            if hit {
                flushed.push(c);
            } else {
                keep.push(c);
            }
        }
        self.pending_clears = keep;
        note_defer_clear_stat(3, flushed.len() as u64);
        self.emit_clear_batch(flushed, why);
        // Strictly order the flushed standalone clear pass ahead of subsequent
        // passes/dispatches (deduplicated by `Stream::barrier` if a barrier follows).
        self.current.stream.barrier_own();
    }

    fn flush_clears_for(&mut self, resource: This) {
        if self.pending_clears.is_empty() {
            return;
        }
        if crate::mac_switches::m4_defer_clears() {
            let key = ClearTargetKey::from_resource(resource);
            self.flush_conflicting_clears(&[key], "its resource is used", true);
            return;
        }
        if !self.pending_clears.iter().any(|c| c.resource == resource) {
            return;
        }
        self.end_pass();
        let mut keep = Vec::new();
        let pending = std::mem::take(&mut self.pending_clears);
        for c in pending {
            if c.resource == resource {
                self.emit_clear(c, "its resource is used");
            } else {
                keep.push(c);
            }
        }
        self.pending_clears = keep;
    }

    /// Under `WINMAC_M4_DEFER_CLEARS=1`, flushes every pending clear colliding with any
    /// resource in `resources` as a single bundled batch (`emit_clear_batch`) so multi-MRT
    /// barrier flushes preserve `R13` bundling.
    fn flush_clears_for_any(&mut self, resources: &[This]) {
        if self.pending_clears.is_empty() || resources.is_empty() {
            return;
        }
        if resources.len() == 1 {
            self.flush_clears_for(resources[0]);
            return;
        }
        let targets: Vec<ClearTargetKey> = resources.iter().copied().map(ClearTargetKey::from_resource).collect();
        self.flush_conflicting_clears(&targets, "barrier leaves target", true);
    }

    /// Under `WINMAC_M4_DEFER_CLEARS=1`, flushes any pending clear colliding with a depth-twin
    /// texture bound by the current compute dispatch before `apply_pending_twin_uses()`.
    fn flush_clears_for_pending_twins(&mut self) {
        if self.pending_clears.is_empty() || self.pending_twin_uses.is_empty() {
            return;
        }
        let targets: Vec<ClearTargetKey> = self
            .pending_twin_uses
            .iter()
            .map(|(t, _)| ClearTargetKey::from_tex(0, t))
            .collect();
        self.flush_conflicting_clears(&targets, "compute depth-twin use", false);
    }

    fn zero_discarded_pengvin_uav(&mut self, t: &Arc<MetalTexture>, range: DiscardRange) -> u32 {
        let mip_from = u32::from(range.mip_start).min(t.mips);
        let mip_to = u32::from(range.mip_end).min(t.mips);
        if mip_from >= mip_to {
            return 0;
        }
        // `Stream::clear_uav` opens a compute encoder in `metal-bridge.sh`; close any open render pass first.
        self.end_pass();
        let mut cleared_mips = 0u32;
        for level in mip_from..mip_to {
            let Some(v) = t.view((t.format, crate::metal::texture::kind::TWO, level, 1, 0, 1, 0)) else {
                continue;
            };
            let mip_w = (t.width >> level).max(1);
            let mip_h = (t.height >> level).max(1);
            // `op_mode = 1` = 2D float UAV clear (`base = 1, type_off = 0`).
            self.current.stream.clear_uav(
                1,
                v.handle,
                0,
                u64::from(mip_w) | (u64::from(mip_h) << 32),
                1,
                [0; 4],
            );
            cleared_mips += 1;
        }
        if cleared_mips > 0 {
            self.current.keep.push(t.clone());
            self.current.stream.barrier_own();
        }
        cleared_mips
    }

    fn handle_pengvin_uav_discards(&mut self, ranges: &[DiscardRange], via_barrier: bool) {
        if ranges.is_empty() {
            return;
        }
        let diag_on = crate::mac_switches::alias_uav_discard_diag();
        let zero_mask = crate::mac_switches::alias_uav_discard_zero();
        if !diag_on && zero_mask == 0 {
            return;
        }
        for &range in ranges {
            let Some(t) = crate::metal::texture::texture(range.resource as This) else {
                continue;
            };
            let Some((class, heap_span)) = classify_pengvin_pool_uav(&t) else {
                continue;
            };
            let cidx = class.idx();
            UAV_DISCARD_SEEN[cidx].fetch_add(1, Ordering::Relaxed);
            let mip_from = u32::from(range.mip_start).min(t.mips).min(8);
            let mip_to = u32::from(range.mip_end).min(t.mips).min(8);
            if mip_from >= mip_to {
                continue;
            }
            let mut mip_mask = 0u8;
            for lvl in mip_from..mip_to {
                mip_mask |= 1u8 << lvl;
            }
            let do_zero = (zero_mask & (class as u8)) != 0;
            if do_zero {
                let cleared = self.zero_discarded_pengvin_uav(&t, range);
                if cleared > 0 {
                    UAV_DISCARD_ZEROED_CALLS[cidx].fetch_add(1, Ordering::Relaxed);
                    UAV_DISCARD_ZEROED_MIPS[cidx].fetch_add(u64::from(cleared), Ordering::Relaxed);
                    if diag_on {
                        UAV_DISCARD_SEQ[0].fetch_add(1, Ordering::Relaxed);
                    }
                }
                continue;
            }
            if diag_on {
                self.pending_uav_discards.retain(|e| e.resource != range.resource && e.handle != t.handle);
                if self.pending_uav_discards.len() >= 32 {
                    let evicted = self.pending_uav_discards.remove(0);
                    if !evicted.uav_written {
                        UAV_DISCARD_SEQ[4].fetch_add(1, Ordering::Relaxed);
                    }
                }
                self.pending_uav_discards.push(TrackedUavDiscard {
                    resource: range.resource,
                    handle: t.handle,
                    class,
                    dims: (t.width, t.height),
                    mips: t.mips.min(255) as u8,
                    discarded_mip_mask: mip_mask,
                    cleared_mip_mask: 0,
                    uav_written: false,
                    heap_span,
                    via_barrier,
                });
            }
        }
    }

    fn note_uav_discard_cleared(&mut self, resource: usize, handle: Handle, mip_mask: u8) {
        if self.pending_uav_discards.is_empty() || mip_mask == 0 {
            return;
        }
        self.pending_uav_discards.retain_mut(|e| {
            let matches = (resource != 0 && e.resource == resource) || (handle != 0 && e.handle == handle);
            if !matches {
                return true;
            }
            if e.uav_written {
                UAV_DISCARD_SEQ[3].fetch_add(1, Ordering::Relaxed);
                return false;
            }
            e.cleared_mip_mask |= mip_mask;
            if (e.cleared_mip_mask & e.discarded_mip_mask) == e.discarded_mip_mask {
                UAV_DISCARD_SEQ[0].fetch_add(1, Ordering::Relaxed);
                return false;
            }
            true
        });
    }

    fn note_uav_discard_table_use(&mut self, at: u64, shader_hash: &str, stage: Visibility) {
        if self.pending_uav_discards.is_empty() {
            return;
        }
        let Some(view) = crate::descriptor::view(at) else {
            return;
        };
        match &*view {
            crate::descriptor::View::Shader(res, desc) => {
                let res = *res;
                let read_mask = match desc {
                    Some(d) if d[1] == 4 => {
                        let first = d[2].min(8);
                        let count = if d[3] == u32::MAX || d[3] == 0 { 8 } else { d[3].min(8) };
                        let end = first.saturating_add(count).min(8);
                        let mut m = 0u8;
                        for lvl in first..end {
                            m |= 1u8 << lvl;
                        }
                        m
                    }
                    _ => u8::MAX,
                };
                self.pending_uav_discards.retain(|e| {
                    if e.resource != res {
                        return true;
                    }
                    let unwritten = read_mask & e.discarded_mip_mask & !e.cleared_mip_mask;
                    if unwritten != 0 {
                        UAV_DISCARD_SEQ[2].fetch_add(1, Ordering::Relaxed);
                        if UAV_DISCARD_LOG_SAMPLES.fetch_add(1, Ordering::Relaxed) < 16 {
                            tracing::info!(
                                target: "winmac_gpu::metal",
                                class = e.class.name(),
                                shader = shader_hash,
                                stage = ?stage,
                                dims = ?e.dims,
                                mips = e.mips,
                                heap_span = ?e.heap_span,
                                unwritten_mask = format_args!("{unwritten:#04x}"),
                                uav_written_before = e.uav_written,
                                via_barrier = e.via_barrier,
                                "ALIAS_UAV_DISCARD_DIAG: SRV read on unwritten discarded pool UAV"
                            );
                        }
                        return false;
                    }
                    true
                });
            }
            crate::descriptor::View::Unordered(res, _, desc) => {
                let res = *res;
                let bound_mip = desc.map_or(0, |d| d[2]);
                for e in &mut self.pending_uav_discards {
                    if e.resource == res && !e.uav_written {
                        e.uav_written = true;
                        UAV_DISCARD_SEQ[1].fetch_add(1, Ordering::Relaxed);
                        if UAV_DISCARD_LOG_SAMPLES.fetch_add(1, Ordering::Relaxed) < 16 {
                            tracing::info!(
                                target: "winmac_gpu::metal",
                                class = e.class.name(),
                                shader = shader_hash,
                                stage = ?stage,
                                dims = ?e.dims,
                                mips = e.mips,
                                bound_mip,
                                discarded_mask = format_args!("{:#04x}", e.discarded_mip_mask),
                                via_barrier = e.via_barrier,
                                "ALIAS_UAV_DISCARD_DIAG: UAV write first after discard"
                            );
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn close_with(&mut self, uploads: Vec<Arc<super::Upload>>) {
        self.flush_counts();
        self.flush_pending_clears("close_with");
        self.end_pass();
        self.last_pass_stores.clear();
        self.discarded_targets.clear();
        if !self.pending_uav_discards.is_empty() {
            for e in self.pending_uav_discards.drain(..) {
                if !e.uav_written {
                    UAV_DISCARD_SEQ[4].fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        self.drain_scope_state = 0;
        if !self.texback_targets.is_empty() {
            self.current.stream.barrier_own();
            for target in self.texback_targets.drain(..) {
                if let Some((back, tex)) = crate::texback::record_metal(&mut self.current.stream, target) {
                    self.current.texbacks.push(back);
                    self.current.keep.push(tex);
                }
            }
            self.current.stream.barrier_own();
        }
        self.wrap_cache = [None; 8];
        self.root_cache = [None; 16];
        self.root_rows.forget();
        self.lean.flush();
        self.cache_epoch = 0;
        let mut segment = std::mem::take(&mut self.current);
        segment.twin_uses = self.twin_uses.drain().map(|(_, u)| u).collect();
        segment.uploads = uploads;
        segment.stream.sealed();
        let next = crate::metal::stream::room::closed(std::mem::take(&mut self.room[0]), &segment.stream);
        if self.done.is_empty() {
            self.room[1] = next;
        }
        self.done.push(Arc::new(segment));
    }

    /// The list is reset: a new recording, with the scratch buffers of the last one.
    fn again(&mut self, pipeline: usize) {
        let arg_buf = std::mem::take(&mut self.arg_buf);
        let stage_args = std::mem::take(&mut self.stage_args);
        let mut arg_places = std::mem::take(&mut self.arg_places);
        arg_places.clear();
        let room = self.room[1];
        *self = Recording { pipeline, arg_buf, arg_places, stage_args, room: [room, room], ..Default::default() };
        self.current.stream = Stream::with_room(room);
    }

    /// Tracks a use of depth/stencil texture `t` on `side` (`DEPTH` or `TWIN`),
    /// recording an intra-segment sync when an earlier write in this segment
    /// left the other side newer.
    fn use_depth_twin(&mut self, t: &Arc<MetalTexture>, side: u8, writes: bool) {
        use crate::metal::texture::{BOTH, DEPTH, TWIN};
        if !format::has_depth(t.format) {
            return;
        }
        if crate::mac_switches::depth_twin_diag() && side == TWIN && writes {
            crate::metal::texture::note_depth_twin_diag(t, 0);
        }
        let key = Arc::as_ptr(t) as usize;
        let copy = match self.twin_uses.entry(key) {
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(TwinUse { depth: t.clone(), first: side, late: None, last: writes.then_some(side) });
                None
            }
            std::collections::hash_map::Entry::Occupied(mut e) => {
                let u = e.get_mut();
                let current = match u.last {
                    None => u.first == side,
                    Some(newer) => newer == BOTH || newer == side,
                };
                let mut copy = (!current).then_some(side == DEPTH);
                if copy.is_some() && u.last.is_none() {
                    u.late = u.late.or(Some(side));
                    copy = None;
                }
                if copy.is_some() {
                    u.last = Some(BOTH);
                }
                if writes {
                    u.last = Some(side);
                }
                copy
            }
        };
        if let Some(to_depth) = copy {
            self.end_pass();
            self.last_pass_stores.clear();
            if to_depth {
                self.invalidate_discard_handle(0, t.handle);
            }
            if t.record_twin_sync(to_depth, &mut self.current.stream) {
                if crate::mac_switches::depth_twin_diag() {
                    crate::metal::texture::note_depth_twin_diag(t, if to_depth { 2 } else { 3 });
                }
                self.current.keep.push(t.clone());
            }
        }
    }

    fn note_discard_with_handle(&mut self, range: DiscardRange, handle: Handle) {
        if range.planes == 0 || range.mip_start >= range.mip_end || range.slice_start >= range.slice_end {
            return;
        }
        // Only patch a prior pass's store action when no render pass is currently open.
        if self.pass.is_none() {
            self.try_store_dont_care_range(range, handle);
        }
        if let Some(existing) = self.discarded_targets.iter_mut().find(|d| {
            d.handle == handle
                && d.mip_start == range.mip_start
                && d.mip_end == range.mip_end
                && d.slice_start == range.slice_start
                && d.slice_end == range.slice_end
        }) {
            existing.planes |= range.planes;
            return;
        }
        if self.discarded_targets.len() >= 64 {
            self.discarded_targets.remove(0);
        }
        self.discarded_targets.push(DiscardedTarget {
            resource: range.resource,
            handle,
            mip_start: range.mip_start,
            mip_end: range.mip_end,
            slice_start: range.slice_start,
            slice_end: range.slice_end,
            planes: range.planes,
        });
    }

    fn note_discard(&mut self, range: DiscardRange) {
        let Some(handle) = crate::metal::texture::texture(range.resource as This).map(|t| t.handle) else {
            return;
        };
        self.note_discard_with_handle(range, handle);
    }

    /// Consumes a discard covering `(handle, level, slice..slice+slice_count, plane_bit)`.
    /// Returns `true` iff the entire requested subresource range and plane were discarded.
    fn consume_discard(&mut self, handle: Handle, level: u16, slice: u16, slice_count: u32, plane_bit: u8) -> bool {
        let slice_end = u32::from(slice).saturating_add(slice_count.max(1)).min(u32::from(u16::MAX)) as u16;
        let mut matched = false;
        self.discarded_targets.retain_mut(|d| {
            if d.handle != handle {
                return true;
            }
            let mip_overlap = level >= d.mip_start && level < d.mip_end;
            let slice_overlap = slice < d.slice_end && slice_end > d.slice_start;
            if !mip_overlap || !slice_overlap || (d.planes & plane_bit) == 0 {
                return true;
            }
            if slice >= d.slice_start && slice_end <= d.slice_end {
                matched = true;
            }
            // Clear the consumed plane bit so a subsequent pass without a new discard
            // always falls back to MTLLoadActionLoad.
            d.planes &= !plane_bit;
            d.planes != 0
        });
        matched
    }

    fn invalidate_discard_handle(&mut self, resource: usize, handle: Handle) {
        self.discarded_targets.retain(|d| {
            (resource == 0 || d.resource != resource) && (handle == 0 || d.handle != handle)
        });
    }

    fn invalidate_discard_resource(&mut self, resource: This) {
        let res = resource as usize;
        let handle = crate::metal::texture::texture(resource).map_or(0, |t| t.handle);
        self.invalidate_discard_handle(res, handle);
    }

    fn invalidate_discard_subresource(
        &mut self,
        resource: usize,
        handle: Handle,
        level: u16,
        slice: u16,
        slice_count: u32,
        planes: u8,
    ) {
        let slice_end = u32::from(slice).saturating_add(slice_count.max(1)).min(u32::from(u16::MAX)) as u16;
        self.discarded_targets.retain_mut(|d| {
            let same = (resource != 0 && d.resource == resource) || (handle != 0 && d.handle == handle);
            if !same {
                return true;
            }
            let mip_overlap = level >= d.mip_start && level < d.mip_end;
            let slice_overlap = slice < d.slice_end && slice_end > d.slice_start;
            if mip_overlap && slice_overlap {
                d.planes &= !planes;
            }
            d.planes != 0
        });
    }

    fn try_store_dont_care_range(&mut self, range: DiscardRange, handle: Handle) {
        if self.last_pass_stores.is_empty() || self.pass.is_some() {
            return;
        }
        let mut patched = 0usize;
        self.last_pass_stores.retain(|rec| {
            let same = (range.resource != 0 && rec.resource == range.resource) || (handle != 0 && rec.handle == handle);
            if !same || (range.planes & rec.plane_bit) == 0 {
                return true;
            }
            let rec_slice_end = u32::from(rec.slice).saturating_add(rec.slice_count.max(1)).min(u32::from(u16::MAX)) as u16;
            let covers_mip = rec.level >= range.mip_start && rec.level < range.mip_end;
            let covers_slice = rec.slice >= range.slice_start && rec_slice_end <= range.slice_end;
            if covers_mip && covers_slice {
                if self.current.stream.set_pass_store_dont_care(rec.action_word_idx) {
                    patched += 1;
                }
                return false;
            }
            true
        });
        for _ in 0..patched {
            note_tbdr_stat(1);
        }
    }

    /// Applies depth/stencil descriptor uses collected by `arguments()`.
    fn apply_pending_twin_uses(&mut self) {
        use crate::metal::texture::{DEPTH, TWIN};
        let pending = std::mem::take(&mut self.pending_twin_uses);
        for (t, uav) in pending {
            let side = if uav { TWIN } else { DEPTH };
            self.use_depth_twin(&t, side, uav);
        }
    }

    /// The view and sampler heaps' Metal twins; with no view heap bound,
    /// ours (for title memory).
    #[inline]
    fn heap_handles(&self) -> (Handle, Handle) {
        let views = self.view_twin().map_or(0, |t| t.handle());
        let samplers = self.heap_spans[1]
            .map(|(_, _, _, t)| t.handle())
            .or_else(|| (self.heaps[1] != 0).then(|| crate::descriptor::heap(self.heaps[1] as This).metal().map(|t| t.handle())).flatten())
            .unwrap_or(0);
        (views, samplers)
    }

    /// The bound view heap's Metal twin, else ours.
    #[inline]
    fn view_twin(&self) -> Option<&'static crate::descriptor::metal::MetalHeap> {
        if let Some((_, _, _, t)) = self.heap_spans[0] {
            return Some(t);
        }
        match self.heaps[0] {
            0 => crate::descriptor::metal::own(),
            h => crate::descriptor::heap(h as This).metal(),
        }
    }

    /// The bound heap holding `handle`: its start, and which.
    fn heap_of(&self, handle: u64) -> Option<(u64, usize)> {
        for (i, span) in self.heap_spans.iter().enumerate() {
            if let Some((start, end, _, _)) = *span
                && handle >= start
                && handle < end
            {
                return Some((start, i));
            }
        }
        self.heaps.iter().enumerate().filter(|(_, h)| **h != 0).find_map(|(i, &h)| {
            let heap = crate::descriptor::heap(h as This);
            heap.index(handle).map(|_| (heap.start, i))
        })
    }

    /// [`Recording::arguments_into`] by going through the pipeline's root
    /// parameters and the shader's words and resources.
    fn arguments_walked(
        &mut self,
        p: &crate::pipeline::metal::MetalPipeline,
        stage: usize,
        compute: bool,
        out: &mut Vec<u8>,
        arg_fixes: &mut ArgFixes,
    ) -> bool {
        use crate::metal::stream::ArgFix;
        out.clear();
        arg_fixes.clear();
        let (shader, visibility) = &p.stages[stage];
        let Some(translated) = shader.translated() else { return false };
        let t = &translated.host;
        // `WINMAC_METAL_RT=only`: a program that walks the console's structures, with no replacement taken (a
        // replacement that traces declares its structure slots), has nothing to walk: dropped and counted.
        if compute && crate::mac_switches::metal_rt_only() && p.walks_rt && !t.root_srvs.iter().any(|s| crate::shader_replace::structure_view(t, *s).is_some()) {
            crate::metal::rt::walk_dropped(&shader.hash);
            return false;
        }
        let binding = &p.layout.stages[stage];
        let roots_i = usize::from(compute);
        if out.capacity() < 192 {
            out.reserve(192 - out.len());
        }
        let seen = |v: Visibility| v == *visibility || v == Visibility::All;
        for (index, param) in p.layout.root.params.iter().enumerate() {
            // Each stage's container carries `layout.root.for_stage(*visibility)`,
            // so its top-level argument buffer holds only parameters visible to
            // this stage (or all stages), in order from offset 0.
            if !seen(param.visibility) {
                continue;
            }
            let index = index as u32;
            match param.kind {
                ParamKind::Constants { dwords } => {
                    let base = out.len();
                    let values = append_constants(out, dwords);
                    if binding.user_data.is_some_and(|(at, _)| at == index) {
                        self.arg_places.clear();
                        for u in &t.user_data {
                            let root_addr = if u.root == RootType::Descriptor
                                && matches!(
                                    u.dword,
                                    winmac_shader::emit::ROOT_SRV_VIEW
                                        | winmac_shader::emit::ROOT_UAV_VIEW
                                        | winmac_shader::emit::ROOT_VIEW_OFFSET
                                )
                                && let Some(Root::View(address)) = self.roots[roots_i].get(usize::from(u.slot))
                                && *address != 0
                            {
                                Some(*address)
                            } else {
                                None
                            };
                            let cached_place = if let Some(address) = root_addr {
                                if let Some(&(_, p)) = self
                                    .arg_places
                                    .iter()
                                    .find(|&&(a, _)| a == address)
                                {
                                    Some(p)
                                } else {
                                    crate::metal::pages::name_holding(address, 1);
                                    let p = self.translate_root_view_cached(address);
                                    self.arg_places.push((address, p));
                                    Some(p)
                                }
                            } else {
                                None
                            };
                            let value = match cached_place {
                                Some(place) => self.root_view_value(u.dword, root_addr.unwrap_or(0), place),
                                None => self.user_value(compute, u.slot, u.root, u.dword),
                            };
                            if let Some(v) = values.get_mut(u.index as usize) {
                                let Some(val) = value else { return false };
                                *v = val.to_le_bytes();
                                if let Some(address) = root_addr {
                                    let byte = base + u.index as usize * 4;
                                    if u.dword == winmac_shader::emit::ROOT_VIEW_OFFSET {
                                        arg_fixes.push(ArgFix::WrapOffset { byte, va: address });
                                    } else if u.dword == winmac_shader::emit::ROOT_SRV_VIEW
                                        || u.dword == winmac_shader::emit::ROOT_UAV_VIEW
                                    {
                                        if let Some(first) = self.view_twin().and_then(|tw| tw.pair_first()) {
                                            arg_fixes.push(ArgFix::PairIndex {
                                                byte,
                                                va: address,
                                                first,
                                                uav: u.dword == winmac_shader::emit::ROOT_UAV_VIEW,
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                _ => {
                    let title_slot = binding
                        .root_cbvs
                        .iter()
                        .chain(&binding.root_srvs)
                        .chain(&binding.root_uavs)
                        .find(|(_, at)| *at == index)
                        .map(|(slot, _)| *slot);
                    // The view-stride table (root SRV t255): the view heap
                    // twin's, as the D3D12 path binds its host heap's.
                    let strides = matches!(param.kind, ParamKind::Srv) && title_slot == Some(winmac_shader::emit::VIEW_STRIDES);
                    // A replacement shader's table lists and shifts (root SRVs t252 and t253,
                    // `crate::shader_replace`): the fixed buffers, dword i holding i, and zeros.
                    let lists = match title_slot {
                        Some(crate::shader_replace::SLOT_TABLES) if matches!(param.kind, ParamKind::Srv) => {
                            Some(crate::shader_replace::lists().map_or(0, |l| l.0))
                        }
                        Some(crate::shader_replace::SLOT_SHIFTS) if matches!(param.kind, ParamKind::Srv) => {
                            Some(crate::shader_replace::lists().map_or(0, |l| l.1))
                        }
                        _ => None,
                    };
                    // A replacement's structure slot (root SRVs t248 to t251): the header of the Metal top
                    // level built at the address the title's structure view names (`crate::metal::rt::traced`).
                    // And its positions' views (root UAVs u248 to u251: that top level's instance array; u254: the
                    // positions' pool; u252: the ray counters).
                    let positions = title_slot.filter(|_| matches!(param.kind, ParamKind::Uav)).and_then(|s| crate::shader_replace::positions_view(t, s));
                    let traced_view = match positions {
                        Some(crate::shader_replace::Positions::Instances(slot, dword)) => Some((slot, dword)),
                        Some(_) => None,
                        None => title_slot.filter(|_| matches!(param.kind, ParamKind::Srv)).and_then(|s| crate::shader_replace::structure_view(t, s)),
                    };
                    let structure = match traced_view {
                        Some((slot, dword)) => {
                            let s_k = title_slot.map_or(0, |s| s - crate::shader_replace::SLOT_RTAS);
                            let title = match self.roots[roots_i].get(usize::from(slot)) {
                                Some(&Root::Table(table)) => crate::descriptor::view(table + u64::from(dword) * 4)
                                    .as_deref()
                                    .and_then(crate::descriptor::host::structure_location),
                                _ => None,
                            };
                            let Some((header, array, kept)) = crate::metal::rt::traced(title, s_k) else { return false };
                            self.current.structures.extend(kept);
                            Some(if positions.is_some() { array } else { header })
                        }
                        None => match positions {
                            Some(crate::shader_replace::Positions::Pool) => Some(crate::metal::rt::positions_views().map_or(0, |v| v.0)),
                            Some(crate::shader_replace::Positions::Counts) => Some(crate::metal::rt::positions_views().map_or(0, |v| v.1)),
                            _ => None,
                        },
                    };
                    let mut fix = None;
                    let slot_addr = title_slot.map(|s| match self.roots[roots_i].get(usize::from(s)) {
                        Some(Root::View(a)) => Some(*a),
                        _ => None,
                    });
                    let gpu = match slot_addr {
                        _ if strides => self.view_twin().and_then(|t| t.strides()).unwrap_or(0),
                        _ if lists.is_some() => lists.unwrap_or(0),
                        _ if structure.is_some() => structure.unwrap_or(0),
                        Some(Some(address)) if address != 0 => {
                            let fallback: u64 = if matches!(param.kind, ParamKind::Cbv) { 1 << 16 } else { 1 << 20 };
                            let cap: u64 = if matches!(param.kind, ParamKind::Cbv) { 1 << 16 } else { 256 << 20 };
                            let len = crate::shadow::buffer_holding(address, 1)
                                .map_or(fallback, |(start, len)| (start + len - address).clamp(4, cap));
                            crate::metal::pages::name_holding(address, len);
                            // Resolved again at submission (below, `fix`).
                            fix = Some((address, len));
                            match self.translate_cached(address, len) {
                                Some(p) => {
                                    if (p.left as u64) < len {
                                        root_view_note(&shader.hash, 1, address, len, p.left as u64);
                                    }
                                    p.gpu
                                }
                                None => {
                                    root_view_note(&shader.hash, 0, address, len, 0);
                                    crate::metal::pages::no_memory(matches!(param.kind, ParamKind::Uav)).unwrap_or(0)
                                }
                            }
                        }
                        // A null root view (address 0, or never set): ours,
                        // as above, rather than GPU address 0.
                        Some(_) => {
                            root_view_note(&shader.hash, 2, 0, 0, 0);
                            crate::metal::pages::no_memory(matches!(param.kind, ParamKind::Uav)).unwrap_or(0)
                        }
                        // Title memory: the page table, the written-pages
                        // bitmap and the view addresses (`crate::metal::pages`).
                        None => {
                            let memory = self.view_twin().and_then(|t| t.memory());
                            let ours = if binding.memory == Some(index) {
                                memory.map(|(table, _)| table)
                            } else if binding.memory_dirty == Some(index) {
                                crate::metal::pages::bitmap()
                            } else if binding.view_addresses == Some(index) {
                                memory.map(|(_, addresses)| addresses)
                            } else if p.layout.marks.is_some_and(|(marks, _)| marks == index) {
                                self.view_twin().and_then(|t| t.marks())
                            } else if p.layout.marks.is_some_and(|(_, writes)| writes == index) {
                                crate::metal::pages::view_writes()
                            } else {
                                None
                            };
                            ours.unwrap_or(0)
                        }
                    };
                    // 8-byte entries at 8-byte offsets, as the converter
                    // lays them out after an odd count of constants.
                    out.resize(out.len().next_multiple_of(8), 0);
                    if let Some((va, len)) = fix {
                        arg_fixes.push(ArgFix::Gpu { byte: out.len(), va, len, uav: matches!(param.kind, ParamKind::Uav) });
                    }
                    out.extend(gpu.to_le_bytes());
                }
            }
        }
        // The stage's static samplers' table, after its parameters
        // (`descriptor::metal::static_sampler_table`).
        if p.layout.root.samplers.iter().any(|s| seen(s.visibility)) {
            out.resize(out.len().next_multiple_of(8), 0);
            out.extend(p.static_samplers.get(stage).copied().unwrap_or(0).to_le_bytes());
        }
        self.tables_into(p, stage, compute, None);
        // `WINMAC_METAL_VIEW_BYTES=<hash>:<root parameter>:<byte offset>` (a diagnostic): what a program's buffer
        // view holds in title memory.
        if let Some((slot, offset)) = view_bytes_of(&shader.hash)
            && let Some(&Root::Table(table)) = self.roots[roots_i].get(usize::from(slot))
            && let Some(view) = crate::descriptor::view(table + offset)
            && let Some((at, len)) = crate::descriptor::host::buffer_range(&view)
        {
            let mut bytes = vec![0u8; len.min(16 << 20) as usize];
            if crate::host::read_into(at as *const u8, &mut bytes) {
                let mut counts = [0u64; 256];
                for b in &bytes {
                    counts[usize::from(*b)] += 1;
                }
                let mut most: Vec<(u64, usize)> = counts.iter().copied().zip(0..).filter(|c| c.0 > 0).collect();
                most.sort_by(|a, b| b.cmp(a));
                let text: Vec<String> = most.iter().take(6).map(|(n, v)| format!("{v:#04x} x {n}")).collect();
                // `WINMAC_METAL_VIEW_BYTES_FILE=<path>`: the bytes as they are now, written over each time.
                if let Ok(path) = std::env::var("WINMAC_METAL_VIEW_BYTES_FILE") {
                    let _ = std::fs::write(path, &bytes);
                }
                tracing::info!(hash = %shader.hash, "view bytes: {len} bytes at {at:#x}, the byte values most seen: {}", text.join(", "));
            }
        }
        // A replaced program (`WINMAC_SHADER_REPLACE`): the views its tables hold, said once.
        if t.root_srvs.contains(&crate::shader_replace::SLOT_TABLES) && crate::shader_replace::logs_views(&shader.hash) {
            let views: Vec<String> = translated
                .used
                .iter()
                .filter(|u| u.root == RootType::Table)
                .filter_map(|u| {
                    let Some(&Root::Table(handle)) = self.roots[roots_i].get(usize::from(u.slot)) else { return None };
                    let (start, _, step, twin) = self.heap_spans.into_iter().flatten().find(|s| handle >= s.0 && handle < s.1)?;
                    let index = ((handle + u64::from(u.table_offset_dwords) * 4 - start) / step) as usize;
                    let (entry, stride) = twin.peek(index)?;
                    Some(format!(
                        "{}+{:#x}:{:?} slot {index} stride {stride:#x} buffer {} typed {} bytes {}",
                        u.slot,
                        u.table_offset_dwords * 4,
                        u.kind,
                        entry.gpu != 0,
                        entry.view != 0,
                        entry.metadata & 0xffff_ffff
                    ))
                })
                .collect();
            tracing::info!(
                hash = %shader.hash,
                views = %views.join("; "),
                "shader replacement views: root parameter+byte offset:kind, the twin's slot, its view-stride dword (bit 31: an integer format) and entry, at the program's 64th bind"
            );
        }
        true
    }

    /// The slots of the tables the stage reads, one by one.
    fn tables_walked(&mut self, translated: &crate::pipeline::Translated, hash: &str, visibility: Visibility, compute: bool) {
        let roots_i = usize::from(compute);
        // Each table the stage reads: batch-mirror any newly written slots
        // (sharing one `BUILDING` read lock, `WrapCacheGuard`, stripe lock,
        // `VIEWS` read lock, and `USES` update) and record depth-twin uses.
        let mut last_slot: Option<(u8, u64, u64, u64, u64, &'static crate::descriptor::metal::MetalHeap)> = None;
        // mac (`WINMAC_SLOT_LATE`): slots of buffer views are the submission's.
        let late = crate::descriptor::metal::late();
        let mut dirty_twin: Option<&'static crate::descriptor::metal::MetalHeap> = None;
        let mut dirty_stack = [(0u32, 0u64); 32];
        let mut dirty_len = 0usize;
        let mut dirty_heap: Vec<(u32, u64)> = Vec::new();
        for u in translated.used.iter().filter(|u| u.root == RootType::Table) {
            let resolved = match last_slot {
                Some((s, handle, start, end, step, twin)) if s == u.slot => Some((handle, start, end, step, twin)),
                _ => {
                    let found = self.roots[roots_i].get(usize::from(u.slot)).and_then(|r| {
                        let Root::Table(handle) = *r else { return None };
                        for span in self.heap_spans.into_iter().flatten() {
                            if handle >= span.0 && handle < span.1 {
                                return Some((handle, span.0, span.1, span.2, span.3));
                            }
                        }
                        None
                    });
                    if let Some((h, st, en, sp, tw)) = found {
                        last_slot = Some((u.slot, h, st, en, sp, tw));
                    }
                    found
                }
            };
            if let Some((handle, start, end, step, twin)) = resolved {
                let at = handle + u64::from(u.table_offset_dwords) * 4;
                if at >= start && at < end {
                    if !self.pending_uav_discards.is_empty() {
                        self.note_uav_discard_table_use(at, hash, visibility);
                    }
                    let index = ((at - start) / step) as u32;
                    if twin.left(late, start, index, at) {
                        continue;
                    }
                    if twin.needs_mirror(index, at) {
                        if dirty_twin.is_some_and(|dt| !std::ptr::eq(dt, twin)) {
                            let prev = dirty_twin.unwrap();
                            if !dirty_heap.is_empty() {
                                prev.sync_indices(&mut dirty_heap);
                                for &(idx, _) in &dirty_heap {
                                    if let Some(dt) = prev.depth_at(idx) {
                                        self.pending_twin_uses.push(dt);
                                    }
                                    if let Some(res) = prev.texback_at(idx) {
                                        self.note_texback(res);
                                    }
                                }
                                dirty_heap.clear();
                            } else {
                                prev.sync_indices(&mut dirty_stack[..dirty_len]);
                                for &(idx, _) in &dirty_stack[..dirty_len] {
                                    if let Some(dt) = prev.depth_at(idx) {
                                        self.pending_twin_uses.push(dt);
                                    }
                                    if let Some(res) = prev.texback_at(idx) {
                                        self.note_texback(res);
                                    }
                                }
                            }
                            dirty_len = 0;
                        }
                        dirty_twin = Some(twin);
                        if !dirty_heap.is_empty() {
                            dirty_heap.push((index, at));
                        } else if dirty_len < dirty_stack.len() {
                            dirty_stack[dirty_len] = (index, at);
                            dirty_len += 1;
                        } else {
                            dirty_heap.extend_from_slice(&dirty_stack);
                            dirty_heap.push((index, at));
                        }
                    } else {
                        if let Some(dt) = twin.depth_at(index) {
                            self.pending_twin_uses.push(dt);
                        }
                        if let Some(res) = twin.texback_at(index) {
                            self.note_texback(res);
                        }
                    }
                }
            }
        }
        if let Some(twin) = dirty_twin {
            if !dirty_heap.is_empty() {
                twin.sync_indices(&mut dirty_heap);
                for &(idx, _) in &dirty_heap {
                    if let Some(dt) = twin.depth_at(idx) {
                        self.pending_twin_uses.push(dt);
                    }
                    if let Some(res) = twin.texback_at(idx) {
                        self.note_texback(res);
                    }
                }
            } else if dirty_len > 0 {
                twin.sync_indices(&mut dirty_stack[..dirty_len]);
                for &(idx, _) in &dirty_stack[..dirty_len] {
                    if let Some(dt) = twin.depth_at(idx) {
                        self.pending_twin_uses.push(dt);
                    }
                    if let Some(res) = twin.texback_at(idx) {
                        self.note_texback(res);
                    }
                }
            }
        }
    }

    /// `address`: the root view, which is at `place`.
    fn root_view_value(&self, dword: u32, address: u64, place: Option<crate::metal::memory::Place>) -> Option<u32> {
        if dword == winmac_shader::emit::ROOT_VIEW_OFFSET {
            return Some(place.map_or(0, |p| p.wrap_offset as u32));
        }
        let uav = u32::from(dword == winmac_shader::emit::ROOT_UAV_VIEW);
        if let Some(p) = &place {
            crate::metal::memory::mark_root_view(address, p.gpu, Use::root(uav != 0));
        }
        Some(self.view_twin().and_then(|t| t.pair_index(place.and_then(|p| p.id))).map_or(0, |index| index + uav))
    }

    /// A user-data dword as the D3D12 path computes it (`draw::State::user_value`).
    fn user_value(&mut self, compute: bool, slot: u8, root: RootType, dword: u32) -> Option<u32> {
        let roots_i = usize::from(compute);
        Some(match (self.roots[roots_i].get(usize::from(slot)), root) {
            (_, RootType::Other(winmac_shader::emit::USER_DISPATCH_THREADS)) => {
                self.thread_counts.get(dword as usize).copied().unwrap_or(0)
            }
            // mac: the host's frame time, as f32 bits (`crate::exposure_rate`).
            (_, RootType::Other(winmac_shader::emit::USER_FRAME_SECONDS)) => crate::exposure_rate::step_bits(),
            // A replacement shader's host-computed words, by the reference numbering
            // (`crate::shader_replace::REPLACE_TAG`): the first group of a dispatch in parts, 0.
            (_, RootType::Other(kind)) if crate::shader_replace::host_word(kind).is_some() => {
                crate::shader_replace::host_word(kind).unwrap_or(0)
            }
            // A root view the shader reads through the heap
            // (`winmac_shader::emit`, "Root SRVs and root UAVs"): the raw
            // view of the wrap (or contiguous multi-wrap span) holding the
            // root address, which the view heap's twin keeps in its pairs,
            // and the address's offset in it. No wrap holds it: the null pair,
            // which reads 0.
            (Some(Root::View(address)), RootType::Descriptor)
                if dword == winmac_shader::emit::ROOT_SRV_VIEW
                    || dword == winmac_shader::emit::ROOT_UAV_VIEW
                    || dword == winmac_shader::emit::ROOT_VIEW_OFFSET =>
            {
                let address = *address;
                if address != 0 {
                    crate::metal::pages::name_holding(address, 1);
                }
                let place = (address != 0).then(|| self.translate_root_view_cached(address)).flatten();
                return self.root_view_value(dword, address, place);
            }
            (Some(Root::View(address)), RootType::Descriptor) if dword < 2 => {
                // The shader reads title memory there through the page table:
                // named, as the D3D12 path makes sure a copy holds it.
                if dword == 0 && *address != 0 {
                    crate::metal::pages::name_holding(*address, 1);
                }
                (address >> (32 * dword)) as u32
            }
            (Some(Root::Table(handle)), RootType::Table) => {
                self.heap_of(*handle).map_or(0, |(start, _)| (handle - start) as u32)
            }
            (Some(Root::Constants(c)), RootType::Constants) => c.get(dword as usize).copied().unwrap_or(0),
            _ => 0,
        })
    }

    /// Frame generation makes its pictures of the world alone: ahead of this list's first blended draw on the
    /// picture the window shows, the bridge is told to keep it as it is (`crate::metal::world`).
    fn keep_world(&mut self) {
        let Some(resource) = self.colors.first().copied().flatten().map(|r| r.resource) else {
            return;
        };
        if self.world_kept == resource as usize || !crate::metal::world::shown(resource as usize) {
            return;
        }
        let Some(t) = crate::metal::texture::texture(resource) else {
            return;
        };
        self.world_kept = resource as usize;
        self.flush_clears_for(resource);
        self.end_pass();
        self.last_pass_stores.clear();
        // The title knows nothing of this copy: behind all that drew the picture, ahead of all that draws on it.
        self.current.stream.barrier();
        self.current.stream.keep_world(t.handle);
        self.current.stream.barrier();
        self.current.keep.push(t);
    }

    /// Opens the render pass the targets need, unless it is open.
    #[inline]
    fn pass(&mut self) -> bool {
        let mode = lean::mode();
        if mode == lean::Lean::Off {
            return self.pass_looked();
        }
        if self.pass_stands {
            self.lean.stood += 1;
            if !self.lean.probes(mode) {
                return true;
            }
            self.pass_checked();
        }
        self.lean.looked += 1;
        let open = self.pass_looked();
        self.pass_stands = open;
        open
    }

    /// The pass that is said to stand is the targets' (`WINMAC_DRAW_LEAN=check`, or one looked at again).
    #[cold]
    #[inline(never)]
    fn pass_checked(&mut self) {
        if self.pass != Some(self.pass_key()) {
            self.lean.wrong += 1;
            static SAID: AtomicU64 = AtomicU64::new(0);
            if SAID.fetch_add(1, Ordering::Relaxed) < 20 {
                tracing::warn!("WINMAC_DRAW_LEAN: the open pass is not the targets' any more");
            }
        }
    }

    /// What tells the targets' render pass from others.
    #[inline(always)]
    fn pass_key(&self) -> PassKey {
        let mut no_target_size = (0, 0);
        if self.colors.iter().all(|c| c.is_none()) && self.depth.is_none() {
            no_target_size = self
                .viewports
                .first()
                .map(|v| ((v[0] + v[2]).ceil().clamp(0.0, 16384.0) as u32, (v[1] + v[3]).ceil().clamp(0.0, 16384.0) as u32))
                .filter(|&(w, h)| w > 0 && h > 0)
                .or_else(|| {
                    self.scissors
                        .first()
                        .map(|s| ((s[0] + s[2]).min(16384), (s[1] + s[3]).min(16384)))
                        .filter(|&(w, h)| w > 0 && h > 0)
                })
                .unwrap_or((0, 0));
        }
        PassKey {
            colors: std::array::from_fn(|i| self.colors.get(i).copied().flatten().map(|r| r.key())),
            depth: self.depth.map(|r| r.key()),
            no_target_size,
        }
    }

    fn pass_looked(&mut self) -> bool {
        let key = self.pass_key();
        let no_target_size = key.no_target_size;
        if self.pass == Some(key) {
            return true;
        }
        self.end_pass();
        // A new render pass's shaders have the bindless heap bound and may read any prior target.
        self.last_pass_stores.clear();
        let mut color_meta: Vec<Option<(This, Attachment, Arc<MetalTexture>, u32, u64)>> = Vec::with_capacity(self.colors.len());
        let mut size = (0, 0);
        let mut layers = u32::MAX;
        let mut back_colors = Vec::new();
        for record in &self.colors {
            match record.and_then(|r| attachment(&r, false).map(|x| (r.resource, x))) {
                Some((res, (a, t, dims, slice_count, view_format))) => {
                    // What every target holds, as D3D12 renders only
                    // there (a store past a smaller target faults).
                    size = smallest(size, dims);
                    let eff_layers = if t.kind == crate::metal::texture::kind::THREE && a.slice > 0 { 1 } else { slice_count };
                    layers = layers.min(eff_layers);
                    t.written.store(crate::frame::current(), Ordering::Relaxed);
                    crate::metal::texture::note_target(&t);
                    if crate::texback::wanted(res) {
                        back_colors.push(res);
                    }
                    color_meta.push(Some((res, a, t, slice_count, view_format)));
                }
                None => color_meta.push(None),
            }
        }
        for res in back_colors {
            self.note_texback(res);
        }
        let formats = color_meta.iter().map(|m| m.as_ref().map_or(0, |m| m.4));
        self.pass_targets = crate::pipeline::targets::Bound::new(formats);
        let depth = self.depth.and_then(|r| {
            let (_, words) = r.key();
            let (a, t, dims, slice_count, view_format) = attachment(&r, true)?;
            let has_stencil = format::has_stencil(t.format);
            let depth_read_only = words[0] != 0 && (words[3] & 1 != 0);
            let stencil_read_only = !has_stencil || (words[0] != 0 && (words[3] & 2 != 0));
            let read_only = depth_read_only && stencil_read_only;
            Some((r.resource, a, t, dims, slice_count, view_format, has_stencil, !read_only, depth_read_only, stencil_read_only))
        });
        if let Some((_, ref da, ref t, _, _, _, _, writes, _, _)) = depth {
            let clear_writes = crate::mac_switches::m4_defer_clears()
                && self.pending_clears.iter().any(|c| {
                    c.depth && (c.a.texture == da.texture || c.tex.handle == t.handle)
                });
            self.use_depth_twin(t, crate::metal::texture::DEPTH, writes || clear_writes);
        }
        let mut depth = depth.map(|(res, a, t, dims, slice_count, view_format, stencil, _, depth_ro, stencil_ro)| {
            size = smallest(size, dims);
            let eff_layers = if t.kind == crate::metal::texture::kind::THREE && a.slice > 0 { 1 } else { slice_count };
            layers = layers.min(eff_layers);
            (res, a, t, view_format, stencil, depth_ro, stencil_ro)
        });
        if layers == u32::MAX || layers == 0 {
            layers = 1;
        }
        let discard_opt = tbdr_discard_opt();
        let defer_clears = crate::mac_switches::m4_defer_clears();
        let track_bound = defer_clears && !self.pending_clears.is_empty();
        let mut bound_targets: Vec<ClearTargetKey> =
            if track_bound { Vec::with_capacity(color_meta.len() + 1) } else { Vec::new() };
        let mut colors = Vec::with_capacity(color_meta.len());
        let mut pending_stores: Vec<PassStoreRecord> = Vec::new();
        for (i, entry) in color_meta.into_iter().enumerate() {
            let (a, clear_color) = match entry {
                Some((res, mut a, t, slice_count, view_format)) => {
                    let orig_tex = a.texture;
                    let base_tex = t.handle;
                    let orig_slice = a.slice;
                    if track_bound {
                        bound_targets.push(ClearTargetKey::from_tex(res as usize, &t));
                    }
                    let mut cval = [0.0; 4];
                    if let Some(pos) = self.pending_clears.iter().position(|c| {
                        !c.depth
                            && c.a.texture == orig_tex
                            && c.a.level == a.level
                            && c.a.slice == orig_slice
                            && c.slice_count == slice_count
                            && slice_count == layers
                    }) {
                        let c = self.pending_clears.remove(pos);
                        a.load = 1;
                        cval = c.color;
                        if defer_clears {
                            note_defer_clear_stat(2, 1);
                        }
                        if !self.pending_uav_discards.is_empty() {
                            self.note_uav_discard_cleared(
                                res as usize,
                                base_tex,
                                1u8.checked_shl(u32::from(a.level)).unwrap_or(0),
                            );
                        }
                        if discard_opt {
                            self.invalidate_discard_subresource(res as usize, base_tex, a.level, orig_slice, layers, 0b01);
                        }
                    } else if discard_opt && self.consume_discard(base_tex, a.level, orig_slice, layers, 0b01) {
                        a.load = 2;
                        note_tbdr_stat(0);
                    }
                    if discard_opt && i < 8 && !crate::texback::wanted(res) {
                        pending_stores.push(PassStoreRecord {
                            resource: res as usize,
                            handle: base_tex,
                            level: a.level,
                            slice: orig_slice,
                            slice_count: layers,
                            action_word_idx: 5 * i + 2,
                            plane_bit: 0b01,
                        });
                    }
                    if layers > 1 && a.slice > 0 {
                        if let Some(v) = t.view((view_format, t.kind, 0, t.mips, u32::from(a.slice), layers, 0)) {
                            a.texture = v.handle;
                            a.slice = 0;
                        } else {
                            layers = 1;
                        }
                    }
                    self.current.keep.push(t);
                    (a, cval)
                }
                None => (Attachment::default(), [0.0; 4]),
            };
            colors.push((a, clear_color));
        }
        let depth = depth.take().map(|(res, mut a, t, view_format, stencil, depth_ro, stencil_ro)| {
            let orig_tex = a.texture;
            let base_tex = t.handle;
            let orig_slice = a.slice;
            if track_bound {
                bound_targets.push(ClearTargetKey::from_tex(res as usize, &t));
            }
            let mut d_load = 0u8;
            let mut s_load = 0u8;
            let mut dval = 1.0f32;
            let mut sval = 0u8;
            if let Some(pos) = self.pending_clears.iter().position(|c| {
                c.depth
                    && c.a.texture == orig_tex
                    && c.a.level == a.level
                    && c.a.slice == orig_slice
                    && c.slice_count == layers
            }) {
                let c = self.pending_clears.remove(pos);
                if c.flags & 1 != 0 {
                    d_load = 1;
                    dval = c.dval;
                }
                if c.flags & 2 != 0 {
                    s_load = 1;
                    sval = c.sval;
                }
                if defer_clears && (d_load == 1 || s_load == 1) {
                    note_defer_clear_stat(2, 1);
                }
            }
            if discard_opt {
                if d_load == 0 && !depth_ro && self.consume_discard(base_tex, a.level, orig_slice, layers, 0b01) {
                    d_load = 2;
                    note_tbdr_stat(0);
                } else {
                    self.invalidate_discard_subresource(res as usize, base_tex, a.level, orig_slice, layers, 0b01);
                }
                if stencil {
                    if s_load == 0 && !stencil_ro && self.consume_discard(base_tex, a.level, orig_slice, layers, 0b10) {
                        s_load = 2;
                        note_tbdr_stat(0);
                    } else {
                        self.invalidate_discard_subresource(res as usize, base_tex, a.level, orig_slice, layers, 0b10);
                    }
                }
                if !crate::texback::wanted(res) {
                    if !depth_ro {
                        pending_stores.push(PassStoreRecord {
                            resource: res as usize,
                            handle: base_tex,
                            level: a.level,
                            slice: orig_slice,
                            slice_count: layers,
                            action_word_idx: 42,
                            plane_bit: 0b01,
                        });
                    }
                    if stencil && !stencil_ro {
                        pending_stores.push(PassStoreRecord {
                            resource: res as usize,
                            handle: base_tex,
                            level: a.level,
                            slice: orig_slice,
                            slice_count: layers,
                            action_word_idx: 46,
                            plane_bit: 0b10,
                        });
                    }
                }
            }
            if layers > 1 && a.slice > 0 {
                if let Some(v) = t.view((view_format, t.kind, 0, t.mips, u32::from(a.slice), layers, 0)) {
                    a.texture = v.handle;
                    a.slice = 0;
                } else {
                    layers = 1;
                }
            }
            self.current.keep.push(t);
            let d = Attachment { load: d_load, ..a };
            let s = Attachment { load: s_load, ..a };
            (d, dval, stencil.then_some((s, sval)))
        });
        // Flush any remaining unmatched pending clears before starting this pass.
        // Under `WINMAC_M4_DEFER_CLEARS=1`, keep unrelated RT/DSW clears parked so their own
        // pass merges them into `MTLLoadActionClear` (`[CS]`), flushing only clears that collide
        // with a bound attachment's resource, handle, or alias-pool byte span.
        if !self.pending_clears.is_empty() {
            if defer_clears {
                self.flush_conflicting_clears(&bound_targets, "bound attachment subresource conflict", false);
                if !self.pending_clears.is_empty() {
                    note_defer_clear_stat(1, self.pending_clears.len() as u64);
                }
            } else {
                let rest = std::mem::take(&mut self.pending_clears);
                self.emit_clear_batch(rest, "another pass opens");
                // Order flushed clears before the pass that follows them so TBDR overlap
                // can never run a bindless reader concurrently with an unmatched clear pass.
                self.current.stream.barrier_own();
            }
        }
        if colors.iter().all(|(a, _)| a.texture == 0) && depth.is_none() {
            if no_target_size == (0, 0) {
                return false;
            }
            size = no_target_size;
            colors.clear();
            layers = 1;
        }
        let pass_op_base = self.current.stream.pass(
            &colors,
            depth.as_ref().map(|&(d, dval, _)| (d, dval)),
            depth.as_ref().and_then(|&(_, _, s)| s),
            size,
            1,
            layers,
        );
        if discard_opt && !pending_stores.is_empty() {
            for rec in &mut pending_stores {
                rec.action_word_idx += pass_op_base;
            }
            self.last_pass_stores = pending_stores;
        }
        self.pass = Some(key);
        self.reset_pass_state();
        true
    }

    /// Records the draw's state and arguments; false if it cannot draw.
    fn bind_draw(&mut self) -> Option<&'static crate::pipeline::metal::MetalPipeline> {
        self.bind_draw_rects(None)
    }

    /// `WINMAC_WIRE_OVERLAY`: keeps a wire draw of `p` (its non-fragment arguments as just bound, and the draw
    /// `emit` records) on this segment, to be drawn again after the upscale. The draw itself stays in the
    /// G-buffer. Call right after `bind_draw`.
    fn capture_wire(&mut self, p: &'static crate::pipeline::metal::MetalPipeline, emit: &dyn Fn(&mut crate::metal::Stream)) {
        if !p.raster.scene_wire || !crate::metal::wire_overlay::on() || !p.has_wire_overlay() {
            return;
        }
        let heaps = self.heap_handles();
        let (mut args, mut draw) = <(crate::metal::Stream, crate::metal::Stream)>::default();
        for (stage, bytes, fixes) in &self.stage_args[..p.stages.len()] {
            if *stage != RenderStage::Fragment {
                args.args(*stage, heaps, bytes);
                args.fix_bytes(fixes);
            }
        }
        emit(&mut draw);
        let (heap, slots) = if crate::metal::wire_overlay::notes() { self.wire_slots(p) } else { (0, Vec::new()) };
        self.current.wire_captures.push(Arc::new(crate::metal::wire_overlay::Capture {
            pipeline: p,
            viewports: self.viewports.clone(),
            args,
            draw,
            heap,
            slots,
        }));
    }

    /// The twin of the view heap, and its entries that `p`'s programs ahead of the pixels read from their tables.
    fn wire_slots(&self, p: &crate::pipeline::metal::MetalPipeline) -> (crate::metal::Handle, Vec<u32>) {
        let Some((start, end, step, twin)) = self.heap_spans[0] else { return (0, Vec::new()) };
        let mut slots = Vec::new();
        let programs = p.stages.iter().filter(|(_, visibility)| *visibility != Visibility::Pixel);
        for u in programs.filter_map(|(shader, _)| shader.translated()).flat_map(|t| &t.used).filter(|u| u.root == RootType::Table) {
            let Some(Root::Table(table)) = self.roots[0].get(usize::from(u.slot)) else { continue };
            let at = table + u64::from(u.table_offset_dwords) * 4;
            if at >= start && at < end {
                let slot = ((at - start) / step) as u32;
                if !slots.contains(&slot) {
                    slots.push(slot);
                }
            }
        }
        (twin.handle(), slots)
    }

    /// `WINMAC_CONSERVATIVE_RASTER`: after a draw of `p`, which `emit` recorded, the pixels its triangles only touch, where
    /// the title asked for them (`crate::touched`). Off, or for a wire it cannot help, the wire is kept for
    /// `WINMAC_WIRE_OVERLAY` ([`Recording::capture_wire`]). Call right after the draw.
    #[inline]
    fn draw_touched(&mut self, p: &'static crate::pipeline::metal::MetalPipeline, emit: &dyn Fn(&mut crate::metal::Stream)) {
        use crate::touched::{CORNERS, Touched, on};
        let r = p.raster;
        if r.touched == Touched::No || !on(r.touched) {
            return self.capture_wire(p, emit);
        }
        let s = &mut self.current.stream;
        if r.touched == Touched::Thin {
            // MTLTriangleFillModeLines. The next draw sets its own again.
            s.raster(r.cull, r.winding, 1, r.bias, r.clip);
            self.pass_raster = Some((r.cull, r.winding, 1, r.bias.map(f32::to_bits), r.clip));
            emit(s);
        } else if !self.viewports.is_empty() {
            for (x, y) in CORNERS {
                let moved: Vec<[f32; 6]> = self.viewports.iter().map(|v| [v[0] + x, v[1] + y, v[2], v[3], v[4], v[5]]).collect();
                s.viewports(&moved);
                emit(s);
            }
            self.pass_vp_dirty = true;
        }
    }

    /// Records the draw's state and arguments; when `expand` is `Some((rects, first))`,
    /// expands per-vertex input-layout rectangle buffers (`p.rect_inputs`) into shared
    /// Metal staging buffers for a triangle-list draw of `rects * 6` vertices from 0.
    fn bind_draw_rects(&mut self, expand: Option<(u32, u32)>) -> Option<&'static crate::pipeline::metal::MetalPipeline> {
        let p = crate::pipeline::metal_pipeline(self.pipeline as This).filter(|p| !p.compute)?;
        if given::on() && p.finds_memory {
            // None has so far.
            given::distrust("a drawing program that finds memory through the page table", 0);
        }
        // mac (`WINMAC_HAIR_ATOMIC64`): never set without it.
        if p.locks_alone != self.locks_alone {
            self.end_pass();
            self.current.stream.barrier();
        }
        self.pending_twin_uses.clear();
        let heaps = self.heap_handles();
        let n_stages = p.stages.len();
        let mut stages = std::mem::take(&mut self.stage_args);
        if stages.len() < n_stages {
            stages.resize_with(n_stages, || (RenderStage::Vertex, Vec::new(), Vec::new()));
        }
        let mut ok_stages = true;
        for i in 0..n_stages {
            let stage = match p.stages[i].1 {
                Visibility::Pixel => RenderStage::Fragment,
                Visibility::Mesh => RenderStage::Mesh,
                // The converter's geometry emulation runs the vertex
                // program as an object program.
                _ if p.geometry.is_some() => RenderStage::Object,
                _ => RenderStage::Vertex,
            };
            let entry = &mut stages[i];
            entry.0 = stage;
            if !self.arguments_into(p, i, false, &mut entry.1, &mut entry.2) {
                ok_stages = false;
                break;
            }
        }
        if !ok_stages {
            self.stage_args = stages;
            return None;
        }
        self.apply_pending_twin_uses();
        if p.raster.blends && crate::metal::world::on() {
            self.keep_world();
        }
        // The converter's geometry emulation is a mesh pipeline too.
        let mesh = p.mesh || p.geometry.is_some();
        if self.pass_mesh.is_some_and(|open| open != mesh) && mesh_passes() {
            self.part_pass();
        }
        // (Right ahead of the pass: whatever ends one ahead of it would put back what this lends.)
        if crate::vignette::wanted() && crate::pipeline::screen_part(self.pipeline as This) == crate::screen_effects::Part::Corners {
            self.vignette();
        }
        if !self.pass() {
            self.put_back();
            self.stage_args = stages;
            return None;
        }
        self.locks_alone = p.locks_alone;
        self.pass_mesh = Some(mesh);
        // Prepare any expanded rectangle vertex buffers before writing into stream.
        let mut expanded_slots: Vec<(u32, Handle, u32)> = Vec::new();
        if let Some((rects, first)) = expand {
            let Some(m) = crate::metal::metal() else {
                self.stage_args = stages;
                return None;
            };
            for slot in 0..16u32 {
                if p.vertex_slots & (1 << slot) == 0 {
                    continue;
                }
                let elems: Vec<(u32, u32)> = p
                    .rect_inputs
                    .iter()
                    .filter(|&&(s, _, _)| s == slot)
                    .map(|&(_, off, fmt)| (off, fmt))
                    .collect();
                if elems.is_empty() {
                    continue;
                }
                let Some(v) = self.vertex[slot as usize].filter(|v| v.address != 0 && v.stride > 0) else {
                    continue;
                };
                let stride = v.stride as usize;
                let out_bytes = (rects as usize).saturating_mul(6).saturating_mul(stride);
                if out_bytes == 0 {
                    continue;
                }
                let Some(buf) = m.new_buffer(out_bytes.next_multiple_of(65536)) else {
                    self.stage_args = stages;
                    return None;
                };
                let src_va = v.address + u64::from(first) * u64::from(v.stride);
                self.current.rect_expands.push(RectExpand {
                    src_va,
                    dst_ptr: buf.cpu as *mut u8,
                    rects: rects as usize,
                    stride,
                    elements: elems,
                    handle: buf.handle,
                });
                expanded_slots.push((slot, buf.handle, v.stride));
            }
        }
        let s = &mut self.current.stream;
        if self.pass_rpipe != Some((p.handle, p.depth)) {
            s.render_pipeline(crate::pipeline::metal_handle(self.pipeline as This, p, self.pass_targets), p.depth);
            self.pass_rpipe = Some((p.handle, p.depth));
        }
        let r = p.raster;
        let rkey = (r.cull, r.winding, r.fill, r.bias.map(f32::to_bits), r.clip);
        if self.pass_raster != Some(rkey) {
            s.raster(r.cull, r.winding, r.fill, r.bias, r.clip);
            self.pass_raster = Some(rkey);
        }
        if self.pass_vp_dirty && !self.viewports.is_empty() {
            s.viewports(&self.viewports);
            self.pass_vp_dirty = false;
        }
        if self.pass_sc_dirty && !self.scissors.is_empty() {
            s.scissors(&self.scissors);
            self.pass_sc_dirty = false;
        }
        if self.pass_blend_dirty {
            s.blend_color(self.blend.0);
            self.pass_blend_dirty = false;
        }
        if self.pass_sref_dirty {
            s.stencil_ref(self.stencil, self.stencil);
            self.pass_sref_dirty = false;
        }
        // An input layout's slots: the title's buffers in title memory; a
        // slot left unbound reads zeros, as on D3D12. Skip re-emitting when
        // all needed slots were already emitted in this open pass and did not change.
        let need_vb = p.vertex_slots != 0
            && (expand.is_some() || (self.pass_vb_valid & p.vertex_slots) != p.vertex_slots);
        if need_vb {
            let zeros = crate::metal::pages::zeros().unwrap_or(0);
            let mut fixes = [(0usize, 0u64, 0u64, 0u64); 16];
            let mut n_fixes = 0usize;
            let mut buffers = [(0u32, 0 as Handle, 0u64, 0u32); 16];
            let mut n_bufs = 0usize;
            for slot in 0..16u32 {
                if p.vertex_slots & (1 << slot) == 0 {
                    continue;
                }
                let k = n_bufs;
                buffers[n_bufs] = if let Some(&(_, handle, stride)) = expanded_slots.iter().find(|&&(es, _, _)| es == slot) {
                    (slot, handle, 0, stride)
                } else {
                    let v = self.vertex[slot as usize].filter(|v| v.address != 0);
                    let place = v
                        .inspect(|v| crate::metal::pages::name_holding(v.address, u64::from(v.size)))
                        .and_then(|v| Some((self.translate_cached(v.address, u64::from(v.size))?, v.stride)));
                    match (place, v) {
                        (Some((p, stride)), Some(v)) => {
                            fixes[n_fixes] = (k, v.address, u64::from(v.size), p.gpu);
                            n_fixes += 1;
                            (slot, p.handle, p.offset, stride)
                        }
                        _ => (slot, zeros, 0, 0),
                    }
                };
                n_bufs += 1;
            }
            let s = &mut self.current.stream;
            s.vertex_buffers(&buffers[..n_bufs]);
            // Per buffer k: its handle and offset, operands 2 + 4k and 3 + 4k.
            for &(k, va, len, gpu) in &fixes[..n_fixes] {
                s.fix_place_for(2 + 4 * k, 3 + 4 * k, va, len, gpu, Use::Vertices);
            }
            if expand.is_some() {
                self.pass_vb_valid &= !p.vertex_slots;
            } else {
                self.pass_vb_valid |= p.vertex_slots;
            }
        }
        let s = &mut self.current.stream;
        for (stage, args, fixes) in &stages[..n_stages] {
            s.args(*stage, heaps, args);
            s.fix_bytes(fixes);
        }
        self.stage_args = stages;
        if crate::mac_switches::depth_bounds_diag() {
            DEPTH_BOUNDS_DIAG_STATS[2].fetch_add(1, Ordering::Relaxed);
            if let Some((mn, mx)) = self.cur_depth_bounds
                && !(mn == 0.0 && mx == 1.0)
            {
                DEPTH_BOUNDS_DIAG_STATS[3].fetch_add(1, Ordering::Relaxed);
                let has_dsv = self.depth.is_some();
                if has_dsv {
                    DEPTH_BOUNDS_DIAG_STATS[4].fetch_add(1, Ordering::Relaxed);
                }
                if DEPTH_BOUNDS_DIAG_SAMPLES.fetch_add(1, Ordering::Relaxed) < 12 {
                    let ps = p
                        .stages
                        .iter()
                        .find(|(_, v)| *v == Visibility::Pixel)
                        .map_or("none", |(s, _)| s.hash.as_str());
                    let rtv_n = self.colors.iter().flatten().count();
                    tracing::info!(
                        target: "winmac_gpu::metal",
                        min = mn,
                        max = mx,
                        has_dsv,
                        rtv_n,
                        ps,
                        mesh = p.mesh,
                        "WINMAC_DEPTH_BOUNDS_DIAG: draw under non-[0,1] depth bounds"
                    );
                }
            }
        }
        if crate::mac_switches::drain_scope_diag() && self.drain_scope_state != 3 {
            self.drain_scope_state = 2;
        }
        if crate::ambient_estimate::on()
            && crate::pipeline::ambient_role(self.pipeline as This) & crate::ambient::DRAWS_SKY != 0
            && let Some(Some(sky)) = self.colors.first()
        {
            crate::ambient_estimate::metal_sky_drawn(sky.resource);
        }
        Some(p)
    }

    /// Runs `WINMAC_AMBIENT=estimate` passes on Metal right after matching
    /// compute dispatches (matching `draw::State::ambient`).
    fn ambient(&mut self, p: &crate::pipeline::metal::MetalPipeline) {
        use crate::descriptor::View;
        use winmac_shader::native::ResourceType;
        if !crate::ambient_estimate::on() {
            return;
        }
        let role = crate::pipeline::ambient_role(self.pipeline as This);
        let estimate = crate::ambient_estimate::roles();
        if role & (crate::ambient::RESOLVES | crate::ambient::ENDS_REFLECTIONS | estimate) == 0 {
            return;
        }
        let Some((shader, _)) = p.stages.first() else { return };
        let Some(translated) = shader.translated() else { return };
        let image = |kind: ResourceType, (slot, offset): (u8, u32)| -> Option<This> {
            translated.used.iter().find(|u| {
                u.kind == kind && u.root == RootType::Table && (u.slot, u.table_offset_dwords) == (slot, offset)
            })?;
            let Some(Root::Table(table)) = self.roots[1].get(usize::from(slot)) else {
                return None;
            };
            let pin = crate::descriptor::view(table + u64::from(offset) * 4)?;
            let placed = crate::descriptor::host::placed_texture(&pin);
            let texture = match (placed.as_ref().unwrap_or(&pin), kind) {
                (&View::Unordered(r, ..), ResourceType::Uav) => r,
                (&View::Shader(r, _), ResourceType::Srv) => r,
                _ => 0,
            };
            (texture != 0).then_some(texture as This)
        };
        let s = &mut self.current.stream;
        let k = &mut self.current.keep;
        if role & crate::ambient_estimate::KEEPS != 0 {
            if let Some(radiance) = image(ResourceType::Uav, crate::ambient_estimate::RADIANCE) {
                crate::ambient_estimate::metal_keep(s, k, radiance);
            }
        } else if role & crate::ambient_estimate::LIGHTS_AIR != 0 {
            if let Some(scattered) = image(ResourceType::Uav, crate::ambient_estimate::AIR) {
                crate::ambient_estimate::metal_air(s, k, scattered);
            }
        } else if role & crate::ambient::RESOLVES != 0 {
            if let Some(light) = image(ResourceType::Uav, crate::ambient::LIGHT) {
                let depth = image(ResourceType::Srv, crate::ambient::DEPTH);
                crate::ambient_estimate::metal_raise(s, k, light, depth);
            }
        } else if let Some(reflections) = image(ResourceType::Uav, crate::ambient::REFLECTIONS) {
            crate::ambient_estimate::metal_hold(s, k, reflections);
        }
    }

    /// Clears or scales the 3D ray-traced alpha-light volume right after
    /// the alpha lighting's spatial filter (`WINMAC_ALPHA_LIGHT`, matching `draw::State::alpha_light`).
    fn alpha_light(&mut self, p: &crate::pipeline::metal::MetalPipeline) {
        use crate::descriptor::View;
        use winmac_shader::native::ResourceType;
        if !crate::pipeline::alpha_light(self.pipeline as This) {
            return;
        }
        let Some(mode) = crate::alpha_light::mode() else { return };
        let Some((shader, _)) = p.stages.first() else { return };
        let Some(translated) = shader.translated() else { return };
        let (slot, offset) = crate::alpha_light::VOLUME;
        let used = translated.used.iter().any(|u| {
            u.kind == ResourceType::Uav && u.root == RootType::Table && (u.slot, u.table_offset_dwords) == (slot, offset)
        });
        if !used {
            return;
        }
        let Some(Root::Table(table)) = self.roots[1].get(usize::from(slot)) else { return };
        let Some(pin) = crate::descriptor::view(table + u64::from(offset) * 4) else { return };
        let placed = crate::descriptor::host::placed_texture(&pin);
        let volume = match placed.as_ref().unwrap_or(&pin) {
            &View::Unordered(r, ..) if r != 0 => r as This,
            _ => return,
        };
        let Some(t) = crate::metal::texture::texture(volume) else { return };
        if t.kind != crate::metal::texture::kind::THREE || !format::shader_writable(t.format) {
            return;
        }
        let (op_mode, values) = match mode {
            crate::alpha_light_set::Mode::Clear => (7u64, [0u32; 4]),
            crate::alpha_light_set::Mode::Scale(s) => (10u64, [s.to_bits(), 0, 0, 0]),
        };
        note_clear(t.handle, || {
            format!("the alpha light volume (WINMAC_ALPHA_LIGHT), texture {:#x} {}x{}x{} format {}", volume as usize, t.width, t.height, t.depth_or_layers, t.format)
        });
        self.current.stream.clear_uav(
            op_mode,
            t.handle,
            0,
            u64::from(t.width) | (u64::from(t.height) << 32),
            u64::from(t.depth_or_layers.max(1)),
            values,
        );
        self.current.keep.push(t);
    }

    /// `WINMAC_CLOUD_MOTION`: right behind the program that lays the title's clouds over the picture, where they were in the
    /// picture before and the light they let through, both as that program has just read them, go to the library for this
    /// picture's upscale (`crate::cloud_motion`). Later in the picture their memory may be another texture's.
    fn cloud_motion(&mut self, p: &crate::pipeline::metal::MetalPipeline) {
        use crate::cloud_motion::{holds_light, holds_motion, place, said};
        use crate::descriptor::View;
        use crate::metal::texture::kind;
        let Some(place) = place() else { return };
        let Some((shader, _)) = p.stages.first() else { return };
        if !shader.hash.starts_with(&place.program) {
            return;
        }
        // The first level of the 2D texture its table holds there, in the format the title reads it in.
        let read = |offset: u32| -> Option<(Arc<MetalTexture>, Handle, u64)> {
            let Some(Root::Table(table)) = self.roots[1].get(usize::from(place.slot)) else { return None };
            let pin = crate::descriptor::view(table + u64::from(offset) * 4)?;
            let placed = crate::descriptor::host::placed_texture(&pin);
            let &View::Shader(resource, words) = placed.as_ref().unwrap_or(&pin) else { return None };
            let t = (resource != 0).then(|| crate::metal::texture::texture(resource as This)).flatten()?;
            let asked = words.map_or(0, |w| format::pixel(crate::resource::pc_format(w[0])));
            let as_read = if asked == format::mtl::INVALID { t.format } else { asked };
            let view = (t.kind == kind::TWO).then(|| t.view((as_read, kind::TWO, 0, 1, 0, 1, 0))).flatten()?;
            Some((t, view.handle, as_read))
        };
        let (motion, light) = (read(place.motion), read(place.light));
        let good = matches!((&motion, &light), (Some((m, _, mf)), Some((l, _, lf)))
            if holds_motion(*mf) && holds_light(*lf) && (m.width, m.height) == (l.width, l.height));
        let told = |of: &Option<(Arc<MetalTexture>, Handle, u64)>| of.as_ref().map(|(t, _, format)| (t.width, t.height, *format));
        said(good, told(&motion), told(&light));
        if let (true, Some((m, m_view, _)), Some((l, l_view, _))) = (good, motion, light) {
            self.current.stream.cloud_motion(m_view, l_view);
            self.current.keep.extend([m, l]);
        }
    }
}

/// A render-target or depth record's attachment: its texture (or a view in
/// the record's format), level and slice, with the texture and its level's size.
/// The level, first slice (or 3D depth plane) and slice count a render target
/// view (`depth` false) or depth view description names: `words` as
/// [`RtvRecord::key`] gives them (described flag, then the view).
fn view_subresources(words: &[u32; 7], depth: bool, total_slices: u32) -> (u32, u32, u32) {
    let total = total_slices.max(1);
    if words[0] == 0 {
        return (0, 0, total);
    }
    let count = |raw: u32, first: u32| {
        let avail = total.saturating_sub(first).max(1);
        if raw == 0 || raw == u32::MAX { avail } else { raw.min(avail) }
    };
    if depth {
        // D3D12_DEPTH_STENCIL_VIEW_DESC: format, dimension, flags, then
        // 1D and 2D (mip), 1D and 2D arrays (mip, first slice, slices),
        // 2D multisample (nothing), its array (first slice, slices).
        return match words[2] {
            2 | 4 => (words[4], words[5], count(words[6], words[5])),
            5 => (0, 0, 1),
            6 => (0, words[4], count(words[5], words[4])),
            _ => (words[4], 0, 1),
        };
    }
    // D3D12_RENDER_TARGET_VIEW_DESC: format, dimension, then 1D (mip),
    // 2D (mip, plane), 1D and 2D arrays and 3D (mip, first slice or depth
    // plane, slices), 2D multisample (nothing), its array (first slice, slices).
    match words[2] {
        3 | 5 | 8 => (words[3], words[4], count(words[5], words[4])),
        6 => (0, 0, 1),
        7 => (0, words[3], count(words[4], words[3])),
        _ => (words[3], 0, 1),
    }
}

#[cfg(test)]
fn view_level_and_slice(words: &[u32; 7], depth: bool) -> (u32, u32) {
    let (level, slice, _) = view_subresources(words, depth, 1);
    (level, slice)
}

/// Render target and depth views refused for naming a level or slice their
/// texture has not (a pass with one faults the GPU).
static OUT_OF_RANGE_VIEWS: AtomicU64 = AtomicU64::new(0);

fn attachment(r: &RtvRecord, depth: bool) -> Option<(Attachment, Arc<MetalTexture>, (u32, u32), u32, u64)> {
    let t = crate::metal::texture::texture(r.resource)?;
    let (_, words) = r.key();
    let (described, format) = (words[0] != 0, words[1]);
    // Probe level first so 3D depth-plane count uses that mip's depth.
    let (level_probe, _, _) = view_subresources(&words, depth, 1);
    let slices = if t.kind == crate::metal::texture::kind::THREE {
        (t.depth_or_layers >> level_probe).max(1)
    } else {
        t.depth_or_layers.max(1)
    };
    let (level, slice, slice_count) = view_subresources(&words, depth, slices);
    // Metal renders only into textures made to be rendered into.
    if t.usage & 4 == 0 {
        if OUT_OF_RANGE_VIEWS.fetch_add(1, Ordering::Relaxed) < 8 {
            tracing::warn!(depth, ?words, usage = t.usage, "metal: a target view of a texture not made for rendering");
        }
        return None;
    }
    if level >= t.mips.max(1) || slice >= slices {
        if OUT_OF_RANGE_VIEWS.fetch_add(1, Ordering::Relaxed) < 8 {
            tracing::warn!(depth, ?words, mips = t.mips, slices, "metal: a target view past its texture");
        }
        return None;
    }
    let view_format = if described && format != 0 && !format::has_depth(t.format) {
        format::pixel(crate::resource::pc_format(format))
    } else {
        t.format
    };
    let texture = if view_format == t.format {
        t.handle
    } else {
        let view_slices = if t.kind == crate::metal::texture::kind::THREE { 1 } else { t.depth_or_layers.max(1) };
        t.view((view_format, t.kind, 0, t.mips, 0, view_slices, 0))?.handle
    };
    let size = ((t.width >> level).max(1), (t.height >> level).max(1));
    Some((Attachment { texture, level: level as u16, slice: slice as u16, load: 0, store: 0 }, t, size, slice_count, view_format))
}

/// The smaller of two sizes in each dimension, (0, 0) taken as none yet.
fn smallest(a: (u32, u32), b: (u32, u32)) -> (u32, u32) {
    if a == (0, 0) { b } else { (a.0.min(b.0), a.1.min(b.1)) }
}

/// The console's rectangle lists: three corners each, the fourth added by
/// the pipeline's geometry program.
const RECTANGLE_LIST: u32 = 17;

/// `D3D_PRIMITIVE_TOPOLOGY` as `MTLPrimitiveType`. The console's triangle
/// fans, line loops, quads and quad strips are drawn as triangle lists, as
/// the D3D12 path draws them; rectangle lists only through a pipeline with a
/// geometry program ([`Recording::geometry_draw`]).
fn primitive(topology: u32) -> Option<u64> {
    match topology {
        1 => Some(0),
        2 => Some(1),
        3 => Some(2),
        4 | 6 | 18 | 19 | 20 => Some(3),
        5 => Some(4),
        _ => None,
    }
}

fn list_uploads(this: This) -> Vec<Arc<super::Upload>> {
    // SAFETY: called from the list's own methods.
    let list = unsafe { &*this.cast::<List>() };
    list.uploads.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

extern "system" fn close(this: This) -> crate::object::HRESULT {
    crate::thread_class::enter(crate::thread_class::Group::Recorder);
    // mac: the heap slots its draws passed by, before the submission asks for them.
    if crate::descriptor::metal::late() == crate::descriptor::metal::Late::Close {
        crate::descriptor::sync_closing();
    }
    let uploads = list_uploads(this);
    with_state(this, |r| {
        r.close_with(uploads);
        r.closed = crate::metal::submit_trace::start();
        r.recorded = crate::anti_lag::closes();
    });
    crate::object::S_OK
}

extern "system" fn reset(this: This, _allocator: This, pipeline: This) -> crate::object::HRESULT {
    // Drop the list's upload references; any segments already submitted retain
    // their own `Arc<Upload>` clones until the GPU finishes running them.
    // SAFETY: called from the list's own methods.
    let uploads = unsafe { &(*this.cast::<List>()).uploads };
    let old = std::mem::take(&mut *uploads.lock().unwrap_or_else(|e| e.into_inner()));
    with_state(this, |r| {
        r.flush_counts();
        r.again(pipeline as usize);
    });
    drop(old);
    crate::object::S_OK
}

extern "system" fn reset_x(this: This, allocator: This, pipeline: This, _flags: u32) -> crate::object::HRESULT {
    reset(this, allocator, pipeline)
}

extern "system" fn set_pipeline(this: This, pipeline: This) {
    with_state(this, |r| r.pipeline = pipeline as usize);
}

extern "system" fn topology(this: This, topology: u32) {
    with_state(this, |r| r.topology = topology);
}

extern "system" fn viewports(this: This, count: u32, viewports: *const D3D12_VIEWPORT) {
    if viewports.is_null() {
        return;
    }
    // SAFETY: the title passes `count` viewports.
    let v = unsafe { std::slice::from_raw_parts(viewports, count.min(16) as usize) };
    with_state(this, |r| {
        r.viewports.clear();
        r.viewports.extend(v.iter().map(|v| [v.TopLeftX, v.TopLeftY, v.Width, v.Height, v.MinDepth, v.MaxDepth]));
        // (A pass without targets has their size.)
        r.pass_stands = false;
        r.pass_vp_dirty = true;
    });
}

extern "system" fn scissors(this: This, count: u32, rects: *const RECT) {
    if rects.is_null() {
        return;
    }
    // SAFETY: the title passes `count` rectangles.
    let v = unsafe { std::slice::from_raw_parts(rects, count.min(16) as usize) };
    with_state(this, |r| {
        r.scissors.clear();
        r.scissors.extend(v.iter().map(|s| {
            let (left, top) = (s.left.max(0) as u32, s.top.max(0) as u32);
            [left, top, (s.right.max(0) as u32).saturating_sub(left), (s.bottom.max(0) as u32).saturating_sub(top)]
        }));
        r.pass_sc_dirty = true;
        r.pass_stands = false;
    });
}

extern "system" fn blend_factor(this: This, factor: *const [f32; 4]) {
    // SAFETY: four floats, or null for ones.
    let f = if factor.is_null() { [1.0; 4] } else { unsafe { *factor } };
    with_state(this, |r| {
        r.blend = BlendFactor(f);
        r.pass_blend_dirty = true;
    });
}

extern "system" fn stencil_ref(this: This, reference: u32) {
    with_state(this, |r| {
        r.stencil = reference;
        r.pass_sref_dirty = true;
    });
}

extern "system" fn depth_bounds_metal(this: This, min: f32, max: f32) {
    super::note_depth_bounds_non01(min, max);
    if crate::mac_switches::depth_bounds_diag() {
        DEPTH_BOUNDS_DIAG_STATS[0].fetch_add(1, Ordering::Relaxed);
        if !(min == 0.0 && max == 1.0) {
            DEPTH_BOUNDS_DIAG_STATS[1].fetch_add(1, Ordering::Relaxed);
        }
        with_state(this, |r| r.cur_depth_bounds = Some((min, max)));
    }
}

extern "system" fn heaps(this: This, count: u32, heaps: *const This) {
    if heaps.is_null() {
        return;
    }
    // SAFETY: the title passes `count` heaps.
    let hs = unsafe { std::slice::from_raw_parts(heaps, count.min(2) as usize) };
    with_state(this, |r| {
        r.heaps = [0; 2];
        r.heap_spans = [None; 2];
        for &h in hs {
            if h.is_null() {
                continue;
            }
            let heap = crate::descriptor::heap(h);
            let i = usize::from(heap.samplers());
            r.heaps[i] = h as usize;
            r.heap_spans[i] = heap.metal_span();
        }
    });
}

fn set_root(this: This, compute: bool, slot: u32, root: Root) {
    with_state(this, |r| {
        let roots = &mut r.roots[usize::from(compute)];
        if roots.len() <= slot as usize {
            roots.resize(slot as usize + 1, Root::None);
        }
        roots[slot as usize] = root;
    });
}

extern "system" fn compute_table(this: This, slot: u32, handle: u64) {
    set_root(this, true, slot, Root::Table(handle));
}

extern "system" fn graphics_table(this: This, slot: u32, handle: u64) {
    set_root(this, false, slot, Root::Table(handle));
}

fn constants(this: This, compute: bool, slot: u32, values: &[u32], offset: u32) {
    with_state(this, |r| {
        let roots = &mut r.roots[usize::from(compute)];
        if roots.len() <= slot as usize {
            roots.resize(slot as usize + 1, Root::None);
        }
        let mut c = match std::mem::take(&mut roots[slot as usize]) {
            Root::Constants(c) => c,
            _ => Vec::new(),
        };
        let end = offset as usize + values.len();
        if c.len() < end {
            c.resize(end, 0);
        }
        c[offset as usize..end].copy_from_slice(values);
        roots[slot as usize] = Root::Constants(c);
    });
}

extern "system" fn compute_constant(this: This, slot: u32, value: u32, offset: u32) {
    constants(this, true, slot, &[value], offset);
}

extern "system" fn graphics_constant(this: This, slot: u32, value: u32, offset: u32) {
    constants(this, false, slot, &[value], offset);
}

extern "system" fn compute_constants(this: This, slot: u32, count: u32, values: *const u32, offset: u32) {
    if !values.is_null() {
        // SAFETY: the title passes `count` values.
        constants(this, true, slot, unsafe { std::slice::from_raw_parts(values, count as usize) }, offset);
    }
}

extern "system" fn graphics_constants(this: This, slot: u32, count: u32, values: *const u32, offset: u32) {
    if !values.is_null() {
        // SAFETY: the title passes `count` values.
        constants(this, false, slot, unsafe { std::slice::from_raw_parts(values, count as usize) }, offset);
    }
}

extern "system" fn compute_view(this: This, slot: u32, address: u64) {
    set_root(this, true, slot, Root::View(address));
}

extern "system" fn graphics_view(this: This, slot: u32, address: u64) {
    set_root(this, false, slot, Root::View(address));
}

extern "system" fn index_buffer(this: This, view: *const IndexView) {
    // SAFETY: an index view or null.
    let v = (!view.is_null()).then(|| unsafe { view.read_unaligned() });
    with_state(this, |r| r.index = v.map(|v| (v.address, v.size, v.format)));
}

extern "system" fn vertex_buffers(this: This, start: u32, count: u32, views: *const VertexView) {
    // Translated vertex programs fetch from memory themselves; pipelines
    // with input layouts read these.
    with_state(this, |r| {
        for i in 0..count {
            let slot = (start + i) as usize;
            if slot < r.vertex.len() {
                // SAFETY: the title passes `count` views, or null to unbind.
                let next = (!views.is_null()).then(|| unsafe { views.add(i as usize).read_unaligned() });
                r.vertex[slot] = next;
                r.pass_vb_valid &= !(1u32 << slot);
            }
        }
    });
}

extern "system" fn targets(this: This, count: u32, handles: *const u64, one_range: i32, depth: *const u64) {
    let mut colors = Vec::with_capacity(count.min(8) as usize);
    for i in 0..count.min(8) as usize {
        let handle = if handles.is_null() {
            0
        } else if one_range != 0 {
            // SAFETY: the first handle; the others follow at the RTV step.
            unsafe { *handles + i as u64 * 128 }
        } else {
            // SAFETY: the title passes `count` handles.
            unsafe { *handles.add(i) }
        };
        colors.push(crate::descriptor::rtv_record(handle));
    }
    // SAFETY: a depth handle or null.
    let depth = (!depth.is_null()).then(|| crate::descriptor::dsv_record(unsafe { *depth })).flatten();
    with_state(this, |r| {
        r.colors = colors;
        r.depth = depth;
        r.pass_stands = false;
    });
}

impl Recording {
    /// Whether the draw goes through the pipeline's geometry program (its
    /// sizes), the input being triangles: a rectangle list, or a triangle
    /// list for a pipeline that has one. `None` for other draws; a
    /// rectangle list without a geometry program is dropped (counted).
    fn geometry_draw(&self) -> Result<Option<crate::metal::stream::GeometrySizes>, ()> {
        let sizes = crate::pipeline::metal_pipeline(self.pipeline as This).and_then(|p| p.geometry);
        match (self.topology, sizes) {
            (RECTANGLE_LIST, None) => Err(()),
            (RECTANGLE_LIST, Some(s)) => Ok(Some(s)),
            (t, Some(s)) if primitive(t) == Some(3) => Ok(Some(s)),
            _ => Ok(None),
        }
    }
}

extern "system" fn draw(this: This, vertices: u32, instances: u32, first: u32, first_instance: u32) {
    let local = super::local_draw_counts_on();
    if !local {
        super::count_draw();
    }
    with(this, |r| {
        if local {
            r.draws += 1;
        }
        if r.effect_left_out() {
            return;
        }
        if r.topology == RECTANGLE_LIST
            && let Some(p) = crate::pipeline::metal_pipeline(r.pipeline as This)
        {
            if p.rect_direct_vs {
                let rects = vertices / 3;
                if rects > 0 && instances > 0 && r.bind_draw().is_some() {
                    r.current.stream.draw(3, (first / 3) * 6, rects * 6, instances, first_instance);
                }
                return;
            }
            if !p.rect_inputs.is_empty() {
                let rects = vertices / 3;
                if rects > 0 && instances > 0 && r.bind_draw_rects(Some((rects, first))).is_some() {
                    r.current.stream.draw(3, 0, rects * 6, instances, first_instance);
                }
                return;
            }
        }
        let Ok(geometry) = r.geometry_draw() else {
            return;
        };
        let Some(kind) = primitive(r.topology).or(geometry.map(|_| 3)) else {
            return;
        };
        // A movie laid over all of the plane goes to a place of its own, and the title's is back for the next draw.
        let movie = (crate::metal::movie_place::may(r.topology, vertices, instances, first)).then(|| r.movie_viewport()).flatten();
        let titles = movie.map(|place| {
            r.pass_vp_dirty = true;
            std::mem::replace(&mut r.viewports[0], place)
        });
        if let Some(p) = r.bind_draw() {
            match geometry {
                Some(sizes) => r.current.stream.draw_geometry(sizes, None, vertices, instances, first, 0, first_instance),
                None => {
                    let emit = |s: &mut crate::metal::Stream| s.draw(kind, first, vertices, instances, first_instance);
                    emit(&mut r.current.stream);
                    r.draw_touched(p, &emit);
                }
            }
        }
        if let Some(titles) = titles {
            r.viewports[0] = titles;
            r.pass_vp_dirty = true;
        }
    });
}

extern "system" fn draw_indexed(this: This, indices: u32, instances: u32, first: u32, base: i32, first_instance: u32) {
    let local = super::local_draw_counts_on();
    if !local {
        super::count_draw();
    }
    with(this, |r| {
        if local {
            r.draws += 1;
        }
        if r.effect_left_out() {
            return;
        }
        if r.topology == RECTANGLE_LIST
            && crate::pipeline::metal_pipeline(r.pipeline as This).is_some_and(|p| p.rect_direct_vs)
        {
            static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                tracing::warn!("WINMAC_RECT_DIRECT_VS: unexpected DrawIndexedInstanced on direct rect-VS pipeline; skipping");
            }
            return;
        }
        let Ok(geometry) = r.geometry_draw() else {
            return;
        };
        let Some(kind) = primitive(r.topology).or(geometry.map(|_| 3)) else {
            return;
        };
        let Some((address, size, format)) = r.index else { return };
        crate::metal::pages::name_holding(address, u64::from(size));
        // R16_UINT (57) or R32_UINT (42).
        let wide = format == 42;
        let Some(place) = r.translate_cached(address, u64::from(size)) else { return };
        if let Some(p) = r.bind_draw() {
            match geometry {
                // The converter's emulation reads the indices from their
                // start, at the first index.
                Some(sizes) => {
                    let indices_at = crate::metal::stream::GeometryIndices { wide, address: place.gpu };
                    r.current.stream.draw_geometry(sizes, Some(indices_at), indices, instances, first, base, first_instance);
                    r.current.stream.fix_gpu(1, address, u64::from(size), Use::Indices);
                }
                None => {
                    let skip = u64::from(first) * if wide { 4 } else { 2 };
                    let offset = place.offset + skip;
                    let emit = |s: &mut crate::metal::Stream| {
                        s.draw_indexed(kind, indices, wide, (place.handle, offset), instances, base, first_instance);
                        s.fix_place_for(3, 4, address + skip, u64::from(size).saturating_sub(skip).max(1), place.gpu + skip, Use::Indices);
                    };
                    emit(&mut r.current.stream);
                    r.draw_touched(p, &emit);
                }
            }
        }
    });
}

extern "system" fn dispatch_mesh(this: This, x: u32, y: u32, z: u32) {
    let local = super::local_draw_counts_on();
    if !local {
        super::count_draw();
    }
    with(this, |r| {
        if local {
            r.draws += 1;
        }
        if r.effect_left_out() {
            return;
        }
        if let Some(p) = r.bind_draw().filter(|p| p.mesh) {
            let emit = |s: &mut crate::metal::Stream| s.draw_mesh([x, y, z], p.threads);
            emit(&mut r.current.stream);
            r.draw_touched(p, &emit);
        }
    });
}

extern "system" fn dispatch_mesh_x(this: This, x: u32, _flags: u64, _indirect: u64, _payload: u64) {
    dispatch_mesh(this, x, 1, 1);
}

/// `WINMAC_M4_VIS_ALIAS=3`: [`crate::metal::Stream::ANY_MEMORY`] for a dispatch of `p`, if its program finds title memory
/// through the page table.
fn any_memory(p: &crate::pipeline::metal::MetalPipeline) -> u64 {
    if !given::on() || !p.finds_memory {
        return 0;
    }
    given::count_anywhere();
    crate::metal::Stream::ANY_MEMORY
}

/// Whether a dispatch with title pipeline `pipeline` is held back, as the
/// D3D12 path holds it (`State::execute_indirect`, `State::dispatch`): the
/// acceleration-structure builder's in a frame it does not run whole
/// (`crate::pipeline::held_back`; partial runs leave garbage bounds in title
/// memory), and ray passes with nothing to trace.
fn held_back(pipeline: This) -> bool {
    crate::pipeline::held_back(pipeline) || crate::pipeline::ray_pass_left_out(pipeline, false)
}

/// `WINMAC_IND_ZEROS=1` (off unless set): an indirect call whose counts' memory is gone at submission runs nothing
/// ([`crate::metal::stream::Fix::Counts`]).
pub(crate) fn ind_zeros() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_IND_ZEROS"))
}

/// Whether the command buffer is committed before the indirect dispatch of
/// `pipeline`, and whether the encoding thread then waits for the GPU: `WINMAC_DRAIN_BEFORE=<hash
/// prefixes>[:cut]`. The group count of such a dispatch is filled in by GPU passes recorded just before it; in
/// the same command buffer the dispatch ran with a stale count (measured on the meshlet cull `4fb41636`, whose
/// draws then got no geometry in random frames: distant trees and buildings popping in a still view). Fences,
/// events and a tracked argument buffer did not help there; ending the command buffer and waiting does.
fn drain_before(pipeline: This) -> Option<bool> {
    static RULE: std::sync::OnceLock<(Vec<String>, bool)> = std::sync::OnceLock::new();
    let (hashes, wait) = RULE.get_or_init(|| {
        let v = std::env::var("WINMAC_DRAIN_BEFORE").unwrap_or_default();
        let (list, mode) = v.split_once(':').unwrap_or((v.as_str(), ""));
        let hashes: Vec<String> = list.split(',').map(|h| h.trim().to_owned()).filter(|h| !h.is_empty()).collect();
        if !hashes.is_empty() {
            tracing::info!(programs = ?hashes, wait = mode != "cut", "WINMAC_DRAIN_BEFORE: the command buffer is committed before these programs' indirect dispatches");
        }
        (hashes, mode != "cut")
    });
    if hashes.is_empty() {
        return None;
    }
    crate::pipeline::has_shader(pipeline, hashes).then_some(*wait)
}

/// `WINMAC_METAL_VIEW_BYTES=<hash>:<root parameter>:<byte offset>` (a diagnostic, off unless set): at every 128th
/// bind of compute or draw program `hash`, the bytes in title memory of the buffer view at that place of its
/// descriptor table are counted by value and the six most seen are logged, as the GPU's work up to the frame
/// before left them. For comparing what a program writes between two runs (a walk and a query, say). The table's
/// root parameter and the view's byte offset for `hash`, when this bind is one that logs.
fn view_bytes_of(hash: &str) -> Option<(u8, u64)> {
    static ASKED: std::sync::OnceLock<Option<(String, u8, u64)>> = std::sync::OnceLock::new();
    static BINDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let (asked, slot, offset) = ASKED
        .get_or_init(|| {
            let v = std::env::var("WINMAC_METAL_VIEW_BYTES").ok()?;
            let mut parts = v.trim().split(':');
            let hash = parts.next()?.to_owned();
            let slot = parts.next()?.parse().ok()?;
            let offset = parts.next()?;
            let offset = match offset.strip_prefix("0x") {
                Some(hex) => u64::from_str_radix(hex, 16).ok()?,
                None => offset.parse().ok()?,
            };
            tracing::info!("WINMAC_METAL_VIEW_BYTES: program {hash}, root parameter {slot}, byte offset {offset:#x}");
            Some((hash, slot, offset))
        })
        .as_ref()?;
    (asked == hash && BINDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 128 == 127).then_some((*slot, *offset))
}

/// `WINMAC_METAL_RT=only`: the GPU writes `len` bytes of title memory at `va` on list `list` (an answer
/// to the title's ask for a compacted size): told to the watch when the segment has run, as a copy's.
pub(crate) fn title_written(list: This, va: u64, len: usize) {
    if !list.is_null() {
        with(list, |r| r.current.gpu_writes.push((va as usize, len)));
    }
}

// The upscales the FidelityFX stand-in records (`WINMAC_FIDELITYFX_METALFX`).
/// `WINMAC_METAL_RT`: `f` records Metal structure builds into list `list`'s stream where the
/// title's call stands in it (after the commands recorded so far, outside any render pass),
/// and returns what the commands name, kept until the segment has run. Title memory `f`
/// places through `memory::translate` is pinned by the segment. False without a list.
pub(crate) fn structures(list: This, f: impl FnOnce(&mut Stream) -> Vec<crate::metal::rt::Kept>) -> bool {
    if list.is_null() {
        return false;
    }
    with(list, |r| {
        r.end_pass();
        if crate::mac_switches::drain_scope_diag() {
            r.drain_scope_state = 3;
        }
        // (What the builds read of the title's memory they name themselves: `Stream::NEAR`.)
        r.current.stream.barrier_own();
        let kept = f(&mut r.current.stream);
        r.current.stream.barrier_own();
        r.current.structures.extend(kept);
    });
    true
}

pub(crate) fn spatial_upscale(list: This, src: This, dst: This, input: [u32; 2], output: [u32; 2]) -> bool {
    if list.is_null() || !crate::resource::is_resource(src) || !crate::resource::is_resource(dst) {
        return false;
    }
    let (Some(source), Some(target)) = (crate::metal::texture::texture(src), crate::metal::texture::texture(dst)) else { return false };
    if source.handle == target.handle || input.contains(&0) || output.contains(&0)
        || input[0] > source.width || input[1] > source.height
        || output[0] > target.width || output[1] > target.height
        || source.kind != crate::metal::texture::kind::TWO || target.kind != crate::metal::texture::kind::TWO || target.usage & 2 == 0
    {
        return false;
    }
    with(list, |r| {
        r.flush_clears_for(src);
        r.flush_clears_for(dst);
        r.end_pass();
        r.fresh(&source);
        r.current.stream.barrier_own();
        r.current.stream.spatial_upscale(source.handle, target.handle, input, output);
        r.current.stream.barrier_own();
        target.gpu_wrote();
        r.current.keep.extend([source, target]);
        r.note_texback(dst);
    });
    true
}

pub(crate) fn temporal_upscale(list: This, desc: &crate::external::TemporalUpscale) -> bool {
    if list.is_null() || !crate::resource::is_resource(desc.color) || !crate::resource::is_resource(desc.output) {
        return false;
    }
    let (Some(color), Some(target)) = (crate::metal::texture::texture(desc.color), crate::metal::texture::texture(desc.output)) else { return false };
    if color.handle == target.handle
        || desc.input_size.contains(&0)
        || desc.output_size.contains(&0)
        || desc.input_size[0] > color.width
        || desc.input_size[1] > color.height
        || desc.output_size[0] > target.width
        || desc.output_size[1] > target.height
        || color.kind != crate::metal::texture::kind::TWO
        || target.kind != crate::metal::texture::kind::TWO
        || target.usage & 2 == 0
    {
        return false;
    }
    let opt_tex = |p: This| (!p.is_null() && crate::resource::is_resource(p)).then(|| crate::metal::texture::texture(p)).flatten();
    let depth = opt_tex(desc.depth);
    let motion = opt_tex(desc.motion);
    let exposure = opt_tex(desc.exposure);
    let reactive = opt_tex(desc.reactive);
    static LOGGED: std::sync::Once = std::sync::Once::new();
    LOGGED.call_once(|| {
        tracing::info!(
            input = ?desc.input_size,
            output = ?desc.output_size,
            max_render = ?desc.max_render,
            color_fmt = color.format,
            dst_fmt = target.format,
            depth_fmt = depth.as_ref().map(|t| t.format),
            motion_fmt = motion.as_ref().map(|t| t.format),
            exposure_fmt = exposure.as_ref().map(|t| t.format),
            reactive_fmt = reactive.as_ref().map(|t| t.format),
            mv_scale = ?desc.mv_scale,
            pre_exposure = desc.pre_exposure,
            sharpness = desc.sharpness,
            near_plane = desc.near_plane,
            far_plane = desc.far_plane,
            fov_deg = desc.fov_deg,
            delta_time = desc.delta_time,
            flags = format_args!("{:#x}", desc.flags),
            "MetalFX upscaling first dispatch"
        );
    });
    with(list, |r| {
        r.flush_clears_for(desc.color);
        if depth.is_some() { r.flush_clears_for(desc.depth); }
        if motion.is_some() { r.flush_clears_for(desc.motion); }
        if exposure.is_some() { r.flush_clears_for(desc.exposure); }
        if reactive.is_some() { r.flush_clears_for(desc.reactive); }
        r.flush_clears_for(desc.output);
        r.end_pass();
        r.fresh(&color);
        if let Some(ref d) = depth {
            r.fresh(d);
            r.use_depth_twin(d, crate::metal::texture::DEPTH, false);
        }
        if let Some(ref m) = motion { r.fresh(m); }
        if let Some(ref e) = exposure { r.fresh(e); }
        if let Some(ref rx) = reactive { r.fresh(rx); }
        r.current.stream.barrier_own();
        r.current.stream.temporal_upscale(
            color.handle,
            depth.as_ref().map_or(0, |t| t.handle),
            motion.as_ref().map_or(0, |t| t.handle),
            exposure.as_ref().map_or(0, |t| t.handle),
            reactive.as_ref().map_or(0, |t| t.handle),
            target.handle,
            desc.input_size,
            desc.output_size,
            desc.max_render,
            desc.jitter,
            desc.mv_scale,
            desc.pre_exposure,
            desc.sharpness,
            [desc.near_plane, desc.far_plane, desc.fov_deg, desc.delta_time],
            desc.flags,
        );
        r.current.stream.barrier_own();
        // `WINMAC_WIRE_OVERLAY`: the wires kept so far are drawn over the output right after this upscale,
        // in submission order (`metal::queue`), so before any pass recorded after it in this list.
        let wire_replay = crate::metal::wire_overlay::on()
            && depth.as_ref().is_some_and(|d| d.usage & 1 != 0 && d.resource_id != 0)
            && target.usage & 3 == 3;
        if wire_replay && let Some(ref d) = depth {
            r.current.wire_replay = Some(crate::metal::wire_overlay::Target {
                dst: target.handle,
                depth_resource_id: d.resource_id,
                input: desc.input_size,
                output: desc.output_size,
                jitter: desc.jitter,
                reversed: desc.flags & 0x8 != 0,
                near: desc.near_plane,
            });
        }
        target.gpu_wrote();
        r.current.keep.push(color);
        if let Some(d) = depth { r.current.keep.push(d); }
        if let Some(m) = motion { r.current.keep.push(m); }
        if let Some(e) = exposure { r.current.keep.push(e); }
        if let Some(rx) = reactive { r.current.keep.push(rx); }
        r.current.keep.push(target);
        r.note_texback(desc.output);
        if wire_replay {
            r.close_with(Vec::new());
        }
    });
    true
}

fn dispatch_with(this: This, asked: [u32; 3], flags: u32) {
    let local = super::local_draw_counts_on();
    with(this, |r| {
        if local {
            r.dispatches += 1;
        }
        if held_back(r.pipeline as This) || r.effect_not_run() {
            return;
        }
        let (mut form, mut groups, mut threads) = (None, asked, [0; 3]);
        // Flag 0x20: counted in threads, not groups (as `draw::State::dispatch_x`).
        if flags & 0x20 != 0 {
            match crate::pipeline::metal_counted(r.pipeline as This) {
                crate::pipeline::MetalCounted::Groups => {}
                crate::pipeline::MetalCounted::Form(p, group) => {
                    form = Some(p);
                    threads = asked;
                    groups = std::array::from_fn(|i| asked[i].div_ceil(group[i]));
                }
                crate::pipeline::MetalCounted::Missing(why) => {
                    crate::pipeline::stop_builder(why);
                    return;
                }
            }
        }
        if groups.contains(&0) && crate::mac_switches::metal_zero_group_skip() {
            ZERO_GROUP_SKIPS.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let Some(p) = crate::metal::metal()
            .and(form.or_else(|| crate::pipeline::metal_pipeline(r.pipeline as This)))
            .filter(|p| p.compute)
        else {
            return;
        };
        let defer_clears = crate::mac_switches::m4_defer_clears();
        if !defer_clears {
            r.flush_pending_clears("dispatch_with");
        } else if !r.pending_clears.is_empty() {
            note_defer_clear_stat(0, r.pending_clears.len() as u64);
        }
        r.end_pass();
        // Bindless compute shaders can read or UAV-write any texture.
        r.last_pass_stores.clear();
        r.discarded_targets.clear();
        r.thread_counts = threads;
        r.pending_twin_uses.clear();
        let heaps = r.heap_handles();
        let mut args = std::mem::take(&mut r.arg_buf);
        let mut arg_fixes = std::mem::take(&mut r.arg_fixes);
        let ok = r.arguments_into(p, 0, true, &mut args, &mut arg_fixes);
        r.thread_counts = [0; 3];
        if !ok {
            r.arg_buf = args;
            r.arg_fixes = arg_fixes;
            return;
        }
        // The structure builder DLL's copy/init kernel: copies 16-byte chunks
        // from `src` (words[16..18]) to `dst` (words[18..20]) and resets the root AABB only
        // when `flag` (words[21]) != 0. When `src == dst && flag == 0` it is a pure self-copy
        // no-op that otherwise burns ~13 ms/frame running the page-table loop.
        if p.stages.len() == 1
            && p.stages[0].0.hash == "c42a31951201f9a0"
            && arg_fixes.is_empty()
            && args.len() >= 88
        {
            let w = |i: usize| u32::from_le_bytes(args[i * 4..i * 4 + 4].try_into().unwrap());
            let src_lo = w(16);
            let src_hi = w(17) & 0xffff;
            let dst_lo = w(18);
            let dst_hi = w(19) & 0xffff;
            let flag = w(21);
            if src_lo == dst_lo && src_hi == dst_hi && flag == 0 {
                r.arg_buf = args;
                r.arg_fixes = arg_fixes;
                return;
            }
        }
        if defer_clears {
            r.flush_clears_for_pending_twins();
        }
        r.apply_pending_twin_uses();
        let early_mode = crate::mac_switches::early_compute_opt();
        let mid_mode = crate::mac_switches::mid_compute_opt();
        let mid = (mid_mode >= 1 && p.mid_no_auto_tier > 0 && p.mid_no_auto_tier <= mid_mode) || (crate::mac_switches::ind_compute_opt() && p.mid_no_auto_tier == 4);
        let now = (p.handle, !p.ordered_cs && early_mode >= 1 && (p.no_auto_barrier || mid));
        let wait = crate::pipeline::metal::ordered_at_change(r.last_compute, now);
        if wait {
            r.current.stream.barrier();
        }
        r.last_compute = crate::pipeline::metal::called(r.last_compute, now, wait);
        let called = [p.threads[0], p.threads[1], p.threads[2] | any_memory(p)];
        let whole = r.air_whole();
        if p.ordered_cs {
            // Ordered work must stay outside the optionally sorted early-compute epoch.
            r.current.stream.dispatch(p.handle, called, heaps, &args, groups);
        } else if early_mode >= 1 && p.no_auto_barrier {
            static EARLY_TAGGED: AtomicU64 = AtomicU64::new(0);
            let n = EARLY_TAGGED.fetch_add(1, Ordering::Relaxed) + 1;
            if n == 1 || n == 200 || n == 5_000 {
                let (reordered_epochs, sorted_dispatches) = crate::metal::stream::early_compute_sort_stats();
                tracing::info!(
                    mode = early_mode,
                    tagged = n,
                    reordered_epochs,
                    sorted_dispatches,
                    "WINMAC_M4_EARLY_COMPUTE_OPT: early-compute dispatch stats"
                );
            }
            r.current.stream.dispatch_early(p.handle, called, heaps, &args, groups, true, early_mode >= 2);
        } else if early_mode >= 1 && mid {
            static MID_TAGGED: AtomicU64 = AtomicU64::new(0);
            let n = MID_TAGGED.fetch_add(1, Ordering::Relaxed) + 1;
            if n == 1 || n == 200 || n == 5_000 {
                tracing::info!(
                    mode = mid_mode,
                    ind = crate::mac_switches::ind_compute_opt(),
                    tagged = n,
                    "WINMAC_M4_MID_COMPUTE_OPT: mid/late-compute no-auto-barrier dispatch stats"
                );
            }
            // Strictly order-preserving (`sort_epoch = false`): elides synthetic bar_auto only.
            r.current.stream.dispatch_early(p.handle, called, heaps, &args, groups, true, false);
        } else {
            r.current.stream.dispatch(p.handle, called, heaps, &args, groups);
        }
        r.current.stream.fix_bytes(&arg_fixes);
        if p.ordered_cs {
            r.current.stream.barrier();
        }
        if let Some(back) = whole {
            back.record(&mut r.current.stream);
        }
        if crate::mac_switches::drain_scope_diag() {
            r.drain_scope_state = 3;
        }
        r.arg_buf = args;
        r.arg_fixes = arg_fixes;
        r.ambient(p);
        r.alpha_light(p);
        r.cloud_motion(p);
    });
}

extern "system" fn dispatch(this: This, x: u32, y: u32, z: u32) {
    if !super::local_draw_counts_on() {
        super::count_dispatch();
    }
    dispatch_with(this, [x, y, z], 0);
}

extern "system" fn dispatch_x(this: This, x: u32, y: u32, z: u32, flags: u32) {
    if !super::local_draw_counts_on() {
        super::count_dispatch();
    }
    dispatch_with(this, [x, y, z], flags);
}

extern "system" fn barrier(this: This, count: u32, barriers: *const super::Barrier) -> u32 {
    record_barriers(this, count, barriers);
    // SAFETY: the title passes `count` barriers.
    free_answers(this, |free| unsafe { barriers_free(count, barriers, free) });
    0
}

/// Notes in the stream what a call of the title lets its programs and draws at (`metal::answers`), behind what the call
/// itself recorded: `found` names it to the function it is given.
fn free_answers(this: This, found: impl FnOnce(&mut dyn FnMut(Freed))) {
    if !answers::on() {
        return;
    }
    // More than these are taken for everything.
    let (mut freed, mut count) = ([Freed::All; 16], 0);
    found(&mut |what| {
        if what == Freed::All || count == freed.len() {
            (freed[0], count) = (Freed::All, 1);
        } else if freed[..count] != [Freed::All] {
            freed[count] = what;
            count += 1;
        }
    });
    if count != 0 {
        with_state(this, |r| freed[..count].iter().for_each(|&what| r.current.stream.note_free(what)));
    }
}

/// The bytes of the buffer a barrier named, as its list is submitted; `None`: a texture. Everything for what is no
/// resource of ours.
pub(crate) fn named_bytes(resource: usize) -> Option<(u64, u64)> {
    let resource = resource as This;
    if !crate::resource::is_resource(resource) {
        return Some((0, u64::MAX));
    }
    crate::resource::buffer_bytes(resource).map(|(at, len)| (at as u64, len))
}

/// What a call of `ResourceBarrier` frees: the resources it names, and everything if one names none.
///
/// # Safety
/// `barriers` points to `count` barriers or is null.
unsafe fn barriers_free(count: u32, barriers: *const super::Barrier, free: &mut dyn FnMut(Freed)) {
    const BEGIN_ONLY: u32 = 1;
    if count == 0 || barriers.is_null() {
        return free(Freed::All);
    }
    // SAFETY: as the caller says.
    for b in unsafe { std::slice::from_raw_parts(barriers, count as usize) } {
        let transition = b.kind == 0;
        if b.flags & BEGIN_ONLY != 0 || (transition && !answers::legacy_frees((b.last as u32) & 0x01ff_ffff)) {
            continue;
        }
        free(if b.kind == 1 || b.first.is_null() { Freed::All } else { Freed::Named(b.first as usize) });
    }
}

/// What a call of `Barrier` frees, as [`barriers_free`]. A texture barrier frees nothing; a call that is too long to be read
/// or of a kind nobody knows everything. `WINMAC_METAL_BARRIER_GROUPS` does not count here: it says what a barrier orders for
/// Metal, and this what the title may read.
///
/// # Safety
/// `groups` points to `count` groups, each with its records, or is null.
unsafe fn groups_free(count: u32, groups: *const u8, free: &mut dyn FnMut(Freed)) {
    if count == 0 || count > GROUPS_READ || groups.is_null() {
        return free(Freed::All);
    }
    // SAFETY: as the caller says.
    for g in unsafe { std::slice::from_raw_parts(groups.cast::<BarrierGroup>(), count as usize) } {
        let (len, at) = match g.kind {
            GROUP_TEXTURE => continue,
            GROUP_GLOBAL => (GLOBAL_RECORD_LEN, None),
            GROUP_BUFFER => (BUFFER_RECORD.0, Some(BUFFER_RECORD.1)),
            _ => return free(Freed::All),
        };
        if g.count == 0 {
            continue;
        }
        if g.records.is_null() || g.count > RECORDS_READ {
            return free(Freed::All);
        }
        for i in 0..g.count as usize {
            // SAFETY: `g.count` records of `len` bytes: SyncAfter at 4, AccessAfter at 12, a buffer's resource at `at`.
            let (sync, access, resource) = unsafe {
                let record = g.records.add(i * len);
                let word = |at: usize| record.add(at).cast::<u32>().read_unaligned();
                (word(4), word(12), at.map_or(0, |at| record.add(at).cast::<usize>().read_unaligned()))
            };
            if answers::enhanced_frees(sync, access) {
                free(if resource == 0 { Freed::All } else { Freed::Named(resource) });
            }
        }
    }
}

fn record_barriers(this: This, count: u32, barriers: *const super::Barrier) {
    let mut syncs: Vec<(Arc<MetalTexture>, bool)> = Vec::new();
    let mut touched: Vec<This> = Vec::new();
    let mut global_barrier = count == 0 || barriers.is_null();
    // Why it is global, for the log: 1 none given, 2 aliasing, 4 no resource, 8 a depth twin.
    let mut global_why = u8::from(global_barrier);
    let mut need_barrier = global_barrier;
    // Fragment-only legacy transition tracking for WINMAC_METAL4_TBDR_OVERLAP=1.
    // Only true when every active transition targets strictly Fragment/ROP/Depth states.
    const LEGACY_FRAG_ONLY_STATES: u32 = 0x4 | 0x10 | 0x20 | 0x80; // RT | DSW | DSR | PSR
    let mut frag_only = !global_barrier;
    if count > 0 && !barriers.is_null() {
        const BEGIN_ONLY: u32 = 1;
        const UAV: u32 = 0x8;
        // Pure texture read-only states (excluding COMMON=0, buffer-only states
        // VERTEX/INDEX/STREAM_OUT/INDIRECT_ARGUMENT, write states, and raytracing AS).
        const TEXTURE_READ_ONLY: u32 = 0x20 | 0x40 | 0x80 | 0x800 | 0x2000;
        let pure_tex_read = |s: u32| s != 0 && (s & !TEXTURE_READ_ONLY) == 0;
        // SAFETY: the title passes `count` barriers.
        let list = unsafe { std::slice::from_raw_parts(barriers, count as usize) };
        for b in list {
            if b.flags & BEGIN_ONLY != 0 {
                continue;
            }
            if b.kind != 0 {
                // Aliasing (1) or UAV (2) barrier.
                need_barrier = true;
                frag_only = false;
                if b.kind == 1 || b.first.is_null() {
                    global_why |= if b.kind == 1 { 2 } else { 4 };
                    global_barrier = true;
                } else {
                    touched.push(b.first);
                }
                continue;
            }
            let before = ((b.second >> 32) as u32) & 0x01ff_ffff;
            let after = (b.last as u32) & 0x01ff_ffff;
            if pure_tex_read(before) && pure_tex_read(after) {
                continue;
            }
            need_barrier = true;
            if after == 0 || (after & !LEGACY_FRAG_ONLY_STATES) != 0 {
                frag_only = false;
            }
            if b.first.is_null() {
                global_why |= 4;
                global_barrier = true;
                frag_only = false;
                continue;
            }
            touched.push(b.first);
            let before_uav = before & UAV != 0;
            let after_uav = after & UAV != 0;
            if before_uav != after_uav
                && let Some(t) = crate::metal::texture::texture(b.first)
                && format::has_depth(t.format)
                && t.twin_at_barrier(before_uav)
            {
                let to_depth = before_uav && !after_uav;
                static LOG_TWIN: AtomicU64 = AtomicU64::new(0);
                if LOG_TWIN.fetch_add(1, Ordering::Relaxed) < 12 {
                    tracing::warn!(
                        to_depth,
                        before = format_args!("{before:#x}"),
                        after = format_args!("{after:#x}"),
                        console = t.console_format,
                        fmt = t.format,
                        w = t.width,
                        h = t.height,
                        "metal: depth twin sync"
                    );
                }
                syncs.push((t, to_depth));
                global_why |= 8;
                global_barrier = true;
            }
        }
    }
    if !need_barrier && syncs.is_empty() {
        return;
    }
    const WHY: [&str; 9] = [
        "barrier",
        "barrier: none given",
        "barrier: aliasing",
        "barrier: none given, aliasing",
        "barrier: no resource",
        "barrier: none given, no resource",
        "barrier: aliasing, no resource",
        "barrier: none given, aliasing, no resource",
        "barrier: depth twin",
    ];
    let diag_tag = if clamp_hoist_diag_on() {
        if !syncs.is_empty() { BAR_DIAG_ORIG_DEPTH_TWIN } else { BAR_DIAG_ORIG_LEGACY_RB }
    } else {
        0
    };
    barrier_apply(
        this,
        global_barrier.then_some(WHY[usize::from(global_why.min(8))]),
        need_barrier,
        &touched,
        syncs,
        false,
        false,
        frag_only && !global_barrier,
        &[],
        &[],
        &[],
        diag_tag,
        (None, given::on().then(given::changed).filter(|_| given::none())),
    );
}

/// What a barrier does to the recording: `global` (and why, for the log) when it may be about anything, else
/// about the resources `touched`. `ends_pass`: the open pass ends whatever its targets are. `clears_wait`: a
/// clear waiting for the next pass on one of `touched` goes on waiting (except any resource in `clear_flush`,
/// which is transitioning out of render-target/depth-write access and must execute before this barrier).
/// `frag_only`: under `WINMAC_METAL4_TBDR_OVERLAP=1`, emits `BARRIER_FRAG_WORD` so the next `K_PASS` waits at
/// `MTLStageFragment` instead of `M4_RENDER_ALL`. `discards`: texture ranges discarded by this barrier. `narrow`: all it is
/// about has one GPU address ([`crate::metal::Stream::barrier_narrow`]).
#[allow(clippy::too_many_arguments)]
fn barrier_apply(
    this: This,
    global: Option<&'static str>,
    need_barrier: bool,
    touched: &[This],
    syncs: Vec<(Arc<MetalTexture>, bool)>,
    ends_pass: bool,
    clears_wait: bool,
    frag_only: bool,
    discards: &[DiscardRange],
    uav_discards: &[DiscardRange],
    clear_flush: &[This],
    diag_tag: u64,
    (narrow, near): (Option<u64>, Option<u64>),
) {
    with_state(this, |r| {
        if let Some(why) = global {
            r.flush_pending_clears(why);
            r.end_pass();
            r.last_pass_stores.clear();
        } else {
            if !r.pending_clears.is_empty() {
                if !clears_wait {
                    for &res in touched {
                        r.flush_clears_for(res);
                    }
                } else if crate::mac_switches::m4_defer_clears() {
                    r.flush_clears_for_any(clear_flush);
                } else {
                    for &res in clear_flush {
                        r.flush_clears_for(res);
                    }
                }
            }
            if ends_pass {
                r.end_pass();
            } else if r.pass.is_some()
                && touched.iter().any(|&res| {
                    let direct = r.colors.iter().flatten().any(|c| c.resource == res)
                        || r.depth.is_some_and(|d| d.resource == res);
                    if direct {
                        return true;
                    }
                    let Some(th) = crate::metal::texture::texture(res).map(|t| t.handle) else {
                        return false;
                    };
                    r.colors
                        .iter()
                        .flatten()
                        .any(|c| crate::metal::texture::texture(c.resource).is_some_and(|t| t.handle == th))
                        || r.depth.is_some_and(|d| {
                            crate::metal::texture::texture(d.resource).is_some_and(|t| t.handle == th)
                        })
                })
            {
                r.end_pass();
            }
        }
        if !discards.is_empty() {
            for &d in discards {
                r.note_discard(d);
            }
        }
        if need_barrier {
            let emit_frag = frag_only && syncs.is_empty() && tbdr_overlap_opt();
            if global.is_none() && (narrow.is_some() || given::on()) {
                r.current.stream.barrier_about(emit_frag, diag_tag, narrow.filter(|_| syncs.is_empty()), near);
            } else if diag_tag != 0 {
                r.current.stream.barrier_with_diag(emit_frag, diag_tag);
            } else if emit_frag {
                r.current.stream.barrier_frag_only();
            } else {
                r.current.stream.barrier();
            }
            if emit_frag {
                note_tbdr_stat(2);
            }
        }
        for (t, to_depth) in syncs {
            let side = if to_depth { crate::metal::texture::DEPTH } else { crate::metal::texture::TWIN };
            r.use_depth_twin(&t, side, !to_depth);
        }
        if !uav_discards.is_empty() {
            r.handle_pengvin_uav_discards(uav_discards, true);
        }
    });
}

/// `WINMAC_METAL_BARRIER_GROUPS=1`: the title's barrier groups are read for the textures they name. Off unless
/// set: a group call is then a barrier about everything, as before.
///
/// The records' layout: the title
/// records its orderings as groups only, PC `D3D12_BARRIER_GROUP`s of buffer and texture barriers. A D3D12 host
/// would take them as they are; here they only say what a barrier is about. As a barrier about everything, each ran
/// every waiting clear as a pass of its own. Each frame the title clears its back buffer, states a barrier on
/// it (to a shader's read and back, in one call) and draws the frame into it with one quad: the clear was a
/// pass that stored the target for the next to load. In the menus and on the loading screens the back buffer
/// is 3840x2160, in the game 1280x720.
fn barrier_groups_read() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_METAL_BARRIER_GROUPS"))
}

/// `WINMAC_METAL_ENHANCED_BARRIER_OPT=1` (off by default): reads `SyncBefore/After`, `AccessBefore/After` and `Flags`
/// of the D3D12 enhanced barrier groups, and the flags of the console's pipeline syncs. The names and values are those of
/// Microsoft's public Enhanced Barriers specification (D3D12_BARRIER_SYNC, D3D12_BARRIER_ACCESS, `d3d12.h`).
///
/// What it leaves out loses nothing:
/// 1. Never a RAW, WAR, WAW, UAV or acceleration structure write, a `COMMON (0)` access, a `NO_ACCESS (0x8000_0000)`
///    aliasing barrier with non-zero syncs, a split barrier (`0x8000_0000`), a `DISCARD` barrier with non-zero syncs, or
///    a UAV transition of a depth twin.
/// 2. A single record only when `SyncBefore == NONE (0)` or `SyncAfter == NONE (0)` (no execution dependency by the
///    specification; aliasing barriers set both syncs) or when both `AccessBefore` and `AccessAfter` only read (`!= 0`,
///    no write/COMMON/NO_ACCESS bits, no `DISCARD` flag).
/// 3. When every record of a call is left out (and no depth twin needs a sync), so are `K_BARRIER`, `end_pass()` and
///    `flush_pending_clears()`.
/// 4. When the records left are strictly compute/copy `GROUP_BUFFER` barriers without a graphics sync stage, `K_BARRIER`
///    is recorded without `ends_pass = true`.
/// 5. Of the console's pipeline syncs only those without flags, or whose flags only renew caches (the title profile's
///    `[console_sync]`).
fn enhanced_barrier_opt() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_ENHANCED_BARRIER_OPT");
        if on {
            tracing::info!(
                "WINMAC_METAL_ENHANCED_BARRIER_OPT=1: filtering provably no-op D3D12 Enhanced Barriers and cache-only console syncs"
            );
        }
        on
    })
}

/// `D3D12_BARRIER_GROUP` as the title builds it.
#[repr(C)]
struct BarrierGroup {
    kind: u32,
    count: u32,
    records: *const u8,
}
const _: () = assert!(size_of::<BarrierGroup>() == 16);
const GROUP_GLOBAL: u32 = 0;
const GROUP_TEXTURE: u32 = 1;
const GROUP_BUFFER: u32 = 2;
/// Record sizes and field offsets, as `d3d12.h` lays the structs out:
/// - `D3D12_GLOBAL_BARRIER`  (16 B): SyncBefore(+0), SyncAfter(+4), AccessBefore(+8), AccessAfter(+12).
/// - `D3D12_TEXTURE_BARRIER` (64 B): header(+0..16), LayoutBefore(+16), LayoutAfter(+20), pResource(+24), Subresources(+32..56), Flags(+56).
/// - `D3D12_BUFFER_BARRIER`  (40 B): header(+0..16), pResource(+16), Offset(+24), Size(+32).
const GLOBAL_RECORD_LEN: usize = 16;
const TEXTURE_RECORD: (usize, usize) = (64, 24);
const TEXTURE_FLAGS_OFFSET: usize = 56;
const BUFFER_RECORD: (usize, usize) = (40, 16);
/// `D3D12_BARRIER_SYNC` constants.
const BARRIER_SYNC_NONE: u32 = 0;
/// Any sync stage that can touch an open graphics render pass (plus `ALL` and `SPLIT`).
const BARRIER_SYNC_GRAPHICS_OR_SPLIT: u32 = 0x1 // ALL
    | 0x2 // DRAW
    | 0x4 // INDEX_INPUT
    | 0x8 // VERTEX_SHADING
    | 0x10 // PIXEL_SHADING
    | 0x20 // DEPTH_STENCIL
    | 0x40 // RENDER_TARGET
    | 0x1000 // ALL_SHADING
    | 0x2000 // NON_PIXEL_SHADING
    | 0x8000_0000; // SPLIT
/// `D3D12_BARRIER_ACCESS` constants.
const BARRIER_ACCESS_UAV: u32 = 0x10;
/// Strictly read-only access bits (excludes `COMMON=0`, `NO_ACCESS=0x8000_0000`, and every write bit).
const BARRIER_ACCESS_READ_ONLY: u32 = 0x1 // VERTEX_BUFFER
    | 0x2 // CONSTANT_BUFFER
    | 0x4 // INDEX_BUFFER
    | 0x40 // DEPTH_STENCIL_READ
    | 0x80 // SHADER_RESOURCE
    | 0x200 // INDIRECT_ARGUMENT / PREDICATION
    | 0x800 // COPY_SOURCE
    | 0x2000 // RESOLVE_SOURCE
    | 0x4000 // RAYTRACING_ACCELERATION_STRUCTURE_READ
    | 0x1_0000; // SHADING_RATE_SOURCE
/// `D3D12_TEXTURE_BARRIER_FLAG_DISCARD`.
const TEXTURE_BARRIER_FLAG_DISCARD: u32 = 0x1;
/// `D3D12_BARRIER_LAYOUT` constants.
const BARRIER_LAYOUT_UNDEFINED: u32 = 0xffff_ffff;
const BARRIER_LAYOUT_RENDER_TARGET: u32 = 2;
const BARRIER_LAYOUT_DEPTH_STENCIL_WRITE: u32 = 4;
/// `D3D12_BARRIER_ACCESS_RENDER_TARGET (0x8) | D3D12_BARRIER_ACCESS_DEPTH_STENCIL_WRITE (0x20)`.
const BARRIER_ACCESS_RT_OR_DSW: u32 = 0x8 | 0x20;
/// `D3D12_BARRIER_ACCESS_NO_ACCESS`.
const BARRIER_ACCESS_NO_ACCESS: u32 = 0x8000_0000;
/// `D3D12_BARRIER_SYNC` allowlist of post-geometry stages that NEVER read from a subsequent
/// render pass's vertex/mesh/object/index/indirect (`TA`) stage. Any `SyncAfter` bit outside
/// this allowlist (including `ALL`, `DRAW`, `INDEX_INPUT`, `VERTEX_SHADING`, `EXECUTE_INDIRECT`,
/// `ALL_SHADING`, `NON_PIXEL_SHADING`, `PREDICATION`, `SPLIT`, or a bit the specification does not name)
/// conservatively forces a full `M4_RENDER_ALL` barrier.
const BARRIER_SYNC_FRAG_SAFE: u32 = 0x10 // PIXEL_SHADING
    | 0x20 // DEPTH_STENCIL
    | 0x40 // RENDER_TARGET
    | 0x80 // COMPUTE_SHADING
    | 0x100 // RAYTRACING
    | 0x200 // COPY
    | 0x400; // RESOLVE
/// `D3D12_BARRIER_SYNC` bits that may synchronize an `ExecuteIndirect` argument read (`ALL`, `EXECUTE_INDIRECT`, `SPLIT`).
const BARRIER_SYNC_INDIRECT_UNSAFE: u32 = 0x1 | 0x800 | 0x8000_0000;
/// Strict `D3D12_BARRIER_ACCESS` allowlist: known non-indirect-argument access bits.
/// Strictly excludes `COMMON (0)`, `INDIRECT_ARGUMENT / PREDICATION (0x200)`, and any undocumented bits.
const BARRIER_ACCESS_NO_INDIRECT_SAFE: u32 = 0x1 // VERTEX_BUFFER
    | 0x2 // CONSTANT_BUFFER
    | 0x4 // INDEX_BUFFER
    | 0x8 // RENDER_TARGET
    | 0x10 // UNORDERED_ACCESS
    | 0x20 // DEPTH_STENCIL_WRITE
    | 0x40 // DEPTH_STENCIL_READ
    | 0x80 // SHADER_RESOURCE
    | 0x100 // STREAM_OUTPUT
    | 0x400 // COPY_DEST
    | 0x800 // COPY_SOURCE
    | 0x1000 // RESOLVE_DEST
    | 0x2000 // RESOLVE_SOURCE
    | 0x4000 // RAYTRACING_ACCELERATION_STRUCTURE_READ
    | 0x8000 // RAYTRACING_ACCELERATION_STRUCTURE_WRITE
    | 0x1_0000 // SHADING_RATE_SOURCE
    | 0x8000_0000; // NO_ACCESS

const BAR_DIAG_ORIG_ENHANCED: u64 = 1;
const BAR_DIAG_ORIG_ENH_UNREAD: u64 = 2;
const BAR_DIAG_ORIG_LEGACY_RB: u64 = 3;
const BAR_DIAG_ORIG_SYNC_TOP: u64 = 4;
const BAR_DIAG_ORIG_SYNC_BOT: u64 = 5;
const BAR_DIAG_ORIG_DEPTH_TWIN: u64 = 6;
/// Groups and records a call is read up to (the title's batch holds 256 groups); more, and it is about
/// everything.
const GROUPS_READ: u32 = 256;
const RECORDS_READ: u32 = 4096;

/// Barrier group calls, those read as about named resources only, and their texture and buffer records.
static GROUP_COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// Enhanced barrier records left out, whole `Barrier()` calls left out, and console syncs left out.
static ENHANCED_ELIDED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Pure predicate: whether a single D3D12 Enhanced Barrier record requires zero GPU barrier on Metal.
#[inline]
fn enhanced_record_is_noop(
    sync_before: u32,
    sync_after: u32,
    access_before: u32,
    access_after: u32,
    tex_flags: u32,
) -> bool {
    // Enhanced Barriers specification: `SYNC_NONE` on either side means that nothing is waited for or
    // nothing waits (e.g. a layout-only transition). Aliasing barriers always set both syncs, so they
    // are never left out here.
    if sync_before == BARRIER_SYNC_NONE || sync_after == BARRIER_SYNC_NONE {
        return true;
    }
    if tex_flags & TEXTURE_BARRIER_FLAG_DISCARD != 0 {
        return false;
    }
    let pure_read = |a: u32| a != 0 && (a & !BARRIER_ACCESS_READ_ONLY) == 0;
    pure_read(access_before) && pure_read(access_after)
}

/// Decodes a `D3D12_BARRIER_SUBRESOURCE_RANGE` (24 bytes at offset 32 of `D3D12_TEXTURE_BARRIER`)
/// into a conservative `DiscardRange`.
fn discard_range_from_subresources(
    resource: This,
    index_or_first_mip: u32,
    num_mips: u32,
    first_slice: u32,
    num_slices: u32,
    first_plane: u32,
    num_planes: u32,
) -> Option<DiscardRange> {
    let res = resource as usize;
    if num_mips == 0 {
        if index_or_first_mip == u32::MAX {
            return Some(DiscardRange {
                resource: res,
                mip_start: 0,
                mip_end: u16::MAX,
                slice_start: 0,
                slice_end: u16::MAX,
                planes: 0b11,
            });
        }
        let t = crate::metal::texture::texture(resource)?;
        let mips = t.mips.max(1);
        let layers = if t.kind == crate::metal::texture::kind::THREE { 1 } else { t.depth_or_layers.max(1) };
        let plane_stride = mips.saturating_mul(layers).max(1);
        let plane = index_or_first_mip / plane_stride;
        let rem = index_or_first_mip % plane_stride;
        let mip = u16::try_from(rem % mips).ok()?;
        let slice = u16::try_from(rem / mips).ok()?;
        let planes = match plane {
            0 => 0b01,
            1 => 0b10,
            _ => return None,
        };
        return Some(DiscardRange {
            resource: res,
            mip_start: mip,
            mip_end: mip.saturating_add(1),
            slice_start: slice,
            slice_end: slice.saturating_add(1),
            planes,
        });
    }
    let mip_start = u16::try_from(index_or_first_mip).ok()?;
    let mip_end = index_or_first_mip.saturating_add(num_mips).min(u32::from(u16::MAX)) as u16;
    let slice_start = u16::try_from(first_slice).ok()?;
    let slice_end = if num_slices == 0 || num_slices == u32::MAX {
        u16::MAX
    } else {
        first_slice.saturating_add(num_slices).min(u32::from(u16::MAX)) as u16
    };
    let np = if num_planes == 0 { 1 } else { num_planes.min(2) };
    let mut planes = 0u8;
    if first_plane == 0 {
        planes |= 0b01;
        if np >= 2 {
            planes |= 0b10;
        }
    } else if first_plane == 1 {
        planes |= 0b10;
    }
    if planes == 0 || mip_start >= mip_end || slice_start >= slice_end {
        return None;
    }
    Some(DiscardRange { resource: res, mip_start, mip_end, slice_start, slice_end, planes })
}

/// Decodes a `D3D12_DISCARD_REGION` passed to `DiscardResource(resource, region)`.
/// Rejects partial-rect discards (`NumRects != 0`) so untouched pixels are never lost.
unsafe fn discard_range_from_region(resource: This, region: *const u32) -> Option<DiscardRange> {
    let res = resource as usize;
    if region.is_null() {
        return Some(DiscardRange {
            resource: res,
            mip_start: 0,
            mip_end: u16::MAX,
            slice_start: 0,
            slice_end: u16::MAX,
            planes: 0b11,
        });
    }
    #[repr(C)]
    struct DiscardRegion {
        num_rects: u32,
        _pad: u32,
        _rects: *const super::Rect,
        first_subresource: u32,
        num_subresources: u32,
    }
    // SAFETY: caller passed a valid `D3D12_DISCARD_REGION`.
    let r = unsafe { region.cast::<DiscardRegion>().read_unaligned() };
    if r.num_rects != 0 || r.num_subresources == 0 {
        return None;
    }
    if r.num_subresources == 1 {
        return discard_range_from_subresources(resource, r.first_subresource, 0, 0, 0, 0, 0);
    }
    let t = crate::metal::texture::texture(resource)?;
    let mips = t.mips.max(1);
    let layers = if t.kind == crate::metal::texture::kind::THREE { 1 } else { t.depth_or_layers.max(1) };
    let plane_stride = mips.saturating_mul(layers).max(1);
    let total_planes = if format::has_stencil(t.format) { 2 } else { 1 };
    if r.first_subresource == 0 && r.num_subresources >= plane_stride.saturating_mul(total_planes) {
        return Some(DiscardRange {
            resource: res,
            mip_start: 0,
            mip_end: u16::MAX,
            slice_start: 0,
            slice_end: u16::MAX,
            planes: 0b11,
        });
    }
    if r.first_subresource == 0 && r.num_subresources == plane_stride {
        return Some(DiscardRange {
            resource: res,
            mip_start: 0,
            mip_end: u16::MAX,
            slice_start: 0,
            slice_end: u16::MAX,
            planes: 0b01,
        });
    }
    if total_planes == 2 && r.first_subresource == plane_stride && r.num_subresources == plane_stride {
        return Some(DiscardRange {
            resource: res,
            mip_start: 0,
            mip_end: u16::MAX,
            slice_start: 0,
            slice_end: u16::MAX,
            planes: 0b10,
        });
    }
    // Contiguous mip range inside a single slice & plane.
    let plane = r.first_subresource / plane_stride;
    let rem = r.first_subresource % plane_stride;
    let slice = rem / mips;
    let mip = rem % mips;
    if plane < total_planes && mip.saturating_add(r.num_subresources) <= mips {
        let mip_start = u16::try_from(mip).ok()?;
        let mip_end = u16::try_from(mip + r.num_subresources).ok()?;
        let s = u16::try_from(slice).ok()?;
        return Some(DiscardRange {
            resource: res,
            mip_start,
            mip_end,
            slice_start: s,
            slice_end: s.saturating_add(1),
            planes: if plane == 0 { 0b01 } else { 0b10 },
        });
    }
    None
}

struct EnhancedGroupPlan {
    textures: Vec<This>,
    records: [u64; 2],
    need_barrier: bool,
    global: Option<&'static str>,
    ends_pass: bool,
    elided_records: u64,
    syncs: Vec<(Arc<MetalTexture>, bool)>,
    frag_only: bool,
    discards: Vec<DiscardRange>,
    /// Separate pool-UAV discard list for `WINMAC_ALIAS_UAV_DISCARD_*` (never touches `TBDR_DISCARD_OPT`).
    uav_discards: Vec<DiscardRange>,
    /// Textures transitioning out of RT/DSW write access whose deferred `PendingClear` must flush
    /// before this barrier executes so downstream bindless readers never race with a deferred clear.
    clear_flush: Vec<This>,
    /// True when any `D3D12_GLOBAL_BARRIER` (`GROUP_GLOBAL`) is present, requiring every parked
    /// `PendingClear` to flush before the barrier so bindless readers/writers never race.
    clear_flush_all: bool,
    /// Optional 28-bit `K_BARRIER` diagnostic tag (`WINMAC_M4_CLAMP_HOIST_DIAG=1`; 0 when off).
    diag_tag: u64,
}

/// Pure predicate: whether a `D3D12_TEXTURE_BARRIER` record requires flushing any deferred
/// `PendingClear` on `resource` (or its alias-pool overlap) BEFORE the barrier executes.
#[inline]
fn barrier_flushes_pending_clear(
    access_after: u32,
    layout_before: u32,
    layout_after: u32,
    flags: u32,
    defer_clears: bool,
) -> bool {
    if access_after != BARRIER_ACCESS_NO_ACCESS
        && (access_after == 0 || (access_after & !BARRIER_ACCESS_RT_OR_DSW) != 0)
    {
        return true;
    }
    if !defer_clears {
        return false;
    }
    if flags & TEXTURE_BARRIER_FLAG_DISCARD != 0 || layout_before == BARRIER_LAYOUT_UNDEFINED {
        return true;
    }
    access_after == BARRIER_ACCESS_NO_ACCESS
        && !matches!(
            layout_after,
            BARRIER_LAYOUT_RENDER_TARGET | BARRIER_LAYOUT_DEPTH_STENCIL_WRITE
        )
}

/// Parses all `D3D12_BARRIER_GROUP` entries (Global, Texture, Buffer).
/// - When `elide_noops` is true (`WINMAC_METAL_ENHANCED_BARRIER_OPT=1`), elides provably no-op
///   `SYNC_NONE` and read-to-read records while keeping every active hazard and depth-twin sync.
/// - When `elide_noops` is false (`WINMAC_TBDR_DISCARD_OPT=1` / `WINMAC_METAL4_TBDR_OVERLAP=1` /
///   `WINMAC_M4_DEFER_CLEARS=1`), preserves every barrier conservatively while still tracking
///   `frag_only`, `discards`, and scoped `PendingClear` survival.
///
/// # Safety
/// Each group's `records` is null or points to `count` valid records of its declared kind.
#[cfg_attr(not(test), allow(dead_code))]
unsafe fn analyze_barrier_groups(
    groups: &[BarrierGroup],
    elide_noops: bool,
    collect_discards: bool,
) -> Result<EnhancedGroupPlan, &'static str> {
    // SAFETY: forwarded directly from caller.
    unsafe { analyze_barrier_groups_with(groups, elide_noops, collect_discards, false) }
}

/// Inner implementation of [`analyze_barrier_groups`] with explicit `defer_clears` hardening.
///
/// # Safety
/// Each group's `records` is null or points to `count` valid records of its declared kind.
#[cfg_attr(not(test), allow(dead_code))]
unsafe fn analyze_barrier_groups_with(
    groups: &[BarrierGroup],
    elide_noops: bool,
    collect_discards: bool,
    defer_clears: bool,
) -> Result<EnhancedGroupPlan, &'static str> {
    // SAFETY: forwarded directly from caller.
    unsafe { analyze_barrier_groups_diag(groups, elide_noops, collect_discards, defer_clears, false) }
}

/// Inner implementation with optional `WINMAC_M4_CLAMP_HOIST_DIAG=1` barrier tagging.
///
/// # Safety
/// Each group's `records` is null or points to `count` valid records of its declared kind.
#[cfg_attr(not(test), allow(dead_code))]
unsafe fn analyze_barrier_groups_diag(
    groups: &[BarrierGroup],
    elide_noops: bool,
    collect_discards: bool,
    defer_clears: bool,
    diag_on: bool,
) -> Result<EnhancedGroupPlan, &'static str> {
    // SAFETY: forwarded directly from caller.
    unsafe { analyze_barrier_groups_full(groups, elide_noops, collect_discards, false, defer_clears, diag_on) }
}

/// Inner implementation with optional `WINMAC_M4_CLAMP_HOIST_DIAG=1` and separate `uav_discards`.
///
/// # Safety
/// Each group's `records` is null or points to `count` valid records of its declared kind.
unsafe fn analyze_barrier_groups_full(
    groups: &[BarrierGroup],
    elide_noops: bool,
    collect_discards: bool,
    collect_uav_discards: bool,
    defer_clears: bool,
    diag_on: bool,
) -> Result<EnhancedGroupPlan, &'static str> {
    let mut plan = EnhancedGroupPlan {
        textures: Vec::new(),
        records: [0; 2],
        need_barrier: false,
        global: None,
        ends_pass: false,
        elided_records: 0,
        syncs: Vec::new(),
        frag_only: true,
        discards: Vec::new(),
        uav_discards: Vec::new(),
        clear_flush: Vec::new(),
        clear_flush_all: false,
        diag_tag: 0,
    };
    let mut sa_or = 0u32;
    let mut has_sa0 = false;
    let mut has_global = false;
    let mut has_com_ind = false;
    let mut has_dtwin = false;
    let mut b35_cand = true;
    let read_u32 = |base: *const u8, off: usize| -> u32 {
        // SAFETY: caller validated record length covers `off + 4`.
        unsafe { base.add(off).cast::<u32>().read_unaligned() }
    };
    for g in groups {
        if g.count == 0 {
            continue;
        }
        if g.records.is_null() || g.count > RECORDS_READ {
            return Err("barrier group: not read");
        }
        match g.kind {
            GROUP_GLOBAL => {
                for i in 0..g.count as usize {
                    // SAFETY: `g.count` records of `GLOBAL_RECORD_LEN` (16) bytes.
                    let rec = unsafe { g.records.add(i * GLOBAL_RECORD_LEN) };
                    let (sb, sa, ab, aa) = (read_u32(rec, 0), read_u32(rec, 4), read_u32(rec, 8), read_u32(rec, 12));
                    if defer_clears {
                        plan.clear_flush_all = true;
                    }
                    if !defer_clears && elide_noops && enhanced_record_is_noop(sb, sa, ab, aa, 0) {
                        plan.elided_records += 1;
                    } else {
                        plan.need_barrier = true;
                        plan.ends_pass = true;
                        plan.clear_flush_all = true;
                        if sa == 0 || (sa & !BARRIER_SYNC_FRAG_SAFE) != 0 {
                            plan.frag_only = false;
                        }
                        if plan.global.is_none() {
                            plan.global = Some("barrier group: global");
                        }
                        if diag_on {
                            has_global = true;
                            b35_cand = false;
                            sa_or |= sa;
                            if sa == 0 {
                                has_sa0 = true;
                            }
                            if aa == 0 || (aa & !BARRIER_ACCESS_NO_INDIRECT_SAFE) != 0 {
                                has_com_ind = true;
                            }
                        }
                    }
                }
            }
            GROUP_TEXTURE => {
                plan.records[0] += u64::from(g.count);
                for i in 0..g.count as usize {
                    // SAFETY: `g.count` records of `TEXTURE_RECORD.0` (64) bytes.
                    let rec = unsafe { g.records.add(i * TEXTURE_RECORD.0) };
                    let (sb, sa, ab, aa) = (read_u32(rec, 0), read_u32(rec, 4), read_u32(rec, 8), read_u32(rec, 12));
                    let layout_before = read_u32(rec, 16);
                    let layout_after = read_u32(rec, 20);
                    let flags = read_u32(rec, TEXTURE_FLAGS_OFFSET);
                    // SAFETY: `pResource` lies at offset 24 inside `D3D12_TEXTURE_BARRIER`.
                    let resource = unsafe { rec.add(TEXTURE_RECORD.1).cast::<This>().read_unaligned() };
                    if resource.is_null() {
                        return Err("barrier group: no resource");
                    }
                    if (collect_discards || collect_uav_discards)
                        && (flags & TEXTURE_BARRIER_FLAG_DISCARD != 0 || layout_before == BARRIER_LAYOUT_UNDEFINED)
                    {
                        let (i0, nm, fs, ns, fp, np) = (
                            read_u32(rec, 32),
                            read_u32(rec, 36),
                            read_u32(rec, 40),
                            read_u32(rec, 44),
                            read_u32(rec, 48),
                            read_u32(rec, 52),
                        );
                        if let Some(range) = discard_range_from_subresources(resource, i0, nm, fs, ns, fp, np) {
                            if collect_discards {
                                plan.discards.push(range);
                            }
                            if collect_uav_discards {
                                plan.uav_discards.push(range);
                            }
                        }
                    }
                    let before_uav = ab & BARRIER_ACCESS_UAV != 0;
                    let after_uav = aa & BARRIER_ACCESS_UAV != 0;
                    let mut depth_twin_sync = false;
                    if before_uav != after_uav
                        && resource_may_have_depth_twin(resource)
                        && let Some(t) = crate::metal::texture::texture(resource)
                        && format::has_depth(t.format)
                        && t.twin_at_barrier(before_uav)
                    {
                        plan.syncs.push((t, before_uav && !after_uav));
                        plan.global = Some("barrier: depth twin");
                        plan.need_barrier = true;
                        plan.ends_pass = true;
                        plan.frag_only = false;
                        depth_twin_sync = true;
                    }
                    if defer_clears
                        && barrier_flushes_pending_clear(aa, layout_before, layout_after, flags, true)
                        && !plan.clear_flush.contains(&resource)
                    {
                        plan.clear_flush.push(resource);
                    }
                    if elide_noops && !depth_twin_sync && enhanced_record_is_noop(sb, sa, ab, aa, flags) {
                        plan.elided_records += 1;
                        continue;
                    }
                    plan.need_barrier = true;
                    plan.ends_pass = true;
                    if sa == 0 || (sa & !BARRIER_SYNC_FRAG_SAFE) != 0 {
                        plan.frag_only = false;
                    }
                    if diag_on {
                        if depth_twin_sync {
                            has_dtwin = true;
                            b35_cand = false;
                        }
                        sa_or |= sa;
                        if sa == 0 {
                            has_sa0 = true;
                            b35_cand = false;
                        }
                        if (sa & BARRIER_SYNC_INDIRECT_UNSAFE) != 0 {
                            b35_cand = false;
                        }
                        if aa == 0 || (aa & !BARRIER_ACCESS_NO_INDIRECT_SAFE) != 0 {
                            has_com_ind = true;
                            b35_cand = false;
                        }
                    }
                    // If `AccessAfter` leaves RT/DSW write access (e.g. SRV/UAV/COPY/DEPTH_READ/COMMON),
                    // flush any deferred clear on `resource` BEFORE emitting this `K_BARRIER` so the
                    // barrier strictly orders the clear ahead of downstream readers.
                    if !defer_clears
                        && barrier_flushes_pending_clear(aa, layout_before, layout_after, flags, false)
                        && !plan.clear_flush.contains(&resource)
                    {
                        plan.clear_flush.push(resource);
                    }
                    // `barrier_apply` skips `touched` whenever `ends_pass && clears_wait`; only
                    // allocate `plan.textures` when `elide_noops` is active (used by diagnostics/tests).
                    if elide_noops && !plan.textures.contains(&resource) {
                        plan.textures.push(resource);
                    }
                }
            }
            GROUP_BUFFER => {
                plan.records[1] += u64::from(g.count);
                for i in 0..g.count as usize {
                    // SAFETY: `g.count` records of `BUFFER_RECORD.0` (40) bytes.
                    let rec = unsafe { g.records.add(i * BUFFER_RECORD.0) };
                    let (sb, sa, ab, aa) = (read_u32(rec, 0), read_u32(rec, 4), read_u32(rec, 8), read_u32(rec, 12));
                    // SAFETY: `pResource` lies at offset 16 inside `D3D12_BUFFER_BARRIER`.
                    let resource = unsafe { rec.add(BUFFER_RECORD.1).cast::<This>().read_unaligned() };
                    if resource.is_null() {
                        return Err("barrier group: no resource");
                    }
                    if elide_noops && enhanced_record_is_noop(sb, sa, ab, aa, 0) {
                        plan.elided_records += 1;
                        continue;
                    }
                    plan.need_barrier = true;
                    if sa == 0 || (sa & !BARRIER_SYNC_FRAG_SAFE) != 0 {
                        plan.frag_only = false;
                    }
                    if diag_on {
                        sa_or |= sa;
                        if sa == 0 {
                            has_sa0 = true;
                            b35_cand = false;
                        }
                        if (sa & BARRIER_SYNC_INDIRECT_UNSAFE) != 0 {
                            b35_cand = false;
                        }
                        if aa == 0 || (aa & !BARRIER_ACCESS_NO_INDIRECT_SAFE) != 0 {
                            has_com_ind = true;
                            b35_cand = false;
                        }
                    }
                    if !elide_noops || (sb | sa) & BARRIER_SYNC_GRAPHICS_OR_SPLIT != 0 {
                        plan.ends_pass = true;
                    }
                }
            }
            _ => return Err("barrier group: unknown"),
        }
    }
    if diag_on && plan.need_barrier {
        let orig = if has_dtwin { BAR_DIAG_ORIG_DEPTH_TWIN } else { BAR_DIAG_ORIG_ENHANCED };
        plan.diag_tag = orig
            | (u64::from(has_sa0) << 3)
            | (u64::from(b35_cand) << 4)
            | (u64::from(has_com_ind) << 5)
            | (u64::from(has_global) << 6)
            | (u64::from(sa_or & 0x000F_FFFF) << 7)
            | (u64::from((sa_or & 0xFFF0_0000) != 0) << 27);
    }
    Ok(plan)
}

/// `WINMAC_M4_VIS_ALIAS=3`: what the barrier of a call needs `MTL4VisibilityOptionResourceAlias` for, as bits of
/// [`given::why`]; 0: no bytes of the buffers it names were written through one GPU address and used through another. Textures
/// never do: one has memory of its own, or its place in a heap of the layer's, where what lies at the same place has the same
/// address.
///
/// # Safety
/// As [`needs_alias`].
unsafe fn clashes(groups: &[BarrierGroup]) -> u32 {
    use given::why;
    let mut needs = 0;
    for g in groups.iter().filter(|g| g.count != 0) {
        match g.kind {
            GROUP_TEXTURE => continue,
            GROUP_BUFFER if !g.records.is_null() && g.count <= RECORDS_READ => {}
            _ => {
                // A record about everything.
                if !given::none() {
                    needs |= why::GLOBAL;
                }
                continue;
            }
        }
        for i in 0..g.count as usize {
            // SAFETY: `g.count` records of this kind, the resource's pointer that far in each.
            let resource = unsafe { g.records.add(i * BUFFER_RECORD.0 + BUFFER_RECORD.1).cast::<This>().read_unaligned() };
            needs |= match crate::resource::buffer_bytes(resource) {
                Some((at, bytes)) => given::buffer(at as u64, bytes),
                None if given::none() => 0,
                None => why::UNKNOWN,
            };
        }
    }
    needs
}

/// `WINMAC_M4_VIS_ALIAS=2`: what the barrier of a call needs `MTL4VisibilityOptionResourceAlias` for, as bits of
/// [`one_address::why`]; 0: nothing, all it names has one GPU address.
///
/// # Safety
/// Each group's `records` is null or points to `count` valid records of its declared kind.
unsafe fn needs_alias(groups: &[BarrierGroup]) -> u32 {
    use one_address::why;
    let mut needs = 0;
    for g in groups.iter().filter(|g| g.count != 0) {
        let (len, at) = match g.kind {
            GROUP_TEXTURE => TEXTURE_RECORD,
            GROUP_BUFFER => BUFFER_RECORD,
            _ => return needs | why::GLOBAL,
        };
        if g.records.is_null() || g.count > RECORDS_READ {
            return needs | why::GLOBAL;
        }
        for i in 0..g.count as usize {
            // SAFETY: `g.count` records of `len` bytes.
            let rec = unsafe { g.records.add(i * len) };
            // SAFETY: the offsets asked for lie in the record.
            let read_u32 = |off: usize| unsafe { rec.add(off).cast::<u32>().read_unaligned() };
            needs |= one_address::record([read_u32(0), read_u32(4)], [read_u32(8), read_u32(12)]);
            // SAFETY: the resource's pointer lies `at` bytes in.
            let resource = unsafe { rec.add(at).cast::<This>().read_unaligned() };
            if resource.is_null() {
                return needs | why::GLOBAL;
            }
            if g.kind == GROUP_TEXTURE {
                // A texture has memory of its own or a place in a heap of the layer's, never the title's memory; what had
                // the same place before is told by its contents being given up.
                if read_u32(TEXTURE_FLAGS_OFFSET) & TEXTURE_BARRIER_FLAG_DISCARD != 0
                    || read_u32(16) == BARRIER_LAYOUT_UNDEFINED
                {
                    needs |= why::DISCARD;
                }
            } else if needs & why::TWICE == 0 {
                needs |= crate::resource::buffer_bytes(resource)
                    .map_or(why::UNKNOWN, |(at, bytes)| one_address::buffer(at as u64, bytes));
            }
        }
    }
    needs
}

/// Since the last call: barrier group calls, those read, and their texture and buffer records.
pub(crate) fn barrier_group_counts() -> [u64; 4] {
    std::array::from_fn(|i| GROUP_COUNTS[i].swap(0, Ordering::Relaxed))
}

/// The textures `groups` name, each once, and how many texture and buffer records there are. `Err` (why, for
/// the log) for a call that may be about anything: a global group or a kind unknown here, a record with no
/// resource, more than is read.
///
/// # Safety
/// Each group's `records` is null or `count` records of its kind.
unsafe fn group_textures(groups: &[BarrierGroup]) -> Result<(Vec<This>, [u64; 2]), &'static str> {
    let mut textures: Vec<This> = Vec::new();
    let mut records = [0u64; 2];
    for g in groups {
        let (len, at, which) = match g.kind {
            GROUP_TEXTURE => (TEXTURE_RECORD.0, TEXTURE_RECORD.1, 0),
            GROUP_BUFFER => (BUFFER_RECORD.0, BUFFER_RECORD.1, 1),
            _ => return Err("barrier group: global"),
        };
        if g.count == 0 {
            continue;
        }
        if g.records.is_null() || g.count > RECORDS_READ {
            return Err("barrier group: not read");
        }
        records[which] += u64::from(g.count);
        for i in 0..g.count as usize {
            // SAFETY: `g.count` records of `len` bytes, the resource pointer `at` bytes in.
            let resource = unsafe { g.records.add(i * len + at).cast::<This>().read_unaligned() };
            if resource.is_null() {
                return Err("barrier group: no resource");
            }
            // A buffer is no target and has no clear waiting: only the order matters, which the barrier in
            // the stream keeps.
            if which == 0 && !textures.contains(&resource) {
                textures.push(resource);
            }
        }
    }
    Ok((textures, records))
}

extern "system" fn barrier_groups(this: This, count: u32, groups: *const u8) {
    record_barrier_groups(this, count, groups);
    // SAFETY: the title passes `count` groups, each with its records.
    free_answers(this, |free| unsafe { groups_free(count, groups, free) });
}

fn record_barrier_groups(this: This, count: u32, groups: *const u8) {
    GROUP_COUNTS[0].fetch_add(1, Ordering::Relaxed);
    let enhanced_on = enhanced_barrier_opt();
    let discard_on = tbdr_discard_opt();
    let uav_discard_on =
        crate::mac_switches::alias_uav_discard_diag() || crate::mac_switches::alias_uav_discard_zero() != 0;
    let overlap_on = tbdr_overlap_opt();
    let defer_clears_on = crate::mac_switches::m4_defer_clears();
    let diag_on = clamp_hoist_diag_on();
    let unread_diag = if diag_on { BAR_DIAG_ORIG_ENH_UNREAD } else { 0 };
    if enhanced_on || discard_on || uav_discard_on || overlap_on || defer_clears_on {
        if count == 0 {
            if enhanced_on {
                ENHANCED_ELIDED[1].fetch_add(1, Ordering::Relaxed);
            }
            return;
        }
        if count > GROUPS_READ || groups.is_null() {
            barrier_apply(this, Some("barrier group: not read"), true, &[], Vec::new(), false, false, false, &[], &[], &[], unread_diag, (None, None));
            return;
        }
        // SAFETY: the title passes `count` valid `D3D12_BARRIER_GROUP` entries.
        let analyzed = unsafe {
            analyze_barrier_groups_full(
                std::slice::from_raw_parts(groups.cast::<BarrierGroup>(), count as usize),
                enhanced_on,
                discard_on,
                uav_discard_on,
                defer_clears_on,
                diag_on,
            )
        };
        match analyzed {
            Err(why) => barrier_apply(this, Some(why), true, &[], Vec::new(), false, false, false, &[], &[], &[], unread_diag, (None, None)),
            Ok(plan) => {
                GROUP_COUNTS[1].fetch_add(1, Ordering::Relaxed);
                GROUP_COUNTS[2].fetch_add(plan.records[0], Ordering::Relaxed);
                GROUP_COUNTS[3].fetch_add(plan.records[1], Ordering::Relaxed);
                if plan.elided_records != 0 {
                    ENHANCED_ELIDED[0].fetch_add(plan.elided_records, Ordering::Relaxed);
                }
                if !plan.need_barrier && plan.syncs.is_empty() {
                    if !plan.discards.is_empty()
                        || !plan.uav_discards.is_empty()
                        || !plan.clear_flush.is_empty()
                        || plan.clear_flush_all
                    {
                        with_state(this, |r| {
                            if !r.pending_clears.is_empty() && (plan.clear_flush_all || !plan.clear_flush.is_empty()) {
                                let before = r.pending_clears.len();
                                if plan.clear_flush_all {
                                    r.flush_pending_clears("barrier group: global");
                                } else if defer_clears_on {
                                    r.flush_clears_for_any(&plan.clear_flush);
                                } else {
                                    for &res in &plan.clear_flush {
                                        r.flush_clears_for(res);
                                    }
                                }
                                if r.pending_clears.len() != before {
                                    // Order any flushed standalone clear pass ahead of subsequent
                                    // passes/dispatches (prevents TBDR_OVERLAP / TBDR_R2R race).
                                    r.current.stream.barrier_own();
                                }
                            }
                            for &d in &plan.discards {
                                r.note_discard(d);
                            }
                            if !plan.uav_discards.is_empty() {
                                r.handle_pengvin_uav_discards(&plan.uav_discards, true);
                            }
                        });
                    }
                    if enhanced_on {
                        let calls_elided = ENHANCED_ELIDED[1].fetch_add(1, Ordering::Relaxed) + 1;
                        if calls_elided == 1 || calls_elided == 1_000 || calls_elided == 50_000 {
                            tracing::info!(
                                calls_elided,
                                records_elided = ENHANCED_ELIDED[0].load(Ordering::Relaxed),
                                syncs_elided = ENHANCED_ELIDED[2].load(Ordering::Relaxed),
                                "WINMAC_METAL_ENHANCED_BARRIER_OPT: elided no-op enhanced barriers"
                            );
                        }
                    }
                    return;
                }
                let global_why = plan.global.or_else(|| plan.clear_flush_all.then_some("barrier group: global"));
                // Before the list is locked: both look at the title's memory.
                let near = given::on().then(given::changed).filter(|_| {
                    // SAFETY: the groups just read.
                    let needs = unsafe { clashes(std::slice::from_raw_parts(groups.cast::<BarrierGroup>(), count as usize)) };
                    given::count(needs);
                    needs == 0
                });
                let narrow = one_address::on().then(one_address::changed).filter(|_| {
                    // SAFETY: the groups just read.
                    let needs = unsafe {
                        needs_alias(std::slice::from_raw_parts(groups.cast::<BarrierGroup>(), count as usize))
                    } | if plan.syncs.is_empty() { 0 } else { one_address::why::DISCARD };
                    one_address::count(needs);
                    needs == 0
                });
                barrier_apply(
                    this,
                    global_why,
                    plan.need_barrier,
                    &plan.textures,
                    plan.syncs,
                    plan.ends_pass,
                    true,
                    plan.frag_only,
                    &plan.discards,
                    &plan.uav_discards,
                    &plan.clear_flush,
                    plan.diag_tag,
                    (narrow, near),
                );
            }
        }
        return;
    }
    if !barrier_groups_read() || count == 0 || count > GROUPS_READ || groups.is_null() {
        record_barriers(this, 0, std::ptr::null());
        return;
    }
    // SAFETY: the title passes `count` groups, each with its records.
    let read = unsafe {
        group_textures(std::slice::from_raw_parts(
            groups.cast::<BarrierGroup>(),
            count as usize,
        ))
    };
    match read {
        Err(why) => barrier_apply(this, Some(why), true, &[], Vec::new(), false, false, false, &[], &[], &[], unread_diag, (None, None)),
        Ok((textures, records)) => {
            GROUP_COUNTS[1].fetch_add(1, Ordering::Relaxed);
            GROUP_COUNTS[2].fetch_add(records[0], Ordering::Relaxed);
            GROUP_COUNTS[3].fetch_add(records[1], Ordering::Relaxed);
            // The open pass ends as it did (keeping it open across calls that name none of its targets was
            // measured: no fewer passes a frame). A clear waits for the next pass on its target, and no pass
            // is open while one waits (a clear ends it): whatever reads the target runs the clear first, a
            // pass that opens, a dispatch, a copy, the segment's end. A barrier reads nothing, so a clear of
            // a texture it names goes on waiting.
            barrier_apply(this, None, true, &textures, Vec::new(), true, true, false, &[], &[], &[], unread_diag, (None, None));
        }
    }
}

/// `ID3D12GraphicsCommandList::DiscardResource(resource, region)` (slot 55, `0x1b8`):
/// preserves `WINMAC_DEPTH_TOUCH_LOG=1` diagnostics and, under `WINMAC_TBDR_DISCARD_OPT=1`,
/// feeds full-subresource discards into TBDR `MTLLoadActionDontCare` and retroactive
/// `MTLStoreActionDontCare`. Independently supports `WINMAC_ALIAS_UAV_DISCARD_DIAG/ZERO`.
extern "system" fn discard_resource(this: This, resource: This, region: *const u32) {
    if crate::depth_touch::on() {
        crate::depth_touch::discard(this, resource, region);
    }
    if crate::mac_switches::m4_defer_clears() && !resource.is_null() {
        with_state(this, |r| {
            r.flush_clears_for(resource);
        });
    }
    let discard_on = tbdr_discard_opt();
    let uav_discard_on =
        crate::mac_switches::alias_uav_discard_diag() || crate::mac_switches::alias_uav_discard_zero() != 0;
    if (!discard_on && !uav_discard_on) || resource.is_null() {
        return;
    }
    // SAFETY: `region` is null or a valid `D3D12_DISCARD_REGION`.
    let Some(range) = (unsafe { discard_range_from_region(resource, region) }) else {
        return;
    };
    with_state(this, |r| {
        if discard_on {
            // If `resource` is bound in an open render pass, close that pass first so
            // `note_discard` never alters an in-progress pass's store action prematurely.
            if r.pass.is_some()
                && (r.colors.iter().flatten().any(|c| c.resource == resource)
                    || r.depth.is_some_and(|d| d.resource == resource))
            {
                r.end_pass();
            }
            r.note_discard(range);
        }
        if uav_discard_on {
            r.handle_pengvin_uav_discards(&[range], false);
        }
    });
}

/// `WINMAC_METAL_INT_CLEARS=1`: a render target of an integer format is cleared with
/// integers. ClearRenderTargetView saturates the float colour to the format's range, so a title clearing R32_UINT
/// to +inf gets all ones (a common "nothing in front" depth). As a load action's clear colour such a value did not
/// land as all ones on Metal, and a clear of rectangles wrote the floats' bits; a pass reading the target then saw
/// garbage (seen: a depth-of-field pass drew large blocks). Off unless set.
fn int_clears() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_METAL_INT_CLEARS"))
}

/// Which of the bridge's clear programs writes a view of `view_format`: 0 float, 1 unsigned, 2 signed.
fn int_type_off(view_format: u64) -> u64 {
    match view_format {
        format::mtl::R8_UINT
        | format::mtl::R16_UINT
        | format::mtl::R32_UINT
        | format::mtl::RG8_UINT
        | format::mtl::RG16_UINT
        | format::mtl::RG32_UINT
        | format::mtl::RGBA8_UINT
        | format::mtl::RGBA16_UINT
        | format::mtl::RGBA32_UINT
        | format::mtl::RGB10A2_UINT => 1,
        format::mtl::R8_SINT
        | format::mtl::R16_SINT
        | format::mtl::R32_SINT
        | format::mtl::RG8_SINT
        | format::mtl::RG16_SINT
        | format::mtl::RG32_SINT
        | format::mtl::RGBA8_SINT
        | format::mtl::RGBA16_SINT
        | format::mtl::RGBA32_SINT => 2,
        _ => 0,
    }
}

extern "system" fn clear_rtv(this: This, handle: u64, color: *const [f32; 4], count: u32, rects: *const super::Rect) {
    let Some(record) = crate::descriptor::rtv_record(handle) else { return };
    // SAFETY: four floats.
    let colour = if color.is_null() { [0.0; 4] } else { unsafe { *color } };
    // SAFETY: `count` rects when non-null.
    let rects = if count > 0 && !rects.is_null() { unsafe { std::slice::from_raw_parts(rects, count as usize) } } else { &[] };
    with_state(this, |r| r.clear_target(&record, colour, rects));
}

impl Recording {
    /// Clears what `record` shows: all of it, or only `rects`.
    fn clear_target(&mut self, record: &RtvRecord, colour: [f32; 4], rects: &[super::Rect]) {
        let r = self;
        r.end_pass();
        if let Some((a, t, size, slice_count, view_format)) = attachment(record, false) {
            let full_clear = rects.is_empty()
                || (rects.len() == 1
                    && rects[0].left <= 0
                    && rects[0].top <= 0
                    && rects[0].right >= size.0 as i32
                    && rects[0].bottom >= size.1 as i32);
            let first = a.slice;
            let type_off = if int_clears() { int_type_off(view_format) } else { 0 };
            // An integer clear that a load action's colour cannot carry exactly (R32_UINT cleared to +inf, which
            // D3D saturates to all ones) is written as integers, the way a clear of rectangles is.
            let inexact = type_off != 0 && colour.iter().any(|c| !(c.abs() < 16_777_216.0));
            let whole = [super::Rect { left: 0, top: 0, right: size.0 as i32, bottom: size.1 as i32 }];
            if crate::texback::wanted_cleared(record.resource) {
                r.note_texback(record.resource);
            }
            if full_clear && !r.pending_uav_discards.is_empty() {
                r.note_uav_discard_cleared(
                    record.resource as usize,
                    t.handle,
                    1u8.checked_shl(u32::from(a.level)).unwrap_or(0),
                );
            }
            if tbdr_discard_opt() {
                r.invalidate_discard_subresource(record.resource as usize, t.handle, a.level, first, slice_count, 0b01);
                if full_clear {
                    r.try_store_dont_care_range(
                        DiscardRange {
                            resource: record.resource as usize,
                            mip_start: a.level,
                            mip_end: a.level.saturating_add(1),
                            slice_start: first,
                            slice_end: u32::from(first).saturating_add(slice_count.max(1)).min(u32::from(u16::MAX)) as u16,
                            planes: 0b01,
                        },
                        t.handle,
                    );
                }
            }
            if (!full_clear || inexact) && format::shader_writable(view_format) && t.usage & 2 != 0 {
                let rects: &[super::Rect] = if full_clear { &whole } else { rects };
                r.flush_clears_for(record.resource);
                let kind = if slice_count > 1 && t.kind != crate::metal::texture::kind::THREE {
                    crate::metal::texture::kind::TWO_ARRAY
                } else if t.kind == crate::metal::texture::kind::THREE {
                    crate::metal::texture::kind::THREE
                } else {
                    crate::metal::texture::kind::TWO
                };
                let (v_slice, v_slices) = if kind == crate::metal::texture::kind::THREE { (0, 1) } else { (u32::from(first), slice_count) };
                if let Some(v) = t.view((view_format, kind, u32::from(a.level), 1, v_slice, v_slices, 0)) {
                    let base = match kind {
                        crate::metal::texture::kind::TWO_ARRAY => 4,
                        crate::metal::texture::kind::THREE => 7,
                        _ => 1,
                    };
                    // Float to integer as D3D converts a clear colour: saturating, NaN as 0.
                    let vals = match type_off {
                        1 => colour.map(|c| c as u32),
                        2 => colour.map(|c| (c as i32) as u32),
                        _ => colour.map(f32::to_bits),
                    };
                    for rc in rects {
                        let x0 = rc.left.max(0) as u32;
                        let y0 = rc.top.max(0) as u32;
                        let x1 = (rc.right.max(0) as u32).min(size.0);
                        let y1 = (rc.bottom.max(0) as u32).min(size.1);
                        if x1 > x0 && y1 > y0 {
                            note_clear(v.handle, || {
                                format!("render target {:#x} {}x{} format {view_format}, rects {}, values {vals:x?}", record.resource as usize, size.0, size.1, rects.len())
                            });
                            r.current.stream.clear_uav(
                                base + type_off,
                                v.handle,
                                u64::from(x0) | (u64::from(y0) << 32),
                                u64::from(x1 - x0) | (u64::from(y1 - y0) << 32),
                                u64::from(slice_count),
                                vals,
                            );
                        }
                    }
                    r.current.keep.push(t);
                    return;
                }
            }
            // Defer full-target clear so the next render pass can merge it into MTLLoadActionClear.
            r.pending_clears.retain(|c| {
                !(!c.depth && c.a.texture == a.texture && c.a.level == a.level && c.a.slice == a.slice && c.slice_count == slice_count)
            });
            r.pending_clears.push(PendingClear {
                resource: record.resource,
                a,
                tex: t,
                size,
                slice_count,
                view_format,
                depth: false,
                flags: 0,
                color: colour,
                dval: 1.0,
                sval: 0,
            });
        }
    }

    /// Whether the draw about to be recorded is left out: it belongs to an effect the player does not want
    /// ([`crate::screen_effects`]). What it draws into is empty then, or stays as it is.
    #[inline]
    fn effect_left_out(&mut self) -> bool {
        use crate::screen_effects::{Instead, instead, off};
        let off = off();
        if off == 0 {
            return false;
        }
        match instead(crate::pipeline::screen_part(self.pipeline as This), off) {
            Instead::Draw => return false,
            Instead::Nothing => {}
            // (These programs write the first target only.)
            Instead::Empty => {
                if let Some(&Some(record)) = self.colors.first() {
                    self.clear_target(&record, [0.0; 4], &[]);
                }
            }
        }
        true
    }

    /// [`Recording::effect_left_out`] for a dispatch: the picture it would write is empty then. A program that writes more than
    /// one, or one that cannot be cleared, runs as always.
    #[inline]
    fn effect_not_run(&mut self) -> bool {
        use crate::screen_effects::{Instead, instead, off};
        use winmac_shader::native::ResourceType;
        let off = off();
        if off == 0 || instead(crate::pipeline::screen_part(self.pipeline as This), off) != Instead::Empty {
            return false;
        }
        let Some(p) = crate::pipeline::metal_pipeline(self.pipeline as This).filter(|p| p.compute) else { return false };
        let Some(translated) = p.stages.first().and_then(|(shader, _)| shader.translated()) else { return false };
        let mut written = translated.used.iter().filter(|u| u.kind == ResourceType::Uav);
        let (Some(u), None) = (written.next(), written.next()) else { return false };
        let Some(&Root::Table(table)) = self.roots[1].get(usize::from(u.slot)).filter(|_| u.root == RootType::Table) else {
            return false;
        };
        let Some(view) = crate::descriptor::view(table + u64::from(u.table_offset_dwords) * 4) else { return false };
        self.clear_view(&view, [0; 4], true, &[])
    }

    /// Right before the pass of a draw is opened, or goes on, whose program makes the corners of the picture darker: it finds less of that in
    /// its constants ([`crate::vignette`]), until that pass ends ([`Recording::put_back`]).
    #[cold]
    #[inline(never)]
    fn vignette(&mut self) {
        use crate::descriptor::View;
        use crate::vignette::{BLOCK, TABLE, less, look_after, said, whole};
        let Some(m) = crate::metal::metal() else { return };
        if whole() {
            return look_after(m.errors());
        }
        let found = || {
            let (start, end, step, heap) = self.heap_spans[0]?;
            let &Root::Table(table) = self.roots[0].get(TABLE)? else { return None };
            let at = table + u64::from(BLOCK) * 4;
            let slot = (start..end).contains(&at).then_some(((at - start) / step) as u32)?;
            let view = crate::descriptor::view(at)?;
            let (block, len) = match &*view {
                &View::Constant(address, size) => (address, u64::from(size)),
                view => crate::descriptor::host::buffer_range(view)?,
            };
            (block != 0).then_some((heap, slot, block, len))
        };
        let Some((heap, slot, block, len)) = found() else { return said("its block was not where it is looked for") };
        // Lent already, and the open pass goes on with this draw.
        if self.lent.as_ref().is_some_and(|lent| lent.serves(heap.handle(), slot, block)) && self.pass == Some(self.pass_key()) {
            return;
        }
        let Some(less) = less(m.errors(), std::ptr::from_ref(heap) as usize, slot, block, len) else { return };
        let Some(place) = self.translate_cached(block, less.bytes).filter(|p| p.left as u64 >= less.bytes) else {
            return said("its block is in memory the graphics chip does not see");
        };
        self.end_pass();
        let (back, colour) = less.record(&mut self.current.stream, heap.handle(), slot, block, place);
        self.lent = Some(back);
        self.current.vignettes.push(colour);
    }

    /// Right before a dispatch is recorded: if it lays the light of the air over the picture, it finds the whole picture in place of the
    /// filtered one of half the size ([`crate::air_whole`]), until what this gives is recorded behind it.
    #[inline]
    fn air_whole(&mut self) -> Option<crate::air_whole::Back> {
        if crate::pipeline::screen_part(self.pipeline as This) != crate::screen_effects::Part::Lays {
            return None;
        }
        self.air_whole_shown()
    }

    #[cold]
    #[inline(never)]
    fn air_whole_shown(&mut self) -> Option<crate::air_whole::Back> {
        use crate::air_whole::{HALVES, PICTURE, Shown, TABLE};
        use crate::descriptor::View;
        if !crate::air_whole::on() || !crate::air_whole::wanted(crate::screen_effects::off()) {
            return None;
        }
        let m = crate::metal::metal()?;
        let Some((start, end, step, heap)) = self.heap_spans[0] else {
            crate::air_whole::unknown();
            return None;
        };
        let slot = |dword: u32| {
            let &Root::Table(table) = self.roots[1].get(TABLE)? else { return None };
            let at = table + u64::from(dword) * 4;
            (start..end).contains(&at).then_some((at, ((at - start) / step) as u32))
        };
        // The texture a slot names, and how it is seen: its first level is at word 4 of a shader's view, at word 2 of one that writes.
        let look = |at: u64, writes: bool| -> Option<(This, Arc<MetalTexture>, Shown)> {
            let pin = crate::descriptor::view(at)?;
            let placed = crate::descriptor::host::placed_texture(&pin);
            let (resource, desc) = match (placed.as_ref().unwrap_or(&pin), writes) {
                (&View::Unordered(r, _, d), true) | (&View::Shader(r, d), false) if r != 0 => (r as This, d),
                _ => return None,
            };
            let t = match desc.map(|d| d[0]).filter(|&f| f != 0) {
                Some(dxgi) => crate::metal::texture::texture_as(resource, dxgi),
                None => crate::metal::texture::texture(resource),
            }?;
            let level = desc.map_or(0, |d| d[if writes { 2 } else { 4 }]);
            let plain = t.kind == crate::metal::texture::kind::TWO && t.samples <= 1 && t.mips <= 1 && t.depth_or_layers <= 1 && level == 0;
            // (A copy is read as it is, so its format has to be one of colours.)
            let colours = matches!(t.format, format::mtl::RGBA16_FLOAT | format::mtl::RG11B10_FLOAT);
            let shown = Shown { format: t.format, size: [t.width, t.height], plain, colours };
            Some((resource, t, shown))
        };
        let found = || {
            let [(a, filtered), (b, _)] = [slot(HALVES[0])?, slot(HALVES[1])?];
            Some((look(slot(PICTURE)?.0, true)?, [look(a, false)?.2, look(b, false)?.2], filtered))
        };
        let Some(((resource, t, picture), halves, filtered)) = found() else {
            crate::air_whole::unknown();
            return None;
        };
        let whole = crate::air_whole::whole(m.errors(), picture, halves, std::ptr::from_ref(heap) as usize, filtered)?;
        self.flush_clears_for(resource);
        self.end_pass();
        let back = whole.record(&mut self.current.stream, t.handle, heap.handle(), filtered);
        self.current.keep.push(t);
        Some(back)
    }
}

extern "system" fn clear_dsv(this: This, handle: u64, flags: u32, depth: f32, stencil: u8, count: u32, rects: *const super::Rect) {
    let Some(record) = crate::descriptor::dsv_record(handle) else { return };
    // SAFETY: `count` rects when non-null.
    let rects = if count > 0 && !rects.is_null() { unsafe { std::slice::from_raw_parts(rects, count as usize) } } else { &[] };
    with_state(this, |r| {
        r.end_pass();
        if let Some((a, t, size, slice_count, view_format)) = attachment(&record, true) {
            let full_clear = rects.is_empty()
                || (rects.len() == 1
                    && rects[0].left <= 0
                    && rects[0].top <= 0
                    && rects[0].right >= size.0 as i32
                    && rects[0].bottom >= size.1 as i32);
            if !full_clear {
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| tracing::warn!(count = rects.len(), ?size, "metal: partial-rect clear_dsv cleared whole target"));
            }
            if tbdr_discard_opt() {
                let clear_planes = (flags & 3) as u8;
                if clear_planes != 0 {
                    r.invalidate_discard_subresource(record.resource as usize, t.handle, a.level, a.slice, slice_count, clear_planes);
                    if full_clear {
                        r.try_store_dont_care_range(
                            DiscardRange {
                                resource: record.resource as usize,
                                mip_start: a.level,
                                mip_end: a.level.saturating_add(1),
                                slice_start: a.slice,
                                slice_end: u32::from(a.slice).saturating_add(slice_count.max(1)).min(u32::from(u16::MAX)) as u16,
                                planes: clear_planes,
                            },
                            t.handle,
                        );
                    }
                }
            }
            if !crate::mac_switches::m4_defer_clears() {
                r.use_depth_twin(&t, crate::metal::texture::DEPTH, true);
            }
            // Merge with an existing pending clear on the exact same DSV subresource
            // (e.g. separate depth clear followed by stencil clear).
            if let Some(prev) = r.pending_clears.iter_mut().find(|c| {
                c.depth && c.a.texture == a.texture && c.a.level == a.level && c.a.slice == a.slice && c.slice_count == slice_count
            }) {
                prev.flags |= flags;
                if flags & 1 != 0 {
                    prev.dval = depth;
                }
                if flags & 2 != 0 {
                    prev.sval = stencil;
                }
            } else {
                r.pending_clears.push(PendingClear {
                    resource: record.resource,
                    a,
                    tex: t,
                    size,
                    slice_count,
                    view_format,
                    depth: true,
                    flags,
                    color: [0.0; 4],
                    dval: depth,
                    sval: stencil,
                });
            }
        }
    });
}

extern "system" fn copy_buffer_region(this: This, dst: This, dst_offset: u64, src: This, src_offset: u64, len: u64) {
    let (Some((to, _)), Some((from, _))) = (crate::resource::buffer_bytes(dst), crate::resource::buffer_bytes(src)) else {
        return;
    };
    copy_memory(this, to as u64 + dst_offset, from as u64 + src_offset, len, 0);
}

extern "system" fn copy_memory(this: This, dst: u64, src: u64, len: u64, _flags: u32) {
    if len == 0 {
        return;
    }
    with(this, |r| {
        let (to, from) = (crate::metal::memory::translate(dst, len), crate::metal::memory::translate(src, len));
        let (Some(to), Some(from)) = (to, from) else {
            return;
        };
        let bytes = len.min(to.left as u64).min(from.left as u64);
        if bytes == 0 {
            return;
        }
        r.end_pass();
        if crate::mac_switches::drain_scope_diag() {
            r.drain_scope_state = 3;
        }
        // Raw VA memory copies can read or overwrite backing storage of recently-rendered targets.
        r.last_pass_stores.clear();
        r.discarded_targets.clear();
        // Metal blit encoders execute copies strictly in order and automatically
        // synchronize via the bridge fence when switching to/from compute or render
        // encoders, so consecutive buffer copies coalesce into one blit encoder.
        r.current.stream.copy((from.handle, from.offset), (to.handle, to.offset), bytes);
        r.current.stream.fix_place_for(0, 1, src, bytes, from.gpu, Use::From);
        r.current.stream.fix_place_for(2, 3, dst, bytes, to.gpu, Use::To);
        r.current.gpu_writes.push((dst as usize, bytes as usize));
        if bytes <= 8 && crate::metal::recovery::on() {
            r.current.small_copies.extend(crate::metal::recovery::Small::of(dst, src, bytes));
        }
    });
}

impl Recording {
    /// `ExecuteIndirect` of a signature of one argument (a draw, an indexed
    /// draw, a dispatch or a mesh dispatch, as the D3D12 path runs them),
    /// its records in title memory, clamped on the GPU before they run
    /// (`metal-bridge.sh`, as `crate::indirect` clamps them). False if it
    /// cannot run (counted as an indirect call dropped): other signatures,
    /// records or a count outside the wraps, geometry pipelines.
    fn indirect(&mut self, signature: This, max: u32, records: This, offset: u64, count: This, count_offset: u64) -> bool {
        use crate::metal::stream::Indirect;
        static WHY_LOG: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
        let topo = self.topology;
        let why = |idx: usize, msg: &str| -> bool {
            if WHY_LOG[idx].fetch_add(1, Ordering::Relaxed) < 3 {
                tracing::warn!(idx, msg, max, offset, count_null = count.is_null(), topology = topo, "metal: indirect dropped");
            }
            false
        };
        let Some((stride, [[kind, ..]])) = crate::signature::layout(signature) else {
            return why(0, "multi-arg or missing signature");
        };
        // D3D12's kinds: draw 0, indexed 1, dispatch 2 (105, the console's
        // single dispatch), mesh 10.
        let kind = match *kind {
            0 => 0,
            1 => 1,
            2 | 105 => 2,
            10 => 3,
            _ => return why(1, "unknown kind"),
        };
        if max == 0 {
            return true;
        }
        let len = u64::from(stride) * u64::from(max - 1) + [16, 20, 12, 12][kind];
        let address = |resource: This, offset: u64| crate::resource::buffer_bytes(resource).map(|(base, _)| base as u64 + offset);
        let records_va = address(records, offset).unwrap_or(0);
        let Some((at, records_gpu)) = (records_va != 0)
            .then(|| self.translate_cached(records_va, len).filter(|p| p.left as u64 >= len).map(|p| ((p.handle, p.offset), p.gpu)))
            .flatten()
        else {
            return why(2, "records outside wrap");
        };
        let count_va = (!count.is_null()).then(|| address(count, count_offset)).flatten();
        let (counted, count_gpu) = match count.is_null() {
            true => (None, 0),
            false => match count_va
                .and_then(|va| self.translate_cached(va, 4).filter(|p| p.left >= 4).map(|p| ((p.handle, p.offset), p.gpu)))
            {
                Some((c, gpu)) => (Some(c), gpu),
                None => return why(3, "count outside wrap"),
            },
        };
        if crate::metal::memory::dual_va_diag_on() {
            let prog = || {
                crate::pipeline::metal_pipeline(self.pipeline as This)
                    .map_or(self.pipeline as u64, |p| p.handle)
            };
            if records_va != 0 && crate::metal::memory::has_owned_span(records_va, len) {
                crate::metal::memory::note_dual_va_hit(3, prog(), records_va, len);
            }
            if let Some(va) = count_va
                && crate::metal::memory::has_owned_span(va, 4)
            {
                crate::metal::memory::note_dual_va_hit(0, prog(), va, 4);
            }
        }
        // Resolved again at submission: the records (operands 1 and 2) and
        // the count (5 and 6).
        let fix_indirect = |s: &mut crate::metal::Stream| {
            if ind_zeros() {
                s.fix_counts(1, 2, records_va, len, records_gpu);
                if let Some(va) = count_va {
                    s.fix_counts(5, 6, va, 4, count_gpu);
                }
                return;
            }
            s.fix_place_for(1, 2, records_va, len, records_gpu, Use::Counts);
            if let Some(va) = count_va {
                s.fix_place_for(5, 6, va, 4, count_gpu, Use::Counts);
            }
        };
        let widest = crate::indirect::widest();
        if kind == 2 && (held_back(self.pipeline as This) || self.effect_not_run()) {
            return true;
        }
        if kind != 2 && self.effect_left_out() {
            return true;
        }
        if kind == 2 {
            let Some(p) = crate::pipeline::metal_pipeline(self.pipeline as This).filter(|p| p.compute) else {
                return true;
            };
            let defer_clears = crate::mac_switches::m4_defer_clears();
            if !defer_clears {
                self.flush_pending_clears("indirect");
            } else if !self.pending_clears.is_empty() {
                note_defer_clear_stat(0, self.pending_clears.len() as u64);
            }
            self.end_pass();
            // Bindless indirect compute shaders can read or UAV-write any texture.
            self.last_pass_stores.clear();
            self.discarded_targets.clear();
            // Group counts come from the records: user data reads 0, every lane.
            self.thread_counts = [0; 3];
            self.pending_twin_uses.clear();
            let heaps = self.heap_handles();
            let mut arguments = std::mem::take(&mut self.arg_buf);
            let mut arg_fixes = std::mem::take(&mut self.arg_fixes);
            if !self.arguments_into(p, 0, true, &mut arguments, &mut arg_fixes) {
                self.arg_buf = arguments;
                self.arg_fixes = arg_fixes;
                return true;
            }
            if defer_clears {
                self.flush_clears_for_pending_twins();
            }
            self.apply_pending_twin_uses();
            let drained = if let Some(wait) = drain_before(self.pipeline as This) {
                if crate::mac_switches::drain_scope_diag() {
                    if wait {
                        DRAIN_SCOPE_STATS[5].fetch_add(1, Ordering::Relaxed);
                    } else {
                        let idx = match self.drain_scope_state {
                            0 => 0,
                            1 => {
                                if drain_va_ranges_overlap(self.last_4fb4_indirect, (records_va, len, count_va)) {
                                    2
                                } else {
                                    1
                                }
                            }
                            2 => 3,
                            _ => 4,
                        };
                        DRAIN_SCOPE_STATS[idx].fetch_add(1, Ordering::Relaxed);
                    }
                    self.drain_scope_state = 1;
                    self.last_4fb4_indirect = (records_va, len, count_va);
                }
                self.current.stream.drain(wait);
                true
            } else {
                false
            };
            if !drained && crate::mac_switches::drain_scope_diag() {
                self.drain_scope_state = 3;
            }
            let mut threads = p.threads;
            if !p.ordered_cs
                && crate::mac_switches::early_compute_opt() >= 1
                && crate::mac_switches::ind_compute_opt()
                && p.mid_no_auto_tier == 3
            {
                static IND_TAGGED: AtomicU64 = AtomicU64::new(0);
                let n = IND_TAGGED.fetch_add(1, Ordering::Relaxed) + 1;
                if n == 1 || n == 200 || n == 5_000 {
                    tracing::info!(
                        tagged = n,
                        "WINMAC_M4_IND_COMPUTE_OPT: indirect-compute no-auto-barrier dispatch stats"
                    );
                }
                threads[2] |= crate::metal::stream::Stream::DISPATCH_NO_AUTO_BARRIER;
            }
            self.last_compute = crate::pipeline::metal::called(self.last_compute, (p.handle, threads[2] != p.threads[2]), false);
            threads[2] |= any_memory(p);
            let whole = self.air_whole();
            let what = Indirect::Dispatch { pipeline: p.handle, threads, heaps, arguments: &arguments };
            self.current.stream.indirect(what, at, stride, max, counted, widest);
            fix_indirect(&mut self.current.stream);
            self.current.stream.fix_bytes(&arg_fixes);
            if p.ordered_cs {
                self.current.stream.barrier();
            }
            if let Some(back) = whole {
                back.record(&mut self.current.stream);
            }
            self.arg_buf = arguments;
            self.arg_fixes = arg_fixes;
            self.ambient(p);
            self.alpha_light(p);
            self.cloud_motion(p);
            return true;
        }
        // Direct 1-stage VS+PS RECTANGLE_LIST indirect draws (`WINMAC_RECT_DIRECT_VS=1`, R14):
        // bypasses Object+Mesh geometry-shader emulation; bridge clamps vertexCount/first
        // via `(v / 3) * 6` and dispatches hardware `drawPrimitives:MTLPrimitiveTypeTriangle`.
        if kind == 0
            && self.topology == RECTANGLE_LIST
            && crate::pipeline::metal_pipeline(self.pipeline as This).is_some_and(|p| p.rect_direct_vs)
        {
            let Some(_p) = self.bind_draw() else { return true };
            self.current.stream.indirect(
                Indirect::RectDirectDraw { primitive: 3 },
                at,
                stride,
                max,
                counted,
                widest,
            );
            fix_indirect(&mut self.current.stream);
            return true;
        }
        if kind == 1
            && self.topology == RECTANGLE_LIST
            && crate::pipeline::metal_pipeline(self.pipeline as This).is_some_and(|p| p.rect_direct_vs)
        {
            static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                tracing::warn!("WINMAC_RECT_DIRECT_VS: unexpected indirect indexed draw on direct rect-VS pipeline; skipping");
            }
            return true;
        }
        // Indirect RECTANGLE_LIST draws (indexed or non-indexed) with a vertex input layout:
        // expand 3-corner rects into 6-vertex triangles on the GPU before the pass.
        if (kind == 0 || kind == 1)
            && max == 1
            && self.topology == RECTANGLE_LIST
            && crate::pipeline::metal_pipeline(self.pipeline as This)
                .is_some_and(|p| !p.compute && p.geometry.is_none() && !p.rect_inputs.is_empty())
        {
            let rect_index = if kind == 1 {
                let Some((address, size, format)) = self.index else {
                    return why(6, "no index buffer");
                };
                let Some(place) = self.translate_cached(address, u64::from(size)) else {
                    return why(5, "index outside wrap");
                };
                let wide = format == 42;
                let avail = u64::from(size).min(place.left as u64);
                let idx_rects = ((avail / if wide { 4 } else { 2 }) / 3).min(u64::from(u32::MAX)) as u32;
                if idx_rects == 0 {
                    return true;
                }
                Some((place.handle, place.offset, wide, idx_rects, address, u64::from(size), place.gpu))
            } else {
                None
            };
            let Some(p) = self.bind_draw() else { return true };
            let mut expands = Vec::new();
            for slot in 0..16u32 {
                if p.vertex_slots & (1 << slot) == 0 {
                    continue;
                }
                let elems: Vec<u64> = p
                    .rect_inputs
                    .iter()
                    .filter(|&&(s, _, _)| s == slot)
                    .filter_map(|&(_, off, fmt)| {
                        let (n, code) = crate::primitive::rect_element_spec(fmt)?;
                        Some(u64::from(off) | (u64::from(code) << 32) | (u64::from(n) << 40))
                    })
                    .collect();
                if elems.is_empty() {
                    continue;
                }
                let Some(v) = self.vertex[slot as usize].filter(|v| v.address != 0 && v.stride > 0) else {
                    continue;
                };
                let Some(place) = self.translate_cached(v.address, u64::from(v.size)) else {
                    return why(4, "rect vertex outside wrap");
                };
                let avail = u64::from(v.size).min(place.left as u64);
                let src_verts = (avail / u64::from(v.stride)).min(u64::from(u32::MAX)) as u32;
                let max_rects = match rect_index {
                    Some((_, _, _, idx_rects, ..)) => idx_rects,
                    None => src_verts / 3,
                };
                if src_verts == 0 || max_rects == 0 {
                    continue;
                }
                expands.push((slot, place.handle, place.offset, v.stride, src_verts, max_rects, v.address, u64::from(v.size), place.gpu, elems));
            }
            if !expands.is_empty() {
                for (slot, handle, offset, stride_v, src_verts, max_rects, va, vsize, gpu, elems) in expands {
                    self.current.stream.expand_rects_indirect(
                        slot,
                        handle,
                        offset,
                        stride_v,
                        src_verts,
                        max_rects,
                        rect_index.map(|(h, o, w, ..)| (h, o, w)),
                        &elems,
                    );
                    self.current.stream.fix_place_for(1, 2, va, vsize, gpu, Use::Vertices);
                    if let Some((_, _, _, _, idx_va, idx_len, idx_gpu)) = rect_index {
                        self.current.stream.fix_place_for(6, 7, idx_va, idx_len, idx_gpu, Use::Indices);
                    }
                }
                let what = match rect_index {
                    Some((ih, io, wide, ..)) => Indirect::Indexed { primitive: 3, wide, index: (ih, io) },
                    None => Indirect::Draw { primitive: 3 },
                };
                self.current.stream.indirect(what, at, stride, max, counted, widest);
                fix_indirect(&mut self.current.stream);
                if let Some((_, _, _, _, idx_va, idx_len, idx_gpu)) = rect_index {
                    self.current.stream.fix_place_for(10, 11, idx_va, idx_len, idx_gpu, Use::Indices);
                }
                return true;
            }
        }
        let geometry = match kind {
            3 => None,
            _ => match self.geometry_draw() {
                Ok(g) => g,
                Err(()) => return why(4, "geometry draw indirect"),
            },
        };
        let primitive = primitive(self.topology);
        let index = match kind {
            1 => match self.index {
                // R32_UINT (42), else R16_UINT.
                Some((address, size, format)) => match self.translate_cached(address, u64::from(size)) {
                    Some(p) => Some((p.handle, p.offset, p.gpu, format == 42, address, u64::from(size))),
                    None => return why(5, "index outside wrap"),
                },
                None => return why(6, "no index buffer"),
            },
            _ => None,
        };
        let Some(p) = self.bind_draw() else { return true };
        let what = match (kind, geometry, primitive, index) {
            (0, Some(sizes), _, _) => Indirect::Geometry { sizes, indices: None },
            (1, Some(sizes), _, Some((_, _, gpu, wide, _, _))) => {
                Indirect::Geometry { sizes, indices: Some(crate::metal::stream::GeometryIndices { wide, address: gpu }) }
            }
            (0, None, Some(primitive), _) => Indirect::Draw { primitive },
            (1, None, Some(primitive), Some((handle, offset, _, wide, _, _))) => {
                Indirect::Indexed { primitive, wide, index: (handle, offset) }
            }
            (3, _, _, _) if p.mesh => Indirect::Mesh { threads: p.threads },
            _ => return why(7, "topology or non-mesh mismatch"),
        };
        let emit = |s: &mut crate::metal::Stream| {
            s.indirect(what, at, stride, max, counted, widest);
            fix_indirect(s);
            // An indexed one's index buffer: operands 10 and 11 (plain) or operand 12 (geometry GPU address).
            if let Some((_, _, gpu, _, va, len)) = index {
                if geometry.is_some() {
                    s.fix_gpu(12, va, len, Use::Indices);
                } else {
                    s.fix_place_for(10, 11, va, len, gpu, Use::Indices);
                }
            }
        };
        emit(&mut self.current.stream);
        if geometry.is_none() {
            self.draw_touched(p, &emit);
        }
        true
    }
}

extern "system" fn execute_indirect(this: This, signature: This, max: u32, records: This, offset: u64, count: This, count_offset: u64) {
    let local = super::local_draw_counts_on();
    if !local {
        super::count_draw();
    }
    with(this, |r| {
        if local {
            r.draws += 1;
        }
        let _ = r.indirect(signature, max, records, offset, count, count_offset);
    });
}

/// Resolves and unordered clears: dropped for now, counted.

/// A copy location's Metal texture, with the level and slice of
/// subresource `index` and the title's format; none for a stencil plane.
fn texture_at(resource: This, index: u32) -> Option<(Arc<MetalTexture>, u32, u32, u32)> {
    let (_, desc) = crate::resource::texture_memory(resource)?;
    let mut t = crate::metal::texture::texture(resource)?;
    let (mips, layers) = (t.mips.max(1), if t.kind == 7 { 1 } else { t.depth_or_layers.max(1) });
    let (level, slice, plane) = (index % mips, index / mips % layers, index / mips / layers);
    // A level the texture leaves out (`MetalTexture::drop`) cannot be copied.
    if plane == 0 && level < t.drop {
        crate::metal::texture::keep_all_mips(&t);
        // mac (`WINMAC_METAL_MIP_COPY_WHOLE=1`, off unless set): the texture is made again with every level
        // now, and this copy goes on with that one. Without it the copy that found the level left out was
        // itself dropped, and what it carried never arrived: the title copies a person's skin together from
        // parts once (1024x1024, block-compressed), and a session with `WINMAC_METAL_TEX_MIP_DROP=1` had a
        // woman's arms and chest in coloured noise right after two such copies were dropped (7 December 2026).
        static WHOLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *WHOLE.get_or_init(|| crate::switch::on("WINMAC_METAL_MIP_COPY_WHOLE"))
            && let Some(whole) = crate::metal::texture::texture(resource)
            && level >= whole.drop
        {
            t = whole;
        }
        static LEFT_OUT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = LEFT_OUT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if n < 16 || n % 1024 == 0 {
            tracing::warn!(n, level, drop = t.drop, width = t.width, height = t.height, format = desc.format, "metal: a copy names a mip level that MIP_DROP left out");
        }
    }
    (plane == 0 && level >= t.drop).then_some((t.clone(), level - t.drop, slice, desc.format))
}

/// A level's size in texels (and depth, for a 3D texture).
/// Whether `a` and `b` are `Depth32Float` and `Depth32Float_Stencil8`, in
/// either order: their depth planes hold the same 32-bit floats.
fn depth32_pair(a: u64, b: u64) -> bool {
    use crate::metal::format::mtl::{DEPTH32_FLOAT, DEPTH32_FLOAT_STENCIL8};
    matches!((a, b), (DEPTH32_FLOAT, DEPTH32_FLOAT_STENCIL8) | (DEPTH32_FLOAT_STENCIL8, DEPTH32_FLOAT))
}

/// `WINMAC_METAL_DEPTH_PLANE_COPY=1`: a copy between a D32_FLOAT_S8X24 texture and a
/// D32_FLOAT one moves the depth plane through a buffer instead of being dropped. Off unless set.
fn depth_plane_copy() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_METAL_DEPTH_PLANE_COPY"))
}

fn level_size(t: &MetalTexture, level: u32) -> [u32; 3] {
    let level = level + t.drop;
    let depth = if t.kind == 7 { (t.depth_or_layers >> level).max(1) } else { 1 };
    [(t.width >> level).max(1), (t.height >> level).max(1), depth]
}

/// A copy's region: the box's origin and size, else `whole` from 0; cut to
/// what `source` and the destination's `room` from `at` hold.
fn region(source_box: Option<[u32; 6]>, whole: [u32; 3], source: [u32; 3], at: [u32; 3], room: [u32; 3]) -> ([u32; 3], [u32; 3]) {
    let (origin, size) = match source_box {
        Some(b) => ([b[0], b[1], b[2]], [b[3].saturating_sub(b[0]), b[4].saturating_sub(b[1]), b[5].saturating_sub(b[2])]),
        None => ([0; 3], whole),
    };
    let size = std::array::from_fn(|k| size[k].min(source[k].saturating_sub(origin[k])).min(room[k].saturating_sub(at[k])));
    (origin, size)
}

/// Where a footprint's texel `at` is in its buffer, and the bytes a `size`
/// texel region from it spans: (byte offset, bytes, row pitch, image pitch).
fn footprint_span(f: &crate::resource::PlacedFootprint, at: [u32; 3], size: [u32; 3]) -> Option<(u64, u64, u64, u64)> {
    let (element, block) = crate::resource::element(f.format)?;
    let blocks = |t: u32| u64::from(t).div_ceil(block);
    let pitch = u64::from(f.row_pitch);
    let image = pitch * blocks(f.height);
    let offset = f.offset + u64::from(at[2]) * image + u64::from(at[1]) / block * pitch + u64::from(at[0]) / block * element;
    let bytes = u64::from(size[2]).saturating_sub(1) * image + blocks(size[1]).saturating_sub(1) * pitch + blocks(size[0]) * element;
    Some((offset, bytes, pitch, image))
}

/// Whether Metal 4 texture-blit bookend `s.barrier()` calls may be omitted so
/// `submit_metal4_impl`'s subresource `m4_blit_need_bar` overlaps consecutive
/// disjoint `CopyTextureRegion(X)` / `CopyResource(X)` blits (`WINMAC_M4_TEX_BLIT_OV=1`).
/// Strictly gated on `WINMAC_METAL4=1` so Metal 3 stays 100% unchanged.
#[inline]
fn m4_omit_tex_copy_bookends() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::mac_switches::m4_tex_blit_ov() && crate::switch::on("WINMAC_METAL4"))
}

impl Recording {
    /// Brings copy source `t` up to date with what the title wrote into its
    /// memory, as before a draw reads it (bypassing the once-per-frame check
    /// so reused staging textures updated mid-frame are never copied stale).
    fn fresh(&mut self, t: &Arc<MetalTexture>) {
        if let Some(staging) = t.refresh_now(crate::frame::current(), &mut self.current.stream) {
            self.current.staging.push(staging);
        }
    }

    /// `CopyTextureRegion` on the GPU: texture to texture, buffer rows to a
    /// texture (title memory, read as the GPU runs the copy) and a texture
    /// to buffer rows (written into title memory, which the title reads
    /// after its fence). False if it cannot be (counted): depth and stencil
    /// textures, formats of different texel sizes, regions past a wrap.
    fn copy_region(&mut self, dst: &super::CopyLocation, at: [u32; 3], src: &super::CopyLocation, source_box: Option<[u32; 6]>) -> bool {
        self.copy_region_inner(dst, at, src, source_box, true)
    }

    fn copy_region_inner(
        &mut self,
        dst: &super::CopyLocation,
        at: [u32; 3],
        src: &super::CopyLocation,
        source_box: Option<[u32; 6]>,
        bracket: bool,
    ) -> bool {
        self.flush_clears_for(src.resource);
        self.flush_clears_for(dst.resource);
        self.last_pass_stores.clear();
        self.invalidate_discard_resource(dst.resource);
        const FOOTPRINT: u32 = 1;
        let plain = |t: &MetalTexture| !format::has_depth(t.format) && !format::has_stencil(t.format);
        match (src.kind == FOOTPRINT, dst.kind == FOOTPRINT) {
            (false, false) => {
                let (Some((from, level, slice, from_format)), Some((to, to_level, to_slice, to_format))) =
                    (texture_at(src.resource, src.footprint.offset as u32), texture_at(dst.resource, dst.footprint.offset as u32))
                else {
                    return false;
                };
                let from_elem = crate::resource::element(from_format);
                let to_elem = crate::resource::element(to_format);
                // Block-size-matched uncompressed <-> BC copy (e.g. RGBA32_UINT -> BC3):
                // Metal forbids direct texture-to-texture copy between uncompressed and
                // block-compressed formats, so bounce through a pooled GPU buffer.
                if let (Some((fe, fb)), Some((te, tb))) = (from_elem, to_elem)
                    && fe == te
                    && ((fb == 1 && tb == 4) || (fb == 4 && tb == 1))
                    && plain(&from)
                    && plain(&to)
                {
                    let whole = level_size(&from, level);
                    let to_lvl = level_size(&to, to_level);
                    let (origin, src_size, dst_size, bw, bh) = if fb == 1 && tb == 4 {
                        let to_blocks = [
                            to_lvl[0].saturating_sub(at[0]).div_ceil(4),
                            to_lvl[1].saturating_sub(at[1]).div_ceil(4),
                            to_lvl[2].saturating_sub(at[2]),
                        ];
                        let (orig, sz) = region(source_box, whole, whole, [0; 3], to_blocks);
                        let dsz = [
                            (sz[0].saturating_mul(4)).min(to_lvl[0].saturating_sub(at[0])),
                            (sz[1].saturating_mul(4)).min(to_lvl[1].saturating_sub(at[1])),
                            sz[2],
                        ];
                        (orig, sz, dsz, sz[0], sz[1])
                    } else {
                        let room_texels = [
                            to_lvl[0].saturating_sub(at[0]).saturating_mul(4),
                            to_lvl[1].saturating_sub(at[1]).saturating_mul(4),
                            to_lvl[2].saturating_sub(at[2]),
                        ];
                        let (orig, sz) = region(source_box, whole, whole, [0; 3], room_texels);
                        let (bw, bh) = (sz[0].div_ceil(4), sz[1].div_ceil(4));
                        let dsz = [
                            bw.min(to_lvl[0].saturating_sub(at[0])),
                            bh.min(to_lvl[1].saturating_sub(at[1])),
                            sz[2],
                        ];
                        (orig, sz, dsz, bw, bh)
                    };
                    if src_size.contains(&0) || dst_size.contains(&0) {
                        return true;
                    }
                    let row = u64::from(bw) * fe;
                    let image = row * u64::from(bh);
                    let bytes = (image * u64::from(src_size[2])) as usize;
                    let Some(buf) = crate::metal::metal().and_then(|m| m.new_buffer(bytes.next_multiple_of(1 << 16))) else {
                        return false;
                    };
                    self.end_pass();
                    self.fresh(&from);
                    let s = &mut self.current.stream;
                    s.barrier_own();
                    s.download(from.handle, level, slice, origin, src_size, buf.handle, 0, row, image);
                    s.barrier_own();
                    s.upload(buf.handle, 0, row, image, to.handle, to_level, to_slice, at, dst_size);
                    s.barrier_own();
                    to.gpu_wrote();
                    self.current.keep.extend([from, to]);
                    self.current.temp_buffers.push(TempBuffer(buf.handle));
                    return true;
                }
                let whole = level_size(&from, level);
                let (origin, size) = region(source_box, whole, whole, at, level_size(&to, to_level));
                if size.contains(&0) {
                    return true;
                }
                // The depth plane between a depth-stencil texture and a depth
                // texture of the same depth format (D32_FLOAT_S8X24 and
                // D32_FLOAT): Metal copies no texels between two formats, but
                // its blits move a depth-stencil texture's depth plane to and
                // from a buffer, so bounce it through one.
                if from.format != to.format && depth32_pair(from.format, to.format) && depth_plane_copy() {
                    let row = u64::from(size[0]) * 4;
                    let image = row * u64::from(size[1]);
                    let bytes = (image * u64::from(size[2])) as usize;
                    let Some(buf) = crate::metal::metal().and_then(|m| m.new_buffer(bytes.next_multiple_of(1 << 16))) else {
                        return false;
                    };
                    self.end_pass();
                    self.fresh(&from);
                    self.use_depth_twin(&from, crate::metal::texture::DEPTH, false);
                    self.use_depth_twin(&to, crate::metal::texture::DEPTH, true);
                    let s = &mut self.current.stream;
                    s.barrier_own();
                    s.download(from.handle, level, slice, origin, size, buf.handle, 0, row, image);
                    s.barrier_own();
                    s.upload(buf.handle, 0, row, image, to.handle, to_level, to_slice, at, size);
                    s.barrier_own();
                    to.gpu_wrote();
                    self.current.keep.extend([from, to]);
                    self.current.temp_buffers.push(TempBuffer(buf.handle));
                    self.note_texback(dst.resource);
                    return true;
                }
                // Formats that differ but hold texels of one size: through a
                // view of the source in the destination's format.
                let source = if from.format == to.format {
                    from.handle
                } else {
                    let same = from_elem.is_some() && from_elem == to_elem;
                    let slices = if from.kind == 7 { 1 } else { from.depth_or_layers };
                    if !plain(&from) || !plain(&to) {
                        return false;
                    }
                    match same.then(|| from.view((to.format, from.kind, 0, from.mips, 0, slices, 0))).flatten() {
                        Some(v) => v.handle,
                        None => {
                            static LOG_C1: AtomicU64 = AtomicU64::new(0);
                            if LOG_C1.fetch_add(1, Ordering::Relaxed) < 5 {
                                tracing::warn!(from_format, to_format, from_mtl = from.format, to_mtl = to.format, from_w = from.width, from_h = from.height, to_w = to.width, to_h = to.height, same, "metal: copy refused (formats)");
                            }
                            return false;
                        }
                    }
                };
                self.end_pass();
                self.fresh(&from);
                self.use_depth_twin(&from, crate::metal::texture::DEPTH, false);
                self.use_depth_twin(&to, crate::metal::texture::DEPTH, true);
                let omit = m4_omit_tex_copy_bookends();
                let do_bracket = bracket && !omit;
                let s = &mut self.current.stream;
                if do_bracket {
                    s.barrier_own();
                }
                s.copy_texture((source, level, slice), origin, size, (to.handle, to_level, to_slice), at);
                if do_bracket {
                    s.barrier_own();
                }
                to.gpu_wrote();
                if !self.pending_uav_discards.is_empty() {
                    self.note_uav_discard_cleared(
                        dst.resource as usize,
                        to.handle,
                        1u8.checked_shl(to_level).unwrap_or(0),
                    );
                }
                self.current.keep.extend([from, to]);
                self.note_texback(dst.resource);
                true
            }
            (true, false) => {
                let Some((to, level, slice, _)) = texture_at(dst.resource, dst.footprint.offset as u32) else { return false };
                let f = &src.footprint;
                let Some((base, _)) = crate::resource::buffer_bytes(src.resource) else { return false };
                let extent = [f.width, f.height, f.depth];
                let (origin, size) = region(source_box, extent, extent, at, level_size(&to, level));
                if size.contains(&0) {
                    return true;
                }
                let Some((offset, bytes, pitch, image)) = footprint_span(f, origin, size) else { return false };
                if !plain(&to) {
                    return false;
                }
                let omit = m4_omit_tex_copy_bookends();
                let place = crate::metal::memory::translate(base as u64 + offset, bytes);
                if let Some(place) = place.filter(|p| p.left as u64 >= bytes) {
                    self.end_pass();
                    let s = &mut self.current.stream;
                    if !omit {
                        s.barrier_own();
                    }
                    s.upload(place.handle, place.offset, pitch, image, to.handle, level, slice, at, size);
                    s.fix_place_for(0, 1, base as u64 + offset, bytes, place.gpu, Use::From);
                    if !omit {
                        s.barrier_own();
                    }
                } else {
                    let alloc = (bytes as usize).next_multiple_of(65536);
                    let Some(buf) = crate::metal::metal().and_then(|m| m.new_buffer_unzeroed(alloc)) else {
                        return false;
                    };
                    self.end_pass();
                    let s = &mut self.current.stream;
                    if !omit {
                        s.barrier_own();
                    }
                    s.upload(buf.handle, 0, pitch, image, to.handle, level, slice, at, size);
                    if !omit {
                        s.barrier_own();
                    }
                    self.current.buffer_uploads.push(BufferUpload {
                        src_va: base as u64 + offset,
                        dst_ptr: buf.cpu as *mut u8,
                        len: bytes as usize,
                        handle: buf.handle,
                    });
                }
                to.gpu_wrote();
                if !self.pending_uav_discards.is_empty() {
                    self.note_uav_discard_cleared(
                        dst.resource as usize,
                        to.handle,
                        1u8.checked_shl(level).unwrap_or(0),
                    );
                }
                self.current.keep.push(to);
                true
            }
            (false, true) => {
                let Some((from, level, slice, _)) = texture_at(src.resource, src.footprint.offset as u32) else { return false };
                let f = &dst.footprint;
                let Some((base, _)) = crate::resource::buffer_bytes(dst.resource) else { return false };
                let whole = level_size(&from, level);
                let (origin, size) = region(source_box, whole, whole, at, [f.width, f.height, f.depth]);
                if size.contains(&0) {
                    return true;
                }
                let Some((offset, bytes, pitch, image)) = footprint_span(f, at, size) else { return false };
                if !plain(&from) {
                    return false;
                }
                let omit = m4_omit_tex_copy_bookends();
                let place = crate::metal::memory::translate(base as u64 + offset, bytes);
                if let Some(place) = place.filter(|p| p.left as u64 >= bytes) {
                    self.end_pass();
                    self.fresh(&from);
                    let s = &mut self.current.stream;
                    if !omit {
                        s.barrier_own();
                    }
                    s.download(from.handle, level, slice, origin, size, place.handle, place.offset, pitch, image);
                    s.fix_place_for(9, 10, base as u64 + offset, bytes, place.gpu, Use::To);
                    self.current.gpu_writes.push(((base as u64 + offset) as usize, bytes as usize));
                    if !omit {
                        s.barrier_own();
                    }
                } else {
                    let alloc = (bytes as usize).next_multiple_of(65536);
                    let Some(buf) = crate::metal::metal().and_then(|m| m.new_buffer_unzeroed(alloc)) else {
                        return false;
                    };
                    self.end_pass();
                    self.fresh(&from);
                    let s = &mut self.current.stream;
                    if !omit {
                        s.barrier_own();
                    }
                    s.download(from.handle, level, slice, origin, size, buf.handle, 0, pitch, image);
                    if !omit {
                        s.barrier_own();
                    }
                    self.current.buffer_downloads.push(BufferDownload {
                        dst_va: base as u64 + offset,
                        src_ptr: buf.cpu as *const u8,
                        len: bytes as usize,
                        handle: buf.handle,
                    });
                }
                if crate::mac_switches::drain_scope_diag() {
                    self.drain_scope_state = 3;
                }
                self.current.keep.push(from);
                true
            }
            (true, true) => false,
        }
    }

    /// `CopyResource` of two textures: every level and slice the two share.
    fn copy_whole(&mut self, dst: This, src: This) -> bool {
        let (Some(from), Some(to)) = (crate::metal::texture::texture(src), crate::metal::texture::texture(dst)) else {
            return false;
        };
        let (mips, layers) = (from.mips.min(to.mips), if from.kind == 7 { 1 } else { from.depth_or_layers.min(to.depth_or_layers) });
        let location = |resource, index| super::CopyLocation {
            resource,
            kind: 0,
            // A subresource index shares the footprint's first dword.
            footprint: crate::resource::PlacedFootprint { offset: u64::from(index), format: 0, width: 0, height: 0, depth: 0, row_pitch: 0 },
        };
        self.flush_clears_for(src);
        self.flush_clears_for(dst);
        self.last_pass_stores.clear();
        self.invalidate_discard_resource(dst);
        if !self.pending_uav_discards.is_empty() {
            self.note_uav_discard_cleared(dst as usize, to.handle, u8::MAX);
        }
        let omit = m4_omit_tex_copy_bookends();
        self.end_pass();
        if !omit {
            self.current.stream.barrier_own();
        }
        let mut all = true;
        for slice in 0..layers {
            for level in 0..mips {
                let (s, d) = (slice * from.mips + level, slice * to.mips + level);
                all &= self.copy_region_inner(&location(dst, d), [0; 3], &location(src, s), None, false);
            }
        }
        if !omit {
            self.current.stream.barrier_own();
        }
        all
    }
}

extern "system" fn copy_texture_region(
    this: This,
    dst: *const super::CopyLocation,
    x: u32,
    y: u32,
    z: u32,
    src: *const super::CopyLocation,
    source_box: *const [u32; 6],
) {
    // SAFETY: the title passes both locations (null tolerated) and a box or null.
    let (Some(dst), Some(src), b) = (unsafe { dst.as_ref() }, unsafe { src.as_ref() }, unsafe { source_box.as_ref() }.copied())
    else {
        return;
    };
    with(this, |r| {
        if !r.copy_region(dst, [x, y, z], src, b) {
            // A copy the GPU path cannot make is dropped: counted, and named
            // for the first 16 and every 1024th after.
            static DROPPED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = DROPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if n < 16 || n % 1024 == 0 {
                tracing::warn!(n, dst_kind = dst.kind, src_kind = src.kind, "metal: a texture copy was dropped");
            }
        }
    });
}

extern "system" fn copy_texture_region_x(
    this: This,
    dst: *const super::CopyLocation,
    x: u32,
    y: u32,
    z: u32,
    src: *const super::CopyLocation,
    source_box: *const [u32; 6],
    _flags: u32,
) {
    copy_texture_region(this, dst, x, y, z, src, source_box);
}

extern "system" fn copy_resource(this: This, dst: This, src: This) {
    match (crate::resource::buffer_bytes(dst), crate::resource::buffer_bytes(src)) {
        (Some((_, a)), Some((_, b))) => copy_buffer_region(this, dst, 0, src, 0, a.min(b)),
        _ => with(this, |r| {
            let _ = r.copy_whole(dst, src);
        }),
    }
}

extern "system" fn copy_resource_x(this: This, dst: This, src: This, _flags: u32) {
    copy_resource(this, dst, src);
}

extern "system" fn resolve(_: This, _: This, _: u32, _: This, _: u32, _: u32) {
    // Dropped: the first few are logged, so a run says whether the title resolves.
    static DROPPED: AtomicU64 = AtomicU64::new(0);
    let n = DROPPED.fetch_add(1, Ordering::Relaxed);
    if n < 4 || n.is_power_of_two() {
        tracing::warn!(n, "metal: a multisample resolve was dropped");
    }
}

extern "system" fn clear_unordered_uint(
    this: This,
    _gpu: u64,
    cpu: u64,
    _resource: This,
    values: *const [u32; 4],
    count: u32,
    rects: *const RECT,
) {
    clear_unordered(this, cpu, values, false, count, rects);
}

extern "system" fn clear_unordered_float(
    this: This,
    _gpu: u64,
    cpu: u64,
    _resource: This,
    values: *const [f32; 4],
    count: u32,
    rects: *const RECT,
) {
    clear_unordered(this, cpu, values.cast(), true, count, rects);
}

fn clear_unordered(this: This, cpu: u64, values: *const [u32; 4], float: bool, count: u32, rects: *const RECT) {
    // SAFETY: four 32-bit values (null tolerated).
    let Some(&vals) = (unsafe { values.as_ref() }) else { return };
    // SAFETY: `count` rects when non-null.
    let rects = if count > 0 && !rects.is_null() { unsafe { std::slice::from_raw_parts(rects, count as usize) } } else { &[] };
    let Some(view) = crate::descriptor::view(cpu) else { return };
    with_state(this, |r| {
        r.clear_view(&view, vals, float, rects);
    });
}

impl Recording {
    /// Clears what the unordered `view` shows, all of it or only `rects`; false if it shows nothing that can be cleared.
    fn clear_view(&mut self, view: &crate::descriptor::View, vals: [u32; 4], float: bool, rects: &[RECT]) -> bool {
        let (buf_target, tex_target) = match view {
            crate::descriptor::View::Unordered(res, _, desc) => match crate::resource::buffer_bytes(*res as This) {
                Some((at, len)) => (Some((at as u64, len, *desc)), None),
                None => (None, Some((*res as This, *desc))),
            },
            crate::descriptor::View::Placed(_, res, desc) if res[0] == 1 => {
                let len = u64::from(res[4]) | (u64::from(res[5]) << 32);
                let at = u64::from(desc[10]) | (u64::from(desc[11]) << 32);
                let words: Option<[u32; 10]> = desc[..10].try_into().ok();
                (Some((at, len, words)), None)
            }
            crate::descriptor::View::Placed(..) => match crate::descriptor::host::placed_texture(view) {
                Some(crate::descriptor::View::Unordered(res, _, desc)) => (None, Some((res as This, desc))),
                _ => (None, None),
            },
            _ => (None, None),
        };
        let r = self;
        if let Some((at, len, desc)) = buf_target {
            let (offset, size) = desc.as_ref().map_or((0, len), |d| crate::descriptor::metal::buffer_range(d, true, len));
            if size == 0 {
                return false;
            }
            let va = at.saturating_add(offset);
            let Some(place) = r.translate_cached(va, size) else { return false };
            let avail = size.min(place.left as u64);
            if avail == 0 {
                return false;
            }
            r.end_pass();
            let channels: u32 = desc.as_ref().map_or(1, |d| {
                if d[1] != 1 || d[8] & 1 != 0 || d[5] != 0 || d[0] == 0 {
                    1
                } else {
                    match crate::resource::element(d[0]).map(|(b, _)| b) {
                        Some(16) => 4,
                        Some(8) => 2,
                        _ => 1,
                    }
                }
            });
            let v0 = vals[0];
            let byte = (v0 & 0xff) as u8;
            let uniform_byte = v0 == u32::from_ne_bytes([byte; 4]);
            if vals == [0; 4] || (channels == 1 && uniform_byte) {
                r.current.stream.fill(place.handle, place.offset, avail, byte);
                r.current.stream.fix_place_for(0, 1, va, avail, place.gpu, Use::Clear);
            } else {
                let dwords = (avail / 4) as u32;
                if dwords > 0 {
                    note_clear(place.handle, || format!("buffer at {va:#x}, {avail} bytes, offset {:#x} in its span, values {vals:x?}", place.offset));
                    r.current.stream.clear_uav(
                        0,
                        place.handle,
                        place.offset,
                        u64::from(dwords) | (u64::from(channels) << 32),
                        0,
                        vals,
                    );
                    r.current.stream.fix_place_for(1, 2, va, avail, place.gpu, Use::Clear);
                }
            }
            r.current.gpu_writes.push((va as usize, avail as usize));
            if crate::mac_switches::drain_scope_diag() {
                r.drain_scope_state = 3;
            }
            return true;
        }
        let Some((resource, desc)) = tex_target else { return false };
        let t = match desc.map(|d| d[0]) {
            Some(dxgi) if dxgi != 0 => crate::metal::texture::texture_as(resource, dxgi),
            _ => crate::metal::texture::texture(resource),
        };
        let Some(t) = t else { return false };
        r.flush_clears_for(resource);
        r.end_pass();
        r.last_pass_stores.clear();
        r.invalidate_discard_handle(resource as usize, t.handle);
        crate::metal::texture::note_unordered(&t);
        r.note_texback(resource);
        let all = |n: u32, of: u32| if n == u32::MAX || n == 0 { of } else { n };
        let (dxgi, dim, level, first_slice, slice_count, plane) = match desc {
            Some(d) => {
                let w = &d[2..];
                let pl = match d[1] {
                    4 => w[1] as usize,
                    5 => w[3] as usize,
                    _ => 0,
                };
                let (lvl, sl, sls) = match d[1] {
                    3 | 5 | 8 => (w[0], w[1], all(w[2], t.depth_or_layers.saturating_sub(w[1]))),
                    _ => (w[0], 0, 1),
                };
                (d[0], d[1], lvl, sl, sls, pl)
            }
            None => (0, 4, 0, 0, 1, 0),
        };
        let pc = if dxgi == 0 { 0 } else { crate::resource::pc_format(dxgi) };
        let (dst_tex, view_format, int_kind) = if format::has_depth(t.format) || format::has_stencil(t.format) {
            if rects.is_empty() && r.clear_without_twin(resource, &t, plane, (level, first_slice, slice_count), vals[0], float) {
                return true;
            }
            let Some(twin) = t.depth_twin() else { return false };
            let Some(pt) = twin.planes.get(plane) else { return false };
            if crate::mac_switches::depth_twin_diag() {
                crate::metal::texture::note_depth_twin_diag(&t, 1);
            }
            r.use_depth_twin(&t, crate::metal::texture::TWIN, true);
            let vf = if plane == 1 {
                format::mtl::R8_UINT
            } else if twin.is_u16 {
                format::mtl::R16_UINT
            } else {
                format::mtl::R32_UINT
            };
            (pt.clone(), vf, Some(false))
        } else {
            if !format::shader_writable(t.format) {
                return false;
            }
            let req = if pc == 0 { format::mtl::INVALID } else { format::pixel(pc) };
            let vf = if req != format::mtl::INVALID && format::shader_writable(req) { req } else { t.format };
            let ik = if pc != 0 {
                crate::descriptor::host::integer_format(pc)
            } else {
                match vf {
                    format::mtl::R8_UINT | format::mtl::R16_UINT | format::mtl::R32_UINT | format::mtl::RG8_UINT
                    | format::mtl::RG16_UINT | format::mtl::RG32_UINT | format::mtl::RGBA8_UINT
                    | format::mtl::RGBA16_UINT | format::mtl::RGBA32_UINT | format::mtl::RGB10A2_UINT => Some(false),
                    format::mtl::R8_SINT | format::mtl::R16_SINT | format::mtl::R32_SINT | format::mtl::RG8_SINT
                    | format::mtl::RG16_SINT | format::mtl::RG32_SINT | format::mtl::RGBA8_SINT
                    | format::mtl::RGBA16_SINT | format::mtl::RGBA32_SINT => Some(true),
                    _ => None,
                }
            };
            (t.clone(), vf, ik)
        };
        let level = level.min(dst_tex.mips.saturating_sub(1));
        let is_3d = dst_tex.kind == crate::metal::texture::kind::THREE;
        let max_slices = if is_3d { (dst_tex.depth_or_layers >> level).max(1) } else { dst_tex.depth_or_layers.max(1) };
        let first_slice = if is_3d { 0 } else { first_slice.min(max_slices.saturating_sub(1)) };
        let avail_slices = max_slices.saturating_sub(first_slice).max(1);
        let view_kind = if is_3d {
            crate::metal::texture::kind::THREE
        } else if matches!(dim, 3 | 5) || slice_count > 1 {
            crate::metal::texture::kind::TWO_ARRAY
        } else {
            crate::metal::texture::kind::TWO
        };
        let view_slices = if view_kind == crate::metal::texture::kind::TWO { 1 } else { slice_count.min(avail_slices).max(1) };
        let (v_sl, v_cnt) = if is_3d { (0, 1) } else { (first_slice, view_slices) };
        let Some(v) = dst_tex.view((view_format, view_kind, level, 1, v_sl, v_cnt, 0)) else { return false };
        let mip_w = (dst_tex.width >> level).max(1);
        let mip_h = (dst_tex.height >> level).max(1);
        let base = match view_kind {
            crate::metal::texture::kind::TWO_ARRAY => 4,
            crate::metal::texture::kind::THREE => 7,
            _ => 1,
        };
        let type_off = match int_kind {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        };
        let clear_vals = if !float && int_kind.is_none() {
            crate::clear_values::normalized(view_format, vals).unwrap_or_else(|| vals.map(|u| (u as f32).to_bits()))
        } else {
            vals
        };
        let z = if is_3d { max_slices } else { view_slices };
        note_clear(v.handle, || {
            format!(
                "texture {:#x} {}x{}x{} kind {} format {} mips {}, level {level} slices {v_sl}+{v_cnt}, view format {view_format}, values {clear_vals:x?}, rects {}",
                resource as usize, dst_tex.width, dst_tex.height, dst_tex.depth_or_layers, dst_tex.kind, dst_tex.format, dst_tex.mips, rects.len()
            )
        });
        if rects.is_empty() {
            if !r.pending_uav_discards.is_empty() {
                r.note_uav_discard_cleared(
                    resource as usize,
                    t.handle,
                    1u8.checked_shl(level).unwrap_or(0),
                );
            }
            r.current.stream.clear_uav(
                base + type_off,
                v.handle,
                0,
                u64::from(mip_w) | (u64::from(mip_h) << 32),
                u64::from(z),
                clear_vals,
            );
        } else {
            for rc in rects {
                let x0 = rc.left.max(0) as u32;
                let y0 = rc.top.max(0) as u32;
                let x1 = (rc.right.max(0) as u32).min(mip_w);
                let y1 = (rc.bottom.max(0) as u32).min(mip_h);
                if x1 > x0 && y1 > y0 {
                    r.current.stream.clear_uav(
                        base + type_off,
                        v.handle,
                        u64::from(x0) | (u64::from(y0) << 32),
                        u64::from(x1 - x0) | (u64::from(y1 - y0) << 32),
                        u64::from(z),
                        clear_vals,
                    );
                }
            }
        }
        r.current.keep.push(dst_tex);
        if !Arc::ptr_eq(&t, r.current.keep.last().unwrap()) {
            r.current.keep.push(t);
        }
        if crate::mac_switches::drain_scope_diag() {
            r.drain_scope_state = 3;
        }
        true
    }
}

fn defer_write(this: This, address: u64, what: Written, bytes: usize) {
    if address == 0 {
        return;
    }
    with_state(this, |r| r.current.after.push((address, what, bytes)));
}

/// mac: with `WINMAC_METAL_FRAME_LEVELS=2` (the bridge's per-frame counts, which name a UAV clear by the handle it
/// clears): what each handle a UAV clear goes to is, once, so that a clear the counts show on alternate frames can be
/// named.
fn note_clear(handle: u64, what: impl FnOnce() -> String) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static SEEN: std::sync::Mutex<Option<std::collections::HashSet<u64>>> = std::sync::Mutex::new(None);
    if !*ON.get_or_init(|| std::env::var("WINMAC_METAL_FRAME_LEVELS").as_deref() == Ok("2")) {
        return;
    }
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.get_or_insert_with(Default::default).insert(handle) {
        tracing::info!(handle = format_args!("{handle:#x}"), what = %what(), "metal: a UAV clear's target");
    }
}

extern "system" fn write32(this: This, address: u64, value: u32, _flush: u32, _flags: u32) {
    defer_write(this, address, Written::Value(u64::from(value)), 4);
}

extern "system" fn write64(this: This, address: u64, value: u64, _flush: u32, flags: u32) {
    let what = super::written_kind(value, flags);
    defer_write(this, address, what, 8);
}

fn wait(this: This, wait: ValueWait) {
    let uploads = list_uploads(this);
    with_state(this, |r| {
        if !r.current.stream.is_empty() || !r.current.after.is_empty() {
            r.close_with(uploads);
        }
        r.current.waits.push(wait);
    });
}

extern "system" fn sync_top(this: This, flags: u32, _control: u32, _address: u64, _size: u64) {
    static SYNCS_TOP: AtomicU64 = AtomicU64::new(0);
    let n = SYNCS_TOP.fetch_add(1, Ordering::Relaxed) + 1;
    if n == 1 || n == 100 || n == 10_000 {
        tracing::info!(n, flags = format_args!("{flags:#x}"), "metal: console top-of-pipe sync recorded");
    }
    if rage_sync_clear_opt() && crate::title_programs::lists().sync_top_is_noop(flags) {
        RAGE_OPT_STATS[2].fetch_add(1, Ordering::Relaxed);
        ENHANCED_ELIDED[2].fetch_add(1, Ordering::Relaxed);
        with_state(this, |r| r.current.stream.note_free(Freed::All)); // no barrier, but the title may read answers from here on
        return;
    }
    if enhanced_barrier_opt() && crate::title_programs::lists().sync_is_noop(flags) {
        ENHANCED_ELIDED[2].fetch_add(1, Ordering::Relaxed);
        with_state(this, |r| r.current.stream.note_free(Freed::All)); // no barrier, but the title may read answers from here on
        return;
    }
    with_state(this, |r| {
        r.flush_pending_clears("sync_top");
        r.end_pass();
        if clamp_hoist_diag_on() {
            r.current.stream.barrier_with_diag(false, BAR_DIAG_ORIG_SYNC_TOP);
        } else {
            r.current.stream.barrier();
        }
        r.current.stream.note_free(Freed::All);
    });
}

extern "system" fn sync(this: This, flags: u32, _control: u32, _address: u64, _size: u64) {
    static SYNCS: AtomicU64 = AtomicU64::new(0);
    let n = SYNCS.fetch_add(1, Ordering::Relaxed) + 1;
    if n == 1 || n == 100 || n == 10_000 {
        tracing::info!(n, flags = format_args!("{flags:#x}"), "metal: console pipeline sync recorded");
    }
    if enhanced_barrier_opt() && crate::title_programs::lists().sync_is_noop(flags) {
        ENHANCED_ELIDED[2].fetch_add(1, Ordering::Relaxed);
        with_state(this, |r| r.current.stream.note_free(Freed::All)); // no barrier, but the title may read answers from here on
        return;
    }
    with_state(this, |r| {
        r.flush_pending_clears("sync");
        r.end_pass();
        if clamp_hoist_diag_on() {
            r.current.stream.barrier_with_diag(false, BAR_DIAG_ORIG_SYNC_BOT);
        } else {
            r.current.stream.barrier();
        }
        r.current.stream.note_free(Freed::All);
    });
}

extern "system" fn wait32(this: This, address: u64, comparison: u32, reference: u32, mask: u32, _flags: u32) {
    wait(this, ValueWait { address, bytes: 4, comparison, reference: u64::from(reference), mask: u64::from(mask) });
}

extern "system" fn wait64(this: This, address: u64, comparison: u32, reference: u64, _flags: u32) {
    wait(this, ValueWait { address, bytes: 8, comparison, reference, mask: u64::MAX });
}

extern "system" fn resolve_queries(this: This, _heap: This, kind: u32, _first: u32, count: u32, buffer: This, offset: u64) {
    let Some((at, len)) = crate::resource::buffer_bytes(buffer) else { return };
    // As the D3D12 path: occlusion counts pass (1 << 20), binary ones 1,
    // timestamps the clock, statistics zero.
    let (what, bytes) = super::query_value(kind);
    for i in 0..u64::from(count) {
        let address = at as u64 + offset + i * bytes;
        // Written 8 bytes at a time, as the D3D12 path does.
        for piece in 0..bytes / 8 {
            if address + (piece + 1) * 8 <= at as u64 + len {
                defer_write(this, address + piece * 8, if piece == 0 { what } else { Written::Value(0) }, 8);
            }
        }
    }
}

/// The Metal method table: [`super::list_table`]'s, with these in their slots.
pub(super) const fn table(newer: bool) -> [*const (); 160] {
    const METHODS: [(usize, *const ()); 46] = [
        (9, close as *const ()),
        (10, reset as *const ()),
        (12, draw as *const ()),
        (13, draw_indexed as *const ()),
        (14, dispatch as *const ()),
        (15, copy_buffer_region as *const ()),
        (16, copy_texture_region as *const ()),
        (17, copy_resource as *const ()),
        (19, resolve as *const ()),
        (20, topology as *const ()),
        (21, viewports as *const ()),
        (22, scissors as *const ()),
        (23, blend_factor as *const ()),
        (24, stencil_ref as *const ()),
        (25, set_pipeline as *const ()),
        (26, barrier as *const ()),
        (30, resolve_queries as *const ()),
        (32, heaps as *const ()),
        (35, compute_table as *const ()),
        (36, graphics_table as *const ()),
        (37, compute_constant as *const ()),
        (38, graphics_constant as *const ()),
        (39, compute_constants as *const ()),
        (40, graphics_constants as *const ()),
        (41, compute_view as *const ()),
        (42, graphics_view as *const ()),
        (43, compute_view as *const ()),
        (44, graphics_view as *const ()),
        (45, compute_view as *const ()),
        (46, graphics_view as *const ()),
        (47, index_buffer as *const ()),
        (48, vertex_buffers as *const ()),
        (50, targets as *const ()),
        (51, clear_dsv as *const ()),
        (52, clear_rtv as *const ()),
        (53, clear_unordered_uint as *const ()),
        (54, clear_unordered_float as *const ()),
        (55, discard_resource as *const ()),
        (59, execute_indirect as *const ()),
        (60, copy_memory as *const ()),
        (68, depth_bounds_metal as *const ()),
        (69, write32 as *const ()),
        (70, write64 as *const ()),
        (71, wait32 as *const ()),
        (72, wait64 as *const ()),
        (78, dispatch_x as *const ()),
    ];
    const MORE: [(usize, *const ()); 8] = [
        (83, copy_texture_region_x as *const ()),
        (84, copy_resource_x as *const ()),
        (98, dispatch_mesh_x as *const ()),
        (127, dispatch_mesh as *const ()),
        (129, sync_top as *const ()),
        (130, sync as *const ()),
        (137, reset_x as *const ()),
        (146, barrier_groups as *const ()),
    ];
    let mut f = list_table(newer);
    let mut i = 0;
    while i < METHODS.len() + MORE.len() {
        let (slot, method) = if i < METHODS.len() { METHODS[i] } else { MORE[i - METHODS.len()] };
        // 146 (enhanced barriers) is a newer list's own slot; the rest move
        // as `newer_slot` says.
        let at = if slot == 146 { slot } else if newer { super::newer_slot(slot) } else { slot };
        if slot != 146 || newer {
            f[at] = method;
        }
        i += 1;
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::CopyLocation;
    use crate::resource::{PlacedFootprint, buffer_bytes, test_buffer, test_texture, test_texture_for, texture_memory};

    /// `WINMAC_STREAM_ROOM`: a reset list's next recording starts with the room given to it; without the switch with none.
    #[test]
    fn a_reset_list_keeps_its_room() {
        use crate::metal::stream::room::{Room, tests::{places, record}};
        let mut r = Recording::default();
        record(&mut r.current.stream, 40, 64);
        let used = r.current.stream.room();
        r.close();
        assert_eq!((r.done.len(), r.room), (1, [Room::default(); 2]));
        r.room[1] = used;
        r.again(7);
        assert_eq!((r.pipeline, r.done.len(), r.room), (7, 0, [used; 2]));
        let at = places(&r.current.stream);
        record(&mut r.current.stream, 40, 64);
        assert_eq!((places(&r.current.stream), r.current.stream.room()), (at, used));
    }

    /// A list begins with a blend factor of ones, the first time and after every reset.
    #[test]
    fn a_list_begins_with_a_blend_factor_of_ones() {
        let mut r = Recording::default();
        assert_eq!(r.blend, BlendFactor([1.0; 4]));
        r.blend = BlendFactor([0.25, 0.5, 0.0, 1.0]);
        r.again(7);
        assert_eq!(r.blend, BlendFactor([1.0; 4]));
    }

    #[test]
    fn stage_constants_keep_offsets_and_clear_reused_words() {
        let mut out = vec![0xff; 512];
        for n in [0, 1, 3, 16, 64, 65, 128] {
            out.truncate(3);
            let words = append_constants(&mut out, n);
            assert_eq!(words.len(), n as usize);
            assert!(words.iter().all(|word| *word == [0; 4]));
            if let Some(last) = words.last_mut() {
                *last = 0x12345678u32.to_le_bytes();
            }
            assert_eq!(&out[..3], &[0xff; 3]);
            assert_eq!(out.len(), 3 + n as usize * 4);
            if n > 0 {
                assert_eq!(&out[out.len() - 4..], &[0x78, 0x56, 0x34, 0x12]);
            }
        }
    }

    /// Barrier groups as the title builds them: the textures named, once each; a buffer record names no
    /// texture; a global group or a record without a resource is about everything.
    #[test]
    fn barrier_groups_name_their_textures() {
        fn texture_record(resource: usize) -> [u8; 64] {
            let mut r = [0u8; 64];
            // Layout RENDER_TARGET to SHADER_RESOURCE, every subresource.
            r[16..20].copy_from_slice(&2u32.to_le_bytes());
            r[20..24].copy_from_slice(&6u32.to_le_bytes());
            r[24..32].copy_from_slice(&resource.to_le_bytes());
            r[32..36].copy_from_slice(&u32::MAX.to_le_bytes());
            r
        }
        fn buffer_record(resource: usize) -> [u8; 40] {
            let mut r = [0u8; 40];
            r[16..24].copy_from_slice(&resource.to_le_bytes());
            r[32..40].copy_from_slice(&u64::MAX.to_le_bytes());
            r
        }
        let textures = [texture_record(0x1000), texture_record(0x2000), texture_record(0x1000)].concat();
        let buffers = [buffer_record(0x3000)].concat();
        let groups = [
            BarrierGroup { kind: GROUP_TEXTURE, count: 3, records: textures.as_ptr() },
            BarrierGroup { kind: GROUP_BUFFER, count: 1, records: buffers.as_ptr() },
            BarrierGroup { kind: GROUP_TEXTURE, count: 0, records: std::ptr::null() },
        ];
        // SAFETY: the records above.
        let (named, records) = unsafe { group_textures(&groups) }.unwrap();
        assert_eq!(named, [0x1000 as This, 0x2000 as This]);
        assert_eq!(records, [3, 1]);

        let globals = [0u8; 16];
        let global = [BarrierGroup { kind: 0, count: 1, records: globals.as_ptr() }];
        // SAFETY: as above.
        assert!(unsafe { group_textures(&global) }.is_err());
        let unnamed = texture_record(0);
        let no_resource = [BarrierGroup { kind: GROUP_TEXTURE, count: 1, records: unnamed.as_ptr() }];
        // SAFETY: as above.
        assert!(unsafe { group_textures(&no_resource) }.is_err());
        let unread = [BarrierGroup { kind: GROUP_BUFFER, count: 1, records: std::ptr::null() }];
        // SAFETY: as above.
        assert!(unsafe { group_textures(&unread) }.is_err());
    }

    #[test]
    fn enhanced_barrier_filter_elides_only_provably_noop_sync_and_read_transitions() {
        const SYNC_CS: u32 = 0x80;
        const SYNC_RT: u32 = 0x40;
        const SYNC_COPY: u32 = 0x200;
        const SYNC_SPLIT: u32 = 0x8000_0000;
        const ACC_COMMON: u32 = 0;
        const ACC_RT: u32 = 0x8;
        const ACC_UAV: u32 = 0x10;
        const ACC_DSW: u32 = 0x20;
        const ACC_DSR: u32 = 0x40;
        const ACC_SRV: u32 = 0x80;
        const ACC_INDIRECT: u32 = 0x200;
        const ACC_COPY_DST: u32 = 0x400;
        const ACC_COPY_SRC: u32 = 0x800;
        const ACC_AS_READ: u32 = 0x4000;
        const ACC_AS_WRITE: u32 = 0x8000;
        const ACC_NO_ACCESS: u32 = 0x8000_0000;

        // 1. Provably no-op barriers (zero execution dependency or pure read-to-read).
        assert!(enhanced_record_is_noop(0, SYNC_RT, ACC_NO_ACCESS, ACC_RT, 0));
        assert!(enhanced_record_is_noop(SYNC_RT, 0, ACC_RT, ACC_NO_ACCESS, 0));
        assert!(enhanced_record_is_noop(0, 0, ACC_COMMON, ACC_COMMON, TEXTURE_BARRIER_FLAG_DISCARD));
        assert!(enhanced_record_is_noop(SYNC_CS, SYNC_CS, ACC_SRV, ACC_SRV, 0));
        assert!(enhanced_record_is_noop(SYNC_CS, SYNC_CS, ACC_DSR, ACC_SRV, 0));
        assert!(enhanced_record_is_noop(SYNC_COPY, SYNC_CS, ACC_COPY_SRC, ACC_INDIRECT | ACC_SRV, 0));
        assert!(enhanced_record_is_noop(SYNC_CS, SYNC_CS, ACC_AS_READ, ACC_SRV, 0));

        // 2. Active hazards that MUST NEVER be elided.
        assert!(!enhanced_record_is_noop(SYNC_RT, SYNC_CS, ACC_RT, ACC_SRV, 0), "RAW RT->SRV");
        assert!(!enhanced_record_is_noop(SYNC_CS, SYNC_CS, ACC_SRV, ACC_UAV, 0), "WAR SRV->UAV");
        assert!(!enhanced_record_is_noop(SYNC_CS, SYNC_CS, ACC_UAV, ACC_UAV, 0), "WAW UAV->UAV");
        assert!(!enhanced_record_is_noop(SYNC_CS, SYNC_CS, ACC_UAV, ACC_SRV, 0), "RAW UAV->SRV");
        assert!(!enhanced_record_is_noop(SYNC_CS, SYNC_CS, ACC_DSW, ACC_DSR, 0), "RAW DSW->DSR");
        assert!(!enhanced_record_is_noop(SYNC_COPY, SYNC_CS, ACC_COPY_DST, ACC_SRV, 0), "RAW CopyDst->SRV");
        assert!(!enhanced_record_is_noop(SYNC_CS, SYNC_CS, ACC_AS_WRITE, ACC_AS_READ, 0), "RAW RT AS");
        assert!(!enhanced_record_is_noop(SYNC_CS, SYNC_CS, ACC_COMMON, ACC_SRV, 0), "COMMON before");
        assert!(!enhanced_record_is_noop(SYNC_CS, SYNC_CS, ACC_SRV, ACC_COMMON, 0), "COMMON after");
        // Enhanced aliasing barrier: both syncs non-zero, NO_ACCESS before!
        assert!(
            !enhanced_record_is_noop(SYNC_RT, SYNC_COPY, ACC_NO_ACCESS, ACC_COPY_SRC, 0),
            "Aliasing barrier must NEVER be elided"
        );
        // Split barrier with write hazard.
        assert!(!enhanced_record_is_noop(SYNC_CS, SYNC_SPLIT, ACC_UAV, ACC_SRV, 0), "Split UAV->SRV");
        // Discard barrier with non-zero syncs.
        assert!(
            !enhanced_record_is_noop(SYNC_CS, SYNC_RT, ACC_SRV, ACC_SRV, TEXTURE_BARRIER_FLAG_DISCARD),
            "DISCARD with non-zero syncs kept conservatively"
        );
    }

    #[test]
    fn enhanced_barrier_groups_collapse_noop_batches_and_preserve_active_hazards() {
        fn global_rec(sb: u32, sa: u32, ab: u32, aa: u32) -> [u8; 16] {
            let mut r = [0u8; 16];
            r[0..4].copy_from_slice(&sb.to_le_bytes());
            r[4..8].copy_from_slice(&sa.to_le_bytes());
            r[8..12].copy_from_slice(&ab.to_le_bytes());
            r[12..16].copy_from_slice(&aa.to_le_bytes());
            r
        }
        fn tex_rec(sb: u32, sa: u32, ab: u32, aa: u32, res: usize, flags: u32) -> [u8; 64] {
            let mut r = [0u8; 64];
            r[0..4].copy_from_slice(&sb.to_le_bytes());
            r[4..8].copy_from_slice(&sa.to_le_bytes());
            r[8..12].copy_from_slice(&ab.to_le_bytes());
            r[12..16].copy_from_slice(&aa.to_le_bytes());
            r[24..32].copy_from_slice(&res.to_le_bytes());
            r[56..60].copy_from_slice(&flags.to_le_bytes());
            r
        }
        fn buf_rec(sb: u32, sa: u32, ab: u32, aa: u32, res: usize) -> [u8; 40] {
            let mut r = [0u8; 40];
            r[0..4].copy_from_slice(&sb.to_le_bytes());
            r[4..8].copy_from_slice(&sa.to_le_bytes());
            r[8..12].copy_from_slice(&ab.to_le_bytes());
            r[12..16].copy_from_slice(&aa.to_le_bytes());
            r[16..24].copy_from_slice(&res.to_le_bytes());
            r[32..40].copy_from_slice(&u64::MAX.to_le_bytes());
            r
        }

        // 1. All-noop mixed batch (Global SYNC_NONE + Texture SRV->SRV + Buffer SYNC_NONE) collapses completely.
        let g_noop = global_rec(0, 0x80, 0, 0x80);
        let t_noop = tex_rec(0x80, 0x80, 0x80, 0x40, 0x1000, 0);
        let b_noop = buf_rec(0x80, 0, 0x10, 0x80, 0x2000);
        let groups_noop = [
            BarrierGroup { kind: GROUP_GLOBAL, count: 1, records: g_noop.as_ptr() },
            BarrierGroup { kind: GROUP_TEXTURE, count: 1, records: t_noop.as_ptr() },
            BarrierGroup { kind: GROUP_BUFFER, count: 1, records: b_noop.as_ptr() },
        ];
        // SAFETY: valid test records above.
        let plan = unsafe { analyze_barrier_groups(&groups_noop, true, false) }.unwrap();
        assert!(!plan.need_barrier);
        assert!(!plan.ends_pass);
        assert!(plan.global.is_none());
        assert!(plan.textures.is_empty());
        assert_eq!(plan.elided_records, 3);

        // 2. Compute-only buffer UAV barrier keeps `need_barrier=true` without forcing `ends_pass=true`.
        let b_uav = buf_rec(0x80, 0x80, 0x10, 0x80, 0x3000);
        let groups_cs = [BarrierGroup { kind: GROUP_BUFFER, count: 1, records: b_uav.as_ptr() }];
        // SAFETY: valid test record above.
        let plan_cs = unsafe { analyze_barrier_groups(&groups_cs, true, false) }.unwrap();
        assert!(plan_cs.need_barrier);
        assert!(!plan_cs.ends_pass);
        assert!(plan_cs.global.is_none());

        // 3. Aliasing texture barrier (RT -> COPY, NO_ACCESS -> COPY_SOURCE) is strictly preserved.
        let t_alias = tex_rec(0x40, 0x200, 0x8000_0000, 0x800, 0x4000, 0);
        let groups_alias = [BarrierGroup { kind: GROUP_TEXTURE, count: 1, records: t_alias.as_ptr() }];
        // SAFETY: valid test record above.
        let plan_alias = unsafe { analyze_barrier_groups(&groups_alias, true, false) }.unwrap();
        assert!(plan_alias.need_barrier);
        assert!(plan_alias.ends_pass);
        assert_eq!(plan_alias.textures, [0x4000 as This]);
        assert_eq!(plan_alias.elided_records, 0);

        // 4. Active global UAV barrier sets global + need_barrier + ends_pass.
        let g_uav = global_rec(0x80, 0x80, 0x10, 0x10);
        let groups_g = [BarrierGroup { kind: GROUP_GLOBAL, count: 1, records: g_uav.as_ptr() }];
        // SAFETY: valid test record above.
        let plan_g = unsafe { analyze_barrier_groups(&groups_g, true, false) }.unwrap();
        assert!(plan_g.need_barrier);
        assert!(plan_g.ends_pass);
        assert!(plan_g.global.is_some());
    }

    #[test]
    fn tbdr_overlap_frag_only_and_discard_extraction_respect_d3d12_sync_after() {
        fn tex_rec_full(sb: u32, sa: u32, ab: u32, aa: u32, lb: u32, res: usize, i0: u32, nm: u32, flags: u32) -> [u8; 64] {
            let mut r = [0u8; 64];
            r[0..4].copy_from_slice(&sb.to_le_bytes());
            r[4..8].copy_from_slice(&sa.to_le_bytes());
            r[8..12].copy_from_slice(&ab.to_le_bytes());
            r[12..16].copy_from_slice(&aa.to_le_bytes());
            r[16..20].copy_from_slice(&lb.to_le_bytes());
            r[24..32].copy_from_slice(&res.to_le_bytes());
            r[32..36].copy_from_slice(&i0.to_le_bytes());
            r[36..40].copy_from_slice(&nm.to_le_bytes());
            r[56..60].copy_from_slice(&flags.to_le_bytes());
            r
        }

        // 1. RT -> PIXEL_SHADING (0x10) | DEPTH_STENCIL (0x20) | RENDER_TARGET (0x40): frag_only = true!
        let t_frag = tex_rec_full(0x40, 0x10 | 0x20 | 0x40, 0x8, 0x80, 0, 0x5000, u32::MAX, 0, 0);
        let g_frag = [BarrierGroup { kind: GROUP_TEXTURE, count: 1, records: t_frag.as_ptr() }];
        let p_frag = unsafe { analyze_barrier_groups(&g_frag, false, true) }.unwrap();
        assert!(p_frag.need_barrier);
        assert!(p_frag.frag_only, "PIXEL_SHADING/DEPTH/RT SyncAfter allows MTLStageFragment wait");
        assert!(p_frag.discards.is_empty());
        assert_eq!(
            p_frag.clear_flush,
            [0x5000 as This],
            "RT -> SRV (0x80) must flush any deferred PendingClear before K_BARRIER"
        );

        // Staying in RT (0x8), DSW (0x20), or NO_ACCESS (0x8000_0000) keeps PendingClear deferred.
        for stay_acc in [0x8u32, 0x20, 0x8 | 0x20, 0x8000_0000] {
            let t_stay = tex_rec_full(0x40, 0x40, 0x8, stay_acc, 0, 0x5100, u32::MAX, 0, 0);
            let g_stay = [BarrierGroup { kind: GROUP_TEXTURE, count: 1, records: t_stay.as_ptr() }];
            let p_stay = unsafe { analyze_barrier_groups(&g_stay, false, false) }.unwrap();
            assert!(p_stay.clear_flush.is_empty(), "AccessAfter {stay_acc:#x} must not force clear_flush");
        }
        // Transitioning to COMMON (0) MUST flush PendingClear before K_BARRIER.
        let t_common = tex_rec_full(0x40, 0x10, 0x8, 0, 0, 0x5200, u32::MAX, 0, 0);
        let g_common = [BarrierGroup { kind: GROUP_TEXTURE, count: 1, records: t_common.as_ptr() }];
        let p_common = unsafe { analyze_barrier_groups(&g_common, false, false) }.unwrap();
        assert_eq!(p_common.clear_flush, [0x5200 as This]);

        // 2. SYNC_NONE (0) and every vertex/mesh/index/indirect/all/predication/split/unknown SyncAfter MUST force frag_only = false!
        for vertex_sync in [0u32, 0x1, 0x2, 0x4, 0x8, 0x800, 0x1000, 0x2000, 0x4000, 0x10_0000, 0x8000_0000] {
            let t_v = tex_rec_full(0x40, vertex_sync, 0x8, 0x80, 0, 0x5000, u32::MAX, 0, 0);
            let g_v = [BarrierGroup { kind: GROUP_TEXTURE, count: 1, records: t_v.as_ptr() }];
            let p_v = unsafe { analyze_barrier_groups(&g_v, false, false) }.unwrap();
            assert!(!p_v.frag_only, "SyncAfter {vertex_sync:#x} must force full M4_RENDER_ALL wait");
        }
        // Global and Buffer records with SyncAfter == 0 (when elide_noops=false) MUST also force frag_only = false!
        let mut g_sa0 = [0u8; 16];
        g_sa0[0..4].copy_from_slice(&0x40u32.to_le_bytes());
        let p_gsa0 = unsafe {
            analyze_barrier_groups(&[BarrierGroup { kind: GROUP_GLOBAL, count: 1, records: g_sa0.as_ptr() }], false, false)
        }
        .unwrap();
        assert!(!p_gsa0.frag_only, "Global SyncAfter=0 must force full M4_RENDER_ALL wait");
        let mut b_sa0 = [0u8; 40];
        b_sa0[0..4].copy_from_slice(&0x40u32.to_le_bytes());
        b_sa0[16..24].copy_from_slice(&0x5300usize.to_le_bytes());
        let p_bsa0 = unsafe {
            analyze_barrier_groups(&[BarrierGroup { kind: GROUP_BUFFER, count: 1, records: b_sa0.as_ptr() }], false, false)
        }
        .unwrap();
        assert!(!p_bsa0.frag_only, "Buffer SyncAfter=0 must force full M4_RENDER_ALL wait");

        // 3. LAYOUT_UNDEFINED (0xffffffff) and TEXTURE_BARRIER_FLAG_DISCARD (0x1) extract DiscardRange!
        let t_undef = tex_rec_full(0, 0x40, 0x8000_0000, 0x8, BARRIER_LAYOUT_UNDEFINED, 0x6000, u32::MAX, 0, 0);
        let g_undef = [BarrierGroup { kind: GROUP_TEXTURE, count: 1, records: t_undef.as_ptr() }];
        let p_undef = unsafe { analyze_barrier_groups(&g_undef, true, true) }.unwrap();
        assert!(!p_undef.need_barrier, "SYNC_NONE barrier elided when elide_noops=true");
        assert_eq!(p_undef.discards.len(), 1, "UNDEFINED layout still records discard range");
        assert_eq!(p_undef.discards[0].resource, 0x6000);
        assert_eq!(p_undef.discards[0].planes, 0b11);

        // 4. Partial-rect DiscardResource MUST be rejected; null region accepts whole resource.
        #[repr(C)]
        struct TestRegion { num_rects: u32, _pad: u32, rects: usize, first: u32, count: u32 }
        let partial = TestRegion { num_rects: 1, _pad: 0, rects: 0x1000, first: 0, count: 1 };
        assert!(unsafe { discard_range_from_region(0x7000 as This, (&raw const partial).cast()) }.is_none());
        let whole = unsafe { discard_range_from_region(0x7000 as This, std::ptr::null()) }.unwrap();
        assert_eq!(whole.planes, 0b11);
        assert_eq!((whole.mip_start, whole.mip_end), (0, u16::MAX));
    }

    #[test]
    fn barriers_name_what_they_free() {
        let named = |found: &dyn Fn(&mut dyn FnMut(Freed))| {
            let mut out = Vec::new();
            found(&mut |what| out.push(what));
            out
        };
        let legacy = |kind: u32, flags: u32, first: usize, after: u32| {
            super::super::Barrier { kind, flags, first: first as This, second: 0x8 << 32 | 0xffff_ffff, last: u64::from(after) }
        };
        let list = [
            legacy(0, 0, 0x1000, 0x40),  // a transition for compute programs
            legacy(0, 0, 0x2000, 0x800), // to a copy's source
            legacy(0, 1, 0x3000, 0x40),  // only its beginning
            legacy(0, 2, 0x3000, 0x40),  // and its end
            legacy(2, 0, 0x4000, 0),     // UAV
        ];
        // SAFETY: the barriers above; the resources are only named.
        let got = named(&|free| unsafe { barriers_free(list.len() as u32, list.as_ptr(), free) });
        assert_eq!(got, [Freed::Named(0x1000), Freed::Named(0x3000), Freed::Named(0x4000)]);
        for all in [legacy(1, 0, 0x5000, 0), legacy(2, 0, 0, 0)] {
            // SAFETY: as above.
            assert_eq!(named(&|free| unsafe { barriers_free(1, &all, free) }), [Freed::All], "aliasing, and no resource");
        }
        // SAFETY: nothing to read.
        assert_eq!(named(&|free| unsafe { barriers_free(0, std::ptr::null(), free) }), [Freed::All]);

        let record = |len: usize, sync_after: u32, access_after: u32, resource: usize| {
            let mut r = vec![0u8; len];
            r[4..8].copy_from_slice(&sync_after.to_le_bytes());
            r[12..16].copy_from_slice(&access_after.to_le_bytes());
            if len > 16 {
                r[16..24].copy_from_slice(&resource.to_le_bytes());
            }
            r
        };
        let buffers = [record(40, 0x80, 0x80, 0x1000), record(40, 0x200, 0x800, 0x2000), record(40, 0x800, 0x200, 0x3000)].concat();
        let (global, copies, texture) = (record(16, 1, 0x10, 0), record(16, 0x200, 0x800, 0), [0xffu8; 64]);
        let group = |kind: u32, count: u32, records: &[u8]| BarrierGroup { kind, count, records: records.as_ptr() };
        let of = |groups: &[BarrierGroup]| {
            // SAFETY: the records above; the resources are only named.
            named(&|free| unsafe { groups_free(groups.len() as u32, groups.as_ptr().cast(), free) })
        };
        assert!(of(&[group(GROUP_TEXTURE, 1, &texture)]).is_empty(), "a texture frees no answer");
        let read = [Freed::Named(0x1000), Freed::Named(0x3000)];
        assert_eq!(of(&[group(GROUP_TEXTURE, 1, &texture), group(GROUP_BUFFER, 3, &buffers), group(GROUP_GLOBAL, 1, &copies)]), read);
        assert_eq!(of(&[group(GROUP_GLOBAL, 1, &global)]), [Freed::All]);
        assert_eq!(of(&[group(GROUP_BUFFER, 1, &record(40, 1, 0, 0))]), [Freed::All], "no resource");
        assert_eq!(of(&[group(7, 1, &global)]), [Freed::All], "a kind nobody knows");
        assert_eq!(of(&[group(GROUP_BUFFER, RECORDS_READ + 1, &buffers)]), [Freed::All], "too many to read");
    }

    #[test]
    fn defer_clears_barrier_and_alias_conflict_rules_are_airtight() {
        const ACC_COMMON: u32 = 0;
        const ACC_RT: u32 = 0x8;
        const ACC_UAV: u32 = 0x10;
        const ACC_DSW: u32 = 0x20;
        const ACC_DSR: u32 = 0x40;
        const ACC_SRV: u32 = 0x80;
        const ACC_COPY_SRC: u32 = 0x800;
        const ACC_NO_ACCESS: u32 = BARRIER_ACCESS_NO_ACCESS;
        const LAY_COMMON: u32 = 0;
        const LAY_RT: u32 = BARRIER_LAYOUT_RENDER_TARGET;
        const LAY_DSW: u32 = BARRIER_LAYOUT_DEPTH_STENCIL_WRITE;
        const LAY_SRV: u32 = 6;
        const LAY_UNDEF: u32 = BARRIER_LAYOUT_UNDEFINED;

        // 1. Staying in RT/DSW write access keeps pending clear parked.
        assert!(!barrier_flushes_pending_clear(ACC_RT, LAY_RT, LAY_RT, 0, true));
        assert!(!barrier_flushes_pending_clear(ACC_DSW, LAY_DSW, LAY_DSW, 0, true));
        assert!(!barrier_flushes_pending_clear(ACC_NO_ACCESS, LAY_RT, LAY_RT, 0, true));
        assert!(!barrier_flushes_pending_clear(ACC_NO_ACCESS, LAY_DSW, LAY_DSW, 0, true));

        // 2. Any transition out of RT/DSW (SRV/UAV/DSR/COPY/COMMON), DISCARD, LAYOUT_UNDEFINED,
        //    or NO_ACCESS layout transition out of RT/DSW MUST flush pending clears.
        for aa in [ACC_COMMON, ACC_SRV, ACC_UAV, ACC_DSR, ACC_COPY_SRC, ACC_RT | ACC_SRV] {
            assert!(barrier_flushes_pending_clear(aa, LAY_RT, LAY_SRV, 0, true), "aa={aa:#x}");
        }
        assert!(barrier_flushes_pending_clear(ACC_RT, LAY_UNDEF, LAY_RT, 0, true), "UNDEFINED alias-in");
        assert!(
            barrier_flushes_pending_clear(ACC_RT, LAY_RT, LAY_RT, TEXTURE_BARRIER_FLAG_DISCARD, true),
            "DISCARD flag"
        );
        assert!(barrier_flushes_pending_clear(ACC_NO_ACCESS, LAY_RT, LAY_COMMON, 0, true), "NO_ACCESS->COMMON");
        assert!(barrier_flushes_pending_clear(ACC_NO_ACCESS, LAY_RT, LAY_SRV, 0, true), "NO_ACCESS->SRV");
        assert!(barrier_flushes_pending_clear(ACC_NO_ACCESS, LAY_DSW, LAY_UNDEF, 0, true), "NO_ACCESS->UNDEF");

        // 3. `analyze_barrier_groups_with(..., defer_clears = true)` populates `clear_flush` even on
        //    SYNC_NONE no-op records when transitioning out of RT/DSW or from UNDEFINED, while
        //    leaving pure RT->RT / DSW->DSW clear_flush empty.
        let make_tex = |sb: u32, sa: u32, ab: u32, aa: u32, lb: u32, la: u32, res: usize, fl: u32| -> [u8; 64] {
            let mut r = [0u8; 64];
            r[0..4].copy_from_slice(&sb.to_le_bytes());
            r[4..8].copy_from_slice(&sa.to_le_bytes());
            r[8..12].copy_from_slice(&ab.to_le_bytes());
            r[12..16].copy_from_slice(&aa.to_le_bytes());
            r[16..20].copy_from_slice(&lb.to_le_bytes());
            r[20..24].copy_from_slice(&la.to_le_bytes());
            r[24..32].copy_from_slice(&res.to_le_bytes());
            r[56..60].copy_from_slice(&fl.to_le_bytes());
            r
        };
        let t_stay = make_tex(0x40, 0x40, ACC_RT, ACC_RT, LAY_RT, LAY_RT, 0x1100, 0);
        let p_stay = unsafe {
            analyze_barrier_groups_with(
                &[BarrierGroup { kind: GROUP_TEXTURE, count: 1, records: t_stay.as_ptr() }],
                false,
                false,
                true,
            )
        }
        .unwrap();
        assert!(p_stay.clear_flush.is_empty(), "RT->RT must not flush deferred clear");

        let t_noacc = make_tex(0x40, 0, ACC_RT, ACC_NO_ACCESS, LAY_RT, LAY_COMMON, 0x2200, 0);
        let p_noacc = unsafe {
            analyze_barrier_groups_with(
                &[BarrierGroup { kind: GROUP_TEXTURE, count: 1, records: t_noacc.as_ptr() }],
                true,
                false,
                true,
            )
        }
        .unwrap();
        assert_eq!(p_noacc.clear_flush, vec![0x2200 as This], "SYNC_NONE NO_ACCESS->COMMON must still flush");

        // Global split/no-op barrier MUST NOT be elided when `defer_clears == true` so pending clears flush.
        let mut g_split = [0u8; 16];
        g_split[0..4].copy_from_slice(&0x40u32.to_le_bytes()); // SyncBefore = RT, SyncAfter = NONE
        g_split[12..16].copy_from_slice(&ACC_NO_ACCESS.to_le_bytes());
        let p_glob = unsafe {
            analyze_barrier_groups_with(
                &[BarrierGroup { kind: GROUP_GLOBAL, count: 1, records: g_split.as_ptr() }],
                true,
                false,
                true,
            )
        }
        .unwrap();
        assert!(
            p_glob.need_barrier && p_glob.global.is_some() && p_glob.clear_flush_all,
            "GROUP_GLOBAL must set clear_flush_all and flush clears under defer_clears"
        );
        // Active non-noop GROUP_GLOBAL (e.g. RT -> SRV/UAV bindless sync) also sets clear_flush_all.
        let mut g_active = [0u8; 16];
        g_active[0..4].copy_from_slice(&0x40u32.to_le_bytes()); // SyncBefore = RT
        g_active[4..8].copy_from_slice(&0x10u32.to_le_bytes()); // SyncAfter = COMPUTE
        g_active[8..12].copy_from_slice(&ACC_RT.to_le_bytes());
        g_active[12..16].copy_from_slice(&ACC_UAV.to_le_bytes());
        let p_glob_act = unsafe {
            analyze_barrier_groups_with(
                &[BarrierGroup { kind: GROUP_GLOBAL, count: 1, records: g_active.as_ptr() }],
                true,
                false,
                true,
            )
        }
        .unwrap();
        assert!(p_glob_act.clear_flush_all && p_glob_act.global.is_some());

        // 4. `byte_spans_overlap` and `clear_conflicts_target` alias-pool checks.
        assert!(byte_spans_overlap((0x1000, 0x3000), (0x2000, 0x4000)));
        assert!(!byte_spans_overlap((0x1000, 0x2000), (0x2000, 0x3000)));
        assert!(!byte_spans_overlap((0, 0), (0x1000, 0x2000)));
        // Same resource pointer -> conflict.
        assert!(clear_conflicts_target(0x10, 1, false, (0, 0), 0x10, 2, false, (0, 0)));
        // Same Metal handle (different resource wrapper) -> conflict.
        assert!(clear_conflicts_target(0x10, 77, false, (0, 0), 0x20, 77, false, (0, 0)));
        // Overlapping alias-pool byte spans -> conflict.
        assert!(clear_conflicts_target(0x10, 1, true, (0x1000, 0x4000), 0x20, 2, true, (0x3000, 0x5000)));
        // Disjoint alias-pool byte spans -> safe.
        assert!(!clear_conflicts_target(0x10, 1, true, (0x1000, 0x2000), 0x20, 2, true, (0x2000, 0x3000)));
        // Overlapping non-pool placed-memory byte spans -> conflict (catches non-alias-pool VA aliasing).
        assert!(clear_conflicts_target(0x10, 1, false, (0x1000, 0x4000), 0x20, 2, false, (0x1000, 0x4000)));
        // Disjoint non-pool byte spans -> safe.
        assert!(!clear_conflicts_target(0x10, 1, false, (0x1000, 0x2000), 0x20, 2, false, (0x4000, 0x5000)));
    }

    #[test]
    fn tbdr_recording_consumes_discards_once_and_patches_store_dont_care_per_plane() {
        let mut r = Recording::default();
        let whole = DiscardRange {
            resource: 0x9000,
            mip_start: 0,
            mip_end: u16::MAX,
            slice_start: 0,
            slice_end: u16::MAX,
            planes: 0b11,
        };
        // LoadActionDontCare is consumed once per plane; subsequent pass falls back to Load.
        r.note_discard_with_handle(whole, 42);
        assert!(r.consume_discard(42, 0, 0, 1, 0b01));
        assert!(!r.consume_discard(42, 0, 0, 1, 0b01), "second bind must use LoadActionLoad");
        assert!(r.consume_discard(42, 0, 0, 1, 0b10), "stencil plane still discarded until consumed");
        assert!(!r.consume_discard(42, 0, 0, 1, 0b10));

        // Retroactive MTLStoreActionDontCare patches only the matching plane after pass ends.
        let c0 = Attachment { texture: 42, level: 0, slice: 0, load: 0, store: 0 };
        let d = Attachment { texture: 43, level: 0, slice: 0, load: 0, store: 0 };
        let st = Attachment { texture: 43, level: 0, slice: 0, load: 0, store: 0 };
        let base = r.current.stream.pass(&[(c0, [0.0; 4])], Some((d, 1.0)), Some((st, 0)), (1280, 720), 1, 1);
        r.current.stream.end_pass();
        r.last_pass_stores = vec![
            PassStoreRecord { resource: 0x9000, handle: 42, level: 0, slice: 0, slice_count: 1, action_word_idx: base + 2, plane_bit: 0b01 },
            PassStoreRecord { resource: 0x9001, handle: 43, level: 0, slice: 0, slice_count: 1, action_word_idx: base + 42, plane_bit: 0b01 },
            PassStoreRecord { resource: 0x9001, handle: 43, level: 0, slice: 0, slice_count: 1, action_word_idx: base + 46, plane_bit: 0b10 },
        ];
        // Depth-only clear/discard patches depth (base+42) while leaving stencil (base+46) stored!
        let depth_only = DiscardRange { resource: 0x9001, mip_start: 0, mip_end: 1, slice_start: 0, slice_end: 1, planes: 0b01 };
        r.try_store_dont_care_range(depth_only, 43);
        assert_eq!(r.current.stream.words()[base + 2], 0, "color untouched");
        assert_eq!(r.current.stream.words()[base + 42], 1 << 8, "depth patched to StoreActionDontCare");
        assert_eq!(r.current.stream.words()[base + 46], 0, "stencil remains StoreActionStore");
    }

    #[test]
    fn clear_batching_respects_safety_invariants() {
        // Multi-attachment clear batching packs up to 8 colors + 1 depth of matching
        // (size, layers) with distinct handles, and splits on 9th color, 2nd depth, duplicate
        // handle, or mismatched size/layers.
        let mut seen: Vec<Handle> = (1..=8).collect();
        // 8 colors + 1 depth -> fits!
        assert!(clear_fits_batch(8, (1280, 720), 1, 8, false, &seen, (1280, 720), 1, 9, true));
        // 9th color -> splits!
        assert!(!clear_fits_batch(8, (1280, 720), 1, 8, false, &seen, (1280, 720), 1, 9, false));
        // 2nd depth -> splits!
        assert!(!clear_fits_batch(2, (1280, 720), 1, 1, true, &seen[..2], (1280, 720), 1, 9, true));
        // Duplicate base handle -> splits!
        assert!(!clear_fits_batch(2, (1280, 720), 1, 2, false, &seen[..2], (1280, 720), 1, 1, false));
        // Mismatched size or layers -> splits!
        seen.truncate(1);
        assert!(!clear_fits_batch(1, (1280, 720), 1, 1, false, &seen, (1920, 1080), 1, 2, false));
        assert!(!clear_fits_batch(1, (1280, 720), 1, 1, false, &seen, (1280, 720), 4, 2, false));
    }

    /// Texture copies as the recorder records them, run on the GPU (under
    /// Wine with the bridge; else SKIPPED): a box of title texture A into B
    /// at an offset (A brought up to date from its memory first), all of B
    /// into title buffer rows, a box of those rows into texture C at an
    /// offset, and all of C into another buffer; every texel checked.
    #[test]
    fn depth_views_name_their_level_and_slice_after_their_flags() {
        // A read-only (flags 1) 2D depth view of mip 0: level 0, not 1.
        assert_eq!(view_level_and_slice(&[1, 40, 3, 1, 0, 0, 0], true), (0, 0));
        // A 2D array depth view: flags 2, mip 1, first slice 3.
        assert_eq!(view_level_and_slice(&[1, 40, 4, 2, 1, 3, 1], true), (1, 3));
        // Its multisample array: first slice 2.
        assert_eq!(view_level_and_slice(&[1, 40, 6, 0, 2, 1, 0], true), (0, 2));
        // Render target views keep theirs: a 2D array (mip 2, slice 5), 3D (mip 0, plane 7).
        assert_eq!(view_level_and_slice(&[1, 28, 5, 2, 5, 1, 0], false), (2, 5));
        assert_eq!(view_level_and_slice(&[1, 28, 8, 0, 7, 1, 0], false), (0, 7));
        assert_eq!(view_level_and_slice(&[0, 0, 0, 3, 3, 3, 3], true), (0, 0), "no description: the whole");
        assert_eq!(smallest((0, 0), (64, 32)), (64, 32));
        assert_eq!(smallest((1280, 720), (640, 1080)), (640, 720));
    }

    #[test]
    fn texture_copies_run_on_the_gpu_between_textures_and_title_memory() {
        let name = "texture_copies_run_on_the_gpu_between_textures_and_title_memory";
        let Some(m) = crate::metal::metal() else {
            println!("SKIPPED {name}: no Metal bridge (WINMAC_METAL_DLL, WINEDLLPATH)");
            return;
        };
        const RGBA8_UNORM: u32 = 28;
        let [a, b, c] = [(); 3].map(|_| test_texture(64, 64, RGBA8_UNORM, 1));
        let (memory, _) = texture_memory(a).expect("title memory");
        // SAFETY: A's 64 x 64 x 4 bytes, linear.
        let texels = unsafe { std::slice::from_raw_parts_mut(memory.cast_mut(), 64 * 64 * 4) };
        for (i, t) in texels.iter_mut().enumerate() {
            *t = (i * 7 % 251) as u8 | 1;
        }
        let rows = [(); 2].map(|_| test_buffer(1 << 16));
        for &buffer in &rows {
            let (at, len) = buffer_bytes(buffer).expect("buffer memory");
            assert_eq!(at as usize % (1 << 16), 0, "64 KiB aligned, as the wrap needs");
            crate::metal::memory::wrap(at as usize, len as usize);
        }
        let footprint = PlacedFootprint { offset: 0, format: RGBA8_UNORM, width: 64, height: 64, depth: 1, row_pitch: 256 };
        let mut r = Recording::default();
        assert!(r.copy_region(&CopyLocation::whole(b), [16, 0, 0], &CopyLocation::whole(a), Some([8, 8, 0, 40, 40, 1])));
        assert!(r.copy_region(&CopyLocation::placed(rows[0], footprint), [0; 3], &CopyLocation::whole(b), None));
        assert!(r.copy_region(&CopyLocation::whole(c), [32, 32, 0], &CopyLocation::placed(rows[0], footprint), Some([0, 0, 0, 32, 32, 1])));
        assert!(r.copy_region(&CopyLocation::placed(rows[1], footprint), [0; 3], &CopyLocation::whole(c), None));
        r.close();
        for segment in &r.done {
            let serial = m.submit_words(segment.stream.words(), 0).expect("the stream decodes");
            assert!(m.wait(serial, std::time::Duration::from_secs(5)) >= serial, "the GPU did not finish");
        }
        assert_eq!(m.errors(), 0, "a command buffer ended in an error");
        let a_at = |x: usize, y: usize| -> [u8; 4] { texels[(y * 64 + x) * 4..][..4].try_into().unwrap() };
        let b_at = |x: usize, y: usize| if (16..48).contains(&x) && y < 32 { a_at(x - 16 + 8, y + 8) } else { [0; 4] };
        let c_at = |x: usize, y: usize| if x >= 32 && y >= 32 { b_at(x - 32, y - 32) } else { [0; 4] };
        for (buffer, want, what) in [(rows[0], &b_at as &dyn Fn(usize, usize) -> [u8; 4], "B"), (rows[1], &c_at, "C")] {
            let (at, _) = buffer_bytes(buffer).unwrap();
            // SAFETY: the buffer's first 64 rows of 256 bytes; the GPU is done.
            let got = unsafe { std::slice::from_raw_parts(at.cast_const(), 64 * 256) };
            let wrong: Vec<(usize, usize)> =
                (0..64 * 64).map(|i| (i % 64, i / 64)).filter(|&(x, y)| got[y * 256 + x * 4..][..4] != want(x, y)).collect();
            assert!(wrong.is_empty(), "{what}: {} texels wrong, the first at {:?}", wrong.len(), wrong.first());
        }
        for &buffer in &rows {
            crate::metal::memory::unwrap(buffer_bytes(buffer).unwrap().0 as usize, 0);
        }
    }

    /// `WINMAC_TEXTURE_BACK_LINEAR`: what a pass left in a linear colour target is in title memory, row by row,
    /// before the title is told that the work is done. The bytes behind each row stay as they were, and so does
    /// all memory of a target in a layout of the GPU's own.
    #[test]
    fn a_linear_target_is_in_title_memory_before_the_title_is_told() {
        let name = "a_linear_target_is_in_title_memory_before_the_title_is_told";
        if crate::metal::metal().is_none() {
            println!("SKIPPED {name}: no Metal bridge (WINMAC_METAL_DLL, WINEDLLPATH)");
            return;
        }
        // 100 x 30 texels of 4 bytes: rows of 400 bytes that lie 512 apart.
        const ROW: usize = 400;
        const PITCH: usize = 512;
        const BYTES: usize = 30 * PITCH;
        let targets = [1, 0].map(|layout| test_texture_for(100, 30, 28, layout, 1));
        let memory = targets.map(|t| texture_memory(t).expect("title memory").0.cast_mut());
        let mut r = Recording::default();
        for (&target, &at) in targets.iter().zip(&memory) {
            // SAFETY: the memory of either texture holds that many bytes.
            unsafe { at.write_bytes(0xcd, BYTES) };
            let handle = Box::leak(Box::new([0u64; 16])).as_mut_ptr() as u64;
            crate::descriptor::create_rtv(std::ptr::null(), target, std::ptr::null(), handle);
            let view = crate::descriptor::rtv_record(handle).expect("a view");
            let (a, tex, size, slice_count, view_format) = attachment(&view, false).expect("a target");
            r.colors.push(Some(view));
            r.pending_clears.push(PendingClear {
                resource: target, a, tex, size, slice_count, view_format,
                depth: false, flags: 0, color: [0.2, 0.4, 0.6, 1.0], dval: 1.0, sval: 0,
            });
        }
        assert!(r.pass_looked(), "a pass that clears both");
        let told = buffer_bytes(test_buffer(1 << 16)).expect("buffer memory").0.cast::<u64>();
        // SAFETY: the buffer's first word.
        unsafe { told.write_volatile(0) };
        r.current.after.push((told as u64, Written::Value(1), 8));
        r.close();
        for segment in std::mem::take(&mut r.done) {
            crate::metal::queue::hold(told as usize + 0x100, segment);
        }
        let start = std::time::Instant::now();
        // SAFETY: the buffer's first word, which the completion thread writes.
        while unsafe { told.read_volatile() } != 1 {
            assert!(start.elapsed() < std::time::Duration::from_secs(5), "the GPU did not finish");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        // SAFETY: as above; nothing writes there any more.
        let [linear, own] = memory.map(|at| unsafe { std::slice::from_raw_parts(at.cast_const(), BYTES) });
        let texel = if crate::texback::linear_on() { [51, 102, 153, 255] } else { [0xcd; 4] };
        for row in linear.chunks_exact(PITCH) {
            assert!(row[..ROW].chunks_exact(4).all(|t| t == texel), "a row starts with {:?}", &row[..4]);
            assert!(row[ROW..].iter().all(|&b| b == 0xcd), "the bytes behind a row");
        }
        assert!(own.iter().all(|&b| b == 0xcd), "a target in another layout");
        let wanted = [28, 30, 42].map(|format| crate::texback::wanted(test_texture_for(100, 30, format, 1, 1)));
        assert_eq!(wanted, [crate::texback::linear_on(), false, false], "a picture, and two targets of whole numbers");
    }

    /// `WINMAC_WATER_FLOW`: a map that is cleared and never drawn into is in title memory once its list has run, in the
    /// layout the console's GPU has for it.
    #[test]
    fn a_map_that_is_only_cleared_is_in_title_memory() {
        let name = "a_map_that_is_only_cleared_is_in_title_memory";
        let Some(m) = crate::metal::metal() else {
            println!("SKIPPED {name}: no Metal bridge (WINMAC_METAL_DLL, WINEDLLPATH)");
            return;
        };
        crate::texback::force(true);
        // Render targets without a layout of the title's: `SW_64KB_R_X`, 1 and 4 bytes a texel.
        let targets = [(61, 1usize), (41, 4)].map(|(format, element)| (test_texture_for(256, 256, format, 0, 1), element << 16));
        let memory = targets.map(|(t, bytes)| {
            let (layout, at, size) = crate::resource::title_texture(t).expect("title memory");
            assert!(layout.render_tiled() && size == bytes, "{:?}", layout.desc);
            // SAFETY: the memory of either texture holds that many bytes.
            unsafe { (at as *mut u8).write_bytes(0xcd, size) };
            (at, size)
        });
        let this = crate::list::for_test();
        for (target, _) in targets {
            let handle = Box::leak(Box::new([0u64; 16])).as_mut_ptr() as u64;
            crate::descriptor::create_rtv(std::ptr::null(), target, std::ptr::null(), handle);
            clear_rtv(this, handle, &[128.0 / 255.0; 4], 0, std::ptr::null());
        }
        with_state(this, |r| {
            r.close();
            let mut backs = Vec::new();
            for segment in std::mem::take(&mut r.done) {
                let mut segment = Arc::into_inner(segment).expect("the only holder");
                let serial = m.submit(&mut segment.stream).expect("submit");
                assert!(m.wait(serial, std::time::Duration::from_secs(5)) >= serial, "the GPU did not finish");
                backs.append(&mut segment.texbacks);
            }
            assert_eq!(backs.len(), 2, "one copy of either map");
            crate::texback::land_all_metal(&backs);
        });
        crate::texback::force(false);
        // SAFETY: as above; nothing writes there any more.
        let [calm, height] = memory.map(|(at, size)| unsafe { std::slice::from_raw_parts(at as *const u8, size) });
        assert!(calm.iter().all(|&b| b == 128), "still water: {:?}", &calm[..4]);
        assert!(height.chunks_exact(4).all(|t| t == (128.0f32 / 255.0).to_le_bytes()), "{:?}", &height[..4]);
    }

    /// The title's Signal is told only once the copies of the work before it are in its memory. It comes here at another
    /// time in each round after the GPU is done, so most often while the completion thread is at the copies. All rounds
    /// are one frame: a target that many lists draw into is copied each time.
    #[test]
    fn a_signal_is_told_after_the_copies_of_the_work_before_it() {
        use std::time::{Duration, Instant};
        let name = "a_signal_is_told_after_the_copies_of_the_work_before_it";
        let Some(m) = crate::metal::metal() else {
            println!("SKIPPED {name}: no Metal bridge (WINMAC_METAL_DLL, WINEDLLPATH)");
            return;
        };
        // Large ones, whose copies take a while.
        let targets = [1024u32, 1023].map(|height| {
            let target = test_texture_for(1024, height, 28, 1, 1);
            let handle = Box::leak(Box::new([0u64; 16])).as_mut_ptr() as u64;
            crate::descriptor::create_rtv(std::ptr::null(), target, std::ptr::null(), handle);
            (target, handle)
        });
        let (memory, _) = texture_memory(targets[1].0).expect("title memory");
        let last = memory.wrapping_add(1023 * 4096 - 4).cast::<[u8; 4]>();
        let mut fence = std::ptr::null();
        let made = crate::fence::create(std::ptr::null(), 0, 0, &crate::fence::FENCE_IIDS[0], &mut fence);
        assert_eq!(made, crate::object::S_OK);
        let early = (1..=40u8).filter(|&round| {
            let mut r = Recording::default();
            for &(resource, handle) in &targets {
                let view = crate::descriptor::rtv_record(handle).expect("a view");
                let (a, tex, size, slice_count, view_format) = attachment(&view, false).expect("a target");
                r.colors.push(Some(view));
                r.pending_clears.push(PendingClear {
                    resource, a, tex, size, slice_count, view_format,
                    depth: false, flags: 0, color: [f32::from(round) / 255.0; 4], dval: 1.0, sval: 0,
                });
            }
            assert!(r.pass_looked(), "a pass that clears both");
            r.close();
            for segment in std::mem::take(&mut r.done) {
                crate::metal::queue::hold(fence as usize, segment);
            }
            let serial = crate::metal::queue::serial_for_token(crate::metal::queue::pending_token());
            m.wait(serial.unwrap_or(0), Duration::from_secs(5));
            let start = Instant::now();
            while start.elapsed() < Duration::from_micros(20 * u64::from(round)) {
                std::hint::spin_loop();
            }
            crate::metal::queue::signal(fence, fence, round.into());
            while crate::fence::value(fence) < round.into() {
                assert!(start.elapsed() < Duration::from_secs(5), "the Signal was never told");
                std::hint::spin_loop();
            }
            // SAFETY: the last texel of the second target's memory.
            (unsafe { last.read_volatile() }) != [round; 4]
        }).count();
        assert!(early == 0 || !crate::texback::linear_on(), "told before the copy was there: {early} times of 40");
    }

    #[cfg(winmac_dxc_metal)]
    const ROOT_VIEW: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/metal-root-view.dxil"));

    /// Root views a shader reads through the heap: the user data the
    /// recorder works out for a root SRV and a root UAV (heap indices of
    /// their wraps' raw views in the view heap twin, and the addresses'
    /// offsets there), given to root-view-test.hlsl, which reads 64 dwords
    /// through one and writes them plus one through the other. A root
    /// address no wrap holds reads 0.
    #[cfg(winmac_dxc_metal)]
    #[test]
    fn root_views_read_through_the_heap_find_their_wraps() {
        use winmac_shader::emit::root::{Param, ParamKind, RootLayout, with_root_signature};
        use winmac_shader::emit::{ROOT_SRV_VIEW, ROOT_UAV_VIEW, ROOT_VIEW_OFFSET};
        let name = "root_views_read_through_the_heap_find_their_wraps";
        let Some(m) = crate::metal::metal() else {
            println!("SKIPPED {name}: no Metal bridge (WINMAC_METAL_DLL, WINEDLLPATH)");
            return;
        };
        let layout = RootLayout {
            params: vec![Param { kind: ParamKind::Constants { dwords: 4 }, register: 0, space: 0, visibility: Visibility::All }],
            samplers: Vec::new(),
            flags: RootLayout::flags_for(true),
        };
        let container = with_root_signature(ROOT_VIEW, &layout.serialize()).expect("container");
        let pipeline = match m.compute_pipeline(&container) {
            Ok(p) => p,
            Err(e) if e.contains("WINMAC_MSC_LIB") => {
                println!("SKIPPED {name}: {e}");
                return;
            }
            Err(e) => panic!("pipeline: {e}"),
        };
        let [from, to] = [(); 2].map(|_| test_buffer(1 << 16));
        let at = |b: This| buffer_bytes(b).expect("buffer memory");
        for b in [from, to] {
            crate::metal::memory::wrap(at(b).0 as usize, at(b).1 as usize);
        }
        // SAFETY: the source's 64 KiB.
        let source = unsafe { std::slice::from_raw_parts_mut(at(from).0.cast::<u32>(), 1 << 14) };
        for (k, w) in source.iter_mut().enumerate() {
            *w = 5000 + k as u32;
        }
        let run = |read: u64, write: u64| {
            let mut r = Recording::default();
            r.roots[1] = vec![Root::View(read), Root::View(write)];
            let values = [(0, ROOT_SRV_VIEW), (0, ROOT_VIEW_OFFSET), (1, ROOT_UAV_VIEW), (1, ROOT_VIEW_OFFSET)]
                .map(|(slot, dword)| r.user_value(true, slot, RootType::Descriptor, dword).expect("a value"));
            let arguments: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
            let heaps = r.heap_handles();
            assert_ne!(heaps.0, 0, "our view heap twin");
            let mut s = Stream::default();
            s.dispatch(pipeline.handle, pipeline.threads, heaps, &arguments, [1, 1, 1]);
            let serial = m.submit(&mut s).expect("submit");
            assert!(m.wait(serial, std::time::Duration::from_secs(5)) >= serial, "the GPU did not finish");
            assert_eq!(m.errors(), 0, "a command buffer ended in an error");
        };
        let (read, write) = (at(from).0 as u64 + 0x1234 * 4, at(to).0 as u64 + 0x100);
        run(read, write);
        // SAFETY: the target's first 64 KiB; the GPU is done.
        let out = unsafe { std::slice::from_raw_parts(at(to).0.cast::<u32>(), 1 << 14) };
        for i in 0..64 {
            assert_eq!(out[0x40 + i], 5000 + 0x1234 + i as u32 + 1, "dword {i} through the root views");
        }
        // A root address in no wrap reads 0 (through the null pair).
        run(0x10, write + 0x400);
        // SAFETY: as above.
        let out = unsafe { std::slice::from_raw_parts(at(to).0.cast::<u32>(), 1 << 14) };
        assert!(out[0x140..0x180].iter().all(|&w| w == 1), "{:?}", &out[0x140..0x148]);
        for b in [from, to] {
            crate::metal::memory::unwrap(at(b).0 as usize, 0);
        }
        m.release(pipeline.handle);
    }

    /// Verifies blit-based depth-twin sync (twin -> depth/stencil -> twin) for
    /// both `Depth16Unorm` and `Depth32Float_Stencil8`, plus `K_CLEAR_UAV` for
    /// buffers and partial-rect 2D textures on real Apple Silicon Metal hardware.
    #[test]
    fn depth_twin_sync_and_clear_uav_work_on_metal() {
        let name = "depth_twin_sync_and_clear_uav_work_on_metal";
        let Some(m) = crate::metal::metal() else {
            println!("SKIPPED {name}: no Metal bridge (WINMAC_METAL_DLL, WINEDLLPATH)");
            return;
        };
        let test_depth = |dxgi: u32, check_stencil: bool| {
            let res = test_texture(16, 16, dxgi, 1);
            let mt = crate::metal::texture::texture(res).expect("depth metal texture");
            assert_eq!(mt.usage & 2, 0, "depth textures must not request ShaderWrite");
            let twin = mt.depth_twin().expect("depth twin");
            let p0 = &twin.planes[0];
            let (bpp, pattern_u32): (u64, u32) = if twin.is_u16 { (2, 0x7fff) } else { (4, 0.25f32.to_bits()) };
            let bpr = (16 * bpp).next_multiple_of(256);
            let out_d = m.new_buffer((bpr * 16).next_multiple_of(65536) as usize).expect("readback d");
            let out_s = m.new_buffer(65536).expect("readback s");
            let mut s = Stream::default();
            // Fill twin plane 0 (and stencil plane 1) via K_CLEAR_UAV, sync -> depth,
            // zero twin, sync depth -> twin, and download to verify exact round-trip.
            let v0 = p0.view((p0.format, crate::metal::texture::kind::TWO, 0, 1, 0, 1, 0)).expect("v0");
            s.clear_uav(2, v0.handle, 0, 16 | (16 << 32), 1, [pattern_u32, 0, 0, 0]);
            if check_stencil {
                let p1 = &twin.planes[1];
                let v1 = p1.view((p1.format, crate::metal::texture::kind::TWO, 0, 1, 0, 1, 0)).expect("v1");
                s.clear_uav(2, v1.handle, 0, 16 | (16 << 32), 1, [0x5a, 0, 0, 0]);
            }
            s.barrier();
            assert!(mt.record_twin_sync(true, &mut s));
            s.barrier();
            s.clear_uav(2, v0.handle, 0, 16 | (16 << 32), 1, [0, 0, 0, 0]);
            if check_stencil {
                let p1 = &twin.planes[1];
                let v1 = p1.view((p1.format, crate::metal::texture::kind::TWO, 0, 1, 0, 1, 0)).expect("v1");
                s.clear_uav(2, v1.handle, 0, 16 | (16 << 32), 1, [0, 0, 0, 0]);
            }
            s.barrier();
            assert!(mt.record_twin_sync(false, &mut s));
            s.barrier();
            s.download(p0.handle, 0, 0, [0, 0, 0], [16, 16, 1], out_d.handle, 0, bpr, bpr * 16);
            if check_stencil {
                let p1 = &twin.planes[1];
                s.download(p1.handle, 0, 0, [0, 0, 0], [16, 16, 1], out_s.handle, 0, 256, 256 * 16);
            }
            let serial = m.submit(&mut s).expect("submit");
            assert!(m.wait(serial, std::time::Duration::from_secs(5)) >= serial);
            assert_eq!(m.errors(), 0, "depth twin sync GPU error for dxgi={dxgi}");
            // SAFETY: GPU finished; read first texel of row 0 and row 15.
            unsafe {
                for row in [0usize, 15] {
                    let row_ptr = (out_d.cpu + row * bpr as usize) as *const u8;
                    if twin.is_u16 {
                        let got = u16::from_le_bytes([*row_ptr, *row_ptr.add(1)]);
                        assert_eq!(got, pattern_u32 as u16, "dxgi={dxgi} row {row}");
                    } else {
                        let got = u32::from_le_bytes([*row_ptr, *row_ptr.add(1), *row_ptr.add(2), *row_ptr.add(3)]);
                        assert_eq!(got, pattern_u32, "dxgi={dxgi} row {row}");
                    }
                    if check_stencil {
                        let sp = (out_s.cpu + row * 256) as *const u8;
                        assert_eq!(*sp, 0x5a, "stencil dxgi={dxgi} row {row}");
                    }
                }
            }
            m.release(out_d.handle);
            m.release(out_s.handle);
        };
        test_depth(55, false); // DXGI_FORMAT_D16_UNORM -> Depth16Unorm
        test_depth(20, true);  // DXGI_FORMAT_D32_FLOAT_S8X24_UINT -> Depth32Float_Stencil8

        // Buffer pattern clear via K_CLEAR_UAV (mode 0, 2-channel pattern).
        let buf = m.new_buffer(65536).expect("clear buf");
        let mut s = Stream::default();
        s.clear_uav(0, buf.handle, 0, 16 | (2 << 32), 0, [0x11223344, 0x55667788, 0, 0]);
        let serial = m.submit(&mut s).expect("submit buf clear");
        assert!(m.wait(serial, std::time::Duration::from_secs(5)) >= serial);
        assert_eq!(m.errors(), 0);
        // SAFETY: GPU finished; 16 dwords written.
        let words = unsafe { std::slice::from_raw_parts(buf.cpu as *const u32, 16) };
        for i in 0..16 {
            assert_eq!(words[i], if i % 2 == 0 { 0x11223344 } else { 0x55667788 }, "word {i}");
        }
        m.release(buf.handle);
    }

    /// An unordered clear with integers leaves their low bits in the channels of a normalized texture, as D3D12's does.
    #[test]
    fn an_unordered_clear_with_integers_leaves_their_low_bits() {
        let name = "an_unordered_clear_with_integers_leaves_their_low_bits";
        let Some(m) = crate::metal::metal() else {
            println!("SKIPPED {name}: no Metal bridge (WINMAC_METAL_DLL, WINEDLLPATH)");
            return;
        };
        let out = m.new_buffer(65536).expect("a readback buffer");
        // DXGI format, bytes a texel, the bits of its channels from the lowest on, and whether they have a sign.
        let formats: [(u32, usize, &[u32], bool); 7] = [
            (61, 1, &[8], false),
            (63, 1, &[8], true),
            (56, 2, &[16], false),
            (58, 2, &[16], true),
            (28, 4, &[8; 4], false),
            (31, 4, &[8; 4], true),
            (24, 4, &[10, 10, 10, 2], false),
        ];
        for (dxgi, bytes, bits, signed) in formats {
            let title = test_texture_for(16, 16, dxgi, 1, 4);
            let slot = Box::leak(Box::new([0u64; 16])).as_mut_ptr() as u64;
            crate::descriptor::create_uav(std::ptr::null(), title, std::ptr::null(), std::ptr::null(), slot);
            let values = |i: u32| [i.wrapping_mul(0x0101_0101), !i, i.wrapping_mul(0x9e37_79b9), i >> 3];
            // By the title's own call, a texel a time.
            let this = crate::list::for_test();
            for i in 0..256u32 {
                let (left, top) = ((i % 16) as i32, (i / 16) as i32);
                clear_unordered_uint(this, 0, slot, title, &values(i), 1, &RECT { left, top, right: left + 1, bottom: top + 1 });
            }
            let t = crate::metal::texture::texture(title).expect("a texture");
            let mut serial = 0;
            with_state(this, |r| {
                let s = &mut r.current.stream;
                s.barrier();
                s.download(t.handle, 0, 0, [0, 0, 0], [16, 16, 1], out.handle, 0, 256, 256 * 16);
                serial = m.submit(s).expect("submit");
            });
            assert!(m.wait(serial, std::time::Duration::from_secs(5)) >= serial, "the GPU did not finish");
            assert_eq!(m.errors(), 0, "a GPU error for dxgi={dxgi}");
            for i in 0..256u32 {
                let mut texel = [0u8; 4];
                // SAFETY: inside the buffer; the GPU is done.
                unsafe {
                    let at = (out.cpu + i as usize / 16 * 256 + i as usize % 16 * bytes) as *const u8;
                    std::ptr::copy_nonoverlapping(at, texel.as_mut_ptr(), bytes);
                }
                let (texel, mut shift) = (u32::from_le_bytes(texel), 0);
                for (k, &bits) in bits.iter().enumerate() {
                    let mask = u32::MAX >> (32 - bits);
                    let want = values(i)[k] & mask;
                    // The lowest number with a sign is -1, as is the one above it.
                    let want = if signed && want == 1 << (bits - 1) { want + 1 } else { want };
                    assert_eq!(texel >> shift & mask, want, "dxgi={dxgi}, texel {i}, channel {k}");
                    shift += bits;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        m.release(out.handle);
    }

    /// `WINMAC_DEPTH_TWIN_LAZY=1`: an unordered clear of whole slices of a depth texture that has no twin goes to the
    /// texture itself and makes none; a twin made afterwards gets from it, to the bit, what the clear named.
    #[test]
    fn an_unordered_clear_without_a_twin_leaves_the_same_texels() {
        let name = "an_unordered_clear_without_a_twin_leaves_the_same_texels";
        let Some(m) = crate::metal::metal() else {
            println!("SKIPPED {name}: no Metal bridge (WINMAC_METAL_DLL, WINEDLLPATH)");
            return;
        };
        let lazy = crate::mac_switches::depth_twin_lazy();
        // One the title made without the depth flag is no pass's: its clear goes to the twin.
        let plain = test_texture(16, 16, 55, 1);
        let t = crate::metal::texture::texture(plain).expect("a texture");
        assert!(!Recording::default().clear_without_twin(plain, &t, 0, (0, 0, 1), 0, false), "not a depth target");
        // What a depth texture holds after `clear` recorded one: the least and the most of its texels' bits.
        let texels = |dxgi: u32, clear: &dyn Fn(&mut Recording, This, &Arc<MetalTexture>)| {
            let title = test_texture_for(16, 16, dxgi, 1, 2 | 4);
            let t = crate::metal::texture::texture(title).expect("a depth texture");
            let mut r = Recording::default();
            clear(&mut r, title, &t);
            assert!(!t.has_twin(), "the clear made no twin");
            let s = &mut r.current.stream;
            s.barrier();
            let plane = t.depth_twin().expect("a twin").planes[0].clone();
            assert!(t.record_twin_sync(false, s));
            s.barrier();
            let out = m.new_buffer(65536).expect("a readback buffer");
            s.download(plane.handle, 0, 0, [0, 0, 0], [16, 16, 1], out.handle, 0, 256, 256 * 16);
            let serial = m.submit(s).expect("submit");
            assert!(m.wait(serial, std::time::Duration::from_secs(5)) >= serial, "the GPU did not finish");
            assert_eq!(m.errors(), 0, "a GPU error for dxgi={dxgi}");
            let (mut least, mut most) = (u32::MAX, 0);
            for (x, y) in (0..256usize).map(|i| (i % 16, i / 16)) {
                // SAFETY: inside the buffer; the GPU is done.
                let got = unsafe {
                    if dxgi == 55 {
                        u32::from(((out.cpu + y * 256 + x * 2) as *const u16).read_unaligned())
                    } else {
                        ((out.cpu + y * 256 + x * 4) as *const u32).read_unaligned()
                    }
                };
                (least, most) = (least.min(got), most.max(got));
            }
            m.release(out.handle);
            std::thread::sleep(std::time::Duration::from_millis(5));
            (least, most)
        };
        let half = 0.5f32.to_bits();
        let named = [0u32, 1, 2, 3, 5, 0x1234, 0x7fff, 0x8000, 0x8001, 0xfffd, 0xfffe, 0xffff];
        let cases: Vec<(u32, u32)> = named
            .into_iter()
            .chain((1..=32u32).map(|i| i.wrapping_mul(0x9e37_79b9) >> 16))
            .map(|k| (55, k))
            .chain([0, half, half + 1, 0x3e80_0001, 1.0f32.to_bits()].map(|bits| (40, bits)))
            .collect();
        let (mut other, mut cut) = (Vec::new(), Vec::new());
        for &(dxgi, bits) in &cases {
            let title = test_texture_for(16, 16, dxgi, 1, 2 | 4);
            let t = crate::metal::texture::texture(title).expect("a depth texture");
            let mut r = Recording::default();
            assert!(!r.clear_without_twin(title, &t, 0, (0, 0, 1), 2.0f32.to_bits(), true), "no depth clear writes 2.0");
            assert_eq!(r.clear_without_twin(title, &t, 0, (0, 0, 1), bits, false), lazy);
            if !lazy {
                continue;
            }
            let got = texels(dxgi, &|r, title, t| assert!(r.clear_without_twin(title, t, 0, (0, 0, 1), bits, false)));
            if got != (bits, bits) {
                other.push((dxgi, bits, got));
            }
            // What Metal makes of `k / 65535` itself (`crate::metal::texture::depth_of_u16`).
            if dxgi == 55 {
                let got = texels(dxgi, &|r, resource, t| {
                    let a = Attachment { texture: t.handle, level: 0, slice: 0, load: 0, store: 0 };
                    let (tex, view_format) = (t.clone(), t.format);
                    let c = PendingClear {
                        resource, a, tex, size: (16, 16), slice_count: 1, view_format, depth: true, flags: 1, color: [0.0; 4], dval: bits as f32 / 65535.0, sval: 0,
                    };
                    r.emit_clear(c, name);
                });
                if got != (bits, bits) {
                    cut.push((bits, got));
                }
            }
        }
        println!("{name}: lazy {lazy}, {} values; k / 65535 itself gives other texels for {}: {:?}", cases.len(), cut.len(), &cut[..cut.len().min(6)]);
        assert!(other.is_empty(), "dxgi, bits, (least, most) texel: {other:x?}");
    }

    /// The depth of a clear stands for `k` whether Metal cuts it down to 16 bits or rounds it, for every `k`.
    #[test]
    fn a_16_bit_clears_depth_stands_for_its_texel_cut_or_rounded() {
        let mut below = 0;
        for k in 0..=u16::MAX {
            let depth = f64::from(crate::metal::texture::depth_of_u16(k)) * 65535.0;
            assert_eq!((depth.floor(), depth.round()), (f64::from(k), f64::from(k)), "{k}");
            below += u32::from(f64::from(f32::from(k) / 65535.0) * 65535.0 < f64::from(k));
        }
        assert!(below > 0, "k / 65535 itself lies below k for {below}");
    }

    #[test]
    fn a_barrier_needs_the_alias_option_unless_all_it_names_is_known_to_have_one_address() {
        use one_address::why;
        // Sync, access and layout before and after, the flags, and whether it names a resource (which is not looked at).
        let texture = |sync: [u32; 2], access: [u32; 2], layout: [u32; 2], flags: u32, named: bool| {
            let mut b = [0u8; 64];
            for (at, v) in [(0, sync[0]), (4, sync[1]), (8, access[0]), (12, access[1]), (16, layout[0]), (20, layout[1]), (TEXTURE_FLAGS_OFFSET, flags)] {
                b[at..at + 4].copy_from_slice(&v.to_le_bytes());
            }
            b[24..32].copy_from_slice(&(if named { 0x1000usize } else { 0 }).to_le_bytes());
            b
        };
        let ask = |kind: u32, count: u32, records: &[u8]| {
            // SAFETY: at least one record of the kind on the stack; a larger count is refused before one is read.
            unsafe { needs_alias(&[BarrierGroup { kind, count, records: records.as_ptr() }]) }
        };
        let good = texture([0x80, 0x2000], [0x10, 0x80], [1, 1], 0, true);
        assert_eq!(ask(GROUP_TEXTURE, 1, &good), 0);
        assert_eq!(ask(GROUP_TEXTURE, 0, &good), 0);
        assert_eq!(ask(GROUP_TEXTURE, 1, &texture([0x80, 0x2000], [0x10, 0x80], [1, 1], 0, false)), why::GLOBAL);
        assert_eq!(ask(GROUP_TEXTURE, 1, &texture([0x80, 1], [0x10, 0x80], [1, 1], 0, true)), why::SYNC);
        assert_eq!(ask(GROUP_TEXTURE, 1, &texture([0x80, 0x80], [0x8000_0000, 0x80], [1, 1], 0, true)), why::ACCESS);
        assert_eq!(ask(GROUP_TEXTURE, 1, &texture([0x80, 0x80], [0x10, 0x80], [BARRIER_LAYOUT_UNDEFINED, 1], 0, true)), why::DISCARD);
        assert_eq!(ask(GROUP_TEXTURE, 1, &texture([0x80, 0x80], [0x10, 0x80], [1, 1], TEXTURE_BARRIER_FLAG_DISCARD, true)), why::DISCARD);
        assert_eq!(ask(GROUP_GLOBAL, 1, &good), why::GLOBAL);
        assert_eq!(ask(7, 1, &good), why::GLOBAL);
        assert_eq!(ask(GROUP_TEXTURE, RECORDS_READ + 1, &good), why::GLOBAL);
        // A buffer without a resource, and one wrap that nobody knows.
        assert_eq!(ask(GROUP_BUFFER, 1, &texture([0x80, 0x80], [0x10, 0x80], [0, 0], 0, false)), why::GLOBAL);
        assert_eq!(crate::metal::memory::second_address(0x10_0000, 64), why::UNKNOWN);
        assert_eq!(crate::metal::memory::second_address(0, 64), why::UNKNOWN);
        // SAFETY: two groups of one record each.
        let both = unsafe {
            needs_alias(&[
                BarrierGroup { kind: GROUP_TEXTURE, count: 1, records: good.as_ptr() },
                BarrierGroup { kind: GROUP_GLOBAL, count: 1, records: good.as_ptr() },
            ])
        };
        assert_eq!(both, why::GLOBAL);
    }

    #[test]
    fn clamp_hoist_diag_allowlist_rejects_common_indirect_global_and_sa0() {
        assert!(!clamp_hoist_diag_on());
        let dummy_res = 0x1000usize as This;
        let make_buf = |sb: u32, sa: u32, ab: u32, aa: u32| -> [u8; 40] {
            let mut b = [0u8; 40];
            b[0..4].copy_from_slice(&sb.to_le_bytes());
            b[4..8].copy_from_slice(&sa.to_le_bytes());
            b[8..12].copy_from_slice(&ab.to_le_bytes());
            b[12..16].copy_from_slice(&aa.to_le_bytes());
            b[16..24].copy_from_slice(&(dummy_res as usize).to_le_bytes());
            b
        };
        let make_global = |sb: u32, sa: u32, ab: u32, aa: u32| -> [u8; 16] {
            let mut b = [0u8; 16];
            b[0..4].copy_from_slice(&sb.to_le_bytes());
            b[4..8].copy_from_slice(&sa.to_le_bytes());
            b[8..12].copy_from_slice(&ab.to_le_bytes());
            b[12..16].copy_from_slice(&aa.to_le_bytes());
            b
        };
        let eval_buf = |sb: u32, sa: u32, ab: u32, aa: u32| -> u64 {
            let rec = make_buf(sb, sa, ab, aa);
            let grp = [BarrierGroup { kind: GROUP_BUFFER, count: 1, records: rec.as_ptr() }];
            // SAFETY: valid 1-record GROUP_BUFFER on stack.
            unsafe { analyze_barrier_groups_diag(&grp, false, false, false, true) }
                .expect("analyze")
                .diag_tag
        };
        // Safe non-indirect barrier: SyncAfter = DRAW(0x2) | VERTEX_SHADING(0x8),
        // AccessAfter = SHADER_RESOURCE(0x80) | VERTEX_BUFFER(0x1) -> b35_cand == 1.
        let ok_tag = eval_buf(0x80, 0x2 | 0x8, 0x10, 0x80 | 0x1);
        assert_eq!(ok_tag & 0x7, BAR_DIAG_ORIG_ENHANCED);
        assert_eq!((ok_tag >> 4) & 1, 1, "allowlisted non-indirect access must set b35_cand=1");
        assert_eq!((ok_tag >> 5) & 1, 0, "com_ind must be 0");
        assert_eq!((ok_tag >> 7) & 0x000F_FFFF, 0xA);

        // Reject AccessAfter == 0 (COMMON).
        let t_common = eval_buf(0x80, 0x8, 0x10, 0);
        assert_eq!((t_common >> 4) & 1, 0, "COMMON (0) must reject b35_cand");
        assert_eq!((t_common >> 5) & 1, 1, "COMMON (0) must set com_ind=1");

        // Reject AccessAfter & 0x200 (INDIRECT_ARGUMENT).
        let t_ind = eval_buf(0x80, 0x8, 0x10, 0x200);
        assert_eq!((t_ind >> 4) & 1, 0, "INDIRECT_ARGUMENT (0x200) must reject b35_cand");
        assert_eq!((t_ind >> 5) & 1, 1, "INDIRECT_ARGUMENT (0x200) must set com_ind=1");

        // Reject undocumented AccessAfter bit (e.g. 0x0002_0000).
        let t_unk = eval_buf(0x80, 0x8, 0x10, 0x0002_0000);
        assert_eq!((t_unk >> 4) & 1, 0, "unknown access bit must reject b35_cand");
        assert_eq!((t_unk >> 5) & 1, 1, "unknown access bit must set com_ind=1");

        // Reject SyncAfter == 0, ALL (0x1), EXECUTE_INDIRECT (0x800), SPLIT (0x8000_0000).
        let t_sa0 = eval_buf(0x80, 0, 0x10, 0x80);
        assert_eq!((t_sa0 >> 3) & 1, 1, "has_sa0 must be 1");
        assert_eq!((t_sa0 >> 4) & 1, 0, "sa==0 must reject b35_cand");
        for bad_sa in [0x1u32, 0x800, 0x8000_0000] {
            let t = eval_buf(0x80, bad_sa, 0x10, 0x80);
            assert_eq!((t >> 4) & 1, 0, "unsafe sa={bad_sa:#x} must reject b35_cand");
        }
        let t_split = eval_buf(0x80, 0x8000_0000, 0x10, 0x80);
        assert_eq!((t_split >> 27) & 1, 1, "high SyncAfter bit must set sa_hi=1");

        // Reject GROUP_GLOBAL even with clean SyncAfter / AccessAfter.
        let grec = make_global(0x80, 0x8, 0x10, 0x80);
        let ggrp = [BarrierGroup { kind: GROUP_GLOBAL, count: 1, records: grec.as_ptr() }];
        // SAFETY: valid 1-record GROUP_GLOBAL on stack.
        let t_glob = unsafe { analyze_barrier_groups_diag(&ggrp, false, false, false, true) }
            .expect("global")
            .diag_tag;
        assert_eq!((t_glob >> 4) & 1, 0, "GROUP_GLOBAL must reject b35_cand");
        assert_eq!((t_glob >> 6) & 1, 1, "GROUP_GLOBAL must set has_global=1");

        // With diag_on=false, diag_tag is strictly 0.
        let rec = make_buf(0x80, 0x8, 0x10, 0x80);
        let grp = [BarrierGroup { kind: GROUP_BUFFER, count: 1, records: rec.as_ptr() }];
        // SAFETY: valid 1-record GROUP_BUFFER on stack.
        let t_off = unsafe { analyze_barrier_groups_diag(&grp, false, false, false, false) }
            .expect("diag off")
            .diag_tag;
        assert_eq!(t_off, 0);
    }

    #[test]
    fn pool_heap_clear_conflict_stages_and_r13_batch_overlap() {
        let heap_a: Handle = 0xA000;
        let heap_b: Handle = 0xB000;

        // Test 1: Same PoolHeap + overlapping heap span with disjoint guest VAs -> HeapOnly!
        let (f0, w0) = clear_conflicts_target_staged(
            0,
            0x100,
            1,
            (0x1000_0000, 0x1001_8000),
            Some((heap_a, 0x0000, 0x1_0000)),
            0x200,
            2,
            (0x9000_0000, 0x9001_8000),
            Some((heap_a, 0x8000, 0x1_8000)),
        );
        assert_eq!(w0, TargetConflictWay::HeapOnly);
        assert!(!f0, "stage (a) mode=0 only counts HeapOnly");
        assert!(
            clear_conflicts_target_staged(
                1,
                0x100,
                1,
                (0x1000_0000, 0x1001_8000),
                Some((heap_a, 0x0000, 0x1_0000)),
                0x200,
                2,
                (0x9000_0000, 0x9001_8000),
                Some((heap_a, 0x8000, 0x1_8000)),
            )
            .0,
            "stage (b) mode=1 must flush overlapping PoolHeap span"
        );
        assert!(
            clear_conflicts_target_staged(
                2,
                0x100,
                1,
                (0x1000_0000, 0x1001_8000),
                Some((heap_a, 0x0000, 0x1_0000)),
                0x200,
                2,
                (0x9000_0000, 0x9001_8000),
                Some((heap_a, 0x8000, 0x1_8000)),
            )
            .0,
            "stage (c) mode=2 must flush overlapping PoolHeap span"
        );

        // Test 2: Close guest VAs (within est_bytes*6 overhang), disjoint PoolHeap spans -> VaOnly!
        let (f1, w1) = clear_conflicts_target_staged(
            1,
            0x100,
            1,
            (0x1000_0000, 0x1150_0000),
            Some((heap_a, 0x0_0000, 0x1_0000)),
            0x200,
            2,
            (0x1080_0000, 0x11D0_0000),
            Some((heap_a, 0x1_0000, 0x2_0000)),
        );
        assert_eq!(w1, TargetConflictWay::VaOnly);
        assert!(f1, "stage (b) mode=1 keeps existing VA flush");
        let (f2, _) = clear_conflicts_target_staged(
            2,
            0x100,
            1,
            (0x1000_0000, 0x1150_0000),
            Some((heap_a, 0x0_0000, 0x1_0000)),
            0x200,
            2,
            (0x1080_0000, 0x11D0_0000),
            Some((heap_a, 0x1_0000, 0x2_0000)),
        );
        assert!(
            !f2,
            "stage (c) mode=2 drops false-positive VA flush when both PoolHeap spans are disjoint"
        );
        assert!(
            clear_conflicts_target_staged(
                2,
                0x100,
                1,
                (0x1000_0000, 0x1150_0000),
                None,
                0x200,
                2,
                (0x1080_0000, 0x11D0_0000),
                Some((heap_a, 0x1_0000, 0x2_0000)),
            )
            .0,
            "stage (c) mode=2 must still flush VA overlap when either texture is outside PoolHeap"
        );

        // Test 3: Distinct PoolHeaps with identical offset and disjoint guest VAs -> None!
        let (f_diff_heap, w_diff_heap) = clear_conflicts_target_staged(
            2,
            0x100,
            1,
            (0x1000_0000, 0x1001_8000),
            Some((heap_a, 0x0000, 0x1_0000)),
            0x200,
            2,
            (0x2000_0000, 0x2001_8000),
            Some((heap_b, 0x0000, 0x1_0000)),
        );
        assert_eq!(w_diff_heap, TargetConflictWay::None);
        assert!(
            !f_diff_heap,
            "identical offset in two distinct PoolHeaps must never conflict"
        );

        // Test 4: R13 clear_fits_batch_staged detects overlapping PoolHeap spans across different handles!
        let seen_h = [11 as Handle];
        let seen_sp = [(heap_a, 0x0000, 0x1_0000)];
        let (fits_m0, ov_m0) = clear_fits_batch_staged(
            false,
            1,
            (1280, 720),
            1,
            1,
            false,
            &seen_h,
            &seen_sp,
            (1280, 720),
            1,
            12,
            Some((heap_a, 0x8000, 0x1_8000)),
            false,
        );
        assert!(fits_m0 && ov_m0, "stage (a) detects R13 pool overlap without altering batching");
        let (fits_m1, ov_m1) = clear_fits_batch_staged(
            true,
            1,
            (1280, 720),
            1,
            1,
            false,
            &seen_h,
            &seen_sp,
            (1280, 720),
            1,
            12,
            Some((heap_a, 0x8000, 0x1_8000)),
            false,
        );
        assert!(!fits_m1 && ov_m1, "stage (b)/(c) must split R13 batch on overlapping PoolHeap span");
        let (fits_disjoint, ov_disjoint) = clear_fits_batch_staged(
            true,
            1,
            (1280, 720),
            1,
            1,
            false,
            &seen_h,
            &seen_sp,
            (1280, 720),
            1,
            12,
            Some((heap_a, 0x1_0000, 0x2_0000)),
            false,
        );
        assert!(fits_disjoint && !ov_disjoint, "disjoint PoolHeap span fits in R13 batch");
    }

    #[test]
    fn pengvin_uav_discard_classifies_only_two_classes_and_excludes_fullres_rg11b10f() {
        let k2 = crate::metal::texture::kind::TWO;
        // Class 1: RGBA16_FLOAT, 4 mips, 2D PoolHeap UAV
        assert_eq!(
            classify_pengvin_uav_fields(true, k2, 1, 2, format::mtl::RGBA16_FLOAT, 4, 640, 360),
            (Some(PengvinUavClass::Rgba16fMip4), false)
        );
        // Non-pool or non-UAV or wrong mip count rejected
        assert_eq!(
            classify_pengvin_uav_fields(false, k2, 1, 2, format::mtl::RGBA16_FLOAT, 4, 640, 360),
            (None, false)
        );
        assert_eq!(
            classify_pengvin_uav_fields(true, k2, 1, 1, format::mtl::RGBA16_FLOAT, 4, 640, 360),
            (None, false)
        );
        assert_eq!(
            classify_pengvin_uav_fields(true, k2, 1, 2, format::mtl::RGBA16_FLOAT, 1, 640, 360),
            (None, false)
        );
        // Class 2: RG11B10_FLOAT, 1 mip, <= 960x540
        assert_eq!(
            classify_pengvin_uav_fields(true, k2, 1, 2, format::mtl::RG11B10_FLOAT, 1, 480, 270),
            (Some(PengvinUavClass::Rg11b10fQuarterMip1), false)
        );
        assert_eq!(
            classify_pengvin_uav_fields(true, k2, 1, 2, format::mtl::RG11B10_FLOAT, 1, 960, 540),
            (Some(PengvinUavClass::Rg11b10fQuarterMip1), false)
        );
        // Full-res 1280x720 / 1920x1080 RG11B10_FLOAT is strictly EXCLUDED (passive fullres flag only)
        assert_eq!(
            classify_pengvin_uav_fields(true, k2, 1, 2, format::mtl::RG11B10_FLOAT, 1, 1280, 720),
            (None, true)
        );
        assert_eq!(
            classify_pengvin_uav_fields(true, k2, 1, 2, format::mtl::RG11B10_FLOAT, 1, 1920, 1080),
            (None, true)
        );
    }

    #[test]
    fn drain_va_ranges_overlap_checks_all_four_pairwise_combinations() {
        // Cross-check 1: next count [8,12) lies inside prev records [0,12).
        assert!(drain_va_ranges_overlap((0, 12, Some(48)), (16, 12, Some(8))));
        // Cross-check 2: next records [16,28) contains prev count [20,24).
        assert!(drain_va_ranges_overlap((0, 12, Some(20)), (16, 12, Some(48))));
        // Adjacent edges [0,12)/[24,28) vs [12,24)/[28,32) remain strictly disjoint.
        assert!(!drain_va_ranges_overlap((0, 12, Some(24)), (12, 12, Some(28))));
        // Same-type overlaps (rec<->rec and cnt<->cnt) also detected.
        assert!(drain_va_ranges_overlap((0, 16, None), (12, 16, None)));
        assert!(drain_va_ranges_overlap((0, 12, Some(32)), (16, 12, Some(34))));
    }
}
