//! mac: the calls into `winmac_metal.so`, the unix side of the Metal
//! backend (built with the stub DLL by tools/macos/metal-bridge.sh).
//!
//! Wine loads the stub `winmac_metal.dll` as a builtin DLL and binds the
//! library to it, when the library's folder is on `WINEDLLPATH`. The stub
//! has to be found first: by its full path in `WINMAC_METAL_DLL`, else
//! beside winmac.exe (Wine does not search `WINEDLLPATH` for a builtin it
//! is asked for by name). `NtQueryVirtualMemory` with class 1000 gives the
//! library's handle, and ntdll's `__wine_unix_call(handle, code, args)`
//! runs entry `code` of its `__wine_unix_call_funcs` with `args`.
//!
//! The argument structs below hold only 64-bit words and byte arrays, so
//! Win64 and SysV lay them out alike. They must match the library's; [`ABI`]
//! is checked at [`Call::Init`].

use std::ffi::c_void;

use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};

/// The library's version of the entries, structs and stream commands;
/// raised with any change (tools/macos/metal-bridge.sh has the same).
// Local B.3d wire prototype. Incompatible with stock 35 and upstream 38.
pub(crate) const ABI: u64 = 3506;
/// `GraphicsArgs::kind` flag: the bridge's wire coverage fragment program in place of the title's
/// (`WINMAC_WIRE_OVERLAY`, tools/metal/bridge/wire-overlay.h); not cached in binary archives.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const WIRE_OVERLAY: u64 = 1 << 34;
/// `PipelineArgs::kind` and `GraphicsArgs::kind` flag: the programs are converted with bounds checks, also where the others go without
/// (`crate::pipeline::keep_bounds`).
pub(crate) const KEEP_BOUNDS: u64 = 1 << 35;
/// `PipelineArgs::kind` and `GraphicsArgs::kind` flag: one of the programs holds locks (`winmac_shader::emit::Options::atomic_locks`). Nothing is made in another
/// way for it. If the GPU stops in an order, the log then says which of its programs have them (tools/metal/bridge/program-marks.h).
pub(crate) const HOLDS_LOCKS: u64 = 1 << 36;
/// `GraphicsArgs::kind` flag: its drawings may go side by side, each to a layer of its own (`crate::touched::apart`, tools/metal/bridge/lamp-grid.h).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const APART: u64 = 1 << 37;


/// The library's entries, by their index in `__wine_unix_call_funcs`.
#[derive(Clone, Copy, Debug)]
#[repr(u32)]
pub(crate) enum Call {
    Init = 0,
    Nop = 1,
    Layer = 2,
    Present = 3,
    Wrap = 4,
    Release = 5,
    Pipeline = 6,
    Submit = 7,
    Wait = 8,
    Texture = 9,
    Sampler = 10,
    #[cfg(all(test, winmac_dxc_metal))]
    Region = 11,
    Graphics = 12,
    Depth = 13,
    View = 14,
    BufferView = 15,
    NewBuffer = 16,
    Resident = 17,
    Panel = 18,
    ThreadQos = 19,
    Memory = 20,
    Placed = 21,
    Structure = 22,
    PollMouse = 23,
    DualSense = 24,
    ArchiveFlush = 25,
    Inflate = 26,
    AntiLag = 27,
}

/// `anti_lag`'s (index 27, [`crate::anti_lag::Told`]), all times in ns. `tick`: until the clock's tick, below 0 once it is
/// over. `apart` 0: there is none.
#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct AntiLagArgs {
    pub(crate) what: u64,
    pub(crate) picture: u64,
    pub(crate) ago: u64,
    pub(crate) tick: i64,
    pub(crate) apart: u64,
    pub(crate) slack: u64,
}

/// `inflate_entry`'s (ABI 34, index 26, Weg A Schritt 4a): zlib inflate via macOS system libz.
/// `ok` is `1` only on `Z_STREAM_END`, with `out_len` set to `zs.total_out`.
#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct InflateArgs {
    pub(crate) src: u64,
    pub(crate) src_len: u64,
    pub(crate) dst: u64,
    pub(crate) dst_len: u64,
    pub(crate) out_len: u64,
    pub(crate) ok: u64,
}

const _: () = assert!(size_of::<InflateArgs>() == 48);

/// `archive_flush_entry`'s (ABI 31, index 25, #78): the exit flush of the bridge's MTLBinaryArchive writer.
/// `timeout_ms` (in) bounds the wait for its add queue (0: 10 s); `ok` 1 when nothing was left to write or the
/// sidecar (rebuild: base) write succeeded, `dirty` the PSOs pending a write at entry, `pending` adds still queued.
#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct ArchiveFlushArgs {
    pub(crate) timeout_ms: u64,
    pub(crate) ok: u64,
    pub(crate) dirty: u64,
    pub(crate) pending: u64,
}

const _: () = assert!(size_of::<ArchiveFlushArgs>() == 32);

/// Drain the same serial writer as the regular process exit. Wait until the
/// caller can verify that the pending count reached zero.
pub(crate) fn finish_archive() -> Option<(u64, u64, u64)> {
    let bridge = SHARED.get()?;
    let mut args = ArchiveFlushArgs { timeout_ms: 30_000, ..Default::default() };
    // SAFETY: ABI 31+ ArchiveFlushArgs and the provisioned entry are identical.
    let status = unsafe { bridge.call(Call::ArchiveFlush, &mut args) };
    (status == 0).then_some((args.ok, args.dirty, args.pending))
}

/// At the end of a run (`pipeline::save_pipeline_cache`, before the process is terminated): has the bridge write
/// this session's late pipelines into a new `pipelines-delta-late-<epoch>-<pid>.metallib` sidecar, synchronously.
/// Nothing when the bridge was never loaded (another backend).
pub(crate) fn flush_archive_at_exit() {
    let Some(&bridge) = SHARED.get() else { return };
    let mut args = ArchiveFlushArgs { timeout_ms: 10_000, ..Default::default() };
    // SAFETY: `ArchiveFlushArgs` matches `struct archive_flush_args` in `metal-bridge.sh`.
    let status = unsafe { bridge.call(Call::ArchiveFlush, &mut args) };
    tracing::info!(status, ok = args.ok, dirty = args.dirty, pending = args.pending, "metal archive exit flush");
}

/// `wm_dualsense_call`'s strictly typed 5-opcode payload (ABI 29, index 24).
/// `op`: `0` = poll (`flags`: [`crate::MetalPads`]; back come in `flags` from bit 8 on what the controller is, and in
/// `buttons` from bit 32 on the ones that the title's pad has no place for), `1` = 4-motor rumble,
/// `2` = shutdown, `3` = lightbar/resistance config, `4` = what the triggers do (a word for the left one in `connected`,
/// for the right one in `buttons`).
/// Must match `tools/macos/dualsense.m::wm_dualsense_args` byte-for-byte (88 bytes).
#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct DualSenseArgs {
    pub(crate) op: u64,
    pub(crate) connected: u64,
    pub(crate) buttons: u64,
    pub(crate) left_trigger: f32,
    pub(crate) right_trigger: f32,
    pub(crate) left_x: f32,
    pub(crate) left_y: f32,
    pub(crate) right_x: f32,
    pub(crate) right_y: f32,
    pub(crate) motor_low: f32,
    pub(crate) motor_high: f32,
    pub(crate) motor_lt: f32,
    pub(crate) motor_rt: f32,
    pub(crate) light_r: f32,
    pub(crate) light_g: f32,
    pub(crate) light_b: f32,
    pub(crate) flags: u32,
    pub(crate) seq: u32,
    pub(crate) ok: u32,
}

const _: () = assert!(size_of::<DualSenseArgs>() == 88);

/// `poll_mouse`'s: the AppKit mouse look's input since the last call: relative motion
/// and the wheel's notches (`scroll_y`, down positive) summed, `buttons` held or pressed since (bit 0 left, 1 right, 2 middle, 3 and 4 at the side), whether the cursor is captured;
/// the click's Force Touch pressure (`WINMAC_TRACKPAD_PRESSURE`): last `pressure` 0..1 and `stage`, `pressure_seen`
/// 1 once the click held had a pressure event, `pressure_capable` 1 when its mouse down came from a pressure device
/// (a Force Touch trackpad; a plain mouse sends none). `ok` 0 until the window's monitor is in.
#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct PollMouseArgs {
    pub(crate) dx: f64,
    pub(crate) dy: f64,
    pub(crate) scroll_y: f64,
    pub(crate) pressure: f64,
    pub(crate) buttons: u64,
    pub(crate) captured: u64,
    pub(crate) stage: u64,
    pub(crate) pressure_seen: u64,
    pub(crate) pressure_capable: u64,
    pub(crate) ok: u64,
}

/// `structure`'s (`WINMAC_METAL_RT`, `super::rt`): Metal acceleration structures. `op` 0:
/// the sizes of the `count` descriptions at `descs` ([`RtDesc`] each); 1: a structure of
/// `size` bytes, resident, its handle and resource ID. `ok` stays 0 on a device with no ray
/// tracing.
#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct StructureArgs {
    pub(crate) op: u64,
    pub(crate) count: u64,
    pub(crate) descs: u64,
    pub(crate) size: u64,
    pub(crate) ok: u64,
    pub(crate) handle: u64,
    pub(crate) resource_id: u64,
}

/// `op` 2: a heap the structures lie in, its bytes and those in use (`WINMAC_METAL_RT_HEAP_TIDY`, `super::rt::tidy`).
#[repr(C)]
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StructureHeap {
    pub(crate) heap: u64,
    pub(crate) size: u64,
    pub(crate) used: u64,
}

/// One structure to size: a bottom level of `count` geometries (the address of
/// `super::stream::RtGeometry` words in `geometries`), or a top level (`top` 1) of at most
/// `count` indirect instances. `usage` is `MTLAccelerationStructureUsage`. Out: the
/// structure's bytes, its build's scratch and a refit's scratch.
#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct RtDesc {
    pub(crate) top: u64,
    pub(crate) count: u64,
    pub(crate) geometries: u64,
    pub(crate) usage: u64,
    pub(crate) size: u64,
    pub(crate) scratch: u64,
    pub(crate) refit_scratch: u64,
}

/// `panel`'s: one of the layer's own panels to draw over every picture
/// presented, or an option changed while the title runs
/// (`crate::overlay::mac`, `crate::live`; the entry's comment in
/// tools/macos/metal-bridge.sh says what each `op` reads).
#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct PanelArgs {
    pub(crate) op: u64,
    pub(crate) slot: u64,
    pub(crate) width: u64,
    pub(crate) height: u64,
    pub(crate) pitch: u64,
    pub(crate) pixels: u64,
    pub(crate) place: u64,
    pub(crate) inset: u64,
    pub(crate) value: u64,
    pub(crate) ok: u64,
}

/// `memory`'s: the device's memory as the governor asks for it once a frame
/// (`super::governor`). In: `target`, what the layer aims to stay under (0:
/// none; above it the library gives its empty heaps back), and `detail`,
/// whether the pools are counted too. Out: what the device has allocated,
/// the working set macOS recommends, the bytes of empty heaps given back
/// since the start and, with `detail`, each pool's size and use (texture,
/// render-target and buffer heaps).
#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct MemoryArgs {
    pub(crate) target: u64,
    pub(crate) detail: u64,
    pub(crate) allocated: u64,
    pub(crate) working_set: u64,
    pub(crate) pruned: u64,
    pub(crate) tex: u64,
    pub(crate) tex_used: u64,
    pub(crate) rt: u64,
    pub(crate) rt_used: u64,
    pub(crate) buf: u64,
    pub(crate) buf_used: u64,
    pub(crate) residency: u64,
    /// ABI 35 (`WINMAC_FOOTPRINT_BRAKE`): process `TASK_VM_INFO.phys_footprint` bytes.
    pub(crate) phys_footprint: u64,
}

const _: () = assert!(size_of::<MemoryArgs>() == 104);

/// `placed`'s: the title's alias pool as a placement heap
/// (`super::poolheap`). `op` 0: the size and alignment a private texture of
/// the description takes in a heap; 1: a placement heap of `size` bytes; 2:
/// a texture of the description in `heap` at `offset`.
#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct PlacedArgs {
    pub(crate) op: u64,
    pub(crate) heap: u64,
    pub(crate) offset: u64,
    pub(crate) size: u64,
    pub(crate) align: u64,
    pub(crate) kind: u64,
    pub(crate) format: u64,
    pub(crate) width: u64,
    pub(crate) height: u64,
    pub(crate) depth: u64,
    pub(crate) layers: u64,
    pub(crate) levels: u64,
    pub(crate) samples: u64,
    pub(crate) usage: u64,
    pub(crate) ok: u64,
    pub(crate) handle: u64,
    pub(crate) resource_id: u64,
}

/// Request to set the calling Darwin thread's QoS class and optional Mach
/// real-time time-constraint policy (`set_thread_qos`).
#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct ThreadQosArgs {
    pub(crate) qos_class: u64,
    pub(crate) relative: u64,
    pub(crate) rt_period_ns: u64,
    pub(crate) rt_comp_ns: u64,
    pub(crate) rt_constraint_ns: u64,
    pub(crate) ok: u64,
    pub(crate) qos_rc: u64,
    pub(crate) rt_kr: u64,
}

/// A shared, untracked Metal buffer (`make_buffer`).
#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct NewBufferArgs {
    pub(crate) len: u64,
    pub(crate) ok: u64,
    pub(crate) handle: u64,
    pub(crate) gpu: u64,
    pub(crate) cpu: u64,
}

/// A typed buffer view: a texture buffer over a buffer (`make_buffer_view`).
#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct BufferViewArgs {
    pub(crate) buffer: u64,
    pub(crate) offset: u64,
    pub(crate) width: u64,
    pub(crate) format: u64,
    pub(crate) bytes_per_texel: u64,
    pub(crate) ok: u64,
    pub(crate) handle: u64,
    pub(crate) resource_id: u64,
}

/// A texture view: format, `MTLTextureType`, levels and slices, and a
/// swizzle (`MTLTextureSwizzle` per channel in bytes 0-3; 0: identity).
#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct ViewArgs {
    pub(crate) texture: u64,
    pub(crate) format: u64,
    pub(crate) kind: u64,
    pub(crate) level: u64,
    pub(crate) levels: u64,
    pub(crate) slice: u64,
    pub(crate) slices: u64,
    pub(crate) swizzle: u64,
    pub(crate) ok: u64,
    pub(crate) handle: u64,
    pub(crate) resource_id: u64,
}

#[repr(C)]
pub(crate) struct InitArgs {
    pub(crate) abi: u64,
    pub(crate) ok: u64,
    /// PE words the library writes: the last serial finished, and the count
    /// of command buffers that ended in an error.
    pub(crate) completion: u64,
    pub(crate) errors: u64,
    /// A PE word the library adds each command buffer's GPU time to (ns).
    pub(crate) gpu_ns: u64,
    pub(crate) max_buffer: u64,
    pub(crate) working_set: u64,
    pub(crate) unified: u64,
    pub(crate) max_samplers: u64,
    pub(crate) name: [u8; 64],
    pub(crate) err: [u8; 128],
}

#[repr(C)]
pub(crate) struct LayerArgs {
    pub(crate) hwnd: u64,
    pub(crate) ok: u64,
    pub(crate) width: u64,
    pub(crate) height: u64,
    pub(crate) err: [u8; 128],
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct PresentArgs {
    pub(crate) frame: u64,
    /// The lowest bit; then what the picture shows, and from bit 8 on which planes hold PQ codes (`crate::frame::refit_word`).
    pub(crate) refit: u64,
    /// A texture handle to show, or 0 for the placeholder clear.
    pub(crate) texture: u64,
    /// A texture blended over it by its alpha, or 0.
    pub(crate) overlay: u64,
    /// The lowest byte; the next one is for `crate::live::presented`.
    pub(crate) ok: u64,
    pub(crate) width: u64,
    pub(crate) height: u64,
    pub(crate) cpu_ns: u64,
    pub(crate) waited_ns: u64,
    /// Pipelines queued and not made yet, and made so far this run (the FPS
    /// counter's shader rows).
    pub(crate) pipes_left: u64,
    pub(crate) pipes_done: u64,
}

/// `resident`'s: the buffer wrapped without residency that is to be resident.
#[repr(C)]
#[derive(Default)]
pub(crate) struct ResidentArgs {
    pub(crate) handle: u64,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct WrapArgs {
    pub(crate) va: u64,
    pub(crate) len: u64,
    pub(crate) ok: u64,
    pub(crate) handle: u64,
    pub(crate) gpu: u64,
}

#[repr(C)]
pub(crate) struct ReleaseArgs {
    pub(crate) handle: u64,
}

#[repr(C)]
pub(crate) struct PipelineArgs {
    /// 0: compute.
    pub(crate) kind: u64,
    pub(crate) dxil: u64,
    pub(crate) len: u64,
    pub(crate) ok: u64,
    pub(crate) handle: u64,
    pub(crate) threads: [u64; 3],
    pub(crate) convert_us: u64,
    pub(crate) build_us: u64,
    pub(crate) err: [u8; 256],
}

/// A render pipeline: `kind` 1, vertex and fragment programs; 2, mesh and
/// fragment. Formats are `MTLPixelFormat` values; each `blend` word packs
/// one target (see [`blend_word`]); `topology` is a vertex pipeline's
/// `MTLPrimitiveTopologyClass`. `threads` returns a mesh program's group size.
/// One vertex input of an input layout (`graphics_args.input`): the
/// converter's name for it (semantic in lower case, then its index),
/// `MTLVertexFormat`, byte offset, the title's slot, per instance, step rate.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct VertexInput {
    pub(crate) name: [u8; 40],
    pub(crate) format: u64,
    pub(crate) offset: u64,
    pub(crate) slot: u64,
    pub(crate) instanced: u64,
    pub(crate) step_rate: u64,
}

impl Default for VertexInput {
    fn default() -> Self {
        VertexInput { name: [0; 40], format: 0, offset: 0, slot: 0, instanced: 0, step_rate: 0 }
    }
}

#[repr(C)]
pub(crate) struct GraphicsArgs {
    pub(crate) kind: u64,
    pub(crate) first: u64,
    pub(crate) first_len: u64,
    pub(crate) geometry: u64,
    pub(crate) geometry_len: u64,
    pub(crate) fragment: u64,
    pub(crate) fragment_len: u64,
    pub(crate) colors: [u64; 8],
    pub(crate) depth: u64,
    pub(crate) stencil: u64,
    pub(crate) samples: u64,
    pub(crate) alpha_to_coverage: u64,
    pub(crate) topology: u64,
    pub(crate) blend: [u64; 8],
    pub(crate) inputs: u64,
    pub(crate) input: [VertexInput; 16],
    pub(crate) ok: u64,
    pub(crate) handle: u64,
    pub(crate) threads: [u64; 3],
    pub(crate) convert_us: u64,
    pub(crate) build_us: u64,
    pub(crate) err: [u8; 256],
}

/// One render target's blend state as the library reads it: enabled,
/// source, destination and operation for colour, then for alpha
/// (`MTLBlendFactor`, `MTLBlendOperation`), and the `MTLColorWriteMask`.
pub(crate) fn blend_word(enabled: bool, color: [u64; 3], alpha: [u64; 3], mask: u64) -> u64 {
    u64::from(enabled)
        | color[0] << 1
        | color[1] << 6
        | color[2] << 11
        | alpha[0] << 14
        | alpha[1] << 19
        | alpha[2] << 24
        | (mask & 15) << 27
}

/// A depth-stencil state: `MTLCompareFunction` values; per face (front,
/// back) the `MTLStencilOperation`s for stencil fail, depth fail and pass,
/// and the stencil compare.
#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct DepthArgs {
    pub(crate) compare: u64,
    pub(crate) write: u64,
    pub(crate) stencil: u64,
    pub(crate) front: [u64; 4],
    pub(crate) back: [u64; 4],
    pub(crate) read_mask: u64,
    pub(crate) write_mask: u64,
    pub(crate) ok: u64,
    pub(crate) handle: u64,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct SubmitArgs {
    pub(crate) stream: u64,
    pub(crate) words: u64,
    pub(crate) ok: u64,
    pub(crate) serial: u64,
    pub(crate) bad: u64,
    /// For how long it stood in line, in ns ([`crate::anti_lag`]).
    pub(crate) waited: u64,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct WaitArgs {
    pub(crate) serial: u64,
    pub(crate) timeout_ms: u64,
    pub(crate) done: u64,
}

/// `MTLTextureType`, `MTLPixelFormat`, `MTLTextureUsage` and `MTLStorageMode`
/// values as the library passes them on.
#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct TextureArgs {
    pub(crate) kind: u64,
    pub(crate) format: u64,
    pub(crate) width: u64,
    pub(crate) height: u64,
    pub(crate) depth: u64,
    pub(crate) layers: u64,
    pub(crate) levels: u64,
    pub(crate) samples: u64,
    pub(crate) usage: u64,
    pub(crate) storage: u64,
    pub(crate) ok: u64,
    pub(crate) handle: u64,
    pub(crate) resource_id: u64,
}

/// `MTLSamplerMinMagFilter`, `MTLSamplerMipFilter`, `MTLSamplerAddressMode`,
/// `MTLCompareFunction` and `MTLSamplerBorderColor` values; LOD clamps as
/// float bits.
#[repr(C)]
#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct SamplerArgs {
    pub(crate) min: u64,
    pub(crate) mag: u64,
    pub(crate) mip: u64,
    pub(crate) u: u64,
    pub(crate) v: u64,
    pub(crate) w: u64,
    pub(crate) compare: u64,
    pub(crate) anisotropy: u64,
    pub(crate) lod_min: u64,
    pub(crate) lod_max: u64,
    pub(crate) border: u64,
    pub(crate) normalized: u64,
    pub(crate) ok: u64,
    pub(crate) handle: u64,
    pub(crate) resource_id: u64,
}

#[cfg(all(test, winmac_dxc_metal))]
#[repr(C)]
#[derive(Default)]
pub(crate) struct RegionArgs {
    pub(crate) texture: u64,
    /// 1 uploads from `memory`, 0 reads into it.
    pub(crate) write: u64,
    pub(crate) level: u64,
    pub(crate) slice: u64,
    pub(crate) x: u64,
    pub(crate) y: u64,
    pub(crate) z: u64,
    pub(crate) width: u64,
    pub(crate) height: u64,
    pub(crate) depth: u64,
    pub(crate) memory: u64,
    pub(crate) row_bytes: u64,
    pub(crate) image_bytes: u64,
    pub(crate) ok: u64,
}

/// A NUL-ended byte array as text.
pub(crate) fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

type UnixCall = unsafe extern "system" fn(u64, u32, *mut c_void) -> i32;
type QueryMemory = unsafe extern "system" fn(*mut c_void, *const c_void, i32, *mut c_void, usize, *mut usize) -> i32;

/// The loaded library.
#[derive(Clone, Copy)]
pub(crate) struct Bridge {
    handle: u64,
    unix_call: UnixCall,
}

static SHARED: std::sync::OnceLock<Bridge> = std::sync::OnceLock::new();

/// Promotes the calling macOS thread to `QOS_CLASS_USER_INTERACTIVE` (0x21)
/// and optionally Mach `THREAD_TIME_CONSTRAINT_POLICY` (when `realtime` is
/// true) through the Metal Unix bridge so Apple Silicon keeps it on P-cores.
/// Returns `(ok, status, qos_rc, rt_kr)`.
pub(crate) fn promote_current_thread_qos(realtime: bool) -> (bool, i32, i64, i64) {
    const QOS_CLASS_USER_INTERACTIVE: u64 = 0x21;
    let bridge = if let Some(&b) = SHARED.get() {
        b
    } else if let Ok(b) = Bridge::load() {
        let _ = SHARED.set(b);
        b
    } else {
        return (false, -1, -1, -1);
    };
    let mut args = ThreadQosArgs {
        qos_class: QOS_CLASS_USER_INTERACTIVE,
        relative: 0,
        rt_period_ns: if realtime { 5_333_333 } else { 0 },
        rt_comp_ns: if realtime { 4_800_000 } else { 0 },
        rt_constraint_ns: if realtime { 5_200_000 } else { 0 },
        ok: 0,
        qos_rc: 0,
        rt_kr: 0,
    };
    // SAFETY: `ThreadQosArgs` matches `struct thread_qos_args` in `metal-bridge.sh`.
    let status = unsafe { bridge.call(Call::ThreadQos, &mut args) };
    (status == 0 && args.ok != 0, status, args.qos_rc as i64, args.rt_kr as i64)
}

/// Where [`place_current_thread`] puts the calling thread.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Place {
    /// Into the kernel's work group of this number (0 to 15), made when its
    /// first thread comes.
    Group(u8),
    /// Into a work group for itself.
    OwnGroup,
    /// Out of its work group.
    NoGroup,
    /// On the first cluster of the cores that are not the fastest, for good.
    OtherCores,
}

/// Puts the calling thread at a place (`join_thread_group` of the bridge).
/// `Ok` has the address of the bridge's word of the groups that are to be
/// left for now, a bit each; the error is the call's status or the errno. A
/// bridge from before this does not know the classes and answers with an
/// error; the period without a computation keeps it from setting a policy in
/// their place.
pub(crate) fn place_current_thread(place: Place) -> Result<usize, i64> {
    let bridge = if let Some(&b) = SHARED.get() {
        b
    } else if let Ok(b) = Bridge::load() {
        let _ = SHARED.set(b);
        b
    } else {
        return Err(-1);
    };
    let mut args = ThreadQosArgs {
        qos_class: match place {
            Place::Group(n) => 0x1000 + u64::from(n & 15),
            Place::NoGroup => 0x2000,
            Place::OtherCores => 0x3000,
            Place::OwnGroup => 0x4000,
        },
        relative: 0,
        rt_period_ns: 1,
        rt_comp_ns: 0,
        rt_constraint_ns: 0,
        ok: 0,
        qos_rc: 0,
        rt_kr: 0,
    };
    // SAFETY: `ThreadQosArgs` matches `struct thread_qos_args` in `metal-bridge.sh`.
    let status = unsafe { bridge.call(Call::ThreadQos, &mut args) };
    match (status, args.ok) {
        (0, 1..) => Ok(args.rt_constraint_ns as usize),
        (0, 0) => Err(args.qos_rc as i64),
        _ => Err(i64::from(status)),
    }
}

/// `NtQueryVirtualMemory`'s class for a module's unix library (Wine's
/// `MemoryWineUnixFuncs`).
const WINE_UNIX_FUNCS: i32 = 1000;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

impl Bridge {
    /// Loads the stub and finds its unix library.
    pub(crate) fn load() -> Result<Bridge, String> {
        let path = std::env::var("WINMAC_METAL_DLL").unwrap_or_else(|_| "winmac_metal.dll".into());
        // SAFETY: plain loader calls with NUL-ended names; the function
        // pointers have the types of Wine's exports.
        unsafe {
            let module = LoadLibraryW(wide(&path).as_ptr());
            if module.is_null() {
                return Err(format!(
                    "{path} did not load (set WINMAC_METAL_DLL to the stub's path, and put its folder's parent on WINEDLLPATH)"
                ));
            }
            let ntdll = GetModuleHandleW(wide("ntdll.dll").as_ptr());
            let query = GetProcAddress(ntdll, c"NtQueryVirtualMemory".as_ptr().cast());
            let call = GetProcAddress(ntdll, c"__wine_unix_call".as_ptr().cast());
            let (Some(query), Some(call)) = (query, call) else {
                return Err("ntdll has no __wine_unix_call (not under Wine?)".into());
            };
            let query: QueryMemory = std::mem::transmute(query);
            let mut handle = 0u64;
            // The current process: the pseudo-handle -1.
            let status = query(
                -1isize as *mut c_void,
                module.cast_const(),
                WINE_UNIX_FUNCS,
                (&raw mut handle).cast(),
                size_of::<u64>(),
                std::ptr::null_mut(),
            );
            if status != 0 || handle == 0 {
                return Err(format!(
                    "{path} loaded without its unix library (status {status:#x}): is it the stamped stub, and is \
                     winmac_metal.so in x86_64-unix beside its folder on WINEDLLPATH?"
                ));
            }
            let bridge = Bridge { handle, unix_call: std::mem::transmute(call) };
            let _ = SHARED.set(bridge);
            Ok(bridge)
        }
    }

    /// Runs entry `call` with `args`; its status (0 when the call ran; the
    /// struct says how it went).
    ///
    /// # Safety
    /// `T` is the struct entry `call` reads and writes, and every address
    /// in it is valid for what the entry does with it.
    pub(crate) unsafe fn call<T>(&self, call: Call, args: &mut T) -> i32 {
        // SAFETY: the caller passes the entry's struct.
        unsafe { (self.unix_call)(self.handle, call as u32, (args as *mut T).cast()) }
    }

    /// Runs [`Call::Nop`]: the cost of a call.
    pub(crate) fn nop(&self) {
        // SAFETY: the entry reads nothing.
        unsafe { (self.unix_call)(self.handle, Call::Nop as u32, std::ptr::null_mut()) };
    }
}
