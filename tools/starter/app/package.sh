#!/bin/zsh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
# Packs the app into HybridMac.dmg, for people who have nothing yet: the app, a link to Applications, and behind them the two steps.
#   tools/starter/app/package.sh [FOLDER]      default: aus/ in this repo
# It takes what is committed, from a fresh clone in a folder without a name of yours, so nothing of this Mac gets into the package
# (pruefen/test_paket.py looks for it). It downloads, installs and publishes nothing, and no window appears.
set -eu
here="${0:A:h}"
root="${here:h:h:h}"
mkdir -p "${1:-$root/aus}"
out="${${1:-$root/aus}:A}/HybridMac.dmg"
[[ -z "$(git -C "$root" status --porcelain)" ]] || print -u2 "Only what is committed goes into the package. This folder has more than that."

work="$(mktemp -d /private/tmp/hybridmac.XXXXXX)"
volume="$work/volume"
cleanup() {
  [[ ! -d $volume/HybridMac.app ]] || hdiutil detach -quiet -force "$volume" || true
  rm -rf "$work"
}
trap cleanup EXIT

git clone --quiet --no-local "$root" "$work/source"      # not file by file: right after a commit Git may still be tidying up here
app="$work/source/tools/starter/app"
HYBRIDMAC_PACKAGE=1 "$app/build.sh" "$work" > /dev/null
swiftc -swift-version 6 -parse-as-library -module-cache-path "$work/cache" -o "$work/background" "$app"/{Look,Seaside,package/Background}.swift

hdiutil create -quiet -size 40m -fs HFS+ -volname HybridMac "$work/first.dmg"
mkdir "$volume"
hdiutil attach -quiet -nobrowse -noautoopen -mountpoint "$volume" "$work/first.dmg"
ditto --norsrc --noextattr --noqtn --noacl "$work/HybridMac.app" "$volume/HybridMac.app"
ln -s /Applications "$volume/Applications"
mkdir "$volume/.background"
"$work/background" "$volume/.background/steps.tiff"
/usr/bin/python3 -I -B "$app/package/window.py" "$volume"
codesign --verify --strict --deep "$volume/HybridMac.app"
rm -rf "$volume/.fseventsd" "$volume/.Trashes"
hdiutil detach -quiet "$volume"
rm -f "$out"
hdiutil convert -quiet "$work/first.dmg" -format UDZO -imagekey zlib-level=9 -o "$out"
print "$out"
shasum -a 256 "$out" | cut -d ' ' -f 1
