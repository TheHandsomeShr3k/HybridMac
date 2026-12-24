//! mac: views named whole in their records
//! (`WINMAC_VIEW_INLINE`; `crate::mac_switches::view_inline`,
//! off by default).
//!
//! A record is the tag and two words, `i` and `generation`. Without the
//! switch both name an entry of the view table (`super::VIEWS`). The title
//! writes some 14,000 constant buffer views a frame, each at the address its
//! constants have that frame, and nothing releases a view without a
//! resource object, so the table and its index grow for the run (measured:
//! 2.45 million entries, 1 GB after four minutes; elsewhere ~0.28 GB a
//! minute, and ~40 ms a frame of waits for the table's lock, which every
//! new view takes alone). With the switch the top two bits of `generation`
//! say what the other 62 bits are: [`CONSTANT`], a constant buffer view,
//! whole; [`PLACED`] (`=all` only), a view of placed memory: its address and
//! the number of its shape (the view without its address: as many as the
//! title has kinds of textures and buffers, however often it moves them).
//! Table generations stay below those bits ([`GENERATIONS`]). Records of
//! either kind never go stale: they name no resource object.

// The readers are Windows and test code (`super::view_at`, the heap sync).
#![cfg_attr(not(any(windows, test)), allow(dead_code))]

use super::View;

/// Where the kind sits in a record's `generation` word.
pub(super) const KIND_SHIFT: u32 = 30;
/// Table generations stay below the kind bits (and above 0).
pub(super) const GENERATIONS: u32 = (1 << KIND_SHIFT) - 1;
/// A constant buffer view, whole.
pub(super) const CONSTANT: u32 = 1;
/// A view of placed memory: its address and shape number.
pub(super) const PLACED: u32 = 2;
/// `WINMAC_MIPS_ON_CARD`: a view of a mip handle
/// (`crate::mips`), whose bit 62 a placed record's 40 address bits cannot
/// hold: the handle's generation and index where a placed view has its
/// address (`crate::mips::to_record`), and the shape number. Named whole
/// whatever `WINMAC_VIEW_INLINE` says: nothing would release its table
/// entry, and every handle is another view.
pub(super) const MIP: u32 = 3;
/// Bits of a constant buffer view's address in its record: any address a
/// program can have. The 15 bits above them are its size.
const CONSTANT_ADDRESS_BITS: u32 = 47;
/// Bits of a placed view's address in its record: placed memory is title
/// memory, which lies below 1 TiB. The 22 bits above them number its shape.
const PLACED_ADDRESS_BITS: u32 = 40;
pub(super) const SHAPES: usize = 1 << (62 - PLACED_ADDRESS_BITS);

/// A view of placed memory without its address: whether it is unordered
/// access, the resource description, and the view's words but the two that
/// hold the address (10 and 11).
type Shape = (bool, [u32; 14], [u32; 14]);

#[derive(Default)]
struct ShapeHasher(u64);

impl std::hash::Hasher for ShapeHasher {
    #[inline]
    fn finish(&self) -> u64 {
        let mut h = self.0;
        h ^= h >> 30;
        h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        h ^= h >> 27;
        h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
        h ^ (h >> 31)
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        let mut chunks = bytes.chunks_exact(8);
        for chunk in &mut chunks {
            let v = u64::from_ne_bytes(chunk.try_into().unwrap());
            h = h.rotate_left(11).wrapping_add(v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
        let rem = chunks.remainder();
        if !rem.is_empty() {
            let mut tail = 0u64;
            for (i, &b) in rem.iter().enumerate() {
                tail |= u64::from(b) << (i * 8);
            }
            h = h.rotate_left(11).wrapping_add(tail).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
        self.0 = h;
    }

    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.0 = self.0.rotate_left(11).wrapping_add(u64::from(i)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.0 = self.0.rotate_left(11).wrapping_add(u64::from(i)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

fn fast_shape_table() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_FAST_SHAPE_TABLE"))
}

enum ShapeIndex {
    Tree(std::collections::BTreeMap<Shape, u32>),
    Fast(std::collections::HashMap<Shape, u32, std::hash::BuildHasherDefault<ShapeHasher>>),
}

impl ShapeIndex {
    #[inline]
    fn get(&self, shape: &Shape) -> Option<&u32> {
        match self {
            ShapeIndex::Tree(m) => m.get(shape),
            ShapeIndex::Fast(m) => m.get(shape),
        }
    }

    #[inline]
    fn insert(&mut self, shape: Shape, at: u32) {
        match self {
            ShapeIndex::Tree(m) => {
                m.insert(shape, at);
            }
            ShapeIndex::Fast(m) => {
                m.insert(shape, at);
            }
        }
    }
}

/// The shapes of placed views named whole, and where each is. A lock of its
/// own: nearly every placed view has a shape seen before, so it is taken
/// shared, apart from the table's.
struct Shapes {
    list: Vec<Shape>,
    index: ShapeIndex,
}

fn shape_table() -> &'static std::sync::RwLock<Shapes> {
    static TABLE: std::sync::OnceLock<std::sync::RwLock<Shapes>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let index = if fast_shape_table() {
            ShapeIndex::Fast(std::collections::HashMap::with_capacity_and_hasher(
                32768,
                std::hash::BuildHasherDefault::default(),
            ))
        } else {
            ShapeIndex::Tree(std::collections::BTreeMap::new())
        };
        std::sync::RwLock::new(Shapes { list: Vec::new(), index })
    })
}

/// Lock-free bitset marking placed shapes whose `resource[0] == 1` (buffer views).
/// Covers the full `SHAPES` (`4,194,304` = `65,536 * 64`) range in `512 KiB`.
static BUFFER_SHAPES: [std::sync::atomic::AtomicU64; 65536] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 65536];

fn buf_shape_skip_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("WINMAC_BUF_SHAPE_SKIP").ok().as_deref() != Some("0"))
}

#[inline]
pub(super) fn is_placed_buffer(i: u32, generation: u32) -> bool {
    if !buf_shape_skip_enabled() || kind(generation) != PLACED {
        return false;
    }
    let shape = (payload(i, generation) >> PLACED_ADDRESS_BITS) as usize;
    let word = shape >> 6;
    word < BUFFER_SHAPES.len()
        && (BUFFER_SHAPES[word].load(std::sync::atomic::Ordering::Relaxed) & (1u64 << (shape & 63))) != 0
}

/// The kind a record's `generation` word says (0: a table entry).
pub(super) fn kind(generation: u32) -> u32 {
    generation >> KIND_SHIFT
}

/// The two record words of the 62 bits `payload` of kind `kind`.
fn kind_words(kind: u32, payload: u64) -> [u32; 2] {
    [payload as u32, kind << KIND_SHIFT | (payload >> 32) as u32]
}

/// The 62 bits two record words carry beside their kind.
fn payload(i: u32, generation: u32) -> u64 {
    u64::from(generation & GENERATIONS) << 32 | u64::from(i)
}

/// The record words that name the constant buffer view of `size` bytes at
/// `address` whole; `None` if they cannot: an address past 47 bits, or a
/// size of 16 KiB or more that is no multiple of 256 or reaches 4 MiB (the
/// size has 15 bits: bytes below 16 KiB, else units of 256 bytes). Such a
/// view is a table entry.
fn constant_words(address: u64, size: u32) -> Option<[u32; 2]> {
    if address >> CONSTANT_ADDRESS_BITS != 0 {
        return None;
    }
    let code = if size < 1 << 14 {
        u64::from(size)
    } else if size.is_multiple_of(256) && size >> 8 < 1 << 14 {
        1 << 14 | u64::from(size >> 8)
    } else {
        return None;
    };
    Some(kind_words(CONSTANT, code << CONSTANT_ADDRESS_BITS | address))
}

/// The constant buffer view [`constant_words`] named.
fn constant_of(i: u32, generation: u32) -> View {
    let payload = payload(i, generation);
    let code = (payload >> CONSTANT_ADDRESS_BITS) as u32;
    let size = if code >> 14 == 0 { code } else { (code & 0x3fff) << 8 };
    View::Constant(payload & ((1 << CONSTANT_ADDRESS_BITS) - 1), size)
}

/// The address and size of the constant buffer view a record of kind [`CONSTANT`] names ([`constant_of`]).
#[inline]
pub(super) fn constant_parts(i: u32, generation: u32) -> (u64, u32) {
    let payload = payload(i, generation);
    let code = (payload >> CONSTANT_ADDRESS_BITS) as u32;
    (payload & ((1 << CONSTANT_ADDRESS_BITS) - 1), if code >> 14 == 0 { code } else { (code & 0x3fff) << 8 })
}

/// The shape number and address of the view a record of kind [`PLACED`] names ([`view_of`]).
#[inline]
pub(super) fn placed_parts(i: u32, generation: u32) -> (usize, u64) {
    let payload = payload(i, generation);
    ((payload >> PLACED_ADDRESS_BITS) as usize, payload & ((1 << PLACED_ADDRESS_BITS) - 1))
}

/// `WINMAC_VIEW_SHAPE_PADDING=0` leaves the padding words of a shape as the title had them
/// (as until 10 December 2026: see [`shape_of`]).
fn padding_cleared() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var("WINMAC_VIEW_SHAPE_PADDING").is_ok_and(|v| v.trim() == "0"))
}

/// A placed view's shape and its address.
///
/// mac (10 December 2026): the words of the two descriptions that are padding between their
/// fields are 0 in the shape. The title fills its descriptions field by field on its stack, so
/// those words hold whatever was there: nearly every view of a buffer was a shape of its own
/// (2.36 million shapes after six minutes of walking, 232 bytes each in the list and the index,
/// and past [`SHAPES`] every such view an entry of the view table, which nothing releases).
/// The padding: word 1 of the resource description (after its dimension, before the 8-byte
/// alignment) and its last word (after the flags); word 3 of a shader view's description
/// (before its union, which holds 8-byte fields); word 9 of a buffer view's (after the flags of
/// the buffer member, the union's other members reach further). Nothing reads them: the view's
/// first ten words are taken as the D3D12 structure wherever they are used.
fn shape_of(unordered: bool, resource: &[u32; 14], desc: &[u32; 16]) -> (Shape, u64) {
    let mut rest = [0u32; 14];
    rest[..10].copy_from_slice(&desc[..10]);
    rest[10..].copy_from_slice(&desc[12..]);
    let mut resource = *resource;
    if padding_cleared() {
        (resource[1], resource[13]) = (0, 0);
        if !unordered {
            rest[3] = 0;
        }
        // The view dimension: buffer (1) for shader and unordered views alike.
        if rest[1] == 1 {
            rest[9] = 0;
        }
    }
    ((unordered, resource, rest), u64::from(desc[10]) | u64::from(desc[11]) << 32)
}

/// The number of `shape`, a new one if it is not there yet; `None` when the
/// shapes are full (the view is then a table entry).
fn shape_number(shape: Shape) -> Option<u32> {
    #[cfg(windows)]
    let _timed = super::metal::ShapeTimed::start();
    if let Some(hints) = hints::table() {
        let key = hints::key(&shape);
        let place = hints::place(&key);
        if let Some(at) = hints.find(&key, place) {
            return Some(at);
        }
        let at = numbered(shape)?;
        hints.note(at, key, place);
        return Some(at);
    }
    thread_local! {
        static SHAPE_TLS: std::cell::RefCell<([Option<(Shape, u32)>; 8], usize)> =
            const { std::cell::RefCell::new(([None; 8], 0)) };
    }
    let fast = fast_shape_table();
    if fast
        && let Some(at) = SHAPE_TLS.with(|tls| {
            let cache = tls.borrow();
            cache.0.iter().find_map(|entry| {
                let (cached, at) = entry.as_ref()?;
                (*cached == shape).then_some(*at)
            })
        })
    {
        return Some(at);
    }
    let at = numbered(shape)?;
    if fast {
        SHAPE_TLS.with(|tls| {
            let mut cache = tls.borrow_mut();
            let slot = cache.1 & 7;
            cache.0[slot] = Some((shape, at));
            cache.1 = slot.wrapping_add(1);
        });
    }
    Some(at)
}

/// [`shape_number`] from the table itself. A shape keeps its number for good: the table only grows.
fn numbered(shape: Shape) -> Option<u32> {
    let table = shape_table();
    if let Some(&at) = table.read().unwrap_or_else(|e| e.into_inner()).index.get(&shape) {
        return Some(at);
    }
    let mut shapes = table.write().unwrap_or_else(|e| e.into_inner());
    if let Some(&at) = shapes.index.get(&shape) {
        return Some(at);
    }
    if shapes.list.len() >= SHAPES {
        return None;
    }
    let at = shapes.list.len() as u32;
    // `WINMAC_HEAP_PROFILE`: what a new shape is, at each doubling of their number.
    if crate::heapprof::on() && at >= 1024 && at.is_power_of_two() {
        tracing::info!("heap profile: placed shape {at}: unordered {}, resource {:x?}, view {:x?}", shape.0, shape.1, shape.2);
    }
    if shape.1[0] == 1 {
        let word = (at as usize) >> 6;
        if word < BUFFER_SHAPES.len() {
            BUFFER_SHAPES[word].fetch_or(1u64 << (at & 63), std::sync::atomic::Ordering::Relaxed);
        }
    }
    shapes.list.push(shape);
    shapes.index.insert(shape, at);
    Some(at)
}

/// `WINMAC_SHAPE_HINTS=1` (off unless set): a shape's number from a table of hints, in place of the thread's last eight
/// shapes (each compared whole) and then the shapes' lock and map.
///
/// A hint is a number that may be the shape's; it counts only when the whole shape kept by that number is the one asked
/// for. Any other case (no hint, another shape's) asks the table as before and leaves its answer as the hint. So the
/// numbers are the table's, in every case.
mod hints {
    use super::{SHAPES, Shape};
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A shape, two of its words in each of these.
    pub(super) type Key = [u64; 15];

    /// The title has 15,000 to 35,000 shapes (logs of 18 December 2026); few of them share a place.
    const PLACES: usize = 1 << 18;
    const PAGE: usize = 256;

    pub(super) struct Hints {
        /// By [`place`]: a shape's number plus one; 0: none yet.
        numbers: Box<[AtomicU32]>,
        /// The shapes hinted at by number, [`PAGE`] together, each written once.
        shapes: Box<[OnceLock<Box<[OnceLock<Key>]>>]>,
    }

    /// The table, with the switch on.
    #[inline]
    pub(super) fn table() -> Option<&'static Hints> {
        #[cfg(any(test, feature = "slotprobe"))]
        if let Some(on) = FORCED.get() {
            static FORCED_ON: OnceLock<Hints> = OnceLock::new();
            return on.then(|| FORCED_ON.get_or_init(Hints::new));
        }
        static TABLE: OnceLock<Option<Hints>> = OnceLock::new();
        TABLE
            .get_or_init(|| {
                let on = crate::switch::on("WINMAC_SHAPE_HINTS");
                if on {
                    // (Said as from the heaps' module: the title's log settings show that one's lines.)
                    tracing::info!(
                        target: "winmac_gpu::descriptor::metal",
                        "WINMAC_SHAPE_HINTS=1: the shapes of placed views are found through a table of hints"
                    );
                }
                on.then(Hints::new)
            })
            .as_ref()
    }

    #[cfg(any(test, feature = "slotprobe"))]
    thread_local! {
        pub(crate) static FORCED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    }

    #[inline]
    pub(super) fn key(&(unordered, resource, rest): &Shape) -> Key {
        let two = |words: &[u32; 14], k: usize| u64::from(words[2 * k]) | u64::from(words[2 * k + 1]) << 32;
        std::array::from_fn(|k| match k {
            0..7 => two(&resource, k),
            7..14 => two(&rest, k - 7),
            _ => u64::from(unordered),
        })
    }

    /// Odd numbers without a pattern (splitmix64 of 1 to 15).
    const FACTORS: Key = {
        let mut all = [0u64; 15];
        let mut k = 0;
        while k < 15 {
            let mut z = (k as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            all[k] = z ^ (z >> 31) | 1;
            k += 1;
        }
        all
    };

    /// Where a shape's hint stands: products that need not wait for one another, and their sum's highest bits.
    #[inline]
    pub(super) fn place(key: &Key) -> usize {
        let sum = key.iter().zip(&FACTORS).fold(0u64, |sum, (k, f)| sum.wrapping_add(k.wrapping_mul(*f)));
        (sum >> (64 - PLACES.trailing_zeros())) as usize
    }

    impl Hints {
        fn new() -> Hints {
            Hints {
                numbers: std::iter::repeat_with(|| AtomicU32::new(0)).take(PLACES).collect(),
                shapes: std::iter::repeat_with(OnceLock::new).take(SHAPES / PAGE).collect(),
            }
        }

        #[inline]
        pub(super) fn find(&self, key: &Key, place: usize) -> Option<u32> {
            let at = self.numbers[place].load(Ordering::Acquire).checked_sub(1)?;
            let kept = self.shapes.get(at as usize / PAGE)?.get()?.get(at as usize % PAGE)?.get()?;
            let other = key.iter().zip(kept).fold(0, |other, (a, b)| other | (a ^ b));
            (other == 0).then_some(at)
        }

        /// Shape `key`, whose number the table of shapes says is `at`, is hinted at `place` from here.
        #[cold]
        #[inline(never)]
        pub(super) fn note(&self, at: u32, key: Key, place: usize) {
            let Some(page) = self.shapes.get(at as usize / PAGE) else { return };
            // (No array on the stack: the title's threads come here.)
            let page = page.get_or_init(|| std::iter::repeat_with(OnceLock::new).take(PAGE).collect());
            page[at as usize % PAGE].get_or_init(|| key);
            self.numbers[place].store(at + 1, Ordering::Release);
        }
    }
}

#[cfg(any(test, feature = "slotprobe"))]
pub(super) use hints::FORCED as FORCED_HINTS;

/// The record words that name `view` whole, if `placed` (`=all`) allows its
/// kind and it fits; `None`: the view is a table entry, as without the
/// switch.
pub(super) fn words(view: &View, placed: bool) -> Option<[u32; 2]> {
    match view {
        View::Constant(address, size) => constant_words(*address, *size),
        View::Placed(unordered, resource, desc) if crate::mips::is_handle(u64::from(desc[11]) << 32) => {
            let (shape, handle) = shape_of(*unordered, resource, desc);
            let shape = shape_number(shape)?;
            Some(kind_words(MIP, u64::from(shape) << PLACED_ADDRESS_BITS | crate::mips::to_record(handle)))
        }
        View::Placed(unordered, resource, desc) if placed => {
            let (shape, address) = shape_of(*unordered, resource, desc);
            if address >> PLACED_ADDRESS_BITS != 0 {
                return None;
            }
            let shape = shape_number(shape)?;
            Some(kind_words(PLACED, u64::from(shape) << PLACED_ADDRESS_BITS | address))
        }
        _ => None,
    }
}

/// The view the record words `i` and `generation` of kind [`CONSTANT`] or
/// [`PLACED`] name; `None` for another kind, or a shape not made here.
pub(super) fn view_of(i: u32, generation: u32) -> Option<View> {
    match kind(generation) {
        CONSTANT => Some(constant_of(i, generation)),
        kind @ (PLACED | MIP) => {
            let payload = payload(i, generation);
            let address = payload & ((1 << PLACED_ADDRESS_BITS) - 1);
            let address = if kind == MIP { crate::mips::from_record(address) } else { address };
            let shapes = shape_table().read().unwrap_or_else(|e| e.into_inner());
            let &(unordered, resource, rest) = shapes.list.get((payload >> PLACED_ADDRESS_BITS) as usize)?;
            let mut desc = [0u32; 16];
            desc[..10].copy_from_slice(&rest[..10]);
            (desc[10], desc[11]) = (address as u32, (address >> 32) as u32);
            desc[12..].copy_from_slice(&rest[10..]);
            Some(View::Placed(unordered, resource, desc))
        }
        _ => None,
    }
}

/// Whether the record words of an inline kind name a view (what
/// [`view_of`] would find): constant views always, placed views when their
/// shape is there.
pub(super) fn current(i: u32, generation: u32) -> bool {
    match kind(generation) {
        CONSTANT => true,
        PLACED | MIP => {
            let shape = (payload(i, generation) >> PLACED_ADDRESS_BITS) as usize;
            shape < shape_table().read().unwrap_or_else(|e| e.into_inner()).list.len()
        }
        _ => false,
    }
}

/// The shapes of placed views kept (for the views line).
#[cfg(windows)]
pub(super) fn shapes() -> usize {
    shape_table().read().unwrap_or_else(|e| e.into_inner()).list.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Constant buffer views are named whole in their records: any address
    /// a program can have, any size below 16 KiB, multiples of 256 bytes up
    /// to 4 MiB; what does not fit says so.
    #[test]
    fn constant_views_fit_their_records() {
        let top = (1u64 << CONSTANT_ADDRESS_BITS) - 1;
        for address in [0u64, 0x100, 0x2602_0000, 0xd_6b60_0000, 0x7ffd_a34f_0000, top] {
            for size in [0u32, 1, 255, 256, 4000, (1 << 14) - 1, 1 << 14, 65536, (1 << 22) - 256] {
                let [i, generation] = constant_words(address, size).expect("fits");
                assert_eq!(kind(generation), CONSTANT);
                assert!(current(i, generation));
                assert_eq!(view_of(i, generation), Some(View::Constant(address, size)), "{address:#x} {size}");
            }
        }
        assert_eq!(constant_words(top + 1, 256), None, "an address past 47 bits");
        assert_eq!(constant_words(0x1000, (1 << 14) + 1), None, "16 KiB or more, no multiple of 256");
        assert_eq!(constant_words(0x1000, 1 << 22), None, "4 MiB");
        // Different views never share their words.
        assert_ne!(constant_words(0x1000, 256), constant_words(0x1000, 512));
        assert_ne!(constant_words(0x1000, 256), constant_words(0x1100, 256));
        assert_ne!(constant_words(0x1000, 1 << 14), constant_words(0x1000, 64));
    }

    /// Placed views are named whole only with `=all`; one shape stands for
    /// the views alike at any address below 1 TiB, unordered ones are
    /// another; memory past 1 TiB is a table entry.
    #[test]
    fn placed_views_share_a_shape() {
        let mut resource: [u32; 14] = std::array::from_fn(|k| 0x5ee1_0000 + k as u32);
        (resource[1], resource[13]) = (0, 0);
        let mut desc: [u32; 16] = std::array::from_fn(|k| 0x7a71_0000 + k as u32);
        desc[3] = 0;
        let view = |unordered, desc: [u32; 16]| View::Placed(unordered, resource, desc);
        // (An address of title memory: the made-up word 11 had bit 62, a mip handle's.)
        (desc[10], desc[11]) = (0x4940_0000, 0xd);
        assert_eq!(words(&view(false, desc), false), None, "not without =all");
        let mut seen = None;
        for n in 0..1000u64 {
            let address = 0xd_4940_0000 + n * 0x1_0000;
            (desc[10], desc[11]) = (address as u32, (address >> 32) as u32);
            let [i, generation] = words(&view(false, desc), true).expect("fits");
            assert_eq!(kind(generation), PLACED);
            assert!(current(i, generation));
            assert_eq!(view_of(i, generation), Some(view(false, desc)));
            let shape = payload(i, generation) >> PLACED_ADDRESS_BITS;
            assert_eq!(*seen.get_or_insert(shape), shape, "one shape");
        }
        let [i, generation] = words(&view(true, desc), true).expect("fits");
        assert_ne!(payload(i, generation) >> PLACED_ADDRESS_BITS, seen.unwrap(), "unordered: another shape");
        assert_eq!(view_of(i, generation), Some(view(true, desc)));
        (desc[10], desc[11]) = (0, 0x100);
        assert_eq!(words(&view(false, desc), true), None, "past 1 TiB");
    }

    /// A view of a mip handle is named whole with or without `=all`, in a
    /// kind of its own, and reads back with its handle.
    #[test]
    fn mip_handle_views_are_named_whole() {
        let mut resource: [u32; 14] = std::array::from_fn(|k| 0x5ee2_0000 + k as u32);
        (resource[1], resource[13]) = (0, 0);
        let mut desc: [u32; 16] = std::array::from_fn(|k| 0x7a72_0000 + k as u32);
        desc[3] = 0;
        // Generation 0x1234, index 0x56_789a.
        let handle = crate::mips::HANDLE | 0x1234 << 24 | 0x56_789a;
        (desc[10], desc[11]) = (handle as u32, (handle >> 32) as u32);
        for all in [false, true] {
            let view = View::Placed(false, resource, desc);
            let [i, generation] = words(&view, all).expect("fits");
            assert_eq!(kind(generation), MIP);
            assert!(current(i, generation));
            assert_eq!(view_of(i, generation), Some(view));
        }
        // Another handle of the same shape: other words, the same shape.
        let other = handle + 1;
        let [i, generation] = words(&View::Placed(false, resource, desc), true).expect("fits");
        (desc[10], desc[11]) = (other as u32, (other >> 32) as u32);
        let [j, generation_j] = words(&View::Placed(false, resource, desc), true).expect("fits");
        assert_ne!((i, generation), (j, generation_j));
        assert_eq!(payload(i, generation) >> PLACED_ADDRESS_BITS, payload(j, generation_j) >> PLACED_ADDRESS_BITS);
    }

    /// Other views are never named whole, and a table record's words read
    /// as no inline kind.
    #[test]
    fn other_views_stay_entries() {
        assert_eq!(words(&View::Shader(0x1000, None), true), None);
        assert_eq!(words(&View::Sampler([1; 13]), true), None);
        assert_eq!(kind(GENERATIONS), 0);
        assert!(!current(5, 1));
        assert_eq!(view_of(5, 1), None);
    }

    /// With `WINMAC_SHAPE_HINTS` every shape has the number the table gives it: shapes seen before and new ones, first
    /// asked for on either way, by several threads at once, and thousands of them sharing a place among the hints.
    #[test]
    fn hinted_shapes_have_the_tables_numbers() {
        let shape = |n: u32| -> Shape {
            let mut resource = [1u32, 0, 0, 0, 0x5ee4_0000, 0, 1, 1 | 1 << 16, 0, 1, 0, 1, 0, 0];
            let mut rest = [0u32; 14];
            (rest[1], rest[6], rest[7]) = (1, n % 1000, 16);
            (rest[4], resource[4]) = (n / 1000 % 100, 0x5ee4_0000 + n / 100_000);
            (n.is_multiple_of(7), resource, rest)
        };
        let ask = |on: bool, n: u32| {
            FORCED_HINTS.set(Some(on));
            let at = shape_number(shape(n)).expect("room");
            FORCED_HINTS.set(None);
            at
        };
        const COUNT: u32 = 70_000;
        std::thread::scope(|s| {
            for t in 0..4u32 {
                let ask = &ask;
                s.spawn(move || {
                    for k in 0..COUNT / 2 {
                        let n = (k * 2 + t % 2).wrapping_mul(48_271) % COUNT;
                        assert_eq!(ask(t >= 2, n), ask(t < 2, n), "shape {n}");
                    }
                });
            }
        });
        let places: std::collections::HashSet<usize> = (0..COUNT).map(|n| hints::place(&hints::key(&shape(n)))).collect();
        assert!((COUNT / 2..COUNT - 2000).contains(&(places.len() as u32)), "{} places", places.len());
        let mut numbers = std::collections::HashSet::new();
        for n in 0..COUNT {
            let at = ask(true, n);
            assert_eq!(at, ask(false, n), "shape {n}");
            assert!(numbers.insert(at), "a number of its own");
            let shapes = shape_table().read().unwrap();
            assert_eq!(shapes.list[at as usize], shape(n));
        }
    }

    /// Every word of a shape is in its key, and nearly all shapes have a place of their own among the hints.
    #[test]
    fn hint_keys_hold_every_word() {
        let plain: Shape = (false, std::array::from_fn(|k| k as u32), std::array::from_fn(|k| 100 + k as u32));
        let key = hints::key(&plain);
        for k in 0..29 {
            for bit in [0, 1, 13, 31] {
                let mut other = plain;
                match k {
                    0..14 => other.1[k] ^= 1 << bit,
                    14..28 => other.2[k - 14] ^= 1 << bit,
                    _ => other.0 = true,
                }
                assert_ne!(hints::key(&other), key, "word {k} bit {bit}");
            }
        }
        // Views that count up in one field, as a title's do: first element, count, stride, width.
        for word in [4usize, 6, 7, 18] {
            let mut places = std::collections::HashSet::new();
            for n in 0..4096u32 {
                let mut other = plain;
                if word < 14 { other.2[word] = n } else { other.1[word - 14] = n << 8 }
                places.insert(hints::place(&hints::key(&other)));
            }
            assert!(places.len() > 3700, "word {word}: {} places of 4096 shapes", places.len());
        }
    }

    /// The padding words of the two descriptions are no part of a shape: views alike but for what
    /// the title's stack left in them are one shape, and read back with those words 0. A texture
    /// view's word 9 is a field of its union and stays.
    #[test]
    fn padding_is_no_part_of_a_shape() {
        let shape = |unordered: bool, resource: [u32; 14], desc: [u32; 16]| {
            let [i, generation] = words(&View::Placed(unordered, resource, desc), true).expect("fits");
            (payload(i, generation) >> PLACED_ADDRESS_BITS, view_of(i, generation))
        };
        // A buffer and a view of it (dimension 1), at an address of title memory.
        let mut resource: [u32; 14] = [1, 0, 0, 0, 0x5ee3_0044, 0, 1, 0x1_0001, 0, 1, 0, 1, 0, 0];
        let mut desc: [u32; 16] = [0x27, 1, 0x1688, 0, 0, 0, 0x11, 0, 1, 0, 0x4950_0000, 0xd, 0x16, 0, 0, 0];
        let (clean, back) = shape(false, resource, desc);
        assert_eq!(back, Some(View::Placed(false, resource, desc)));
        let (plain_resource, plain_desc) = (resource, desc);
        (resource[1], resource[13], desc[3], desc[9]) = (0x3d77_27ff, 0x0af0_6950, 0x3b80_0000, 0x3d5c_9fff);
        let (dirty, back) = shape(false, resource, desc);
        assert_eq!(dirty, clean, "one shape whatever the padding holds");
        assert_eq!(back, Some(View::Placed(false, plain_resource, plain_desc)));
        // An unordered view's word 3 is the high half of its first element.
        let (first, _) = shape(true, plain_resource, plain_desc);
        let mut other = plain_desc;
        other[3] = 1;
        assert_ne!(shape(true, plain_resource, other).0, first);
        // A texture view (dimension 4): word 9 is kept.
        let mut texture = plain_desc;
        texture[1] = 4;
        let (a, _) = shape(false, plain_resource, texture);
        texture[9] = 7;
        assert_ne!(shape(false, plain_resource, texture).0, a);
    }
}
