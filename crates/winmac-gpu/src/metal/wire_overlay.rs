//! mac: `WINMAC_WIRE_OVERLAY=1` (opt-in B.3d test; `0` turns it off): overhead wires drawn again at output resolution after the
//! temporal upscale.
//!
//! The title draws power lines and similar thin geometry with conservative rasterization, which lights
//! every pixel a triangle touches. Apple GPUs have none, so at render resolution a wire thinner than a
//! pixel loses most of its pixels, and the upscaler (MetalFX or FSR 4) is left with a thin, broken line.
//!
//! Such draws (opaque scene geometry with conservative rasterization: [`scene_wire`]) stay in the
//! G-buffer as they are, and are kept ([`Capture`]): the title's vertex or mesh program and its arguments,
//! with the bridge's coverage fragment program in place of the title's. Right after the upscale, in
//! submission order (`metal::queue`), they are drawn again into an `R16Float` coverage target of the
//! output's size, at a grid of sub-pixel offsets, each adding its share of coverage where the wire is not
//! behind the scene depth. A compute pass (`K_WIRE_RESOLVE`, tools/metal/bridge/wire-overlay.h) then
//! darkens the upscaled colour toward the wire colour by that coverage, in a tone-mapped space, so a
//! sub-pixel wire against bright sky stays a smooth, anti-aliased line once the title tone-maps.
//!
//! AMD Redstone makes its pictures in between from depth and motion at render size, where such a wire is there only in places: it comes
//! out in pieces. With Redstone's files there and a last step of our own in it (`WINMAC_REDSTONE_CLEAN=1`; AMD's hardly gains by them) the
//! coverage target keeps in its alpha how near each wire is, and the resolve hands the whole wires on to it ([`keeps_depth`]).
//!
//! What these draws read is the title's memory, some 35 ms after the title's own draw read it, and by then the title may have been told that
//! the GPU is done with it. Whatever stands there then makes the points of the wires, and nothing hides or clips what comes of it: a picture's
//! wires could fill the output thousands of times over and hold the GPU for seconds, which macOS ends the title for. So each wire is first
//! counted in a picture of [`SMALL`] pixels, and one that would fill more than half of it is left out (`K_WIRE_GUARD`,
//! tools/metal/bridge/wire-overlay.h). And what a wire reads is noted behind the title's own draws ([`note`]), in the same submission, so
//! before the title can be told; a wire is left out as well if that is not what stands there right ahead of its second draw. The GPU does
//! both looks. The bridge says in the log how many were left out.
//!
//! Adapted from earlier GPL-3.0-or-later projects (see NOTICE).
//!
//! Switches (read once):
//! - `WINMAC_WIRE_MOTION=0`: AMD Redstone does not get the whole wires with a last step of our own either.
//! - `WINMAC_WIRE_OVERLAY=1`: on (off by default; unset or `0`: off).
//! - `WINMAC_WIRE_OVERLAY_COLOR=r,g,b` (or one value): linear colour wires darken toward (0.05).
//! - `WINMAC_WIRE_OVERLAY_SAMPLES=1|4|9`: draws per wire at sub-pixel offsets (9, a 3x3 grid).
//! - `WINMAC_WIRE_AA=9x1|5x4|3x8|5x8`: so many draws per wire with so many samples a pixel each, in places that lie better than the grid's ([`Pattern`];
//!   off by default). Without what it needs, and with [`keeps_depth`] where a mean of depths would be none, a picture is drawn with the grid.
//! - `WINMAC_WIRE_OVERLAY_GAIN`: coverage multiplier (0.85).
//! - `WINMAC_WIRE_OVERLAY_BIAS`: relative depth tolerance (0.01).
//! - `WINMAC_WIRE_OVERLAY_SEEN=0`: one near depth of the four around a pixel hides a wire in all of it, as before; otherwise each hides its part.
//! - `WINMAC_WIRE_OVERLAY_FADE=<metres>`: fades wires out toward this distance (140; 0: none; reversed
//!   depth only).
//! - `WINMAC_WIRE_GUARD=0`: nothing is counted or noted and every wire is drawn, whatever it covers or reads (on by default). `count`: each wire is
//!   counted, but what it reads is not noted, so none is left out for that. For a title that writes to what its wires read while they wait.
//! - `WINMAC_WIRE_OVERLAY_JITTER=1|-1|0`: takes the upscaler's jitter out of the replay (1), adds it
//!   (-1) or leaves it (0).

use std::ffi::OsStr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use super::stream::{Attachment, RenderStage, Stream, WIRE_LOOKS, WIRES_MOST, WireOne};
use super::{Handle, Metal, Object, TextureArgs};
use crate::pipeline::metal::{MetalPipeline, Raster};

struct Config {
    on: bool,
    guard: bool,
    /// What a wire reads is noted and looked at again (only with `guard`).
    notes: bool,
    color: [f32; 3],
    gain: f32,
    bias: f32,
    fade: f32,
    jitter: f32,
    /// Each of the four depths around a pixel hides its part of a wire (else one of them all of it).
    parts: bool,
    samples: Vec<(f32, f32)>,
    aa: Option<Pattern>,
}

/// `WINMAC_WIRE_AA`: where a wire is looked for in a pixel of the output. Each draw is moved by one of `draws` (output pixels) and has `samples` places
/// in a pixel, which the chip draws at once: 1, 4 or 8, where Metal has them.
#[derive(Clone, Debug, PartialEq)]
struct Pattern {
    draws: Vec<(f32, f32)>,
    samples: u32,
}

/// The pattern `name`. A thin wire is whole where it meets a sample in every pixel that it goes through. The grid of nine has only three heights, so a
/// wire that is nearly level is missed by all of them for many pixels in a row. `9x1` has nine heights and nine columns for the same nine draws. In the
/// others the draws are moved by so much that the samples of the chip fall between each other: `5x8` turns them around the middle, `3x8` and `5x4` are the
/// best that a search over all places found (in 1/128 of a pixel). By my own calculation, in all directions and in those of up to 7 degrees beside level and
/// upright, a wire of a tenth of a pixel is missed in so many of 100 pixels along it: the grid 27 and 58, `9x1` 27 and 18, `5x4` 6 and 1, `3x8` 3 and 0,
/// `5x8` none. On an M5 Pro `3x8` takes as long as the grid at 1080p (measured, wire-patterns-chip.sh).
fn pattern(name: &str) -> Option<Pattern> {
    let turned = |of: &[(f32, f32)], unit: f32| {
        let mut draws = vec![(0.0, 0.0)];
        for &(x, y) in of {
            draws.extend([(x, y), (-y, x), (-x, -y), (y, -x)].map(|(x, y)| (x / unit, y / unit)));
        }
        draws
    };
    let moved = |by: &[(f32, f32)]| by.iter().map(|&(x, y)| (x / 128.0, y / 128.0)).collect::<Vec<_>>();
    let (draws, samples) = match name {
        "9x1" => ([1, 6, 0, 4, 7, 2, 3, 8, 5].iter().enumerate().map(|(x, &y)| ((x as f32 - 4.0) / 9.0, (y as f32 - 4.0) / 9.0)).collect(), 1),
        "5x4" => (moved(&[(-7.0, 6.0), (-33.0, -10.0), (-26.0, 14.0), (47.0, -9.0), (19.0, -1.0)]), 4),
        "3x8" => (moved(&[(7.0, 5.0), (0.0, -17.0), (-7.0, 12.0)]), 8),
        "5x8" => (turned(&[(16.0, 2.0)], 40.0), 8),
        _ => return None,
    };
    Some(Pattern { draws, samples })
}

/// How many samples a pixel of the tile picture has that `WINMAC_WIRE_AA` wants, if it wants one and there may be one.
pub(crate) fn samples() -> Option<u32> {
    config().aa.as_ref().map(|p| p.samples).filter(|&n| n > 1 && !keeps_depth())
}

/// What a picture is drawn with, and into which tile picture if it has several samples a pixel: `WINMAC_WIRE_AA`'s if all `items` can, else the grid.
fn drawn_with<'a>(grid: &'a [(f32, f32)], aa: Option<&'a Pattern>, whole: bool, all: bool, tile: impl FnOnce(u32) -> Option<Handle>) -> (&'a [(f32, f32)], Option<(u32, Handle)>) {
    match aa {
        Some(p) if p.samples == 1 => (&p.draws, None),
        Some(p) if !whole && all => tile(p.samples).map_or((grid, None), |t| (&p.draws, Some((p.samples, t)))),
        _ => (grid, None),
    }
}

fn env_f32(name: &str) -> Option<f32> {
    std::env::var(name).ok().and_then(|v| v.trim().parse::<f32>().ok()).filter(|f| f.is_finite())
}

fn config() -> &'static Config {
    static C: OnceLock<Config> = OnceLock::new();
    C.get_or_init(|| {
        let color = std::env::var("WINMAC_WIRE_OVERLAY_COLOR")
            .ok()
            .and_then(|v| {
                let parts: Vec<f32> = v.split(',').filter_map(|p| p.trim().parse::<f32>().ok()).collect();
                match parts.as_slice() {
                    [g] => Some([*g; 3]),
                    [r, g, b] => Some([*r, *g, *b]),
                    _ => None,
                }
            })
            .map_or([0.05; 3], |c| c.map(|x| x.max(0.0)));
        let n = std::env::var("WINMAC_WIRE_OVERLAY_SAMPLES").ok().and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(9);
        let (guard, notes) = guard_of(std::env::var_os("WINMAC_WIRE_GUARD").as_deref());
        let c = Config {
            on: crate::switch::on("WINMAC_WIRE_OVERLAY"),
            guard,
            notes,
            color,
            gain: env_f32("WINMAC_WIRE_OVERLAY_GAIN").map_or(0.85, |g| g.max(0.0)),
            bias: env_f32("WINMAC_WIRE_OVERLAY_BIAS").map_or(0.01, |b| b.clamp(0.0, 1.0)),
            fade: env_f32("WINMAC_WIRE_OVERLAY_FADE").map_or(140.0, |f| f.max(0.0)),
            jitter: env_f32("WINMAC_WIRE_OVERLAY_JITTER").map_or(1.0, |j| j.clamp(-1.0, 1.0)),
            parts: std::env::var_os("WINMAC_WIRE_OVERLAY_SEEN").is_none_or(|v| v != "0"),
            samples: sample_offsets(n),
            aa: std::env::var("WINMAC_WIRE_AA").ok().and_then(|v| pattern(v.trim())),
        };
        if c.on {
            tracing::info!(
                color = ?c.color,
                samples = c.samples.len() as u64,
                aa = ?c.aa.as_ref().map(|p| (p.draws.len(), p.samples)),
                gain = c.gain,
                bias = c.bias,
                fade = c.fade,
                jitter = c.jitter,
                parts = c.parts,
                guard = c.guard,
                notes = c.notes,
                "WINMAC_WIRE_OVERLAY: wires drawn again at output resolution after the upscale"
            );
        }
        c
    })
}

/// Sub-pixel offsets (output pixels) of the `n` draws per wire: 1, a 2x2 grid or a 3x3 grid, centred on
/// the pixel.
fn sample_offsets(n: u32) -> Vec<(f32, f32)> {
    let grid = match n {
        0 | 1 => 1,
        2..=4 => 2,
        _ => 3,
    };
    let step = 1.0 / grid as f32;
    let first = -0.5 + step / 2.0;
    (0..grid * grid).map(|i| (first + (i % grid) as f32 * step, first + (i / grid) as f32 * step)).collect()
}

/// Whether the coverage target keeps the wires' depth as well, for AMD Redstone: a last step of our own is asked for, its files are there
/// (they may be switched on while the title runs), the output is the only one there is such a step for, and nothing says otherwise.
pub(crate) fn keeps_depth() -> bool {
    static KEEPS: OnceLock<bool> = OnceLock::new();
    *KEEPS.get_or_init(|| {
        let [own, root, output, motion] =
            ["WINMAC_REDSTONE_CLEAN", "WINMAC_REDSTONE_ROOT", "WINMAC_OUTPUT", "WINMAC_WIRE_MOTION"].map(std::env::var_os);
        keeps(own.as_deref(), root.as_deref(), output.as_deref(), motion.as_deref())
    })
}

/// [`keeps_depth`] by its four switches. At a larger output the depth would take 22 MB (1440p) or 50 MB (4K) for nothing.
fn keeps(own: Option<&OsStr>, root: Option<&OsStr>, output: Option<&OsStr>, motion: Option<&OsStr>) -> bool {
    own.is_some_and(|o| o == "1")
        && root.is_some_and(|r| !r.is_empty())
        && output.is_none_or(|o| o == "1920x1080")
        && motion.is_none_or(|m| m != "0")
}

/// The coverage target's format: coverage in red, with [`keeps_depth`] the nearest wire's reversed depth in alpha.
pub(crate) fn format() -> u64 {
    use super::format::mtl;
    if keeps_depth() { mtl::RGBA16_FLOAT } else { mtl::R16_FLOAT }
}

/// The picture in which the samples of each wire are counted ahead of the real draws. Both numbers are odd, so that there are samples in the middle and on
/// the lines through it: any numbers in place of a wire often end up there, because what they are all divided by is much larger, and what lies between the
/// samples is not counted. With 32 x 18, which has none there, such a wire filled up to 12 whole pictures a draw and counted as nothing (by our own calculation).
const SMALL: [u32; 2] = [63, 35];
/// How many samples of it a wire may cover, and all the wires of a picture together: half of the picture, and as many as it has. A cable of 3 cm half a
/// metre in front of the camera covers a tenth, front and back. But one draw may hold a bundle: 22 such cables 5 metres away cover up to 40 of 100, and so do
/// 8 of them at 2 metres, and what is left out in one picture and drawn in the next flickers. 500 wires of a pixel each across half the picture cover half
/// of it. With 9 draws a wire that leaves 75 million pixels at 4K and 19 million at 1080p. What falls between the samples comes on top: for corners anywhere
/// in the box around a real wire that is 1.6 million at 4K for each wire on average, and 0.4 million at 1080p (all by our own calculation).
const COVERS: [u32; 2] = [SMALL[0] * SMALL[1] / 2, SMALL[0] * SMALL[1]];

/// `WINMAC_WIRE_GUARD`: whether each wire is counted first, and whether what it reads is noted and looked at again.
fn guard_of(v: Option<&OsStr>) -> (bool, bool) {
    let counts = v.is_none_or(|v| v != "0");
    (counts, counts && v.is_none_or(|v| v != "count"))
}

/// Whether each wire is counted first (`WINMAC_WIRE_GUARD`).
pub(crate) fn guards() -> bool {
    config().guard
}

/// Whether what a wire reads is noted, and looked at again ahead of its second draw (`WINMAC_WIRE_GUARD`, not with `count`).
pub(crate) fn notes() -> bool {
    config().notes
}

/// Whether `WINMAC_WIRE_OVERLAY` is on for this run.
pub(crate) fn on() -> bool {
    config().on
}

/// A wire draw kept from a recorded segment.
pub(crate) struct Capture {
    pub(crate) pipeline: &'static MetalPipeline,
    pub(crate) viewports: Vec<[f32; 6]>,
    /// The title's non-fragment arguments.
    pub(crate) args: Stream,
    pub(crate) draw: Stream,
    /// The twin of the title's view heap, and the entries of it that the programs of `args` read.
    pub(crate) heap: Handle,
    pub(crate) slots: Vec<u32>,
}

/// A wire that waits for the upscale, and which notes are its (the first, how many).
pub(crate) struct Kept {
    wire: Arc<Capture>,
    looks: (u32, u32),
}

/// Entries of a heap that are noted one after the other, from note `first` on ([`Stream::wire_look`]).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Looks {
    heap: Handle,
    first: u32,
    slots: Vec<u32>,
}

/// What waits for the upscale, in submission order.
#[derive(Default)]
struct Pending {
    wires: Vec<Kept>,
    looks: Vec<Looks>,
    /// The first wire that is not noted yet.
    fresh: usize,
    /// The next free note. They go round: the GPU is done with the notes of an earlier picture by the time that they come round again, because
    /// one picture has a quarter of them at most.
    next: u32,
}

impl Pending {
    /// Keeps `wire`; how many had to go for it.
    fn keep(&mut self, wire: &Arc<Capture>) -> usize {
        let mut gone = 0;
        if self.wires.len() >= MOST {
            gone = self.wires.len() / 2;
            self.wires.drain(..gone);
            self.fresh = self.fresh.saturating_sub(gone);
        }
        self.wires.push(Kept { wire: wire.clone(), looks: (0, 0) });
        gone
    }

    /// Gives the wires that have none their notes: from which of `looks` on they are new. A wire has none if there would be too many.
    fn note(&mut self) -> usize {
        let new = self.looks.len();
        let mut used: usize = self.looks.iter().map(|l| l.slots.len()).sum();
        for i in self.fresh..self.wires.len() {
            let wire = self.wires[i].wire.clone();
            let Capture { heap, slots, .. } = &*wire;
            let n = slots.len() as u32;
            if *heap == 0 || n == 0 || used + slots.len() > WIRE_LOOKS as usize / 4 {
                continue;
            }
            // Wires with the same tables come one behind the other.
            if i > self.fresh && self.wires[i - 1].looks.1 == n && self.wires[i - 1].wire.heap == *heap && self.wires[i - 1].wire.slots == *slots {
                self.wires[i].looks = self.wires[i - 1].looks;
                continue;
            }
            if self.next + n > WIRE_LOOKS {
                self.next = 0;
            }
            let first = self.next;
            match self.looks[new..].last_mut() {
                Some(l) if l.heap == *heap && l.first + l.slots.len() as u32 == first => l.slots.extend_from_slice(slots),
                _ => self.looks.push(Looks { heap: *heap, first, slots: slots.clone() }),
            }
            self.wires[i].looks = (first, n);
            self.next += n;
            used += slots.len();
        }
        self.fresh = self.wires.len();
        new
    }

    /// All that waits, and nothing does any more.
    fn take(&mut self) -> (Vec<Kept>, Vec<Looks>) {
        self.fresh = 0;
        (std::mem::take(&mut self.wires), std::mem::take(&mut self.looks))
    }
}

/// The most draws kept between two upscales or presents.
const MOST: usize = 8192;

/// Whether captures wait (so a present need not take the lock).
static HAS_PENDING: AtomicBool = AtomicBool::new(false);
/// Whether some of them are not noted yet.
static HAS_FRESH: AtomicBool = AtomicBool::new(false);
static PENDING: Mutex<Pending> = Mutex::new(Pending { wires: Vec::new(), looks: Vec::new(), fresh: 0, next: 0 });

/// Draws kept, upscales that replayed, draws replayed, draws dropped (too many, or no overlay pipeline),
/// draws discarded at a present with no upscale.
static KEPT: AtomicU64 = AtomicU64::new(0);
static REPLAYS: AtomicU64 = AtomicU64::new(0);
static REPLAYED: AtomicU64 = AtomicU64::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static DISCARDED: AtomicU64 = AtomicU64::new(0);
/// Of the draws replayed, those that the guard cannot leave out: the GPU alone knows how much they draw.
static UNCOUNTED: AtomicU64 = AtomicU64::new(0);

fn pending() -> std::sync::MutexGuard<'static, Pending> {
    PENDING.lock().unwrap_or_else(|e| e.into_inner())
}

/// A segment's captures, as it goes to the GPU in submission order.
pub(crate) fn submitted(captures: &[Arc<Capture>]) {
    if captures.is_empty() {
        return;
    }
    KEPT.fetch_add(captures.len() as u64, Ordering::Relaxed);
    let mut p = pending();
    for c in captures {
        DROPPED.fetch_add(p.keep(c) as u64, Ordering::Relaxed);
    }
    HAS_FRESH.store(true, Ordering::Release);
    HAS_PENDING.store(true, Ordering::Release);
}

/// Notes what the wires read that were [`submitted`] since the last call. The stream belongs behind their draws, in the same submission: the
/// title is told of that one when the GPU is done with all of it. `None`: nothing to note.
pub(crate) fn note() -> Option<Stream> {
    if !HAS_FRESH.swap(false, Ordering::AcqRel) || !notes() {
        return None;
    }
    let mut p = pending();
    let new = p.note();
    let mut s = Stream::default();
    for l in &p.looks[new..] {
        s.wire_look(l.heap, l.first, &l.slots, false);
    }
    if s.is_empty() {
        return None;
    }
    // What comes next may be other work of the title's, which may write there.
    s.barrier_own();
    Some(s)
}

/// Everything kept up to the upscale that runs now.
pub(crate) fn take() -> (Vec<Kept>, Vec<Looks>) {
    HAS_PENDING.store(false, Ordering::Release);
    pending().take()
}

/// At a present: what no upscale replayed this frame goes, so it is not drawn over the next frame.
pub(crate) fn presented() {
    if !HAS_PENDING.swap(false, Ordering::AcqRel) {
        return;
    }
    DISCARDED.fetch_add(pending().take().0.len() as u64, Ordering::Relaxed);
}

/// What the overlay draws over: the upscaler's output and the scene depth.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Target {
    pub(crate) dst: Handle,
    pub(crate) depth_resource_id: u64,
    pub(crate) input: [u32; 2],
    pub(crate) output: [u32; 2],
    /// The upscaler's jitter (input pixels).
    pub(crate) jitter: [f32; 2],
    pub(crate) reversed: bool,
    pub(crate) near: f32,
}

/// The target the samples are counted in. Nothing is kept of it.
fn small(m: &Metal) -> Option<Object> {
    static TEX: Mutex<Option<Object>> = Mutex::new(None);
    let mut t = TEX.lock().unwrap_or_else(|e| e.into_inner());
    if t.is_none() {
        *t = m.texture(TextureArgs {
            kind: 2, // MTLTextureType2D
            format: super::format::mtl::R8_UNORM,
            width: SMALL[0].into(),
            height: SMALL[1].into(),
            depth: 1,
            layers: 1,
            levels: 1,
            samples: 1,
            usage: 4,   // render target
            storage: 2, // private
            ..Default::default()
        });
    }
    *t
}

/// The coverage target for an output size.
fn coverage(m: &Metal, w: u32, h: u32) -> Option<Object> {
    static TEX: Mutex<Option<(u32, u32, Object)>> = Mutex::new(None);
    let mut t = TEX.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((tw, th, o)) = *t
        && (tw, th) == (w, h)
    {
        return Some(o);
    }
    let made = m.texture(TextureArgs {
        kind: 2, // MTLTextureType2D
        format: format(),
        width: u64::from(w),
        height: u64::from(h),
        depth: 1,
        layers: 1,
        levels: 1,
        samples: 1,
        usage: 1 | 4, // shader read, render target
        storage: 2,   // private
        ..Default::default()
    })?;
    // An older one may still be in use by a command buffer in flight: it stays (sizes rarely change).
    *t = Some((w, h, made));
    Some(made)
}

/// The flags of `struct WireArgs` (tools/metal/bridge/wire-overlay.h).
fn flags(reversed: bool, parts: bool, whole: bool) -> u32 {
    u32::from(reversed) | u32::from(!parts) << 1 | u32::from(whole) << 2
}

/// The picture of `n` samples a pixel that the wires are drawn into for an output size. It is in tile memory only, so it takes no other.
fn tile(m: &Metal, n: u32, w: u32, h: u32) -> Option<Handle> {
    static TEX: Mutex<Option<([u32; 3], Option<Handle>)>> = Mutex::new(None);
    let mut t = TEX.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((of, made)) = *t
        && of == [n, w, h]
    {
        return made;
    }
    let made = m.texture(TextureArgs {
        kind: 4, // MTLTextureType2DMultisample
        format: format(),
        width: u64::from(w),
        height: u64::from(h),
        depth: 1,
        layers: 1,
        levels: 1,
        samples: u64::from(n),
        usage: 4,   // render target
        storage: 3, // memoryless
        ..Default::default()
    });
    if made.is_none() {
        tracing::warn!(samples = n, w, h, "WINMAC_WIRE_AA: no picture in tile memory, wires are drawn as without it");
    }
    // The answer stays for this size, also a no.
    let made = made.map(|o| o.handle);
    *t = Some(([n, w, h], made));
    made
}

fn put_f32(b: &mut [u8], at: usize, v: f32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// A stream that draws `caps` over `t`, right after its upscale, if what they read is still what `looks` have noted; `None` when nothing is
/// drawn.
pub(crate) fn replay((caps, looks): &(Vec<Kept>, Vec<Looks>), t: &Target) -> Option<Stream> {
    if caps.is_empty() {
        return None;
    }
    let m = super::metal()?;
    let items: Vec<Item> = caps
        .iter()
        .filter_map(|k| {
            let c = &*k.wire;
            let [pipeline, counts, several] = c.pipeline.wire_overlay()?;
            Some(Item { pipeline, counts, several, raster: c.pipeline.raster, viewports: &c.viewports, args: &c.args, draw: &c.draw, looks: k.looks })
        })
        .collect();
    DROPPED.fetch_add((caps.len() - items.len()) as u64, Ordering::Relaxed);
    let mut s = Stream::default();
    let draws = record(&mut s, m, t, &items, looks)?;
    let n = REPLAYS.fetch_add(1, Ordering::Relaxed) + 1;
    let replayed = REPLAYED.fetch_add(items.len() as u64, Ordering::Relaxed) + items.len() as u64;
    if n == 1 || n.is_multiple_of(600) {
        tracing::info!(
            upscales = n,
            wires = items.len() as u64,
            draws,
            kept = KEPT.load(Ordering::Relaxed),
            replayed,
            dropped = DROPPED.load(Ordering::Relaxed),
            uncounted = UNCOUNTED.load(Ordering::Relaxed),
            discarded = DISCARDED.load(Ordering::Relaxed),
            "WINMAC_WIRE_OVERLAY: wires drawn again"
        );
    }
    Some(s)
}

/// One wire draw to replay: its overlay pipeline, the one that is counted with (0: none), the one with several samples a pixel (0: none), raster state, the title's viewports (render
/// size), its arguments and its draw.
pub(crate) struct Item<'a> {
    pub(crate) pipeline: Handle,
    pub(crate) counts: Handle,
    pub(crate) several: Handle,
    pub(crate) raster: Raster,
    pub(crate) viewports: &'a [[f32; 6]],
    pub(crate) args: &'a Stream,
    pub(crate) draw: &'a Stream,
    pub(crate) looks: (u32, u32),
}

impl Item<'_> {
    /// Its viewports, scaled and moved; the whole render picture if the title set none.
    fn viewports(&self, input: [u32; 2], scale: [f32; 2], by: [f32; 2], out: &mut Vec<[f32; 6]>) {
        let whole = [[0.0, 0.0, input[0] as f32, input[1] as f32, 0.0, 1.0]];
        let src = if self.viewports.is_empty() { &whole[..] } else { self.viewports };
        out.clear();
        out.extend(src.iter().map(|v| [v[0] * scale[0] + by[0], v[1] * scale[1] + by[1], v[2] * scale[0], v[3] * scale[1], v[4], v[5]]));
    }
}

/// Records how `items` are counted into `to` ([`SMALL`]), the second of the two `looks` at what they read, and what follows from both for each:
/// beside each item its number for [`Stream::wire_draw`], `None` for one that cannot be left out.
fn guard(s: &mut Stream, to: Handle, input: [u32; 2], items: &[Item], looks: &[Looks]) -> Vec<Option<usize>> {
    let mut ones: Vec<WireOne> = Vec::with_capacity(items.len());
    let numbers: Vec<Option<usize>> = items
        .iter()
        .map(|it| {
            let asked = it.draw.one_draw().filter(|_| it.counts != 0 && ones.len() < WIRES_MOST)?;
            ones.push(WireOne { asked, looks: it.looks });
            Some(ones.len() - 1)
        })
        .collect();
    if ones.is_empty() {
        return numbers;
    }
    let scale = [SMALL[0] as f32 / input[0] as f32, SMALL[1] as f32 / input[1] as f32];
    // MTLLoadActionDontCare, MTLStoreActionDontCare: only the count matters.
    let pass = s.pass(&[(Attachment { texture: to, level: 0, slice: 0, load: 2, store: 1 }, [0.0; 4])], None, None, (SMALL[0], SMALL[1]), 1, 1);
    s.pass_sees(pass);
    let mut current = None;
    let mut vps = Vec::new();
    for (it, &number) in items.iter().zip(&numbers) {
        let Some(number) = number else { continue };
        if current != Some(it.counts) {
            s.render_pipeline(it.counts, 0);
            s.scissors(&[[0, 0, SMALL[0], SMALL[1]]]);
            current = Some(it.counts);
        }
        let r = it.raster;
        s.raster(r.cull, r.winding, r.fill, [0.0; 3], r.clip);
        it.viewports(input, scale, [0.0; 2], &mut vps);
        s.viewports(&vps);
        s.append(it.args);
        s.wire_count(number);
        s.append(it.draw);
    }
    s.end_pass();
    s.barrier_own();
    for l in looks {
        s.wire_look(l.heap, l.first, &l.slots, true);
    }
    s.wire_decide(&ones, COVERS, SMALL[0] * SMALL[1]);
    s.barrier_own();
    numbers
}

/// Records the coverage pass of `items` and the resolve into the target: the draws recorded, `None` when
/// there is nothing to draw or no target.
fn record(s: &mut Stream, m: &Metal, t: &Target, items: &[Item], looks: &[Looks]) -> Option<u64> {
    if items.is_empty() || t.input.contains(&0) || t.output.contains(&0) || t.depth_resource_id == 0 || t.dst == 0 {
        return None;
    }
    let cfg = config();
    let (ow, oh) = (t.output[0], t.output[1]);
    let cov = coverage(m, ow, oh)?;
    let small = if cfg.guard { Some(small(m)?.handle) } else { None };
    let numbers = small.map(|to| guard(s, to, t.input, items, looks));
    UNCOUNTED.fetch_add(numbers.iter().flatten().filter(|n| n.is_none()).count() as u64, Ordering::Relaxed);
    let sx = ow as f32 / t.input[0] as f32;
    let sy = oh as f32 / t.input[1] as f32;
    // The upscaler's output has no jitter.
    let shift = [-cfg.jitter * t.jitter[0] * sx, -cfg.jitter * t.jitter[1] * sy];
    let (places, tile) = drawn_with(&cfg.samples, cfg.aa.as_ref(), keeps_depth(), items.iter().all(|it| it.several != 0), |n| tile(m, n, ow, oh));
    let weight = 1.0 / places.len() as f32;
    // struct WireArgs (wire-overlay.h): depth, scale, offset, k, near, fade, weight, flags.
    let mut frag = [0u8; 48];
    frag[..8].copy_from_slice(&t.depth_resource_id.to_le_bytes());
    put_f32(&mut frag, 8, 1.0 / sx);
    put_f32(&mut frag, 12, 1.0 / sy);
    put_f32(&mut frag, 16, shift[0]);
    put_f32(&mut frag, 20, shift[1]);
    put_f32(&mut frag, 24, if t.reversed { 1.0 + cfg.bias } else { cfg.bias * 0.02 });
    put_f32(&mut frag, 28, t.near);
    put_f32(&mut frag, 32, if t.reversed && t.near > 0.0 { cfg.fade } else { 0.0 });
    put_f32(&mut frag, 36, weight);
    frag[40..44].copy_from_slice(&flags(t.reversed, cfg.parts, keeps_depth()).to_le_bytes());
    let clear = Attachment { texture: cov.handle, level: 0, slice: 0, load: 1, store: 0 };
    let pass = s.pass(&[(clear, [0.0; 4])], None, None, (ow, oh), tile.map_or(1, |t| t.0), 1);
    if let Some((_, tile)) = tile {
        s.pass_draws_into(pass, tile);
    }
    let mut current = None;
    let mut draws = 0u64;
    let mut vps: Vec<[f32; 6]> = Vec::new();
    for (i, it) in items.iter().enumerate() {
        let pipeline = if tile.is_some() { it.several } else { it.pipeline };
        if current != Some(pipeline) {
            s.render_pipeline(pipeline, 0);
            s.args(RenderStage::Fragment, (0, 0), &frag);
            s.scissors(&[[0, 0, ow, oh]]);
            current = Some(pipeline);
        }
        let r = it.raster;
        s.raster(r.cull, r.winding, r.fill, [0.0; 3], r.clip);
        s.append(it.args);
        let told = numbers.as_ref().and_then(|n| n[i]);
        for &(ox, oy) in places {
            it.viewports(t.input, [sx, sy], [shift[0] + ox, shift[1] + oy], &mut vps);
            s.viewports(&vps);
            match told {
                Some(number) => s.wire_draw(number, it.draw),
                None => s.append(it.draw),
            }
            draws += 1;
        }
    }
    s.end_pass();
    s.barrier_own();
    s.wire_resolve(cov.handle, t.dst, [ow, oh], cfg.gain, cfg.color);
    s.barrier_own();
    Some(draws)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_is_kept_only_where_redstone_makes_pictures_with_our_last_step() {
        let keeps = |root: &str, output: Option<&str>, motion: Option<&str>| {
            super::keeps(Some("1".as_ref()), Some(root.as_ref()), output.map(str::as_ref), motion.map(str::as_ref))
        };
        assert!(keeps("/a", None, None) && keeps("/a", Some("1920x1080"), Some("1")));
        assert!(!keeps("/a", Some("2560x1440"), None) && !keeps("/a", Some("3840x2160"), None) && !keeps("/a", None, Some("0")));
        assert!(!keeps("", None, None) && !super::keeps(Some("1".as_ref()), None, None, None));
        // AMD's own last step, as it is without a word: no depth is kept for it
        assert!(!super::keeps(None, Some("/a".as_ref()), None, None) && !super::keeps(Some("0".as_ref()), Some("/a".as_ref()), None, None));
    }

    /// The commands of a stream: their kinds, and what each holds.
    fn commands(s: &Stream) -> Vec<(u64, Vec<u64>)> {
        let (w, mut at, mut out) = (s.words(), 0, Vec::new());
        while at < w.len() {
            let len = (w[at] >> 16 & 0xffff) as usize;
            out.push((w[at] & 0xffff, w[at + 1..at + len].to_vec()));
            at += len;
        }
        out
    }

    #[test]
    fn each_wire_is_counted_once_in_a_small_picture_before_it_is_drawn() {
        let (mut args, mut mesh, mut indirect) = <(Stream, Stream, Stream)>::default();
        args.args(RenderStage::Mesh, (3, 4), &[0x11; 64]);
        mesh.draw_mesh([5, 1, 1], [128, 1, 1]);
        indirect.indirect(super::super::stream::Indirect::Mesh { threads: [1; 3] }, (7, 0x40), 12, 1, None, 1);
        let view = [[0.0, 0.0, 1280.0, 720.0, 0.0, 1.0]];
        let item = |draw| Item { pipeline: 21, counts: 22, several: 0, raster: Raster { cull: 2, ..Default::default() }, viewports: &view, args: &args, draw, looks: (40, 3) };
        let items = [item(&mesh), item(&indirect), item(&mesh)];
        let looks = [Looks { heap: 77, first: 40, slots: vec![8, 6, 7] }];
        let mut s = Stream::default();
        // The GPU alone knows what an indirect draw will be: it has no number, and is drawn as it was.
        assert_eq!(guard(&mut s, 99, [1280, 720], &items, &looks), [Some(0), None, Some(1)]);
        let c = commands(&s);
        let kinds: Vec<u64> = c.iter().map(|c| c.0).collect();
        let wire = [8, 9, 13, 48, 16]; // raster, viewports, arguments, which, mesh groups
        assert_eq!(kinds, [&[5, 7, 10][..], &wire, &wire, &[6, 2, 48, 48, 2]].concat());
        assert_eq!((c[0].1[0], c[0].1[2] >> 62, &c[0].1[48..50]), (99, 1, &[63, 35][..]));
        assert_eq!(c[1].1, [22, 0]);
        let size = |v: &[u64]| [f32::from_bits(v[2] as u32), f32::from_bits((v[2] >> 32) as u32)];
        assert_eq!(size(&c[4].1), [63.0, 35.0]);
        assert_eq!([&c[6].1[..], &c[11].1], [[0, 0], [0, 1]]);
        // A wire is left out above half of the picture, and what does not fit in one picture with those ahead of it.
        assert_eq!(c[15].1, [3, 1, 77, 40 | 3 << 32, 8 | 6 << 32, 7]);
        assert_eq!(c[16].1, [1, 2 | 1102 << 32, 2205 | 2205 << 32, 5 | 1 << 32, 1, 40 << 32, 3, 5 | 1 << 32, 1, 40 << 32, 3]);

        // Nothing to count: no pass, and no wait for one.
        let mut none = Stream::default();
        assert_eq!(guard(&mut none, 99, [1280, 720], &[item(&indirect)], &looks), [None]);
        assert!(none.is_empty());
    }

    #[test]
    fn what_wires_read_gets_its_notes_once_and_in_order() {
        let pipeline: &'static MetalPipeline = Box::leak(Box::new(MetalPipeline::for_test(false, Vec::new(), Vec::new())));
        let wire = |heap, slots: &[u32]| {
            Arc::new(Capture { pipeline, viewports: Vec::new(), args: Stream::default(), draw: Stream::default(), heap, slots: slots.to_vec() })
        };
        let of = |p: &Pending| p.wires.iter().map(|k| k.looks).collect::<Vec<_>>();
        let mut p = Pending::default();
        for w in [wire(7, &[1, 2]), wire(7, &[1, 2]), wire(7, &[3]), wire(0, &[]), wire(8, &[1, 2])] {
            assert_eq!(p.keep(&w), 0);
        }
        // Two wires with the same tables have the same notes. One without a heap has none, and is drawn whatever happens.
        assert_eq!(p.note(), 0);
        assert_eq!(of(&p), [(0, 2), (0, 2), (2, 1), (0, 0), (3, 2)]);
        assert_eq!(p.looks, [Looks { heap: 7, first: 0, slots: vec![1, 2, 3] }, Looks { heap: 8, first: 3, slots: vec![1, 2] }]);
        // Those of the next submission come behind them, and those before are not noted again: the title may have been told of them.
        p.keep(&wire(8, &[1, 2]));
        assert_eq!(p.note(), 2);
        assert_eq!((of(&p)[4], of(&p)[5], p.looks.len(), p.looks[2].first), ((3, 2), (5, 2), 3, 5));
        assert_eq!(p.note(), 3);
        let (wires, looks) = p.take();
        assert_eq!((wires.len(), looks.len(), p.note()), (6, 3, 0));
        // They go round, never over the end, and never more than a quarter of all in a picture.
        let many: Vec<u32> = (0..100).collect();
        for picture in 0..20 {
            for i in 0..100 {
                p.keep(&wire(7 + i % 2, &many));
            }
            p.note();
            let (wires, looks) = p.take();
            assert_eq!(wires.iter().filter(|k| k.looks.1 == 100).count(), 81, "{picture}");
            assert!(looks.iter().all(|l| l.first + l.slots.len() as u32 <= WIRE_LOOKS));
            let mut all: Vec<_> = wires.iter().filter(|k| k.looks.1 != 0).map(|k| k.looks.0).collect();
            all.sort();
            assert!(all.windows(2).all(|w| w[1] >= w[0] + 100), "{picture}: two wires have the same note");
        }
        // Too many wires: the older half goes, and what is left is noted all the same.
        for _ in 0..MOST {
            assert_eq!(p.keep(&wire(7, &[1])), 0);
        }
        p.note();
        assert_eq!(p.keep(&wire(7, &[2])), MOST / 2);
        p.note();
        assert_eq!((p.wires.len(), p.fresh, p.wires[MOST / 2].looks.1), (MOST / 2 + 1, MOST / 2 + 1, 1));
    }

    #[test]
    fn patterns_lie_around_the_middle_and_fall_back_to_the_grid() {
        for (name, draws, samples) in [("9x1", 9, 1), ("5x4", 5, 4), ("3x8", 3, 8), ("5x8", 5, 8)] {
            let p = pattern(name).unwrap();
            assert_eq!((p.draws.len(), p.samples), (draws, samples), "{name}");
            let sum = p.draws.iter().fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
            assert!(sum.0.abs() < 1e-6 && sum.1.abs() < 1e-6, "{name}: {sum:?}");
            // No draw goes to where the neighbour's middle is nearer, and no two are the same.
            assert!(p.draws.iter().all(|d| d.0.abs() < 0.5 && d.1.abs() < 0.5), "{name}");
            assert!((0..draws).all(|i| (0..i).all(|k| p.draws[i] != p.draws[k])), "{name}");
        }
        let rows = |p: &[(f32, f32)]| p.iter().map(|d| d.1.to_bits()).collect::<std::collections::HashSet<_>>().len();
        assert_eq!((rows(&sample_offsets(9)), rows(&pattern("9x1").unwrap().draws)), (3, 9));
        assert!(["", "0", "9", "8x8", "5X8", "24x1", "9x4", "9x8"].iter().all(|n| pattern(n).is_none()));

        let grid = sample_offsets(9);
        let (one, many) = (pattern("9x1").unwrap(), pattern("5x8").unwrap());
        let never = |_: u32| -> Option<Handle> { panic!("no tile picture is wanted") };
        assert_eq!(drawn_with(&grid, None, false, true, never), (&grid[..], None));
        // One sample a pixel needs nothing, and nothing is averaged: it also goes with the depth.
        assert_eq!(drawn_with(&grid, Some(&one), true, false, never), (&one.draws[..], None));
        // Several are for no picture that keeps the depth, and for none with a wire that cannot do it.
        assert_eq!(drawn_with(&grid, Some(&many), true, true, never), (&grid[..], None));
        assert_eq!(drawn_with(&grid, Some(&many), false, false, never), (&grid[..], None));
        assert_eq!(drawn_with(&grid, Some(&many), false, true, |_| None), (&grid[..], None));
        assert_eq!(drawn_with(&grid, Some(&many), false, true, |n| Some(u64::from(n) + 90)), (&many.draws[..], Some((8, 98))));

        let mut s = Stream::default();
        let pass = s.pass(&[(Attachment { texture: 7, level: 0, slice: 0, load: 1, store: 0 }, [0.0; 4])], None, None, (64, 32), 8, 1);
        s.pass_draws_into(pass, 98);
        let c = commands(&s);
        assert_eq!((c[0].0, &c[0].1[..7], c[0].1[50]), (5, &[7, 0, 1 | 1 << 63, 0, 0, 0, 98][..], 8));
    }

    /// In how many of the pixels along a wire of width `w` (output pixels) no sample of `p` meets it, over directions of up to `upto` degrees beside
    /// level and upright.
    fn missed(p: &Pattern, w: f32, upto: f32) -> f32 {
        // Where Metal has the samples of a pixel if nobody says anything else, in sixteenths of it.
        let own: &[(f32, f32)] = match p.samples {
            4 => &[(6.0, 2.0), (14.0, 6.0), (2.0, 10.0), (10.0, 14.0)],
            8 => &[(9.0, 5.0), (7.0, 11.0), (13.0, 9.0), (5.0, 3.0), (3.0, 13.0), (1.0, 7.0), (11.0, 15.0), (15.0, 1.0)],
            _ => &[(8.0, 8.0)],
        };
        let at: Vec<(f32, f32)> = p.draws.iter().flat_map(|d| own.iter().map(|o| (o.0 / 16.0 - 0.5 - d.0, o.1 / 16.0 - 0.5 - d.1))).collect();
        let (mut none, mut all) = (0, 0);
        for a in 0..160 {
            let slope = ((a / 4) as f32 / 40.0 * upto).to_radians().tan() * if a & 1 == 0 { 1.0 } else { -1.0 };
            let half = w / 2.0 * (1.0 + slope * slope).sqrt();
            for place in 0..64 {
                for column in 0..8 {
                    // Some row has the sample within the wire if its middle, seen from there, is no further than that from a whole number.
                    let meets = |&(x, y): &(f32, f32)| {
                        let (x, y) = if a & 2 == 0 { (x, y) } else { (y, x) };
                        let d = slope * (column as f32 + x) + (place as f32 + 0.3) / 64.0 - y;
                        (d - d.round()).abs() < half
                    };
                    none += usize::from(!at.iter().any(meets));
                    all += 1;
                }
            }
        }
        none as f32 / all as f32
    }

    #[test]
    fn a_thin_wire_is_missed_less_often_than_with_the_grid() {
        let grid = Pattern { draws: sample_offsets(9), samples: 1 };
        let of = |p: &Pattern| [45.0, 7.0].map(|upto| missed(p, 0.1, upto));
        let [all, level] = of(&grid);
        assert!(all > 0.24 && level > 0.5, "the grid: {all} {level}");
        let [all, level] = of(&pattern("9x1").unwrap());
        assert!(all < 0.3 && level < 0.25, "9x1: {all} {level}");
        for (name, most) in [("5x4", [0.07, 0.02]), ("3x8", [0.04, 0.01]), ("5x8", [0.01, 0.01])] {
            let [all, level] = of(&pattern(name).unwrap());
            assert!(all < most[0] && level < most[1], "{name}: {all} {level}");
        }
    }

    #[test]
    fn the_guard_can_count_without_notes_but_not_note_without_counting() {
        let of = |v: Option<&str>| guard_of(v.map(OsStr::new));
        assert_eq!([of(None), of(Some("1")), of(Some("")), of(Some("count")), of(Some("0"))], [(true, true), (true, true), (true, true), (true, false), (false, false)]);
    }

    #[test]
    fn what_hides_a_wire_goes_to_the_bridge() {
        assert_eq!([flags(true, true, false), flags(false, true, false), flags(true, false, false), flags(true, true, true)], [1, 0, 3, 5]);
    }

    #[test]
    fn sample_grids_are_centred_in_the_pixel() {
        assert_eq!(sample_offsets(1), vec![(0.0, 0.0)]);
        assert_eq!(sample_offsets(4), vec![(-0.25, -0.25), (0.25, -0.25), (-0.25, 0.25), (0.25, 0.25)]);
        let nine = sample_offsets(9);
        assert_eq!(nine.len(), 9);
        assert!(nine.iter().all(|&(x, y)| x.abs() < 0.5 && y.abs() < 0.5));
        assert!((nine.iter().map(|p| p.0).sum::<f32>()).abs() < 1e-5);
    }
}
