#!/bin/sh
# What the title shows at its start and while it loads, in the shape of a MacBook's whole screen (20x13), through the bridge's own present() on the graphics chip: no game, no window.
# The title's picture and its interface both have the shape, before the world comes as after it. On the screen both are round where they are round, nothing stays black and nothing is lost at
# the sides. (Its 16:9 movies are in the interface: winmac-gpu's metal/movie_place.rs.) With each of the filters in front of the window.
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/winmac-startup.XXXXXX")"
trap 'rm -r "$work"' EXIT
# What draws the interface does it through interface_draw: the title's own pictures on Metal 4 and on Metal 3, and the made ones.
[ "$(grep -cE '^ *interface_draw\(i?viewport, ' "$here/../metal-bridge.sh")" = 3 ] || { echo "a picture shows the interface in another place than the others" >&2; exit 1; }
"$here/with-bridge.sh" "$work/check" <<'TEST'
#include <math.h>
enum { SW = 3024, SH = 1964, W = 1920, H = 1248 };
static id<CAMetalDrawable> latest;
static id<MTLCommandQueue> reader;      // what reads the screen back
static int four;                        // the title's own pictures go over Metal 4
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
enum { ROWS = 47 };     // as much as on any of the MacBooks below
static int lower;       // rows the top of the interface is to be lower by
// The interface with a mark at x, 900, its compass (green, its top 47 of 2496 rows down) and something below the middle.
static id<MTLTexture> marked(double x)
{
    id<MTLTexture> t = disc(3840, 2496, x, 900, 40, 40, 0xffff00ff, 0), compass = disc(600, 60, 300, 30, 30, 30, 0xff00ff00, 0), low = disc(400, 400, 200, 200, 190, 190, 0xff0000ff, 0);
    uint32_t *p = malloc(600 * 400 * 4);
    [compass getBytes:p bytesPerRow:600 * 4 fromRegion:MTLRegionMake2D(0, 0, 600, 60) mipmapLevel:0];
    [t replaceRegion:MTLRegionMake2D(1620, 47, 600, 60) mipmapLevel:0 withBytes:p bytesPerRow:600 * 4];
    [low getBytes:p bytesPerRow:400 * 4 fromRegion:MTLRegionMake2D(0, 0, 400, 400) mipmapLevel:0];
    [t replaceRegion:MTLRegionMake2D(1720, 1400, 400, 400) mipmapLevel:0 withBytes:p bytesPerRow:400 * 4];
    free(p);
    return t;
}
static void shows_it(const char *what, id<MTLTexture> plane, id<MTLTexture> interface, u64 shows, double wide)
{
    static u64 frame;
    for (int i = 0; i < 2; i++) {
        struct present_args a = { .frame = ++frame, .refit = shows, .texture = (u64)(uintptr_t)(__bridge void *)plane, .overlay = (u64)(uintptr_t)(__bridge void *)interface };
        // Over Metal 4 without the queue of Metal 3, so that none can go that way unnoticed.
        if (four) { queue = nil; make_resident(plane); make_resident(interface); }
        present(&a);
        queue = reader;
        IS((a.ok & 255) == 1, "%s was not shown", what);
    }
    if (four) {
        id<MTLSharedEvent> shown = [device newSharedEvent];
        if (m4_present_queue) { [m4_present_queue signalEvent:shown value:1]; IS([shown waitUntilSignaledValue:1 timeoutMS:5000], "%s: not done", what); }
        [m4_queue signalEvent:shown value:2];
        IS([shown waitUntilSignaledValue:2 timeoutMS:5000], "%s: not done", what);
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
    IS(fabs(sign.origin.x - 3500.0 * SW / 3840) < 3 && fabs(sign.origin.y - 2200.0 * SH / 2496) < 1.5, "%s: the sign is at %lu,%lu", what, sign.origin.x, sign.origin.y);
    static const int at[][2] = { { 2, 2 }, { SW - 3, 2 }, { 2, SH - 3 }, { SW - 3, SH - 3 }, { SW / 2, 2 }, { SW / 2, SH - 3 }, { 2, SH / 2 }, { SW - 3, SH / 2 } };
    for (int i = 0; i < 8; i++) IS(p[((size_t)at[i][1] * SW + at[i][0]) * 4] > 60, "%s: black at %d,%d", what, at[i][0], at[i][1]);
    // A bar at the top of the interface, 156 of its 2496 rows, goes on up to the edge, and its lower edge is where it belongs.
    for (int x = 5; x < SW; x += 601) for (int y = 0; y < SH; y++) {
        const int bar = y < 156.0 * SH / 2496 + lower;
        if (fabs(y - 156.0 * SH / 2496 - lower) > 2) IS((p[((size_t)y * SW + x) * 4] > 200) == bar || y > SH / 5, "%s: row %d is wrong at %d", what, y, x);
    }
    free(p);
}
// A made picture's interface, with marks (fg-marks.h): lower, its marks and the rest are where the same interface is in the title's own picture, and every row is where interface_shown says.
static void made_ones(void)
{
    mfx_fg_snap_pipeline(1);            // has frame generation's programs made, beside everything else
    for (int i = 0; i < 3000 && atomic_load(&fg_snap_made) == 1; i++) usleep(10000);
    IS(atomic_load(&fg_snap_made) == 2, "frame generation's programs were not made");
    MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRG16Float width:1120 height:728 mipmapped:NO];
    d.usage = MTLTextureUsageShaderRead;
    d.storageMode = MTLStorageModeShared;
    id<MTLTexture> still = [device newTextureWithDescriptor:d], out[3] = { made(SW, SH), made(SW, SH), made(SW, SH) }, world = disc(W, H, 0, 0, 1, 1, 0xff000066, 0xff000066);
    NSMutableArray *kept = [NSMutableArray new];
    void *none = calloc(1120 * 728, 4);
    [still replaceRegion:MTLRegionMake2D(0, 0, 1120, 728) mipmapLevel:0 withBytes:none bytesPerRow:1120 * 4];
    free(none);
    int marks = 0;
    for (int i = 0; i < 6; i++) {
        id<MTLTexture> plane = marked(1500 + 24 * i);
        id<MTLCommandBuffer> cb = [queue commandBuffer];
        marks = marks_find(cb, plane, nil, still, 1, 1, 1120, 728, 1000 + i, i == 0);
        for (int k = 0; i == 5 && k < 3; k++) {         // as it is, lower, and lower in the title's own picture
            atomic_store(&picture_world, 1);
            atomic_store(&interface_lower, k ? ROWS : 0);
            if (k < 2) {        // at 1 no mark goes back, so they stand as in the title's own
                const struct fg_sheet sheet = { .target = out[k], .made = world, .before = world, .now = world, .whole = world, .displays = plane, .motion = still, .pipeline = present_pipeline,
                                                .fence = fence, .fit = 1, .marks = marks, .t = 1, .format = MTLPixelFormatBGRA8Unorm, .in_w = 1120, .in_h = 728, .frame = 1000 + i };
                IS(marks > 0, "no marks were found");
                fg_draw(cb, &sheet, kept);
                continue;
            }
            MTLRenderPassDescriptor *pass = [MTLRenderPassDescriptor renderPassDescriptor];
            pass.colorAttachments[0].texture = out[k];
            pass.colorAttachments[0].loadAction = MTLLoadActionClear;
            pass.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 0.4, 1);
            pass.colorAttachments[0].storeAction = MTLStoreActionStore;
            id<MTLRenderCommandEncoder> e = [cb renderCommandEncoderWithDescriptor:pass];
            [e waitForFence:fence beforeStages:MTLRenderStageVertex | MTLRenderStageFragment];
            interface_draw((MTLViewport){ 0, 0, SW, SH, 0, 1 }, ^(MTLViewport view, MTLScissorRect cut) { [e setViewport:view]; [e setScissorRect:cut]; }, ^{
                [e setRenderPipelineState:overlay_pipeline];
                [e setFragmentTexture:plane atIndex:0];
                [e drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
            });
            [e updateFence:fence afterStages:MTLRenderStageFragment];
            [e endEncoding];
        }
        [cb commit];
        [cb waitUntilCompleted];
        IS(cb.status == MTLCommandBufferStatusCompleted, "%s", cb.error.localizedDescription.UTF8String ?: "?");
    }
    uint8_t *p[3];
    for (int k = 0; k < 3; k++) [out[k] getBytes:p[k] = malloc((size_t)SW * SH * 4) bytesPerRow:SW * 4 fromRegion:MTLRegionMake2D(0, 0, SW, SH) mipmapLevel:0];
    long other = 0, moved = 0;
    for (size_t i = 0; i < (size_t)SW * SH * 4; i++) other += abs(p[1][i] - p[2][i]) > 2;
    // As far as the compass goes, and from just above the middle on, a row is the one it was without.
    const int head = (int)(INTERFACE_HEAD * SH), rest = (int)ceil(INTERFACE_STILL * SH);
    for (int y = 0; y < SH; y++) if (y < head - 1 || y > rest) {
        const int to = y < head ? y + ROWS : y;
        for (int x = 0; x < SW * 4; x++) moved += abs(p[1][(size_t)to * SW * 4 + x] - p[0][(size_t)y * SW * 4 + x]) > 1;
    }
    // The compass once, and the mark between it and the middle as much lower as it is to be.
    const MTLRegion mark = bright(p[0], 2), now = bright(p[1], 2), compass = bright(p[1], 1);
    const double top = interface_shown((double)mark.origin.y / SH, (double)ROWS / SH) * SH, end = interface_shown((double)(mark.origin.y + mark.size.height) / SH, (double)ROWS / SH) * SH;
    printf("made one: marks %d, the mark %lux%lu at %lu,%lu, lower at %lu, the compass at %lu; %ld values other than in the title's own, %ld other than they were\n",
           marks, mark.size.width, mark.size.height, mark.origin.x, mark.origin.y, now.origin.y, compass.origin.y, other, moved);
    IS(other == 0 && mark.size.width > 50, "a made picture's interface is not where the title's own is");
    IS(moved == 0, "what is to stay as it is has changed");
    IS(now.origin.x == mark.origin.x && fabs(now.origin.y - top) < 1.5 && fabs(now.origin.y + now.size.height - end) < 1.5, "the mark is %lu high at %lu, not at %.1f to %.1f", now.size.height, now.origin.y, top, end);
    IS(fabs(compass.origin.y - ROWS - 47.0 * SH / 2496) < 1.5, "the compass is at %lu", compass.origin.y);
    for (int k = 0; k < 3; k++) free(p[k]);
    atomic_store(&interface_lower, 0);
}
int main(void)
{
    if (getenv("WINMAC_METAL4")) {
        static u64 completion, errors, gpu_ns;
        struct init_args i = { ABI, 0, (u64)(uintptr_t)&completion, (u64)(uintptr_t)&errors, (u64)(uintptr_t)&gpu_ns };
        init(&i);
        if (!i.ok || !metal4_active()) { printf("no Metal 4 here (%s)\n", i.err); return 0; }
        four = 1;
    } else {
        device = MTLCreateSystemDefaultDevice();
        if (!device) { printf("no graphics chip\n"); return 0; }
        queue = [device newCommandQueue];
        fence = [device newFence];
    }
    reader = queue;
    fps_overlay_on = 0;                         // the bridge's own numbers, in a corner
    layer = [StartLayer layer];
    layer.device = device;
    layer.pixelFormat = MTLPixelFormatBGRA8Unorm;
    layer.framebufferOnly = NO;
    layer.drawableSize = CGSizeMake(SW, SH);
    const uint32_t white = 0xff40ff60, blue = 0xff000060;
    id<MTLTexture> sign = disc(3840, 2496, 3600, 2300, 100, 100, 0xffff0000, 0);
    uint32_t *bar = malloc(3840 * 156 * 4);
    for (int i = 0; i < 3840 * 156; i++) bar[i] = 0xff0000ff;
    [sign replaceRegion:MTLRegionMake2D(0, 0, 3840, 156) mipmapLevel:0 withBytes:bar bytesPerRow:3840 * 4];
    free(bar);
    id<MTLTexture> plane = disc(W, H, W / 2, H / 2, 0.3 * H, 0.3 * H, white, blue);
    shows_it("start", plane, sign, 0, 0.6 * H * SW / W);
    shows_it("world", plane, sign, SHOWS_WORLD, 0.6 * H * SW / W);
    shows_it("loading", plane, sign, SHOWS_LOADING, 0.6 * H * SW / W);
    shows_it("world again", plane, sign, SHOWS_WORLD, 0.6 * H * SW / W);
    // Beside a camera the interface is lower, and only that: the picture stays where it was. Not before the world has come.
    atomic_store(&interface_lower, lower = ROWS);
    shows_it("below the camera", plane, sign, SHOWS_WORLD, 0.6 * H * SW / W);
    atomic_store(&picture_world, 0);
    lower = 0;
    shows_it("start beside it", plane, sign, 0, 0.6 * H * SW / W);
    if (four) { printf("over Metal 4\n"); return bad != 0; }
    made_ones();
    // Every MacBook with a camera as it comes, and some with more or less room: the window's height and what the camera takes of it. Four points between it and the compass.
    static const double books[][2] = { { 956, 32 }, { 1107, 32 }, { 982, 32 }, { 1117, 32 }, { 956, 37 }, { 1107, 37 }, { 1117, 37 }, { 1169, 38 }, { 665, 22 } };
    for (size_t i = 0; i < sizeof books / sizeof *books; i++) {
        const double high = books[i][0], hidden = books[i][1], low = interface_lower_points(high, hidden) / high;
        IS(interface_shown(0.0187, low) * high >= hidden + 3.9, "%.0f of %.0f: the compass is at %.1f", hidden, high, interface_shown(0.0187, low) * high);
        IS(interface_shown(0.5, low) == 0.5 && interface_shown(1, low) == 1, "%.0f of %.0f: the sight or the bottom moves", hidden, high);
        for (int at = 1; at <= 1000; at++) {        // in order, without a jump, and never closer together than by 7 %
            const double step = interface_shown(at / 1000.0, low) - interface_shown((at - 1) / 1000.0, low);
            IS(step > 0.00093 && step < 0.0010001, "%.0f of %.0f: a jump at %d", hidden, high, at);
        }
    }
    IS(interface_lower_points(982, 0) == 0, "lower without a camera");
    IS(interface_lower_points(600, 60) == 18, "no end to it");
    return bad != 0;
}
TEST
for metal in 3 4; do for filter in none linear metalfx; do
    [ $metal = 3 ] || export WINMAC_METAL4=1 WINMAC_METAL_RESIDENCY=1
    WINMAC_PICTURE_ASPECT=20x13 WINMAC_M4_PRESENT_DIRECT_16_9=1 WINMAC_METAL_PRESENT_FILTER=$filter perl -e 'alarm 30; exec @ARGV' "$work/check" > "$work/said" 2>&1 || { cat "$work/said" >&2; exit 1; }
    grep -E "^(start|world|loading|below|made one|over|no graphics|no Metal)|spatial scaler|present filter" "$work/said"
done; done
echo "Startup pictures fill the whole screen: OK"
