# WinMac on macOS

This is the reference for running WinMac on Apple Silicon Macs: how the pieces fit, setup, controls, the patches applied to Wine, what D3DMetal, Metal and Rosetta 2 do differently from a Windows PC and how WinMac works around it, and the switches that change that behaviour.

Related pages:

- [tuning.md](tuning.md): the launchers, the F10 settings menu, ray-traced lighting, memory settings by Mac size.
- [SLOW-RUNS.md](SLOW-RUNS.md): runs that slow down partway (the wire limit and App Nap).
- [REPRODUCE.md](REPRODUCE.md): the exact setup behind the published frame rates.
- [metal/](metal/): the design and measurements of the native Metal backend.

## How WinMac runs on a Mac

- WinMac is built for Windows (`x86_64-pc-windows-gnullvm`) and runs under CrossOver's Wine, built from CodeWeavers' published source. Rosetta 2 runs the x86-64 code of both WinMac and the title, including AVX2.
- Direct3D 12 reaches the GPU one of two ways:
  - **Apple's D3DMetal** (from the Game Porting Toolkit), which turns desktop Direct3D 12 into Metal. This is the default of `tools/macos/play-main-mac.sh`.
  - **The native Metal backend** (`WINMAC_GPU=metal`): a bridge inside the Wine process that hands title memory to Metal without copies and encodes the title's work itself. `tools/macos/repro-native.sh` and `tools/macos/play-logged.sh` start it. Its design is in [metal/](metal/).
- DXMT cannot be used, because it covers Direct3D 11 only.

The target is `x86_64-pc-windows-gnullvm`, not `x86_64-pc-windows-gnu`: on `windows-gnu` Rust keeps its thread-locals in OS TLS slots, and WinMac's loader only saves and restores static TLS, so std aborts when a thread starts. Homebrew has no llvm-mingw, so `tools/macos/gnullvm-cc.sh` links with Homebrew clang and lld against Homebrew's mingw-w64 runtime.

The workspace also builds natively on macOS (aarch64), for development. The Windows-only parts are gated with `cfg(windows)` and small stubs stand in for them: the text entry dialog is cancelled, a relaunch request stops the process, and the `translate` command reports that it needs Windows. A native build runs the tests of the portable code (formats, shader recompiler, PE analysis and most of the HLE layer); it cannot run a title, because the loader maps a Windows PE image into the process and calls Windows APIs. A few tests read their own test binary as a PE file or use Windows paths, so they are ignored there.

## Setup

**HybridMac** is set up by `Start.command`; what it builds, downloads and asks is in
[tools/einrichten/README.md](../tools/einrichten/README.md). It keeps everything outside of the repository. The rest of this section is
the original's: its `setup.sh` built into `target/`, where the scripts in `tools/macos` still look first. Any other Wine is named by `WINE=`.

Run `./setup.sh` from the top of the repository (the requirements are in the [README](../README.md#requirements)). It checks the Mac, installs the Homebrew tools, builds checksum-verified x86_64 GMP, Nettle, GnuTLS, FreeType and SDL2, builds CrossOver Wine into `target/wine-cx` (`tools/macos/build-crossover-wine.sh`), adds D3DMetal from the Game Porting Toolkit `.dmg` in your Downloads folder, and builds WinMac. The only manual step is downloading the toolkit from Apple. The first run takes about an hour and needs about 15 GB; later runs skip finished steps.

Wine built with a macOS 27 SDK used to crash on macOS 26 at its first start, in `server_pipe`: configure found `pipe2`, which only macOS 27 exports (of the 33 functions Wine's configure checks for, it is the only one that macOS 27 has and the macOS 26.5 SDK lacks). `build-crossover-wine.sh` tells configure that `pipe2` is missing, so Wine falls back to `pipe` and `fcntl`. A Wine that crashes this way has to be built again: remove `target/crossover/build` and `target/wine-cx`, then run `./setup.sh`.

### What `tools/macos/winmac.sh` does

Every launcher ends in `tools/macos/winmac.sh`, which takes `winmac.exe`'s arguments (`config`, `gpu-check`, `run --execute <exe>`, ...). It:

- uses `target/wine-cx/bin/wine` unless `WINE` is set, and stops if D3DMetal is not installed in that Wine;
- builds a minimal DXC front end over the `libdxcompiler.dylib` that D3DMetal ships (`tools/macos/dxc-d3dmetal.sh`) and sets `WINMAC_HELPER_DXC` to it, unless you set it yourself (see "The indirect argument clamp" below);
- signs Wine's loader ad hoc if it has no valid signature, because macOS services that check their caller, such as the Neural Engine behind MetalFX temporal upscaling, refuse an unsigned process; an unsigned loader leaves MetalFX on its spatial scaler;
- builds `winmac.exe` (with the `diagnostics` feature when `WINMAC_DIAGNOSTICS=1`);
- applies a switch set from `tools/macos/sets/<name>.txt` when `WINMAC_SET=<name>` is given (a variable already set wins over the set);
- uses `target/wineprefix-play` unless `WINEPREFIX` is set, sets `WINEDLLOVERRIDES` so Wine loads D3DMetal's `d3d12`, `d3d12core` and `dxgi`, and sets `ROSETTA_ADVERTISE_AVX=1` so Rosetta reports AVX and AVX2 to the title.

`tools/macos/winmac.sh gpu-check` needs no game files: it runs the renderer's own D3D12 device and feature checks, prints the result for each feature (`query failed` for a query that failed) and exits successfully when the device reports both mesh shaders and shader model 6.6. With `WINMAC_GPU=metal` there is no D3D12 device: then it loads the Metal bridge that `WINMAC_METAL_DLL` names and exits successfully when that has a Metal device.

### The launchers

- `tools/macos/play-main-mac.sh <exe> [winmac arguments]` sets the launcher's defaults and runs `winmac.sh run`. Each default has a comment in the script saying what it does and what it measured; any switch you set before running it wins. With `WINMAC_GPU=metal` it also sets the native Metal defaults and reads the lighting mode `RAYS` asks for: `tools/macos/rays.sh` (hardware ray tracing with `RAYS=1` or custom tracing replacements), `tools/macos/rays-compute.sh` with `RAYS=compute` (the title's own ray programs and eight bundled compute helpers), or neither with `RAYS=0` (the default without custom tracing replacements).
- `tools/macos/repro-native.sh <exe>` sets `WINMAC_GPU=metal`, the bridge built by `tools/macos/metal-bridge.sh` into `target/metal`, and the Series S profile (`WINMAC_CONSOLE=series-x` for Series X), then calls `play-main-mac.sh`.
- `tools/macos/bench-native.sh` and `tools/macos/score-bench.sh` time a run; see [REPRODUCE.md](REPRODUCE.md).

[tuning.md](tuning.md) says which launcher to pick and what each setting trades.

### D3DMetal 4.0 beta 3 or newer

Use the D3DMetal of Game Porting Toolkit 4.0 beta 3 or newer, not the D3DMetal 3.0 bundled with CrossOver 26.2 and 26.3:

- With D3DMetal 3.0 the title can stop about seven seconds in at its own assert, in a subsystem checked during start-up; with 4.0 beta 3 the same executable and profile reached the world. 4.0 beta 3 is not the only factor, though: the same assert has also been seen with 4.0 beta 3 on both profiles, so something else in a setup decides it too.
- D3DMetal 3.0 names the adapter `VirtualApple @ 2.50GHz` and refuses an empty pipeline library blob. WinMac asks for an empty library with a null pointer, so host pipelines are kept across runs on 3.0 too.
- D3DMetal 3.0 returns zeros when a 24-bit depth texture (`R24G8_TYPELESS` or `D24_UNORM_S8_UINT`) is filled by a copy or copied out, while a clear reads back correctly in a shader. 32-bit depth works. 4.0 beta 3 does not have this problem, and `a_depth_texture_written_through_unordered_views_reads_as_depth` passes there. The test stays as it is on 3.0 so the failure remains visible.

The older GPTK cask (Wine 7.7 with the D3DMetal of GPTK 1.1) gives a working D3D12 device and passes the shader tests, but its Wine is too old for the rest of WinMac: the console memory tests (xmem and DirectStorage) and the display test fail on it, and it lacks `WSAConnectByNameA`. A stock Wine 11 passes those, but D3DMetal crashes in `libsystem_pthread` on it, because D3DMetal needs Apple's or CrossOver's patched Wine. CrossOver's Wine built from source, with D3DMetal copied in, is the combination that works.

### Tests under Wine

```sh
WINEDLLOVERRIDES="d3d12,d3d12core,dxgi=b" tools/macos/test-wine.sh --workspace --no-fail-fast
```

`test-wine.sh` builds for `x86_64-pc-windows-gnullvm` and runs the tests under this checkout's Wine (`target/wine-cx`) unless `WINE` names another. The override makes Wine load D3DMetal's `d3d12`, `d3d12core` and `dxgi`, which the GPU tests need. The xtask policy test starts git from inside Wine, so run `cargo xtask policy` natively instead. Wine lacks three network exports (`WSAConnectByList`, `GetAddrInfoExA` and `WinHttpGetProxySettingsEx`), and WinMac fails those calls cleanly. Build-script regression checks for controller support (no controller or Wine build needed): `zsh tools/macos/tests/controller-build.sh`.

## Controls

Pads come from XInput (host slots 0 to 3). With `WINMAC_ONE_PAD=leaves`, which the launchers set, the title sees one pad: the keyboard, the mouse and every host pad drive it, the keyboard only while the title's window has focus (`crates/winmac-hle/src/modules/gameinput.rs`). A good second after the controller that is played with, the pad goes too, so that the title can pause; a controller that comes, in any slot, a key or a click brings it back (`gameinput_onepad.rs`). With `1` it never goes. With `0` each host pad is a device of its own and the keyboard drives a stand-in only while there is none; a title that keeps to the pad it started with may then answer to none after a pad came or went. The F10 settings menu has a Controls page that sets the mouse look speed in play ([tuning.md](tuning.md)).

### PC layout (`WINMAC_KEYMAP=pc`, set by the launcher)

Letters are the places of a US keyboard, by scan code: a French Z is W here, a German Y is Z.

Click the window to capture the mouse for the camera; F8 or Option+Esc gives the cursor back. So does a change to another app, until the window has the focus again; keys held at that moment are let go. The left and right buttons are the right and left triggers, each a full press.

The title knows no mouse, only a stick, and turns its camera by how far the stick is pushed: near the middle hardly at all, all the way out about 140 degrees
a second to the side and 0.6 times that up and down. Measured on foot, with the title's own settings as they come, at 8 to 25 frames per second, so roughly. In
between it goes with the third power of the way. `gameinput_look.rs` goes the way back: from how fast the hand moves to the place of the stick where the camera
turns that fast. So a point of the mouse is about 0.10 degrees at 1x, for a slow hand and a quick one, to the side and up and down. What the hand asks for above
the title's own limit, and before its camera has got to that speed, comes right after: for a quarter of a second at most on foot, 0.3 seconds with a weapon and
half a second on the map. On foot a hand that turns round leaves that behind, with a weapon and on the map the way back is taken from it. In a car it is the
same curve. While the player aims with a weapon the camera comes nearer and has another one: with a pistol 21 degrees a second at three quarters of the way and 93
all the way out, up and down 0.39 times that, and it needs almost half a second to get there. The layer takes that curve when the left trigger is held on foot and
the field of view that the title tells its upscaler with every picture has become narrow enough, and a point of the mouse then stays the same way over the picture.
That ends where the camera is twice as near as without aiming, as through a rifle's scope: the mouse gets no slower there. Where nothing tells a field of view (the
title's own FidelityFX upscales), the curve is the one on foot. A scope, other seats and another camera speed in the title's settings were not measured. The stick
of a controller is not touched by any of this.
`WINMAC_MOUSE_CURVE=0` is the mouse as before.

| Key | Pad input |
|---|---|
| W / A / S / D | Left stick (Left Alt, which is the left Command key of a Mac keyboard, walks) |
| I / J / K / L | Right stick (camera) |
| Space, Enter | A |
| Left Ctrl, C, Backspace | B |
| R | X |
| F, E | Y |
| Tab | Left shoulder |
| Q | Right shoulder |
| Left Shift, Right Shift | Left stick click |
| Z, middle button | Right stick click |
| V, M | View |
| Esc, P | Menu |
| Arrow keys | D-pad |
| Left button / right button | Right trigger / left trigger |
| O / U | Right trigger / left trigger, without a mouse |

At the wheel the driving keys take over: W is the right trigger (gas), S the left one (brake), E the left stick click (horn), the left mouse button the right shoulder (shooting from a car) and the right one nothing. The title only knows a pad and says nothing of the seat to the outside, so the layer looks where the title itself keeps the answer (`crates/winmac-hle/src/seat.rs`), at every reading of the pad: from the player's figure to the vehicle, from there to who sits at its wheel. The places are a title profile's (`[seat]`; Setup's title notes have it). At the wheel of anything that does not fly the driving keys are on after 100 ms, and everywhere else, on the map and in the title's menus the walking keys are. No single look changes that. A gap in the looks up to 250 ms on foot, 600 ms beside a driver and 2 s without an answer passes, and a pause leaves things as they were; but from the first look on that finds the player on foot W, S and the left mouse button do nothing, because gas is a shot there. F, which gets out, ends the gas at once, and it is back after three seconds if the player still sits there. The log has a line with `seat:` for every change and for every gap.

G and F5 switch by hand, and that counts until the player sits somewhere else. The first G within five seconds after the keys went on by themselves only says which are on: it may be habit. Without `[seat]`, or with `WINMAC_SEAT=0`, G is the only switch, and F or a pad ends the driving keys. A notice at the top of the picture says which keys are on when G is pressed, and once at the wheel.

On the title's map Tab and Q change the page, and Space and Enter set a destination. The mouse moves the crosshair, about as far as the pointer would go over the
screen, a left click sets the destination and the wheel zooms. This is on where `[seat]` of a title profile says whether the map is open. With `WINMAC_MAP_MOUSE=1`
([tuning.md](tuning.md)) it is on without that too, and then the draws of the frames after V, M, Esc or P tell of the map (`gameinput_map.rs`); W and S move the
crosshair there also where G has put the driving keys on. With `0` the mouse is the right stick on the map as elsewhere.

The title puts its actions on other buttons in its control scheme "Classic". With `control_scheme = classic` (F10, Controls page) Shift is A, Space X, Left Ctrl and C the left stick click and R B, so each key still does the same.

The game's own hints can show these keys in place of the Xbox buttons (`WINMAC_PROMPTS=keyboard`, **Button symbols** in the window), or PlayStation's
symbols (`playstation`), or Nintendo's (`nintendo`). `apps/winmac/src/prompts.rs` gives the game a redrawn copy of the one movie it draws them from, and `crates/winmac-game/src/prompts`
draws it. Both need the section `[prompts]` of the title notes, and `[prompts_live]` for symbols that change while they are on the screen. They always show what counts now:
the player's own keys and buttons, the control scheme, and with `WINMAC_PROMPTS_FOLLOW=1` the device that was used last. The interface loads that movie once for
each of its parts and keeps it, so each symbol of the copy asks a few times a second which sign it should show (`crates/winmac-game/src/prompts/script.rs`), and
the layer answers. Where that is not possible, what the game loads from then on is right. A key is only drawn if it presses its button on foot and with the driving
keys: with `classic` X and the left stick click have none.

**Keys of one's own** (`WINMAC_KEY_BINDINGS`, [tuning.md](tuning.md)). Every action of this layout can be put on other keys and mouse buttons, on foot and at the
wheel apart. The table above stays as it is: `gameinput_bindings.rs` turns what is held down into the keys that the table has for the same action, and only then
the table is asked. So Classic, the driving keys that go on by themselves and G go on working, and without such keys nothing is turned into anything. The keys
are named by their places on a US keyboard: `A` to `Z`, `0` to `9`, `Minus Equal BracketLeft BracketRight Backslash Semicolon Quote Backquote Comma Period Slash
IntlBackslash`, `Space Enter Tab Backspace Escape CapsLock`, `LeftShift RightShift LeftControl RightControl LeftAlt RightAlt` (the two Alt keys are a Mac's Command
keys), `ArrowUp ArrowDown ArrowLeft ArrowRight`, `Insert Delete Home End PageUp PageDown`, `F1` to `F6`, `F11` to `F19`, `Num0` to `Num9`, `NumAdd NumSubtract
NumMultiply NumDivide NumDecimal`, and for the mouse `MouseLeft MouseRight MouseMiddle Mouse4 Mouse5 WheelUp WheelDown`. The number pad's Enter is Enter, and a
Mac's Option keys never get here. Backquote and IntlBackslash are the keys beside the 1 and beside the left Shift; which is which goes by the scan code.
F7 to F10 are the layer's own. Escape, Enter and Backspace always remain pause, confirm and back. The file may give a key to two actions, then it does both.
What is held while the keys change goes up at once and is nothing until it has been let go. A key still held from getting in, or from a menu, does not get out
again when the driving keys go on. On the title's map the mouse stays what it is, and scripted keys
keep the old table. With such keys the game's hints name the one that counts now, on foot or at the wheel (`prompt_keys`), and a direction of the pad has one too where
its arrow key is not it any more.

### Legacy layout (`WINMAC_KEYMAP=legacy`, or no `WINMAC_KEYMAP`)

Scripted key presses (`WINMAC_KEYS`) always use this table.

| Key | Pad input |
|---|---|
| W / S | Left stick up / down |
| A / D | Left stick left / right |
| I / K | Right stick up / down |
| J / L | Right stick left / right |
| Z | Left trigger |
| C | Right trigger |
| Enter | A |
| Backspace | B |
| X | X |
| Y | Y |
| Arrow keys | D-pad up, down, left, right |
| Q | Left shoulder |
| E | Right shoulder |
| F | Left stick click |
| H | Right stick click |
| Esc | Menu |
| Tab | View |

### Game controllers

HybridMac's launcher does not need Wine for controllers. It sets `WINMAC_CONTROLLER=dualsense` and `WINMAC_NATIVE_PADS=any`, and `tools/macos/dualsense.m` reads every controller that Apple's GameController framework has a gamepad's profile for: a DualSense first, then the one that is used. When that one goes and nobody has used any of the others yet, the title is told, and gets the first of them that somebody uses. A, B, X and Y go by their place, Options and Share of a DualShock 4 are Menu and View, and its touchpad is View too. Rumble goes through CoreHaptics where the framework offers it; the triggers of an Xbox controller do not rumble. Only a DualSense was tried with the title. DualShock 4, Xbox and unknown controllers were tried as stand-ins (`tools/macos/tests/dualsense.sh`), not as real devices.

The triggers of a DualSense do something only while something happens. The title works out what they are to do, resistance and vibration, and drops it where it has the controller in hand: an Xbox controller cannot do it. With `[pad_effects]` in a title profile WinMac takes it from there (`apps/winmac/src/pad_effects.rs`, `gameinput_triggers.rs`). The title says an effect once, when it begins, and says so once when it is over; in between it counts. On foot without a weapon both triggers are free. A car that stands has the lightest pressure on the whole way of both: that would be there all the time without anything happening, so it is left out. At the wheel, where the title says nothing of the gas, R2 has a gentle stop on its way while it is pulled, which the title does not have. That needs `[seat]` as well, which knows who is at the wheel. No trigger stays hard: in a pause, on the map and in the settings menu both are free, and the bridge ends after a quarter of a second what it is not told again, and at once when another controller comes, the app goes to the background or the game ends. macOS keeps what a trigger does outside of the program that said it, so after a crash nobody would take it back: the launcher does, after every end of the game (`tools/starter/kern/loslassen.py`), in a process of its own that nothing waits for. As it comes everything is as strong as the title says: a DualSense has eight strengths, and the title counts in the same ones. `starter.py controller set dualsense.resist.left 40` makes L2 weaker, `dualsense.trigger off` ends all of it, and `dualsense.rumble off` ends the rumble. Without `[pad_effects]` or without a DualSense nothing is different from before.

What macOS knows is up to macOS. In the property lists of 27.2 its drivers name, among others, these controllers of Sony and Microsoft by product ID. That is read, not tried:

| Controller | Product IDs | Where |
|---|---|---|
| DualShock 4 (`054c`) | `05c4`, `09cc` | `AppleGameControllerPersonality.kext`, which names no connection |
| Xbox Wireless Controller (`045e`) | `02e0`, `02fd`, `0b20` | the same |
| Xbox Series X Wireless Controller | `0b13`, `0b23`, `0b4f` | the same |
| Xbox Elite V2 | `0b02`, `0b05`, `0b22`, `0b3c` | the same |
| Xbox 360, One S, Elite V2 and Series X with a cable | `028e`, `02ea`, `0b00`, `0b12` | `XboxGamepad.dext`, a driver for USB |

An Xbox One controller that has another product ID on its cable is in none of these lists.

**Settings of one's own** (`WINMAC_PAD_SETTINGS`, [tuning.md](tuning.md)) are for a kind of controller: `dualsense`, `dualshock4`, `xbox`, `nintendo` or `other`. What a controller is says macOS (`ds_kind_of` in
`tools/macos/dualsense.m`), and on the way through Wine its product ID. `gameinput_padmap.rs` puts them between a controller's reading and everything that is done with it for the title. The buttons
of the controller go by their place: `South East West North L1 R1 L2 R2 L3 R3 Up Down Left Right Create Options Touchpad Share Paddle1 Paddle2 Paddle3 Paddle4`, where `Create` is the small one on the left (View, Share,
minus) and `Options` the one on the right (Menu, plus). Each can be one of the title's: `A B X Y LB RB LT RT LS RS Up Down Left Right View Menu`, or none.

| Line | What it says |
|---|---|
| `dualsense.both.R1=RT` | What the button does everywhere. Nothing behind the `=`: nothing |
| `dualsense.foot.R1=RB`, `dualsense.car.R1=LS` | The same only on foot, or only at the wheel, by the same answer that switches the driving keys. In the title's menus and on its map `both` counts |
| `xbox.vibration=60`, `dualsense.buzz=0` | How much of the title's rumble arrives, in percent, in the handles and in the triggers |
| `dualsense.resist.left=20`, `dualsense.resist.right=20` | How strongly the triggers of a DualSense push back, in percent |
| `dualsense.light=#0040FF` | The light of a DualSense or a DualShock 4; `off`, or `auto` for the launcher's |
| `xbox.swap=1`, `xbox.invert=1` | The sticks change places; the camera goes up where it went down |
| `xbox.dead.left=0.1`, `xbox.dead.right=0` | A dead zone for this stick alone, up to 0.4, in place of `WINMAC_STICK_DEADZONE` |
| `xbox.rest=0.02,0,0,-0.01`, `xbox.reach=0.95,1` | Where the axes rest (left x and y, right x and y), and how far each stick goes |

In Terminal, where `both` may be left out:

```sh
./Start.command controller                                    # what each button does; a * marks what somebody changed
./Start.command controller set dualsense.R1 RT                # R1 is now RT: shoot on foot, gas in a car
./Start.command controller set dualsense.car.Touchpad LS      # only in a car: the horn on the touchpad
./Start.command controller set xbox.vibration 50              # half as much rumble
./Start.command controller reset dualsense.R1                 # as it comes again; with a kind alone all of it, with nothing everything
```

A trigger that does what a button does is down from half of its way on and up again below 0.4, and a button on a trigger pulls it all the way. A button that is held keeps what it does until it is let go, also when the settings change or
the player gets into a car meanwhile. The settings menu (F10) and the chord for first person go by the buttons themselves, so nobody can lock themselves out. As they come the touchpad is View, and Share and the paddles do nothing; while one of these
does something, macOS is asked not to take a picture with Share. The legend in the picture (`WINMAC_INPUT_GUIDE`) stays away while one of its eight buttons is somewhere else. Share, the paddles and Nintendo's controllers were tried as stand-ins only.

Steam turns a controller into a mouse and keys for the desktop while it runs beside a game that is not its own. The title would then get the left stick twice, as
the stick and as arrow keys, which are the D-pad here. So an arrow key that goes down while the left stick points its way does not count until it is let go
(`gameinput_echo.rs`, `WINMAC_PAD_ECHO`), and while `dualsense.m` reads the controller the bridge leaves out what a process named Steam makes, by the number of
the process in the event.

macOS itself can make a stick the D-pad: System Settings, Game Controllers, in a profile, for every game at once. A player's video shows that with two controllers, and
with such a profile put in for a test a DualSense and a Switch Pro Controller did the same here. Nobody can walk then, so a stick stays a stick for the title
(`ds_sticks_stay` in `tools/macos/dualsense.m`, `WINMAC_PAD_STICKS`) and on the page Controls, which says so. Everything else that is set there counts. Where the D-pad is
still the D-pad as well, both arrive as one: the larger value counts. The D-pad gives all or nothing and a stick everything in between, so what the thumb begins with
decides until it lets go. The way through Wine takes a stick as macOS gives it.

The rest of this section is about the way through Wine and XInput, which the launcher calls "Controller (backup)".

Run `./setup.sh` again to add controller support to an older install, then reconnect the controller and restart the title. Setup builds checksum-verified x86_64 SDL2 2.32.10 (controller, joystick and haptic support, without audio, video or rendering) and rebuilds Wine's HID bus. No game files or saves need to change.

Wine's HID bus delegates gamepads to SDL; building it with `--without-sdl` can leave even an Xbox pad invisible to XInput. SDL supplies the controller mappings and macOS GameController support. A controller must first be recognized by macOS. The keyboard stand-in above remains available when no pad is connected.

Tested: a wired Xbox 360 adapter (045e:028e) on an M1 Max (buttons, D-pad diagonals, sticks, triggers, rumble and menu input) and a wireless Xbox controller. The launcher sets `WINMAC_PAD_RUMBLE=0`; `WINMAC_PAD_RUMBLE=1` turns rumble on. An Xbox One S or Elite 2 controller that connects over Bluetooth LE but gives the title no input may need the optional `WINMAC_WINE_XBOX_BLE=1` build (see the switch reference).

PlayStation pads (Sony, vendor 054C) need one registry value in the title's Wine prefix as well. For a DualShock 4 or DualSense, Wine's HID bus prefers the raw HID device over SDL's (`is_dualshock4_gamepad` and `is_dualsense_gamepad` in `dlls/winebus.sys`), and the raw device is not a gamepad to XInput, so the pad stays invisible even with SDL. Tell the bus to leave the pad to SDL, with the title not running:

```sh
WINEPREFIX=<the title's prefix> target/wine-cx/bin/wine reg add \
  "HKLM\System\CurrentControlSet\Services\winebus" /v DisableHidraw /t REG_DWORD /d 1 /f
```

`tools/macos/winmac.sh` uses `target/wineprefix-play` unless `WINEPREFIX` is set. `DisableHidraw` turns the raw HID bus off for every device. The narrower choice, not tested, is the DWORD value `Hidraw` = 0 in the key `HKLM\System\CurrentControlSet\Services\winebus\Devices\054C/09CC` (one pad model; `Devices\054C` covers every Sony device). Undo with `wine reg delete "HKLM\System\CurrentControlSet\Services\winebus" /v DisableHidraw /f`.

With `DisableHidraw` = 1 and SDL2 2.32.10 in Wine's HID bus, a DualShock 4 (054C:09CC) shows `creating non-hidraw device 054c:09cc` in a `WINEDEBUG=+hid` trace, is connected in XInput slot 0 on the USB cable, and moves the player character and the camera in play over Bluetooth. A DualSense (054C:0CE6) works the same way on an M4 Max. Rumble on PlayStation pads is not tested.

The build stamp includes SDL2, so setup upgrades existing installs once. Wine's configure must find SDL2 or the build stops. The shared library is installed with `install` rather than overwritten in place, so Rosetta does not keep an old cached code signature.

## CrossOver's Wine is patched

`tools/macos/build-crossover-wine.sh` applies the patches in `tools/macos/patches` to CrossOver's source.

### `wineserver-view-tree.patch`: memory views in a tree

Wine's server keeps a process's memory views in a list and walks the list on every map and unmap request (WineHQ bug 60868). The patch also keeps them in a red-black tree by base address, so those requests take O(log n). The protocol is unchanged. On an M5 Pro with 20,000 live views, a remap pair took 105 to 124 µs on CrossOver's server and 30 to 32 µs on the patched one (six rounds each), and the whole Wine test suite passed with the patched server.

### `ntdll-skip-host-mappings.patch`: thread stacks past host mappings

To find room for a new thread's stack, Wine's `try_map_free_area` tries an address and, if something is mapped there already, moves on by one 64 KiB granule. Memory that the host maps outside Wine, such as Metal's, looks free to Wine, so the search stepped through gigabytes of it one granule at a time with `virtual_mutex` held, and every page fault, `VirtualQuery`, `VirtualProtect` and `GetWriteWatch` of the other threads waited for that lock. On an M3 Max with the Series S profile each thread the title made took about 2.5 s, and the intro ran at 0.1 fps with frames of 7.6 s; stack dumps showed one thread in `NtCreateThreadEx` → `virtual_alloc_thread_stack` → `map_view` → `try_map_free_area` → `mach_vm_map` and the others waiting for `virtual_mutex`.

With the patch, a failed address asks `mach_vm_region` for the mapping in the way and moves past it. Every address it skips overlaps that mapping, so no free area is missed. The same intro runs at 20 to 30 fps, and the longest wait for the lock fell from 2.5 to 7 s to 27 ms. World frames with the Series X profile are unchanged: the title does not make threads there at that rate.

`WINMAC_WINE_ADDR=1` (off by default, not measured on a Mac) avoids those scans on an unpatched Wine as well: under Wine `xmem::low_guards` leaves 2.75 GiB of bottom-up slack below 4 GiB (keeping the top ~1 GiB below 4 GiB reserved for 32-bit `XMemVirtualAlloc` requests; `WINMAC_LOW_GUARDS=0` disables the low-address guards), and DirectStorage's whole-section and fallback `xmem` views ask for addresses at or above 2 TiB through `MapViewOfFile3`.

### `coreaudio-follow-default-output.patch`: sound follows the default output

CrossOver's `winecoreaudio.drv` opens each playback stream on the output device that was the default when the stream started (`kAudioUnitSubType_HALOutput` pinned to that `AudioDeviceID`). Plugging in or taking out EarPods, connecting AirPods, or picking another output in Control Center then leaves the title playing to the old device, or to none, until it is restarted. With the patch a playback stream opened on the default device uses `kAudioUnitSubType_DefaultOutput`, which CoreAudio moves to the new default device and resamples on its own; the stream's latency, stream and volume queries ask the unit which device it is on now. A stream opened on a device that is not the default stays on that device. `WINMAC_AUDIO_FOLLOW_DEFAULT=0` gives the pinned behaviour back.

The title's sound reaches macOS's screen recorder (`screencapture -v -A` and ScreenCaptureKit, in a whole-display capture and in a capture of the title's app alone) when **Include System Audio** is ticked in the Options menu of Cmd+Shift+5. ScreenCaptureKit lists the title as an app named `wine` with no bundle identifier, so a recorder that offers apps to pick by bundle identifier (OBS's per-application audio, for one) may not offer it: record the whole display's audio there instead.

### Rebuilding after a patch changes

`./setup.sh` compares a stamp of the patches with `target/wine-cx/.winmac-patches`. A Wine built before a patch was added or changed, or before SDL2 support, gets only its server, `ntdll.so` (ntdll's Unix library), `winebus.so` (the HID bus) and `winecoreaudio.so` (the CoreAudio driver) rebuilt and installed, which takes a few minutes, because `make install` would put Wine's own DLLs back over D3DMetal's, and D3DMetal replaces none of those four. A patch that changes anything outside `server/`, `dlls/ntdll/unix/` and `dlls/winecoreaudio.drv/coreaudio.c` needs a new Wine: remove `target/wine-cx` and run `./setup.sh` again.

`tools/macos/patches-optional` holds patches applied only on request (`WINMAC_WINE_XBOX_BLE=1`, below).

## D3DMetal: differences and workarounds

### Run-time HLSL under Wine

Under Wine, `D3DCompile` is Wine's HLSL compiler (vkd3d-shader). In CrossOver 26.3's Wine it differs from Microsoft's compilers in four ways that matter here:

- It ignores `[RootSignature]` (warning W5302) and writes no root signature into the bytecode, so `CreateRootSignature` on that bytecode fails with `E_FAIL`. Run-time compute shaders are built with `compute::pipeline` in `winmac-gpu`, which serializes the root signature itself.
- `RWByteAddressBuffer` has no `Load`, and `RWStructuredBuffer` stores are not implemented. The depth converter in `twin.rs` reads its scratch buffer through a structured view and writes it through a raw one.
- Shader model 5.1 resource arrays are not implemented, bounded or unbounded (`E_NOTIMPL`), and `NonUniformResourceIndex` is not defined. So `lists_share_a_table_and_copies_keep_their_views` and the memory test skip under Wine. Embedding FXC's bytes instead is ruled out by the repository's policy check, which refuses long runs of embedded hex outside `shaders/replace/` ([asset-policy.md](asset-policy.md)).
- It still compiles plain `cs_5_1` shaders, and D3DMetal runs their bytecode.

### The indirect argument clamp

The argument clamp (`winmac-gpu/src/indirect.rs`) has a 64-thread form that neither CrossOver's `d3dcompiler` (E5005 on `RWByteAddressBuffer.Load`) nor any `dxcompiler.dll` under Wine can build. Without a DXC, WinMac falls back to a one-thread form (`WORDS_SOURCE`) that reads its buffers through structured views and charges every record in a single thread, with the same results. `tools/macos/winmac.sh` builds the 64-thread form at build time with the DXC that D3DMetal ships, which signs its output.

With a DXC of your own, set `WINMAC_HELPER_DXC` to a native DXC executable, or use the Wine wrapper with an x64 Microsoft DXC distribution. The compiled shader stays in Cargo's build output:

```sh
export DXC_WINE="$WINE"
export DXC_EXE="/absolute/path/to/dxc.exe"
export WINMAC_HELPER_DXC="$PWD/tools/macos/dxc-wine.sh"
cargo build --locked --target x86_64-pc-windows-gnullvm -p winmac
tools/macos/test-wine.sh -p winmac-gpu --lib hardware_uses_precompiled_clamp -- --ignored
```

Keep the compiler and its companion DLLs together. DXC signs its output (the digest in the container header and the digest in the `HASH` part, which D3DMetal uses to find compiled shaders) only when `dxil.dll` sits next to `dxc.exe`. Without it both digests are zero, and zero digests make unrelated shaders run each other's code (next section). The runtime therefore checks the compiled clamp when it loads it, sets both digests from the program if they are zero, and logs when it had to. The ignored test runs the precompiled clamp and the runtime-compiled one on the same records and compares every word they write. On success the runtime logs `argument clamp: using precompiled 64-thread shader`. Without a configured compiler, or if the device rejects the compiled shader, the runtime compilation paths remain.

### D3DMetal's shader cache needs unique shader hashes

D3DMetal keeps a compiled-shader cache for each executable, in `$(getconf DARWIN_USER_CACHE_DIR)d3dm/<exe name>/shaders.cache`. It finds shaders by the DXIL container's shader hash (the `HASH` part), apparently together with the shader's length: two shaders collide only when their lengths match. With the same hash in every container, two different shaders of the same length share a cache entry and the one compiled second runs the first one's code, on every later run too, since the cache is on disk. In the tests this showed as `v_min_f32` and `v_min3_f32` returning +0 where the console gives -0 (each minimum shader is the same length as the maximum built just before it), and `v_cmp_class_f16_matches_rdna2` failing whenever the max/min test ran before it.

`container::shader_hash` writes the MD5 of the program into the `HASH` part. Cache entries written under an all-zero hash are never looked up again, so old caches need no cleaning.

### Formats

- D3DMetal has no Metal format for `R10G10B10_XR_BIAS_A2_UNORM`. It refuses any castable format list that names it, and creating a texture in that format stops the process in Metal's validation.
- It also refuses any list that names the packed formats `R8G8_B8G8_UNORM` and `G8R8_G8B8_UNORM` (68 and 69). Without castable formats, each format of one memory needs its own host texture, and a run on a 16 GB Mac grew to 6.9 GB of host textures and ran out of GPU memory.
- `castable` leaves all three out, so textures of one memory share one host texture. D3DMetal 4.0 beta 3 takes all 96 lists `castable` makes, checked by creating each format's texture with its list.
- D3DMetal rounds float depth down when it stores 24-bit depth (a clear to 0.5 stores 8388607, not 8388608), where Windows GPUs round to nearest. Apple GPUs have no 24-bit depth format, so D3DMetal keeps it as 32-bit float. The depth test clears to 0.75, where both roundings agree.

### R32G32B32 typed buffer views

D3DMetal 4.0 beta 3 reports support for `R32G32B32_FLOAT`, `_UINT` and `_SINT` typed buffer SRVs, but reads them as `R32G32`: later elements shift and z is zero. Under Wine, WinMac backs these views with a cached 16-byte-element copy of the source shadow (`widened.rs`). The copy keeps the title's 12-byte stride and supplies a format-correct w (`1.0f` bits for FLOAT, integer `1` for UINT and SINT). It refreshes with the source shadow, and views of the same range and w share one copy.

This is a separate host copy, so a buffer or UAV barrier also records a GPU widening copy for the live cached views that overlap UAV writes before it. The copy reads the shadow the UAV wrote, so raw aliases also reach an off-element SRV's exact copy; heap-indexed writes use the ranges their views can reach. A view made after the barrier is brought current before its first read. Widened buffers have explicit host states and return to common when the list closes. Only overlapping views are copied, and the title must still issue the normal UAV barrier between a write and a read.

For UAVs, D3DMetal 3.0 (CrossOver 26.3, M1, macOS 27.0.1) answers `CheckFeatureSupport(D3D12_FEATURE_FORMAT_SUPPORT)` for the three formats with `Support1=0x3`, typed UAV support included, but `CreateUnorderedAccessView` then logs `VK_ERROR_FORMAT_NOT_SUPPORTED` and aborts in Metal's `MTLPixelFormatInvalid` alignment assertion before it returns. `CreateUnorderedAccessView` returns `void`, so no result check after the call can prevent this. Under Wine, `buffer_uav` refuses typed three-channel 32-bit UAVs before creation: its caller installs the null `R32_UINT` buffer UAV, keeps no host resource and leaves the write mark clear. Raw and structured views are unchanged. On native hosts the code checks typed-UAV format support and device health before and after creation, and a removed device is rejected without a kept descriptor or mark. The guard also applies on D3DMetal 4.0, where it has not been measured; do not narrow it without measuring.

### Other differences found by the tests

The tests skip only the affected checks under Wine, so the rest of each test still runs.

- **64-bit image atomics.** D3DMetal reports `AtomicInt64OnTypedResourceSupported` and `AtomicInt64OnDescriptorHeapResourceSupported`, but its 64-bit atomics leave every texel at zero (`image_atomics_of_64_bits`). The title's alpha prepasses use them. Under Wine the translator emulates them; see "64-bit atomics through locks" below.
- **Sample bias in compute programs.** D3DMetal ignores the bias of a sample in a compute shader: a bias of 1 reads level 1 where the console reads level 2. Under Wine the translator runs those samples as gradient samples with the quad gradients scaled by `2^bias` (`Options::bias_as_gradients`; `WINMAC_BIAS_AS_GRADIENTS=0` or `1` overrides). Pixel shaders keep the plain biased sample. On the native Metal backend, `WINMAC_METAL_NATIVE_SAMPLES=1` leaves biased compute samples to Apple's converter instead, since the gradient rewrite's fine derivatives are wrong where compute threads are not quads and across a cube's faces.
- **Depth bounds.** D3DMetal reports `DepthBoundsTestSupported` and does not apply the test (Metal has none). Under Wine `Host::depth_bounds_supported` is false, so pipelines are made without bounds and one warning says so.
- **Marked write shaders.** Wine's HLSL compiler cannot build the shader of the `marked_subpage_uav_*` and `marked_unaligned_root_uav_*` tests (an interlocked write into a byte address buffer), so they skip under Wine.
- **Root signature blobs.** D3DMetal accepts a truncated root signature blob and crashes on garbage, where Windows returns `E_INVALIDARG`, so `malformed_blobs_are_rejected_by_the_host` skips under Wine.
- **Pipeline library blobs.** D3DMetal accepts any pipeline library bytes, so the cache file carries a mark and a checksum that WinMac checks itself.
- **Uploads into title memory.** VirtualQuery cannot see D3DMetal's mappings under Wine, so an upload queued as a copy into title memory was skipped. It is queued as a fill of the list's upload memory instead.
- **Hard links.** `a_kept_blob_past_the_link_limit_is_copied` needs NTFS's limit of 1024 links to a file. APFS has no such limit, so the test skips where the 1025th link succeeds.
- **Gather positions.** D3DMetal's gather rounds the position as the console does, but from u × size taken in f32, where the console takes the exact product. It starts a texel over on all 12 lanes of `gathers_at_a_level_match_the_hardware` where the two products fall on either side of a texel's threshold. WinMac's gathers at a level follow the console, but its level-0 gathers are the host's own, so the test accepts either result.
- **Size queries on writable images.** D3DMetal answers the undefined level DXC writes for a size query on a writable image with a size of 0. In the shadow min/max program that gives one flat value and 16x16-tile edges on sun shadows; `WINMAC_UAV_SIZE_LEVEL0` (by default for that program: the title profile's `[shaders]`) asks for level 0 instead.
- **`WriteBufferImmediate`** writes nothing, and GPU timestamps read 0.

### 64-bit atomics through locks

Under Wine the translator emulates 64-bit image atomics (`Options::atomic_locks`, the module notes' "Atomic locks"; `WINMAC_ATOMIC_LOCKS=0` or `1` overrides): the lanes of a wave take turns in a loop over lane indices, and in its turn a lane takes a 32-bit lock word, reads the texel, writes the result and frees the lock.

Two simpler forms fail under D3DMetal: lanes of one wave spinning on each other's locks never finish, and `WaveIsFirstLane` and `WaveReadLaneFirst` inside a divergent loop return other lanes' values.

The spin is bounded, so a lock nobody frees can never hang the GPU: 2^22 tries in compute and mesh shaders, which macOS never ends for running long, and 65536 in pixel shaders, whose draws macOS ends after about 50 ms. A lane past the bound goes on without the lock and can lose its update (65536 tries in compute under heavy contention lost adds in 2 of 100 runs of 2,048 groups adding into one texel). A shader the GPU ends while one of its lanes holds a lock never frees it, so after a submission the GPU ended WinMac frees every lock. D3DMetal can also end one command buffer (macOS ends a compute command buffer of about 500 ms when WindowServer needs the GPU) while the submission still reaches its end; then nothing frees the locks unless `WINMAC_FREE_LOCKS=1`, which frees them after every submission in which lanes gave up (off by default; a 5-second `free locks` line counts give-ups and lock words found taken). Each lane that gives up adds one to a count after the lock words, and WinMac logs `lanes gave up waiting for a 64-bit atomic's lock` with the total, so a run shows whether the bound is ever reached.

Taking turns alone cost about 6 s of a 7.4 s world frame on an M2 Pro, almost all of it in the alpha prepasses' 64-bit `umax`. **Rounds**, on by default wherever the locks are (`WINMAC_ATOMIC_LOCK_ROUNDS=0` goes back to the turns alone), make every lane of a wave first try its lock once in each of four rounds, all at once, so lanes whose locks differ do not wait for each other; only lanes still not done take turns, and a wave whose lanes all finished skips the turns. No lane waits on a lock inside a round, so lanes of one wave still never wait for each other's locks. A wave's 64-bit `umax` on distinct texels takes 29 µs in turns and 6 µs in rounds on an M5 Pro (`atomic_lock_rounds_timing`, ignored, run under Wine). In the title the rounds took a world frame from 7.9 to 2.5 s on an M2 Max, from 5.29 to 0.71 s on an M4 Pro and from 2.9 to 0.88 s on a 16 GB M4, and the GPU resets and queue recoveries seen with turns stopped. In pixel programs the rounds leave helper lanes out: their atomics are discarded, so they could never take a lock, and in their turn they would spin to the bound.

`WINMAC_ATOMIC_UMAX=1` (opt-in, only with the rounds) uses what the prepasses' one operation is: a glc-clear `umax` needs no old value and the maximum is associative, so the wave first folds each texel's lanes to their maximum key, in registers, and one representative per group runs the rounds and the turns. A wave whose lanes meet on one texel locks once instead of 32 times. A glc-set `umax` reads its old value, so it keeps the general form. The result is exact: the representative applies the group's maximum key, which equals every member's contribution in any order. The cost was never lanes waiting on locks but the serialized sections themselves, which the reduction cuts at every shape, ties included.

### 64-bit maxima in raster order (`WINMAC_HAIR_ORDER`)

On the native Metal backend an M3 and later do the 64-bit atomics on images themselves (`WINMAC_HAIR_ATOMIC64`, `winmac-gpu/src/hair_atomic.rs`). An M1 and an M2 take the raster order instead of the locks above. Every Apple GPU can put the fragments of one pixel in order: the second one waits, without turning, until the first is through. So the program can read the texel, compare and write, and no other fragment gets in between. No one gives up, however many layers there are.

`winmac-gpu/src/hair_order.rs` makes such a program from the translation without locks, which `WINMAC_HAIR_ATOMIC64` uses as well. It rewrites the finished DXIL: the image becomes a rasterizer ordered view of two 32-bit numbers, and the atomic becomes a load, a 64-bit comparison and a store behind a branch. Everything else stays, and no other image or buffer gets an order. The translator is not touched, so no translation in the cache changes.

**What the order covers** ([Apple's talk on it](https://developer.apple.com/videos/play/tech-talks/605)): fragments at the same x and y, in the same sample and the same layer, within one render pass. A program keeps its locks where that is not enough:

- It is a compute program, it reads the old value, or it does something else than a minimum or a maximum.
- It writes another texel than the one it is drawn at.
- Its pipeline has several samples a pixel, or draws each primitive into a layer of its own.
- Metal makes no pipeline of it that way.

A lock and an order do not know of each other. So a pipeline that keeps its locks draws in a pass of its own, with a barrier before and after (`MetalPipeline::locks_alone`). Passes wait for each other through the bridge's fences and barriers, and draws and compute programs are never in one encoder.

**What Apple's converter makes of it.** Before each access to an ordered view it writes four bytes through an address, and that address has the raster order group. It takes the address from fragment buffer 5, and its manual asks for address 0 there. So the bridge binds eight zero bytes at 5, once for a Metal 4 queue and at the start of each pass before Metal 4. The switch reaches the runtime and the bridge as one variable, and both have to know it: use the two from the same version.

**Where a fragment waits.** The converter reads that address from a buffer of addresses. Apple's compiler then makes the fragment wait early, often in the first third of the program, and lets the next one go on at the end (seen in what it makes for an M1 and an M2). So a large part of the program is in order, not only the read, the comparison and the write. That is still exact, and mostly it makes no difference: nearly all of these programs have the early depth test and can discard their pixel at the end. Then the compiler lets the fragments of one pixel run one after the other from the first instruction on, with locks as well. With locks they waited for other pixels: 65,536 locks serve all texels of all images. In the few other programs the order alone keeps the fragments apart. Small programs of ours of that kind, outside the game, drew wrong pixels without it and none with it, on an M1 (Metal 3 and Metal 4) and on an A15 (Metal 3).

The log says `WINMAC_HAIR_ORDER: 64-bit minima and maxima on images in the GPU's raster order, not by locks` once, with `on=true` or `on=false`, and later `WINMAC_HAIR_ORDER: programs with 64-bit image atomics` with how many go in order (`in_order`), how many keep their locks (`with_locks`), and how many pipelines keep them although their program goes in order elsewhere (`pipelines_with_locks`). Each program and pipeline that keeps its locks has a line of its own that says why.

### Host view heaps are filled with other threads' submissions held off

Under Wine on D3DMetal, a list that one thread submits while another thread fills a new host view heap can lose its views: its shaders' writes are dropped and its reads give zeros, whatever heap the list binds. Each host view heap has 2,359,296 slots, and `HostHeap::fill_null` makes every one null with 36 copies of 65,536 null views, which takes 30 to 50 ms on an M5 Pro.

A texture that a dispatch wrote in that time read back as zeros, through the copy engine too, and in fresh lists, with fresh pipelines or with the views made again. It took writes again by itself 31 to 49 ms later, once the fills had ended. Skipping the fill, or holding submissions off while a heap is made and filled, stopped it; holding them off only while its upload buffers were made did not. A standalone D3D12 program (16 threads writing and reading textures while 3 or 4 others made and filled heaps of the same size) did not reproduce it, so something else WinMac does is needed as well.

So `Host::quiet` holds the submission lock while a view heap is made and filled (`HostHeap::new`, and the first `Heap::host` of a title view heap, which also writes the views queued before it). The fill waits for the submission running then, and the next submission waits for the fill, once per view heap. Elsewhere than Wine nothing is held. In 100 runs of the `winmac-gpu` library tests, the four texture tests this hit failed 62 times before and not once after.

Buffers are still open: `root_views_reach_their_copy_and_read_zeros_past_it` and the two `heap_views_` tests fail in a few runs in a hundred, with or without the change. In a failed `root_views` run the source's host copy held the title's values while the output stayed zero, when run again at once, 100 ms later and with its view written again.

### Metal ends long draws, and can stop the queue

On macOS 27 with D3DMetal 4.0 beta 3, a draw whose every pixel runs long is ended about 50 ms in. D3DMetal logs `Caused GPU Hang Error (00000003:kIOGPUCommandBufferCallbackErrorHang)`, and the draw writes no pixels. The fence still completes, and `GetDeviceRemovedReason` still returns `S_OK`. The time is per pixel, not per draw: a 512x256 draw of 700 ms and a 4096x256 draw of 2 s ran whole, while a 512x256 draw of 1 s was ended. A compute dispatch was never ended, even one of 29 s.

After its second end, a queue ignores everything submitted to it, presents included (7 of 7 runs; a first end never did it). D3DMetal logs `Ignored (for causing prior/excessive GPU errors) (00000004:kIOGPUCommandBufferCallbackErrorSubmissionsIgnored)`. Its fence still completes, so a run carries on with nothing drawn and the window frozen. A new queue on the same device runs work again, and so does a new swap chain for the same window on the new queue.

So every submission ends with a small list that copies the submission's number into read-back memory (`Mark` in `winmac-gpu/src/host.rs`; a copy, since `WriteBufferImmediate` writes nothing). When a submission did not run as far as its mark, it was ended, and what it drew is missing. WinMac logs that, then submits the mark alone. If that does not run either, a new queue replaces the old one, and the next present makes its swap chain on it. If the new queue does not run work either, the run ends with a host GPU failure. `work_goes_on_after_macos_stops_the_queue` (ignored, run under Wine on a Mac) shows the whole sequence.

The bridge's own Metal 4 queue can be closed the same way. On an M1 Max with macOS 27.3.1 two orders of it failed within a fifth of a second, and from then on all of them came back at once with the code of a timeout. Its events stayed where they were as well: ten of 178 signals had been told, so the older queue waited for the rest. `WINMAC_M4_NEW_QUEUE=<times a session>` (off) replaces that queue too and tells the events it still owed (`tools/metal/bridge/new-queue.h`). It has only been run with made-up queues; `WINMAC_M4_NEW_QUEUE_TEST=<submission>` plays a closed queue in the game without an error of the GPU.

The second queue, which builds the ray tracing structures, can stop in another way. On an M4 with macOS 27.2.1 an order of the main queue ended with a page fault, and both queues went on. Less than a second later the second one began nothing more. Its oldest order had what it waited for and lay there for 10.5 s, with no error and no report, while small orders on other queues were back within 0.2 ms. The driver called the chip fully busy both times it was asked, so that order may also have begun and never ended; from outside both look the same. The main queue waits for the end of every such order, so the picture stood still and the emergency brake ended the game. The same switch replaces that queue once its oldest order might have begun for 1.5 s and did not (`tools/metal/bridge/ray-queue.h`). In 29 session logs of players the longest order of that queue took 0.62 s, while the whole chip stood, and such time does not count. The structures in the lost orders were never built, and a ray that meets one of those can hang the chip. So before the main queue goes on, the new queue builds each top level that was in them with no instances, and rays hit nothing until the game is started again. If the old queue wakes up later, the memory of its orders and of the structures in them has gone to nobody else. This has only been run with made-up queues. `WINMAC_M4_NEW_QUEUE_RAYS_TEST=<submission>[:<ms>]` plays a second queue that stops in the game, and lets it wake up after so many milliseconds.

A Metal 4 queue has one code, that of a timeout, for an order that hung, for one that fell with another and for all it no longer runs. The reason is in the error underneath, if macOS gives one. The log says it behind the code (`inner 3, hang`, `inner 4, submissions ignored`), the `GPUCLOCK` line of an order that failed has it as its last number, and the summary of a session log counts the errors by it (`tools/metal/bridge/error-reason.h`).

The same recovery covers GPU page faults (`gpuEvent-wine` reports with `MMU interrupt`, signature 675, as opposed to lockups with signature 579): in one run the queue was replaced 8 times in 1 min 44 s, each new queue ran work, and the picture kept updating. The warning names both causes.

Behind an order that ended with a page fault the log says what lay at the address, one to three seconds later. Metal does not tell it, but macOS writes it into its report. It is a buffer that is there, so macOS had taken its memory away; or one that was let go, with the submission that came next, so something still used it; or no buffer of its own, and how far away the nearest one ahead of it ends. Pictures, heaps and structures for ray tracing have no address that Metal tells, so nothing more can be said about those (`tools/metal/bridge/fault-address.h`). Whether the address in the report and those of Metal are of the same kind, only a page fault on a real chip can show.

### Deferred UAV-to-SRV transitions

On D3DMetal 4.0 beta 3, a test writing and then reading a 3D texture returned some zero texels when both command lists and the consumer's transition prelude were submitted in one native call. `WINMAC_GPU_SPLIT_UAV_SRV_PRELUDE=1` starts a separate native queue call at a deferred UAV-to-SRV prelude when earlier work is already in the batch. The calls use the same queue and share one final fence wait. Each native call still has a completion mark, so an incomplete earlier call reaches the queue recovery above. `WINMAC_GPU_TIMING=1` already submits each list separately and takes precedence.

### Indirect dispatches wider than 65,535 groups

The title's tile passes are indirect dispatches of one group per 8x4 tile of the picture: 67,440 and 47,760 groups for its two tile classes in one frame at 2560x1440. The console runs dispatches that wide. Cutting every dispatch to D3D12's limit of 65,535 groups in x left the last tiles of such a pass, the lowest of the picture, unrun. On D3DMetal 4.0 beta 3 an indirect dispatch sent as it is runs every one of its groups at 65,536, 67,440, 131,072 and 2^20 groups wide, so under Wine the argument clamp lets dispatches up to 2^20 groups wide in x run whole (`indirect::widest`; `WINMAC_INDIRECT_WIDE=0` or `1` overrides); 2^20 groups in all still bound a dispatch, and other hosts keep 65,535. `a_wide_tile_pass_runs_every_group_the_host_runs` fails if a later D3DMetal stops running them.

### Mesh pipelines over 32 KiB hang the queue

A submission that holds the title's indirect mesh draws can never complete ("still waiting for the host GPU" without end), right after a title card on the way into the world, when it holds mesh pipelines whose outputs exceed Metal's 32 KiB.

Two counts of a mesh shader's outputs disagree. `MeshOutputs::bytes` counts four bytes per declared component. The layout Metal allocates puts clip and cull distances first, then the position, then each other output aligned to its own size, the same for primitives, times the declared maxima. For the measured title the packed count puts every world mesh shader at or under 32,768 bytes, while the aligned layout puts about 20 of them at 34,816 to 38,400, and those are the pipelines in the submission that hangs.

Under Wine, linking mesh and pixel outputs is on by default, and a mesh pipeline that is still over 32 KiB after it, by either count, is refused: its draws are dropped and the queue keeps running (20 to 25 pipelines per run). `WINMAC_LINK_MESH_OUTPUTS=0` turns linking off and `WINMAC_MESH_OVER_LIMIT=1` makes over-limit pipelines anyway.

With the native Metal backend nothing hangs: Metal makes no pipeline of such a program and says its size, measured on an M5 Pro. Either way the session log names a program only if it is over the limit after linking. Some are over it by themselves and fit once what the pixel shader does not read is left out.

### Presented planes

On Series S the title presents two planes: plane 0 is a 1920x1080 overlay and plane 1 the 3840x2160 picture. The window shows the plane whose first resource has the most pixels, and `WINMAC_PRESENT_PLANE=<n>` picks another one. With `WINMAC_PRESENT_COMPOSITE=1` the other plane is also blended over the shown one by a compute pass (`winmac-gpu/src/composite.rs`), scaled to it and using its alpha as straight alpha. Both are off by default; the launcher sets `WINMAC_PRESENT_PLANE=0` and `WINMAC_PRESENT_COMPOSITE=1` for the Series S profile, so the world's plane is shown with the subtitles drawn over it.

The Series X profile is made for a 3840x2160 output, and there the title draws its interface into the picture itself, laid out for that size. With a smaller `WINMAC_OUTPUT` the menus and the map came out larger than laid out, and parts of the settings lay over each other. With `WINMAC_HUD_1080P=1`, which the launcher sets for Series X, the title shows its interface on a second plane of 3840x2160 there too, and the bridge lays that plane over the picture after the upscale. The title has a yes or no and a size for this in its settings. `winmac-loader/src/resolution.rs` reads from the title's own code where they are, and the log says `the title's settings now ask for it` once they are set. A plane as small as the output does not do: the title does not lay its interface out for the size of the plane. With `WINMAC_OUTPUT=3840x2160` there is nothing to correct, and the title draws its interface into the picture as it does on its own. Nobody has looked at that in the title yet.

### Another shape than 16:9

Every size the title knows is 16:9, so a MacBook shows a bar above the picture and one below. `WINMAC_PICTURE_ASPECT=16x10`, `21x9` or `20x13` has the title make its picture in that shape. The app sets it for whoever has chosen one of them (`20x13` is **Whole screen** there, and only a Mac whose own screen has a camera in it is offered that), and without the variable every byte written into the title and every line drawn is as before. The sizes stand in one table, `winmac-loader/src/shape.rs`:

| Shape | `WINMAC_OUTPUT` | Interface's plane | `WINMAC_RENDER_AT` |
| --- | --- | --- | --- |
| `16x10` | 1920x1200, 2560x1600, 3456x2160 | 3840x2400 | 960x600, 992x620, 1120x700, 1280x800, 1472x920, 1664x1040, 1920x1200 |
| `21x9` | 2560x1080, 3440x1440, 3840x1600 | 5120x2160, 5160x2160, 5184x2160 | 1296x544, 1344x560, 1488x624, 1712x720, 1984x828, 2240x936, 2560x1080 |
| `20x13` | 1920x1248, 2560x1664, 3200x2080 | 3840x2496 | 960x624, 992x644, 1120x728, 1280x828, 1472x956, 1664x1080, 1920x1248 |

Both have to be set, and the output has to be less than three times as wide and as high as the size rendered at. A Series X also needs `WINMAC_HUD_1080P=1` and `WINMAC_SERIES_X_TEMPORAL=1`; a Series S gets its interface's plane and the memory of a Series X for its render targets with it. The upscaler has to be the temporal one.

The title gives up a size that is not in its list of display modes, so the new one takes the place of the two largest there. The list is found by what is in it. The title sets its cameras by its output and lays its interface out in the shape of the plane, so neither is touched. That was seen in one run on 29 December 2026, as a Series X at 1920x1200 from 1280x800: the world had its right proportions, with the same view up and down as in 16:9 and a tenth less from side to side. 16:10 does not show more above and below: it fills the screen by drawing everything a ninth larger. The other sizes, a Series S and 21:9 have not been looked at in the title yet.

If anything does not fit, nothing in the title is changed, and it gets the 16:9 sizes of the same step instead. This is said in one line, `picture shape  left out, the picture is 16:9, <output> from <size>: <why>`. That the title's settings do not hold the plane where its code says shows only once it runs. It then gets its own display modes back and the 16:9 output, with the same line. It gets them back before it starts if the size it is rendered at could not be set after all. When it goes, the log has `picture shape 16x10 on`, `picture shape 21x9 on` or `picture shape 20x13 on`.

The maker's logo and the pictures while the title starts are made for 16:9, and the title stretches them over all of its picture; in 16:10 they came out a ninth too high. So until the first picture of the world comes, the first one that is scaled up, the bridge shows everything in 16:9 with bars, where they are right again. Should the title never have one scaled up, `winmac.exe` tells the bridge once sixty pictures in a row had as many draws as only the world has. The few words of the interface over them are a little flat in 16:10 and narrow in 21:9 for that time. When the title loads again later, its pictures are shown like that once more. The bridge sees no difference between them and the menu or the map, which have the right shape and scale nothing up either; `winmac.exe` does, for a picture while loading has a handful of draws and the menu about eighty.

The bridge goes by the picture that comes and not by the variable, so a 16:9 picture is shown in 16:9 also when a shape was asked for. On a screen of another shape there are bars at two sides, as always. Marks in pictures made in between are looked for in as many rows as the plane has.

`20x13` is for the whole screen of a MacBook, the strip beside the camera too; 16:10 fills the part below it. Those screens are 1.538 to 1.547 wide per 1 high and the picture is 1.538, so the bridge lets it reach the edges when the window is within 1 % of it, instead of leaving a bar of a few pixels. Seen in the title on 2 January 2027, on a 14-inch MacBook Pro with M5 and only there, as a Series S at 1920x1248 from 1120x728. Four things are different from the other shapes:

- There are no bars while the title starts and loads. All it shows then is in its interface, which is laid out for the shape.
- Its movies are 16:9, and it lays each picture of one over all of that plane with a single rectangle. `winmac-gpu/src/metal/movie_place.rs` draws that one rectangle as wide as it has to be, and its sides are cut off. The log says so once: `the title's movies keep theirs, and lose their sides`.
- The camera would hide the compass and the upper edge of the words in the middle of the map's menu. So once the world has come the top of the interface is shown lower, until there are four points between the camera and the compass: about 18 points on that screen. From 8 to 45 % of the height the interface comes closer together by about 5 % for that, and below that nothing moves: the sight stays where the shots go. What the picture of the world shows stays where it is. How much it is comes from what macOS says of the screen, and without a camera it is nothing.
- The frame counter stands at least eight points from the edges, or the round corner of the screen would cut it.

`WINMAC_PRESENT_MAX=1280x720` caps the host presentation pass and DXGI swap chain at 720p. Smaller pictures keep their size. The cap preserves the aspect ratio and applies after the title's rendering and upscaling.

### Host textures on Macs with 8 or 16 GB

Host textures fed from title memory are given up when the title has not used them for two minutes, or, past 90 % of the card's memory budget, least recently used first (`winmac_gpu::resource::evict_unused`). On a Mac that budget does little, as measured with D3DMetal 4.0 beta 3 on an M5 Pro with 48 GB:

- `QueryVideoMemoryInfo` gives a budget of about four fifths of the Mac's memory (40,201 MB of 51,540 MB), the same for local and non-local memory, and `D3D12_FEATURE_ARCHITECTURE` says the adapter is not UMA. Its use follows WinMac's textures, heaps and buffers exactly.
- The title's own memory shares that memory but is not in the budget. On an 8 GB Mac the textures alone filled memory into swap long before 90 % of the budget.
- Memory freed through D3DMetal stays with the process. Released heaps and released committed buffers leave the process's physical footprint (`footprint -p`) where it was, 20 seconds later too, and `ID3D12Device::Evict` does not lower it. New resources reuse that memory first. So the process holds the most GPU memory it ever used, and giving textures up helps only before that peak.

`WINMAC_GPU_BUDGET_MB=<MB>` sets the budget host textures are kept under, in place of the device's. `WINMAC_RAM_LOW` and `WINMAC_RAM_FREE` give textures up by the computer's free memory instead (switch reference). A diagnostics build logs `host textures given up: N (M MB); made again after being given up: ...`, so a run shows whether the pass gives textures up and whether it gives up ones still in use. `WINMAC_SET=16gb` sets the switches used on 16 GB Macs.

### Title buffers on D3DMetal's pages

Under Rosetta with D3DMetal, memory the title commits read-write with `XMemVirtualAlloc`, in whole 64 KiB pages, can be pointed at the pages of a D3DMetal buffer with `mach_vm_remap` (`WINMAC_ALIAS_BUFFERS=1`, set by the launcher). The GPU then reads and writes the title's own memory, so those buffers need no host copy, no copy-back after a submission that wrote them, and no refresh before one. A probe at start-up falls back to the copies if the remap does not work. It needs `WINMAC_COPY_ORDER=split` (refused otherwise, with a line that says why; also set by the launcher): title copies are made on the CPU before the GPU runs the submission, and in aliased memory only the split's cuts keep them behind the commands recorded before them. GPU writes into aliased memory mark the other trackers without opening their write guards, memory the title frees or decommits and commits again is pointed back at its buffer, and the frame line counts what took the zero-copy path against the copy path.

Such a buffer is one host buffer of the region's length, which can exceed 512 MiB. Root views are raw views from a copy's first byte, and D3DMetal returns zeros for raw loads past a view's end, so under Wine raw views hold up to 2 GiB instead of D3D12's 2^27 elements (512 MiB). `WINMAC_RAW_VIEWS_512MIB=1` keeps the D3D12 size.

### CPU-visible tiles in reserved buffers

With D3DMetal 4.0 beta 3, a reserved buffer stays at one GPU address as its four 64 KiB tiles are mapped and remapped ([Direct3D 12 tile mapping](https://learn.microsoft.com/en-us/windows/win32/api/d3d12/nf-d3d12-id3d12commandqueue-updatetilemappings)). The probe reads all four CPU-written tiles on the GPU, checks that a GPU write reaches the remapped tile's CPU memory, and verifies that a tile mapped to NULL reads as zeros. The host reports tiled resources tier 2. Its file-mapping heap API (`OpenExistingHeapFromAddress*`) returns `E_NOTIMPL` at 64 KiB, 4 MiB and 256 MiB, and null tile mappings are ignored. A separate 6.10 GiB heap and reserved buffer also work: readback matched four sampled tiles, including the last two in the heap, and a GPU write reached the final tile's CPU mapping.

```sh
tools/macos/test-wine.sh -p winmac-gpu --lib inplace_probe_6_remap_cpu_visible_tiles -- --ignored --test-threads=1
```

The diagnostics switch `WINMAC_PHYSICAL_TILES=1` lets XMem use CPU-visible D3D12 heaps for physical page allocations on Rosetta. Wine supplies its usual placeholder views, and the mapped view and DirectStorage share the heap's bytes. The XMem test checks page aliases, remapping, unmapping and DirectStorage writes, and the GPU probe checks both directions of a copy through an aliased Windows view, including after that view is unmapped. It wires about 7.5 GB, too much for a 24 GB Mac ([metal/ARCHITECTURE.md](metal/ARCHITECTURE.md)).

## Rosetta 2

### Stores into protected pages

WinMac protects title memory (guarded blocks in `winmac-gpu/src/watch.rs`, and `MEM_WRITE_WATCH` memory, which Wine emulates with page protection) to see which title GPU memory changed. Without that, host copies of title memory take it whole every time, 55 to 129 GB per world frame. Rosetta cannot resume every store that faults on such a page: it stops with `rosetta error: unexpectedly need to EmulateForward on a synchronous exception` and the process hangs. It seems to have written the first lanes before the fault and cannot finish the instruction afterwards.

Measured with a native x86-64 test that stores against a no-access page (the whole store inside it or starting before it, from code translated ahead of time and at run time):

- Plain stores of every width (`mov`, `movups`, `vmovups`, `vmovdqu`, `vmovntdq`, `movnti`, `vmovq`, `vpextrq`, `vextractf128`), adjacent pairs of them, `rep stosb`, `rep movsq` and locked atomics resume when they fault, with one exception before macOS 27.2: a plain 32-byte `vmovups` or `vmovdqu` that begins in a writable page and faults in the next one stops Rosetta (seen by the original project on macOS 26 and 27). The same store wholly inside one page resumes, and on macOS 27.2.1 the one across two pages does too, at every offset.
- Every AVX masked store (`vpmaskmovd`, `vpmaskmovq`, `vmaskmovps` and `vmaskmovpd`, at 128 and 256 bits) stops Rosetta when it starts before the page, and resumes when it is wholly inside it or its lanes in the page are masked off.
- `vcvtps2ph` to memory stops Rosetta even wholly inside the page.
- Without a patch, because 64-bit code hardly has them: an 80-bit `fstp` with only its last bytes in the page, and `fxsave64` across two pages stop Rosetta as well.

Apple's CrossArchitecture, which runs x86-64 code in an ARM64 Wine, resumes plain and masked stores alike (macOS 27.2.1). `vcvtps2ph` hangs there too, wherever it faults, and so do this `fstp` and `fxsave64`.

So under Rosetta, which `winmac_gpu::fault_tracking` detects as Wine on Darwin, fault tracking is off unless `WINMAC_FAULT_TRACKING=1` (set by the launcher), and the stores Rosetta cannot resume are patched at load time. `WINMAC_FAULT_TRACKING=0` turns tracking off anywhere. `winmac` prints `fault tracking on` or `off` at start-up, with the variable that turns it on when it is off under Rosetta.

Before macOS 27.2 the launcher (`tools/macos/play-main-mac.sh`) leaves `WINMAC_WATCH_SUBPAGES` off. The switch opens single 4 KiB pages inside a guarded block, and at each border of such a page a plain 32-byte store can stop the older Rosetta. Other borders remain with the switch off: those of whole 64 KiB blocks, and those of single pages in the `MEM_WRITE_WATCH` memory the title reserves. There Wine itself opens each 4 KiB page at the first write to it, so a store that runs from a written page into one not written yet faults (measured on macOS 27.2.1 with a masked store, which stops Rosetta at that border). So the rule lowers the risk and does not end it. If Rosetta always stops at the same store, naming that store in `WINMAC_PATCH_MASKED` (below) has it redone with plain ones. None of this has been tried on macOS 26, 27.0 or 27.1.

**Masked stores.** The measured title holds 1130 masked stores (789 `vpmaskmovd`, 160 `vpmaskmovq`, 180 `vmaskmovps` and 1 `vmaskmovpd`), which `winmac` reports at start-up. `WINMAC_PATCH_MASKED=all` (or a comma list of hex RVAs) rewrites each one at load time as a jump to a small trampoline that does the same stores one lane at a time with plain `mov`s (`winmac-loader/src/masked.rs`). The scan and the patch also cover `vcvtps2ph`, `vextractf128` and `vextracti128` stores, which are redone into the stack and then copied out with plain `mov`s. Whenever tracking runs under Rosetta and `WINMAC_PATCH_MASKED` is unset, `all` is the default; `none` turns the patch off. The scan looks for the bytes of such a store. They can also lie inside another instruction (`test ah, 2; jne +0x2e` has those of a `vmaskmovps`), and a patch there would destroy it. So the scan reads the code from the start of the function to each match, and leaves the match alone, with a warning, if no instruction begins there. With the masked stores patched, copies during loading fell from 158.7 MB to 0.7 MB per frame and frames from 125.7 ms to 38.3 ms, and runs on an M2 Pro and an M5 Pro lasted 6 to 35 minutes copying 100 to 200 MB per frame with no Rosetta stop.

A listed RVA that the scan did not take is redone the same way if one of these stores or an unaligned 256-bit store (`vmovups`, `vmovupd` or `vmovdqu`) can be read there. `all` and RVAs can be given together, as in `WINMAC_PATCH_MASKED=all,1e09b31,1e09b37`. A listed RVA with neither kind is left alone with a warning, and so is a store shorter than the 5-byte jump.

**Plain 256-bit stores.** The measured title has 119,296 plain 256-bit stores. `cargo xtask wide-stores <image> > wide-sites.txt` lists all of them from the mapped title image in the cache (`<cache_dir>/images/winmac-image-<hash>.dll`) with `llvm-objdump`, in about two minutes, as offsets and lengths only. With `WINMAC_PATCH_WIDE=<list>`, `winmac-loader/src/wide.rs` turns each into a jump to a trampoline that writes the low half with the same store at 128 bits and the high half with `vextractf128 [m+16], ymm, 1`. A store of four bytes has no room for the jump: its site takes in the instructions next to it that can be moved (copied, RIP-relative ones with their displacement redone, conditional jumps re-encoded), never across a branch target. For the measured title that is 117,413 sites, with 35 four-byte stores left that have nothing movable beside them. Every site's bytes are checked before it is patched; one that does not match is left alone and counted.

### The `clwb` write-back loops

The title has eight loops that write cache lines back with `clwb`, which faults under Rosetta and costs an exception each time. Under Rosetta (the same check that decides fault tracking), `winmac` turns the `clwb` of each loop into a NOP when it loads the image. It patches only when it finds exactly eight loops, and logs the number it found otherwise. `WINMAC_NOP_CLWB=0` leaves the loops alone and `WINMAC_NOP_CLWB=1` patches them where Rosetta is not detected. `clzero` and the SSE4a `insertq` also cost an exception each time under Rosetta. For known builds, `WINMAC_NATIVE_CLEAR_LOOPS=1` translates the title's `clzero` loops to ordinary stores and `WINMAC_NATIVE_SSE4A=1` translates its `insertq` sites to SSE2 at load time (both set by `repro-native.sh`); `WINMAC_REWRITE_TRAPS=1` (set by the launcher on native Metal) rewrites any other AMD-only instruction where it first traps.

### Stacks during a freeze

When every thread stops logging, `WINMAC_STACKS` can print nothing, not even its first line: printing takes the stderr lock and allocates, and the thread snapshot goes through Wine, so a thread stuck while it holds one of those locks stops the dump too. With `WINMAC_STACKS_FILE=<path>` as well (in a build with `WINMAC_DIAGNOSTICS=1`), the dumps go to that file instead. The module table is written at start-up, and each dump writes a marker line before each step and raw addresses for each frame, with no allocation and no stderr lock. Where the file stops shows which step blocked.

## Lighting stand-ins

With `RAYS=1` the launcher runs the title's own ray-traced lighting on the Mac GPU's ray-tracing hardware (`tools/macos/rays.sh`; [tuning.md](tuning.md)), and with `RAYS=compute` it runs the title's own structure builder and ray programs as translated compute (`tools/macos/rays-compute.sh`); in both the stand-ins below are off. With the default stand-ins, with `RAYS=0`, or on the D3DMetal path, where nothing builds the title's acceleration structures, rays that would light the scene never hit, and these passes stand in for the light they would have brought. The launcher sets `WINMAC_AMBIENT=estimate` with `WINMAC_AMBIENT_FLOOR=0.1`, `WINMAC_AMBIENT_REFLECT_FLOOR=0.15` and `WINMAC_AMBIENT_SKY=0.36,0.01,0.4`, `WINMAC_ALPHA_LIGHT=0` and `WINMAC_RAY_SKIP=activate,shadow` (switch reference).

All of them find the title's programs by the names in their shader containers and its images by fixed places in their tables, so they only fit this title's shader build. They change no shader translation and no cached pipeline: turning them on or off leaves both caches warm.

### The constant ambient light: `WINMAC_AMBIENT=1`

The title lights what the sun does not reach with probes it fills by tracing rays. Right after the program that resolves those probes, a compute pass of WinMac's own (`winmac-gpu/src/ambient.rs`) replaces that program's output with an ambient light: the same everywhere in a frame, darker in creases and under objects (worked out from the depth image). By default its level and colour follow the sky dome the title draws for its reflections. After the title's last reflection pass, a second pass of the same shader holds reflections to half of that light.

WinMac logs one line at start when the switch is on, one line for each program it found by name, and one line the first time each part runs (`ambient light: the first image it writes`, `ambient light follows the sky dome`, `reflections held to the ambient light`). `no ambient light: ...` says why a pass did not run.

| Variable | Effect |
| --- | --- |
| `WINMAC_AMBIENT=1` | Turns the stand-in on. Unset, empty, `0` and `off` leave the title's own output. |
| `WINMAC_AMBIENT_SKY=off` or `gain,least,power` | `off` keeps a constant level. Otherwise the level is `gain * mean^power + least` of the sky dome's mean (0.36, 0.05, 0.4). |
| `WINMAC_AMBIENT_LEVEL=<level>` | The constant level (0.6), used while the light does not follow the sky. |
| `WINMAC_AMBIENT_TINT=r,g,b` | The constant light's colour (1, 0.98, 0.94). |
| `WINMAC_AMBIENT_SHADE=s,r,n,t` | The shading: strength (1; 0 for none), radius in metres (0.6), near plane (0.1), tangent of half the vertical field of view (0.45). |
| `WINMAC_AMBIENT_REFLECT=<part>` | The most a reflection may hold, as a part of the light (0.5). 0 leaves reflections alone. |
| `WINMAC_AMBIENT_FILE=<file>` | Diagnostics builds: the file is read twice a second, to tune a running title. `gain least [power] [s r n t]` follows the sky; `level r g b [s r n t [part [least]]]` sets a constant light. |

The pass is compiled at run time, so under Wine its shader keeps to what Wine's compiler takes ("Run-time HLSL under Wine" above): its root signature is built in code, and the image sizes are constants, because Wine's compiler has no `GetDimensions` on unordered views (`RWTexture2D`).

### The estimate: `WINMAC_AMBIENT=estimate`

`WINMAC_AMBIENT=estimate` (or `estimate:<share>`) turns on another stand-in in the same place (`winmac-gpu/src/ambient_estimate.rs`). The constant one gives the whole picture one light; the estimate works the light out from the frame, so it follows the hour, the room and its lamps by itself:

- The title keeps the light its visible surfaces send out, for its own screen traces (an R11G11B10 image of half the picture's size). Right after that program, in the same host list, WinMac averages the image in 64x36 cells of a buffer of its own, and moves a slow mean of all cells toward this frame's.
- Right after the program that resolves the screen probes, in the next frame, WinMac places the cells in space by the depth image the resolve reads. At 160x90 points of the picture it sums the cells' light, each cell weighted by the share of the point's surroundings it covers, as a mean and a direction per colour. Every texel of the resolve's light image then gets what lies between the four points around it (those at its own depth first), turned by its normal, a fifth of it the slow mean, darker in creases.
- After the title's last reflection pass, reflections are held to a part of that light, as with the constant stand-in.

It assumes that what is not on screen sends out what is on screen. It has no occlusion but the creases'. Where little light is on screen it has nothing to spread: a room lit only by its own bounce (the windows off screen, no lamp, no patch of sun) settles at black, because each frame's light is the walls' colour times the last frame's, and a night street stays black. So no texel gets less than a floor: a share of the constant stand-in's light, worked out once a frame from the same sky dome.

| Variable | Effect |
| --- | --- |
| `WINMAC_AMBIENT=estimate` or `estimate:<share>` | Turns the estimate on, with that share of it (1). A share that is not a number above 0 counts as 1. |
| `WINMAC_AMBIENT_SETTLE=<ms>[,<jump>[,<fresh s>]]` | How the slow mean settles: by a time constant in milliseconds, a change by more than `jump` times at once (unset: `250,3`). `0`: 0.04 of the way a frame, which is about 8 s at 3 frames a second. |
| `WINMAC_AMBIENT_FLOOR=<share>` | The least any texel gets, as a share of the constant stand-in's light (0.3; the launcher sets 0.1). With the sky followed that is `share * gain * mean^power + least`: the sky's part cut to the share, the least level (the night's) whole; `WINMAC_AMBIENT_SKY`, `_LEVEL` and `_TINT` say what that light is. 0: no floor. 1: never darker than the constant stand-in. |
| `WINMAC_AMBIENT_OPEN=<share>` | The light the open sky gives what the sun does not reach outdoors, as a share of the sky dome's mean (0.55; 0: none, the estimate as it was). Native Metal only (below). |
| `WINMAC_AMBIENT_LEFT=<multiple>` | How much of what the title's resolve left counts: up to that many times the estimate's luminance, and the larger of the two is written. Unset or 0: the estimate replaces it. With it, `fresh` seconds after a jump the leftover counts for no more than the estimate. |
| `WINMAC_AMBIENT_AIR=<multiple>` | Bounds what the air scatters by that multiple of the light around, right after the program that adds the lamps' light to it. Unset or 0: the title's own. Without rays the air of a room is lit by the sky's light. |
| `WINMAC_AMBIENT_SHADE=s,r,n,t` | The shading in creases, as above. |
| `WINMAC_AMBIENT_MIX=<mean part>,<turn>,<least>,<most>` | How a texel's light is put together: the part of it that is the slow mean of the whole picture (0.2), how strongly its normal turns it toward where the light comes from (1.2), and the least and most it may be as multiples of the mean around it (0.2 and 2.5). The sky's cells lie far away along the view, so a surface that faces the camera has the sky behind it: a larger mean part or a smaller turn gives it more of the sky. |
| `WINMAC_AMBIENT_REFLECT=<part>` | The most a reflection may hold, as a part of the light around the point seen there (0.5). 0 leaves reflections alone. |
| `WINMAC_AMBIENT_PROBE=<n>` | Leaves the estimate's passes out in turn, each step for `n` frame lines, to measure what each costs on the GPU (below). |

What the estimate spreads in a street's shade is the shade itself, so with a low sun that settles at the floor, a tenth of what the sky gives there, and it swings with every turn that brings the sky into the picture. `WINMAC_AMBIENT_OPEN` adds what the sky dome says, whichever way the camera looks. How much of that a place gets comes from the depth image and is kept from frame to frame. Sky that goes on to the top of the picture says the place is open, and only that does: walls that go up are a street's or a hall's. A ceiling that goes on to the top says it is not open, and so do low walls close by that go past as the camera turns, once nothing far away has been in the picture for a few seconds. A picture of the ground says nothing, and what is right at the eye (the car one sits in) does not count, unless it is most of the picture (a lift). Around each of the 160x90 points, what stands in the picture shuts off its part of the sky, and a texel turned to the side or down sees less of it. A texel gets no more than that light and no less than without it. Tunnels, nights and rooms stay as they are, but a room is brighter until it is known for one: right after a door, after a look out of a large window, for some seconds with the camera held far down, and in a hall entered that way until its ceiling has been in the picture once. The camera's pitch follows from the normals of floors and walls, its near plane and field of view from what the title tells its upscaler. It adds no dispatch, and nothing is read back on the CPU.

`WINMAC_AMBIENT_SKY`, `_LEVEL`, `_TINT` and `_FILE` belong to the constant stand-in; with the estimate they only say what the floor is a share of. `WINMAC_AMBIENT_LEFT` is no floor: it bounds what the title's resolve left by a multiple of the estimate, so where the estimate is next to nothing it keeps next to nothing.

WinMac logs one line at start (`WINMAC_AMBIENT=estimate: ...`), one line for each program it found by name, and one line the first time each part runs (`ambient estimate: the first light it keeps`, `the first image it writes`, `reflections held to the light around`, `the first volume of air it bounds`). With every frame line it logs what the estimate is:

```
ambient estimate (WINMAC_AMBIENT=estimate): the light around (slow mean) is 0.2000 0.1000 0.0500, luminance 0.1177; the picture's 160x90 points hold a luminance of 0.3000 on average (least 0.0100, most 2.0000); the floor (WINMAC_AMBIENT_FLOOR=0.3) is 0.2500, and 60% of the points are under it; texels are written about 0.3100 (the share 1 of the estimate, or the floor; the constant stand-in writes its level); 1.0 keepings, 2.0 raisings, 1.0 holds of reflections and 0.0 bounds of the air/frame
```

The number after `texels are written about` is what to compare with the constant stand-in's level. The share of the points under the floor says how much of the picture is the floor's flat light: nearly all of it in a room with nothing lit on screen, little where the estimate has light to work with. `nothing kept yet` means the title has not run that program: until it does, the title's own light stays.

Under Wine the passes' shader keeps to what Wine's compiler takes. Besides what the constant stand-in's shader avoids, it does not store through `RWStructuredBuffer` (each buffer is read through a structured view and written through a raw one, as the depth converter does), and it has one `main` per pass, chosen by a `#define`. It reads the R11G11B10 image through a shader resource view of its own, because Metal has no R11G11B10 texture that one view reads and writes. The air's pass does read and write the R11G11B10 volume through one unordered view, as the title's own program just before it does.

Per frame it adds two small dispatches after the program that keeps that light (2,304 and 1 threads), three after each resolve (2,304 threads, 14,400 threads that each walk the 2,304 cells, and one thread per texel of the light image), and one per texel of the reflection image. The constant stand-in adds one per resolve and one for the reflections.

To find what the estimate costs on the GPU in a scene, `WINMAC_AMBIENT_PROBE=<n>` leaves its passes out in turn, each step for `n` frame lines: nothing, the gather, the creases' shade, the reflections' hold, the keeping, the raising, every pass. The estimate's line ends with the step the frame line above it was measured with (`probe (WINMAC_AMBIENT_PROBE) step 1 of 7: these frames were recorded without the gather ...`), so one run gives the frame line's GPU time with and without each part. The picture changes with the steps. Each pass is also named among its list's pipelines (`[ambient estimate: gather]` and so on), so a `slow host submission` or `slow host list` line says when a slow list holds one. In a diagnostics build with `WINMAC_GPU_TIMING=1` and `WINMAC_D3D12_DRED=1`, a slow list also logs `slow list commands by kind`, since GPU timestamps read 0 under D3DMetal.

## Switch reference

Each switch is read from the environment when the title starts. "Default" is the built-in behaviour; `tools/macos/play-main-mac.sh` sets many of these differently, and each of its lines has a comment saying why. The launcher's value is noted where it differs. Switches covered in the sections above (`WINMAC_PATCH_MASKED`, `WINMAC_FAULT_TRACKING`, `WINMAC_ALIAS_BUFFERS`, the ambient switches and others) are not repeated here unless they need more than was said there. [tuning.md](tuning.md) covers the picture, input and memory settings most people change.

### Memory, storage and loading

| Switch | What it does |
| --- | --- |
| `WINMAC_SET=<name>` | `tools/macos/winmac.sh` sets the switches listed in `tools/macos/sets/<name>.txt` (one `NAME=value` a line) before it starts the title, and prints the values that apply. A variable already set in the environment wins over the set. `16gb` holds the switches 16 GB Macs need for the world (fault tracking, the hang watchdog off, earlier texture eviction, shader containers on disk). |
| `WINMAC_NO_HANG_WATCHDOG=1` | Turns off the title's hang watchdog. Once a second it crashes the title on purpose when a thread's heartbeat is too old or the main thread has not finished a frame for 30 checks, and a world load from slow storage outlasts that. Only in the build it was written for, and only where the original bytes match. |
| `WINMAC_CLOCK_START=<seconds since 1970>` | Off unless set. The title's calendar starts at that moment (UTC) and runs on from there at its normal pace, so that a run has the same date on every day. Without it a title that looks at how old a save is can go on from another place some weeks later, and a benchmark with one fixed save measures something else. What the title asks for the date is moved, and the date of a save with it: one made in the run fits the moved clock, an older one keeps its date but is never from the title's future. The performance counter, waits, WinMac's log and the times of files stay the Mac's. The log's line `title clock` has both dates at the start; a value that is no such number is refused with a warning. |
| `WINMAC_DSTORAGE_WORKERS=<n>` | Reads with `n` workers (1 to 256) instead of one per core, for storage with a long wait per read such as a network share. |
| `WINMAC_THREAD_FLOOR=<22, 27 or 31>`, `=0` | The least priority, as macOS counts, that the title's own threads get when they ask for less; 27 unless set, and `0` gives them what they ask for. At 22 macOS gives a thread next to nothing while every core is busy (once in 3 s instead of more than 300 times, measured with a load of its own on an M5 Pro), and then prompts, menus and what is to be loaded can stand still while the picture goes on. The log names each thread that got more than it asked for, and each one that asks for something to be loaded, with its priority. |
| `WINMAC_READ_STATS=1` | Logs the requests and bytes read from each file, every 30 seconds, for the 30 most read. It shows which files a slow share serves most, so you can copy those to fast local storage. |
| `WINMAC_EVICT_HEAP_UAV=1` | Lets textures viewed for unordered access in shader-visible heaps be given up until a shader writes through a heap, then made again. About 1.5 GB on an 8 GB Mac. |
| `WINMAC_SPILL_SHADERS=1` | Keeps shader containers on disk until they are translated. The title passes tens of thousands of containers and draws with a few thousand, and holding them all took about 700 MB of an 8 GB Mac. They lie in one file, `shader-containers/programs.bin` in the cache folder, with `programs.idx` as its index. A run that finds them there compares and adds only what is new. The file stays below 1.5 GiB, and above 1 GiB it starts over if the last run asked for less than two thirds of it, for example after an update of the title. A container leaves memory only once the file has every byte of it, and comes back only with the right checksum; a file that is damaged or full costs memory, never a shader. The log's line `shader containers on disk` counts them. Reading one took 0.12 ms from the disk and 0.02 ms from the page cache (made-up containers of 27 KB on average, 12,000 of them, on an M5 Pro). |
| `WINMAC_RAM_LOW=<share>`, `WINMAC_RAM_FREE=<share>` | Set when host textures are given up for the computer's free memory, each as a share of its memory from 0 to 0.5: below `WINMAC_RAM_LOW` free (0.10 by default), until `WINMAC_RAM_FREE` is (0.15, or 0.05 above a `WINMAC_RAM_LOW` set alone). On a 24 GB Mac macOS was already compressing about 800 MB a second with 14 % free, and 0.20 and 0.26 brought the wired peak from 13.9 to 12.9 GB and a world frame from 516 to about 490 ms, with more textures given up and made again. |
| `WINMAC_RELEASE_COPIES=1`, `=host[:<low GB>[:<free GB>]]` | Off unless set. Gives up host copies of title memory that no view or list asked for in 60 frames. `1`: with the host textures, while Wine counts less than `WINMAC_RAM_LOW` free. Wine counts free plus inactive pages, which does not fall as macOS compresses and swaps (about 7 GB "free" on a 48 GB Mac with 0.1 GB really free and 7.4 GB in the compressor). `host`: while macOS counts less than `low` GB available (15 by default) until `free` (`low` + 2) is, by `kern.memorystatus_level` (what `memory_pressure` prints as the free percentage); textures keep Wine's count. Either writes a line every 5 s: the copies and MB given up, copies made again, what the copies that may go hold, and the memory by both counts with the compressor and swap. `host:0` gives nothing up and only writes the line. |
| `WINMAC_GPU_BUDGET_MB=<MB>` | Sets the budget host textures are kept under, in place of the device's (see "Host textures on Macs with 8 or 16 GB"). |
| `WINMAC_STREAM_BUDGET=<MB>` | Lowers the title's own budget for streamed textures and geometry to that many MB, with its ten category budgets in the same ratio, so the title drops texture detail itself to fit (`winmac-loader/src/stream_budget.rs`). The title's own is 3977 MB as a Series S and 6236 MB as a Series X; a number at or above it changes nothing, and one too low makes textures load and drop in turn. Only in the build it was written for, where the original bytes match. On native Metal, 2000 measured about 3 fps slower with no memory saved, because Metal textures are allocated whole whatever the title has streamed in. |

### Native Metal: memory and residency

| Switch | What it does |
| --- | --- |
| `WINMAC_METAL_BUDGET_GB=<n>` | Above this the device gives empty Metal heaps back at once. The launcher sets 45 % of the Mac's memory on Macs with 32 GB or less, with `WINMAC_METAL_MEMLOG=1` (memory logged every 5 s). |
| `WINMAC_METAL_TEX_MIP_DROP=<0..3>` | Leaves out the finest levels of large textures. The launcher sets 0 on Macs with 32 GB or less: with the two finest levels left out, characters' skin showed coloured noise where the title copies skin parts into textures missing those levels. |
| `WINMAC_METAL_TEX_VIEW_LEVELS=1` | **Experimental, off.** A sampled 2D texture is made from the first level its views show, not whole. The title shows a streamed texture whose finest levels are not loaded from the first level that is, and made whole such a texture took 64 times what could be seen of it. With every level kept: texture heaps 1.6 to 1.7 GiB and a device peak of 12.8 GiB against 2.4 GiB and 13.8 GiB with `MIP_DROP=2`, at the same frame rate. The picture is right standing still and a little garbled in motion. |
| `WINMAC_METAL_LAZY_RESIDENCY=1` | Launcher: on. A title commit of 64 MiB or more is wrapped as steps of 32 MiB that are resident only once something uses them (a lookup of an address in a step, or a page of it named in the page tables). A step nothing uses is not wired, so pages the title never wrote do not exist: 36 to 37 of 93 steps resident and 1.6 GiB less wired (14.1 to 14.3 against 15.9 GiB) in a scripted scene. A step is resident before anything can reach it. `0` turns it off. |
| `WINMAC_METAL_RESIDENCY_DETACH=1` | Launcher: on. The residency set is not attached to the command queue and is asked to be resident after each of its commits instead. Attached, every submission requires the whole set, and macOS's GPU driver, which adds that to what is wired, tries to free memory at every submission once the set passes half its limit (8.9 GiB on a 24 GB Mac); when it can, it unwires 8 to 12 GiB and wires them again, 100 to 240 ms. Detached, runs had none of those stalls and 18 to 21 frames over 100 ms in place of 140; 0.4 to 1.7 GiB more stays wired. `0` turns it off. |
| `WINMAC_METAL_RESIDENCY_KEEP=<1 or ms>` | Asks for the residency set to be resident again after each commit, and every so many ms. Launcher: 250, which `WINMAC_PAGER_ARENA` needs (without it macOS dropped 3 GiB of the residency set for seconds, with a black picture meanwhile). |
| `WINMAC_METAL_COMMIT_LOG=1` | Diagnostics, with `WINMAC_METAL_HITCH_MS`: a line for every commit of the residency set, every submission (its kernel and GPU times) and every bridge call of 5 ms or more, in one clock. It is how the 100 to 240 ms stalls above were traced to macOS's GPU driver freeing 8 to 12 GiB of wired memory in a submission's prepare step and wiring it again (above about 9 GiB wired; `sysctl iogpu.disable_wired_collector=1` does not stop it). |
| `WINMAC_METAL_ZERO_SCAN=1` | Diagnostics: once, late in a run, how much of the title memory wired for the GPU was never written (pages that are all zero), with a map by 32 MiB of each large range (2.2 of 7.6 GiB in a scripted scene). With `WINMAC_METAL_HITCH_MS` the frame summary also gets what is wrapped now, by kind. |

The launcher's other native Metal memory defaults (`WINMAC_MIPS_ON_CARD`, `WINMAC_METAL_ALIAS_SHARE`, `WINMAC_PAGER_ARENA`, `WINMAC_METAL_TARGET_EVICT`, `WINMAC_METAL_TIGHT`, `WINMAC_METAL_VIEW_AGE`, `WINMAC_METAL_SHADOW_SLABS` and others) are described line by line in `tools/macos/play-main-mac.sh`; residency on 16 GB Macs is measured in [metal/RESIDENCY_16GB.md](metal/RESIDENCY_16GB.md).

### Native Metal: frame time and diagnostics

| Switch | What it does |
| --- | --- |
| `WINMAC_SUBRENDER_WORKERS=<6 to 8>` | Gives the title that many recording threads for its render phases instead of its five (the build it was written for only; it turns the title's async compute off). Launcher: 8 on native Metal. On a 24 GB M5 Pro, in two interleaved pairs: 25.9 against 24.3 fps mean in the world, 60 and 75 % of the 5 s windows at 25 fps or more against 31 %. |
| `WINMAC_FRAME_WAITS=1` | Diagnostics: counts the title's `Sleep` and wait calls by the place in the title that made them (calls, milliseconds a second, the longest, the threads), in a line every 5 s. It shows which of the title's threads stands waiting for which: with five recording threads, the render thread waited 38 ms of a 58 ms frame for them. |
| `WINMAC_METAL_HITCH_MS=<n>`, `WINMAC_METAL_HITCH_STACKS=<n>` | Diagnostics for stutter: a line for every frame longer than `n` ms with what stood in it (waits for the change tracking's lock, the bridge's submit, the GPU's time, uploads, pipelines made), and with the second every thread's stack while a frame is overdue, at most that many times. With the first set, a title that stops for good also gets every thread's stack written after 5 s without a frame and again 5 s later. `tools/macos/play-logged.sh <tag>` plays with the first at 100 and keeps the log in `bench-logs/`. |
| `WINMAC_PIPELINE_WAITS=<n>` | Diagnostics for stutter, off unless set: a line for every wait of a title thread for a pipeline that took `n` ms or more, with what the time went into (its programs, a mesh and a pixel program linked, Metal's own part) and how long before the title had created it. About 40 ms in the link mean that the prepared shaders do not hold this pair. A long time in Metal's part alone does not mean that: a prepared pipeline can take as long while the Mac is short of memory. The bridge's `[archive-queue] stats` lines tell the two apart: `added` goes up by one for each pipeline that Metal had to compile. |
| `WINMAC_METAL_GPU_TIMES=1`, `=2`, `=3`, `=4` | Diagnostics for where the GPU time goes: timestamps around every compute and render encoder, printed every 5 s (totals, the five longest encoders, render passes by size, and the compute encoders summed by their first pipeline; the log's "metal: compute pipeline made" lines give each pipeline's program hash). `=2` gives each program an encoder of its own, so the sums are by program. `=3` also describes the first passes on targets 3,000 texels wide or more and says what made a clear of a large target a pass of its own. `=4` prints four whole submissions encoder by encoder, with each one's start and length on the GPU's clock and the copies encoded untimed ahead of it. Indirect dispatches are counted with their own program. At `=2` or above, `0xa8b100` through `0xa8b106` identify the ambient keep, mean, place, gather, raise, air and hold passes in order. |
| `WINMAC_METAL_DUMP_COMPUTE=<folder>[:<hash>,...]` | Diagnostics: writes the translated container of each compute program a native Metal pipeline is made of (all, or those named by the 16 hex digits the log gives), with its root signature, as `<hash>.compute.dxil`, and what the host binds for it as `<hash>.compute.txt`. `DXC_LIB=<D3DMetal's libdxcompiler.dylib> target/dxc-d3dmetal -dumpbin <file>` disassembles one. |
| `WINMAC_METAL_BARRIER_GROUPS=1` | Off. The title's barrier groups are read for the textures they name, so a clear waiting for its target's next pass is not run as a pass of its own at every barrier call. Halves the passes on the 3840x2160 back buffer of the menus and loading screens (0.3 ms a frame); nothing measurable in the world, where the back buffer is 1280x720. |

### Picture

| Switch | What it does |
| --- | --- |
| `WINMAC_METAL_TARGET_FORMATS=0` | Only to look for a fault; on unless set to `0`. The title draws into a colour target with a pipeline it made for another format, for example when it copies a picture. Whoever reads the target reads it in the target's format, but Metal stores the pixel as the pipeline's format says, without an error, and the picture has wrong colours. So such a pipeline is made a second time, once for each set of targets, and a line in the log names both (`metal: a pipeline made again for the colour formats`, as `MTLPixelFormat` numbers). A pipeline that fits its targets is used as before. With `0` every draw goes with the pipeline the title made. |
| `WINMAC_UAV_SIZE_LEVEL0=<hash>[,<hash>]` | Makes a size query on a writable image ask for level 0 in the listed programs (16-digit shader hashes, as the log prints them). Default: the title profile's `[shaders]` (the shadow min/max program, which otherwise writes one flat value and gives sun shadows 16x16-tile edges). `=1` does it in every program, which also gave speckles on skin, so the list is the one to use. |
| `WINMAC_CODE_FIXES=<file>` | Off without a file. Corrects single programs before they are translated: stretches of console code give way to other words, and image loads count only where the program's own record says so. Every number in the file is checked. A file with one mistake is not used at all, and the log says so in one line. A corrected program has a cache key of its own, so the others keep their translations. This repository has no such file: Setup makes one for the title's water and fog on each Mac ([asset policy](asset-policy.md)). `tools/macos/winmac.sh` takes a macOS path for it. |
| `WINMAC_METAL_BOUNDS_FOR=<hash>,...` | From an M5 on the shaders are converted without bounds checks. A few programs of the title read past the end of what they were given and count on the 0 the console gives there; these keep the checks. Unset: the 22 known ones (particle effects, the light of the irradiance cache, the probes on the screen, the blur of a makeup, see `crates/winmac-gpu/src/pipeline/keep_bounds.rs`). `0` or `off`: none. Else the 16-digit hashes named here, in their place. M1 to M4 have the checks in every program anyway, unless "M3/M4 Experimental Shader Speedup" is on. Logged at start. |
| `WINMAC_NO_DEPTH_WRITE=<hash>,...` | Graphics pipelines whose pixel shader hash is listed (16 hex digits, comma-separated) get no depth write; the depth test, its function and the stencil stay as the title set them. Each changed pipeline is logged once (`pipeline gets no depth write`, with its pixel and vertex shader and old write mask). Default: none; a title profile can name some in `[shaders]`. Until 28 December 2026 the letterbox bar fill was named here by default. In dark rooms that let the light of the sky into the picture as a white glare. |
| `WINMAC_EXPOSURE_REALTIME=1` | Launcher: on. The auto-exposure (the exposure program: the title profile's `[shaders] exposure`) steps by the time between the last two presents (clamped to 1/60 to 1 s) instead of the title's timer step, which the title clamps to 1/15 s; at low frame rates that made the eye adapt 5 to 13 times too slowly, so the white after some cuts lasted 11 to 13 s. Only that program's translation changes (its own shader cache entry); the title's timers, rate limits and speed stay as they are. A number of seconds instead of `1` (`0.5`) uses that step every frame, for replays and tests. Logged at start (`WINMAC_EXPOSURE_REALTIME=1: ...`). |
| `WINMAC_ALPHA_LIGHT=0` or `<scale>` | Off by default; launcher: `0` (rays off only). The ray-traced alpha light volume (32x16x64 R11G11B10_FLOAT, which lights the fog, glass, hair and particles) is cleared (`0`) or multiplied by the scale (`0.25`) by a small compute pass right after each dispatch of the alpha light's spatial filter, the program that writes it last in a frame. Without built acceleration structures every alpha ray misses and takes the sky probe, so indoors the fog carries open-sky light as a bright veil. The volume is found at the program's table place (1, 24). Alpha surfaces lose that ambient light (all of it with `0`). `1` and `off` change nothing. Logged at start and at the first pass (`WINMAC_ALPHA_LIGHT: first pass ...`). |
| `WINMAC_RAY_SKIP=activate,shadow` | Off by default; launcher: `activate,shadow` (`rays.sh` sets `0`). In frames where the title's acceleration-structure builder is held back (every frame unless `WINMAC_BVH_BUILDER=1` lets it run), leaves out the dispatches of ray passes that read structures that were never built: the screen probes' ray activation (pink and orange noise indoors and glowing hair in tile blocks without it) and the local lights' shadow rays (white radial rays and tile flashes). Their pipelines are still made. `resolve`, `activate` and `shadow` name single parts and combine with commas; `1` is `resolve,activate`; `0`, `off` or unset leave nothing out. Logged at start and with each frame line (dispatches left out per frame). |
| `WINMAC_PRESENT_PLANE=<n>`, `WINMAC_PRESENT_COMPOSITE=1`, `WINMAC_PRESENT_MAX=<W>x<H>` | See "Presented planes". |
| `WINMAC_RENDER_AT=<W>x<H>` | Off unless set. The size the title renders at as a Series S, or as a Series X with `WINMAC_SERIES_X_TEMPORAL=1`: 960x544, 992x560, 1120x624, 1280x720, 1472x828, 1664x936, 1920x1080 or 2560x1440, as far as it goes with `WINMAC_OUTPUT` (see [tuning.md](tuning.md)). Only short runs so far, of the first three none. |
| `WINMAC_PICTURE_ASPECT=16x10\|21x9\|20x13` | Off unless set. **Aspect ratio** in the app sets it for every shape but 16:9. The title makes its picture in another shape than 16:9, with `WINMAC_OUTPUT` and `WINMAC_RENDER_AT` out of that shape's sizes: see "Another shape than 16:9". |
| `WINMAC_FRAME_HZ=40`, `=60`, `=max` | Off unless set. The most frames a second in the loaded world, in place of the 30 the title asks for. Menus keep the title's interval, and with `WINMAC_WRAP_COLD_REAP=1` so does about the first minute in the world. Only short runs so far, with `max` and standing still. |
| `WINMAC_FRAME_HZ_SHOWN=<n>` | Off unless set. With frame generation: the most pictures a second, real and made ones together, so the title draws half of them. See [tuning.md](tuning.md). One short run with 40 so far. |
| `WINMAC_ANTI_LAG=1` | Off unless set. The title looks at the controller as late as it can without the graphics chip having to wait for the picture. `2` only measures, `3` does both in turn, ten seconds each. F10 turns it on and off as well; what was chosen there holds at the next start, unless `WINMAC_ANTI_LAG_EXPLICIT=1` is set (HybridMac's window sets it, and takes over what was chosen under F10 as its own choice). `WINMAC_ANTI_LAG_TIMES=1` writes a line for every picture. See [tuning.md](tuning.md). |
| `WINMAC_INPUT_FRESH=1`, `=0` | The controllers are read at the moment the title looks, and not only every 8 ms. Not set: while anti-lag is on. |
| `WINMAC_FRAME_HZ_NOW=1` | Off. With `WINMAC_FRAME_HZ`: that rate counts from the first frame on, in menus and loading screens too. For tests. |

### Diagnostics of the picture

All of these are off by default and only log; they change nothing else.

| Switch | What it does |
| --- | --- |
| `WINMAC_DEPTH_TOUCH_LOG=1` | Logs three console list calls that never reach the host, once per frame for each call and resource: `DiscardResource` (0x1b8) of a depth texture or of an object that is not WinMac's, the unknown method 0x470 and the pixel shader depth order call, these two with their raw arguments. A resource is named by its description and host texture address, and also as `#N` while a frame is being recorded. At most 64 lines per call and frame. |
| `WINMAC_MASK_COUNT=1` | Counts the newer lists' method 0x470, which the title uses as a per-draw sample mask (16 bits for each pixel of a 2x2 quad; all ones is full; 25/50/75 % masks in complementary pairs for its dithered level-of-detail fades) and which is ignored today. Each list's mask is tracked (full again when the list is created or reset), and each draw is counted under it. One line at each frame line (every 5 s), all per frame: 0x470 calls, each value with its calls and draws, the draws under non-full masks (and those before a list's first 0x470), and the 10 pipelines (pixel/vertex or mesh shader hash) with the most draws under non-full masks. While on, each 0x470, pipeline change and draw takes one lock. |
| `WINMAC_RENDER_SIZE_LOG=1` | Counts every draw and mesh dispatch by viewport 0's size, the size of the target it draws into (depth target if bound, else the first render target), whether colour and depth are bound, and the upscaler program it runs (a container whose program name holds `Upscale`; each such name is logged once with its hash). Every 5 s one line for the frames presented since (4 frames settle): per frame the scene pass (the viewport with the most draws that has colour and depth bound and no upscaler) and how its size spread over the frames, each upscaler's viewport and target, and the 10 largest shares of all draws by size. Shows whether the title's dynamic resolution draws a smaller viewport into its 2560x1440 targets (Series X). Counts are kept per list and handed over on a new frame, reset or release. |

### Wine, D3DMetal and Rosetta

| Switch | What it does |
| --- | --- |
| `WINMAC_PATCH_WIDE=<list>` | Splits the 256-bit stores listed by `cargo xtask wide-stores` into 128-bit halves, so fault tracking does not stop Rosetta on them (see "Stores into protected pages"). |
| `WINMAC_MESH_OVER_LIMIT=1` | Makes mesh pipelines whose outputs are over Metal's 32 KiB anyway (refused under Wine by default, as they hang the queue). |
| `WINMAC_STEP_OVER=pool` | Steps over the title's "no free element" traps: an `int3` followed by `xor r, r`, the shape of a full fixed-size pool's allocator, whose caller then gets the NULL it already checks for. The measured title hits one (the instance lists' pool) about 20 minutes into the opening when frames take seconds. A list of hex offsets also works. |
| `WINMAC_TRAP_RETURNS=1` | Off by default; launcher and starter: `1`. Lets the title go on where it deletes an object whose function for that is nothing but a trap (`ud2` and padding), as a build has it for a class that objects are only a part of. The call returns, and the object stays as it is. Without the switch that ends the title (code 29), and with it any other `ud2` does, too: one that the title catches itself stays the title's, and one inside a function, called by its name, not as `delete` calls (an object in rcx, 1 in rdx) or reached in a way that is not clear is not returned from. At most 32 times in a run, or as many times as a larger number says. Each time is a warning in the log, with the place, the registers and where the call returned to; a crash report says of every `ud2` which kind it is, also without the switch. What made the title do that is still there, so it may still end, wait for ever or save a state that is not right: keep an older save. Not tried in the game yet. |
| `WINMAC_REFERENCE_FIX=1` | A reference to a thing of the title is given back once only (`apps/winmac/src/references.rs`). The title keeps a list for each of its things of who refers to it, all in one table behind one lock. Where something that refers goes away, it looks whether its reference still stands before it has that lock and not after it, so if the thing goes on another thread in between, the entry is given back twice and the title reads at address 8. Ours stands in the place of the one function that gives an entry back: it takes the title's lock, which its owner may take again, and passes the call on only if the entry is in use and, where it says that it is the first of a list, the first of this one. The starter sets it on every Mac |
| `WINMAC_NUMBER_LOCALE=0` | On by default. The title's `strtod`, `strtof`, `atof` and `sscanf` read with a "C" locale of their own. Wine's go on with the thread's locale after a `setlocale` of another thread has freed it, and the title ends (c0000005 in `ucrtbase.dll`, a read of address 0). `0` gives the title Wine's own again. |
| `WINMAC_WINE_ADDR=1` | Keeps WinMac's own large mappings away from the addresses Wine searches for thread stacks (see "`ntdll-skip-host-mappings.patch`"). |
| `WINMAC_WINE_XBOX_BLE=1` | A build-time switch for `setup.sh` / `tools/macos/build-crossover-wine.sh`: adds `tools/macos/patches-optional/winebus-xbox-ble.patch`, which lists the Xbox One S and Elite 2 Bluetooth LE product IDs (`0x0b20`, `0x0b22`) as Xbox gamepads in winebus, for a controller that connects but gives the title no input. Rebuilds winebus; not tested against a Wine source tree. To drop it again, remove `target/crossover` and run setup without the switch. |

### Windows and sound

The session log says which screens the Mac has and where the title's window is, in lines with `[winmac-screen]`: once at the start, and again half a second after each change (`tools/metal/bridge/screens.h`). Of a screen it has the size, the refresh rate, whether it shows HDR and whether it is built in, never its name.

| Switch | What it does |
| --- | --- |
| `WINMAC_WINDOW_SECONDARY=1` | Opens the title's window on the only non-primary display. |
| `WINMAC_WINDOW_SECONDARY=x,y` | Opens the title's window on the display that holds the desktop point `x,y`, for layouts with more than one extra display (a Sidecar iPad beside two monitors, say). |
| `WINMAC_AUDIO_FOLLOW_DEFAULT=0` | Pins each playback stream to the output device that was the default when it started, as CrossOver's Wine does, instead of following the Mac's default output when it changes (EarPods, AirPods, speakers). See "`coreaudio-follow-default-output.patch`". |
| `WINMAC_SILENT_AUDIO=1` | Routes title playback to WinMac's silent spatial-audio endpoint even when the host has an active output device, keeping the title's playback clock running during muted or automated runs. Hosts without an active render device use the silent endpoint automatically. |
| `WINMAC_SOUND_PICTURE=1` | Off by default; the starter sets it with a session log of Medium or High. Lines with `sound and picture:` say whether the two keep together: when a pause begins and ends (told by the music of the menu; a shorter silence is only called that), for 30 seconds after it once a second what both clocks did and how far each is from the wall clock since the pause (`-1.20 s`: behind it), else once a minute. The sound's clock is counted: the mixer's blocks. The picture's is worked out from the title's frames by its own rule, 1/30 to 1/15 s for each. It costs a few counters and a thread that looks at them twenty times a second. `summary.txt` has one line about each pause, under `Sound output and pauses`. |

## Checks against your own copy of the Microsoft GDK

If you have the GDK (with its Xbox parts), three checks compare WinMac's code with Microsoft's. They only read the SDK's files where you keep them. Never copy its headers or DLLs into the repository ([asset-policy.md](asset-policy.md)).

```bash
GDK=".../Microsoft GDK/261000"   # your own copy
cargo xtask gdk-slots "$GDK/xbox/include/gen9/d3d12_xs.h"   # our D3D12.X method slots beside the header's
export WINMAC_GDK_BIN="$GDK/GXDK/bin/Scarlett"
tools/macos/test-wine.sh -p winmac-formats --test gdk_bcpack -- --ignored --nocapture   # BCPack.dll packs, we unpack
tools/macos/test-wine.sh -p winmac-hle --test gdk_xg -- --ignored --nocapture           # xg_xs.dll layouts and tiling vs ours
```
