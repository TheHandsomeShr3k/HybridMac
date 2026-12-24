#!/bin/zsh
# SPDX-License-Identifier: GPL-3.0-or-later
# From an empty Mac to the setup of WinMac Hybrid with one line in Terminal:
#
#   /bin/zsh -c "$(curl -fsSL https://raw.githubusercontent.com/TheHandsomeShr3k/WinMac-Hybrid/main/install.sh)"
#
# It looks what is missing and asks before each step: Homebrew (which brings Apple's Command Line Tools), Rosetta 2, and this
# repository in ~/WinMac-Hybrid. Then it goes on with Start.command there, which asks before every download as well.
# Nothing else is installed, no setting is changed, nothing is overwritten. The same by hand: GUIDE.md, steps 2, 3 and 5.

source=${WINMAC_HYBRID_SOURCE:-https://github.com/TheHandsomeShr3k/WinMac-Hybrid}
folder=${WINMAC_HYBRID_FOLDER:-$HOME/WinMac-Hybrid}
brew=${HOMEBREW_PREFIX:-/opt/homebrew}/bin/brew
rosetta=/Library/Apple/usr/libexec/oah/libRosettaRuntime
toolkit=https://developer.apple.com/games/game-porting-toolkit/

stop() {
  print -r -- $'\n'"$1"
  exit 1
}

ask() {                                        # from the terminal itself, so it also works when the script comes through a pipe
  local answer
  read -r "answer?$1 [y/N] " < /dev/tty || return 1
  [[ $answer == [yY]* ]]
}

tools_there() {                                # git itself would open a window of macOS when they are missing
  local tools=$(xcode-select -p 2> /dev/null)
  [[ -n $tools && -x $tools/usr/bin/git ]]
}

main() {
  [[ $(uname -s) == Darwin ]] || stop "WinMac Hybrid only runs on a Mac."
  [[ $(sysctl -n hw.optional.arm64 2> /dev/null) == 1 ]] || stop "This Mac has an Intel chip. WinMac Hybrid needs Apple silicon, M1 or newer."
  local version=$(sw_vers -productVersion)
  (( ${version%%.*} >= 15 )) || stop "This Mac runs macOS $version. WinMac Hybrid needs macOS 15 or newer."

  print -r -- "WinMac Hybrid on this Mac: $(sysctl -n machdep.cpu.brand_string 2> /dev/null), macOS $version"
  print -r -- "
There is no game in it. These things only you can get, best now while the rest is being installed:
  - your own copy of the game: the folder with its .exe and shaders.rpf
  - Apple's Game Porting Toolkit (.dmg), free with any Apple account: $toolkit"
  if (( ${version%%.*} >= 27 )); then
    print -r -- "  - CrossOver Preview from CodeWeavers, moved into Applications. Only the faster Hybrid mode needs it"
  else
    print -r -- "Hybrid mode needs macOS 27. On this Mac the Classic mode works."
  fi
  print
  ask "Open Apple's page for the toolkit in the browser?" && open "$toolkit"

  if [[ ! -x $brew ]]; then
    ask "Homebrew is missing. Install it with its own installer from brew.sh? It asks for your password." || stop "Homebrew is needed to build WinMac Hybrid. Nothing was installed."
    local installer
    installer=$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh) && [[ -n $installer ]] || stop "Homebrew's installer could not be loaded. Is this Mac online?"
    /bin/bash -c "$installer" < /dev/tty
    [[ -x $brew ]] || stop "Homebrew was not installed. Its own messages are above."
  fi

  if ! tools_there; then
    ask "Apple's Command Line Tools are missing. Install them? macOS opens a window." || stop "The Command Line Tools are needed to build WinMac Hybrid."
    xcode-select --install 2> /dev/null
    print -r -- "Click Install in the window of macOS. This goes on by itself when it is done."
    until tools_there; do
      sleep 5
    done
  fi

  if [[ ! -e $rosetta ]]; then
    ask "Rosetta 2 is missing. Install it from Apple? Apple shows its licence." || stop "Rosetta 2 is needed for the game's own code."
    softwareupdate --install-rosetta < /dev/tty
    [[ -e $rosetta ]] || stop "Rosetta 2 was not installed. Apple's messages are above."
  fi

  if [[ -x $folder/Start.command && -d $folder/.git ]]; then
    print -r -- "WinMac Hybrid is already in $folder."
  elif [[ -e $folder ]]; then
    stop "There is something else in $folder. Please rename it, then paste the line again. Nothing was changed there."
  else
    print -r -- "Loading WinMac Hybrid into $folder"
    git clone --quiet "$source" "$folder" || stop "WinMac Hybrid could not be loaded. Is this Mac online?"
  fi

  print
  cd "$folder" && exec ./Start.command < /dev/tty
}

main "$@"                                      # the last line: a download that was cut off does nothing
