#!/bin/zsh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
# Builds the drawing tool from the app's own source. It writes PNG files, no window appears.
#   tools/starter/pruefen/bilder.sh FOLDER      then: FOLDER/Picture STATUS.json SHADERS.json OUT.png [scene] [tab] [dark] [size]
set -eu
HERE="${0:A:h}"
OUT="${1:?folder}"
mkdir -p "$OUT/WinMac.iconset"
sources=("$HERE"/../app/*.swift(N) "$HERE/Picture.swift")
/usr/bin/python3 -I -B "$HERE/../../einrichten/einrichten.py" downloads --json > "$OUT/downloads.json"
swiftc -module-cache-path "$OUT/cache" -o "$OUT/icon" "$HERE/../app/icon/Icon.swift" && "$OUT/icon" "$OUT/WinMac.iconset" && iconutil -c icns -o "$OUT/WinMac.icns" "$OUT/WinMac.iconset"
swiftc -swift-version 6 -parse-as-library -target arm64-apple-macos15.0 -module-cache-path "$OUT/cache" -o "$OUT/Picture" ${sources:#*/App.swift}
