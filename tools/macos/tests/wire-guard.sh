#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Wires that are drawn again cannot hold the graphics chip (WINMAC_WIRE_GUARD, K_WIRE_GUARD in tools/metal/bridge/wire-overlay.h). The bridge's own text without a graphics chip: how it takes the command's
# words apart, then its two programs, run as C++ on made-up counts and made-up memory. wire-guard-chip.sh asks the chip.
set -eu
cd "$(dirname "$0")/../../.."
parts=$(mktemp "${TMPDIR:-/tmp}/winmac-wire-guard.XXXXXX")
programs=$(mktemp "${TMPDIR:-/tmp}/winmac-wire-guard.XXXXXX")
trap 'rm -f "$parts" "$programs"' EXIT

# Its place in the bridge: both ways of encoding know the command, and make room for its words.
for line in 'case K_WIRE_GUARD: {' 'k == K_WIRE_GUARD && (w\[i + 1\] == WIRE_DECIDE || w\[i + 1\] == WIRE_LOOK)' 'wire_guard_begins()' '!wire_guard_ones(o + 1, len - 2, &ask) : o\[0\] != WIRE_LOOK || !heap || !wire_guard_looks(o + 1, len - 2, '; do
    [ "$(grep -c "$line" tools/macos/metal-bridge.sh)" = 2 ] || { echo "not twice in the bridge: $line"; exit 1; }
done
# A pass that could not be interrupted: both ways ask for a picture in memory then, and an order that was lost counts for it on both.
[ "$(grep -c 'texture = wire_tile_for(OBJ(o\[6\]), atomic_load(&er_interrupted), ' tools/macos/metal-bridge.sh)" = 2 ] || { echo "not twice in the bridge: wire_tile_for"; exit 1; }
[ "$(sed -n '/^static void hf_fehler(/,/^}/p' tools/macos/metal-bridge.sh | grep -c 'er_count(er_code(e));')" = 1 ] || { echo "a lost order is not counted for wire_tile_for"; exit 1; }
# When the graphics chip hangs the log says how many draws each program and each pass had, and by that number the wires were found once. So these draws count there like all others.
for command in WIRE_DRAW K_DRAW_MESH; do
    case $command in WIRE_DRAW) from='if (o\[0\] == WIRE_DRAW) {' ;; *) from='case K_DRAW_MESH:$' ;; esac
    [ "$(grep -A 12 "$from" tools/macos/metal-bridge.sh | grep -c 'bb\.n_draw_direct++')" = 1 ] || { echo "the log of a hang does not count these draws: $command"; exit 1; }
done

{
    cat <<'OBJC'
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <assert.h>
typedef unsigned long long u64;
static id<MTLDevice> device;
static char line[4096];
#define fprintf(where, ...) snprintf(line, sizeof line, __VA_ARGS__)
#include "tools/metal/bridge/wire-overlay.h"
#undef fprintf
int main(int argc, char **argv)
{
    @autoreleasepool {
    // The words of what_wires_may_cost_goes_to_the_library (crates/winmac-gpu/src/metal/stream.rs), without the first two of each command.
    u64 w[] = {
        2 | 144ull << 32, 576 | 576ull << 32,
        7 | 1ull << 32, 2, 32000ull << 32, 2,
        600 | 2ull << 32, 0xfffffffbull << 32, 9 | 32002ull << 32, 1,
    }, l[] = { 0, 77, 32000 | 3ull << 32, 5 | 9ull << 32, 4 };
    enum { N = sizeof w / sizeof *w, L = sizeof l / sizeof *l };
    struct wire_ask ask;
    const struct wire_one *const one = wire_guard_ones(w, N, &ask);
    assert(one && ask.wires == 2 && ask.one == 144 && ask.all == 576 && ask.picture == 576);
    assert(one[0].asked[0] == 7 && one[0].asked[1] == 1 && one[0].asked[2] == 2 && one[0].look == 32000 && one[0].looks == 2);
    assert(one[1].asked[0] == 600 && one[1].asked[1] == 2 && (int)one[1].asked[3] == -5 && one[1].asked[4] == 9 && one[1].look == 32002 && one[1].looks == 1);
    struct wire_looks look;
    assert(wire_guard_looks(l, L, 10 * 24, &look) && look.first == 32000 && look.count == 3 && !look.compares);
    const uint32_t *const slots = (const void *)(l + 3);
    assert(slots[0] == 5 && slots[1] == 9 && slots[2] == 4);
    // Words that are not as they must be are not taken: the programs would read past what they are given, or past the heap.
    assert(!wire_guard_ones(w, N - 1, &ask) && !wire_guard_ones(w, N + 1, &ask) && !wire_guard_ones(w, 1, &ask));
    assert(!wire_guard_looks(l, L - 1, 240, &look) && !wire_guard_looks(l, L + 1, 240, &look) && !wire_guard_looks(l, 3, 240, &look) && !wire_guard_looks(l, L, 9 * 24 + 23, &look));
#define BAD(a, at, value) do { const u64 was = a[at]; a[at] = value; assert(!(a == w ? wire_guard_ones(w, N, &ask) != NULL : wire_guard_looks(l, L, 240, &look))); a[at] = was; } while (0)
    BAD(w, 0, 144ull << 32); BAD(w, 0, (WIRES_MOST + 1ull) | 144ull << 32); BAD(w, 0, 3 | 144ull << 32); BAD(w, 5, WIRE_LOOKS); BAD(w, 5, ~0u); BAD(w, 8, 9 | (u64)WIRE_LOOKS << 32);
    BAD(l, 2, 32000); BAD(l, 2, (WIRE_LOOKS - 2ull) | 3ull << 32); BAD(l, 2, ~0ull); BAD(l, 3, 5 | 10ull << 32); BAD(l, 4, ~0ull);
    l[0] = 1;
    assert(wire_guard_ones(w, N, &ask) && wire_guard_looks(l, L, 240, &look) && look.compares);

    // The line for the log: at once when something is left out, then each time it has doubled, else after 600, 1200, 2400 pictures.
    struct wire_said s;
#define LINE(large_, other_, one_, all_, pictures_) (line[0] = 0, s = (struct wire_said){ .large = large_, .other = other_, .beside = 3, .one = one_, .all = all_, .pictures = pictures_ }, wire_guard_tell(&s, 576), line[0] != 0)
    assert(!LINE(0, 0, 11, 30, 1) && !LINE(0, 0, 11, 30, 599) && LINE(0, 0, 11, 30, 600));
    assert(strstr(line, "in 600 pictures 0 were left out") && strstr(line, "filled 1.9 %") && strstr(line, "at most 5.2 %") && strstr(line, "(3 more had"));
    assert(!LINE(0, 0, 11, 30, 601) && !LINE(0, 0, 11, 30, 1199) && LINE(0, 0, 11, 30, 1200));
    assert(LINE(1, 0, 11, 30, 1201) && strstr(line, " 1 were left out because") && !LINE(1, 0, 11, 30, 1202) && LINE(1, 1, 11, 30, 1203) && strstr(line, ", and 1 because"));
    assert(!LINE(1, 2, 11, 30, 1204) && LINE(2, 2, 11, 30, 1205));
    // The places in the buffer of three pictures do not touch each other.
    wire_turn = 2;
    assert(wire_told_at(WIRES_MOST - 1) + 20 <= 3ull * WIRE_GUARD_BYTES && wire_told_at(0) == 2ull * WIRE_GUARD_BYTES);
    FILE *f = fopen(argv[1], "w");
    fputs(WIRE_GUARD_SOURCE, f);
    fclose(f);
    }
    return 0;
}
OBJC
} | xcrun clang -O1 -g -fsanitize=address,undefined -fobjc-arc -Wall -Werror -Wno-unused-function -Wno-unused-variable -I. -x objective-c - -o "$parts" -framework Metal -framework Foundation
"$parts" "$programs"

{
    cat <<'CPP'
#include <algorithm>
#include <cassert>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <string>
#include <vector>
typedef uint32_t uint;
typedef uint64_t gpu_ulong;
#define ulong gpu_ulong
struct bool4 { bool v[4]; };
struct uint4 { uint v[4]; uint4() {} uint4(uint a, uint b, uint c, uint d) : v{ a, b, c, d } {} };
static uint4 operator^(uint4 a, uint4 b) { for (int i = 0; i < 4; i++) a.v[i] ^= b.v[i]; return a; }
static uint4 operator*(uint4 a, uint b) { for (int i = 0; i < 4; i++) a.v[i] *= b; return a; }
static bool4 operator==(uint4 a, uint4 b) { bool4 r; for (int i = 0; i < 4; i++) r.v[i] = a.v[i] == b.v[i]; return r; }
static bool all(bool4 b) { return b.v[0] && b.v[1] && b.v[2] && b.v[3]; }
using std::max; using std::min;
#define kernel static
#define constant const
#define device
CPP
    sed -e '/^#include/d' -e '/^using namespace metal/d' -e 's/ \[\[[a-z_]*([0-9]*)\]\]//g' -e 's/ \[\[thread_position_in_grid\]\]//' "$programs"
    # The size of the small picture and what a wire may cover of it, as the caller has them.
    sed -n -E 's/^const (SMALL|COVERS): \[u32; 2\] = \[(.*)\];$/static const uint \1[2] = { \2 };/p' crates/winmac-gpu/src/metal/wire_overlay.rs
    cat <<'CPP'
struct Guard {
    Ask ask{};
    std::vector<One> ones; std::vector<gpu_ulong> seen; std::vector<uint> told, same = std::vector<uint>(512, 9), slots; std::vector<Entry> heap; std::vector<Note> notes = std::vector<Note>(512);
    Said said{};
    Guard() { ask.one = 576; ask.all = 1152; ask.picture = 576; }
    void wire(gpu_ulong samples, uint look = 0, uint looks = 0) { ones.push_back(One{ { 10u + uint(ones.size()), 1, 1, 7, 9 }, look, looks, 0 }); seen.push_back(samples); }
    void entry(const std::vector<uint> &m) { heap.push_back(Entry{ m.data(), 5, 4 * m.size() }); slots.push_back(uint(slots.size())); }
    void look(bool compares) {
        const Look l{ 100, uint(slots.size()), compares, 0 };
        for (uint i = 0; i < (slots.size() + 31) / 32 * 32; i++) wire_look(l, slots.data(), heap.data(), notes.data(), same.data(), i);
        for (size_t i = 0; i < same.size(); i++) assert(i < 100 || i >= 100 + slots.size() ? same[i] == 9 : same[i] == 9 || (compares && same[i] < 3));       // the group is wider than the entries are many
    }
    // Which wires are drawn, as text.
    std::string run() {
        ask.wires = uint(ones.size());
        told.assign(5 * ones.size() + 5, 99);
        if (!slots.empty()) look(true);
        wire_decide(ask, ones.data(), same.data(), seen.data(), told.data(), said);
        std::string s;
        for (size_t i = 0; i < ones.size(); i++) {
            const bool drawn = told[5 * i] != 0;
            for (int k = 0; k < 5; k++) assert(told[5 * i + k] == (drawn ? ones[i].asked[k] : 0u));
            s += drawn ? '1' : '0';
        }
        for (int k = 0; k < 5; k++) assert(told[5 * ones.size() + k] == 99);
        return s;
    }
};
// How much of the picture the triangles of one draw fill, which is from -1 to 1 both ways: in samples of the small picture, as the chip counts them, and in whole pictures.
struct Fill {
    struct P { double x, y; };
    gpu_ulong samples = 0;
    double pictures = 0;
    void triangle(P a, P b, P c) {
        const double twice = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if (twice == 0) return;
        if (twice < 0) std::swap(b, c);
        pictures += std::abs(twice) / 8;
        const auto [x0, x1] = std::minmax({ a.x, b.x, c.x });
        const auto [y0, y1] = std::minmax({ a.y, b.y, c.y });
        const auto first = [](double from, uint n) { return int(std::max(0.0, std::ceil((from + 1) / 2 * n - 0.5))); };
        const auto inside = [](P u, P v, P p) { return (v.x - u.x) * (p.y - u.y) - (v.y - u.y) * (p.x - u.x) >= 0; };
        for (int y = first(y0, SMALL[1]); y < int(SMALL[1]); y++) for (int x = first(x0, SMALL[0]); x < int(SMALL[0]); x++) {
            const P p{ (2.0 * x + 1) / SMALL[0] - 1, (2.0 * y + 1) / SMALL[1] - 1 };
            if (p.x > x1 || p.y > y1) break;
            samples += inside(a, b, p) && inside(b, c, p) && inside(c, a, p);
        }
    }
    bool drawn() const { Guard g; g.ask.one = COVERS[0]; g.ask.all = COVERS[1]; g.ask.picture = SMALL[0] * SMALL[1]; g.wire(samples); return g.run() == "1"; }
};
static double real(double from, double to) { static uint32_t dice = 5; dice = dice * 1664525 + 1013904223; return from + (to - from) * (dice >> 8) / 0xffffff; }
int main()
{
    int bad = 0;
    // Any numbers in place of a wire, 2816 triangles, as 22 full mesh groups make them. Whatever is drawn of them fills no more than twice what one wire may: numbers that lie close together around the middle, or
    // along the lines through it, as they do where all are divided by a much larger one, must not slip through between the samples. The same anywhere else.
    for (int place = 0; place < 60; place++) for (double wide : { 1.0, 0.3, 0.1, 0.05, 0.03, 0.01, 0.001 }) for (double high : { 1.0, 0.3, 0.1, 0.05, 0.03, 0.01, 0.001 }) {
        if (place && wide != high) continue;
        const Fill::P at{ place ? real(-1, 1) * (1 - wide) : 0, place ? real(-1, 1) * (1 - high) : 0 };
        Fill f;
        for (int i = 0; i < 22 * 128; i++) { const auto corner = [&] { return Fill::P{ at.x + real(-wide, wide), at.y + real(-high, high) }; }; const Fill::P a = corner(), b = corner(), c = corner(); f.triangle(a, b, c); }
        if (!f.drawn() || f.pictures * SMALL[0] * SMALL[1] <= 2.0 * COVERS[0]) continue;
        printf("numbers up to %g and %g around %g, %g: %llu samples of %u, so they are drawn, and fill the picture %.1f times\n", wide, high, at.x, at.y, (unsigned long long)f.samples, SMALL[0] * SMALL[1], f.pictures);
        return 1;
    }
    // Real cables of 3 cm close by, with both of their sides, as they are seen from a roof or a helicopter: a bundle stays, whichever way the camera looks. If each of those groups is a cable, that is 22 of them
    // in one draw, here 5 m away, and then fewer and nearer ones. The picture is 50 degrees high.
    const std::pair<int, double> bundles[] = { { 22, 5 }, { 12, 3 }, { 8, 2 }, { 4, 1 } };
    for (const auto &[cables, away] : bundles) {
        int gone = 0;
        double most = 0;
        for (int view = 0; view < 200; view++) {
            const double yaw = real(-0.9, 0.9), pitch = real(-0.5, 0.5), gap = real(0.15, 0.3), wide = 1 / std::tan(25 * M_PI / 180);
            Fill f;
            for (int c = 0; c < cables; c++) {
                const double off = (c - (cables - 1) / 2.0) * gap, y = off / 2 + real(-0.3, 0.3), z = away + off * 0.3, sag = real(0, 0.3);
                const auto point = [&](int i, double side, Fill::P &p) {
                    const double t = i / 16.0, x = -20 + 40 * t, h = y + side - sag * (1 - (2 * t - 1) * (2 * t - 1));
                    const double ahead = x * std::sin(yaw) + z * std::cos(yaw), depth = ahead * std::cos(pitch) + h * std::sin(pitch);
                    p = { (x * std::cos(yaw) - z * std::sin(yaw)) * wide / depth * 9 / 16, (h * std::cos(pitch) - ahead * std::sin(pitch)) * wide / depth };
                    return depth > 0.1;
                };
                Fill::P a, b, d, e;
                for (int i = 0; i < 16; i++) if (point(i, -0.015, a) && point(i, 0.015, b) && point(i + 1, -0.015, d) && point(i + 1, 0.015, e)) for (int side = 0; side < 2; side++) { f.triangle(a, b, d); f.triangle(d, b, e); }
            }
            gone += !f.drawn();
            most = std::max(most, 100.0 * f.samples / (SMALL[0] * SMALL[1]));
        }
        if (gone) { printf("%d cables of 3 cm, %g m away: left out in %d of 200 views; they fill up to %.0f %% of the picture\n", cables, away, gone, most); bad = 1; }
    }
    if (bad) return 1;
    { Guard g; for (int i = 0; i < 40; i++) g.wire(i % 7); assert(g.run() == std::string(40, '1') && g.said.large == 0 && g.said.other == 0 && g.said.one == 6 && g.said.all == 115 && g.said.pictures == 1); }
    // One that would fill more than the picture goes, and does not count against the others. Counts beyond 32 bits do not wrap round.
    { Guard g; g.wire(3); g.wire(577); g.wire(576); g.wire(5'000'000'000ull); g.wire(~0ull); g.wire(4); assert(g.run() == "101001" && g.said.large == 3 && g.said.one == 576 && g.said.all == 583); }
    // From where all of them would fill it twice each larger one goes; a small one still fits.
    { Guard g; g.wire(500); g.wire(500); g.wire(500); g.wire(100); g.wire(60); g.wire(52); assert(g.run() == "110101" && g.said.large == 2 && g.said.all == 1152); }
    // What a wire is made of is not what it was: that wire goes, and each other one that is made of it.
    {
        std::vector<uint> a{ 1, 2, 3, 4, 5, 6, 7, 8 }, b(1024, 0), c{ 9, 9, 9, 9 }, large(1028, 4);
        Guard g; g.entry(a); g.entry(b); g.entry(c); g.entry(large); g.heap.push_back(Entry{ nullptr, 12, 0 }); g.slots.push_back(4);
        g.look(false);
        g.wire(1, 100, 2); g.wire(1, 101, 2); g.wire(1, 100, 1); g.wire(1); g.wire(1, 103, 2);
        assert(g.run() == "11111" && g.said.other == 0 && g.said.beside == 0);
        for (size_t k : { 0, 3, 100, 1023 }) { b[k] = 1; assert(g.run() == "00111"); b[k] = 0; }
        a[7] = 0; assert(g.run() == "01011"); a[7] = 8;
        c[0] = 8; assert(g.run() == "10111"); c[0] = 9;
        // Swapped rows are something else, too, and so is a change in only one bit of a number.
        std::swap(a[0], a[4]); assert(g.run() == "01011"); std::swap(a[0], a[4]);
        for (int bit = 0; bit < 32; bit++) { c[2] ^= 1u << bit; assert(g.run() == "10111"); c[2] ^= 1u << bit; }
        assert(g.run() == "11111" && g.said.other == 4 * 2 + 2 + 1 + 2 + 32 && g.said.large == 0 && g.said.beside == 0);
        // The same numbers somewhere else are another buffer: the program would still read them, but who knows for how long. Nothing is read where an entry points by then.
        const std::vector<uint> copy = a;
        const Entry was = g.heap[0];
        const uint others = g.said.other;
        g.heap[0].at = copy.data(); assert(g.run() == "01011");
        g.heap[0].at = (const uint *)8; assert(g.run() == "01011");
        g.heap[0] = Entry{ nullptr, 5, 0 }; assert(g.run() == "01011");
        g.heap[0] = was; g.heap[0].bytes = 16; assert(g.run() == "01011");
        g.heap[0] = was; assert(g.said.other == others + 8);
        // Of a larger buffer only the beginning is looked at, and that need not be the wire's. The same with another texture: it is drawn, and counted.
        large[5] = 0; assert(g.run() == "11111" && g.said.beside == 1); large[5] = 4;
        large[1027] = 0; assert(g.run() == "11111" && g.said.beside == 1); large[1027] = 4;
        g.heap[4].view = 13; assert(g.run() == "11111" && g.said.beside == 2);
        g.heap[4].at = a.data(); assert(g.run() == "11110" && g.said.beside == 2);
        g.heap[4] = Entry{ nullptr, 12, 0 };
        // One that is both is counted once, as changed.
        a[0] = 0; g.seen[0] = 9999; const uint before = g.said.other; assert(g.run() == "01011" && g.said.other == before + 2 && g.said.large == 0);
    }
    // With something else at the beginning of a larger buffer a wire is drawn only up to an eighth of what one may fill otherwise.
    {
        std::vector<uint> large(1028, 4);
        Guard g; g.entry(large); g.look(false);
        g.wire(72, 100, 1); g.wire(73, 100, 1); g.wire(500);
        assert(g.run() == "111" && g.said.large == 0 && g.said.beside == 0);
        large[5] = 0; assert(g.run() == "101" && g.said.large == 1 && g.said.other == 0 && g.said.beside == 1);
    }
    // A buffer that does not end with four numbers is looked at to its end, and one of fewer than four at all. Nothing is read behind it (the build of this test would say so).
    {
        std::vector<uint> seven{ 1, 2, 3, 4, 5, 6, 7 }, three{ 0, 0, 0 }, one{ 5 };
        Guard g; g.entry(seven); g.entry(three); g.entry(one);
        g.look(false);
        g.wire(1, 100, 1); g.wire(1, 101, 1); g.wire(1, 102, 1);
        assert(g.run() == "111");
        for (size_t k = 4; k < 7; k++) { seven[k] ^= 1; assert(g.run() == "011"); seven[k] ^= 1; }
        for (size_t k = 0; k < 3; k++) { three[k] = 1; assert(g.run() == "101"); three[k] = 0; }
        one[0] = 6; assert(g.run() == "110"); one[0] = 5;
        assert(g.run() == "111" && g.said.other == 7);
    }
    return 0;
}
CPP
} | xcrun clang++ -std=c++20 -O1 -g -fsanitize=address,undefined -Wall -Werror -Wno-unused-function -x c++ - -o "$parts"
"$parts"

# A wire whose size the graphics chip alone knows is not counted, and has to be drawn as before all this. On an M5 its counts are clamped ahead of several passes at once (WINMAC_METAL4_TBDR_OVERLAP=1), and what
# that search does not reach is not drawn at all. So here is that search as it is, over the words of wires that are counted and one behind them that is not.
{
    cat <<'C'
#include <assert.h>
#include <stdatomic.h>
#include <stdint.h>
#include <string.h>
typedef unsigned long long u64;
enum {
C
    sed -n '/^    K_DISPATCH = 1,/,/^};/p' tools/macos/metal-bridge.sh
    grep '^enum { WIRE_COUNT, ' tools/metal/bridge/wire-overlay.h
    sed -n '/^struct clamp_job {/,/^};/p' tools/macos/metal-bridge.sh
    cat <<'C'
static uint8_t memory[4096];
static struct { void *contents; } scratch = { memory };
static struct { u64 words; } order, *const a = &order;
static u64 w[1024], clamped_at[4];
static int clamps;
static int m4_hoist_rects_on(void) { return 0; }
static int va_vorbei(const u64 *words, u64 from, u64 to) { return 0; }
static void m4_hoist_diag_note(uint16_t what, uint32_t tag, u64 jobs, u64 passes, int next, int split) { }
static u64 m4_bmeta_lookup(u64 handle, u64 *bytes) { return handle; }
static uint32_t dt_kind(const u64 *c) { return (uint32_t)c[0]; }
#define GL_PROGRAM(p) .vertices = (uint32_t)(p)
#define M4_COMPUTE
#define M4_C_BARRIER(stage)
#define M4_RESET_COMPUTE_CACHE()
#define MTLStageDispatch 1
#define dispatch_clamp_batch_m4(...) clamps++
static void search(int tbdr_ov)
{
    const int clamp_hoist = 0, clamp_hoist_diag = 1, ind_limit = 1, m4_alias = 0;
    const u64 at = 0, len = 53, indirect = 4, indirect_seen = 0;
    u64 clamp_scan_hi = 0, scratch_used = 16;
    int va_c = 0, va_b = 0, va_vor = 0, va_nb = 0, prof_slot = -1;
    uint32_t prof_c_ops = 0, prof_c_other = 0, m4_c_dirty = 0, m4_c_used = 0;
    _Atomic u64 m4_clamp_hoisted = 0;
C
    sed -n '/^ *if (at >= clamp_scan_hi) {$/,/^ *if (rect_scratch && rect_offs) {$/p' tools/macos/metal-bridge.sh | sed '$d'
    cat <<'C'
}
static u64 *put(u64 kind, int operands) { u64 *const o = w + a->words; *o = kind | (u64)(operands + 1) << 16; a->words += operands + 1; return o + 1; }
static void indirect_mesh(void) { u64 *const o = put(K_INDIRECT, 16); o[0] = 3; o[1] = 7; o[4] = 1; }
static void wire(u64 what) { put(K_RENDER_PIPELINE, 2); put(K_ARGS, 5); put(K_RASTER, 7); put(K_VIEWPORTS, 4); put(K_WIRE_GUARD, what == WIRE_COUNT ? 2 : 6)[0] = what; if (what == WIRE_COUNT) put(K_DRAW_MESH, 6); }
static void begin(void) { memset(w, 0, sizeof w); memset(clamped_at, 0, sizeof clamped_at); a->words = 0; put(K_PASS, 52); }
int main(void)
{
    for (int m5 = 0; m5 < 2; m5++) for (u64 what = WIRE_COUNT; what <= WIRE_DRAW; what += WIRE_DRAW - WIRE_COUNT) {
        begin(); indirect_mesh(); wire(what); wire(what); indirect_mesh(); wire(what); indirect_mesh(); put(K_END_PASS, 0);
        search(m5);
        for (int i = 0; i < 3; i++) assert(clamped_at[i]);                              // each of the three has its counts, wherever it stands among the wires
        assert(!clamped_at[3] && clamped_at[0] < clamped_at[1] && clamped_at[1] < clamped_at[2]);
    }
    // What the guard computes outside of a pass is work of its own, and the search ends there: what comes behind is looked at when its pass begins.
    for (u64 what = WIRE_DECIDE; what <= WIRE_LOOK; what += WIRE_LOOK - WIRE_DECIDE) {
        begin(); indirect_mesh(); put(K_END_PASS, 0); put(K_WIRE_GUARD, 6)[0] = what; put(K_PASS, 52); indirect_mesh(); put(K_END_PASS, 0);
        search(1);
        assert(clamped_at[0] && !clamped_at[1]);
    }
    assert(clamps == 6);
    return 0;
}
C
} > "$programs"
xcrun clang -O1 -g -fsanitize=address,undefined -Wall -Wno-unused-function -Wno-unused-but-set-variable -Wno-unused-variable -x c "$programs" -o "$parts"
"$parts"
echo "wire guard tests passed"
