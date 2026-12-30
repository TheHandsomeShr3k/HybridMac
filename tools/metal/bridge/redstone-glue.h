// SPDX-License-Identifier: GPL-3.0-or-later
// The bridge's side of AMD's frame generation (redstone.h). Not a header: tools/macos/metal-bridge.sh compiles this one file as Objective-C++.
// It finds the camera and hands the wires over; redstone-net.h makes the picture.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include "redstone.h"
#include "redstone-net.h"
#include "redstone-times.h"
#include "redstone-engine.h"
#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <chrono>
#include <cstddef>
#include <cstring>
#include <dlfcn.h>
#include <memory>
#include <mutex>
#include <string>

namespace {

#define RS_CODE(...) #__VA_ARGS__
const char *const CAMERA =
#include "redstone-camera.h"
;
#undef RS_CODE

const char *const HEAD = "#include <metal_stdlib>\nusing namespace metal;\n";

const char *const PROGRAMS = R"METAL(
struct Take { uint w; uint h; float mv_sx; float mv_sy; float z_scale; float z_bias; };
static inline float raw(depth2d<float, access::read> d, uint2 at) { return d.read(at); }
static inline float raw(texture2d<float, access::read> d, uint2 at) { return d.read(at).x; }
static inline float distance_of(float z, constant Take &a) { return isfinite(z) ? saturate(z * a.z_scale + a.z_bias) : 0.0f; }
static inline bool left_out(float2 m, constant Take &a)
{
    const float2 px = m * float2(a.mv_sx, a.mv_sy);
    return !isfinite(px.x) || !isfinite(px.y) || abs(px.x) > float(a.w) || abs(px.y) > float(a.h);
}
// A motion vector the title left out becomes that of the nearest surface around it, every other one stays as it is.
template <typename D>
static inline void take(D d, texture2d<float, access::read> m, texture2d<float, access::write> to_d, texture2d<float, access::write> to_m,
                        constant Take &a, uint2 at)
{
    if (at.x >= a.w || at.y >= a.h) return;
    to_d.write(float4(distance_of(raw(d, at), a), 0, 0, 1), at);
    float2 v = m.read(at).xy;
    if (left_out(v, a)) {
        const int2 lo = max(int2(at) - 3, int2(0));
        const int2 hi = min(int2(at) + 3, int2(int(a.w), int(a.h)) - 1);
        float best = -1;
        v = 0;
        for (int y = lo.y; y <= hi.y; y++)
            for (int x = lo.x; x <= hi.x; x++) {
                const uint2 p = uint2(uint(x), uint(y));
                const float2 w = m.read(p).xy;
                if (left_out(w, a)) continue;
                const float z = distance_of(raw(d, p), a);
                if (z > best) { best = z; v = w; }
            }
    }
    to_m.write(float4(v * float2(a.mv_sx, a.mv_sy), 0, 1), at);
}
kernel void rs_take_depth(depth2d<float, access::read> d [[texture(0)]], texture2d<float, access::read> m [[texture(1)]],
    texture2d<float, access::write> to_d [[texture(2)]], texture2d<float, access::write> to_m [[texture(3)]],
    constant Take &a [[buffer(0)]], uint2 at [[thread_position_in_grid]]) { take(d, m, to_d, to_m, a, at); }
kernel void rs_take_r32f(texture2d<float, access::read> d [[texture(0)]], texture2d<float, access::read> m [[texture(1)]],
    texture2d<float, access::write> to_d [[texture(2)]], texture2d<float, access::write> to_m [[texture(3)]],
    constant Take &a [[buffer(0)]], uint2 at [[thread_position_in_grid]]) { take(d, m, to_d, to_m, a, at); }

struct View { float tx; float ty; float Tx; float Ty; float pixels; uint fresh; uint w; uint h; };
// The first 208 bytes are read by the steps (redstone-net.h): from the picture before to this one, from the picture before to the one before that, the size shown, and `last`.
struct State { float to_current[16]; float to_older[16]; uint shown[4]; float last[16]; float share; uint pictures; };

// One threadgroup finds the camera (redstone-camera.h). Every thread has its share of the points and of the guesses.
kernel void rs_camera(texture2d<float, access::read> depth [[texture(0)]], texture2d<float, access::read> motion [[texture(1)]],
    constant View &v [[buffer(0)]], device State &out [[buffer(1)]],
    threadgroup RsPoint *points [[threadgroup(0)]], threadgroup float *sums [[threadgroup(1)]], threadgroup RsPose *poses [[threadgroup(2)]],
    uint me [[thread_index_in_threadgroup]], uint3 size [[threads_per_threadgroup]],
    uint lane [[thread_index_in_simdgroup]], uint group [[simdgroup_index_in_threadgroup]], uint groups [[simdgroups_per_threadgroup]])
{
    const uint crew = size.x;
    if (v.fresh != 0) {
        if (me == 0) {
            for (int i = 0; i < 16; i++) out.to_current[i] = out.to_older[i] = out.last[i] = i % 5 == 0 ? 1.0f : 0.0f;
            out.share = 0;
        }
        return;
    }
    const float2 part = float2(2, -2) / float2(float(v.w), float(v.h));
    float squares = 0;
    float here = 0;
    for (uint i = me; i < uint(RS_POINTS); i += crew) {
        const uint2 at = uint2((2 * (i % uint(RS_COLUMNS)) + 1) * v.w / uint(2 * RS_COLUMNS), (2 * (i / uint(RS_COLUMNS)) + 1) * v.h / uint(2 * RS_ROWS));
        const float2 now = (float2(at) + 0.5f) * part + float2(-1, 1);
        const float2 before = now + motion.read(at).xy * part;
        const float d = depth.read(at).x;
        RsPoint p;
        p.x = now.x * v.tx; p.y = now.y * v.ty; p.X = before.x * v.Tx; p.Y = before.y * v.Ty;
        p.d = isfinite(d) && isfinite(p.X) && isfinite(p.Y) ? max(d, 0.0f) : -1.0f;
        if (p.d >= 0) { squares += p.d * p.d; here += 1; }
        points[i] = p;
    }
    squares = simd_sum(squares);
    here = simd_sum(here);
    if (lane == 0) { sums[group * 2] = squares; sums[group * 2 + 1] = here; }
    threadgroup_barrier(mem_flags::mem_threadgroup);
    squares = 0;
    here = 0;
    for (uint g = 0; g < groups; g++) { squares += sums[g * 2]; here += sums[g * 2 + 1]; }
    const float scale = 1 / sqrt(max(squares / max(here, 1.0f), 1e-12f));
    threadgroup_barrier(mem_flags::mem_threadgroup);

    // Its best guess of all this thread makes, then the best of its SIMD group, then of all.
    float best = -1;
    RsPose mine = rs_rest();
    for (uint g = me; g < uint(RS_GUESSES); g += crew) {
        RsPoint three[3];
        for (int k = 0; k < 3; k++) { three[k] = points[rs_pick(int(g), k)]; if (three[k].d >= 0) three[k].d *= scale; }
        RsPose guess;
        if (!rs_guess(three, guess)) continue;
        float agree = 0;
        for (int i = 0; i < RS_POINTS / 4; i++) {
            RsPoint p = points[i * 4 + ((i >> 3) & 3)];
            if (p.d < 0) continue;
            p.d *= scale;
            agree += rs_agrees(rs_off(guess, p, v.pixels));
        }
        if (agree > best) { best = agree; mine = guess; }
    }
    const float top = simd_max(best);
    const uint who = simd_min(best == top ? lane : 1000u);
    if (lane == who) { sums[group] = top; poses[group] = mine; }
    threadgroup_barrier(mem_flags::mem_threadgroup);
    if (me == 0) {
        uint first = 0;
        for (uint g = 1; g < groups; g++) if (sums[g] > sums[first]) first = g;
        const RsPose won = poses[first];
        poses[0] = won;
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);

    for (int round = 0; round < RS_ROUNDS; round++) {
        RsPose c = poses[0];
        float s[27];
        for (int k = 0; k < RS_SUMS; k++) s[k] = 0;
        for (uint i = me; i < uint(RS_POINTS); i += crew) {
            RsPoint p = points[i];
            if (p.d < 0) continue;
            p.d *= scale;
            rs_add(s, c, p, rs_weight(round, rs_off(c, p, v.pixels)));
        }
        for (int k = 0; k < RS_SUMS; k++) {
            const float whole = simd_sum(s[k]);
            if (lane == 0) sums[group * uint(RS_SUMS) + uint(k)] = whole;
        }
        threadgroup_barrier(mem_flags::mem_threadgroup);
        if (me == 0) {
            float z[6];
            for (int k = 0; k < RS_SUMS; k++) {
                s[k] = 0;
                for (uint g = 0; g < groups; g++) s[k] += sums[g * uint(RS_SUMS) + uint(k)];
            }
            if (rs_solve(s, z)) { rs_move(c, z); poses[0] = c; }
        }
        threadgroup_barrier(mem_flags::mem_threadgroup);
    }

    const RsPose c = poses[0];
    float fit = 0;
    for (uint i = me; i < uint(RS_POINTS); i += crew) {
        RsPoint p = points[i];
        if (p.d < 0) continue;
        p.d *= scale;
        if (rs_off(c, p, v.pixels) < 1) fit += 1;
    }
    fit = simd_sum(fit);
    if (lane == 0) sums[group] = fit;
    threadgroup_barrier(mem_flags::mem_threadgroup);
    if (me != 0) return;
    fit = 0;
    for (uint g = 0; g < groups; g++) fit += sums[g];
    const float share = fit / float(RS_POINTS);
    float there[16];
    float back[16];
    rs_matrix(c, scale, v.tx, v.ty, v.Tx, v.Ty, there);
    const RsPose home = rs_back(c);
    rs_matrix(home, scale, v.Tx, v.Ty, v.tx, v.ty, back);
    bool good = share >= 0.3f;
    for (int i = 0; i < 16; i++) good = good && isfinite(there[i]) && isfinite(back[i]);
    // Not found: a camera at rest. The network then goes by the motion vectors, wherever the two differ.
    for (int i = 0; i < 16; i++) {
        const float still = i % 5 == 0 ? 1.0f : 0.0f;
        out.to_older[i] = out.last[i];
        out.to_current[i] = good ? back[i] : still;
        out.last[i] = good ? there[i] : still;
    }
    out.share = share;
    out.pictures += 1;
}

struct Wires { uint groups[3]; uint count; uint2 at[1]; };
struct Reach { float z_scale; float z_bias; float over_x; float over_y; uint w; uint h; };
// Whole wires (redstone.h) in our depth and motion. They stand still in the world, so they move by the camera just found; without one they stay out.
kernel void rs_wires(texture2d<float, access::write> depth [[texture(0)]], texture2d<float, access::write> motion [[texture(1)]],
    const device Wires &wires [[buffer(0)]], const device State &camera [[buffer(1)]], constant Reach &r [[buffer(2)]], uint i [[thread_position_in_grid]])
{
    if (i >= wires.count || camera.share < 0.3f) return;
    const uint2 wire = wires.at[i];
    const float2 size = float2(float(r.w), float(r.h));
    const float2 x = (float2(float(wire.x & 0xFFFFu), float(wire.x >> 16u)) + 0.5f) * float2(r.over_x, r.over_y);
    const float d = saturate(as_type<float>(wire.y) * r.z_scale + r.z_bias);
    if (!(d > 0) || any(x >= size)) return;
    const device float *T = camera.last;                  // from this picture to the one before
    const float2 n = x / size * float2(2, -2) + float2(-1, 1);
    const float w = T[3] * n.x + T[7] * n.y + T[11] * d + T[15];
    const float2 to = float2(T[0] * n.x + T[4] * n.y + T[8] * d + T[12], T[1] * n.x + T[5] * n.y + T[9] * d + T[13]) / w;
    const float2 m = (to - n) * float2(0.5f, -0.5f) * size;
    if (!isfinite(m.x) || !isfinite(m.y)) return;
    depth.write(float4(d, 0, 0, 1), uint2(x));
    motion.write(float4(m, 0, 1), uint2(x));
}
)METAL";

struct TakeArgs { uint32_t w, h; float mv_sx, mv_sy, z_scale, z_bias; };
static_assert(sizeof(TakeArgs) == sizeof(redstone_take), "the take program's arguments");
struct ViewArgs { float tx, ty, Tx, Ty, pixels; uint32_t fresh, w, h; };
struct ReachArgs { float z_scale, z_bias, over_x, over_y; uint32_t w, h; };
struct State { float to_current[16], to_older[16]; uint32_t shown[4]; float last[16], share; uint32_t pictures; };
static_assert(offsetof(State, last) == 144 && offsetof(State, share) == 208, "what the steps read of the camera");

constexpr float NEAR_PLANE = 0.1f;

// What makes the pictures of one size and format, gone when the last command buffer that uses it is done.
struct Config { MTLPixelFormat format; unsigned width, height, render_width, render_height; };
struct Pictures {
    RSNet *net = nullptr;
    Config config = {};
    __strong id<MTLBuffer> camera = nil;
    float tx = 0, ty = 0;                        // half the view as the last picture had it
    std::shared_ptr<rsengine::Engine> engine;    // the Neural Engine's side, let go of behind the net, which looks at its memory
    double takes = 0;                            // what that took in Setup's test (s)
    std::shared_ptr<rsnet::Times> times;         // what makes pictures at other times than the middle; there when `timed` says 2
    std::atomic<int> timed{0};                   // 0 not asked for, 1 being made, 2 there, 3 not to be had
    ~Pictures() { rs_close(net); }
};

id<MTLDevice> gpu;
std::string folder;
__strong id<MTLComputePipelineState> take_program[2], camera_program, wires_program;
std::atomic<int> programs{0};                    // 0 not asked for, 1 being made, 2 there, 3 not to be had
rsnet::Shown shown;                              // which sizes the plan of this Mac has steps for, and what is wrong with it; read once
std::string shown_not;
std::atomic<bool> shown_read{false};

std::mutex lock;                                 // the five below, handed over by the thread that makes them
std::shared_ptr<Pictures> made;
Config wanted;
bool making = false, refused = false;
std::string reason, way;

std::atomic<float> share{0};

bool same(const Config &a, const Config &b)
{
    return a.format == b.format && a.width == b.width && a.height == b.height && a.render_width == b.render_width && a.render_height == b.render_height;
}

void say(char *why, size_t room, const std::string &text) { if (why && room) snprintf(why, room, "%s", text.c_str()); }

void make_programs()
{
    int none = 0;
    if (!programs.compare_exchange_strong(none, 1)) return;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
        @autoreleasepool {
            NSError *error = nil;
            MTLCompileOptions *options = [MTLCompileOptions new];
            options.mathMode = MTLMathModeSafe;  // it asks for numbers that are none
            id<MTLLibrary> library = [gpu newLibraryWithSource:[NSString stringWithFormat:@"%s%s%s", HEAD, CAMERA, PROGRAMS] options:options error:&error];
            NSString *const names[4] = { @"rs_take_depth", @"rs_take_r32f", @"rs_camera", @"rs_wires" };
            id<MTLComputePipelineState> all[4] = { nil, nil, nil, nil };
            for (int i = 0; i < 4 && library; i++) {
                id<MTLFunction> function = [library newFunctionWithName:names[i]];
                if (function) all[i] = [gpu newComputePipelineStateWithFunction:function error:&error];
            }
            const bool good = all[0] && all[1] && all[2] && all[3];
            if (!good) fprintf(stderr, "winmac_metal: Redstone's own programs were not made: %s\n", error.localizedDescription.UTF8String ?: "?");
            take_program[0] = all[0]; take_program[1] = all[1]; camera_program = all[2]; wires_program = all[3];
            programs.store(good ? 2 : 3, std::memory_order_release);
        }
    });
}

void read_shown()
{
    static std::once_flag once;
    std::call_once(once, [] {
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
            @autoreleasepool {
                rsnet::Folder files;
                NSData *plan = files.open(@(folder.c_str()), shown_not) ? files.get("plan.json", shown_not) : nil;
                if (plan) shown.read(plan, shown_not);
                shown_read.store(true, std::memory_order_release);
            }
        });
    });
}

// WINMAC_REDSTONE_MATH: strict is the way of M3 and M4, portable that of M1 and M2. Without it the best one this chip can do.
const char *way_asked()
{
    const char *e = getenv("WINMAC_REDSTONE_MATH");
    return !e ? nullptr : !strcmp(e, "strict") ? "simd" : !strcmp(e, "portable") ? "simd32" : nullptr;
}
const char *way_said(const char *name)
{
    return !strcmp(name, "m5") ? "the chip's neural cores" : !strcmp(name, "simd32") ? "the way for M1 and M2" : "the way for M3 and M4";
}

// WINMAC_REDSTONE_NEURAL=1: both networks on the Neural Engine, if Setup made and tested them for this size ("neural" in tools/einrichten). Without it nothing of this is looked for.
bool neural_asked()
{
    static const bool asked = redstone_neural_asked();
    return asked;
}
// Its library lies beside the bridge.
std::string engine_library()
{
    Dl_info here;
    if (!dladdr(reinterpret_cast<const void *>(&redstone_asked), &here) || !here.dli_fname) return "";
    const std::string path = here.dli_fname;
    const size_t end = path.rfind('/');
    return end == std::string::npos ? "" : path.substr(0, end + 1) + "redstone-engine.dylib";
}
// What Setup's test wrote down beside the models: the time for both networks at the pace of a title, in seconds. 0: nothing of that kind
double tested_takes(const std::string &files)
{
    @autoreleasepool {
        NSData *data = [NSData dataWithContentsOfFile:@((files + "/redstone.json").c_str())];
        id all = data.length ? [NSJSONSerialization JSONObjectWithData:data options:0 error:nil] : nil;
        id tested = [all isKindOfClass:NSDictionary.class] ? all[@"tested"] : nil, ms = [tested isKindOfClass:NSDictionary.class] ? tested[@"paced"] : nil;
        return [ms isKindOfClass:NSNumber.class] && [ms doubleValue] > 0 ? [ms doubleValue] * 1e-3 : 0;
    }
}
void open_engine(Pictures &with)
{
    const auto began = std::chrono::steady_clock::now();
    const std::string size = std::to_string(with.config.width) + "x" + std::to_string(with.config.height), files = folder + "/neural/" + size;
    std::string why;
    // Until this is back there are no made pictures at all, so it has an end. Setup's test opened the same files on this Mac before.
    with.engine = rsengine::opened(engine_library().c_str(), files.c_str(), with.config.width, with.config.height, false, 30, why);
    if (with.engine) {
        RSSurface surfaces[rsnet::SURFACES];
        for (int i = 0; i < rsnet::SURFACES; i++) surfaces[i].surface = with.engine->surface(i, surfaces[i].w, surfaces[i].h);
        char wrong[400] = "";
        if (!rs_neural_open(with.net, @(folder.c_str()), @(files.c_str()), surfaces, wrong, sizeof wrong)) { why = wrong[0] ? wrong : "no reason given"; with.engine = nullptr; }
        with.takes = tested_takes(files);
    }
    const double ms = std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - began).count();
    if (rs_neural(with.net)) fprintf(stderr, "winmac_metal: AMD Redstone's networks for %s are on the Neural Engine, opened in %.0f ms\n", size.c_str(), ms);
    else fprintf(stderr, "winmac_metal: AMD Redstone's networks for %s stay on the graphics chip: %s\n", size.c_str(), why.c_str());
}

} // namespace

extern "C" int redstone_asked(void)
{
    const char *e = getenv("WINMAC_REDSTONE_FG");
    return e && e[0] && strcmp(e, "0") != 0;
}

extern "C" int redstone_there(id<MTLDevice> device, char *why, size_t room)
{
    gpu = device;
    const char *root = getenv("WINMAC_REDSTONE_ROOT");
    if (!root || root[0] != '/') { say(why, room, "this start names no folder with AMD Redstone's files"); return 0; }
    if (![device supportsFamily:MTLGPUFamilyApple7]) { say(why, room, "AMD Redstone needs an Apple graphics chip"); return 0; }
    for (const char *file : { "redstone.json", "plan.json" }) {      // the rest is read and checked when the pictures are made ready
        const std::string path = std::string(root) + "/" + file;
        if (FILE *f = fopen(path.c_str(), "rb")) { fclose(f); continue; }
        say(why, room, std::string("AMD Redstone's file ") + file + " is not there or cannot be read");
        return 0;
    }
    folder = root;
    read_shown();
    return 1;
}

extern "C" id<MTLComputePipelineState> redstone_take_program(int depth_is_r32f)
{
    make_programs();
    return programs.load(std::memory_order_acquire) == 2 ? take_program[depth_is_r32f ? 1 : 0] : nil;
}

// Of a title's depth z: near / distance is z (1 - near / far) + near / far where the far plane is 0, and 1 - z (1 - near / far) where it is 1.
extern "C" struct redstone_take redstone_take_args(uint32_t w, uint32_t h, float mv_sx, float mv_sy, float near_plane, float far_plane, int reversed)
{
    const float n = std::isfinite(near_plane) && near_plane > 0 ? near_plane : NEAR_PLANE;
    const float beyond = std::isfinite(far_plane) && far_plane > n ? n / far_plane : 0;
    const float unit = NEAR_PLANE / n;
    redstone_take a = { w, h, mv_sx, mv_sy, 0, 0 };
    a.z_scale = (reversed ? 1 : -1) * (1 - beyond) * unit;
    a.z_bias = (reversed ? beyond : 1) * unit;
    return a;
}

extern "C" int redstone_ready(MTLPixelFormat format, uint64_t w, uint64_t h, uint64_t in_w, uint64_t in_h, char *why, size_t room)
{
    make_programs();
    if (programs.load(std::memory_order_acquire) == 3) { say(why, room, "AMD Redstone's own programs were not made (see the line before)"); return -1; }
    if (!shown_read.load(std::memory_order_acquire)) return 0;
    if (!shown_not.empty()) { say(why, room, "AMD Redstone's files on this Mac cannot be used: " + shown_not); return -1; }
    if (!shown.makes(w, h, in_w, in_h)) { say(why, room, shown.refuses(w, h, in_w, in_h)); return -1; }
    const Config c = { format, unsigned(w), unsigned(h), unsigned(in_w), unsigned(in_h) };
    std::lock_guard<std::mutex> hold(lock);
    if (made && same(made->config, c)) return programs.load(std::memory_order_acquire) == 2;
    if (making) return 0;
    if (refused && same(wanted, c)) { say(why, room, "AMD Redstone refused this picture: " + reason); return -1; }
    wanted = c;
    making = true;
    refused = false;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
        @autoreleasepool {
            const auto began = std::chrono::steady_clock::now();
            char wrong[400] = "";
            auto fresh = std::make_shared<Pictures>();
            fresh->config = c;
            fresh->net = rs_open(gpu, @(folder.c_str()), c.format, { c.width, c.height, c.render_width, c.render_height }, way_asked(), wrong, sizeof wrong);
            fresh->camera = [gpu newBufferWithLength:sizeof(State) options:MTLResourceStorageModeShared | MTLResourceHazardTrackingModeUntracked];
            const double ms = std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - began).count();
            const bool good = fresh->net && fresh->camera;
            if (good && neural_asked()) open_engine(*fresh);     // before anybody makes a picture with it: it adds to what the net has
            const std::string how = good ? way_said(rs_way(fresh->net)) : "", error = wrong[0] ? wrong : "no memory";
            if (good) {
                auto *state = static_cast<State *>(fresh->camera.contents);
                memset(state, 0, sizeof *state);
                state->shown[0] = c.width; state->shown[1] = c.height;
                fprintf(stderr, "winmac_metal: AMD Redstone %ux%u -> %ux%u made in the background in %.0f ms (%s)\n",
                        c.render_width, c.render_height, c.width, c.height, ms, how.c_str());
            } else fprintf(stderr, "winmac_metal: AMD Redstone %ux%u -> %ux%u refused after %.0f ms: %s\n",
                           c.render_width, c.render_height, c.width, c.height, ms, error.c_str());
            std::lock_guard<std::mutex> hold(lock);
            making = false;
            refused = !good;
            reason = error;
            if (good) { made = fresh; way = how; }
        }
    });
    return 0;
}

namespace {

// A picture's numbers and textures as the steps want them, the camera ahead of all of them.
struct Asked { RSInput in; RSFrame frame; float tx, ty; };
Asked asked(const std::shared_ptr<Pictures> &with, const struct redstone_picture *p)
{
    const Config &c = with->config;
    const float fov = std::isfinite(p->fov) && p->fov > 1 && p->fov < 179 ? p->fov * float(M_PI) / 180 : 1.0471975512f;
    // The title's view has the shape of the picture shown. What it renders may have a slightly other one: its sides go by tiles of 16.
    const float ty = std::tan(fov / 2), tx = ty * float(c.width) / float(c.height);
    const bool fresh = p->reset || with->ty <= 0;
    const float Tx = fresh ? tx : with->tx, Ty = fresh ? ty : with->ty;
    const ViewArgs view = { tx, ty, Tx, Ty, float(c.render_height) / (2 * Ty), fresh ? 1u : 0u, c.render_width, c.render_height };

    // The depth of the last picture and the wires are for our own last step alone (WINMAC_REDSTONE_CLEAN), and there is one at one size only.
    const bool own = rs_own_last(with->net);
    static std::atomic<bool> told{false};
    if (p->depth_before && !own && !told.exchange(true))
        fprintf(stderr, "winmac_metal: WINMAC_REDSTONE_CLEAN=1 is for 1280x720 -> 1920x1080 alone, %ux%u -> %ux%u keeps AMD's own last step\n",
                c.render_width, c.render_height, c.width, c.height);

    Asked a = { {}, rs_frame(), tx, ty };        // the camera is found below and read from `camera`
    RSFrame &frame = a.frame;
    frame.near_plane = NEAR_PLANE;
    frame.fov_y = fov;
    frame.reset = fresh;
    RSInput &in = a.in;
    in.color = p->now;
    in.color_before = p->before;
    in.depth = p->depth;
    in.depth_before = own ? p->depth_before : nil;
    in.motion = p->motion;
    in.output = p->out;
    in.camera = with->camera;
    in.fence = p->fence;
    id<MTLTexture> depth = p->depth, motion = p->motion;
    id<MTLBuffer> camera = with->camera, wires = fresh || !own ? nil : p->wires;
    const ReachArgs reach = { p->take.z_scale, p->take.z_bias, float(c.render_width) / float(c.width), float(c.render_height) / float(c.height), c.render_width, c.render_height };
    in.prelude = ^(id<MTLComputeCommandEncoder> e) {
        const NSUInteger wide = camera_program.threadExecutionWidth;
        const NSUInteger crew = std::max<NSUInteger>(std::min<NSUInteger>(256, camera_program.maxTotalThreadsPerThreadgroup) / wide, 1) * wide;
        [e setComputePipelineState:camera_program];
        [e setTexture:depth atIndex:0];
        [e setTexture:motion atIndex:1];
        [e setBytes:&view length:sizeof view atIndex:0];
        [e setBuffer:camera offset:0 atIndex:1];
        [e setThreadgroupMemoryLength:864 * 20 atIndex:0];
        [e setThreadgroupMemoryLength:((crew / wide) * 27 * 4 + 15) & ~15ul atIndex:1];
        [e setThreadgroupMemoryLength:(crew / wide) * 48 atIndex:2];
        [e dispatchThreadgroups:MTLSizeMake(1, 1, 1) threadsPerThreadgroup:MTLSizeMake(crew, 1, 1)];
        if (!wires) return;
        [e memoryBarrierWithScope:MTLBarrierScopeBuffers | MTLBarrierScopeTextures];
        [e setComputePipelineState:wires_program];
        [e setTexture:depth atIndex:0];
        [e setTexture:motion atIndex:1];
        [e setBuffer:wires offset:0 atIndex:0];
        [e setBuffer:camera offset:0 atIndex:1];
        [e setBytes:&reach length:sizeof reach atIndex:2];
        [e dispatchThreadgroupsWithIndirectBuffer:wires indirectBufferOffset:0 threadsPerThreadgroup:MTLSizeMake(64, 1, 1)];
    };
    return a;
}
// It is in `commands`: the next picture goes on from it.
void encoded(const std::shared_ptr<Pictures> with, const Asked &a, id<MTLCommandBuffer> commands)       // a pointer of its own: the block below keeps it
{
    with->tx = a.tx;
    with->ty = a.ty;
    [commands addCompletedHandler:^(id<MTLCommandBuffer> done) {
        if (done.status == MTLCommandBufferStatusCompleted) share.store(static_cast<const State *>(with->camera.contents)->share);
    }];
}
std::shared_ptr<Pictures> there()
{
    std::lock_guard<std::mutex> hold(lock);
    return programs.load(std::memory_order_acquire) == 2 ? made : nullptr;
}

} // namespace

extern "C" int redstone_make(id<MTLCommandBuffer> commands, const struct redstone_picture *p, char *why, size_t room)
{
    const std::shared_ptr<Pictures> with = there();
    if (!with) { say(why, room, "AMD Redstone was not ready"); return -1; }
    const Asked a = asked(with, p);
    char wrong[300] = "";
    const int got = rs_encode(with->net, commands, &a.in, &a.frame, wrong, sizeof wrong);
    if (got < 0) { say(why, room, std::string("AMD Redstone refused a picture: ") + wrong); return -1; }
    encoded(with, a, commands);
    return got;
}

// ---- Over the Neural Engine ----
struct redstone_ahead { std::shared_ptr<Pictures> with; rsnet::Turn turn; };

extern "C" int redstone_neural(void)
{
    if (!neural_asked()) return 0;
    const std::shared_ptr<Pictures> with = there();
    return with && rs_neural(with->net);
}
extern "C" double redstone_neural_takes(void)
{
    const std::shared_ptr<Pictures> with = there();
    return with ? with->takes : 0;
}

extern "C" int redstone_ahead(id<MTLCommandBuffer> commands, const struct redstone_picture *p, struct redstone_ahead **to, char *why, size_t room)
{
    *to = nullptr;
    const std::shared_ptr<Pictures> with = there();
    if (!with) { say(why, room, "AMD Redstone was not ready"); return -1; }
    const Asked a = asked(with, p);
    rsnet::Turn turn;
    char wrong[300] = "";
    const int got = rs_act(with->net, 0, commands, &a.in, &a.frame, turn, wrong, sizeof wrong);
    if (got < 0) { say(why, room, std::string("AMD Redstone refused a picture: ") + wrong); return -1; }
    encoded(with, a, commands);
    if (got > 0) *to = new struct redstone_ahead { with, std::move(turn) };
    return got;
}

extern "C" int redstone_act(struct redstone_ahead *of, int act, id<MTLCommandBuffer> commands, id<MTLFence> fence, char *why, size_t room)
{
    char wrong[300] = "";
    of->turn.in.fence = fence;
    if (rs_act(of->with->net, act, commands, &of->turn.in, nullptr, of->turn, wrong, sizeof wrong) == 1) return 1;
    say(why, room, std::string("AMD Redstone refused an act: ") + wrong);
    return 0;
}

extern "C" int redstone_network(struct redstone_ahead *of, int which, char *why, size_t room)
{
    std::string wrong;
    if (which ? of->with->engine->second(wrong) : of->with->engine->first(wrong)) return 1;
    say(why, room, wrong);
    return 0;
}

extern "C" void redstone_let_go(struct redstone_ahead *of) { delete of; }

// ---- At other times than the middle (redstone-times.h) ----
extern "C" int redstone_times_ready(MTLPixelFormat format, uint64_t w, uint64_t h)
{
    const std::shared_ptr<Pictures> with = there();
    if (!with || with->config.format != format || with->config.width != w || with->config.height != h) return 0;
    int is = 0;
    if (!with->timed.compare_exchange_strong(is, 1)) return is == 2 ? 1 : is == 3 ? -1 : 0;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
        @autoreleasepool {
            const auto began = std::chrono::steady_clock::now();
            std::string wrong;
            with->times = rsnet::times_open(with->net, wrong);
            const double ms = std::chrono::duration<double, std::milli>(std::chrono::steady_clock::now() - began).count();
            if (with->times) fprintf(stderr, "winmac_metal: AMD Redstone: pictures at other times than the middle for %ux%u, made ready in %.0f ms\n", with->config.width, with->config.height, ms);
            else fprintf(stderr, "winmac_metal: AMD Redstone makes no pictures at other times than the middle: %s\n", wrong.c_str());
            with->timed.store(with->times ? 2 : 3, std::memory_order_release);
        }
    });
    return 0;
}

extern "C" int redstone_times(id<MTLCommandBuffer> commands, struct redstone_ahead *of, float t, id<MTLTexture> before, id<MTLTexture> now, id<MTLTexture> middle, id<MTLTexture> out,
                              id<MTLFence> fence, char *why, size_t room)
{
    const std::shared_ptr<Pictures> with = of ? of->with : there();
    if (!with || with->timed.load(std::memory_order_acquire) != 2) { say(why, room, "it was not ready"); return 0; }
    if (of && (of->turn.number != with->net->turns || (middle && of->turn.next != rsnet::ACTS))) { say(why, room, "the picture in the middle is not the last one, or not done"); return 0; }
    const char *wrong = "";
    if (!rsnet::times_put(with->net, *with->times, commands, t, before, now, middle, out, with->camera, fence, wrong)) { say(why, room, wrong); return 0; }
    [commands addCompletedHandler:^(id<MTLCommandBuffer>) { (void)with; }];      // the net stays until the chip is through with it
    return 1;
}

extern "C" float redstone_camera_share(void) { return share.load(); }

extern "C" const char *redstone_way(void)
{
    static char text[64];
    std::lock_guard<std::mutex> hold(lock);
    snprintf(text, sizeof text, "%s", way.c_str());
    return text;
}
