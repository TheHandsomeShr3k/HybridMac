#!/bin/sh
# When the pictures suddenly take the GPU many times as long, the log names the pass that does it (WINMAC_M4_SLOW_PASSES, tools/metal/bridge/slow-passes.h): when that is, which picture gets the time
# marks, and what is said about them. The bridge's own text with made-up pictures, passes and marks. No GPU is asked for anything.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
bridge="$root/tools/macos/metal-bridge.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-slow-passes.XXXXXX")"
trap 'rm -f "$tmp/check.m" "$tmp/check"; rmdir "$tmp"' EXIT

{
    cat <<'OBJC'
#import <Foundation/Foundation.h>
#include <assert.h>
#include <os/lock.h>
#include <pthread.h>
#include <stdatomic.h>
#include <time.h>
typedef unsigned long long u64;
static char said[1 << 16];
#define hf_sag(...) snprintf(said + strlen(said), sizeof said - strlen(said), __VA_ARGS__)
static _Atomic u64 tm_bild;
static int mk_none;
static u64 m4_ph_get(u64 h) { return h < 0x1000 ? 0 : h; }      // the pipelines of this library's own programs have no hash
static uint32_t m4_ph_marks(u64 h);
OBJC
    cat "$root/tools/metal/bridge/program-marks.h"
    sed -n '/^#define M4_PROF_PASS_MAX_PIPES/p; /^struct m4_prof_pass {/,/^};/p; /^static int sp_how, sp_only;/p' "$bridge"
    sed -n '/^#define MFX_DIRECT_PASS /p' "$root/tools/metal/bridge/mfx-direct.h"
    sed -n '/^static inline int m4_marke_da(/p; /^static const char \*m4_marken_prog(/,/^}/p; /^static void m4_marken_pass(/,/^}/p' "$bridge"
    cat <<'OBJC'
static uint32_t m4_ph_marks(u64 h) { return PM_KNOWN | (h >= 0x900000 ? PM_RAYS : 0) | (h & 1 ? PM_LOCKS : 0); }       // made-up programs: the high ones trace rays, the odd ones hold locks
static uint32_t gc_told(int place, uint32_t from, uint32_t n, double *groups) { assert(place == 5); *groups = 1000. * n; return n - (from == 7); }
OBJC
    echo 'static int error_is, asked; static int ov_slow(void) { asked++; return error_is; }        // over-picture.h: whether it began right after an error, and the player reads that'
    cat "$root/tools/metal/bridge/slow-passes.h"
    cat <<'OBJC'
#define SAYS(text) do { if (!strstr(said, text)) { printf("line %d, missing: %s\nin:\n%s", __LINE__, text, said); exit(1); } } while (0)
#define SILENT() do { if (said[0]) { printf("line %d, too much:\n%s", __LINE__, said); exit(1); } } while (0)
static double now = 5000;                                       // s, by the GPU's clock
static void picture(double ms, double gap)                      // two orders of the title's, the upscaling and the picture for the screen, one behind the other. `ms`: all four of them
{
    const u64 is = atomic_fetch_add(&tm_bild, 1) + 1;
    const double part[] = { ms * .85, ms * .05, ms * .07, ms * .03 };
    for (int i = 0; i < 4; i++) { now += part[i] / 1e3; sp_order("4imp"[i], i == 2 ? 0 : is, now - part[i] / 1e3, now, 1); }
    now += gap / 1e3;
}
static void pictures(int n, double ms) { for (int i = 0; i < n; i++) picture(ms, 1); }
static int marks(void) { return sp_now(atomic_load(&tm_bild), 0); }                     // for the picture that is being made
static void fresh(void) { memset(&sp, 0, sizeof sp); atomic_store(&sp_passes, 0); atomic_store(&sp_programs, 0); said[0] = 0; }

struct order { struct m4_prof_pass pass[300]; u64 t[600], at; uint32_t n; };
static struct m4_prof_pass *add(struct order *o, uint8_t kind, double ms, const u64 *programs)      // a pass with these programs, up to a 0
{
    struct m4_prof_pass *const p = &o->pass[o->n];
    memset(p, 0, sizeof *p);
    p->kind = kind;
    for (; *programs; programs++) p->pipes[p->n_pipes++] = *programs;
    p->pipe_h = p->pipes[0];
    p->s_idx = (uint16_t)(2 * o->n);
    p->e_idx = (uint16_t)(2 * o->n + 1);
    o->t[p->s_idx] = o->at += 2400;                             // .1 ms between two passes
    o->t[p->e_idx] = o->at += (u64)(ms * 24000);
    o->n++;
    return p;
}
static void tell(struct order *o, int how) { sp_tell(o->pass, o->n, o->t, 2 * o->n, 0, how, 8907, "main", (double)(o->at - o->t[0]) / 24e3, 5); }
static void *many(void *arg)
{
    for (int i = 0; i < 20000; i++) sp_order('4', (u64)i / 4 + 1, 9000 + i * .01, 9000 + i * .01 + .008, 1);
    return arg;
}

int main(void)
{
    if (getenv("WINMAC_M4_SLOW_PASSES")) {
        const int times = atoi(getenv("WINMAC_M4_SLOW_PASSES"));
        pictures(40, 30);
        for (int i = 0; i < 8; i++) { pictures(20, 300); for (int k = 0; k < 40; k++) picture(30, 2000); }
        int is = 0;
        for (const char *s = said; (s = strstr(s, "pictures took the GPU")); s++) is++;
        assert(is == times);
        if (!times) { SILENT(); assert(!sp.n && !sp.picture && !marks()); }
        return 0;
    }

    // An upscaler that works inside the order is no pass of the title's, and the log says which one it is.
    struct m4_prof_pass by = { .kind = 4, .n_pipes = 1, .pipes = { 0xf544 } };
    char name[64];
    m4_marken_pass(name, sizeof name, &by);
    assert(!strcmp(name, "FSR 4"));
    by.pipes[0] = MFX_DIRECT_PASS;
    m4_marken_pass(name, sizeof name, &by);
    assert(!strcmp(name, "MetalFX"));

    // Play as usual: a long picture now and then, four in a row, some that are a bit longer. A loading screen, and then the game. A Mac that needs so long for every picture.
    pictures(100, 30); pictures(1, 900); pictures(50, 28); pictures(4, 900); pictures(50, 35); pictures(14, 104); pictures(20, 30); pictures(60, 85);
    SILENT();
    fresh(); pictures(500, 7); pictures(200, 130);
    SILENT();
    fresh(); pictures(500, 150); pictures(50, 400);
    SILENT();
    fresh(); pictures(40, 30);
    for (int i = 0; i < 40; i++) { sp_order('4', 90000 + (u64)i, now, now + .5, 0); now += .6; }         // lost orders have lines of their own
    SILENT();
    assert(!marks() && !atomic_load(&sp_passes));
    assert(sp_now(5, 1) == 1 && sp_now(5, 2) == 2 && !sp_how && !sp_only);                      // and marks for something else stay as they are

    // Program by program an order takes about twice as long. If macOS could end one because of that, the marks at every pass have to do.
    static struct order two;
    add(&two, 1, 200, (u64[]){ 0x100000, 0x100010, 0 });
    for (int longest = 249; longest <= 251; longest += 2) {
        fresh();
        pictures(40, 30);
        pictures(8, longest / .85);
        assert(strstr(said, longest < 250 ? "took 249 ms, the title's own work" : "took 251 ms, the title's own work"));
        tell(&two, 1);
        SAYS("[winmac-slow]   200.00 ms: pass 1 of 1 (compute, 2 programs, ");
        assert(!atomic_load(&sp_programs) == (longest > 250));
    }

    // Right after an error: the log says so as well, once. (All else is the same, and nobody is asked before it is slow.)
    fresh();
    asked = 0;
    pictures(40, 30);
    assert(!asked);
    error_is = 1;
    pictures(8, 240);
    SAYS("ms was the middle of those before"); SAYS("[winmac-slow] that began right after an error of the GPU. The player reads over the picture that the game has to be started again (WINMAC_SLOW_NOTE)\n");
    pictures(8, 240);
    assert(asked == 1);
    error_is = 0;
    // From one picture to the next it takes eight times as long. The sixth of them says it: then the fifth is complete, and with 1.2 s it is not enough yet, so it is the seventh.
    fresh();
    pictures(40, 30);
    pictures(7, 240);
    SILENT();
    assert(!marks());
    pictures(1, 240);
    const u64 at = atomic_load(&tm_bild);
    char line[600];
    snprintf(line, sizeof line, "[winmac-slow] the last 7 pictures took the GPU 240 ms each, 30 ms was the middle of those before. The longest order of picture %llu took 204 ms, the title's own work. Picture %llu "
             "gets a mark at every pass, to say where the time goes (1 of 3 times at most, WINMAC_M4_SLOW_PASSES)\n", at - 1, at + 1);
    assert(!strcmp(said, line));
    assert(!marks());                                           // the one that is being made has begun already
    said[0] = 0;
    pictures(1, 240);
    assert(marks() == 1 && sp_how == 1 && sp_only);
    assert(sp_now(at + 1, 1) == 1 && sp_how == 1 && !sp_only);  // marks are on because an order was lost: they stay, and are told all the same
    assert(sp_now(at + 1, 2) == 2 && sp_how == 2 && !sp_only);
    mk_none = 1; assert(!marks() && !sp_how && !sp_only); mk_none = 0;

    static struct order draws, o;                               // a long one that draws cannot be parted, so it does not ask for a second picture
    add(&draws, 0, 100, (u64[]){ 0x200000, 0x200010, 0x200020, 0 });
    add(&draws, 1, 60, (u64[]){ 0x100000, 0x100010, 0 });
    tell(&draws, 1);
    SAYS("[winmac-slow]   the programs of the longest: 0000000000200000 0000000000200010 0000000000200020\n");
    assert(!atomic_load(&sp_programs));
    said[0] = 0;

    // Its order: one pass takes nearly all of it, and has two hundred programs.
    u64 list[M4_PROF_PASS_MAX_PIPES + 1] = { 0 };
    for (int i = 0; i < M4_PROF_PASS_MAX_PIPES; i++) list[i] = 0x100000 + 16 * (u64)i;
    list[1] = 0x900001;
    list[M4_PROF_PASS_MAX_PIPES - 1] = 0x100990;
    for (int i = 0; i < 20; i++) add(&o, 0, .4, (u64[]){ 0x200000, 0 })->direct_draws = 3;
    struct m4_prof_pass *p = add(&o, 1, 190.5, list);
    p->pipes_overflow = 150; p->disp = 230; p->ind_disp = 41; p->gc_from = 7; p->gc_n = 41;
    p = add(&o, 0, 9, (u64[]){ 0x200000, 0x300001, 0 });
    p->w = 1512; p->h = 982; p->direct_draws = 900; p->ind_draws = 40;
    add(&o, 2, 6, (u64[]){ 0 })->blas = 12;
    add(&o, 1, 1, (u64[]){ 0x40, 0 })->disp = 1;
    tell(&o, 1);
    SAYS("[winmac-slow] order of submission 8907 (main queue): 216.8 ms, 214.5 of them in its 24 passes. The longest:\n"
         "[winmac-slow]   190.50 ms: pass 21 of 24 (compute, 214 programs, the first 0000000000100000, the last of the first 64 0000000000100990; 271 dispatches (40 told 41000 groups together by memory); with locks (1), rays (1))\n"
         "[winmac-slow]   9.00 ms: pass 22 of 24 (render 1512x982, 2 programs, the first 0000000000200000, the last 0000000000300001; 940 draws; with locks (1))\n"
         "[winmac-slow]   6.00 ms: pass 23 of 24 (ray tracing structures; 12 ray tracing structures)\n"
         "[winmac-slow]   the programs of the longest, the first 64: 0000000000100000 0000000000900001 0000000000100020 ");
    assert(strlen(said) < 2600 && !strstr(said, "pass 24 of"));
    assert(atomic_load(&sp_programs) == at + 2);
    said[0] = 0;
    pictures(1, 240);                                           // the picture with the marks is complete, and the next one has them around each program
    snprintf(line, sizeof line, "[winmac-slow] picture %llu, the one with a mark at every pass, took the GPU 240 ms\n", at + 1);
    SAYS(line);
    assert(marks() == 2 && sp_how == 2 && sp_only);
    tell(&o, 1);                                                // another order of the first picture: nobody asks for a third one
    assert(atomic_load(&sp_programs) == at + 2);
    said[0] = 0;

    // Program by program: one that runs in fifty places counts with all of them.
    o.n = 0; o.at = 1000000;
    for (int i = 0; i < 50; i++) {
        add(&o, 1, 4, (u64[]){ 0x900010, 0 })->disp = 2;
        p = add(&o, 1, 1, (u64[]){ 0x100000 + 16 * (u64)i, 0 }); p->ind_disp = p->gc_n = 1;
        if (i % 10 == 9) add(&o, 0, 2, (u64[]){ 0x200000, 0 })->direct_draws = 1;
    }
    add(&o, 1, 30, (u64[]){ 0x700000, 0 })->ind_disp = 1;
    o.t[2 * o.n - 1] = 0;                                       // a mark that is missing
    tell(&o, 2);
    SAYS("[winmac-slow] order of submission 8907 (main queue): 300.5 ms, 260.0 of them in its 106 parts, with every computing program by itself. The longest:\n"
         "[winmac-slow]   200.00 ms: 50 places, the first 1 (compute, program 0000000000900010; 100 dispatches; with rays)\n");
    SAYS("[winmac-slow]   1 more have no time\n");
    assert(!strstr(said, "part 2 of") && !strstr(said, "5 places"));        // under 2 % of it is not worth a line, and passes that draw stay each by itself
    o.n = 3; o.at = o.t[5];
    said[0] = 0;
    tell(&o, 2);                                                // a small order of such a picture
    SILENT();

    // It goes on: a minute later it is measured again, and then it is over.
    pictures(1, 240);
    assert(!marks());
    said[0] = 0;
    pictures(200, 240);
    SILENT();
    for (int i = 0; !said[0]; i++) { assert(i < 60); picture(240, 1); }
    SAYS("pictures took the GPU 240 ms each, 30 ms was the middle of those before.");
    SAYS("(2 of 3 times at most, ");
    said[0] = 0;
    pictures(2, 30);
    assert(marks() == 0);
    SAYS("[winmac-slow] over after 6");
    SAYS("the one with a mark at every pass, took the GPU 30 ms\n");
    said[0] = 0;
    pictures(300, 30);
    SILENT();

    // Orders that end on several threads at once: none waits for another, and the newest picture counts
    pthread_t t[4];
    fresh();
    for (int i = 0; i < 4; i++) pthread_create(&t[i], NULL, many, NULL);
    for (int i = 0; i < 4; i++) pthread_join(t[i], NULL);
    assert(sp.picture == 5000);

    // What an order costs the processor
    struct timespec a, b;
    clock_gettime(CLOCK_THREAD_CPUTIME_ID, &a);
    pictures(100000, 30);
    clock_gettime(CLOCK_THREAD_CPUTIME_ID, &b);
    const double ns = ((double)(b.tv_sec - a.tv_sec) * 1e9 + (double)(b.tv_nsec - a.tv_nsec)) / 4e5;
    if (ns > 20000) printf("%.0f ns an order\n", ns);
    assert(ns <= 20000);                                        // with the checks of the sanitizers on
    puts("ok");
    return 0;
}
OBJC
} > "$tmp/check.m"
clang -Wall -Wextra -Wno-unused-function -Wno-format -fobjc-arc -fsanitize=address,undefined -framework Foundation "$tmp/check.m" -o "$tmp/check"
unset WINMAC_M4_SLOW_PASSES
"$tmp/check"
for times in 0 1 3 5; do WINMAC_M4_SLOW_PASSES=$times "$tmp/check"; done

# In the bridge: every order that has ended is counted, the upscaling's own too, the submission asks, and marks that are there for this alone are not looked at for anything else.
sed -n '/^static void tm_zeit(/,/^}/p' "$bridge" | grep -q '^    sp_order(art, bild, von, bis, gut);'
[ "$(grep -c "sp_order('m', 0, von, bis, 1);" "$bridge")" = "$(grep -c "zt_neu('m'" "$bridge")" ]
[ "$(grep -c "tm_mfx(tm_n, tm_ab, von, bis);" "$bridge")" = "$(grep -c "zt_neu('m'" "$bridge")" ]
grep -q 'int prof_mode = sp_now(atomic_load_explicit(&tm_bild, memory_order_relaxed), pt_modus(mk_now(now_ns())));' "$bridge"
[ "$(grep -c 'm4_prof_slots\[i\].sp_how = sp_how;' "$bridge")" = 1 ]
sed -n '/^static void m4_prof_finish(/,/^}/p' "$bridge" | grep -q '    if (s->sp_only || (!m4_prof_log() && cb_gpu_ms < pt_langsam_ms(slot))) { m4_prof_frei(s); return; }'
