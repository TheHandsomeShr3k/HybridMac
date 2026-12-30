#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Lamps get into the same cells when each of their drawings goes to a layer of its own (WINMAC_M4_GRID_LAYERS, tools/metal/bridge/lamp-grid.h), and how much less time that takes. Needs a GPU, no game.
#
# Builds the Objective-C source inside metal-bridge.sh with a main of its own, and hands command words to its real submit: passes without a target, and in them boxes, as the title draws what its lamps reach,
# each five times (crates/winmac-gpu/src/touched.rs). The programs are this test's own. The pixel program sets bits in memory, one for each lamp and depth, and one for each drawing.
#
#   the same cells        60 grids of 1x1 to 200x120 cells with 1 to 20 boxes of 1 to 30 lamps: as before, with 2, 16 and 64 layers, with "grid" on trial, and with layers but a pipeline that is not marked for them
#                         (APART). What is in memory has to be the same to the last bit each time
#   the time              of a pass as the title has it, 40x23 cells and ten drawings
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-lamp-grid.XXXXXX")"
trap 'rm -f "$tmp/check" "$tmp/out" "$tmp/first" "$tmp/bits"; rmdir "$tmp"' EXIT

"$root/tools/macos/tests/with-bridge.sh" "$tmp/check" <<'TEST'
static NSString *const PROGRAMS = @R"MSL(
#include <metal_stdlib>
using namespace metal;
struct Lamp { packed_float3 at; float size; };
struct A { device const Lamp *lamps; device atomic_uint *cells; uint wide, first, work, drawing; };
struct V { float4 at [[position]]; uint lamp [[flat]]; float far; };
vertex V box(constant A &a [[buffer(2)]], uint n [[vertex_id]], uint i [[instance_id]]) {
    const Lamp l = a.lamps[a.first + i];
    const float3 p = float3(l.at) + (float3(n & 1, n >> 1 & 1, n >> 2 & 1) * 2 - 1) * l.size;
    return { float4(p.x * 1.2f, p.y * 2.1f, p.z - 0.1f, p.z), a.first + i, p.z };
}
fragment void sort(V v [[stage_in]], bool front [[front_facing]], constant A &a [[buffer(2)]]) {
    const uint2 p = uint2(v.at.xy);
    uint slice = uint(clamp(log2(max(v.far, 0.1f)) * 4 + 8, 0.0f, 31.0f));
    float x = v.far;
    for (uint k = 0; k < a.work; k++) x = fract(sin(x + float(k)) * 1.7f + 0.1f);
    if (x > 5) slice = 0;                                   // never: only so that the work is done
    device atomic_uint *const cell = a.cells + (p.y * a.wide + p.x) * 16;
    for (uint k = 0; k < 6; k++) atomic_fetch_or_explicit(cell + 2 * k + (slice >> 4 & 1), 1u << ((slice + v.lamp * 7 + k) & 31), memory_order_relaxed);
    atomic_fetch_or_explicit(cell + (front ? 12 : 13), 1u << (v.lamp & 31), memory_order_relaxed);
    atomic_fetch_or_explicit(cell + 14, 1u << (a.drawing & 31), memory_order_relaxed);
    atomic_fetch_add_explicit(cell + 15, 1u, memory_order_relaxed);
}
)MSL";
enum { LAMPS = 600, CELLS = 200 * 120, DRAWINGS = 20 };
struct args { u64 lamps, cells; uint32_t wide, first, work, drawing; };
static struct args args[64 * DRAWINGS];
static int n_args;
static u64 words[1 << 16], n_words, pipeline;
static id<MTLBuffer> lamps, cells, corners;
static _Atomic u64 completion, errors, gpu_ns;

static u64 handle(id o) { return (u64)(uintptr_t)(__bridge void *)o; }
static u64 two(uint32_t a, uint32_t b) { return a | (u64)b << 32; }
static u64 pair(float a, float b) { uint32_t x, y; memcpy(&x, &a, 4); memcpy(&y, &b, 4); return two(x, y); }
static void word(u64 kind, int n, const u64 *o) { words[n_words++] = kind | (u64)(n + 1) << 16; for (int i = 0; i < n; i++) words[n_words++] = o[i]; }
static uint32_t any(uint32_t below) { static uint32_t dice = 11; dice = dice * 1664525 + 1013904223; return (dice >> 8) % below; }
static float real(float from, float to) { return from + (to - from) * (float)any(65536) / 65535.0f; }
static double go(void)
{
    struct submit_args s = { (u64)(uintptr_t)words, n_words, 0, 0, 0 };
    const u64 before = atomic_load(&gpu_ns);
    submit(&s);
    if (!s.ok) { printf("a submission was refused at word %llu\n", s.bad); exit(2); }
    struct wait_args wait = { s.serial, 8000, 0 };
    wait_serial(&wait);
    if (wait.done < s.serial || atomic_load(&errors)) { printf("the GPU did not finish, or reported an error\n"); exit(2); }
    n_words = 0; n_args = 0;
    return (atomic_load(&gpu_ns) - before) / 1e6;
}
// A pass without a target: `n` boxes of so many lamps each, and every one of them again at the four corners of a cell.
static void grid(uint32_t w, uint32_t h, int n, const uint32_t *each, uint32_t work)
{
    static const float at[5][2] = { { 0, 0 }, { -0.499f, -0.499f }, { 0.499f, -0.499f }, { -0.499f, 0.499f }, { 0.499f, 0.499f } };
    u64 o[52] = { 0 };
    o[48] = w; o[49] = h; o[50] = o[51] = 1;
    word(K_PASS, 52, o);
    uint32_t first = 0;
    for (int d = 0; d < n; first += each[d++]) {
        struct args *const a = &args[n_args++];
        *a = (struct args){ lamps.gpuAddress, cells.gpuAddress, w, first, work, (uint32_t)d };
        word(K_RENDER_PIPELINE, 2, (u64[]){ pipeline, 0 });
        word(K_SCISSORS, 3, (u64[]){ 1, 0, two(w, h) });
        word(K_RASTER, 7, (u64[]){ 0, 0, 0, 0, 0, 0, 0 });
        for (u64 stage = 0; stage < 2; stage++) word(K_ARGS, 5, (u64[]){ stage, (u64)(uintptr_t)a, sizeof *a, 0, 0 });
        for (int c = 0; c < 5; c++) {
            word(K_VIEWPORTS, 4, (u64[]){ 1, pair(at[c][0], at[c][1]), pair(w, h), pair(0, 1) });
            word(K_DRAW_INDEXED, 8, (u64[]){ 3, 36, 0, handle(corners), 0, each[d], 0, 0 });
        }
    }
    word(K_END_PASS, 0, NULL);
    word(K_BARRIER, 0, NULL);
}
static int by_size(const void *a, const void *b) { const double x = *(const double *)a, y = *(const double *)b; return (x > y) - (x < y); }

int main(int argc, char **argv)
{
    struct init_args i = { ABI, 0, (u64)(uintptr_t)&completion, (u64)(uintptr_t)&errors, (u64)(uintptr_t)&gpu_ns };
    init(&i);
    if (!i.ok) { printf("skipped: no GPU for the bridge here (%s)\n", i.err); return 77; }
    if (!metal4_active()) { printf("skipped: no Metal 4 here\n"); return 77; }
    NSError *e = nil;
    id<MTLLibrary> l = [device newLibraryWithSource:PROGRAMS options:nil error:&e];
    if (!l) { printf("cannot start: %s\n", e.localizedDescription.UTF8String); return 2; }
    MTLRenderPipelineDescriptor *d = [MTLRenderPipelineDescriptor new];
    d.vertexFunction = [l newFunctionWithName:@"box"];
    d.fragmentFunction = [l newFunctionWithName:@"sort"];
    d.rasterSampleCount = 1;
    d.inputPrimitiveTopology = MTLPrimitiveTopologyClassTriangle;
    if (lg_may(argc < 2, 1)) d.maxVertexAmplificationCount = 2;         // as make_graphics has it
    id<MTLRenderPipelineState> made = [device newRenderPipelineStateWithDescriptor:d error:&e];
    if (!made) { printf("cannot start: %s\n", e.localizedDescription.UTF8String); return 2; }
    pipeline = hand_out(made);
    static const uint16_t box[36] = { 0,1,3, 0,3,2, 4,7,5, 4,6,7, 0,5,1, 0,4,5, 2,3,7, 2,7,6, 0,2,6, 0,6,4, 1,5,7, 1,7,3 };
    const MTLResourceOptions shared = MTLResourceStorageModeShared | MTLResourceHazardTrackingModeUntracked;
    corners = [device newBufferWithBytes:box length:sizeof box options:shared];
    lamps = [device newBufferWithLength:LAMPS * 16 options:shared];
    cells = [device newBufferWithLength:CELLS * 64 options:shared];
    make_resident(corners); make_resident(lamps); make_resident(cells);
    static const uint32_t sizes[6][2] = { { 40, 23 }, { 46, 26 }, { 60, 34 }, { 80, 45 }, { 1, 1 }, { 200, 120 } };
    for (int g = 0; g < 60; g++) @autoreleasepool {
        const uint32_t w = sizes[g % 6][0], h = sizes[g % 6][1];
        const int n = 1 + (int)any(DRAWINGS);
        uint32_t each[DRAWINGS];
        for (int k = 0; k < n; k++) each[k] = 1 + any(30);
        for (int k = 0; k < LAMPS; k++) {
            float *const p = (float *)lamps.contents + 4 * k;
            p[2] = real(1.5f, 7.5f); p[0] = real(-0.8f, 0.8f) * p[2]; p[1] = real(-0.45f, 0.45f) * p[2]; p[3] = real(0.1f, 1.4f);
        }
        memset(cells.contents, 0, CELLS * 64);
        grid(w, h, n, each, 8);
        go();
        u64 sum = 14695981039346656037ull, set = 0;
        const uint8_t *const b = cells.contents;
        for (size_t k = 0; k < CELLS * 64; k++) { sum = (sum ^ b[k]) * 1099511628211ull; set += b[k] != 0; }
        printf("bits %d %ux%u %d %016llx %llu\n", g, w, h, n, sum, set);
    }
    double ms[60];
    const uint32_t each[2] = { 4, 8 };
    for (int k = 0; k < 60; k++) @autoreleasepool { for (int m = 0; m < 6; m++) grid(40, 23, 2, each, 150); ms[k] = go() / 6; }
    qsort(ms + 20, 40, sizeof *ms, by_size);
    printf("time %.3f\n", ms[40]);
    return 0;
}
TEST

look() {
    name=$1; shift
    r=0
    env WINMAC_METAL4=1 WINMAC_METAL_RESIDENCY=1 "$@" > "$tmp/out" 2>&1 || r=$?
    if [ "$r" = 77 ]; then grep '^skipped' "$tmp/out"; exit 0; fi
    grep '^bits' "$tmp/out" > "$tmp/bits" || true
    if [ "$r" != 0 ] || [ "$(wc -l < "$tmp/bits")" -ne 60 ]; then cat "$tmp/out"; echo "FAILED ($r): $name"; exit 1; fi
    [ -f "$tmp/first" ] || cp "$tmp/bits" "$tmp/first"
    if ! cmp -s "$tmp/first" "$tmp/bits"; then diff "$tmp/first" "$tmp/bits" | head -8; echo "FAILED: other bits $name"; exit 1; fi
    printf '  %-34s the same cells, %s ms a pass\n' "$name" "$(sed -n 's/^time //p' "$tmp/out")"
}
look 'as before' "$tmp/check"
look 'with 2 layers' WINMAC_M4_GRID_LAYERS=2 "$tmp/check"
look 'with 16 layers' WINMAC_M4_GRID_LAYERS=16 "$tmp/check"
grep -q 'lamps are sorted into their grid on 16 layers' "$tmp/out" || { echo "FAILED: the log does not say it"; exit 1; }
look 'with 64 layers' WINMAC_M4_GRID_LAYERS=64 "$tmp/check"
look 'on trial' WINMAC_M4_TRIAL=30:grid "$tmp/check"
look '16 layers, a pipeline without them' WINMAC_M4_GRID_LAYERS=16 "$tmp/check" plain
echo "lamp grid tests on the chip passed"
