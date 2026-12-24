//! mac: whether the title writes a top level's instance table after the call that builds it (`WINMAC_RT_TABLE_LATE`, off
//! unless set).
//!
//! The console's GPU reads the table when the build runs. This layer reads it when the build is recorded. What a title
//! writes between the two its structure lacks: a ray then finds the instance under the record number the table had at the
//! call, while the title's programs that shade the hit read the table as it is, find a record of another program and
//! write black. `1`: the table is read again when the list is handed to the GPU's queue, and once more when the GPU has
//! finished a list that builds or traces the structure, before the title is told; what differs is counted. `2`: what
//! changed before the list was handed over is also taken into the build's buffer, which no command has read yet
//! (`rt_late_words.rs`). A table written over while the GPU still works is only counted: there the title's programs, not
//! the structure, read the wrong words.

use super::*;
use std::cell::RefCell;

#[path = "rt_late_words.rs"]
mod words;
use words::{Words, differ, take};

/// 0: off.
fn mode() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = std::env::var("WINMAC_RT_TABLE_LATE").ok().and_then(|v| v.trim().parse().ok()).filter(|m| *m <= 2).unwrap_or(0);
        if mode > 0 {
            tracing::info!(mode, "WINMAC_RT_TABLE_LATE: instance tables are read again when their list is handed over and when it is finished");
        }
        mode
    })
}

thread_local! {
    /// Of the call a thread is in: the structures it builds and where their tables are.
    static NAMED: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
}

/// The top level built at `dest` has its instance table at `at`.
pub(crate) fn named(dest: u64, at: u64) {
    if mode() == 0 {
        return;
    }
    NAMED.with(|n| {
        let mut n = n.borrow_mut();
        n.retain(|e| e.0 != dest);
        if n.len() >= 64 {
            n.remove(0);
        }
        n.push((dest, at));
    });
}

/// A top level's table: where it is, and its words as the build has them.
pub(super) struct Table {
    at: u64,
    read: Mutex<Vec<[u32; 16]>>,
}

/// The table of the top level `job` describes, to be kept beside the structure.
pub(super) fn keep(job: &Job) -> Option<Table> {
    if mode() == 0 || job.instances.is_empty() {
        return None;
    }
    let at = NAMED.with(|n| {
        let mut n = n.borrow_mut();
        n.iter().position(|e| e.0 == job.dest).map(|i| n.remove(i).1)
    })?;
    Some(Table { at, read: Mutex::new(job.instances.clone()) })
}

impl Table {
    fn again(&self, n: usize) -> Option<Vec<[u32; 16]>> {
        let mut d = vec![[0u32; 16]; n];
        // SAFETY: plain data of that many bytes.
        let bytes = unsafe { std::slice::from_raw_parts_mut(d.as_mut_ptr().cast::<u8>(), n * 64) };
        crate::host::read_into(self.at as *const u8, bytes).then_some(d)
    }
}

/// Of one place a table is read again at: tables read, tables that differed, tables no longer readable, their instances,
/// instances that differed, in their transform, number or mask, record or flags, bottom level; and instances taken.
struct Seen([AtomicU64; 10]);

static OVER: Seen = Seen([const { AtomicU64::new(0) }; 10]);
static BACK: Seen = Seen([const { AtomicU64::new(0) }; 10]);

impl Seen {
    fn add(&self, i: usize, n: u64) -> u64 {
        self.0[i].fetch_add(n, Ordering::Relaxed) + n
    }

    /// One table's words, `old` as the build has them and `now`; the first few that differ are said.
    fn table(&self, place: &'static str, b: &Built, old: &[[u32; 16]], now: &[[u32; 16]], from: usize) -> words::Changed {
        let c = differ(old, now, from);
        self.add(3, old.len() as u64);
        for (i, n) in [(4, c.any), (5, c.transform), (6, c.id), (7, c.record), (8, c.bottom)] {
            self.add(i, n);
        }
        if let Some(first) = c.first
            && self.add(1, 1) <= 8
        {
            tracing::info!(place, structure = b.object.id, instances = old.len(), changed = c.any, first, was = ?&old[first][12..], is = ?&now[first][12..], "metal rt: an instance table changed since its build was recorded");
        }
        c
    }

    fn say(&self, place: &'static str) {
        let n: [u64; 10] = std::array::from_fn(|i| self.0[i].load(Ordering::Relaxed));
        tracing::info!(
            "metal rt: instance tables read again {place}: {} tables, {} of them changed, {} not readable; {} instances, {} changed (transform {}, number or mask {}, record or flags {}, bottom level {}), {} taken",
            n[0], n[1], n[2], n[3], n[4], n[5], n[6], n[7], n[8], n[9]
        );
    }
}

/// The list that names `kept` is about to be handed to the GPU's queue: nothing of it has been committed.
pub(super) fn handed_over(kept: &[Kept]) {
    if mode() == 0 {
        return;
    }
    for k in kept {
        let Kept::Building(b) = k else { continue };
        let Some(t) = &b.table else { continue };
        let mut read = t.read.lock().unwrap_or_else(|e| e.into_inner());
        let tables = OVER.add(0, 1);
        match t.again(read.len()) {
            None => {
                OVER.add(2, 1);
            }
            Some(now) => {
                let c = OVER.table("when handed over", b, &read, &now, 0);
                if mode() == 2 && c.any > 0 {
                    OVER.add(9, into_build(b, &mut read, &now));
                }
            }
        }
        if tables == 50 || tables % 2500 == 0 {
            OVER.say("when handed over");
            BACK.say("when finished");
        }
    }
}

/// What changed is written into the buffer the build of `b` reads.
fn into_build(b: &Built, read: &mut [[u32; 16]], now: &[[u32; 16]]) -> u64 {
    let n = read.len();
    let (Some(data), Some(stand)) = (&b.data, super::super::metal().and_then(stand_in)) else { return 0 };
    if data.cpu == 0 || array_at(n) > data.len {
        return 0;
    }
    // SAFETY: the two arrays lie apart and aligned inside the buffer, as [`instances`] wrote them (`records_at`,
    // `array_at`); no command that reads it has been committed, and the table's lock is held.
    let (contributions, records) = unsafe {
        let base = data.cpu as *mut u8;
        (
            std::slice::from_raw_parts_mut(base.add(CONTRIBUTIONS_AT).cast::<u32>(), n),
            std::slice::from_raw_parts_mut(base.add(records_at(n)).cast::<Words>(), n),
        )
    };
    take(contributions, records, read, now, stand.object.id)
}

/// The GPU has finished the list that names `kept`, and the title has not been told. The transforms are left out: a
/// program of the title turns them in place once the structures are built.
pub(crate) fn handed_back(kept: &[Kept]) {
    if mode() == 0 {
        return;
    }
    for k in kept {
        let (Kept::Built(b) | Kept::Building(b)) = k else { continue };
        let Some(t) = &b.table else { continue };
        let read = t.read.lock().unwrap_or_else(|e| e.into_inner());
        BACK.add(0, 1);
        match t.again(read.len()) {
            None => {
                BACK.add(2, 1);
            }
            Some(now) => {
                BACK.table("when finished", b, &read, &now, 12);
            }
        }
    }
}
