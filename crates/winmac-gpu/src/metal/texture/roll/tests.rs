// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
//! mac: the passes of `WINMAC_VIEWED_ROLL` over textures with nothing behind them: their trackers are bits of the write
//! watch's own and nothing else, so what a pass finds is compared with what each texture says.

use super::*;
use crate::watch::bits;

fn random(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
    (*seed >> 33) ^ (*seed >> 11 & 0xffff)
}

/// A list of textures; `memory` is a texture's number. What is told is its own: the bits go from test to test meanwhile.
#[derive(Default)]
struct World {
    list: RwLock<Vec<ViewedEntry>>,
    gone: Mutex<Vec<u32>>,
    unshown: Vec<AtomicU64>,
    all: Vec<Arc<MetalTexture>>,
}

fn texture(number: usize) -> Arc<MetalTexture> {
    let mut t = bare();
    t.memory = number;
    Arc::new(t)
}

impl World {
    fn new(n: usize) -> Self {
        let mut w = Self { unshown: UNSHOWN.iter().map(|_| AtomicU64::new(0)).collect(), ..Self::default() };
        for i in 0..n {
            let t = texture(i);
            w.all.push(t.clone());
            w.show(&t);
        }
        w
    }

    /// A slot shows it, as [`add_slot`] has it.
    fn show(&self, t: &Arc<MetalTexture>) {
        t.live_slots.fetch_add(1, Ordering::Relaxed);
        if !t.listed.swap(true, Ordering::Relaxed) {
            self.list.write().unwrap().push(ViewedEntry::new(t.clone()));
        }
    }

    /// The last slot stops showing it, as [`remove_slot`] has it.
    fn hide(&self, t: &MetalTexture) {
        t.live_slots.store(0, Ordering::Relaxed);
        mark_unshown(&self.unshown, t);
    }

    fn pass(&self, roll: &Mutex<Roll>) -> (Vec<Arc<MetalTexture>>, Vec<Arc<MetalTexture>>) {
        self.pass_as(roll, true)
    }

    fn pass_as(&self, roll: &Mutex<Roll>, sweep: bool) -> (Vec<Arc<MetalTexture>>, Vec<Arc<MetalTexture>>) {
        pass_over(&self.list, roll, &self.gone, &self.unshown, ROUND, sweep, Vec::new())
    }

    /// Its tracker goes, as in `take_tracked`; its bit is anybody's.
    fn untrack(&self, t: &MetalTexture) {
        let bit = t.tracked_bit.swap(READ, Ordering::Relaxed);
        t.tracked_state.store(0, Ordering::Release);
        self.gone.lock().unwrap().push(bit);
        bits::free(bit);
    }
}

/// It gets a tracker, whose pages are all changed at first.
fn track(t: &MetalTexture) {
    let bit = bits::new();
    bits::set(bit, true);
    t.tracked_bit.store(bit, Ordering::Relaxed);
    t.tracked_state.store(1, Ordering::Release);
}

/// Taken and uploaded.
fn upload(t: &MetalTexture, trackable: bool) {
    if t.tracked_state.load(Ordering::Relaxed) == 0 {
        if trackable { track(t) } else { t.tracked_state.store(2, Ordering::Relaxed) }
    }
    if t.tracked_state.load(Ordering::Relaxed) == 1 {
        bits::set(t.tracked_bit.load(Ordering::Relaxed), false);
    }
    t.needs_mip_upload.store(false, Ordering::Relaxed);
    t.tried.store(true, Ordering::Relaxed);
}

fn shown(t: &MetalTexture) -> bool {
    t.live_slots.load(Ordering::Relaxed) != 0 && !t.gpu_written.load(Ordering::Relaxed)
}

fn dirty(t: &MetalTexture) -> bool {
    let tried = t.tried.load(Ordering::Relaxed);
    match t.tracked_state.load(Ordering::Relaxed) {
        0 => true,
        1 => !tried || !crate::watch::clean_bit(Some(t.tracked_bit.load(Ordering::Relaxed))),
        _ => !tried,
    }
}

#[test]
fn the_switch_reads_its_values() {
    let on = |round, check| Mode::On { round, check };
    assert_eq!([None, Some(""), Some("0"), Some(" 0 ")].map(asked), [Mode::Off; 4]);
    assert_eq!(asked(Some("count")), Mode::Count);
    assert_eq!([Some("1"), Some("check"), Some("4"), Some("64")].map(asked), [on(ROUND, false), on(ROUND, true), on(4, false), on(64, false)]);
    assert_eq!([Some("65"), Some("on"), Some("-3")].map(asked), [on(ROUND, false); 3], "any other value is on, as with the other switches");
    assert_eq!([Some("swap"), Some("swap-on")].map(asked), [false, true].map(|first| Mode::Swap { first }));
}

/// Off, on, on, off, ten seconds each: whatever drifts with time costs both the same.
#[test]
fn the_ways_take_turns() {
    let s = 1_000_000_000;
    let turns = |first| (0..8u64).map(|k| u8::from(turn((k * 10 + 9) * s, first))).collect::<Vec<_>>();
    assert_eq!(turns(false), [0, 1, 1, 0, 0, 1, 1, 0]);
    assert_eq!(turns(true), [1, 0, 0, 1, 1, 0, 0, 1]);
    assert_eq!([0, 10 * s - 1, 10 * s, 30 * s - 1, 30 * s].map(|ns| turn(ns, false)), [false, false, true, true, false]);
}

/// `swap` through the list the game's passes go through: each way finds in its first pass what was written and what lost
/// its tracker in the other's turn, bits that went on to others and textures that cannot be tracked among them. Alone in
/// its process: `--ignored --exact`.
#[test]
#[ignore = "goes through the list all tests share; run alone"]
fn each_way_finds_what_the_other_left() {
    const N: usize = 600;
    let all: Vec<Arc<MetalTexture>> = (0..N).map(texture).collect();
    let s = 1_000_000_000u64;
    TEST_CITY_UPLOAD_OPT.store(2, Ordering::Relaxed);
    TEST_NOW.store(s, Ordering::Relaxed);
    TEST_MODE.store(3, Ordering::Relaxed);
    let mut seed = 5;
    for t in &all {
        add_slot(t);
        upload(t, t.memory % 4 != 1);
    }
    let mut ways = Vec::new();
    for second in 0..80u64 {
        TEST_NOW.store((second + 1) * s, Ordering::Relaxed);
        for frame in second * 30 + 1..=second * 30 + 30 {
            // (By the pass itself as well as between two: `gone` is told as `take_tracked` tells it.)
            // (None around a change of the ways, so that nothing but the change itself makes the next pass read all.)
            let mut lost = Vec::new();
            for _ in 0..if matches!(frame % 30, 4..28) { random(&mut seed) % 4 } else { 0 } {
                let t = &all[random(&mut seed) as usize % N];
                if t.tracked_state.load(Ordering::Relaxed) == 1 {
                    let bit = t.tracked_bit.swap(READ, Ordering::Relaxed);
                    t.tracked_state.store(0, Ordering::Relaxed);
                    GONE.lock().unwrap().push(bit);
                    TRACKERS_TAKEN.fetch_add(1, Ordering::Release);
                    bits::free(bit);
                    lost.push(t.clone());
                }
            }
            // All but one get a tracker again at once, with bits that were others' just now; the last is to be found.
            let owed = lost.pop();
            lost.iter().for_each(|t| upload(t, true));
            let before: Vec<usize> = would_take(&VIEWED);
            assert_eq!(before, owed.iter().map(|t| Arc::as_ptr(t) as usize).collect::<Vec<_>>());
            refresh_viewed(frame, &mut Stream::default());
            if frame % 30 == 1 {
                ways.push(u8::from(on()));
            }
            // Its entry names no bit any more: neither way passes over it now.
            if let Some(t) = &owed {
                let list = VIEWED.read().unwrap();
                let e = list.iter().find(|e| Arc::ptr_eq(&e.tex, t)).unwrap();
                assert_eq!(e.bit.load(Ordering::Relaxed), READ, "frame {frame}, rounds {}: the entry of a texture that lost its tracker keeps a bit", on());
                drop(list);
                upload(t, true);
            }
        }
    }
    assert_eq!(ways, (0..80).map(|k| [0u8, 1, 1, 0][k / 10 % 4]).collect::<Vec<_>>());
    let counts = [0, 1].map(|way| COUNTS[way][0].load(Ordering::Relaxed));
    assert_eq!(counts, [40 * 30; 2], "each way has its passes counted");
    // Either way the tracker of a texture no slot shows goes with the next sweep.
    for (second, rounds) in [(85u64, false), (95, true)] {
        TEST_NOW.store((second + 1) * s, Ordering::Relaxed);
        refresh_viewed(8 * 1_000 * second + 1, &mut Stream::default());
        assert_eq!(on(), rounds);
        let hidden: Vec<_> = all.iter().filter(|t| t.tracked_state.load(Ordering::Relaxed) == 1).skip(rounds as usize * 20).take(20).collect();
        assert_eq!(hidden.len(), 20);
        hidden.iter().for_each(|t| remove_slot(t));
        refresh_viewed(8 * 1_000 * second + 8, &mut Stream::default());
        assert!(hidden.iter().all(|t| !t.listed.load(Ordering::Relaxed)), "rounds {rounds}: a texture no slot shows is listed after a sweep");
        assert_eq!(VIEWED.read().unwrap().len(), N - 20 * (1 + rounds as usize));
    }
    println!("{}", {
        line(std::time::Instant::now());
        line(std::time::Instant::now() + std::time::Duration::from_secs(41)).unwrap()
    });
    TEST_MODE.store(0, Ordering::Relaxed);
    TEST_CITY_UPLOAD_OPT.store(0, Ordering::Relaxed);
}

/// Every pass takes each shown texture that was written, lost its tracker or was never uploaded, no other but those whose
/// turn it is, and in time finds what only a whole look finds. Bits go from one texture to the next all the while.
#[test]
fn a_pass_takes_what_a_whole_look_takes() {
    let sizes = [(1usize, 200usize), (7, 400), (8, 400), (9, 400), (60, 1_000), (333, 1_500), (1_500, 400)];
    for (n, passes, mut seed) in sizes.iter().flat_map(|&(n, passes)| (1..=8u64).map(move |s| (n, passes, s * 1_000 + n as u64))) {
        let w = World::new(n);
        let roll = Mutex::new(Roll::new());
        // Since which pass a texture is not shown, or owes levels.
        let (mut hidden, mut owes) = (vec![None; n], vec![None; n]);
        let trackable = |i: usize| i % 5 != 3;
        for now in 0..passes {
            for _ in 0..random(&mut seed) as usize % (n / 8 + 3) {
                let i = random(&mut seed) as usize % n;
                let t = &w.all[i];
                let tracked = t.tracked_state.load(Ordering::Relaxed) == 1;
                match random(&mut seed) % 8 {
                    0 | 1 if tracked => bits::set(t.tracked_bit.load(Ordering::Relaxed), true),
                    // Its bit goes to one that has none, which is uploaded at once: the bit is clean, and another's.
                    2 | 3 if tracked => {
                        w.untrack(t);
                        if let Some(next) = w.all.iter().find(|o| o.tracked_state.load(Ordering::Relaxed) == 0 && o.memory != i && trackable(o.memory)) {
                            upload(next, true);
                        }
                    }
                    4 => {
                        w.hide(t);
                        hidden[i].get_or_insert(now);
                    }
                    5 if !t.gpu_written.load(Ordering::Relaxed) => {
                        w.show(t);
                        hidden[i] = None;
                    }
                    6 if random(&mut seed).is_multiple_of(16) => {
                        t.gpu_written.store(true, Ordering::Relaxed);
                        hidden[i].get_or_insert(now);
                    }
                    7 if t.tried.load(Ordering::Relaxed) && shown(t) => {
                        t.needs_mip_upload.store(true, Ordering::Relaxed);
                        owes[i].get_or_insert(now);
                    }
                    _ => {}
                }
            }
            // (Without the switch a sweep takes the tracker of every texture no slot shows, and only a sweep.)
            let sweep = !random(&mut seed).is_multiple_of(3);
            let go: Vec<usize> = w.all.iter().filter(|t| sweep && t.listed.load(Ordering::Relaxed) && goes(t)).map(|t| t.memory).collect();
            let (out, detach) = w.pass_as(&roll, sweep);
            for i in go {
                assert!(detach.iter().any(|t| t.memory == i), "texture {i} of {n} not shown since {:?} keeps its tracker in the sweep of pass {now}", hidden[i]);
            }
            let mut taken = vec![false; n];
            for t in &out {
                assert!(!taken[t.memory], "texture {} twice in pass {now} of {n}", t.memory);
                taken[t.memory] = true;
                let turn = t.tracked_state.load(Ordering::Relaxed) == 2;
                assert!(shown(t) && (dirty(t) || turn || t.needs_mip_upload.load(Ordering::Relaxed)), "texture {} is clean, pass {now} of {n}", t.memory);
            }
            assert!(out.iter().filter(|t| t.tracked_state.load(Ordering::Relaxed) == 2 && !dirty(t) && !t.needs_mip_upload.load(Ordering::Relaxed)).count() <= CHECKS_PER_FRAME);
            for t in &w.all {
                assert!(taken[t.memory] || !shown(t) || !dirty(t), "texture {} missed in pass {now} of {n}", t.memory);
                assert_eq!(t.listed.load(Ordering::Relaxed), w.list.read().unwrap().iter().any(|e| Arc::ptr_eq(&e.tex, t)));
            }
            for t in &detach {
                assert!(!shown(t) && t.tracked_state.load(Ordering::Relaxed) == 1 && !t.listed.load(Ordering::Relaxed));
                w.untrack(t);
            }
            for t in &out {
                upload(t, trackable(t.memory));
                owes[t.memory] = None;
            }
            for t in &w.all {
                let i = t.memory;
                // (It was uploaded by the exchange of bits above, not by a pass.)
                if !t.needs_mip_upload.load(Ordering::Relaxed) {
                    owes[i] = None;
                }
                let waits = |since: Option<usize>| since.is_some_and(|s| now - s >= 2 * ROUND);
                assert!(!(t.listed.load(Ordering::Relaxed) && waits(hidden[i])), "texture {i} of {n} not shown since {:?}, listed in pass {now}", hidden[i]);
                assert!(!(shown(t) && waits(owes[i])), "texture {i} of {n} owes levels since {:?}, pass {now}", owes[i]);
                if !shown(t) {
                    owes[i] = None;
                }
            }
        }
        assert!(roll.lock().unwrap().marks.iter().all(|&m| m == 0), "no bit is marked between passes");
        for t in w.all.iter().filter(|t| t.tracked_state.load(Ordering::Relaxed) == 1) {
            bits::free(t.tracked_bit.load(Ordering::Relaxed));
        }
    }
}

/// The one case the bits alone get wrong: a texture's bit is clean, but another's by now.
#[test]
fn a_bit_handed_on_is_not_trusted() {
    let w = World::new(64);
    let roll = Mutex::new(Roll::new());
    w.pass(&roll).0.iter().for_each(|t| upload(t, true));
    (0..=ROUND).for_each(|_| assert!(w.pass(&roll).0.is_empty(), "all are clean"));
    let (a, b) = (&w.all[5], &w.all[40]);
    // (Not by the free bits, which other tests take from meanwhile.)
    let lose = |t: &MetalTexture| {
        let bit = t.tracked_bit.swap(READ, Ordering::Relaxed);
        t.tracked_state.store(0, Ordering::Relaxed);
        w.gone.lock().unwrap().push(bit);
        bit
    };
    bits::free(lose(b));
    w.pass(&roll);
    let bit = lose(a);
    b.tracked_bit.store(bit, Ordering::Relaxed);
    b.tracked_state.store(1, Ordering::Relaxed);
    assert!(crate::watch::clean_bit(Some(bit)));
    let out = w.pass(&roll).0;
    assert_eq!(out.iter().map(|t| t.memory).collect::<Vec<_>>(), [5], "read again, though its old bit is clean");
    for t in w.all.iter().filter(|t| t.tracked_state.load(Ordering::Relaxed) == 1) {
        bits::free(t.tracked_bit.load(Ordering::Relaxed));
    }
}

/// The tracker of a texture no slot shows goes with the next sweep, wherever in the list the texture is; not between two
/// sweeps (but in its stretch), and not if a slot shows it again by then.
/// A real tracker taken off a texture is told: every other bit is trusted.
#[test]
#[ignore = "the way is one for all tests; run alone"]
fn a_tracker_taken_off_is_told() {
    let memory = crate::watch::tests::pool(1);
    for way in [2, 3, 1] {
        TEST_MODE.store(way, Ordering::Relaxed);
        let mut t = bare();
        t.memory = memory;
        let tracker = crate::watch::track(memory, 1 << 13, true).expect("a tracker");
        let bit = tracker.bit().expect("a tracker's bit");
        *t.tracked.lock().unwrap() = Some(tracker);
        t.tracked_bit.store(bit, Ordering::Relaxed);
        t.tracked_state.store(1, Ordering::Release);
        GONE.lock().unwrap().clear();
        drop(t.take_tracked());
        assert_eq!(*GONE.lock().unwrap(), if way == 1 { vec![] } else { vec![bit] }, "way {way}");
    }
    TEST_MODE.store(0, Ordering::Relaxed);
}

#[test]
fn a_texture_no_slot_shows_goes_with_the_next_sweep() {
    let w = World::new(80);
    let roll = Mutex::new(Roll::new());
    w.pass(&roll).0.iter().for_each(|t| upload(t, true));
    (0..=ROUND).for_each(|_| assert!(w.pass(&roll).0.is_empty(), "all are clean"));
    let mut early = 0;
    for i in 0..80 {
        let t = &w.all[i];
        w.hide(t);
        w.show(t);
        let (out, detach) = w.pass(&roll);
        assert!(out.is_empty() && detach.is_empty() && t.listed.load(Ordering::Relaxed), "it is shown again, and clean");
        w.hide(t);
        let mut detach = w.pass_as(&roll, false).1;
        early += detach.len();
        if detach.is_empty() {
            assert!(t.listed.load(Ordering::Relaxed));
            detach = w.pass(&roll).1;
        }
        assert_eq!(detach.iter().map(|t| t.memory).collect::<Vec<_>>(), [i]);
        assert!(!t.listed.load(Ordering::Relaxed));
        w.untrack(t);
        w.show(t);
        w.pass(&roll).0.iter().for_each(|t| upload(t, true));
    }
    assert!(early < 40, "{early} of 80 went before the sweep");
    for t in &w.all {
        bits::free(t.tracked_bit.load(Ordering::Relaxed));
    }
}

/// A texture no slot shows loses its tracker, and is shown again while its entry is still listed: it is not passed over
/// for the bit it had.
#[test]
fn a_texture_shown_again_is_read_again() {
    let w = World::new(80);
    let roll = Mutex::new(Roll::new());
    w.pass(&roll).0.iter().for_each(|t| upload(t, true));
    (0..=ROUND).for_each(|_| assert!(w.pass(&roll).0.is_empty(), "all are clean"));
    for i in 0..80 {
        let t = &w.all[i];
        t.live_slots.store(0, Ordering::Relaxed);
        let bit = t.tracked_bit.swap(READ, Ordering::Relaxed);
        t.tracked_state.store(0, Ordering::Relaxed);
        w.gone.lock().unwrap().push(bit);
        assert!(w.pass_as(&roll, i % 2 == 1).0.is_empty(), "no slot shows it");
        w.show(t);
        assert!(crate::watch::clean_bit(Some(bit)), "its old bit is clean, and nobody's");
        assert_eq!(w.pass(&roll).0.iter().map(|t| t.memory).collect::<Vec<_>>(), [i]);
        upload(t, true);
        bits::free(bit);
    }
    for t in &w.all {
        bits::free(t.tracked_bit.load(Ordering::Relaxed));
    }
}

/// A round looks at every entry, however many leave and come meanwhile.
#[test]
fn a_round_leaves_no_entry_out() {
    let mut seed = 77;
    for n in [1usize, 2, 7, 8, 9, 63, 64, 65, 500] {
        let mut roll = Roll::new();
        // What is in the list, and the entries that were there when the round began and had no turn yet.
        let mut list: Vec<u32> = (0..n as u32).collect();
        let mut next = n as u32;
        for _ in 0..50 {
            let mut due: std::collections::BTreeSet<u32> = list.iter().copied().collect();
            let mut passes = 0;
            loop {
                let (first, end) = roll.stretch(list.len(), ROUND);
                passes += 1;
                let mut leave = Vec::new();
                // In the stretch every one is looked at; others are too now and then, and any of them may leave.
                for i in 0..list.len() {
                    let turn = (first..end).contains(&i);
                    if turn {
                        due.remove(&list[i]);
                    }
                    if random(&mut seed).is_multiple_of(if turn { 4 } else { 9 }) && list.len() > leave.len() + 1 {
                        due.remove(&list[i]);
                        leave.push(i);
                    }
                }
                for &i in leave.iter().rev() {
                    list.swap_remove(i);
                }
                for _ in 0..random(&mut seed) % 5 {
                    list.push(next);
                    next += 1;
                }
                if roll.left == 0 {
                    break;
                }
            }
            assert!(due.is_empty(), "{n}: {due:?} had no turn");
            assert!(passes <= ROUND, "{n}: a round of {passes} passes");
        }
    }
}

/// Memory that cannot be tracked is looked at in turns, without the texture being read before.
#[test]
fn untracked_textures_take_turns() {
    let w = World::new(200);
    let roll = Mutex::new(Roll::new());
    w.pass(&roll).0.iter().for_each(|t| upload(t, false));
    w.pass(&roll);
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..4 * ROUND {
        let out = w.pass(&roll).0;
        assert!(out.len() <= CHECKS_PER_FRAME);
        seen.extend(out.iter().map(|t| t.memory));
    }
    // (The turn is one count for all lists, and other tests move it on.)
    assert!(seen.len() > 150, "{} of 200", seen.len());
}

/// The turns are in the list's order in every pass, wherever the stretch is: they go on by a fixed count.
#[test]
fn the_turns_are_in_the_lists_order() {
    let w = World::new(700);
    let roll = Mutex::new(Roll::new());
    w.pass(&roll).0.iter().for_each(|t| upload(t, t.memory % 3 != 0));
    for pass in 0..3 * ROUND {
        w.pass(&roll);
        let turns = roll.lock().unwrap().turns.clone();
        assert_eq!(turns.len(), 700usize.div_ceil(3), "pass {pass}: each of them, once");
        assert!(turns.windows(2).all(|p| p[0] < p[1]), "pass {pass}: not in the list's order");
    }
    for t in w.all.iter().filter(|t| t.tracked_state.load(Ordering::Relaxed) == 1) {
        bits::free(t.tracked_bit.load(Ordering::Relaxed));
    }
}

/// Each texture of memory that cannot be tracked has its turn as often as without the switch, however many there are.
/// Alone in its process (the turns are one count for all lists): `--ignored --exact`.
#[test]
#[ignore = "the turns are one count for all lists; run alone"]
fn each_untracked_texture_has_its_turn_in_time() {
    let mut late = Vec::new();
    for untracked in [40usize, 64, 65, 100, 200, 300, 448, 512, 520, 640, 1_024, 1_500] {
        let n = untracked + 1_300;
        let w = World::new(n);
        let roll = Mutex::new(Roll::new());
        // Spread over the list.
        let is = |i: usize| i * untracked / n != (i + 1) * untracked / n;
        assert_eq!((0..n).filter(|&i| is(i)).count(), untracked);
        w.pass(&roll).0.iter().for_each(|t| upload(t, !is(t.memory)));
        w.pass(&roll);
        let mut last = vec![0usize; n];
        let mut gap = 0;
        for pass in 1..=1_200usize {
            for t in w.pass(&roll).0 {
                assert!(is(t.memory), "a tracked one is clean");
                gap = gap.max(pass - last[t.memory]);
                last[t.memory] = pass;
            }
        }
        gap = (0..n).filter(|&i| is(i)).map(|i| 1_200 - last[i]).max().unwrap().max(gap);
        let due = untracked.div_ceil(CHECKS_PER_FRAME);
        println!("{untracked:5} untracked: each after at most {gap} passes, without the switch {due}");
        if gap > due {
            late.push((untracked, gap, due));
        }
        for t in w.all.iter().filter(|t| t.tracked_state.load(Ordering::Relaxed) == 1) {
            bits::free(t.tracked_bit.load(Ordering::Relaxed));
        }
    }
    assert!(late.is_empty(), "(untracked, passes, without the switch): {late:?}");
}

/// Other threads write, take trackers off and show and hide textures while passes run. When they stop, one pass finds
/// all that is not uploaded yet.
#[test]
fn nothing_written_is_lost_while_threads_go_on() {
    use std::sync::atomic::AtomicBool;
    const N: usize = 400;
    let w = World::new(N);
    let roll = Mutex::new(Roll::new());
    let written: Vec<AtomicU64> = (0..N).map(|_| AtomicU64::new(1)).collect();
    let uploaded: Vec<AtomicU64> = (0..N).map(|_| AtomicU64::new(0)).collect();
    let stop = AtomicBool::new(false);
    // Each under the texture's own lock, as the real ones.
    let take = |t: &MetalTexture| {
        let _g = t.tracked.lock().unwrap();
        if t.tracked_state.load(Ordering::Relaxed) == 0 {
            track(t);
        }
        bits::set(t.tracked_bit.load(Ordering::Relaxed), false);
        uploaded[t.memory].store(written[t.memory].load(Ordering::SeqCst), Ordering::SeqCst);
        t.tried.store(true, Ordering::Release);
    };
    let round = || {
        let (out, detach) = w.pass(&roll);
        for t in &detach {
            let _g = t.tracked.lock().unwrap();
            if t.tracked_state.load(Ordering::Relaxed) == 1 {
                w.untrack(t);
            }
        }
        out.iter().for_each(|t| take(t));
        out.len()
    };
    std::thread::scope(|s| {
        for k in 0..3u64 {
            let (w, stop, written) = (&w, &stop, &written);
            s.spawn(move || {
                let mut seed = 100 + k;
                while !stop.load(Ordering::Relaxed) {
                    let t = &w.all[random(&mut seed) as usize % N];
                    match random(&mut seed) % 6 {
                        0..=2 => {
                            let _g = t.tracked.lock().unwrap();
                            written[t.memory].fetch_add(1, Ordering::SeqCst);
                            if t.tracked_state.load(Ordering::Relaxed) == 1 {
                                bits::set(t.tracked_bit.load(Ordering::Relaxed), true);
                            }
                        }
                        3 => {
                            let _g = t.tracked.lock().unwrap();
                            if t.tracked_state.load(Ordering::Relaxed) == 1 {
                                w.untrack(t);
                            }
                        }
                        // One thread alone hides and shows, so that the count is right.
                        4 if k == 0 => w.hide(t),
                        5 if k == 0 => w.show(t),
                        _ => std::thread::yield_now(),
                    }
                }
            });
        }
        let begun = std::time::Instant::now();
        let (mut passes, mut taken) = (0, 0);
        while passes < 3_000 && begun.elapsed().as_secs() < 8 {
            taken += round();
            passes += 1;
        }
        stop.store(true, Ordering::Relaxed);
        println!("{passes} passes took {taken} textures while three threads went on");
    });
    round();
    let lost: Vec<usize> = (0..N)
        .filter(|&i| shown(&w.all[i]) && uploaded[i].load(Ordering::SeqCst) != written[i].load(Ordering::SeqCst))
        .collect();
    assert!(lost.is_empty(), "never uploaded: {lost:?}");
    for t in w.all.iter().filter(|t| t.tracked_state.load(Ordering::Relaxed) == 1) {
        bits::free(t.tracked_bit.load(Ordering::Relaxed));
    }
}

/// What a pass costs as it is and in rounds, with trackers going in every pass, over the list the game's passes go
/// through. Alone in its process: `--ignored --exact`.
#[test]
#[ignore = "times; run alone"]
fn what_a_pass_costs() {
    TEST_CITY_UPLOAD_OPT.store(2, Ordering::Relaxed);
    let mut other = vec![1u8; 48 << 20];
    for n in [1_000usize, 3_000, 6_000, 12_000] {
        // Apart from each other in memory, as in a process that ran for a while.
        let mut between: Vec<Vec<u8>> = Vec::new();
        let mut seed = n as u64;
        let mut all: Vec<Arc<MetalTexture>> = (0..n)
            .map(|i| {
                between.push(vec![0; 200 + random(&mut seed) as usize % 3_000]);
                texture(i)
            })
            .collect();
        for i in (1..n).rev() {
            all.swap(i, random(&mut seed) as usize % (i + 1));
        }
        for t in &all {
            add_slot(t);
            upload(t, true);
        }
        for cold in [false, true] {
            let mut ns = [0u64; 2];
            let mut frame = 1_000_000;
            // As it is, in rounds, in rounds, as it is.
            for mode in [1u8, 2, 2, 1].repeat(4) {
                TEST_MODE.store(mode, Ordering::Relaxed);
                for k in 0..24 {
                    frame += 1;
                    // Two trackers go and come in every frame.
                    for _ in 0..2 {
                        let t = &all[random(&mut seed) as usize % n];
                        let bit = t.tracked_bit.swap(READ, Ordering::Relaxed);
                        t.tracked_state.store(0, Ordering::Relaxed);
                        TRACKERS_TAKEN.fetch_add(1, Ordering::Release);
                        if mode == 2 {
                            GONE.lock().unwrap().push(bit);
                        }
                        bits::free(bit);
                        upload(t, true);
                    }
                    if cold {
                        // What the title does between two passes takes the caches.
                        other.iter_mut().step_by(64).for_each(|b| *b = b.wrapping_add(1));
                    }
                    let begun = std::time::Instant::now();
                    let staging = refresh_viewed(frame, &mut Stream::default());
                    let took = begun.elapsed().as_nanos() as u64;
                    assert!(staging.is_empty());
                    if k >= 8 {
                        ns[usize::from(mode == 2)] += took;
                    }
                }
            }
            let us = ns.map(|t| t as f64 / 1e3 / (8.0 * 16.0));
            println!("{n:6} textures, caches {}: a pass {:8.2} us as it is, {:8.2} us in rounds", if cold { "taken" } else { "kept " }, us[0], us[1]);
        }
        for t in &all {
            remove_slot(t);
            t.live_slots.store(0, Ordering::Relaxed);
            bits::free(t.tracked_bit.swap(READ, Ordering::Relaxed));
            t.tracked_state.store(2, Ordering::Relaxed);
        }
        TEST_MODE.store(1, Ordering::Relaxed);
        for k in 0..2 {
            refresh_viewed(8 * (200_000 + n as u64 + k), &mut Stream::default());
        }
        assert!(VIEWED.read().unwrap().is_empty());
    }
    TEST_MODE.store(0, Ordering::Relaxed);
    TEST_CITY_UPLOAD_OPT.store(0, Ordering::Relaxed);
}
