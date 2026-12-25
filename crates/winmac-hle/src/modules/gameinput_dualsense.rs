//! macOS native DualSense integration (`WINMAC_DUALSENSE=1`, default on).
//!
//! Routes a connected Bluetooth/USB DualSense (via `GameController.framework` +
//! `CoreHaptics` + `GCDualSenseAdaptiveTrigger` in `tools/macos/dualsense.m`)
//! directly into GameInput host slot `0` with all 4 rumble motors (`0xF`),
//! silencing Wine XInput slots `1..PADS` to avoid double-input while attached
//! and seamlessly restoring Wine XInput / keyboard+mouse on disconnect.
//!
//! With `WINMAC_NATIVE_PADS=any` a DualShock 4, an Xbox controller and every other one macOS has a gamepad's profile
//! for comes the same way (`gameinput_controller.rs`, `pads_from`).
#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::OnceLock;

use winmac_gpu::MetalPads;

use super::{KeyState, PADS, PadState};

fn enabled_from(value: Option<&str>) -> bool {
    !matches!(
        value.map(|s| s.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no")
    )
}

/// Whether native DualSense polling is enabled (`WINMAC_DUALSENSE`, default ON).
pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let own = enabled_from(std::env::var("WINMAC_DUALSENSE").ok().as_deref());
        // `WINMAC_CONTROLLER=dualsense` and `=xbox` decide it.
        let on = super::controller::native_on(super::controller::choice(), own);
        if !own && !on {
            tracing::info!("WINMAC_DUALSENSE=0: native DualSense disabled");
        }
        on
    })
}

fn parse_rgb_component(s: &str) -> Option<f32> {
    let v: f32 = s.trim().parse().ok()?;
    if !v.is_finite() || v < 0.0 {
        return None;
    }
    Some(if v > 1.0 { (v / 255.0).clamp(0.0, 1.0) } else { v })
}

fn parse_light_from(value: Option<&str>) -> Option<[f32; 3]> {
    let mut parts = value?.split(',');
    let r = parse_rgb_component(parts.next()?)?;
    let g = parse_rgb_component(parts.next()?)?;
    let b = parse_rgb_component(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    Some([r, g, b])
}

fn parse_resist_from(value: Option<&str>) -> Option<[f32; 2]> {
    let raw = value?.trim();
    if raw.is_empty() {
        return None;
    }
    let mut parts = raw.split(',');
    let first: f32 = parts.next()?.trim().parse().ok()?;
    if !first.is_finite() {
        return None;
    }
    let second = match parts.next() {
        Some(s) => {
            let v: f32 = s.trim().parse().ok()?;
            if !v.is_finite() {
                return None;
            }
            v
        }
        None => first,
    };
    if parts.next().is_some() {
        return None;
    }
    Some([first.clamp(0.0, 1.0), second.clamp(0.0, 1.0)])
}

#[cfg(windows)]
fn light_from_env() -> Option<[f32; 3]> {
    static LIGHT: OnceLock<Option<[f32; 3]>> = OnceLock::new();
    *LIGHT.get_or_init(|| parse_light_from(std::env::var("WINMAC_DUALSENSE_LIGHT").ok().as_deref()))
}

#[cfg(windows)]
fn resist_from_env() -> Option<[f32; 2]> {
    static RESIST: OnceLock<Option<[f32; 2]>> = OnceLock::new();
    *RESIST.get_or_init(|| {
        parse_resist_from(std::env::var("WINMAC_DUALSENSE_RESIST").ok().as_deref())
    })
}

/// How `Host::pad(slot)` should answer for a slot.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(dead_code)] // `Native`/`Empty` constructed on Windows host & unit tests
pub(super) enum Route {
    /// Deliver this native DualSense reading directly (bypasses XInput).
    Native(PadState),
    /// Report slot empty so Wine SDL/XInput does not duplicate the DualSense.
    Empty,
    /// Fall back to standard Wine XInput polling.
    Wine,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Sample {
    pub(super) connected: bool,
    pub(super) pad: PadState,
}

/// Native DualSense slot-0 router owned by `Host`.
pub(super) struct NativePad {
    enabled: bool,
    /// Which of the Mac's controllers it takes.
    pads: MetalPads,
    connected: bool,
    latest: PadState,
    configured: bool,
    /// The bridge's snapshot; a test's script in its place.
    #[cfg(windows)]
    pub(super) sample: fn(MetalPads) -> Option<Sample>,
}

/// The bridge's latest snapshot of the controller it reads of these; `None` without the Metal bridge.
#[cfg(windows)]
fn bridge_sample(pads: MetalPads) -> Option<Sample> {
    winmac_gpu::metal_dualsense_poll(pads).map(|s| Sample {
        connected: s.connected,
        pad: PadState {
            buttons: s.buttons,
            left_trigger: s.left_trigger,
            right_trigger: s.right_trigger,
            left_x: s.left_x,
            left_y: s.left_y,
            right_x: s.right_x,
            right_y: s.right_y,
        },
    })
}

impl Default for NativePad {
    fn default() -> Self {
        Self::new(enabled(), super::controller::native_pads())
    }
}

impl NativePad {
    pub(super) fn new(enabled: bool, pads: MetalPads) -> Self {
        Self {
            enabled,
            pads,
            connected: false,
            latest: PadState::default(),
            configured: false,
            #[cfg(windows)]
            sample: bridge_sample,
        }
    }

    /// For any controller macOS has (`WINMAC_PAD_RESCUE`).
    pub(super) fn any() -> Self {
        Self::new(true, MetalPads::AnyWhileAsked)
    }

    /// Updates state from a freshly polled bridge sample (`slot == 0`) and returns
    /// the routing decision for `slot`.
    pub(super) fn route_with_sample(&mut self, slot: usize, sample: Option<Sample>) -> Route {
        if !self.enabled {
            return Route::Wine;
        }
        if slot == 0 {
            match sample {
                Some(s) if s.connected => {
                    if !self.connected {
                        tracing::info!("input: native controller active on slot 0");
                        self.connected = true;
                        self.configured = false;
                    }
                    self.latest = s.pad;
                }
                _ => {
                    if self.connected {
                        tracing::info!("input: native controller disconnected; restoring Wine fallback");
                        self.connected = false;
                        self.latest = PadState::default();
                        self.configured = false;
                    }
                }
            }
        }
        if !self.connected {
            return Route::Wine;
        }
        if slot == 0 {
            Route::Native(self.latest)
        } else {
            Route::Empty
        }
    }

    #[cfg(windows)]
    pub(super) fn poll_slot(&mut self, slot: usize) -> Route {
        if !self.enabled {
            return Route::Wine;
        }
        let sample = if slot == 0 { (self.sample)(self.pads) } else { None };
        let route = self.route_with_sample(slot, sample);
        if slot == 0 && self.connected && !self.configured {
            self.configured = true;
            let light = light_from_env();
            let resist = resist_from_env();
            if light.is_some() || resist.is_some() {
                let _ = winmac_gpu::metal_dualsense_config(light, resist);
            }
        }
        route
    }

    #[cfg(windows)]
    pub(super) fn rumble4(
        &mut self,
        slot: usize,
        low: f32,
        high: f32,
        left_trigger: f32,
        right_trigger: f32,
    ) -> bool {
        if !self.enabled || !self.connected {
            return false;
        }
        if slot == 0 {
            let _ = winmac_gpu::metal_dualsense_rumble(low, high, left_trigger, right_trigger);
        }
        true
    }
}

#[cfg(windows)]
impl Drop for NativePad {
    fn drop(&mut self) {
        if self.enabled {
            winmac_gpu::metal_dualsense_shutdown();
        }
    }
}

/// Per-device post-F10 menu release guard: when closing the settings menu, any
/// device still held (e.g. R2 trigger or Confirm button) is masked back to rest
/// until that specific device is released, without blocking other devices; of
/// the keyboard each key for itself, so that one that hangs blocks no other.
#[derive(Default)]
pub(super) struct MenuRelease {
    was_taken: bool,
    hold_pad: [bool; PADS],
    /// Virtual keys.
    hold_keys: Vec<u8>,
    hold_mouse: bool,
}

impl MenuRelease {
    pub(super) fn filter(
        &mut self,
        taken: bool,
        pads: &mut [Option<PadState>; PADS],
        keys: &mut Vec<KeyState>,
        mouse: &mut PadState,
    ) {
        if taken {
            self.was_taken = true;
            self.hold_pad = [false; PADS];
            self.hold_mouse = false;
            return;
        }
        if self.was_taken {
            self.was_taken = false;
            for (slot, pad) in pads.iter().enumerate() {
                self.hold_pad[slot] = pad.is_some_and(|p| p.pressed());
            }
            self.hold_keys = keys.iter().map(|k| k.virtual_key).collect();
            self.hold_mouse = mouse.pressed();
        }
        for (slot, pad) in pads.iter_mut().enumerate() {
            if self.hold_pad[slot] {
                if pad.is_some_and(|p| p.pressed()) {
                    *pad = Some(PadState::default());
                } else {
                    self.hold_pad[slot] = false;
                }
            }
        }
        self.hold_keys.retain(|&vk| keys.iter().any(|k| k.virtual_key == vk));
        keys.retain(|k| !self.hold_keys.contains(&k.virtual_key));
        if self.hold_mouse {
            if mouse.pressed() {
                *mouse = PadState::default();
            } else {
                self.hold_mouse = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{A, KeyState, PADS, PadState};
    use super::*;

    #[test]
    fn enabled_defaults_on_and_respects_explicit_off() {
        assert!(enabled_from(None));
        assert!(enabled_from(Some("")));
        assert!(enabled_from(Some("1")));
        assert!(enabled_from(Some("on")));
        assert!(!enabled_from(Some("0")));
        assert!(!enabled_from(Some(" OFF ")));
        assert!(!enabled_from(Some("false")));
    }

    #[test]
    fn parses_optional_light_and_resist_env() {
        assert_eq!(parse_light_from(Some("0.2, 0.5, 1.0")), Some([0.2, 0.5, 1.0]));
        assert_eq!(parse_light_from(Some("0,127.5,255")), Some([0.0, 0.5, 1.0]));
        assert_eq!(parse_light_from(Some("1,2")), None);
        assert_eq!(parse_light_from(Some("-1,0,0")), None);
        assert_eq!(parse_resist_from(Some("0.3")), Some([0.3, 0.3]));
        assert_eq!(parse_resist_from(Some("0.2, 0.6")), Some([0.2, 0.6]));
        assert_eq!(parse_resist_from(Some("")), None);
    }

    #[test]
    fn connected_takes_slot0_empties_others_and_disconnect_restores_wine() {
        let mut disabled = NativePad::new(false, MetalPads::Any);
        let pressed = PadState { buttons: A, right_trigger: 0.75, ..Default::default() };
        assert_eq!(
            disabled.route_with_sample(0, Some(Sample { connected: true, pad: pressed })),
            Route::Wine
        );

        let mut pad = NativePad::new(true, MetalPads::Any);
        // Unplugged -> Wine fallback on all slots.
        for s in 0..PADS {
            assert_eq!(pad.route_with_sample(s, Some(Sample::default())), Route::Wine);
        }
        // Connected -> Native on slot 0, Empty on slots 1..PADS (no XInput double-input).
        assert_eq!(
            pad.route_with_sample(0, Some(Sample { connected: true, pad: pressed })),
            Route::Native(pressed)
        );
        for s in 1..PADS {
            assert_eq!(pad.route_with_sample(s, None), Route::Empty);
        }
        // Disconnected -> restores Wine fallback cleanly.
        assert_eq!(pad.route_with_sample(0, Some(Sample::default())), Route::Wine);
        for s in 1..PADS {
            assert_eq!(pad.route_with_sample(s, None), Route::Wine);
        }
    }

    #[test]
    fn menu_release_gates_only_held_device_until_released() {
        let mut gate = MenuRelease::default();
        let mut pads = [None; PADS];
        let mut keys = Vec::new();
        let mut mouse = PadState::default();

        // While menu is open, taken=true latches was_taken.
        gate.filter(true, &mut pads, &mut keys, &mut mouse);

        // On close: pad 0 still holds R2, keyboard is freshly idle -> pad 0 masked, keyboard free!
        pads[0] = Some(PadState { right_trigger: 0.9, ..Default::default() });
        gate.filter(false, &mut pads, &mut keys, &mut mouse);
        assert_eq!(pads[0], Some(PadState::default()));

        // Next poll: user presses keyboard key while pad 0 STILL holds R2 -> key passes through!
        pads[0] = Some(PadState { right_trigger: 0.9, ..Default::default() });
        keys.push(KeyState { virtual_key: b'W', ..Default::default() });
        gate.filter(false, &mut pads, &mut keys, &mut mouse);
        assert_eq!(pads[0], Some(PadState::default()));
        assert_eq!(keys.len(), 1);

        // Once pad 0 releases R2, subsequent input passes through normally.
        pads[0] = Some(PadState::default());
        gate.filter(false, &mut pads, &mut keys, &mut mouse);
        pads[0] = Some(PadState { buttons: A, ..Default::default() });
        gate.filter(false, &mut pads, &mut keys, &mut mouse);
        assert_eq!(pads[0], Some(PadState { buttons: A, ..Default::default() }));
    }

    #[test]
    fn a_key_that_hangs_when_the_menu_closes_blocks_no_other() {
        let mut gate = MenuRelease::default();
        let mut seen = |taken, down: &[u8]| {
            let mut keys = down.iter().map(|&virtual_key| KeyState { virtual_key, ..Default::default() }).collect();
            gate.filter(taken, &mut [None; PADS], &mut keys, &mut PadState::default());
            keys.iter().map(|k| k.virtual_key).collect::<Vec<_>>()
        };
        seen(true, &[b'W']);
        assert_eq!(seen(false, b"W"), b"");
        assert_eq!(seen(false, b"WD"), b"D");
        // Up once, it counts again.
        assert_eq!(seen(false, b"D"), b"D");
        assert_eq!(seen(false, b"WD"), b"WD");
    }
}
