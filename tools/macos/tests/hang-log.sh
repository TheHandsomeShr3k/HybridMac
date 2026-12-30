#!/bin/sh
# What the bridge says when an order of the GPU has failed (lines with [winmac-hang]): the table of the last orders of all queues, the last
# programs and what they do, the passes, what the time marks say about the pass it stopped in, and when they come on (WINMAC_M4_PASS_PROFILE=1, WINMAC_M4_MARKS_AFTER_ERROR).
# The bridge's own text with made-up orders and made-up marks. No GPU is asked for anything.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
bridge="$root/tools/macos/metal-bridge.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-hang-log.XXXXXX")"
trap 'rm -f "$tmp/check.m" "$tmp/check"; rmdir "$tmp"' EXIT

{
    cat <<'OBJC'
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <assert.h>
#include <mach/mach.h>
#include <mach/mach_vm.h>
#include <math.h>
#include <os/lock.h>
#include <pthread.h>
#include <stdatomic.h>
#include <unistd.h>
typedef unsigned long long u64;
static double now = 1000;
static double tl_now(void) { return now; }
static u64 now_ns(void) { return (u64)(now * 1e9); }
@interface Event : NSObject { @public u64 value; } @end
@implementation Event - (uint64_t)signaledValue { return value; } @end
static id<MTLSharedEvent> nq_vor, nq_nach, m4_pres_done_event;
#define P "abc0" "0000" "0000"        // how the made-up programs begin, each with four more digits
static u64 m4_ph_get(u64 h) { return h > 9000 ? 0 : ((u64)0xabc << 52) + h; }     // the pipelines of this library's own programs have no hash
static uint32_t m4_ph_marks(u64 h);
static _Atomic u64 m4_done_serial;
static _Atomic int cb_inflight;
static char said[1 << 18];
static ssize_t took(int fd, const void *p, size_t n)
{
    const size_t at = strlen(said);
    assert(fd == 2 && at + n < sizeof said);
    memcpy(said + at, p, n);
    said[at + n] = 0;
    return (ssize_t)n;
}
#define write took
#define fprintf(where, ...) snprintf(said + strlen(said), sizeof said - strlen(said), __VA_ARGS__)
static void wk_report(char kind, u64 frame, double end, u64 seen) { (void)kind; (void)frame; (void)end; (void)seen; }
static void al_pair_over(char art, u64 count, double from, double to, int well) { (void)art; (void)count; (void)from; (void)to; (void)well; }
static void sp_order(char kind, u64 picture, double from, double to, int well) { (void)kind; (void)picture; (void)from; (void)to; (void)well; }
static double chip_works;                          // what the pace of the title is told of the chip's work
static void fn_works(double from, double to) { chip_works += to - from; }
OBJC
    cat "$root/tools/metal/bridge/error-reason.h"
    sed -n '/^static int m4_pass_profile_on(void)/,/^}/p; /^static int m4_prof_log(void)/,/^}/p' "$bridge"
    cat "$root/tools/metal/bridge/marks-after-error.h"
    sed -n '/^\/\/ ---- begin zeittafel/,/^\/\/ ---- end zeittafel/p' "$bridge"
    sed -n '/^static void tm_zeit(/,/^}/p' "$bridge"
    sed -n '/^static void tm_mfx(/,/^}/p' "$bridge"
    sed -n '/^static void hf_sag(.*)  *\/\/ past/,/^}/p' "$bridge"
    sed -n '/^#define M4_PROF_PASS_MAX_PIPES/p; /^struct m4_prof_pass {/,/^};/p' "$bridge"
    sed -n '/^#define MFX_DIRECT_PASS /p' "$root/tools/metal/bridge/mfx-direct.h"
    sed -n '/^\/\/ ---- begin marken/,/^\/\/ ---- end marken/p' "$bridge"
    cat "$root/tools/metal/bridge/group-counts.h"
    cat "$root/tools/metal/bridge/program-marks.h"
    cat "$root/tools/metal/bridge/order-programs.h"
    sed -n '/^struct m4_cb_blackbox {/,/^static struct m4_cb_blackbox/p; /^static inline void m4_bb_note_[cr]s/,/^}/p' "$bridge"
    echo 'static void rl_say(int place, u64 submission, const char *queue) { (void)place; (void)submission; (void)queue; }      // ray-last.sh'
    sed -n '/^static _Atomic u64 m4_bb_err_dumps/p; /^static void m4_dump_slow_cb_blackbox(/,/^}/p' "$bridge"
    sed -n '/^static void hf_programme(/,/^}/p; /^static void hf_letzte(/,/^}/p' "$bridge"
    cat <<'OBJC'
#undef fprintf
static int count(const char *what)
{
    int n = 0;
    for (const char *p = said; (p = strstr(p, what)); p++) n++;
    return n;
}
#define SAYS(what) do { if (!strstr(said, what)) { printf("line %d: \"%s\" is missing in\n%s", __LINE__, what, said); exit(1); } } while (0)
#define SAYS_NOT(what) do { if (strstr(said, what)) { printf("line %d: \"%s\" should not be in\n%s", __LINE__, what, said); exit(1); } } while (0)

// ---- the orders ----
static NSError *lost(long code) { return [NSError errorWithDomain:MTL4CommandQueueErrorDomain code:code userInfo:nil]; }
static NSError *because(long code) { return [NSError errorWithDomain:MTL4CommandQueueErrorDomain code:1 userInfo:@{NSUnderlyingErrorKey: [NSError errorWithDomain:@"IOGPUCommandQueueErrorDomain" code:code userInfo:nil]}]; }
static void fresh(void)
{
    memset(zt_tab, 0, sizeof zt_tab);
    for (int i = 0; i < ZT_ZEILEN; i++) zt_stand[i] = 0;
    memset(&zt, 0, sizeof zt);
    zt_noch = 0;
    zt_naht = 0;
    said[0] = 0;
    now += 100;
}
// A picture: a part, a block of the second queue, the last part, which waits for it, and the present. The last part stays open if `leave`; its number.
static u64 picture(int n, double at, int leave)
{
    const u64 value = 100 + (u64)n;
    now = at;
    const u64 part = zt_neu('i', 0, (u64)n, (struct zt_warten){ value - 1, 0, 0 }, 0);
    const u64 block = zt_neu('b', 1, (u64)n, (struct zt_warten){ value, 0, 0 }, value);
    const u64 last = zt_neu('4', 0, (u64)n, (struct zt_warten){ value, 0, 0 }, 0);
    zt_ende(part, at + .001, at + .010, nil);
    zt_ende(block, at + .010, at + .014, nil);
    ((Event *)nq_nach)->value = value;
    if (leave) return last;
    zt_ende(last, at + .012, at + .030, nil);
    zt_ende(zt_neu('p', 2, (u64)n, (struct zt_warten){0}, 0), at + .030, at + .031, nil);
    return last;
}
static void orders(void)
{
    // As on an M3 Max: the GPU stands still for half a second, and that time belongs to no order.
    fresh();
    double t = now;
    for (int i = 1; i <= 40; i++, t += .040) picture(i, t, 0);
    assert(!said[0]);                                   // nothing is said while all is well
    u64 bad = picture(41, t, 1);
    now = t + .530;
    zt_ende(bad, t + .5291, t + .5296, lost(1));
    SAYS("order of submission 41 (main queue, kind 4) ended with error 1: it began on the GPU 529.10 ms after it was handed over and ended 0.50 ms later; reported 0.40 ms after that");
    SAYS("the order before it on this queue (submission 41) ended 519.10 ms before it began\n");
    SAYS("none of the orders below was running in the last 515.10 ms before it\n");
    SAYS("told to wait for value 141 of the second queue: that has come, the value is 141 now; the order that reports it (submission 41) ended 515.10 ms before this one began");
    SAYS(" ---- for 515.10 ms none of these orders was running ----");
    SAYS("main            41  4  ERROR 1, waits for 141 of the second queue\n");
    SAYS("second          41  b  ok, reports 141, waits for 141 of the main queue\n");
    SAYS("other           40  p  ok\n");
    assert(count(" ok") + count("ERROR") == 20);
    const size_t before = strlen(said);
    for (int i = 42; i < 50; i++) picture(i, t + .55 + (i - 42) * .040, 0);     // once more with what came behind it, and then no more
    assert(count("the last orders of all queues") == 1 && count("the same a few orders later") == 1);
    assert(strstr(said + before, "ERROR 1") && strstr(said + before, "main            43  i  ok"));

    // The same, but not everything is known: a picture that is not finished may have run in that time. Orders behind the one that failed, and a block that still waits, may not.
    for (int more = 0; more < 2; more++) {
        fresh();
        t = now;
        for (int i = 1; i <= 10; i++, t += .040) picture(i, t, 0);
        now = t;
        if (more) zt_neu('p', 2, 10, (struct zt_warten){0}, 0);
        zt_neu('b', 1, 11, (struct zt_warten){ 500, 0, 0 }, 500);                // the main queue has not come so far
        bad = zt_neu('4', 0, 11, (struct zt_warten){0}, 0);
        zt_neu('4', 0, 12, (struct zt_warten){0}, 0);
        zt_neu('b', 1, 12, (struct zt_warten){ 100, 0, 0 }, 501);
        ((Event *)nq_vor)->value = 100;
        now = t + .530;
        zt_ende(bad, t + .5291, t + .5296, lost(1));
        if (more) {
            SAYS("none of the finished orders was running in the last 538.10 ms before it; 1 whose times are not known may have been\n");
            SAYS(" ---- for 538.10 ms none of the finished orders was running, 1 whose times are not known may have been ----\n");
        } else {
            SAYS("none of the orders below was running in the last 538.10 ms before it\n");
            SAYS(" ---- for 538.10 ms none of these orders was running ----\n");
        }
        ((Event *)nq_vor)->value = 0;
    }

    // Side by side on one queue, and a block that failed and had not ended when the order that waited for it began. No time is ever negative.
    fresh();
    t = now;
    const u64 first = zt_neu('i', 0, 1, (struct zt_warten){0}, 0), lone = zt_neu('b', 1, 1, (struct zt_warten){ 1, 0, 0 }, 77), after = zt_neu('4', 0, 1, (struct zt_warten){ 77, 0, 0 }, 0);
    now = t + .1;
    ((Event *)nq_nach)->value = 77;
    zt_ende(first, t + .001, t + .020, nil);
    zt_ende(lone, t + .002, t + .015, lost(1));
    SAYS("order of submission 1 (second queue, kind b) ended with error 1");
    SAYS("another order was running when it began\n");
    zt_ende(after, t + .010, t + .030, lost(1));
    SAYS("the order before it on this queue (submission 1) ended 10.00 ms after it had begun\n");
    SAYS("the order that reports it (submission 1) ended with an error 5.00 ms after this one had begun\n");
    SAYS_NOT(" -10.00 ms");
    SAYS_NOT(" -5.00 ms");

    // Four of one blow, the value never came, and the GPU gave no times: a head for each, but one table before and one behind them.
    fresh();
    t = now;
    for (int i = 1; i <= 10; i++, t += .040) picture(i, t, 0);
    ((Event *)m4_pres_done_event)->value = 6;
    now = t;
    u64 open[4];
    for (int i = 0; i < 4; i++) open[i] = zt_neu('4', 0, 50 + (u64)i, (struct zt_warten){ 200, 7, i ? 0 : 9 }, 0);
    const u64 block = zt_neu('b', 1, 50, (struct zt_warten){ 200, 0, 0 }, 200);
    now = t + .3;
    for (int i = 0; i < 4; i++) zt_ende(open[i], 0, 0, lost(i ? 2 : 0));
    SAYS("order of submission 50 (main queue, kind 4) ended with error -1: the GPU gave no times for it; it was handed over 300.00 ms ago");
    SAYS("wait for value 200 of the second queue: that has NOT come, the value is 110 now; the order that reports it (submission 50) is not finished");
    SAYS("wait for present 7: that is NOT over");
    SAYS("not finished, handed over      0.00  second          50  b  open, reports 200, waits for 200 of the main queue");
    SAYS("ERROR -1, waits for 200 of the second queue, waits for present 7, waits for the Metal 3 queue (9)");
    SAYS("the last orders of all queues, in ms from when the one that failed was handed over:");
    assert(count("ended with error") == 4 && count("the last orders") == 1 && count("wait for value 200") == 1);        // the queue was told once
    zt_ende(block, 0, 0, nil);

    // As on an M1 Max: macOS stops an order, and the place for its end still holds what was there before. It was over when macOS said so, and no time in the log is longer than that.
    for (int twice = 0; twice < 2; twice++) {
        const double odd[] = { 0x5555555555555555p-0 / 1e9, 0 };
        fresh();
        t = now;
        for (int i = 1; i <= 10; i++, t += .040) picture(i, t, 0);
        bad = picture(11, t, 1);
        now = t + .100;
        zt_ende(bad, t + .015, odd[twice], lost(1));
        SAYS("order of submission 11 (main queue, kind 4) ended with error 1: it began on the GPU 15.00 ms after it was handed over and was reported 85.00 ms later; the GPU did not say when it ended\n");
        SAYS("        0.00      85.00      85.00  main            11  4  ERROR 1, its end is not known: reported then, waits for 111 of the second queue\n");
        SAYS("the order before it on this queue (submission 11) ended 5.00 ms before it began\n");
        picture(12, now, 0);
        bad = zt_neu('4', 0, 13, (struct zt_warten){0}, 0);                     // and what comes behind it is not "running when it began" for ever
        now += .050;
        zt_ende(bad, now - .010, now - .001, lost(1));
        SAYS("none of the orders below was running in the last 9.00 ms before it\n");
        SAYS_NOT("6148");
    }
    assert(zt_ende_um(5, 6, 7) == 6 && zt_ende_um(5, 6, 5.9) == 6 && zt_ende_um(5, 0, 7) == 7 && zt_ende_um(5, 9, 7) == 7 && zt_ende_um(5, 0, 4) == 5 && zt_ende_um(0, 0, 7) == 0);

    // Why it was, behind the code: in the line of the order, in the table, and as a number of its own in the GPUCLOCK line.
    fresh();
    t = now;
    bad = picture(1, t, 1);
    now = t + .100;
    zt_ende(bad, t + .015, t + .090, because(3));
    SAYS("order of submission 1 (main queue, kind 4) ended with error 1, inner 3, hang: it began on the GPU 15.00 ms after it was handed over and ended 75.00 ms later;");
    SAYS("        0.00      75.00      75.00  main             1  4  ERROR 1, inner 3, hang, waits for 101 of the second queue\n");
    bad = zt_neu('4', 0, 2, (struct zt_warten){0}, 0);
    zt_ende(bad, 0, 0, because(4));
    SAYS("order of submission 2 (main queue, kind 4) ended with error 1, inner 4, submissions ignored: the GPU gave no times for it; it was handed over 0.00 ms ago\n");
    said[0] = 0;
    tm_zeit('4', 7, 1, 2, 3, 4000000000ull, 1, nil);
    tm_zeit('4', 7, 1, 2, 3, 4000000000ull, 0, because(3));
    tm_zeit('p', 7, 1, 2, 3, 4000000000ull, 0, lost(1));
    tm_zeit('p', 7, 1, 2, 3, 4000000000ull, 0, nil);
    assert(!strcmp(said, "GPUCLOCK 4 7 1 2000000000 3000000000 4000000000 1\nGPUCLOCK 4 7 1 2000000000 3000000000 4000000000 0 3\n"
                         "GPUCLOCK p 7 1 2000000000 3000000000 4000000000 0 0\nGPUCLOCK p 7 1 2000000000 3000000000 4000000000 0 0\n"));
    // MetalFX' own order: work of the chip, but in a line that no launcher takes for an order of the picture (a kind of three letters, a word less). Without times there is none.
    said[0] = 0;
    const double then = now;
    now = 4;
    tm_mfx(7, 1, 2, 3);
    tm_mfx(7, 1, 0, 3);
    tm_mfx(7, 1, 3, 3);
    assert(!strcmp(said, "GPUCLOCK mfx 7 1 2000000000 3000000000 4000000000\n"));
    assert(chip_works > 4.999);                     // every order of both kinds, also one that failed
    now = then;

    // The brake: no error at all, one order stays open.
    fresh();
    t = now;
    for (int i = 1; i <= 10; i++, t += .040) picture(i, t, 0);
    picture(11, t, 1);
    now = t + 6;
    zt_bremse();
    SAYS("the last orders of all queues, in ms from now:");
    SAYS("not finished, handed over  -6000.00  main            11  4  open, waits for 111 of the second queue");

    // What the bridge holds back is not with the GPU. The table says so, behind what the GPU has got, and nobody takes it for one that may have been running.
    fresh();
    t = now;
    for (int i = 1; i <= 10; i++, t += .040) picture(i, t, 0);
    now = t;
    const u64 back = zt_neu('b', 1, 11, (struct zt_warten){ 111, 0, 0 }, 300);
    assert(zt_letzter() == back && !zt_letzter());
    zt_zurueck(back, 1);
    zt_neu('p', 2, 11, (struct zt_warten){0}, 0);       // a picture says nothing in here of what it waits for
    zt_zurueck(zt_letzter(), 1);
    bad = zt_neu('4', 0, 11, (struct zt_warten){ 300, 0, 0 }, 0);
    now = t + 1;
    zt_ende(bad, now - .010, now - .001, lost(1));
    SAYS("none of the orders below was running in the last 999.00 ms before it\n");
    SAYS("that has NOT come, the value is 110 now; the order that reports it (submission 11) is still held back by the bridge\n");
    said[0] = 0;
    zt_neu('p', 2, 12, (struct zt_warten){0}, 0);
    now += .5;
    zt_bremse();
    SAYS("not finished, handed over   -500.00  other           12  p  open\n[winmac-hang]    held by the bridge, since  -1500.00  ");       // these two first, for the GPU has the first of them
    SAYS("held by the bridge, since  -1500.00  second          11  b  the GPU has not got it, reports 300, waits for 111 of the main queue\n");
    SAYS("held by the bridge, since  -1500.00  other           11  p  the GPU has not got it\n");
    said[0] = 0;
    zt_zurueck(back, 0);                                // it goes to its queue now: from here on it is an order like any other
    now += .2;
    zt_bremse();
    SAYS("not finished, handed over   -200.00  second          11  b  open, reports 300");
    assert(count("held by") == 1);
    zt_ende(back, now - .150, now - .050, lost(1));
    SAYS("it began on the GPU 50.00 ms after it was handed over and ended 100.00 ms later");
    zt_zurueck(back, 1);                                // too late, and one that was never in the table
    zt_zurueck(0, 1);
    said[0] = 0;
    zt_bremse();
    assert(count("held by") == 1);

    // More errors than anyone reads.
    fresh();
    for (int i = 0; i < 400; i++) { now += .040; const u64 n = zt_neu('4', 0, (u64)i, (struct zt_warten){0}, 0); zt_ende(n, now, now + .01, lost(1)); }
    assert(count("ended with error") == ZT_FEHLER + 16 && count("the last orders of all queues") == ZT_FEHLER && count("the same a few orders later") == ZT_FEHLER);

    // Many open ones, and an order whose line has been used again.
    fresh();
    const u64 gone = zt_neu('4', 0, 1, (struct zt_warten){0}, 0);
    for (int i = 0; i < 200; i++) zt_neu('4', 0, 2, (struct zt_warten){0}, 0);
    zt_ende(gone, now, now + .01, lost(1));
    SAYS("an order ended with an error, but it is not in the table any more\n");
    SAYS("and 116 more that are not finished");
}
// Three queues hand over and finish, a fourth thread reads the table all the while: it never shows half a line.
static _Atomic int busy;
static void *queue(void *arg)
{
    const int q = (int)(intptr_t)arg;
    for (u64 i = 1; i <= 200000; i++) {
        const u64 one = zt_neu("4bp"[q], q, i, (struct zt_warten){0}, i), two = zt_neu("4bp"[q], q, i, (struct zt_warten){0}, i);
        if (i % 3 == 0) { zt_zurueck(one, 1); zt_zurueck(two, 1); zt_zurueck(one, 0); zt_zurueck(two, 0); }
        zt_ende(one, (double)i, (double)(i + 1), nil);
        zt_ende(two, (double)i, (double)(i + 1), nil);
    }
    atomic_fetch_sub(&busy, 1);
    return NULL;
}
static void threads(void)
{
    static struct zt_bild b;
    u64 lines = 0;
    pthread_t th[3];
    fresh();
    now = 1e6;                                          // their times are made of their numbers, and none is still to come
    atomic_store(&busy, 3);
    for (int q = 0; q < 3; q++) pthread_create(&th[q], NULL, queue, (void *)(intptr_t)q);
    while (atomic_load(&busy)) {
        zt_abschreiben(&b);
        for (int i = 0; i < b.n; i++, lines++) {
            const struct zt_zeile *z = &b.z[i];
            assert(z->nr && z->serie == z->meldet && z->art == "4bp"[z->schlange] && (z->offen || (z->von == (double)z->serie && z->bis == z->von + 1)));
        }
    }
    for (int q = 0; q < 3; q++) pthread_join(th[q], NULL);
    zt_abschreiben(&b);
    assert(lines && b.n == ZT_ZEILEN && !said[0]);
}

// ---- the marks ----
enum { PASSES = 34 };
static struct m4_prof_pass pass[PASSES];
static u64 ts[2 * PASSES];
static const double began = 2000.0;                     // s, the begin of the order
static void marks(int upto)                             // each pass takes 1 ms, with 0.5 ms behind it. The marks from `upto` on were not written
{
    memset(pass, 0, sizeof pass);
    said[0] = 0;
    for (int i = 0; i < PASSES; i++) {
        struct m4_prof_pass *p = &pass[i];
        p->kind = i % 3 == 0 ? 0 : i == 32 ? 2 : 1;
        p->s_idx = (uint16_t)(2 * i);
        p->e_idx = (uint16_t)(2 * i + 1);
        p->w = 1280; p->h = 720;
        p->n_pipes = i == 32 ? 0 : (uint8_t)(i % 20 + 1);
        for (int k = 0; k < p->n_pipes; k++) p->pipes[k] = (u64)(i * 100 + k + 1);
        p->disp = 3; p->ind_disp = 4;
        for (int e = 0; e < 2; e++) ts[2 * i + e] = 2 * i + e < upto ? (u64)((began + .002 + i * .0015 + e * .001) * 24e6 + .5) : 0;
    }
}
static void judge(double start) { said[0] = 0; m4_marken(pass, PASSES, ts, 2 * PASSES, 0, 7, "main", start, 0, 0, 5); }
static void passes(void)
{
    marks(33);                                          // the begin of pass 17 is there, its end is not
    judge(began);
    SAYS("order of submission 7 (main queue): the last pass that surely ended is 16 of 34 (render 1280x720, 16 programs, the first " P "05dd, the last " P "05ec); behind it, without an end: "
         "pass 17 (compute, 17 programs, the first " P "0641, the last " P "0651; 4 indirect calls) with a mark at its begin, then pass 18 (compute, 18 programs, the first " P "06a5, the last " P "06b6; 4 indirect calls), and 16 more\n");
    SAYS("One that is missing: it was not written, no more than that.");
    SAYS("passes 11 to 20 of 34, in ms from the begin of the order; the last mark is at 26.000:");
    SAYS("> pass 17: begin 26.000 end - | compute");
    SAYS("  pass 16: begin 24.500 end 25.500 | render 1280x720");
    SAYS("  pass 18: begin - end - ");
    SAYS("dispatches 3 and 4 indirect");
    judge(0);                                           // no times from the GPU
    SAYS("in ms from the first mark; the last mark is at 24.000:");
    judge(began - 500);                                 // another clock
    SAYS("in ms from the first mark (its clock is not that of the orders, so they may be wrong);");
    assert(count("no more than that") == 0);            // explained once

    marks(32);
    judge(began);
    SAYS("the last pass that surely ended is 16 of 34 (render 1280x720, 16 programs,");
    SAYS("the last " P "0651; 4 indirect calls), then pass 18 (");
    SAYS_NOT("with a mark at its begin");
    marks(1);
    judge(began);
    SAYS("(main queue): no pass is known to have ended; without an end: pass 1 (render 1280x720, program " P "0001) with a mark at its begin, then pass 2 (compute, 2 programs,");

    pass[0].pipes[0] = 9999;                            // one of this library's own programs
    judge(began);
    SAYS("without an end: pass 1 (render 1280x720, program pipe:0x270f) with");

    marks(0);
    judge(began);
    SAYS("none of its 68 time marks was written, so no pass is known to have begun; without an end: pass 1 (render 1280x720, program " P "0001), then pass 2 (");
    SAYS_NOT("passes 1 to");
    for (int i = 0; i < 2 * PASSES; i++) ts[i] = ~0ull;                         // Metal's other word for "no value"
    judge(began);
    SAYS("none of its 68 time marks was written,");

    marks(2 * PASSES);
    judge(began);
    SAYS("every pass had ended: all 34 have the mark at their end; the longest was pass ");
    for (int i = 40; i < 2 * PASSES; i++) ts[i] += 12000000;                    // half a second between pass 20 and pass 21
    judge(began);
    SAYS("every pass had ended: all 34 have the mark at their end; the longest time was 500.50 ms between pass 20 and pass 21\n");
    SAYS("> pass 20: ");
    marks(2 * PASSES);
    for (int i = 41; i < 2 * PASSES; i++) ts[i] += 12000000;                    // half a second in pass 21
    judge(began);
    SAYS("the longest was pass 21 (compute, program " P "07d1) with 501.00 ms\n");

    marks(33);                                          // the end of pass 12 and all of pass 14 are missing, but what is behind them is marked, so they are done
    ts[23] = ts[26] = ts[27] = 0;
    judge(began);
    SAYS("the last pass that surely ended is 16 of 34 (");
    SAYS("without an end: pass 17 (");
    SAYS(", and 16 more; 2 of those that ended lack a mark too\n");
    marks(2 * PASSES);
    ts[23] = 0;
    judge(began);
    SAYS("every pass had ended: the last of all 34 has the mark at its end, and 1 before it lack one; the longest was pass ");

    // The chip stood in pass 5 for half a second, and macOS took it away: no mark at its end and none of the next six passes, then the order goes on. No pass with both marks took long.
    marks(2 * PASSES);
    for (int i = 9; i < 22; i++) ts[i] = 0;
    for (int i = 22; i < 2 * PASSES; i++) ts[i] += 12000000;
    judge(began);
    SAYS("every pass had ended: the last of all 34 has the mark at its end, and 7 before it lack one; the longest was pass ");
    SAYS("order of submission 7 (main queue): the longest step from one mark to the next is 510.50 ms, with 13 marks missing in it. In it: pass 5 (compute, 5 programs, the first " P "0191, the last " P "0195; a begin and no end), pass 6 (");
    SAYS("; no mark), pass 11 (");
    marks(1);
    judge(began);
    SAYS_NOT("the longest step");                       // one mark makes no step
    marks(33);
    judge(began);
    SAYS("the longest step from one mark to the next is 1.00 ms, with 0 marks missing in it. In it: pass ");

    // A pass with nothing but indirect calls that were told zero groups looks as if it had not ended.
    static uint32_t told[8][3];
    for (int i = 0; i < 8; i++) gc_note((const uint8_t *)told[i], (u64)i, 1, 65535);
    gc_close(5);
    marks(33);
    for (int i = 16; i < 18; i++) { pass[i].disp = 0; pass[i].gc_from = (uint16_t)(4 * (i - 16)); pass[i].gc_n = 4; }
    judge(began);
    SAYS("pass 17 (compute, 17 programs, the first " P "0641, the last " P "0651; nothing but 4 indirect calls, told 0 groups together) with a mark at its begin, then pass 18 (compute, ");
    SAYS("told 0 groups together), then pass 19 (render 1280x720, 19 programs, the first " P "0709, the last " P "071b), and 15 more; a pass with nothing but indirect calls that were all told zero groups is done ");
    SAYS("dispatches 0 and 4 indirect (4 of them told 0 groups), draws");
    told[6][0] = 100; told[6][1] = 20; told[6][2] = 1;
    judge(began);
    SAYS("the last " P "06b6; nothing but 4 indirect calls, told 2000 groups together), and 16 more; a pass with nothing but");     // 17 may be done, 18 not
    told[1][0] = told[1][1] = told[1][2] = 3;
    judge(began);
    SAYS("nothing but 4 indirect calls, told 27 groups together) with a mark at its begin");
    SAYS_NOT("zero groups");
    pass[16].gc_n = 3;                                  // one whose number nobody noted, and none of them
    told[1][0] = 0;
    judge(began);
    SAYS("nothing but 4 indirect calls, 3 of them told 0 groups together) with");
    SAYS("zero groups is done");
    pass[16].gc_n = 0;
    judge(began);
    SAYS("nothing but 4 indirect calls) with");
    SAYS("zero groups is done");
    pass[16].disp = 1;                                  // work of its own too
    judge(began);
    SAYS("; 4 indirect calls) with");
    SAYS_NOT("zero groups");
    for (int i = 16; i < PASSES; i++) { pass[i].disp = 0; pass[i].kind = 1; pass[i].gc_n = 0; }     // not without end
    judge(began);
    SAYS("then pass 22 (");
    SAYS_NOT("then pass 23 (");
    SAYS(", and 12 more; a pass with nothing but");

    marks(33);                                          // no room for all marks, and none at all
    said[0] = 0;
    m4_marken(pass, PASSES, ts, 20, 5, 0, "second", began, 0, 1, -1);
    SAYS("order of submission 0 (second queue): the last pass that surely ended is 10 of 34 (");
    SAYS("; 5 passes more got no marks, there was no room\n");
    said[0] = 0;
    m4_marken(pass, 0, NULL, 0, 0, 8, "second", began, 0, 0, -1);
    SAYS("order of submission 8 (second queue): it has no pass with time marks\n");

    marks(65);                                          // the block of ray tracing structures, still open
    said[0] = 0;
    m4_marken(pass + 32, 1, ts, 66, 0, 9, "second", 0, 1, 1, -1);
    SAYS("order of submission 9 (second queue): not finished, and read while the GPU had it, so there may be more marks. So far: no pass is known to have ended; without an end: pass 1 (ray tracing structures) with a mark at its begin\n");
}

// ---- when the marks come on ----
static void after_error(void)
{
    const char *const profile = getenv("WINMAC_M4_PASS_PROFILE"), *const minutes = getenv("WINMAC_M4_MARKS_AFTER_ERROR");
    const u64 minute = 60000000000ull;
    u64 t = 1000 * minute;
    said[0] = 0;
    assert(m4_prof_log() == (profile && !getenv("WINMAC_M4_PROF_LOG")));        // the sums every five seconds: only where somebody asked for the marks
    if (profile || (minutes && !atoi(minutes))) {       // they are on already, or never come on
        const int as_set = profile ? atoi(profile) : 0;
        assert(mk_now(t) == as_set);
        mk_lost(41);
        for (int i = 0; i < 30; i++, t += minute) assert(mk_now(t) == as_set);
        assert(!said[0]);
        return;
    }
    const int n = minutes ? atoi(minutes) : 10;
    char on[80], off[80];
    snprintf(on, sizeof on, "so they end %d minutes after the last error", n);
    snprintf(off, sizeof off, "%d minutes without another error: the passes get no more time marks", n);
    for (int i = 0; i < 30; i++, t += minute) assert(!mk_now(t));
    assert(!said[0]);
    mk_lost(41);
    assert(mk_now(t) == 1);                             // passes only, and none of them is parted for it
    SAYS("submission 41 was lost: from here on every pass gets a time mark at its begin and at its end");
    SAYS(on);
    said[0] = 0;
    assert(mk_now(t + n * minute - 1) == 1);
    mk_lost(77);                                        // one more: from there on it counts anew
    t += n * minute - 1;
    assert(mk_now(t) == 1 && mk_now(t + n * minute - 1) == 1);
    assert(!said[0]);
    t += n * minute;
    assert(!mk_now(t) && !mk_now(t + 1));
    SAYS(off);
    assert(count("\n") == 1);
    said[0] = 0;
    mk_lost(0);                                         // and again. A part of an order has the number of its submission, but a 0 would do as well
    assert(mk_now(t) == 1);
    SAYS("submission 0 was lost: ");
    said[0] = 0;
    mk_without();                                       // Metal gives out no memory for them
    SAYS("there is no memory for time marks to be had");
    said[0] = 0;
    mk_lost(99);
    assert(!mk_now(t) && !mk_now(t + 1) && !said[0]);
}

// ---- the programs of a pass the GPU stood in get passes of their own ----
static int stood(int marks_there, double end)       // m4_marken_stand() for an order that ended at `end` (s). How many programs are apart now
{
    said[0] = 0;
    m4_marken_stand(pass, PASSES, ts, marks_there, end);
    return atomic_load(&mk_programs);
}
static void apart(void)
{
    const char *const profile = getenv("WINMAC_M4_PASS_PROFILE"), *const minutes = getenv("WINMAC_M4_MARKS_AFTER_ERROR");
    const int hears = profile ? atoi(profile) == 1 && getenv("WINMAC_M4_PROF_LOG") : !(minutes && !atoi(minutes)), usual = profile ? atoi(profile) : 1;
    const u64 half = 12000000;                          // half a second of the marks' clock
    const double last = began + .002 + (PASSES - 1) * .0015 + .001;
    u64 t = 100000 * 60000000000ull;
    mk_none = 0;
    mk_lost(1);
    marks(2 * PASSES);
    assert(!stood(2 * PASSES, last + .001) && !said[0]);                     // nothing took long
    if (profile || hears) assert(mk_now(t) == usual);
    said[0] = 0;
    for (int i = 9; i < 2 * PASSES; i++) ts[i] += half;                         // pass 5, five programs, one of them this library's own
    pass[4].pipes[2] = 9999;
    if (!hears) {                                       // no marks after an error, or somebody measures
        assert(!stood(2 * PASSES, last + .5) && !said[0] && mk_now(t) == (profile ? usual : 0) && !mk_apart(m4_ph_get(401)));
        return;
    }
    if (atoi(getenv("WINMAC_M4_RAY_START") ?: "0")) {   // an M3 or M4: the pass is named, and it stays whole
        assert(mk_now(t) == usual && !stood(2 * PASSES, last + .5) && !mk_apart(m4_ph_get(401)));
        SAYS("it stood in pass 5. Its 5 programs stay in one pass: parting them made chips like this one stop more often (WINMAC_M4_RAY_START)");
        SAYS_NOT("a pass of their own");
        const int then = profile ? usual : 0;           // the place is known, so the marks end. With the hang log on they stay
        assert(mk_now(t) == then);
        if (!profile) SAYS("the time marks have said where the GPU stood, so the passes get no more of them until the game is started again");
        assert(!stood(2 * PASSES, last + .5) && !said[0] && mk_now(t) == then);         // both are said once
        mk_lost(5);
        assert(mk_now(t) == then && mk_now(t + 60000000000ull) == then && !said[0]);
        return;
    }
    assert(stood(2 * PASSES, last + .5) == 4);
    SAYS("it stood in pass 5. From here on 4 of its programs get a pass of their own while there are time marks");
    assert(mk_now(t) == 3 && mk_apart(m4_ph_get(401)) && mk_apart(m4_ph_get(405)) && !mk_apart(m4_ph_get(406)) && !mk_apart(0));
    assert(stood(2 * PASSES, last + .5) == 4 && !said[0]);                      // once more: they are apart already
    marks(2 * PASSES);
    for (int i = 33; i < 2 * PASSES; i++) ts[i] += half;                        // pass 17 has 17 programs, pass 21 one, and pass 4 draws
    assert(stood(2 * PASSES, last + .5) == 4 && !said[0]);
    marks(2 * PASSES);
    for (int i = 41; i < 2 * PASSES; i++) ts[i] += half;
    assert(stood(2 * PASSES, last + .5) == 4 && !said[0]);
    marks(2 * PASSES);
    for (int i = 7; i < 2 * PASSES; i++) ts[i] += half;
    assert(stood(2 * PASSES, last + .5) == 4 && !said[0]);
    marks(2 * PASSES);
    for (int i = 16; i < 2 * PASSES; i++) ts[i] += half;                        // between two passes
    assert(stood(2 * PASSES, last + .5) == 4 && !said[0]);
    marks(15);                                          // the begin of pass 8 is the last mark there is
    const double from = began + .002 + 7 * .0015;
    assert(stood(15, from + .049) == 4 && stood(15, 0) == 4 && stood(15, from + 500) == 4 && !said[0]);        // not long, no time from the GPU, another clock
    assert(stood(15, from + .102) == 12);
    SAYS("it stood in pass 8. From here on 8 of its programs");
    marks(21);                                          // pass 11 has eleven: there is no room for all of them, so for none
    assert(stood(21, from + .102) == 12 && !said[0] && !mk_apart(m4_ph_get(1001)));
    for (int i = 0; i < 12; i++) t += 60000000000ull;
    if (!profile) {                                     // the marks end, and with the next error both are back
        assert(!mk_now(t));
        mk_lost(2);
    }
    assert(mk_now(t) == 3);
    said[0] = 0;
}

// ---- the programs ----
static struct m4_cb_blackbox b;
static void begin(void) { memset(&b, 0, sizeof b); said[0] = 0; }
static void compute(u64 program, uint32_t direct, uint32_t told) { m4_bb_note_cs(&b, program); b.n_disp += direct; b.n_ind_c += told; }
static void draw(u64 program, uint32_t direct, uint32_t told) { m4_bb_note_rs(&b, program); b.n_draw_direct += direct; b.n_ind_d += told; }
static struct pl_pass *section(int kind, int w, int h, int waits, int format)
{
    struct pl_pass *const p = pl_begin(kind, m4_bb_counts(&b, kind));
    p->w = (uint16_t)w; p->h = (uint16_t)h; p->waits = (uint8_t)waits; p->format[0] = (uint16_t)format;
    return p;
}
static void ended(int place)
{
    m4_cb_bb[place] = b;
    op_close(place);
    op_say("slow-cb-cs", &op_orders[place][OP_COMPUTE], m4_bb_rufe(&b, OP_COMPUTE), m4_bb_told(&b, OP_COMPUTE));
    op_say("slow-cb-rs", &op_orders[place][OP_DRAW], m4_bb_rufe(&b, OP_DRAW), m4_bb_told(&b, OP_DRAW));
}
static void programs(void)
{
    begin();
    for (u64 i = 1; i <= 5; i++) compute(i % 2 ? i : 9999, (uint32_t)i, 10);
    compute(3, 1, 0);                                   // a second time, and set once more without a change
    compute(3, 1, 0);
    draw(7, 0, 0);                                      // set, and nothing drawn
    ended(3);
    assert(!strcmp(said, "  [slow-cb-cs each once, with its calls 1-4/4] " P "0001 x11:I pipe:0x270f x26:I " P "0003 x15:I " P "0005 x15:I\n"
                         "  [slow-cb-cs in order 1-6/6] " P "0001 pipe:0x270f " P "0003 pipe:0x270f " P "0005 " P "0003\n"
                         "  [slow-cb-rs each once, with its calls 1-1/1] " P "0007 x0\n"
                         "  [slow-cb-rs in order 1-1/1] " P "0007\n"));

    // As an order of the game: far more programs than there are in the last 128 changes. Each of the 700 comes twice, and 14 of them have all the calls. Nothing is left from the order before.
    begin();
    for (int round = 0; round < 2; round++) for (u64 i = 1; i <= 700; i++) { compute(i, i % 50 == 0 ? 3 : 0, i % 50 == 0 ? 4 : 0); if (i <= 300) draw(1 + i % 3, 1, 0); }
    ended(3);
    SAYS("[slow-cb-cs each once, with its calls 1-8/700] " P "0001 x0 " P "0002 x0 ");
    SAYS("[slow-cb-cs each once, with its calls 345-352/700] " P "0159 x0 " P "015a x0 " P "015b x0 " P "015c x0 " P "015d x0 " P "015e x14:I " P "015f x0 " P "0160 x0\n");
    SAYS("[slow-cb-cs each once, with its calls 697-700/700] " P "02b9 x0 " P "02ba x0 " P "02bb x0 " P "02bc x14:I\n");
    SAYS("[slow-cb-cs in order 1273-1280/1400] " P "023d ");
    SAYS("[slow-cb-cs in order 1393-1400/1400] ");
    SAYS("[slow-cb-rs each once, with its calls 1-3/3] " P "0002 x200 " P "0003 x200 " P "0001 x200\n");
    SAYS("[slow-cb-rs in order 593-600/600]");
    assert(count(" x14") == 14 && count("cs in order") == 16 && count("rs in order") == 16 && count("\n") == 88 + 16 + 1 + 16);
    assert(op_orders[3][OP_COMPUTE].n == 1400 && !op_open[OP_COMPUTE].n && !op_open[OP_DRAW].all);

    // The flight recorder says it of an order that is still open: all of them, or the first four and the last six.
    said[0] = 0;
    hf_programme("Rechnen", &op_orders[3][OP_COMPUTE], m4_bb_rufe(&b, OP_COMPUTE), m4_bb_told(&b, OP_COMPUTE), 1);
    hf_letzte("Rechnen", &op_orders[3][OP_COMPUTE], OP_LAST);
    SAYS("FLUG   Rechnen, 700 Programme, jedes mit der Zahl seiner Aufrufe, 1 bis 64: " P "0001 x0 ");
    SAYS(", 641 bis 700: " P "0281 x0 ");
    SAYS("FLUG   Rechnen, die letzten in ihrer Reihenfolge, 128 Programme: " P "023d ");
    assert(count("\n") == 12 && count(" x14") == 14 && said[strlen(said) - 2] == 'c');
    said[0] = 0;
    hf_programme("Rechnen", &op_orders[3][OP_COMPUTE], m4_bb_rufe(&b, OP_COMPUTE), m4_bb_told(&b, OP_COMPUTE), 0);
    assert(count(" x") == 10 && count("\n") == 1);
    SAYS(P "0004 x0 .. " P "02b7 x0 ");

    // More changes than there is room for: what is known is said, and that it is not all.
    begin();
    for (u64 i = 0; i < OP_MOST + 60; i++) compute(1 + i % 90, 1, 0);
    ended(4);
    SAYS("[slow-cb-cs each once, with its calls 1-8/90] " P "0001 x23 ");
    SAYS(" " P "0043 x23 " P "0044 x23 " P "0045 x22 ");    // 0044 is the last one that had room
    SAYS("[slow-cb-cs] no room for the last 60 changes of the program, so there may be more programs, and the last calls are not counted\n");
    SAYS("[slow-cb-cs in order 2041-2048/2108] ");
    begin();                                            // and programs whose names meet in the same place
    for (u64 i = 0; i < 1500; i++) compute((i + 1) << 32, 2, 0);
    ended(63);
    assert(count(" x2") == 1500 && !op_orders[63][OP_DRAW].n);

    // What it costs a frame: 2700 changes in 17 orders of 12 passes.
    const u64 from = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
    for (int frame = 0; frame < 1000; frame++)
        for (int k = 0; k < 17; k++) {
            memset(&b, 0, sizeof b);
            for (u64 i = 1; i <= 80; i++) { if (i % 7 == 0) section((int)i % 2, 1920, 1080, PL_ALL, 115); compute(1 + (i * 7 + (u64)k) % 400, 1, 0); draw(1 + (i * 5 + (u64)k) % 300, 1, 0); }
            m4_cb_bb[(frame * 17 + k) & 63] = b;
            op_close((frame * 17 + k) & 63);
        }
    const double us = (clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - from) / 1e6;
    assert(us < 500);                                   // with the checks of the sanitizers on
}

// ---- beside one that went well ----
static void beside(void)
{
    for (int i = 0; i < OP_ORDERS; i++) op_forget(i);
    begin();
    section(OP_COMPUTE, 0, 0, PL_ALL, 0);
    for (u64 i = 1; i <= 8; i++) compute(i, 1, 0);
    m4_cb_bb[10] = b; op_close(10);
    const struct pl_counts lost[OP_KINDS] = { m4_bb_counts(&b, OP_COMPUTE), m4_bb_counts(&b, OP_DRAW) };
    said[0] = 0;
    op_beside(10, 50, 0, "main", lost);
    assert(!strcmp(said, "[winmac-hang] order of submission 50 (main queue), beside others: none of the last 63 that went well is like it\n"));

    // Orders that went well: one with the same programs on the other queue, one that shares too few, two with 8 of 10, of which the later one counts, and one more of the same that hung itself.
    for (int i = 0; i < 5; i++) {
        begin();
        section(OP_COMPUTE, 0, 0, PL_ALL, 0);
        for (u64 k = 1; k <= (i == 1 ? 2 : 8); k++) compute(k, 1, 0);
        if (i == 1) for (u64 k = 0; k < 6; k++) compute(100 + k, 1, 0);
        section(OP_DRAW, 8, 8, PL_ALL, 70);
        if (i >= 2) { draw(21, 3, 0); compute(9999, 2, 0); }
        m4_cb_bb[11 + i] = b; op_close(11 + i);
        if (i != 4) op_went_well(11 + i, 40 + (u64)i, i == 0, 12.345, m4_bb_counts(&b, OP_COMPUTE), m4_bb_counts(&b, OP_DRAW));
    }
    said[0] = 0;
    op_beside(10, 50, 0, "main", lost);
    assert(!strcmp(said, "[winmac-hang] order of submission 50 (main queue), beside submission 43, which went well in 12.35 ms (80 % of the programs of both are the same): 1 passes, there 2; 0 drawing calls, there 3; "
                         "8 computing calls, there 10\n"
                         "  [slow-cb-beside] only in that one: 1 drawing program: " P "0015 x3; 1 computing program: pipe:0x270f x2\n"));

    // The other way round: what only the one that hung had, no more than eight of a kind by name. A place that another order has got counts no more.
    begin();
    section(OP_COMPUTE, 0, 0, PL_ALL, 0);
    for (u64 i = 1; i <= 19; i++) compute(i, 0, 2);
    draw(801, 7, 0);
    m4_cb_bb[14] = b; op_close(14);
    assert(!op_is_well[14]);
    const struct pl_counts more[OP_KINDS] = { m4_bb_counts(&b, OP_COMPUTE), m4_bb_counts(&b, OP_DRAW) };
    for (int i = 12; i < 14; i++) op_forget(i);
    begin();
    section(OP_COMPUTE, 0, 0, PL_ALL, 0);
    for (u64 i = 1; i <= 9; i++) compute(i, 1, 0);
    m4_cb_bb[12] = b; op_close(12);
    op_went_well(12, 60, 0, 1, m4_bb_counts(&b, OP_COMPUTE), m4_bb_counts(&b, OP_DRAW));
    said[0] = 0;
    op_beside(14, 61, 0, "main", more);
    SAYS("beside submission 60, which went well in 1.00 ms (45 % of the programs of both are the same): 1 passes, there 1; 7 drawing calls, there 0; 38 computing calls, there 9\n");
    SAYS("  [slow-cb-beside] only in this one: 1 drawing program: " P "0321 x7:L; 10 computing programs: " P "000a x2:I " P "000b x2:I ");
    SAYS(" " P "0011 x2:I and 2 more\n");
    assert(count("\n") == 2);

    // The longest there can be: nothing is written past the line.
    for (int i = 0; i < OP_ORDERS; i++) {
        begin();
        for (u64 k = 0; k < OP_MOST; k++) { compute(0xfffffffffffe0000 + k + (i == 7) * 9 * 65536, 4000000, 0); draw(0xffffffffffff0000 + k, 4000000, 0); }
        m4_cb_bb[i] = b; op_close(i);
        if (i != 7) op_went_well(i, (u64)i, 0, 1, m4_bb_counts(&b, OP_COMPUTE), m4_bb_counts(&b, OP_DRAW));
    }
    said[0] = 0;
    const struct pl_counts most[OP_KINDS] = { m4_bb_counts(&m4_cb_bb[7], OP_COMPUTE), m4_bb_counts(&m4_cb_bb[7], OP_DRAW) };
    op_beside(7, 70, 0, "main", most);
    SAYS("2048 computing programs: ");
    for (int i = 0; i < OP_ORDERS; i++) op_forget(i);
}

// ---- what the programs do, and the passes ----
// Made-up marks: up to 700 nothing special, 801 to 806 one each, 807 is not known.
static uint32_t m4_ph_marks(u64 h) { return h > 9000 || h == 807 ? 0 : PM_KNOWN | (h > 800 && h < 807 ? 2u << (h - 801) : 0); }
static void container(void)
{
    // A container as the translator writes it: a head of 32 bytes, the places of the parts, the parts.
    uint8_t c[96] = "DXBC";
    const uint32_t parts = 2, at[2] = { 40, 56 }, size = 8;
    memcpy(c + 28, &parts, 4); memcpy(c + 32, at, 8);
    memcpy(c + 40, "HASH", 4); memcpy(c + 44, &size, 4);
    memcpy(c + 56, "SFI0", 4); memcpy(c + 60, &size, 4);
    static const struct { u64 needs; uint32_t marks; } all[] = { { 0, 0 }, { 0x4000, 0 }, { 0x1800, PM_ORDER }, { 0x400000, PM_OWN64 }, { 0x10000000, PM_OWN64 }, { 0x100000, PM_RAYS }, { 0x501000, PM_ORDER | PM_OWN64 | PM_RAYS } };
    for (size_t i = 0; i < sizeof all / sizeof all[0]; i++) {
        memcpy(c + 64, &all[i].needs, 8);
        assert(pm_container((u64)(uintptr_t)c, 72) == (PM_KNOWN | all[i].marks));
    }
    for (u64 n = 0; n < 72; n++) {                      // cut off anywhere it reads no further. The sanitizer looks at that
        uint8_t *const cut = malloc(n ? n : 1);
        memcpy(cut, c, n);
        assert(!(pm_container((u64)(uintptr_t)cut, n) & ~(uint32_t)PM_KNOWN));
        free(cut);
    }
    memcpy(c + 56, "RTS0", 4);
    assert(pm_container((u64)(uintptr_t)c, 72) == PM_KNOWN);
    assert(!pm_container(0, 0) && !pm_container((u64)(uintptr_t)"METAL source is no container at all", 35));
}
static void lost_order(int place, u64 submission, long reason)
{
    m4_cb_bb[place] = b;
    op_close(place);
    m4_dump_slow_cb_blackbox(place, submission, submission, 0, 1, 92.55, -1, 1, 1, reason);
}
static void in_words(void)
{
    // As on an M1 Max: hair with locks in the pass of the scene. Rays are off there.
    begin();
    section(OP_COMPUTE, 0, 0, PL_ALL, 0);
    compute(11, 5, 0); compute(12, 0, 7);
    section(OP_DRAW, 1280, 720, PL_ALL, 0)->format[8] = 252;
    b.n_blit = 2;
    draw(21, 0, 30);
    section(OP_DRAW, 1280, 720, PL_PARTS, 115)->format[8] = 260;
    draw(21, 1, 0); draw(801, 0, 100); draw(22, 4, 0); draw(801, 3, 0); draw(805, 0, 2);
    section(OP_COMPUTE, 0, 0, PL_ALL | PL_BLOCK, 0);
    compute(12, 0, 1); compute(804, 4, 8); b.n_blas = 3; b.n_tlas = 1;
    section(OP_COMPUTE, 0, 0, PL_PARTED, 0);
    compute(9999, 1, 0); compute(807, 2, 0);
    section(OP_DRAW, 2048, 1024, PL_ALL, 0)->layers = 3;           // nothing is drawn in it
    lost_order(5, 8907, 3);
    SAYS("[winmac-m4-slow-cb] serial=8907 status=ERR(1) prof=none final=1 ");
    SAYS("[winmac-hang] order of submission 8907 (main queue) in words: 3 drawing passes with 140 calls, 3 computing passes with 28 calls (16 told by memory how much to do); "
         "of 4 drawing programs 1 uses locks (103 calls), 1 is a mesh program (2 calls); of 5 computing programs 0 use locks, 1 traces rays (12 calls), of 1 nothing is known; 4 builds of ray tracing structures\n");
    SAYS("  [slow-cb-pass] 6 passes in their order. Each waits for all before it, if it says nothing else\n"
         "  [slow-cb-pass 1] compute, 12 calls (7 told by memory), 2 copies, 2 programs from " P "000b on\n"
         "  [slow-cb-pass 2] draw 1280x720 depth32, 30 calls (30 told by memory), 1 program from " P "0015 on\n"
         "  [slow-cb-pass 3] draw 1280x720 RGBA16Float depth32+stencil8, 110 calls (102 told by memory), 4 programs from " P "0015 on: 1 uses locks (103 calls), 1 is a mesh program (2 calls)"
         "; its vertices wait for the last computing pass, its pixels for the last drawing pass\n"
         "  [slow-cb-pass 4] compute, 13 calls (9 told by memory), 4 builds of ray tracing structures, 2 programs from " P "000c on: 1 traces rays (12 calls); waits for all before it and for ray tracing structures\n"
         "  [slow-cb-pass 5] compute, 3 calls, 2 programs from pipe:0x270f on: of 1 nothing is known; goes on where the pass before was parted\n"
         "  [slow-cb-pass 6] draw 2048x1024x3, 0 calls\n");
    SAYS("the letters behind the calls of a program: L uses locks, ");
    SAYS(" " P "0321 x103:LI " P "0016 x4 " P "0325 x2:MI\n");
    SAYS(" " P "0324 x12:RI pipe:0x270f x1 " P "0327 x2\n");

    // The letters are explained once. An order that macOS did not run any more gets one line, and does not count: the 16 places are for those that did something.
    for (int i = 0; i < 40; i++) {
        begin();
        section(OP_COMPUTE, 0, 0, PL_ALL, 0);
        compute(804, 1, 0);
        lost_order(6, 9000 + (u64)i, 4);
        assert(count("\n") == 1);
        SAYS("status=ERR(1) err_dump=#0(header-only,cap=16)");
    }
    for (int i = 2; i <= 18; i++) {
        begin();
        section(OP_COMPUTE, 0, 0, PL_ALL, 0);
        compute(804, 1, 0);
        lost_order(6, 9100 + (u64)i, 5);
        SAYS(" in words: 0 drawing passes with 0 calls, 1 computing pass with 1 call (0 told by memory how much to do); of 0 drawing programs 0 use locks; of 1 computing program 0 use locks, 1 traces rays (1 call)\n");
        SAYS_NOT("the letters");
        assert(count("[slow-cb-pass 1] compute, 1 call, 1 program from " P "0324 on: 1 traces rays (1 call)\n") == (i <= 16) && count("header-only") == (i > 16));
    }

    // More passes than there is room for, and more programs: nothing is written past the lists, and it is said.
    begin();
    for (int i = 0; i < PL_MOST + 5; i++) { section(i % 2, 16, 16, PL_ALL, 70); if (i % 2) draw(21, 1, 0); else compute(11, 1, 0); }
    said[0] = 0;
    m4_cb_bb[7] = b;
    op_close(7);
    const struct pl_counts all[OP_KINDS] = { m4_bb_counts(&b, OP_COMPUTE), m4_bb_counts(&b, OP_DRAW) };
    pl_say(7, all);
    SAYS("  [slow-cb-pass] 197 passes in their order.");
    SAYS("  [slow-cb-pass] no room for the last 5 of them\n");
    SAYS("  [slow-cb-pass 190] draw 16x16 RGBA8, 1 call, 1 program from " P "0015 on\n");
    assert(count("\n") == PL_MOST + 2 && !pl_open.n && !pl_open.all);
    SAYS("  [slow-cb-pass 191] compute, 1 call, 1 program from " P "000b on\n");     // the last of each kind has its own calls, not those of all behind it
    SAYS("  [slow-cb-pass 192] draw 16x16 RGBA8, 1 call, 1 program from " P "0015 on\n");
    pl_words(7, 1, "main", all);
    SAYS("; there was more than the lists have room for\n");
    begin();                                            // the next one, as long as that, has its own numbers
    for (int i = 0; i < PL_MOST + 5; i++) { section(i % 2, 16, 16, PL_ALL, 70); if (i % 2) draw(21, 3, 0); else compute(11, 3, 0); }
    said[0] = 0;
    m4_cb_bb[7] = b;
    op_close(7);
    pl_say(7, (struct pl_counts[]){ m4_bb_counts(&b, OP_COMPUTE), m4_bb_counts(&b, OP_DRAW) });
    SAYS("  [slow-cb-pass 191] compute, 3 calls, 1 program from " P "000b on\n");
    SAYS("  [slow-cb-pass 192] draw 16x16 RGBA8, 3 calls, 1 program from " P "0015 on\n");

    // More changes of the program than there is room for: a pass behind the last one that is known does not get that one's program.
    begin();
    for (u64 i = 0; i < OP_MOST + 60; i++) { if (i % 100 == 0) section(OP_COMPUTE, 0, 0, PL_ALL, 0); compute(1 + i % 90, 1, i % 100 == 99); }
    said[0] = 0;
    m4_cb_bb[8] = b;
    op_close(8);
    const struct pl_counts many[OP_KINDS] = { m4_bb_counts(&b, OP_COMPUTE), m4_bb_counts(&b, OP_DRAW) };
    pl_say(8, many);
    SAYS("  [slow-cb-pass 20] compute, 101 calls (1 told by memory), 90 programs from " P "000b on\n");
    SAYS("  [slow-cb-pass 21] compute, 101 calls (1 told by memory), 48 programs from " P "0015 on, and 53 calls of programs that are not known\n");
    SAYS("  [slow-cb-pass 22] compute, 8 calls, of programs that are not known\n");
}

int main(int argc, char **argv)
{
    (void)argv;
    @autoreleasepool {
        nq_vor = (id)[Event new]; nq_nach = (id)[Event new]; m4_pres_done_event = (id)[Event new];
        after_error();
        apart();
        if (argc > 1) return 0;
        orders();
        threads();
        passes();
        programs();
        beside();
        container();
        in_words();
        printf("ok\n");
    }
    return 0;
}
OBJC
} > "$tmp/check.m"

# The program file and the bridge must mean the same bit, and both makers of pipelines must pass it on.
[ "$(sed -n 's/^#define HOLDS_LOCKS (1ull << \([0-9]*\)).*/\1/p' "$root/tools/metal/bridge/program-marks.h")" = "$(sed -n 's/^pub(crate) const HOLDS_LOCKS: u64 = 1 << \([0-9]*\);/\1/p' "$root/crates/winmac-gpu/src/metal/bridge.rs")" ]
[ "$(grep -c 'm4_ph_mark(a->handle, pm_container(a->' "$bridge")" = 2 ] && [ "$(grep -c 'const uint32_t locks = a->kind & HOLDS_LOCKS ? PM_LOCKS : 0;' "$bridge")" = 2 ]
# An order that macOS never let run (inner 4) takes none of the few places for what the time marks say: on an M1 Max all 16 went to such orders.
awk '/^static void m4_prof_finish\(int slot/ { in_it = 1 } in_it && /if \(is_err == 2\)/ { first = NR } in_it && /_Atomic u64 dumps/ { exit !(first && first < NR) }' "$bridge"
[ "$(grep -c 'is_err ? er_code(fb.error) == 4 ? 2 : 1 : 0);' "$bridge")" = 1 ]
# An order that cannot be read to its end leaves its passes and programs behind: the next one empties both lists before its own.
grep -A1 'for (int k = 0; k < OP_KINDS; k++) op_open\[k\].n = op_open\[k\].all = 0;' "$bridge" | grep -q 'pl_open.n = pl_open.all = 0;'

# Every order that is told of is asked where the GPU stood in it, up to its end there. Without that no program ever gets a pass of its own.
sed -n '/^static void m4_prof_finish(int slot/,/^}/p' "$bridge" | grep -A1 '^ *m4_marken(s->passes, (int)s->n_pass, d.bytes, (int)n, ' | grep -q '^ *m4_marken_stand(s->passes, (int)s->n_pass, d.bytes, (int)n, cb_gpu_end_s);$'
# The programs that are apart are the targets of a pass profile that nobody set.
sed -n '/^static inline int m4_prof_is_target_pipe(/,/^}/p' "$bridge" | grep -q 'if (m4_pass_profile_on() != 3) return mk_apart(m4_ph_get(pipe_h));'

clang -Wall -Wno-unused-function -Wno-unused-variable -Wno-unguarded-availability-new -Wno-format -fobjc-arc -fsanitize=address,undefined -mmacosx-version-min=26.0 \
    -framework Foundation -framework Metal "$tmp/check.m" -o "$tmp/check"
unset WINMAC_M4_PASS_PROFILE WINMAC_M4_PROF_LOG WINMAC_M4_MARKS_AFTER_ERROR WINMAC_M4_RAY_START
for minutes in 0 3; do WINMAC_M4_MARKS_AFTER_ERROR=$minutes "$tmp/check" marks; done
for profile in 1 2 3; do WINMAC_M4_PASS_PROFILE=$profile "$tmp/check" marks; done
WINMAC_M4_PASS_PROFILE=1 WINMAC_M4_PROF_LOG=0 "$tmp/check" marks
# An M3 or M4: no pass is parted because the GPU stood in it, with "hanglog on" neither
WINMAC_M4_RAY_START=6 "$tmp/check" marks
WINMAC_M4_RAY_START=6 WINMAC_M4_PASS_PROFILE=1 WINMAC_M4_PROF_LOG=0 "$tmp/check" marks
WINMAC_M4_RAY_START=6 WINMAC_M4_PASS_PROFILE=2 "$tmp/check" marks
WINMAC_M4_RAY_START=0 "$tmp/check" marks
"$tmp/check"
