//! The words of `rt_late.rs`: a title's instance table read twice, compared and taken over. Plain words, no device.

/// What of an instance changed between two readings of its 16 words.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Changed {
    /// Instances with any difference.
    pub(super) any: u64,
    /// Words 0 to 11.
    pub(super) transform: u64,
    /// Word 12: the user's number and the mask.
    pub(super) id: u64,
    /// Word 13: the record number and the flags.
    pub(super) record: u64,
    /// Words 14 and 15: the bottom level's address.
    pub(super) bottom: u64,
    /// The first of them.
    pub(super) first: Option<usize>,
}

/// Compares two readings from word `from` on (12: without the transforms).
pub(super) fn differ(old: &[[u32; 16]], new: &[[u32; 16]], from: usize) -> Changed {
    let mut c = Changed::default();
    for (i, (a, b)) in old.iter().zip(new).enumerate() {
        if a[from..] == b[from..] {
            continue;
        }
        c.any += 1;
        c.transform += u64::from(from < 12 && a[from..12] != b[from..12]);
        c.id += u64::from(a[12] != b[12]);
        c.record += u64::from(a[13] != b[13]);
        c.bottom += u64::from(a[14..] != b[14..]);
        c.first.get_or_insert(i);
    }
    c
}

/// A Metal instance record as words: the transform (0 to 11), the options, the mask, the table, the user's number, the
/// bottom level's resource ID (16 and 17).
pub(super) type Words = [u32; 18];

/// Takes what changed from `read` to `now` into a build's `records` and `contributions`, as they are written when the
/// build is recorded, and into `read`. An instance whose bottom level is another now, and one that stands for no bottom
/// level (`stand`: the stand-in's resource ID), keep what they have. How many were taken.
pub(super) fn take(contributions: &mut [u32], records: &mut [Words], read: &mut [[u32; 16]], now: &[[u32; 16]], stand: u64) -> u64 {
    let mut taken = 0;
    for (((contribution, record), old), new) in contributions.iter_mut().zip(records).zip(read).zip(now) {
        let bottom = u64::from(record[16]) | u64::from(record[17]) << 32;
        if old == new || old[14..] != new[14..] || bottom == stand {
            continue;
        }
        record[..12].copy_from_slice(&new[..12]);
        record[12] = (new[13] >> 24) & 0xF;
        record[13] = new[12] >> 24;
        record[15] = new[12] & 0x00FF_FFFF;
        *contribution = new[13] & 0x00FF_FFFF;
        *old = *new;
        taken += 1;
    }
    taken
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

    const STAND: u64 = 0x1_0000_0007;

    fn instance(r: &mut Rng) -> [u32; 16] {
        let mut d: [u32; 16] = std::array::from_fn(|_| r.next() as u32);
        // Every eighth names nothing.
        if r.below(8) == 0 {
            (d[14], d[15]) = (0, 0);
        }
        d
    }

    /// What `instances` writes for one instance (a bottom level's resource ID is its address here, plus one).
    fn written(d: &[u32; 16]) -> (u32, Words) {
        let at = u64::from(d[14]) | u64::from(d[15]) << 32;
        let (id, mask) = if at == 0 { (STAND, 0) } else { (at.wrapping_add(1), d[12] >> 24) };
        let mut w = [0; 18];
        w[..12].copy_from_slice(&d[..12]);
        (w[12], w[13], w[15]) = ((d[13] >> 24) & 0xF, mask, d[12] & 0x00FF_FFFF);
        (w[16], w[17]) = (id as u32, (id >> 32) as u32);
        (d[13] & 0x00FF_FFFF, w)
    }

    /// Two readings that are the same differ in nothing; each kind of word is counted as itself, and the transforms
    /// are left out where only the later words are asked about.
    #[test]
    fn a_change_is_counted_by_its_words() {
        let mut r = Rng(1);
        let old: Vec<[u32; 16]> = (0..100).map(|_| instance(&mut r)).collect();
        assert_eq!(differ(&old, &old, 0), Changed::default());
        let mut new = old.clone();
        new[7][3] ^= 1;
        new[9][12] ^= 1 << 30;
        new[9][13] ^= 5;
        new[50][15] ^= 1;
        assert_eq!(differ(&old, &new, 0), Changed { any: 3, transform: 1, id: 1, record: 1, bottom: 1, first: Some(7) });
        assert_eq!(differ(&old, &new, 12), Changed { any: 2, transform: 0, id: 1, record: 1, bottom: 1, first: Some(9) });
    }

    /// A build that took the changes is, byte for byte, the build of the table as it is now, but for the instances whose
    /// bottom level changed, which stay as they were.
    #[test]
    fn a_build_that_took_the_changes_is_the_build_of_the_later_table() {
        let mut r = Rng(2);
        let mut counts = [0u64; 3];
        for round in 0..2000 {
            let n = 1 + r.below(40) as usize;
            let old: Vec<[u32; 16]> = (0..n).map(|_| instance(&mut r)).collect();
            let mut new = old.clone();
            for d in &mut new {
                match r.below(6) {
                    0 => d[r.below(12) as usize] = r.next() as u32,
                    1 => d[12] = r.next() as u32,
                    2 => d[13] = r.next() as u32,
                    3 if round % 2 == 0 => d[14] = r.next() as u32 | 1,
                    4 => *d = std::array::from_fn(|k| if k < 14 { r.next() as u32 } else { d[k] }),
                    _ => {}
                }
            }
            let (mut contributions, mut records): (Vec<u32>, Vec<Words>) = old.iter().map(written).unzip();
            let mut read = old.clone();
            let taken = take(&mut contributions, &mut records, &mut read, &new, STAND);
            let mut expected = 0;
            for i in 0..n {
                let named = old[i][14] != 0 || old[i][15] != 0;
                let same = old[i][14..] == new[i][14..];
                let wanted = if named && same { written(&new[i]) } else { written(&old[i]) };
                assert_eq!((contributions[i], records[i]), wanted, "round {round}, instance {i}");
                assert_eq!(read[i], if named && same { new[i] } else { old[i] });
                expected += u64::from(named && same && old[i] != new[i]);
                counts[usize::from(!named) + 2 * usize::from(named && !same)] += u64::from(old[i] != new[i]);
            }
            assert_eq!(taken, expected);
        }
        assert!(counts.iter().all(|&c| c > 1000), "{counts:?}");
    }
}
