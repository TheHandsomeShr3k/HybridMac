//! What goes over the line: the entries by number, and a struct of 64-bit
//! words for each, which Win64 and ARM64 lay out alike. Both ends are built
//! from this file; [`VERSION`] tells two different builds apart.

/// Raised with every change to this file or to what an entry does.
pub const VERSION: u64 = 4;

/// The entries of `__wine_unix_call_funcs`, by index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Call {
    Init = 0,
    Nop = 1,
    OpusNew = 2,
    OpusDecode = 3,
    OpusReset = 4,
    OpusFree = 5,
    XmaNew = 6,
    XmaDecode = 7,
    XmaFlush = 8,
    XmaReset = 9,
    XmaFree = 10,
    BcUnpack = 11,
    XmaClone = 12,
    OpusClone = 13,
}

pub const ENTRIES: usize = 14;

/// [`Init::machine`]: what the library was built for.
pub const ARM64: u64 = 1;
pub const X86_64: u64 = 2;

/// Asked once, before anything else: is this the library? It gets the values
/// our decoders have from the system's `cos`, `sin` and `pow`, and decodes with
/// them: its own need not round the same way.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Init {
    /// In: the caller's [`VERSION`]. The library leaves everything else
    /// alone unless it is its own.
    pub version: u64,
    /// Out: [`ARM64`] or [`X86_64`].
    pub machine: u64,
    /// In: `crate::opus::table_values`, f32.
    pub opus_tables: u64,
    pub opus_values: u64,
    /// In: `winmac_formats::xma::table_values`, u64.
    pub xma_tables: u64,
    pub xma_values: u64,
    /// Out: 1 where the decoder now has exactly these.
    pub opus_ok: u64,
    pub xma_ok: u64,
    pub ok: u64,
}

/// A new decoder, or `handle` 0.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct New {
    pub rate: u64,
    pub channels: u64,
    pub handle: u64,
}

/// [`Call::OpusReset`], [`Call::OpusFree`], [`Call::XmaReset`], [`Call::XmaFree`],
/// and [`Call::Nop`], which does nothing with it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Handle {
    pub handle: u64,
}

/// [`Call::OpusClone`], [`Call::XmaClone`]: another decoder that goes on from
/// where this one is.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Another {
    pub handle: u64,
    /// In: 0, or a decoder of the same kind to write over. Out: its handle.
    pub other: u64,
}

/// One packet into `room` f32 at `pcm`, at most `frames` frames.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct OpusDecode {
    pub handle: u64,
    pub packet: u64,
    pub packet_bytes: u64,
    pub frames: u64,
    pub pcm: u64,
    pub room: u64,
    /// Out: the frames decoded.
    pub decoded: u64,
    /// Out: 1 for a packet decoded, 0 for one that is none.
    pub ok: u64,
}

/// One XMA frame of `bits` bits, or with no `data` the overlap at a
/// stream's end ([`Call::XmaFlush`]), into `room` i16 at `pcm`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct XmaDecode {
    pub handle: u64,
    pub data: u64,
    pub data_bytes: u64,
    pub bits: u64,
    pub pcm: u64,
    pub room: u64,
    /// Out: the samples written, also where the frame did not decode.
    pub samples: u64,
    pub ok: u64,
    /// Out: why not, as text of the library's.
    pub why: u64,
    pub why_bytes: u64,
}

/// BCPack of format `bc` with the built-in tables.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BcUnpack {
    pub bc: u64,
    pub src: u64,
    pub src_bytes: u64,
    pub dst: u64,
    pub dst_bytes: u64,
    pub ok: u64,
    pub why: u64,
    pub why_bytes: u64,
}
