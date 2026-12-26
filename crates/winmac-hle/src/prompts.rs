//! Keyboard keys and mouse buttons in place of the title's controller buttons (`WINMAC_PROMPTS`).
//!
//! Taken over from the original WinMac v0.1.15 (crates/winmac-game/src/prompts.rs, GPL-3.0-or-later), which ported it
//! from earlier GPL-3.0-or-later projects, among them Darner (tyr0nsur) and prex-xo's port, and changed in December
//! 2026: it shows the keys of this fork's own table (`modules::gameinput`), on foot and with the driving keys and for
//! both of the title's control schemes, has no pictures of other controllers, and takes the title's names and numbers
//! from the title profile.
//!
//! The title draws a control's prompt as an icon of one UI movie, picked by an icon number, and has icons for gamepad
//! controls only. [`Keys::redraw`] redraws that movie: each icon becomes the key that does what the icon's control
//! does. [`hook`] hands the redrawn movie to the title. The movie is recognised by its structure, and nothing of it is
//! kept here. Live icon classes follow what is picked now, frame by frame; animated prompts keep their pictures.

// Only the Windows hook draws; everything else here is plain and tested on the Mac itself.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use winmac_formats::abc::{Abc, Body, Code, SPRITE_ASSET_ANCESTRY};
use winmac_formats::gfx::{self, Change, Contour, Depth, Edge, Movie, Placement, Point, ShapeBody, Sprite};

#[cfg(windows)]
mod font;
#[cfg(windows)]
pub mod hook;
mod mouse_icons;

/// Declares a gamepad's controls with the names a title profile has for them.
macro_rules! pad_controls {
    ($($control:ident),* $(,)?) => {
        /// A control of a gamepad.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum PadControl {
            $($control),*
        }

        impl PadControl {
            /// The control a title profile calls `name`.
            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $(stringify!($control) => Some(Self::$control),)*
                    _ => None,
                }
            }
        }
    };
}

pad_controls!(
    Menu, View, A, B, X, Y, Up, Down, Left, Right, LeftShoulder, RightShoulder, LeftStick, RightStick, LeftTrigger,
    RightTrigger, LeftStickUp, LeftStickDown, LeftStickLeft, LeftStickRight, RightStickUp, RightStickDown,
    RightStickLeft, RightStickRight,
);

/// Which of the keyboard's tables the pictures show: the title's control scheme the keys go by, and whether they are
/// the driving keys.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Keys {
    pub classic: bool,
    pub driving: bool,
}

impl Keys {
    pub const ALL: [Self; 4] = [
        Self { classic: false, driving: false },
        Self { classic: false, driving: true },
        Self { classic: true, driving: false },
        Self { classic: true, driving: true },
    ];

    /// Its place in [`Keys::ALL`].
    const fn index(self) -> usize {
        self.classic as usize * 2 + self.driving as usize
    }

    /// `movie` redrawn with these keys, their lettering from `glyph`.
        pub(crate) fn redraw(self, movie: &[u8], glyph: &dyn Fn(char) -> Option<Glyph>) -> Result<Vec<u8>, Refusal> {
        let bound = BOUND.get().map_or(&[][..], |keys| &keys[self.index()]);
        key_caps(movie, bound, glyph)
    }
}

/// Each control's keys, the one to show first. A control that is there without a key is the mouse's movement; one that
/// is not there keeps the title's picture.
pub type PromptKeys = Vec<(PadControl, Vec<u8>)>;

static BOUND: OnceLock<[PromptKeys; Keys::ALL.len()]> = OnceLock::new();

/// Sets the keys to show, in the order of [`Keys::ALL`]. Called before the hook is placed; `false` when they were set.
pub fn use_keys(keys: [PromptKeys; Keys::ALL.len()]) -> bool {
    BOUND.set(keys).is_ok()
}

/// What the title calls its icons: names and numbers of the title's, so they come from the title profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    /// The class name of every icon up to its number.
    class: Vec<u8>,
    /// The icon numbers and the gamepad controls each one pictures.
    icons: Vec<(u32, Vec<PadControl>)>,
}

impl Table {
    /// `class` has a package of [`SUFFIX`]'s length or more before its first dot and ends in `_`; every number is below
    /// 64 and there once, and there are icons enough to tell the movie by.
    pub fn new(class: &str, icons: Vec<(u32, Vec<PadControl>)>) -> Result<Self, String> {
        if !class.is_ascii() || !class.ends_with('_') || class.find('.').is_none_or(|at| at <= SUFFIX) {
            return Err("the icons' class name is not of the form package.class_".to_owned());
        }
        let mut seen = HashSet::new();
        if let Some((number, _)) = icons.iter().find(|(n, controls)| *n >= u64::BITS || controls.is_empty() || !seen.insert(*n)) {
            return Err(format!("icon {number} is there twice, is too large or has no control"));
        }
        let table = Self { class: class.as_bytes().to_vec(), icons };
        if table.icons.len() < FEWEST_ICONS || !FACE_BUTTONS.iter().all(|b| table.icons.iter().any(|(_, c)| c == &[*b])) {
            return Err(format!("{} icons are too few to tell the icon movie by", table.icons.len()));
        }
        Ok(table)
    }

    /// The controls an icon number pictures.
    fn controls(&self, number: u32) -> Option<&[PadControl]> {
        self.icons.iter().find(|(known, _)| *known == number).map(|(_, controls)| controls.as_slice())
    }

    /// The package the title's icon classes are in.
    fn package(&self) -> &[u8] {
        self.class.split(|&b| b == b'.').next().unwrap_or_default()
    }

    /// The class name of icon `number` in the title's package with its end replaced by `suffix`: as long as the title's.
    fn icon_class(&self, suffix: &[u8; SUFFIX], number: u32) -> Vec<u8> {
        let package = self.package().len();
        let mut class = self.class[..package - SUFFIX].to_vec();
        class.extend(suffix);
        class.extend(&self.class[package..]);
        class.extend(number.to_string().bytes());
        class
    }
}

/// How much of the title's package name is replaced for the classes made here.
const SUFFIX: usize = 4;

static TABLE: OnceLock<Table> = OnceLock::new();

/// Sets the title's table. Called before the hook is placed; `false` when it was set.
pub fn use_table(table: Table) -> bool {
    TABLE.set(table).is_ok()
}

/// The title's table; none before [`use_table`], and then no movie is the icon movie.
fn table() -> Option<&'static Table> {
    #[cfg(test)]
    return Some(TABLE.get_or_init(fixtures::table));
    #[cfg(not(test))]
    TABLE.get()
}

/// Where a build keeps what the hook needs: offsets from its image's base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookOffsets {
    /// The pointer through which the UI runtime calls the function that
    /// builds a movie's address from a request.
    pub movie_address_builder: u32,
    /// The function that assigns C text to a UI runtime string.
    pub string_assign: u32,
    /// The UI runtime's `ApplicationDomain.getDefinition(name)`, through
    /// which the title's movies look up each icon's class as they show it.
    pub class_lookup: u32,
    /// Its first instructions, whole, with no relative operand.
    pub class_lookup_entry: Vec<u8>,
}

/// A movie with fewer icons than this is not the icon movie.
const FEWEST_ICONS: usize = 20;
/// Controls whose icons the icon movie has besides.
const FACE_BUTTONS: [PadControl; 4] = [PadControl::A, PadControl::B, PadControl::X, PadControl::Y];

/// One icon cell: 64 pixels of 20 twips, the size of the title's own icon
/// pictures.
const CELL_TWIPS: i32 = 1280;
/// The cap's distance from the cell's edge and its corner radius.
const CAP_MARGIN_TWIPS: i32 = 50;
const CAP_RADIUS_TWIPS: i32 = 220;
/// The label's distance from the cell's edge, and that of a word, which needs the room to be read.
const LABEL_MARGIN_TWIPS: i32 = 250;
const WORD_MARGIN_TWIPS: i32 = 150;
/// The tallest a row of a label is drawn: half the cell, so that a letter
/// and a sign of one key are drawn the same height.
const TALLEST_ROW_TWIPS: f64 = 640.0;
const WHITE: [u8; 4] = [0xFF; 4];
const BLACK: [u8; 4] = [0, 0, 0, 0xFF];

/// A position in ems, x right; y up from the baseline in a glyph, down from
/// the first row's baseline once placed in a label.
pub(crate) type EmPoint = [f64; 2];

/// A character's outline, outer contours clockwise, and how far the pen
/// moves after it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Glyph {
    pub(crate) contours: Vec<Contour<EmPoint>>,
    pub(crate) advance_ems: f64,
}

/// What a key cap shows for a virtual key; `None` for a key without a name here.
fn key_label(virtual_key: u8) -> Option<&'static str> {
    const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    const DIGITS: &str = "0123456789";
    Some(match virtual_key {
        0x01 => "LMB",
        0x02 => "RMB",
        0x04 => "MMB",
        0x08 => "\u{232B}",
        0x09 => "Tab",
        0x0D => "\u{21B5}",
        0x10 | 0xA0 | 0xA1 => "Shift",
        0x11 | 0xA2 | 0xA3 => "Ctrl",
        0x12 | 0xA4 | 0xA5 => "Alt",
        0x1B => "Esc",
        0x20 => "Space",
        0x25 => "\u{2190}",
        0x26 => "\u{2191}",
        0x27 => "\u{2192}",
        0x28 => "\u{2193}",
        b'0'..=b'9' => {
            let at = usize::from(virtual_key - b'0');
            DIGITS.get(at..=at)?
        }
        b'A'..=b'Z' => {
            // As the player's keyboard prints it ([`use_printed_letters`]).
            let letter = PRINTED.get().map_or(virtual_key, |p| p[usize::from(virtual_key - b'A')]);
            let at = usize::from(letter.wrapping_sub(b'A'));
            LETTERS.get(at..=at)?
        }
        _ => return None,
    })
}

/// The letter the player's keyboard prints where a US keyboard has each of A to Z: the PC layout goes by the place of a
/// key, so on AZERTY the prompt for forward shows Z, the key to press, and not W. Unset: the US letters.
static PRINTED: OnceLock<[u8; 26]> = OnceLock::new();

/// Has the prompts name letters as `printed` gives them. Called before the hook is placed.
pub fn use_printed_letters(printed: [u8; 26]) {
    let _ = PRINTED.set(printed);
}

/// The first key bound to `control` that has a label.
fn control_key(bound: &[(PadControl, Vec<u8>)], control: PadControl) -> Option<u8> {
    let keys = bound.iter().filter(|(bound_to, _)| *bound_to == control).flat_map(|(_, keys)| keys);
    keys.copied().find(|&key| key_label(key).is_some())
}

/// What one slot of a multi-control prompt renders as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotInput {
    Mouse(mouse_icons::MouseButton),
    Key(&'static str),
}

/// Split layout for a multi-control prompt icon so controls render as separate
/// keycaps or vector mouse icons instead of concatenating into a single label
/// (such as `XM4` or `TAlt`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MultiLayout {
    /// Two separated items side by side: left, then right.
    Horizontal2([SlotInput; 2]),
    /// Two separated items stacked vertically: top, then bottom.
    Vertical2([SlotInput; 2]),
    /// Inverted-T 4-way cluster: `up` centred above `left`, `down`, `right`.
    FourWay {
        up: SlotInput,
        left: SlotInput,
        down: SlotInput,
        right: SlotInput,
    },
}

impl MultiLayout {
    fn slots(&self) -> Vec<(SlotInput, [f64; 4])> {
        match *self {
            Self::Horizontal2([left, right]) => {
                // Spans -110..=1390 (narrower than PlayStation Touchpad's -128..=1408)
                // with a 100-twip centre gap (590..=690).
                let slot_box = |input: SlotInput, x0: f64, x1: f64| match input {
                    SlotInput::Mouse(_) => [x0, 140.0, x1, 1140.0],
                    SlotInput::Key(_) => [x0, 210.0, x1, 1070.0],
                };
                vec![
                    (left, slot_box(left, -110.0, 590.0)),
                    (right, slot_box(right, 690.0, 1390.0)),
                ]
            }
            Self::Vertical2([top, bottom]) => {
                // Stacked cleanly inside 20..=1260 with a 96-twip vertical gap (592..=688).
                let slot_box = |input: SlotInput, y0: f64, y1: f64| match input {
                    SlotInput::Mouse(_) => [260.0, y0 - 8.0, 1020.0, y1 + 8.0],
                    SlotInput::Key(text) => {
                        let width = match text.chars().count() {
                            0..=1 => 640.0,
                            2 => 860.0,
                            3 => 1020.0,
                            _ => 1180.0,
                        };
                        [640.0 - width / 2.0, y0, 640.0 + width / 2.0, y1]
                    }
                };
                vec![
                    (top, slot_box(top, 20.0, 592.0)),
                    (bottom, slot_box(bottom, 688.0, 1260.0)),
                ]
            }
            Self::FourWay {
                up,
                left,
                down,
                right,
            } => {
                // Inverted-T cluster across -140..=1420 (width 1560), vertical 20..=1260.
                const LEFT_EDGE: f64 = -140.0;
                const RIGHT_EDGE: f64 = 1420.0;
                const GAP_X: f64 = 64.0;
                let weight = |input: SlotInput| match input {
                    SlotInput::Mouse(_) => 1.04,
                    SlotInput::Key(text) => match text.chars().count() {
                        0..=1 => 1.0,
                        2 => 1.16,
                        _ => 1.30,
                    },
                };
                let (wl, wd, wr) = (weight(left), weight(down), weight(right));
                let avail = (RIGHT_EDGE - LEFT_EDGE) - 2.0 * GAP_X;
                let unit = avail / (wl + wd + wr);
                let (bw_l, bw_d, bw_r) = (wl * unit, wd * unit, wr * unit);
                let x_l0 = LEFT_EDGE;
                let x_l1 = x_l0 + bw_l;
                let x_d0 = x_l1 + GAP_X;
                let x_d1 = x_d0 + bw_d;
                let x_r0 = x_d1 + GAP_X;
                let x_r1 = x_r0 + bw_r;
                let up_cx = 0.5 * (x_d0 + x_d1);
                let bw_u = match up {
                    SlotInput::Mouse(_) => 500.0,
                    SlotInput::Key(text) => match text.chars().count() {
                        0..=1 => 500.0,
                        2 => 600.0,
                        _ => 720.0,
                    },
                };
                let row1_box = |input: SlotInput, x0: f64, x1: f64| match input {
                    SlotInput::Mouse(_) => [x0, 10.0, x1, 606.0],
                    SlotInput::Key(_) => [x0, 20.0, x1, 596.0],
                };
                let row2_box = |input: SlotInput, x0: f64, x1: f64| match input {
                    SlotInput::Mouse(_) => [x0, 670.0, x1, 1274.0],
                    SlotInput::Key(_) => [x0, 684.0, x1, 1260.0],
                };
                vec![
                    (up, row1_box(up, up_cx - bw_u / 2.0, up_cx + bw_u / 2.0)),
                    (left, row2_box(left, x_l0, x_l1)),
                    (down, row2_box(down, x_d0, x_d1)),
                    (right, row2_box(right, x_r0, x_r1)),
                ]
            }
        }
    }

    fn key_labels(&self) -> impl Iterator<Item = &'static str> {
        let items: [Option<SlotInput>; 4] = match *self {
            Self::Horizontal2([a, b]) | Self::Vertical2([a, b]) => [Some(a), Some(b), None, None],
            Self::FourWay {
                up,
                left,
                down,
                right,
            } => [Some(up), Some(left), Some(down), Some(right)],
        };
        items.into_iter().flatten().filter_map(|slot| match slot {
            SlotInput::Key(text) => Some(text),
            SlotInput::Mouse(_) => None,
        })
    }
}

fn resolve_slot(
    bound: &[(PadControl, Vec<u8>)],
    control: PadControl,
) -> Option<SlotInput> {
    let vk = control_key(bound, control)?;
    if let Some(button) = mouse_icons::MouseButton::from_virtual_key(vk) {
        Some(SlotInput::Mouse(button))
    } else {
        Some(SlotInput::Key(key_label(vk)?))
    }
}

/// Resolves a multi-control prompt (`controls.len() >= 2`) into its split
/// directional layout, mapping both `PAD` (`[Up, Down, Left, Right]`) and
/// stick groups (`[Up, Left, Down, Right]`) onto physical directions.
fn multi_layout_for(
    bound: &[(PadControl, Vec<u8>)],
    controls: &[PadControl],
) -> Option<MultiLayout> {
    use PadControl as C;
    match controls {
        [a, b] => {
            let sa = resolve_slot(bound, *a)?;
            let sb = resolve_slot(bound, *b)?;
            let vertical = matches!(
                (a, b),
                (C::Up, C::Down)
                    | (C::LeftStickUp, C::LeftStickDown)
                    | (C::RightStickUp, C::RightStickDown)
            );
            Some(if vertical {
                MultiLayout::Vertical2([sa, sb])
            } else {
                MultiLayout::Horizontal2([sa, sb])
            })
        }
        [_, _, _, _] => {
            let (mut up, mut left, mut down, mut right) = (None, None, None, None);
            for &control in controls {
                let slot = resolve_slot(bound, control);
                match control {
                    C::Up | C::LeftStickUp | C::RightStickUp => up = slot,
                    C::Left | C::LeftStickLeft | C::RightStickLeft => left = slot,
                    C::Down | C::LeftStickDown | C::RightStickDown => down = slot,
                    C::Right | C::LeftStickRight | C::RightStickRight => right = slot,
                    _ => return None,
                }
            }
            // The driving keys steer with two keys; the other two are gas and brake.
            if let (None, None, Some(left), Some(right)) = (up, down, left, right) {
                return Some(MultiLayout::Horizontal2([left, right]));
            }
            Some(MultiLayout::FourWay {
                up: up?,
                left: left?,
                down: down?,
                right: right?,
            })
        }
        _ => None,
    }
}

/// When an icon pictures a single control bound to a mouse button (`0x01`,
/// `0x02`, `0x04`, `0x05`, `0x06`), returns that button for vector mouse icon
/// rendering instead of a text keycap.
fn mouse_button_for(
    bound: &[(PadControl, Vec<u8>)],
    controls: &[PadControl],
) -> Option<mouse_icons::MouseButton> {
    let &[control] = controls else {
        return None;
    };
    control_key(bound, control).and_then(mouse_icons::MouseButton::from_virtual_key)
}

/// Where the right stick's directions are there without a key, the mouse moves them: the picture of that movement.
fn mouse_move_for(
    bound: &[(PadControl, Vec<u8>)],
    controls: &[PadControl],
) -> Option<mouse_icons::MouseMove> {
    use PadControl as C;
    use mouse_icons::MouseMove;

    let explicitly_unbound = controls.iter().all(|&c| {
        bound
            .iter()
            .find(|(ctrl, _)| *ctrl == c)
            .is_some_and(|(_, keys)| keys.is_empty())
    });
    if !explicitly_unbound {
        return None;
    }
    Some(match controls {
        [C::RightStickUp] => MouseMove::Up,
        [C::RightStickDown] => MouseMove::Down,
        [C::RightStickLeft] => MouseMove::Left,
        [C::RightStickRight] => MouseMove::Right,
        [C::RightStickUp, C::RightStickDown] => MouseMove::Vertical,
        [C::RightStickLeft, C::RightStickRight] => MouseMove::Horizontal,
        [
            C::RightStickUp,
            C::RightStickLeft,
            C::RightStickDown,
            C::RightStickRight,
        ] => MouseMove::All,
        _ => return None,
    })
}

/// A rounded key cap filling `box_twips = [left, top, right, bottom]`, clockwise.
#[expect(
    clippy::cast_possible_truncation,
    reason = "keycap bounds stay within GFx icon coordinates"
)]
fn cap_in_box([left, top, right, bottom]: [f64; 4]) -> Contour {
    let (low_x, high_x) = (left.round() as i32, right.round() as i32);
    let (low_y, high_y) = (top.round() as i32, bottom.round() as i32);
    let radius = (((high_x - low_x).min(high_y - low_y) as f64) * 0.21)
        .round()
        .max(1.0) as i32;
    let radius = radius.min((high_x - low_x) / 2 - 1).min((high_y - low_y) / 2 - 1);
    let point = |x, y| Point { x, y };
    let corner = |cx, cy, x, y| Edge::Curve {
        control: point(cx, cy),
        to: point(x, y),
    };
    Contour {
        start: point(low_x + radius, low_y),
        edges: vec![
            Edge::Line(point(high_x - radius, low_y)),
            corner(high_x, low_y, high_x, low_y + radius),
            Edge::Line(point(high_x, high_y - radius)),
            corner(high_x, high_y, high_x - radius, high_y),
            Edge::Line(point(low_x + radius, high_y)),
            corner(low_x, high_y, low_x, high_y - radius),
            Edge::Line(point(low_x, low_y + radius)),
            corner(low_x, low_y, low_x + radius, low_y),
        ],
    }
}

/// One key's name inside the key cap that fills `box_twips = [left, top, right, bottom]`.
fn label_in_box(
    text: &str,
    glyphs: &HashMap<char, Glyph>,
    [left, top, right, bottom]: [f64; 4],
) -> Option<Vec<Contour>> {
    let (width, height) = (right - left, bottom - top);
    let (pad_x, pad_y) = ((width * 0.14).min(height * 0.18), height * 0.16);
    placed(text, glyphs, [left + pad_x, top + pad_y, right - pad_x, bottom - pad_y], f64::MAX)
}

/// `text` as large as `room = [left, top, right, bottom]` allows, no taller than `tallest`, and in the middle of it.
fn placed(
    text: &str,
    glyphs: &HashMap<char, Glyph>,
    [left, top, right, bottom]: [f64; 4],
    tallest: f64,
) -> Option<Vec<Contour>> {
    let mut contours: Vec<Contour<EmPoint>> = Vec::new();
    let mut pen = 0.0;
    for character in text.chars() {
        let glyph = glyphs.get(&character)?;
        let place = |[x, y]: EmPoint| [x + pen, -y];
        contours.extend(glyph.contours.iter().map(|contour| contour.map(place)));
        pen += glyph.advance_ems;
    }
    let (min_x, max_x, min_y, max_y) = contours.iter().flat_map(Contour::points).fold(
        (f64::MAX, f64::MIN, f64::MAX, f64::MIN),
        |(lx, hx, ly, hy), [x, y]| (lx.min(x), hx.max(x), ly.min(y), hy.max(y)),
    );
    let (width, height) = (max_x - min_x, max_y - min_y);
    if !(width > 0.0 && height > 0.0) {
        return None;
    }
    let scale = ((right - left).max(1.0) / width).min((bottom - top).max(1.0).min(tallest) / height);
    let (cx, cy) = (0.5 * (left + right), 0.5 * (top + bottom));
    let (mx, my) = (0.5 * (min_x + max_x), 0.5 * (min_y + max_y));
    #[expect(
        clippy::cast_possible_truncation,
        reason = "label coordinates stay within GFx icon coordinates"
    )]
    let twips = |[x, y]: EmPoint| Point {
        x: (cx + (x - mx) * scale).round() as i32,
        y: (cy + (y - my) * scale).round() as i32,
    };
    Some(
        contours
            .iter()
            .map(|contour| {
                let mut mapped = contour.map(twips);
                if let Some(last) = mapped.edges.last_mut() {
                    match last {
                        Edge::Line(to) => *to = mapped.start,
                        Edge::Curve { to, .. } => *to = mapped.start,
                    }
                }
                mapped
            })
            .collect(),
    )
}

/// Renders a split multi-control prompt (`Horizontal2`, `Vertical2`, or `FourWay`)
/// into `shapes` (back to front). Returns `None` if fewer than 2 shapes are
/// available or any keyboard glyph is missing.
fn render_multi_icon(
    layout: MultiLayout,
    shapes: &[u16],
    glyphs: &HashMap<char, Glyph>,
) -> Option<Vec<ShapeBody>> {
    let slots = layout.slots();
    // Resolve every keyboard label up front so a missing glyph leaves the icon untouched.
    let mut key_labels_out: Vec<Option<Vec<Contour>>> = Vec::with_capacity(slots.len());
    let mut has_mouse = false;
    for &(slot, rect) in &slots {
        match slot {
            SlotInput::Key(text) => key_labels_out.push(Some(label_in_box(text, glyphs, rect)?)),
            SlotInput::Mouse(_) => {
                has_mouse = true;
                key_labels_out.push(None);
            }
        }
    }

    if !has_mouse {
        let [back, front, ref rest @ ..] = *shapes else {
            return None;
        };
        let mut caps = Vec::with_capacity(slots.len());
        let mut labels = Vec::new();
        for ((_, rect), label_contours) in slots.iter().zip(key_labels_out) {
            caps.push(cap_in_box(*rect));
            if let Some(contours) = label_contours {
                labels.extend(contours);
            }
        }
        let mut bodies = Vec::with_capacity(shapes.len());
        bodies.push(gfx::shape(back, WHITE, &caps)?);
        bodies.push(gfx::shape(front, BLACK, &labels)?);
        for &extra in rest {
            bodies.push(gfx::shape(extra, BLACK, &[])?);
        }
        return Some(bodies);
    }

    // Mixed keycap + mouse (or multi-mouse) icon.
    match *shapes {
        [white_id, black_id, pink_id, ref rest @ ..] => {
            let mut white_contours = Vec::new();
            let mut black_contours = Vec::new();
            let mut pink_contours = Vec::new();
            for (&(slot, rect), label_contours) in slots.iter().zip(key_labels_out) {
                match slot {
                    SlotInput::Key(_) => {
                        white_contours.push(cap_in_box(rect));
                        if let Some(contours) = label_contours {
                            black_contours.extend(contours);
                        }
                    }
                    SlotInput::Mouse(button) => {
                        let comp = mouse_icons::composite_in_box(button, rect);
                        white_contours.extend(comp.white_underlay);
                        black_contours.extend(comp.black_frame);
                        pink_contours.extend(comp.active_pink);
                    }
                }
            }
            let mut bodies = Vec::with_capacity(shapes.len());
            bodies.push(gfx::shape(white_id, WHITE, &white_contours)?);
            bodies.push(gfx::shape(black_id, BLACK, &black_contours)?);
            bodies.push(gfx::shape(pink_id, mouse_icons::ACCENT_PINK, &pink_contours)?);
            for &extra in rest {
                bodies.push(gfx::shape(extra, BLACK, &[])?);
            }
            Some(bodies)
        }
        [white_id, pink_id] => {
            // 2-shape fallback: punch keyboard letters as CCW cutouts out of their
            // white keycaps and draw disjoint white mouse panels + accent active button.
            let mut white_contours = Vec::new();
            let mut pink_contours = Vec::new();
            for (&(slot, rect), label_contours) in slots.iter().zip(key_labels_out) {
                match slot {
                    SlotInput::Key(_) => {
                        white_contours.push(cap_in_box(rect));
                        if let Some(contours) = label_contours {
                            white_contours
                                .extend(contours.iter().map(mouse_icons::reverse_point_contour));
                        }
                    }
                    SlotInput::Mouse(button) => {
                        let comp = mouse_icons::composite_in_box(button, rect);
                        white_contours.extend(comp.white_inactive);
                        pink_contours.extend(comp.active_pink);
                    }
                }
            }
            Some(vec![
                gfx::shape(white_id, WHITE, &white_contours)?,
                gfx::shape(pink_id, mouse_icons::ACCENT_PINK, &pink_contours)?,
            ])
        }
        _ => None,
    }
}

/// The key cap: a rounded square, clockwise.
fn cap() -> Contour {
    let (low, high) = (CAP_MARGIN_TWIPS, CELL_TWIPS - CAP_MARGIN_TWIPS);
    let (near, far) = (low + CAP_RADIUS_TWIPS, high - CAP_RADIUS_TWIPS);
    let point = |x, y| Point { x, y };
    let corner = |cx, cy, x, y| Edge::Curve {
        control: point(cx, cy),
        to: point(x, y),
    };
    Contour {
        start: point(near, low),
        edges: vec![
            Edge::Line(point(far, low)),
            corner(high, low, high, near),
            Edge::Line(point(high, far)),
            corner(high, high, far, high),
            Edge::Line(point(near, high)),
            corner(low, high, low, far),
            Edge::Line(point(low, near)),
            corner(low, low, near, low),
        ],
    }
}

/// A key's name placed in the middle of the cell, from `glyphs`. `None` when a character has no glyph.
fn label(text: &str, glyphs: &HashMap<char, Glyph>) -> Option<Vec<Contour>> {
    let margin = f64::from(if text.chars().count() > 3 { WORD_MARGIN_TWIPS } else { LABEL_MARGIN_TWIPS });
    let cell = f64::from(CELL_TWIPS);
    placed(text, glyphs, [margin, margin, cell - margin, cell - margin], TALLEST_ROW_TWIPS)
}

/// The icon number a class name ends in, after its last `_`.
fn icon_number(name: &[u8]) -> Option<u32> {
    let digits = name.get(name.iter().rposition(|&byte| byte == b'_')? + 1..)?;
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

/// The shapes a sprite places, back to front, when it is one still frame of
/// placements; `None` when it changes over time or masks.
fn still_shapes(sprite: &Sprite) -> Option<Vec<u16>> {
    let mut placed: Vec<(Depth, u16)> = sprite
        .placements
        .iter()
        .map(|placement| match placement.change {
            Change::Place(character) if placement.frame == 0 => Some((placement.depth, character)),
            Change::Place(_)
            | Change::Mask(_)
            | Change::Replace(_)
            | Change::Modify
            | Change::Remove
            | Change::Unread => None,
        })
        .collect::<Option<_>>()?;
    placed.sort_unstable();
    if placed.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return None;
    }
    Some(placed.into_iter().map(|(_, shape)| shape).collect())
}

/// How many times each character is placed, anywhere in a movie. `None`
/// when a placement does not say what it places.
fn uses(sprites: &[Sprite], timeline: &[Placement]) -> Option<HashMap<u16, u32>> {
    let mut uses = HashMap::new();
    let placements = sprites
        .iter()
        .flat_map(|sprite| &sprite.placements)
        .chain(timeline);
    for placement in placements {
        match placement.change {
            Change::Place(character) | Change::Mask(character) | Change::Replace(character) => {
                *uses.entry(character).or_insert(0) += 1;
            }
            Change::Modify | Change::Remove => {}
            Change::Unread => return None,
        }
    }
    Some(uses)
}

/// Why a movie was not redrawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// It is not the icon movie.
    NotIconMovie,
    /// It is the icon movie, but it places something this module cannot read.
    Unreadable,
    /// It is the icon movie, but no icon of it could be drawn: a glyph is
    /// missing, or a shape is drawn elsewhere too.
    NothingDrawn,
}

/// The icon movie, read: the movie, and each icon that may be drawn anew,
/// as its number and its shapes back to front. An icon is left out when a
/// shape of it is drawn elsewhere too, or is not one shape this module
/// writes.
struct Icons<'a> {
    movie: Movie<'a>,
    icons: Vec<(u32, Vec<u16>)>,
}

/// Reads `movie` as the icon movie.
fn read_icons(movie: &[u8]) -> Result<Icons<'_>, Refusal> {
    let table = table().ok_or(Refusal::NotIconMovie)?;
    let movie = Movie::parse(movie).ok_or(Refusal::NotIconMovie)?;
    // The class table first: it alone tells most movies apart. The first
    // class of each known number names that icon's sprite.
    let mut numbers = HashSet::new();
    let mut wanted: HashMap<u16, u32> = HashMap::new();
    for (sprite, name) in movie.classes().ok_or(Refusal::NotIconMovie)? {
        let Some(number) = icon_number(name).filter(|&n| table.controls(n).is_some()) else {
            continue;
        };
        if numbers.insert(number) {
            wanted.entry(sprite).or_insert(number);
        }
    }
    let has_icon = |button: PadControl| {
        table.icons.iter().any(|(number, controls)| *controls == [button] && numbers.contains(number))
    };
    if numbers.len() < FEWEST_ICONS || !FACE_BUTTONS.into_iter().all(has_icon) {
        return Err(Refusal::NotIconMovie);
    }
    if movie.defines_buttons() {
        return Err(Refusal::Unreadable);
    }
    let sprites = movie.sprites().ok_or(Refusal::Unreadable)?;
    let timeline = movie.timeline().ok_or(Refusal::Unreadable)?;
    let uses = uses(&sprites, &timeline).ok_or(Refusal::Unreadable)?;
    let mut icons: Vec<(u32, Vec<u16>)> = sprites
        .iter()
        .filter_map(|sprite| Some((wanted.remove(&sprite.id)?, still_shapes(sprite)?)))
        .collect();
    if icons.iter().filter(|(_, shapes)| shapes.len() >= 2).count() < FEWEST_ICONS {
        return Err(Refusal::NotIconMovie);
    }
    let definitions = movie.shape_counts();
    icons.retain(|(_, shapes)| {
        shapes
            .iter()
            .all(|shape| uses.get(shape) == Some(&1) && definitions.get(shape) == Some(&1))
    });
    Ok(Icons { movie, icons })
}

/// `movie` with each known icon drawn as the key `bound` has for its control: a key cap labelled with `glyph`'s
/// outlines, or a mouse.
fn key_caps(
    movie: &[u8],
    bound: &[(PadControl, Vec<u8>)],
    glyph: &dyn Fn(char) -> Option<Glyph>,
) -> Result<Vec<u8>, Refusal> {
    let table = table().ok_or(Refusal::NotIconMovie)?;
    let Icons { movie, icons } = read_icons(movie)?;
    // The font is asked for each character once; the pictures of the mouse need none.
    let mut asked = HashSet::new();
    let mut glyphs: HashMap<char, Glyph> = HashMap::new();
    for controls in icons.iter().filter_map(|(number, _)| table.controls(*number)) {
        let labels: Vec<&str> = match controls {
            [one] if mouse_button_for(bound, controls).is_none() => control_key(bound, *one).and_then(key_label).into_iter().collect(),
            [_] => Vec::new(),
            _ => multi_layout_for(bound, controls).iter().flat_map(MultiLayout::key_labels).collect(),
        };
        for character in labels.into_iter().flat_map(str::chars) {
            if asked.insert(character)
                && let Some(found) = glyph(character)
            {
                glyphs.insert(character, found);
            }
        }
    }
    let mut bodies: Vec<ShapeBody> = Vec::new();
    for (number, shapes) in &icons {
        let Some(icon_controls) = table.controls(*number) else {
            continue;
        };
        if icon_controls.len() >= 2 {
            if let Some(layout) = multi_layout_for(bound, icon_controls) {
                if let Some(multi_bodies) = render_multi_icon(layout, shapes, &glyphs) {
                    bodies.extend(multi_bodies);
                }
            } else if let Some(dir) = mouse_move_for(bound, icon_controls)
                && let Some(move_bodies) = mouse_icons::render_mouse_move_icon(dir, shapes)
            {
                bodies.extend(move_bodies);
            }
            continue;
        }
        if let Some(button) = mouse_button_for(bound, icon_controls) {
            if let Some(mouse_bodies) = mouse_icons::render_mouse_icon(button, shapes) {
                bodies.extend(mouse_bodies);
            }
            continue;
        }
        // The back shape becomes the cap, the next one the label, and any
        // further ones nothing.
        let [back, front, rest @ ..] = shapes.as_slice() else {
            continue;
        };
        let Some(key) = control_key(bound, icon_controls[0]).and_then(key_label) else {
            if let Some(dir) = mouse_move_for(bound, icon_controls)
                && let Some(move_bodies) = mouse_icons::render_mouse_move_icon(dir, shapes)
            {
                bodies.extend(move_bodies);
            }
            continue;
        };
        let Some(label) = label(key, &glyphs).and_then(|label| gfx::shape(*front, BLACK, &label))
        else {
            continue;
        };
        // Fill style 0, as the title's own shapes have it: with the cap's
        // colour as style 1, the first screen stayed black in one run.
        bodies.push(gfx::shape(*back, WHITE, &[cap()]).ok_or(Refusal::Unreadable)?);
        bodies.push(label);
        for &shape in rest {
            bodies.push(gfx::shape(shape, BLACK, &[]).ok_or(Refusal::Unreadable)?);
        }
    }
    if bodies.is_empty() {
        return Err(Refusal::NothingDrawn);
    }
    movie.replace_shapes(&bodies).ok_or(Refusal::Unreadable)
}

/// The end of the package name the icon classes of a look are copied under: `None` for the title's own pictures.
pub(crate) fn alternate_suffix(look: Option<Keys>) -> &'static [u8; SUFFIX] {
    const SUFFIXES: [&[u8; SUFFIX]; Keys::ALL.len()] = [b"wmk0", b"wmk1", b"wmk2", b"wmk3"];
    look.map_or(b"wmox", |keys| SUFFIXES[keys.index()])
}

/// The looks in the order of [`LOOK_MARKERS`].
pub(crate) const LOOKS: [Option<Keys>; Keys::ALL.len() + 1] =
    [None, Some(Keys::ALL[0]), Some(Keys::ALL[1]), Some(Keys::ALL[2]), Some(Keys::ALL[3])];

/// A look's place in [`LOOKS`].
pub(crate) fn look_index(look: Option<Keys>) -> usize {
    look.map_or(0, |keys| 1 + keys.index())
}

/// The end of the package name of the live icon classes, which show every
/// look and keep showing the one picked now.
pub(crate) const LIVE_SUFFIX: &[u8; SUFFIX] = b"wmlv";

/// The class a live icon looks up each frame; the lookup hook answers it
/// with the marker of the look picked now ([`LOOK_MARKERS`]).
pub(crate) const LOOK_PROBE: &[u8] = b"wm_look.Current";

/// One empty class per look of [`LOOKS`], for the probe to answer with.
pub(crate) const LOOK_MARKERS: [&[u8]; LOOKS.len()] =
    [b"wm_look.L0", b"wm_look.L1", b"wm_look.L2", b"wm_look.L3", b"wm_look.L4"];

/// The base of the live icon classes.
const LIVE_BASE: &[u8] = b"wm_live.LiveIcon";

/// The icon numbers of one look that a movie made by [`with_alternates`]
/// exports, as bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Exported {
    pub(crate) look: Option<Keys>,
    pub(crate) numbers: u64,
}

/// Defines the live icon classes in `abc`: the markers, the base, and for
/// each number of `numbers` a live class whose instances hold an instance
/// of that icon in each look (`classes`: the class of each look of
/// [`LOOKS`]) and show the one whose marker the probe answers with, frame
/// by frame.
fn live_classes(
    abc: &mut Abc,
    table: &Table,
    numbers: &[(u32, [Vec<u8>; LOOKS.len()])],
    aliases: &[(u32, Vec<u8>)],
) -> Option<()> {
    let object = abc.ancestry(&SPRITE_ASSET_ANCESTRY[..1]);
    let sprite = abc.ancestry(&SPRITE_ASSET_ANCESTRY[..6]);
    let markers: Vec<u32> = LOOK_MARKERS
        .iter()
        .map(|marker| abc.class_name(marker))
        .collect::<Option<_>>()?;
    for &marker in &markers {
        let constructor = Body {
            parameters: 0,
            max_stack: 1,
            locals: 1,
            code: Code::new().getlocal(0).pushscope().getlocal(0).constructsuper(0).returnvoid(),
        };
        abc.class(marker, &object, constructor, &[], Vec::new())?;
    }
    let base = abc.class_name(LIVE_BASE)?;
    let slots = std::array::from_fn::<_, { LOOKS.len() }, _>(|i| {
        abc.qname(b"", format!("wmLook{i}").as_bytes())
    });
    let frame = abc.qname(b"", b"wmFrame");
    let add_child = abc.qname(b"", b"addChild");
    let remove_children = abc.qname(b"", b"removeChildren");
    let add_listener = abc.qname(b"", b"addEventListener");
    let enter_frame = abc.string(b"enterFrame");
    let domain = abc.qname(b"flash.system", b"ApplicationDomain");
    let current_domain = abc.qname(b"", b"currentDomain");
    let get_definition = abc.qname(b"", b"getDefinition");
    let probe = abc.string(LOOK_PROBE);
    let visible = abc.qname(b"", b"visible");

    // constructor(one instance of each look): added as
    // children; the frame handler run now and on every frame (a weak
    // listener, so the icon is not kept alive by it).
    let mut code = Code::new()
        .getlocal(0)
        .pushscope()
        .getlocal(0)
        .constructsuper(0)
        // Asset-linkage instances start with the original timeline's
        // pictures. Keep those pictures as a fallback for consumers that
        // do not execute AS3, but replace them before adding live children.
        .getlocal(0)
        .callpropvoid(remove_children, 0);
    for (index, &slot) in slots.iter().enumerate() {
        code = code.getlocal(0).getlocal(index as u8 + 1).construct(0).setproperty(slot);
    }
    for &slot in &slots {
        code = code.getlocal(0).getlocal(0).getproperty(slot).callpropvoid(add_child, 1);
    }
    code = code
        .getlocal(0)
        .pushstring(enter_frame)
        .getlocal(0)
        .getproperty(frame)
        .pushfalse()
        .pushbyte(0)
        .pushtrue()
        .callpropvoid(add_listener, 5)
        .getlocal(0)
        .pushnull()
        .callpropvoid(frame, 1)
        .returnvoid();
    let constructor = Body {
        parameters: LOOKS.len() as u32,
        max_stack: 8,
        locals: LOOKS.len() as u32 + 1,
        code,
    };
    // wmFrame(event): the look picked now is the marker the probe gives;
    // each look's instance is visible when it is that look's, the Xbox one
    // also when the probe gives no alternate marker.
    let mut code = Code::new()
        .getlocal(0)
        .pushscope()
        .getlex(domain)
        .getproperty(current_domain)
        .pushstring(probe)
        .callproperty(get_definition, 1)
        .setlocal(2);
    for look in 1..LOOKS.len() {
        code = code
            .getlocal(0)
            .getproperty(slots[look])
            .getlocal(2)
            .getlex(markers[look])
            .strictequals()
            .setproperty(visible);
    }
    code = code.getlocal(0).getproperty(slots[0]).pushtrue();
    for &marker in &markers[1..] {
        code = code.getlocal(2).getlex(marker).strictequals().not().bitand();
    }
    code = code.convert_b().setproperty(visible).returnvoid();
    let on_frame = Body {
        parameters: 1,
        max_stack: 6,
        locals: 3,
        code,
    };
    abc.class(base, &sprite, constructor, &slots, vec![(frame, on_frame)])?;

    let mut live_ancestry = sprite;
    live_ancestry.push(base);
    for (number, classes) in numbers {
        let live_name = table.icon_class(LIVE_SUFFIX, *number);
        for full in std::iter::once(live_name.as_slice()).chain(
            aliases
                .iter()
                .filter(|(n, _)| n == number)
                .map(|(_, name)| name.as_slice()),
        ) {
            let name = abc.class_name(full)?;
            let mut code = Code::new().getlocal(0).pushscope().getlocal(0);
            for class in classes {
                let class = abc.class_name(class)?;
                code = code.getlex(class);
            }
            code = code.constructsuper(LOOKS.len() as u32).returnvoid();
            let constructor = Body {
                parameters: 0,
                max_stack: LOOKS.len() as u32 + 1,
                locals: 1,
                code,
            };
            abc.class(name, &live_ancestry, constructor, &[], Vec::new())?;
        }
    }
    Some(())
}

/// `base` (an icon movie, as the title's or redrawn) with a copy of each
/// icon of every movie of `looks` (the title's icon movie and its redrawn
/// copies) exported again under that look's [`alternate_suffix`], and a
/// live class for each icon ([`LIVE_SUFFIX`]) that shows the look picked
/// now, frame by frame. An icon is copied when it is one still frame of
/// shapes of its own; which were is returned, per look.
pub(crate) fn with_alternates(
    base: &[u8],
    looks: &[(Option<Keys>, &[u8])],
    link_originals: bool,
) -> Result<(Vec<u8>, Vec<Exported>), Refusal> {
    let table = table().ok_or(Refusal::NotIconMovie)?;
    let movie = Movie::parse(base).ok_or(Refusal::NotIconMovie)?;
    let read: Vec<(Option<Keys>, Icons)> = looks
        .iter()
        .map(|&(look, bytes)| Ok((look, read_icons(bytes)?)))
        .collect::<Result<_, Refusal>>()?;
    let mut copies = Vec::new();
    let mut exported = Vec::with_capacity(read.len());
    for (look, icons) in &read {
        let mut sprites: HashMap<u32, u16> = HashMap::new();
        for (sprite, name) in icons.movie.classes().ok_or(Refusal::Unreadable)? {
            if let Some(number) = name.strip_prefix(table.class.as_slice()).and_then(|_| icon_number(name)) {
                sprites.entry(number).or_insert(sprite);
            }
        }
        let mut numbers = 0u64;
        for &(number, _) in &icons.icons {
            let Some(&sprite) = sprites.get(&number) else {
                continue;
            };
            if number >= u64::BITS {
                continue;
            }
            let class = table.icon_class(alternate_suffix(*look), number);
            copies.push(gfx::SpriteCopy { from: &icons.movie, sprite, class });
            numbers |= 1 << number;
        }
        exported.push(Exported { look: *look, numbers });
    }
    if copies.is_empty() {
        return Err(Refusal::NothingDrawn);
    }
    let mut abc = Abc::new();
    for copy in &copies {
        abc.sprite_asset(&copy.class).ok_or(Refusal::Unreadable)?;
    }
    // A live class for each icon some look has; a look without it shows the
    // first look that has it.
    let any = exported.iter().fold(0, |all, look| all | look.numbers);
    let live: Vec<(u32, [Vec<u8>; LOOKS.len()])> = (0..u64::BITS)
        .filter(|number| any & (1 << number) != 0)
        .map(|number| {
            let first = exported
                .iter()
                .find(|look| look.numbers & (1 << number) != 0)
                .and_then(|look| look.look);
            let class = |wanted: Option<Keys>| {
                let has = exported
                    .iter()
                    .any(|look| look.look == wanted && look.numbers & (1 << number) != 0);
                table.icon_class(alternate_suffix(if has { wanted } else { first }), number)
            };
            (number, LOOKS.map(class))
        })
        .collect();
    let aliases: Vec<(u32, Vec<u8>)> = if link_originals {
        movie
            .classes()
            .ok_or(Refusal::Unreadable)?
            .into_iter()
            .filter_map(|(_, name)| {
                name.strip_prefix(table.class.as_slice())?;
                let number = icon_number(name).filter(|&n| n < u64::BITS && any & (1 << n) != 0)?;
                Some((number, name.to_vec()))
            })
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    } else {
        Vec::new()
    };
    live_classes(&mut abc, table, &live, &aliases).ok_or(Refusal::Unreadable)?;
    let abc = abc.do_abc().ok_or(Refusal::Unreadable)?;
    let names: Vec<&[u8]> = aliases.iter().map(|(_, name)| name.as_slice()).collect();
    let combined = movie
        .with_sprite_copies(&copies, &abc, &names)
        .ok_or(Refusal::Unreadable)?;
    Ok((combined, exported))
}

/// Hand-built movies for the tests of this module and of [`hook`].
#[cfg(test)]
pub(crate) mod fixtures {
    use super::{PadControl, Point, Table, WHITE, cap_in_box, gfx};

    /// A table with a made-up name and made-up numbers.
    pub(crate) fn table() -> Table {
        use PadControl as C;
        const LEFT: [C; 4] = [C::LeftStickUp, C::LeftStickLeft, C::LeftStickDown, C::LeftStickRight];
        const RIGHT: [C; 4] = [C::RightStickUp, C::RightStickLeft, C::RightStickDown, C::RightStickRight];
        const ONE: [C; 24] = [
            C::Menu, C::View, C::A, C::B, C::X, C::Y, C::Up, C::Down, C::Left, C::Right, C::LeftShoulder, C::RightShoulder,
            C::LeftStick, C::RightStick, C::LeftTrigger, C::RightTrigger, C::LeftStickUp, C::LeftStickDown, C::LeftStickLeft,
            C::LeftStickRight, C::RightStickUp, C::RightStickDown, C::RightStickLeft, C::RightStickRight,
        ];
        let more: [&[C]; 8] = [
            &[C::Up, C::Down, C::Left, C::Right],
            &[C::Up, C::Down],
            &[C::Left, C::Right],
            &LEFT,
            &[C::LeftStickUp, C::LeftStickDown],
            &RIGHT,
            &[C::RightStickUp, C::RightStickDown],
            &[C::RightStickLeft, C::RightStickRight],
        ];
        let icons = ONE.iter().map(std::slice::from_ref).chain(more).zip(1..).map(|(controls, n)| (n, controls.to_vec()));
        Table::new("made_up.symbols.Any_Picture_", icons.collect()).unwrap()
    }

    /// The made-up number of the icon of `controls`.
    pub(crate) fn number(controls: &[PadControl]) -> u32 {
        table().icons.iter().find(|(_, c)| c == controls).unwrap().0
    }

    /// The first of the shapes [`known_icons`] gives the icon of `controls`.
    pub(crate) fn first_shape(controls: &[PadControl]) -> u16 {
        100 * number(controls) as u16
    }

    /// [`known_icons`] with shapes that can be read, as the title's can.
    pub(crate) fn title_like() -> Vec<u8> {
        let plain = icon_movie(&known_icons());
        let bodies: Vec<_> = known_icons()
            .iter()
            .flat_map(|(_, shapes)| shapes)
            .map(|&id| gfx::shape(id, WHITE, &[cap_in_box([200.0, 200.0, 1080.0, 1080.0])]).unwrap())
            .collect();
        gfx::Movie::parse(&plain).unwrap().replace_shapes(&bodies).unwrap()
    }

    pub(crate) const NOTHING: Point = Point { x: 0, y: 0 };

    pub(crate) const END: u16 = 0;
    pub(crate) const SHOW_FRAME: u16 = 1;
    pub(crate) const PLACE_OBJECT_2: u16 = 26;
    pub(crate) const DEFINE_SHAPE_3: u16 = 32;
    pub(crate) const DEFINE_SPRITE: u16 = 39;
    pub(crate) const PLACE_OBJECT_3: u16 = 70;
    pub(crate) const SYMBOL_CLASS: u16 = 76;

    /// The first sprite id the fixtures give.
    pub(crate) const FIRST_SPRITE: u16 = 60_000;

    pub(crate) fn tag(code: u16, body: &[u8]) -> Vec<u8> {
        let mut bytes = ((code << 6) | 0x3F).to_le_bytes().to_vec();
        bytes.extend(u32::try_from(body.len()).unwrap().to_le_bytes());
        bytes.extend(body);
        bytes
    }

    /// A placement of `shape` at `depth`, with a matrix.
    pub(crate) fn place(depth: u16, shape: u16) -> Vec<u8> {
        let mut body = vec![0b110];
        body.extend(depth.to_le_bytes());
        body.extend(shape.to_le_bytes());
        tag(PLACE_OBJECT_2, &body)
    }

    /// A placement of `shape` at `depth` as a mask over deeper ones.
    pub(crate) fn mask(depth: u16, shape: u16) -> Vec<u8> {
        let mut body = vec![0x46];
        body.extend(depth.to_le_bytes());
        body.extend(shape.to_le_bytes());
        tag(PLACE_OBJECT_2, &body)
    }

    /// The body a hand-built movie gives the shape `id`.
    pub(crate) fn picture(id: u16) -> Vec<u8> {
        [id.to_le_bytes(), [0xAB, 0xCD]].concat()
    }

    /// A movie of `shapes`, then sprites of their own tags, then a class
    /// table naming characters.
    pub(crate) fn movie(
        shapes: &[u16],
        sprites: &[(u16, Vec<Vec<u8>>)],
        classes: &[(u16, String)],
    ) -> Vec<u8> {
        let mut bytes = b"GFX\x0b\0\0\0\0\0\0\x1e\x01\0".to_vec();
        for &shape in shapes {
            bytes.extend(tag(DEFINE_SHAPE_3, &picture(shape)));
        }
        for (id, own) in sprites {
            let mut body = [id.to_le_bytes(), [0, 0]].concat();
            body.extend(own.concat());
            body.extend(tag(END, &[]));
            bytes.extend(tag(DEFINE_SPRITE, &body));
        }
        let mut table = u16::try_from(classes.len()).unwrap().to_le_bytes().to_vec();
        for (id, name) in classes {
            table.extend(id.to_le_bytes());
            table.extend(name.bytes());
            table.push(0);
        }
        bytes.extend(tag(SYMBOL_CLASS, &table));
        bytes.extend(tag(END, &[]));
        let len = u32::try_from(bytes.len()).unwrap().to_le_bytes();
        bytes[4..8].copy_from_slice(&len);
        bytes
    }

    /// Every known icon with three shapes of its own, placed back to
    /// front: 100 times its number, and the two after it.
    pub(crate) fn known_icons() -> Vec<(u32, Vec<u16>)> {
        table()
            .icons
            .iter()
            .map(|&(number, _)| {
                let first = 100 * u16::try_from(number).unwrap();
                (number, vec![first, first + 1, first + 2])
            })
            .collect()
    }

    /// The parts of a movie, for a test to change before it is built.
    pub(crate) struct Parts {
        pub(crate) shapes: Vec<u16>,
        pub(crate) sprites: Vec<(u16, Vec<Vec<u8>>)>,
        pub(crate) classes: Vec<(u16, String)>,
    }

    impl Parts {
        pub(crate) fn movie(&self) -> Vec<u8> {
            movie(&self.shapes, &self.sprites, &self.classes)
        }
    }

    /// The parts of a movie of `icons`, each a sprite placing its shapes at
    /// depths 1, 2 and so on, with a class named for its number.
    pub(crate) fn parts(icons: &[(u32, Vec<u16>)]) -> Parts {
        let mut shapes: Vec<u16> = icons
            .iter()
            .flat_map(|(_, shapes)| shapes.clone())
            .collect();
        shapes.sort_unstable();
        shapes.dedup();
        let sprite = |index: usize| FIRST_SPRITE + u16::try_from(index).unwrap();
        let sprites = icons
            .iter()
            .enumerate()
            .map(|(index, (_, shapes))| {
                let placed = (1..).zip(shapes).map(|(depth, &shape)| place(depth, shape));
                (sprite(index), placed.collect())
            })
            .collect();
        let classes = icons
            .iter()
            .enumerate()
            .map(|(index, (number, _))| (sprite(index), format!("made_up.symbols.Any_Picture_{number}")))
            .collect();
        Parts {
            shapes,
            sprites,
            classes,
        }
    }

    pub(crate) fn icon_movie(icons: &[(u32, Vec<u16>)]) -> Vec<u8> {
        parts(icons).movie()
    }
}


#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::PadControl as C;
    use super::fixtures::{table, *};
    use super::mouse_icons::ACCENT_PINK;
    use super::*;

    /// Three keys of one letter, a word, a sign, the mouse's buttons and its movement; the left stick steers only.
    fn bound() -> PromptKeys {
        let mut keys: PromptKeys = [C::Menu, C::View, C::B, C::X, C::Y, C::LeftShoulder, C::LeftStick, C::LeftStickLeft, C::LeftStickRight]
            .iter()
            .zip(b'A'..)
            .map(|(&control, letter)| (control, vec![letter]))
            .collect();
        keys.extend([(C::A, vec![0x20]), (C::RightShoulder, vec![0xFF, 0x0D])]);
        keys.extend([C::Up, C::Down, C::Left, C::Right].iter().zip([0x26, 0x28, 0x25, 0x27]).map(|(&c, vk)| (c, vec![vk])));
        keys.extend([(C::RightTrigger, vec![1]), (C::LeftTrigger, vec![2]), (C::RightStick, vec![4])]);
        keys.extend([C::RightStickUp, C::RightStickDown, C::RightStickLeft, C::RightStickRight].map(|c| (c, Vec::new())));
        keys
    }

    /// A square half an em wide on the baseline, clockwise with y up.
    fn square(_: char) -> Option<Glyph> {
        let corners = [[0.0, 0.5], [0.5, 0.5], [0.5, 0.0], [0.0, 0.0]];
        Some(Glyph { contours: vec![Contour { start: [0.0, 0.0], edges: corners.map(Edge::Line).to_vec() }], advance_ems: 0.6 })
    }

    fn drawn(movie: &[u8]) -> Result<Vec<u8>, Refusal> {
        key_caps(movie, &bound(), &square)
    }

    /// Whether the shapes of the icon of `controls` are as they were in `movie`.
    fn kept(before: &[u8], after: &[u8], controls: &[PadControl]) -> bool {
        let (before, after) = (Movie::parse(before).unwrap(), Movie::parse(after).unwrap());
        let first = first_shape(controls);
        (first..first + 3).all(|id| before.shape_look(id) == after.shape_look(id))
    }

    /// The colours of the three shapes of the icon of `controls`, back to front; none for an empty one.
    fn colours(movie: &[u8], controls: &[PadControl]) -> [Option<[u8; 4]>; 3] {
        let movie = Movie::parse(movie).unwrap();
        let first = first_shape(controls);
        [0, 1, 2].map(|i| {
            let look = movie.shape_look(first + i).unwrap();
            assert!(look.low.x >= -200 && look.high.x <= CELL_TWIPS + 200 && look.low.y >= 0 && look.high.y <= CELL_TWIPS, "{look:?}");
            look.rgba.filter(|_| (look.low, look.high) != (NOTHING, NOTHING))
        })
    }

    #[test]
    fn a_key_is_a_white_cap_under_a_black_name() {
        let own = title_like();
        let movie = drawn(&own).unwrap();
        for control in [C::Menu, C::A, C::RightShoulder, C::Up, C::LeftStick, C::LeftStickLeft] {
            assert_eq!(colours(&movie, &[control]), [Some(WHITE), Some(BLACK), None], "{control:?}");
        }
        // Nothing but shapes was changed.
        let (old, new) = (Movie::parse(&own).unwrap(), Movie::parse(&movie).unwrap());
        assert_eq!(old.classes().unwrap(), new.classes().unwrap());
        assert_eq!(old.shape_counts(), new.shape_counts());
        assert_eq!(movie[4..8], (movie.len() as u32).to_le_bytes());
    }

    #[test]
    fn the_mouse_is_a_picture_and_no_word() {
        let movie = drawn(&title_like()).unwrap();
        for controls in [&[C::RightTrigger][..], &[C::LeftTrigger], &[C::RightStick], &[C::RightStickUp], &[C::RightStickLeft, C::RightStickRight],
            &[C::RightStickUp, C::RightStickLeft, C::RightStickDown, C::RightStickRight]]
        {
            assert_eq!(colours(&movie, controls)[2], Some(ACCENT_PINK), "{controls:?}");
        }
    }

    #[test]
    fn several_controls_are_several_keys() {
        let movie = drawn(&title_like()).unwrap();
        for controls in [&[C::Up, C::Down][..], &[C::Left, C::Right], &[C::Up, C::Down, C::Left, C::Right]] {
            assert_eq!(colours(&movie, controls), [Some(WHITE), Some(BLACK), None], "{controls:?}");
        }
        let at = |control| resolve_slot(&bound(), control).unwrap();
        let slots = |controls: &[PadControl]| multi_layout_for(&bound(), controls);
        assert_eq!(slots(&[C::Up, C::Down]), Some(MultiLayout::Vertical2([at(C::Up), at(C::Down)])));
        let pad = [C::Up, C::Down, C::Left, C::Right];
        assert_eq!(slots(&pad), Some(MultiLayout::FourWay { up: at(C::Up), left: at(C::Left), down: at(C::Down), right: at(C::Right) }));
    }

    #[test]
    fn a_stick_that_only_steers_is_two_keys_and_its_other_ways_keep_their_picture() {
        let stick = [C::LeftStickUp, C::LeftStickLeft, C::LeftStickDown, C::LeftStickRight];
        let keys = |control| resolve_slot(&bound(), control).unwrap();
        assert_eq!(
            multi_layout_for(&bound(), &stick),
            Some(MultiLayout::Horizontal2([keys(C::LeftStickLeft), keys(C::LeftStickRight)]))
        );
        let own = title_like();
        let movie = drawn(&own).unwrap();
        assert!(!kept(&own, &movie, &stick));
        for controls in [&[C::LeftStickUp][..], &[C::LeftStickDown], &[C::LeftStickUp, C::LeftStickDown]] {
            assert!(kept(&own, &movie, controls), "{controls:?}");
        }
    }

    #[test]
    fn a_name_without_a_glyph_keeps_the_picture_and_each_is_asked_for_once() {
        let own = title_like();
        let movie = key_caps(&own, &bound(), &|c| if c == 'p' { None } else { square(c) }).unwrap();
        assert!(kept(&own, &movie, &[C::A]), "Space");
        assert!(!kept(&own, &movie, &[C::Menu]));
        let asked = Cell::new(0);
        key_caps(&own, &bound(), &|c| {
            asked.set(asked.get() + 1);
            square(c)
        })
        .unwrap();
        // A to I, "Space", Enter and four arrows.
        assert_eq!(asked.get(), 9 + 5 + 1 + 4);
        let only_keys: PromptKeys = vec![(C::A, vec![b'A'])];
        assert_eq!(key_caps(&own, &only_keys, &|_| None), Err(Refusal::NothingDrawn));
        assert_eq!(key_caps(&own, &[], &square), Err(Refusal::NothingDrawn));
    }

    #[test]
    fn a_word_gets_more_room_than_a_letter_and_stays_in_the_cap() {
        let glyphs: HashMap<char, Glyph> = "SpaceQ".chars().filter_map(|c| Some((c, square(c)?))).collect();
        let wide = |text| {
            let points: Vec<Point> = label(text, &glyphs).unwrap().iter().flat_map(Contour::points).collect();
            (points.iter().map(|p| p.x).min().unwrap(), points.iter().map(|p| p.x).max().unwrap())
        };
        assert_eq!(wide("Space"), (WORD_MARGIN_TWIPS, CELL_TWIPS - WORD_MARGIN_TWIPS));
        let (low, high) = wide("Q");
        assert!(low >= LABEL_MARGIN_TWIPS && high <= CELL_TWIPS - LABEL_MARGIN_TWIPS);
        assert_eq!(low + high, CELL_TWIPS, "in the middle");
        assert_eq!(label("Quit", &glyphs), None);
    }

    #[test]
    fn another_movie_is_left_alone() {
        assert_eq!(drawn(b"GFX"), Err(Refusal::NotIconMovie));
        // Too few icons, icons of one shape only, and a face button that is not there.
        let mut few = known_icons();
        few.truncate(FEWEST_ICONS - 1);
        assert_eq!(drawn(&icon_movie(&few)), Err(Refusal::NotIconMovie));
        let flat: Vec<_> = known_icons().into_iter().map(|(n, shapes)| (n, shapes[..1].to_vec())).collect();
        assert_eq!(drawn(&icon_movie(&flat)), Err(Refusal::NotIconMovie));
        let mut faceless = known_icons();
        faceless.retain(|(n, _)| *n != number(&[C::Y]));
        assert_eq!(drawn(&icon_movie(&faceless)), Err(Refusal::NotIconMovie));
        // One with a button, or with a placement that cannot be read.
        let movie = icon_movie(&known_icons());
        let mut button = [&movie[..13], &tag(34, &[1, 0, 0, 0, 0, 0]), &movie[13..]].concat();
        let len = (button.len() as u32).to_le_bytes();
        button[4..8].copy_from_slice(&len);
        assert_eq!(drawn(&button), Err(Refusal::Unreadable));
        let mut parts = parts(&known_icons());
        parts.sprites.push((7, vec![tag(PLACE_OBJECT_3, &[0, 0, 1, 0])]));
        assert_eq!(drawn(&parts.movie()), Err(Refusal::Unreadable));
    }

    /// Icons that are not a still picture of shapes of their own keep it. The first icon is the menu button's.
    #[test]
    fn an_icon_that_cannot_be_drawn_safely_keeps_its_picture() {
        let first = first_shape(&[C::Menu]);
        type Change = fn(&mut Parts, u16);
        let changes: [Change; 4] = [
            |p, first| p.sprites.push((7, vec![place(1, first)])),
            |p, first| p.sprites[0].1[2] = mask(3, first + 2),
            |p, _| p.sprites[0].1.insert(2, tag(SHOW_FRAME, &[])),
            |p, first| p.shapes.retain(|&shape| shape != first + 1),
        ];
        for (i, change) in changes.iter().enumerate() {
            let mut parts = parts(&known_icons());
            change(&mut parts, first);
            let movie = drawn(&parts.movie()).unwrap();
            let picture_there = movie.windows(4).any(|w| w == picture(first));
            assert!(picture_there, "change {i}: the shape was drawn anew");
            let other = first_shape(&[C::B]);
            assert!(!movie.windows(4).any(|w| w == picture(other)), "change {i}: another icon was not drawn");
        }
    }

    #[test]
    fn a_table_that_cannot_be_right_is_refused() {
        let good = table();
        let icons = || good.icons.clone();
        assert!(Table::new("made_up.symbols.Any_Picture_", icons()).is_ok());
        for class in ["made_up.symbols.Any_Picture", "Any_Picture_", "ab.symbols.Any_Picture_", ""] {
            assert!(Table::new(class, icons()).is_err(), "{class}");
        }
        let with = |change: fn(&mut Vec<(u32, Vec<PadControl>)>)| {
            let mut icons = icons();
            change(&mut icons);
            Table::new("made_up.symbols.Any_Picture_", icons)
        };
        assert!(with(|i| i[1].0 = i[0].0).is_err());
        assert!(with(|i| i[1].0 = 64).is_err());
        assert!(with(|i| i[1].1.clear()).is_err());
        assert!(with(|i| i.truncate(FEWEST_ICONS - 1)).is_err());
        assert_eq!(good.icon_class(b"wmlv", 7), b"madwmlv.symbols.Any_Picture_7");
        assert_eq!(PadControl::from_name("LeftStickUp"), Some(C::LeftStickUp));
        assert_eq!(PadControl::from_name("leftstickup"), None);
    }

    #[test]
    fn a_class_name_gives_the_number_after_its_last_underscore() {
        for (name, number) in [("icon_12", Some(12)), ("a_b_7", Some(7)), ("7", None), ("icon_", None), ("icon_1a", None), ("icon_99999999999", None)] {
            assert_eq!(icon_number(name.as_bytes()), number, "{name}");
        }
    }

    #[test]
    fn the_served_movie_has_every_look_under_classes_of_its_own() {
        let own = title_like();
        let keys = drawn(&own).unwrap();
        let looks: Vec<(Option<Keys>, &[u8])> = LOOKS.iter().map(|&look| (look, if look.is_none() { &own[..] } else { &keys })).collect();
        let (combined, exported) = with_alternates(&own, &looks, false).unwrap();
        let movie = Movie::parse(&combined).expect("a whole movie, its length in its header");
        let (classes, sprites, counts) = (movie.classes().unwrap(), movie.sprites().unwrap(), movie.shape_counts());
        assert_eq!(exported.iter().map(|look| look.look).collect::<Vec<_>>(), LOOKS);
        for look in &exported {
            assert_eq!(look.numbers.count_ones() as usize, table().icons.len());
            for (number, _) in &table().icons {
                let name = table().icon_class(alternate_suffix(look.look), *number);
                let (sprite, _) = classes.iter().find(|(_, class)| *class == name.as_slice()).unwrap();
                // A sprite of its own, placing shapes of its own.
                for placement in &sprites.iter().find(|s| s.id == *sprite).unwrap().placements {
                    if let Change::Place(shape) = placement.change {
                        assert_eq!(counts.get(&shape), Some(&1), "{name:?}");
                    }
                }
            }
        }
        // The title's own classes are kept.
        for class in Movie::parse(&own).unwrap().classes().unwrap() {
            assert!(classes.contains(&class));
        }
        let mut names: Vec<_> = LOOKS.iter().map(|&look| *alternate_suffix(look)).collect();
        names.push(*LIVE_SUFFIX);
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), LOOKS.len() + 1);
    }

    #[test]
    fn the_titles_own_classes_become_live_ones_over_its_own_pictures() {
        let a = number(&[C::A]);
        let mut own = title_like();
        let mut original = Abc::new();
        original.sprite_asset(&[table().class.as_slice(), a.to_string().as_bytes()].concat()).unwrap();
        // A definition of the class, as the title's movie has it.
        own.truncate(own.len() - tag(END, &[]).len());
        own.extend(tag(82, &original.do_abc().unwrap()));
        own.extend(tag(END, &[]));
        let len = (own.len() as u32).to_le_bytes();
        own[4..8].copy_from_slice(&len);
        let keys = drawn(&own).unwrap();
        let (combined, _) = with_alternates(&own, &[(None, &own), (Some(Keys::ALL[0]), &keys)], true).unwrap();
        let has = |word: &[u8]| combined.windows(word.len()).any(|w| w == word);
        assert!(has(format!("WmStored_Any_Picture_{a}").as_bytes()), "the old definition is moved aside");
        for word in ["madwmlv.symbols", "removeChildren", "enterFrame", "wm_look.Current", "wmLook4"] {
            assert!(has(word.as_bytes()), "{word}");
        }
        assert!(kept(&own, &combined, &[C::A]), "who does not run its classes sees the title's own pictures");
    }
}
