// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// Pictures at other times than the middle (WINMAC_FG_PICTURES=3 or 4). AMD's networks make the one in the middle. The others are made of that one, by a step of our own that costs the graphics chip a
// fraction of it: every place of the middle goes on along the way that the first network found for it, to the time asked for, and what is seen there is mixed out of the middle and the real picture that
// is nearer in time. Thin things (a wire, a pole) are smaller than the network's field of ways, so they go along the title's own motion, moved to that time by the plan's own programs.
// Measured on the processor with painted scenes of known truth, at a quarter and at three quarters: 38.0 and 38.2 dB with ten of them, and with twelve more behind a car at 45 to 100 km/h 36.9 and 37.5, or 35.0 and 35.6
// around the car. AMD's own network asked for those times, with three of the twelve: 31.9 dB at a quarter, where this has 32.6.
// Nothing here is AMD's. C++ on top of redstone-net.h.
#pragma once
#include "redstone-net.h"

namespace rsnet {

static const char *const TIMES = R"METAL(
#include <metal_stdlib>
using namespace metal;
struct Between { float t; float close; float real; float unit; };       // unit: a pixel of 1920x1080 in ours
constexpr sampler soft(coord::normalized, address::clamp_to_edge, filter::linear);
#define SIZE float2(RS_W, RS_H)
#define MOVED float2(RS_W / 3, RS_H / 3)
#define SHARED (SIZE / float2((RS_W + 15) / 16 * 16, (RS_H + 15) / 16 * 16))

// The second network says for every fourth pixel how much of each source it takes: 0 and 1 along the title's motion, 2 and 3 along the first network's, 4 what stands still. Here: 0 + 1, 2 + 3, 4.
kernel void rb_shares(const device half *from [[buffer(0)]], texture2d<half, access::write> to [[texture(0)]], uint2 p [[thread_position_in_grid]])
{
    if (p.x >= (RS_W + 15) / 16 * 4 || p.y >= (RS_H + 15) / 16 * 4) return;
    const device half *s = from + ((p.y + 1) * 962 + p.x + 1) * 6;
    to.write(half4(s[0] + s[1], s[2] + s[3], s[4], 0.0h), p);
}

struct Thing { float2 way; float near; bool there; };
// What lands on this place, how far it has come, and how near it is
inline Thing thing(texture2d<uint, access::read> from, float2 at)
{
    const int2 p = clamp(int2(at * MOVED), int2(0), int2(MOVED) - 1);
    const uint2 raw = from.read(uint2(p)).xy;
    Thing x;
    x.there = raw.x != 0x7bff7bffu && raw.y != 0u;
    x.way = x.there ? float2(as_type<half2>(raw.x)) : float2(0.0f);
    x.near = x.there ? as_type<float>(raw.y) : 0.0f;
    return x;
}
inline float2 inside(float2 at) { return clamp(at, float2(0.0f), float2(1.0f)); }
inline float pixels(float2 way) { const float2 v = way * SIZE; return sqrt(v.x * v.x + v.y * v.y); }
inline float ramp(float a, float b, float x) { const float k = clamp((x - a) / (b - a), 0.0f, 1.0f); return k * k * (3.0f - 2.0f * k); }
inline float apart(half3 a, half3 b) { const half3 d = abs(a - b); return float(max(max(d.x, d.y), d.z)); }
// What a difference of 1 in the codes of an SDR picture is here. In the codes of HDR (PQ, with white at 200 cd/m2) it is 1.4 in deep shadow, 0.45 in the middle and 0.25 at white, and still less above it. Calculated; this
// line is within a sixth of it everywhere.
#ifdef RS_PQ
inline float alike(half3 a, half3 b) { const half3 m = max(a, b); return 3.0f * exp(-4.5f * float(max(max(m.x, m.y), m.z))); }
#else
inline float alike(half3, half3) { return 1.0f; }
#endif

// How near a thing is at the time asked for, and where what the picture before shows goes to. The plan's steps that move a picture keep the nearest of all that lands on a place, but by how near it is in the picture it
// comes from. At 100 km/h and 10 pictures a second the road comes 3 m nearer from one to the next: what lies ahead of one's own car in the new picture was behind its bumper until then, and took its place. AMD's networks
// mend that in the middle, and the first picture has none. Whatever stands in the world is told by the camera, and how near it was or will be as well. What moves by itself is taken to go on as before, and what the new
// picture shows there corrects that.
// The camera is State in redstone-glue.h: 16 numbers from the picture before to the new one, 16 from there to the one before that, the size shown, 16 from the new one to the one before, the share of points that agree.
enum { TO_NOW = 0, TO_OLDER = 16, TO_BEFORE = 36, SHARE = 52 };
inline float4 seen_by(constant float *m, float2 at, float near)
{
    const float x = at.x * 2.0f - 1.0f, y = 1.0f - at.y * 2.0f, w = m[3] * x + m[7] * y + m[11] * near + m[15];
    return float4((m[0] * x + m[4] * y + m[8] * near + m[12]) / w * 0.5f + 0.5f, 0.5f - (m[1] * x + m[5] * y + m[9] * near + m[13]) / w * 0.5f, (m[2] * x + m[6] * y + m[10] * near + m[14]) / w, w);
}
inline uint2 cell_of(float2 at) { return uint2(clamp(int2(at * MOVED), int2(0), int2(MOVED) - 1)); }
inline bool inside_it(float2 at) { return all(at >= 0.0f) && all(at <= 1.0f); }
// Near is one over the distance, and the distance goes evenly. How near a thing is at t, by how near it was and is.
inline float near_at(float before, float now, float t) { const float d = (1.0f - t) * now + t * before; return before > 0.0f && now > 0.0f && d > 0.0f ? before * now / d : max(before, now); }
// And back: how near it is in both pictures (x: before, y: now), by how near it is at t and in the one it comes from.
inline float2 ends(float then, float own, bool from_now, float t)
{
    const float far = 1.0f / max(then, 1e-7f), one = 1.0f / max(own, 1e-7f), other = from_now ? (far - t * one) / (1.0f - t) : (far - (1.0f - t) * one) / t;
    const float near = other > 0.0f ? 1.0f / other : own;
    return from_now ? float2(near, own) : float2(own, near);
}
// Whether what goes from here to there is the same thing: as near, give or take a quarter.
inline bool like(float a, float b) { return a > 0.75f * b && a < 1.33f * b; }
// The nearest thing in the cells around: right beside a near thing a cell has that one's motion already, and still its own depth.
inline float front(texture2d<float, access::read> depth, uint2 p)
{
    float most = 0.0f;
    for (int k = 0; k < 9; k++) most = max(most, depth.read(uint2(clamp(int2(p) + int2(k % 3 - 1, k / 3 - 1), int2(0), int2(MOVED) - 1))).x);
    return most;
}
// Out: how near both pictures' things are at t, and by which way back the ones of the picture before go (x, y). z, w: whether what the picture before and the new one show there moves by itself, and by a lot: a car, a person.
kernel void rb_depths(texture2d<float, access::read> motion_before [[texture(0)]], texture2d<float, access::read> depth_before [[texture(1)]], texture2d<float, access::read> motion_now [[texture(2)]],
    texture2d<float, access::read> depth_now [[texture(3)]], texture2d<float, access::read> motion_back [[texture(4)]], texture2d<float, access::write> near_before [[texture(5)]],
    texture2d<float, access::write> near_now [[texture(6)]], texture2d<float, access::write> way_back [[texture(7)]], constant float *camera [[buffer(0)]], constant Between &c [[buffer(1)]],
    uint2 p [[thread_position_in_grid]])
{
    if (any(p >= uint2(MOVED))) return;
    const float2 at = (float2(p) + 0.5f) / MOVED;
    const bool found = camera[SHARE] >= 0.3f;            // without a camera nobody can say who moves by itself
    bool own_now = false, own_before = false;
    // The new picture: what stands in the world, and the rest by what the picture before shows where it came from. The plan allows two pixels whatever the speed. But a cell's motion is that of its nearest pixel, so with
    // 200 pixels from one picture to the next it is off by more, and the road was lost.
    {
        const float2 m = motion_now.read(p).xy;
        const float near = max(depth_now.read(p).x, 0.0f);
        float was = near;
        if (all(isfinite(m)) && m.x < 60000.0f) {
            const float4 q = seen_by(camera + TO_BEFORE, at, near);
            const float2 from = at + m;
            const float goes = pixels(m), room = 2.0f * c.unit + 0.03f * goes;
            float away = q.w > 0.0f ? pixels(q.xy - from) : 1e6f;
            if (away > room) {
                const float4 f = seen_by(camera + TO_BEFORE, at, front(depth_now, p));
                if (f.w > 0.0f) away = min(away, pixels(f.xy - from));
            }
            own_now = found && away > 4.0f * c.unit + 0.12f * goes;
            if (away <= room && q.w > 0.0f) was = max(q.z, 0.0f);
            else if (inside_it(from)) { const float there = depth_before.read(cell_of(from)).x; if (like(there, near)) was = there; }
        }
        near_now.write(float4(near_at(was, near, c.t), 0.0f, 0.0f, 1.0f), p);
    }
    // The picture before. Its own motion says where a thing came from. Its camera counts only where the one of both pictures is known. Where one is not, its numbers say that nothing moves (the identity), and the whole world
    // or, in the first picture after a pause, what stands still on the screen would have been taken for something that does as the camera says.
    constant float *const w = camera + TO_OLDER;
    const bool both = found && !(w[0] == 1.0f && w[5] == 1.0f && w[10] == 1.0f && w[15] == 1.0f && w[3] == 0.0f && w[7] == 0.0f && w[11] == 0.0f && w[12] == 0.0f && w[13] == 0.0f && w[14] == 0.0f);
    const float near = max(depth_before.read(p).x, 0.0f);
    const float2 older = motion_before.read(p).xy;
    float2 back = motion_back.read(p).xy;
    float will = near;
    const float4 o = seen_by(camera + TO_OLDER, at, near), q = seen_by(camera + TO_NOW, at, near);
    const float went = pixels(older), room = 2.0f * c.unit + 0.03f * went;
    float away = both && o.w > 0.0f && q.w > 0.0f ? pixels(o.xy - (at + older)) : 1e6f;
    float2 to = q.xy;
    if (both && away > room) {
        const float most = front(depth_before, p);
        const float4 f = seen_by(camera + TO_OLDER, at, most), g = seen_by(camera + TO_NOW, at, most);
        const float other = f.w > 0.0f && g.w > 0.0f ? pixels(f.xy - (at + older)) : 1e6f;
        if (other < away) { away = other; to = g.xy; }
    }
    own_before = both && away > 4.0f * c.unit + 0.12f * went;
    if (away <= room) {
        if (q.w > 0.0f) will = max(q.z, 0.0f);
        back = at - to;
    } else {
        // It moves by itself. Three steps find the place of the new picture whose way leads here.
        const float2 first = all(isfinite(older)) && older.x < 60000.0f ? -older : float2(0.0f);
        float2 go = first;
        bool known = false;
        for (int k = 0; k < 3; k++) {
            if (!inside_it(at + go)) break;
            const uint2 there = cell_of(at + go);
            const float now = depth_now.read(there).x;
            const float2 m = motion_now.read(there).xy;
            if (!like(now, near) || !(m.x < 60000.0f)) break;
            known = true;
            will = now;
            if (pixels(-m - go) < 0.3f * c.unit) break;
            go = -m;
        }
        if (known) back = -go;
        else {
            // The plan's own answer, where what lies there now can be it.
            const float2 there = at - back;
            const float now = back.x < 60000.0f && inside_it(there) ? depth_now.read(cell_of(there)).x : 0.0f;
            if (like(now, near) && pixels(-back - first) < 0.25f * pixels(first) + 12.0f * c.unit) will = now;
            else back = -first;
        }
    }
    near_before.write(float4(near_at(near, will, c.t), 0.0f, 0.0f, 1.0f), p);
    way_back.write(float4(back, own_before ? 1.0f : 0.0f, own_now ? 1.0f : 0.0f), p);
}

kernel void rb_between(texture2d<half> before [[texture(0)]], texture2d<half> now [[texture(1)]], texture2d<float> way_before [[texture(2)]], texture2d<float> way_now [[texture(3)]],
    texture2d<uint, access::read> half_before [[texture(4)]], texture2d<uint, access::read> half_now [[texture(5)]], texture2d<half> middle [[texture(6)]], texture2d<half> shares [[texture(7)]],
    texture2d<uint, access::read> moved_before [[texture(8)]], texture2d<uint, access::read> moved_now [[texture(9)]], texture2d<half, access::write> to [[texture(10)]],
    constant Between &c [[buffer(0)]], uint2 p [[thread_position_in_grid]])
{
    if (p.x >= RS_W || p.y >= RS_H) return;
    const float2 at = (float2(p) + 0.5f) / SIZE;
    const bool back = c.t < 0.5f;                        // the real picture nearer in time is the one before
    const float gone = abs(1.0f - 2.0f * c.t);           // how much of the way from the middle to that one is behind it by then
#define NEAR(u) (back ? before : now).sample(soft, inside(u), level(0)).xyz
#define OTHER(u) (back ? now : before).sample(soft, inside(u), level(0)).xyz
#define WAY(u) (back ? way_before : way_now).sample(soft, (u), level(0)).xy
#define OTHER_WAY(u) (back ? way_now : way_before).sample(soft, (u), level(0)).xy

    // Which place of the middle has come here by then: the one whose way leads here. Four steps find it, except where two things part.
    float2 from = at, way = WAY(at);
    for (int k = 0; k < 4; k++) {
        from = inside(at - gone * way);
        way = WAY(from);
    }
    const bool found = pixels(from + gone * way - at) < c.close;
    const float2 nearer = from + way;                    // the same place in the real picture nearer in time
    half3 seen, there = half3(0.0h), shown = half3(0.0h);
    float share;
    bool gone_out = false;
    if (found) {
        there = NEAR(nearer);
        shown = middle.sample(soft, from, level(0)).xyz;
        gone_out = any(nearer < 0.0f) || any(nearer > 1.0f);
        seen = mix(shown, there, gone_out ? 0.0h : half(c.real));
        share = max(float(shares.sample(soft, from * SHARED, level(0)).y), 0.02f);
    } else {                                             // Two things part here, and what comes out between them is what lies behind both: it is in the nearer picture, and goes with the farther one.
        const float2 other = inside(at - gone * way), other_way = WAY(other);
        const float one = max(thing(half_before, from).near, thing(half_now, from).near), two = max(thing(half_before, other).near, thing(half_now, other).near);
        seen = NEAR(at + (1.0f - gone) * (two < one ? other_way : way));
        share = 0.05f;
    }

    // What is here by then along the title's own motion. V: its way from the picture before to the new one.
    const Thing a = thing(moved_before, at), b = thing(moved_now, at);
    if (a.there || b.there) {
        const bool first = a.there && (!b.there || a.near > b.near * 1.02f);
        const float2 V = first ? a.way / c.t : -b.way / (1.0f - c.t);
        const float2 then = at + (0.5f - c.t) * V, real = back ? at - c.t * V : at + (1.0f - c.t) * V;
        // Mostly both ways are the same one.
        if (!found || pixels(then - from) > 0.3f * c.unit || pixels(real - nearer) > 0.3f * c.unit) {
            const Thing m0 = thing(half_before, then), m1 = thing(half_now, then);
            const float miss = min(m0.there ? pixels(m0.way * 2.0f - V) : 1e6f, m1.there ? pixels(m1.way * 2.0f + V) : 1e6f);
            const float same = 1.0f - ramp(2.0f * c.unit, 6.0f * c.unit, miss);          // the middle shows the same thing there
            const bool shown_there = all(then >= 0.0f) && all(then <= 1.0f);             // and shows that place at all: at the border it may have come in only later, or gone out before
            float mine = max(float(shares.sample(soft, inside(then) * SHARED, level(0)).x), 0.0f);
            const bool sees = back ? a.there : b.there;                                  // the real picture nearer in time shows it as well
            if (sees) {
                // Where the middle shows something else, what is here by then is covered there, or got lost. Then the real picture has it alone, and the shares of that place are about the other thing.
                mine = mix(0.4f, mine, same);
                if (found) seen = mix(shown, there, gone_out ? 0.0h : half(mix(1.0f, c.real, same)));
            } else mine *= max(same, 0.3f);
            const half3 own = NEAR(real);
            half3 halfway = middle.sample(soft, inside(then), level(0)).xyz;
            if (a.there && b.there && pixels(V + b.way / (1.0f - c.t)) < 4.0f * c.unit) {
                // Both real pictures have it, so the middle shows what one of them does or something between. Anything else is a crumb of the network's, or a wire that has grown pale.
                const half3 far = OTHER(back ? at + (1.0f - c.t) * V : at - c.t * V);
                halfway = clamp(halfway, min(own, far), max(own, far));
                // Something that slides over it (a shadow, a light) does not move with it. Then both real pictures differ along this way, and less so along the network's. A wire differs along its own way
                // too, as it lies between two pixels in one of them, but by little of what is between wire and sky. A shadow differs by all of what the two ways show here. Without that the wires had holes.
                if (found) {
                    const float unlike = alike(own, far), worse = apart(own, far) - apart(there, OTHER(from + OTHER_WAY(from)));
                    const bool one_thing = pixels(a.way / c.t + b.way / (1.0f - c.t)) < 4.0f * c.unit;
                    mine *= 1.0f - ramp(0.02f * unlike, 0.10f * unlike, worse) * (one_thing ? ramp(0.3f, 0.6f, worse / max(apart(own, there), 0.01f * unlike)) : 1.0f);
                }
            }
            // The road goes on under the shadow of a car, and the shadow stays beside the car. So a place of the road takes the light along that it had in the picture before, and the new one shows it otherwise or not at
            // all. Then the network's way is right where all three pictures look alike along it. Told by the light around and not by one point: a wire is thinner than that. (At three quarters nothing gains by it.)
            if (back && found && apart(own, there) > 0.02f * alike(own, there)) {
                const float2 onward = at + (1.0f - c.t) * V, further = from + OTHER_WAY(from);
                const bool twice = a.there && b.there;
                half3 o = own, n = there, m = shown, x = OTHER(further), f = twice ? OTHER(onward) : own;
                for (int k = 0; k < 4; k++) {
                    const float2 beside = float2(k % 2 ? 5.0f : -5.0f, k / 2 ? 5.0f : -5.0f) * c.unit / SIZE;
                    o += NEAR(real + beside);
                    n += NEAR(nearer + beside);
                    m += middle.sample(soft, inside(from + beside), level(0)).xyz;
                    x += OTHER(further + beside);
                    if (twice) f += OTHER(onward + beside);
                }
                const float unlike = 5.0f * alike(o / 5.0h, n / 5.0h), light = apart(o, n), agree = max(apart(n, x), apart(n, m)), again = twice ? apart(o, f) : light;
                mine *= 1.0f - ramp(1.0f, 2.0f, light / (agree + 0.025f * unlike)) * ramp(0.3f, 0.7f, again / max(light, 0.001f));
            }
            const half3 along = mix(own, halfway, half(!shown_there ? 0.0f : sees ? same * (1.0f - c.real) : max(same, 0.5f)));
            seen = half3((float3(seen) * share + float3(along) * mine) / (share + mine));
        }
    }

    // What stands still on the picture, whatever moves behind it.
    const half still = clamp(shares.sample(soft, at * SHARED, level(0)).z, 0.0h, 1.0h);
    if (still > 0.0h) seen = mix(seen, mix(before.read(p).xyz, now.read(p).xyz, half(c.t)), still);
    to.write(half4(seen, 1.0h), p);
}

// Whether something else is over it: as near or nearer, and it goes another way altogether, as one's own car does ahead of the road. `there`: how near what is there is, `goes`: its way the other way round.
inline bool over_it(float there, float2 goes, float near, float2 V, float unit) { return there >= 0.90f * near - 0.0006f && goes.x < 60000.0f && pixels(goes + V) > 6.0f * unit + 0.25f * pixels(V); }
// Whether it is the very thing that goes the way V: as near and with that way. How near a flat thing is grows evenly over the picture, so what is far off has room for a cell or two.
inline bool goes_along(float there, float2 goes, float near, float2 V, float unit)
{
    return abs(there - near) < 0.10f * max(there, near) + 0.0006f && goes.x < 60000.0f && pixels(goes + V) < 2.0f * unit + 0.05f * pixels(V);
}

// The first of several made pictures, without the networks (WINMAC_FG_QUICK=1): while they still run it can be on the screen. It goes by the title's own motion alone, moved to that time by the plan's own programs, and knows no other
// (a shadow, a light, water). Measured like the one above: 37.2 dB at a quarter with the painted scenes, AMD's own network asked for that time 35.5. Twelve more follow a car at 45 to 100 km/h: 36.1 dB, and 33.2 around the
// car. That was 34.4 and 29.4 while the road went over the bumper and the tail lights came twice (rb_depths).
kernel void rb_first(texture2d<half> before [[texture(0)]], texture2d<half> now [[texture(1)]], texture2d<float, access::read> depth_before [[texture(2)]], texture2d<float, access::read> depth_now [[texture(3)]],
    texture2d<float, access::read> way_back [[texture(4)]], texture2d<float, access::read> motion_now [[texture(5)]], texture2d<uint, access::read> moved_before [[texture(8)]], texture2d<uint, access::read> moved_now [[texture(9)]],
    texture2d<half, access::write> to [[texture(10)]], constant Between &c [[buffer(0)]], uint2 p [[thread_position_in_grid]])
{
    if (p.x >= RS_W || p.y >= RS_H) return;
    const float2 at = (float2(p) + 0.5f) / SIZE, cell = 1.0f / MOVED;
    const bool back = c.t < 0.5f;
#define BEFORE(u) before.sample(soft, inside(u), level(0)).xyz
#define NOW(u) now.sample(soft, inside(u), level(0)).xyz
    // What may be here: all that lands on this cell or on one beside it. The cells are three pixels wide, so a wire's edge lies in the next one. What looks alike in both pictures is it.
    const float2 around[5] = { float2(0.0f), float2(-0.75f, -0.75f), float2(0.75f, -0.75f), float2(-0.75f, 0.75f), float2(0.75f, 0.75f) };
    float2 ways[8], way = float2(0.0f);
    int n = 0;
    float near = 0.0f, best = 1e9f, off = 1e9f;          // off: how far apart both pictures are along `way`
    bool both = true, first = true;                      // both pictures show that place; the one before does
    half3 was = half3(0.0h), is = half3(0.0h);
    Thing a0, b0;
    for (int k = 0; k < 5; k++) {
        const Thing a = thing(moved_before, at + around[k] * cell), b = thing(moved_now, at + around[k] * cell);
        if (!k) { a0 = a; b0 = b; }
        for (int side = 0; side < 2; side++) {
            const Thing x = side ? b : a;
            if (!x.there || n >= 8) continue;
            const float2 V = side ? -x.way / (1.0f - c.t) : x.way / c.t;
            bool known = false;
            for (int i = 0; i < n; i++) known = known || pixels(ways[i] - V) < 0.4f * c.unit;
            if (known) continue;
            ways[n++] = V;
            const float2 u0 = at - c.t * V, u1 = at + (1.0f - c.t) * V;
            const bool on0 = inside_it(u0), on1 = inside_it(u1);
            if (!on0 && !on1) continue;
            const half3 p0 = BEFORE(u0), p1 = NOW(u1);
            bool in0 = on0, in1 = on1;                   // each picture shows it there: not outside, and nothing over it
            float d = on0 && on1 ? apart(p0, p1) / alike(p0, p1) : 0.04f, more = k ? 0.02f : 0.0f;
            // Only where one of the two moves by itself. Leaves, fences and wires over a wall stand still like the wall: a cell of three pixels says too little about those, and how alike both ends look says more.
            const uint2 source = cell_of(at + around[k] * cell - x.way), c0 = cell_of(u0), c1 = cell_of(u1);
            const float4 mine = way_back.read(source), w0 = way_back.read(c0), w1 = way_back.read(c1);
            const bool own = (side ? mine.w : mine.z) != 0.0f, ask0 = on0 && (own || w0.z != 0.0f), ask1 = on1 && (own || w1.w != 0.0f);
            if (ask0 || ask1) {
                const float2 near_it = ends(x.near, (side ? depth_now : depth_before).read(source).x, side, c.t), goes = motion_now.read(c1).xy;
                if (ask0) in0 = !over_it(depth_before.read(c0).x, w0.xy, near_it.x, V, c.unit);
                if (ask1) in1 = !over_it(depth_now.read(c1).x, goes, near_it.y, V, c.unit);
                if (!in0 && !in1) {
                    // Under the same thing in both: it is not here. Otherwise the cells say nothing of use.
                    if (!on0 || !on1 || pixels(w0.xy - goes) < 3.0f * c.unit + 0.10f * pixels(w0.xy)) continue;
                    in0 = in1 = true;
                    more += 0.06f;
                } else if (on0 && on1 && in0 != in1) d = min(d, 0.18f);
            }
            // What is nearer may look a little less alike.
            if (d + more - (x.near > near * 1.02f ? 0.02f : near > x.near * 1.02f ? -0.02f : 0.0f) >= best) continue;
            best = d + more;
            near = x.near;
            off = d;
            way = V;
            both = in0 && in1;
            first = in0;
            was = in0 ? p0 : p1;
            is = in1 ? p1 : p0;
        }
        if (best < 0.01f) break;                         // nothing beside it can be more alike
    }
    half3 seen;
    if (best < 1e8f) {
        // Alike: both count, by how near they are in time. Not alike: only one of them has it, or something slides over it. Then the one that has it is right, or the one nearer in time.
        const bool in_before = a0.there && pixels(a0.way / c.t - way) < 1.5f * c.unit, in_now = b0.there && pixels(b0.way / (1.0f - c.t) + way) < 1.5f * c.unit;
        const float one = in_before == in_now ? (back ? min(c.t, 0.12f) : max(c.t, 0.88f)) : in_before ? 0.0f : 1.0f;
        seen = mix(was, is, half(mix(c.t, one, ramp(0.03f, 0.25f, off))));
        // Neither, but this very place of the picture looks alike in both, and as one of them has it: what lies over it stands still on the picture (the shadow of the car that the camera follows).
        if (both && off > 0.03f) {
            const half3 s0 = before.read(p).xyz, s1 = now.read(p).xyz, s = mix(s0, s1, half(c.t));
            const float unlike = alike(was, is), still = apart(s0, s1) / unlike;
            if (still < min(0.5f * off, 0.06f)) {
                const float d0 = apart(s, was), d1 = apart(s, is);
                if (min(d0, d1) < 0.4f * off * unlike) seen = d0 < d1 ? was : is;
            }
        }
        // Only one of them shows it, and what is there stays there on the picture, as what is here does: the same shadow again. It does not come along.
        if (!both) {
            const float2 u = first ? at - c.t * way : at + (1.0f - c.t) * way;
            const half3 s0 = before.read(p).xyz, s1 = now.read(p).xyz;
            const float moves = 0.6f * min(apart(s0, seen), apart(s1, seen));
            if (apart(s0, s1) < moves && apart(BEFORE(u), NOW(u)) < moves) seen = mix(s0, s1, half(c.t));
        }
    } else {
        // Nothing lands here: what lies behind comes out. It goes with the farthest thing around.
        float far = 1e9f;
        float2 beside = at, step = float2(0.0f);
        bool from_now = false;
        for (int r = 2; r <= 8 && far > 1e8f; r *= 2) for (int k = 0; k < 8; k++) {
            const float2 to_there = float2(k == 0 || k == 4 || k == 5 ? 1.0f : k == 1 || k == 6 || k == 7 ? -1.0f : 0.0f, k == 2 || k == 4 || k == 6 ? 1.0f : k == 3 || k == 5 || k == 7 ? -1.0f : 0.0f) * float(r) * cell;
            if (!inside_it(at + to_there)) continue;
            const Thing a = thing(moved_before, at + to_there), b = thing(moved_now, at + to_there);
            if (a.there && a.near < far) { far = a.near; way = a.way / c.t; step = a.way; beside = at + to_there; from_now = false; }
            if (b.there && b.near < far) { far = b.near; way = -b.way / (1.0f - c.t); step = b.way; beside = at + to_there; from_now = true; }
        }
        // Along that way there is mostly what hid it: one's own car, once more beside itself. So it counts only if it is as far away and goes that way.
        const float2 u0 = at - c.t * way, u1 = at + (1.0f - c.t) * way;
        const float2 near_it = far < 1e8f ? ends(far, (from_now ? depth_now : depth_before).read(cell_of(beside - step)).x, from_now, c.t) : float2(0.0f);
        const uint2 c0 = cell_of(u0), c1 = cell_of(u1);
        const bool a = far < 1e8f && inside_it(u0) && goes_along(depth_before.read(c0).x, way_back.read(c0).xy, near_it.x, way, c.unit),
                   b = far < 1e8f && inside_it(u1) && goes_along(depth_now.read(c1).x, motion_now.read(c1).xy, near_it.y, way, c.unit);
        if (a || b) {
            const half3 p0 = BEFORE(u0), p1 = NOW(u1);
            seen = a && b ? (apart(p0, p1) < 0.07f * alike(p0, p1) ? mix(p0, p1, half(c.t)) : back ? p0 : p1) : a ? p0 : p1;
        } else {
            // Then what stands at this very place of the picture, where that is what lies behind as well: whatever is nearer there in one of them has gone or is yet to come.
            const half3 s0 = before.read(p).xyz, s1 = now.read(p).xyz;
            const float d0 = depth_before.read(cell_of(at)).x, d1 = depth_now.read(cell_of(at)).x, room = 0.05f * max(d0, d1) + 0.0004f;
            seen = d0 > d1 + room ? s1 : d1 > d0 + room ? s0 : apart(s0, s1) < 0.07f * alike(s0, s1) ? mix(s0, s1, half(c.t)) : back ? s0 : s1;
            // And where both show something nearer: what is right beside it.
            if (min(d0, d1) > 1.25f * far + 0.001f) seen = from_now ? NOW(beside + (1.0f - c.t) * way) : BEFORE(beside - c.t * way);
        }
    }
    // The title's displays: the same pattern at the same place in both pictures, whatever moves behind it. A pattern, because sky or a wall looks the same there as well.
    if (pixels(way) > 1.5f * c.unit) {
        const half3 s0 = before.read(p).xyz, s1 = now.read(p).xyz;
        const float unlike = alike(s0, s1);
        if (apart(s0, s1) < 0.012f * unlike && apart(s0, seen) > 0.03f * unlike) {
            float most = 0.0f;
            half3 low = s0, high = s0;
            for (int k = 0; k < 8; k++) {
                const int2 o = int2(k < 3 ? -2 : k < 5 ? 0 : 2, k == 0 || k == 3 || k == 5 ? -2 : k == 1 || k == 6 ? 0 : 2);
                const uint2 q = uint2(clamp(int2(p) + o, int2(0), int2(RS_W, RS_H) - 1));
                const half3 q0 = before.read(q).xyz, q1 = now.read(q).xyz;
                most = max(most, apart(q0, q1));
                low = min(low, q0);
                high = max(high, q0);
            }
            if (most < 0.02f * unlike && apart(low, high) > 0.08f * unlike) seen = mix(s0, s1, half(c.t));
        }
    }
    to.write(half4(seen, 1.0h), p);
}
)METAL";

// What the step has of its own, for one net.
struct Times {
    __strong id<MTLComputePipelineState> shares = nil, between = nil, first = nil, depths = nil;
    __strong id<MTLTexture> moved[2] = { nil, nil }, taken = nil;
    __strong id<MTLTexture> near[2] = { nil, nil }, way = nil;       // how near both pictures' things are at that time, and which way the ones of the picture before go (rb_depths)
    std::vector<Step> move[2];                   // the plan's steps that move the picture before (0) and the new one (1) to the middle. Here they move them to another time
    std::vector<uint8_t> amount[2];              // their numbers, and at AMOUNT the part of the motion they go
    uint16_t before = 0, now = 0, half_before = 0, half_now = 0, scratch = 0;
    uint16_t motion[2] = { 0, 0 }, depth[2] = { 0, 0 }, back = 0;     // the title's motion and depth in the picture before (0) and the new one (1), and the plan's own way back
};
enum { AMOUNT = 16, SHARES_ROW = 962 * 12, CAMERA_BYTES = 216 };      // CAMERA_BYTES: State in redstone-glue.h

// Everything that can fail. Not where pictures are waited for: it compiles.
inline std::shared_ptr<Times> times_open(const RSNet *net, std::string &why)
{
    @autoreleasepool {
        const Plan &plan = net->plan;
        const auto none = [&](const std::string &what) { why = what; return std::shared_ptr<Times>(); };
        const std::vector<std::string> textures = texture_names(plan), buffers = buffer_names(plan);
        auto t = std::make_shared<Times>();
        const auto named = [&](const std::vector<std::string> &all, const char *name, uint16_t &to) { const int i = find(all, name); to = uint16_t(std::max(i, 0)); return i >= 0; };
        if (!named(textures, "flow_before", t->before) || !named(textures, "flow_now", t->now) || !named(textures, "splat_before", t->half_before) || !named(textures, "splat_now", t->half_now) ||
            !named(textures, "motion_before", t->motion[0]) || !named(textures, "motion_now", t->motion[1]) || !named(textures, "depth_before", t->depth[0]) || !named(textures, "depth_now", t->depth[1]) ||
            !named(textures, "motion_back", t->back) || !named(buffers, "scratch", t->scratch)) return none("the plan names its pictures otherwise");
        if (net->buffers[t->scratch].length < ((plan.h + 15) / 16 * 4 + 1) * SHARES_ROW) return none("the plan keeps its shares elsewhere");
        const Picture *picture = nullptr;
        for (const Picture &p : plan.textures) if (p.name == "splat_now") picture = &p;
        if (!picture || picture->format != MTLPixelFormatRG32Uint || picture->w != plan.w / 3 || picture->h != plan.h / 3) return none("the plan moves pictures otherwise");
        for (const uint16_t i : { t->motion[0], t->motion[1], t->depth[0], t->depth[1], t->back })
            if (net->textures[i].width != picture->w || net->textures[i].height != picture->h) return none("the plan keeps motion and depth at another size");

        // The plan's own steps that move a picture to the middle, one group for each: what empties the place, and all that go by the numbers of that move.
        for (int side = 0; side < 2; side++) {
            const int numbers = find(plan.const_names, side ? "splat_half" : "splat_back");
            const uint16_t place = side ? t->half_now : t->half_before;
            const std::vector<Step> &all = net->way.steps;
            size_t first = all.size(), last = 0;
            for (size_t i = 0; i < all.size() && numbers >= 0; i++) for (const Bind &b : all[i].binds) if (b.kind == Const && b.which == numbers) { first = std::min(first, i); last = i; }
            const auto writes = [&](size_t i) { for (const Bind &b : all[i].binds) if (b.kind == Texture && b.which == place) return true; return false; };
            if (first == all.size() || first == 0 || last + 1 >= all.size()) return none("the plan has no steps that move a picture");
            if (!writes(last)) last++;           // for M1 and M2 one more takes the result out of a buffer
            if (!writes(last)) return none("the plan moves a picture elsewhere");
            t->move[side].assign(all.begin() + long(first) - 1, all.begin() + long(last) + 1);
            bool empties = writes(first - 1);
            for (const Bind &a : all[first - 1].binds) for (const Bind &b : all[first].binds) empties = empties || (a.kind == Buffer && b.kind == Buffer && a.which == b.which);
            if (!empties) return none("the plan does not empty the place a picture is moved to");
            for (const Step &s : t->move[side]) {
                if (s.how != Groups || s.when != Always || s.jitter >= 0) return none("the plan moves a picture in another way");
                for (const Bind &b : s.binds) if (b.kind == Frame || (b.kind == Const && b.which != numbers)) return none("the plan moves a picture by more numbers");
            }
            // They go by this motion and this depth, and here by those of rb_depths instead.
            bool goes = false, deep = false;
            for (const Step &s : t->move[side]) for (const Bind &b : s.binds) if (b.kind == Texture) { goes = goes || b.which == (side ? t->motion[1] : t->back); deep = deep || b.which == t->depth[side]; }
            if (!goes || !deep) return none("the plan moves a picture by another motion");
            t->amount[side] = plan.consts[size_t(numbers)];
            float half = 0;
            if (t->amount[side].size() < AMOUNT + sizeof half) return none("the plan has other numbers for a move");
            memcpy(&half, t->amount[side].data() + AMOUNT, sizeof half);
            if (half != 0.5f) return none("the plan does not move a picture to the middle");
        }

        const auto texture = [&](MTLPixelFormat format, unsigned w, unsigned h, MTLTextureUsage more, NSString *label) {
            MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:format width:w height:h mipmapped:NO];
            d.usage = MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite | more;
            d.storageMode = MTLStorageModePrivate;
            id<MTLTexture> made = [net->device newTextureWithDescriptor:d];
            made.label = label;
            return made;
        };
        for (int side = 0; side < 2; side++)
            t->moved[side] = texture(picture->format, picture->w, picture->h, picture->atomic ? MTLTextureUsageShaderAtomic : 0, side ? @"Redstone now, at another time" : @"Redstone before, at another time");
        t->taken = texture(MTLPixelFormatRGBA16Float, (plan.w + 15) / 16 * 4, (plan.h + 15) / 16 * 4, 0, @"Redstone shares");
        for (int side = 0; side < 2; side++) t->near[side] = texture(MTLPixelFormatR32Float, picture->w, picture->h, 0, side ? @"Redstone near now" : @"Redstone near before");
        t->way = texture(MTLPixelFormatRGBA16Float, picture->w, picture->h, 0, @"Redstone way back");
        if (!t->moved[0] || !t->moved[1] || !t->taken || !t->near[0] || !t->near[1] || !t->way) return none("no memory for the pictures at other times");
        MTLCompileOptions *options = [MTLCompileOptions new];
        options.mathMode = MTLMathModeRelaxed;
        NSMutableDictionary *macros = [@{ @"RS_W": @(plan.w), @"RS_H": @(plan.h) } mutableCopy];
        if (net->format == MTLPixelFormatRGBA16Float) macros[@"RS_PQ"] = @1;
        options.preprocessorMacros = macros;
        NSError *error = nil;
        id<MTLLibrary> library = [net->device newLibraryWithSource:@(TIMES) options:options error:&error];
        const auto program = [&](NSString *name) -> id<MTLComputePipelineState> {
            id<MTLFunction> f = [library newFunctionWithName:name];
            return f ? [net->device newComputePipelineStateWithFunction:f error:&error] : nil;
        };
        t->shares = program(@"rb_shares");
        t->between = program(@"rb_between");
        t->first = program(@"rb_first");
        t->depths = program(@"rb_depths");
        for (id<MTLComputePipelineState> p : { t->shares, t->between, t->first, t->depths })
            if (!p || p.maxTotalThreadsPerThreadgroup < 64) return none("the step for pictures at other times was not made: " + (p ? std::string("this chip runs too few threads at once") : string_of(error)));
        return t;
    }
}

// Puts the picture at `t` between the two real ones of the last rs_encode (or of the last act 0, when act 2 is behind it) into `commands`. false: nothing was put in (`wrong`).
// middle nil: the one without the networks. It needs no more than what the plan has ahead of them, so it may stand right behind act 0. camera: State in redstone-glue.h, as act 0 left it. nil: nobody knows it.
inline bool times_put(const RSNet *net, const Times &times, id<MTLCommandBuffer> commands, float t, id<MTLTexture> before, id<MTLTexture> now, id<MTLTexture> middle, id<MTLTexture> to, id<MTLBuffer> camera,
                      id<MTLFence> fence, const char *&wrong)
{
    const auto refuse = [&](const char *what) { wrong = what; return false; };
    const Plan &plan = net->plan;
    const MTLTextureUsage read = MTLTextureUsageShaderRead;
    if (!(t > 0.01f && t < 0.99f)) return refuse("not a time between two pictures");
    if (net->history < 2) return refuse("there is no picture between");
    if (!commands || commands.device != net->device || commands.status >= MTLCommandBufferStatusCommitted) return refuse("no open command buffer of this chip");
    if (to == before || to == now || !texture_fits(before, net->device, net->format, plan.w, plan.h, read) || !texture_fits(now, net->device, net->format, plan.w, plan.h, read) ||
        (middle && (to == middle || !texture_fits(middle, net->device, net->format, plan.w, plan.h, read))) || !texture_fits(to, net->device, net->format, plan.w, plan.h, MTLTextureUsageShaderWrite))
        return refuse("a picture of another size, format or use");
    if (camera && (camera.device != net->device || camera.length < CAMERA_BYTES)) return refuse("the camera has too few bytes");
    id<MTLComputeCommandEncoder> e = [commands computeCommandEncoder];
    if (!e) return refuse("the command buffer takes no more work");
    e.label = middle ? @"Redstone, at another time" : @"Redstone, without the networks";
    if (fence) [e waitForFence:fence];
    if (middle) {
        [e setComputePipelineState:times.shares];
        [e setBuffer:net->buffers[times.scratch] offset:0 atIndex:0];
        [e setTexture:times.taken atIndex:0];
        [e dispatchThreads:MTLSizeMake(times.taken.width, times.taken.height, 1) threadsPerThreadgroup:MTLSizeMake(8, 8, 1)];
    }
    // This picture's motion and depth have changed places with the ones before for the next picture (passed), and are found there.
    const auto swapped = [&](uint16_t which) {
        for (const auto &pair : plan.swaps) { if (which == pair.first) return pair.second; if (which == pair.second) return pair.first; }
        return which;
    };
    const float unit = float(plan.h) / 1080;
    const float numbers[4] = { t, 1.5f * unit, 0.65f, unit };
    // Behind the middle the plan's own order of what is nearer does: what the new picture shows is right there. (Measured: no difference at three quarters.)
    const bool ours = !middle || t < 0.5f;
    if (ours) {
        [e setComputePipelineState:times.depths];
        const uint16_t from[5] = { times.motion[0], times.depth[0], times.motion[1], times.depth[1], times.back };
        for (NSUInteger i = 0; i < 5; i++) [e setTexture:net->textures[swapped(from[i])] atIndex:i];
        [e setTexture:times.near[0] atIndex:5];
        [e setTexture:times.near[1] atIndex:6];
        [e setTexture:times.way atIndex:7];
        if (camera) [e setBuffer:camera offset:0 atIndex:0];
        else {
            float rest[CAMERA_BYTES / 4] = {};
            for (const int m : { 0, 16, 36 }) for (int i = 0; i < 4; i++) rest[m + 5 * i] = 1;
            [e setBytes:rest length:sizeof rest atIndex:0];
        }
        [e setBytes:numbers length:sizeof numbers atIndex:1];
        [e dispatchThreads:MTLSizeMake(times.way.width, times.way.height, 1) threadsPerThreadgroup:MTLSizeMake(8, 8, 1)];
    }
    const auto taken_from = [&](uint16_t which) -> id<MTLTexture> {
        if (ours) { if (which == times.back) return times.way; for (int i = 0; i < 2; i++) if (which == times.depth[i]) return times.near[i]; }
        return net->textures[swapped(which)];
    };
    for (int side = 0; side < 2; side++) {
        std::vector<uint8_t> amount = times.amount[side];
        const float part = side ? 1 - t : t;
        memcpy(amount.data() + AMOUNT, &part, sizeof part);
        const uint16_t place = side ? times.half_now : times.half_before;
        for (const Step &s : times.move[side]) {
            [e setComputePipelineState:net->programs[size_t(s.run)]];
            for (const Bind &b : s.binds) switch (b.kind) {
                case Texture: [e setTexture:b.which == place ? times.moved[side] : taken_from(b.which) atIndex:b.slot]; break;
                case Sampler: [e setSamplerState:net->samplers[b.which] atIndex:b.slot]; break;
                case Const: [e setBytes:amount.data() length:amount.size() atIndex:b.slot]; break;
                case Buffer: [e setBuffer:net->buffers[b.which] offset:b.offset atIndex:b.slot]; break;
                case Frame: break;
            }
            [e dispatchThreadgroups:s.groups threadsPerThreadgroup:s.threads];
        }
    }
    [e setComputePipelineState:middle ? times.between : times.first];
    id<MTLTexture> const with[11] = { before, now, net->textures[times.before], net->textures[times.now], net->textures[times.half_before], net->textures[times.half_now], middle, times.taken,
                                      times.moved[0], times.moved[1], to };
    id<MTLTexture> const without[11] = { before, now, net->textures[swapped(times.depth[0])], net->textures[swapped(times.depth[1])], times.way, net->textures[swapped(times.motion[1])], nil, nil,
                                         times.moved[0], times.moved[1], to };
    for (NSUInteger i = 0; i < 11; i++) if ((middle ? with : without)[i]) [e setTexture:(middle ? with : without)[i] atIndex:i];
    [e setBytes:numbers length:sizeof numbers atIndex:0];
    [e dispatchThreads:MTLSizeMake(plan.w, plan.h, 1) threadsPerThreadgroup:MTLSizeMake(8, 8, 1)];
    if (fence) [e updateFence:fence];
    [e endEncoding];
    return true;
}

} // namespace rsnet
