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
static id<MTLSharedEvent> nq_vor, nq_nach;
static u64 nq_vor_n, nq_nach_n;
static u64 m4_ph_get(u64 h) { return h; }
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
    sed -n '/^#define M4_BB_MAX_CS_PIPES/,/^static struct m4_cb_blackbox/p' "$root/tools/macos/metal-bridge.sh"
    sed -n '/^\/\/ ---- begin haenger_kopf/,/^\/\/ ---- end haenger_kopf/p' "$root/tools/macos/metal-bridge.sh"
    echo 'static void keep_resident(void) { }'
    sed -n '/^\/\/ ---- begin haenger_waechter/,/^\/\/ ---- end haenger_waechter/p' "$root/tools/macos/metal-bridge.sh" |
        sed '/^\/\/ ---- begin auslastung/,/^\/\/ ---- end auslastung/d'
    cat <<'OBJC'
static struct hf_stand s;
static int open_orders[128];
static int orders, on;                              // how many are open; whether WINMAC_M4_WEITER is
static int all_fail;                                // whatever the GPU gets ends in an error

static NSError *metal4(long code) { return [NSError errorWithDomain:MTL4CommandQueueErrorDomain code:code userInfo:nil]; }
static NSError *metal3(long code) { return [NSError errorWithDomain:MTLCommandBufferErrorDomain code:code userInfo:nil]; }

static int order(char kind, int queue, u64 needs)
{
    assert(orders < 128);
    return open_orders[orders++] = hf_neu(kind, queue, 1000 + hf_nr, -1, 0, needs);
}

// The oldest open order is over, as the handlers say it.
static void done(NSError *lost)
{
    assert(orders);
    const int place = open_orders[0];
    const u64 serial = hf_tab[place].serie;
    if (all_fail) lost = metal4(1);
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
            while (orders > 20) done(nil);
        } else if (gpu < 0 && orders) done(nil);
        if (now % 250000000 == 0 && hf_blick(&s, now, now, hf_auslastung)) return (now - from) / 1e9;
    }
    return 0;
}

static void begin(void)
{
    memset(hf_tab, 0, sizeof hf_tab);
    hf_nr = hf_fertig = hf_fehler_n = hf_fehler_bis = hf_fehler_ns = hf_fehler_serie = hf_gut = hf_gut_ns = 0;
    hf_hoch[0] = hf_hoch[1] = hf_hoch[2] = 0;
    hf_sicher = hf_fehler_zu = 0;
    orders = all_fail = 0;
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

        // An error that is only played has none of Metal's.
        begin();
        hf_fehler(7, nil);
        t = play(120, 1);
        if (on) goes_on(t, 1); else ended(t, 1, 1.25, "");

        // Every other rule is only there with the switch.
        if (on) {
            // Several of one blow, and one that is said when it was already clear that the GPU goes on: still the same error.
            begin();
            for (int i = 0; i < 4; i++) { done(metal4(1)); assert(!play(.25, 1)); }
            assert(!play(.4, 1));
            done(metal4(1));
            goes_on(play(120, 1), 1);

            // Whatever it gets fails for three seconds, then it works again. If that does not stop, it is the end, though every order is over at once.
            begin();
            all_fail = 1;
            t = play(3, 1);
            assert(!t);
            all_fail = 0;
            goes_on(play(60, 1), 2);
            begin();
            all_fail = 1;
            ended(play(60, 1), 6, 6.5, SILENT);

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

            // macOS closes the queue: the numbers differ between Metal 4 and Metal 3, where 2 is a mere timeout and 3 a page fault.
            NSError *const closed[] = { metal4(2), metal4(5), metal3(4), metal3(7), metal3(11) }, *const mere[] = { metal4(3), metal4(6), metal3(1), metal3(2), metal3(3), metal3(8) };
            for (int i = 0; i < 5; i++) { begin(); done(closed[i]); ended(play(10, 1), 1, 1.25, CLOSED); }
            for (int i = 0; i < 6; i++) { begin(); done(mere[i]); goes_on(play(10, 1), 1); }

            // Nothing is open when it fails, and nothing comes: it has nothing left to do, whatever the GPU does for others.
            for (load = 0; load <= 100; load += 100) {
                const int busy = load;
                begin();
                while (orders > 1) done(nil);
                done(metal4(1));
                load = busy;
                goes_on(play(20, -1), 1);
                assert(strstr(said, "nothing left to do"));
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
