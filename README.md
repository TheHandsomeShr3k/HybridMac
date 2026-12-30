# HybridMac

**HybridMac is a modified fork of [WinMac](https://github.com/sahib453/WinMac) v0.1.1 (GPL-3.0-or-later)**, a compatibility layer that
runs an Xbox Series title on Apple Silicon Macs from files you supply. The original is the work of its authors; the changes here were made in
December 2026 and are listed in [NOTICE](NOTICE). This fork is not affiliated with them, nor with any game developer, publisher or platform
holder. Until 24 December 2026 it was called WinMac Hybrid; its folders keep that name.

**There is no game in here:** no files, no shaders, no code of one. You need your own copy. What the source knows about the game's program
are positions in it, the layout of some of its data, a few bytes to compare and the names of some of its shaders, all as in the published original.
The one save in here was made by playing. It is for the benchmark only, so that every Mac measures the same place.

## Install

**[Download HybridMac.dmg](https://github.com/TheHandsomeShr3k/HybridMac/releases/latest/download/HybridMac.dmg)**

1. Open the file and drag **HybridMac** onto **Applications**.
2. Open it there. The first time, macOS does not open it, because HybridMac is not registered with Apple: click **Done**, then go to
   **System Settings > Privacy & Security**, scroll down and click **Open Anyway** ([Apple about it](https://support.apple.com/guide/mac-help/mh40616/mac)).
3. Click **Install**. The window lists every download before it starts, does the work, and says when it is your turn.

**You already have HybridMac?** Do not download it again. Open it and click **Check for updates**, then **Update**. The download only sets HybridMac up;
where that is done, it opens the version that is there. Since the fifth version of 26 December 2026 it also looks by itself when you open it, and says
what changed and whether that is recommended for your chip. It never installs an update by itself, and [you can switch the search off](GUIDE.md#updates).

It needs a Mac with Apple silicon, **macOS 27** and 16 GB of memory (24 GB for Series X). Up to 25 December 2026 there was a second version, Classic,
which ran through Rosetta and was meant for older macOS. It is gone: only the Hybrid is left.

It builds the program on your Mac: about 6 minutes on an M5 Pro (added up from its parts), plus up to 5.6 GB of downloads on a new Mac. After that: **Choose game…**,
**Make native** (once per Mac, 27 minutes on an M5 Pro), **Start game**.

Three things only you can bring:

- your own copy of the game: the folder with its `.exe` and `shaders.rpf`
- [Apple's Game Porting Toolkit](https://developer.apple.com/games/game-porting-toolkit/), free with any Apple account. The window opens the page; take the
  newest version (tested with 4.0 beta 4, older ones can lack parts) and leave the file in Downloads, Setup finds it there
- the password of an administrator of this Mac. macOS asks for it when you click **Open Anyway** and when Homebrew is installed; HybridMac never does

Everything else Setup gets or builds itself, Wine included. More about each step: [GUIDE.md](GUIDE.md).

**The download is new since 25 December 2026.** I went through it with a stand-in for everything it loads, not yet on a Mac that had nothing. If it
gets stuck on yours, this line in **Terminal** does the same, and an issue on GitHub helps the next one:

```sh
/bin/zsh -c "$(curl -fsSL https://raw.githubusercontent.com/TheHandsomeShr3k/HybridMac/main/install.sh)"
```

You can read it first: [install.sh](install.sh).

## What is different

| Version | What runs how |
|---|---|
| **Hybrid** | Only the game and `winmac.exe` are translated from x86-64. Wine, sound, and everything that drives the graphics chip run natively on ARM64. Needs macOS 27. |
| **Original** | The published WinMac, untouched, next to it. Only if you set it up in Terminal: `tools/update/update.py original install`. There everything runs through Rosetta 2. |

On top of that: less work per frame for processor and graphics chip, a guard that closes the game before a hanging graphics chip freezes the
whole Mac, steadier sound, and a small notice in the picture while shaders are being prepared. The guard is always on; most other changes
have a switch.

On M1 to M4 with 16 GB of memory or more, some small textures have empty memory behind them, because an M4 was seen to write past their end.
That costs several hundred MB, with 16 or 18 GB about 80, and changes nothing in the picture (`WINMAC_METAL_ATOMIC_ROOM` in [docs/tuning.md](docs/tuning.md)).

Frame generation is there too: Apple MetalFX or AMD Redstone makes one picture between every two real ones. The game gets no faster by it. It is off until
you choose it. Only on an M5 or newer, at 1080p rendered at 1280 × 720, it turns itself on, once, as soon as Setup has got AMD Redstone, unless you have
set it yourself in this version. You can turn it off. In one test drive with MetalFX on an M5 Pro the screen showed 49 pictures per second instead of
27, and 25 of them were real. Fast pans showed streaks.

In the game, HybridMac's own menu (F10) can quit it. With the title notes that Setup can get, F7 switches to the first-person view that the game has of its
own, and the game's hints show PlayStation's buttons or the keys of your keyboard instead of the Xbox buttons, whichever you play with.

HDR is on by itself where your screen can show it, as the built-in one of a MacBook Pro. The game then draws for an HDR screen, and lamps, the sun and the sky
can shine brighter than the white of macOS. How bright they get you choose in the game itself, under Settings, Display, HDR calibration. Menus and signs over
the picture keep the usual white, and the picture follows what your screen can show at the moment. It goes together with frame generation. A switch on the tab
**Picture** turns it off. I looked at it for a few minutes only, on the screen of one M5 Pro.

New on the tab **Picture**, with both consoles: a picture of up to 4K (4K from 24 GB of memory on), the size the game renders at, native for 1080p and 1440p, and
a frame rate above the 30 the game asks for itself. Leave them alone, and everything stays as it was. So far they ran in short tests only, with nobody at the
controls, and the limits of 40 and 60 not at all. More pixels cost time: on an M5 Pro native 1080p and 4K rendered at 1472 × 828 both gave about 24
frames per second, 4K rendered at 1080p about 20, and native 1440p about 17. And if your graphics chip cannot keep up, every output can be rendered at less than the
usual 1280 × 720, down to 960 × 544: softer, with little more than half the pixels. On an M5 Pro that gave 9 % more frames per second on the same walk (measured). HybridMac recommends it for a plain
M5, for every M3 and M4 below the Max, and for an M1 or M2 with up to 20 graphics cores.

## How it goes

1. **Setup** checks this Mac, shows one list of what it would download (what, from where, how big) and asks once. It builds everything else here.
   Details: [tools/einrichten/README.md](tools/einrichten/README.md).
2. **Choose game…** and pick the `.exe` of your own copy.
3. **Make native.** Your Mac translates the game's shaders for exactly its graphics chip. This runs once per Mac and took about 27 minutes on an
   M5 Pro; you can stop it and go on later. The result stays on that Mac. After an update click it once more, on the tab **Shaders**: it adds only
   what is new. Where the game needs the new ones it waits, and the big button is **Make native** until they are ready.
4. **Start game.** The profile that suits this Mac is preselected: [tools/starter/README.md](tools/starter/README.md).

The window has six tabs. It opens with **Game**, where steps 2 to 4 are. **Controls** shows what each button of your controller and each key does, and lets
you change it. The others are **Picture**, **Shaders**, **Performance** and **This Mac**.

**Benchmark…** on the tab **Performance** measures how fast your Mac is: 4 minutes with the same save and the same settings as on every other Mac.
[How it works](GUIDE.md#benchmark).

Later, open **HybridMac** in your Applications folder. [Where everything is, and how to remove it](GUIDE.md). Everything also works in a terminal:
`./Start.command --help`.

`git clone`, GitHub Desktop and a downloaded ZIP work too: double-click **`Start.command`** in the folder. With a ZIP, macOS may refuse to open it that
way, and the first update has to load the history first, so the download above is the better way.

## On another Mac

The same again. Setup, shaders and profile are made anew for that Mac. If you have private parts (see below), send their folder over by AirDrop:
Setup finds it in Downloads and asks whether to use it. Later you can choose it with **Private folder…** on the tab **This Mac**.

Nothing translated is ever copied through this repository, and it would not help: compiled shaders only fit the graphics chip they were made on.

**Tested so far: one MacBook Pro with M5 Pro and 24 GB, with macOS 27.** What the other chips can do follows from the source and Apple's documents,
and the starter says "not tested" where that is so. Ray tracing in hardware needs an M3 or newer. FSR 4 runs best on an M5: the chips before it can use
it too, but take longer for it, and nobody has tried that yet. They start with MetalFX.

**HybridMac does not need CrossOver, and Setup leaves it alone if you have it.** Setup builds its Wine from the published source code, with a small signed start program of
[MetalSharp Wine](https://github.com/metalsharp/MetalSharp-Wine). That is new since 24 December 2026. On the MacBook above the game ran with it in more
than 40 test drives on 25 December 2026, up to five minutes each, as Series X and as Series S, and the graphics chip reported no error. Almost all of
them ran without a window. **Full screen with Game Mode, sound and a real controller, a DualSense, were in use for only a few minutes with this Wine.** A
DualShock 4, an Xbox controller and every other one that macOS knows take the same way; that was tried with artificial ones only, not with a real device.
My tests without a game gave the same results as in the Wine before it, and all longer test drives used that one, out of CrossOver Preview. If
something does not work on your Mac, Setup says why, and the version you had stays in use. Until 25 December 2026 Setup took the Wine out of CrossOver
Preview where that was installed. Such a Wine stays in use as long as it fits; `--wine own` replaces it ([how](tools/einrichten/README.md)).

## What is missing on purpose

These parts are private or not mine to pass on, so they are not here. The first three and the last one Setup gets on your Mac, after its one question,
from the page of the original's author. FSR 4 and Redstone come with one click, from the people who made them. Without the others the game is not quite
the same, and a little slower. I drove it that way on 25 December 2026, on an M5 Pro with FSR 4: the whole benchmark as Series X and as Series S and
some shorter drives, at 30 frames per second, the limit of the game:

| Missing | Without it |
|---|---|
| The original's 72 replacement shaders, which ray tracing in hardware needs | Setup builds them on your Mac from the source on the original's page, in about a minute. |
| The original's fixes for a few programs that draw the water and the fog (one file, the work of others: [NOTICE](NOTICE)) | Coloured specks can show at the edges of water. Setup gets the file and makes a list for the translator from it, on your Mac. |
| *Title notes*: the places in the game that HybridMac's program has to know for FSR 4 and MetalFX with Series X, to mend two faults of the game itself, to let the graphics chip wait only where the game asks for it, to switch its first-person view, to find its button symbols, to see who sits at the wheel, and to hear what the triggers of a DualSense are to do (nine files of the original, in part the work of others: [NOTICE](NOTICE)) | With Series X the game keeps its own upscaler, so FSR 4, MetalFX, 4K and the other sizes to render at cannot be chosen there, and the profile Max stays at 1080p. The two faults stay, every frame takes 1 to 2 ms longer, there is no first person, in a car W is gas only after G, and the triggers of a DualSense do nothing. Setup gets the files and makes the notes from them, on your Mac. I ran the game with them on 25 Dec 2026, on an M5 Pro. |
| My own shaders: 27 written by hand, two more replacements, finer versions of 21 others | The versions your Mac makes by itself do the same work. The graphics chip needs 0.7 to 1 ms more per frame (calculated, not measured in the game). |
| More numbers and lists that come from the game, which only my own title notes have | Some savings are off. |
| FSR 4: AMD's model, and the Metal port by [its author](https://github.com/mfxswitch/omniscale) | MetalFX does the upscaling. If a WinMac on your Mac has FSR 4, Setup takes a copy from there by itself. Otherwise the button **Get FSR 4 and Redstone** on the tab **Picture** gets it from AMD and from the author of the port, under 1 MB, after a question. |
| AMD Redstone: pictures in between, made by a neural network | MetalFX makes them, if you turn frame generation on. The same button gets one file of 37 MB from AMD, and your Mac converts what is needed for Metal. Before the M5 it takes much longer for each picture. |
| Three files of the original WinMac (0.2 MB) that I do not pass on: `mips.rs`, `pager.rs`, `bcpack-tables.bin` ([why](docs/asset-policy.md)) | No build. Setup looks for copies on the Mac, and otherwise asks and gets them from the original's page. |

Most people have none of them and need none. If you have some, keep them in one folder, `nur-lokal`; [tools/starter/README.md](tools/starter/README.md)
says what goes where in it. They stay outside of this repository: [docs/asset-policy.md](docs/asset-policy.md).

## Working on it

```sh
git config core.hooksPath .githooks   # Setup does this once per copy: checks every commit and every push
tools/sauber.py                       # is everything clean?
tools/bauen.sh test                   # tests that need no game
```

| Path | What it is |
|---|---|
| `apps/`, `crates/` | the layer itself, in Rust: loader, console runtime, graphics, shader translator |
| `tools/macos/metal-bridge.sh` | the bridge to Metal, one text for both processors |
| `tools/macos/patches/`, `tools/macos/patches-arm64/` | my changes to Wine, as patches: `patches-arm64/` to Wine 11.23, which Setup builds, `patches/` to CodeWeavers' Wine, for whoever builds the version under Rosetta by hand |
| `tools/hybrid/` | the small native programs that start Wine for the Hybrid |
| `tools/einrichten/`, `tools/starter/`, `tools/shader-werkstatt/`, `tools/update/`, `tools/logs/` | setup, starter, shader workshop, updates, session logs |
| `tools/bauen.sh` | builds each part |
| `tools/sauber.py`, `tools/sauber.json` | the gate that keeps out what does not belong here |
| `docs/`, `tools/macos/launcher/` | the original's guides and launcher, with notes where this fork differs |

[DEVELOPING.md](DEVELOPING.md) has the rules for a change.

## Licence

Made by **bobaknabe** ([TheHandsomeShr3k](https://github.com/TheHandsomeShr3k)), based on [WinMac](https://github.com/sahib453/WinMac) by
sahib453 and contributors.

Ideas of players that are in here: [sashalikesplanes](https://github.com/sashalikesplanes) worked out why late pictures of frame generation
stay late on a screen with a variable rate, how to begin again there, and that the log should say so
([141](https://github.com/TheHandsomeShr3k/HybridMac/issues/141)).

GPL-3.0-or-later, like the original. See [LICENSE](LICENSE) and [NOTICE](NOTICE). You may use, change and share it. If you take something from
here, name HybridMac by bobaknabe as its source, keep the notices, and pass your version on under the same licence with its complete source.
[NOTICE](NOTICE) has the exact terms and the line to copy. The patches in `tools/macos/patches` and
`tools/macos/patches-arm64` are under Wine's licence, LGPL-2.1-or-later.
