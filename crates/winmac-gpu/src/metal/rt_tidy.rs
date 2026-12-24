//! mac: memory the ray structures no longer fill goes back to the system while the title runs. Two switches, both off
//! unless set; what is traced and what is drawn stay the same.
//!
//! `WINMAC_METAL_RT_HEAP_TIDY=1`: the Metal structures lie in heaps of 64 MiB (`alloc_as_pooled` of the bridge), and a heap
//! is given back only when nothing is left in it. After a peak a few bottom levels keep each of them (a mission of 23
//! December: 901 MiB of heaps for 339 to 402 MiB of structures, from its eighth minute to its end). The heap with the
//! least in it is emptied while the others have the room for what it holds: no new structure goes into it
//! ([`super::Metal::structure_heaps`]), a bottom level at rest is copied into another heap by a list that builds bottom
//! levels anyway ([`copies`]), and one that is built again gets its new place then ([`elsewhere`]). A copy takes its source's place in
//! [`MAP`] when the GPU has run the list that made it, unless the title has built or ended that bottom level meanwhile.
//! No top level is ever moved, and no heap one lies in is emptied: lists recorded earlier in the same frame would trace its old
//! object, whose hits then shade black (the dark shimmer of `WINMAC_RT_TOP_ROOM`).
//!
//! `WINMAC_METAL_RT_POSITIONS_CLOSE=1` (with `WINMAC_METAL_RT_POSITIONS_PARTS`): a part of the positions' pool is let go
//! once the other parts have had room for its copies for [`LONG`]. No copy goes into it any more, those of bottom levels
//! at rest are written into the others by the CPU, and when nothing lies in it, its buffer goes back to the system. It gets
//! another one when it is opened again ([`Parts::renew`]). (`setPurgeableState` gives nothing back on macOS 27.2.1: the same
//! footprint, and the words are still there.)

use super::*;
use std::sync::Weak;
use std::sync::atomic::AtomicBool;

/// How often the heaps and the pool are looked at.
const LOOK: Duration = Duration::from_millis(500);
/// Frames the GPU has run since a bottom level was last built before it counts as at rest: one that is built again
/// moves by [`elsewhere`].
const IDLE: u64 = 60;
/// Frames the GPU has run after the one a list was handed over in before what it wrote is used elsewhere.
const PUBLISH: u64 = 2;
/// What one call moves at most.
const CALL_MOST: usize = 2;
const CALL_BYTES: u64 = 2 << 20;
/// The room the other heaps keep beyond what the emptied one holds: one heap's worth, so that the next peak finds it.
const SPARE: u64 = 64 << 20;
/// How long one heap or part is worked at, and how long it is left alone when that was not enough.
const TRY: Duration = Duration::from_secs(20);
const GIVE_UP: Duration = Duration::from_secs(60);

/// Bottom levels copied into another heap and in use there; their bytes; copies the title was faster than; bottom
/// levels built anew in another heap; heaps emptied; heaps given up.
static HEAP_COUNTS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];

/// `WINMAC_METAL_RT_HEAP_TIDY=1`.
fn heaps_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_METAL_RT_HEAP_TIDY"))
}

/// The heap being emptied, 0: none. Set once a look ([`heaps_look`]), read by every thread that records builds.
static TARGET: AtomicU64 = AtomicU64::new(0);

pub(super) fn emptying() -> bool {
    TARGET.load(Ordering::Relaxed) != 0
}

/// The heaps in which something lies that nothing ever builds again: the stand-in, the empty top level.
static STAY: Mutex<Vec<u64>> = Mutex::new(Vec::new());

pub(super) fn stays(object: &Object) {
    STAY.lock().unwrap_or_else(|e| e.into_inner()).push(object.heap);
}

struct Staged {
    dest: u64,
    from: Weak<Built>,
    to: Arc<Built>,
}

struct Heaps {
    looked: Option<Instant>,
    since: Option<Instant>,
    /// Heaps left alone, and until when.
    alone: Vec<(u64, Instant)>,
    /// The bottom levels at rest in the heap being emptied.
    queue: VecDeque<(u64, Weak<Built>)>,
    /// Copies whose list the GPU has not run yet.
    staged: Vec<Staged>,
    /// No other heap had the room in one piece.
    full: bool,
}

static HEAPS: Mutex<Heaps> =
    Mutex::new(Heaps { looked: None, since: None, alone: Vec::new(), queue: VecDeque::new(), staged: Vec::new(), full: false });

/// Which heap to empty: `target` while the others still have the room for what is left in it, else the one with the
/// least in it that they have the room for and [`SPARE`] more; 0: none. None of `leave`.
fn pick(heaps: &[super::super::bridge::StructureHeap], target: u64, leave: &[u64]) -> u64 {
    let free: u64 = heaps.iter().map(|h| h.size.saturating_sub(h.used)).sum();
    let fits = |h: &super::super::bridge::StructureHeap, spare: u64| {
        !leave.contains(&h.heap) && free.saturating_sub(h.size.saturating_sub(h.used)) >= h.used + spare
    };
    if let Some(h) = heaps.iter().find(|h| h.heap == target) {
        return if fits(h, SPARE / 2) { target } else { 0 };
    }
    heaps.iter().filter(|&h| h.used > 0 && fits(h, SPARE)).min_by_key(|h| h.used).map_or(0, |h| h.heap)
}

impl Built {
    /// This bottom level in another Metal structure (one a list is about to copy it into), or with its positions in another
    /// place of the pool; everything else as it is, so its next refit goes on from there.
    fn moved(&self, object: Arc<Object>, positions: Option<Arc<Range>>, refit_pool: Option<Arc<Mutex<RefitPool>>>, handed: u64) -> Built {
        Built {
            object,
            top: false,
            empty: false,
            shared: self.shared,
            usage: self.usage,
            data: None,
            holds: Vec::new(),
            members: self.members,
            positions,
            ranges: Vec::new(),
            side: None,
            shape: self.shape.clone(),
            sizes: self.sizes,
            updates: self.updates,
            compacted: self.compacted.clone(),
            cached_ib: self.cached_ib.clone(),
            refit_pool,
            auto_compacted: self.auto_compacted,
            stale_memo: AtomicU64::new(0),
            handed: AtomicU64::new(handed),
            small_tlas_fp: None,
            diag_key: self.diag_key,
            tlas_gen: 0,
            table: None,
        }
    }

    /// The frame the list that last built it was handed over in, 0 before. (A structure named at two addresses is
    /// never built in place: the frame its object was first handed over in.)
    fn built_in(&self) -> u64 {
        if self.shared { self.object.submitted_frame.load(Ordering::Acquire) } else { self.handed.load(Ordering::Acquire) }
    }

    /// The GPU has run `frames` frames after the one that built it.
    fn rests(&self, frames: u64, finished: u64) -> bool {
        let at = self.built_in();
        at != 0 && at + frames <= finished
    }
}

/// Once a present, from the thread that presents.
pub(super) fn look() {
    if heaps_on()
        && let Some(m) = super::super::metal()
    {
        heaps_look(m, super::super::memory::finished_frame(), Instant::now());
    }
    if closes() {
        pool_look(Instant::now());
    }
}

fn heaps_look(m: &Metal, finished: u64, now: Instant) {
    let mut s = HEAPS.lock().unwrap_or_else(|e| e.into_inner());
    publish(&mut s, finished);
    if s.looked.is_some_and(|t| now.duration_since(t) < LOOK) {
        return;
    }
    s.looked = Some(now);
    s.alone.retain(|a| a.1 > now);
    let mut target = TARGET.load(Ordering::Relaxed);
    if target != 0 && (s.full || s.since.is_some_and(|t| now.duration_since(t) > TRY)) {
        s.alone.push((target, now + GIVE_UP));
        HEAP_COUNTS[5].fetch_add(1, Ordering::Relaxed);
    }
    s.full = false;
    let Some(heaps) = m.structure_heaps(target) else {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::warn!("WINMAC_METAL_RT_HEAP_TIDY: this bridge does not say what lies in its heaps; nothing is moved"));
        s.looked = Some(now + Duration::from_secs(3600));
        return;
    };
    if heaps.is_empty() {
        return;
    }
    let mut leave: Vec<u64> = s.alone.iter().map(|a| a.0).collect();
    leave.extend(STAY.lock().unwrap_or_else(|e| e.into_inner()).iter());
    leave.extend(map_read().ordered.values().filter(|b| b.top).map(|b| b.object.heap));
    if target != 0 && !heaps.iter().any(|h| h.heap == target) {
        HEAP_COUNTS[4].fetch_add(1, Ordering::Relaxed);
        say(&heaps, "a heap emptied and given back");
    }
    let next = pick(&heaps, target, &leave);
    if next != target {
        target = next;
        s.since = Some(now);
        m.structure_heaps(target);
        TARGET.store(target, Ordering::Relaxed);
    }
    s.queue.clear();
    if target != 0 {
        let at_rest: Vec<(u64, Weak<Built>)> = map_read()
            .ordered
            .iter()
            .filter(|(_, b)| b.object.heap == target && !b.top && !b.empty && !b.shared && b.rests(IDLE, finished))
            .map(|(&dest, b)| (dest, Arc::downgrade(b)))
            .collect();
        s.queue.extend(at_rest);
    }
}

fn say(heaps: &[super::super::bridge::StructureHeap], what: &str) {
    let c: [u64; 6] = std::array::from_fn(|i| HEAP_COUNTS[i].load(Ordering::Relaxed));
    let mib = |b: u64| b as f64 / f64::from(1u32 << 20);
    tracing::info!(
        "metal rt: heaps (WINMAC_METAL_RT_HEAP_TIDY): {what}; now {} of {:.0} MiB with {:.0} MiB in use; since the start: {} bottom levels moved ({:.0} MiB), {} built anew in another heap, \
         {} copies not needed any more, {} heaps emptied, {} given up",
        heaps.len(), mib(heaps.iter().map(|h| h.size).sum()), mib(heaps.iter().map(|h| h.used).sum()), c[0], mib(c[1]), c[3], c[2], c[4], c[5]
    );
}

/// The copies the GPU has made take their sources' places, where a source still stands as it was copied.
fn publish(s: &mut Heaps, finished: u64) {
    let mut gone: Vec<Arc<Built>> = Vec::new();
    let mut i = 0;
    while i < s.staged.len() {
        let c = &s.staged[i];
        let from = c.from.upgrade();
        // (held here alone and never handed over: its list was dropped)
        if from.is_some() && !c.to.rests(PUBLISH, finished) && (c.to.built_in() != 0 || Arc::strong_count(&c.to) > 1) {
            i += 1;
            continue;
        }
        let Staged { dest, to, .. } = s.staged.swap_remove(i);
        let Some(from) = from.filter(|_| to.rests(PUBLISH, finished)) else {
            HEAP_COUNTS[2].fetch_add(1, Ordering::Relaxed);
            gone.push(to);
            continue;
        };
        let size = to.object.size;
        if let Some(old) = replace(dest, &from, to) {
            HEAP_COUNTS[2].fetch_add(1, Ordering::Relaxed);
            gone.push(old);
        } else {
            HEAP_COUNTS[0].fetch_add(1, Ordering::Relaxed);
            HEAP_COUNTS[1].fetch_add(size, Ordering::Relaxed);
        }
        gone.push(from);
    }
    drop(gone);
}

/// `to` takes the place of `from` at `dest`; back when another stands there by now.
fn replace(dest: u64, from: &Arc<Built>, to: Arc<Built>) -> Option<Arc<Built>> {
    let mut g = map();
    if g.get(&dest).is_some_and(|b| Arc::ptr_eq(b, from)) {
        // The one displaced is `from`, which the caller holds: nothing is dropped under the lock.
        g.insert(dest, to);
        None
    } else {
        Some(to)
    }
}

/// Records copies of bottom levels at rest into another heap, on a list that builds bottom levels; none the call itself
/// builds or asks about (`touched`).
pub(super) fn copies(m: &Metal, stream: &mut Stream, touched: impl Fn(u64) -> bool, kept: &mut Vec<Kept>) {
    let target = TARGET.load(Ordering::Relaxed);
    let Ok(mut s) = HEAPS.try_lock() else { return };
    let (mut n, mut bytes) = (0, 0);
    while n < CALL_MOST && bytes < CALL_BYTES {
        let Some((dest, from)) = s.queue.pop_front() else { break };
        let Some(from) = from.upgrade().filter(|b| b.object.heap == target && !touched(dest)) else { continue };
        if !structure(dest).is_some_and(|b| Arc::ptr_eq(&b, &from)) {
            continue;
        }
        let Some(object) = Object::in_heap(m, from.object.size, from.usage & 1 != 0, true) else {
            s.full = true;
            s.queue.clear();
            break;
        };
        stream.rt_copy(object.handle, from.object.handle, false);
        n += 1;
        bytes += object.size;
        let to = Arc::new(from.moved(object, from.positions.clone(), from.refit_pool.clone(), 0));
        kept.push(Kept::Building(to.clone()));
        s.staged.push(Staged { dest, from: Arc::downgrade(&from), to });
        kept.push(Kept::Built(from));
    }
}

/// A bottom level about to be built again where it stands: a new structure of `size` bytes in another heap when it stands in the
/// one being emptied. `moved`: how many this call has moved so; a whole build costs more than the refit it may replace.
pub(super) fn elsewhere(m: &Metal, standing: &Object, size: u64, top: bool, dynamic: bool, moved: &mut usize) -> Option<Arc<Object>> {
    let target = TARGET.load(Ordering::Relaxed);
    if target == 0 || top || standing.heap != target || size == 0 || *moved >= CALL_MOST {
        return None;
    }
    let made = Object::in_heap(m, size, dynamic, true)?;
    *moved += 1;
    HEAP_COUNTS[3].fetch_add(1, Ordering::Relaxed);
    Some(made)
}

/// How long the pool's other parts must have had the room before a part is let go, and the room they keep beyond it.
const LONG: Duration = Duration::from_secs(5);
const ROOM: u64 = 32 << 20;
/// One round of [`let_go`]: what it copies at most, and how long it then waits.
const ROUND_BYTES: u64 = 8 << 20;
const ROUND: Duration = Duration::from_millis(100);

/// The part to let go: of those open the one with the least in it, when the others have the room for that and [`ROOM`]
/// more. `free`: the pool's free runs, none of which lies across two parts of `step` bytes.
fn least(free: &Runs, opened: u128, step: u64) -> Option<usize> {
    let mut room = [0u64; 128];
    for (&at, &len) in &free.0 {
        room[(at / step) as usize] += len;
    }
    let all: u64 = room.iter().sum();
    let most = (0..128usize).filter(|&i| opened & 1 << i != 0).max_by_key(|&i| room[i])?;
    // What lies in it (step - room) fits where the others have room (all - room), and ROOM stays.
    (opened.count_ones() > 1 && all >= step + ROOM).then_some(most)
}

/// A thread is at work on a part.
static LETTING: AtomicBool = AtomicBool::new(false);

fn pool_look(now: Instant) {
    // When it was last looked at; since when there has been room; until when it is left alone.
    static SEEN: Mutex<(Option<Instant>, Option<Instant>, Option<Instant>)> = Mutex::new((None, None, None));
    if LETTING.load(Ordering::Acquire) {
        return;
    }
    let Some(p) = pool() else { return };
    let PoolMemory::Parts(parts) = &p.memory else {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::warn!("WINMAC_METAL_RT_POSITIONS_CLOSE needs WINMAC_METAL_RT_POSITIONS_PARTS: nothing is let go"));
        return;
    };
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.0.is_some_and(|t| now.duration_since(t) < LOOK) || seen.2.is_some_and(|t| t > now) {
        return;
    }
    seen.0 = Some(now);
    let part = {
        let s = p.state.lock().unwrap_or_else(|e| e.into_inner());
        least(&s.free, s.opened, parts.step)
    };
    let Some(part) = part else {
        seen.1 = None;
        return;
    };
    if now.duration_since(*seen.1.get_or_insert(now)) < LONG {
        return;
    }
    seen.1 = None;
    seen.2 = Some(now + LONG);
    LETTING.store(true, Ordering::Release);
    let started = std::thread::Builder::new().name("winmac-positions".into()).spawn(move || {
        let done = let_go(p, part, &|| super::super::memory::finished_frame(), TRY);
        if !done {
            SEEN.lock().unwrap_or_else(|e| e.into_inner()).2 = Some(Instant::now() + GIVE_UP);
        }
        LETTING.store(false, Ordering::Release);
    });
    if started.is_err() {
        LETTING.store(false, Ordering::Release);
    }
}

/// Lets part `part` of the pool go: nothing new goes into it from here on, what bottom levels at rest have in it is copied
/// into the others, and when it is empty its memory goes back. False: not within `long`, or the room was needed; it is
/// open as before then. `finished`: the newest frame the GPU has run.
fn let_go(p: &'static Pool, part: usize, finished: &dyn Fn() -> u64, long: Duration) -> bool {
    let (PoolMemory::Parts(parts), Some(m)) = (&p.memory, super::super::metal()) else { return false };
    let step = parts.step;
    let started = Instant::now();
    if !p.state.lock().unwrap_or_else(|e| e.into_inner()).close(part, step) {
        return false;
    }
    let (mut copies, mut bytes) = (0u64, 0u64);
    let mut stuck = false;
    loop {
        {
            let mut opening = parts.opening.lock().unwrap_or_else(|e| e.into_inner());
            let mut s = p.state.lock().unwrap_or_else(|e| e.into_inner());
            match s.closing.as_ref() {
                Some(c) if c.part == part => {
                    if c.held.0.get(&(part as u64 * step)) == Some(&parts.len(part)) {
                        s.closing = None;
                        s.opened &= !(1 << part);
                        opening[part] = crate::frame::current().max(1);
                        break;
                    }
                    if stuck || started.elapsed() > long {
                        s.keep();
                        return false;
                    }
                }
                // The room was needed ([`alloc_copy_range`]).
                _ => return false,
            }
        }
        match move_copies(p, part, step, finished()) {
            Some((n, b)) => {
                copies += n;
                bytes += b;
            }
            None => stuck = true,
        }
        std::thread::sleep(ROUND);
    }
    // Nothing names it now. Its buffer goes when the GPU has run as many frames more as any released object waits,
    // unless a copy opened the part again meanwhile.
    loop {
        {
            let finished = finished();
            let mut opening = parts.opening.lock().unwrap_or_else(|e| e.into_inner());
            if opening[part] == 0 {
                break;
            }
            if opening[part] + RESTING_FRAMES <= finished {
                opening[part] = GONE;
                m.release(parts.each[part].handle());
                parts.each[part].set(0, 0, 0);
                break;
            }
        }
        std::thread::sleep(ROUND);
    }
    let s = p.state.lock().unwrap_or_else(|e| e.into_inner());
    tracing::info!(
        "metal rt: positions' pool: part {} of {} let go after {:.2} s ({copies} copies moved, {:.1} MiB); {} open, {:.1} MiB in use",
        part + 1, parts.each.len(), started.elapsed().as_secs_f64(), bytes as f64 / f64::from(1u32 << 20), s.open(), s.used as f64 / f64::from(1u32 << 20)
    );
    true
}

/// Writes copies that lie in `part` into the other parts and names them there: those of bottom levels whose build the GPU
/// has run, at most [`ROUND_BYTES`]. A refitted one's places in `part` leave its ring; its next refit takes another.
/// How many and their bytes; nothing where no other part has the room in one piece.
fn move_copies(p: &Pool, part: usize, step: u64, finished: u64) -> Option<(u64, u64)> {
    let inside = |r: &Range| (r.at / step) as usize == part;
    let mut here: BTreeMap<u64, Vec<(u64, Arc<Built>)>> = BTreeMap::new();
    let mut out: Vec<Arc<Range>> = Vec::new();
    {
        let g = map_read();
        for (&dest, b) in &g.ordered {
            if let Some(ring) = &b.refit_pool {
                let mut ring = ring.lock().unwrap_or_else(|e| e.into_inner());
                let mut i = 0;
                while i < ring.slots.len() {
                    if inside(&ring.slots[i].0) { out.push(ring.slots.swap_remove(i).0) } else { i += 1 }
                }
            }
            if let Some(r) = b.positions.as_ref().filter(|r| inside(r)) {
                here.entry(r.at).or_default().push((dest, b.clone()));
            }
        }
    }
    drop(out);
    let (mut n, mut bytes) = (0, 0);
    for named in here.into_values() {
        if bytes >= ROUND_BYTES {
            break;
        }
        // One that is refitted now and then moves by its next refit; none before all its names' builds have run.
        if !named.iter().all(|(_, b)| b.rests(if b.refit_pool.is_some() { IDLE } else { PUBLISH }, finished)) {
            continue;
        }
        let Some(old) = named[0].1.positions.clone() else { continue };
        let at = {
            let mut s = p.state.lock().unwrap_or_else(|e| e.into_inner());
            let at = s.free.take(old.len)?;
            s.used += old.len;
            s.copies += 1;
            s.triangles += old.triangles;
            s.most = s.most.max(s.used);
            at
        };
        let new = Arc::new(Range { at, named: p.named(at), len: old.len, triangles: old.triangles, stale: AtomicBool::new(false) });
        // SAFETY: both runs are inside the pool, each in one part and taken by its `Range`; the GPU has written the old one (its
        // build has run) and only reads it, and nothing names the new one yet.
        unsafe { std::ptr::copy_nonoverlapping(p.cpu(old.at), p.cpu(at), old.len as usize) };
        for (dest, from) in named {
            let to = Arc::new(from.moved(from.object.clone(), Some(new.clone()), None, from.built_in()));
            // (another one stands there by now: `to` goes, and with the last of them the new run)
            drop(replace(dest, &from, to));
        }
        n += 1;
        bytes += old.len;
    }
    Some((n, bytes))
}

/// For a test: the heap `heap` (0: none) is the one being emptied, whatever lies in the others; of the bottom levels in it
/// those named `dests` are to be copied.
#[cfg(test)]
pub(crate) fn empty_for_test(m: &Metal, heap: u64, dests: &[u64]) {
    m.structure_heaps(heap).expect("a bridge that says what lies in its heaps");
    TARGET.store(heap, Ordering::Relaxed);
    let mut s = HEAPS.lock().unwrap();
    s.full = false;
    s.queue = dests.iter().filter_map(|&d| structure(d).filter(|b| heap != 0 && b.object.heap == heap).map(|b| (d, Arc::downgrade(&b)))).collect();
}

/// For a test: what [`look`] does with the copies when the GPU has run every frame up to `finished`. How many wait still.
#[cfg(test)]
pub(crate) fn publish_for_test(finished: u64) -> usize {
    let mut s = HEAPS.lock().unwrap();
    publish(&mut s, finished);
    s.staged.len()
}

/// For a test: lets the part go in which the copy of the bottom level `dest` lies, on this thread; `frame` stands for the frames
/// that run meanwhile.
#[cfg(test)]
pub(crate) fn let_go_for_test(dest: u64, frame: &dyn Fn()) -> bool {
    let p = pool().expect("the pool");
    let PoolMemory::Parts(parts) = &p.memory else { panic!("no parts") };
    let at = structure(dest).expect("a bottom level").positions.as_ref().expect("its copy").at;
    let finished = || {
        frame();
        u64::MAX / 2
    };
    let_go(p, (at / parts.step) as usize, &finished, Duration::from_secs(5))
}

/// For a test: the bytes there are of the pool's part that holds its byte `at` (`mincore`), nothing when it has no buffer, and
/// how large a part is.
#[cfg(test)]
pub(crate) fn part_for_test(m: &Metal, at: u64) -> (Option<u64>, u64) {
    let p = pool().expect("the pool");
    let PoolMemory::Parts(parts) = &p.memory else { panic!("no parts") };
    let part = &parts.each[(at / parts.step) as usize];
    ((part.handle() != 0).then(|| m.probe_mincore(part.cpu() as *const u8, parts.step as usize).expect("mincore").0), parts.step)
}

/// For a test: opens parts until `n` are open. False: the pool has none.
#[cfg(test)]
pub(crate) fn open_for_test(n: u64) -> bool {
    let p = pool().expect("the pool");
    let PoolMemory::Parts(parts) = &p.memory else { return false };
    while p.state.lock().unwrap().open() < n {
        // A part opens only when no whole one is free: those are taken meanwhile.
        let mut whole = Vec::new();
        loop {
            let taken = p.state.lock().unwrap().free.take(parts.step);
            let Some(at) = taken else { break };
            whole.push(at);
        }
        assert!(p.open(parts.step, "test"));
        let mut s = p.state.lock().unwrap();
        for at in whole {
            s.free.give_within(at, parts.step, parts.step);
        }
    }
    true
}

/// For a test: what the shaders name the pool's byte `at` by, and what the first instance of the top level `top` names, in its
/// record's buffer and as it holds the copy.
#[cfg(test)]
pub(crate) fn dword_for_test(at: u64) -> u32 {
    pool().expect("the pool").named(at)
}

#[cfg(test)]
pub(crate) fn named_for_test(top: u64, at: u64) -> [u32; 2] {
    let top = structure(top).expect("a top level");
    let data = top.data.as_ref().expect("its buffer");
    // SAFETY: the instance array lies inside the buffer ([`array_at`]); the CPU wrote it.
    let written = unsafe { (data.cpu as *const u8).add(array_at(top.members as usize)).cast::<u32>().read() };
    [written, top.ranges.iter().find(|r| r.at == at).map_or(NONE, |r| r.named)]
}

#[cfg(test)]
#[path = "rt_tidy_tests.rs"]
mod tests;
