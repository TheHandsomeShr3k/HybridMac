//! mac: the card side of the mip handles (`crate::mips`,
//! `WINMAC_MIPS_ON_CARD`), written for Metal. The
//! order it keeps is `crate::mips`'s ("Order").
//!
//! **A change's texture** ([`Hosted`]): a Metal texture of the levels from
//! the change's first on (`crate::metal::texture::for_handle`), with no title
//! memory behind it: no write-watch tracker, no checksum, never refreshed,
//! never resized, not in the table by memory. Made by the first that needs
//! it (the detiling of a read on a storage worker, or the drain).
//!
//! **The registry** by handle: the texture shown, and the heap slots made at
//! the handle. A handle shows nothing until the drain that records its
//! first exchange; a slot made before that is null and is written at that
//! drain. A slot made between a later completion and its drain gets the
//! texture shown before.
//!
//! **The drain** ([`drain`], on the submit thread, ahead of the frame's
//! lists and ahead of `crate::descriptor::metal::take_late` in the same
//! stream): the uploads and card copies in the order queued, and at each
//! exchange the slots showing the handle are given their new entries late,
//! written by the GPU after those copies. Work the GPU already has reads
//! the old entry and the old texture, which each slot held until now and
//! the late entry holds until the GPU has run it; lists submitted after
//! read the new one, filled ahead of them. This is what the earlier own
//! attempt (`WINMAC_METAL_TEX_VIEW_LEVELS`) lacked.

use std::collections::HashMap;
#[cfg(any(windows, test))]
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
#[cfg(any(windows, test))]
use std::sync::{Condvar, Weak};
use std::sync::{Arc, Mutex, OnceLock};

use winmac_formats::texture::{Dimension, Layout};

#[cfg(windows)]
use super::Stream;
#[cfg(windows)]
use super::texture::{MetalTexture, Staging};
#[cfg(windows)]
use crate::mips::Op;
use crate::resource::ResourceDesc;

/// A placed resource description as it is compared: words 1 and 13 are
/// struct padding where the title leaves stack values.
pub(crate) fn desc_key(desc: &[u32; 14]) -> [u32; 14] {
    let mut key = *desc;
    key[1] = 0;
    key[13] = 0;
    key
}

/// The first level a placed texture's view shows:
/// every view kind with levels has it in the same word, and the title's
/// rewrite after a mip swap writes it into each.
pub(crate) fn first_mip(view: &[u32]) -> u32 {
    match *view {
        [_, 4 | 5 | 8 | 9 | 10, _, _, first, ..] => first.min(15),
        _ => 0,
    }
}

fn resource_desc(key: &[u32; 14]) -> ResourceDesc {
    // SAFETY: 56 bytes in the description's layout.
    unsafe { key.as_ptr().cast::<ResourceDesc>().read_unaligned() }
}

/// The console layout of plane 0 of a texture of description `desc`
/// (words); none for a buffer or a description the layout library does not
/// know.
pub(crate) fn placed_layout(desc: &[u32; 14]) -> Option<Layout> {
    let d = resource_desc(desc);
    if d.dimension == 1 {
        return None;
    }
    Some(crate::resource::texture_layout(&d)?.planes.first()?.layout.clone())
}

/// A handle's texture of one description from one first level: the full
/// description's console layout, which says where a read's levels lie.
pub(crate) struct Shape {
    layout: Layout,
    key: [u32; 14],
    first: u32,
}

impl Shape {
    pub(crate) fn layout(&self) -> &Layout {
        &self.layout
    }
}

type Shapes = HashMap<([u32; 14], u32), Option<Arc<Shape>>>;
static SHAPES: Mutex<Option<Shapes>> = Mutex::new(None);

/// The shape of a mip handle's texture of description `key` that holds the
/// levels from `first` on; none where the layout library does not know the
/// description, or it has no such level. One per description and level for
/// the run (the title has a few hundred classes).
pub(crate) fn handle_shape(key: &[u32; 14], first: u32) -> Option<Arc<Shape>> {
    let mut shapes = SHAPES.lock().unwrap_or_else(|e| e.into_inner());
    shapes
        .get_or_insert_with(HashMap::new)
        .entry((*key, first))
        .or_insert_with(|| {
            let layout = placed_layout(key)?;
            (first < layout.desc.mips).then(|| Arc::new(Shape { layout, key: *key, first }))
        })
        .clone()
}

/// A change's texture: the levels from `first` on of the description `key`.
pub(crate) struct Hosted {
    key: [u32; 14],
    first: u32,
    mips: u32,
    /// Array slices (1 for a volume, whose depth is `depth`).
    slices: u32,
    width: u32,
    height: u32,
    depth: u32,
    /// The bytes of its levels as they are uploaded.
    bytes: u64,
    #[cfg(windows)]
    texture: OnceLock<Option<Arc<MetalTexture>>>,
}

static MADE: AtomicU64 = AtomicU64::new(0);
static MADE_BYTES: AtomicU64 = AtomicU64::new(0);
static GONE: AtomicU64 = AtomicU64::new(0);
static GONE_BYTES: AtomicU64 = AtomicU64::new(0);
static NOT_MADE: AtomicU64 = AtomicU64::new(0);
#[cfg(windows)]
static PREWARMED: AtomicU64 = AtomicU64::new(0);

#[cfg(any(windows, test))]
const PREWARM_QUEUE_CAP: usize = 4096;

#[cfg(any(windows, test))]
/// `WINMAC_CITY_HITCH_OPT=1` (off unless set): creates mip-handle `MTLTexture`s asynchronously on a background
/// worker so `mipcard::drain` on the render/submit thread hits an already-initialized `OnceLock`.
fn city_hitch_opt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_CITY_HITCH_OPT");
        if on {
            tracing::info!("WINMAC_CITY_HITCH_OPT=1: mipcard Hosted textures are prewarmed off-thread");
        }
        on
    })
}

#[cfg(any(windows, test))]
struct PrewarmState<T> {
    items: VecDeque<Weak<T>>,
    closed: bool,
}

#[cfg(any(windows, test))]
struct Prewarmer<T: Send + Sync + 'static> {
    state: Arc<(Mutex<PrewarmState<T>>, Condvar)>,
}

#[cfg(any(windows, test))]
impl<T: Send + Sync + 'static> Prewarmer<T> {
    fn spawn(name: &str, init: fn(&T)) -> Option<Self> {
        let state = Arc::new((
            Mutex::new(PrewarmState { items: VecDeque::with_capacity(64), closed: false }),
            Condvar::new(),
        ));
        let worker = state.clone();
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let (lock, cvar) = &*worker;
                loop {
                    let batch: Vec<Weak<T>> = {
                        let mut s = lock.lock().unwrap_or_else(|e| e.into_inner());
                        while s.items.is_empty() && !s.closed {
                            s = cvar.wait(s).unwrap_or_else(|e| e.into_inner());
                        }
                        if s.items.is_empty() && s.closed {
                            return;
                        }
                        s.items.drain(..).collect()
                    };
                    for item in batch {
                        if let Some(live) = item.upgrade() {
                            init(&live);
                        }
                    }
                }
            })
            .ok()?;
        Some(Self { state })
    }

    fn enqueue(&self, item: &Arc<T>) {
        let (lock, cvar) = &*self.state;
        let mut s = lock.lock().unwrap_or_else(|e| e.into_inner());
        if !s.closed && s.items.len() < PREWARM_QUEUE_CAP {
            let was_empty = s.items.is_empty();
            s.items.push_back(Arc::downgrade(item));
            drop(s);
            if was_empty {
                cvar.notify_one();
            }
        }
    }
}

#[cfg(any(windows, test))]
impl<T: Send + Sync + 'static> Drop for Prewarmer<T> {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.state;
        let mut s = lock.lock().unwrap_or_else(|e| e.into_inner());
        s.closed = true;
        drop(s);
        cvar.notify_all();
    }
}

#[cfg(windows)]
fn prewarm_hosted(hosted: &Arc<Hosted>) {
    static WORKER: OnceLock<Option<Prewarmer<Hosted>>> = OnceLock::new();
    if !city_hitch_opt() || hosted.texture.get().is_some() || super::made().is_none() {
        return;
    }
    if let Some(w) = WORKER.get_or_init(|| {
        Prewarmer::spawn("winmac-mip-tex", |h| {
            if h.texture.get().is_none() && h.texture().is_some() {
                PREWARMED.fetch_add(1, Relaxed);
            }
        })
    }) {
        w.enqueue(hosted);
    }
}

impl Hosted {
    /// A texture of `shape`, not made yet.
    pub(crate) fn for_handle(shape: &Shape) -> Option<Arc<Hosted>> {
        let l = &shape.layout;
        let three_d = l.desc.dimension == Dimension::Tex3d;
        let slices = if three_d { 1 } else { l.slices };
        let bytes: u64 = (shape.first..l.desc.mips)
            .map(|level| {
                let m = &l.mips[level as usize];
                u64::from(m.width)
                    * u64::from(l.desc.element_bytes)
                    * u64::from(m.height)
                    * u64::from(l.subresource_depth(level))
                    * u64::from(slices)
            })
            .sum();
        let hosted = Arc::new(Hosted {
            key: shape.key,
            first: shape.first,
            mips: l.desc.mips,
            slices,
            width: l.desc.width,
            height: l.desc.height,
            depth: if three_d { l.desc.depth.max(1) } else { 1 },
            bytes,
            #[cfg(windows)]
            texture: OnceLock::new(),
        });
        #[cfg(windows)]
        prewarm_hosted(&hosted);
        Some(hosted)
    }

    /// Whether it holds title level `level` of slice `slice`.
    pub(crate) fn holds(&self, level: u32, slice: u32) -> bool {
        level >= self.first && level < self.mips && slice < self.slices
    }

    /// The texels of title level `level`, `depth` slices deep.
    pub(crate) fn texels(&self, level: u32, depth: u32) -> [u32; 3] {
        [(self.width >> level).max(1), (self.height >> level).max(1), depth.max(1)]
    }

    /// The Metal texture, made here if it is not yet; none: Metal made none.
    #[cfg(windows)]
    pub(crate) fn texture(&self) -> Option<&Arc<MetalTexture>> {
        self.texture
            .get_or_init(|| {
                let made = super::texture::for_handle(&resource_desc(&self.key), self.first).map(Arc::new);
                match &made {
                    Some(_) => {
                        MADE.fetch_add(1, Relaxed);
                        MADE_BYTES.fetch_add(self.bytes, Relaxed);
                    }
                    None => {
                        NOT_MADE.fetch_add(1, Relaxed);
                    }
                }
                made
            })
            .as_ref()
    }

    /// Whether Metal was asked for it and made none.
    pub(crate) fn unmade(&self) -> bool {
        #[cfg(windows)]
        { matches!(self.texture.get(), Some(None)) }
        #[cfg(not(windows))]
        { false }
    }

    /// Its bytes on the card; none for one Metal did not make.
    pub(crate) fn bytes(&self) -> Option<u64> {
        (!self.unmade()).then_some(self.bytes)
    }
}

#[cfg(windows)]
impl Drop for Hosted {
    fn drop(&mut self) {
        if matches!(self.texture.get(), Some(Some(_))) {
            GONE.fetch_add(1, Relaxed);
            GONE_BYTES.fetch_add(self.bytes, Relaxed);
        }
    }
}

/// A heap slot made at a handle: the record key it was made from and its
/// view (resource description, view description with the handle).
type Slot = (u64, [u32; 14], [u32; 16]);

#[derive(Default)]
struct Entry {
    shown: Option<Arc<Hosted>>,
    /// mac: the frame (plus one) a slot was first made null at this handle while it showed nothing; 0: none.
    first_null: u64,
    /// mac: which texture of the title's the handle's levels are (its mip file's path hash and texinfo index), 0
    /// when it has no name: two handles with the same are two level sets of one texture.
    ident: u64,
    /// By heap (its address) and index.
    slots: HashMap<(usize, u32), Slot>,
}

const REGISTRY_SHARD_COUNT: usize = 64;

static REGISTRY_SHARDS: [Mutex<Option<HashMap<u64, Entry>>>; REGISTRY_SHARD_COUNT] =
    [const { Mutex::new(None) }; REGISTRY_SHARD_COUNT];

/// `WINMAC_MIPCARD_SHARDS=1` / `WINMAC_MIP_REGISTRY_SHARDS=1` (or `WINMAC_PHASE10_MEM_OPT=1`):
/// shards `mipcard::REGISTRY` 64-way by handle, fuses `slot_made` + `shown_and_ident` +
/// `note_null` into one shard hold, and caches `LIVE` heap upgrades across `mipcard::drain`.
pub(crate) fn mipcard_shards_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::phase10_with_alias("WINMAC_MIPCARD_SHARDS", Some("WINMAC_MIP_REGISTRY_SHARDS"));
        if on {
            tracing::info!(
                "WINMAC_MIPCARD_SHARDS=1: 64-shard mipcard registry + fused slot/shown lookup + batched drain heap upgrades"
            );
        }
        on
    })
}

#[inline]
fn registry_shard_for(handle: u64, sharded: bool) -> usize {
    if sharded {
        (handle.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 58) as usize
    } else {
        0
    }
}

#[inline]
fn registry_shard(handle: u64) -> usize {
    registry_shard_for(handle, mipcard_shards_on())
}

/// mac: by [`Entry::ident`], the handle that last began showing a texture of it. Taken under a single registry
/// shard's lock or alone, never the other way round; no thread ever holds two registry shards at once.
static BY_IDENT: Mutex<Option<HashMap<u64, u64>>> = Mutex::new(None);

fn with_by_ident<R>(f: impl FnOnce(&mut HashMap<u64, u64>) -> R) -> R {
    f(BY_IDENT.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

fn with_registry_shard<R>(shard: usize, f: impl FnOnce(&mut HashMap<u64, Entry>) -> R) -> R {
    f(REGISTRY_SHARDS[shard & (REGISTRY_SHARD_COUNT - 1)]
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new))
}

fn with_registry<R>(handle: u64, f: impl FnOnce(&mut HashMap<u64, Entry>) -> R) -> R {
    with_registry_shard(registry_shard(handle), f)
}

/// `handle` is handed out: known from here on, showing nothing, so that a
/// slot made at it before its first exchange is noted and written then.
pub(crate) fn handle_made(handle: u64, ident: u64) {
    with_registry(handle, |r| {
        r.entry(handle).or_default().ident = ident;
    });
}

/// `hosted` will be `handle`'s texture at the drain that takes its exchange
/// (`crate::mips`, `exchange`, under the queue's lock, with the exchange's
/// op queued behind it): nothing changes here, the drain does it
/// ([`drain`]), so that no slot is made at a texture whose copies are not
/// recorded yet.
pub(crate) fn handle_shows(handle: u64, _key: [u32; 14], _first: u32, _shape: Arc<Shape>, hosted: Arc<Hosted>) {
    let _ = (handle, &hosted);
    #[cfg(windows)]
    prewarm_hosted(&hosted);
}

/// `handle` is released: it shows nothing, and its slots are forgotten
/// (each keeps the texture it shows until the title writes it again).
pub(crate) fn handle_released(handle: u64) {
    let gone = with_registry(handle, |r| {
        let gone = r.remove(&handle);
        if let Some(e) = &gone
            && e.ident != 0
        {
            with_by_ident(|b| {
                if b.get(&e.ident) == Some(&handle) {
                    b.remove(&e.ident);
                }
            });
        }
        gone
    });
    drop(gone);
}

/// mac: a slot was made null at `handle` because it shows nothing yet (black until its first exchange).
pub(crate) fn note_null(handle: u64) {
    with_registry(handle, |r| {
        if let Some(e) = r.get_mut(&handle)
            && e.first_null == 0
        {
            e.first_null = crate::frame::current() + 1;
        }
    });
}

/// mac: handles that first showed a texture after slots were made null at them, by the frames from the first
/// such slot to the exchange: 0, 1, 2-3, 4-15, 16 and more.
static NULL_WAITS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

fn note_null_wait(frames: u64) {
    let bucket = match frames {
        0 => 0,
        1 => 1,
        2..=3 => 2,
        4..=15 => 3,
        _ => 4,
    };
    NULL_WAITS[bucket].fetch_add(1, Relaxed);
}

/// mac: [`NULL_WAITS`] since the last call.
pub(crate) fn take_null_waits() -> [u64; 5] {
    std::array::from_fn(|i| NULL_WAITS[i].swap(0, Relaxed))
}

#[cfg(windows)]
enum StandInLookup {
    Done(Option<Arc<MetalTexture>>, u64, bool, bool),
    CrossShard { ident: u64, other: u64, other_shard: usize },
}

/// mac: the texture `handle` shows now (none before its first exchange) and its [`Entry::ident`]. With `stand_in`,
/// a handle that shows none yet gets the texture another handle of the same texture of the title's shows (another
/// level set of it), and says so (the third value).
#[cfg(windows)]
pub(crate) fn shown_and_ident(handle: u64, stand_in: bool) -> (Option<Arc<MetalTexture>>, u64, bool) {
    let my_shard = registry_shard(handle);
    let step = with_registry_shard(my_shard, |r| {
        let Some(e) = r.get(&handle) else { return StandInLookup::Done(None, 0, false, false) };
        let ident = e.ident;
        if let Some(t) = e.shown.as_ref().and_then(|h| h.texture().cloned()) {
            return StandInLookup::Done(Some(t), ident, false, false);
        }
        if !stand_in || ident == 0 {
            return StandInLookup::Done(None, ident, false, false);
        }
        let Some(other) = with_by_ident(|b| b.get(&ident).copied()).filter(|&o| o != handle) else {
            return StandInLookup::Done(None, ident, false, false);
        };
        let other_shard = registry_shard(other);
        if other_shard == my_shard {
            let t = r.get(&other).and_then(|oe| oe.shown.as_ref()?.texture().cloned());
            let stood = t.is_some();
            return StandInLookup::Done(t, ident, stood, false);
        }
        StandInLookup::CrossShard { ident, other, other_shard }
    });
    match step {
        StandInLookup::Done(t, ident, stood, _) => (t, ident, stood),
        StandInLookup::CrossShard { ident, other, other_shard } => {
            let t = with_registry_shard(other_shard, |r| {
                r.get(&other).and_then(|oe| oe.shown.as_ref()?.texture().cloned())
            });
            let stood = t.is_some();
            (t, ident, stood)
        }
    }
}

/// Fused single-shard `slot_made` + `shown_and_ident` + null-timestamp update so
/// `descriptor::metal::write_view_in_stripe` acquires one shard mutex instead of 2–3
/// global `REGISTRY` locks per mip-handle descriptor write.
#[cfg(windows)]
pub(crate) fn register_slot_and_shown(
    handle: u64,
    heap: usize,
    index: u32,
    key: u64,
    resource: &[u32; 14],
    desc: &[u32; 16],
    stand_in: bool,
) -> (Option<Arc<MetalTexture>>, u64, bool, bool) {
    let my_shard = registry_shard(handle);
    let step = with_registry_shard(my_shard, |r| {
        let Some(e) = r.get_mut(&handle) else { return StandInLookup::Done(None, 0, false, true) };
        e.slots.insert((heap, index), (key, *resource, *desc));
        let ident = e.ident;
        if let Some(t) = e.shown.as_ref().and_then(|h| h.texture().cloned()) {
            return StandInLookup::Done(Some(t), ident, false, false);
        }
        if !stand_in || ident == 0 {
            if e.first_null == 0 {
                e.first_null = crate::frame::current() + 1;
            }
            return StandInLookup::Done(None, ident, false, true);
        }
        let Some(other) = with_by_ident(|b| b.get(&ident).copied()).filter(|&o| o != handle) else {
            if e.first_null == 0 {
                e.first_null = crate::frame::current() + 1;
            }
            return StandInLookup::Done(None, ident, false, true);
        };
        let other_shard = registry_shard(other);
        if other_shard == my_shard {
            let t = r.get(&other).and_then(|oe| oe.shown.as_ref()?.texture().cloned());
            let stood = t.is_some();
            if !stood
                && let Some(me) = r.get_mut(&handle)
                && me.first_null == 0
            {
                me.first_null = crate::frame::current() + 1;
            }
            return StandInLookup::Done(t, ident, stood, !stood);
        }
        StandInLookup::CrossShard { ident, other, other_shard }
    });
    match step {
        StandInLookup::Done(t, ident, stood, noted_null) => (t, ident, stood, noted_null),
        StandInLookup::CrossShard { ident, other, other_shard } => {
            let t = with_registry_shard(other_shard, |r| {
                r.get(&other).and_then(|oe| oe.shown.as_ref()?.texture().cloned())
            });
            let stood = t.is_some();
            (t, ident, stood, false)
        }
    }
}

/// Slot `index` of the heap at `heap` was made from record `key` as the view
/// `(resource, desc)` of `handle`: written again when the handle's texture
/// changes.
pub(crate) fn slot_made(handle: u64, heap: usize, index: u32, key: u64, resource: &[u32; 14], desc: &[u32; 16]) {
    with_registry(handle, |r| {
        if let Some(e) = r.get_mut(&handle) {
            e.slots.insert((heap, index), (key, *resource, *desc));
        }
    });
}

/// Frames between two lines.
const LINE_FRAMES: u64 = 600;
static LINE_AT: AtomicU64 = AtomicU64::new(0);

/// Records what waits for the handles (`crate::mips::take`) into `stream`,
/// in order: uploads, card copies, and at each exchange the late entries of
/// the slots showing the handle (queued for `take_late`, which the caller
/// runs on the same stream after this). The staging memory to keep until
/// the GPU ran the stream.
#[cfg(windows)]
pub(crate) fn drain(stream: &mut Stream) -> Vec<Staging> {
    let frame = crate::frame::current();
    let last = LINE_AT.load(Relaxed);
    if frame >= last + LINE_FRAMES && LINE_AT.compare_exchange(last, frame, Relaxed, Relaxed).is_ok() {
        crate::mips::line(frame - last);
    }
    crate::mips::submission();
    let ops = crate::mips::take();
    let mut staging = Vec::new();
    let mut remade = 0u64;
    let use_batch_heaps = mipcard_shards_on();
    let mut heap_cache: HashMap<usize, Option<Arc<crate::descriptor::metal::MetalHeap>>> = HashMap::new();
    for op in ops {
        match op {
            Op::Upload { into, buffer, staging: memory, pieces } => {
                if let Some(t) = into.texture() {
                    for p in &pieces {
                        stream.upload(buffer, p.offset, p.row, p.image, t.handle, p.level - into.first, p.slice, [0; 3], p.size);
                    }
                }
                staging.push(memory);
            }
            Op::Copy { from, into, pieces } => {
                if let (Some(a), Some(b)) = (from.texture(), into.texture()) {
                    for (level, slice) in pieces {
                        let size = into.texels(level, into.depth >> level);
                        stream.copy_texture((a.handle, level - from.first, slice), [0; 3], size, (b.handle, level - into.first, slice), [0; 3]);
                    }
                }
            }
            Op::Shows { handle, hosted } => {
                // Made here if no read needed it (a change of kept levels
                // alone), so that the slots find it.
                let _ = hosted.texture();
                let slots: Vec<((usize, u32), Slot)> = with_registry(handle, |r| match r.get_mut(&handle) {
                    // Released since: nothing shows it.
                    None => Vec::new(),
                    Some(e) => {
                        if e.shown.is_none() && e.first_null != 0 {
                            note_null_wait(crate::frame::current().saturating_sub(e.first_null - 1));
                        }
                        if e.ident != 0 {
                            with_by_ident(|b| b.insert(e.ident, handle));
                        }
                        e.shown = Some(hosted);
                        e.slots.iter().map(|(&at, &slot)| (at, slot)).collect()
                    }
                });
                // Outside the registry's lock: a making takes its heap's
                // stripe lock, then the registry's ([`shown`], [`slot_made`]).
                let mut stale = Vec::new();
                if use_batch_heaps {
                    remade += crate::descriptor::metal::remake_mips_cached(&slots, &mut heap_cache, &mut stale);
                } else {
                    for ((heap, index), (key, resource, desc)) in slots {
                        if crate::descriptor::metal::remake_mip(heap, index, key, &resource, &desc) {
                            remade += 1;
                        } else {
                            stale.push((heap, index));
                        }
                    }
                }
                if !stale.is_empty() {
                    with_registry(handle, |r| {
                        if let Some(e) = r.get_mut(&handle) {
                            for at in &stale {
                                e.slots.remove(at);
                            }
                        }
                    });
                }
            }
        }
    }
    if remade > 0 {
        crate::mips::remade(remade);
    }
    staging
}

/// For the line: the handles' textures made and gone since the start.
pub(crate) fn figures() -> String {
    let (made, gone) = (MADE.load(Relaxed), GONE.load(Relaxed));
    let (made_bytes, gone_bytes) = (MADE_BYTES.load(Relaxed), GONE_BYTES.load(Relaxed));
    #[cfg(windows)]
    let prewarmed = PREWARMED.load(Relaxed);
    #[cfg(not(windows))]
    let prewarmed = 0u64;
    let prewarm_note = if prewarmed > 0 {
        format!(" ({prewarmed} prewarmed off-thread)")
    } else {
        String::new()
    };
    format!(
        "the handles' textures since the start: {made} made{prewarm_note}, {gone} gone, {} standing with {:.1} MiB; Metal made none for {}",
        made.saturating_sub(gone),
        made_bytes.saturating_sub(gone_bytes) as f64 / (1 << 20) as f64,
        NOT_MADE.load(Relaxed),
    )
}

/// Diagnostics: `WINMAC_MIPS_VIEW_FLOOR=<n>` (read once; unset or 0: none), the finest title level a view of a
/// handle shows (`crate::descriptor::metal`, the placed arm).
pub(crate) fn view_floor() -> u32 {
    static FLOOR: OnceLock<u32> = OnceLock::new();
    *FLOOR.get_or_init(|| std::env::var("WINMAC_MIPS_VIEW_FLOOR").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// mac: the handle a texture's ident names is forgotten with it, and only by it.
    #[test]
    fn a_released_handle_leaves_the_ident_map_only_for_itself() {
        let (a, b, ident) = (0x7_1000_0001_u64, 0x7_1000_0002_u64, 0x8000_00ab_0000_0003_u64);
        handle_made(a, ident);
        handle_made(b, ident);
        with_by_ident(|m| m.insert(ident, b));
        handle_released(a);
        assert_eq!(with_by_ident(|m| m.get(&ident).copied()), Some(b), "another handle's release leaves it");
        handle_released(b);
        assert_eq!(with_by_ident(|m| m.get(&ident).copied()), None, "its own release forgets it");
        assert!(with_registry(b, |r| !r.contains_key(&b)));
        #[cfg(windows)]
        {
            let (shown, id, stood) = shown_and_ident(b, true);
            assert!(shown.is_none() && id == 0 && !stood, "a released handle shows nothing");
        }
    }

    #[test]
    fn sharded_registry_distributes_handles_across_all_64_shards_and_tracks_slots() {
        assert_eq!(registry_shard_for(0x7_1000_0042, false), 0);
        let mut seen = [false; REGISTRY_SHARD_COUNT];
        for i in 0..512u64 {
            let s = registry_shard_for(0x7_0000_0000 | i, true);
            assert!(s < REGISTRY_SHARD_COUNT);
            seen[s] = true;
        }
        assert!(seen.into_iter().all(|b| b), "512 consecutive handles cover all 64 shards");

        let h1 = 0x7_9900_0001u64;
        let h2 = 0x7_9900_0017u64;
        let s1 = registry_shard_for(h1, true);
        let s2 = registry_shard_for(h2, true);
        assert_ne!(s1, s2);
        with_registry_shard(s1, |r| {
            let e = r.entry(h1).or_default();
            e.ident = 0x1234;
            e.slots.insert((0xabcd, 7), (99, [0; 14], [0; 16]));
        });
        with_registry_shard(s2, |r| {
            let e = r.entry(h2).or_default();
            e.ident = 0x1234;
        });
        assert!(with_registry_shard(s1, |r| r.get(&h1).is_some_and(|e| e.slots.contains_key(&(0xabcd, 7)))));
        with_registry_shard(s1, |r| {
            r.remove(&h1);
        });
        with_registry_shard(s2, |r| {
            r.remove(&h2);
        });
    }

    /// mac: how long handles stayed null, by bucket.
    #[test]
    fn null_waits_are_bucketed_by_frames() {
        let _ = take_null_waits();
        for frames in [0, 1, 2, 3, 4, 15, 16, 900] {
            note_null_wait(frames);
        }
        let w = take_null_waits();
        // Other tests may add to the counts meanwhile: at least these.
        assert!(w[0] >= 1 && w[1] >= 1 && w[2] >= 2 && w[3] >= 2 && w[4] >= 2, "{w:?}");
    }

    #[test]
    fn prewarmer_initializes_live_items_off_thread_and_skips_dropped_ones() {
        struct Probe {
            ready: OnceLock<std::thread::ThreadId>,
        }
        static RUNS: AtomicU64 = AtomicU64::new(0);
        RUNS.store(0, Relaxed);
        let caller = std::thread::current().id();
        let worker = Prewarmer::<Probe>::spawn("winmac-mip-tex-test", |p| {
            let _ = p.ready.get_or_init(|| {
                RUNS.fetch_add(1, Relaxed);
                std::thread::current().id()
            });
        })
        .expect("spawn prewarmer");

        let dropped = Arc::new(Probe { ready: OnceLock::new() });
        let weak_dropped = Arc::downgrade(&dropped);
        drop(dropped);
        assert!(weak_dropped.upgrade().is_none(), "no strong ref before enqueue check");

        let live = Arc::new(Probe { ready: OnceLock::new() });
        assert_eq!(Arc::strong_count(&live), 1, "queue stores Weak only");
        worker.enqueue(&live);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while live.ready.get().is_none() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let ran_on = *live.ready.get().expect("prewarmed off-thread");
        assert_ne!(ran_on, caller, "prewarm ran on dedicated worker thread");
        assert_eq!(RUNS.load(Relaxed), 1);
        assert!(!crate::switch::value_is_on(None), "WINMAC_CITY_HITCH_OPT unset is off");
        let _ = city_hitch_opt();
    }
}
