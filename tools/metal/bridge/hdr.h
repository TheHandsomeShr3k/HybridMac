// HDR output (`WINMAC_HDR=1`, off unless set; the switch itself is read in crates/winmac-gpu/src/hdr.rs, which only then calls any of
// this). The title asks once whether the display shows HDR (panel entry, op 3). Told yes, it draws its picture in PQ codes, and:
//   - the window's layer takes linear light in 16 bits, 1.0 being the Mac's white. So the interface, the counter, the panels and the notice
//     are blended in light, not in PQ codes, by the same blending as before.
//   - the picture is fitted to what the screen of the game's window can show at this moment, with one table (hdr-math.h). macOS is asked
//     to fit nothing itself.
//   - a picture that still comes in 8 bits is shown as SDR in the same layer; 120 of them in a row, and the layer is as it was before.
// Whatever is missing, the title hears no, and every picture is made as without the switch.
// The bridge includes this once, behind its other drawing programs. Everything about a picture runs under submit_lock.
#include "hdr-math.h"

// From the PE side with every present, above bit 8 of present_args.refit.
enum { HDR_SCENE_PQ = 1, HDR_OVERLAY_PQ = 2 };
enum { HDR_TABLES = 8 };

static _Atomic int hdr_told;                            // the title heard yes at least once: from then on frame generation stays off
static _Atomic u64 hdr_room_now, hdr_room_possible;     // of the window's screen, in millionths of white; 0: not read yet
static double hdr_white = 203.0, hdr_peak;              // nits of the Mac's white; what the title heard as the screen's brightest
static id<MTLRenderPipelineState> hdr_programs[2][2][HDR_PROGRAMS];    // [linear light out][PQ in][which]
static id<MTLBuffer> hdr_tables;
static _Atomic int hdr_flying[HDR_TABLES];              // pictures on their way that read a table

// The program of this picture in the place of the usual one. Without HDR that is the usual one.
static id<MTLRenderPipelineState> hdr_or(id<MTLRenderPipelineState> usual, int which)
{
    if (!hdr_now.on) return usual;
    return hdr_programs[hdr_now.wide][which == HDR_OVERLAY ? hdr_now.overlay : hdr_now.scene][which] ?: usual;
}

// ---- The screen ----------------------------------------------------------------------------------------------------------
static int hdr_screen_forced(void)
{
    static int forced = -1;
    if (forced < 0) {
        double now, possible;
        forced = hdr_screen_named(getenv("WINMAC_HDR_SCREEN"), &now, &possible);
        if (forced) {
            atomic_store(&hdr_room_now, (u64)(now * 1e6));
            atomic_store(&hdr_room_possible, (u64)(possible * 1e6));
        }
    }
    return forced;
}

// On the main thread: what the screen with the game's window gives above white, now and at most. Asks to hear of every change.
static void hdr_screen_main(void)
{
    static int listening;
    if (!listening) {
        listening = 1;
        for (NSNotificationName name in @[ NSApplicationDidChangeScreenParametersNotification, NSWindowDidChangeScreenNotification ])
            [[NSNotificationCenter defaultCenter] addObserverForName:name object:nil queue:[NSOperationQueue mainQueue]
                                                          usingBlock:^(NSNotification *n) { WM_X86_ORDER (void)n; hdr_screen_main(); }];
    }
    NSView *view = (__bridge NSView *)metal_view;
    NSWindow *window = [view isKindOfClass:[NSView class]] ? view.window : nil;
    NSScreen *screen = window.screen ?: NSScreen.mainScreen;
    if (!screen) return;
    const double now = fmax(1.0, screen.maximumExtendedDynamicRangeColorComponentValue);
    const double possible = fmax(now, screen.maximumPotentialExtendedDynamicRangeColorComponentValue);
    const u64 n = (u64)(now * 1e6), p = (u64)(possible * 1e6), before = atomic_exchange(&hdr_room_now, n), most = atomic_exchange(&hdr_room_possible, p);
    static int said;
    if ((p != most || fabs((double)n / (double)(before ?: 1) - 1.0) > 0.1) && said++ < 40)
        fprintf(stderr, "winmac_metal: HDR: the window's screen shows %.2f times white now, %.2f at most\n", now, possible);
}

static void hdr_screen_look(dispatch_semaphore_t done)
{
    static _Atomic int asked;       // one question at a time, however long the main thread takes
    if (hdr_screen_forced()) { if (done) dispatch_semaphore_signal(done); return; }
    if (atomic_exchange(&asked, 1)) return;
    dispatch_async(dispatch_get_main_queue(), ^{ WM_X86_ORDER
        hdr_screen_main();
        atomic_store(&asked, 0);
        if (done) dispatch_semaphore_signal(done);
    });
}

// ---- The programs --------------------------------------------------------------------------------------------------------
static id<MTLLibrary> hdr_library(NSError **e)
{
    // The fragments of both programs as ordinary functions, then ours, which call them.
    NSString *all = [@[ @"#include <metal_stdlib>\nusing namespace metal;\n#define fragment\n", PRESENT_SOURCE, HI_PROGRAMM, @"#undef fragment\n",
#include "hdr-programs.h"
    ] componentsJoinedByString:@""];
    return [device newLibraryWithSource:all options:nil error:e];
}

static int hdr_make_programs(void)
{
    static const char *const names[HDR_PROGRAMS] = { "hdr_nearest", "hdr_linear", "hdr_shrink", "hdr_overlay", "hdr_hud", "hdr_panel", "hdr_notice" };
    NSError *e = nil;
    id<MTLLibrary> library = hdr_library(&e);
    for (int wide = 0; library && wide < 2; wide++) for (int pq = 0; pq < 2; pq++) for (int i = 0; i < HDR_PROGRAMS; i++) {
        if (!wide && (!pq || i > HDR_OVERLAY)) continue;        // the programs there always were do that
        if (wide && pq && i > HDR_OVERLAY) { hdr_programs[1][1][i] = hdr_programs[1][0][i]; continue; }
        MTLFunctionConstantValues *v = [MTLFunctionConstantValues new];
        const bool in = pq, out = !wide;
        [v setConstantValue:&in type:MTLDataTypeBool atIndex:0];
        [v setConstantValue:&out type:MTLDataTypeBool atIndex:1];
        MTLRenderPipelineDescriptor *d = [MTLRenderPipelineDescriptor new];
        d.vertexFunction = [library newFunctionWithName:i == HDR_HUD || i == HDR_PANEL ? @"fps_hud_vertex" : i == HDR_NOTICE ? @"hinweis_v" : @"present_vertex"];
        d.fragmentFunction = [library newFunctionWithName:@(names[i]) constantValues:v error:&e];
        d.colorAttachments[0].pixelFormat = wide ? MTLPixelFormatRGBA16Float : MTLPixelFormatBGRA8Unorm;
        if (i >= HDR_OVERLAY && i != HDR_PANEL) {
            d.colorAttachments[0].blendingEnabled = YES;
            d.colorAttachments[0].sourceRGBBlendFactor = i == HDR_NOTICE ? MTLBlendFactorOne : MTLBlendFactorSourceAlpha;
            d.colorAttachments[0].destinationRGBBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
            d.colorAttachments[0].sourceAlphaBlendFactor = MTLBlendFactorZero;
            d.colorAttachments[0].destinationAlphaBlendFactor = MTLBlendFactorOne;
        }
        if (d.vertexFunction && d.fragmentFunction) hdr_programs[wide][pq][i] = [device newRenderPipelineStateWithDescriptor:d error:&e];
        if (!hdr_programs[wide][pq][i]) library = nil;
    }
    if (!library) fprintf(stderr, "winmac_metal: HDR: no programs: %s\n", e.localizedDescription.UTF8String ?: "?");
    hdr_tables = [device newBufferWithLength:HDR_TABLES * sizeof(struct hdr_row) * HDR_CODES options:MTLResourceStorageModeShared | MTLResourceHazardTrackingModeUntracked];
    return library && hdr_tables;
}

// ---- The title's question ------------------------------------------------------------------------------------------------
// 1 and the peak in nits: the title may draw HDR. It asks more than once at its start, the first time before the window has its layer.
static int hdr_ask(u64 *peak)
{
    static dispatch_once_t once;
    static int ready;
    mfx_fg_init();
    const int with_fg = mfx_fg_enabled;
    if (!with_fg) dispatch_once(&once, ^{
        hdr_white = hdr_white_named(getenv("WINMAC_HDR_WHITE"));
        ready = hdr_make_programs();
    });
    if (!with_fg && ready && !hdr_screen_forced()) {
        // The main thread answers at once, or it is busy with something long: then what it said before counts.
        static _Atomic int late;
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        if ([NSThread isMainThread]) hdr_screen_main();
        else {
            hdr_screen_look(done);
            const int first = !atomic_load(&hdr_room_possible) && !atomic_load(&late);
            if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, first ? 2 * NSEC_PER_SEC : NSEC_PER_SEC / 10))) atomic_store(&late, 1);
        }
    }
    const double now = (double)atomic_load(&hdr_room_now) * 1e-6, possible = (double)atomic_load(&hdr_room_possible) * 1e-6;
    const char *no = with_fg ? "frame generation is on, which is made for 8-bit pictures" : !ready ? "its programs could not be made"
        : possible <= 0.0 ? "the screen did not answer" : possible < 2.0 ? "the screen shows less than twice white" : NULL;
    pthread_mutex_lock(&submit_lock);
    if (!no) { hdr_peak = hdr_peak_for(hdr_white, possible); atomic_store(&hdr_told, 1); }
    pthread_mutex_unlock(&submit_lock);
    static _Atomic u64 said;
    const u64 what = no ? 1 + (u64)(uintptr_t)no : (u64)hdr_peak << 1;
    if (atomic_exchange(&said, what) != what) {
        if (no) fprintf(stderr, "winmac_metal: HDR: off, %s\n", no);
        else fprintf(stderr, "winmac_metal: HDR: the title hears yes, up to %.0f nits (white is %.0f nits, the screen shows %.2f times white now, %.2f at most)\n", hdr_peak, hdr_white, now, possible);
    }
    if (no) return 0;
    *peak = (u64)hdr_peak;
    return 1;
}

// ---- The layer -----------------------------------------------------------------------------------------------------------
static void hdr_layer_main(int wide)
{
    static CGColorSpaceRef before;
    if (!layer || (layer.pixelFormat == MTLPixelFormatRGBA16Float) == wide) return;
    // The format first and the colours second, both ways: a picture that the game's thread waits for right now still has the format
    // before, and the other way round it would come with the new colours, far too bright.
    if (wide) {
        before = CGColorSpaceRetain(layer.colorspace);
        CGColorSpaceRef light = CGColorSpaceCreateWithName(kCGColorSpaceExtendedLinearITUR_2020);
        layer.wantsExtendedDynamicRangeContent = YES;
        if (@available(macOS 15.0, *)) layer.toneMapMode = CAToneMapModeNever;       // the table has done it
        layer.pixelFormat = MTLPixelFormatRGBA16Float;
        layer.colorspace = light;
        CGColorSpaceRelease(light);
    } else {
        layer.pixelFormat = MTLPixelFormatBGRA8Unorm;
        layer.colorspace = before;
        if (@available(macOS 15.0, *)) layer.toneMapMode = CAToneMapModeAutomatic;
        layer.wantsExtendedDynamicRangeContent = NO;
        CGColorSpaceRelease(before);
        before = NULL;
    }
    fprintf(stderr, "winmac_metal: HDR: the window takes %s\n", wide ? "linear light in 16 bits (BT.2020, 1.0 is white)" : "8 bits again, as without HDR");
}

// Which layer the pictures want, called before a drawable is asked for. The first in PQ brings the wide one, 120 without take it away.
static int hdr_wants_wide(u64 marks)
{
    static int plain = 120, wide;
    plain = marks & HDR_SCENE_PQ ? 0 : plain < 120 ? plain + 1 : 120;
    if (plain == 0) wide = 1;
    else if (plain == 120) wide = 0;
    return wide;
}
// The layer changes on the main thread, and this waits for nothing: a picture is made for whatever the drawable it gets is.
static void hdr_layer_for(u64 marks)
{
    static int asked;
    static u64 count;
    const int wide = hdr_wants_wide(marks);
    if (wide != asked) {
        asked = wide;
        dispatch_async(dispatch_get_main_queue(), ^{ WM_X86_ORDER hdr_layer_main(wide); });
    }
    if (wide && count++ % 30 == 0) hdr_screen_look(nil);
}

// ---- A picture -----------------------------------------------------------------------------------------------------------
// This picture's programs and table, for a target of `format`. Without HDR nothing changes: hdr_now.on is 0.
static void hdr_begin(u64 marks, id<MTLTexture> plane, id<MTLTexture> overlay, MTLPixelFormat format)
{
    static struct { double room, peak, white; } have;
    static double room;
    static u64 last, seen;
    hdr_now.wide = format == MTLPixelFormatRGBA16Float;
    hdr_now.scene = (marks & HDR_SCENE_PQ) != 0;
    hdr_now.overlay = (marks & HDR_OVERLAY_PQ) != 0;
    hdr_now.on = hdr_tables && (hdr_now.wide || hdr_now.scene || hdr_now.overlay);
    if (!hdr_now.on) return;
    const u64 now = now_ns();
    room = hdr_follow(room, (double)atomic_load(&hdr_room_now) * 1e-6, last ? (double)(now - last) * 1e-9 : 0.0);
    last = now;
    if (room != have.room || hdr_peak != have.peak || hdr_white != have.white) {
        // Into a table that no picture on its way reads. If there were none, this one is drawn with the table before.
        for (int i = 1; i < HDR_TABLES; i++) {
            const int k = (hdr_now.table + i) % HDR_TABLES;
            if (atomic_load(&hdr_flying[k])) continue;
            hdr_fill((struct hdr_row *)hdr_tables.contents + k * HDR_CODES, hdr_white, hdr_peak, room);
            hdr_now.table = k;
            have.room = room; have.peak = hdr_peak; have.white = hdr_white;
            break;
        }
    }
    const u64 what = 1 + (u64)hdr_now.wide + 2 * (marks & 3) + 8 * (plane.pixelFormat + 1024 * (overlay.pixelFormat + 1024 * (u64)plane.width));
    static int said;
    if (what != seen && said++ < 40)
        fprintf(stderr, "winmac_metal: HDR: picture %lux%lu format %lu as %s, interface %lux%lu format %lu as %s, into %s, white %.0f nits, screen %.2f times white\n",
                (unsigned long)plane.width, (unsigned long)plane.height, (unsigned long)plane.pixelFormat, hdr_now.scene ? "PQ" : "SDR",
                (unsigned long)overlay.width, (unsigned long)overlay.height, (unsigned long)overlay.pixelFormat, hdr_now.overlay ? "PQ" : "SDR",
                hdr_now.wide ? "linear light" : "8 bits", hdr_white, room);
    seen = what;
}
static NSUInteger hdr_table_at(void) { return (NSUInteger)hdr_now.table * sizeof(struct hdr_row) * HDR_CODES; }

// What the scaler of MetalFX writes: the plane's own codes. The program that shows them turns them into light.
static MTLPixelFormat hdr_scaled(id<MTLTexture> plane, MTLPixelFormat target) { return hdr_now.on && plane ? plane.pixelFormat : target; }
// The program of the small 8-bit pictures (frame_levels).
static id<MTLRenderPipelineState> hdr_small(id<MTLRenderPipelineState> usual) { return hdr_now.on && hdr_now.scene ? hdr_programs[0][1][HDR_LINEAR] : usual; }

// Right before the commit: this picture reads the table until its feedback comes (then `next`, which was there before, runs too).
typedef void (^hdr_after)(double gpu_start, double gpu_end, NSError *err);
static hdr_after hdr_flight(hdr_after next)
{
    const int k = hdr_now.table;
    atomic_fetch_add(&hdr_flying[k], 1);
    return ^(double gpu_start, double gpu_end, NSError *err) {
        atomic_fetch_sub(&hdr_flying[k], 1);
        if (next) next(gpu_start, gpu_end, err);
    };
}
