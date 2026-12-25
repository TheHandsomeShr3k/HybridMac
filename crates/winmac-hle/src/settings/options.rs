//! The layer's own options the settings file and the menu over the game
//! offer (`crate::settings`): the native Metal backend's picture options
//! and mouse and keyboard. Each left at default is as its environment variable
//! says, which the launcher sets (`WINMAC_FIDELITYFX_METALFX`,
//! `WINMAC_METALFX_FG`, `WINMAC_METALFX_FG_CLEAN`,
//! `WINMAC_METAL_PRESENT_FILTER`, `WINMAC_METAL_FPS_OVERLAY`,
//! `WINMAC_MOUSE_SENS`). None of them is a setting of the title's.
//!
//! Frame generation is off in this fork until someone turns it on: here,
//! or in the starter, whose choice holds at every start.

/// What an option sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Which scaler answers the title's FidelityFX upscaler on the native
    /// Metal backend (`crate::modules::fidelityfx`): 0 MetalFX temporal,
    /// 1 MetalFX spatial, 2 bilinear.
    Upscaler,
    /// MetalFX frame interpolation at the present (`winmac_gpu::live`):
    /// 0 off, 1 a picture made between every two of the title's.
    FrameGeneration,
    /// Frame interpolation's motion vectors mended (`winmac_gpu::live`):
    /// 0 off, 1 on.
    FrameGenerationClean,
    /// How the title's output is scaled to the window (`winmac_gpu::live`):
    /// 0 nearest, 1 linear, 2 MetalFX spatial.
    PresentFilter,
    /// The frame-rate counter in the window's corner (`winmac_gpu::live`):
    /// 0 off, 1 on.
    FrameCounter,
    /// One of the mouse and keyboard controls (`crate::modules::gameinput`, its
    /// `controls`; the Controls page).
    Control(Control),
}

/// The controls the Controls page sets (`crate::modules::gameinput`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// The mouse look's speed (`WINMAC_MOUSE_SENS`).
    MouseSpeed,
    /// The title's control scheme the PC keyboard layout is for: none "Default", 1 "Classic".
    Scheme,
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
    /// Mouse and keyboard.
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
        key: "frame_generation",
        page: Page::Picture,
        label: "Frame generation",
        about: "One made picture between every two real ones: smoother, not faster. Costs graphics time and a little input delay; fast pans can show streaks.",
        target: Target::FrameGeneration,
        choices: SWITCH,
        when: When::Now,
    },
    Setting {
        key: "frame_generation_cleanup",
        page: Page::Picture,
        label: "FG motion clean-up",
        about: "Only with frame generation: mended motion vectors and the title's real camera, for less flicker around moving things.",
        target: Target::FrameGenerationClean,
        choices: SWITCH,
        when: When::Now,
    },
    Setting {
        key: "present_filter",
        page: Page::Picture,
        label: "Window scaling",
        about: "How a picture smaller than the window is scaled to it: nearest texel, linear, or MetalFX spatial. A larger picture is averaged down, except with frame generation.",
        target: Target::PresentFilter,
        choices: &[c("nearest", 0.0), c("linear", 1.0), c("metalfx", 2.0)],
        when: When::Now,
    },
    Setting {
        key: "frame_counter",
        page: Page::Picture,
        label: "Frame-rate counter",
        about: "The counter in the window's top left corner, all of it: the frame rate and frame time (with frame generation the made pictures next to it, marked FG), the Mac's CPU and the program's memory, and while shaders are being made, how many are left and done.",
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
    Setting {
        key: "control_scheme",
        page: Page::Controls,
        label: "Control scheme in the game",
        about: "Match it to the game's own: Pause, Settings, Control Scheme. If Shift does not run, it does not match.",
        target: Target::Control(Control::Scheme),
        choices: &[c("classic", 1.0)],
        when: When::Now,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The two lines are there, each a plain switch, and the text says
    /// what they cost and promises no higher frame rate.
    #[test]
    fn frame_generation_says_what_it_does_and_costs() {
        let find = |key| SETTINGS.iter().find(|s| s.key == key).unwrap();
        let (fg, clean) = (find("frame_generation"), find("frame_generation_cleanup"));
        assert_eq!((fg.target, clean.target), (Target::FrameGeneration, Target::FrameGenerationClean));
        for s in [fg, clean] {
            assert_eq!(s.choices, SWITCH);
            assert_eq!(s.page, Page::Picture);
        }
        for word in ["not faster", "graphics time", "input delay", "streaks"] {
            assert!(fg.about.contains(word), "{word}");
        }
        for s in SETTINGS {
            let text = s.about.to_ascii_lowercase();
            assert!(!text.contains("twice") && !text.contains("double"), "{}", s.key);
        }
    }
}
