# Setup

`einrichten.py` checks this Mac, builds both versions of WinMac Hybrid and remembers where everything is.
In the starter it is the **Setup** button. In a terminal:

```sh
/usr/bin/python3 tools/einrichten/einrichten.py check     # what is there and what is missing; changes nothing
/usr/bin/python3 tools/einrichten/einrichten.py run       # the whole setup
```

Run it again at any time: finished steps are skipped, and Ctrl+C loses nothing that is finished.

## What it asks you

Setup never downloads anything without a question that names what, from where and how big. If nobody answers, the answer is no.
All questions come at the beginning; after that it works alone.

| Download | Source | Size |
|---|---|---|
| Build tools: rustup, llvm, lld, mingw-w64, bison, flex, pkgconf (only what is missing) | Homebrew | about 3.3 GB on disk |
| The Rust version named in `rust-toolchain.toml` with its Windows target | static.rust-lang.org | about 0.7 GB on disk |
| The Rust packages named with checksums in `Cargo.lock` | crates.io | about 22 MB |
| The few files of the original WinMac that the build needs but this repository does not contain (reasons in `NOTICE`, names and checksums in `original.json`) | its author's GitHub page | about 0.2 MB |
| The source of the 72 ray tracing programs of the original WinMac. Optional: say no, and ray tracing stays off | its author's GitHub page, checked with the Git checksum in `ersatz.py` | about 6 MB |
| Source code of CodeWeavers' Wine 26.3.0 (only for Classic) | media.codeweavers.com | 149 MB |
| Source code of GMP, Nettle, GnuTLS, FreeType and SDL2 (only for Classic) | the projects' own servers, checksums in `tools/macos/build-deps.sh` | 22 MB |

Four things only you can do. Setup tells you when it needs one and stops there:

1. **Xcode command line tools** and **Rosetta**: macOS opens its own window or shows a licence.
2. **Homebrew**: its installer asks for your password.
3. **Apple's Game Porting Toolkit** (tested with 4.0 beta 4): Apple gives it only to people who sign in. Download the `.dmg` from
   [developer.apple.com](https://developer.apple.com/games/game-porting-toolkit/), then drag it into the terminal window when Setup asks,
   or pass `--gptk PATH`. It is opened read-only.
4. **CrossOver Preview** (tested with 20261211): needed for Hybrid only, from your own CodeWeavers download. Without it only Classic is built.

Your copy of the game is chosen in the starter. Setup never searches your Mac for it.

The first setup took 13 minutes on a MacBook Pro with M5 Pro, with the downloads already there; most of it is Wine for Classic. Another version
after that took one to two minutes. No other Mac was measured. Setup wants 20 GB of free space: about 13 GB are in use at the peak and about 9 GB
stay, build tools included.

## What it makes

Everything lives outside this repository, so nothing of Apple, CodeWeavers or a game can be committed by accident:

```
~/Library/Application Support/WinMac-Hybrid/
    pfade.json                 where everything is (read by the starter and the shader workshop)
    nur-lokal/                 your private folder, see below; the loaded files of the original and the ray tracing programs built
                               from them are kept here too
    fassungen/<commit>/        one folder per built version: winmac.exe, bruecke/ (Classic), bruecke-arm/ (Hybrid), fassung.json
    wine/<id>/                 Wine for Classic, built here from CodeWeavers' source with the changes in tools/macos/patches
    wine-arm/<id>/             ARM64 Wine for Hybrid, put together from your own CrossOver Preview and Apple's translator
    prefix/                    an empty Wine profile for each; every start plays on a fresh copy
    apple/gptk/lib/            the libraries of your own toolkit
    speicher/<graphics chip>/  the shader workshop (tools/shader-werkstatt)
    protokolle/                the output of the last builds
~/Library/Caches/winmac-hybrid/   work files of the builds; can be deleted at any time
```

`einrichten.json` keeps how long each step took on this Mac, so the next run can say it.

## Versions and going back

Each version has its own folder, named after its commit. `build` makes a new one and leaves the one in use alone, `switch` only changes
`pfade.json`, and the old version and its Wine stay until you `remove` it. An update uses `build` too: it builds Classic, Hybrid or both,
the same as the version in use. `run` adds what is missing.

```sh
einrichten.py versions
einrichten.py build
einrichten.py switch 0123456789ab
einrichten.py remove 0123456789ab
```

After a switch Setup says when the shaders have to be prepared again. That is the case only when the shader translator itself changed.
Setup refuses to work while the game or the shader workshop is running. In this repository
it only adds the files listed in `original.json`, which Git ignores, and it never overwrites one you changed. It also switches on the check
in `.githooks` for this copy, if no other hooks are set: a commit or a push that holds something private is refused.

## Your private folder (optional)

A few parts are not in this repository and never will be. The game is meant to run without them. If you have them, put them into one folder. Setup,
the shader workshop and the starter find them there, and `check` names what it found:

```
~/Library/Application Support/WinMac-Hybrid/nur-lokal/
    titel.toml, schattenliste.txt   your own notes about one game
    ersatz/                         your own replacement programs (*.dxil with .views and .interface); a complete set is used as it is
    nativ/bridge.patch.gz           single programs you wrote by hand in Metal, as a patch for tools/macos/metal-bridge.sh
    fsr4/                           an FSR 4 runtime you prepared yourself (src and build), see tools/macos/fsr4/README.md
    original/                       files of the original WinMac you already have; Setup then does not ask to download them
```

| Part | Without it |
|---|---|
| title notes | a few options stay grey |
| replacements | Setup builds the 72 programs the original's author publishes, each also in a faster version. Ours has two more, and finer versions of 21 |
| hand-written programs | the versions made on your Mac do the same work; the graphics chip needs 0.7 to 1 ms more per frame (calculated) |
| FSR 4 runtime (M5 or newer) | MetalFX is used |

Setup never deletes anything in this folder. If something is in the way, it gets a new name with the date, such as
`ersatz.before-20270101-120000`, and Setup says so. If you want replacements built by Setup instead of the ones in `ersatz`, move that folder
somewhere else and run Setup again.

For a second Mac, copy this folder there yourself, by AirDrop or on a disk, before or after the first Setup. If the Finder asks, both
"Replace" and "Merge" are fine: your own set goes before the one Setup built. Then run Setup again. **Never upload it.**
`--title PATH`, `--replacements PATH` and `--fsr4 PATH` use folders in other places and go before this one.

## What works on which Mac

`geraet.py` asks the system and says for every option whether it works here and why; `--proof` shows the evidence for each line, and
`--assume "Apple M2 Max,32,27.2.1"` answers for another Mac. **Only an M5 Pro with 16 GPU cores and 24 GB was ever tested.** For every
other chip the answers follow from the source and from Apple's documents and are marked "not tested".

| | needs |
|---|---|
| Hybrid | macOS 27 |
| Classic | macOS 15 to 27 with Rosetta (Apple promises it up to macOS 27) |
| FSR 4 | an M5 or newer (Apple GPU family 10) and macOS 26 |
| Ray tracing in hardware | an M3 or newer (Apple GPU family 9) |
| Series X profile | 24 GB of memory |
| Series S profile | 16 GB of memory |

## Tests

```sh
/usr/bin/python3 -I -B tools/einrichten/pruefen/test_einrichten.py
/usr/bin/python3 -I -B tools/einrichten/pruefen/test_install.py        # the line in the README, with stand-ins for everything it would install
```
