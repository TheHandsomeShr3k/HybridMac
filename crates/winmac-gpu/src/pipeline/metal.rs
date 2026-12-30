//! mac: a title pipeline as a Metal pipeline (`WINMAC_GPU=metal`).
//!
//! The same stages and root signature as the D3D12 path (`super::layout`);
//! each stage's part of the root signature goes into that stage's DXIL
//! container, and Apple's shader converter turns the containers into Metal
//! programs (`crate::metal`). The render state becomes Metal's: target
//! formats and blending in the pipeline, depth and stencil in a state of
//! their own, and the rasterizer state the recorder sets with each draw.
//!
//! Rectangle lists take the geometry shader the D3D12 path gives them
//! (`winmac_shader::emit::rectangle_gs`), run through the converter's
//! geometry emulation: the vertex shader as an object program, the geometry
//! shader as a mesh program. Quads are drawn as triangle lists, as on the
//! D3D12 path.
//!
//! Input layouts are Metal's vertex fetch (`metal-bridge.sh`): each element
//! by its semantic, the title's slot at buffer 6 + slot, strides with each
//! draw's buffers. Not yet: input layouts in rectangle lists; such
//! pipelines are refused and counted ([`refused`]).

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use winmac_shader::emit::root::{Visibility, with_root_signature};
use windows::Win32::Graphics::Direct3D12::*;

use super::Shader;
use super::host::{GraphicsState, QUADS, RECTANGLES, host_blend};
use super::layout::{Layout, layout};
pub(crate) use super::order::called;
use super::order::{by_change, changed, named_in};
use super::targets::{Formats, Made, listed, packed, version};
use crate::metal::bridge::{APART, HOLDS_LOCKS, KEEP_BOUNDS};
use crate::metal::format::{self, mtl};
use crate::metal::stream::GeometrySizes;
use crate::metal::{DepthArgs, Handle, Program, RenderTargets, VertexInput, blend_word};
use crate::touched::{self, Touched};

/// What a draw sets besides the pipeline: `MTLCullMode`, `MTLWinding`,
/// `MTLTriangleFillMode`, depth bias, slope and clamp, `MTLDepthClipMode`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Raster {
    pub(crate) cull: u64,
    pub(crate) winding: u64,
    pub(crate) fill: u64,
    pub(crate) bias: [f32; 3],
    pub(crate) clip: u64,
    /// Opaque scene geometry the title draws with conservative rasterization (three or more colour targets
    /// and depth, no blending, stencil off or only keep, zero or replace): overhead wires and rails, which
    /// `WINMAC_WIRE_OVERLAY` draws again after the upscale ([`scene_wire`]).
    pub(crate) scene_wire: bool,
    /// The title asks for every pixel its triangles touch: what of it is drawn again for that (`crate::touched`).
    pub(crate) touched: Touched,
    /// Its first colour target blends with what it held: a title draws its displays that way (`crate::metal::world`).
    pub(crate) blends: bool,
}

/// What the making of a pipeline took: its programs (translated, or read from the cache), a mesh and a pixel program
/// linked with each other, and Metal's own part (compiled, or found in the archives).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Steps {
    pub(super) programs: Duration,
    pub(super) link: Duration,
    pub(super) metal: Duration,
}

thread_local! {
    /// Of the pipeline this worker makes.
    static STEPS: Cell<Steps> = const { Cell::new(Steps { programs: Duration::ZERO, link: Duration::ZERO, metal: Duration::ZERO }) };
}

/// The steps of the pipeline this thread just made; the next one starts from zero.
pub(super) fn take_steps() -> Steps {
    STEPS.take()
}

fn step(set: impl FnOnce(&mut Steps)) {
    let mut steps = STEPS.get();
    set(&mut steps);
    STEPS.set(steps);
}

/// A title pipeline on Metal.
pub(crate) struct MetalPipeline {
    pub(crate) compute: bool,
    pub(crate) mesh: bool,
    /// The compute or render pipeline.
    pub(crate) handle: Handle,
    /// A compute program's or a mesh program's thread-group size.
    pub(crate) threads: [u64; 3],
    /// The depth-stencil state (0: none, for compute).
    pub(crate) depth: Handle,
    /// The colour targets `handle` draws right into (`super::targets`).
    pub(crate) targets: Made,
    pub(crate) raster: Raster,
    /// Where each stage's bindings are (the stages in `stages`' order).
    pub(crate) layout: Layout,
    pub(crate) stages: Vec<(Arc<Shader>, Visibility)>,
    /// A pipeline with a geometry program: its draw sizes. Its vertex
    /// program's arguments go to the object stage.
    pub(crate) geometry: Option<GeometrySizes>,
    /// The title's vertex buffer slots its input layout reads (bit per slot).
    pub(crate) vertex_slots: u32,
    /// Per-vertex input elements `(slot, byte_offset, dxgi_format)` when this
    /// is a rectangle-list pipeline with an input layout (expanded to triangles
    /// by `crate::primitive::expand_rects` on `DrawInstanced`).
    pub(crate) rect_inputs: Vec<(u32, u32, u32)>,
    /// True when a no-VB `RECTANGLE_LIST` pipeline (`WINMAC_RECT_DIRECT_VS=1`, R14)
    /// was compiled as a direct 1-stage 6-vertex-per-rect `MTLPrimitiveTypeTriangle`
    /// vertex pipeline without geometry-shader (`Object+Mesh`) emulation.
    pub(crate) rect_direct_vs: bool,
    /// True for the compute pipelines `WINMAC_M4_EARLY_COMPUTE_OPT` applies to
    /// (`crate::title_programs::Lists::early`): no synthetic barrier between
    /// their dispatches, and sorted by pipeline within an epoch.
    pub(crate) no_auto_barrier: bool,
    /// A full barrier is recorded after each of its dispatches ([`ordered_after`]).
    pub(crate) ordered_cs: bool,
    /// The tier (`0`: none) `WINMAC_M4_MID_COMPUTE_OPT` and `WINMAC_M4_IND_COMPUTE_OPT`
    /// know it in (`crate::title_programs::Lists::tiers`).
    pub(crate) mid_no_auto_tier: u8,
    /// mac (`WINMAC_HAIR_ATOMIC64`, `WINMAC_HAIR_ORDER`): one of its programs keeps its locks for 64-bit image atomics while
    /// others have none: it draws in passes of its own (`crate::hair_atomic`, `crate::hair_order`).
    pub(crate) locks_alone: bool,
    /// One of its programs finds title memory through the page table ([`finds_memory`]).
    pub(crate) finds_memory: bool,
    /// Precomputed `crate::shader_replace::walks(&cs_hash)` so `list::metal::arguments_into`
    /// never locks a global `Mutex<HashMap<String, bool>>` on every compute dispatch.
    pub(crate) walks_rt: bool,
    /// Per-stage GPU address of its static samplers' table (in `stages` order,
    /// matching `layout.root.for_stage(v).samplers`), which the converter reads
    /// after that stage's root arguments (0: none).
    pub(crate) static_samplers: Vec<u64>,
    /// `WINMAC_WIRE_OVERLAY`: a wire pipeline's first program, for its overlay variant
    /// ([`MetalPipeline::wire_overlay`]); taken when that is made.
    #[cfg_attr(not(windows), allow(dead_code))]
    overlay_src: std::sync::Mutex<Option<Box<OverlaySrc>>>,
    overlay: std::sync::OnceLock<Option<[Handle; 3]>>,
    /// `WINMAC_BIND_PLAN`: each stage's plan ([`MetalPipeline::plan`]).
    plans: std::sync::OnceLock<Box<[Option<super::plan::StagePlan>]>>,
}

/// A wire pipeline's first program (a container with its root signature), made again with the bridge's
/// coverage fragment program (`crate::metal::wire_overlay`).
#[cfg_attr(not(windows), allow(dead_code))]
struct OverlaySrc {
    first: Vec<u8>,
    mesh: bool,
    topology: u64,
}

/// Stencil operations a second draw of the same geometry repeats harmlessly: keep, zero, replace.
fn replay_safe_stencil(f: &D3D12_DEPTH_STENCILOP_DESC) -> bool {
    [f.StencilFailOp, f.StencilDepthFailOp, f.StencilPassOp].iter().all(|op| matches!(op.0, 1..=3))
}

/// Whether a pipeline draws opaque scene geometry with conservative rasterization: at least three colour
/// targets and a depth target, no blending, and stencil off or only replay-safe ([`replay_safe_stencil`]).
fn scene_wire(g: &GraphicsState, blend: &D3D12_BLEND_DESC, stencil_on: bool) -> bool {
    let independent = blend.IndependentBlendEnable.as_bool();
    let d = &g.depth;
    g.rasterizer.ConservativeRaster.0 != 0
        && g.targets.NumRenderTargets >= 3
        && g.depth_format.0 != 0
        && (!stencil_on || [&d.FrontFace, &d.BackFace].iter().all(|f| replay_safe_stencil(f)))
        && (0..(g.targets.NumRenderTargets as usize).min(8))
            .all(|i| !blend.RenderTarget[if independent { i } else { 0 }].BlendEnable.as_bool())
}

/// What a pipeline that asks for conservative rasterization draws; `None` for one that does not. `plain`: triangles as the
/// title gives them, with no geometry program of ours. `writes`: one of its programs is known to write memory. `pixel`: it
/// has a pixel program.
fn touched_asked(g: &GraphicsState, plain: bool, writes: bool, pixel: bool) -> Option<touched::Asked> {
    if g.rasterizer.ConservativeRaster.0 == 0 {
        return None;
    }
    let blend = host_blend(&g.blend, &g.targets);
    let independent = blend.IndependentBlendEnable.as_bool();
    let d = &g.depth;
    Some(touched::Asked {
        triangles: plain
            && matches!(g.topology.0, 0 | 3)
            && g.rasterizer.FillMode != D3D12_FILL_MODE_WIREFRAME
            && g.samples.Count <= 1,
        targets: g.targets.NumRenderTargets,
        depth: format::has_depth(format::pixel(g.depth_format.0 as u32)),
        blends: (0..(g.targets.NumRenderTargets as usize).min(8))
            .any(|i| blend.RenderTarget[if independent { i } else { 0 }].BlendEnable.as_bool()),
        stencil_twice: !d.StencilEnable.as_bool() || [&d.FrontFace, &d.BackFace].iter().all(|f| replay_safe_stencil(f)),
        writes,
        pixel,
    })
}

/// An input layout as the bridge takes it, its slots, and per-vertex
/// `(slot, byte_offset, dxgi_format)` descriptors for rectangle expansion;
/// `None` for one Metal's vertex fetch cannot read (a format, more than 16
/// elements or slots past 15).
fn vertex_inputs(inputs: &[D3D12_INPUT_ELEMENT_DESC]) -> Option<(Vec<VertexInput>, u32, Vec<(u32, u32, u32)>)> {
    if inputs.len() > 16 {
        return None;
    }
    let mut ends = [0u64; 16];
    let mut slots = 0u32;
    let mut out = Vec::new();
    let mut rect_elems = Vec::new();
    for e in inputs {
        let slot = e.InputSlot as usize;
        if slot >= 16 {
            return None;
        }
        let format = format::vertex(e.Format.0 as u32)?;
        let bytes = crate::resource::element(e.Format.0 as u32)?.0;
        // D3D12_APPEND_ALIGNED_ELEMENT: after the slot's last element.
        let offset = if e.AlignedByteOffset == u32::MAX { ends[slot] } else { u64::from(e.AlignedByteOffset) };
        ends[slot] = offset + bytes;
        // SAFETY: the element's name points into the state's own strings.
        let semantic = unsafe { e.SemanticName.to_string() }.ok()?;
        let name = format!("{}{}", semantic.to_ascii_lowercase(), e.SemanticIndex);
        let instanced = e.InputSlotClass == D3D12_INPUT_CLASSIFICATION_PER_INSTANCE_DATA;
        if !instanced {
            rect_elems.push((slot as u32, offset as u32, e.Format.0 as u32));
        }
        let mut input = VertexInput {
            format,
            offset,
            slot: slot as u64,
            instanced: u64::from(instanced),
            step_rate: u64::from(e.InstanceDataStepRate),
            ..Default::default()
        };
        let n = name.len().min(39);
        input.name[..n].copy_from_slice(&name.as_bytes()[..n]);
        out.push(input);
        slots |= 1 << slot;
    }
    Some((out, slots, rect_elems))
}

impl Drop for MetalPipeline {
    // Lists recorded or running may still use it (command buffers keep no
    // references): released frames on (`metal::memory::bury`).
    fn drop(&mut self) {
        for h in [self.handle, self.depth].into_iter().chain(self.overlay.get().copied().flatten().into_iter().flatten()) {
            if h != 0 {
                crate::metal::memory::bury(h);
            }
        }
    }
}

/// Pipelines made: compute, vertex, mesh, geometry.
static MADE: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// (compute, vertex, mesh, geometry) pipelines made so far.
pub(crate) fn made() -> [u64; 4] {
    MADE.each_ref().map(|r| r.load(Ordering::Relaxed))
}

fn refuse(_why: usize, text: &str, shaders: &[Arc<Shader>]) -> Option<MetalPipeline> {
    tracing::debug!(?shaders, "metal: pipeline refused: {text}");
    None
}

/// `D3D12_BLEND` as `MTLBlendFactor`.
fn blend_factor(b: D3D12_BLEND) -> u64 {
    match b.0 {
        1 => 0,
        2 => 1,
        3 => 2,
        4 => 3,
        5 => 4,
        6 => 5,
        7 => 8,
        8 => 9,
        9 => 6,
        10 => 7,
        11 => 10,
        14 => 11,
        15 => 12,
        16 => 15,
        17 => 16,
        18 => 17,
        19 => 18,
        20 => 13,
        21 => 14,
        _ => 1,
    }
}

/// `D3D12_BLEND_OP` as `MTLBlendOperation`.
fn blend_op(o: D3D12_BLEND_OP) -> u64 {
    (o.0 as u64).saturating_sub(1).min(4)
}

/// `D3D12_COMPARISON_FUNC` as `MTLCompareFunction` (0, none, as always).
pub(crate) fn compare(c: D3D12_COMPARISON_FUNC) -> u64 {
    match c.0 {
        1..=8 => c.0 as u64 - 1,
        _ => 7,
    }
}

/// `D3D12_STENCIL_OP` as `MTLStencilOperation`.
fn stencil_op(o: D3D12_STENCIL_OP) -> u64 {
    (o.0 as u64).saturating_sub(1).min(7)
}

/// The D3D12 write mask (red 1, green 2, blue 4, alpha 8) as Metal's
/// (red 8, green 4, blue 2, alpha 1).
fn write_mask(m: u8) -> u64 {
    u64::from(m & 1) << 3 | u64::from(m & 2) << 1 | u64::from(m & 4) >> 1 | u64::from(m & 8) >> 3
}

/// The targets, blending, depth state and raster state of `g`.
fn graphics(g: &GraphicsState) -> Result<(RenderTargets, DepthArgs, bool, Raster), &'static str> {
    let mut t = RenderTargets { samples: u64::from(g.samples.Count.max(1)), ..Default::default() };
    let blend = host_blend(&g.blend, &g.targets);
    let independent = blend.IndependentBlendEnable.as_bool();
    for i in 0..(g.targets.NumRenderTargets as usize).min(8) {
        let format = format::pixel(g.targets.RTFormats[i].0 as u32);
        if format == mtl::INVALID && g.targets.RTFormats[i].0 != 0 {
            return Err("a target format Metal has not");
        }
        t.colors[i] = format;
        let b = &blend.RenderTarget[if independent { i } else { 0 }];
        t.blend[i] = blend_word(
            b.BlendEnable.as_bool(),
            [blend_factor(b.SrcBlend), blend_factor(b.DestBlend), blend_op(b.BlendOp)],
            [blend_factor(b.SrcBlendAlpha), blend_factor(b.DestBlendAlpha), blend_op(b.BlendOpAlpha)],
            write_mask(b.RenderTargetWriteMask),
        );
    }
    t.alpha_to_coverage = blend.AlphaToCoverageEnable.as_bool();
    let depth_format = format::pixel(g.depth_format.0 as u32);
    if format::has_depth(depth_format) {
        t.depth = depth_format;
    }
    let stencil_target = format::has_stencil(depth_format);
    if stencil_target {
        t.stencil = depth_format;
    }
    t.topology = match g.topology.0 {
        0..=3 => g.topology.0 as u64,
        QUADS | RECTANGLES => 3,
        _ => return Err("a topology Metal has not"),
    };
    let d = &g.depth;
    let depth_on = d.DepthEnable.as_bool() && t.depth != 0;
    let stencil_on = d.StencilEnable.as_bool() && stencil_target;
    let face = |f: &D3D12_DEPTH_STENCILOP_DESC| {
        [stencil_op(f.StencilFailOp), stencil_op(f.StencilDepthFailOp), stencil_op(f.StencilPassOp), compare(f.StencilFunc)]
    };
    let depth = DepthArgs {
        compare: if depth_on { compare(d.DepthFunc) } else { 7 },
        write: u64::from(depth_on && d.DepthWriteMask == D3D12_DEPTH_WRITE_MASK_ALL),
        stencil: u64::from(stencil_on),
        front: face(&d.FrontFace),
        back: face(&d.BackFace),
        read_mask: u64::from(d.StencilReadMask),
        write_mask: u64::from(d.StencilWriteMask),
        ..Default::default()
    };
    let r = &g.rasterizer;
    let raster = Raster {
        cull: match r.CullMode.0 {
            2 => 1,
            3 => 2,
            _ => 0,
        },
        winding: u64::from(r.FrontCounterClockwise.as_bool()),
        fill: u64::from(r.FillMode == D3D12_FILL_MODE_WIREFRAME),
        bias: [r.DepthBias as f32, r.SlopeScaledDepthBias, r.DepthBiasClamp],
        clip: u64::from(!r.DepthClipEnable.as_bool()),
        scene_wire: scene_wire(g, &blend, stencil_on),
        touched: Touched::No, // known with its programs, in `MetalPipeline::new`
        blends: g.targets.NumRenderTargets > 0 && blend.RenderTarget[0].BlendEnable.as_bool(),
    };
    Ok((t, depth, depth_on || stencil_on, raster))
}

/// `WINMAC_METAL_DUMP_COMPUTE=<folder>[:<hash>,<hash>...]`: the translated container of each compute program
/// a pipeline is made of (all, or those named by the 16 hex digits the log gives), with its root signature,
/// written as `<folder>/<hash>.compute.dxil`, and what the host binds for it as `<hash>.compute.txt`. For
/// reading a translation: `DXC_LIB=<D3DMetal's libdxcompiler.dylib> target/dxc-d3dmetal -dumpbin <file>`
/// disassembles it.
fn dump_compute(hash: &str, container: &[u8], host: &winmac_shader::emit::HostShader) {
    static WHAT: std::sync::OnceLock<Option<(std::path::PathBuf, Vec<String>)>> = std::sync::OnceLock::new();
    let Some((dir, hashes)) = WHAT.get_or_init(|| {
        let spec = std::env::var("WINMAC_METAL_DUMP_COMPUTE").ok()?;
        // A drive letter's colon is part of the folder.
        let (dir, hashes) = match spec.rfind(':') {
            Some(at) if at > 1 => (&spec[..at], spec[at + 1..].split(',').map(str::to_owned).collect()),
            _ => (spec.as_str(), Vec::new()),
        };
        std::fs::create_dir_all(dir).ok()?;
        Some((std::path::PathBuf::from(dir), hashes))
    }) else {
        return;
    };
    if !hashes.is_empty() && !hashes.iter().any(|h| h == hash) {
        return;
    }
    let _ = std::fs::write(dir.join(format!("{hash}.compute.dxil")), container);
    let text = format!(
        "user_data: {:?}\nsamplers: {:?}\nroot_cbvs: {:?}\nroot_srvs: {:?}\nroot_uavs: {:?}\nmemory: {} memory_writes: {}\n",
        host.user_data, host.samplers, host.root_cbvs, host.root_srvs, host.root_uavs, host.memory, host.memory_writes
    );
    let _ = std::fs::write(dir.join(format!("{hash}.compute.txt")), text);
}

/// `WINMAC_WIRE_OVERLAY` (Windows side: the module that draws the overlay).
fn wire_overlay_on() -> bool {
    #[cfg(windows)]
    {
        crate::metal::wire_overlay::on()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// The two lists [`ordered_after`] reads, and whether there is none where one is needed ([`by_change`]).
fn barrier_lists() -> &'static ([String; 2], bool) {
    static LISTS: std::sync::OnceLock<([String; 2], bool)> = std::sync::OnceLock::new();
    LISTS.get_or_init(|| {
        let lists = [
            std::env::var("WINMAC_METAL_BARRIER_AFTER_PIPES").unwrap_or_else(|_| crate::title_programs::lists().barrier_after.join(",")),
            std::env::var("WINMAC_METAL_BARRIER_AFTER_MORE").unwrap_or_default(),
        ];
        let change = by_change(std::env::var("WINMAC_METAL_SERIAL_COMPUTE").ok().as_deref(), &lists);
        if change {
            tracing::warn!("WINMAC_METAL_SERIAL_COMPUTE=0 and no list of the programs the title forgets a barrier after: a direct call of another program waits");
        }
        (lists, change)
    })
}

/// `WINMAC_METAL_BARRIER_AFTER_PIPES=<hashes>` (unset: the title profile's `[compute] barrier_after`) and
/// `WINMAC_METAL_BARRIER_AFTER_MORE=<hashes>`: a full barrier is recorded after every call of the compute program `cs`,
/// direct or indirect, and none is left out before or after it, for a program whose results the next one reads too
/// early. No list: nothing changes here ([`ordered_at_change`]). This never removes a barrier.
fn ordered_after(cs: u64) -> bool {
    let named = barrier_lists().0.iter().any(|list| !list.is_empty() && named_in(list, cs));
    if named {
        tracing::info!("WINMAC_METAL_BARRIER_AFTER_PIPES: a full barrier after every call of {cs:016x}");
    }
    named
}

/// Whether a full barrier goes before a direct call of the compute pipeline `now`, `before` being the last one this list called (0: none yet, and
/// what the list before it called is not known here: a barrier too). Each with whether it is one of the programs that need no barrier between them
/// (`early_compute_opt`), `before` for all calls since the last barrier ([`called`]). The order the bridge has with
/// `WINMAC_METAL_SERIAL_COMPUTE=direct`, for where nothing names the programs that need one ([`by_change`]).
pub(crate) fn ordered_at_change(before: (Handle, bool), now: (Handle, bool)) -> bool {
    changed(before, now) && barrier_lists().1
}

/// The same full barrier after every call of a compute program whose 64-bit atomics run under locks (`locks`: on Metal only those bind the marks,
/// `HostShader::view_marks`). Two calls of it on the same data hold up each other's locks, 0.1 to 0.5 s in a crowd's hair, and the title asks for no
/// barrier between them. `WINMAC_METAL_BARRIER_AFTER_LOCKS=0`: only the lists above count.
fn ordered_after_locks(cs: u64, locks: bool) -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !locks || !*ON.get_or_init(|| std::env::var("WINMAC_METAL_BARRIER_AFTER_LOCKS").map_or(true, |v| v != "0")) {
        return false;
    }
    tracing::info!("WINMAC_METAL_BARRIER_AFTER_LOCKS: a full barrier after every call of {cs:016x}");
    true
}

#[cfg(test)]
impl MetalPipeline {
    /// A pipeline of `stages` with no Metal pipeline behind it, for tests of how its root arguments are made.
    pub(crate) fn for_test(compute: bool, stages: Vec<(Arc<Shader>, Visibility)>, static_samplers: Vec<u64>) -> MetalPipeline {
        let translated: Vec<_> = stages.iter().map(|(s, v)| (&s.translated().expect("a translation").host, *v)).collect();
        let layout = super::layout::layout(&translated, compute, true);
        MetalPipeline {
            compute,
            mesh: false,
            handle: 0,
            threads: [1; 3],
            depth: 0,
            targets: Made::default(),
            raster: Raster::default(),
            layout,
            stages,
            geometry: None,
            vertex_slots: 0,
            rect_inputs: Vec::new(),
            rect_direct_vs: false,
            no_auto_barrier: false,
            ordered_cs: false,
            mid_no_auto_tier: 0,
            finds_memory: false,
            walks_rt: false,
            static_samplers,
            overlay_src: Default::default(),
            overlay: Default::default(),
            plans: Default::default(),
            locks_alone: false,
        }
    }
}

impl MetalPipeline {
    /// How stage `stage`'s root arguments are made, worked out for all stages at the first draw; `None` for a stage gone
    /// through as before (`super::plan`).
    #[inline]
    pub(crate) fn plan(&self, stage: usize) -> Option<&super::plan::StagePlan> {
        self.plans.get_or_init(|| self.make_plans()).get(stage)?.as_ref()
    }

    #[cold]
    fn make_plans(&self) -> Box<[Option<super::plan::StagePlan>]> {
        let plan = |(k, (shader, visibility)): (usize, &(Arc<Shader>, Visibility))| {
            // A program that walks the console's structures may be dropped.
            if self.compute && self.walks_rt {
                return None;
            }
            super::plan::StagePlan::of(shader.translated()?, &self.layout, k, *visibility, self.static_samplers.get(k).copied().unwrap_or(0))
        };
        self.stages.iter().enumerate().map(plan).collect()
    }

    /// `WINMAC_WIRE_OVERLAY`: this wire pipeline's first program with the bridge's coverage fragment program,
    /// drawing into one `R16Float` target with additive blending; made at its first replay. Beside it the one whose
    /// samples are counted ahead of that (`WINMAC_WIRE_GUARD`; 0: nothing is counted), and the one with several samples a pixel
    /// (`WINMAC_WIRE_AA`; 0: none is wanted, or it was refused).
    #[cfg(windows)]
    pub(crate) fn wire_overlay(&self) -> Option<[Handle; 3]> {
        if let Some(h) = self.overlay.get() {
            return *h;
        }
        let mut src = self.overlay_src.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(h) = self.overlay.get() {
            return *h;
        }
        let Some(src) = src.take() else {
            let _ = self.overlay.set(None);
            return None;
        };
        let started = std::time::Instant::now();
        let both = |m: &crate::metal::Metal| {
            let made = |samples| m.wire_overlay_pipeline(&src.first, src.mesh, src.topology, samples);
            let counts = if crate::metal::wire_overlay::guards() { made(0)? } else { 0 };
            let one = made(1).inspect_err(|_| crate::metal::memory::bury(counts))?;
            let several = crate::metal::wire_overlay::samples().map(|n| made(n).inspect_err(|error| tracing::warn!(%error, "WINMAC_WIRE_AA: refused")));
            Ok([one, counts, several.and_then(Result::ok).unwrap_or(0)])
        };
        let h: Option<[Handle; 3]> = match crate::metal::metal().map(both) {
            Some(Ok(h)) => {
                tracing::info!(
                    first = %self.stages.first().map_or("", |(s, _)| s.hash.as_str()),
                    mesh = src.mesh,
                    build_ms = started.elapsed().as_millis() as u64,
                    "WINMAC_WIRE_OVERLAY: overlay pipeline made"
                );
                Some(h)
            }
            Some(Err::<_, String>(e)) => {
                tracing::warn!(error = %e, mesh = src.mesh, "WINMAC_WIRE_OVERLAY: overlay pipeline refused");
                None
            }
            None => None,
        };
        let _ = self.overlay.set(h);
        h
    }

    /// Whether this pipeline's draws are kept for `WINMAC_WIRE_OVERLAY` (it has, or may still get, an overlay
    /// variant).
    #[cfg(windows)]
    pub(crate) fn has_wire_overlay(&self) -> bool {
        match self.overlay.get() {
            Some(h) => h.is_some(),
            None => self.overlay_src.lock().unwrap_or_else(|e| e.into_inner()).is_some(),
        }
    }

    /// A Metal pipeline for one compute shader, or vertex (or mesh) and
    /// pixel shaders with the graphics state `g`; `None` (said once per
    /// reason, counted in [`refused`]) when it cannot be made.
    /// `formats`: made for these colour targets in place of the state's. `locks`: made again for a pipeline that has
    /// [`MetalPipeline::locks_alone`]. A list asks only that first one, so this one is of its kind or not made at all.
    pub(crate) fn new(
        shaders: &[Arc<Shader>],
        g: Option<&GraphicsState>,
        formats: Option<Formats>,
        locks: bool,
    ) -> Option<MetalPipeline> {
        let mut no_order = None;
        let made = Self::made(shaders, g, formats, locks && crate::hair_order::on(), &mut no_order);
        let Some(why) = no_order else { return made };
        if formats.is_some() {
            return None;
        }
        crate::hair_order::note_pipeline(shaders, why);
        Self::made(shaders, g, formats, true, &mut no_order)
    }

    /// [`MetalPipeline::new`]; with `locks` a pixel program whose 64-bit image atomics go in order has its locks
    /// (`WINMAC_HAIR_ORDER`, `crate::hair_order`). `no_order`: set, with the reason, if none is made for the order's sake.
    fn made(
        shaders: &[Arc<Shader>],
        g: Option<&GraphicsState>,
        formats: Option<Formats>,
        locks: bool,
        no_order: &mut Option<&'static str>,
    ) -> Option<MetalPipeline> {
        let m = crate::metal::metal()?;
        let find = |stage| shaders.iter().find(|s| s.stage == stage);
        let compute = match shaders {
            [cs] if cs.stage == "compute" => Some(cs),
            _ => None,
        };
        if compute.is_none() && shaders.iter().any(|s| !matches!(s.stage, "vertex" | "pixel" | "mesh")) {
            return refuse(2, "only vertex, mesh, pixel and compute stages are translated", shaders);
        }
        let mesh = find("mesh");
        let mut stages: Vec<(Arc<Shader>, Visibility)> = if let Some(cs) = compute {
            vec![(cs.clone(), Visibility::All)]
        } else {
            let first = match (mesh, find("vertex")) {
                (Some(ms), _) => (ms.clone(), Visibility::Mesh),
                (None, Some(vs)) => (vs.clone(), Visibility::Vertex),
                (None, None) => return refuse(2, "no vertex or mesh shader", shaders),
            };
            let mut v = vec![first];
            v.extend(find("pixel").map(|ps| (ps.clone(), Visibility::Pixel)));
            v
        };
        let begun = Instant::now();
        if stages.iter().any(|(s, _)| s.translated().is_none()) {
            return refuse(3, "a stage not translated", shaders);
        }
        step(|s| s.programs = begun.elapsed());
        let begun = Instant::now();
        // mac (`WINMAC_HAIR_ORDER`): a pixel program that goes in order, or its form with locks.
        let in_order = crate::hair_order::on() && stages.iter().any(|(s, _)| crate::hair_order::goes(&s.full_hash));
        if in_order && locks {
            for (s, _) in stages.iter_mut().filter(|(s, _)| crate::hair_order::goes(&s.full_hash)) {
                let Some(with) = super::with_locks(s) else {
                    return refuse(3, "a stage not translated", shaders);
                };
                *s = with;
            }
        }
        let in_order = in_order && !locks;
        // Mesh outputs over Metal's 32 KiB: translated again together with
        // the pixel shader, as the D3D12 path does.
        if let Some(ms) = mesh.filter(|_| super::link_mesh_outputs())
            && winmac_shader::emit::mesh_outputs(ms.translated()?.dxil()).is_some_and(|o| {
                let ps = find("pixel");
                super::should_link_mesh_pair(
                    &o,
                    ps.is_some(),
                    super::link_mesh_over(),
                    super::mesh_prune_opt(),
                    || super::mesh_pair_vertex_savings(ms, ps.map(Arc::as_ref)),
                )
            })
        {
            if let Some((ms, ps)) = super::translate_linked_with(ms, find("pixel").map(Arc::as_ref), locks) {
                stages = vec![(ms, Visibility::Mesh)];
                stages.extend(ps.map(|ps| (ps, Visibility::Pixel)));
            }
        }
        step(|s| s.link = begun.elapsed());
        // `WINMAC_SHADER_REPLACE`: a named program's stage takes its replacement's
        // code, and the interface it binds through, in the translation's place: the layout, the
        // container below and the list's binds are all made from the stage as it is here.
        for (s, _) in &mut stages {
            if let Some(with) = super::replaced(s) {
                *s = with;
            }
        }
        // `WINMAC_RECT_DIRECT_VS=1` (R14): rewrite eligible no-VB `RECTANGLE_LIST` vertex
        // shaders into direct 6-vertex-per-rect triangle vertex shaders before building the
        // root layout & containers, bypassing MSC `Object+Mesh` geometry emulation.
        let mut rect_direct_vs = false;
        if compute.is_none()
            && crate::mac_switches::rect_direct_vs()
            && let Some(gs) = g
            && gs.inputs.is_empty()
            && gs.topology.0 == RECTANGLES
            && stages[0].1 == Visibility::Vertex
        {
            let ps_dxil = stages
                .get(1)
                .and_then(|(s, _)| s.translated())
                .map(super::Translated::dxil);
            if !ps_dxil.is_some_and(winmac_shader::emit::needs_vertex_deltas)
                && let Some(direct_vs) = super::translate_rect_direct_vs(&stages[0].0, ps_dxil)
            {
                stages[0].0 = direct_vs;
                rect_direct_vs = true;
            }
        }
        let host: Vec<(&winmac_shader::emit::HostShader, Visibility)> =
            stages.iter().map(|(s, v)| Some((&s.translated()?.host, *v))).collect::<Option<_>>()?;
        let layout = layout(&host, compute.is_some(), true);
        let holds_locks = stages.iter().zip(&host).any(|((s, _), (h, _))| {
            let ordered = in_order && crate::hair_order::goes(&s.full_hash);
            crate::hair_atomic::takes_locks(h.view_marks, crate::hair_atomic::is_own(&s.full_hash), ordered)
        });
        let flags = if super::keep_bounds::keeps(shaders.iter().map(|s| s.hash.as_str())) { KEEP_BOUNDS } else { 0 }
            | if holds_locks { HOLDS_LOCKS } else { 0 };
        let stage_samplers = |v: Visibility| {
            let s = layout.root.for_stage(v).samplers;
            if s.is_empty() { 0 } else { crate::descriptor::metal::static_sampler_table(&s).unwrap_or(0) }
        };
        let code = |i: usize| stages.get(i)?.0.translated().map(super::Translated::dxil);
        if compute.is_some() {
            let root_bytes = layout.root.for_stage(Visibility::All).serialize();
            let c = match with_root_signature(code(0)?, &root_bytes) {
                Ok(c) => c,
                Err(e) => {
                    tracing::warn!(error = %e, ?shaders, "metal: a translated container would not take its root signature");
                    return refuse(2, "container", shaders);
                }
            };
            let compute_samplers = vec![stage_samplers(Visibility::All)];
            dump_compute(&shaders[0].hash, &c, host[0].0);
            let cs_hash = u64::from_str_radix(&shaders[0].hash, 16).unwrap_or(0);
            let begun = Instant::now();
            let pipeline = m.compute_pipeline_tagged(&c, cs_hash, flags);
            step(|s| s.metal = begun.elapsed());
            return match pipeline {
                Ok(p) => {
                    // With the bridge's GPU times: which program a pipeline it names is.
                    if names_handles() {
                        tracing::info!(handle = format_args!("{:#x}", p.handle), ?shaders, threads = ?p.threads, "metal: compute pipeline made");
                    }
                    let no_auto_barrier = stages.first().is_some_and(|(s, _)| s.early_compute_no_auto);
                    let mid_no_auto_tier = stages.first().map_or(0, |(s, _)| s.mid_compute_no_auto);
                    let finds_memory = finds_memory(&layout, &stages);
                    let walks_rt = crate::shader_replace::walks(&shaders[0].hash);
                    let ordered_cs = ordered_after(cs_hash) || ordered_after_locks(cs_hash, host[0].0.view_marks);
                    Some(count_made(0, MetalPipeline {
                    compute: true,
                    mesh: false,
                    handle: p.handle,
                    threads: p.threads,
                    depth: 0,
                    targets: Made::default(),
                    raster: Raster::default(),
                    layout,
                    stages,
                    geometry: None,
                    vertex_slots: 0,
                    rect_inputs: Vec::new(),
                    rect_direct_vs: false,
                    no_auto_barrier,
                    ordered_cs,
                    mid_no_auto_tier,
                    locks_alone: false,
                    finds_memory,
                    walks_rt,
                    static_samplers: compute_samplers,
                    overlay_src: Default::default(),
                    overlay: Default::default(),
                    plans: Default::default(),
                }))
                }
                Err(e) => {
                    tracing::warn!(error = %e, ?shaders, "metal: compute pipeline refused");
                    refuse(2, "compute pipeline", shaders)
                }
            };
        }
        let Some(g) = g else {
            return refuse(2, "a graphics pipeline without its state", shaders);
        };
        if in_order && let Some(why) = crate::hair_order::why_not(code(0)?, g.samples.Count) {
            *no_order = Some(why);
            return None;
        }
        let Some((inputs, vertex_slots, rect_elems)) = vertex_inputs(&g.inputs) else {
            return refuse(0, "an input layout Metal's vertex fetch cannot read", shaders);
        };
        let rect_inputs = if !inputs.is_empty() && g.topology.0 == RECTANGLES { rect_elems } else { Vec::new() };
        // Rectangle lists without input layouts: the geometry shader that adds
        // each rectangle's fourth corner, as on the D3D12 path (which refuses
        // those whose pixel shader reads non-provoking vertex values too).
        // Rectangle lists with input layouts run as plain vertex pipelines and
        // expand rectangles into triangles at submission (`primitive::expand_rects`).
        let geometry = if inputs.is_empty() && g.topology.0 == RECTANGLES && !rect_direct_vs {
            if stages[0].1 != Visibility::Vertex {
                return refuse(1, "a rectangle list without a vertex shader", shaders);
            }
            if code(1).is_some_and(winmac_shader::emit::needs_vertex_deltas) {
                return refuse(1, "non-provoking vertex values in a rectangle list", shaders);
            }
            let gs_res = if crate::mac_switches::rect_strip() {
                winmac_shader::emit::rectangle_gs_strip(
                    code(0)?,
                    code(1),
                )
            } else {
                winmac_shader::emit::rectangle_gs(code(0)?)
            };
            match gs_res {
                Ok(gs) => Some(gs),
                Err(e) => {
                    tracing::warn!(error = %e, ?shaders, "metal: no rectangle geometry shader");
                    return refuse(1, "no rectangle geometry shader", shaders);
                }
            }
        } else {
            None
        };
        let (mut targets, depth_args, depth_used, raster) = match graphics(g) {
            Ok(t) => t,
            Err(why) => return refuse(2, why, shaders),
        };
        let own = listed(packed(targets.colors));
        if let Some(formats) = formats {
            let Some((colors, blend)) = version(&targets.colors, &targets.blend, formats) else {
                tracing::warn!(
                    pipeline = ?own,
                    targets = ?listed(formats),
                    "metal: no pipeline for the colour formats (MTLPixelFormat) of the targets it draws into: the colours stay wrong"
                );
                return None;
            };
            (targets.colors, targets.blend) = (colors, blend);
        }
        let containers: Option<Vec<Vec<u8>>> = stages.iter().map(|(s, v)| {
            with_root_signature(s.translated()?.dxil(), &layout.root.for_stage(*v).serialize()).ok()
        }).collect();
        let Some(containers) = containers else {
            return refuse(2, "container", shaders);
        };
        let is_mesh = stages[0].1 == Visibility::Mesh;
        let fragment = (containers.len() > 1).then(|| containers[1].as_slice());
        let first = match &geometry {
            Some(gs) => Program::Geometry { vertex: &containers[0], geometry: gs },
            None if is_mesh => Program::Mesh(&containers[0]),
            None => Program::Vertex(&containers[0]),
        };
        let r_hash = shaders
            .last()
            .and_then(|s| u64::from_str_radix(&s.hash, 16).ok())
            .unwrap_or(0);
        let writes = stages.iter().any(|(s, _)| {
            s.translated().is_none_or(|t| t.host.memory_writes || t.host.heap_writes || !t.host.root_uavs.is_empty())
        });
        let pixel = stages.iter().any(|&(_, v)| v == Visibility::Pixel);
        let asked = touched_asked(g, geometry.is_none() && rect_inputs.is_empty() && !rect_direct_vs, writes, pixel);
        let again = asked.map_or(Touched::No, touched::kind);
        let apart = touched::apart(again, holds_locks || in_order, || crate::hair_order::layered(&containers[0]));
        let flags = flags | if apart { APART } else { 0 };
        let started = Instant::now();
        let pipeline = m.render_pipeline_tagged(first, fragment, &targets, &inputs, r_hash, flags);
        step(|s| s.metal = started.elapsed());
        let pipeline = match pipeline {
            Ok(p) => p,
            Err(e) if in_order => {
                // Not the line below: the shader workshop reads that one, and with its locks it may well be made.
                tracing::warn!(error = %e, ?shaders, "WINMAC_HAIR_ORDER: Metal makes no pipeline of a pixel program in order");
                *no_order = Some("Metal refuses it");
                return None;
            }
            Err(e) => {
                tracing::warn!(error = %e, ?shaders, "metal: render pipeline refused");
                // Why, if its mesh program hands on too much although it was linked, or because it could not be. A line
                // of its own: the shader workshop reads the one above (`gruende.py`).
                let over = is_mesh
                    .then(|| super::over_metals_limit(winmac_shader::emit::mesh_outputs(stages[0].0.translated()?.dxil())))
                    .flatten();
                if let Some(over) = over {
                    tracing::warn!(metal_bytes = over.metal_bytes(), "metal: its mesh program hands on more than 32768 bytes");
                }
                return refuse(2, "render pipeline", shaders);
            }
        };
        if let Some(formats) = formats {
            tracing::info!(
                pipeline = ?own,
                targets = ?listed(formats),
                build_ms = started.elapsed().as_millis() as u64,
                "metal: a pipeline made again for the colour formats (MTLPixelFormat) of the targets it draws into"
            );
        }
        // With the bridge's GPU times or frame pipelines: which programs a render pipeline it names holds.
        if names_handles() {
            tracing::info!(handle = format_args!("{:#x}", pipeline.handle), ?shaders, "metal: render pipeline made");
        }
        let depth = if depth_used { m.depth_state(depth_args).unwrap_or(0) } else { 0 };
        let static_samplers = stages.iter().map(|&(_, v)| stage_samplers(v)).collect();
        // `WINMAC_WIRE_OVERLAY`: wires with no input layout and no geometry program, that write no UAV or
        // title memory (atomics, counters are not scene geometry), keep their first program for the overlay.
        let raster = Raster { scene_wire: raster.scene_wire && !writes, touched: again, ..raster };
        if let Some(asked) = asked {
            let hash = |k: usize| stages.get(k).map_or("", |(s, _)| s.hash.as_str());
            tracing::info!(
                first = hash(0),
                pixel = hash(1),
                mesh = is_mesh,
                drawn_again = ?raster.touched,
                ?asked,
                depth_format = g.depth_format.0,
                depth_test = if g.depth.DepthEnable.as_bool() { g.depth.DepthFunc.0 } else { 0 },
                depth_write = g.depth.DepthWriteMask == D3D12_DEPTH_WRITE_MASK_ALL,
                cull = raster.cull,
                "metal: a pipeline that asks for conservative rasterization"
            );
        }
        let overlay_src = (raster.scene_wire && wire_overlay_on() && geometry.is_none() && inputs.is_empty() && !rect_direct_vs)
            .then(|| Box::new(OverlaySrc { first: containers[0].clone(), mesh: is_mesh, topology: targets.topology }));
        if rect_direct_vs {
            super::note_rect_direct_pipeline();
        }
        Some(count_made(if geometry.is_some() { 3 } else if is_mesh { 2 } else { 1 }, MetalPipeline {
            compute: false,
            mesh: is_mesh,
            handle: pipeline.handle,
            threads: pipeline.threads,
            depth,
            // Without a pixel program nothing is written, whatever the formats.
            targets: if fragment.is_some() && target_formats() {
                Made::new(&targets.colors, &targets.blend)
            } else {
                Made::default()
            },
            raster,
            finds_memory: finds_memory(&layout, &stages),
            layout,
            // `locks`: a program that goes in order elsewhere.
            locks_alone: locks
                || stages.iter().any(|(s, _)| {
                    crate::hair_atomic::keeps_locks(&s.full_hash) || crate::hair_order::keeps_locks(&s.full_hash)
                }),
            stages,
            geometry: geometry.map(|_| pipeline.threads),
            vertex_slots,
            rect_inputs,
            rect_direct_vs,
            no_auto_barrier: false,
            ordered_cs: false,
            mid_no_auto_tier: 0,
            walks_rt: false,
            static_samplers,
            overlay_src: std::sync::Mutex::new(overlay_src),
            overlay: Default::default(),
            plans: Default::default(),
        }))
    }
}

/// Whether one of `stages`, bound by `layout`, reads title memory at addresses it computes, through the page table. That its
/// interface has the table is not enough: a replacement (`crate::shader_replace`) keeps the interface of what it replaces.
fn finds_memory(layout: &Layout, stages: &[(Arc<Shader>, Visibility)]) -> bool {
    layout.stages.iter().zip(stages).any(|(bound, (s, _))| {
        (bound.memory.is_some() || bound.memory_dirty.is_some())
            && s.translated().is_none_or(|t| crate::shader_replace::binds_page_table(t.dxil()))
    })
}

/// `WINMAC_METAL_TARGET_FORMATS=0`: a draw into targets of other colour formats than its pipeline's goes with the
/// pipeline as it is.
fn target_formats() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("WINMAC_METAL_TARGET_FORMATS").map_or(true, |v| v != "0"))
}

/// Whether pipelines are logged with the handle the bridge names them by: with
/// `WINMAC_METAL_GPU_TIMES` (its per-pipeline times) or `WINMAC_METAL_FRAME_LEVELS=2`
/// (its per-frame pipeline counts).
fn names_handles() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var_os("WINMAC_METAL_GPU_TIMES").is_some()
            || crate::switch::on("WINMAC_M4_PASS_PROFILE")
            || std::env::var("WINMAC_METAL_FRAME_LEVELS").as_deref() == Ok("2")
    })
}

/// Counts a pipeline made of kind `kind` (compute, vertex, mesh, geometry).
fn count_made(kind: usize, p: MetalPipeline) -> MetalPipeline {
    MADE[kind].fetch_add(1, Ordering::Relaxed);
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program finds title memory by itself where its code binds the page table, and one of the layer's in its place, which has the
    /// interface of what it replaces, does not. Code that cannot be read counts as if it did.
    #[cfg(winmac_dxc_metal)]
    #[test]
    fn a_program_finds_memory_if_its_own_code_binds_the_table() {
        use winmac_shader::emit::HostShader;
        use winmac_shader::native::HwStage;
        let table = include_bytes!(concat!(env!("OUT_DIR"), "/metal-pages.dxil"));
        let none = include_bytes!(concat!(env!("OUT_DIR"), "/metal-replace.dxil"));
        let host = |dxil: &[u8], memory: bool, writes: bool| HostShader {
            stage: HwStage::Cs,
            dxil: dxil.to_vec(),
            user_data: Vec::new(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            root_srv_bytes: Vec::new(),
            memory,
            memory_writes: writes,
            view_addresses: false,
            heap: false,
            heap_writes: false,
            view_marks: false,
            host_reads: Default::default(),
        };
        let finds = |all: &[(&[u8], bool, bool)]| {
            let stage = |&(dxil, memory, writes): &(&[u8], bool, bool)| {
                let host = host(dxil, memory, writes);
                (Shader::for_test("compute", crate::pipeline::Translated { host, packed: None, used: Vec::new(), format: false }), Visibility::All)
            };
            let stages: Vec<_> = all.iter().map(stage).collect();
            let bound: Vec<_> = stages.iter().map(|(s, v)| (&s.translated().unwrap().host, *v)).collect();
            finds_memory(&super::super::layout::layout(&bound, all.len() == 1, true), &stages)
        };
        for (code, memory, writes, found) in [
            (&table[..], true, false, true),
            (&table[..], true, true, true),
            (&none[..], true, true, false),
            (&none[..], false, false, false),
            (&b"no container"[..], true, false, true),
            (&b"no container"[..], false, true, true),
            (&b"no container"[..], false, false, false),
        ] {
            assert_eq!(finds(&[(code, memory, writes)]), found, "{} bytes, {memory}, {writes}", code.len());
        }
        // One of two stages is enough.
        assert!(finds(&[(&none[..], true, false), (&table[..], true, false)]) && finds(&[(&table[..], true, false), (&none[..], true, false)]));
    }

    /// What one pipeline took does not stand in the line of the next.
    #[test]
    fn the_steps_are_taken_once() {
        take_steps();
        step(|s| s.link = Duration::from_millis(3));
        step(|s| s.metal = Duration::from_millis(5));
        let steps = take_steps();
        assert_eq!((steps.programs, steps.link, steps.metal), (Duration::ZERO, Duration::from_millis(3), Duration::from_millis(5)));
        assert_eq!(take_steps(), Steps::default());
    }

    #[test]
    fn d3d12_render_state_values_become_metals() {
        // ZERO, ONE, SRC_ALPHA, INV_SRC_ALPHA, DEST_COLOR, BLEND_FACTOR.
        let got: Vec<u64> = [1, 2, 5, 6, 9, 14].iter().map(|&b| blend_factor(D3D12_BLEND(b))).collect();
        assert_eq!(got, [0, 1, 4, 5, 6, 11]);
        assert_eq!(blend_op(D3D12_BLEND_OP_REV_SUBTRACT), 2);
        assert_eq!(compare(D3D12_COMPARISON_FUNC_LESS_EQUAL), 3);
        assert_eq!(compare(D3D12_COMPARISON_FUNC(0)), 7);
        assert_eq!(stencil_op(D3D12_STENCIL_OP_REPLACE), 2);
        assert_eq!(write_mask(0xf), 0xf);
        assert_eq!(write_mask(1), 8, "red");
        assert_eq!(write_mask(8), 1, "alpha");
    }

    #[test]
    fn graphics_state_becomes_targets_depth_and_raster() {
        let mut g = GraphicsState::default();
        g.targets.NumRenderTargets = 2;
        g.targets.RTFormats[0] = windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT(28);
        g.targets.RTFormats[1] = windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT(10);
        g.depth_format = windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT(20);
        g.topology = D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
        g.rasterizer.CullMode = D3D12_CULL_MODE_NONE;
        g.rasterizer.FrontCounterClockwise = true.into();
        let (t, d, used, r) = graphics(&g).unwrap();
        assert_eq!(t.colors[..3], [mtl::RGBA8_UNORM, mtl::RGBA16_FLOAT, 0]);
        assert_eq!((t.depth, t.stencil), (mtl::DEPTH32_FLOAT_STENCIL8, mtl::DEPTH32_FLOAT_STENCIL8));
        assert_eq!(t.topology, 3);
        assert!(used);
        assert_eq!((d.compare, d.write, d.stencil), (1, 1, 0), "less, written, no stencil");
        assert_eq!((r.cull, r.winding, r.clip), (0, 1, 0));
        // D3D12's default blend: one, zero, add, every channel.
        assert_eq!(t.blend[0], blend_word(false, [1, 0, 0], [1, 0, 0], 15));
    }
}
