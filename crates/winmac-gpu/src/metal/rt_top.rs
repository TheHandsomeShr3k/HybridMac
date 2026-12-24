//! mac: a top level's instances gone through with each bottom level looked up once (`WINMAC_RT_TOP_ONCE=1`, off unless
//! set).
//!
//! The title's scene names some 8,000 instances a frame of some 2,000 bottom levels. For each instance the structure was
//! looked up in the map of all of them, its object and its copy's range were read for the same few words, a set was asked
//! whether the object is held already, a count all threads share went up, and the transform was classified for a
//! diagnostic that is off. Here a thread keeps what an address gave for the rest of the call, and counts are added once
//! a call. The buffer's bytes, what is held and in which order, and every count are the same.
//!
//! The structures' addresses are multiples of 256, and so were their hashes (`FxAddrHasher`), whose low bits a map
//! chooses its place by: 2,400 of them began at 16 places. With the switch a hash's upper half is folded in.

use super::*;
use std::cell::RefCell;

/// Whether the top levels are filled in here.
pub(super) fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = FORCED.get() {
        return on;
    }
    folded()
}

/// Whether the maps' hashes are folded: as the environment says, for good.
#[inline]
pub(super) fn folded() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_RT_TOP_ONCE");
        if on {
            tracing::info!("WINMAC_RT_TOP_ONCE=1: a top level's bottom levels are looked up once a build, their addresses' hashes folded");
        }
        on
    })
}

#[cfg(test)]
thread_local! {
    static FORCED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Whether every float of a 3x4 transform is finite and at most [`MAX_RT_TRANSFORM_ABS`] either way: as whole numbers,
/// the bits of a float without its sign grow with it, and those of no number come last.
#[inline]
pub(super) fn in_range(t: &[u32; 12]) -> bool {
    const MOST: u32 = MAX_RT_TRANSFORM_ABS.to_bits();
    t.iter().fold(0u32, |over, &bits| over | u32::from(bits & 0x7fff_ffff > MOST)) == 0
}

/// What the instances that name an address are given.
#[derive(Clone, Copy, PartialEq)]
enum What {
    /// The stand-in: a bottom level with no triangle.
    Empty,
    /// The stand-in: no bottom level is there.
    Unbuilt,
    /// Its bottom level, with the copy of its positions.
    Built,
    /// Without one: its structure is named at two addresses, or not.
    Shared,
    Bare,
}

#[derive(Clone, Copy)]
struct Row {
    at: u64,
    id: u64,
    /// The call it was met in.
    call: u32,
    copy: u32,
    what: What,
}

/// Rows of a thread's table; a call fills at most [`FILLED`] of them, and looks the addresses past those up each time.
const ROWS: usize = 4096;
const FILLED: usize = ROWS / 8 * 5;

struct Met {
    rows: Vec<Row>,
    call: u32,
}

thread_local! {
    static MET: RefCell<Met> = const { RefCell::new(Met { rows: Vec::new(), call: 0 }) };
}

/// What [`super::instances`] returns, from the structures as they stand now.
#[allow(clippy::type_complexity)]
pub(super) fn fill(
    job: &Job,
    top: &Object,
    stand: &StandIn,
    data: Arc<Buffer>,
) -> (Arc<Buffer>, Vec<Arc<Object>>, Option<[f32; 6]>, Vec<Arc<Range>>, Option<([u8; 32], u64, u64)>) {
    let n = job.instances.len();
    let (records, array) = (records_at(n), array_at(n));
    assert!(array + 4 * n.max(1) <= data.len, "a write past a layer buffer's end");
    data.write(0, &[top.id, data.gpu + CONTRIBUTIONS_AT as u64]);
    data.write(COUNT_AT, &[n as u32]);
    // SAFETY: the three arrays lie apart and aligned inside the buffer (asserted above; `records_at`, `array_at`), which
    // is this thread's alone until a command that reads it is submitted.
    let (contributions, records, array) = unsafe {
        let base = data.cpu as *mut u8;
        (
            std::slice::from_raw_parts_mut(base.add(CONTRIBUTIONS_AT).cast::<u32>(), n),
            std::slice::from_raw_parts_mut(base.add(records).cast::<Record>(), n),
            std::slice::from_raw_parts_mut(base.add(array).cast::<u32>(), n),
        )
    };
    let sound = sound::on();
    let check = sound || sanitize_transform_on();
    let mut broken = 0u64;
    let mut holds: Vec<Arc<Object>> = Vec::with_capacity(n.min(ROWS) + 1);
    holds.push(stand.object.clone());
    let mut ranges: Vec<Arc<Range>> = Vec::with_capacity(n.min(ROWS));
    let mut held: HashSet<Handle, BuildFxAddrHasher> = HashSet::with_capacity_and_hasher(n.min(ROWS), BuildFxAddrHasher::default());
    let (mut low, mut high) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    let (mut named, mut unbuilt, mut null, mut without) = (0u64, 0u64, 0u64, [0u64; 2]);
    MET.with(|met| {
        let met = &mut *met.borrow_mut();
        if met.rows.is_empty() || met.call == u32::MAX {
            met.rows.clear();
            met.rows.resize(ROWS, Row { at: 0, id: 0, call: 0, copy: 0, what: What::Unbuilt });
            met.call = 0;
        }
        met.call += 1;
        let (call, mut filled) = (met.call, 0);
        let map = map_read();
        for (((d, record), contribution), copy) in job.instances.iter().zip(records).zip(contributions).zip(array) {
            let transform: &[u32; 12] = d.first_chunk().expect("sixteen words");
            let at = u64::from(d[14]) | u64::from(d[15]) << 32;
            let mut found = (stand.object.id, NONE, false);
            if check && !in_range(transform) {
                // The stand-in, and not counted.
                broken += 1;
            } else if at == 0 {
                null += 1;
            } else {
                // The address's row, or the first free one after its hash's.
                let mut k = (at.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 52) as usize;
                while met.rows[k].call == call && met.rows[k].at != at {
                    k = (k + 1) % ROWS;
                }
                let row = if met.rows[k].call == call {
                    met.rows[k]
                } else {
                    let row = look(&map, at, call, &mut held, &mut holds, &mut ranges);
                    if filled < FILLED {
                        filled += 1;
                        met.rows[k] = row;
                    }
                    row
                };
                match row.what {
                    What::Empty => {}
                    What::Unbuilt => unbuilt += 1,
                    what => {
                        named += 1;
                        without[0] += u64::from(what == What::Shared);
                        without[1] += u64::from(what == What::Bare);
                        found = (row.id, row.copy, true);
                        let p = [f32::from_bits(d[3]), f32::from_bits(d[7]), f32::from_bits(d[11])];
                        if p[0].is_finite() && p[1].is_finite() && p[2].is_finite() {
                            for k in 0..3 {
                                low[k] = low[k].min(p[k]);
                                high[k] = high[k].max(p[k]);
                            }
                        }
                    }
                }
            }
            let (bottom, of, traced) = found;
            *record = Record {
                transform: if traced || !check {
                    *transform
                } else if sound {
                    sound::still(transform)
                } else {
                    [0; 12]
                },
                options: (d[13] >> 24) & 0xF,
                mask: if traced { d[12] >> 24 } else { 0 },
                table: 0,
                user: d[12] & 0x00FF_FFFF,
                bottom,
            };
            *contribution = d[13] & 0x00FF_FFFF;
            *copy = of;
        }
    });
    for (shared, n) in WITHOUT.iter().zip([named, without[0], without[1]]) {
        if n > 0 {
            shared.fetch_add(n, Ordering::Relaxed);
        }
    }
    sound::broken(job.dest, n, broken);
    seen_top_bounds(job.dest, n as u64, named, low, high);
    count(C_INSTANCES, n as u64);
    count(C_UNBUILT, unbuilt);
    count(C_NULL, null);
    (data, holds, None, ranges, None)
}

/// What address `at` gives its instances; the first time its object is met, the object and its copy are held.
fn look(
    map: &RtMap<Arc<Built>>,
    at: u64,
    call: u32,
    held: &mut HashSet<Handle, BuildFxAddrHasher>,
    holds: &mut Vec<Arc<Object>>,
    ranges: &mut Vec<Arc<Range>>,
) -> Row {
    let row = |what, id, copy| Row { at, id, call, copy, what };
    match map.get(&at) {
        Some(b) if !b.top && !b.empty => {
            let first = held.insert(b.object.handle);
            if first {
                holds.push(b.object.clone());
            }
            match &b.positions {
                Some(r) => {
                    if first {
                        ranges.push(r.clone());
                    }
                    row(What::Built, b.object.id, r.named)
                }
                None => row(if b.shared { What::Shared } else { What::Bare }, b.object.id, NONE),
            }
        }
        Some(b) if !b.top => row(What::Empty, 0, NONE),
        _ => row(What::Unbuilt, 0, NONE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fast generator of numbers for the tests.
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

    /// The whole-number check of a transform says what its classification says.
    #[test]
    fn a_transform_is_in_range_where_its_classification_says_so() {
        let mut rng = Rng(3);
        let edges = [
            0u32, 0x8000_0000, 1, 0x8000_0001, 0x47C3_5000, 0xC7C3_5000, 0x47C3_5001, 0xC7C3_5001, 0x47C3_4FFF, 0x7F80_0000, 0xFF80_0000,
            0x7FC0_0000, 0xFFFF_FFFF, 0x7F7F_FFFF, 0x3F80_0000,
        ];
        let mut kinds = [0; 2];
        for round in 0..20_000 {
            let odd = rng.below(4);
            let t: [u32; 12] = std::array::from_fn(|_| match rng.below(16) {
                0 if odd > 0 => edges[rng.below(edges.len() as u64) as usize],
                1 if odd > 1 => rng.next() as u32,
                _ => ((rng.below(200_000) as f32 - 100_000.0) * 0.999).to_bits(),
            });
            let valid = is_valid_rt_transform_3x4(&t);
            assert_eq!(in_range(&t), valid, "round {round}: {t:x?}");
            kinds[usize::from(valid)] += 1;
        }
        assert!(kinds[0] > 2000 && kinds[1] > 2000, "{kinds:?}");
        for bits in edges {
            for k in 0..12 {
                let mut t = [0u32; 12];
                t[k] = bits;
                assert_eq!(in_range(&t), is_valid_rt_transform_3x4(&t), "{bits:#x} at {k}");
            }
        }
    }

    /// A structure's object that no Metal object stands behind; never dropped.
    fn object(n: u64) -> Arc<Object> {
        let object = Arc::new(Object {
            handle: (0x6000_0000_0000 + n * 0x60) as Handle,
            id: 0xb000_0000 + n * 64,
            size: 0,
            submitted: std::sync::atomic::AtomicBool::new(true),
            submitted_frame: AtomicU64::new(0),
            content_epoch: AtomicU64::new(0),
            heap: 0,
        });
        std::mem::forget(object.clone());
        object
    }

    fn bottom(object: Arc<Object>, positions: Option<Arc<Range>>, top: bool, empty: bool, shared: bool) -> Arc<Built> {
        let built = Arc::new(Built {
            object,
            top,
            empty,
            shared,
            usage: 0,
            data: None,
            holds: Vec::new(),
            members: 1,
            positions,
            ranges: Vec::new(),
            side: None,
            shape: Vec::new(),
            sizes: [0; 3],
            updates: 0,
            compacted: None,
            cached_ib: None,
            refit_pool: None,
            auto_compacted: false,
            stale_memo: AtomicU64::new(0),
            handed: AtomicU64::new(0),
            small_tlas_fp: None,
            diag_key: (0, 0),
            tlas_gen: 0,
            table: None,
        });
        std::mem::forget(built.clone());
        built
    }

    /// Both ways of filling a top level in give the same bytes, hold the same in the same order, and count the same.
    #[test]
    fn a_top_level_filled_in_once_is_the_one_filled_in_by_instance() {
        let Some(m) = crate::metal::metal() else { return };
        let mut rng = Rng(11);
        // Addresses no other test uses.
        const BASE: u64 = 0x3a_0000_0000;
        let mut addresses = Vec::new();
        for k in 0..3000u64 {
            let at = BASE + k * 0x700;
            addresses.push(at);
            if k % 17 == 0 {
                // Nothing is built there.
                continue;
            }
            let copy = |n: u64| {
                let range = Arc::new(Range { at: n * 48, named: (n * 48) as u32 ^ 0x4000_0000, len: 48, triangles: 1, stale: std::sync::atomic::AtomicBool::new(false) });
                std::mem::forget(range.clone());
                range
            };
            let built = match k % 13 {
                // The same object as an address before, with another copy: named at two addresses.
                1 if k > 40 => bottom(object(k - 13), Some(copy(k)), false, false, true),
                2 => bottom(object(k), None, false, false, true),
                3 => bottom(object(k), None, false, false, false),
                4 => bottom(object(k), None, false, true, false),
                5 => bottom(object(k), None, true, false, false),
                _ => bottom(object(k), Some(copy(k)), false, false, false),
            };
            map_insert(at, built);
        }
        let stand = StandIn { object: object(1 << 20), vertices: Buffer::new(m, 48).unwrap() };
        let top = object((1 << 20) + 1);
        let mut named = 0;
        for (round, &(n, of)) in [(0usize, 1u64), (1, 1), (15, 4), (16, 4), (500, 60), (3000, 700), (7000, 2400), (9000, 3000), (12_000, 3000)].iter().enumerate() {
            let list: Vec<[u32; 16]> = (0..n)
                .map(|_| {
                    let mut d: [u32; 16] = std::array::from_fn(|_| (rng.below(20_000) as f32 - 10_000.0).to_bits());
                    if rng.below(50) == 0 {
                        d[rng.below(12) as usize] = [0x7FC0_0000u32, 0x7F80_0000, 0x6000_0000][rng.below(3) as usize];
                    }
                    (d[12], d[13]) = (rng.next() as u32, rng.next() as u32);
                    let at = if rng.below(40) == 0 { 0 } else { addresses[rng.below(of) as usize] };
                    (d[14], d[15]) = (at as u32, (at >> 32) as u32);
                    d
                })
                .collect();
            let job = Job { dest: BASE - 0x1000 - round as u64 * 256, top: true, flags: 0, geometries: Vec::new(), instances: list, count: n as u32 };
            let counts = || {
                let all: Vec<u64> = WITHOUT[..3].iter().map(|c| c.load(Ordering::Relaxed)).collect();
                (all, TOPS.lock().unwrap().get(&job.dest).copied().map(|t| (t.1, t.2, t.3.map(f32::to_bits), t.4.map(f32::to_bits))))
            };
            let run = |once: bool| {
                FORCED.set(Some(once));
                let before = counts();
                let (data, holds, view, ranges, _) = instances(m, &job, &top, &stand).unwrap();
                let after = counts();
                FORCED.set(None);
                // SAFETY: the buffer's shared bytes.
                let bytes = unsafe { std::slice::from_raw_parts(data.cpu as *const u8, array_at(n) + 4 * n) }.to_vec();
                // The header names the buffer's own address.
                let own = u64::from_le_bytes(bytes[8..16].try_into().unwrap()) - data.gpu;
                assert!(view.is_none());
                let steps: Vec<u64> = after.0.iter().zip(&before.0).map(|(a, b)| a - b).collect();
                let hold: Vec<usize> = holds.iter().map(|o| Arc::as_ptr(o) as usize).collect();
                let range: Vec<usize> = ranges.iter().map(|r| Arc::as_ptr(r) as usize).collect();
                (bytes[..8].to_vec(), own, bytes[16..].to_vec(), hold, range, steps, after.1)
            };
            let (old, new, again) = (run(false), run(true), run(true));
            // Between the arrays the buffer keeps what it had: only what is written is compared.
            let written = |bytes: &[u8]| {
                let part = |from: usize, len: usize| bytes[from - 16..from - 16 + len].to_vec();
                (part(COUNT_AT, 4), part(CONTRIBUTIONS_AT, 4 * n), part(records_at(n), 72 * n), part(array_at(n), 4 * n))
            };
            for new in [&new, &again] {
                assert_eq!(old.0, new.0);
                assert_eq!(old.1, new.1);
                assert!(written(&old.2) == written(&new.2), "round {round}: other bytes");
                assert_eq!(old.3, new.3, "round {round}: other objects held");
                assert_eq!(old.4, new.4, "round {round}: other copies held");
                assert_eq!(old.6, new.6, "round {round}: other bounds");
            }
            // (Other tests count there too: at least as many.)
            assert!(new.5.iter().zip(&old.5).all(|(a, b)| a >= b || a + 1000 > *b), "{:?} {:?}", old.5, new.5);
            named += old.5[0];
        }
        assert!(named > 10_000);
        for at in addresses {
            std::mem::forget(map().remove(&at));
        }
    }

    /// How long the two top levels of a frame take both ways (`--ignored --nocapture`): 6,312 and 1,716 instances of
    /// 2,440 structures, as a standing scene had them. The maps' hashes are folded, or not, for all of it: as
    /// `WINMAC_RT_TOP_ONCE` says in the environment.
    #[test]
    #[ignore = "a measurement"]
    fn how_long_a_top_level_takes() {
        let Some(m) = crate::metal::metal() else { return };
        let mut rng = Rng(23);
        const BASE: u64 = 0x3b_0000_0000;
        let mut addresses = Vec::new();
        let mut at = BASE;
        for k in 0..2440u64 {
            let range = Arc::new(Range { at: k * 48, named: (k * 48) as u32 ^ 0x4000_0000, len: 48, triangles: 1, stale: std::sync::atomic::AtomicBool::new(false) });
            std::mem::forget(range.clone());
            map_insert(at, bottom(object(0x10_0000 + k), Some(range), false, false, false));
            addresses.push(at);
            at += 256 * (1 + rng.below(400));
        }
        let stand = StandIn { object: object(1 << 21), vertices: Buffer::new(m, 48).unwrap() };
        let top = object((1 << 21) + 1);
        let jobs: Vec<Job> = [6312u64, 1716]
            .iter()
            .map(|&n| {
                let list = (0..n)
                    .map(|_| {
                        let mut d: [u32; 16] = std::array::from_fn(|_| (rng.below(20_000) as f32 - 10_000.0).to_bits());
                        (d[12], d[13]) = (rng.next() as u32, rng.next() as u32);
                        let at = addresses[rng.below(2440) as usize];
                        (d[14], d[15]) = (at as u32, (at >> 32) as u32);
                        d
                    })
                    .collect();
                Job { dest: BASE - 0x1000 - n * 256, top: true, flags: 0, geometries: Vec::new(), instances: list, count: n as u32 }
            })
            .collect();
        let each: usize = jobs.iter().map(|j| j.instances.len()).sum();
        let mut took = [Vec::new(), Vec::new()];
        for round in 0..210 {
            for once in [false, true] {
                FORCED.set(Some(once));
                let begin = std::time::Instant::now();
                let made: Vec<_> = jobs.iter().map(|job| instances(m, job, &top, &stand).unwrap()).collect();
                let ns = begin.elapsed().as_nanos() as f64 / each as f64;
                FORCED.set(None);
                drop(made);
                if round >= 10 {
                    took[usize::from(once)].push(ns);
                }
            }
        }
        println!("ns je Instanz ({each} Instanzen, 2440 Strukturen, Adresshash {}), Median (beste) von 200 Runden", if folded() { "gefaltet" } else { "wie bisher" });
        for (name, mut t) in ["alter Weg", "neuer Weg"].iter().zip(took) {
            t.sort_by(f64::total_cmp);
            println!("{name:<12} {:7.1} ({:7.1})", t[t.len() / 2], t[0]);
        }
        for at in addresses {
            std::mem::forget(map().remove(&at));
        }
    }
}
