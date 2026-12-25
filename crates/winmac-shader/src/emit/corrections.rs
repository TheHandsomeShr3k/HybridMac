// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE

//! Program corrections: small changes to named console programs before they
//! are translated, given by a data file (`WINMAC_CODE_FIXES`, which
//! `winmac-gpu` reads). This crate has the mechanism alone and names no
//! program; without a file every program is translated as it is written.
//!
//! A program that is right on the console can go wrong here. What it reads
//! where nothing wrote is, there, what its own passes left; here it is another
//! pass's bytes. And what one lane decides for a console wave of 64, two host
//! waves of 32 decide twice. A correction does one or both of these:
//!
//! - `replace`: a stretch of console code gives way to other words that do
//!   the same on the console.
//! - `check`: image loads that take a neighbour's texel count only where the
//!   program's own record of that texel, another image of the same descriptor
//!   table, has a given bit clear; elsewhere they are black. Such programs
//!   look at the record before most of their loads; this adds the look where
//!   one leaves it out.
//!
//! Both are WinMac v0.1.15's (`emit/water.rs` there), which has the entries
//! in its source; here they are data.
//!
//! # The file
//!
//! Text, one entry a line, its words apart by spaces; a line that begins
//! with `#` is a remark. Every number is hexadecimal without a prefix, and
//! offsets and lengths count bytes.
//!
//! ```text
//! WinMac program corrections 1
//! program <container> <length> <sum>
//! replace <from> <to> [<word> ...]
//! check <slot> <dword> <slot> <dword> <bit> <load> [<load> ...]
//! sum <sum>
//! ```
//!
//! `program` begins the entries of one program: the first 16 digits of its
//! container's BLAKE3, then the length and the FNV-1a (64 bits) of its
//! GFX10 code as stored. The entries hold for that code alone; a program
//! whose code is another is translated as it is. `replace`: the bytes
//! `from..to` become the words, then `s_nop` up to `to`. `check`: where the
//! descriptor of the image loaded from is (root parameter, dword in its
//! table), where the record's is, the bit, and the loads by the offsets of
//! their instructions. `sum` is the last line: the FNV-1a of all before it.
//!
//! [`Corrections::parse`] looks at every entry. One that does not fit makes
//! the whole file unusable: a file is right or it changes nothing.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, OnceLock};

use crate::NativeProgram;

/// A file's first line. The number changes with what the entries mean, or
/// with what a correction makes of a program: it is part of the key each
/// corrected translation is kept under ([`Correction::key_text`]).
const HEAD: &str = "WinMac program corrections 1";

const S_NOP: u32 = 0xBF80_0000;

/// More than any file has: it is read whole.
pub const MOST_BYTES: u64 = 4 << 20;

/// The longest code an entry may be for.
const MOST_CODE: usize = 16 << 20;

/// The corrections of a file, by the first 8 bytes of their programs'
/// container hashes (big endian: the 16 digits a program is logged by).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Corrections {
    programs: BTreeMap<u64, Correction>,
}

/// What is changed in one program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Correction {
    /// Length and FNV-1a of the code it is for.
    length: usize,
    sum: u64,
    /// In the order of the code, apart from each other.
    stretches: Vec<Stretch>,
    check: Option<Arc<Check>>,
}

/// A stretch of code and the words that take its place.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stretch {
    from: usize,
    to: usize,
    words: Vec<u32>,
}

/// Image loads that count only where a record says so.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Check {
    /// Descriptors by root parameter and dword in its table: of the image
    /// the loads read, and of the record.
    pub(super) image: (u8, u32),
    pub(super) record: (u8, u32),
    /// Set in the record of a texel that does not count (its number).
    pub(super) bit: u32,
    /// The loads, by the offsets of their instructions.
    pub(super) loads: BTreeSet<usize>,
}

/// FNV-1a, 64 bits.
fn sum_of(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The numbers of an entry, in its order.
struct Numbers<'a>(std::str::SplitAsciiWhitespace<'a>);

impl Numbers<'_> {
    /// The next one, of at most `digits` digits.
    fn some(&mut self, digits: usize) -> Option<Result<u64, String>> {
        let word = self.0.next()?;
        let plain = word.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        let number = u64::from_str_radix(word, 16)
            .ok()
            .filter(|_| plain && word.len() <= digits);
        Some(
            number.ok_or_else(|| {
                format!("'{word}' is no hexadecimal number of up to {digits} digits")
            }),
        )
    }

    fn next(&mut self, digits: usize) -> Result<u64, String> {
        self.some(digits)
            .unwrap_or_else(|| Err("a number is missing".to_owned()))
    }

    /// Written with all its digits.
    fn full(&mut self) -> Result<u64, String> {
        match self.0.clone().next() {
            Some(word) if word.len() != 16 => Err(format!("'{word}' does not have 16 digits")),
            _ => self.next(16),
        }
    }

    /// An offset or a length: a multiple of 4, `most` at the most.
    fn place(&mut self, most: usize) -> Result<usize, String> {
        let n = self.next(8)?;
        let place = usize::try_from(n).ok().filter(|n| n % 4 == 0 && *n <= most);
        place.ok_or_else(|| format!("{n:x} is no multiple of 4 up to {most:x}"))
    }

    fn end(&mut self) -> Result<(), String> {
        self.0
            .next()
            .map_or(Ok(()), |word| Err(format!("'{word}' is one word too many")))
    }
}

impl Corrections {
    /// Reads a file's text; why not, if anything in it is not as it should be.
    pub fn parse(text: &str) -> Result<Corrections, String> {
        let mut programs: BTreeMap<u64, Correction> = BTreeMap::new();
        let mut last: Option<u64> = None;
        let mut read = 0;
        let mut whole = false;
        for (n, line) in text.split_inclusive('\n').enumerate() {
            let at = |why: String| format!("line {}: {why}", n + 1);
            if whole {
                return Err(at("something follows the last line's sum".to_owned()));
            }
            let above = &text[..read];
            read += line.len();
            let line = line.trim_end();
            if n == 0 {
                if line != HEAD {
                    return Err(at(format!("it does not begin with '{HEAD}'")));
                }
                continue;
            }
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut words = line.split_ascii_whitespace();
            let what = words.next().unwrap_or_default();
            let mut numbers = Numbers(words);
            let mut entry = || -> Result<(), String> {
                match what {
                    "program" => {
                        let id = numbers.full()?;
                        let length = numbers.place(MOST_CODE)?;
                        let sum = numbers.full()?;
                        let new = Correction {
                            length,
                            sum,
                            stretches: Vec::new(),
                            check: None,
                        };
                        if length == 0 {
                            return Err("a program without code".to_owned());
                        }
                        if programs.insert(id, new).is_some() {
                            return Err("a program a second time".to_owned());
                        }
                        last = Some(id);
                    }
                    "replace" | "check" => {
                        let program = last.and_then(|id| programs.get_mut(&id));
                        let program = program.ok_or("an entry before the first program")?;
                        if what == "replace" {
                            program
                                .stretches
                                .push(stretch(&mut numbers, program.length)?);
                        } else if program
                            .check
                            .replace(Arc::new(check(&mut numbers, program.length)?))
                            .is_some()
                        {
                            return Err("a second check for one program".to_owned());
                        }
                    }
                    "sum" => {
                        if numbers.full()? != sum_of(above.as_bytes()) {
                            return Err("the sum is not that of the lines above: the file is cut or was changed".to_owned());
                        }
                        whole = true;
                    }
                    _ => return Err(format!("'{what}' is no entry")),
                }
                numbers.end()
            };
            entry().map_err(at)?;
        }
        if !whole {
            return Err("its last line, the sum, is missing: the file is cut".to_owned());
        }
        for (id, program) in &mut programs {
            program
                .finish()
                .map_err(|why| format!("program {id:016x}: {why}"))?;
        }
        if programs.is_empty() {
            return Err("it names no program".to_owned());
        }
        Ok(Corrections { programs })
    }

    /// The correction of the program whose container hash begins with `id`.
    pub fn of(&self, id: u64) -> Option<&Correction> {
        self.programs.get(&id)
    }

    /// How many programs it corrects: one at least.
    pub fn count(&self) -> usize {
        self.programs.len()
    }
}

/// `replace <from> <to> [<word> ...]`, in a program of `length` bytes.
fn stretch(numbers: &mut Numbers<'_>, length: usize) -> Result<Stretch, String> {
    let (from, to) = (numbers.place(length)?, numbers.place(length)?);
    let mut words = Vec::new();
    while let Some(word) = numbers.some(8) {
        words.push(word? as u32);
    }
    if from >= to {
        return Err(format!("the stretch {from:x} to {to:x} has no length"));
    }
    if words.len() > (to - from) / 4 {
        return Err(format!(
            "{} words do not fit into {from:x} to {to:x}",
            words.len()
        ));
    }
    Ok(Stretch { from, to, words })
}

/// `check <slot> <dword> <slot> <dword> <bit> <load> [<load> ...]`, in a
/// program of `length` bytes.
fn check(numbers: &mut Numbers<'_>, length: usize) -> Result<Check, String> {
    let mut descriptor = || -> Result<(u8, u32), String> {
        let (slot, dword) = (numbers.next(2)?, numbers.next(6)?);
        // Descriptors of images are 8 dwords long and lie at whole ones.
        if dword % 8 != 0 {
            return Err(format!("dword {dword:x} is no image's place in a table"));
        }
        Ok((slot as u8, dword as u32))
    };
    let (image, record) = (descriptor()?, descriptor()?);
    let bit = numbers.next(2)? as u32;
    if bit > 31 {
        return Err(format!("a dword has no bit {bit:x}"));
    }
    if image == record {
        return Err("the image is its own record".to_owned());
    }
    let mut loads = BTreeSet::new();
    while numbers.0.clone().next().is_some() {
        // An image load has two dwords at least.
        if !loads.insert(numbers.place(length.saturating_sub(8))?) {
            return Err("a load a second time".to_owned());
        }
    }
    if loads.is_empty() {
        return Err("a check without a load".to_owned());
    }
    Ok(Check {
        image,
        record,
        bit,
        loads,
    })
}

/// What a translation made of its program's correction ([`corrected`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Corrected {
    /// Whether the program's code is the one the correction is for; if not,
    /// it was translated as it is.
    pub fits: bool,
    /// Loads the correction names, and those of them that got their check.
    pub named: usize,
    pub checked: usize,
}

thread_local! {
    /// The last corrected program of this thread's translations: whether the
    /// correction fits its code, the loads it names, and those checked so far.
    static NOTED: RefCell<Option<(bool, usize, BTreeSet<usize>)>> = const { RefCell::new(None) };
}

/// What became of the correction in the translation this thread made last,
/// since the last call; `None`: the program has none.
pub fn corrected() -> Option<Corrected> {
    let (fits, named, checked) = NOTED.take()?;
    Some(Corrected {
        fits,
        named,
        checked: checked.len(),
    })
}

/// The lowering checks the load at byte `offset`.
pub(super) fn note_checked(offset: usize) {
    NOTED.with_borrow_mut(|n| {
        if let Some((_, _, checked)) = n {
            checked.insert(offset);
        }
    });
}

impl Correction {
    /// Puts the entries in order and says what does not go together.
    fn finish(&mut self) -> Result<(), String> {
        self.stretches.sort_by_key(|s| s.from);
        if let Some(w) = self.stretches.windows(2).find(|w| w[0].to > w[1].from) {
            return Err(format!("two stretches have {:x} in common", w[1].from));
        }
        if let Some(check) = &self.check
            && let Some(at) = check
                .loads
                .iter()
                .find(|&&at| self.stretches.iter().any(|s| at + 8 > s.from && at < s.to))
        {
            return Err(format!("the load at {at:x} lies in a stretch"));
        }
        if self.stretches.is_empty() && self.check.is_none() {
            return Err("it has no entry".to_owned());
        }
        Ok(())
    }

    /// What tells this correction from every other: its entries in their
    /// one form, whatever a file's order, spaces and remarks. A corrected
    /// translation is kept under a key of its own made of this.
    pub fn key_text(&self) -> String {
        format!("{HEAD}\n{self}")
    }

    /// Changes `native`'s code before anything reads it, if it is the code
    /// this is for; the check for the lowering, if there is one.
    pub(super) fn apply(&self, native: &mut NativeProgram) -> Option<Arc<Check>> {
        let fits = (native.code.len(), sum_of(&native.code)) == (self.length, self.sum);
        let named = self.check.as_ref().map_or(0, |c| c.loads.len());
        NOTED.set(Some((fits, named, BTreeSet::new())));
        if !fits {
            return None;
        }
        for s in &self.stretches {
            let words = s.words.iter().copied().chain(std::iter::repeat(S_NOP));
            for (at, word) in (s.from..s.to).step_by(4).zip(words) {
                native.code[at..at + 4].copy_from_slice(&word.to_le_bytes());
            }
        }
        self.check.clone()
    }
}

/// The entries as a file has them, `program` without the container.
impl fmt::Display for Correction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{:x} {:016x}", self.length, self.sum)?;
        for s in &self.stretches {
            write!(f, "replace {:x} {:x}", s.from, s.to)?;
            s.words.iter().try_for_each(|w| write!(f, " {w:x}"))?;
            writeln!(f)?;
        }
        if let Some(c) = &self.check {
            write!(
                f,
                "check {:x} {:x} {:x} {:x} {:x}",
                c.image.0, c.image.1, c.record.0, c.record.1, c.bit
            )?;
            c.loads.iter().try_for_each(|l| write!(f, " {l:x}"))?;
            writeln!(f)?;
        }
        Ok(())
    }
}

/// Finds a console container's correction.
pub type Find = fn(&[u8]) -> Option<&'static Correction>;

static FIND: OnceLock<Find> = OnceLock::new();

/// Every translation made from here on takes the correction `find` has for
/// its container. The caller keeps corrected translations apart from the
/// others (this crate keeps none). The first call counts.
pub fn use_corrections(find: Find) {
    let _ = FIND.set(find);
}

/// The correction of `container`, if one is in use.
pub(super) fn find(container: &[u8]) -> Option<&'static Correction> {
    FIND.get().and_then(|find| find(container))
}
