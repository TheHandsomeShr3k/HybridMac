// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE

//! Program corrections on made-up programs: what a correction changes, what
//! it leaves alone, and what a file may not hold.

use super::corrections::{Corrected, Correction, Corrections, corrected, use_corrections};
use super::{HostShader, Options, prepare_corrected, translate_prepared, translate_with};
use crate::FourCC;
use crate::native::tests::{fspx, fspx_resource};

const S_NOP: u32 = 0xBF80_0000;
const S_ENDPGM: u32 = 0xBF81_0000;
const S_WAITCNT_ALL: u32 = 0xBF8C_0000;
const S_MOV_S1_0: u32 = 0xBE81_0380;
const S_MOV_S5_0: u32 = 0xBE85_0380;

/// Dwords of the made-up table: a buffer to store to, two images and the
/// record of the first.
const BUFFER: u32 = 0;
const IMAGE: u32 = 8;
const OTHER: u32 = 24;
const RECORD: u32 = 16;
/// The bit the record marks a texel with that does not count.
const BIT: u32 = 21;

/// `v_mov_b32 v<dst>, <k>`, k a small constant.
const fn v_mov(dst: u32, k: u32) -> u32 {
    0x7E00_0200 | dst << 17 | (128 + k)
}

/// `s_load_dwordx4` (`op` 2) or `x8` (3) from the table at `s[4:5]`.
const fn s_load(op: u32, dst: u32, dword: u32) -> [u32; 2] {
    [0x3D << 26 | op << 18 | dst << 6 | 2, 125 << 25 | 4 * dword]
}

/// `image_load` (or `_mip`, with the level after the texel) of a 2D image's
/// first channel at `v[0:1]`, its descriptor at `s[srsrc..]`.
const fn image_load(mip: bool, dst: u32, srsrc: u32) -> [u32; 2] {
    [
        0xF000_1108 | (mip as u32) << 18,
        (srsrc / 4) << 16 | dst << 8,
    ]
}

/// `buffer_store_dword v<v>, off, s[8:11], 0 offset:4 * <at>`.
const fn store(v: u32, at: u32) -> [u32; 2] {
    [
        0x38 << 26 | 0x1C << 18 | 4 * at,
        0x80 << 24 | 2 << 16 | v << 8,
    ]
}

fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// The table `loads` has its images in: the register its address comes in,
/// and its slot.
const TABLE_AT: (u8, u8) = (4, 1);

/// A compute program in a container of its own, with the made-up table in
/// s4; `record`: it reads the record itself.
fn container(words: &[u32], wave32: bool, record: bool) -> Vec<u8> {
    with_record_in(words, wave32, record.then_some(TABLE_AT))
}

/// [`container`] with the table given for the record; `None`: not read.
fn with_record_in(words: &[u32], wave32: bool, record: Option<(u8, u8)>) -> Vec<u8> {
    let image = |dword, (register, slot)| {
        let mut r = fspx_resource(0, 3, dword, 0, register, slot);
        r[20] = 8;
        r
    };
    let mut used = vec![
        fspx_resource(3, 3, BUFFER, 0, TABLE_AT.0, TABLE_AT.1),
        image(IMAGE, TABLE_AT),
        image(OTHER, TABLE_AT),
    ];
    used.extend(record.map(|table| image(RECORD, table)));
    let part = fspx(
        &bytes(words),
        5 << 1,
        [if wave32 { 1 } else { 64 }, 1, 1],
        wave32,
        &used,
    );
    crate::dxbc::build(&[(FourCC::ACCC, &part)])
}

fn sum_of(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// A file's text with its sum at the end.
fn whole(lines: &str) -> String {
    let text = format!("WinMac program corrections 1\n{lines}");
    format!("{text}sum {:016x}\n", sum_of(text.as_bytes()))
}

/// The correction of the program `words` that `entries` make.
fn correction(words: &[u32], entries: &str) -> Correction {
    let code = bytes(words);
    let lines = format!(
        "program {:016x} {:x} {:016x}\n{entries}\n",
        7,
        code.len(),
        sum_of(&code)
    );
    Corrections::parse(&whole(&lines))
        .unwrap()
        .of(7)
        .unwrap()
        .clone()
}

fn translated(container: &[u8], options: Options, correction: Option<&Correction>) -> HostShader {
    let prep = prepare_corrected(container, options.thread_counts, correction).unwrap();
    translate_prepared(&prep, options).unwrap()
}

/// The settings that translate a console wave of 64 for a host of 32.
fn settings() -> [Options; 2] {
    let off = Options::default();
    let mac = Options {
        host_wave32: true,
        halves_exchange: true,
        halves_walk: true,
        halves_local: true,
        ..off
    };
    [off, mac]
}

/// Stores of small constants; the third is what the corrections change.
fn stores(third: &[u32]) -> Vec<u32> {
    let mut w = vec![S_MOV_S5_0];
    w.extend(s_load(2, 8, BUFFER));
    w.push(S_WAITCNT_ALL);
    w.extend([v_mov(0, 1), v_mov(1, 2)]);
    w.extend(third);
    for k in 0..3 {
        w.extend(store(k, k));
    }
    w.push(S_ENDPGM);
    w
}

/// Where `stores` has its third constant.
const THIRD: usize = 4 * 6;

/// The corrected program's translation is that of the program that has the
/// new words, bytes and all, and so is each form the emitter tries.
#[test]
fn a_replaced_stretch_is_the_program_with_the_new_words() {
    let old = stores(&[v_mov(2, 3), v_mov(3, 4), v_mov(4, 5)]);
    let new = stores(&[v_mov(2, 9), S_NOP, S_NOP]);
    let c = correction(
        &old,
        &format!("replace {THIRD:x} {:x} {:x}", THIRD + 12, v_mov(2, 9)),
    );
    for wave32 in [true, false] {
        let (old, new) = (
            container(&old, wave32, false),
            container(&new, wave32, false),
        );
        for options in settings() {
            let _ = corrected();
            let plain = translate_with(&old, options).unwrap();
            assert_eq!(corrected(), None, "nothing is said without a correction");
            let made = translated(&old, options, Some(&c));
            assert_eq!(
                corrected(),
                Some(Corrected {
                    fits: true,
                    named: 0,
                    checked: 0
                })
            );
            assert_eq!(corrected(), None, "it is said once");
            assert_eq!(made.dxil, translate_with(&new, options).unwrap().dxil);
            assert_ne!(made.dxil, plain.dxil);
            assert_eq!(translated(&old, options, None).dxil, plain.dxil);
        }
    }
}

/// Without words the stretch does nothing; and an entry holds for the code
/// it is for alone, not for one of the same length.
#[test]
fn a_correction_leaves_other_code_alone() {
    let old = stores(&[v_mov(2, 3)]);
    let none = correction(&old, &format!("replace {THIRD:x} {:x}", THIRD + 4));
    let made = translated(
        &container(&old, true, false),
        Options::default(),
        Some(&none),
    );
    let empty = translate_with(
        &container(&stores(&[S_NOP]), true, false),
        Options::default(),
    );
    assert_eq!(made.dxil, empty.unwrap().dxil);

    let another = container(&stores(&[v_mov(2, 8)]), true, false);
    let _ = corrected();
    let made = translated(&another, Options::default(), Some(&none));
    assert_eq!(
        corrected(),
        Some(Corrected {
            fits: false,
            named: 0,
            checked: 0
        })
    );
    assert_eq!(
        made.dxil,
        translate_with(&another, Options::default()).unwrap().dxil
    );
}

/// A program that loads the record of texel (3, 5) and then the first
/// image there, at that texel's level 2, and at (4, 5); and the other image
/// at (4, 5). It stores the record, the three texels and the last. With the
/// offsets of the four loads.
fn loads() -> (Vec<u32>, [usize; 4]) {
    let mut w = vec![S_MOV_S5_0];
    w.extend(s_load(2, 8, BUFFER));
    w.extend(s_load(3, 16, IMAGE));
    w.extend(s_load(3, 24, RECORD));
    w.extend(s_load(3, 32, OTHER));
    w.push(S_WAITCNT_ALL);
    w.extend([v_mov(0, 3), v_mov(1, 5), v_mov(2, 2)]);
    w.extend(image_load(false, 4, 24));
    let mut at = [0; 4];
    let mut load = |w: &mut Vec<u32>, k: usize, words: [u32; 2]| {
        at[k] = 4 * w.len();
        w.extend(words);
    };
    load(&mut w, 0, image_load(false, 5, 16));
    load(&mut w, 1, image_load(true, 6, 16));
    w.push(v_mov(0, 4));
    load(&mut w, 2, image_load(false, 7, 16));
    load(&mut w, 3, image_load(false, 8, 32));
    w.push(S_WAITCNT_ALL);
    for k in 0..5 {
        w.extend(store(4 + k, k));
    }
    w.push(S_ENDPGM);
    (w, at)
}

/// The byte the table begins at in the title's heap.
const TABLE: u32 = 40 * 32;

/// What the program of `loads` stores, run in the module of `dxil`: an
/// image's texel is a number made of its descriptor, level and place, and
/// the record's has the bit where `marked` says so.
fn stored(dxil: &[u8], marked: fn(u32, u32, u32) -> bool) -> Vec<Option<u32>> {
    let c = crate::Container::parse(dxil).unwrap();
    let part = c.part(FourCC::DXIL).unwrap().data;
    let size = crate::dxbc::u32_at(part, 20).unwrap() as usize;
    let module = super::bitcode::reopt::parse_bitcode(&part[24..24 + size]).unwrap();
    let calls = |name: &str, args: &[Option<u32>], field: u32| -> Option<u32> {
        match name.strip_prefix("dx.op.")? {
            // Handles go by their index in the heap.
            "createHandleFromHeap" | "annotateHandle" => args[1],
            n if n.starts_with("cbufferLoadLegacy") => Some(TABLE),
            "textureLoad.f32" => {
                let (dword, mip) = (8 * (args[1]? - TABLE / 32), args[2]?);
                let (x, y) = (args[3]?, args[4]?);
                let own = dword << 16 | mip << 12 | y << 8 | x << 4 | field;
                let mark = dword == RECORD && marked(mip, x, y);
                Some(own | u32::from(mark) << BIT)
            }
            _ => None,
        }
    };
    let values =
        |ty: &str| module.modelled_call_args(&format!("dx.op.rawBufferStore.{ty}"), 4, &calls);
    [values("f32"), values("i32")].concat()
}

/// The number `stored` gives a texel.
fn texel(dword: u32, mip: u32, x: u32, y: u32) -> Option<u32> {
    Some(dword << 16 | mip << 12 | y << 8 | x << 4)
}

fn check(entry: &str, loads: &[usize]) -> String {
    loads
        .iter()
        .fold(format!("check {entry}"), |s, l| format!("{s} {l:x}"))
}

/// A named load gives black where the record of its own texel and level has
/// the bit, and its texel elsewhere; loads not named are as they were.
#[test]
fn a_named_load_counts_only_where_its_record_is_clear() {
    let (words, at) = loads();
    let place = format!("1 {IMAGE:x} 1 {RECORD:x} {BIT:x}");
    let program = container(&words, true, true);
    let as_written = [
        texel(RECORD, 0, 3, 5),
        texel(IMAGE, 0, 3, 5),
        texel(IMAGE, 2, 3, 5),
        texel(IMAGE, 0, 4, 5),
        texel(OTHER, 0, 4, 5),
    ];
    let plain = translate_with(&program, Options::default()).unwrap();
    assert_eq!(
        stored(&plain.dxil, |_, _, _| false),
        as_written,
        "the model holds the program"
    );

    let c = correction(&words, &check(&place, &[at[1], at[2]]));
    let _ = corrected();
    let made = translated(&program, Options::default(), Some(&c));
    assert_eq!(
        corrected(),
        Some(Corrected {
            fits: true,
            named: 2,
            checked: 2
        })
    );
    assert_eq!(
        stored(&made.dxil, |_, _, _| false),
        as_written,
        "a clear record changes nothing"
    );
    // Marked at the first texel's level 0: only the load not named is there.
    let marked = |dxil: &[u8], m| stored(dxil, m)[1..].to_vec();
    assert_eq!(
        marked(&made.dxil, |mip, x, _| (mip, x) == (0, 3)),
        as_written[1..]
    );
    // At its level 2, and at the neighbour.
    let mut want = as_written;
    want[2] = Some(0);
    assert_eq!(marked(&made.dxil, |mip, _, _| mip == 2), want[1..]);
    let mut want = as_written;
    want[3] = Some(0);
    assert_eq!(marked(&made.dxil, |_, x, _| x == 4), want[1..]);
    // The same program without the correction takes them all.
    assert_eq!(marked(&plain.dxil, |_, _, _| true), as_written[1..]);
}

/// Where the image or the record is not where the correction has them, the
/// load stays as it is, and that is told.
#[test]
fn a_check_that_finds_no_record_changes_nothing() {
    let (words, at) = loads();
    let good = format!("1 {IMAGE:x} 1 {RECORD:x} {BIT:x}");
    let elsewhere = [
        // The image, its table, the record, the record's table.
        (format!("1 {:x} 1 {RECORD:x} {BIT:x}", IMAGE + 32), true),
        (format!("2 {IMAGE:x} 1 {RECORD:x} {BIT:x}"), true),
        (format!("1 {IMAGE:x} 1 {:x} {BIT:x}", RECORD + 32), true),
        (format!("1 {IMAGE:x} 2 {RECORD:x} {BIT:x}"), true),
        // A program that does not read the record.
        (good.clone(), false),
    ];
    for (place, record) in elsewhere {
        let program = container(&words, true, record);
        let c = correction(&words, &check(&place, &[at[2]]));
        let _ = corrected();
        let made = translated(&program, Options::default(), Some(&c));
        assert_eq!(
            corrected(),
            Some(Corrected {
                fits: true,
                named: 1,
                checked: 0
            }),
            "{place}"
        );
        assert_eq!(
            made.dxil,
            translate_with(&program, Options::default()).unwrap().dxil,
            "{place}"
        );
    }
    // An instruction that is no image load, and a load of another image.
    let program = container(&words, true, true);
    let c = correction(&words, &check(&good, &[at[2], at[3], at[0] - 12]));
    let made = translated(&program, Options::default(), Some(&c));
    assert_eq!(
        corrected(),
        Some(Corrected {
            fits: true,
            named: 3,
            checked: 1
        })
    );
    let only = correction(&words, &check(&good, &[at[2]]));
    assert_eq!(
        made.dxil,
        translated(&program, Options::default(), Some(&only)).dxil
    );
}

/// A record is looked for in the table of its image alone. Where a program
/// has it in another one, a check that says so changes nothing: the same
/// place in the image's table is something else.
#[test]
fn a_record_in_another_table_is_not_taken() {
    let (mut words, at) = loads();
    // Its descriptor comes from the table at s[0:1].
    let own = s_load(3, 24, RECORD)[0];
    let load = words.iter().position(|&w| w == own).unwrap();
    words[load] -= 2;
    words.insert(0, S_MOV_S1_0);
    let program = with_record_in(&words, true, Some((0, 2)));
    let place = format!("1 {IMAGE:x} 2 {RECORD:x} {BIT:x}");
    let c = correction(&words, &check(&place, &[at[2] + 4]));
    let _ = corrected();
    let made = translated(&program, Options::default(), Some(&c));
    assert_eq!(
        corrected(),
        Some(Corrected {
            fits: true,
            named: 1,
            checked: 0
        })
    );
    assert_eq!(
        made.dxil,
        translate_with(&program, Options::default()).unwrap().dxil
    );
}

/// A check and a replaced stretch in one program, also in the forms for a
/// console wave of 64 on a host of 32: the check outlives them.
#[test]
fn a_check_and_a_stretch_go_together_in_every_form() {
    let (words, at) = loads();
    let mut new = words.clone();
    // The neighbour's column, 4, becomes 6.
    let column = at[2] / 4 - 1;
    new[column] = v_mov(0, 6);
    let checked = check(&format!("1 {IMAGE:x} 1 {RECORD:x} {BIT:x}"), &[at[2]]);
    let both = format!(
        "{checked}\nreplace {:x} {:x} {:x}",
        4 * column,
        4 * column + 4,
        v_mov(0, 6)
    );
    for wave32 in [true, false] {
        let (old, corrected_by_hand) = (
            container(&words, wave32, true),
            container(&new, wave32, true),
        );
        for options in settings() {
            let _ = corrected();
            let made = translated(&old, options, Some(&correction(&words, &both)));
            assert_eq!(
                corrected(),
                Some(Corrected {
                    fits: true,
                    named: 1,
                    checked: 1
                })
            );
            let by_hand = translated(
                &corrected_by_hand,
                options,
                Some(&correction(&new, &checked)),
            );
            assert_eq!(made.dxil, by_hand.dxil);
            assert_ne!(
                made.dxil,
                translate_with(&corrected_by_hand, options).unwrap().dxil
            );
        }
    }
}

/// Every translation asks for the correction of its container, once one is
/// in use. The other tests' containers have none.
#[test]
fn translations_take_the_correction_in_use() {
    fn find(container: &[u8]) -> Option<&'static Correction> {
        static FOUND: std::sync::OnceLock<(Vec<u8>, Correction)> = std::sync::OnceLock::new();
        let (own, correction) = FOUND.get_or_init(|| {
            let old = stores(&[v_mov(2, 31)]);
            let entry = format!("replace {THIRD:x} {:x} {:x}", THIRD + 4, v_mov(2, 32));
            (
                self::container(&old, true, false),
                self::correction(&old, &entry),
            )
        });
        (container == own).then_some(correction)
    }
    let old = container(&stores(&[v_mov(2, 31)]), true, false);
    let new = container(&stores(&[v_mov(2, 32)]), true, false);
    let before = translate_with(&old, Options::default()).unwrap();
    use_corrections(find);
    let after = translate_with(&old, Options::default()).unwrap();
    assert_ne!(after.dxil, before.dxil);
    assert_eq!(
        after.dxil,
        translate_with(&new, Options::default()).unwrap().dxil
    );
}

/// A made-up file of two programs, with remarks.
const GOOD: [&str; 7] = [
    "# made up",
    "program 00000000000000a1 100 00000000000000b2",
    "replace 40 4c 1 2",
    "replace 10 14",
    "check 1 8 1 10 b 60 70",
    "",
    "program 00000000000000a3 20 00000000000000b4\nreplace 0 20 bf800000",
];

/// A file is right or it is not used at all: every number is looked at, and
/// the reason names the line.
#[test]
fn a_file_with_one_thing_wrong_is_refused_whole() {
    let file = |lines: &[&str]| whole(&format!("{}\n", lines.join("\n")));
    let good = Corrections::parse(&file(&GOOD)).unwrap();
    assert_eq!(good.count(), 2);
    assert!(good.of(0xa1).is_some() && good.of(0xa3).is_some() && good.of(0xb2).is_none());

    let with = |n: usize, line: &str| {
        let mut lines = GOOD;
        lines[n] = line;
        Corrections::parse(&file(&lines)).map(|_| ()).unwrap_err()
    };
    // The line, what is wrong with it, and a word of the reason.
    let wrong = [
        (1, "program 0a1 100 00000000000000b2", "16 digits"),
        (
            1,
            "program 00000000000000A1 100 00000000000000b2",
            "hexadecimal",
        ),
        (
            1,
            "program 00000000000000a1 102 00000000000000b2",
            "multiple of 4",
        ),
        (
            1,
            "program 00000000000000a1 0 00000000000000b2",
            "without code",
        ),
        (1, "program 00000000000000a1 100", "missing"),
        (
            1,
            "program 00000000000000a1 100 00000000000000b2 1",
            "too many",
        ),
        (
            1,
            "program 00000000000000a3 100 00000000000000b2",
            "second time",
        ),
        (1, "", "before the first"),
        (2, "replace 41 4c 1", "multiple of 4"),
        (2, "replace 40 4e 1", "multiple of 4"),
        (2, "replace 40 104 1", "multiple of 4 up to 100"),
        (2, "replace 4c 40 1", "no length"),
        (2, "replace 40 40", "no length"),
        (2, "replace 40 48 1 2 3", "do not fit"),
        (2, "replace 40 48 123456789", "up to 8 digits"),
        (2, "replace 40 48 1 0x2", "hexadecimal"),
        (2, "replace 40 48 -1", "hexadecimal"),
        (2, "replace 10 18 1", "in common"),
        (2, "replace 60 64 1", "lies in a stretch"),
        (2, "replace 74 78 1", "lies in a stretch"),
        (2, "replace", "missing"),
        (2, "replaced 40 4c 1", "no entry"),
        (4, "check 1 8 1 10 20 60", "no bit"),
        (4, "check 1 9 1 10 b 60", "no image's place"),
        (4, "check 1 8 1 8 b 60", "own record"),
        (4, "check 1 8 1 10 b", "without a load"),
        (4, "check 1 8 1 10 b 60 60", "second time"),
        (4, "check 1 8 1 10 b 62", "multiple of 4"),
        (4, "check 1 8 1 10 b fc", "multiple of 4 up to f8"),
        (4, "check 100 8 1 10 b 60", "up to 2 digits"),
        (
            4,
            "check 1 8 1 10 b 60\ncheck 1 8 1 10 b 70",
            "second check",
        ),
        (
            6,
            "program 00000000000000a3 20 00000000000000b4",
            "no entry",
        ),
        (6, "sum 0000000000000001", "cut or was changed"),
    ];
    for (n, line, word) in wrong {
        let why = with(n, line);
        assert!(why.contains(word), "'{line}': {why}");
        assert!(
            why.starts_with("line ") || why.starts_with("program "),
            "{why}"
        );
    }
}

/// A file that was cut anywhere, or changed in any byte, does not pass.
#[test]
fn a_cut_or_changed_file_is_refused() {
    let good = whole(&format!("{}\n", GOOD.join("\n")));
    assert!(Corrections::parse(&good).is_ok());
    for end in 0..good.len() - 1 {
        assert!(
            Corrections::parse(&good[..end]).is_err(),
            "cut after {end} bytes"
        );
    }
    for at in 0..good.len() - 1 {
        let mut other = good.clone().into_bytes();
        other[at] = if other[at] == b'1' { b'2' } else { b'1' };
        let other = String::from_utf8(other).unwrap();
        assert!(Corrections::parse(&other).is_err(), "byte {at} changed");
    }
    assert!(Corrections::parse(&format!("{good}# more\n")).is_err());
    assert!(Corrections::parse("").is_err());
    assert!(
        Corrections::parse(&whole(""))
            .unwrap_err()
            .contains("names no program")
    );
    assert!(Corrections::parse(&good.replace("corrections 1", "corrections 2")).is_err());
}

/// The key of a correction is made of what it does, not of how the file is
/// written; and of all of it.
#[test]
fn the_key_is_made_of_the_entries_alone() {
    let words = [S_NOP; 32];
    let one = correction(
        &words,
        "replace 10 14 1\nreplace 20 28 2 3\ncheck 1 8 1 10 b 60 40",
    );
    let same = correction(
        &words,
        "# again\ncheck  1 8  1 10 b 40 60\nreplace 20 28 2 3\n\nreplace 10 14 1",
    );
    assert_eq!(one, same);
    assert_eq!(one.key_text(), same.key_text());
    let others = [
        "replace 10 14 1\nreplace 20 28 2 4\ncheck 1 8 1 10 b 60 40",
        "replace 10 14 1\nreplace 20 2c 2 3\ncheck 1 8 1 10 b 60 40",
        "replace 10 14 1\nreplace 20 28 2 3\ncheck 1 8 1 10 a 60 40",
        "replace 10 14 1\nreplace 20 28 2 3\ncheck 1 8 1 10 b 60 44",
        "replace 10 14 1\nreplace 20 28 2 3\ncheck 1 8 1 18 b 60 40",
        "replace 10 14 1\nreplace 20 28 2 3",
        "replace 20 28 2 3\ncheck 1 8 1 10 b 60 40",
    ];
    for other in others {
        assert_ne!(
            one.key_text(),
            correction(&words, other).key_text(),
            "{other}"
        );
    }
    // And of the code it is for.
    let mut code = words;
    code[31] = S_ENDPGM;
    let entries = "replace 10 14 1\nreplace 20 28 2 3\ncheck 1 8 1 10 b 60 40";
    assert_ne!(one.key_text(), correction(&code, entries).key_text());
}
