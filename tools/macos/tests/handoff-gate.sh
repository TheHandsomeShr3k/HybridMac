#!/bin/sh
# When the bridge hands something over to the queues of the GPU (WINMAC_M4_HANDOFF_GATE, tools/metal/bridge/handoff-gate.h): its own text
# with made-up queues, orders and events. No GPU is asked for anything. The first part is about the old queue alone, the second (value 2) about all of them,
# also with orders of the main queue that take turns (WINMAC_M4_TURNS).
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-gate.XXXXXX")"
trap 'rm -f "$tmp/check.m" "$tmp/check" "$tmp/rows.m" "$tmp/rows" "$tmp/said"; rmdir "$tmp"' EXIT

# Many checks in here have to do with time. On a busy computer a thread can stand still for an eighth of a second, and then one of them fails although nothing is wrong. So the programs have a time of their
# own, which can run slower (SLOW), and the gate's limits with it: what the computer takes too long then weighs less, and all else stays as it is.
own_time() {
    cat <<'OBJC'
static int slower(void) { static int n; if (!n) { const char *e = getenv("SLOW"); n = e ? atoi(e) : 1; } return n; }
static u64 now_ns(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / (u64)slower(); }
#define usleep(us) usleep((useconds_t)(us) * (useconds_t)slower())
OBJC
}
# From here on a check may fail for want of time: 75. Those before are about what came where, and in which order. They hold on any computer, and one that fails ends it all at once.
timely() {
    cat <<'OBJC'
static void failed(int line, const char *what) { printf("line %d: %s\n", line, what); exit(75); }
#undef assert
#define assert(what) do { if (!(what)) failed(__LINE__, #what); } while (0)
OBJC
}
# Runs a program. After a 75 it runs again, three times slower, and then nine times. A fault of ours is there every time. What failed only once is said, for it may be a fault that comes now and then.
run() {
    for slow in 1 3 9; do
        if env SLOW=$slow "$@" > "$tmp/said"; then cat "$tmp/said"; return; else code=$?; fi
        [ $code = 75 ] || break
        [ $slow = 9 ] || echo "once more, slower, for this may be the computer: $(tail -n 1 "$tmp/said")"
    done
    cat "$tmp/said"
    exit 1
}

{
    cat <<'OBJC'
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <assert.h>
#include <mach/mach.h>
#include <mach/mach_time.h>
#include <os/lock.h>
#include <pthread.h>
#include <stdatomic.h>
#include <unistd.h>
typedef unsigned long long u64;
#define WM_X86_ORDER
OBJC
    own_time
    cat <<'OBJC'

// The event: `deaf` waits are never woken, as if macOS had forgotten them.
static _Atomic u64 reached;
static _Atomic int deaf, waits;
@interface Event : NSObject
@end
@implementation Event
- (uint64_t)signaledValue { return atomic_load(&reached); }
- (BOOL)waitUntilSignaledValue:(uint64_t)value timeoutMS:(uint64_t)ms
{
    atomic_fetch_add(&waits, 1);
    const u64 until = now_ns() + ms * 1000000ull;
    while (now_ns() < until) {
        if (!atomic_load(&deaf) && atomic_load(&reached) >= value) return YES;
        usleep(50);
    }
    return NO;
}
@end
// An order remembers what became of it: its place in the queue, and how far the event was at the commit.
static _Atomic int committed, enqueued, gone;
enum { MOST = 4000 };
static int came[MOST];
static u64 at_value[MOST], at_time[MOST];
@interface Order : NSObject { @public int number, place, commits; void (^handler)(id); }
@end
@implementation Order
- (void)addCompletedHandler:(void (^)(id))block { assert(!handler && !commits); handler = block; }
- (MTLCommandBufferStatus)status { return number % 5 ? MTLCommandBufferStatusCompleted : MTLCommandBufferStatusError; }      // every fifth goes wrong
- (void)enqueue { assert(!place && !commits); place = atomic_fetch_add(&enqueued, 1) + 1; }
- (void)commit
{
    assert(!commits++);
    const int n = atomic_load(&committed);
    came[n] = number;
    at_value[n] = atomic_load(&reached);
    at_time[n] = now_ns();
    handler(self);
    atomic_store(&committed, n + 1);
}
- (void)dealloc { atomic_fetch_add(&gone, 1); }
@end
static id<MTLSharedEvent> m4_handoff_event;
static id nq_queue, m4_present_queue;
static u64 hg_gives;
static _Atomic u64 hf_fehler_ns, hf_abgewiesen;
// The list of open orders, as the bridge keeps it (hf_neu(), hf_ende()).
struct hf_auftrag { _Atomic u64 seit; u64 nr; int schlange; _Atomic int halt; _Atomic u64 weg; };
static struct hf_auftrag hf_tab[128];
static _Atomic u64 hf_nr, hf_ohne, hf_hoch[3], hf_fertig_ns, hf_fehler_n, hf_fehler_bis, hf_bild;
static void (*_Atomic zt_auch)(int queue, u64 line, double from, double to, int lost);
static int hf_an(void) { return 1; }
static _Atomic int held;
static int hf_letzter(void) { return 7; }
static void hf_zurueck(int place, int yes) { assert(place == 7); atomic_fetch_add(&held, yes ? 1 : -1); }
static u64 zt_letzter(void) { return 9; }
static void zt_zurueck(u64 line, int yes) { assert(line == 9); atomic_fetch_add(&held, yes ? 100 : -100); }
OBJC
    cat "$root/tools/metal/bridge/handoff-gate.h"
    echo 'static _Atomic int stands; static int wk_stands(u64 now) { (void)now; return atomic_load(&stands); }       // as wake.h says it'
    cat <<'OBJC'
static int made;
static void order(u64 value)
{
    @autoreleasepool {
        Order *o = [Order new];
        o->number = made++;
        hg_commit((id<MTLCommandBuffer>)o, value);
    }
}
static void settle(int n)                           // until `n` are committed, two seconds at most
{
    for (int i = 0; i < 20000 && atomic_load(&committed) < n; i++) usleep(100);
    assert(atomic_load(&committed) == n);
}
static _Atomic u64 say_until;
static void *signals(void *arg)                     // the frames: each is done after a while, sometimes several at once
{
    (void)arg;
    unsigned seed = 7;
    while (atomic_load(&reached) < atomic_load(&say_until)) {
        usleep(rand_r(&seed) % 300);
        atomic_fetch_add(&reached, 1 + rand_r(&seed) % 3);
    }
    return NULL;
}
static void *later(void *arg) { usleep(30000); atomic_store(&reached, (u64)(uintptr_t)arg); return NULL; }
OBJC
    timely
    cat <<'OBJC'
int main(int argc, char **argv)
{
    (void)argv;
    m4_handoff_event = (id<MTLSharedEvent>)[Event new];
    if (argc > 1) {                                 // without the switch every order goes at once, whatever it waits for
        for (int i = 0; i < 20; i++) { order(100 + i); assert(atomic_load(&committed) == i + 1); }
        assert(!atomic_load(&enqueued) && !atomic_load(&waits) && !hg_there[HG_OLD] && atomic_load(&hg_done) == 16);
        return 0;
    }

    order(0);                                       // it waits for nothing, or for what is there: at once, and no thread is made
    atomic_store(&reached, 5);
    order(5);
    order(3);
    assert(atomic_load(&committed) == 3 && !atomic_load(&enqueued) && !hg_there[HG_OLD]);

    order(6);                                       // the frame is not done: it has its place, and those behind it wait too, even what waits for nothing
    order(0);
    order(4);
    order(8);
    usleep(30000);
    assert(atomic_load(&enqueued) == 4 && atomic_load(&committed) == 3 && atomic_load(&held) == 4 * 101);
    atomic_store(&reached, 6);
    settle(6);
    usleep(10000);
    assert(atomic_load(&committed) == 6);
    u64 then = now_ns();
    atomic_store(&reached, 8);
    settle(7);
    assert(at_time[6] - then < 50000000ull);
    usleep(1000);
    order(8);                                       // nothing is held back any more: at once again
    assert(atomic_load(&committed) == 8 && atomic_load(&enqueued) == 4);

    atomic_store(&deaf, 1);                         // macOS wakes nobody: the event is read again and again, so it is a matter of milliseconds
    order(9);
    usleep(20000);
    then = now_ns();
    atomic_store(&reached, 9);
    settle(9);
    assert(at_time[8] - then < 50000000ull);
    {   // The processor's own wait (WINMAC_DRAIN_BEFORE without ":cut") goes the same way: over at once if the event is there, at its limit without it, and soon after it although nobody wakes it
        then = now_ns();
        assert(hg_reached(m4_handoff_event, 9, 5000000000ull) && now_ns() - then < 20000000ull);
        then = now_ns();
        assert(!hg_reached(m4_handoff_event, 10, 40000000ull) && now_ns() - then >= 40000000ull && now_ns() - then < 200000000ull);
        pthread_t frame;
        then = now_ns();
        pthread_create(&frame, NULL, later, (void *)(uintptr_t)10);
        assert(hg_reached(m4_handoff_event, 10, 5000000000ull) && now_ns() - then < 200000000ull);
        pthread_join(frame, NULL);
        atomic_store(&reached, 9);
    }
    atomic_store(&deaf, 0);

    then = now_ns();                                // the event never comes: after half a second the order goes all the same, and the next one gets its own half second
    order(10);
    order(11);
    settle(10);
    assert(at_time[9] - then >= 500000000ull && at_time[9] - then < 900000000ull && at_value[9] == 9);
    assert(atomic_load(&hg_late) == 1);
    atomic_store(&reached, 11);
    settle(11);
    assert(atomic_load(&hg_late) == 1);

    // More of them than there is room for: the one who brings them waits until some have gone.
    pthread_t th;
    pthread_create(&th, NULL, later, (void *)(uintptr_t)12);
    for (int i = 0; i < HG_ROOM + 36; i++) order(12);
    assert(atomic_load(&reached) == 12);
    pthread_join(th, NULL);
    settle(11 + HG_ROOM + 36);

    // Many of them while the event moves: all are committed once, in the order they came, and none before its time.
    static u64 wanted[MOST];
    unsigned seed = 3;
    u64 value = 12;
    atomic_store(&say_until, 12 + 1500);
    pthread_create(&th, NULL, signals, NULL);
    while (value < 12 + 1500 && made < MOST) {
        const int free_one = rand_r(&seed) % 3 == 0;
        if (!free_one) value++;
        wanted[made] = free_one ? 0 : value;
        order(wanted[made]);
        if (rand_r(&seed) % 4 == 0) usleep(rand_r(&seed) % 400);
    }
    pthread_join(th, NULL);
    settle(made);
    for (int i = 0; i < made; i++) assert(came[i] == i && at_value[i] >= wanted[i]);     // those before were looked at above, and want nothing here
    assert(atomic_load(&hg_late) == 1 && !memcmp(&hg_in, &hg_out, sizeof hg_in) && !atomic_load(&held) && !atomic_load(&hg_orders[HG_OLD]));
    assert(atomic_load(&hg_done) == (u64)(made - (made + 4) / 5));       // each that went well has been counted, whoever made it
    usleep(20000);
    assert(atomic_load(&gone) == made);             // none is kept

    // Since when the GPU has an order that signals: from its commit on, not from when it came in here.
    const u64 next = atomic_load(&reached) + 1;
    hg_gives = next + 1;
    order(next);
    order(0);
    assert(!hg_gives && !hg_given_ns(next + 1));
    then = now_ns();
    atomic_store(&reached, next);
    settle(made);
    assert(hg_given_ns(next + 1) >= then && hg_given_ns(next + 1) <= now_ns() && !hg_given_ns(next) && !hg_given_ns(next + 257) && !hg_given_ns(0));
    printf("ok: WINMAC_M4_HANDOFF_GATE (%d orders, %d of them held back)\n", made, atomic_load(&enqueued));
    return 0;
}
OBJC
} > "$tmp/check.m"


{
    cat <<'OBJC'
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <assert.h>
#include <mach/mach.h>
#include <mach/mach_time.h>
#include <os/lock.h>
#include <pthread.h>
#include <stdatomic.h>
#include <unistd.h>
typedef unsigned long long u64;
#define WM_X86_ORDER
#undef assert
#define assert(what) do { if (!(what)) { printf("line %d: %s\n", __LINE__, #what); exit(1); } } while (0)
OBJC
    own_time
    cat <<'OBJC'

static _Atomic int deaf;                             // macOS wakes nobody when an event has come
@interface Event : NSObject { @public _Atomic u64 at; }
@end
@implementation Event
- (uint64_t)signaledValue { return atomic_load(&at); }
- (void)setSignaledValue:(uint64_t)v { u64 was = atomic_load(&at); while (was < v && !atomic_compare_exchange_weak(&at, &was, v)) { } }
- (BOOL)waitUntilSignaledValue:(uint64_t)v timeoutMS:(uint64_t)ms
{
    for (u64 i = 0; i < ms * 20 && (atomic_load(&deaf) || atomic_load(&at) < v); i++) usleep(50);
    return !atomic_load(&deaf) && atomic_load(&at) >= v;
}
@end

// What a queue is told, in order. A thread of its own plays the GPU: it works through that, and a wait in it lasts until the value is there.
enum { WAIT, TELL, HAND, REACH, PICTURE, SHOW, ALL = 60000 };
struct told { int kind, number; Event *event; u64 value; int early, slot; void (^done)(id); };
static _Atomic int gone, bad_order, waited, early, handed;
static _Atomic u64 hf_fehler_ns, hf_abgewiesen;
// The list of open orders, as the bridge keeps it (hf_neu(), hf_ende()).
struct hf_auftrag { _Atomic u64 seit; u64 nr; int schlange; _Atomic int halt; _Atomic u64 weg; };
static struct hf_auftrag hf_tab[128];
static _Atomic u64 hf_nr, hf_ohne, hf_hoch[3], hf_fertig_ns, hf_fehler_n, hf_fehler_bis, hf_bild;
static void (*_Atomic zt_auch)(int queue, u64 line, double from, double to, int lost);
static int enter(int queue)
{
    const u64 nr = atomic_fetch_add(&hf_nr, 1) + 1;
    for (u64 i = 0; i < 128; i++) {
        struct hf_auftrag *p = &hf_tab[(nr + i) & 127];
        u64 none = 0;
        if (!atomic_compare_exchange_strong(&p->seit, &none, 1)) continue;
        p->nr = nr; p->schlange = queue; p->halt = 0;
        atomic_store(&p->seit, now_ns());
        return (int)((nr + i) & 127);
    }
    atomic_store(&hf_ohne, nr);
    return -1;
}
static void leave(int slot)
{
    if (slot < 0) return;
    _Atomic u64 *const high = &hf_hoch[hf_tab[slot].schlange];
    u64 was = atomic_load(high);
    while (was < hf_tab[slot].nr && !atomic_compare_exchange_weak(high, &was, hf_tab[slot].nr)) { }
    atomic_store(&hf_tab[slot].seit, 0);
    atomic_store(&hf_fertig_ns, now_ns());
}
@interface Order : NSObject { @public int number, us, slot; Event *needs; u64 value; int turn; }
@end
@implementation Order
- (void)dealloc { atomic_fetch_add(&gone, 1); }
@end
@interface Queue : NSObject { @public struct told *told; _Atomic int in, out; int us, last; _Atomic int stop, mute, inside; Event *needs; u64 value; }
@end
static _Atomic int beside;                           // orders that came to the main queue while the one before was not done
static _Atomic int along;                            // the same with WINMAC_M4_TURNS=2, of those that need not wait
static int hg_turns_on(void);
static id m4_queue, nq_queue, m4_present_queue, old;
@interface Memory : NSObject { @public int resets; }
@end
@implementation Memory
- (void)reset { resets++; }
@end
static Memory *memory;                               // set: an order comes back while its commit still lasts, and this is what it was recorded in
static void m4_return_pair(id<MTL4CommandAllocator> al, id<MTL4CommandBuffer> cb) API_AVAILABLE(macos(26.0));
@implementation Queue
- (id)device { return self; }
- (id)newSharedEvent { return [Event new]; }
- (void)add:(struct told)t                          // two threads in here at once, or an order ahead of its event: that is what must not be
{
    if (atomic_fetch_add(&inside, 1)) atomic_store(&bad_order, 1);
    const int i = atomic_load(&in);
    assert(i < ALL);
    told[i] = t;
    atomic_store(&in, i + 1);
    atomic_fetch_sub(&inside, 1);
}
- (void)waitForEvent:(Event *)e value:(uint64_t)v { needs = e; value = v; [self add:(struct told){ WAIT, 0, e, v, e.signaledValue < v }]; }
- (void)signalEvent:(Event *)e value:(uint64_t)v { [self add:(struct told){ TELL, 0, e, v }]; }
- (void)commit:(const id *)orders count:(NSUInteger)n options:(NSNumber *)options
{
    Order *o = orders[0];
    assert(n == 1 && options.intValue == o->number);
    if (self == m4_queue && atomic_load(&in) && atomic_load(&out) <= last) atomic_fetch_add(hg_turns_on() > 1 && !o->turn ? &along : &beside, 1);
    last = atomic_load(&in);
    [self add:(struct told){ HAND, o->number, nil, (u64)o->us, 0, o->slot }];
    if (memory) m4_return_pair((id)memory, (id)o);
    atomic_fetch_add(&handed, 1);
}
- (void)addResidencySet:(NSNumber *)set { [self add:(struct told){ REACH, set.intValue }]; }
- (void)waitForDrawable:(NSNumber *)picture { [self add:(struct told){ PICTURE, picture.intValue }]; }
- (void)signalDrawable:(NSNumber *)picture { [self add:(struct told){ SHOW, picture.intValue }]; }
@end
static _Atomic int shown;
@implementation NSNumber (Picture)
- (void)present { atomic_fetch_add(&shown, 1); }
- (void)presentAfterMinimumDuration:(CFTimeInterval)t { assert(t == 0.005); atomic_fetch_add(&shown, 1); }
@end
static void *gpu(void *arg)
{
    Queue *q = (__bridge Queue *)arg;
    for (;;) {
        const int i = atomic_load(&q->out);
        if (i == atomic_load(&q->in)) { if (atomic_load(&q->stop)) return NULL; usleep(50); continue; }
        const struct told t = q->told[i];
        if (t.kind == WAIT) {
            if (t.event.signaledValue < t.value) atomic_fetch_add(&waited, 1);
            const u64 from = now_ns();              // macOS gives up as well
            while (t.event.signaledValue < t.value && now_ns() - from < 4000000000ull) usleep(20);
        }
        if (t.kind == HAND) { usleep((useconds_t)t.value); leave(t.slot); if (t.done) t.done(nil); }
        if (t.kind == TELL) {
            if (atomic_load(&q->mute)) atomic_fetch_sub(&q->mute, 1);       // this one gets lost
            else t.event.signaledValue = t.value;
        }
        atomic_store(&q->out, i + 1);
    }
}
// The old queue's orders bring their wait and their signal with them.
@interface OldOrder : Order { @public Event *tells; u64 tell; int place; void (^done)(id); }
@end
@implementation OldOrder
- (void)enqueue { place = 1; }
- (void)addCompletedHandler:(id)block { done = [block copy]; }
- (void)commit
{
    Queue *q = old;
    if (needs) [q waitForEvent:(id)needs value:value];
    [q add:(struct told){ HAND, number, nil, (u64)us, 0, slot, done }];
    if (tells) [q signalEvent:tells value:tell];
    atomic_fetch_add(&handed, 1);
}
@end
static id<MTLSharedEvent> m4_handoff_event;
static u64 hg_gives;
static int hf_an(void) { return 1; }
enum { PLACES = 8192 };
static _Atomic int back[PLACES];
static int slot_of[PLACES];                          // where that order is in hf_tab, -1: it found no place
static int place_now = -1;
static int hf_letzter(void) { const int p = place_now; place_now = -1; return p; }
static void hf_zurueck(int place, int yes)
{
    if (place < 0) return;
    assert(atomic_exchange(&back[place], yes) == !yes);
    if (slot_of[place] >= 0) atomic_store(&hf_tab[slot_of[place]].halt, yes);
}
static u64 line_now;
static u64 zt_letzter(void) { const u64 n = line_now; line_now = 0; return n; }
static void zt_zurueck(u64 line, int yes) { if (line) assert(atomic_load(&back[line - 1]) == yes); }       // the same order as above
static os_unfair_lock m4_pool_lock = OS_UNFAIR_LOCK_INIT;
static int m4_pool_n;
static id m4_pool_alloc[64], m4_pool_cb[64];
static u64 m4_ring_trim_ns(void) { return 0; }
static void m4_pool_trim(u64 after, int now) { (void)after; (void)now; }
static _Atomic int tm_now;              // tight-memory.h, checked by tight-memory.sh
static u64 tm_every(u64 usual) { return usual; }
OBJC
    cat "$root/tools/metal/bridge/handoff-gate.h"
    echo 'static _Atomic int stands; static int wk_stands(u64 now) { (void)now; return atomic_load(&stands); }       // as wake.h says it'
    sed -n '/^static void m4_return_pair(/,/^}/p' "$root/tools/macos/metal-bridge.sh"
    # Without made pictures the picture goes over the main queue itself: the two pieces of m4_present_native_impl() that hand it over.
    echo 'static int m4_need_wait_m3, m4_q4_dirty; static u64 m4_handoff_val, m4_pres_done_val, m4_q4_pres_waited, m4_pres_inflight_ov, m4_pres_inflight_ov_parent;'
    echo 'static id<MTLSharedEvent> m4_pres_done_event;'
    sed -n '/^static inline void m4_wait_present_on_q4(/,/^}/p' "$root/tools/macos/metal-bridge.sh"
    echo 'static void picture_on_main(id<MTLDrawable> drawable, id<MTL4CommandBuffer> cb, MTL4CommitOptions *co, int pace_ms) {'
    awk '/^    m4_flush_residency\("present-m4"\);$/ { on = 1; next } on { print } on && /^    }$/ { exit }' "$root/tools/macos/metal-bridge.sh"
    awk '/^        atomic_fetch_add\(&m4_pres_decouple_n, 1\);$/ { near = 1 } near && /^    } else {$/ { on = 1; next } on && /^    }$/ { exit } on { print }' "$root/tools/macos/metal-bridge.sh"
    echo '}'
    cat <<'OBJC'
static pthread_mutex_t submit_lock = PTHREAD_MUTEX_INITIALIZER;
static unsigned seed;
static unsigned any(unsigned n) { return (unsigned)rand_r(&seed) % n; }
static int number, orders;
static struct { int kind, number; void *event; u64 value; } *asked[4];     // what was brought, by queue: main, rays, present, old
static int asks[4];
static id queues[4];
static pthread_t threads[4];
static void ask(int q, int kind, int n, id event, u64 value) { assert(asks[q] < ALL); asked[q][asks[q]++] = (typeof(**asked)){ kind, n, (__bridge void *)event, value }; }
static void wait_for(int q, id e, u64 v) { ask(q, WAIT, 0, e, v); hg_wait(queues[q], e, v); }
static void tell(int q, id e, u64 v) { ask(q, TELL, 0, e, v); hg_tell(queues[q], e, v); }
static int rays, some, left;                         // the next order of the main queue traces rays; any may (one in four); how many behind the last one that did wait too
static Order *make(int q, int us)
{
    Order *o = [Order new];
    o->number = ++number; o->us = us;
    if (!q) {
        if (some && !any(4)) rays = 1;
        if (rays) hg_rays = 1;
        o->turn = rays || left > 0;
        left = rays ? 2 : left > 0 ? left - 1 : 0;
        rays = 0;
    }
    orders++;
    place_now = orders % PLACES;
    line_now = (u64)place_now + 1;
    slot_of[place_now] = o->slot = enter(q);
    ask(q, HAND, number, nil, (u64)us);
    return o;
}
static void hand(int q, int us)
{
    @autoreleasepool {
        hg_hand(queues[q], (id)make(q, us), (id)@(number));
        if (!q && hg_turns_on()) ask(q, TELL, 0, hg_turn, hg_turn_n);
    }
}
static int unlisted;                                 // the next order of the old queue is not in hf_tab, as MetalFX's
static void old_order(int us, id waits, u64 value, u64 gives)
{
    @autoreleasepool {
        OldOrder *o = [OldOrder new];
        o->number = ++number; o->us = us;
        orders++;
        place_now = orders % PLACES;
        line_now = (u64)place_now + 1;
        slot_of[place_now] = o->slot = unlisted ? -1 : enter(2);
        unlisted = 0;
        if (value) { o->needs = waits; o->value = value; ask(3, WAIT, 0, waits, value); }
        ask(3, HAND, number, nil, (u64)us);
        if (gives) { o->tells = (id)m4_handoff_event; o->tell = gives; hg_gives = gives; ask(3, TELL, 0, m4_handoff_event, gives); }
        hg_commit((id)o, value);
    }
}
static void begin(void)
{
    m4_handoff_event = (id)[Event new];
    for (int i = 0; i < 4; i++) {
        Queue *q = [Queue new];
        q->told = calloc(ALL, sizeof *q->told);
        queues[i] = q;
        asked[i] = realloc(asked[i], ALL * sizeof **asked);
        asks[i] = 0;
        pthread_create(&threads[i], NULL, gpu, (__bridge void *)q);
    }
    m4_queue = queues[0]; nq_queue = queues[1]; m4_present_queue = queues[2]; old = queues[3];
    orders = 0;
    waited = early = handed = gone = shown = beside = along = 0;
    rays = left = hg_rays = hg_near = 0;
    hg_late = hg_told = hg_unsaid = 0;
    hg_turn = nil;
    hg_turn_n = 0;
    for (int i = 0; i < 16; i++) hg_open[i].event = nil;
    memset(hg_sent, 0, sizeof hg_sent);              // the events are new ones and begin at 0 again
    memset(hg_given, 0, sizeof hg_given);
}
// Everything comes through within `s` seconds, and each queue was told just what was brought for it, in that order. Returns how many waits were handed over before their time.
static int end(int s)
{
    const u64 from = now_ns();
    for (int i = 0; i < 4; i++) {
        Queue *q = queues[i];
        while (atomic_load(&q->out) < asks[i] && now_ns() - from < (u64)s * 1000000000ull) usleep(200);
        if (atomic_load(&q->out) != asks[i]) printf("queue %d: %d brought, %d handed over, %d done\n", i, asks[i], atomic_load(&q->in), atomic_load(&q->out));
        assert(atomic_load(&q->out) == asks[i] && atomic_load(&q->in) == asks[i]);
    }
    int before = 0;
    usleep(5000);
    assert(!memcmp(&hg_in, &hg_out, sizeof hg_in) && !atomic_load(&bad_order) && atomic_load(&handed) == orders);
    for (int i = 0; i < 4; i++) {
        Queue *q = queues[i];
        assert(!atomic_load(&hg_orders[i]) && !atomic_load(&hg_since[i]));
        for (int k = 0; k < asks[i]; k++) {
            assert(q->told[k].kind == asked[i][k].kind && q->told[k].number == asked[i][k].number && (__bridge void *)q->told[k].event == asked[i][k].event && q->told[k].value == asked[i][k].value);
            before += q->told[k].early;
        }
        atomic_store(&q->stop, 1);
        pthread_join(threads[i], NULL);
        for (int k = 0; k < asks[i]; k++) { q->told[k].event = nil; q->told[k].done = nil; }
        free(q->told);
        q->told = NULL;
        queues[i] = nil;
    }
    for (int i = 0; i < PLACES; i++) assert(!atomic_load(&back[i]));
    for (int i = 0; i < 1000 && atomic_load(&gone) < orders; i++) usleep(200);
    assert(atomic_load(&gone) == orders);           // no order is kept
    return before;
}
OBJC
    timely
    cat <<'OBJC'
// Frames as the bridge makes them, with everything in them that may be or may not be. `lost`: every so many signals one gets lost on its way (0: none). `slow`: now and then an order takes long.
static int drains;                                   // how often the processor found the signal behind all it had handed over to be lost
static void frames(int n, int lost, int slow, int cpu)
{
    Event *vor = [Event new], *nach = [Event new], *pres = [Event new], *shown_e = [Event new], *drain = [Event new], *cut = [Event new];
    u64 h = 0, need = 0, v = 0, w = 0, p = 0, d = 0, c = 0, seen = 0;
    int open = 0;
#define US() ((int)(slow && !any(40) ? 3000 + any(4000) : any(120)))
#define LOSE() do { if (lost && !any((unsigned)lost)) atomic_fetch_add(&((Queue *)queues[any(4)])->mute, 1); } while (0)
#define MAIN() do { if (p >= 2 && seen < p - 1) wait_for(0, shown_e, seen = p - 1); if (need) { wait_for(0, m4_handoff_event, need); need = 0; } hand(0, US()); } while (0)
    for (int f = 0; f < n; f++) {
        for (int open = 41; open > 40;) {           // the game waits for its fences: some frames under way, not any number
            open = 0;
            for (int i = 0; i < 128; i++) open += atomic_load(&hf_tab[i].seit) != 0;
            if (open > 40) usleep(100);
        }
        pthread_mutex_lock(&submit_lock);
        for (unsigned parts = 1 + any(4); parts; parts--) {
            LOSE();
            MAIN();
            if (!any(3)) {                          // a block of ray tracing structures beside it
                if (need) { wait_for(0, m4_handoff_event, need); need = 0; }
                tell(0, vor, ++v);
                wait_for(1, vor, v);
                hand(1, US());
                tell(1, nach, ++w);
                open = 1;
            }
            if (open && !any(2)) { wait_for(0, nach, w); open = 0; }
            if (!any(20)) { tell(0, cut, ++c); wait_for(0, cut, c); }                          // a queue that waits for itself
            if (!any(6)) {                          // MetalFX's upscaler in the middle of the frame
                tell(0, m4_handoff_event, ++h);
                old_order(US(), m4_handoff_event, h, h + 1);
                need = ++h;
            }
            if (cpu && !any(25)) {                  // the processor waits for the GPU, and nobody else gets the lock meanwhile
                MAIN();
                if (open) { wait_for(0, nach, w); open = 0; }
                tell(0, drain, ++d);
                const u64 began = now_ns();
                const int came = hg_drained((id)drain, d, 5000000000ull);
                assert(came == 1 || (came == 2 && atomic_load(&hf_fehler_n) && (lost || atomic_load(&hg_late))) || (lost && !atomic_load(&hf_fehler_n)));
                if (came == 2) { drains++; assert(now_ns() - began >= HG_LOST); }
            }
        }
        if (open && !any(3)) { wait_for(0, nach, w); open = 0; }
        const unsigned way = any(8);
        if (way < 4) {                              // the picture on the old queue, often with a made one ahead of it
            tell(0, m4_handoff_event, ++h);
            if (any(3)) { old_order(US(), m4_handoff_event, h, 0); old_order(US(), nil, 0, h + 1); }
            else old_order(US(), m4_handoff_event, h, h + 1);
            need = ++h;
        } else if (way < 6) @autoreleasepool {      // or on the main queue itself: it waits for the old one and for the last picture, then for the next of the window, and shows it behind the order
            m4_pres_done_event = (id)shown_e; m4_pres_done_val = p; m4_q4_pres_waited = seen;
            m4_need_wait_m3 = need != 0; m4_handoff_val = need;
            if (need) ask(0, WAIT, 0, m4_handoff_event, need);
            if (seen < p) ask(0, WAIT, 0, shown_e, p);
            ask(0, PICTURE, f + 1, nil, 0);
            Order *const o = make(0, US());
            picture_on_main((id)@(f + 1), (id)o, (id)@(number), f & 1 ? 5 : 0);
            if (hg_turns_on()) ask(0, TELL, 0, hg_turn, hg_turn_n);
            ask(0, SHOW, f + 1, nil, 0);
            need = 0; seen = p;
        } else {                                    // or on a queue of its own
            tell(0, pres, ++p);
            wait_for(2, pres, p);
            ask(2, PICTURE, f + 1, nil, 0); hg_picture(queues[2], (id)@(f + 1));
            hand(2, US());
            ask(2, SHOW, f + 1, nil, 0); hg_show(queues[2], (id)@(f + 1), f & 1 ? 5 : 0);
            tell(2, shown_e, p);
        }
        if (!any(50)) { ask(0, REACH, f, nil, 0); hg_reach(queues[0], (id)@(f)); }
        pthread_mutex_unlock(&submit_lock);
        if (!any(3)) usleep(any(1500));
        if (!any(60)) usleep(8000);                 // all of it comes to rest: then nothing takes the long way
    }
}
// Many frames in any order there is, and then with signals that get lost.
static void many(void)
{
    int all = 0;
    for (int round = 0; round < 6; round++) {
        begin();
        hf_fehler_n = round & 1;                // there has been an error some time ago: nothing is taken for lost that is not
        atomic_store(&deaf, round == 2);        // macOS wakes nobody: it is found by looking
        frames(round == 2 ? 80 : 160, 0, round & 1, 1);
        // Not one wait was handed over ahead of its value but after the limit, and then not one lasted on the GPU. A value may come right after the limit: too late for the bridge, in time for the queue.
        const int before = end(30), late = (int)atomic_load(&hg_late);
        if (before > late || (!late && atomic_load(&waited))) printf("round %d: %d early, %d after the limit, %d lasted on the GPU\n", round, before, late, atomic_load(&waited));
        assert(before <= late && (late || (!atomic_load(&waited) && !atomic_load(&hg_told) && !drains)));
        assert(!hg_turns_on() || late || !atomic_load(&beside));                             // with turns not one lay behind another
        all += orders;
    }
    atomic_store(&deaf, 0);
    // Signals get lost. Without an error nothing hangs, the order stays, and only what was over the limit went ahead of its value. With one they are told, and not one wait goes ahead.
    int with[2], ahead = 0;
    u64 told = 0, took = 0;
    for (int error = 0; error < 2; error++) {
        begin();
        hf_fehler_n = error;
        const u64 since = now_ns();
        frames(error ? 120 : 40, 25, 1, error);
        const int before = end(120), late = (int)atomic_load(&hg_late);
        if (error && (before || late)) printf("%d went ahead, %d after the limit, %llu told\n", before, late, (unsigned long long)atomic_load(&hg_told));
        assert(error ? !before && !late && !atomic_load(&waited) && atomic_load(&hg_told) : before <= late && !atomic_load(&hg_told));
        assert(!hg_turns_on() || late || !atomic_load(&beside));
        with[error] = orders;
        if (error) { told = atomic_load(&hg_told); took = now_ns() - since; } else ahead = before;
    }
    printf("ok: WINMAC_M4_HANDOFF_GATE=2%s (%d orders in any order; %d more with lost signals, %d waits went ahead then; %d with lost signals after an error, %llu and %d for the processor were told, none went ahead, %.1f s)\n",
           hg_turns_on() > 1 ? " WINMAC_M4_TURNS=2" : hg_turns_on() ? " WINMAC_M4_TURNS=1" : "", all, with[0], ahead, with[1], (unsigned long long)told, drains, took / 1e9);
}
// WINMAC_M4_TURNS=2: only an order with programs that trace rays, and the two behind it, wait for the one before them.
static void near_rays(void)
{
    begin();
    Queue *q = m4_queue;
    hand(0, 20000); hand(0, 20000);                  // none that traces rays: at once, one behind the other
    assert(atomic_load(&q->in) == 4 && !hg_there[HG_MAIN] && atomic_load(&along) == 1);
    rays = 1;
    for (int i = 0; i < 5; i++) hand(0, 20000);      // the first waits for both, the next two each for the one before; the last two only stay behind those
    assert(atomic_load(&q->in) == 4 && atomic_load(&hg_orders[HG_MAIN]) == 5);
    assert(!end(5) && !atomic_load(&beside) && atomic_load(&along) == 3 && !atomic_load(&hg_late) && !atomic_load(&hg_told));

    begin();                                         // a block for the other queue, handed over while an order with rays is still being made, does not take its mark away
    q = m4_queue;
    hand(0, 20000);
    hg_rays = rays = 1;
    hand(1, 0);
    assert(hg_rays);
    hand(0, 0);
    assert(atomic_load(&q->in) == 2 && atomic_load(&hg_orders[HG_MAIN]) == 1 && atomic_load(&((Queue *)nq_queue)->in) == 1);
    assert(!end(5) && !atomic_load(&beside) && !hg_rays);

    begin();                                         // rays again right behind rays: the count begins anew
    for (int i = 0; i < 6; i++) { rays = i == 1 || i == 3; hand(0, 10000); }
    assert(!end(5) && !atomic_load(&beside) && !atomic_load(&along));

    begin();                                         // the trial goes from this way to none, to all and back
    q = m4_queue;
    hand(0, 20000);
    hg_turns_set(0);
    rays = 1; hand(0, 0);
    assert(atomic_load(&q->in) == 3);
    hg_turns_set(1);
    left = 0; hand(0, 20000); hand(0, 0);
    assert(atomic_load(&q->in) == 3);
    assert(hg_through(1000000000ull));
    hg_turns_set(2);
    usleep(5000);
    left = hg_near = 0;
    hand(0, 20000); hand(0, 0);
    assert(atomic_load(&q->in) == asks[0]);
    assert(!end(5) && !atomic_load(&hg_late));
    some = 1;                                        // for the frames that come next
}
// Two orders of the main queue are lost one after the other, and the second came to the GPU only after the first error: that is one that was refused. The queue runs on, but what came behind that order is
// lost too: the signal that a block of the second queue waits for. The main queue waits for the block. If that wait went to the GPU now, it would hold up the next order there, the GPU would never be
// through with all it got, and nothing would be taken for lost: the picture stood still for four to seven seconds. It stays here, and all goes on as soon as the lost signal is told.
static void two_lost(void)
{
    for (int refused = 1; refused < HG_CLOSED; refused++) {
        begin();
        hf_fehler_ns = 6; hf_fehler_n = 1; hf_abgewiesen = refused;
        Event *const ahead = [Event new], *const behind = [Event new];
        ((Queue *)m4_queue)->mute = hg_turns_on() ? 2 : 1;      // with turns there is one more signal behind it
        const u64 from = now_ns();
        hand(0, 5000);
        tell(0, ahead, 1);
        wait_for(1, ahead, 1); hand(1, 1000); tell(1, behind, 1);
        wait_for(0, behind, 1); hand(0, 1000);
        const int before = end(20);
        if (before || atomic_load(&waited) || atomic_load(&hg_late) || atomic_load(&hg_told) != 1 || now_ns() - from > 1000000000ull) {
            printf("%d refused: %d went ahead of their value, %d after the limit, %d told, %.0f ms\n", refused, before, (int)atomic_load(&hg_late), (int)atomic_load(&hg_told), (now_ns() - from) / 1e6);
            failed(__LINE__, "two lost orders in a row");
        }
    }
    hf_fehler_ns = hf_fehler_n = hf_abgewiesen = 0;
}
static void *goes_on(void *arg) { usleep(100000); atomic_store(&stands, 0); return arg; }
static void *nothing(void *arg) { return arg; }
// WINMAC_M4_TURNS: an order goes to the main queue when the one before it is done, and not sooner.
static void take_turns(void)
{
    Queue *q;
    begin();
    q = m4_queue;
    const u64 since = now_ns();
    hand(0, 60000);                                  // nothing before it: at once, on this thread
    assert(atomic_load(&q->in) == 2 && !hg_there[HG_MAIN]);
    hand(0, 0); hand(0, 0);                          // the other queues do not notice
    hand(1, 0); old_order(0, nil, 0, 0);
    usleep(20000);
    assert(atomic_load(&q->in) == 2 && atomic_load(&hg_orders[HG_MAIN]) == 2 && atomic_load(&((Queue *)nq_queue)->in) == 1 && atomic_load(&((Queue *)old)->in) == 1);
    assert(hg_through(1000000000ull) && now_ns() - since >= 60000000ull && now_ns() - since < 160000000ull);
    assert(!end(5) && !atomic_load(&beside) && !atomic_load(&hg_late) && !atomic_load(&hg_told));

    begin();                                         // the trial turns it off and on again while the game runs
    q = m4_queue;
    hand(0, 60000);
    hg_turns_set(0);
    hand(0, 0);
    assert(atomic_load(&q->in) == 3 && atomic_load(&beside) == 1);      // at once, behind the first
    hg_turns_set(1);
    hand(0, 0);
    assert(atomic_load(&q->in) == 3);
    assert(!end(5) && !atomic_load(&hg_late));

    for (int error = 0; error < 2; error++) {        // the signal of a turn gets lost. That the order before is back says the same: the next one goes at once, whether there was an error or not
        begin();
        hf_fehler_n = error;
        q = m4_queue;
        q->mute = 1;
        const u64 from = now_ns();
        hand(0, 20000); hand(0, 50000); hand(0, 0);
        assert(hg_through(1000000000ull));
        const u64 took = now_ns() - from;
        assert(atomic_load(&hg_unsaid) == 1 && !atomic_load(&hg_told) && !atomic_load(&hg_late) && !atomic_load(&beside) && took >= 70000000ull && took < 70000000ull + HG_LIMIT);
        assert(!end(5) && !hg_lasting(nil, 0));
    }

    begin();                                         // the signal gets lost, and nobody knows whether the order is back, for the list had no room lately: the next one goes after three seconds
    q = m4_queue;
    q->mute = 1;
    hf_ohne = hf_nr + 1;
    const u64 blind = now_ns();
    hand(0, 0); hand(0, 0);
    assert(hg_through(2 * HG_LONG) && now_ns() - blind >= HG_LONG && atomic_load(&hg_late) == 1 && !atomic_load(&hg_unsaid));
    hf_ohne = 0;
    assert(!end(5));

    begin();                                         // the order before takes longer than three seconds: the next one waits for it all the same
    q = m4_queue;
    hand(0, (int)(HG_LONG / 1000 * 3 / 2)); hand(0, 0);
    assert(hg_through(2 * HG_LONG) && !atomic_load(&hg_late) && !atomic_load(&beside) && !end(5));

    begin();                                         // but if there has been an error since, its report may be lost: then the next one goes after three seconds, though not while the chip stands
    q = m4_queue;
    hf_fehler_bis = hf_nr + 1;
    stands = 1;
    const u64 stood = now_ns();
    hand(0, (int)(HG_LONG / 1000 * 3)); hand(0, 0);
    usleep((useconds_t)(HG_LONG / 1000 * 3 / 2));
    assert(atomic_load(&q->in) == 2 && !atomic_load(&hg_late));
    stands = 0;                                      // it goes on: from here on it has its three seconds anew
    const u64 loose = now_ns();
    assert(hg_through(2 * HG_LONG) && now_ns() - loose >= HG_LONG * 9 / 10 && now_ns() - stood < HG_LONG * 3 && atomic_load(&hg_late) == 1 && atomic_load(&beside) == 1);
    hf_fehler_bis = 0;
    assert(!end(5));

    // The processor's own waits (WINMAC_DRAIN_BEFORE without ":cut"): the time in which the chip stands does not count, but for 11 s at most (2).
    hf_fehler_n = 0;
    for (int way = 0; way < 2; way++) for (int how = 0; how < 3; how++) {
        Event *const e = [Event new];
        pthread_t th;
        stands = how;
        const u64 since = now_ns();
        pthread_create(&th, NULL, how == 1 ? goes_on : nothing, NULL);
        assert(!(way ? hg_waited((id)e, 1, 30000000) : hg_drained((id)e, 1, 30000000)));
        const u64 took = now_ns() - since;
        pthread_join(th, NULL);
        assert(took >= (how == 1 ? 125000000 : 30000000) && took < 300000000);
    }
    stands = 0;

    begin();                                         // macOS runs nothing more of the main queue: nothing is kept for it
    q = m4_queue;
    hf_fehler_ns = 6; hf_abgewiesen = 1;             // one that came back after an error does not say that yet, and here all of them keep their turn
    hand(0, 20000); hand(0, 0);
    assert(hg_through(1000000000ull) && !atomic_load(&beside));
    while (atomic_load(&q->out) != asks[0]) usleep(100);
    hf_abgewiesen = HG_CLOSED;
    const u64 closed = now_ns();
    hand(0, 100000); hand(0, 0); hand(0, 0);
    assert(hg_through(400000000ull) && now_ns() - closed < 50000000ull && atomic_load(&beside) == 2 && !atomic_load(&hg_late));
    hf_fehler_ns = hf_abgewiesen = hf_fehler_n = 0;
    assert(!end(5));

    // What it costs, by the reports of the GPU (milliseconds after `t`). Only the time in which nothing at all ran counts, and only for an order that was ready.
    assert(atomic_load(&zt_auch) == hg_ran);
    u64 line = 1000;
    double t = 5000;
#define RAN(queue, from, to) hg_ran(queue, ++line, t + (from) * 1e-3, t + (to) * 1e-3, 0)
#define READY(at) do { atomic_store(&hg_ready[(line + 1) & 127].from, (u64)((t + (at) * 1e-3) * 1e9)); atomic_store(&hg_ready[(line + 1) & 127].line, line + 1); } while (0)
#define LATER() do { t += 100; for (int i = 0; i < HG_LATER; i++) RAN(2, i, i + .5); t += 100; } while (0)
#define COST(orders, ms) do { LATER(); const double sum = hg_cost.sum / 1e6; if (hg_cost.n != orders || sum < ms - .002 || sum > ms + .002) { printf("line %d: %d orders, %.3f ms\n", __LINE__, (int)hg_cost.n, sum); exit(1); } \
        hg_cost.n = hg_cost.sum = 0; } while (0)
    hg_cost.n = hg_cost.sum = hg_cost.left = 0;
    RAN(0, 0, 5); READY(2); RAN(0, 5.2, 9); COST(1, .2);                          // from the end of the one before to its begin
    RAN(0, 0, 5); READY(5.1); RAN(0, 5.2, 9); COST(1, .1);                        // it was ready only later
    RAN(0, 0, 5); RAN(0, 7, 9); COST(0, 0);                                       // it did not wait for a turn: nothing was there to be done
    RAN(0, 0, 5); RAN(1, 3, 5.5); READY(2); RAN(0, 5.2, 9); COST(1, 0);           // a block ran meanwhile
    RAN(0, 0, 5); READY(2); RAN(0, 6, 9); RAN(1, 5.1, 5.4); RAN(2, 5.3, 5.6); RAN(2, 5.9, 8); COST(1, .4);     // others for a part of it, some reported later: before, between and up to its begin
    RAN(0, 0, 5); READY(2); RAN(0, 90, 95); COST(0, 0);                           // a standstill is none of its cost
    assert(hg_cost.left == 1);
    hg_ran(0, ++line, 0, 0, 1);                                                   // no times
    RAN(0, 0, 5); READY(2); hg_ran(0, ++line, t + .0052, t + .009, 1); COST(0, 0);        // a lost order: its times say nothing
    for (int i = 0; i < 300; i++) { RAN(0, 0, 5); READY(2); RAN(0, 5.2, 9); t += .02; }   // many, and none is counted twice or left out but the last few
    COST(300, 60);
    for (int off = 0; off < 2; off++) {              // once a minute it is said, by the picture. 1: the trial turned the turns off in between, and those pictures do not count
        const int on = hg_turns_on();
        hg_cost.told = now_ns() - HG_MINUTE;
        hg_cost.n = 800; hg_cost.sum = 96000000; hg_cost.most = 610000; hg_cost.left = 0;
        hf_bild += 100 - 70 * off;
        if (off) { hg_turns_set(0); hf_bild += 900; hg_turns_set(0); hg_turns_set(on); hf_bild += 70; }
        char *text = NULL;
        size_t size = 0;
        FILE *const before = stderr;
        stderr = open_memstream(&text, &size);
        RAN(0, 0, 5); RAN(0, 5, 9);
        fclose(stderr);
        stderr = before;
        if (!strstr(text, "for 0.96 ms a picture the GPU had nothing to do") || !strstr(text, "(8.0 orders a picture waited for their turn, 0.12 ms each, 0.61 ms at most; 100 pictures, 0 standstills left out)\n") || strchr(text, '\n')[1]) {
            printf("line %d: way %d: %s", __LINE__, off, text);
            exit(1);
        }
        free(text);
        assert(!hg_cost.n && !hg_cost.sum && !hg_cost.pictures && hg_turns_on() == on);
    }
}
// Something of the processor's between a wait and what comes behind it (hg_call): when, on which thread, and what the queue had got by then.
static struct { int n, there, got; pthread_t on; } called[8];
static void notes(void *with, int there)
{
    typeof(*called) *const c = with;
    c->n++; c->there = there; c->got = atomic_load(&((Queue *)m4_queue)->in); c->on = pthread_self();
}
static void between(int on)
{
    memset(called, 0, sizeof called);
    begin();
    Queue *const q = m4_queue;
    Event *const e = [Event new];
    // Its wait is over already and nothing is in the row: at once, on this thread.
    hand(0, 0); tell(0, e, 1);
    e.signaledValue = 1;
    wait_for(0, e, 1);
    hg_call(m4_queue, (id)e, 1, notes, &called[0]);
    assert(called[0].n == 1 && called[0].there && called[0].on == pthread_self() && called[0].got == atomic_load(&q->in));
    // Behind waits that are not over: each at its place, when the queue has got all in front of it and nothing of what is behind it.
    wait_for(0, e, 5); hg_call(m4_queue, (id)e, 5, notes, &called[1]); hand(0, 0);
    wait_for(0, e, 7); hg_call(m4_queue, (id)e, 7, notes, &called[2]); hg_call(m4_queue, (id)e, 7, notes, &called[3]); hand(0, 0);
    const int early = atomic_load(&q->in);
    usleep(20000);
    if (on) {
        assert(early == 3 && !called[1].n && !called[2].n && atomic_load(&q->in) == 3);
        e.signaledValue = 5; usleep(20000);
        assert(called[1].n == 1 && called[1].there && called[1].got == 4 && called[1].on != pthread_self() && !called[2].n && atomic_load(&q->in) == 5);
        e.signaledValue = 7;
        assert(hg_through(1000000000ull));
        assert(called[2].n == 1 && called[3].n == 1 && called[2].there && called[3].there && called[2].got == 6 && called[3].got == 6 && atomic_load(&q->in) == 7);
    } else {                                         // nothing is held back: it comes at once, and is told that the value is not there
        for (int i = 1; i < 4; i++) assert(called[i].n == 1 && !called[i].there);
        e.signaledValue = 7;
    }
    assert(!end(5) == on && !atomic_load(&hg_late));       // without the gate the queue got its waits before their time
    if (!on) return;
    // The value does not come. After the limit the wait goes to the GPU, and what is behind it goes on: it is told so.
    begin();
    Event *const never = [Event new];
    wait_for(0, never, 3); hg_call(m4_queue, (id)never, 3, notes, &called[4]); hand(0, 0);
    assert(hg_through(2 * HG_LONG) && called[4].n == 1 && !called[4].there && atomic_load(&hg_late) == 1);
    never.signaledValue = 3;
    end(5);
}
int main(int argc, char **argv)
{
    @autoreleasepool {
        seed = argc > 1 ? (unsigned)atoi(argv[1]) : 1;
        const int on = hg_mode() == 2;
        const char *const turns = getenv("WINMAC_M4_TURNS");
        assert(hg_turns_on() == (on && turns ? atoi(turns) : 0));
        if (hg_turns_on() > 1) { near_rays(); two_lost(); many(); assert(atomic_load(&along) > 0); return 0; }
        if (hg_turns_on()) { take_turns(); two_lost(); many(); return 0; }
        // One by one. Nothing in front and nothing to wait for: at once, on this thread.
        begin();
        Event *e = [Event new];
        hand(0, 0); tell(0, e, 1);
        assert(atomic_load(&((Queue *)m4_queue)->in) == 2 && !hg_there[HG_MAIN]);
        e.signaledValue = 1;
        wait_for(0, e, 1);
        hand(0, 0);
        assert(atomic_load(&((Queue *)m4_queue)->in) == 4 && !hg_there[HG_MAIN]);
        // A wait that is not over stays here with all behind it, and the other queues do not notice.
        wait_for(0, e, 5); hand(0, 0); tell(0, m4_handoff_event, 1); old_order(0, m4_handoff_event, 1, 2); hand(1, 0);
        usleep(20000);
        assert(atomic_load(&((Queue *)m4_queue)->in) == (on ? 4 : 7) && atomic_load(&((Queue *)nq_queue)->in) == 1);
        if (on) {
            assert(atomic_load(&hg_orders[HG_MAIN]) == 1 && atomic_load(&hg_orders[HG_OLD]) == 1 && atomic_load(&hg_since[HG_MAIN]) && atomic_load(&hg_for[HG_MAIN]) == 5 && atomic_load(&hg_at[HG_MAIN]) == 1);
            const int p = (orders - 2) % PLACES;
            assert(atomic_load(&back[p]) == 1 && atomic_load(&back[p + 1]) == 1 && !atomic_load(&back[p + 2]));
        }
        const u64 then = now_ns();
        e.signaledValue = 5;
        while (atomic_load(&((Queue *)old)->out) < 3 && now_ns() - then < 1000000000ull) usleep(50);
        assert(now_ns() - then < 100000000ull);
        // An order comes back before its commit has returned. On this thread its pair may be used again, for nobody else makes a new order meanwhile. On the gate's it may not.
        Event *go = [Event new];
        for (int held = 0; held <= on; held++) {
            memory = [Memory new];
            if (held) wait_for(0, go, 1);
            hand(0, 0);
            assert(m4_pool_n == !held && memory->resets == !held);
            if (held) go.signaledValue = 1;
            assert(hg_through(1000000000ull) && atomic_load(&handed) == orders && m4_pool_n == !held && memory->resets == !held && !atomic_load(&hg_handing[HG_MAIN]));
            m4_pool_n = 0;
            m4_pool_alloc[0] = m4_pool_cb[0] = nil;
        }
        memory = nil;
        assert(end(5) == 2 - hg_mode());
        between(on);
        if (!on) { printf("ok: WINMAC_M4_HANDOFF_GATE=%d, the queues of Metal 4 get all of it at once\n", hg_mode()); return 0; }

        // macOS runs nothing more of the main queue: nothing is kept for it.
        begin();
        hf_fehler_ns = 6;
        assert(!hg_refused());                      // one error alone does not say so
        hf_abgewiesen = HG_CLOSED - 1;              // nor do three orders after it that come back with one as well
        assert(!hg_refused());
        hf_abgewiesen = HG_CLOSED;                  // but the fourth does
        const u64 closed = now_ns();
        wait_for(0, e, 6); hand(0, 0); wait_for(0, e, 7); hand(0, 0);
        assert(hg_through(400000000ull) && now_ns() - closed < 200000000ull && !atomic_load(&hg_late));
        e.signaledValue = 7;
        assert(end(5) == 2);
        assert(hg_refused());
        hf_abgewiesen = 0;                          // it goes on after all: from here on as before
        assert(!hg_refused());

        // The value does not come: after the limit it lasts on the GPU, as without the switch, and what is behind it stays behind it. (One of the two rows gives up first. For the other one the GPU then
        // has an order that waits there: at the latest after HG_LONG it gives up as well.)
        begin();
        const u64 from = now_ns();
        wait_for(0, e, 8); hand(0, 0); tell(0, m4_handoff_event, 1);
        old_order(0, m4_handoff_event, 1, 2);
        assert(!hg_through(HG_LIMIT / 4) && hg_through(HG_LONG * 2) && now_ns() - from >= HG_LIMIT);
        usleep(3000);
        assert(atomic_load(&hg_late) >= 1 && atomic_load(&((Queue *)m4_queue)->out) == 0 && !m4_handoff_event.signaledValue);
        while (atomic_load(&hg_out[HG_OLD]) != atomic_load(&hg_in[HG_OLD]) && now_ns() - from < 5000000000ull) usleep(200);
        assert(atomic_load(&hg_late) == 2 && now_ns() - from < HG_HANGS);
        e.signaledValue = 8;
        assert(end(5) >= 1);

        // An order of the main queue hangs, and the wake-ups come back all the same (nobody says that the chip stands). Neither the order of the old queue, which waits for what comes behind it, nor what
        // the main queue is to wait for behind that goes there before it is over (0). But after the usual time if there has been an error since, for its report may be lost (1), and in the end (2).
        for (int how = 0; how < 3; how++) {
            begin();
            const u64 at = now_ns(), most = how == 1 ? HG_LONG : HG_HANGS;
            hand(0, (int)((how == 2 ? HG_HANGS + 2 * HG_LONG : HG_LONG * 7 / 4) / 1000));
            if (how == 1) hf_fehler_bis = hf_nr;
            tell(0, m4_handoff_event, 1);
            old_order(0, m4_handoff_event, 1, 2);
            wait_for(0, m4_handoff_event, 2); hand(0, 0);
            if (how) {
                while (atomic_load(&hg_late) < 2 && now_ns() - at < 5000000000ull) usleep(200);
                assert(now_ns() - at >= most && now_ns() - at < most + HG_LONG + 100000000ull && !m4_handoff_event.signaledValue);
            }
            const int before = end(5), late = (int)atomic_load(&hg_late);
            if (before != (how ? 2 : 0) || late != before) { printf("way %d: %d went ahead of their value, %d after the limit\n", how, before, late); failed(__LINE__, "an order of the main queue hangs"); }
            hf_fehler_bis = 0;
        }

        // As long as the GPU works on something nothing is handed over: an M4 stands for up to 0.8 s in an order that it loses.
        for (int never = 0; never < 2; never++) {
            begin();
            const u64 v = e.signaledValue + 1;
            hand(1, never ? 700000 : 200000);       // the second queue's, 200 ms: more than three times the limit. Or longer than anything is waited for
            const u64 since = now_ns();
            wait_for(0, e, v); hand(0, 0);
            assert(!hg_through(180000000ull) && !atomic_load(&hg_late));
            if (never) assert(hg_through(HG_LONG * 2) && now_ns() - since >= HG_LONG && now_ns() - since < HG_LONG + 100000000ull && atomic_load(&hg_late) == 1);
            else assert(!hg_through(HG_LIMIT * 3 / 4) && hg_through(HG_LIMIT * 2) && atomic_load(&hg_late) == 1);      // it is done, and half a second later still no value (here HG_LIMIT)
            e.signaledValue = v;
            assert(end(5) == 1 && !atomic_load(&hg_told));
        }
        for (int error = 0; error < 2; error++) {   // The long one is MetalFX's, which the list does not have: it is counted all the same, and after an error its value is late, not lost.
            begin();
            hf_fehler_n = error;
            tell(0, m4_handoff_event, 1);
            unlisted = 1;
            old_order(200000, m4_handoff_event, 1, 2);
            wait_for(0, m4_handoff_event, 2); hand(0, 0);
            assert(!hg_through(180000000ull) && hg_through(1000000000ull) && !atomic_load(&hg_late) && !atomic_load(&hg_told) && !end(5) && !atomic_load(&waited));
        }
        hf_fehler_n = 0;
        {   // It comes just as the long order is done: nobody has given up meanwhile.
            begin();
            const u64 v = e.signaledValue + 1;
            hand(1, 200000); tell(1, e, v);
            wait_for(0, e, v); hand(0, 0);
            assert(hg_through(1000000000ull) && !atomic_load(&hg_late) && !end(5) && !atomic_load(&waited));
        }

        // After an error of the GPU. The main queue's signal for the older one got lost, and it waits for that one itself: the lost one is told, and nothing else, and the rest goes its way.
        for (int which = 0; which < 5; which++) {
            begin();
            hf_fehler_n = which != 1;               // 1: there has been no error. Then a value is late, not lost
            Event *const e2 = [Event new];
            ((Queue *)queues[which == 4 ? 3 : 0])->mute = which == 3 ? 0 : 1;
            if (which == 3) wait_for(0, e2, 1);     // 3: the signal has not been handed over yet, for the main queue waits for something else itself
            tell(0, m4_handoff_event, 1);
            old_order(0, m4_handoff_event, 1, 2);
            wait_for(0, m4_handoff_event, 2); hand(0, 0);
            if (which == 2) hand(1, 150000);        // 2: the second queue still has work. It could be that one's
            const u64 since = now_ns();
            if (which == 1 || which == 3) {
                assert(!hg_through(HG_LIMIT * 3 / 4) && !atomic_load(&hg_told) && !m4_handoff_event.signaledValue);
                for (int i = 0; i < 4000 && !atomic_load(&hg_late); i++) usleep(500);
                usleep(HG_LOST * 3 / 1000);         // and not after that either: the main queue stands in its wait now, and the signal behind it is not lost
                assert(!atomic_load(&hg_told) && atomic_load(&hg_late) >= 1);
                e2.signaledValue = 1;
                if (which == 1) m4_handoff_event.signaledValue = 1;
                assert(end(5) >= 1);
                continue;
            }
            assert(hg_through(1000000000ull) && now_ns() - since >= (which == 2 ? 150000000ull : HG_LOST) && now_ns() - since < 400000000ull);
            // (4: it is the older queue's own signal that got lost, the one the main queue waits for.)
            assert(!end(5) && atomic_load(&hg_told) == 1 && !atomic_load(&hg_late) && !atomic_load(&waited) && m4_handoff_event.signaledValue == 2);
        }

        // The processor waits for the main queue (WINMAC_DRAIN_BEFORE), and the signal gets lost: with an error over soon after the GPU is through, but not before; without one at the limit.
        for (int which = 0; which < 3; which++) {
            begin();
            hf_fehler_n = which != 2;
            Event *const drain = [Event new];
            hand(0, 60000);                         // what the wait is for
            if (which == 1) { hand(1, 190000); wait_for(0, e, e.signaledValue + 1); }       // 1: the signal is held back here, for something else
            ((Queue *)m4_queue)->mute = which != 1;
            tell(0, drain, 1);
            const u64 began = now_ns();
            const int came = hg_drained((id)drain, 1, 200000000ull);
            const u64 held = now_ns() - began;
            if (which == 0) assert(came == 2 && held >= 55000000ull + HG_LOST && held < 190000000ull);
            else assert(came == 0 && held >= 200000000ull);
            if (which == 1) { e.signaledValue++; assert(hg_drained((id)drain, 1, 1000000000ull) == 1); }
            assert(end(5) == 0);
        }
        hf_fehler_n = 0;

        two_lost();
        many();
    }
    return 0;
}
OBJC
} > "$tmp/rows.m"

clang -Wall -Wno-unused-function -Wno-incomplete-implementation -fobjc-arc -mmacosx-version-min=26.0 \
    -framework Foundation -framework Metal "$tmp/check.m" -o "$tmp/check"
run "$tmp/check" off
run WINMAC_M4_HANDOFF_GATE=1 "$tmp/check"
clang -Wall -Wno-unused-function -Wno-incomplete-implementation -Wno-objc-protocol-method-implementation -Wno-unguarded-availability-new -fobjc-arc -mmacosx-version-min=26.0 -DHG_LIMIT=60000000ull -DHG_LONG=400000000ull -DHG_LOST=20000000ull -DHG_HANGS=900000000ull \
    -framework Foundation -framework Metal "$tmp/rows.m" -o "$tmp/rows"
for seed in ${SEEDS:-1 2}; do run WINMAC_M4_HANDOFF_GATE=2 "$tmp/rows" "$seed" 2> /dev/null; done
for seed in ${SEEDS:-1 2}; do for turns in 1 2; do run WINMAC_M4_HANDOFF_GATE=2 WINMAC_M4_TURNS=$turns "$tmp/rows" "$seed" 2> /dev/null; done; done
run WINMAC_M4_HANDOFF_GATE=1 WINMAC_M4_TURNS=1 "$tmp/rows" 2> /dev/null    # it needs 2: as without it
run "$tmp/rows"
