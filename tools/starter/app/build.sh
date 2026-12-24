#!/bin/zsh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
# Builds "HybridMac.app" with Apple's own compiler (Command Line Tools). Downloads nothing, installs nothing.
#   tools/starter/app/build.sh [FOLDER]      default: aus/ in this repo
# The app only shows the window. Everything else is done by tools/starter/starter.py in this folder.
set -eu
HERE="${0:A:h}"
ROOT="${HERE:h:h:h}"
OUT="${1:-$ROOT/aus}"
APP="$OUT/HybridMac.app"
mkdir -p "$OUT"
work="$(mktemp -d "$OUT/.app.XXXXXX")"
trap 'rm -rf "$work"' EXIT
new="$work/HybridMac.app/Contents"
mkdir -p "$new/MacOS" "$new/Resources" "$work/WinMac.iconset"
swift=(swiftc -target arm64-apple-macos15.0 -module-cache-path "$work/cache")
$swift -O -swift-version 6 -parse-as-library -o "$new/MacOS/HybridMac" "$HERE"/*.swift
$swift -o "$work/icon" "$HERE/icon/Icon.swift"
"$work/icon" "$work/WinMac.iconset"
iconutil -c icns -o "$new/Resources/WinMac.icns" "$work/WinMac.iconset"
cp "$HERE/Info.plist" "$new/Info.plist"
plutil -insert WinMacRepo -string "$ROOT" "$new/Info.plist"
codesign --force --sign - "$work/HybridMac.app" 2> /dev/null
rm -rf "$APP"
mv "$work/HybridMac.app" "$APP"
# Until 24 Dec 2026 the app was called "WinMac Hybrid". Whoever opens that one after an update gets this one, and it moves to Applications.
past="$OUT/WinMac Hybrid.app"
if [[ -d $past && ! -L $past && "$(plutil -extract CFBundleIdentifier raw "$past/Contents/Info.plist" 2> /dev/null)" == local.winmac-hybrid.starter ]]; then
  rm -rf "$past"
  cp -R "$APP" "$past"
fi
print "$APP"
