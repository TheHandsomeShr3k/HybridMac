# From an empty Mac to the running game

Follow the steps in order. You need to be at the Mac for steps 1 to 5; after that it works alone for a while.
This text is in the app too: click **Guide** at the top right. Until everything is ready, the window also shows which step is next.

| Step | You do | The Mac does |
|---|---|---|
| 1 to 4 | about 15 minutes, plus the downloads | |
| 5 Setup | answer a few questions at the beginning | about 15 minutes on an M5 Pro, plus the downloads |
| 6 Choose the game | one click | |
| 7 Shaders | one click | 27 minutes on an M5 Pro, more on a chip with fewer cores |
| 8 Play | | the first start takes longer than later ones |

Times were measured on one MacBook Pro with M5 Pro. No other Mac was tried yet.

## The short way

Do step 1, and step 4 if you have a private folder. Then paste this line into **Terminal** and press Return. It does steps 2, 3 and 5 and asks before
each of them:

```sh
/bin/zsh -c "$(curl -fsSL https://raw.githubusercontent.com/TheHandsomeShr3k/WinMac-Hybrid/main/install.sh)"
```

Go on with step 6. The steps below do the same by hand.

## What you need

- A Mac with Apple Silicon. **Hybrid** needs macOS 27; **Classic** also runs on macOS 15 and 26. FSR 4 needs an M5 or newer, ray tracing an M3 or newer.
- 24 GB of memory for the Series X profiles, 16 GB for Series S. 20 GB of free disk space for Setup and 15 GB for the shaders.
- Your own copy of the game on this Mac: the folder with its `.exe` and `shaders.rpf`.

## 1. Get the two things only you can get

| What | Where | Tested with |
|---|---|---|
| Apple's **Game Porting Toolkit** (`.dmg`) | [developer.apple.com](https://developer.apple.com/games/game-porting-toolkit/), sign in with any Apple account | 4.0 beta 4 |
| **CrossOver Preview**, only for Hybrid | your own download from CodeWeavers | 20261211 |

Leave the `.dmg` of the toolkit in Downloads. Move the CrossOver app into **Applications**. You do not have to open it.

## 2. Three installations from Apple and Homebrew

Open **Terminal** and run these one after the other. Skip what you already have.

```sh
xcode-select --install
softwareupdate --install-rosetta
```

Then install Homebrew as [brew.sh](https://brew.sh) says. It asks for your password.

## 3. Get this repository

In Terminal:

```sh
git clone https://github.com/TheHandsomeShr3k/WinMac-Hybrid ~/WinMac-Hybrid
```

[GitHub Desktop](https://desktop.github.com) works too (**File > Clone Repository**). Do not use "Download ZIP": Setup needs the history of
the repository.

## 4. Copy your private folder (only if you have one)

Most people have none and go on with step 5. If you already use WinMac Hybrid on another Mac of yours and have parts of your own there, send
its folder `nur-lokal` over by AirDrop. Then put it here
(in Finder: **Go > Go to Folder…**; create the folder `WinMac-Hybrid` if it is not there):

```
~/Library/Application Support/WinMac-Hybrid/nur-lokal
```

It can hold an FSR 4 runtime, title notes and shaders of your own, so that this Mac gets the same state as the first one. **Never upload this
folder.** Without it the steps below are the same, and the ray tracing programs are built in step 5. FSR 4 is then not available: with Series X the
game keeps its own upscaler, with Series S MetalFX is used. [What else is missing then](README.md).

## 5. Setup

Double-click **`Start.command`** in the folder of the repository. The first time it asks in Terminal:

1. `Start setup now?` Press **y**.
2. The toolkit from step 1: drag the `.dmg` into the window and press Return.
3. A few downloads, each with its source and size: build tools, Rust, the source code of Wine, three files of the original WinMac, and the
   source of its ray tracing programs. Answer each with **y**. If you say no to the ray tracing programs, the game runs without ray tracing.

All questions come at the beginning. When Setup is finished, the window of WinMac Hybrid opens. If something is missing, Setup names it and stops;
do what it says and open `Start.command` again. Nothing that is finished is done twice.

macOS may ask whether an app may look for devices in your local network. The game does not need that: **Don't Allow**.

## 6. Choose the game

Click **Choose game…** and pick the `.exe` of your copy. Nothing in its folder is changed.

## 7. Prepare the shaders

Click **Make native**. Your Mac translates the shaders of your copy for exactly its own graphics chip. You can click **Pause**, close the
window, or restart the Mac, and go on later. Best plugged in, and with other programs closed.

This is needed once per Mac. Results from another Mac do not help, because they only fit the graphics chip they were made on.

## 8. Play

The profile that suits this Mac is already chosen. Click **Start game**. The game opens full screen in Game Mode.

- The first start can stand still for several seconds while it loads, and the first minutes stutter more than later ones.
- Connect the controller before the start. Standard uses a DualSense; other controllers can be chosen in the window.
- To compare the versions, choose **Hybrid** or **Classic** in the window. The prepared shaders are used by both.

## What the settings do

A profile sets all of them at once. "Tested" next to its name means that we drove with it on an M5 Pro. Everything else says "untested".

| Setting | What it does |
|---|---|
| **Version** | **Hybrid**: Wine and the graphics bridge run natively, only the game and WinMac itself are translated. **Classic**: everything runs through Rosetta, the way WinMac always did. **Original**: the unchanged WinMac by its author, which you can add under Updates. |
| **Console** | The console the game believes it runs on. Series X shows more detail. Series S needs less memory and stops at 1080p. |
| **Controller** | DualSense talks to macOS directly. Xbox is right for every other controller. The keyboard always works. |
| **Screen** | Full screen with Game Mode, full screen without it, or a window. |
| **Output**, **Rendered at** | The size of the finished picture, and the size the game renders at before upscaling. Never below 1280 × 720. |
| **FSR 4** | Upscaling with FSR 4. It needs an M5 or newer and your private folder (step 4). |
| **Sharpness** | Sharpening after upscaling. The game's own choice is the default. |
| **Ray tracing** | Rays on the graphics chip, from M3 on. Off uses estimated light instead. |
| **Draw distance** | How far away the world keeps its detail. 100 % is the game's own setting. |
| **Pedestrians**, **Traffic** | How many are out. 100 % is the game's own setting. Costs CPU time above all. |
| **Start prewarmed** | Starts with the shaders this Mac has already prepared. Leave it on. |
| **Performance display** | macOS: Apple's Metal HUD. WinMac: the frame counter of the graphics bridge. |
| **Session log** | Records how a session ran, in one file. Nothing is sent by itself. |
| **Hang protection** | Closes the game if the graphics chip hangs, before the whole Mac freezes. Always on. |

## If something goes wrong

| What you see | What to do |
|---|---|
| An option is grey | The reason stands next to it. |
| Setup stops with an error | It names the file with the whole output, in `~/Library/Application Support/WinMac-Hybrid/protokolle`. Open `Start.command` again after fixing it. |
| Ray tracing is grey after Setup | Run **Setup…** again and allow the source of the ray tracing programs. |
| The game closes by itself and the window says the graphics chip hung | Restart the Mac before you play again. The starter stays locked until then. |
| The game is slow or has faults | Switch the session log on (**Low**, **Medium** or **High**), play, then **Save log**. The result is one file without names and private paths. Nothing is sent by itself. Everyone can read an issue on GitHub, so look into the file before you attach it to one. |
| You want the version before | **Go back to previous version** in the window. |

## Updates

**Check for updates** looks for a new version of this repository. **Update** builds it next to the one you have, tests it without the game and only
then switches. Your settings, saves and shaders stay. If the shaders have to be prepared again, the window says so.

## Without the window

```sh
./Start.command setup                     # step 5
./Start.command game "/path/to/the.exe"   # step 6
./Start.command shaders all               # step 7
./Start.command check                     # is everything ready? starts nothing
./Start.command start                     # step 8
```

More about each part: [Setup](tools/einrichten/README.md), [Starter](tools/starter/README.md), [Shaders](tools/shader-werkstatt/README.md).
