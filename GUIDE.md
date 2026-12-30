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

This way is new since 25 December 2026. I went through it with a stand-in for everything it loads, not yet on a Mac that had nothing. The way through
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
here, not even a newer one. It lacks my changes, Apple's translator for the code of the game, and a start program with a signature that Apple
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
| The photos you take in the game's photo mode | `~/Pictures/HybridMac`, from the first one on |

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
this Mac has it or you get it with the button described below, otherwise MetalFX. [What else is different then](README.md).

## FSR 4 and Redstone

**FSR 4** makes a sharp large picture out of a small one. **Redstone** is AMD's frame generation with a neural network: it makes pictures in between.
Both are the work of others and not part of HybridMac. One button gets what your Mac does not have yet: **Get FSR 4 and Redstone** on the tab **Picture**.
If only one is missing, it says so, and if you have both, there is no button. If one of them does not work as it should, **Reinstall FSR 4 and Redstone** on
the tab **This Mac**, beside **Run Setup**, gets both anew; what you have stays until the new files have passed their test on your graphics chip. The window
also tells you about Redstone once, the first time you open this version. Before anything is loaded it asks, and it says what comes from where:

| What | From | Size |
|---|---|---|
| The model of FSR 4 | AMD: a small piece out of a file of the FidelityFX SDK on GitHub | 27 KB |
| The Metal port of FSR 4 | [its author](https://github.com/mfxswitch/omniscale) on GitHub, MIT licence. Some of its steps were made from AMD's Windows driver, which has no open licence | 0.8 MB |
| Redstone | AMD: one file of the FidelityFX SDK on GitHub. AMD's licence names it under the MIT licence | 37 MB |
| The converter SPIRV-Cross, only if your Mac has none that fits | Khronos on GitHub, as source code, Apache 2.0 | 3 MB |

Every file is compared with a checksum that is written down in this project. No Windows program is run. Your Mac takes the network out of AMD's file,
converts it for Metal, computes a few test pictures without a window and deletes the file again. About 40 MB stay. If something fails, nothing half
finished is used; click again, and it goes on where it stopped. After an update Setup makes the converted files again by itself, without a download.

**Redstone is made for the M5.** The chips before it compute the same network in another way. On one M5 Pro that way took about twice as long for each picture in
between, 4.5 instead of 2.1 ms in a small test without the game. Nobody has measured an M1 to M4 yet, and they take longer than that.

If there is a WinMac on this Mac that has FSR 4, there is nothing to do for FSR 4: Setup and every update copy it from there, test it on your graphics
chip in a few seconds and build it in. WinMac itself is not changed, and you can delete it later. Only a folder in another place that you once gave Setup with `--fsr4` stays in use without a copy: run
`./Start.command fsr4 "/path/to/that/folder"` once before you delete that one.

**With Series X the runtime alone is not enough.** There HybridMac also needs title notes: a few places in the game, which are not part of this project.
Setup makes them on your Mac from nine small files on the page of the original's author, if you allow the download. They fit one version of the game; with
any other one they are not used. Without them the game keeps its own upscaler, and the window shows no button for FSR 4. Series S works without them.
The game was run with the ones from Setup on 25 Dec 2026, on an M5 Pro: FSR 4 worked with Series X.

Instead of the download you can take a folder you already have: click **More** below **FSR 4**, then **Choose FSR 4 folder…**. Choose the folder of a WinMac that has FSR 4, the runtime itself (a
folder with `src` and `build` in it), or the private folder of your other Mac. HybridMac knows the runtime in the versions 3.2, 4.7 and 4.8. The
first and the last were tried, on one M5 Pro.

**On M1 to M4** FSR 4 is computed in another way: the picture is the same bit for bit, but it takes longer. Setup measures how long on your Mac. On the
Macs of players it was 1.2 to 1.5 ms for each picture on an M3 Max or M4 Max, 2.3 to 3.7 on an M3 Pro or M4 Pro, 4.4 to 5.6 on an M4 and 1.9 on an M2 Max,
at 1080p from 1280 × 720. On an M5 Pro FSR 4 drew about as finely from 960 × 544 as MetalFX from 1280 × 720 (measured on 29 December 2026), so once
it is there the profiles for M3 and M4 use it. Until then MetalFX does the upscaling, and on an M1 or M2 always, unless you switch FSR 4 on. If the
game gets slower with it, switch it off again. The runtime needs one more file there, `fsr411_simd.metal`. The port has it, and so has what the button
gets; WinMac's own copy does not. If it is missing, Setup says so.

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
close the window, or restart the Mac, and go on later. While it works, your Mac does not fall asleep. Best plugged in, and with other programs closed.

This is needed once per Mac, and after an update once more for what is new. Where the game needs the new ones it waits for them (see "Updates"). Results
from another Mac do not help, because they only fit the graphics chip they were made on.

At its end it also looks for programs that write no memory, and makes a list of them (39 seconds on an M5 Pro). Behind them the graphics chip need not
wait before it goes on. On that Mac this took about 0.4 ms off each picture, measured in one drive. On an M3 or M4 the list is not used yet.

## Playing

The profile that suits this Mac is already chosen. The game opens full screen in Game Mode.

- The first start can stand still for several seconds while it loads, and the first minutes stutter more than later ones.
- You already have a save, from WinMac, from another port of the game or from another Mac? Click **Import save…**, see "Importing a save" below.
- Connect the controller before the start. The choice **Controller** takes a DualSense, a DualShock 4, an Xbox controller and every other one that
  macOS knows. **Only a DualSense was tested with the game so far**, the others with artificial controllers only. If you had chosen **Xbox** in an earlier
  version, HybridMac changes that to **Controller** once and tells you. What was called **Xbox** is now **Controller (backup)**.
- If yours does nothing, look whether macOS knows it: System Settings has a page **Game Controllers** once macOS has seen one. If yours is listed there
  and the game still does not answer to it, try **Controller (backup)** under **Controller**, and tell me in an issue on GitHub. If it is not listed,
  HybridMac cannot use it either. With a cable macOS has a driver for some Xbox controllers only ([which](docs/macos.md#game-controllers)).
- The triggers of a DualSense (L2 and R2) push back while the game wants it, for example with a gun in your hand, or when you press the brake far down.
  The rest of the time they are free. One thing is mine and not the game's: while you press the gas in a car, it has a soft stop near its end. I tried this
  with an artificial controller only, so tell me if a trigger feels wrong. In the Terminal, `./Start.command controller set dualsense.trigger off` turns all
  of it off, and `dualsense.rumble off` does the same for the vibration in the grips. `dualsense.resist.left 50` makes L2 half as strong as the game
  wants it, `dualsense.resist.right 50` R2. A change counts at once, in a running game too. This needs the title notes that Setup offers.
- What every button does, and how you change it, is on the tab **Controls**, see "The tab Controls" below.
- Without a controller you play with keyboard and mouse, see "Keyboard and mouse" below.
- A photo you save in the game's photo mode becomes a PNG in **Pictures > HybridMac**, as large as **Output** says and without HybridMac's menu or the
  frame rate on it. A line in the game says when it is there, and after the game the window shows it to you in Finder. With HDR it is an ordinary
  picture too. This is about the photo mode only, not the camera of the phone in the game.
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
The game starts in English, whatever the language of your Mac is. A whole save you import brings the settings of its player along, and the game takes its
language from there. You can change it in the game. Single slots come without settings, so yours stay.

Saves of a PlayStation or of the Xbox app for Windows do not work. A RAR file has to be unpacked first.

## The tab Controls

It has two parts, and the switch at its top left changes between them: **Buttons**, or **Keys** with a keyboard, and **Settings**.

**Buttons** shows a drawing of your controller, and beside it what each button does in the game. The controller that is connected is chosen by itself and has a dot. You can look at
the others too, and at the keyboard. In the row under them you choose where you are: on foot, in a car, on a bicycle, in the water and so on. What you press lights up, a
trigger fills as far as you pull it, and a stick moves. So you can also test a controller there, without the game. The small menu at the right is the game's own control scheme:
choose the one that you have in the game (Pause, Settings, Control Scheme).

- **Another button.** Click a line or a button of the drawing and choose what it should do, everywhere, only on foot or only in vehicles. Or press the button on your controller
  that does it now. The two swap, so nothing gets lost. What you changed has a pink border, and its arrow takes it back. **Undo all** takes back everything for this kind of
  controller. If no button does something any more, a red line says what is missing.
- **A stick that is the D-pad.** macOS has settings of its own for controllers (System Settings, **Game Controllers**), and there a stick can become the D-pad, for every game at
  once. In this game nobody could walk then, so a stick stays a stick, and the line at the bottom says so. To change it for other games as well, choose the profile **Default** there.

**Settings** has all the rest, and what you play with:

- **Sticks.** Does the camera or the character move by itself? Click **Calibrate** and let go of both sticks until the page goes on, then move each once around along the edge. If
  that is not enough, make **Dead zone** larger. **Undo** takes both back. **Swap sticks** and **Up and down reversed** are there too.
- **Triggers and vibration.** The switches turn them off, the sliders make them weaker or stronger, and **Feel it** lets you try. Only a DualSense has triggers that push back, and
  they do so only while something happens in the game, never all the time. That needs the title notes that Setup can get.
- **Light.** The colour of the light bar of a DualSense or DualShock 4, or off. **Automatic** leaves it to the game.
- On a Nintendo controller the place of a button counts and not its letter: the lower one jumps. **A and B as printed** turns that round.
- An Xbox Elite controller has up to four **Buttons on the back**, and you can give each of them something to do.

Every kind of controller keeps its own settings, and a change counts at once, in a running game too. I read what the page says about the buttons off the game's own page for the control
scheme. Only **Phone and partner** and a few extras come from public descriptions. In Terminal `./Start.command controller` shows and changes the same.

## Keyboard and mouse

They always work, beside a controller too: the game sees one controller, and all of them move it. If a controller is connected and you want to
leave it alone, choose **Keyboard and mouse** under **Controller**. **Click into the game once.** From then on the mouse moves the camera and its
buttons work. **F8** (fn+F8 on a MacBook) gives the pointer back. Option+Esc does so too, and it opens the pause menu. A trackpad works like a mouse.
With a controller a click into the game hides the pointer as well, and F8 brings it back. If the mouse should do nothing else beside a controller, turn
off **Mouse beside the controller** under **Settings** on the tab **Controls**.

**Button guide in the game** adds a small strip at the bottom of the picture. Its switch is under **Settings** on the tab **Controls**. It pairs the game's A, B, X, Y, LB, RB, LT and RT
with the keys or the symbols on the active DualSense. Choose **Keyboard and mouse** to keep the key labels. With another
controller the strip stays hidden. Press **F9** (fn+F9 on a MacBook) to hide or show it. Getting in and out, G and the Classic setting change
the labels with the bindings. The letters use US key positions. This option starts off and still needs an in-game test.

When you choose **Keyboard and mouse** for the first time, HybridMac shows the most important keys. Later the question mark beside it shows them again.

| Key | Button of a controller | What it does |
|---|---|---|
| **W A S D** | Left stick | Walk and steer. With the left Command key held you walk slowly |
| **Mouse**, or **I J K L** | Right stick | Camera |
| **Left mouse button**, or **O** | RT | Shoot on foot. In a car O is gas, and the mouse button shoots (RB) |
| **Right mouse button**, or **U** | LT | Aim on foot. In a car U brakes, and the mouse button does nothing |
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

**Your own keys.** On the tab **Controls**, under **Keyboard and mouse**, click a key and choose what it should do. What it did before gets the key that is free then. **All keys…** lists every action
with its keys. Each action can have up to three keys, buttons of the mouse or turns of its wheel. The buttons at the side of a mouse work too, as Mouse 4 and
Mouse 5. On foot and in a car the same key may do different things. If you give an action a key that another one has, that one loses it, and I tell you which.
**Esc**, **Return** and **Delete** always pause, confirm and go back, and **F7** to **F10**, Command, Option and Caps Lock cannot be used. A change counts at once,
in a running game too. The drawing is the keyboard of a MacBook; a key that it does not have stands below it once it does something. In Terminal it goes like this:

```sh
./Start.command keys                             # every action with its keys, a * marks the ones you changed
./Start.command keys set foot.jump Mouse4 Space  # jump with a button at the side of the mouse, or with the space bar
./Start.command keys names                       # how the keys are called there
./Start.command keys reset foot.jump             # back to the first key. Without a name all of them go back
```

**The mouse.** Its card has three sliders. **Mouse look speed** is how fast the camera turns, **Up and down** how fast it goes up and down next to that, and **While aiming** how fast the mouse is
while you aim. 1× is as it was at first. They count from the next start on. If only the first one is there, your version of the game's program does not know the other two yet.

The table above, and what I say about keys elsewhere in this guide, is about the first keys.

The game only knows controllers, so its hints show the buttons in the middle column, unless **Button symbols** (below) puts keys there. The right column is for the game's own control scheme **Default**,
which it starts with. Did you choose **Classic** in the game (Pause, Settings, Control Scheme)? Then choose it in the small menu on the tab **Controls** as well, or set **Control scheme in the game** to `classic` on
the Controls page of HybridMac's menu (**F10**), and Shift, Space, Control, C and R do the same as before: on foot and in
a car. There is no such setting for Left-Handed.

**On the map** and in the game's settings **Tab** and **Q** change the page at the top, and in the settings so does the mouse wheel. On the map the mouse or
**W A S D** move the crosshair, a left click or **Return** sets a destination, the mouse wheel zooms, and **Delete** closes the map. The mouse can do that where
HybridMac sees that the map is open. For that it needs the title notes that Setup can get, as for the driving keys below. Without them only the keys move the
crosshair, and the wheel changes the page there too.

**Driving.** As soon as you sit at the wheel, **W** is gas, **S** brakes and reverses, **Space** is the handbrake, **E** the horn, and the left mouse
button shoots. The first time a line at the top of the picture says so. That goes for everything that drives, a boat or a motorcycle too. Getting out
brings the walking keys back. You also have them beside another driver, on the map, in the game's menus, and in a plane or helicopter: there W and S move
the nose, and the gas is **O** or the left mouse button. **G** or **F5** (fn+F5 on a MacBook) switches by hand, until you get in or out the next time. Right
after getting in the first press only says which keys are on, for everybody who is used to pressing G there: press it again to switch. All of this is new and
still needs a test in the game.

If W gives no gas in a car, press **G**. It is always like that when HybridMac cannot see where you sit: for that it needs the title notes that Setup can
get, as for FSR 4 with Series X. Then G switches the driving keys on, and G or getting out with F brings the walking keys back. Until then W and S are gas
and brake on the map and in menus too, and on foot W shoots: if you left the car in another way, press G.

**F10** (fn+F10 on a MacBook) opens HybridMac's own menu in the game. It looks like HybridMac's window, light or dark like it, and has three pages:
**Picture**, **Controls** and **Game**. The arrow keys move and change the page, Enter chooses, Esc goes back, and the bottom line of the menu always says
which keys do what. While it is open, the game gets no input. Its page **Controls** shows which key is which button, with the letters of your own keyboard, and there you can change how
fast the mouse turns the camera, how fast it does so up and down, and how fast while you aim on foot. The game never turns faster than with a stick pushed all the way. If quick turns are too slow, raise the camera's speed
in the game's own settings and lower the mouse's here. And if aiming feels uneven, switch **Pointer acceleration** off in macOS: System Settings,
**Mouse**, **Advanced…**.

What you choose under F10 also counts for the next start. **Frame generation**, **Anti-lag**, **Heat haze**, **Distance blur**, **Depth of field**, **Vignette**, **Mouse look speed** and **First person** are in HybridMac's window
too, and it shows them the way you left them in the game; change them at either place, the last choice counts. The control scheme is on the tab **Controls** too. The other lines are only in the menu. To take one back, choose `default` there. If you pick another upscaler
than FSR 4 or MetalFX there, the window says so under **FSR 4**, and switching FSR 4 there takes it back as well. The benchmark always runs without any of it. If a session does
not end cleanly, frame generation that you turned on during it is not kept, and neither is another upscaler.

**Quit game** is in the same menu, on its page **Game**: press F10, the left arrow, the up arrow and Enter. It asks you first, and the cursor starts on Cancel. To quit, go to **Quit game** with the right arrow and press Enter again.
Save in the game before, because what you did since the last save may be lost. It ends the game the same way as closing its window. With a controller,
View and Menu pressed together open and close the menu (on a DualSense the two small buttons beside the touchpad), the D-pad moves, A chooses and B goes back.
On a PlayStation controller these two are Cross and Circle, on a Nintendo one they are the buttons in the same places, B and A. The last line of the menu names
the keys or buttons of what you pressed last.

**Button symbols** under **Settings** on the tab **Controls** says what the game's own hints show, in its menus and while you play. **Automatic** goes by what you
used last: the keys for keyboard and mouse, the symbols of your controller for a PlayStation or Nintendo one, otherwise the Xbox buttons the game has itself.
Take the controller in your hand and press something, and the hints on the screen change. With one of the others they stay with what you chose.
**Nintendo** shows the buttons of a Switch controller, where they are on it: B is below and A on the right. With keys, the hints show one key for each button, with the letter that your own keyboard
has on it, and only a key that does the same on foot and with the driving keys. For the triggers that is
**U** and **O**, because the mouse buttons change in a car. The D-pad and the sticks stay as they are. With `classic` so do X and the left stick pressed,
because their keys change places in a car. If you change **Control scheme in the game**, the hints follow. All of this needs the title notes
that Setup can get. Without them the game keeps its Xbox buttons. PlayStation's symbols and the keys were in the game in short test drives on 27 Dec 2026, and
nobody has played longer with them yet. Nintendo's, and symbols that change while you play, have not been in the game yet.

**First person** is the game's own view for it. Turn it on in HybridMac's window, on the tab **Game** under **Play with**, and in the game press **F7** (fn+F7 on a MacBook) to switch
it, or both shoulder buttons with the D-pad down (L1, R1 and down on a DualSense). It is on the page **Game** of the menu too. Off again, you get the view back
that you had. It needs the title notes that Setup can get, like FSR 4 with Series X, and is grey without them. I tried it
for some seconds only, on foot and in a car. On foot the picture goes black for a moment while it switches, and as long as the game leads the camera itself,
as at the start beside the car, nothing changes.

Down on the mouse wheel is towards you, whatever **Natural scrolling** says. On a trackpad a short swipe with two fingers is one press, a long one
several. The buttons at the side of a mouse do nothing until you give them an action. And while you hold Command, macOS keeps its own shortcuts: with Space it opens Spotlight, with Tab
it switches to another app. There the pointer is free, and back in the game the mouse moves the camera again if the pointer is over the picture. If it is
not, click into the picture once. Control with an arrow key is a shortcut too and leaves the game, so crouch with **C** if you need the arrow keys then.

## What the settings do

A profile sets all of them at once. "Tested" on the card **Profile** means that I drove with it on an M5 Pro; every other profile says that it is an
estimate or not tested. The card also says which one I recommend for your Mac and why, going by what players measured on each chip. If that changes with an update and you still
have exactly what I recommended before, a window asks you once. Your settings stay until you click. Next to a single option stands "untested" or "older build" where that is so. The table follows the order of the tabs: **Version**
to **Screen** are on **Game**, but **Controller** is on **Controls**, **Aspect ratio** to **Traffic** on **Picture**, **Start prewarmed** and **M3/M4 Experimental Shader Speedup** on **Shaders**, and the last three
on **Performance**.

| Setting | What it does |
|---|---|
| **Version** | Only there once you have set up the unchanged WinMac of its author next to HybridMac, in Terminal with `tools/update/update.py original install`. **Hybrid** is HybridMac: Wine and the graphics bridge run natively, only the game and WinMac itself are translated. **Original** is the other one. |
| **Console** | The console the game believes it runs on. Series X shows more detail. Series S needs less memory. Both can have the same sizes. |
| **Controller** | **Controller** takes a DualSense, a DualShock 4, an Xbox controller and every other one that macOS knows, directly from macOS. Only a DualSense is tested so far. That is the best choice. **Controller (backup)** takes the long way through Wine and is only for one that does not work with the first choice. The keyboard works beside both, and so does the mouse while **Mouse beside the controller** is on. **Keyboard and mouse** ignores controllers. |
| **Screen** | Full screen with Game Mode, full screen without it, or a window. With the Wine that Setup builds, only the window goes without Game Mode. |
| **Aspect ratio** | On the right of **Size and sharpness**, as soon as your version can do more than 16:9, the shape of all the game's own sizes. A window asks you once how the game should fill your screen, and nothing changes before you click. **16:10** fills the screen of a MacBook. Everything is a ninth larger there: you see as much up and down as in 16:9 and a tenth less at the sides. On a 16:9 screen it brings nothing but bars. **21:9** is there while a wide screen is connected and shows a third more at the sides. The pictures while the game starts and loads are made for 16:9, so they keep their black bars, and a question over the whole picture, such as whether to load a save, is drawn a third too wide in 21:9 and a little too narrow in 16:10. Another shape has its own sizes in place of the ones below, and every one of them is new. On an M5 Pro 16:10 takes about 1 ms longer for each picture and 21:9 about 3 ms (calculated, with the sizes at the start). With Series S both take more memory than 16:9, and a Mac with 16 GB can run out of it. |
| **Output** | The size of the finished picture: 1080p, 1440p or 4K. 4K is new, and with Series S so is 1440p. They ran in short tests only. 4K needs a Mac with 24 GB of memory or more, and only a 4K screen shows all of it. |
| **Rendered at** | The size the game renders at before upscaling, up to the size of the output, or the game's own choice. The size of the output itself is native: nothing is scaled up, and FSR 4 or MetalFX only smooths the edges. 2560 × 1440 is the most: with native 4K the game quits while it loads. More pixels show more, and every frame takes longer. 1080p begins with 1280 × 720, 1440p and 4K with 1472 × 828. Every other size is new and ran in short tests only, if at all; the window says so, and how many frames per second an M5 Pro made with it. Three sizes are smaller than 1280 × 720 and go with every output: 960 × 544, 992 × 560 and 1120 × 624. They are for a Mac whose graphics chip cannot keep up: the picture gets softer, and 960 × 544 has 43 % fewer pixels than 1280 × 720. On an M5 Pro 960 × 544 with FSR 4 took 5 to 6 ms less of about 30 for each frame and gave 9 % more frames per second, on the same walk (measured). For a slower chip it should be about the same share (calculated). Where the processor holds the game back they bring nothing. The session log counts the slow frames of both, behind "Frames of 50 ms or more". For 4K, what is rendered at 1280 × 720 or less is made 2560 × 1440 first, by FSR 4 or MetalFX, and scaled to the screen from there. What does not go with the output is grey, with the reason behind it. Without the title notes Series X has only 1280 × 720 for 1080p and the game's own choice for 1440p. |
| **FSR 4** | Upscaling with FSR 4. It needs AMD's model and the Metal port (see "FSR 4 and Redstone" above), and above 1080p a runtime that has the parts for it. It takes M1 to M4 longer than an M5. From the M3 on every recommended profile uses it all the same: on an M5 Pro it drew about as finely from 960 × 544 as MetalFX from 1280 × 720, which leaves the graphics chip less to do (measured on 29 December 2026). Without it MetalFX or the game itself scales the picture. |
| **Experimental faster MetalFX** | Only on an M1, below **FSR 4** and only while that is off. MetalFX then works inside each frame and not beside it, so the graphics chip waits less. On my M5 Pro that gave about 5 % more frames per second and the same picture (measured), so an M5 with fewer than 20 GPU cores does it by itself. So do an M3 and M4 since a chip with the same kind of graphics cores drew the same picture, too, and faster (measured outside the game). So does an M2: the one of an iPad drew the same picture as well, and each took 1.2 ms less (measured outside the game), and in the game an M2 Max went from 16.3 to 16.8 frames per second without an error (measured by a player). Nobody has tried it on an M1 yet, so there it is off until you turn it on. If the graphics chip drops out or stands still with it, it turns itself off until the game ends. Please send me the log after a longer session, whether it helped or not. |
| **Sharpness** | Sharpening after upscaling. The game's own choice is the default. MetalFX makes softer what moves, so that is sharpened by itself; 0 switches it off. |
| **Texture filter** | How far away the road ahead stays sharp, and everything else you see at a low angle. Games call it anisotropic filtering. Where the game filters like this, it asks for 2× to 16×. **Automatic** raises that to at least 4× on an M1 or M2, 8× on an M3 or M4 and 16× on an M5 or newer. **The game's choice** leaves it as it is, and a number goes for all of these textures. Those that the game reads with a single sample stay as they are. More samples take the graphics chip some time; how much nobody has measured yet. It belongs to no profile, and the benchmark always runs with the game's choice. |
| **Heat haze**, **Distance blur**, **Depth of field** | Behind the button **Effects**, beside **World**. The game softens what is far away in three ways, and each has a switch. On a hot, sunny day the air over the road flickers, and what stands behind it looks soft and wavy. The more air and haze there is in between, the softer the rest gets. And what the camera is not focused on is blurred, in cutscenes too. All three are on. For the first two the game takes a picture of half the size it is rendered at. If that is less than on the console, HybridMac gives it the whole one for the haze, so far houses are a little clearer; the air that flickers stays the game's own. **Distance blur** off makes far houses clearer, and the haze over the city stays: measured from the air, on one M5 Pro. In the streets, with a view of about 300 m, there was no difference. Nobody has tried **Depth of field** off yet. None of them makes the game faster. F10 switches them in the game. |
| **Vignette** | Also behind **Effects**. The game makes the corners of the picture darker, as a lens does. 100 % is the game's own setting, 0 % leaves it out. An edge with a colour of its own, such as red, stays. Where the game itself has none, nothing changes. F10 changes it in the game, in steps of 10 %, and says how it stands. Not tried in the game yet. |
| **Frame rate** | The game itself asks for 30 frames per second. You can raise that limit to 40 or 60, or switch it off. The game's own clock keeps its pace, but nobody has driven a car with more than 30 yet. A higher limit makes nothing faster: how many frames you get depends on your Mac, and you never see more than your screen shows. Menus stay at 30, and so does about the first minute in the world. 40 is only even on a 120 Hz screen. |
| **Frame generation** | One picture is made between every two real ones, and all of them come at even gaps. That is meant to look smoother, but the game gets no faster. It costs graphics time and a little input delay, and fast pans can show streaks. It belongs to no profile and goes with every frame rate. At 4K only AMD Redstone does, unless the game renders at 1280 × 720 or less. F10 switches it in the game, and what you choose there counts from then on. **Limit with frame generation**, in the same card and only called **Limit** there, holds real and generated frames together to 30, 40, 50, 60, 70, 80, 100 or 120 per second. Half of them are real (with 3× and 4×, in the next row, at most half): 80 means 40 real ones, and 30 only 15, which makes the controls feel slower. The frame rate above it still counts, so with a frame rate of 30 no more than 60 are possible. A limit above 60 only makes sense on a screen with more than 60 Hz. So far there was one short run with a limit of 40, with nobody at the controls. **Apple MetalFX** needs an upscaler that knows depth and motion (FSR 4 or MetalFX), so with Series X the title notes. In one test drive with it on an M5 Pro the screen showed 49 pictures per second instead of 27, and 25 of them were real. **AMD Redstone** makes these pictures in AMD's way. It needs a file from AMD and FSR 4, and goes at 1080p, 1440p and 4K with every size to render at, in 16:10 and 21:9 too. So far it was only played in 16:9 at 1080p rendered at 1280 × 720. For the other sizes I compared its pictures with those of AMD's own steps, outside of the game. Each made picture takes the graphics chip of an M5 Pro 2.0 ms at 1080p, 3.2 ms at 1440p and 6.5 ms at 4K (measured without the game). Setup gets the file: with the button **Get FSR 4 and Redstone**, or **Get AMD Redstone** if FSR 4 is there. On an M5 or newer I recommend it in 16:9 at 1080p rendered at 1280 × 720: when Setup has got it, frame generation turns itself on with it there, one time only, and the window says so. In 21:9 it waits until you choose it, because nobody has played with it there yet. In 16:10 it ran for five minutes in a test drive. If you have chosen Apple MetalFX or set frame generation yourself in this version, it stays as it is. The choice is yours. It goes on every Apple chip, but it is made for the M5. **On M1 to M4 the game is fastest with frame generation off, and Apple MetalFX is the faster of the two.** Measured at 1080p in the session logs of players, for each made picture: 6.3 to 6.7 ms with Redstone and 3.6 to 3.7 ms with MetalFX on an M2 Max with 38 graphics cores, 6.6 and 4.5 ms on an M4 Pro with 16, 3.7 and 2.3 ms on an M4 Max with 32, and 9.4 ms with Redstone on an M4 with 10. On other chips I expect Redstone to take 2 to 12 ms longer than MetalFX, least on a Max and most on a chip without Pro or Max. The window says what holds for your Mac. At 1440p it takes about 1.6 times and at 4K about 3.6 times as long as at 1080p. |
| **Frame multiplier** | Also in the menu of the card **Frame generation**, and only while AMD Redstone is chosen there. 2× is one made picture for each real one, as always. 3× shows up to two and 4× up to three, as many as your screen has room for: at 120 Hz that is 120 a second from 40 real ones with 3×, and from 30 with 4×. With 60 Hz it changes little. The game itself gets no faster. Each made picture more takes the graphics chip 0.6 to 1.7 ms (measured on an M5 Pro). What you do shows a little later than with 2×: about 9 ms in the first picture that has it, and up to 17 ms in the real one (measured there at 1440p with 4×). With a **Limit** at most half of what you see is real, and often only a third or a quarter. If the graphics chip hangs soon after the start, it goes back to 2× by itself. The F10 menu does not have it, so it counts from the next start. It belongs to no profile. 3× and 4× ran for a few minutes only so far, on one M5 Pro: tell me how smooth it looks to you, and send me the log. |
| **Redstone on the Neural Engine (experimental)** | In the menu of the card **Frame generation**, and only while AMD Redstone is chosen there. The two networks of Redstone then run on the Neural Engine of your Mac, and the graphics chip has less to do: in the game on my M5 Pro 1.4 ms for each made picture at 1080p and not 2.6, and at 1440p 1.9 and not 3.9 (measured). On an M3 or M4 it should save more, but I have not measured that. The made picture is ready a little later, and one that comes too late is left out. If that happens too often, the graphics chip has it for some seconds. It also makes the pictures where there is no time for the Neural Engine: at 1080p above about 45 real frames a second, at 1440p above about 30, at 4K above about 15. The first start with it takes up to a minute longer, and so does the first one with another output or after an update of macOS: HybridMac writes the networks for your output and tests them on your Mac. If the test does not go well, the graphics chip goes on, and HybridMac says so. It is on by itself and needs an M3 or newer. If the graphics chip hangs soon after the start, it goes off by itself. The idea, and the first version that worked, are from 6e656f73 (issue 73). |
| **Anti-lag** | In the card **Frame generation**. What you press is on the screen sooner: the game reads your controller or your keys as late as it can without the graphics chip having to wait. On an M5 Pro with AMD Redstone, with the character standing still, a push of the stick was in a real picture after 96 ms and not after 141 with a limit of 30 frames per second, and after 92 ms and not after 125 with a limit of 60, where it cost one frame in seventy. On a drive through the city without generated frames it was 15 ms on average: where the processor sets the pace, there is nothing to gain. It is on, with and without frame generation, and belongs to no profile. Leave it on. If you want to feel the difference, F10 switches it in the game; switch it on again before you quit. |
| **HDR** | On by itself, in every profile. It needs a screen that is made for it, as the built-in one of a MacBook Pro with 14 or 16 inches: it has to get at least two and a half times as bright as its white. The game then draws its picture for an HDR screen: lamps, the sun and the sky can shine brighter than the white of macOS. How bright they get you choose in the game itself, under Settings, Display, HDR calibration; the first time in HDR the game's picture says so for some seconds. On any other screen, and wherever the game stays with its usual picture, everything looks as before. Dark tones and colours look as without HDR; a line in the F10 menu shows them as the game sends them. It goes together with frame generation, and it costs a little graphics time and memory. If you had it off before, it turns itself on one time, and the window says so. I looked at it for a few minutes only, on the screen of one M5 Pro. |
| **Ray tracing** | Rays on the graphics chip, from M3 on. Off uses estimated light instead. |
| **Draw distance** | How far away the world keeps its detail. 100 % is the game's own setting: it draws some houses and signs far away more finely than the 70 % of most profiles, and takes the graphics chip of an M5 Pro about 4 % longer for each frame (measured). |
| **Pedestrians**, **Traffic** | How many are out. 100 % is the game's own setting. Costs CPU time above all. |
| **Start prewarmed** | Starts with the shaders this Mac has already prepared. Leave it on. |
| **M3/M4 Experimental Shader Speedup** | Recommended for M3 and M4. Players have run it on an M3 Pro, M3 Max, M3 Ultra, M4, M4 Pro and M4 Max, for up to 68 minutes at a time. In 5 of the 11 session logs I have of it the graphics chip had no error, and 4 ended with a hang. That happens on these chips without it too, and nobody knows yet whether it happens more often with it. Only there on these chips, and off until you turn it on. The window tells you about it once. Worked out from the logs of an M4 Max, it brings about half a frame to one frame per second. It leaves safety checks out of the shaders and turns on four speedups, as on an M5. The picture can be wrong, and the game can close. At worst the graphics chip hangs and the Mac has to be restarted; then HybridMac turns the setting off by itself. While you try it, set the **Session log** to **Medium** and take a screenshot (Shift-Command-3) of anything that looks wrong: the two together help to find the fault ("If something goes wrong" says how to share the log). Click **Make native** once after you turn it on: it prepares a second set of shaders beside the first, which takes about as long as the first time and up to 6 GB more. The game waits for that. You can go back at any time, the first set stays ready. But when **Make native** makes shaders faster after an update, it does that only for the set in use. The other one has to be made again when you switch to it. Until 26 December 2026 its name was "M5 shader speedups". |
| **Performance display** | macOS: Apple's Metal HUD. WinMac: the frame counter of the graphics bridge, whose FPS counts real frames. With frame generation, `total` next to it counts the generated ones as well. |
| **Session log** | On from the start, on **Medium**. It records how a session ran, in one file. After the game you can share it with one click, see "If something goes wrong". Nothing is sent by itself, and the file is deleted after 72 hours. If you had an earlier version, the log was off there: it is switched on once, and if you switch it off after that, it stays off. |
| **Hang protection** | Closes the game if the graphics chip hangs, before the whole Mac freezes. Always on. If the chip only drops out for a moment and goes on working, the game goes on too. No setting changes by itself after that. If it happens often on your Mac, section 5 of [docs/tuning.md](docs/tuning.md) says what you can try. |

## Benchmark

How fast is your Mac? The benchmark takes 4 minutes, with the same save and the same settings on every Mac. So the numbers can be compared, Series X
with Series X and Series S with Series S.

1. Prepare the shaders with **Make native** on the tab **Shaders**. Otherwise the game builds them during the benchmark, and the result is too low.
2. Click **Benchmark…** on the tab **Performance**, choose **Series X** or **Series S**, and click **Start benchmark**.
3. Go on with the story in the game's start menu. The save may show German texts. Raul's mission begins near you, but maybe not in sight: look for it on
   the game's map, go there and start it. Cutscenes can be skipped.
4. Play on, without a break in the menu. The 4 minutes begin 1 minute after the world is loaded. Then the game closes by itself.
5. The result opens. **Submit to MetalWatch** opens the form of [MetalWatch VI](https://metalwatch-vi.github.io) in your browser, filled in. It compares
   how fast such projects run on different Macs. Tick the two boxes at its end and submit it yourself. **Send to HybridMac…** does the same with a message
   to this project. You need a GitHub account for both, that is free. Everyone can read them. They hold numbers and settings, and nothing of the game.
   Later you find the result on the tab **Performance**, on the card **Session log**, in the list of logs. It is not deleted after 72 hours.

The settings are always these: 1280 × 720 shown at 1920 × 1080 with FSR 4, ray tracing on, draw distance 70 %, pedestrians and traffic 50 %. **First
person**, **Button guide in the game**, **HDR**, **Anti-lag**, **Frame generation**, **Redstone on the Neural Engine** and **Experimental faster MetalFX** are off, **Texture filter**, **Heat haze**, **Distance blur**, **Depth of field** and **Vignette** are the game's own, and nothing you chose in the F10 menu
counts. What your Mac cannot do is left out, and the result says so. **Version**, **Controller**, **Mouse beside the controller**, **Button symbols** and **M3/M4 Experimental Shader Speedup**
stay the way you chose them. Change nothing while it runs: the result names what you changed. Your own settings and your own save are not touched. There is no result if a menu or another window was in front of the game for long.

The game itself asks for 30 frames per second and no more, and the benchmark keeps it that way, whatever you chose under **Frame rate**. So a Mac that
shows 30.0 may be faster than that. `gpu_ms` in the result is a hint: the time the graphics chip needs for one frame, out of 33.3 ms. No more than a hint,
because a chip with time to spare also runs slower.

In Terminal: `./Start.command start --benchmark x` (or `s`), and afterwards `./Start.command logs report`.

Is your Mac much slower than others with the same chip? Then `./Start.command speedlog on` before the benchmark helps me most: the log file gets a table of
what takes how long on your graphics chip. Then please drag the file into the message too, **Show in Finder** finds it. The game is a bit slower with it, so turn it `off` again afterwards. [What is in it](docs/tuning.md#what-takes-how-long-speedlog).

## Share how fast it runs

A session of your own can be shared too, as long as the **Session log** on the tab **Performance** is on. Play one kind of scene for at least
5 minutes, or for hours: every minute of a long session counts. The first 2 minutes after loading and the time in menus do not count.
**Frame generation** may be on: only the real frames are counted, and the text says that it was on, because it takes time on the graphics chip. Then quit
the game. In the window that comes, click **Submit to MetalWatch**: it names the open world as the scene. For another one, or to write what you did there,
open **Share the frame rate** in the same window first.

| Button | What it does |
|---|---|
| **Submit to MetalWatch** | Opens the form of MetalWatch in your browser, filled in. Tick the two boxes at its end and submit it. |
| **Send to HybridMac…** | Opens a message to this project, filled in too. The text is enough. If you like, drag the log file into it as well. |
| **Copy text**, **Save text…** | Only the text, for any other place |

Each page gets the text when it opens. Only you can send it there, with your GitHub account, and then everyone can read it. The text says how many real
frames per second there were, on average and in the median, the slowest ones, the course over time, how long you played, how much memory the game took,
how warm the Mac got, whether the graphics chip had errors, the scene, your chip, memory and macOS, the settings and the exact version. Nothing is
picked out: every frame of the measured time counts. Your name and the name of your Mac are not in it.

After a session of half an hour or more that ended well, HybridMac shows you a ticket with your time and your frame rate, and asks whether you want to share
them. After a shorter one it comes too if the game ran at more than 35 real frames per second without **Frame generation**, over at least 5 measured minutes.
Each session has one ticket. It comes right after the game, and the session log stays closed then: you find it on the tab **Performance**. If HybridMac was
closed meanwhile, the ticket comes when you open it again. **Share my results** opens only the form of MetalWatch, filled in, with the open world as the scene.
Nothing is sent before you click it, and nothing is public before you tick the two boxes and submit the form yourself. **Don't ask again** ends the tickets.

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
| The big button says **Make native** and not **Start game** | A new version of HybridMac or of macOS needs shaders that are not there yet. Click it. How long it takes stands above the cards, and you can click **Pause** and go on later. After that the button is **Start game** again (see "Updates"). |
| **Make native** is grey, and the disk is too full | Free up as much as the window says and come back to it. You need not open HybridMac anew. |
| **Make native** stops and names Apple's shader converter | It is a part of Apple's toolkit. Restart the Mac and try again. If that does not help, get the toolkit once more: in the Finder choose **Go > Go to Folder**, enter `~/Library/Application Support/WinMac-Hybrid/apple`, and put the folder `gptk` in the Trash. Put the toolkit file in Downloads there too. Then click **Run Setup** on the tab **This Mac**: it asks for the newest toolkit. |
| **Start game** opens a window that says **Too much luggage** | The game does not fit into the memory next to what is open. Then macOS has to make room all the time, and the game stutters, most of all where it loads a new place. The window says how much the game needs with your settings and which apps hold the most. **Quit all** quits them as Command and Q does, so each can still ask you to save. Click a suitcase to take out only that one, or click **Start anyway**. Ray tracing, Series X, AMD Redstone and an output above 1080p need the most. The numbers are estimates from the logs of 69 sessions. **Don't ask again** ends this window. |
| The game closes by itself and the window says the graphics chip hung or had an error | If the window says that the chip is free again, you can start the game again right away. If it asks for a restart, restart the Mac before you play again: the starter stays locked until then. |
| The mouse does nothing in the game | Click into the picture once. **F8** (fn+F8 on a MacBook) gives the pointer back. If you play with a controller, **Mouse beside the controller** on the tab **Controls** has to be on. |
| The game crashed | A ticket comes, right after it or when you open HybridMac the next time, also after a restart of the Mac. It says how long you played and what happened. **Share my log** opens a message to this project in your browser, filled in, and copies the log: click into the message, press ⌘V, and send it. If nothing appears there, drag the file in from Finder, which shows it. Nothing is sent before you do that. Each crash has one ticket, and **Don't ask again** ends them. If you quit the game yourself, or the graphics chip only dropped out and the game went on, none comes. |
| The game is slow or has faults | After the game a window comes with the session log. Write in a few words what happened and click **Share log…**. A message to this project opens in your browser, filled in, and the file is copied: click into the message, press ⌘V, and send it. If that does not work in your browser, drag the file in from Finder, which shows it. Only you can send it, with your GitHub account, and then everyone can read it. Names, addresses, serial numbers, private paths and the names of the game's files are replaced in it. **What's inside** shows its summary, and if you want to read all of it first, open the file: **Show in Finder** finds it. You find the log later on the tab **Performance**, on the card **Session log**, for 72 hours. |
| The game runs well and gets slower after some minutes, and the Mac is hot | macOS slows the chips down then. Most MacBook Pros with a Pro or Max chip have a High Power Mode, in which the fans may run faster: **System Settings > Battery > Energy Mode**, "On power adapter". [Apple says](https://support.apple.com/101613) which Macs have it. In two logs of an M4 Max without it the game went from 30 to about 25 frames a second after four minutes. How much the mode helps there, nobody has told me yet. |
| It ran better before the last update | **Go back to previous version…** on the tab **This Mac** brings back one of the last five versions, as it was (see "Updates"). |
| You cannot find a button | The window has six tabs. Everything about controller, keys and mouse is on **Controls**. The benchmark and the session log are on **Performance**, **Make native** is always on **Shaders**, and **Run Setup**, **Private folder…** and the updates are on **This Mac**. |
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

Afterwards HybridMac closes and opens again by itself, because an update often brings a new window too. It waits until nothing runs and no question is open, and
the new window says what has changed.

Some updates need shaders your Mac does not have yet, or new ones in place of old ones that can do harm. After an update of macOS, too, your Mac has to
prepare them again. Then the game waits: the big button is **Make native** instead of **Start game** until they are ready. Above the cards the window says
why and how long it takes, and right after the update a window tells you once. Only what is new is made, the rest stays. You can click **Pause** and go on
later. When it is done, the button is **Start game** again; the game does not start by itself.

If the disk is too full for that, the window says how much space it needs, how much is free, and how much more you have to free up. Make room and come back
to the window: then the button works, and you need not open HybridMac anew. The game itself needs 17 GB of free space to start. The Finder can show more free
space than HybridMac, because it also counts space that macOS has not freed yet.

Should **Make native** stop twice in a row because of an error of HybridMac, the game starts without it, and the window says so. Then the game makes what is
missing while you play, and that can stutter. Please report the error. The game also starts if **Make native** may not write into its folder, for example after
a command with `sudo`. Then the window names the folder.

After any other update you can play at once. But a new version can know more shaders than the one before, so click **Make native** once, on the tab
**Shaders**; a dot there reminds you. How long it takes depends on how much is new.

The same click makes the packed shaders, if this Mac does not have them yet: one file of 1.1 GB on the disk that keeps shaders out of the memory while
you play. That should save about 400 MB on an M5 Pro with ray tracing (calculated, not measured in the game with this file yet). Making it takes about 10
seconds there. The game runs without the file, too.

On a Mac with less than 32 GB of memory the first start also writes about 0.7 GB of the game's own shader programs into a file that later starts use again.
That should save about 0.5 GB of memory (an estimate, not measured yet).

Sometimes a new version can also make some of the shaders you have faster. Then the window says so, and how long it takes at most. That is up to you: until
**Make native** has finished, the game uses the ones you have.

**Go back to previous version…** on the tab **This Mac** shows the last five versions before yours, each with its day and with what was new in it. The one
you choose comes back as it was then: the program, the files of HybridMac and its window. Your settings, saves, shaders and your private folder stay. If the
shaders have to be prepared again, the window says so before you click. HybridMac then closes and opens again by itself, with the window of that version.

A version that is "On this Mac" needs no network. One that is not there any more is built again first, as with an update, and the version you have stays in
use until that is done and tested. After an update HybridMac keeps the last five versions and deletes older ones; each takes about 200 MB.

HybridMac does not offer you the version you left again by itself, only a newer one. An earlier version that does not know this yet can offer it again after
a day; **Later** puts it off. **Check for updates** gets you the newest version at any time. An earlier version comes with the window of its time, and that
may not have this list yet. To go to another one from there, update first.

If you have changed files in the folder of HybridMac, it says so and changes nothing. If your Mac goes off in the middle, just open HybridMac again: it
finishes that first. In Terminal, `./Start.command update versions` shows the same list, and `./Start.command update back` with the name of a version goes
to it. Without a name it goes to the version before the last update.

Up to 25 December 2026 there was a second version, **Classic**. It is no longer part of HybridMac. Whoever had it chosen plays with the Hybrid after the
update, with all other settings as they were; saves and prepared shaders stay too. A Mac that only had Classic gets the Hybrid with the update or with
**Run Setup**, after one question before the downloads.

## Without the window

In Terminal, in the folder of the project (`cd ~/WinMac-Hybrid`):

```sh
./Start.command setup                     # build what is missing
./Start.command private "/path/to/folder" # take over a private folder from another Mac
./Start.command amd                       # get FSR 4 and AMD Redstone from their makers, as far as they are missing; asks first. With --again both anew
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
