//! mac: tests of [`super`] that need no GPU; those with one are in `metal/tests.rs`
//! (`a_bottom_level_at_rest_moves_to_another_heap_and_traces_the_same`, `a_part_of_the_pool_is_let_go_and_its_copies_stay_readable`).

use super::*;
use crate::metal::bridge::StructureHeap;

const M: u64 = 1 << 20;

fn heaps(used: &[u64]) -> Vec<StructureHeap> {
    used.iter().enumerate().map(|(i, &u)| StructureHeap { heap: 100 + i as u64, size: 64 * M, used: u * M }).collect()
}

#[test]
fn the_heap_with_the_least_in_it_is_emptied_while_the_others_have_the_room() {
    // The mission at 21:46: 14 heaps, 347 MiB in them.
    let after_the_peak = heaps(&[60, 58, 50, 41, 30, 25, 20, 18, 15, 12, 9, 5, 3, 1]);
    assert_eq!(pick(&after_the_peak, 0, &[]), 113, "the one with the least in it");
    assert_eq!(pick(&after_the_peak, 0, &[113, 112]), 111, "none that a top level lies in, none given up");
    assert_eq!(pick(&after_the_peak, 105, &[]), 105, "goes on with the one begun");
    assert_eq!(pick(&after_the_peak, 105, &[105]), 0, "a top level lies in it by now");
    assert_eq!(pick(&after_the_peak, 999, &[]), 113, "the one begun is gone: the next");
    // Full heaps are left as they are: emptying one would only make the next.
    assert_eq!(pick(&heaps(&[60, 60, 60, 60]), 0, &[]), 0);
    // The others would have the room for it, but no reserve.
    assert_eq!(pick(&heaps(&[40, 40, 30, 30]), 0, &[]), 0);
    assert_eq!(pick(&heaps(&[10, 10, 10]), 0, &[]), 100);
    assert_eq!(pick(&heaps(&[0, 60, 60]), 0, &[]), 0, "an empty one is given back without us");
    assert_eq!(pick(&[], 0, &[]), 0);
    // Emptied one after another it ends with what is in them, one heap's room and what does not divide.
    let mut now = after_the_peak;
    let all: u64 = now.iter().map(|h| h.used).sum();
    for _ in 0..100 {
        let target = pick(&now, 0, &[]);
        if target == 0 {
            break;
        }
        let i = now.iter().position(|h| h.heap == target).unwrap();
        let mut left = now.remove(i).used;
        for h in &mut now {
            let n = left.min(h.size - h.used);
            h.used += n;
            left -= n;
        }
        assert_eq!(left, 0, "the others had the room");
    }
    assert_eq!(now.iter().map(|h| h.used).sum::<u64>(), all);
    assert_eq!(now.len(), 7, "of 14; {} MiB in them", all / M);
}

fn state(parts: u64, open: u128, step: u64) -> PoolState {
    let mut free = Runs(BTreeMap::new());
    for i in (0..parts).filter(|&i| open & 1 << i != 0) {
        free.give_within(i * step, step, step);
    }
    PoolState { free, opened: open, ahead: false, closing: None, used: 0, most: 0, peak_end: 0, copies: 0, triangles: 0, refused: 0 }
}

#[test]
fn the_part_with_the_least_in_it_is_let_go_while_the_others_have_the_room() {
    const S: u64 = 64 * M;
    let mut s = state(16, 0b1111, S);
    // 40, 50, 10 and 30 MiB in the four open parts: 126 MiB free, more than a part and the reserve.
    for (part, mib) in [(0u64, 40u64), (1, 50), (2, 10), (3, 30)] {
        let l = s.free.0.remove(&(part * S)).unwrap();
        s.free.0.insert(part * S + mib * M, l - mib * M);
    }
    assert_eq!(least(&s.free, s.opened, S), Some(2));
    // 33 MiB more in the last one: 93 free, which does not leave the reserve.
    s.free.0.insert(3 * S + 63 * M, M);
    s.free.0.remove(&(3 * S + 30 * M));
    assert_eq!(least(&s.free, s.opened, S), None);
    // One part alone is never let go, nor one that is not open.
    assert_eq!(least(&state(16, 1, S).free, 1, S), None);
    assert_eq!(least(&state(16, 0b1010, S).free, 0b1010, S).map(|p| p == 1 || p == 3), Some(true));
}

#[test]
fn a_part_being_let_go_takes_nothing_new_and_stays_whole_when_it_is_needed_after_all() {
    const S: u64 = 1 << 20;
    let mut s = state(4, 0b0111, S);
    // Copies in two of the three parts; what is taken is first fit.
    let held: Vec<(u64, u64)> = (0..90).map(|i| 16 * (100 + i % 7 * 300)).map(|len| (s.free.take(len).unwrap(), len)).collect();
    let before: u64 = s.free.0.values().sum();
    assert!(!s.close(3, S), "a part that is not open");
    assert!(s.close(0, S));
    assert!(!s.close(1, S), "one at a time");
    let kept_apart = s.closing.as_ref().unwrap().bytes;
    assert_eq!(s.free.0.values().sum::<u64>() + kept_apart, before);
    // Nothing new goes into it, whatever comes free there.
    let (inside, outside): (Vec<_>, Vec<_>) = held.into_iter().partition(|&(at, _)| at < S);
    assert!(!inside.is_empty() && !outside.is_empty());
    let mut more = Vec::new();
    for (n, &(at, len)) in inside.iter().enumerate() {
        s.give(at, len, S);
        if let Some(at) = s.free.take(64) {
            assert!(at >= S, "{at:#x} in the part being let go");
            more.push(at);
        }
        let c = s.closing.as_ref().unwrap();
        assert_eq!(c.held.0.get(&0) == Some(&S), n + 1 == inside.len(), "empty with its last copy, not before");
        assert_eq!(c.bytes, c.held.0.values().sum::<u64>());
    }
    // Needed after all: its room is there again, and no run lies across two parts.
    s.keep();
    assert!(s.closing.is_none());
    assert_eq!(s.free.take(S), Some(0), "the whole part");
    s.give(0, S, S);
    for (at, len) in outside.into_iter().chain(more.into_iter().map(|at| (at, 64))) {
        s.give(at, len, S);
    }
    assert_eq!(s.free.0.iter().map(|(&a, &l)| (a, l)).collect::<Vec<_>>(), (0..3).map(|i| (i * S, S)).collect::<Vec<_>>());
}
