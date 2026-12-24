#!/bin/zsh
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
# Puts "HybridMac.app" into the Applications folder, built anew only if its source has changed or this folder was moved.
#   tools/starter/app/applications.sh      prints sentences for the user, and as the last line where the app is
# It asks nothing and needs no password: where /Applications may not be written, the app goes to Applications in the home folder.
# It only ever replaces its own app: the one made from this folder, or from a folder that is gone. Anything else stays as it is.
# With WINMAC_HYBRID_PFADE (previews, tests) the app stays in aus/. WINMAC_HYBRID_APPS=FOLDER stands in for /Applications (tests).
set -u
here="${0:A:h}"
root="${here:h:h:h}"
name="HybridMac.app"
built="$root/aus/$name"

value() { plutil -extract "$2" raw "$1/Contents/Info.plist" 2> /dev/null }
fresh() { [[ -d $1 && "$(value "$1" WinMacRepo)" == "$root" && -z "$(find "$here" -type f -newer "$1/Contents/Info.plist" | head -1)" ]] }
ours() {
  [[ -d $1 && ! -L $1 && -O $1 && "$(value "$1" CFBundleIdentifier)" == local.winmac-hybrid.starter ]] || return 1
  local made="$(value "$1" WinMacRepo)"
  [[ $made == "$root" || ! -e $made ]]
}
# First beside it under another name, then renamed: there is never half an app, and if something fails the old one is back.
put() {
  local new="$folder/.HybridMac.new" old="$folder/.HybridMac.old"
  mkdir -p "$folder" && rm -rf "$new" "$old" && cp -R "$built" "$new" || return 1
  if [[ -d $there ]]; then mv "$there" "$old" || return 1; fi
  if ! mv "$new" "$there"; then
    [[ -d $old ]] && mv "$old" "$there"
    return 1
  fi
  rm -rf "$old" "$built"      # one app on this Mac, not two with the same name
  for past in "$root/aus/WinMac Hybrid.app" "$folder/WinMac Hybrid.app"; do      # its name until 24 Dec 2026
    if ours "$past"; then rm -rf "$past"; fi
  done
  return 0      # the app is there, even if one with the old name could not be removed
}

# Opened twice at the same moment: the second waits here and then finds everything done. The lock ends with this script.
zmodload zsh/system && zsystem flock -t 120 "$here/build.sh" 2> /dev/null

folder="" where="your Applications folder"
if [[ -z "${WINMAC_HYBRID_PFADE:-}" ]]; then
  folder="${WINMAC_HYBRID_APPS:-/Applications}"
  [[ -d $folder && -w $folder ]] || folder="$HOME/Applications" where="the folder Applications in your home folder"
  there="$folder/$name"
  if [[ -e $there || -L $there ]] && ! ours "$there"; then
    print "Another HybridMac is already in $where. It stays as it is, and this one opens from $root/aus."
    folder=""
  fi
fi
if [[ -z $folder ]] || ! fresh "$there"; then
  fresh "$built" || "$here/build.sh" > /dev/null || exit 1
  if [[ -n $folder ]] && ! put 2> /dev/null; then
    rm -rf "$folder/.HybridMac.new"
    print "HybridMac could not be put into $where. It opens from $root/aus instead."
    folder=""
  fi
fi
if [[ -z $folder ]]; then
  print "$built"
else
  print "HybridMac is in $where. Open it there from now on."
  print "$there"
fi
