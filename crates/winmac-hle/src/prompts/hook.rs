//! Taken over from the original WinMac v0.1.15 (crates/winmac-game/src/prompts/hook.rs, GPL-3.0-or-later; ported there
//! from Darner and other earlier GPL-3.0-or-later projects) and changed in December 2026: the looks are this fork's
//! sets of keys, and every place in the title comes from the title profile.
//!
//! Hands the redrawn icon movie to the title.
//!
//! The UI runtime asks one title function, through a pointer, for the address
//! of every movie it loads. [`install`] puts [`movie_address`] in that
//! pointer. The streaming store hands a movie over as an address in memory;
//! when that movie is the icon movie, a redrawn copy is kept. A movie that
//! later loads the icon movie by name is answered with the copy's address;
//! one that asks while the copy is still being drawn gets the original.
//! Nothing else about a request changes.
//!
//! The copy carries every look, each under its own class names. A second
//! hook ([`class_lookup`]) answers the title's lookup of an icon class with a
//! live icon that holds all the looks and shows the one [`Pick`] gives now,
//! so prompts already on screen follow the last device used.

use std::cell::OnceCell;
use std::ffi::{CString, c_char, c_void};
use std::mem::offset_of;
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use winmac_formats::gfx;
use winmac_loader::LoadedImage;
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

use super::{
    Exported, HookOffsets, Keys, LIVE_SUFFIX, LOOK_MARKERS, LOOK_PROBE, Refusal, font::Fonts, icon_number, look_index,
    table, with_alternates,
};

/// The size of the buffer a string's text is read into: text of 511 bytes
/// and its NUL at most.
const TEXT_BUFFER_BYTES: usize = 512;
/// The largest movie copied: the icon movie is much smaller, and
/// a larger one costs a copy and a parse on the loading thread for nothing.
const LARGEST_MOVIE_BYTES: usize = 256 << 10;
/// The most distinct icon movies redrawn in one run; the title has one.
const MOST_DRAWN: usize = 8;
/// The most places in the store remembered at once; the oldest go first.
const MOST_STORED: usize = 64;
/// A UI runtime string is a pointer to a block, with flags in these bits
/// (seen in the strings the title passes).
const STRING_FLAG_MASK: usize = 3;
/// Where the text starts in a string's block, after a size and a count
/// (seen there too).
const STRING_TEXT_OFFSET_BYTES: usize = 12;

/// A UI runtime string: a pointer to a block, with flags in its low bits.
#[repr(transparent)]
#[derive(Clone, Copy, Debug)]
struct UiString(usize);

/// The start of what the UI runtime passes to describe the movie it wants:
/// the kind of request and the movie's name. The parent's path follows, and
/// is not read.
#[repr(C)]
struct Location {
    kind: u32,
    name: UiString,
}

const _: () = assert!(offset_of!(Location, kind) == 0 && offset_of!(Location, name) == 8);

/// The requests the hook acts on, by the kind the record names (seen in the
/// title's requests while its first screen loads).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Request {
    /// Kind 0: the streaming store has just read the movie into memory.
    HandedOver,
    /// Kind 3: a movie loads another movie by name.
    LoadedByAMovie,
}

impl TryFrom<u32> for Request {
    type Error = u32;

    fn try_from(kind: u32) -> Result<Self, u32> {
        match kind {
            0 => Ok(Self::HandedOver),
            3 => Ok(Self::LoadedByAMovie),
            other => Err(other),
        }
    }
}

type BuildAddress = unsafe extern "system" fn(*mut c_void, *mut UiString, *const Location);
type AssignString = unsafe extern "system" fn(*mut UiString, *const c_char);

/// The title's own functions, set once before the pointer is replaced.
struct Title {
    build_address: BuildAddress,
    assign_string: AssignString,
}

static TITLE: OnceLock<Title> = OnceLock::new();

/// Picks what one load of the icon movie shows: `None` for the title's own
/// Xbox pictures.
pub type Pick = Box<dyn Fn() -> Option<Keys> + Send + Sync>;

/// What picks among the looks the icon movie is drawn in; set once with the hook.
static CHOICE: OnceLock<Pick> = OnceLock::new();

/// Original asset-linkage classes may use the probe only after its hook
/// was installed. Keep this separate from the trampoline pointer.
static LIVE_LINKAGE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The look to show now; the title's own until the hook is placed.
fn pick() -> Option<Keys> {
    CHOICE.get().and_then(|pick| pick())
}

/// The look last logged, so that each change is logged once.
static LOGGED: AtomicU8 = AtomicU8::new(u8::MAX);

/// Logs what the title loads the icon movie with, when it changed.
fn log_choice(look: Option<Keys>) {
    let code = look_index(look) as u8;
    if LOGGED.swap(code, Ordering::Relaxed) != code {
        tracing::info!(?look, "prompts: the title loads the icon movie (None: with its own pictures)");
    }
}

/// Warnings logged once each, however often their cause comes back.
#[derive(Clone, Copy, Debug)]
enum Warning {
    Unreadable,
    NothingDrawn,
    TooManyMovies,
    NoAlternates,
}

static WARNED: AtomicU8 = AtomicU8::new(0);

fn warn_once(warning: Warning) {
    let bit = 1 << warning as u8;
    if WARNED.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
        tracing::warn!(
            ?warning,
            "prompts: the icon movie keeps its gamepad pictures"
        );
    }
}

/// A movie the store handed over and our copy of it redrawn with a set of keys.
struct Drawn {
    original: Box<[u8]>,
    keys: Keys,
    redrawn: &'static [u8],
}

/// Where the store keeps a movie we serve copies of: one per look its own
/// icon classes show (`None`: the title's Xbox pictures), each exporting
/// every look under its alternate classes ([`with_alternates`]).
struct Stored {
    tag: String,
    address: usize,
    len: usize,
    served: Vec<(Option<Keys>, &'static [u8])>,
}

/// A served copy of an icon movie, made once for each distinct original and
/// look of its own icon classes.
struct Combined {
    original: Box<[u8]>,
    base: Option<Keys>,
    link_originals: bool,
    movie: &'static [u8],
}

/// The redrawn movies, one per distinct original and set of keys; icon movies
/// that could not be redrawn with a set; and where the store keeps each
/// original. A redrawn movie is never freed: the title may read it for as
/// long as it runs.
struct Kept {
    drawn: Vec<Drawn>,
    refused: Vec<(Keys, Box<[u8]>)>,
    combined: Vec<Combined>,
    stored: Vec<Stored>,
}

/// Held only to look up or change an entry: never across a call into the
/// title, a redraw or a log line.
static KEPT: Mutex<Kept> = Mutex::new(Kept {
    drawn: Vec::new(),
    refused: Vec::new(),
    combined: Vec::new(),
    stored: Vec::new(),
});

fn kept() -> MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why the hook was not placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    NotATitlePointer,
    AlreadyPlaced,
    OtherBuild,
    /// An offset that is not where it has to be: code, or an aligned pointer outside the code.
    Misplaced(u32),
    Protected,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotATitlePointer => f.write_str("the pointer does not lead to code of the image"),
            Self::AlreadyPlaced => f.write_str("the hook is already placed"),
            Self::OtherBuild => f.write_str("the image is not the build the offsets are for"),
            Self::Misplaced(_) => f.write_str("a place in the title profile is not where such a thing can be"),
            Self::Protected => f.write_str("the pointer's page could not be made writable"),
        }
    }
}

/// Whether the `len` bytes at `rva` lie in one section of the image that holds code (`code`) or none.
fn holds(image: &LoadedImage, rva: u32, len: u32, code: bool) -> bool {
    const EXECUTE: u32 = 0x2000_0000; // IMAGE_SCN_MEM_EXECUTE
    let Some(end) = rva.checked_add(len) else { return false };
    let inside = |s: &&winmac_pe::SectionInfo| rva >= s.rva && end <= s.rva.saturating_add(s.virtual_size);
    image.info().sections.iter().find(inside).is_some_and(|s| (s.characteristics & EXECUTE != 0) == code)
}

/// Puts [`movie_address`] in place of the title's movie address function, which answers each load of the icon movie
/// with it redrawn as `pick` says then (the title's own pictures for none), and has icons already on screen follow.
/// The pointer is read and checked, and the title's functions kept, before it is written.
///
/// # Safety
///
/// `image` is the mapped and bound image of the build `offsets` belong to,
/// and no title thread runs yet.
pub unsafe fn install(image: &LoadedImage, offsets: &HookOffsets, pick: Pick) -> Result<(), Refused> {
    let code_at = |rva: u32, len: u32| holds(image, rva, len, true).then(|| image.base() + rva as usize).ok_or(Refused::Misplaced(rva));
    let assign_string = code_at(offsets.string_assign, 1)?;
    // The lookup's first bytes say whether the offsets are this image's, before anything is written.
    let entry = offsets.class_lookup_entry.as_slice();
    let lookup_at = code_at(offsets.class_lookup, entry.len() as u32)?;
    // SAFETY: the range lies in one of the image's code sections.
    if entry.is_empty() || unsafe { std::slice::from_raw_parts(lookup_at as *const u8, entry.len()) } != entry {
        return Err(Refused::OtherBuild);
    }
    let slot = offsets.movie_address_builder;
    if !slot.is_multiple_of(8) || !holds(image, slot, 8, false) {
        return Err(Refused::Misplaced(slot));
    }
    let slot = (image.base() + slot as usize) as *mut usize;
    // SAFETY: an aligned pointer in a section of data; no title thread runs, per the caller.
    let build_address = unsafe { slot.read_volatile() };
    build_address
        .checked_sub(image.base())
        .and_then(|rva| u32::try_from(rva).ok())
        .filter(|&rva| holds(image, rva, 1, true))
        .ok_or(Refused::NotATitlePointer)?;
    // SAFETY: both addresses are code of the build the offsets belong to,
    // checked to lie in its code sections, and the types are those
    // functions' arguments.
    let title = unsafe {
        Title {
            build_address: std::mem::transmute::<usize, BuildAddress>(build_address),
            assign_string: std::mem::transmute::<usize, AssignString>(assign_string),
        }
    };
    TITLE.set(title).map_err(|_| Refused::AlreadyPlaced)?;
    CHOICE.set(pick).map_err(|_| Refused::AlreadyPlaced)?;
    let hook: BuildAddress = movie_address;
    // SAFETY: the slot from above; its page gets its protection back.
    unsafe {
        let mut old = 0;
        if VirtualProtect(slot.cast(), 8, PAGE_READWRITE, &mut old) == 0 {
            return Err(Refused::Protected);
        }
        slot.write_volatile(hook as usize);
        VirtualProtect(slot.cast(), 8, old, &mut old);
    }
    // Without the lookup hook, prompts follow the last device used only
    // from the icon movie's next load.
    let lookup = class_lookup as ClassLookup as usize;
    // SAFETY: the start of the lookup in the build the offsets belong to,
    // whose first bytes were compared with the entry, which holds whole
    // instructions with no relative operand; no title thread runs, per the
    // caller.
    if let Err(error) = unsafe { winmac_loader::detour(lookup_at, entry, &[], lookup, &CLASS_LOOKUP) } {
        tracing::warn!(%error, "prompts: icons on screen change look only when the icon movie loads again");
    } else {
        LIVE_LINKAGE.store(true, Ordering::Release);
    }
    Ok(())
}

/// A movie in memory, as the title's address text names it:
/// `memory:$<address, hex>,<length>,<number>:<tag>`.
#[derive(Debug, PartialEq, Eq)]
struct InMemory<'a> {
    address: usize,
    len: usize,
    tag: &'a str,
}

impl<'a> InMemory<'a> {
    /// `None` when the text names no movie, or one shorter than a movie's
    /// header or larger than this module copies, or one whose span starts
    /// near the top of the address space and would wrap past its end.
    fn parse(text: &'a str) -> Option<Self> {
        let (fields, tag) = text.strip_prefix("memory:$")?.split_once(':')?;
        let mut fields = fields.split(',');
        let address = usize::from_str_radix(fields.next()?, 16).ok()?;
        let len: usize = fields.next()?.parse().ok()?;
        // The span is read as `address..address + len`, so one that wraps
        // names bytes past the end of the address space.
        let span_fits = address != 0 && address.checked_add(len).is_some();
        (span_fits && (gfx::HEADER_BYTES..=LARGEST_MOVIE_BYTES).contains(&len)).then_some(Self {
            address,
            len,
            tag,
        })
    }
}

/// The address text for one of our movies, tagged with the name the movie
/// was asked for by. With the store's own tag in the text instead, the
/// title's screen stayed black (measured on the supported build).
fn address_text(movie: &[u8], name: &str) -> Option<CString> {
    CString::new(format!(
        "memory:${:016X},{},0:darner:{name}",
        movie.as_ptr().addr(),
        movie.len()
    ))
    .ok()
}

/// The text of a UI runtime string, read into a buffer of our own.
struct UiText {
    bytes: [u8; TEXT_BUFFER_BYTES],
    len: usize,
}

impl UiText {
    fn as_str(&self) -> &str {
        self.bytes
            .get(..self.len)
            .and_then(|text| std::str::from_utf8(text).ok())
            .unwrap_or_default()
    }

    /// The text of `string`. `None` when it is empty, does not fit the
    /// buffer with its NUL, or is not UTF-8.
    ///
    /// # Safety
    ///
    /// `string` is a live UI runtime string that no other thread changes.
    unsafe fn read(string: UiString) -> Option<Self> {
        let block = string.0 & !STRING_FLAG_MASK;
        if block == 0 {
            return None;
        }
        let from = block.checked_add(STRING_TEXT_OFFSET_BYTES)? as *const u8;
        let mut text = Self {
            bytes: [0; TEXT_BUFFER_BYTES],
            len: 0,
        };
        for at in 0..TEXT_BUFFER_BYTES {
            // SAFETY: the text ends in a NUL, and the read stops at it.
            let byte = unsafe { from.add(at).read() };
            if byte == 0 {
                text.len = at;
                let valid = std::str::from_utf8(text.bytes.get(..at)?).is_ok();
                return (valid && at > 0).then_some(text);
            }
            *text.bytes.get_mut(at)? = byte;
        }
        None
    }
}

/// A copy of the movie at `memory`; `None` when its header does not name
/// an uncompressed movie of that length.
///
/// # Safety
///
/// `memory` names bytes the title holds readable for this call.
unsafe fn copy_of(memory: &InMemory) -> Option<Box<[u8]>> {
    let from = memory.address as *const u8;
    // SAFETY: the first bytes of the ones the title names; `InMemory`
    // names at least a header's worth.
    let header = unsafe { from.cast::<[u8; gfx::HEADER_BYTES]>().read_unaligned() };
    if !gfx::names_movie(&header, memory.len) {
        return None;
    }
    let mut copy = Vec::with_capacity(memory.len);
    // SAFETY: the title names these bytes, and the copy has room for them;
    // they are copied, since the store reuses its buffer.
    unsafe {
        from.copy_to_nonoverlapping(copy.as_mut_ptr(), memory.len);
        copy.set_len(memory.len);
    }
    Some(copy.into_boxed_slice())
}

/// It is not the icon movie.
struct NotIconMovie;

/// The copy of `original` redrawn with `keys`, drawn once for each distinct
/// original and set. `Ok(None)` when the icon movie cannot be drawn with
/// it; that is remembered, and not tried again.
fn redrawn(
    original: &[u8],
    keys: Keys,
    fonts: &OnceCell<Fonts>,
) -> Result<Option<&'static [u8]>, NotIconMovie> {
    let drawn_before = |kept: &Kept| {
        kept.drawn
            .iter()
            .find(|drawn| drawn.keys == keys && *drawn.original == *original)
            .map(|drawn| drawn.redrawn)
    };
    let refused_before = |kept: &Kept| {
        kept.refused
            .iter()
            .any(|(refused, movie)| *refused == keys && **movie == *original)
    };
    {
        let kept = kept();
        if let Some(redrawn) = drawn_before(&kept) {
            return Ok(Some(redrawn));
        }
        if refused_before(&kept) {
            return Ok(None);
        }
        if kept.drawn.len() >= MOST_DRAWN {
            drop(kept);
            warn_once(Warning::TooManyMovies);
            return Ok(None);
        }
    }
    let glyph = |character| fonts.get_or_init(Fonts::open).glyph(character);
    let warning = match keys.redraw(original, &glyph) {
        Ok(drawn) => {
            let drawn = drawn.into_boxed_slice();
            let mut kept = kept();
            if let Some(redrawn) = drawn_before(&kept) {
                return Ok(Some(redrawn));
            }
            let redrawn: &'static [u8] = Box::leak(drawn);
            kept.drawn.push(Drawn { original: original.into(), keys, redrawn });
            drop(kept);
            tracing::info!(?keys, bytes = redrawn.len(), "prompts: keys drawn into the icon movie");
            return Ok(Some(redrawn));
        }
        Err(Refusal::NotIconMovie) => return Err(NotIconMovie),
        Err(Refusal::Unreadable) => Warning::Unreadable,
        Err(Refusal::NothingDrawn) => Warning::NothingDrawn,
    };
    let mut kept = kept();
    if kept.refused.len() < MOST_DRAWN && !refused_before(&kept) {
        kept.refused.push((keys, original.into()));
    }
    drop(kept);
    warn_once(warning);
    Ok(None)
}

/// The copy of `original` served when its own icon classes show `base`:
/// that look (`base_movie`) with every look of `looks` exported under its
/// alternate classes; made once for each distinct original and base.
/// `base_movie` itself when that cannot be made, or the cache is full.
fn combined(
    original: &[u8],
    base: Option<Keys>,
    base_movie: &'static [u8],
    looks: &[(Option<Keys>, &[u8])],
) -> &'static [u8] {
    let link_originals = LIVE_LINKAGE.load(Ordering::Acquire);
    // Linkage/export consumers must share the live class as well. Their
    // underlying geometry stays Xbox, so an AS3-less image consumer or a
    // refused transform cannot retain a keyboard snapshot.
    let (base, base_movie) = if link_originals {
        (None, own_movie(original))
    } else {
        (base, base_movie)
    };
    let made_before = |kept: &Kept| {
        kept.combined
            .iter()
            .find(|made| {
                made.base == base
                    && made.link_originals == link_originals
                    && *made.original == *original
            })
            .map(|made| made.movie)
    };
    {
        let kept = kept();
        if let Some(movie) = made_before(&kept) {
            return movie;
        }
        if kept.combined.len() >= MOST_DRAWN * super::LOOKS.len() {
            return base_movie;
        }
    }
    let (movie, exported) = match with_alternates(base_movie, looks, link_originals) {
        Ok(made) => made,
        Err(_) => {
            warn_once(Warning::NoAlternates);
            return base_movie;
        }
    };
    let mut kept = kept();
    if let Some(movie) = made_before(&kept) {
        return movie;
    }
    let movie: &'static [u8] = Box::leak(movie.into_boxed_slice());
    kept.combined.push(Combined {
        original: original.into(),
        base,
        link_originals,
        movie,
    });
    drop(kept);
    note_exported(&exported);
    tracing::info!(
        bytes = movie.len(),
        "prompts: the icon movie carries every look, for the prompts to follow the last device used"
    );
    movie
}

/// Keeps the copies served of the movie at `memory` when it is the icon
/// movie (one per set of keys that could be drawn, and the title's
/// own), and forgets what the store kept under its tag before.
///
/// # Safety
///
/// `memory` names bytes the title holds readable for this call.
unsafe fn keep(memory: &InMemory) {
    // SAFETY: forwarded from the caller.
    let original = unsafe { copy_of(memory) };
    let fonts = OnceCell::new();
    let mut served: Vec<(Option<Keys>, &'static [u8])> = Vec::new();
    if let Some(original) = &original {
        let mut redrawn: Vec<(Keys, &'static [u8])> = Vec::new();
        for keys in Keys::ALL {
            match self::redrawn(original, keys, &fonts) {
                Ok(Some(copy)) => redrawn.push((keys, copy)),
                Ok(None) => {}
                // No other set of keys makes it the icon movie.
                Err(NotIconMovie) => break,
            }
        }
        if !redrawn.is_empty() {
            let own: &'static [u8] = own_movie(original);
            let mut looks: Vec<(Option<Keys>, &'static [u8])> = vec![(None, own)];
            looks.extend(redrawn.iter().map(|&(keys, movie)| (Some(keys), movie)));
            for &(base, base_movie) in &looks {
                served.push((base, combined(original, base, base_movie, &looks)));
            }
        }
    }
    let mut kept = kept();
    kept.stored.retain(|stored| stored.tag != memory.tag);
    if served.is_empty() {
        return;
    }
    if kept.stored.len() >= MOST_STORED {
        kept.stored.remove(0);
    }
    kept.stored.push(Stored {
        tag: memory.tag.to_owned(),
        address: memory.address,
        len: memory.len,
        served,
    });
}

/// The title's own icon movie, kept for as long as it runs: once for each
/// distinct movie.
fn own_movie(original: &[u8]) -> &'static [u8] {
    static OWN: Mutex<Vec<&'static [u8]>> = Mutex::new(Vec::new());
    let mut own = OWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(&movie) = own.iter().find(|&&movie| movie == original) {
        return movie;
    }
    let movie: &'static [u8] = Box::leak(original.into());
    if own.len() < MOST_DRAWN {
        own.push(movie);
    }
    movie
}

/// The copies served of the movie the store keeps at `memory`, one per look
/// of its own icon classes.
fn served(memory: &InMemory) -> Option<Vec<(Option<Keys>, &'static [u8])>> {
    kept()
        .stored
        .iter()
        .find(|stored| {
            stored.tag == memory.tag && stored.address == memory.address && stored.len == memory.len
        })
        .map(|stored| stored.served.clone())
}

/// Answers a movie that loads the icon movie by name with our copy whose
/// own icon classes show the look picked now (the title's Xbox pictures
/// when the look picked was not drawn).
fn serve(title: &Title, out: *mut UiString, name: UiString, memory: &InMemory) {
    let Some(copies) = served(memory) else {
        return;
    };
    let picked = pick();
    let Some(&(look, movie)) = copies
        .iter()
        .find(|(base, _)| *base == picked)
        .or_else(|| copies.iter().find(|(base, _)| base.is_none()))
    else {
        return;
    };
    // SAFETY: the name in the caller's record, owned by the caller.
    let Some(text) =
        unsafe { UiText::read(name) }.and_then(|name| address_text(movie, name.as_str()))
    else {
        return;
    };
    // SAFETY: the title's own string assignment on the answer string, the
    // way the title's function has just assigned it; the text is copied.
    unsafe { (title.assign_string)(out, text.as_ptr()) };
    log_choice(look);
}

/// The title's movie address function, with the icon movie's address
/// replaced by our copy's.
///
/// The UI runtime calls it from any thread that loads a movie. It takes the
/// [`KEPT`] lock to look up or change an entry, and redraws a movie the
/// store hands over outside it.
extern "system" fn movie_address(this: *mut c_void, out: *mut UiString, location: *const Location) {
    let Some(title) = TITLE.get() else {
        return;
    };
    // SAFETY: the title's own function with the title's own arguments.
    unsafe { (title.build_address)(this, out, location) };
    if out.is_null() || location.is_null() {
        return;
    }
    // SAFETY: the caller's record and its answer string, which the caller
    // owns for this call.
    let (Location { kind, name }, answer) =
        unsafe { (location.read_unaligned(), out.read_unaligned()) };
    let Ok(request) = Request::try_from(kind) else {
        return;
    };
    // SAFETY: the answer the title has just assigned, owned by the caller.
    let Some(answer) = (unsafe { UiText::read(answer) }) else {
        return;
    };
    let Some(memory) = InMemory::parse(answer.as_str()) else {
        return;
    };
    match request {
        // SAFETY: the store has just read the movie into the bytes it names.
        Request::HandedOver => unsafe { keep(&memory) },
        Request::LoadedByAMovie => serve(title, out, name, &memory),
    }
}

/// Which icon numbers each look ([`look_index`]) is exported under in every
/// icon movie served, as bits; none until one is made.
static EXPORTED: [AtomicU64; super::LOOKS.len()] = [const { AtomicU64::new(0) }; super::LOOKS.len()];

fn note_exported(exported: &[Exported]) {
    for look in exported {
        EXPORTED[look_index(look.look)].fetch_or(look.numbers, Ordering::Relaxed);
    }
}

/// The live class name of each icon number, made once.
fn live_names(table: &super::Table) -> &'static [Box<[u8]>] {
    static NAMES: OnceLock<Vec<Box<[u8]>>> = OnceLock::new();
    NAMES.get_or_init(|| (0..u64::BITS).map(|number| table.icon_class(LIVE_SUFFIX, number).into_boxed_slice()).collect())
}

/// The class to look up in place of `name`: an icon class of the title's
/// becomes that icon's live class, which shows every look, when every icon
/// movie served exports it; the live icons' probe becomes the marker of the
/// look picked now.
fn redirected(name: &[u8]) -> Option<&'static [u8]> {
    if name == LOOK_PROBE {
        return Some(LOOK_MARKERS[look_index(pick())]);
    }
    let table = table()?;
    name.strip_prefix(table.class.as_slice())?;
    let number = icon_number(name).filter(|&number| number < u64::BITS)?;
    // Each icon the title shows is logged once, with the time: that says which prompts were seen in a run.
    static SEEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if SEEN.fetch_or(1 << number, Ordering::Relaxed) & (1 << number) == 0 {
        tracing::info!(number, "prompts: icon first shown");
    }
    let exported = EXPORTED.iter().fold(0, |all, look| all | look.load(Ordering::Relaxed));
    if exported & (1 << number) == 0 {
        return None;
    }
    live_names(table).get(usize::try_from(number).ok()?).map(|name| &**name)
}

/// `ApplicationDomain.getDefinition` as it was.
static CLASS_LOOKUP: AtomicUsize = AtomicUsize::new(0);

type ClassLookup = unsafe extern "system" fn(usize, usize, *mut u32, *const u8, u32);

/// A UI runtime value, as the lookup answers: its kind in the low 5 bits of
/// the first word, an object's pointer at +0x10.
const VALUE_KIND_MASK: u32 = 0x1F;
const VALUE_OBJECT: u32 = 0xC;
const VALUE_OBJECT_OFFSET_WORDS: usize = 4;

/// Whether the lookup's answer at `out` is a class it found: an object
/// with a pointer. Anything else (a null object, another kind of value)
/// counts as not found.
///
/// # Safety
/// `out` is null or points at a value of at least
/// `VALUE_OBJECT_OFFSET_WORDS + 2` words.
unsafe fn holds_object(out: *const u32) -> bool {
    !out.is_null()
        // SAFETY: a value of the caller's, readable as above.
        && unsafe {
            *out & VALUE_KIND_MASK == VALUE_OBJECT
                && out.add(VALUE_OBJECT_OFFSET_WORDS).cast::<usize>().read_unaligned() != 0
        }
}

/// In place of the UI runtime's `ApplicationDomain.getDefinition(name)`:
/// an icon class of the title's is looked up as the look picked now
/// ([`redirected`]); the title's own name when that lookup does not answer
/// with a class ([`holds_object`]), as for a movie we did not serve.
unsafe extern "system" fn class_lookup(vm: usize, domain: usize, out: *mut u32, name: *const u8, len: u32) {
    // SAFETY: the function as it was, same signature.
    let original: ClassLookup = unsafe { std::mem::transmute(CLASS_LOOKUP.load(Ordering::Acquire)) };
    let asked = (!out.is_null() && !name.is_null() && len > 0 && len <= 256)
        // SAFETY: the caller's string data, `len` bytes long, alive for the call.
        .then(|| unsafe { std::slice::from_raw_parts(name, len as usize) });
    if let Some(alternate) = asked.and_then(redirected) {
        // SAFETY: the title's arguments, with a name of ours that lives as
        // long as the process.
        unsafe { original(vm, domain, out, alternate.as_ptr(), alternate.len() as u32) };
        // SAFETY: `out` is not null, and the lookup has just written its
        // answer value there.
        if unsafe { holds_object(out) } {
            return;
        }
    }
    // SAFETY: the title's own call.
    unsafe { original(vm, domain, out, name, len) }
}

#[cfg(test)]
mod tests {
    use std::ffi::{CStr, c_char, c_void};
    use std::sync::Mutex;

    use std::sync::atomic::{AtomicU8, Ordering};

    use super::super::fixtures::{self, title_like};
    use super::super::{Keys, LIVE_SUFFIX, LOOK_MARKERS, LOOK_PROBE, LOOKS, PadControl, look_index, use_keys};
    use super::{
        CLASS_LOOKUP, EXPORTED, VALUE_OBJECT, VALUE_OBJECT_OFFSET_WORDS, class_lookup, holds_object,
        redirected,
        CHOICE, InMemory, LARGEST_MOVIE_BYTES, Location, Request, TEXT_BUFFER_BYTES,
        TITLE, Title, UiString, UiText, address_text, movie_address,
    };

    /// A UI runtime string block: twelve bytes of header, then the text and
    /// its NUL, in words so that it is aligned like the title's.
    fn block(text: &[u8]) -> Vec<u64> {
        let mut bytes = vec![0u8; 12];
        bytes.extend(text);
        bytes.push(0);
        bytes.resize(bytes.len().next_multiple_of(8), 0);
        let (words, _) = bytes.as_chunks::<8>();
        words.iter().map(|word| u64::from_le_bytes(*word)).collect()
    }

    fn string(block: &[u64]) -> UiString {
        UiString(block.as_ptr().addr())
    }

    /// An address text with a made-up address and `rest` behind it.
    fn text(rest: &str) -> String {
        format!("memory:${:016X}{rest}", 0xDEAD_BEEF_u32)
    }

    #[test]
    fn an_address_in_memory_gives_its_address_length_and_tag() {
        assert_eq!(
            InMemory::parse(&text(",300,0:tag-one")),
            Some(InMemory {
                address: 0xDEAD_BEEF,
                len: 300,
                tag: "tag-one",
            })
        );
    }

    #[test]
    fn other_addresses_are_not_in_memory() {
        for text in [
            "disk:/our/movie".to_owned(),
            "memory:$0,10,0:tag".to_owned(),
            text(",0,0:tag"),
            text(",7,0:tag"),
            text(",ten,0:tag"),
            text(",10,0"),
            "memory:$XYZ,10,0:tag".to_owned(),
        ] {
            assert_eq!(InMemory::parse(&text), None, "{text}");
        }
        assert_eq!(InMemory::parse(&text(&format!(",{},0:tag", LARGEST_MOVIE_BYTES + 1))), None);
        assert!(InMemory::parse(&text(",8,0:tag")).is_some());
    }

    #[test]
    fn an_address_whose_span_wraps_is_not_in_memory() {
        // The span `address..address + len` is read, so one that wraps past
        // the end of the address space names bytes that do not exist.
        for text in [
            "memory:$FFFFFFFFFFFFFFF0,300,0:tag",
            "memory:$FFFFFFFFFFFFFFFF,8,0:tag",
            "memory:$FFFFFFFFFFFFFFF8,8,0:tag",
        ] {
            assert_eq!(InMemory::parse(text), None, "{text}");
        }
        // The address whose span ends on the last byte is still accepted.
        assert!(InMemory::parse("memory:$FFFFFFFFFFFFFFF7,8,0:tag").is_some());
    }

    #[test]
    fn our_address_text_parses_back_to_our_movie() {
        let movie = [1u8; 9];

        let text = address_text(&movie, "our.movie").unwrap();

        assert_eq!(
            InMemory::parse(text.to_str().unwrap()),
            Some(InMemory {
                address: movie.as_ptr().addr(),
                len: 9,
                tag: "darner:our.movie",
            })
        );
    }

    #[test]
    fn a_string_gives_its_text_whatever_its_flag_bits() {
        let block = block(b"memory:$1,2,0:tag");

        // SAFETY: the block is ours and ends in a NUL.
        let read = unsafe { UiText::read(UiString(block.as_ptr().addr() | 2)) };

        assert_eq!(read.as_ref().map(UiText::as_str), Some("memory:$1,2,0:tag"));
    }

    #[test]
    fn a_null_an_empty_an_overlong_or_a_wrapping_string_gives_nothing() {
        let empty = block(b"");
        let longest = block(&[b'a'; TEXT_BUFFER_BYTES - 1]);
        let overlong = block(&[b'a'; TEXT_BUFFER_BYTES]);

        // SAFETY: a null string and one whose text would start past the end
        // of the address space are not read; the blocks are ours, end in a
        // NUL and are read no further than it.
        let read = unsafe {
            [
                UiText::read(UiString(1)).is_some(),
                UiText::read(UiString(usize::MAX)).is_some(),
                UiText::read(string(&empty)).is_some(),
                UiText::read(string(&longest)).is_some(),
                UiText::read(string(&overlong)).is_some(),
            ]
        };

        assert_eq!(read, [false, false, false, true, false]);
    }

    #[test]
    fn only_two_kinds_of_request_are_acted_on() {
        assert_eq!(Request::try_from(0), Ok(Request::HandedOver));
        assert_eq!(Request::try_from(3), Ok(Request::LoadedByAMovie));
        for kind in [1, 2, 4, u32::MAX] {
            assert_eq!(Request::try_from(kind), Err(kind));
        }
    }

    /// A stand-in for the title's function: the answer is the string its
    /// first argument names.
    unsafe extern "system" fn build_address(
        this: *mut c_void,
        out: *mut UiString,
        _: *const Location,
    ) {
        // SAFETY: the test passes a live answer slot.
        unsafe { out.write(UiString(this.addr())) };
    }

    static ASSIGNED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    /// A stand-in for the title's string assignment: it records the text.
    unsafe extern "system" fn assign_string(_: *mut UiString, text: *const c_char) {
        // SAFETY: the hook passes NUL-terminated text.
        let text = unsafe { CStr::from_ptr(text) }.to_str().unwrap().to_owned();
        ASSIGNED.lock().unwrap().push(text);
    }

    /// Asks the hook as the UI runtime would: `kind` of request, the name
    /// `name` names, and the store's answer `answer` names. Returns the
    /// texts the hook assigned.
    fn ask(kind: u32, name: &[u64], answer: &[u64]) -> Vec<String> {
        let location = Location {
            kind,
            name: string(name),
        };
        let mut out = UiString(0);
        movie_address(
            answer.as_ptr().cast_mut().cast(),
            &raw mut out,
            &raw const location,
        );
        assert_eq!(out.0, answer.as_ptr().addr());
        std::mem::take(&mut *ASSIGNED.lock().unwrap())
    }

    fn in_memory(movie: &[u8], tag: &str) -> Vec<u64> {
        block(
            format!(
                "memory:${:016X},{},0:{tag}",
                movie.as_ptr().addr(),
                movie.len()
            )
            .as_bytes(),
        )
    }

    /// What the test's pick gives, as its place in [`LOOKS`].
    static WANTED: AtomicU8 = AtomicU8::new(1);

    fn want(look: Option<Keys>) {
        WANTED.store(look_index(look) as u8, Ordering::Relaxed);
    }

    #[test]
    fn a_movie_loaded_by_name_is_answered_with_the_redrawn_copy_of_what_the_store_holds() {
        assert!(
            TITLE
                .set(Title {
                    build_address,
                    assign_string,
                })
                .is_ok()
        );
        assert!(CHOICE.set(Box::new(|| LOOKS[usize::from(WANTED.load(Ordering::Relaxed))])).is_ok());
        // Another letter in every table, so that no two looks are the same picture.
        let letters = std::array::from_fn(|i| {
            [PadControl::A, PadControl::B, PadControl::X, PadControl::Y].map(|c| (c, vec![b'A' + i as u8])).to_vec()
        });
        assert!(use_keys(letters));
        let [foot, car, classic, _] = Keys::ALL;
        let name = block(b"our.movie");
        let icons = title_like();
        let again = icons.clone();
        let other = [&b"GFX\x0b"[..], &13u32.to_le_bytes(), &[0; 5]].concat();
        let (one, two) = (in_memory(&icons, "tag-one"), in_memory(&again, "tag-two"));

        // Nothing is kept yet: the title's answer stands.
        assert_eq!(ask(3, &name, &one), [""; 0]);

        assert_eq!(ask(0, &name, &one), [""; 0]);
        let served = ask(3, &name, &one);
        assert_eq!(served.len(), 1);
        let ours = InMemory::parse(&served[0]).unwrap();
        assert_eq!(ours.tag, "darner:our.movie");
        assert_ne!(ours.address, icons.as_ptr().addr());
        // Only a movie loaded by a movie is answered with the copy.
        assert_eq!(ask(2, &name, &one), [""; 0]);

        // The same movie under another tag shares the copy.
        assert_eq!(ask(0, &name, &two), [""; 0]);
        assert_eq!(ask(3, &name, &two), served);

        // The tag at another address is not the movie the copy was made of.
        let moved = in_memory(&again, "tag-one");
        assert_eq!(ask(3, &name, &moved), [""; 0]);

        // Another movie handed over under the tag ends the copy's use there.
        let replaced = in_memory(&other, "tag-one");
        assert_eq!(ask(0, &name, &replaced), [""; 0]);
        assert_eq!(ask(3, &name, &one), [""; 0]);
        assert_eq!(ask(3, &name, &two), served);

        // The look is picked again on every load.
        want(Some(car));
        let symbols = ask(3, &name, &two);
        assert_eq!(symbols.len(), 1);
        assert_ne!(symbols, served);
        assert_eq!(InMemory::parse(&symbols[0]).unwrap().tag, "darner:our.movie");
        // The title's own Xbox pictures are served as our copy too, so that
        // it carries every look's alternate classes.
        want(None);
        let xbox = ask(3, &name, &two);
        assert_eq!(xbox.len(), 1);
        assert_ne!(xbox, served);
        assert_ne!(xbox, symbols);
        want(Some(foot));
        assert_eq!(ask(3, &name, &two), served);
        want(Some(car));
        assert_eq!(ask(3, &name, &two), symbols, "each look is drawn once");
        want(Some(classic));
        let other_scheme = ask(3, &name, &two);
        assert_eq!(other_scheme.len(), 1);
        assert!(![&served, &symbols, &xbox].contains(&&other_scheme));

        // Every served copy exports each look's icons, and an icon's class
        // is looked up as its live class, which shows the look picked now:
        // the probe the live icons ask each frame names that look's marker.
        let exported = EXPORTED.each_ref().map(|look| look.load(Ordering::Relaxed));
        assert!(exported.iter().all(|&numbers| numbers != 0), "{exported:x?}");
        let number = exported[1].trailing_zeros();
        let named = |number: u32| [b"made_up.symbols.Any_Picture_".as_slice(), number.to_string().as_bytes()].concat();
        let live = fixtures::table().icon_class(LIVE_SUFFIX, number);
        assert_eq!(redirected(&named(number)).map(<[u8]>::to_vec), Some(live));
        for (look, marker) in LOOKS.into_iter().zip(LOOK_MARKERS) {
            want(look);
            assert_eq!(redirected(LOOK_PROBE), Some(marker));
        }
        // Other classes, and icons no copy exports, are looked up as asked.
        assert_eq!(redirected(b"made_up.symbols.Any"), None);
        assert_eq!(redirected(b"another.symbols.Any_Picture_1"), None);
        let all = exported.iter().fold(0, |all, &look| all | look);
        let missing = (0..u64::BITS).find(|&n| all & (1 << n) == 0).unwrap();
        assert_eq!(redirected(&named(missing)), None);

        // With the lookup hook installed, an importer that caches the
        // original exported class receives the same live movie regardless
        // of the input device at load time. Its probe selects the look.
        struct ResetLinkage(bool);
        impl Drop for ResetLinkage {
            fn drop(&mut self) {
                super::LIVE_LINKAGE.store(self.0, Ordering::Release);
            }
        }
        let _reset = ResetLinkage(super::LIVE_LINKAGE.swap(true, Ordering::AcqRel));
        ask(0, &name, &two);
        want(Some(foot));
        let cached_tip = ask(3, &name, &two);
        for (look, marker) in LOOKS.into_iter().zip(LOOK_MARKERS) {
            want(look);
            assert_eq!(ask(3, &name, &two), cached_tip, "cached tips do not need to reload for {look:?}");
            assert_eq!(redirected(LOOK_PROBE), Some(marker));
        }

        // An unsupported original ABC must preserve stock controller art
        // rather than falling back to a keyboard-drawn snapshot.
        let mut broken = icons.clone();
        let end = fixtures::tag(0, &[]);
        broken.truncate(broken.len() - end.len());
        broken.extend(fixtures::tag(82, &[1, 0, 0, 0, 0, 0]));
        broken.extend(end);
        let len = broken.len() as u32;
        broken[4..8].copy_from_slice(&len.to_le_bytes());
        let fonts = std::cell::OnceCell::new();
        let keys = super::redrawn(&broken, foot, &fonts)
            .ok()
            .flatten()
            .unwrap();
        let own = super::own_movie(&broken);
        assert_eq!(
            super::combined(
                &broken,
                Some(foot),
                keys,
                &[(None, own), (Some(foot), keys)]
            ),
            own
        );
    }

    /// What the stand-in lookup answers for a name of ours.
    static ALTERNATE_ANSWER: AtomicU8 = AtomicU8::new(0);
    /// The names the stand-in lookup was asked, in order.
    static ASKED: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());
    /// The object the stand-in answers for the title's own name.
    const TITLES_CLASS: usize = 0x7171;
    /// The object it answers for a name of ours that is found.
    const OUR_CLASS: usize = 0x0042;

    /// A value as the lookup writes it: its kind in the first word, an
    /// object's pointer at `VALUE_OBJECT_OFFSET_WORDS`.
    fn value(kind: u32, object: usize) -> [u32; 8] {
        let mut words = [0u32; 8];
        words[0] = kind;
        let pointer = object.to_le_bytes();
        for (word, bytes) in words[VALUE_OBJECT_OFFSET_WORDS..].iter_mut().zip(pointer.chunks(4)) {
            *word = u32::from_le_bytes(bytes.try_into().unwrap());
        }
        words
    }

    /// Stands in for the title's lookup: the title's own names are found;
    /// a name of ours gets [`ALTERNATE_ANSWER`] (0 found, 1 a null object,
    /// 2 a value of another kind).
    unsafe extern "system" fn stand_in(_vm: usize, _domain: usize, out: *mut u32, name: *const u8, len: u32) {
        // SAFETY: the name the hook passes, `len` bytes long.
        let name = unsafe { std::slice::from_raw_parts(name, len as usize) }.to_vec();
        let ours = LOOK_MARKERS.contains(&&*name);
        ASKED.lock().unwrap().push(name);
        let answer = match (ours, ALTERNATE_ANSWER.load(Ordering::Relaxed)) {
            (false, _) => value(VALUE_OBJECT, TITLES_CLASS),
            (true, 0) => value(VALUE_OBJECT, OUR_CLASS),
            (true, 1) => value(VALUE_OBJECT, 0),
            (true, _) => value(0, 0),
        };
        // SAFETY: the test's answer buffer, as long as `answer`.
        unsafe { std::ptr::copy_nonoverlapping(answer.as_ptr(), out, answer.len()) };
    }

    #[test]
    fn a_lookup_of_ours_that_finds_no_class_falls_back_to_the_titles_name() {
        struct RestoreLookup(usize);
        impl Drop for RestoreLookup {
            fn drop(&mut self) {
                CLASS_LOOKUP.store(self.0, Ordering::Release);
            }
        }
        let _restore =
            RestoreLookup(CLASS_LOOKUP.swap(stand_in as *const () as usize, Ordering::AcqRel));
        // The live icons' probe is always looked up as a name of ours.
        let asked = LOOK_PROBE;
        let object = |out: &[u32; 8]| {
            let mut pointer = [0u8; 8];
            for (bytes, word) in pointer.chunks_mut(4).zip(&out[VALUE_OBJECT_OFFSET_WORDS..]) {
                bytes.copy_from_slice(&word.to_le_bytes());
            }
            usize::from_le_bytes(pointer)
        };
        for (answer, expected, calls) in [(0, OUR_CLASS, 1), (1, TITLES_CLASS, 2), (2, TITLES_CLASS, 2)] {
            ALTERNATE_ANSWER.store(answer, Ordering::Relaxed);
            ASKED.lock().unwrap().clear();
            let mut out = [0u32; 8];
            // SAFETY: a value buffer of eight words and a name of `asked.len()` bytes.
            unsafe { class_lookup(0, 0, out.as_mut_ptr(), asked.as_ptr(), asked.len() as u32) };
            let names = ASKED.lock().unwrap().clone();
            assert_eq!(names.len(), calls, "answer {answer}: {names:?}");
            assert!(LOOK_MARKERS.contains(&&*names[0]), "ours is asked first");
            if calls == 2 {
                assert_eq!(names[1], asked, "then the title's own name");
            }
            assert_eq!(object(&out), expected, "answer {answer}");
        }
    }

    #[test]
    fn only_an_object_with_a_pointer_counts_as_a_found_class() {
        // SAFETY: null, or values of eight words.
        unsafe {
            assert!(!holds_object(std::ptr::null()));
            assert!(holds_object(value(VALUE_OBJECT, OUR_CLASS).as_ptr()));
            assert!(!holds_object(value(VALUE_OBJECT, 0).as_ptr()));
            assert!(!holds_object(value(0, OUR_CLASS).as_ptr()));
            assert!(!holds_object(value(VALUE_OBJECT | 0x20, 0).as_ptr()));
        }
    }
}
