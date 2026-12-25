// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE

//! Corrections of single programs of the title (`WINMAC_CODE_FIXES=<file>`;
//! unset, or `0`, `off` or `none`: none, and nothing is read).
//!
//! The file and what a correction can do are described in
//! `winmac_shader::emit::corrections`. This build has no such file and names
//! no program: Setup makes one on the player's Mac, out of a file of the
//! original WinMac (`tools/einrichten`, NOTICE).
//!
//! The file is read once, at the first translation. One that is not right in
//! every line is not used at all, which the log says in one line. A
//! corrected program's translation is kept under a key of its own, made of
//! its own entries ([`key`], [`linked`]): the other programs keep the
//! translations they have, and so does a program whose entries did not
//! change when the file did.

use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use winmac_shader::emit::corrections::{self, Correction, Corrections};

/// The file `WINMAC_CODE_FIXES` names, if it does not say that there is none.
fn named(value: Option<&OsStr>) -> Option<PathBuf> {
    let value = value?;
    match value.to_str() {
        Some(text) if crate::shader_replace::off_value(text) => None,
        Some(text) => Some(PathBuf::from(text.trim())),
        None => Some(PathBuf::from(value)),
    }
}

/// The corrections in `file`, or why it is not used.
fn read(file: &Path) -> Result<Corrections, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .and_then(|f| f.take(corrections::MOST_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("it cannot be read ({e})"))?;
    if bytes.len() as u64 > corrections::MOST_BYTES {
        return Err("it is too large".to_owned());
    }
    let text = String::from_utf8(bytes).map_err(|_| "it is no text".to_owned())?;
    Corrections::parse(&text)
}

/// The corrections in use. The first call reads the file and gives them to
/// the translator.
fn all() -> Option<&'static Corrections> {
    static ALL: OnceLock<Option<Corrections>> = OnceLock::new();
    ALL.get_or_init(|| {
        let file = named(std::env::var_os("WINMAC_CODE_FIXES").as_deref())?;
        match read(&file) {
            Ok(all) => {
                tracing::info!(programs = all.count(), file = %file.display(), "WINMAC_CODE_FIXES: corrections of single programs");
                corrections::use_corrections(of);
                Some(all)
            }
            Err(why) => {
                tracing::warn!(file = %file.display(), "WINMAC_CODE_FIXES: {why}; no program is corrected");
                None
            }
        }
    })
    .as_ref()
}

/// The number a program goes by: the first 8 bytes of its container's hash.
fn id(hash: &[u8; 32]) -> u64 {
    hash.iter().take(8).fold(0, |id, &b| id << 8 | u64::from(b))
}

/// The correction of a console container.
fn of(container: &[u8]) -> Option<&'static Correction> {
    all()?.of(id(blake3::hash(container).as_bytes()))
}

fn key_of(correction: &Correction) -> [u8; 32] {
    *blake3::hash(correction.key_text().as_bytes()).as_bytes()
}

/// What a corrected program's translation is kept under besides the
/// translator's key; `None` for every other program, whose key stays as it
/// is (`crate::shader_replace::cache_key`). Asked before each translation,
/// so the translator knows the corrections by then.
pub(crate) fn key(container: &[u8]) -> Option<[u8; 32]> {
    of(container).map(key_of)
}

/// Sees to it that the translator knows the corrections, before a
/// translation that is kept in memory alone and asks for no key.
#[cfg(windows)]
pub(crate) fn ready() {
    all();
}

/// The container hash `hash` as the key of a linked mesh and pixel pair has
/// it: itself, or with a corrected program's key in it.
pub(crate) fn linked(hash: &[u8; 32]) -> [u8; 32] {
    linked_in(all(), hash)
}

fn linked_in(all: Option<&Corrections>, hash: &[u8; 32]) -> [u8; 32] {
    match all.and_then(|all| all.of(id(hash))) {
        Some(correction) => *blake3::hash(&[*hash, key_of(correction)].concat()).as_bytes(),
        None => *hash,
    }
}

/// Logs what became of a correction, if this thread has just translated
/// with one what `hash` gives the name of (a translation from the cache says
/// nothing).
#[cfg(windows)]
pub(crate) fn said(hash: impl FnOnce() -> String) {
    let Some(made) = corrections::corrected() else {
        return;
    };
    let hash = hash();
    if !made.fits {
        tracing::warn!(
            hash,
            "WINMAC_CODE_FIXES: the correction is for other code than this program's, which stays as it is"
        );
    } else if made.checked < made.named {
        tracing::warn!(
            hash,
            loads = made.named,
            checked = made.checked,
            "WINMAC_CODE_FIXES: a load of this program did not get its check"
        );
    } else {
        tracing::info!(
            hash,
            checked = made.checked,
            "WINMAC_CODE_FIXES: a program was corrected"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(lines: &str) -> String {
        let text = format!("WinMac program corrections 1\n{lines}");
        let sum = text.bytes().fold(0xcbf2_9ce4_8422_2325, |h: u64, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
        });
        format!("{text}sum {sum:016x}\n")
    }

    fn file(name: &str, bytes: &[u8]) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("winmac-corrections-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn the_switch_names_a_file_or_none() {
        for off in [None, Some(""), Some("0"), Some(" off "), Some("NONE")] {
            assert_eq!(named(off.map(OsStr::new)), None, "{off:?}");
        }
        assert_eq!(
            named(Some(OsStr::new(" Z:\\a b\\fixes.txt "))),
            Some(PathBuf::from("Z:\\a b\\fixes.txt"))
        );
        assert_eq!(
            named(Some(OsStr::new("1"))),
            Some(PathBuf::from("1")),
            "a name like any other"
        );
    }

    /// Whatever is wrong with the file, there are no corrections, and a reason.
    #[test]
    fn a_file_is_right_or_it_is_not_used() {
        let good = whole("program 00000000000000a1 100 00000000000000b2\nreplace 0 4\n");
        let path = file("good", good.as_bytes());
        assert_eq!(read(&path).map(|all| all.count()), Ok(1));
        std::fs::remove_file(&path).unwrap();
        assert!(read(&path).unwrap_err().contains("cannot be read"));
        for (name, bytes, word) in [
            (
                "cut",
                good[..good.len() - "sum 0123456789abcdef\n".len()].as_bytes(),
                "cut",
            ),
            ("empty", b"", "sum"),
            ("binary", b"WinMac \xff\xfe", "no text"),
            (
                "large",
                &vec![b'#'; corrections::MOST_BYTES as usize + 1][..],
                "too large",
            ),
            ("other", b"[]", "does not begin"),
        ] {
            let path = file(name, bytes);
            let why = read(&path).unwrap_err();
            std::fs::remove_file(&path).unwrap();
            assert!(why.contains(word), "{name}: {why}");
        }
    }

    /// Each program's key is made of its own entries: the others' may change.
    #[test]
    fn a_program_s_key_is_its_own() {
        let parse = |second: &str| {
            Corrections::parse(&whole(&format!(
                "program 00000000000000a1 100 00000000000000b2\nreplace 0 4 1\n\
                 program 00000000000000a3 100 00000000000000b2\nreplace 0 4 {second}\n"
            )))
            .unwrap()
        };
        let (one, two) = (parse("1"), parse("2"));
        let key = |all: &Corrections, id| key_of(all.of(id).unwrap());
        assert_eq!(key(&one, 0xa1), key(&two, 0xa1));
        assert_ne!(key(&one, 0xa3), key(&two, 0xa3));
        assert_eq!(
            key(&one, 0xa1),
            key(&one, 0xa3),
            "the same change of the same code"
        );
    }

    /// A pair's key holds the hash of each program, changed where one is
    /// corrected; without corrections every key is as it was.
    #[test]
    fn a_pair_s_key_changes_with_its_programs_corrections_alone() {
        let hash = blake3::hash(b"made up");
        let id = &hash.to_hex()[..16];
        let hash = *hash.as_bytes();
        let own = |words: &str| {
            Corrections::parse(&whole(&format!(
                "program {id} 100 00000000000000b2\nreplace 0 4 {words}\n"
            )))
            .unwrap()
        };
        let other = *blake3::hash(b"another").as_bytes();
        let (one, two) = (own("1"), own("2"));
        assert_eq!(linked_in(None, &hash), hash);
        assert_eq!(linked(&hash), hash, "the tests have no file");
        assert_eq!(linked_in(Some(&one), &other), other);
        assert_ne!(linked_in(Some(&one), &hash), hash);
        assert_ne!(linked_in(Some(&one), &hash), linked_in(Some(&two), &hash));
        assert_eq!(key(b"made up"), None);
    }
}
