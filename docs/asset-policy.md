# Asset policy

HybridMac is a compatibility layer. It does not contain the title it
runs, and the repository never carries the title's files.

## Never committed

* game files of any kind: packages, archives, textures, models, audio, video,
  shader containers or bytecode taken from the title;
* shaders in any other form: replacement shaders, translations of the title's
  programs (DXIL, AIR, Metal libraries, HLSL or Metal text), programs written
  by hand for one program of the title, lists of its programs;
* executables and libraries, the title's or anyone else's (`.exe`, `.dll`,
  `.dylib`, PDBs, static libraries, installers), and anything from Apple's
  Game Porting Toolkit, CrossOver, the Microsoft GDK or a console kit;
* memory dumps, crash dumps, GPU captures and replay captures;
* logs, screenshots or traces that carry game data (buffer contents, decoded
  strings, asset names in bulk);
* saves, except the one below;
* keys and certificates, names, e-mail addresses, paths with a user's name.

Remarks in the published WinMac name some of the title's shaders, by name or by
a number. This fork leaves those as they are and adds none: the gate refuses
every new one, whole or shortened.

You supply your own legally obtained copy of the title. WinMac reads it from
`game_dir` in `winmac.toml` and writes derived data to `cache_dir`; both live
outside the repository. So does everything the shader workshop makes.

## The save of the benchmark

`tools/starter/benchmark/save.zip` is the one file here that is not text. It is a
save that was made by playing, right next to a mission. The benchmark plays on a
copy of it, so that every Mac measures the same place. It is no file of the
title, and the licence of this project does not speak for it. Both checks let it
pass at this place and with this content only, and there is no second one.

To replace it, `packen` in `tools/starter/kern/benchmark.py` makes the archive from
the folder of a save. Its new checksums go into that file (`SUMME`), into
`tools/sauber.json` (SHA-256) and into `xtask/src/policy.rs` (`git hash-object`).

## Files taken from the published original at setup

Every build needs three files of the published WinMac v0.1.1 that this
repository does not contain, because it is not ours to say that they may be
passed on:

| File | Why it is not here |
| --- | --- |
| `apps/winmac/src/mips.rs` | It writes functions of the title down again. |
| `apps/winmac/src/pager.rs` | One of its functions follows a function of the title step by step. |
| `crates/winmac-formats/src/bcpack-tables.bin` | The constant tables of a console's texture format (BCPack). Nobody can derive them, so it is not clear whose they are. |

`tools/einrichten/original.json` names them with size and SHA-256. Setup looks
for copies on the Mac and otherwise asks once and gets them from the original's
page on GitHub (0.2 MB together). Where this fork changed such a file, only its
own lines are here, as a patch beside that list. `tools/bauen.sh` compares every
checksum before a build and builds nothing without the files. Git ignores them,
and `tools/sauber.py` refuses them under any name.

The published WinMac also has replacement shaders in `shaders/replace/`; ray
tracing in hardware needs them. Their text follows programs of the title, so
they never go into this repository. Setup asks about them on its own: with a yes
it gets that folder from the original's page (about 6 MB, one Git checksum in
`tools/einrichten/ersatz.py` covers all of it) and compiles it on the Mac that
uses it, from a copy in which `tools/einrichten/strahlen.py` has put a guard
around every ray. Source and result stay outside the repository. With a no, ray tracing
stays off. A folder of your own stays possible as well:
`WINMAC_SHADER_REPLACE_DIR=<folder>`.

WinMac v0.1.15 publishes fixes for a few programs that draw the title's water
and fog, in `crates/winmac-shader/src/emit/water.rs`. That file names the
programs, their lengths and places in them, and holds console code to put there.
So it never goes into this repository, and nothing out of it does, not even into
a test or a remark. The same question of Setup covers it (16 KB; mark, size and
SHA-256 in `tools/einrichten/korrekturen.py`). Setup writes a data file from it,
outside of the repository, and `WINMAC_CODE_FIXES=<file>` gives that to the
translator. What is here is the mechanism alone: it reads a data file, checks
every number in it and refuses the whole file if one is wrong. The tests use
made-up programs. Without the file every program is translated as it is.

## Title profiles

The hooks the layer places in the title's code need offsets in its
executable and the bytes found there. WinMac carries those of the published
v0.1.1 for the supported build (each patch compares the bytes it replaces
before it writes, so another build is left as it is). Whatever this fork
found out beyond that stays out of the repository: it is read from a title
profile, a TOML file the user keeps outside (`WINMAC_TITLE_PROFILE`,
`title_profile` in `winmac.toml`, or `<data_dir>/profiles/`). A profile names
the executable by its BLAKE3, so it is used only with that build. Where it has
a section that WinMac carries itself, the profile's takes its place. The
format is described in `crates/winmac-core/src/profile.rs`, the sections in
`crates/winmac-game/src/profile.rs`. These sections have nothing built in, and
without them the switches named here change nothing:

| Section | For |
| --- | --- |
| `range_fix`, `rain_fix` | two faults in the title's own code: `WINMAC_RANGE_FIX`, `WINMAC_RAIN_RANGE_FIX` |
| `series_x_temporal` | `WINMAC_SERIES_X_TEMPORAL` |
| `prompts` | the pictures of a controller's buttons in the title's UI: `WINMAC_PROMPTS` |
| `compute` | `WINMAC_M4_EARLY_COMPUTE_OPT`, `WINMAC_M4_MID_COMPUTE_OPT`, `WINMAC_M4_IND_COMPUTE_OPT`, `WINMAC_M5_LOCKSTEP_BAR_FUSE`, `WINMAC_M5_FC_CHAIN` |
| `console_sync` | `WINMAC_RAGE_SYNC_CLEAR_OPT`, `WINMAC_METAL_ENHANCED_BARRIER_OPT` |

WinMac v0.1.15 publishes the numbers for `range_fix`, `rain_fix` and
`series_x_temporal`, in `apps/winmac/src/title_fixes.rs` and
`crates/winmac-loader/src/upscaler.rs`. They are places in the title and bytes
found there. Its `tools/macos/play-main-mac.sh` names one program for `compute`
(`barrier_after`, the default of `WINMAC_METAL_BARRIER_AFTER_PIPES`) by the
checksum of its code. For `prompts` its `apps/winmac/src/run.rs` has four places,
and `crates/winmac-game/src/prompts.rs` the title's name and numbers of the
pictures. So none of the five files is in this repository, and no
number was taken from them, not even for a test or a remark. The code of the last
one is here without them, as `crates/winmac-hle/src/prompts.rs` (NOTICE). Our own
`apps/winmac/src/title_fixes.rs` has the code of the two fixes without the
numbers (NOTICE), and our own `play-main-mac.sh` does not name that program. The
same question of Setup covers the files (234 KB; mark, sizes and SHA-256 in
`tools/einrichten/notizen.py`). Setup writes a title profile from them, outside
of the repository. What is here knows the form of the five files and of a few
machine instructions, and its tests use made-up ones. `tools/sauber.py` refuses
the five files and the one with the fixes for water and fog, and any number that
could be such a place in our own `title_fixes.rs`.

`WINMAC_M4_SHADOW_LISTEN=<file>` is a list of the same kind for
`WINMAC_M4_SHADOW_OVERLAP`. No profile and no such list is ever committed.
The shader workshop can make such a list on each Mac from the programs of its
own copy of the game (`tools/shader-werkstatt/ueberlappung.py`). Only the rule
is here, and the checksum of the list that somebody has looked at.

## Enforcement

`tools/sauber.py` is the gate. It is a positive list: a file that is byte for
byte the published one passes; anything else but the save above must be small
text of a known kind in a known place, a new data file must be named, and every new line is
searched for shader text, names of game programs, addresses, disassembly, code
written down again from the title, notices of closed source, keys, names, e-mail addresses and private paths.
What it finds although it is ours is entered in `tools/sauber.json` with the
reason. Its own counter-tests run before every check.

```sh
git config core.hooksPath .githooks   # once per copy of the repository; Setup does it for you
tools/sauber.py                       # everything Git tracks or would add
```

With the hooks on, every commit checks what is staged, and every push checks
every version of every file in the commits that go up. `cargo xtask policy`
is a smaller check of file kinds, sizes and embedded data that also runs with
the tests.
