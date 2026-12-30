// SPDX-License-Identifier: GPL-3.0-or-later
// Not a test, but what some of them draw with: a graphics chip made of nothing, so that the bridge's own present() runs whole where no chip may be asked. Built behind the bridge
// (tools/macos/tests/with-bridge.sh) with MTLCreateSystemDefaultDevice=chip_none, so that a real one cannot be had by mistake.
//
// It takes every call Metal's protocols have. It writes down what the thread that asked for it (chip_writes_down) hands over, in words: what is bound, drawn, waited for and committed. It runs what
// was committed, each queue by itself and one order after the other, for as long as chip_takes says. And it knows who may read what: every reader and writer of a texture has to come behind the
// last writer, and every writer behind the last readers too, by a fence of the same queue, by an event, or because that was over when it was committed. Anything else is a race on a real chip, whether
// or not a picture shows it, and counts in chip_races. So does a picture that the window hears of before the order that draws it was committed, and one that is shown although an order was lost that it comes from.
#include <objc/runtime.h>
#include <pthread.h>
#include <stdatomic.h>

id<MTLDevice> chip_none(void) { fprintf(stderr, "a real graphics chip was asked for\n"); abort(); }
NSArray *chip_none_at_all(void) { fprintf(stderr, "the real graphics chips were asked for\n"); abort(); }

static pthread_mutex_t chip_lock = PTHREAD_MUTEX_INITIALIZER;
static NSMutableString *chip_text;                      // what was handed over, one line for each call
static _Thread_local int chip_down;                     // this thread's calls are written down
static _Atomic int chip_races, chip_open;               // and orders committed that are not over
static int chip_said;
static double (^chip_takes)(NSString *queue, NSString *order);       // seconds; none: no time at all
static double chip_commits;                             // s until an order that tells when it is scheduled is with the chip: macOS may hold up the thread that hands it over
static _Atomic uint64_t chip_set;                       // the time, where the test sets it itself. 0: it goes by itself, chip_slow times as slow as the real one, and so does all that waits by it:
static double chip_slow = 1;                            // where a Mac is busy with other things, a thread wakes some ms late, which is little of a slow ms
#undef clock_gettime_nsec_np
#undef dispatch_time
extern uint64_t chip_real_clock(clockid_t c) __asm("_clock_gettime_nsec_np");
extern dispatch_time_t chip_real_time(dispatch_time_t when, int64_t ns) __asm("_dispatch_time");
uint64_t chip_clock(clockid_t c) { const uint64_t t = atomic_load(&chip_set); return t ? t : (uint64_t)(chip_real_clock(CLOCK_UPTIME_RAW) / chip_slow); }
dispatch_time_t chip_time(dispatch_time_t when, int64_t ns) { return chip_real_time(when, (int64_t)(ns * chip_slow)); }
int chip_sleep(useconds_t us) { const double s = us * 1e-6 * chip_slow; return nanosleep(&(struct timespec){ (time_t)s, (long)((s - floor(s)) * 1e9) }, NULL); }
kern_return_t chip_wait(uint64_t until)                 // mach_wait_until
{
    static mach_timebase_info_data_t base;
    if (!base.denom) mach_timebase_info(&base);
    const uint64_t now = mach_absolute_time();
    if (until > now) chip_sleep((useconds_t)((double)(until - now) * base.numer / base.denom * 1e-3));
    return KERN_SUCCESS;
}

static void chip_says(NSString *form, ...) NS_FORMAT_FUNCTION(1, 2);
static void chip_says(NSString *form, ...)
{
    if (!chip_down || !chip_text) return;
    va_list v;
    va_start(v, form);
    NSString *line = [[NSString alloc] initWithFormat:form arguments:v];
    va_end(v);
    pthread_mutex_lock(&chip_lock);
    [chip_text appendFormat:@"%@\n", line];
    pthread_mutex_unlock(&chip_lock);
}

// ---- Who comes behind whom ----------------------------------------------------------------------------------------------------
// Every encoder is a step with a number. A step knows all steps it surely comes behind, as a set of numbers.
@interface ChipPast : NSObject { @public NSMutableIndexSet *steps; } @end
@implementation ChipPast
- (instancetype)init { if ((self = [super init])) steps = [NSMutableIndexSet new]; return self; }
@end
static NSUInteger chip_steps;                           // chip_lock, as for all of this
static NSMutableIndexSet *chip_over;                    // the steps of all orders that are over
static NSMutableArray *chip_where, *chip_what, *chip_pasts;         // the queue of each step, what it is, and its own past

@interface Chip : NSObject { @public NSString *name; NSArray *forms; } @end
@interface ChipFence : Chip { @public ChipPast *past; } @end
@interface ChipEvent : Chip { @public pthread_cond_t came; uint64_t value; NSMutableDictionary *pasts; } @end
// `title`: the title draws to it again with every picture. So no other queue than the bridge's own may touch it, however well it waits: by then the next picture may be in it.
@interface ChipTexture : Chip { @public NSUInteger wide, high, use; int tracked, title, spoiled; MTLPixelFormat format; NSUInteger writer; NSString *wrote; NSMutableIndexSet *readers; } @end
@interface ChipBuffer : Chip { @public void *bytes; NSUInteger size; } @end
@interface ChipQueue : Chip { @public dispatch_queue_t runs; int lost; } @end
// `loses`: 1 the chip loses this order alone, and its events come all the same, a little ahead of its report. 2 none of its events comes, and none of its queue's orders behind it runs.
@interface ChipOrder : Chip { @public int loses; ChipQueue *queue; NSMutableArray *does, *after, *there; NSMutableSet<ChipTexture *> *took, *gave; ChipPast *past; NSMutableIndexSet *mine; double from, to; MTLCommandBufferStatus is; } @end
@interface ChipEncoder : Chip { @public ChipOrder *order; NSUInteger step; ChipPast *past; id<MTLRenderPipelineState> program; NSMutableDictionary *bound; NSArray *draws_to; } @end
@interface ChipDevice : Chip { @public int textures, buffers, others; } @end
@class ChipDrawable;
// When one of the window's pictures was to show and when it did (s, 0 never), and as which one the window heard of it. A test keeps this one: who keeps the picture itself keeps the window from having it back.
@interface ChipShown : NSObject { @public double time, wanted; int turn; } @end
@implementation ChipShown
@end
// `least`: s that it shows each picture for. `step`: it changes at multiples of that only (0: at any time).
@interface ChipLayer : Chip { @public MTLPixelFormat format; NSUInteger wide, high; int asked; dispatch_semaphore_t free; double shown, least, step; ChipDrawable *last; NSArray<ChipShown *> *gave; NSMutableArray<ChipShown *> *due; } @end
@interface ChipDrawable : Chip { @public ChipTexture *picture; ChipLayer *of; NSMutableArray *after; ChipShown *shown; _Atomic int given, seen; }
- (void)present;
@end

@implementation Chip
- (NSString *)description { return name ?: @"?"; }
static NSMethodSignature *chip_form(NSArray *forms, SEL s)
{
    for (NSString *form in forms) {
        Protocol *p = objc_getProtocol(form.UTF8String);
        for (int must = 0; p && must < 2; must++) {
            const struct objc_method_description d = protocol_getMethodDescription(p, s, must, YES);
            if (d.types) return [NSMethodSignature signatureWithObjCTypes:d.types];
        }
    }
    return nil;
}
- (NSMethodSignature *)methodSignatureForSelector:(SEL)s { return [super methodSignatureForSelector:s] ?: chip_form(forms, s); }
static NSString *chip_word(NSInvocation *call, NSUInteger i, NSMethodSignature *sig)
{
    const char *type = [sig getArgumentTypeAtIndex:i];
    while (*type && strchr("rnNoORV", *type)) type++;
    if (*type == '@') {
        if (type[1] == '?') return @"a block";
        __unsafe_unretained id o = nil;
        [call getArgument:&o atIndex:i];
        return o ? [o isKindOfClass:Chip.class] || [o isKindOfClass:NSString.class] ? [o description] : NSStringFromClass([o class]) : @"nil";
    }
    NSUInteger size = 0;
    NSGetSizeAndAlignment(type, &size, NULL);
    uint8_t raw[256] = { 0 };
    if (size > sizeof raw) return @"much";
    [call getArgument:raw atIndex:i];
    switch (*type) {
    case 'f': return [NSString stringWithFormat:@"%.9g", *(float *)raw];
    case 'd': return [NSString stringWithFormat:@"%.9g", *(double *)raw];
    case '{': {
        NSMutableString *all = [NSMutableString stringWithString:@"{"];
        const int real = strstr(type, "MTLViewport") != NULL || strstr(type, "MTLClearColor") != NULL;
        for (NSUInteger at = 0; at + 8 <= size; at += 8)
            if (real) [all appendFormat:@" %g", *(double *)(raw + at)]; else [all appendFormat:@" %llu", *(unsigned long long *)(raw + at)];
        return [all stringByAppendingString:@" }"];
    }
    case '^': case '*': return *(void **)raw ? @"memory" : @"none";
    default: return [NSString stringWithFormat:@"%lld", size == 1 ? (long long)*(int8_t *)raw : size == 2 ? (long long)*(int16_t *)raw : size == 4 ? (long long)*(int32_t *)raw : *(long long *)raw];
    }
}
static NSString *chip_call(NSInvocation *call)
{
    NSMethodSignature *sig = call.methodSignature;
    NSString *s = NSStringFromSelector(call.selector);
    NSMutableString *line = [NSMutableString stringWithString:s];
    for (NSUInteger i = 2; i < sig.numberOfArguments; i++) [line appendFormat:@" %@", chip_word(call, i, sig)];
    if ([s containsString:@"Bytes:length:"]) {          // what is handed over by value, by its value
        const uint8_t *bytes = NULL;
        NSUInteger length = 0;
        [call getArgument:&bytes atIndex:2];
        [call getArgument:&length atIndex:3];
        [line appendString:@" ="];
        for (NSUInteger i = 0; i < length; i++) [line appendFormat:i % 4 ? @"%02x" : @" %02x", bytes[i]];
    }
    return line;
}
- (void)takes:(NSInvocation *)call { }
- (void)forwardInvocation:(NSInvocation *)call
{
    chip_says(@"%@ %@", name, chip_call(call));
    [self takes:call];
    const NSUInteger room = call.methodSignature.methodReturnLength;
    if (!room) return;
    uint8_t nothing[256] = { 0 };
    [call setReturnValue:nothing];
}
@end
#define CHIP(kind, ...) - (instancetype)init { if ((self = [super init])) forms = @[ __VA_ARGS__ ]; return self; }

@implementation ChipFence
CHIP(ChipFence, @"MTLFence")
@end
@implementation ChipEvent
- (instancetype)init { if ((self = [super init])) { forms = @[ @"MTLSharedEvent", @"MTLEvent" ]; pthread_cond_init(&came, NULL); pasts = [NSMutableDictionary new]; } return self; }
- (uint64_t)signaledValue { pthread_mutex_lock(&chip_lock); const uint64_t v = value; pthread_mutex_unlock(&chip_lock); return v; }
- (void)setSignaledValue:(uint64_t)v { pthread_mutex_lock(&chip_lock); if (v > value) value = v; pthread_cond_broadcast(&came); pthread_mutex_unlock(&chip_lock); }
- (BOOL)waitUntilSignaledValue:(uint64_t)v timeoutMS:(uint64_t)ms
{
    struct timespec until;
    clock_gettime(CLOCK_REALTIME, &until);
    ms = (uint64_t)(ms * chip_slow);
    until.tv_sec += (time_t)(ms / 1000);
    until.tv_nsec += (long)(ms % 1000) * 1000000;
    if (until.tv_nsec >= 1000000000) { until.tv_nsec -= 1000000000; until.tv_sec++; }
    pthread_mutex_lock(&chip_lock);
    while (value < v && !pthread_cond_timedwait(&came, &chip_lock, &until)) { }
    const BOOL there = value >= v;
    pthread_mutex_unlock(&chip_lock);
    return there;
}
@end
@implementation ChipTexture
- (instancetype)init { if ((self = [super init])) { forms = @[ @"MTLTexture", @"MTLResource", @"MTLAllocation" ]; readers = [NSMutableIndexSet new]; } return self; }
- (NSUInteger)width { return wide; }
- (NSUInteger)height { return high; }
- (MTLPixelFormat)pixelFormat { return format; }
- (MTLTextureUsage)usage { return use; }
- (MTLTextureType)textureType { return MTLTextureType2D; }
- (NSUInteger)sampleCount { return 1; }
- (NSUInteger)mipmapLevelCount { return 1; }
- (NSUInteger)arrayLength { return 1; }
- (NSUInteger)allocatedSize { return wide * high * 4; }
- (MTLStorageMode)storageMode { return MTLStorageModePrivate; }
- (id)parentTexture { return nil; }
@end
@implementation ChipBuffer
CHIP(ChipBuffer, @"MTLBuffer", @"MTLResource", @"MTLAllocation")
- (void *)contents { return bytes; }
- (NSUInteger)length { return size; }
- (NSUInteger)allocatedSize { return size; }
- (void)dealloc { free(bytes); }
@end

// ---- What a step reads and writes ---------------------------------------------------------------------------------------------
static void chip_race(ChipTexture *t, NSUInteger other, NSString *what, ChipOrder *order)
{
    atomic_fetch_add(&chip_races, 1);
    if (chip_said++ < 12) fprintf(stderr, "race: %s in %s of %s: nothing says that it comes behind step %lu (%s)\n", what.UTF8String, order->name.UTF8String, t.description.UTF8String, (unsigned long)other, [chip_what[other] UTF8String]);
}
// chip_lock held. Its order is not committed yet, so what is over by then counts at the commit: such a look is put off until that.
static void chip_touch(ChipOrder *order, NSUInteger step, ChipPast *past, ChipTexture *t, int writes, NSString *what)
{
    if (!t || ![(id)t isKindOfClass:ChipTexture.class]) return;
    if (writes) [order->gave addObject:t]; else if (![order->gave containsObject:t]) [order->took addObject:t];         // what it reads of others' work, and what it leaves
    BOOL (^behind)(NSUInteger) = ^BOOL(NSUInteger other) { return other == step || [past->steps containsIndex:other] || [order->past->steps containsIndex:other]; };
    // Of a tracked texture Metal keeps the order itself, within one queue: this step comes behind that one then, and behind all that it came behind.
    void (^follows)(NSUInteger) = ^(NSUInteger other) {
        if (other == step || chip_where[other] != order->queue) return;
        [past->steps addIndex:other];
        [past->steps addIndexes:((ChipPast *)chip_pasts[other])->steps];
    };
    if (t->title && order->queue != (id)queue) {
        atomic_fetch_add(&chip_races, 1);
        if (chip_said++ < 12) fprintf(stderr, "race: %s in %s of %s: the title may be drawing its next picture to that\n", what.UTF8String, order->name.UTF8String, t.description.UTF8String);
    }
    [order->does addObject:[^{
        if (t->tracked && t->writer) follows(t->writer);
        if (t->tracked && writes) [t->readers enumerateIndexesUsingBlock:^(NSUInteger r, BOOL *stop) { follows(r); }];
        if (t->writer && !behind(t->writer)) chip_race(t, t->writer, what, order);
        if (writes) {
            [t->readers enumerateIndexesUsingBlock:^(NSUInteger r, BOOL *stop) {
                if (!behind(r)) chip_race(t, r, [what stringByAppendingString:@" over a reader"], order);
            }];
            [t->readers removeAllIndexes];
            t->writer = step;
            t->wrote = [NSString stringWithFormat:@"%@ in %@", what, order->name];
        } else [t->readers addIndex:step];
    } copy]];
}
@implementation ChipEncoder
- (instancetype)init { if ((self = [super init])) { bound = [NSMutableDictionary new]; past = [ChipPast new]; } return self; }
- (void)takes:(NSInvocation *)call
{
    NSString *s = NSStringFromSelector(call.selector);
    __unsafe_unretained id a = nil, b = nil;
    if (call.methodSignature.numberOfArguments > 2 && [call.methodSignature getArgumentTypeAtIndex:2][0] == '@') [call getArgument:&a atIndex:2];
    pthread_mutex_lock(&chip_lock);
    if ([s hasPrefix:@"waitForFence:"]) {
        ChipFence *const f = a;
        ChipPast *const p = past;
        if (f) [order->does addObject:[^{ if (f->past) [p->steps addIndexes:f->past->steps]; } copy]];       // as the orders are handed over: that is how Metal takes a fence
    } else if ([s hasPrefix:@"updateFence:"]) {
        ChipFence *const f = a;
        ChipPast *const p = past;
        const NSUInteger me = step;
        ChipOrder *const o = order;
        if (f) [order->does addObject:[^{ ChipPast *now = [ChipPast new]; if (f->past) [now->steps addIndexes:f->past->steps]; [now->steps addIndexes:p->steps]; [now->steps addIndexes:o->past->steps]; [now->steps addIndex:me]; f->past = now; } copy]];
    } else if ([s hasPrefix:@"setFragmentTexture:"] || [s hasPrefix:@"setTexture:"]) {
        NSUInteger at = 0;
        [call getArgument:&at atIndex:3];
        bound[@(at)] = a;
    } else if ([s hasPrefix:@"setRenderPipelineState:"] || [s hasPrefix:@"setComputePipelineState:"]) program = a;
    else if ([s hasPrefix:@"drawPrimitives:"] || [s hasPrefix:@"dispatch"]) {
        for (NSNumber *at in bound) chip_touch(order, step, past, bound[at], 0, [NSString stringWithFormat:@"%@ at %@", program, at]);
        for (ChipTexture *t in draws_to) chip_touch(order, step, past, t, 1, [NSString stringWithFormat:@"%@", program]);
    } else if ([s hasPrefix:@"copyFromTexture:"]) {
        const NSUInteger to = [s componentsSeparatedByString:@"toTexture:"][0].length;
        NSUInteger i = 2 + [[s substringToIndex:to] componentsSeparatedByString:@":"].count - 1;
        [call getArgument:&b atIndex:i];
        chip_touch(order, step, past, a, 0, @"a copy from it");
        chip_touch(order, step, past, b, 1, @"a copy into it");
    }
    pthread_mutex_unlock(&chip_lock);
}
@end
static ChipEncoder *chip_encoder(ChipOrder *o, NSString *kind, NSArray *forms)
{
    ChipEncoder *e = [ChipEncoder new];
    e->forms = forms;
    e->order = o;
    pthread_mutex_lock(&chip_lock);
    e->step = ++chip_steps;
    [chip_where addObject:o->queue];
    [chip_pasts addObject:e->past];
    [chip_what addObject:[NSString stringWithFormat:@"%@ on %@", kind, o->queue->name]];
    [o->mine addIndex:e->step];
    e->name = [NSString stringWithFormat:@"%@ %@", o->name, kind];
    pthread_mutex_unlock(&chip_lock);
    return e;
}
// One step of somebody's own, MetalFX's or a stand-in's for Redstone: it waits for the fence, if any, reads and writes, and updates it.
static void chip_step(id<MTLCommandBuffer> cb, NSString *what, id<MTLFence> fence, NSArray *reads, NSArray *writes)
{
    ChipOrder *const o = (ChipOrder *)(id)cb;
    ChipEncoder *e = chip_encoder(o, what, @[ @"MTLBlitCommandEncoder" ]);
    id<MTLBlitCommandEncoder> const b = (id)e;
    chip_says(@"%@ reads %@ writes %@", e->name, [reads componentsJoinedByString:@" "], [writes componentsJoinedByString:@" "]);
    if (fence) [b waitForFence:fence];
    pthread_mutex_lock(&chip_lock);
    for (id t in reads) chip_touch(o, e->step, e->past, t, 0, what);
    for (id t in writes) chip_touch(o, e->step, e->past, t, 1, what);
    pthread_mutex_unlock(&chip_lock);
    if (fence) [b updateFence:fence];
}

@implementation ChipOrder
- (instancetype)init { if ((self = [super init])) { forms = @[ @"MTLCommandBuffer" ]; does = [NSMutableArray new]; after = [NSMutableArray new]; there = [NSMutableArray new]; took = [NSMutableSet new]; gave = [NSMutableSet new]; past = [ChipPast new]; mine = [NSMutableIndexSet new]; } return self; }
- (MTLCommandBufferStatus)status { return is; }
- (NSError *)error { return is == MTLCommandBufferStatusError ? [NSError errorWithDomain:@"chip" code:1 userInfo:nil] : nil; }
- (CFTimeInterval)GPUStartTime { return from; }
- (CFTimeInterval)GPUEndTime { return to; }
- (id<MTLDevice>)device { return device; }
- (void)addCompletedHandler:(void (^)(id))h { chip_says(@"%@ is to tell when it is over", name); [after addObject:[h copy]]; }
- (void)addScheduledHandler:(void (^)(id))h { [there addObject:[h copy]]; }
- (id)renderCommandEncoderWithDescriptor:(MTLRenderPassDescriptor *)d
{
    ChipEncoder *e = chip_encoder(self, @"draws", @[ @"MTLRenderCommandEncoder", @"MTLCommandEncoder" ]);
    MTLRenderPassColorAttachmentDescriptor *c = d.colorAttachments[0];
    e->draws_to = c.texture ? @[ c.texture ] : @[];
    chip_says(@"%@ into %@ load %lu store %lu clear %g %g %g %g", e->name, c.texture, (unsigned long)c.loadAction, (unsigned long)c.storeAction, c.clearColor.red, c.clearColor.green, c.clearColor.blue, c.clearColor.alpha);
    return e;
}
- (id)blitCommandEncoder { return chip_encoder(self, @"copies", @[ @"MTLBlitCommandEncoder", @"MTLCommandEncoder" ]); }
- (id)computeCommandEncoder { return chip_encoder(self, @"computes", @[ @"MTLComputeCommandEncoder", @"MTLCommandEncoder" ]); }
- (id)computeCommandEncoderWithDispatchType:(MTLDispatchType)t { return [self computeCommandEncoder]; }
- (void)encodeSignalEvent:(ChipEvent *)e value:(uint64_t)v
{
    chip_says(@"%@ signals %@ %llu", name, e, v);
    ChipOrder *const o = self;
    pthread_mutex_lock(&chip_lock);
    [does addObject:@[ e, @(v), @1 ]];
    ChipPast *const p = past;
    [does addObject:[^{ ChipPast *all = [ChipPast new]; [all->steps addIndexes:p->steps]; [all->steps addIndexes:o->mine]; e->pasts[@(v)] = all; } copy]];
    pthread_mutex_unlock(&chip_lock);
}
- (void)encodeWaitForEvent:(ChipEvent *)e value:(uint64_t)v
{
    chip_says(@"%@ waits for %@ %llu", name, e, v);
    pthread_mutex_lock(&chip_lock);
    [does addObject:@[ e, @(v), @0 ]];
    pthread_mutex_unlock(&chip_lock);
}
- (void)presentDrawable:(ChipDrawable *)d { chip_says(@"%@ shows %@", name, d); __weak ChipOrder *me = self; (void)me; [self shows:d at:0 after:0]; }
- (void)presentDrawable:(ChipDrawable *)d atTime:(CFTimeInterval)t { chip_says(@"%@ shows %@ at %.6f", name, d, t); [self shows:d at:t after:0]; }
- (void)presentDrawable:(ChipDrawable *)d afterMinimumDuration:(CFTimeInterval)t { chip_says(@"%@ shows %@ after %.6f", name, d, t); [self shows:d at:0 after:t]; }
- (void)shows:(ChipDrawable *)d at:(double)t after:(double)w { [after addObject:[^(id o) { d->shown->wanted = t; [d present]; } copy]]; }
- (void)waitUntilCompleted { while (is < MTLCommandBufferStatusCompleted) usleep(50); }
- (void)waitUntilScheduled { }                          // it is with the chip once commit is over. Whoever asks that here waits for no event
- (void)commit
{
    chip_says(@"%@ is committed", name);
    if (there.count && chip_commits > 0) usleep((useconds_t)(chip_commits * 1e6));
    atomic_fetch_add(&chip_open, 1);
    is = MTLCommandBufferStatusCommitted;
    pthread_mutex_lock(&chip_lock);
    [past->steps addIndexes:chip_over];
    NSMutableArray *waits = [NSMutableArray new], *tells = [NSMutableArray new];
    for (id w in does) {
        if (![w isKindOfClass:NSArray.class]) { ((void (^)(void))w)(); continue; }
        if ([w[2] intValue]) [tells addObject:w]; else { [waits addObject:w]; ChipEvent *e = w[0]; ChipPast *p = e->pasts[w[1]]; if (p) [past->steps addIndexes:p->steps]; }
    }
    [does removeAllObjects];
    pthread_mutex_unlock(&chip_lock);
    // It is scheduled as soon as its events have come, however much the chip has to do before it.
    if (there.count) dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0), ^{ for (void (^h)(id) in self->there) h(self); [self->there removeAllObjects]; });
    const double takes = chip_takes ? chip_takes(queue->name, name) : 0;
    dispatch_async(queue->runs, ^{ @autoreleasepool {
        if (self->loses == 2) self->queue->lost = 1;
        const int silent = self->queue->lost, lost = silent || self->loses;
        for (NSArray *w in waits) while (![(id<MTLSharedEvent>)w[0] waitUntilSignaledValue:[w[1] unsignedLongLongValue] timeoutMS:1000]) { }
        self->from = chip_clock(0) * 1e-9;
        if (takes > 0 && !silent) usleep((useconds_t)(takes * 1e6));
        pthread_mutex_lock(&chip_lock);
        [chip_over addIndexes:self->mine];
        int spoiled = lost;
        for (ChipTexture *t in self->took) spoiled |= t->spoiled;
        for (ChipTexture *t in self->gave) t->spoiled = spoiled;
        NSSet<ChipTexture *> *const left = [self->gave copy];
        const double signals = chip_clock(0) * 1e-9;
        [self->took removeAllObjects];
        [self->gave removeAllObjects];
        pthread_mutex_unlock(&chip_lock);
        for (NSArray *w in silent ? @[] : tells) [(id<MTLSharedEvent>)w[0] setSignaledValue:[w[1] unsignedLongLongValue]];
        if (lost && !silent) {
            usleep(300);
            // On a Mac so busy that this took longer than the bridge waits for the report, nobody can know in time.
            if (chip_clock(0) * 1e-9 > signals + 0.0015) {
                pthread_mutex_lock(&chip_lock);
                for (ChipTexture *t in left) t->spoiled = 0;
                pthread_mutex_unlock(&chip_lock);
            }
        }
        self->to = chip_clock(0) * 1e-9 + 1e-6;
        self->is = lost ? MTLCommandBufferStatusError : MTLCommandBufferStatusCompleted;
        for (void (^h)(id) in self->after) h(self);
        [self->after removeAllObjects];
        atomic_fetch_sub(&chip_open, 1);
    } });
}
@end
@implementation ChipQueue
CHIP(ChipQueue, @"MTLCommandQueue")
- (id)commandBuffer
{
    static _Atomic int count;
    ChipOrder *o = [ChipOrder new];
    o->queue = self;
    o->name = [NSString stringWithFormat:@"%@%d", name, chip_down ? atomic_fetch_add(&count, 1) + 1 : 0];
    return o;
}
- (id<MTLDevice>)device { return device; }
@end
static ChipQueue *chip_queue(NSString *name)
{
    ChipQueue *q = [ChipQueue new];
    q->name = name;
    q->runs = dispatch_queue_create(name.UTF8String, DISPATCH_QUEUE_SERIAL);
    return q;
}

// ---- The window ---------------------------------------------------------------------------------------------------------------
static _Atomic int chip_turns;                          // so many pictures the window was told to show
@implementation ChipDrawable
- (instancetype)init { if ((self = [super init])) { forms = @[ @"CAMetalDrawable", @"MTLDrawable" ]; after = [NSMutableArray new]; shown = [ChipShown new]; } return self; }
- (id<MTLTexture>)texture { return (id)picture; }
- (id)layer { return of; }
- (CFTimeInterval)presentedTime { return shown->time; }
- (void)addPresentedHandler:(void (^)(id))h { chip_says(@"%@ is to tell when it is shown", name); @synchronized (self) { [after addObject:[h copy]]; } }
- (void)presentAtTime:(CFTimeInterval)t { shown->wanted = t; [self present]; }
- (void)presentAfterMinimumDuration:(CFTimeInterval)t { (void)t; [self present]; }
- (void)present
{
    // On the screen at the time asked for, and behind the one before it, which the window has back then.
    ChipLayer *const l = of;
    pthread_mutex_lock(&chip_lock);
    const int drawn = picture->writer != 0;
    pthread_mutex_unlock(&chip_lock);
    if (!drawn) {
        atomic_fetch_add(&chip_races, 1);
        if (chip_said++ < 12) fprintf(stderr, "race: the window hears of %s before the order that draws it is with the chip\n", name.UTF8String);
    }
    @synchronized (l) { shown->turn = atomic_fetch_add(&chip_turns, 1) + 1; [l->due addObject:shown]; }
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0), ^{
        const double now = chip_clock(0) * 1e-9;
        if (!atomic_load(&chip_set) && self->shown->wanted > now) usleep((useconds_t)((self->shown->wanted - now) * 1e6));
        ChipDrawable *before;
        double at;
        // One that it heard of before and whose time has come as well goes first.
        for (int first = 0; !first; first ? 0 : usleep(20)) @synchronized (l) {
            first = 1;
            for (ChipShown *d in l->due) if (d->turn < self->shown->turn && d->wanted <= fmax(self->shown->wanted, chip_clock(0) * 1e-9)) first = 0;
            if (first) [l->due removeObject:self->shown];
        }
        pthread_mutex_lock(&chip_lock);
        const int spoiled = self->picture->spoiled;
        pthread_mutex_unlock(&chip_lock);
        if (spoiled) {
            atomic_fetch_add(&chip_races, 1);
            if (chip_said++ < 12) fprintf(stderr, "race: %s is shown, and an order that it comes from was lost\n", self->name.UTF8String);
        }
        @synchronized (l) { at = fmax(l->shown + fmax(1e-6, l->least), chip_clock(0) * 1e-9); if (l->step > 0) at = ceil(at / l->step - 1e-3) * l->step; self->shown->time = l->shown = at; before = l->last; l->last = self; }
        if (!atomic_load(&chip_set) && at > chip_clock(0) * 1e-9) usleep((useconds_t)((at - chip_clock(0) * 1e-9) * 1e6));
        [before gives];
        NSArray *all;
        @synchronized (self) { all = [self->after copy]; [self->after removeAllObjects]; }
        for (void (^h)(id) in all) h(self);
        [self done];
    });
}
- (void)done { if (!atomic_exchange(&seen, 1)) atomic_fetch_sub(&chip_open, 1); }
- (void)gives { if (!atomic_exchange(&given, 1)) dispatch_semaphore_signal(of->free); }
// One that was never shown. A window may tell that as well: its time is 0 then.
- (void)dealloc
{
    if (after.count && !shown->turn) {
        ChipDrawable *const none = [ChipDrawable new];      // in its place: this one is going
        none->seen = none->given = 1;
        for (void (^h)(id) in after) h(none);
    }
    [self done];
    [self gives];
}
@end
@implementation ChipLayer
- (instancetype)init { if ((self = [super init])) { free = dispatch_semaphore_create(3); due = [NSMutableArray new]; } return self; }
- (NSMethodSignature *)methodSignatureForSelector:(SEL)s { return [super methodSignatureForSelector:s] ?: [CAMetalLayer instanceMethodSignatureForSelector:s]; }
- (MTLPixelFormat)pixelFormat { return format; }
- (NSUInteger)maximumDrawableCount { return 3; }
- (CGSize)drawableSize { return CGSizeMake(wide, high); }
- (id)nextDrawable
{
    dispatch_semaphore_wait(free, DISPATCH_TIME_FOREVER);
    atomic_fetch_add(&chip_open, 1);
    ChipDrawable *d = [ChipDrawable new];
    d->of = self;
    d->name = [NSString stringWithFormat:@"window%d", ++asked];
    d->picture = [ChipTexture new];
    d->picture->name = [NSString stringWithFormat:@"window%d's", asked];
    d->picture->wide = wide; d->picture->high = high; d->picture->format = format; d->picture->use = MTLTextureUsageRenderTarget;
    chip_says(@"the window gives %@", d);
    if (pthread_main_np()) gave = gave ? [gave arrayByAddingObject:d->shown] : @[ d->shown ];          // to the title. The bridge may have a thread that asks as well (fg-late.h)
    return d;
}
@end

// ---- The chip -----------------------------------------------------------------------------------------------------------------
@interface ChipProgram : Chip { @public NSDictionary *all; } @end
@implementation ChipProgram
CHIP(ChipProgram, @"MTLRenderPipelineState", @"MTLComputePipelineState", @"MTLFunction")
- (NSUInteger)maxTotalThreadsPerThreadgroup { return 1024; }
- (NSUInteger)threadExecutionWidth { return 32; }
@end
@interface ChipLibrary : Chip @end
@implementation ChipLibrary
CHIP(ChipLibrary, @"MTLLibrary")
- (id)newFunctionWithName:(NSString *)n { ChipProgram *p = [ChipProgram new]; p->name = n; return p; }
- (id)newFunctionWithName:(NSString *)n constantValues:(id)v error:(NSError **)e { return [self newFunctionWithName:n]; }
@end
static ChipTexture *chip_texture(NSString *name, NSUInteger w, NSUInteger h, MTLPixelFormat format, NSUInteger usage)
{
    ChipTexture *t = [ChipTexture new];
    t->wide = w; t->high = h; t->format = format; t->use = usage;
    t->name = [NSString stringWithFormat:@"%@(%lux%lu %lu)", name, (unsigned long)w, (unsigned long)h, (unsigned long)format];
    return t;
}
@implementation ChipDevice
CHIP(ChipDevice, @"MTLDevice")
- (id)newTextureWithDescriptor:(MTLTextureDescriptor *)d
{
    ChipTexture *t = chip_texture([NSString stringWithFormat:@"texture%d", ++textures], d.width, d.height, d.pixelFormat, d.usage);
    t->tracked = d.hazardTrackingMode != MTLHazardTrackingModeUntracked;
    return t;
}
- (id)newBufferWithLength:(NSUInteger)n options:(MTLResourceOptions)o { ChipBuffer *b = [ChipBuffer new]; b->name = [NSString stringWithFormat:@"buffer%d(%lu)", ++buffers, (unsigned long)n]; b->bytes = calloc(1, n); b->size = n; return b; }
- (id)newLibraryWithSource:(NSString *)s options:(id)o error:(NSError **)e { ChipLibrary *l = [ChipLibrary new]; l->name = @"a library"; return l; }
- (id)newRenderPipelineStateWithDescriptor:(MTLRenderPipelineDescriptor *)d error:(NSError **)e
{
    ChipProgram *p = [ChipProgram new];
    p->name = [NSString stringWithFormat:@"%@+%@>%lu%@", d.vertexFunction, d.fragmentFunction, (unsigned long)d.colorAttachments[0].pixelFormat, d.colorAttachments[0].blendingEnabled ? @"*" : @""];
    return p;
}
- (id)newComputePipelineStateWithFunction:(id)f error:(NSError **)e { return f; }
- (id)newFence { ChipFence *f = [ChipFence new]; f->name = [NSString stringWithFormat:@"fence%d", ++others]; return f; }
- (id)newSharedEvent { ChipEvent *v = [ChipEvent new]; v->name = [NSString stringWithFormat:@"event%d", ++others]; return v; }
- (id)newCommandQueue { return chip_queue([NSString stringWithFormat:@"other%d-", ++others]); }
- (id)newCommandQueueWithMaxCommandBufferCount:(NSUInteger)n { return [self newCommandQueue]; }
- (BOOL)supportsFamily:(MTLGPUFamily)f { return YES; }
@end

// MetalFX's own makers ask the chip for things that this one does not have.
@interface ChipScaler : Chip @property (nonatomic, strong) id colorTexture, outputTexture, fence; @property (nonatomic) NSUInteger inputContentWidth, inputContentHeight; @end
@implementation ChipScaler
CHIP(ChipScaler, @"MTLFXSpatialScaler", @"MTLFXSpatialScalerBase")
- (MTLTextureUsage)colorTextureUsage { return MTLTextureUsageShaderRead; }
- (MTLTextureUsage)outputTextureUsage { return MTLTextureUsageShaderWrite; }
- (void)encodeToCommandBuffer:(id)cb
{
    chip_says(@"%@ from %lu %lu", name, (unsigned long)_inputContentWidth, (unsigned long)_inputContentHeight);
    chip_step(cb, name, _fence, @[ _colorTexture ], @[ _outputTexture ]);
}
@end
@interface ChipBetween : Chip
@property (nonatomic, strong) id colorTexture, prevColorTexture, depthTexture, motionTexture, uiTexture, outputTexture, fence;
@property (nonatomic) float motionVectorScaleX, motionVectorScaleY, jitterOffsetX, jitterOffsetY, deltaTime, nearPlane, farPlane, fieldOfView, aspectRatio;
@property (nonatomic) BOOL shouldResetHistory, depthReversed, uiTextureComposited;
@end
@implementation ChipBetween
CHIP(ChipBetween, @"MTLFXFrameInterpolator", @"MTLFXFrameInterpolatorBase")
- (MTLTextureUsage)colorTextureUsage { return MTLTextureUsageShaderRead; }
- (MTLTextureUsage)depthTextureUsage { return MTLTextureUsageShaderRead; }
- (MTLTextureUsage)motionTextureUsage { return MTLTextureUsageShaderRead; }
- (MTLTextureUsage)outputTextureUsage { return MTLTextureUsageShaderWrite; }
- (void)encodeToCommandBuffer:(id)cb
{
    chip_says(@"%@ reset %d reversed %d scale %g %g near %g far %g fov %g", name, _shouldResetHistory, _depthReversed, _motionVectorScaleX, _motionVectorScaleY, _nearPlane, _farPlane, _fieldOfView);
    chip_step(cb, name, _fence, @[ _colorTexture, _prevColorTexture, _depthTexture, _motionTexture ], @[ _outputTexture ]);
}
@end
static void chip_swap(Class c, SEL s, BOOL of_class, id block)
{
    Method m = of_class ? class_getClassMethod(c, s) : class_getInstanceMethod(c, s);
    if (m) method_setImplementation(m, imp_implementationWithBlock(block));
}
// In place of the real one: the bridge's device, queue, fence, event and window.
static ChipLayer *chip_begin(void)
{
    chip_over = [NSMutableIndexSet new];
    chip_where = [NSMutableArray arrayWithObject:NSNull.null];
    chip_what = [NSMutableArray arrayWithObject:@"nothing"];
    chip_pasts = [NSMutableArray arrayWithObject:[ChipPast new]];
    chip_swap(MTLFXSpatialScalerDescriptor.class, @selector(supportsDevice:), YES, ^BOOL(id c, id d) { return YES; });
    chip_swap(MTLFXFrameInterpolatorDescriptor.class, @selector(supportsDevice:), YES, ^BOOL(id c, id d) { return YES; });
    chip_swap(MTLFXFrameInterpolatorDescriptor.class, @selector(supportsMetal4FX:), YES, ^BOOL(id c, id d) { return NO; });
    __block int scalers = 0;
    chip_swap(MTLFXSpatialScalerDescriptor.class, @selector(newSpatialScalerWithDevice:), NO, ^id(MTLFXSpatialScalerDescriptor *d, id on) {
        ChipScaler *s = [ChipScaler new];
        s->name = [NSString stringWithFormat:@"scaler%d(%lu>%lu)", ++scalers, (unsigned long)d.colorTextureFormat, (unsigned long)d.outputTextureFormat];
        return (__bridge id)CFBridgingRetain(s);
    });
    chip_swap(MTLFXFrameInterpolatorDescriptor.class, @selector(newFrameInterpolatorWithDevice:), NO, ^id(id d, id on) { ChipBetween *b = [ChipBetween new]; b->name = @"MetalFX makes it"; return (__bridge id)CFBridgingRetain(b); });
    ChipDevice *d = [ChipDevice new];
    d->name = @"chip";
    device = (id)d;
    queue = (id)chip_queue(@"order");
    fence = [device newFence];
    event = [device newSharedEvent];
    ChipLayer *l = [ChipLayer new];
    l->name = @"window";
    l->format = MTLPixelFormatBGRA8Unorm;
    layer = (id)l;
    return l;
}
// Until all that was committed is over, and all that was asked for is shown.
static void chip_rest(void) { while (atomic_load(&chip_open) > 0) usleep(100); }
