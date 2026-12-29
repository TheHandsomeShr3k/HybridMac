#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Pictures made in between by AMD Redstone, as present() draws and shows them, with a graphics chip and a window made of nothing (tools/metal/fake-chip.h) and stand-ins for Redstone and the Neural Engine. The bridge
# itself is the real one, whole. First the usual way, all on the graphics chip: what is handed to that is the same, call for call, whether or not WINMAC_REDSTONE_NEURAL is set, as long as the
# Neural Engine is not there; and if it is, as long as that is not set to 1, and with WINMAC_REDSTONE_CLEAN=1. Then the way over the Neural Engine (tools/metal/bridge/fg-neural.h) with a title that goes on drawing meanwhile, by a clock that goes by itself: nobody reads or writes a texture ahead of
# who had it before, each made picture shows between the two it belongs between, and the title's own picture keeps its time whatever the Neural Engine does: late, broken or never back.
# The clock of these goes slowly, and they all run at once: a minute or two.
# With WINMAC_FG_LATE=1 (late-picture.sh): these again, and the window is asked only when there is something to show in it (tools/metal/bridge/fg-late.h).
# WINMAC_MADE_PICTURE=<name>: that one alone, with its log.
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/winmac-made-picture.XXXXXX")"
trap 'rm -r "$work"' EXIT
WINMAC_BRIDGE_CHIP=none "$here/with-bridge.sh" "$work/check" <<'TEST'
#include "fake-chip.h"
static int bad;
#define IS(x, ...) do { if (!(x) && bad++ < 12) { printf("not so (line %d): ", __LINE__); printf(__VA_ARGS__); printf("\n"); } } while (0)

// ---- Redstone and the Neural Engine ------------------------------------------------------------------------------------------------
struct redstone_ahead { unsigned number; void *numbers; };
static int engine;                                      // it is there
static double takes[2] = { 0.002, 0.003 };              // s for each network
static _Atomic int hangs, refuses, works;
static ChipTexture *numbers;                            // its buffers and surfaces, all as one
static unsigned begun, by_chip;                         // pictures, and those of them that the graphics chip makes whole
static double chance(double from, double to) { static _Atomic unsigned seed = 5; unsigned s = atomic_fetch_add(&seed, 1) * 2654435761u; s ^= s >> 15; return from + (to - from) * (s % 10001) / 10000; }
int redstone_asked(void) { return 1; }
int redstone_there(id<MTLDevice> d, char *why, size_t room) { return 1; }
id<MTLComputePipelineState> redstone_take_program(int r32) { return nil; }
struct redstone_take redstone_take_args(uint32_t w, uint32_t h, float a, float b, float n, float f, int r) { return (struct redstone_take){ w, h, a, b, n, f }; }
int redstone_ready(MTLPixelFormat format, uint64_t w, uint64_t h, uint64_t iw, uint64_t ih, char *why, size_t room) { return 1; }
int redstone_make(id<MTLCommandBuffer> cb, const struct redstone_picture *p, char *why, size_t room)
{
    chip_step(cb, @"Redstone makes it", p->fence, p->reset ? @[ p->now, p->depth, p->motion ] : @[ p->now, p->before, p->depth, p->motion, numbers ], p->reset ? @[ numbers ] : @[ numbers, p->out ]);
    begun++;
    by_chip++;
    return !p->reset;
}
float redstone_camera_share(void) { return 1; }
const char *redstone_way(void) { return "a stand-in"; }
int redstone_neural(void) { return engine; }
static double tested;                                   // s for both networks in Setup's test. 0: that did not say
double redstone_neural_takes(void) { return tested; }
static id<MTLTexture> act_now, act_before, act_out;
int redstone_ahead(id<MTLCommandBuffer> cb, const struct redstone_picture *p, struct redstone_ahead **to, char *why, size_t room)
{
    chip_step(cb, @"act 1", p->fence, p->reset ? @[ p->now, p->depth, p->motion ] : @[ p->now, p->before, p->depth, p->motion, numbers ], @[ numbers ]);
    begun++;
    if (p->reset) return 0;
    act_now = p->now; act_before = p->before; act_out = p->out;
    *to = calloc(1, sizeof **to);
    (*to)->number = begun;
    (*to)->numbers = (void *)CFBridgingRetain(numbers);
    return 1;
}
static struct { unsigned number; int act, how; } loses[4];     // the chip loses this act of this picture (ChipOrder)
int redstone_act(struct redstone_ahead *a, int act, id<MTLCommandBuffer> cb, id<MTLFence> f, char *why, size_t room)
{
    IS(a->number == begun, "an act of another picture");
    for (int i = 0; i < 4; i++) if (loses[i].how && loses[i].number == a->number && loses[i].act == act) ((ChipOrder *)(id)cb)->loses = loses[i].how;
    if (act == 1) chip_step(cb, @"act 2", nil, @[ act_now, act_before, numbers ], @[ numbers ]);
    else chip_step(cb, @"act 3", f, @[ act_now, act_before, numbers ], @[ numbers, act_out ]);
    return 1;
}
int redstone_network(struct redstone_ahead *a, int which, char *why, size_t room)
{
    IS(atomic_fetch_add(&works, 1) == 0, "two networks at once");
    const ChipTexture *const own = (__bridge ChipTexture *)a->numbers;
    pthread_mutex_lock(&chip_lock);
    IS([chip_over containsIndex:own->writer], "the numbers of act %d are not there yet", which + 1);
    pthread_mutex_unlock(&chip_lock);
    usleep((useconds_t)(takes[which] * chance(0.8, 1.3) * 1e6));
    while (atomic_load(&hangs) == which + 1) usleep(1000);
    atomic_fetch_sub(&works, 1);
    if (atomic_load(&refuses) != which + 1) return 1;
    snprintf(why, room, "a made-up reason");
    return 0;
}
void redstone_let_go(struct redstone_ahead *a) { CFRelease(a->numbers); free(a); }

// ---- The title ----------------------------------------------------------------------------------------------------------------------
static ChipLayer *window;
static ChipTexture *planes[2], *displays;
static NSUInteger broad = 1920, high = 1080;
static int hdr, lay, kind = 2;                          // lay: 0 the picture as a whole, 1 the world is kept ahead of the displays, 2 the displays are a picture of their own
static _Thread_local double cost;                       // s that the order committed next takes
static int no_clock;                                    // who leaves the made picture out when its time is up does not get to it
static dispatch_source_t stopped;
static u64 frame;
static struct seen { ChipShown *made, *real; double called, back; } seen[4000];
static void sizes(void)
{
    const NSUInteger all = MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite | MTLTextureUsageRenderTarget, iw = broad * 2 / 3, ih = high * 2 / 3;
    for (int i = 0; i < 2; i++) planes[i] = chip_texture(i ? @"title1" : @"title0", broad, high, hdr ? MTLPixelFormatRGB10A2Unorm : MTLPixelFormatRGBA8Unorm, all);
    displays = chip_texture(@"displays", broad, high, MTLPixelFormatBGRA8Unorm, all);
    for (int i = 0; i < 2; i++) rs_depth[i] = (id)chip_texture(i ? @"depth1" : @"depth0", iw, ih, MTLPixelFormatR32Float, all);
    rs_motion = (id)chip_texture(@"motion", iw, ih, MTLPixelFormatRG16Float, all);
    fg_depth_r32f = (id)chip_texture(@"depth", iw, ih, MTLPixelFormatR32Float, all);
    fg_motion_snap = (id)chip_texture(@"motion of MetalFX", iw, ih, MTLPixelFormatRG16Float, all);
    for (ChipTexture *t in @[ planes[0], planes[1], displays, rs_depth[0], rs_depth[1], rs_motion, fg_depth_r32f, fg_motion_snap ]) t->title = 1;
    numbers = chip_texture(@"numbers", 1, 1, MTLPixelFormatR16Float, all);
}
// With WINMAC_FG_LATE=1 present() gets pictures of the bridge's own, and a thread asks the window when they are drawn (fg-late.h). Each is followed from there: as which it was named, for when, and when it showed.
static NSMutableArray<ChipShown *> *asks;               // what that got
static void follow(void)
{
    static char mine;
    const SEL born = @selector(initAt:), named = @selector(presentAtTime:), over = @selector(isOver);
    IMP const was_born = method_getImplementation(class_getInstanceMethod(WinMacLate.class, born)), was_named = method_getImplementation(class_getInstanceMethod(WinMacLate.class, named)),
              was_over = method_getImplementation(class_getInstanceMethod(WinMacLate.class, over));
    chip_swap(WinMacLate.class, born, NO, ^id(WinMacLate *l, int where) {
        l = ((id (*)(id, SEL, int))was_born)(l, born, where);
        ChipShown *const s = [ChipShown new];
        [asks addObject:s];
        objc_setAssociatedObject(l, &mine, s, OBJC_ASSOCIATION_RETAIN);
        atomic_fetch_add(&chip_open, 1);
        [l addPresentedHandler:^(id<MTLDrawable> d) { s->time = d.presentedTime; atomic_fetch_sub(&chip_open, 1); }];
        return l;
    });
    chip_swap(WinMacLate.class, named, NO, ^(WinMacLate *l, CFTimeInterval t) {
        ChipShown *const s = objc_getAssociatedObject(l, &mine);
        s->turn = -1;
        s->wanted = t;
        ((void (*)(id, SEL, CFTimeInterval))was_named)(l, named, t);
    });
    chip_swap(WinMacLate.class, over, NO, ^(WinMacLate *l) {
        ChipShown *const s = objc_getAssociatedObject(l, &mine);
        if (s && s->turn < 0) s->turn = atomic_load(&chip_turns);          // the window has just heard of the one it was copied to
        ((void (*)(id, SEL))was_over)(l, over);
    });
}
// One picture of the title: it draws to all it has, hands that over, and presents.
static void picture(double chip)
{
    frame++;
    ChipTexture *plane = planes[frame & 1];
    pthread_mutex_lock(&submit_lock);
    id<MTLCommandBuffer> cb = [queue commandBuffer];
    chip_step(cb, @"the title draws", fence, @[], @[ plane ]);
    rs_turn = !rs_turn;
    rs_depth_no[rs_turn] = ++rs_depth_count;
    chip_step(cb, @"its depth and motion are taken", fence, @[], kind == 2 ? @[ rs_depth[rs_turn], rs_motion ] : @[ fg_depth_r32f, fg_motion_snap ]);
    fg_snap_w = broad * 2 / 3; fg_snap_h = high * 2 / 3;
    NSMutableArray *keep = [NSMutableArray new];
    if (lay == 1) {
        fn_apart(&fg_curr_color, &fg_curr_w, &fg_curr_h, &fg_curr_fmt, &fg_curr_usage);       // as K_KEEP_WORLD does
        id<MTLTexture> kept = mfx_ensure_private_tex(&fg_curr_color, &fg_curr_w, &fg_curr_h, &fg_curr_fmt, &fg_curr_usage, broad, high, hdr_kept((id)plane), fg_color_usage, keep);
        chip_step(cb, @"the world is kept", fence, @[ plane ], @[ kept ]);
        fg_world_of = (u64)(uintptr_t)(__bridge void *)plane;
        chip_step(cb, @"the title draws its displays", fence, @[], @[ plane ]);
    } else if (lay == 2) chip_step(cb, @"the title draws its displays", fence, @[], @[ displays ]);
    [cb addCompletedHandler:^(id<MTLCommandBuffer> done) { (void)keep; }];
    cost = chip;
    [cb commit];
    cost = 0;
    atomic_store(&fg_snap_valid, kind);
    pthread_mutex_unlock(&submit_lock);
    struct present_args a = { .frame = frame, .refit = SHOWS_WORLD | (u64)(hdr ? HDR_SCENE_PQ : 0) << 8, .texture = (u64)(uintptr_t)(__bridge void *)plane, .overlay = lay == 2 ? (u64)(uintptr_t)(__bridge void *)displays : 0 };
    struct seen *s = &seen[frame];
    s->called = now_ns() * 1e-9;
    window->gave = nil;
    asks = fl_on() ? [NSMutableArray new] : nil;
    present(&a);
    s->back = now_ns() * 1e-9;
    if (no_clock && !stopped) {                         // while its thread is in the network: then nobody but the clock and the title can do it
        while (!atomic_load(&works) && atomic_load(&fn_last->job.is) == RT_OPEN) usleep(50);
        if (atomic_load(&works) && atomic_load(&fn_last->job.is) == RT_OPEN) dispatch_suspend(stopped = fn_last->clock);
    }
    NSArray<ChipShown *> *const gave = asks ?: window->gave;
    IS((a.ok & 255) == 1 && gave.count, "picture %llu was not shown", frame);
    s->real = gave.lastObject;
    s->made = gave.count > 1 ? gave[0] : nil;
}
static void run(int pictures, double pace, double chip)
{
    double next = now_ns() * 1e-9;
    for (int i = 0; i < pictures; i++) { @autoreleasepool {
        next = fmax(next + pace, now_ns() * 1e-9);
        picture(chip * chance(0.9, 1.1));
        al_sleep(fmax(0, next - now_ns() * 1e-9));
    } }
}
// What the window showed of the pictures from `from` on: each in its place. Returns how many made ones there were; `late`: how far behind its time the title's own came at the most.
static double to_screen;                                // the longest from the title's call until its own picture shows
static int shown(u64 from, double *late, double *held)
{
    to_screen = 0;
    int made = 0;
    *late = *held = 0;
    double last = 0;
    int turn = 0;
    for (u64 i = from; i <= frame; i++) {
        const struct seen *s = &seen[i];
        IS(s->real->turn > turn && !(s->made && s->made->turn && (s->made->turn < turn || s->made->turn > s->real->turn)), "the window heard of picture %llu as number %d, of the made one ahead of it as %d, after %d", i,
           s->real->turn, s->made ? s->made->turn : 0, turn);
        turn = s->real->turn;
        IS(s->real->time > last, "picture %llu shows at %.4f, ahead of the one before it (%.4f)", i, s->real->time, last);
        if (s->made && s->made->time > 0) {
            made++;
            IS(s->made->time > last && s->made->time < s->real->time, "the made one ahead of picture %llu shows at %.4f, between %.4f and %.4f", i, s->made->time, last, s->real->time);
        }
        if (s->real->wanted > 0) *late = fmax(*late, s->real->time - fmax(s->real->wanted, last + window->least));
        *held = fmax(*held, s->back - s->called);
        to_screen = fmax(to_screen, s->real->time - s->called);
        last = s->real->time;
    }
    return made;
}
static char *heard(void)                                // the log since the last time
{
    static char *all;
    static long at;
    fflush(stderr);
    FILE *f = fopen(getenv("LOG"), "r");
    fseek(f, 0, SEEK_END);
    const long end = ftell(f);
    free(all);
    all = calloc(1, (size_t)(end - at) + 1);
    fseek(f, at, SEEK_SET);
    fread(all, 1, (size_t)(end - at), f);
    fclose(f);
    at = end;
    return all;
}
static int count(const char *in, const char *what) { int n = 0; for (const char *p = in; (p = strstr(p, what)); p++) n++; return n; }
static void screen(double least, double fine) { atomic_store(&screen_least_ns, (u64)(least * 1e9)); atomic_store(&screen_step_ns, (u64)(fine * 1e9)); window->least = least > 0 ? least : 0.004; }
static void done(const char *name, u64 from, int made, double late, double held)
{
    chip_rest();
    IS(!atomic_load(&chip_races), "%d races", atomic_load(&chip_races));
    printf("%s: %llu pictures, %d made ones shown, the title's own at most %.1f ms behind its time and %.1f behind its call, present() %.1f ms at most, %d races%s\n", name, frame - from + 1, made, late * 1e3, to_screen * 1e3, held * 1e3, atomic_load(&chip_races), bad ? ", WRONG" : "");
}

// Two texts of all calls. Only a time may be off, by a few millionths of a second: which of two orders is told first that it is over is up to macOS, and what is known of the last ones goes by that.
static int same(const char *one, const char *two)
{
    NSArray<NSString *> *const a = [[NSString stringWithContentsOfFile:@(one) encoding:NSUTF8StringEncoding error:nil] componentsSeparatedByString:@"\n"],
                        *const b = [[NSString stringWithContentsOfFile:@(two) encoding:NSUTF8StringEncoding error:nil] componentsSeparatedByString:@"\n"];
    IS(a.count > 1000, "there are no calls");
    for (NSUInteger i = 0; i < MAX(a.count, b.count) && bad < 12; i++) {
        NSString *const x = i < a.count ? a[i] : @"nothing", *const y = i < b.count ? b[i] : @"nothing";
        if ([x isEqual:y]) continue;
        NSArray<NSString *> *const u = [x componentsSeparatedByString:@" "], *const v = [y componentsSeparatedByString:@" "];
        int alike = u.count == v.count;
        for (NSUInteger k = 0; alike && k < u.count; k++) alike = [u[k] isEqual:v[k]] || ([u[k] containsString:@"."] && [v[k] containsString:@"."] && fabs(u[k].doubleValue - v[k].doubleValue) < 5e-6);
        IS(alike, "call %lu: \"%s\" and \"%s\"", (unsigned long)i + 1, x.UTF8String, y.UTF8String);
    }
    return bad != 0;
}
int main(int argc, char **argv)
{
    const char *name = argv[1];
    if (!strcmp(name, "same")) return same(argv[2], argv[3]);
    freopen(getenv("LOG"), "w", stderr);
    setvbuf(stderr, NULL, _IOLBF, 0);
    setenv("WINMAC_REDSTONE_FG", "1", 1);
    setenv("WINMAC_METALFX_FG_SPACING", "0", 1);
    if (strcmp(name, "calls")) chip_slow = 5;
    if (!strcmp(name, "pace")) setenv("WINMAC_FRAME_HZ", "max", 1);
    hdr = strstr(name, "hdr") != NULL;
    if (hdr) { setenv("WINMAC_HDR", "1", 1); setenv("WINMAC_HDR_FG", "1", 1); setenv("WINMAC_HDR_SCREEN", "4:8", 1); }
    window = chip_begin();
    window->wide = 2880; window->high = 1620;
    follow();
    chip_takes = ^double(NSString *on, NSString *order) { return cost ?: [on hasPrefix:@"order"] ? 0.0004 : chance(0.0002, 0.0008); };
    mfx_fg_init();
    mfx_fg_snap_pipeline(0);
    while (atomic_load(&fg_snap_made) < 2) usleep(1000);
    if (hdr) { u64 peak = 0; IS(hdr_ask(&peak) && hdr_fg, "HDR is not there"); window->format = MTLPixelFormatRGBA16Float; }
    IS(mfx_fg_enabled == 2, "Redstone is not on");
    sizes();
    double late, held;
    const u64 from = 1;

    if (!strcmp(name, "calls")) {                       // the usual way, by a clock of its own: every call. A third word: the Neural Engine is there
        engine = argc > 3;
        atomic_store(&chip_set, 1000000000000ull);
        chip_takes = nil;
        chip_text = [NSMutableString new];
        chip_down = 1;
        fps_overlay_on = 0;                             // it says how busy the processor is
        for (int filter = 0; filter < 3; filter++) for (lay = 0; lay < 3; lay++) for (int plan = 0; plan < 2; plan++) {
            present_filter_mode = filter;
            atomic_store(&fg_over_on, lay == 1);
            screen(plan ? 0.00833 : 0, plan ? 0.00417 : 0);
            window->least = 0;
            for (int i = 0; i < 4; i++) { atomic_fetch_add(&chip_set, 33000000); picture(0); chip_rest(); }
        }
        [chip_text writeToFile:@(argv[2]) atomically:YES encoding:NSUTF8StringEncoding error:nil];
        const int made = count(chip_text.UTF8String, "Redstone makes it reads");
        IS(made > 60 && !strstr(chip_text.UTF8String, "act 1"), "%d made", made);
        chip_rest();
        IS(!atomic_load(&chip_races), "%d races", atomic_load(&chip_races));
        printf("the usual way: %llu pictures, %d made ones, %lu calls\n", frame, made, (unsigned long)[chip_text componentsSeparatedByString:@"\n"].count);
        return bad != 0;
    }
    engine = 1;
    fps_overlay_on = 1;
    screen(0.00833, 0.00417);
    if (!strcmp(name, "planned") || !strcmp(name, "hdr")) {
        lay = 2;
        const int all = hdr ? 120 : 340;
        run(all, 0.0333, 0.012);
        const int made = (chip_rest(), shown(from, &late, &held));
        const char *log = heard();
        IS(made > all - 12 && late < 0.006, "%d made ones shown, %.1f ms behind", made, late * 1e3);
        IS(count(log, "first Redstone picture made: 1920x1080") == 1 && strstr(log, "both networks on the Neural Engine"), "the first one is in the log");
        IS(count(log, "AMD Redstone over the Neural Engine (10 s): ") == !hdr, "and the line of the first ten seconds");
        IS(abs(count(log, "\nGPUCLOCK g ") - made) <= 1 && count(log, "\nGPUCLOCK k ") >= made, "the launcher counts %d made ones of %d", count(log, "\nGPUCLOCK g "), made);
        IS(count(log, "\nGPUCLOCK p ") == all, "and the title's own");
        done(name, from, made, late, held);
        const char *line = strstr(log, "winmac_metal: AMD Redstone over the Neural Engine");
        if (line) printf("    %.*s\n", (int)strcspn(line, "\n"), line);
    } else if (!strcmp(name, "unplanned")) {            // no screen anybody knows, the displays taken out of the picture, MetalFX's scaler
        lay = 1;
        atomic_store(&fg_over_on, 1);
        present_filter_mode = 2;
        screen(0, 0);
        run(120, 0.0333, 0.012);
        const int made = (chip_rest(), shown(from, &late, &held));
        IS(made > 108 && late < 0.006, "%d made ones shown, %.1f ms behind", made, late * 1e3);
        done(name, from, made, late, held);
    } else if (!strcmp(name, "sixty")) {                // a screen of 60 and a title of 30: two of its pictures for one, and nothing to choose
        lay = 2;
        screen(0.01667, 0);
        run(120, 0.0333, 0.012);
        const int made = (chip_rest(), shown(from, &late, &held));
        IS(made > 108 && late < 0.018, "%d made ones shown, %.1f ms behind", made, late * 1e3);
        done(name, from, made, late, held);
    } else if (!strcmp(name, "late")) {                 // three late ones, and the graphics chip has it back
        lay = 1;
        atomic_store(&fg_over_on, 1);
        run(40, 0.0333, 0.012);
        IS(fg_plan.done > 0.008 && fg_plan.done < 0.016, "the plan takes the title's own work for %.1f ms, and it is 12: the networks are not the title's", fg_plan.done * 1e3);
        takes[0] = 0.030; takes[1] = 0.050;
        run(40, 0.0333, 0.012);
        const int made = (chip_rest(), shown(from, &late, &held));
        const char *log = heard();
        IS(count(log, "computes on the graphics chip again, for 5 s: with the Neural Engine it was late 3 times in a row") == 1, "it says that it went back");
        IS(fg_told.lost >= 3 && fg_told.made >= 70, "the log hears of %d pairs, %d of them without a made one", fg_told.made, fg_told.lost);
        // One that was left out is told once, by whoever does it first. Told twice, the title's own behind it is never waited for, and the next made one has nothing before it.
        IS(fg_told.after_n > 60 && fg_told.before_n >= fg_told.after_n - 1, "of %d made ones the log knows how long after the title's own they came for %d", fg_told.after_n, fg_told.before_n);
        IS(made > 64 && made < 77 && late < 0.006, "%d made ones shown, %.1f ms behind", made, late * 1e3);
        IS(to_screen < (fl_on() ? 0.075 : 0.060), "%.1f ms from the call to the screen", to_screen * 1e3);     // asked late, a made one has all of the title's time, not half of it
        IS(held < 0.080, "the title was held up for %.1f ms", held * 1e3);             // the window itself lets go after a second
        done(name, from, made, late, held);
    } else if (!strcmp(name, "pace")) {                 // a scene so fast that there is no time for both networks, for more than the two seconds the chip has it then at the least: it makes those, and nobody sees it change
        lay = 2;
        tested = takes[0] + takes[1];
        run(40, 0.0333, 0.012);
        IS(by_chip == 0, "%u by the chip at 30 a second", by_chip);
        run(130, 0.018, 0.008);
        const unsigned fast = by_chip;
        IS(fl_on() ? !fast : fast > 120, "%u by the chip at 55 a second", fast);       // asked late, there is time for both at that pace as well
        run(60, 0.0333, 0.012);
        IS(by_chip - fast < 8, "%u by the chip when it is slow again", by_chip - fast);
        const int made = (chip_rest(), shown(from, &late, &held));
        const char *log = heard();
        IS(fl_on() || count(log, "computes on the graphics chip for now: both networks take ") == 1 && count(log, "has time for the Neural Engine again: ") == 1 && !strstr(log, "graphics chip again"), "each change is told once");
        IS(made > 220 && late < 0.010, "%d made ones shown, %.1f ms behind", made, late * 1e3);
        IS(held < 0.080, "the title was held up for %.1f ms", held * 1e3);
        done(name, from, made, late, held);
    } else if (!strcmp(name, "limited")) {              // one that waits for its own limit of 30 a second: it could do 45, but it does not
        lay = 2;
        tested = 0.0089;
        for (int i = 0; i < 60; i++) { fn_pace = 0.022; run(1, 0.0333, 0.004); }
        const int made = (chip_rest(), shown(from, &late, &held));
        IS(by_chip == 0, "%u by the chip", by_chip);
        IS(made > 54 && late < 0.006, "%d made ones shown, %.1f ms behind", made, late * 1e3);
        done(name, from, made, late, held);
    } else if (!strcmp(name, "hangs")) {                // it never comes back
        lay = 1;
        atomic_store(&fg_over_on, 1);
        run(30, 0.0333, 0.012);
        atomic_store(&hangs, 2);
        run(50, 0.0333, 0.012);
        const int made = (chip_rest(), shown(from, &late, &held));
        const char *log = heard();
        IS(count(log, "for good: the Neural Engine does not come back") == 1, "it says that it gave up");
        IS(made > 30 && made < 50 && late < 0.006, "%d made ones shown, %.1f ms behind", made, late * 1e3);
        IS(held < 0.080, "the title was held up for %.1f ms", held * 1e3);             // the window itself lets go after a second
        atomic_store(&hangs, 0);                        // and then it does after all
        run(10, 0.0333, 0.012);
        done(name, from, made, late, held);
    } else if (!strcmp(name, "clock")) {                // the same, and the processor has so much to do that the clock is late as well: the title's next picture sees to it
        lay = 2;
        run(30, 0.0333, 0.012);
        atomic_store(&hangs, 1);
        no_clock = 1;
        run(12, 0.0333, 0.012);
        IS(stopped, "no clock was stopped");
        const int made = (chip_rest(), shown(from, &late, &held));
        IS(made > 20 && made < 32 && late < 0.040, "%d made ones shown, %.1f ms behind", made, late * 1e3);
        IS(held < 0.080, "the title was held up for %.1f ms", held * 1e3);
        if (stopped) dispatch_resume(stopped);
        atomic_store(&hangs, 0);
        run(10, 0.0333, 0.012);
        done(name, from, made, late, held);
    } else if (!strcmp(name, "broken")) {               // it says no; and the chip loses orders
        lay = 2;
        for (int i = 0; i < 4; i++) { loses[i].number = begun + 16 * ((unsigned)i + 1); loses[i].act = 1 + i / 2; loses[i].how = 1 + i % 2; }      // act 2 and act 3, each in both ways
        run(80, 0.0333, 0.012);
        int made = (chip_rest(), shown(from, &late, &held));
        const char *log = heard();
        IS(count(log, "act 2 of a made picture failed") == 2 && count(log, "act 3 of a made picture failed") == 2 && !strstr(log, "graphics chip again"), "four lost orders are four pictures");
        IS(made > 60 && made < 76, "%d made ones shown", made);
        atomic_store(&refuses, 1);
        run(40, 0.0333, 0.012);
        made = (chip_rest(), shown(from, &late, &held));
        log = heard();
        IS(count(log, "for good: the Neural Engine says: a made-up reason") == 1, "and why");
        IS(made > 100 && late < 0.006, "%d made ones shown, %.1f ms behind", made, late * 1e3);
        done(name, from, made, late, held);
    } else if (!strcmp(name, "bound")) {                // the graphics chip has all it can do, and nothing but present() holds the title up: how far does that run ahead of the screen? First the chip makes them, then the Neural Engine
        lay = 2;
        double ahead[2] = { 0, 0 }, pace[2];
        for (int by = 0; by < 2; by++) {
            engine = by;
            const u64 since = frame + 11;               // the first ten only fill the line
            run(50, 0, 0.030);
            chip_rest();
            for (u64 i = since; i <= frame; i++) ahead[by] += (seen[i].real->time - seen[i].called) / (frame - since + 1);
            pace[by] = (seen[frame].real->time - seen[since].real->time) / (frame - since);
        }
        const int made = shown(from, &late, &held);
        IS(by_chip >= 48, "%u by the chip", by_chip);
        IS(ahead[0] < 0.075 && ahead[1] < 0.080, "%.1f ms from the call to the screen where the chip makes them, and %.1f where the Neural Engine does", ahead[0] * 1e3, ahead[1] * 1e3);
        IS(!fl_on() || (pace[0] < 0.035 && pace[1] < 0.035), "a picture every %.1f ms and %.1f, and the chip could do one every 32", pace[0] * 1e3, pace[1] * 1e3);
        done(name, from, made, late, held);
        printf("    from the call to the screen %.1f ms where the chip makes them, %.1f where the Neural Engine does; a picture every %.1f ms and %.1f\n", ahead[0] * 1e3, ahead[1] * 1e3, pace[0] * 1e3, pace[1] * 1e3);
    } else if (!strcmp(name, "long")) {                 // as at 3840x2160: both networks take 20 ms of the 33. Only where the window is asked late is there time for that
        lay = 2;
        takes[0] = 0.007; takes[1] = 0.013;
        tested = 0.020;
        run(150, 0.0333, 0.012);
        const int made = (chip_rest(), shown(from, &late, &held));
        double uneven = 0, most = 0;
        int n = 0;
        for (u64 i = 60; i <= frame; i++) if (seen[i].made && seen[i].made->time > 0) {
            const double off = fabs((seen[i].real->time - seen[i].made->time) - (seen[i].made->time - seen[i - 1].real->time));
            uneven += off; most = fmax(most, off); n++;
        }
        IS(by_chip == 0, "%u by the chip", by_chip);
        IS(made > 138 && late < 0.006, "%d made ones shown, %.1f ms behind", made, late * 1e3);
        IS(n > 80 && uneven / n < 0.004, "the two gaps differ by %.1f ms, %.1f at most", uneven / n * 1e3, most * 1e3);
        IS(to_screen < 0.080 && held < 0.010, "%.1f ms from the call to the screen, and the title was held up for %.1f", to_screen * 1e3, held * 1e3);
        done(name, from, made, late, held);
        printf("    the two gaps differ by %.1f ms, %.1f at most\n", uneven / n * 1e3, most * 1e3);
    } else if (!strcmp(name, "changes")) {              // sizes, who makes them, how it is scaled, and a title so fast that the next picture is drawn while the last is on its way
        atomic_store(&fg_over_on, 1);
        chip_takes = ^double(NSString *on, NSString *order) { return cost ?: [on hasPrefix:@"order"] ? 0.0004 : chance(0, 1) < 0.05 ? 0.03 : chance(0.0002, 0.0008); };       // now and then an act stands behind something long
        for (int i = 0; i < 36; i++) {
            lay = i % 3;
            if (i % 4 == 3) { broad = broad == 1920 ? 2560 : 1920; high = broad * 9 / 16; sizes(); }
            pthread_mutex_lock(&submit_lock);
            fg_turn(kind = i % 5 == 4 ? 1 : 2, "", "");
            pthread_mutex_unlock(&submit_lock);
            present_filter_mode = i / 2 % 3;
            screen(i % 7 ? 0.004 : 0, i % 7 ? 0.004 : 0);
            takes[0] = chance(0.001, 0.006); takes[1] = chance(0.001, 0.012);
            os_unfair_lock_lock(&fn_turn.lock); fn_turn.never = 0; fn_turn.rests = 0; fn_turn.again = fmin(fn_turn.again, 1e-9); os_unfair_lock_unlock(&fn_turn.lock);
            chip_commits = i % 9 == 5 ? 0.008 : 0;      // the title's order with its own picture is with the chip that late
            run(12, i & 1 ? 0.012 : 0.020, 0.004);
        }
        chip_commits = 0;
        const int made = (chip_rest(), shown(from, &late, &held));
        IS(made > 150, "%d made ones shown", made);
        IS(held < 0.080, "the title was held up for %.1f ms", held * 1e3);             // it takes 12 and 20 for a picture
        IS(to_screen < (fl_on() ? 0.070 : 0.050), "%.1f ms from the call to the screen", to_screen * 1e3);
        done(name, from, made, late, held);
    } else IS(0, "no such test: %s", name);
    if (getenv("WINMAC_MADE_PICTURE")) for (const char *line = strtok(heard(), "\n"); line; line = strtok(NULL, "\n")) if (strncmp(line, "GPUCLOCK", 8)) puts(line);
    return bad != 0;
}
TEST
one() { LOG="$work/$1.log" "$work/check" "$@"; }
if [ -n "${WINMAC_MADE_PICTURE:-}" ]; then WINMAC_REDSTONE_NEURAL=1 one "$WINMAC_MADE_PICTURE" "$work/text"; exit; fi
names="planned hdr unplanned sixty late pace limited bound hangs clock broken changes"
if [ "${WINMAC_FG_LATE:-0}" = 1 ]; then names="$names long"; else        # who asks the window when is nothing that comes call for call
one calls "$work/without"                               # each in a shell of its own: what is set ahead of a function stays set behind it
(WINMAC_REDSTONE_NEURAL=1 one calls "$work/with")
"$work/check" same "$work/without" "$work/with"
one calls "$work/there" there                           # nobody asked for the Neural Engine, or somebody said no
"$work/check" same "$work/without" "$work/there"
(WINMAC_REDSTONE_NEURAL=0 one calls "$work/no" there)
"$work/check" same "$work/without" "$work/no"
(WINMAC_REDSTONE_CLEAN=1 one calls "$work/clean")       # the bridge's own last step looks at what is the next picture's by then
(WINMAC_REDSTONE_CLEAN=1 WINMAC_REDSTONE_NEURAL=1 one calls "$work/clean-with" there)
"$work/check" same "$work/clean" "$work/clean-with"
fi
export WINMAC_REDSTONE_NEURAL=1
wrong=0
for name in $names; do { one $name > "$work/$name.says" || : > "$work/$name.wrong"; } & done
wait
for name in $names; do cat "$work/$name.says"; [ ! -e "$work/$name.wrong" ] || wrong=1; done
[ $wrong = 0 ] && echo "made-picture: right"
