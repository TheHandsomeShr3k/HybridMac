// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
//! A fault of the title's own: a reference that is given back twice (`WINMAC_REFERENCE_FIX=1`; off unless set).
//!
//! Every person, vehicle and thing of the title has a list of all that refer to it, so that nobody goes on using it once it
//! is gone. The entries of all these lists lie in one table behind one lock. Whatever refers to a thing may go first: then it
//! gives its entry back. Or the thing goes first: then every reference in its list is emptied, and its entry given back.
//!
//! The title does both on several threads at once. Wherever it changes a reference it looks at it again once it has the lock,
//! since the thing may have gone while it waited. Where something that refers to a thing goes away itself, it does not: it
//! looks, waits for the lock and gives the entry back. If the thing went in between, that entry is nobody's any more, and the
//! title reads at address 8 and falls. Or it is somebody else's by now, and that one is never told when its own thing goes.
//!
//! All of that runs through one function. Ours takes the same lock first (who has it may take it again) and asks: is the entry
//! in use, and if it says that it is the first of a list, is it the first of this one? If not, somebody was faster, and there
//! is nothing left to give back.
//!
//! Only an offset and short byte patterns of the build are stored here (docs/asset-policy.md). They are compared before
//! anything is written, so another build of the title is left as it is.
// Who calls it is only built for Windows.
#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

/// The switch.
pub const SWITCH: &str = "WINMAC_REFERENCE_FIX";

/// The function that gives an entry back, `(thing, entry)`: where it is, and the whole instructions it begins with, which the
/// hook displaces (it keeps two registers and makes room on the stack; nothing is relative to where it is).
const GIVE_BACK: (usize, [u8; 6]) = (0x052E_2B10, [0x56, 0x57, 0x48, 0x83, 0xEC, 0x28]);
/// What it uses, in the order of [`USED`]: how far in the instruction is, and its bytes ahead of a distance of 32 bits.
const USES: [(usize, &[u8]); 4] = [(0x009, &[0x48, 0x8D, 0x0D]), (0x012, &[0xE8]), (0x139, &[0xE9]), (0x017, &[0x48, 0x8B, 0x0D])];
/// How it reads the table, an entry and a thing: [`Table`], [`BEFORE`] and [`FIRST`] are true only of these.
const FORM: [(usize, &[u8]); 3] = [
    (0x02F, &[0x4C, 0x8B, 0x49, 0x28, 0x48, 0x8B, 0x11, 0x44, 0x8B, 0x51, 0x08]),
    (0x050, &[0x41, 0x0F, 0xB7, 0x40, 0x08]),
    (0x143, &[0x66, 0x89, 0x7E, 0x08]),
];
/// As much of it as is looked at.
const LENGTH: usize = 0x147;

/// The title's table of entries.
#[repr(C)]
struct Table {
    entries: *const u8,
    /// Of one entry, in bytes.
    length: u32,
    _other: [u32; 7],
    /// A bit for each entry.
    in_use: *const u8,
}
const _: () = assert!(std::mem::offset_of!(Table, length) == 0x08 && std::mem::offset_of!(Table, in_use) == 0x28);
/// Where an entry has the number of the one before it in its list.
const BEFORE: usize = 8;
/// Where a thing has the number of the first entry in its list.
const FIRST: usize = 8;
const NONE: u16 = u16::MAX;

/// The lock, who takes it, who leaves it, and where the table's address is.
static USED: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
/// The title's function as it was.
static ITS_OWN: AtomicUsize = AtomicUsize::new(0);
/// How often it was asked, how often somebody had been faster, and how often of those the entry was somebody else's by then.
static ASKED: AtomicU64 = AtomicU64::new(0);
static LATE: AtomicU64 = AtomicU64::new(0);
static TAKEN: AtomicU64 = AtomicU64::new(0);

/// Whether the switch's value asks for it.
fn asked_for(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim(), "1" | "on"))
}

/// The addresses in [`USED`], out of the function's own `code` at `at`; `None` if it is not the code this was written for.
fn used(at: usize, code: &[u8]) -> Option<[usize; 4]> {
    let is = |&(from, bytes): &(usize, &[u8])| code.get(from..from + bytes.len()) == Some(bytes);
    if !code.starts_with(&GIVE_BACK.1) || !USES.iter().chain(&FORM).all(is) {
        return None;
    }
    let mut out = [0; 4];
    for (out, (from, bytes)) in out.iter_mut().zip(USES) {
        let end = from + bytes.len() + 4;
        let distance = i32::from_le_bytes(code.get(end - 4..end)?.try_into().ok()?);
        *out = (at + end).checked_add_signed(distance as isize)?;
    }
    Some(out)
}

/// Whose an entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Whose {
    Its,
    Nobodys,
    Anothers,
}

/// Whether `entry` is still one of `thing`'s. To be asked by who has the lock.
///
/// # Safety
/// `table` is the title's, and `thing` has or had a list in it.
unsafe fn whose(table: &Table, thing: usize, entry: u16) -> Whose {
    let n = usize::from(entry);
    // SAFETY: the title reads the same of an entry that is in use, and writes to the thing where it is the first of a list.
    unsafe {
        if table.in_use.add(n / 8).read_volatile() >> (n % 8) & 1 == 0 {
            return Whose::Nobodys;
        }
        let before = table.entries.add(n * table.length as usize + BEFORE).cast::<u16>().read_volatile();
        if before != NONE || ((thing + FIRST) as *const u16).read_volatile() == entry { Whose::Its } else { Whose::Anothers }
    }
}

type Lock = unsafe extern "system" fn(usize);
type GiveBack = unsafe extern "system" fn(usize, u32);

/// In place of the title's function.
///
/// # Safety
/// As for the title's own; [`USED`] and [`ITS_OWN`] are set.
unsafe extern "system" fn give_back(thing: usize, entry: u32) {
    let [lock, take, leave, table] = USED.each_ref().map(|u| u.load(Relaxed));
    // SAFETY: the title's own functions and table, found in the code that uses them so.
    let whose = unsafe {
        let (take, leave) = (std::mem::transmute::<usize, Lock>(take), std::mem::transmute::<usize, Lock>(leave));
        take(lock);
        // Only who has the lock counts.
        ASKED.store(ASKED.load(Relaxed) + 1, Relaxed);
        // There is no table before the title makes it and after it has taken it down.
        let whose = (*(table as *const *const Table)).as_ref().map_or(Whose::Nobodys, |table| whose(table, thing, entry as u16));
        if whose == Whose::Its {
            std::mem::transmute::<usize, GiveBack>(ITS_OWN.load(Relaxed))(thing, entry);
        }
        leave(lock);
        whose
    };
    if whose != Whose::Its {
        late(whose);
    }
}

/// Somebody was faster: counted, and told the first 16 times and then each time it has happened twice as often.
#[cold]
fn late(whose: Whose) {
    if whose == Whose::Anothers {
        TAKEN.fetch_add(1, Relaxed);
    }
    let times = LATE.fetch_add(1, Relaxed) + 1;
    if times <= 16 || times.is_power_of_two() {
        let (taken, asked) = (TAKEN.load(Relaxed), ASKED.load(Relaxed));
        tracing::warn!(times, taken, asked, "references: an entry was to be given back that was no longer there, so nothing was done ({SWITCH})");
    }
}

/// Puts the hook in place where the switch asks for it, and says what became of it.
///
/// # Safety
/// `base` is the mapped title image; no title thread runs yet.
#[cfg(windows)]
pub unsafe fn install(base: usize) {
    if !asked_for(std::env::var(SWITCH).ok().as_deref()) {
        return;
    }
    // SAFETY: the caller's promise.
    match unsafe { hook(base + GIVE_BACK.0) } {
        Ok(()) => println!("references     given back once only ({SWITCH})"),
        Err(why) => println!("references     the title's own: {why}"),
    }
}

/// # Safety
/// `at` is mapped code of the title's image, of which no thread runs yet.
#[cfg(windows)]
unsafe fn hook(at: usize) -> Result<(), String> {
    // SAFETY: inside the mapped image; only read.
    let code = unsafe { std::slice::from_raw_parts(at as *const u8, LENGTH) };
    let found = used(at, code).ok_or("another build of the title")?;
    for (to, from) in USED.iter().zip(found) {
        to.store(from, Relaxed);
    }
    // SAFETY: the start of the title's function of this signature, its first instructions compared by `detour`; they are
    // whole, hold no branch and nothing relative to where they are, and no title thread runs.
    unsafe { winmac_loader::detour::detour(at, &GIVE_BACK.1, &[], give_back as *const () as usize, &ITS_OWN) }
        .map_err(|e| format!("not hooked: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Code with what [`used`] looks for, and made-up distances.
    fn code(distances: [i32; 4]) -> Vec<u8> {
        let mut code = vec![0xCC; LENGTH];
        code[..6].copy_from_slice(&GIVE_BACK.1);
        for (from, bytes) in USES.iter().chain(&FORM) {
            code[*from..from + bytes.len()].copy_from_slice(bytes);
        }
        for ((from, bytes), distance) in USES.iter().zip(distances) {
            code[from + bytes.len()..][..4].copy_from_slice(&distance.to_le_bytes());
        }
        code
    }

    #[test]
    fn what_it_uses_is_read_out_of_its_own_code() {
        let found = used(0x10_0000, &code([0x100, -0x200, 0x300, 0])).unwrap();
        // Each counts from the end of its instruction.
        assert_eq!(found, [0x10_0010 + 0x100, 0x10_0017 - 0x200, 0x10_013E + 0x300, 0x10_001E]);
    }

    #[test]
    fn any_other_code_is_left_alone() {
        let good = code([0; 4]);
        assert!(used(0x1000, &good).is_some());
        let looked_at = (0..6).chain(USES.iter().chain(&FORM).flat_map(|(from, bytes)| *from..from + bytes.len()));
        for at in looked_at {
            let mut other = good.clone();
            other[at] ^= 1;
            assert_eq!(used(0x1000, &other), None, "byte {at:#x}");
        }
        assert_eq!(used(0x1000, &good[..LENGTH - 1]), None, "cut off");
        assert_eq!(used(0x1000, &[]), None);
    }

    #[test]
    fn the_switch() {
        assert!(["1", " 1 ", "on"].iter().all(|v| asked_for(Some(v))));
        assert!(["", "0", "off", "2"].iter().all(|v| !asked_for(Some(v))) && !asked_for(None));
    }

    const ENTRIES: usize = 64;
    /// The title's lists in small: as many entries as there are bits, 16 bytes each.
    struct Lists {
        entries: Vec<[u16; 8]>,
        in_use: [u8; ENTRIES / 8],
        table: Table,
    }
    /// A thing: the number of the first entry in its list is at 8.
    #[repr(C)]
    struct Thing {
        what: u64,
        first: u16,
    }

    impl Lists {
        fn new() -> Box<Self> {
            let table = Table { entries: std::ptr::null(), length: 16, _other: [0; 7], in_use: std::ptr::null() };
            let mut new = Box::new(Lists { entries: vec![[0; 8]; ENTRIES], in_use: [0; ENTRIES / 8], table });
            new.table.entries = new.entries.as_ptr().cast();
            new.table.in_use = new.in_use.as_ptr();
            new
        }
        /// A reference to `thing` comes ahead of the others in its list.
        fn refer(&mut self, thing: &mut Thing, entry: u16) {
            self.in_use[usize::from(entry) / 8] |= 1 << (entry % 8);
            self.entries[usize::from(entry)][4..6].copy_from_slice(&[NONE, thing.first]);
            if thing.first != NONE {
                self.entries[usize::from(thing.first)][4] = entry;
            }
            thing.first = entry;
        }
        /// The thing goes, and with it its list.
        fn goes(&mut self, thing: &mut Thing) {
            while thing.first != NONE {
                let entry = usize::from(thing.first);
                self.in_use[entry / 8] &= !(1 << (entry % 8));
                thing.first = self.entries[entry][5];
            }
        }
        fn whose(&self, thing: &Thing, entry: u16) -> Whose {
            // SAFETY: a table of this form, and a thing with a list in it.
            unsafe { whose(&self.table, std::ptr::from_ref(thing) as usize, entry) }
        }
    }

    #[test]
    fn an_entry_is_given_back_while_it_is_there_and_not_after_it() {
        let mut lists = Lists::new();
        let (mut car, mut man) = (Thing { what: 1, first: NONE }, Thing { what: 2, first: NONE });
        for entry in [3, 17, 63] {
            lists.refer(&mut car, entry);
        }
        lists.refer(&mut man, 5);
        // The first, one in the middle and the last of a list.
        let the_cars = |lists: &Lists, car: &Thing| [3, 17, 63].map(|entry| lists.whose(car, entry));
        assert_eq!((the_cars(&lists, &car), lists.whose(&man, 5)), ([Whose::Its; 3], Whose::Its));
        assert_eq!(lists.whose(&car, 4), Whose::Nobodys, "never in use");
        lists.goes(&mut car);
        assert_eq!((the_cars(&lists, &car), lists.whose(&man, 5)), ([Whose::Nobodys; 3], Whose::Its), "the car is gone, and its list with it");
        // Somebody else has the entry by now: a reference to the man.
        lists.refer(&mut man, 17);
        assert_eq!(the_cars(&lists, &car), [Whose::Nobodys, Whose::Anothers, Whose::Nobodys]);
        assert_eq!([5, 17].map(|entry| lists.whose(&man, entry)), [Whose::Its; 2]);
        assert_eq!((car.what, man.what), (1, 2));
    }

    /// What the hook calls, in the order it does.
    static CALLS: Mutex<Vec<(&str, usize, u32)>> = Mutex::new(Vec::new());
    unsafe extern "system" fn takes(lock: usize) {
        CALLS.lock().unwrap().push(("takes", lock, 0));
    }
    unsafe extern "system" fn leaves(lock: usize) {
        CALLS.lock().unwrap().push(("leaves", lock, 0));
    }
    unsafe extern "system" fn gives_back(thing: usize, entry: u32) {
        CALLS.lock().unwrap().push(("gives back", thing, entry));
    }

    #[test]
    fn the_hook_looks_under_the_lock_and_leaves_it_in_any_case() {
        let mut lists = Lists::new();
        let (mut car, mut man) = (Thing { what: 1, first: NONE }, Thing { what: 2, first: NONE });
        lists.refer(&mut car, 9);
        lists.refer(&mut man, 30);
        let mut table: *const Table = &raw const lists.table;
        let all = [0x77, takes as *const () as usize, leaves as *const () as usize, &raw const table as usize];
        for (to, from) in USED.iter().zip(all) {
            to.store(from, Relaxed);
        }
        ITS_OWN.store(gives_back as *const () as usize, Relaxed);
        let at = &raw const car as usize;
        let calls = |entry| {
            // SAFETY: all that it uses was set above.
            unsafe { give_back(at, entry) };
            (std::mem::take(&mut *CALLS.lock().unwrap()), [&ASKED, &LATE, &TAKEN].map(|n| n.load(Relaxed)))
        };
        assert_eq!(calls(9), (vec![("takes", 0x77, 0), ("gives back", at, 9), ("leaves", 0x77, 0)], [1, 0, 0]));
        // The upper half of the second argument is anything.
        assert_eq!(calls(0xABCD_0009), (vec![("takes", 0x77, 0), ("gives back", at, 0xABCD_0009), ("leaves", 0x77, 0)], [2, 0, 0]));
        assert_eq!(calls(10), (vec![("takes", 0x77, 0), ("leaves", 0x77, 0)], [3, 1, 0]), "nobody's");
        assert_eq!(calls(30), (vec![("takes", 0x77, 0), ("leaves", 0x77, 0)], [4, 2, 1]), "the man's");
        // SAFETY: read by the hook only, which does not run now.
        unsafe { (&raw mut table).write_volatile(std::ptr::null()) };
        assert_eq!(calls(9), (vec![("takes", 0x77, 0), ("leaves", 0x77, 0)], [5, 3, 1]), "no table any more");
    }
}
