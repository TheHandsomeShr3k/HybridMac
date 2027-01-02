#!/bin/sh
# What the title shows at its start and while it loads, in the shape of a MacBook's whole screen (20x13), through the bridge's own present() on the graphics chip: no game, no window.
# The title's picture and its interface both have the shape, before the world comes as after it. On the screen both are round where they are round, nothing stays black and nothing is lost at
# the sides. (Its 16:9 movies are in the interface: winmac-gpu's metal/movie_place.rs.) With each of the filters in front of the window.
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/winmac-startup.XXXXXX")"
trap 'rm -r "$work"' EXIT
"$here/with-bridge.sh" "$work/check" <<'TEST'
#include <math.h>
enum { SW = 3024, SH = 1964, W = 1920, H = 1248 };
static id<CAMetalDrawable> latest;
@interface StartLayer : CAMetalLayer
@end
@implementation StartLayer
- (id<CAMetalDrawable>)nextDrawable { return latest = [super nextDrawable]; }
@end
static int bad;
#define IS(x, ...) do { if (!(x)) { bad++; printf("not so (line %d): ", __LINE__); printf(__VA_ARGS__); printf("\n"); } } while (0)
static id<MTLTexture> made(int w, int h)
{
    MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:w height:h mipmapped:NO];
    d.usage = MTLTextureUsageShaderRead | MTLTextureUsageRenderTarget;
    d.storageMode = MTLStorageModeShared;
    return [device newTextureWithDescriptor:d];
}
// A disc of half-axes a and b around x, y; B, G, R, A inside and outside of it.
static id<MTLTexture> disc(int w, int h, double x, double y, double a, double b, uint32_t in, uint32_t out)
{
    uint32_t *p = malloc((size_t)w * h * 4);
    for (int j = 0; j < h; j++) for (int i = 0; i < w; i++) { const double u = (i + .5 - x) / a, v = (j + .5 - y) / b; p[(size_t)j * w + i] = u * u + v * v < 1 ? in : out; }
    id<MTLTexture> t = made(w, h);
    [t replaceRegion:MTLRegionMake2D(0, 0, w, h) mipmapLevel:0 withBytes:p bytesPerRow:(NSUInteger)w * 4];
    free(p);
    return t;
}
// Where one of the colours is bright: 1 green, 2 red.
static MTLRegion bright(const uint8_t *p, int colour)
{
    int l = SW, r = -1, t = SH, b = -1;
    for (int j = 0; j < SH; j++) for (int i = 0; i < SW; i++) if (p[((size_t)j * SW + i) * 4 + colour] > 150) { l = MIN(l, i); r = MAX(r, i); t = MIN(t, j); b = MAX(b, j); }
    return MTLRegionMake2D(l, t, r - l + 1, b - t + 1);
}
static void shows_it(const char *what, id<MTLTexture> plane, id<MTLTexture> interface, u64 shows, double wide)
{
    static u64 frame;
    for (int i = 0; i < 2; i++) {
        struct present_args a = { .frame = ++frame, .refit = shows, .texture = (u64)(uintptr_t)(__bridge void *)plane, .overlay = (u64)(uintptr_t)(__bridge void *)interface };
        present(&a);
        IS((a.ok & 255) == 1, "%s was not shown", what);
    }
    static id<MTLTexture> screen;
    if (!screen) screen = made(SW, SH);
    id<MTLCommandBuffer> last = [queue commandBuffer];
    id<MTLBlitCommandEncoder> copy = [last blitCommandEncoder];
    [copy waitForFence:fence];
    [copy copyFromTexture:latest.texture toTexture:screen];
    [copy endEncoding];
    [last commit];
    [last waitUntilCompleted];
    uint8_t *p = malloc((size_t)SW * SH * 4);
    [screen getBytes:p bytesPerRow:SW * 4 fromRegion:MTLRegionMake2D(0, 0, SW, SH) mipmapLevel:0];
    const MTLRegion disc = bright(p, 1), sign = bright(p, 2);
    printf("%s: disc %lux%lu, sign %lux%lu at %lu,%lu\n", what, disc.size.width, disc.size.height, sign.size.width, sign.size.height, sign.origin.x, sign.origin.y);
    IS(fabs(disc.size.width - wide) < 8 && fabs(disc.size.height - 0.6 * SH) < 8, "%s: the disc is %lux%lu, not %.0fx%.0f", what, disc.size.width, disc.size.height, wide, 0.6 * SH);
    IS(fabs(disc.origin.x + disc.size.width / 2.0 - SW / 2) < 4, "%s: the disc is not in the middle", what);
    // The interface: a disc of 200 around 3600, 2300 of its 3840x2496.
    IS(fabs(sign.size.width - 200.0 * SW / 3840) < 4 && fabs(sign.size.height - 200.0 * SH / 2496) < 4, "%s: the sign is %lux%lu", what, sign.size.width, sign.size.height);
    IS(fabs(sign.origin.x - 3500.0 * SW / 3840) < 3 && fabs(sign.origin.y - 2200.0 * SH / 2496) < 3, "%s: the sign is at %lu,%lu", what, sign.origin.x, sign.origin.y);
    static const int at[][2] = { { 2, 2 }, { SW - 3, 2 }, { 2, SH - 3 }, { SW - 3, SH - 3 }, { SW / 2, 2 }, { SW / 2, SH - 3 }, { 2, SH / 2 }, { SW - 3, SH / 2 } };
    for (int i = 0; i < 8; i++) IS(p[((size_t)at[i][1] * SW + at[i][0]) * 4] > 60, "%s: black at %d,%d", what, at[i][0], at[i][1]);
    free(p);
}
int main(void)
{
    device = MTLCreateSystemDefaultDevice();
    if (!device) { printf("no graphics chip\n"); return 0; }
    queue = [device newCommandQueue];
    fps_overlay_on = 0;                         // the bridge's own numbers, in a corner
    fence = [device newFence];
    layer = [StartLayer layer];
    layer.device = device;
    layer.pixelFormat = MTLPixelFormatBGRA8Unorm;
    layer.framebufferOnly = NO;
    layer.drawableSize = CGSizeMake(SW, SH);
    const uint32_t white = 0xff40ff60, blue = 0xff000060;
    id<MTLTexture> sign = disc(3840, 2496, 3600, 2300, 100, 100, 0xffff0000, 0);
    id<MTLTexture> plane = disc(W, H, W / 2, H / 2, 0.3 * H, 0.3 * H, white, blue);
    shows_it("start", plane, sign, 0, 0.6 * H * SW / W);
    shows_it("world", plane, sign, SHOWS_WORLD, 0.6 * H * SW / W);
    shows_it("loading", plane, sign, SHOWS_LOADING, 0.6 * H * SW / W);
    shows_it("world again", plane, sign, SHOWS_WORLD, 0.6 * H * SW / W);
    return bad != 0;
}
TEST
for filter in none linear metalfx; do
    WINMAC_PICTURE_ASPECT=20x13 WINMAC_M4_PRESENT_DIRECT_16_9=1 WINMAC_METAL_PRESENT_FILTER=$filter perl -e 'alarm 30; exec @ARGV' "$work/check" > "$work/said" 2>&1 || { cat "$work/said" >&2; exit 1; }
    grep -E "^(start|world|loading|no graphics)|spatial scaler|present filter" "$work/said"
done
echo "Startup pictures fill the whole screen: OK"
