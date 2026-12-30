// handoff-gate.h: no queue waits on the GPU for another one; an order goes there when all it waits for is there. Included by metal-bridge.sh behind m4_finish_m3_handoff().
//
// The game's work runs on two queues of Metal 4, the picture, a made picture and MetalFX's upscaler on the old queue, and events let them take turns: the picture waits for the
// frame, the next frame for the picture. All of them used to wait on the GPU, and now and then they do not come loose again: the GPU has nothing to do, an order of the old queue
// lies there although the event has come, and only four seconds later, when macOS gives up on the wait of the other queue, it goes on. Seen on an M4 Max, an M5 Pro, an M5 and an M6.
//
// WINMAC_M4_HANDOFF_GATE=1 (unset: off) holds back the orders of the old queue only: such an order takes its place in the queue at once, so that the order of things stays what it
// was, but it is committed only when the event has come as far as it waits for. That was not enough: an M5 stood still six times in 36 minutes with it. Each time the event was there and the
// order of the old queue with the GPU, while the main queue already waited on the GPU for the end of that order. macOS reports the last order before a wait of its queue only when that wait
// is over (measured), so an open wait of a Metal 4 queue holds up its news, and that an order of another queue may begin now seems to get lost with them (assumed, not proven).
//
// WINMAC_M4_HANDOFF_GATE=2: that wait is not there any more either. What each queue gets (waits, signals, orders, what belongs to a drawable) keeps its order. As long as nothing in front of it
// waits, the thread that brings it hands it over itself, as ever. A wait whose value has not come yet, and all behind it, stays in a row here, one row for each queue, until the value is there.
// Every wait is still given to its queue, ahead of what it is there for; it is only over already. Nothing is let through that was held up before. If a value does not come, its wait is handed over all
// the same and lasts on the GPU as it did without the switch: when the GPU has had nothing to do for half a second (HG_LIMIT), or after three seconds in which it still works on something (HG_LONG).
// While an order of the wake-ups is out (wake.h) the chip stands, whatever it is handed. That time does not count for either limit, for 11 s at most (WK_LONGEST): macOS lets go after 10.0 s and the brake
// ends the game after 12. In the log of an M4 Max a wait went to the GPU after 3 s of such a standstill, and a made picture was lost with it.
// The wake-ups may come back although an order of the main queue hangs. So the time in which that queue still does one does not count either (hg_works): what is waited for comes behind it, or not at all.
// All twelve orders of the old queue that were lost in the logs of players had been handed over like that, into a chip that hung, and after two of them that queue never did anything again (wake.h).
// One wait stays there: for the next picture of the window (HG_PICTURE). The display ends that one, no queue of ours. If the game ever stands still again without made pictures, look there first.
//
// When the GPU loses an order. On an M3 and M4 it stands in the lost one for 0.1 to 0.8 s before macOS ends that (read in ten logs of players). It used to be half a second here whatever the GPU did: so in
// the long ones of these the waits went to the GPU after all, just before the error came. What an open wait of the main queue does then was seen on an M4 Pro and an M4 Max. Of what stood behind the lost
// order in the queue macOS dropped a signal too, the older queue waited for that one, and the main queue for the older one, with the picture frozen for 4.9 s; then macOS had closed the main queue. So now
// nothing is handed over while an order is still with the GPU. And a signal that a queue got, that has not come although all the GPU got is back, and that after an error, is a lost one (hg_lost): what it
// was to say is true, and it is told here. But not while a wait that was handed over without its value lasts on the GPU: what came behind that one is not lost, it is not its turn yet.
//
// One kind of step is for no queue at all: something the processor has to do when a wait is over and before what comes behind it is handed over (hg_call). It keeps its place in the row like the others.
// group-check.h reads there how many groups a program is told to run.
//
// Each row has a thread of its own, so none holds up another. It waits for the event itself, and reads it every HG_LOOK all the same, should macOS forget to wake it. It takes none of the bridge's
// locks. So whoever waits on the processor while holding submit_lock (WINMAC_DRAIN_BEFORE without ":cut", nh_look, a full row) waits for something that goes on without him: every row moves on when
// its value comes, or after HG_LONG at the latest. And no row can wait for itself or in a circle: a value is waited for only after the order or the signal that brings it was put into its own row.
//
// What an order needs stays as it is while it is held: its number is not finished, so nobody gives its memory back, and its allocator returns with its feedback, as before. What its queue may
// reach (the residency sets) is asked for before it comes in here; after a standstill of the whole process it is as little protected as an order that the GPU already had.
//
// Measured on an M5 Pro with orders of its own, some thousand frames each: macOS reports the last order of a frame 0.06 ms after its end instead of 1.0 ms, which was all the time until the old queue
// was through. For that, each turn costs the way over the processor: the next queue begins 0.16 ms after the end of the last one instead of 0.03; from the frame to the picture it stays at 0.13 ms.
// Nothing in here can shorten most of that: from the commit to the begin on the GPU it is 0.15 ms and more, and a thread that never slept would see the end 0.02 to 0.03 ms sooner than this one.
// With 10 or 32 threads that calculate beside it, it is 0.2 ms on average and under 0.4 ms in 19 of 20. It was 0.33 and 1.2 ms when an MTLSharedEventListener had to wake one thread for all rows.
// That a freeze is gone can only be seen in many hours of play: none could be made with orders of its own.
//
// WINMAC_M4_TURNS=1 (unset: off; needs WINMAC_M4_HANDOFF_GATE=2, whose thread does it): the orders of the main queue take turns. Each goes to the GPU only when the one before it is done, instead of
// lying there behind it. On an M3 or M4 the GPU stops now and then in the order with the programs that trace rays, or in the one after that (57 of 59 times in the logs of players), and nobody knows
// why. A small program of another project, with nothing of a game in it, stops an M4 Max in the same way, and of all that was tried there only this came near a cure: 1 of 94 runs stopped instead of 4 to
// 8 of 60. Whether it helps here is not known yet. What it does for certain: an order that is lost has none behind it on the GPU that macOS takes back along with it, and it is several errors in a row
// after which macOS runs nothing more of a queue. The price is the way over the processor (above) between two orders, and a frame has 7 to 9 of them. What it really is stands in the log once a minute
// (hg_ran), from the times that the GPU reports.
// WINMAC_M4_TURNS=2: only where the GPU stops. An order with programs that trace rays waits for the one before it, and the two behind it do as well, so that neither of the two that stop has another one behind it
// there. Measured on an M5 Pro with orders of its own of 0.8 ms, eight to a frame: 0.15 ms lie between two orders that take turns. That is 1.3 to 1.5 ms a frame if all eight do, and 0.5 ms if three do. Now
// and then it is some milliseconds. They go by after the commit, not here: something else may have got the GPU in the pause (assumed).
// An order that is lost may take the signal of its turn with it. But whether it is done does not hang on that signal: its own report says so too, and then the next one goes.
static int hg_mode(void)
{
    static int mode = -1;
    if (mode < 0) { const char *e = getenv("WINMAC_M4_HANDOFF_GATE"); const int n = e ? atoi(e) : 0; mode = n < 0 ? 0 : n > 2 ? 2 : n; }
    return mode;
}
#ifndef HG_LIMIT
#define HG_LIMIT 500000000ull                        // ns that the GPU has nothing to do and the value does not come
#endif
#ifndef HG_LONG
#define HG_LONG 3000000000ull                        // ns in all
#endif
#ifndef HG_HANGS
#define HG_HANGS 11000000000ull                      // ns for which an order of the main queue may be on the GPU: macOS takes it back after 10.0 s
#endif
#ifndef HG_LOST
#define HG_LOST 100000000ull                         // ns that the GPU has nothing to do after an error: a signal it got comes at the end of the order before it, not later
#endif
enum { HG_LOOK = 2 };                                // ms
enum { HG_ROOM = 512 };
enum { HG_MAIN, HG_RAYS, HG_PRESENT, HG_OLD, HG_ROWS };
static const char *const hg_name[HG_ROWS] = { "main queue", "ray queue", "present queue", "old queue" };
enum { HG_WAIT, HG_TELL, HG_HAND, HG_ORDER, HG_REACH, HG_PICTURE, HG_SHOW, HG_CALL };
// One step. event, value: what HG_WAIT and HG_TELL are about, and what HG_ORDER, or HG_HAND with WINMAC_M4_TURNS, waits for (0: nothing). what: the order, the residency set or the drawable. place: the order's in hf_tab, -1: none.
// line: its number in the table for the log ([winmac-hang]), 0: none. number: the value of m4_handoff_event that an HG_ORDER signals (0: none); for how many ms at least HG_SHOW shows the picture.
// call: what HG_CALL does. It gets `with`, and whether `event` is at `value` by then.
struct hg_step { int kind, place; id queue, what, options; id<MTLSharedEvent> event; u64 value, number, line; void (*call)(void *with, int there); void *with; };
static struct hg_step hg_row[HG_ROWS][HG_ROOM];
// Steps that came into a row since the start, and those of them that are done. Whoever holds submit_lock writes the first, only the row's thread the second: where they are equal the row is empty, and
// the thread is through with the last step of it.
static _Atomic u64 hg_in[HG_ROWS], hg_out[HG_ROWS];
static _Atomic u64 hg_orders[HG_ROWS];               // orders held back just now
static _Atomic u64 hg_since[HG_ROWS], hg_for[HG_ROWS], hg_at[HG_ROWS];      // for the flight recorder, of the first step of a row that waits: since when (0: none does), for which value, how far its event was
static _Atomic u64 hg_late;                          // waits that were handed over without their value, after HG_LIMIT or HG_LONG
static _Atomic u64 hg_told;                          // signals that got lost with an error and were told here
static _Atomic u64 hg_unsaid;                        // turns whose signal did not come, although the order before was back
// Up to which value the queues have got the signals of each event. Eight events at most (handoff, both of the second queue, both of the presents, drain, cut, turn).
static struct { _Atomic(const void *) event; _Atomic u64 value; } hg_sent[12];
// Those waits, as long as they last. With no room for one more they are all taken to last.
static struct { id<MTLSharedEvent> event; u64 value; } hg_open[16];
static os_unfair_lock hg_open_lock = OS_UNFAIR_LOCK_INIT;
static _Atomic u64 hg_done;                          // orders of the old queue that were done, without an error: MetalFX's too, which hf_tab does not have. For wake.h
static _Atomic u64 hg_gone, hg_back, hg_back_ns;     // orders that the old queue has got, those that are back, with an error or without, and since when the last one is
static struct { _Atomic u64 value, ns; } hg_given[256];
static u64 hg_gives;                                 // the value of m4_handoff_event that the next order of the old queue signals (0: none). submit_lock held
// The order that a row's thread gives to its queue of Metal 4 just now. It may come back before that is over, and the game's thread, which does not wait for this one, would begin it anew meanwhile
// (m4_return_pair). Never seen: of 24,500 on an M5 Pro none came back sooner than 0.09 ms after it was handed over, and no commit took longer than 0.05 ms.
static _Atomic(const void *) hg_handing[HG_ROWS];
static int hg_committing(id order)
{
    for (int r = 0; r < HG_ROWS; r++) if (atomic_load(&hg_handing[r]) == (__bridge const void *)order) return 1;
    return 0;
}
static dispatch_semaphore_t hg_there[HG_ROWS];       // something came into this row, which was empty

static void hg_send(id<MTLSharedEvent> event, u64 value)
{
    const void *const e = (__bridge const void *)event;
    for (int i = 0; e && i < 12; i++) {
        const void *none = NULL;
        if (atomic_load(&hg_sent[i].event) != e && !atomic_compare_exchange_strong(&hg_sent[i].event, &none, e) && none != e) continue;
        u64 was = atomic_load(&hg_sent[i].value);
        while (was < value && !atomic_compare_exchange_weak(&hg_sent[i].value, &was, value)) { }
        return;
    }
}
// Whether the GPU still has an order of the queues below `most` (0: the main one, 1: the second, 2: the older one and the presents). Also if nobody knows, because more orders were open lately than the
// list has room for.
static int hg_has(int most)
{
    const u64 without = atomic_load(&hf_ohne);
    if (without && without + 128 > atomic_load(&hf_nr)) return 1;
    for (int i = 0; i < 128; i++) {
        const int q = hf_tab[i].schlange;
        if (atomic_load(&hf_tab[i].seit) < 2 || atomic_load(&hf_tab[i].halt) || q >= most) continue;
        if (hf_tab[i].nr + 24 >= atomic_load(&hf_hoch[q]) && atomic_load(&hf_tab[i].weg) != hf_tab[i].nr) return 1;      // as in hf_blick()
    }
    return 0;
}
// For how many ns, from `from` on, the GPU has had nothing to do: all it got of these queues is back. 0: some of it is not, or nobody knows. Without the list all of the time counts. The older queue is
// counted here as well: MetalFX's are not in the list.
static u64 hg_idle(int most, u64 from, u64 now)
{
    if (!hf_an()) return now - from;
    if (hg_has(most) || (most > 2 && atomic_load(&hg_back) != atomic_load(&hg_gone))) return 0;
    const u64 any = atomic_load(&hf_fertig_ns), old = most > 2 ? atomic_load(&hg_back_ns) : 0, last = any > old ? any : old;
    return last > now ? 0 : now - (last > from ? last : from);
}
// How many of the waits that were handed over without their value still last. add, value: one more of them.
static int hg_lasting(id<MTLSharedEvent> add, u64 value)
{
    int n = 0, room = -1;
    os_unfair_lock_lock(&hg_open_lock);
    for (int i = 0; i < 16; i++) {
        if (hg_open[i].event && hg_open[i].event.signaledValue < hg_open[i].value) { n++; continue; }
        hg_open[i].event = nil;
        room = i;
    }
    if (add && room >= 0) { hg_open[room].event = add; hg_open[room].value = value; n++; }
    os_unfair_lock_unlock(&hg_open_lock);
    return n;
}
// Whether the main queue still does an order at the time `now`. Not one from before the last error, whose report may have got lost, not while a wait that was handed over without its value holds up what is
// behind it, and not for longer than macOS lets one hang.
static int hg_works(u64 now)
{
    if (!hf_an() || hg_lasting(nil, 0)) return 0;
    const u64 error = atomic_load(&hf_fehler_bis), done = atomic_load(&hf_fertig_ns);
    for (int i = 0; i < 128; i++) {
        const u64 since = atomic_load(&hf_tab[i].seit);
        if (since > 1 && !atomic_load(&hf_tab[i].halt) && hf_tab[i].schlange == HG_MAIN && hf_tab[i].nr > error && now < (since > done ? since : done) + HG_HANGS) return 1;
    }
    return 0;
}
static int wk_stands(u64 now);                       // wake.h: 1: an order of the wake-ups is out, so the chip stands. 2: so it does, but for longer than anybody waits for. 0: it does not
// From when on a limit counts at the time `now`, for who waits since `from`: a chip that stands does nothing of what is waited for. *stood: when it was last seen like that.
static u64 hg_counts(u64 from, u64 *stood, u64 now)
{
    const int stands = wk_stands(now);
    if (stands == 1) *stood = now;
    return stands == 2 || *stood < from ? from : *stood;
}
// Whether `event` comes as far as `value` within `limit` ns. Many short waits, and after each the event is read: should macOS forget to wake this thread, that costs two milliseconds.
static int hg_reached(id<MTLSharedEvent> event, u64 value, u64 limit)
{
    const u64 from = now_ns();
    while (event.signaledValue < value) {
        if (now_ns() - from > limit) return 0;
        [event waitUntilSignaledValue:value timeoutMS:2];
    }
    return 1;
}
// The same, but the time in which the chip stands does not count.
static int hg_waited(id<MTLSharedEvent> event, u64 value, u64 limit)
{
    const u64 from = now_ns();
    u64 stood = 0;
    while (event.signaledValue < value) {
        const u64 now = now_ns();
        if (now - hg_counts(from, &stood, now) > limit) return 0;
        [event waitUntilSignaledValue:value timeoutMS:2];
    }
    return 1;
}
// The processor waits until the main queue is through with all it got, which `value` behind it says. 2: it is, but macOS has dropped that signal after an error. (An M4 Max and an M4 Pro stood still for
// the whole `limit` of five seconds then.) 0: not within `limit`, for which the time in which the chip stands does not count. submit_lock held.
static int hg_drained(id<MTLSharedEvent> event, u64 value, u64 limit)
{
    const u64 from = now_ns();
    u64 stood = 0;
    while (event.signaledValue < value) {
        const u64 now = now_ns();
        if (now - hg_counts(from, &stood, now) > limit) return 0;
        if (hf_an() && atomic_load(&hf_fehler_n) && atomic_load(&hg_out[HG_MAIN]) == atomic_load(&hg_in[HG_MAIN]) && hg_idle(2, from, now) >= HG_LOST) return event.signaledValue < value ? 2 : 1;
        [event waitUntilSignaledValue:value timeoutMS:2];
    }
    return 1;
}
// WINMAC_M4_OLD_QUEUE_TEST=<n> (unset: off): from its n-th order on, the old queue gets none of them any more, but the bridge takes them for given. So the game shows what happens when that queue is at its
// end (wake.h), without an error of the GPU.
static int hg_keeps(id<MTLCommandBuffer> order)
{
    static long long left = -1;
    static NSMutableArray *kept;                     // an order must not go away before it was committed
    if (left < 0) { const char *e = getenv("WINMAC_M4_OLD_QUEUE_TEST"); const long long n = e ? atoll(e) : 0; left = n > 0 ? n : 0; }
    if (!left || --left) return 0;
    left = 1;
    if (!kept) { kept = [NSMutableArray new]; fprintf(stderr, "winmac_metal: WINMAC_M4_OLD_QUEUE_TEST: the old queue gets nothing from here on\n"); }
    [kept addObject:order];
    return 1;
}
// Since when the GPU has had the order of the old queue that signals `value`. 0: it has not got it, or no order of that queue signals it. For wake.h.
static u64 hg_given_ns(u64 value)
{
    return value && atomic_load(&hg_given[value & 255].value) == value ? atomic_load(&hg_given[value & 255].ns) : 0;
}
static int (*hg_instead)(const struct hg_step *s);   // ray-queue.h: 1 if the queue is not to get this step. NULL: each gets all of its own
static void hg_do(const struct hg_step *s) API_AVAILABLE(macos(26.0))
{
    if (hg_instead && s->queue && hg_instead(s)) return;
    switch (s->kind) {
        case HG_WAIT: [(id<MTL4CommandQueue>)s->queue waitForEvent:s->event value:s->value]; break;
        case HG_TELL:
            [(id<MTL4CommandQueue>)s->queue signalEvent:s->event value:s->value];
            hg_send(s->event, s->value);
            break;
        case HG_HAND: {
            const id<MTL4CommandBuffer> one[1] = { s->what };
            [(id<MTL4CommandQueue>)s->queue commit:one count:1 options:s->options];
            break;
        }
        case HG_ORDER:
            if (s->number) {                         // it signals this value
                atomic_store(&hg_given[s->number & 255].value, 0);
                atomic_store(&hg_given[s->number & 255].ns, now_ns());
                atomic_store(&hg_given[s->number & 255].value, s->number);
            }
            atomic_fetch_add(&hg_gone, 1);
            if (!hg_keeps(s->what)) [(id<MTLCommandBuffer>)s->what commit];
            break;
        case HG_REACH: [(id<MTL4CommandQueue>)s->queue addResidencySet:s->what]; break;
        case HG_PICTURE: [(id<MTL4CommandQueue>)s->queue waitForDrawable:s->what]; break;
        case HG_SHOW: {
            const id<MTLDrawable> picture = s->what;
            [(id<MTL4CommandQueue>)s->queue signalDrawable:picture];
            if (s->number && [picture respondsToSelector:@selector(presentAfterMinimumDuration:)]) [picture presentAfterMinimumDuration:(CFTimeInterval)s->number * 0.001];
            else [picture present];
            break;
        }
        case HG_CALL: s->call(s->with, s->event.signaledValue >= s->value); break;
    }
}
// The main queue has reported an error, and the last four orders that it got after that (HG_CLOSED, as NH_AFTER in new-queue.h) have come back with one as well. So macOS runs nothing more of it, and what
// it gets comes back at once. The values it waits for then never come, for what brings them waits for signals of its own that are lost: nothing is kept for it until it does something again. Only with
// the list of open orders, which knows what finished.
// It used to be one such order, except for turns. But the queue may run on after two lost orders in a row. Its wait then went to the GPU without a value and held up the next order there. So the GPU was
// never through with all it had got, a signal that was lost with the second order was not taken for lost (hg_lost), and the picture stood still for four to seven seconds (found by a second look at this
// file, with made-up queues). Now the wait stays here, and the signal is told after HG_LOST. If the queue is closed after all, that is what each of the first four orders may cost.
enum { HG_CLOSED = 4 };
static int hg_refused(void)
{
    return hf_an() && atomic_load(&hf_fehler_ns) > 1 && atomic_load(&hf_abgewiesen) >= HG_CLOSED;
}
// Whether the value that `s` waits for got lost: there has been an error, its queue has got what is to bring it, all the GPU got is back, and no queue stands in a wait.
static int hg_lost(const struct hg_step *s, u64 from, u64 now)
{
    if (!hf_an() || !atomic_load(&hf_fehler_n)) return 0;
    int sent = s->event == m4_handoff_event && hg_given_ns(s->value);
    for (int i = 0; !sent && i < 12; i++) sent = atomic_load(&hg_sent[i].event) == (__bridge const void *)s->event && atomic_load(&hg_sent[i].value) >= s->value;
    return sent && hg_idle(3, from, now) >= HG_LOST && !hg_lasting(nil, 0);
}
static int hg_waits(const struct hg_step *s) { return (s->kind == HG_WAIT || s->kind == HG_ORDER || s->kind == HG_HAND) && s->value && s->event.signaledValue < s->value; }

static void hg_real_time(void)                       // up at once when the event comes, whatever the game's threads do; it runs for a few microseconds
{
    mach_timebase_info_data_t base;
    if (mach_timebase_info(&base) != KERN_SUCCESS || !base.numer) return;
    const double ms = 1e6 * base.denom / base.numer;
    thread_time_constraint_policy_data_t p = { .period = 0, .computation = (uint32_t)(0.3 * ms), .constraint = (uint32_t)ms, .preemptible = 1 };
    const mach_port_t self = mach_thread_self();
    thread_policy_set(self, THREAD_TIME_CONSTRAINT_POLICY, (thread_policy_t)&p, THREAD_TIME_CONSTRAINT_POLICY_COUNT);
    mach_port_deallocate(mach_task_self(), self);
}
// A step of row `r` was held back for `took` ns. The log says once a minute how that was. Only the row's own thread comes here.
static void hg_count(int r, u64 took, u64 now)
{
    static struct { u64 n, sum, most, told; } rows[HG_ROWS];
    typeof(*rows) *const s = &rows[r];
    if (!s->told) s->told = now;
    s->n++;
    s->sum += took;
    if (took > s->most) s->most = took;
    if (now - s->told < 60000000000ull) return;
    const double each = s->sum / 1e6 / (double)s->n, most = s->most / 1e6;
    const unsigned long long late = atomic_load(&hg_late);
    if (r == HG_OLD) fprintf(stderr, "winmac_metal: WINMAC_M4_HANDOFF_GATE (60 s): %llu orders of the old queue held back until their frame was done, %.1f ms on average, %.1f ms at most; %llu went without it since the start\n",
                             s->n, each, most, late);
    else fprintf(stderr, "winmac_metal: WINMAC_M4_HANDOFF_GATE (60 s): held back here instead of waiting on the GPU: the %s %llu times, %.1f ms on average, %.1f ms at most; %llu went without it since the start\n",
                 hg_name[r], s->n, each, most, late);
    *s = (typeof(*rows)){ .told = now };
}
// What WINMAC_M4_TURNS costs. In the reports of the GPU stands when each order began and ended there. Between two of the main queue lies the way over the processor. That is a cost only as long as the chip
// has nothing else to do, no order of any queue, and as the next one has nothing to wait for but its turn (hg_ready). So for each order that waited for its turn: how much of the time from there to its
// begin no order at all was running. That can only be said when all that may have run then has been reported: HG_LATER orders later.
enum { HG_RAN = 64, HG_LATER = 24 };
#ifndef HG_MINUTE
#define HG_MINUTE 60000000000ull
#endif
#define HG_STILL 50000000ull                         // ns: longer than that is a standstill or an order without times, not the way over the processor
static struct { _Atomic u64 line, from; } hg_ready[128];       // by their number in the table for the log: since when an order waited for nothing but its turn
struct hg_time { u64 from, to; };
static struct {
    os_unfair_lock lock;
    struct hg_time ran[HG_RAN], gap[HG_RAN];         // the latest orders; from when an order was ready to its begin
    u64 at[HG_RAN], rans, gaps, looked;              // at: how many orders there had been then. looked: how many of `gap` are counted
    u64 told, pictures, since, n, left, sum, most;   // of this minute. left: longer than HG_STILL. pictures: only while orders take turns (the trial turns that off in between); since: at which one that began
    int on;                                          // orders take turns now
} hg_cost = { .lock = OS_UNFAIR_LOCK_INIT };
// Counts the pictures up to now; from here on orders take turns, or they do not. The lock is held.
static void hg_pictures(int on)
{
    const u64 now = atomic_load(&hf_bild);
    if (hg_cost.on) hg_cost.pictures += now - hg_cost.since;
    hg_cost.since = now;
    hg_cost.on = on;
}
static u64 hg_nothing(struct hg_time gap)            // for how many ns of it no order was running. The lock is held
{
    u64 sum = 0;
    for (u64 t = gap.from; t < gap.to;) {
        u64 next = gap.to, over = t;
        for (int i = 0; i < HG_RAN; i++) {
            const struct hg_time o = hg_cost.ran[i];
            if (o.from <= t && o.to > over) over = o.to;
            if (o.from > t && o.from < next) next = o.from;
        }
        if (over == t) { sum += next - t; over = next; }
        t = over;
    }
    return sum;
}
// An order has been reported (zt_ende()): of queue `queue`, with the number `line`; from, to: seconds by the GPU's clock.
static void hg_ran(int queue, u64 line, double from, double to, int lost)
{
    if (from <= 0 || to < from) return;
    const struct hg_time this = { (u64)(from * 1e9), (u64)(to * 1e9) };
    const u64 ready = !queue && !lost && atomic_load(&hg_ready[line & 127].line) == line ? atomic_load(&hg_ready[line & 127].from) : 0, now = now_ns();
    char said[400] = "";
    os_unfair_lock_lock(&hg_cost.lock);
    typeof(hg_cost) *const c = &hg_cost;
    c->ran[c->rans++ % HG_RAN] = this;
    if (ready && c->gaps - c->looked < HG_RAN) { c->at[c->gaps % HG_RAN] = c->rans; c->gap[c->gaps++ % HG_RAN] = (struct hg_time){ ready, this.from }; }
    for (; c->looked < c->gaps && c->rans - c->at[c->looked % HG_RAN] >= HG_LATER; c->looked++) {
        const u64 idle = hg_nothing(c->gap[c->looked % HG_RAN]);
        if (idle > HG_STILL) { c->left++; continue; }
        c->n++;
        c->sum += idle;
        if (idle > c->most) c->most = idle;
    }
    if (!c->told) { hg_pictures(c->on); c->told = now; c->pictures = 0; }
    if (now - c->told >= HG_MINUTE) {
        hg_pictures(c->on);
        const u64 shown = c->pictures;
        const double each = shown ? 1.0 / (double)shown : 0;
        if (c->n + c->left)
            snprintf(said, sizeof said, "winmac_metal: WINMAC_M4_TURNS (%.0f s): for %.2f ms a picture the GPU had nothing to do although the next order of the main queue was ready (%.1f orders a picture waited for "
                     "their turn, %.2f ms each, %.2f ms at most; %llu pictures, %llu standstills left out)\n", (now - c->told) / 1e9, c->sum / 1e6 * each, (double)(c->n + c->left) * each,
                     c->n ? c->sum / 1e6 / (double)c->n : 0.0, c->most / 1e6, (unsigned long long)shown, (unsigned long long)c->left);
        c->told = now;
        c->pictures = c->n = c->left = c->sum = c->most = 0;
    }
    os_unfair_lock_unlock(&hg_cost.lock);
    if (*said) fputs(said, stderr);
}
// The first step of row `r` waits. Returns when its value is there, or got lost and has been told, or after HG_LIMIT or HG_LONG, or when the main queue does nothing more.
static void hg_hold(int r, const struct hg_step *s)
{
    const u64 from = now_ns();
    const int turn = s->kind == HG_HAND;
    int over = 0;                                    // so many looks in a row at which the main queue had nothing on the GPU, although the signal of the turn is not there
    u64 stood = 0;
    atomic_store(&hg_for[r], s->value);
    atomic_store(&hg_at[r], s->event.signaledValue);
    atomic_store(&hg_since[r], from);
    if (turn && s->line) { atomic_store(&hg_ready[s->line & 127].line, 0); atomic_store(&hg_ready[s->line & 127].from, from); atomic_store(&hg_ready[s->line & 127].line, s->line); }
    while (hg_waits(s) && !(r == HG_MAIN && hg_refused())) {
        const u64 now = now_ns();
        if (now - from >= HG_LIMIT && hg_works(now)) stood = now;
        const u64 since = hg_counts(from, &stood, now);
        atomic_store(&hg_at[r], s->event.signaledValue);
        if (turn && hf_an()) {                       // the order before is back: that is what the signal was to say. The second look: the signal may come a moment after the report
            over = hg_has(HG_MAIN + 1) ? 0 : over + 1;
            if (over > 1) {
                if (hg_waits(s) && atomic_fetch_add(&hg_unsaid, 1) < 8)
                    fprintf(stderr, "winmac_metal: WINMAC_M4_TURNS: the order before one of the main queue is back, but its signal did not come (the event is at %llu, it was to be %llu): the next one goes\n",
                            (unsigned long long)s->event.signaledValue, (unsigned long long)s->value);
                break;
            }
        }
        if (now - from >= HG_LOST && hg_lost(s, from, now) && hg_waits(s)) {
            const u64 at = s->event.signaledValue;
            s->event.signaledValue = s->value;
            if (atomic_fetch_add(&hg_told, 1) < 20)
                fprintf(stderr, "winmac_metal: WINMAC_M4_HANDOFF_GATE: the signal that the %s waits for got lost with an error of the GPU (the event was at %llu, it waited for %llu): told here after %.0f ms\n",
                        hg_name[r], (unsigned long long)at, (unsigned long long)s->value, (now - from) / 1e6);
            break;
        }
        if (now - since >= HG_LIMIT && (now - since >= HG_LONG || hg_idle(3, since, now) >= HG_LIMIT)) {
            if (r != HG_OLD && !turn) hg_lasting(s->event, s->value);     // the old queue's is part of its order, which is not back then, and a turn is no wait of a queue
            if (atomic_fetch_add(&hg_late, 1) >= 8) break;
            if (turn) {
                fprintf(stderr, "winmac_metal: WINMAC_M4_TURNS: the order before one of the main queue was not done after %.0f ms (the event is at %llu, it waits for %llu): handed over all the same\n",
                        (now - from) / 1e6, (unsigned long long)s->event.signaledValue, (unsigned long long)s->value);
                break;
            }
            if (r == HG_OLD)
                fprintf(stderr, "winmac_metal: WINMAC_M4_HANDOFF_GATE: the frame before an order of the old queue was not done after %.0f ms (the event is at %llu, it waits for %llu): committed all the same\n",
                        (now - from) / 1e6, (unsigned long long)s->event.signaledValue, (unsigned long long)s->value);
            else
                fprintf(stderr, "winmac_metal: WINMAC_M4_HANDOFF_GATE: what the %s waits for was not there after %.0f ms (the event is at %llu, it waits for %llu): it waits on the GPU from here on\n",
                        hg_name[r], (now - from) / 1e6, (unsigned long long)s->event.signaledValue, (unsigned long long)s->value);
            break;
        }
        [s->event waitUntilSignaledValue:s->value timeoutMS:HG_LOOK];
    }
    atomic_store(&hg_since[r], 0);
    const u64 done = now_ns();
    if (!turn) hg_count(r, done - from, done);
}
// Does all there is in row `r`, in its order.
static void hg_serve(int r) API_AVAILABLE(macos(26.0))
{
    for (u64 at = atomic_load(&hg_out[r]); at != atomic_load(&hg_in[r]); atomic_store(&hg_out[r], ++at)) { @autoreleasepool {
        struct hg_step *const s = &hg_row[r][at % HG_ROOM];
        if (hg_waits(s)) hg_hold(r, s);
        if (s->kind == HG_HAND || s->kind == HG_ORDER) {
            hf_zurueck(s->place, 0);                 // before: it may come back, and its place be taken by another, before the commit returns
            zt_zurueck(s->line, 0);
            atomic_fetch_sub(&hg_orders[r], 1);
        }
        if (s->kind == HG_HAND) atomic_store(&hg_handing[r], (__bridge const void *)s->what);
        hg_do(s);
        atomic_store(&hg_handing[r], NULL);
        *s = (struct hg_step){0};
    } }
}
static void *hg_thread(void *arg) API_AVAILABLE(macos(26.0))
{ WM_X86_ORDER
    const int r = (int)(intptr_t)arg;
    char name[64];
    snprintf(name, sizeof name, "winmac-handoff, %s", hg_name[r]);
    pthread_setname_np(name);
    pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
    hg_real_time();
    for (;;) {
        dispatch_semaphore_wait(hg_there[r], DISPATCH_TIME_FOREVER);
        hg_serve(r);
    }
    return NULL;
}
static int hg_runs(int r)                            // whether the thread of row `r` is there; the first who needs it makes it. submit_lock held
{
    static int thread[HG_ROWS], said;                // 1: it runs. -1: there is none, all of this row goes as without the switch
    if (!thread[r]) {
        pthread_t th;
        hg_there[r] = dispatch_semaphore_create(0);
        thread[r] = -1;
        if (@available(macOS 26.0, *)) if (hg_there[r] && !pthread_create(&th, NULL, hg_thread, (void *)(intptr_t)r)) { thread[r] = 1; pthread_detach(th); }
        if (thread[r] < 0) fprintf(stderr, "winmac_metal: WINMAC_M4_HANDOFF_GATE=%d: off for the %s, its thread cannot be made\n", hg_mode(), hg_name[r]);
        else if (!said++) fprintf(stderr, hg_mode() > 1 ? "winmac_metal: WINMAC_M4_HANDOFF_GATE=2: no queue waits on the GPU for another one, what waits is held back here\n"
                                                        : "winmac_metal: WINMAC_M4_HANDOFF_GATE=1: an order of the old queue goes to the GPU when its frame is done\n");
    }
    return thread[r] > 0;
}
// Does a step at once if nothing is in front of it and it waits for nothing, or puts it into row `r`. submit_lock is held, and all that these queues get comes through here, in its order.
static void hg_give(int r, struct hg_step s) API_AVAILABLE(macos(26.0))
{
    const int order = s.kind == HG_HAND || s.kind == HG_ORDER;
    s.place = order ? hf_letzter() : -1;
    s.line = order ? zt_letzter() : 0;
    const u64 in = atomic_load(&hg_in[r]);
    if (hg_mode() < (r == HG_OLD ? 1 : 2) || (in == atomic_load(&hg_out[r]) && !hg_waits(&s)) || !hg_runs(r)) { hg_do(&s); return; }
    while (in - atomic_load(&hg_out[r]) >= HG_ROOM) usleep(200);
    if (s.kind == HG_ORDER) [(id<MTLCommandBuffer>)s.what enqueue];
    if (order) { hf_zurueck(s.place, 1); zt_zurueck(s.line, 1); atomic_fetch_add(&hg_orders[r], 1); }
    hg_row[r][in % HG_ROOM] = s;
    atomic_store(&hg_in[r], in + 1);
    if (atomic_load(&hg_out[r]) == in) dispatch_semaphore_signal(hg_there[r]);   // else the thread is not through with the row and sees it by itself
}
static int hg_row_of(id queue) { return queue == (id)nq_queue ? HG_RAYS : queue == (id)m4_present_queue ? HG_PRESENT : HG_MAIN; }
static void hg_wait(id queue, id<MTLSharedEvent> event, u64 value) { hg_give(hg_row_of(queue), (struct hg_step){ .kind = HG_WAIT, .queue = queue, .event = event, .value = value }); }
static void hg_tell(id queue, id<MTLSharedEvent> event, u64 value) { hg_give(hg_row_of(queue), (struct hg_step){ .kind = HG_TELL, .queue = queue, .event = event, .value = value }); }
// Behind a wait for `value` in the same row: `call` once that is over, on the row's thread or on this one, ahead of all that comes into the row from here on.
static void hg_call(id queue, id<MTLSharedEvent> event, u64 value, void (*call)(void *with, int there), void *with) API_AVAILABLE(macos(26.0))
{
    hg_give(hg_row_of(queue), (struct hg_step){ .kind = HG_CALL, .event = event, .value = value, .call = call, .with = with });
}
// WINMAC_M4_TURNS. The trial changes it while the game runs (hg_turns_set): the first order after that waits for the last one that had a turn, which is done long since.
static _Atomic int hg_turns = -1;                    // 1: every order, 2: only those around rays
static id<MTLSharedEvent> hg_turn;                   // the main queue signals it behind each order, also behind one that did not wait
static u64 hg_turn_n;                                // how far it was told to. submit_lock held, like the next two
static int hg_rays;                                  // the order that is being made has a program that traces rays (M4_RAY_START in metal-bridge.sh)
enum { HG_NEAR = 2 };
static int hg_near;                                  // how many orders behind the last one with rays wait as well
static void hg_turns_set(int on)
{
    atomic_store(&hg_turns, hg_mode() < 2 || on < 1 ? 0 : on > 1 ? 2 : 1);
    if (atomic_load(&hg_turns)) atomic_store(&zt_auch, hg_ran);
    os_unfair_lock_lock(&hg_cost.lock);
    hg_pictures(atomic_load(&hg_turns) > 0);
    os_unfair_lock_unlock(&hg_cost.lock);
}
static int hg_turns_on(void)
{
    if (atomic_load(&hg_turns) < 0) {
        const char *e = getenv("WINMAC_M4_TURNS");
        const int wanted = e ? atoi(e) : 0;
        hg_turns_set(wanted);
        const int is = atomic_load(&hg_turns);
        if (wanted > 0) fprintf(stderr, "winmac_metal: WINMAC_M4_TURNS=%d: %s\n", is ? is : wanted, is > 1 ? "an order with programs that trace rays, and the two after it, go to the main queue when the one before them is done"
                                        : is ? "an order goes to the main queue when the one before it is done" : "off, it needs WINMAC_M4_HANDOFF_GATE=2");
    }
    return atomic_load(&hg_turns);
}
static void hg_hand(id queue, id<MTL4CommandBuffer> order, MTL4CommitOptions *options) API_AVAILABLE(macos(26.0))
{
    const int r = hg_row_of(queue);
    struct hg_step s = { .kind = HG_HAND, .queue = queue, .what = order, .options = options };
    const int turns = r == HG_MAIN ? hg_turns_on() : 0;
    if (turns) {
        if (!hg_turn) hg_turn = [[(id<MTL4CommandQueue>)queue device] newSharedEvent];
        if (hg_turn && (turns < 2 || hg_rays || hg_near > 0)) { s.event = hg_turn; s.value = hg_turn_n; }
    }
    if (r == HG_MAIN) { hg_near = hg_rays ? HG_NEAR : hg_near > 0 ? hg_near - 1 : 0; hg_rays = 0; }
    hg_give(r, s);
    if (turns && hg_turn) hg_tell(queue, hg_turn, ++hg_turn_n);
}
static void hg_reach(id queue, id<MTLResidencySet> set) { hg_give(hg_row_of(queue), (struct hg_step){ .kind = HG_REACH, .queue = queue, .what = set }); }
static void hg_picture(id queue, id<MTLDrawable> picture) { hg_give(hg_row_of(queue), (struct hg_step){ .kind = HG_PICTURE, .queue = queue, .what = picture }); }
static void hg_show(id queue, id<MTLDrawable> picture, int least_ms) { hg_give(hg_row_of(queue), (struct hg_step){ .kind = HG_SHOW, .queue = queue, .what = picture, .number = least_ms > 0 ? (u64)least_ms : 0 }); }
// Commits an order of the old queue, which waits for `value` of m4_handoff_event (0: for nothing), or holds it back until that is there.
static void hg_commit(id<MTLCommandBuffer> order, u64 value)
{
    const u64 gives = hg_gives;
    hg_gives = 0;
    [order addCompletedHandler:^(id<MTLCommandBuffer> done) {
        if (done.status == MTLCommandBufferStatusCompleted) atomic_fetch_add(&hg_done, 1);
        atomic_store(&hg_back_ns, now_ns());
        atomic_fetch_add(&hg_back, 1);
    }];
    if (@available(macOS 26.0, *)) hg_give(HG_OLD, (struct hg_step){ .kind = HG_ORDER, .what = order, .event = m4_handoff_event, .value = value, .number = gives });
    else [order commit];
}
// Whether the main queue has got all there was for it within `limit` ns. submit_lock held.
static int hg_through(u64 limit)
{
    const u64 from = now_ns();
    while (atomic_load(&hg_out[HG_MAIN]) != atomic_load(&hg_in[HG_MAIN])) {
        if (now_ns() - from > limit) return 0;
        usleep(100);
    }
    return 1;
}
