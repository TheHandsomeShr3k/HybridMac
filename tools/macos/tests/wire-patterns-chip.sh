#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# In how many places of a pixel a wire is looked for that is drawn again (WINMAC_WIRE_AA, WIRE_TILE in tools/metal/bridge/wire-overlay.h). Needs a GPU, no game. wire-look.sh goes through the same program
# without one, and a_thin_wire_is_missed_less_often_than_with_the_grid in crates/winmac-gpu/src/metal/wire_overlay.rs through the places.
#
# Builds the Objective-C source inside metal-bridge.sh with a main of its own, and hands command words to its real submit, as crates/winmac-gpu/src/metal/wire_overlay.rs records them.
#
#   thin bands            of four widths in 33 directions, with each pattern: in how many pixels along a band nothing of it is in the mask, beside what the places say that this test calculates by itself. So
#                         it also says whether this chip has its samples where Metal says they are. The mean of the mask has to be as much as the band is wide
#   afterwards            the grid gives the same mask as before the others, to the last bit: a pass with one sample a pixel after one with eight has nothing left of it
#   time                  24, 88 and 279 wires at 1920x1080, 2560x1440 and 3840x2160 with each pattern, and at 1920x1080 the most that WINMAC_WIRE_GUARD lets through
#
# No submission may take 60 ms, or the test stops there. The last ones take the longest, by calculation 3 to 20 ms.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
check=$(mktemp "${TMPDIR:-/tmp}/winmac-wire-patterns.XXXXXX")
out=$(mktemp "${TMPDIR:-/tmp}/winmac-wire-patterns.XXXXXX")
trap 'rm -f "$check" "$out"' EXIT

# The patterns below are the ones that winmac.exe draws with.
rust="$root/crates/winmac-gpu/src/metal/wire_overlay.rs"
for line in '"9x1" => (\[1, 6, 0, 4, 7, 2, 3, 8, 5\]' '"5x4" => (moved(&\[(-7.0, 6.0), (-33.0, -10.0), (-26.0, 14.0), (47.0, -9.0), (19.0, -1.0)\]), 4)' '"3x8" => (moved(&\[(7.0, 5.0), (0.0, -17.0), (-7.0, 12.0)\]), 8)' '"5x8" => (turned(&\[(16.0, 2.0)\], 40.0), 8)'; do
    grep -q "$line" "$rust" || { echo "another pattern in $rust: $line"; exit 1; }
done

"$root/tools/macos/tests/with-bridge.sh" "$check" <<'TEST'
static NSString *const PROGRAMS = @R"MSL(
#include <metal_stdlib>
using namespace metal;
struct V { float4 at [[position]]; };
struct A { float2 size; float slope, first, apart, thick[4]; uint parts, more[6]; };
// Band number `band`: `parts` pieces from one side of the picture to the other. The arguments are in pixels.
static float4 corner(constant A &a, uint band, uint piece, uint c) {
    const float x = -8 + (a.size.x + 16) * float(piece + (c & 1)) / float(a.parts);
    const float y = a.first + a.apart * float(band) + a.slope * x + (float(c >> 1) - 0.5f) * a.thick[band % 4] * sqrt(1 + a.slope * a.slope);
    return float4(float2(x, y) / a.size * float2(2, -2) + float2(-1, 1), 0.02f, 1);
}
vertex V bands(constant A &a [[buffer(2)]], uint i [[vertex_id]], uint band [[instance_id]]) {
    const uint o[6] = { 0, 1, 2, 2, 1, 3 };
    return { corner(a, band, i / 6, o[i % 6]) };
}
[[mesh, max_total_threads_per_threadgroup(128)]] void groups(mesh<V, void, 256, 128, topology::triangle> out, constant A &a [[buffer(2)]], uint i [[thread_index_in_threadgroup]], uint3 g [[threadgroup_position_in_grid]]) {
    if (i == 0) out.set_primitive_count(128);
    if (i >= 64) return;
    for (uint k = 0; k < 4; k++) out.set_vertex(4 * i + k, V{ corner(a, g.y, 64 * g.x + i, k) });
    const uint o[6] = { 0, 1, 2, 2, 1, 3 };
    for (uint k = 0; k < 6; k++) out.set_index(6 * i + k, 4 * i + o[k]);
}
)MSL";
struct args { float size[2], slope, first, apart, thick[4]; uint32_t parts, more[6]; };
_Static_assert(sizeof(struct args) == 64, "as the title's are");
enum { GRID, ROWS, FIVE4, THREE8, FIVE8, PATTERNS };
static const char *const names[PATTERNS] = { "grid", "9x1", "5x4", "3x8", "5x8" };
static struct pattern { int draws, samples; float at[9][2]; } patterns[PATTERNS];
static u64 pipelines[PATTERNS][2], words[1 << 18], n_words, tiles[PATTERNS];       // by mesh or not
static uint32_t tile_size[PATTERNS][2];
static id<MTLTexture> depth;
static _Atomic u64 completion, errors, gpu_ns;
static uint8_t frag[48];
static double last_ms;

static u64 handle(id o) { return (u64)(uintptr_t)(__bridge void *)o; }
static u64 two(uint32_t a, uint32_t b) { return a | (u64)b << 32; }
static u64 pair(float a, float b) { uint32_t x, y; memcpy(&x, &a, 4); memcpy(&y, &b, 4); return two(x, y); }
static void word(u64 kind, int n, const u64 *o) { words[n_words++] = kind | (u64)(n + 1) << 16; for (int i = 0; i < n; i++) words[n_words++] = o[i]; }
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
static void moved(struct pattern *p, int samples, int n, const float by[][2])
{
    *p = (struct pattern){ n, samples };
    for (int i = 0; i < n; i++) for (int k = 0; k < 2; k++) p->at[i][k] = by[i][k] / 128;
}
static void turned(struct pattern *p, int samples, int n, const float (*of)[2], float unit)
{
    p->draws = 1; p->samples = samples;
    for (int i = 0; i < n; i++) for (int k = 0; k < 4; k++, p->draws++) {
        const float a = of[i][0], b = of[i][1], t[4][2] = { { a, b }, { -b, a }, { -a, -b }, { b, -a } };
        p->at[p->draws][0] = t[k][0] / unit; p->at[p->draws][1] = t[k][1] / unit;
    }
}
static void draw_all(int which, int mesh, id<MTLTexture> to, const struct args *all, int n, uint32_t bands)
{
    const struct pattern *const p = &patterns[which];
    const uint32_t w = (uint32_t)to.width, h = (uint32_t)to.height;
    const float weight = 1.0f / p->draws;
    memcpy(frag + 36, &weight, 4);
    if (p->samples > 1 && (tile_size[which][0] != w || tile_size[which][1] != h)) {
        // As winmac.exe asks for it.
        struct texture_args t = { .type = 4, .format = MTLPixelFormatR16Float, .width = w, .height = h, .depth = 1, .layers = 1, .levels = 1, .samples = (u64)p->samples, .usage = 4, .storage = 3 };
        make_texture(&t);
        if (!t.ok || t.resource_id) { printf("no picture in tile memory with %d samples\n", p->samples); exit(1); }
        tiles[which] = t.handle; tile_size[which][0] = w; tile_size[which][1] = h;
    }
    u64 o[52] = { handle(to), 0, 1 };
    if (p->samples > 1) { o[2] |= WIRE_TILE; o[6] = tiles[which]; }
    o[48] = w; o[49] = h; o[50] = (u64)p->samples; o[51] = 1;
    word(K_PASS, 52, o);
    word(K_RENDER_PIPELINE, 2, (u64[]){ pipelines[which][mesh], 0 });
    word(K_ARGS, 5, (u64[]){ 1, (u64)(uintptr_t)frag, sizeof frag, 0, 0 });
    word(K_SCISSORS, 3, (u64[]){ 1, 0, two(w, h) });
    word(K_RASTER, 7, (u64[]){ 0, 0, 0, 0, 0, 0, 0 });
    for (int i = 0; i < n; i++) {
        word(K_ARGS, 5, (u64[]){ mesh ? 2 : 0, (u64)(uintptr_t)&all[i], sizeof all[i], 0, 0 });
        for (int s = 0; s < p->draws; s++) {
            word(K_VIEWPORTS, 4, (u64[]){ 1, pair(p->at[s][0], p->at[s][1]), pair(w, h), pair(0, 1) });
            if (mesh) word(K_DRAW_MESH, 6, (u64[]){ all[i].parts / 64, bands, 1, 128, 1, 1 });
            else word(K_DRAW, 5, (u64[]){ 3, 0, 6 * all[i].parts, bands, 0 });
        }
    }
    word(K_END_PASS, 0, NULL);
}
// Where the samples of a pixel are by Metal's documentation, in sixteenths.
static const float own1[1][2] = { { 8, 8 } }, own4[4][2] = { { 6, 2 }, { 14, 6 }, { 2, 10 }, { 10, 14 } }, own8[8][2] = { { 9, 5 }, { 7, 11 }, { 13, 9 }, { 5, 3 }, { 3, 13 }, { 1, 7 }, { 11, 15 }, { 15, 1 } };

int main(void)
{
    struct init_args i = { ABI, 0, (u64)(uintptr_t)&completion, (u64)(uintptr_t)&errors, (u64)(uintptr_t)&gpu_ns };
    init(&i);
    if (!i.ok) { printf("skipped: no GPU for the bridge here (%s)\n", i.err); return 77; }
    printf("%s, %s, four samples: %s, eight: %s\n", metal4_active() ? "Metal 4" : "the older way", device.name.UTF8String, [device supportsTextureSampleCount:4] ? "yes" : "no", [device supportsTextureSampleCount:8] ? "yes" : "no");
    static const int rows[9] = { 1, 6, 0, 4, 7, 2, 3, 8, 5 };
    patterns[GRID] = patterns[ROWS] = (struct pattern){ 9, 1 };
    for (int k = 0; k < 9; k++) {
        patterns[GRID].at[k][0] = (k % 3 - 1) / 3.0f; patterns[GRID].at[k][1] = (k / 3 - 1) / 3.0f;
        patterns[ROWS].at[k][0] = (k - 4) / 9.0f; patterns[ROWS].at[k][1] = (rows[k] - 4) / 9.0f;
    }
    moved(&patterns[FIVE4], 4, 5, (const float[5][2]){ { -7, 6 }, { -33, -10 }, { -26, 14 }, { 47, -9 }, { 19, -1 } });
    moved(&patterns[THREE8], 8, 3, (const float[3][2]){ { 7, 5 }, { 0, -17 }, { -7, 12 } });
    turned(&patterns[FIVE8], 8, 1, (const float[1][2]){ { 16, 2 } }, 40);
    NSError *e = nil;
    id<MTLLibrary> l = [device newLibraryWithSource:PROGRAMS options:nil error:&e];
    if (!l) { printf("cannot start: %s\n", e.localizedDescription.UTF8String); return 2; }
    const u64 add = 1 | 1 << 1 | 1 << 6 | 0 << 11 | 1 << 14 | 1 << 19 | 4 << 24 | 15u << 27, threads[3] = { 128, 1, 1 };
    for (int which = 0; which < PATTERNS; which++) for (int mesh = 0; mesh < 2; mesh++) {
        char why[256] = "";
        id<MTLRenderPipelineState> d = wire_overlay_pipeline([l newFunctionWithName:mesh ? @"groups" : @"bands"], mesh, 3, threads, MTLPixelFormatR16Float, add, (u64)patterns[which].samples, why, sizeof why);
        if (d) pipelines[which][mesh] = hand_out(d);
        else if (![device supportsTextureSampleCount:(NSUInteger)patterns[which].samples]) printf("%s: %s, so wires are drawn with the grid there\n", names[which], why);
        else { printf("cannot start: %s\n", why); return 2; }
    }
    char why[256] = "";
    if (wire_overlay_pipeline([l newFunctionWithName:@"bands"], 0, 3, threads, MTLPixelFormatR16Float, add, 3, why, sizeof why) || !why[0]) { printf("three samples a pixel were not refused\n"); return 1; }
    depth = texture(MTLPixelFormatDepth32Float, 640, 360, MTLStorageModePrivate);
    { u64 o[52] = { 0 }; o[40] = handle(depth); o[42] = 1; o[43] = 0; o[48] = 640; o[49] = 360; o[50] = o[51] = 1; word(K_PASS, 52, o); word(K_END_PASS, 0, NULL); go(); }     // nothing in front of the wires
    struct { u64 depth; float scale[2], offset[2], k, near_z, fade, weight; uint32_t flags, pad; } wa = { depth.gpuResourceID._impl, { 0.3f, 0.3f }, { 0, 0 }, 1.01f, 0.1f, 0, 1, 1, 0 };
    _Static_assert(sizeof wa == 48, "struct WireArgs");
    memcpy(frag, &wa, 48);

    // Thin bands. 16 of them in 512 x 512, 27 pixels one below the other: the directions beside upright are the same with x and y changed, and stay out.
    enum { SIZE = 512, BANDS = 16, WAYS = 33 };
    static const float thick[4] = { 0.05f, 0.1f, 0.2f, 0.4f };
    static uint16_t got[SIZE * SIZE], first[WAYS][SIZE * SIZE];
    id<MTLTexture> const to = texture(MTLPixelFormatR16Float, SIZE, SIZE, MTLStorageModeShared);
    double gaps[PATTERNS][4] = { 0 };
    for (int round = 0; round < PATTERNS + 1; round++) @autoreleasepool {
        const int which = round < PATTERNS ? round : GRID;
        const struct pattern *const p = &patterns[which];
        if (!pipelines[which][0]) continue;
        const float (*const own)[2] = p->samples == 8 ? own8 : p->samples == 4 ? own4 : own1;
        double none[4] = { 0 }, should[4] = { 0 }, sum[4] = { 0 }, n[4] = { 0 };
        for (int way = 0; way < WAYS; way++) {
            const float slope = tanf((way - 16) / 16.0f * 0.785398f);
            struct args a = { { SIZE, SIZE }, slope, 40 + way * 0.618f + (slope < 0 ? -slope * SIZE : 0), 27.236f, { thick[0], thick[1], thick[2], thick[3] }, 128 };
            draw_all(which, way & 1, to, &a, 1, BANDS);
            go();
            [to getBytes:got bytesPerRow:2 * SIZE fromRegion:MTLRegionMake2D(0, 0, SIZE, SIZE) mipmapLevel:0];
            if (!round) memcpy(first[way], got, sizeof got);
            if (round == PATTERNS && memcmp(first[way], got, sizeof got)) { printf("the grid gives another mask after the other patterns\n"); return 1; }
            for (int b = 0; b < BANDS; b++) for (int x = 0; x < SIZE; x++) {
                const float middle = a.first + a.apart * b + slope * (x + 0.5f), half = thick[b % 4] / 2 * sqrtf(1 + slope * slope);
                const int y0 = (int)floorf(middle) - 3;
                if (y0 < 0 || y0 + 7 > SIZE) continue;
                float all = 0;
                for (int y = y0; y < y0 + 7; y++) all += (float)*(__fp16 *)&got[y * SIZE + x];
                int hits = 0;
                for (int s = 0; s < p->draws; s++) for (int k = 0; k < p->samples; k++) {
                    const float sx = x + own[k][0] / 16 - p->at[s][0], sy = own[k][1] / 16 - p->at[s][1], d = a.first + a.apart * b + slope * sx - sy;
                    hits += fabsf(d - roundf(d)) < half;
                }
                none[b % 4] += all == 0; should[b % 4] += hits == 0; sum[b % 4] += all / (2 * half);
                n[b % 4]++;
            }
        }
        if (round == PATTERNS) { printf("afterwards the grid gives the same mask as at first\n"); continue; }
        printf("%-4s missed in 100 pixels along a band, 0.05 / 0.1 / 0.2 / 0.4 wide: %5.1f %5.1f %5.1f %5.1f   by the places: %5.1f %5.1f %5.1f %5.1f   strength %.2f %.2f %.2f %.2f\n", names[which], 100 * none[0] / n[0], 100 * none[1] / n[1],
               100 * none[2] / n[2], 100 * none[3] / n[3], 100 * should[0] / n[0], 100 * should[1] / n[1], 100 * should[2] / n[2], 100 * should[3] / n[3], sum[0] / n[0], sum[1] / n[1], sum[2] / n[2], sum[3] / n[3]);
        for (int k = 0; k < 4; k++) {
            gaps[which][k] = none[k] / n[k];
            if (fabs(none[k] - should[k]) / n[k] > 0.03) { printf("the chip does not look where this test thinks\n"); return 1; }
            if (fabs(sum[k] / n[k] - 1) > 0.15) { printf("a band is not as strong as it is wide\n"); return 1; }
        }
        if (which >= FIVE4 && (gaps[which][0] > gaps[GRID][0] / 1.7 || gaps[which][1] > (which == FIVE4 ? 0.08 : which == THREE8 ? 0.05 : 0.02) || gaps[which][2] > 0.004)) { printf("%s is no better than it should be\n", names[which]); return 1; }
    }

    // Where the chip had to interrupt such a pass, the picture with several samples is one in memory from then on (wire_tile_for): the same mask, also in the pictures after it.
    for (int which = FIVE4; which < PATTERNS; which++) {
        if (!pipelines[which][1]) continue;
        static uint16_t tile[SIZE * SIZE];
        struct args a = { { SIZE, SIZE }, 0.31f, 40, 27.236f, { thick[0], thick[1], thick[2], thick[3] }, 128 };
        for (int turn = 0; turn < 3; turn++) {
            if (turn == 1) er_count(12);
            draw_all(which, 1, to, &a, 1, BANDS);
            go();
            [to getBytes:turn ? got : tile bytesPerRow:2 * SIZE fromRegion:MTLRegionMake2D(0, 0, SIZE, SIZE) mipmapLevel:0];
            if (turn && memcmp(tile, got, sizeof got)) { printf("%s gives another mask with its picture in memory\n", names[which]); return 1; }
        }
        id<MTLTexture> const asked = (__bridge id<MTLTexture>)(void *)(uintptr_t)tiles[which], used = wire_tile_for(asked, atomic_load(&er_interrupted), make_resident);
        if (asked.storageMode != MTLStorageModeMemoryless || used.storageMode != MTLStorageModePrivate || used.sampleCount != asked.sampleCount) { printf("%s was not drawn into a picture in memory\n", names[which]); return 1; }
        atomic_store(&er_interrupted, 0);
        printf("%-4s gives the same mask with its picture in memory\n", names[which]);
    }

    // What they take: 24, 88 and 279 wires of ten mesh groups each.
    static const uint32_t sizes[3][2] = { { 1920, 1080 }, { 2560, 1440 }, { 3840, 2160 } };
    static struct args many[279];
    for (int s = 0; s < 3; s++) @autoreleasepool {
        id<MTLTexture> const mask = texture(MTLPixelFormatR16Float, sizes[s][0], sizes[s][1], MTLStorageModePrivate);
        for (int n = 0; n < 279; n++) {
            const float slope = ((n * 37) % 100 - 50) / 100.0f, h = sizes[s][1];
            many[n] = (struct args){ { sizes[s][0], h }, slope, h * ((n * 61) % 279) / 279.0f - slope * sizes[s][0] / 2, 0, { h / 1080, h / 1080, h / 1080, h / 1080 }, 640 };
        }
        for (int c = 0; c < 3; c++) {
            static const int counts[3] = { 24, 88, 279 };
            printf("%ux%u, %3d wires, ms:", sizes[s][0], sizes[s][1], counts[c]);
            for (int which = 0; which < PATTERNS; which++) {
                if (!pipelines[which][1]) continue;
                double least = 1e9;
                for (int t = 0; t < 12; t++) { draw_all(which, 1, mask, many, counts[c], 1); go(); if (last_ms < least) least = last_ms; }
                printf("  %s %.3f", names[which], least);
            }
            printf("\n");
        }
    }
    // The most that WINMAC_WIRE_GUARD lets through, a whole picture for each draw: four that fill a quarter of it each.
    @autoreleasepool {
        id<MTLTexture> const mask = texture(MTLPixelFormatR16Float, 1920, 1080, MTLStorageModePrivate);
        for (int n = 0; n < 4; n++) many[n] = (struct args){ { 1920, 1080 }, 0, 135 + 270 * n, 0, { 270, 270, 270, 270 }, 640 };
        printf("1920x1080, four that fill all of it together, ms:");
        for (int which = 0; which < PATTERNS; which++) {
            if (!pipelines[which][1]) continue;
            draw_all(which, 1, mask, many, 4, 1);
            go();
            printf("  %s %.2f", names[which], last_ms);
        }
        printf("\n");
    }
    return 0;
}
TEST

look() {
    r=0
    env WINMAC_METAL_RESIDENCY=1 "$@" "$check" > "$out" 2>&1 || r=$?
    grep -v -e '^GPUCLOCK' -e '^winmac_metal' "$out" | sed 's/^/  /'
    if [ "$r" = 77 ]; then exit 0; fi
    if [ "$r" != 0 ]; then echo "FAILED ($r)"; exit 1; fi
}
look WINMAC_METAL4=1
look WINMAC_METAL4=0
echo "wire pattern tests on the chip passed"
