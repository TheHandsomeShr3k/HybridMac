//! Pipeline states. Both descriptions start as on PC: the root signature,
//! then the shader stages (five for graphics, one for compute); streams
//! carry the rest of the graphics state as subobjects of the standard
//! types.
//!
//! Host pipelines are made on a pipeline's first draw, not at creation:
//! The title creates some 60,000 pipelines in its first 20
//! seconds and draws with a few dozen (decision 0007, step 3). Shader
//! containers are shared by content hash and translated once, on first
//! use (decision 0003).
//!
//! shortcut: only vertex or mesh plus pixel pipelines from streams and
//! compute pipelines get host pipelines; amplification, tessellation and
//! geometry stages, and the plain graphics description, keep their
//! containers only. The 32-byte packet after the header stays zero: titles
//! only copy it inline, which our null command-list limits keep from
//! running.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::HashMap;
use std::mem::offset_of;
#[cfg(windows)]
use std::sync::OnceLock;
use std::sync::{Arc, Mutex};

use crate::object::{self, E_INVALIDARG, HRESULT, Iid, Object, PIPELINE, Table, This, guid};
use crate::resource::PAGEABLE_IIDS;

const PIPELINE_IIDS: [Iid; 4] = [
    guid(
        0x765a30f3,
        0xf624,
        0x4c6f,
        [0xa8, 0x28, 0xac, 0xe9, 0x48, 0x62, 0x24, 0x45],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
pub(crate) struct Bytecode {
    code: *const u8,
    size: usize,
}

#[repr(C)]
pub(crate) struct GraphicsHead {
    root: This,
    /// Vertex, pixel, domain, hull, geometry.
    stages: [Bytecode; 5],
}

#[repr(C)]
pub(crate) struct ComputeHead {
    root: This,
    stage: Bytecode,
}

/// A shader container a title passed, shared by every pipeline with the
/// same bytes.
pub(crate) struct Shader {
    pub(crate) stage: &'static str,
    /// The first 8 bytes of its BLAKE3, as logged.
    pub(crate) hash: String,
    #[cfg(windows)]
    full_hash: [u8; 32],
    /// The container's length, as logged once its bytes are gone.
    size: usize,
    /// Released after translation unless an experimental mesh/pixel pair may need it.
    #[cfg(any(windows, test))]
    container: Mutex<Vec<u8>>,
    /// Its full BLAKE3 once the container is on disk instead
    /// (`WINMAC_SPILL_SHADERS`, [`spill`]).
    #[cfg(windows)]
    spilled: OnceLock<[u8; 32]>,
    #[cfg(windows)]
    translated: OnceLock<Option<Translated>>,
    /// How it is translated, if not as this run's settings say: the BVH
    /// builder's own forms under `WINMAC_BVH_BUILDER=1` ([`builder`]).
    #[cfg(windows)]
    options: Option<winmac_shader::emit::Options>,
    /// True for the compute programs `WINMAC_M4_EARLY_COMPUTE_OPT` applies to
    /// (`crate::title_programs::Lists::early`).
    #[cfg(windows)]
    pub(crate) early_compute_no_auto: bool,
    /// The tier (`0`: none) of a compute program `WINMAC_M4_MID_COMPUTE_OPT` or
    /// `WINMAC_M4_IND_COMPUTE_OPT` applies to (`crate::title_programs::Lists::tiers`).
    #[cfg(windows)]
    pub(crate) mid_compute_no_auto: u8,
}

impl std::fmt::Debug for Shader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.stage, self.hash)
    }
}

/// Every container seen, by full content hash.
static SHADERS: Mutex<Option<HashMap<[u8; 32], Arc<Shader>>>> = Mutex::new(None);

/// The shared container for `bytes`.
fn shader(stage: &'static str, bytes: &[u8]) -> Arc<Shader> {
    let full = blake3::hash(bytes);
    let mut created = false;
    let shader = {
        let mut shaders = SHADERS.lock().unwrap_or_else(|e| e.into_inner());
        shaders
            .get_or_insert_with(HashMap::new)
            .entry(*full.as_bytes())
            .or_insert_with(|| {
                created = true;
                // The programs the ambient stand-in follows are known by
                // name (`crate::ambient`; nothing while it is off).
                #[cfg(windows)]
                crate::ambient::note_program(&full.to_hex()[..16], bytes);
                // So are the ray passes `WINMAC_RAY_SKIP` leaves out
                // (`crate::ray_skip`; nothing while it is off).
                #[cfg(windows)]
                crate::ray_skip::note_program(stage, &full.to_hex()[..16], bytes);
                // mac: the program `WINMAC_ALPHA_LIGHT` works after
                // (`crate::alpha_light`; nothing while it is off).
                #[cfg(windows)]
                crate::alpha_light::note_program(stage, &full.to_hex()[..16], bytes);
                // mac: upscaler programs (`crate::render_size`; nothing
                // while `WINMAC_RENDER_SIZE_LOG` is off).
                #[cfg(windows)]
                crate::render_size::note_program(stage, &full.to_hex()[..16], bytes);
                // mac: every program by name (`WINMAC_PROGRAM_NAMES=1`, a
                // diagnostic: which hash in the GPU times is which pass).
                #[cfg(windows)]
                crate::ray_skip::log_name(stage, &full.to_hex()[..16], bytes);
                Arc::new(Shader::with_hash(stage, bytes, full))
            })
            .clone()
    };
    // Written outside the lock every pipeline creation takes.
    #[cfg(windows)]
    if created {
        // With the frame recorder asked for (`WINMAC_RECORD`), the
        // container is kept beside its captures, so that a replay can
        // translate it again (one look at a flag without it).
        crate::replay::record::container(&full.to_hex()[..16], bytes);
        spill(&shader, full.as_bytes());
    }
    #[cfg(not(windows))]
    let _ = created;
    shader
}

/// Folder for shader containers kept on disk until translated
/// (`WINMAC_SPILL_SHADERS=1`): the title passes tens of thousands of
/// distinct containers and draws with a few hundred, and holding them all
/// was ~700 MB of an 8 GB Mac's memory.
#[cfg(windows)]
static SPILL_DIR: OnceLock<std::path::PathBuf> = OnceLock::new();

/// The file a container with BLAKE3 `full` is kept in.
#[cfg(windows)]
fn spill_path(dir: &std::path::Path, full: &[u8; 32]) -> std::path::PathBuf {
    let hex = blake3::Hash::from(*full).to_hex();
    dir.join(&hex[..2]).join(format!("{hex}.bin"))
}

/// Moves `shader`'s container to disk if spilling is on: written under a
/// temporary name and renamed, so a file found there is whole; one already
/// there from an earlier run is kept.
#[cfg(windows)]
fn spill(shader: &Shader, full: &[u8; 32]) {
    if let Some(dir) = SPILL_DIR.get() {
        spill_to(dir, shader, full);
    }
}

/// [`spill`] into `dir`.
#[cfg(windows)]
fn spill_to(dir: &std::path::Path, shader: &Shader, full: &[u8; 32]) {
    let path = spill_path(dir, full);
    let there = std::fs::File::open(&path).is_ok();
    if !there {
        let Some(shard) = path.parent() else { return };
        let mut container = shader.container.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        let ok = crate::make_dir(shard).is_ok()
            && std::fs::write(&tmp, &*container).is_ok()
            && std::fs::rename(&tmp, &path).is_ok();
        if !ok {
            let _ = std::fs::remove_file(&tmp);
            return;
        }
        *container = Vec::new();
    } else {
        *shader.container.lock().unwrap_or_else(|e| e.into_inner()) = Vec::new();
    }
    let _ = shader.spilled.set(*full);
}

impl Shader {
    fn new(stage: &'static str, bytes: &[u8]) -> Shader {
        Self::with_hash(stage, bytes, blake3::hash(bytes))
    }

    fn with_hash(stage: &'static str, bytes: &[u8], digest: blake3::Hash) -> Shader {
        #[cfg(windows)]
        let compute_name = (stage == "compute")
            .then(|| crate::ray_skip::program_name(bytes))
            .flatten();
        Shader {
            stage,
            hash: digest.to_hex()[..16].to_owned(),
            #[cfg(windows)]
            full_hash: *digest.as_bytes(),
            size: bytes.len(),
            #[cfg(any(windows, test))]
            container: Mutex::new(bytes.to_vec()),
            #[cfg(windows)]
            spilled: OnceLock::new(),
            #[cfg(windows)]
            translated: OnceLock::new(),
            #[cfg(windows)]
            options: None,
            #[cfg(windows)]
            early_compute_no_auto: compute_name
                .as_deref()
                .is_some_and(|name| crate::title_programs::lists().is_early(name)),
            #[cfg(windows)]
            mid_compute_no_auto: compute_name
                .as_deref()
                .map_or(0, |name| crate::title_programs::lists().tier(name)),
        }
    }

    /// A shader of its own (not shared by hash with other pipelines),
    /// translated as `options` say: the BVH builder's forms ([`builder`]).
    #[cfg(windows)]
    fn own(stage: &'static str, bytes: &[u8], options: winmac_shader::emit::Options) -> Arc<Shader> {
        Arc::new(Shader {
            options: Some(options),
            ..Shader::new(stage, bytes)
        })
    }

    #[cfg(all(test, windows))]
    pub(crate) fn for_test(stage: &'static str, translated: Translated) -> Arc<Shader> {
        let shader = Shader::new(stage, b"");
        let _ = shader.translated.set(Some(translated));
        Arc::new(shader)
    }
}

#[cfg(any(windows, test))]
pub(crate) mod dxil_pack;

/// A translated shader and the console resources its code reads.
#[cfg(windows)]
pub(crate) struct Translated {
    /// Binding metadata. Obtain bytecode from dxil(), including on repeated PSO builds.
    pub(crate) host: winmac_shader::emit::HostShader,
    pub(crate) packed: Option<dxil_pack::Slot>,
    pub(crate) used: Vec<winmac_shader::UsedResource>,
    /// Whether its console code reads or writes a buffer with a format
    /// (`buffer_*_format_*`, `tbuffer_*`): the native copy would need the
    /// typed view's texture, which the mirror does not give.
    pub(crate) format: bool,
}

#[cfg(windows)]
impl Translated {
    fn backed(mut self) -> Self {
        if crate::metal::on() {
            self.packed = dxil_pack::take(&mut self.host.dxil);
        }
        self
    }

    fn dxil(&self) -> &[u8] {
        self.packed.as_ref().map_or_else(|| self.host.dxil.as_slice(), |p| p.bytes)
    }

    // Only the replacement path needs a complete, mutable-copy-compatible HostShader.
    fn complete(&self) -> std::borrow::Cow<'_, winmac_shader::emit::HostShader> {
        if let Some(slot) = &self.packed {
            let mut host = self.host.clone();
            host.dxil = slot.bytes.to_vec();
            std::borrow::Cow::Owned(host)
        } else {
            std::borrow::Cow::Borrowed(&self.host)
        }
    }
}

#[cfg(windows)]
impl Shader {
    /// One source of truth for stage, replacement and backend specific options.
    fn active_translation_options(&self, container: &[u8]) -> Option<winmac_shader::emit::Options> {
        self.options.or_else(|| {
            if !crate::metal::on()
                || !crate::mac_switches::m5_stage(self.stage)
                || crate::shader_replace::names(&self.hash)
            {
                return None;
            }
            let base = ray_clean_options(self.stage, container)
                .unwrap_or_else(crate::shader_cache::runtime_options);
            m5_exact_options(base).map(|mut opts| {
                opts.m5_uint_all = crate::mac_switches::m5_uint_all();
                let mut opts = m5_uint_options(
                    opts,
                    self.stage,
                    crate::mac_switches::m5_unsigned() || opts.m5_uint_all,
                );
                opts.m5_float_opt = crate::mac_switches::m5_float_opt();
                opts.m5_wide_window = crate::mac_switches::m5_wide_window();
                opts.m5_remat_ro = crate::mac_switches::m5_remat_ro();
                opts.m5_narrow16 = crate::mac_switches::m5_narrow16();
                opts.m5_med3 = crate::mac_switches::m5_med3();
                opts.m5_float_clean = crate::mac_switches::m5_float_clean();
                opts.m5_skin_unorm8 = crate::mac_switches::m5_skin_unorm8();
                opts.m5_light_descalar = {
                    let ld = crate::mac_switches::m5_light_descalar();
                    if self.stage == "compute" || (self.stage == "pixel" && ld >= 3) {
                        ld
                    } else {
                        0
                    }
                };
                opts.m5_tgsm_spill = if self.stage == "compute" {
                    crate::mac_switches::m5_tgsm_spill()
                } else {
                    0
                };
                opts.m5_tgsm_color = if self.stage == "compute" {
                    crate::mac_switches::m5_tgsm_color()
                } else {
                    0
                };
                opts.m5_tgsm_dup_fix = if self.stage == "compute" {
                    crate::mac_switches::m5_tgsm_dup_fix()
                } else {
                    false
                };
                opts.m5_addr_wide_v2 = crate::mac_switches::m5_addr_wide_v2();
                opts.m5_lds_opt = crate::mac_switches::m5_lds_opt();
                opts.m5_lockstep_pp = if self.stage == "compute" {
                    crate::mac_switches::m5_lockstep_pp()
                } else {
                    false
                };
                let lbf_mode = if self.stage == "compute" {
                    crate::mac_switches::m5_lockstep_bar_fuse_mode()
                } else {
                    0
                };
                opts.m5_lockstep_bar_fuse = lbf_mode == 1;
                opts.m5_lockstep_bar_fuse_v2 = lbf_mode >= 2
                    && crate::ray_skip::program_name(container).is_some_and(|name| {
                        crate::title_programs::lists().fuses_barriers(lbf_mode, &name)
                    });
                opts.m5_material_ballot = if self.stage == "compute" {
                    crate::mac_switches::m5_material_ballot()
                } else {
                    false
                };
                opts.m5_raw_coalesce_v2 = crate::mac_switches::m5_raw_coalesce_v2();
                opts.m5_wrlf_opt = crate::mac_switches::m5_wrlf_opt();
                opts.m5_norm_class_opt = crate::mac_switches::m5_norm_class_opt();
                opts.m5_opt_gvn = crate::mac_switches::m5_opt_gvn();
                opts.m5_flush_prod = crate::mac_switches::m5_flush_prod();
                opts.m5_fc_chain = self.stage == "compute"
                    && crate::mac_switches::m5_fc_chain()
                    && crate::title_programs::lists().chains_flushes(&self.hash);
                opts.m5_abort_no_discard = if self.stage == "pixel" {
                    crate::mac_switches::m5_abort_no_discard()
                } else {
                    false
                };
                opts.m5_lockstep_lds = if self.stage == "compute" {
                    crate::mac_switches::m5_lockstep_lds()
                } else {
                    false
                };
                opts.m5_coil_low = if self.stage == "compute" {
                    crate::mac_switches::m5_coil_low()
                } else {
                    false
                };
                opts.m5_stride_licm = crate::mac_switches::m5_stride_licm();
                opts.m5_ps_waterfall = if self.stage == "pixel" {
                    crate::mac_switches::m5_ps_waterfall()
                } else {
                    false
                };
                opts.m5_waterfall_v2 = crate::mac_switches::m5_waterfall_v2();
                let coil_all = crate::mac_switches::m5_coil_all();
                opts.m5_coil_all = if self.stage == "pixel" || self.stage == "mesh" {
                    if coil_all == 4 { 2 } else { coil_all }
                } else if coil_all >= 3 && self.stage == "compute" {
                    coil_all
                } else {
                    0
                };
                opts.m5_remat_cheap = crate::mac_switches::m5_remat_cheap();
                opts.m5_lazy_mat_sink = crate::mac_switches::m5_lazy_mat_sink();
                opts.m5_lazy_mat_sink_v2 = crate::mac_switches::m5_lazy_mat_sink_v2();
                opts.m5_gather_opt = crate::mac_switches::m5_gather_opt();
                let raw_or = crate::mac_switches::m5_raw_or();
                opts.m5_raw_or = if raw_or >= 2 || self.stage == "compute" {
                    raw_or
                } else {
                    0
                };
                opts
            })
        })
    }

    /// The translation, made on first use (or taken from the cache); a
    /// shader that does not translate is logged once.
    pub(crate) fn translated(&self) -> Option<&Translated> {
        self.translated
            .get_or_init(|| {
                let (started, cpu) = (std::time::Instant::now(), thread_cpu());
                let (done, cached) = {
                    let mut container = self.container.lock().unwrap_or_else(|e| e.into_inner());
                    if container.is_empty()
                        && let (Some(full), Some(dir)) = (self.spilled.get(), SPILL_DIR.get())
                    {
                        *container = crate::read_file(&spill_path(dir, full)).unwrap_or_default();
                    }
                    let _ = winmac_shader::emit::code_table_loads();
                    let _ = winmac_shader::emit::halves_order_sites();
                    let options = self.active_translation_options(&container);
                    let done = translate(self.stage, &container, options);
                    note_code_table_loads(&self.hash, &done);
                    note_halves_order(&self.hash, &done);
                    // After the translation, not before: if it panics, the
                    // bytes are still there for the next try.
                    let keep = (crate::mac_switches::rect_direct_vs()
                        && self.stage == "vertex"
                        && done.0.is_ok())
                        || (link_mesh_outputs()
                            && done.0.as_ref().is_ok_and(|t| {
                                self.stage == "pixel"
                                    || (self.stage == "mesh"
                                        && winmac_shader::emit::mesh_outputs(t.dxil())
                                            .is_some_and(|o| {
                                                keep_mesh_container_for_link(
                                                    &o,
                                                    link_mesh_over(),
                                                    mesh_prune_opt(),
                                                )
                                            }))
                            }));
                    if !keep {
                        *container = Vec::new();
                    }
                    done
                };
                let ms = started.elapsed().as_millis() as u64;
                let (user_ms, kernel_ms) = thread_cpu_since(cpu);
                match &done {
                    Ok(t) => {
                        tracing::info!(
                            stage = self.stage,
                            hash = %self.hash,
                            user_data = t.host.user_data.len(),
                            samplers = t.host.samplers.len(),
                            cached,
                            ms,
                            user_ms,
                            kernel_ms,
                            "shader translated"
                        );
                        // D3DMetal makes such a pipeline and marks it a no-op:
                        // its draws are dropped without an error.
                        use winmac_shader::emit::{METAL_MESH_OUTPUT_BYTES, mesh_outputs};
                        if let Some(o) = mesh_outputs(t.dxil())
                            .filter(|o| o.bytes() > METAL_MESH_OUTPUT_BYTES)
                            .filter(|_| crate::shader_cache::under_wine())
                        {
                            tracing::warn!(
                                hash = %self.hash,
                                bytes = o.bytes(),
                                limit = METAL_MESH_OUTPUT_BYTES,
                                vertices = o.vertices,
                                primitives = o.primitives,
                                vertex_components = o.vertex_components,
                                primitive_components = o.primitive_components,
                                "mesh shader outputs exceed Metal's limit; its draws are likely dropped"
                            );
                        }
                    }
                    Err(e) => {
                        tracing::warn!(
                            stage = self.stage,
                            hash = %self.hash,
                            error = %e,
                            cached,
                            ms,
                            user_ms,
                            kernel_ms,
                            "shader does not translate; its pipelines' draws are dropped"
                        );
                        // mac (`WINMAC_SHADER_REPLACE`): said if a replacement was to take its place.
                        crate::shader_replace::untranslated(&self.hash, self.stage);
                    }
                }
                done.ok()
            })
            .as_ref()
    }
}

/// Mac (`WINMAC_CODE_TABLE_LOADS`): a program that loads from its own
/// constant table through a buffer descriptor is named once, when it is
/// translated (not when its translation comes from the cache): without the
/// switch such a load is a missing value (a display LUT of one value).
#[cfg(windows)]
fn note_code_table_loads(
    hash: &impl std::fmt::Display,
    done: &(Result<Translated, String>, bool),
) {
    let loads = winmac_shader::emit::code_table_loads();
    if loads > 0 {
        tracing::info!(
            hash = %hash,
            loads,
            read = crate::mac_switches::code_table_loads(),
            translated = done.0.is_ok(),
            "a buffer load through a descriptor around the code's constant table (WINMAC_CODE_TABLE_LOADS=1 reads it)"
        );
    }
}

/// Mac (`winmac_shader::emit::halves_order_sites`): a
/// wave64 compute program of more than 32 threads that loads a UAV after a
/// UAV store with no group barrier between is named once, when it is
/// translated (not when its translation comes from the cache): the
/// console's lockstep orders that, 32-lane host waves do not. `barriers`:
/// group barriers that order it (`WINMAC_HALVES_ORDER=1` places them);
/// `unordered`: loads in divergent code no barrier can order. Addresses are
/// not looked at, so it is an upper bound on the programs that race.
#[cfg(windows)]
fn note_halves_order(hash: &impl std::fmt::Display, done: &(Result<Translated, String>, bool)) {
    if let Some([barriers, unordered]) = winmac_shader::emit::halves_order_sites() {
        tracing::info!(
            hash = %hash,
            barriers,
            unordered,
            translated = done.0.is_ok(),
            "UAV order across 32-lane halves: a load after another lane's store with no barrier between"
        );
    }
}

/// This thread's processor time so far, user and kernel, in 100 ns units.
#[cfg(windows)]
fn thread_cpu() -> (u64, u64) {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
    let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
    let [created, exited, kernel, user] = &mut t;
    // SAFETY: four times of our own thread into our own variables.
    let ok = unsafe { GetThreadTimes(GetCurrentThread(), created, exited, kernel, user) };
    if ok == 0 {
        return (0, 0);
    }
    let v = |f: &FILETIME| u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime);
    (v(user), v(kernel))
}

/// This thread's processor time since `then` ([`thread_cpu`]): user and
/// kernel milliseconds. Against the wall time, it tells work from waiting
/// (for a processor, a lock, the disk). Note: under Wine this has been observed
/// to reflect process-wide totals on macOS; check return values and use
/// saturating differences so counters never underflow.
#[cfg(windows)]
fn thread_cpu_since(then: (u64, u64)) -> (u64, u64) {
    let now = thread_cpu();
    (now.0.saturating_sub(then.0) / 10_000, now.1.saturating_sub(then.1) / 10_000)
}

/// Only the BVH probe variants and the primary gather. In particular the
/// voxel and fallback probe programs do not traverse the same structure.
#[cfg(any(windows, test))]
fn clean_ray_program(mode: &str, name: &str) -> bool {
    (matches!(mode, "probes" | "both")
        && (name.starts_with("CS_ScreenProbes_TraceRays_BVH_")
            || name.starts_with("CS_ScreenProbes_TraceRays_RayBinning_BVH_")))
        || (matches!(mode, "primary" | "both") && name.starts_with("CS_Primary_GatherVBuffer_"))
}

/// Select before the cache lookup so the existing shader_clean key covers
/// these variants. Leave explicit builder options and global masks alone.
#[cfg(windows)]
fn ray_clean_options(stage: &str, container: &[u8]) -> Option<winmac_shader::emit::Options> {
    static MODE: OnceLock<String> = OnceLock::new();
    let mode = MODE.get_or_init(|| std::env::var("WINMAC_RAY_CLEAN").unwrap_or_default());
    if stage != "compute" || !matches!(mode.trim(), "probes" | "primary" | "both")
        || !crate::metal::on() || !builder::on()
    {
        return None;
    }
    let name = crate::ray_skip::program_name(container)?;
    if !clean_ray_program(mode.trim(), &name) {
        return None;
    }
    let mut options = crate::shader_cache::runtime_options();
    if options.shader_clean == 0 {
        options.shader_clean = winmac_shader::emit::clean::ALL;
    }
    tracing::info!(program = %name, passes = options.shader_clean, "WINMAC_RAY_CLEAN");
    Some(options)
}

/// The fast path is local to ordinary compute and pixel pipelines. Preserve any
/// partial cleanup mask selected for a targeted comparison.
#[cfg(any(windows, test))]
fn m5_exact_options(
    mut base: winmac_shader::emit::Options,
) -> Option<winmac_shader::emit::Options> {
    use winmac_shader::emit::clean;
    if base.f16_host || base.thread_counts || !matches!(base.shader_clean, 0 | clean::ALL) {
        return None;
    }
    base.m5_exact = true;
    base.fast_math = true;
    base.fast_flush = true;
    base.shader_clean = clean::M5_EXACT;
    Some(base)
}

#[cfg(any(windows, test))]
fn m5_uint_options(
    mut opts: winmac_shader::emit::Options,
    stage: &str,
    enabled: bool,
) -> winmac_shader::emit::Options {
    use winmac_shader::emit::clean;
    let stage_ok = stage == "compute"
        || (opts.m5_uint_all && matches!(stage, "pixel" | "mesh" | "vertex"));
    if enabled && stage_ok && opts.m5_exact && opts.shader_clean == clean::M5_EXACT
        && opts.f16_rne && opts.norm_split && opts.fast_math && opts.fast_flush
        && !opts.f16_host && !opts.thread_counts
    {
        opts.shader_clean = clean::M5_UINT;
    }
    opts
}

#[test]
fn m5_uint_only_after_the_complete_compute_opt_in() {
    use winmac_shader::emit::{Options, clean};
    let good = m5_exact_options(Options { norm_split: true, f16_rne: true, ..Options::default() }).unwrap();
    assert_eq!(m5_uint_options(good, "compute", true).shader_clean, clean::M5_UINT);
    assert_eq!(m5_uint_options(good, "compute", false).shader_clean, clean::M5_EXACT);
    for stage in ["pixel", "mesh", "vertex", ""] {
        assert_eq!(m5_uint_options(good, stage, true).shader_clean, clean::M5_EXACT);
    }
    for off in [
        Options { shader_clean: clean::ALL, ..good },
        Options { m5_exact: false, ..good },
        Options { norm_split: false, ..good },
        Options { f16_rne: false, ..good },
        Options { fast_math: false, ..good },
        Options { fast_flush: false, ..good },
        Options { f16_host: true, ..good },
        Options { thread_counts: true, ..good },
    ] {
        assert_eq!(m5_uint_options(off, "compute", true).shader_clean, off.shader_clean);
    }
}

#[test]
fn m5_keeps_special_and_manually_configured_pipelines_unchanged() {
    use winmac_shader::emit::{Options, clean};
    let off = Options::default();
    for stage in ["vertex", "mesh", "geometry", ""] {
        assert!(!crate::mac_switches::m5_stage(stage));
    }
    assert!(!off.m5_exact);
    for other in [
        Options {
            f16_host: true,
            ..off
        },
        Options {
            thread_counts: true,
            ..off
        },
        Options {
            shader_clean: clean::DEAD,
            ..off
        },
    ] {
        assert!(m5_exact_options(other).is_none());
    }
    let active = m5_exact_options(Options {
        f16_rne: true,
        norm_split: true,
        ..off
    })
    .unwrap();
    assert!(active.m5_exact && active.fast_math && active.fast_flush);
    assert!(active.norm_split && active.f16_rne);
    assert_eq!(active.shader_clean, clean::M5_EXACT);
}

/// Cache the first supported program, in the same order as emit::prepare_for.
/// The bools are the translation result and the shader-cache hit, respectively.
/// This pass does not create Metal render or compute pipeline states.
#[cfg(windows)]
pub fn warm_metal_shader(container: &[u8]) -> (bool, bool, &'static str) {
    use winmac_shader::{Container, FourCC, HwStage};
    let stage = (|| {
        let c = Container::parse(container).ok()?;
        let part = c.part(FourCC::DXIL).or(c.part(FourCC::ACCC))?;
        winmac_shader::native_programs(part.data).ok()?.into_iter().find_map(|p| match p.stage {
            HwStage::Vs => Some("vertex"),
            HwStage::Ms => Some("mesh"),
            HwStage::Cs => Some("compute"),
            HwStage::Ps => Some("pixel"),
            _ => None,
        })
    })();
    let Some(stage) = stage else {
        let (result, hit) = crate::shader_cache::host_shader(container);
        return (result.is_ok(), hit, "other");
    };
    let shader = Shader::new(stage, container);
    let options = shader.active_translation_options(container);
    let (result, hit) = translate(stage, container, options);
    (result.is_ok(), hit, stage)
}

/// The translation, and whether it came from the cache.
#[cfg(windows)]
fn translate(
    stage: &str,
    container: &[u8],
    options: Option<winmac_shader::emit::Options>,
) -> (Result<Translated, String>, bool) {
    let options = options.or_else(|| ray_clean_options(stage, container));
    let done = match options {
        Some(options) => crate::shader_cache::host_shader_with(container, options),
        None => crate::shader_cache::host_shader(container),
    };
    // mac (`WINMAC_HAIR_ATOMIC64`): one that comes out with locks and needs none, without them.
    let (host, cached) = crate::hair_atomic::translation(container, options, done);
    crate::corrections::said(|| blake3::hash(container).to_hex()[..16].to_owned());
    (host.and_then(|host| with_resources(container, host)), cached)
}

#[cfg(windows)]
fn with_resources(
    container: &[u8],
    host: winmac_shader::emit::HostShader,
) -> Result<Translated, String> {
    use winmac_shader::{Container, FourCC, HwStage};
    let c = Container::parse(container).map_err(|e| e.to_string())?;
    let program = match c.part(FourCC::DXIL).or(c.part(FourCC::ACCC)) {
        Some(part) => winmac_shader::native_programs(part.data)
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|p| {
                matches!(
                    p.stage,
                    HwStage::Vs | HwStage::Ps | HwStage::Ms | HwStage::Cs
                )
            }),
        None => None,
    };
    let format = program.as_ref().is_some_and(|p| reads_formats(&p.code));
    // mac (`WINMAC_SHADER_REPLACE`): a named program's replacement has its host-computed
    // user-data words after the console layout's own.
    if crate::shader_replace::on()
        && let Some(p) = &program
    {
        crate::shader_replace::note_layout(
            &blake3::hash(container).to_hex()[..16],
            crate::shader_replace::layout_words(&p.layout),
        );
    }
    let used = program.map(|p| p.used).unwrap_or_default();
    Ok(Translated { host, packed: None, used, format }.backed())
}

/// mac (`WINMAC_SHADER_REPLACE`): the shader `s` with its
/// replacement's code and interface in place of its translation's, when the switch names its
/// program and the replacements' folder has a usable file for it. One per program: the
/// replacement is checked and logged once.
#[cfg(windows)]
pub(crate) fn replaced(s: &Arc<Shader>) -> Option<Arc<Shader>> {
    static REPLACED: Mutex<Option<HashMap<([u8; 32], bool), Option<Arc<Shader>>>>> = Mutex::new(None);
    if !crate::shader_replace::names(&s.hash) {
        return None;
    }
    let translated = s.translated()?;
    // The BVH builder's own forms of a program are other translations of it.
    let key = (s.full_hash, s.options.is_some());
    let mut replaced = REPLACED.lock().unwrap_or_else(|e| e.into_inner());
    replaced
        .get_or_insert_with(HashMap::new)
        .entry(key)
        .or_insert_with(|| {
            let (host, _) = crate::shader_replace::apply(&s.hash, s.stage, &translated.complete())?;
            Some(s.with_translation(Translated { host, packed: None, used: translated.used.clone(), format: translated.format }))
        })
        .clone()
}

/// Whether console code has a buffer access with a format; code that
/// does not decode counts as having one.
pub(crate) fn reads_formats(code: &[u8]) -> bool {
    winmac_shader::gfx10::decode(code).map_or(true, |all| {
        all.iter().filter_map(|i| i.name()).any(|n| {
            n.starts_with("tbuffer_") || (n.starts_with("buffer_") && n.contains("_format_"))
        })
    })
}

#[cfg(windows)]
fn link_mesh_outputs() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    // On by default under Wine (D3DMetal): an over-limit mesh pipeline there
    // is made, draws nothing and its submission never completes.
    // mac: and whenever the rows of a linked pair are merged
    // (`merge_mesh_rows`), which is a way of linking.
    *ON.get_or_init(|| {
        merge_mesh_rows() != 0
            || match std::env::var_os("WINMAC_LINK_MESH_OUTPUTS") {
                Some(v) => crate::switch::value_is_on(Some(&v)),
                None => crate::shader_cache::under_wine(),
            }
    })
}

/// macOS port, `WINMAC_MERGE_MESH_ROWS`: a linked mesh and pixel pair also
/// gets each output row that holds several elements as one element (1), or
/// every row as a whole `float4` (2), or as 1 with the rows reordered (3), or
/// as 3 with the clip and cull distances in the last registers (4, a test),
/// or as 4 with the three-component rows first, `float4` rows last (5, a test),
/// or in the order that is smallest by the measured rule, with components
/// the pixel shader never reads left out of the elements around them (6),
/// or as 6 with the clip distances the mesh program writes as a constant
/// that is not negative, which clip nothing, left out (8, exact: the last
/// two ground pairs then fit with the clipper), or as 8 with the clip
/// distances of a pair still over Metal's limit passed as an ordinary
/// element that the pixel shader discards by (7, not exact, and costly
/// where it applies: such a pixel shader loses its early depth test);
/// see `winmac_shader::emit::translate_linked`.
#[cfg(windows)]
pub(crate) fn merge_mesh_rows() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        // On under D3DMetal, whose limit this is for, at level 8: the
        // measured smallest order, and clip distances a mesh program writes
        // as a constant that clips nothing left out of the pair. Exact; all
        // four pairs that were no-ops draw, with the early depth test kept
        // (run 26 November 17:47: no size error, 270 to 350 ms of GPU time
        // in the prison yard, as at level 6). `=7` adds a pixel-shader clip
        // for a pair still over the limit (none now), `=6` is the order
        // alone, `=3` the reorder before the measured rule, `=0` off.
        let default = if crate::shader_cache::under_wine() { 8 } else { 0 };
        std::env::var("WINMAC_MERGE_MESH_ROWS").ok().and_then(|v| v.parse().ok()).filter(|m| *m <= 8).unwrap_or(default)
    })
}

/// The output size, as WinMac counts it, above which a mesh shader is
/// translated again with its pixel shader: Metal's limit, or with
/// `WINMAC_MERGE_MESH_ROWS` a lower mark (`WINMAC_LINK_MESH_OVER`, bytes;
/// 24576 if unset), because D3DMetal counts rows of several elements larger.
#[cfg(windows)]
pub(crate) fn link_mesh_over() -> u32 {
    static OVER: OnceLock<u32> = OnceLock::new();
    *OVER.get_or_init(|| {
        if merge_mesh_rows() == 0 {
            return winmac_shader::emit::METAL_MESH_OUTPUT_BYTES;
        }
        std::env::var("WINMAC_LINK_MESH_OVER").ok().and_then(|v| v.parse().ok()).unwrap_or(24576)
    })
}

#[cfg(any(windows, test))]
fn mesh_prune_opt_from(value: Option<&str>) -> u8 {
    match value.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true" | "depth" | "nops") => 1,
        Some("2" | "gbuf" | "all") => 2,
        Some("3" | "shrink") => 3,
        Some("4" | "shrink12") => 4,
        _ => 0,
    }
}

/// Opt-in Apple10 `metal::mesh` parameter-buffer dead-output pruning (`WINMAC_MESH_PRUNE_OPT`,
/// off by default = `0` for byte-identical baseline):
/// - `1` (`1`/`on`/`true`/`depth`/`nops`): prune depth-only (`PS == None`) Mesh PSOs whose
///   standalone output footprint exceeds `SV_Position`-only (`vertex_bytes > 16 || primitive_bytes > 0`)
///   via `translate_linked(ms, None)` (`45` unique shaders = `63.35%` of Shadow Atlas / Prepass
///   meshlets shrunk from `4..6 KiB` to `2 KiB` + dead UV/attribute buffer-load DCE);
/// - `2` (`2`/`gbuf`/`all`): Mode 1 plus linking/pruning+packing unlinked color `MS+PS` pairs
///   with standalone `vertex_bytes >= 144` (`>= 18 KiB` `metal::mesh` G-Buffer/Ped/Puddle pairs);
/// - `3` (`3`/`shrink`): Mode 2 plus linking `< 144 B/vtx` color `MS+PS` pairs whose exact
///   `OSG1`/`ISG1` `plan_merge` footprint shrinks by `>= 16 B/vtx` (`>= 2,048 B/meshlet` @ 128 vtx —
///   captures `166` pairs / `94.5%` of Mode-2-skipped draws, `9/12` top Decals + CascadeShadows `-50%`);
/// - `4` (`4`/`shrink12`): Mode 2 plus linking `< 144 B/vtx` color `MS+PS` pairs shrinking by
///   `>= 12 B/vtx` (`>= 1,536 B/meshlet` — captures `272` pairs / `99.1%` of skipped draws, adding
///   skinned alpha-tested CascadeShadows).
#[cfg(windows)]
pub(crate) fn mesh_prune_opt() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = mesh_prune_opt_from(std::env::var("WINMAC_MESH_PRUNE_OPT").ok().as_deref());
        if mode != 0 {
            tracing::info!(
                mode,
                "WINMAC_MESH_PRUNE_OPT: Apple10 mesh parameter-buffer dead-output pruning enabled"
            );
        }
        mode
    })
}

#[cfg(any(windows, test))]
pub(crate) fn keep_mesh_container_for_link(
    o: &winmac_shader::emit::MeshOutputs,
    over_bytes: u32,
    prune_mode: u8,
) -> bool {
    o.bytes() > over_bytes
        || (prune_mode >= 1 && (o.vertex_bytes > 16 || o.primitive_bytes > 0))
}

#[cfg(any(windows, test))]
pub(crate) fn should_link_mesh_pair(
    o: &winmac_shader::emit::MeshOutputs,
    has_ps: bool,
    over_bytes: u32,
    prune_mode: u8,
    link_vertex_savings: impl FnOnce() -> u32,
) -> bool {
    if o.bytes() > over_bytes
        || (prune_mode >= 1 && !has_ps && (o.vertex_bytes > 16 || o.primitive_bytes > 0))
        || (prune_mode >= 2 && has_ps && o.vertex_bytes >= 144)
    {
        return true;
    }
    if prune_mode >= 3 && has_ps && o.vertex_bytes > 16 {
        let min_savings = if prune_mode >= 4 { 12 } else { 16 };
        return link_vertex_savings() >= min_savings;
    }
    false
}

#[cfg(windows)]
pub(crate) fn mesh_pair_vertex_savings(ms: &Shader, ps: Option<&Shader>) -> u32 {
    let (Some(ms_t), Some(ps_t)) = (ms.translated(), ps.and_then(Shader::translated)) else {
        return 0;
    };
    winmac_shader::emit::mesh_link_vertex_savings(
        ms_t.dxil(),
        ps_t.dxil(),
        merge_mesh_rows(),
    )
}

/// Whether a mesh pipeline whose outputs are still over Metal's 32 KiB after
/// linking is refused rather than made. On by default under Wine: on
/// D3DMetal (3.0 and 4.0 beta 3) such a pipeline hangs the queue for good,
/// and the title's watchdog then ends the run. Its draws are
/// dropped instead. `WINMAC_MESH_OVER_LIMIT=1` makes it anyway.
#[cfg(windows)]
pub(crate) fn refuse_over_limit_mesh() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| match std::env::var_os("WINMAC_MESH_OVER_LIMIT") {
        Some(v) => !crate::switch::value_is_on(Some(&v)),
        None => crate::shader_cache::under_wine(),
    })
}

#[cfg(windows)]
struct LinkedPair {
    mesh: Arc<Shader>,
    pixel: Option<Arc<Shader>>,
}

#[cfg(windows)]
type LinkedKey = ([u8; 32], Option<[u8; 32]>);

#[cfg(windows)]
impl Shader {
    fn with_translation(&self, translated: Translated) -> Arc<Shader> {
        let cell = OnceLock::new();
        let _ = cell.set(Some(translated));
        Arc::new(Shader {
            stage: self.stage,
            hash: self.hash.clone(),
            full_hash: self.full_hash,
            size: self.size,
            container: Mutex::new(Vec::new()),
            spilled: OnceLock::new(),
            translated: cell,
            options: self.options,
            early_compute_no_auto: self.early_compute_no_auto,
            mid_compute_no_auto: self.mid_compute_no_auto,
        })
    }
}

/// Resolves per-stage M5 options for `translate_linked` (`WINMAC_M5_LINKED=1`).
/// When `linked_m5` is false, preserves the exact baseline (`base` unchanged).
/// When true, applies each stage's M5 opt-in independently while respecting
/// shader replacements and explicit per-shader options.
#[cfg(any(windows, test))]
#[allow(clippy::too_many_arguments)]
fn linked_stage_options(
    base: winmac_shader::emit::Options,
    stage: &str,
    linked_m5: bool,
    stage_m5: bool,
    replaced: bool,
    m5_uint_all: bool,
    m5_unsigned: bool,
    m5_float_opt: u8,
    m5_wide_window: u8,
    m5_remat_ro: u8,
    m5_narrow16: u8,
    m5_med3: bool,
    m5_float_clean: u8,
    m5_light_descalar: u8,
    m5_addr_wide_v2: bool,
    m5_lds_opt: bool,
    m5_stride_licm: bool,
    m5_ps_waterfall: bool,
    m5_lazy_mat_sink: bool,
    m5_gather_opt: u8,
) -> winmac_shader::emit::Options {
    if !linked_m5 || !stage_m5 || replaced {
        return base;
    }
    m5_exact_options(base).map_or(base, |mut opts| {
        opts.m5_uint_all = m5_uint_all;
        let mut opts = m5_uint_options(opts, stage, m5_unsigned || opts.m5_uint_all);
        opts.m5_float_opt = m5_float_opt;
        opts.m5_wide_window = m5_wide_window;
        opts.m5_remat_ro = m5_remat_ro;
        opts.m5_narrow16 = m5_narrow16;
        opts.m5_med3 = m5_med3;
        opts.m5_float_clean = m5_float_clean;
        opts.m5_light_descalar = if stage == "pixel" && m5_light_descalar >= 3 {
            m5_light_descalar
        } else {
            0
        };
        opts.m5_addr_wide_v2 = m5_addr_wide_v2;
        opts.m5_lds_opt = m5_lds_opt;
        opts.m5_stride_licm = m5_stride_licm;
        opts.m5_ps_waterfall = stage == "pixel" && m5_ps_waterfall;
        opts.m5_lazy_mat_sink = m5_lazy_mat_sink;
        opts.m5_gather_opt = m5_gather_opt;
        opts
    })
}

#[cfg(test)]
mod linked_m5_options_tests {
    use super::*;

    #[test]
    fn linked_stage_options_preserves_baseline_when_off_and_applies_stage_knobs_when_on() {
        use winmac_shader::emit::{Options, clean};
        let base = Options { norm_split: true, f16_rne: true, ..Options::default() };
        let off = linked_stage_options(
            base, "pixel", false, true, false, true, true, 4, 8, 4, 4, true, 4, 3, true, true, true, true, true, 2,
        );
        assert_eq!(off.shader_clean, 0);
        assert!(!off.m5_exact && !off.m5_ps_waterfall && !off.m5_lazy_mat_sink && off.m5_gather_opt == 0 && off.m5_light_descalar == 0);

        let ps_on = linked_stage_options(
            base, "pixel", true, true, false, true, true, 4, 8, 4, 4, true, 4, 3, true, true, true, true, true, 2,
        );
        assert!(ps_on.m5_exact && ps_on.fast_math && ps_on.fast_flush);
        assert_eq!(ps_on.shader_clean, clean::M5_UINT);
        assert!(ps_on.m5_uint_all && ps_on.m5_stride_licm && ps_on.m5_ps_waterfall && ps_on.m5_lazy_mat_sink);
        assert_eq!(ps_on.m5_gather_opt, 2);
        assert_eq!(ps_on.m5_light_descalar, 3);
        assert_eq!(ps_on.m5_float_clean, 4);

        let ps_exact_only = linked_stage_options(
            base, "pixel", true, true, false, false, true, 4, 8, 4, 4, true, 4, 3, true, true, true, true, true, 1,
        );
        assert_eq!(ps_exact_only.shader_clean, clean::M5_EXACT);

        let ms_on = linked_stage_options(
            base, "mesh", true, true, false, true, true, 4, 8, 4, 4, true, 4, 3, true, true, true, true, true, 2,
        );
        assert!(ms_on.m5_exact && ms_on.m5_stride_licm && ms_on.m5_addr_wide_v2 && ms_on.m5_lds_opt && ms_on.m5_lazy_mat_sink);
        assert_eq!(ms_on.m5_gather_opt, 2);
        assert_eq!(ms_on.shader_clean, clean::M5_UINT);
        assert!(!ms_on.m5_ps_waterfall, "ps_waterfall must stay off for mesh stage");
        assert_eq!(ms_on.m5_light_descalar, 0, "light_descalar must stay off for mesh stage");

        let repl = linked_stage_options(
            base, "pixel", true, true, true, true, true, 4, 8, 4, 4, true, 4, 3, true, true, true, true, true, 2,
        );
        assert!(!repl.m5_exact && repl.shader_clean == 0);
    }
}

#[cfg(any(windows, test))]
#[allow(clippy::too_many_arguments)]
fn apply_linked_m5_post_opts(
    mut mo: winmac_shader::emit::Options,
    mut po: winmac_shader::emit::Options,
    linked_m5: bool,
    skin_unorm8: bool,
    lazy_mat_sink_v2: bool,
    raw_or: u8,
    waterfall_v2: bool,
    coil_all: u8,
    remat_cheap: bool,
) -> (winmac_shader::emit::Options, winmac_shader::emit::Options) {
    if linked_m5 {
        if skin_unorm8 {
            if mo.m5_exact {
                mo.m5_skin_unorm8 = true;
            }
            if po.m5_exact {
                po.m5_skin_unorm8 = true;
            }
        }
        if lazy_mat_sink_v2 {
            if mo.m5_exact {
                mo.m5_lazy_mat_sink_v2 = true;
            }
            if po.m5_exact {
                po.m5_lazy_mat_sink_v2 = true;
            }
        }
        if raw_or >= 2 {
            if mo.m5_exact {
                mo.m5_raw_or = raw_or;
            }
            if po.m5_exact {
                po.m5_raw_or = raw_or;
            }
        }
        if waterfall_v2 {
            if mo.m5_exact {
                mo.m5_waterfall_v2 = true;
            }
            if po.m5_exact {
                po.m5_waterfall_v2 = true;
            }
        }
        if coil_all != 0 {
            // `coil_all == 4` (`lowcs`) clamps PS/MS to proven mode `2` (zero cache churn on MS/PS).
            let ps_ms_coil = if coil_all == 4 { 2 } else { coil_all };
            if mo.m5_exact {
                mo.m5_coil_all = ps_ms_coil;
            }
            if po.m5_exact {
                po.m5_coil_all = ps_ms_coil;
            }
        }
        if remat_cheap {
            if mo.m5_exact {
                mo.m5_remat_cheap = true;
            }
            if po.m5_exact {
                po.m5_remat_cheap = true;
            }
        }
    }
    (mo, po)
}

#[cfg(test)]
mod linked_m5_lazy_mat_sink_v2_tests {
    use super::apply_linked_m5_post_opts;
    use winmac_shader::emit::Options;

    #[test]
    fn propagates_lazy_mat_sink_v2_only_when_linked_m5_and_m5_exact() {
        let exact = Options { m5_exact: true, ..Options::default() };
        let plain = Options::default();

        let (mo, po) = apply_linked_m5_post_opts(exact, plain, true, true, true, 2, true, 2, true);
        assert!(
            mo.m5_skin_unorm8
                && mo.m5_lazy_mat_sink_v2
                && mo.m5_raw_or == 2
                && mo.m5_waterfall_v2
                && mo.m5_coil_all == 2
                && mo.m5_remat_cheap
        );
        assert!(
            !po.m5_skin_unorm8
                && !po.m5_lazy_mat_sink_v2
                && po.m5_raw_or == 0
                && !po.m5_waterfall_v2
                && po.m5_coil_all == 0
                && !po.m5_remat_cheap
        );

        let (mo_c, po_c) =
            apply_linked_m5_post_opts(exact, exact, true, false, false, 1, false, 0, false);
        assert_eq!(mo_c.m5_raw_or, 0, "m5_raw_or=1 is compute-only and must not enter linked MS/PS cache key");
        assert_eq!(po_c.m5_raw_or, 0);
        assert!(!mo_c.m5_waterfall_v2 && !po_c.m5_waterfall_v2);
        assert_eq!(mo_c.m5_coil_all, 0);
        assert_eq!(po_c.m5_coil_all, 0);
        assert!(!mo_c.m5_remat_cheap && !po_c.m5_remat_cheap);

        let (mo_off, po_off) =
            apply_linked_m5_post_opts(exact, exact, false, true, true, 2, true, 1, true);
        assert!(!mo_off.m5_lazy_mat_sink_v2 && !po_off.m5_lazy_mat_sink_v2);
        assert!(!mo_off.m5_waterfall_v2 && !po_off.m5_waterfall_v2);
        assert_eq!(mo_off.m5_raw_or, 0);
        assert_eq!(po_off.m5_raw_or, 0);
        assert_eq!(mo_off.m5_coil_all, 0);
        assert_eq!(po_off.m5_coil_all, 0);
        assert!(!mo_off.m5_remat_cheap && !po_off.m5_remat_cheap);
    }
}

#[cfg(any(windows, test))]
fn apply_linked_m5_w7_opts(
    mut mo: winmac_shader::emit::Options,
    mut po: winmac_shader::emit::Options,
    linked_m5: bool,
    raw_coalesce_v2: bool,
    wrlf_opt: u8,
) -> (winmac_shader::emit::Options, winmac_shader::emit::Options) {
    if linked_m5 {
        if raw_coalesce_v2 {
            if mo.m5_exact {
                mo.m5_raw_coalesce_v2 = true;
            }
            if po.m5_exact {
                po.m5_raw_coalesce_v2 = true;
            }
        }
        if wrlf_opt != 0 {
            if mo.m5_exact {
                mo.m5_wrlf_opt = wrlf_opt;
            }
            if po.m5_exact {
                po.m5_wrlf_opt = wrlf_opt;
            }
        }
    }
    (mo, po)
}

#[cfg(any(windows, test))]
fn apply_linked_m5_norm_class_opt(
    mut mo: winmac_shader::emit::Options,
    mut po: winmac_shader::emit::Options,
    linked_m5: bool,
    norm_class_opt: bool,
) -> (winmac_shader::emit::Options, winmac_shader::emit::Options) {
    if linked_m5 && norm_class_opt {
        if mo.m5_exact {
            mo.m5_norm_class_opt = true;
        }
        if po.m5_exact {
            po.m5_norm_class_opt = true;
        }
    }
    (mo, po)
}

#[cfg(any(windows, test))]
fn apply_linked_m5_v13_opts(
    mut mo: winmac_shader::emit::Options,
    mut po: winmac_shader::emit::Options,
    linked_m5: bool,
    opt_gvn: bool,
    flush_prod: bool,
) -> (winmac_shader::emit::Options, winmac_shader::emit::Options) {
    if linked_m5 {
        if opt_gvn {
            if mo.m5_exact {
                mo.m5_opt_gvn = true;
            }
            if po.m5_exact {
                po.m5_opt_gvn = true;
            }
        }
        if flush_prod {
            if mo.m5_exact {
                mo.m5_flush_prod = true;
            }
            if po.m5_exact {
                po.m5_flush_prod = true;
            }
        }
    }
    (mo, po)
}

#[cfg(test)]
mod linked_m5_w7_opts_tests {
    use super::apply_linked_m5_w7_opts;
    use winmac_shader::emit::Options;

    #[test]
    fn propagates_w7_opts_only_when_linked_m5_and_m5_exact() {
        let exact = Options { m5_exact: true, ..Options::default() };
        let plain = Options::default();
        let (mo, po) = apply_linked_m5_w7_opts(exact, plain, true, true, 2);
        assert!(mo.m5_raw_coalesce_v2 && mo.m5_wrlf_opt == 2);
        assert!(!po.m5_raw_coalesce_v2 && po.m5_wrlf_opt == 0);

        let (mo_off, po_off) = apply_linked_m5_w7_opts(exact, exact, false, true, 2);
        assert!(!mo_off.m5_raw_coalesce_v2 && mo_off.m5_wrlf_opt == 0);
        assert!(!po_off.m5_raw_coalesce_v2 && po_off.m5_wrlf_opt == 0);

        // Wave 8 `coil_all=4` clamps linked MS/PS cleanly to `2` (zero MS/PS cache churn!).
        let (mo4, po4) = super::apply_linked_m5_post_opts(exact, exact, true, false, false, 0, false, 4, false);
        assert_eq!(mo4.m5_coil_all, 2);
        assert_eq!(po4.m5_coil_all, 2);

        let (mo_nc, po_nc) = super::apply_linked_m5_norm_class_opt(exact, plain, true, true);
        assert!(mo_nc.m5_norm_class_opt && !po_nc.m5_norm_class_opt);

        let (mo_nc_off, po_nc_off) = super::apply_linked_m5_norm_class_opt(exact, exact, false, true);
        assert!(!mo_nc_off.m5_norm_class_opt && !po_nc_off.m5_norm_class_opt);
        let (mo_v13, po_v13) = super::apply_linked_m5_v13_opts(exact, plain, true, true, true);
        assert!(mo_v13.m5_opt_gvn && mo_v13.m5_flush_prod);
        assert!(!po_v13.m5_opt_gvn && !po_v13.m5_flush_prod);
        let (mo_v13_off, po_v13_off) =
            super::apply_linked_m5_v13_opts(exact, exact, false, true, true);
        assert!(!mo_v13_off.m5_opt_gvn && !mo_v13_off.m5_flush_prod);
        assert!(!po_v13_off.m5_opt_gvn && !po_v13_off.m5_flush_prod);
    }
}

/// Telemetry counter for `WINMAC_M5_LINKED=1` linked `MS+PS` pairs translated with M5 options.
#[cfg(windows)]
static LINKED_M5_COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Re-translates a mesh shader together with its paired pixel shader (if any)
/// so arbitrary mesh outputs unread by the pixel shader are pruned under
/// Metal's 32 KiB mesh output limit (`winmac_shader::emit::METAL_MESH_OUTPUT_BYTES`).
#[cfg(windows)]
pub(crate) fn translate_linked(
    ms: &Shader,
    ps: Option<&Shader>,
) -> Option<(Arc<Shader>, Option<Arc<Shader>>)> {
    static LINKED: Mutex<Option<HashMap<LinkedKey, Option<LinkedPair>>>> = Mutex::new(None);
    let key = (ms.full_hash, ps.map(|p| p.full_hash));
    if let Some(hit) = LINKED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|m| m.get(&key))
    {
        return hit
            .as_ref()
            .map(|pair| (pair.mesh.clone(), pair.pixel.clone()));
    }
    let base = crate::shader_cache::runtime_options();
    let linked_m5 = crate::metal::on() && crate::mac_switches::m5_linked();
    let resolve_stage = |shader: &Shader| -> winmac_shader::emit::Options {
        if !linked_m5 {
            return base;
        }
        shader.options.unwrap_or_else(|| {
            linked_stage_options(
                base,
                shader.stage,
                linked_m5,
                crate::mac_switches::m5_stage(shader.stage),
                crate::shader_replace::names(&shader.hash),
                crate::mac_switches::m5_uint_all(),
                crate::mac_switches::m5_unsigned(),
                crate::mac_switches::m5_float_opt(),
                crate::mac_switches::m5_wide_window(),
                crate::mac_switches::m5_remat_ro(),
                crate::mac_switches::m5_narrow16(),
                crate::mac_switches::m5_med3(),
                crate::mac_switches::m5_float_clean(),
                crate::mac_switches::m5_light_descalar(),
                crate::mac_switches::m5_addr_wide_v2(),
                crate::mac_switches::m5_lds_opt(),
                crate::mac_switches::m5_stride_licm(),
                crate::mac_switches::m5_ps_waterfall(),
                crate::mac_switches::m5_lazy_mat_sink(),
                crate::mac_switches::m5_gather_opt(),
            )
        })
    };
    let mesh_options = resolve_stage(ms);
    let pixel_options = match ps {
        Some(p) => resolve_stage(p),
        None => mesh_options,
    };
    let (mesh_options, pixel_options) = apply_linked_m5_post_opts(
        mesh_options,
        pixel_options,
        linked_m5,
        crate::mac_switches::m5_skin_unorm8(),
        crate::mac_switches::m5_lazy_mat_sink_v2(),
        crate::mac_switches::m5_raw_or(),
        crate::mac_switches::m5_waterfall_v2(),
        crate::mac_switches::m5_coil_all(),
        crate::mac_switches::m5_remat_cheap(),
    );
    let (mesh_options, pixel_options) = apply_linked_m5_w7_opts(
        mesh_options,
        pixel_options,
        linked_m5,
        crate::mac_switches::m5_raw_coalesce_v2(),
        crate::mac_switches::m5_wrlf_opt(),
    );
    let (mesh_options, pixel_options) = apply_linked_m5_norm_class_opt(
        mesh_options,
        pixel_options,
        linked_m5,
        crate::mac_switches::m5_norm_class_opt(),
    );
    let (mesh_options, pixel_options) = apply_linked_m5_v13_opts(
        mesh_options,
        pixel_options,
        linked_m5,
        crate::mac_switches::m5_opt_gvn(),
        crate::mac_switches::m5_flush_prod(),
    );
    // mac (`WINMAC_HAIR_ATOMIC64`): a pixel program that needs no locks alone needs none beside its mesh program.
    let own_atomics = crate::hair_atomic::on()
        && ps.is_some_and(|p| p.translated().is_some() && crate::hair_atomic::is_own(&p.full_hash));
    let pixel_options = if own_atomics { crate::hair_atomic::own_options(pixel_options) } else { pixel_options };
    // A corrected program's pair has a key of its own, as the program alone has (`crate::corrections`).
    let mesh_key = crate::corrections::linked(&ms.full_hash);
    let pixel_key = ps.map(|p| crate::corrections::linked(&p.full_hash));
    let (translated, from_cache) = crate::shader_cache::host_linked_with(
        &mesh_key,
        pixel_key.as_ref(),
        mesh_options,
        if ps.is_some() && pixel_options.m5_exact && crate::mac_switches::m5_abort_no_discard() {
            winmac_shader::emit::Options {
                m5_abort_no_discard: true,
                ..pixel_options
            }
        } else {
            pixel_options
        },
        merge_mesh_rows(),
        || {
            let load_stage = |s: &Shader| {
                let bytes = s.container.lock().unwrap_or_else(|e| e.into_inner());
                if !bytes.is_empty() {
                    bytes.clone()
                } else if let (Some(full), Some(dir)) = (s.spilled.get(), SPILL_DIR.get()) {
                    crate::read_file(&spill_path(dir, full)).unwrap_or_default()
                } else {
                    Vec::new()
                }
            };
            (load_stage(ms), ps.map(load_stage))
        },
    );
    crate::corrections::said(|| format!("{} {}", ms.hash, ps.map_or("", |p| p.hash.as_str())));
    if linked_m5 && translated.is_ok() && (mesh_options.m5_exact || pixel_options.m5_exact) {
        let n = LINKED_M5_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if n == 1 || n == 64 || n == 128 || n == 240 || n % 256 == 0 {
            tracing::info!(
                linked_m5_pairs = n,
                mesh_m5 = mesh_options.m5_exact,
                pixel_m5 = pixel_options.m5_exact,
                from_cache,
                "WINMAC_M5_LINKED: linked mesh/pixel pairs translated with M5 compiler stack"
            );
        }
    }
    let result = match translated {
        Ok((ms_host, ps_host)) => {
            let outputs = winmac_shader::emit::mesh_outputs(&ms_host.dxil);
            let ms_bytes = outputs.map(|o| o.bytes());
            // Metal's own count (`MeshOutputs::metal_bytes`, measured):
            // what D3DMetal refuses the pipeline for when it is over.
            let metal_bytes = outputs.map(|o| o.metal_bytes());
            let ms_used = ms.translated()?.used.clone();
            let ms_format = ms.translated()?.format;
            let mesh = ms.with_translation(Translated {
                host: ms_host,
                packed: None,
                used: ms_used,
                format: ms_format,
            }.backed());
            let pixel = match (ps, ps_host) {
                (Some(p), Some(mut host)) => Some(p.with_translation(Translated {
                    // The locks' buffer stays among the root arguments (`crate::hair_atomic`).
                    host: { host.view_marks |= own_atomics; host },
                    packed: None,
                    used: p.translated()?.used.clone(),
                    format: p.translated()?.format,
                }.backed())),
                _ => None,
            };
            tracing::info!(
                mesh = %ms.hash,
                pixel = ps.map_or("none", |p| p.hash.as_str()),
                bytes = ms_bytes,
                metal_bytes,
                from_cache,
                "mesh and pixel linked under 32 KiB output budget"
            );
            if metal_bytes.is_some_and(|b| b > winmac_shader::emit::METAL_MESH_OUTPUT_BYTES) {
                tracing::warn!(
                    mesh = %ms.hash,
                    pixel = ps.map_or("none", |p| p.hash.as_str()),
                    metal_bytes,
                    "linked mesh outputs are over Metal's 32768 bytes: under D3DMetal the pipeline draws nothing"
                );
            }
            Some(LinkedPair { mesh, pixel })
        }
        Err(e) => {
            tracing::warn!(
                mesh = %ms.hash,
                pixel = ps.map_or("none", |p| p.hash.as_str()),
                error = %e,
                "linked mesh/pixel translation failed; using standalone translation"
            );
            None
        }
    };
    let out = result
        .as_ref()
        .map(|pair| (pair.mesh.clone(), pair.pixel.clone()));
    LINKED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(key, result);
    out
}

/// Telemetry counters `[direct_vs_translated, direct_pipelines_made, direct_vs_skipped]`
/// for `WINMAC_RECT_DIRECT_VS=1`.
#[cfg(windows)]
static RECT_DIRECT_STATS: [std::sync::atomic::AtomicU64; 3] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 3];

#[cfg(windows)]
fn note_rect_direct_skip(vs_hash: &str, reason: &'static str) {
    let n = RECT_DIRECT_STATS[2].fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if n <= 16 || n % 64 == 0 {
        tracing::info!(
            vs = %vs_hash,
            reason,
            direct_vs_skipped = n,
            "WINMAC_RECT_DIRECT_VS: skipped direct rectangle VS, falling back to geometry shader"
        );
    }
}

#[cfg(windows)]
pub(crate) fn note_rect_direct_pipeline() {
    let n = RECT_DIRECT_STATS[1].fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if n == 1 || n == 64 || n == 244 || n % 256 == 0 {
        tracing::info!(
            direct_pipelines = n,
            direct_vs_translated = RECT_DIRECT_STATS[0].load(std::sync::atomic::Ordering::Relaxed),
            direct_vs_skipped = RECT_DIRECT_STATS[2].load(std::sync::atomic::Ordering::Relaxed),
            "WINMAC_RECT_DIRECT_VS: direct 1-stage VS+PS rectangle pipelines active"
        );
    }
}

/// Re-translates a no-VB `RECTANGLE_LIST` vertex shader (`WINMAC_RECT_DIRECT_VS=1`, R14)
/// into a direct 6-vertex-per-rect `MTLPrimitiveTypeTriangle` vertex shader, bypassing
/// 2-stage MSC `Object+Mesh` geometry-shader emulation.
/// Cached by `(vs.full_hash, flat_mask)` so the few vertex shaders of tiled lighting translate
/// only once each across all their pipelines. Returns `None` if ineligible (falls
/// back cleanly to `rectangle_gs_strip` / `rectangle_gs`).
#[cfg(windows)]
pub(crate) fn translate_rect_direct_vs(
    vs: &Shader,
    ps_dxil: Option<&[u8]>,
) -> Option<Arc<Shader>> {
    static DIRECT_VS: Mutex<Option<HashMap<([u8; 32], u128), Option<Arc<Shader>>>>> =
        Mutex::new(None);
    let Some(flat_mask) = winmac_shader::emit::rect_direct_flat_mask(ps_dxil) else {
        note_rect_direct_skip(&vs.hash, "ps_flat_mask");
        return None;
    };
    let key = (vs.full_hash, flat_mask);
    if let Some(hit) = DIRECT_VS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|m| m.get(&key))
    {
        return hit.clone();
    }
    let console_vs = {
        let bytes = vs.container.lock().unwrap_or_else(|e| e.into_inner());
        if !bytes.is_empty() {
            bytes.clone()
        } else if let (Some(full), Some(dir)) = (vs.spilled.get(), SPILL_DIR.get()) {
            crate::read_file(&spill_path(dir, full)).unwrap_or_default()
        } else {
            Vec::new()
        }
    };
    if console_vs.is_empty() {
        note_rect_direct_skip(&vs.hash, "empty_console_vs");
        return None;
    }
    let opts = vs.options.unwrap_or_else(|| {
        let base = ray_clean_options("vertex", &console_vs)
            .unwrap_or_else(crate::shader_cache::runtime_options);
        if crate::metal::on()
            && crate::mac_switches::m5_stage("vertex")
            && !crate::shader_replace::names(&vs.hash)
        {
            m5_exact_options(base).map_or(base, |mut o| {
                o.m5_uint_all = crate::mac_switches::m5_uint_all();
                let mut o = m5_uint_options(
                    o,
                    "vertex",
                    crate::mac_switches::m5_unsigned() || o.m5_uint_all,
                );
                o.m5_float_opt = crate::mac_switches::m5_float_opt();
                o.m5_wide_window = crate::mac_switches::m5_wide_window();
                o.m5_remat_ro = crate::mac_switches::m5_remat_ro();
                o.m5_narrow16 = crate::mac_switches::m5_narrow16();
                o.m5_med3 = crate::mac_switches::m5_med3();
                o.m5_float_clean = crate::mac_switches::m5_float_clean();
                o.m5_skin_unorm8 = crate::mac_switches::m5_skin_unorm8();
                o.m5_addr_wide_v2 = crate::mac_switches::m5_addr_wide_v2();
                o.m5_lds_opt = crate::mac_switches::m5_lds_opt();
                o.m5_stride_licm = crate::mac_switches::m5_stride_licm();
                o.m5_lazy_mat_sink = crate::mac_switches::m5_lazy_mat_sink();
                o.m5_lazy_mat_sink_v2 = crate::mac_switches::m5_lazy_mat_sink_v2();
                o.m5_gather_opt = crate::mac_switches::m5_gather_opt();
                let raw_or = crate::mac_switches::m5_raw_or();
                if raw_or >= 2 {
                    o.m5_raw_or = raw_or;
                }
                o.m5_waterfall_v2 = crate::mac_switches::m5_waterfall_v2();
                o.m5_remat_cheap = crate::mac_switches::m5_remat_cheap();
                o.m5_raw_coalesce_v2 = crate::mac_switches::m5_raw_coalesce_v2();
                o.m5_wrlf_opt = crate::mac_switches::m5_wrlf_opt();
                o.m5_norm_class_opt = crate::mac_switches::m5_norm_class_opt();
                o.m5_opt_gvn = crate::mac_switches::m5_opt_gvn();
                o.m5_flush_prod = crate::mac_switches::m5_flush_prod();
                o
            })
        } else {
            base
        }
    });
    crate::corrections::ready();
    let made = winmac_shader::emit::translate_rect_direct_vs_with_reason(&console_vs, ps_dxil, opts);
    crate::corrections::said(|| vs.hash.clone());
    let result = match made {
        Ok(Ok(host)) => {
            let orig = vs.translated()?;
            let direct = vs.with_translation(Translated {
                host,
                packed: None,
                used: orig.used.clone(),
                format: orig.format,
            });
            let n = RECT_DIRECT_STATS[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            if n <= 8 || n % 32 == 0 {
                tracing::info!(
                    vs = %vs.hash,
                    flat_mask = format_args!("{flat_mask:#x}"),
                    direct_vs_translated = n,
                    "WINMAC_RECT_DIRECT_VS: translated direct 1-stage rectangle VS"
                );
            }
            Some(direct)
        }
        Ok(Err(why)) => {
            note_rect_direct_skip(&vs.hash, why);
            None
        }
        Err(e) => {
            tracing::warn!(
                vs = %vs.hash,
                error = %e,
                "WINMAC_RECT_DIRECT_VS: direct rectangle VS translation failed, falling back to geometry shader"
            );
            None
        }
    };
    DIRECT_VS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(key, result.clone());
    result
}

#[repr(C)]
struct Pipeline {
    object: Object,
    packet: [u32; 8],
    /// Each used stage's container.
    shaders: Vec<Arc<Shader>>,
    /// Whether a list has bound it yet (its shaders are logged then).
    bound: std::sync::atomic::AtomicBool,
    /// What its host pipeline is made from, and the host pipeline once made
    /// (by a worker: the title may release the pipeline meanwhile).
    #[cfg(windows)]
    host: Arc<make::Pending>,
    /// Whether it is one of the title's acceleration-structure builder's
    /// ([`builder`]).
    #[cfg(windows)]
    builder: bool,
    /// A builder pipeline's form for dispatches counted in threads
    /// (`WINMAC_BVH_BUILDER=1`, [`builder::forms`]); None otherwise.
    #[cfg(windows)]
    threads: Option<builder::ThreadForm>,
    /// What its programs are to the ambient stand-in ([`crate::ambient`]):
    /// bits, 0 for nothing (always while the stand-in is off).
    #[cfg(windows)]
    ambient: u8,
    /// Which ray passes `WINMAC_RAY_SKIP` leaves out it is, by bits
    /// ([`ray_pass_left_out`]): 0 for none (always while it is off, unless
    /// `WINMAC_AB` flips it: then what either side leaves out; and for the
    /// programs the ambient stand-in works after).
    #[cfg(windows)]
    ray_pass: u8,
    /// mac: whether its program is the one `WINMAC_ALPHA_LIGHT` works
    /// after ([`alpha_light`]; always false while it is off).
    #[cfg(windows)]
    alpha_light: bool,
}
const _: () = assert!(offset_of!(Pipeline, packet) == 0x10);

/// Stage names, in description order.
const GRAPHICS_STAGES: [&str; 5] = ["vertex", "pixel", "domain", "hull", "geometry"];

/// A title pipeline whose Metal pipeline is `metal`, for tests of what lists record; never freed.
#[cfg(all(test, windows))]
pub(crate) fn for_test(metal: metal::MetalPipeline) -> This {
    of_test(make::Pending::for_test(metal))
}

/// One made of `shaders` and `state` as the title's are, for tests that draw; never freed.
#[cfg(all(test, windows))]
pub(crate) fn drawn_for_test(shaders: Vec<Arc<Shader>>, state: host::GraphicsState) -> This {
    of_test(make::Pending::new(shaders, Some(Arc::new(state)), &[]))
}

#[cfg(all(test, windows))]
fn of_test(host: make::Pending) -> This {
    Box::into_raw(Box::new(Pipeline {
        object: Object::new(&FUNCTIONS),
        packet: [0; 8],
        shaders: Vec::new(),
        bound: true.into(),
        host: Arc::new(host),
        builder: false,
        threads: None,
        ambient: 0,
        ray_pass: 0,
        alpha_light: false,
    })) as This
}

fn pipeline<'a>(this: This) -> &'a Pipeline {
    // SAFETY: the title passes one of our pipelines.
    unsafe { &*this.cast::<Pipeline>() }
}

/// List method: logs each pipeline's shaders the first time a list binds
/// it, so a run lists the shaders its frames need first.
pub(crate) fn bound(this: This) {
    if this.is_null() {
        return;
    }
    let p = pipeline(this);
    if p.bound.load(std::sync::atomic::Ordering::Relaxed)
        || p.bound.swap(true, std::sync::atomic::Ordering::Relaxed)
    {
        return;
    }
    let frame = crate::frame::current();
    for shader in &p.shaders {
        tracing::info!(pipeline = ?this, frame, stage = shader.stage, size = shader.size, hash = %shader.hash, "first bind");
    }
}

/// mac (`WINMAC_MASK_COUNT`, `crate::mask_count`): the hash of `this`'s
/// `stage` shader as the pipeline lines print it, as a number; `None` for a
/// null pipeline or a stage it does not have.
pub(crate) fn stage_hash(this: This, stage: &str) -> Option<u64> {
    if this.is_null() {
        return None;
    }
    let shader = pipeline(this).shaders.iter().find(|s| s.stage == stage)?;
    u64::from_str_radix(&shader.hash, 16).ok()
}

/// The host pipeline of a title pipeline; `None` if it is skipped, one of its
/// shaders does not translate, the host refuses it, or it is still being made
/// (its first use starts that, see [`make`]).
#[cfg(windows)]
pub(crate) fn host_pipeline<'a>(this: This) -> Option<&'a host::HostPipeline> {
    if this.is_null() {
        return None;
    }
    make::ready(&pipeline(this).host)
}

/// The Metal pipeline of a title pipeline (`WINMAC_GPU=metal`).
#[cfg(windows)]
pub(crate) fn metal_pipeline<'a>(this: This) -> Option<&'a metal::MetalPipeline> {
    if this.is_null() {
        return None;
    }
    make::ready_metal(&pipeline(this).host)
}

/// mac: the handle to draw into a pass's `targets` with, `p` being the Metal pipeline of the title pipeline
/// `this`: its own, or that of the one made again for their formats if it does not fit ([`targets`]).
#[cfg(windows)]
pub(crate) fn metal_handle(this: This, p: &metal::MetalPipeline, targets: targets::Bound) -> crate::metal::Handle {
    if p.targets.fits(targets) {
        return p.handle;
    }
    make::fitting(&pipeline(this).host, targets.formats).unwrap_or(p.handle)
}

/// How a dispatch counted in threads (`DispatchX` with flag 0x20) runs
/// with the title pipeline.
#[cfg(windows)]
pub(crate) enum Counted<'a> {
    /// As groups, as before: the pipeline has no forms of the builder's
    /// (`WINMAC_BVH_BUILDER` off, or not the builder's).
    Groups,
    /// From this pipeline, in groups of this size.
    Form(&'a host::HostPipeline, [u32; 3]),
    /// Not at all: the builder pipeline's form for it is refused.
    Missing(String),
}

/// How a dispatch counted in threads runs with the title pipeline.
#[cfg(windows)]
pub(crate) fn counted<'a>(this: This) -> Counted<'a> {
    let Some(t) = (!this.is_null()).then(|| pipeline(this).threads.as_ref()).flatten() else {
        return Counted::Groups;
    };
    match make::ready(&t.pending) {
        Some(p) => Counted::Form(p, t.group),
        None => Counted::Missing(format!(
            "a DispatchX counted in threads with compute {}, whose form for it is not made",
            pipeline(this).shaders.first().map_or("?", |s| s.hash.as_str())
        )),
    }
}

/// How a dispatch counted in threads (`DispatchX` with flag 0x20) runs on Metal.
#[cfg(windows)]
pub(crate) enum MetalCounted<'a> {
    Groups,
    Form(&'a metal::MetalPipeline, [u32; 3]),
    Missing(String),
}

/// How a dispatch counted in threads runs on Metal with the title pipeline.
#[cfg(windows)]
pub(crate) fn metal_counted<'a>(this: This) -> MetalCounted<'a> {
    let Some(t) = (!this.is_null()).then(|| pipeline(this).threads.as_ref()).flatten() else {
        return MetalCounted::Groups;
    };
    match make::ready_metal(&t.pending) {
        Some(p) => MetalCounted::Form(p, t.group),
        None => MetalCounted::Missing(format!(
            "a DispatchX counted in threads with compute {}, whose Metal form for it is not made",
            pipeline(this).shaders.first().map_or("?", |s| s.hash.as_str())
        )),
    }
}

/// The BVH builder runs no more in this run (`builder::trip`).
#[cfg(windows)]
pub(crate) fn stop_builder(why: String) {
    builder::trip(why);
}

/// The host GPU ended a submission before it finished: under
/// `WINMAC_BVH_BUILDER=1` the builder stops if it ran this frame or the
/// last (`builder::submission_lost`).
#[cfg(windows)]
pub(crate) fn submission_lost() {
    builder::submission_lost();
}

/// Whether a dispatch with the title pipeline is held back: it is the
/// acceleration-structure builder's, which does not run this frame
/// ([`builder::runs`]).
#[cfg(windows)]
pub(crate) fn held_back(this: This) -> bool {
    !this.is_null() && pipeline(this).builder && !builder::runs()
}

/// Whether a dispatch with the title pipeline is left out: it is one of
/// the ray passes `WINMAC_RAY_SKIP` leaves out (`crate::ray_skip`: by
/// default none here unless set), and the
/// acceleration-structure builder does not run this frame
/// ([`builder::runs`]), so there is nothing to trace against. Counted
/// there when it is.
///
/// mac: on `WINMAC_AB` side `b` (`crate::ab`), the recording list's: the
/// parts that side leaves out.
#[cfg(windows)]
pub(crate) fn ray_pass_left_out(this: This, b: bool) -> bool {
    if this.is_null() {
        return false;
    }
    let kind = pipeline(this).ray_pass;
    if kind == 0 {
        return false;
    }
    let kind = kind & crate::ray_skip::parts_at(b);
    if kind == 0 || builder::runs() {
        // mac: counted for `WINMAC_PROGRAM_NAMES=1` (nothing while it is off).
        crate::ray_skip::count(pipeline(this).ray_pass, false);
        return false;
    }
    crate::ray_skip::left_out(kind);
    crate::ray_skip::count(kind, true);
    true
}

/// [`ray_pass_left_out`], asked ahead and not counted (mac: hoisted clamps
/// of indirect dispatches, `crate::list`).
#[cfg(windows)]
pub(crate) fn ray_pass_is_left_out(this: This, b: bool) -> bool {
    !this.is_null() && {
        let kind = pipeline(this).ray_pass;
        kind != 0 && (kind & crate::ray_skip::parts_at(b)) != 0
    } && !builder::runs()
}

/// What the title pipeline's programs are to the ambient stand-in
/// ([`crate::ambient`]): bits, 0 for nothing.
#[cfg(windows)]
pub(crate) fn ambient_role(this: This) -> u8 {
    if this.is_null() { 0 } else { pipeline(this).ambient }
}

/// mac: whether the title pipeline's program is the one
/// `WINMAC_ALPHA_LIGHT` works after ([`crate::alpha_light`]).
#[cfg(windows)]
pub(crate) fn alpha_light(this: This) -> bool {
    !this.is_null() && pipeline(this).alpha_light
}

/// mac: the title pipeline's shader hashes, as logged
/// (`crate::render_size`).
#[cfg(windows)]
pub(crate) fn shader_hashes<'a>(this: This) -> impl Iterator<Item = &'a str> {
    (!this.is_null())
        .then(|| pipeline(this))
        .into_iter()
        .flat_map(|p: &'a Pipeline| p.shaders.iter().map(|s| s.hash.as_str()))
}

/// A title DLL was mapped at `base`, `size` bytes (the acceleration-
/// structure builder's pipelines are known by its image).
#[cfg(windows)]
pub fn note_title_dll(file: &str, base: usize, size: usize) {
    builder::note_title_dll(file, base, size);
}

/// Host pipelines queued and not made yet.
#[cfg(windows)]
pub(crate) fn making() -> u64 {
    make::waiting()
}

/// Host pipelines made so far this run (the FPS counter's shader rows).
#[cfg(windows)]
pub(crate) fn made_so_far() -> u64 {
    make::made_so_far()
}

/// mac: [`making`] for winmac-hle (`WINMAC_KEYS=menu:`): the frame line's
/// "being made" count, one atomic load.
#[cfg(windows)]
pub fn waiting() -> u64 {
    making()
}

/// Draws and dispatches dropped since the last [`take_drops`], by reason
/// (diagnostics).
#[cfg(all(windows, feature = "diagnostics"))]
static DROPS: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);

/// Shader hashes as printed in the pipeline diagnostics and by `shader
/// translated` lines.
#[cfg(any(windows, test))]
fn parse_skip_hashes(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|hash| !hash.is_empty())
        .filter_map(|hash| {
            if hash.len() == 16 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                Some(hash.to_ascii_lowercase())
            } else {
                tracing::warn!(
                    hash,
                    "WINMAC_SKIP_PIPELINES expects 16-digit shader hashes"
                );
                None
            }
        })
        .collect()
}

/// `WINMAC_SKIP_PIPELINES=<hash>,...`: a pipeline with any of these shaders
/// gets no host pipeline, so its draws and dispatches are dropped as those of
/// a shader that does not translate are. Read once; in every build (it was a
/// diagnostics switch), to leave the title's costly passes out of a normal
/// run. Unset, the list is empty and [`skipped_shader`] returns at its first
/// line: once per pipeline the title creates, nothing per draw.
#[cfg(windows)]
fn skip_hashes() -> &'static [String] {
    static HASHES: OnceLock<Vec<String>> = OnceLock::new();
    HASHES.get_or_init(|| {
        let value = std::env::var("WINMAC_SKIP_PIPELINES").unwrap_or_default();
        let hashes = parse_skip_hashes(&value);
        if let Some(line) = skip_line(&value, hashes.len()) {
            tracing::info!("{line}");
        }
        hashes
    })
}

/// The line logged once when `WINMAC_SKIP_PIPELINES` is set to `value` and
/// `hashes` of its entries are shader hashes; none when it is unset or empty.
#[cfg(any(windows, test))]
fn skip_line(value: &str, hashes: usize) -> Option<String> {
    (!value.trim().is_empty()).then(|| {
        format!(
            "WINMAC_SKIP_PIPELINES: pipelines with any of {hashes} shader hashes get no host pipeline; \
             their draws and dispatches are dropped"
        )
    })
}

/// Reads `WINMAC_SKIP_PIPELINES` now (the host device is ready), so that its
/// line is logged at start and not with the title's first pipeline.
#[cfg(windows)]
pub(crate) fn note_skips() {
    let _ = skip_hashes();
}

#[cfg(windows)]
fn skipped_shader<'a>(shaders: &'a [Arc<Shader>], hashes: &[String]) -> Option<&'a str> {
    if hashes.is_empty() {
        return None;
    }
    shaders
        .iter()
        .find(|shader| hashes.contains(&shader.hash))
        .map(|shader| shader.hash.as_str())
}

/// Whether one of `this`'s shaders has a logged hash starting with one of `prefixes` (`WINMAC_DRAIN_BEFORE`).
#[cfg(windows)]
pub(crate) fn has_shader(this: This, prefixes: &[String]) -> bool {
    !this.is_null()
        && pipeline(this)
            .shaders
            .iter()
            .any(|shader| prefixes.iter().any(|p| shader.hash.starts_with(p.as_str())))
}

#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) fn is_skipped(this: This) -> bool {
    !this.is_null() && pipeline(this).host.skipped_shader.is_some()
}

/// The shaders of `this`, as host pipelines are named (diagnostics).
#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) fn shaders_of(this: This) -> String {
    if this.is_null() {
        return "no pipeline".into();
    }
    format!("{:?}", pipeline(this).shaders)
}

/// Counts a draw or dispatch of `this` intentionally skipped or dropped
/// for want of a host pipeline (diagnostics).
#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) fn note_drop(this: This) {
    let why = if this.is_null() {
        Some("no pipeline set".to_owned())
    } else {
        let p = pipeline(this);
        p.host
            .skipped_shader
            .as_deref()
            .map(|hash| format!("skipped shader {hash}"))
            .or_else(|| make::missing(&p.host))
    };
    if let Some(why) = why {
        note_why(why);
    }
}

/// Counts a draw or dispatch dropped for `why` (diagnostics).
#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) fn note_why(why: String) {
    let mut drops = DROPS.lock().unwrap_or_else(|e| e.into_inner());
    *drops
        .get_or_insert_with(HashMap::new)
        .entry(why)
        .or_default() += 1;
}

/// The drops counted since the last call, most first (diagnostics).
#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) fn take_drops() -> Vec<(String, u64)> {
    let drops = DROPS.lock().unwrap_or_else(|e| e.into_inner()).take();
    let mut drops: Vec<(String, u64)> = drops.into_iter().flatten().collect();
    // Frame reports only show the first 40 reasons. Keep ties ordered so
    // a HashMap iteration order change cannot change which reasons appear.
    drops.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    drops
}

/// The stage's container, if it has one.
fn copy(stage: &'static str, code: &Bytecode) -> Option<Arc<Shader>> {
    // SAFETY: the title passes `size` bytes of shader code.
    code_of(code).map(|bytes| shader(stage, unsafe { &*bytes }))
}

/// The bytes a stage's bytecode names, if any.
fn code_of(code: &Bytecode) -> Option<*const [u8]> {
    (!code.code.is_null() && code.size != 0)
        .then(|| std::ptr::slice_from_raw_parts(code.code, code.size))
}

/// `code`: the title's bytecode pointers (by which a pipeline of the
/// acceleration-structure builder is known, [`builder`]).
fn hand_out(
    shaders: Vec<Arc<Shader>>,
    #[cfg(windows)] graphics: Option<Arc<host::GraphicsState>>,
    code: &[*const u8],
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    tracing::trace!(?shaders, "pipeline state");
    #[cfg(windows)]
    let builder = !code.is_empty() && builder::created_by_builder(code);
    #[cfg(not(windows))]
    let _ = code;
    // Mac (`WINMAC_BVH_BUILDER=1`): a builder compute pipeline runs from
    // forms of its own (`builder::forms`); otherwise from the shared shaders.
    #[cfg(windows)]
    let forms = (builder && graphics.is_none())
        .then(|| builder::forms(&shaders, code))
        .flatten();
    #[cfg(windows)]
    let (host, threads) = match forms {
        Some(f) => (f.plain, Some(f.threads)),
        None => (
            Arc::new(make::Pending::new(shaders.clone(), graphics, skip_hashes())),
            None,
        ),
    };
    // mac (`WINMAC_METAL_RT=only`): the builder's pipelines are never dispatched (its
    // functions are not called), so none is made ahead of a use that never comes.
    #[cfg(windows)]
    if !(builder && crate::mac_switches::metal_rt_only()) {
        make::early(&host);
    }
    #[cfg(windows)]
    if builder {
        builder::note(&host, threads.is_some());
        if let Some(t) = &threads {
            builder::note_threads(t);
        }
    }
    #[cfg(windows)]
    let ambient = crate::ambient::role(shaders.iter().map(|s| s.hash.as_str()));
    // Never a program the stand-in works after (it would not run).
    #[cfg(windows)]
    let ray_pass = if ambient == 0 {
        crate::ray_skip::kind(shaders.iter().map(|s| s.hash.as_str()))
    } else {
        0
    };
    #[cfg(windows)]
    let alpha_light = crate::alpha_light::follows(shaders.iter().map(|s| s.hash.as_str()));
    let pipeline = Box::new(Pipeline {
        object: Object::new(&FUNCTIONS),
        packet: [0; 8],
        #[cfg(windows)]
        host,
        #[cfg(windows)]
        builder,
        #[cfg(windows)]
        threads,
        #[cfg(windows)]
        ambient,
        #[cfg(windows)]
        ray_pass,
        #[cfg(windows)]
        alpha_light,
        shaders,
        bound: std::sync::atomic::AtomicBool::new(false),
    });
    object::hand_out(PIPELINE, pipeline, iid, &PIPELINE_IIDS, out)
}

/// Device method.
pub(crate) extern "system" fn create_graphics(
    _: This,
    desc: *const GraphicsHead,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    let stages = GRAPHICS_STAGES.iter().zip(&desc.stages);
    let shaders = stages.filter_map(|(s, c)| copy(s, c)).collect();
    hand_out(
        shaders,
        #[cfg(windows)]
        None,
        &[],
        iid,
        out,
    )
}

/// Device method.
pub(crate) extern "system" fn create_compute(
    _: This,
    desc: *const ComputeHead,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    hand_out(
        copy("compute", &desc.stage).into_iter().collect(),
        #[cfg(windows)]
        None,
        &[desc.stage.code],
        iid,
        out,
    )
}

/// Device method 0x1f0: the plain compute description plus console
/// extensions `(desc, extension count, extensions, iid, out)`.
/// shortcut: the extensions (console shader settings) are ignored, as is
/// the rest of the description.
pub(crate) extern "system" fn create_compute_x(
    this: This,
    desc: *const ComputeHead,
    _extensions: u32,
    _extended: *const u8,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    create_compute(this, desc, iid, out)
}

/// A pipeline described as a stream: its size and the subobjects, each a
/// type then its data, padded to 8 bytes.
#[repr(C)]
pub(crate) struct StreamDesc {
    size: usize,
    stream: *const u8,
}

/// A subobject type's size (type included), and the stage it is if it is a
/// shader. The console numbers amplification and mesh shaders 23 and 24
/// (PC: 24 and 25); its own types from 25 on are not sized yet.
fn subobject(kind: u32) -> Option<(usize, Option<&'static str>)> {
    let stage = |name| Some((24, Some(name)));
    match kind {
        1 => stage("vertex"),
        2 => stage("pixel"),
        3 => stage("domain"),
        4 => stage("hull"),
        5 => stage("geometry"),
        6 => stage("compute"),
        23 => stage("amplification"),
        24 => stage("mesh"),
        0 => Some((16, None)),
        12 | 19 => Some((24, None)),
        7 | 15 => Some((40, None)),
        8 => Some((336, None)),
        10 => Some((48, None)),
        11 => Some((56, None)),
        17 => Some((16, None)),
        21 => Some((64, None)),
        22 => Some((32, None)),
        9 | 13 | 14 | 16 | 18 | 20 => Some((8, None)),
        _ => None,
    }
}

/// Device method: a pipeline from a stream; the shaders are kept, and the
/// graphics state for the host pipeline.
pub(crate) extern "system" fn create_stream(
    _: This,
    desc: *const StreamDesc,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    if desc.stream.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the title passes a whole stream.
    let stream = unsafe { std::slice::from_raw_parts(desc.stream, desc.size) };
    #[allow(unused_variables)]
    let (shaders, graphics) = read_stream(stream, copy);
    hand_out(
        shaders,
        #[cfg(windows)]
        Some(Arc::new(graphics)),
        &[],
        iid,
        out,
    )
}

#[cfg(windows)]
type Graphics = host::GraphicsState;
#[cfg(not(windows))]
type Graphics = ();

/// A stream's shaders (each made by `shader` from its stage and bytecode)
/// and graphics state. Its pointers (shader code, input elements) must be
/// valid: the title's own, or the pre-build's.
fn read_stream(
    stream: &[u8],
    shader: impl Fn(&'static str, &Bytecode) -> Option<Arc<Shader>>,
) -> (Vec<Arc<Shader>>, Graphics) {
    let mut shaders = Vec::new();
    #[allow(unused_mut, clippy::let_unit_value)]
    let mut graphics = Graphics::default();
    let mut at = 0;
    while at + 8 <= stream.len() {
        let kind = u32::from_le_bytes(stream[at..at + 4].try_into().expect("4 bytes"));
        let Some((size, stage)) = subobject(kind) else {
            tracing::warn!(
                kind,
                at,
                "pipeline subobject of unknown size; the rest is ignored"
            );
            break;
        };
        if at + size > stream.len() {
            break;
        }
        if let Some(stage) = stage {
            // SAFETY: a shader subobject has its bytecode at +8, which the
            // slice does not promise to be aligned.
            let code = unsafe { stream.as_ptr().add(at + 8).cast::<Bytecode>().read_unaligned() };
            shaders.extend(shader(stage, &code));
        }
        #[cfg(windows)]
        // SAFETY: a whole subobject of this kind lies at `at`.
        unsafe {
            graphics.read(kind, stream.as_ptr().add(at))
        };
        at += size;
    }
    // mac (`WINMAC_NO_DEPTH_WRITE`, off by default): listed pixel shaders'
    // pipelines get no depth write.
    #[cfg(windows)]
    no_depth_write::apply(&shaders, &mut graphics);
    (shaders, graphics)
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    let found = object::is(iid, &PIPELINE_IIDS).then_some(this);
    object::answer(PIPELINE, iid, found, out)
}
extern "system" fn release(this: This) -> u32 {
    object::release_boxed::<Pipeline>(this)
}

/// IUnknown 3, object 4, device child 1, pipeline 3.
pub(crate) static FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<PIPELINE, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = object::parent_device as *const (); // 0x38
    Table(f)
};

#[cfg(windows)]
mod builder;
#[cfg(windows)]
pub(crate) mod host;
#[cfg(any(windows, test))]
pub(crate) mod layout;
#[cfg(any(windows, test))]
mod order;
#[cfg(windows)]
pub(crate) mod plan;
#[cfg(windows)]
pub(crate) mod metal;
#[cfg(windows)]
mod library;
#[cfg(windows)]
mod make;

/// Uses skipped since the last call because their pipeline was still being made when the frame's wait budget
/// ran out (`WINMAC_LIVE_BUDGET`; for the Metal frame summary).
#[cfg(windows)]
pub(crate) fn take_pending_skips() -> u64 {
    make::take_pending_skips()
}

/// The same since the start: compute calls, and draws.
#[cfg(windows)]
pub(crate) fn left_out() -> [u64; 2] {
    make::left_out()
}
#[cfg(windows)]
pub(crate) mod no_depth_write;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod screen;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod targets;
#[cfg(all(test, windows, feature = "diagnostics"))]
mod placed_uav_tests;

/// Keeps compiled host pipelines, and the list of title pipelines to start
/// early, in `dir` (a folder of the cache) across runs.
#[cfg(windows)]
pub fn use_pipeline_cache(dir: std::path::PathBuf) {
    if std::env::var_os("WINMAC_SPILL_SHADERS").is_some_and(|v| v != "0") {
        let spill = dir.with_file_name("shader-containers");
        if crate::make_dir(&spill).is_ok() {
            tracing::info!(dir = %spill.display(), "shader containers kept on disk until translated");
            let _ = SPILL_DIR.set(spill);
        }
    }
    library::use_pipeline_cache(dir);
}

/// Saves the pipeline cache now if anything was added (at the end of a run).
#[cfg(windows)]
pub fn save_pipeline_cache() {
    library::save(true);
    // The Metal bridge's binary archive writer: this session's late PSOs go to a sidecar file here, since the
    // process is terminated next (no exit handlers run).
    crate::metal::bridge::flush_archive_at_exit();
}

/// The pre-build: a title pipeline made ahead of a run into the pipeline
/// library (`use_pipeline_cache`), by the code a run makes it with, so the
/// run finds it there under the same name.
#[cfg(windows)]
pub struct Prebuild {
    shaders: Vec<Arc<Shader>>,
    graphics: Option<Box<host::GraphicsState>>,
}

// SAFETY: as `make::Pending`: the graphics state's input elements point
// into its own names, and it is only read.
#[cfg(windows)]
unsafe impl Send for Prebuild {}

#[cfg(windows)]
impl Prebuild {
    /// The pipeline a creation stream describes, as the title passes it to
    /// the device.
    ///
    /// # Safety
    /// The stream's pointers point at live shader code and input elements.
    pub unsafe fn graphics(stream: &[u8]) -> Prebuild {
        // Shaders of their own: a pre-build must not keep every container.
        let own = |stage, code: &Bytecode| {
            // SAFETY: the caller's pointers.
            code_of(code).map(|b| Arc::new(Shader::new(stage, unsafe { &*b })))
        };
        let (shaders, graphics) = read_stream(stream, own);
        Prebuild {
            shaders,
            graphics: Some(Box::new(graphics)),
        }
    }

    /// The compute pipeline of a container.
    pub fn compute(container: &[u8]) -> Prebuild {
        Prebuild {
            shaders: vec![Arc::new(Shader::new("compute", container))],
            graphics: None,
        }
    }

    /// What a run lists the pipeline by (its early list).
    pub fn key(&self) -> String {
        make::key(&self.shaders, self.graphics.as_deref())
    }

    /// Its shaders and state as a diagnostics build logs them.
    pub fn describe(&self) -> String {
        let state = self.graphics.as_ref().map(|g| g.describe()).unwrap_or_default();
        format!("{:?}\t{state}", self.shaders)
    }

    /// Native, on-demand cache population. Never submits draw work. The eager
    /// releases are valid here because the state is not referenced by any list.
    pub fn make_metal_archive_entry(&self) -> Result<(), String> {
        if !crate::metal::on() {
            return Err("native Metal unavailable".to_owned());
        }
        let device = crate::metal::metal().ok_or_else(|| "no device".to_owned())?;
        let mut state = metal::MetalPipeline::new(&self.shaders, self.graphics.as_deref(), None)
            .ok_or_else(|| "Metal state refused".to_owned())?;
        let valid = state.handle != 0;
        // The regular drop implementation retires handles after later game
        // frames. Translation has no game frames and never requests overlays.
        for handle in [&mut state.handle, &mut state.depth] {
            if *handle != 0 {
                device.release(std::mem::take(handle));
            }
        }
        if valid { Ok(()) } else { Err("empty state".to_owned()) }
    }

    /// Makes the host pipeline, or finds it in the library; why not if it
    /// gets none.
    pub fn make(&self) -> Result<(), String> {
        let key = self.key();
        library::keep_early_list();
        // Without the run's log lines per shader and pipeline: tens of
        // thousands of them would bury the pre-build's own report.
        let quiet = tracing::Dispatch::none();
        let made = tracing::dispatcher::with_default(&quiet, || {
            host::HostPipeline::new(&self.shaders, self.graphics.as_deref())
        });
        #[cfg(feature = "diagnostics")]
        make::log_built(&key);
        if made.is_some() {
            // shortcut: a pipeline the library refused to store is listed
            // too; a run then makes it at first use.
            library::note_prebuilt(key);
        }
        library::save(false);
        match made {
            Some(_) => Ok(()),
            None => Err(match self.shaders.iter().find(|s| s.translated().is_none()) {
                Some(s) => format!("{} shader does not translate", s.stage),
                None => "the host refuses it".into(),
            }),
        }
    }
}

/// Finishes `WINMAC_WARM_METAL`: `(ok, written, pending)` of the bridge's archive. No writes to the D3D
/// pipeline library.
#[cfg(windows)]
pub fn finish_metal_archive() -> Option<(u64, u64, u64)> {
    crate::metal::bridge::finish_archive()
}

/// Host pipelines made, and loaded from the library, since the start.
#[cfg(windows)]
pub fn pipeline_counts() -> (u64, u64) {
    use std::sync::atomic::Ordering::Relaxed;
    (library::MADE.load(Relaxed), library::LOADED.load(Relaxed))
}

/// Whether a pre-build has put the title pipeline `key` in the library
/// (a second pre-build skips it without translating or loading anything).
#[cfg(windows)]
pub fn prebuilt(key: &str) -> bool {
    library::prebuilt(key)
}

/// Whether an earlier run drew or dispatched with the title pipeline `key`.
#[cfg(windows)]
pub fn wanted_early(key: &str) -> bool {
    library::wanted_early(key)
}

#[cfg(test)]
mod tests {
    #[test]
    fn ray_clean_only_selects_requested_traversal_programs() {
        use super::clean_ray_program;
        let probe = "CS_ScreenProbes_TraceRays_RayBinning_BVH_Mixed_WithFar_1234";
        let primary = "CS_Primary_GatherVBuffer_WithFar_1234";
        for mode in ["", "0", "probes", "primary", "both", "unknown"] {
            let probes = matches!(mode, "probes" | "both");
            assert_eq!(clean_ray_program(mode, probe), probes);
            assert_eq!(clean_ray_program(mode, "CS_ScreenProbes_TraceRays_BVH_Shared_1234"), probes);
            assert_eq!(clean_ray_program(mode, primary), matches!(mode, "primary" | "both"));
            assert!(!clean_ray_program(mode, "CS_ScreenProbes_TraceRays_Voxels_1234"));
            assert!(!clean_ray_program(mode, "CS_ScreenProbes_TraceRays_Fallback_1234"));
            assert!(!clean_ray_program(mode, "CS_IrradianceCache_GatherVBuffer_1234"));
        }
    }

    #[test]
    fn skip_hashes_accepts_full_hashes_only() {
        assert!(super::parse_skip_hashes(" , ").is_empty());
        assert_eq!(
            super::parse_skip_hashes(" 0123456789ABCDEF, 0123456789abcde, xyz, 0011223344556677,"),
            ["0123456789abcdef", "0011223344556677"]
        );
    }

    /// Unset or empty, `WINMAC_SKIP_PIPELINES` gives no hashes and no line;
    /// set, one line with the count of hashes taken (0 if none was one).
    #[test]
    fn skip_line_only_when_set() {
        assert!(super::parse_skip_hashes("").is_empty());
        assert_eq!(super::skip_line("", 0), None);
        assert_eq!(super::skip_line("  ", 0), None);
        let value = "0123456789abcdef,0011223344556677,xyz";
        let hashes = super::parse_skip_hashes(value);
        let line = super::skip_line(value, hashes.len()).expect("a line when set");
        assert!(line.starts_with("WINMAC_SKIP_PIPELINES: ") && line.contains(" 2 shader hashes "), "{line}");
        let none = super::skip_line("xyz", 0).expect("a line when set");
        assert!(none.contains(" 0 shader hashes "), "{none}");
    }

    use super::*;
    use crate::object::{S_OK, slot};

    /// The slice a title's stream (or a pre-build's) is in need not be
    /// 8-aligned: its bytecode is read as it lies.
    #[test]
    fn a_stream_of_any_alignment_is_read() {
        let mut backing = [0u64; 5];
        // SAFETY: the 40 bytes of `backing`, one off its (aligned) start.
        let stream = unsafe { std::slice::from_raw_parts_mut(backing.as_mut_ptr().cast::<u8>().add(1), 32) };
        stream[..4].copy_from_slice(&1u32.to_le_bytes()); // vertex shader
        stream[8..16].copy_from_slice(&0x1000usize.to_le_bytes());
        stream[16..24].copy_from_slice(&7usize.to_le_bytes());
        assert_ne!(stream.as_ptr() as usize % 8, 0);
        let seen = std::cell::RefCell::new(Vec::new());
        read_stream(stream, |stage, code| {
            seen.borrow_mut().push((stage, code.code as usize, code.size));
            None
        });
        assert_eq!(*seen.borrow(), [("vertex", 0x1000, 7)]);
    }

    /// A spilled container leaves memory, is on disk whole, and one already
    /// there is kept rather than written again.
    #[cfg(windows)]
    #[test]
    fn spilled_containers_round_trip_through_their_file() {
        let dir = tempfile::tempdir().unwrap();
        let bytes: Vec<u8> = (0..5000u32).map(|i| (i * 31) as u8).collect();
        let full = *blake3::hash(&bytes).as_bytes();
        let s = Shader::new("pixel", &bytes);
        spill_to(dir.path(), &s, &full);
        assert!(s.container.lock().unwrap().is_empty(), "left memory");
        assert_eq!(s.spilled.get(), Some(&full));
        assert_eq!(crate::read_file(&spill_path(dir.path(), &full)).unwrap(), bytes);
        let again = Shader::new("pixel", &bytes);
        spill_to(dir.path(), &again, &full);
        assert!(again.container.lock().unwrap().is_empty() && again.spilled.get() == Some(&full));
    }

    fn shaders(p: This) -> Vec<(&'static str, Vec<u8>)> {
        pipeline(p)
            .shaders
            .iter()
            .map(|s| (s.stage, s.container.lock().unwrap().clone()))
            .collect()
    }

    /// A compute pipeline the acceleration-structure builder creates (its
    /// bytecode in the builder's image) is known as the builder's, and its
    /// dispatches are held back while its host pipeline is not made: here
    /// never, as its bytes are no shader container. Pipelines of other
    /// code are never held back.
    #[cfg(windows)]
    #[test]
    fn builder_dispatches_wait_for_every_builder_pipeline() {
        let _one = builder::test_lock();
        let code = [0xB0u8; 64];
        let create = |code: &[u8]| {
            let desc = ComputeHead {
                root: std::ptr::null(),
                stage: Bytecode {
                    code: code.as_ptr(),
                    size: code.len(),
                },
            };
            let mut p: This = std::ptr::null();
            assert_eq!(
                create_compute(std::ptr::null(), &desc, &PIPELINE_IIDS[0], &mut p),
                S_OK
            );
            p
        };
        builder::note_title_dll("xboxbvhbuilder.DLL", code.as_ptr() as usize, code.len());
        let p = create(&code);
        let other_code = [0xC0u8; 64];
        let other = create(&other_code);
        builder::note_title_dll("XboxBvhBuilder.dll", 0, 0);
        assert!(
            pipeline(p).builder,
            "its bytecode is in the builder's image"
        );
        assert!(!pipeline(other).builder);
        // Its host pipeline is started at once and refused.
        let refused = (0..500).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            make::state(&pipeline(p).host).is_some()
        });
        assert!(refused, "the builder's pipeline was started");
        assert_eq!(make::state(&pipeline(p).host), Some(false));
        assert!(
            held_back(p),
            "one builder pipeline missing: the builder waits"
        );
        assert!(!held_back(other));
        for q in [p, other] {
            slot::<extern "system" fn(This) -> u32>(q, 0x10)(q);
        }
    }

    #[test]
    fn pipelines_keep_their_shaders() {
        let (vs, ps) = ([1u8, 2, 3], [4u8; 5]);
        let none = || Bytecode {
            code: std::ptr::null(),
            size: 0,
        };
        let desc = GraphicsHead {
            root: std::ptr::null(),
            stages: [
                Bytecode {
                    code: vs.as_ptr(),
                    size: vs.len(),
                },
                Bytecode {
                    code: ps.as_ptr(),
                    size: ps.len(),
                },
                none(),
                none(),
                none(),
            ],
        };
        let mut p = std::ptr::null();
        assert_eq!(
            create_graphics(std::ptr::null(), &desc, &PIPELINE_IIDS[0], &mut p),
            S_OK
        );
        assert_eq!(
            shaders(p),
            [("vertex", vs.to_vec()), ("pixel", ps.to_vec())]
        );
        // A second pipeline with the same pixel shader shares its container.
        let mut q = std::ptr::null();
        create_graphics(std::ptr::null(), &desc, &PIPELINE_IIDS[0], &mut q);
        assert!(Arc::ptr_eq(
            &pipeline(p).shaders[1],
            &pipeline(q).shaders[1]
        ));
        assert_eq!(slot::<extern "system" fn(This) -> u32>(p, 0x10)(p), 0);
    }

    #[cfg(windows)]
    #[test]
    fn translation_lets_the_container_go() {
        // Not a container: it does not translate, and goes all the same.
        let s = Shader::new("compute", &[1, 2, 3]);
        assert!(s.translated().is_none());
        assert!(s.container.lock().unwrap().is_empty());
        assert_eq!(s.size, 3);
    }

    /// The stream layout the title builds: root
    /// signature, five shader slots (the first a mesh shader), blend, sample
    /// mask, rasterizer, depth-stencil 1, sample description, input layout,
    /// topology, render target and depth formats: 0x2b0 bytes.
    #[test]
    fn streams_yield_their_shaders() {
        let (ms, ps) = ([9u8; 7], [4u8; 5]);
        let mut stream = vec![0u8; 0x2b0];
        let mut put = |at: usize, v: u64| stream[at..at + 8].copy_from_slice(&v.to_le_bytes());
        for (at, kind) in [
            (0x10, 24),
            (0x28, 2),
            (0x40, 3),
            (0x58, 4),
            (0x70, 5),
            (0x88, 8),
            (0x1d8, 9),
            (0x1e0, 10),
            (0x210, 21),
            (0x250, 17),
            (0x260, 12),
            (0x278, 14),
            (0x280, 15),
            (0x2a8, 16),
        ] {
            put(at, kind);
        }
        put(0x18, ms.as_ptr() as u64);
        put(0x20, ms.len() as u64);
        put(0x30, ps.as_ptr() as u64);
        put(0x38, ps.len() as u64);
        // Topology type 3 (triangles), one render target of format 28.
        put(0x278, 14 | 3 << 32);
        put(0x280, 15 | 28 << 32);
        put(0x2a0, 1 << 32);
        let desc = StreamDesc {
            size: stream.len(),
            stream: stream.as_ptr(),
        };
        let mut p = std::ptr::null();
        let hr = create_stream(std::ptr::null(), &desc, &PIPELINE_IIDS[0], &mut p);
        assert_eq!(hr, S_OK);
        assert_eq!(shaders(p), [("mesh", ms.to_vec()), ("pixel", ps.to_vec())]);
        #[cfg(windows)]
        {
            let g = pipeline(p).host.graphics.as_deref().unwrap();
            assert_eq!(g.topology.0, 3);
            assert_eq!(
                (g.targets.NumRenderTargets, g.targets.RTFormats[0].0),
                (1, 28)
            );
        }
    }

    /// The pre-build reads a stream as the title's creation does: the same
    /// shaders and state, so the same key and the same host pipeline name.
    #[cfg(windows)]
    #[test]
    fn a_prebuild_is_the_pipeline_the_title_creates() {
        let (vs, ps) = ([7u8; 9], [5u8; 6]);
        let name = c"TEXCOORD";
        // One input element: name, index 2, format 16, slot 1, offset 8.
        let mut element = [0u8; 32];
        element[..8].copy_from_slice(&(name.as_ptr() as u64).to_le_bytes());
        for (i, w) in [2u32, 16, 1, 8, 0, 0].iter().enumerate() {
            element[8 + 4 * i..12 + 4 * i].copy_from_slice(&w.to_le_bytes());
        }
        let mut stream = vec![0u8; 0x2b0];
        let put = |s: &mut Vec<u8>, at: usize, v: u64| {
            s[at..at + 8].copy_from_slice(&v.to_le_bytes())
        };
        let kinds = [(0x10, 1), (0x28, 2), (0x40, 3), (0x58, 4), (0x70, 5), (0x88, 8)];
        for (at, kind) in kinds.into_iter().chain([(0x210, 21), (0x250, 17)]) {
            put(&mut stream, at, kind);
        }
        put(&mut stream, 0x18, vs.as_ptr() as u64);
        put(&mut stream, 0x20, vs.len() as u64);
        put(&mut stream, 0x30, ps.as_ptr() as u64);
        put(&mut stream, 0x38, ps.len() as u64);
        put(&mut stream, 0x8c, 1 << 32); // independent blend
        put(&mut stream, 0x1d8, 9 | 0xffff_ffff << 32);
        put(&mut stream, 0x1e0, 10 | 3 << 32); // solid fill
        put(&mut stream, 0x254, 1);
        put(&mut stream, 0x260, 12);
        put(&mut stream, 0x268, element.as_ptr() as u64);
        put(&mut stream, 0x270, 1);
        put(&mut stream, 0x278, 14 | 4 << 32);
        put(&mut stream, 0x280, 15 | 87 << 32);
        put(&mut stream, 0x2a0, 1 << 32);
        put(&mut stream, 0x2a8, 16 | 40 << 32);
        let desc = StreamDesc {
            size: stream.len(),
            stream: stream.as_ptr(),
        };
        let mut p = std::ptr::null();
        assert_eq!(create_stream(std::ptr::null(), &desc, &PIPELINE_IIDS[0], &mut p), S_OK);
        // SAFETY: the stream points at live code and elements.
        let pre = unsafe { Prebuild::graphics(&stream) };
        let title = pipeline(p);
        assert_eq!(pre.key(), title.host.key);
        let state = title.host.graphics.as_deref().unwrap().describe();
        assert!(state.contains(r#"\"TEXCOORD\" 2 16 1 8 0 0"#), "{state}");
        assert_eq!(pre.describe(), format!("{:?}\t{state}", title.shaders));
        // Another state is another pipeline.
        put(&mut stream, 0x1e0, 10 | 2 << 32);
        // SAFETY: as above.
        assert_ne!(unsafe { Prebuild::graphics(&stream) }.key(), title.host.key);
    }
}

#[cfg(test)]
mod mesh_prune_opt_tests {
    use super::{keep_mesh_container_for_link, mesh_prune_opt_from, should_link_mesh_pair};
    use winmac_shader::emit::MeshOutputs;

    #[test]
    fn parses_mesh_prune_opt_modes_with_safe_off_default() {
        assert_eq!(mesh_prune_opt_from(None), 0);
        assert_eq!(mesh_prune_opt_from(Some("")), 0);
        assert_eq!(mesh_prune_opt_from(Some("0")), 0);
        assert_eq!(mesh_prune_opt_from(Some("off")), 0);
        assert_eq!(mesh_prune_opt_from(Some("1")), 1);
        assert_eq!(mesh_prune_opt_from(Some(" ON ")), 1);
        assert_eq!(mesh_prune_opt_from(Some("depth")), 1);
        assert_eq!(mesh_prune_opt_from(Some("nops")), 1);
        assert_eq!(mesh_prune_opt_from(Some("2")), 2);
        assert_eq!(mesh_prune_opt_from(Some(" GBUF ")), 2);
        assert_eq!(mesh_prune_opt_from(Some("all")), 2);
        assert_eq!(mesh_prune_opt_from(Some("3")), 3);
        assert_eq!(mesh_prune_opt_from(Some(" SHRINK ")), 3);
        assert_eq!(mesh_prune_opt_from(Some("4")), 4);
        assert_eq!(mesh_prune_opt_from(Some("shrink12")), 4);
        assert_eq!(mesh_prune_opt_from(Some("5")), 0);
        assert_eq!(mesh_prune_opt_from(Some("bogus")), 0);
    }

    #[test]
    fn selects_depth_only_and_heavy_gbuffer_mesh_pairs_by_mode() {
        let over = 24_576;
        let pos_only = MeshOutputs {
            vertices: 128,
            primitives: 128,
            vertex_components: 4,
            primitive_components: 0,
            vertex_bytes: 16,
            primitive_bytes: 0,
        };
        let shadow_tex32 = MeshOutputs {
            vertices: 128,
            primitives: 128,
            vertex_components: 6,
            primitive_components: 0,
            vertex_bytes: 32,
            primitive_bytes: 0,
        };
        let decal_108 = MeshOutputs {
            vertices: 128,
            primitives: 128,
            vertex_components: 26,
            primitive_components: 0,
            vertex_bytes: 108,
            primitive_bytes: 0,
        };
        let gbuf_160 = MeshOutputs {
            vertices: 128,
            primitives: 128,
            vertex_components: 36,
            primitive_components: 0,
            vertex_bytes: 160,
            primitive_bytes: 0,
        };
        let over_24k = MeshOutputs {
            vertices: 128,
            primitives: 128,
            vertex_components: 52,
            primitive_components: 0,
            vertex_bytes: 216,
            primitive_bytes: 0,
        };
        let never_called = || -> u32 { panic!("link_vertex_savings must not be evaluated") };

        // Mode 0 (default OFF): strictly o.bytes() > 24576 only, never evaluates savings.
        for has_ps in [false, true] {
            assert!(!should_link_mesh_pair(&pos_only, has_ps, over, 0, never_called));
            assert!(!should_link_mesh_pair(&shadow_tex32, has_ps, over, 0, never_called));
            assert!(!should_link_mesh_pair(&decal_108, has_ps, over, 0, never_called));
            assert!(!should_link_mesh_pair(&gbuf_160, has_ps, over, 0, never_called));
            assert!(should_link_mesh_pair(&over_24k, has_ps, over, 0, never_called));
        }
        assert!(!keep_mesh_container_for_link(&pos_only, over, 0));
        assert!(!keep_mesh_container_for_link(&shadow_tex32, over, 0));
        assert!(keep_mesh_container_for_link(&over_24k, over, 0));

        // Mode 1: prunes non-PositionOnly depth-only (-PS) mesh shaders only.
        assert!(!should_link_mesh_pair(&pos_only, false, over, 1, never_called));
        assert!(should_link_mesh_pair(&shadow_tex32, false, over, 1, never_called));
        assert!(!should_link_mesh_pair(&shadow_tex32, true, over, 1, never_called));
        assert!(!should_link_mesh_pair(&gbuf_160, true, over, 1, never_called));
        assert!(should_link_mesh_pair(&over_24k, true, over, 1, never_called));
        assert!(!keep_mesh_container_for_link(&pos_only, over, 1));
        assert!(keep_mesh_container_for_link(&shadow_tex32, over, 1));

        // Mode 2: Mode 1 + color MS+PS pairs with vertex_bytes >= 144 (never evaluates savings).
        assert!(!should_link_mesh_pair(&pos_only, false, over, 2, never_called));
        assert!(should_link_mesh_pair(&shadow_tex32, false, over, 2, never_called));
        assert!(!should_link_mesh_pair(&shadow_tex32, true, over, 2, never_called));
        assert!(!should_link_mesh_pair(&decal_108, true, over, 2, never_called));
        assert!(should_link_mesh_pair(&gbuf_160, true, over, 2, never_called));
        assert!(should_link_mesh_pair(&over_24k, true, over, 2, never_called));

        // Mode 3: Mode 2 + <144 B/vtx color MS+PS pairs with exact savings >= 16 B/vtx.
        assert!(!should_link_mesh_pair(&pos_only, true, over, 3, never_called));
        assert!(should_link_mesh_pair(&shadow_tex32, false, over, 3, never_called));
        assert!(should_link_mesh_pair(&gbuf_160, true, over, 3, never_called));
        assert!(should_link_mesh_pair(&over_24k, true, over, 3, never_called));
        assert!(!should_link_mesh_pair(&decal_108, true, over, 3, || 0));
        assert!(!should_link_mesh_pair(&decal_108, true, over, 3, || 12));
        assert!(should_link_mesh_pair(&decal_108, true, over, 3, || 16));
        assert!(should_link_mesh_pair(&shadow_tex32, true, over, 3, || 16));
        assert!(keep_mesh_container_for_link(&decal_108, over, 3));

        // Mode 4: Mode 2 + <144 B/vtx color MS+PS pairs with exact savings >= 12 B/vtx.
        assert!(!should_link_mesh_pair(&pos_only, true, over, 4, never_called));
        assert!(!should_link_mesh_pair(&decal_108, true, over, 4, || 8));
        assert!(should_link_mesh_pair(&decal_108, true, over, 4, || 12));
        assert!(should_link_mesh_pair(&decal_108, true, over, 4, || 16));
        assert!(keep_mesh_container_for_link(&decal_108, over, 4));
    }
}

#[cfg(all(test, windows))]
mod depth_bounds_test;
#[cfg(all(test, windows))]
mod thread_dispatch_tests;

#[cfg(all(test, windows))]
mod format_tests {
    /// Buffer accesses with a format mark the code; plain dword loads and
    /// image reads do not.
    #[test]
    fn format_accesses_are_found_in_console_code() {
        let code = |words: &[u32]| words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
        let end = 0xBF81_0000;
        // buffer_load_format_x v4, v0, s[8:11], 0 idxen
        assert!(super::reads_formats(&code(&[0xE000_2000, 0x8002_0400, end])));
        // buffer_load_dword v4, v0, s[8:11], 0 idxen
        assert!(!super::reads_formats(&code(&[0xE030_2000, 0x8002_0400, end])));
        assert!(!super::reads_formats(&code(&[end])));
    }
}
