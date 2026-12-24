//! Every stored translation is found by a blake3 digest: a build whose digests differ finds none of them, and the title
//! translates all its shaders again. The crate has code of its own for each kind of processor, and `vendor.py` switches
//! its NEON code on for ARM64EC. Here it is held against the algorithm written out plainly, for every length to two
//! chunks, around each chunk after that, and in pieces as the caches hash.

const IV: [u32; 8] = [0x6A09_E667, 0xBB67_AE85, 0x3C6E_F372, 0xA54F_F53A, 0x510E_527F, 0x9B05_688C, 0x1F83_D9AB, 0x5BE0_CD19];
const ORDER: [usize; 16] = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];
const CHUNK_START: u32 = 1;
const CHUNK_END: u32 = 2;
const PARENT: u32 = 4;
const ROOT: u32 = 8;

fn compress(cv: &[u32; 8], block: &[u32; 16], counter: u64, len: u32, flags: u32) -> [u32; 8] {
    let mut v = [0; 16];
    v[..8].copy_from_slice(cv);
    v[8..12].copy_from_slice(&IV[..4]);
    v[12..].copy_from_slice(&[counter as u32, (counter >> 32) as u32, len, flags]);
    let mut m = *block;
    for _ in 0..7 {
        let columns = [(0, 4, 8, 12), (1, 5, 9, 13), (2, 6, 10, 14), (3, 7, 11, 15)];
        let diagonals = [(0, 5, 10, 15), (1, 6, 11, 12), (2, 7, 8, 13), (3, 4, 9, 14)];
        for (i, (a, b, c, d)) in columns.into_iter().chain(diagonals).enumerate() {
            for (word, by, then) in [(m[2 * i], 16, 12), (m[2 * i + 1], 8, 7)] {
                v[a] = v[a].wrapping_add(v[b]).wrapping_add(word);
                v[d] = (v[d] ^ v[a]).rotate_right(by);
                v[c] = v[c].wrapping_add(v[d]);
                v[b] = (v[b] ^ v[c]).rotate_right(then);
            }
        }
        m = ORDER.map(|i| m[i]);
    }
    std::array::from_fn(|i| v[i] ^ v[i + 8])
}

/// The chaining value of `bytes`, which begin at chunk `first`; `root` is [`ROOT`] for the whole and 0 for a part.
fn tree(bytes: &[u8], first: u64, root: u32) -> [u32; 8] {
    if bytes.len() > 1024 {
        let left = bytes.len().div_ceil(1024).next_power_of_two() / 2 * 1024;
        let (l, r) = (tree(&bytes[..left], first, 0), tree(&bytes[left..], first + left as u64 / 1024, 0));
        return compress(&IV, &std::array::from_fn(|i| if i < 8 { l[i] } else { r[i - 8] }), 0, 64, PARENT | root);
    }
    let blocks = bytes.len().div_ceil(64).max(1);
    (0..blocks).fold(IV, |cv, i| {
        let part = &bytes[i * 64..bytes.len().min(i * 64 + 64)];
        let mut block = [0u8; 64];
        block[..part.len()].copy_from_slice(part);
        let words = std::array::from_fn(|w| u32::from_le_bytes(block[w * 4..w * 4 + 4].try_into().unwrap()));
        let flags = if i == 0 { CHUNK_START } else { 0 } | if i + 1 == blocks { CHUNK_END | root } else { 0 };
        compress(&cv, &words, first, part.len() as u32, flags)
    })
}

fn plain(bytes: &[u8]) -> [u8; 32] {
    let words = tree(bytes, 0, ROOT);
    std::array::from_fn(|i| words[i / 4].to_le_bytes()[i % 4])
}

#[test]
fn digests_are_those_of_the_plain_algorithm() {
    // The one digest everybody knows, so that the plain algorithm is the right one.
    let nothing = "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262";
    assert_eq!(blake3::Hash::from(plain(b"")).to_hex().as_str(), nothing);
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let bytes: Vec<u8> = (0..300_000).map(|_| next() as u8).collect();
    let around = (3..=70).flat_map(|chunk| [chunk * 1024 - 1, chunk * 1024, chunk * 1024 + 1]);
    let mut all = blake3::Hasher::new();
    let mut count = 0;
    for len in (0..=2049).chain(around).chain([99_999, 131_072, 262_145, 299_967]) {
        // From another address each time: the vector code reads 64 bytes at once.
        let input = &bytes[len % 33..][..len];
        let digest = plain(input);
        assert_eq!(*blake3::hash(input).as_bytes(), digest, "{len} bytes at once");
        let mut pieces = blake3::Hasher::new();
        let mut rest = input;
        while !rest.is_empty() {
            let (piece, left) = rest.split_at((next() as usize % 3000 + 1).min(rest.len()));
            pieces.update(piece);
            rest = left;
        }
        assert_eq!(*pieces.finalize().as_bytes(), digest, "{len} bytes in pieces");
        all.update(&digest);
        count += 1;
    }
    println!("{count} lengths, all of them together {}", all.finalize().to_hex());
}
