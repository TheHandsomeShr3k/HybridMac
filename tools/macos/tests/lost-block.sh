#!/bin/sh
# What the bridge does when macOS never reports a block of ray tracing structures after an error of the GPU (nq_nachsehen in tools/macos/metal-bridge.sh): its own text, from the hand-over of a block
# (nq_block_ab, m4_commit_cb) over its report to the watcher (hf_waechter), with made-up queues, a made-up event and made-up reports. No GPU is asked for anything.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
bridge="$root/tools/macos/metal-bridge.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-lost-block.XXXXXX")"
trap 'rm -f "$tmp/check.m" "$tmp/check"; rmdir "$tmp"' EXIT

{
    cat <<'OBJC'
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <os/lock.h>
#include <pthread.h>
#include <stdatomic.h>
#include <unistd.h>
typedef unsigned long long u64;
#undef assert
#define assert(what) do { if (!(what)) { printf("line %d: %s\n", __LINE__, #what); exit(1); } } while (0)
static u64 now = 1000000000000ull;
static u64 now_ns(void) { return now; }
@interface Event : NSObject
@property u64 signaledValue;
@end
@implementation Event
@end
static id<MTLDevice> device;
static id<MTLResidencySet> m4_nursery_set;
static NSMutableSet *m4_nursery_live;
static os_unfair_lock residency_lock = OS_UNFAIR_LOCK_INIT, m4_nursery_lock = OS_UNFAIR_LOCK_INIT;
static id m4_queue;
// What is not about the reports: times, the log, memory and other switches.
#define NOTHING(...) ((void)0)
#define NONE(...) 0
#define WM_X86_ORDER
#define tl_now() (now / 1e9)
#define zt_ende_um(from, to, seen) (to)
#define zt_schlange(queue) ""
#define pt_langsam_ms(place) 1e9
OBJC
    for name in hf_sag m4_flush_residency hd_commit hd_end aw_ende zt_ende tm_zeit al_part_over unresident mk_lost rs_lost say_memory erh_failed gc_say sb_say gl_say tl_dump m4_dump_slow_cb_blackbox m4_norm_cb_note m4_went_well fm_say \
        m4_prof_finish m4_drain_deferred_unresident_rt mfx_direct_failed mfx_direct_stood; do echo "#define $name NOTHING"; done
    for name in aw_auftrag zt_neu al_part erh_played erh_on tl_on m4_cb_split_diag_on; do echo "#define $name NONE"; done
    cat "$root/tools/metal/bridge/error-reason.h"
    sed -n '/^struct m4_cb_blackbox {/,/^};/p; /^static struct m4_cb_blackbox /p; /^struct zt_warten {/p; /^struct tl_ev {/p; /^static _Atomic int cb_inflight;/,/^}/p' "$bridge"
    grep '^enum { M4_PROF_OFF = ' "$root/tools/metal/bridge/marks-after-error.h"
    # What the hand-over and the report write, each with the bridge's own line
    for name in last_serial m4_pres_done_event m4_pres_done_val m4_handoff_event m4_handoff_val m4_need_wait_m3 m4_q4_dirty nh_mine_nach aw_bis_n m4_cb_bb_ring m4_rt_scratch_splits_n tm_bild error_word \
        gpu_word m4_prof_no_slot_cbs m4_prof_no_slot_ops m4_prof_no_slot_encs pt_ohne m4_cb_tel_n m4_cb_split_cut_n tl_lock tl_ring tl_head tl_slow tl_slow_at tl_last_dump gap_lock gap_last_end gap_cbs; do
        sed -n "/^static [^(]*[ *]$name[],;[ ]/{p;q;}" "$bridge"
    done
    sed -n '/^\/\/ ---- begin haenger_kopf/,/^\/\/ ---- end haenger_kopf/p' "$bridge"
    cat <<'OBJC'
// ---- the queues. They only note what they get: when a signal or a report comes, the test says ----
@interface Report : NSObject
@property NSError *error;
@property CFTimeInterval GPUStartTime, GPUEndTime;
@end
@implementation Report @end
@interface Options : NSObject { @public void (^handler)(id); } @end
@implementation Options - (void)addFeedbackHandler:(void (^)(id))one { assert(!handler); handler = [one copy]; } @end
#define nh_options(own) ((id)[Options new])
static struct { id queue; void (^handler)(id); u64 submission; } order[256];
static int orders;
static struct { u64 last; id by[256]; } told[2];              // up to which value the queues were to signal nq_vor and nq_nach, and which of them each value, by its last eight bits
static int is_nach(id event);
static void hg_wait(id queue, id event, u64 value) { (void)queue; assert(value <= told[is_nach(event)].last); }        // else nobody is to signal it, and the queue stands still for ever
static void hg_tell(id queue, id event, u64 value)
{
    typeof(*told) *const t = &told[is_nach(event)];
    assert(value == t->last + 1);
    t->last = value;
    t->by[value & 255] = queue;
}
static void hg_hand(id queue, id cb, id options) { (void)cb; assert(orders < 256); order[orders].queue = queue; order[orders++].handler = ((Options *)options)->handler; }
static struct { u64 submission; int lost, n; long reason; double begun; } back_told;     // what ray-start.h hears of each report (WINMAC_M4_TRIAL counts dropouts by it)
static void tr_back(u64 submission, int lost, long reason, double begun, double seen) { (void)seen; back_told = (typeof(back_told)){ submission, lost, back_told.n + 1, reason, begun }; }
static void (^within)(void);                                   // happens in the middle of a report
static void m4_return_pair(id al, id cb) { (void)al; (void)cb; if (within) within(); }
static u64 finished;                                           // the number that counts as finished
// ray-queue.h (new-queue.sh): only that it hears of a report that comes after all
static int after_all;
static void nx_block(int place, u64 value, id order, id scratch, int marks) { (void)place; (void)value; (void)order; (void)scratch; (void)marks; }
static void nx_look(u64 t) { (void)t; }
static void nx_back(u64 value, u64 submission, int error) { (void)value; (void)submission; (void)error; after_all++; }
static void m4_note_completed_serial(u64 serial) { if (serial > finished) finished = serial; }
OBJC
    sed -n '/^\/\/ ---- begin schlange_kopf/,/^\/\/ ---- end schlange_kopf/p; /^\/\/ ---- begin verlorener block/,/^\/\/ ---- end verlorener block/p' "$bridge"
    cat <<'OBJC'
static int nx_place(u64 submission, u64 value) { return nq_platz(submission, value); }
static int is_nach(id event) { assert(event && (event == (id)nq_vor || event == (id)nq_nach)); return event == (id)nq_nach; }
static int hf_auslastung(void) { return 0; }
static void keep_resident(void) { }
static _Atomic u64 hf_takt;
static int looks;                                              // so many looks of the watcher, one every quarter of a second
#define usleep(us) if (!looks--) return NULL; else now += (us) * 1000ull
#define pthread_setname_np NOTHING
OBJC
    sed -n '/^struct hf_fall {/p; /^struct hf_stand {/p' "$bridge"
    echo 'static int hf_blick(struct hf_stand *s, u64 t, u64 w, int (*last)(void)) { (void)s; (void)t; (void)w; (void)last; return 0; }       // the emergency brake (gpu-error.sh)'
    sed -n '/^static void \*hf_waechter(/,/^}/p; /^static void m4_commit_cb(/,/^}/p; /^\/\/ ---- begin schlange.inc.m/,/^\/\/ ---- end schlange.inc.m/p' "$bridge"
    cat <<'OBJC'
#undef usleep
static void look(int times) { looks = times; hf_waechter(NULL); }
static int note(u64 submission) { order[orders - 1].submission = submission; return orders - 1; }
// The next block of the submission that is being made, as NQ_BEGINN() and NQ_ENDE(1) hand it over; the last order of that submission; one before it. Which order it is.
static int block(void) { nq_haupt_meldet(); nq_block_ab(nil, nil, nil, nil, nil, nil, M4_PROF_OFF, 0); return note(last_serial + 1); }
static int end(void) { m4_commit_cb(nil, nil, ++last_serial, 1, 0, nil, nil, nil, 0, nil, M4_PROF_OFF, 0); return note(last_serial); }
static int part(void) { m4_commit_cb(nil, nil, 0, 0, 0, nil, nil, nil, 0, nil, M4_PROF_OFF, 0); return note(last_serial + 1); }
static NSError *hung(void)
{
    return [NSError errorWithDomain:MTL4CommandQueueErrorDomain code:1 userInfo:@{NSUnderlyingErrorKey: [NSError errorWithDomain:@"IOGPUCommandQueueErrorDomain" code:3 userInfo:nil]}];
}
// macOS reports the order, with an error or without.
static void back(int which, NSError *error)
{
    Report *const report = [Report new];
    report.error = error;
    report.GPUStartTime = now / 1e9 - .003;
    report.GPUEndTime = now / 1e9 - .001;
    const int n = back_told.n;
    order[which].handler(report);
    // The trial hears of every report once, of the submission it belongs to
    assert(back_told.n == n + 1 && back_told.submission == order[which].submission && back_told.lost == (error != nil) && back_told.reason == (error ? 3 : 0) && back_told.begun == report.GPUStartTime);
}
static void signal_nach(u64 value) { assert(value <= told[1].last); nq_nach.signaledValue = value; }          // the queue is that far
static int open_blocks(void) { int n = 0; for (int i = 0; i < 64; i++) n += nq_b[i].offen != 0; return n; }
static int set_aside(void) { int n = 0; for (int i = 0; i < 128; i++) n += hf_tab[i].seit > 1 && hf_tab[i].weg == hf_tab[i].nr; return n; }      // blocks that are over without a report
static void begin(int error)                                   // error: an order of the main queue has come back with one
{
    memset(hf_tab, 0, sizeof hf_tab);
    memset(nq_b, 0, sizeof nq_b);
    memset(nh_mine_nach, 0, sizeof nh_mine_nach);
    for (int e = 0; e < 2; e++) told[e].last = 0;
    memset(hf_hoch, 0, sizeof hf_hoch);
    hf_nr = hf_fertig = hf_fehler_n = hf_fehler_bis = hf_fehler_ns = hf_abgewiesen = hf_gut = hf_gut_block = 0;
    nq_haupt = nq_nach_n = nq_vor_n = nq_echt = nq_gesagt = last_serial = finished = 0;
    nq_offen = nq_block_jetzt = nq_hier = orders = cb_inflight = 0;
    nq_vor = (id)[Event new];
    nq_nach = (id)[Event new];
    if (error) back(part(), hung());
    assert(!cb_inflight && hf_fehler_n == (u64)error);
}

int main(void)
{ @autoreleasepool {
    const int list = hf_an() != 0;                             // the list of open orders (WINMAC_M4_FLUG)
    m4_queue = [NSObject new];
    nq_queue = (id)[NSObject new];
    nq_da = 1;
    // As ever: the submission is finished when the main queue and its blocks are.
    begin(0);
    int a = block(), m = end();
    assert(order[a].queue == (id)nq_queue && order[m].queue == m4_queue && told[1].by[1] == (id)nq_queue && cb_inflight == 2);
    back(m, nil);
    assert(!finished);
    signal_nach(1);
    look(8);                                                   // without an error nothing is taken for lost, however long it takes
    assert(!finished && cb_inflight == 1);
    back(a, nil);
    assert(finished == 1 && !cb_inflight && !open_blocks() && !set_aside());

    // After an error the report of a block does not come, though its value is there: the game gets its submission after two looks.
    begin(1);
    a = block();
    back(end(), nil);
    look(8);
    assert(!finished);                                         // the value is not there: it may still run
    signal_nach(1);
    look(1);
    assert(!finished);                                         // the report may be on its way
    look(1);
    assert(finished == 1 && !cb_inflight && !open_blocks() && set_aside() == list);
    // Its place goes to another block, and then its report comes after all: that one stays open, and nothing is counted twice.
    int b = block();
    assert(nq_b[0].offen == 1 && nq_b[0].wert == 2);
    back(end(), nil);
    const int came = after_all;
    back(a, nil);
    assert(finished == 1 && cb_inflight == 1 && open_blocks() == 1 && after_all == came + 1);
    signal_nach(2);
    back(b, nil);
    assert(finished == 2 && !cb_inflight && !set_aside());

    // The report comes between the two looks, and its handler takes its time: that is the ordinary way.
    begin(1);
    a = block();
    back(end(), nil);
    signal_nach(1);
    look(1);
    within = ^{ look(8); assert(!finished && open_blocks() == 1); };
    back(a, nil);
    within = nil;
    assert(finished == 1 && !cb_inflight && !open_blocks());

    // One of several is missing: the ones behind it had their report, but did not count without it. That a later one of the second queue is done says as much as the value, should that be lost too.
    for (int by_order = 0; by_order < 2; by_order++) {
        begin(1);
        last_serial = 4;
        block();
        const int c = block(), e = end(), d = block(), f = end();
        back(e, nil);
        back(f, nil);
        if (!by_order) signal_nach(3);
        back(c, nil);
        back(d, nil);
        assert(finished == 4 && cb_inflight == 1);
        look(2);
        if (by_order && !list) { assert(finished == 4); signal_nach(3); look(2); }             // without the list there is only the value
        assert(finished == 6 && !cb_inflight && !open_blocks());
    }

    // Later blocks come back with an error, and macOS reports them first, in this order or in the other. The processor says the value behind them, so that the main queue does not wait for ever. None of
    // that says that the one before them is over: its memory must not be used again while it still runs.
    for (int turned = 0; turned < 2; turned++) {
        begin(1);
        a = block();
        back(end(), nil);
        b = block();
        const int c = block();
        back(end(), nil);
        back(turned ? c : b, hung());
        assert(nq_nach.signaledValue == (turned ? 3 : 2));
        back(turned ? b : c, hung());
        assert(nq_nach.signaledValue == 3);
        look(40);
        assert(!finished && cb_inflight == 1 && open_blocks() == 1);
        back(a, nil);
        assert(finished == 2 && !cb_inflight);
    }
    // Its own report is lost as well. It is over if the queue itself had come so far before the processor said more (0), if it goes on behind that (1), or if a later block is done without an error (2).
    for (int by = 0; by < 3; by++) {
        begin(1);
        a = block();
        back(end(), nil);
        if (!by) signal_nach(1);
        b = block();
        back(end(), nil);
        back(b, hung());
        assert(nq_nach.signaledValue == 2);
        if (by) {
            look(8);
            assert(!finished);
            const int c = block();
            back(end(), nil);
            if (by == 1) signal_nach(3); else back(c, nil);
            look(2);
            if (by == 2 && !list) { assert(!finished); signal_nach(3); }
        }
        look(2);
        assert(finished == last_serial && !cb_inflight && !open_blocks());
    }

    // No room for one more block on the second queue: it goes to the main one, which signals the value in its place. That one may have gone past a wait that macOS gave up on, so it proves nothing.
    begin(1);
    for (int i = 0; i < 64; i++) assert(order[block()].queue == (id)nq_queue);
    assert(order[block()].queue == m4_queue && told[1].by[64] == (id)nq_queue && told[1].by[65] == m4_queue);
    // The same with "cut" (ray-start.h), and there with one block ahead of it.
    begin(1);
    a = block();
    nq_hier = 1;
    b = block();
    nq_hier = 0;
    assert(order[a].queue == (id)nq_queue && order[b].queue == m4_queue && told[1].by[2] == m4_queue);
    m = end();
    signal_nach(2);
    look(8);
    assert(!finished && cb_inflight == 3 && open_blocks() == 1);
    back(b, nil);
    back(m, nil);
    nq_nach.signaledValue = 1;                                 // (an event never does that; as if it had not come yet)
    look(2);
    assert(finished == 1 && !cb_inflight);
    printf("ok: a block without a report, %s the list of open orders\n", list ? "with" : "without");
} return 0; }
OBJC
} > "$tmp/check.m"

clang -Wall -Wno-unused-function -Wno-unused-variable -Wno-unguarded-availability-new -fobjc-arc -mmacosx-version-min=26.0 -framework Foundation -framework Metal \
    "$tmp/check.m" -o "$tmp/check"
export WINMAC_M4_RT_QUEUE2=1
unset WINMAC_M4_RESID_WARTEN WINMAC_M4_FLUG WINMAC_M4_NOTBREMSE WINMAC_M4_WEITER WINMAC_METAL_CPU_TIMES
WINMAC_M4_FLUG=1 "$tmp/check" 2> /dev/null
"$tmp/check" 2> /dev/null
