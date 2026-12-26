# Starter

`Start.command` in the top folder builds the window once on your Mac, in less than a minute, puts the app into your Applications folder and opens it.
From then on you open it there. Apple's Command Line Tools are enough, Xcode is not needed. It never asks for a password: where Applications needs
one, the folder Applications in your home folder is used. Only its own app is ever replaced. The window only shows things: every setting, check and
start goes through `starter.py`, so the terminal can do exactly the same. Until everything is ready it shows the steps that are left, and **Guide** (or
**Help > HybridMac Guide**) opens [GUIDE.md](../../GUIDE.md) in a window of its own.

```sh
./Start.command show                          # this Mac, your settings, what works here and what is untested
./Start.command check                         # check everything and print the exact command; starts nothing
./Start.command start                         # start the game with the last settings
./Start.command start --profile max --traffic 0.3
./Start.command start --benchmark x           # 4 minutes with the same save and settings on every Mac (or s)
./Start.command game "/path/to/the game.exe"  # choose your own copy of the game
./Start.command shaders all                   # prepare the shaders for exactly this graphics chip
./Start.command saves list                    # your saves, and those of other ports on this Mac
./Start.command alias 1                       # only for testing a hang of the graphics chip: 0, 1, 2, or auto for what this Mac gets
./Start.command update check                  # look for changes; nothing is built or switched without "install"
./Start.command update auto off               # the window no longer looks for updates by itself (or on)
./Start.command setup                         # build what is missing here, for example the Hybrid
./Start.command --help
```

## The first start

On a Mac that is not set up yet, the app shows one page with everything that would be downloaded, and after **Install** one page with the steps: Apple's
developer tools, Rosetta, Homebrew, Apple's Game Porting Toolkit, this project, Setup. Four of them need you, in any order; the rest goes by itself and
goes on after the app, the Mac or the network was off. Nothing is loaded, written or opened before the click on **Install**.

`app/package.sh` packs the same app into `HybridMac.dmg`, for people who have nothing yet. That one does not belong to a folder: it loads this
repository into `~/WinMac-Hybrid`, runs Setup, builds the app from it, puts that one in its own place and opens it. It never sees a password: Homebrew
comes as the signed package of its makers, checked before it is opened, and Apple's Installer asks. Nothing of the Mac that packs it is in the file;
`pruefen/test_paket.py` looks for that.

## Profiles

All profiles and the rules for the recommendation are in `profiles.json`. **Standard** was tested most, on an M5 Pro with 24 GB. **Compact** ran there
once, as the benchmark with Series S. Every other one is an estimate, and all but Standard say so. A setting that this Mac cannot do is grey, with the
reason. So is one that an older `winmac.exe` does not know, after going back to the version before, and a size that does not go with the console or the
output you chose. With Series S a button below **Output** changes to Series X, if this Mac can do that. Without title notes, yours or the ones Setup makes,
the game uses its own upscaler with Series X: **Standard**, **Max** and **MetalFX Max** then run at 1080p, rendered at 1280 × 720, and their texts say so.
Your choice is kept and counts in full as soon as the parts are there. A new profile needs only an entry in that file; `pruefen/test_optionen.py` then
checks it on twelve simulated Macs, with the private folder, without it, and with the title notes from Setup.

## Your private folder

Some parts can never be in this repo. Most people have none of them; the starter then says what goes without them. If you have them on another Mac,
send their folder `nur-lokal` over by AirDrop. Setup finds it in Downloads and asks. Or choose it, wherever it lies: **Private folder…** on the tab
**This Mac**, drag it onto the window, or `./Start.command private "/path/to/folder"`. It is copied to
`~/Library/Application Support/WinMac-Hybrid/nur-lokal`, nothing there is overwritten, and one sentence says what was found and whether Setup has to run
once more. `./Start.command check` names it too:

| In the folder | Name in the starter | What it allows |
|---|---|---|
| `titel.toml`, `schattenliste.txt` | title notes | with Series X: FSR 4, MetalFX, 4K and all sizes to render at. Without them there are only 1280 × 720 at 1080p and the game's own size at 1440p. Some savings too |
| `notizen/` | (made by Setup) | the same choices with Series X, from three files the original's author publishes. Some savings are off. Your own `titel.toml` goes first |
| `ersatz/` | ray tracing programs | our finer versions of them. Without it Setup builds those the original publishes |
| `nativ/bridge.patch.gz` | hand-written shaders | 0.7 to 1 ms less work per frame for the graphics chip (calculated). Setup builds them into the graphics bridge. If they were made for another version, the starter says so: then choose the folder of your first Mac again |
| `korrekturen/` | fixes for water and fog | against coloured specks at the edges of water. Setup makes this file from one the original's author publishes |
| `fsr4/` with `src` and `build` | FSR 4 runtime | FSR 4. A chip before the M5 also needs `fsr411_simd.metal` in it, which WinMac's own copy does not have. Above 1080p only if `build` has the parts for it, `fsr412_2160_…` and `fsr412_native_2160`. If it is missing, the window offers buttons below the option (with Series S, or with title notes): take it from a WinMac on this Mac, or choose its folder. If you put it there by hand, run Setup again: the graphics bridge is built with it. |

The FSR 4 runtime names the place of its weights with a full path. The starter corrects that path when the folder comes from another Mac.

## What happens at a start

1. The checks: your game, Wine, the graphics bridge with its hang protection, free memory and disk space, no second start.
2. Fresh copies of the Wine profile, your save and the prepared shaders. The game plays only on these copies; `sandbox-exec` closes the
   network and, for writing, everything else on your Mac. For the original WinMac it closes only the network.
3. The guard watches the graphics chip. If it hangs, the game is closed before the whole Mac freezes. This cannot be switched off. Only the
   original WinMac has no such guard. If the chip only drops out for a moment and then goes on working, the game goes on too. It is closed when
   nothing new gets done for six seconds after an error, when the chip drops out more than five times within a minute, or when macOS lets the
   game do nothing more on the chip. If the lost work was building the ray tracing structures, the game runs without ray tracing until its next
   start. After the game was closed, the starter looks at the chip. If it is free, you can start the game again right away. If it stays busy or
   a part of the game is still running, the starter stays locked until you restart the Mac. For test drives, `WINMAC_M4_WEITER=0` before the
   command of the starter makes every error end the game and lock the starter.
4. After the game your progress is kept as a copy, with the last ten sessions to go back to. Your original save is never changed.

A save from somewhere else comes in with **Import save…** or `./Start.command saves take "/path/to/it"`: from a folder at any height, a ZIP file, or one of
the three files of a slot. `./Start.command saves list` shows what other ports have on this Mac. For that it looks only at the places those ports describe,
and at folders in your home folder and its Applications, never in Desktop, Documents or Downloads: macOS would ask for permission there.

Everything is checked before anything is written: sizes, links, paths that lead out of a ZIP file, the game it belongs to, and whether the files of a slot
belong together. What the game has encrypted stays closed. The copy goes to `Saves/<title>/original`, in the form the program itself writes and with the
times of the slots. The next start begins with it, but only if there is no session yet: until you say so, or with `--play`, that one goes on. `--add` puts
only those slots beside yours whose place is free. What has to make way goes to `Saves/<title>/earlier`: the last ten sessions, and the last ten states
before slots were added. What you leave yourself for another save, your own progress or a copied one, is never deleted there. **Go back…** or
`./Start.command saves restore NAME` brings one back. If the Mac went off while you played, that progress is saved before anything else.

## Session log

Off by default. Low, Medium and High record more and more; the starter says what each level costs. The result is one ZIP file. Names, paths,
serial numbers, network and mail addresses are replaced before packing, and a second look refuses the file if something is left. Nothing is
sent without your click. `tools/logs/analyze.py LOG.zip [OTHER.zip]` reads one log or compares two.

While you play, the raw log takes at most 200 MB (it grows by about 2.5 MB per minute). In a session of more than about 70 minutes its middle is
left out, and the summary says so. After a clean end it is deleted.

`logs report --scene world` turns a session log into a short text for comparing: real frames only, from 2 minutes after loading to the end. It is
written the way the log analyzer of [MetalWatch VI](https://metalwatch-vi.github.io/bench/) reads it, and comes with two links, filled in: a message to
this project and their form. The ZIP file itself is for you, or for an issue about a fault: its `game.log` names programs and files of the game.

## Benchmark

`start --benchmark x` (or `s`) plays on the save in `benchmark/save.zip`, with the settings of the profile **Standard** (or **Compact**), the session log
on and frame generation off. It counts for 4 minutes, from 1 minute after the world is loaded, then it closes the game. "Loaded" means: of 150 frames in a
row at least 135 have 5 command buffers or more. The menu and the loading picture have 4 at most.

From your settings it takes only version and controller. It does not read your save, and it changes neither. It keeps no newly built shaders, so the next
one begins the same way. What this Mac cannot do is left out and named in the result. So is everything else that makes a difference: shaders that are not
prepared yet, title notes and fixes that are missing, or ones of your own. There is no result if less than nine tenths of the 4 minutes were pictures of
the world, because of a menu or a window in front of the game.

The ZIP file of a finished benchmark belongs into a public message: it has no `game.log` and no names of the other programs that were busy.

The game looks at how old a save is: 21 days after it was made it would begin in another place. So the benchmark sets the game's clock to one hour after the
save (`WINMAC_CLOCK_START`), on every day and every Mac. With a `winmac.exe` of an older version, which does not know that switch, the save counts for 20 days.

## Where things are

`~/Library/Application Support/WinMac-Hybrid/`: `pfade.json` (written by Setup), `vis-alias` (only after `alias`), `vis-alias-dropout` (an empty file, only on an M3 or M4, once the graphics chip dropped out there or a session was cut off: the game then starts with `WINMAC_M4_VIS_ALIAS=0`), `vis-alias-dropout-2` (the same, once it happened with that value too: [more careful settings](../../docs/tuning.md) join in), `auswahl.json` (your settings), `tasten-gezeigt` (an empty file: the window
has shown the keys on its own once), `controller-umgestellt` (an empty file: a choice **Xbox** of an earlier version has become **Controller**, or there was
none), `m5-gefragt` (an empty file: on an M3 or M4 the window has asked about **M3/M4 Experimental Shader Speedup** once, or you turned it on yourself), `update.json` (the
version before, when it last looked for an update, whether it may, which one you put off, and from which one you went back), `Saves/`, `Session Logs/`, `Sessions.noindex/` (the folder of
a running game, removed afterwards), `fassungen/` (built versions), `original/` (the original WinMac, if installed).

| File | What it does |
|---|---|
| `kern/optionen.py` | every option, its values, where its switch is in the source, and whether it was tested |
| `kern/umgebung.py`, `kern/grundschalter.json` | from your choice to the switches of the program |
| `kern/lage.py`, `kern/profile.py` | what this Mac can do, and which profile suits it |
| `kern/tasten.py` | the keys the window shows beside **Keyboard and mouse**. They have to agree with [GUIDE.md](../../GUIDE.md), `test_tasten.py` compares them |
| `kern/umstieg.py` | once per Mac: from the choice **Xbox** of an earlier version to **Controller**, and the sentence about it |
| `kern/popups.py` | the windows that open by themselves: which one, for which chip, and what is in it. What an update changed comes from `../update/changes.json` |
| `kern/lauf.py`, `kern/wache.py`, `kern/haengt.py`, `kern/nachher.py` | start, guard, and the look at the graphics chip afterwards |
| `kern/kopie.py`, `kern/staende.py`, `kern/einfuhr.py`, `kern/zaun.py` | copies, saves, saves from somewhere else, the fence around the game |
| `kern/protokoll.py`, `kern/privat.py`, `kern/monitor.py`, `kern/takt.py`, `kern/rohlog.py` | session logs |
| `kern/bericht.py` | from a session log to a text others can compare |
| `kern/benchmark.py`, `benchmark/save.zip` | the built-in benchmark, and the one save it plays on |
| `app/` | the window (SwiftUI). `build.sh` builds it, `applications.sh` puts it into Applications, `package.sh` packs it into a `.dmg` |
| `app/Window.swift`, `app/Pages.swift`, `app/Cards.swift`, `app/Steps.swift` | the frame, the tabs **Game**, **Picture**, **Shaders**, **Performance** and **This Mac**, the cards on them, the first steps |
| `app/Look.swift`, `app/Seaside.swift` | how the window looks: every colour, font and measure, how large all of it is in a window of any size, and the drawn place at the top |
| `app/Panels.swift`, `app/Controls.swift` | the parts all pages are made of, from the card to the switch |
| `app/Popups.swift` | what opens by itself: a new setting for this chip, or an update. The core says which one, the window only when |
| `../update/` | updates of this repo; in Terminal it can also set up the original WinMac next to it (`update.py original install`) |

## Tests

They start no game, need no network and change nothing outside a temporary folder:

```sh
cd tools/starter/pruefen
for t in test_*.py; do /usr/bin/python3 -I -B $t; done
```

`test_lauf.py` plays whole sessions with a stand-in for Wine: a clean end, a crash, a hang, a full emergency stop, the app closed in the middle.
`test_fenster.py` clicks through the window without showing it, with the same stand-in, reads what its pages and menus say, and looks whether every page
fits into every size of it. `test_erststart.py` does the same with the first start, on a Mac made of stand-ins: every step missing, the network or the
power gone, a wrong signature, no room. `test_paket.py` packs the `.dmg` from the last commit and looks into it. `test_belege.py` looks up every switch in
the source of this repo. `test_optionen.py` calculates every allowed combination. `bilder.sh` builds a small tool that draws the window into a picture
file: every tab, sheet and page, light or dark, in any size. `Picture.swift` names them all. A change that makes a page higher needs a look at the table
in `Fit` (`app/Look.swift`): `test_fenster.py` says so if a page no longer fits.
