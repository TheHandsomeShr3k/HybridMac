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

### One switch for one start of HybridMac (`--set`)

HybridMac's launcher makes the game's switches anew for every start, so a variable in front of `./Start.command` does nothing. To try a single one, name it with `--set`:

```bash
./Start.command start --set WINMAC_METAL_RT_TLAS_UNCHANGED_DIAG=1
```

This one only counts how much of the ray tracing structures stays the same from frame to frame, and writes that into the log (with ray tracing on). `--set` goes with `start`, `check` and `show`, and can be
there more than once. It holds for that one start and is not kept. The session log and the message made from it name what you set ("By hand"), so I can see it. It is refused, with the reason, for a
name the version in use does not know, for the hang protection, for what your settings decide (the output size, the frame rate, frame generation), for files and folders, and for anything that may change
how shaders are made, because the prepared ones would not fit then. It does not go with the benchmark. Some switches decide what the graphics chip waits for, and a wrong value there can hang it: use the
ones I named to you, or that are explained on this page.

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

The menu looks like HybridMac's window, light or dark as that is (`WINMAC_MENU_LOOK`), else as macOS is, and is as large as the picture allows, from a small window to 4K. The Metal bridge draws it once for each change, over every picture shown and over the made ones of frame generation too, in SDR and in HDR. If it cannot, the plain text panel of earlier versions stands in. `WINMAC_HYBRID_MENU=0` always shows that one.

Each change takes effect at once and is written at once to `settings.ini`. `default` leaves what the launcher sets. The menu holds WinMac's own options only; the title's own settings stay the title's.

### Picture page

| Option | Values | Notes |
|---|---|---|
| Upscaler (MetalFX) | temporal, spatial, bilinear | What stands in for the title's FidelityFX upscaler; temporal is the sharpest |
| Frame generation | off, metalfx, redstone | By Apple MetalFX (macOS 26 or newer) or AMD Redstone. Shows one made picture between every two real ones, at even gaps; fast pans show streaks at the edges |
| Window scaling | nearest, linear, metalfx | How a picture smaller than the window is scaled to it. A larger one is averaged down, except with frame generation |
| Frame-rate counter | off, on | The counter at the top: fps, frame time, CPU, memory, shader progress. With frame generation the fps stay the real ones, and `total` next to them counts the pictures made in addition as well |

What frame generation costs: it makes motion look smoother, not the game faster. The author of the original measured
about 2.4 ms of GPU time for each real frame on a 24 GB M5 Pro standing in the city at 1920×1080 (WinMac v0.1.15); with
the GPU already busy the whole time the real frame rate went from 29.8 to about 28. With this fork, on such a Mac too,
the same road driven twice in one session (Series X, FSR 4, 25 December 2026) gave 27.3 real frames per second without
it and 25.1 with it, 49 pictures per second on the screen; a picture took 2.9 ms of GPU time to put out instead of 0.6.
Steady driving looked clean, very fast pans tore thin things and signs apart. A real picture is also shown about half a
frame later, which you can feel as input delay. It works with FSR 4 and with MetalFX temporal, and only while the title
hands the upscaler depth and motion: not in menus, and not where the title uses its own upscaler. When it is on and
makes no picture, the log says why once, in a line starting `winmac_metal: frame generation makes no frame:`. Where AMD
Redstone was chosen and cannot make a picture of this size, MetalFX makes them instead, if the Mac has it. The menu says
so, and the log says why, in a line starting `winmac_metal: frame generation by MetalFX in place of AMD Redstone:`.

### Controls page

| Option | Values | Notes |
|---|---|---|
| Mouse look speed | 0.5x to 3x | Camera speed for the mouse and trackpad |
| Up and down | 0.5x to 2x | How much of that speed counts up and down |
| While aiming | 0.25x to 1.5x | How much of it counts while you aim on foot |
| Control scheme in the game | classic | Set it when the title's own control scheme is "Classic", so that the keys keep their actions. `default` is for the title's "Default" |

Below them the page lists the keys for a pad's buttons, because the title's own hints only show the buttons. Keys of one's own (`WINMAC_KEY_BINDINGS`) stand there as they are now.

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

`WINMAC_RENDER_AT=<width>x<height>` sets the size the title renders at before upscaling, as a Series X with `WINMAC_SERIES_X_TEMPORAL=1` and a title profile (`WINMAC_TITLE_PROFILE`) that has `[series_x_temporal]`, and as a Series S (`WINMAC_CONSOLE=series-s`) without either: that one picks this upscaler by itself. `WINMAC_OUTPUT` has to be 1920x1080, 2560x1440 or 3840x2160. The size is one of 960x544, 992x560, 1120x624, 1280x720, 1472x828, 1664x936, 1920x1080 and 2560x1440, never larger than the output, and the output has to be less than three times as wide and as high: so the first four do not go with 3840x2160. HybridMac's window offers them with 4K all the same. It asks for `WINMAC_OUTPUT=2560x1440` then, and the picture is scaled to the window from there, like every one that is smaller than the window. The first three have 57, 60 and 76 % of the pixels of 1280x720. 2560x1440 is the largest the title has itself; told to render at 3840x2160 it ended itself while it loaded. A size that does not fit is left out, and the title keeps the one it would have had. How far MetalFX goes is up to the chip: an M5 Pro takes 960x544 to 2560x1440 (measured), and in the logs we have no M1 to M4 was asked for more than one and a half times a side. One that does not take a size says so in the log, once (`MetalFX temporal scaler refused`). FSR 4 does not run then either, the picture is scaled without depth and motion, and the starter says after the game which size to change. Without the variable nothing changes. In the window it is **Rendered at**. The trial of a picture in 16:10 or 21:9 has outputs and sizes of its own: see "Another shape than 16:9" in [macos.md](macos.md).

```bash
WINMAC_CONSOLE=series-x WINMAC_SERIES_X_TEMPORAL=1 WINMAC_UPSCALER_MODE=quality WINMAC_OUTPUT=3840x2160 WINMAC_RENDER_AT=1920x1080 \
    WINMAC_TITLE_PROFILE=/path/to/title.toml tools/macos/repro-native.sh "/path/to/<title executable>.exe"
```

Only some of the pairs the window offers were tried, each for about a minute, with the character standing still. `tools/starter/kern/optionen.py` (`PROBEN`) lists those that ran, with their frame rate.

The smaller three are for a Mac whose graphics chip sets the pace. The title asks for finer textures with a smaller picture (`WINMAC_SECOND_LODBIAS`): for 960x544 by two levels behind 1920x1080 and by 2.4 behind 2560x1440 (calculated). The field for it in a sampler of the console's ends at two. Here it goes to three, which is enough for a picture made three times as large a side. With that 3840x2160 out of 1472x828 and out of 1664x936 gets the 2.4 and 2.2 levels it asks for as well, where it got two before (calculated): a little sharper, and a little more to read for the chip. Generated frames, AMD's and Apple's, take them like every other size. Their sides are on the title's grid of 16 pixels, within a hundredth of 16:9. No height is a multiple of 64: at two such sizes, 1536x960 and 1332x832, the original's Series X showed black skin and coloured water, for no known reason, so 1024x576 is left out. They need no other shaders and no more memory. As a Series S with an older version the title ran at 1120x624 on 21 and 22 December 2026 on an M5 Pro, and the picture was right. With this version none of the three has run yet.

### Frame rate (`WINMAC_FRAME_HZ`)

The title asks for a frame every 33.3 ms. `WINMAC_FRAME_HZ=40`, `60` or `max` lets frames come sooner in the loaded world. Menus and loading screens keep the title's interval, and with `WINMAC_WRAP_COLD_REAP=1`, which `Start.command` sets, so does the world until that clearing up is over, at the latest with the 3600th frame after the start. It is a limit and makes nothing faster. The log says `frame interval raised` when it begins (`WINMAC_LOG` with `winmac_gpu::frame=info`). Without the variable the title's interval stays. In the window it is **Frame rate**. The title keeps a shortest time step of 1/30 s. As long as the limit is up, that step is 1/120 s, otherwise the title's own clock would run too fast above 30 frames per second (`the title's least step` in the log). In a run without a limit that clock kept its pace. Driving above 30 has not been tried.

`WINMAC_FRAME_HZ_SHOWN=<n>` is a second limit, for the real and the made pictures of frame generation together. The frame multiplier (`WINMAC_FG_PICTURES`) sets how many of them are real: at 2× one is made between every two real ones, so the title draws half (80 holds it to 40 real); at 3× it draws a third (60 holds it to 20 real) and at 4× a quarter (`n` divided by the multiplier). It counts only while frame generation is on, also when the F10 menu turns it on, and only with the world on the screen: menus and loading get no pictures in between and keep their rate. It only holds back: what `WINMAC_FRAME_HZ` or the title itself allows still counts. Below the multiplier times 30 the title draws fewer than its own 30 (2× below 60, 3× below 90). At 30 real the title takes 15 steps a second, and 1/15 s is its longest one: with fewer real pictures than that its clock falls behind. The log says `real and made pictures together have a limit` once it counts. In the window it is **Limit with frame generation**. Not tried in the game yet.

### How far the game's clock goes with a frame (`WINMAC_TIME_STEP_MAX`)

The title moves its own clock on by the time since the last frame, but by 1/15 s at the most. Below 15 real frames per second the whole world is therefore slower than the clock on the wall, while the sound goes on as usual: in a session log of a player, 71 % of real time at about 11 frames per second. Generated frames do not count.

`WINMAC_TIME_STEP_MAX=0.1` lets a step be 0.1 s long, so the clock keeps up down to 10 frames per second. HybridMac's window sets it on every Mac. The original WinMac's `play-main-mac.sh` sets `0.25`. The title's own data has to hold the number, and 0.1 is the smallest one longer than 1/15; others are 0.125, 0.2, 0.25 and up to 2. Empty is the title's own step, and so it is with `trial as-before`. No shader changes.

| Held at about 10 frames per second, M5 Pro | Clock of the title against real time |
|---|---|
| The title's own step | 69 % at the most (calculated) |
| `0.1`, on foot | 99.3 % (measured, two minutes) |
| `0.1`, in a car | 99.6 % (measured, two minutes) |

The title then works out longer steps than on a console: movement, traffic and scripts too. On foot, getting into a car, steering and running into a wall, the pictures looked as usual; shooting and missions were not tried. At 15 frames per second and more it only counts for a single frame that takes longer than 1/15 s.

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
| `WINMAC_KEY_BINDINGS` | | The path of a text file with keys of one's own for the PC layout, a line for each action that is not as it comes: `foot.jump=Mouse4,Space`, with nothing behind the `=` for no key. The actions are `ACTIONS` in `crates/winmac-hle/src/modules/gameinput_bindings.rs`, the names of the keys are those of the places on a US keyboard ([macos.md](macos.md)). HybridMac's window writes the file. It may change while the game runs and is looked at once a second; without it, or with an empty one, the keys are as they come. A file over 64 KB or one that is no text counts as none, and what in it has no meaning is left out, with a line in the log |
| `WINMAC_SEAT` | on | The driving keys go on and off by themselves at the wheel (macos.md). It needs `[seat]` in a title profile (Setup's title notes have it). `0`: only G switches them |
| `WINMAC_PROMPTS` | | `playstation`, `nintendo` or `keyboard`: the game's own hints show those instead of its Xbox buttons, always as the button or the key that counts now. It needs `[prompts]` in a title profile (Setup's title notes have it). With keys, each button has one of the PC layout that presses it on foot and with the driving keys, with the letter of this Mac's keyboard; a button without such a key keeps the game's symbol. The starter sets it (**Button symbols**) |
| `WINMAC_PROMPTS_FOLLOW` | off | `1`: the hints show the signs of what was used last, a controller of any kind or the keyboard. `WINMAC_PROMPTS` is then what they show until something is used. The starter sets it for **Button symbols**, Automatic, if the title notes have `[prompts_live]`: without it the symbols on the screen would keep the signs of what was used last when the game loaded them |
| `WINMAC_PROMPTS_LIVE` | | Whether symbols that are on the screen change too. Without it they do with `WINMAC_PROMPTS_FOLLOW`, and for whoever has put a button or a key somewhere else before the game loaded them. `1`: for everybody, so a first change in a running game is seen at once as well. `0`: never, only what the game loads from then on is right. It needs `[prompts_live]` in the title profile. The starter sets `1` for every **Button symbols** but Automatic |
| `WINMAC_PROMPTS_TURN` | | A number of seconds: the hints go through the signs of Xbox, PlayStation, Nintendo and the keyboard, each for so long. To look at them only |
| `WINMAC_PROMPTS_DUMP` | | A folder: the interface's movies the game loads are written there, with a list, the new copies of the symbols, what the symbols on the screen ask and are told (`answers.tsv`), and how many questions they ask in every ten seconds (`questions.tsv`: it must not grow while the same is on the screen). For a diagnosis only; they are the game's and stay on this Mac |
| `WINMAC_MOUSE_PAD` | on | `0` turns mouse look and the mouse buttons off (gas and brake are then only on O and U) and leaves the pointer alone. `pointer`: they are off too, but a click into the game still hides the pointer, and F8 gives it back. HybridMac's window sets that with **Mouse beside the controller** off |
| `WINMAC_MOUSE_SENS`, `WINMAC_MOUSE_DEADZONE` | | Mouse look speed and dead zone |
| `WINMAC_MOUSE_CURVE` | on | The way of the mouse is the angle of the camera, however fast the hand moves: about a tenth of a degree for each point at 1x ([macos.md](macos.md)). `0`: the stick goes by the mouse's speed as before, and so it does with a `WINMAC_MOUSE_DEADZONE` of your own, for there is none here. While you aim with a weapon the camera is near and has another curve; it is known by the field of view that the game tells its upscaler |
| `WINMAC_MOUSE_UPDOWN` | `1` | How much of the mouse look's speed counts up and down, `0.5` to `2`. F10 has it as **Up and down**. Not with `WINMAC_MOUSE_CURVE=0` |
| `WINMAC_MOUSE_AIM` | `1` | How much of it counts while you aim on foot, that is while the left trigger is held and you neither sit at the wheel nor fly, `0.25` to `1.5`. The picture is nearer then, and at `1` a point of the mouse is the same way over it as without aiming, as long as it is no more than twice as near. F10 has it as **While aiming**. Not with `WINMAC_MOUSE_CURVE=0` |
| `WINMAC_STEER_RAMP` | on | A / D steering ramps to full lock in about 110 ms; `0` is instant |
| `WINMAC_MAP_MOUSE` | on where the title's notes say when the map is open | On the game's map the mouse moves the crosshair, a left click sets a destination, and the wheel zooms with the triggers. `1`: also without such notes, then the draws of the frames after V, M, Esc or P tell of the map. `stick` is `1` with the right stick for the zoom, which the game does not understand (measured). `0`: the mouse is the right stick there too, as before. Only with the PC layout |
| `WINMAC_STICK_DEADZONE` | `0.15` | A pad's stick dead zone |
| `WINMAC_PAD_RUMBLE` | `0` | `1` turns pad rumble on |
| `WINMAC_ONE_PAD` | `leaves` | The game sees one pad, driven by the controllers, the keyboard and the mouse. It goes while the controller you play with is gone, so that the game can pause; with `1` it never goes. `0` gives each its own |
| `WINMAC_NATIVE_PADS` | `any` with Controller | WinMac reads every controller that macOS knows directly, a DualSense first. Not set: a DualSense alone. Only with `WINMAC_CONTROLLER=dualsense` |
| `WINMAC_DUALSENSE_TRIGGERS` | on | L2 and R2 of a DualSense do what the game wants of them, and nothing the rest of the time (macos.md). It needs `[pad_effects]` in a title profile (Setup's title notes have it). `0`: never. How strong they are is in the controller's settings |
| `WINMAC_TRIGGER_TRACE` | off | `1` writes into the log what the game wants of the triggers and what the controller is told, also without a DualSense. For a diagnosis |
| `WINMAC_PAD_RESCUE` | `1` with Controller (backup) | When macOS has a controller that Wine's XInput has not had for 3 s, WinMac reads it itself until XInput has one again |
| `WINMAC_PAD_SETTINGS` | set with a controller | The path of a text file with settings of one's own for each kind of controller ([macos.md](macos.md#game-controllers)), a line for each thing that is not as it comes: `dualsense.both.R1=RT`, `xbox.vibration=60`. HybridMac's starter writes it (`./Start.command controller`). It may change while the game runs and is looked at once a second; without it, or with an empty one, every controller is as it comes. A file over 64 KB or one that is no text counts as none, and what in it has no meaning is left out, with a line in the log |
| `WINMAC_PAD_STICKS` | on | A stick that macOS makes the D-pad (System Settings, Game Controllers) stays a stick for the game. `0`: it is what macOS makes of it. Only where WinMac reads the controller itself |
| `WINMAC_PAD_ECHO` | on | An arrow key that goes down while a controller's left stick points the same way is that stick a second time, made by another app (often Steam), and does not count. With a controller connected a new arrow key counts 24 ms later, without one nothing changes. While WinMac reads the controller itself, no key and no motion or click of the mouse counts that Steam makes. `0`: all of them count, as before |

Left click is the right trigger and right click the left trigger, each a full press.

---

## 5. Memory

| Mac | What to do |
|---|---|
| 16 GB | `WINMAC_SET=16gb` (reads `tools/macos/sets/16gb.txt`: textures given up earlier, shader containers kept on disk) |
| 24 GB | Nothing; the launcher sets a Metal budget of 45 % of memory and logs memory every 5 s |
| 32 GB | Nothing; as 24 GB |
| 48 GB and more | Nothing. If runs slow down partway, see [SLOW-RUNS.md](SLOW-RUNS.md) for the wire limit |

HybridMac's window goes by the memory as well. One of its switches says how many textures stay in memory after nothing shows them any more, for the moment you come back:

| Memory | Switch | Textures kept |
|---|---|---|
| under 20 GB | `WINMAC_KEPT_MIPS_MB=320` | 320 MB, a fixed limit |
| 20 to 47 GB | `WINMAC_KEPT_MIPS_AUTO_MB=1024` | 1 GB |
| 48 GB and more | `WINMAC_KEPT_MIPS_AUTO_MB=1536` | 1.5 GB |

With `AUTO` the store gives way in steps down to 128 MB when the graphics chip's memory gets full. On an M3 Max with 64 GB 138,000 textures were loaded once more within 25 minutes
because 1 GB was full; 56,000 of them would still have been there with 1.5 GB. Those are counted, how many frames it brings nobody has measured. The line `kept mip textures` in
`game.log` counts it again once a minute. More than `2048` does nothing.

If memory is tight or textures turn to coloured noise:

| Variable | Effect |
|---|---|
| `WINMAC_METAL_TEX_MIP_DROP=0..3` | Leaves out the finest levels of large textures (saves memory, less sharp). Default 0 |
| `WINMAC_METAL_BUDGET_GB=<n>` | Above this the device gives empty heaps back at once |
| `WINMAC_METAL_GOVERNOR=1` | Frees unused textures when the device nears its working set |
| `WINMAC_METAL_TIGHT=1` | Off unless set; launcher and starter: `1`. From 96 % of what macOS allows the graphics chip on (11.8 of 16 GB), what can be done without goes, until it is below 95 % for 20 seconds: half of the textures kept above, and memory of uploads and commands at rest. From 97.5 % on three quarters of the kept textures go. macOS refuses no memory past its limit. It drops work of the chip instead ("out of memory"), and what that was to draw stays black. After such an error seven eighths of the kept textures go for two minutes. Nothing waits for less. In 58 sessions of players only Macs with 16 GB came past 96 %; the most with 18 GB was 74 % (one session of three minutes), with 24 GB 82 %, with 36 GB 61 %. A line `WINMAC_METAL_TIGHT: the graphics memory was ... and is ...` in `game.log` says each change. Little of what goes is free for other programs at once. The next textures take its place, so the memory stops growing: in a run on an M5 Pro with a limit of 9.9 GB (row below) the memory for textures had grown by 390 MB in 40 seconds before that, and no more in the two minutes after. What it brings on a Mac with 16 GB I have not measured |
| `WINMAC_METAL_TIGHT_GB=<n>` | For a test of the row above: it goes by a limit of so many GB, if that is less than macOS' |
| `WINMAC_METAL_VIEW_AGE=<seconds>` | Off unless set; launcher and starter: `20`. A shader reads a buffer with a format through a small Metal object, a view, and each new place and length needs one of its own. All of them stood until the game gave the buffer back, and its ring buffers stand for the whole session: on an M5 Pro 4,096 new ones came in 27 seconds and none went. Each takes about 1.4 KB of the Mac's memory (not the graphics chip's), so some 12 MB more were gone each minute. Now a view goes once no descriptor heap names it, nobody has asked for it for so many seconds, and the graphics chip is through with everything handed over by then. It is looked for in the heaps once more before that. If one names it all the same, the log says so, and from then on every view stays. Less than 10 counts as 10. `0`: all of them stay, as up to version 2026-12-29. Once a minute `game.log` has a line `metal buffer views`: how many stand, how many were made and let go, how long the longest look at the heaps took, and the longest it held a lock others may need. The rest of a look, a hundred ms and more on a busy Mac, holds nothing up. I have not measured a long session with it yet |
| `WINMAC_METAL_IR_MAPPED=0` | On unless set to `0`. Every converted shader is a small file in the shader cache, and Metal reads it there. macOS can drop such memory at any time and read the file again. `0` gives Metal a copy of each instead, which is the game's own memory, as before. How much that is in a session nobody has measured yet: compare `fp_gib` in the lines `Store::kept ceiling` of `game.log` at the same place and time, once with and once without. A line `converted shaders are used in their files` says once a minute how many Metal still has. If it always says about 0, Metal makes a copy of its own and this saves nothing |
| `WINMAC_METAL_ATOMIC_ROOM=1` | Off unless set; the starter sets it on M1 to M4 with 24 to 32 GB of memory, and `whole` with 16 or 18 GB. Empty memory behind every texture of 8 or 16 bits a pixel that shaders write. Shaders do atomic operations on some of them, which exist for 32 bits only. On an M4 such writes were seen to go past the end of the texture, into whatever lies there, as if it had 32 bits a pixel, and an M1 in an iPad did the same in our test (it changed 12,288 bytes behind a texture of 8 bits and 8,192 behind one of 16); with this they end in the empty memory. The picture, the formats and the shaders stay as they are. It took 364 MB on an M1 Max with Series S (read in its log). That is a lot for a Mac with 16 or 18 GB, but without it such a write would hit memory that something else uses. So with `whole` only the textures of whole numbers get it, the only ones such operations can be meant for: in two minutes through the city 49 of 192, with 81 MB behind them instead of 428 (counted on an M5 Pro, as a Series S). Should the game write another one that way, all get it from then on, and the log says so. `2` does the same for the writable copies of depth textures and takes about twice as much; the starter takes it with more than 32 GB. The log's lines `metal atomic room` name the number of textures and the memory it takes. An M5 wrote nothing past the end in our test and does not need it |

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
| `WINMAC_M4_RAY_START` | not set | `6` | not set | Whether a tiny program of ours goes ahead of one that traces rays, where rays would be the first work of a pass or come right behind a barrier that empties the caches, and whether other work may go ahead of the rays in the same pass (below) |
| `WINMAC_M4_RAY_START_AFTER_ERROR` | not set | `8` | not set | The same from the moment on that the chip has lost an order, until the game is started again: nothing very short runs right ahead of rays any more (below) |
| `WINMAC_METAL_FWD_PROGRESS` | not set | `2` | not set | Whether Metal is told that the threads of the game's compute programs often wait for each other (below) |
| `WINMAC_DRAIN_BEFORE` | `4fb41636:cut` | `4fb41636` | `4fb41636:cut` | Whether the processor waits for the chip each time before it works out what is out of sight (below) |
| `WINMAC_METAL4_TBDR_OVERLAP` | `0` | `0` | `1` | What a pass that draws waits for: with all it does, or often only with its pixels (below) |
| `WINMAC_M4_SHADOW_OVERLAP` | `2` | `2` | `2` | Whether the programs that pick what to draw next wait only for the corners of the pass ahead of them: behind shadow maps with `1`, behind others too with `2`. It does something only with a `1` in the row above, and with a list of passes where this is safe, which "Make native" makes |
| `WINMAC_HAIR_ATOMIC64` | not set | `1` | `1` | Whether hair, leaves and fences are drawn with an instruction of the chip instead of locks |
| `WINMAC_HAIR_ORDER` | `1` | not set | not set | Whether the chip draws their layers one after the other where it has no such instruction, instead of locks |
| `WINMAC_M4_HANDOFF_GATE` | `2` | `2` | `2` | Whether the queues of the chip wait there for each other, or get their work only when what it waits for is done (section 6) |
| `WINMAC_M4_TURNS` | not set | `2` | not set | Whether the work with ray tracing programs goes to the main queue only when what comes before it is done (section 6) |
| `WINMAC_M4_FSR4_BLAME` | not set | `1` | not set | Whether a piece of work that the chip lost counts against FSR 4 only where FSR 4 can be the reason (section 6) |
| `WINMAC_ANISOTROPY` | `4` | `8` | `16` | How many samples a texture is read with at least where you see it at a low angle, such as the road ahead (section 6). What it costs is not measured yet, so older chips get less. **Texture filter** in the window sets another number |
| `WINMAC_METAL_TARGET_EVICT` | `count` | `count` | `1` | Whether pictures the game drew into leave the graphics memory once the game has given back the memory they lay in and nothing shows them any more. `count`: all of them stay, as up to version 2026-12-29, and the session log says once a minute how many could go (`metal targets: ...`). `1`: they go, so the game needs less memory the longer you play. Should one go too early, the chip would read memory that is gone, and drop out. On an M1 to M4 some of them lie alone in a piece of memory of their own that goes with them (`WINMAC_METAL_ATOMIC_ROOM`). An M5 has none of those, so playing on one says nothing about them, and these chips only count for now, however full the graphics memory is. `0` does neither |
| `WINMAC_METALFX_DIRECT` | `1` | `1` | `1` | An M1 gets `0`. Whether MetalFX works inside each frame, as FSR 4 does, or beside it, as work of its own (section 6). Beside it the graphics chip stands still before and after: about 2.5 ms a frame on an M5 Pro (measured). The A17 Pro of an iPhone, which has graphics cores of the same kind as an M3 and M4, saved 2.0 to 2.5 ms (measured outside the game), so these work inside, too. The M2 of an iPad drew the same pictures to the last byte, too, and each took 1.2 ms less (measured outside the game). In the game an M2 Max went from 16.3 to 16.8 frames a second with it, without an error (measured by a player). Nobody has tried an M1 yet, so there it stays as up to version 2026-12-29, and the switch **Experimental faster MetalFX** on the tab **Picture** turns it on. An M5 with 20 GPU cores or more mostly gets another kind of MetalFX from macOS, and that one works beside the frame, too. With FSR 4 none of this changes anything |
| `WINMAC_WIRE_AA` | `9x1` | `5x4` | `3x8` | In how many places of a pixel a power line is looked for that is drawn again (section 6): nine, or five times four, or three times eight. The M2 of an iPad and the A17 Pro of an iPhone, which has graphics cores of the same kind as an M3 and M4, have no eight, only four (measured). With `5x4` an M1 Max and an M2 Max lost every order with power lines in it (section 6) |
| `WINMAC_M4_GRID_LAYERS` | `16` | `16` | `16` | Whether all cores of the chip work out which lamp lights which part of the picture, or only two (section 6). What comes out is the same to the last bit on an M5 Pro, on the M2 of an iPad and on the A17 Pro of an iPhone, which has graphics cores of the same kind as an M3 and M4 (measured outside the game). I have not seen it on an M1 |

An M1 or M2 with less than 24 GB of memory gets `WINMAC_M4_VIS_ALIAS` and `WINMAC_METAL_ALIAS_OWN` as an M5 does (next heading), and every M1 gets `WINMAC_METALFX_DIRECT=0`. A chip that HybridMac does not know gets what an M5 gets, but the locks for hair and the game's own texture filter. Shaders that are ready stay valid with every value, except that "Make native" makes those for hair once more
when `WINMAC_HAIR_ATOMIC64` or `WINMAC_HAIR_ORDER` changes.

### Memory with two addresses (`WINMAC_M4_VIS_ALIAS`)

Some of the game's memory has two addresses on the graphics chip. What is written through one address must be read the same through the other. Metal does
that when a barrier asks for it (`MTL4VisibilityOptionResourceAlias`), and then the chip empties its caches at that barrier.

| Value | Which barriers ask for it |
|---|---|
| `0` | None. Parts of the picture, above all with ray tracing, may use old data, and on an M4 Max the game fell from 25 to 8 FPS within a minute. Only for tests |
| `1` | All of them. This is what every Mac had once, and what M5 and newer chips still get |
| `2` | Only those where memory with two addresses may be involved. Whatever is not known keeps it. M3 and M4 had this for a short time |
| `3` | Only those where the same bytes are written through one address and used through the other. M1 to M4 get this (an M1 or M2 from 24 GB on), and with the next switch hardly any is left |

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

**Why the barriers asked again after a while.** In the logs of players there were none for 1 to 28 minutes, then suddenly 30 to 77 a picture on average in 25 of 30 of them (counted), and that stayed. The game's streamed memory lies in steps of
32 MB, each with one address. To unpack the indices of a mesh for ray tracing, the program was given all of them and 260 bytes to spare. Where a mesh was the last thing in its step, these spare bytes lay in the next
one, and both steps got a second address for them, 64 MB in all, while shaders still had the first. The spare bytes now end with the step, unless something of the game's really lies across that edge. Of 289 places named
in the logs, 154 came from this (counted). **The rest did not**: there the game puts a new buffer where an older one was, and a descriptor heap may still have the old address. In 13 of 25 sessions that came first, mostly within five
minutes. A few hundred bytes of it are enough for nearly as many barriers. So every 15 seconds, while there are any, a thread now looks through the heaps for such addresses, 64 MB of them at a time: one that no slot has any more
no longer counts, until a slot gets it again. Where a slot keeps the old address, the barriers go on asking; how much that is, nobody has measured yet, and the line `metal memory with two GPU addresses` now says it
(`that clash are in a slot still`).

With one address the numbers that one shader writes for the next arrive with an ordinary barrier: 5,920 of 5,920 were right in a small test, and with two addresses and no request at most 449. The pictures came as
fast as before. The game itself took 0.2 GB less memory, and Metal set 0.6 GB more aside for the chip (the middle of 14 drives without the switch and 24 with it, as a Series S).

**An M1 or M2 with less than 24 GB does not get it** and has `WINMAC_M4_VIS_ALIAS=1` again, as up to version 2026-12-28-2. With all that an M4 gets, the room behind small textures included, 0.5 GB more had to
lie ready for the chip on an M5 Pro, the game used about 0.2 GB more in all, and for a moment while it loaded 14.4 GB were set aside instead of 11.9 (measured, one drive each, as a Series S). An M4 with 16 GB lets
the chip have 11.8. An M1 or M2 traces no rays here, so for these it was only a precaution (below).

**Why M1 to M4 get it:** somebody with an M4 Pro ran the game until the chip had stopped often enough to say where. In all 13 cases that could be told, it stood at a program that traces rays or at one of the few
right behind it, and in 3 of them it was surely that program. Such programs often start right behind a barrier with the request, above all where the pass is parted ahead of them, and with passes parted like that
the chip stopped far more often (the numbers stand below, with `WINMAC_M4_RAY_START`). Whether the request does it, or being the first work of a pass, nobody knows. Without the request at all, as with `0`, parts
of the picture can be wrong. Now it is right, and next to nothing asks. An M1 or M2 traces no rays here, so for them (from 24 GB on) this is only a precaution. **That it ends the dropouts is not proven yet**: we have no M1 to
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
that anyway, but for an M1 or M2 with less than 24 GB), and `clean` sets `0` and four other switches, some of which your Mac has anyway.

The session log has a line a minute, `winmac_metal: barriers with ResourceAlias in 60 s`, with how many asked for it and how many did not. If you report a hang, please send that log.

**To help us find the place**, turn on the hang log before you play:

```bash
./Start.command hanglog on     # or off; without a word it says what holds
```

Every pass then gets a time mark at its begin and at its end. If the chip stops, `game.log` says in lines with `[winmac-hang]` which pass surely ended last and which
ones behind it have no end. This costs about 1 ms a frame while you drive, so it is off until someone turns it on, and the tab **This Mac** says so while it is on (1.3 ms, give or
take 0.5: an M5 Pro with the settings of an M4, a drive of two minutes with the marks on and off in turns of two seconds; nothing of it can be seen while the player stands
still). They also shift the timing a little, so a hang that stays away while the hang log is on is not proven gone. A mark that is missing was not written, no more than that: a pass behind the ones named may have begun too, and one
with nothing but programs that memory told to run zero groups lacks the mark at its end although it is done (measured on an M5 Pro). By hand: `WINMAC_M4_PASS_PROFILE=1` and
`WINMAC_M4_PROF_LOG=0` (without the second one, sums are printed every five seconds).

**Without it the marks come on by themselves** once the chip has lost an order and the game goes on, so that the next error can say its place. They end ten minutes after
the last error. The log says both, in lines with `time mark`. `WINMAC_M4_MARKS_AFTER_ERROR=<minutes>` is another time, `0`: never.

**The third error can name the program:** a pass often has several. Once the marks have said that the chip stood in one with 2 to 16 of them, each of these gets a pass of its own, wherever it runs, as long as
there are marks. The log says so in a line with `it stood in pass`, and the next error then names one program instead of a pass. It is the same with the hang log on. At most 16 programs are parted like that in a
session. That is more waiting, and a stop that stays away from then on says something as well.

**An M3 or M4 no longer gets that**, with the hang log on neither: there it did harm. At one and the same place of the game an M4 Pro lost 19 orders in 19,773 frames with a pass for every program and one in 11,536 with
whole passes. Versions 2026-12-29 and 2026-12-29-2 parted programs on these chips too once they had stopped, and in the logs of two players the chip then stood 22 times in a program that had been parted like that, 19 of
them in the same one (counted). It traces rays, and what runs right ahead of it is a program with a single group, which had a pass of its own then too (see `8` under `WINMAC_M4_RAY_START`). How much rarer the dropouts
get, the next logs will tell.

The marks come on there as before, but they end as soon as they have said once where the chip stood, and stay off until the game is started again. They cost nothing that could be measured (27.8 ms of the chip a frame with
them and 27.8 without, in one of these logs), and nobody has shown that they do harm. They are just of no use to you, and what comes behind them shows whether they have a part in it.

**A handful of marks for the first loss:** most sessions lose one order and end with it, so nobody learns where in it the chip stood. `WINMAC_M4_FEW_MARKS=1` sets
at most 16 marks in an order from the start on: one on each side of every pass that traces rays, one behind the wires that are drawn again, and one at every eighth pass. The log then names the pass, if it
traces rays or draws these wires, or eight passes at most that it must have been one of. It says so too if the chip never gets done and the emergency brake ends the game. Off without it, because nobody has measured in the game yet what they cost. While every pass has marks,
these are left out.

**Suddenly a few frames a second, and nothing fails:** if five frames in a row take the chip at least 100 ms each and three times as long as the ones before, the
next frame gets a mark at every pass, and if the longest pass turns out to be a computing one, one more frame has them around every program of such a pass. That frame takes about
twice as long, so it is left out if an order takes 250 ms or more: macOS ends orders of half a second when it needs the chip. The log says in
lines with `[winmac-slow]` how long the frames took before and since, which passes and programs take the time, and when it is over. This is on with every log level, at
most three times a session and a minute apart. As long as nothing is slow it costs nothing, the times are there anyway. `WINMAC_M4_SLOW_PASSES=<times>` is another number,
`0`: never.

On an M3 that can follow an error of the chip. The game goes on, but macOS keeps the chip at a quarter of its clock (338 instead of 1,376 MHz in the log of an M3 Max), and in the logs of two players it stayed so to the
end of the session. Since nothing in the game can change that, the player reads over the picture for 25 seconds that the game has to be started again, if this begins within a minute after an error
(`tools/metal/bridge/over-picture.h`). `WINMAC_SLOW_NOTE=0`: nobody says it.

Even without any marks the log has the last 20 orders of all queues with begin, end and what they waited for. Of the order that failed it has every program with the number
of its calls and letters for what it does (`L` uses locks, `R` traces rays, all of them are explained there), the same in one line of words, and the passes in their order,
each with its size, its targets, its calls and what it waits for. It also says how many groups of threads memory had told its programs to run (next heading), with every number
that cannot be meant. And it lays the order beside the one that had the most programs in common with it and went well: how much each of
the two had to do, and up to eight programs of a kind that only one of them ran. That takes the processor some milliseconds for an order that is lost, and nothing for all others.

**Was it a change in the menu?** The summary and the report list what was changed in our menu while the game ran, with the minute, and a lost order says if it came
within 30 seconds after such a change.

**Was it the game at all?** A video in a browser can make the chip stop as well. So a session log of Medium or High has `chip-shares.csv`: every five seconds, who used the chip for how much
of the time, from 2 % on. macOS counts that for every program anyway, and reading it takes 17 ms of one core (measured on an M5 Pro). Programs of macOS stand there by name; of all others
the log only says what kind it was, such as `a web browser`.

**Does the sound run beside the picture?** The last part of `summary.txt` is `Sound output and pauses`. It has a line for every time the game opened or closed its sound output, with the time, the
reason (the game's own wish, another sound device on the Mac, or a device that took no more sound) and how long the new one waited for its first sound. With a log of Medium or High
it also has a line for each pause: whether the voices came back before or after the picture, how much sound the mixer made too much or too little in the ten seconds after it, and
which of the two fell behind. All of it is made after the game, from lines that `game.log` has anyway, so it costs nothing while you play.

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
`tools/macos/tests/option-places.sh` looks at every barrier of `3` as Metal gets it, so it also finds what this Mac forgives.

### Programs whose threads wait for each other (`WINMAC_METAL_FWD_PROGRESS`)

A few of the game's compute programs have loops in which some threads wait for others, for a lock or for a number that is still to come. Many more have places where all threads of a group meet before any goes
on. Programs of the console for groups of 64 threads run here as two halves of 32, which meet in the same way. From macOS 27 on, Metal can be told how to deal with that. The original WinMac tells it for every
compute program of the game, on every chip. HybridMac left it to Metal at first. **M3 and M4 get the first switch now**, because an M4 Pro lost 15 orders in a pass with such a program: its threads meet at
many places (see `WINMAC_M4_RAY_START` below, which parts that pass as well). Whether it helps nobody has shown yet, and what it costs nobody has measured. The second switch is only there for finding out what
stops a graphics chip, and nobody gets it. On an older macOS both do nothing, and the log says so.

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

### Garbage as the number of groups (`WINMAC_M4_GROUP_CHECK`)

With `1` and `2` above the chip takes such a number as it stands in memory. On an M4 one of them was more than four billion in each direction, for the program that works out what is out of sight, right after
the game had changed the scene. No chip gets through with that, macOS did not stop it, because the chip did get on with it, and the emergency brake ended the game. **Every Mac has a check against that now.** No wait and
no barrier is gone for it, and no pass is parted for a number that can be meant. Garbage is more than 1,048,576 groups together, or more than 65,535 in the
second or third direction. The most that was ever seen without garbage is 67,440, all in the first.

| Value | What is looked at |
|---|---|
| `2` | All of the places below. Every Mac has this by itself |
| `1` | Only behind a wait, so not the last |
| `0` | Nothing, as up to version 2026-12-29 |

- **Where the processor waits for the chip anyway** (`WINMAC_DRAIN_BEFORE` without `:cut`, so on an M3 or M4, a few times a frame). There the chip is through with everything before the program, so the number
  that stands there is the one. The program gets exactly the number that was looked at, so nobody can change it in between. Garbage runs nothing: something may be missing for one frame. If the wait runs into its
  limit of 5 s, a small program of the bridge looks at the number on the chip, once it is there.
- **Where the bridge waits for the chip instead** (`WINMAC_M4_K_DRAIN_EVENT=1` with `:cut`, which is `trial wait-gpu`, or `ahead` in `WINMAC_M4_TRIAL`). The processor makes the call before anybody can know the number,
  so the call takes it from twelve bytes of the bridge's own, which are zero. When the chip is through, the thread that holds the work back looks at the game's number and writes it there, and only then hands over the
  work with the call. Garbage leaves the zeros, so it runs nothing here either.
- **All others, before each piece of work is made**, on every Mac. What stands there then is from earlier, and the chip may still write the real number. So if it is garbage, only that one call is looked at on the
  chip first, as `0` above does it: what is too much in one direction is cut to 65,535, and more than 1,048,576 together runs nothing. Garbage at this time is nothing special: where the game takes other memory
  for a number with every frame, something else has left old data there. On an M1, M2, M5 or M6, which do not wait, that is to be expected for the program above, two or three times a frame.
  Each of these calls parts the pass, and some 120 parted passes a frame are under suspicion themselves (above). So 16 of them a frame are the limit. Should there ever be more, the rest goes as it did
  before there was a check, and the log says how many.

What it cannot see: a number that is fine before the work is made and that the chip itself turns into garbage, where the processor does not wait. That would still be endless.

It takes the processor 0.04 to 0.1 ms a frame, measured with 800 numbers on an M5 Pro and without the game. The chip only has more to do for the calls that it looks at itself. For two or three of them that is
about 0.1 ms a frame, calculated from the 5 ms that `0` once cost for all; nobody has measured it. They go exactly the way that all go with `3` above. A drive with that on an M5 Pro found no garbage, although
old data lies all around the number of that one program there, so the small program does see the real number.

Once a minute the log says how many numbers there were, what they cost and what was garbage (`WINMAC_M4_GROUP_CHECK (60 s)`). It also says how many numbers behind a wait were still the ones from before the work
began. If that were nearly all of them, the processor would not see what the chip has written, and the check would be worth nothing there. Garbage that stood there where the processor had waited is a find. It has
lines with `[winmac-garbage]`: the program, what lies around the number, whether it has been written since the work began, what ran right before it, whether the chip is told to keep that memory, and what stands now
where the numbers before it were. Nobody knows yet how it got there. **If your log has such a line, please send it.**
What stood there before a piece of work began is said once for each program, without that word. It is no error.

### What the bridge's own commands wait for (`WINMAC_M4_ALTE_LUECKEN`, `WINMAC_RT_FENCE_SPLIT`)

The bridge puts commands of its own between the game's: copies, enlarging the picture, structures for ray tracing. In four places these did not wait for all that they need, or gave memory back while
the chip could still be reading it. All four are closed for everybody. A model that runs the bridge's own text without a graphics chip found them. In 60 made-up sequences with 158,000 commands, and with the
switches of an M5, it counted 39 pairs of commands without an order and 40 images given back too early. With those of an M3 or M4 it was the 40 images alone, and with those of an M1 or M2, which run
without ray tracing, nothing. Now it counts none anywhere. **Nobody has seen any of this in the game**, and we do not know whether it ever stopped a chip. The log says once a minute what is different now
(`old gaps closed so far`), if anything is. `WINMAC_M4_ALTE_LUECKEN=0` opens all four again, only for finding out what stops a graphics chip.

On an M3 or M4 with macOS 15, and wherever Metal 4 cannot be set up, structures for ray tracing go to the chip on an older way. There they were built, copied and measured side by side, so one could be copied
before it was there. Now a step that needs an earlier one waits for it. With Metal 4 this changes nothing. We have not tried it on macOS 15 yet. `WINMAC_RT_FENCE_SPLIT=0` is as it was, for finding out as well.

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

### Wires that are drawn again (`WINMAC_WIRE_GUARD`, `WINMAC_WIRE_AA`)

A Mac's graphics chip cannot draw a line whole that is thinner than a pixel. So the bridge draws power lines a second time, after the upscaler, at the full size of the picture. That second draw
reads the game's memory about 35 ms after the first one, and by then the game may use that memory for something else. A cable that is made of any numbers is thousands of triangles as large as the
picture, nine times over, and nothing hides them. That could hold the chip for seconds. One hang on an M3 Max after two and a half hours looks like it; nobody has proved it.

**Every Mac has a guard against that now.** Each wire is first drawn once into a picture of 63×35 pixels, where the chip counts how much of it the wire fills, as it does for the game's own visibility tests.
One that would fill more than half of the picture is left out, and so is each that does not fit into one whole picture any more together with those before it. A cable of 3 cm half a metre in front
of the camera fills about a tenth, a bundle of 22 of them 5 metres away up to 40 of 100, and a street full of wires all together 2 to 10 (calculated), so nothing changes for real wires. The worst that is
left is about 3 to 5 ms at 1080p, and on a small chip some 20 ms at 4K (calculated). If more than a hundred wires were made of any numbers at once, what lies between the counted places could add about 10 ms
at 1080p, and 40 ms at 4K on a small chip (calculated). The counting takes one more draw for each wire, about 0.05 to 0.1 ms a picture (calculated from what the nine others take on an M5 Pro). No wait and
no barrier is gone for it. `tools/macos/tests/wire-guard.sh` and `wire-guard-chip.sh` check it.

**And the chip looks whether a wire is still what the game drew.** Behind the game's own draws, in the same piece of work, it notes what each wire reads: the entries of its tables, and the numbers in the
constants and buffers that they name. The game is told only when that piece of work is done. Right before the second draws the chip looks again, once for all wires. So a gap is left, but with a hundred wires
it is about 1 ms long (calculated) in place of 35. A wire that has another buffer by then, or other numbers in one of up to 4 KB, is left out of this one picture. Of a larger buffer only the beginning is looked
at, which may belong to something else. Such a wire is still drawn, but only as long as it fills no more than a sixteenth of the small picture; in five sessions of players the largest one filled 0.6 % (counted). Each look takes a few hundredths of a millisecond on the chip (calculated), and the processor reads none of it: it took no longer than
before to write down the work for 88 wires (68 µs, measured without the game).

The log says at once when a wire was left out and why, and now and then how much of the picture the largest one filled (`winmac_metal: wires drawn again`). **If a number behind "left out" is not 0, please send that log.**
`WINMAC_WIRE_GUARD=0` draws every wire again whatever it covers and reads, only for finding out what stops a graphics chip.
`WINMAC_WIRE_GUARD=count` keeps the counting and leaves out the second look: for the case that the log names wires "left out because the title had written over what they are made of" all the time
while the picture is fine. Then the game itself writes there between its draw and the second one, and those wires would look as they did before they were drawn again.

**What stands in front of a wire hides only its part of it.** What is behind something is known only in pixels of the size the game renders at, and one of them is up to three pixels of the picture wide. Of
the four around a place, one that is near used to take the wire away there altogether. So a wire ended early at every edge of a house, and in front of leaves or beside another wire it broke into pieces.
Now each of the four hides as much as it has of the place. In a calculation with edges, masts and leaves the result is wrong by a third to less than half of what it was, and flickers by 60 to 70 % of that
(calculated, not yet seen in the game). `WINMAC_WIRE_OVERLAY_SEEN=0` brings the earlier rule back, for comparing.

**In how many places of a pixel a wire is looked for** (`WINMAC_WIRE_AA`: `3x8` on an M5 or M6, `5x4` on an M3 or M4, `9x1` on an M1 or M2; `./Start.command trial wires-3x8` and three more, below). Each wire is drawn nine times, each time moved by a third of a pixel, so
it is found where it meets one of nine places. They lie in three rows of three, and a thin wire that is nearly level passes between the rows for many pixels. The first number is how often each wire is
drawn, the second how many samples of a pixel the chip looks at in each draw. The picture for them is in the memory of the chip's tiles only, so it takes no other. This is how many of 100 pixels
along a wire miss it, over all directions and only over those of up to 7 degrees beside level and upright, and by how much its strength is wrong there on average (calculated; a cable that is 0.1 of a pixel wide at 4K is 0.05 at 1080p):

| `WINMAC_WIRE_AA` | Draws for each wire | Missed, 0.05 wide | Missed, 0.1 wide | Missed, 0.2 wide | Strength wrong by, 0.1 wide |
|---|---|---|---|---|---|
| (not set) | 9 | 57, 73 near level | 27, 58 near level | 5, 28 near level | 81 %, 131 % near level |
| `9x1` | 9 | 57, 55 | 27, 18 | 3, 0 | 80 %, 55 % |
| `5x4` | 5 | 27, 19 | 5, 1 | 0, 0 | 53 %, 35 % |
| `3x8` | 3 | 21, 12 | 3, 0 | 0, 0 | 46 %, 32 % |
| `5x8` | 5 | 8, 7 | 0, 0 | 0, 0 | 36 %, 26 % |

If the chip has no eight samples, or anything else is missing, the picture is drawn as without the switch, and the log says so. With `WINMAC_REDSTONE_CLEAN=1` at 1080p the same picture also
holds how far each wire is, and a mean of that would be wrong: there only `9x1` changes anything. On an M5 Pro 88 straight bands of mine in place of the game's wires took this many ms of the graphics chip (measured, `tools/macos/tests/wire-patterns-chip.sh`):

| | 1920x1080 | 2560x1440 | 3840x2160 |
|---|---|---|---|
| (not set) and `9x1` | 0.52 | 0.58 | 0.73 |
| `5x4` | 0.56 | 0.71 | 0.99 |
| `3x8` | 0.46 | 0.63 | 0.97 |
| `5x8` | 0.85 | 1.14 | 1.70 |

The M2 of an iPad has no eight samples, and neither has the A17 Pro of an iPhone, whose graphics cores are of the same kind as those of an M3 and M4: `3x8` and `5x8` change nothing there. Every Mac has four. `5x4`
misses as little on both as the table above says. On the M2 it takes less time than nine draws, on the A17 Pro more (measured, outside of the game; with 88 bands the clock of the phone went up and down, so there are 279 for it):

| | 1920x1080 | 2560x1440 | 3840x2160 |
|---|---|---|---|
| M2, 88 bands, (not set) and `9x1` | 3.42 | 3.60 | 3.97 |
| M2, 88 bands, `5x4` | 2.46 | 2.71 | 3.28 |
| A17 Pro, 279 bands, (not set) and `9x1` | 7.22 | 7.72 | 9.24 |
| A17 Pro, 279 bands, `5x4` | 7.74 | 9.18 | 11.98 |

**An M1 Max and an M2 Max could not do it in the game.** With 2026-12-30-2 and -3, where an M1 and M2 had `5x4`, they lost every order with power lines in it, and a few seconds later the game ended (two reports of
players, `inner 12` in the log). macOS has this sentence for that number: "Too many unique viewports, scissor rectangles or depth-bias values to support memoryless render pass attachments". The picture with
several samples a pixel is in the memory of the chip's tiles only, so the chip has to finish such a pass in one go, and these had to interrupt it. An M4 never did, with up to 1480 draws in a pass (logs of
players), and neither did the M2 of an iPad with 8192 (measured, outside of the game). What an M1 Max or M2 Max runs out of I do not know. So an M1 and M2 look for each wire in nine places again, one a draw, as up
to 2026-12-30, but with `9x1`: the same work for the chip, and fewer gaps (table above). Should another chip ever do that, the log says "tile memory only" once, and from then on this picture is one in memory, which a pass
can be interrupted with: 17 MB at 1080p with four samples, 133 MB at 4K with eight.

### What a program that traces rays starts behind (`WINMAC_M4_RAY_START`, `WINMAC_M4_TRIAL`)

On an M4 Pro somebody ran the game 22 times, 12 of them with fine time marks, until the chip had stopped often enough to say where. In all 13 cases that could be told, it stood at a program that traces rays or at
one of the few right behind it. How often it happened went with where a pass begins: 1.25 times in 1,000 frames when the pass was parted ahead of many of these programs (7 in 5,604), 0.09 times when it was not (1
in 11,536), and 0.96 times when every program had a pass of its own (19 in 19,773).

A pass begins with a wait and a barrier with the option of `WINMAC_M4_VIS_ALIAS`, which has the chip write its caches back to memory. In the original WinMac such chips stop far more often with that option than
without it, but now and then without it too. That leaves two suspects: rays that start while the chip is still busy with that, and rays as the first work of a pass. `5` rules out both, and M3 and M4 had it in
version 2026-12-28-6. With one address for every byte hardly any such program comes behind the option any more, but on our M5 Pro 6 of 100 were still the first work of
their pass (counted), about one a frame. The tiny program costs nothing we could measure there: 29.1 ms of the graphics chip a frame with it and 29.2 without (two drives each, in turns). M1 and M2 trace no rays
with HybridMac, and an M5 or M6 gets none of it.

**It was not enough.** On another M4 Pro the chip stood still 99 times in 116 minutes with that version, 93 of them after the first hour (counted in the log). For 16 of them the time marks say where. They lost 18
orders, and all 18 have one thing in common: the pass began with something else and traced rays later on. None was in a pass that begins with rays, although about every fourth program that traces rays runs in such a
pass. That is a hint and no proof, because 15 of the 18 were in one and the same pass, the one for the shadows on hair. There a program whose threads wait for each other at many places goes ahead of the rays. `6` parts
a pass that began with other work of the game ahead of its first program with rays, so that these begin a pass there too, behind the tiny program. That makes 5 or 6 more passes a frame (counted in the same log). M3 and M4 get it now. **That it ends the dropouts is not proven
yet**: we have no M3 or M4 here.

| `WINMAC_M4_RAY_START` | Between such a barrier and the program |
|---|---|
| `0` | Nothing more, as it always was |
| `1` | A tiny program of the bridge's own, and an ordinary barrier behind it |
| `2` | The same, but the second barrier has the option too: the program is no longer the first of its pass, but still right behind the option |
| `3` | The tiny program, then a new pass that begins without the option: the program is the first of its pass, but not behind the option |
| `4` | As `1`, with a program that takes a little longer |
| `5` | As `1`, and also where such a program would be the first of its pass behind a barrier without the option |
| `6` | As `5`, and a pass that began with other work is parted ahead of the first such program |
| `7` | As `5`, and of these passes only those for the shadows on hair and for reflections are parted. For comparing: no chip has it by itself |
| `8` | As `6`, and what runs right ahead of a pass with rays traces rays itself or takes about 0.1 ms. An M3 or M4 gets it as soon as its chip has lost an order (`WINMAC_M4_RAY_START_AFTER_ERROR`) |

None of them leaves out a barrier that the game asks for, they only add waiting. `6` and `8` begin the new pass ahead of the barriers of that program, though. So a wait that nobody asked for, because it only came about beside
another one, can be missing further back: that was so in at most 4 of 1,000 made-up submissions. `7` parts behind the barriers and keeps those, too.

**Why there is a `7`.** With `5` the chip of an M4 Pro stood still mostly ahead in the picture, in the shadows on hair and in reflections, and seldom further back. With `6` a session of another M4 Pro had most of its
dropouts further back. That may be chance: many of them came while rays hit nothing any more, or in turns with other switches. `7` parts the passes ahead and leaves the ones further back as they were in version 2026-12-28-6. It
tells them apart by what stands in the pass: reflections have several programs that trace rays, the shadows on hair have one and hardly any call behind it whose size stands in memory, and the passes further back have
one and many such calls behind it (`tools/metal/bridge/ray-front.h`). Nothing waits less than with `5`: `tools/macos/tests/group-check-order.sh` compares both in 60,000 made-up submissions, command by command.

**Why there is an `8`.** A small program of mine without the game (`raytest`) made an M4 Pro stand still, and 23 times it could tell what had run right ahead of the rays. In 16 of them that was a pass of a few
microseconds, in 3 two small passes that draw, in 3 a program with very few threads, and never another pass with rays, although a quarter of all starts were like that (counted; chance does that about once in 750, worked
out). In logs of the game it was a pass of 5 to 7 µs each of the 11 times that could be seen, and at the longest stops a pass that draws nothing. Some of these short passes are what `6` parts off. With `8`
a program with one thread takes its time at the end of what is parted off, beside the game's work in there. Where rays begin right behind a pass that draws, or behind other work, it gets a pass of its own between the two.
**Whether that ends the dropouts nobody knows yet.** `trial compare` below finds out.

**An M3 or M4 gets `8` by itself once its chip has lost an order**, and keeps it until the game is started again (`WINMAC_M4_RAY_START_AFTER_ERROR=8`, `0`: never). `8` costs about 0.4 ms a frame (measured on an M5 Pro with
the settings of an M4). Of 207 losses in the logs of these chips 191 came within ten minutes of another one (counted): who has none pays nothing, and who has one could be spared most of the others. The log says when it comes on, in a line
with `programs that trace rays start as with`, so the logs of the next version show whether the chip stops less often behind that line. A trial with `WINMAC_M4_TRIAL` keeps its ways as they are.

`WINMAC_M4_TRIAL=<seconds>:<way>,<way>,…` finds out in one run what helps. The ways take turns of so many seconds, and the log says for each how long it ran and how often the chip lost an order meanwhile, in
lines with `[winmac-trial]`. A way is one of these words, or several with `+` between them: `asis` (whatever the other switches say), `start0` to `start8` (the table above), `option` (every barrier has the option, as with `WINMAC_M4_VIS_ALIAS=1`), `nooption` (no barrier has the
option, so things may flicker or lack their shadow), `onequeue` and `oneencoder` (structures for ray tracing are built on the main queue), `cut` (there too, but as a piece of work of its own: it begins when all before it is done, and
all behind it waits for its end), `nochain` (in more and smaller blocks), `strict` (every program behind a build waits for it), `rebuild` (anew instead of refitted), `nobatch` (every copy for them is a
program of its own), `nolazy` (a barrier goes to the chip where the game has it, not only when something comes behind it), `turns` and `noturns` (`WINMAC_M4_TURNS=1` and `0`; `asis` keeps the value it has), `ahead` (where the processor waits for the chip, `WINMAC_DRAIN_BEFORE` below, the bridge does it instead and the
processor goes on with the frame) and `calm`, which is
`onequeue+cut+strict+nochain+nobatch+nolazy+rebuild`. For example `10:asis,start1,start2,start3,nooption`. Every round has them in another order. The first way
stays in to the end, another one is out after three losses (`WINMAC_M4_TRIAL_OUT=<number>`, `0`: never).

A dropout counts for the way of the piece of work the chip stood in, also if the log only hears of it after the change. One that comes back more than 250 ms late without an error counts too and is named as
such, and what is lost behind it is the same dropout. The first second after each change has numbers of its own, because the chip may still be busy with the other way. Structures that one way has built stay when the next one begins.
The table comes every minute, after each dropout and at the end. `trial compare` below does all this for you. What `calm` costs, nobody has measured.
`tools/macos/tests/ray-start.sh` checks all this without the graphics chip,
and `tools/macos/tests/option-places.sh` checks `5` with real orders.

**How far the chip had come.** The tiny program writes one word, and each of them has a word of its own now. When the chip loses a piece of work, the log says how many of these places it had
reached, in which pass the last one is and in which the next: it stood between the two. That needs no time marks, so it is there at the first dropout already. The chip gets no command more for it and waits for nothing more.
Whether a word that was written right before the chip was reset always arrives, nobody knows yet (`tools/metal/bridge/ray-last.h`, `tools/macos/tests/ray-last.sh`).

After an order that failed, the hang log now also says in which pass the time went, even if that pass has no mark at its end: `the longest step from one mark to the next`.

### How many ray tracing structures are built at once (`WINMAC_M4_RT_SIDE`)

To trace rays the chip needs everything around you as trees of triangles, and Metal builds those. The bridge lets it build all of them side by side that have nothing to do with each other, up to 256. Where a world is loaded that is what
happens, and on an M3 Max the chip never got done with such a piece of work in the first minute of play: 256 new structures with 191,474 triangles, all of them in order, and not one was finished (counted in the log). On an M3 Pro it stood in
one with about 17 new structures, and on an M5 Pro twice, both times where a world began. What Metal's builder waits for in there I cannot see.

So **no more than eight** are built from nothing at once now, and the next one waits until those before it are done. Structures that are only refreshed are not counted. While you play, a piece of work builds two or three from nothing (counted in
logs of an M4 Pro and an M4), so hardly any of them waits. It can only add waiting, and leaves none out. **That it ends these stops is not proven**: they happen far too seldom for a test.

The log says how often one waited (`winmac_metal: ray structures built from nothing`). `WINMAC_M4_RT_SIDE=0` takes the limit away, and any other number is the limit. `tools/macos/tests/ray-builds.sh` counts it all without the chip.

### Waiting before the chip works out what is out of sight (`WINMAC_DRAIN_BEFORE`)

Several times a frame a program on the graphics chip works out which objects are out of sight. Right before it, the processor hands over everything it has got so far. In the tables that player logs
from an M3 or M4 have after an error, that is once or twice in each submission of the game, and often 8 to 10 times (counted).

| Value | What the processor does then | Who gets it |
|---|---|---|
| with `:cut` at the end | It goes on with the frame at once | M1, M2, M5 and newer chips |
| without `:cut` | It waits until the chip has done all of that | M3 and M4 |

There is a third way: with `:cut` and `WINMAC_M4_K_DRAIN_EVENT=1` the processor goes on with the frame, and the bridge holds back all it makes until the chip is through (`tools/metal/bridge/handoff-gate.h`). The chip gets
the same work in the same order behind the same waits, only the next piece is ready by then. No Mac has it by itself yet: `./Start.command trial wait-gpu` turns it on.

The wait takes nothing away and changes no shader. On an M5 Pro it costs 0.97 ± 0.12 ms from one frame to the next, about 3 %, and a drive of ten minutes with it, ray
tracing and generated frames (calculated, not shown) went without a standstill. We have no M3 or M4 to measure it on.

Where the processor waits, the log says once a minute what it costs, in a line that begins with `winmac_metal: WINMAC_DRAIN_BEFORE (60 s)`: how many times a picture it waited, for how long,
and for how long the graphics chip had nothing to do because of it. That is the most a picture could gain without the wait.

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
| The same with `WINMAC_M4_VIS_ALIAS=3` (what M1 to M4 get), an M1 or M2 only from 24 GB on | 2.75 ms | 4.71 ms |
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
./Start.command trial compare    # or whole-passes, overlap, no-wait, wait, wait-gpu, one-queue, full-waits, part-waits, mesh-passes, counts, clean, as-before, alias, one-address, tables, rules, no-wake, no-check, locks, atomic64, layers, soft, let-go, keep-all, checks, single-reads, neural, old-pacing, lamps, wires-9x1, wires-5x4, wires-3x8, wires-5x8
./Start.command trial            # says what holds, and what there is to try
./Start.command trial off        # back to what this Mac gets
```

| Name | The switch | What it does | Why this one | What it costs on an M5 Pro |
|---|---|---|---|---|
| `compare` | `WINMAC_M4_TRIAL=30:asis,start8`, `WINMAC_M4_TRIAL_OUT=0` | **M3 and M4 with ray tracing only.** Every 30 seconds the game changes between two ways to trace rays: the usual one, and a new one in which rays never begin right behind something very short (`8`, above). The summary of the session log says how many dropouts each had in 1,000 pictures | It compares them in one session, at the same place and on the same Mac. The speed may change every 30 seconds, and **a dropout can still end the game, so save more often**. 30 minutes or more in the city help me most (below), then send me the log | 0.2 to 0.4 ms a frame while it is the turn of the new way (two drives on an M5 Pro with the settings of an M4) |
| `whole-passes` | `WINMAC_M4_RAY_START=5`, `WINMAC_M4_RAY_START_AFTER_ERROR=0` | **M3 and M4 with ray tracing only.** A pass that began with other work goes on when it comes to programs that trace rays, as in version 2026-12-28-6. By itself it is parted there now (above) | If your Mac has more dropouts since that version, or if it is slower, this says whether parting the passes is why | Not measured |
| `overlap` | `WINMAC_M4_TURNS=0` | The chip gets the work with ray tracing before it is done with what comes before it, as up to version 2026-12-28-4 | For an M3 or M4: what does it cost there to wait, and are there more dropouts without it? The others do that anyway | Nothing, it saves 0.8 to 1.3 ms a frame (row `WINMAC_M4_TURNS` in section 6) |
| `no-wait` | `WINMAC_DRAIN_BEFORE` with `:cut` | The processor no longer waits at the place above | If the dropouts are gone since your Mac waits there, this shows whether the wait has done it: then they come back | Nothing, it saves what `wait` costs |
| `wait` | `WINMAC_DRAIN_BEFORE` without `:cut` | The processor waits at the place above | An M3 or M4 does that anyway. For another Mac that drops out | 0.97 ± 0.12 ms from one frame to the next, about 3 % |
| `wait-gpu` | `WINMAC_DRAIN_BEFORE` with `:cut`, `WINMAC_M4_K_DRAIN_EVENT=1` | The same wait, but only for the chip: its main queue gets nothing new before it is through with what it had there. The processor goes on with the frame, and the bridge looks at the number behind the wait before the chip gets it (`WINMAC_M4_GROUP_CHECK`) | If your M3 or M4 is a fast one, with many graphics cores: the chip waits for the processor less often then. In the original project, where the chip itself did the waiting, dropouts did not end: an M4 Max still had them. Here nothing is handed to it before its time | 0.2 to 0.8 ms a frame less than the wait M3 and M4 have now (two drives on an M5 Pro with the settings of an M4: 34.6 instead of 34.4 FPS and 34.7 instead of 33.8) |
| `one-queue` | `WINMAC_M4_RT_QUEUE2=0` | The ray tracing structures are built in the same queue of the chip as the rest of the frame. Otherwise a second queue builds them | If your Mac still drops out with the wait. Another project had hangs on an M3 Ultra with two busy queues, and none with one. We do not expect much from it: in the dropouts we have looked at, only work of the main queue was lost | 0.85 ± 0.09 ms of the chip a frame |
| `full-waits` | `WINMAC_METAL4_TBDR_OVERLAP=0` | All of a pass waits for the ones ahead of it, not only its pixels (last heading) | M1 to M4 do that anyway. For an M5 or M6 that drops out | Not measured |
| `part-waits` | `WINMAC_METAL4_TBDR_OVERLAP=1` | Many passes wait for the one ahead of them only with their pixels, as M1 to M4 did up to version 2026-12-28 | For an M1 to M4: what does the longer wait cost there, and are there more dropouts without it? | Nothing, an M5 does that anyway |
| `mesh-passes` | `WINMAC_M4_MESH_PASSES=1` | **M1 and M2 only.** Draws with mesh shaders and other draws never share a pass: where one follows the other it is parted. No wait goes away | These two chips calculate mesh shaders beside the pass, and in another project some of them stood still in passes with both kinds. A guess, see the heading for this switch in section 6 | Not measured, and not on an M5: we have no M1 or M2 |
| `counts` | `WINMAC_METAL_DIRECT_INDIRECT_COMPUTE=1` | The pass is not parted before the chip reads how many groups a program has (see above) | Every Mac does that by now, so it changes nothing. The name stays for those who still have it on | Nothing we could measure |
| `clean` | `WINMAC_M4_VIS_ALIAS=0`, `WINMAC_METAL_DIRECT_INDIRECT_COMPUTE=1`, `WINMAC_DRAIN_BEFORE` without `:cut`, `WINMAC_METAL_BUF_HEAP_MB=256`, and with ray tracing `WINMAC_M4_RT_ECKEN=1` | No barrier empties the caches of the chip any more, the processor waits at the place above, buffers lie together in larger pieces, and broken corners of ray tracing triangles are repaired before they go into a structure | On an M4 Max the original WinMac had 29 errors of the chip in 2.8 minutes with the first switch at `1`, and none in 3.2 minutes with `0` (counted by a player there). **Nobody has played with all five together yet.** Every Mac has the second one anyway, so up to three other things change with the first. Parts of the picture may show old data, see the table for `WINMAC_M4_VIS_ALIAS` above | About 1 ms from one frame to the next, for the wait |
| `as-before` | 55 of them, see below the table | The graphics chip gets its work as in version 2026-12-26-6: what came for it since is off, repairs too. **HDR, Anti-lag and AMD Redstone are off with it**, whatever the window says | An M4 Max dropped out far more often with version 2026-12-27 than before (the numbers stand above). If it is not calmer with this, the reason is not in what came with that version | Up to about 1 ms of the chip a frame, and 2 ms of processor time |
| `alias` | `WINMAC_M4_VIS_ALIAS=2` on an M3 or M4, `1` on an M1 or M2 | More barriers empty the caches of the chip, as before version 2026-12-27 | If your Mac drops out more often with it, the barriers are the reason | Nothing, an M5 does that anyway |
| `one-address` | `WINMAC_M4_VIS_ALIAS=3`, `WINMAC_METAL_ALIAS_OWN=1` | Every byte of the game has one address on the chip, and hardly any barrier has to empty its caches (see above) | M1 to M4 do that anyway, but for an M1 or M2 with less than 24 GB. For an M5 or M6 that drops out | Nothing we could measure |
| `tables` | `WINMAC_SLOT_BULK=0`, `WINMAC_SLOT_LATE=0` | Every draw writes the tables of the shaders itself again | Writing them in one piece came with version 2026-12-27. This takes back that one thing | About 2 ms of processor time a frame |
| `rules` | `WINMAC_SHADER_STEPS_OFF` | "Make native" leaves out four steps of the optimizers: `grenze`, `licht`, `maske`, `raute` | They came with version 2026-12-27, too. This takes back only them | Up to about 1 ms of the chip a frame |
| `no-wake` | `WINMAC_M4_WAKE=0` | macOS is not made to look at the chip again when nothing has come back from it for 50 ms (section 6) | On M4 Max with version 2026-12-27, six dropouts were over after 125 to 144 ms, each 8 to 27 ms after we had asked macOS for the second time. Before that version they took 507 to 554 ms (counted in session logs). So asking changes how a dropout ends. This shows whether it also changes how often they come | Nothing, but a stop may last longer |
| `no-check` | `WINMAC_M4_GROUP_CHECK=0` | Nobody looks at how many groups a program is told to run before the chip gets it (above) | It is on by itself on every Mac. If something is missing in the picture for a moment since then, this shows whether the check has left it out. **The chip can get an endless amount of work again** | Nothing, it saves less than 0.1 ms of processor time a frame |
| `locks` | `WINMAC_HAIR_ATOMIC64=0`, `WINMAC_HAIR_ORDER=0` | Hair, leaves and fences are drawn with locks again (next heading) | If hair is missing on your Mac, or leaves and fences have holes. We have not seen that | The chip can stand still again |
| `atomic64` | `WINMAC_HAIR_ATOMIC64=1` | **M2 only.** Hair, leaves and fences are drawn with an instruction of the chip instead of one layer after the other (next heading) | M3 and newer do that anyway, and an M1 cannot. macOS 27.2 allows it on an M2 (read in it), but nobody has tried it there. If the version you have does not allow it on an M2, the answer says so. Click "Make native" once: until then the game makes these shaders while you play | Not measured, and not on an M5: we have no M2 |
| `layers` | `WINMAC_METAL_ATOMIC_LAYERS=0` | **M1 to M4 only, and not against dropouts.** Textures of many layers, for fog and light in the air, are made as before version 2026-12-28-3 (section 6) | If you see long black rectangles in the sky. We do not know whether they come from this. Parts of the fog and of that light may be missing with it | Nothing, an M5 does not need them |
| `soft` | `WINMAC_SECOND_LODBIAS=0`, `WINMAC_ANISOTROPY=0` | **Not against dropouts.** Textures are softer than the title wants them, and what is seen at a low angle blurs sooner in the distance, as up to version 2026-12-28-5 (section 6) | If fine patterns, such as grilles, cloth or grooves in a road, flicker on your Mac since that version. Tell us if this is calmer | Not measured. Finer levels take longer to read, so it can only save time |
| `let-go` | `WINMAC_METAL_TARGET_EVICT=1` | **For M1 to M4, and not against dropouts.** Pictures the game drew into leave the graphics memory once the game has given back the memory under them, as on an M5 (table at the top of this section) | The game needs more memory the longer you play, and this should slow that down. Nobody has tried it on an M1 to M4 yet, so by itself your Mac only counts them. Should a picture go too early, the chip drops out, **so save more often**. Half an hour in the city helps most, then send the log: the lines `metal targets` say how many went | Nothing, an M5 does that anyway |
| `keep-all` | `WINMAC_METAL_TARGET_EVICT=count` | Every picture the game drew into stays in the graphics memory, as up to version 2026-12-29. The session log only counts how many could go | M1 to M4 do that anyway. For an M5 or M6 that drops out more often since they leave it there | No time, but the game needs more memory the longer you play |
| `checks` | `WINMAC_METAL_BOUNDS=1` | **M5 and later only, and not against dropouts.** Every shader looks whether it reads past the end of its data, and gets 0 there as on the console. M1 to M4 do that anyway. A shader that looks reads numbers one by one, so this does what `single-reads` does, too | If a dark room suddenly turns bright red on your Mac, or any other colour (see below) | About 3 ms a frame (62 without, 64.7 with), measured on an M5 with 16 GB at 960x544 with ray tracing. Not measured on other Macs |
| `single-reads` | `WINMAC_M5_WIDE_WINDOW=0`, `WINMAC_M5_ADDR_WIDE_V2=0`, `WINMAC_M5_RAW_COALESCE_V2=0`, `WINMAC_M5_GATHER_OPT=6` | **M5 and later only, and not against dropouts.** Shaders read numbers one by one that they otherwise read up to four at a time, but nothing looks for the end of the data | To tell the two reasons apart (see below) | Not measured. It saves nothing |
| `neural` | `WINMAC_REDSTONE_NEURAL=1` | **With AMD Redstone only, and not against dropouts.** The two networks of Redstone run on the Neural Engine of your Mac, and the graphics chip does the rest (section 6). It is the same as **Redstone on the Neural Engine (experimental)** in the window, which is on by itself from the M3 on, but ends with the next update | If you have an M1 or M2, where the window does not have it, or turned it off there. I have only an M5 Pro: whether it helps on yours, only your session log can say | Nothing, it saves 1.2 ms for each made picture at 1080p (measured in the game on an M5 Pro). The made picture is ready later, and one that comes too late is left out |
| `old-pacing` | `WINMAC_FG_LATE=0` | **With AMD Redstone only, and not against dropouts.** The window is asked for its pictures long before they are drawn, as up to version 2026-12-30, not only when there is one to show in it (section 6). 3× and 4× are 2× then | If the controls feel slower with AMD Redstone than before, or if the pictures come less evenly. Play a few minutes with it and a few with `trial off`, and tell which you like better and how many Hz your screen has | Nothing, it saves a copy for each picture that shows, 0.2 to 0.5 ms (measured in the game on an M5 Pro). A made picture showed 4 ms sooner after a move of the camera, and a real one 6 ms (measured there with 2× at 1080p and 120 Hz) |
| `lamps` | `WINMAC_M4_GRID_LAYERS=16` | **Not against dropouts.** All cores of the chip work out which lamp lights which part of the picture, not only two of them (`WINMAC_M4_GRID_LAYERS`, section 6) | Every Mac has it by itself, so this changes nothing any more. If a lamp ends at a straight edge or flickers, look at the same place once with `./Start.command start --set WINMAC_M4_GRID_LAYERS=0`, and tell what you saw | On an M5 Pro it saves 0.3 ms of a frame by day (measured in the game, in turns of 15 seconds) |
| `wires-9x1` | `WINMAC_WIRE_AA=9x1` | **Not against dropouts.** Power lines are drawn a second time as often as always, but in nine heights and nine columns of a pixel instead of three (section with the heading "Wires that are drawn again") | An M1 or M2 has it by itself. If power lines break into pieces where they are nearly level. It is the only one of the four that also goes with `WINMAC_REDSTONE_CLEAN=1` | On an M5 Pro nothing (above) |
| `wires-5x4` | `WINMAC_WIRE_AA=5x4` | **Not against dropouts.** Power lines are drawn a second time five times instead of nine, with four samples a pixel | An M3 or M4 has it by itself. An M1 Max and an M2 Max lost orders with it (above): if you have an M1 or M2 and want to help me, try it for a few minutes in the city and send me the log | On an M5 Pro next to nothing at 1080p, 0.3 ms at 4K. An M2 takes less time with it than without, the A17 Pro of an iPhone more (above) |
| `wires-3x8` | `WINMAC_WIRE_AA=3x8` | **Not against dropouts.** Power lines are drawn a second time three times instead of nine, with eight samples a pixel | An M5 or M6 has it by itself. An M1 to M4 most likely has no eight samples (above). Then it changes nothing, and the log says so. It misses a tenth of what is missed without it, for about the same work | On an M5 Pro nothing at 1080p, 0.2 ms at 4K (above) |
| `wires-5x8` | `WINMAC_WIRE_AA=5x8` | **Not against dropouts.** Power lines are drawn a second time five times instead of nine, with eight samples a pixel | The finest of the four | On an M5 Pro 0.3 ms at 1080p, 1 ms at 4K (above) |

**What `as-before` takes back:** `WINMAC_DRAIN_BEFORE` gets `:cut`, `WINMAC_METAL_DIRECT_INDIRECT_COMPUTE=1`, `WINMAC_METAL4_TBDR_OVERLAP=1`, `WINMAC_M4_SHADOW_OVERLAP=2`, `WINMAC_METALFX_EXPOSURE=1`,
`WINMAC_M4_VIS_ALIAS=2` on an M3 or M4 and `1` on an M1 or M2, on an M1 to M4 with less than 24 GB `WINMAC_METAL_ATOMIC_ROOM=0`, with 48 GB or more `WINMAC_KEPT_MIPS_AUTO_MB=1024`, and `WINMAC_TIME_STEP_MAX=` (empty). These are `0`: `WINMAC_HAIR_ATOMIC64`, `WINMAC_M4_HANDOFF_GATE`, `WINMAC_M4_WAKE`,
`WINMAC_M4_ROW_WAIT`, `WINMAC_M4_COUNTS_CLEAR`, `WINMAC_M4_GROUP_CHECK`, `WINMAC_M4_ALTE_LUECKEN`, `WINMAC_RT_FENCE_SPLIT`, `WINMAC_M4_MARKS_AFTER_ERROR`, `WINMAC_M4_SLOW_PASSES`, `WINMAC_SLOT_BULK`, `WINMAC_SLOT_LATE`, `WINMAC_CONSERVATIVE_RASTER`, `WINMAC_CLOUD_MOTION`, `WINMAC_METALFX_MOTION_SHARP`, `WINMAC_METALFX_DROPS`, `WINMAC_METALFX_DIRECT`,
`WINMAC_WATER_FLOW`, `WINMAC_METALFX_FG_DISPLAYS`, `WINMAC_METALFX_FG_MARKS`, `WINMAC_METALFX_FG_PACING`, `WINMAC_M4_MESH_OWN_COUNT`, `WINMAC_METAL_WHOLE_PRIMITIVES`,
`WINMAC_METAL_ATOMIC_LAYERS`, `WINMAC_M4_LODBIAS`, `WINMAC_SECOND_LODBIAS`, `WINMAC_ANISOTROPY`, `WINMAC_METAL_ALIAS_OWN`, `WINMAC_M4_RT_ECKEN`, `WINMAC_M4_RT_NIE`, `WINMAC_M4_RT_SIDE`,
`WINMAC_M4_RAY_START`, `WINMAC_M4_RAY_START_AFTER_ERROR`, `WINMAC_METAL_FWD_PROGRESS`, `WINMAC_M4_TURNS`, `WINMAC_M4_FSR4_BLAME`, `WINMAC_HAIR_ORDER`, `WINMAC_METAL_TARGET_EVICT` (it was on then, but let nothing go), `WINMAC_METAL_TIGHT`, `WINMAC_METAL_VIEW_AGE`, `WINMAC_WIRE_GUARD`, `WINMAC_WIRE_AA`, `WINMAC_M4_GRID_LAYERS` and, without ray tracing,
`WINMAC_AMBIENT_OPEN`. FSR 4 goes its usual way and not the one that was fastest on your Mac (`WINMAC_FSR4_WAYS`),
and "Make native" leaves out the eight steps of the optimizers that are new since (`WINMAC_SHADER_STEPS_OFF`). HDR was off by itself then, and Anti-lag and AMD Redstone did not exist, so nothing of it runs on the Neural Engine either. A test
compares all of it with the starter of that version, switch for switch. Some of what is off is there to keep the chip from standing still, so **with `as-before` it may stand still more often**:
for finding out, not for playing. The sound, the log, the menus and the button symbols stay as they are, and so do repairs that have no switch. One repair that has a switch stays, too: 22 programs keep their bounds checks on an M5 and
later, and on an M3 or M4 with the shader speedup (`WINMAC_METAL_BOUNDS_FOR` in [macos.md](macos.md)).

It holds from the next start on until the next update, also for the app, and changes no file in this folder. After an update the window and the next start say that it has ended. A new name takes the place of the one before. If a name changes nothing on your Mac, the
answer says so. Shaders stay valid, but for `rules` and `as-before` "Make native" has to run once, and once more after `trial off`: the window says so, and so does the log as long as the shaders
are not the ones of the trial. For `checks` and `single-reads` it makes all shaders again, which takes as long as the first time and a few gigabytes. After `trial off` you have the ones from before
at once. The summary of the session log, the report and the benchmark say when something was on trial.

**How long is long enough for `compare`?** One player's session with an M4 Pro had 2 dropouts in 10,561 pictures with the usual way and 12 in 10,597 with the one of version 2026-12-28-6. Chance alone does that in one
comparison of 77. With as many pictures for each way, a difference is more than chance (less than one time in 20) from 6 against 0, 8 against 1, 10 against 2, 12 against 3 or 15 against 5 dropouts on. To see a
difference that is really there four times out of five, it takes this many pictures (worked out, not tried):

| Dropouts in 1,000 pictures | Pictures for each way | Minutes of the game with two ways, at 30 pictures a second |
|---|---|---|
| 1.13 against 0.19, as in that session | 12,200 | 14 |
| 1.13 against 0.57, half as many | 44,100 | 49 |
| 0.19 against none | 42,400 | 47 |
| 0.19 against 0.09, half as many | 267,700 | 297 |

So a session of 50 minutes can say whether the new way ends the dropouts on a Mac that has them about that often. The numbers of several sessions can be added up.

**How long is long enough for the others?** That depends on how often it happened before, so play 20 minutes without `trial` first, then 20 minutes with it, in the same part of the city and
with the same settings. The line `Dropouts` in the summary of the session log has the number. Where it happened every three minutes, 10 minutes without one are still chance one
time in 20, 15 minutes one time in 100, 20 minutes one time in 400. One dropout during the trial is enough to know that this alone does not end them. The four minutes of
the benchmark show what it costs, and say nothing about dropouts.

**When a dark room suddenly turns bright red (M5 and later).** The light of a room is kept in tables from one frame to the next. One wrong number in there can spread over the room and stay until the picture
cuts. On an M5 the shaders differ from those of an M1 to M4 above all in two ways: they do not look whether they read past the end of their data, and they read several numbers at a time. I do not
know whether one of the two is the reason. On 29 December 2026 I counted on my M5 Pro in an ordinary shop: six programs of this light took foreign numbers from past the end there, but
I then read these programs, and each throws away what it found. Five others that can use such a number look now, too, and get 0 there. I have never seen a room turn red here, so only
your Mac can tell:

1. `./Start.command trial checks`, click "Make native", and play where it happened, for as long as it took before.
2. Is it gone? Then `./Start.command trial single-reads`, "Make native" once more, and the same place again. If it is back, the missing look for the end was the reason. If it stays away, it was reading
   several numbers at a time.
3. Is it still there with `checks`? Then it is neither, and that helps me just as much. Send me the log either way.

On an M3 or M4 only the option "M3/M4 Experimental Shader Speedup" makes the shaders this way. If a room turns red there, turn the option off: that does the same as `checks` on an M5.

### Hair, leaves and fences (`WINMAC_HAIR_ATOMIC64`, `WINMAC_HAIR_ORDER`)

Here many thin layers lie over each other, and each pixel has to keep the nearest one.

| `WINMAC_HAIR_ATOMIC64` | `WINMAC_HAIR_ORDER` | How | Who gets it |
|---|---|---|---|
| `1` | `0` or `1` | The chip keeps the nearest one with an instruction of its own, and nobody waits. In the original project an M3 Max then stood still for 0.55 seconds at most. The picture is the same bit for bit | M3 and newer |
| `0` | `1` | The chip draws the layers of a pixel one after the other. A program looks at what is there, keeps the nearer one, and only then the next begins. Nobody stands at a lock, and nobody gives up. This picture is the same, too | M1 and M2 |
| `0` | `0` | Programs that want to write the same pixel stand in line at a lock. On no chip before the M6 does Apple promise that such a line moves on. In 8 of 10 session logs from M4 Max some programs gave up waiting (counted), and in that project an M3 Max stood still for 5 to 20 seconds | Only the trials `locks` and `as-before`, and a chip that HybridMac does not know |

"Make native" makes these shaders once more after a change, the others stay.

**What the chips of an M1 and an M2 make of it.** Two small test apps of ours drew many such layers, on an M1 in an iPad and on an A15 in an iPhone, a relative of the M2. That was outside the game, and
nobody has measured it on a Mac with an M1 or M2 yet. The first app is a smaller test with programs that we wrote for Metal. The second one takes a program of ours through every step that the programs of the
game take.

| Measured, in milliseconds | M1, locks | M1, one after the other | A15, locks | A15, one after the other |
|---|---|---|---|---|
| First app (smaller test), longest piece of work in 45 seconds | 38.8 | 3.9 | 10.1 | 9.4 |
| Second app, longest piece of work in 25 seconds | 37.3 | 11.3 | 70.7 | 16.3 |
| Second app, 32 layers that fill the whole picture | 100 | 21 | 138 | 32 |

macOS ends a draw whose pixels take about 50 ms ([macos.md](macos.md)). With locks, 140 of 1,400 pieces of work took longer than that in the second app on the A15. In the first one on the M1, 271 programs gave
up waiting with locks, and what such a program draws can be missing. One after the other neither happened. No pixel was wrong in the pictures the apps checked (every seventh in the long tests), and no chip
reported an error.

A third small app drew two programs of ours, each once with this order and once without it. Without it nearly every picture had wrong pixels, on both chips. With it none had, on the M1 with Metal 4 as well. This,
too, was outside the game and on no Mac with an M1 or M2.

**It can be tried on every chip** with `WINMAC_HAIR_ORDER=1` and `WINMAC_HAIR_ATOMIC64=0`. Where the instruction is in use, `WINMAC_HAIR_ORDER` does nothing. The log says once whether it is on, then how many
programs go in order and how many keep their locks. A few keep them: programs that calculate and do not draw, one that needs the old value, and draws with several samples a pixel or into several layers.

**On an M2, `WINMAC_HAIR_ATOMIC64=1` is only for a try** (`./Start.command trial atomic64`). By Apple's table an M2 has the instruction under macOS, and Apple's compiler makes a small program with it for an M2
and an M2 Pro (tried without such a Mac), but nobody has run it on one. So the game builds that small program first. If that fails, the chip goes on drawing the layers one after the other, and the log says why
behind `WINMAC_HAIR_ATOMIC64=1 does nothing`. An M1 does not have the instruction.

## 6. Picture and speed

| Variable | Default | Effect |
|---|---|---|
| `WINMAC_FIDELITYFX_METALFX` | `temporal` | `spatial`, `bilinear`, or `0` for the title's own upscaler |
| `WINMAC_METALFX_EXPOSURE` | `0.05` | The exposure MetalFX's temporal upscaler is told, 0.01 to 100. By it MetalFX weighs bright against dark. A title can leave it to the upscaler to find the exposure. Then it hands over the light as the scene has it, by day far above what a screen shows, and up to version 2026-12-29 HybridMac said `1` all the same: MetalFX took much of a sunny scene for glare. Measured without the title on ten pictures in a row (M5 Pro, 1280x720 to 1920x1080), against the most exact picture that can be made of them: the difference is 2.43 with `1`, 1.76 with `0.2`, 1.69 with `0.1`, 1.67 with `0.05` and 1.69 with `0.02`, and bright walls get back the 2 to 7 % of their light that they lost. Small bright things in the dark, such as lit signs behind leaves, keep more of their light too, and steadier. A title that does not leave it to the upscaler says that `1` is right, and there it stays. A number here goes for every title. FSR 4 finds the exposure by itself where the title leaves it to it. Costs nothing. `1` is as before |
| `WINMAC_METALFX_MOTION_SHARP` | on | MetalFX only: what moves is sharpened, so that the picture is nearly as sharp while you walk or drive as when you stand still. MetalFX gathers a picture over time, and what moves comes from between the points of the last picture, so it is mixed anew every time. Measured on the same walk with both, 1280x720 to 1920x1080: where nothing moves MetalFX shows as much fine detail as FSR 4, and where something does a fifth to a quarter less, nearly all of that from 0.3 points of the screen per picture on. So the sharpening begins at 0.03 points per picture and is all there at 0.3. It goes by the light of a point, which gets no lighter or darker than the points next to it, and leaves its color alone. The light is times the exposure MetalFX is told (`WINMAC_METALFX_EXPOSURE`), so a wall in the sun gets as much as a street at night. What stands still is not touched, to the last bit, and neither is a point whose motion the game does not know. Nor are rims, hair, leaves and wires in front of something that goes another way: MetalFX is not soft there, it shows raw points, and those would only flicker more. FSR 4 and the spatial scaler never get it. All of this was measured with the scaler macOS has for an M1 to M4 and for an M5 with up to 19 GPU cores. For an M5 Max, and for an M5 Pro with 20 GPU cores up to 4,096,000 points, it has another one (the log names it: `MetalFX temporal scaler created ... kind=...`), and how soft that one is in motion nobody has measured. So its picture stays as it comes, the log says so once, and a number switches the sharpening on there, too. `0` is off, `0.1` to `1` the most a moving point gets (`1`). With `WINMAC_METALFX_SHARPNESS` (Sharpness in the window) the larger of the two counts at every point; a `0` there is none at all. On the Metal 4 path MetalFX writes straight into the game's picture without this, so it takes a pass and a picture of its own more (17 MB at 1080p, 29 MB at 1440p, 66 MB at 4K); on macOS 15 the pass is there anyway. Measured in the game at 1280x720 to 1920x1080 on 49 pairs of pictures, one with it and the very next one without: while walking 10 to 16 % more fine detail, while standing none more or less. Measured at 1080p on an M5 Pro where hardly anything moved: 0.19 ms a picture. Where all of it moves it is reckoned, not measured: 0.2 to 0.3 ms on an M5 Pro or M4 Pro, 0.5 to 0.8 ms on an M1, and most of that is reading and writing the picture once more. The session log says once what it does (`what moves is sharpened by up to ...`). `WINMAC_METALFX_MOTION_SHARP_BEAT=<seconds>`: in turn so long with it and so long without, to compare; the log says when. `tools/macos/tests/mfx-motion.sh` runs the whole pass on the processor |
| `WINMAC_METALFX_DROPS` | on | MetalFX only, on macOS 26 or later: raindrops no longer leave small grey boxes in the picture. A drop is one or two points wide and falls by dozens of points from one picture to the next. MetalFX fetched all that is within two points of it from where the drop had been, far away. With this it gets a depth picture of its own, in which something that thin and that fast is as far away as what is behind it. Seen in ten recorded pictures of a shower, with the camera at rest: nothing else in the picture changes. Anything else that is as thin, nearer than 20 metres and goes fast along itself is treated like a drop, too: sparks, or a wire along the road one drives on. How that looks in a drive nobody has compared yet. At 1280x720 it takes 0.09 ms a picture on an M5 Pro (measured), about 0.3 to 0.5 ms on an M1 (estimated), and 4 MB. `0`: as before. `WINMAC_METALFX_DROPS_BEAT=<seconds>` switches it on and off in turn, to compare |
| `WINMAC_METALFX_DIRECT` | on with an M2 or newer, off with an M1 | MetalFX only, on macOS 26 or later: the upscaler works inside the picture's own order, as FSR 4 does. Up to version 2026-12-29 it was an order of its own on an older queue, and every picture was cut in two around it. Measured in the game on an M5 Pro at 1280x720 (8,600 pictures): the upscaler works for 0.36 ms, and the chip stood still for another 2.3 to 2.7 ms a picture, waiting for the two turns. What it draws is the same, byte for byte (measured on ten recorded pictures on an M5 Pro, and on 240 in every size on the A17 Pro of an iPhone, whose graphics cores are of the same kind as those of an M3 and M4: there a picture took 2.0 to 2.5 ms less). The network in its middle runs on the Neural Engine, and there the chip waits for that in the middle of the picture. I have not seen it wait for nothing yet. If it ever does, I expect a picture that stands still for about four seconds, without an error. An M2 Max and an M4 Pro have run it in the game (logs of players). An M1 has never run it at all, so there it is off until you turn on **Experimental faster MetalFX** on the tab **Picture**, or set `1`. `0`: an order of its own, as before; so it is with `WINMAC_METAL4_QUEUE_BARRIER=1`, too, after the third error of the graphics chip in an order with the upscaler in it (each less than two minutes after the one before; with an M1 to M4 after the first one), as soon as the chip took two seconds or longer for such an order (both until the game ends, and the log says so), and on an M5 Max or an M5 Pro with 20 GPU cores (that one only up to 4,096,000 points, not at 4K): macOS gives these another scaler, a part of which works on a queue of its own, and a picture that waited for that on the chip could stand still for seconds. The log says so once. Which way it was stands at the end of its line `MetalFX temporal scaler created`: `way=inside` or `way=beside`. `WINMAC_METALFX_DIRECT_BEAT=<seconds>`: where it is on, so long with it, then so long without, in turn |
| `WINMAC_CLOUD_MOTION` | `1` from HybridMac's window, else off | `1`: near clouds flicker less when you fly past them. A game's motion picture holds only the turn of the camera for the sky, clouds included, so the upscaler looks for a near cloud in the wrong place and its noise comes through. Some games keep the clouds' own motion for themselves. With `1` your Mac looks for the program that does so among the game's, by what it does; nothing about the game is stored here. The upscaler and MetalFX frame generation then get that motion where a cloud hides what is behind it (AMD Redstone finds the camera by the game's own, and keeps it); the game's own picture is not touched. If no program fits, or more than one, every picture is as without the switch. The session log says once what was found, and every three minutes in how many pictures it worked. Two small passes, 0.06 ms a picture on an M5 Pro, measured outside the game; MetalFX and FSR 4, Metal 4 only. `<program>:<root parameter>:<byte offset>:<byte offset>` names the program (its hash from the session log) and the two places in its table by hand, to compare. `WINMAC_CLOUD_MOTION_BEAT=<seconds>`: in turn so long with it and so long without, for comparing in one flight; the session log says when |
| `WINMAC_M4_LODBIAS` | `1` from HybridMac's window on an M5 or later, an M4 Pro and an M4 Max, else off | `1`: a texture is read at the finer level that the title's samplers ask for (seen in session logs: half a level, and one and a half). For an M5 and later the shaders are converted without it, so without the switch textures are softer there than the title wants them; with it the Metal sampler adds it. Up to an M4 the converted shaders add it, but not where a program says itself how far apart its samples are, as many programs for the ground do, and not in compute shaders. So the switch is on there too if the driver says that a sampler can hold the value: in macOS 27.2.1 on an M4 Pro and an M4 Max, not on an M1 to M3 or a plain M4 (read in the drivers; nobody has looked at it on such a Mac yet). The shaders then add nothing. Checked outside the game on an M5 Pro, with the shaders converted as for an M5 and as for an M6 (`tools/macos/tests/sampler-bias.sh`): the same levels as up to an M4 where a pixel shader picks the level by the distance, and also in compute shaders and where a shader gives the gradients itself, which the shaders up to an M4 leave out. Finer levels take longer to read. In a small test that only reads textures, half a level made that 0 to 10 % longer and one and a half 5 to 29 %; what it costs in the game is not measured. Textures can also flicker more in motion. No shader changes. The log says for each value the title asks for who adds it |
| `WINMAC_SECOND_LODBIAS` | `full` from HybridMac's window, else off | `full` or `half`: textures are read at the finer level that the title asks for in a second place. A sampler of the console's has two values that move the level, and D3D12 knows only one of them, so the other was left out: in the original, and up to version 2026-12-28-5 here. A title that draws a smaller picture than it shows asks with it for the detail of the larger one, and without it lettering, cloth and roads are as soft as the smaller picture. What the log showed was exactly the value AMD recommends to go with its upscalers at that ratio of the two sizes. The switch goes with every output and every chip. Our logs show the value only for an output of 1920x1080 so far; the title draws at two thirds of its other outputs too, and the value for that is the same. `full` adds all of it to the first value, `half` half of it. From an M5 on it needs `WINMAC_M4_LODBIAS=1` as well, which HybridMac's window sets; up to an M4 the shaders add it. Finer levels take longer to read (the row above has numbers for that). Somebody played for 15 minutes with it on an M5 Pro, without an error, and pictures with as many draws took the chip about as long as in an earlier session without it, within about 1 ms of 35. Those were two different drives, so that is a hint and no measurement, and on an M1 to M4 nobody has looked at it yet. Fine patterns, such as grilles, cloth and grooves in a road, can flicker or show rings: `./Start.command trial soft` leaves it out until the next update. The console can leave the second value out for single textures. A Mac's sampler does not know the texture, so those get it as well. With `WINMAC_FIDELITYFX_METALFX=spatial` or `bilinear` `half` is the better start, because these do not gather detail over several pictures. No shader changes; it is read at the start. The session log says what the title asks for (`the title's samplers so far`) |
| `WINMAC_ANISOTROPY` | `4`, `8` or `16` from HybridMac's window, by the chip (section 5), else the title's own | `8` or `16` (2 to 16): where the title reads a texture with several samples because it is seen at a low angle, such as the road ahead, it takes at least so many. That keeps such surfaces sharp farther away. Where the title asks for more, that stays. Samplers that do not filter this way are left alone, and so are those that compare or look for the smallest or largest value. The ones inside the title's shaders count too. Of the title's own samplers of this kind some take only 2 or 4 samples. In a small test on an M5 Pro with stripes seen at a very low angle, 2 % of their contrast was left with one sample, 85 % with 8 and 97 % with 16. It takes graphics time only where a surface is seen at an angle; how much in the game nobody has measured yet. `./Start.command trial soft` leaves it out until the next update, together with the row above. Native Metal backend only. No shader changes; it is read at the start |
| `WINMAC_ANISOTROPY_EXACT` | off | `1`: `WINMAC_ANISOTROPY` is the number for every sampler that filters this way, also where the title asks for more. Samplers that the title gives a single sample keep it. No shader changes; it is read at the start |
| `WINMAC_HEAT_HAZE` | the title's | `0`: no heat haze. On a hot, sunny day the title lets the air over the road flicker, and takes what stands behind it from a picture of half the inner size: from 1280x720 that is 640x360, so what is far away looks soft and wavy. Measured on one M5 Pro in the streets, with a view of about 300 m: no difference in the picture, and no time saved that could be measured. Not measured on long, open roads. No shader changes |
| `WINMAC_DISTANCE_BLUR` | the title's | `0`: what is far away is not softened. The more haze there is between the eye and a thing, the more of it the title takes from a picture of half the inner size, or a smaller one. The haze itself stays. Measured on one M5 Pro: from the air, with a view over kilometres, about 10 % more fine detail in the picture; in the streets, with a view of about 300 m, no difference; no time saved that could be measured. No shader changes |
| `WINMAC_DEPTH_OF_FIELD` | the title's | `0`: nothing is out of focus, not in cutscenes either. Not tried in the game yet; it saves about 0.01 ms. No shader changes |
| `WINMAC_VIGNETTE` | `1` | `0` to `1`: how much of the title's darker corners there is, `1` as the title does it, `0` none. The title multiplies the picture with a colour that gets darker towards the corners. Below `1` the last program for the picture gets its own copy of the title's constants, with that colour nearer to white; the title's own are not changed. The title also uses it for edges with a colour, such as red: the more colour there is in it, the more of it stays. At `1` nothing is recorded or copied. Where the title itself has none, nothing changes: the F10 menu says so, and the log once. Not tried in the game yet. If this version of the title has other programs for it, everything stays and the log says so. No shader changes; the F10 menu changes it in the game |
| `WINMAC_AIR_FULL_PICTURE` | `1` | What is far away and in haze comes from the whole picture. The title takes it from a filtered one of half the size: on the console up to 1280x720, here from 1280x720 only 640x360. So it counts where the inner size is below 2560x1440, and from there on the title's way stays. The whole picture has no filter, so a little haze softens nothing behind it any more, not even as much as on the console. Where there is a lot of haze, the title's coarser picture comes in as always. The flicker of hot air is the title's too: it comes from a second picture of half the size, which the title needs as it is for other passes. It costs one copy of the picture, and memory for it (7 MB at 1280x720), and only while the blur of the distance is there. `0`: as the title does it. No shader changes |
| `WINMAC_METALFX_FG` | `0` | `1`: MetalFX frame generation. Off in this fork unless you ask for it |
| `WINMAC_HYBRID_MENU` | `1` | How the F10 menu looks. `0`: the plain text panel of earlier versions |
| `WINMAC_MENU_LOOK` | off; `light` or `dark` once somebody chose it at the top of HybridMac's window | Whether the F10 menu is light or dark. Without it, it is as macOS is |
| `WINMAC_REDSTONE_FG` | `0` | `1`: frame generation by AMD Redstone, instead of MetalFX when both are asked for. Only with `WINMAC_REDSTONE_ROOT`, and only with `WINMAC_FSR4=412`. It makes pictures of 1920×1080, 2560×1440 and 3840×2160, in 16:10 of 1920×1200, 2560×1600 and 3456×2160, and in 21:9 of 2560×1080, 3440×1440 and 3840×1600, each out of a third of its size or more. What it can make stands in the folder's `plan.json`; at any other size MetalFX makes the pictures, where the Mac has it, and the log names the sizes Redstone has. 3840×2400 and 5120×2160 are too large for the network it uses. On an M5 Pro one takes 2.0, 3.2 and 6.5 ms at the first three sizes, and Redstone's memory is 92, 106 and 149 MB (measured without a game). For the other six, 2.2, 3.5, 5.9, 2.5, 4.1 and 5.0 ms and 94 to 142 MB are calculated from that, not measured |
| `WINMAC_REDSTONE_ROOT` | none | The folder that Setup makes from AMD's file (`redstone.json`, `plan.json` and what they name), as a full path. With it F10 can switch to Redstone while the title runs |
| `WINMAC_REDSTONE_MATH` | `auto` | How Redstone computes. `auto`: with the neural cores of the M5 family where macOS and the files allow it, else the way for M3 and M4, or the one for M1 and M2. `strict`: without the neural cores. `portable`: the way for M1 and M2, on every chip. Both are for comparing. The log names the way behind `AMD Redstone 1280x720 -> 1920x1080 made in the background`, with the sizes of that start |
| `WINMAC_REDSTONE_LINEAR` | `1` | Redstone reads colors between the pixels. `0`: the nearest pixel, as in AMD's Vulkan version. Costs the same |
| `WINMAC_REDSTONE_CLEAN` | off | `1`: a last step of our own for Redstone in place of AMD's, to try. Only at 1080p rendered at 1280×720; at any other size AMD's own is taken, and the log says so. It looks up with the full depth and motion what is covered or comes into view, and takes it from the picture that shows it; near the border of the screen, and where the light on it is another, AMD's network alone makes it. Thin wires and still things come out better, but at speed it leaves hard edges behind the car you follow, which AMD's own does not. For more graphics time |
| `WINMAC_REDSTONE_NEURAL` | with AMD Redstone `1` from the M3 on, off with an M1 or M2 | `1`: the two networks of Redstone run on the Neural Engine instead of the graphics chip. **Redstone on the Neural Engine (experimental)** in the window sets it, as long as AMD Redstone is chosen. They take most of Redstone's time there. In the game on an M5 Pro the graphics chip was left with 1.4 ms a picture in place of 2.6 at 1920×1080 and 1.9 in place of 3.9 at 2560×1440, and the made picture was done 8 and 11 ms after the chip began with it (measured). At 3840×2160 it was 2.4 in place of 6.8 and 21 ms, without a game. An M3 or M4 should gain more, since the networks take longer on its graphics chip, but I have not measured that. The Neural Engine reads other files than the graphics chip: a folder `neural` inside `WINMAC_REDSTONE_ROOT`, for each size of its own (22 MB). HybridMac writes the one for your output before the first start with it and tests it on your Mac, and again after an update of macOS; by hand it is `python3 tools/einrichten/einrichten.py neural 2560x1440`. Without it, at another size or if the test did not go well, all stays on the graphics chip, and the log says why. So it is if macOS has not opened the networks after 30 seconds, and there is no way over the Neural Engine for a bridge that runs under Rosetta. The title goes on with its next picture meanwhile. The title's own picture waits for the made one ahead of it, but only as long as the title's own pace has room for that: a made picture that would come later is left out. And long before it is late, the gaps on the screen get uneven: a window has three pictures to go round, and the made one only gets its own when the title's picture ahead of it shows. So the Neural Engine is only used while the title is slow enough for what both networks take, in Setup's test and lately in the game, whichever is more: with 9 ms up to 30 frames a second, with 14 ms up to 20 (simulated, not yet seen in the game). In a faster scene the graphics chip makes the pictures and nothing is lost, and the log says so. Beside a busy graphics chip and a busy processor both take 5.2 ms on my M5 Pro at 1920×1080, 8.3 at 2560×1440, 11.3 at 3440×1440 and 19.3 at 3840×2160 (measured, imitated without a game), so that is up to about 48, 32, 24 and 15 real frames a second. Whoever leads a picture through has a deadline with macOS, as sound has: without that both waited for the game's own threads, and 6 to 9 of 100 pictures were late. A title that goes to and fro at that limit stays with the graphics chip for two seconds, and twice as long each time it happens again soon. `2` instead of `1` does without that rule, to see what it is like. After three late ones in a row, or more than 6 of 60, the graphics chip does it all again, and the Neural Engine gets another try after 5 seconds, or after twice as long as the last time if that was a little while ago, up to five minutes. Every minute the log says `AMD Redstone over the Neural Engine` and how many pictures came that way, how many were late, and what they took. Not with `WINMAC_REDSTONE_CLEAN=1`. That the networks can run there, and the first version that did, came from 6e656f73 (issue 73) |
| `WINMAC_WIRE_MOTION` | on | Only with `WINMAC_REDSTONE_CLEAN=1`: that step gets every pixel of the thin wires the bridge draws again at full size, so they stay whole in a made picture. `0`: off, for comparing |
| `WINMAC_METALFX_FG_CLEAN` | `1` | Motion-vector clean-up for frame generation; without that it does nothing |
| `WINMAC_METALFX_FG_PRESERVE` | `1` | The clean-up mends only the motion vectors the title left out and keeps the valid ones as they are. `0`: it spreads the nearest surface's over its edges too, which drags the road along behind a car |
| `WINMAC_METALFX_FG_GUARD` | `1` | Where the two real pictures agree and the one MetalFX made differs from both, their middle is shown. Keeps still things (signs, wires, the map) still; faint fine detail that moves can look softer in the made pictures for it. `0` shows them as MetalFX left them. Redstone's pictures do not need it |
| `WINMAC_METALFX_FG_MARKS` | on | Where the title hands its displays over as a picture of their own (a Series S does), the marks that go with the world, an arrow over a head or a button with a word beside it at a switch, are drawn half way on a made picture as well, instead of already where the next real picture has them: there they shake against what they mark. Only what stands alone, up to a quarter of the picture across and a sixth down, and moves as a whole. The map, a menu, a line that is being written, a number that counts and all that stands still are drawn as they are. Goes with `WINMAC_METALFX_FG_CLEAN`. What is not told as a whole is searched for: a hint up to two fifths of the picture across, one that touches something that stands, whose button is pressed or whose words change, and one that the edge of the picture cuts. It also finds them where the title draws its displays into its picture (Series X at 3840x2160). `0`: off, for comparing. `1`: without that search, to measure what it costs: up to version 2026-12-30-4 it was 0.1 to 0.2 ms of the graphics chip for each real picture with two at 2560x1440 on an M5 Pro, and 1.2 ms on an M6 (measured by a player). Its longest step takes a seventh to a tenth of the time since, and finds the same (measured with painted pictures and an otherwise idle chip: 1.3 ms before and 0.14 after with three things on an M5 Pro, 3.7 and 0.48 on the M2 of an iPad) |
| `WINMAC_METALFX_FG_SPACING` | on for the M5 family | Only without `WINMAC_METALFX_FG_PACING`. Below about 22 real frames a second: the real picture waits half the time between two of them behind the made one, corrected with the times at which the window showed them. Above that, and with `0`, the wait is a third of it, 14 ms at most |
| `WINMAC_METALFX_FG_PACING` | on | Every made and every real picture gets the time at which it is to show, half the time between two real ones apart, on the raster the screen really has: 8.3 ms in a window and 4.2 ms over the whole screen of a MacBook Pro. It follows the title at any frame rate and is made not to hold it up; where two pictures only just fit on the screen, it may still cost the title a few a second (worked out, not measured). On a screen of 60 Hz it lets go for ten seconds when the title stands at three pictures of the screen and the graphics chip has nothing to do for part of each: an M6 stayed at 20 a second for 44 minutes that way, and should come to about 25 (worked out, not measured). With `WINMAC_ANTI_LAG` the time the graphics chip waited for the window is not taken for the title's own, so that a heavy place does not leave the title slow behind it; a title that keeps up with its own frame rate has nothing to make up, and there the plan goes by that rate. Where the screen has no room for two pictures, the made one is left out: with a title that is faster than half of what the screen shows (more than 30 a second at 60 Hz), and for the two seconds or so in which macOS takes long to show anything. If macOS shows a made picture at its time although the graphics chip is not done with it, which the log of an M3 Pro says, the plan leaves 2.5 ms or more between the two from then on, and the log says `this screen does not wait for the chip`. The line `frame generation (5 s)` in the log says how well it went. If the chip waited for the window at half of all real pictures or more, and had time left, the session log says `limited by: the screen, with frame generation`. Costs about half the time between two real pictures of input delay. `0`: a made picture shows as soon as it is there, and the real one after a fixed wait, for comparing |
| `WINMAC_FG_LATE` | off, `1` from the launcher with AMD Redstone | `1`: while AMD Redstone makes pictures in between, both are drawn to textures of the bridge's own, and the window is asked for one of its three pictures only when there is something to show in it. So the networks may take nearly all of the time between two real pictures, not a third of it: at 3840x2160 the Neural Engine can make them at 30 real ones a second. The title is held up as long as before. It costs a copy for each picture that shows. Where two pictures just fill the screen, with 60 real ones a second at 120 Hz or 30 at 60 Hz, or where the title is a little too fast for two of each, each has a time of its own as well. Without that they queue up: at 61 a second and 120 Hz a real one then shows 22 ms after the call over the whole screen, not 38 to 59, and 117 pictures a second are new ones, not 88 (worked out). A title as fast as the screen has no room for made ones and is held as by the window, so its pictures do not queue up either. `2`: that way and the usual one in turn, ten seconds each, to compare them |
| `WINMAC_FG_PICTURES` | `2` | `3` or `4`, together with `WINMAC_FG_LATE` (3× and 4× under **Frame multiplier** in the window set it): while AMD Redstone makes pictures in between, up to so many are shown for each real one, itself with them. As many as the screen has room for: at 120 Hz four with 30 real ones a second, three with 40, and in between now four and now three, so that every picture of the screen is a new one; two from about 46 on, and three again below 43; at 60 Hz the same at half of that. With a limit of your own (`WINMAC_FRAME_HZ_SHOWN`) below what the screen shows it is the same number each time. The networks make one, the one in the middle, as before; those beside it come out of that one and the two real ones, on the graphics chip. All of them wait for the networks (`WINMAC_FG_QUICK`). So the first picture with the same input in it shows about 9 ms later than with two, and the real one up to 17 (measured at 2560x1440 with 4 and 24 to 29 real ones a second). Three with 30 a second cannot be evenly apart at 120 Hz. The times come from what macOS says about the screen and from when its pictures really show. A screen with a variable rate can keep to one step all the time, though macOS names a whole range for it, and a MacBook that saves power shows each picture for longer. The plan sees that within seconds and goes by it, and the log says so (`this screen shows a picture for … ms`). Up to version 2026-12-30-4 it held on to what macOS says there, so 3× and 4× fell back to 2×, some of them after minutes. It takes about 130 MB more memory at 3840x2160 with `3` and 230 with `4`, twice that with HDR (worked out). Where one is made all the same, the log says why |
| `WINMAC_FG_QUICK` | off | `1`: with `WINMAC_FG_PICTURES`, where the Neural Engine calculates, the first of several made pictures does without the networks. It is made out of the two real ones alone and is on the screen while they still run, so all of a row shows about 8 ms sooner (measured at 2560x1440 with 4). While you drive fast, a car right in front of the camera can be there a second time then, with its tail lights and its number plate, and the more so the fewer real pictures there are. That is why it is off: it was on in version 2026-12-30-2 only |
| `WINMAC_METALFX_FG_DISPLAYS` | `1` | The map, the icons and the text of the title are kept out of the made pictures and laid over them unchanged. `0`: they are computed along with the world, as before. If they cannot be told from the world, the bridge takes the whole picture by itself, and the log says so |
| `WINMAC_HDR` | off | `1`: HDR output with the native Metal backend. The title hears that the display shows HDR, up to 1000 nits or what the window's screen can do. Its picture comes in 10-bit PQ codes and goes to the window as linear light in 16 bits, fitted in one place to what the screen shows at that moment (ITU-R BT.2390); the interface, the counter and the notices are blended in light, with the white of macOS. Stays off with frame generation, unless `WINMAC_HDR_FG` is set, and on a screen that shows less than two and a half times its white, which is one that is not made for HDR. The log says `HDR:` and why |
| `WINMAC_HDR_FG` | off | `1`: with HDR, frame generation goes too, by MetalFX or by Redstone. Their pictures are made in 16 bits, in the title's own PQ codes, and a made picture goes to the window by the same programs and the same table as a real one. Only where the title hands its interface over as a picture of its own; where it draws it into its picture no pictures are made, and the log says so. Played for some minutes with Redstone, on one M5 Pro. With MetalFX it was only checked in saved pictures |
| `WINMAC_HDR_LOOK` | off | `1`: with HDR, dark tones and colours look as in the picture without it, and only the lights are brighter. The title draws its picture in PQ for a television. Its 8-bit picture goes to the Mac's screen as it is, by the curve of sRGB and in the screen's own colours, so there dark tones are lighter and colours stronger. The interface is laid over the picture in its own codes then, as without HDR. Also a row in the F10 menu, which changes it while the game runs. Compared with two pictures of one place, and looked at in the game for some minutes, on one M5 Pro |
| `WINMAC_HDR_HINT` | off | `1`: once, about 20 s into the first world drawn in HDR, two lines at the top of the picture say that HDR is on and where the title keeps its own settings for it. The launcher sets it until that happened on this Mac |
| `WINMAC_HDR_WHITE` | `203` | How many nits of the title are the white of macOS, 80 to 500. Lower makes the whole picture brighter. 203 is the reference white of ITU-R BT.2408 |
| `WINMAC_HDR_SCREEN` | the window's screen | `<now>:<at most>`, for tests: a screen by how many times brighter than white it gets, such as `1.2:16`. macOS is not asked then |
| `WINMAC_METAL_AMBIENT_RECIP` | on for estimated lighting | `1` computes the estimated lighting weights with reciprocals. Keeps all samples, with small rounding changes. Applies only to `WINMAC_AMBIENT=estimate`. |
| `WINMAC_AMBIENT_OPEN` | `0.55` for estimated lighting | How far the sky lights up what lies in the shade and sees much of it, `0`: not at all, as up to version 2026-12-29. How much of the sky a place sees comes from the picture, looked at in 576 blocks with one depth each. No single block shuts off more than a twentieth of the sky: in a tree a block is now a leaf close by, now the sky behind it, and without that limit dark patches came and went on trees while you moved. Worked out in a made-up wood at 19 pictures a second: the share of places on trees whose part of the sky changed by more than a fifth from one picture to the next went from 5.9 % to 0.1 %, and it is as bright as before. In 29 other places, streets, rooms and tunnels, the light stays as it was (`tools/macos/tests/ambient-leaf.sh`) |
| `WINMAC_METAL_AMBIENT_SHADE` | on for estimated lighting | `1` reuses reciprocals in the full-resolution estimated light pass. Keeps all 12 occlusion samples. Can be combined with `WINMAC_METAL_AMBIENT_RECIP`. |
| `WINMAC_METAL_AMBIENT_LARGE_GROUPS` | on for estimated lighting | `0` restores 8×8 groups. The launcher uses 32×32 groups for native estimated shading when the pipeline supports 1,024 threads. Falls back to 8×8. |
| `WINMAC_METAL_AMBIENT_UNROLL` | on for estimated lighting | `0` restores the compiler default. The launcher asks Metal to unroll the estimated lighting gather loop six iterations at a time. Keeps all 2,304 cells per point. |
| `WINMAC_METAL_RETINA` | `1` | Draws at the display's own pixels. `0` if you get a black window |
| `WINMAC_METAL_PRESENT_FILTER` | `nearest` | `linear` or `metalfx` scaling to the window, for a picture smaller than the window. A larger one is averaged down whatever is set here, except with frame generation |
| `WINMAC_METAL_ASPECT_16_9` | `1` | **Graphics → Aspect ratio** applies on the next launch. **Fit 16:9** keeps the picture centered in windowed and fullscreen modes with black bars where needed. **Stretch to fill** (`0`) uses the entire window, which can distort the picture. |
| `WINMAC_METAL_FPS_OVERLAY` | on | `0` hides the counter; `WINMAC_METAL_HUD_SCALE=1..6` sizes it. Without it that is `2`, on a 5K screen `3` and on a 6K one `4` |
| `WINMAC_METAL_NO_APP_NAP` | `1` | Keeps macOS App Nap away from the game's process only |
| `WINMAC_METAL_BUFFER_CACHE` | `1` | Keeps buffer view entries per recording thread while nothing moves; `0` off |
| `WINMAC_METAL_SYNC_SCRATCH` | off | `1` reuses empty descriptor vectors on each recording thread, up to 640 KiB per thread |
| `WINMAC_MIP_BANDS` | off | `1` splits large streamed 2D mip levels across the storage thread and up to three helpers. |
| `WINMAC_M4_HANDOFF_GATE` | `2` | Now and then the picture stood still for some four seconds while the graphics chip had nothing to do. The chip has several queues that take turns, and each time two of them were waiting for each other there. With `2` no queue waits on the chip for another one any more: what a queue gets goes there only when all it waits for is done. Each such turn takes about 0.15 ms longer, and 0.2 ms when all cores of the processor are busy (measured on an M5 Pro in a small test, not in the game). `1`: only the picture and MetalFX upscaling are held back until their frame is done. That was not enough, an M5 still stood still. `0`: all of it waits on the chip as before. If the chip has had nothing to do for half a second and something is still missing, or after three seconds at the latest, it waits on the chip with `1` and `2` too, and the session log says so. When the chip drops out, a signal between the queues can get lost with the work it stopped. The picture then stood still for up to five seconds more, in the logs of an M4 Pro and an M4 Max. With `1` and `2` such a signal is told as soon as the chip has done all else, after a tenth of a second. While the chip itself stands (`WINMAC_M4_WAKE` tells), or its main queue still works on something, nothing is handed over early, for up to 11 seconds: macOS lets go of such a chip after ten |
| `WINMAC_M4_TURNS` | off; `2` on an M3 or M4 | With `1` the chip's main queue gets a piece of work only when the one before it is done. Without it, several lie there one behind the other. `2` does that only for the work with ray tracing programs and for the two pieces behind it. On an M3 or M4 the chip stops now and then in that work or right behind it, and nobody knows why. A small program of another project stops an M4 Max in the same way, and this helped there most. Whether it helps in the game is not known yet. What it is made for: while the chip works on one of these pieces, no other of this queue lies behind it there, so none should be lost along with it. Nobody has seen that in the game yet. The price is a short pause between two pieces: 0.15 ms, measured on an M5 Pro with work of our own. In the game `2` cost 0.8 ms a frame with MetalFX frame generation and 1.3 ms without, in two short sessions on an M5 Pro that got everything an M4 Pro gets. With `1` it is about 2 ms (calculated). The session log says once a minute what it really is. It needs `WINMAC_M4_HANDOFF_GATE=2`. If a piece of work takes longer than macOS allows, which is about 10 seconds, the next one goes there all the same, and the log says so. `0`: off |
| `WINMAC_M4_WEITER` | `10` | So many times a minute the chip may drop out and the game goes on, if the chip does. With more, or if nothing gets done any more, the game ends and the session log says why. Up to 20. Textures that were on their way to the chip in the work it lost are sent again, some of them a few pictures later; the rest of that work is missing until the game draws it anew, mostly in the next picture. `WINMAC_M4_WEITER=0` ahead of `./Start.command` ends it at the first error |
| `WINMAC_M4_NEW_QUEUE` | `20` | When two errors come close together, macOS sometimes runs nothing more of the game's main queue: whatever it gets comes back at once with an error. The sessions of players on an M1 Max, an M4 Pro, an M4 Max and an M6 ended that way. With this the game goes on with a new queue, up to so many times a session. What the old one still had is lost, so a picture may be wrong for a moment. It was tried with made-up errors only, nobody has seen it behind a real one yet. The second queue, which builds the structures for ray tracing, gets a new one as well: on an M4 it began nothing more less than a second after an error, without saying so, and the picture stood still until the emergency brake ended the game. If its next piece of work may begin and has not for 1.5 s, while the chip does other work, a new one takes its place. Rays hit nothing from then on, until the game is started again. If the new one stops too, the main queue builds the structures. This was tried with made-up queues only. `0`: off, for both |
| `WINMAC_M4_FSR4_BLAME` | off; `1` on an M3 or M4 | When the chip has lost three pieces of work with FSR 4 in them, each less than 3,600 pictures after the one before, MetalFX takes the place of FSR 4. It used to count whatever the chip had stood in. FSR 4 shares its piece of work with the end of the picture, and programs trace rays there. In the logs of four players with an M4 Pro or M4 Max the first piece of work that each dropout took had such programs, 201 times out of 201 (counted), and three of them went on without FSR 4, for nothing: the dropouts went on as well. With `1` it counts only if the time marks say that the chip stood in FSR 4, or, where there are no marks, if nothing in that work traces rays. It does not count if macOS never let the work begin, or if other work was lost within the two seconds before. With ray tracing on the marks often say nothing, and nobody would notice if FSR 4 were to blame after all. Then every dropout would take work with FSR 4 in it, though, and in the logs of five sessions only 3 to 5 of 58 did (counted). So the fourth dropout in a row that does counts in any case, and it is enough by itself. If the marks named FSR 4 in two of the three, it stays off until the game ends, as before. If not, it comes back after ten minutes, once nothing was lost for a minute, and then a single one is enough to end it for good. As long as the chip loses nothing, this does nothing. `tools/macos/tests/fsr4-blame.sh` checks it without a graphics chip. On an M3 or M4 nobody has seen it at work yet |
| `WINMAC_M4_WAKE` | `50` | Milliseconds. A second net for the same thing: if work is open and none has finished for this long, macOS is made to look at the chip again, at last with tiny tasks of its own. If the picture still lies there after 300 ms although it may begin, and the chip has done all of those tiny tasks, the game's next frame no longer waits for it. macOS does the same by itself, but only after four seconds. A few pictures can be wrong then. If that was needed three times and the queue that shows the pictures has finished nothing in between, it is at its end. In the log of an M4 Pro that was so after a dropout: the picture stood still for good while the rest of the game went on. Then the emergency brake ends the game after six more seconds. `WINMAC_M4_OLD_QUEUE_TEST=<n>` plays that in the game: from its n-th piece of work on, this queue gets nothing more. If the chip has not done the tiny tasks, it may be busy or stuck: then nothing is changed. The session log says each time what was done and how long it took. After 300 ms it also says once what kind of stop it is: `the chip stands` (none of the tiny tasks came back), `a queue waits` or `the chip works`. If the chip stands, the emergency brake gives it 12 seconds instead of 6 before it ends the game. `0`: off |
| `WINMAC_WATER_FLOW` | `1` | The maps of pools and rivers go into the memory that the game's own code reads. It takes the current from them. With `0` it finds only zeros there, which it takes for a strong current, and swimmers and cars are dragged to one side |
| `WINMAC_CONSERVATIVE_RASTER` | `cells` | The game sorts its lamps into cells of the screen, 32 pixels wide, and asks for every cell a lamp touches. Apple's chips only draw the cells whose middle it covers. The others stayed dark, and which ones changed as you moved. `cells`: they are drawn as well, about 0.1 ms a frame on an M5 Pro by day, measured. At night, with more lamps, it can be more: not measured yet. `wires` does the same for thin wires and rails in the depth of the picture, `1` does both, `0` neither |
| `WINMAC_M4_GRID_LAYERS` | not set | The same cells, but worked out sooner. The chip gives each piece of 32 x 32 cells to one core, and at 720p the cells are two such pieces: two cores did it all, however many the chip has. With `16` each drawing goes to one of 16 layers, and every layer has pieces of its own. Which lamp reaches which cell stays the same to the last bit. In a test of my own a pass like the game's took 0.10 instead of 0.47 ms on an M5 Pro, 0.23 instead of 0.92 on the M2 of an iPad and 0.15 instead of 0.64 on the A17 Pro of an iPhone (measured) (`tools/metal/bridge/lamp-grid.h`) |
| `WINMAC_REFERENCE_FIX` | `1` from HybridMac's window, else off | `1`: a fault of the game's own does no harm any more. Each person, vehicle and thing has a list of all that refer to it, and all of these lists share one table. When a thing goes, its list is given back, and when something that refers to it goes, its one entry. The game does both on several threads at once, and where something that refers to a thing goes, it looks whether that is still there before it waits for the others and not after it. If the thing went in between, the same entry is given back twice: the game reads at address 8 and crashes. That is how it ended on a MacBook Air M5 (#185): the entry it gave back was no longer in use. With `1` it asks once more when nobody else can change the table. If the entry is gone by then, nothing is done, the log says `references: an entry was to be given back that was no longer there`, and the report how often that was (`Caught`). A test program of mine does on purpose what goes wrong there: without `1` the game crashed at the first one, at the same place as in #185. With it, it went on through 630 of them in 95 seconds of driving, and of 480,000 calls no other was caught (measured on an M5 Pro). On an M1 to M4 nobody has played with it yet. If the game crashes there and did not before, start it once with `./Start.command start --set WINMAC_REFERENCE_FIX=0`, and send me both logs. Not every crash with code 5 is of this kind: of those I have the logs of, only this one |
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

For a pass that draws, the first part also says how many draws the chip was given in it and how many percent of them run a mesh program, and above it stands the sum of all passes. A draw that takes
its numbers from memory counts as often as it may draw. That matters on an M1 or M2: they have no hardware of their own for mesh programs.

Each number is the median over the four minutes. The rows are named by checksums HybridMac makes itself, and by their kind: draw, compute, ray tracing structures, copy,
upscaling. No name from the game is in it. On top stand the chip, its cores, macOS, the version, the size of the picture, the upscaler, and how much of the time of the
chip the passes cover.

On an M3 or M4 the one frame in 31 that is measured program by program also makes a dropout likelier, by what was counted above about one in 32,000 frames of play (worked out).

It costs roughly 3 ms a frame. That is calculated from what its parts cost on an M5 Pro, nobody has measured it on an M3 or M4. So the frames per second of such a benchmark are too low, and the result says so:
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

Each start from HybridMac's window has a fresh copy of the Wine profile, so this file is gone after the game. The starter keeps what was changed in it: `frame_generation`, `anti_lag`,
`first_person` and, unless the display of macOS is on, `frame_counter` go into the window's own settings. The other options go into `f10.json` in
`~/Library/Application Support/WinMac-Hybrid`, and from there into the next `settings.ini`. `default` in the menu takes a line out again, and so does deleting that file. The
benchmark neither reads nor changes any of it.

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
