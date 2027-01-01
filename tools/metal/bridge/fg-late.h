// SPDX-License-Identifier: GPL-3.0-or-later
// The window is asked for a picture only when there is something to show in it (WINMAC_FG_LATE=1; off unless set, and only while AMD Redstone makes pictures in between).
//
// A window has three pictures to go round. One is on the screen, and both of a pair, the made one and the title's own, are taken from the other two when the title presents, long before either is drawn. So
// the next pair gets something to draw to only when the title's picture ahead of it shows, and all that it takes to make a picture in between has to fit into the time from there until half a picture later:
// 9 ms at 30 a second (redstone-spare.h). At 3840x2160 Redstone's networks take 20 on the Neural Engine. And for more than one made picture in between there is no room at all.
//
// With this both are drawn to textures of the bridge's own, as large as the window's pictures and in their format. A thread of its own waits until one is drawn, asks the window then, copies it and names the
// time at which it is to show. It does so in the order in which they were named, so nothing overtakes. Whoever asked for a picture of the window gets a WinMacLate in its place. It answers to all that
// one of the window's is asked here: it has a texture, is told when to show, and tells when it did. So the plan (fg-pacing.h), the way over the Neural Engine (fg-neural.h) and the counters stay as they are.
//
// One thing the window did beside that has to be done here: by keeping its pictures back it held up a title that keeps the graphics chip busy all the time. Without that such a title runs ahead of the screen
// for as long as there are textures, and what the player does shows twice as late (150 ms after the call instead of 65: tools/macos/tests/late-picture.sh). See fl_lets.
//
// It costs one copy for each picture that shows, and memory for as many as are drawn and not copied yet: 33 MB each at 3840x2160 (66 with HDR), so 199 MB for the six of one made picture ahead of each real one.
// With more of them (WINMAC_FG_PICTURES) there are eight and ten: 265 and 332 MB (531 and 664 with HDR; all worked out).
//
// With more than one made picture ahead of a real one there may be no time to spare on the screen: one that is late pushes all behind it. So each of those is named with the time until which it is worth while,
// and one that is not with the window by then is left out. The title's own never is.
#pragma once
#include "redstone-deadline.h"

enum { FL_PAIRS = 6, FL_MOST = 2 * (PLAN_MOST + 1) + 2 };          // so many textures: two pairs, and one that is being copied. And with more than one made picture ahead of each real one, at the most
@interface WinMacLate : NSObject { @public
    id<MTLTexture> picture;                         // what it is drawn to
    int place;                                      // which of the textures that is, -1: it is copied, and somebody else's by now
    double at, after, shown;                        // when it is to show (0: at once), or for how long the one before it does at the least; and when it did (0: never)
    double last;                                    // until when the window has to have it, or it is left out. 0: it never is
    double finished;                                // when the chip was through with the order that draws it
    int made;                                       // it is a made one, for the log
    double got;                                     // when the window had something to copy it to (0: it has not been asked)
    NSMutableArray *told;                           // who wants to hear when it showed
    _Atomic int drawn;                              // 1: the order that draws it is over, -1: that was lost
    _Atomic int over;                               // the window has it, or never will
}
- (instancetype)initAt:(int)where;
- (void)isDrawn:(int)how;
- (void)leftOut;
@end

static pthread_mutex_t fl_lock = PTHREAD_MUTEX_INITIALIZER;        // these, and `drawn` where somebody waits for it
static pthread_cond_t fl_news = PTHREAD_COND_INITIALIZER;
static NSMutableArray<WinMacLate *> *fl_due;        // named and not copied yet, in that order
static int fl_open;                                 // so many were given out that are not over
static unsigned fl_handed, fl_through;              // pairs whose first order went to the chip, and how many of those it is through with
static double fl_began, fl_pace;                    // when it began with the last of them, and how far apart these are
static int fl_new;                                  // a pair begins, and none of its orders is with the chip. Of the thread in present()
#define FL_SHARE 0.7                                // of that time the title is held from when the chip began with the pair before. The window did so for 0.7 to 0.9 of it (worked out), and now and then for too long
#define FL_HOLD 0.040                               // s of it at the most
static struct { __strong id<MTLTexture> of; int used; } fl_places[FL_MOST];
static dispatch_semaphore_t fl_free;                // counts the places
static int fl_taken;                                // so many are used. Under fl_lock
static _Atomic int fl_more;                         // so many made ones of those that may be left out have come to the window since the counter looked
static id<MTLCommandQueue> fl_queue;
static _Atomic int fl_ever;                         // a picture went this way
static int fl_ahead;                                // the thread asks the window for the next picture as soon as it is done with one, for the title waits for that (fl_lets). Under fl_lock
static int fl_going;                                // the usual way is on again: whose place comes free now gives its texture back. Under fl_lock
static struct { double since, copies, waits, longest, ways, farthest; int n, lost, passed; } fl_told;       // for the log, under fl_lock
// And where the time goes, s, for the title's own and for the made ones: `told`: from when the chip was through with the drawing until the thread asked the window; `window`: until that gave a picture; `chip`: until the chip
// began with the copy; `copy`: the copy. `late`: how many copies waited 5 ms or more for the chip. And how long the drawing of a made one waited for the chip, from when it was handed over.
static struct { int n, late; double told, told_most, window, window_most, chip, chip_most, copy; } fl_kinds[2];       // these under fl_lock
static struct { int n; double waited, most; } fl_drew;
static void fl_adds(double *all, double *most, double more) { more = fmax(0, more); *all += more; *most = fmax(*most, more); }
static void fl_draws(double waited)
{
    pthread_mutex_lock(&fl_lock);
    fl_drew.n++;
    fl_adds(&fl_drew.waited, &fl_drew.most, waited);
    pthread_mutex_unlock(&fl_lock);
}

@implementation WinMacLate
- (instancetype)init { if ((self = [super init])) { place = -1; over = 1; } return self; }
- (instancetype)initAt:(int)where
{
    if ((self = [super init])) {
        place = where;
        pthread_mutex_lock(&fl_lock);
        fl_open++;
        pthread_mutex_unlock(&fl_lock);
    }
    return self;
}
// The first to say so is right: an order that comes back later is that of one that was left out.
- (void)isDrawn:(int)how
{
    pthread_mutex_lock(&fl_lock);
    if (!atomic_load(&drawn)) atomic_store(&drawn, how);
    pthread_cond_broadcast(&fl_news);
    pthread_mutex_unlock(&fl_lock);
}
- (void)isOver
{
    if (atomic_exchange(&over, 1)) return;
    [self isDrawn:-1];
    pthread_mutex_lock(&fl_lock);
    fl_open--;
    pthread_cond_broadcast(&fl_news);
    pthread_mutex_unlock(&fl_lock);
}
- (id<MTLTexture>)texture { return picture; }
- (CFTimeInterval)presentedTime { return shown; }
- (void)addPresentedHandler:(void (^)(id<MTLDrawable>))h { if (!told) told = [NSMutableArray new]; [told addObject:[h copy]]; }
- (void)presentAtTime:(CFTimeInterval)t
{
    at = t;
    pthread_mutex_lock(&fl_lock);
    [fl_due addObject:self];
    pthread_cond_broadcast(&fl_news);
    pthread_mutex_unlock(&fl_lock);
}
- (void)present { [self presentAtTime:0]; }
- (void)presentAfterMinimumDuration:(CFTimeInterval)t { after = t; [self presentAtTime:0]; }
// The place is somebody else's from here on.
- (void)leaves
{
    pthread_mutex_lock(&fl_lock);
    const int was = place;
    place = -1;
    if (was >= 0) { fl_places[was].used = 0; fl_taken--; }
    if (was >= 0 && fg_pictures() > 2) pthread_cond_broadcast(&fl_news);        // fl_next may wait for it
    if (was >= 0 && fl_going) fl_places[was].of = nil;
    pthread_mutex_unlock(&fl_lock);
    if (was >= 0) dispatch_semaphore_signal(fl_free);
}
// It is not to show after all: who wanted to hear when it did hears that, as from one of the window's. What it is drawn to stays taken for as long as somebody has it: the order that draws it may be on its way.
- (void)leftOut
{
    [self isOver];
    NSArray *const all = told;
    told = nil;
    if (!all.count) return;
    WinMacLate *const none = [WinMacLate new];      // in its place: this one may be going
    for (void (^h)(id<MTLDrawable>) in all) h((id)none);
}
- (void)dealloc { [self leaves]; [self leftOut]; }
@end

static int fl_is(id d) { return d && [d isKindOfClass:WinMacLate.class]; }
static double fl_got(id d) { return fl_is(d) ? ((WinMacLate *)d)->got : 0; }
static int fl_counts(id d) { return fl_is(d) && ((WinMacLate *)d)->last > 0; }        // the counter hears of it here (fl_more), for it may be left out yet
static int fl_in_time(id d, double done) { return !fl_counts(d) || done <= ((WinMacLate *)d)->last; }
// `cb` is the first order of this pair, if none was before it. Before its commit.
static void fl_first(id<MTLCommandBuffer> cb)
{
    if (!fl_new) return;
    fl_new = 0;
    fl_handed++;
    [cb addCompletedHandler:^(id<MTLCommandBuffer> done) { WM_X86_ORDER
        const double from = done.GPUStartTime;
        pthread_mutex_lock(&fl_lock);
        fl_through++;
        const double at = from > 0 ? from : now_ns() * 1e-9, every = at - fl_began;
        // A faster scene counts soon: until then the title is held for longer than the chip has work.
        if (fl_began > 0 && every > 0 && every < 0.5) fl_pace = fl_pace > 0 ? fl_pace + (every < fl_pace ? 0.6 : 0.2) * (fmin(every, 2 * fl_pace) - fl_pace) : every;
        fl_began = at;
        pthread_cond_broadcast(&fl_news);
        pthread_mutex_unlock(&fl_lock);
    }];
}
// `cb` is the order that draws it. Before its commit. It does not keep it: an order over the Neural Engine may never be committed (WinMacAhead keeps that one until its last act is over).
static void fl_drawn_by(id<CAMetalDrawable> d, id<MTLCommandBuffer> cb)
{
    if (!fl_is(d)) return;
    fl_first(cb);
    __weak WinMacLate *const drawn = (id)d;
    [cb addCompletedHandler:^(id<MTLCommandBuffer> done) { WM_X86_ORDER
        WinMacLate *const l = drawn;
        if (l) l->finished = done.GPUEndTime;
        [l isDrawn:done.status == MTLCommandBufferStatusCompleted ? 1 : -1];
    }];
}
// What `cb` draws is to show at `time`, or without one when the picture before it has shown for `gap` (0: at once). Whichever of the two it is. Before its commit.
static void fl_show(id<MTLCommandBuffer> cb, id<CAMetalDrawable> d, double time, double gap)
{
    if (fl_is(d)) { WinMacLate *const l = (id)d; if (time > 0 || !(gap > 0)) [l presentAtTime:time]; else [l presentAfterMinimumDuration:gap]; }
    else if (time > 0) [cb presentDrawable:d atTime:time];
    else if (gap > 0) [cb presentDrawable:d afterMinimumDuration:gap];
    else [cb presentDrawable:d];
}

// The copy: texel by texel, for whatever format the window has. Light of HDR and codes of any other go through as they are.
static id<MTLRenderPipelineState> fl_program(MTLPixelFormat format)
{
    static NSMutableDictionary *all;
    if (!all) all = [NSMutableDictionary new];
    id<MTLRenderPipelineState> p = all[@(format)];
    if (p) return p;
    NSError *e = nil;
    id<MTLLibrary> const library = [device newLibraryWithSource:PRESENT_SOURCE options:nil error:&e];
    if (!library) return nil;
    MTLRenderPipelineDescriptor *d = [MTLRenderPipelineDescriptor new];
    d.vertexFunction = [library newFunctionWithName:@"present_vertex"];
    d.fragmentFunction = [library newFunctionWithName:@"present_fragment"];
    d.colorAttachments[0].pixelFormat = format;
    p = [device newRenderPipelineStateWithDescriptor:d error:&e];
    if (p) all[@(format)] = p;
    return p;
}
static void fl_tells(WinMacLate *l, double time)
{
    l->shown = time;
    NSArray *const all = l->told;
    l->told = nil;
    for (void (^h)(id<MTLDrawable>) in all) h((id)l);
}
// It came too late: the one behind it would have to wait for it.
static int fl_passes(WinMacLate *l)
{
    if (!(l->last > 0) || now_ns() * 1e-9 <= l->last) return 0;
    pthread_mutex_lock(&fl_lock);
    fl_told.passed++;
    pthread_mutex_unlock(&fl_lock);
    [l leftOut];
    return 1;
}
static __strong id<CAMetalDrawable> fl_kept;        // what the window gave for one that was too late by then: the next one gets it. Of the thread
static double fl_named;                             // the time the last one was named for. Of the thread
// Asks the window, copies and names it. On the thread.
static void fl_copies(WinMacLate *l)
{
    if (fl_passes(l)) return;
    const double asked = now_ns() * 1e-9;
    id<CAMetalDrawable> const d = fl_kept ?: [layer nextDrawable];
    fl_kept = nil;
    if (d && fl_passes(l)) { fl_kept = d; return; }
    const double got = l->got = now_ns() * 1e-9;
    id<MTLRenderPipelineState> const program = d ? fl_program(d.texture.pixelFormat) : nil;
    id<MTLCommandBuffer> const cb = program ? [fl_queue commandBuffer] : nil;
    if (!cb) return;                                // it is let go of, and says itself that it was not shown
    MTLRenderPassDescriptor *const pass = [MTLRenderPassDescriptor renderPassDescriptor];
    pass.colorAttachments[0].texture = d.texture;
    pass.colorAttachments[0].loadAction = MTLLoadActionDontCare;
    pass.colorAttachments[0].storeAction = MTLStoreActionStore;
    id<MTLRenderCommandEncoder> const e = [cb renderCommandEncoderWithDescriptor:pass];
    [e setRenderPipelineState:program];
    [e setFragmentTexture:l->picture atIndex:0];
    [e drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    [e endEncoding];
    const u64 picture = atomic_load_explicit(&tm_bild, memory_order_relaxed), given = now_ns();
    [d addPresentedHandler:^(id<MTLDrawable> x) { WM_X86_ORDER fl_tells(l, x.presentedTime); }];
    [cb addCompletedHandler:^(id<MTLCommandBuffer> done) { WM_X86_ORDER
        const int well = done.status == MTLCommandBufferStatusCompleted;
        const double from = done.GPUStartTime, to = done.GPUEndTime;
        [l leaves];
        if (well) tm_mfx(picture, given, from, to);
        else {
            if (error_word) atomic_fetch_add(error_word, 1);
            static _Atomic int said;
            if (atomic_fetch_add(&said, 1) < 4) fprintf(stderr, "winmac_metal: the copy of a picture for the window failed: code %ld, %s%s\n", (long)done.error.code, done.error.localizedDescription.UTF8String ?: "?", er_whole(done.error, (char[ER_TEXT]){0}));
        }
        pthread_mutex_lock(&fl_lock);
        fl_told.n++;
        fl_told.lost += !well;
        fl_told.copies += well && to > from ? to - from : 0;
        fl_told.waits += got - asked;
        fl_told.longest = fmax(fl_told.longest, got - asked);
        fl_told.ways += well ? to - got : 0;
        fl_told.farthest = fmax(fl_told.farthest, well ? to - got : 0);
        if (well && to > from && l->finished > 0) {
            typeof(*fl_kinds) *const kind = &fl_kinds[l->made != 0];
            kind->n++;
            kind->late += from - given * 1e-9 >= 0.005;
            fl_adds(&kind->told, &kind->told_most, asked - l->finished);
            fl_adds(&kind->window, &kind->window_most, got - asked);
            fl_adds(&kind->chip, &kind->chip_most, from - given * 1e-9);
            kind->copy += to - from;
        }
        const double now = now_ns() * 1e-9;
        if (!fl_told.since) fl_told.since = now;
        const int say = now - fl_told.since >= 5;
        typeof(fl_told) t = fl_told;
        typeof(*fl_kinds) r = fl_kinds[0], m = fl_kinds[1];
        const typeof(fl_drew) drew = fl_drew;
        if (say) { memset(&fl_told, 0, sizeof fl_told); fl_told.since = now; memset(fl_kinds, 0, sizeof fl_kinds); memset(&fl_drew, 0, sizeof fl_drew); }
        pthread_mutex_unlock(&fl_lock);
        char passed[64] = "";
        if (t.passed) snprintf(passed, sizeof passed, "; %d made ones came too late and were left out", t.passed);
        if (say) fprintf(stderr, "winmac_metal: the window was asked late for %d pictures (%.0f s), %d lost; it gave one after %.1f ms, %.1f at most, and the copy was there %.2f ms later, %.1f at most (the copy itself %.2f)%s\n",
                         t.n, now - t.since, t.lost, t.waits * 1e3 / t.n, t.longest * 1e3, t.ways * 1e3 / t.n, t.farthest * 1e3, t.copies * 1e3 / t.n, passed);
        const double of = 1e3 / MAX(1, r.n), om = 1e3 / MAX(1, m.n);
        if (say) fprintf(stderr, "winmac_metal: copies in parts (5 s): %d real ones: told %.1f (%.1f at most), window %.1f (%.1f), chip %.1f (%.1f), copy %.2f, late %d; %d made ones: told %.1f (%.1f at most), window %.1f (%.1f), chip %.1f (%.1f), copy %.2f, late %d; drawing a made one waited %.1f (%.1f)\n",
                         r.n, r.told * of, r.told_most * 1e3, r.window * of, r.window_most * 1e3, r.chip * of, r.chip_most * 1e3, r.copy * of, r.late,
                         m.n, m.told * om, m.told_most * 1e3, m.window * om, m.window_most * 1e3, m.chip * om, m.chip_most * 1e3, m.copy * om, m.late, drew.waited * 1e3 / MAX(1, drew.n), drew.most * 1e3);
    }];
    [cb commit];
    // What presentDrawable: does when the order is scheduled, but on this thread: so the window hears of them one after the other whatever threads macOS has for that, and nobody can come ahead of this one afterwards (fl_drain).
    [cb waitUntilScheduled];
    // And none for a time ahead of the one before it: that would be seen the wrong way round. Where a plan begins behind pictures that had none it can come to that. The way over the Neural Engine sees to it (fn_after).
    double at = l->at;
    if (!(l->after > 0) && got < fl_named && at < fl_named + 0.002) at = fl_named + 0.002;
    fl_named = at;
    if (at > 0) [d presentAtTime:at];
    else if (l->after > 0) [d presentAfterMinimumDuration:l->after];
    else [d present];
    if (l->last > 0) atomic_fetch_add(&fl_more, 1);
}
static void *fl_thread(void *none)
{
    (void)none;
    pthread_setname_np("winmac-window");
    pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
    if (!rs_deadline(1, 4)) fprintf(stderr, "winmac_metal: WINMAC_FG_LATE: macOS gives its thread no deadline, so pictures may show late\n");
    for (;;) @autoreleasepool {
        pthread_mutex_lock(&fl_lock);
        WinMacLate *l;
        for (int in_vain = 0; !(l = fl_due.firstObject) || !atomic_load(&l->drawn);) {
            if (!fl_due.count && (!fl_ahead || in_vain)) fl_kept = nil;            // nobody is there to get it, or nobody came: so the window has it back
            if (fl_kept) in_vain = pthread_cond_timedwait_relative_np(&fl_news, &fl_lock, &(struct timespec){ .tv_nsec = 200000000 }) != 0;
            else pthread_cond_wait(&fl_news, &fl_lock);
        }
        [fl_due removeObjectAtIndex:0];
        pthread_mutex_unlock(&fl_lock);
        if (atomic_load(&l->drawn) > 0) fl_copies(l);
        pthread_mutex_lock(&fl_lock);
        const int ahead = fl_ahead && !fl_due.count;
        pthread_mutex_unlock(&fl_lock);
        if (ahead && !fl_kept) fl_kept = [layer nextDrawable];
        [l isOver];
    }
    return NULL;
}
// Ahead of a pair, on the title's thread: until the chip has begun with the pair before and FL_SHARE of the time from one to the next has passed. It is at the title's work for this pair by then, and there is
// enough of that left for the title to be back with the next. After a second it goes on whatever is the matter, as with the window. Returns the ns it took.
// `bare`: it fills the screen by itself (plan_bare). Then all of its pictures have to be with the window first, and that has to have another one: what the title waited for before there were textures of our own.
static u64 fl_lets(int bare)
{
    const u64 began = now_ns(), until = began + NSEC_PER_SEC;
    pthread_mutex_lock(&fl_lock);
    fl_ahead = bare;
    for (u64 now; ((int)(fl_handed - fl_through) > 0 || (bare && fl_open > 0)) && (now = now_ns()) < until;) {
        const struct timespec left = { .tv_nsec = (long)MIN(until - now, NSEC_PER_SEC - 1) };
        pthread_cond_timedwait_relative_np(&fl_news, &fl_lock, &left);
    }
    const double left = fl_began + fmin(FL_SHARE * fl_pace, FL_HOLD) - now_ns() * 1e-9;
    pthread_mutex_unlock(&fl_lock);
    if (left > 0) al_sleep(fmin(left, FL_HOLD));
    fl_new = 1;
    return now_ns() - began;
}
// In place of -[CAMetalLayer nextDrawable], on the title's thread: it waits until one of the textures is free. `row`: so many pictures this one of the title's gets, its own as well. Where there are fewer of them
// than there could be not all textures are used either: on a screen that is a little slower than the title they fill up, and each is a picture more that the title runs ahead.
static id<CAMetalDrawable> fl_next(int row)
{
    static dispatch_once_t once;
    static int thread;
    dispatch_once(&once, ^{
        pthread_t th;
        fl_due = [NSMutableArray new];
        fl_free = dispatch_semaphore_create(fg_pictures() > 2 ? 2 * fg_pictures() + 2 : FL_PAIRS);
        fl_queue = [device newCommandQueueWithMaxCommandBufferCount:8];
        fl_queue.label = @"winmac.window";
        thread = fl_queue && !pthread_create(&th, NULL, fl_thread, NULL);
        if (thread) pthread_detach(th);
        fprintf(stderr, thread ? "winmac_metal: the window is asked for a picture only when there is one to show (WINMAC_FG_LATE)\n" : "winmac_metal: WINMAC_FG_LATE: off, its thread cannot be made\n");
    });
    if (!thread) return [layer nextDrawable];
    const CGSize size = layer.drawableSize;
    const NSUInteger w = (NSUInteger)size.width, h = (NSUInteger)size.height;
    const MTLPixelFormat format = layer.pixelFormat;
    if (!w || !h) return nil;
    dispatch_semaphore_wait(fl_free, DISPATCH_TIME_FOREVER);
    int place = -1;
    pthread_mutex_lock(&fl_lock);
    while (fg_pictures() > 2 && fl_taken >= MAX(FL_PAIRS, 2 * row + 2)) pthread_cond_wait(&fl_news, &fl_lock);
    for (int pass = 0; pass < 2 && place < 0; pass++)                  // one that is there already, else any
        for (int i = 0; i < FL_MOST && place < 0; i++) {
            id<MTLTexture> const t = fl_places[i].of;
            if (!fl_places[i].used && (pass || (t && t.width == w && t.height == h && t.pixelFormat == format))) place = i;
        }
    fl_places[place].used = 1;
    fl_taken++;
    fl_going = 0;
    id<MTLTexture> t = fl_places[place].of;
    pthread_mutex_unlock(&fl_lock);
    WinMacLate *const l = [[WinMacLate alloc] initAt:place];           // from here on the place is free again when that goes
    if (!t || t.width != w || t.height != h || t.pixelFormat != format) {
        MTLTextureDescriptor *const d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:format width:w height:h mipmapped:NO];
        d.storageMode = MTLStorageModePrivate;
        d.hazardTrackingMode = MTLHazardTrackingModeUntracked;       // it is copied when the order that draws it is over, and drawn to again when the copy is
        d.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
        t = [device newTextureWithDescriptor:d];
        pthread_mutex_lock(&fl_lock);
        fl_places[place].of = t;
        pthread_mutex_unlock(&fl_lock);
        if (!t) return nil;
    }
    l->picture = t;
    atomic_store(&fl_ever, 1);
    return (id)l;
}
// Until all that went this way is with the window, also what is still to be named to it. Whoever asks the window itself again comes behind them then.
// `keeps`: it is back in a moment, so the textures stay. At 3840x2160 they are up to 200 MB, and 332 with three made pictures ahead of each real one.
static void fl_drain(int keeps)
{
    if (!atomic_exchange(&fl_ever, 0)) return;
    pthread_mutex_lock(&fl_lock);
    fl_ahead = 0;
    while (fl_open > 0) pthread_cond_wait(&fl_news, &fl_lock);
    pthread_cond_broadcast(&fl_news);               // the thread gives back what it has of the window's
    fl_going = !keeps;
    for (int i = 0; i < FL_MOST && !keeps; i++) if (!fl_places[i].used) fl_places[i].of = nil;
    pthread_mutex_unlock(&fl_lock);
}
