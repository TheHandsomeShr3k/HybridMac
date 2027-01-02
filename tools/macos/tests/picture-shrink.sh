#!/bin/sh
# Check how the Metal bridge shows a picture that is larger than its place: the program and the choice are taken out of the
# bridge and draw made-up pictures into a texture. No game, no window; without a graphics chip there is nothing to check.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-shrink.XXXXXX")"
trap 'rm -f "$tmp/check.m" "$tmp/check"; rmdir "$tmp"' EXIT

{
    printf '%s\n' '#import <Metal/Metal.h>' '#include <math.h>' '#include <stdatomic.h>' 'static id<MTLDevice> device;'
    # The Objective-C source is embedded in the bridge's build script.
    sed -n '/^static int m4_present_direct_16_9_on(void)$/,/^}/p; /^static id<MTLRenderPipelineState> present_pipeline, /p
        /^#define OVERLAY_SUM /,/"}\\n"$/p; /^static NSString \*const PRESENT_SOURCE = /,/;$/p
        /^static id<MTLRenderPipelineState> make_present_pipeline(void)$/,/^}/p; /^static BOOL picture_fit_enabled(void)$/,/^}/p
        /^static _Atomic uint32_t picture_has;$/,/^}/p
        /^static int picture_covers(/,/^}/p; /^static MTLViewport picture_viewport(/,/^}/p; /^static int present_shrinks(/,/^}/p' "$root/tools/macos/metal-bridge.sh"
    cat <<'OBJC'
static int wrong;
#define CHECK(what, ...) do { if (!(what)) { wrong++; printf("wrong: " __VA_ARGS__); printf(" (%s)\n", #what); } } while (0)

typedef struct { int w, h; uint8_t *px; } Picture;      // B, G, R, A
static Picture picture(int w, int h) { return (Picture){ w, h, calloc((size_t)w * h, 4) }; }
static uint8_t *at(Picture p, int x, int y) { return p.px + ((size_t)y * p.w + x) * 4; }
static void grey(Picture p, int x, int y, int v) { memset(at(p, x, y), v, 4); }

static id<MTLTexture> texture(int w, int h, MTLTextureUsage usage)
{
    MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:w height:h mipmapped:NO];
    d.usage = usage;
    d.storageMode = MTLStorageModeShared;
    return [device newTextureWithDescriptor:d];
}

// What the window gets: the choice the bridge makes, or `pipe` where one is given. `took`: whether it was the mean.
static Picture shown(Picture from, int w, int h, id<MTLRenderPipelineState> pipe, int *took)
{
    static id<MTLCommandQueue> queue;
    if (!queue) queue = [device newCommandQueue];
    id<MTLTexture> plane = texture(from.w, from.h, MTLTextureUsageShaderRead), target = texture(w, h, MTLTextureUsageRenderTarget);
    [plane replaceRegion:MTLRegionMake2D(0, 0, from.w, from.h) mipmapLevel:0 withBytes:from.px bytesPerRow:(NSUInteger)from.w * 4];
    MTLViewport viewport = picture_viewport(w, h, NO);
    const int shrink = present_shrinks(plane, viewport);
    if (took) *took = shrink;
    if (!pipe) pipe = shrink ? present_shrink_pipeline : present_pipeline;
    MTLRenderPassDescriptor *pass = [MTLRenderPassDescriptor renderPassDescriptor];
    pass.colorAttachments[0].texture = target;
    pass.colorAttachments[0].loadAction = MTLLoadActionClear;
    pass.colorAttachments[0].storeAction = MTLStoreActionStore;
    id<MTLCommandBuffer> commands = [queue commandBuffer];
    id<MTLRenderCommandEncoder> encoder = [commands renderCommandEncoderWithDescriptor:pass];
    [encoder setViewport:viewport];
    [encoder setRenderPipelineState:pipe];
    [encoder setFragmentTexture:plane atIndex:0];
    [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    [encoder endEncoding];
    [commands commit];
    [commands waitUntilCompleted];
    CHECK(commands.status == MTLCommandBufferStatusCompleted, "%dx%d to %dx%d was not drawn", from.w, from.h, w, h);
    Picture to = picture(w, h);
    [target getBytes:to.px bytesPerRow:(NSUInteger)w * 4 fromRegion:MTLRegionMake2D(0, 0, w, h) mipmapLevel:0];
    return to;
}

// The smallest and the largest value, `edge` pixels at the border left out, and the mean of all.
static void range(Picture p, int edge, int *low, int *high, double *mean)
{
    double sum = 0;
    *low = 255; *high = 0;
    for (int y = 0; y < p.h; y++) for (int x = 0; x < p.w; x++) {
        const int v = at(p, x, y)[1];
        sum += v;
        if (x < edge || y < edge || x >= p.w - edge || y >= p.h - edge) continue;
        if (v < *low) *low = v;
        if (v > *high) *high = v;
    }
    *mean = sum / ((double)p.w * p.h);
}

// How strong every line of one texel still is: the brightest pixel of each, and its whole brightness against what it should be.
static void lines(Picture from, Picture to, int upright, int step, int *faintest, double *least, double *most)
{
    const double covers = upright ? (double)from.w / to.w : (double)from.h / to.h;
    const int size = upright ? from.w : from.h, end = upright ? to.w : to.h, across = (upright ? to.h : to.w) / 2;
    *faintest = 255; *least = 1e9; *most = 0;
    for (int line = step; line < size - step; line += step) {
        const int middle = (int)((line + 0.5) / covers);
        int best = 0, sum = 0;
        for (int i = middle - 3; i <= middle + 3; i++) {
            if (i < 0 || i >= end) continue;
            const int v = upright ? at(to, i, across)[1] : at(to, across, i)[1];
            sum += v;
            if (v > best) best = v;
        }
        const double part = sum * covers / 255;
        if (best < *faintest) *faintest = best;
        if (part < *least) *least = part;
        if (part > *most) *most = part;
    }
}

static void smaller(int fw, int fh, int w, int h)
{
    int low, high, took, faintest;
    double mean, was, least, most;
    Picture from = picture(fw, fh), to;

    // Every second texel white: an even grey, wherever the pixels fall. One texel a pixel makes a pattern of its own of it.
    for (int y = 0; y < fh; y++) for (int x = 0; x < fw; x++) grey(from, x, y, (x + y) & 1 ? 255 : 0);
    to = shown(from, w, h, nil, &took);
    CHECK(took, "%dx%d to %dx%d is not averaged", fw, fh, w, h);
    range(to, 2, &low, &high, &mean);
    CHECK(low >= 124 && high <= 131 && fabs(mean - 127.5) < 1.3, "%dx%d to %dx%d: the pattern has %d to %d, mean %.2f", fw, fh, w, h, low, high, mean);
    printf("%dx%d to %dx%d: pattern %d to %d, mean %.2f", fw, fh, w, h, low, high, mean);
    free(to.px);
    to = shown(from, w, h, present_pipeline, NULL);
    range(to, 2, &low, &high, &mean);
    CHECK(high - low == 255, "the counter-test does not see the pattern of one texel a pixel");
    free(to.px);

    // White lines of one texel, 37 texels apart, so that they meet the pixels at every place: none gets lost.
    for (int upright = 0; upright < 2; upright++) {
        for (int y = 0; y < fh; y++) for (int x = 0; x < fw; x++) grey(from, x, y, (upright ? x : y) % 37 ? 0 : 255);
        to = shown(from, w, h, nil, NULL);
        lines(from, to, upright, 37, &faintest, &least, &most);
        range(from, 0, &low, &high, &was);
        range(to, 0, &low, &high, &mean);
        CHECK(faintest >= 40, "%dx%d to %dx%d: a line has %d of 255 left", fw, fh, w, h, faintest);
        CHECK(least > 0.8 && most < 1.2, "%dx%d to %dx%d: the lines have %.2f to %.2f of their brightness", fw, fh, w, h, least, most);
        CHECK(fabs(mean - was) < was * 0.01, "%dx%d to %dx%d: lines, mean %.2f instead of %.2f", fw, fh, w, h, mean, was);
        printf(", %s lines at least %d (%.2f to %.2f), mean %.2f of %.2f", upright ? "upright" : "level", faintest, least, most, mean, was);
        free(to.px);
        to = shown(from, w, h, present_pipeline, NULL);
        lines(from, to, upright, 37, &faintest, &least, &most);
        CHECK(faintest == 0, "the counter-test does not see the lines that one texel a pixel leaves out");
        free(to.px);
    }

    // Slopes, blocks and noise in three colours: the brightness stays, channel by channel.
    uint32_t seed = 1;
    for (int y = 0; y < fh; y++) for (int x = 0; x < fw; x++) {
        seed = seed * 1664525u + 1013904223u;
        uint8_t *p = at(from, x, y);
        p[0] = (uint8_t)(x * 200 / fw + (seed >> 28));
        p[1] = (uint8_t)(y * 200 / fh + (seed >> 27));
        p[2] = (x / 50 + y / 30) & 1 ? 230 : (uint8_t)(seed >> 26);
        p[3] = 255;
    }
    to = shown(from, w, h, nil, NULL);
    for (int c = 0; c < 3; c++) {
        double a = 0, b = 0;
        for (size_t i = 0; i < (size_t)fw * fh; i++) a += from.px[i * 4 + c];
        for (size_t i = 0; i < (size_t)w * h; i++) b += to.px[i * 4 + c];
        a /= (double)fw * fh; b /= (double)w * h;
        CHECK(fabs(a - b) < a * 0.01, "%dx%d to %dx%d: channel %d has %.2f instead of %.2f", fw, fh, w, h, c, b, a);
    }
    printf("\n");
    free(to.px); free(from.px);
}

int main(void)
{
    @autoreleasepool {
        device = MTLCreateSystemDefaultDevice();
        if (!device) { printf("no graphics chip here, nothing checked\n"); return 0; }
        if (!make_present_pipeline() || !present_shrink_pipeline) { printf("the programs were not made\n"); return 1; }
        smaller(3840, 2160, 3024, 1701);
        smaller(3840, 2160, 1512, 851);
        smaller(2560, 1440, 1512, 851);
        smaller(3840, 2160, 3600, 2025);
        smaller(3840, 2160, 1920, 1080);

        // The same size and a larger window: not averaged, and in the same size every pixel is its texel.
        int took;
        Picture from = picture(1512, 851), to;
        uint32_t seed = 7;
        for (size_t i = 0; i < (size_t)from.w * from.h * 4; i++) from.px[i] = i % 4 == 3 ? 255 : (uint8_t)((seed = seed * 1664525u + 1013904223u) >> 24);
        to = shown(from, 1512, 851, nil, &took);
        CHECK(!took && !memcmp(to.px, from.px, (size_t)to.w * to.h * 4), "the same size is not the same picture");
        free(to.px);
        to = shown(from, 3024, 1701, nil, &took);
        CHECK(!took, "a larger window averages");
        free(to.px);

        // Smaller on one side only (a stretched picture): the other side keeps every texel.
        for (int y = 0; y < from.h; y++) for (int x = 0; x < from.w; x++) grey(from, x, y, x & 1 ? 255 : 0);
        to = shown(from, 1512, 500, nil, &took);
        CHECK(took, "smaller on one side is not averaged");
        for (int x = 0; x < to.w; x++) CHECK(at(to, x, 250)[1] == (x & 1 ? 255 : 0), "column %d has %d", x, at(to, x, 250)[1]);
        free(to.px);

        // One line less than the picture has (a window as wide as the picture, with an odd rest): every line is still one of the
        // picture's, not a mix of two.
        Picture odd = picture(1920, 1080);
        for (int y = 0; y < odd.h; y++) for (int x = 0; x < odd.w; x++) grey(odd, x, y, y & 1 ? 255 : 0);
        to = shown(odd, 1920, 1079, nil, &took);
        CHECK(took, "one line less is not averaged");
        for (int y = 0; y < to.h; y++) CHECK(at(to, 960, y)[1] == 0 || at(to, 960, y)[1] == 255, "line %d has %d", y, at(to, 960, y)[1]);
        free(to.px); free(odd.px);

        // Without the program for it everything is as it was before there was one.
        present_shrink_pipeline = nil;
        to = shown(from, 1000, 563, nil, &took);
        CHECK(!took, "averaged without a program for it");
        free(to.px); free(from.px);
    }
    if (wrong) { printf("%d wrong\n", wrong); return 1; }
    return 0;
}
OBJC
} > "$tmp/check.m"

/usr/bin/clang -fobjc-arc -O2 -Wall -Wextra -Werror -Wno-unused-function "$tmp/check.m" -framework Foundation -framework Metal -o "$tmp/check"
"$tmp/check"
echo "Metal picture shrink tests passed"
