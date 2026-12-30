#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Without ray tracing the light in the shade is estimated, and with it how much of the sky each place sees (WINMAC_AMBIENT=estimate, WINMAC_AMBIENT_OPEN). The picture
# is looked at in 576 blocks for that, each with one depth. In a tree that is now a leaf close by, now the sky behind it, and a block the size of a wall shut off most of
# the sky for one picture. Here ambient_gather, the program of the bridge that adds them up, runs as C++ on made-up blocks. No graphics chip is asked for anything.
set -eu
cd "$(dirname "$0")/../../.."
check=$(mktemp "${TMPDIR:-/tmp}/winmac-ambient-leaf.XXXXXX")
text=$(mktemp "${TMPDIR:-/tmp}/winmac-ambient-leaf.XXXXXX")
trap 'rm -f "$check" "$text"' EXIT
{
    awk '/^static const char \*AMBIENT_SOURCE =$/ { on = 1 } on { print } on && /";$/ { exit }' tools/macos/metal-bridge.sh
    cat <<'C'
#include <stdio.h>
int main(void) { return fputs(AMBIENT_SOURCE, stdout) < 0; }
C
} | clang -std=c11 -Wall -Werror -x c -o "$check" -
"$check" > "$text"
grep -q '^kernel void ambient_gather(' "$text"

# As much of Metal's language as the program uses, for the processor.
{
    cat <<'CXX'
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <vector>
typedef uint32_t uint;
#define constant const
#define device
#define kernel static
#define AMBIENT_RECIP 0
#define AMBIENT_UNROLL 0
#define must(x) do { if (!(x)) { fprintf(stderr, "ambient-leaf.sh: line %d: %s\n", __LINE__, #x); exit(1); } } while (0)
struct uint2 { uint x, y; uint2(uint a, uint b) : x(a), y(b) {} template <class T> explicit uint2(T v) : x((uint)v.x), y((uint)v.y) {} };
struct float2 { float x, y; float2(float a, float b) : x(a), y(b) {} explicit float2(float a) : x(a), y(a) {} explicit float2(uint2 v) : x((float)v.x), y((float)v.y) {} explicit float2(struct int2 v); };
struct int2 { int x, y; int2(int a, int b) : x(a), y(b) {} explicit int2(float2 v) : x((int)v.x), y((int)v.y) {} };
inline float2::float2(int2 v) : x((float)v.x), y((float)v.y) {}
struct float3 { float x, y, z; float3() = default; float3(float a, float b, float c) : x(a), y(b), z(c) {} explicit float3(float a) : x(a), y(a), z(a) {} };
struct Three { float a[3]; operator float3() const { return float3(a[0], a[1], a[2]); } };
struct float4 { union { struct { float x, y, z, w; }; Three xyz; }; float4() : x(0), y(0), z(0), w(0) {} float4(float a, float b, float c, float d) : x(a), y(b), z(c), w(d) {} float4(float3 v, float d) : x(v.x), y(v.y), z(v.z), w(d) {} };
#define EACH2(o) static float2 operator o(float2 a, float2 b) { return float2(a.x o b.x, a.y o b.y); } static float2 operator o(float2 a, float b) { return float2(a.x o b, a.y o b); }
#define EACH3(o) static float3 operator o(float3 a, float3 b) { return float3(a.x o b.x, a.y o b.y, a.z o b.z); } static float3 operator o(float3 a, float b) { return float3(a.x o b, a.y o b, a.z o b); } static float3 operator o(float a, float3 b) { return float3(a o b.x, a o b.y, a o b.z); }
EACH2(+) EACH2(-) EACH2(*) EACH2(/) EACH3(+) EACH3(-) EACH3(*) EACH3(/)
static float3 &operator+=(float3 &a, float3 b) { return a = a + b; }
static float3 &operator/=(float3 &a, float b) { return a = a / b; }
static int2 operator-(int2 a, int b) { return int2(a.x - b, a.y - b); }
static float min(float a, float b) { return a < b ? a : b; }
static float max(float a, float b) { return a > b ? a : b; }
static int within(int v, int a, int b) { return v < a ? a : v > b ? b : v; }
static int2 clamp(int2 v, int2 a, int2 b) { return int2(within(v.x, a.x, b.x), within(v.y, a.y, b.y)); }
static float dot(float3 a, float3 b) { return a.x * b.x + a.y * b.y + a.z * b.z; }
namespace access { enum { read }; }
template <class T, int A> struct texture2d { float far; float4 read(uint2) const { return float4(far, 0, 0, 0); } };
CXX
    # The text up to the first program that is left out, and the one that is looked at.
    awk '/^static inline float3 unpack9995/ { on = 0; off = 1 } BEGIN { on = 1 } /^kernel void/ { on = /ambient_gather\(/ } on { print }' "$text" |
        sed -e '/^#include <metal_stdlib>$/d' -e '/^using namespace metal;$/d' -e 's/\[\[[a-z_]*([0-9])\]\]//g; s/\[\[[a-z_]*\]\]//g'
    cat <<'CXX'
static std::vector<float4> cells(COLUMN_AT + 3 * BX), points(PX * PY * 7 / 2);
static AmbientSet s;
static const uint X = PX / 2, Y = PY / 2;
static float3 here() { return seen({ s.near_z / 10 }, int2((float2(uint2(X, Y)) + 0.5f) * float2(float(s.width), float(s.height)) / float2(float(PX), float(PY))), float2(float(s.width), float(s.height)), s.near_z, s.tan_y); }
// How much of the sky is shut off for a place ten metres away, as the bridge works it out.
static float shut() { ambient_gather(cells.data(), points.data(), s, { s.near_z / 10 }, uint2(X, Y)); return ((float2 *)points.data() + SHUT_AT + Y * PX + X)->x; }
// The same after a book, with nothing held back: the part of the sky each piece hides, weighted as light falls on a floor.
static float book() { const float3 q = here(); const float soft = 0.01f + 0.0004f * q.z * q.z; float all = 0;
    for (uint i = 0; i < BLOCKS; i++) { const float3 d = cells[BLOCK_AT + 2 * i].xyz - q, n = cells[BLOCK_AT + 2 * i + 1].xyz; const float dd = dot(d, d) + soft; all += max(d.y, 0) * max(-dot(d, n), 0) / (dd * dd); } return all; }
static void clear() { for (uint i = 0; i < BLOCKS; i++) cells[BLOCK_AT + 2 * i] = cells[BLOCK_AT + 2 * i + 1] = float4(0, 0, 0, 0); }
// Block i: where it is seen from the place, which way it faces, and how many square metres it is taken for.
static void put(uint i, float3 from, float3 face, float metres) { cells[BLOCK_AT + 2 * i] = float4(here() + from, 0); cells[BLOCK_AT + 2 * i + 1] = float4(face * (metres / 3.1415927f), 0); }
int main()
{
    s.width = 1280; s.height = 720; s.near_z = 0.1f; s.tan_y = 0.5f; s.open = 0.55f; s.wide = s.deep = 1;
    for (uint i = 0; i < CELLS; i++) { cells[i] = float4(1, 1, 1, 1); cells[CELLS + 1 + i] = float4(0, 0, 10, 100); }
    cells[OPEN_AT] = float4(1, 0, 0, 0); cells[UP_AT] = float4(0, 1, 0, 0); cells[SKY_AT] = float4(2, 2, 2, 0); cells[FLOOR_AT] = float4(1, 1, 1, 0);
    clear();
    must(shut() == 0);
    // A leaf half a metre above the place. Its block covers a quarter of a square metre there: a wall of that size would hide a good part of the sky.
    put(100, float3(0, 0.5f, 0), float3(0, -1, 0), 0.25f);
    must(book() > 0.2f && shut() <= 0.0501f && shut() > 0.0499f);
    // The next picture sees the sky through the same block. Nothing jumps by more than a twentieth, however near the leaf was and whatever way it faced.
    srand(1);
    for (int k = 0; k < 2000; k++) {
        const float a = rand() % 628 / 100.0f, r = 0.02f + rand() % 300 / 100.0f, h = 0.02f + rand() % 300 / 100.0f;
        const float3 d(r * cosf(a), h, r * sinf(a)), n = d * (-1 / sqrtf(dot(d, d)));
        clear(); put(k % BLOCKS, d, n, 0.01f + rand() % 400 / 100.0f);
        const float with = shut();
        must(with >= 0 && with <= 0.0501f && with <= book() + 1e-6f && (book() > 0.05f || fabsf(with - book()) < 1e-6f));
    }
    // What is made of many blocks still shuts off what it did: a ceiling of 12 by 12 metres three metres up, and the front of a house four metres away.
    clear();
    for (uint i = 0; i < BLOCKS; i++) put(i, float3((i % 24 + 0.5f) / 2 - 6, 3, (i / 24 + 0.5f) / 2 - 6), float3(0, -1, 0), 0.25f);
    must(book() > 0.75f && fabsf(shut() - book()) < 1e-4f);
    clear();
    for (uint i = 0; i < BLOCKS; i++) put(i, float3((i % 32 + 0.5f) - 16, (i / 32 + 0.5f), 4), float3(0, 0, -1), 1);
    must(book() > 0.25f && fabsf(shut() - book()) < 1e-4f);
    // A tree right above the place: forty leaves, any of them there in one picture and gone in the next. It is dark under it, and from picture to picture nearly as dark.
    float least = 2, most = 0;
    for (int k = 0; k < 200; k++) {
        clear();
        for (uint i = 0; i < 40; i++) if (rand() % 2) put(i, float3((rand() % 200 - 100) / 100.0f, 0.4f + rand() % 200 / 100.0f, (rand() % 200 - 100) / 100.0f), float3(0, -1, 0), 0.3f);
        least = min(least, shut()); most = max(most, shut());
    }
    must(least > 0.2f && most <= 1);
    puts("Light under leaves: checks passed");
}
CXX
} | clang++ -std=c++20 -O1 -fsanitize=undefined -fno-sanitize-recover=undefined -Wall -Wno-unused-function -Wno-unused-const-variable -Wno-unknown-pragmas -Wno-nested-anon-types -Wno-gnu-anonymous-struct -x c++ -o "$check" -
"$check"
