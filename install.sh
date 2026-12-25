#!/bin/zsh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
# From an empty Mac to the setup of HybridMac with one line in Terminal:
#
#   /bin/zsh -c "$(curl -fsSL https://raw.githubusercontent.com/TheHandsomeShr3k/HybridMac/main/install.sh)"
#
# It looks what is missing, names it and asks once: Homebrew (which brings Apple's Command Line Tools) and Rosetta 2. It loads this
# repository into ~/WinMac-Hybrid and goes on with Start.command there: Setup names what it downloads and asks once as well.
# Nothing else is installed, no setting is changed, nothing is overwritten. The same by hand: GUIDE.md.

source=${WINMAC_HYBRID_SOURCE:-https://github.com/TheHandsomeShr3k/HybridMac}
folder=${WINMAC_HYBRID_FOLDER:-$HOME/WinMac-Hybrid}
brew=${HOMEBREW_PREFIX:-/opt/homebrew}/bin/brew
rosetta=/Library/Apple/usr/libexec/oah/libRosettaRuntime
toolkit=https://developer.apple.com/games/game-porting-toolkit/
state="$HOME/Library/Application Support/WinMac-Hybrid"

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

toolkit_there() {                              # where Setup looks too: Apple's .dmg, or the toolkit beside a private folder from another Mac
  setopt local_options extended_glob null_glob
  local place folder
  for place in ~/Downloads ~/Desktop; do
    print -rl -- $place/(#i)(game(?|)porting(?|)toolkit|evaluation?environment|gptk)*.dmg(-.)
    for folder in $place $place/(#i)*(winmac|hybridmac)*(/) $place/(#i)*(winmac|hybridmac)*/(#i)*(winmac|hybridmac)*(/); do
      local -a private=($folder/(#i)nur[-_\ ]lokal*(/))
      (( $#private )) && [[ -d $folder/apple/gptk/lib/external/D3DMetal.framework && -d $folder/apple/gptk/lib/external/CrossArchitecture.framework ]] && print -r -- $folder/apple/gptk/lib
    done
  done
}

main() {
  [[ $(uname -s) == Darwin ]] || stop "HybridMac only runs on a Mac."
  [[ $(sysctl -n hw.optional.arm64 2> /dev/null) == 1 ]] || stop "This Mac has an Intel chip. HybridMac needs Apple silicon, M1 or newer."
  local version=$(sw_vers -productVersion)
  (( ${version%%.*} >= 27 )) || stop "This Mac runs macOS $version. HybridMac needs macOS 27. Nothing was downloaded or changed."

  if [[ -e $folder && ! -f $folder/Start.command ]]; then
    stop "There is something else in $folder. Please rename it, then paste the line again. Nothing was changed there."
  fi

  print -r -- "HybridMac on this Mac: $(sysctl -n machdep.cpu.brand_string 2> /dev/null), macOS $version"
  print -r -- "There is no game in it. You need your own copy: the folder with its .exe and shaders.rpf."
  local need=()
  if [[ ! -x $brew ]]; then
    need+=("Homebrew with Apple's Command Line Tools, by its own installer from brew.sh. It asks for your password")
  elif ! tools_there; then
    need+=("Apple's Command Line Tools. macOS opens a window, click Install there")
  fi
  [[ -e $rosetta ]] || need+=("Rosetta 2 from Apple, for the game's own code. Apple shows its licence")
  if (( $#need )); then
    print -r -- $'\n'"This Mac still needs:"
    print -rl -- "  - "${^need}
    ask "Install this now?" || stop "Nothing was installed. HybridMac cannot be built without it. Paste the line again whenever you like."
  fi

  if [[ ! -d $state/apple/gptk/lib/external/CrossArchitecture.framework ]]; then      # an older toolkit does not have it, and Setup asks for another one
    print -r -- $'\n'"Looking for Apple's Game Porting Toolkit in Downloads and on the Desktop. If macOS asks whether Terminal may, allow it."
    local -a found=(${(f)"$(toolkit_there)"})
    if (( $#found )); then
      print -r -- "It is there already: ${found[1]/#$HOME/~}"
    else
      print -r -- "
One thing only you can get: Apple's Game Porting Toolkit (.dmg), free with any Apple account. Its page opens in your browser now.
Download it meanwhile and leave it in Downloads. Setup finds it there by itself."
      open "$toolkit"
      export WINMAC_HYBRID_PAGE=open                     # Setup does not open it a second time
    fi
  fi

  if [[ ! -x $brew ]]; then
    local installer
    installer=$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh) && [[ -n $installer ]] || stop "Homebrew's installer could not be loaded. Is this Mac online?"
    /bin/bash -c "$installer" < /dev/tty
    [[ -x $brew ]] || stop "Homebrew was not installed. Its own messages are above."
  fi

  if ! tools_there; then
    xcode-select --install 2> /dev/null
    print -r -- "Click Install in the window of macOS. This goes on by itself when it is done."
    until tools_there; do
      sleep 5
    done
  fi

  if [[ ! -e $rosetta ]]; then
    softwareupdate --install-rosetta < /dev/tty
    [[ -e $rosetta ]] || stop "Rosetta 2 was not installed. Apple's messages are above."
  fi

  if [[ -f $folder/Start.command ]]; then
    print -r -- "HybridMac is already in $folder. For a newer version click Check for updates in its window."
  else
    print -r -- "Loading HybridMac into $folder"
    git clone --quiet "$source" "$folder" || stop "HybridMac could not be loaded. Is this Mac online?"
  fi

  print
  cd "$folder" && exec ./Start.command < /dev/tty
}

main "$@"                                      # the last line: a download that was cut off does nothing
