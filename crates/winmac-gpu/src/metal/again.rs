//! mac (`WINMAC_SLOT_LATE`): when the addresses a recorded list names are looked up again as it is submitted.
//!
//! A recorded segment holds where each title address its commands name was as they were recorded. The thread that submits
//! it looks all of them up again if memory moved since ([`super::memory::move_epoch`]), and if one was not found then: it
//! may be there now ([`super::memory::Pins::had_miss`]). The lookups that make heap slots at a draw count with those: a
//! null constant buffer view in a table, of which the title makes some 1,500 a frame, has every address of its segment
//! looked up again.
//!
//! With `WINMAC_SLOT_LATE=1` and `close` draws make no slots of buffer views and find none null, and these segments would
//! be left as they were recorded. Looking them up again also found what had been added beside their memory. So that this
//! stays as it was, a segment is looked up again there if anything was added since it was begun
//! ([`super::memory::added_epoch`]). If nothing was, and nothing moved, every address is where it was.
//!
//! `check` counts whether that is so: of a segment looked up again only since a heap slot showed nothing, each address must
//! still be where it was recorded. (Another buffer may be found for it now: an index buffer over several wraps is recorded in
//! a span over them, and what the draw reads of it may lie in one. Both show the same memory.)

use super::{Stream, memory};
use crate::descriptor::metal::{Late, late_set};
use std::sync::atomic::{AtomicU64, Ordering};

/// Why a segment is looked up again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// It is not: nothing moved, and all was found.
    Stands,
    /// Memory moved since it was begun (or nothing that looks addresses up began it).
    Moved,
    /// An address it names was not found.
    Missed,
    /// Memory was added since it was begun.
    Added,
    /// Only a heap slot showed nothing.
    Slot,
}

/// Whether a segment is looked up again, and why. `begun` and `now`: the move and the added epoch as it was begun and now.
/// Without `WINMAC_SLOT_LATE` as ever: if memory moved, or something was not found.
#[inline]
pub(crate) fn why(begun: (u64, u64), now: (u64, u64), had_miss: bool, own_miss: bool, late: Late) -> Why {
    if begun.0 == 0 || begun.0 != now.0 {
        Why::Moved
    } else if own_miss {
        Why::Missed
    } else if begun.1 != now.1 && (had_miss || late.passes()) {
        Why::Added
    } else if had_miss {
        Why::Slot
    } else {
        Why::Stands
    }
}

/// Segments with commands submitted, by [`Why`]; of those of [`Why::Slot`] (`check`) the ones with an address that is not
/// where it was recorded any more, and the ones with an address found in another buffer over the same memory.
static SEGMENTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
static GONE: AtomicU64 = AtomicU64::new(0);
static ANOTHER: AtomicU64 = AtomicU64::new(0);

/// A segment's `stream` is submitted; `now`: looked up again, an address of it is elsewhere ([`Stream::resolved`]).
#[inline]
pub(crate) fn note(why: Why, stream: &Stream, now: Option<&(Vec<u64>, Vec<u128>)>) {
    let late = late_set();
    if late == Late::Off {
        return;
    }
    SEGMENTS[why as usize].fetch_add(1, Ordering::Relaxed);
    if late == Late::Check
        && why == Why::Slot
        && let Some((words, bytes)) = now
    {
        static TOLD: AtomicU64 = AtomicU64::new(0);
        let Some(first) = stream.first_gone(words, bytes, memory::shown) else {
            ANOTHER.fetch_add(1, Ordering::Relaxed);
            return;
        };
        GONE.fetch_add(1, Ordering::Relaxed);
        if TOLD.fetch_add(1, Ordering::Relaxed) < 16 {
            tracing::warn!("WINMAC_SLOT_LATE=check: a list that =1 would have left as recorded names an address that is not there any more (address, length, was, is): {first:x?}");
        }
    }
}

/// The line with the frame summary.
pub(crate) fn log(frames: f64) {
    let late = late_set();
    if late == Late::Off {
        return;
    }
    let n = SEGMENTS.each_ref().map(|n| n.swap(0, Ordering::Relaxed) as f64 / frames.max(1.0));
    let checked = match late {
        Late::Check => {
            let [gone, another] = [&GONE, &ANOTHER].map(|n| n.swap(0, Ordering::Relaxed));
            format!("; {gone} of these since the last line with an address not where it was recorded any more (must be 0), {another} with one found in another buffer over the same memory")
        }
        _ => String::new(),
    };
    tracing::info!(
        "metal list addresses (WINMAC_SLOT_LATE={}): {:.0} segments of lists a frame, looked up again {:.1} as memory moved, {:.1} as an address was not found, \
         {:.1} as memory was added, {:.1} as only a heap slot showed nothing{checked}",
        late.value(),
        n.iter().sum::<f64>(),
        n[Why::Moved as usize],
        n[Why::Missed as usize],
        n[Why::Added as usize],
        n[Why::Slot as usize],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without `WINMAC_SLOT_LATE` a segment is looked up again exactly where it was before; with it also where memory was
    /// added.
    #[test]
    fn a_segment_is_looked_up_again_where_something_can_be_elsewhere() {
        for begun in [(0, 7), (3, 7)] {
            for now in [(3, 7), (3, 8), (4, 7), (4, 9)] {
                for (had_miss, own_miss) in [(false, false), (true, false), (true, true)] {
                    let before = !(begun.0 != 0 && !had_miss && begun.0 == now.0);
                    let again = |late| why(begun, now, had_miss, own_miss, late) != Why::Stands;
                    assert_eq!([Late::Off, Late::Check].map(again), [before; 2], "{begun:?} {now:?} {had_miss} {own_miss}");
                    assert_eq!([Late::On, Late::Close].map(again), [before || begun != now; 2], "{begun:?} {now:?} {had_miss} {own_miss}");
                }
            }
        }
        // What the check compares: nothing moved, nothing was added, all the segment names was found.
        assert_eq!(why((3, 7), (3, 7), true, false, Late::Check), Why::Slot);
        assert_eq!([(3, 8), (4, 7)].map(|now| why((3, 7), now, true, false, Late::Check)), [Why::Added, Why::Moved]);
        assert_eq!(why((3, 7), (3, 7), true, true, Late::Check), Why::Missed);
    }
}
