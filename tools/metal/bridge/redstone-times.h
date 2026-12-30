// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// Pictures at other times than the middle (WINMAC_FG_PICTURES=3 or 4). AMD's networks make the one in the middle. The others are made of that one, by a step of our own that costs the graphics chip a
// fraction of it: every place of the middle goes on along the way that the first network found for it, to the time asked for, and what is seen there is mixed out of the middle and the real picture that
// is nearer in time. Thin things (a wire, a pole) are smaller than the network's field of ways, so they go along the title's own motion, moved to that time by the plan's own programs.
// Measured on the processor with ten painted scenes of known truth, at a quarter and at three quarters: 38.2 and 39.0 dB. AMD's own network asked for those times: 35.5 and 36.5.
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
#ifdef RS_PQ
#define ALIKE 0.6f
#else
#define ALIKE 1.0f
#endif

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
    half3 seen, there = half3(0.0h);
    float share;
    if (found) {
        there = NEAR(nearer);
        const bool gone_out = any(nearer < 0.0f) || any(nearer > 1.0f);
        seen = mix(middle.sample(soft, from, level(0)).xyz, there, gone_out ? 0.0h : half(c.real));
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
        if (!found || pixels(then - from) > 0.3f || pixels(real - nearer) > 0.3f) {
            const Thing m0 = thing(half_before, then), m1 = thing(half_now, then);
            const float miss = min(m0.there ? pixels(m0.way * 2.0f - V) : 1e6f, m1.there ? pixels(m1.way * 2.0f + V) : 1e6f);
            const float same = 1.0f - ramp(2.0f * c.unit, 6.0f * c.unit, miss);          // the middle shows the same thing there
            float mine = max(float(shares.sample(soft, inside(then) * SHARED, level(0)).x), 0.0f) * max(same, 0.3f);
            const half3 own = NEAR(real);
            const half3 along = mix(own, middle.sample(soft, inside(then), level(0)).xyz, half((back ? a.there : b.there) ? same * (1.0f - c.real) : max(same, 0.5f)));
            // Something that slides over it (a shadow, a light) does not move with it. Then both real pictures differ along this way, and less so along the network's.
            if (found && a.there && b.there && pixels(V + b.way / (1.0f - c.t)) < 4.0f * c.unit) {
                const float mine_off = apart(own, OTHER(back ? at + (1.0f - c.t) * V : at - c.t * V)), its_off = apart(there, OTHER(from + OTHER_WAY(from)));
                mine *= 1.0f - ramp(0.02f * ALIKE, 0.10f * ALIKE, mine_off - its_off);
            }
            seen = half3((float3(seen) * share + float3(along) * mine) / (share + mine));
        }
    }

    // What stands still on the picture, whatever moves behind it.
    const half still = clamp(shares.sample(soft, at * SHARED, level(0)).z, 0.0h, 1.0h);
    if (still > 0.0h) seen = mix(seen, mix(before.read(p).xyz, now.read(p).xyz, half(c.t)), still);
    to.write(half4(seen, 1.0h), p);
}
)METAL";

// What the step has of its own, for one net.
struct Times {
    __strong id<MTLComputePipelineState> shares = nil, between = nil;
    __strong id<MTLTexture> moved[2] = { nil, nil }, taken = nil;
    std::vector<Step> move[2];                   // the plan's steps that move the picture before (0) and the new one (1) to the middle. Here they move them to another time
    std::vector<uint8_t> amount[2];              // their numbers, and at AMOUNT the part of the motion they go
    uint16_t before = 0, now = 0, half_before = 0, half_now = 0, scratch = 0;
};
enum { AMOUNT = 16, SHARES_ROW = 962 * 12 };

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
            !named(buffers, "scratch", t->scratch)) return none("the plan names its pictures otherwise");
        if (net->buffers[t->scratch].length < ((plan.h + 15) / 16 * 4 + 1) * SHARES_ROW) return none("the plan keeps its shares elsewhere");
        const Picture *picture = nullptr;
        for (const Picture &p : plan.textures) if (p.name == "splat_now") picture = &p;
        if (!picture || picture->format != MTLPixelFormatRG32Uint || picture->w != plan.w / 3 || picture->h != plan.h / 3) return none("the plan moves pictures otherwise");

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
            for (const Step &s : t->move[side]) if (s.how != Groups || s.when != Always || s.jitter >= 0) return none("the plan moves a picture in another way");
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
        if (!t->moved[0] || !t->moved[1] || !t->taken) return none("no memory for the pictures at other times");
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
        if (!t->shares || !t->between) return none("the step for pictures at other times was not made: " + string_of(error));
        return t;
    }
}

// Puts the picture at `t` between the two real ones of the last rs_encode (or of the last act 0, when act 2 is behind it) into `commands`. false: nothing was put in (`why`).
inline bool times_put(const RSNet *net, const Times &times, id<MTLCommandBuffer> commands, float t, id<MTLTexture> before, id<MTLTexture> now, id<MTLTexture> middle, id<MTLTexture> to, id<MTLFence> fence,
                      const char *&wrong)
{
    const auto refuse = [&](const char *what) { wrong = what; return false; };
    const Plan &plan = net->plan;
    const MTLTextureUsage read = MTLTextureUsageShaderRead;
    if (!(t > 0.01f && t < 0.99f)) return refuse("not a time between two pictures");
    if (net->history < 2) return refuse("there is no picture between");
    if (!commands || commands.device != net->device || commands.status >= MTLCommandBufferStatusCommitted) return refuse("no open command buffer of this chip");
    if (to == before || to == now || to == middle || !texture_fits(before, net->device, net->format, plan.w, plan.h, read) || !texture_fits(now, net->device, net->format, plan.w, plan.h, read) ||
        !texture_fits(middle, net->device, net->format, plan.w, plan.h, read) || !texture_fits(to, net->device, net->format, plan.w, plan.h, MTLTextureUsageShaderWrite))
        return refuse("a picture of another size, format or use");
    id<MTLComputeCommandEncoder> e = [commands computeCommandEncoder];
    if (!e) return refuse("the command buffer takes no more work");
    e.label = @"Redstone, at another time";
    if (fence) [e waitForFence:fence];
    [e setComputePipelineState:times.shares];
    [e setBuffer:net->buffers[times.scratch] offset:0 atIndex:0];
    [e setTexture:times.taken atIndex:0];
    [e dispatchThreads:MTLSizeMake(times.taken.width, times.taken.height, 1) threadsPerThreadgroup:MTLSizeMake(8, 8, 1)];
    // This picture's motion and depth have changed places with the ones before for the next picture (passed), and are found there.
    const auto swapped = [&](uint16_t which) {
        for (const auto &pair : plan.swaps) { if (which == pair.first) return pair.second; if (which == pair.second) return pair.first; }
        return which;
    };
    for (int side = 0; side < 2; side++) {
        std::vector<uint8_t> amount = times.amount[side];
        const float part = side ? 1 - t : t;
        memcpy(amount.data() + AMOUNT, &part, sizeof part);
        const uint16_t place = side ? times.half_now : times.half_before;
        for (const Step &s : times.move[side]) {
            [e setComputePipelineState:net->programs[size_t(s.run)]];
            for (const Bind &b : s.binds) switch (b.kind) {
                case Texture: [e setTexture:b.which == place ? times.moved[side] : net->textures[swapped(b.which)] atIndex:b.slot]; break;
                case Sampler: [e setSamplerState:net->samplers[b.which] atIndex:b.slot]; break;
                case Const: [e setBytes:amount.data() length:amount.size() atIndex:b.slot]; break;
                case Buffer: [e setBuffer:net->buffers[b.which] offset:b.offset atIndex:b.slot]; break;
                case Frame: break;
            }
            [e dispatchThreadgroups:s.groups threadsPerThreadgroup:s.threads];
        }
    }
    const float unit = float(plan.h) / 1080;
    const float numbers[4] = { t, 1.5f * unit, 0.65f, unit };
    [e setComputePipelineState:times.between];
    id<MTLTexture> const all[11] = { before, now, net->textures[times.before], net->textures[times.now], net->textures[times.half_before], net->textures[times.half_now], middle, times.taken,
                                     times.moved[0], times.moved[1], to };
    for (NSUInteger i = 0; i < 11; i++) [e setTexture:all[i] atIndex:i];
    [e setBytes:numbers length:sizeof numbers atIndex:0];
    [e dispatchThreads:MTLSizeMake(plan.w, plan.h, 1) threadsPerThreadgroup:MTLSizeMake(8, 8, 1)];
    if (fence) [e updateFence:fence];
    [e endEncoding];
    return true;
}

} // namespace rsnet
