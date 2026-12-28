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

The menu looks like HybridMac's window, light or dark as macOS is, and is as large as the picture allows, from a small window to 4K. The Metal bridge draws it once for each change, over every picture shown and over the made ones of frame generation too, in SDR and in HDR. If it cannot, the plain text panel of earlier versions stands in. `WINMAC_HYBRID_MENU=0` always shows that one.

Each change takes effect at once and is written at once to `settings.ini`. `default` leaves what the launcher sets. The menu holds WinMac's own options only; the title's own settings stay the title's.

### Picture page

| Option | Values | Notes |
|---|---|---|
| Upscaler (MetalFX) | temporal, spatial, bilinear | What stands in for the title's FidelityFX upscaler; temporal is the sharpest |
| Frame generation | off, metalfx, redstone | By Apple MetalFX (macOS 26 or newer) or AMD Redstone. Shows one made picture between every two real ones, at even gaps; fast pans show streaks at the edges |
| Window scaling | nearest, linear, metalfx | How a picture smaller than the window is scaled to it. A larger one is averaged down, except with frame generation |
| Frame-rate counter | off, on | The counter at the top: fps, frame time, CPU, memory, shader progress. With frame generation the fps stay the real ones, and the pictures made in addition stand next to them, marked `FG` |

What frame generation costs: it makes motion look smoother, not the game faster. The author of the original measured
about 2.4 ms of GPU time for each real frame on a 24 GB M5 Pro standing in the city at 1920×1080 (WinMac v0.1.15); with
the GPU already busy the whole time the real frame rate went from 29.8 to about 28. With this fork, on such a Mac too,
the same road driven twice in one session (Series X, FSR 4, 25 December 2026) gave 27.3 real frames per second without
it and 25.1 with it, 49 pictures per second on the screen; a picture took 2.9 ms of GPU time to put out instead of 0.6.
Steady driving looked clean, very fast pans tore thin things and signs apart. A real picture is also shown about half a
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

`WINMAC_OUTPUT=<width>x<height>` makes the title's output that size, one of its display modes; on the Series S profile too. There, with an output above 1920x1080 or a `WINMAC_RENDER_AT` above 1280x720, the title also gets what it has as a Series X for its render targets: the pool whose pages they share and the heap of those that share none. Its own are enough for 1280x720 behind 1920x1080 only, and a target that finds no room stops the title while it loads: five runs on 25 December 2026 with the larger pool alone ended there. Both places are found by their shape, and the line `render heap` says so in the log. At 1280×720 output, Balanced renders at 736×416 on the supported build. It is the way to run `RAYS=compute` faster:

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

### Render size (`WINMAC_RENDER_AT`)

`WINMAC_RENDER_AT=<width>x<height>` sets the size the title renders at before upscaling, as a Series X with `WINMAC_SERIES_X_TEMPORAL=1` and a title profile (`WINMAC_TITLE_PROFILE`) that has `[series_x_temporal]`, and as a Series S (`WINMAC_CONSOLE=series-s`) without either: that one picks this upscaler by itself. `WINMAC_OUTPUT` has to be 1920x1080, 2560x1440 or 3840x2160. The size is one of 960x544, 992x560, 1120x624, 1280x720, 1472x828, 1664x936, 1920x1080 and 2560x1440, never larger than the output, and the output has to be less than three times as wide and as high: so 1472x828 and larger go with 3840x2160. The three below 1280x720 (50, 52 and 58 % a side) go only with `WINMAC_CONSOLE=series-s` and an output of 1920x1080. 2560x1440 is the largest the title has itself; told to render at 3840x2160 it ended itself while it loaded. A size that does not fit is left out, and the title keeps the one it would have had. Without the variable nothing changes. In the window it is **Rendered at**.

```bash
WINMAC_CONSOLE=series-x WINMAC_SERIES_X_TEMPORAL=1 WINMAC_UPSCALER_MODE=quality WINMAC_OUTPUT=3840x2160 WINMAC_RENDER_AT=1920x1080 \
    WINMAC_TITLE_PROFILE=/path/to/title.toml tools/macos/repro-native.sh "/path/to/<title executable>.exe"
```

Only some of the pairs the window offers were tried, each for about a minute, with the character standing still. `tools/starter/kern/optionen.py` (`PROBEN`) lists those that ran, with their frame rate.

### Frame rate (`WINMAC_FRAME_HZ`)

The title asks for a frame every 33.3 ms. `WINMAC_FRAME_HZ=40`, `60` or `max` lets frames come sooner in the loaded world. Menus and loading screens keep the title's interval, and with `WINMAC_WRAP_COLD_REAP=1`, which `Start.command` sets, so does the world until that clearing up is over, at the latest with the 3600th frame after the start. It is a limit and makes nothing faster. The log says `frame interval raised` when it begins (`WINMAC_LOG` with `winmac_gpu::frame=info`). Without the variable the title's interval stays. In the window it is **Frame rate**. The title keeps a shortest time step of 1/30 s. As long as the limit is up, that step is 1/120 s, otherwise the title's own clock would run too fast above 30 frames per second (`the title's least step` in the log). In a run without a limit that clock kept its pace. Driving above 30 has not been tried.

`WINMAC_FRAME_HZ_SHOWN=<n>` is a second limit, for the real and the made pictures of frame generation together. One is made between every two real ones, so the title draws half of them: 80 holds it to 40. It counts only while frame generation is on, also when the F10 menu turns it on, and only with the world on the screen: menus and loading get no pictures in between and keep their rate. It only holds back: what `WINMAC_FRAME_HZ` or the title itself allows still counts. Below 60 the title draws fewer than its own 30. At 30 the title takes 15 steps a second, and 1/15 s is its longest one: with fewer real pictures than that its clock falls behind. The log says `real and made pictures together have a limit` once it counts. In the window it is **Limit with frame generation**. Not tried in the game yet.

### Input lag (`WINMAC_ANTI_LAG`)

The title works out a picture in three steps, and each hands on to the next: it looks at the controller and works out the world, it records the picture, and it hands it over and waits for its clock. Whatever is slowest, the graphics chip or the limit of the frame rate, makes all steps before it fill up, so that a press of a button stands in line behind two finished pictures.

`WINMAC_ANTI_LAG=1` holds the title right before it looks, for as long as the picture would only lie around later. How long that is the bridge works out for every picture from what the graphics chip did with the last ones (`tools/metal/bridge/anti-lag.h`). It is nothing for a title that is itself what everything waits for. While it is on, the controllers are also read at that moment instead of every 8 ms. The window sets it to 1; its switch is in the card **Frame generation**, and F10 has one too.

Measured on an M5 Pro with AMD Redstone, 1280 × 720 to 1080p, the character standing still, from a push of the stick to the first real picture that shows it, about 110 pushes each:

| Limit | Off | On | Real frames per second |
|---|---|---|---|
| 30 | 141 ms | 96 ms | 30.0 and 30.0 |
| 60 (the graphics chip is the limit) | 125 ms | 92 ms | 32.4 and 31.9 |

The made picture ahead of it, which shows half of the movement, comes about 16 ms sooner.

On a drive through the city without generated pictures it was 97 ms without and 82 ms with it, from the title's look at the controller to the picture on the screen, with 26.3 and 26.4 pictures per second. At a steady 30 it was up to 50 ms less; where the processor was the limit there was no difference, for then nothing stands in line.

### Replacement shaders

**After adding replacement shaders, build WinMac again.** Shader sources (`<hash>.<stage>.hlsl`) put in `shaders/replace` are compiled only when WinMac is built, into `target/shader-replace`. Run `tools/macos/winmac.sh --version`, then start the game. A folder of compiled replacements (`.dxil` with their `.views` files) named by `WINMAC_SHADER_REPLACE_DIR` needs no build; give it as a `Z:\...` path, and name the programs to replace with `WINMAC_SHADER_REPLACE=<hash>,<hash>,...` (the launcher lists them by itself only from `shaders/replace`).

---

## 4. Mouse and keyboard

| Variable | Default | Effect |
|---|---|---|
| `WINMAC_KEYMAP` | `pc` | `legacy` brings back the older keyboard table |
| `WINMAC_PROMPTS` | | `playstation` or `keyboard`: the game's own hints show those instead of its Xbox buttons. It needs `[prompts]` in a title profile (Setup's title notes have it). With keys, each button has one of the PC layout that presses it on foot and with the driving keys, with the letter of this Mac's keyboard; a button without such a key keeps the game's symbol. The starter sets it (**Button symbols**) |
| `WINMAC_PROMPTS_DUMP` | | A folder: the interface's movies the game loads are written there, with a list and the new copy of the symbols. For a diagnosis only; they are the game's and stay on this Mac |
| `WINMAC_MOUSE_PAD` | on | `0` turns mouse look and the mouse buttons off (gas and brake are then only on O and U) and leaves the pointer alone. `pointer`: they are off too, but a click into the game still hides the pointer, and F8 gives it back. HybridMac's window sets that with **Mouse beside the controller** off |
| `WINMAC_MOUSE_SENS`, `WINMAC_MOUSE_DEADZONE` | | Mouse look speed and dead zone |
| `WINMAC_STEER_RAMP` | on | A / D steering ramps to full lock in about 110 ms; `0` is instant |
| `WINMAC_STICK_DEADZONE` | `0.15` | A pad's stick dead zone |
| `WINMAC_PAD_RUMBLE` | `0` | `1` turns pad rumble on |
| `WINMAC_ONE_PAD` | `leaves` | The game sees one pad, driven by the controllers, the keyboard and the mouse. It goes while the controller you play with is gone, so that the game can pause; with `1` it never goes. `0` gives each its own |
| `WINMAC_NATIVE_PADS` | `any` with Controller | WinMac reads every controller that macOS knows directly, a DualSense first. Not set: a DualSense alone. Only with `WINMAC_CONTROLLER=dualsense` |
| `WINMAC_PAD_RESCUE` | `1` with Controller (backup) | When macOS has a controller that Wine's XInput has not had for 3 s, WinMac reads it itself until XInput has one again |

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
| `WINMAC_METAL_ATOMIC_ROOM=1` | Off unless set; the starter sets it on M1 to M4 with 16 GB of memory or more. Empty memory behind every texture of 8 or 16 bits a pixel that shaders write. Shaders do atomic operations on some of them, which exist for 32 bits only. On an M4 such writes were seen to go past the end of the texture, into whatever lies there, as if it had 32 bits a pixel, and an M1 in an iPad did the same in our test (it changed 12,288 bytes behind a texture of 8 bits and 8,192 behind one of 16); with this they end in the empty memory. The picture, the formats and the shaders stay as they are. It took 364 MB on an M1 Max with Series S (read in its log). That is a lot for a Mac with 16 or 18 GB, but without it such a write would hit memory that something else uses. `2` does the same for the writable copies of depth textures and takes about twice as much; the starter takes it with more than 32 GB. The log's lines `metal atomic room` name the number of textures and the memory it takes. An M5 wrote nothing past the end in our test and does not need it |

---

### What each chip gets

Some switches for the graphics chip depend on which one it is. HybridMac's window and `Start.command` take them from one table (`KARTE` in `tools/starter/kern/umgebung.py`):

| Switch | M1, M2 | M3, M4 | M5, M6 | What it decides |
|---|---|---|---|---|
| `WINMAC_METAL_DIRECT_INDIRECT_COMPUTE` | `1` | `1` | `1` | How a program learns how much it has to calculate (below) |
| `WINMAC_M4_VIS_ALIAS` | `3` | `3` | `1` | Which barriers empty the caches of the chip (next heading) |
| `WINMAC_METAL_ALIAS_OWN` | `1` | `1` | not set | Whether every byte of the game has one address on the chip, so that hardly any barrier has to (next heading) |
| `WINMAC_M4_RT_ECKEN` | `1` | `1` | not set | Whether triangles with impossible corners (no number, infinite, very far away) are repaired before they go into the structures that rays are traced through. They have no size then, and no ray hits them |
| `WINMAC_M4_RT_NIE` | `1` | `1` | not set | Whether such a structure is built in full when the game asks to refresh it and nothing has built it yet: its memory still holds whatever lay there |
| `WINMAC_M4_RAY_START` | not set | `5` | not set | Whether a tiny program of ours goes ahead of one that traces rays, where rays would be the first work of a pass or come right behind a barrier that empties the caches (below) |
| `WINMAC_DRAIN_BEFORE` | `4fb41636:cut` | `4fb41636` | `4fb41636:cut` | Whether the processor waits for the chip twice a frame (below) |
| `WINMAC_METAL4_TBDR_OVERLAP` | `0` | `0` | `1` | What a pass that draws waits for: with all it does, or often only with its pixels (below) |
| `WINMAC_M4_SHADOW_OVERLAP` | `2` | `2` | `2` | Whether the programs that pick what to draw next wait only for the corners of the pass ahead of them: behind shadow maps with `1`, behind others too with `2`. It does something only with a `1` in the row above, and with a list of passes where this is safe, which "Make native" makes |
| `WINMAC_HAIR_ATOMIC64` | not set | `1` | `1` | Whether hair, leaves and fences are drawn with an instruction of the chip instead of locks |
| `WINMAC_M4_HANDOFF_GATE` | `2` | `2` | `2` | Whether the queues of the chip wait there for each other, or get their work only when what it waits for is done (section 6) |

A chip that HybridMac does not know gets what an M5 gets, but the locks for hair. Shaders that are ready stay valid with every value, except that "Make native" makes those for hair once more
when `WINMAC_HAIR_ATOMIC64` changes.

### Memory with two addresses (`WINMAC_M4_VIS_ALIAS`)

Some of the game's memory has two addresses on the graphics chip. What is written through one address must be read the same through the other. Metal does
that when a barrier asks for it (`MTL4VisibilityOptionResourceAlias`), and then the chip empties its caches at that barrier.

| Value | Which barriers ask for it |
|---|---|
| `0` | None. Parts of the picture, above all with ray tracing, may use old data, and on an M4 Max the game fell from 25 to 8 FPS within a minute. Only for tests |
| `1` | All of them. This is what every Mac had once, and what M5 and newer chips still get |
| `2` | Only those where memory with two addresses may be involved. Whatever is not known keeps it. M3 and M4 had this for a short time |
| `3` | Only those where the same bytes are written through one address and used through the other. M1 to M4 get this, and with the next switch hardly any is left |

No barrier is left out with `2` or `3`, and none is moved. Only the request is missing where it is not needed. `0` also takes away the barriers that the others add at
the start of every pass.

**What `3` does.** `2` asks at every barrier about memory that *has* two addresses, and that is most of them. `3` notes each address before a shader, a draw or a copy gets
it, and whether it is there for reading or writing, for every 256 bytes. The request stays only where bytes were written through one address and used through the
other, and around shaders that work out addresses by themselves. To have little of that, a buffer of the game that lies across two pieces of memory now gets one address
for everything, up to 256 MB a buffer (`WINMAC_M4_VIS_ALIAS_HOME=<MB>` changes that, `0` turns it off). This can take some more memory. Every few seconds a check looks at
the addresses the shaders can see. If one was never noted, all barriers ask from then on, as with `1`, and the log says so. The log has two more lines a minute for it, `metal
barriers by use` and `metal memory with two GPU addresses`. On an M5 Pro it ran in small tests, in a computed model and for ten minutes in the game, taking turns with `2`:
379 barriers a picture asked then, a third less than the 566 with `2` (counted). **On an M4 Max it did not end the dropouts** (below).

**One address for every byte (`WINMAC_METAL_ALIAS_OWN=1`).** What was left came from the game's short-lived buffers. It shows the same memory at one place after the other for them, and each place was another
address on the chip. With this switch every place has memory of its own. The game cannot tell: what such a buffer holds is undefined once another one was there. Marks now end where a buffer ends, to 16 bytes, and
shaders that trace rays no longer count as if they worked out addresses by themselves. Then there is next to nothing left to ask for. Before, about 500 barriers a picture asked with `3` alone and about 1,000 with
`1`. With this switch it was a dozen a minute at most, nearly all of them while the game began, in 17 of 19 test drives on an M5 Pro, one of them 200 seconds through the city (counted). In the other two, some
barriers asked again after one and a half to two and a half minutes. In one of them we know why: a copy had written less than 1 KB through one address, and a program read it through the other.

With one address the numbers that one shader writes for the next arrive with an ordinary barrier: 5,920 of 5,920 were right in a small test, and with two addresses and no request at most 449. The pictures came as
fast as before. The game itself took 0.2 GB less memory, and Metal set 0.6 GB more aside for the chip (the middle of 14 drives without the switch and 24 with it, as a Series S).

**Why M1 to M4 get it:** somebody with an M4 Pro ran the game until the chip had stopped often enough to say where. In all 13 cases that could be told, it stood at a program that traces rays or at one of the few
right behind it, and in 3 of them it was surely that program. Such programs often start right behind a barrier with the request, above all where the pass is parted ahead of them, and with passes parted like that
the chip stopped far more often (the numbers stand below, with `WINMAC_M4_RAY_START`). Whether the request does it, or being the first work of a pass, nobody knows. Without the request at all, as with `0`, parts
of the picture can be wrong. Now it is right, and next to nothing asks. An M1 or M2 traces no rays here, so for them this is only a precaution. **That it ends the dropouts is not proven yet**: we have no M1 to
M4. M5 and M6 stay as they were for now, `./Start.command trial one-address` gives it to them.

**Where the suspicion came from:** on an M3 Max and on an M4 Max the graphics chip stood still for about half a second after some minutes, and macOS ended the work in
flight. Another project reported the same message on M3 and M4 chips. In some of its runs there were no more of them with this request off, but two other settings had changed along with
it, and several M4 there still dropped out 0.2 to 1.7 times a minute without it. On our M5 Pro we never had this hang, not with `1` either.

One player sent us five session logs from an M4 Max with 36 GB: 3 dropouts in 15 minutes with `2`, and 26 in 77 minutes with `1`. The game went on after 26 of
these 29. So `2` does not end them, and this is too little to say that it helps.

`3` does not end them either. An M4 Max with 40 cores had it, together with the wait of the processor (below), and lost five orders within nine seconds. A quarter of a minute
later the chip stood still for good, and the game was ended. A player with an M3 Max of 40 cores wrote that the same version ended there after two to four minutes.

**After a dropout nothing changes by itself.** Versions up to 2026-12-26-6 started the game with `0` from then on, and after a second dropout with more careful
settings for ray tracing. With `0` the game got slower and slower on that M4 Max. If such a version left its mark on your Mac, the next start removes it and says so.

**A value set by hand no longer counts.** Up to version 2026-12-28-3 `./Start.command alias 1` set this one variable, and it stayed through every update. So it went ahead of what a new
version has for your Mac: with `1` every barrier asks again, and the main part of what version 2026-12-28-3 does against the hangs was off. Logs of two players had it. The next start removes
such a value and says so. To compare, there are the trials below: `alias` sets `2` on an M3 or M4 and `1` on an M1 or M2, `one-address` sets `3` with one address for every byte (M1 to M4 have
that anyway), and `clean` sets `0` and four other switches, some of which your Mac has anyway.

The session log has a line a minute, `winmac_metal: barriers with ResourceAlias in 60 s`, with how many asked for it and how many did not. If you report a hang, please send that log.

**To help us find the place**, turn on the hang log before you play:

```bash
./Start.command hanglog on     # or off; without a word it says what holds
```

Every pass then gets a time mark at its begin and at its end. If the chip stops, `game.log` says in lines with `[winmac-hang]` which pass surely ended last and which
ones behind it have no end. This costs roughly 3 ms a frame, so it is off until someone turns it on, and the tab **This Mac** says so while it is on. That number is an
estimate: finer marks cost that much on an M5 Pro in earlier versions, these have not been measured yet. They also shift the timing a little, so a hang that stays
away while the hang log is on is not proven gone. A mark that is missing was not written, no more than that: a pass behind the ones named may have begun too, and one
with nothing but programs that memory told to run zero groups lacks the mark at its end although it is done (measured on an M5 Pro). By hand: `WINMAC_M4_PASS_PROFILE=1` and
`WINMAC_M4_PROF_LOG=0` (without the second one, sums are printed every five seconds).

**Without it the marks come on by themselves** once the chip has lost an order and the game goes on, so that the next error can say its place. They end ten minutes after
the last error. The log says both, in lines with `time mark`. `WINMAC_M4_MARKS_AFTER_ERROR=<minutes>` is another time, `0`: never.

Even without any marks the log has the last 20 orders of all queues with begin, end and what they waited for, every program of the order that failed with the number of
its calls, and how many groups of threads memory had told its programs to run (next heading), with every number that cannot be meant.

**With the hang log on, the session log also has a file about every order the chip stood in or lost** (from macOS 26 on), in `hangs/`: those of lost orders first, up to 1 MB of
each and 16 MB of all together. The launcher sets the switch below for it, with a new folder at each start. What the game handed to its programs stands there at the end of their
lines. In the session log only its length is left. All else in that folder is data of the game: it goes into no log, and the launcher deletes it when the game is over.

**Everything about one hang** goes into a folder with `WINMAC_M4_DUMP_DIR=<folder>` (unset: off), for somebody who has only one try. Every order that the chip has been at for
more than 150 ms gets a file there while the chip still stands, and so does every order that is lost: the settings, all of its programs in their order with their groups and
the barriers ahead of them, what memory said about those groups at that moment and again afterwards, the same of the last order like it that went well, the orders of
all queues in the three seconds before, and every pass with its time marks if they are on. A number that nobody can mean has `GARBAGE` behind it. Take a new folder for
each session. Beside the text lie the commands of the order (`.stream`) and the memory around those numbers (`.pages`, only if memory told the order any). Both are data
of the game, so do not post them in public. It costs the processor about 0.01 ms for each frame that the game hands over (measured without the game) and the graphics
chip nothing.

The launcher lets the game write to few places only, and a folder on the desktop is none of them. One that works: `mkdir "$(getconf DARWIN_USER_TEMP_DIR)hangs"`, and that
path as the value. If nothing can be written to the folder you name, the log says why, the files go to a new folder in that same place, and the log says which. macOS clears
that place from time to time, so copy the files soon.

Without the launcher, the variable is not set and nothing asks for it. `WINMAC_M4_VIS_ALIAS_ALT=<seconds>:<beat>` is for measuring in one run: the value for that
many seconds, then in turn with the value below it, `beat` seconds each. `tools/macos/tests/resource-alias.sh` checks `1`, `2` and `3` on this Mac without the game.

### Programs whose threads wait for each other (`WINMAC_METAL_FWD_PROGRESS`)

A few of the game's compute programs have loops in which some threads wait for others, for a lock or for a number that is still to come. From macOS 27 on, Metal can be told how
to deal with that. The original WinMac tells it for every compute program of the game, HybridMac leaves it to Metal. Both switches are only there for finding out what stops a
graphics chip, and nobody gets them. On an older macOS they do nothing, and the log says so.

| Switch | What it does |
|---|---|
| `WINMAC_METAL_FWD_PROGRESS=2` | Threads wait for each other often, so every SIMD group has to get its turn. `1`: they seldom do. That is what Metal chose by itself on an M5 Pro, for all 25 of these programs that compare and swap as well as for 60 others. The prepared shaders fit with every value |
| `WINMAC_METAL_CONTENTION_RELIEF=1` | Metal builds no pauses of its own into such loops. On an M5 Pro the result differed in 7 of those 25 programs and in none of three others. It is a second build of every compute program of the game, about 0.2 s of one core each, made when it is first used and kept beside the first. Let the game run a while before you compare |

The log has a line with `forward progress` for the first compute program of a session, and another one if a later program gets something else. It is there without the switches too, and
says what Metal chose. The original's `WINMAC_METAL_IR_YIELD` does not exist here: with Apple's converter as Setup fetches it, all 13,428 programs that we tried came out the same, byte for
byte, with it and without.

### How many groups a program has to calculate (`WINMAC_METAL_DIRECT_INDIRECT_COMPUTE`)

Many programs of the game only find out on the graphics chip how much the next one has to do. They write it down, and the next one reads it there.

| Value | When the next one reads it |
|---|---|
| `0` | From a copy of ours, which a small program made of it before. It allows 65,535 groups in each direction and about a million together; whatever asks for more is cut or left out. Costs time, because each such copy parts the pass. Nobody gets this |
| `1` | In the same pass, behind a barrier. The chip may fetch it ahead of the barrier, and then it takes what the frame before had left there. Every Mac gets this, as up to version 2026-12-26-6 |
| `2` | The pass is parted there first. [Apple's guide](https://developer.apple.com/documentation/metal/specifying-drawing-and-dispatch-arguments-indirectly) asks for this: such a number has to be there by the time the pass that uses it begins. Every Mac had this with version 2026-12-27 |
| `3` | As with `0`, copies and parted passes included, but whatever cannot be meant runs nothing instead of being cut, for draws as well, and the log says what it was (`GARBAGE`) and the most that memory asked for otherwise. It is there to find out what memory says, **not a remedy: do not try it on an M1 to M4** (see below). Nobody gets this. In five and a half minutes on an M5 Pro it found nothing to leave out |

`2` only adds waiting. On an M5 Pro it cost nothing that could be told from noise: −0.04 ± 0.09 ms of the graphics chip a picture, switched every 16 pictures over six minutes.
In a small test of ours on the same Mac `1` read all of 23,680 numbers right as well, so there `2` is a rule kept and no fault mended. A number from the frame before would
leave things out for one frame, or show them where they were.

Where the game has put no barrier ahead of such programs, they still wait for what was calculated before them, with every value. The next ones in the same row do not
wait for each other. The log says once a minute how often that was (`rows of indirect compute calls waited`). And what a program has checked before the graphics chip uses it is
written to memory that begins empty, so a call that comes too early has nothing to do. Both are only there to be turned off when you look for what stops a graphics chip:
`WINMAC_M4_ROW_WAIT=0` and `WINMAC_M4_COUNTS_CLEAR=0`.

**Why it is `1` again:** version 2026-12-27 gave every Mac `2`, which parts passes at some 120 places a frame. In four session logs of it from an M4 Max with 36 GB the
graphics chip stopped 13 times in five minutes, and four times it did not come back. In five logs of the two versions before it, from the same kind of Mac, it was 29 times in 91
minutes, and three times for good. An M1 Max stopped at its first pictures of the city, which we had not heard of before. That version changed more than this, so `2` is
**suspected, not proven**. Another project reports something alike from an M4 Max: with a copy ahead of these programs, as with `0`, five runs out of five had errors, and with `1`
none of five. It happened with `1` as well, so this can only make it rare again. An M5 is far safer, but not free of it: our M5 Pro once lost an order in the original WinMac, with `0`, and once
it stood still for good with `2`, at a moment when macOS was short of memory. An M6 stood still once with `2`, after two hours.
`3` makes the same copies as `0` ahead of all these programs and parts the pass behind them. That is the pattern with the most errors on that M4 Max, whatever else it leaves out.

### How much a draw has to do (`WINMAC_M4_MESH_OWN_COUNT`, `WINMAC_METAL_WHOLE_PRIMITIVES`)

Memory also says thousands of times a frame how much is drawn. A small program of ours looks at these numbers on the graphics chip before they are used, and cuts them.

**A mesh draw could run the number of another.** Under Metal 4 such a draw, told by memory how many groups to run, takes over the number of the mesh draw ahead of it if nothing was set
between the two. On an M5 Pro with macOS 27.2.1 a small test of ours got every such row of draws wrong, and with Metal 3 or with a value set in between none. So our library sets one
value again ahead of every mesh draw, and then the same test is right (`tools/macos/tests/mesh-count.sh`). That takes the processor 2 to 4 ns a draw (measured) and the graphics
chip nothing we could see. How often the game draws like that is not known yet: the log says it once a minute (`indirect mesh draws came right behind another mesh draw`).
`WINMAC_M4_MESH_OWN_COUNT=0` turns it off, only for finding out what stops a graphics chip.

**A draw without a whole triangle runs nothing.** One or two corners make no triangle, but a chip goes through their instances all the same: another project saw an M4 hang after 25 to 35 ms
with two corners and six million instances, while three corners and eight million were fine. Our program let two corners and 33 million instances through. Now such a draw gets zero corners and zero
instances, whether memory tells it or the game does, and so does one that is left out because a frame's work was too much. The picture stays the same, for there is nothing to see of it. On our
M5 Pro the game had no such draw in 38,548 pieces of work (counted), so **nobody knows whether this ever happens on an M1 to M4**. `WINMAC_METAL_WHOLE_PRIMITIVES=0` turns it off.

**What memory asked for** is in the log, once a minute and whenever it has doubled: `the most memory has told a draw so far`, with the corners of one draw times its instances, the groups of one mesh
draw, and the instances of a draw without a whole triangle. More than 67,108,864 corners are cut, and 4,294,967,295 means that many or more: garbage. If the chip loses a piece of work, the
log says the same for that one (`the most that memory told a draw of the whole submission`). It costs the graphics chip about 0.3 ns for each such draw (measured on an M5 Pro).
`tools/macos/tests/draw-told.sh` checks all of it.

### What a program that traces rays starts behind (`WINMAC_M4_RAY_START`, `WINMAC_M4_TRIAL`)

On an M4 Pro somebody ran the game 22 times, 12 of them with fine time marks, until the chip had stopped often enough to say where. In all 13 cases that could be told, it stood at a program that traces rays or at
one of the few right behind it. How often it happened went with where a pass begins: 1.25 times in 1,000 frames when the pass was parted ahead of many of these programs (7 in 5,604), 0.09 times when it was not (1
in 11,536), and 0.96 times when every program had a pass of its own (19 in 19,773).

A pass begins with a wait and a barrier with the option of `WINMAC_M4_VIS_ALIAS`, which has the chip write its caches back to memory. In the original WinMac such chips stop far more often with that option than
without it, but now and then without it too. That leaves two suspects: rays that start while the chip is still busy with that, and rays as the first work of a pass. M3 and M4 get `5`, which rules out both.
**That it ends the dropouts is not proven yet**: we have no M3 or M4 here. With one address for every byte hardly any such program comes behind the option any more, but on our M5 Pro 6 of 100 were still the first work of
their pass (counted), about one a frame. The tiny program costs nothing we could measure there: 29.1 ms of the graphics chip a frame with it and 29.2 without (two drives each, in turns). M1 and M2 trace no rays
with HybridMac, and an M5 or M6 gets none of it.

| `WINMAC_M4_RAY_START` | Between such a barrier and the program |
|---|---|
| `0` | Nothing more, as it always was |
| `1` | A tiny program of the bridge's own, and an ordinary barrier behind it |
| `2` | The same, but the second barrier has the option too: the program is no longer the first of its pass, but still right behind the option |
| `3` | The tiny program, then a new pass that begins without the option: the program is the first of its pass, but not behind the option |
| `4` | As `1`, with a program that takes a little longer |
| `5` | As `1`, and also where such a program would be the first of its pass behind a barrier without the option |

None of them leaves out a barrier, they only add waiting.

`WINMAC_M4_TRIAL=<seconds>:<way>,<way>,…` finds out in one run what helps. The ways take turns of so many seconds, and the log says for each how long it ran and how often the chip lost an order meanwhile, in
lines with `[winmac-trial]`. A way is one of these words, or several with `+` between them: `asis` (whatever the other switches say), `start0` to `start5` (the table above), `option` (every barrier has the option, as with `WINMAC_M4_VIS_ALIAS=1`), `nooption` (no barrier has the
option, so things may flicker or lack their shadow), `onequeue` and `oneencoder` (structures for ray tracing are built on the main queue), `nochain` (in more and smaller blocks) and `rebuild` (anew
instead of refitted). For example `10:asis,start1,start2,start3,nooption`. Every round has them in another order. The first way
stays in to the end, another one is out after three losses (`WINMAC_M4_TRIAL_OUT=<number>`, `0`: never). `tools/macos/tests/ray-start.sh` checks all this without the graphics chip.

After an order that failed, the hang log now also says in which pass the time went, even if that pass has no mark at its end: `the longest step from one mark to the next`.

### Waiting before the chip works out what is out of sight (`WINMAC_DRAIN_BEFORE`)

Twice a frame a program on the graphics chip works out which objects are out of sight. Right before it, the processor hands over everything it has got so far.

| Value | What the processor does then | Who gets it |
|---|---|---|
| with `:cut` at the end | It goes on with the frame at once | M1, M2, M5 and newer chips |
| without `:cut` | It waits until the chip has done all of that | M3 and M4 |

The wait takes nothing away and changes no shader. On an M5 Pro it costs 0.97 ± 0.12 ms from one frame to the next, about 3 %, and a drive of ten minutes with it, ray
tracing and generated frames (calculated, not shown) went without a standstill. We have no M3 or M4 to measure it on.

**Why M3 and M4 wait:** some of them drop out for half a second now and then (next heading). The original WinMac can wait at the same place (`WINMAC_WAIT_FOR_CULL=1`), and it
did in the longest sessions without a dropout that people with an M3 or M4 reported there. Other settings were different as well. So this is **a guess, not proven**, and
`./Start.command trial no-wait` turns it off.

### What a pass waits for (`WINMAC_METAL4_TBDR_OVERLAP`)

A frame is drawn in many passes, and each has two steps: first the corners of its triangles, then their pixels.

| Value | What a pass waits for | Who gets it |
|---|---|---|
| `1` | Its corners wait for what was calculated before. Where nothing more is needed, only its pixels wait for the pass ahead of it, so both work side by side for a while | M5 and newer chips |
| `0` | All of it waits for everything ahead of it | M1 to M4 |

**With `0`, everything that we hand to the chip through Metal 4 waits with every step it has, for every step of what came before:** passes that draw, programs, copies, the structures for ray tracing, and the
passes of our own that put the picture on the screen. Until now those last ones, and what programs signal when they are done, named single steps with `0`, too. `0` takes no wait away and changes no shader. The log
says `passes wait for each other with every stage`.

Three things stay as they are. Structures for ray tracing may still be built beside the rest (`WINMAC_M4_RT_NEBEN`, `WINMAC_M4_RT_QUEUE2`). MetalFX waits with its pixels only when it enlarges the
picture for the window (seen on macOS 27.2): that is Apple's code, and `WINMAC_METAL_PRESENT_FILTER=linear` does without it. And with generated frames, or with the frame rate in the picture, the
picture goes to the screen through Metal 3, which has no such switch.

**Why M1 to M4 wait with all of it:** in another project that runs games through Metal 4 (a fork of dxmt, its issues 353 and 384) an M3 stood still in each of 11 starts and an M2 Max after
about a minute, an M5 never. There, too, passes waited with one of their steps only. In a test run in which every step waited, the M2 Max went on. That a repair made from it holds in the
game, nobody has written there yet. Of 21 reports that macOS wrote about the graphics chips of people who play with HybridMac, four name the step with the corners, on an M4 Max and an M3
Pro. 15 name programs that calculate, and those this does not explain. So it is **suspected, not proven**.

**What `0` costs:** some speed. Measured on an M5 Pro with rows of passes made up for it (`tools/macos/tests/stages.sh cost`):

| | `1` | `0` |
|---|---|---|
| 24 passes that may all overlap, with `WINMAC_M4_VIS_ALIAS=1` (what M5 and newer chips get) | 4.75 ms | 4.72 ms |
| The same with `WINMAC_M4_VIS_ALIAS=3` (what M1 to M4 get) | 2.75 ms | 4.71 ms |
| 138 passes of which 3 may overlap, with `3` | 17.6 ms | 17.6 ms |

With `WINMAC_M4_VIS_ALIAS=1` the chip does not begin early anyway. The last row is like the game: there, 3 of the 138 passes of a frame may overlap (calculated from two recorded frames). `0` also turns
off `WINMAC_M4_SHADOW_OVERLAP`. That saves about 0.4 ms of the chip a frame on an M5 Pro once "Make native" has made its list; an M3 or M4 does not use one. **What `0` costs in the game, on an M1 to M4
above all, nobody has measured yet.**

An M1 in an iPad drew a picture made up for it, with 24 passes that may overlap, in 59.5 ms with `0` and in 53.7 ms with `1`, 16 runs of a minute in all. Nothing stood still with either. With 3 such
passes a frame, as in the game, that would be about 0.7 ms (calculated).

### What to try when the graphics chip drops out (`trial`)

On some Macs with an M3 or M4 the picture stands still for half a second now and then, and the game goes on. The session log counts that as a dropout. Nobody knows the
cause, and our M5 Pro does it far too rarely for us to look for it here. If yours does, or did with an earlier version, and you want to help: `trial` changes one thing and nothing else, so that you and we can
see whether it matters.

```bash
./Start.command trial no-wait    # or wait, wait-gpu, one-queue, full-waits, part-waits, mesh-passes, counts, clean, as-before, alias, one-address, tables, rules, no-wake, locks, atomic64
./Start.command trial            # says what holds, and what there is to try
./Start.command trial off        # back to what this Mac gets
```

| Name | The switch | What it does | Why this one | What it costs on an M5 Pro |
|---|---|---|---|---|
| `no-wait` | `WINMAC_DRAIN_BEFORE` with `:cut` | The processor no longer waits at the place above | If the dropouts are gone since your Mac waits there, this shows whether the wait has done it: then they come back | Nothing, it saves what `wait` costs |
| `wait` | `WINMAC_DRAIN_BEFORE` without `:cut` | The processor waits at the place above | An M3 or M4 does that anyway. For another Mac that drops out | 0.97 ± 0.12 ms from one frame to the next, about 3 % |
| `wait-gpu` | `WINMAC_DRAIN_BEFORE` with `:cut`, `WINMAC_M4_K_DRAIN_EVENT=1` | The same wait, but only for the chip: its main queue gets nothing new before it is through with what it had there. The processor goes on with the frame | If `wait` helps, this may do as well, for less. In the original project, where the chip itself did the waiting, it was not enough: an M4 Max still dropped out | 0.3 to 0.4 ms a frame, calculated from `WINMAC_M4_HANDOFF_GATE` below |
| `one-queue` | `WINMAC_M4_RT_QUEUE2=0` | The ray tracing structures are built in the same queue of the chip as the rest of the frame. Otherwise a second queue builds them, and the two wait for each other | If your Mac still drops out with the wait. Another project had hangs on an M3 Ultra with two busy queues, and none with one. We do not expect much from it: in the dropouts we have looked at, only work of the main queue was lost | 0.85 ± 0.09 ms of the chip a frame |
| `full-waits` | `WINMAC_METAL4_TBDR_OVERLAP=0` | All of a pass waits for the ones ahead of it, not only its pixels (last heading) | M1 to M4 do that anyway. For an M5 or M6 that drops out | Not measured |
| `part-waits` | `WINMAC_METAL4_TBDR_OVERLAP=1` | Many passes wait for the one ahead of them only with their pixels, as M1 to M4 did up to version 2026-12-28 | For an M1 to M4: what does the longer wait cost there, and are there more dropouts without it? | Nothing, an M5 does that anyway |
| `mesh-passes` | `WINMAC_M4_MESH_PASSES=1` | **M1 and M2 only.** Draws with mesh shaders and other draws never share a pass: where one follows the other it is parted. No wait goes away | These two chips calculate mesh shaders beside the pass, and in another project some of them stood still in passes with both kinds. A guess, see the heading for this switch in section 6 | Not measured, and not on an M5: we have no M1 or M2 |
| `counts` | `WINMAC_METAL_DIRECT_INDIRECT_COMPUTE=1` | The pass is not parted before the chip reads how many groups a program has (see above) | Every Mac does that by now, so it changes nothing. The name stays for those who still have it on | Nothing we could measure |
| `clean` | `WINMAC_M4_VIS_ALIAS=0`, `WINMAC_METAL_DIRECT_INDIRECT_COMPUTE=1`, `WINMAC_DRAIN_BEFORE` without `:cut`, `WINMAC_METAL_BUF_HEAP_MB=256`, and with ray tracing `WINMAC_M4_RT_ECKEN=1` | No barrier empties the caches of the chip any more, the processor waits at the place above, buffers lie together in larger pieces, and broken corners of ray tracing triangles are repaired before they go into a structure | On an M4 Max the original WinMac had 29 errors of the chip in 2.8 minutes with the first switch at `1`, and none in 3.2 minutes with `0` (counted by a player there). **Nobody has played with all five together yet.** Parts of the picture may show old data, see the table for `WINMAC_M4_VIS_ALIAS` above | About 1 ms from one frame to the next, for the wait |
| `as-before` | 30 of them, see below the table | The graphics chip gets its work as in version 2026-12-26-6: what came for it since is off, repairs too. **HDR, Anti-lag and AMD Redstone are off with it**, whatever the window says | An M4 Max dropped out far more often with version 2026-12-27 than before (the numbers stand above). If it is not calmer with this, the reason is not in what came with that version | Up to about 1 ms of the chip a frame, and 2 ms of processor time |
| `alias` | `WINMAC_M4_VIS_ALIAS=2` on an M3 or M4, `1` on an M1 or M2 | More barriers empty the caches of the chip, as before version 2026-12-27 | If your Mac drops out more often with it, the barriers are the reason | Nothing, an M5 does that anyway |
| `one-address` | `WINMAC_M4_VIS_ALIAS=3`, `WINMAC_METAL_ALIAS_OWN=1` | Every byte of the game has one address on the chip, and hardly any barrier has to empty its caches (see above) | M1 to M4 do that anyway. For an M5 or M6 that drops out | Nothing we could measure |
| `tables` | `WINMAC_SLOT_BULK=0`, `WINMAC_SLOT_LATE=0` | Every draw writes the tables of the shaders itself again | Writing them in one piece came with version 2026-12-27. This takes back that one thing | About 2 ms of processor time a frame |
| `rules` | `WINMAC_SHADER_STEPS_OFF` | "Make native" leaves out four steps of the optimizers: `grenze`, `licht`, `maske`, `raute` | They came with version 2026-12-27, too. This takes back only them | Up to about 1 ms of the chip a frame |
| `no-wake` | `WINMAC_M4_WAKE=0` | macOS is not made to look at the chip again when nothing has come back from it for 50 ms (section 6) | On M4 Max with version 2026-12-27, six dropouts were over after 125 to 144 ms, each 8 to 27 ms after we had asked macOS for the second time. Before that version they took 507 to 554 ms (counted in session logs). So asking changes how a dropout ends. This shows whether it also changes how often they come | Nothing, but a stop may last longer |
| `locks` | `WINMAC_HAIR_ATOMIC64=0` | Hair, leaves and fences are drawn with locks again (next heading) | If hair is missing on your Mac, or leaves and fences have holes. We have not seen that | The chip can stand still again |
| `atomic64` | `WINMAC_HAIR_ATOMIC64=1` | **M2 only.** Hair, leaves and fences are drawn with an instruction of the chip instead of locks (next heading) | M3 and newer do that anyway, and an M1 cannot. macOS 27.2 allows it on an M2 (read in it), but nobody has tried it there. If the version you have does not allow it on an M2, the answer says so. Click "Make native" once: until then the game makes these shaders while you play | Not measured, and not on an M5: we have no M2 |

**What `as-before` takes back:** `WINMAC_DRAIN_BEFORE` gets `:cut`, `WINMAC_METAL_DIRECT_INDIRECT_COMPUTE=1`, `WINMAC_METAL4_TBDR_OVERLAP=1`, `WINMAC_M4_SHADOW_OVERLAP=2`,
`WINMAC_M4_VIS_ALIAS=2` on an M3 or M4 and `1` on an M1 or M2, and on an M1 to M4 with less than 24 GB `WINMAC_METAL_ATOMIC_ROOM=0`. These are `0`: `WINMAC_HAIR_ATOMIC64`, `WINMAC_M4_HANDOFF_GATE`, `WINMAC_M4_WAKE`,
`WINMAC_M4_ROW_WAIT`, `WINMAC_M4_COUNTS_CLEAR`, `WINMAC_M4_MARKS_AFTER_ERROR`, `WINMAC_SLOT_BULK`, `WINMAC_SLOT_LATE`, `WINMAC_CONSERVATIVE_RASTER`, `WINMAC_CLOUD_MOTION`,
`WINMAC_WATER_FLOW`, `WINMAC_METALFX_FG_DISPLAYS`, `WINMAC_METALFX_FG_MARKS`, `WINMAC_METALFX_FG_PACING`, `WINMAC_M4_MESH_OWN_COUNT`, `WINMAC_METAL_WHOLE_PRIMITIVES`,
`WINMAC_METAL_ATOMIC_LAYERS`, `WINMAC_M4_LODBIAS`, `WINMAC_METAL_ALIAS_OWN`, `WINMAC_M4_RT_ECKEN`, `WINMAC_M4_RT_NIE` and
`WINMAC_M4_RAY_START`. FSR 4 goes its usual way and not the one that was fastest on your Mac (`WINMAC_FSR4_WAYS`),
and "Make native" leaves out the eight steps of the optimizers that are new since (`WINMAC_SHADER_STEPS_OFF`). HDR was off by itself then, and Anti-lag and AMD Redstone did not exist. A test
compares all of it with the starter of that version, switch for switch. Some of what is off is there to keep the chip from standing still, so **with `as-before` it may stand still more often**:
for finding out, not for playing. The sound, the log and the menus stay as they are, and so do repairs that have no switch. One repair that has a switch stays, too: 17 programs keep their bounds checks on an M5 and
later, and on an M3 or M4 with the shader speedup (`WINMAC_METAL_BOUNDS_FOR` in [macos.md](macos.md)).

It holds from the next start on, also for the app, and changes no file in this folder. A new name takes the place of the one before. If a name changes nothing on your Mac, the
answer says so. Shaders stay valid, but for `rules` and `as-before` "Make native" has to run once, and once more after `trial off`: the window says so, and so does the log as long as the shaders
are not the ones of the trial. The summary of the session log, the report and the benchmark say when something was on trial.

**How long is long enough?** That depends on how often it happened before, so play 20 minutes without `trial` first, then 20 minutes with it, in the same part of the city and
with the same settings. The line `Dropouts` in the summary of the session log has the number. Where it happened every three minutes, 10 minutes without one are still chance one
time in 20, 15 minutes one time in 100, 20 minutes one time in 400. One dropout during the trial is enough to know that this alone does not end them. The four minutes of
the benchmark show what it costs, and say nothing about dropouts.

### Hair, leaves and fences (`WINMAC_HAIR_ATOMIC64`)

Here many thin layers lie over each other, and each pixel has to keep the nearest one.

| Value | How | Who gets it |
|---|---|---|
| `0` | Programs that want to write the same pixel stand in line at a lock. On no chip before the M6 does Apple promise that such a line moves on. In 8 of 10 session logs from M4 Max some programs gave up waiting (counted), and in the original project an M3 Max stood still for 5 to 20 seconds | M1 and M2 |
| `1` | The chip keeps the nearest one with an instruction of its own, and nobody waits. In that project an M3 Max then stood still for 0.55 seconds at most. The picture is the same bit for bit | M3 and newer |

"Make native" makes these shaders once more after a change, the others stay.

**On an M2, `1` is only for a try** (`./Start.command trial atomic64`). By Apple's table an M2 has the instruction under macOS, and Apple's compiler makes a small program with it for an M2 and an M2 Pro (tried
without such a Mac), but nobody has run it on one. So the game builds that small program first. If that fails, the locks stay, and the log says why behind `WINMAC_HAIR_ATOMIC64=1 does nothing`. An M1 does not
have the instruction.

## 6. Picture and speed

| Variable | Default | Effect |
|---|---|---|
| `WINMAC_FIDELITYFX_METALFX` | `temporal` | `spatial`, `bilinear`, or `0` for the title's own upscaler |
| `WINMAC_METALFX_EXPOSURE` | `1` | The exposure MetalFX's temporal upscaler is told, 0.01 to 100. Lower keeps more of the light of small bright things in the dark, such as lit signs behind leaves, and steadier; `0.03` is worth a try at night. Costs nothing |
| `WINMAC_CLOUD_MOTION` | `1` from HybridMac's window, else off | `1`: near clouds flicker less when you fly past them. A game's motion picture holds only the turn of the camera for the sky, clouds included, so the upscaler looks for a near cloud in the wrong place and its noise comes through. Some games keep the clouds' own motion for themselves. With `1` your Mac looks for the program that does so among the game's, by what it does; nothing about the game is stored here. The upscaler and MetalFX frame generation then get that motion where a cloud hides what is behind it (AMD Redstone finds the camera by the game's own, and keeps it); the game's own picture is not touched. If no program fits, or more than one, every picture is as without the switch. The session log says once what was found, and every three minutes in how many pictures it worked. Two small passes, 0.06 ms a picture on an M5 Pro, measured outside the game; MetalFX and FSR 4, Metal 4 only. `<program>:<root parameter>:<byte offset>:<byte offset>` names the program (its hash from the session log) and the two places in its table by hand, to compare. `WINMAC_CLOUD_MOTION_BEAT=<seconds>`: in turn so long with it and so long without, for comparing in one flight; the session log says when |
| `WINMAC_M4_LODBIAS` | `1` from HybridMac's window on an M5 or later, else off | `1`: a texture is read at the finer level that the title's samplers ask for (seen in session logs: half a level, and one and a half). Up to an M4 the converted shaders add that, and the switch is not needed. For an M5 and later they are converted without it, so without the switch textures are softer there than the title wants them; with it the Metal sampler adds it. Checked outside the game on an M5 Pro, with the shaders converted as for an M5 and as for an M6 (`tools/macos/tests/sampler-bias.sh`): the same levels as up to an M4 where a pixel shader picks the level by the distance, and also in compute shaders and where a shader gives the gradients itself, which the shaders up to an M4 leave out. Finer levels take longer to read. In a small test that only reads textures, half a level made that 0 to 10 % longer and one and a half 5 to 29 %; what it costs in the game is not measured. Textures can also flicker more in motion. No shader changes. The log says for each value the title asks for who adds it |
| `WINMAC_METALFX_FG` | `0` | `1`: MetalFX frame generation. Off in this fork unless you ask for it |
| `WINMAC_HYBRID_MENU` | `1` | How the F10 menu looks. `0`: the plain text panel of earlier versions |
| `WINMAC_REDSTONE_FG` | `0` | `1`: frame generation by AMD Redstone, instead of MetalFX when both are asked for. Only with `WINMAC_REDSTONE_ROOT`, and only with `WINMAC_FSR4=412`. It makes pictures of 1920×1080, 2560×1440 and 3840×2160 out of a third of that size or more. On an M5 Pro one takes 2.0, 3.2 and 6.5 ms, and Redstone's memory is 92, 106 and 149 MB (measured without a game) |
| `WINMAC_REDSTONE_ROOT` | none | The folder that Setup makes from AMD's file (`redstone.json`, `plan.json` and what they name), as a full path. With it F10 can switch to Redstone while the title runs |
| `WINMAC_REDSTONE_MATH` | `auto` | How Redstone computes. `auto`: with the neural cores of the M5 family where macOS and the files allow it, else the way for M3 and M4, or the one for M1 and M2. `strict`: without the neural cores. `portable`: the way for M1 and M2, on every chip. Both are for comparing. The log names the way behind `AMD Redstone 1280x720 -> 1920x1080 made in the background`, with the sizes of that start |
| `WINMAC_REDSTONE_LINEAR` | `1` | Redstone reads colors between the pixels. `0`: the nearest pixel, as in AMD's Vulkan version. Costs the same |
| `WINMAC_REDSTONE_CLEAN` | off | `1`: a last step of our own for Redstone in place of AMD's, to try. Only at 1080p rendered at 1280×720; at any other size AMD's own is taken, and the log says so. It looks up with the full depth and motion what is covered or comes into view, and takes it from the picture that shows it; near the border of the screen, and where the light on it is another, AMD's network alone makes it. Thin wires and still things come out better, but at speed it leaves hard edges behind the car you follow, which AMD's own does not. For more graphics time |
| `WINMAC_WIRE_MOTION` | on | Only with `WINMAC_REDSTONE_CLEAN=1`: that step gets every pixel of the thin wires the bridge draws again at full size, so they stay whole in a made picture. `0`: off, for comparing |
| `WINMAC_METALFX_FG_CLEAN` | `1` | Motion-vector clean-up for frame generation; without that it does nothing |
| `WINMAC_METALFX_FG_PRESERVE` | `1` | The clean-up mends only the motion vectors the title left out and keeps the valid ones as they are. `0`: it spreads the nearest surface's over its edges too, which drags the road along behind a car |
| `WINMAC_METALFX_FG_GUARD` | `1` | Where the two real pictures agree and the one MetalFX made differs from both, their middle is shown. Keeps still things (signs, wires, the map) still; faint fine detail that moves can look softer in the made pictures for it. `0` shows them as MetalFX left them. Redstone's pictures do not need it |
| `WINMAC_METALFX_FG_MARKS` | on | Where the title hands its displays over as a picture of their own (a Series S does), the marks that go with the world, an arrow over a head or a button with a word beside it at a switch, are drawn half way on a made picture as well, instead of already where the next real picture has them: there they shake against what they mark. Only what stands alone, up to a quarter of the picture across and a sixth down, and moves as a whole. The map, a menu, a line that is being written, a number that counts and all that stands still are drawn as they are. Goes with `WINMAC_METALFX_FG_CLEAN`. `0`: off, for comparing |
| `WINMAC_METALFX_FG_SPACING` | on for the M5 family | Only without `WINMAC_METALFX_FG_PACING`. Below about 22 real frames a second: the real picture waits half the time between two of them behind the made one, corrected with the times at which the window showed them. Above that, and with `0`, the wait is a third of it, 14 ms at most |
| `WINMAC_METALFX_FG_PACING` | on | Every made and every real picture gets the time at which it is to show, half the time between two real ones apart, on the raster the screen really has: 8.3 ms in a window and 4.2 ms over the whole screen of a MacBook Pro. It follows the title at any frame rate and is made not to hold it up; where two pictures only just fit on the screen, it may still cost the title a few a second (worked out, not measured). Where the screen has no room for two pictures, the made one is left out: with a title that is faster than half of what the screen shows (more than 30 a second at 60 Hz), and for the two seconds or so in which macOS takes long to show anything. The line `frame generation (5 s)` in the log says how well it went. Costs about half the time between two real pictures of input delay. `0`: a made picture shows as soon as it is there, and the real one after a fixed wait, for comparing |
| `WINMAC_METALFX_FG_DISPLAYS` | `1` | The map, the icons and the text of the title are kept out of the made pictures and laid over them unchanged. `0`: they are computed along with the world, as before. If they cannot be told from the world, the bridge takes the whole picture by itself, and the log says so |
| `WINMAC_HDR` | off | `1`: HDR output with the native Metal backend. The title hears that the display shows HDR, up to 1000 nits or what the window's screen can do. Its picture comes in 10-bit PQ codes and goes to the window as linear light in 16 bits, fitted in one place to what the screen shows at that moment (ITU-R BT.2390); the interface, the counter and the notices are blended in light, with the white of macOS. Stays off with frame generation, unless `WINMAC_HDR_FG` is set, and on a screen that shows less than two and a half times its white, which is one that is not made for HDR. The log says `HDR:` and why |
| `WINMAC_HDR_FG` | off | `1`: with HDR, frame generation goes too, by MetalFX or by Redstone. Their pictures are made in 16 bits, in the title's own PQ codes, and a made picture goes to the window by the same programs and the same table as a real one. Only where the title hands its interface over as a picture of its own; where it draws it into its picture no pictures are made, and the log says so. Played for some minutes with Redstone, on one M5 Pro. With MetalFX it was only checked in saved pictures |
| `WINMAC_HDR_LOOK` | off | `1`: with HDR, dark tones and colours look as in the picture without it, and only the lights are brighter. The title draws its picture in PQ for a television. Its 8-bit picture goes to the Mac's screen as it is, by the curve of sRGB and in the screen's own colours, so there dark tones are lighter and colours stronger. The interface is laid over the picture in its own codes then, as without HDR. Also a row in the F10 menu, which changes it while the game runs. Compared with two pictures of one place, and looked at in the game for some minutes, on one M5 Pro |
| `WINMAC_HDR_HINT` | off | `1`: once, about 20 s into the first world drawn in HDR, two lines at the top of the picture say that HDR is on and where the title keeps its own settings for it. The launcher sets it until that happened on this Mac |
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
| `WINMAC_M4_HANDOFF_GATE` | `2` | Now and then the picture stood still for some four seconds while the graphics chip had nothing to do. The chip has several queues that take turns, and each time two of them were waiting for each other there. With `2` no queue waits on the chip for another one any more: what a queue gets goes there only when all it waits for is done. Each such turn takes about 0.15 ms longer, and 0.2 ms when all cores of the processor are busy (measured on an M5 Pro in a small test, not in the game). `1`: only the picture and MetalFX upscaling are held back until their frame is done. That was not enough, an M5 still stood still. `0`: all of it waits on the chip as before. If something is not done after half a second, it waits on the chip with `1` and `2` too, and the session log says so |
| `WINMAC_M4_WAKE` | `50` | Milliseconds. A second net for the same thing: if work is open and none has finished for this long, macOS is made to look at the chip again, at last with tiny tasks of its own. If the picture still lies there after 300 ms although it may begin, and the chip has done all of those tiny tasks, the game's next frame no longer waits for it. macOS does the same by itself, but only after four seconds. A few pictures can be wrong then. If the chip has not done them, it may be busy or stuck: then nothing is changed. The session log says each time what was done and how long it took. `0`: off |
| `WINMAC_WATER_FLOW` | `1` | The maps of pools and rivers go into the memory that the game's own code reads. It takes the current from them. With `0` it finds only zeros there, which it takes for a strong current, and swimmers and cars are dragged to one side |
| `WINMAC_CONSERVATIVE_RASTER` | `cells` | The game sorts its lamps into cells of the screen, 32 pixels wide, and asks for every cell a lamp touches. Apple's chips only draw the cells whose middle it covers. The others stayed dark, and which ones changed as you moved. `cells`: they are drawn as well, about 0.1 ms a frame on an M5 Pro by day, measured. At night, with more lamps, it can be more: not measured yet. `wires` does the same for thin wires and rails in the depth of the picture, `1` does both, `0` neither |
| `WINMAC_CROWD_DENSITY` | `0.5` | How much of the title's own crowd is about, 0 to 1.5 (`0.5` or `50%`). `1` is the title's own |
| `WINMAC_TRAFFIC_DENSITY` | `0.5` | The same for vehicles, on the road and parked |
| `WINMAC_DRAW_SCALE` | `0.7` | How far the world's detail is drawn, as a part of the title's own, 0.2 to 1.5. Lower is lighter, and far things appear later. `1` leaves it alone |

**Textures packed in BCPack.** Many of the title's textures are stored in Microsoft's BCPack format. WinMac unpacks them with the format's constant tables, which are built in (`crates/winmac-formats/src/bcpack-tables.bin`; in this fork the file is not part of the repository, [Setup gets it](asset-policy.md)). `WINMAC_BCPACK_TABLES=<file>` reads another copy of the tables instead (a macOS or `Z:\...` path); you should not need it.

Shader cache: the first start, and the first start after an update that changes the translator, translates every shader again: 10 minutes or more at 1 to 15 fps, with things such as water missing until their shaders are done. Quit when the counter's `Shaders N left` reaches 0 and start again. `WINMAC_METAL_CACHE=<folder>` moves the cache; `WINMAC_METAL_NO_CACHE=1` bypasses it.

### Textures that an M1 to M4 takes more strictly

An M5 forgives some mistakes with textures that the chips before it do not. There nothing is said, and something is missing in the picture.

| Variable | Default | Effect |
|---|---|---|
| `WINMAC_METAL_VIEW_KINDS` | off | `1`: counts the textures that are of another type than the program is made for, for example flat where it wants an array. An M1 in an iPad read nothing from such a one and lost what was written into it (measured); an M5 writes it all the same. The log names each such program once, and every five seconds a line `metal view kinds` has the numbers. It works on every chip, so an M5 can find what is missing on the others. For looking, not for playing: it takes a little processor time, which we have not measured |
| `WINMAC_METAL_ATOMIC_LAYERS` | on for M1 to M4 | Some programs count or set marks in textures of many layers, for fog, the light of lamps in the air and indirect light. On an M1 to M4 every mark lands in the first layer unless the texture is made for such work. We measured that on an M1 in an iPad, with a texture of 32 layers: 0 of 32,768 points were right without it and all of them with it. With this the textures are made for it. They take no more memory (asked on an M5 Pro). `0`: as before. `1`: on every chip, for a try on an M5, which does not need it. The log names each texture of this kind once, and with the switch on a small test says once how it is on your chip: `with=8 without=1` means that all 8 layers were marked with this and only one without it. An M5 Pro has 8 for both |

`WINMAC_HAIR_ATOMIC64` in section 5 is about such textures, too.

### Mesh programs in passes of their own (`WINMAC_M4_MESH_PASSES`)

The game draws most things with mesh programs and some in the older way, from vertices, and both in the same pass. An M1 or M2 has no hardware for mesh programs: Apple's
driver runs them as calculations beside the pass. In another project M1 Pro, M1 Max, M2 Pro and M2 Max stood still in passes with both kinds. With the pass parted where the two meet an M1 Pro ran 13.5 minutes
without an error, in one session (reported there). The log of an M1 Max that stood still here ends in such passes, too. Nobody knows the cause, and the mesh programs that hung there have a stage most of ours
lack, so this is a guess.

`1` parts the pass wherever the kind changes. It is off on every chip unless set, and only meant for a try on an M1 or M2 that stands still: `./Start.command trial mesh-passes`. **We do not know whether it
helps:** we have neither. The picture stays as it is, 60 test pictures on an M5 Pro were the same in every pixel, and nothing waits less than before. Each change stores the
picture and loads it again, which costs time. How much, we have not measured.

### Measured by turns

One drive of about six minutes on an M5 Pro took each of these out and put it back every 16 pictures, so both sides saw the same road. A minus is time that was saved, `±` is how
far off the number can be. Nobody has driven with them on an M1 to M4 yet.

| Variable | The launcher sets | What it does | A picture, measured |
|---|---|---|---|
| `WINMAC_SLOT_BULK`, `WINMAC_SLOT_LATE` | `1` and `close` | The tables of buffer views are written in one piece when a list closes, not by every draw. `BULK` alone gains nothing | −2.1 ± 0.9 ms of processor time, over all cores (two drives) |
| none: "Make native" | | The newer recipe for the shaders. It needs one more "Make native" after the update; until then the shaders you have go on | compute −0.75 ± 0.09 ms, drawing −0.20 ± 0.09 ms of the graphics chip |

Two more switches were measured the same way. They gained nothing, so they are not in here.

### What takes how long (`speedlog`)

Is your Mac slower than others with the same chip, or slower than you expect? The speed log says where the graphics chip spends its time, in a table that can be laid
beside the one of another Mac. We have only an M5 Pro here, so a table from an M3 or M4 helps us most.

```bash
./Start.command speedlog on             # or off; without a word it says what holds
./Start.command start --benchmark s     # as Series S, or x for Series X
./Start.command speedlog off
```

Send the log of that benchmark as usual. `gpu-times.txt` in it is the table, ready made, there is nothing to work out. A session of your own gets one too, if the
**Session log** on the tab **Performance** is switched on. It has two parts of at most 40 rows, and what is not in them stands below as a sum:

| Part | What it says |
|---|---|
| Passes | The chip works in passes, some hundred programs can run side by side in one. Each has a time mark at its begin and at its end. This is what a frame really takes. Where one compute pass ends and the next begins depends on how busy the chip is: to compare compute with another Mac, take its sum (`By kind`) and the second part. |
| Compute programs | In every 31st frame each compute program gets a pass of its own. Only this says which program it is. Nothing runs side by side there, so together they take far longer than in the game: compare a program with the same one on another Mac, not with the first part. |

Each number is the median over the four minutes. The rows are named by checksums HybridMac makes itself, and by their kind: draw, compute, ray tracing structures, copy,
upscaling. No name from the game is in it. On top stand the chip, its cores, macOS, the version, the size of the picture, the upscaler, and how much of the time of the
chip the passes cover.

It costs roughly 5 ms a frame. That is an estimate, nobody has measured it on an M3 or M4. So the frames per second of such a benchmark are too low, and the result says so:
switch it off again to play. It is never on by itself. It goes together with the hang log: both use the same time marks, and with both on they cost what the speed log costs
alone. By hand: `WINMAC_M4_PASS_PROFILE=1`, `WINMAC_M4_PROF_LOG=0` and `WINMAC_M4_PROF_TABLE=31` (every how many frames one is measured program by program, `1`: none). Without the
last one nothing is added up.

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
for that launch. Omit it to use the saved setting. The starter of HybridMac always gives it, so its choice holds at every start.
Launching leaves the file unchanged, and you can still change the option in F10 while you play.

A value the option does not take is reported in the log and ignored. Keys from older versions are left in the file and not used,
such as `frame_generation_cleanup`: it is on without a setting now, and only its switch in section 6 turns it off, for comparing.

---

## 8. When something is wrong

| Symptom | Try |
|---|---|
| Input stops right after an update, or the mouse does nothing | Build the Metal bridge again (`sh tools/macos/metal-bridge.sh target/metal <mingw compiler>`). A bridge older than the program reads the wrong fields |
| A crash some seconds into the start after an update | The same: rebuild the bridge |
| Skin or other surfaces in one flat colour, `BCPack requests fail` in the log | The BCPack tables did not load: unset `WINMAC_BCPACK_TABLES`, or check the file it names (section 6) |
| Very slow first minutes | Shaders are being translated; watch the counter's `Shaders N left` |
| Black window | `WINMAC_METAL_RETINA=0` |
| On an M3 or M4 the picture stops for half a second and the game ends or goes black, `Metal 4 frame failed` in the log | Mostly the game goes on by itself. If it happens often, please send us the session log. From the second time on it says where the chip was; with `./Start.command hanglog on` it does the first time too. More, and what you can try: section 5 |
| Runs slow down after hours of play | App Nap or the wire limit: see [SLOW-RUNS.md](SLOW-RUNS.md) |
| A pad is not seen | [macos.md](macos.md), game controllers |

More switches, and the problems they solve: [macos.md](macos.md).
