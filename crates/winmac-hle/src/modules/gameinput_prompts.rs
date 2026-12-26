//! macOS port: what the title's prompts show (`WINMAC_PROMPTS`, `crate::prompts`): the keys of the stand-in pad's own
//! table while the keyboard and the mouse are used, the title's pictures after a controller was. Off without the switch.
//!
//! Following the last device is taken over from the original WinMac v0.1.15
//! (crates/winmac-hle/src/modules/gameinput_prompts.rs, GPL-3.0-or-later) and changed in December 2026.
//!
//! - `WINMAC_PROMPTS=auto`: as the last device used; the keyboard until a controller says something.
//! - `WINMAC_PROMPTS=keyboard`: always the keys.
//!
//! The title asks for every icon on every frame: [`current`] reads three atomics and takes no lock.

use std::sync::atomic::{AtomicBool, Ordering};

use super::{
    A, B, DOWN, FALLBACK_BUTTONS, KeyState, Keymap, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PADS, PadState, RIGHT, RIGHT_SHOULDER,
    LETTER_ROWS, RIGHT_STICK, UP, VIEW, X, Y, controls, pc_buttons, pc_keymap_enabled,
};
use crate::prompts::{Keys, PadControl, PromptKeys};

/// The mouse buttons as keys (`VK_LBUTTON`, `VK_RBUTTON`, `VK_MBUTTON`).
const MOUSE: [u8; 3] = [0x01, 0x02, 0x04];

static ON: AtomicBool = AtomicBool::new(false);
static ALWAYS: AtomicBool = AtomicBool::new(false);
/// The last device used was a controller.
static PAD: AtomicBool = AtomicBool::new(false);
static DRIVING: AtomicBool = AtomicBool::new(false);

/// What `WINMAC_PROMPTS` asks for: `Some(true)` for the keys always, `None` for the title's own pictures.
fn asked(value: Option<&str>) -> Option<bool> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "auto" | "1" => Some(false),
        "keyboard" => Some(true),
        _ => None,
    }
}

/// Whether prompts are to be changed; from then on the last device used is followed.
pub fn start() -> bool {
    let Some(always) = asked(std::env::var("WINMAC_PROMPTS").ok().as_deref()) else { return false };
    ALWAYS.store(always, Ordering::Relaxed);
    ON.store(true, Ordering::Relaxed);
    true
}

/// The keys to show now; `None` for the title's own pictures.
pub fn current() -> Option<Keys> {
    let keys = ALWAYS.load(Ordering::Relaxed) || !PAD.load(Ordering::Relaxed);
    keys.then(|| Keys { classic: controls::classic_scheme(), driving: DRIVING.load(Ordering::Relaxed) })
}

/// The keys of every table, in the order of [`Keys::ALL`].
pub fn keys() -> [PromptKeys; Keys::ALL.len()] {
    let mouse = !std::env::var("WINMAC_MOUSE_PAD").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false"));
    Keys::ALL.map(|Keys { classic, driving }| {
        keys_of(if pc_keymap_enabled() { Keymap::Pc { classic, driving } } else { Keymap::Legacy }, mouse)
    })
}

/// The letter this keyboard prints where a US one has each of A to Z: the PC layout goes by the place of a key
/// (`us_key`), so the prompt has to name what stands there. A place without a letter keeps the US one.
pub fn printed_letters() -> [u8; 26] {
    std::array::from_fn(|i| {
        let letter = b'A' + i as u8;
        if !pc_keymap_enabled() {
            return letter; // the old table goes by the letter itself
        }
        letter_at(letter, |scan| {
            #[cfg(windows)]
            {
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VSC_TO_VK, MapVirtualKeyW};
                // SAFETY: a plain query of the keyboard layout.
                unsafe { MapVirtualKeyW(scan, MAPVK_VSC_TO_VK) }
            }
            #[cfg(not(windows))]
            {
                let _ = scan;
                0
            }
        })
    })
}

/// `letter` as a layout prints it, by its place; `key_at` is the layout's key for a scan code.
fn letter_at(letter: u8, key_at: impl Fn(u32) -> u32) -> u8 {
    let place = LETTER_ROWS.iter().find_map(|&(first, row)| Some(first + row.iter().position(|&l| l == letter)? as u32));
    match place.map(key_at) {
        Some(vk @ 0x41..=0x5A) => vk as u8,
        _ => letter,
    }
}

/// Each control's keys in `map`, the one to show first. The right stick's directions are the mouse's with `mouse`.
fn keys_of(map: Keymap, mouse: bool) -> PromptKeys {
    use PadControl as C;
    let (buttons, driving, triggers): (Vec<(u8, u32)>, bool, [u8; 2]) = match map {
        Keymap::Legacy => (FALLBACK_BUTTONS.to_vec(), false, [b'Z', b'C']),
        Keymap::Pc { classic, driving } => {
            // What a key does only in a car is what a driver is told: E is the horn there, and Shift is one too.
            let foot: Vec<(u8, u32)> = pc_buttons(classic, false).collect();
            let (own, same) = pc_buttons(classic, driving).partition::<Vec<_>, _>(|k| !foot.contains(k));
            ([own, same].concat(), driving, [b'U', b'O'])
        }
    };
    let of = |bit: u32| buttons.iter().filter(|k| k.1 == bit).map(|k| k.0).collect::<Vec<u8>>();
    let clicks = |button: u8, on: bool, keys: Vec<u8>| if mouse && on { [vec![button], keys].concat() } else { keys };
    let [lt, rt] = triggers;
    let (gas, brake) = if driving { (vec![b'W', rt], vec![b'S', lt]) } else { (vec![rt], vec![lt]) };
    let look = |key: u8| if mouse { Vec::new() } else { vec![key] };
    let mut keys = vec![
        (C::Menu, of(MENU)),
        (C::View, of(VIEW)),
        (C::A, of(A)),
        (C::B, of(B)),
        (C::X, of(X)),
        (C::Y, of(Y)),
        (C::Up, of(UP)),
        (C::Down, of(DOWN)),
        (C::Left, of(LEFT)),
        (C::Right, of(RIGHT)),
        (C::LeftShoulder, of(LEFT_SHOULDER)),
        // With the driving keys the mouse shoots as in a car, and its right button does nothing (`mouse_on_pad`).
        (C::RightShoulder, clicks(MOUSE[0], driving, of(RIGHT_SHOULDER))),
        (C::LeftStick, of(LEFT_STICK)),
        // The key first: a trackpad has no middle button.
        (C::RightStick, [of(RIGHT_STICK), if mouse { vec![MOUSE[2]] } else { Vec::new() }].concat()),
        (C::LeftTrigger, clicks(MOUSE[1], !driving, brake)),
        (C::RightTrigger, clicks(MOUSE[0], !driving, gas)),
        (C::LeftStickLeft, vec![b'A']),
        (C::LeftStickRight, vec![b'D']),
        (C::RightStickUp, look(b'I')),
        (C::RightStickDown, look(b'K')),
        (C::RightStickLeft, look(b'J')),
        (C::RightStickRight, look(b'L')),
    ];
    // W and S are gas and brake there: nothing pushes the stick up or down.
    if !driving {
        keys.extend([(C::LeftStickUp, vec![b'W']), (C::LeftStickDown, vec![b'S'])]);
    }
    keys
}

/// Which device is used, from what the poll reads.
#[derive(Default)]
pub(super) struct Tracker {
    pads: [Option<PadState>; PADS],
    mouse: PadState,
    keys: Vec<u8>,
    pad: bool,
}

/// Whether `after` has a button more than `before`, or an axis that was moved on purpose.
fn moved(before: PadState, after: PadState) -> bool {
    let axes = |s: PadState| [s.left_x, s.left_y, s.right_x, s.right_y, s.left_trigger, s.right_trigger];
    after.buttons & !before.buttons != 0
        || axes(after).into_iter().zip(axes(before)).any(|(a, b)| a.abs() > 0.3 && (b.abs() <= 0.3 || (a - b).abs() > 0.15))
}

impl Tracker {
    /// `scripted`: keys of a run script, which are nobody's.
    pub(super) fn poll(&mut self, pads: [Option<PadState>; PADS], keys: &[KeyState], mouse: PadState, scripted: &[u8], driving: bool) {
        if ON.load(Ordering::Relaxed) {
            self.step(pads, keys, mouse, scripted);
            PAD.store(self.pad, Ordering::Relaxed);
            DRIVING.store(driving, Ordering::Relaxed);
        }
    }

    fn step(&mut self, pads: [Option<PadState>; PADS], keys: &[KeyState], mouse: PadState, scripted: &[u8]) {
        let down = keys.iter().map(|k| k.virtual_key).filter(|vk| !scripted.contains(vk));
        if down.clone().any(|vk| !self.keys.contains(&vk)) || moved(self.mouse, mouse) {
            self.pad = false;
        } else if pads.iter().zip(self.pads).any(|(now, old)| now.is_some_and(|p| moved(old.unwrap_or_default(), p))) {
            self.pad = true;
        } else if self.pad && pads.iter().all(Option::is_none) {
            // Switched off: who goes on playing does so with the keyboard.
            self.pad = false;
        }
        (self.mouse, self.pads) = (mouse, pads);
        self.keys.clear();
        self.keys.extend(down);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{fallback_with, us_key};
    use super::PadControl as C;
    use super::*;

    fn shown(keys: &PromptKeys, control: PadControl) -> Option<Vec<u8>> {
        keys.iter().find(|k| k.0 == control).map(|k| k.1.clone())
    }

    fn key(vk: u8) -> KeyState {
        KeyState { virtual_key: vk, ..KeyState::default() }
    }

    #[test]
    fn the_switch_is_off_unless_it_names_a_way() {
        for off in [None, Some(""), Some("0"), Some("xbox"), Some("off")] {
            assert_eq!(asked(off), None);
        }
        assert_eq!(asked(Some("auto")), Some(false));
        assert_eq!(asked(Some(" Keyboard ")), Some(true));
    }

    /// The first key of every control does on the pad what the prompt says.
    #[test]
    fn a_prompt_names_a_key_that_does_it() {
        let pad = |map: Keymap, vk: u8| fallback_with(&[key(vk)], map);
        for map in [Keymap::Legacy].into_iter().chain(Keys::ALL.map(|k| Keymap::Pc { classic: k.classic, driving: k.driving })) {
            for (control, keys) in keys_of(map, false) {
                assert!(!keys.is_empty(), "{control:?}");
                for vk in keys {
                    assert_eq!(us_key(&key(vk)), vk, "no key by its place");
                    let on = pad(map, vk);
                    let button = |bit: u32| on.buttons & bit != 0;
                    let does = match control {
                        C::Menu => button(MENU),
                        C::View => button(VIEW),
                        C::A => button(A),
                        C::B => button(B),
                        C::X => button(X),
                        C::Y => button(Y),
                        C::Up => button(UP),
                        C::Down => button(DOWN),
                        C::Left => button(LEFT),
                        C::Right => button(RIGHT),
                        C::LeftShoulder => button(LEFT_SHOULDER),
                        C::RightShoulder => button(RIGHT_SHOULDER),
                        C::LeftStick => button(LEFT_STICK),
                        C::RightStick => button(RIGHT_STICK),
                        C::LeftTrigger => on.left_trigger == 1.0,
                        C::RightTrigger => on.right_trigger == 1.0,
                        C::LeftStickUp => on.left_y == 1.0,
                        C::LeftStickDown => on.left_y == -1.0,
                        C::LeftStickLeft => on.left_x == -1.0,
                        C::LeftStickRight => on.left_x == 1.0,
                        C::RightStickUp => on.right_y == 1.0,
                        C::RightStickDown => on.right_y == -1.0,
                        C::RightStickLeft => on.right_x == -1.0,
                        C::RightStickRight => on.right_x == 1.0,
                    };
                    assert!(does, "{control:?} is not on key {vk:#x}");
                }
            }
        }
    }

    #[test]
    fn the_mouse_comes_first_where_it_does_the_same() {
        let foot = keys_of(Keymap::Pc { classic: false, driving: false }, true);
        assert_eq!(shown(&foot, C::RightTrigger).unwrap(), [0x01, b'O']);
        assert_eq!(shown(&foot, C::LeftTrigger).unwrap(), [0x02, b'U']);
        assert_eq!(shown(&foot, C::RightStickUp).unwrap(), [0; 0], "the mouse looks around");
        assert_eq!(shown(&foot, C::A).unwrap()[0], 0x20);
        assert_eq!(shown(&foot, C::Y).unwrap()[0], b'F');
        let car = keys_of(Keymap::Pc { classic: false, driving: true }, true);
        assert_eq!(shown(&car, C::RightTrigger).unwrap()[0], b'W');
        assert_eq!(shown(&car, C::LeftTrigger).unwrap()[0], b'S');
        assert_eq!(shown(&car, C::RightShoulder).unwrap()[0], 0x01);
        assert_eq!(shown(&car, C::LeftStick).unwrap()[0], b'E');
        assert_eq!(shown(&car, C::LeftStickUp), None);
        let classic = keys_of(Keymap::Pc { classic: true, driving: false }, true);
        assert_eq!(shown(&classic, C::A).unwrap()[0], 0xA0);
        assert_eq!(shown(&classic, C::X).unwrap()[0], 0x20);
    }

    #[test]
    fn a_letter_is_named_as_this_keyboard_prints_it() {
        // AZERTY: A and Q, W and Z have changed places; there is no letter where a US keyboard has M.
        let azerty = |scan: u32| match scan {
            0x10 => u32::from(b'A'),
            0x11 => u32::from(b'Z'),
            0x1E => u32::from(b'Q'),
            0x2C => u32::from(b'W'),
            0x32 => 0xBC,
            0x1F => u32::from(b'S'),
            0x20 => u32::from(b'D'),
            _ => 0,
        };
        assert_eq!(b"WASDQZM".map(|letter| letter_at(letter, azerty)), *b"ZQSDAWM");
        assert_eq!(b"EF".map(|letter| letter_at(letter, |_| 0)), *b"EF");
    }

    #[test]
    fn prompts_follow_who_does_something() {
        let mut t = Tracker::default();
        let rest = PadState::default();
        let with = |pad: PadState| [Some(pad), None, None, None];
        t.step(with(rest), &[], rest, &[]);
        assert!(!t.pad, "a controller that lies there changes nothing");
        t.step(with(PadState { left_x: 0.12, ..rest }), &[], rest, &[]);
        assert!(!t.pad, "nor does one whose stick drifts");
        t.step(with(PadState { buttons: A, ..rest }), &[], rest, &[]);
        assert!(t.pad);
        t.step(with(PadState { buttons: A, ..rest }), &[key(b'F')], rest, b"F");
        assert!(t.pad, "a scripted key is nobody's");
        t.step(with(rest), &[key(b'W')], rest, &[]);
        assert!(!t.pad);
        t.step(with(PadState { right_trigger: 0.7, ..rest }), &[key(b'W')], rest, &[]);
        assert!(t.pad, "a key held since before is no news");
        t.step(with(rest), &[], PadState { right_x: 0.8, ..rest }, &[]);
        assert!(!t.pad);
        t.step(with(PadState { buttons: B, ..rest }), &[], rest, &[]);
        assert!(t.pad);
        t.step([None; PADS], &[], rest, &[]);
        assert!(!t.pad, "a controller that is gone does not keep its pictures");
    }
}
