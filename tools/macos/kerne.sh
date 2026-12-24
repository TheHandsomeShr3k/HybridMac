#!/bin/sh
# Builds the native side of WINMAC_KERNE (tools/macos/kerne/lib.rs):
#   tools/macos/kerne.sh OUTPUT_DIR WINDOWS_CC
# It writes OUTPUT_DIR/aarch64-unix/winmac_kerne.so, an arm64 macOS library
# that decodes Opus, XMA and BCPack, and OUTPUT_DIR/x86_64-windows/
# winmac_kerne.dll, a PE stub marked as a Wine builtin DLL. OUTPUT_DIR is the
# Metal bridge's (metal-bridge.sh), which is on WINEDLLPATH: Wine binds the
# library to the stub, and WinMac looks for the stub beside the bridge's.
# An ARM64 Wine looks for the stub's name in aarch64-windows, whatever the
# stub is built for, so the same file is there too.
#
# Only a native Wine has an aarch64-unix folder. Under an x86_64 Wine the
# stub has no library, and WinMac decodes everything itself as before.
#
# WINDOWS_CC is the clang for x86_64-w64-mingw32, as for metal-bridge.sh.
# WINMAC_KERNE_CPU is what the library is built for (apple-m1: any Mac).
# One rustc on one core, some 15 s; no cargo, so Cargo.lock stays as it is.
set -e
out="$1"
cc="$2"
[ -n "$out" ] && [ -n "$cc" ] || { echo "usage: $0 OUTPUT_DIR WINDOWS_CC" >&2; exit 2; }
root="$(cd "$(dirname "$0")/../.." && pwd)"
mkdir -p "$out/aarch64-unix" "$out/x86_64-windows" "$out/aarch64-windows"
out="$(cd "$out" && pwd)"
so="$out/aarch64-unix/winmac_kerne.so"
dll="$out/x86_64-windows/winmac_kerne.dll"

(
    cd "$root"
    MACOSX_DEPLOYMENT_TARGET=15.0 ${RUSTC:-rustc} --edition 2024 --crate-type cdylib --crate-name winmac_kerne \
        --target aarch64-apple-darwin -C opt-level=3 -C codegen-units=1 -C target-cpu="${WINMAC_KERNE_CPU:-apple-m1}" \
        -C strip=debuginfo -C link-arg=-Wl,-install_name,@rpath/winmac_kerne.so -o "$so" tools/macos/kerne/lib.rs
)
codesign -s - -f "$so" 2>/dev/null
nm -gU "$so" | grep -q ___wine_unix_call_funcs || { echo "$so: no __wine_unix_call_funcs" >&2; exit 1; }

"$cc" -O2 -shared -o "$dll" -x c - <<'C'
/* The PE side: nothing but a module for Wine to bind winmac_kerne.so to. */
#include <windows.h>
BOOL WINAPI DllMain(HINSTANCE instance, DWORD reason, LPVOID reserved)
{
    (void)instance; (void)reason; (void)reserved;
    return TRUE;
}
C
# The mark of a builtin DLL, as in metal-bridge.sh.
pe=$(od -An -t u4 -j 60 -N 4 "$dll" | tr -d ' ')
[ "$pe" -ge 96 ] || { echo "$dll: PE header at $pe, inside the builtin mark" >&2; exit 1; }
{ printf 'Wine builtin DLL'; head -c 16 /dev/zero; } | dd of="$dll" bs=1 seek=64 conv=notrunc 2>/dev/null
cp "$dll" "$out/aarch64-windows/winmac_kerne.dll"
