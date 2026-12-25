//! macOS port: `WINMAC_CONTROLLER`, the way the host's pads come in. Not set: as before this switch.
//!
//! A pad reaches us two ways: a DualSense natively (`gameinput_dualsense.rs`), any pad through Wine's XInput. The
//! first call into an XInput module starts a read thread there (`xinput1_3/main.c`, `start_update_thread`: the
//! `wine_xinput_hid_update` threads) that nothing ends and that takes every report of every pad from then on. Our
//! first poll runs inside `GameInputCreate`, some 45 ms before GameController names a DualSense, so XInput was asked
//! once, `WINMAC_PAD_REARM` loaded its second module, and both threads read the DualSense beside the native way for
//! the rest of the session: 3.8 ms of CPU a frame in our process, and 17 ms more in Wine's `winedevice.exe` and
//! `wineserver`, which carry each report to them (12 minutes of play at 24.8 frames a second, 23 December).
//!
//! - `dualsense`: the native way alone. XInput is never called, so no read thread starts and `WINMAC_PAD_REARM`, the
//!   watchdog of XInput's reads, has nothing to watch. No DualSense: the keyboard's stand-in pad, as with no pad.
//!   With `WINMAC_NATIVE_PADS=any` it takes every controller macOS has (`pads_from`).
//! - `xbox`: XInput alone. The native way never starts: no GameController observer, no timer, no haptics. Only with
//!   `WINMAC_PAD_RESCUE=1` it does, when XInput has had no pad for `RESCUE_AFTER` (`Rescue`).
//! - `auto`: one of the two awake, by what is there. The native way while it has a DualSense (as before, it takes
//!   the first slot and the others stay empty); XInput while Wine lists another pad, or lists a DualSense that the
//!   native way still has not after `GRACE`; neither with no pad. Wine's list (`Pads`) is read when Wine says a
//!   device came or went, not every poll. XInput's threads cannot be ended once started, only put to rest
//!   (`XInputEnable(FALSE)`: no read is issued any more), which happens when the native way takes over from it.
//!
//! Wine's own half: `winedevice.exe` opens every pad through SDL and passes its reports on whether or not XInput is
//! called, which is half of the cost. It must be told before the prefix's first program starts: `SDL_OFF` for
//! `dualsense`, `SDL_GAMECONTROLLER_IGNORE_DEVICES=0x054c/0x0ce6,0x054c/0x0df2` for `auto`. We only say if it was not.
//!
//! With any of the three the keyboard is read only when something was typed or the mouse moved since, while a key is
//! down, and every `KEYS_RECHECK` (`KeyGate`): 244 `GetAsyncKeyState` calls every 8 ms otherwise.
#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::OnceLock;

use winmac_gpu::MetalPads;

use super::{PADS, PadState};

/// `WINMAC_CONTROLLER`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Choice {
    /// Not set (or not one of ours): as before the switch.
    #[default]
    Unset,
    DualSense,
    Xbox,
    Auto,
}

/// SDL's three drivers for pads on macOS, as the launcher turns them off in Wine's environment (`=0`).
const SDL_OFF: [&str; 3] = ["SDL_JOYSTICK_HIDAPI", "SDL_JOYSTICK_IOKIT", "SDL_JOYSTICK_MFI"];

/// Whether Wine still reads a DualSense beside the native way, from the environment we share with it: neither are
/// SDL's drivers off, nor is the DualSense on SDL's list of pads to leave alone.
fn wine_reads_too(choice: Choice, variable: impl Fn(&str) -> Option<String>) -> bool {
    let off = SDL_OFF.iter().all(|name| variable(name).as_deref() == Some("0"));
    let ignored = variable("SDL_GAMECONTROLLER_IGNORE_DEVICES").is_some_and(|v| v.to_ascii_lowercase().contains("0x054c/0x0ce6"));
    matches!(choice, Choice::DualSense | Choice::Auto) && !off && !ignored
}

/// The choice a value of the variable names; `None` for one that names none.
fn choice_from(value: Option<&str>) -> Option<Choice> {
    Some(match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") => Choice::Unset,
        Some("dualsense") => Choice::DualSense,
        Some("xbox") => Choice::Xbox,
        Some("auto") => Choice::Auto,
        Some(_) => return None,
    })
}

/// `WINMAC_CONTROLLER`, read once.
pub(super) fn choice() -> Choice {
    static CHOICE: OnceLock<Choice> = OnceLock::new();
    *CHOICE.get_or_init(|| {
        let value = std::env::var("WINMAC_CONTROLLER").ok();
        let Some(choice) = choice_from(value.as_deref()) else {
            tracing::warn!(?value, "WINMAC_CONTROLLER wants dualsense, xbox or auto; left as if not set");
            return Choice::Unset;
        };
        let pads = pads_from(choice, std::env::var("WINMAC_NATIVE_PADS").ok().as_deref());
        match choice {
            Choice::Unset => {}
            // The launcher looks for this line and the next two after the game (`tools/starter/kern/nachher.py`).
            Choice::DualSense if pads == MetalPads::Any => tracing::info!("controller: the native way alone, XInput is never called (WINMAC_CONTROLLER=dualsense)"),
            Choice::DualSense => tracing::info!("controller: the native DualSense alone, XInput is never called (WINMAC_CONTROLLER=dualsense)"),
            Choice::Xbox => tracing::info!("controller: XInput alone, the native DualSense way does not start (WINMAC_CONTROLLER=xbox)"),
            Choice::Auto => tracing::info!("controller: one way awake at a time, by the pads there are (WINMAC_CONTROLLER=auto)"),
        }
        if wine_reads_too(choice, |name| std::env::var(name).ok()) {
            tracing::warn!("controller: Wine reads a DualSense beside us all the same; its environment lacks the SDL variables (gameinput_controller.rs)");
        }
        choice
    })
}

/// Whether the native DualSense way is on: what `WINMAC_CONTROLLER` says, and `WINMAC_DUALSENSE` (`own`) where it
/// leaves that open.
pub(super) fn native_on(choice: Choice, own: bool) -> bool {
    match choice {
        Choice::DualSense => true,
        Choice::Xbox => false,
        Choice::Auto | Choice::Unset => own,
    }
}

/// The controllers the native way takes: with `dualsense` and `WINMAC_NATIVE_PADS=any` (`value`) every one macOS has a
/// gamepad's profile for (DualShock 4, Xbox and others), a DualSense before the rest. Otherwise a DualSense alone: in
/// `auto` the others are XInput's.
fn pads_from(choice: Choice, value: Option<&str>) -> MetalPads {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("any") if choice == Choice::DualSense => MetalPads::Any,
        _ => MetalPads::DualSense,
    }
}

/// `WINMAC_NATIVE_PADS`, read once.
pub(super) fn native_pads() -> MetalPads {
    static NATIVE: OnceLock<MetalPads> = OnceLock::new();
    *NATIVE.get_or_init(|| {
        let pads = pads_from(choice(), std::env::var("WINMAC_NATIVE_PADS").ok().as_deref());
        if pads == MetalPads::Any {
            tracing::info!("controller: the native way takes every controller macOS has, a DualSense first (WINMAC_NATIVE_PADS=any)");
        }
        pads
    })
}

/// Which way is awake.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Way {
    #[default]
    Nobody,
    Native,
    XInput,
}

/// Whether XInput may be called at all, for a reading or for rumble. `way`: `auto`'s; `host_pads`: not
/// `WINMAC_HOST_PADS=0`.
pub(super) fn xinput_on(choice: Choice, way: Way, host_pads: bool) -> bool {
    match choice {
        Choice::Unset => true,
        Choice::DualSense => false,
        Choice::Xbox => host_pads,
        Choice::Auto => host_pads && way == Way::XInput,
    }
}

/// The pads Wine offers XInput, by whose they are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Listed {
    /// A DualSense or DualSense Edge: the native way's.
    pub(super) dualsense: bool,
    /// Any other pad: XInput's.
    pub(super) other: bool,
}

impl Listed {
    /// From device paths of Wine's XInput interface class, each with its NUL, as `CM_Get_Device_Interface_ListW`
    /// fills them in: `\\?\HID#VID_054C&PID_0CE6&XI_00#0&0000FFFFFFFF0CE6054C&0&0&1#{6C53D5FD-...}`.
    pub(super) fn from_paths(list: &[u16]) -> Listed {
        let mut listed = Listed::default();
        for path in list.split(|&c| c == 0).filter(|p| !p.is_empty()) {
            let path = String::from_utf16_lossy(path).to_ascii_uppercase();
            if path.contains("VID_054C&PID_0CE6") || path.contains("VID_054C&PID_0DF2") {
                listed.dualsense = true;
            } else {
                listed.other = true;
            }
        }
        listed
    }
}

/// How long (µs) `auto` leaves a DualSense that Wine lists to the native way before XInput is asked for it. At the
/// start GameController took 45 ms; a pad switched off leaves Wine's list within a second or so of leaving
/// GameController's.
const GRACE: u64 = 3_000_000;
/// XInput's own threads open a pad that arrives and read it, asked or not: that long (µs) after one came or went they
/// are put to rest once more. They look on the arrival itself and every 2 s without one.
const SETTLE: u64 = 3_000_000;

/// What `auto` wants done to XInput's threads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Order {
    Rest,
    Wake,
}

/// XInput keeps a pad's last state while it rests, a button down then included.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Stale {
    /// The slot's readings are live.
    #[default]
    No,
    /// Woken, and not read since.
    Woken,
    /// Read since, with this packet number: the old state until it moves.
    Packet(u32),
}

/// `auto`'s decisions, apart from XInput, the native way and Wine's device list.
#[derive(Debug, Default)]
pub(super) struct Auto {
    way: Way,
    /// Since when (µs) Wine lists a DualSense the native way does not have.
    waiting: Option<u64>,
    /// XInput was awake in this session, so its threads exist; they rest now.
    started: bool,
    resting: bool,
    /// When (µs) to put them to rest once more.
    again: Option<u64>,
    /// Counts what came and went (`Pads`), as of the last step.
    changes: u32,
    stale: [Stale; PADS],
}

impl Auto {
    pub(super) fn way(&self) -> Way {
        self.way
    }

    /// Whether Wine's list matters now: not while the native way has a DualSense and XInput never started.
    pub(super) fn wants_list(&self, native: bool) -> bool {
        !native || self.started
    }

    /// One poll. `native`: the native way has a DualSense; `listed`: Wine's pads (`None`: it could not be asked);
    /// `changes`: how often devices came or went so far.
    pub(super) fn step(&mut self, native: bool, listed: Option<Listed>, changes: u32, now: u64) -> Option<Order> {
        let way = if native {
            self.waiting = None;
            Way::Native
        } else {
            // Without a list there may be anything: the native way gets its time, then XInput looks.
            let pads = listed.unwrap_or(Listed { dualsense: true, other: true });
            if pads.dualsense {
                let since = *self.waiting.get_or_insert(now);
                let playing = self.way == Way::XInput && pads.other;
                if playing || now.saturating_sub(since) >= GRACE { Way::XInput } else { Way::Nobody }
            } else {
                self.waiting = None;
                if pads.other { Way::XInput } else { Way::Nobody }
            }
        };
        let changed = std::mem::replace(&mut self.changes, changes) != changes;
        let was = std::mem::replace(&mut self.way, way);
        if was != way {
            tracing::info!(from = ?was, to = ?way, ?listed, "controller: another way");
        }
        if way == Way::XInput {
            self.again = None;
            self.started = true;
            if std::mem::take(&mut self.resting) {
                self.stale = [Stale::Woken; PADS];
                return Some(Order::Wake);
            }
            return None;
        }
        if !self.started {
            return None;
        }
        if was == Way::XInput {
            self.resting = true;
            self.again = Some(now + SETTLE);
            return Some(Order::Rest);
        }
        if changed || was != way {
            self.again = Some(now + SETTLE);
        } else if self.again.is_some_and(|at| now >= at) {
            self.again = None;
            return Some(Order::Rest);
        }
        None
    }

    /// What slot `slot` shows for XInput's `reading` (state and packet number, `None`: no pad) that would show as
    /// `shown`: at rest while the reading is still the one XInput kept over a rest.
    pub(super) fn awake(&mut self, slot: usize, reading: Option<(PadState, u32)>, shown: Option<PadState>) -> Option<PadState> {
        let Some(stale) = self.stale.get_mut(slot) else {
            return shown;
        };
        let Some((pad, packet)) = reading else {
            *stale = Stale::No;
            return shown;
        };
        match *stale {
            Stale::No => return shown,
            Stale::Woken => *stale = Stale::Packet(packet),
            Stale::Packet(old) if old != packet => {
                *stale = Stale::No;
                return shown;
            }
            Stale::Packet(_) => {}
        }
        // The watchdog's second module may show newer input than ours: that is live.
        if shown == Some(pad) { Some(PadState::default()) } else { shown }
    }
}

/// How long (µs) XInput has no pad before the native way is asked for one, and how long that one has it before it stands
/// in. A pad switched on was in Wine's XInput after 0.5 to 0.6 s, and we ask an empty slot once a second.
const RESCUE_AFTER: u64 = 3_000_000;

/// `WINMAC_PAD_RESCUE=1` with `xbox`: a pad that macOS has and Wine's XInput does not. Wine can lose one until the title
/// is started again: its connection flickered as it came, a cable was plugged into a wireless one, or Wine's device
/// service ended. The native way then stands in with it, in the first slot, until XInput has a pad.
#[derive(Debug, Default)]
pub(super) struct Rescue {
    /// Since when (µs) XInput has no pad in any slot.
    none: Option<u64>,
    /// Since when the native way has one meanwhile.
    found: Option<u64>,
    stands_in: bool,
}

/// Whether `WINMAC_PAD_RESCUE` (`value`) counts: with `xbox` alone, the others have the native way as it is.
pub(super) fn rescue_on(choice: Choice, value: Option<&str>) -> bool {
    choice == Choice::Xbox && value.is_some_and(|v| !matches!(v.trim(), "" | "0" | "off"))
}

impl Rescue {
    /// Whether the title has the native way's pad now.
    pub(super) fn stands_in(&self) -> bool {
        self.stands_in
    }

    /// One poll. `xinput`: XInput has a pad; `native` asks the native way for its own. What the title gets of that one.
    pub(super) fn step(&mut self, xinput: bool, native: impl FnOnce() -> Option<PadState>, now: u64) -> Option<PadState> {
        if xinput {
            if self.stands_in {
                tracing::info!("controller: XInput has a pad again, the native way stands back");
            }
            *self = Rescue::default();
            return None;
        }
        if now.saturating_sub(*self.none.get_or_insert(now)) < RESCUE_AFTER {
            return None;
        }
        let pad = native();
        self.found = pad.and(self.found.or(Some(now)));
        let stands_in = self.found.is_some_and(|at| now.saturating_sub(at) >= RESCUE_AFTER);
        if stands_in && !self.stands_in {
            tracing::warn!("controller: macOS has a controller that XInput has not had for {} s; the native way stands in (WINMAC_PAD_RESCUE)", RESCUE_AFTER / 1_000_000);
        }
        self.stands_in = stands_in;
        pad.filter(|_| stands_in)
    }
}

/// A key seen up is up until something is typed; the tick of the last input counts milliseconds, so a key in the
/// same one is read a poll or two later (µs).
const KEYS_SETTLE: u64 = 20_000;
/// The keyboard is read this often (µs) in any case.
const KEYS_RECHECK: u64 = 100_000;

/// Which polls read the keyboard while a controller is chosen.
#[derive(Debug, Default)]
pub(super) struct KeyGate {
    /// The host's last input (a millisecond tick), and when it moved (µs).
    input: Option<u32>,
    moved: u64,
    /// The last read (µs), and whether a key was down then.
    read: u64,
    down: bool,
}

impl KeyGate {
    /// Whether this poll reads the keyboard. `input`: the tick of the host's last input, if it says.
    pub(super) fn reads(&mut self, input: Option<u32>, now: u64) -> bool {
        if input != self.input {
            self.input = input;
            self.moved = now;
        }
        let reads = input.is_none()
            || self.down
            || now.saturating_sub(self.moved) < KEYS_SETTLE
            || now.saturating_sub(self.read) >= KEYS_RECHECK;
        if reads {
            self.read = now;
        }
        reads
    }

    /// Whether the read found a key down.
    pub(super) fn found(&mut self, down: bool) {
        self.down = down;
    }

    /// The focus went: the first poll with it again reads.
    pub(super) fn unfocused(&mut self) {
        *self = KeyGate::default();
    }
}

/// Wine's list of pads, read when a device came or went.
#[cfg(windows)]
#[derive(Default)]
pub(super) struct Pads {
    /// `None` until the first read.
    api: Option<Option<list::Api>>,
    listed: Option<Listed>,
    /// Arrivals and removals up to this read; reads that found another list than the last.
    seen: u32,
    changes: u32,
    /// When (µs) to read again.
    again: u64,
}

/// After a device came or went the list is read at once and once more this much later (µs).
#[cfg(windows)]
const RELIST: u64 = 1_000_000;
/// And this often (µs) in any case.
#[cfg(windows)]
const RELIST_IDLE: u64 = 30_000_000;

#[cfg(windows)]
impl Pads {
    /// The pads Wine lists (`None`: it cannot be asked), and a count that moves when any came or went.
    pub(super) fn poll(&mut self, now: u64) -> (Option<Listed>, u32) {
        let first = self.api.is_none();
        let api = self.api.get_or_insert_with(list::Api::load);
        let Some(api) = api else {
            return (None, self.changes);
        };
        let events = list::changes();
        let came_or_went = events != self.seen;
        if first || came_or_went || now >= self.again {
            self.seen = events;
            let listed = api.pads();
            if came_or_went || listed != self.listed {
                self.changes = self.changes.wrapping_add(1);
            }
            if first || listed != self.listed {
                tracing::info!(?listed, "controller: the pads Wine lists");
            }
            self.listed = listed;
            self.again = now + if first || came_or_went { RELIST } else { RELIST_IDLE };
        }
        self.last()
    }

    /// The same without looking.
    pub(super) fn last(&self) -> (Option<Listed>, u32) {
        (self.listed, self.changes)
    }
}

/// Wine's configuration manager: the device interfaces its XInput opens (`xinput1_3/main.c`, `update_controller_list`).
#[cfg(windows)]
mod list {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicU32, Ordering};

    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows_sys::core::GUID;

    use super::Listed;

    /// Wine's `GUID_DEVINTERFACE_WINEXINPUT`.
    const WINEXINPUT: GUID = GUID::from_u128(0x6c53d5fd_6480_440f_b618_476750c5e1a6);

    /// `CM_NOTIFY_FILTER` for one interface class; the union's largest member is a device id of 200 characters.
    #[repr(C)]
    #[allow(dead_code)] // Wine reads it
    struct Filter {
        size: u32,
        flags: u32,
        kind: u32,
        reserved: u32,
        class: GUID,
        rest: [u8; 400 - size_of::<GUID>()],
    }
    const _: () = assert!(size_of::<Filter>() == 416);

    type Callback = unsafe extern "system" fn(*mut c_void, *mut c_void, u32, *const c_void, u32) -> u32;
    type Register = unsafe extern "system" fn(*const Filter, *mut c_void, Callback, *mut *mut c_void) -> u32;
    type GetList = unsafe extern "system" fn(*const GUID, *const u16, *mut u16, u32, u32) -> u32;

    /// Devices that came or went, counted on Wine's notification thread (which waits, and runs for nothing else).
    static CHANGES: AtomicU32 = AtomicU32::new(0);

    unsafe extern "system" fn changed(_: *mut c_void, _: *mut c_void, _: u32, _: *const c_void, _: u32) -> u32 {
        CHANGES.fetch_add(1, Ordering::Release);
        0
    }

    pub(super) fn changes() -> u32 {
        CHANGES.load(Ordering::Acquire)
    }

    pub(super) struct Api {
        list: GetList,
    }

    impl Api {
        /// The list's function, and the notification asked for; the poll thread reads the list, before XInput is
        /// first called (Wine's `setupapi` sets up its device table without a lock).
        pub(super) fn load() -> Option<Api> {
            let name: Vec<u16> = "cfgmgr32.dll".encode_utf16().chain([0]).collect();
            // SAFETY: a nul-terminated name; the module stays loaded.
            let module = unsafe { LoadLibraryW(name.as_ptr()) };
            if module.is_null() {
                tracing::warn!("controller: no cfgmgr32.dll, so no list of Wine's pads");
                return None;
            }
            // SAFETY: a loaded module and nul-terminated names.
            let (list, register) = unsafe {
                (
                    GetProcAddress(module, c"CM_Get_Device_Interface_ListW".as_ptr().cast()),
                    GetProcAddress(module, c"CM_Register_Notification".as_ptr().cast()),
                )
            };
            let Some(list) = list else {
                tracing::warn!("controller: no CM_Get_Device_Interface_ListW, so no list of Wine's pads");
                return None;
            };
            // SAFETY: the function's documented signature.
            let list: GetList = unsafe { std::mem::transmute(list) };
            let told = register.is_some_and(|register| {
                // SAFETY: the function's documented signature.
                let register: Register = unsafe { std::mem::transmute(register) };
                let filter = Filter {
                    size: size_of::<Filter>() as u32,
                    flags: 0,
                    kind: 0,
                    reserved: 0,
                    class: WINEXINPUT,
                    rest: [0; 400 - size_of::<GUID>()],
                };
                let mut handle = std::ptr::null_mut();
                // SAFETY: a filter of the documented layout; the callback touches only a static, and is never
                // unregistered.
                unsafe { register(&filter, std::ptr::null_mut(), changed, &mut handle) == 0 }
            });
            if !told {
                tracing::warn!("controller: Wine does not tell of new pads; its list is read every 30 s");
            }
            Some(Api { list })
        }

        /// The pads listed now; `None` when the call fails.
        pub(super) fn pads(&self) -> Option<Listed> {
            let mut paths = vec![0u16; 8192];
            // SAFETY: the class, no device id, room for `len` characters; flags 0: devices present.
            let status = unsafe { (self.list)(&WINEXINPUT, std::ptr::null(), paths.as_mut_ptr(), paths.len() as u32, 0) };
            (status == 0).then(|| Listed::from_paths(&paths))
        }
    }
}

/// A measuring run of the host's input as the title gets it, under Wine and by hand only (`--ignored`): the hub polls
/// for `WINMAC_MESS_SECONDS`, the native way has a DualSense in the spans of `WINMAC_MESS_NATIVE` (`0.05-10,14-20`,
/// seconds; button A down throughout with `WINMAC_MESS_HELD=1`), a window of ours has the focus with
/// `WINMAC_MESS_WINDOW=1`, keys go down and up by `WINMAC_MESS_KEYS` (`5-5.1:W`), the title's rumble goes to the first
/// pad in the spans of `WINMAC_MESS_RUMBLE`, and each change of what the title sees is printed. Threads and processor
/// time are read from outside.
#[cfg(all(test, windows))]
mod measure {
    use std::sync::LazyLock;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, KEYEVENTF_KEYUP, keybd_event};
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, GetForegroundWindow, SetForegroundWindow, WS_OVERLAPPEDWINDOW, WS_VISIBLE};

    use super::super::dualsense::Sample;
    use super::super::{A, DEVICES, Hub, PadState, Value, host, set_rumble};

    static START: LazyLock<Instant> = LazyLock::new(Instant::now);

    fn seconds() -> f64 {
        std::env::var("WINMAC_MESS_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(10.0)
    }

    /// A window of ours in front (the driver may be the one without a screen).
    fn window() {
        let class: Vec<u16> = "STATIC".encode_utf16().chain([0]).collect();
        // SAFETY: a system class, no parent, menu, instance or data.
        unsafe {
            let window = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 0, 0, 640, 360, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
            SetForegroundWindow(window);
            println!("MESS window {window:?} foreground {:?}", GetForegroundWindow());
        }
    }

    /// `WINMAC_MESS_KEYS`: when each key goes down and up again (seconds).
    fn keys() -> Vec<(f64, f64, u8)> {
        let text = std::env::var("WINMAC_MESS_KEYS").unwrap_or_default();
        text.split(',')
            .filter_map(|s| {
                let (span, key) = s.split_once(':')?;
                let (from, to) = span.split_once('-')?;
                Some((from.trim().parse().ok()?, to.trim().parse().ok()?, *key.trim().as_bytes().first()?))
            })
            .collect()
    }

    fn spans(variable: &str) -> Vec<(f64, f64)> {
        let text = std::env::var(variable).unwrap_or_default();
        text.split(',').filter_map(|s| s.split_once('-')).filter_map(|(a, b)| Some((a.trim().parse().ok()?, b.trim().parse().ok()?))).collect()
    }

    fn scripted(_: winmac_gpu::MetalPads) -> Option<Sample> {
        static NATIVE: LazyLock<Vec<(f64, f64)>> = LazyLock::new(|| spans("WINMAC_MESS_NATIVE"));
        let t = START.elapsed().as_secs_f64();
        let connected = NATIVE.iter().any(|&(a, b)| (a..b).contains(&t));
        let held = std::env::var("WINMAC_MESS_HELD").as_deref() == Ok("1");
        // A stick a little off its rest, moving: what the title sees as a pad in use.
        let left_x = 0.3 + 0.2 * (t * 3.0).sin() as f32;
        let pad = PadState { buttons: if held { A } else { 0 }, left_x, ..Default::default() };
        Some(Sample { connected, pad: if connected { pad } else { PadState::default() } })
    }

    fn shown(hub: &Hub) -> String {
        let state = hub.state();
        let devices = (0..DEVICES).filter(|&i| state.slots[i].connected).map(|i| match state.slots[i].history.back().map(|r| &r.value) {
            Some(Value::Pad(p)) => format!("{i}:{:#x}", p.buttons),
            Some(Value::Keys(k)) => format!("{i}:{} keys", k.len()),
            None => format!("{i}:-"),
        });
        devices.collect::<Vec<_>>().join(" ")
    }

    #[test]
    #[ignore = "a measuring run, by hand"]
    fn the_hosts_input_for_a_while() {
        LazyLock::force(&START);
        if std::env::var("WINMAC_MESS_WINDOW").as_deref() == Ok("1") {
            window();
        }
        let mut source = host::Host::default();
        source.native.sample = scripted;
        let hub = Hub::start(Box::new(source));
        println!("MESS start choice {:?} pid {}", super::choice(), std::process::id());
        let mut last = String::new();
        let mut keys: Vec<(f64, f64, u8, u8)> = keys().into_iter().map(|(from, to, key)| (from, to, key, 0)).collect();
        let (rumbles, mut rumbling) = (spans("WINMAC_MESS_RUMBLE"), false);
        while START.elapsed().as_secs_f64() < seconds() {
            let t = START.elapsed().as_secs_f64();
            for (from, to, key, stage) in &mut keys {
                if (*stage == 0 && t >= *from) || (*stage == 1 && t >= *to) {
                    println!("MESS {t:7.3} key {:?} {}", *key as char, if *stage == 0 { "down" } else { "up" });
                    // SAFETY: a key event of our own, to the window of ours in front.
                    unsafe { keybd_event(*key, 0, if *stage == 0 { 0 } else { KEYEVENTF_KEYUP }, 0) };
                    *stage += 1;
                }
            }
            let rumble = rumbles.iter().any(|&(from, to)| (from..to).contains(&t));
            if rumble != rumbling {
                rumbling = rumble;
                println!("MESS {t:7.3} rumble {}", if rumble { "on" } else { "off" });
                set_rumble(&hub.devices[0], &if rumble { [0.5, 0.25, 0.0, 0.0] } else { [0.0; 4] });
            }
            let now = shown(hub);
            if now != last {
                println!("MESS {:7.3} devices {now}", START.elapsed().as_secs_f64());
                last = now;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        println!("MESS end {:.3}", START.elapsed().as_secs_f64());
    }

    /// What one call costs, the least of many rounds (µs): the keyboard as every poll read it, and what stands in for
    /// it while nothing is typed.
    #[test]
    #[ignore = "a measuring run, by hand"]
    fn what_the_calls_cost() {
        window();
        let least = |name: &str, times: u32, call: &mut dyn FnMut()| {
            let mut least = f64::MAX;
            for _ in 0..200 {
                let start = Instant::now();
                for _ in 0..times {
                    call();
                }
                least = least.min(start.elapsed().as_secs_f64() * 1e6 / f64::from(times));
            }
            println!("MESS cost {name}: {least:.3} us");
        };
        // SAFETY: plain queries.
        let sweep = || (0x08..=0xFE_u8).filter(|vk| !(0x10..=0x12).contains(vk)).filter(|&vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0).count();
        least("244 GetAsyncKeyState", 4, &mut || {
            std::hint::black_box(sweep());
        });
        least("GetLastInputInfo", 20, &mut || {
            std::hint::black_box(host::last_input());
        });
        least("foreground window ours", 20, &mut || {
            std::hint::black_box(host::focused());
        });
        let mut pads = super::Pads::default();
        let start = Instant::now();
        println!("MESS list {:?} first read {:.3} ms", pads.poll(0), start.elapsed().as_secs_f64() * 1e3);
        let mut now = 0;
        least("list of pads", 1, &mut || {
            now += super::RELIST_IDLE;
            std::hint::black_box(pads.poll(now));
        });
        least("list of pads, nothing new", 100, &mut || {
            std::hint::black_box(pads.poll(now));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 1_000_000;
    const DUALSENSE: Option<Listed> = Some(Listed { dualsense: true, other: false });
    const XBOX: Option<Listed> = Some(Listed { dualsense: false, other: true });
    const BOTH: Option<Listed> = Some(Listed { dualsense: true, other: true });
    const NONE: Option<Listed> = Some(Listed { dualsense: false, other: false });

    /// Polls every 8 ms from `from` to `to` (µs): the orders given, with their times.
    fn run(auto: &mut Auto, from: u64, to: u64, native: bool, listed: Option<Listed>, changes: u32) -> Vec<(u64, Order)> {
        (from..to).step_by(8_000).filter_map(|t| auto.step(native, listed, changes, t).map(|o| (t, o))).collect()
    }

    #[test]
    fn the_variable_names_a_way_or_leaves_things_as_they_were() {
        assert_eq!(choice_from(None), Some(Choice::Unset));
        assert_eq!(choice_from(Some(" ")), Some(Choice::Unset));
        assert_eq!(choice_from(Some("dualsense")), Some(Choice::DualSense));
        assert_eq!(choice_from(Some(" DualSense ")), Some(Choice::DualSense));
        assert_eq!(choice_from(Some("xbox")), Some(Choice::Xbox));
        assert_eq!(choice_from(Some("AUTO")), Some(Choice::Auto));
        assert_eq!(choice_from(Some("1")), None);
    }

    #[test]
    fn a_launcher_that_leaves_the_dualsense_to_wine_is_told() {
        fn set(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> + Copy {
            move |name| pairs.iter().find(|p| p.0 == name).map(|p| p.1.to_string())
        }
        let off = set(&[("SDL_JOYSTICK_HIDAPI", "0"), ("SDL_JOYSTICK_IOKIT", "0"), ("SDL_JOYSTICK_MFI", "0")]);
        let one_left = set(&[("SDL_JOYSTICK_HIDAPI", "0"), ("SDL_JOYSTICK_IOKIT", "0")]);
        let ignored = set(&[("SDL_GAMECONTROLLER_IGNORE_DEVICES", "0x054C/0x0CE6,0x054c/0x0df2")]);
        for choice in [Choice::DualSense, Choice::Auto] {
            assert!(wine_reads_too(choice, set(&[])));
            assert!(wine_reads_too(choice, one_left), "one driver is enough to open it");
            assert!(!wine_reads_too(choice, off));
            assert!(!wine_reads_too(choice, ignored));
        }
        for choice in [Choice::Unset, Choice::Xbox] {
            assert!(!wine_reads_too(choice, set(&[])), "it is to read it there");
        }
    }

    #[test]
    fn only_the_chosen_way_starts() {
        for own in [false, true] {
            assert!(native_on(Choice::DualSense, own));
            assert!(!native_on(Choice::Xbox, own));
            assert_eq!(native_on(Choice::Auto, own), own);
            assert_eq!(native_on(Choice::Unset, own), own);
        }
        for way in [Way::Nobody, Way::Native, Way::XInput] {
            for host_pads in [false, true] {
                assert!(xinput_on(Choice::Unset, way, host_pads), "as before the switch");
                assert!(!xinput_on(Choice::DualSense, way, host_pads), "XInput is never called");
                assert_eq!(xinput_on(Choice::Xbox, way, host_pads), host_pads);
                assert_eq!(xinput_on(Choice::Auto, way, host_pads), host_pads && way == Way::XInput);
            }
        }
    }

    #[test]
    fn wines_paths_tell_a_dualsense_from_other_pads() {
        let list = |paths: &[&str]| paths.iter().flat_map(|p| p.encode_utf16().chain([0])).chain([0, 0]).collect::<Vec<u16>>();
        assert_eq!(Listed::from_paths(&[0, 0]), Listed::default());
        // As Wine 11 lists one; the others in its form.
        let dualsense = r"\\?\HID#VID_054C&PID_0CE6&XI_00#0&0000FFFFFFFF0CE6054C&0&0&1#{6C53D5FD-6480-440F-B618-476750C5E1A6}";
        let edge = r"\\?\hid#vid_054c&pid_0df2&xi_00#0&0000ffffffff0df2054c&0&0&1#{6c53d5fd-6480-440f-b618-476750c5e1a6}";
        let xbox = r"\\?\HID#VID_045E&PID_0B13&XI_00#0&0000FFFFFFFF0B13045E&0&0&1#{6C53D5FD-6480-440F-B618-476750C5E1A6}";
        let dualshock4 = r"\\?\HID#VID_054C&PID_09CC&XI_00#0&0000FFFFFFFF09CC054C&0&0&1#{6C53D5FD-6480-440F-B618-476750C5E1A6}";
        assert_eq!(Some(Listed::from_paths(&list(&[dualsense]))), DUALSENSE);
        assert_eq!(Some(Listed::from_paths(&list(&[edge]))), DUALSENSE);
        assert_eq!(Some(Listed::from_paths(&list(&[xbox]))), XBOX);
        assert_eq!(Some(Listed::from_paths(&list(&[dualshock4]))), XBOX, "the native way takes no DualShock 4");
        assert_eq!(Some(Listed::from_paths(&list(&[dualsense, xbox]))), BOTH);
    }

    /// The start of 23 December: Wine lists the DualSense, GameController names it 45 ms later.
    #[test]
    fn a_dualsense_at_the_start_never_wakes_xinput() {
        let mut auto = Auto::default();
        assert!(auto.wants_list(false));
        assert_eq!(run(&mut auto, 0, 48_000, false, DUALSENSE, 0), []);
        assert_eq!(auto.way(), Way::Nobody);
        assert_eq!(run(&mut auto, 48_000, 600 * S, true, DUALSENSE, 0), []);
        assert_eq!(auto.way(), Way::Native);
        assert!(!auto.started && !auto.wants_list(true), "and Wine's list is not read");
        // Switched off, and on again: neither.
        assert_eq!(run(&mut auto, 600 * S, 601 * S, false, DUALSENSE, 0), []);
        assert_eq!(run(&mut auto, 601 * S, 660 * S, false, NONE, 1), []);
        assert_eq!(auto.way(), Way::Nobody);
        assert_eq!(run(&mut auto, 660 * S, 661 * S, false, DUALSENSE, 2), []);
        assert_eq!(run(&mut auto, 661 * S, 700 * S, true, DUALSENSE, 2), []);
        assert!(!auto.started);
    }

    #[test]
    fn no_pad_wakes_nothing_and_another_pad_wakes_xinput_at_once() {
        let mut auto = Auto::default();
        assert_eq!(run(&mut auto, 0, 600 * S, false, NONE, 0), []);
        assert_eq!(auto.way(), Way::Nobody);
        assert_eq!(auto.step(false, XBOX, 1, 600 * S), None, "a first start needs no wake");
        assert_eq!(auto.way(), Way::XInput);
    }

    #[test]
    fn a_dualsense_only_wine_has_goes_through_xinput_after_the_grace() {
        for listed in [DUALSENSE, None] {
            let mut auto = Auto::default();
            assert_eq!(run(&mut auto, 0, GRACE, false, listed, 0), []);
            assert_eq!(auto.way(), Way::Nobody);
            assert_eq!(auto.step(false, listed, 0, GRACE + 8_000), None);
            assert_eq!(auto.way(), Way::XInput);
        }
    }

    #[test]
    fn a_dualsense_takes_over_from_xinput_which_rests_and_wakes_again() {
        let mut auto = Auto::default();
        assert_eq!(run(&mut auto, 0, 10 * S, false, XBOX, 0), []);
        // The DualSense is switched on: the other pad plays on until the native way has it.
        assert_eq!(run(&mut auto, 10 * S, 11 * S, false, BOTH, 1), []);
        assert_eq!(auto.way(), Way::XInput);
        let orders = run(&mut auto, 11 * S, 30 * S, true, BOTH, 1);
        assert_eq!(auto.way(), Way::Native);
        assert_eq!(orders, [(11 * S, Order::Rest), (11 * S + SETTLE, Order::Rest)], "and once more for a pad that arrived");
        assert!(auto.wants_list(true), "arrivals matter now: XInput's threads open them");
        let orders = run(&mut auto, 30 * S, 60 * S, true, BOTH, 2);
        assert_eq!(orders, [(30 * S + SETTLE, Order::Rest)]);
        // Off again: the other pad.
        assert_eq!(run(&mut auto, 60 * S, 70 * S, false, XBOX, 3), [(60 * S, Order::Wake)]);
        assert_eq!(auto.way(), Way::XInput);
    }

    #[test]
    fn a_button_down_when_xinput_went_to_rest_does_not_come_back_down() {
        let held = PadState { buttons: 4, right_trigger: 1.0, ..Default::default() };
        let mut auto = Auto::default();
        auto.step(false, XBOX, 0, 0);
        assert_eq!(auto.awake(0, Some((held, 7)), Some(held)), Some(held), "live before the rest");
        auto.step(true, BOTH, 1, S);
        assert_eq!(auto.step(false, XBOX, 2, 2 * S), Some(Order::Wake));
        for _ in 0..500 {
            assert_eq!(auto.awake(0, Some((held, 7)), Some(held)), Some(PadState::default()), "XInput's old state");
        }
        // The watchdog's second module read something newer: that shows.
        let newer = PadState { buttons: 8, ..Default::default() };
        assert_eq!(auto.awake(0, Some((held, 7)), Some(newer)), Some(newer));
        // A new packet: live again, the same state included.
        assert_eq!(auto.awake(0, Some((held, 8)), Some(held)), Some(held));
        assert_eq!(auto.awake(0, Some((held, 8)), Some(held)), Some(held));
        // A pad that is gone after the wake starts afresh.
        auto.step(true, BOTH, 3, 3 * S);
        auto.step(false, XBOX, 4, 4 * S);
        assert_eq!(auto.awake(0, None, None), None);
        assert_eq!(auto.awake(0, Some((held, 1)), Some(held)), Some(held));
    }

    /// Stretches of (seconds, whether XInput has a pad, whether macOS has one): whether macOS was asked, and from which
    /// second of it to its end the title has the native way's pad.
    #[test]
    fn the_native_way_stands_in_for_a_pad_that_wine_lost() {
        let held = PadState { buttons: 4, ..Default::default() };
        let mut rescue = Rescue::default();
        let mut from = 0;
        for (what, seconds, xinput, macos, want) in [
            ("played with", 60, true, true, (false, None)),
            ("a cable is plugged in, and Wine loses it", 60, false, true, (true, Some(6))),
            ("Wine has it again", 60, true, true, (false, None)),
            ("switched off", 60, false, false, (true, None)),
            ("switched on, Wine is a second later", 1, false, true, (true, None)),
            ("so XInput has it", 60, true, true, (false, None)),
            ("switched off again", 60, false, false, (true, None)),
            ("switched on, and Wine never has it", 60, false, true, (true, Some(3))),
            ("switched off once more", 1, false, false, (true, None)),
            ("a flicker", 1, false, true, (true, None)),
            ("and off", 1, false, false, (true, None)),
            ("on for good", 60, false, true, (true, Some(3))),
        ] {
            let mut asked = false;
            let polls = (from * S..(from + seconds) * S).step_by(8_000);
            let got: Vec<bool> = polls.map(|t| rescue.step(xinput, || { asked = true; macos.then_some(held) }, t) == Some(held)).collect();
            let since = got.iter().position(|&g| g).map(|i| (i as u64 * 8_000).div_ceil(S));
            assert_eq!((asked, since), want, "{what}");
            assert!(got.iter().skip_while(|&&g| !g).all(|&g| g), "{what}: it comes and goes");
            assert_eq!(rescue.stands_in(), since.is_some(), "{what}");
            from += seconds;
        }
    }

    #[test]
    fn the_native_way_takes_every_controller_only_on_request() {
        for value in ["any", " Any "] {
            assert_eq!(pads_from(Choice::DualSense, Some(value)), MetalPads::Any, "{value:?}");
            for choice in [Choice::Unset, Choice::Xbox, Choice::Auto] {
                assert_eq!(pads_from(choice, Some(value)), MetalPads::DualSense, "{choice:?}");
            }
        }
        for value in [None, Some(""), Some("0"), Some("dualsense")] {
            assert_eq!(pads_from(Choice::DualSense, value), MetalPads::DualSense, "{value:?}");
        }
        // The bits of dualsense.m.
        assert_eq!([MetalPads::DualSense, MetalPads::AnyWhileAsked, MetalPads::Any].map(|p| p as u32), [0, 1, 2]);
    }

    #[test]
    fn only_xbox_is_rescued() {
        assert!(rescue_on(Choice::Xbox, Some("1")));
        assert!(![None, Some(""), Some("0"), Some("off")].into_iter().any(|v| rescue_on(Choice::Xbox, v)));
        assert!(![Choice::Unset, Choice::DualSense, Choice::Auto].into_iter().any(|c| rescue_on(c, Some("1"))));
    }

    #[test]
    fn an_idle_keyboard_is_hardly_read_and_a_key_at_once() {
        let mut gate = KeyGate::default();
        let reads = |gate: &mut KeyGate, from: u64, to: u64, input: Option<u32>, down: bool| {
            (from..to)
                .step_by(8_000)
                .filter(|&t| {
                    let reads = gate.reads(input, t);
                    if reads {
                        gate.found(down);
                    }
                    reads
                })
                .count()
        };
        assert!(gate.reads(Some(5), 0), "the first poll reads");
        gate.found(false);
        let idle = reads(&mut gate, 8_000, 10 * S, Some(5), false);
        assert!((90..=110).contains(&idle), "about every 100 ms: {idle} of 1249 polls");
        // A key: read in the same poll, and in every one while it is down.
        assert_eq!(reads(&mut gate, 10 * S, 10 * S + 8_000, Some(9), true), 1);
        assert_eq!(reads(&mut gate, 10 * S + 8_000, 11 * S, Some(9), true), 124);
        // Let go: seen up, a few polls more, then idle again.
        assert!((3..=15).contains(&reads(&mut gate, 11 * S, 12 * S, Some(12), false)));
        // Another key in the very millisecond of the last read: the next poll still reads.
        assert_eq!(reads(&mut gate, 12 * S, 12 * S + 8_000, Some(13), false), 1);
        assert_eq!(reads(&mut gate, 12 * S + 8_000, 12 * S + 16_000, Some(13), true), 1);
        // No tick to go by: every poll. And the first with the focus back.
        gate.found(false);
        assert_eq!(reads(&mut gate, 13 * S, 13 * S + 80_000, None, false), 10);
        assert!(gate.reads(Some(20), 14 * S));
        gate.found(false);
        assert_eq!(reads(&mut gate, 14 * S + 40_000, 14 * S + 48_000, Some(20), false), 0);
        gate.unfocused();
        assert!(gate.reads(Some(20), 14 * S + 48_000));
    }
}
