//! mac (`WINMAC_METAL_ATOMIC_ROOM=1|2`, off unless set): the Metal side of
//! `crate::atomic_room`, which says why, how much and behind which textures.
//!
//! In the alias pool's heap the room is part of what a target takes: the
//! packing keeps it clear of every target that shares no page with this one,
//! and the heap holds it at its end too (`super::poolheap`, which asks
//! [`behind`]). A target that does share a page may lie over the room as it may
//! over the texture itself: the title does not use the two at one time.
//!
//! Outside the pool such a texture is the only thing in a placement heap of its
//! own ([`Apart`]), at its start, with the room as the rest of the heap. The
//! bridge needs nothing new for it (its entry 21); the heaps count among its
//! "alias pool heaps".

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::format::mtl;
use super::{Handle, Metal, Object, TextureArgs};
use crate::atomic_room;

/// `MTLTextureUsageShaderWrite`.
const SHADER_WRITE: u64 = 2;

fn level() -> u8 {
    static LEVEL: OnceLock<u8> = OnceLock::new();
    *LEVEL.get_or_init(|| {
        let level = atomic_room::level(std::env::var("WINMAC_METAL_ATOMIC_ROOM").ok().as_deref());
        if level != 0 {
            tracing::info!(
                level,
                "WINMAC_METAL_ATOMIC_ROOM: textures of 8 and 16 bits a texel that shaders write get memory of nobody's behind \
                 them, as much as they would take with 32 bits a texel or more"
            );
        }
        level
    })
}

/// Whether textures get room at all.
pub(super) fn on() -> bool {
    level() != 0
}

/// The bytes to keep free behind a texture of `args` that takes `own` bytes
/// in a heap; 0 for one that needs none.
pub(super) fn behind(m: &Metal, args: &TextureArgs, own: u64) -> u64 {
    if on() { behind_any(m, args, own) } else { 0 }
}

/// [`behind`] with the switch on.
pub(super) fn behind_any(m: &Metal, args: &TextureArgs, own: u64) -> u64 {
    let per_word = atomic_room::per_word(args.format);
    if per_word == 0 || args.usage & SHADER_WRITE == 0 {
        return 0;
    }
    let wide = m.heap_texture_size(&TextureArgs { format: mtl::R32_UINT, ..*args }).map_or(0, |(size, _)| size);
    atomic_room::room(own, wide, per_word)
}

/// The placement heap one texture lies in alone, with its room. Dropped after
/// the texture's handle was buried, so that it leaves the residency set after it.
pub(crate) struct Apart {
    heap: Handle,
    room: u64,
}

impl Apart {
    pub(super) fn room(&self) -> u64 {
        self.room
    }
}

impl Drop for Apart {
    fn drop(&mut self) {
        APART[ALIVE].fetch_sub(1, Relaxed);
        APART[ROOM].fetch_sub(self.room, Relaxed);
        super::memory::bury(self.heap);
    }
}

// Textures in heaps of their own: alive now and their room, those of whole numbers or of no type made since the start,
// and those Metal gave no such heap (made without room).
const ALIVE: usize = 0;
const ROOM: usize = 1;
const WHOLE: usize = 2;
const REFUSED: usize = 3;
/// Writable planes of depth textures left without room (`=1`), and what it would take.
const PLANES: usize = 4;
const PLANES_ROOM: usize = 5;
static APART: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
/// Of the alias pool's last layout: targets with room, those of whole numbers or of no type among them, the room of all,
/// and the pool's bytes with it and without.
static POOL: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// A texture of `args`: alone in a heap with `room` bytes behind it.
pub(super) fn apart(m: &Metal, args: &TextureArgs) -> Option<(Object, Apart)> {
    let (own, _) = m.heap_texture_size(args)?;
    let room = behind_any(m, args, own);
    let (heap, _) = m.placement_heap(own.checked_add(room)?)?;
    let Some(made) = m.placed_texture(heap, 0, args) else {
        super::memory::bury(heap);
        return None;
    };
    APART[ALIVE].fetch_add(1, Relaxed);
    APART[ROOM].fetch_add(room, Relaxed);
    Some((made, Apart { heap, room }))
}

/// A texture of `args` with room behind it if it needs any, else (or if Metal gives no such heap) as ever.
fn made(m: &Metal, args: &TextureArgs) -> Option<(Object, Option<Apart>)> {
    if atomic_room::per_word(args.format) != 0 && args.usage & SHADER_WRITE != 0 {
        if let Some((made, apart)) = apart(m, args) {
            return Some((made, Some(apart)));
        }
        let n = APART[REFUSED].fetch_add(1, Relaxed) + 1;
        if n.is_power_of_two() {
            tracing::warn!(
                n,
                format = args.format,
                width = args.width,
                height = args.height,
                "WINMAC_METAL_ATOMIC_ROOM: no heap for a texture and the room behind it: it is made without"
            );
        }
    }
    m.texture(*args).map(|made| (made, None))
}

/// `super::texture`'s making of a title texture of DXGI format `dxgi` outside the alias pool.
pub(super) fn texture(m: &Metal, args: &TextureArgs, dxgi: u32) -> Option<(Object, Option<Apart>)> {
    if !on() {
        return m.texture(*args).map(|made| (made, None));
    }
    let made = made(m, args)?;
    if made.1.is_some() && atomic_room::whole(dxgi) {
        APART[WHOLE].fetch_add(1, Relaxed);
    }
    Some(made)
}

pub(super) fn plane_needs_room(format: u64) -> bool {
    level() >= 2 && atomic_room::per_word(format) != 0
}

/// `super::texture`'s making of a writable plane of a depth texture.
pub(super) fn plane(m: &Metal, args: &TextureArgs) -> Option<(Object, Option<Apart>)> {
    if level() >= 2 {
        return made(m, args);
    }
    if on()
        && let Some((own, _)) = m.heap_texture_size(args)
    {
        let room = behind_any(m, args, own);
        APART[PLANES].fetch_add(u64::from(room != 0), Relaxed);
        APART[PLANES_ROOM].fetch_add(room, Relaxed);
    }
    m.texture(*args).map(|made| (made, None))
}

/// The alias pool was laid out: the room behind each target and its DXGI format, and the bytes the pool packs to with it
/// and without.
pub(super) fn laid_out(rooms: &[(u64, u32)], with: u64, without: u64) {
    let has = |r: &&(u64, u32)| r.0 != 0;
    POOL[0].store(rooms.iter().filter(has).count() as u64, Relaxed);
    POOL[1].store(rooms.iter().filter(has).filter(|r| atomic_room::whole(r.1)).count() as u64, Relaxed);
    POOL[2].store(rooms.iter().map(|r| r.0).sum(), Relaxed);
    POOL[3].store(with, Relaxed);
    POOL[4].store(without, Relaxed);
    line("the alias pool was laid out");
}

/// Once a pass of `super::texture::evict_unused`, every 300 frames: the line, if anything changed since the last.
pub(super) fn frame(frame: u64) {
    if on() && frame.is_multiple_of(300) {
        line("now");
    }
}

/// How many textures have room behind them and the memory it takes.
fn line(when: &str) {
    static SAID: std::sync::Mutex<[u64; 11]> = std::sync::Mutex::new([0; 11]);
    let a: [u64; 6] = std::array::from_fn(|i| APART[i].load(Relaxed));
    let p: [u64; 5] = std::array::from_fn(|i| POOL[i].load(Relaxed));
    let all: [u64; 11] = std::array::from_fn(|i| if i < 6 { a[i] } else { p[i - 6] });
    {
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if *said == all {
            return;
        }
        *said = all;
    }
    tracing::info!("{}", text(level(), when, &a, &p));
}

fn text(level: u8, when: &str, a: &[u64; 6], p: &[u64; 5]) -> String {
    let mib = |bytes: u64| bytes as f64 / f64::from(1u32 << 20);
    // Below 0 it can be too: the packing is no exact one.
    let pool = mib(p[3]) - mib(p[4]);
    format!(
        "metal atomic room (WINMAC_METAL_ATOMIC_ROOM={level}), {when}: {} textures of 8 or 16 bits a texel that shaders write have \
         room behind them, {:.1} MiB more in all: {} targets of the alias pool ({} of whole numbers or of no type), {:.1} MiB of \
         room, the pool {:.1} instead of {:.1} MiB; {} in heaps of their own ({} of whole numbers or of no type made so far), \
         {:.1} MiB of room; made without because Metal gave no heap: {}; writable planes of depth textures without room (=2 \
         gives them some too): {} made so far, {:.1} MiB",
        p[0] + a[ALIVE],
        pool + mib(a[ROOM]),
        p[0],
        p[1],
        mib(p[2]),
        mib(p[3]),
        mib(p[4]),
        a[ALIVE],
        a[WHOLE],
        mib(a[ROOM]),
        a[REFUSED],
        a[PLANES],
        mib(a[PLANES_ROOM]),
    )
}

/// The line as it would be said now.
#[cfg(test)]
pub(super) fn now() -> String {
    text(level(), "now", &std::array::from_fn(|i| APART[i].load(Relaxed)), &std::array::from_fn(|i| POOL[i].load(Relaxed)))
}
