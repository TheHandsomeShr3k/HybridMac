#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Which passes get layers for their drawings and which pipelines may be sent to them (WINMAC_M4_GRID_LAYERS, tools/metal/bridge/lamp-grid.h), and that the program file and the bridge mean the same bit
# with APART. Needs no GPU. lamp-grid-chip.sh asks the chip.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-lamp-grid.XXXXXX")"
trap 'rm -f "$tmp/check" "$tmp/check.c"; rmdir "$tmp"' EXIT
cat > "$tmp/check.c" <<'TEST'
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef unsigned long long u64;
#include "lamp-grid.h"
int main(int argc, char **argv)
{
    // so many layers by itself, with "grid", with "nogrid"; whether pipelines are made for it
    const int want = atoi(argv[1]), grid = atoi(argv[2]), may = atoi(argv[3]);
    int bad = 0;
#define IS(what, n) do { const int got = (what); if (got != (n)) { printf("%s is %d, not %d\n", #what, got, (n)); bad = 1; } } while (0)
    IS(lg_layers(40, 23, 1, 1, 0, 0), want);
    IS(lg_layers(40, 23, 0, 0, 0, 0), want);
    IS(lg_layers(128, 256, 1, 1, 0, 0), want);
    IS(lg_layers(40, 23, 1, 1, 0, TR_GRID), grid);
    IS(lg_layers(40, 23, 1, 1, 0, TR_NO_GRID), 0);
    for (int on = 0; on < 2; on++) {
        const unsigned bits = on ? TR_GRID : 0;
        for (int k = 0; k < 10; k++) IS(lg_layers(40, 23, 1, 1, 1u << k, bits), 0);     // a target, depth or stencil
        IS(lg_layers(40, 23, 4, 1, 0, bits), 0);
        IS(lg_layers(40, 23, 1, 6, 0, bits), 0);                                       // the title has layers of its own
        IS(lg_layers(0, 23, 1, 1, 0, bits), 0);
        IS(lg_layers(160, 256, 1, 1, 0, bits), 0);                                     // 40 tiles
        IS(lg_layers(1280, 720, 1, 1, 0, bits), 0);
    }
    IS(lg_may(1, 1), may);
    IS(lg_may(0, 1), 0);
    IS(lg_may(1, 2), 0);
    IS(lg_may(1, 3), 0);
    return bad;
}
TEST
number() { grep -o "\b$1 = [0-9]*" "$root/tools/metal/bridge/ray-start.h" | sed 's/.* //'; }        # the ways of a trial, as bits
xcrun clang "-DTR_GRID=$(number TR_GRID)" "-DTR_NO_GRID=$(number TR_NO_GRID)" -Wall -Werror -Wno-unused-parameter -I"$root/tools/metal/bridge" "$tmp/check.c" -o "$tmp/check"
look() { what="$1"; shift; env -u WINMAC_M4_GRID_LAYERS -u WINMAC_M4_TRIAL "$@" || { echo "FAILED: $what"; exit 1; }; }
look 'not set' "$tmp/check" 0 16 0
for n in 0 1 -3 x ''; do look "$n" "WINMAC_M4_GRID_LAYERS=$n" "$tmp/check" 0 16 0; done
look '16' WINMAC_M4_GRID_LAYERS=16 "$tmp/check" 16 16 1
look '2' WINMAC_M4_GRID_LAYERS=2 "$tmp/check" 2 2 1
look '900' WINMAC_M4_GRID_LAYERS=900 "$tmp/check" 64 64 1
look 'grid on trial' WINMAC_M4_TRIAL=15:nogrid,grid "$tmp/check" 0 16 1
look 'something else on trial' WINMAC_M4_TRIAL=30:asis,start8 "$tmp/check" 0 16 0
bit() { sed -n "$1" "$root/$2"; }
here=$(bit 's/^#define APART (1ull << \([0-9]*\)).*/\1/p' tools/metal/bridge/lamp-grid.h)
[ -n "$here" ] && [ "$here" = "$(bit 's/^pub(crate) const APART: u64 = 1 << \([0-9]*\);/\1/p' crates/winmac-gpu/src/metal/bridge.rs)" ] || { echo "FAILED: APART is another bit in bridge.rs"; exit 1; }
echo "lamp grid tests passed"
