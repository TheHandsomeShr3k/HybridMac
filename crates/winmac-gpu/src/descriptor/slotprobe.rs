//! mac: `WINMAC_SLOT_DIRECT` (`super::direct`), `WINMAC_KEY_FOLD` (`super::key_fold`) and `WINMAC_SHAPE_HINTS`
//! (`super::super::inline`) checked against the paths they replace and timed, outside the title (feature `slotprobe`,
//! in no build of the runtime; `examples/slotprobe.rs`). Needs the Metal bridge: it makes heaps and wraps memory of its
//! own, and submits nothing to the GPU.

use super::super::{VIEW_TAG, View, inline};
use super::{
    BUFFER_CACHE, BufferShard, CachedBufferView, Entry, FORCED_FOLD, FORGOTTEN_KEY, KeyMap, LATE, LATE_COUNT, LATE_SLOTS, Late, MetalHeap,
    SlotMap, USES, bulk, direct, run, write_entry, written,
};
use crate::metal::{gate, texture::MetalTexture};
use crate::object::This;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::time::Instant;
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};

/// Bytes of a title heap's slot.
const STEP: u64 = 32;
/// The title memory the views name: `BLOCKS` blocks, each a wrap of its own; those of [`held`] are wrapped.
const BLOCK: u64 = 2 << 20;
const BLOCKS: u64 = 64;

fn held(block: u64) -> bool {
    block < 40 || (44..60).contains(&block)
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn of<T: Copy>(&mut self, list: &[T]) -> T {
        list[self.below(list.len() as u64) as usize]
    }
}

/// Committed zeroed memory of ours that is never freed; below 1 TiB, as title memory is.
fn memory(bytes: u64) -> u64 {
    for base in [0x20_0000_0000u64, 0x28_0000_0000, 0x30_0000_0000, 0x40_0000_0000, 0] {
        // SAFETY: a fresh allocation.
        let at = unsafe { VirtualAlloc(base as *const _, bytes as usize, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as u64;
        if at != 0 && at + bytes < 1 << 40 {
            return at;
        }
    }
    panic!("no memory below 1 TiB");
}

/// A placed buffer view's resource and view descriptions, but for the address.
#[derive(Clone, Copy)]
struct Shape {
    unordered: bool,
    resource: [u32; 14],
    desc: [u32; 16],
    /// Bytes from the view's address to the end of what it shows, at most (to keep it inside a block).
    reach: u64,
}

/// `kind`: 0 raw, 1 structured, 2 typed.
fn shape(unordered: bool, kind: u32, format: u32, first: u64, count: u32, stride: u32, width: u64) -> Shape {
    let mut resource = [0u32; 14];
    (resource[0], resource[4], resource[5]) = (1, width as u32, (width >> 32) as u32);
    (resource[6], resource[7], resource[9], resource[11]) = (1, 1 | 1 << 16, 1, 1);
    let mut desc = [0u32; 16];
    (desc[0], desc[1]) = (format, 1);
    let at = if unordered {
        2
    } else {
        desc[2] = 0x1688;
        4
    };
    (desc[at], desc[at + 1], desc[at + 2]) = (first as u32, (first >> 32) as u32, count);
    desc[at + 3] = if kind == 1 { stride } else { 0 };
    desc[8] = u32::from(kind == 0);
    let element = match kind {
        0 => 4,
        1 => u64::from(stride),
        _ => 16,
    };
    Shape { unordered, resource, desc, reach: (first + u64::from(count)) * element }
}

impl Shape {
    fn at(&self, va: u64) -> View {
        let mut desc = self.desc;
        (desc[10], desc[11]) = (va as u32, (va >> 32) as u32);
        View::Placed(self.unordered, self.resource, desc)
    }
}

/// The formats a title's typed buffer views take here: float, unsigned and signed ones, one Metal has no texture
/// buffer for (three channels).
const TYPED: [u32; 10] = [2, 3, 6, 10, 16, 28, 41, 42, 43, 62];

/// The switches a run has on; none of them: [`OLD`].
#[derive(Clone, Copy, PartialEq)]
struct Side {
    direct: bool,
    fold: bool,
    hints: bool,
    /// `WINMAC_SLOT_RUN` (`super::run`): the heap's words side by side, the slot builders' lock in lanes, and the slots
    /// written by a [`run::Run`].
    run: bool,
    /// `WINMAC_FIND_KEPT` (`crate::metal::kept`).
    kept: bool,
    /// The lines of a stage's slots asked for first (`run::ahead`), as `WINMAC_SLOT_RUN` has it with the stages' plans.
    ahead: bool,
}

const OLD: Side = Side { direct: false, fold: false, hints: false, run: false, kept: false, ahead: false };

impl Side {
    /// `direct`, `fold`, `hints`, `run`, `kept`, `ahead`, any of them joined by `+`; `alle`: the first three; `alt`:
    /// none.
    fn named(name: &str) -> Result<Side, String> {
        let mut side = OLD;
        for part in name.split('+') {
            match part {
                "alt" => {}
                "direct" => side.direct = true,
                "fold" => side.fold = true,
                "hints" => side.hints = true,
                "run" => side.run = true,
                "kept" => side.kept = true,
                "ahead" => side.ahead = true,
                "alle" => (side.direct, side.fold, side.hints) = (true, true, true),
                _ => return Err(format!("{part}: not direct, fold, hints, run, kept, ahead, alle or alt")),
            }
        }
        if side.run && !side.direct {
            return Err("run needs direct".to_owned());
        }
        Ok(side)
    }

    /// Two sides as `from:to`; `to` alone against none of the switches.
    fn pair(name: &str) -> Result<[Side; 2], String> {
        match name.split_once(':') {
            Some((from, to)) => Ok([Side::named(from)?, Side::named(to)?]),
            None => Ok([OLD, Side::named(name)?]),
        }
    }

    /// The process's part of the switches: called while no thread writes slots.
    fn enter(self) {
        gate::force_spread(self.run);
    }

    /// A twin as the switches make it.
    fn heap(self, count: u32) -> Result<Arc<MetalHeap>, String> {
        with_side(self, || MetalHeap::new(false, count)).ok_or_else(|| "no Metal".to_owned())
    }

    /// Mirrors `slots` of the twin `heap` of the title heap at `title`, as a draw stage does whose tables name them;
    /// what depth textures and texback views they show, each once, in the order they are first told.
    fn sync(self, heap: &MetalHeap, title: u64, slots: &[(u32, u64)]) -> (Vec<(usize, bool)>, Vec<usize>) {
        let (depth, texback) = self.sync_all(heap, title, slots);
        let shown = |t: &Arc<MetalTexture>, unordered: bool| (Arc::as_ptr(t) as usize, unordered);
        (firsts(depth.iter().map(|(t, unordered)| shown(t, *unordered))), firsts(texback.iter().map(|&t| t as usize)))
    }

    #[allow(clippy::type_complexity)]
    fn sync_all(self, heap: &MetalHeap, title: u64, slots: &[(u32, u64)]) -> (Vec<(Arc<MetalTexture>, bool)>, Vec<This>) {
        if self.run {
            let mut depth = Vec::new();
            let offsets: Vec<u32> = slots.iter().map(|&(index, _)| index * STEP as u32).collect();
            let span = (title, title + u64::from(heap.count) * STEP, STEP, heap);
            if self.ahead {
                run::ahead(span, title, &offsets);
            }
            let mut run = run::Run::new(&mut depth);
            run.table(span, title, &offsets);
            let texback = run.finish();
            return (depth, texback);
        }
        // As `Recording::tables_walked`: unchanged slots as they are met, the changed ones after.
        let (mut depth, mut texback, mut dirty) = (Vec::new(), Vec::new(), Vec::new());
        for &(index, at) in slots {
            if heap.needs_mirror(index, at) {
                dirty.push((index, at));
            } else {
                depth.extend(heap.depth_at(index));
                texback.extend(heap.texback_at(index));
            }
        }
        heap.sync_indices(&mut dirty);
        for &(index, _) in &dirty {
            depth.extend(heap.depth_at(index));
            texback.extend(heap.texback_at(index));
        }
        (depth, texback)
    }
}

impl Side {
    /// [`Side::sync`] with `WINMAC_SLOT_LATE=1`: the slots of buffer views are left as they are, and counted.
    fn sync_late(self, heap: &MetalHeap, title: u64, slots: &[(u32, u64)]) -> (Vec<(usize, bool)>, Vec<usize>) {
        super::super::reports::pretend(title, heap.count);
        bulk::FORCED_LATE.set(Some(Late::On));
        let kept: Vec<(u32, u64)>;
        // (A `Run` asks itself; `Recording::tables_walked` asks slot by slot.)
        let slots = if self.run {
            slots
        } else {
            kept = slots.iter().copied().filter(|&(index, at)| !heap.left(Late::On, title, index, at)).collect();
            kept.as_slice()
        };
        let told = self.sync(heap, title, slots);
        bulk::FORCED_LATE.set(None);
        super::super::reports::pretend(0, 0);
        told
    }
}

/// The members of a list, each where it comes first.
fn firsts<T: PartialEq>(all: impl Iterator<Item = T>) -> Vec<T> {
    let mut list = Vec::new();
    for one in all {
        if !list.contains(&one) {
            list.push(one);
        }
    }
    list
}

thread_local! {
    /// The buffer cache of the side that is not [`OLD`]: each side finds what it kept itself.
    static ITS_CACHE: std::cell::RefCell<Option<BufferShard>> = const { std::cell::RefCell::new(None) };
}

/// Runs `f` with the switches of `side`, and with its own buffer cache.
fn with_side<R>(side: Side, f: impl FnOnce() -> R) -> R {
    let swap = || {
        if side != OLD {
            BUFFER_CACHE.with(|a| ITS_CACHE.with(|b| std::mem::swap(&mut *a.borrow_mut(), &mut *b.borrow_mut())));
        }
    };
    let before = (direct::FORCED.replace(Some(side.direct)), FORCED_FOLD.replace(Some(side.fold)), inline::FORCED_HINTS.replace(Some(side.hints)));
    let after = (run::FORCED.replace(Some(side.run)), crate::metal::kept::FORCED.replace(Some(side.kept)));
    swap();
    let r = f();
    swap();
    direct::FORCED.set(before.0);
    FORCED_FOLD.set(before.1);
    inline::FORCED_HINTS.set(before.2);
    run::FORCED.set(after.0);
    crate::metal::kept::FORCED.set(after.1);
    r
}

/// Views named with `WINMAC_SHAPE_HINTS` and without it, and the words compared.
static NAMED_TWICE: AtomicU64 = AtomicU64::new(0);

/// The words that name `view` whole; the same whether its shape was found through the hints or not.
fn whole_words(view: &View) -> [u32; 2] {
    let before = inline::FORCED_HINTS.get();
    let [plain, hinted] = [false, true].map(|on| {
        inline::FORCED_HINTS.set(Some(on));
        inline::words(view, true).expect("named whole")
    });
    inline::FORCED_HINTS.set(before);
    assert_eq!(plain, hinted, "other words with hints: {view:x?}");
    NAMED_TWICE.fetch_add(1, Ordering::Relaxed);
    plain
}

/// `view` as an entry of the view table.
fn table_words(view: View) -> [u32; 2] {
    let mut record = [0u32; 8];
    super::super::record_as(record.as_mut_ptr() as u64, view, crate::mac_switches::ViewInline::Off);
    [record[1], record[2]]
}

struct World {
    title: u64,
    raw: Vec<Shape>,
    odd: Vec<Shape>,
    typed: Vec<Shape>,
    textures: Vec<[u32; 2]>,
    nulls: Vec<[u32; 2]>,
    /// [`World::shown`].
    shown: std::sync::OnceLock<Vec<[[u32; 2]; 2]>>,
}

/// A view of a 64 by 64 texture the title placed at `va`, of its mip levels from `level` on.
fn texture_view(va: u64, level: u32) -> View {
    let mut resource = [0u32; 14];
    (resource[0], resource[4], resource[6]) = (3, 64, 64);
    (resource[7], resource[8], resource[9]) = (1 | 3 << 16, 28, 1);
    let mut desc = [0u32; 16];
    (desc[0], desc[1], desc[2], desc[4], desc[5]) = (28, 4, 0x1688, level, 3 - level);
    (desc[10], desc[11]) = (va as u32, (va >> 32) as u32);
    View::Placed(false, resource, desc)
}

impl World {
    /// Views of 1536 textures a frame shows again and again, each named whole and as an entry of the view table.
    fn shown(&self) -> &[[[u32; 2]; 2]] {
        const TEXTURES: u64 = 512;
        const EACH: u64 = 64 << 10;
        self.shown.get_or_init(|| {
            let at = memory(TEXTURES * EACH);
            for b in 0..TEXTURES * EACH / BLOCK {
                crate::metal::memory::wrap((at + b * BLOCK) as usize, BLOCK as usize);
            }
            (0..TEXTURES * 3).map(|k| (at + k / 3 * EACH, (k % 3) as u32)).map(|(va, level)| [whole_words(&texture_view(va, level)), table_words(texture_view(va, level))]).collect()
        })
    }

    fn new(rng: &mut Rng) -> World {
        let title = memory(BLOCKS * BLOCK);
        for b in (0..BLOCKS).filter(|&b| held(b)) {
            crate::metal::memory::wrap((title + b * BLOCK) as usize, BLOCK as usize);
        }
        let (mut raw, mut odd, mut typed) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..1500 {
            let stride = rng.of(&[4u32, 8, 12, 16, 20, 32, 48, 64, 80, 96, 112, 256]);
            let (kind, count) = (rng.below(2) as u32, 1 + rng.below(1500) as u32);
            let first = if rng.below(4) == 0 { rng.below(64) } else { 0 };
            let format = if kind == 0 { 39 } else { rng.of(&[0u32, 0, 0, 2, 41, 42, 43]) };
            raw.push(shape(rng.below(5) == 0, kind, format, first, count, stride, 1 << 24));
        }
        for _ in 0..300 {
            // Cut by the resource's width, starting past it, showing nothing, no buffer view of a buffer.
            let width = rng.of(&[0u64, 16, 100, 256, 1000, 4096, 1 << 33]);
            let first = rng.of(&[0u64, 1, 3, 64, 1 << 20]);
            let count = rng.of(&[0u32, 1, 7, 1024, 100_000]);
            let stride = rng.of(&[4u32, 12, 16, 100]);
            let mut s = shape(rng.below(2) == 0, rng.below(3) as u32, rng.of(&[0u32, 2, 6, 41, 42]), first, count, stride, width);
            if rng.below(6) == 0 {
                s.desc[1] = rng.of(&[0u32, 4]);
            }
            odd.push(s);
        }
        for _ in 0..300 {
            let first = if rng.below(4) == 0 { rng.below(8) } else { 0 };
            typed.push(shape(rng.below(4) == 0, 2, rng.of(&TYPED), first, 1 + rng.below(600) as u32, 0, 1 << 24));
        }
        // Small two-dimensional textures the title placed itself, each in a block of its own part.
        let mut textures = Vec::new();
        for k in 0..12u64 {
            let mut resource = [0u32; 14];
            (resource[0], resource[4], resource[6]) = (3, 64, 64);
            (resource[7], resource[8], resource[9]) = (1 | 1 << 16, 28, 1);
            let mut desc = [0u32; 16];
            (desc[0], desc[1], desc[2], desc[5]) = (28, 4, 0x1688, 1);
            let va = title + 39 * BLOCK + k * 0x2_0000;
            (desc[10], desc[11]) = (va as u32, (va >> 32) as u32);
            textures.push(whole_words(&View::Placed(false, resource, desc)));
        }
        // Depth textures, viewed as single floats.
        for k in 0..6u64 {
            let mut resource = [0u32; 14];
            (resource[0], resource[4], resource[6]) = (3, 64, 64);
            (resource[7], resource[8], resource[9], resource[12]) = (1 | 1 << 16, 39, 1, 2);
            let mut desc = [0u32; 16];
            (desc[0], desc[1], desc[2], desc[5]) = (41, 4, 0x1688, 1);
            let va = title + 38 * BLOCK + k * 0x2_0000;
            (desc[10], desc[11]) = (va as u32, (va >> 32) as u32);
            textures.push(whole_words(&View::Placed(false, resource, desc)));
        }
        let mut nulls = Vec::new();
        for (format, dimension) in [(28u32, 4u32), (2, 4), (41, 4), (42, 1), (0, 1), (28, 9), (28, 8), (28, 5)] {
            let mut desc = [0u32; 10];
            (desc[0], desc[1], desc[2]) = (format, dimension, 0x1688);
            nulls.push(table_words(View::Shader(0, Some(desc))));
            if dimension != 9 {
                let mut desc = [0u32; 10];
                (desc[0], desc[1]) = (format, dimension);
                nulls.push(table_words(View::Unordered(0, 0, Some(desc))));
            }
        }
        World { title, raw, odd, typed, textures, nulls, shown: Default::default() }
    }

    /// An address in a wrapped block from which `reach` bytes lie in it.
    fn inside(&self, rng: &mut Rng, reach: u64, align: u64) -> u64 {
        let block = loop {
            let b = rng.below(BLOCKS);
            if held(b) {
                break b;
            }
        };
        let room = BLOCK.saturating_sub(reach.min(BLOCK)).max(1);
        self.title + block * BLOCK + (rng.below(room) & !(align - 1))
    }

    /// An address near the end of a block, wrapped or not, the next one wrapped or not.
    fn edge(&self, rng: &mut Rng) -> u64 {
        let block = rng.of(&[3u64, 17, 38, 39, 40, 42, 43, 50, 59, 60]);
        self.title + block * BLOCK + BLOCK - 64 - (rng.below(4096) & !63)
    }

    /// Any record a title may write, with the odd ones often.
    fn any(&self, rng: &mut Rng) -> [u32; 3] {
        let words = match rng.below(100) {
            0..=17 => {
                let size = rng.of(&[16u32, 256, 256, 512, 1024, 4096, 16384, 65536]);
                whole_words(&View::Constant(self.inside(rng, u64::from(size), 256), size))
            }
            18..=19 => whole_words(&View::Constant(0, rng.of(&[0u32, 256, 4096]))),
            20 => whole_words(&View::Constant(self.inside(rng, 256, 256), 0)),
            21..=25 => whole_words(&View::Constant(self.edge(rng), rng.of(&[64u32, 4096, 65536]))),
            26..=54 => {
                let s = rng.of(&self.raw);
                whole_words(&s.at(self.inside(rng, s.reach, 4)))
            }
            55..=60 => {
                let s = rng.of(&self.odd);
                let va = if rng.below(12) == 0 { 0 } else { self.inside(rng, 4096, 4) };
                whole_words(&s.at(va))
            }
            61..=65 => {
                let s = rng.of(&self.raw);
                whole_words(&s.at(self.edge(rng)))
            }
            66..=74 => {
                let s = rng.of(&self.typed);
                let align = rng.of(&[4u64, 16, 256]);
                whole_words(&s.at(self.inside(rng, s.reach, align)))
            }
            75..=77 => {
                let s = rng.of(&self.typed);
                whole_words(&s.at(self.edge(rng)))
            }
            // Sizes no record names whole: entries of the view table.
            78..=83 => table_words(View::Constant(self.inside(rng, 1 << 17, 256), rng.of(&[16500u32, 20004, 70001]))),
            84..=88 => rng.of(&self.nulls),
            89..=91 => rng.of(&self.textures),
            _ => return rng.of(&[[0, 0, 0], [VIEW_TAG, 0, 0], [0x1234_5678, 9, 9]]),
        };
        [VIEW_TAG, words[0], words[1]]
    }
}

/// A title heap: `count` slots of records.
struct TitleHeap {
    at: u64,
}

impl TitleHeap {
    fn new(count: u32) -> TitleHeap {
        TitleHeap { at: memory(u64::from(count) * STEP) }
    }

    #[inline]
    fn write(&self, index: u32, record: [u32; 3]) -> (u32, u64) {
        let at = self.at + u64::from(index) * STEP;
        // SAFETY: inside the heap's memory.
        unsafe { (at as *mut [u32; 3]).write_unaligned(record) };
        (index, at)
    }
}

/// The slots of stripe `sid` that show a texture, and which.
fn textures(sid: usize, stripe: &SlotMap) -> BTreeSet<(u32, usize)> {
    stripe.shown(sid).into_iter().map(|(slot, t)| (slot, Arc::as_ptr(t) as usize)).collect()
}

/// The first difference between two twins of the same title heap.
fn differ(a: &MetalHeap, b: &MetalHeap) -> Option<String> {
    let words = |h: &MetalHeap, i: usize| -> ([u32; 4], u32) {
        // SAFETY: inside the tables, 16 and 4 bytes a slot.
        unsafe {
            (
                h.memory.as_ref().map_or([0; 4], |(_, m, _)| m.at.cast::<[u32; 4]>().add(i).read()),
                h.strides.as_ref().map_or(0, |s| s.at.cast::<u32>().add(i).read()),
            )
        }
    };
    for i in 0..a.count as usize {
        // SAFETY: inside the entries.
        let (x, y): (Entry, Entry) = unsafe { (a.entries.add(i).read(), b.entries.add(i).read()) };
        let key = a.keys[i].load(Ordering::Acquire);
        let mut why = Vec::new();
        if x != y {
            why.push(format!("entry {x:x?} {y:x?}"));
        }
        if words(a, i) != words(b, i) {
            why.push(format!("words and stride {:x?} {:x?}", words(a, i), words(b, i)));
        }
        for (name, p, q) in [
            ("key", &a.keys[i], &b.keys[i]),
            ("wrap", &a.slot_wraps[i], &b.slot_wraps[i]),
            ("null", &a.slot_nulls[i], &b.slot_nulls[i]),
            ("mip", &a.slot_mip_idents[i], &b.slot_mip_idents[i]),
        ] {
            let (p, q) = (p.load(Ordering::Acquire), q.load(Ordering::Acquire));
            if p != q {
                why.push(format!("{name} {p:#x} {q:#x}"));
            }
        }
        for (name, p, q) in [("tex", &a.tex_bits, &b.tex_bits), ("depth", &a.depth_bits, &b.depth_bits), ("texback", &a.texback_bits, &b.texback_bits), ("late", &a.late_bits, &b.late_bits)] {
            let (p, q) = (p[i >> 6].load(Ordering::Acquire) >> (i & 63) & 1, q[i >> 6].load(Ordering::Acquire) >> (i & 63) & 1);
            if p != q {
                why.push(format!("{name} bit {p} {q}"));
            }
        }
        let shadow = |h: &MetalHeap| h.slot_shadows.get(i).is_some_and(|s| s.load(Ordering::Acquire) != 0);
        if shadow(a) != shadow(b) {
            why.push(format!("shadow {} {}", shadow(a), shadow(b)));
        }
        if !why.is_empty() {
            let (n, g) = (key as u32, (key >> 32) as u32);
            return Some(format!("slot {i}, record kind {}, key {key:#x}: {}; view {:x?}", inline::kind(g), why.join("; "), inline::view_of(n, g)));
        }
    }
    for (sid, (p, q)) in a.slot_locks.iter().zip(b.slot_locks.iter()).enumerate() {
        let (p, q) = (textures(sid, &p.lock().unwrap()), textures(sid, &q.lock().unwrap()));
        if p != q {
            return Some(format!("stripe {sid}: other textures"));
        }
    }
    let uses = |h: &MetalHeap| -> BTreeSet<(u64, u32)> {
        let me = h as *const MetalHeap as usize;
        let mut set = BTreeSet::new();
        for shard in &USES {
            for (&wrap, list) in shard.lock().unwrap().iter().flatten() {
                set.extend(list.iter().filter(|&&(heap, _)| heap == me).map(|&(_, chunk)| (wrap, chunk)));
            }
        }
        set
    };
    if uses(a) != uses(b) {
        return Some("other wraps noted as used".to_owned());
    }
    let forgotten = |h: &MetalHeap| h.forgotten.lock().unwrap().iter().copied().collect::<BTreeSet<u32>>();
    (forgotten(a) != forgotten(b)).then(|| "other forgotten slots".to_owned())
}

/// Whether slot `index` is in a state the direct path leaves to the other: it shows a depth texture, a texback view, has
/// an entry the GPU has yet to write, shows a shadow.
fn states(h: &MetalHeap, index: u32) -> [bool; 4] {
    let (word, bit) = (index as usize >> 6, 1u64 << (index & 63));
    let on = |bits: &[AtomicU64]| bits[word].load(Ordering::Acquire) & bit != 0;
    let shadow = h.slot_shadows.get(index as usize).is_some_and(|s| s.load(Ordering::Acquire) != 0);
    [on(&h.depth_bits), on(&h.texback_bits), on(&h.late_bits), shadow]
}

/// Puts slot `index` of both twins into the first, second or third of these [`states`]. (Typed views at odd addresses
/// show shadows by themselves.)
fn put_state(twins: [&MetalHeap; 2], index: u32, state: u64, n: u64) {
    let (word, bit) = (index as usize >> 6, 1u64 << (index & 63));
    for h in twins {
        match state {
            0 => drop(h.depth_bits[word].fetch_or(bit, Ordering::AcqRel)),
            1 => drop(h.texback_bits[word].fetch_or(bit, Ordering::AcqRel)),
            _ => h.set(index, Entry { gpu: n << 8, view: n, metadata: n }, true, None),
        }
    }
}

/// Slot `index` of both twins, up to date, shows a texback view of title resource `resource`, or a depth texture
/// another slot shows.
fn mark(twins: [&MetalHeap; 2], index: u32, resource: usize) {
    let (word, bit) = (index as usize >> 6, 1u64 << (index & 63));
    let deep = twins[0].depth_slots.read().unwrap().values().next().map(|(t, _)| (t.clone(), resource & 32 != 0));
    for h in twins {
        match &deep {
            Some(deep) if resource & 16 != 0 => {
                h.depth_slots.write().unwrap().insert(index, deep.clone());
                h.depth_bits[word].fetch_or(bit, Ordering::AcqRel);
            }
            _ => {
                h.texback_slots.write().unwrap().insert(index, resource);
                h.texback_bits[word].fetch_or(bit, Ordering::AcqRel);
            }
        }
    }
}

/// What the GPU does with the twins' late entries: writes them in order; their slots take entries at once again.
fn write_late(twins: [&MetalHeap; 2]) {
    let late = std::mem::take(&mut *LATE.lock().unwrap());
    LATE_COUNT.fetch_sub(late.len() as u64, Ordering::Release);
    let mut slots = LATE_SLOTS.lock().unwrap();
    for &(heap, index, entry, _) in &late {
        let h = twins.into_iter().find(|&h| std::ptr::from_ref(h) as usize == heap);
        if let Some(h) = h {
            // SAFETY: inside the twin's entries.
            unsafe { write_entry(h.entries.add(index as usize), entry) };
        }
        written(&mut slots, heap, index, h);
    }
}

/// Whether the record at `at` is of a constant buffer view or of a plain buffer's.
fn of_buffer(at: u64) -> bool {
    // SAFETY: a slot of the title heap.
    let [tag, i, generation] = unsafe { (at as *const [u32; 3]).read_unaligned() };
    tag == VIEW_TAG
        && match inline::kind(generation) {
            inline::CONSTANT => true,
            inline::PLACED => direct::raw_of(inline::placed_parts(i, generation).0, i, generation).is_ok(),
            _ => false,
        }
}

/// The slots in order, each once, as runs `[first, last)`: what a submission takes of the reports.
fn runs(slots: &[(u32, u64)]) -> Vec<(u32, u32)> {
    let mut slots = slots.to_vec();
    slots.sort_unstable();
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for (index, _) in slots {
        match runs.last_mut() {
            Some((_, last)) if *last > index => {}
            Some((_, last)) if *last == index => *last += 1,
            _ => runs.push((index, index + 1)),
        }
    }
    runs
}

/// The same records into two twins, one with the switches of `side`, one with those of `base`: every word of theirs, and
/// what was pinned, compared. `bulk`: those of `side` with `WINMAC_SLOT_LATE=1` and `WINMAC_SLOT_BULK=1`, first the draw,
/// then the submission.
fn check(world: &World, rounds: usize, seed: u64, [base, side]: [Side; 2], bulk: bool) -> Result<(), String> {
    const COUNT: u32 = 12_000;
    let rng = &mut Rng(seed);
    let title = TitleHeap::new(COUNT);
    let (old, new) = (base.heap(COUNT)?, side.heap(COUNT)?);
    let (mut deep, mut back) = (0usize, 0usize);
    let left = std::cell::Cell::new(0usize);
    let mut recent: Vec<[u32; 3]> = Vec::new();
    let mut gone: Vec<u64> = Vec::new();
    let (mut slots_n, mut kinds, mut special) = (0usize, [0usize; 5], [0usize; 4]);
    // Slots marked as showing a depth texture or a texback view, whose record stays as it is for some rounds.
    let mut marked: std::collections::VecDeque<u32> = Default::default();
    for round in 0..rounds {
        let n = rng.of(&[1usize, 1, 2, 3, 7, 8, 8, 16, 40, 300]);
        let mut slots = Vec::new();
        let first = rng.below(u64::from(COUNT)) as u32;
        for k in 0..n as u32 {
            let index = if rng.below(8) == 0 { rng.below(u64::from(COUNT)) as u32 } else { (first + k) % COUNT };
            let record = if !recent.is_empty() && rng.below(100) < 55 { rng.of(&recent) } else { world.any(rng) };
            if recent.len() < 4000 {
                recent.push(record);
            } else {
                recent[rng.below(4000) as usize] = record;
            }
            kinds[if record[0] == VIEW_TAG && (record[1] | record[2]) != 0 { inline::kind(record[2]) as usize } else { 4 }] += 1;
            slots.push(title.write(index, record));
        }
        slots_n += n;
        if rng.below(2) == 0 {
            let ((index, at), state) = (slots[rng.below(n as u64) as usize], rng.below(3));
            // (No slot that shows a buffer view is in such a state, and a draw that leaves it does not ask; one whose record
            // was just written may be.)
            if !(bulk && of_buffer(at) && !new.needs_mirror(index, at)) {
                put_state([&old, &new], index, state, round as u64 + 1);
            }
        }
        for &(index, _) in &slots {
            special.iter_mut().zip(states(&new, index)).for_each(|(n, is)| *n += usize::from(is));
        }
        // A stage's tables name slots that did not change too, and some twice.
        let mut named = slots.clone();
        for _ in 0..rng.below(4) {
            let index = rng.below(u64::from(COUNT)) as u32;
            named.push((index, title.at + u64::from(index) * STEP));
        }
        named.push(slots[rng.below(n as u64) as usize]);
        for &index in &marked {
            if rng.below(3) == 0 {
                let at = rng.below(named.len() as u64 + 1) as usize;
                named.insert(at, (index, title.at + u64::from(index) * STEP));
            }
        }
        let run = |heap: &MetalHeap, which: Side| {
            which.enter();
            with_side(which, || {
                crate::metal::memory::collecting(|| {
                    if bulk && which == side {
                        let told = which.sync_late(heap, title.at, &named);
                        left.set(left.get() + named.iter().filter(|&&(index, at)| heap.needs_mirror(index, at)).count());
                        heap.bulk_ranges(&runs(&named), title.at, STEP);
                        return told;
                    }
                    which.sync(heap, title.at, &named)
                })
            })
        };
        // In turns first, so that neither path always finds what the other looked up.
        let (a, b) = if round % 2 == 0 {
            let a = run(&old, base);
            (a, run(&new, side))
        } else {
            let b = run(&new, side);
            (run(&old, base), b)
        };
        // (A submission pins nothing: the slots' wraps are noted as used, and a slot is null once its wrap goes.)
        if a.0 != b.0 {
            return Err(format!("round {round}: other depth textures or texback views, or in another order: {:x?} and {:x?}", a.0, b.0));
        }
        (deep, back) = (deep + a.0.0.len(), back + a.0.1.len());
        if !bulk && (a.1.handles() != b.1.handles() || a.1.had_miss != b.1.had_miss) {
            return Err(format!("round {round}: other pins: {:x?} {} and {:x?} {}", a.1.handles(), a.1.had_miss, b.1.handles(), b.1.had_miss));
        }
        drop((a, b));
        if rng.below(3) == 0
            && let (index, at) = slots[rng.below(n as u64) as usize]
            && !(bulk && of_buffer(at))
        {
            mark([&old, &new], index, (round + 1) << 4);
            marked.push_back(index);
            if marked.len() > 6 {
                marked.pop_front();
            }
        }
        if round % 41 == 40 {
            write_late([&old, &new]);
        }
        if round % 60 == 59 {
            // From here on the textures shown so far have their contents: their slots wait for no upload.
            crate::metal::texture::settle_untried();
        }
        if round % 97 == 96 {
            // A wrap goes; the slots that show it are null until it is back.
            let block = rng.of(&[1u64, 5, 17, 18, 30, 45, 50, 59]);
            if !gone.contains(&block) {
                crate::metal::memory::unwrap((world.title + block * BLOCK) as usize, BLOCK as usize);
                gone.push(block);
            }
        }
        if round % 97 == 48 && gone.len() > 2 {
            for block in gone.drain(..) {
                crate::metal::memory::wrap((world.title + block * BLOCK) as usize, BLOCK as usize);
            }
            with_side(base, || old.sync_forgotten(title.at, STEP));
            with_side(side, || new.sync_forgotten(title.at, STEP));
        }
        if (round % 251 == 250 || round + 1 == rounds)
            && let Some(why) = differ(&old, &new)
        {
            return Err(format!("round {round}: {why}"));
        }
    }
    for block in gone {
        crate::metal::memory::wrap((world.title + block * BLOCK) as usize, BLOCK as usize);
    }
    with_side(base, || old.sync_forgotten(title.at, STEP));
    with_side(side, || new.sync_forgotten(title.at, STEP));
    write_late([&old, &new]);
    if let Some(why) = differ(&old, &new) {
        return Err(format!("at the end: {why}"));
    }
    // The comparison sees a change of any one word.
    let i = (0..COUNT as usize).find(|&i| old.slot_wraps[i].load(Ordering::Acquire) != 0).ok_or("no buffer view left")?;
    let (words, stride) = (
        new.memory.as_ref().ok_or("no view addresses")?.1.at.cast::<u64>().wrapping_add(2 * i),
        new.strides.as_ref().ok_or("no strides")?.at.cast::<u32>().wrapping_add(i),
    );
    let entry = new.entries.wrapping_add(i).cast::<u64>();
    let mut seen = 0;
    for part in 0..11 {
        // SAFETY: inside the twin's tables; no other thread uses it.
        let flip = |on: u64| unsafe {
            match part {
                0..=2 => *entry.add(part) ^= on,
                3 | 4 => *words.add(part - 3) ^= on,
                5 => *stride ^= on as u32,
                6 => drop(new.keys[i].fetch_xor(on, Ordering::AcqRel)),
                7 => drop(new.slot_wraps[i].fetch_xor(on, Ordering::AcqRel)),
                8 => drop(new.slot_nulls[i].fetch_xor(on, Ordering::AcqRel)),
                9 => drop(new.slot_mip_idents[i].fetch_xor(on, Ordering::AcqRel)),
                _ => drop(new.tex_bits[i >> 6].fetch_xor(on << (i & 63), Ordering::AcqRel)),
            }
        };
        flip(1);
        seen += usize::from(differ(&old, &new).is_some());
        flip(1);
    }
    if seen != 11 || differ(&old, &new).is_some() {
        return Err(format!("the comparison sees {seen} of 11 changes"));
    }
    let n = direct::written();
    println!("neuer Pfad: {} Konstanten, {} Puffer im Eintrag, {} leere Konstanten, {} aus gemerkten Eintraegen, {} davon unter allen Zuordnungen gesucht; Gegenprobe: {seen} von 11 veraenderten Woertern erkannt", n[0], n[1], n[3], n[2], n[4]);
    let (written, textures) = ((0..COUNT as usize).filter(|&i| old.keys[i].load(Ordering::Acquire) != 0).count(), old.slot_locks.iter().enumerate().map(|(sid, s)| textures(sid, &s.lock().unwrap()).len()).sum::<usize>());
    let folds = |c: &std::cell::RefCell<Option<BufferShard>>| c.borrow().as_ref().map(|s| (s.entries_v2.len() + s.cold_v2.len(), s.entries_v2.hasher().fold));
    println!(
        "Pufferablage (Eintraege, Faltung): alter Weg {:x?}, neuer Weg {:x?}; {} Datensaetze mit und ohne Hinweise gleich benannt",
        BUFFER_CACHE.with(folds),
        ITS_CACHE.with(folds),
        NAMED_TWICE.load(Ordering::Relaxed)
    );
    println!("beschriebene Plaetze in Sonderzustaenden: {} mit Tiefenansicht, {} mit Rueckschreibansicht, {} mit spaetem Eintrag, {} mit Schattenkopie", special[0], special[1], special[2], special[3]);
    if !bulk && (deep < rounds / 20 || back < rounds / 20) {
        return Err(format!("too few depth textures ({deep}) or texback views ({back}) told to compare"));
    }
    if bulk {
        println!("vom Zeichnen liegen gelassen und von der Abgabe gemacht: {} Plaetze", left.get());
    }
    println!("von den Laeufen gemeldet, beide gleich und in gleicher Reihenfolge: {deep} Tiefentexturen, {back} Rueckschreibansichten");
    println!("gleich: {rounds} Runden, {slots_n} Plaetze (Tabelle {}, Konstanten {}, Puffer/Texturen im Eintrag {}, leer {}), am Ende {written} belegt, {textures} mit Textur", kinds[0], kinds[1], kinds[2], kinds[4]);
    Ok(())
}

/// Threads write slots with the switches of `side` while wraps go and come back; then every slot is what a fresh twin
/// has.
fn stress(world: &World, side: Side, seconds: f64, seed: u64) -> Result<(), String> {
    const THREADS: u32 = 6;
    const EACH: u32 = 4096;
    let title = TitleHeap::new(THREADS * EACH);
    side.enter();
    let heap = side.heap(THREADS * EACH)?;
    let stop = std::sync::atomic::AtomicBool::new(false);
    let (turns, moves) = (std::sync::atomic::AtomicU64::new(0), std::sync::atomic::AtomicU64::new(0));
    std::thread::scope(|s| {
        for t in 0..THREADS {
            let (heap, title, stop, turns) = (&heap, &title, &stop, &turns);
            s.spawn(move || {
                let rng = &mut Rng(seed ^ u64::from(t) << 40);
                let mut recent: Vec<[u32; 3]> = (0..2000).map(|_| world.any(rng)).collect();
                with_side(side, || {
                    while !stop.load(Ordering::Relaxed) {
                        let n = 1 + rng.below(16) as u32;
                        let first = rng.below(u64::from(EACH - n)) as u32;
                        let slots: Vec<(u32, u64)> = (first..first + n)
                            .map(|k| {
                                let record = if rng.below(10) < 7 { rng.of(&recent) } else { world.any(rng) };
                                recent[rng.below(2000) as usize] = record;
                                title.write(t * EACH + k, record)
                            })
                            .collect();
                        drop(crate::metal::memory::collecting(|| side.sync(heap, title.at, &slots)));
                        turns.fetch_add(1, Ordering::Relaxed);
                    }
                });
            });
        }
        let rng = &mut Rng(seed ^ 0xffff);
        let begin = Instant::now();
        while begin.elapsed().as_secs_f64() < seconds {
            let at = (world.title + rng.of(&[1u64, 5, 17, 18, 30, 45, 50, 59]) * BLOCK) as usize;
            crate::metal::memory::unwrap(at, BLOCK as usize);
            crate::metal::memory::wrap(at, BLOCK as usize);
            moves.fetch_add(1, Ordering::Relaxed);
            with_side(side, || heap.sync_forgotten(title.at, STEP));
        }
        stop.store(true, Ordering::Relaxed);
    });
    let settle = |h: &MetalHeap, side: Side| {
        with_side(side, || {
            h.sync_ranges(&[(0, THREADS * EACH)], title.at, STEP);
            h.forgotten_epoch.store(u64::MAX, Ordering::Release);
            h.sync_forgotten(title.at, STEP);
        });
    };
    settle(&heap, side);
    let fresh = OLD.heap(THREADS * EACH)?;
    settle(&fresh, OLD);
    let left = heap.keys.iter().filter(|k| k.load(Ordering::Acquire) == FORGOTTEN_KEY).count();
    let mut wrong = Vec::new();
    for i in 0..heap.count as usize {
        // SAFETY: inside the entries and tables.
        let (a, b, p, q) = unsafe {
            let words = |h: &MetalHeap| h.memory.as_ref().map(|(_, m, _)| m.at.cast::<[u32; 4]>().add(i).read());
            (heap.entries.add(i).read(), fresh.entries.add(i).read(), words(&heap), words(&fresh))
        };
        let same = |x: &Entry, y: &Entry| x.gpu == y.gpu && x.metadata == y.metadata && x.view == y.view;
        if !same(&a, &b) || p != q || heap.keys[i].load(Ordering::Acquire) != fresh.keys[i].load(Ordering::Acquire) || heap.slot_wraps[i].load(Ordering::Acquire) != fresh.slot_wraps[i].load(Ordering::Acquire) {
            let key = fresh.keys[i].load(Ordering::Acquire);
            wrong.push(format!("slot {i}: {a:x?} {b:x?}, keys {:#x} {key:#x}, wraps {:#x} {:#x}, {:x?}", heap.keys[i].load(Ordering::Acquire), heap.slot_wraps[i].load(Ordering::Acquire), fresh.slot_wraps[i].load(Ordering::Acquire), inline::view_of(key as u32, (key >> 32) as u32)));
        }
    }
    println!(
        "Belastung {}: {} Pakete von {THREADS} Faeden, {} mal eine Zuordnung weg und wieder da, {} Plaetze am Ende, {left} noch vergessen, {} anders als frisch gebaut",
        if side == OLD { "alt" } else { "neu" },
        turns.load(Ordering::Relaxed),
        moves.load(Ordering::Relaxed),
        heap.count,
        wrong.len()
    );
    if wrong.is_empty() { Ok(()) } else { Err(wrong[..wrong.len().min(5)].join("\n")) }
}

/// What a timed run writes.
#[derive(Clone, Copy, PartialEq)]
enum Mix {
    Constant,
    RawKept,
    RawNew,
    TypedKept,
    TableKept,
    /// The slots of a frame at the orange house (log of S8-05): 23 % constant, 2 % null constant, 58 % buffer views
    /// seen before, 17 % new ones; `typed` percent of the buffer views typed, 5 % table entries.
    Frame { typed: u64 },
    /// Textures, their views named whole and by the view table.
    Placed,
    Listed,
    /// The slots of a frame at the orange house (log of S24): 18 % constant, 2 % null constant, 42 % buffer views named
    /// whole, 15 % with a format, 2 % entries of the view table, 16 % textures (three in four named whole), 5 % null
    /// textures.
    House,
    /// The buffer slots of that frame (log of S24-01, a frame: 13,248 constant, 1,215 null constant, 29,262 placed in a
    /// wrap the thread held, 12,143 from a kept entry: in one it did not).
    Buffers,
}

/// Where a timed run makes the slots.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// Table by table, as a draw does.
    Tables,
    /// All of a round at once, as a submission does.
    Ranges,
    /// The same with [`MetalHeap::bulk`].
    Bulk,
    /// Table by table, only asked whether the submission makes them ([`MetalHeap::waits`]).
    Asked,
}

const MIXES: [(&str, Mix); 10] = [
    ("Bild S24 (oranges Haus)", Mix::House),
    ("Textur, benannt", Mix::Placed),
    ("Textur, Tabelle", Mix::Listed),
    ("Konstanten", Mix::Constant),
    ("Puffer, bekannt", Mix::RawKept),
    ("Puffer, neu", Mix::RawNew),
    ("Puffer mit Format, bekannt", Mix::TypedKept),
    ("Tabelleneintrag, bekannt", Mix::TableKept),
    ("Bildmischung, 10 % mit Format", Mix::Frame { typed: 10 }),
    ("Bildmischung, 40 % mit Format", Mix::Frame { typed: 40 }),
];

/// The records a thread writes again and again.
struct Kept {
    raw: Vec<[u32; 3]>,
    typed: Vec<[u32; 3]>,
    table: Vec<[u32; 3]>,
    /// Raw views in any block that is wrapped.
    far: Vec<[u32; 3]>,
    /// The blocks most views lie in (a thread's wrap cache holds 16).
    blocks: [u64; 12],
}

impl Kept {
    fn new(world: &World, rng: &mut Rng) -> Kept {
        let blocks = std::array::from_fn(|_| rng.below(39));
        let mut kept = Kept { raw: Vec::new(), typed: Vec::new(), table: Vec::new(), far: Vec::new(), blocks };
        for _ in 0..3000 {
            let s = rng.of(&world.raw);
            let [i, g] = whole_words(&s.at(world.inside(rng, s.reach, 16)));
            kept.far.push([VIEW_TAG, i, g]);
        }
        for _ in 0..6000 {
            let r = kept.raw_at(world, rng);
            kept.raw.push(r);
        }
        for _ in 0..2000 {
            let s = rng.of(&world.typed);
            let va = kept.va(world, rng, s.reach, 256);
            let [i, g] = whole_words(&s.at(va));
            kept.typed.push([VIEW_TAG, i, g]);
        }
        for _ in 0..300 {
            let va = kept.va(world, rng, 1 << 17, 256);
            let [i, g] = table_words(View::Constant(va, rng.of(&[16500u32, 20004, 70001])));
            kept.table.push([VIEW_TAG, i, g]);
        }
        kept
    }

    fn va(&self, world: &World, rng: &mut Rng, reach: u64, align: u64) -> u64 {
        let room = BLOCK.saturating_sub(reach.min(BLOCK - 1)).max(1);
        world.title + rng.of(&self.blocks) * BLOCK + (rng.below(room) & !(align - 1))
    }

    fn raw_at(&self, world: &World, rng: &mut Rng) -> [u32; 3] {
        let s = rng.of(&world.raw);
        let [i, g] = whole_words(&s.at(self.va(world, rng, s.reach, 16)));
        [VIEW_TAG, i, g]
    }

    fn record(&self, world: &World, rng: &mut Rng, mix: Mix) -> [u32; 3] {
        match mix {
            Mix::Constant => {
                let size = rng.of(&[256u32, 256, 512, 1024, 4096]);
                let [i, g] = whole_words(&View::Constant(self.va(world, rng, u64::from(size), 256), size));
                [VIEW_TAG, i, g]
            }
            Mix::RawKept => rng.of(&self.raw),
            Mix::Buffers => match rng.below(1000) {
                0..=236 => self.record(world, rng, Mix::Constant),
                237..=258 => {
                    let [i, g] = whole_words(&View::Constant(0, 0));
                    [VIEW_TAG, i, g]
                }
                259..=782 => rng.of(&self.raw),
                _ => rng.of(&self.far),
            },
            Mix::RawNew => self.raw_at(world, rng),
            Mix::TypedKept => rng.of(&self.typed),
            Mix::TableKept => rng.of(&self.table),
            Mix::Placed | Mix::Listed => {
                let [whole, listed] = rng.of(world.shown());
                let [i, g] = if mix == Mix::Placed { whole } else { listed };
                [VIEW_TAG, i, g]
            }
            Mix::House => match rng.below(100) {
                0..=17 => self.record(world, rng, Mix::Constant),
                18..=19 => {
                    let [i, g] = whole_words(&View::Constant(0, 0));
                    [VIEW_TAG, i, g]
                }
                20..=54 => rng.of(&self.raw),
                55..=61 => self.raw_at(world, rng),
                62..=76 => rng.of(&self.typed),
                77..=78 => rng.of(&self.table),
                79..=90 => self.record(world, rng, Mix::Placed),
                91..=94 => self.record(world, rng, Mix::Listed),
                _ => {
                    let [i, g] = world.nulls[0];
                    [VIEW_TAG, i, g]
                }
            },
            Mix::Frame { typed } => match rng.below(100) {
                0..=22 => self.record(world, rng, Mix::Constant),
                23..=24 => {
                    let [i, g] = whole_words(&View::Constant(0, 0));
                    [VIEW_TAG, i, g]
                }
                25..=82 => match rng.below(100) {
                    n if n < typed => rng.of(&self.typed),
                    n if n >= 95 => rng.of(&self.table),
                    _ => rng.of(&self.raw),
                },
                _ => self.raw_at(world, rng),
            },
        }
    }
}

/// What a timed run took, a slot written.
#[derive(Clone, Copy)]
struct Took {
    /// Thread nanoseconds, the median of the rounds and the best round.
    median: f64,
    best: f64,
}

impl Side {
    /// A draw stage whose tables name the slots from `first` on, `count` of them: each looked at, and mirrored where its
    /// record changed, as `Recording::tables_walked` does or `Recording::tables_into`. How many were written.
    #[inline]
    fn stage(self, heap: &MetalHeap, title: u64, first: u32, count: u32, depth: &mut Vec<(Arc<MetalTexture>, bool)>) -> usize {
        const OFFSETS: [u32; 32] = {
            let mut offsets = [0; 32];
            let mut k = 0;
            while k < 32 {
                offsets[k] = k as u32 * STEP as u32;
                k += 1;
            }
            offsets
        };
        let handle = title + u64::from(first) * STEP;
        if self.run {
            let span = (title, title + u64::from(heap.count) * STEP, STEP, heap);
            if self.ahead {
                run::ahead(span, handle, &OFFSETS[..count as usize]);
            }
            let mut run = run::Run::new(depth);
            run.table(span, handle, &OFFSETS[..count as usize]);
            let changed = run.changed() as usize;
            drop(run.finish());
            return changed;
        }
        let mut dirty = [(0u32, 0u64); 32];
        let mut n = 0;
        for offset in &OFFSETS[..count as usize] {
            let at = handle + u64::from(*offset);
            let index = ((at - title) / STEP) as u32;
            if heap.needs_mirror(index, at) {
                dirty[n] = (index, at);
                n += 1;
            } else {
                depth.extend(heap.depth_at(index));
                std::hint::black_box(heap.texback_at(index));
            }
        }
        if n > 0 {
            heap.sync_indices(&mut dirty[..n]);
            for &(index, _) in &dirty[..n] {
                depth.extend(heap.depth_at(index));
                std::hint::black_box(heap.texback_at(index));
            }
        }
        n
    }
}

/// `threads` threads writing tables of eight slots of `mix`, a path; `run` makes the records of this run its own.
#[allow(clippy::too_many_arguments)]
fn time(world: &World, heap: &MetalHeap, title: &TitleHeap, side: Side, mix: Mix, threads: u32, rounds: usize, run: u64, way: Way) -> Took {
    const TABLES: u32 = 1024;
    const TABLE: u32 = 8;
    let span = heap.count / threads / (TABLES * TABLE) * (TABLES * TABLE);
    side.enter();
    // The wraps' uses, kept under the hashes of the side that comes first.
    for shard in &USES {
        *shard.lock().unwrap() = None;
    }
    // Nanoseconds and slots of each round.
    let (gate, times) = (Barrier::new(threads as usize), Mutex::new(vec![(0f64, 0usize); rounds]));
    std::thread::scope(|s| {
        for t in 0..threads {
            let (gate, times) = (&gate, &times);
            s.spawn(move || {
                let rng = &mut Rng(run << 20 ^ u64::from(t) << 8);
                let kept = Kept::new(world, rng);
                with_side(side, || {
                    let warm = 8;
                    for round in 0..rounds + warm {
                        let base = t * span + (round as u32 * TABLES * TABLE) % span.max(1);
                        // The title's writes, not timed.
                        for k in 0..TABLES * TABLE {
                            title.write(base + k, kept.record(world, rng, mix));
                        }
                        if t == 0 && round <= warm {
                            crate::metal::texture::settle_untried();
                        }
                        gate.wait();
                        if way != Way::Tables {
                            let begin = Instant::now();
                            let all = (base, base + TABLES * TABLE);
                            let written = match way {
                                Way::Asked => (0..TABLES * TABLE).filter(|k| heap.waits(title.at + u64::from(base + k) * STEP)).count(),
                                Way::Bulk => {
                                    heap.bulk_ranges(&[all], title.at, STEP);
                                    (TABLES * TABLE) as usize
                                }
                                _ => {
                                    heap.sync_ranges(&[all], title.at, STEP);
                                    (TABLES * TABLE) as usize
                                }
                            };
                            let took = begin.elapsed().as_nanos() as f64;
                            if round >= warm {
                                let at = &mut times.lock().unwrap()[round - warm];
                                (at.0, at.1) = (at.0 + took, at.1 + written);
                            }
                            continue;
                        }
                        let begin = Instant::now();
                        let mut depth = Vec::new();
                        let (written, pins) = crate::metal::memory::collecting(|| {
                            (0..TABLES).map(|table| side.stage(heap, title.at, base + table * TABLE, TABLE, &mut depth)).sum::<usize>()
                        });
                        let took = begin.elapsed().as_nanos() as f64;
                        drop(pins);
                        if round >= warm {
                            let at = &mut times.lock().unwrap()[round - warm];
                            (at.0, at.1) = (at.0 + took, at.1 + written);
                        }
                    }
                });
            });
        }
    });
    let each = times.into_inner().unwrap();
    let slots: usize = each.iter().map(|e| e.1).sum();
    let all = rounds * (threads * TABLES * TABLE) as usize;
    assert!(slots * 10 >= all * 9, "only {slots} of {all} slots had to be written");
    let mut each: Vec<f64> = each.into_iter().map(|(ns, n)| ns / n.max(1) as f64).collect();
    each.sort_by(f64::total_cmp);
    Took { median: each[each.len() / 2], best: each[0] }
}

/// What [`whole`] does with the slots written.
#[derive(Clone, Copy, Default)]
struct Steps {
    /// Draws name them: made there, or the slots of buffer views passed by.
    draws: Option<Late>,
    /// The list that closes makes what was told of (`WINMAC_SLOT_LATE=close`).
    closes: bool,
    /// A submission looks at what was told of: slot by slot, or in one pass.
    submits: Option<bulk::Bulk>,
}

/// The way of `rounds` times 1,024 tables of eight slots of `mix`, on one thread, from the title's stores, which tell of
/// them, to the submission that needs them. For an observer outside, who takes off what the stores alone cost.
fn whole(world: &World, heap: &MetalHeap, title: &TitleHeap, side: Side, mix: Mix, rounds: usize, run: u64, steps: Steps) {
    use super::super::reports;
    const TABLES: u32 = 1024;
    const TABLE: u32 = 8;
    side.enter();
    for shard in &USES {
        *shard.lock().unwrap() = None;
    }
    let rng = &mut Rng(run << 20);
    let kept = Kept::new(world, rng);
    bulk::FORCED_LATE.set(steps.draws);
    let (mut depth, passes) = (Vec::new(), steps.draws.is_some_and(Late::passes));
    // The runs of slots told of, as a submission or a list that closes looks at them.
    let made = |runs: &[(u32, u32)], one_pass: bool| {
        let ranges: Vec<(u32, u32)> = runs.iter().map(|&(first, n)| (first, first + n)).collect();
        if one_pass { heap.bulk_ranges(&ranges, title.at, STEP) } else { heap.sync_ranges_each(&ranges, title.at, STEP) }
    };
    with_side(side, || {
        for round in 0..rounds {
            let base = (round as u32 * TABLES * TABLE) % (heap.count / (TABLES * TABLE) * (TABLES * TABLE));
            for k in base..base + TABLES * TABLE {
                title.write(k, kept.record(world, rng, mix));
                reports::tell(k);
            }
            if round == 0 {
                crate::metal::texture::settle_untried();
            }
            if steps.draws.is_some() {
                drop(crate::metal::memory::collecting(|| {
                    for table in 0..TABLES {
                        side.stage(heap, title.at, base + table * TABLE, TABLE, &mut depth);
                    }
                }));
                depth.clear();
            }
            let unmade = || (base..base + TABLES * TABLE).filter(|&k| heap.needs_mirror(k, title.at + u64::from(k) * STEP)).count() as u32;
            if round == 0 && steps.draws.is_some() && (!passes || mix != Mix::House) {
                assert!(if passes { unmade() > TABLES * TABLE / 10 * 9 } else { unmade() == 0 }, "draws left {} slots", unmade());
            }
            if steps.closes {
                let runs = reports::early(title.at);
                made(&runs, true);
                reports::made_early(title.at, &runs, |index| !heap.needs_mirror(index, title.at + u64::from(index) * STEP));
            }
            if let Some(how) = steps.submits {
                made(&reports::take(title.at), how == bulk::Bulk::On);
                assert!(round > 0 || unmade() == 0, "a submission left {} slots", unmade());
            }
        }
    });
    bulk::FORCED_LATE.set(None);
}

/// `keys`: [`KeyMap`] without and with the fold, by how the views' addresses are spread: the same answers, and how long.
fn keys(rounds: usize) {
    // As many entries as a generation of the buffer cache holds in the title.
    const ENTRIES: usize = 14_336;
    println!("{ENTRIES} Eintraege, je Runde 57344 Anfragen, davon ein Fuenftel nach Fehlendem; ns je Anfrage, Median von {rounds} Runden");
    for (name, align, span) in [
        ("16 B Raster, 4 GiB", 16u64, 1u64 << 32),
        ("256 B Raster, 4 GiB", 256, 1 << 32),
        ("4 KiB Raster, 4 GiB", 4096, 1 << 32),
        ("16 KiB Raster, 4 GiB", 16_384, 1 << 32),
        ("64 KiB Raster, 8 GiB", 65_536, 1 << 33),
        ("24 Formate, 4 KiB Abstand", 0, 0),
    ] {
        let rng = &mut Rng(align + 77);
        let key = |rng: &mut Rng, n: u64| {
            let (shape, address) = if span == 0 { (n % 24, 0xd_0000_0000 + n / 24 * 4096) } else { (rng.below(1500), 0xd_0000_0000 + (rng.below(span) & !(align - 1))) };
            u64::from(inline::PLACED) << 62 | shape << 40 | address
        };
        let mut all: Vec<u64> = (0..ENTRIES as u64 * 2).map(|n| key(rng, n)).collect();
        all.sort_unstable();
        all.dedup();
        for k in (1..all.len()).rev() {
            all.swap(k, rng.below(k as u64 + 1) as usize);
        }
        let there = &all[..ENTRIES.min(all.len() * 4 / 5)];
        let view = |k: u64| CachedBufferView {
            entry: Entry { gpu: k, view: 0, metadata: 0 },
            words: [0; 4],
            stride_val: 0,
            null_view: 0,
            handle: k,
            named: (0, 0),
            wrap_id: 1,
            forgot_at: 0,
        };
        let maps = [0, u64::MAX].map(|fold| {
            let mut map: KeyMap<CachedBufferView> = KeyMap::with_hasher(super::KeyBuild { fold });
            for &k in there {
                map.insert(k, view(k));
            }
            map
        });
        let asked: Vec<u64> = (0..ENTRIES * 4)
            .map(|_| if rng.below(5) == 0 { all[there.len() + rng.below((all.len() - there.len()) as u64) as usize] } else { rng.of(there) })
            .collect();
        let [plain, folded] = &maps;
        assert!(asked.iter().all(|k| plain.get(k).map(|v| v.entry.gpu) == folded.get(k).map(|v| v.entry.gpu)), "other answers");
        let mut took = [Vec::new(), Vec::new()];
        for round in 0..rounds * 2 {
            let which = usize::from(round % 4 == 1 || round % 4 == 2);
            let begin = Instant::now();
            let found = asked.iter().filter(|&k| maps[which].get(k).is_some_and(|v| v.entry.gpu == *k)).count();
            took[which].push(begin.elapsed().as_nanos() as f64 / asked.len() as f64);
            assert!(std::hint::black_box(found) > 0);
        }
        let [a, b] = took.map(|mut t| {
            t.sort_by(f64::total_cmp);
            t[t.len() / 2]
        });
        println!("{name:<28} ohne {a:7.1}   mit {b:7.1}");
    }
}

/// `shapes`: naming placed views whole, without and with the hints: the same words ([`whole_words`]), and how long.
fn shapes(threads: usize, rounds: usize) {
    println!("{threads} Faeden, ns je benannter Ansicht (Fadenzeit), Median von {rounds} Runden zu 65536 Ansichten");
    for count in [1usize, 8, 32, 256, 2048, 8192, 16_384, 32_768] {
        let rng = &mut Rng(count as u64);
        let views: Vec<View> = (0..count as u32)
            .map(|n| shape(n % 5 == 0, 1, 0, u64::from(n % 7), 1 + n / 7, [4, 16, 48, 64][n as usize % 4], 1 << 24).at(0xd_0000_0000 + (rng.below(1 << 30) & !15)))
            .collect();
        let named: Vec<[u32; 2]> = views.iter().map(whole_words).collect();
        let took = [Mutex::new(Vec::new()), Mutex::new(Vec::new())];
        let gate = Barrier::new(threads);
        std::thread::scope(|s| {
            for t in 0..threads {
                let (views, named, took, gate) = (&views, &named, &took, &gate);
                s.spawn(move || {
                    let rng = &mut Rng(t as u64 + 99);
                    let order: Vec<u32> = (0..65_536).map(|_| rng.below(count as u64) as u32).collect();
                    for round in 0..rounds * 2 {
                        let which = usize::from(round % 4 == 1 || round % 4 == 2);
                        inline::FORCED_HINTS.set(Some(which == 1));
                        gate.wait();
                        let begin = Instant::now();
                        let wrong = order.iter().filter(|&&k| inline::words(&views[k as usize], true) != Some(named[k as usize])).count();
                        let ns = begin.elapsed().as_nanos() as f64 / order.len() as f64;
                        assert_eq!(wrong, 0, "other words");
                        took[which].lock().unwrap().push(ns);
                    }
                });
            }
        });
        let [a, b] = took.map(|t| {
            let mut t = t.into_inner().unwrap();
            t.sort_by(f64::total_cmp);
            t[t.len() / 2]
        });
        println!("{count:>6} verschiedene Formen   ohne {a:6.1}   mit {b:6.1}");
    }
}

/// `check [rounds] [seed] [switches]`, `stress [seconds] [seed] [switches]`, `time [threads] [rounds] [slots] [switches]`,
/// `count [rounds] [switches]`, `keys [rounds]`, `shapes [threads] [rounds]`; the switches as [`Side::pair`] takes them.
pub fn run(args: &[String]) -> Result<(), String> {
    if crate::metal::metal().is_none() {
        return Err("no Metal bridge".to_owned());
    }
    let number = |i: usize, or: f64| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(or);
    let side = |i: usize| Side::pair(args.get(i).map_or("direct", String::as_str));
    let world = World::new(&mut Rng(1));
    match args.first().map(String::as_str) {
        Some("check") => check(&world, number(1, 20_000.0) as usize, number(2, 5.0) as u64, side(3)?, false),
        // `bulk check [rounds] [seed] [switches]`; `bulk time [threads] [rounds] [slots] [switches]`: a frame's buffer slots table by table
        // on so many threads (as recorded, with the switches), and at once on one and on four (as submitted), the function
        // as it was and the one pass.
        Some("bulk") if args.get(1).map(String::as_str) == Some("check") => {
            check(&world, number(2, 4000.0) as usize, number(3, 5.0) as u64, side(4)?, true)
        }
        // `bulk count [rounds] [switches]`: the parts of the way and the whole of it ([`whole`]), for an observer outside
        // (as `count`; one thread).
        Some("bulk") if args.get(1).map(String::as_str) == Some("count") => {
            let (rounds, count) = (number(2, 30.0) as usize, 1_179_648);
            let side = Side::named(args.get(3).map_or("alle+run+kept+ahead", String::as_str))?;
            if !side.run {
                return Err("bulk count needs run".to_owned());
            }
            let title = TitleHeap::new(count);
            side.enter();
            let heap = side.heap(count)?;
            if !super::super::reports::adopt_for_probe(title.at, count) {
                return Err("the heap is not marked".to_owned());
            }
            let quiet = std::time::Duration::from_millis(250);
            let mut run = 0;
            let (each, one_pass) = (Some(bulk::Bulk::Off), Some(bulk::Bulk::On));
            let ways = [
                ("nur schreiben", Steps::default()),
                ("beim Zeichnen, heute", Steps { draws: Some(Late::Off), ..Steps::default() }),
                ("beim Zeichnen, durchwinken", Steps { draws: Some(Late::On), ..Steps::default() }),
                ("Abgabe allein, heute", Steps { submits: each, ..Steps::default() }),
                ("Abgabe allein, am Stueck", Steps { submits: one_pass, ..Steps::default() }),
                ("ganzer Weg, heute", Steps { draws: Some(Late::Off), submits: each, ..Steps::default() }),
                ("ganzer Weg, nur BULK=1", Steps { draws: Some(Late::Off), submits: one_pass, ..Steps::default() }),
                ("ganzer Weg, LATE=1", Steps { draws: Some(Late::On), submits: one_pass, ..Steps::default() }),
                ("ganzer Weg, LATE=close", Steps { draws: Some(Late::Close), closes: true, submits: one_pass }),
            ];
            for (name, mix) in [("Bild, nur Puffer", Mix::Buffers), ("Bild, alle Arten", Mix::House), ("Konstanten", Mix::Constant), ("Puffer, nah", Mix::RawKept)] {
                for (what, steps) in ways.into_iter().chain(ways.into_iter().rev()) {
                    run += 1;
                    whole(&world, &heap, &title, side, mix, 8, run, steps);
                    println!("ZAEHLER start;{name};{what}");
                    std::thread::sleep(quiet);
                    run += 1;
                    whole(&world, &heap, &title, side, mix, rounds, run, steps);
                    println!("ZAEHLER ende;{}", rounds * 8192);
                    std::thread::sleep(quiet);
                }
            }
            Ok(())
        }
        Some("bulk") => {
            let (threads, rounds, count) = (number(2, 8.0) as u32, number(3, 12.0) as usize, number(4, 1_179_648.0) as u32);
            let side = Side::named(args.get(5).map_or("alle", String::as_str))?;
            let title = TitleHeap::new(count);
            side.enter();
            let heap = side.heap(count)?;
            println!("{count} Plaetze im Heap; ns Fadenzeit je Platz, bester Median aus zwei Laeufen zu {rounds} Runden (beste Runde)");
            let mut run = 0;
            for (name, mix) in [("Konstanten", Mix::Constant), ("Puffer, nah", Mix::RawKept), ("Bild S24, nur Puffer", Mix::Buffers)] {
                let ways = [
                    ("beim Zeichnen", Way::Tables, threads),
                    ("beim Zeichnen, 1 Faden", Way::Tables, 1),
                    ("Abgabe, heutige Funktion", Way::Ranges, 1),
                    ("Abgabe, am Stueck", Way::Bulk, 1),
                    ("Abgabe, heute, 4 Faeden", Way::Ranges, 4),
                    ("Abgabe, Stueck, 4 Faeden", Way::Bulk, 4),
                    ("beim Zeichnen durchwinken", Way::Asked, threads),
                ];
                let mut least = [Took { median: f64::MAX, best: f64::MAX }; 7];
                for order in [[0usize, 1, 2, 3, 4, 5, 6], [6, 5, 4, 3, 2, 1, 0]] {
                    for w in order {
                        run += 1;
                        let took = time(&world, &heap, &title, side, mix, ways[w].2, rounds, run, ways[w].1);
                        least[w] = Took { median: least[w].median.min(took.median), best: least[w].best.min(took.best) };
                    }
                }
                for ((what, _, threads), l) in ways.iter().zip(least) {
                    println!("{name:<22} {what:<26} {threads} Faeden {:7.1} ({:6.1})", l.median, l.best);
                }
            }
            Ok(())
        }
        Some("stress") => {
            let (seconds, seed, [base, side]) = (number(1, 3.0), number(2, 5.0) as u64, side(3)?);
            let old = stress(&world, base, seconds, seed);
            let new = stress(&world, side, seconds, seed);
            old.map_err(|e| format!("alt: {e}")).and(new.map_err(|e| format!("neu: {e}")))
        }
        Some("keys") => {
            keys(number(1, 41.0) as usize);
            Ok(())
        }
        Some("shapes") => {
            shapes(number(1, 1.0) as usize, number(2, 41.0) as usize);
            Ok(())
        }
        Some("time") => {
            let (threads, rounds) = (number(1, 8.0) as u32, number(2, 40.0) as usize);
            // As many slots as the title's heap has, or fewer (`time 1 40 16384`), to have them in the caches.
            let count = number(3, 1_179_648.0) as u32;
            let sides = side(4)?;
            let title = TitleHeap::new(count);
            let heaps = [sides[0].heap(count)?, sides[1].heap(count)?];
            println!("{threads} Faeden, {count} Plaetze im Heap; ns Fadenzeit je geschriebenem Platz, Median von {rounds} Runden (beste Runde)");
            let mut run = 0;
            // `time threads rounds slots switches kinds`: only the first `kinds` kinds.
            for (name, mix) in MIXES.into_iter().take(number(5, 99.0) as usize) {
                // Alternating, twice each: the lower one of a path counts.
                let mut least = [Took { median: f64::MAX, best: f64::MAX }; 2];
                for on in [false, true, true, false] {
                    run += 1;
                    let took = time(&world, &heaps[usize::from(on)], &title, sides[usize::from(on)], mix, threads, rounds, run, Way::Tables);
                    let l = &mut least[usize::from(on)];
                    *l = Took { median: l.median.min(took.median), best: l.best.min(took.best) };
                }
                let [a, b] = least;
                println!("{name:<30} alt {:6.1} ({:6.1})   neu {:6.1} ({:6.1})   gespart {:6.1}", a.median, a.best, b.median, b.best, a.median - b.median);
            }
            Ok(())
        }
        // For an observer outside that reads the process's instruction and cycle counts at each of the two lines
        // (`zaehle.py`): both paths do the same but for the slot writes, so the counts' difference is theirs.
        Some("count") => {
            let rounds = number(1, 200.0) as usize;
            let sides = side(2)?;
            let count = 1_179_648;
            let title = TitleHeap::new(count);
            let heaps = [sides[0].heap(count)?, sides[1].heap(count)?];
            let quiet = std::time::Duration::from_millis(400);
            let mut run = 0;
            for (name, mix) in MIXES.into_iter().take(number(3, 99.0) as usize) {
                for on in [false, true, true, false] {
                    let (side, heap) = (sides[usize::from(on)], &heaps[usize::from(on)]);
                    // Once before, so that everything the round needs is made and translated.
                    run += 1;
                    let _ = time(&world, heap, &title, side, mix, 1, 8, run, Way::Tables);
                    println!("ZAEHLER start;{name};{}", if on { "neu" } else { "alt" });
                    std::thread::sleep(quiet);
                    run += 1;
                    let _ = time(&world, heap, &title, side, mix, 1, rounds, run, Way::Tables);
                    println!("ZAEHLER ende;{}", (rounds + 8) * 8192);
                    std::thread::sleep(quiet);
                }
            }
            Ok(())
        }
        _ => Err("check [rounds] [seed] [switches] | stress [seconds] [seed] [switches] | time [threads] [rounds] [slots] [switches] | \
                  count [rounds] [switches] | keys [rounds] | shapes [threads] [rounds]"
            .to_owned()),
    }
}

#[cfg(test)]
mod tests {
    /// The probe from the test program, so that one build serves both: `SLOTPROBE_ARGS=check,1500,3,alle:alle+run`
    /// (`--ignored --nocapture`).
    #[test]
    #[ignore = "the probe, by SLOTPROBE_ARGS"]
    fn probe() {
        let args: Vec<String> = std::env::var("SLOTPROBE_ARGS").expect("SLOTPROBE_ARGS").split(',').map(str::to_owned).collect();
        if let Err(why) = super::run(&args) {
            panic!("FEHLER: {why}");
        }
    }
}
