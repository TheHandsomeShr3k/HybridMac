#!/bin/bash
# Starts the title on the native Metal backend. Use WINMAC_UPSCALER_MODE=quality
# for the original M5 Pro measurements (docs/REPRODUCE.md).
#   tools/macos/repro-native.sh <full path of the title's executable> [more winmac arguments]
# Any WINMAC_* switch you set before running this wins over the values below (play-main-mac.sh sets the rest).
set -u
[ -n "${1:-}" ] || { echo "usage: $0 <the game's executable> [winmac arguments]" >&2; exit 2; }
exe="$1"; shift
REPO="$(cd "$(dirname "$0")/../.." && pwd)"
BRIDGE_DIR="${BRIDGE_DIR:-metal}"                       # a folder under target/ made by tools/macos/metal-bridge.sh
d() { eval "[ -n \"\${$1+x}\" ]" || export "$1=$2"; }
d WINMAC_GPU metal
d WINMAC_METAL_DLL "Z:$(echo "$REPO" | tr '/' '\\')\\target\\$BRIDGE_DIR\\x86_64-windows\\winmac_metal.dll"
export WINEDLLPATH="$REPO/target/$BRIDGE_DIR:${WINEDLLPATH:-}"
d WINMAC_MSC_LIB "$REPO/target/wine-cx/lib/external/D3DMetal.framework/Versions/A/Resources/libmetalirconverter.dylib"
d WINMAC_NATIVE_CLEAR_LOOPS 1
d WINMAC_NATIVE_SSE4A 1
d WINMAC_METAL_MEMLOG 1
# Memory: 24 GB Macs get a 10.8 GB Metal budget; play-main-mac.sh derives the budget for other sizes (45 % of the
# memory). No mip level is left out (see play-main-mac.sh). The step limit is empty (the title's own
# 1/15 s limit applies).
d WINMAC_TIME_STEP_MAX ""
d WINMAC_METAL_TEX_MIP_DROP 0
cd "$REPO" || exit 1
# WINMAC_CONSOLE=series-x plays the Series X profile (more memory and GPU load; not measured on 24 GB).
exec bash tools/macos/play-main-mac.sh "$exe" --console "${WINMAC_CONSOLE:-series-s}" "$@"
