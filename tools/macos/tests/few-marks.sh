#!/bin/sh
# A handful of time marks in every order (WINMAC_M4_FEW_MARKS, tools/metal/bridge/few-marks.h): where they are set, and what they say about an order that the GPU lost or never gets done with.
# The bridge's own text with made-up orders, a made-up command buffer and made-up marks. No GPU is asked for anything.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
bridge="$root/tools/macos/metal-bridge.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-few-marks.XXXXXX")"
trap 'rm -f "$tmp/check.m" "$tmp/check"; rmdir "$tmp"' EXIT
# The emergency brake ends the game while the order is still open, so the flight recorder has to ask for its marks, unless every pass has some.
grep -q '^#define HF_MEHR(bb, ring, schlange) do .* if (m4_cb_bb\[bb\].marken == M4_PROF_OFF + 1) { if (@available(macOS 26.0, \*)) fm_say(bb, a->serie, zt_schlange(schlange), 0, 0);' "$bridge" || { echo "the flight recorder does not ask for the few marks"; exit 1; }

{
    cat <<'OBJC'
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <assert.h>
#include <stdatomic.h>
#include <time.h>
typedef unsigned long long u64;
static char said[1 << 16];
#define fprintf(where, ...) snprintf(said + strlen(said), sizeof said - strlen(said), __VA_ARGS__)
#define hf_sag(...) fprintf(stderr, __VA_ARGS__)
static u64 m4_ph_get(u64 h) { return h; }
static uint32_t m4_ph_marks(u64 h);
OBJC
    cat "$root/tools/metal/bridge/program-marks.h" "$root/tools/metal/bridge/order-programs.h"
    grep '^static inline int m4_marke_da(' "$bridge"
    echo 'enum {'; grep '^ *K_WIRE_RESOLVE = ' "$bridge"; echo '};'
    cat <<'OBJC'
static uint32_t m4_ph_marks(u64 h) { return PM_KNOWN | (h >= 0x900000 ? PM_RAYS : 0); }         // made-up programs: the high ones trace rays
@interface Heap : NSObject { @public u64 t[4096]; NSUInteger count, cleared; } @end
@implementation Heap
- (void)invalidateCounterRange:(NSRange)r { assert(r.location + r.length <= count); for (NSUInteger i = 0; i < r.length; i++) t[r.location + i] = 0; cleared++; }
- (NSData *)resolveCounterRange:(NSRange)r { assert(r.location + r.length <= count); return [NSData dataWithBytes:t + r.location length:8 * r.length]; }
@end
@interface Commands : NSObject { @public NSUInteger at[64], n; } @end
@implementation Commands
- (void)writeTimestampIntoHeap:(Heap *)heap atIndex:(NSUInteger)i { assert(i < heap->count && n < 64); at[n++] = i; }
@end
static int no_memory;
@interface Device : NSObject @end
@implementation Device
- (id)newCounterHeapWithDescriptor:(MTL4CounterHeapDescriptor *)d error:(NSError **)e
{
    assert(d.type == MTL4CounterHeapTypeTimestamp && d.count <= 4096);
    if (no_memory) return nil;
    Heap *const h = [Heap new];
    h->count = d.count;
    return h;
}
@end
static id device;
OBJC
    cat "$root/tools/metal/bridge/few-marks.h"
    cat <<'OBJC'
#define SAYS(text) do { if (!strstr(said, text)) { printf("missing: %s\nin:\n%s", text, said); exit(1); } } while (0)
enum { PLAIN = 0x100000, RAYS = 0x900000, BUILD = 7 };          // programs, and a kind of command that builds structures
static Commands *cb;
static uint32_t place, calls;
static void order(uint32_t at)                                  // begins as in the bridge
{
    cb = [Commands new];
    place = at;
    calls = fm_open.n = pl_open.n = pl_open.all = op_open[OP_COMPUTE].n = op_open[OP_COMPUTE].all = 0;
    said[0] = 0;
}
// A pass as the bridge goes through it. `begins`: what it begins with. Then the programs in it, up to a 0.
static void computes(u64 begins, const u64 *programs)
{
    fm_ahead((id)cb, place, begins);
    pl_begin(OP_COMPUTE, (struct pl_counts){ calls });
    for (; *programs; programs++) op_note(OP_COMPUTE, *programs, calls++, 0);
    fm_behind((id)cb, place);
}
static void plain(uint32_t n) { for (; n; n--) computes(PLAIN, (u64[]){ PLAIN, PLAIN + 16, 0 }); }
static void draws(void) { fm_ahead((id)cb, place, 0); struct pl_pass *const p = pl_begin(OP_DRAW, (struct pl_counts){ 0 }); p->w = 1280; p->h = 720; }
static double ms_of[64];                                        // when the GPU wrote each mark, from the begin of the order on
static void lost(uint32_t written, double ran)                  // so many marks were written, and it ran so long
{
    op_close((int)place);
    fm_close((int)place);
    for (uint32_t i = 0; i < written; i++) ((Heap *)fm_heap)->t[cb->at[i]] = (u64)((1000 + ms_of[i] / 1e3) * 24e6);
    fm_say((int)place, 8907, "main", 1000, 1000 + ran / 1e3);
}
int main(void)
{
    device = [Device new];
    unsetenv("WINMAC_M4_FEW_MARKS");
    if (getenv("OFF")) { assert(!fm_on() && !said[0]); return 0; }
    setenv("WINMAC_M4_FEW_MARKS", "1", 1);
    assert(fm_on());
    SAYS("winmac_metal: WINMAC_M4_FEW_MARKS=1: time marks around the passes that trace rays and at every 8th pass");
    if (getenv("NO_MEMORY")) {                                  // it is said once, and nothing is asked for again
        no_memory = 1;
        order(0);
        plain(40);
        assert(!cb->n && !fm_heap && !fm_open.n);
        fm_say(0, 1, "main", 1, 2);
        assert(!strcmp(said, "winmac_metal: Metal gives out no memory for time marks, so there are none (WINMAC_M4_FEW_MARKS)\n"));
        return 0;
    }

    // A large order: a mark at every eighth pass, and one on each side of the pass with rays, where 16 is one of both.
    order(3);
    plain(10); draws(); plain(5);
    computes(RAYS, (u64[]){ RAYS, 0 });
    plain(16); draws();
    assert(cb->n == 5 && cb->at[0] == 3 * FM_MOST && cb->at[4] == 3 * FM_MOST + 4 && ((Heap *)fm_heap)->cleared == 1);
    ms_of[0] = 3.12; ms_of[1] = 7.905;
    lost(2, 92.6);
    SAYS("[winmac-hang] order of submission 8907 (main queue): of its few time marks 2 of 5 were written: the GPU had not ended pass 17 of 34 (compute, with rays)\n");
    SAYS("behind how many passes each mark is, and its ms from the begin of the order (R: behind a pass with rays, F: behind FSR 4, X: behind MetalFX, W: behind the wires that are drawn again, -: not written): 8 3.120, 16 7.905, 17R -, 24 -, 32 -\n");

    // The same place again, with other marks in it from before: nothing of them is left. The GPU stood ahead of the first.
    order(3);
    plain(34);
    lost(0, 80);
    SAYS("of its few time marks 0 of 4 were written: the GPU had not ended one of the passes 1 to 8 of 34, or had not begun\n");
    SAYS("ms from the first mark (");

    // A pass that begins with something else than rays: the first time there is only the mark behind it, from then on one ahead as well.
    for (int again = 0; again < 2; again++) {
        order(4);
        plain(18);
        computes(BUILD, (u64[]){ PLAIN, RAYS + 16, 0 });
        plain(3);
        assert(cb->n == (again ? 4 : 3));
        lost(again ? 3 : 2, 90);
        SAYS(again ? "the GPU had not ended pass 19 of 22 (compute, with rays)\n" : "the GPU had not ended one of the passes 17 to 19 of 22\n");
    }
    order(4);                                                   // a pass that begins with what is none of both is not remembered: there are too many of those
    computes(0, (u64[]){ RAYS, 0 });
    computes(0, (u64[]){ PLAIN, 0 });
    assert(cb->n == 1 && fm_first_n == 1);

    order(4);                                                   // two with rays in a row: the mark behind the first is the one ahead of the second
    computes(RAYS, (u64[]){ RAYS, 0 });
    computes(RAYS, (u64[]){ RAYS, 0 });
    assert(cb->n == 3);

    // As on an M4: every mark is there, because the order ended after all. The longest time says it then, also ahead of the first mark and behind the last.
    for (int where = 0; where < 3; where++) {
        order(5);
        plain(4);
        computes(RAYS, (u64[]){ RAYS, 0 });
        draws(); plain(3);
        assert(cb->n == 3);
        const double at[3][4] = { { 1.5, 131.76, 132, 133 }, { 130, 131, 132, 133 }, { 1, 2, 3, 133 } };
        memcpy(ms_of, at[where], sizeof at[where]);
        lost(3, at[where][3]);
        SAYS(where == 0 ? "all 3 were written: the longest time was 130.26 ms in pass 5 of 9 (compute, with rays)\n" :
             where == 1 ? "all 3 were written: the longest time was 130.00 ms in one of the passes 1 to 4 of 9\n" : "all 3 were written: the longest time was 130.00 ms in pass 9 of 9 (compute)\n");
    }
    op_close(5);                                                // the clock of the marks is another one: what is ahead of the first and behind the last is not known
    fm_say(5, 1, "second", 5, 6);
    SAYS("order of submission 1 (second queue): of its few time marks all 3 were written: ");
    SAYS("ms from the first mark (");

    for (uint8_t by = 1; by < 3; by++) {                        // drawing, and upscaling, which is no pass: by FSR 4, and by MetalFX inside the order
        order(6);
        for (int i = 0; i < 9; i++) draws();
        fm_set((id)cb, place, (struct fm_mark){ .behind = (uint16_t)pl_open.all });
        fm_set((id)cb, place, (struct fm_mark){ .behind = (uint16_t)pl_open.all, .scaled = by });
        draws();
        ms_of[0] = 1;
        lost(1, 90);
        SAYS("the GPU had not ended pass 9 of 10 (draw 1280x720)\n");
        said[0] = 0;
        ((Heap *)fm_heap)->t[cb->at[1]] = (u64)(1000.002 * 24e6);
        fm_say(6, 2, "main", 1000, 1000.09);
        SAYS(by == 1 ? "the GPU had not ended the upscaling by FSR 4 behind pass 9 of 10\n" : "the GPU had not ended the upscaling by MetalFX behind pass 9 of 10\n");
        SAYS(by == 1 ? ": 8 1.000, 9 2.000, 9F -\n" : ": 8 1.000, 9 2.000, 9X -\n");
    }

    // The wires that are drawn again behind FSR 4 have a mark behind them, also where every eighth pass has one. The GPU stands in them and never gets done: nobody reports that order.
    for (uint32_t between = 0; between < 2; between++) {
        order(8);
        plain(4); draws(); plain(1);
        fm_set((id)cb, place, (struct fm_mark){ .behind = (uint16_t)pl_open.all });
        fm_set((id)cb, place, (struct fm_mark){ .behind = (uint16_t)pl_open.all, .scaled = 1 });
        plain(between); draws();
        computes(K_WIRE_RESOLVE, (u64[]){ PLAIN, 0 });
        plain(10);
        assert(cb->n == 4 + !between);
        op_close((int)place);
        fm_close((int)place);
        for (int i = 0; i < 2; i++) ((Heap *)fm_heap)->t[cb->at[i]] = (u64)((2000 + i / 1e3) * 24e6);
        fm_say((int)place, 8908, "main", 0, 0);
        SAYS(between ? "order of submission 8908 (main queue): of its few time marks 2 of 4 were written: the GPU had not ended one of the passes 7 to 8 of 19, and the last of these draws the wires again\n" :
                       "order of submission 8908 (main queue): of its few time marks 2 of 5 were written: the GPU had not ended pass 7 of 18 (draw 1280x720, the wires again)\n");
        SAYS(between ? "ms from the first mark (" : "-: not written): 6 0.000, 6F 1.000, 7W -, 8 -, 16 -\n");
        for (uint32_t i = 2; i < cb->n; i++) ((Heap *)fm_heap)->t[cb->at[i]] = (u64)((2000 + i / 1e3) * 24e6);
        said[0] = 0;                                            // all of them are there and it is still open, so it stands behind the last
        fm_say((int)place, 8908, "main", 0, 0);
        SAYS(between ? "4 of 4 were written: the GPU had not ended one of the passes 17 to 19 of 19\n" : "5 of 5 were written: the GPU had not ended one of the passes 17 to 18 of 18\n");
    }

    order(7);
    plain(3);
    lost(0, 90);
    assert(!strcmp(said, "[winmac-hang] order of submission 8907 (main queue): it is too small for a time mark, it has 3 passes\n"));

    order(FM_ORDERS - 1);                                       // more than there is room for: the last ones are missing, and nothing is written past the place
    plain(140);
    assert(cb->n == FM_MOST && cb->at[FM_MOST - 1] == FM_ORDERS * FM_MOST - 1);
    for (int i = 0; i < FM_MOST; i++) ms_of[i] = 1 + i;
    lost(FM_MOST, 90);
    SAYS("all 16 were written: the longest time was 74.00 ms in one of the passes 129 to 140 of 140\n");

    // What it costs the processor: 187 passes and 2,720 changes of the program a picture.
    struct timespec a, b;
    clock_gettime(CLOCK_THREAD_CPUTIME_ID, &a);
    for (int k = 0; k < 17000; k++) {
        const uint32_t to = (uint32_t)k % FM_ORDERS;
        fm_open.n = cb->n = 0;
        place = to;
        for (int i = 0; i < 11; i++) computes(PLAIN, (u64[]){ PLAIN, PLAIN + 16, PLAIN + 32, PLAIN + 48, PLAIN + 64, PLAIN + 80, PLAIN + 96, PLAIN + 112, 0 });
        op_close((int)to);
        fm_close((int)to);
    }
    clock_gettime(CLOCK_THREAD_CPUTIME_ID, &b);
    const double us = ((double)(b.tv_sec - a.tv_sec) * 1e9 + (double)(b.tv_nsec - a.tv_nsec)) / 1e6;
    assert(us < 500);                                           // with the checks of the sanitizers on
    said[0] = 0;
    for (int i = 0; i < 40; i++) fm_say(7, 1, "main", 1, 2);
    uint32_t lines = 0;
    for (const char *s = said; (s = strchr(s, '\n')); s++) lines++;
    assert(lines <= 16);                                        // said often enough
    said[0] = 0;
    fm_say(8, 8908, "main", 0, 0);                              // but not for the one that ends the game
    SAYS("order of submission 8908 (main queue): of its few time marks");
    puts("ok");
    return 0;
}
OBJC
} > "$tmp/check.m"
clang -Wall -Wno-unused-function -Wno-unused-variable -Wno-unguarded-availability-new -Wno-format -Wno-objc-method-access -fobjc-arc -fsanitize=address,undefined -mmacosx-version-min=26.0 \
    -framework Foundation -framework Metal "$tmp/check.m" -o "$tmp/check"
"$tmp/check"
OFF=1 "$tmp/check"
NO_MEMORY=1 "$tmp/check"

# In the bridge: marks only where no pass has its own, on both sides of a computing pass and ahead of a drawing one, and every way an order can end takes its marks with it.
grep -q 'const int fm_an = fm_on() && !prof_mode;' "$bridge"
[ "$(grep -c 'FM(fm_behind);' "$bridge")" = 1 ]
[ "$(grep -c 'FM(fm_ahead, 0);' "$bridge")" = 1 ]
[ "$(grep -c 'FM(fm_ahead, kind == K_DISPATCH ? o\[0\]' "$bridge")" = 1 ]
[ "$(grep -o 'op_close([a-z_]*); fm_close([a-z_]*);' "$bridge" | wc -l)" -eq "$(grep -o 'op_close([a-z_]*);' "$bridge" | wc -l)" ]
