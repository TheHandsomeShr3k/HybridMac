# Shader workshop

A Windows game brings its shaders in a form no Mac can run. The workshop turns the shaders of **your own copy of the game** into
programs for **the graphics chip of this Mac**, improves them and prepares the pipelines, so the game does not have to do it while you
play. In the starter it is the tab **Shaders**; in a terminal:

```sh
/usr/bin/python3 tools/shader-werkstatt/werkstatt.py trial     # a small sample first: does it work here?
/usr/bin/python3 tools/shader-werkstatt/werkstatt.py all       # everything
/usr/bin/python3 tools/shader-werkstatt/werkstatt.py status
```

This repository contains only the tools. It contains no shader, no list of shaders and nothing taken from a game, and it must stay that
way: the workshop refuses to write into a Git folder, needs no network, and nothing it makes is meant to be passed on. Another Mac makes
its own.

## What happens

| Step | What it does | Can be stopped |
|---|---|---|
| Reading the shader pack | lists the pipelines the pack in the chosen game folder describes; the folder is only read | yes |
| Translating shaders | our translator turns every program into DXIL | after every program |
| Converting for this graphics chip | Apple's Metal Shader Converter, from your own Game Porting Toolkit, turns them into Metal code | after 4,096 pipelines |
| Improving shaders | our optimizers rewrite the Metal code so that it computes the same with less work; LLVM checks every file, and a file that fails any check keeps its original | after 200 files |
| Preparing pipelines | Metal compiles every pipeline for exactly this chip and macOS and writes an archive | after 2,048 pipelines |
| Checking | loads every pipeline again; each one must come from the archive | yes |
| Finishing | puts the finished store in place in one move; until then the previous one stays | |

Ctrl+C stops at any time. The next call goes on where it stopped; only the block it was working on is done again. A finished step runs again
only if something it depends on changed: the game's pack, our translator, Apple's converter, the optimizers, macOS or the chip.
After a macOS update only the last three steps are needed.
On an M3 or M4 the option **M3/M4 Experimental Shader Speedup** counts too: almost every shader is another one with it. Turning it on makes a second set, which takes as
long as the first one and up to 6 GB more (calculated). Both sets stay side by side, so turning it off, or on again, needs no work.
A new version of HybridMac reads the list of pipelines again, about 15 seconds, and makes only what is new in it. Until then `status` and the
starter say that this version may know more.

**Fixes for water and fog.** Setup can put a file with fixes for a few programs into your private folder
([../einrichten/README.md](../einrichten/README.md)). A program with a fix is another program: it gets files, pipelines and marks of its own, and
those without the fix stay beside them. So on a Mac that is ready only these few are made, `status` says that a small part is missing, and
**Go back** to a version that does not know the file still finds everything. If one of the fixes changes later, only its program is made again.

**Ray tracing programs that Setup built again.** The same goes for them. A new version can build these programs differently. Setup then notes in the
new set (`gebaut.json`) which set the prepared shaders belong to. The workshop compares the two file by file, and only the programs that differ are
prepared again. A set of your own has no such note: if you change a file in it, every shader counts as changed, as before.

**Programs the next work need not wait for.** The graphics bridge can let the work behind a drawing pass begin early if no pixel program of that pass
writes memory (`WINMAC_M4_SHADOW_OVERLAP`). `werkstatt.py overlap` finds such programs with a rule, among those this Mac has translated already, and writes
their list beside the store. The rule reads what a program is able to do. It cannot see what two programs do to the same memory, and somebody has to
look at that once. So the starter uses a list only if its checksum is in `ueberlappung.py`: the same version of the game gives the same list on every
Mac. One is in there, so `all` makes the list at the end, and another version of the game simply waits as before. On an M3 or M4 the starter does not
use it yet, and `all` does not make it: the graphics chip of some of these Macs hangs in the game, and nobody has played with the list there.
`ueberlappung_chips.py` says so to both. If a later version turns the list on there, the next `all` makes it.

## How long it takes

Measured on one MacBook Pro with M5 Pro (15 processor cores, 16 graphics cores, macOS 27.2.1), at low priority and with other work running
beside it:

| Step | Time |
|---|---|
| Reading the shader pack | 14 seconds |
| Translating shaders | 3 min 40 s for 25,889 programs |
| Converting for this graphics chip | about 5 minutes for 26,903 pipelines |
| Improving shaders | 6 min 45 s for 13,040 files |
| Preparing pipelines | 9 min 20 s for 26,890 pipelines |
| Checking, finishing | 1 min 20 s |
| Listing the programs the next work need not wait for | 39 seconds for 25,889 programs, new since then |

Together about 27 minutes. The finished store takes about 4 GB, with the intermediate files about 6 GB. No other Mac was measured.
Where everything is ready but the programs with fixes for water and fog, the rest took 1 min 24 s, measured once with nothing running beside it.
For the ray tracing programs alone it was not measured yet.

The list had 26,903 pipelines then, now it has 31,161. A new setup should take about one and a half to two minutes longer for that (calculated). It
should not need more space: pipelines that share a program now lie in one archive, which made a block of 2,048 pipelines 40 percent smaller (measured
for one block, calculated for the whole store).

A store that is already finished gets the new ones added. On the same Mac Metal had to build 2,887 pipelines for that, and the store grew by 0.32 GB
(measured). With only two threads and other heavy work beside it that took 15 minutes. With all threads it should take about four, because every
pipeline is checked again (calculated).

While it works, every line says how much time is left, calculated from the last 45 seconds. `status` says it after a stop, as soon as the
steps that are left were measured once on the same Mac. A sample (`trial`) is too small for that.

## Where everything is

```
~/Library/Application Support/WinMac-Hybrid/speicher/<graphics chip>/
    Warmcache/     the finished store; the starter copies it for each session
    werkstatt/     intermediate files and logs; `werkstatt.py tidy` deletes what is not needed any more
    beweis.json    what was proven about the optimizers on this chip
    overlap.txt    the list `werkstatt.py overlap` makes
    tempo.json     measured speeds of this Mac
```

One folder per graphics chip: pipelines of an M5 Pro are useless on an M5 Max, so nothing is shared between them.

## What the optimizers may do

`optimierer/` rewrites the converted Metal code. Every rule was written once, for all programs: nothing in here knows a single shader.
Some rules rely on how the graphics chip treats zeros, tiny numbers and values that are no number. `beweis/beweis.m` checks exactly that on
**your** chip first, with small calculations of its own and where possible for all 4,294,967,296 numbers there are. A rule that is not proven here
is not used here. `rezepte.json` says which steps run for which kind of program.

## What the workshop cannot do

- **27 programs we rewrote by hand** for our own test version are not here, because they came from reading single shaders of the game. Without
  them the graphics chip needs 0.7 to 1 ms more per frame on an M5 Pro (calculated from small tests and the share each program has in one
  outdoor scene; not measured in the game). A private folder can hold them ([../einrichten/README.md](../einrichten/README.md)). A later step is meant to produce such versions on your own Mac. Its place is prepared (`nativ.py`).
- **Ray tracing** uses 64 replacement programs, and 8 more replace ordinary ones. They are not here for the same reason. Setup builds them on your Mac from the
  source the original's author publishes ([../einrichten/README.md](../einrichten/README.md)); without them ray tracing stays off.
- **Both settings of ray tracing** at once. It prepares for ray tracing where this Mac can do it and the replacements are there, otherwise without. If you
  switch ray tracing off, the game makes the programs that differ (at most 74) when it first needs them. No other option in the starter changes a shader,
  only **M3/M4 Experimental Shader Speedup** on an M3 or M4, see above.
- **Every pipeline** cannot be known in advance. The pack describes about 28,000. For 31 of them it lacks a shader or this version cannot name a state,
  and Apple's converter refuses 13 more; the others are all prepared. The game also draws with the same shaders in ways the pack does not describe.
  The three we saw most often are prepared too: the scene's surfaces in a shadow map that keeps their colour, masks that add up, and glass that tints
  what is behind it. One drive on an M5 Pro began with an empty archive, so Metal had to build all 2,899 pipelines the game asked for. All but 21 of
  them are in the workshop's archive now. 19 of those belong to a library of the game that lies beside the pack: it creates them at the start, but in
  five other drives none of them was used. What is still missing the game makes when it first needs it, and the starter keeps it for the next time.
- **Counted by name** about a fifth of a drive's pipelines seems to be missing. Most of those are there: the game draws shadows with half the depth
  bias the pack lists, and our name for a pipeline contains the bias. Metal gets the bias with every draw instead, so for Metal both are one pipeline.
- **Settings for single programs.** In our test version more than 300 of 15,911 files had settings of their own, chosen one by one. Here one rule for all large
  compute programs takes their place (`large_from` in `rezepte.json`). Judged by Apple's compiled code it reaches about three quarters of the same gain; the
  rest is worth about 0.1 ms per frame on an M5 Pro (calculated, not measured).
- **What it brings** in the game was measured once, on an M5 Pro: the careful recipe saved 1.1 to 1.3 ms of graphics time per frame. The newer recipe
  should save about 0.3 ms more, which is calculated and not proven in the game. On any other chip nothing was measured.

## For other programs

With `--json` every line is one object: `{"v":1, "art":..., "text":...}`.

| `art` | meaning | more fields |
|---|---|---|
| `progress` | at most twice a second | `schritt`, `name`, `fertig`, `gesamt`, `rest_s` (seconds or null); only `schritt` for the list at the end |
| `note` | something worth reading | `schritt` |
| `done` | finished | `sekunden`, or `checksum` after `overlap` |
| `paused` | stopped by the user, can continue | |
| `error` | the reason in one sentence | |

`status --json` prints one object: `gpu`, `laeuft`, `bereit`, `klein`, `ungelesen`, `fertig`, `gesamt`, `text`, `ordner`, `schritte`, and `rest_s` once the
speeds are known. `klein` is true when only the programs with fixes are missing. `fertig` is null then until the shader pack has been read again.
`ungelesen` is true until this version has read the pack: what is ready stays ready, but there may be more.
Exit codes: 0 finished, 1 error, 3 stopped. The workshop holds `werkstatt/sperre` and the starter's `starter.lock`, so it never runs next to the game.

## Files

| | |
|---|---|
| `werkstatt.py` | the steps, status, stopping and continuing |
| `kern.py` | places, settings, and the call of our program under Wine: without a window, without network, writing only into the workshop folder |
| `verbessern.py`, `rezepte.json`, `optimierer/` | the optimizers |
| `ueberlappung.py` | which programs the next work need not wait for |
| `ueberlappung_chips.py` | on which graphics chips the game uses that list |
| `beweisen.py`, `beweis/` | the checks on the graphics chip |
| `pruefen/` | tests; they need no game, no Wine and no graphics card |
