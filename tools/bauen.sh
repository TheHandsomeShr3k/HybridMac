#!/bin/sh
# Builds the programs of HybridMac from this source tree. It downloads nothing and installs nothing: what is
# missing is named, and Setup (Start.command) asks before it fetches anything.
#
#   tools/bauen.sh exe           aus/winmac.exe      the program itself, the same file for Hybrid and Classic
#   tools/bauen.sh exe-arm64ec   aus/winmac-arm64ec.exe  the optional ARM64EC executable
#   tools/bauen.sh bruecke       aus/bruecke/        the Metal bridge for Classic (x86_64, runs under Rosetta)
#   tools/bauen.sh bruecke-arm   aus/bruecke-arm/    the Metal bridge for Hybrid (arm64, runs natively), the same source
#   tools/bauen.sh helfer        aus/helfer/         the Hybrid's small start helpers (tools/hybrid)
#   tools/bauen.sh alles         the four above
#   tools/bauen.sh check         compiles the program without linking it (a quick look at a change)
#   tools/bauen.sh test          the unit tests that run on the Mac itself
#
# Settings (all optional, unless a target needs them):
#   AUS=FOLDER               where the results go (aus/ in this folder)
#   CARGO_TARGET_DIR=FOLDER  the working folder of all builds (target/ in this folder)
#   WINMAC_JOBS=N            how many cores a build may use (all but two)
#   WINMAC_D3DMETAL=FOLDER   Apple's D3DMetal.framework from your own Game Porting Toolkit: its shader compiler builds
#                            WinMac's own helper shaders. Without it the slower built-in forms are used.
#   WINMAC_FSR4_ROOT=FOLDER  a prepared FSR 4 runtime folder of your own (for the bridges). Without it: no FSR 4, MetalFX.
#   WINMAC_BRIDGE_PATCH=FILE a patch of your own (gzip) for the source of the bridges. If it does not fit this version, the
#                            bridges are built without it. own-parts.txt beside each bridge says which it was, and for which
#                            patch (SHA-256); Setup and the starter read it.
#   WINMAC_ONLINE=1          lets Cargo download missing Rust packages from crates.io
#
# The Wine of either version is made by Setup (tools/einrichten) from its published source code, Apple's toolkit and the
# patches in tools/macos/patches and patches-arm64; nothing of those programs is part of this repository.
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd -P)
cd "$ROOT"
AUS=${AUS:-$ROOT/aus}
CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$ROOT/target}
TARGET=x86_64-pc-windows-gnullvm
BREW=${HOMEBREW_PREFIX:-/opt/homebrew}
JOBS=${WINMAC_JOBS:-}
if [ -z "$JOBS" ]; then
    CORES=$(sysctl -n hw.ncpu)
    JOBS=$((CORES > 4 ? CORES - 2 : CORES))
fi
say() { printf '==> %s\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }
clone() { cp -c "$1" "$2" 2>/dev/null || cp "$1" "$2"; }

folders() {
    mkdir -p "$AUS" "$CARGO_TARGET_DIR"
    AUS=$(cd "$AUS" && pwd -P)
    CARGO_TARGET_DIR=$(cd "$CARGO_TARGET_DIR" && pwd -P)
    export CARGO_TARGET_DIR
}

# The files of the original WinMac that every build needs and this repository does not contain (docs/asset-policy.md):
# tools/einrichten/original.json names them with their checksums.
originals() {
    wrong=$(/usr/bin/python3 -I -B -S -c '
import hashlib, json, os
for x in json.load(open("tools/einrichten/original.json", encoding="utf-8")):
    if not os.path.isfile(x["path"]):
        print("  %s is missing" % x["path"])
    elif hashlib.sha256(open(x["path"], "rb").read()).hexdigest() != x["sha256_danach"]:
        print("  %s is another version or was changed; delete it" % x["path"])
') || die "tools/einrichten/original.json cannot be read."
    [ -z "$wrong" ] || die "files of the original WinMac that a build needs:
$wrong
They are not part of this repository. Run ./Start.command setup: it gets them and asks you before."
}

# The Rust toolchain rust-toolchain.toml names. Its folder is used directly: through rustup's proxy a missing part
# would be downloaded without a question.
rust() {
    channel=$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)
    bin="${RUSTUP_HOME:-$HOME/.rustup}/toolchains/$channel-aarch64-apple-darwin/bin"
    [ -x "$bin/cargo" ] || die "Rust $channel is missing. Run ./Start.command setup."
    [ -d "$bin/../lib/rustlib/$TARGET" ] || [ "${1:-}" = host ] || die "Rust's target $TARGET is missing. Run ./Start.command setup."
    PATH="$bin:$BREW/bin:/usr/bin:/bin:/usr/sbin:/sbin"
    export PATH
    LOCK=--locked
    [ "${WINMAC_ONLINE:-0}" = 1 ] || LOCK="--locked --offline"
}

# The compiler for WinMac's own helper shaders: Apple's DXC inside D3DMetal, through a small front end built here.
dxc() {
    [ -z "${WINMAC_HELPER_DXC:-}" ] || return 0
    lib=${WINMAC_D3DMETAL:-}
    if [ -z "$lib" ]; then
        for f in "$ROOT/target/wine-cx/lib/external/D3DMetal.framework" "$CARGO_TARGET_DIR/wine-cx/lib/external/D3DMetal.framework"; do
            [ ! -d "$f" ] || { lib=$f; break; }
        done
    fi
    DXC_LIB="$lib/Versions/A/Resources/libdxcompiler.dylib"
    if [ -z "$lib" ] || [ ! -f "$DXC_LIB" ]; then
        say "no D3DMetal found (WINMAC_D3DMETAL): helper shaders are built in their simpler form"
        unset DXC_LIB
        return 0
    fi
    helper="$CARGO_TARGET_DIR/dxc-d3dmetal"
    [ -x "$helper" ] && [ ! tools/macos/dxc-d3dmetal.sh -nt "$helper" ] || sh tools/macos/dxc-d3dmetal.sh "$helper"
    export DXC_LIB WINMAC_HELPER_DXC="$helper" WINMAC_DXC_JOBS="${WINMAC_DXC_JOBS:-2}"
}

exe() {
    originals; rust; dxc
    say "building $1"
    # shellcheck disable=SC2086
    cargo build --release $LOCK --target $TARGET -j "$JOBS" -p winmac
    clone "$CARGO_TARGET_DIR/$TARGET/release/winmac.exe" "$AUS/$1"
    say "$AUS/$1"
}

# bridge NAME ARCH: tools/macos/metal-bridge.sh into AUS/NAME, with FSR 4 if there is a prepared folder to build it from.
# It is built in a new folder of its own, and only a complete one takes the place of an earlier one.
bridge() {
    cc=$BREW/bin/x86_64-w64-mingw32-gcc
    [ -x "$cc" ] || die "$cc is missing (Homebrew's mingw-w64). Run ./Start.command setup."
    fsr=${WINMAC_FSR4_ROOT:-}
    with=0
    if [ -n "$fsr" ]; then
        [ -d "$fsr/src" ] && [ -d "$fsr/build" ] || die "$fsr is no prepared FSR 4 folder (it needs src/ and build/)."
        with=1
    else
        say "without FSR 4 (WINMAC_FSR4_ROOT is not set): MetalFX does the upscaling"
    fi
    new=$(mktemp -d "$AUS/.$1.XXXXXX")
    source=$ROOT/tools/macos/metal-bridge.sh
    copy=
    own=
    if [ -n "${WINMAC_BRIDGE_PATCH:-}" ]; then
        # The script finds its parts beside itself, so the changed copy gets the same neighbours. This tree stays as it is.
        # -F 0: every line around a change has to match. With its usual tolerance Apple's patch also changes lines that do not.
        copy=$(mktemp -d "$AUS/.source.XXXXXX")
        mkdir "$copy/macos" "$copy/metal"
        cp -R "$ROOT/tools/macos/fsr4" "$ROOT/tools/macos/redstone" "$ROOT/tools/macos/dualsense.m" "$copy/macos"
        cp -R "$ROOT/tools/metal/bridge" "$copy/metal"
        if gzip -dc "$WINMAC_BRIDGE_PATCH" | /usr/bin/patch -s -f -N -F 0 -r "$copy/rest" -o "$copy/macos/metal-bridge.sh" "$source" - > "$copy/said" 2>&1; then
            source=$copy/macos/metal-bridge.sh
            own="built in"
            say "with your own parts from $WINMAC_BRIDGE_PATCH"
        else
            own="do not fit"
            say "your own parts in $WINMAC_BRIDGE_PATCH do not fit this version; the bridge is built without them"
        fi
    fi
    say "building the Metal bridge ($2)"
    PATH="$BREW/bin:/usr/bin:/bin:/usr/sbin:/sbin" WINMAC_BUILD_FSR4=$with WINMAC_BRIDGE_ARCH=$2 \
        sh "$source" "$new" "$cc" || { rm -r "${new:?}" ${copy:+"$copy"}; die "the Metal bridge ($2) was not built; the reason is above"; }
    [ -z "$copy" ] || rm -r "${copy:?}"
    find "${new:?}" -depth \( -name fsr4 -o -name '*.dSYM' \) -type d -exec rm -r {} +
    chmod 755 "$new"
    [ -z "$own" ] || { echo "$own"; /usr/bin/shasum -a 256 < "$WINMAC_BRIDGE_PATCH" | cut -c 1-64; } > "$new/own-parts.txt"
    [ ! -d "$AUS/$1" ] || rm -r "${AUS:?}/$1"
    mv "$new" "$AUS/$1"
    say "$AUS/$1"
}

# helpers FOLDER: WINE/bin/wine, WINE/bin/wine-app and the library that gives the ARM64 Wine its own Metal cache folder
helpers() {
    mkdir -p "$1"
    say "building the start helpers"
    cc="/usr/bin/clang -arch arm64 -O2 -Wall -Wextra"
    $cc -mmacosx-version-min=26.0 -o "$1/wine" tools/hybrid/wine.c
    $cc -mmacosx-version-min=26.0 -DGAME -o "$1/wine-app" tools/hybrid/wine.c
    $cc -mmacosx-version-min=15.0 -dynamiclib -install_name @rpath/cxcompatdb.so -o "$1/cxcompatdb.so" tools/hybrid/suffix.c
    say "$1"
}

case "${1:-}" in
exe) folders; exe winmac.exe ;;
exe-arm64ec)
    folders
    TARGET=arm64ec-pc-windows-msvc
    if [ "$JOBS" -gt 4 ]; then JOBS=4; fi
    exe winmac-arm64ec.exe ;;
bruecke) folders; bridge bruecke x86_64 ;;
bruecke-arm) folders; bridge bruecke-arm arm64 ;;
helfer) folders; helpers "$AUS/helfer" ;;
alles) folders; exe winmac.exe; bridge bruecke x86_64; bridge bruecke-arm arm64; helpers "$AUS/helfer" ;;
check)
    folders; originals; rust; dxc; shift
    # shellcheck disable=SC2086
    cargo check --release $LOCK --target $TARGET -j "$JOBS" -p winmac "$@" ;;
test)
    folders; originals; rust host; shift
    # shellcheck disable=SC2086
    cargo test $LOCK -j "$JOBS" -p winmac-core -p winmac-game -p winmac-formats -p winmac-loader -p winmac-gpu -p winmac "$@" ;;
*) sed -n '2,/^set -eu/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 2 ;;
esac
