#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# The marks of a made picture (tools/metal/bridge/fg-marks.h) are found all over the interface's plane, in 16:9 and in every other shape the picture can have, and
# one that moves is known again. The steps that look for them run here on the processor, and what sets them up runs against stand-ins: nothing is done on the
# graphics chip. The same for the search (WINMAC_METALFX_FG_MARKS=2), with made-up hints: where each of their pixels stands on the made picture, and that what stands in the title stands there too.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
bridge="${1:-$root/tools/metal/bridge}"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-marks.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT

# The program as the bridge puts it together.
{
    printf '%s\n' '#import <Foundation/Foundation.h>' '#include <stdio.h>' 'int main(void) { fputs((' '#define FG_MARKS_LINES' '#include "fg-marks.h"' ').UTF8String, stdout); }'
} > "$tmp/lines.m"
/usr/bin/clang -fobjc-arc -I"$bridge" -framework Foundation "$tmp/lines.m" -o "$tmp/lines"
"$tmp/lines" > "$tmp/marks.metal"

# Metal takes it, with what the bridge has in front of it.
if xcrun --find metal > /dev/null 2>&1; then
    {
        printf '%s\n' '#include <metal_stdlib>' 'using namespace metal;' 'struct V { float4 position [[position]]; float2 uv; };' 'float4 overlay_sum(texture2d<float> plane, float2 uv);' \
            'float4 overlay_sum(texture2d<float> plane, float2 uv) { constexpr sampler s(filter::linear); return plane.sample(s, uv); }'
        cat "$tmp/marks.metal"
        echo 'static_assert(sizeof(MkMark) == 216 && sizeof(MkMarks) == 8 + 64 * 216 && sizeof(MkGoing) == 16 + 64 * 28 && sizeof(MkAsk) == 48, "the lengths of the buffers in marks_find");'
    } > "$tmp/whole.metal"
    xcrun metal -Wno-unused-variable -c "$tmp/whole.metal" -o "$tmp/whole.air" 2> "$tmp/said" || { cat "$tmp/said" >&2; exit 1; }
    # And with what draws them where the title has its displays in the picture itself, which is behind the bridge's drawing of a made picture.
    {
        printf '%s\n' '#import <Foundation/Foundation.h>' '#include <stdio.h>' 'int main(void) { fputs((@"#include <metal_stdlib>\nusing namespace metal;\n"' '#include "fg-guard.h"' \
            '@"float4 overlay_sum(texture2d<float> plane, float2 uv) { constexpr sampler s(filter::linear); return plane.sample(s, uv); }\n"' \
            '#define FG_MARKS_LINES' '#define FG_MARKS_INSIDE' '#include "fg-marks.h"' ').UTF8String, stdout); }'
    } > "$tmp/inside.m"
    /usr/bin/clang -fobjc-arc -I"$bridge" -framework Foundation "$tmp/inside.m" -o "$tmp/inside"
    "$tmp/inside" > "$tmp/inside.metal"
    xcrun metal -Wno-unused-variable -c "$tmp/inside.metal" -o "$tmp/inside.air" 2> "$tmp/said" || { cat "$tmp/said" >&2; exit 1; }
fi

# What its steps need of Metal, as C++.
cat > "$tmp/metal.h" <<'CPP'
#include <algorithm>
#include <cassert>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <functional>
#include <vector>
#define kernel
#define device
#define constant const
#define threadgroup
#define thread
typedef uint32_t uint;
typedef uint8_t uchar;
typedef uint16_t ushort;
typedef float half;
typedef unsigned long long ulong64;
#define ulong ulong64
typedef uint32_t atomic_uint;
enum { memory_order_relaxed };
enum class mem_flags { mem_threadgroup };
static void threadgroup_barrier(mem_flags) {}               // a group is one thread here
struct float2 { float x, y; float2() {} float2(float a) : x(a), y(a) {} float2(float a, float b) : x(a), y(b) {} template <class T> explicit float2(T v) : x(float(v.x)), y(float(v.y)) {} };
static float2 operator+(float2 a, float2 b) { return float2(a.x + b.x, a.y + b.y); }
static float2 operator-(float2 a, float2 b) { return float2(a.x - b.x, a.y - b.y); }
static float2 operator*(float2 a, float2 b) { return float2(a.x * b.x, a.y * b.y); }
static float2 operator/(float2 a, float2 b) { return float2(a.x / b.x, a.y / b.y); }
static float2 ceil(float2 a) { return float2(std::ceil(a.x), std::ceil(a.y)); }
static float2 floor(float2 a) { return float2(std::floor(a.x), std::floor(a.y)); }
static float2 clamp(float2 v, float2 a, float2 b) { return float2(std::min(std::max(v.x, a.x), b.x), std::min(std::max(v.y, a.y), b.y)); }
static float length(float2 a) { return std::sqrt(a.x * a.x + a.y * a.y); }
struct float3 { float x, y, z; float3() {} float3(float a) : x(a), y(a), z(a) {} float3(float a, float b, float c) : x(a), y(b), z(c) {} };
static float3 operator+(float3 a, float3 b) { return float3(a.x + b.x, a.y + b.y, a.z + b.z); }
static float3 operator*(float3 a, float b) { return float3(a.x * b, a.y * b, a.z * b); }
struct float4 { union { float x, r; }; union { float y, g; }; union { float z, b; }; union { float w, a; }; };
typedef float4 half4;
struct uint2 { uint x, y; uint2(uint a, uint b) : x(a), y(b) {} };
struct int2 { int x, y; int2(int v) : x(v), y(v) {} int2(int a, int b) : x(a), y(b) {} explicit int2(float2 v) : x(int(v.x)), y(int(v.y)) {} };
static int2 operator+(int2 a, int2 b) { return int2(a.x + b.x, a.y + b.y); }
static int2 clamp(int2 v, int2 a, int2 b) { return int2(std::min(std::max(v.x, a.x), b.x), std::min(std::max(v.y, a.y), b.y)); }
static int max(int a, int b) { return std::max(a, b); }
static int min(int a, int b) { return std::min(a, b); }
static uint min(uint a, uint b) { return std::min(a, b); }
static float max(float a, float b) { return std::max(a, b); }
static float min(float a, float b) { return std::min(a, b); }
static float clamp(float v, float a, float b) { return std::min(std::max(v, a), b); }
static float smoothstep(float a, float b, float x) { const float k = clamp((x - a) / (b - a), 0, 1); return k * k * (3 - 2 * k); }
static float sign(float v) { return v > 0 ? 1.0f : v < 0 ? -1.0f : 0.0f; }
static int ctz(ulong v) { return v ? __builtin_ctzll(v) : 64; }
static int clz(ulong v) { return v ? __builtin_clzll(v) : 64; }
static ulong popcount(ulong v) { return ulong(__builtin_popcountll(v)); }
static uint atomic_fetch_add_explicit(atomic_uint *p, uint v, int) { uint was = *p; *p += v; return was; }
static uint atomic_fetch_or_explicit(atomic_uint *p, uint v, int) { uint was = *p; *p |= v; return was; }
namespace coord { enum { pixel }; }
namespace filter { enum { linear }; }
namespace address { enum { clamp_to_zero }; }
namespace access { enum { read = 1 }; }
struct sampler { constexpr sampler(int, int, int) {} };
template <class T, class V> static T as_type(V v) { T t; static_assert(sizeof t == sizeof v, ""); memcpy(&t, &v, sizeof t); return t; }
CPP
# Only the steps, and where a pixel's mark is looked up.
sed -E 's/\[\[[^]]*\]\]//g; s/([0-9])h/\1f/g' "$tmp/marks.metal" | sed '/^static float4 mk_shown(/,$d' > "$tmp/steps.h"

# The usual five, with white rectangles.
{
    cat <<'CPP'
#include "metal.h"
// A plane that has something white in these rectangles, whole pixels, and nothing outside of itself.
struct Rect { int x0, y0, x1, y1; };
static std::vector<Rect> drawn;
static std::vector<uchar> ink;
static int wide, high;
static void draw(const std::vector<Rect> &what)
{
    for (const Rect &r : drawn) for (int y = r.y0; y < r.y1; y++) memset(&ink[size_t(y) * wide + r.x0], 0, r.x1 - r.x0);
    drawn = what;
    for (const Rect &r : drawn) for (int y = r.y0; y < r.y1; y++) memset(&ink[size_t(y) * wide + r.x0], 1, r.x1 - r.x0);
}
static float at_pixel(int x, int y) { return x < 0 || y < 0 || x >= wide || y >= high ? 0.0f : float(ink[size_t(y) * wide + x]); }
// The motion of the picture is `there` around one of its pixels, and none anywhere else.
static struct { int x, y; float2 there; } moved;
template <class T, int How = 0> struct texture2d {
    float4 sample(sampler, float2 p) const
    {
        const float x = p.x - 0.5f, y = p.y - 0.5f;
        const int l = int(std::floor(x)), o = int(std::floor(y));
        const float h = x - l, v = y - o;
        float4 c;
        c.r = c.g = c.b = 1;
        c.a = (at_pixel(l, o) * (1 - h) + at_pixel(l + 1, o) * h) * (1 - v) + (at_pixel(l, o + 1) * (1 - h) + at_pixel(l + 1, o + 1) * h) * v;
        return c;
    }
    float4 read(uint2 p) const
    {
        const bool near = std::abs(int(p.x) - moved.x) < 3 && std::abs(int(p.y) - moved.y) < 3;
        float4 c;
        c.x = near ? moved.there.x : 0; c.y = near ? moved.there.y : 0; c.z = c.w = 0;
        return c;
    }
};
CPP
    cat "$tmp/steps.h"
    cat <<'CPP'
static std::vector<uchar> hint, goes;
static std::vector<uint> bits;
static MkMarks now, before;
static MkGoing going;
static MkAsk a;                                             // as the bridge asks
static_assert(sizeof a == 48, "the bridge's mk_ask");
// The first three steps over the plane. What was in the buffers before is never what they should hold.
static void look()
{
    const int down = a.down;
    hint.assign(120 * 80, 1); goes.assign(120 * 80, 9); bits.assign(4 * 80, ~0u);
    const texture2d<half> coarse; const texture2d<float> plane;
    for (uint y = 0; y < uint(down); y++) for (uint x = 0; x < 120; x++) mk_glance(coarse, coarse, a, hint.data(), goes.data(), now, going, bits.data(), uint2{x, y});
    for (uint y = 0; y < uint(down); y++) for (uint x = 0; x < 120; x++) mk_tiles(plane, plane, a, hint.data(), bits.data(), uint2{x, y});
    for (uint y = 0; y < uint(down); y++) for (uint x = 0; x < 120; x++) mk_marks(a, now, bits.data(), uint2{x, y});
    for (size_t i = 120 * down; i < goes.size(); i++) assert(goes[i] == 9 && hint[i] == 1);     // nothing beyond its rows
}
// The last two as well, for a picture that has a text of thin lines at `x`, `y` and comes after the one before.
static uint told[4];
static bool all, all_before;                                // whether the tiles have every pixel of it
static int whole;
static void text(int x, int y, bool anew)
{
    std::vector<Rect> lines;
    for (int i = 0; i < 8; i++) lines.push_back({ x + 10 * i, y, x + 10 * i + 3, y + 18 });
    draw(lines);
    before = now; all_before = all;
    look();
    a.anew = anew;
    memset(told, 0, sizeof told);
    const texture2d<float> plane; const texture2d<float, access::read> motion;
    assert(now.count == 1);
    mk_sums(plane, plane, a, now, 0, 0, 1);
    for (uint i = 0; i < 64; i++) mk_match(motion, a, goes.data(), now, going, before, told, i);
    // Wherever it stands among the tiles, each of its pixels counts, and once. (A single row or column of them that reaches into one more tile is not looked for.)
    const MkMark &m = now.at[0];
    all = m.left * a.side <= x && m.top * a.side <= y && (m.left + m.wide) * a.side >= x + 73 && (m.top + m.high) * a.side >= y + 18;
    assert(!all || (m.mass == 8 * 3 * 18 / 4.0f && std::fabs(m.x - (x + 36.5f)) < 0.2f && std::fabs(m.y - (y + 9)) < 0.01f));
    whole += all;
}
// It was told, it came this far, and all of its tiles go.
static bool went(float x, float y)
{
    const MkMark &m = now.at[0];
    if (told[0] != 1u || told[1] != 1u || told[2] != 0u || going.count != 1u) return false;
    const MkGo &g = going.at[0];
    assert(g.id == 1u && g.left == m.left * a.side && g.top == m.top * a.side && g.right == (m.left + m.wide) * a.side && g.bottom == (m.top + m.high) * a.side);
    assert(mk_goes(goes.data(), a, float2(m.x, m.y) / a.size) == 1u && mk_goes(goes.data(), a, float2(g.left - 1, m.y) / a.size) == 0u);
    return length(float2(g.dx - x, g.dy - y)) < (all && all_before ? 0.4f : 1.5f);
}
// The mark that has all of a rectangle, but for the outermost pixels: there is one look for each 4 x 4.
static const MkMark *mark_of(const Rect &r)
{
    const float side = a.side;
    for (uint i = 0; i < now.count && i < 64; i++) {
        const MkMark &m = now.at[i];
        if (m.left <= int((r.x0 + 4) / side) && m.top <= int((r.y0 + 4) / side) && m.left + m.wide > int((r.x1 - 5) / side) && m.top + m.high > int((r.y1 - 5) / side)) return &m;
    }
    return nullptr;
}
int main(void)
{
    assert(fread(&a, sizeof a, 1, stdin) == 1);
    const int w = wide = int(a.size.x), h = high = int(a.size.y);
    ink.assign(size_t(w) * h, 0);
    // A mark of 40 x 40 pixels at the top, in the middle and at the very bottom, in the corners too; then one of them in every place of a column in turn.
    draw({ { 0, 0, 40, 40 }, { w - 40, 0, w, 40 }, { w / 2, h / 2, w / 2 + 40, h / 2 + 40 }, { 0, h - 40, 40, h }, { w - 40, h - 40, w, h } });
    look();
    assert(now.count == drawn.size());
    for (const Rect &r : drawn) assert(mark_of(r));
    for (int y = 0; y + 40 <= h; y += 37) {
        draw({ { 700, y, 740, y + 40 } });
        look();
        assert(now.count == 1 && mark_of(drawn[0]));
    }
    // What reaches from the top to the bottom is none.
    draw({ { 500, 0, 540, h } });
    look();
    assert(now.count == 0);
    draw({});
    look();
    assert(now.count == 0);
    // Every pixel's tile is one that was looked at, also the last one's.
    goes.assign(goes.size(), 0);
    goes[(a.down - 1) * 120 + int((w - 1) / a.side)] = 7;
    assert(mk_goes(goes.data(), a, float2(0.99999f, 0.99999f)) == 7u && mk_goes(goes.data(), a, float2(1.0f, 1.0f)) == 7u && mk_goes(goes.data(), a, float2(0.0f, 0.0f)) == 0u);
    // A text goes over the plane, and every picture knows it again.
    int x = 700, y = 500;
    text(x, y, true);
    assert(told[0] == 1u && told[1] == 0u && going.count == 0u);
    for (int i = 0; i < 60; i++) {
        text(x += 11, y += 5, false);
        assert(went(11, 5));
    }
    assert(whole >= 45);
    // The view turns fast, and it comes a long way at once. What the world did there tells that it is the same: in the units of the motion's own picture.
    x += 150; y -= 70;
    moved = { int((x + 36.5f) * a.view.x / w), int((y + 9) * a.view.y / h), float2(-150 * a.view.x / w / 2, 70 * a.view.y / h / -3) };
    text(x, y, false);
    assert(went(150, -70));
    // One that jumps while the world stands still is drawn as it is.
    moved.there = float2(0.0f);
    text(x - 150, y + 70, false);
    assert(told[0] == 1u && told[1] == 0u && told[2] == 1u && going.count == 0u);
}
CPP
} > "$tmp/marks.cpp"
/usr/bin/clang++ -std=c++17 -O1 -fsanitize=address,undefined -fno-sanitize-recover=all -Wall -Wno-unused-function -Wno-unused-variable -I"$tmp" "$tmp/marks.cpp" -o "$tmp/marks"

# The search, with made-up hints in twelve pictures one after another: a button with words beside it that goes with the world, what touches it, what changes in it, and what stands.
{
    cat <<'CPP'
#include "metal.h"
struct Paint { int w, h; std::vector<uchar> of; float at(int x, int y, int c) const { return x < 0 || y < 0 || x >= w || y >= h ? 0.0f : float(of[(size_t(y) * w + x) * 4 + c]) / 255.0f; } };
template <class T, int How = 0> struct texture2d {
    const Paint *paint = nullptr; float2 motion{ 0.0f };
    texture2d(const Paint *p) : paint(p) {}
    texture2d(float2 m) : motion(m) {}
    float4 sample(sampler, float2 p) const
    {
        const float x = p.x - 0.5f, y = p.y - 0.5f;
        const int l = int(std::floor(x)), o = int(std::floor(y));
        const float h = x - l, v = y - o;
        float r[4];
        for (int c = 0; c < 4; c++) r[c] = (paint->at(l, o, c) * (1 - h) + paint->at(l + 1, o, c) * h) * (1 - v) + (paint->at(l, o + 1, c) * (1 - h) + paint->at(l + 1, o + 1, c) * h) * v;
        float4 f; f.r = r[0]; f.g = r[1]; f.b = r[2]; f.a = r[3];
        return f;
    }
    float4 read(uint2) const { float4 f; f.x = motion.x; f.y = motion.y; f.z = f.w = 0; return f; }
};
CPP
    cat "$tmp/steps.h"
    cat <<'CPP'
static Paint plane, under;
static bool inside, night, show;
static float even;
// What is painted, by parts: where it came from, and which pixels it has.
struct Part { const char *name; float2 way; std::vector<std::pair<int, float>> has; };
static std::vector<Part> parts;
struct Colour { float r, g, b; };
static const Colour WHITE = { 1, 1, 1 }, GREEN = { 0.4f, 0.75f, 0.3f }, YELLOW = { 1, 0.9f, 0.25f }, DARK = { 0.1f, 0.1f, 0.1f };
static void dot(int x, int y, Colour c, float a)
{
    if (a <= 0 || x < 0 || y < 0 || x >= plane.w || y >= plane.h) return;
    const int i = y * plane.w + x;
    uchar *q = &plane.of[size_t(i) * 4];
    const float had = q[3] / 255.0f, all = a + had * (1 - a), of[3] = { c.r, c.g, c.b };
    for (int k = 0; k < 3; k++) q[k] = uchar((of[k] * a + q[k] / 255.0f * had * (1 - a)) / all * 255 + 0.5f);
    q[3] = uchar(all * 255 + 0.5f);
    parts.back().has.push_back({ i, a });
}
static void box(float x0, float y0, float x1, float y1, Colour c, float a = 1)
{
    for (int y = int(std::floor(y0)); y < y1; y++) for (int x = int(std::floor(x0)); x < x1; x++)
        dot(x, y, c, a * std::max(0.0f, std::min(x1, x + 1.0f) - std::max(x0, float(x))) * std::max(0.0f, std::min(y1, y + 1.0f) - std::max(y0, float(y))));
}
// A disc, or a ring of 6 pixels that is there for `share` of its round.
static void disc(float x, float y, float wide, Colour c, float a = 1, bool ring = false, float share = 1)
{
    const float r = wide / 2;
    for (int v = int(y - r) - 2; v < y + r + 2; v++) for (int h = int(x - r) - 2; h < x + r + 2; h++) {
        const float dx = h + 0.5f - x, dy = v + 0.5f - y, d = std::sqrt(dx * dx + dy * dy), turn = std::atan2(dx, -dy) / 6.2831853f;
        if (ring && (turn < 0 ? turn + 1 : turn) > share) continue;
        dot(h, v, c, a * clamp(r + 0.5f - d, 0, 1) * (ring ? clamp(d - r + 6.5f, 0, 1) : 1));
    }
}
// Made-up letters, 26 pixels from one to the next: a stem, and what else `what` says for each.
static void words(float x, float y, int n, uint what, float a = 1, Colour c = WHITE)
{
    for (int i = 0; i < n; i++, x += 26) {
        const uint h = ((what + uint(i)) * 2654435761u) >> 20;
        if (i % 7 == 6) continue;
        box(x, y, x + 5, y + 34, c, a);
        if (h & 1) box(x + 14, y + (h & 2 ? 0 : 14), x + 19, y + 34, c, a);
        if (h & 4) box(x + 5, y, x + 17, y + 5, c, a);
        if (h & 8) box(x + 5, y + 15, x + 16, y + 20, c, a);
        if (h & 16 || !(h & 13)) box(x + 5, y + 29, x + 18, y + 34, c, a);
    }
}
static void part(const char *name, float2 way) { parts.push_back({ name, way, {} }); }
static void hint(float2 at, float2 way, int n = 12, uint what = 3, float a = 1, bool pressed = false)
{
    part("hint", way);
    disc(at.x, at.y, pressed ? 50 : 58, pressed ? WHITE : GREEN, a);
    box(at.x - 5, at.y - 14, at.x + 5, at.y + 14, pressed ? GREEN : DARK, a);
    words(at.x + 48, at.y - 17, n, what, a);
}
static std::vector<uchar> glance, goes;
static std::vector<uint> bits;
static std::vector<ushort> cells[2];
static MkMarks marks[2];
static MkGoing going;
static MkAsk a;
static uint told[4];
static int turn;
static void look(float2 world)
{
    turn ^= 1;
    MkMarks &now = marks[turn]; const MkMarks &before = marks[turn ^ 1];
    glance.assign(120 * 80, 1); bits.assign(4 * 80, ~0u); cells[turn].assign(120 * 80 * 256, 0xffff); cells[turn ^ 1].resize(120 * 80 * 256);
    goes.assign(MK_HOLES + 120 * 80 * 8, 9);
    memset(told, 0, sizeof told);
    const texture2d<half> coarse(&plane), below(&under); const texture2d<float> fine(&plane), world_there(&under);
    const texture2d<float, access::read> motion(float2(-world.x / a.motion.x, -world.y / a.motion.y));
    const int down = a.down;
    for (uint y = 0; y < uint(down); y++) for (uint x = 0; x < 120; x++) mk_glance(coarse, below, a, glance.data(), goes.data(), now, going, bits.data(), uint2{x, y});
    for (uint y = 0; y < uint(down); y++) for (uint x = 0; x < 120; x++) mk_tiles(fine, world_there, a, glance.data(), bits.data(), uint2{x, y});
    for (uint y = 0; y < uint(down); y++) for (uint x = 0; x < 120; x++) mk_wide(a, now, bits.data(), uint2{x, y});
    for (uint i = 0; i < 64; i++) mk_sums(fine, world_there, a, now, i, 0, 1);
    for (uint i = 0; i < 64; i++) mk_match(motion, a, goes.data(), now, going, before, told, i);
    for (uint y = 0; y < uint(down); y++) for (uint x = 0; x < 120; x++) mk_cells(fine, world_there, a, bits.data(), cells[turn].data(), uint2{x, y});
    for (uint i = 0; i < 64; i++) mk_search(a, goes.data(), now, going, bits.data(), before, told, cells[turn].data(), cells[turn ^ 1].data(), i, 0, 1);
    assert(going.count <= 64);
}
// How far beside its place the made picture in the middle has each pixel of a part.
static double beside(const Part &p, double *worst)
{
    double sum = 0, all = 0;
    for (const auto &h : p.has) {
        const uint id = mk_goes(goes.data(), a, float2((h.first % plane.w + 0.5f) / plane.w, (h.first / plane.w + 0.5f) / plane.h));
        float2 d(0.0f);
        for (uint k = 0; id != 0u && k < going.count; k++) if (going.at[k].id == id) d = float2(going.at[k].dx, going.at[k].dy);
        const double off = 0.5 * length(d - p.way);
        sum += off * h.second; all += h.second; *worst = std::max(*worst, off);
    }
    return all > 0 ? sum / all : 0;
}
// The world under displays that are in the picture itself: soft and hard patches, nearly `even` ones, or at night a lamp in each field and next to nothing around it.
static float ground(float u, float v)
{
    if (even > 0) return even + 0.03f * std::sin(u * 0.031f) * std::cos(v * 0.023f);
    if (!night) return 0.35f + 0.15f * std::sin(u * 0.031f) * std::cos(v * 0.023f) + (((int(std::floor(u / 60)) * 7 + int(std::floor(v / 45)) * 13) & 7) == 0 ? 0.2f : 0.0f);
    const int k = int(std::floor(u / 170)), l = int(std::floor(v / 110));
    const uint h = (uint(k) * 73856093u ^ uint(l) * 19349663u) * 2654435761u;
    const float x = u - (float(k) + 0.25f + float(h >> 8 & 255) / 510) * 170, y = v - (float(l) + 0.25f + float(h >> 16 & 255) / 510) * 110, r = 9 + float(h >> 27);
    return 0.04f + 0.75f * clamp((r - std::sqrt(x * x + y * y)) / (0.4f * r), 0, 1);
}
// Twelve pictures. `most`: how far beside the parts that go may be, on the mean of them all. What stands may never go.
static void play(const char *name, double most, std::function<float2(int)> world, std::function<void(int, float2, float2)> paint)
{
    float2 at(0.0f);
    double off = 0; int n = 0;
    float2 gone(0.0f);
    for (int i = 0; i < 12; i++) {
        const float2 way = i ? world(i) : float2(0.0f);
        at = at + way; gone = gone + way;
        for (const Part &p : parts) for (const auto &h : p.has) memset(&plane.of[size_t(h.first) * 4], 0, 4);
        parts.clear();
        paint(i, at, way);
        if (inside) {                                       // over a world that goes the same way
            for (int y = 0; y < plane.h; y++) for (int x = 0; x < plane.w; x++) {
                const float c = ground(x - gone.x, y - gone.y);
                uchar *p = &plane.of[(size_t(y) * plane.w + x) * 4], *b = &under.of[(size_t(y) * plane.w + x) * 4];
                const float al = p[3] / 255.0f;
                for (int k = 0; k < 3; k++) { b[k] = uchar(c * 255 + 0.5f); p[k] = uchar(b[k] * (1 - al) + p[k] * al + 0.5f); }
                b[3] = p[3] = 255;
            }
        }
        a.anew = i == 0;
        look(way);
        if (inside) std::fill(plane.of.begin(), plane.of.end(), 0);
        if (!i) continue;
        for (const Part &p : parts) {
            double worst = 0;
            const double by = beside(p, &worst);
            if (!strcmp(p.name, "stands")) { if (worst > 0) { fprintf(stderr, "%s: what stands goes %.1f pixels in picture %d\n", name, worst, i); assert(0); } }
            else if (strcmp(p.name, "dot")) { off += by; n++; }
            else assert(by <= 1.5);                         // a pixel may belong to both where it is right under a letter
        }
    }
    if (n && show) printf("%dx%d%s %s: %.2f pixels beside\n", plane.w, plane.h, inside ? " in the picture" : "", name, off / n);
    if (n && off / n > most) { fprintf(stderr, "%s: %.2f pixels beside, no more than %.2f are allowed\n", name, off / n, most); assert(0); }
}
int main(int argc, char **argv)
{
    show = argc > 1 && argv[1][0];
    assert(fread(&a, sizeof a, 1, stdin) == 1 && a.more == 1u);
    plane.w = under.w = int(a.size.x); plane.h = under.h = int(a.size.y);
    plane.of.assign(size_t(plane.w) * plane.h * 4, 0);
    auto pan = [](int i) { return float2(23.4f + 9 * std::sin(i * 0.7f), -6.3f + 5 * std::cos(i * 0.9f)); };
    auto fast = [](int i) { return float2(83.7f + 21 * std::sin(i * 0.5f), 12.2f * std::cos(i * 0.4f)); };
    const float2 from(1300, 900);
    for (int k = 0; k < (argc > 2 ? 2 : 1); k++) {          // the second time the displays are in the picture itself
        inside = k == 1; a.inside = uint(k);
        if (inside) under.of.assign(plane.of.size(), 0);
        play("a hint alone", 0.5, pan, [&](int, float2 at, float2 way) { hint(from + at, way); });
        play("fast", 0.5, fast, [&](int, float2 at, float2 way) { hint(from + at, way); });
        play("a whole sentence", 0.5, pan, [&](int, float2 at, float2 way) { hint(from + at, way, 42); });
        play("its button is pressed", 0.7, pan, [&](int i, float2 at, float2 way) { hint(from + at, way, 12, 3, 1, i % 6 > 2); });
        play("its words change", 0.7, pan, [&](int i, float2 at, float2 way) { hint(from + at, way, 12 + i / 4 % 2 * 3, 3 + uint(i / 4) * 50); });
        play("a ring fills", 0.7, pan, [&](int i, float2 at, float2 way) { hint(from + at, way); disc(from.x + at.x, from.y + at.y, 86, WHITE, 1, true, i / 12.0f); });
        play("the edge cuts it", 0.7, [](int) { return float2(-31.4f, 2.1f); }, [&](int, float2 at, float2 way) { hint(float2(130, 900) + at, way); });
        play("past a dot that stands", 1.0, pan, [&](int, float2 at, float2 way) { hint(float2(1480, 1060) + at, way); part("dot", float2(0.0f)); disc(1920, 1080, 14, WHITE); });
        if (inside) {
            // Two of a button's three colours, or of a word's, are nearly those of the world behind it.
            even = 0.36f;
            play("a green button before grey", 0.7, pan, [&](int i, float2 at, float2 way) {
                const bool on = i % 4 > 1;
                part("hint", way); disc(from.x + at.x, from.y + at.y, 120, on ? WHITE : GREEN); box(from.x + at.x - 8, from.y + at.y - 22, from.x + at.x + 8, from.y + at.y + 22, on ? GREEN : DARK);
                words(from.x + at.x + 80, from.y + at.y - 17, 5, 3);
            });
            even = 0.94f;
            play("words before snow that turn yellow", 0.7, pan, [&](int i, float2 at, float2 way) { part("hint", way); disc(from.x + at.x, from.y + at.y, 58, DARK); words(from.x + at.x + 48, from.y + at.y - 17, 12, 3, 1, i % 4 > 1 ? YELLOW : DARK); });
            even = 0;
            // At night, with lamps in the world: they shine through a dark panel as they go past behind it, and it does not go with them.
            night = true;
            play("at night", 0.5, pan, [&](int, float2 at, float2 way) { hint(from + at, way); });
            play("with a panel at night", 0.7, pan, [&](int, float2 at, float2 way) { part("hint", way); box(from.x + at.x - 50, from.y + at.y - 48, from.x + at.x + 380, from.y + at.y + 48, DARK, 0.6f); hint(from + at, way); });
            play("words on a panel, lamps behind it", 0, pan, [&](int, float2, float2) { part("stands", float2(0.0f)); box(1200, 1500, 1840, 1620, DARK, 0.6f); words(1240, 1540, 20, 5); });
            play("a panel with nothing on it", 0, pan, [&](int, float2, float2) { part("stands", float2(0.0f)); box(2300, 700, 2900, 960, DARK, 0.6f); });
            break;
        }
        play("it comes in", 2.0, pan, [&](int i, float2 at, float2 way) { hint(from + at, way, 12, 3, std::min(1.0f, 0.12f + i / 6.0f)); });
        play("two that are alike", 0.5, pan, [&](int, float2 at, float2 way) { hint(from + at, way, 4); hint(from + at + float2(0, 160), way, 4); });
        // And what never goes, whatever the world does.
        play("words in the place of others", 0, pan, [&](int i, float2, float2) { part("stands", float2(0.0f)); words(220, 180, 12 + i / 2 % 3 * 4, 9 + uint(i / 2) * 31); });
        play("a hint that stands is pressed", 0, pan, [&](int i, float2, float2) { hint(float2(220, 300), float2(0.0f), 12, 3, 1, i % 6 > 2); parts.back().name = "stands"; });
        play("a number that counts", 0, pan, [&](int i, float2, float2) { part("stands", float2(0.0f)); words(3300 - 26.0f * (i / 3), 180, 4 + i / 3, 77 + uint(i) * 5); });
        play("a bar that grows as the world goes", 0, [](int) { return float2(16.0f, 0.0f); }, [&](int i, float2, float2) { part("stands", float2(0.0f)); box(600, 1900, 640 + 16.0f * i, 1918, WHITE); });
        play("another line is chosen", 0, pan, [&](int i, float2, float2) { part("stands", float2(0.0f)); box(500, 600 + 90.0f * (i / 3), 1020, 660 + 90.0f * (i / 3), WHITE); });
        // The roads of a map with nothing between them scroll nearly as the world goes while both are slow, and do not come along: what stands on them, and around them, would shake.
        play("a map that scrolls", 0, [](int i) { return float2(-0.3f * i + 1.2f, 2.4f + 0.2f * i); }, [&](int i, float2, float2) {
            part("stands", float2(0.0f));
            const float s = 3.9f * i;
            box(330, 1500, 350, 1760, WHITE, 0.8f); box(240, 1560 + s, 460, 1574 + s, WHITE, 0.8f); box(270, 1640 + s, 430, 1650 + s, WHITE, 0.8f); disc(340, 1690, 30, GREEN);
            box(262, 1530 + s, 274, 1700 + s, WHITE, 0.8f); box(410, 1520 + s, 424, 1690 + s, WHITE, 0.8f);
        });
        play("strokes one stroke apart", 0, [](int) { return float2(24.0f, 0.0f); }, [&](int, float2, float2) { part("stands", float2(0.0f)); for (int s = 0; s < 12; s++) box(1500 + 24.0f * s, 1700, 1508 + 24.0f * s, 1740, WHITE); });
    }
}
CPP
} > "$tmp/hints.cpp"
/usr/bin/clang++ -std=c++17 -O2 -fsanitize=address,undefined -fno-sanitize-recover=all -Wall -Wno-unused-function -Wno-unused-variable -I"$tmp" "$tmp/hints.cpp" -o "$tmp/hints"

# What asks for it: how it has a plane cut into tiles, what it says of the motion and of the picture before, and whether its buffers are long enough.
{
    cat <<'OBJC'
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef uint64_t u64;
static id<MTLDevice> device;
static id<MTLFence> fence;
static id<MTLFunction> fg_guard_fn[3];
static struct { int on; } hdr_now;
static id<MTLRenderPipelineState> hdr_mark(int which) { (void)which; return nil; }
static int fg_clean(void) { return 1; }
static void make_resident(id<MTLBuffer> b) { (void)b; }
#include "fg-marks.h"
static NSMutableArray *grids;
static struct mk_ask asked;
static id bound[10], shown[3];
@interface Fake : NSObject
@property NSUInteger width, height, usage, length, maxTotalThreadsPerThreadgroup;
@end
@implementation Fake { NSMutableData *own; }
- (id)newBufferWithLength:(NSUInteger)n options:(MTLResourceOptions)o { (void)o; Fake *b = [Fake new]; b.length = n; b->own = [NSMutableData dataWithLength:n]; return b; }
- (void *)contents { return own.mutableBytes; }
- (id)computeCommandEncoder { return self; }
- (void)waitForFence:(id)f { (void)f; }
- (void)updateFence:(id)f { (void)f; }
- (void)setBytes:(const void *)b length:(NSUInteger)n atIndex:(NSUInteger)i { assert(n == sizeof asked && i == 0); memcpy(&asked, b, n); }
- (void)setBuffer:(id)b offset:(NSUInteger)o atIndex:(NSUInteger)i { assert(b && !o && i < 10); bound[i] = b; }
- (void)setTexture:(id)t atIndex:(NSUInteger)i { assert(t && i < 3); shown[i] = t; }
- (void)setComputePipelineState:(id)p { (void)p; }
- (void)memoryBarrierWithScope:(MTLBarrierScope)s { (void)s; }
- (void)dispatchThreads:(MTLSize)n threadsPerThreadgroup:(MTLSize)g { (void)g; [grids addObject:[NSString stringWithFormat:@"%lux%lu", (unsigned long)n.width, (unsigned long)n.height]]; }
- (void)dispatchThreadgroups:(MTLSize)n threadsPerThreadgroup:(MTLSize)g { (void)g; [grids addObject:[NSString stringWithFormat:@"%lu groups", (unsigned long)n.width]]; }
- (void)endEncoding { }
@end
static id sized(NSUInteger w, NSUInteger h) { Fake *t = [Fake new]; t.width = w; t.height = h; t.usage = MTLTextureUsageShaderRead; return t; }
// The plane, the picture the motion is of, how wide a tile is and how many rows of them there are (0: such a plane is not looked at). Writes what the steps get. The search is two steps more, and
// WINMAC_METALFX_FG_MARKS=1 is without it.
int main(int argc, char **argv)
{
    @autoreleasepool {
        unsigned n[6];
        assert(argc == 7);
        for (int i = 0; i < 6; i++) assert(sscanf(argv[1 + i], "%u", &n[i]) == 1);
        const unsigned w = n[0], h = n[1], side = n[4], rows = n[5];
        Fake *all = [Fake new];
        all.maxTotalThreadsPerThreadgroup = 1024;
        device = (id)all;
        const char *asks = getenv("WINMAC_METALFX_FG_MARKS");
        const int more = !asks || !*asks || !strcmp(asks, "2");                                                   // 1 is without the search, however many pictures there are
        assert(marks_more() == more);
        for (int i = 0; i < (more ? MK_ALL : MK_STEPS); i++) mk_run[i] = (id)all;
        grids = [NSMutableArray new];
        id const motion = sized(n[2], n[3]);
        // One of the motion's units is 2 pixels across and 3 up.
        id const plane = sized(w, h);
        assert(!marks_find((id)all, plane, sized(w, h + 8), motion, 2, -3, n[2], n[3], 7, 0));                    // a world of another size is none
        const int found = marks_find((id)all, plane, nil, motion, 2, -3, n[2], n[3], 7, 0);
        assert(found == (rows != 0));
        if (!rows) return 0;
        NSString *grid = [NSString stringWithFormat:@"120x%u", rows];
        assert([grids isEqual:(more ? @[ grid, grid, grid, @"64 groups", @"64x1", grid, @"64 groups" ] : @[ grid, grid, grid, @"64 groups", @"64x1" ])]);
        assert(shown[0] == plane && shown[1] == motion && shown[2] == plane && asked.more == (uint32_t)more && !asked.inside);
        assert(asked.size[0] == w && asked.size[1] == h && asked.side == side && asked.down == (int)rows && asked.part == 0.5f && asked.anew);
        assert(asked.view[0] == n[2] && asked.view[1] == n[3] && asked.motion[0] == 2.0f * w / n[2] && asked.motion[1] == -3.0f * h / n[3]);
        assert(mk.hint.length >= 120 * rows && mk.bits.length >= 16 * rows);
        for (int i = 0; i < MK_FLIGHT; i++) assert(mk.goes[i].length >= (more ? MK_HOLES + 120 * rows * 8 : 120 * rows) && mk.going[i].length >= 16 + 64 * 28);
        assert(mk.marks[0].length >= 8 + 64 * 216 && mk.marks[1].length >= 8 + 64 * 216 && (!more || (mk.cells[0].length >= 120 * rows * 512 && mk.cells[1].length >= 120 * rows * 512)));
        assert(side * 120 >= w && side * rows >= h && side * (rows - 1) < h);
        fwrite(&asked, sizeof asked, 1, stdout);
        // The picture before is known when it was the one right before this, of a plane as large, and nothing began anew.
        const struct { unsigned w, h, frame; int fresh; unsigned anew; } next[] = { { w, h, 8, 0, 0 }, { w, h, 9, 0, 0 }, { w, h, 11, 0, 1 }, { w, h, 12, 0, 0 }, { w, h, 13, 1, 1 },
            { w, h - 8, 14, 0, 1 }, { w, h - 8, 15, 0, 0 }, { w - 8, h - 8, 16, 0, 1 } };
        for (size_t i = 0; i < sizeof next / sizeof *next; i++) {
            assert(marks_find((id)all, sized(next[i].w, next[i].h), nil, motion, 2, -3, n[2], n[3], next[i].frame, next[i].fresh));
            assert(asked.anew == next[i].anew);
        }
        // What a made picture is drawn by lasts for two more pictures: over the Neural Engine it may be drawn that late. And what is of this picture is the one before's next time.
        id drawn[4], marks[4];
        for (int i = 0; i < 4; i++) {
            assert(marks_find((id)all, sized(w, h), nil, motion, 2, -3, n[2], n[3], 100 + (u64)i, 0));
            drawn[i] = bound[2]; marks[i] = bound[3];
            assert(bound[2] == mk.goes[mk.flight] && bound[4] == mk.going[mk.flight] && (!i || bound[6] == marks[i - 1]));
        }
        assert(drawn[0] != drawn[1] && drawn[1] != drawn[2] && drawn[0] != drawn[2] && drawn[3] == drawn[0]);
        // A second made picture between the same two has the marks of the first: nothing is looked for again, and the next real one still knows this one.
        const NSUInteger steps = grids.count;
        const int place = mk.flight, turn = mk.turn;
        assert(marks_find((id)all, sized(w, h), nil, motion, 2, -3, n[2], n[3], 103, 0) && grids.count == steps && mk.flight == place && mk.turn == turn);
        // Displays in the picture itself: only with the search, and what was known of a plane of their own says nothing of these.
        id const world = sized(w, h);
        assert(marks_find((id)all, sized(w, h), world, motion, 2, -3, n[2], n[3], 104, 0) == more);
        assert(!more || (shown[2] == world && asked.inside && asked.anew));
    }
}
OBJC
} > "$tmp/ask.m"
/usr/bin/clang -fobjc-arc -Wall -Wno-unused-function -Wno-objc-method-access -I"$bridge" -framework Foundation -framework Metal "$tmp/ask.m" -o "$tmp/ask"

# The interface's planes, each with a size the title renders at, how wide a tile is and how many rows there are: the title's own, as they always were looked at,
# then those of 16:10, 20:13 and 21:9 (crates/winmac-loader/src/shape.rs). The last is too high.
for plane in "3840 2160 1280 720 32 68" "1920 1080 960 544 16 68" "3840 2400 1280 800 32 75" "3840 2496 1120 728 32 78" "5120 2160 1712 720 44 50" "5160 2160 1488 624 44 50" "5184 2160 1296 544 44 50"; do
    # shellcheck disable=SC2086
    WINMAC_METALFX_FG_MARKS=1 "$tmp/ask" $plane > "$tmp/asked"
    "$tmp/marks" < "$tmp/asked"
    # shellcheck disable=SC2086
    "$tmp/ask" $plane > "$tmp/asked"
    case "$plane" in
        "3840 2160"*) "$tmp/hints" "${HINTS_SHOW:+show}" < "$tmp/asked" ;;                # HINTS_SHOW=1 says how far beside its place each hint is
        "3840 2400"*) "$tmp/hints" "${HINTS_SHOW:+show}" inside < "$tmp/asked" ;;
        "3840 2496"*) "$tmp/hints" "${HINTS_SHOW:+show}" < "$tmp/asked" ;;
    esac
done
# shellcheck disable=SC2086
"$tmp/ask" 3840 2160 1280 720 32 68 > "$tmp/usual"
for with in WINMAC_FG_PICTURES=3 WINMAC_METALFX_FG_MARKS=2 WINMAC_METALFX_FG_MARKS=; do
    env "$with" "$tmp/ask" 3840 2160 1280 720 32 68 | cmp -s - "$tmp/usual" || { echo "$with is not what there is by itself" >&2; exit 1; }
done
# With 1 the search is left out, however many pictures are made.
WINMAC_METALFX_FG_MARKS=1 "$tmp/ask" 3840 2160 1280 720 32 68 > "$tmp/without"
WINMAC_METALFX_FG_MARKS=1 WINMAC_FG_PICTURES=4 "$tmp/ask" 3840 2160 1280 720 32 68 | cmp -s - "$tmp/without" || { echo "WINMAC_METALFX_FG_MARKS=1 does not leave the search out" >&2; exit 1; }
! cmp -s "$tmp/usual" "$tmp/without" || { echo "the search is off by itself" >&2; exit 1; }
"$tmp/ask" 3840 2528 1280 800 32 0
echo "The marks of made pictures: tests passed"
