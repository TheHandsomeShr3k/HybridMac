//! mac: the native Metal backend, `WINMAC_GPU=metal`.
//!
//! WinMac calls Metal directly through a Wine unix library ([`bridge`]),
//! bypassing D3D12/D3DMetal (`crate::host::host()` is `None`). Translated
//! DXIL shaders carry serialized RTS0 root signatures converted by Apple's
//! Metal shader converter (`libmetalirconverter`), title memory is wrapped
//! zero-copy via `MTLResidencySet` / shared `MTLHeap`s, and command lists
//! stream directly into Metal command buffers and `CAMetalLayer`.

pub(crate) mod answers;
pub(crate) mod bridge;
pub(crate) mod ended;
pub(crate) mod format;
pub(crate) mod governor;
pub(crate) mod gate;
pub(crate) mod kept;
pub(crate) mod memory;
pub(crate) mod mipcard;
pub(crate) mod given;
// `WINMAC_M4_ERHOLUNG`: what only one submission brings to the card is brought again if that was lost.
pub(crate) mod once;
pub(crate) mod one_address;
pub(crate) mod pages;
pub(crate) mod again;
pub(crate) mod poolheap;
pub(crate) mod room;
pub(crate) mod queue;
// `WINMAC_M4_ERHOLUNG`: what is put right after a command buffer's error.
pub(crate) mod recovery;
// `WINMAC_METAL_RT`: Metal acceleration structures beside the console's.
pub(crate) mod rt;
pub(crate) mod stream;
pub(crate) mod targets;
// `WINMAC_METAL_TIGHT`: what goes when the graphics chip's memory is nearly full.
pub(crate) mod tight;
// `WINMAC_SUBMIT_TRACE`: when a submission passes each stage on its way to the GPU.
pub(crate) mod submit_trace;
pub(crate) mod texture;
// `WINMAC_WIRE_OVERLAY`: overhead wires drawn again at output resolution after the upscale.
#[cfg(windows)]
pub(crate) mod wire_overlay;
pub(crate) mod world;
// `WINMAC_PICTURE_ASPECT=20x13`: the title's 16:9 movies in a higher plane.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod movie_place;
#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[cfg(all(test, winmac_dxc_metal))]
use bridge::RegionArgs;
use bridge::{
    AntiLagArgs, Bridge, Call, InitArgs, LayerArgs, NewBufferArgs, PanelArgs, PipelineArgs, PresentArgs, ReleaseArgs, SubmitArgs,
    WaitArgs, ResidentArgs, WrapArgs,
};
pub(crate) use bridge::{DepthArgs, SamplerArgs, TextureArgs, VertexInput, ViewArgs, blend_word};
pub(crate) use stream::{Handle, Stream};

/// Whether `WINMAC_GPU=metal` asks for this backend (read once).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("WINMAC_GPU").is_ok_and(|v| v.eq_ignore_ascii_case("metal"));
        if on {
            tracing::info!("WINMAC_GPU=metal: native Metal backend enabled (D3D12 host disabled)");
        }
        on
    })
}

/// The Metal device behind the bridge.
pub(crate) struct Metal {
    bridge: Bridge,
    presenting: Mutex<Presenting>,
}

static METAL: OnceLock<Option<Metal>> = OnceLock::new();

/// The Metal backend if it has been made already (input's mouse look asks without making it).
pub(crate) fn made() -> Option<&'static Metal> {
    METAL.get()?.as_ref()
}

/// The Metal backend, made on first use; `None` when the bridge or the
/// device is missing (said once, with why).
pub(crate) fn metal() -> Option<&'static Metal> {
    METAL
        .get_or_init(|| match make() {
            Ok(metal) => Some(metal),
            Err(e) => {
                tracing::error!("WINMAC_GPU=metal: no Metal backend: {e}");
                None
            }
        })
        .as_ref()
}

/// What the title's own threads tell the bridge for [`crate::anti_lag`]; returns once the title may go on.
pub(crate) fn anti_lag(told: crate::anti_lag::Told) {
    use crate::anti_lag::Told;
    let Some(metal) = metal() else { return };
    let ns = |d: Duration| d.as_nanos() as u64;
    let mut a = match told {
        Told::Begins { picture, ago } => AntiLagArgs { what: 0, picture, ago: ns(ago), ..Default::default() },
        Told::Presents { picture, ago, tick, slack } => {
            AntiLagArgs { what: 1, picture, ago: ns(ago), tick: tick.unwrap_or(0), apart: tick.is_some().into(), slack: ns(slack) }
        }
        Told::Looks { picture, tick, apart } => AntiLagArgs { what: 2, picture, tick, apart: ns(apart), ..Default::default() },
    };
    // SAFETY: the entry's struct.
    unsafe { metal.bridge.call(Call::AntiLag, &mut a) };
}

/// Words the library writes: the last serial the GPU finished, and how many
/// command buffers ended in an error (with `WINMAC_M4_ERHOLUNG`, behind that
/// word, which: [`recovery`]).
static COMPLETED: AtomicU64 = AtomicU64::new(0);
pub(crate) static ERRORS: [AtomicU64; recovery::WORDS] = [const { AtomicU64::new(0) }; recovery::WORDS];
/// The GPU's time running command buffers, summed (ns; the library adds).
static GPU_NS: AtomicU64 = AtomicU64::new(0);

fn make() -> Result<Metal, String> {
    let bridge = Bridge::load()?;
    recovery::prepare(&ERRORS);
    let mut init = InitArgs {
        abi: bridge::ABI,
        ok: 0,
        completion: COMPLETED.as_ptr() as u64,
        errors: ERRORS.as_ptr() as u64,
        gpu_ns: GPU_NS.as_ptr() as u64,
        max_buffer: 0,
        working_set: 0,
        unified: 0,
        max_samplers: answers::ASK,
        name: [0; 64],
        err: [0; 128],
    };
    // SAFETY: the entry's struct.
    unsafe { bridge.call(Call::Init, &mut init) };
    if init.ok == 0 {
        return Err(bridge::text(&init.err));
    }
    answers::told(init.ok);
    // The cost of one call into the library, for the rule of one call per
    // submission, present or batch and never one per draw.
    let calls = 10_000u32;
    let start = Instant::now();
    for _ in 0..calls {
        bridge.nop();
    }
    let call_ns = start.elapsed().as_nanos() as u64 / u64::from(calls);
    tracing::info!(
        device = bridge::text(&init.name),
        max_buffer_gib = init.max_buffer as f64 / f64::from(1u32 << 30),
        working_set_gib = init.working_set as f64 / f64::from(1u32 << 30),
        unified = init.unified != 0,
        argument_buffer_samplers = init.max_samplers,
        call_ns,
        "Metal device ready through the bridge"
    );
    crate::pipeline::note_skips();
    crate::pipeline::no_depth_write::note();
    crate::ambient::announce();
    crate::ray_skip::announce();
    crate::alpha_light::announce();
    crate::exposure_rate::announce();
    crate::screen_effects::announce();
    crate::vignette::announce();
    crate::texback::announce();
    Ok(Metal { bridge, presenting: Mutex::new(Presenting::default()) })
}

/// A compute pipeline: its handle and thread-group size.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ComputePipeline {
    pub(crate) handle: Handle,
    pub(crate) threads: [u64; 3],
}

/// A render pipeline: its handle and, for a mesh pipeline, its programs'
/// thread-group size.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RenderPipeline {
    pub(crate) handle: Handle,
    pub(crate) threads: [u64; 3],
}

/// The programs before a render pipeline's fragment program.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Program<'a> {
    Vertex(&'a [u8]),
    Mesh(&'a [u8]),
    /// A vertex program feeding a geometry program (triangles in), through
    /// the shader converter's emulation; the pipeline's `threads` are its
    /// [`stream::GeometrySizes`].
    Geometry { vertex: &'a [u8], geometry: &'a [u8] },
}

/// What a render pipeline is made of besides its programs.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RenderTargets {
    /// `MTLPixelFormat` per target (0: none), depth and stencil formats.
    pub(crate) colors: [u64; 8],
    pub(crate) depth: u64,
    pub(crate) stencil: u64,
    pub(crate) samples: u64,
    pub(crate) alpha_to_coverage: bool,
    /// [`blend_word`] per target.
    pub(crate) blend: [u64; 8],
    /// A vertex pipeline's `MTLPrimitiveTopologyClass`.
    pub(crate) topology: u64,
}

/// Memory wrapped as a Metal buffer: its handle and GPU address.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Wrapped {
    pub(crate) handle: Handle,
    pub(crate) gpu: u64,
}

/// A shared, untracked Metal buffer allocated for backing physical pages.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SharedBuffer {
    pub(crate) handle: Handle,
    pub(crate) gpu: u64,
    pub(crate) cpu: usize,
}

/// A texture or sampler: its handle and the resource id heap entries hold.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Object {
    pub(crate) handle: Handle,
    pub(crate) resource_id: u64,
}

/// What the bridge leaves in `gpu` where it knows `Call::Wrap` with `ok` 6 to 9.
const MEM_CALL_DONE: u64 = 0x0052_454d_4150;

impl Metal {
    /// Wraps `len` bytes of our memory at `va` (both page-aligned) as a Metal
    /// buffer, with no copy; resident until released.
    pub(crate) fn wrap(&self, va: *const u8, len: usize) -> Option<Wrapped> {
        let mut a = WrapArgs { va: va as u64, len: len as u64, ..Default::default() };
        // SAFETY: the entry's struct; the memory is the caller's to share.
        unsafe { self.bridge.call(Call::Wrap, &mut a) };
        (a.ok != 0).then_some(Wrapped { handle: a.handle, gpu: a.gpu })
    }

    /// As [`Metal::wrap`], but the buffer is not resident: nothing the GPU
    /// does may reach it before [`Metal::make_resident`] and the submission
    /// after it. Its pages are not wired until then.
    pub(crate) fn wrap_deferred(&self, va: *const u8, len: usize) -> Option<Wrapped> {
        let mut a = WrapArgs { va: va as u64, len: len as u64, ok: 2, ..Default::default() };
        // SAFETY: the entry's struct; the memory is the caller's to share.
        unsafe { self.bridge.call(Call::Wrap, &mut a) };
        (a.ok != 0).then_some(Wrapped { handle: a.handle, gpu: a.gpu })
    }

    /// Probes whether `[va, va + len)` is a single contiguous writable-max Mach
    /// VM object (zero unmapped holes, constant non-zero `object_id`, not
    /// `IOGPU`-aliased) without creating a buffer (`Call::Wrap` with `ok == 3`).
    pub(crate) fn wrap_probe_single_vm(&self, va: *const u8, len: usize) -> bool {
        let mut a = WrapArgs { va: va as u64, len: len as u64, ok: 3, ..Default::default() };
        // SAFETY: the entry's struct (`ok == 3` runs read-only `mach_vm_region_recurse`).
        unsafe { self.bridge.call(Call::Wrap, &mut a) };
        a.ok != 0
    }

    /// Replaces `[va, va + len)` with a single named Mach VM object
    /// (`mach_make_memory_entry_64` + `mach_vm_map(VM_FLAGS_FIXED | VM_FLAGS_OVERWRITE)`)
    /// and verifies it with `probe_single_vm_object` (`Call::Wrap` with `ok == 5`),
    /// avoiding XNU's 128 MiB anonymous `vm_map_entry` split.
    pub(crate) fn wrap_ensure_single_vm(&self, va: *const u8, len: usize) -> bool {
        let mut a = WrapArgs { va: va as u64, len: len as u64, ok: 5, ..Default::default() };
        // SAFETY: `[va, va + len)` is a freshly allocated anonymous RW region owned by the caller.
        unsafe { self.bridge.call(Call::Wrap, &mut a) };
        a.ok != 0
    }

    /// `mach_vm_remap` (`copy = FALSE`, fixed, over what is there) by the
    /// bridge's native side: `[target, target + len)` shows the pages at
    /// `source` from then on (`Call::Wrap` with `ok == 6`). The kernel's
    /// answer, 0 is success; -1 from a bridge too old to know the call.
    ///
    /// # Safety
    /// Replaces whatever is mapped at `target`; both ranges are page aligned
    /// and the caller's.
    pub(crate) unsafe fn remap_shared(&self, target: u64, source: u64, len: u64) -> i32 {
        let mut a = WrapArgs { va: target, len, ok: 6, handle: source, ..Default::default() };
        // SAFETY: the entry's struct; the ranges are the caller's.
        unsafe { self.bridge.call(Call::Wrap, &mut a) };
        if a.gpu != MEM_CALL_DONE {
            return -1;
        }
        if a.ok == 1 { 0 } else { (a.handle as i32).max(1) }
    }

    /// Fresh zeroed private pages at `[target, target + len)` by the bridge's
    /// native side (`mmap` fixed; `Call::Wrap` with `ok == 7`).
    ///
    /// # Safety
    /// Replaces whatever is mapped at `target`, page aligned and the caller's.
    pub(crate) unsafe fn unmap_to_anon(&self, target: u64, len: u64) -> bool {
        let mut a = WrapArgs { va: target, len, ok: 7, ..Default::default() };
        // SAFETY: the entry's struct; the range is the caller's.
        unsafe { self.bridge.call(Call::Wrap, &mut a) };
        a.gpu == MEM_CALL_DONE && a.ok == 1
    }

    /// Does `what` (`file_pages.rs`) with the pages macOS keeps of an open
    /// file (`Call::Wrap` with `ok == 8`): the bytes that were there and
    /// those that are left, where they are counted, else those of all files
    /// in macOS's cache. `fd` goes to the bridge. `None` where a step failed.
    pub(crate) fn file_pages(&self, fd: i32, what: u64) -> Option<(u64, u64)> {
        let mut a = WrapArgs { va: fd as u64, ok: 8, handle: what, ..Default::default() };
        // SAFETY: the entry's struct; the descriptor is the caller's to give.
        unsafe { self.bridge.call(Call::Wrap, &mut a) };
        (a.gpu == MEM_CALL_DONE && a.ok == 1).then_some((a.handle, a.len))
    }

    /// As [`Metal::file_pages`], for every file the bridge was told to keep
    /// and those the read-only pipeline archives came from (`ok == 9`); how
    /// many there are, first.
    pub(crate) fn kept_files(&self, what: u64) -> Option<(u64, u64, u64)> {
        let mut a = WrapArgs { ok: 9, handle: what, ..Default::default() };
        // SAFETY: the entry's struct.
        unsafe { self.bridge.call(Call::Wrap, &mut a) };
        (a.gpu == MEM_CALL_DONE && a.ok == 1).then_some((a.va, a.handle, a.len))
    }

    /// Probes CPU-resident pages in `[va, va + len)` via read-only `mincore()`
    /// (`Call::Wrap` with `ok == 4`): returns `(resident_bytes, slice_16m_bits)`
    /// with zero page faults and zero writes.
    pub(crate) fn probe_mincore(&self, va: *const u8, len: usize) -> Option<(u64, u64)> {
        let mut a = WrapArgs { va: va as u64, len: len as u64, ok: 4, ..Default::default() };
        // SAFETY: read-only `mincore()` probe over live backing memory.
        unsafe { self.bridge.call(Call::Wrap, &mut a) };
        (a.ok != 0).then_some((a.handle, a.gpu))
    }

    /// Makes a buffer of [`Metal::wrap_deferred`] resident, and returns
    /// when it is (the set committed and asked to be resident): work the
    /// GPU already has may reach it at once. One that is resident stays so.
    pub(crate) fn make_resident(&self, handle: Handle) {
        let mut a = ResidentArgs { handle };
        // SAFETY: the entry's struct; the handle is a live buffer's.
        unsafe { self.bridge.call(Call::Resident, &mut a) };
    }

    /// Allocates a shared, untracked Metal buffer of `len` zeroed bytes,
    /// resident until released (directly or via its owning heap).
    pub(crate) fn new_buffer(&self, len: usize) -> Option<SharedBuffer> {
        let mut a = NewBufferArgs { len: len as u64, ..Default::default() };
        // SAFETY: the entry's struct.
        unsafe { self.bridge.call(Call::NewBuffer, &mut a) };
        (a.ok != 0 && a.cpu != 0).then_some(SharedBuffer {
            handle: a.handle,
            gpu: a.gpu,
            cpu: a.cpu as usize,
        })
    }

    /// Allocates a shared, untracked Metal buffer of `len` bytes whose payload
    /// is overwritten by the caller before any GPU or CPU read (`ok = 3`),
    /// skipping synchronous `memset(0)` on pooled heap reuse (`WINMAC_M4_FAST_BUF_POOL`).
    pub(crate) fn new_buffer_unzeroed(&self, len: usize) -> Option<SharedBuffer> {
        let mut a = NewBufferArgs { len: len as u64, ok: 3, ..Default::default() };
        // SAFETY: the entry's struct.
        unsafe { self.bridge.call(Call::NewBuffer, &mut a) };
        (a.ok != 0 && a.cpu != 0).then_some(SharedBuffer {
            handle: a.handle,
            gpu: a.gpu,
            cpu: a.cpu as usize,
        })
    }

    /// As [`Metal::new_buffer`], but the buffer is of its own (in no heap)
    /// and not resident: nothing the GPU does may reach it before
    /// [`Metal::make_resident`]. A page of it nothing writes does not exist
    /// until then (`WINMAC_METAL_ALIAS_LAZY`).
    pub(crate) fn new_buffer_deferred(&self, len: usize) -> Option<SharedBuffer> {
        let mut a = NewBufferArgs { len: len as u64, ok: 2, ..Default::default() };
        // SAFETY: the entry's struct.
        unsafe { self.bridge.call(Call::NewBuffer, &mut a) };
        (a.ok != 0 && a.cpu != 0).then_some(SharedBuffer {
            handle: a.handle,
            gpu: a.gpu,
            cpu: a.cpu as usize,
        })
    }

    /// `WINMAC_METAL_RT`: the device's sizes of the structures `descs` describe, written into
    /// them; false on a device with no ray tracing. One call for a title call's structures.
    pub(crate) fn structure_sizes(&self, descs: &mut [bridge::RtDesc]) -> bool {
        let mut a = bridge::StructureArgs { op: 0, count: descs.len() as u64, descs: descs.as_mut_ptr() as u64, ..Default::default() };
        // SAFETY: the entry's struct; the descriptions and the geometry words they name live
        // through the call.
        unsafe { self.bridge.call(Call::Structure, &mut a) };
        a.ok != 0
    }

    /// `WINMAC_METAL_RT`: a Metal acceleration structure of `size` bytes, resident until
    /// released; its resource ID is what an indirect instance names it by.
    #[cfg(test)]
    pub(crate) fn structure(&self, size: u64) -> Option<Object> {
        self.structure_in_heap(size, false, false).map(|made| made.0)
    }

    /// `WINMAC_METAL_RT`: a Metal acceleration structure of `size` bytes, resident until released (its resource ID is
    /// what an indirect instance names it by), and the heap it lies in (0: in none, or a bridge that does not say).
    /// `dynamic` is the lifetime hint in `StructureArgs::count` (false: static/compacted BLAS pool, true: dynamic
    /// `allow_refit` / TLAS pool under `WINMAC_M4_AS_HEAP_SPLIT=1`; ignored when split pooling is disabled).
    /// `standing`: only into a heap that stands and is not the one being emptied, else nothing
    /// ([`Metal::structure_heaps`]).
    pub(crate) fn structure_in_heap(&self, size: u64, dynamic: bool, standing: bool) -> Option<(Object, u64)> {
        let mut a = bridge::StructureArgs { op: 1, count: u64::from(dynamic) | u64::from(standing) << 1, size, ..Default::default() };
        // SAFETY: the entry's struct.
        unsafe { self.bridge.call(Call::Structure, &mut a) };
        (a.ok != 0).then_some((Object { handle: a.handle, resource_id: a.resource_id }, a.descs))
    }

    /// The heaps the structures lie in. From now on no new structure goes into the heap `spared` (0: none) while
    /// another one that stands has the room. Nothing from a bridge that does not know the call.
    pub(crate) fn structure_heaps(&self, spared: u64) -> Option<Vec<bridge::StructureHeap>> {
        let mut out = vec![bridge::StructureHeap::default(); 128];
        let mut a = bridge::StructureArgs { op: 2, count: out.len() as u64, descs: out.as_mut_ptr() as u64, size: spared, ..Default::default() };
        // SAFETY: the entry's struct; it writes at most `count` heaps.
        unsafe { self.bridge.call(Call::Structure, &mut a) };
        out.truncate(a.count as usize);
        (a.ok != 0).then_some(out)
    }

    /// Releases a handle the library handed out.
    pub(crate) fn release(&self, handle: Handle) {
        let mut a = ReleaseArgs { handle };
        // SAFETY: the entry's struct; the handle is no longer used.
        unsafe { self.bridge.call(Call::Release, &mut a) };
    }

    /// A compute pipeline from a DXIL container that carries its root
    /// signature.
    pub(crate) fn compute_pipeline(&self, dxil: &[u8]) -> Result<ComputePipeline, String> {
        self.compute_pipeline_tagged(dxil, 0, 0)
    }

    /// `flags`: [`bridge::KEEP_BOUNDS`], [`bridge::HOLDS_LOCKS`].
    pub(crate) fn compute_pipeline_tagged(&self, dxil: &[u8], dxil_hash: u64, flags: u64) -> Result<ComputePipeline, String> {
        let mut a = PipelineArgs {
            kind: flags,
            dxil: dxil.as_ptr() as u64,
            len: dxil.len() as u64,
            ok: dxil_hash,
            handle: 0,
            threads: [0; 3],
            convert_us: 0,
            build_us: 0,
            err: [0; 256],
        };
        // SAFETY: the entry's struct; `dxil` outlives the call.
        unsafe { self.bridge.call(Call::Pipeline, &mut a) };
        if a.ok == 0 {
            return Err(bridge::text(&a.err));
        }
        tracing::debug!(convert_us = a.convert_us, build_us = a.build_us, "metal: compute pipeline");
        Ok(ComputePipeline { handle: a.handle, threads: a.threads })
    }

    /// A render pipeline from a vertex (or, with `mesh`, a mesh) program and
    /// an optional fragment program, each a DXIL container that carries its
    /// own root signature.
    pub(crate) fn render_pipeline(
        &self,
        first: Program<'_>,
        fragment: Option<&[u8]>,
        targets: &RenderTargets,
        inputs: &[VertexInput],
    ) -> Result<RenderPipeline, String> {
        self.render_pipeline_tagged(first, fragment, targets, inputs, 0, 0)
    }

    /// `flags`: [`bridge::KEEP_BOUNDS`], [`bridge::HOLDS_LOCKS`], [`bridge::APART`].
    pub(crate) fn render_pipeline_tagged(
        &self,
        first: Program<'_>,
        fragment: Option<&[u8]>,
        targets: &RenderTargets,
        inputs: &[VertexInput],
        dxil_hash: u64,
        flags: u64,
    ) -> Result<RenderPipeline, String> {
        let mut input = [VertexInput::default(); 16];
        for (to, from) in input.iter_mut().zip(inputs) {
            *to = *from;
        }
        let (kind, first, geometry) = match first {
            Program::Vertex(v) => (1, v, None),
            Program::Mesh(m) => (2, m, None),
            Program::Geometry { vertex, geometry } => (3, vertex, Some(geometry)),
        };
        let mesh = kind == 2;
        let mut a = bridge::GraphicsArgs {
            kind: kind | flags,
            first: first.as_ptr() as u64,
            first_len: first.len() as u64,
            geometry: geometry.map_or(0, |g| g.as_ptr() as u64),
            geometry_len: geometry.map_or(0, |g| g.len() as u64),
            fragment: fragment.map_or(0, |f| f.as_ptr() as u64),
            fragment_len: fragment.map_or(0, |f| f.len() as u64),
            colors: targets.colors,
            depth: targets.depth,
            stencil: targets.stencil,
            samples: targets.samples,
            alpha_to_coverage: u64::from(targets.alpha_to_coverage),
            topology: targets.topology,
            blend: targets.blend,
            inputs: inputs.len().min(16) as u64,
            input,
            ok: dxil_hash,
            handle: 0,
            threads: [0; 3],
            convert_us: 0,
            build_us: 0,
            err: [0; 256],
        };
        // SAFETY: the entry's struct; the containers outlive the call.
        unsafe { self.bridge.call(Call::Graphics, &mut a) };
        if a.ok == 0 {
            return Err(bridge::text(&a.err));
        }
        tracing::debug!(convert_us = a.convert_us, build_us = a.build_us, mesh, "metal: render pipeline");
        Ok(RenderPipeline { handle: a.handle, threads: a.threads })
    }


    /// `WINMAC_WIRE_OVERLAY`: a vertex (or, with `mesh`, a mesh) program (a DXIL container carrying its
    /// root signature) with the bridge's wire coverage fragment program (kind flag [`bridge::WIRE_OVERLAY`]):
    /// one target ([`wire_overlay::format`]) with additive blending, in its alpha the nearest depth, no depth buffer.
    /// `samples` of each pixel. 0: the one whose samples `WINMAC_WIRE_GUARD` counts, into R8Unorm and without a test of its own.
    #[cfg(windows)]
    pub(crate) fn wire_overlay_pipeline(&self, first: &[u8], mesh: bool, topology: u64, samples: u32) -> Result<Handle, String> {
        let counts = samples == 0;
        let one = 1; // MTLBlendFactorOne
        let mut colors = [0; 8];
        colors[0] = if counts { format::mtl::R8_UNORM } else { wire_overlay::format() };
        let mut blend = [0; 8];
        blend[0] = blend_word(!counts, [one, one, 0], [one, one, 4], 15); // MTLBlendOperationAdd, MTLBlendOperationMax
        let mut a = bridge::GraphicsArgs {
            kind: (if mesh { 2 } else { 1 }) | bridge::WIRE_OVERLAY,
            first: first.as_ptr() as u64,
            first_len: first.len() as u64,
            geometry: 0,
            geometry_len: 0,
            fragment: 0,
            fragment_len: 0,
            colors,
            depth: 0,
            stencil: 0,
            samples: u64::from(samples.max(1)),
            alpha_to_coverage: 0,
            topology,
            blend,
            inputs: 0,
            input: [VertexInput::default(); 16],
            ok: 0,
            handle: 0,
            threads: [0; 3],
            convert_us: 0,
            build_us: 0,
            err: [0; 256],
        };
        // SAFETY: the entry's struct; the container outlives the call.
        unsafe { self.bridge.call(Call::Graphics, &mut a) };
        if a.ok != 1 {
            return Err(bridge::text(&a.err));
        }
        Ok(a.handle)
    }

    /// A depth-stencil state.
    pub(crate) fn depth_state(&self, mut desc: DepthArgs) -> Option<Handle> {
        // SAFETY: the entry's struct.
        unsafe { self.bridge.call(Call::Depth, &mut desc) };
        (desc.ok != 0).then_some(desc.handle)
    }

    /// Encodes `stream` into one command buffer and commits it; the serial
    /// [`Metal::completed`] reaches when the GPU has finished it, or the
    /// word where decoding stopped.
    pub(crate) fn submit(&self, stream: &mut Stream) -> Result<u64, u64> {
        let words = stream.sealed();
        let mut a = SubmitArgs { stream: words.as_ptr() as u64, words: words.len() as u64, ..Default::default() };
        // SAFETY: the entry's struct; the stream and its argument bytes
        // outlive the call (the library copies arguments as it encodes).
        let began = Instant::now();
        unsafe { self.bridge.call(Call::Submit, &mut a) };
        SUBMIT_ALL_NS.fetch_add(began.elapsed().as_nanos() as u64, Ordering::Relaxed);
        if a.ok == 0 { Err(a.bad) } else { Ok(a.serial) }
    }

    /// [`Metal::submit`] of a stream sealed already ([`Stream::sealed`]),
    /// which nothing recorded into since and which stood in line for `waited` ns.
    pub(crate) fn submit_words(&self, words: &[u64], waited: u64) -> Result<u64, u64> {
        let mut a = SubmitArgs { stream: words.as_ptr() as u64, words: words.len() as u64, waited, ..Default::default() };
        // SAFETY: the entry's struct; the words and the argument bytes they
        // point at outlive the call.
        let began = Instant::now();
        unsafe { self.bridge.call(Call::Submit, &mut a) };
        SUBMIT_ALL_NS.fetch_add(began.elapsed().as_nanos() as u64, Ordering::Relaxed);
        if a.ok == 0 { Err(a.bad) } else { Ok(a.serial) }
    }

    /// The last serial the GPU finished (one atomic load).
    pub(crate) fn completed(&self) -> u64 {
        COMPLETED.load(Ordering::Acquire)
    }

    /// Command buffers that ended in an error so far.
    pub(crate) fn errors(&self) -> u64 {
        ERRORS[0].load(Ordering::Relaxed)
    }

    /// Waits until the GPU has finished `serial` or `timeout` passed; the
    /// last serial finished.
    pub(crate) fn wait(&self, serial: u64, timeout: Duration) -> u64 {
        let mut a = WaitArgs { serial, timeout_ms: timeout.as_millis() as u64, done: 0 };
        // SAFETY: the entry's struct.
        unsafe { self.bridge.call(Call::Wait, &mut a) };
        a.done
    }

    /// A texture, resident until released.
    pub(crate) fn texture(&self, mut desc: TextureArgs) -> Option<Object> {
        // SAFETY: the entry's struct.
        unsafe { self.bridge.call(Call::Texture, &mut desc) };
        if desc.ok == 0 {
            return None;
        }
        // One in tile memory only has none: no program can read it.
        if desc.resource_id != 0 {
            crate::view_kinds::made(desc.resource_id, desc.kind, desc.format);
        }
        Some(Object { handle: desc.handle, resource_id: desc.resource_id })
    }

    /// A view of a texture (another format, type, levels, slices or
    /// channel order).
    /// A typed buffer view: `width` texels of Metal pixel format `format`
    /// (`bytes` each) over buffer `buffer` from byte `offset` (16-byte
    /// aligned).
    pub(crate) fn buffer_view(&self, buffer: Handle, offset: u64, width: u64, format: u64, bytes: u64) -> Option<Object> {
        let mut a = bridge::BufferViewArgs { buffer, offset, width, format, bytes_per_texel: bytes, ..Default::default() };
        // SAFETY: the entry's struct.
        unsafe { self.bridge.call(Call::BufferView, &mut a) };
        if a.ok == 0 {
            return None;
        }
        if a.ok & 2 != 0 {
            crate::descriptor::metal::aging::RELEASES_ALONE.store(true, Ordering::Relaxed);
        }
        // MTLTextureTypeTextureBuffer.
        crate::view_kinds::made(a.resource_id, 9, format);
        Some(Object { handle: a.handle, resource_id: a.resource_id })
    }

    pub(crate) fn texture_view(&self, mut desc: ViewArgs) -> Option<Object> {
        // SAFETY: the entry's struct.
        unsafe { self.bridge.call(Call::View, &mut desc) };
        if desc.ok == 0 {
            return None;
        }
        crate::view_kinds::made(desc.resource_id, desc.kind, desc.format);
        Some(Object { handle: desc.handle, resource_id: desc.resource_id })
    }

    /// A sampler that heaps can hold.
    pub(crate) fn sampler(&self, mut desc: SamplerArgs) -> Option<Object> {
        // SAFETY: the entry's struct.
        unsafe { self.bridge.call(Call::Sampler, &mut desc) };
        (desc.ok != 0).then_some(Object { handle: desc.handle, resource_id: desc.resource_id })
    }

    /// Copies a 2D region of level 0, slice 0 of a shared texture from
    /// (`upload`) or into `memory`, rows `row_bytes` apart, on the CPU.
    #[cfg(all(test, winmac_dxc_metal))]
    pub(crate) fn texture_region(&self, texture: Handle, upload: bool, size: (u32, u32), memory: *mut u8, row_bytes: usize) {
        let mut a = RegionArgs {
            texture,
            write: u64::from(upload),
            width: u64::from(size.0),
            height: u64::from(size.1),
            depth: 1,
            memory: memory as u64,
            row_bytes: row_bytes as u64,
            image_bytes: (row_bytes * size.1 as usize) as u64,
            ..Default::default()
        };
        // SAFETY: the entry's struct; `memory` holds the region's rows.
        unsafe { self.bridge.call(Call::Region, &mut a) };
    }
}

/// The window's layer and what presenting cost.
#[derive(Default)]
struct Presenting {
    /// The window, once it has a layer.
    window: Option<usize>,
    /// When the next try for a layer may come, after a failed one.
    retry: Option<Instant>,
    failures: u32,
    /// Since the last report: frames, CPU in our call, and the first frame's time.
    frames: u64,
    cpu_ns: u64,
    since: Option<Instant>,
    size: (u64, u64),
    /// What the last frame showed, by its draws.
    shows: crate::frame::Shows,
    /// The frame before's present, the longest frame and the frames longer
    /// than [`hitch_ms`] since the last report, and what the pipelines made
    /// and the wraps counted at the frame before (for a long frame's line).
    last: Option<Instant>,
    worst_ns: u64,
    hitches: u32,
    before: ([u64; 4], usize),
    /// At the frame before: the guard lock's waits (us), and the bridge's
    /// submit, the GPU's busy and the uploads' time (ns), all since the start.
    clocks: [u64; 4],
    /// The GPU's busy time since the start, summed from [`GPU_NS`] (which
    /// the frame line resets), and what that showed at the frame before.
    gpu_all: u64,
    gpu_seen: u64,
    /// Frames since the last report done with `WINMAC_METAL_CLEAN_VERIFY`'s fast checks.
    fast_verify_frames: u64,
    /// `WINMAC_METAL_RT_DIAG=1`: per-present GPU-ns and error-count watermarks for slow-CB BAD-log bypass.
    rt_diag_gpu_seen: u64,
    rt_diag_err_seen: u64,
    /// `0AM` read-only: previous `ATOMIC_LOCKS_GAVE_UP_AT` value, window delta sum, last-frame delta,
    /// and remaining presents to scan lock words when `WINMAC_METAL_LOCK_SCAN=1`.
    locks_gave_up_prev: u32,
    locks_gave_up_report: u32,
    locks_gave_up_hitch: u32,
    lock_scan_left: u8,
}

fn misc_diag_fast() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("WINMAC_MISC_DIAG_FAST").is_some_and(|v| v == "1"))
}

fn lock_scan_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("WINMAC_METAL_LOCK_SCAN").is_some_and(|v| v == "1"))
}

/// mac, diagnostics: `WINMAC_METAL_HITCH_MS=<n>` (off unless set) writes a
/// line for every frame longer than `n` ms, with the pipelines made and the
/// memory wrapped during it, so that what stands near it in the log (a
/// shader translated, a texture made again, a storage burst) can be read
/// against it. The frame line always has the window's longest frame
/// (`worst_ms`), and with the switch the count of such frames (`hitches`).
/// The time in the bridge's submit calls, never reset: for a long frame's
/// line (`WINMAC_METAL_HITCH_MS`) to take the difference of.
static SUBMIT_ALL_NS: AtomicU64 = AtomicU64::new(0);

/// When the last frame was presented, in nanoseconds since [`epoch`] (0: none yet).
static LAST_PRESENT_NS: AtomicU64 = AtomicU64::new(0);

/// How long ago that was.
pub(crate) fn since_present() -> Option<Duration> {
    let last = LAST_PRESENT_NS.load(Ordering::Relaxed);
    (last != 0).then(|| epoch().elapsed().saturating_sub(Duration::from_nanos(last)))
}

fn epoch() -> Instant {
    static EPOCH: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

/// mac, diagnostics: `WINMAC_METAL_HITCH_STACKS=<n>` (off unless set; with
/// `WINMAC_METAL_HITCH_MS`) has `dump` called while a frame is overdue, at
/// most `n` times in a run: every thread's stack at the moment the title
/// stands still, which a line written after the frame cannot give. Only
/// where frames came at 12 a second or more before it (not while loading).
/// A stall observer (given the loader's `dump_stacks`) does the same for a
/// title that stops for good.
pub(crate) fn watch_hitches(dump: fn()) {
    let most: u32 = std::env::var("WINMAC_METAL_HITCH_STACKS").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0);
    let limit = hitch_ms();
    if limit == 0 {
        return;
    }
    let _ = std::thread::Builder::new().name("winmac hitch watch".into()).spawn(move || {
        let (mut dumped, mut seen) = (0u32, 0u64);
        // A title that stops for good (with `WINMAC_METAL_HITCH_MS` alone):
        // the stacks once when no frame has come for `FROZEN_S` seconds and
        // once more `FROZEN_S` later, to tell threads that wait for each
        // other from ones that are slow; at most `FREEZES` such stops a run.
        const FROZEN_S: u64 = 5;
        const FREEZES: u32 = 2;
        let (mut freezes, mut frozen_at, mut frozen_dumps) = (0u32, 0u64, 0u64);
        let sleep_ms = if most == 0 && misc_diag_fast() { 250 } else { 10 };
        loop {
            std::thread::sleep(Duration::from_millis(sleep_ms));
            let last = LAST_PRESENT_NS.load(Ordering::Relaxed);
            let usual = FRAME_NS.load(Ordering::Relaxed);
            if last == 0 || usual == 0 || usual > 83_000_000 {
                continue;
            }
            let overdue = (epoch().elapsed().as_nanos() as u64).saturating_sub(last);
            if frozen_at != last {
                (frozen_at, frozen_dumps) = (last, 0);
            }
            if freezes < FREEZES && frozen_dumps < 2 && overdue >= (frozen_dumps + 1) * FROZEN_S * 1_000_000_000 {
                frozen_dumps += 1;
                if frozen_dumps == 2 {
                    freezes += 1;
                }
                eprintln!(
                    "WinMac: no frame for {} s, dump {frozen_dumps} of 2 (WINMAC_METAL_HITCH_MS); every thread's stack follows",
                    overdue / 1_000_000_000
                );
                dump();
                eprintln!("WinMac: frozen, dump {frozen_dumps}: stacks done");
            }
            if dumped < most && last != seen && overdue >= limit * 1_000_000 {
                seen = last;
                dumped += 1;
                eprintln!("WinMac: hitch {dumped} of {most}: no frame for {} ms (WINMAC_METAL_HITCH_STACKS); every thread's stack follows", overdue / 1_000_000);
                dump();
                eprintln!("WinMac: hitch {dumped}: stacks done");
            }
        }
    });
}

fn hitch_ms() -> u64 {
    static MS: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *MS.get_or_init(|| std::env::var("WINMAC_METAL_HITCH_MS").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0))
}

/// How often the frame line is written.
const REPORT: Duration = Duration::from_secs(5);
/// Frames between checks that the drawable still has the window's size.
pub(crate) const REFIT: u64 = 30;
/// `WINMAC_METAL_EVENT_REFIT=1` (off by default): replace the periodic 30-frame
/// synchronous `flush_submits()` + `present()` resize poll with event-driven
/// AppKit window-resize/backing-scale notifications inside the Metal bridge.
pub(crate) fn event_refit() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_METAL_EVENT_REFIT"))
}

/// Whether `present()` must drain the submit worker and run synchronously on the
/// calling thread (always while attaching the layer, and every [`REFIT`] frames
/// only when [`event_refit`] is off).
pub(crate) fn should_sync_present(has_layer: bool, frame: u64, event_refit: bool) -> bool {
    !has_layer || (!event_refit && frame.is_multiple_of(REFIT))
}
/// Tries for a layer before presenting stops for the run.
const TRIES: u32 = 20;

/// Every title frame's time (present to present), for the frame line.
static FRAME_NS: AtomicU64 = AtomicU64::new(0);
static HAS_LAYER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl Metal {
    /// mac: gives the bridge the layer's own panels that changed
    /// (`crate::overlay::mac`), drawn for a drawable of `size` (the last
    /// present's), and the options the settings menu asked for
    /// (`crate::live`). On the presenting thread, under its lock.
    fn panels(&self, size: (u64, u64)) {
        let options = crate::live::take();
        // Before the layout that they belong to; whoever asks for both asks for them first.
        if let Some(words) = crate::live::take_guide_keys() {
            let mut args = PanelArgs { op: 6, pixels: words.as_ptr() as u64, value: words.len() as u64, ..Default::default() };
            // SAFETY: the entry's struct; the bridge reads the words before the call returns, and one that does not know them does nothing.
            unsafe { self.bridge.call(Call::Panel, &mut args) };
        }
        for (slot, value) in options {
            let mut args = PanelArgs { op: 2, slot, value, ..Default::default() };
            // SAFETY: the entry's struct.
            unsafe { self.bridge.call(Call::Panel, &mut args) };
            crate::live::answered(slot, value, args.value, args.ok);
        }
        // The settings menu as its words: the bridge draws it. If it cannot, the classic panel comes along the usual way.
        let menu = |words: &[u8]| {
            let mut args = PanelArgs {
                op: 4,
                width: size.0,
                height: size.1,
                pixels: words.as_ptr() as u64,
                value: words.len() as u64,
                ..Default::default()
            };
            // SAFETY: the entry's struct; the bridge reads the words before the call returns.
            unsafe { self.bridge.call(Call::Panel, &mut args) };
            args.ok != 0
        };
        for change in crate::overlay::mac::changes(size.0 as u32, size.1 as u32, menu) {
            let mut args = match &change.picture {
                Some((width, height, pixels, inset)) => PanelArgs {
                    op: 0,
                    slot: change.place,
                    width: u64::from(*width),
                    height: u64::from(*height),
                    pitch: u64::from(*width) * 4,
                    pixels: pixels.as_ptr() as u64,
                    place: change.place,
                    inset: u64::from(*inset),
                    ..Default::default()
                },
                None => PanelArgs { op: 1, slot: change.place, ..Default::default() },
            };
            // SAFETY: the entry's struct; the pixels live until the call
            // returns, and the bridge copies them into its texture.
            unsafe { self.bridge.call(Call::Panel, &mut args) };
        }
    }

    /// The brightest a title with HDR may draw, in nits, on the screen its window is on (`crate::hdr`); `None`:
    /// it stays with SDR, and the bridge says why. A bridge from before HDR answers so too.
    pub(crate) fn hdr_peak(&self) -> Option<u64> {
        let mut a = PanelArgs { op: 3, ..Default::default() };
        // SAFETY: the entry's struct.
        unsafe { self.bridge.call(Call::Panel, &mut a) };
        (a.ok != 0).then_some(a.value)
    }

    /// The bridge's part of a photo (`crate::photo`), on the thread that asks: `what` 0 takes one and writes the name of its file
    /// to `name`, 1 waits at most `wait_ms` until the last one is written. `ok`, and else why not.
    pub(crate) fn photo(&self, what: u64, wait_ms: u64, name: &mut [u8]) -> (u64, u64) {
        let mut a = PanelArgs {
            op: 5,
            slot: what,
            pixels: name.as_mut_ptr() as u64,
            pitch: name.len() as u64,
            value: wait_ms,
            ..Default::default()
        };
        // SAFETY: the entry's struct; `name` lives until the call returns.
        unsafe { self.bridge.call(Call::Panel, &mut a) };
        (a.ok, a.value)
    }

    /// The mouse look's input since the last call (`bridge::PollMouseArgs`); `None` until the window's monitor
    /// is in.
    pub(crate) fn poll_mouse(&self) -> Option<bridge::PollMouseArgs> {
        let mut a = bridge::PollMouseArgs::default();
        // SAFETY: the entry's struct.
        unsafe { self.bridge.call(Call::PollMouse, &mut a) };
        (a.ok != 0).then_some(a)
    }

    /// Calls the native DualSense backend (`bridge::DualSenseArgs`, ABI 29 entry 24).
    pub(crate) fn dualsense(&self, a: &mut bridge::DualSenseArgs) -> bool {
        // SAFETY: fixed-size 88-byte `#[repr(C)]` struct matching `wm_dualsense_args`.
        unsafe { self.bridge.call(Call::DualSense, a) };
        a.ok != 0
    }

    /// Calls macOS system `libz` inflate via the bridge (`bridge::InflateArgs`, ABI 34 entry 26).
    /// Returns `Some(written)` only when libz finished with `Z_STREAM_END`, else `None`.
    pub(crate) fn inflate(&self, src: &[u8], out: &mut [u8]) -> Option<usize> {
        let mut a = bridge::InflateArgs {
            src: src.as_ptr() as u64,
            src_len: src.len() as u64,
            dst: out.as_mut_ptr() as u64,
            dst_len: out.len() as u64,
            out_len: 0,
            ok: 0,
        };
        // SAFETY: fixed-size 48-byte `#[repr(C)]` struct matching `struct inflate_args`;
        // `src` and `out` stay live and disjoint for this synchronous call.
        unsafe { self.bridge.call(Call::Inflate, &mut a) };
        (a.ok != 0 && a.out_len <= out.len() as u64).then_some(a.out_len as usize)
    }

    /// The device's memory now (`governor`): `target` is what the layer
    /// aims to stay under, 0 for none; with `detail` the pools are counted.
    pub(crate) fn memory(&self, target: u64, detail: bool) -> bridge::MemoryArgs {
        let mut args = bridge::MemoryArgs { target, detail: u64::from(detail), ..Default::default() };
        // SAFETY: the entry's struct.
        unsafe { self.bridge.call(Call::Memory, &mut args) };
        args
    }

    /// The size and alignment a private texture of `desc` takes in a heap
    /// (`poolheap`); `None` for one a heap cannot hold.
    pub(crate) fn heap_texture_size(&self, desc: &TextureArgs) -> Option<(u64, u64)> {
        let mut a = Self::placed_args(0, desc);
        // SAFETY: the entry's struct.
        unsafe { self.bridge.call(Call::Placed, &mut a) };
        (a.ok != 0 && a.align != 0).then_some((a.size, a.align))
    }

    /// A private placement heap of `size` bytes, resident until released
    /// (`poolheap`): its handle and the size it was made with.
    pub(crate) fn placement_heap(&self, size: u64) -> Option<(Handle, u64)> {
        let mut a = bridge::PlacedArgs { op: 1, size, ..Default::default() };
        // SAFETY: the entry's struct.
        unsafe { self.bridge.call(Call::Placed, &mut a) };
        (a.ok != 0).then_some((a.handle, a.size))
    }

    /// A texture of `desc` in placement heap `heap` at `offset` (on the
    /// alignment [`Metal::heap_texture_size`] gives, its size inside the
    /// heap): it shares memory with every texture of the heap its range
    /// meets.
    pub(crate) fn placed_texture(&self, heap: Handle, offset: u64, desc: &TextureArgs) -> Option<Object> {
        let mut a = bridge::PlacedArgs { heap, offset, ..Self::placed_args(2, desc) };
        // SAFETY: the entry's struct.
        unsafe { self.bridge.call(Call::Placed, &mut a) };
        if a.ok == 0 {
            return None;
        }
        crate::view_kinds::made(a.resource_id, desc.kind, desc.format);
        Some(Object { handle: a.handle, resource_id: a.resource_id })
    }

    fn placed_args(op: u64, d: &TextureArgs) -> bridge::PlacedArgs {
        bridge::PlacedArgs {
            op,
            kind: d.kind,
            format: d.format,
            width: d.width,
            height: d.height,
            depth: d.depth,
            layers: d.layers,
            levels: d.levels,
            samples: d.samples,
            usage: d.usage,
            ..Default::default()
        }
    }

    /// Whether the window's Metal layer has already been attached.
    pub(crate) fn has_layer(&self) -> bool {
        HAS_LAYER.load(Ordering::Acquire)
    }

    /// Shows title frame `frame`, whose shown plane is `size` (width,
    /// height) when known, in WinMac's window. `marks`: which of the two
    /// planes hold PQ codes (`crate::hdr`).
    pub(crate) fn present(&self, frame: u64, size: Option<(u32, u32)>, texture: Handle, overlay: Handle, marks: u64) {
        let mut p = self.presenting.lock().unwrap_or_else(|e| e.into_inner());
        if p.window.is_none() && !self.find_layer(&mut p, size) {
            return;
        }
        HAS_LAYER.store(true, Ordering::Release);
        // The settings menu's panel and what it changed, ahead of the present that shows them.
        if crate::overlay::mac::wanted() || crate::live::pending() {
            self.panels(p.size);
        }
        if rt::diag_on() {
            let gpu = GPU_NS.load(Ordering::Relaxed);
            let delta_gpu_ns = if gpu >= p.rt_diag_gpu_seen { gpu - p.rt_diag_gpu_seen } else { gpu };
            p.rt_diag_gpu_seen = gpu;
            let errs = self.errors();
            let new_err = errs > p.rt_diag_err_seen;
            p.rt_diag_err_seen = errs;
            rt::note_frame_gpu_telemetry(frame, delta_gpu_ns, new_err);
        }
        // `WINMAC_METAL_RT`: what it needs at each present.
        rt::tick();
        // `WINMAC_HEAP_PROFILE`: its lines, every ten seconds.
        crate::heapprof::tick();
        let shows = p.shows.frame(crate::queue::last_presented().1);
        let mut args = PresentArgs {
            frame,
            refit: crate::frame::refit_word(!event_refit() && frame % REFIT == 0, shows, marks),
            texture,
            overlay,
            pipes_left: crate::pipeline::making(),
            pipes_done: crate::pipeline::made_so_far(),
            ..Default::default()
        };
        // SAFETY: the entry's struct.
        unsafe { self.bridge.call(Call::Present, &mut args) };
        let now = Instant::now();
        LAST_PRESENT_NS.store(now.duration_since(epoch()).as_nanos().max(1) as u64, Ordering::Relaxed);
        let since = *p.since.get_or_insert(now);
        p.frames += 1;
        p.cpu_ns += args.cpu_ns;
        p.fast_verify_frames += u64::from(texture::advance_verify_mode(now).unwrap_or(false));
        // `0AM` read-only check in EVERY present (before `if limit != 0`).
        let locks_cur = pages::atomic_locks_gave_up_total();
        let locks_delta = locks_cur.wrapping_sub(p.locks_gave_up_prev);
        p.locks_gave_up_prev = locks_cur;
        p.locks_gave_up_hitch = locks_delta;
        p.locks_gave_up_report = p.locks_gave_up_report.wrapping_add(locks_delta);
        if locks_delta > 0 {
            tracing::warn!(
                frame,
                delta = locks_delta,
                total = locks_cur,
                "metal atomic locks: lanes gave up waiting (0AM read-only)"
            );
            if lock_scan_on() {
                p.lock_scan_left = 3;
            }
        }
        if p.lock_scan_left > 0 {
            p.lock_scan_left -= 1;
            let (held_total, held_sample) = pages::scan_held_atomic_locks(32);
            if held_total > 0 {
                tracing::warn!(
                    frame,
                    held_total,
                    sample = ?held_sample,
                    scans_left = p.lock_scan_left,
                    "metal atomic locks: held lock words (WINMAC_METAL_LOCK_SCAN=1, read-only)"
                );
            } else {
                tracing::info!(
                    frame,
                    held_total,
                    scans_left = p.lock_scan_left,
                    "metal atomic locks: held lock words (WINMAC_METAL_LOCK_SCAN=1, read-only)"
                );
            }
        }
        if let Some(last) = p.last.replace(now) {
            let took = (now - last).as_nanos() as u64;
            p.worst_ns = p.worst_ns.max(took);
            let limit = hitch_ms();
            if limit != 0 {
                let made = crate::pipeline::metal::made();
                let wraps = memory::counts().1;
                let gpu = GPU_NS.load(Ordering::Relaxed);
                p.gpu_all += if gpu >= p.gpu_seen { gpu - p.gpu_seen } else { gpu };
                p.gpu_seen = gpu;
                let clocks = [
                    crate::watch::guard_waited_us() * 1000,
                    SUBMIT_ALL_NS.load(Ordering::Relaxed),
                    p.gpu_all,
                    queue::upload_all_ns(),
                ];
                if took >= limit * 1_000_000 {
                    p.hitches += 1;
                    let new: [u64; 4] = std::array::from_fn(|i| made[i].saturating_sub(p.before.0[i]));
                    let ms = |i: usize| clocks[i].saturating_sub(p.clocks[i]) as f64 / 1e6;
                    // What stood in the frame: the guard lock's waits are all
                    // threads' together, so they can pass the frame's length.
                    tracing::info!(
                        frame,
                        ms = format_args!("{:.0}", took as f64 / 1e6),
                        guard_wait_ms = format_args!("{:.0}", ms(0)),
                        submit_ms = format_args!("{:.0}", ms(1)),
                        gpu_ms = format_args!("{:.0}", ms(2)),
                        upload_ms = format_args!("{:.0}", ms(3)),
                        new_pipelines = ?new,
                        new_wraps = wraps as i64 - p.before.1 as i64,
                        atomic_locks_gave_up = p.locks_gave_up_hitch,
                        "metal hitch: a frame longer than WINMAC_METAL_HITCH_MS"
                    );
                }
                p.before = (made, wraps);
                p.clocks = clocks;
            }
        }
        if args.ok != 0 {
            p.size = (args.width, args.height);
            // Its next byte: whether AMD Redstone could make this picture (`crate::live`). A bridge of before says 0.
            crate::live::presented((args.ok >> 8) as u32 & 0xFF);
        }
        // `WINMAC_METAL_RT`: its counters' lines, every ten seconds. Behind the present, so that writing them holds no picture back.
        rt::lines();
        let elapsed = now - since;
        if elapsed >= REPORT {
            let frames = p.frames.max(1) as f64;
            let seconds = elapsed.as_secs_f64();
            FRAME_NS.store((seconds * 1e9 / frames) as u64, Ordering::Relaxed);
            let gpu_raw = GPU_NS.swap(0, Ordering::Relaxed);
            if rt::diag_on() {
                let delta_gpu_ns = if gpu_raw >= p.rt_diag_gpu_seen { gpu_raw - p.rt_diag_gpu_seen } else { gpu_raw };
                let errs = self.errors();
                let new_err = errs > p.rt_diag_err_seen;
                p.rt_diag_err_seen = errs;
                rt::note_frame_gpu_telemetry(frame, delta_gpu_ns, new_err);
            }
            p.rt_diag_gpu_seen = 0;
            let gpu_ms = gpu_raw as f64 / 1e6 / frames;
            p.gpu_seen = 0;
            let upload_ms = queue::take_upload_ns() as f64 / 1e6 / frames;
            let (bytes, wraps, refused, crossings, misses) = memory::counts();
            let (pinned, buried, grave) = memory::held();
            let (physical, physical_bytes) = crate::alias::metal_physical_live();
            let (shadows, shadow_bytes, shadow_data) = crate::descriptor::metal::shadow_typed_live();
            let (unmap_waits, unmap_wait_ms) = memory::take_unmap_waits();
            crate::descriptor::reports::log(frames);
            crate::texback::log(frames);
            crate::descriptor::metal::shadow_log(frames);
            crate::descriptor::metal::null_views_log(frames);
            crate::descriptor::metal::make_kinds_log(frames);
            crate::view_kinds::log();
            crate::title_samplers::log();
            crate::descriptor::metal::buffer_cache_log(frames);
            again::log(frames);
            crate::list::metal::bind::check_log();
            crate::list::metal::lean::log(frames);
            memory::dual_va_diag_log();
            tracing::info!(
                frame,
                fps = format_args!("{:.2}", frames / seconds),
                frame_ms = format_args!("{:.1}", seconds * 1e3 / frames),
                gpu_ms = format_args!("{gpu_ms:.1}"),
                upload_ms = format_args!("{upload_ms:.1}"),
                present_ms = format_args!("{:.2}", p.cpu_ns as f64 / 1e6 / frames),
                drawable = format_args!("{}x{}", p.size.0, p.size.1),
                wrapped_mib = bytes >> 20,
                wraps,
                refused,
                crossings,
                misses,
                physical,
                physical_mib = physical_bytes >> 20,
                pinned,
                buried,
                grave,
                shadows,
                shadow_mib = shadow_bytes >> 20,
                shadow_data_mib = shadow_data >> 20,
                unmap_waits,
                unmap_wait_ms = format_args!("{unmap_wait_ms:.0}"),
                pipelines = ?crate::pipeline::metal::made(),
                gpu_errors = self.errors(),
                completed = self.completed(),
                worst_ms = format_args!("{:.0}", p.worst_ns as f64 / 1e6),
                hitches = p.hitches,
                held_poll = queue::take_poll_runs(),
                skipped = crate::pipeline::take_pending_skips(),
                atomic_locks_gave_up = p.locks_gave_up_report,
                atomic_locks_gave_up_total = locks_cur,
                depth_bounds_non01 = crate::list::depth_bounds_non01(),
                "metal frame summary"
            );
            queue::log_diag(frames, seconds);
            pages::log_name_holding_diag();
            if let Some(line) = crate::exception_sites::line(frames) {
                tracing::info!("{line}");
                // With it, the guard lock's waits and the protection calls a frame, as the D3D12 host's frame line has them.
                tracing::info!("guards{}", crate::watch::frame_line(frames));
            }
            // Slots written from a kept entry a frame (`WINMAC_METAL_VIEW_CACHE`; nothing without it).
            let (cache_hits, cache_misses) = crate::descriptor::metal::take_view_cache_counts();
            if cache_hits + cache_misses != 0 {
                tracing::info!(
                    hits = format_args!("{:.0}", cache_hits as f64 / frames),
                    made = format_args!("{:.0}", cache_misses as f64 / frames),
                    "metal view cache: slots a frame written from a kept entry, and slots that made theirs"
                );
            }
            // Frames with the fast checks, zero pages found by comparison and upload plans skipped
            // a report (`WINMAC_METAL_CLEAN_VERIFY`; nothing without it).
            if texture::clean_verify_set() {
                let (zero_page_hits, clean_plan_skips) = texture::take_verify_hits();
                tracing::info!(
                    verify_frames = p.frames,
                    fast_verify_frames = p.fast_verify_frames,
                    zero_page_hits,
                    clean_plan_skips,
                    "metal clean verify: frames with the fast checks, zero pages compared, upload plans skipped"
                );
            }
            p.fast_verify_frames = 0;
            // Sweeps of the placed view cache's shards a frame, and their CPU time a frame
            // (`WINMAC_METAL_PLACED_CACHE`; the time with `WINMAC_METAL_STATS`; nothing without sweeps).
            let (placed_sweeps, placed_sweep_ns) = crate::descriptor::metal::take_placed_sweeps();
            if placed_sweeps != 0 {
                tracing::info!(
                    sweeps = format_args!("{:.2}", placed_sweeps as f64 / frames),
                    sweep_ms = format_args!("{:.3}", placed_sweep_ns as f64 / 1e6 / frames),
                    "metal placed view cache: shard sweeps a frame and their CPU time a frame"
                );
            }
            // Entries the GPU wrote after uploads, and copies bound again whose memory may
            // have changed (`WINMAC_METAL_LATE_ENTRIES`; nothing without it).
            if crate::descriptor::metal::late_entries() {
                tracing::info!(
                    late_entries = format_args!("{:.1}", crate::descriptor::metal::take_late_writes() as f64 / frames),
                    stale_binds = format_args!("{:.1}", texture::take_stale_binds() as f64 / frames),
                    "metal late entries: slot entries a frame written by the GPU after an upload, and copies a frame bound again while changed"
                );
            }
            // mac: streamed chunks final from placement to release (`WINMAC_FINAL_RANGES`), and what the
            // title's stream pool holds (`WINMAC_STREAM_CENSUS`); nothing without them.
            crate::streamed::census_line(p.frames.max(1) as u64);
            crate::pager::line(frames);
            if let Some(line) = texture::finals_line(frames) {
                tracing::info!("{line}");
            }
            // mac: 4 KiB pages opened beside trackers' bytes (`WINMAC_WATCH_SUBPAGES`; nothing without it).
            if let Some(line) = crate::watch::subpages_line(frames) {
                tracing::info!("{line}");
            }
            // mac: texture pages the title writes again and again (`WINMAC_HOT_TEX`; nothing without it).
            if let Some(line) = crate::watch::hot_tex_line(frames) {
                tracing::info!("{line}");
            }
            // mac: guarded pages and write faults by what holds the page (`WINMAC_NMT_PAGES`; nothing without it).
            crate::nmt_pages::log(frames);
            // mac: the same by the kind of memory the title asked for (`WINMAC_MEMORY_KINDS`; nothing without it).
            crate::memory_kinds::log(frames);
            // mac: pages left open for the title's every-frame writes (`WINMAC_HOT_OPEN`; nothing without it).
            crate::hot_pages::log(frames);
            // mac: how the viewed textures are looked through (`WINMAC_VIEWED_ROLL`; nothing without it).
            if let Some(line) = texture::roll_line(now) {
                tracing::info!("{line}");
            }
            // mac: what kept indirect calls from wrong counts (`WINMAC_ECL_BARRIER`, `WINMAC_IND_ZEROS`; nothing without them).
            for line in queue::counts_lines(now) {
                tracing::info!("{line}");
            }
            memory::zero_scan(frame);
            {
                let [calls, read, textures, buffers] = crate::list::metal::barrier_group_counts();
                if read != 0 {
                    tracing::info!(
                        frame,
                        calls,
                        read,
                        textures,
                        buffers,
                        "metal barrier groups (WINMAC_METAL_BARRIER_GROUPS): calls, those read as about the textures they name, and their texture and buffer records"
                    );
                }
            }
            one_address::log();
            given::log();
            if memory::lazy_residency() {
                let [steps, used, used_bytes, bytes] = memory::lazy_counts();
                tracing::info!(
                    frame,
                    steps,
                    used,
                    mib = bytes >> 20,
                    resident_mib = used_bytes >> 20,
                    "metal lazy residency (WINMAC_METAL_LAZY_RESIDENCY): steps of large title commits, and those made resident because something used them"
                );
            }
            if hitch_ms() != 0 {
                // Each wrap that is a buffer of its own is an allocation the
                // residency set must take in before the next submission runs.
                let made = memory::take_wrap_counts();
                let part = |i: usize| format!("{}/{:.1}", made[i].0, made[i].1 as f64 / 1048576.0);
                tracing::info!(
                    frame,
                    commits = part(0),
                    mapped_views = part(1),
                    lists = part(2),
                    others = part(3),
                    slices = part(4),
                    "metal wraps made since the last line (calls/MiB): buffers of their own by who asked, and slices of a section"
                );
                let now = memory::wrapped_by_kind();
                let part = |i: usize| format!("{}/{:.0}", now[i].0, now[i].1 as f64 / 1048576.0);
                tracing::info!(
                    frame,
                    own_buffers = part(0),
                    slices = part(1),
                    spans_own = part(2),
                    spans_shared = part(3),
                    "metal memory wrapped now (count/MiB): buffers of their own over title memory, slices of a section, spans"
                );
                let spans = memory::take_span_counts();
                let part = |i: usize| format!("{}/{:.1}", spans[i].0, spans[i].1 as f64 / 1048576.0);
                tracing::info!(
                    frame,
                    never = part(0),
                    within_8_frames = part(1),
                    within_120 = part(2),
                    longer_ago = part(3),
                    "metal spans made as buffers since the last line (calls/MiB), by when the same physical pages were last spanned"
                );
            }
            (p.frames, p.cpu_ns, p.since) = (0, 0, Some(now));
            (p.worst_ns, p.hitches) = (0, 0);
            p.locks_gave_up_report = 0;
        }
    }

    /// Puts a Metal layer on the title's window, or on a window of ours
    /// (the plane's size, else 1280x720). False while there is none yet.
    fn find_layer(&self, p: &mut Presenting, size: Option<(u32, u32)>) -> bool {
        let now = Instant::now();
        if p.failures >= TRIES || p.retry.is_some_and(|at| now < at) {
            return false;
        }
        let (width, height) = size.unwrap_or((1280, 720));
        let hwnd = match crate::host::title_window() {
            Some(hwnd) => hwnd,
            None => match crate::host::window(width, height) {
                Ok(hwnd) => hwnd,
                Err(e) => {
                    p.failures = TRIES;
                    tracing::error!(error = %e, "metal: no window to present to");
                    return false;
                }
            },
        };
        let mut args = LayerArgs { hwnd: hwnd.0 as usize as u64, ok: 0, width: 0, height: 0, err: [0; 128] };
        // SAFETY: the entry's struct.
        unsafe { self.bridge.call(Call::Layer, &mut args) };
        if args.ok == 0 {
            p.failures += 1;
            p.retry = Some(now + Duration::from_millis(250));
            tracing::warn!(tries = p.failures, "metal: no layer on the window yet: {}", bridge::text(&args.err));
            return false;
        }
        tracing::info!(width = args.width, height = args.height, "metal: presenting through the window's Metal layer");
        p.window = Some(hwnd.0 as usize);
        true
    }
}
