#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# The F10 menu over a picture, on the graphics chip and without a window: what the bridge lays over it is compared texel by texel with the
# menu as the processor drew it, in SDR and in HDR, at its own size and made smaller. The button guide looks the same with the frame counter
# and without. Then the bridge's own entry for panels: the menu
# comes, words it does not know leave the picture as it was, the classic panel takes its place, and it goes. The programs and the entry are
# taken from the bridge as they stand, as in hdr-picture.sh. Each order takes well under a millisecond.
set -eu
cd "$(dirname "$0")/../../.."
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-menu.XXXXXX")"
trap 'rm -f "$tmp/check"; rmdir "$tmp"' EXIT
bridge=tools/macos/metal-bridge.sh
{
    cat <<'OBJC'
#import <AppKit/AppKit.h>
#import <Metal/Metal.h>
#import <MetalFX/MetalFX.h>
#import <QuartzCore/QuartzCore.h>
#include <pthread.h>
#include <stdatomic.h>
#include <time.h>
typedef unsigned long long u64;
#define WM_X86_ORDER
static id<MTLDevice> device;
static id<MTLCommandQueue> queue;
static CAMetalLayer *layer;
static void *metal_view;
static pthread_mutex_t submit_lock = PTHREAD_MUTEX_INITIALIZER;
static int mfx_fg_enabled;
static void mfx_fg_init(void) {}
static id<MTLFence> fence __attribute__((unused));
static void fg_idle(int why, const char *text) { (void)why; (void)text; }
static u64 now_ns(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW); }
// What the entry for panels sets besides.
typedef int NTSTATUS;
#define PANELS 3
static id<MTLTexture> panel_tex[PANELS], rt_view_tex;
static u64 panel_place[PANELS], panel_inset[PANELS];
static int panels_shown, mfx_fg_env, mfx_fg_ok, fps_overlay_on, present_filter_mode;
static void fg_choose(int kind) { (void)kind; }
static int al_turn(int menu) { (void)menu; return 0; }
static int fps_overlay_env(void) { return 0; }
static int present_filter_env(void) { return 0; }
static int m4_present_direct_16_9_on(void) { return 0; }
OBJC
    sed -n '/^static id<MTLRenderPipelineState> present_pipeline,/,/^    "}\\n";$/p
            /^static id<MTLRenderPipelineState> make_present_pipeline(void)$/,/^}$/p
            /^struct panel_args {/p
            /^struct hinweis_werte {/p
            /^static NSString \*const HI_PROGRAMM =$/,/^    @"}\\n";$/p
            /^static _Atomic uint32_t picture_has;$/,/^}$/p
            /^static BOOL picture_fit_enabled(void)$/,/^}$/p
            /^static int picture_covers(/,/^}$/p
            /^static MTLViewport picture_viewport(/,/^}$/p
            /^static void set_picture_viewport(/,/^}$/p' "$bridge"
    cat <<'OBJC'
#include "hdr.h"
#include "photo-file.h"
#include "input-guide.h"
#include "hybrid-overlay.h"
int wm_guide_dualsense(void) { return 0; }
OBJC
    sed -n '/^static unsigned ig_requested;/p
            /^static id<MTLRenderPipelineState> ig_pipeline(void)$/,/^}$/p
            /^static id<MTLTexture> ig_for_frame(/,/^}$/p
            /^static void ig_draw3(/,/^}$/p
            /^static NTSTATUS panel(void \*p)$/,/^}$/p
            /^static void draw_panels(/,/^}$/p' "$bridge"
    cat <<'OBJC'
_Static_assert(sizeof(struct panel_args) == 80, "PanelArgs ABI");
#define CHECK(ok, ...) do { if (!(ok)) { fprintf(stderr, "F10 line %d: ", __LINE__); \
    fprintf(stderr, __VA_ARGS__); fputc('\n', stderr); exit(1); } } while (0)

static double menu_light(double c) { return c <= .04045 ? c / 12.92 : pow((c + .055) / 1.055, 2.4); }

// The bitmap is premultiplied sRGB. In the wide target convert each texel to linear BT.2020
// before averaging. A transparent edge must leave the background's full brightness intact.
static void add_texel(double out[3], const double bg[3], const uint8_t *p, double weight, int wide)
{
    if (!p[3]) return;
    double a = p[3], rgb[] = { p[2] / a, p[1] / a, p[0] / a };
    if (wide) {
        double r = menu_light(rgb[0]), g = menu_light(rgb[1]), b = menu_light(rgb[2]);
        rgb[0] = .6274 * r + .3293 * g + .0433 * b;
        rgb[1] = .0691 * r + .9195 * g + .0114 * b;
        rgb[2] = .0164 * r + .0880 * g + .8956 * b;
    }
    for (int k = 0; k < 3; k++) out[k] += weight * a / 255. * (rgb[k] - bg[k]);
}

static void check_overlay(id<MTLTexture> menu, CGContextRef bitmap, int wide, int shrink, u64 marks)
{
    // Both origins are nonzero and the opposite borders have different widths.
    const int left = 11, top = 9, pw = shrink ? 320 : 640, ph = shrink ? 180 : 360;
    const int w = pw + 32, h = ph + 24;
    MTLViewport outer = { left, top, pw, ph, 0, 1 };
    const double bg[] = { wide ? 2.0 : .25, .375, .75 };
    MTLPixelFormat format = wide ? MTLPixelFormatRGBA16Float : MTLPixelFormatBGRA8Unorm;
    MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:format
                                                                                width:w height:h mipmapped:NO];
    d.storageMode = MTLStorageModeShared;
    d.usage = MTLTextureUsageRenderTarget;
    id<MTLTexture> target = [device newTextureWithDescriptor:d];
    CHECK(target, "no target");
    hdr_begin(marks, nil, nil, format);
    MTLRenderPassDescriptor *pass = [MTLRenderPassDescriptor renderPassDescriptor];
    pass.colorAttachments[0].texture = target;
    pass.colorAttachments[0].loadAction = MTLLoadActionClear;
    pass.colorAttachments[0].storeAction = MTLStoreActionStore;
    pass.colorAttachments[0].clearColor = MTLClearColorMake(bg[0], bg[1], bg[2], 1);
    id<MTLCommandBuffer> cb = [queue commandBuffer];
    id<MTLRenderCommandEncoder> e = [cb renderCommandEncoderWithDescriptor:pass];
    set_picture_viewport(e, outer);
    // The FPS counter has just overwritten the game's colour table in fragment slot 0.
    struct fps_hud_uniform u = { .rect = { 0, 0, 3, 3 }, .inv_target = { 1.f / pw, 1.f / ph } };
    [e setFragmentBytes:&u length:sizeof u atIndex:0];
    CHECK(hm_overlay(e, outer, menu), "overlay unavailable");
    // The next classic panel must reach the top left of the original picture. Its fragment
    // ignores alpha, so use a separate white texel. Leave the viewport and scissor untouched.
    d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm
                                                        width:1 height:1 mipmapped:NO];
    d.storageMode = MTLStorageModeShared;
    id<MTLTexture> white = [device newTextureWithDescriptor:d];
    CHECK(white, "no marker texture");
    uint32_t pixel = UINT32_MAX;
    [white replaceRegion:MTLRegionMake2D(0, 0, 1, 1) mipmapLevel:0 withBytes:&pixel bytesPerRow:4];
    [e setRenderPipelineState:hdr_or(panel_pipeline, HDR_PANEL)];
    [e setVertexBytes:&u length:sizeof u atIndex:0];
    [e setFragmentTexture:white atIndex:0];
    [e drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6];
    [e endEncoding];
    [cb commit];
    [cb waitUntilCompleted];
    CHECK(cb.status == MTLCommandBufferStatusCompleted, "%s", cb.error.localizedDescription.UTF8String ?: "?");

    const int sw = (int)menu.width, sh = (int)menu.height, stride = (int)CGBitmapContextGetBytesPerRow(bitmap);
    const uint8_t *pixels = CGBitmapContextGetData(bitmap);
    CHECK(sw < 640 && sh <= 360 && sh > 180 && sw * 180 < sh * 320, "expected a height-limited resize");
    const int dw = shrink ? sw * ph / sh : sw, dh = shrink ? ph : sh;
    const int x0 = left + (pw - dw) / 2, y0 = top + (ph - dh) / 2;
    const size_t pitch = w * (wide ? 8 : 4);
    uint8_t *result = malloc(pitch * h);
    CHECK(result, "readback allocation");
    [target getBytes:result bytesPerRow:pitch fromRegion:MTLRegionMake2D(0, 0, w, h) mipmapLevel:0];
    for (int y = 0; y < h; y++) for (int x = 0; x < w; x++) {
        double want[] = { bg[0], bg[1], bg[2] };
        if (x >= left && x < left + 3 && y >= top && y < top + 3) {
            want[0] = want[1] = want[2] = 1;
        } else if (x >= x0 && x < x0 + dw && y >= y0 && y < y0 + dh) {
            double sx = (x - x0 + .5) * sw / dw - .5, sy = (y - y0 + .5) * sh / dh - .5;
            int ix = (int)sx, iy = (int)sy;
            for (int j = 0; j < 2; j++) for (int i = 0; i < 2; i++) {
                double weight = (i ? sx - ix : 1 - (sx - ix)) * (j ? sy - iy : 1 - (sy - iy));
                if (weight) add_texel(want, bg, pixels + (iy + j) * stride + (ix + i) * 4, weight, wide);
            }
        }
        const uint8_t *row = result + pitch * y;
        double alpha = wide ? ((const __fp16 *)row)[4 * x + 3] : row[4 * x + 3] / 255.;
        CHECK(alpha == 1, "destination alpha at %d,%d: %.5f", x, y, alpha);
        for (int k = 0; k < 3; k++) {
            double got = wide ? ((const __fp16 *)row)[4 * x + k] : row[4 * x + 2 - k] / 255.;
            CHECK(fabs(got - want[k]) <= (wide ? .007 : 2.0 / 255),
                  "%s %dx%d at %d,%d RGB[%d] got %.5f, expected %.5f",
                  wide ? "HDR" : "SDR", pw, ph, x, y, k, got, want[k]);
        }
    }
    free(result);
}

// One picture as `draw_panels` leaves it: a colour a texel, over plain black.
static NSData *picture(int w, int h)
{
    MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:w height:h mipmapped:NO];
    d.storageMode = MTLStorageModeShared;
    d.usage = MTLTextureUsageRenderTarget;
    id<MTLTexture> target = [device newTextureWithDescriptor:d];
    MTLRenderPassDescriptor *pass = [MTLRenderPassDescriptor renderPassDescriptor];
    pass.colorAttachments[0].texture = target;
    pass.colorAttachments[0].loadAction = MTLLoadActionClear;
    pass.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 0, 1);
    hdr_begin(0, nil, nil, MTLPixelFormatBGRA8Unorm);
    id<MTLCommandBuffer> cb = [queue commandBuffer];
    id<MTLRenderCommandEncoder> e = [cb renderCommandEncoderWithDescriptor:pass];
    draw_panels(e, (MTLViewport){ 0, 0, w, h, 0, 1 });
    [e endEncoding];
    [cb commit];
    [cb waitUntilCompleted];
    CHECK(cb.status == MTLCommandBufferStatusCompleted, "%s", cb.error.localizedDescription.UTF8String ?: "?");
    NSMutableData *out = [NSMutableData dataWithLength:4ul * w * h];
    [target getBytes:out.mutableBytes bytesPerRow:4ul * w fromRegion:MTLRegionMake2D(0, 0, w, h) mipmapLevel:0];
    return out;
}

// The button guide over a plain picture, as it comes after the frame counter, which leaves its own words in the slot of HDR's table, or alone.
static NSData *guided(MTLPixelFormat format, u64 marks, int counter)
{
    enum { W = 1280, H = 720 };
    MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:format width:W height:H mipmapped:NO];
    d.storageMode = MTLStorageModeShared;
    d.usage = MTLTextureUsageRenderTarget;
    id<MTLTexture> target = [device newTextureWithDescriptor:d];
    MTLRenderPassDescriptor *pass = [MTLRenderPassDescriptor renderPassDescriptor];
    pass.colorAttachments[0].texture = target;
    pass.colorAttachments[0].loadAction = MTLLoadActionClear;
    pass.colorAttachments[0].clearColor = MTLClearColorMake(.25, .375, .5, 1);
    hdr_begin(marks, nil, nil, format);
    id<MTLCommandBuffer> cb = [queue commandBuffer];
    id<MTLRenderCommandEncoder> e = [cb renderCommandEncoderWithDescriptor:pass];
    if (hdr_now.on) [e setFragmentBuffer:hdr_tables offset:hdr_table_at() atIndex:0];
    struct fps_hud_uniform u = { .rect = { 0, 0, 3, 3 }, .inv_target = { 1.f / W, 1.f / H } };
    if (counter) [e setFragmentBytes:&u length:sizeof u atIndex:0];
    ig_draw3(e, (MTLViewport){ 0, 0, W, H, 0, 1 });
    [e endEncoding];
    [cb commit];
    [cb waitUntilCompleted];
    CHECK(cb.status == MTLCommandBufferStatusCompleted, "%s", cb.error.localizedDescription.UTF8String ?: "?");
    const NSUInteger pitch = W * (format == MTLPixelFormatRGBA16Float ? 8 : 4);
    NSMutableData *out = [NSMutableData dataWithLength:pitch * H];
    [target getBytes:out.mutableBytes bytesPerRow:pitch fromRegion:MTLRegionMake2D(0, 0, W, H) mipmapLevel:0];
    return out;
}

static void check_guide(MTLPixelFormat format, u64 marks)
{
    ig_requested = 0;
    NSData *const plain = guided(format, marks, 0);
    ig_requested = IG_KEYS;
    for (int i = 0; i < 500 && !ig_texture(device, IG_KEYS); i++) usleep(10000);
    NSData *const alone = guided(format, marks, 0);
    CHECK(![alone isEqual:plain], "the button guide shows");
    CHECK([guided(format, marks, 1) isEqual:alone], "the button guide looks the same after the frame counter");
    ig_requested = 0;
}

static void check_entry(NSData *words)
{
    enum { W = 1280, H = 720 };
    NSData *const empty = picture(W, H);
    struct panel_args menu = { .op = 4, .width = W, .height = H, .pixels = (uintptr_t)words.bytes, .value = words.length };
    struct panel_args bad = menu, gone = { .op = 1 };
    bad.value -= 40;
    panel(&bad);
    CHECK(!bad.ok && !panels_shown && [picture(W, H) isEqual:empty], "words it does not know are refused");
    panel(&menu);
    NSData *const shown = picture(W, H);
    CHECK(menu.ok && panels_shown == 1 && hm_shown && ![shown isEqual:empty], "the menu shows");
    // The picture made between two real ones gets the same menu at the same place.
    CHECK([picture(W, H) isEqual:shown], "every picture gets it alike");
    // A window made smaller, before the menu is drawn anew for it.
    NSData *const small = picture(640, 360);
    const uint32_t *s = small.bytes;
    CHECK((s[640 * 180 + 320] & 0xFFFFFF) && !(s[0] & 0xFFFFFF) && !(s[640 * 360 - 1] & 0xFFFFFF), "a smaller picture has all of it");
    panel(&bad);
    CHECK(!bad.ok && [picture(W, H) isEqual:shown], "a refusal changes nothing");
    // A window of another shape has the picture between two bars. The menu is the one for that picture, not one for the window made smaller.
    for (int wide = 0; wide < 2; wide++) {
        struct panel_args other = menu;
        *(wide ? &other.width : &other.height) = wide ? 1720 : 800;
        panel(&other);
        CHECK(other.ok && [picture(W, H) isEqual:shown], "%llux%llu: drawn for the picture in it", other.width, other.height);
    }
    // The classic panel in its place: opaque, in the middle, and only that.
    uint32_t colour[16 * 16];
    for (int i = 0; i < 16 * 16; i++) colour[i] = 0xFF102030;
    struct panel_args classic = { .width = 16, .height = 16, .pitch = 64, .pixels = (uintptr_t)colour };
    panel(&classic);
    NSData *const now = picture(W, H);
    const uint32_t *px = now.bytes;
    int lit = 0;
    for (int i = 0; i < W * H; i++) lit += (px[i] & 0xFFFFFF) == 0x102030;
    CHECK(classic.ok && panels_shown == 1 && !hm_shown && lit == 16 * 16 && (px[W * (H / 2) + W / 2] & 0xFFFFFF) == 0x102030, "the classic panel takes over: %d", lit);
    menu.ok = 0;
    panel(&menu);
    CHECK(menu.ok && panels_shown == 1 && [picture(W, H) isEqual:shown], "and back");
    panel(&gone);
    CHECK(gone.ok && !panels_shown && !hm_shown && [picture(W, H) isEqual:empty], "it goes");
}

int main(void) { @autoreleasepool {
    device = MTLCreateSystemDefaultDevice();
    queue = [device newCommandQueue];
    CHECK(queue && make_present_pipeline() && overlay_pipeline && panel_pipeline, "no Metal or SDR pipelines");
    NSData *data = [[@[@"HM3", @"Page", @"0", @"0", @"0", @"1", @"A made-up menu", @"", @"0", @"", @"0",
                        @"frame_counter", @"Counter", @"On", @"on"] componentsJoinedByString:@"\x1f"]
                    dataUsingEncoding:NSUTF8StringEncoding];
    struct panel_args a = { .op = 4, .width = 640, .height = 360, .pixels = (uintptr_t)data.bytes,
                            .value = data.length };
    id<MTLTexture> menu = hm_upload(&a);
    BOOL day = ![[NSUserDefaults.standardUserDefaults stringForKey:@"AppleInterfaceStyle"] isEqual:@"Dark"];
    CGContextRef bitmap = hm_menu(data.bytes, data.length, a.width, a.height, day);
    CHECK(bitmap && menu && menu.width == CGBitmapContextGetWidth(bitmap) &&
          menu.height == CGBitmapContextGetHeight(bitmap), "upload dimensions");
    const uint8_t *p = CGBitmapContextGetData(bitmap);
    size_t n = CGBitmapContextGetBytesPerRow(bitmap), edges = 0;
    for (size_t y = 0; y < menu.height; y++) for (size_t x = 0; x < menu.width; x++) {
        uint8_t alpha = p[n * y + x * 4 + 3];
        if (alpha > 0 && alpha < 255) edges++;
    }
    CHECK(!p[3] && edges && p[n * (menu.height / 2) + 4 * (menu.width / 2) + 3] == 255, "mask");
    check_overlay(menu, bitmap, 0, 0, 0);
    check_guide(MTLPixelFormatBGRA8Unorm, 0);
    setenv("WINMAC_HDR_SCREEN", "4:4", 1);
    setenv("WINMAC_HDR_FG", "0", 1);
    setenv("WINMAC_HDR_LOOK", "1", 1);
    u64 peak;
    CHECK(hdr_ask(&peak), "no HDR pipelines");
    atomic_store(&hdr_p3, 0);       // `add_texel` has the numbers for a screen with the colours of BT.709, whatever this Mac's has
    check_overlay(menu, bitmap, 1, 0, HDR_SCENE_PQ);
    check_overlay(menu, bitmap, 1, 1, HDR_SCENE_PQ | HDR_OVERLAY_PQ);
    check_overlay(menu, bitmap, 0, 1, HDR_SCENE_PQ | HDR_OVERLAY_PQ);
    check_guide(MTLPixelFormatRGBA16Float, HDR_SCENE_PQ);
    CGContextRelease(bitmap);
    check_entry(data);
    printf("F10 menu on %s: SDR, HDR, %zu half-clear texels, made smaller, borders, viewport, button guide, coming and going OK\n",
           device.name.UTF8String, edges);
} return 0; }
OBJC
} | clang -O1 -fobjc-arc -Wall -Wno-unused-function -Itools/metal/bridge -x objective-c - -o "$tmp/check" \
    -framework AppKit -framework CoreText -framework Metal -framework MetalFX -framework QuartzCore
"$tmp/check"
