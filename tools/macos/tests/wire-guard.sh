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
for line in 'case K_WIRE_GUARD: {' 'k == K_WIRE_GUARD && w\[i + 1\] == WIRE_DECIDE' 'wire_guard_begins()' 'wire_guard_parts(o + 1, len - 2, &parts)'; do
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
    // The words of what_wires_may_cost_goes_to_the_library (crates/winmac-gpu/src/metal/stream.rs), without the first two.
    u64 w[] = {
        2 | 2ull << 32, 3 | 576ull << 32, 1152 | 576ull << 32, 0,
        7 | 1ull << 32, 2, 0, 2,
        600 | 2ull << 32, 0xfffffffbull << 32, 9 | 2ull << 32, 1,
        0x1000, 8, 1 | 2ull << 32, 3 | 4ull << 32,
        0x2000, 4, 5 | 6ull << 32, 7 | 8ull << 32,
        1ull << 32, 1,
    };
    enum { N = sizeof w / sizeof *w };
    struct wire_parts p;
    assert(wire_guard_parts(w, N, &p));
    assert(p.ask.wires == 2 && p.ask.pieces == 2 && p.ask.refs == 3 && p.ask.one == 576 && p.ask.all == 1152 && p.ask.picture == 576);
    assert(p.one[0].asked[0] == 7 && p.one[0].asked[1] == 1 && p.one[0].asked[2] == 2 && p.one[0].ref == 0 && p.one[0].refs == 2);
    assert(p.one[1].asked[0] == 600 && p.one[1].asked[1] == 2 && (int)p.one[1].asked[3] == -5 && p.one[1].asked[4] == 9 && p.one[1].ref == 2 && p.one[1].refs == 1);
    assert(p.piece[0].at == 0x1000 && p.piece[0].words == 8 && p.piece[0].is[3] == 4 && p.piece[1].at == 0x2000 && p.piece[1].is[0] == 5);
    assert(p.ref[0] == 0 && p.ref[1] == 1 && p.ref[2] == 1);
    // Words that are not as they must be are not taken: the programs would read past what they are given.
    assert(!wire_guard_parts(w, N - 1, &p) && !wire_guard_parts(w, N + 1, &p) && !wire_guard_parts(w, 3, &p));
#define BAD(at, value) do { const u64 was = w[at]; w[at] = value; assert(!wire_guard_parts(w, N, &p)); w[at] = was; } while (0)
    BAD(0, 0 | 2ull << 32); BAD(0, (WIRES_MOST + 1ull) | 2ull << 32); BAD(0, 2 | (WIRES_MOST + 1ull) << 32); BAD(1, ~0ull);
    BAD(7, 4); BAD(10, 9 | 3ull << 32); BAD(10, 9 | 4ull << 32); BAD(21, 2); BAD(20, 2);
    assert(wire_guard_parts(w, N, &p));

    // The line for the log: at once when something is left out, then each time it has doubled, else after 600, 1200, 2400 pictures.
    struct wire_said s;
#define LINE(...) (line[0] = 0, s = (struct wire_said){ __VA_ARGS__ }, wire_guard_tell(&s, 576), line[0] != 0)
    assert(!LINE(0, 0, 11, 30, 1) && !LINE(0, 0, 11, 30, 599) && LINE(0, 0, 11, 30, 600));
    assert(strstr(line, "in 600 pictures 0 were left out") && strstr(line, "filled 1.9 %") && strstr(line, "at most 5.2 %"));
    assert(!LINE(0, 0, 11, 30, 601) && !LINE(0, 0, 11, 30, 1199) && LINE(0, 0, 11, 30, 1200));
    assert(LINE(1, 0, 11, 30, 1201) && strstr(line, " 1 were left out because") && !LINE(1, 0, 11, 30, 1202) && LINE(1, 1, 11, 30, 1203) && strstr(line, ", and 1 because"));
    assert(!LINE(1, 2, 11, 30, 1204) && LINE(2, 2, 11, 30, 1205));
    // The places in the buffer of three pictures: the numbers told and the pieces' words of one do not touch those of another.
    wire_turn = 2;
    assert(wire_told_at(WIRES_MOST - 1) + 20 <= 2ull * WIRE_GUARD_BYTES + WIRE_SAME_AT && wire_told_at(0) + WIRE_GUARD_BYTES == (u64)WIRE_TURNS * WIRE_GUARD_BYTES);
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
    std::vector<One> ones; std::vector<Piece> pieces; std::vector<uint> refs; std::vector<gpu_ulong> seen; std::vector<uint> same, told;
    Said said{};
    Guard() { ask.one = 576; ask.all = 1152; ask.picture = 576; }
    void wire(gpu_ulong samples, std::vector<uint> its = {}) {
        One w{ { 10u + uint(ones.size()), 1, 1, 7, 9 }, uint(refs.size()), uint(its.size()), 0 };
        ones.push_back(w); seen.push_back(samples); refs.insert(refs.end(), its.begin(), its.end());
    }
    static uint4 sum(const std::vector<uint> &m) { uint4 s(1, 2, 3, 4); for (size_t k = 0; k + 4 <= m.size(); k += 4) s = (s ^ uint4(m[k], m[k + 1], m[k + 2], m[k + 3])) * 0x9E3779B1u; return s; }
    void piece(const std::vector<uint> &m) { pieces.push_back(Piece{ m.data(), uint(m.size()), 0, sum(m) }); }
    // Which wires are drawn, as text.
    std::string run() {
        ask.wires = uint(ones.size()); ask.pieces = uint(pieces.size()); ask.refs = uint(refs.size());
        same.assign(pieces.size() + 32, 9); told.assign(5 * ones.size() + 5, 99);
        for (uint i = 0; i < pieces.size() + 31; i++) wire_pieces(ask, pieces.data(), same.data(), i);
        for (size_t i = pieces.size(); i < same.size(); i++) assert(same[i] == 9);           // the group is wider than the pieces are many
        wire_decide(ask, ones.data(), refs.data(), same.data(), seen.data(), told.data(), said);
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
        std::vector<uint> a{ 1, 2, 3, 4, 5, 6, 7, 8 }, b(256, 0), c{ 9, 9, 9, 9 };
        Guard g; g.piece(a); g.piece(b); g.piece(c);
        g.wire(1, { 0, 1 }); g.wire(1, { 1, 2 }); g.wire(1, { 0 }); g.wire(1);
        assert(g.run() == "1111" && g.said.other == 0);
        for (size_t k : { 0, 3, 100, 255 }) { b[k] = 1; assert(g.run() == "0011"); b[k] = 0; }
        a[7] = 0; assert(g.run() == "0101"); a[7] = 8;
        c[0] = 8; assert(g.run() == "1011"); c[0] = 9;
        // Swapped rows are something else, too, and so is a change in only one bit of a number.
        std::swap(a[0], a[4]); assert(g.run() == "0101"); std::swap(a[0], a[4]);
        for (int bit = 0; bit < 32; bit++) { c[2] ^= 1u << bit; assert(g.run() == "1011"); c[2] ^= 1u << bit; }
        assert(g.run() == "1111" && g.said.other == 4 * 2 + 2 + 1 + 2 + 32 && g.said.large == 0);
        // One that is both is counted once, as changed.
        a[0] = 0; g.seen[0] = 9999; const uint was = g.said.other; assert(g.run() == "0101" && g.said.other == was + 2 && g.said.large == 0);
    }
    return 0;
}
CPP
} | xcrun clang++ -std=c++20 -O1 -g -fsanitize=address,undefined -Wall -Werror -Wno-unused-function -x c++ - -o "$parts"
"$parts"
echo "wire guard tests passed"
