//! macOS port: input switches for play at a few frames a second, all off by
//! default. A child of `gameinput`, so that file keeps its shape.
//!
//! `WINMAC_INPUT_LATCH=1`: the title takes a pad's current reading once a
//! frame, 250 to 500 ms apart here, and a press and release between two of
//! them left no reading it saw (sprint is tapped, so is jump). With the latch
//! each button change the title has not seen yet waits for it: a button that
//! was up in the last reading handed out shows down in the next one if it went
//! down at any time since, and one that was down shows up if it was let go at
//! any time since (pressed again as well: down in the reading after). Triggers
//! show their highest value since the last reading; sticks the latest value.
//! Readings handed out within `LATCH_HOLD` of each other agree.
//!
//! `WINMAC_STICK_DEADZONE=<share>` (for example 0.15): host pad sticks within
//! that share of full travel of the centre read as centred, and the rest of
//! the travel is spread over 0 to 1 again (a round dead zone per stick).
//! XInput values are raw: a stick at rest reads up to several per cent off
//! centre, more on a worn pad, and every wobble of it was a new reading. The
//! title has a dead zone of its own; this one comes before it.
//!
//! `WINMAC_INPUT_REFOCUS=1`: Wine's macOS driver
//! posts a key's release only while our app is active (`cocoa_app.m`,
//! `NSEventTypeKeyUp` goes through only for keys it saw go down, and only to
//! our windows), so a key let go in another app, Cmd among them after
//! Cmd-Tab, stays down in `GetAsyncKeyState` until it is pressed again and let
//! go. So the keys down when the focus goes are let go in Wine there and then,
//! and the first press after it counts; and keys still down when the title's
//! window gets the focus back are left out until they are seen up.
//!
//! `WINMAC_INPUT_WATCH=1`: once a second, while a host pad is off rest or a
//! key is down, one log line (`input watch`) with what the host reports: each
//! such pad's sticks, triggers and buttons, how long its value has been
//! exactly the same and how long XInput's packet number has (a pad whose
//! reports stopped keeps both still), and the keys down; also the rumble the
//! title set on each slot (calls since the last line, the last speeds), with a
//! line for rumble calls alone. Changes nothing.
//!
//! `WINMAC_PAD_REARM=1`: a watchdog for a host pad whose reading stopped
//! while off rest (27 November: right trigger at 1.00 and packet 78 for 56 s
//! while the player pressed other things). Wine's XInput (`xinput1_3/main.c`)
//! keeps a pad's last state and its "connected" until its read thread
//! (`wine_xinput_hid_update`) takes the next HID report; if that thread stops
//! issuing reads (a read that ended in an error it does not expect, or was
//! cancelled because the thread that issued it ended) or stops altogether (a
//! failed wait ends it), the state never changes again. Three steps:
//! - A second XInput module (`xinput1_3.dll`, its own handles and read thread
//!   in Wine) reads the same pads all along. Its packet number moving while
//!   ours stays still means our read is behind: the slot shows its reading.
//! - A pad off rest with the same packet number for `REARM_STILL`, or behind
//!   the second module, gets its read re-armed: `XInputEnable(FALSE)` then
//!   `TRUE`, which cancels each pad's read and issues a new one and keeps the
//!   state, so a trigger really held keeps reading held. It runs on a thread
//!   of its own that never ends (Wine cancels a thread's reads when it ends),
//!   and XInput is not asked while it runs (it holds XInput's pad locks).
//! - No new packet `REARM_WAIT` after the re-arm, and the second module finds
//!   no pad in that slot: the slot reads at rest until a reading moves again.
//! - The re-arm has not returned after `REARM_HUNG` (Wine's input stack does
//!   not answer): until it does the second module alone says which pads there
//!   are, and a pad reads at rest until its reading moves there.
//!
//! Reports that stop below XInput (Wine's HID bus, SDL, the pad's radio)
//! reach neither module, look like a pad held still, and are kept. One
//! `pad frozen:` line each time a step fires.
//!
//! `WINMAC_PAD_STALE_REST=<seconds>` (with `WINMAC_PAD_REARM`, at least 5):
//! on the SDL path nothing on our side tells a pad held still from one whose
//! reports stopped, so this is a bound, off unless set: a kept pad still off
//! rest that long after its last packet reads at rest until a reading moves.
//! A trigger really held that long reads released until the pad changes.
//!
//! `WINMAC_PAD_RUMBLE=0`: the title's rumble is not sent to XInput. On the
//! SDL path (read in SDL 2.32.10) a rumble report goes out on SDL's rumble
//! thread holding the pad's device lock (`SDL_hidapi_rumble.c`), and SDL's
//! update skips a pad whose lock is taken (`SDL_hidapijoystick.c:1347`): a
//! write that blocks (`IOHIDDeviceSetReport` has no timeout, `hidapi/mac`)
//! stops the pad's input with no disconnect. Wine turns PS4 rumble over
//! Bluetooth on (`bus_sdl.c`, "CW HACK 19629"). Without our rumble SDL still
//! writes at open and, in its enhanced mode, a keep-alive after 0.5 s without
//! a report; `SDL_JOYSTICK_HIDAPI_PS4_RUMBLE=0` in the environment beats
//! Wine's hint (`SDL_hints.c:58`) and keeps a pad switched on afresh out of
//! that mode (a pad already in it stays there until switched off).
//!
//! `WINMAC_ONE_PAD=1`: the title sees one pad that
//! is always there, the keyboard's stand-in, fed by the keyboard, the scripted
//! keys and every host pad: the buttons of all, and of each stick axis and
//! trigger the one pushed furthest. The host slots stay empty. The title keeps
//! to the pad it started with: when a host pad came on (SDL) the stand-in went
//! and the title showed "CONTROLLER DISCONNECTED" until the pad was off again
//! (queue89, 4:21 into the run). The title's rumble goes to every host pad.
//! `WINMAC_ONE_PAD=leaves`: the same, but the pad goes while the controller that
//! is played with is gone, so that the title can pause (`gameinput_onepad.rs`).

use super::{FALLBACK, PADS, PadState};

/// Devices with a latch: the host pads and the keyboard's stand-in pad.
const LATCHED: usize = FALLBACK + 1;
const _: () = assert!(FALLBACK == PADS);

/// Reads of one device this close together (µs) see the same buttons.
pub(super) const LATCH_HOLD: u64 = 15_000;
/// With no reading handed out for this long (µs) the latch lets go, so that a
/// title that stops asking for a pad never finds a button stuck down.
const LATCH_MAX: u64 = 2_000_000;

#[derive(Clone, Copy, Debug, Default)]
struct Latch {
    /// Buttons the device's readings show.
    shown: u32,
    /// `shown` when the last reading was handed out: what the title saw.
    seen: u32,
    /// Since that hand-out: buttons down in some host sample, up in some,
    /// and down in a sample after one where they were up.
    down: u32,
    up: u32,
    again: u32,
    /// Pressed again after a release the title is about to see: shown down
    /// in the reading after that one.
    queued: u32,
    /// Trigger peaks since that hand-out, and what readings show.
    peak: [f32; 2],
    triggers: [f32; 2],
    /// While readings are held as handed out: since when (µs).
    holding: Option<u64>,
    /// The last hand-out or latch reset (µs).
    handed: u64,
}

impl Latch {
    fn hand_out(&mut self, now: u64) {
        if self.holding.is_some() {
            return;
        }
        self.queued &= !self.shown;
        self.seen = self.shown;
        (self.down, self.up, self.again) = (0, 0, 0);
        self.peak = [0.0; 2];
        self.holding = Some(now);
        self.handed = now;
    }

    fn apply(&mut self, pad: PadState, now: u64, hold: u64) -> PadState {
        if now.saturating_sub(self.handed) >= LATCH_MAX {
            // Expiry discards unread input. Only a real reading starts a hold.
            *self = Self {
                handed: now,
                ..Self::default()
            };
        }
        let host = pad.buttons;
        self.again |= self.up & host;
        self.down |= host;
        self.up |= !host;
        self.peak[0] = self.peak[0].max(pad.left_trigger);
        self.peak[1] = self.peak[1].max(pad.right_trigger);
        if self
            .holding
            .is_some_and(|at| now.saturating_sub(at) >= hold)
        {
            self.holding = None;
        }
        if self.holding.is_none() {
            let seen = self.seen;
            self.queued |= seen & self.up & self.again;
            self.shown = (seen & !self.up) | (!seen & (self.down | self.queued));
            self.triggers = self.peak;
        }
        PadState {
            buttons: self.shown,
            left_trigger: self.triggers[0],
            right_trigger: self.triggers[1],
            ..pad
        }
    }
}

/// Keys held across a focus change; see the module notes.
#[cfg(any(windows, test))]
#[derive(Debug, Default)]
pub(super) struct Refocus {
    /// `None` until the environment was read.
    on: Option<bool>,
    focused: bool,
    /// Down at the last poll, if it had the focus.
    down: Vec<u8>,
    /// Down when the focus came back, and not seen up since.
    ignored: Vec<u8>,
}

#[cfg(any(windows, test))]
impl Refocus {
    /// Takes out of `held` (virtual keys the host reports down while
    /// `focused`, none without it) the keys held across a focus change.
    /// Returns those to let go of in Wine: down when the focus went.
    pub(super) fn filter(&mut self, focused: bool, held: &mut Vec<u8>) -> Vec<u8> {
        let on = *self.on.get_or_insert_with(|| {
            let on = std::env::var("WINMAC_INPUT_REFOCUS")
                .is_ok_and(|v| !matches!(v.trim(), "" | "0" | "off"));
            if on {
                tracing::info!(
                    "input refocus: keys down when the focus comes back wait for their release (WINMAC_INPUT_REFOCUS)"
                );
            }
            on
        });
        if !on {
            return Vec::new();
        }
        let mut left = std::mem::replace(&mut self.down, held.clone());
        if focused {
            left.clear();
        } else if !left.is_empty() {
            tracing::info!(keys = ?left, "input refocus: the focus went, keys let go");
        }
        if focused && !self.focused && !held.is_empty() {
            tracing::info!(keys = ?held, "input refocus: keys left out until released");
            self.ignored = held.clone();
        }
        self.focused = focused;
        self.ignored.retain(|k| held.contains(k));
        held.retain(|k| !self.ignored.contains(k));
        left
    }
}

/// What `WINMAC_INPUT_WATCH` keeps of one host pad.
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug)]
struct Watched {
    pad: PadState,
    packet: u32,
    /// When the value and the packet number last changed (µs).
    changed: u64,
    packet_changed: u64,
}

/// Rumble the title set on one host slot, for `WINMAC_INPUT_WATCH`.
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug)]
struct WatchedRumble {
    low: u16,
    high: u16,
    /// Calls since the last line, and the last one (µs).
    calls: u32,
    last: u64,
}

/// The input watch; see the module notes.
#[cfg(any(windows, test))]
#[derive(Debug, Default)]
pub(super) struct Watch {
    /// `None` until the environment was read.
    on: Option<bool>,
    pads: [Option<Watched>; PADS],
    rumble: [Option<WatchedRumble>; PADS],
    /// The last line (µs).
    logged: u64,
}

#[cfg(any(windows, test))]
impl Watch {
    fn on(&mut self) -> bool {
        *self.on.get_or_insert_with(|| {
            let on = std::env::var("WINMAC_INPUT_WATCH")
                .is_ok_and(|v| !matches!(v.trim(), "" | "0" | "off"));
            if on {
                tracing::info!(
                    "input watch: a line a second while input is off rest (WINMAC_INPUT_WATCH)"
                );
            }
            on
        })
    }

    /// Host slot `slot` reported `state` (with XInput's packet number).
    pub(super) fn pad(&mut self, slot: usize, state: Option<(PadState, u32)>, now: u64) {
        if !self.on() {
            return;
        }
        let Some(watched) = self.pads.get_mut(slot) else {
            return;
        };
        *watched = state.map(|(pad, packet)| match *watched {
            Some(w) => Watched {
                pad,
                packet,
                changed: if w.pad == pad { w.changed } else { now },
                packet_changed: if w.packet == packet {
                    w.packet_changed
                } else {
                    now
                },
            },
            None => Watched {
                pad,
                packet,
                changed: now,
                packet_changed: now,
            },
        });
    }

    /// The title set host slot `slot`'s rumble (whether or not it was sent).
    pub(super) fn rumble(&mut self, slot: usize, low: u16, high: u16, now: u64) {
        if !self.on() {
            return;
        }
        if let Some(r) = self.rumble.get_mut(slot) {
            let calls = r.map_or(0, |r| r.calls) + 1;
            *r = Some(WatchedRumble {
                low,
                high,
                calls,
                last: now,
            });
        }
    }

    /// The keys down (virtual keys) after the pads of one poll; the line
    /// logged, if one is due.
    pub(super) fn keys(&mut self, keys: &[u8], now: u64) -> Option<String> {
        use std::fmt::Write;
        if !self.on() || now.saturating_sub(self.logged) < 1_000_000 {
            return None;
        }
        let off_rest = |p: &PadState| {
            p.buttons != 0
                || [
                    p.left_trigger,
                    p.right_trigger,
                    p.left_x,
                    p.left_y,
                    p.right_x,
                    p.right_y,
                ]
                .iter()
                .any(|v| v.abs() > 0.1)
        };
        let secs = |since: u64| now.saturating_sub(since) as f64 / 1e6;
        let mut line = String::new();
        for slot in 0..PADS {
            let shown = self.pads[slot].filter(|w| off_rest(&w.pad));
            // Rumble: calls since the last line, or set while a pad shows.
            let rumble = self.rumble[slot]
                .filter(|r| r.calls > 0 || (shown.is_some() && (r.low | r.high) != 0));
            let Some(w) = shown else {
                if let Some(r) = rumble {
                    let _ = write!(line, "{}", rumble_part(slot, r, secs(r.last)));
                }
                continue;
            };
            let p = w.pad;
            let _ = write!(
                line,
                "pad {slot}: left {:+.2} {:+.2} right {:+.2} {:+.2} triggers {:.2} {:.2} buttons {:#x}, same for {:.1} s, packet {} same for {:.1} s; ",
                p.left_x,
                p.left_y,
                p.right_x,
                p.right_y,
                p.left_trigger,
                p.right_trigger,
                p.buttons,
                secs(w.changed),
                w.packet,
                secs(w.packet_changed),
            );
            if let Some(r) = rumble {
                let _ = write!(line, "{}", rumble_part(slot, r, secs(r.last)));
            }
        }
        if !keys.is_empty() {
            let _ = write!(line, "keys {keys:02x?}");
        }
        if line.is_empty() {
            return None;
        }
        for r in self.rumble.iter_mut().flatten() {
            r.calls = 0;
        }
        self.logged = now;
        tracing::info!("input watch: {line}");
        Some(line)
    }
}

/// `WINMAC_PAD_REARM`: a pad off rest whose packet number stayed the same
/// this long (µs) gets its read re-armed. XInput's packet number moves with
/// each HID report, and Wine's SDL bus sends one only when a value changes: a
/// thumb on a stick changes it many times a second, but a trigger held down
/// reads 255 and a button 1 in each report, so a pad held still can keep one
/// packet for seconds (4 s with the trigger held, 27 November 16:58:23). The
/// re-arm keeps the reading, so this only sets how soon a still pad is tried.
const REARM_STILL: u64 = 3_000_000;
/// After a re-arm, this long (µs) without a new packet before the second
/// module decides.
const REARM_WAIT: u64 = 2_000_000;
/// The second module's packet first moved this long ago (µs) and ours has not
/// since: our read is behind. Both modules get each report within
/// milliseconds of each other.
const REARM_BEHIND: u64 = 500_000;
/// A re-arm still running after this long (µs) hangs. It cancels and reissues
/// up to four reads, `REARM_PAUSE` apart.
const REARM_HUNG: u64 = 2_000_000;
/// Between off and on in a re-arm. Wine's read thread wakes for a cancelled
/// read and takes its result holding XInput's lock; with the next read issued
/// before that it waits there for the next report, and until that pad moves
/// each question about an empty slot and each rumble waits too. Without a
/// pause that was 69 of 100 re-arms, with 0.2 ms or more none.
const REARM_PAUSE: std::time::Duration = std::time::Duration::from_millis(20);

/// What the second XInput module says about a slot.
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Probe {
    /// No second module (not loaded, or not asked).
    Off,
    /// Its `XInputGetState` failed (1167: no pad in that slot).
    Error(u32),
    /// Its reading and packet number.
    Reading(PadState, u32),
}

#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Stage {
    /// Our reading.
    #[default]
    Watching,
    /// Still while off rest, re-armed: waiting for a new packet.
    Rearmed,
    /// Nothing shows the pad gone: our reading until its packet moves.
    Kept,
    /// The second module's reading: ours is behind.
    Second,
    /// At rest: the pad is gone, or Wine's input stack does not answer.
    Rest,
}

#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, Default)]
struct RearmSlot {
    /// Our module's last reading, and when its packet number moved (µs).
    main: Option<(PadState, u32)>,
    moved: u64,
    /// The second module's last reading, and when its packet number first moved
    /// after ours did (not counting the first one seen). Not when it last
    /// moved: a stick that never stands still moves it all the time.
    second: Option<(PadState, u32)>,
    second_moved: Option<u64>,
    /// The second module's packet number when ours last moved: the same
    /// report reaches the two a poll apart at times.
    second_at_move: Option<u32>,
    /// The second module read this slot since our pad connected; the error it
    /// gives now.
    second_seen: bool,
    second_error: Option<u32>,
    stage: Stage,
    /// When this still spell's re-arm was asked (one per spell).
    rearmed: Option<u64>,
    /// Rumble last set: when (µs), low and high speed; to be said again.
    rumble: Option<(u64, u16, u16)>,
    again: bool,
}

/// A re-arm; `enable` is `XInputEnable`.
#[cfg(any(windows, test))]
fn rearm_reads(enable: impl Fn(bool)) {
    enable(false);
    std::thread::sleep(REARM_PAUSE);
    enable(true);
}

/// The `WINMAC_PAD_REARM` decisions, apart from XInput; see the module notes.
#[cfg(any(windows, test))]
#[derive(Debug, Default)]
pub(super) struct Rearm {
    slots: [RearmSlot; PADS],
    /// Re-arms asked of the helper thread, and when the last one was (µs).
    asked: u64,
    asked_at: u64,
    /// A slot wants a re-arm.
    wanted: bool,
    /// A re-arm has not returned: our module is not asked until it does.
    hung: bool,
    /// `WINMAC_PAD_STALE_REST` (µs).
    stale: Option<u64>,
}

/// A pad is off rest: a button, a trigger, or a stick past drift.
#[cfg(any(windows, test))]
fn off_rest(p: &PadState) -> bool {
    p.buttons != 0
        || p.left_trigger.max(p.right_trigger) > 0.1
        || p.left_x.hypot(p.left_y).max(p.right_x.hypot(p.right_y)) > 0.25
}

#[cfg(any(windows, test))]
pub(super) fn describe(p: &PadState) -> String {
    format!(
        "left {:+.2} {:+.2} right {:+.2} {:+.2} triggers {:.2} {:.2} buttons {:#x}",
        p.left_x, p.left_y, p.right_x, p.right_y, p.left_trigger, p.right_trigger, p.buttons
    )
}

#[cfg(any(windows, test))]
fn secs(us: u64) -> f64 {
    us as f64 / 1e6
}

#[cfg(any(windows, test))]
impl Rearm {
    /// Whether our module may be asked about pads: not while a re-arm runs
    /// (`finished` of `asked` done).
    pub(super) fn may_ask(&mut self, finished: u64, now: u64) -> bool {
        let runs = finished < self.asked;
        if !self.hung && runs && now.saturating_sub(self.asked_at) >= REARM_HUNG {
            self.hung = true;
            tracing::warn!(
                "pad frozen: the re-arm (XInputEnable off and on) has not returned after {:.1} s, so Wine's input stack does not answer; XInput is not asked until it does, the second module says which pads there are",
                secs(now - self.asked_at)
            );
        } else if self.hung && !runs {
            self.hung = false;
            self.afresh();
            tracing::info!("pad frozen: the re-arm returned after {:.1} s; XInput is asked again", secs(now.saturating_sub(self.asked_at)));
        }
        !runs
    }

    /// Each slot as with no pad seen yet.
    fn afresh(&mut self) {
        self.slots = std::array::from_fn(|i| RearmSlot { rumble: self.slots[i].rumble, ..RearmSlot::default() });
    }

    /// A request of our own to the helper thread (`WINMAC_CONTROLLER=auto`), counted as asked at `now`; the slots
    /// start afresh after it.
    pub(super) fn ordered(&mut self, now: u64) {
        self.afresh();
        self.wanted = false;
        self.asked += 1;
        self.asked_at = now;
    }

    /// A re-arm wanted since the last call, counted as asked at `now`.
    pub(super) fn take_wanted(&mut self, now: u64) -> bool {
        if !std::mem::take(&mut self.wanted) || self.hung {
            return false;
        }
        self.asked += 1;
        self.asked_at = now;
        for s in &mut self.slots {
            s.again = true;
        }
        true
    }

    /// Slot `slot`'s rumble when XInput must hear it again after a re-arm:
    /// Wine stops the motors with `XInputEnable(FALSE)` and forgets their
    /// speeds, and what the title set meanwhile was not passed on.
    pub(super) fn rumble_again(&mut self, slot: usize) -> Option<(u16, u16)> {
        let s = self.slots.get_mut(slot)?;
        let (_, low, high) = s.rumble.filter(|_| std::mem::take(&mut s.again))?;
        Some((low, high))
    }

    /// The title set slot `slot`'s rumble (for the log lines).
    pub(super) fn rumble(&mut self, slot: usize, low: u16, high: u16, now: u64) {
        if let Some(s) = self.slots.get_mut(slot) {
            s.rumble = Some((now, low, high));
        }
    }

    /// One poll of host slot `slot`. `main`: our module's answer when it was
    /// asked (`Some(None)`: no pad), `None` when it was not; `second`: the
    /// second module's. What the slot reports.
    pub(super) fn slot(
        &mut self,
        slot: usize,
        main: Option<Option<(PadState, u32)>>,
        second: Probe,
        now: u64,
    ) -> Option<PadState> {
        let (hung, stale) = (self.hung, self.stale);
        let s = self.slots.get_mut(slot)?;
        if hung {
            // The second module is the only one that answers: its "no pad" is
            // one, and its reading counts once it moves. Until then the slot
            // rests, so that no trigger stays down on an old report.
            let Probe::Reading(p, k) = second else {
                *s = RearmSlot { rumble: s.rumble, ..RearmSlot::default() };
                return None;
            };
            if s.second.is_some_and(|(_, old)| old != k) {
                s.stage = Stage::Second;
            } else if s.stage != Stage::Second {
                s.stage = Stage::Rest;
            }
            s.second = Some((p, k));
            return Some(if s.stage == Stage::Second { p } else { PadState::default() });
        }
        match main {
            Some(None) => {
                *s = RearmSlot {
                    rumble: s.rumble,
                    ..RearmSlot::default()
                };
                return None;
            }
            Some(Some((pad, packet))) => {
                match s.main {
                    Some((_, old)) if old == packet => {}
                    Some((_, old)) => {
                        if s.stage != Stage::Watching || s.rearmed.is_some() {
                            let after = s.rearmed.map_or(String::new(), |t| {
                                format!(", {:.1} s after the re-arm", secs(now - t))
                            });
                            tracing::info!(
                                "pad frozen: pad {slot} reads again (packet {old} -> {packet}{after})"
                            );
                        }
                        s.stage = Stage::Watching;
                        s.rearmed = None;
                        s.moved = now;
                        s.second_at_move = s.second.map(|(_, k)| k);
                    }
                    None => {
                        s.moved = now;
                        s.second_at_move = s.second.map(|(_, k)| k);
                    }
                }
                s.main = Some((pad, packet));
            }
            None => {}
        }
        let (pad, packet) = s.main?;
        match second {
            Probe::Reading(p, k) => {
                if s.second.is_some_and(|(_, old)| old != k) && s.second_moved.is_none_or(|t| t <= s.moved) {
                    s.second_moved = Some(now);
                }
                s.second = Some((p, k));
                s.second_at_move.get_or_insert(k);
                s.second_seen = true;
                s.second_error = None;
            }
            Probe::Error(e) => {
                s.second = None;
                s.second_at_move = None;
                s.second_error = Some(e);
            }
            Probe::Off => {}
        }
        // Decisions need a fresh answer from our module.
        if main.is_some() {
            let gone = s.second_error.filter(|_| s.second_seen);
            // Newer input in the second module: it moved after ours, a while
            // ago, to another reading or by two reports or more.
            let ahead = s.second.is_some_and(|(p, k)| {
                s.second_moved
                    .is_some_and(|t| t > s.moved && now.saturating_sub(t) >= REARM_BEHIND)
                    && (p != pad || s.second_at_move.is_some_and(|m| k.wrapping_sub(m) >= 2))
            });
            let waited = s
                .rearmed
                .is_some_and(|t| now.saturating_sub(t) >= REARM_WAIT);
            let still = secs(now.saturating_sub(s.moved));
            let next = match s.stage {
                Stage::Watching | Stage::Rearmed | Stage::Kept | Stage::Rest if ahead => {
                    let k = s.second.map_or(0, |(_, k)| k);
                    tracing::info!(
                        "pad frozen: pad {slot} packet {packet} unchanged for {still:.1} s while the second XInput module read newer input (its packet {k}); its reading is shown until ours moves"
                    );
                    Some(Stage::Second)
                }
                Stage::Kept | Stage::Second if gone.is_some() => {
                    tracing::warn!(
                        "pad frozen: pad {slot} still packet {packet}, and the second XInput module finds no pad there (error {}); reported at rest until a reading moves",
                        gone.unwrap_or_default()
                    );
                    Some(Stage::Rest)
                }
                Stage::Watching if off_rest(&pad) && still >= secs(REARM_STILL) => {
                    let rumble = match s.rumble {
                        Some((at, low, high)) => format!(
                            "rumble {:.2} {:.2} set {:.1} s ago",
                            f32::from(low) / 65535.0,
                            f32::from(high) / 65535.0,
                            secs(now.saturating_sub(at))
                        ),
                        None => "no rumble set".into(),
                    };
                    tracing::info!(
                        "pad frozen: pad {slot} packet {packet} unchanged for {still:.1} s while off rest ({}; {rumble}); re-arming the read (XInputEnable off and on)",
                        describe(&pad)
                    );
                    Some(Stage::Rearmed)
                }
                Stage::Rearmed if waited => {
                    if let Some(e) = gone {
                        tracing::warn!(
                            "pad frozen: pad {slot} still packet {packet} {:.1} s after the re-arm, and the second XInput module finds no pad there (error {e}); reported at rest until a reading moves",
                            secs(REARM_WAIT)
                        );
                        Some(Stage::Rest)
                    } else {
                        let second = match (s.second, s.second_error) {
                            (Some((p, k)), _) if p == pad => {
                                format!("the second XInput module reads the same (packet {k})")
                            }
                            (Some((_, k)), _) => format!(
                                "the second XInput module reads otherwise but nothing newer (packet {k})"
                            ),
                            (None, Some(e)) => {
                                format!("the second XInput module never read this slot (error {e})")
                            }
                            (None, None) => "there is no second XInput module".into(),
                        };
                        tracing::info!(
                            "pad frozen: pad {slot} still packet {packet} {:.1} s after the re-arm; {second}: kept as it reads (held still, or reports stopped below XInput)",
                            secs(REARM_WAIT)
                        );
                        Some(Stage::Kept)
                    }
                }
                Stage::Kept
                    if off_rest(&pad)
                        && stale.is_some_and(|b| now.saturating_sub(s.moved) >= b) =>
                {
                    tracing::warn!(
                        "pad frozen: pad {slot} packet {packet} unchanged for {still:.1} s while off rest ({}), with nothing newer in either XInput module; reported at rest (WINMAC_PAD_STALE_REST) until a reading moves",
                        describe(&pad)
                    );
                    Some(Stage::Rest)
                }
                _ => None,
            };
            if let Some(next) = next {
                if matches!(next, Stage::Rearmed | Stage::Second) && s.rearmed.is_none() {
                    s.rearmed = Some(now);
                    self.wanted = true;
                }
                s.stage = next;
            }
        }
        match s.stage {
            Stage::Second => s.second.map(|(p, _)| p).or(Some(PadState::default())),
            Stage::Rest => Some(PadState::default()),
            _ => Some(pad),
        }
    }
}

/// `WINMAC_PAD_RUMBLE` (its value): `0` or `off` drops the title's rumble.
#[cfg(any(windows, test))]
fn rumble_off(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim(), "0" | "off"))
}

/// Whether the title's rumble is dropped (`WINMAC_PAD_RUMBLE=0`); see the
/// module notes.
#[cfg(windows)]
pub(super) fn rumble_dropped() -> bool {
    static DROPPED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *DROPPED.get_or_init(|| {
        let dropped = rumble_off(std::env::var("WINMAC_PAD_RUMBLE").ok().as_deref());
        if dropped {
            tracing::info!(
                "pad rumble: the title's rumble is not sent to XInput (WINMAC_PAD_RUMBLE=0)"
            );
        }
        dropped
    })
}

/// Maximum wait for the main XInput module's first `XInputGetState` return
/// before the pad-rearm helper stops waiting (bounded fallback when host pads
/// are disabled, e.g. `WINMAC_HOST_PADS=0`).
#[cfg(any(windows, test))]
const SECOND_GATE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Serialises the second XInput module's initial `SetupDiGetClassDevsW`
/// enumeration behind the main module's first `XInputGetState` return,
/// preventing Wine's lockless `setupapi` `devinst_table` init race
/// (`setupapi.dll+0x2b16a`).
#[cfg(any(windows, test))]
#[derive(Default)]
struct SecondGate {
    state: std::sync::Mutex<SecondGateState>,
    cv: std::sync::Condvar,
}

#[cfg(any(windows, test))]
#[derive(Default)]
struct SecondGateState {
    ready: bool,
    closed: bool,
}

#[cfg(any(windows, test))]
impl SecondGate {
    fn signal_ready(&self) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !s.ready {
            s.ready = true;
            self.cv.notify_all();
        }
    }

    fn close(&self) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !s.closed {
            s.closed = true;
            self.cv.notify_all();
        }
    }

    fn wait(&self, timeout: std::time::Duration) -> bool {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.ready {
            return true;
        }
        if s.closed {
            return false;
        }
        let deadline = std::time::Instant::now() + timeout;
        while !s.ready && !s.closed {
            let Some(rem) = deadline.checked_duration_since(std::time::Instant::now()) else {
                break;
            };
            let (guard, res) = self
                .cv
                .wait_timeout(s, rem)
                .unwrap_or_else(|e| e.into_inner());
            s = guard;
            if res.timed_out() {
                break;
            }
        }
        s.ready
    }
}

/// The helper thread's work until nobody can ask any more: `load` the second
/// module once `gate` says so, and `answer` each request, without the second
/// module too (a request nobody answers looks like XInput hanging).
#[cfg(any(windows, test))]
fn serve<A>(asked: &std::sync::mpsc::Receiver<A>, gate: Option<&SecondGate>, load: impl FnOnce(), mut answer: impl FnMut(A)) {
    if let Some(gate) = gate {
        if gate.wait(SECOND_GATE_TIMEOUT) {
            load();
        } else {
            tracing::info!("pad rearm: the main XInput module was not polled in time; no second module");
        }
    }
    while let Ok(ask) = asked.recv() {
        answer(ask);
    }
}

/// `WINMAC_PAD_REARM` on the host: the switch, the decisions, and the helper
/// thread that re-arms XInput and holds the second module.
#[cfg(windows)]
#[derive(Default)]
pub(super) struct PadRearm {
    /// `None` until the environment was read.
    on: Option<bool>,
    main_ready: bool,
    rearm: Rearm,
    helper: Option<helper::Helper>,
}

#[cfg(windows)]
impl PadRearm {
    fn on(&mut self) -> bool {
        if let Some(on) = self.on {
            return on;
        }
        let mut on =
            std::env::var("WINMAC_PAD_REARM").is_ok_and(|v| !matches!(v.trim(), "" | "0" | "off"));
        if on && let Ok(v) = std::env::var("WINMAC_PAD_STALE_REST") {
            match v.trim().parse::<f64>() {
                Ok(s) if s >= secs(REARM_STILL + REARM_WAIT) && s.is_finite() => {
                    tracing::info!(
                        seconds = s,
                        "pad rearm: a kept pad still off rest this long reads at rest (WINMAC_PAD_STALE_REST)"
                    );
                    self.rearm.stale = Some((s * 1e6) as u64);
                }
                _ => tracing::warn!(
                    value = v,
                    "WINMAC_PAD_STALE_REST wants seconds, at least 5"
                ),
            }
        }
        if on {
            match helper::Helper::start(true) {
                Ok(helper) => {
                    tracing::info!(
                        still_s = secs(REARM_STILL),
                        wait_s = secs(REARM_WAIT),
                        "pad rearm: a host pad off rest with the same packet number re-arms its read; a pad still frozen that the second XInput module finds gone reads at rest (WINMAC_PAD_REARM)"
                    );
                    if self.main_ready {
                        helper.signal_main_ready();
                    }
                    self.helper = Some(helper);
                }
                Err(e) => {
                    tracing::warn!(error = %e, "pad rearm: no helper thread; WINMAC_PAD_REARM is off");
                    on = false;
                }
            }
        }
        self.on = Some(on);
        on
    }

    /// `WINMAC_CONTROLLER=auto`: XInput's read threads to rest, or awake again, on the helper thread (setting a pad's
    /// reads may block, and reads belong to the thread that issued them, so it must be one that never ends).
    pub(super) fn order(&mut self, order: super::controller::Order, now: u64) {
        if self.helper.is_none() {
            // Without the watchdog there is no helper yet, and no second module.
            match helper::Helper::start(false) {
                Ok(helper) => self.helper = Some(helper),
                Err(e) => {
                    tracing::warn!(error = %e, "controller: no helper thread; XInput's threads stay as they are");
                    return;
                }
            }
        }
        if let Some(helper) = &self.helper {
            self.rearm.ordered(now);
            helper.order(order);
        }
    }

    /// Whether XInput may be asked about pads, or set their rumble, now.
    pub(super) fn may_ask(&mut self, now: u64) -> bool {
        if !self.on() && self.helper.is_none() {
            return true;
        }
        let finished = self.helper.as_ref().map_or(0, helper::Helper::finished);
        self.rearm.may_ask(finished, now)
    }

    /// Records that the main XInput module's first `XInputGetState` call has
    /// returned, unblocking the helper thread to load the second module.
    pub(super) fn note_main_ready(&mut self) {
        if self.main_ready {
            return;
        }
        self.main_ready = true;
        if let Some(helper) = &self.helper {
            helper.signal_main_ready();
        }
    }

    /// The title set slot `slot`'s rumble; whether XInput may be told now.
    pub(super) fn rumble(&mut self, slot: usize, low: u16, high: u16, now: u64) -> bool {
        if self.on() {
            self.rearm.rumble(slot, low, high, now);
        }
        self.may_ask(now)
    }

    /// See [`Rearm::rumble_again`].
    pub(super) fn rumble_again(&mut self, slot: usize) -> Option<(u16, u16)> {
        self.rearm.rumble_again(slot)
    }

    /// What host slot `slot` reports, from XInput's answer (`Some(None)`: no
    /// pad; `None`: not asked).
    pub(super) fn pad(
        &mut self,
        slot: usize,
        main: Option<Option<(PadState, u32)>>,
        now: u64,
    ) -> Option<PadState> {
        if !self.on() {
            return main.flatten().map(|(pad, _)| pad);
        }
        let second = match self.helper.as_ref().and_then(helper::Helper::second) {
            Some(get) if main != Some(None) => {
                let mut state =
                    windows_sys::Win32::UI::Input::XboxController::XINPUT_STATE::default();
                // SAFETY: the second module's `XInputGetState`, room for the state.
                match unsafe { get(slot as u32, &mut state) } {
                    0 => Probe::Reading(super::host::convert(&state.Gamepad), state.dwPacketNumber),
                    e => Probe::Error(e),
                }
            }
            _ => Probe::Off,
        };
        let shown = self.rearm.slot(slot, main, second, now);
        if self.rearm.take_wanted(now)
            && let Some(helper) = &self.helper
        {
            helper.rearm();
        }
        shown
    }
}

/// The thread that re-arms XInput's reads and holds the second module.
#[cfg(windows)]
mod helper {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, OnceLock, mpsc};
    use std::time::Instant;

    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows_sys::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputEnable};

    use super::super::controller::Order;

    pub(super) type GetState = unsafe extern "system" fn(u32, *mut XINPUT_STATE) -> u32;
    type Enable = unsafe extern "system" fn(i32);

    /// What the thread is asked: a re-arm (`None`), or an order of `WINMAC_CONTROLLER=auto`.
    type Ask = Option<Order>;

    /// Modules with an XInput of their own in Wine (`PARENTSRC` of
    /// `xinput1_3`); ours is `xinput1_4.dll`.
    const SECOND: [&str; 3] = ["xinput1_3.dll", "xinput1_2.dll", "xinput1_1.dll"];

    pub(super) struct Helper {
        requests: mpsc::Sender<Ask>,
        finished: Arc<AtomicU64>,
        second: Arc<OnceLock<Option<GetState>>>,
        gate: Arc<super::SecondGate>,
    }

    /// The second module's `XInputGetState`; its first call starts its read
    /// thread, which opens the pads there. And its `XInputEnable`.
    fn load_second() -> Option<(GetState, Option<Enable>)> {
        for name in SECOND {
            let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
            // SAFETY: a nul-terminated name; the module stays loaded.
            let module = unsafe { LoadLibraryW(wide.as_ptr()) };
            if module.is_null() {
                continue;
            }
            // SAFETY: a loaded module and a nul-terminated name.
            let Some(proc) = (unsafe { GetProcAddress(module, c"XInputGetState".as_ptr().cast()) })
            else {
                continue;
            };
            // SAFETY: `XInputGetState`'s documented signature.
            let get: GetState = unsafe { std::mem::transmute(proc) };
            let slots: Vec<u32> = (0..4)
                .filter(|&slot| {
                    let mut state = XINPUT_STATE::default();
                    // SAFETY: room for the state.
                    unsafe { get(slot, &mut state) == 0 }
                })
                .collect();
            // SAFETY: a loaded module and a nul-terminated name; `XInputEnable`'s documented signature.
            let enable = unsafe {
                GetProcAddress(module, c"XInputEnable".as_ptr().cast()).map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, Enable>(f))
            };
            tracing::info!(module = name, pads = ?slots, "pad rearm: second XInput module ready");
            return Some((get, enable));
        }
        tracing::warn!(
            "pad rearm: no second XInput module; frozen pads are re-armed but never put at rest"
        );
        None
    }

    impl Helper {
        /// `second`: with the second module (`WINMAC_PAD_REARM`).
        pub(super) fn start(second_too: bool) -> std::io::Result<Helper> {
            let (requests, asked) = mpsc::channel::<Ask>();
            let finished = Arc::new(AtomicU64::new(0));
            let second = Arc::new(OnceLock::new());
            let gate = Arc::new(super::SecondGate::default());
            let (done, module, gate_bg) = (finished.clone(), second.clone(), gate.clone());
            std::thread::Builder::new()
                .name("pad rearm".into())
                .spawn(move || {
                    let second_enable = std::cell::Cell::new(None);
                    let load = || {
                        let second = load_second();
                        second_enable.set(second.and_then(|(_, enable)| enable));
                        let _ = module.set(second.map(|(get, _)| get));
                    };
                    super::serve(&asked, second_too.then_some(&*gate_bg), load, |ask: Ask| {
                        let start = Instant::now();
                        if let Some(order) = ask {
                            let on = i32::from(order == Order::Wake);
                            // SAFETY: plain calls.
                            unsafe {
                                XInputEnable(on);
                                if let Some(enable) = second_enable.get() {
                                    enable(on);
                                }
                            }
                            done.fetch_add(1, Ordering::Release);
                            tracing::info!(
                                ?order,
                                ms = start.elapsed().as_secs_f64() * 1e3,
                                "controller: XInput's read threads"
                            );
                            return;
                        }
                        // SAFETY: a plain call.
                        super::rearm_reads(|on| unsafe { XInputEnable(i32::from(on)) });
                        done.fetch_add(1, Ordering::Release);
                        tracing::info!(
                            ms = start.elapsed().as_secs_f64() * 1e3,
                            "pad frozen: reads re-armed (XInputEnable off and on)"
                        );
                    });
                    // `XInputEnable(TRUE)` issues each pad's next read from
                    // this thread, and Wine cancels the reads of a thread
                    // that ends: this one never does.
                    loop {
                        std::thread::park();
                    }
                })?;
            Ok(Helper {
                requests,
                finished,
                second,
                gate,
            })
        }

        pub(super) fn signal_main_ready(&self) {
            self.gate.signal_ready();
        }

        pub(super) fn finished(&self) -> u64 {
            self.finished.load(Ordering::Acquire)
        }

        pub(super) fn second(&self) -> Option<GetState> {
            self.second.get().copied().flatten()
        }

        pub(super) fn rearm(&self) {
            let _ = self.requests.send(None);
        }

        pub(super) fn order(&self, order: Order) {
            let _ = self.requests.send(Some(order));
        }
    }

    impl Drop for Helper {
        fn drop(&mut self) {
            self.gate.close();
        }
    }
}

/// The watch line's rumble part for one slot.
#[cfg(any(windows, test))]
fn rumble_part(slot: usize, r: WatchedRumble, ago: f64) -> String {
    format!(
        "rumble {slot}: {:.2} {:.2}, {} calls since the last line, last {ago:.1} s ago; ",
        f32::from(r.low) / 65535.0,
        f32::from(r.high) / 65535.0,
        r.calls
    )
}

/// The switches and what they keep; `Default` is all off.
#[derive(Debug, Default)]
pub(super) struct Mac {
    /// When the title last read the stand-in pad for a new frame, and how long that was after the frame before.
    read: u64,
    frame: u64,
    /// `Some(hold)` with the latch on.
    latch: Option<u64>,
    latches: [Latch; LATCHED],
    /// Share of stick travel read as centred; 0 is off.
    dead_zone: f32,
    /// `WINMAC_ONE_PAD`: when the one pad is there.
    pub(super) one_pad: super::onepad::OnePad,
}

/// A round dead zone of `zone` on one stick.
fn dead_zone(x: f32, y: f32, zone: f32) -> (f32, f32) {
    let length = x.hypot(y);
    if length <= zone {
        return (0.0, 0.0);
    }
    let scale = ((length - zone) / (1.0 - zone)).min(1.0) / length;
    (x * scale, y * scale)
}

impl Mac {
    /// The switches from the environment, one log line for each one on.
    pub(super) fn from_env() -> Mac {
        let on =
            |name: &str| std::env::var(name).is_ok_and(|v| !matches!(v.trim(), "" | "0" | "off"));
        let leaves = one_pad_says(std::env::var("WINMAC_ONE_PAD").ok().as_deref()).1;
        let mut mac = Mac { one_pad: super::onepad::OnePad::new(leaves), ..Mac::default() };
        if on("WINMAC_INPUT_LATCH") {
            tracing::info!(
                hold_ms = LATCH_HOLD / 1000,
                "input latch: presses and releases between two readings show in the next (WINMAC_INPUT_LATCH)"
            );
            mac.latch = Some(LATCH_HOLD);
        }
        let zone = std::env::var("WINMAC_STICK_DEADZONE").ok();
        match zone.as_deref().map(str::trim).filter(|z| !z.is_empty()) {
            None | Some("0") | Some("off") => {}
            Some(z) => match z.parse::<f32>() {
                Ok(share) if (0.0..0.9).contains(&share) => {
                    tracing::info!(share, "stick dead zone (WINMAC_STICK_DEADZONE)");
                    mac.dead_zone = share;
                }
                _ => tracing::warn!(
                    value = z,
                    "WINMAC_STICK_DEADZONE wants a share from 0 to 0.9"
                ),
            },
        }
        mac
    }

    /// Host pads' sticks through the dead zone.
    pub(super) fn dead_zones(&self, pads: &mut [Option<PadState>; PADS]) {
        if self.dead_zone <= 0.0 {
            return;
        }
        for pad in pads.iter_mut().flatten() {
            (pad.left_x, pad.left_y) = dead_zone(pad.left_x, pad.left_y, self.dead_zone);
            (pad.right_x, pad.right_y) = dead_zone(pad.right_x, pad.right_y, self.dead_zone);
        }
    }

    /// Device `index`'s gamepad state as its next reading shows it.
    pub(super) fn latch(
        &mut self,
        index: usize,
        pad: Option<PadState>,
        now: u64,
    ) -> Option<PadState> {
        let (Some(hold), Some(latch)) = (self.latch, self.latches.get_mut(index)) else {
            return pad;
        };
        let Some(pad) = pad else {
            *latch = Latch {
                handed: now,
                ..Latch::default()
            };
            return None;
        };
        Some(latch.apply(pad, now, hold))
    }

    /// The title's frame, as long as its last one was by its readings of the stand-in pad.
    pub(super) fn frame(&self) -> u64 {
        self.frame
    }

    /// A reading of device `index` went to the title at `now`.
    pub(super) fn handed(&mut self, index: usize, now: u64) {
        // The one pad, back and at rest: what is pressed on it already waits for the next look.
        if index == FALLBACK && self.one_pad.looked(now) {
            return;
        }
        if self.latch.is_some()
            && let Some(latch) = self.latches.get_mut(index)
        {
            latch.hand_out(now);
        }
        // Two readings close together are for one frame.
        if index == FALLBACK && now.saturating_sub(self.read) >= 5_000 {
            self.frame = now - self.read;
            self.read = now;
        }
    }
}

/// What a value of `WINMAC_ONE_PAD` asks for: one pad, and one that goes with its controller.
pub(super) fn one_pad_says(value: Option<&str>) -> (bool, bool) {
    let value = value.map_or("", str::trim);
    (!matches!(value, "" | "0" | "off"), value == "leaves")
}

/// Whether the title sees one pad (`WINMAC_ONE_PAD`); see the module notes.
pub(super) fn one_pad_from_env() -> bool {
    let (on, leaves) = one_pad_says(std::env::var("WINMAC_ONE_PAD").ok().as_deref());
    if on {
        tracing::info!(
            leaves,
            "one pad: the title sees one pad, fed by the keyboard and every host pad (WINMAC_ONE_PAD)"
        );
    }
    on
}

/// Two pads as one: buttons of both, and of each axis and trigger the one
/// pushed further.
pub(super) fn merged(a: PadState, b: PadState) -> PadState {
    let further = |x: f32, y: f32| if y.abs() > x.abs() { y } else { x };
    PadState {
        buttons: a.buttons | b.buttons,
        left_trigger: further(a.left_trigger, b.left_trigger),
        right_trigger: further(a.right_trigger, b.right_trigger),
        left_x: further(a.left_x, b.left_x),
        left_y: further(a.left_y, b.left_y),
        right_x: further(a.right_x, b.right_x),
        right_y: further(a.right_y, b.right_y),
    }
}

/// The one pad: `base` (the keyboard's stand-in) and every host pad.
pub(super) fn one_pad(base: PadState, pads: &[Option<PadState>; PADS]) -> PadState {
    pads.iter().flatten().fold(base, |all, &pad| merged(all, pad))
}

/// As the launchers set it, with a pad that `leaves` or one that is always there.
#[cfg(test)]
pub(super) fn for_tests(leaves: bool) -> Mac {
    Mac {
        one_pad: super::onepad::OnePad::new(leaves),
        ..latch_for_tests(LATCH_HOLD)
    }
}

#[cfg(test)]
pub(super) fn latch_for_tests(hold: u64) -> Mac {
    Mac {
        latch: Some(hold),
        ..Mac::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u32 = 4;

    #[test]
    fn a_frame_is_as_long_as_from_one_reading_of_the_stand_in_to_the_next() {
        let mut mac = Mac::default();
        // The second reading of a frame, and one of a pad, start no frame.
        for (device, now) in [(FALLBACK, 100_000), (FALLBACK, 102_000), (0, 120_000), (FALLBACK, 133_000), (FALLBACK, 135_000)] {
            mac.handed(device, now);
        }
        assert_eq!(mac.frame(), 33_000);
    }

    #[test]
    fn one_pad_takes_every_button_and_the_furthest_axis() {
        let keys = PadState {
            buttons: A,
            left_x: 1.0,
            ..Default::default()
        };
        let mut pads = [None; PADS];
        assert_eq!(one_pad(keys, &pads), keys);
        pads[2] = Some(PadState {
            buttons: 0x8,
            left_x: -0.5,
            left_y: -0.75,
            right_trigger: 0.5,
            ..Default::default()
        });
        pads[3] = Some(PadState {
            left_y: 0.25,
            right_trigger: 0.75,
            right_x: -0.125,
            ..Default::default()
        });
        let one = one_pad(keys, &pads);
        assert_eq!(one.buttons, A | 0x8);
        // The keyboard's full push beats the pad's half push the other way.
        assert_eq!(one.left_x, 1.0);
        assert_eq!(one.left_y, -0.75);
        assert_eq!(one.right_trigger, 0.75);
        assert_eq!(one.right_x, -0.125);
        assert_eq!(one.left_trigger, 0.0);
        // A tie keeps the first.
        let a = PadState {
            left_x: 0.5,
            ..Default::default()
        };
        let b = PadState {
            left_x: -0.5,
            ..Default::default()
        };
        assert_eq!(merged(a, b).left_x, 0.5);
    }

    fn pad(buttons: u32, left_trigger: f32) -> Option<PadState> {
        Some(PadState {
            buttons,
            left_trigger,
            left_x: 0.25,
            ..Default::default()
        })
    }

    fn buttons(mac: &mut Mac, host: u32, now: u64) -> u32 {
        mac.latch(0, pad(host, 0.0), now).unwrap().buttons
    }

    #[test]
    fn a_second_press_before_the_title_saw_the_release_comes_after_it() {
        let mut mac = latch_for_tests(0);
        assert_eq!(buttons(&mut mac, A, 10), A);
        mac.handed(0, 11);
        // Let go, pressed again, let go, all before the next reading.
        for (host, t) in [(0, 20), (A, 30), (0, 40)] {
            assert_eq!(buttons(&mut mac, host, t), 0);
        }
        mac.handed(0, 41);
        assert_eq!(buttons(&mut mac, 0, 50), A, "the second press");
        mac.handed(0, 51);
        assert_eq!(buttons(&mut mac, 0, 60), 0);
    }

    #[test]
    fn reads_close_together_agree() {
        let mut mac = latch_for_tests(LATCH_HOLD);
        assert_eq!(buttons(&mut mac, A, 10), A);
        mac.handed(0, 1_000);
        assert_eq!(buttons(&mut mac, 0, 9_000), A, "held as handed out");
        mac.handed(0, 9_500);
        assert_eq!(buttons(&mut mac, 0, 17_000), 0, "then the release");
    }

    #[test]
    fn a_latch_nobody_reads_lets_go() {
        let mut mac = latch_for_tests(0);
        assert_eq!(buttons(&mut mac, A, 10), A);
        assert_eq!(buttons(&mut mac, 0, 20), A);
        // Never handed out: shown as the host has it after `LATCH_MAX`.
        assert_eq!(buttons(&mut mac, 0, LATCH_MAX + 1), 0);
    }

    #[test]
    fn unread_latch_expires_to_live_input_at_the_max_interval() {
        const B: u32 = 8;
        let mut mac = latch_for_tests(LATCH_HOLD);
        mac.latch(0, pad(A, 0.75), 10);
        let before = mac.latch(0, pad(0, 0.0), LATCH_MAX - 1).unwrap();
        assert_eq!((before.buttons, before.left_trigger), (A, 0.75));

        let expired = mac.latch(0, pad(B, 0.25), LATCH_MAX).unwrap();
        assert_eq!((expired.buttons, expired.left_trigger), (B, 0.25));
        let next = mac.latch(0, pad(0, 0.0), LATCH_MAX + 1).unwrap();
        assert_eq!((next.buttons, next.left_trigger), (B, 0.25));
    }

    #[test]
    fn unread_latch_expires_even_after_a_polling_gap() {
        let mut mac = latch_for_tests(LATCH_HOLD);
        assert_eq!(buttons(&mut mac, 0, 10), 0);
        mac.handed(0, 11);
        assert_eq!(buttons(&mut mac, A, 12), 0);

        // The tap ends before polling resumes, and the last read is too old.
        assert_eq!(buttons(&mut mac, 0, 11 + LATCH_MAX), 0);
    }

    #[test]
    fn keys_held_across_a_focus_change_wait_for_their_release() {
        let mut refocus = Refocus {
            on: Some(true),
            ..Refocus::default()
        };
        let mut keys = |focused, mut held: Vec<u8>| {
            refocus.filter(focused, &mut held);
            held
        };
        assert_eq!(keys(true, vec![]), [0u8; 0]);
        assert_eq!(keys(true, vec![b'W']), [b'W']);
        // Away: nothing; back with Wine still holding W (its release went
        // to another app) and Cmd (0x5B).
        assert_eq!(keys(false, vec![]), [0u8; 0]);
        assert_eq!(keys(true, vec![b'W', 0x5B]), [0u8; 0]);
        assert_eq!(keys(true, vec![b'W', 0x5B, b'A']), [b'A']);
        // W seen up once: pressed again, it counts.
        assert_eq!(keys(true, vec![0x5B]), [0u8; 0]);
        assert_eq!(keys(true, vec![b'W', 0x5B]), [b'W']);
        // Off: unchanged.
        let mut off = Refocus {
            on: Some(false),
            ..Refocus::default()
        };
        let mut held = vec![b'W'];
        off.filter(true, &mut held);
        assert_eq!(held, [b'W']);
    }

    /// The player walks, changes to another app, lets W go there and presses it again when back: Wine never hears of
    /// the release, and the press is one all the same.
    #[test]
    fn the_first_press_after_coming_back_counts() {
        let mut refocus = Refocus {
            on: Some(true),
            ..Refocus::default()
        };
        // The keys Wine takes for down.
        let mut wine: Vec<u8> = Vec::new();
        let mut poll = |focused: bool, wine: &mut Vec<u8>| {
            let mut held = if focused { wine.clone() } else { Vec::new() };
            let left = refocus.filter(focused, &mut held);
            wine.retain(|k| !left.contains(k));
            held
        };
        assert_eq!(poll(true, &mut wine), [0u8; 0]);
        wine.extend([b'W', 0xA4]);
        assert_eq!(poll(true, &mut wine), [b'W', 0xA4]);
        assert_eq!(poll(false, &mut wine), [0u8; 0]);
        assert_eq!(poll(true, &mut wine), [0u8; 0]);
        if !wine.contains(&b'W') {
            wine.push(b'W');
        }
        assert_eq!(poll(true, &mut wine), [b'W']);
    }

    #[test]
    fn the_watch_says_how_long_a_pad_has_been_still() {
        let mut watch = Watch {
            on: Some(true),
            ..Watch::default()
        };
        let held = pad(0, 0.0).unwrap();
        watch.pad(0, Some((PadState::default(), 7)), 1_000_000);
        assert_eq!(watch.keys(&[], 1_000_000), None, "at rest: nothing");
        for t in [2_000_000, 3_000_000] {
            watch.pad(0, Some((held, 8)), t);
        }
        watch.pad(0, Some((held, 8)), 4_500_000);
        let line = watch.keys(&[0x57], 4_500_000).unwrap();
        assert!(line.contains("pad 0: left +0.25 +0.00"), "{line}");
        assert!(
            line.contains("same for 2.5 s, packet 8 same for 2.5 s"),
            "{line}"
        );
        assert!(line.ends_with("keys [57]"), "{line}");
        // At most a line a second.
        assert_eq!(watch.keys(&[0x57], 5_000_000), None);
    }

    #[test]
    fn the_watch_shows_rumble_calls() {
        let mut watch = Watch {
            on: Some(true),
            ..Watch::default()
        };
        // At rest: a line only for the calls.
        watch.rumble(0, 0x8000, 0, 500_000);
        watch.rumble(0, 0xFFFF, 0, 900_000);
        let line = watch.keys(&[], 1_000_000).unwrap();
        assert_eq!(
            line,
            "rumble 0: 1.00 0.00, 2 calls since the last line, last 0.1 s ago; "
        );
        assert_eq!(watch.keys(&[], 2_000_000), None, "no calls since");
        // A pad off rest shows rumble still set, with no calls.
        watch.pad(0, Some((pad(0, 1.0).unwrap(), 9)), 2_500_000);
        let line = watch.keys(&[], 3_000_000).unwrap();
        assert!(
            line.ends_with("rumble 0: 1.00 0.00, 0 calls since the last line, last 2.1 s ago; "),
            "{line}"
        );
    }

    #[test]
    fn sticks_near_the_centre_read_centred() {
        let mut pads = [pad(0, 0.0), None, None, None];
        pads[0].as_mut().unwrap().right_y = -1.0;
        let mac = Mac {
            dead_zone: 0.25,
            ..Mac::default()
        };
        mac.dead_zones(&mut pads);
        let p = pads[0].unwrap();
        // 0.25 from centre is inside; full travel stays full.
        assert_eq!(
            (p.left_x, p.left_y, p.right_x, p.right_y),
            (0.0, 0.0, 0.0, -1.0)
        );
        let (x, y) = dead_zone(0.0, 0.625, 0.25);
        assert!(x == 0.0 && (y - 0.5).abs() < 1e-6);
        let (x, y) = dead_zone(0.8, 0.8, 0.25);
        assert!(
            (x - y).abs() < 1e-6 && (x.hypot(y) - 1.0).abs() < 1e-6,
            "direction kept"
        );
        // Off by default.
        let mut pads = [pad(0, 0.0), None, None, None];
        Mac::default().dead_zones(&mut pads);
        assert_eq!(pads[0].unwrap().left_x, 0.25);
    }

    const S: u64 = 1_000_000;

    fn held() -> PadState {
        PadState {
            right_trigger: 1.0,
            left_x: -0.04,
            ..Default::default()
        }
    }

    /// Polls slot 0 every 8 ms from `from` to `to` (µs) with our module at
    /// `main` and the second at `second`, re-arms finishing at once; the
    /// re-arms asked and the last reading shown.
    fn run(
        rearm: &mut Rearm,
        from: u64,
        to: u64,
        main: Option<(PadState, u32)>,
        second: Probe,
    ) -> (u32, Option<PadState>) {
        let (mut asked, mut shown) = (0, None);
        let mut t = from;
        while t < to {
            let main = rearm.may_ask(rearm.asked, t).then_some(main);
            shown = rearm.slot(0, main, second, t);
            if rearm.take_wanted(t) {
                asked += 1;
            }
            t += 8_000;
        }
        (asked, shown)
    }

    #[test]
    fn a_trigger_held_still_is_rearmed_once_and_keeps_reading_held() {
        let mut rearm = Rearm::default();
        let main = Some((held(), 73));
        let second = Probe::Reading(held(), 9);
        let (asked, shown) = run(&mut rearm, 0, REARM_STILL - 10_000, main, second);
        assert_eq!((asked, shown), (0, Some(held())), "not before REARM_STILL");
        let (asked, shown) = run(&mut rearm, REARM_STILL - 10_000, 60 * S, main, second);
        assert_eq!(asked, 1, "one re-arm per still spell");
        assert_eq!(shown, Some(held()), "the second module agrees: kept");
        assert_eq!(rearm.slots[0].stage, Stage::Kept);
        // Let go: a new packet, back to watching.
        let (asked, shown) = run(
            &mut rearm,
            60 * S,
            61 * S,
            Some((PadState::default(), 74)),
            second,
        );
        assert_eq!((asked, shown), (0, Some(PadState::default())));
        assert_eq!(rearm.slots[0].stage, Stage::Watching);
    }

    #[test]
    fn a_pad_at_rest_or_drifting_is_never_rearmed() {
        let mut rearm = Rearm::default();
        let drift = PadState {
            left_x: 0.2,
            right_y: -0.1,
            ..Default::default()
        };
        for pad in [PadState::default(), drift] {
            let (asked, shown) = run(&mut rearm, 0, 30 * S, Some((pad, 5)), Probe::Off);
            assert_eq!((asked, shown), (0, Some(pad)));
        }
    }

    #[test]
    fn a_read_behind_the_second_module_shows_its_reading_and_is_rearmed() {
        let mut rearm = Rearm::default();
        let main = Some((held(), 78));
        run(&mut rearm, 0, S, main, Probe::Reading(held(), 9));
        // Let go: only the second module sees it.
        let let_go = Probe::Reading(PadState::default(), 10);
        let (asked, shown) = run(&mut rearm, S, S + REARM_BEHIND - 10_000, main, let_go);
        assert_eq!((asked, shown), (0, Some(held())), "not before REARM_BEHIND");
        let (asked, shown) = run(&mut rearm, S + REARM_BEHIND - 10_000, 10 * S, main, let_go);
        assert_eq!((asked, shown), (1, Some(PadState::default())));
        // Ours moves again: ours is shown.
        let (_, shown) = run(&mut rearm, 10 * S, 11 * S, Some((held(), 79)), let_go);
        assert_eq!(shown, Some(held()));
        assert_eq!(rearm.slots[0].stage, Stage::Watching);
    }

    #[test]
    fn a_read_behind_is_noticed_while_the_pad_never_stands_still() {
        let mut rearm = Rearm::default();
        run(&mut rearm, 0, S, Some((held(), 78)), Probe::Reading(held(), 9));
        // Ours stops; the second module reads on, a new value each poll.
        let (mut t, mut packet, mut shown) = (S, 9, None);
        while t < 3 * S {
            packet += 1;
            let wobble = PadState { left_x: if packet % 2 == 0 { 0.5 } else { 0.51 }, ..Default::default() };
            shown = rearm.slot(0, Some(Some((held(), 78))), Probe::Reading(wobble, packet), t);
            assert_eq!(shown, Some(if t < S + REARM_BEHIND { held() } else { wobble }), "at {t}");
            t += 8_000;
        }
        assert!(shown.is_some() && rearm.wanted, "and re-armed");
    }

    #[test]
    fn a_report_the_second_module_takes_a_poll_later_is_not_newer() {
        let mut rearm = Rearm::default();
        // A stick nudged, inside the drift bound: no re-arm of its own.
        let a = PadState {
            left_x: 0.2,
            ..Default::default()
        };
        run(
            &mut rearm,
            0,
            S,
            Some((PadState::default(), 79)),
            Probe::Reading(PadState::default(), 9),
        );
        // Ours takes the report at 1 s, the second module 8 ms later.
        rearm.slot(
            0,
            Some(Some((a, 80))),
            Probe::Reading(PadState::default(), 9),
            S,
        );
        let (asked, shown) = run(
            &mut rearm,
            S + 8_000,
            10 * S,
            Some((a, 80)),
            Probe::Reading(a, 10),
        );
        assert_eq!(
            (asked, shown, rearm.slots[0].stage),
            (0, Some(a), Stage::Watching)
        );
        // A tap our module missed (down and up, the same reading again) is newer.
        let (_, _) = run(
            &mut rearm,
            10 * S,
            11 * S,
            Some((a, 80)),
            Probe::Reading(a, 12),
        );
        assert_eq!(rearm.slots[0].stage, Stage::Second);
    }

    #[test]
    fn a_frozen_pad_the_second_module_lost_reads_at_rest_until_it_moves() {
        let mut rearm = Rearm::default();
        let main = Some((held(), 78));
        run(&mut rearm, 0, S, main, Probe::Reading(held(), 9));
        // From 1 s the second module finds no pad; ours has been still since 0.
        let gone = Probe::Error(1167);
        let waiting = REARM_STILL + REARM_WAIT - 20_000;
        let (asked, shown) = run(&mut rearm, S, waiting, main, gone);
        assert_eq!((asked, shown), (1, Some(held())), "re-armed, still waiting");
        let (_, shown) = run(&mut rearm, waiting, 30 * S, main, gone);
        assert_eq!(shown, Some(PadState::default()), "at rest");
        // The pad comes back in the second module and moves: its reading.
        run(
            &mut rearm,
            30 * S,
            31 * S,
            main,
            Probe::Reading(PadState::default(), 0),
        );
        let a = PadState {
            buttons: A,
            ..Default::default()
        };
        let (_, shown) = run(&mut rearm, 31 * S, 32 * S, main, Probe::Reading(a, 1));
        assert_eq!(shown, Some(a));
        // Ours moves: ours.
        let (_, shown) = run(
            &mut rearm,
            32 * S,
            33 * S,
            Some((a, 79)),
            Probe::Reading(a, 1),
        );
        assert_eq!((shown, rearm.slots[0].stage), (Some(a), Stage::Watching));
    }

    #[test]
    fn no_pad_in_the_second_module_counts_only_after_it_read_one() {
        let mut rearm = Rearm::default();
        let (asked, shown) = run(
            &mut rearm,
            0,
            30 * S,
            Some((held(), 78)),
            Probe::Error(1167),
        );
        assert_eq!((asked, shown), (1, Some(held())));
        assert_eq!(rearm.slots[0].stage, Stage::Kept);
        // Without a second module at all: the same.
        let mut rearm = Rearm::default();
        let (asked, shown) = run(&mut rearm, 0, 30 * S, Some((held(), 78)), Probe::Off);
        assert_eq!((asked, shown), (1, Some(held())));
    }

    #[test]
    fn a_rearm_that_never_returns_stops_asking_and_rests_the_pad() {
        let mut rearm = Rearm::default();
        let main = Some((held(), 78));
        let second = Probe::Reading(held(), 9);
        let mut t = 0;
        while !rearm.take_wanted(t) {
            assert!(rearm.may_ask(rearm.asked, t));
            rearm.slot(0, Some(main), second, t);
            t += 8_000;
        }
        // The helper never finishes.
        let mut shown = None;
        while t < 20 * S {
            assert!(rearm.asked == 1 && !rearm.take_wanted(t));
            let main = rearm.may_ask(0, t).then_some(main);
            assert!(
                main.is_none() || t < rearm.asked_at + REARM_HUNG,
                "not asked while it runs"
            );
            shown = rearm.slot(0, main, second, t);
            t += 8_000;
        }
        assert!(rearm.hung);
        assert_eq!(shown, Some(PadState::default()));
        // The second module still reads: once it moves, its reading.
        let a = PadState {
            buttons: A,
            ..Default::default()
        };
        let mut last = None;
        while t < 21 * S {
            assert!(!rearm.may_ask(0, t));
            last = rearm.slot(0, None, Probe::Reading(a, 10), t);
            t += 8_000;
        }
        assert_eq!(last, Some(a));
    }

    /// Slot 0 held still until its re-arm is asked, which then hangs; the time
    /// (µs) at which `hung` is set.
    fn hang(rearm: &mut Rearm, second: Probe) -> u64 {
        let mut t = 0;
        while !rearm.take_wanted(t) {
            rearm.slot(0, Some(Some((held(), 78))), second, t);
            t += 8_000;
        }
        while !rearm.hung {
            assert!(!rearm.may_ask(0, t));
            t += 8_000;
        }
        t
    }

    #[test]
    fn a_rearm_that_returns_late_lets_our_module_be_asked_again() {
        let mut rearm = Rearm::default();
        let t = hang(&mut rearm, Probe::Off);
        // It returns after all; the pad was off and on again meanwhile.
        assert!(rearm.may_ask(1, t + 60 * S), "asked again");
        let a = PadState { buttons: A, ..Default::default() };
        assert_eq!(rearm.slot(0, Some(Some((a, 2))), Probe::Off, t + 60 * S), Some(a));
        // And the watchdog works as before: the next still spell is re-armed.
        let (asked, _) = run(&mut rearm, t + 61 * S, t + 70 * S, Some((held(), 3)), Probe::Off);
        assert_eq!(asked, 1);
    }

    #[test]
    fn while_a_rearm_hangs_the_second_module_says_which_pads_there_are() {
        let mut rearm = Rearm::default();
        let mut t = hang(&mut rearm, Probe::Reading(held(), 9));
        let mut poll = |rearm: &mut Rearm, slot, second| {
            t += 8_000;
            assert!(!rearm.may_ask(0, t));
            rearm.slot(slot, None, second, t)
        };
        assert_eq!(poll(&mut rearm, 0, Probe::Reading(held(), 9)), Some(PadState::default()), "at rest until it moves");
        assert_eq!(poll(&mut rearm, 0, Probe::Error(1167)), None, "switched off");
        // On again: there, and its first press shows at once.
        assert_eq!(poll(&mut rearm, 0, Probe::Reading(PadState::default(), 1)), Some(PadState::default()));
        let a = PadState { buttons: A, ..Default::default() };
        assert_eq!(poll(&mut rearm, 0, Probe::Reading(a, 2)), Some(a));
        // A pad in a slot that was empty when the re-arm hung.
        assert_eq!(poll(&mut rearm, 1, Probe::Error(1167)), None);
        assert_eq!(poll(&mut rearm, 1, Probe::Reading(PadState::default(), 1)), Some(PadState::default()));
        assert_eq!(poll(&mut rearm, 1, Probe::Reading(a, 2)), Some(a));
    }

    #[test]
    fn rumble_is_said_again_after_a_rearm() {
        let mut rearm = Rearm::default();
        rearm.rumble(0, 7, 9, 0);
        assert_eq!(rearm.rumble_again(0), None, "XInput has it");
        let (asked, _) = run(&mut rearm, 0, 4 * S, Some((held(), 78)), Probe::Off);
        // Set while it ran: the latest counts, once.
        rearm.rumble(0, 0, 0, 4 * S);
        assert_eq!((asked, rearm.rumble_again(0), rearm.rumble_again(0)), (1, Some((0, 0)), None));
        assert_eq!(rearm.rumble_again(1), None, "never set");
    }

    #[test]
    fn the_read_thread_gets_its_turn_between_off_and_on() {
        let calls = std::cell::RefCell::new(Vec::new());
        rearm_reads(|on| calls.borrow_mut().push((on, std::time::Instant::now())));
        let calls = calls.into_inner();
        assert_eq!(calls.iter().map(|c| c.0).collect::<Vec<_>>(), [false, true]);
        assert!(calls[1].1 - calls[0].1 >= REARM_PAUSE);
    }

    #[test]
    fn without_the_second_module_requests_are_answered_all_the_same() {
        let (ask, asked) = std::sync::mpsc::channel();
        let gate = SecondGate::default();
        gate.close();
        ask.send(7).unwrap();
        drop(ask);
        let mut answered = Vec::new();
        serve(&asked, Some(&gate), || panic!("not before the main module's first answer"), |a| answered.push(a));
        assert_eq!(answered, [7]);
    }

    #[test]
    fn the_stale_bound_rests_a_kept_pad_only_when_set() {
        let main = Some((held(), 78));
        let second = Probe::Reading(held(), 9);
        let mut rearm = Rearm::default();
        let (_, shown) = run(&mut rearm, 0, 120 * S, main, second);
        assert_eq!(shown, Some(held()), "off by default");
        let mut rearm = Rearm {
            stale: Some(15 * S),
            ..Rearm::default()
        };
        let (_, shown) = run(&mut rearm, 0, 15 * S - 10_000, main, second);
        assert_eq!((shown, rearm.slots[0].stage), (Some(held()), Stage::Kept));
        let (_, shown) = run(&mut rearm, 15 * S - 10_000, 20 * S, main, second);
        assert_eq!(shown, Some(PadState::default()));
        // Any change brings it back.
        let (_, shown) = run(&mut rearm, 20 * S, 21 * S, Some((held(), 79)), second);
        assert_eq!(shown, Some(held()));
    }

    #[test]
    fn a_disconnect_forgets_the_spell() {
        let mut rearm = Rearm::default();
        run(
            &mut rearm,
            0,
            10 * S,
            Some((held(), 78)),
            Probe::Error(1167),
        );
        assert_eq!(rearm.slot(0, Some(None), Probe::Off, 10 * S), None);
        assert_eq!(rearm.slots[0].stage, Stage::Watching);
        let (asked, _) = run(
            &mut rearm,
            10 * S,
            10 * S + REARM_STILL - 10_000,
            Some((held(), 1)),
            Probe::Off,
        );
        assert_eq!(asked, 0, "a new connection starts a new spell");
    }

    #[test]
    fn rumble_is_dropped_only_when_asked() {
        assert!(rumble_off(Some("0")) && rumble_off(Some(" off ")));
        assert!(!rumble_off(None) && !rumble_off(Some("1")) && !rumble_off(Some("")));
    }

    #[test]
    fn triggers_keep_their_peak_and_sticks_their_latest() {
        let mut mac = latch_for_tests(0);
        mac.latch(1, pad(0, 0.75), 10);
        let shown = mac.latch(1, pad(0, 0.25), 20).unwrap();
        assert_eq!((shown.left_trigger, shown.left_x), (0.75, 0.25));
        mac.handed(1, 25);
        assert_eq!(mac.latch(1, pad(0, 0.25), 30).unwrap().left_trigger, 0.25);
        // A disconnect forgets the latch.
        mac.latch(1, pad(A, 0.0), 40);
        assert_eq!(mac.latch(1, None, 50), None);
        assert_eq!(mac.latch(1, pad(0, 0.0), 60).unwrap().buttons, 0);
    }

    #[test]
    fn second_gate_blocks_until_main_ready_then_unblocks_immediately() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        use std::time::{Duration, Instant};

        let gate = Arc::new(SecondGate::default());
        let loads = Arc::new(AtomicUsize::new(0));
        let (g, l) = (gate.clone(), loads.clone());
        let handle = std::thread::spawn(move || {
            let ok = g.wait(Duration::from_secs(5));
            if ok {
                l.fetch_add(1, Ordering::SeqCst);
            }
            ok
        });

        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(
            loads.load(Ordering::SeqCst),
            0,
            "second module must not load before main XInput returns"
        );

        let t0 = Instant::now();
        gate.signal_ready();
        gate.signal_ready(); // idempotent
        assert!(handle.join().unwrap());
        assert_eq!(loads.load(Ordering::SeqCst), 1);
        assert!(
            t0.elapsed() < Duration::from_millis(500),
            "gate must unblock immediately once signaled"
        );
    }

    #[test]
    fn second_gate_exits_cleanly_on_shutdown_and_timeout() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        use std::time::{Duration, Instant};

        // Shutdown via close() unblocks immediately without calling loader.
        let gate = Arc::new(SecondGate::default());
        let loads = Arc::new(AtomicUsize::new(0));
        let (g, l) = (gate.clone(), loads.clone());
        let handle = std::thread::spawn(move || {
            let ok = g.wait(Duration::from_secs(5));
            if ok {
                l.fetch_add(1, Ordering::SeqCst);
            }
            ok
        });
        std::thread::sleep(Duration::from_millis(20));
        let t0 = Instant::now();
        gate.close();
        assert!(!handle.join().unwrap());
        assert_eq!(loads.load(Ordering::SeqCst), 0);
        assert!(t0.elapsed() < Duration::from_millis(500));

        // Bounded timeout fallback never hangs if no main poll happens.
        let gate2 = SecondGate::default();
        assert!(!gate2.wait(Duration::from_millis(20)));
    }
}
