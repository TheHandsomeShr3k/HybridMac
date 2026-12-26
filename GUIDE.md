# From an empty Mac to the running game

Three steps. Everything after them is for looking things up. This text is in the app too: click **Guide** at the top right.

## The three steps

**[Download HybridMac.dmg](https://github.com/TheHandsomeShr3k/HybridMac/releases/latest/download/HybridMac.dmg)**

1. Open the file and drag **HybridMac** onto **Applications**.
2. Open HybridMac there. The first time, macOS does not open it. Click **Done**, then open **System Settings**, go to **Privacy & Security**, scroll
   down and click **Open Anyway**. macOS asks for the password of an administrator of this Mac.
3. Click **Install**. The window lists every download before it starts. Then four things are yours, in any order:

| In the window | What you do |
|---|---|
| **Apple's developer tools** | macOS opens a window of its own. Click **Install**, then **Agree**. |
| **Rosetta** | Click **Agree and install**. |
| **Homebrew** | Click **Open the installer** and go through it. It asks for the password of an administrator of this Mac. |
| **Apple's Game Porting Toolkit** | Click **Open Apple's page**, sign in with any Apple account, download the newest toolkit (tested with 4.0 beta 4) and leave the file in Downloads. You do not have to open it. |

Everything else goes by itself. You can close the app or restart the Mac: open HybridMac again, and it goes on where it was. When it is done, the
window shows what is left: **Choose game…** and pick the `.exe` in the folder of your own copy, **Make native**, and then **Start game**.

This way is new since 25 December 2026. We went through it with a stand-in for everything it loads, not yet on a Mac that had nothing. The way through
Terminal, further down, is the older one.

From then on open **HybridMac** in your **Applications** folder, like any other app.

| | How long on an M5 Pro |
|---|---|
| Install | about 6 minutes, plus the downloads |
| Make native, once per Mac | 27 minutes, more on a chip with fewer cores |

Measured on one MacBook Pro with M5 Pro. The time for Install is added up from its parts.

## What you need

- A Mac with Apple Silicon and **macOS 27**. On an older macOS the window says so before it loads anything. Ray tracing needs an M3 or newer.
- 24 GB of memory for the Series X profiles, 16 GB for Series S. 20 GB of free disk space for Setup, 2 GB more if Apple's
  developer tools are not there yet, and 15 GB for the shaders.
- Your own copy of the game on this Mac: the folder with its `.exe` and `shaders.rpf`.

Nothing else. You do not have to look for Wine or put it anywhere: Setup gets everything itself. A ready-made Wine from the web does not help
here, not even a newer one. It lacks our changes, Apple's translator for the code of the game, and a start program with a signature that Apple
only gives to certain developers.

## With one line in Terminal instead

It does the same as the download. The line for step 2:

```sh
/bin/zsh -c "$(curl -fsSL https://raw.githubusercontent.com/TheHandsomeShr3k/HybridMac/main/install.sh)"
```

1. Open **Terminal**: press Command and Space together, type `Terminal`, press Enter.
2. Copy the line above, paste it there with Command and V, and press Enter. If you are asked something, type **y** and press Enter. If you are
   asked for the password of an administrator of this Mac, type it and press Enter; nothing appears while you type.
3. Apple's page opens in your browser. Sign in with any Apple account, download the newest **Game Porting Toolkit** and leave the file in Downloads.
   You do not have to open it. If the file is there already, the page stays closed.
4. Wait until the window of HybridMac opens. Click **Choose game…** and pick the `.exe` in the folder of your own copy. Then click
   **Make native**.
5. When that is done, click **Start game**.

What the line does:

1. It names what this Mac still needs and asks once: Homebrew with Apple's Command Line Tools, and Rosetta 2.
2. It loads HybridMac into the folder `WinMac-Hybrid` in your home folder.
3. Setup shows one list of everything it downloads: what, from where, how big. Together that is about 4 GB on a new Mac. It asks once.
4. Setup takes Apple's toolkit out of Downloads. If it is not there yet, Setup waits and goes on by itself.
5. It builds WinMac here. You do not have to be there for that. Then it puts the app into Applications and opens it.

If you stop it, or if something is missing, paste the line again, or double-click `Start.command` in the folder `WinMac-Hybrid`. Nothing that is
finished is done twice.

## What macOS may ask

| macOS asks | Answer |
|---|---|
| to install the command line developer tools | **Install** |
| whether HybridMac or Terminal may open files in Downloads | **Allow**. Setup looks for the toolkit there. Terminal also asks for the Desktop |
| whether an app may look for devices in your local network | **Don't Allow** is fine. The game does not need it |

## Where everything is

| What | Where |
|---|---|
| The app you open | **HybridMac** in **Applications**. Where that folder needs a password, in the folder Applications in your home folder |
| What Setup built, your settings, the prepared shaders, and in `Saves` your progress | `~/Library/Application Support/WinMac-Hybrid` |
| This project with its source code and `Start.command`. The app works with it, so keep it | `~/WinMac-Hybrid` |

`~` is your home folder. In Finder, **Go > Go to Folder…** opens such a place. Your copy of the game stays where it is. If you move the folder of the
project, open `Start.command` in it once; then the app finds it again.

## How to remove it

Copy `Saves` to another place first if you want to keep your progress; **Import save…** takes it back later. Then quit the app and move the three
things in the table to the Trash. Setup's work files in `~/Library/Caches/winmac-hybrid` can go too. The build tools from Homebrew stay, because other
programs may use them. Your copy of the game was never changed.

## A private folder from another Mac

Most people have none and need none. If you already use HybridMac on another Mac of yours and have parts of your own there, send its folder
`nur-lokal`, or the folder around it, to this Mac by AirDrop. It lands in Downloads. Setup finds it there and asks whether to use it.

Later it goes like this: click **Private folder…** on the tab **This Mac** and choose the folder, wherever it lies, or drag it onto the window. It is
copied. What you already have is never overwritten or deleted; where something differs, you are asked. Then the window says what was found and
whether Setup has to run once more.

The folder can hold an FSR 4 runtime, notes about the game and shaders of your own. **Never upload it.** Without it the game uses FSR 4 if a WinMac on
this Mac has it, otherwise MetalFX. [What else is different then](README.md).

## FSR 4

FSR 4 needs AMD's runtime, which may not be part of this project. If there is a WinMac on this Mac that has FSR 4, there is nothing
to do: Setup and every update copy the runtime from there, test it on your graphics chip in a few seconds and build it in. WinMac itself is not
changed, and you can delete it later. Only a folder in another place that you once gave Setup with `--fsr4` stays in use without a copy: run
`./Start.command fsr4 "/path/to/that/folder"` once before you delete that one.

**With Series X the runtime alone is not enough.** There HybridMac also needs title notes: a few places in the game, which are not part of this project.
Setup makes them on your Mac from three small files on the page of the original's author, if you allow the download. They fit one version of the game; with
any other one they are not used. Without them the game keeps its own upscaler, and the window shows no button for FSR 4. Series S works without them.
The game was run with the ones from Setup on 25 Dec 2026, on an M5 Pro: FSR 4 worked with Series X.

If nothing is found, the tab **Picture** shows **Choose FSR 4 folder…** below **FSR 4**. Choose the folder of a WinMac that has FSR 4, the runtime itself (a
folder with `src` and `build` in it), or the private folder of your other Mac. HybridMac knows the runtime in the versions 3.2, 4.7 and 4.8. The
first and the last were tried, on one M5 Pro.

**On M1 to M4** FSR 4 is off at first, and MetalFX does the upscaling. You can switch it on. These chips compute it in another way: the picture is the
same bit for bit, but it takes longer. We could only try that way on an M5 Pro, without the game: 2.2 ms for each picture instead of 1.2 ms, and MetalFX
took 0.5 ms. A smaller chip takes longer than that. Nobody has tried it on an M1 to M4 yet. If the game gets slower with it, switch it off again. The
runtime needs one more file there, `fsr411_simd.metal`. The port has it, WinMac's own copy does not. If it is missing, Setup says so.

## The same by hand

In Terminal, one after the other. Skip what you already have:

```sh
xcode-select --install
softwareupdate --install-rosetta
```

Install Homebrew as [brew.sh](https://brew.sh) says. Then load this repository:

```sh
git clone https://github.com/TheHandsomeShr3k/HybridMac ~/WinMac-Hybrid
```

Then double-click **`Start.command`** in that folder.

[GitHub Desktop](https://desktop.github.com) works too (**File > Clone Repository**), and so does **Download ZIP** on GitHub. The download at the top is
better than the ZIP: macOS may refuse to open `Start.command` from a ZIP with a double click, and the first update has to load the history of
the repository first.

## The shaders

**Make native** on the tab **Shaders** lets your Mac translate the shaders of your copy for exactly its own graphics chip. You can click **Pause**,
close the window, or restart the Mac, and go on later. Best plugged in, and with other programs closed.

This is needed once per Mac, and after an update once more for what is new (see "Updates"). Results from another Mac do not help, because they only fit
the graphics chip they were made on.

At its end it also looks for programs that write no memory, and makes a list of them (39 seconds on an M5 Pro). Behind them the graphics chip need not
wait before it goes on. On that Mac this took about 0.4 ms off each picture, measured in one drive. On an M3 or M4 the list is not used yet.

## Playing

The profile that suits this Mac is already chosen. The game opens full screen in Game Mode.

- The first start can stand still for several seconds while it loads, and the first minutes stutter more than later ones.
- You already have a save, from WinMac, from another port of the game or from another Mac? Click **Import save…**, see "Importing a save" below.
- Connect the controller before the start. The choice **Controller** takes a DualSense, a DualShock 4, an Xbox controller and every other one that
  macOS knows. **Only a DualSense was tested with the game so far**, the others with artificial controllers only. If you had chosen **Xbox** in an earlier
  version, HybridMac changes that to **Controller** once and tells you. What was called **Xbox** is now **Controller through Wine**.
- If yours does nothing, look whether macOS knows it: System Settings has a page **Game Controllers** once macOS has seen one. If yours is listed there
  and the game still does not answer to it, try **Controller through Wine** under **Controller**, and tell us in an issue on GitHub. If it is not listed,
  HybridMac cannot use it either. With a cable macOS has a driver for some Xbox controllers only ([which](docs/macos.md#game-controllers)).
- Without a controller you play with keyboard and mouse, see "Keyboard and mouse" below.
- When the controller switches itself off, the game is told so a second later, as on a console. Switch it on again and press a button, press one on
  another controller that is connected, or go on with the keyboard and the mouse. If the game does not answer to a controller, turn it off, wait two
  seconds and turn it on again before you restart the game.
  With a cable, macOS may first ask on a MacBook whether the accessory may connect: allow it, then click into the game.
- macOS shows the running game as **MetalSharp Wine**, for example in the menu bar and in the Dock. That is the start program of the Wine
  that Setup builds.
- Full screen with Game Mode, sound and a real controller, a DualSense, were in use for only a few minutes with that Wine. If one of them does not work
  for you, an issue on GitHub helps.

## Importing a save

**Import save…** shows the saves that WinMac and other ports have on this Mac: when you played last, and what the slots are called. Choose one. Or click
**Choose a file or folder…** for a ZIP file, the folder of a port you have played with, the folder `Saves` of another HybridMac, or one of the three files
of a slot (`manifest`, `0` or `1`).

HybridMac looks in the places other ports use, in your home folder and in its Applications. It does not look in Desktop, Documents or Downloads by itself,
because macOS would ask you for permission. If a port is there, choose its folder.

If you already have a save here, it asks what should happen:

| Answer | What it does |
|---|---|
| **Play from this save** | The next start begins with it. Your own progress is not lost, it stays under **Go back…**. |
| **Add its slots to my save** | Its slots come in beside yours. If you already use the place of one, that one is left out. Nothing of yours is replaced. |
| **Only copy it, for later** | You go on with your own progress. To switch later, choose **Go back…**, **To your original save**. |

A save is always copied, and what you choose is never changed. If you had copied another one before, that one moves to **Go back…**. What you leave for
another save, your own progress or a copied one, stays there for good. Beside it are your last ten sessions.

Every slot keeps its time. Which one the game offers first when an added one is newer than yours is not tested yet, so look at the name before you load.
A whole save from somebody else also has their settings in it, for example their language. You can change that in the game. Saves of a PlayStation or of the
Xbox app for Windows do not work. A RAR file has to be unpacked first.

## Keyboard and mouse

They always work, beside a controller too: the game sees one controller, and all of them move it. If a controller is connected and you want to
leave it alone, choose **Keyboard and mouse** under **Controller**. **Click into the game once.** From then on the mouse moves the camera and its
buttons work. **F8** (fn+F8 on a MacBook) gives the pointer back. Option+Esc does so too, and it opens the pause menu. A trackpad works like a mouse.
With a controller a click into the game hides the pointer as well, and F8 brings it back.

When you choose **Keyboard and mouse** for the first time, HybridMac shows the most important keys. Later the question mark beside it shows them again.

| Key | Button of a controller | What it does |
|---|---|---|
| **W A S D** | Left stick | Walk and steer. With the left Command key held you walk slowly |
| **Mouse**, or **I J K L** | Right stick | Camera |
| **Left mouse button**, or **O** | RT | Gas in a car, shoot on foot |
| **Right mouse button**, or **U** | LT | Brake and reverse in a car, aim on foot |
| **Shift** | Left stick, pressed | Run. In a car the horn |
| **Space** or **Return** | A | Jump, confirm. In a car the handbrake |
| **Left Control**, **C** or **Delete** | B | Crouch, back. In a car the headlights |
| **R** | X | Hit |
| **F** or **E** | Y | Get in and out of a car, interact |
| **Tab**, or the mouse wheel down | LB | Hold it for the weapon wheel. A short press puts the weapon away |
| **Q**, or the mouse wheel up | RB | Cover. In a car shoot |
| **Z**, or the middle mouse button | Right stick, pressed | Look behind, while you hold it |
| **V** or **M** | View | Map |
| **Esc** or **P** | Menu | Pause |
| **Arrow keys** | D-pad | Up is the phone, left and right are the radio and the indicators. Menus |

The letters stand for the places on a US keyboard. On a French keyboard you walk with Z Q S D, which are in the same places. On a German one look behind
is the key with Y on it.

The game only knows controllers. With **Controller** on *Keyboard and mouse* HybridMac puts the keys of this table into its hints, in place of the
buttons in the middle column, and those of the driving keys once you have pressed **G**. Only the left stick up or down keeps its picture then, because no
key does that while you drive. HybridMac needs the title notes for this, which Setup can get. Without them, and with every other choice, the hints show
the buttons of a controller. The right column is for the game's own control scheme **Default**,
which it starts with. Did you choose **Classic** in the game (Pause, Settings, Control Scheme)? Then set **Control scheme in the game** to `classic` on
the Controls page of HybridMac's menu (**F10**), and Shift, Space, Control, C and R do the same as before: on foot at once, in a car when you have
pressed **G** (below). There is no such setting for Left-Handed.

**Driving.** A controller drives with its triggers, so at first W does not drive a car: gas is the left mouse button or **O**. When you sit in a car,
press **G**. Now **W** is gas, **S** brakes and reverses, **Space** is the handbrake, **E** the horn, and the left mouse button shoots. A line at the top
of the picture says so. Getting out with F brings the walking keys back, and so does G. Until then W and S are gas and brake on the map and in menus too,
and on foot W shoots: if you left the car in another way, press G. In a plane or helicopter leave the driving keys off, because there W and S move the
nose.

**F10** (fn+F10 on a MacBook) opens HybridMac's own menu in the game. Its page **Controls** shows which key is which button, and there you can change how
fast the mouse turns the camera. The game never turns faster than with a stick pushed all the way. If quick turns are too slow, raise the camera's speed
in the game's own settings and lower the mouse's here. And if aiming feels uneven, switch **Pointer acceleration** off in macOS: System Settings,
**Mouse**, **Advanced…**.

Down on the mouse wheel is towards you, whatever **Natural scrolling** says. On a trackpad a short swipe with two fingers is one press, a long one
several. The buttons at the side of a mouse do nothing. And while you hold Command, macOS keeps its own shortcuts: with Space it opens Spotlight, with Tab
it switches to another app. There the pointer is free, and back in the game the mouse moves the camera again if the pointer is over the picture. If it is
not, click into the picture once. Control with an arrow key is a shortcut too and leaves the game, so crouch with **C** if you need the arrow keys then.

## What the settings do

A profile sets all of them at once. "Tested" on the card **Profile** means that we drove with it on an M5 Pro; every other profile says that it is an
estimate or not tested. Next to a single option stands "untested" or "older build" where that is so. The table follows the order of the tabs: **Version**
to **Screen** are on **Game**, **Output** to **Traffic** on **Picture**, **Start prewarmed** and **M3/M4 Experimental Shader Speedup** on **Shaders**, and the last three
on **Performance**.

| Setting | What it does |
|---|---|
| **Version** | Only there once you have set up the unchanged WinMac of its author next to HybridMac, in Terminal with `tools/update/update.py original install`. **Hybrid** is HybridMac: Wine and the graphics bridge run natively, only the game and WinMac itself are translated. **Original** is the other one. |
| **Console** | The console the game believes it runs on. Series X shows more detail. Series S needs less memory and stops at 1080p: the game has no room for more there. |
| **Controller** | **Controller** takes a DualSense, a DualShock 4, an Xbox controller and every other one that macOS knows, directly from macOS. Only a DualSense is tested so far. **Controller through Wine** is only for one that does not work that way. Keyboard and mouse work beside both. **Keyboard and mouse** ignores controllers. |
| **Screen** | Full screen with Game Mode, full screen without it, or a window. With the Wine that Setup builds, only the window goes without Game Mode. |
| **Output** | The size of the finished picture: 1080p, or with Series X also 1440p and 4K. With Series S these two are grey, and on a Mac with 24 GB of memory or more the button **Use Series X** below them changes that. 4K is new and ran in short tests only. Only a 4K screen shows all of it. |
| **Rendered at** | The size the game renders at before upscaling, from 1280 × 720 up to the size of the output, or the game's own choice. The size of the output itself is native: nothing is scaled up, and FSR 4 or MetalFX only smooths the edges. 2560 × 1440 is the most: with native 4K the game quits while it loads. More pixels show more, and every frame takes longer. 1080p begins with 1280 × 720, 1440p and 4K with 1472 × 828. Every other size is new and ran in short tests only, if at all; the window says so, and how many frames per second an M5 Pro made with it. What does not go with the output is grey, with the reason behind it. Series S always renders at 1280 × 720. Without the title notes Series X has only 1280 × 720 for 1080p and the game's own choice for 1440p. |
| **FSR 4** | Upscaling with FSR 4. It needs AMD's runtime (see "FSR 4" above), and above 1080p a runtime that has the parts for it. It takes M1 to M4 longer than an M5. Without it MetalFX or the game itself scales the picture. |
| **Sharpness** | Sharpening after upscaling. The game's own choice is the default. |
| **Frame rate** | The game itself asks for 30 frames per second. You can raise that limit to 40 or 60, or switch it off. The game's own clock keeps its pace, but nobody has driven a car with more than 30 yet. A higher limit makes nothing faster: how many frames you get depends on your Mac, and you never see more than your screen shows. Menus stay at 30, and so does about the first minute in the world. 40 is only even on a 120 Hz screen. |
| **Frame generation** | Off in every profile. Only with a frame rate of 30, and not at 4K. On, MetalFX makes one picture between every two real ones. That is meant to look smoother, but the game gets no faster. It costs graphics time and a little input delay, and fast pans can show streaks. In one test drive on an M5 Pro the screen showed 49 pictures per second instead of 27, and 25 of them were real. It needs an upscaler that knows depth and motion (FSR 4 or MetalFX), so with Series X the title notes. F10 switches it in the game, until the next start. |
| **FG motion clean-up** | Only with frame generation: less flicker around moving things. |
| **HDR** | Off in every profile. On, the game draws its picture for an HDR screen: lamps, the sun and the sky can shine brighter than the white of macOS. It needs a screen that can show at least twice its white, as the built-in one of a MacBook Pro. On any other one, and wherever the game stays with its usual picture, everything looks as before. It costs a little graphics time and memory, and it does not go together with frame generation. It was checked in the game on one M5 Pro, but only in saved pictures: nobody has seen it on a screen yet. |
| **Ray tracing** | Rays on the graphics chip, from M3 on. Off uses estimated light instead. |
| **Draw distance** | How far away the world keeps its detail. 100 % is the game's own setting. |
| **Pedestrians**, **Traffic** | How many are out. 100 % is the game's own setting. Costs CPU time above all. |
| **Start prewarmed** | Starts with the shaders this Mac has already prepared. Leave it on. |
| **M3/M4 Experimental Shader Speedup** | Recommended for M3 and M4, but tested only once so far: an M4 Max ran the whole benchmark with it, without an error of the graphics chip. Only there on these chips, and off until you turn it on. The window tells you about it once. Calculated, it brings about one frame per second. It leaves safety checks out of the shaders and turns on four speedups, as on an M5. The picture can be wrong, and the game can close. At worst the graphics chip hangs and the Mac has to be restarted; then HybridMac turns the setting off by itself. While you try it, set the **Session log** to **Medium** and take a screenshot (Shift-Command-3) of anything that looks wrong: the two together help to find the fault ("If something goes wrong" says how to share the log). Click **Make native** once after you turn it on: it prepares a second set of shaders beside the first, which takes about as long as the first time and up to 6 GB more. You can go back at any time, the first set stays ready. Until 26 December 2026 its name was "M5 shader speedups". |
| **Performance display** | macOS: Apple's Metal HUD. WinMac: the frame counter of the graphics bridge, which counts real frames and names generated ones separately. |
| **Session log** | Records how a session ran, in one file. Nothing is sent by itself. |
| **Hang protection** | Closes the game if the graphics chip hangs, before the whole Mac freezes. Always on. If the chip only drops out for a moment and goes on working, the game goes on too. On an M3 or M4 the next start then leaves out a setting that may be the reason. If it happens again, more careful settings join in. With ray tracing they cost some speed. |

## Benchmark

How fast is your Mac? The benchmark takes 4 minutes, with the same save and the same settings on every Mac. So the numbers can be compared, Series X
with Series X and Series S with Series S.

1. Prepare the shaders with **Make native** on the tab **Shaders**. Otherwise the game builds them during the benchmark, and the result is too low.
2. Click **Benchmark…** on the tab **Performance**, choose **Series X** or **Series S**, and click **Start benchmark**.
3. Go on with the story in the game's start menu. Raul's mission is right next to you: go there and start it. Cutscenes can be skipped.
4. Play on, without a break in the menu. The 4 minutes begin 1 minute after the world is loaded. Then the game closes by itself.
5. The result opens. **Send to HybridMac…** opens a message in your browser, filled in, and shows the log file in Finder. Drag that file into the
   message and send it. You need a GitHub account for that, it is free. Everyone can read both. They hold numbers and settings, and nothing of the game.
   Later you find the result on the tab **Performance**, on the card **Session log**, in the list of logs.

The settings are always these: 1280 × 720 shown at 1920 × 1080 with FSR 4, ray tracing on, draw distance 70 %, pedestrians and traffic 50 %. What your
Mac cannot do is left out, and the result says so. **Version** and **Controller** stay the way you chose them. Your own settings and your own save
are not touched. There is no result if a menu or another window was in front of the game for long.

The game itself asks for 30 frames per second and no more, and the benchmark keeps it that way, whatever you chose under **Frame rate**. So a Mac that
shows 30.0 may be faster than that. `gpu_ms` in the result is a hint: the time the graphics chip needs for one frame, out of 33.3 ms. No more than a hint,
because a chip with time to spare also runs slower.

In Terminal: `./Start.command start --benchmark x` (or `s`), and afterwards `./Start.command logs report`.

## Share how fast it runs

A session of your own can be shared too, if the **Session log** on the tab **Performance** was switched on before. Play one kind of scene for at least
5 minutes, without a break in the menu: the first 2 minutes after loading do not count. Then quit the game. In the window that comes, open
**Share the frame rate** and choose the scene.

| Button | What it does |
|---|---|
| **Send to HybridMac…** | Opens a message to this project in your browser, filled in. The text is enough, the log file stays with you. |
| **Send to MetalWatch…** | Opens the form of [MetalWatch VI](https://metalwatch-vi.github.io) in your browser, filled in. That page compares how fast such projects run on different Macs. |
| **Copy text**, **Save text…** | Only the text, for any other place |

The page gets the text when it opens. Only you can send it there, with your GitHub account, and then everyone can read it. The text says how many real
frames per second there were, on average and in the median, the slowest ones, the course over time, the scene, your chip, memory and macOS, the settings
and the exact version. Nothing is picked out: every frame of the measured time counts. Your name and the name of your Mac are not in it.

In Terminal: `./Start.command logs report --scene world` (or `water`, `street`, `cell`, `menu`, `replay`).

## If something goes wrong

| What you see | What to do |
|---|---|
| macOS does not open HybridMac | That is step 2 at the top. If **Open Anyway** is not there, open HybridMac once more and look again: the button stays for about an hour. |
| macOS says that HybridMac is damaged | The file did not arrive as it was sent. Delete it and download it again. Do not switch anything off in macOS for it. |
| A step in the window says **Try again** | The reason stands next to it, most often the Mac was offline. **Show log** has the details. |
| An option is grey | The reason stands next to it. For a size that only does not go with the output it stands in the opened menu, behind the size. |
| It waits for the toolkit, but the file is in Downloads | The download is not finished yet, or macOS does not allow a look into Downloads. In the window: click **Choose file…**. In Terminal: drag the `.dmg` into its window and press Enter. |
| It says that HybridMac needs macOS 27 | Wine and the graphics bridge run natively here, and an older macOS cannot start the game that way. Update macOS in **System Settings > General > Software Update**, then go on. |
| The app shows **Install HybridMac** although it was ready | The folder `WinMac-Hybrid` was moved or deleted, or Apple's developer tools are gone after an update of macOS. Click **Install**: it keeps what is still there and gets the rest. If you moved the folder, open `Start.command` in it instead. |
| You loaded a new `HybridMac.dmg`, and HybridMac is as old as before | The download only sets HybridMac up. Where that is done, it opens the version that is there. Click **Check for updates**, then **Update**. |
| macOS does not open `Start.command` | You have it from a ZIP. Use the download at the top instead. |
| Setup stops with an error | It names the file with the whole output, in `~/Library/Application Support/WinMac-Hybrid/protokolle`. Open `Start.command` again after fixing it. |
| Ray tracing is grey after Setup | Click **Run Setup** on the tab **This Mac** and allow the source of the ray tracing programs. |
| FSR 4 is grey with Series X, and the reason names title notes | Click **Run Setup** on the tab **This Mac** and allow the files for them. |
| Coloured specks at the edges of water | Click **Run Setup** on the tab **This Mac** and allow the file with the fixes for water and fog. Then click **Make native** on the tab **Shaders**: it prepares the few shaders they change. Where nothing else was missing, that took about a minute and a half on an M5 Pro. |
| The game closes by itself and the window says the graphics chip hung or had an error | If the window says that the chip is free again, you can start the game again right away. If it asks for a restart, restart the Mac before you play again: the starter stays locked until then. |
| The mouse does nothing in the game | Click into the picture once. **F8** (fn+F8 on a MacBook) gives the pointer back. |
| The game is slow or has faults | On the tab **Performance** switch the session log on (**Low**, **Medium** or **High**), play, then **Save log**. The result is one file without names and private paths. Nothing is sent by itself. Everyone can read an issue on GitHub, so look into the file before you attach it to one. |
| It ran better before the last update | **Go back to previous version** on the tab **This Mac** makes everything as it was before (see "Updates"). |
| You cannot find a button | The window has five tabs. The benchmark and the session log are on **Performance**, **Make native** is on **Shaders**, and **Run Setup**, **Private folder…** and the updates are on **This Mac**. |
| The words in the window are too small | Make the window larger: everything in it grows with it. |

## Updates

When you open HybridMac, it looks for a new version of this repository, at most every three hours. If there is one, a window says what changed and whether
it is recommended for your chip. **Later** puts it off for a day. Nothing is ever installed by itself.

HybridMac asks GitHub for that and sends nothing about you. As with every web page, GitHub sees the network address the question comes from. Without a
network nothing happens, and beside a running game it does not look. To switch the search off, use **Look for updates when HybridMac opens** on the tab
**This Mac**, or in Terminal `./Start.command update auto off`. **Check for updates** on the same tab looks whenever you want.

**Update** builds the new version next to the one you have, tests it without the game and only then switches. Your settings, saves and shaders stay. If the
shaders have to be prepared again, the window says so, and also if it is only a small part of them. If you press **Stop** near the end, the
window says that the update is not finished; **Update** finishes it then, without loading anything again.

A new version can know more shaders than the one before. After an update click **Make native** once, on the tab **Shaders**; the window reminds you. It
adds what is new and keeps the rest. How long that takes depends on how much is new. You can also play first: then the game prepares what is missing on
the way, and that can stutter.

**Go back to previous version** on the tab **This Mac** makes everything as it was before the last update: the program, the files of HybridMac and its
window. Your settings, saves, shaders and your private folder stay. It works without a network, because the version before is still on your Mac. Quit and
reopen HybridMac afterwards. If the shaders have to be prepared again, the window says so before you click. HybridMac does not offer you the update you
left again by itself, only a newer one. An earlier version that does not know this yet can offer it again after a day; **Later** puts it off.
**Check for updates** gets you the newest version at any time.

If you have changed files in the folder of HybridMac, it says so and changes nothing. If your Mac goes off in the middle, just open HybridMac again: it
finishes that first. In Terminal, `./Start.command update back` does the same.

Up to 25 December 2026 there was a second version, **Classic**. It is no longer part of HybridMac. Whoever had it chosen plays with the Hybrid after the
update, with all other settings as they were; saves and prepared shaders stay too. A Mac that only had Classic gets the Hybrid with the update or with
**Run Setup**, after one question before the downloads.

## Without the window

In Terminal, in the folder of the project (`cd ~/WinMac-Hybrid`):

```sh
./Start.command setup                     # build what is missing
./Start.command private "/path/to/folder" # take over a private folder from another Mac
./Start.command fsr4 "/path/to/folder"    # take over an FSR 4 runtime; without a folder, the one of a WinMac on this Mac
./Start.command game "/path/to/the.exe"   # choose the game
./Start.command saves list                # which saves there are, here and in other ports on this Mac
./Start.command saves take "/path/to/it"  # copy one, from a folder or a ZIP file; with --play the next start begins with it, --add only adds its slots
./Start.command shaders all               # prepare the shaders
./Start.command check                     # is everything ready? starts nothing
./Start.command start                     # play
./Start.command start --benchmark x       # the benchmark, as Series X (or s for Series S)
```

More about each part: [Setup](tools/einrichten/README.md), [Starter](tools/starter/README.md), [Shaders](tools/shader-werkstatt/README.md).

## About

HybridMac is made by bobaknabe, [github.com/TheHandsomeShr3k/HybridMac](https://github.com/TheHandsomeShr3k/HybridMac). It is a changed
version of [WinMac](https://github.com/sahib453/WinMac) by sahib453 and contributors.

It is free software and comes without any warranty. You may share and change it under the [GPL-3.0-or-later](LICENSE). What you have to keep when
you take something from it is in [NOTICE](NOTICE).
