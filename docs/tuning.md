# Tuning guide

> This guide comes from the original WinMac and is about its scripts and switches, which this fork still has. In
> HybridMac you choose the common settings in the window of `Start.command`. Replacement shaders are not part of this fork:
> where the guide speaks of bundled ones, think of a folder of your own ([asset-policy.md](asset-policy.md)).

How to set WinMac up for your Mac before the first start, and what to change while you play. Every setting has a working default; this page says what each one trades.

Three places hold settings, and the higher one wins:

1. **Environment variables** you put in front of a launcher (`WINMAC_*`, `RAYS`). They win over everything.
2. **The F10 menu** and its file, **`settings.ini`**, beside your saves.
3. **The launcher's defaults** (`tools/macos/play-main-mac.sh`, `tools/macos/rays.sh`, `tools/macos/repro-native.sh`).

```bash
# A variable before the launcher applies to that run only:
WINMAC_METAL_PRESENT_FILTER=linear tools/macos/repro-native.sh "/path/to/<title executable>.exe"
```

---

## 1. Pick a launcher

| Launcher | Use it for |
|---|---|
| `tools/macos/repro-native.sh <exe>` | **Recommended.** Native Metal backend, Series S profile, the title's own output size (the stand-in lighting unless `RAYS` says otherwise, see section 3) |
| `WINMAC_GAME_EXE=<exe> tools/macos/play-logged.sh <name>` | The same, with the session's log kept in `bench-logs/<name>.log` (frames over 100 ms are noted) |
| `tools/macos/play-main-mac.sh <exe>` | Apple's D3DMetal path. No Metal ray tracing |

`WINMAC_CONSOLE=series-x` plays the Series X profile (more memory and GPU load; Series S is the measured one).

The launchers press Enter on the first screens (20, 30 and 40 s in) so a start reaches the menu by itself. `WINMAC_KEYS=` (empty) turns that off.

---

## 2. The F10 settings menu

Press **F10** (fn+F10 on a Mac keyboard), or a pad's **View and Menu buttons together**. Arrows or the d-pad move, Enter or A changes a value, Esc or B goes back, Tab or the shoulders change the page. While the menu is open the game gets no input.

Each change takes effect at once and is written at once to `settings.ini`. `default` leaves what the launcher sets. The menu holds WinMac's own options only; the title's own settings stay the title's.

### Picture page

| Option | Values | Notes |
|---|---|---|
| Upscaler (MetalFX) | temporal, spatial, bilinear | What stands in for the title's FidelityFX upscaler; temporal is the sharpest |
| Frame generation | off, on | MetalFX frame interpolation, macOS 26 or newer. Off unless you turn it on. Shows one made picture between every two real ones; fast pans show streaks at the edges |
| FG motion clean-up | off, on | Mended motion vectors for frame generation: less flicker behind fast-moving things |
| Window scaling | nearest, linear, metalfx | How a picture smaller than the window is scaled to it. A larger one is averaged down, except with frame generation |
| Frame-rate counter | off, on | The counter at the top: fps, frame time, CPU, memory, shader progress. With frame generation the fps stay the real ones, and the pictures made in addition stand next to them, marked `FG` |

What frame generation costs: it makes motion look smoother, not the game faster. The author of the original measured
about 2.4 ms of GPU time for each real frame on a 24 GB M5 Pro standing in the city at 1920×1080 (WinMac v0.1.15); with
the GPU already busy the whole time the real frame rate went from 29.8 to about 28. With this fork, on such a Mac too,
the same road driven twice in one session (Series X, FSR 4, 25 December 2026) gave 27.3 real frames per second without
it and 25.1 with it, 49 pictures per second on the screen; a picture took 2.9 ms of GPU time to put out instead of 0.6.
Steady driving looked clean, very fast pans tore thin things and signs apart. A real picture is also shown up to half a
frame later, which you can feel as input delay. It works with FSR 4 and with MetalFX temporal, and only while the title
hands the upscaler depth and motion: not in menus, and not where the title uses its own upscaler. When it is on and
makes no picture, the log says why once, in a line starting `winmac_metal: frame generation makes no frame:`.

### Controls page

| Option | Values | Notes |
|---|---|---|
| Mouse look speed | 0.5x to 3x | Camera speed for the mouse and trackpad |
| Control scheme in the game | classic | Set it when the title's own control scheme is "Classic", so that the keys keep their actions. `default` is for the title's "Default" |

Below them the page lists the keys for a pad's buttons, because the title's own hints only show the buttons.

---

## 3. Ray-traced lighting (`RAYS`)

On the native Metal backend the title's own lighting can be ray traced: lamps light their own pools, shade is shade, and headlamps throw light where they point. `RAYS` in front of the launcher picks how:

| Setting | Lighting | Needs |
|---|---|---|
| nothing | The stand-ins: the translated shaders with an even fill light in place of the rays, flatter at night | nothing |
| **`RAYS=compute`** | The title's own ray programs, unchanged: its structure builder runs on the Mac and its ray passes walk the structures as translated compute (`tools/macos/rays-compute.sh`). No Metal ray queries | Nothing more. With a folder of your own that has them, eight compute helpers are used, too (`WINMAC_COMPUTE_PACK=0`: not) |
| **`RAYS=1`** | Metal hardware ray tracing with 64 tracing shaders and eight compute helpers | A folder of your own with these shaders; this fork has none. Native Metal backend. Also selected automatically with top-level `.compute.views` files or `WINMAC_SHADER_REPLACE_DIR` |
| **`RAYS=0`** | The stand-ins even with local tracing replacements installed | |
| `RAYS_PLUS=1` | With hardware ray tracing: takes all replacements in `shaders/replace` and `shaders/replace/rt` | as above |

```bash
RAYS=compute tools/macos/repro-native.sh "/path/to/<title executable>.exe"
RAYS=compute WINMAC_GAME_EXE="/path/to/<title executable>.exe" tools/macos/play-logged.sh compute1
```

**`RAYS=compute`** sets `WINMAC_BVH_BUILDER=1` (the builder's own programs run), `WINMAC_STRUCTURE_VIEWS=1` (a structure's view gives the ray programs its address; without it every ray misses), `WINMAC_BVH_BRANCH=3` (branch by node kind and box layout with compact parallel ray tests), `WINMAC_RAY_SKIP=0`, and `WINMAC_AMBIENT` and `WINMAC_ALPHA_LIGHT` empty (the stand-ins off). The launcher warns if `WINMAC_METAL_RT` is also set. The title keeps its own quality settings and output size, and the F10 menu is there as in the other modes. The first starts translate every shader again (its switches are part of the translation): about 4,900 programs over two starts of 2.5 minutes here. Measured on a 24 GB M5 Pro (night, standing, 1280x720 rendered for 1920x1080, frame generation off, three runs each): 18.5 fps (lowest 5 s window 16.2) with the GPU at 53 ms a frame, where the stand-ins give 22.7 fps (lowest 21.0) at 42 ms. The README's "Which to choose" says which mode suits what.

Mode 3 reuses direction signs across four child boxes and simplifies parallel ray tests. Use `WINMAC_BVH_BRANCH=2` for the previous implementation. Experimental `WINMAC_BVH_BRANCH=4` builds on mode 3. When a 32-bit box node straddles two 64 KiB pages, it fetches the remaining 48 bytes only through the second page's view. Each mode warms a separate shader cache.

To compare the compute pack, build with `tools/macos/winmac.sh --version` and run the same save with `RAYS=compute` and `WINMAC_COMPUTE_PACK=0` or `1`. Keep the BVH mode fixed. The pack changes auxiliary passes, leaving ray traversal in compute. The log reports `shader replaced hash=` for each active replacement. A custom `WINMAC_SHADER_REPLACE` list overrides the pack.

To profile the ray passes, set `WINMAC_METAL_GPU_TIMES=2 WINMAC_METAL_GPU_TIMES_ROWS=600 WINMAC_PROGRAM_NAMES=1` for both logged launches. Use a warm cache and the same view. Pick a program that runs once per rendered frame from the output of `tools/macos/score-compute.py --details` and pass its exact name as the marker.

```bash
tools/macos/score-compute.py --details --frame-marker "<program name>" bench-logs/branch2.log bench-logs/branch3.log
```

The first column estimates GPU milliseconds per rendered frame, counting all dispatches of each program. The marker must appear in every report in a single row with no mixed encoders. Check the dispatch counts against the frame summaries. A report boundary can fall partway through a frame.

**Default resolution** is the title's own unless `WINMAC_OUTPUT` sets it (below): 1920x1080 output in the Series S profile, 1120×624 internal rendering at Balanced (58%) on the supported build, scaled up by MetalFX temporal on native Metal. A smaller size set in the title's own saved settings leaves the output at 1920x1080.

### Compute ray measurements on the M5 Pro

The following runs used a 24 GB M5 Pro, the same nighttime save, 1280×720 rendering, 1920×1080 output and frame generation off. The original's eight compute helpers, which this fork leaves out, were active throughout. `tools/macos/score-window.py 76 105` selected about 25 seconds of gameplay per log. The camera angle matched, traffic varied and all four runs reported zero GPU errors.

| Run | Rendered FPS | GPU ms/frame |
|---|---:|---:|
| Mode 3, earlier run | 19.15 | 51.38 |
| Mode 4 | 19.05 | 51.62 |
| Mode 3, repeat | 18.69 | 52.68 |
| Mode 3 with an additional volumetric lighting shader | 19.29 | 50.96 |

Mode 4 fell within the observed range for mode 3. The default stays at 3. The last run used a local build of a 16-stride volumetric lighting shader (`6697dff15287e544.compute.hlsl`). Its pass took 0.183 ms per frame versus 0.209 ms in the mode 3 repeat, measured over the last five GPU reports. Other passes varied by more than this difference. The extra shader remains outside the pack pending broader visual and performance tests.

### Balanced rendering

```bash
RAYS=1 WINMAC_UPSCALER_MODE=balanced tools/macos/repro-native.sh "/path/to/<title executable>.exe"
```

At 1920×1080 output this asks the game for 1120×624 internal rendering instead of 1280×720, about 24% fewer pixels. The window, UI output resolution and lighting selection stay the same. Fine details may look softer. Balanced (58%) is the default for all lighting modes. Choose **Graphics → Render quality → Quality** or set `WINMAC_UPSCALER_MODE=quality` for the game’s original render dimensions.

This startup option uses the FidelityFX render-size function on the supported executable. It checks the executable hash and function entry before installing the hook. Other builds keep their own dimensions. The balanced size is 58% per side rounded to 16 pixels, capped at the game's own size. Check `MetalFX upscaling first dispatch` in the log to verify input and output dimensions.

For experiments, `WINMAC_UPSCALER_MODE` also accepts whole percentages from `58%` through `66%`. For a little more detail, `RAYS=1 WINMAC_UPSCALER_MODE=60%` requests 1152×656 at 1080p output. Include the percent sign. `balanced` is equivalent to `58%`. `quality` keeps the original size, which is slightly higher than `66%`.

### Output size (`WINMAC_OUTPUT`)

`WINMAC_OUTPUT=<width>x<height>` makes the title's output that size, one of its display modes; on the Series S profile at most 1920x1080 (its back buffers hold no more). Five short runs on 25 December 2026 tried more there: a larger output, or a larger render size than that profile's own, ends the title while it loads, with a larger pool for its pictures too. At 1280×720 output, Balanced renders at 736×416 on the supported build. It is the way to run `RAYS=compute` faster:

```bash
RAYS=compute WINMAC_OUTPUT=1280x720 tools/macos/repro-native.sh "/path/to/<title executable>.exe"
```

| `RAYS=compute WINMAC_UPSCALER_MODE=quality`, 24 GB M5 Pro, night, standing, frame generation off | fps (lowest 5 s window) | GPU ms |
|---|---|---|
| 1280x720 output, 853x480 rendered (two warm runs) | 24.6 (24.4), 24.4 (24.1) | 40 |
| 1920x1080 output, 1280x720 rendered (the title's own; three runs) | 18.5 on average (16.2) | 53 |

The first starts at a new size translate shaders again (about 4,200 programs over two starts at 1280x720 here). The first of them stopped by itself about a minute into play: the title's own hang check, which ends the title when frames stall that long while shaders are translated. Start it again; `WINMAC_NO_HANG_WATCHDOG=1` turns that check off.

It changes the title's code at load (`crates/winmac-loader/src/resolution.rs`), at places built in for the supported build, or named by a **title profile**'s `[resolution]` in their place (`docs/asset-policy.md`). Every place is compared before anything is written: on another build the run says `resolution not applied` and the title keeps its own size. The section, every offset an RVA in the executable and every `bytes` what is there in your copy:

```toml
[resolution]
# The block that hands the saved output size to the screen size: 61 bytes of
# mov ecx,[rip+d] / mov eax,[rsi+w] / cmp / jne / mov edx,[rsi+h] / call setter / jmp /
# mov edi,[rsi+h] / mov ebp,[rip+d] / mov ecx,eax / mov edx,edi / call setter /
# cmp ebp,edi / je / mov cl,1 / call (the height changed).
output = { rva = 0x..., bytes = [...] }
pool_check = { rva = 0x..., bytes = [0x48, 0x3d, ..., 0x76, 0x01, 0xcc] }  # cmp rax, imm32 ; jbe +1 ; int3
divide = { rva = 0x..., bytes = [0xf7, 0xb7, ...] }                        # div dword [rdi + disp32]
padding = { rva = 0x..., bytes = [0xcc, ...] }                             # 15 or more int3 of padding
modes = [[1280, 720], [1664, 936], [1920, 1080]]                           # the title's display modes
```

The run checks that each place holds those instructions and compares every byte before it writes any; one that differs leaves the title as it is (`resolution not applied`, with the reason). The start-up lines say which profile was read (`title profile`) and what came of it (`resolution on: the title's output is 1280x720`).

### Render size as a Series X (`WINMAC_RENDER_AT`)

`WINMAC_RENDER_AT=<width>x<height>` sets the size the title renders at before upscaling, with `WINMAC_CONSOLE=series-x` and `WINMAC_SERIES_X_TEMPORAL=1` only, and only with a title profile (`WINMAC_TITLE_PROFILE`) that has `[series_x_temporal]`. `WINMAC_OUTPUT` has to be 1920x1080, 2560x1440 or 3840x2160. The size is one of 1280x720, 1472x828, 1664x936, 1920x1080 and 2560x1440, never larger than the output, and the output has to be less than three times as wide and as high: so all but 1280x720 go with 3840x2160. 2560x1440 is the largest the title has itself; told to render at 3840x2160 it ended itself while it loaded. A size that does not fit is left out, and the title keeps the one it would have had. Without the variable nothing changes. In the window it is **Rendered at**.

```bash
WINMAC_CONSOLE=series-x WINMAC_SERIES_X_TEMPORAL=1 WINMAC_UPSCALER_MODE=quality WINMAC_OUTPUT=3840x2160 WINMAC_RENDER_AT=1920x1080 \
    WINMAC_TITLE_PROFILE=/path/to/title.toml tools/macos/repro-native.sh "/path/to/<title executable>.exe"
```

Only some of the pairs the window offers were tried, each for about a minute, with the character standing still. `tools/starter/kern/optionen.py` (`PROBEN`) lists those that ran, with their frame rate.

### Frame rate (`WINMAC_FRAME_HZ`)

The title asks for a frame every 33.3 ms. `WINMAC_FRAME_HZ=40`, `60` or `max` lets frames come sooner in the loaded world. Menus and loading screens keep the title's interval, and with `WINMAC_WRAP_COLD_REAP=1`, which `Start.command` sets, so does the world until that clearing up is over, at the latest with the 3600th frame after the start. It is a limit and makes nothing faster. The log says `frame interval raised` when it begins (`WINMAC_LOG` with `winmac_gpu::frame=info`). Without the variable the title's interval stays. In the window it is **Frame rate**. The title keeps a shortest time step of 1/30 s. As long as the limit is up, that step is 1/120 s, otherwise the title's own clock would run too fast above 30 frames per second (`the title's least step` in the log). In a run without a limit that clock kept its pace. Driving above 30 has not been tried.

### Replacement shaders

**After adding replacement shaders, build WinMac again.** Shader sources (`<hash>.<stage>.hlsl`) put in `shaders/replace` are compiled only when WinMac is built, into `target/shader-replace`. Run `tools/macos/winmac.sh --version`, then start the game. A folder of compiled replacements (`.dxil` with their `.views` files) named by `WINMAC_SHADER_REPLACE_DIR` needs no build; give it as a `Z:\...` path, and name the programs to replace with `WINMAC_SHADER_REPLACE=<hash>,<hash>,...` (the launcher lists them by itself only from `shaders/replace`).

---

## 4. Mouse and keyboard

| Variable | Default | Effect |
|---|---|---|
| `WINMAC_KEYMAP` | `pc` | `legacy` brings back the older keyboard table |
| `WINMAC_PROMPTS` | off; the starter sets `keyboard` for *Keyboard and mouse* | The title's hints show the keys and mouse buttons of the table in use in place of a controller's buttons: `keyboard` always, `auto` (or `1`) after the last device used. Needs a title profile with `[prompts]` |
| `WINMAC_MOUSE_PAD` | on | `0` turns mouse look and the mouse buttons off (gas and brake are then only on O and U) |
| `WINMAC_MOUSE_SENS`, `WINMAC_MOUSE_DEADZONE` | | Mouse look speed and dead zone |
| `WINMAC_STEER_RAMP` | on | A / D steering ramps to full lock in about 110 ms; `0` is instant |
| `WINMAC_STICK_DEADZONE` | `0.15` | A pad's stick dead zone |
| `WINMAC_PAD_RUMBLE` | `0` | `1` turns pad rumble on |
| `WINMAC_ONE_PAD` | `leaves` | The game sees one pad, driven by the controllers, the keyboard and the mouse. It goes while the controller you play with is gone, so that the game can pause; with `1` it never goes. `0` gives each its own |
| `WINMAC_NATIVE_PADS` | `any` with Controller | WinMac reads every controller that macOS knows directly, a DualSense first. Not set: a DualSense alone. Only with `WINMAC_CONTROLLER=dualsense` |
| `WINMAC_PAD_RESCUE` | `1` with Controller through Wine | When macOS has a controller that Wine's XInput has not had for 3 s, WinMac reads it itself until XInput has one again |

Left click is the right trigger and right click the left trigger, each a full press.

---

## 5. Memory

| Mac | What to do |
|---|---|
| 16 GB | `WINMAC_SET=16gb` (reads `tools/macos/sets/16gb.txt`: textures given up earlier, shader containers kept on disk) |
| 24 GB | Nothing; the launcher sets a Metal budget of 45 % of memory and logs memory every 5 s |
| 32 GB | Nothing; as 24 GB |
| 48 GB and more | Nothing. If runs slow down partway, see [SLOW-RUNS.md](SLOW-RUNS.md) for the wire limit |

If memory is tight or textures turn to coloured noise:

| Variable | Effect |
|---|---|
| `WINMAC_METAL_TEX_MIP_DROP=0..3` | Leaves out the finest levels of large textures (saves memory, less sharp). Default 0 |
| `WINMAC_METAL_BUDGET_GB=<n>` | Above this the device gives empty heaps back at once |
| `WINMAC_METAL_GOVERNOR=1` | Frees unused textures when the device nears its working set |
| `WINMAC_METAL_ATOMIC_ROOM=1` | Off unless set; the starter sets it on M1 to M4 with 24 GB of memory or more. Empty memory behind every texture of 8 or 16 bits a pixel that shaders write. Shaders do atomic operations on some of them, which exist for 32 bits only. On an M4 such writes were seen to go past the end of the texture, into whatever lies there, as if it had 32 bits a pixel; with this they end in the empty memory. The picture, the formats and the shaders stay as they are. It takes several hundred MB, too much for a Mac with 16 or 18 GB. `2` does the same for the writable copies of depth textures and takes about twice as much; the starter takes it with more than 32 GB. The log's lines `metal atomic room` name the number of textures and the memory it takes. An M5 wrote nothing past the end in our test and does not need it |

---

### Memory with two addresses (`WINMAC_M4_VIS_ALIAS`)

Some of the game's memory has two addresses on the graphics chip. What is written through one address must be read the same through the other. Metal does
that when a barrier asks for it (`MTL4VisibilityOptionResourceAlias`), and then the chip empties its caches at that barrier.

| Value | Which barriers ask for it |
|---|---|
| `0` | None. Parts of the picture, above all with ray tracing, may use old data. An M3 or M4 gets this once something went wrong with `2`, see below |
| `1` | All of them. This is what every Mac had until now, and what M1, M2, M5 and newer chips still get |
| `2` | Only those where memory with two addresses may be involved. Whatever is not known keeps it. M3 and M4 get this |

No barrier is left out with `2`, and none is moved. Only the request is missing where it is not needed. `0` also takes away the barriers that `1` and `2` add at the
start of every pass.

**Why M3 and M4 get `2`:** on an M3 Max and on an M4 Max the graphics chip stood still for about half a second after some minutes, and macOS ended the work in
flight. Another project reported the same message on M3 and M4 chips, and no more of them with this request off, but two other settings had changed along with
it. So the request is **suspected, not proven**. We have no M3 or M4 here: nobody has measured yet whether `2` helps there. On our M5 Pro we never had this
hang, not with `1` either.

If your M3 or M4 still hangs with `2`, that does not clear the request yet, because part of the barriers keep it. So the launcher does the next step by itself: once
the chip dropped out or hung with `2`, or a session with it was cut off, the game starts with `0` on that Mac, and a sentence says so. That is step 1.

**If it happens again with `0`**, the request alone is not the reason, or the session was cut off by something else, a power cut for example: the launcher cannot
tell. Either way step 2 follows, again by itself and with a sentence: from the next start on the game also gets the most careful settings we have for these chips.
**Nobody knows yet if they help**: no M3 or M4 has run with them.

| Step 2 also sets | Why | Cost on an M5 Pro |
|---|---|---|
| `WINMAC_M4_RT_QUEUE2=0` | One command queue. On an M3 Max the first work that macOS ended was the part that waits for the second one | 0.7 to 1.2 ms a frame, measured |
| `WINMAC_M4_RT_NEBEN=0`, `WINMAC_M4_RT_TOPS=0` | The chip builds the ray tracing structures alone, with nothing drawn beside them and every barrier in place, as in the original | 0.1 to 0.2 ms, measured |
| `WINMAC_M4_RT_KETTE=0` | Without the ones above it has nothing left to do | about 0.4 ms, measured with an earlier value |
| `WINMAC_METAL_BUF_HEAP_MB=64` | Heaps of this size for buffers, not 32 MB: all our sessions with the four settings above had them | about 0.06 GB more memory that stays empty, measured |

Together that is 1.2 to 1.8 ms a frame (calculated, not measured in one session). These five ran together in 69 sessions of earlier versions on our M5 Pro, with `1`
and never with `0`. In one of them the chip had an error, after a measuring tool had halted the game for two seconds. Without ray tracing only the last one changes
anything.

`alias auto` takes back both steps. To compare, you can also choose a value yourself: that always goes first, sets only this one variable, and the launcher then
leaves it alone. Each command holds from the next start on, also for the app, and changes no file in this folder:

```bash
./Start.command alias 0        # or 1, or 2
./Start.command alias          # says which value the next start uses, which step that is and why
./Start.command alias auto     # back to what this Mac gets
```

Shaders stay valid, with both steps. The session log has a line a minute, `winmac_metal: barriers with ResourceAlias in 60 s`, with how many asked for it and how
many did not. Its summary says which step the game ran with (`Precaution step 2 of 2`), and so does the report. If you report a hang, please send that log.

Without the launcher, the variable is not set and nothing asks for it. `WINMAC_M4_VIS_ALIAS_ALT=<seconds>:<beat>` is for measuring in one run: the value for that
many seconds, then in turn with the value below it, `beat` seconds each. `tools/macos/tests/resource-alias.sh` checks `1` and `2` on this Mac without the game.

## 6. Picture and speed

| Variable | Default | Effect |
|---|---|---|
| `WINMAC_FIDELITYFX_METALFX` | `temporal` | `spatial`, `bilinear`, or `0` for the title's own upscaler |
| `WINMAC_METALFX_FG` | `0` | `1`: MetalFX frame generation. Off in this fork unless you ask for it |
| `WINMAC_METALFX_FG_CLEAN` | `1` | Motion-vector clean-up for frame generation; without that it does nothing |
| `WINMAC_METALFX_FG_PRESERVE` | `1` | The clean-up mends only the motion vectors the title left out and keeps the valid ones as they are. `0`: it spreads the nearest surface's over its edges too, which drags the road along behind a car |
| `WINMAC_METALFX_FG_GUARD` | `1` | Where the two real pictures agree and the made one differs from both, their middle is shown. Keeps still things (signs, wires, the map) still; faint fine detail that moves can look softer in the made pictures for it. `0` shows them as MetalFX left them |
| `WINMAC_METALFX_FG_SPACING` | on for the M5 family | Below about 22 real frames a second: the real picture waits half the time between two of them behind the made one, corrected with the times at which the window showed them. Above that, and with `0`, the wait is a third of it, 14 ms at most |
| `WINMAC_METALFX_FG_SHOTS` | off | A folder. Of every 200th made picture, 12 at most, it gets four files in the size of the title's picture: the real one before, the made one with and without the guard, the real one after. For judging frame generation; costs time when it writes |
| `WINMAC_HDR` | off | `1`: HDR output with the native Metal backend. The title hears that the display shows HDR, up to 1000 nits or what the window's screen can do. Its picture comes in 10-bit PQ codes and goes to the window as linear light in 16 bits, fitted in one place to what the screen shows at that moment (ITU-R BT.2390); the interface, the counter and the notices are blended in light, with the white of macOS. Stays off with frame generation, and on a screen that shows less than twice its white. The log says `HDR:` and why |
| `WINMAC_HDR_WHITE` | `203` | How many nits of the title are the white of macOS, 80 to 500. Lower makes the whole picture brighter. 203 is the reference white of ITU-R BT.2408 |
| `WINMAC_HDR_SCREEN` | the window's screen | `<now>:<at most>`, for tests: a screen by how many times brighter than white it gets, such as `1.2:16`. macOS is not asked then |
| `WINMAC_METAL_AMBIENT_RECIP` | on for estimated lighting | `1` computes the estimated lighting weights with reciprocals. Keeps all samples, with small rounding changes. Applies only to `WINMAC_AMBIENT=estimate`. |
| `WINMAC_METAL_AMBIENT_SHADE` | on for estimated lighting | `1` reuses reciprocals in the full-resolution estimated light pass. Keeps all 12 occlusion samples. Can be combined with `WINMAC_METAL_AMBIENT_RECIP`. |
| `WINMAC_METAL_AMBIENT_LARGE_GROUPS` | on for estimated lighting | `0` restores 8×8 groups. The launcher uses 32×32 groups for native estimated shading when the pipeline supports 1,024 threads. Falls back to 8×8. |
| `WINMAC_METAL_AMBIENT_UNROLL` | on for estimated lighting | `0` restores the compiler default. The launcher asks Metal to unroll the estimated lighting gather loop six iterations at a time. Keeps all 2,304 cells per point. |
| `WINMAC_METAL_RETINA` | `1` | Draws at the display's own pixels. `0` if you get a black window |
| `WINMAC_METAL_PRESENT_FILTER` | `nearest` | `linear` or `metalfx` scaling to the window, for a picture smaller than the window. A larger one is averaged down whatever is set here, except with frame generation |
| `WINMAC_METAL_ASPECT_16_9` | `1` | **Graphics → Aspect ratio** applies on the next launch. **Fit 16:9** keeps the picture centered in windowed and fullscreen modes with black bars where needed. **Stretch to fill** (`0`) uses the entire window, which can distort the picture. |
| `WINMAC_METAL_FPS_OVERLAY` | on | `0` hides the counter; `WINMAC_METAL_HUD_SCALE=1..6` sizes it |
| `WINMAC_METAL_NO_APP_NAP` | `1` | Keeps macOS App Nap away from the game's process only |
| `WINMAC_METAL_BUFFER_CACHE` | `1` | Keeps buffer view entries per recording thread while nothing moves; `0` off |
| `WINMAC_METAL_SYNC_SCRATCH` | off | `1` reuses empty descriptor vectors on each recording thread, up to 640 KiB per thread |
| `WINMAC_MIP_BANDS` | off | `1` splits large streamed 2D mip levels across the storage thread and up to three helpers. |
| `WINMAC_CROWD_DENSITY` | `0.5` | How much of the title's own crowd is about, 0 to 1.5 (`0.5` or `50%`). `1` is the title's own |
| `WINMAC_TRAFFIC_DENSITY` | `0.5` | The same for vehicles, on the road and parked |
| `WINMAC_DRAW_SCALE` | `0.7` | How far the world's detail is drawn, as a part of the title's own, 0.2 to 1.5. Lower is lighter, and far things appear later. `1` leaves it alone |

**Textures packed in BCPack.** Many of the title's textures are stored in Microsoft's BCPack format. WinMac unpacks them with the format's constant tables, which are built in (`crates/winmac-formats/src/bcpack-tables.bin`; in this fork the file is not part of the repository, [Setup gets it](asset-policy.md)). `WINMAC_BCPACK_TABLES=<file>` reads another copy of the tables instead (a macOS or `Z:\...` path); you should not need it.

Shader cache: the first start, and the first start after an update that changes the translator, translates every shader again: 10 minutes or more at 1 to 15 fps, with things such as water missing until their shaders are done. Quit when the counter's `Shaders N left` reaches 0 and start again. `WINMAC_METAL_CACHE=<folder>` moves the cache; `WINMAC_METAL_NO_CACHE=1` bypasses it.

---

## 7. `settings.ini`

The F10 menu writes `settings.ini` beside the saves:

```
<Wine prefix>/drive_c/users/crossover/AppData/Local/winmac/data/<title id>/settings.ini
```

The default prefix is `target/wineprefix-play` (set `WINEPREFIX` to use another). You can edit the file by hand with the game closed. Example:

```ini
[picture]
upscaler = temporal
present_filter = metalfx
frame_counter = on

[controls]
mouse_speed = 1x
```

With the native Metal launcher, an explicit `WINMAC_METALFX_FG=0` or `WINMAC_METALFX_FG=1` overrides `frame_generation`
for that launch. `WINMAC_METALFX_FG_CLEAN` works the same way for `frame_generation_cleanup`. Omit either switch to use its
saved setting. The starter of HybridMac always gives both, so its choice holds at every start. Launching leaves the file
unchanged, and you can still change either option in F10 while you play.

A value the option does not take is reported in the log and ignored. Keys from older versions are left in the file and not used.

---

## 8. When something is wrong

| Symptom | Try |
|---|---|
| Input stops right after an update, or the mouse does nothing | Build the Metal bridge again (`sh tools/macos/metal-bridge.sh target/metal <mingw compiler>`). A bridge older than the program reads the wrong fields |
| A crash some seconds into the start after an update | The same: rebuild the bridge |
| Skin or other surfaces in one flat colour, `BCPack requests fail` in the log | The BCPack tables did not load: unset `WINMAC_BCPACK_TABLES`, or check the file it names (section 6) |
| Very slow first minutes | Shaders are being translated; watch the counter's `Shaders N left` |
| Black window | `WINMAC_METAL_RETINA=0` |
| On an M3 or M4 the picture stops for half a second and the game ends or goes black, `Metal 4 frame failed` in the log | `./Start.command alias`, section 5 |
| Runs slow down after hours of play | App Nap or the wire limit: see [SLOW-RUNS.md](SLOW-RUNS.md) |
| A pad is not seen | [macos.md](macos.md), game controllers |

More switches, and the problems they solve: [macos.md](macos.md).
