// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
//! mac: whether a pipeline draws right into the colour targets a pass has, and what it is made of again if not.
//!
//! The title does not always draw into the formats it made a pipeline for: one that was made for one format of
//! 32 bits copies a picture into a target of another. Whoever reads the target reads it in the target's format,
//! but Metal believes the pipeline. A pixel lies in the chip's tile memory the way the pipeline's formats say, and
//! is stored from there the way the pass's say, without an error: the colours are wrong. So such a draw needs the
//! pipeline a second time, made for the targets it has.
//!
//! What fits and what does not was measured on an M5 Pro under macOS 27, with Metal 3 and with Metal 4. The
//! rules alone, without Metal (`super::make`, `super::metal`), so that their tests run everywhere.

/// Colour formats (`MTLPixelFormat`), a byte for each of eight targets, the first one lowest. 0: no target.
pub(crate) type Formats = u64;

const RG11B10_FLOAT: u64 = 92;
const RGB9E5_FLOAT: u64 = 93;
/// The first format for depth. It and those above it are for depth and stencil, some do not fit a byte.
const DEPTH16: u64 = 250;

pub(super) fn packed(formats: impl IntoIterator<Item = u64>) -> Formats {
    formats.into_iter().take(8).enumerate().fold(0, |all, (i, format)| all | format.min(0xff) << (8 * i))
}

/// The numbers in `formats` up to the last target, for the log.
pub(super) fn listed(formats: Formats) -> Vec<u8> {
    formats.to_le_bytes()[..8 - formats.leading_zeros() as usize / 8].to_vec()
}

/// All bits of the targets up to the last one that `counts`.
fn up_to_last(counts: impl Fn(usize) -> bool) -> u64 {
    (0..8).rev().find(|&i| counts(i)).map_or(0, |i| u64::MAX >> (56 - 8 * i))
}

/// RGBA8 and BGRA8, and the two as sRGB, lie in tile memory alike: a pipeline for one draws right into the other.
fn alike(formats: Formats) -> Formats {
    packed(formats.to_le_bytes().map(|format| match format {
        80 => 70,
        81 => 71,
        _ => format.into(),
    }))
}

/// The colour targets of a pass.
#[derive(Clone, Copy, Default)]
pub(crate) struct Bound {
    /// What a pipeline that does not fit is made again for ([`version`]).
    pub(super) formats: Formats,
    alike: Formats,
    slots: u64,
}

impl Bound {
    pub(crate) fn new(formats: impl IntoIterator<Item = u64>) -> Bound {
        let formats = packed(formats);
        Bound { formats, alike: alike(formats), slots: up_to_last(|i| formats.to_le_bytes()[i] != 0) }
    }
}

/// The colour targets a pipeline was made for.
#[derive(Clone, Copy, Default)]
pub(crate) struct Made {
    alike: Formats,
    /// Those whose formats matter, all bits of each; none for a pipeline that writes no colour.
    slots: u64,
}

impl Made {
    /// By the pipeline's formats and blend words (`crate::metal::blend_word`). A target it writes comes out right
    /// if that one and all before it have its formats. If it writes all its targets and needs nothing of what they
    /// held, further targets behind them matter too: they get garbage otherwise. And two formats change what a
    /// target holds even where the pipeline does not write it.
    pub(crate) fn new(colors: &[u64; 8], blend: &[u64; 8]) -> Made {
        let written = |i: usize| colors[i] != 0 && blend[i] >> 27 & 15 != 0;
        let covers = (0..8).all(|i| colors[i] == 0 || written(i) && !needs_target(blend[i], colors[i]));
        let slots = up_to_last(|i| written(i) || matches!(colors[i], RG11B10_FLOAT | RGB9E5_FLOAT));
        Made { alike: alike(packed(*colors)), slots: if covers && slots != 0 { u64::MAX } else { slots } }
    }

    /// Whether it draws right into `bound`.
    #[inline]
    pub(crate) fn fits(self, bound: Bound) -> bool {
        (self.alike ^ bound.alike) & self.slots & bound.slots == 0
    }
}

/// The formats and blend words of a pipeline with these `colors` and `blend` words, made again for a pass with
/// targets of `formats`: for all of them, because it may write over one it does not know ([`Made::new`]). It
/// writes nothing into a target the pipeline did not have or did not write. `None` where Metal refuses the
/// pipeline or, worse, ends the process: a target with another kind of number, a single channel of a format whose
/// channels share an exponent, and a depth texture seen as a colour target.
pub(super) fn version(colors: &[u64; 8], blend: &[u64; 8], formats: Formats) -> Option<([u64; 8], [u64; 8])> {
    let now = formats.to_le_bytes().map(u64::from);
    let mask = |i: usize| blend[i] >> 27 & 15;
    let writes = |i: usize| colors[i] != 0 && now[i] != 0 && mask(i) != 0;
    let takes = |i| kind(colors[i]) == kind(now[i]) && (now[i] != RGB9E5_FLOAT || mask(i) == 15);
    let can = |i| now[i] < DEPTH16 && (!writes(i) || takes(i));
    // Metal takes blending with the pixel program's second colour for one target alone, and ends the process at
    // two. As that one is blended, the others stay as they are.
    let alone = writes(0) && second_colour(blend[0]);
    (0..8).all(can).then(|| {
        let of = |i: usize| (if alone && i > 0 { 0 } else { now[i] }, if writes(i) { blend[i] } else { 0 });
        (std::array::from_fn(|i| of(i).0), std::array::from_fn(|i| of(i).1))
    })
}

/// Whether blending needs what a target of `format` held: for a factor of its own, for one of the other side's, or
/// for the smaller or larger of the two. By the colours, and by alpha where there is nothing else.
fn needs_target(blend: u64, format: u64) -> bool {
    const A8: u64 = 1;
    let part = blend >> if format == A8 { 14 } else { 1 };
    blend & 1 != 0 && (part >> 5 & 31 != 0 || matches!(part & 31, 6..=10) || part >> 10 & 7 > 2)
}

/// Whether a blend word reads the pixel program's second colour (`MTLBlendFactorSource1Color` to
/// `OneMinusSource1Alpha`), as the bridge looks for it.
fn second_colour(blend: u64) -> bool {
    blend & 1 != 0 && [1, 6, 14, 19].iter().any(|at| matches!(blend >> at & 31, 15..=18))
}

/// What a program writes into `format`: floats (0), unsigned (1) or signed integers (2).
fn kind(format: u64) -> u8 {
    match format {
        13 | 23 | 33 | 53 | 63 | 73 | 91 | 103 | 113 | 123 => 1,
        14 | 24 | 34 | 54 | 64 | 74 | 104 | 114 | 124 => 2,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A8: u64 = 1;
    const R8: u64 = 10;
    const RGBA8: u64 = 70;
    const RGBA8_SRGB: u64 = 71;
    const BGRA8: u64 = 80;
    const BGRA8_SRGB: u64 = 81;
    const RGB10A2: u64 = 90;
    const RG11B10: u64 = 92;
    const RGBA16: u64 = 115;

    /// Blend words: all channels over what is there, all channels added to it, blended without it, and nothing
    /// written.
    const PLAIN: u64 = 15 << 27 | 1 << 14 | 1 << 1;
    const BLENDED: u64 = PLAIN | 1 << 19 | 1 << 6 | 1;
    const REPLACED: u64 = PLAIN | 1;
    const NOTHING: u64 = PLAIN & !(15 << 27);

    fn arrays(targets: &[(u64, u64)]) -> ([u64; 8], [u64; 8]) {
        let of = |i: usize| targets.get(i).copied().unwrap_or_default();
        (std::array::from_fn(|i| of(i).0), std::array::from_fn(|i| of(i).1))
    }

    fn made(targets: &[(u64, u64)]) -> Made {
        let (colors, blend) = arrays(targets);
        Made::new(&colors, &blend)
    }

    /// The cases follow measurements on the GPU: drawn with the pipeline as it is and with one made for the
    /// targets, compared texel by texel.
    #[test]
    fn a_pipeline_fits_where_metal_draws_the_same_with_it() {
        let right: &[(&str, &[(u64, u64)], &[u64])] = &[
            ("the same formats", &[(RGBA8, PLAIN), (RGBA16, BLENDED)], &[RGBA8, RGBA16]),
            ("other order of the channels", &[(RGBA8, PLAIN), (BGRA8_SRGB, PLAIN)], &[BGRA8, RGBA8_SRGB]),
            ("no targets left at the end", &[(RGBA8, PLAIN), (RGBA16, PLAIN), (R8, PLAIN)], &[RGBA8]),
            ("a further target behind a blended one", &[(RGBA8, BLENDED)], &[RGBA8, RGBA16]),
            ("a further target, one of two blended", &[(RGBA8, PLAIN), (RGBA8, BLENDED)], &[RGBA8, RGBA8, RGBA16]),
            ("a further target, its own last not written", &[(RGBA8, PLAIN), (RGBA8, NOTHING)], &[RGBA8, RGBA8, RGBA16]),
            ("another format at the end, not written", &[(RGBA8, PLAIN), (RGBA16, NOTHING)], &[RGBA8, RG11B10]),
            ("nothing written", &[(RGB10A2, NOTHING)], &[RG11B10, RGBA16]),
            ("no formats", &[], &[RGBA8, RGBA16]),
        ];
        let wrong: &[(&str, &[(u64, u64)], &[u64])] = &[
            ("the picture that came out in wrong colours", &[(RGB10A2, PLAIN)], &[RG11B10]),
            ("and back", &[(RG11B10, PLAIN)], &[RGB10A2]),
            ("blended", &[(RGB10A2, BLENDED)], &[RG11B10]),
            ("linear for sRGB", &[(RGBA8, PLAIN)], &[RGBA8_SRGB]),
            ("another size", &[(RGBA8, PLAIN)], &[RGBA16]),
            ("the second one", &[(RGBA8, PLAIN), (RGB10A2, PLAIN)], &[RGBA8, RG11B10]),
            ("two in the other order", &[(RGBA8, PLAIN), (RGBA16, PLAIN)], &[RGBA16, RGBA8]),
            ("the first one missing", &[(RGBA8, PLAIN), (RGBA8, PLAIN)], &[0, RGBA8]),
            ("the first one missing, never written", &[(RGBA8, NOTHING), (RGBA8, BLENDED)], &[0, RGBA8]),
            ("one more in front", &[(0, 0), (RGBA8, PLAIN)], &[RGBA16, RGBA8]),
            ("another size in front, never written", &[(RGBA16, NOTHING), (RGBA8, PLAIN)], &[RGBA8, RGBA8]),
            ("a further target behind plain ones", &[(RGBA8, PLAIN)], &[RGBA8, RGBA16]),
            ("a further target behind one blended without what it held", &[(RGBA8, REPLACED)], &[RGBA8, RGBA16]),
            ("the same where only alpha counts", &[(A8, REPLACED | 1 << 6)], &[A8, RGBA16]),
            ("floats of 11 bits at the end, not written", &[(RGBA8, PLAIN), (RG11B10, NOTHING)], &[RGBA8, RGBA8]),
        ];
        for (fits, lines) in [(true, right), (false, wrong)] {
            for (what, pipeline, pass) in lines {
                assert_eq!(made(pipeline).fits(Bound::new(pass.iter().copied())), fits, "{what}");
            }
        }
        assert!(Made::default().fits(Bound::new([RGBA8; 8])), "a pipeline without a pixel program writes nothing");
        assert!(made(&[(RGBA8, PLAIN)]).fits(Bound::default()), "nor does a pass without targets take anything");
    }

    /// Made again, a pipeline has the targets of the pass, all of them. It blends and writes as before, and writes
    /// nothing into a target it did not have or did not write.
    #[test]
    fn a_version_has_the_targets_of_the_pass_and_the_rest_of_the_pipeline() {
        let again = |pipeline: &[(u64, u64)], pass: &[u64]| {
            let (colors, blend) = arrays(pipeline);
            let (colors, blend) = version(&colors, &blend, packed(pass.iter().copied())).expect("a version");
            assert_eq!(colors[pass.len()..], [0; 8][pass.len()..]);
            colors.into_iter().zip(blend).take(pass.len()).collect::<Vec<_>>()
        };
        assert_eq!(again(&[(RGB10A2, PLAIN)], &[RG11B10]), [(RG11B10, PLAIN)]);
        assert_eq!(again(&[(RGB10A2, BLENDED)], &[RG11B10, RGBA16]), [(RG11B10, BLENDED), (RGBA16, 0)]);
        assert_eq!(again(&[(RGBA8, PLAIN)], &[BGRA8, RGBA16]), [(BGRA8, PLAIN), (RGBA16, 0)]);
        assert_eq!(again(&[(RGBA8, PLAIN), (RGBA16, BLENDED)], &[0, RGBA16]), [(0, 0), (RGBA16, BLENDED)]);
        // Its own last target, which it does not write, and one behind a blended one that is missing.
        assert_eq!(again(&[(RGB10A2, PLAIN), (RGBA8, NOTHING)], &[RG11B10, RGBA8]), [(RG11B10, PLAIN), (RGBA8, 0)]);
        let blended = [(RGBA8, PLAIN), (RGBA8, BLENDED)];
        assert_eq!(again(&blended, &[RGBA8, 0, RGBA16]), [(RGBA8, PLAIN), (0, 0), (RGBA16, 0)]);
    }

    /// Whatever a pipeline and a pass have, with three targets each: made again for the pass, the pipeline fits.
    /// (One that forgets a target of the pass writes over it.)
    #[test]
    fn every_version_fits_its_pass() {
        const FORMATS: [u64; 4] = [0, RGBA8, RGB10A2, RG11B10];
        let targets: Vec<_> = FORMATS.iter().flat_map(|&f| [PLAIN, BLENDED, NOTHING].map(|word| (f, word))).collect();
        let three = |of: usize| (0..of.pow(3)).map(move |n| [n % of, n / of % of, n / of / of]);
        for pipeline in three(targets.len()).map(|p| p.map(|i| targets[i])) {
            let (colors, blend) = arrays(&pipeline);
            for pass in three(FORMATS.len()).map(|p| p.map(|i| FORMATS[i])) {
                let bound = Bound::new(pass);
                let (now, again) = version(&colors, &blend, bound.formats).expect("floats for floats");
                assert!(Made::new(&now, &again).fits(bound), "{pipeline:x?} for {pass:?}: {now:?} {again:x?}");
            }
        }
    }

    /// Blending needs what a target held for a factor of either side, or for the smaller of the two.
    #[test]
    fn blending_that_needs_what_the_target_held() {
        let word = |source: u64, target: u64, op: u64| REPLACED ^ (1 ^ source) << 1 | target << 6 | op << 11;
        // One and zero, the source's alpha and zero; one and one, the target's colour and zero, the smaller.
        let needs = [word(1, 0, 0), word(4, 0, 0), word(1, 1, 0), word(6, 0, 0), word(1, 0, 3)];
        assert_eq!(needs.map(|blend| needs_target(blend, RGBA8)), [false, false, true, true, true]);
        assert!(!needs_target(PLAIN | 1 << 6, RGBA8), "blending is off");
    }

    /// What ends the process, or what Metal refuses, is never asked of it.
    #[test]
    fn no_version_that_metal_does_not_take() {
        let (float, uint, sint) = (RGBA8, 73, 74);
        for (from, to, blend) in [(float, uint, BLENDED), (float, uint, PLAIN), (uint, sint, PLAIN), (sint, float, PLAIN)] {
            let (colors, blend) = arrays(&[(RGBA16, PLAIN), (from, blend)]);
            assert_eq!(version(&colors, &blend, packed([RGBA16, to])), None, "{from} as {to}");
        }
        // 32 unsigned bits as 4 unsigned bytes.
        assert!(version(&arrays(&[(53, PLAIN)]).0, &arrays(&[(53, PLAIN)]).1, 73).is_some());
        // Red alone, with a shared exponent; all channels or none are taken.
        let shared = |mask: u64| version(&arrays(&[(RG11B10, 0)]).0, &[mask << 27; 8], 93).is_some();
        assert_eq!([8, 14, 0, 15].map(shared), [false, false, true, true]);
        // A depth texture seen as a colour target, written or not: 16 bits, 32, and 32 with a stencil.
        for depth in [250, 252, 260] {
            let made = |pass: &[u64]| version(&[RGB10A2; 8], &[PLAIN; 8], packed(pass.iter().copied())).is_some();
            assert_eq!([&[depth][..], &[RG11B10, depth], &[RG11B10, 0]].map(made), [false, false, true], "{depth}");
        }
        // Into a target that is not written any numbers may go, but none are blended.
        let (colors, blend) = arrays(&[(RGB10A2, PLAIN), (float, NOTHING | 1)]);
        assert_eq!(version(&colors, &blend, packed([RG11B10, uint])), Some(arrays(&[(RG11B10, PLAIN), (uint, 0)])));
        // Blending with the pixel program's second colour (factor 15) is for one target alone.
        let second = BLENDED & !(31 << 6) | 15 << 6;
        let (colors, blend) = arrays(&[(RGB10A2, second)]);
        assert_eq!(version(&colors, &blend, packed([RG11B10, RGBA16])), Some(arrays(&[(RG11B10, second)])));
        assert_eq!(version(&colors, &blend, packed([0, RGBA16])), Some(arrays(&[(0, 0), (RGBA16, 0)])));
    }

    #[cfg(windows)]
    #[test]
    fn integer_formats_are_those_of_dxgi() {
        for dxgi in 1..=132 {
            let format = crate::metal::format::pixel(dxgi);
            let kind_of = match dxgi {
                3 | 12 | 17 | 25 | 30 | 36 | 42 | 50 | 57 | 62 => 1,
                4 | 14 | 18 | 32 | 38 | 43 | 52 | 59 | 64 => 2,
                _ => 0,
            };
            assert_eq!(kind(format), kind_of, "DXGI {dxgi}, Metal {format}");
            let depth = crate::metal::format::has_depth(format) || crate::metal::format::has_stencil(format);
            assert_eq!(format >= DEPTH16, depth, "DXGI {dxgi}, Metal {format}");
        }
    }
}
