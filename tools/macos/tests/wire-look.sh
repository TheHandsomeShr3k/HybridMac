#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# How a wire that is drawn again looks (WINMAC_WIRE_OVERLAY, tools/metal/bridge/wire-overlay.h). The bridge's own pixel program without a graphics chip, run as C++: what it leaves of a wire that something
# hides in part, beside the part that is really free.
set -eu
cd "$(dirname "$0")/../../.."
program=$(mktemp "${TMPDIR:-/tmp}/winmac-wire-look.XXXXXX")
text=$(mktemp "${TMPDIR:-/tmp}/winmac-wire-look.XXXXXX")
trap 'rm -f "$program" "$text"' EXIT

{
    cat <<'OBJC'
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
typedef unsigned long long u64;
static id<MTLDevice> device;
#include "tools/metal/bridge/wire-overlay.h"
int main(int argc, char **argv)
{
    FILE *f = fopen(argv[1], "w");
    fputs(WIRE_OVERLAY_SOURCE, f);
    return fclose(f);
}
OBJC
} | xcrun clang -O1 -fobjc-arc -Wall -Werror -Wno-unused-function -Wno-unused-variable -I. -x objective-c - -o "$program" -framework Metal -framework Foundation
"$program" "$text"

{
    cat <<'CPP'
#include <algorithm>
#include <cassert>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <functional>
#include <random>
#include <vector>
typedef uint32_t uint;
typedef float half;
struct float2 { float x, y; float2() = default; float2(float v) : x(v), y(v) {} float2(float a, float b) : x(a), y(b) {} };
struct int2 { int x, y; int2(int v) : x(v), y(v) {} int2(int a, int b) : x(a), y(b) {} int2(float2 v) : x(int(v.x)), y(int(v.y)) {} };
struct uint2 { uint x, y; uint2(int2 v) : x(uint(v.x)), y(uint(v.y)) {} };
struct float4 { union { struct { float x, y, z, w; }; float2 xy; }; float4() : x(0), y(0), z(0), w(0) {} };
struct half4 { half r, g, b, a; half4(half v) : r(v), g(v), b(v), a(v) {} half4(half r, half g, half b, half a) : r(r), g(g), b(b), a(a) {} };
static float2 operator+(float2 a, float2 b) { return { a.x + b.x, a.y + b.y }; }
static float2 operator-(float2 a, float2 b) { return { a.x - b.x, a.y - b.y }; }
static float2 operator*(float2 a, float2 b) { return { a.x * b.x, a.y * b.y }; }
static float2 operator/(float2 a, float2 b) { return { a.x / b.x, a.y / b.y }; }
static int2 operator+(int2 a, int2 b) { return { a.x + b.x, a.y + b.y }; }
static float2 floor(float2 v) { return { std::floor(v.x), std::floor(v.y) }; }
static int2 clamp(int2 v, int2 lo, int2 hi) { return { std::clamp(v.x, lo.x, hi.x), std::clamp(v.y, lo.y, hi.y) }; }
static float saturate(float v) { return std::clamp(v, 0.0f, 1.0f); }
namespace access { enum { read }; }
template<class T, int A> struct depth2d {
    int w = 0, h = 0; std::vector<float> at;
    uint get_width() const { return uint(w); }
    uint get_height() const { return uint(h); }
    float read(uint2 p) const { assert(int(p.x) < w && int(p.y) < h); return at[size_t(p.y) * size_t(w) + p.x]; }
};
// What a pixel with several samples has: where they are, and how the depth of the triangle that is drawn goes on beside it.
static std::vector<float2> places{ { 0.5f, 0.5f } };
static float2 slopes{ 0, 0 };
static uint get_num_samples() { return uint(places.size()); }
static float2 get_sample_position(uint i) { return places.at(i); }
static float dfdx(float) { return slopes.x; }
static float dfdy(float) { return slopes.y; }
static uint popcount(uint v) { return uint(__builtin_popcount(v)); }
using std::max;
static bool gone;
static void discard_fragment() { gone = true; }
#define fragment static
#define constant const
CPP
    sed -e '/^#include/d' -e '/^using namespace metal/d' -e 's/ \[\[[a-z_]*([0-9]*)\]\]//g' -e 's/ \[\[[a-z_]*\]\]//g' -e 's/\([0-9]\)h\([,)]\)/\1f\2/g' "$text"
    cat <<'CPP'
enum { W = 24, H = 16 };
// One pixel of the output at (x, y) with a wire at the distance `far` (1: as far as the wire itself was drawn into the depth), in front of what `at` says of each pixel of the render size.
struct Look {
    WireArgs a{}; bool rev;
    Look(bool rev, uint more, float2 scale) : rev(rev) {
        a.depth.w = W; a.depth.h = H; a.depth.at.assign(W * H, rev ? 0.0f : 1.0f);
        a.scale = scale; a.offset = { 0, 0 }; a.k = rev ? 1.01f : 0.0002f; a.near_z = 0.1f; a.fade = 0; a.weight = 0.25f; a.flags = (rev ? 1u : 0u) | more;
    }
    void put(int x, int y, bool near) { a.depth.at[size_t(y * W + x)] = near == rev ? 0.5f : 0.001f; }
    float operator()(float x, float y) {
        WireIn in; in.pos.x = x; in.pos.y = y; in.pos.z = 0.1f;
        gone = false;
        const half4 c = winmac_wire_overlay(in, a);
        assert(gone || (c.r > 0 && c.a == 0.1f && c.g == 0 && c.b == 0));
        return gone ? 0 : c.r;
    }
};
int main()
{
    // Nothing hides it, or all does: as it always was, to the last bit. (22.5, 14.5) lies on the border of the picture.
    for (bool rev : { true, false }) for (uint more : { 0u, 2u, 4u }) for (float x : { 10.5f, 11.5f, 22.5f, 47.5f }) {
        Look l(rev, more, { 0.5f, 0.5f });
        assert(l(x, 14.5f) == 0.25f);
        for (int i = 0; i < W * H; i++) l.put(i % W, i / W, false);
        assert(l(x, 14.5f) == 0.25f);
        for (int i = 0; i < W * H; i++) l.put(i % W, i / W, true);
        assert(l(x, 14.5f) == 0);
    }
    // One of the four is near. As before that hides all of the pixel, else as much as it has of it. At (10.5, 14.5) these are (4, 6) to (5, 7), and (5, 7) has 9 of 16 parts.
    for (bool rev : { true, false }) for (int k = 0; k < 4; k++) {
        static const float part[4] = { 1 / 16.0f, 3 / 16.0f, 3 / 16.0f, 9 / 16.0f };
        Look now(rev, 0, { 0.5f, 0.5f }), before(rev, 2, { 0.5f, 0.5f }), whole(rev, 4, { 0.5f, 0.5f });
        for (Look *l : { &now, &before, &whole }) l->put(4 + (k & 1), 6 + (k >> 1), true);
        const float free = saturate((1 - part[k]) * 1.5f - 0.25f);
        assert(std::fabs(now(10.5f, 14.5f) - 0.25f * free) < 1e-6f && before(10.5f, 14.5f) == 0);
        // With the depth for made pictures a pixel is the wire's when it has half of it, or it is not in there at all.
        assert(whole(10.5f, 14.5f) == (free < 0.5f ? 0 : now(10.5f, 14.5f)));
    }
    // Several samples a pixel (WINMAC_WIRE_AA). With one in the middle it is the same program. With more it looks where the wire is, and gets the depth that the wire has there: its middle may be
    // beside it, and be nearer or farther than all of it.
    {
        static const float sixteenths[8][2] = { { 9, 5 }, { 7, 11 }, { 13, 9 }, { 5, 3 }, { 3, 13 }, { 1, 7 }, { 11, 15 }, { 15, 1 } };
        Look l(true, 0, { 0.5f, 0.5f });
        l.put(5, 7, true);
        WireIn in; in.pos.x = 10.5f; in.pos.y = 14.5f; in.pos.z = 0.1f;
        assert(winmac_wire_samples(in, 1, l.a).r == l(10.5f, 14.5f));
        places.clear();
        for (auto &s : sixteenths) places.push_back({ s[0] / 16, s[1] / 16 });
        for (uint on = 1; on < 256; on++) for (float2 slope : { float2{ 0, 0 }, float2{ 0.3f, -0.2f }, float2{ -4, 5 } }) {
            float2 at{ 0, 0 };
            for (uint i = 0; i < 8; i++) if (on >> i & 1) at = at + places[i];
            at = at / float2(float(popcount(on))) - float2(0.5f);
            slopes = slope;
            const float deep = 0.1f;                                                                // the wire's own, where it is met
            in.pos.z = deep - slope.x * at.x - slope.y * at.y;
            gone = false;
            const half4 c = winmac_wire_samples(in, on, l.a);
            slopes = { 0, 0 };
            assert(std::fabs((gone ? 0 : c.r) - l(10.5f + at.x, 14.5f + at.y)) < 1e-5f);
            assert(std::fabs(c.a - deep) < 1e-5f);
        }
        places = { { 0.5f, 0.5f } };
    }
    // It fades with the distance as before.
    { Look l(true, 0, { 0.5f, 0.5f }); l.a.fade = 1.25f; assert(std::fabs(l(10.5f, 14.5f) - 0.25f * 0.4f) < 1e-6f); }
    // House edges in all directions, no further from the pixel than two others, at a third, half and two thirds of the output: how far that is from the part of the pixel that is free.
    std::minstd_rand r(4);
    std::uniform_real_distribution<float> u(0, 1);
    for (const float scale : { 1 / 3.0f, 0.5f, 2 / 3.0f }) {
        double now = 0, before = 0, left = 0, n = 0, hidden = 0;
        for (int t = 0; t < 4000; t++) {
            const float a = u(r) * 6.2831853f, c = std::cos(a), s = std::sin(a), px = std::floor(8 + 4 * u(r)) + 0.5f, py = std::floor(8 + 4 * u(r)) + 0.5f, d = (u(r) * 4 - 2) + px * c + py * s;
            Look l(true, 0, { scale, scale });
            l.a.weight = 1; l.a.offset = { (u(r) - 0.5f) / scale, (u(r) - 0.5f) / scale };                 // the jitter
            for (int i = 0; i < W * H; i++) { const float x = (float(i % W) + 0.5f) / scale + l.a.offset.x, y = (float(i / W) + 0.5f) / scale + l.a.offset.y; l.put(i % W, i / W, x * c + y * s < d); }
            double free = 0;
            for (int i = 0; i < 256; i++) free += (px - 0.5f + (float(i % 16) + 0.5f) / 16) * c + (py - 0.5f + (float(i / 16) + 0.5f) / 16) * s >= d;
            free /= 256;
            const double is = l(px, py);
            l.a.flags |= 2;
            const double was = l(px, py);
            now += (is - free) * (is - free); before += (was - free) * (was - free); n++;
            if (free == 0) left += is, hidden++;
        }
        printf("render size %.2f of the output: wrong by %.3f, before %.3f; on what is hidden stays %.1f %%\n", scale, std::sqrt(now / n), std::sqrt(before / n), 100 * left / hidden);
        assert(std::sqrt(now / n) < 0.5 * std::sqrt(before / n) && left / hidden < 0.12);
    }
    return 0;
}
CPP
} | xcrun clang++ -std=c++20 -O1 -g -fsanitize=address,undefined -Wall -Werror -Wno-unused-function -Wno-gnu-anonymous-struct -Wno-nested-anon-types -x c++ - -o "$program"
"$program"
echo "wire look tests passed"
