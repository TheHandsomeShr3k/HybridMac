#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# The marks of a made picture (tools/metal/bridge/fg-marks.h) are found all over the interface's plane, in 16:9 and in every other shape the picture can have, and
# one that moves is known again. The steps that look for them run here on the processor, and what sets them up runs against stand-ins: nothing is done on the
# graphics chip.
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
    } > "$tmp/whole.metal"
    xcrun metal -Wno-unused-variable -c "$tmp/whole.metal" -o "$tmp/whole.air" 2> "$tmp/said" || { cat "$tmp/said" >&2; exit 1; }
fi

# Its steps and where a pixel's mark is looked up, as C++.
{
    cat <<'CPP'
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
static float2 clamp(float2 v, float2 a, float2 b) { return float2(std::min(std::max(v.x, a.x), b.x), std::min(std::max(v.y, a.y), b.y)); }
static float length(float2 a) { return std::sqrt(a.x * a.x + a.y * a.y); }
struct float4 { union { float x, r; }; union { float y, g; }; union { float z, b; }; union { float w, a; }; };
struct uint2 { uint x, y; uint2(uint a, uint b) : x(a), y(b) {} };
struct int2 { int x, y; int2(int v) : x(v), y(v) {} int2(int a, int b) : x(a), y(b) {} explicit int2(float2 v) : x(int(v.x)), y(int(v.y)) {} };
static int2 clamp(int2 v, int2 a, int2 b) { return int2(std::min(std::max(v.x, a.x), b.x), std::min(std::max(v.y, a.y), b.y)); }
static int max(int a, int b) { return std::max(a, b); }
static int min(int a, int b) { return std::min(a, b); }
static uint min(uint a, uint b) { return std::min(a, b); }
static float max(float a, float b) { return std::max(a, b); }
static float min(float a, float b) { return std::min(a, b); }
static float sign(float v) { return v > 0 ? 1.0f : v < 0 ? -1.0f : 0.0f; }
static int ctz(ulong v) { return v ? __builtin_ctzll(v) : 64; }
static int clz(ulong v) { return v ? __builtin_clzll(v) : 64; }
static uint atomic_fetch_add_explicit(atomic_uint *p, uint v, int) { uint was = *p; *p += v; return was; }
static uint atomic_fetch_or_explicit(atomic_uint *p, uint v, int) { uint was = *p; *p |= v; return was; }
namespace coord { enum { pixel }; }
namespace filter { enum { linear }; }
namespace address { enum { clamp_to_zero }; }
namespace access { enum { read = 1 }; }
struct sampler { constexpr sampler(int, int, int) {} };
template <class T, class V> static T as_type(V v) { T t; static_assert(sizeof t == sizeof v, ""); memcpy(&t, &v, sizeof t); return t; }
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
    sed -E 's/\[\[[^]]*\]\]//g; s/([0-9])h/\1f/g' "$tmp/marks.metal" | sed '/^static float4 mk_shown(/,$d'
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
    for (uint y = 0; y < uint(down); y++) for (uint x = 0; x < 120; x++) mk_glance(coarse, a, hint.data(), goes.data(), now, going, bits.data(), uint2{x, y});
    for (uint y = 0; y < uint(down); y++) for (uint x = 0; x < 120; x++) mk_tiles(plane, a, hint.data(), bits.data(), uint2{x, y});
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
    mk_sums(plane, a, now, 0, 0, 1);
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
/usr/bin/clang++ -std=c++17 -O1 -fsanitize=address,undefined -fno-sanitize-recover=all -Wall -Wno-unused-function -Wno-unused-variable "$tmp/marks.cpp" -o "$tmp/marks"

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
static id bound[8];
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
- (void)setBuffer:(id)b offset:(NSUInteger)o atIndex:(NSUInteger)i { assert(b && !o && i < 8); bound[i] = b; }
- (void)setTexture:(id)t atIndex:(NSUInteger)i { (void)t; (void)i; }
- (void)setComputePipelineState:(id)p { (void)p; }
- (void)memoryBarrierWithScope:(MTLBarrierScope)s { (void)s; }
- (void)dispatchThreads:(MTLSize)n threadsPerThreadgroup:(MTLSize)g { (void)g; [grids addObject:[NSString stringWithFormat:@"%lux%lu", (unsigned long)n.width, (unsigned long)n.height]]; }
- (void)dispatchThreadgroups:(MTLSize)n threadsPerThreadgroup:(MTLSize)g { (void)g; [grids addObject:[NSString stringWithFormat:@"%lu groups", (unsigned long)n.width]]; }
- (void)endEncoding { }
@end
static id sized(NSUInteger w, NSUInteger h) { Fake *t = [Fake new]; t.width = w; t.height = h; t.usage = MTLTextureUsageShaderRead; return t; }
// The plane, the picture the motion is of, how wide a tile is and how many rows of them there are (0: such a plane is not looked at). Writes what the steps get.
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
        for (int i = 0; i < MK_STEPS; i++) mk_run[i] = (id)all;
        grids = [NSMutableArray new];
        id const motion = sized(n[2], n[3]);
        // One of the motion's units is 2 pixels across and 3 up.
        const int found = marks_find((id)all, sized(w, h), motion, 2, -3, n[2], n[3], 7, 0);
        assert(found == (rows != 0));
        if (!rows) return 0;
        NSString *grid = [NSString stringWithFormat:@"120x%u", rows];
        assert(([grids isEqual:@[ grid, grid, grid, @"64 groups", @"64x1" ]]));
        assert(asked.size[0] == w && asked.size[1] == h && asked.side == side && asked.down == (int)rows && asked.part == 0.5f && asked.anew);
        assert(asked.view[0] == n[2] && asked.view[1] == n[3] && asked.motion[0] == 2.0f * w / n[2] && asked.motion[1] == -3.0f * h / n[3]);
        assert(mk.hint.length >= 120 * rows && mk.bits.length >= 16 * rows);
        for (int i = 0; i < MK_FLIGHT; i++) assert(mk.goes[i].length >= 120 * rows && mk.going[i].length >= 16 + 64 * 28);
        assert(side * 120 >= w && side * rows >= h && side * (rows - 1) < h);
        fwrite(&asked, sizeof asked, 1, stdout);
        // The picture before is known when it was the one right before this, of a plane as large, and nothing began anew.
        const struct { unsigned w, h, frame; int fresh; unsigned anew; } next[] = { { w, h, 8, 0, 0 }, { w, h, 9, 0, 0 }, { w, h, 11, 0, 1 }, { w, h, 12, 0, 0 }, { w, h, 13, 1, 1 },
            { w, h - 8, 14, 0, 1 }, { w, h - 8, 15, 0, 0 }, { w - 8, h - 8, 16, 0, 1 } };
        for (size_t i = 0; i < sizeof next / sizeof *next; i++) {
            assert(marks_find((id)all, sized(next[i].w, next[i].h), motion, 2, -3, n[2], n[3], next[i].frame, next[i].fresh));
            assert(asked.anew == next[i].anew);
        }
        // What a made picture is drawn by lasts for two more pictures: over the Neural Engine it may be drawn that late. And what is of this picture is the one before's next time.
        id drawn[4], marks[4];
        for (int i = 0; i < 4; i++) {
            assert(marks_find((id)all, sized(w, h), motion, 2, -3, n[2], n[3], 100 + (u64)i, 0));
            drawn[i] = bound[2]; marks[i] = bound[3];
            assert(bound[2] == mk.goes[mk.flight] && bound[4] == mk.going[mk.flight] && (!i || bound[6] == marks[i - 1]));
        }
        assert(drawn[0] != drawn[1] && drawn[1] != drawn[2] && drawn[0] != drawn[2] && drawn[3] == drawn[0]);
    }
}
OBJC
} > "$tmp/ask.m"
/usr/bin/clang -fobjc-arc -Wall -Wno-unused-function -Wno-objc-method-access -I"$bridge" -framework Foundation -framework Metal "$tmp/ask.m" -o "$tmp/ask"

# The interface's planes, each with a size the title renders at, how wide a tile is and how many rows there are: the title's own, as they always were looked at,
# then those of 16:10 and 21:9 (crates/winmac-loader/src/shape.rs). The last is too high.
for plane in "3840 2160 1280 720 32 68" "1920 1080 960 544 16 68" "3840 2400 1280 800 32 75" "5120 2160 1712 720 44 50" "5160 2160 1488 624 44 50" "5184 2160 1296 544 44 50"; do
    # shellcheck disable=SC2086
    "$tmp/ask" $plane > "$tmp/asked"
    "$tmp/marks" < "$tmp/asked"
done
"$tmp/ask" 3840 2440 1280 800 32 0
echo "The marks of made pictures: tests passed"
