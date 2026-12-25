//! macOS port: when the one pad of `WINMAC_ONE_PAD` is there, and what of a host slot counts for it. A child of
//! `gameinput`; `gameinput_mac.rs` puts the pad together.
//!
//! The title only ever meets this pad, so a controller that went is no stranger when it comes back, whatever slot it
//! takes. With `1` the pad never goes. With `leaves` it goes `AWAY_AFTER` after the controller that is played with, as
//! on the console, and the title can pause. It goes at rest, whatever else is held down. It is back with the first of
//! - a controller that comes, in any slot;
//! - a key, a click or a button of another controller: somebody plays on without that one.
//!
//! Played with is the device (a slot, or keyboard and mouse together) that last changed to something pressed. What
//! hangs does not change, so it does not count, nor does the mouse's movement: a nudge of the table ends no pause. A
//! controller that falls asleep beside somebody who types takes nothing away.
//!
//! Back again, the pad is at rest until the title has looked at it once. The press that brought it back comes after
//! that, as a new one, however short it was (`Latch`).
//!
//! A slot can hang off its rest: its controller went and the host never said so. On the one pad that would stay
//! pressed for good. When such a slot has said the same for `HANGS` and another device is used or comes, it is at rest
//! until it says something else. The title looks at that rest first too: the other device may press what hung.

use super::mac::LATCH_HOLD;
use super::{PADS, PadState};

/// The pad is at rest this long (µs) after its controller went, and gone after `AWAY_AFTER`: a title that keeps the last
/// thing it saw has seen nothing pressed. The host asks an empty slot again after a second (`EMPTY_SLOT_RECHECK`), so a
/// controller that was off for a moment only is back before either.
const REST_AFTER: u64 = 1_100_000;
const AWAY_AFTER: u64 = 1_300_000;
/// Back again, the pad waits for the title's look at most this long (µs).
const LOOK_WAIT: u64 = 1_000_000;
/// See the module notes (µs).
const HANGS: u64 = 3_000_000;

/// What the title gets of the pad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Shown {
    AsItIs,
    /// At rest: it is about to go or has just come back.
    Rest,
    Gone,
}

#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    there: bool,
    pad: PadState,
    /// When `pad` last changed (µs).
    changed: u64,
    hangs: bool,
}

#[derive(Debug, Default)]
pub(super) struct OnePad {
    leaves: bool,
    slots: [Slot; PADS],
    /// What keyboard and mouse pressed at the last poll.
    typed: PadState,
    /// The slot that is played with; `None`: keyboard and mouse.
    used: Option<usize>,
    /// Since when (µs) that slot is empty.
    lost: Option<u64>,
    gone: bool,
    /// Since when (µs) the pad is back, or rid of what hung, and at rest, and when the title first looked.
    back: Option<(u64, Option<u64>)>,
}

impl OnePad {
    pub(super) fn new(leaves: bool) -> OnePad {
        OnePad { leaves, ..OnePad::default() }
    }

    /// One poll. `typed`: what is pressed on keyboard and mouse; `there`: the slots with a controller, `pads` those
    /// that have said anything yet. A slot that hangs is at rest in `pads` afterwards.
    pub(super) fn step(&mut self, typed: PadState, there: [bool; PADS], pads: &mut [Option<PadState>; PADS], now: u64) -> Shown {
        // Who was used in this poll, and who came.
        let mut used = (typed != self.typed && typed.pressed()).then_some(None);
        let mut came = None;
        self.typed = typed;
        for (slot, s) in self.slots.iter_mut().enumerate() {
            if there[slot] != s.there {
                tracing::info!(slot, there = there[slot], "one pad: controller");
                s.there = there[slot];
                came = came.or(s.there.then_some(slot));
            }
            let pad = pads[slot].unwrap_or_default();
            if pad != s.pad {
                *s = Slot { pad, changed: now, hangs: false, ..*s };
                if pad.pressed() {
                    used = Some(Some(slot));
                }
            }
        }
        for (slot, s) in self.slots.iter_mut().enumerate() {
            let another = used.is_some_and(|u| u != Some(slot)) || came.is_some_and(|c| c != slot);
            if another && !s.hangs && s.pad != PadState::default() && now.saturating_sub(s.changed) >= HANGS {
                tracing::info!(slot, "one pad: this controller stands still off its rest while another device is used; at rest until it moves");
                s.hangs = true;
                self.back = Some((now, None));
            }
            if s.hangs {
                pads[slot] = Some(PadState::default());
            }
        }

        self.used = used.unwrap_or(self.used);
        if self.used.is_some_and(|slot| !there[slot]) {
            self.used = came.or(self.used);
        }
        self.lost = self.used.filter(|&slot| !there[slot]).map(|_| self.lost.unwrap_or(now));
        let away = self.lost.filter(|_| self.leaves).map_or(0, |at| now.saturating_sub(at));
        let gone = away >= AWAY_AFTER;
        if gone != self.gone {
            tracing::info!(slot = self.used, "one pad: {}", if gone { "gone with its controller" } else { "back" });
            self.gone = gone;
            self.back = (!gone).then_some((now, None));
        }
        if gone {
            return Shown::Gone;
        }
        // Reads within `LATCH_HOLD` of each other belong to one look.
        self.back = self.back.filter(|&(at, look)| now.saturating_sub(at) < LOOK_WAIT && look.is_none_or(|at| now.saturating_sub(at) < LATCH_HOLD));
        if self.back.is_some() || away >= REST_AFTER { Shown::Rest } else { Shown::AsItIs }
    }

    /// Whether nothing the title saw before this poll at `now` counts any more.
    pub(super) fn anew(&self, now: u64) -> bool {
        self.back == Some((now, None))
    }

    /// The title reads the pad at `now`; whether it gets it at rest because it has just come back.
    pub(super) fn looked(&mut self, now: u64) -> bool {
        self.back.as_mut().map(|(_, look)| look.get_or_insert(now)).is_some()
    }
}
