//! macOS port: `WINMAC_PAD_SCRIPT`, artificial controllers, so that a test run shows what the title does when one
//! goes and comes back, with nobody there to switch it off. A child of `gameinput`.
//!
//! A list like `WINMAC_KEYS`, in seconds after input came up:
//! - `<seconds>:on[:<slot>]`: from then on a controller is there, at rest, in host slot 0 or the one named.
//! - `<seconds>:off[:<slot>]`: it is gone; without a slot every one is.
//! - `<seconds>:<key>[:<seconds held>]`: pressed on the controller that came last and is still there, by the names and
//!   the table of `WINMAC_KEYS` (`Enter` is A), for 0.2 s unless the entry says how long.
//!
//! `20:on,60:Enter,70:off,85:on:1,90:Enter`: gone at 70 s, back in another slot at 85 s. Without the `off` the first
//! slot stays as it was: so it looks when the host never says that a controller went.
//!
//! The script takes the place of all the host's pads, also with `WINMAC_HOST_PADS=0`, right where a slot's state comes
//! in (`Host::pad`); from there on it goes the way of a real one. No real controller is read meanwhile.
#![cfg_attr(not(windows), allow(dead_code))]

use std::time::{Duration, Instant};

use super::{KeyState, PADS, PadState, fallback, merge_pad, virtual_key};

/// A timed entry: when, which key (virtual key), and held for how long.
pub(super) type Timed = (Duration, u8, Duration);

fn seconds(text: &str) -> Option<Duration> {
    Duration::try_from_secs_f64(text.trim().parse().ok()?).ok()
}

/// `<seconds>:<key>[:<seconds held>]`, of `WINMAC_KEYS` too. `None` for anything else.
pub(super) fn timed(entry: &str) -> Option<Timed> {
    let (at, key) = entry.split_once(':')?;
    let (key, held) = match key.split_once(':') {
        Some((key, held)) => (key, seconds(held)?),
        None => (key, Duration::from_millis(200)),
    };
    Some((seconds(at)?, virtual_key(key)?, held))
}

/// The keys of `entries` that are down at `at`.
pub(super) fn down(entries: &[Timed], at: Duration) -> impl Iterator<Item = u8> {
    entries.iter().filter(move |&&(from, _, held)| (from..from + held).contains(&at)).map(|&(_, vk, _)| vk)
}

/// What an entry says.
enum Said {
    On(usize),
    Off(Option<usize>),
    Press(Timed),
}

fn said(entry: &str) -> Option<(Duration, Said)> {
    let (at, what) = entry.split_once(':')?;
    let at = seconds(at)?;
    let (word, slot) = match what.split_once(':') {
        Some((word, slot)) => (word.trim(), Some(slot)),
        None => (what.trim(), None),
    };
    if word != "on" && word != "off" {
        return Some((at, Said::Press(timed(entry)?)));
    }
    let slot = match slot {
        Some(slot) => Some(slot.trim().parse().ok().filter(|&slot| slot < PADS)?),
        None => None,
    };
    Some((at, if word == "on" { Said::On(slot.unwrap_or(0)) } else { Said::Off(slot) }))
}

/// One controller: its slot, from when to when it is there, and what is pressed on it.
#[derive(Debug)]
struct Controller {
    slot: usize,
    on: Duration,
    off: Duration,
    pressed: Vec<Timed>,
}

/// The controllers of a script; none without one.
#[derive(Debug)]
pub(super) struct PadScript {
    controllers: Vec<Controller>,
    /// The first question, and what each slot showed at the last one.
    start: Option<Instant>,
    shown: [Option<PadState>; PADS],
}

impl Default for PadScript {
    /// `WINMAC_PAD_SCRIPT`.
    fn default() -> Self {
        let script = PadScript::parse(&std::env::var("WINMAC_PAD_SCRIPT").unwrap_or_default());
        if script.on() {
            tracing::warn!(controllers = script.controllers.len(), "pad script: artificial controllers, no real one is read (WINMAC_PAD_SCRIPT)");
        }
        script
    }
}

impl PadScript {
    pub(super) fn parse(list: &str) -> PadScript {
        let left_out = |entry: &str, why| tracing::warn!(entry, "WINMAC_PAD_SCRIPT: {why}; left out");
        let mut entries = Vec::new();
        for entry in list.split(',').map(str::trim).filter(|e| !e.is_empty()) {
            match said(entry) {
                Some((at, said)) => entries.push((at, said, entry)),
                None => left_out(entry, "neither on, off nor a key"),
            }
        }
        entries.sort_by_key(|&(at, ..)| at);
        let mut controllers: Vec<Controller> = Vec::new();
        for (at, said, entry) in entries {
            let mut there = controllers.iter_mut().filter(|c| c.off > at);
            match said {
                Said::On(slot) => {
                    there.filter(|c| c.slot == slot).for_each(|c| c.off = at);
                    controllers.push(Controller { slot, on: at, off: Duration::MAX, pressed: Vec::new() });
                }
                Said::Off(slot) => there.filter(|c| slot.is_none_or(|slot| c.slot == slot)).for_each(|c| c.off = at),
                Said::Press(timed) => match there.next_back() {
                    Some(c) => c.pressed.push(timed),
                    None => left_out(entry, "no controller is on then"),
                },
            }
        }
        PadScript { controllers, start: None, shown: [None; PADS] }
    }

    /// Whether there is a script.
    pub(super) fn on(&self) -> bool {
        !self.controllers.is_empty()
    }

    /// Slot `slot`'s pad at `at`.
    pub(super) fn at(&self, slot: usize, at: Duration) -> Option<PadState> {
        let c = self.controllers.iter().find(|c| c.slot == slot && (c.on..c.off).contains(&at))?;
        let keys: Vec<KeyState> = down(&c.pressed, at).map(|virtual_key| KeyState { virtual_key, ..Default::default() }).collect();
        // A stick at rest is never quite in the middle.
        Some(merge_pad(PadState { left_x: 0.004, ..Default::default() }, fallback(&keys)))
    }

    /// Slot `slot`'s pad now, with a line in the log when it changes.
    pub(super) fn pad(&mut self, slot: usize) -> Option<PadState> {
        let at = self.start.get_or_insert_with(Instant::now).elapsed();
        let pad = self.at(slot, at);
        if std::mem::replace(&mut self.shown[slot], pad) != pad {
            let shows = pad.map_or("gone".into(), |p| super::mac::describe(&p));
            tracing::info!(slot, "pad script: {:.1} s: {shows}", at.as_secs_f64());
        }
        pad
    }
}

#[cfg(test)]
mod tests {
    use super::super::{A, B};
    use super::*;

    /// Slot `slot`'s buttons at `at` seconds.
    fn buttons(script: &PadScript, slot: usize, at: f64) -> Option<u32> {
        script.at(slot, Duration::from_secs_f64(at)).map(|p| p.buttons)
    }

    #[test]
    fn a_controller_goes_and_comes_back_in_another_slot() {
        // Entries out of order mean what they say.
        let script = PadScript::parse("5:Back, 1:on, 2:Enter:9 ,3:off,4:on:1");
        for (at, first, second) in [(0.5, None, None), (1.5, Some(0), None), (2.5, Some(A), None), (3.5, None, None), (4.5, None, Some(0)), (5.1, None, Some(B)), (5.3, None, Some(0))] {
            assert_eq!((buttons(&script, 0, at), buttons(&script, 1, at)), (first, second), "at {at} s");
        }
        // At rest it still says something, as a real one: it counts as there from its first look on.
        let rest = script.at(0, Duration::from_secs(1)).unwrap();
        assert!(rest != PadState::default() && !rest.pressed());
    }

    #[test]
    fn without_an_off_the_old_slot_stays_as_it_was() {
        let script = PadScript::parse("0:on,1:Enter:600,3:on:1,4:Back");
        assert_eq!((buttons(&script, 0, 4.1), buttons(&script, 1, 4.1)), (Some(A), Some(B)));
        // One slot off, the other stays; and the same slot again is another controller.
        let script = PadScript::parse("0:on,0:on:1,1:off:1,2:Enter:9,3:on");
        assert_eq!((buttons(&script, 0, 2.5), buttons(&script, 1, 2.5)), (Some(A), None));
        assert_eq!(buttons(&script, 0, 3.5), Some(0));
    }

    #[test]
    fn what_a_script_does_not_mean_is_left_out() {
        assert!(!PadScript::parse("").on());
        let script = PadScript::parse("0:Enter,1:on:4,1:onn,x:on,1:off:x,2:Space,3:on,4:Enter:x");
        assert_eq!(script.controllers.len(), 1);
        assert!(script.controllers[0].pressed.is_empty());
    }

    #[test]
    fn keys_are_written_as_in_winmac_keys() {
        assert_eq!(timed("20:Enter"), Some((Duration::from_secs(20), 0x0D, Duration::from_millis(200))));
        assert_eq!(timed(" 60 : l : 3.6 "), Some((Duration::from_secs(60), b'L', Duration::from_millis(3600))));
        for bad in ["20", "x:Enter", "-1:Enter", "20:Space", "20:Enter:", "20:Enter:1:2"] {
            assert_eq!(timed(bad), None, "{bad}");
        }
    }
}
