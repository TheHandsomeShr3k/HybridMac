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
./Start.command keys set foot.jump Mouse4 Space  # put an action on other keys ("keys" lists all of them, "keys reset" takes it back)
./Start.command shaders all                   # prepare the shaders for exactly this graphics chip
./Start.command start --skip-native           # start although this version needs "shaders all" first (see below), to look for an error or for a test
./Start.command saves list                    # your saves, and those of other ports on this Mac
./Start.command controller set dualsense.R1 RT  # let a button of your controller do something else ("controller" shows all of them, "controller reset" takes it back)
./Start.command trial wait                    # only for testing when the graphics chip drops out now and then: compare, no-wait, one-queue and more, or off. It ends with the next update. Without a name it lists them
./Start.command hanglog on                    # if the graphics chip hangs now and then: the session log says where it stopped (or off)
./Start.command speedlog on                   # if this Mac is slower than it should be: the session log gets a table of GPU times (or off)
./Start.command update check                  # look for changes; nothing is built or switched without "install"
./Start.command update auto off               # the window no longer looks for updates by itself (or on)
./Start.command update versions               # the last five versions to go back to. "update back NAME" goes to one of them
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

## When the game waits for "Make native"

A new version, or a new macOS, can need shaders this Mac does not have. Without them the game would make them while you play, and that stutters; some old ones
can even stop the graphics chip for seconds. So if everything was ready here once, the game starts only when it is again. The shader workshop decides that, in
one place, and says why and how long it takes ([../shader-werkstatt/README.md](../shader-werkstatt/README.md), "When the game waits"). The starter passes it on:

- In the window the big button is **Make native** until the shaders are ready. No key and no benchmark is a way around it. A window tells you once for each
  version, and the last sentence of the update says it too.
- In Terminal `start` says it and ends with code 79. Nothing is copied or started. `check` names it as missing. (78 means: locked until the Mac was restarted.)
- `start --skip-native` starts all the same. It is there to look for an error, and for tests. The game then makes the missing shaders while you play.
- Pausing it or a full disk changes nothing. The window says how much space is missing, and as soon as there is room its button works.
- If the workshop stopped twice in a row with an error of HybridMac's own, the game starts, and a sentence says why. If it cannot say anything at all, the game starts as always.

Whoever has never made the shaders ready is not held up: the first steps in the window recommend it, no more. The original WinMac has shaders of its own.

## Profiles

All profiles and the rules for the recommendation are in `profiles.json`. **Standard** was tested most, on an M5 Pro with 24 GB. **Compact** ran there
once, as the benchmark with Series S. Every other one is an estimate, and all but Standard say so. The first rule that fits this Mac counts. It can ask for the
number of graphics cores (`cores_from`, `cores_to`; a Mac that does not tell them never fits such a rule) and for settings that have to work here (`needs`):

| Mac | Recommended | Without FSR 4 |
|---|---|---|
| M5 Max or Ultra with 36 GB or more | Max: Series X, 1440p from 1472 × 828 | the same, MetalFX fills in |
| M5 Pro, Max or Ultra with 24 GB or more | Standard: Series X, 1080p from 1280 × 720 | the same, MetalFX fills in |
| M5 with up to 10 graphics cores | Light: Series S, 1080p from 960 × 544 | Compact |
| M6 | Compact: Series S, 1080p from 1280 × 720 | the same, MetalFX fills in |
| M3 or M4 Max and Ultra with 36 GB or more and at least 32 graphics cores | Standard | MetalFX Max |
| M3 Max with 30 graphics cores | Compact | MetalFX Max |
| Every other M3 and M4 | Light | MetalFX |
| M1 and M2 with up to 20 graphics cores | Basic Light: Series S with MetalFX, 1080p from 960 × 544, no ray tracing | the same |
| Every other M1 and M2 | Basic: the same from 1280 × 720 | the same |

Where FSR 4 is missing and Setup can get it, the recommendation says which profile it would be then and which button gets it. `earlier` holds what was recommended
until 29 December 2026, where that changed. Whoever still has exactly these settings is asked once whether HybridMac should use the new ones; nobody's settings
change by themselves, and somebody with own settings, or with a good session or a benchmark that already ran with one of the new ones, is not asked. Neither is
somebody who chose another upscaler in the F10 menu of the game, has not played yet, or has just chosen these settings in the window.

A setting that this Mac cannot do is grey, with the reason. So is one that an older `winmac.exe` does not know, after going back to the version before, and a size that does not go with the
output you chose. Series S has the same sizes as Series X, and 4K needs 24 GB of memory with both. Without title notes, yours or the ones Setup makes,
the game uses its own upscaler with Series X: **Standard**, **Max** and **MetalFX Max** then run at 1080p, rendered at 1280 × 720, and their texts say so.
Your choice is kept and counts in full as soon as the parts are there. A new profile needs only an entry in that file; `pruefen/test_optionen.py` then
checks it on twelve simulated Macs, with the private folder, without it, and with the title notes from Setup, and what every chip from M1 to M6 gets.

## Your private folder

Some parts can never be in this repo. Most people have none of them; the starter then says what goes without them. If you have them on another Mac,
send their folder `nur-lokal` over by AirDrop. Setup finds it in Downloads and asks. Or choose it, wherever it lies: **Private folder…** on the tab
**This Mac**, drag it onto the window, or `./Start.command private "/path/to/folder"`. It is copied to
`~/Library/Application Support/WinMac-Hybrid/nur-lokal`, nothing there is overwritten, and one sentence says what was found and whether Setup has to run
once more. `./Start.command check` names it too:

| In the folder | Name in the starter | What it allows |
|---|---|---|
| `titel.toml`, `schattenliste.txt` | title notes | with Series X: FSR 4, MetalFX, 4K and all sizes to render at. Without them there are only 1280 × 720 at 1080p and the game's own size at 1440p. Some savings too |
| `notizen/` | (made by Setup) | the same choices with Series X, from nine files the original's author publishes. Some savings are off. Your own `titel.toml` goes first |
| `ersatz/` | ray tracing programs | finer versions of them, made for HybridMac. Without it Setup builds those the original publishes |
| `nativ/bridge.patch.gz` | hand-written shaders | 0.7 to 1 ms less work per frame for the graphics chip (calculated). Setup builds them into the graphics bridge. If they were made for another version, the starter says so: then choose the folder of your first Mac again |
| `korrekturen/` | fixes for water and fog | against coloured specks at the edges of water. Setup makes this file from one the original's author publishes |
| `fsr4/` with `src` and `build` | FSR 4 runtime | FSR 4. A chip before the M5 also needs `fsr411_simd.metal` in it, which WinMac's own copy does not have. Above 1080p only if `build` has the parts for it, `fsr412_2160_…` and `fsr412_native_2160`. If it is missing, the window offers buttons below the option (with Series S, or with title notes): take it from a WinMac on this Mac, or choose its folder. If you put it there by hand, run Setup again: the graphics bridge is built with it. |
| `redstone/` with `redstone.json` | AMD Redstone | **AMD Redstone** under **Frame generation**, on every Apple chip. Setup makes this folder on your Mac from a file of AMD's: the button **Get FSR 4 and Redstone**, or **Get AMD Redstone** if FSR 4 is there. It is made for the M5, other chips take longer for it, and the window says how much I expect. On an M5 or newer it is what I recommend: there it turns itself on once, as soon as it is there, unless you have set frame generation yourself. Only together with FSR 4. It goes at every output, and was played at 1080p rendered at 1280 × 720 so far: only there I recommend it |

The FSR 4 runtime names the place of its weights with a full path. The starter corrects that path when the folder comes from another Mac.

## What happens at a start

1. The checks: your game, Wine, the graphics bridge with its hang protection, free memory and disk space, no second start. And the starter may not be
   older than the program: two folders with HybridMac share one program, and after an update in one of them the starter in the other does not know its
   switches. It says so and names the folder. The session log names the commits of both.
2. Fresh copies of the Wine profile, your save and the prepared shaders. The game plays only on these copies; `sandbox-exec` closes the
   network and, for writing, everything else on your Mac. For the original WinMac it closes only the network.
3. The guard watches the graphics chip. If it hangs, the game is closed before the whole Mac freezes. This cannot be switched off. Only the
   original WinMac has no such guard. The chip hangs when it is busy and finishes nothing for six seconds, or for twelve if it does not even do the
   tiny tasks that the bridge gives it meanwhile. If macOS calls it idle, it takes twelve too, and only counts if the pictures do not wait for the window, which can be covered or minimized for as long as you like.
   If the chip only drops out for a moment and then goes on working, the game goes on too. It is closed when
   nothing new gets done for six to twelve seconds after an error, when the chip drops out more than ten times within a minute, or when macOS lets the
   game do nothing more on the chip and a new way there does not help. If the lost work was building the ray tracing structures, the game runs without ray tracing until its next
   start. After the game was closed, the starter looks at the chip. If it is free, you can start the game again right away. If it stays busy or
   a part of the game is still running, the starter stays locked until you restart the Mac. If macOS itself does not let go of the game's process, which
   happened once after a dropout, the starter waits 15 seconds, finishes the session log and says so. You can play again, and that process goes away with
   your next restart. For test drives, `WINMAC_M4_WEITER=0` before the
   command of the starter makes every error end the game and lock the starter.
4. After the game your progress is kept as a copy, with the last ten sessions to go back to. Your original save is never changed.

The game passes tens of thousands of shader programs at the start and draws with only some of them. On a Mac with less than 32 GB of memory the program
keeps them in one file on the disk until they are needed (`WINMAC_SPILL_SHADERS`), and the starter keeps that file for the next start, in
`Gelernt.noindex/programs/`. So it is written once: about 0.7 GB, never more than 1.6 GB. It should save about 0.5 GB of memory. That is an estimate, nobody has
measured it in the game yet. You can delete the folder at any time, then the next start writes the file again.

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

On by default, on Medium. Low, Medium and High record more and more; the starter says what each level costs. The result is one ZIP file. Names, paths,
serial numbers, network and mail addresses are replaced before packing, and a second look refuses the file if something is left. So are the names of the
game's files and folders (`G:#.rpf`), its title number, the servers it looks for, and in a crash report of macOS whatever names this Mac or another program.
How busy other programs were at the start is in it, and how much memory browsers, other apps, macOS and Windows programs held then, but not what they are called. Only programs of macOS itself are named. On Medium and High it says as well who else used the graphics chip: programs of
macOS by name, of all others only what kind it was, such as a web browser. It also says how the sessions before it went, as far as their logs are still
there: how many with each version, for how long and how they ended, but not when. `tools/logs/analyze.py LOG.zip [OTHER.zip]` reads one log or compares two.
After `hanglog on` it also has a file in `hangs/` for [every order the graphics chip stood in](../../docs/tuning.md): checksums, counts and times, no names.

A stutter in the log is a frame that takes at least twice as long as the usual one of the minute before it, and never less than 50 ms; the log names the limit that
applied. Until version 2026-12-29 it was every frame of 50 ms or more, which on a Mac with 20 frames per second is every second one. `analyze.py` counts such a
log again the new way, so two logs can be compared. How many frames took 50 ms or more is still there, on a line of its own.

Until 26 December 2026 the log was off by default, and every `auswahl.json` of that time says so. Once per Mac it is switched on, with a sentence about it.
After that it stays the way you set it. The original WinMac keeps the setting it had.

After a game the window shows the log, and on top of it what went wrong. "Where was it?" (driving, on foot, a cutscene, loading, the menu) puts one word ahead
of your own: no log knows that, because nothing here looks into the game. **Share log…**, or `logs share [LOG] [--text="what happened"]`, fills in a message to
this project: the title says what happened on which Mac, then come your words and the most important numbers. A link cannot attach a file, so the window copies
the ZIP file for ⌘V and shows it in Finder; from Terminal it has to be dragged into the message. Nothing is sent by itself: the message opens in your browser,
and only you can send it, with your GitHub account.

After a crash a ticket comes instead of the log, right away or when the window opens the next time. A crash is a hang of the graphics chip, an end with an error
code, an end by macOS for lack of memory, or a session without an end if the Mac has restarted since it began. What you end yourself is none, not even by force, and
neither is a dropout the game survived. It asks about the last session only, once, and only if that ran with this version. If the Mac went off, the session has no log
yet: the window has it made when it opens, with your progress, and does not wait for the next start (`logs rescue`).

A log is deleted 72 hours after its last change, and so is what is left of a session that did not end cleanly. The starter looks for them when the window
asks for its state, before every start and after packing, but never while a game runs. The result of a finished benchmark stays, and so do logs an
earlier version wrote. Besides that only the ten newest logs are kept, and the ten newest results.

While you play, the raw log takes at most 200 MB (it grows by about 2.5 MB per minute). In a session of more than about 70 minutes its middle is
packed meanwhile, about 8 MB an hour in a file beside it: one line for each picture in place of some eighteen about the graphics chip, and every other
line as it was. So every number in the log counts the whole session, however long it was. That takes 57 to 71 ms of one processor core a minute, about
a thousandth of it (measured twice without the game on an M5 Pro, with a log of three and a half hours). Only `frames.csv` and `game.log` leave out
most of the middle, so that the file stays small, and the summary says so. If something floods the raw log, with more than about 30 MB a minute or 1 GB
in all, the rest of the middle is left out after all, and the summary says that, too. After a clean end the raw log is deleted.

`logs report --scene world` turns a session log into a short text for comparing: real frames only, from 2 minutes after loading to the end, without the time
in menus. Frame generation may have been on: its frames are left out, and the text says so. It is written the way the log analyzer of
[MetalWatch VI](https://metalwatch-vi.github.io/bench/) reads it, and comes with two links, filled in: a message to this project and their form. **Send to
HybridMac…** and **Submit to MetalWatch** in the window open one each. Their form takes text only, and at its end there are two boxes to tick.

## Benchmark

`start --benchmark x` (or `s`) plays on the save in `benchmark/save.zip`, with the settings of the profile **Standard** (or **Compact**), the session log
on and frame generation off. It counts for 4 minutes, from 1 minute after the world is loaded, then it closes the game. "Loaded" means: of 150 frames in a
row at least 135 have 5 command buffers or more. The menu and the loading picture have 4 at most.

From your settings it takes only the version, the controller, the mouse beside it, the button symbols and **M3/M4 Experimental Shader Speedup**
(`EIGEN` in `kern/benchmark.py`), and nothing from the F10 menu. It does not read your save, and it changes neither. It keeps no newly built shaders, so the
next one begins the same way. What this Mac cannot do is left out and named in the result. So is everything else that makes a difference: shaders that are not
prepared yet or come from an earlier version, title notes and fixes that are missing, or ones of your own, and what somebody switches with F7 or F10 while it
runs. There is no result if less than nine tenths of the 4 minutes were pictures of the world, because of a menu or a window in front of the game.

The text of the message is enough. Whoever likes drags the ZIP file of a finished benchmark into it too: it has no `game.log`. After
`speedlog on` the file is what counts, and the message asks for it: it also has `gpu-times.txt`, [what takes how long on the graphics chip](../../docs/tuning.md): checksums and times, no names.

The game looks at how old a save is: 21 days after it was made it would begin in another place. So the benchmark sets the game's clock to one hour after the
save (`WINMAC_CLOCK_START`), on every day and every Mac. With a `winmac.exe` of an older version, which does not know that switch, the save counts for 20 days.

## Where things are

`~/Library/Application Support/WinMac-Hybrid/`: `pfade.json` (written by Setup), `trial` (only after `trial`: the name, and the update it was chosen for), `hanglog` and `speedlog` (empty files, only after `hanglog on` and `speedlog on`), `vis-alias` (a value set by hand with a version up to 2026-12-28-3), `vis-alias-dropout` and `vis-alias-dropout-2` (left by versions up to 2026-12-26-6 on an M3 or M4; the next start removes all three), `auswahl.json` (your settings), `tasten.json` (the keys you changed, only while there are any), `f10.json` (what you chose in the F10 menu of the game and the window does not have; can be deleted), `tasten-gezeigt` (an empty file: the window
has shown the keys on its own once), `controller-umgestellt` (an empty file: a choice **Xbox** of an earlier version has become **Controller**, or there was
none), `log-umgestellt` (an empty file: the session log an earlier version had off has been switched on, or there was none to switch), `redstone-umgestellt` (an empty file: frame generation has turned itself on with AMD Redstone, or you have set it yourself),
`redstone-gezeigt` (an empty file: the window has told you about AMD Redstone, or you chose it yourself), `native-gezeigt` (the version for which the window has told you that it needs new shaders), `m5-gefragt` (an empty file: on an M3 or M4 the window has asked about **M3/M4 Experimental Shader Speedup** once, or you turned it on yourself), `ohne-strahlen-gefragt` (an empty file: after a session with three or more dropouts on an M3 or M4 the window has asked once whether to turn ray tracing off), `bildformat-gefragt` (the window has asked how the game should fill the screen, or you chose it yourself. In it is what you chose: it counts while `auswahl.json` does not name a shape), `redstone-statt-gesagt` (why AMD Redstone, which you chose, did not work here, once for each reason the window has told you), `fenster-heute` (the date, and which questions and recommendations you have answered that day: after two the others wait until tomorrow), `lange-sitzung-gefragt` and `absturz-gefragt` (the session whose ticket you answered last, after a long one and after a crash, or `never`, and which pictures there have been in this round), `bessere-gefragt` (which new recommended settings the window has asked you about, one in each line; without it, it asks again), `update.json` (the
version before, when it last looked for an update, whether it may, which one you put off, and from which one you went back), `Saves/`, `Session Logs/`, `Sessions.noindex/` (the folder of
a running game, removed afterwards), `controller.json` (what you set for your controllers, for each kind apart; only there while something is not as it comes), `Gelernt.noindex/` (shaders the game built while you played, and its programs on the disk; can be deleted), `fassungen/` (built versions), `original/` (the original WinMac, if installed).

| File | What it does |
|---|---|
| `kern/optionen.py` | every option, its values, where its switch is in the source, and whether it was tested |
| `kern/umgebung.py`, `kern/grundschalter.json` | from your choice to the switches of the program |
| `kern/lage.py`, `kern/profile.py` | what this Mac can do, and which profile suits it |
| `kern/messlauf.py` | which of HybridMac's own ways through FSR 4 Setup measured to be faster on this chip (M1 to M4) |
| `kern/tasten.py` | every action of the game with its keys, the ones you changed, and what the window shows beside **Keyboard and mouse**. The table has to agree with `gameinput_bindings.rs` and [GUIDE.md](../../GUIDE.md), `test_tasten.py` compares them |
| `kern/lagen.py` | what each button of the game does on foot, in a car, in the water and so on, with both control schemes, for the tab **Controls** |
| `kern/f10.py` | keeps what you change in the game's F10 menu: in `auswahl.json` what the window has too, the rest in `f10.json` |
| `kern/controller.py` | what you set for each kind of controller: checks it, keeps it in `controller.json` and tells the game, a running one too ([docs/macos.md](../../docs/macos.md#game-controllers)) |
| `kern/umstieg.py` | once per Mac: from the choice **Xbox** of an earlier version to **Controller**, the session log from off to on, and the sentences about it |
| `kern/werkstatt.py` | asks the shader workshop how far it is, and whether the game waits for it |
| `kern/popups.py` | the windows that open by themselves: which one, for which chip, and what is in it, also the question after a session with dropouts, the tickets after a long or a fast one and after a crash, and the one about 3× and 4×. What an update changed comes from `../update/changes.json` |
| `kern/bildformat.py` | which shape of the picture suits the screens of this Mac, and what the window that asks for it draws and says. The sizes stand in `kern/optionen.py`, `FORMATE` |
| `kern/quelle.py`, `kern/wechsel.py` | whether the window belongs to these files. A window from before an update is closed and the new one opened, as soon as nothing runs and nothing is open in it |
| `kern/lauf.py`, `kern/wache.py`, `kern/haengt.py`, `kern/nachher.py` | start, guard, and the look at the graphics chip afterwards |
| `kern/loslassen.py` | after the game no trigger of a DualSense stays hard, also when the game crashed |
| `kern/kopie.py`, `kern/staende.py`, `kern/einfuhr.py`, `kern/zaun.py` | copies, saves, saves from somewhere else, the fence around the game |
| `kern/protokoll.py`, `kern/privat.py`, `kern/monitor.py`, `kern/takt.py`, `kern/rohlog.py`, `kern/mitte.py` | session logs |
| `kern/bericht.py` | from a session log to a text others can compare, and to a message that is filled in |
| `kern/benchmark.py`, `benchmark/save.zip` | the built-in benchmark, and the one save it plays on |
| `app/` | the window (SwiftUI). `build.sh` builds it, `applications.sh` puts it into Applications, `package.sh` packs it into a `.dmg` |
| `app/Window.swift`, `app/Pages.swift`, `app/Cards.swift`, `app/Steps.swift` | the frame, the tabs **Game**, **Controls**, **Picture**, **Shaders**, **Performance** and **This Mac**, the cards on them, the first steps |
| `app/Look.swift`, `app/Seaside.swift` | how the window looks: every colour, font and measure, how large all of it is in a window of any size, and the drawn place at the top |
| `app/Panels.swift`, `app/Controls.swift` | the parts all pages are made of, from the card to the switch |
| `app/Keyboard.swift`, `app/KeyBindings.swift` | what macOS calls a key, what stands on it, where it lies and which one was pressed; and the sheet that puts an action on another one |
| `app/Pads.swift`, `app/PadArt.swift` | the drawn controllers with what the fingers do, and the sign of every button; and the shapes they are made of |
| `app/KeyboardSketch.swift` | the drawn keyboard and mouse, with what every key does |
| `app/ControlsPage.swift`, `app/PadBoard.swift`, `app/KeysBoard.swift` | the tab **Controls**: its cards, the controller with a line from every button to what it does, and the same for the keyboard and the mouse |
| `app/Controller.swift`, `app/PadHub.swift` | what is chosen there and how it is changed, and how sticks are calibrated; and the controllers that are connected, with what the fingers do |
| `app/Popups.swift` | what opens by itself: new shaders this version needs, a new setting for this chip, or an update. The core says which one, the window only when |
| `app/Shapes.swift`, `app/Devices.swift`, `app/Drive.swift`, `app/Screens.swift` | the one that asks how the game should fill the screen, with the screens of this Mac drawn, and which screens there are |
| `app/Ticket.swift`, `app/TicketScenes.swift`, `app/CrashScenes.swift` | the ticket after a long or a fast session and its eighteen pictures, and the one after a crash with eighteen of its own |
| `app/Dial.swift` | the one that says that AMD Redstone can make up to three pictures for each real one |
| `app/Renewal.swift` | the same from the side of the window: after an update or **Go back** it opens the other one and quits by itself |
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
power gone, a wrong signature, no room. `test_wechsel.py` puts a new window in the place of
an old one, and looks that nothing else is ever closed. `test_paket.py` packs the `.dmg` from the last commit and looks into it. `test_belege.py` looks up every switch in
the source of this repo. `test_optionen.py` calculates every allowed combination. `bilder.sh` builds a small tool that draws the window into a picture
file: every tab, sheet and page, light or dark, in any size. `Picture.swift` names them all. A change that makes a page higher needs a look at the table
in `Fit` (`app/Look.swift`): `test_fenster.py` says so if a page no longer fits.
