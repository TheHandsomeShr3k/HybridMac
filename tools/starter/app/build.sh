#!/bin/zsh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
# Builds "WinMac Hybrid.app" with Apple's own compiler (Command Line Tools). Downloads nothing, installs nothing.
#   tools/starter/app/build.sh [FOLDER]      default: aus/ in this repo
# The app only shows the window. Everything else is done by tools/starter/starter.py in this folder.
set -eu
HERE="${0:A:h}"
ROOT="${HERE:h:h:h}"
OUT="${1:-$ROOT/aus}"
APP="$OUT/WinMac Hybrid.app"
mkdir -p "$OUT"
work="$(mktemp -d "$OUT/.app.XXXXXX")"
trap 'rm -rf "$work"' EXIT
new="$work/WinMac Hybrid.app/Contents"
mkdir -p "$new/MacOS" "$new/Resources" "$work/WinMac.iconset"
swift=(swiftc -target arm64-apple-macos15.0 -module-cache-path "$work/cache")
$swift -O -swift-version 6 -parse-as-library -o "$new/MacOS/WinMac Hybrid" "$HERE"/*.swift
$swift -o "$work/icon" "$HERE/icon/Icon.swift"
"$work/icon" "$work/WinMac.iconset"
iconutil -c icns -o "$new/Resources/WinMac.icns" "$work/WinMac.iconset"
cp "$HERE/Info.plist" "$new/Info.plist"
plutil -insert WinMacRepo -string "$ROOT" "$new/Info.plist"
codesign --force --sign - "$work/WinMac Hybrid.app" 2> /dev/null
rm -rf "$APP"
mv "$work/WinMac Hybrid.app" "$APP"
print "$APP"
