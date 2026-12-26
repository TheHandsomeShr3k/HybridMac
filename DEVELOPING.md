# Developing

How HybridMac is worked on, on the base of the original's rules. Mac details are in [docs/macos.md](docs/macos.md); the design is in [docs/architecture.md](docs/architecture.md).

## Rules the code follows

- **Assets:** no game files and no Apple SDK files in the tree ([docs/asset-policy.md](docs/asset-policy.md)). No shaders either, in any form, and no save but the one of the benchmark. `tools/sauber.py` checks it; `git config core.hooksPath .githooks` (Setup does it once per copy) makes every commit and every push run it. A push it refuses is never forced.
- **The shader cache's key:** never change `Cargo.lock`, `rust-toolchain.toml` or anything in `crates/winmac-shader` without need, not even a comment. They are part of the key, and with a new key every Mac translates every shader again. If every program still comes out as before, an entry in `crates/winmac-shader/same-key.txt` keeps the old key; that file says what proof an entry needs. `crates/winmac-gpu/src/shader_cache.rs` has no such way out: its own text is part of the key.
- **One fix per commit.** Mac-only changes start with `mac:`.
- **New behaviour goes behind a `WINMAC_*` switch.** The code's default is off; once a switch is measured with no cost it is turned on in `tools/macos/play-main-mac.sh`, where `<SWITCH>=0` still turns it off. Mac-only changes stay in their own files or functions where possible.
- **Build from source only.** Never run prebuilt binaries from elsewhere.
- **No whole-crate `cargo fmt`.** Write new code in the surrounding style (lines up to about 115 wide).

## Build and test

```bash
./Start.command setup         # first time: tools, Wine, everything below
tools/bauen.sh check          # does it compile
tools/bauen.sh test           # native tests
tools/bauen.sh alles          # winmac.exe, both bridges (ARM64 for HybridMac, x86-64 for the GPU tests) and the start helpers, into aus/
WINE=<an x86-64 Wine>/bin/wine WINEDLLOVERRIDES="d3d12,d3d12core,dxgi=b" tools/macos/test-wine.sh --workspace --no-fail-fast   # GPU tests under Wine
```

`tools/bauen.sh` never downloads anything unless `WINMAC_ONLINE=1` is set, and says what is missing.

**Files taken from the published original at setup.** `apps/winmac/src/mips.rs`, `apps/winmac/src/pager.rs` and `crates/winmac-formats/src/bcpack-tables.bin` are not in this repository although every build needs them ([docs/asset-policy.md](docs/asset-policy.md) says why). Setup puts them there, Git ignores them, and `tools/bauen.sh` compares them with `tools/einrichten/original.json`. After a change to one of the two sources, make its patch anew against the published file, without lines around (`diff -U0`), and enter the new checksum (`sha256_danach`) in the list.

**Moving to a newer version of the original.** `tools/einrichten/ersatz.py` names the tree of `shaders/replace` it accepts (`BAUM`) and how many
programs are in it. Read what changed there, then set both to the new version in the same commit, otherwise Setup refuses the source.
After any change to that file, to `tools/einrichten/strahlen.py` or to `tools/macos/dxc-d3dmetal.sh`, even to a comment, the next update builds these programs again on every Mac where
Setup built them. If they come out the same, byte for byte, nothing else happens. If not, only the programs that differ have to be prepared again there.

**Fixes of single programs.** `WINMAC_CODE_FIXES=<file>` names a data file with corrections for programs of the title: words to put in the place of
others, and loads that need a check. `crates/winmac-shader/src/emit/corrections.rs` describes it. The repository has the mechanism and made-up
programs for its tests, never an entry for a program of the title. A corrected program is kept under a key of its own, made of its entries. So only a
program whose entries change is prepared again, and every other shader stays as it is. Measured on 2026-12-24: the build before and the one with this
mechanism, without a file, each translated a whole shader pack into an empty store. Every program and every linked pair came out the same, byte for
byte, but for single programs that come out in one of two forms from run to run, with the build before as well. With a file only the programs it
names got new entries.

Setup makes the file for the title's water and fog on each Mac out of one file of the original. `tools/einrichten/korrekturen.py` names that file
(`MARKE`, `PFAD`, `BYTE`, `SUMME`) and the checksum of what comes out (`ERGEBNIS`); a newer one needs all of them anew.

**Title notes from Setup.** The title notes for Series X come the same way, out of two files of the original. `tools/einrichten/notizen.py` names them
(`MARKE`, `QUELLEN`) and the checksum of what comes out (`ERGEBNIS`). The BLAKE3 in the notes is the one in `apps/winmac/src/hooks.rs`, because the
original does not publish it with these numbers. So after a change to any of the three, `ERGEBNIS` has to be made anew, and the numbers looked at. The
notes name no shader, and the shader workshop leaves them out of its key: a new set must not make every Mac prepare its shaders again.

Rebuild the Metal bridge after any change to `tools/macos/metal-bridge.sh`, including a field added to an argument struct: a stale bridge reads the wrong fields and input or rendering breaks.

`WINMAC_DIAGNOSTICS=1 tools/macos/winmac.sh ...` builds with the debugging switches (logs, frame capture).

## The download

`tools/starter/app/package.sh FOLDER` packs the app into `HybridMac.dmg`, from the last commit, and prints its checksum.
`tools/starter/pruefen/test_paket.py FOLDER/HybridMac.dmg` looks into it: a name or a path of the Mac that packed it is an error. The file belongs to a
release on GitHub, always under this name.

The app in it loads what is in `main` at that time, so it can be older than the project. It uses only three things of it, and these have to stay:
`starter.py setup --json` with the messages in [tools/einrichten/README.md](tools/einrichten/README.md), `setup.done` in the answer of
`starter.py state --json`, and `applications.sh` with the place of the app as its last line.

## What an update says about itself

The window shows what an update changed and whether it is recommended for the chip of this Mac. Both come from `tools/update/changes.json` in the new
version: everything whose `id` a Mac does not have yet is new there. So every push to `main` that people should notice needs an entry of its own, at the
top, and an entry that was published once is never changed. Without one the window shows the titles of the commits.

```json
{"id": "2026-12-26-2", "changes": [{"text": "One short sentence.", "chips": "all"}], "recommended": {"chips": ["M3", "M4"], "why": "One short sentence."}}
```

`id` is the day, with a number behind it from the second update of a day on. `chips` is `"all"` or a list from `"M1"` to `"M5"`. A `text` names the chips
too if it is not for all of them, because everyone gets to see it. Keep texts below 140 characters, and promise nothing that was not measured.

## What going back needs

**Go back to previous version** (`tools/update/update.py back`) puts the program, the source and the window of the version before back into place, without a
network. Three things have to stay true for that:

- Everything that runs when HybridMac opens or the game starts is in `tools/`. That folder is exchanged last and in one move. Until then the newer version
  is complete in it, and after a power cut it finishes the rest before it does anything else.
- The version before starts with whatever a newer one wrote to the state folder. So a new setting must not change what an old name means, and a new note
  gets a file of its own or a new name. `test_update.py` (`AlteVersionen`) tries it with four earlier ones. Add each version that you publish.
- A setting that changes which prepared shaders fit, like **M3/M4 Experimental Shader Speedup**, means nothing to a version from before it. `shader_neu` in `update.py` has
  to know it, so that the window says before the click that the shaders have to be prepared again.

## Measuring a change

- **Use fixed views** so runs can be compared, and name each scene apart (a standing scene and a drive differ a lot). `WINMAC_KEYS=<seconds>:<key>,...` scripts key presses in the game (times count from when input comes up), for example `60:L:3.6` to swing the camera; a driven run is never compared with a standing one.
- **Try a controller that goes and comes back** without having one: `WINMAC_PAD_SCRIPT=20:on,60:Enter,70:off,85:on:1,90:Enter` gives the game an artificial controller that goes at 70 s and is back in another slot at 85 s. The times and keys are those of `WINMAC_KEYS` (`Enter` is A). No real controller is read in such a run. The log says `pad script:` for each change and `input device` when the game is told that a device came or went.
- **Count frames over a fixed window** with other apps closed. To claim a gain under 15 %, run with and without in turns (A B A B). A switch that changes shader translation rebuilds pipelines each time it flips, so test it in blocks: one warm-up run, then three of each. `WINMAC_AB=<SWITCH>:<seconds>` flips a run-time switch within one run.
- **Expect a slow state** in some long runs unless the macOS settings in [docs/SLOW-RUNS.md](docs/SLOW-RUNS.md) are set. Take three runs a side and report the spread.
- **Do not build while the game boots**: background builds slow the start several times over.
- **Use frame replay for GPU changes** ([docs/replay.md](docs/replay.md), `tools/macos/replay.sh`). Recordings contain game shaders: keep them local, never commit them.
- **Look at the picture first, speed second.** A change that passes every test can still draw wrong pictures in the game.
