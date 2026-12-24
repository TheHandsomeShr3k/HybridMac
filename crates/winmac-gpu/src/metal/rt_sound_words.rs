// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
//! The words of `rt_sound.rs`: instance records made harmless. Plain words, no device.

/// The largest magnitude a matrix may hold, as bits (100,000, as for `WINMAC_METAL_RT_SANITIZE_TRANSFORM`).
const MOST: u32 = 100_000.0f32.to_bits();

/// A finite float of at most [`MOST`] either way: as whole numbers, a float's bits without the sign grow with it, and
/// those of no number come last.
#[inline]
pub(super) fn sound(bits: u32) -> bool {
    bits & 0x7fff_ffff <= MOST
}

/// The matrix of an instance no ray meets: `t` itself where every float is [`sound`], else no turn and no scale at its
/// place, a coordinate that is not sound at 0. Never one without an inverse where the title's was broken.
pub(super) fn still(t: &[u32; 12]) -> [u32; 12] {
    if t.iter().all(|&b| sound(b)) {
        return *t;
    }
    const ONE: u32 = 1.0f32.to_bits();
    let at = |i: usize| if sound(t[i]) { t[i] } else { 0 };
    [ONE, 0, 0, at(3), 0, ONE, 0, at(7), 0, 0, ONE, at(11)]
}

/// A Metal instance record as words: the transform (0 to 11), the options, the mask (13), the table, the user's number,
/// the bottom level's resource ID (16 and 17).
pub(super) type Words = [u32; 18];

/// Every record that names one of `ids` names the stand-in instead and is masked out. How many were.
pub(super) fn hide(records: &mut [Words], ids: &[u64], stand: u64) -> u64 {
    let mut hidden = 0;
    for r in records {
        let bottom = u64::from(r[16]) | u64::from(r[17]) << 32;
        if ids.contains(&bottom) {
            r[13] = 0;
            r[16] = stand as u32;
            r[17] = (stand >> 32) as u32;
            hidden += 1;
        }
    }
    hidden
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
            (self.0 ^ (self.0 >> 29)).wrapping_mul(0xbf58_476d_1ce4_e5b9) ^ (self.0 >> 32)
        }

        fn below(&mut self, n: u64) -> u64 {
            (self.next() >> 8) % n
        }
    }

    /// Said without the bits: the float's own answers.
    fn plain(b: u32) -> bool {
        let f = f32::from_bits(b);
        f.is_finite() && f.abs() <= 100_000.0
    }

    #[test]
    fn a_word_is_sound_where_the_float_says_so() {
        for b in [0u32, 1, 0x8000_0000, 0x47C3_5000, 0x47C3_5001, 0xC7C3_5000, 0xC7C3_5001, 0x7F7F_FFFF, 0x7F80_0000, 0xFF80_0000, 0x7F80_0001, 0x7FC0_0000, u32::MAX] {
            assert_eq!(sound(b), plain(b), "{b:#x}");
        }
        // Every 37th word there is.
        for i in 0..(u32::MAX / 37) {
            let b = i * 37;
            assert_eq!(sound(b), plain(b), "{b:#x}");
        }
    }

    #[test]
    fn a_sound_matrix_keeps_every_bit_and_a_broken_one_becomes_harmless() {
        let mut r = Rng(5);
        let (mut same, mut made) = (0u64, 0u64);
        for _ in 0..5_000_000 {
            let odd = r.below(3);
            let t: [u32; 12] = std::array::from_fn(|_| match r.below(24) {
                0 if odd > 0 => [0x7F80_0000, 0xFFC0_0000, 0x7800_0001, 0x47C3_5001, 0][r.below(5) as usize],
                1 if odd > 1 => r.next() as u32,
                _ => ((r.below(200_000) as f32 - 100_000.0) * 0.999).to_bits(),
            });
            let s = still(&t);
            if t.iter().all(|&b| plain(b)) {
                assert_eq!(s, t);
                same += 1;
            } else {
                assert!(s.iter().all(|&b| plain(b)));
                let m = s.map(f32::from_bits);
                // Its inverse is there: the determinant is 1.
                assert_eq!((m[0], m[5], m[10], m[1], m[2], m[4], m[6], m[8], m[9]), (1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0));
                for i in [3, 7, 11] {
                    assert_eq!(s[i], if plain(t[i]) { t[i] } else { 0 });
                }
                made += 1;
            }
        }
        assert!(same > 1_000_000 && made > 1_000_000, "{same} {made}");
    }

    #[test]
    fn only_records_that_name_an_unbuilt_level_change() {
        let mut r = Rng(9);
        let stand = 0x1_0000_0007u64;
        let mut hidden = 0;
        for _ in 0..2_000 {
            let n = r.below(300) as usize;
            let of = r.below(40) + 1;
            let old: Vec<Words> = (0..n)
                .map(|_| {
                    let mut w: Words = std::array::from_fn(|_| r.next() as u32);
                    let id = (r.below(of) + 1) * 0x1_0000_0100;
                    (w[16], w[17]) = (id as u32, (id >> 32) as u32);
                    w
                })
                .collect();
            let ids: Vec<u64> = (0..r.below(4)).map(|_| (r.below(of) + 1) * 0x1_0000_0100).collect();
            let mut new = old.clone();
            let count = hide(&mut new, &ids, stand);
            let mut seen = 0;
            for (a, b) in old.iter().zip(&new) {
                let id = u64::from(a[16]) | u64::from(a[17]) << 32;
                if ids.contains(&id) {
                    seen += 1;
                    assert_eq!((b[13], b[16], b[17]), (0, stand as u32, (stand >> 32) as u32));
                    assert_eq!((&a[..13], &a[14..16]), (&b[..13], &b[14..16]));
                } else {
                    assert_eq!(a, b);
                }
            }
            assert_eq!(count, seen);
            hidden += seen;
        }
        assert!(hidden > 1_000);
    }
}
