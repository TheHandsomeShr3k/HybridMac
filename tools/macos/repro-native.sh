#!/bin/bash
# Starts the title on the native Metal backend. Use WINMAC_UPSCALER_MODE=quality
# for the original M5 Pro measurements (docs/REPRODUCE.md).
#   tools/macos/repro-native.sh <full path of the title's executable> [more winmac arguments]
# Any WINMAC_* switch you set before running this wins over the values below (play-main-mac.sh sets the rest).
set -u
[ -n "${1:-}" ] || { echo "usage: $0 <the game's executable> [winmac arguments]" >&2; exit 2; }
exe="$1"; shift
REPO="$(cd "$(dirname "$0")/../.." && pwd)"
case "${WINMAC_FSR4:-0}" in
    1|412)
        # Keep the optional bridge separate. An explicit BRIDGE_DIR still wins.
        if [ -z "${BRIDGE_DIR:-}" ] && [ -z "${WINMAC_METAL_DLL:-}" ]; then
            # Keep each optional bridge paired with its own graph revision.
            # A custom runtime always uses the caller's original selection.
            fsr48="$HOME/Library/Application Support/WinMac/FSR4-Lite-v4.8"
            fsr48_graph="$fsr48/build/fsr412_1080_di1_lm1_jm0_cs0_ae1_o1_up0_pc1_v5"
            if [ "${WINMAC_FSR4_V48:-1}" = 1 ] && [ -z "${WINMAC_FSR4_ROOT:-}" ] &&
               [ "${WINMAC_CONSOLE:-}" = series-x ] && [ "${WINMAC_OUTPUT:-}" = 1920x1080 ] &&
               [ "${WINMAC_SERIES_X_TEMPORAL:-0}" = 1 ] &&
               [ -s "$REPO/target/metal-fsr4-v48/x86_64-unix/winmac_metal.so" ] &&
               [ -s "$REPO/target/metal-fsr4-v48/x86_64-windows/winmac_metal.dll" ] &&
               [ -s "$fsr48/manifest-winmac.json" ] &&
               [ -s "$fsr48/build/fsr412_model/initializers-lite.bin" ] &&
               [ -s "$fsr48_graph/bindings.json" ] &&
               [ -s "$fsr48_graph/pre_tile_inline.metallib" ] &&
               [ -s "$fsr48_graph/post_wide.metallib" ] &&
               [ -s "$fsr48_graph/post_wide.bin" ]; then
                BRIDGE_DIR=metal-fsr4-v48
                WINMAC_FSR4_ROOT="$fsr48"
            elif [ -s "$REPO/target/metal-fsr4/x86_64-unix/winmac_metal.so" ] &&
               [ -s "$REPO/target/metal-fsr4/x86_64-windows/winmac_metal.dll" ]; then
                BRIDGE_DIR=metal-fsr4
            else
                echo "repro-native: optional metal-fsr4 bridge absent, using the installed Metal bridge" >&2
            fi
        fi
        export WINMAC_FSR4_ROOT="${WINMAC_FSR4_ROOT:-$HOME/Library/Application Support/fsr4-native-macos}"
        ;;
esac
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
