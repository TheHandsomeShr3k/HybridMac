# WinMac

![WinMac: a program window above the layers WinMac, Wine with D3DMetal, Metal and Apple Silicon](docs/images/banner.svg)

[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)

**WinMac** is a compatibility layer that runs an Xbox Series title on Apple Silicon Macs, from files you supply. The layer is a Windows program that runs under CrossOver Wine (x86-64 code through Rosetta 2). GPU work goes through WinMac's own **native Metal backend** (with the title's own ray-traced lighting, run as compute, or on Metal's ray-tracing hardware with bundled shaders), or through Apple's D3DMetal.

**This repository contains no game files, code or assets.** You need your own copy of the title. WinMac is not affiliated with or endorsed by any developer, publisher or platform holder. See [NOTICE](NOTICE).

---

## Documentation

| Guide | What it covers |
|---|---|
| **[Tuning guide](docs/tuning.md)** | Every setting worth changing before and during play: the F10 menu, `settings.ini`, rays, memory presets, the frame-rate counter |
| **[Mac reference](docs/macos.md)** | Controls, game controllers, Wine patches, Metal and Rosetta problems and the switches that fix them |
| **[Architecture](docs/architecture.md)** | How the loader, runtime, GPU layer and shader translator fit together |
| **[Asset policy](docs/asset-policy.md)** | What may and may not be committed |
| **[Developing](DEVELOPING.md) / [Contributing](CONTRIBUTING.md)** | Building, tests, the rules for a change |

---

## Requirements

- Apple Silicon Mac (M1 or newer), macOS 15 or newer. Measured mostly on a Mac mini M5 Pro with 24 GB.
- Rosetta 2 (`softwareupdate --install-rosetta`), the Xcode command line tools and [Homebrew](https://brew.sh).
- About 15 GB of free disk space. The first `./setup.sh` run takes about an hour.
- Apple's **Game Porting Toolkit 4.0 beta 3 or newer** (the `.dmg`, left unopened in `~/Downloads`).
- An `x86_64-w64-mingw32` C compiler for the Windows side of the Metal bridge (`brew install mingw-w64`, or llvm-mingw).
- Your own copy of the title, in its original folder layout.

## Start with the macOS launcher

[Download WinMac for Apple Silicon](https://github.com/sahib453/WinMac/releases/latest). Choose the **WinMac-v…-macOS-arm64.zip** asset for the prebuilt launcher. GitHub’s automatic source archives only include the source files. Read **START HERE.txt** after extracting the ZIP.

If your download includes **WinMac.app**, extract the whole folder to a writable location and keep the app beside `setup.sh`. A source checkout can build the app first with **Build Launcher.command** once the Xcode Command Line Tools are installed.

**If macOS cannot verify the developer**, open WinMac.app once and dismiss the warning. This preview is not notarized. Only proceed if you trust the source and are confident the files are intact. Go to **Apple menu → System Settings → Privacy & Security → Security**, find WinMac and click **Open Anyway**. Authenticate if asked and confirm **Open**. This creates an exception for WinMac. If macOS reports malware or damage, stop. See [Apple’s guidance](https://support.apple.com/en-us/102445) and [START HERE.txt](START%20HERE.txt).

WinMac.app always uses native Metal. Apple’s Game Porting Toolkit supplies required shader tools. On a fresh installation the **System** page guides you through Rosetta, Xcode Command Line Tools and Homebrew. Download the **Game Porting Toolkit** disk image yourself from Apple and select it with **Choose .dmg**. Click **Run setup** to review the installation before approving it. Keep the launcher open and follow progress under **Session**. Setup saves a log in `bench-logs/`. If a step fails, fix the problem and run setup again from **System**.

Once setup finishes, choose your own game’s `.exe` under **Play**. Start with Series S. Series X is untested. On native Metal, press **F10** or **fn + F10** in game for quick settings. Read step 5 below before the first launch.

## Quick start

1. **Get Apple's Game Porting Toolkit** `.dmg` from [developer.apple.com](https://developer.apple.com/games/game-porting-toolkit/) (any Apple account) into `~/Downloads`.
2. **Build everything**: Wine, D3DMetal, WinMac and the Metal bridge. About an hour the first time; finished steps are skipped when you run it again.
   ```bash
   ./setup.sh
   ```
3. **Open WinMac.app** in the WinMac folder. Choose your own game’s `.exe` outside the repository, review the launch options and click **Play game**. If the executable is in a subfolder, select the main game folder under **System**. Skip to step 5 for the first start.

   Already set up? Double-click **Build Launcher.command** in Finder to build or update the app by itself. Keep the app beside `setup.sh`. You can drag it to the Dock. It saves your choices locally, passes the game folder directly to Wine and leaves `winmac.toml` alone. **Default** follows the launch scripts and game settings. **Advanced** lists extra switches from the scripts and guides. **Session** shows recent output and a copyable command. Turn on logging under **Play** to keep the full log in `bench-logs/`.

   **For command-line play**, setup makes `winmac.toml` from `winmac.example.toml`: set `game_dir` in it to your game folder (outside this repository). `tools/macos/winmac.sh config` shows what was read.
   The patches WinMac places in the title's code (the streaming pager, mip streaming, the recording threads, the lookup guard and others) take their offsets from tables built in for the supported build; every patch compares the bytes it replaces first, so another build is left as it is. A **title profile** (a TOML file of those offsets, `crates/winmac-core/src/profile.rs`) takes their place where it has a section, You need none to play. Name one with `title_profile` in `winmac.toml` (or `WINMAC_TITLE_PROFILE`), or put it in `<data_dir>/profiles/`; the start-up line `title profile` says whether it was found and matches your executable, and each patch's line says `from the profile` or `built in`.
4. **Play on the native Metal backend** with the measured defaults:
   ```bash
   tools/macos/repro-native.sh "/path/to/<title executable>.exe"
   ```
   Or keep a log of the session in `bench-logs/<name>.log`:
   ```bash
   WINMAC_GAME_EXE="/path/to/<title executable>.exe" tools/macos/play-logged.sh mysession
   ```
5. **Let the shaders compile, then start again.** The first start translates every shader: 10 minutes or more at 1 to 15 fps, and until they are done some things (water, effects, some objects) may be missing. The frame-rate counter shows `Shaders N left · M done` with an ETA. When it reaches 0, quit and start again: later starts use the cache and run at full speed.

Using an AI agent? Point it at [AGENTS.md](AGENTS.md): it has the setup, the run command, the defaults and what to tell you about the first run.

`tools/macos/play-main-mac.sh "<title executable>"` alone runs the D3DMetal path, which has no Metal ray tracing.

---

## Tune before you play

Everything below has a working default; change it only if your Mac or your taste differs. Full details: **[docs/tuning.md](docs/tuning.md)**.

| What | How | Default |
|---|---|---|
| **Settings menu over the game** | **F10** (fn+F10 on a Mac keyboard), or a pad's **View + Menu** together | on (`WINMAC_SETTINGS_MENU=0` turns it off) |
| **Ray-traced lighting** | `RAYS=compute` before the launcher: the title's own ray programs, eight built-in compute helpers. See [Lighting modes](#lighting-modes) for every mode, its command and which to choose | off: the stand-in lighting |
| **Aspect ratio** (native Metal) | **Graphics → Aspect ratio** in WinMac.app. Select **Stretch to fill** or set `WINMAC_METAL_ASPECT_16_9=0` to use the whole screen. | Fit 16:9 with black bars where needed |
| **Render quality** | **Graphics → Render quality** or `WINMAC_UPSCALER_MODE=quality` for the game’s original render size | Balanced (58%) |
| **Output size** | `WINMAC_OUTPUT=1280x720` (or `1664x936`) | the title's own, 1920x1080 |
| **Frame generation** | F10 > Frame generation (MetalFX, macOS 26 or newer), or `WINMAC_METALFX_FG=0` | on |
| **Mouse look** | Click the window to capture the mouse; **F8** or **Option+Esc** releases it. F10 > Mouse look speed | on |
| **Frame-rate counter** | F10 > Frame-rate counter, or `WINMAC_METAL_FPS_OVERLAY=0` | on |
| **16 GB Macs** | `WINMAC_SET=16gb` before the launcher | Macs with 32 GB or less get a Metal budget of 45 % of memory automatically |

Examples:

```bash
# Keep 16:9 in fullscreen and windowed mode (default)
WINMAC_METAL_ASPECT_16_9=1 tools/macos/repro-native.sh "/path/to/<title executable>.exe"

# Stretch the image to fill the entire window or screen
WINMAC_METAL_ASPECT_16_9=0 tools/macos/repro-native.sh "/path/to/<title executable>.exe"

# A 16 GB Mac:
WINMAC_SET=16gb tools/macos/repro-native.sh "/path/to/<title executable>.exe"
```

A `WINMAC_*` variable you set before a launcher wins over the launcher's default. Every F10 change is saved at once to `settings.ini` beside your saves and is read again at the next start; an option set there (not `default`) wins over its `WINMAC_*` variable.

## Lighting modes

**Hardware ray tracing with balanced rendering.** Replace the example path with the executable from your own copy.

```bash
RAYS=1 WINMAC_UPSCALER_MODE=balanced tools/macos/repro-native.sh "/path/to/<title executable>.exe"
```

This keeps 1920×1080 output and renders at 1120×624 internally. Fine details can look softer. Set `WINMAC_UPSCALER_MODE=quality` to restore the game’s render size.

The native Metal launchers take the lighting from `RAYS`, set in front of the command. Each line runs as written; put the path of your own copy's executable in place of `/path/to/<title executable>.exe`.

| Lighting | Command |
|---|---|
| **Stand-in lighting** (the default): the title's translated shaders with an even fill light in place of its rays; flat, above all at night | `tools/macos/repro-native.sh "/path/to/<title executable>.exe"` |
| **The title's own ray-traced lighting from its own programs** (`RAYS=compute`): lamps, headlamps and windows light their surroundings, with shadows and reflections. The title's structure builder and ray programs run as translated compute. No extra files are required | `RAYS=compute tools/macos/repro-native.sh "/path/to/<title executable>.exe"` |
| **Metal hardware ray tracing** (`RAYS=1`) uses [64 bundled tracing shaders](shaders/replace/README.md) and Metal acceleration structures. The first launch compiles shaders and may show missing effects. | `RAYS=1 tools/macos/repro-native.sh "/path/to/<title executable>.exe"` |
| **Experimental hybrid tracing** (`RAYS=hybrid`) runs one screen-probe pass in compute and keeps the remaining hardware replacements. It pays for both structure builders. | `RAYS=hybrid tools/macos/repro-native.sh "/path/to/<title executable>.exe"` |
| The stand-in lighting even with replacements in place | `RAYS=0 tools/macos/repro-native.sh "/path/to/<title executable>.exe"` |

**Hardware rays.** Run `tools/macos/winmac.sh --version` after updating to build the tracing shaders locally. Run `RAYS=1` on the native Metal backend. Wait for the shader counter to reach zero, then restart before measuring. The bundled tracing folder leaves the no-flag lighting default unchanged. Installing your own top-level `.compute.views` files or setting `WINMAC_SHADER_REPLACE_DIR` still selects hardware rays automatically.

**Bundled compute shaders.** `RAYS=compute` enables [eight HLSL replacements](shaders/replace/README.md). They cover indirect lighting, material masks, clouds and other compute work. The title still traces rays in compute. This pack does not enable hardware ray tracing.

```bash
tools/macos/winmac.sh --version
RAYS=compute tools/macos/repro-native.sh "/path/to/<title executable>.exe"
```

The build compiles the included sources locally. Set `WINMAC_COMPUTE_PACK=0` to compare with the translated shaders. An explicit `WINMAC_SHADER_REPLACE` list takes precedence. Both runs use `WINMAC_BVH_BRANCH=3` by default. Set it to `2` to restore the previous box test. See [tuning](docs/tuning.md) for profiling instructions.

In one nighttime comparison on a 24 GB M5 Pro at 1920×1080 output with frame generation off, the seven replaced passes visible in both timing windows took 1.71 ms per frame with the pack off and 1.18 ms with it on. Rendered FPS went from 18.88 to 19.25. A single comparison cannot establish a consistent FPS gain.

To keep a log in `bench-logs/<name>.log`, the same `RAYS` goes in front of `play-logged.sh`:

```bash
RAYS=compute WINMAC_GAME_EXE="/path/to/<title executable>.exe" tools/macos/play-logged.sh compute1
```

**Default resolution.** Series S outputs 1920×1080. On the supported build, the Mac launchers default to [Balanced (58%)](docs/tuning.md#balanced-rendering) in every lighting mode. At 1080p, MetalFX temporal scales 1120×624 up to the output size. Choose Quality for 1280×720 internal rendering. Other executable builds keep their original render size.

`WINMAC_OUTPUT=<width>x<height>` sets another output size, one of the title's display modes (1280x720, 1664x936 or 1920x1080 on the Series S profile), and the render size follows it (736×416 at 1280×720 with Balanced). It changes the title's code at load, at places built in for the supported build or named by a title profile's `[resolution]` ([docs/tuning.md](docs/tuning.md#output-size-winmac_output)); every place is compared first, so another build keeps its own size (`resolution not applied`). The first starts at a new size translate shaders again (here about 4,200 programs over two starts; the first of them stopped by itself once, the title's own hang check, so start it again).

```bash
RAYS=compute WINMAC_OUTPUT=1280x720 tools/macos/repro-native.sh "/path/to/<title executable>.exe"
```

Frame generation is the F10 menu's row (MetalFX, macOS 26 or newer); with that row at `default`, `WINMAC_METALFX_FG=0` turns it off.

**The first starts of `RAYS=compute` are slow.** Its switches change how shaders are translated, so it translates them again, beside the cache of the other modes: here about 4,900 programs over the first two starts of 2.5 minutes each, at 4 to 10 fps, with things missing or speckled meanwhile. Quit when the counter's `Shaders N left` reaches 0 and start again; later starts read the cache.

### Which to choose

On **Play → Lighting**, choose **No rays** for the highest expected frame rate at a given resolution. **Hardware rays** is the recommended speed option for ray tracing on supported GPUs. The launcher sets `RAYS=1 RAYS_PLUS=1` and uses the local replacement pack, ignoring conflicting shader list, folder and tracing overrides for this mode. **Compute rays** is the slower fallback without hardware ray queries. **Hybrid** is experimental. **Automatic** follows the launch scripts, normally fill lighting. Actual speeds vary by Mac and scene. The table below has no matched hardware measurement.

| You want | Use | Output (rendered) | Measured |
|---|---|---|---|
| **Balanced hardware rays at 1080p** | `RAYS=1 WINMAC_UPSCALER_MODE=balanced tools/macos/repro-native.sh "/path/to/<title executable>.exe"` | 1920×1080 (1120×624) | — |
| **Highest measured ray-traced FPS at 720p output** | `RAYS=compute WINMAC_OUTPUT=1280x720 WINMAC_UPSCALER_MODE=quality tools/macos/repro-native.sh "/path/to/<title executable>.exe"` | 1280x720 (853x480) | 24.5 fps (lowest 5 s window 24.1), GPU 40 ms a frame |
| **Ray-traced lighting, sharper**: `RAYS=compute` at the title's size | `RAYS=compute WINMAC_UPSCALER_MODE=quality tools/macos/repro-native.sh "/path/to/<title executable>.exe"` | 1920x1080 (1280x720) | 18.5 fps (lowest 16.2), GPU 53 ms |
| **Higher resolution and frame rate, no ray tracing**: the title's size + the stand-in lighting | `WINMAC_UPSCALER_MODE=quality tools/macos/repro-native.sh "/path/to/<title executable>.exe"` | 1920x1080 (1280x720) | 22.7 fps (lowest 21.0), GPU 42 ms |
| Metal hardware ray tracing | `RAYS=1 WINMAC_UPSCALER_MODE=quality tools/macos/repro-native.sh "/path/to/<title executable>.exe"` | 1920x1080 (1280x720) | — |

Frame generation (on by default, macOS 26) doubles the frames shown in every mode. The compute and stand-in measurements used a 24 GB M5 Pro, a stationary nighttime scene and frame generation off. They cover seconds 70–105 across three runs each at 1920×1080 and two warm runs at 1280×720. `RAYS=compute` is not yet tried driving, by day, indoors, in long sessions, with the Series X profile or measured with frame generation on.

---

## Testing it yourself

Every command runs from the WinMac folder. Put your game's executable in a variable once (a macOS path; the launchers turn it into Wine's `Z:` path):

```bash
export GAME="/path/to/<title executable>.exe"
```

**1. Build and the tests.** The first command runs the platform-neutral tests on the Mac; the second builds for Windows and runs the tests of the app, the loader, the title tables and the profile reader under Wine; the third checks that nothing from the game is in the tree.

```bash
cargo test -p winmac-core -p winmac-loader -p winmac-game
```
```bash
tools/macos/test-wine.sh -p winmac -p winmac-loader -p winmac-game -p winmac-core
```
```bash
cargo xtask policy
```

**2. A load-only check (no game code runs).** `winmac run` without `--execute` maps the executable, places every patch that is switched on, prints one line for each and stops. Each line ends with `built in` (the table WinMac carries) or `from the profile`; a patch that does not find the bytes it expects says so and changes nothing.

```bash
WINMAC_GUARD_LOOKUP=1 WINMAC_MAPDATA_BUDGET=40 WINMAC_TIME_STEP_MAX=0.25 WINMAC_NO_HANG_WATCHDOG=1 WINMAC_OUTPUT=1280x720 tools/macos/winmac.sh run "$GAME" --console series-s
```

The same with your title profile (any path outside this repository), and with profiles turned off:

```bash
WINMAC_TITLE_PROFILE="/path/to/profile.toml" WINMAC_GUARD_LOOKUP=1 WINMAC_OUTPUT=1280x720 tools/macos/winmac.sh run "$GAME" --console series-s
```
```bash
WINMAC_TITLE_PROFILE=0 WINMAC_GUARD_LOOKUP=1 WINMAC_OUTPUT=1280x720 tools/macos/winmac.sh run "$GAME" --console series-s
```

The first line, `title profile`, says which profile was read and whether its BLAKE3 matches your executable (`none` and `not used: ...` say why not).

**3. Play, one command per lighting mode** (see [Lighting modes](#lighting-modes)). The patches the launcher turns on (the pager arena, mips on the card, 8 recording threads, the lookup guard, ...) take their tables as above.

| What | Command |
|---|---|
| The defaults: stand-in lighting, the title's size | `tools/macos/repro-native.sh "$GAME"` |
| Balanced hardware ray tracing | `RAYS=1 WINMAC_UPSCALER_MODE=balanced tools/macos/repro-native.sh "$GAME"` |
| Ray-traced lighting from the title's own programs | `RAYS=compute tools/macos/repro-native.sh "$GAME"` |
| The same at 1280x720 output (the fastest ray-traced setup) | `RAYS=compute WINMAC_OUTPUT=1280x720 tools/macos/repro-native.sh "$GAME"` |
| With your title profile in place of the built-in tables | `WINMAC_TITLE_PROFILE="/path/to/profile.toml" tools/macos/repro-native.sh "$GAME"` |
| With the built-in tables only (a profile in `<data_dir>/profiles/` ignored) | `WINMAC_TITLE_PROFILE=0 tools/macos/repro-native.sh "$GAME"` |

A new output size or a new lighting mode translates shaders again on its first starts (slow, things missing meanwhile): play past it once, quit, and start again before you judge it.

**4. A logged run and its score.** The run's log goes to `bench-logs/<name>.log` (git-ignored); the score is the frame rate of its 5-second windows (minimum, low percentiles, median, mean, and the share at 20, 25 and 30 fps), and the start-up lines say which patch was placed and from where.

```bash
WINMAC_GAME_EXE="$GAME" tools/macos/play-logged.sh mytest
```
```bash
tools/macos/score-bench.sh bench-logs/mytest.log
```
```bash
grep -E "^(title profile|shader names|hang watchdog|heap reports|lookup guard|map budget|mips on card|pager arena|stream budget|time step|resolution)|recording threads" bench-logs/mytest.log
```

**5. An A/B of two settings**, for example your profile against the built-in tables, or the two ray-traced setups. Stand still (or drive the same street in the same vehicle) in both, with nothing else running on the Mac:

```bash
WINMAC_TITLE_PROFILE="/path/to/profile.toml" WINMAC_GAME_EXE="$GAME" tools/macos/play-logged.sh ab-profile
```
```bash
WINMAC_TITLE_PROFILE=0 WINMAC_GAME_EXE="$GAME" tools/macos/play-logged.sh ab-builtin
```
```bash
tools/macos/score-bench.sh bench-logs/ab-profile.log bench-logs/ab-builtin.log
```

---

## Controls (PC layout, the default)

| Input | Action |
|---|---|
| Click in the window | Capture the mouse for the camera (F8 or Option+Esc gives the cursor back; plain Esc is the pause menu) |
| Mouse / trackpad movement | Camera |
| Left / right click | Right / left trigger |
| W A S D | Move |
| Shift / Space / F / R | A / X / Y / B |
| Tab / Q or E | Left / right shoulder |
| Left Ctrl or C / Z | Left / right stick click |
| V / Esc or P | View / Menu |
| Arrow keys | D-pad |
| I J K L | Camera from the keyboard |
| F10 | Settings menu |

`WINMAC_KEYMAP=legacy` brings back the older keyboard layout. Xbox and PlayStation pads work through SDL in Wine: see [docs/macos.md](docs/macos.md).

---

## Repository layout

| Path | What it is |
|---|---|
| `apps/winmac` | The `winmac.exe` program: commands and the run loop |
| `crates/winmac-loader` | Maps and patches the title's image and starts it |
| `crates/winmac-hle` | The console runtime: system library stand-ins, input, memory, the settings file |
| `crates/winmac-gpu` | D3D12.X to PC D3D12, and the native Metal backend in `src/metal/` |
| `crates/winmac-shader` | The shader recompiler (console GPU shaders to DXIL and Metal) |
| `crates/winmac-formats` | Texture layouts and codecs |
| `crates/winmac-game` | Build identification, hooks and shader-pack formats |
| `crates/winmac-metal-host`, `crates/winmac-metal-proto` | The macOS side of the Metal bridge and its protocol |
| `shaders/replace` | 64 tracing shaders and eight compute helpers, the heap layout include and the replacement format |
| `tools/macos` | Setup, the Wine build and its patches, launchers, `metal-bridge.sh`, the test runner |

## Development

```bash
cargo test --workspace
tools/macos/test-wine.sh --workspace   # GPU tests, under Wine
```

One fix per commit, and new behaviour behind a `WINMAC_*` switch. See [DEVELOPING.md](DEVELOPING.md).

## Licence

GPL-3.0-or-later. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
