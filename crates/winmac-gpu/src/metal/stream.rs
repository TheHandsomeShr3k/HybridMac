//! mac: the plain command stream the Metal library encodes
//! (tools/macos/metal-bridge.sh, `submit`): 64-bit words, each command a
//! header word (kind in bits 0-15, its length in words, header included, in
//! bits 16-31) and its operands. One stream becomes one Metal command
//! buffer, with one bridge call.
//!
//! A dispatch's root arguments (the converter's top-level argument buffer)
//! are copied into the stream's own byte area as it is recorded; their
//! addresses are written into the commands when the stream is sealed, so
//! the area may grow while recording.

use super::answers::{Freed, Note};
use super::given::{self, Use};
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) mod room;

static EARLY_REORDERED_EPOCHS: AtomicU64 = AtomicU64::new(0);
static EARLY_SORTED_DISPATCHES: AtomicU64 = AtomicU64::new(0);

/// Returns `(reordered_epochs, sorted_dispatches)` recorded by `WINMAC_M4_EARLY_COMPUTE_OPT=2`.
pub(crate) fn early_compute_sort_stats() -> (u64, u64) {
    (
        EARLY_REORDERED_EPOCHS.load(Ordering::Relaxed),
        EARLY_SORTED_DISPATCHES.load(Ordering::Relaxed),
    )
}

/// Command kinds; tools/macos/metal-bridge.sh has the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub(crate) enum Kind {
    /// pipeline, resource heap, sampler heap, arguments address, argument
    /// bytes, groups x y z, threads x y z.
    Dispatch = 1,
    /// Earlier writes are visible to later commands.
    Barrier = 2,
    /// source buffer, source offset, destination buffer, destination offset, bytes.
    Copy = 3,
    /// buffer, offset, bytes, byte value.
    Fill = 4,
    /// A render pass ([`Stream::pass`]).
    Pass = 5,
    EndPass = 6,
    /// pipeline, depth-stencil state (0: none).
    RenderPipeline = 7,
    /// cull, winding, fill, depth bias, slope, clamp (float bits), depth clip.
    Raster = 8,
    Viewports = 9,
    Scissors = 10,
    BlendColor = 11,
    StencilRef = 12,
    /// stage (0 vertex, 1 fragment, 2 mesh, 3 object), arguments
    /// address, bytes, resource heap, sampler heap.
    Args = 13,
    /// primitive, vertex start, vertex count, instances, base instance.
    Draw = 14,
    /// primitive, index count, index type (0 16-bit, 1 32-bit), index
    /// buffer, index offset, instances, base vertex, base instance.
    DrawIndexed = 15,
    /// groups x y z, threads per mesh group x y z.
    DrawMesh = 16,
    /// A buffer's rows into a texture region ([`Stream::upload`]).
    Upload = 17,
    /// A texture region into a buffer's rows ([`Stream::download`]).
    Download = 18,
    /// A draw through a geometry pipeline ([`Stream::draw_geometry`]).
    DrawGeometry = 19,
    /// A texture region into another texture ([`Stream::copy_texture`]).
    CopyTexture = 20,
    /// ExecuteIndirect of one argument ([`Stream::indirect`]).
    Indirect = 21,
    /// The title's vertex buffers ([`Stream::vertex_buffers`]).
    VertexBuffers = 22,
    /// Depth-twin sync between a depth/stencil texture and its compute UAV twin.
    SyncDepth = 23,
    /// `WINMAC_AMBIENT=estimate` compute pass (keep/mean/place/gather/raise/air/hold).
    Ambient = 24,
    /// Clear a UAV buffer (u32 pattern) or writable texture (2D/2DArray/3D float/uint/sint).
    ClearUav = 25,
    /// GPU-side rectangle-list vertex expansion for an indirect non-indexed draw.
    ExpandRectsIndirect = 26,
    /// A bilinear upscale of one texture into another.
    SpatialUpscale = 27,
    /// A MetalFX temporal (or spatial) upscale: colour, depth, motion, exposure, reactive mask,
    /// output, the sizes, jitter, motion-vector scale, pre-exposure and sharpness, flags.
    TemporalUpscale = 28,
    /// `WINMAC_METAL_RT`: builds a Metal bottom-level structure ([`Stream::build_bottom`]).
    BuildBottom = 29,
    /// `WINMAC_METAL_RT`: builds a Metal top-level structure of indirect instances ([`Stream::build_top`]).
    BuildTop = 30,
    /// `WINMAC_METAL_RT_VIEW`: traces the map of a top level into the bridge's view texture ([`Stream::rt_view`]).
    RtView = 31,
    /// `WINMAC_METAL_RT_DECODE`: decodes a console input format for the build that follows ([`Stream::rt_decode`]).
    RtDecode = 32,
    /// `WINMAC_METAL_RT_POSITIONS_MB`: copies a geometry's triangles' positions into the pool ([`Stream::rt_positions`]).
    RtPositions = 33,
    /// `WINMAC_METAL_RT_COPY`: copies a Metal structure into another, compacted or not ([`Stream::rt_copy`]).
    RtCopy = 34,
    /// `WINMAC_METAL_RT_COMPACT`: writes a structure's compacted size into a buffer ([`Stream::rt_size`]).
    RtSize = 35,
    /// `WINMAC_METAL_RT_DIAG`: count-only GPU RT geometry audit into the 8192x64B ring ([`Stream::rt_diag`]).
    RtDiag = 36,
    /// `WINMAC_DRAIN_BEFORE`: the command buffer is committed here; with 1, the encoding thread
    /// waits until the GPU has run it ([`Stream::drain`]).
    Drain = 42,
    /// `WINMAC_WIRE_OVERLAY`: darkens an upscaled output by a wire coverage target ([`Stream::wire_resolve`]).
    WireResolve = 45,
    /// Frame generation keeps this picture as it is, ahead of the displays drawn on it (`crate::metal::world`).
    KeepWorld = 46,
    /// `WINMAC_CLOUD_MOTION`: keeps where the title's clouds were for the upscale that follows ([`Stream::cloud_motion`]).
    CloudMotion = 47,
    /// `WINMAC_WIRE_GUARD`: what the wires that are drawn again may cost, and whether what they read is still theirs
    /// ([`Stream::wire_count`], [`Stream::wire_decide`], [`Stream::wire_draw`], [`Stream::wire_look`]).
    WireGuard = 48,
}

/// The most wires that [`Stream::wire_decide`] takes (`WIRES_MOST`, tools/metal/bridge/wire-overlay.h).
pub(crate) const WIRES_MOST: usize = 4096;
/// How many notes [`Stream::wire_look`] has room for (`WIRE_LOOKS`).
pub(crate) const WIRE_LOOKS: u32 = 32768;

/// What [`Stream::wire_decide`] is told of a wire: the counts of its draw as an indirect draw reads them ([`Stream::one_draw`]), and which
/// notes of [`Stream::wire_look`] say whether what it is made of is still there (the first, how many).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WireOne {
    pub(crate) asked: [u32; 5],
    pub(crate) looks: (u32, u32),
}

/// The pass of [`Stream::rt_decode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u64)]
pub(crate) enum RtPass {
    /// Index format 53 as 16-bit indices: 12 bytes a pair of triangles.
    Indices = 0,
    /// Vertex format 16 as packed float3: 12 bytes a vertex.
    Positions = 1,
    /// Vertex format 6 (`R32G32B32_FLOAT`) sanitized to packed float3 (`qNaN` on non-finite or `|c| > 100_000`): 12 bytes a vertex.
    Float3Positions = 2,
    /// Plain 16-bit indices (index format 57) clamped against vertex count: 12 bytes a pair of triangles.
    PlainIndices16 = 3,
    /// Plain 32-bit indices (index format 42) clamped against vertex count: 12 bytes a triangle.
    PlainIndices32 = 4,
}

/// One geometry of a bottom level as the library reads it ([`Stream::build_bottom`]): vertex
/// buffer, offset, stride, `MTLAttributeFormat`, index buffer, offset, index type (0 none, 1
/// 16-bit, 2 32-bit), triangles, opaque, transform buffer (0: none), its offset (48 bytes,
/// row-major), the bytes the build reads of the vertex buffer from its offset, and of the
/// index buffer (the library builds a geometry whose buffer is shorter with no triangle).
pub(crate) type RtGeometry = [u64; 13];

/// Operands of a bottom level's build ahead of its geometries ([`Stream::build_bottom`]).
pub(crate) const RT_BOTTOM_HEAD: usize = 5;
/// The operands of a positions' copy ahead of its geometry's words.
pub(crate) const RT_POSITIONS_HEAD: usize = 6;
/// [`Stream::build_bottom`]'s usage bit for a refit where the structure stands (the library's `RT_REFIT`).
pub(crate) const RT_REFIT: u64 = 0x100;
/// Words of a geometry.
pub(crate) const RT_GEOMETRY: usize = 13;

/// What an indirect execution runs per record ([`Stream::indirect`]).
#[derive(Clone, Copy)]
pub(crate) enum Indirect<'a> {
    Draw { primitive: u64 },
    Indexed { primitive: u64, wide: bool, index: (Handle, u64) },
    Dispatch { pipeline: Handle, threads: [u64; 3], heaps: (Handle, Handle), arguments: &'a [u8] },
    Mesh { threads: [u64; 3] },
    Geometry { sizes: GeometrySizes, indices: Option<GeometryIndices> },
    /// Direct hardware `VS+PS` triangle draw for a `RECTANGLE_LIST` indirect
    /// argument buffer: the bridge's clamp kernel doubles `(vert/3)*6` and
    /// `(start/3)*6` in place before issuing `drawPrimitives:indirectBuffer:`.
    RectDirectDraw { primitive: u64 },
}

/// A render pass attachment: texture, mip level, array slice, load (0 load,
/// 1 clear, 2 don't care) and store (0 store, 1 don't care).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Attachment {
    pub(crate) texture: Handle,
    pub(crate) level: u16,
    pub(crate) slice: u16,
    pub(crate) load: u8,
    pub(crate) store: u8,
}

impl Attachment {
    fn place(&self) -> u64 {
        u64::from(self.level) | u64::from(self.slice) << 16
    }

    fn actions(&self) -> u64 {
        u64::from(self.load) | u64::from(self.store) << 8
    }
}

/// A Metal shader stage of a render pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub(crate) enum RenderStage {
    Vertex = 0,
    Fragment = 1,
    Mesh = 2,
    /// A geometry pipeline's vertex program (the converter's emulation).
    Object = 3,
}

/// A geometry pipeline's draw sizes (`Metal::render_pipeline`): vertices per
/// object thread group, input triangles per mesh thread group, instances of
/// the geometry program.
pub(crate) type GeometrySizes = [u64; 3];

/// A geometry draw's indices: 16-bit or 32-bit (`wide`), at a GPU address.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GeometryIndices {
    pub(crate) wide: bool,
    pub(crate) address: u64,
}

/// Two floats as one word, the first in the low half.
fn pair(a: f32, b: f32) -> u64 {
    u64::from(a.to_bits()) | u64::from(b.to_bits()) << 32
}

/// A handle the library handed out (a retained object), as it sees it.
pub(crate) type Handle = u64;

/// Where a title address resolved when the stream was recorded went in it,
/// to resolve again when it is submitted ([`Stream::resolved`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fix {
    /// `words[handle]` a buffer, `words[offset]` the byte offset in it.
    Place { handle: usize, offset: usize },
    /// mac (`WINMAC_IND_ZEROS=1`): as `Place`, of what an indirect call reads its counts from. Where no wrap holds that
    /// memory any more it reads `pages::zeros`, so nothing runs: `pages::scratch` holds what earlier writes to memory that was
    /// gone left, and the GPU would take that for a number of groups.
    Counts { handle: usize, offset: usize },
    /// `words[word]` a GPU address.
    Gpu { word: usize },
    /// The 8 bytes at byte `byte` of argument unit `unit`: a GPU address.
    Bytes { unit: usize, byte: usize },
    /// The 4 bytes at byte `byte` of argument unit `unit`: a root view's
    /// heap pair index (`pages::pair_index_of(first, id) + uav`).
    PairIndex { unit: usize, byte: usize, first: u32, uav: bool },
    /// The 4 bytes at byte `byte` of argument unit `unit`: a root view's
    /// byte offset in its wrap.
    WrapOffset { unit: usize, byte: usize },
}

/// Where an indirect call reads `len` bytes of counts that are at `offset` of `handle` now ([`Fix::Counts`]).
fn counts_place(handle: Handle, offset: u64, len: u64) -> (Handle, u64) {
    if len <= 1 << 16
        && super::pages::scratch().is_some_and(|(scratch, _)| scratch == handle)
        && let Some(zeros) = super::pages::zeros()
    {
        return (zeros, 0);
    }
    (handle, offset)
}

/// `WINMAC_IND_ZEROS=1`: the counts of indirect calls written anew at a submission, and those of them sent to `pages::zeros`.
static COUNTS_ANEW: AtomicU64 = AtomicU64::new(0);
static COUNTS_TO_ZEROS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn counts_again() -> [u64; 2] {
    [COUNTS_ANEW.load(Ordering::Relaxed), COUNTS_TO_ZEROS.load(Ordering::Relaxed)]
}

/// Notes one of them; the first that go to zeros are told at once, then each time their number has doubled.
fn note_counts(va: u64, to_zeros: bool) {
    COUNTS_ANEW.fetch_add(1, Ordering::Relaxed);
    if to_zeros {
        let n = COUNTS_TO_ZEROS.fetch_add(1, Ordering::Relaxed) + 1;
        if n.is_power_of_two() {
            tracing::warn!(
                n,
                va = format_args!("{va:#x}"),
                frame = crate::frame::current(),
                "indirect counts: a read sent to zeros, no wrap holds its memory at submission (WINMAC_IND_ZEROS)"
            );
        }
    }
}

/// One argument-buffer fixup collected while building a stage's arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ArgFix {
    /// `uav`: the program may write there.
    Gpu { byte: usize, va: u64, len: u64, uav: bool },
    PairIndex { byte: usize, va: u64, first: u32, uav: bool },
    WrapOffset { byte: usize, va: u64 },
}

/// A title address (`va`, `len` bytes from it) and where it went.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fixup {
    pub(crate) va: u64,
    pub(crate) len: u64,
    pub(crate) fix: Fix,
    /// What the address is given for.
    pub(crate) what: Use,
}

/// Where a title address is, as [`Stream::resolved`] is told: its buffer, the offset in it, the offset in its wrap or
/// span, the GPU address, and the page-table pair id.
pub(crate) type Resolved = (Handle, u64, u64, u64, Option<u32>);

/// One buffered whitelisted early-compute dispatch awaiting end-of-epoch flush
/// under `WINMAC_M4_EARLY_COMPUTE_OPT=2` (stable PSO bucket-sort).
struct EpochDispatch {
    pipeline: Handle,
    threads: [u64; 3],
    heaps: (Handle, Handle),
    arguments: Vec<u8>,
    groups: [u32; 3],
    fixes: Vec<ArgFix>,
}

/// A recorded stream.
#[derive(Default)]
pub(crate) struct Stream {
    words: Vec<u64>,
    /// Root-argument bytes, 16-byte aligned per dispatch.
    bytes: Vec<u128>,
    /// (word index of an argument address, its offset in `bytes` in units of 16 bytes).
    patches: Vec<(usize, usize)>,
    commands: usize,
    /// Title addresses its commands name. A title records a list once and
    /// may execute it frames on, after remapping pages behind those
    /// addresses: as on D3D12, an address means what is mapped there when
    /// the GPU runs it, so each is resolved again at submission (resolved
    /// once, a list kept GPU addresses of pages the title had given to
    /// other data: the GPU wrote into it and the title crashed, and
    /// released ones faulted the GPU).
    fixups: Vec<Fixup>,
    /// The first operand word of the last command recorded.
    last_op: usize,
    /// The argument unit the last command kept.
    last_kept: usize,
    /// Whether the most recently pushed command was a barrier (deduplicates consecutive barriers).
    last_barrier: bool,
    /// Buffered barrier-free whitelisted early-compute dispatches (`WINMAC_M4_EARLY_COMPUTE_OPT=2`).
    epoch_dispatches: Vec<EpochDispatch>,
    /// The answers of structure builds its commands write, and what the title's barriers let programs read
    /// ([`super::answers`]). Empty unless the library asked for it.
    notes: Vec<Note>,
    /// Where the render pass begins that is open at its end.
    open_pass: Option<usize>,
    /// What [`super::one_address::changed`] said before the first of its barriers with [`Self::BARRIER_NARROW`] was looked up.
    narrow_since: Option<u64>,
    /// What [`given::changed`] said before the first of its commands with [`Self::NEAR`] was looked up.
    near_since: Option<u64>,
    /// The GPU addresses and lengths those commands name, but for barriers; and what [`given::changed`] said when it was last asked
    /// whether all that still holds ([`Self::near_stands`]).
    near_given: Vec<(u64, u64)>,
    near_asked: AtomicU64,
}

impl Stream {
    /// Encoded header word of a standalone `Kind::Barrier` command (`M4_RENDER_ALL`).
    pub(crate) const BARRIER_WORD: u64 = Kind::Barrier as u64 | (1u64 << 16);
    /// Encoded header word of a fragment-only `Kind::Barrier` command (`no_vertex_read`,
    /// bit 32 = 1): allows Metal 4 TBDR `TA || 3D` overlap (`beforeEncoderStages:MTLStageFragment`)
    /// under `WINMAC_METAL4_TBDR_OVERLAP=1`; Metal 3 ignores bits 32..63 automatically.
    pub(crate) const BARRIER_FRAG_WORD: u64 = Kind::Barrier as u64 | (1u64 << 16) | (1u64 << 32);
    /// Set on the header word of a `Kind::Barrier` that lets the title read an answer ([`super::answers`]).
    pub(crate) const BARRIER_FREES: u64 = 1u64 << 33;
    /// The bits of a barrier that does not hold for every stage: bit 32, and `same_pass_safe`.
    pub(crate) const BARRIER_PARTIAL: u64 = 1u64 << 32 | 1u64 << 34;
    /// Optional diagnostic metadata bits (`36..=63`) on a 1-word `Kind::Barrier` header word,
    /// emitted ONLY when `WINMAC_M4_CLAMP_HOIST_DIAG=1` (0 when off -> bit-identical to B15.2a).
    /// Bit 32 = `BARRIER_FRAG_WORD`, bit 34 = reserved `same_pass_safe`, bit 35 = `BARRIER_NARROW`.
    pub(crate) const BARRIER_DIAG_SHIFT: u32 = 36;
    pub(crate) const BARRIER_DIAG_MASK: u64 = !0u64 << Self::BARRIER_DIAG_SHIFT;
    /// `WINMAC_M4_VIS_ALIAS=2`: all that a barrier of the title's is about has one GPU address ([`super::one_address`]).
    pub(crate) const BARRIER_NARROW: u64 = 1u64 << 35;
    /// Flag bit set on operand 10 (`threads[2]` = `tz`, always `1..=1024`) of `Kind::Dispatch`
    /// when `WINMAC_M4_EARLY_COMPUTE_OPT >= 1` tags a whitelisted early-compute dispatch as
    /// safe to omit Metal 4's synthetic `cur_cpipe != o[0]` `bar_auto` between consecutive
    /// tagged dispatches. Never set when `WINMAC_M4_EARLY_COMPUTE_OPT == 0`.
    pub(crate) const DISPATCH_NO_AUTO_BARRIER: u64 = 1u64 << 32;
    /// `WINMAC_M4_VIS_ALIAS=3`, on the header word of a barrier, or of a command of this library's: no bytes it is about were
    /// given out through two GPU addresses, written through one of them ([`given`]). Never with the diagnostic metadata above.
    pub(crate) const NEAR: u64 = 1u64 << 36;
    /// `WINMAC_M4_VIS_ALIAS=3`, on the header word a batch of lists begins with: what ran before it may have written bytes that
    /// are used through another address from here on.
    pub(crate) const START_WIDE: u64 = 1u64 << 37;
    /// `WINMAC_M4_VIS_ALIAS=3`, on the first word of a submission: no such bytes are known that a program may write at any time.
    pub(crate) const START_NEAR: u64 = 1u64 << 38;
    /// `WINMAC_M4_VIS_ALIAS=3`, beside [`Self::DISPATCH_NO_AUTO_BARRIER`] and in an indirect dispatch's place for it: the program
    /// finds title memory through the page table, and may reach any of it.
    pub(crate) const ANY_MEMORY: u64 = 1u64 << 33;

    fn push_raw(&mut self, kind: Kind, operands: &[u64]) {
        self.last_barrier = matches!(kind, Kind::Barrier);
        self.last_op = self.words.len() + 1;
        let len = operands.len() as u64 + 1;
        let near = if given::named(kind) && given::on() { self.near(given::changed()) } else { 0 };
        self.words.push(kind as u64 | len << 16 | near);
        self.words.extend_from_slice(operands);
        self.commands += 1;
    }

    /// [`Self::NEAR`], for something looked up after [`given::changed`] said `since`.
    #[inline]
    fn near(&mut self, since: u64) -> u64 {
        self.near_since = Some(self.near_since.map_or(since, |s| s.min(since)));
        Self::NEAR
    }

    /// The last command names `[gpu, gpu + len)`, which is given to it for `what`.
    #[inline]
    fn gives(&mut self, gpu: u64, len: u64, what: Use) {
        given::mark(gpu, len, what);
        if given::on()
            && let Some(head) = self.words.get_mut(self.last_op.wrapping_sub(1))
            && *head & Self::NEAR != 0
        {
            if given::clash(gpu, len) {
                *head &= !Self::NEAR;
                given::count_own_clash();
            } else {
                self.near_given.push((gpu, len));
            }
        }
    }

    fn push(&mut self, kind: Kind, operands: &[u64]) {
        self.flush_epoch_dispatches();
        self.push_raw(kind, operands);
    }

    /// All it holds, for tests that two ways record the same.
    #[cfg(test)]
    pub(crate) fn all_for_test(&self) -> (Vec<u64>, Vec<u128>, Vec<(usize, usize)>, usize, Vec<(u64, u64, Fix)>, [usize; 2], bool) {
        let fixups = self.fixups.iter().map(|f| (f.va, f.len, f.fix)).collect();
        (self.words.clone(), self.bytes.clone(), self.patches.clone(), self.commands, fixups, [self.last_op, self.last_kept], self.last_barrier)
    }

    #[cfg(test)]
    pub(crate) fn push_raw_kind_for_test(&mut self, kind: u64, operands: &[u64]) {
        self.flush_epoch_dispatches();
        let len = operands.len() as u64 + 1;
        self.words.push(kind | len << 16);
        self.words.extend_from_slice(operands);
        self.commands += 1;
    }

    pub(crate) fn spatial_upscale(&mut self, src: Handle, dst: Handle, input: [u32; 2], output: [u32; 2]) {
        self.push(Kind::SpatialUpscale, &[src, dst, input[0].into(), input[1].into(), output[0].into(), output[1].into()]);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn temporal_upscale(
        &mut self,
        color: Handle,
        depth: Handle,
        motion: Handle,
        exposure: Handle,
        reactive: Handle,
        dst: Handle,
        input: [u32; 2],
        output: [u32; 2],
        max_render: [u32; 2],
        jitter: [f32; 2],
        mv_scale: [f32; 2],
        pre_exposure: f32,
        sharpness: f32,
        camera: [f32; 4],
        flags: u64,
    ) {
        let pack_u32 = |lo: u32, hi: u32| u64::from(lo) | (u64::from(hi) << 32);
        let pack_f32 = |lo: f32, hi: f32| pack_u32(lo.to_bits(), hi.to_bits());
        self.push(
            Kind::TemporalUpscale,
            &[
                color,
                depth,
                motion,
                exposure,
                reactive,
                dst,
                pack_u32(input[0], input[1]),
                pack_u32(output[0], output[1]),
                pack_u32(max_render[0], max_render[1]),
                pack_f32(jitter[0], jitter[1]),
                pack_f32(mv_scale[0], mv_scale[1]),
                pack_f32(pre_exposure, sharpness),
                flags,
                pack_f32(camera[0], camera[1]),
                pack_f32(camera[2], camera[3]),
            ],
        );
    }

    /// Builds Metal structure `structure` as a bottom level of `geometries` (in their order: a
    /// geometry's index is its place), with `scratch` bytes of the library's scratch. A
    /// geometry's vertex buffer is operands `5 + 13 * i` and `6 + 13 * i`, its index buffer
    /// `9 + 13 * i` and `10 + 13 * i`, for [`Stream::fix_place`]. `unmapped`: the buffer a
    /// title address that is no longer mapped resolves to at submission (0: none); a
    /// geometry that names it is built with no triangle.
    pub(crate) fn build_bottom(&mut self, structure: Handle, usage: u64, scratch: u64, unmapped: Handle, geometries: &[RtGeometry]) {
        let mut o = Vec::with_capacity(RT_BOTTOM_HEAD + RT_GEOMETRY * geometries.len());
        o.extend([structure, usage, scratch, geometries.len() as u64, unmapped]);
        for g in geometries {
            o.extend_from_slice(g);
        }
        self.push(Kind::BuildBottom, &o);
    }

    /// Builds Metal structure `structure` as a top level of the indirect instance records at
    /// `instances` (buffer, offset; 72 bytes each, 3x4 transforms row-major), as many as the
    /// dword at `count` says and at most `most`.
    pub(crate) fn build_top(&mut self, structure: Handle, usage: u64, scratch: u64, instances: (Handle, u64), count: (Handle, u64), most: u64) {
        self.push(Kind::BuildTop, &[structure, usage, scratch, instances.0, instances.1, count.0, count.1, most]);
    }

    /// Decodes a console input format with a compute pass of the library's (`DECODE`
    /// and `POSITIONS`), from `source` (buffer, offset: operands 1 and 2, for
    /// [`Stream::fix_place`]) into `out` (a layer buffer, an offset on 4 bytes). `count`:
    /// triangles or vertices. `argument`: the corner swap (indices), the vertices' stride
    /// (positions). `most`: an index of it or more makes its triangle 0 0 0 (0: any index is kept).
    /// `unmapped`: as for [`Stream::build_bottom`]; such a source is read as zeros.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn rt_decode(&mut self, pass: RtPass, source: (Handle, u64), out: (Handle, u64), count: u32, argument: u32, most: u32, unmapped: Handle) {
        self.push(Kind::RtDecode, &[pass as u64, source.0, source.1, out.0, out.1, u64::from(count), u64::from(argument), u64::from(most), unmapped]);
    }

    /// Emits `K_RT_DECODE` `kind=2` (`RtPass::Float3Positions`) to sanitize `vertices` raw `Float3`
    /// vertices (`stride` bytes apart, 4-byte aligned) into packed stride-12 `float3` at `out`.
    pub(crate) fn rt_float3_positions(&mut self, source: (Handle, u64), out: (Handle, u64), vertices: u32, stride: u32, unmapped: Handle) {
        self.rt_decode(RtPass::Float3Positions, source, out, vertices, stride, 0, unmapped);
    }

    /// Emits `K_RT_DECODE` `kind=3` (`RtPass::PlainIndices16`) to clamp `triangles` plain `R16_UINT`
    /// triangles (`source.1` 2-byte aligned) against `vertices` into `out` (`12 * ceil(triangles / 2)` bytes).
    pub(crate) fn rt_plain_indices16(&mut self, source: (Handle, u64), out: (Handle, u64), triangles: u32, vertices: u32, unmapped: Handle) {
        self.rt_decode(RtPass::PlainIndices16, source, out, triangles, 0, vertices, unmapped);
    }

    /// Emits `K_RT_DECODE` `kind=4` (`RtPass::PlainIndices32`) to clamp `triangles` plain `R32_UINT`
    /// triangles (`source.1` 4-byte aligned) against `vertices` into `out` (`12 * triangles` bytes).
    pub(crate) fn rt_plain_indices32(&mut self, source: (Handle, u64), out: (Handle, u64), triangles: u32, vertices: u32, unmapped: Handle) {
        self.rt_decode(RtPass::PlainIndices32, source, out, triangles, 0, vertices, unmapped);
    }

    /// Copies Metal structure `from` into `to`: a clone (`to` of `from`'s size or more), or compacted
    /// (`to` of the compacted size [`Stream::rt_size`] gave, or more).
    pub(crate) fn rt_copy(&mut self, to: Handle, from: Handle, compact: bool) {
        self.push(Kind::RtCopy, &[to, from, u64::from(compact)]);
    }

    /// Writes the compacted size of `structure`, built earlier on this list or before, as a dword
    /// at `at` (a layer buffer, an offset on 4 bytes).
    pub(crate) fn rt_size(&mut self, structure: Handle, at: (Handle, u64)) {
        self.push(Kind::RtSize, &[structure, at.0, at.1]);
    }

    /// Emits `K_RT_DIAG` (`Kind::RtDiag = 36`, 14 words = 1 header + 13 operands) for
    /// `WINMAC_METAL_RT_DIAG=1` count-only GPU RT geometry auditing (zero geometry mutation).
    /// Caller fixes up title addresses via `fix_place(0, 1, vb_va, vb_len)` and optionally
    /// `fix_place(5, 6, ib_va, ib_len)` when `ib.0 != 0`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn rt_diag(
        &mut self,
        vb: (Handle, u64),
        vb_stride: u32,
        vb_fmt: u32,
        vertices: u32,
        ib: (Handle, u64),
        ib_kind: u32,
        triangles: u32,
        ring: (Handle, u64),
        meta_flags: u32,
        unmapped: Handle,
    ) {
        self.push(
            Kind::RtDiag,
            &[
                vb.0,
                vb.1,
                u64::from(vb_stride),
                u64::from(vb_fmt),
                u64::from(vertices),
                ib.0,
                ib.1,
                u64::from(ib_kind),
                u64::from(triangles),
                ring.0,
                ring.1,
                u64::from(meta_flags),
                unmapped,
            ],
        );
    }

    /// Copies the positions of the triangles of one geometry of a bottom level (`geometry`, its words as
    /// [`Stream::build_bottom`] takes them: operands [`RT_POSITIONS_HEAD`] on, for [`Stream::fix_place`]) into its
    /// copy in the positions' pool: `pool` is the pool's buffer and the copy's offset, `header` the bytes of the
    /// copy's header, `first` the geometry's first triangle in the copy, `vertices` its vertices. `unmapped`: as
    /// for [`Stream::build_bottom`]; such a source is read as zeros.
    pub(crate) fn rt_positions(&mut self, pool: (Handle, u64), header: u64, first: u64, vertices: u32, unmapped: Handle, geometry: &RtGeometry) {
        let mut o = Vec::with_capacity(RT_POSITIONS_HEAD + RT_GEOMETRY);
        o.extend([pool.0, pool.1, header, first, u64::from(vertices), unmapped]);
        o.extend_from_slice(geometry);
        self.push(Kind::RtPositions, &o);
    }

    /// Traces top level `top` straight down into the library's view texture of `size` texels:
    /// `view` is the centre's x and y, half the square's side, the z the rays start at, and the
    /// z range the colours' brightness runs over. `counts` (buffer, offset) gets two dwords
    /// added to: the rays that hit, and the sum of the hit instances' user IDs.
    pub(crate) fn rt_view(&mut self, top: Handle, counts: Option<(Handle, u64)>, size: [u32; 2], view: [f32; 6]) {
        let (buffer, offset) = counts.unwrap_or((0, 0));
        self.push(
            Kind::RtView,
            &[
                top,
                buffer,
                offset,
                u64::from(size[0]) | u64::from(size[1]) << 32,
                pair(view[0], view[1]),
                pair(view[2], view[3]),
                pair(view[4], view[5]),
            ],
        );
    }

    /// Copies `arguments` into the stream's bytes without flushing buffered epoch dispatches.
    fn keep_raw(&mut self, arguments: &[u8]) -> usize {
        let at = self.bytes.len();
        self.last_kept = at;
        let units = arguments.len().div_ceil(16);
        self.bytes.reserve(units);
        // SAFETY: `reserve` provides `units * 16` spare bytes. The copy and
        // zero padding initialize all of them before `set_len`. The source
        // cannot alias this exclusively borrowed vector, and every bit
        // pattern is valid for `u128`.
        unsafe {
            let dst = self.bytes.spare_capacity_mut().as_mut_ptr().cast::<u8>();
            std::ptr::copy_nonoverlapping(arguments.as_ptr(), dst, arguments.len());
            let padding = units * 16 - arguments.len();
            if padding != 0 {
                dst.add(arguments.len()).write_bytes(0, padding);
            }
            self.bytes.set_len(at + units);
        }
        at
    }

    /// Copies `arguments` into the stream's bytes; their place, for a patch.
    /// Flushes any buffered early-compute epoch first so callers computing
    /// `self.words.len() + offset` for `self.patches` always see post-flush offsets.
    fn keep(&mut self, arguments: &[u8]) -> usize {
        self.flush_epoch_dispatches();
        self.keep_raw(arguments)
    }

    fn push_dispatch_raw(
        &mut self,
        pipeline: Handle,
        threads: [u64; 3],
        heaps: (Handle, Handle),
        arguments: &[u8],
        groups: [u32; 3],
    ) {
        let at = self.keep_raw(arguments);
        self.patches.push((self.words.len() + 4, at));
        self.push_raw(
            Kind::Dispatch,
            &[
                pipeline,
                heaps.0,
                heaps.1,
                0,
                arguments.len() as u64,
                u64::from(groups[0]),
                u64::from(groups[1]),
                u64::from(groups[2]),
                threads[0],
                threads[1],
                threads[2],
            ],
        );
    }

    /// Flushes any buffered whitelisted early-compute dispatches (`WINMAC_M4_EARLY_COMPUTE_OPT=2`),
    /// stably bucket-sorting them by pipeline handle (preserving first-seen pipeline order
    /// and exact intra-pipeline dispatch order) before encoding into `self.words`.
    fn flush_epoch_dispatches(&mut self) {
        if self.epoch_dispatches.is_empty() {
            return;
        }
        let epoch = std::mem::take(&mut self.epoch_dispatches);
        let total = epoch.len();
        if total <= 1 {
            for rec in epoch {
                self.push_dispatch_raw(rec.pipeline, rec.threads, rec.heaps, &rec.arguments, rec.groups);
                self.fix_bytes_raw(&rec.fixes);
            }
            return;
        }
        let mut order: Vec<Handle> = Vec::new();
        for rec in &epoch {
            if !order.contains(&rec.pipeline) {
                order.push(rec.pipeline);
            }
        }
        if order.len() == 1 {
            for rec in epoch {
                self.push_dispatch_raw(rec.pipeline, rec.threads, rec.heaps, &rec.arguments, rec.groups);
                self.fix_bytes_raw(&rec.fixes);
            }
            return;
        }
        let mut reordered = false;
        let mut buckets: Vec<Vec<EpochDispatch>> = (0..order.len()).map(|_| Vec::new()).collect();
        let mut last_bucket: Option<usize> = None;
        for rec in epoch {
            let idx = order.iter().position(|&h| h == rec.pipeline).unwrap();
            if let Some(prev) = last_bucket
                && idx < prev
            {
                reordered = true;
            }
            last_bucket = Some(idx);
            buckets[idx].push(rec);
        }
        if reordered {
            EARLY_REORDERED_EPOCHS.fetch_add(1, Ordering::Relaxed);
            EARLY_SORTED_DISPATCHES.fetch_add(total as u64, Ordering::Relaxed);
        }
        for bucket in buckets {
            for rec in bucket {
                self.push_dispatch_raw(rec.pipeline, rec.threads, rec.heaps, &rec.arguments, rec.groups);
                self.fix_bytes_raw(&rec.fixes);
            }
        }
    }

    /// A compute dispatch of `pipeline` (its thread-group size `threads`)
    /// with the heaps bound at buffers 0 and 1 and `arguments` at 2.
    pub(crate) fn dispatch(
        &mut self,
        pipeline: Handle,
        threads: [u64; 3],
        heaps: (Handle, Handle),
        arguments: &[u8],
        groups: [u32; 3],
    ) {
        self.flush_epoch_dispatches();
        self.push_dispatch_raw(pipeline, threads, heaps, arguments, groups);
    }

    /// Whitelisted early-compute dispatch (`WINMAC_M4_EARLY_COMPUTE_OPT`):
    /// when `no_auto_barrier` is true, sets [`Self::DISPATCH_NO_AUTO_BARRIER`] on
    /// operand 10 (`threads[2]`); when `sort_epoch` is also true (`=2`), buffers
    /// the dispatch until the next barrier or non-buffered command so consecutive
    /// independent early-compute dispatches are stably bucket-sorted by pipeline.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dispatch_early(
        &mut self,
        pipeline: Handle,
        threads: [u64; 3],
        heaps: (Handle, Handle),
        arguments: &[u8],
        groups: [u32; 3],
        no_auto_barrier: bool,
        sort_epoch: bool,
    ) {
        let mut tagged_threads = threads;
        if no_auto_barrier {
            tagged_threads[2] |= Self::DISPATCH_NO_AUTO_BARRIER;
        }
        if no_auto_barrier && sort_epoch {
            self.last_barrier = false;
            self.epoch_dispatches.push(EpochDispatch {
                pipeline,
                threads: tagged_threads,
                heaps,
                arguments: arguments.to_vec(),
                groups,
                fixes: Vec::new(),
            });
        } else {
            self.flush_epoch_dispatches();
            self.push_dispatch_raw(pipeline, tagged_threads, heaps, arguments, groups);
        }
    }

    #[inline]
    fn merge_barrier_diag(a: u64, b: u64) -> u64 {
        let ta = a >> Self::BARRIER_DIAG_SHIFT;
        let tb = b >> Self::BARRIER_DIAG_SHIFT;
        if ta == 0 && tb == 0 {
            return 0;
        }
        let oa = ta & 0x7;
        let ob = tb & 0x7;
        let orig = if oa == ob { oa } else { 7 }; // 7 = MERGED_MULTI
        let flags_or = (ta | tb) & !0x17u64; // bits 3, 5, 6, 7..27 OR-ed
        let b35_and = (ta & tb) & (1u64 << 4); // bit 4 (b35_cand) AND-ed!
        (orig | flags_or | b35_and) << Self::BARRIER_DIAG_SHIFT
    }

    /// Emits a `Kind::Barrier` command with optional 28-bit diagnostic tag in bits `36..=63`
    /// (`WINMAC_M4_CLAMP_HOIST_DIAG=1`; `diag_tag == 0` produces bit-identical legacy words).
    pub(crate) fn barrier_with_diag(&mut self, frag_only: bool, diag_tag: u64) {
        let near = given::on().then(given::changed).filter(|_| given::none());
        if given::on() {
            given::count_ours(near.is_some());
        }
        self.barrier_about(frag_only, diag_tag, None, near);
    }

    /// [`Self::barrier_with_diag`] for a barrier of the title's that names what it is about. `narrow`: all of it has one GPU
    /// address ([`Self::BARRIER_NARROW`]); `near`: none of it needs the option by [`given`] ([`Self::NEAR`]); each with what
    /// [`super::one_address::changed`] or [`given::changed`] said before it was looked up. Two barriers that become one have a bit
    /// only if both had it.
    pub(crate) fn barrier_about(&mut self, frag_only: bool, diag_tag: u64, narrow: Option<u64>, near: Option<u64>) {
        self.flush_epoch_dispatches();
        let had = if self.last_barrier { self.words.last().copied() } else { None };
        let had_near = given::on() && had.is_none_or(|w| w & Self::NEAR != 0);
        if given::on()
            && had.is_some()
            && let Some(last) = self.words.last_mut()
        {
            *last &= !Self::NEAR;
        }
        self.barrier_put(frag_only, diag_tag);
        if let Some(since) = narrow.filter(|_| had.is_none_or(|w| w & Self::BARRIER_NARROW != 0))
            && let Some(last) = self.words.last_mut()
        {
            *last |= Self::BARRIER_NARROW;
            self.narrow_since = Some(self.narrow_since.map_or(since, |s| s.min(since)));
        }
        if let Some(since) = near.filter(|_| had_near) {
            let near = self.near(since);
            if let Some(last) = self.words.last_mut() {
                *last |= near;
            }
        }
    }

    /// The word of a barrier between two lists: it is about everything. `since`: [`Self::near_since`] of what it is put into.
    pub(crate) fn border(since: &mut Option<u64>) -> u64 {
        if !given::on() {
            return Self::BARRIER_WORD;
        }
        let now = given::changed();
        let near = given::none();
        given::count_ours(near);
        if !near {
            return Self::BARRIER_WORD;
        }
        *since = Some(since.map_or(now, |s| s.min(now)));
        Self::BARRIER_WORD | Self::NEAR
    }

    /// The GPU addresses of the title's memory in its argument bytes, or in `resolved` ([`Self::resolved`]) if they are there now.
    pub(crate) fn addresses<'a>(&'a self, resolved: Option<&'a [u128]>) -> impl Iterator<Item = u64> + 'a {
        let bytes = resolved.unwrap_or(&self.bytes);
        self.fixups.iter().filter_map(move |f| match f.fix {
            Fix::Bytes { unit, byte } => {
                let at = unit * 16 + byte;
                let half = |k: usize| u64::from((bytes[(at + 4 * k) / 16] >> ((at + 4 * k) % 16 * 8)) as u32);
                Some(half(0) | half(1) << 32)
            }
            _ => None,
        })
    }

    /// A barrier of this library's about work of its own, on textures and on buffers the title does not see.
    pub(crate) fn barrier_own(&mut self) {
        let near = given::on().then(given::changed);
        self.barrier_about(false, 0, None, near);
    }

    fn barrier_put(&mut self, frag_only: bool, diag_tag: u64) {
        let diag_bits = (diag_tag << Self::BARRIER_DIAG_SHIFT) & Self::BARRIER_DIAG_MASK;
        if self.last_barrier {
            if let Some(last) = self.words.last_mut() {
                let base = *last & !Self::BARRIER_DIAG_MASK & !Self::BARRIER_NARROW;
                let merged_diag = if diag_bits != 0 || (*last & Self::BARRIER_DIAG_MASK) != 0 {
                    Self::merge_barrier_diag(*last, diag_bits)
                } else {
                    0
                };
                // Full barrier upgrades frag-only in-place; frag-only never downgrades full.
                let new_base = if !frag_only && base == Self::BARRIER_FRAG_WORD {
                    Self::BARRIER_WORD
                } else {
                    base
                };
                *last = new_base | merged_diag;
            }
        } else {
            self.last_barrier = true;
            self.last_op = self.words.len() + 1;
            let base = if frag_only { Self::BARRIER_FRAG_WORD } else { Self::BARRIER_WORD };
            self.words.push(base | diag_bits);
            self.commands += 1;
        }
    }

    pub(crate) fn barrier(&mut self) {
        self.barrier_with_diag(false, 0);
    }

    /// [`Self::barrier_about`] for a barrier all of whose resources have one GPU address.
    #[cfg(test)]
    pub(crate) fn barrier_narrow(&mut self, frag_only: bool, diag_tag: u64, since: u64) {
        self.barrier_about(frag_only, diag_tag, Some(since), None);
    }

    /// Since when what its commands say with [`Self::NEAR`] is known to be right; none: none says it.
    pub(crate) fn near_since(&self) -> Option<u64> {
        self.near_since
    }

    /// [`Self::near_since`] for a list that is submitted as it was recorded, maybe long ago and again and again: something clashes since,
    /// but none of its commands names such bytes, and no program may write them. Then it is right as of now. (Its barriers are not asked
    /// about by name. One that names such bytes has the option if it is recorded now, but does not need it: the command that writes
    /// them has it before it and behind it, and by that a barrier about everything goes without it as well.)
    pub(crate) fn near_stands(&self) -> Option<u64> {
        let since = self.near_since?.max(self.near_asked.load(Ordering::Relaxed));
        let stands = given::stands(since, &self.near_given);
        self.near_asked.store(stands, Ordering::Relaxed);
        Some(stands)
    }

    /// Since when its barriers with [`Self::BARRIER_NARROW`] are known to be right; none: it has none.
    pub(crate) fn narrow_since(&self) -> Option<u64> {
        self.narrow_since
    }

    /// Emits a fragment-only barrier (`BARRIER_FRAG_WORD`, bit 32 = 1) when D3D12
    /// `SyncAfter` excludes all vertex/mesh/index/indirect/all stages. If a barrier is
    /// already queued at the tail of the stream, keeps it as-is (never downgrades a full barrier).
    pub(crate) fn barrier_frag_only(&mut self) {
        self.barrier_with_diag(true, 0);
    }

    pub(crate) fn copy(&mut self, from: (Handle, u64), to: (Handle, u64), bytes: u64) {
        self.push(Kind::Copy, &[from.0, from.1, to.0, to.1, bytes]);
    }

    /// ExecuteIndirect of one argument: `records` records `stride` bytes
    /// apart at `at` (buffer, offset), or as many of them as the count word
    /// at `count` says; the library clamps them on the GPU before they run
    /// (`widest`: the most groups in x a dispatch runs).
    pub(crate) fn indirect(
        &mut self,
        what: Indirect<'_>,
        at: (Handle, u64),
        stride: u32,
        records: u32,
        count: Option<(Handle, u64)>,
        widest: u32,
    ) {
        let (kind, rest) = match what {
            Indirect::Draw { primitive } => (0, [primitive, 0, 0, 0, 0, 0, 0, 0]),
            Indirect::Indexed { primitive, wide, index } => (1, [primitive, u64::from(wide), index.0, index.1, 0, 0, 0, 0]),
            Indirect::Dispatch { pipeline, threads, heaps, arguments } => {
                let keep = self.keep(arguments);
                // The arguments' address: operand 11, after the header.
                self.patches.push((self.words.len() + 12, keep));
                (2, [pipeline, heaps.0, heaps.1, 0, arguments.len() as u64, threads[0], threads[1], threads[2]])
            }
            Indirect::Mesh { threads } => (3, [threads[0], threads[1], threads[2], 0, 0, 0, 0, 0]),
            Indirect::Geometry { sizes, indices } => match indices {
                None => (4, [sizes[0], sizes[1], sizes[2], 0, 0, 0, 0, 0]),
                Some(i) => (5, [sizes[0], sizes[1], sizes[2], if i.wide { 2 } else { 1 }, i.address, 0, 0, 0]),
            },
            Indirect::RectDirectDraw { primitive } => (6, [primitive, 0, 0, 0, 0, 0, 0, 0]),
        };
        let (count, count_at) = count.unwrap_or((0, 0));
        let words = [
            kind,
            at.0,
            at.1,
            u64::from(stride),
            u64::from(records),
            count,
            count_at,
            u64::from(widest),
            rest[0],
            rest[1],
            rest[2],
            rest[3],
            rest[4],
            rest[5],
            rest[6],
            rest[7],
        ];
        self.push(Kind::Indirect, &words);
    }

    /// Binds vertex buffers for a pipeline with an input layout: per title
    /// slot, the buffer, offset and stride.
    pub(crate) fn vertex_buffers(&mut self, buffers: &[(u32, Handle, u64, u32)]) {
        let mut words = [0u64; 1 + 4 * 16];
        let n = buffers.len().min(16);
        words[0] = n as u64;
        for (i, &(slot, handle, offset, stride)) in buffers[..n].iter().enumerate() {
            let base = 1 + 4 * i;
            words[base] = u64::from(slot);
            words[base + 1] = handle;
            words[base + 2] = offset;
            words[base + 3] = u64::from(stride);
        }
        self.push(Kind::VertexBuffers, &words[..1 + 4 * n]);
    }

    /// Copies `size` texels of `from` (texture, level, slice) at `origin`
    /// into `to` (texture, level, slice) at `at`; same pixel format.
    pub(crate) fn copy_texture(&mut self, from: (Handle, u32, u32), origin: [u32; 3], size: [u32; 3], to: (Handle, u32, u32), at: [u32; 3]) {
        let w = |v: u32| u64::from(v);
        self.push(
            Kind::CopyTexture,
            &[
                from.0,
                w(from.2),
                w(from.1),
                w(origin[0]),
                w(origin[1]),
                w(origin[2]),
                w(size[0]),
                w(size[1]),
                w(size[2]),
                to.0,
                w(to.2),
                w(to.1),
                w(at[0]),
                w(at[1]),
                w(at[2]),
            ],
        );
    }

    pub(crate) fn fill(&mut self, buffer: Handle, offset: u64, bytes: u64, value: u8) {
        self.push(Kind::Fill, &[buffer, offset, bytes, u64::from(value)]);
    }

    /// Begins a render pass on up to 8 colour targets (their clear colours
    /// beside them), a depth and a stencil target; `size` and `samples` (and
    /// `layers`) matter when it has no target. Returns the word index of operand 0
    /// (`color[0].texture`), so color `i`'s actions word is `base + 5 * i + 2`,
    /// depth's is `base + 42`, and stencil's is `base + 46`.
    pub(crate) fn pass(
        &mut self,
        colors: &[(Attachment, [f32; 4])],
        depth: Option<(Attachment, f32)>,
        stencil: Option<(Attachment, u8)>,
        size: (u32, u32),
        samples: u32,
        layers: u32,
    ) -> usize {
        let mut o = [0u64; 52];
        for (i, (a, c)) in colors.iter().take(8).enumerate() {
            o[5 * i..5 * i + 5].copy_from_slice(&[a.texture, a.place(), a.actions(), pair(c[0], c[1]), pair(c[2], c[3])]);
        }
        if let Some((a, clear)) = depth {
            o[40..44].copy_from_slice(&[a.texture, a.place(), a.actions(), u64::from(clear.to_bits())]);
        }
        if let Some((a, clear)) = stencil {
            o[44..48].copy_from_slice(&[a.texture, a.place(), a.actions(), u64::from(clear)]);
        }
        o[48..52].copy_from_slice(&[u64::from(size.0), u64::from(size.1), u64::from(samples), u64::from(layers)]);
        self.push(Kind::Pass, &o);
        self.open_pass = Some(self.last_op - 1);
        self.last_op
    }

    /// Retroactively flips an attachment's store action in an already-recorded `K_PASS`
    /// command from `MTLStoreActionStore` (0) to `MTLStoreActionDontCare` (1).
    /// Returns `true` if the bit transitioned from 0 to 1.
    pub(crate) fn set_pass_store_dont_care(&mut self, action_word_idx: usize) -> bool {
        if let Some(word) = self.words.get_mut(action_word_idx)
            && (*word & (1u64 << 8)) == 0
        {
            *word |= 1u64 << 8;
            return true;
        }
        false
    }

    pub(crate) fn end_pass(&mut self) {
        self.push(Kind::EndPass, &[]);
        self.open_pass = None;
    }

    pub(crate) fn render_pipeline(&mut self, pipeline: Handle, depth_stencil: Handle) {
        self.push(Kind::RenderPipeline, &[pipeline, depth_stencil]);
    }

    /// Cull (`MTLCullMode`), winding (`MTLWinding`), fill
    /// (`MTLTriangleFillMode`), depth bias, slope and clamp, depth clip
    /// (`MTLDepthClipMode`).
    pub(crate) fn raster(&mut self, cull: u64, winding: u64, fill: u64, bias: [f32; 3], clip: u64) {
        let b = bias.map(|f| u64::from(f.to_bits()));
        self.push(Kind::Raster, &[cull, winding, fill, b[0], b[1], b[2], clip]);
    }

    /// Viewports: x, y, width, height, near, far each.
    pub(crate) fn viewports(&mut self, viewports: &[[f32; 6]]) {
        fn misc_diag_fast() -> bool {
            static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *ON.get_or_init(|| crate::switch::on("WINMAC_MISC_DIAG_FAST"))
        }
        if misc_diag_fast() && viewports.len() <= 16 {
            let mut o = [0u64; 1 + 3 * 16];
            o[0] = viewports.len() as u64;
            for (i, v) in viewports.iter().enumerate() {
                let base = 1 + 3 * i;
                o[base] = pair(v[0], v[1]);
                o[base + 1] = pair(v[2], v[3]);
                o[base + 2] = pair(v[4], v[5]);
            }
            self.push(Kind::Viewports, &o[..1 + 3 * viewports.len()]);
            return;
        }
        let mut o = vec![viewports.len() as u64];
        for v in viewports {
            o.extend([pair(v[0], v[1]), pair(v[2], v[3]), pair(v[4], v[5])]);
        }
        self.push(Kind::Viewports, &o);
    }

    /// Scissor rectangles: x, y, width, height each.
    pub(crate) fn scissors(&mut self, rects: &[[u32; 4]]) {
        fn misc_diag_fast() -> bool {
            static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *ON.get_or_init(|| crate::switch::on("WINMAC_MISC_DIAG_FAST"))
        }
        if misc_diag_fast() && rects.len() <= 16 {
            let mut o = [0u64; 1 + 2 * 16];
            o[0] = rects.len() as u64;
            for (i, r) in rects.iter().enumerate() {
                let base = 1 + 2 * i;
                o[base] = u64::from(r[0]) | u64::from(r[1]) << 32;
                o[base + 1] = u64::from(r[2]) | u64::from(r[3]) << 32;
            }
            self.push(Kind::Scissors, &o[..1 + 2 * rects.len()]);
            return;
        }
        let mut o = vec![rects.len() as u64];
        for r in rects {
            o.extend([u64::from(r[0]) | u64::from(r[1]) << 32, u64::from(r[2]) | u64::from(r[3]) << 32]);
        }
        self.push(Kind::Scissors, &o);
    }

    pub(crate) fn blend_color(&mut self, c: [f32; 4]) {
        self.push(Kind::BlendColor, &[pair(c[0], c[1]), pair(c[2], c[3])]);
    }

    pub(crate) fn stencil_ref(&mut self, front: u32, back: u32) {
        self.push(Kind::StencilRef, &[u64::from(front), u64::from(back)]);
    }

    /// Commits the command buffer here ([`Kind::Drain`]); `wait`: and waits for the GPU to run it.
    pub(crate) fn drain(&mut self, wait: bool) {
        self.push(Kind::Drain, &[u64::from(wait)]);
    }

    /// Frame generation keeps `picture` as the commands before left it ([`Kind::KeepWorld`]). Outside a render pass.
    pub(crate) fn keep_world(&mut self, picture: Handle) {
        self.push(Kind::KeepWorld, &[picture]);
    }

    /// `WINMAC_WIRE_OVERLAY`: darkens `dst` (an upscaler's output, float or RGB9E5 packed in R32Uint)
    /// toward `color` (linear) by the `R16Float` coverage in `coverage` times `gain`, over `size`.
    /// Outside a render pass.
    pub(crate) fn wire_resolve(&mut self, coverage: Handle, dst: Handle, size: [u32; 2], gain: f32, color: [f32; 3]) {
        self.push(
            Kind::WireResolve,
            &[
                coverage,
                dst,
                u64::from(size[0]) | u64::from(size[1]) << 32,
                pair(gain, 0.0),
                pair(color[0], color[1]),
                pair(color[2], 0.0),
            ],
        );
    }

    /// The render pass that began last ([`Stream::pass`] gave `pass`) counts samples for [`Stream::wire_count`].
    pub(crate) fn pass_sees(&mut self, pass: usize) {
        self.words[pass + 2] |= 1 << 62; // WIRE_SEES
    }

    /// The render pass that began last ([`Stream::pass`] gave `pass`), with one colour target and several samples a pixel, draws into `tile`, and
    /// that target gets the mean of them when it ends.
    pub(crate) fn pass_draws_into(&mut self, pass: usize, tile: Handle) {
        self.words[pass + 2] |= 1 << 63; // WIRE_TILE
        self.words[pass + 6] = tile;
    }

    /// `WINMAC_WIRE_GUARD`: the draws that follow in this pass are wire `which`'s, and their samples are counted.
    pub(crate) fn wire_count(&mut self, which: usize) {
        self.push(Kind::WireGuard, &[0, which as u64]);
        self.alone();
    }

    /// Outside of a render pass, behind the one that counted: says how much of each of `wires` is drawn by [`Stream::wire_draw`], all of
    /// it or nothing. Nothing if it covered more than `most[0]` samples, or does not fit any more with those ahead of it into `most[1]`, of
    /// `picture` samples that there are, or if [`Stream::wire_look`] has found something else in one of its notes.
    pub(crate) fn wire_decide(&mut self, wires: &[WireOne], most: [u32; 2], picture: u32) {
        let two = |a: u32, b: u32| u64::from(a) | u64::from(b) << 32;
        let mut o = Vec::with_capacity(3 + 4 * wires.len());
        o.extend([1, two(wires.len() as u32, most[0]), two(most[1], picture)]);
        for w in wires {
            let a = w.asked;
            o.extend([two(a[0], a[1]), two(a[2], a[3]), two(a[4], w.looks.0), two(w.looks.1, 0)]);
        }
        self.push(Kind::WireGuard, &o);
        self.alone();
    }

    /// Outside of a render pass: looks at the entries `slots` of the view heap `heap` and at what is in the constants and buffers they
    /// name. It notes that from note `first` on, or compares it with what is noted there. What a program can read, this reads as well: it is no
    /// more than that, so it comes where the program may run.
    pub(crate) fn wire_look(&mut self, heap: Handle, first: u32, slots: &[u32], compares: bool) {
        let two = |a: u32, b: u32| u64::from(a) | u64::from(b) << 32;
        let mut o = Vec::with_capacity(4 + slots.len().div_ceil(2));
        o.extend([3, u64::from(compares), heap, two(first, slots.len() as u32)]);
        o.extend(slots.chunks(2).map(|s| two(s[0], s.get(1).copied().unwrap_or(0))));
        self.push(Kind::WireGuard, &o);
    }

    /// The draw that `draw` is ([`Stream::one_draw`]), with the counts that [`Stream::wire_decide`] wrote for wire `which`.
    pub(crate) fn wire_draw(&mut self, which: usize, draw: &Stream) {
        let w = &draw.words;
        let o = match w[0] & 0xffff {
            k if k == Kind::Draw as u64 => [2, which as u64, 0, w[1], 0, 0],
            k if k == Kind::DrawIndexed as u64 => [2, which as u64, 1, w[1] | w[3] << 16, w[4], w[5]],
            _ => [2, which as u64, 3, w[4], w[5], w[6]],
        };
        self.push(Kind::WireGuard, &o);
        self.alone();
        let at = self.last_op;
        self.fixups.extend(draw.fixups.iter().filter(|f| f.fix == Fix::Place { handle: 4, offset: 5 }).map(|f| Fixup {
            fix: Fix::Place { handle: at + 4, offset: at + 5 },
            ..*f
        }));
    }

    /// The counts of the draw that is all this stream holds, as an indirect draw reads them; `None` for anything else, an indirect one
    /// too: the GPU alone knows its counts.
    pub(crate) fn one_draw(&self) -> Option<[u32; 5]> {
        let w = &self.words;
        if self.commands != 1 || !self.patches.is_empty() {
            return None;
        }
        let n = |i: usize| w[i] as u32;
        match w[0] & 0xffff {
            k if k == Kind::Draw as u64 => Some([n(3), n(4), n(2), n(5), 0]),
            k if k == Kind::DrawIndexed as u64 => Some([n(2), n(6), 0, n(7), n(8)]),
            k if k == Kind::DrawMesh as u64 => Some([n(1), n(2), n(3), 0, 0]),
            _ => None,
        }
    }

    /// The last command names nothing but memory of this library's ([`Self::NEAR`]).
    fn alone(&mut self) {
        if given::on() {
            let near = self.near(given::changed());
            self.words[self.last_op - 1] |= near;
        }
    }

    /// `WINMAC_CLOUD_MOTION`: `motion` holds where each point of the title's clouds was in the picture before (parts of the
    /// picture across and down, distance) and `light` what they let through, both at half the size of the picture. They are
    /// copied here, for the next [`Stream::temporal_upscale`]. Outside a render pass.
    pub(crate) fn cloud_motion(&mut self, motion: Handle, light: Handle) {
        self.push(Kind::CloudMotion, &[motion, light]);
    }

    /// `other`'s commands after this stream's, with its argument bytes and title-address fixups.
    pub(crate) fn append(&mut self, other: &Stream) {
        debug_assert!(other.epoch_dispatches.is_empty());
        self.flush_epoch_dispatches();
        let (w, u) = (self.words.len(), self.bytes.len());
        self.notes.extend(other.notes.iter().map(|&note| match note {
            Note::Free { word, what } => Note::Free { word: word + w, what },
            answer => answer,
        }));
        if other.commands == 0 {
            return;
        }
        self.open_pass = other.open_pass.map(|p| p + w).or(self.open_pass);
        self.words.extend_from_slice(&other.words);
        self.bytes.extend_from_slice(&other.bytes);
        self.patches.extend(other.patches.iter().map(|&(word, at)| (word + w, at + u)));
        self.fixups.extend(other.fixups.iter().map(|f| Fixup {
            fix: match f.fix {
                Fix::Place { handle, offset } => Fix::Place { handle: handle + w, offset: offset + w },
                Fix::Counts { handle, offset } => Fix::Counts { handle: handle + w, offset: offset + w },
                Fix::Gpu { word } => Fix::Gpu { word: word + w },
                Fix::Bytes { unit, byte } => Fix::Bytes { unit: unit + u, byte },
                Fix::PairIndex { unit, byte, first, uav } => Fix::PairIndex { unit: unit + u, byte, first, uav },
                Fix::WrapOffset { unit, byte } => Fix::WrapOffset { unit: unit + u, byte },
            },
            ..*f
        }));
        self.commands += other.commands;
        self.last_op = other.last_op + w;
        self.last_kept = other.last_kept + u;
        self.last_barrier = other.last_barrier;
        self.narrow_since = self.narrow_since.into_iter().chain(other.narrow_since).min();
        self.near_since = self.near_since.into_iter().chain(other.near_since).min();
        self.near_given.extend_from_slice(&other.near_given);
    }

    /// The last command writes an answer to title address `at` ([`super::answers`]).
    pub(crate) fn note_answer(&mut self, at: u64) {
        if super::answers::on() {
            self.notes.push(Note::Answer { at });
        }
    }

    /// A barrier of the title lets programs or draws at `what` from here on: from the barrier the stream ends with, or from
    /// its end. In a render pass from the pass on, since nothing can wait inside one.
    pub(crate) fn note_free(&mut self, what: Freed) {
        if !super::answers::on() {
            return;
        }
        let end = self.words.len() - usize::from(self.last_barrier);
        let note = Note::Free { word: self.open_pass.unwrap_or(end), what };
        if self.notes.last() != Some(&note) {
            self.notes.push(note);
        }
    }

    pub(super) fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// Whether a command of it writes an answer.
    pub(super) fn has_answer(&self) -> bool {
        self.notes.iter().any(|note| matches!(note, Note::Answer { .. }))
    }

    /// The argument bytes, to keep alive while the sealed words that point into them are in use.
    pub(crate) fn into_bytes(self) -> Vec<u128> {
        self.bytes
    }

    /// One stage's root arguments (at buffer 2) and heaps (at 0 and 1).
    pub(crate) fn args(&mut self, stage: RenderStage, heaps: (Handle, Handle), arguments: &[u8]) {
        let at = self.keep(arguments);
        self.patches.push((self.words.len() + 2, at));
        self.push(Kind::Args, &[stage as u64, 0, arguments.len() as u64, heaps.0, heaps.1]);
    }

    /// Non-indexed draw: `MTLPrimitiveType`, first vertex, vertices,
    /// instances, first instance.
    pub(crate) fn draw(&mut self, primitive: u64, start: u32, count: u32, instances: u32, base_instance: u32) {
        self.push(
            Kind::Draw,
            &[primitive, u64::from(start), u64::from(count), u64::from(instances), u64::from(base_instance)],
        );
    }

    /// Indexed draw from `index` (buffer, byte offset), 32-bit indices when
    /// `wide`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_indexed(
        &mut self,
        primitive: u64,
        count: u32,
        wide: bool,
        index: (Handle, u64),
        instances: u32,
        base_vertex: i32,
        base_instance: u32,
    ) {
        self.push(
            Kind::DrawIndexed,
            &[
                primitive,
                u64::from(count),
                u64::from(wide),
                index.0,
                index.1,
                u64::from(instances),
                base_vertex as i64 as u64,
                u64::from(base_instance),
            ],
        );
    }

    /// Mesh thread groups, each of `threads` (the program's group size).
    /// A triangle-list draw through a geometry pipeline with `sizes`:
    /// `count` vertices (or indices) per instance from `first`; indexed
    /// draws add `base_vertex`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_geometry(
        &mut self,
        sizes: GeometrySizes,
        indices: Option<GeometryIndices>,
        count: u32,
        instances: u32,
        first: u32,
        base_vertex: i32,
        base_instance: u32,
    ) {
        let (kind, address) = indices.map_or((0, 0), |i| (if i.wide { 2 } else { 1 }, i.address));
        self.push(
            Kind::DrawGeometry,
            &[
                kind,
                address,
                u64::from(count),
                u64::from(instances),
                u64::from(first),
                base_vertex as i64 as u64,
                u64::from(base_instance),
                sizes[0],
                sizes[1],
                sizes[2],
            ],
        );
    }

    pub(crate) fn draw_mesh(&mut self, groups: [u32; 3], threads: [u64; 3]) {
        self.push(
            Kind::DrawMesh,
            &[u64::from(groups[0]), u64::from(groups[1]), u64::from(groups[2]), threads[0], threads[1], threads[2]],
        );
    }

    /// Converts/copies between a 2D depth/stencil view and its compute-writable twin.
    /// `mode`: 0 u16->depth, 1 depth->u16, 2 u32->depth, 3 depth->u32, 4 u8->stencil, 5 stencil->u8.
    pub(crate) fn sync_depth(&mut self, mode: u64, src: Handle, dst: Handle, width: u32, height: u32) {
        self.push(Kind::SyncDepth, &[mode, src, dst, u64::from(width), u64::from(height)]);
    }

    /// Dispatches one `WINMAC_AMBIENT=estimate` pass (`pass`: 0 keep, 1 mean,
    /// 2 place, 3 gather, 4 raise, 5 air, 6 hold) with constants bytes copied into
    /// the stream.
    pub(crate) fn ambient(&mut self, pass: u64, uav: Handle, srv: Handle, sky: Handle, groups: [u32; 3], constants: &[u8]) {
        let at = self.keep(constants);
        // Header + pass(1) + uav(2) + srv(3) + sky(4) + gx(5) + gy(6) + gz(7) + const_ptr(8) + const_len(9)
        self.patches.push((self.words.len() + 8, at));
        self.push(
            Kind::Ambient,
            &[
                pass,
                uav,
                srv,
                sky,
                u64::from(groups[0]),
                u64::from(groups[1]),
                u64::from(groups[2]),
                0,
                constants.len() as u64,
            ],
        );
    }

    /// Clears a UAV buffer (`mode == 0`) or writable texture view (`mode 1..=9`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn clear_uav(&mut self, mode: u64, handle: Handle, p2: u64, p3: u64, p4: u64, values: [u32; 4]) {
        self.push(
            Kind::ClearUav,
            &[
                mode,
                handle,
                p2,
                p3,
                p4,
                u64::from(values[0]) | (u64::from(values[1]) << 32),
                u64::from(values[2]) | (u64::from(values[3]) << 32),
            ],
        );
    }

    /// Schedules GPU-side rectangle-list vertex expansion before the open pass
    /// for the immediately following indirect draw (indexed or non-indexed), and
    /// binds the expanded vertex buffer at `slot` during the pass.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn expand_rects_indirect(
        &mut self,
        slot: u32,
        src_buf: Handle,
        src_off: u64,
        stride: u32,
        src_verts: u32,
        max_rects: u32,
        index: Option<(Handle, u64, bool)>,
        elems: &[u64],
    ) {
        let n = elems.len().min(16);
        let mut words = [0u64; 8 + 16];
        let (idx_buf, idx_off, flags) = match index {
            Some((h, off, wide)) => (h, off, (1u64 << 33) | (u64::from(wide) << 32)),
            None => (0, 0, 0),
        };
        words[0] = u64::from(slot) | flags;
        words[1] = src_buf;
        words[2] = src_off;
        words[3] = u64::from(stride) | (u64::from(src_verts) << 32);
        words[4] = u64::from(max_rects);
        words[5] = n as u64;
        words[6] = idx_buf;
        words[7] = idx_off;
        words[8..8 + n].copy_from_slice(&elems[..n]);
        self.push(Kind::ExpandRectsIndirect, &words[..8 + n]);
    }

    /// Copies rows from `buffer` at `offset` (`row` bytes apart, `image`
    /// bytes per depth slice) into `size` texels of `texture`'s level and
    /// slice at `origin`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn upload(
        &mut self,
        buffer: Handle,
        offset: u64,
        row: u64,
        image: u64,
        texture: Handle,
        level: u32,
        slice: u32,
        origin: [u32; 3],
        size: [u32; 3],
    ) {
        let o = origin.map(u64::from);
        let n = size.map(u64::from);
        self.push(
            Kind::Upload,
            &[buffer, offset, row, image, texture, u64::from(level), u64::from(slice), o[0], o[1], o[2], n[0], n[1], n[2]],
        );
    }

    /// Copies `size` texels of `texture`'s level and slice at `origin` into
    /// `buffer` at `offset`, `row` bytes apart (`image` per depth slice).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn download(
        &mut self,
        texture: Handle,
        level: u32,
        slice: u32,
        origin: [u32; 3],
        size: [u32; 3],
        buffer: Handle,
        offset: u64,
        row: u64,
        image: u64,
    ) {
        let o = origin.map(u64::from);
        let n = size.map(u64::from);
        self.push(
            Kind::Download,
            &[texture, u64::from(level), u64::from(slice), o[0], o[1], o[2], n[0], n[1], n[2], buffer, offset, row, image],
        );
    }

    /// Commands recorded.
    #[cfg(test)]
    pub(crate) fn commands(&self) -> usize {
        self.commands + self.epoch_dispatches.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.commands == 0 && self.epoch_dispatches.is_empty()
    }

    /// The last command's operands `handle` and `offset` (a buffer and an
    /// offset in it) hold where title address `va` (`len` bytes) is: at the GPU address `gpu`, given for `what`.
    pub(crate) fn fix_place_for(&mut self, handle: usize, offset: usize, va: u64, len: u64, gpu: u64, what: Use) {
        self.gives(gpu, len, what);
        let fix = Fix::Place { handle: self.last_op + handle, offset: self.last_op + offset };
        self.fixups.push(Fixup { va, len, fix, what });
    }

    /// [`Stream::fix_place_for`] where neither matters.
    #[cfg(test)]
    pub(crate) fn fix_place(&mut self, handle: usize, offset: usize, va: u64, len: u64) {
        self.fix_place_for(handle, offset, va, len, 0, Use::Any);
    }

    /// [`Stream::fix_place_for`] for the counts of an indirect call ([`Fix::Counts`]).
    pub(crate) fn fix_counts(&mut self, handle: usize, offset: usize, va: u64, len: u64, gpu: u64) {
        self.gives(gpu, len, Use::Counts);
        let fix = Fix::Counts { handle: self.last_op + handle, offset: self.last_op + offset };
        self.fixups.push(Fixup { va, len, fix, what: Use::Counts });
    }

    /// The last command's operand `operand` holds title address `va`'s GPU
    /// address.
    pub(crate) fn fix_gpu(&mut self, operand: usize, va: u64, len: u64, what: Use) {
        self.gives(self.words[self.last_op + operand], len, what);
        self.fixups.push(Fixup { va, len, fix: Fix::Gpu { word: self.last_op + operand }, what });
    }

    fn fix_bytes_raw(&mut self, fixes: &[ArgFix]) {
        let unit = self.last_kept;
        for &f in fixes {
            let (va, len, fix, what) = match f {
                ArgFix::Gpu { byte, va, len, uav } => (va, len, Fix::Bytes { unit, byte }, Use::root(uav)),
                // (Whoever writes the index of a pair has the place in hand, and marks it.)
                ArgFix::PairIndex { byte, va, first, uav } => (va, 1, Fix::PairIndex { unit, byte, first, uav }, Use::root(uav)),
                ArgFix::WrapOffset { byte, va } => (va, 1, Fix::WrapOffset { unit, byte }, Use::Root),
            };
            if given::on()
                && let Fix::Bytes { unit, byte } = fix
            {
                // SAFETY: inside the unit run the command kept (8 bytes at a root parameter's offset).
                let gpu = unsafe { self.bytes.as_ptr().cast::<u8>().add(unit * 16 + byte).cast::<u64>().read_unaligned() };
                super::memory::mark_root_address(va, gpu, len, what);
            }
            self.fixups.push(Fixup { va, len, fix, what });
        }
    }

    /// The last command's argument bytes hold these title-address fixups.
    pub(crate) fn fix_bytes(&mut self, fixes: &[ArgFix]) {
        if let Some(last) = self.epoch_dispatches.last_mut() {
            last.fixes.extend_from_slice(fixes);
            return;
        }
        self.fix_bytes_raw(fixes);
    }

    /// The stream as it runs now: when a title address it names resolves
    /// elsewhere than recorded (`resolve`: `(va, len, root_view)` -> buffer,
    /// buffer offset, offset within its wrap/span, GPU address, and page-table
    /// pair id), its words and argument bytes with every one written in, the
    /// argument addresses sealed to those bytes; `None` when nothing moved.
    /// Valid while the returned bytes live.
    pub(crate) fn resolved(&self, resolve: impl Fn(u64, u64, bool) -> Resolved) -> Option<(Vec<u64>, Vec<u128>)> {
        debug_assert!(self.epoch_dispatches.is_empty(), "Stream::resolved called before sealed()");
        if self.fixups.is_empty() {
            return None;
        }
        let mut last_root: Option<(u64, Resolved)> = None;
        let now: Vec<Resolved> = self
            .fixups
            .iter()
            .map(|f| {
                if matches!(f.fix, Fix::PairIndex { .. } | Fix::WrapOffset { .. }) {
                    if let Some((va, res)) = last_root
                        && va == f.va
                    {
                        return res;
                    }
                    let res = resolve(f.va, f.len, true);
                    last_root = Some((f.va, res));
                    res
                } else {
                    resolve(f.va, f.len, false)
                }
            })
            .collect();
        if given::on() {
            for (f, &(.., gpu, _)) in self.fixups.iter().zip(&now) {
                match f.fix {
                    Fix::WrapOffset { .. } => {}
                    Fix::PairIndex { .. } => super::memory::mark_root_view(f.va, gpu, f.what),
                    Fix::Bytes { .. } => super::memory::mark_root_address(f.va, gpu, f.len, f.what),
                    _ => given::mark(gpu, f.len, f.what),
                }
            }
        }
        let moved = self.fixups.iter().zip(&now).any(|(f, &place)| !self.names(f, place));
        if !moved {
            return None;
        }
        let (mut words, mut bytes) = (self.words.clone(), self.bytes.clone());
        for (f, &(handle, offset, wrap_offset, gpu, id)) in self.fixups.iter().zip(&now) {
            match f.fix {
                Fix::Place { handle: h, offset: o } => (words[h], words[o]) = (handle, offset),
                Fix::Counts { handle: h, offset: o } => {
                    (words[h], words[o]) = counts_place(handle, offset, f.len);
                    note_counts(f.va, words[h] != handle);
                }
                Fix::Gpu { word } => words[word] = gpu,
                // SAFETY: inside the unit run the command kept (8 bytes at a root parameter's offset).
                Fix::Bytes { unit, byte } => unsafe {
                    bytes.as_mut_ptr().cast::<u8>().add(unit * 16 + byte).cast::<u64>().write_unaligned(gpu);
                },
                // SAFETY: inside the unit run the command kept (4 bytes at a root constant's offset).
                Fix::PairIndex { unit, byte, first, uav } => unsafe {
                    let value = super::pages::pair_index_of(first, id) + u32::from(uav);
                    bytes.as_mut_ptr().cast::<u8>().add(unit * 16 + byte).cast::<u32>().write_unaligned(value);
                },
                // SAFETY: inside the unit run the command kept (4 bytes at a root constant's offset).
                Fix::WrapOffset { unit, byte } => unsafe {
                    bytes.as_mut_ptr().cast::<u8>().add(unit * 16 + byte).cast::<u32>().write_unaligned(wrap_offset as u32);
                },
            }
        }
        let base = bytes.as_ptr() as u64;
        for &(word, at) in &self.patches {
            words[word] = base + at as u64 * 16;
        }
        // What was said for `WINMAC_M4_VIS_ALIAS=3` was said of the other places.
        if given::on() && !given::no_clash() {
            given::widen_moved(&mut words);
        }
        Some((words, bytes))
    }

    /// Whether what was recorded for `f` is `place`.
    #[inline]
    fn names(&self, f: &Fixup, (handle, offset, wrap_offset, gpu, id): Resolved) -> bool {
        // SAFETY: inside the unit run the command kept (8 bytes at a root parameter's offset, 4 at a root constant's).
        let at = |unit: usize, byte: usize| unsafe { self.bytes.as_ptr().cast::<u8>().add(unit * 16 + byte) };
        match f.fix {
            Fix::Place { handle: h, offset: o } => self.words[h] == handle && self.words[o] == offset,
            Fix::Counts { handle: h, offset: o } => (self.words[h], self.words[o]) == counts_place(handle, offset, f.len),
            Fix::Gpu { word } => self.words[word] == gpu,
            // SAFETY: as above.
            Fix::Bytes { unit, byte } => unsafe { at(unit, byte).cast::<u64>().read_unaligned() == gpu },
            // SAFETY: as above.
            Fix::PairIndex { unit, byte, first, uav } => unsafe {
                at(unit, byte).cast::<u32>().read_unaligned() == super::pages::pair_index_of(first, id) + u32::from(uav)
            },
            // SAFETY: as above.
            Fix::WrapOffset { unit, byte } => unsafe { at(unit, byte).cast::<u32>().read_unaligned() == wrap_offset as u32 },
        }
    }

    /// mac: the first title address the commands name that is elsewhere in `words` and `bytes` ([`Stream::resolved`]'s) and
    /// that nothing there is shows where it was recorded any more; its length, and what stands for it here and there.
    /// `shown` asks of each wrap and span that holds an address ([`super::memory::shown`]): several may, each a buffer of its
    /// own over the same memory.
    pub(crate) fn first_gone(
        &self,
        words: &[u64],
        bytes: &[u128],
        shown: impl Fn(u64, &dyn Fn(Resolved) -> bool) -> bool,
    ) -> Option<(u64, u64, [[u64; 2]; 2])> {
        let part = |bytes: &[u128], at: usize, len: usize| (at..at + len).rev().fold(0u64, |v, k| v << 8 | u64::from((bytes[k / 16] >> (k % 16 * 8)) as u8));
        // A root view's pair and its offset are of one wrap or span.
        let root = |f: &Fixup| match f.fix {
            Fix::PairIndex { unit, .. } | Fix::WrapOffset { unit, .. } => Some((f.va, unit)),
            _ => None,
        };
        self.fixups.iter().find_map(|f| {
            let both = [(&self.words[..], &self.bytes[..]), (words, bytes)].map(|(words, bytes)| match f.fix {
                Fix::Place { handle, offset } | Fix::Counts { handle, offset } => [words[handle], words[offset]],
                Fix::Gpu { word } => [words[word], 0],
                Fix::Bytes { unit, byte } => [part(bytes, unit * 16 + byte, 8), 0],
                Fix::PairIndex { unit, byte, .. } | Fix::WrapOffset { unit, byte } => [part(bytes, unit * 16 + byte, 4), 0],
            });
            let of = root(f);
            let stands = both[0] == both[1]
                || shown(f.va, &|place| match of {
                    None => self.names(f, place),
                    _ => self.fixups.iter().filter(|g| root(g) == of).all(|g| self.names(g, place)),
                });
            (!stands).then_some((f.va, f.len, both))
        })
    }

    /// The words as they are: sealed once [`Stream::sealed`] ran and nothing
    /// was recorded since.
    pub(crate) fn words(&self) -> &[u64] {
        debug_assert!(self.epoch_dispatches.is_empty(), "Stream::words called before sealed()");
        &self.words
    }

    /// The words, with the argument addresses written in: valid while
    /// `self` lives unchanged (its buffers do not move when it does).
    pub(crate) fn sealed(&mut self) -> &[u64] {
        self.flush_epoch_dispatches();
        let base = self.bytes.as_ptr() as u64;
        for &(word, at) in &self.patches {
            self.words[word] = base + at as u64 * 16;
        }
        // (A list is asked again as it is submitted, with all it is submitted with; a stream of uploads is not.)
        if self.near_since.is_some_and(|since| since != given::changed()) && !given::no_clash() {
            given::widen(&mut self.words);
            self.near_since = None;
        }
        given::start(&mut self.words);
        &self.words
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_replay_rebases_the_nine_argument_blocks_and_index_offsets() {
        let mut wire = Stream::default();
        wire.args(RenderStage::Vertex, (3, 4), &[0; 16]);
        wire.fix_bytes(&[
            ArgFix::Gpu { byte: 0, va: 0x3000, len: 8, uav: false },
            ArgFix::PairIndex { byte: 8, va: 0x4000, first: 100, uav: true },
            ArgFix::WrapOffset { byte: 12, va: 0x4000 },
        ]);
        wire.draw_indexed(3, 6, false, (12, 0), 1, 0, 0);
        wire.fix_place(3, 4, 0x5000, 12);
        let mut s = Stream::default();
        s.args(RenderStage::Fragment, (0, 0), &[0x55; 48]);
        let prefix = s.words().len();
        let stride = wire.words().len();
        for _ in 0..9 {
            s.append(&wire);
        }
        let (words, bytes) = s.resolved(|va, _, _| match va {
            0x3000 => (1, 2, 3, 0x1010_3030, None),
            0x4000 => (2, 0x118, 0x88, 0x4444, Some(9)),
            0x5000 => (27, 0x218, 0, 0, None),
            _ => panic!("unexpected address"),
        }).expect("remap");
        assert_eq!(bytes.len(), 12);
        assert!(bytes[..3].iter().all(|v| *v == u128::from_ne_bytes([0x55; 16])));
        assert_eq!(words[2], bytes.as_ptr() as u64);
        for i in 0..9 {
            let at = prefix + i * stride;
            assert_eq!(words[at + 2], bytes.as_ptr() as u64 + (3 + i as u64) * 16);
            let block = bytes[3+i].to_ne_bytes();
            assert_eq!(&block[..8], &0x1010_3030u64.to_le_bytes());
            assert_eq!(&block[8..12], &119u32.to_le_bytes());
            assert_eq!(&block[12..], &0x88u32.to_le_bytes());
            assert_eq!(&words[at+10..at+12], &[27, 0x218]);
        }
        assert_eq!(wire.bytes, vec![0]);
    }

    #[test]
    fn wire_resolve_format_and_sealed_storage() {
        let mut wire = Stream::default();
        wire.args(RenderStage::Mesh, (100, 101), &[0x5a; 32]);
        wire.draw_mesh([2, 1, 1], [32, 1, 1]);
        let mut overlay = Stream::default();
        overlay.append(&wire);
        overlay.append(&wire);
        overlay.barrier();
        overlay.wire_resolve(22, 33, [2560, 1440], 0.85, [0.05, 0.05, 0.05]);
        overlay.barrier();
        let w = overlay.sealed().to_vec();
        let bytes = overlay.into_bytes();
        assert_eq!(w[2], bytes.as_ptr() as u64);
        assert_eq!(w[wire.words().len()+2], bytes.as_ptr() as u64 + 32);
        assert_eq!(&w[w.len()-8..], &[45|(7u64 << 16), 22, 33, 2560|(1440u64 << 32),
            pair(0.85, 0.0), pair(0.05, 0.05), pair(0.05, 0.0), Stream::BARRIER_WORD]);
        assert_eq!(bytes.len(), 4);
    }

    /// The words of `K_WIRE_GUARD` as the library reads them; tools/macos/tests/wire-guard.sh takes the same ones apart.
    #[test]
    fn what_wires_may_cost_goes_to_the_library() {
        let mut mesh = Stream::default();
        mesh.draw_mesh([7, 1, 2], [128, 1, 1]);
        let mut indexed = Stream::default();
        indexed.draw_indexed(3, 600, true, (12, 64), 2, -5, 9);
        indexed.fix_place(3, 4, 0x5000, 2400);
        let mut plain = Stream::default();
        plain.draw(4, 8, 30, 1, 3);
        let mut indirect = Stream::default();
        indirect.indirect(Indirect::Mesh { threads: [1; 3] }, (7, 0x40), 12, 1, None, 1);
        assert_eq!(mesh.one_draw(), Some([7, 1, 2, 0, 0]));
        assert_eq!(indexed.one_draw(), Some([600, 2, 0, -5i32 as u32, 9]));
        assert_eq!(plain.one_draw(), Some([30, 1, 8, 3, 0]));
        assert_eq!(indirect.one_draw(), None);
        let mut two = Stream::default();
        two.append(&mesh);
        two.append(&mesh);
        assert_eq!((two.one_draw(), Stream::default().one_draw()), (None, None));

        let mut s = Stream::default();
        let pass = s.pass(&[(Attachment { texture: 5, level: 0, slice: 0, load: 2, store: 1 }, [0.0; 4])], None, None, (32, 18), 1, 1);
        s.pass_sees(pass);
        assert_eq!(s.words()[pass + 2], 1 << 62 | 1 << 8 | 2);
        let head = 48 | 7 << 16;
        let mut s = Stream::default();
        s.wire_count(1);
        s.wire_draw(0, &mesh);
        s.wire_draw(1, &indexed);
        s.wire_draw(2, &plain);
        assert_eq!(s.words(), [
            48 | 3 << 16, 0, 1,
            head, 2, 0, 3, 128, 1, 1,
            head, 2, 1, 1, 3 | 1 << 16, 12, 64,
            head, 2, 2, 0, 4, 0, 0,
        ]);
        // The index buffer is looked up again where the title's memory is by then, as for the title's own draw.
        let (words, _) = s.resolved(|va, len, _| { assert_eq!((va, len), (0x5000, 2400)); (13, 128, 0, 0, None) }).expect("elsewhere");
        assert_eq!(words[15..17], [13, 128]);

        let mut s = Stream::default();
        let one = |asked: Option<[u32; 5]>, looks| WireOne { asked: asked.unwrap(), looks };
        s.wire_look(77, 32000, &[5, 9, 4], false);
        s.wire_look(77, 32000, &[5, 9], true);
        s.wire_decide(&[one(mesh.one_draw(), (32000, 2)), one(indexed.one_draw(), (32002, 1))], [144, 576], 576);
        assert_eq!(s.words(), [
            48 | 7 << 16, 3, 0, 77, 32000 | 3 << 32, 5 | 9 << 32, 4,
            48 | 6 << 16, 3, 1, 77, 32000 | 2 << 32, 5 | 9 << 32,
            48 | 12 << 16, 1, 2 | 144 << 32, 576 | 576 << 32,
            7 | 1 << 32, 2, 32000 << 32, 2,
            600 | 2 << 32, 0xffff_fffb << 32, 9 | 32002 << 32, 1,
        ]);
    }

    /// The longest of them still fit the 16 bits that a command has for its length.
    #[test]
    fn a_command_holds_the_most_wires_there_can_be() {
        for all in [true, false] {
            let mut s = Stream::default();
            if all { s.wire_decide(&vec![WireOne::default(); WIRES_MOST], [0; 2], 1) } else { s.wire_look(1, 0, &vec![0; WIRE_LOOKS as usize], true) };
            assert_eq!((s.words()[0] >> 16) as usize, s.words().len());
            assert!(s.words().len() < 1 << 16);
        }
    }

    /// The library reads the kind, three words and two textures (`K_CLOUD_MOTION`).
    #[test]
    fn the_clouds_go_to_the_library_as_two_textures() {
        let mut stream = Stream::default();
        stream.cloud_motion(77, 88);
        stream.barrier();
        assert_eq!(stream.words(), [47 | (3u64 << 16), 77, 88, Stream::BARRIER_WORD]);
    }

    #[test]
    fn argument_copies_clear_only_padding_and_preserve_earlier_blocks() {
        let mut stream = Stream::default();
        // Reuse nonzero capacity so missing padding writes cannot pass by chance.
        stream.bytes.resize(64, u128::MAX);
        stream.bytes.clear();
        let mut expected = Vec::new();
        for len in (0..=65).chain([127, 128, 129, 4095, 4096, 4097, 0]) {
            let args: Vec<u8> = (0..len).map(|i| (i + len) as u8).collect();
            let at = stream.keep(&args);
            assert_eq!(at, expected.len());
            assert_eq!(stream.last_kept, at);
            for chunk in args.chunks(16) {
                let mut block = [0; 16];
                block[..chunk.len()].copy_from_slice(chunk);
                expected.push(u128::from_ne_bytes(block));
            }
            assert_eq!(stream.bytes, expected);
        }
    }

    #[test]
    fn title_addresses_resolve_again_at_submission() {
        let mut s = Stream::default();
        s.copy((7, 0x10), (8, 0x20), 32);
        s.fix_place(0, 1, 0x1000, 32);
        s.fix_place(2, 3, 0x2000, 32);
        let mut args = [0u8; 24];
        args[8..16].copy_from_slice(&0xaaaa_0000u64.to_le_bytes());
        s.dispatch(9, [64, 1, 1], (3, 4), &args, [1, 1, 1]);
        s.fix_bytes(&[ArgFix::Gpu { byte: 8, va: 0x3000, len: 4, uav: false }]);
        // Where they were recorded: nothing to patch.
        let same = |va: u64, _len: u64, _root: bool| match va {
            0x1000 => (7, 0x10, 0x10, 0, None),
            0x2000 => (8, 0x20, 0x20, 0, None),
            _ => (0, 0, 0, 0xaaaa_0000, None),
        };
        assert!(s.resolved(same).is_none());
        // The destination remapped: its place and the root view move.
        let moved = |va: u64, _len: u64, _root: bool| match va {
            0x1000 => (7, 0x10, 0x10, 0, None),
            0x2000 => (11, 0x40, 0x40, 0, None),
            _ => (0, 0, 0, 0xbbbb_0000, None),
        };
        let (words, bytes) = s.resolved(moved).expect("patched");
        assert_eq!(&words[1..5], &[7, 0x10, 11, 0x40], "the copy's destination");
        // The dispatch's argument address points into the patched bytes.
        let dispatch = 6;
        assert_eq!(words[dispatch + 4], bytes.as_ptr() as u64);
        // SAFETY: the first unit's 8 bytes at byte 8.
        let gpu = unsafe { bytes.as_ptr().cast::<u8>().add(8).cast::<u64>().read_unaligned() };
        assert_eq!(gpu, 0xbbbb_0000, "the root view's GPU address");
    }

    /// An indirect call whose counts' memory is gone at submission reads zeros, not what is left in the scratch memory
    /// ([`Stream::fix_counts`]); counts that are somewhere are read there. Another operand of the command keeps the scratch.
    #[test]
    fn counts_whose_memory_is_gone_are_zeros() {
        let (Some((scratch, gpu)), Some(zeros)) = (super::super::pages::scratch(), super::super::pages::zeros()) else { return };
        assert_ne!(scratch, zeros);
        let mut s = Stream::default();
        s.indirect(Indirect::Mesh { threads: [1; 3] }, (7, 0x40), 12, 4, Some((7, 0x80)), 16);
        s.fix_counts(1, 2, 0x5040, 48, 0);
        s.fix_place(5, 6, 0x5080, 4);
        let at = s.last_op;
        let read = |there: Resolved| {
            let (w, _) = s.resolved(|_, _, _| there).expect("elsewhere");
            [w[at + 1], w[at + 2], w[at + 5], w[at + 6]]
        };
        assert_eq!(read((scratch, 0, 0, gpu, None)), [zeros, 0, scratch, 0]);
        assert_eq!(read((9, 0x100, 0, 0x900, None)), [9, 0x100, 9, 0x100]);
    }

    #[test]
    fn root_view_pair_and_offset_resolve_again_at_submission() {
        let mut s = Stream::default();
        let mut args = [0u8; 16];
        // Pair index for id=5 (first=100, uav=true -> 100 + 2*5 + 1 = 111) and offset 0x40.
        args[0..4].copy_from_slice(&111u32.to_le_bytes());
        args[4..8].copy_from_slice(&0x40u32.to_le_bytes());
        s.dispatch(9, [64, 1, 1], (3, 4), &args, [1, 1, 1]);
        s.fix_bytes(&[
            ArgFix::PairIndex { byte: 0, va: 0x4000, first: 100, uav: true },
            ArgFix::WrapOffset { byte: 4, va: 0x4000 },
        ]);
        assert!(s.resolved(|_, _, root| { assert!(root); (1, 0x10040, 0x40, 0, Some(5)) }).is_none());
        let (words, bytes) = s.resolved(|_, _, root| { assert!(root); (2, 0x20080, 0x80, 0, Some(9)) }).expect("patched");
        // Where it was recorded: shown still by the span it was recorded in, or by none that has both, the pair and the offset.
        let gone = |there: &[Resolved]| s.first_gone(&words, &bytes, |va, is| va == 0x4000 && there.iter().any(|&place| is(place)));
        assert_eq!(gone(&[(2, 0x20080, 0x80, 0, Some(9)), (1, 0x10040, 0x40, 0, Some(5))]), None);
        for there in [&[(2, 0x20080, 0x80, 0, Some(9))][..], &[(1, 0x10040, 0x40, 0, Some(9)), (1, 0x10040, 0x80, 0, Some(5))]] {
            assert_eq!(gone(there), Some((0x4000, 1, [[111, 0], [119, 0]])), "{there:?}");
        }
        assert_eq!(s.first_gone(&s.words, &s.bytes, |_, _| false), None, "nothing is elsewhere");
        // SAFETY: the first unit's two dwords at bytes 0 and 4.
        let pair = unsafe { bytes.as_ptr().cast::<u32>().read_unaligned() };
        let offset = unsafe { bytes.as_ptr().cast::<u32>().add(1).read_unaligned() };
        assert_eq!((pair, offset), (119, 0x80));
    }

    #[test]
    fn commands_are_framed_and_argument_addresses_sealed_in() {
        let mut s = Stream::default();
        s.fill(7, 64, 128, 0xab);
        s.dispatch(9, [64, 1, 1], (3, 4), &[1u8; 20], [2, 1, 1]);
        s.barrier();
        s.copy((7, 0), (8, 16), 32);
        assert_eq!(s.commands(), 4);
        let base = s.bytes.as_ptr() as u64;
        let w = s.sealed().to_vec();
        assert_eq!(w[0], 4 | 5 << 16);
        assert_eq!(&w[1..5], &[7, 64, 128, 0xab]);
        assert_eq!(w[5], 1 | 12 << 16);
        assert_eq!(&w[6..9], &[9, 3, 4]);
        assert_eq!(w[9], base);
        assert_eq!(w[10], 20);
        assert_eq!(&w[11..17], &[2, 1, 1, 64, 1, 1]);
        assert_eq!(w[17], 2 | 1 << 16);
        assert_eq!(w[18], 3 | 6 << 16);
        // SAFETY: the sealed address points at the stream's own bytes.
        let copied = unsafe { std::slice::from_raw_parts(w[9] as *const u8, 20) };
        assert_eq!(copied, &[1u8; 20]);
    }

    #[test]
    fn structure_builds_are_framed_with_their_geometries_and_fix_ups() {
        // A bottom level of two geometries, a top level, the view.
        let mut s = Stream::default();
        let g: RtGeometry = [7, 16, 12, 30, 8, 4, 1, 2, 1, 0, 0, 36, 12];
        s.build_bottom(40, 0, 4096, 77, &[g, [9; 13]]);
        s.fix_place(RT_BOTTOM_HEAD + RT_GEOMETRY, RT_BOTTOM_HEAD + RT_GEOMETRY + 1, 0x5000, 64);
        s.build_top(41, 2, 512, (50, 128), (50, 64), 3);
        s.rt_view(41, None, [384, 256], [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        let w = s.words();
        assert_eq!(w[0], 29 | 32 << 16);
        assert_eq!(&w[1..6], &[40, 0, 4096, 2, 77]);
        assert_eq!(&w[6..19], &g);
        assert_eq!(s.fixups[0].fix, Fix::Place { handle: 19, offset: 20 }, "the second geometry's vertex buffer");
        assert_eq!(w[32], 30 | 9 << 16);
        assert_eq!(&w[33..41], &[41, 2, 512, 50, 128, 50, 64, 3]);
        assert_eq!(w[41], 31 | 8 << 16);
        assert_eq!(w[45], 384 | 256 << 32);
        assert_eq!(w[46], u64::from(1.0f32.to_bits()) | u64::from(2.0f32.to_bits()) << 32);
        // A decode pass: its source is title memory, fixed up as a build's buffers are.
        s.rt_decode(RtPass::Positions, (7, 48), (60, 256), 100, 8, 0, 77);
        s.fix_place(1, 2, 0x6000, 832);
        let w = s.words();
        assert_eq!(w[49], 32 | 10 << 16);
        assert_eq!(&w[50..59], &[1, 7, 48, 60, 256, 100, 8, 0, 77]);
        assert_eq!(s.fixups[1].fix, Fix::Place { handle: 51, offset: 52 }, "the pass's source");
    }

    #[test]
    fn barrier_frag_only_coalesces_monotonically_and_pass_store_patches_cleanly() {
        let mut s = Stream::default();
        // Frag-only followed by frag-only stays single BARRIER_FRAG_WORD.
        s.barrier_frag_only();
        s.barrier_frag_only();
        assert_eq!(s.commands(), 1);
        assert_eq!(s.words(), &[Stream::BARRIER_FRAG_WORD]);
        assert_eq!(Stream::BARRIER_FRAG_WORD, 0x0000_0001_0001_0002);

        // Full barrier after frag-only upgrades in-place to full BARRIER_WORD.
        s.barrier();
        assert_eq!(s.commands(), 1);
        assert_eq!(s.words(), &[Stream::BARRIER_WORD]);

        // Frag-only after full barrier NEVER downgrades to frag-only.
        s.barrier_frag_only();
        assert_eq!(s.commands(), 1);
        assert_eq!(s.words(), &[Stream::BARRIER_WORD]);

        // Retroactive MTLStoreActionDontCare patching on color, depth, stencil action words.
        let c0 = Attachment { texture: 10, level: 0, slice: 0, load: 2, store: 0 };
        let d = Attachment { texture: 20, level: 0, slice: 0, load: 1, store: 0 };
        let st = Attachment { texture: 20, level: 0, slice: 0, load: 0, store: 0 };
        let base = s.pass(&[(c0, [0.0; 4])], Some((d, 1.0)), Some((st, 0)), (1280, 720), 1, 1);
        s.end_pass();
        assert!(s.set_pass_store_dont_care(base + 2));
        assert!(!s.set_pass_store_dont_care(base + 2), "second patch is idempotent no-op");
        assert!(s.set_pass_store_dont_care(base + 42));
        assert_eq!(s.words()[base + 2], 2 | (1 << 8), "color load=DontCare + store=DontCare");
        assert_eq!(s.words()[base + 42], 1 | (1 << 8), "depth load=Clear + store=DontCare");
        assert_eq!(s.words()[base + 46], 0, "stencil remains load=Load + store=Store");
    }

    #[test]
    fn rect_direct_draw_indirect_encodes_kind_6_with_triangle_primitive() {
        let mut s = Stream::default();
        s.indirect(Indirect::RectDirectDraw { primitive: 3 }, (42, 128), 20, 16, Some((77, 64)), 0);
        assert_eq!(s.commands(), 1);
        let w = s.words();
        assert_eq!(w.len(), 17);
        assert_eq!(w[1], 6, "kind == 6 for RectDirectDraw");
        assert_eq!(w[2], 42, "arg buffer handle");
        assert_eq!(w[3], 128, "arg buffer offset");
        assert_eq!(w[4], 20, "record stride");
        assert_eq!(w[5], 16, "max records");
        assert_eq!(w[6], 77, "count buffer handle");
        assert_eq!(w[7], 64, "count buffer offset");
        assert_eq!(w[8], 0, "widest unused for draw");
        assert_eq!(w[9], 3, "MTLPrimitiveTypeTriangle");
        assert_eq!(&w[10..17], &[0; 7]);
    }

    #[test]
    fn early_compute_dispatch_sets_no_auto_barrier_bit_without_corrupting_tz() {
        let mut s = Stream::default();
        s.dispatch_early(0xA0, [64, 1, 8], (3, 4), &[0x11u8; 16], [5, 2, 1], true, false);
        s.dispatch_early(0xB0, [32, 2, 4], (3, 4), &[0x22u8; 16], [7, 1, 1], false, false);
        let w = s.sealed();
        assert_eq!(w.len(), 24);
        // Dispatch 0: tagged with DISPATCH_NO_AUTO_BARRIER on operand 10 (word index 11).
        assert_eq!(w[0], Kind::Dispatch as u64 | (12u64 << 16));
        assert_eq!(w[1], 0xA0);
        assert_eq!(w[11], 8 | Stream::DISPATCH_NO_AUTO_BARRIER);
        assert_eq!(w[11] & 0xffff_ffff, 8);
        assert_eq!((w[11] >> 32) & 1, 1);
        // Dispatch 1: untagged (bit 32 clear).
        assert_eq!(w[12], Kind::Dispatch as u64 | (12u64 << 16));
        assert_eq!(w[13], 0xB0);
        assert_eq!(w[23], 4);
        assert_eq!((w[23] >> 32) & 1, 0);
    }

    #[test]
    fn early_compute_epoch_sort_groups_interleaved_psos_and_preserves_fixups() {
        let mut s = Stream::default();
        let make_args = |tag: u64| {
            let mut buf = [0u8; 16];
            buf[0..8].copy_from_slice(&tag.to_le_bytes());
            buf
        };
        // Interleaved sequence: A1, B1, A2, B2, C1, A3 -> expected [A1, A2, A3, B1, B2, C1].
        let seq: [(Handle, u64, u32); 6] = [
            (0xA, 0x1000, 1),
            (0xB, 0x2000, 2),
            (0xA, 0x3000, 3),
            (0xB, 0x4000, 4),
            (0xC, 0x5000, 5),
            (0xA, 0x6000, 6),
        ];
        for (pipe, va, gx) in seq {
            let args = make_args(va);
            s.dispatch_early(pipe, [64, 1, 1], (1, 2), &args, [gx, 1, 1], true, true);
            s.fix_bytes(&[ArgFix::Gpu { byte: 0, va, len: 8, uav: false }]);
        }
        assert!(!s.is_empty());
        assert_eq!(s.commands(), 6);
        let w = s.sealed().to_vec();
        assert_eq!(w.len(), 6 * 12);
        let got: Vec<(Handle, u64, u64)> = (0..6)
            .map(|i| {
                let base = i * 12;
                (w[base + 1], w[base + 6], w[base + 11])
            })
            .collect();
        let expected_tag = 1 | Stream::DISPATCH_NO_AUTO_BARRIER;
        assert_eq!(
            got,
            vec![
                (0xA, 1, expected_tag),
                (0xA, 3, expected_tag),
                (0xA, 6, expected_tag),
                (0xB, 2, expected_tag),
                (0xB, 4, expected_tag),
                (0xC, 5, expected_tag),
            ]
        );
        // Verify fixups followed each reordered dispatch to its exact new argument slot.
        let (words, bytes) = s
            .resolved(|va, _, _| (0, 0, 0, va + 0x10_0000, None))
            .expect("all 6 GPU addresses moved");
        let expected_vas = [0x1000u64, 0x3000, 0x6000, 0x2000, 0x4000, 0x5000];
        for (i, &va) in expected_vas.iter().enumerate() {
            let ptr = words[i * 12 + 4] as *const u8;
            assert!(ptr >= bytes.as_ptr().cast::<u8>());
            // SAFETY: points to the i-th sealed 16-byte argument slot in `bytes`.
            let relocated = unsafe { ptr.cast::<u64>().read_unaligned() };
            assert_eq!(relocated, va + 0x10_0000, "dispatch {i} fixup relocated cleanly");
        }
    }

    #[test]
    fn early_compute_epoch_flushes_before_barrier_copy_and_untagged_dispatch() {
        let mut s = Stream::default();
        s.barrier();
        s.dispatch_early(0xB, [64, 1, 1], (1, 2), &[1u8; 16], [1, 1, 1], true, true);
        s.dispatch_early(0xA, [64, 1, 1], (1, 2), &[2u8; 16], [2, 1, 1], true, true);
        s.dispatch_early(0xB, [64, 1, 1], (1, 2), &[3u8; 16], [3, 1, 1], true, true);
        // Barrier after buffered epoch must NEVER be deduplicated against the leading barrier.
        s.barrier();
        // Second epoch followed by an untagged regular dispatch (flushes via keep/dispatch).
        s.dispatch_early(0xC, [64, 1, 1], (1, 2), &[4u8; 16], [4, 1, 1], true, true);
        s.dispatch(0xD, [64, 1, 1], (1, 2), &[5u8; 16], [5, 1, 1]);
        let w = s.sealed();
        // Layout: barrier(1) + 3 dispatches(36) + barrier(1) + 2 dispatches(24) = 62 words.
        assert_eq!(w.len(), 62);
        assert_eq!(w[0], Stream::BARRIER_WORD);
        // Epoch 1 sorted preserving first-seen order (B then A): [B(1), B(3), A(2)].
        assert_eq!((w[1 + 1], w[1 + 6]), (0xB, 1));
        assert_eq!((w[13 + 1], w[13 + 6]), (0xB, 3));
        assert_eq!((w[25 + 1], w[25 + 6]), (0xA, 2));
        // Intervening barrier preserved!
        assert_eq!(w[37], Stream::BARRIER_WORD);
        // Epoch 2 (tagged C) followed by untagged D with valid sealed argument pointer.
        assert_eq!((w[38 + 1], w[38 + 6], (w[38 + 11] >> 32) & 1), (0xC, 4, 1));
        assert_eq!((w[50 + 1], w[50 + 6], (w[50 + 11] >> 32) & 1), (0xD, 5, 0));
        // SAFETY: w[50 + 4] points to D's 16-byte arguments `[5u8; 16]`.
        let d_args = unsafe { std::slice::from_raw_parts(w[50 + 4] as *const u8, 16) };
        assert_eq!(d_args, &[5u8; 16]);
    }

    #[test]
    fn rt_decode_encodes_float3_and_plain_index_passes_with_fixups() {
        let mut s = Stream::default();
        // kind=2: Float3 vertex sanitization (stride 32, 120 vertices).
        s.rt_float3_positions((11, 64), (90, 0), 120, 32, 999);
        s.fix_place(1, 2, 0x10_0040, 120 * 32);
        // kind=3: Plain R16_UINT index clamping (2-byte aligned offset 18, 45 triangles, 120 vertices).
        s.rt_plain_indices16((12, 18), (90, 1536), 45, 120, 999);
        s.fix_place(1, 2, 0x20_0012, 45 * 6);
        // kind=4: Plain R32_UINT index clamping (4-byte aligned offset 128, 30 triangles, 200 vertices).
        s.rt_plain_indices32((13, 128), (90, 2048), 30, 200, 999);
        s.fix_place(1, 2, 0x30_0080, 30 * 12);

        let hdr = Kind::RtDecode as u64 | (10u64 << 16);
        let w = s.sealed().to_vec();
        assert_eq!(w.len(), 30);
        assert_eq!(&w[0..10], &[hdr, 2, 11, 64, 90, 0, 120, 32, 0, 999]);
        assert_eq!(&w[10..20], &[hdr, 3, 12, 18, 90, 1536, 45, 0, 120, 999]);
        assert_eq!(&w[20..30], &[hdr, 4, 13, 128, 90, 2048, 30, 0, 200, 999]);

        // Verify title-VA relocation updates operands 1 and 2 (`src_handle`, `src_offset`) including 2-byte offset.
        let (reloc, _) = s
            .resolved(|va, _len, _| match va {
                0x10_0040 => (21, 128, 128, 0, None),
                0x20_0012 => (22, 34, 34, 0, None),
                0x30_0080 => (23, 256, 256, 0, None),
                _ => unreachable!(),
            })
            .expect("all three sources relocated");
        assert_eq!(&reloc[0..10], &[hdr, 2, 21, 128, 90, 0, 120, 32, 0, 999]);
        assert_eq!(&reloc[10..20], &[hdr, 3, 22, 34, 90, 1536, 45, 0, 120, 999]);
        assert_eq!(&reloc[20..30], &[hdr, 4, 23, 256, 90, 2048, 30, 0, 200, 999]);
    }

    #[test]
    fn barrier_with_diag_zero_matches_legacy_words() {
        let mut s = Stream::default();
        s.barrier_with_diag(true, 0);
        assert_eq!(s.words(), &[Stream::BARRIER_FRAG_WORD]);
        s.barrier_with_diag(false, 0);
        assert_eq!(s.words(), &[Stream::BARRIER_WORD]);
        s.barrier_with_diag(true, 0);
        assert_eq!(s.words(), &[Stream::BARRIER_WORD]);
        assert_eq!(s.commands(), 1);
    }

    #[test]
    fn two_barriers_are_narrow_together_only_if_both_are() {
        let (wide, narrow, frag) = (Stream::BARRIER_WORD, Stream::BARRIER_NARROW, Stream::BARRIER_FRAG_WORD);
        // Each barrier: narrow (since when), for fragments only.
        let word = |barriers: &[(Option<u64>, bool)]| {
            let mut s = Stream::default();
            for &(since, frag_only) in barriers {
                match since {
                    Some(since) => s.barrier_narrow(frag_only, 0, since),
                    None => s.barrier_with_diag(frag_only, 0),
                }
            }
            assert_eq!((s.commands(), s.words().len()), (1, 1));
            (s.words()[0], s.narrow_since())
        };
        assert_eq!(word(&[(None, false)]), (wide, None));
        assert_eq!(word(&[(Some(5), false)]), (wide | narrow, Some(5)));
        assert_eq!(word(&[(Some(5), true)]), (frag | narrow, Some(5)));
        assert_eq!(word(&[(Some(5), true), (Some(4), false)]), (wide | narrow, Some(4)));
        assert_eq!(word(&[(Some(4), false), (Some(5), true)]), (wide | narrow, Some(4)));
        assert_eq!(word(&[(None, false), (Some(5), false)]), (wide, None));
        assert_eq!(word(&[(Some(5), false), (None, false)]).0, wide);
        assert_eq!(word(&[(Some(5), false), (None, false), (Some(5), false)]).0, wide);
        // With a tag of the diagnostics each keeps its own bits; a command between them ends it.
        let mut s = Stream::default();
        s.barrier_narrow(false, 1 << 4, 9);
        assert_eq!(s.words(), &[wide | narrow | 1 << 4 << Stream::BARRIER_DIAG_SHIFT]);
        s.copy((3, 0), (4, 0), 64);
        s.barrier();
        s.copy((3, 0), (4, 0), 64);
        s.barrier_narrow(false, 0, 7);
        let mut all = Stream::default();
        all.append(&s);
        assert_eq!(all.narrow_since(), Some(7));
        let barriers: Vec<u64> = all.words().iter().step_by(7).map(|w| w & narrow).collect();
        assert_eq!(barriers, [narrow, 0, narrow]);
    }

    #[test]
    fn a_barrier_and_the_librarys_work_say_when_nothing_clashes() {
        let _one = given::alone();
        let (word, near, narrow) = (Stream::BARRIER_WORD, Stream::NEAR, Stream::BARRIER_NARROW);
        let head = |s: &Stream, at: usize| s.words()[at] & !(Stream::START_NEAR | 0xffff_ffff);
        let since = given::changed();
        // Two that become one; what is about everything has the bit while nothing clashes.
        for (first, second, both) in [(Some(since), Some(since), near), (Some(since), None, 0), (None, Some(since), 0)] {
            let mut s = Stream::default();
            s.barrier_about(false, 0, Some(4), first);
            s.barrier_about(false, 0, Some(5), second);
            assert_eq!(s.words(), &[word | narrow | both]);
            assert_eq!(s.near_since(), first);
        }
        let mut s = Stream::default();
        s.barrier();
        assert_eq!(s.words(), &[word | near]);
        // Memory with two addresses, written through the one at 0x300 and read through the other.
        let (a, span) = (0xa00_0000_0000u64, 0xa00_2000_0000u64);
        given::fresh(a, 0x1_0000);
        given::fresh(span, 0x1_0000);
        given::shown_twice(777, span, std::iter::once((a, 0x1_0000)));
        given::mark(a + 0x300, 0x100, Use::RootWrites);
        let mut s = Stream::default();
        s.copy((1, 0), (2, 0), 0x100);
        s.fix_place_for(0, 1, 0x9000, 0x100, span + 0x200, Use::From);
        s.fix_place_for(2, 3, 0xa000, 0x100, 0x77_0000, Use::To);
        assert_eq!(head(&s, 0), near);
        s.copy((1, 0), (2, 0), 0x100);
        s.fix_place_for(0, 1, 0x9100, 0x100, span + 0x300, Use::From);
        s.fix_place_for(2, 3, 0xa000, 0x100, 0x77_0000, Use::To);
        assert_eq!((head(&s, 0), head(&s, 6)), (near, 0));
        // From here on what is about everything has it no more, but this library's own work still has.
        s.barrier();
        s.spatial_upscale(3, 4, [1, 1], [2, 2]);
        s.barrier_own();
        let words = s.words();
        assert_eq!((words[12], head(&s, 13), words[words.len() - 1]), (word, near, word | near));
        // Bytes only a copy writes: the copy has the option, what is about everything does not.
        given::shown_once(777);
        given::fresh(span, 0x1_0000);
        given::shown_twice(778, span, std::iter::once((a, 0x1_0000)));
        given::mark(span + 0x400, 0xc00, Use::Root);
        let mut c = Stream::default();
        c.copy((1, 0), (2, 0), 4);
        c.fix_place_for(2, 3, 0x9800, 4, a + 0x800, Use::To);
        c.barrier();
        c.copy((1, 0), (2, 0), 4);
        c.fix_place_for(2, 3, 0xb800, 4, a + 0x1800, Use::To);
        assert_eq!([head(&c, 0), c.words()[6], head(&c, 7)], [0, word | near, near]);
        given::shown_once(778);
        given::shown_twice(777, span, std::iter::once((a, 0x1_0000)));
        given::mark(span + 0x300, 0x100, Use::From);
        // The clash came after the first copy was recorded: sealed, nothing is said any more.
        let mut other = Stream::default();
        other.barrier_own();
        other.append(&s);
        assert!(other.sealed().iter().all(|w| w & 0xffff != Kind::Copy as u64 || w & near == 0));
        assert_eq!(other.sealed()[0], word);
        // A third address the bytes get only now: a copy that is given it names them all the same.
        let third = 0xa00_4000_0000u64;
        given::fresh(third, 0x1_0000);
        given::shown_twice(778, third, std::iter::once((a, 0x1_0000)));
        for (at, bit) in [(0x300u64, 0), (0x500, near)] {
            let mut s = Stream::default();
            s.copy((1, 0), (2, 0), 0x100);
            s.fix_place_for(0, 1, 0x9100, 0x100, third + at, Use::From);
            assert_eq!(head(&s, 0), bit, "{at:#x}");
        }
        given::shown_once(778);
        given::shown_once(777);
    }

    /// What is put between two lists, and between two batches, is about everything: it says that nothing needs the option only as long
    /// as no program may write bytes that clash, and since when. (What a copy writes, the copy says itself.)
    #[test]
    fn what_stands_between_two_lists_says_when_nothing_clashes() {
        let _one = given::alone();
        let (near, now) = (Stream::NEAR, given::changed());
        let mut since = None;
        assert_eq!((Stream::border(&mut since), since), (Stream::BARRIER_WORD | near, Some(now)));
        assert_eq!(super::super::answers::between() & near, near);
        let (a, span) = (0xa03_0000_0000u64, 0xa03_2000_0000u64);
        given::fresh(a, 0x4000);
        given::fresh(span, 0x4000);
        given::shown_twice(781, span, std::iter::once((a, 0x4000)));
        // One older than another counts.
        let (later, mut since) = (given::changed(), Some(now));
        assert_eq!((Stream::border(&mut since), since), (Stream::BARRIER_WORD | near, Some(now)));
        let mut since = Some(later + 7);
        Stream::border(&mut since);
        assert_eq!(since, Some(later));
        given::mark(a, 0x10, Use::To);
        given::mark(span, 0x10, Use::View);
        assert!(given::clash(a, 0x10));
        let mut since = None;
        assert_eq!((Stream::border(&mut since), since), (Stream::BARRIER_WORD | near, Some(given::changed())));
        assert_eq!(super::super::answers::between() & near, near);
        given::mark(a, 0x10, Use::ViewWrites);
        let mut since = None;
        assert_eq!((Stream::border(&mut since), since), (Stream::BARRIER_WORD, None));
        assert_eq!(super::super::answers::between() & near, 0);
        given::shown_once(781);
    }

    /// A list is looked up again as it is submitted: every address is noted where it is now, moved or not, and once anything has moved
    /// its words say nothing any more if bytes clash.
    #[test]
    fn what_is_looked_up_again_is_noted_where_it_is_now() {
        let _one = given::alone();
        let (a, span) = (0xa04_0000_0000u64, 0xa04_2000_0000u64);
        given::fresh(a, 0x1_0000);
        given::fresh(span, 0x1_0000);
        given::shown_twice(782, span, std::iter::once((a, 0x1_0000)));
        // Recorded where nobody knew an address: a copy, and a program's arguments, which hold the address of a root view.
        let mut s = Stream::default();
        s.barrier_own();
        s.copy((1, 0x100), (2, 0x200), 0x40);
        s.fix_place_for(0, 1, 0x9100, 0x40, 0, Use::From);
        s.fix_place_for(2, 3, 0xa200, 0x40, 0, Use::To);
        s.dispatch(9, [1; 3], (3, 4), &[0; 32], [1; 3]);
        s.fix_bytes(&[ArgFix::Gpu { byte: 8, va: 0xb000, len: 0x30, uav: true }]);
        s.sealed();
        let names = |moved: u64| {
            move |va: u64, _: u64, _: bool| match va {
                0x9100 => (1, 0x100 + moved, 0x100, a + 0x1100, None),
                0xa200 => (2, 0x200, 0x200, a + 0x2200, None),
                0xb000 => (5, 0, 0, a + 0x3000, None),
                _ => unreachable!(),
            }
        };
        let places = [(a + 0x1100, 0x40u64), (a + 0x2200, 0x40), (a + 0x3000, 0x30)];
        assert!(places.iter().all(|&(at, _)| !given::seen(at)));
        let (words, _) = s.resolved(names(0)).expect("the root view was nowhere");
        assert_ne!(words[0] & Stream::NEAR, 0, "nothing clashes");
        for (at, len) in places {
            assert_eq!([at - 1, at, at + len - 1, at + len].map(given::seen), [false, true, true, false], "{at:#x}");
        }
        // The source is read, and the other two are written.
        for (k, &(at, _)) in places.iter().enumerate() {
            given::mark(at - a + span, 1, Use::Counts);
            assert_eq!(given::clash(at, 1), k > 0, "{at:#x}");
        }
        let (words, _) = s.resolved(names(0x40)).expect("elsewhere");
        let mut at = 0;
        while at < words.len() {
            assert_eq!(words[at] & Stream::NEAR, 0, "word {at}");
            at += (words[at] >> 16 & 0xffff) as usize;
        }
        given::shown_once(782);
    }

    /// A list recorded once and submitted every frame: a clash it has nothing to do with takes nothing back, one of what its own copy
    /// writes does, and so do bytes a program may write.
    #[test]
    fn an_old_list_stands_unless_a_clash_is_about_it() {
        let _one = given::alone();
        let (a, span) = (0xa01_0000_0000u64, 0xa01_2000_0000u64);
        given::fresh(a, 0x1_0000);
        given::fresh(span, 0x1_0000);
        given::shown_twice(779, span, std::iter::once((a, 0x1_0000)));
        let mut copies = Stream::default();
        copies.barrier();
        copies.copy((1, 0), (2, 0), 0x100);
        copies.fix_place_for(2, 3, 0x9000, 0x100, a + 0x100, Use::To);
        let mut list = Stream::default();
        list.append(&copies);
        list.barrier_about(false, 0, None, Some(given::changed()));
        let recorded = list.words().to_vec();
        assert!([0, 1, 7].iter().all(|&at| recorded[at] & Stream::NEAR != 0));
        // What a submission makes of it that begins with the count as it is.
        let submitted = || {
            let mut words = recorded.clone();
            given::submission(&mut words, Some(given::changed()).into_iter().chain(list.near_stands()).min());
            words[0] &= !Stream::START_WIDE;
            words
        };
        assert_eq!(submitted(), recorded);
        given::mark(span + 0x100, 0x1000, Use::Root);
        assert!(!given::no_clash(), "its own copy");
        assert!(submitted().iter().all(|w| w & 0xffff != Kind::Copy as u64 || w & Stream::NEAR == 0));
        assert!(submitted() != recorded);
        // Without that address, and with other bytes that clash: again and again, however many come.
        given::shown_once(779);
        given::fresh(span, 0x1_0000);
        given::shown_twice(780, span, std::iter::once((a, 0x1_0000)));
        given::mark(span + 0x1000, 0x1000, Use::Root);
        for k in 0..4 {
            given::mark(a + 0x1000 + k * 0x100, 0x100, Use::To);
            assert!(!given::no_clash() && given::none());
            assert_eq!((submitted(), submitted()), (recorded.clone(), recorded.clone()), "{k}");
        }
        given::mark(a + 0x1800, 0x100, Use::ViewWrites);
        assert!(submitted() != recorded, "a program may write them at any time");
        given::shown_once(780);
        assert_eq!(submitted(), recorded);
    }

    #[test]
    fn barrier_with_diag_coalesces_upgrade_and_merges_tags() {
        let mut s = Stream::default();
        // tag1: orig=1 (ENHANCED), b35_cand=1 (bit 4), sa_lo20=0x10 (PIXEL_SHADING)
        let tag1: u64 = 1 | (1 << 4) | (0x10 << 7);
        // tag2: orig=3 (LEGACY_RB), b35_cand=0, com_ind=1 (bit 5), sa_lo20=0x08 (VERTEX_SHADING)
        let tag2: u64 = 3 | (1 << 5) | (0x08 << 7);
        s.barrier_with_diag(true, tag1);
        assert_eq!(s.words().len(), 1);
        assert_eq!(s.words()[0] & !Stream::BARRIER_DIAG_MASK, Stream::BARRIER_FRAG_WORD);
        assert_eq!(s.words()[0] >> Stream::BARRIER_DIAG_SHIFT, tag1);

        // Coalesce full barrier onto frag-only: upgrades base to BARRIER_WORD, merges tags:
        // orig -> 7 (MULTI), b35_cand -> 1 & 0 = 0, com_ind -> 0 | 1 = 1, sa -> 0x18.
        s.barrier_with_diag(false, tag2);
        assert_eq!(s.commands(), 1);
        assert_eq!(s.words().len(), 1);
        assert_eq!(s.words()[0] & !Stream::BARRIER_DIAG_MASK, Stream::BARRIER_WORD);
        let merged = s.words()[0] >> Stream::BARRIER_DIAG_SHIFT;
        assert_eq!(merged & 0x7, 7, "distinct origins merge to MULTI (7)");
        assert_eq!((merged >> 4) & 1, 0, "b35_cand must be AND-ed");
        assert_eq!((merged >> 5) & 1, 1, "com_ind must be OR-ed");
        assert_eq!((merged >> 7) & 0x000F_FFFF, 0x18, "SyncAfter union must be OR-ed");

        // Coalesce two identical-origin b35_cand=1 barriers: keeps origin and b35_cand=1.
        let mut s2 = Stream::default();
        let t_a: u64 = 1 | (1 << 4) | (0x02 << 7);
        let t_b: u64 = 1 | (1 << 4) | (0x08 << 7);
        s2.barrier_with_diag(false, t_a);
        s2.barrier_with_diag(true, t_b);
        let m2 = s2.words()[0] >> Stream::BARRIER_DIAG_SHIFT;
        assert_eq!(s2.words()[0] & !Stream::BARRIER_DIAG_MASK, Stream::BARRIER_WORD);
        assert_eq!(m2 & 0x7, 1);
        assert_eq!((m2 >> 4) & 1, 1);
        assert_eq!((m2 >> 7) & 0x000F_FFFF, 0x0A);
    }

    #[test]
    fn stream_rt_diag_emits_14_words_opcode_36() {
        let mut s = Stream::default();
        s.rt_diag((10, 64), 32, 30, 500, (20, 128), 1, 300, (30, 192), 0x1A, 99);
        s.fix_place(0, 1, 0x1000_0040, 500 * 32);
        s.fix_place(5, 6, 0x2000_0080, 300 * 6);
        let w = s.sealed().to_vec();
        assert_eq!(w.len(), 14);
        assert_eq!(w[0], Kind::RtDiag as u64 | (14u64 << 16));
        assert_eq!(&w[1..14], &[10, 64, 32, 30, 500, 20, 128, 1, 300, 30, 192, 0x1A, 99]);
        let (reloc, _) = s
            .resolved(|va, _, _| match va {
                0x1000_0040 => (110, 256, 256, 0, None),
                0x2000_0080 => (120, 512, 512, 0, None),
                _ => unreachable!(),
            })
            .expect("both VB and IB relocated");
        assert_eq!(&reloc[1..14], &[110, 256, 32, 30, 500, 120, 512, 1, 300, 30, 192, 0x1A, 99]);
    }
}
