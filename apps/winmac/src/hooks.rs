//! The hooks placed in the title's own code. For the Metal structures'
//! memory (`WINMAC_METAL_RT_FREE`): the table is the profile's `[bvh]`, else
//! `winmac_game::hooks` (`crate::tables::bvh`). For the crowd and traffic
//! densities and the draw distance (`winmac_hle::population`): the table is
//! `winmac_game::hooks`. For the Series X profile's temporal upscaler
//! (`WINMAC_SERIES_X_TEMPORAL`): the profile's `[series_x_temporal]` alone
//! (`crate::tables::series_x_temporal`). For first person
//! (`winmac_hle::first_person`): the profile's `[first_person]` alone. For
//! whether the title's map is open (`winmac_hle::seat`): the profile's
//! `[seat]` alone. The detours are the loader's.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use winmac_loader::resolution::{shape_lost, shape_placed};
use winmac_loader::shape::{self, Picture, Size};

/// `xmem_alloc_wc_256_or_break` and `xmem_free_bvh` as they were.
static BVH_ALLOC: AtomicUsize = AtomicUsize::new(0);
static BVH_FREE: AtomicUsize = AtomicUsize::new(0);

/// Beside `xmem_alloc_wc_256_or_break(size)`: the function as it was makes the block, and the
/// layer remembers it (`winmac_gpu::bvh::structure_block`). The title's structure memory
/// stays the title's.
extern "system" fn bvh_alloc(size: u64) -> u64 {
    // SAFETY: the function as it was, which takes the size and returns the address.
    let original: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(BVH_ALLOC.load(Ordering::Acquire)) };
    let at = original(size);
    winmac_hle::bvh::structure_block(at, size);
    at
}

/// Beside `xmem_free_bvh(memory)`: the layer ends what it holds at the address
/// (`winmac_gpu::bvh::structure_freed`), then the function as it was gives the memory back;
/// its `rax` is passed back.
extern "system" fn bvh_freed(memory: u64) -> u64 {
    winmac_hle::bvh::structure_freed(memory);
    // SAFETY: the function as it was, which takes the address.
    let original: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(BVH_FREE.load(Ordering::Acquire)) };
    original(memory)
}

/// mac (`WINMAC_METAL_RT`): where the title counts its failed allocations of structure memory, for the
/// counters' line.
/// Read only where the structure memory's alloc is the code the table names.
pub fn bvh_failures(base: usize) {
    let Ok(Some((table, _))) = crate::tables::bvh(None) else { return };
    let (alloc, Some(at)) = (&table.alloc, table.alloc_fail) else { return };
    // SAFETY: the image is mapped at `base`; the entry's bytes are read.
    if unsafe { std::slice::from_raw_parts((base + alloc.rva) as *const u8, alloc.entry.len()) } == &alloc.entry[..] {
        winmac_hle::bvh::alloc_failures_at(base + at);
    }
}

/// mac (`WINMAC_METAL_RT_FREE=1`): detours `xmem_alloc_wc_256_or_break`
/// and `xmem_free_bvh` in the image at `base`, both or neither (both entries compared first),
/// to observe them, and gives `winmac_gpu::bvh` the structure arena's global. Call before the
/// title runs.
pub fn bvh_memory(base: usize) -> bool {
    let (table, origin) = match crate::tables::bvh(None) {
        Ok(Some(found)) => found,
        Ok(None) => {
            tracing::warn!("hook: none in the table (xmem_alloc_wc_256_or_break, xmem_free_bvh, g_mem_bvh_arena_q): WINMAC_METAL_RT_FREE does nothing");
            return false;
        }
        Err(why) => {
            tracing::warn!("hook: {why}: WINMAC_METAL_RT_FREE does nothing");
            return false;
        }
    };
    let (alloc, free) = (&table.alloc, &table.free);
    // SAFETY: the image is mapped at `base`; each entry's bytes are read.
    let differs = [("xmem_alloc_wc_256_or_break", alloc), ("xmem_free_bvh", free)]
        .into_iter()
        .find(|(_, f)| unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) } != &f.entry[..]);
    if let Some((name, f)) = differs {
        tracing::warn!("hook: {name} at title+{:#x} is not the code the table names ({origin}): WINMAC_METAL_RT_FREE does nothing", f.rva);
        return false;
    }
    winmac_hle::bvh::arena_at(base + table.arena);
    if let Some(at) = table.alloc_fail {
        winmac_hle::bvh::alloc_failures_at(base + at);
    }
    let placed = [
        ("xmem_alloc_wc_256_or_break", alloc, bvh_alloc as *const () as usize, &BVH_ALLOC),
        ("xmem_free_bvh", free, bvh_freed as *const () as usize, &BVH_FREE),
    ];
    for (name, f, hook, original) in placed {
        // SAFETY: the image is mapped at `base`, its entries compared above (the code the table names), and
        // no title code runs yet. Each detour alone only observes and runs the function as it was.
        match unsafe { winmac_loader::detour(base + f.rva, &f.entry, &f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (Metal structures' frees)", f.rva),
            Err(e) => {
                tracing::warn!("hook: {name} at title+{:#x} not placed: {e}", f.rva);
                return false;
            }
        }
    }
    println!("metal rt       the title's structure memory's alloc and free are observed ({origin}; WINMAC_METAL_RT_FREE=1)");
    true
}

/// The density getters as they were.
#[cfg_attr(target_arch = "arm64ec", unsafe(export_name = "winmac_x64_ORIG_CROWD_ACTIVE"))]
static ORIG_CROWD_ACTIVE: AtomicUsize = AtomicUsize::new(0);
#[cfg_attr(target_arch = "arm64ec", unsafe(export_name = "winmac_x64_ORIG_CROWD"))]
static ORIG_CROWD: AtomicUsize = AtomicUsize::new(0);
#[cfg_attr(target_arch = "arm64ec", unsafe(export_name = "winmac_x64_ORIG_CROWD_PLACES"))]
static ORIG_CROWD_PLACES: AtomicUsize = AtomicUsize::new(0);
#[cfg_attr(target_arch = "arm64ec", unsafe(export_name = "winmac_x64_ORIG_TRAFFIC"))]
static ORIG_TRAFFIC: AtomicUsize = AtomicUsize::new(0);
#[cfg_attr(target_arch = "arm64ec", unsafe(export_name = "winmac_x64_ORIG_TRAFFIC_PARKED"))]
static ORIG_TRAFFIC_PARKED: AtomicUsize = AtomicUsize::new(0);

/// What each group's answers are multiplied by (`winmac_hle::population` keeps them).
#[cfg_attr(target_arch = "arm64ec", unsafe(export_name = "winmac_x64_SCALE_CROWD_ACTIVE"))]
static SCALE_CROWD_ACTIVE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1.0_f32.to_bits());
#[cfg_attr(target_arch = "arm64ec", unsafe(export_name = "winmac_x64_SCALE_CROWD"))]
static SCALE_CROWD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1.0_f32.to_bits());
#[cfg_attr(target_arch = "arm64ec", unsafe(export_name = "winmac_x64_SCALE_TRAFFIC"))]
static SCALE_TRAFFIC: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1.0_f32.to_bits());

// The getter as it was, then its answer in xmm0 times the scale.
#[cfg(target_arch = "x86_64")]
macro_rules! density_hook {
    ($name:ident, $orig:ident, $scale:ident) => {
        #[unsafe(naked)]
        extern "C" fn $name() {
            core::arch::naked_asm!(
                "pushfq",
                "sub rsp, 0x20",
                "call qword ptr [rip + {orig}]",
                "vmulss xmm0, xmm0, dword ptr [rip + {scale}]",
                "add rsp, 0x20",
                "popfq",
                "ret",
                orig = sym $orig,
                scale = sym $scale,
            )
        }
    };
}

#[cfg(target_arch = "x86_64")]
density_hook!(crowd_active_hook, ORIG_CROWD_ACTIVE, SCALE_CROWD_ACTIVE);
#[cfg(target_arch = "x86_64")]
density_hook!(crowd_hook, ORIG_CROWD, SCALE_CROWD);
#[cfg(target_arch = "x86_64")]
density_hook!(crowd_places_hook, ORIG_CROWD_PLACES, SCALE_CROWD);
#[cfg(target_arch = "x86_64")]
density_hook!(traffic_hook, ORIG_TRAFFIC, SCALE_TRAFFIC);
#[cfg(target_arch = "x86_64")]
density_hook!(traffic_parked_hook, ORIG_TRAFFIC_PARKED, SCALE_TRAFFIC);

// ARM64EC: the same text, assembled as x86-64 objects (tools/macos/arm64ec/hooks.s).
#[cfg(target_arch = "arm64ec")]
unsafe extern "C" {
    #[link_name = "winmac_x64_crowd_active_hook"]
    fn crowd_active_hook();
    #[link_name = "winmac_x64_crowd_hook"]
    fn crowd_hook();
    #[link_name = "winmac_x64_crowd_places_hook"]
    fn crowd_places_hook();
    #[link_name = "winmac_x64_traffic_hook"]
    fn traffic_hook();
    #[link_name = "winmac_x64_traffic_parked_hook"]
    fn traffic_parked_hook();
}

type TitleHook<'a> = (&'a str, &'a winmac_game::hooks::Function, usize, &'a AtomicUsize);

/// Whether every function of `group` starts in the image at `base` with the bytes the table has.
fn group_matches(base: usize, group: &[TitleHook]) -> bool {
    group.iter().all(|&(name, f, _, _)| {
        // SAFETY: the image is mapped at `base`; the entry's bytes are read.
        let same = unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) } == f.entry;
        if !same {
            tracing::warn!("hook: {name} at title+{:#x} is not the code the table names", f.rva);
        }
        same
    })
}

/// Detours every function of `group`; `false` at the first not placed.
fn place_group(base: usize, group: &[TitleHook]) -> bool {
    group.iter().all(|&(name, f, hook, original)| {
        // SAFETY: the image is mapped at `base`, the group's entries were compared with the table
        // (`group_matches`), and no title code runs yet. Each detour runs the function as it was.
        match unsafe { winmac_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => {
                tracing::debug!("hook: {name} at title+{:#x}", f.rva);
                true
            }
            Err(e) => {
                tracing::warn!("hook: {name} at title+{:#x} not placed: {e}", f.rva);
                false
            }
        }
    })
}

/// `WINMAC_CROWD_DENSITY`, `WINMAC_TRAFFIC_DENSITY`: detours the title's density getters in the image at
/// `base`, a group only where its switch is set and every entry of the group is the code the table
/// names (all compared before any is written). A group not placed stays at 1. Call before the title runs.
pub fn population(base: usize) {
    winmac_hle::population::read_switches();
    let (crowd_asked, traffic_asked) = (winmac_hle::population::crowd_asked(), winmac_hle::population::traffic_asked());
    if !crowd_asked && !traffic_asked {
        return;
    }
    let Some(p) = winmac_game::hooks::hooks().population.as_ref() else {
        tracing::warn!("hook: none in the table (the density getters): WINMAC_CROWD_DENSITY and WINMAC_TRAFFIC_DENSITY do nothing");
        return;
    };
    let crowd: [TitleHook; 3] = [
        ("the crowd's active share", &p.crowd_active, crowd_active_hook as *const () as usize, &ORIG_CROWD_ACTIVE),
        ("the crowd density", &p.crowd, crowd_hook as *const () as usize, &ORIG_CROWD),
        ("the crowd density at set places", &p.crowd_places, crowd_places_hook as *const () as usize, &ORIG_CROWD_PLACES),
    ];
    let traffic: [TitleHook; 2] = [
        ("the traffic density", &p.traffic, traffic_hook as *const () as usize, &ORIG_TRAFFIC),
        ("the parked traffic density", &p.traffic_parked, traffic_parked_hook as *const () as usize, &ORIG_TRAFFIC_PARKED),
    ];
    let crowd_ok = crowd_asked && group_matches(base, &crowd) && place_group(base, &crowd);
    let traffic_ok = traffic_asked && group_matches(base, &traffic) && place_group(base, &traffic);
    winmac_hle::population::set_hook_targets(&SCALE_CROWD_ACTIVE, &SCALE_CROWD, &SCALE_TRAFFIC);
    winmac_hle::population::mark_hooked(crowd_ok, traffic_ok);
    let says = |asked: bool, ok: bool, value: f32| match (asked, ok) {
        (false, _) => "not set, no hook".to_owned(),
        (true, false) => "1, its hooks not placed".to_owned(),
        (true, true) => value.to_string(),
    };
    println!(
        "population     crowd density {}, traffic density {} (WINMAC_CROWD_DENSITY, WINMAC_TRAFFIC_DENSITY)",
        says(crowd_asked, crowd_ok, winmac_hle::population::crowd()),
        says(traffic_asked, traffic_ok, winmac_hle::population::traffic()),
    );
}

/// `WINMAC_DRAW_SCALE`: holds the title's world detail distance scale at the title's own value times the
/// switch (`winmac_hle::population::hold_detail`). The global is found from the start-up code that stores
/// it, and only where that code is what the table names; no title code is changed. Call before the title runs.
pub fn draw_scale(base: usize) {
    let Some(scale) = winmac_hle::population::draw_scale() else { return };
    let Some(store) = winmac_game::hooks::hooks().detail_scale.as_ref() else {
        tracing::warn!("hook: none in the table (the world detail scale): WINMAC_DRAW_SCALE does nothing");
        return;
    };
    // SAFETY: the image is mapped at `base`; the code's bytes are read.
    let code = unsafe { std::slice::from_raw_parts((base + store.rva) as *const u8, store.code.len()) };
    let Some(at) = (code == store.code).then(|| store.global(code)).flatten() else {
        tracing::warn!("hook: the code at title+{:#x} is not the code the table names: WINMAC_DRAW_SCALE does nothing", store.rva);
        return;
    };
    // SAFETY: the f32 global the title's own start-up code stores, in the image mapped for the process's life.
    unsafe { winmac_hle::population::hold_detail(base + at, scale) };
    println!("draw distance  the world detail scale is held at {scale} of the title's own (WINMAC_DRAW_SCALE)");
}

static RENDER_SIZE: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy)]
enum RenderScale {
    Percent(i32),
    MatchSeriesX,
    SeriesX1440Balanced,
    /// `WINMAC_RENDER_AT`: this size behind this output.
    At { output: (i32, i32), render: (i32, i32) },
}

static RENDER_SCALE: OnceLock<RenderScale> = OnceLock::new();
/// Whether the title renders at a size picked by hand or for its temporal upscaler ([`render_size_set`]).
static RENDER_SET: AtomicBool = AtomicBool::new(false);
static TITLE_SCALER: AtomicUsize = AtomicUsize::new(0);
static SCALER_FEATURES: AtomicUsize = AtomicUsize::new(0);
static TEMPORAL: OnceLock<crate::tables::Temporal> = OnceLock::new();
const RENDER_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// `picked`, or `to` where the title picked `from` and `features` has the bits of `feature`.
fn temporal_choice(picked: u32, features: u8, feature: u8, from: u32, to: u32) -> u32 {
    if picked == from && feature != 0 && features & feature == feature { to } else { picked }
}

extern "system" fn choose_temporal() -> u32 {
    // SAFETY: the title's mode getter initializes its capabilities on the
    // first call. Both pointers belong to the same checked build and remain
    // valid until the process exits.
    let original: extern "system" fn() -> u32 =
        unsafe { std::mem::transmute(TITLE_SCALER.load(Ordering::Acquire)) };
    let picked = original();
    let Some(t) = TEMPORAL.get() else { return picked };
    let ptr = SCALER_FEATURES.load(Ordering::Acquire) as *const u8;
    // SAFETY: as above.
    let features = unsafe { ptr.read_volatile() };
    let choice = temporal_choice(picked, features, t.feature, t.from, t.to);
    static FIRST: std::sync::Once = std::sync::Once::new();
    FIRST.call_once(|| tracing::info!(picked, features, choice, "Series X temporal mode"));
    choice
}

fn render_dimensions(scale: RenderScale, x: i32, y: i32) -> (i32, i32) {
    match scale {
        RenderScale::Percent(p) => (scaled_side(x, p), scaled_side(y, p)),
        // Two thirds of a 1080p output a side, as the title's own Series X path
        // takes it. Never apply the separate Balanced preset in this mode.
        RenderScale::MatchSeriesX if (x, y) == (1920, 1080) => (1280, 720),
        // The 16:9 Series X Balanced profile in WinMac c248491 uses a 16-wide render
        // width and scales height proportionally. Rounding both sides independently
        // would give a different image. Only the dedicated test profile opts in.
        RenderScale::SeriesX1440Balanced if (x, y) == (2560, 1440) => (1472, 828),
        RenderScale::At { output, render } if (x, y) == output => render,
        RenderScale::MatchSeriesX | RenderScale::SeriesX1440Balanced | RenderScale::At { .. } => (x, y),
    }
}

/// Whether the title gets `ours` for an output of `asked`: never more than its `own` answer,
/// except where the size was picked by hand (`WINMAC_RENDER_AT`).
fn takes(scale: RenderScale, asked: (i32, i32), own: (i32, i32), ours: (i32, i32)) -> bool {
    matches!(scale, RenderScale::At { output, .. } if output == asked) || (ours.0 <= own.0 && ours.1 <= own.1)
}

// Restrict experiments to the interval between balanced and the title's quality scale.
fn render_percent(mode: &str) -> Option<i32> {
    match mode.trim() {
        "balanced" => Some(58),
        mode => mode.strip_suffix('%')?.parse().ok().filter(|p| (58..=66).contains(p)),
    }
}

// Round each dimension to the title's 16-pixel grid.
fn scaled_side(output: i32, percent: i32) -> i32 {
    (((i64::from(output) * i64::from(percent) + 800) / 1600) * 16) as i32
}

extern "system" fn scaled_size(context: usize, width: *mut i32, height: *mut i32, x: i32, y: i32) -> i32 {
    type Original = extern "system" fn(usize, *mut i32, *mut i32, i32, i32) -> i32;
    // SAFETY: the checked detour saves this function before the title starts.
    let original: Original = unsafe { std::mem::transmute(RENDER_SIZE.load(Ordering::Acquire)) };
    let result = original(context, width, height, x, y);
    if width.is_null() || height.is_null() || x < 16 || y < 16 {
        return result;
    }
    let Some(&scale) = RENDER_SCALE.get() else { return result };
    let scale = shape_lost().map_or(scale, |(output, render)| behind(output, render));
    let (w, h) = render_dimensions(scale, x, y);
    // SAFETY: the verified function writes these two output dimensions and returns the height.
    unsafe {
        if result != height.read() || !takes(scale, (x, y), (width.read(), result), (w, h)) {
            return result;
        }
        width.write(w);
        height.write(h);
    }
    h
}

fn series_x_temporal_scale(output: &str, mode: &str, trial_1440: bool) -> Option<RenderScale> {
    match output {
        "1920x1080" => Some(RenderScale::MatchSeriesX),
        "2560x1440" if trial_1440 && mode.trim() == "balanced" => Some(RenderScale::SeriesX1440Balanced),
        _ => None,
    }
}

/// The sizes `WINMAC_RENDER_AT` takes, and the outputs they go behind. 2560x1440 is the largest the title itself has.
/// Told to render at 3840x2160 it stopped itself while it loaded. From `OWN_SIZE` on they are 16:9 to the pixel, the three
/// below it as nearly as the title's tiles of 16 allow. None of these is a multiple of 64 high: two such sizes went wrong in
/// the original, 1536x960 with black skin and 1332x832 with coloured water, and nobody knows why.
const RENDER_SIZES: [(i32, i32); 8] =
    [(960, 544), (992, 560), (1120, 624), (1280, 720), (1472, 828), (1664, 936), (1920, 1080), (2560, 1440)];
const RENDER_OUTPUTS: [(i32, i32); 3] = [(1920, 1080), (2560, 1440), (3840, 2160)];
// The other shapes of the picture have a size for each of these but the last (`winmac_loader::shape`), so its table has them too.
const _: () = {
    let mut i = 0;
    while i < RENDER_SIZES.len() {
        let ((w, h), (own_w, own_h)) = (RENDER_SIZES[i], shape::OWN.renders[i]);
        assert!(w as u32 == own_w && h as u32 == own_h);
        i += 1;
    }
    let mut i = 0;
    while i < RENDER_OUTPUTS.len() {
        let ((w, h), (own_w, own_h)) = (RENDER_OUTPUTS[i], shape::OWN.outputs[i].size);
        assert!(w as u32 == own_w && h as u32 == own_h);
        i += 1;
    }
    assert!(RENDER_SIZES.len() == shape::OWN.renders.len() && RENDER_OUTPUTS.len() == shape::OWN.outputs.len());
};

/// What the title renders at by itself for a 1080p output, as a Series S and as a Series X.
const OWN_SIZE: (i32, i32) = (1280, 720);

/// `WINMAC_RENDER_AT=<w>x<h>` (off when unset): the size the title renders at behind `WINMAC_OUTPUT`
/// on the Series X profile's temporal path and on the Series S profile, one of `RENDER_SIZES`. The title
/// itself takes two thirds of its output a side. Here it may be anything up to the output, as long as the
/// upscaler makes less than three times as much a side: FSR 4 has other weights from there on, and neither
/// MetalFX nor AMD's generated frames go further. What is too small for 3840x2160 the launcher asks for behind
/// 2560x1440, and the picture is scaled to the window from there.
fn render_at(output: &str, asked: &str) -> Option<RenderScale> {
    let named = |sizes: &[(i32, i32)], text: &str| sizes.iter().copied().find(|(w, h)| text.trim() == format!("{w}x{h}"));
    let (output, render) = (named(&RENDER_OUTPUTS, output)?, named(&RENDER_SIZES, asked)?);
    let fits = output.0 < 3 * render.0 && output.1 < 3 * render.1;
    (render.0 <= output.0 && fits).then_some(RenderScale::At { output, render })
}

/// [`render_at`], or the `picture` of another shape than 16:9 that the loader has placed (`WINMAC_PICTURE_ASPECT`), which has
/// taken its sizes from the same two switches.
fn render_in(picture: Option<Picture>, output: &str, asked: &str) -> Option<RenderScale> {
    picture.map_or_else(|| render_at(output, asked), |picture| Some(behind(picture.output.size, picture.render)))
}

fn behind(output: Size, render: Size) -> RenderScale {
    let signed = |(w, h): Size| (w as i32, h as i32);
    RenderScale::At { output: signed(output), render: signed(render) }
}

/// Whether [`render_mode`] is going to set the size the title renders at, and why not. A picture in another shape than 16:9
/// goes only then: at its own two thirds of some of those outputs the title would leave its tiles, or come to a multiple of
/// 64 high (`winmac_loader::shape`).
pub fn sets_render_size(base: usize, hash: &str, series_s: bool) -> Result<(), String> {
    if hash != RENDER_BUILD {
        return Err("this version of the title is not known".into());
    }
    if !winmac_hle::modules::fidelityfx::metal_temporal_selected() {
        return Err("it goes with FSR 4 and MetalFX temporal alone (WINMAC_FIDELITYFX_METALFX=temporal)".into());
    }
    let size = ("render size", &FFX_SIZE, scaled_size as *const () as usize, &RENDER_SIZE);
    let known = if series_s {
        group_matches(base, &[size])
    } else {
        if std::env::var("WINMAC_SERIES_X_TEMPORAL").as_deref() != Ok("1") {
            return Err("as a Series X it needs WINMAC_SERIES_X_TEMPORAL=1".into());
        }
        let t = crate::tables::series_x_temporal(None).unwrap_or_else(|| Err("no [series_x_temporal] in a title profile".into()))?;
        group_matches(base, &[size, ("temporal provider", &t.choose, choose_temporal as *const () as usize, &TITLE_SCALER)])
    };
    if known { Ok(()) } else { Err("the title's code is not the one that is known".into()) }
}

/// For the log. HybridMac's window looks for these words in the program: one without them takes no size below the title's own.
fn tell_smaller(scale: RenderScale) {
    if matches!(scale, RenderScale::At { render, .. } if render < OWN_SIZE) {
        tracing::info!("WINMAC_RENDER_AT: that is a smaller picture than the title's own 1280x720");
    }
}

/// Whether `WINMAC_RENDER_AT` asks for more than the title renders at as a Series S.
pub fn renders_larger() -> bool {
    let switch = |name: &str| std::env::var(name).unwrap_or_default();
    larger(render_at(&switch("WINMAC_OUTPUT"), &switch("WINMAC_RENDER_AT")))
}

fn larger(scale: Option<RenderScale>) -> bool {
    matches!(scale, Some(RenderScale::At { render, .. }) if render > OWN_SIZE)
}

/// Whether [`render_mode`] has set the size, with every detour in its place. [`sets_render_size`] cannot tell that before: there
/// may be no room for one near the title's code.
pub fn render_size_set() -> bool {
    RENDER_SET.load(Ordering::Relaxed)
}

pub fn render_mode(base: usize, hash: &str) {
    let switch = |name: &str| std::env::var(name).unwrap_or_default();
    let (output, asked) = (switch("WINMAC_OUTPUT"), switch("WINMAC_RENDER_AT"));
    let picked = render_in(shape_placed(), &output, &asked);
    if picked.is_none() && !asked.trim().is_empty() {
        tracing::warn!("WINMAC_RENDER_AT={asked}: not a size for an output of {output}, left out");
    }
    if std::env::var("WINMAC_SERIES_X_TEMPORAL").as_deref() == Ok("1")
        && winmac_hle::console::current() == winmac_hle::console::Console::SeriesX
        && winmac_hle::modules::fidelityfx::metal_temporal_selected()
        && let Some(scale) = picked.or_else(|| {
            series_x_temporal_scale(&output, &switch("WINMAC_UPSCALER_MODE"), switch("WINMAC_TEST_SERIES_X_1440") == "1")
        })
    {
        if hash != RENDER_BUILD {
            tracing::warn!("Series X temporal unavailable for this title build");
            return;
        }
        return match_series_x(base, scale);
    }
    // The Series S profile picks this upscaler by itself: it only gets the size.
    if winmac_hle::console::current() == winmac_hle::console::Console::SeriesS
        && winmac_hle::modules::fidelityfx::metal_temporal_selected()
        && let Some(scale) = picked
    {
        if hash != RENDER_BUILD {
            tracing::warn!("WINMAC_RENDER_AT={asked}: unavailable for this title build");
            return;
        }
        let group = [("render size", &FFX_SIZE, scaled_size as *const () as usize, &RENDER_SIZE)];
        if group_matches(base, &group) && RENDER_SCALE.set(scale).is_ok() && place_group(base, &group) {
            RENDER_SET.store(true, Ordering::Relaxed);
            let output = output.trim();
            tracing::info!("WINMAC_RENDER_AT={asked}: requested the {asked} to {output} FidelityFX path as a Series S");
            tell_smaller(scale);
        }
        return;
    }
    let Ok(mode) = std::env::var("WINMAC_UPSCALER_MODE") else { return };
    if matches!(mode.trim(), "" | "quality") {
        return;
    }
    let Some(percent) = render_percent(&mode) else {
        tracing::warn!("WINMAC_UPSCALER_MODE accepts balanced, quality or 58% through 66%, keeping the title's size");
        return;
    };
    if hash != RENDER_BUILD {
        tracing::warn!("render scale override unavailable for this title build");
        return;
    }
    let group = [("render size", &FFX_SIZE, scaled_size as *const () as usize, &RENDER_SIZE)];
    if group_matches(base, &group) && RENDER_SCALE.set(RenderScale::Percent(percent)).is_ok() && place_group(base, &group) {
        tracing::info!("WINMAC_UPSCALER_MODE={mode}: using {percent}% render scale on the FidelityFX path");
    }
}

/// The title's choice of camera as it was, and what the profile says of its view.
static CHOOSE_CAMERA: AtomicUsize = AtomicUsize::new(0);
static VIEW: OnceLock<View> = OnceLock::new();

struct View {
    /// The title's function that gives the state of the view.
    state: usize,
    number_at: usize,
    number: u32,
}

/// In front of the title's choice of camera. Nobody here knows what that function takes, so everything a call may
/// change is kept: the title's function then finds every argument where its caller left it, on the stack too.
#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
extern "system" fn choose_camera() {
    core::arch::naked_asm!(
        // Seven registers and the return address are 64 bytes: the stack is aligned for the call again.
        "push rax",
        "push rcx",
        "push rdx",
        "push r8",
        "push r9",
        "push r10",
        "push r11",
        "sub rsp, 0x80", // 32 bytes for the callee, then six registers of 16
        "movups [rsp + 0x20], xmm0",
        "movups [rsp + 0x30], xmm1",
        "movups [rsp + 0x40], xmm2",
        "movups [rsp + 0x50], xmm3",
        "movups [rsp + 0x60], xmm4",
        "movups [rsp + 0x70], xmm5",
        "call {before}",
        "movups xmm0, [rsp + 0x20]",
        "movups xmm1, [rsp + 0x30]",
        "movups xmm2, [rsp + 0x40]",
        "movups xmm3, [rsp + 0x50]",
        "movups xmm4, [rsp + 0x60]",
        "movups xmm5, [rsp + 0x70]",
        "add rsp, 0x80",
        "pop r11",
        "pop r10",
        "pop r9",
        "pop r8",
        "pop rdx",
        "pop rcx",
        "pop rax",
        "jmp qword ptr [rip + {title}]",
        before = sym before_choosing,
        title = sym CHOOSE_CAMERA,
    )
}

#[cfg(target_arch = "x86_64")]
fn choose_camera_addr() -> Result<usize, &'static str> {
    Ok(choose_camera as *const () as usize)
}

/// The title enters as x86-64 code. Only the call to `before_choosing` crosses into ARM64EC.
#[cfg(target_arch = "arm64ec")]
fn choose_camera_addr() -> Result<usize, &'static str> {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn VirtualProtect(base: *const c_void, size: usize, protection: u32, old: *mut u32) -> i32;
        fn GetCurrentProcess() -> *mut c_void;
        fn FlushInstructionCache(process: *mut c_void, base: *const c_void, size: usize) -> i32;
    }

    static ENTRY: OnceLock<Result<usize, &'static str>> = OnceLock::new();
    *ENTRY.get_or_init(|| {
        let mut code = vec![
            0x50, 0x51, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x53, // push rax, rcx, rdx, r8..r11
            0x48, 0x81, 0xec, 0x80, 0, 0, 0, // sub rsp, 0x80 (aligned, including 32 bytes of shadow space)
        ];
        for xmm in 0..6 {
            code.extend([0x0f, 0x11, 0x44 + 8 * xmm, 0x24, 0x20 + 16 * xmm]); // movups [rsp+offset], xmmN
        }
        code.extend([0x48, 0xb8]); // mov rax, before_choosing
        code.extend((before_choosing as *const () as usize).to_le_bytes());
        code.extend([0xff, 0xd0]); // call rax
        for xmm in 0..6 {
            code.extend([0x0f, 0x10, 0x44 + 8 * xmm, 0x24, 0x20 + 16 * xmm]); // movups xmmN, [rsp+offset]
        }
        code.extend([
            0x48, 0x81, 0xc4, 0x80, 0, 0, 0, // add rsp, 0x80
            0x41, 0x5b, 0x41, 0x5a, 0x41, 0x59, 0x41, 0x58, 0x5a, 0x59, 0x58, // pop r11..r8, rdx, rcx, rax
            0xff, 0x25, // jmp qword ptr [rip + disp32]
        ]);
        // detour() publishes the original in this slot after we build the bridge. Read it at each jump.
        let slot = CHOOSE_CAMERA.as_ptr() as usize;
        let len = code.len() + 4;
        let entry = winmac_loader::near_data(slot, len).map_err(|_| "no room near the camera trampoline slot")?;
        let disp = i32::try_from(slot as i64 - (entry + len) as i64).map_err(|_| "camera trampoline out of reach")?;
        code.extend(disp.to_le_bytes());

        // SAFETY: near_data allocated a private writable page. Publish it only after the complete code is executable.
        unsafe {
            let base = entry as *mut u8;
            base.copy_from_nonoverlapping(code.as_ptr(), len);
            let mut old = 0;
            const PAGE_EXECUTE_READ: u32 = 0x20;
            if VirtualProtect(base.cast(), len, PAGE_EXECUTE_READ, &mut old) == 0
                || FlushInstructionCache(GetCurrentProcess(), base.cast(), len) == 0
            {
                return Err("could not make the camera bridge executable");
            }
        }
        Ok(entry)
    })
}

extern "system" fn before_choosing() {
    let Some(v) = VIEW.get() else { return };
    // SAFETY: called on the thread on which the title is about to ask the same function for the same state, which then
    // is null or alive. The profile is this build's (its BLAKE3) and says where in it the number is.
    unsafe {
        winmac_hle::first_person::choosing(v.number, || {
            let state = std::mem::transmute::<usize, extern "system" fn() -> usize>(v.state)();
            if state == 0 { std::ptr::null_mut() } else { (state + v.number_at) as *mut u32 }
        });
    }
}

/// First person (`winmac_hle::first_person`): the title's choice of camera in the image at `base` passes by the layer
/// from now on. The places are the title profile's (`[first_person]`): without them nothing is placed. Call before the
/// title runs.
pub fn first_person(base: usize) {
    let asked = std::env::var("WINMAC_FIRST_PERSON").as_deref() == Ok("1");
    let t = match crate::tables::first_person(None) {
        Some(Ok(t)) => t,
        Some(Err(why)) => return println!("first person   not there: {why}"),
        None if asked => return println!("first person   WINMAC_FIRST_PERSON=1 left out: no [first_person] in a title profile"),
        None => return,
    };
    let hook = match choose_camera_addr() {
        Ok(hook) => hook,
        Err(why) => return println!("first person   not there: {why}"),
    };
    let group = [("the choice of camera", &t.choose, hook, &CHOOSE_CAMERA)];
    if !group_matches(base, &group) || VIEW.set(View { state: base + t.view, number_at: t.number_at, number: t.number }).is_err() {
        return println!("first person   not there: the title's code is not the one the profile names");
    }
    if place_group(base, &group) {
        winmac_hle::first_person::placed();
        println!("first person   {} (F7, the menu, or both shoulders and the d-pad down)", if winmac_hle::first_person::on() { "on" } else { "off" });
    }
}

/// The detour passes everything on, and the view is changed before the title chooses. A made-up title: its function
/// takes six arguments, two of them on the stack and one a float.
#[test]
fn the_choice_of_camera_keeps_its_arguments() {
    static STATE: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
    extern "system" fn state() -> usize {
        STATE.as_ptr() as usize
    }
    extern "system" fn choose(a: u64, b: f64, c: u64, d: u64, e: u64, f: u64) -> u64 {
        assert_eq!((a, b, c, d, e, f), (1, 2.5, 3, 4, 5, 6));
        STATE[2].load(Ordering::Acquire) as u32 as u64
    }
    CHOOSE_CAMERA.store(choose as *const () as usize, Ordering::Release);
    assert!(VIEW.set(View { state: state as *const () as usize, number_at: 16, number: 7 }).is_ok());
    STATE[2].store(3, Ordering::Release);
    // SAFETY: the detour has the signature of the function behind it.
    let call: extern "system" fn(u64, f64, u64, u64, u64, u64) -> u64 = unsafe { std::mem::transmute(choose_camera_addr().unwrap()) };
    for (on, number) in [(false, 3), (true, 7), (true, 7), (false, 3)] {
        winmac_hle::first_person::set(on);
        assert_eq!(call(1, 2.5, 3, 4, 5, 6), number);
    }
}

/// The title's function that runs in every frame while its map is open, as it was, and whether it ran since somebody asked.
#[cfg_attr(target_arch = "arm64ec", unsafe(export_name = "winmac_x64_MAP_FRAME"))]
static MAP_FRAME: AtomicUsize = AtomicUsize::new(0);
#[cfg_attr(target_arch = "arm64ec", unsafe(export_name = "winmac_x64_MAP_OPEN"))]
static MAP_OPEN: AtomicBool = AtomicBool::new(false);

/// In front of that function: takes a note, and changes nothing the title could see, no register and no flag.
#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
extern "system" fn map_frame() {
    core::arch::naked_asm!(
        "mov byte ptr [rip + {open}], 1",
        "jmp qword ptr [rip + {title}]",
        open = sym MAP_OPEN,
        title = sym MAP_FRAME,
    )
}

#[cfg(target_arch = "arm64ec")]
unsafe extern "system" {
    #[link_name = "winmac_x64_map_frame"]
    fn map_frame();
}

/// Whether the player sits at the wheel (`winmac_hle::seat`), so that the driving keys go on and off by themselves. The
/// places are the title profile's (`[seat]`): without them, or with `WINMAC_SEAT=0`, G is the only switch. Call before the
/// title runs.
pub fn seat(base: usize, info: &winmac_pe::ImageInfo) {
    const BY_HAND: &str = "driving keys   G switches them";
    if std::env::var("WINMAC_SEAT").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false")) {
        return println!("{BY_HAND} (WINMAC_SEAT)");
    }
    let s = match crate::tables::seat(None) {
        Some(Ok(s)) => s,
        Some(Err(why)) => return println!("{BY_HAND}: {why}"),
        None => return println!("{BY_HAND}: no [seat] in a title profile"),
    };
    if !winmac_hle::seat::in_the_title(&s, &info.sections) {
        return println!("{BY_HAND}: the profile's places are not in the title");
    }
    let entry: &'static [u8] = Box::leak(s.map.bytes.clone().into_boxed_slice());
    let map = winmac_game::hooks::Function { rva: s.map.rva as usize, entry, rip_relative: &[] };
    let group = [("the title's map", &map, map_frame as *const () as usize, &MAP_FRAME)];
    if !group_matches(base, &group) {
        return println!("{BY_HAND}: the title's code is not the one the profile names");
    }
    if !place_group(base, &group) {
        return println!("{BY_HAND}: the title's map cannot be watched");
    }
    // SAFETY: the table and its places were just checked, and the image stays mapped for the run.
    if unsafe { winmac_hle::seat::placed(base, s, &MAP_OPEN) } {
        println!("driving keys   by themselves at the wheel (G switches by hand)");
    }
}

/// The detour takes its note, and the function behind it finds every argument. A made-up title: six arguments, two of
/// them on the stack and one a float.
#[test]
fn the_map_keeps_its_arguments() {
    extern "system" fn frame(a: u64, b: f64, c: u64, d: u64, e: u64, f: u64) -> u64 {
        assert_eq!((a, b, c, d, e, f), (1, 2.5, 3, 4, 5, 6));
        7
    }
    MAP_FRAME.store(frame as *const () as usize, Ordering::Release);
    // SAFETY: the detour has the signature of the function behind it.
    let call: extern "system" fn(u64, f64, u64, u64, u64, u64) -> u64 = unsafe { std::mem::transmute(map_frame as *const ()) };
    assert!(!MAP_OPEN.load(Ordering::Acquire));
    assert_eq!(call(1, 2.5, 3, 4, 5, 6), 7);
    assert!(MAP_OPEN.swap(false, Ordering::AcqRel));
}

const FFX_SIZE: winmac_game::hooks::Function = winmac_game::hooks::Function {
    rva: 0x28E_F680,
    entry: &[0x41, 0x56, 0x56, 0x57, 0x53],
    rip_relative: &[],
};

/// `WINMAC_SERIES_X_TEMPORAL=1`: has the title run its temporal upscaler
/// (which the host's FidelityFX serves) where the Series X profile would pick
/// another. The place is the title profile's (`[series_x_temporal]`): without
/// it the title keeps its own choice and size. Both entries are checked before
/// either hook is placed; the size goes first, so that a failure cannot leave
/// a full-resolution temporal path.
fn match_series_x(base: usize, scale: RenderScale) {
    let t = match crate::tables::series_x_temporal(None) {
        Some(Ok(t)) => t,
        Some(Err(why)) => return println!("series x       WINMAC_SERIES_X_TEMPORAL=1 not applied: {why}"),
        None => return println!("series x       WINMAC_SERIES_X_TEMPORAL=1 left out: no [series_x_temporal] in a title profile"),
    };
    let group = [
        ("render size", &FFX_SIZE, scaled_size as *const () as usize, &RENDER_SIZE),
        ("temporal provider", &t.choose, choose_temporal as *const () as usize, &TITLE_SCALER),
    ];
    if !group_matches(base, &group) || RENDER_SCALE.set(scale).is_err() || TEMPORAL.set(t).is_err() {
        return;
    }
    SCALER_FEATURES.store(base + t.features, Ordering::Release);
    if place_group(base, &group) {
        RENDER_SET.store(true, Ordering::Relaxed);
        if matches!(scale, RenderScale::SeriesX1440Balanced) {
            tracing::info!("WINMAC_TEST_SERIES_X_1440=1: requested the 1472x828 to 2560x1440 FidelityFX path");
        } else if let RenderScale::At { output: (ow, oh), render: (w, h) } = scale {
            tracing::info!("WINMAC_RENDER_AT={w}x{h}: requested the {w}x{h} to {ow}x{oh} FidelityFX path");
            tell_smaller(scale);
        } else {
            tracing::info!("WINMAC_SERIES_X_TEMPORAL=1: requested the 720p to 1080p FidelityFX path");
        }
    }
}

#[test]
fn series_x_temporal_preserves_unavailable_and_unknown_modes() {
    // Invented choices: 3 becomes 9 where bit 2 is set.
    for features in 0..=u8::MAX {
        let expected = if features & 4 == 0 { 3 } else { 9 };
        assert_eq!(temporal_choice(3, features, 4, 3, 9), expected);
        for mode in [0, 1, 5, 9, 10, u32::MAX] {
            assert_eq!(temporal_choice(mode, features, 4, 3, 9), mode);
        }
        assert_eq!(temporal_choice(3, features, 0, 3, 9), 3, "no bit named");
    }
    assert_eq!(render_dimensions(RenderScale::MatchSeriesX, 1920, 1080), (1280, 720));
    assert_eq!(render_dimensions(RenderScale::MatchSeriesX, 1280, 720), (1280, 720));
    assert_eq!(render_dimensions(RenderScale::Percent(58), 1920, 1080), (1120, 624));
}

#[test]
fn balanced_render_dimensions() {
    for (output, expected) in [(1920, 1120), (1080, 624), (1280, 736), (720, 416), (1664, 960), (936, 544)] {
        assert_eq!(scaled_side(output, 58), expected);
    }
}

#[test]
fn render_percent_is_bounded_and_grid_aligned() {
    assert_eq!(render_percent("balanced"), Some(58));
    for invalid in ["quality", "57%", "67%", "65", "0.65", ""] {
        assert_eq!(render_percent(invalid), None);
    }
    for (mode, expected) in [("58%", (1120, 624)), ("62%", (1184, 672)), ("65%", (1248, 704)), ("66%", (1264, 720))] {
        let p = render_percent(mode).unwrap();
        assert_eq!((scaled_side(1920, p), scaled_side(1080, p)), expected);
    }
}

#[test]
fn series_x_1440_is_explicit_and_bounded() {
    for mode in ["balanced", "quality", "58%", "performance", ""] {
        for trial in [false, true] {
            let base = series_x_temporal_scale("1920x1080", mode, trial).unwrap();
            assert_eq!(render_dimensions(base, 1920, 1080), (1280, 720));
            assert_eq!(render_dimensions(base, 2560, 1440), (2560, 1440));
            assert!(series_x_temporal_scale("2304x1440", mode, trial).is_none());
            assert!(series_x_temporal_scale("3840x2160", mode, trial).is_none());
            let high = series_x_temporal_scale("2560x1440", mode, trial);
            assert_eq!(high.is_some(), trial && mode == "balanced");
            if let Some(scale) = high {
                assert_eq!(render_dimensions(scale, 2560, 1440), (1472, 828));
                assert_eq!(render_dimensions(scale, 1920, 1080), (1920, 1080));
                assert_eq!(render_dimensions(scale, 3840, 2160), (3840, 2160));
            }
        }
    }
}

#[test]
fn a_render_size_by_hand_is_one_of_a_fixed_list() {
    let mut pairs = Vec::new();
    for output in RENDER_OUTPUTS {
        for render in RENDER_SIZES {
            let (out, asked) = (format!("{}x{}", output.0, output.1), format!(" {}x{} ", render.0, render.1));
            let Some(scale) = render_at(&out, &asked) else { continue };
            pairs.push((output.1, render.1));
            assert_eq!(render_dimensions(scale, output.0, output.1), render);
            // More than the title's own two thirds only behind the output it was picked for.
            assert!(takes(scale, output, (output.0 * 2 / 3, output.1 * 2 / 3), render));
            for (x, y) in [(1280, 720), (1664, 936), (1440, 2560)] {
                assert_eq!(render_dimensions(scale, x, y), (x, y));
                assert!(!takes(scale, (x, y), (x * 2 / 3, y * 2 / 3), (x, y)));
            }
        }
    }
    let behind = |output: i32| pairs.iter().filter(|p| p.0 == output).map(|p| p.1).collect::<Vec<_>>();
    assert_eq!(behind(1080), [544, 560, 624, 720, 828, 936, 1080]);
    assert_eq!(behind(1440), [544, 560, 624, 720, 828, 936, 1080, 1440]);
    assert_eq!(behind(2160), [828, 936, 1080, 1440]);
    for (output, asked) in [("1920x1080", ""), ("1920x1080", "1024x576"), ("1920x1080", "1280X720"), ("1280x720", "1280x720"), ("", "1280x720"), ("3840x2160", "3840x2160")] {
        assert!(render_at(output, asked).is_none(), "{asked} behind {output}");
    }
}

#[test]
fn a_picture_in_another_shape_has_its_own_render_size_and_changes_no_other() {
    assert!(shape_placed().is_none() && shape_lost().is_none());
    let text = |(w, h): (i32, i32)| format!("{w}x{h}");
    let sizes = |scale: Option<RenderScale>| match scale {
        Some(RenderScale::At { output, render }) => Some((output, render)),
        _ => None,
    };
    // In 16:9 what goes is what went, and nothing goes with a size of another shape.
    for render in RENDER_SIZES.map(text).iter().map(String::as_str).chain(["", "1280x800", "960x600", "1712x720"]) {
        for output in RENDER_OUTPUTS.map(text) {
            assert_eq!(sizes(render_in(None, &output, render)), sizes(render_at(&output, render)), "{render} behind {output}");
        }
        for output in shape::SHAPES.iter().flat_map(|shape| shape.outputs).map(|out| out.size) {
            assert!(render_in(None, &format!("{}x{}", output.0, output.1), render).is_none(), "{render} behind {output:?}");
        }
    }
    for shape in &shape::SHAPES {
        for output in shape.outputs {
            for &render in shape.renders.iter().filter(|&&render| shape::goes(output.size, render)) {
                let scale = render_in(Some(Picture { shape, output, render }), "nothing", "nothing").unwrap();
                let ((ow, oh), (w, h)) = (output.size, render);
                let ((ow, oh), (w, h)) = ((ow as i32, oh as i32), (w as i32, h as i32));
                assert_eq!(render_dimensions(scale, ow, oh), (w, h));
                assert!(takes(scale, (ow, oh), (ow * 2 / 3, oh * 2 / 3), (w, h)));
                for (x, y) in RENDER_OUTPUTS.into_iter().chain([(1280, 720), (3840, 2400)]) {
                    assert_eq!(render_dimensions(scale, x, y), (x, y));
                    assert!(!takes(scale, (x, y), (x * 2 / 3, y * 2 / 3), (x, y)));
                }
            }
        }
    }
}

#[test]
fn a_smaller_render_size_is_on_the_titles_tiles_and_nearly_as_wide() {
    let (small, rest) = RENDER_SIZES.split_at(3);
    assert!(small.iter().all(|size| *size < OWN_SIZE) && rest[0] == OWN_SIZE);
    assert!(rest.iter().all(|(w, h)| w * 9 == h * 16));
    for &(w, h) in small {
        assert!(w % 16 == 0 && h % 16 == 0 && h % 64 != 0, "{w}x{h}");
        // Within a hundredth of 16:9, and a tile more or less in height is further from it.
        let off = |h: i32| (w * 9 - h * 16).abs();
        assert!(off(h) * 100 < h * 16 && off(h - 16) > off(h) && off(h + 16) > off(h), "{w}x{h}");
    }
}

#[test]
fn only_a_larger_render_size_than_the_titles_own_takes_more_memory() {
    let sizes: Vec<_> = RENDER_SIZES.into_iter().filter(|(w, h)| larger(render_at("1920x1080", &format!("{w}x{h}")))).collect();
    assert_eq!(sizes, [(1472, 828), (1664, 936), (1920, 1080)]);
    assert!(larger(render_at("2560x1440", "2560x1440")) && !larger(render_at("2560x1440", "1280x720")) && !larger(None));
}

#[test]
fn the_other_render_modes_never_enlarge() {
    for scale in [RenderScale::MatchSeriesX, RenderScale::SeriesX1440Balanced, RenderScale::Percent(66)] {
        assert!(takes(scale, (1920, 1080), (1280, 720), (1280, 720)));
        assert!(!takes(scale, (1920, 1080), (1280, 720), (1296, 720)));
        assert!(!takes(scale, (1920, 1080), (1280, 720), (1280, 736)));
    }
}
