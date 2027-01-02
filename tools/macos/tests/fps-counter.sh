#!/bin/sh
# What the counter in the picture says (fill_fps_hud in tools/macos/metal-bridge.sh) with and without frame generation, and how large it is on usual screens: the
# bridge's own text with a made-up clock. No GPU, no window.
set -eu
bridge="$(cd "$(dirname "$0")/.." && pwd)/metal-bridge.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-counter.XXXXXX")"
trap 'rm -f "$tmp/check.c" "$tmp/check"; rmdir "$tmp"' EXIT

{
    cat <<'C'
#include <assert.h>
#include <mach/mach.h>
#include <math.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef unsigned long long u64;
static u64 clock_ns = 1000000000ull;
static u64 now_ns(void) { return clock_ns; }
C
    sed -n '/^struct fps_hud_uniform {/,/^};/p; /^static uint8_t hud_char_code/,/^}/p; /^static u64 fg_shown_ts/,/^}/p; /^static _Atomic u64 hud_pipes_left/p; /^static float hud_scale/,/^}/p; /^static _Atomic int counter_clear;/p; /^static void fill_fps_hud/,/^}/p' "$bridge"
    cat <<'C'
// A row as somebody reads it, from the glyphs the shader gets. `chip`: what stands on frame generation's chip.
static char row[33], chip[33];
static void read_row(const struct fps_hud_uniform *h)
{
    static char of[64];
    memset(of, '?', sizeof of);
    for (int c = 32; c < 127; c++) {
        const uint8_t g = hud_char_code((char)c);
        if (g < 64 && (g != hud_char_code(' ') || c == ' ')) of[g] = (char)c;
    }
    int n = 0;
    assert(h->count0 <= 32);
    for (uint32_t i = 0; i < h->count0; i++) {
        row[i] = of[h->chars[i] & 0x3f];
        if (h->chars[i] & 0x40) chip[n++] = row[i];
    }
    row[h->count0] = chip[n] = 0;
}
// Two seconds of pictures `ms` apart, `made` ones between every two, and then the counter.
static void play(double ms, int made, int armed, const char *want, const char *on_chip)
{
    struct fps_hud_uniform h;
    const u64 step = (u64)(ms * 1e6);
    for (u64 t = 0; t < 2000000000ull || t < 4 * step; t += step) {
        for (int i = 1; i <= made; i++) { clock_ns += step / (u64)(made + 1); fg_note_shown(); }
        clock_ns += step - (u64)made * (step / (u64)(made + 1));
        fill_fps_hud(&h, 1920, 1080, armed);
    }
    read_row(&h);
    if (strcmp(row, want) || strcmp(chip, on_chip)) { printf("the counter says \"%s\" (chip \"%s\"), not \"%s\" (chip \"%s\")\n", row, chip, want, on_chip); exit(1); }
}
int main(int argc, char **argv)
{
    struct fps_hud_uniform h;
    // Every letter of the counter has a glyph: one without would be a space.
    for (const char *c = "FPS|ms total FG idle CPU RAM % Shaders left done spent ETA : -. 0123456789"; *c; c++)
        if (*c != ' ' && hud_char_code(*c) == hud_char_code(' ')) { printf("no glyph for \"%c\"\n", *c); return 1; }

    fill_fps_hud(&h, 1920, 1080, 0);
    read_row(&h);
    assert(!strcmp(row, "--.- FPS | --.- ms") && !*chip);
    play(42.5, 0, 0, "23.5 FPS | 42.5 ms", "");
    play(42.5, 0, 1, "23.5 FPS | 42.5 ms | FG idle", "");
    play(42.5, 1, 1, "23.5 FPS | 42.5 ms  total 47.1 ", " total 47.1 ");
    play(20, 1, 1, "50.0 FPS | 20.0 ms  total 100 ", " total 100 ");
    play(8, 1, 1, "125.0 FPS |  8.0 ms  total 250 ", " total 250 ");
    play(1250, 1, 1, " 0.8 FPS | 999.9 ms  total 1.6 ", " total 1.6 ");
    play(100 / 3.0, 3, 1, "30.0 FPS | 33.3 ms  total 120 ", " total 120 ");       // with WINMAC_FG_PICTURES=4
    play(25, 2, 1, "40.0 FPS | 25.0 ms  total 120 ", " total 120 ");
    play(50 / 3.0, 3, 1, "60.0 FPS | 16.7 ms  total 240 ", " total 240 ");
    play(42.5, 0, 0, "23.5 FPS | 42.5 ms", "");             // switched off again

    // Pixels a glyph pixel by the height of the picture; a letter is 7 of them high.
    static const struct { const char *what; float w, h, scale; } screens[] = {
        { "1080p", 1920, 1080, 2 }, { "1440p", 2560, 1440, 2 }, { "MacBook Air 13", 2560, 1664, 2 }, { "MacBook Pro 14", 3024, 1964, 2 },
        { "4K", 3840, 2160, 2 }, { "MacBook Pro 16", 3456, 2234, 2 }, { "5K", 5120, 2880, 3 }, { "6K", 6016, 3384, 4 }, { "small window", 640, 360, 2 },
    };
    const float set = argc > 1 ? (float)atoi(argv[1]) : 0;
    for (size_t i = 0; i < sizeof screens / sizeof *screens; i++) {
        fill_fps_hud(&h, screens[i].w, screens[i].h, 1);
        const float want = set > 0 ? set : screens[i].scale;
        if (h.inv_target[2] != want) { printf("%s: scale %g, not %g\n", screens[i].what, h.inv_target[2], want); return 1; }
        assert(set > 2 || h.rect[0] + h.rect[2] <= screens[i].w);
        if (!set) printf("%s: letters %g pixels high\n", screens[i].what, 7 * h.inv_target[2]);
    }
    // In the shape for a MacBook's whole screen it keeps clear of the round corner: 16 pixels are 8 points there. Elsewhere it is where it was.
    fill_fps_hud(&h, 3024, 1964, 1);
    const float usual = h.rect[0];
    atomic_store(&counter_clear, 16);
    fill_fps_hud(&h, 3024, 1964, 1);
    assert(usual == 6 * h.inv_target[2] && h.rect[0] == fmaxf(usual, 16) && h.rect[1] == h.rect[0]);
    puts("the counter: every text and size as expected");
    return 0;
}
C
} > "$tmp/check.c"
clang -std=gnu11 -Wall -Werror "$tmp/check.c" -o "$tmp/check"
env -u WINMAC_METAL_HUD_SCALE "$tmp/check"
WINMAC_METAL_HUD_SCALE=1 "$tmp/check" 1
WINMAC_METAL_HUD_SCALE=5 "$tmp/check" 5
WINMAC_METAL_HUD_SCALE=9 "$tmp/check"           # not one of them: as without
