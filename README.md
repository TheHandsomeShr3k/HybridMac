# WinMac Hybrid

**WinMac Hybrid is a modified fork of [WinMac](https://github.com/sahib453/WinMac) v0.1.1 (GPL-3.0-or-later)**, a compatibility layer that
runs an Xbox Series title on Apple Silicon Macs from files you supply. The original is the work of its authors; the changes here were made in
December 2026 and are listed in [NOTICE](NOTICE). This fork is not affiliated with them, nor with any game developer, publisher or platform
holder.

**There is no game in here:** no files, no shaders, no code of one. You need your own copy. What the source knows about the game's program
are positions in it, the layout of some of its data, a few bytes to compare and the names of some of its shaders, all as in the published original.

## Install

You bring what only you can get:

- your own copy of the game: the folder with its `.exe` and `shaders.rpf`
- [Apple's Game Porting Toolkit](https://developer.apple.com/games/game-porting-toolkit/), free with any Apple account. Leave the `.dmg` in Downloads
- for the Hybrid: macOS 27, and CrossOver Preview in **Applications**. Without them you get the Classic version

Then open **Terminal**, paste this line and press Return:

```sh
/bin/zsh -c "$(curl -fsSL https://raw.githubusercontent.com/TheHandsomeShr3k/WinMac-Hybrid/main/install.sh)"
```

It checks this Mac and asks before every step: Homebrew with Apple's Command Line Tools, Rosetta 2, and this repository in `~/WinMac-Hybrid`.
Setup then builds the program (about 15 minutes on an M5 Pro, plus the downloads) and opens the window. There: **Choose game…**, **Make native**
(once per Mac, 27 minutes on an M5 Pro), **Start game**.

You can read the script first: [install.sh](install.sh). The same by hand, step by step: [GUIDE.md](GUIDE.md).

## What is different

| Version | What runs how |
|---|---|
| **Hybrid** | Only the game and `winmac.exe` are translated from x86-64. Wine, sound, and everything that drives the graphics chip run natively on ARM64. Needs macOS 27. |
| **Classic** | Everything runs through Rosetta 2, as in the original, with the changes of this fork. |
| **Original** | The published WinMac, untouched, set up next to the other two if you want to compare. |

On top of that: less work per frame for processor and graphics chip, a guard that closes the game before a hanging graphics chip freezes the
whole Mac, steadier sound, and a small notice in the picture while shaders are being prepared. The guard is always on; every other change
has a switch.

## Start

**New here? [GUIDE.md](GUIDE.md) goes from an empty Mac to the running game, step by step.** In short:

1. Get this repository with the line above, with `git clone` or with GitHub Desktop, and double-click **`Start.command`**. A downloaded ZIP does not work: Setup names
   every version after its commit, and updates need the history.
2. **Setup** checks this Mac and builds what is missing. It asks before every download and says what, from where and how big. Some things
   only you can get, with your own account: Apple's Game Porting Toolkit, and CrossOver Preview for the Hybrid.
   Details: [tools/einrichten/README.md](tools/einrichten/README.md).
3. **Choose game…** and pick the `.exe` of your own copy.
4. **Prepare the shaders.** Your Mac translates the game's shaders for exactly its graphics chip. This runs once per Mac and took about 27
   minutes on an M5 Pro; you can stop it and go on later. The result stays on that Mac.
5. **Start game.** The profile that suits this Mac is preselected: [tools/starter/README.md](tools/starter/README.md).

Everything also works in a terminal: `./Start.command --help`.

## On another Mac

1. Clone this repository there ([GUIDE.md](GUIDE.md), step 3).
2. If you have private parts (see below), copy their folder by AirDrop or with a USB stick to
   `~/Library/Application Support/WinMac-Hybrid/nur-lokal`. Setup and the starter find it there by themselves.
3. Double-click `Start.command`. Setup, shaders and profile are made anew for that Mac.

Nothing translated is ever copied through this repository, and it would not help: compiled shaders only fit the graphics chip they were made on.

**Tested so far: one MacBook Pro with M5 Pro and 24 GB**, and every test drive also had the private parts named below. What the other chips can
do follows from the source and Apple's documents, and the starter says "not tested" where that is so. FSR 4 needs an M5 or newer, ray tracing
in hardware an M3 or newer.

## What is missing on purpose

These parts are private or not ours to pass on, so they are not here. Two of them Setup gets on every Mac: it asks, loads them from the page
of the original's author and builds them there. The game is meant to run without the others too, but not the same, and slower than in our test
drives. Nobody has played it that way yet:

| Missing | Without it |
|---|---|
| The original's 72 replacement shaders, which ray tracing in hardware needs | Setup asks and builds them on your Mac from the source on the original's page, in about a minute. Say no, and ray tracing stays off. |
| Our own shaders: 27 written by hand, two more replacements, finer versions of 21 others | The versions your Mac makes by itself do the same work. The graphics chip needs 0.7 to 1 ms more per frame (calculated, not measured in the game). |
| Numbers and lists that come from the game (a *title profile*) | With Series X the game keeps its own upscaler, so FSR 4, MetalFX and the larger inner picture cannot be chosen there, and the profile Max stays at 1080p. The interface can have the wrong size, two faults of the game stay, and some savings are off. |
| An FSR 4 runtime with AMD's model | MetalFX does the upscaling. |
| Three files of the original WinMac (0.2 MB) that we do not pass on: `mips.rs`, `pager.rs`, `bcpack-tables.bin` ([why](docs/asset-policy.md)) | No build. Setup looks for copies on the Mac, and otherwise asks and gets them from the original's page. |

If you have them, keep them in one folder, `nur-lokal`, as described above; [tools/starter/README.md](tools/starter/README.md) says what goes
where in it. They stay outside of this repository: [docs/asset-policy.md](docs/asset-policy.md).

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
| `tools/macos/patches/` | our changes to CodeWeavers' Wine, as patches |
| `tools/hybrid/` | the small native programs that start Wine for the Hybrid |
| `tools/einrichten/`, `tools/starter/`, `tools/shader-werkstatt/`, `tools/update/`, `tools/logs/` | setup, starter, shader workshop, updates, session logs |
| `tools/bauen.sh` | builds each part |
| `tools/sauber.py`, `tools/sauber.json` | the gate that keeps out what does not belong here |
| `docs/`, `tools/macos/launcher/` | the original's guides and launcher, with notes where this fork differs |

[DEVELOPING.md](DEVELOPING.md) has the rules for a change.

## Licence

GPL-3.0-or-later, like the original. See [LICENSE](LICENSE) and [NOTICE](NOTICE). The patches in `tools/macos/patches` are under Wine's
licence, LGPL-2.1-or-later.
