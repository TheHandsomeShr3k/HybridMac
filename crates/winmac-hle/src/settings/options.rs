//! The layer's own options the settings file and the menu over the game
//! offer (`crate::settings`): the native Metal backend's picture options
//! and the mouse. Each left at default is as its environment variable
//! says, which the launcher sets (`WINMAC_FIDELITYFX_METALFX`,
//! `WINMAC_METAL_PRESENT_FILTER`, `WINMAC_METAL_FPS_OVERLAY`,
//! `WINMAC_MOUSE_SENS`). None of them is a setting of the title's.
//!
//! Frame generation is not among them: this fork shows only pictures the
//! title drew. Its switches (`WINMAC_METALFX_FG`,
//! `WINMAC_METALFX_FG_CLEAN`) stay for tests, and are off.

/// What an option sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Which scaler answers the title's FidelityFX upscaler on the native
    /// Metal backend (`crate::modules::fidelityfx`): 0 MetalFX temporal,
    /// 1 MetalFX spatial, 2 bilinear.
    Upscaler,
    /// How the title's output is scaled to the window (`winmac_gpu::live`):
    /// 0 nearest, 1 linear, 2 MetalFX spatial.
    PresentFilter,
    /// The frame-rate counter in the window's corner (`winmac_gpu::live`):
    /// 0 off, 1 on.
    FrameCounter,
    /// One of the mouse controls (`crate::modules::gameinput`, its
    /// `controls`; the Controls page).
    Control(Control),
}

/// The controls the Controls page sets (`crate::modules::gameinput`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// The mouse look's speed (`WINMAC_MOUSE_SENS`).
    MouseSpeed,
}

/// When a changed value takes effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// While the title runs.
    Now,
}

/// The page of the menu and the section of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// The native Metal backend's picture options.
    Picture,
    /// The mouse.
    Controls,
}

/// One value offered: its text in the file and the menu, and the number
/// stored (as its [`Target`] says).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choice {
    pub text: &'static str,
    pub value: f64,
}

/// One option of the file and the menu.
#[derive(Debug, Clone, Copy)]
pub struct Setting {
    /// The file's key.
    pub key: &'static str,
    pub page: Page,
    pub label: &'static str,
    /// What it does, in one line.
    pub about: &'static str,
    pub target: Target,
    pub choices: &'static [Choice],
    pub when: When,
}

const fn c(text: &'static str, value: f64) -> Choice {
    Choice { text, value }
}

const SWITCH: &[Choice] = &[c("off", 0.0), c("on", 1.0)];

/// Every option, in the file's and the menu's order.
pub const SETTINGS: &[Setting] = &[
    Setting {
        key: "upscaler",
        page: Page::Picture,
        label: "Upscaler (MetalFX)",
        about: "What stands in for the title's FidelityFX upscaler: MetalFX temporal (sharpest), MetalFX spatial, or bilinear.",
        target: Target::Upscaler,
        choices: &[c("temporal", 0.0), c("spatial", 1.0), c("bilinear", 2.0)],
        when: When::Now,
    },
    Setting {
        key: "present_filter",
        page: Page::Picture,
        label: "Window scaling",
        about: "How the title's picture is scaled to the window: nearest texel, linear, or MetalFX spatial (only where the window is larger than the picture).",
        target: Target::PresentFilter,
        choices: &[c("nearest", 0.0), c("linear", 1.0), c("metalfx", 2.0)],
        when: When::Now,
    },
    Setting {
        key: "frame_counter",
        page: Page::Picture,
        label: "Frame-rate counter",
        about: "The counter in the window's top left corner, all of it: the frame rate and frame time, the Mac's CPU and the program's memory, and while shaders are being made, how many are left and done.",
        target: Target::FrameCounter,
        choices: SWITCH,
        when: When::Now,
    },
    Setting {
        key: "mouse_speed",
        page: Page::Controls,
        label: "Mouse look speed",
        about: "How fast the camera turns with the mouse or the trackpad. Default 1x (WINMAC_MOUSE_SENS).",
        target: Target::Control(Control::MouseSpeed),
        choices: &[c("0.5x", 0.5), c("0.75x", 0.75), c("1x", 1.0), c("1.25x", 1.25), c("1.5x", 1.5), c("2x", 2.0), c("3x", 3.0)],
        when: When::Now,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Nobody is offered made-up frames, not even by a later merge with
    /// the original, whose menu has them.
    #[test]
    fn the_menu_offers_no_frame_generation() {
        for s in SETTINGS {
            for text in [s.key, s.label, s.about] {
                let text = text.to_ascii_lowercase().replace('_', " ");
                assert!(!text.contains("frame gen") && !text.contains("interpolation") && !text.contains("fg "), "{}", s.key);
            }
        }
    }
}
