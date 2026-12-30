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
#include <cstdint>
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
int main()
{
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
    return 0;
}
CPP
} | xcrun clang++ -std=c++20 -O1 -g -fsanitize=address,undefined -Wall -Werror -Wno-unused-function -x c++ - -o "$parts"
"$parts"
echo "wire guard tests passed"
