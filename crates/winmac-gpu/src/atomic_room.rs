//! mac (`WINMAC_METAL_ATOMIC_ROOM=1|2`, off unless set): how much memory of
//! nobody's lies behind a texture of 8 or 16 bits a texel that shaders write.
//!
//! The title's programs do whole-number atomics (OR, minimum) on flat
//! textures. D3D12 and Metal have them on formats of 32 bits a texel only,
//! and nothing stops a program on a smaller one. What happens then is the
//! GPU's: on one of Apple's family 10 nothing is written outside the texture
//! (measured here). On one of family 9 the address of a texel is that of a
//! texture of 32 bits a texel at the same place (reported for an M4; the count
//! of words behind the texture and how far they reach come out exactly so for
//! 8 and for 16 bits), so of an 8-bit texture more than half of the writes
//! land behind it, in whatever lies there: another texture, or what the GPU
//! runs from.
//!
//! The switch changes no format, no program and no contents. It gives such a
//! texture room behind it ([`room`]) that is asked of Metal with it and holds
//! nothing, so that a wrong address stays inside.
//!
//! **How far a wrong address can be.** It is made of a base and an offset, and
//! both only add. The base is the texture's start, or the start of a level or a
//! slice of it in its own layout: inside the texture. The offset is one inside
//! the same texture with 32 bits a texel, laid out as such, or the texel's
//! place in the texture's own layout times 32 bits. So it stays below the
//! texture's own size and the larger of the two ([`room`]), whichever way a
//! GPU goes about it, for a view of one level or slice as for one of all, and
//! never lies before the texture.
//!
//! **Which textures** ([`per_word`]): every one of the title's of 8 or 16 bits a
//! texel made with shader write, not only those of whole numbers. One Metal
//! texture stands for all the title's textures of one size and shape at one
//! address, whatever the format (`crate::resource::memory_key`), and a view of
//! whole numbers can be made of any of them. With `2` also the writable planes
//! of depth textures (`crate::metal::texture::DepthTwin`): hundreds of MiB, for
//! planes nothing is known to do atomics on.
//!
//! Plain std, so its tests run everywhere; `crate::metal::room` asks Metal.

/// What `WINMAC_METAL_ATOMIC_ROOM` asks for: 0 nothing, 1 room behind the
/// title's textures, 2 behind the writable planes of depth textures too.
pub(crate) fn level(value: Option<&str>) -> u8 {
    match value.map(str::trim) {
        None | Some("" | "0") => 0,
        Some("2") => 2,
        Some(_) => 1,
    }
}

/// How many texels of Metal pixel format `format` go into 32 bits: 4 or 2 for
/// the formats of 8 and 16 bits a shader can write, 0 for every other.
pub(crate) fn per_word(format: u64) -> u64 {
    match format {
        // R8 as UNORM, SNORM, UINT, SINT.
        10 | 12..=14 => 4,
        // R16 as UNORM, SNORM, UINT, SINT, FLOAT; RG8 as UNORM, SNORM, UINT, SINT.
        20 | 22..=25 | 30 | 32..=34 => 2,
        _ => 0,
    }
}

/// Whether DXGI format `dxgi` is one 8- or 16-bit channel of whole numbers or
/// of no type: what a program's atomics are bound with (for the log).
pub(crate) fn whole(dxgi: u32) -> bool {
    matches!(dxgi, 53 | 57 | 59 | 60 | 62 | 64)
}

/// The bytes kept free behind a texture that takes `own` bytes, as `wide` would
/// be taken with 32 bits a texel, [`per_word`] texels of its own to 32 bits.
pub(crate) fn room(own: u64, wide: u64, per_word: u64) -> u64 {
    wide.max(own.saturating_mul(per_word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_unless_asked_for() {
        for off in [None, Some(""), Some("0"), Some(" 0 ")] {
            assert_eq!(level(off), 0, "{off:?}");
        }
        assert_eq!((level(Some("1")), level(Some("on")), level(Some(" 2 "))), (1, 1, 2));
    }

    #[test]
    fn room_is_the_wide_texture_and_the_multiple_of_its_own() {
        const K: u64 = 1 << 10;
        // 8 bits: never less than four times its own; 16 bits: twice.
        assert_eq!(room(96 * K, 240 * K, per_word(13)), 384 * K);
        assert_eq!(room(144 * K, 240 * K, per_word(23)), 288 * K);
        // The wide one takes more than the multiple (small ones, and where a layout rounds up).
        assert_eq!(room(16 * K, 80 * K, 4), 80 * K);
        assert_eq!(room(u64::MAX / 2, 1, 4), u64::MAX, "no wrap round");
    }

    #[test]
    fn whole_number_formats_and_those_of_no_type() {
        // R8 and R16, typeless, UINT and SINT; not UNORM, FLOAT, RG8 or 32 bits.
        assert_eq!((40..70).filter(|&f| whole(f)).collect::<Vec<_>>(), vec![53, 57, 59, 60, 62, 64]);
        for wide in [1, 11, 40, 42, 43, 53, 54, 55, 63, 70, 103, 250, 252, 260] {
            assert_eq!(per_word(wide), 0, "Metal format {wide}");
        }
    }

    /// A model of the GPU's layout: tiles of 16 KiB, square or twice as wide as
    /// high, in rows; inside a tile the bits of x and y in turn. Each level
    /// starts at a tile, and each slice holds all levels.
    struct Layout {
        bytes: u64,
        tile: (u64, u64),
        /// By level: where it starts in a slice, its size, its tiles a row.
        levels: Vec<(u64, (u64, u64), u64)>,
        slice: u64,
        slices: u64,
    }

    const TILE: u64 = 16 << 10;

    impl Layout {
        fn new(bytes: u64, (w, h): (u64, u64), levels: u32, slices: u64) -> Layout {
            let tile = match bytes {
                1 => (128, 128),
                2 => (128, 64),
                _ => (64, 64),
            };
            let mut at = 0;
            let levels = (0..levels)
                .map(|l| {
                    let size = ((w >> l).max(1), (h >> l).max(1));
                    let row = size.0.div_ceil(tile.0);
                    let level = (at, size, row);
                    at += row * size.1.div_ceil(tile.1) * TILE;
                    level
                })
                .collect();
            Layout { bytes, tile, levels, slice: at, slices }
        }

        fn size(&self) -> u64 {
            self.slice * self.slices
        }

        fn base(&self, level: usize, slice: u64) -> u64 {
            slice * self.slice + self.levels[level].0
        }

        /// The texel's place in its level, in texels.
        fn texel(&self, level: usize, x: u64, y: u64) -> u64 {
            let (tw, th) = self.tile;
            let (mut place, mut at) = (0, 0);
            for bit in 0..7 {
                for (v, side) in [(x % tw, tw), (y % th, th)] {
                    if 1 << bit < side {
                        place |= (v >> bit & 1) << at;
                        at += 1;
                    }
                }
            }
            (y / th * self.levels[level].2 + x / tw) * tw * th + place
        }
    }

    /// The words written behind a texture of `bytes` a texel by one atomic on every
    /// texel, and the end of the last, when the GPU takes it for one of 32 bits.
    fn behind(bytes: u64, w: u64, h: u64) -> (u64, u64) {
        let (own, wide) = (Layout::new(bytes, (w, h), 1, 1), Layout::new(4, (w, h), 1, 1));
        let ends = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| wide.texel(0, x, y) * 4 + 4);
        let past: Vec<u64> = ends.filter(|&end| end > own.size()).map(|end| end - own.size()).collect();
        (past.len() as u64, past.iter().copied().max().unwrap_or(0))
    }

    /// What a small test program outside any title is reported to have counted on an M4 (a texture of 5 by 3 tiles
    /// with 32 bits a texel) comes out of the model: the address is the 32-bit one, from the texture's start.
    #[test]
    fn the_model_gives_the_published_counts() {
        assert_eq!(Layout::new(1, (320, 180), 1, 1).size(), 96 << 10);
        assert_eq!(Layout::new(2, (320, 180), 1, 1).size(), 144 << 10);
        assert_eq!(Layout::new(4, (320, 180), 1, 1).size(), 240 << 10);
        let kib = |(words, end): (u64, u64)| (words, end.div_ceil(1 << 10));
        assert_eq!(kib(behind(1, 320, 180)), (33024, 144));
        assert_eq!(kib(behind(2, 320, 180)), (20736, 96));
        assert_eq!(kib(behind(4, 320, 180)), (0, 0));
    }

    /// Whatever the base (the texture, a level, a slice, both) and whichever way the offset is made, a wrong address
    /// ends inside the texture and its room.
    #[test]
    fn no_wrong_address_leaves_the_room() {
        let shapes = [(1, 1), (7, 300), (64, 64), (65, 65), (128, 128), (129, 1), (320, 180), (513, 257), (1000, 30)];
        for (w, h) in shapes {
            for (levels, slices) in [(1, 1), (1, 6), (3, 1), (5, 4)] {
                for bytes in [1, 2] {
                    let own = Layout::new(bytes, (w, h), levels, slices);
                    let wide = Layout::new(4, (w, h), levels, slices);
                    let end = own.size() + room(own.size(), wide.size(), 4 / bytes);
                    let mut far = 0;
                    for level in 0..levels as usize {
                        let (_, (lw, lh), _) = own.levels[level];
                        // The last texel of a tile or of the level is the farthest of its tile.
                        let last = |n: u64, tile: u64| (0..n).filter(move |v| v % tile == tile - 1 || *v == n - 1);
                        for y in last(lh, 64) {
                            for x in last(lw, 64) {
                                for slice in [0, slices - 1] {
                                    let (as_wide, as_own) = (wide.texel(level, x, y) * 4, own.texel(level, x, y) * 4);
                                    far = [
                                        // All of it as a 32-bit texture.
                                        wide.base(level, slice) + as_wide,
                                        // The level's and slice's start as they are, the texel as in a 32-bit one.
                                        own.base(level, slice) + as_wide,
                                        // The slice's start as it is, the level and texel as in a 32-bit one.
                                        slice * own.slice + wide.base(level, 0) + as_wide,
                                        // The texel's own place, times 32 bits.
                                        own.base(level, slice) + as_own,
                                        // The byte offset of the whole, times 32 bits.
                                        own.base(level, slice) * (4 / bytes) + as_own,
                                    ]
                                    .into_iter()
                                    .fold(far, u64::max);
                                }
                            }
                        }
                    }
                    assert!(own.bytes == bytes && far + 4 <= end, "{w}x{h}, {levels} levels, {slices} slices, {bytes} bytes: {far} of {end}");
                }
            }
        }
    }
}
