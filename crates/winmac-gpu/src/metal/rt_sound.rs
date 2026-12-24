// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
//! mac: no top level is built from an instance that could make Metal's build or a ray run away (`WINMAC_RT_TOP_SOUND=1`,
//! off unless set).
//!
//! An instance whose matrix holds no number, an infinite one or one beyond 100,000 gets the stand-in bottom level, no
//! ray meets it (mask 0), and a matrix that has an inverse. One that names a bottom level whose build has not reached
//! the GPU's queue yet gets the same when the list is handed over: a record names an object when it is recorded, so a
//! list recorded later and submitted earlier could name one whose memory still holds whatever lay there. The next frame
//! names it again, built. Nothing else changes; without either case the buffer's bytes are the same.
//!
//! The matrices are looked at on the way of `WINMAC_RT_TOP_ONCE=1`; what `WINMAC_RT_TABLE_LATE=2` takes into a build later
//! is not.

use super::*;

#[path = "rt_sound_words.rs"]
mod words;
use words::{Words, hide};

/// The matrix of an instance no ray meets ([`words::still`]).
pub(super) fn still(t: &[u32; 12]) -> [u32; 12] {
    words::still(t)
}

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_RT_TOP_SOUND");
        if on {
            tracing::info!("WINMAC_RT_TOP_SOUND=1: instances with a broken matrix or a bottom level not built yet are masked out");
        }
        on
    })
}

/// The objects made whose build has not been handed over, by address.
static UNSENT: Mutex<Option<HashSet<u64, BuildFxAddrHasher>>> = Mutex::new(None);

/// Instances with a broken matrix; top levels with one; instances of a bottom level not built yet; such top levels;
/// structures traced or copied from ahead of their build.
static SEEN: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

fn unsent<T>(f: impl FnOnce(&mut HashSet<u64, BuildFxAddrHasher>) -> T) -> T {
    f(UNSENT.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashSet::default))
}

fn at(o: &Object) -> u64 {
    std::ptr::from_ref(o) as u64
}

/// `o` was made: nothing has built it.
pub(super) fn made(o: &Arc<Object>) {
    if on() {
        unsent(|u| u.insert(at(o)));
    }
}

/// `o` is built by what has just been handed over, or is no more.
pub(super) fn sent(o: &Object) {
    if on() {
        unsent(|u| u.remove(&at(o)));
    }
}

/// `n` of the instances of the top level at `dest` had a broken matrix.
pub(super) fn broken(dest: u64, of: usize, n: u64) {
    if n == 0 || !on() {
        return;
    }
    let (all, tops) = (SEEN[0].fetch_add(n, Ordering::Relaxed) + n, SEEN[1].fetch_add(1, Ordering::Relaxed) + 1);
    if tops <= 8 || tops % 1000 == 0 {
        tracing::warn!(dest = format_args!("{dest:#x}"), instances = of, broken = n, all, tops, "metal rt: instances with a broken matrix are masked out");
    }
}

/// The list that names `kept` is about to be handed to the GPU's queue: nothing of it has been committed.
pub(super) fn handed_over(kept: &[Kept]) {
    if !on() {
        return;
    }
    // What names an object nothing has built, found under the lock and seen to after it.
    let mut tops: Vec<(&Arc<Built>, Vec<u64>)> = Vec::new();
    let mut early: Vec<&Arc<Built>> = Vec::new();
    unsent(|u| {
        for k in kept {
            if let Kept::Building(b) = k {
                u.remove(&at(&b.object));
            }
        }
        if u.is_empty() {
            return;
        }
        let ahead = |o: &Arc<Object>| u.contains(&at(o)) && !o.submitted.load(Ordering::Acquire);
        for k in kept {
            match k {
                Kept::Building(b) if b.top => {
                    let ids: Vec<u64> = b.holds.iter().filter(|o| ahead(o)).map(|o| o.id).collect();
                    if !ids.is_empty() {
                        tops.push((b, ids));
                    }
                }
                Kept::Built(b) if ahead(&b.object) => early.push(b),
                _ => {}
            }
        }
    });
    for (b, ids) in tops {
        let n = masked(b, &ids);
        let (all, tops) = (SEEN[2].fetch_add(n, Ordering::Relaxed) + n, SEEN[3].fetch_add(1, Ordering::Relaxed) + 1);
        if tops <= 8 || tops % 1000 == 0 {
            tracing::warn!(structure = b.object.id, instances = b.members, bottoms = ids.len(), masked = n, all, tops, "metal rt: a top level is handed over ahead of a bottom level's build; its instances are masked out");
        }
    }
    for b in early {
        let n = SEEN[4].fetch_add(1, Ordering::Relaxed) + 1;
        if n <= 8 || n % 1000 == 0 {
            tracing::warn!(structure = b.object.id, top = b.top, n, "metal rt: a structure is traced or copied from ahead of its build");
        }
    }
}

/// The instances of `b` that name one of `ids` are masked out in the buffer its build reads.
fn masked(b: &Built, ids: &[u64]) -> u64 {
    let n = b.members as usize;
    let (Some(data), Some(stand)) = (&b.data, super::super::metal().and_then(stand_in)) else { return 0 };
    if data.cpu == 0 || array_at(n) > data.len {
        return 0;
    }
    // SAFETY: the records lie aligned inside the buffer, as [`instances`] wrote them (`records_at`); no command that
    // reads it has been committed, and one thread hands a list over.
    let records = unsafe { std::slice::from_raw_parts_mut((data.cpu as *mut u8).add(records_at(n)).cast::<Words>(), n) };
    hide(records, ids, stand.object.id)
}
