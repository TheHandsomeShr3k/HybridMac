//! mac: the title's alias
//! pool on Metal: its render targets share GPU memory where the title has
//! them share physical pages.
//!
//! The title's render targets, the other textures its passes write and its
//! pass-lifetime buffers lie in one reservation, the alias pool, whose
//! address pages show few physical pages: resources whose passes do not
//! overlap are given the same pages. This backend makes one Metal texture
//! for each texture memory (`super::texture`), so the targets hold what
//! their addresses come to, not what the pages do.
//!
//! **The design:** which reservation is the pool ([`reservation`]: the three
//! arguments only the pool's reservation has), the members ([`member`],
//! [`gone`]: the title's objects at addresses in it), the physical pages
//! under each from `winmac_hle` ([`mapped_pages_from`]), and the packing
//! ([`pack`]): largest first, each at the lowest offset where everything it
//! would overlap shares a page with it. Two members the title does not have
//! share a page never overlap, however far apart their passes are, so the
//! title's own rule is enough: it takes a resource into use with a discard
//! or a clear, and what a resource holds is undefined once another on its
//! pages was written.
//!
//! **On Metal:** the heap is not a D3D12 heap holding D3D12 resources but a
//! Metal placement heap and a member a texture made at an offset in it
//! (`Metal::placement_heap`, `Metal::placed_texture`, the bridge's entry
//! 21); Metal has two textures whose ranges meet share that memory. Sizes
//! and alignments are the device's (`heapTextureSizeAndAlignWithDescriptor`).
//! Buffers are not placed: on this backend a buffer of the pool is the
//! title's own pages wrapped, with no memory of its own.
//!
//! **`WINMAC_METAL_ALIAS_SHARE=1`** (off unless set): the layout of a
//! placement of the pool is made at the first target asked for in it
//! ([`place`], from `super::texture`'s making of a texture): every target
//! The title has made at an address of the pool since it reserved it, its
//! size and alignment from the device, the physical pages under it, the
//! packing, and one placement heap of what that comes to. A target made
//! after the layout, or one that takes more than was laid out for its
//! address, gets memory of its own as before (counted), and so does every
//! kind that is no target. A placed texture holds its heap
//! ([`PoolHeap`]); the heap goes back to the system with the last texture
//! in it.
//!
//! **A frame reset** (a change in the settings menu that "resets"): the
//! title gives the pool back and reserves it again, with other pages under
//! its addresses. A texture placed for an earlier placement must not be
//! found for a resource of the new one, since what it overlaps is no longer
//! what shares its pages: `super::texture` makes such a texture again, at
//! its place in the new layout, when it is asked for, and lets the old ones
//! go once nothing holds them ([`stale`], `super::texture::evict_unused`).
//!
//! The new layout is made in the heap there is, if it fits: a heap of its
//! own for each placement stood beside the old one for good (one session:
//! four old depth targets, held by heap slots the title never wrote again,
//! kept the old heap's 453 MiB alive). So a reset takes no memory for the
//! pool's targets, and an old texture that something still holds lies over
//! new ones: its resource is released, so nothing of the title's reads or
//! writes it, and the frame that used it last has run before the first
//! that uses the new ones (one queue, in order). A layout that does not
//! fit (a larger render size chosen) gets a new heap of its size, and the
//! old one goes with the last texture in it.
//!
//! **`WINMAC_METAL_ALIAS_LAZY=1`** (off unless set): the pool's physical
//! pages are not wired where nothing uses them. With the pool's targets on
//! the card only, the pool's section could be reserved with its views left
//! uncommitted. Here, though, a physical
//! section is a Metal buffer the title's views are mapped onto, kept
//! resident whole, and wiring a page makes it exist; so the pool's
//! allocation ([`lazy_section`]: known by its count of pages, which the
//! table of this build has) is made as sections of [`LAZY_PAGES`] pages, each
//! a buffer of its own that enters the residency set when a view of it is
//! handed to GPU work or named in the page tables, as the steps of
//! `WINMAC_METAL_LAZY_RESIDENCY` do. The pages under the pool's buffers are
//! used so; the pages under its targets are not.
//!
//! `WINMAC_METAL_ALIAS_CENSUS=1` (diagnostics, off): [`frame`] logs, some
//! seconds after each placement of the pool and once a minute after, what
//! the pool holds and what the packing would come to.
//!
//! Lock order: [`STATE`] is taken with no lock of `super::texture`'s table
//! held by the census, and under that table's lock by a texture's making;
//! under it only `winmac_hle`'s page table is asked, without waiting.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use super::{Handle, TextureArgs};
use crate::resource::ResourceDesc;

const PAGE: usize = 64 << 10;

/// How the title reserves its alias pool: `XMemVirtualAlloc(0, size, MEM_RESERVE | 64 KiB pages, 0x23,
/// 0x2404)`, the only one of its 23 calls with these three.
const POOL: (u32, u64, u32) = (0x2040_2000, 0x23, 0x2404);

/// The alias pool's count of 64 KiB pages as a Series S and as a Series X,
/// from a table for this build (the count is not patched: the title's own stands).
const POOL_PAGES: [usize; 2] = [0x1290, 0x2C60];
/// The pages of one section of the pool's allocation with
/// `WINMAC_METAL_ALIAS_LAZY`: 1 MiB legacy constant (use [`lazy_pages`] for
/// the configurable `WINMAC_METAL_ALIAS_LAZY_MB` size, default `352` MiB).
pub const LAZY_PAGES: usize = 16;

/// Count of 64 KiB pages per lazy alias-pool section (`WINMAC_METAL_ALIAS_LAZY_MB`,
/// default `352` MiB -> `5632` pages, splitting Series X `0x2C60` = `710 MiB`
/// into `352 + 352 + 6 MiB`). Warns and falls back to `352` on invalid values.
pub fn lazy_pages() -> usize {
    static PAGES: OnceLock<usize> = OnceLock::new();
    *PAGES.get_or_init(|| {
        const DEFAULT_MB: usize = 352;
        let mb = match std::env::var("WINMAC_METAL_ALIAS_LAZY_MB") {
            Ok(raw) => match raw.trim().parse::<usize>() {
                Ok(v) if (1..=710).contains(&v) => v,
                _ => {
                    tracing::warn!(
                        value = %raw,
                        default_mb = DEFAULT_MB,
                        "WINMAC_METAL_ALIAS_LAZY_MB: unknown value; falling back to default"
                    );
                    DEFAULT_MB
                }
            },
            Err(_) => DEFAULT_MB,
        };
        mb * 16
    })
}

/// Whether an allocation of `pages` physical pages is the alias pool's and
/// is to be made as sections left out of the residency set until used
/// (`WINMAC_METAL_ALIAS_LAZY=1`, off unless set).
pub fn lazy_section(pages: usize) -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    POOL_PAGES.contains(&pages)
        && *ON.get_or_init(|| {
            let on = super::on() && crate::switch::on("WINMAC_METAL_ALIAS_LAZY");
            if on {
                tracing::info!(
                    lazy_mb = lazy_pages() / 16,
                    "WINMAC_METAL_ALIAS_LAZY=1: the alias pool's physical pages are lazy Metal sections not wired \
                     until something uses them"
                );
            }
            on
        })
}

/// Slice size (in bytes) for `WINMAC_METAL_ALIAS_MACH_VM=1`, configured via
/// `WINMAC_METAL_ALIAS_SLICE_MB` (`1 | 2 | 4 | 8 | 16`, default `4` MiB).
pub fn mach_vm_slice_bytes() -> usize {
    static BYTES: OnceLock<usize> = OnceLock::new();
    *BYTES.get_or_init(|| {
        let mb = std::env::var("WINMAC_METAL_ALIAS_SLICE_MB")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&m| matches!(m, 1 | 2 | 4 | 8 | 16))
            .unwrap_or(4);
        mb << 20
    })
}

/// Whether an allocation of `pages` physical pages is the alias pool's and
/// should be backed by a single-VM-object anonymous `VirtualAlloc` with lazy
/// `MTLBuffer` slices (`WINMAC_METAL_ALIAS_MACH_VM=1`, default OFF).
pub fn mach_vm_section(pages: usize) -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    POOL_PAGES.contains(&pages)
        && *ON.get_or_init(|| {
            let on = super::on() && crate::watch::rosetta() && crate::switch::on("WINMAC_METAL_ALIAS_MACH_VM");
            if on {
                tracing::info!(
                    slice_mb = mach_vm_slice_bytes() >> 20,
                    "WINMAC_METAL_ALIAS_MACH_VM=1: alias pool backed by single-VM-object anonymous VirtualAlloc with lazy Metal slices"
                );
            }
            on
        })
}

/// The pool's reservations now (start, end), and the bounds of them all for
/// a look without the lock.
static RANGES: RwLock<Vec<(usize, usize)>> = RwLock::new(Vec::new());
static LOW: AtomicUsize = AtomicUsize::new(usize::MAX);
static HIGH: AtomicUsize = AtomicUsize::new(0);
/// How many times the title has reserved its pool: once at its start and
/// once at every frame reset.
static PLACEMENTS: AtomicU64 = AtomicU64::new(0);

/// `winmac_hle` reserved `[base, base + len)` for the title's
/// `XMemVirtualAlloc(.., kind, flags, protect)`; `title_placed`: at an
/// address the title named. The pool's reservation is noted; any other at
/// an address of our choosing cuts what it covers out of the pool's ranges
/// (the pool that held those addresses was given back).
pub fn reservation(base: usize, len: usize, kind: u32, flags: u64, protect: u32, title_placed: bool) {
    let is_pool = (kind, flags, protect) == POOL;
    if (title_placed && !is_pool) || !super::on() {
        return;
    }
    let end = base.saturating_add(len);
    if !is_pool && (HIGH.load(Relaxed) <= base || end <= LOW.load(Relaxed)) {
        return;
    }
    let mut ranges = RANGES.write().unwrap_or_else(|e| e.into_inner());
    if is_pool {
        PLACEMENTS.fetch_add(1, Relaxed);
        // The members of the pool before this one are not this one's, at whatever addresses it is reserved (after
        // a frame reset the title gets the same ones back): the title makes this pool's objects from here on.
        if let Some(s) = state().as_mut() {
            s.known.clear();
        }
        if !ranges.iter().any(|&(s, e)| s <= base && end <= e) {
            // One pool at a time: the title releases the whole pool before it reserves the next.
            ranges.clear();
            ranges.push((base, end));
            tracing::info!(
                base = format_args!("{base:#x}"),
                mib = len >> 20,
                placement = PLACEMENTS.load(Relaxed),
                "metal: the title's alias pool reserved"
            );
        }
    } else {
        let mut cut = Vec::new();
        for &(s, e) in ranges.iter() {
            if s < base {
                cut.push((s, e.min(base)));
            }
            if end < e {
                cut.push((s.max(end), e));
            }
        }
        cut.retain(|&(s, e)| s < e);
        *ranges = cut;
    }
    LOW.store(ranges.iter().map(|r| r.0).min().unwrap_or(usize::MAX), Relaxed);
    HIGH.store(ranges.iter().map(|r| r.1).max().unwrap_or(0), Relaxed);
}

/// How many times the title has reserved its pool: a reservation at
/// addresses an earlier one had is another placement, with other pages
/// under them.
pub(crate) fn placements() -> u64 {
    PLACEMENTS.load(Relaxed)
}

/// The pool's reservation that holds `address`.
pub(crate) fn range_of(address: usize) -> Option<(usize, usize)> {
    if address < LOW.load(Relaxed) || address >= HIGH.load(Relaxed) {
        return None;
    }
    RANGES.read().unwrap_or_else(|e| e.into_inner()).iter().copied().find(|&(s, e)| s <= address && address < e)
}

/// What `winmac_hle`, which maps the title's physical pages
/// (`XMemMapPhysicalPages`), says is mapped in `[from, to)` now: for each
/// 64 KiB page of title memory there that shows a physical page, its
/// address and that page as two numbers, the same for one physical page at
/// every address it is mapped at. `false`, with nothing listed, where it
/// cannot say now without waiting.
pub type MappedPages = fn(from: usize, to: usize, out: &mut Vec<(usize, [usize; 2])>) -> bool;

static MAPPED_PAGES: OnceLock<MappedPages> = OnceLock::new();

/// `winmac_hle` gives the way to ask what physical pages are mapped where.
pub fn mapped_pages_from(pages: MappedPages) {
    let _ = MAPPED_PAGES.set(pages);
}

fn pool_pages(from: usize, to: usize) -> Option<Vec<(usize, [usize; 2])>> {
    let mut pages = Vec::new();
    MAPPED_PAGES.get()?(from, to, &mut pages).then_some(pages)
}

/// A title texture at an address of the pool.
#[derive(Clone, Copy)]
struct Member {
    object: usize,
    /// The end of its title memory.
    end: usize,
    desc: ResourceDesc,
}

#[derive(Default)]
struct State {
    /// By address: the title's live textures there (several may be made at
    /// one address).
    members: BTreeMap<usize, Vec<Member>>,
    /// Members made since the start.
    made: u64,
    /// By address, for the pool reserved now: the member made there last,
    /// live or not (the title makes a pool's objects before it uses
    /// any, and may let one go and make it again).
    known: BTreeMap<usize, Member>,
    layouts: Vec<Layout>,
    /// The heap the last layout was made in: the next one's too, if it fits
    /// (module comment, "A frame reset").
    heap: Option<Arc<PoolHeap>>,
    /// Reservations (with their placement) no heap could be made for: not
    /// tried again.
    refused: Vec<(usize, usize, u64)>,
    census: Census,
}

/// A placement heap of the pool's, held by the layout it was made for and
/// by every texture placed in it; released (as any object, once no list
/// may still name it) with the last of them.
pub(crate) struct PoolHeap {
    handle: Handle,
    size: u64,
}

impl PoolHeap {
    pub(crate) fn handle(&self) -> Handle {
        self.handle
    }
}

impl Drop for PoolHeap {
    fn drop(&mut self) {
        HEAPS[0].fetch_sub(1, Relaxed);
        HEAPS[1].fetch_sub(self.size, Relaxed);
        COUNT[HEAPS_GONE].fetch_add(1, Relaxed);
        super::memory::bury(self.handle);
    }
}

/// Placement heaps alive now and their bytes.
static HEAPS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Where a member's texture lies, the bytes laid out for it (with the room
/// behind it, `super::room`), and what it was laid out as: kind, format, width, height, depth, layers, levels and
/// samples.
struct Place {
    offset: u64,
    size: u64,
    shape: [u64; 8],
}

fn shape(a: &TextureArgs) -> [u64; 8] {
    [a.kind, a.format, a.width, a.height, a.depth.max(1), a.layers.max(1), a.levels.max(1), a.samples.max(1)]
}

/// Diagnostics, for finding which kind of target a fault of the picture
/// comes from: `WINMAC_METAL_ALIAS_SHARE_SKIP=<bits>` leaves kinds out of
/// the layout (memory of their own): 1 depth targets, 2 targets made for
/// unordered access, 4 targets with more than one level, 8 plain render
/// targets (none of the three), 16 those of 3840 texels or wider.
fn skipped(desc: &ResourceDesc) -> bool {
    static BITS: OnceLock<u32> = OnceLock::new();
    let bits = *BITS.get_or_init(|| {
        std::env::var("WINMAC_METAL_ALIAS_SHARE_SKIP").ok().and_then(|v| v.parse().ok()).unwrap_or(0)
    });
    if bits == 0 {
        return false;
    }
    let (depth, unordered, levels) = (desc.flags & 2 != 0, desc.flags & 4 != 0, crate::resource::mip_count(desc) > 1);
    bits & 1 != 0 && depth
        || bits & 2 != 0 && unordered
        || bits & 4 != 0 && levels
        || bits & 8 != 0 && !depth && !unordered && !levels
        || bits & 16 != 0 && desc.width >= 3840
}

/// A reservation's layout.
struct Layout {
    range: (usize, usize),
    placement: u64,
    heap: Arc<PoolHeap>,
    places: HashMap<usize, Place>,
}

// Since the start.
const LAID_OUT: usize = 0;
const PLACED: usize = 1;
/// A target asked for at a pool address that the layout does not have (made
/// after it, or with no pages under it then), and one of another description
/// than was laid out at its address.
const LATE: usize = 2;
const UNLIKE: usize = 3;
/// The pages could not be asked without waiting; a heap was refused; a
/// placement was refused (the texture is then made on its own).
const BUSY: usize = 4;
const NO_HEAP: usize = 5;
const REFUSED: usize = 6;
const HEAPS_GONE: usize = 7;
/// Textures of an earlier placement made again for this one, and those let
/// go ([`stale`]).
pub(crate) const REPLACED: usize = 8;
pub(crate) const STALE_GONE: usize = 9;
const COUNTS: usize = 10;
static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
/// Of the layout made last: members, the bytes of a texture each, the
/// heap's bytes.
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

pub(crate) fn count(which: usize, n: u64) {
    COUNT[which].fetch_add(n, Relaxed);
}

/// `WINMAC_METAL_ALIAS_SHARE=1` (off unless set): the pool's render
/// targets share memory where the title has them share pages.
pub(crate) fn share() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_ALIAS_SHARE");
        if on {
            tracing::info!(
                "WINMAC_METAL_ALIAS_SHARE: the alias pool's render targets are placed in one Metal heap and share memory \
                 where the title has them share pages"
            );
        }
        on
    })
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The title made texture `object` of `desc` at `[address, end)`: a member,
/// if the address is in the pool.
pub(crate) fn member(object: usize, address: usize, end: usize, desc: ResourceDesc) {
    if range_of(address).is_none() {
        return;
    }
    let mut g = state();
    let s = g.get_or_insert_with(State::default);
    s.made += 1;
    let member = Member { object, end, desc };
    s.members.entry(address).or_default().push(member);
    s.known.insert(address, member);
}

/// `object` at `address` ended.
pub(crate) fn gone(object: usize, address: usize) {
    if address < LOW.load(Relaxed) || address >= HIGH.load(Relaxed) {
        return;
    }
    let mut g = state();
    let Some(s) = g.as_mut() else { return };
    if let Some(list) = s.members.get_mut(&address) {
        list.retain(|m| m.object != object);
        if list.is_empty() {
            s.members.remove(&address);
        }
    }
}

/// What Metal is asked for, for a member of `desc` (a target: whole, with
/// the usage `super::texture` makes it with at first).
fn args_for(desc: &ResourceDesc) -> Option<(TextureArgs, bool)> {
    const TEXTURE_3D: u32 = 4;
    let d = super::texture::described(desc, 0)?;
    let depth = if desc.dimension == TEXTURE_3D { u64::from(desc.depth_or_array_size) } else { 1 };
    Some((
        TextureArgs {
            kind: d.kind,
            format: d.format,
            width: desc.width.max(1),
            height: u64::from(desc.height.max(1)),
            depth,
            layers: u64::from(d.layers),
            levels: u64::from(crate::resource::mip_count(desc)),
            samples: u64::from(d.samples),
            usage: d.usage,
            storage: 2,
            ..Default::default()
        },
        d.target,
    ))
}

/// Where the texture of `args` for the target at `memory` is placed: the
/// heap, the byte offset, the placed Metal texture byte size (with the room
/// behind it, if it has any), and which
/// placement of the pool the place is of ([`stale`]). `None`: memory of its own.
pub(crate) fn place(memory: usize, args: &TextureArgs) -> Option<(Arc<PoolHeap>, u64, u64, u64)> {
    let range = range_of(memory)?;
    if !share() {
        return None;
    }
    let m = super::metal()?;
    let placement = placements();
    let mut g = state();
    let s = g.as_mut()?;
    if !s.layouts.iter().any(|l| l.range == range && l.placement == placement) {
        // The layouts of placements before this one go: their heaps stay with what is still placed in them.
        s.layouts.retain(|l| l.placement == placement);
        s.refused.retain(|r| r.2 == placement);
        if s.refused.contains(&(range.0, range.1, placement)) {
            return None;
        }
        match lay_out(m, &s.known, range, placement, s.heap.clone()) {
            Ok(layout) => {
                s.heap = Some(layout.heap.clone());
                s.layouts.push(layout);
            }
            Err(Why::Busy) => {
                COUNT[BUSY].fetch_add(1, Relaxed);
                return None;
            }
            Err(Why::NoHeap) => {
                COUNT[NO_HEAP].fetch_add(1, Relaxed);
                s.refused.push((range.0, range.1, placement));
                return None;
            }
        }
    }
    let layout = s.layouts.iter().find(|l| l.range == range && l.placement == placement)?;
    let Some(place) = layout.places.get(&memory) else {
        COUNT[LATE].fetch_add(1, Relaxed);
        return None;
    };
    // Only a texture of the description laid out is placed. Another resource the title made at the
    // address (another format or shape) gets memory of its own, as before; with more usage than the member had
    // when laid out (one made again for a resource that writes it) it is placed if it still fits.
    let Some((tex_size, align)) = m.heap_texture_size(args) else {
        COUNT[UNLIKE].fetch_add(1, Relaxed);
        return None;
    };
    // What it takes is the room behind it too: a write that misses it is as much a use of the heap there as one that
    // does not (`pool_heap_span`).
    let tex_size = tex_size.saturating_add(super::room::behind(m, args, tex_size));
    let fits = shape(args) == place.shape
        && tex_size <= place.size
        && place.offset.is_multiple_of(align);
    if !fits {
        COUNT[UNLIKE].fetch_add(1, Relaxed);
        return None;
    }
    COUNT[PLACED].fetch_add(1, Relaxed);
    Some((layout.heap.clone(), place.offset, tex_size, placement))
}

/// A placement Metal refused: the caller made the texture on its own.
pub(crate) fn refused() {
    COUNT[REFUSED].fetch_add(1, Relaxed);
}

enum Why {
    Busy,
    NoHeap,
}

/// The layout of reservation `range`, the pool's `placement`th, for the
/// targets among `known` (module comment), in the heap `had` if it fits
/// there.
fn lay_out(
    m: &super::Metal,
    known: &BTreeMap<usize, Member>,
    range: (usize, usize),
    placement: u64,
    had: Option<Arc<PoolHeap>>,
) -> Result<Layout, Why> {
    let pages = pool_pages(range.0, range.1).ok_or(Why::Busy)?;
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut sized: Vec<(u64, u64)> = Vec::new();
    // The bytes of each that are room behind it, and its DXGI format.
    let mut rooms: Vec<(u64, u32)> = Vec::new();
    let mut shapes: Vec<[u64; 8]> = Vec::new();
    for (&address, member) in known.range(range.0..range.1) {
        let Some((args, true)) = args_for(&member.desc) else { continue };
        if skipped(&member.desc) {
            continue;
        }
        let Some((size, align)) = m.heap_texture_size(&args) else { continue };
        // With its room (`super::room`) it is one piece to the packing: what shares no page with it lies behind both.
        let behind = super::room::behind(m, &args, size);
        spans.push((address, member.end));
        sized.push((size.saturating_add(behind), align));
        rooms.push((behind, member.desc.format));
        shapes.push(shape(&args));
    }
    // One the title gave no pages has no memory of the pool's.
    let (shares, any) = sharing(&spans, &pages);
    let with_pages: Vec<usize> = (0..spans.len()).filter(|&i| any[i]).collect();
    let ones: Vec<(u64, u64)> = with_pages.iter().map(|&i| sized[i]).collect();
    let share = |a: usize, b: usize| shares[with_pages[a]][with_pages[b]];
    let (offsets, top) = pack(&ones, share);
    if super::room::on() {
        let behind: Vec<(u64, u32)> = with_pages.iter().map(|&i| rooms[i]).collect();
        let bare: Vec<(u64, u64)> = ones.iter().zip(&behind).map(|(one, room)| (one.0 - room.0, one.1)).collect();
        super::room::laid_out(&behind, top, pack(&bare, share).1);
    }
    let reused = had.filter(|h| top != 0 && h.size >= top);
    let again = reused.is_some();
    let heap = match reused {
        Some(heap) => heap,
        None => {
            // An eighth more than this layout takes, on 16 MiB: the packing of another render size's targets came
            // to 6 MiB more with 93 MiB fewer of targets (balanced after quality, 459 after 453 MiB), and a layout
            // that does not fit leaves the old heap standing beside the new one.
            // With `WINMAC_POOLHEAP_TIGHT=1` (default `0`): reserve only `top + 16 MiB` aligned to 16 MiB.
            let room = poolheap_room_bytes(top, poolheap_tight_on());
            let Some((handle, size)) = (top != 0).then(|| m.placement_heap(room)).flatten() else {
                tracing::warn!(
                    bytes = top,
                    members = ones.len(),
                    "metal alias pool: no heap for its render targets: each gets memory of its own"
                );
                return Err(Why::NoHeap);
            };
            HEAPS[0].fetch_add(1, Relaxed);
            HEAPS[1].fetch_add(size, Relaxed);
            Arc::new(PoolHeap { handle, size })
        }
    };
    let own: u64 = ones.iter().map(|o| o.0).sum();
    COUNT[LAID_OUT].fetch_add(1, Relaxed);
    LAST[0].store(ones.len() as u64, Relaxed);
    LAST[1].store(own, Relaxed);
    LAST[2].store(top, Relaxed);
    tracing::info!(
        "metal alias pool: {:#x}+{} MiB, placement {placement}, laid out: {} render targets of {} textures made in it, {} \
         MiB as a texture each, {} MiB packed, overlapping only where the title has them share a page; in {} of {} MiB",
        range.0,
        (range.1 - range.0) >> 20,
        ones.len(),
        known.range(range.0..range.1).count(),
        own >> 20,
        top >> 20,
        if again { "the heap there was" } else { "a new heap" },
        heap.size >> 20,
    );
    let places = with_pages
        .iter()
        .enumerate()
        .map(|(k, &i)| (spans[i].0, Place { offset: offsets[k], size: ones[k].0, shape: shapes[i] }))
        .collect();
    Ok(Layout { range, placement, heap, places })
}

/// Whether a texture placed for the pool's `placement`th placement is of an
/// earlier one than the pool reserved now: not to be found for a resource
/// of this one.
pub(crate) fn stale(placement: u64) -> bool {
    placement != placements()
}

/// The packing: `ones` (size, alignment), largest
/// first (ties by index), each at the lowest offset (0, or the end of one
/// placed, on its alignment) where everything placed that it would overlap
/// shares a page with it (`shares`). The offsets and the top.
pub(crate) fn pack(ones: &[(u64, u64)], shares: impl Fn(usize, usize) -> bool) -> (Vec<u64>, u64) {
    let mut order: Vec<usize> = (0..ones.len()).collect();
    order.sort_by_key(|&i| (std::cmp::Reverse(ones[i].0), i));
    let mut placed: Vec<(u64, u64, usize)> = Vec::new();
    let mut ends: Vec<u64> = vec![0];
    let mut offsets = vec![0u64; ones.len()];
    for &i in &order {
        let (size, alignment) = (ones[i].0, ones[i].1.max(1));
        let at = ends
            .iter()
            .map(|&end| end.next_multiple_of(alignment))
            .find(|&at| placed.iter().all(|&(from, to, j)| to <= at || from >= at + size || shares(i, j)))
            .unwrap_or(0);
        offsets[i] = at;
        placed.push((at, at + size, i));
        if let Err(spot) = ends.binary_search(&(at + size)) {
            ends.insert(spot, at + size);
        }
    }
    (offsets, placed.iter().map(|p| p.1).max().unwrap_or(0))
}

/// Which pairs of `spans` (start, end, in title memory) share a physical
/// page, given the `pages` mapped there in address order: a matrix, and for
/// each span whether any page lies under it.
fn sharing(spans: &[(usize, usize)], pages: &[(usize, [usize; 2])]) -> (Vec<Vec<bool>>, Vec<bool>) {
    let mut by_page: HashMap<[usize; 2], Vec<usize>> = HashMap::new();
    let mut any = vec![false; spans.len()];
    for (i, &(from, to)) in spans.iter().enumerate() {
        let first = pages.partition_point(|p| p.0 < from & !(PAGE - 1));
        for p in pages[first..].iter().take_while(|p| p.0 < to) {
            let there = by_page.entry(p.1).or_default();
            if there.last() != Some(&i) {
                there.push(i);
            }
            any[i] = true;
        }
    }
    let mut shares = vec![vec![false; spans.len()]; spans.len()];
    for there in by_page.values() {
        for &i in there {
            for &j in there {
                shares[i][j] = i != j;
            }
        }
    }
    (shares, any)
}

fn census_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_METAL_ALIAS_CENSUS"))
}

#[derive(Default)]
struct Census {
    /// The placement last counted, the frame it was first seen in and the
    /// frame of the last line.
    placement: u64,
    seen: u64,
    said: u64,
    /// The members' addresses at the last line of this placement, and a sum
    /// of the pages under them: what changed since is said.
    addresses: Vec<usize>,
    pages_sum: u64,
}

/// Once a frame's eviction pass (`super::texture::evict_unused`): the
/// census's line, [`CENSUS_FIRST`] frames after a placement of the pool and
/// every [`CENSUS_EVERY`] after.
pub(crate) fn frame(frame: u64) {
    const CENSUS_FIRST: u64 = 300;
    const CENSUS_EVERY: u64 = 1500;
    if (share() || census_on()) && frame.is_multiple_of(CENSUS_EVERY) {
        report(frame);
    }
    if frame.is_multiple_of(CENSUS_EVERY) {
        crate::list::metal::report_b3c_diag_stats(frame);
        super::texture::report_depth_twin_diag(frame);
        super::texture::report_lazy_twins(frame);
    }
    if frame.is_multiple_of(CENSUS_EVERY) {
        let [sections, bytes, used, used_bytes] = super::memory::lazy_sections();
        if sections != 0 {
            let [by_lookup, by_page, mapped, touched, pages] = super::memory::lazy_section_use();
            tracing::info!(
                "metal alias pool lazy (WINMAC_METAL_ALIAS_LAZY): frame {frame}, {sections} sections of the pool's pages, {} \
                 MiB, made without residency; {used} of them, {} MiB, made resident since because something used them \
                 ({by_lookup} at a lookup, {by_page} at a page named in the page tables); views mapped onto them now {} \
                 MiB, of them handed to GPU work by a lookup {} MiB; the distinct 64 KiB pages used so: {} MiB",
                bytes >> 20,
                used_bytes >> 20,
                mapped >> 20,
                touched >> 20,
                pages >> 20,
            );
        }
    }
    if !census_on() {
        return;
    }
    let placement = PLACEMENTS.load(Relaxed);
    if placement == 0 {
        return;
    }
    let mut g = state();
    let s = g.get_or_insert_with(State::default);
    let c = &mut s.census;
    if c.placement != placement {
        *c = Census { placement, seen: frame, said: 0, ..Default::default() };
    }
    let due = if c.said == 0 { frame >= c.seen + CENSUS_FIRST } else { frame >= c.said + CENSUS_EVERY };
    if !due {
        return;
    }
    c.said = frame;
    census(s, frame, placement);
}

/// The line of what is shared, with the device's heap pools beside it
/// (once in [`frame`]'s `CENSUS_EVERY` frames, with the switch or the
/// census on).
fn report(frame: u64) {
    let Some(m) = super::metal() else { return };
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].load(Relaxed));
    let d = m.memory(super::governor::target_now(), true);
    let ranges = RANGES.read().unwrap_or_else(|e| e.into_inner()).clone();
    let (targets, in_pool, placed_now, stale_now) = super::texture::targets_in(&ranges);
    tracing::info!(
        "metal alias pool shared (on: {}): frame {frame}, placement {}; layouts made {}, the last of {} targets, {} MiB as a \
         texture each, {} MiB packed; pool heaps alive {} of {} MiB, given back {}; textures placed since the start {}, \
         made on their own: {} not in the layout, {} of another description than laid out, {} refused by Metal, {} with the page \
         table busy, {} heaps refused; of an earlier placement: {} made again, {} let go, {} waiting; targets now \
         {targets}, at pool addresses {in_pool}, placed {placed_now}; the device: {:.2} GiB, render-target heaps {} MiB \
         ({} used), texture heaps {} MiB ({} used), buffer heaps {} MiB ({} used)",
        u8::from(share()),
        placements(),
        c[LAID_OUT],
        LAST[0].load(Relaxed),
        LAST[1].load(Relaxed) >> 20,
        LAST[2].load(Relaxed) >> 20,
        HEAPS[0].load(Relaxed),
        HEAPS[1].load(Relaxed) >> 20,
        c[HEAPS_GONE],
        c[PLACED],
        c[LATE],
        c[UNLIKE],
        c[REFUSED],
        c[BUSY],
        c[NO_HEAP],
        c[REPLACED],
        c[STALE_GONE],
        stale_now,
        d.allocated as f64 / (1u64 << 30) as f64,
        d.rt >> 20,
        d.rt_used >> 20,
        d.tex >> 20,
        d.tex_used >> 20,
        d.buf >> 20,
        d.buf_used >> 20,
    );
}

fn census(s: &mut State, frame: u64, placement: u64) {
    let Some(m) = super::metal() else { return };
    let mib = |v: u64| v as f64 / (1 << 20) as f64;
    let ranges = RANGES.read().unwrap_or_else(|e| e.into_inner()).clone();
    for &(from, to) in &ranges {
        let Some(pages) = pool_pages(from, to) else {
            tracing::info!(frame, "metal alias pool census: the page table was busy");
            continue;
        };
        let distinct: std::collections::HashSet<[usize; 2]> = pages.iter().map(|p| p.1).collect();
        // One for each address: the member there that takes the most.
        struct One {
            address: usize,
            end: usize,
            desc: ResourceDesc,
            size: u64,
            align: u64,
            target: bool,
        }
        let mut ones: Vec<One> = Vec::new();
        let (mut objects, mut unsized_, mut second) = (0u64, 0u64, 0u64);
        for (&address, list) in s.members.range(from..to) {
            objects += list.len() as u64;
            let mut best: Option<One> = None;
            for mem in list {
                let Some((args, target)) = args_for(&mem.desc) else {
                    unsized_ += 1;
                    continue;
                };
                let Some((size, align)) = m.heap_texture_size(&args) else {
                    unsized_ += 1;
                    continue;
                };
                if best.as_ref().is_none_or(|b| size > b.size) {
                    best = Some(One { address, end: mem.end, desc: mem.desc, size, align, target });
                }
            }
            second += (list.len() as u64).saturating_sub(1);
            ones.extend(best);
        }
        let spans: Vec<(usize, usize)> = ones.iter().map(|o| (o.address, o.end)).collect();
        let (shares, any) = sharing(&spans, &pages);
        // Targets with pages under them are what would be placed.
        let placeable: Vec<usize> = (0..ones.len()).filter(|&i| ones[i].target && any[i]).collect();
        let sized: Vec<(u64, u64)> = placeable.iter().map(|&i| (ones[i].size, ones[i].align.max(PAGE as u64))).collect();
        let (_, top) = pack(&sized, |a, b| shares[placeable[a]][placeable[b]]);
        let own: u64 = sized.iter().map(|o| o.0).sum();
        let title: u64 = placeable.iter().map(|&i| (ones[i].end - ones[i].address) as u64).sum();
        let sum_of = |pick: &dyn Fn(&One, bool) -> bool| -> (usize, u64) {
            let v: Vec<u64> = ones.iter().enumerate().filter(|(i, o)| pick(o, any[*i])).map(|(_, o)| o.size).collect();
            (v.len(), v.iter().sum())
        };
        let not_target = sum_of(&|o, _| !o.target);
        let no_pages = sum_of(&|o, a| o.target && !a);
        let msaa = sum_of(&|o, a| o.target && a && o.desc.sample_count > 1);
        let depth = sum_of(&|o, a| o.target && a && o.desc.flags & 2 != 0);
        let big = sum_of(&|o, a| o.target && a && o.size > 64 << 20);
        let partners = placeable.iter().filter(|&&i| placeable.iter().any(|&j| shares[i][j])).count();
        // What changed since the last line of this placement.
        let addresses: Vec<usize> = ones.iter().map(|o| o.address).collect();
        let pages_sum = pages.iter().fold(0u64, |h, p| {
            (h ^ (p.0 as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (p.1[1] as u64).rotate_left(17)).wrapping_mul(0x100_0000_01b3)
        });
        let c = &mut s.census;
        let new = addresses.iter().filter(|a| c.addresses.binary_search(a).is_err()).count();
        let left = c.addresses.iter().filter(|a| addresses.binary_search(a).is_err()).count();
        let first = c.addresses.is_empty();
        let pages_changed = !first && c.pages_sum != pages_sum;
        c.addresses = addresses;
        c.pages_sum = pages_sum;
        tracing::info!(
            "metal alias pool census: frame {frame}, placement {placement}, {from:#x}+{} MiB: {} address pages show {} \
             physical pages ({:.0} MiB); {objects} live textures of the title at {} addresses ({second} beside another at \
             its address, {unsized_} of no Metal format; {} made since the start); render targets with pages under them \
             {}, {:.0} MiB of title memory, {:.0} MiB as a Metal texture each, {:.0} MiB packed where only sharers of a \
             page overlap ({partners} of them share a page with another): {:.0} MiB to gain; of them multisampled {} \
             {:.0} MiB, depth {} {:.0} MiB, over 64 MiB {} {:.0} MiB; not placed: no target {} {:.0} MiB, no pages under \
             them {} {:.0} MiB; since the last line: {} addresses new, {} gone, pages {}",
            (to - from) >> 20,
            pages.len(),
            distinct.len(),
            mib((distinct.len() * PAGE) as u64),
            ones.len(),
            s.made,
            placeable.len(),
            mib(title),
            mib(own),
            mib(top),
            mib(own.saturating_sub(top)),
            msaa.0,
            mib(msaa.1),
            depth.0,
            mib(depth.1),
            big.0,
            mib(big.1),
            not_target.0,
            mib(not_target.1),
            no_pages.0,
            mib(no_pages.1),
            if first { 0 } else { new },
            if first { 0 } else { left },
            if first { "first counted" } else if pages_changed { "changed" } else { "the same" },
        );
        // The largest, for the notes: size, shape, format, flags and how many it shares a page with.
        let mut large: Vec<usize> = placeable.clone();
        large.sort_by_key(|&i| std::cmp::Reverse(ones[i].size));
        for &i in large.iter().take(if first { 24 } else { 0 }) {
            let o = &ones[i];
            tracing::info!(
                "metal alias pool census:   {:#x} {:.1} MiB (title {:.1}) {}x{}x{} mips {} format {} samples {} flags {:#x}, \
                 shares a page with {}",
                o.address,
                mib(o.size),
                mib((o.end - o.address) as u64),
                o.desc.width,
                o.desc.height,
                o.desc.depth_or_array_size,
                o.desc.mip_levels,
                o.desc.format,
                o.desc.sample_count,
                o.desc.flags,
                placeable.iter().filter(|&&j| shares[i][j]).count(),
            );
        }
    }
}

fn poolheap_tight_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_POOLHEAP_TIGHT"))
}

fn poolheap_room_bytes(top: u64, tight: bool) -> u64 {
    if top == 0 {
        return 0;
    }
    if tight {
        (top + (16 << 20)).next_multiple_of(16 << 20)
    } else {
        (top + top / 8).next_multiple_of(16 << 20)
    }
}

#[cfg(test)]
mod poolheap_tight_tests {
    use super::poolheap_room_bytes;

    #[test]
    fn poolheap_room_respects_tight_switch() {
        const MIB: u64 = 1 << 20;
        assert_eq!(poolheap_room_bytes(0, false), 0);
        assert_eq!(poolheap_room_bytes(0, true), 0);
        // 547 MiB packed targets: legacy +12.5% -> 624 MiB, tight +16 MiB -> 576 MiB (-48 MiB wired).
        assert_eq!(poolheap_room_bytes(547 * MIB, false), 624 * MIB);
        assert_eq!(poolheap_room_bytes(547 * MIB, true), 576 * MIB);
        // 512 MiB exact multiple -> 528 MiB tight vs 576 MiB legacy.
        assert_eq!(poolheap_room_bytes(512 * MIB, false), 576 * MIB);
        assert_eq!(poolheap_room_bytes(512 * MIB, true), 528 * MIB);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sharers_of_a_page_overlap_and_the_largest_goes_first() {
        // 0 and 1 share a page, 2 shares none: 1 lies over 0's start, 2 behind 0.
        let ones = [(300u64, 100u64), (100, 100), (200, 100)];
        let (offsets, top) = pack(&ones, |a, b| (a.min(b), a.max(b)) == (0, 1));
        assert_eq!(offsets, vec![0, 0, 300]);
        assert_eq!(top, 500);
        // Nothing shares: one after another, each on its alignment.
        let ones = [(150u64, 100u64), (100, 100), (64, 64)];
        let (offsets, top) = pack(&ones, |_, _| false);
        assert_eq!(offsets, vec![0, 200, 320]);
        assert_eq!(top, 384);
        // All share: all at 0.
        let (offsets, top) = pack(&ones, |a, b| a != b);
        assert_eq!(offsets, vec![0, 0, 0]);
        assert_eq!(top, 150);
    }

    #[test]
    fn one_that_shares_with_one_of_two_neighbours_does_not_lie_over_the_other() {
        // 0 and 1 are apart and fill 0..200 and 200..400; 2 shares with 1 only: it goes over 1, not over 0.
        let ones = [(200u64, 1u64), (200, 1), (150, 1)];
        let (offsets, top) = pack(&ones, |a, b| (a.min(b), a.max(b)) == (1, 2));
        assert_eq!(offsets, vec![0, 200, 200]);
        assert_eq!(top, 400);
    }

    #[test]
    fn spans_share_where_one_physical_page_lies_under_both() {
        // Three address pages; the first and the third show physical page 7, the second page 8.
        let pages = [(0x10000, [1, 7]), (0x20000, [1, 8]), (0x30000, [1, 7])];
        let spans = [(0x10000, 0x18000), (0x20000, 0x30000), (0x30000, 0x38000), (0x50000, 0x60000)];
        let (shares, any) = sharing(&spans, &pages);
        assert!(shares[0][2] && shares[2][0]);
        assert!(!shares[0][1] && !shares[1][2] && !shares[0][0]);
        assert_eq!(any, vec![true, true, true, false]);
        // A span that starts inside a page has that page under it.
        let (_, any) = sharing(&[(0x18000, 0x19000)], &pages);
        assert_eq!(any, vec![true]);
    }

    /// The pool's layout and placing as the title has them made, with and without `WINMAC_METAL_ATOMIC_ROOM` (whichever this
    /// run has; `WINMAC_METAL_ALIAS_SHARE=1` too, else there is nothing to see): made-up addresses, nothing is read at them.
    #[test]
    fn the_pools_targets_and_their_room_overlap_only_where_pages_are_shared() {
        let Some(m) = crate::metal::metal().filter(|_| share()) else {
            println!("SKIPPED the_pools_targets_and_their_room_overlap_only_where_pages_are_shared: no Metal bridge or no WINMAC_METAL_ALIAS_SHARE");
            return;
        };
        const BASE: usize = 0x7000_0000_0000;
        const EACH: usize = 16 << 20;
        const COUNT: usize = 9;
        // The last two address ranges show the pages of the first two: they share them.
        fn pages(from: usize, to: usize, out: &mut Vec<(usize, [usize; 2])>) -> bool {
            for at in (from..to).step_by(PAGE) {
                let page = (at - BASE) / PAGE;
                let of = page % ((COUNT - 2) * (EACH / PAGE));
                out.push((at, [1, of]));
            }
            true
        }
        mapped_pages_from(pages);
        reservation(BASE, COUNT * EACH, POOL.0, POOL.1, POOL.2, false);
        // DXGI format, width, height, layers, levels, flags (1 render target, 4 unordered access).
        let kinds: [(u32, u64, u32, u16, u16, u32); COUNT] = [
            (28, 640, 360, 1, 1, 1),
            (62, 640, 360, 1, 1, 5),
            (57, 640, 360, 1, 1, 4),
            (28, 256, 256, 1, 1, 5),
            (60, 200, 100, 4, 3, 4),
            (54, 640, 360, 1, 4, 5),
            (61, 640, 360, 1, 1, 1),
            (28, 512, 512, 1, 1, 5),
            (62, 1280, 720, 1, 1, 4),
        ];
        let descs = kinds.map(|(format, width, height, layers, levels, flags)| {
            // SAFETY: numbers only.
            let mut d: ResourceDesc = unsafe { std::mem::zeroed() };
            d.dimension = 3;
            (d.format, d.width, d.height, d.depth_or_array_size, d.mip_levels) = (format, width, height, layers, levels);
            (d.sample_count, d.flags) = (1, flags);
            d
        });
        for (i, &d) in descs.iter().enumerate() {
            member(i + 1, BASE + i * EACH, BASE + (i + 1) * EACH, d);
        }
        let on = super::super::room::on();
        let mut spans = Vec::new();
        for (i, d) in descs.iter().enumerate() {
            let (args, true) = args_for(d).expect("a Metal format") else { panic!("no target") };
            let (own, _) = m.heap_texture_size(&args).expect("a size");
            let (heap, offset, size, _) = place(BASE + i * EACH, &args).expect("a place in the pool");
            // The render target of 8 bits is written by shaders too, unless `WINMAC_METAL_RT_COMPRESS` leaves that out.
            let small = matches!(d.format, 54 | 57 | 60..=62) && args.usage & 2 != 0;
            assert!(small || !(d.format != 28 && d.flags & 4 != 0), "{:?}", kinds[i]);
            let least = match (on && small, d.format) {
                (false, _) => own,
                (true, 60..=62) => 5 * own,
                (true, _) => 3 * own,
            };
            assert!(size >= least && (size == own || on && small), "{:?}: {size} bytes laid out, {own} its own", kinds[i]);
            assert!(offset + size <= heap.size, "{:?}: past the end of the heap", kinds[i]);
            let made = m.placed_texture(heap.handle(), offset, &args).expect("Metal places it");
            super::super::memory::bury(made.handle);
            spans.push((offset, offset + size));
        }
        for i in 0..COUNT {
            for j in 0..i {
                let shared = i == j + COUNT - 2;
                let apart = spans[i].1 <= spans[j].0 || spans[j].1 <= spans[i].0;
                assert!(apart || shared, "{:?} and {:?} overlap: {:?} {:?}", kinds[i], kinds[j], spans[i], spans[j]);
            }
        }
        println!("{}", super::super::room::now());

        // Outside the pool, as `super::texture` makes any other: alone in a heap if it needs room, as ever if not.
        for (d, kind) in descs.iter().zip(kinds) {
            let t = super::super::texture::for_handle(d, 0).expect("a texture");
            let (args, _) = args_for(d).expect("a Metal format");
            let (own, _) = m.heap_texture_size(&args).expect("a size");
            let behind = super::super::room::behind(m, &args, own);
            assert_eq!(t.room_apart(), (behind != 0).then_some(behind), "{kind:?}");
            assert_eq!(behind != 0, on && d.format != 28 && args.usage & 2 != 0, "{kind:?}");
        }
        println!("{}", super::super::room::now());
    }

    #[test]
    fn the_pool_is_the_reservation_with_its_three_arguments() {
        assert_eq!(POOL, (0x2040_2000, 0x23, 0x2404));
    }
}
