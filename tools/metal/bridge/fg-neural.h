// SPDX-License-Identifier: GPL-3.0-or-later
// AMD Redstone's pictures in between with both networks on the Neural Engine (WINMAC_REDSTONE_NEURAL=1, which HybridMac sets from the M3 on). Included by metal-bridge.sh ahead of present(). What is decided when, and
// what happens to a picture that is late, is in redstone-turn.h. Here are its hands: the orders of the graphics chip, the window, and what present() asks.
// Idea and first working version: 6e656f73, issue 73.
//
// The first act goes with the copy of the title's picture into the old queue's order for a made picture, where all of Redstone went before, behind the same waits and fences. The other two, and the
// drawing behind them, are written down at once as well, but handed over later, by a thread, to a queue that nothing else uses. No order of it waits for anything on the chip, and nothing waits for
// one of it: the thread looks, on the processor, whether what comes before is over. So they need nobody's fence and nobody's event, and one that is not wanted any more is thrown away.
//
// The title goes on with its next picture meanwhile. What it draws to again is copied: its displays, and its whole picture where the displays are taken from that. Its depth and motion are read by the
// first act alone. The two pictures it goes between are the bridge's own, and stay as they are until it is over (fn_apart).
#include "redstone-turn.h"
#include "redstone-deadline.h"

static int fn_on(void)
{
    static int on = -1;
    if (on < 0) on = redstone_neural_asked();
    return on;
}

@interface WinMacAhead : NSObject { @public
    struct rt_job job;
    struct redstone_ahead *way;
    id<MTLCommandBuffer> acts[2];                   // the second act, and the third with the drawing
    id<MTLFence> fence;                             // between the last step and the drawing. One of its own: an update that was never handed over would hold up who waits for it later
    NSArray<id<CAMetalDrawable>> *made;             // until the window hears of them. More than one only with WINMAC_FG_PICTURES
    id<CAMetalDrawable> real;
    NSArray<id<CAMetalDrawable>> *onto;             // with fg-late.h what the made ones are drawn to, until the last act is over: somebody else gets it then. nil: it is one of the window's, which wants it back whatever becomes of the acts
    double made_at[PLAN_MOST], real_at;             // when they are to show; 0: at once
    const void *before, *now;                       // the two pictures it goes between, for fn_apart
    NSMutableArray *keep;                           // and what is to be let go of when it is over
    u64 value, picture, sent[3];                    // of fn_event when the first act is done; which present it was; when each act was handed over
    fg_end ends;
    hdr_after over;                                 // with HDR: its table is read no more
    dispatch_source_t clock;
    double from[3], to[3];                          // of the acts, on the graphics chip
    _Atomic int back[3], named, scheduled, given, parts;        // back: 1 an act is over, -1 it was lost. parts: who still has to do with it
    unsigned size[5];                               // for the log: the picture, its format, and what it was made of
    float near_plane, far_plane, fov;
}
@end
@implementation WinMacAhead
@end
static struct rt fn_turn = RT_INIT;
static __strong WinMacAhead *fn_last, *fn_next;     // the last one that was sent off, submit_lock held; the one for the thread, fn_lock held
static os_unfair_lock fn_lock = OS_UNFAIR_LOCK_INIT;
static dispatch_semaphore_t fn_comes;
static id<MTLCommandQueue> fn_queue;                // these four under submit_lock
static id<MTLSharedEvent> fn_event;
static u64 fn_value;
static id<MTLTexture> fn_copies[2];
static _Atomic int fn_lost;                         // the chip lost an order of its queue: macOS may run nothing more of that one
static _Atomic u64 fn_shown;                        // when the last made picture went to the window, for the counter
static double fn_front;                             // what the first act takes of late, with the picture drawn behind it (s). Under spacing_lock
// fg-row.h
struct fg_row;
static int fr_first(id<MTLCommandBuffer> cb, struct redstone_ahead *way, const struct fg_sheet *sheet, struct fg_row *row, NSMutableArray *keep, hdr_after *over);
static hdr_after fr_draw(id<MTLCommandBuffer> cb, struct redstone_ahead *way, const struct fg_sheet *sheet, struct fg_row *row, NSMutableArray *keep);
static void fr_counts(NSArray<id<CAMetalDrawable>> *made, u64 picture, u64 sent, double from, double to);

// How long the title takes for a picture of its own (s), without what the window held it up for longer than the chip had work (rt_paced).
static double fn_pace = 1 / 30.0;

static double fn_now(void) { return now_ns() * 1e-9; }
static void fn_says(const char *line) { if (line[0]) fprintf(stderr, "winmac_metal: %s\n", line); }

// ---- The hands ---------------------------------------------------------------------------------------------------------------
static int fn_reached(void *who, int act, double until)
{
    WinMacAhead *const a = (__bridge WinMacAhead *)who;
    for (double came = 0;;) {
        // The event comes ahead of the order's report, and it may come for an order that was lost. So a lost one before this act counts as well: by now it has been reported.
        for (int i = 0; i <= act; i++) if (atomic_load(&a->back[i]) < 0) return -1;
        if (atomic_load(&a->back[act])) return 1;
        const double now = fn_now();
        if (fn_event.signaledValue >= a->value + (u64)act) {
            // Behind the last act the window shows what it drew. So that one's report is given two milliseconds, if the picture has that time: it comes at once unless the processor is very busy.
            if (!came) came = now;
            if (act < 2 || now > fmin(came + 0.002, a->job.last - 0.0003)) return 1;
            al_sleep(0.00002);
            continue;
        }
        const double left = until > 0 ? until - now : 1;
        if (left <= 0) return 0;
        // After an error it may not come at all: that is why it is not waited for in one go.
        [fn_event waitUntilSignaledValue:a->value + (u64)act timeoutMS:left > 0.004 ? 4 : left > 0.001 ? (u64)(left * 1e3) : 1];
    }
}
static int fn_calculates(void *who, int network, char *why, size_t room) { return redstone_network(((__bridge WinMacAhead *)who)->way, network, why, room); }
static void fn_part(WinMacAhead *a);
static void fn_back(WinMacAhead *a, int act, id<MTLCommandBuffer> done)
{
    const int well = done.status == MTLCommandBufferStatusCompleted;
    a->from[act] = done.GPUStartTime;
    a->to[act] = done.GPUEndTime;
    if (!well && act) {                             // the first one's are told where they always were (fg_count)
        if (error_word) atomic_fetch_add(error_word, 1);
        atomic_store(&erh_fg_anew, 1);
        atomic_store(&fn_lost, 1);
        static _Atomic int said;
        if (atomic_fetch_add(&said, 1) < 4)
            fprintf(stderr, "winmac_metal: act %d of a made picture failed: code %ld, %s%s\n", act + 1, (long)done.error.code, done.error.localizedDescription.UTF8String ?: "?", er_whole(done.error, (char[ER_TEXT]){0}));
    }
    atomic_store(&a->back[act], well ? 1 : -1);
    fn_part(a);
}
static void fn_gives(void *who, int act)
{
    WinMacAhead *const a = (__bridge WinMacAhead *)who;
    id<MTLCommandBuffer> const cb = a->acts[act - 1];
    atomic_fetch_add(&a->parts, 1);
    a->sent[act] = now_ns();
    [cb addCompletedHandler:^(id<MTLCommandBuffer> done) { WM_X86_ORDER fn_back(a, act, done); }];
    [cb commit];
}
static void fn_made(void *who, int shows)
{
    WinMacAhead *const a = (__bridge WinMacAhead *)who;
    NSArray<id<CAMetalDrawable>> *const made = a->made;
    a->made = nil;                                  // the window has it back with the last who knows it
    for (NSUInteger i = 0; i < made.count; i++) {
        id<CAMetalDrawable> const d = made[i];
        if (!shows) { if (fl_is(d)) [(WinMacLate *)(id)d leftOut]; continue; }
        if (a->made_at[i] > 0) [d presentAtTime:a->made_at[i]]; else [d present];
        if (!fl_counts(d)) atomic_store(&fn_shown, now_ns());
    }
}
// The title's own picture is named to the window when its turn has come and when its order is with the chip, whichever is later.
static void fn_names(WinMacAhead *a)
{
    if (!atomic_load(&a->named) || !atomic_load(&a->scheduled) || atomic_exchange(&a->given, 1)) return;
    id<CAMetalDrawable> const d = a->real;
    a->real = nil;
    [d presentAtTime:a->real_at];
}
static void fn_real(void *who)
{
    WinMacAhead *const a = (__bridge WinMacAhead *)who;
    atomic_store(&a->named, 1);
    fn_names(a);
}
static const struct rt_hands fn_hands = { fn_now, fn_reached, fn_calculates, fn_gives, fn_made, fn_real };

// One who had to do with it is through. The last one tells everybody how it went: the log, the plan, and what frame generation costs.
static void fn_part(WinMacAhead *a)
{
    if (atomic_fetch_sub(&a->parts, 1) > 1) return;
    const int shown = atomic_load(&a->job.is) == RT_SHOWN, seen = shown && (!a->onto || a->onto.count);          // a row may have had none to show, or only one that went ahead of this
    double act[3], all = 0;
    for (int i = 0; i < 3; i++) all += act[i] = a->to[i] > a->from[i] ? a->to[i] - a->from[i] : 0;
    // For the launcher the third act is the made picture, if it was shown, and all else is work like MetalFX's.
    if (act[1] > 0) tm_mfx(a->picture, a->sent[1], a->from[1], a->to[1]);
    if (act[2] > 0 && !seen) tm_mfx(a->picture, a->sent[2], a->from[2], a->to[2]);
    else if (act[2] > 0) fn_works(a->from[2], a->to[2]), fprintf(stderr, "GPUCLOCK g %llu %llu %llu %llu %llu 1\n", (unsigned long long)a->picture, (unsigned long long)a->sent[2], (unsigned long long)(a->from[2] * 1e9), (unsigned long long)(a->to[2] * 1e9), (unsigned long long)now_ns());
    if (shown) fr_counts(a->onto, a->picture, a->sent[2], a->from[2], a->to[2]);
    if (shown && a->onto && act[2] > 0) fl_draws(a->from[2] - a->sent[2] * 1e-9);
    if (gpu_word) atomic_fetch_add(gpu_word, (u64)((act[1] + act[2]) * 1e9));
    if (act[0] > 0 && act[0] < 0.05) {
        os_unfair_lock_lock(&spacing_lock);
        fn_front += fn_front > 0 ? 0.1 * (act[0] - fn_front) : act[0] + 0.001;      // the first time that was without a picture behind it
        os_unfair_lock_unlock(&spacing_lock);
    }
    if (a->job.ready > 0) {
        os_unfair_lock_lock(&spacing_lock);
        fg_told.costs++;
        fg_told.cost += all * 1e3;
        os_unfair_lock_unlock(&spacing_lock);
    }
    // Only one that was shown tells the plan when it was done: it takes that for the chip's own timetable. One late picture, and the next pair of the chip was planned 100 ms ahead, and the title stood.
    a->ends(a->from[0], shown ? a->job.at : 0, shown);
    static _Atomic int first;
    if (shown && !atomic_exchange(&first, 1))
        fprintf(stderr, "winmac_metal: first Redstone picture made: %ux%u format %u from %ux%u, near=%.3f far=%.1f fov=%.1f (%s, both networks on the Neural Engine), the camera fits %.0f %%\n", a->size[0], a->size[1], a->size[2],
                a->size[3], a->size[4], a->near_plane, a->far_plane, a->fov, redstone_way(), redstone_camera_share() * 100);
    char line[900];
    rt_told(&fn_turn, &a->job, a->from[0], act, fn_now(), line, sizeof line);
    fn_says(line);
    a->onto = nil;
}
static void *fn_thread(void *none)
{
    (void)none;
    pthread_setname_np("winmac-neural");
    pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
    if (!rs_deadline(3, 10)) fprintf(stderr, "winmac_metal: WINMAC_REDSTONE_NEURAL: macOS gives its thread no deadline, so more of the made pictures may be late\n");
    for (;;) {
        dispatch_semaphore_wait(fn_comes, DISPATCH_TIME_FOREVER);
        @autoreleasepool {
            os_unfair_lock_lock(&fn_lock);
            WinMacAhead *const a = fn_next;
            fn_next = nil;
            os_unfair_lock_unlock(&fn_lock);
            char line[700];
            rt_run(&fn_turn, &a->job, &fn_hands, (__bridge void *)a, line, sizeof line);
            fn_says(line);
            dispatch_source_cancel(a->clock);
            a->clock = nil;
            a->acts[0] = a->acts[1] = nil;
            redstone_let_go(a->way);
            a->way = NULL;
            if (a->over) a->over(0, 0, nil);
            fn_part(a);
        }
    }
    return NULL;
}

// ---- What present() asks, submit_lock held but for the first -----------------------------------------------------------------
// Whether a picture can be made ahead of the next one. While the last one is on its way it waits for that, but never longer than that may take: the window has nothing to draw to for it before either.
// Without a made one it asks as well: by then the window has heard of the title's picture ahead of this one.
static int fn_free(void)
{
    double until;
    while ((until = rt_until(&fn_turn)) > 0) {
        const double left = until - fn_now();
        if (left <= 0) break;
        al_sleep(fmin(left, 0.0002));
    }
    WinMacAhead *const last = fn_last;
    for (const double by = fn_now() + 0.002; last && !atomic_load(&last->named) && fn_now() < by;) al_sleep(0.00005);
    // Its clock runs on a thread as well, and with too much to do for the processor that may be late itself. The window must not hear of this picture first: so the title does it then, and gives whoever
    // was faster a moment to say so.
    if (last && !atomic_load(&last->named)) {
        rt_time_is_up(&last->job, &fn_hands, (__bridge void *)last);
        for (const double by = fn_now() + 0.02; !atomic_load(&last->named) && fn_now() < by;) al_sleep(0.00005);
    }
    char line[300];
    const int free = rt_free(&fn_turn, fn_now(), line, sizeof line);
    fn_says(line);
    return free;
}
// For the frame counter: the last one of these that was shown.
static void fn_counted(void)
{
    const u64 at = atomic_exchange(&fn_shown, 0);
    if (at) fg_shown_ts[fg_shown_head++ & 127] = at;
    for (int more = atomic_exchange(&fl_more, 0); more > 0; more--) fg_note_shown();
}
// A place for a picture that is written now. If the one on its way still reads what lies there, that goes to the spare place, and what lay in the spare one comes here.
static id<MTLTexture> fn_spare;
static u64 fn_spare_is[4];
static void fn_apart(__strong id<MTLTexture> *slot, u64 *w, u64 *h, u64 *format, u64 *usage)
{
    if (!fn_last || !*slot) return;
    const int at = atomic_load(&fn_turn.at);
    if (at == RT_FREE || at == RT_GONE) return;     // over, or it never reads anything any more
    const void *const before = fn_last->before, *const now = fn_last->now;
    if ((__bridge const void *)*slot != before && (__bridge const void *)*slot != now) return;
    id<MTLTexture> const t = fn_spare;
    fn_spare = *slot;
    *slot = t;
    u64 *const is[4] = { w, h, format, usage };
    for (int i = 0; i < 4; i++) { const u64 x = fn_spare_is[i]; fn_spare_is[i] = *is[i]; *is[i] = x; }
    if (t && ((__bridge const void *)t == before || (__bridge const void *)t == now)) { unresident_later(t, fn_last->keep); *slot = nil; }        // that one as well: a new one is made
}
// A texture like this one, for a copy of it. Only orders that name it use it, so it needs no list of memory.
static id<MTLTexture> fn_like(int which, id<MTLTexture> of)
{
    id<MTLTexture> const have = fn_copies[which];
    const MTLTextureSwizzleChannels s = of.swizzle;
    if (have) {
        const MTLTextureSwizzleChannels h = have.swizzle;
        if (have.width == of.width && have.height == of.height && have.pixelFormat == of.pixelFormat && h.red == s.red && h.green == s.green && h.blue == s.blue && h.alpha == s.alpha) return have;
    }
    MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:of.pixelFormat width:of.width height:of.height mipmapped:NO];
    d.storageMode = MTLStorageModePrivate;
    d.hazardTrackingMode = MTLHazardTrackingModeUntracked;
    d.usage = MTLTextureUsageShaderRead;
    d.swizzle = s;
    return fn_copies[which] = [device newTextureWithDescriptor:d];
}
// Whether this picture goes over the Neural Engine: it is there for this size, there is time for it, it was not late too often, and all that this needs is at hand.
static int fn_takes(id<MTLTexture> displays, id<MTLTexture> whole)
{
    if (!fn_on()) return 0;
    static int own;
    if (rs_own()) {                                 // that last step looks at the title's depth and motion, which are the next picture's by then
        if (!own++) fprintf(stderr, "winmac_metal: WINMAC_REDSTONE_NEURAL: not with WINMAC_REDSTONE_CLEAN=1\n");
        return 0;
    }
    char line[300];
    line[0] = 0;
    os_unfair_lock_lock(&spacing_lock);
    const double took = fmax(fn_pace, fg_plan.limit);           // a title that waits for its own limit has that time as well, whoever holds it up meanwhile
    os_unfair_lock_unlock(&spacing_lock);
    fn_turn.late = fl_on();
    const int takes = redstone_neural() && rt_takes(&fn_turn, fn_now(), fn_on() == 2 ? 0 : redstone_neural_takes(), took, line, sizeof line);
    fn_says(line);
    if (!takes) return 0;
    if (atomic_exchange(&fn_lost, 0)) fn_queue = nil;
    if (!fn_queue) { fn_queue = [device newCommandQueueWithMaxCommandBufferCount:16]; fn_queue.label = @"winmac.neural"; }
    if (!fn_event) fn_event = [device newSharedEvent];
    static int thread;
    if (!thread) {
        pthread_t th;
        fn_comes = dispatch_semaphore_create(0);
        thread = fn_comes && !pthread_create(&th, NULL, fn_thread, NULL) ? 1 : -1;
        if (thread > 0) pthread_detach(th);
        else fprintf(stderr, "winmac_metal: WINMAC_REDSTONE_NEURAL: off, its thread cannot be made\n");
    }
    return thread > 0 && fn_queue && fn_event && (!displays || fn_like(0, displays)) && (!whole || fn_like(1, whole));
}
// The three acts of a picture, the first of them into `cb`. As rs_make: 1 and `*to` has it, 0 it begins a history, -1 it was refused.
static int fn_begin(id<MTLCommandBuffer> cb, id<MTLTexture> now, id<MTLTexture> before, int fresh, WinMacAhead *__strong *to)
{
    const struct redstone_picture r = rs_picture(now, before, fresh);
    char why[256] = "";
    WinMacAhead *a = [WinMacAhead new];
    int made = redstone_ahead(cb, &r, &a->way, why, sizeof why);
    if (made >= 0) rs_depth_used = rs_depth_no[rs_turn];
    if (made > 0) {
        for (int i = 0; i < 2; i++) a->acts[i] = [fn_queue commandBuffer];
        a->fence = [device newFence];
        if (a->acts[1] && a->fence && redstone_act(a->way, 1, a->acts[0], nil, why, sizeof why) && redstone_act(a->way, 2, a->acts[1], a->fence, why, sizeof why)) {
            a->before = (__bridge const void *)before;
            a->now = (__bridge const void *)now;
            a->keep = [NSMutableArray new];
            const unsigned size[5] = { (unsigned)now.width, (unsigned)now.height, (unsigned)now.pixelFormat, (unsigned)r.depth.width, (unsigned)r.depth.height };
            memcpy(a->size, size, sizeof size);
            a->near_plane = fg_snap_near; a->far_plane = fg_snap_far; a->fov = fg_snap_fov;
            *to = a;
            return 1;
        }
        redstone_let_go(a->way);
        a->way = NULL;
        made = -1;
    }
    if (made < 0) fg_idle(13, why);
    return made;
}
// MetalFX's scaler and its two textures belong to one queue, and the title's own picture has those. So the ones for this queue change places with them for as long as they are asked for.
static void fn_scaler(void)
{
    static struct { __strong id<MTLFXSpatialScaler> scaler; __strong id<MTLTexture> in, out; NSUInteger size[4]; MTLPixelFormat format[2]; } s;
    id<MTLFXSpatialScaler> const scaler = fx_scaler; fx_scaler = s.scaler; s.scaler = scaler;
    id<MTLTexture> const in = fx_in, out = fx_out;
    fx_in = s.in; fx_out = s.out; s.in = in; s.out = out;
    NSUInteger *const size[4] = { &fx_iw, &fx_ih, &fx_ow, &fx_oh };
    for (int i = 0; i < 4; i++) { const NSUInteger x = *size[i]; *size[i] = s.size[i]; s.size[i] = x; }
    MTLPixelFormat *const format[2] = { &fx_ifmt, &fx_ofmt };
    for (int i = 0; i < 2; i++) { const MTLPixelFormat x = *format[i]; *format[i] = s.format[i]; s.format[i] = x; }
}
// Draws it behind the third act, from copies that go with the first one into `cb`. `row`: more than one of them, NULL: the one in the middle.
static void fn_draw(WinMacAhead *a, id<MTLCommandBuffer> cb, struct fg_sheet s, struct fg_row *row, int quick, NSMutableArray *keep)
{
    s.marks = fg_marks(cb, &s);                     // they look at the motion, and next time at this one's: with the first act, while all of that is there
    hdr_after over = nil;
    if (quick && fr_first(cb, a->way, &s, row, keep, &over) && over) [cb addCompletedHandler:^(id<MTLCommandBuffer> done) { WM_X86_ORDER (void)done; over(0, 0, nil); }];
    if (!s.how.displays) s.whole = nil;             // then nothing is taken from it
    if (s.displays || s.whole) {
        id<MTLBlitCommandEncoder> b = [cb blitCommandEncoder];
        [b waitForFence:fence];
        __unsafe_unretained id<MTLTexture> *const of[2] = { &s.displays, &s.whole };
        for (int i = 0; i < 2; i++) {
            id<MTLTexture> const t = *of[i];
            if (!t) continue;
            [b copyFromTexture:t sourceSlice:0 sourceLevel:0 sourceOrigin:MTLOriginMake(0, 0, 0) sourceSize:MTLSizeMake(t.width, t.height, 1) toTexture:fn_copies[i] destinationSlice:0 destinationLevel:0
             destinationOrigin:MTLOriginMake(0, 0, 0)];
            *of[i] = fn_copies[i];
        }
        [b updateFence:fence];
        [b endEncoding];
    }
    s.fence = a->fence;
    fn_scaler();
    a->over = row ? fr_draw(a->acts[1], a->way, &s, row, keep) : fg_draw(a->acts[1], &s, keep);
    fn_scaler();
}
// When the last picture is to show that had a time of its own (s, 0: none). The title's own had to wait for the made one ahead of it, and what comes behind it may not have to.
static double fn_shows;
static int fn_ever;                                 // a picture went this way
// So this is when that is to show: at the time it wants (0: at once), but not ahead of the one before it: then `gap` behind that. Until a picture went this way it is what it wants: the switch alone
// changes nothing.
static double fn_after(double at, double gap)
{
    if (!fn_on()) return at;
    if (fn_ever && at < fn_shows + (at > 0 ? 0.002 : 0) && fn_now() < fn_shows) at = fn_shows + gap;
    return fn_shows = at;
}
// One of the title's without a made one ahead of it, as when the Neural Engine is still at the one before. Where the window holds nobody up those around it wait for theirs: at once it would show long before
// its time, and the next one long after it. So it goes a little sooner than a picture of the title's behind the one before, and nobody waits who has nothing ahead of him.
static double fn_alone(double gap)
{
    if (!fl_on() || !fn_ever || fn_shows < fn_now()) return fn_after(0, gap);
    return fn_shows += 0.85 * fn_pace;
}
// Every order the chip is done with, the title's and the bridge's own (tm_zeit, tm_mfx): from when to when it was at it.
static struct rt_work fn_work = { .lock = OS_UNFAIR_LOCK_INIT };
static void fn_works(double from, double to) { if (fn_on()) rt_works(&fn_work, from, to); }
// With every picture, whoever makes one ahead of it, once the window gave its own
static void fn_paced(u64 called, u64 held)
{
    static struct rt_pace own = { .takes = 1 / 30.0 };
    fn_pace = rt_paced(&fn_turn, &own, called * 1e-9, held * 1e-9, rt_worked(&fn_work));
}
// WINMAC_FG_QUICK=1: the first of several made pictures does without the networks (rb_first) and shows while they run. It goes by the title's own motion, which knows no shadow and no light: beside a car at speed the
// edge of its shadow is there twice, or full of crumbs. So by itself it waits for the networks like the others and comes out of the picture they made.
static int fn_quick(void)
{
    static int quick = -1;
    if (quick < 0) { const char *e = getenv("WINMAC_FG_QUICK"); quick = e && !strcmp(e, "1"); }
    return quick;
}
// fg_plan_pair for a picture that goes this way. What it knows is until when a picture is done; and one that is later than that is still in time until the title's own is due.
static int fn_plan(FGPair *pair, u64 frame, u64 called, u64 held, int fresh)
{
    os_unfair_lock_lock(&spacing_lock);
    // The title's own shows half a picture later. With more than one made picture it is the next of those, and the first is planned to be done a little ahead of its time.
    const int row = pair->many > 1;
    const double half = fn_pace / (row ? pair->many + 1 : 2), room = fmax(0, half - fg_plan.least) + (row ? 0.5 * PLAN_OWN : 0);
    os_unfair_lock_unlock(&spacing_lock);
    const double most = fl_on() ? 0.9 * fn_pace : half;                                 // of the time behind the first act. Where the window holds nobody up it is only to be over before the next one
    const struct fg_elsewhere by = { rt_behind(&fn_turn, room, most), rt_done(&fn_turn, called * 1e-9, fn_now(), room, most), rt_front(&fn_turn), fn_pace, row && fn_quick() ? fn_front : 0 };
    return fg_plan_pair(pair, frame, called, held, 0, fresh, &by);
}
// From here on the pictures come to the window in another way (fg-late.h): what is known of the times, and of late ones, is that of the one before.
static void fn_anew(void)
{
    os_unfair_lock_lock(&fn_turn.lock);
    fn_turn.fronts = fn_turn.behinds = fn_turn.seen = 0;
    fn_turn.looks = 0;
    fn_turn.row = 0;
    fn_turn.rests = fn_turn.again = 0;
    fn_turn.tight = 0;                              // there may be time for it this way where there was none the other
    fn_turn.stay = fn_turn.stays = fn_turn.back = 0;
    os_unfair_lock_unlock(&fn_turn.lock);
}
// The chip makes this one, and `cb` is its order. What the plan knows of the chip's pace is that of pictures it did not make.
static int fn_went;
static void fn_left(id<MTLCommandBuffer> cb, u64 called)
{
    if (!fn_on()) return;
    if (redstone_neural() && !rs_own()) {           // where the Neural Engine can still have a turn. Elsewhere the order is what it was without all this
        const double asked = called * 1e-9, given = fn_now();
        [cb addCompletedHandler:^(id<MTLCommandBuffer> done) { WM_X86_ORDER
            if (done.status == MTLCommandBufferStatusCompleted && done.GPUStartTime > 0) rt_chip(&fn_turn, asked, given, done.GPUStartTime);
        }];
    }
    if (!fn_went) return;
    fn_went = 0;
    os_unfair_lock_lock(&spacing_lock);
    fg_plan.chip = fg_plan.need = 0;
    fg_plan.chip_n = 0;
    os_unfair_lock_unlock(&spacing_lock);
}
static double fr_times(const FGPair *pair, NSArray<id<CAMetalDrawable>> *made, double *made_at, double *real_at);       // fg-row.h
// When they are to show, a->made too. `gap`: the least between them where there is no plan.
static void fn_times(WinMacAhead *a, u64 called, const FGPair *pair, double gap)
{
    const double now = fn_now();
    fn_ever = 1;
    a->job.asked = called * 1e-9;
    a->job.given = now;
    if (pair->planned && pair->row) {
        // The picture is worth while for as long as the last of its made ones is.
        const double last = fr_times(pair, a->made, a->made_at, &a->real_at);
        a->job.last = fmin(last, a->real_at - 0.001);
        a->job.unseen = !pair->n;
    } else if (pair->planned) {
        os_unfair_lock_lock(&spacing_lock);
        const double least = fg_plan.least, way = fg_plan.way;
        os_unfair_lock_unlock(&spacing_lock);
        a->made_at[0] = fn_after(plan_ask(pair, pair->made), 0.7 * least);
        a->real_at = fmax(plan_ask(pair, pair->real), a->made_at[0] + 0.7 * least);
        a->job.last = fmin(pair->real - pair->shift - least - way, a->real_at - 0.001);         // from done to the screen, and a picture of the screen's for itself
    } else {
        // Nobody knows the screen, or there is nothing to choose: the made one at once, the title's own when it is surely there and a little later. Where the window holds nobody up that is half a picture.
        if (fl_on()) {
            // And there nothing brings them back to their time by itself: with each half a picture behind the one before, all that one long picture of the title's cost would stay for good, and the next one's come on
            // top (85 ms from the call to the screen instead of 60, with 28 a second on a screen of 60). So after such a one they follow each other a little faster than the title makes them.
            gap = fmax(gap, 0.5 * fn_pace);
            const double done = pair->guess_chip > 0 ? pair->guess_chip : rt_done(&fn_turn, a->job.asked, now, 0, 0.9 * fn_pace);
            const double before = fn_ever && fn_shows > now - 0.1 ? fn_shows : 0;
            a->real_at = fmax(done + gap, before > 0 ? before + 1.7 * gap : 0);
            const double middle = before > 0 ? 0.5 * (before + a->real_at) : 0;
            a->made_at[0] = done < middle ? middle : 0;
        } else {
            a->made_at[0] = fn_after(0, gap);
            a->real_at = fmax(rt_done(&fn_turn, a->job.asked, now, 0, fmax(0.004, fn_pace - 2 * gap)), a->made_at[0]) + gap;
        }
        a->job.last = a->real_at - 0.5 * gap;
    }
    fn_shows = a->real_at;
}
// Right before the first act's commit.
static void fn_first(WinMacAhead *a, id<MTLCommandBuffer> cb)
{
    a->value = fn_value + 1;
    fn_value += 3;
    a->picture = atomic_load_explicit(&tm_bild, memory_order_relaxed);
    atomic_store(&a->parts, 2);                     // this act, and the thread
    [cb encodeSignalEvent:fn_event value:a->value];
    for (int i = 0; i < 2; i++) [a->acts[i] encodeSignalEvent:fn_event value:a->value + 1 + (u64)i];
    [cb addCompletedHandler:^(id<MTLCommandBuffer> done) { WM_X86_ORDER fn_back(a, 0, done); }];
}
// Right before the commit of the title's own picture: from here on it goes by itself.
static void fn_goes(WinMacAhead *a, id<MTLCommandBuffer> commands, id<CAMetalDrawable> real)
{
    a->real = real;
    [commands addScheduledHandler:^(id<MTLCommandBuffer> c) { WM_X86_ORDER (void)c; atomic_store(&a->scheduled, 1); fn_names(a); }];
    fn_last = a;
    fn_went = 1;
    rt_begins(&fn_turn, &a->job);
    os_unfair_lock_lock(&fn_lock);
    fn_next = a;
    os_unfair_lock_unlock(&fn_lock);
    // A clock that nothing of this can hold up.
    dispatch_source_t const clock = a->clock = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, DISPATCH_TIMER_STRICT, dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0));
    dispatch_source_set_event_handler(clock, ^{ WM_X86_ORDER rt_time_is_up(&a->job, &fn_hands, (__bridge void *)a); });
    dispatch_source_set_timer(clock, dispatch_time(DISPATCH_TIME_NOW, (int64_t)fmax(0, (a->job.last - fn_now()) * 1e9)), DISPATCH_TIME_FOREVER, 0);
    dispatch_resume(clock);
    dispatch_semaphore_signal(fn_comes);
}
