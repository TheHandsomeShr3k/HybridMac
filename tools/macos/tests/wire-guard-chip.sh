#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Wires that are drawn again cannot hold the graphics chip, and look as they did (WINMAC_WIRE_GUARD, K_WIRE_GUARD in tools/metal/bridge/wire-overlay.h). Needs a GPU, no game. wire-guard.sh goes through
# the same text without one.
#
# Builds the Objective-C source inside metal-bridge.sh with a main of its own, and hands command words to its real submit, the ones that crates/winmac-gpu/src/metal/wire_overlay.rs records. The program that
# stands for the title's takes its points from memory as they are: thin bands for a wire, or any numbers, as when something else has been written there.
#
#   wires                 the mask with the guard is the same as without it, to the last bit, for mesh groups, plain draws and draws with indices
#   any numbers           with nine draws of one wire in a small picture it is measured what they take without the guard. Then with the guard: more and more of them, up to 64 wires of 22 groups at 1920x1080.
#                         No submission may take 60 ms, or the test stops there, and nothing of them is in the mask while the wires beside them are
#   other memory          what the wires read is noted in one submission. Then the processor writes over some of it, as a title may once it has been told that the first is done, and a second submission draws
#                         them: a wire with other numbers in a constant or with another buffer is left out, and only that one
#
# The steps are small, and the first submission that takes too long ends the test. All of it is far below what macOS would stop.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
check=$(mktemp "${TMPDIR:-/tmp}/winmac-wire-guard.XXXXXX")
out=$(mktemp "${TMPDIR:-/tmp}/winmac-wire-guard.XXXXXX")
trap 'rm -f "$check" "$out"' EXIT

"$root/tools/macos/tests/with-bridge.sh" "$check" <<'TEST'
static NSString *const PROGRAMS = @R"MSL(
#include <metal_stdlib>
using namespace metal;
struct V { float4 at [[position]]; };
struct A { device const packed_float3 *points; ulong nothing; };
[[mesh, max_total_threads_per_threadgroup(128)]] void groups(mesh<V, void, 256, 128, topology::triangle> out, constant A &a [[buffer(2)]], uint i [[thread_index_in_threadgroup]], uint3 g [[threadgroup_position_in_grid]]) {
    // Two triangles for four points: 64 threads have work.
    if (i == 0) out.set_primitive_count(128);
    if (i >= 64) return;
    const uint q = 64 * g.x + i;
    for (uint k = 0; k < 4; k++) out.set_vertex(4 * i + k, V{ float4(float3(a.points[4 * q + k]), 1) });
    const uint o[6] = { 0, 1, 2, 2, 1, 3 };
    for (uint k = 0; k < 6; k++) out.set_index(6 * i + k, 4 * i + o[k]);
}
vertex V points(constant A &a [[buffer(2)]], uint i [[vertex_id]]) {
    const uint o[6] = { 0, 1, 2, 2, 1, 3 };
    return { float4(float3(a.points[4 * (i / 6) + o[i % 6]]), 1) };
}
vertex V nowhere() { return { float4(-2, -2, 0, 1) }; }
)MSL";
enum { MOST = 80, GROUPS = 22, BYTES = GROUPS * 64 * 4 * 12 };
static const uint32_t SMALL[2] = { 63, 35 };                 // as wire_overlay.rs has it
struct args { u64 points, more[7]; };                         // 64 bytes, as the title's are
struct wire { int kind; uint32_t groups; id<MTLBuffer> points; struct args args; uint32_t look, looks; };       // kind: 0 a plain draw, 1 with indices, 3 mesh groups
static struct wire wires[MOST];
static int n_wires, metal4;
static u64 p_draws[2], p_counts[2], words[1 << 17], n_words;   // by mesh or not
static id<MTLBuffer> indices, heap;
static id<MTLTexture> depth, small;
static _Atomic u64 completion, errors, gpu_ns;
static uint8_t frag[48];
static double last_ms;
static uint32_t n_looks;                                      // so many entries of the heap are in use, and note FIRST + k is entry k's
enum { FIRST = WIRE_LOOKS - 256 };

static u64 handle(id o) { return (u64)(uintptr_t)(__bridge void *)o; }
static u64 two(uint32_t a, uint32_t b) { return a | (u64)b << 32; }
static u64 pair(float a, float b) { uint32_t x, y; memcpy(&x, &a, 4); memcpy(&y, &b, 4); return two(x, y); }
static void word(u64 kind, int n, const u64 *o) { words[n_words++] = kind | (u64)(n + 1) << 16; for (int i = 0; i < n; i++) words[n_words++] = o[i]; }
static uint32_t any(void) { static uint32_t dice = 5; dice = dice * 1664525 + 1013904223; return dice >> 8; }
static float real(float from, float to) { return from + (to - from) * (float)(any() & 0xffff) / 65535.0f; }
static id<MTLTexture> texture(MTLPixelFormat f, uint32_t w, uint32_t h, MTLStorageMode s)
{
    MTLTextureDescriptor *t = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:f width:w height:h mipmapped:NO];
    t.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
    t.storageMode = s;
    id<MTLTexture> made = [device newTextureWithDescriptor:t];
    make_resident(made);
    return made;
}
static void go(void)
{
    struct submit_args s = { (u64)(uintptr_t)words, n_words, 0, 0, 0 };
    const u64 before = atomic_load(&gpu_ns);
    submit(&s);
    if (!s.ok) { printf("a submission was refused at word %llu\n", s.bad); exit(2); }
    struct wait_args wait = { s.serial, 8000, 0 };
    wait_serial(&wait);
    if (wait.done < s.serial || atomic_load(&errors)) { printf("the GPU did not finish, or reported an error\n"); exit(2); }
    last_ms = (atomic_load(&gpu_ns) - before) / 1e6;
    n_words = 0;
    if (last_ms > 60) { printf("a submission took %.1f ms: too long, so nothing more is tried\n", last_ms); exit(1); }
}
// A band from one side of the picture to the other that hangs through, some thousandths of its height thick; or any numbers.
static void wire(int kind, uint32_t groups, int numbers)
{
    struct wire *const w = &wires[n_wires++];
    *w = (struct wire){ .kind = kind, .groups = groups };
    w->points = [device newBufferWithLength:BYTES options:MTLResourceStorageModeShared | MTLResourceHazardTrackingModeUntracked];
    make_resident(w->points);
    w->args.points = w->points.gpuAddress;
    float *p = w->points.contents;
    const float y0 = real(-0.8f, 0.8f), y1 = real(-0.8f, 0.8f), sag = real(0.02f, 0.2f), thick = real(0.0008f, 0.006f), z = real(0.01f, 0.05f);
    const uint32_t n = groups * 64;
    for (uint32_t q = 0; q < n; q++) for (int k = 0; k < 4; k++, p += 3) {
        const float t = (float)(q + (k & 1)) / n, x = 2.1f * t - 1.05f;
        p[0] = x; p[1] = y0 + (y1 - y0) * t - sag * (1 - (2 * t - 1) * (2 * t - 1)) + (k >> 1) * thick; p[2] = z;
        if (numbers) { p[0] = real(-3, 3); p[1] = real(-3, 3); p[2] = real(0, 1); }
    }
}
static void clear_wires(void) { for (int i = 0; i < n_wires; i++) wires[i].points = nil; n_wires = 0; n_looks = 0; }
static void entry(struct wire *w, uint32_t offset, uint32_t bytes)       // the wire's tables name that part of its memory as well
{
    u64 *const e = (u64 *)heap.contents + 3 * n_looks;
    e[0] = w->points.gpuAddress + offset; e[1] = 0; e[2] = bytes;
    if (!w->looks++) w->look = FIRST + n_looks;
    n_looks++;
}
static void look(int compares)
{
    u64 o[4 + 128] = { WIRE_LOOK, (u64)compares, handle(heap), two(FIRST, n_looks) };
    for (uint32_t k = 0; k < n_looks; k++) ((uint32_t *)(o + 4))[k] = k;
    word(K_WIRE_GUARD, (int)(4 + (n_looks + 1) / 2), o);
    word(K_BARRIER, 0, NULL);
}
static void begin(u64 target, u64 actions, uint32_t w, uint32_t h)
{
    u64 o[52] = { target, 0, actions };
    o[48] = w; o[49] = h; o[50] = o[51] = 1;
    word(K_PASS, 52, o);
}
static void state(const struct wire *w, u64 pipeline, uint32_t width, uint32_t height)
{
    word(K_RENDER_PIPELINE, 2, (u64[]){ pipeline, 0 });
    word(K_ARGS, 5, (u64[]){ 1, (u64)(uintptr_t)frag, sizeof frag, 0, 0 });
    word(K_SCISSORS, 3, (u64[]){ 1, 0, two(width, height) });
    word(K_RASTER, 7, (u64[]){ 0, 0, 0, 0, 0, 0, 0 });
    word(K_ARGS, 5, (u64[]){ w->kind == 3 ? 2 : 0, (u64)(uintptr_t)&w->args, sizeof w->args, 0, 0 });
}
static void draw(const struct wire *w)
{
    const u64 n = w->groups * 64 * 6;
    if (w->kind == 0) word(K_DRAW, 5, (u64[]){ 3, 0, n, 1, 0 });
    else if (w->kind == 1) word(K_DRAW_INDEXED, 8, (u64[]){ 3, n, 1, handle(indices), 256, 1, 0, 0 });
    else word(K_DRAW_MESH, 6, (u64[]){ w->groups, 1, 1, 128, 1, 1 });
}
static void view(float w, float h, float x, float y) { word(K_VIEWPORTS, 4, (u64[]){ 1, pair(x, y), pair(w, h), pair(0, 1) }); }
// The mask of all wires, as numbers. guard: as wire_overlay.rs records it by itself, else as with WINMAC_WIRE_GUARD=0.
static NSData *mask(uint32_t w, uint32_t h, int guard)
{
    id<MTLTexture> const to = texture(MTLPixelFormatR16Float, w, h, MTLStorageModeShared);
    n_words = 0;
    if (guard) {
        begin(handle(small), WIRE_SEES | 2 | 1 << 8, SMALL[0], SMALL[1]);
        for (int i = 0; i < n_wires; i++) {
            state(&wires[i], p_counts[wires[i].kind == 3], SMALL[0], SMALL[1]);
            view(SMALL[0], SMALL[1], 0, 0);
            word(K_WIRE_GUARD, 2, (u64[]){ WIRE_COUNT, (u64)i });
            draw(&wires[i]);
        }
        word(K_END_PASS, 0, NULL);
        word(K_BARRIER, 0, NULL);
        if (n_looks) look(1);
        u64 o[3 + 4 * MOST], n = 0;
        const uint32_t all = SMALL[0] * SMALL[1];
        o[n++] = WIRE_DECIDE; o[n++] = two((uint32_t)n_wires, all / 4); o[n++] = two(all, all);
        for (int i = 0; i < n_wires; i++) {
            const struct wire *const v = &wires[i];
            const uint32_t c = v->groups * 64 * 6, asked[5] = { v->kind == 3 ? v->groups : c, 1, v->kind == 3 ? 1 : 0, 0, 0 };
            o[n++] = two(asked[0], asked[1]); o[n++] = two(asked[2], asked[3]); o[n++] = two(asked[4], v->look); o[n++] = v->looks;
        }
        word(K_WIRE_GUARD, (int)n, o);
        word(K_BARRIER, 0, NULL);
    }
    begin(handle(to), 1, w, h);
    for (int i = 0; i < n_wires; i++) {
        state(&wires[i], p_draws[wires[i].kind == 3], w, h);
        for (int s = 0; s < 9; s++) {
            view(w, h, (s % 3 - 1) / 3.0f, (s / 3 - 1) / 3.0f);
            if (!guard) draw(&wires[i]);
            else if (wires[i].kind == 0) word(K_WIRE_GUARD, 6, (u64[]){ WIRE_DRAW, (u64)i, 0, 3, 0, 0 });
            else if (wires[i].kind == 1) word(K_WIRE_GUARD, 6, (u64[]){ WIRE_DRAW, (u64)i, 1, 3 | 1 << 16, handle(indices), 256 });
            else word(K_WIRE_GUARD, 6, (u64[]){ WIRE_DRAW, (u64)i, 3, 128, 1, 1 });
        }
    }
    word(K_END_PASS, 0, NULL);
    go();
    NSMutableData *const d = [NSMutableData dataWithLength:2ull * w * h];
    [to getBytes:d.mutableBytes bytesPerRow:2 * w fromRegion:MTLRegionMake2D(0, 0, w, h) mipmapLevel:0];
    return d;
}
static u64 lit(NSData *d) { u64 n = 0; const uint16_t *p = d.bytes; for (NSUInteger i = 0; i < d.length / 2; i++) n += p[i] != 0; return n; }
static struct wire_said said(void) { return *(const struct wire_said *)wire_guard_said.contents; }
static void same(NSData *a, NSData *b, const char *what) { if (![a isEqualToData:b]) { printf("%s: another mask (%llu and %llu pixels)\n", what, lit(a), lit(b)); exit(1); } }

int main(void)
{
    struct init_args i = { ABI, 0, (u64)(uintptr_t)&completion, (u64)(uintptr_t)&errors, (u64)(uintptr_t)&gpu_ns };
    init(&i);
    if (!i.ok) { printf("skipped: no GPU for the bridge here (%s)\n", i.err); return 77; }
    metal4 = metal4_active();
    printf("%s\n", metal4 ? "Metal 4" : "the older way");
    NSError *e = nil;
    id<MTLLibrary> l = [device newLibraryWithSource:PROGRAMS options:nil error:&e];
    if (!l) { printf("cannot start: %s\n", e.localizedDescription.UTF8String); return 2; }
    const u64 add = 1 | 1 << 1 | 1 << 6 | 0 << 11 | 1 << 14 | 1 << 19 | 4 << 24 | 15u << 27, plain = 15u << 27, threads[3] = { 128, 1, 1 };
    for (int mesh = 0; mesh < 2; mesh++) {
        char why[256] = "";
        id<MTLFunction> f = [l newFunctionWithName:mesh ? @"groups" : @"points"];
        id<MTLRenderPipelineState> d = wire_overlay_pipeline(f, mesh, 3, threads, MTLPixelFormatR16Float, add, 1, why, sizeof why), c = wire_overlay_pipeline(f, mesh, 3, threads, MTLPixelFormatR8Unorm, plain, 1, why, sizeof why);
        if (!d || !c) { printf("cannot start: %s\n", why); return 2; }
        p_draws[mesh] = hand_out(d); p_counts[mesh] = hand_out(c);
    }
    enum { INDICES = GROUPS * 64 * 6 };
    indices = [device newBufferWithLength:256 + 4 * INDICES options:MTLResourceStorageModeShared | MTLResourceHazardTrackingModeUntracked];
    for (uint32_t k = 0; k < INDICES; k++) ((uint32_t *)indices.contents)[64 + k] = k;
    make_resident(indices);
    heap = [device newBufferWithLength:24 * 256 options:MTLResourceStorageModeShared | MTLResourceHazardTrackingModeUntracked];
    make_resident(heap);
    small = texture(MTLPixelFormatR8Unorm, SMALL[0], SMALL[1], MTLStorageModePrivate);
    depth = texture(MTLPixelFormatDepth32Float, 640, 360, MTLStorageModePrivate);
    { u64 o[52] = { 0 }; o[40] = handle(depth); o[42] = 1; o[43] = 0; o[48] = 640; o[49] = 360; o[50] = o[51] = 1; word(K_PASS, 52, o); word(K_END_PASS, 0, NULL); go(); }     // nothing in front of the wires
    struct { u64 depth; float scale[2], offset[2], k, near_z, fade, weight; uint32_t flags, pad; } wa = { depth.gpuResourceID._impl, { 0.3f, 0.3f }, { 0, 0 }, 1.01f, 0.1f, 0, 1 / 9.0f, 1, 0 };
    _Static_assert(sizeof wa == 48, "struct WireArgs");
    memcpy(frag, &wa, 48);

    // Wires: the same mask, bit for bit.
    static const uint32_t sizes[4][2] = { { 256, 144 }, { 1280, 720 }, { 1920, 1080 }, { 3840, 2160 } };
    for (int kind = 0; kind < 4; kind++) @autoreleasepool {
        if (kind == 2) continue;
        clear_wires();
        for (int n = 0; n < 24; n++) wire(kind, 1 + any() % 3, 0);
        for (int s = 0; s < 4; s++) @autoreleasepool {
            NSData *const without = mask(sizes[s][0], sizes[s][1], 0);
            const double ms = last_ms;
            NSData *const with = mask(sizes[s][0], sizes[s][1], 1);
            const struct wire_said q = said();
            same(without, with, "wires");
            if (!lit(with) || q.large || q.other) { printf("wires: %llu pixels, %u and %u left out\n", lit(with), q.large, q.other); return 1; }
            printf("24 wires, %s, %ux%u: the same %llu pixels; %.2f ms without the guard, %.2f ms with it; the largest filled %.1f %% of the picture\n", kind == 0 ? "plain draws" : kind == 1 ? "with indices" : "mesh groups",
                   sizes[s][0], sizes[s][1], lit(with), ms, last_ms, 100.0 * q.one / (SMALL[0] * SMALL[1]));
        }
    }

    // Any numbers. Without the guard only as far as it is harmless.
    clear_wires();
    wire(3, 1, 1);
    double without = 0;
    @autoreleasepool { const u64 n = lit(mask(256, 144, 0)); without = last_ms; printf("any numbers, one wire of one group at 256x144 without the guard: %llu of %u pixels, %.2f ms\n", n, 256 * 144, without); if (n < 10000) { printf("that proves nothing\n"); return 1; } }
    @autoreleasepool { const uint32_t was = said().large; if (lit(mask(256, 144, 1)) || said().large != was + 1) { printf("it was drawn all the same\n"); return 1; } printf("with it: none, %.2f ms\n", last_ms); }
    double most = 0;
    for (int bad = 1; bad <= 64; bad *= 4) for (uint32_t groups = 1; groups <= GROUPS; groups = groups == 1 ? 6 : groups == 6 ? GROUPS : GROUPS + 1) for (int s = 0; s < 3; s++) @autoreleasepool {
        clear_wires();
        for (int n = 0; n < 8; n++) wire(3, 1 + n % 3, 0);
        NSData *const wanted = mask(sizes[s][0], sizes[s][1], 0);
        for (int n = 0; n < bad; n++) wire(3, groups, 1);
        const uint32_t was = said().large;
        same(wanted, mask(sizes[s][0], sizes[s][1], 1), "wires beside any numbers");
        if (said().large != was + (uint32_t)bad) { printf("%u of %d were left out\n", said().large - was, bad); return 1; }
        if (last_ms > most) most = last_ms;
        if (s == 2) printf("8 wires and %2d of any numbers with %2u groups each, 1920x1080: only the wires, %.2f ms\n", bad, groups, last_ms);
    }
    printf("the longest submission with the guard: %.2f ms\n", most);

    // What a wire is made of is not what it was.
    clear_wires();
    for (int n = 0; n < 8; n++) { wire(3, 2, 0); entry(&wires[n], 0, 1024); entry(&wires[n], BYTES / 2, 64); entry(&wires[n], 2048, 8192); }
    n_words = 0;
    look(0);
    go();
    printf("%u notes: %.2f ms\n", n_looks, last_ms);
    @autoreleasepool { const struct wire_said was = said(); same(mask(1280, 720, 0), mask(1280, 720, 1), "memory as it was"); if (said().other != was.other || said().beside != was.beside) { printf("a wire was left out though nothing had changed\n"); return 1; } }
    @autoreleasepool {
        ((uint8_t *)wires[1].points.contents)[1020] ^= 1;                               // in a constant
        ((uint8_t *)wires[4].points.contents)[BYTES / 2] ^= 0x80;                       // in another one
        ((u64 *)heap.contents)[3 * 3 * 6] = wires[0].points.gpuAddress;                 // wire 6 has another buffer
        ((uint8_t *)wires[2].points.contents)[2048] ^= 1;                               // at the beginning of a larger one: this alone does not count
        const struct wire_said was = said();
        NSData *const got = mask(1280, 720, 1);
        if (said().other != was.other + 3 || said().beside != was.beside + 1) { printf("%u of 3 wires with other memory were left out, and %u of 1 only counted\n", said().other - was.other, said().beside - was.beside); return 1; }
        static const int gone[3] = { 6, 4, 1 };
        for (int n = 0; n < 3; n++) { for (int k = gone[n]; k + 1 < n_wires; k++) wires[k] = wires[k + 1]; n_wires--; }
        n_looks = 0;
        same(mask(1280, 720, 0), got, "other memory");
        printf("other memory: those three wires are left out and no other\n");
    }
    return 0;
}
TEST

look() {
    r=0
    env WINMAC_METAL_RESIDENCY=1 "$@" "$check" > "$out" 2>&1 || r=$?
    grep -v -e '^GPUCLOCK' -e '^winmac_metal' "$out" | sed 's/^/  /'
    grep '^winmac_metal: .*wire' "$out" | tail -2 | sed 's/^/  /' || true
    if [ "$r" = 77 ]; then exit 0; fi
    if [ "$r" != 0 ]; then echo "FAILED ($r)"; exit 1; fi
}
look WINMAC_METAL4=1
look WINMAC_METAL4=0
echo "wire guard tests on the chip passed"
