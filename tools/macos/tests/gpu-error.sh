#!/bin/sh
# What the bridge's guard makes of an error of the GPU and of a GPU that stands still (WINMAC_M4_NOTBREMSE, WINMAC_M4_WEITER):
# its own text with a made-up clock, made-up orders and a made-up load. No GPU is asked for anything.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-gpu-error.XXXXXX")"
trap 'rm -f "$tmp/check.m" "$tmp/check"; rmdir "$tmp"' EXIT

{
    cat <<'OBJC'
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <assert.h>
#include <dlfcn.h>
#include <os/lock.h>
#include <pthread.h>
#include <stdatomic.h>
#include <sys/wait.h>
#include <unistd.h>
typedef unsigned long long u64;
#define WM_X86_ORDER
static int real_time, load = 60;
static u64 now = 1000000000000ull;
static u64 now_ns(void) { return real_time ? clock_gettime_nsec_np(CLOCK_UPTIME_RAW) : now; }
static id<MTLDevice> device;
static id<MTLResidencySet> residency, m4_nursery_set;
static NSMutableSet *m4_nursery_live;
static os_unfair_lock residency_lock = OS_UNFAIR_LOCK_INIT, m4_nursery_lock = OS_UNFAIR_LOCK_INIT;
static id<MTLSharedEvent> nq_vor, nq_nach, m4_handoff_event, m4_pres_done_event;
static u64 nq_vor_n, nq_nach_n, m4_handoff_val, m4_pres_done_val;
static u64 m4_ph_get(u64 h) { return h; }
static uint32_t m4_ph_marks(u64 h) { (void)h; return 0; }
static uint32_t m4_cb_bb_ring;
static int hf_auslastung(void) { return load; }
static u64 shown = ~0ull;                          // presents that are over
static u64 hf_gezeigt(void) { return shown; }
static char said[1 << 18];                          // what the guard writes
static ssize_t took(int fd, const void *p, size_t n)
{
    if (real_time) return write(fd, p, n);
    const size_t at = strlen(said);
    assert(fd == 2 && at + n < sizeof said);
    memcpy(said + at, p, n);
    said[at + n] = 0;
    return (ssize_t)n;
}
#define write took
OBJC
    # The Objective-C source is embedded in the bridge's build script.
    cat "$root/tools/metal/bridge/program-marks.h"
    cat "$root/tools/metal/bridge/order-programs.h"
    sed -n '/^struct m4_cb_blackbox {/,/^static struct m4_cb_blackbox/p' "$root/tools/macos/metal-bridge.sh"
    cat "$root/tools/metal/bridge/error-reason.h"
    sed -n '/^\/\/ ---- begin haenger_kopf/,/^\/\/ ---- end haenger_kopf/p' "$root/tools/macos/metal-bridge.sh"
    echo 'static void keep_resident(void) { } static void nq_nachsehen(u64 t) { (void)t; } static void nx_look(u64 t) { (void)t; }'
    grep -E '^enum \{ HG_MAIN|^static const char \*const hg_name|^static _Atomic u64 hg_(in|orders|since)' "$root/tools/metal/bridge/handoff-gate.h"
    sed -n '/^\/\/ ---- begin haenger_waechter/,/^\/\/ ---- end haenger_waechter/p' "$root/tools/macos/metal-bridge.sh" |
        sed '/^\/\/ ---- begin auslastung/,/^\/\/ ---- end auslastung/d'
    echo 'static int stands; static int wk_stands(u64 now) { (void)now; return stands; }'
    cat <<'OBJC'
@interface Event : NSObject
@property u64 signaledValue;
@end
@implementation Event
@end
static struct hf_stand s;
static int open_orders[128];
static int orders, on;                              // how many are open; whether WINMAC_M4_WEITER is
static int all_fail;                                // whatever the GPU gets ends in an error
static int refuse;                                  // macOS runs nothing more: what is handed over comes back at once, with an error

static NSError *metal4(long code) { return [NSError errorWithDomain:MTL4CommandQueueErrorDomain code:code userInfo:nil]; }
static NSError *metal3(long code) { return [NSError errorWithDomain:MTLCommandBufferErrorDomain code:code userInfo:nil]; }
static NSError *around(NSError *inner) { return [NSError errorWithDomain:MTL4CommandQueueErrorDomain code:1 userInfo:@{NSUnderlyingErrorKey: inner}]; }
static NSError *driver(long code) { return [NSError errorWithDomain:@"IOGPUCommandQueueErrorDomain" code:code userInfo:nil]; }
static NSError *older(NSString *text) { return [NSError errorWithDomain:MTLCommandBufferErrorDomain code:2 userInfo:@{NSLocalizedDescriptionKey: text}]; }

static unsigned long long looked_at;
static void look(unsigned long long submission) { assert(!looked_at); looked_at = submission; }

// Why it was, from every place it can stand in.
static void reasons(void)
{
    char text[ER_TEXT];
    assert(!er_code(nil) && !er_code(metal4(1)) && !er_code(metal3(2)));
    assert(er_code(around(driver(3))) == 3 && er_code(around(around(driver(4)))) == 4 && er_code(driver(5)) == 5);
    assert(er_code(older(@"Caused GPU Timeout Error (00000002:kIOGPUCommandBufferCallbackErrorTimeout)")) == 2);
    assert(er_code(around(older([NSString stringWithFormat:@"Caused GPU Address Fault Error (%08x:kIOGPUCommandBufferCallbackErrorPageFault)", 11]))) == 11);
    // Nothing that only looks like it, and not the numbers of another part of macOS.
    assert(!er_code(older(@":kIOGPU")) && !er_code(older(@"(2:kIOGPU)")) && !er_code(older(@"00000002:kIOGPU")) && !er_code(older(@"(0000000x:kIOGPU")) && !er_code(older(@"")));
    NSError *const other = [NSError errorWithDomain:NSPOSIXErrorDomain code:3 userInfo:nil];
    assert(!er_code(around(other)));
    assert(!er_code(around(around(around(around(driver(3)))))));                 // it does not look for ever
    assert(!strcmp(er_whole(around(driver(3)), text), ", inner 3, hang") && !strcmp(er_whole(around(driver(77)), text), ", inner 77"));
    assert(!strcmp(er_whole(around(other), text), ", inner NSPOSIXErrorDomain 3") && !strcmp(er_whole(metal4(1), text), ", no inner error"));
    assert(!strcmp(er_text(4, text), ", inner 4, submissions ignored") && !er_text(0, text)[0]);
    // A pass into tile memory only that had to be interrupted: only these two sentences of macOS are about it (wire_tile_for).
    assert(strstr(er_text(12, text), ", inner 12, too many viewports") && strstr(er_text(13, text), ", inner 13, too much geometry"));
    const int before = atomic_load(&er_interrupted);
    for (long code = 0; code < 20; code++) er_count(code);
    assert(atomic_load(&er_interrupted) == before + 2);
    er_count(er_code(around(driver(12))));
    assert(atomic_load(&er_interrupted) == before + 3);
    atomic_store(&er_interrupted, before);
}

static int picture(char kind, int queue, u64 needs, u64 window)
{
    assert(orders < 128);
    return open_orders[orders++] = hf_neu(kind, queue, 1000 + hf_nr, -1, 0, needs, window);
}
static int order(char kind, int queue, u64 needs) { return picture(kind, queue, needs, 0); }

// The oldest open order is over, as the handlers say it.
static void done(NSError *lost)
{
    assert(orders);
    const int place = open_orders[0];
    const u64 serial = hf_tab[place].serie;
    if (all_fail || refuse) lost = metal4(1);
    hf_ende(place, !lost);
    if (lost) hf_fehler(serial, lost);
    memmove(open_orders, open_orders + 1, sizeof *open_orders * (size_t)--orders);
}

// The game goes on for `seconds`. `gpu` 1: it hands over 17 orders for a picture every 40 ms, and the GPU has 20 of them; 0: nothing is
// finished; -1: nothing is handed over, and what is open gets done. Returns after how long the guard ends the process, 0 if it does not.
static double play(double seconds, int gpu)
{
    const u64 from = now, until = now + (u64)(seconds * 1e9);
    for (int step = 0; now < until; step++) {
        now += 10000000;
        if (gpu > 0) {
            for (int i = 0; i < (step % 4 ? 4 : 5); i++) order('4', 0, 0);
            while (orders > (refuse ? 0 : 20)) done(nil);
        } else if (gpu < 0 && orders) done(nil);
        if (now % 250000000 == 0 && hf_blick(&s, now, now, hf_auslastung)) return (now - from) / 1e9;
    }
    return 0;
}

static void begin(void)
{
    memset(hf_tab, 0, sizeof hf_tab);
    hf_nr = hf_ohne = hf_fertig = hf_fehler_n = hf_fehler_bis = hf_fehler_ns = hf_fehler_serie = hf_fehler_ab = hf_abgewiesen = hf_gut = hf_gut_ns = 0;
    hf_hoch[0] = hf_hoch[1] = hf_hoch[2] = 0;
    hf_sicher = hf_fehler_zu = 0;
    orders = all_fail = refuse = 0;
    shown = ~0ull;
    said[0] = 0;
    now += 1000000000;
    s = (struct hf_stand){ .t = now, .w = now, .basis = now, .zeile = now };
    hf_fertig_ns = now;
    load = 60;
    assert(play(5, 1) == 0 && !strstr(said, "WEITER") && !strstr(said, "NOTBREMSE"));
}

static int count(const char *what)
{
    int n = 0;
    for (const char *p = said; (p = strstr(p, what)); p++) n++;
    return n;
}

// It ended after `t` seconds, and that was right; `why`: what it says with WINMAC_M4_WEITER.
static void ended(double t, double from, double to, const char *why)
{
    if (t < from || t > to || (on && !strstr(said, why)) || count("WINMAC-NOTBREMSE: Seit") != 1 || count("WINMAC-NOTBREMSE: Ende.") != 1) {
        printf("%s: ended after %.2f s, wanted %.2f to %.2f\n%s", why, t, from, to, said);
        exit(1);
    }
}

// It went on after `errors` of them.
static void goes_on(double t, int errors)
{
    char last[64];
    snprintf(last, sizeof last, "number %d of this session", errors);
    if (t || strstr(said, "NOTBREMSE") || !strstr(said, last)) {
        printf("wanted it to go on after %d errors, ended after %.2f s\n%s", errors, t, said);
        exit(1);
    }
}

// Neither an error nor the brake.
static void stays(double t)
{
    if (t || strstr(said, "NOTBREMSE") || strstr(said, "WEITER")) { printf("wanted it to stay, ended after %.2f s\n%s", t, said); exit(1); }
}

// The real threads on the real clock: how the process ends. `after`: the GPU goes on after the error.
static int lives(int after)
{
    begin();
    const pid_t child = fork();
    if (!child) {
        real_time = 1;
        freopen("/dev/null", "w", stderr);
        hf_fertig_ns = now_ns();
        order('4', 0, 0);
        hf_start();
        usleep(300000);
        done(metal4(1));
        const u64 until = now_ns() + (after ? 4 : 9) * 1000000000ull;
        while (now_ns() < until) {
            if (orders < 20) order('4', 0, 0);
            if (after) done(nil);
            usleep(10000);
        }
        _exit(5);
    }
    int status = 0;
    waitpid(child, &status, 0);
    return WIFEXITED(status) ? WEXITSTATUS(status) : -1;
}

#define TOO_MANY "there are too many within a minute"
#define SILENT "nothing it got after the error has finished for seconds"
#define CLOSED "macOS lets this process do nothing more on the GPU"
#define REFUSED "everything this process hands over to the GPU comes back with an error"

int main(void)
{
    @autoreleasepool {
        on = hf_weiter() != 0;
        double t;

        // One order fails, and the GPU goes on. Without the switch that ends the process, as ever.
        begin();
        done(metal4(1));
        t = play(120, 1);
        if (on) { goes_on(t, 1); assert(strstr(said, "1 lost")); } else ended(t, 1, 1.25, "");

        // Why it was goes with the code, on both ways.
        reasons();
        begin();
        const u64 which = hf_tab[open_orders[0]].serie;
        done(around(driver(3)));
        t = play(120, 1);
        if (on) goes_on(t, 1); else ended(t, 1, 1.25, "");
        char wanted[200];
        snprintf(wanted, sizeof wanted, on ? "after an error (submission %llu, code 1, inner 3, hang, 1 lost;" : "ein Fehler der Grafikkarte vor (Code 1, inner 3, hang, Abgabe %llu).", which);
        if (!strstr(said, wanted)) { printf("\"%s\" is missing in\n%s", wanted, said); exit(1); }

        // An error that is only played has none of Metal's.
        begin();
        hf_fehler(7, nil);
        t = play(120, 1);
        if (on) goes_on(t, 1); else ended(t, 1, 1.25, "");

        // What lay at the address is asked for behind a page fault only, and with the number of that submission (fault-address.h).
        begin();
        er_page_fault = look;
        hf_fehler(5, around(driver(3)));
        hf_fehler(6, metal4(1));
        hf_fehler(7, nil);
        assert(!looked_at);
        hf_fehler(8, around(driver(11)));
        assert(looked_at == 8);
        er_page_fault = NULL;

        // As on an M1 Max, order by order: one fails, six are done after it, a fifth of a second later the next one fails, and from then on macOS runs nothing more of the queue. Every order comes
        // back at once, so none is open when the guard looks. That is not going on, and nobody has to look at a frozen picture for ten seconds.
        begin();
        done(metal4(1));
        for (int i = 0; i < 6; i++) done(nil);
        t = play(.2, 0);
        assert(!t);
        done(metal4(1));
        refuse = 1;
        ended(play(60, 1), .75, 1.25, REFUSED);
        assert(!strstr(said, "the GPU goes on") && !strstr(said, "inner"));

        // The same with orders that the bridge held back (WINMAC_M4_TURNS) and handed over only after the first error: they had their numbers before it, but were not on their way. They count.
        for (int held = 0; held < 2; held++) {
            begin();
            for (int i = 1; held && i < orders; i++) hf_zurueck(open_orders[i], 1);
            done(metal4(1));
            for (int i = 0; i < 6; i++) { if (held) hf_zurueck(open_orders[0], 0); done(metal4(1)); }
            assert(hf_abgewiesen == (held ? 6 : 0));
            order('4', 0, 0);
            while (orders > 1) done(nil);
            assert(!hf_abgewiesen && !hf_tab[open_orders[0]].danach);
            for (int i = 0; i < 128; i++) hf_tab[i].halt = 0;
        }

        // Every other rule is only there with the switch.
        if (on) {
            // Several of one blow, and one that is said when it was already clear that the GPU goes on: still the same error.
            begin();
            for (int i = 0; i < 4; i++) { done(metal4(1)); assert(!play(.25, 1)); }
            assert(!play(.4, 1));
            done(metal4(1));
            goes_on(play(120, 1), 1);

            // Whatever it gets fails for half a second, with others on their way behind it, then it works again. If that does not stop, it is the end.
            begin();
            all_fail = 1;
            t = play(.5, 1);
            assert(!t);
            all_fail = 0;
            goes_on(play(60, 1), 1);
            begin();
            all_fail = 1;
            ended(play(60, 1), 1, 1.25, REFUSED);

            // One every 13 seconds, for ten minutes: never more than five a minute.
            begin();
            for (int i = 0; i < 46; i++) { done(metal4(1)); t = play(13, 1); assert(!t); }
            goes_on(t, 46);

            // Five within ten seconds are survived, the sixth within the same minute is not.
            begin();
            for (int i = 0; i < 5; i++) { done(metal4(1)); t = play(2.5, 1); assert(!t); }
            goes_on(play(30, 1), 5);
            done(metal4(1));
            ended(play(10, 1), 1, 1.25, TOO_MANY);

            // One every half second, with good work in between: they never stop, so that ends too.
            begin();
            u64 from = now;
            for (t = 0; !t && now < from + 60000000000ull;) { done(metal4(1)); t = play(.5, 1); }
            ended(t ? (now - from) / 1e9 : 0, 10, 13, TOO_MANY);

            // S19-01: after the error the GPU finishes what it has begun, then nothing any more, whatever its load.
            for (load = 0; load <= 100; load += 100) {
                const int busy = load;
                begin();
                done(metal4(1));
                t = play(.1, -1);
                assert(!t && orders);
                load = busy;
                ended(play(60, 0), 5.8, 6.25, SILENT);
                load = busy;
            }

            // It gets through ten newer ones and stops then. That is not going on.
            begin();
            done(metal4(1));
            for (int i = 0; i < 30; i++) order('4', 0, 0);
            while (orders > 20) done(nil);
            ended(play(60, 0), 6, 6.25, SILENT);

            // Nothing runs any more, with two pictures a second, as the M1 Max had them then.
            begin();
            done(metal4(1));
            refuse = 1;
            from = now;
            for (t = 0; !t && now < from + 60000000000ull;) {
                for (int i = 0; i < 16; i++) order('4', 0, 0);
                while (orders) done(nil);
                t = play(.5, 0);
            }
            ended(t ? (now - from) / 1e9 : 0, 1, 1.75, REFUSED);
            assert(!strstr(said, "the GPU goes on"));

            // The same with a title that hands over ten orders and then waits for three seconds. Nothing is open in between: that has been taken for "nothing left to do" four times on the M1 Max.
            begin();
            done(metal4(1));
            refuse = 1;
            while (orders) done(nil);
            from = now;
            for (t = 0; !t && now < from + 60000000000ull;) {
                for (int i = 0; i < 10; i++) order('4', 0, 0);
                while (orders) done(nil);
                t = play(3, 0);
            }
            ended(t ? (now - from) / 1e9 : 0, 6, 6.5, REFUSED);
            assert(!strstr(said, "the GPU goes on"));

            // As on an M4 Max: six fail within nine seconds, two of them one after the other, with good ones in between. The numbers are the seconds to the next one.
            begin();
            for (const double *gap = (const double[]){ 3.67, 1.13, 0, .13, 3.76, 5, -1 }; *gap >= 0; gap++) { done(metal4(1)); t = play(*gap, 1); assert(!t); }
            goes_on(t, 3);

            // As on another one: one fails, 243 are done within the second after it, and then nothing is open.
            begin();
            done(metal4(1));
            for (int i = 0; i < 243; i++) { order('4', 0, 0); done(nil); }
            while (orders) done(nil);
            goes_on(play(5, -1), 1);

            // What was on its way falls with the one that failed, or macOS refuses for half a second: then it works again.
            for (int half = 0; half < 2; half++) {
                begin();
                done(metal4(1));
                refuse = 1;
                while (orders) done(nil);
                t = half ? play(.5, 1) : 0;
                assert(!t);
                refuse = 0;
                goes_on(play(60, 1), 1);
            }

            // A few come back like that, and then nothing is handed over. Whether it goes on shows with the next ones.
            for (int better = 0; better < 2; better++) {
                begin();
                while (orders > 1) done(nil);
                done(metal4(1));
                refuse = 1;
                for (int i = 0; i < 5; i++) { order('4', 0, 0); done(nil); }
                t = play(20, -1);
                assert(!t && !strstr(said, "WEITER"));
                refuse = !better;
                t = play(20, 1);
                if (better) goes_on(t, 1); else ended(t, 0, .5, REFUSED);
            }

            // macOS closes the queue: the numbers differ between Metal 4 and Metal 3, where 2 is a mere timeout and 3 a page fault.
            NSError *const closed[] = { metal4(2), metal4(5), metal3(4), metal3(7), metal3(11) }, *const mere[] = { metal4(3), metal4(6), metal3(1), metal3(2), metal3(3), metal3(8) };
            for (int i = 0; i < 5; i++) { begin(); done(closed[i]); ended(play(10, 1), 1, 1.25, CLOSED); }
            for (int i = 0; i < 6; i++) { begin(); done(mere[i]); goes_on(play(10, 1), 1); }

            // Nothing is open when it fails, and nothing comes for a minute and a half, whatever the GPU does for others. A pause says neither that it goes on nor that it is over: the next order does.
            for (load = 0; load <= 100; load += 100) {
                const int busy = load;
                begin();
                while (orders > 1) done(nil);
                done(metal4(1));
                load = busy;
                t = play(90, -1);
                assert(!t && !strstr(said, "WEITER") && !strstr(said, "NOTBREMSE"));
                order('4', 0, 0);
                done(nil);
                goes_on(play(3, -1), 1);
                assert(strstr(said, "1 orders further and has nothing left to do"));
                load = busy;
            }

            // Loading: nothing is handed over for a while, and the next order comes just before a look. The GPU was not silent, it had nothing to do.
            for (int i = 0; i < 25; i++) {
                begin();
                while (orders > 1) done(nil);
                done(metal4(1));
                t = play(1.8 + i * .01, -1);
                goes_on(t ? t : play(20, 1), 1);
            }

            // One of the other queue never gets done, while the main queue goes on.
            begin();
            order('4', 1, 0);
            orders--;
            done(metal4(1));
            goes_on(play(4, 1), 1);

            // The window is covered right after the error: a present waits for it, and the title's orders for the present. That may take half a minute.
            for (int back = 0; back < 2; back++) {
                begin();
                done(metal4(1));
                while (orders) done(nil);
                shown = 41;
                order('p', 2, 0);
                for (int i = 0; i < 10; i++) order('4', 0, 42);
                t = play(back ? 25 : 60, 0);
                if (!back) { ended(t, 30, 30.5, SILENT); continue; }
                assert(!t);
                shown = 42;
                goes_on(play(20, 1), 1);
            }

            // The process stood still right after the error: that time says nothing about the GPU.
            begin();
            done(metal4(1));
            now += 30000000000ull;
            assert(!hf_blick(&s, now, now, hf_auslastung));
            goes_on(play(60, 1), 1);
        }

        // It stands still with no error: the emergency brake, at the same time with the switch and without, and also half a minute after an error it went on from.
        for (int before = 0; before <= on; before++) {
            begin();
            if (before) { done(metal4(1)); goes_on(play(30, 1), 1); }
            load = 100;
            ended(play(60, 0), 6, 6.75, "wird auf der Grafikkarte kein Auftrag mehr fertig");
        }

        // The same, but the bridge's own small orders do not come back either: the chip stands. macOS lets go after 10.0 s, and the game goes on. If it does not, it is over after twelve.
        #define STANDS "wird auf der Grafikkarte kein Auftrag mehr fertig"
        for (stands = 1; stands <= 2; stands++) {
            begin();
            load = 100;
            ended(play(60, 0), 12, 12.75, STANDS);
        }
        stands = 1;
        begin();
        load = 100;
        t = play(10.1, 0);
        assert(!t);
        stands = 0;
        done(nil);
        stays(play(30, 1));
        begin();                                    // they come back while it still says busy: it does stand at something of the game's, and its six seconds are long over
        load = 100;
        stands = 1;
        t = play(9, 0);
        assert(!t);
        stands = 0;
        ended(play(60, 0), 0, .25, STANDS);
        if (on) {                                   // after an error it is the same: silent for six seconds is the end, but not for a chip that stands
            begin();
            stands = 1;
            done(metal4(1));
            t = play(10.1, 0);
            assert(!t);
            stands = 0;
            goes_on(play(60, 1), 1);
            begin();
            stands = 1;
            done(metal4(1));
            ended(play(60, 0), 11.8, 12.25, SILENT);
        }
        stands = 0;

        // The old queue does nothing more (wake.h says since when), and all else goes on: six seconds from there. Not if it does something again in time, nor for the time in which the process stood still.
        begin();
        hf_stumm = now;
        ended(play(60, 1), 6, 6.25, "");
        assert(strstr(said, "macht die Anzeige-Schlange nichts mehr"));
        begin();
        hf_stumm = now;
        t = play(5.9, 1);
        assert(!t);
        hf_stumm = 0;
        stays(play(30, 1));
        begin();
        hf_stumm = now;
        t = play(1, 1);
        assert(!t);
        now += 30000000000ull;
        t = play(5.9, 1);
        assert(!t);
        ended(play(60, 1), .1, .6, "");
        hf_stumm = 0;

        // The driver's figure says next to nothing, and nothing gets done. The oldest is the last order of a frame, as in most hangs, and the title has gone on for a frame or two.
        Event *const event = [Event new];
        m4_handoff_event = (id)event;
        #define EMPTY "und am Fenster liegt es nicht"
        for (int older = 0; older < 2; older++) for (load = 0; load < 90; load += 89) {
            const int little = load;
            begin();
            while (orders) done(nil);
            event.signaledValue = 7;
            order('4', 0, 0);
            if (older) { picture('g', 2, 0, 1 + 8); picture('p', 2, 0, 1 + 8); }         // frame generation: both wait for a signal behind the order that is stuck
            else order('p', 0, 0);                                                      // a picture without a window, as in runs that measure
            order('i', 0, 0); order('b', 1, 0); order('4', 0, 0);
            load = little;
            ended(play(60, 0), 12, 12.25, EMPTY);
            load = little;
        }
        // A piece in the middle of a frame: the picture comes only behind the next order.
        begin();
        while (orders) done(nil);
        order('i', 0, 0); order('4', 0, 0); picture('p', 0, 0, 1); order('i', 0, 0);
        load = 0;
        ended(play(60, 0), 12, 12.25, EMPTY);

        // An order that the bridge still holds back (WINMAC_M4_HANDOFF_GATE) is open, but the GPU has not got it: the flight recorder says so, and what its row waits for.
        begin();
        while (orders) done(nil);
        event.signaledValue = 7;
        hf_zurueck(order('4', 0, 0), 1);
        hg_in[HG_MAIN] = hg_out[HG_MAIN] + 5; hg_orders[HG_MAIN] = 1; hg_since[HG_MAIN] = now; hg_for[HG_MAIN] = 8; hg_at[HG_MAIN] = 7;
        load = 0;
        t = play(3, 0);
        assert(!t && strstr(said, "NOCH NICHT bei der Karte, die Bruecke haelt ihn zurueck") && strstr(said, "noch nicht bei der Karte, main queue: 5 Handgriffe, davon 1 Auftraege; der vorderste wartet auf Meldung 8 seit"));
        hg_in[HG_MAIN] = hg_out[HG_MAIN] = 0; hg_orders[HG_MAIN] = hg_since[HG_MAIN] = 0;
        done(nil);
        said[0] = 0;
        order('4', 0, 0);                           // its place, used again, does not say it any more
        assert(!hf_tab[open_orders[0]].halt);
        t = play(3, 0);
        assert(!t && strstr(said, "darf rechnen") && !strstr(said, "NOCH NICHT") && !strstr(said, "Handgriffe"));

        // It comes loose by itself after four seconds, as macOS gives up on a wait then, and again, and again: no end, also with 10.1 s, the longest that macOS took for a lost order on an M4 Pro.
        for (double loose = 4; loose < 11; loose += 6.1) {
            begin();
            load = 0;
            for (int i = 0; i < 6; i++) { t = play(loose, 0); assert(!t); done(nil); }
            stays(play(30, 1));
        }

        // Loading, or a pause: nothing is open, for as long as it takes. And one whose report got lost, with nothing handed over behind it.
        for (int lost = 0; lost < 2; lost++) {
            begin();
            while (orders > lost) done(nil);
            load = 0;
            stays(play(90, 0));
        }

        // A block that is over although its report never came (nq_nachsehen): the brake does not wait for it.
        begin();
        while (orders) done(nil);
        event.signaledValue = 7;
        order('b', 1, 0); order('b', 1, 0);
        for (int i = 0; i < 2; i++) hf_tab[open_orders[i]].weg = hf_tab[open_orders[i]].nr;
        load = 0;
        stays(play(90, 0));
        order('4', 0, 0); order('4', 0, 0);         // those behind them are seen as ever
        ended(play(60, 0), 12, 12.25, EMPTY);

        // So many are open that the latest has no place in the list: it may be the picture that everything waits for.
        begin();
        while (orders < 128) order('4', 0, 0);
        assert(hf_neu('p', 0, 1, -1, 0, 0, 1) == -1);
        load = 0;
        stays(play(90, 0));

        // The window is covered, or minimized: what is behind the oldest order waits for it, and macOS does not report the oldest though it is done. With the picture on the title's queue, on the older one,
        // on one of its own; and with a ray tracing block as the oldest one, which waits for the title's queue.
        for (int way = 0; way < 5; way++) {
            begin();
            while (orders) done(nil);
            event.signaledValue = 8;
            shown = way == 2 || way == 4 ? 41 : ~0ull;
            if (way == 3) picture('p', 0, 0, 1);
            order(way > 2 ? 'b' : '4', way > 2, 0);
            if (way == 0) picture('p', 0, 0, 1);
            if (way == 1) { picture('g', 2, 0, 1 + 8); picture('p', 2, 0, 1 + 8); }
            if (way == 2) picture('p', 2, 0, 1);
            for (int i = 0; i < 6; i++) { order('i', 0, way == 2 || way == 4 ? 42 : 0); order('b', 1, 0); }
            load = 0;
            stays(play(90, 0));
            shown = ~0ull;
            stays(play(20, 1));
        }

        // The process or the Mac stood still in between, or the figure cannot be read.
        for (int blind = 0; blind < 2; blind++) {
            begin();
            load = blind ? -1 : 0;
            t = play(blind ? 60 : 9, 0);
            assert(!t);
            now += 30000000000ull;
            stays(play(9, 0));
        }
        m4_handoff_event = nil;

        assert(lives(0) == 97 && lives(1) == (on ? 5 : 97));
        printf("ok: WINMAC_M4_WEITER %s\n", on ? "on" : "off");
    }
    return 0;
}
OBJC
} > "$tmp/check.m"

clang -Wall -Wno-unused-function -Wno-unused-variable -Wno-unguarded-availability-new -Wno-format -fobjc-arc -mmacosx-version-min=26.0 \
    -framework Foundation -framework Metal "$tmp/check.m" -o "$tmp/check"
export WINMAC_M4_RESID_WARTEN=5 WINMAC_M4_FLUG=1 WINMAC_M4_NOTBREMSE=6
WINMAC_M4_WEITER=0 "$tmp/check"
WINMAC_M4_WEITER=5 "$tmp/check"
