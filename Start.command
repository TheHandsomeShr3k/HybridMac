#!/bin/zsh
# SPDX-License-Identifier: GPL-3.0-or-later
# WinMac Hybrid. Double-click to open it. In Terminal the same works without a window:
#   ./Start.command show        this Mac and your settings
#   ./Start.command check       check everything, start nothing
#   ./Start.command start       start the game
#   ./Start.command setup       build what is missing (asks once, before it downloads anything)
#   ./Start.command --help      everything else
cd "${0:A:h}" || exit 1
starter=(/usr/bin/python3 -I -B -S tools/starter/starter.py)
setup=(/usr/bin/python3 -I -B tools/einrichten/einrichten.py run)
app="aus/WinMac Hybrid.app"

if ! xcode-select -p > /dev/null 2>&1; then
  print "Apple's Command Line Tools are missing. Install them in Terminal with"
  print "  xcode-select --install"
  print "and open Start.command again."
  exit 1
fi
if [[ "${1:-}" == setup ]]; then
  shift
  exec $setup "$@"
elif (( $# )); then
  exec $starter "$@"
fi

if ! $starter ready; then
  print "This Mac is not set up yet. Setup builds WinMac from this folder. It asks once, before it downloads anything.\n"
  if ! $setup; then
    print "\nSetup is not finished. Open Start.command again whenever you like: it goes on where it stopped."
    exit 1
  fi
  print
fi

# Built once, and again when its source has changed or this folder was moved.
if [[ ! -d $app || -n "$(find tools/starter/app -type f -newer "$app/Contents/Info.plist" | head -1)" ||
      "$(plutil -extract WinMacRepo raw "$app/Contents/Info.plist" 2> /dev/null)" != "$PWD" ]]; then
  print "Building the window of WinMac Hybrid. This takes up to a minute …"
  if ! tools/starter/app/build.sh > /dev/null; then
    print "The window could not be built. You can still play from here: ./Start.command start"
    exit 1
  fi
fi
open "$app"
print "WinMac Hybrid is open. You can close this window."
