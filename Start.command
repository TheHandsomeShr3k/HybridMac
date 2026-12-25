#!/bin/zsh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
# HybridMac. Double-click it once: it sets this Mac up and puts the app into your Applications folder.
# In Terminal the same works without a window:
#   ./Start.command show        this Mac and your settings
#   ./Start.command check       check everything, start nothing
#   ./Start.command start       start the game
#   ./Start.command setup       build what is missing (asks once, before it downloads anything)
#   ./Start.command --help      everything else
cd "${0:A:h}" || exit 1
starter=(/usr/bin/python3 -I -B -S tools/starter/starter.py)
setup=(/usr/bin/python3 -I -B tools/einrichten/einrichten.py run)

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
    print "\nSetup is not finished, the reason is above. Once that is solved, open Start.command again: it goes on where it stopped."
    exit 1
  fi
  print
fi

print "Opening HybridMac. The first time this takes up to a minute …"
if ! said="$(tools/starter/app/applications.sh)"; then
  print "The window could not be built. You can still play from here: ./Start.command start"
  exit 1
fi
said=("${(@f)said}")
open "$said[-1]"
print -l -- "${(@)said[1,-2]:-HybridMac is open.}" "You can close this window."
