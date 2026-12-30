#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Anti-lag (tools/metal/bridge/anti-lag.h and anti-lag-glue.h): how long a title is held ahead of its look at the controller. A title of three steps, the
# bridge and the graphics chip run in a time of their own, five minutes of it in a moment, with nothing on the screen and nothing on the real chip.
set -eu
cd "$(dirname "$0")/../../.."
check=$(mktemp "${TMPDIR:-/tmp}/winmac-anti-lag.XXXXXX")
trap 'rm -f "$check"' EXIT
clang -std=c11 -D_DARWIN_C_SOURCE -O1 -Wall -Werror -Wno-unused-function -x c -o "$check" - <<'C'
#include <math.h>
#include <os/lock.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef unsigned long long u64;
typedef int NTSTATUS;
static double T;                        // the time it is
static u64 now_ns(void) { return (u64)llround(T * 1e9); }
static void until(double then);
static void al_sleep(double seconds) { until(T + seconds); }
#include "tools/metal/bridge/anti-lag.h"
#include "tools/metal/bridge/anti-lag-glue.h"

static int bad;
static void is(int right, const char *what) { if (!right) { bad++; printf("wrong: %s\n", what); } }
static void near(double got, double want, double off, const char *what) { if (!(fabs(got - want) <= off)) { bad++; printf("wrong: %s: %.3f ms and not %.3f\n", what, got * 1e3, want * 1e3); } }
static unsigned seed;
static double noise(void)               // -1 to 1, mostly near 0
{
    double sum = 0;
    for (int i = 0; i < 4; i++) { seed = seed * 1664525u + 1013904223u; sum += (seed >> 8) / 16777216.0 - .5; }
    return sum / 2;
}

// The title looks at the controller and works out the world, records the picture, and hands it over: three threads, each of which waits for the one behind
// it to take what it has made. `clock`: its own (0: none). `chip`: what the graphics chip takes for the title's work, `pair`: for the made picture and the
// real one. `rough`: how much all of it changes from picture to picture. `hitch`: once in so many the world takes 30 ms more.
typedef struct { double world, record, clock, chip, pair, rough; int hitch; } Title;
typedef struct { int n, wrong; double look, apart; } Side;              // look: from the look at the controller to the chip being done
enum { PARTS = 9, MOST = 20000 };
enum { LOOK, WORLD, RECORD, BEGIN, HANDS, PART, READY, PRESENT, PAIR };
typedef struct { double at, from; int what; unsigned nr, part; u64 which; } Event;
static Event line[256];
static int lines;
static void comes(Event e)
{
    if (lines == 256) abort();
    int i = lines++;
    for (; i > 0 && line[i - 1].at < e.at; i--) line[i] = line[i - 1];  // the next one is the last
    line[i] = e;
}
static Title title;
static struct Picture { double asked, went, world, recorded, begun, ready, presented, to, slack, closed[PARTS]; int taken; } all[MOST + 2];
static double chip, bridge, tick;       // when each is free; the last tick of the clock
static unsigned tick_nr, count, menu;   // menu: with this picture the menu turns it on
static Side side[2];
static void record(unsigned k)          // may the second step begin with picture k?
{
    struct Picture *p = &all[k], *b = &all[k - 1];
    if (p->recorded || !p->world || (k > 1 && !b->begun)) return;
    p->recorded = fmax(p->world, k > 1 ? fmax(b->begun + .002, b->closed[PARTS - 1]) : 0);
    comes((Event){ .at = p->recorded, .what = RECORD, .nr = k });
}
static void hand_over(unsigned k)       // may the third?
{
    struct Picture *p = &all[k];
    if (p->taken || !p->closed[0] || (k > 1 && !all[k - 1].presented)) return;
    p->taken = 1;
    comes((Event){ .at = fmax(p->recorded + .0002, k > 1 ? all[k - 1].presented + .00005 : 0), .what = BEGIN, .nr = k });
}
static void handle(Event e)
{
    const unsigned k = e.nr;
    struct Picture *p = &all[k];
    switch (e.what) {
    case LOOK:
        p->asked = T;
        anti_lag(&(struct anti_lag_args){ .what = 2, .picture = tick_nr, .tick = (int64_t)llround((tick - T) * 1e9), .apart = (u64)llround(title.clock * 1e9) });
        p->went = T;
        comes((Event){ .at = T + title.world * (1 + title.rough * noise()) + (title.hitch && k % title.hitch == 0 ? .03 : 0), .what = WORLD, .nr = k });
        break;
    case WORLD: p->world = T; record(k); break;
    case RECORD: {
        const double takes = title.record * (1 + title.rough * noise());
        for (int i = 0; i < PARTS; i++) p->closed[i] = T + takes * (i ? (double)i / (PARTS - 1) : .05);
        if (k < MOST) comes((Event){ .at = T + .0005, .what = LOOK, .nr = k + 1 });
        hand_over(k);
        break;
    }
    case BEGIN: p->begun = T; p->slack = 1; record(k + 1); comes((Event){ .at = fmax(T, p->closed[0]), .what = HANDS, .nr = k }); break;
    case HANDS: {
        static double work;
        if (!e.part) {
            anti_lag(&(struct anti_lag_args){ .what = 0, .picture = k, .ago = (u64)llround((T - p->closed[0]) * 1e9) });
            work = title.chip * (1 + title.rough * .5 * noise());
        }
        p->slack = fmin(p->slack, T - p->closed[e.part]);
        al_takes(0);
        const u64 which = al_part();
        const double from = fmax(chip, T + (chip < T ? .0006 : .0001));
        chip = from + work / PARTS;
        comes((Event){ .at = chip, .what = PART, .nr = k, .which = which, .from = from });
        if (e.part + 1 < PARTS) comes((Event){ .at = fmax(T + .0002, p->closed[e.part + 1]), .what = HANDS, .nr = k, .part = e.part + 1 });
        else comes((Event){ .at = T + .0001, .what = READY, .nr = k });
        break;
    }
    case PART: al_part_over(e.which, e.from, T, 1); break;
    case READY:
        p->ready = T;
        if (title.clock > 0) {          // it ticks on a grid; a picture that comes late goes at once
            tick += title.clock;
            if (tick < T) tick += floor((T - tick) / title.clock) * title.clock;
            tick_nr = k;
        }
        comes((Event){ .at = title.clock > 0 ? fmax(T, tick) : T, .what = PRESENT, .nr = k });
        break;
    case PRESENT: {
        if (k == menu) { menu = 0; is(al_turn(1) == 1, "the menu turns it on"); }
        if (k > 1 && !all[k - 1].to) { comes((Event){ .at = T + .0002, .what = PRESENT, .nr = k }); break; }       // the chip gets one ahead at most
        anti_lag(&(struct anti_lag_args){ .what = 1, .picture = k, .ago = (u64)llround((T - p->ready) * 1e9), .tick = (int64_t)llround((tick - T) * 1e9), .apart = title.clock > 0, .slack = (u64)llround(p->slack * 1e9) });
        p->presented = T;
        al_presents(++count, k);
        al_got(k, now_ns(), now_ns() + 200000);
        al_sends(k, 0);
        al_sends(k, 1);
        const double from = fmax(chip + .0001, T + (chip < T ? .0008 : .0003));
        chip = from + title.pair;
        comes((Event){ .at = chip, .what = PAIR, .nr = k, .which = count, .from = from });
        hand_over(k + 1);
        break;
    }
    case PAIR: {
        p->to = T;
        al_pair_over('g', e.which, e.from, T - .0003, 1);
        al_pair_over('p', e.which, T - .0003, T, 1);
        int settled;
        Side *s = &side[al_side(T, &settled)];
        if (k < 300 || !settled) break;
        s->n++;
        s->look += T - p->went;
        s->apart += T - all[k - 1].to;
        s->wrong += al_mode() && (al_titles[k % AL_RING].nr != k || fabs(al_titles[k % AL_RING].origin - p->went) > 1e-6);
        break;
    }
    }
}
static void until(double then)
{
    while (lines && line[lines - 1].at <= then) { const Event e = line[--lines]; T = fmax(T, e.at); handle(e); }
    T = fmax(T, then);
}
// Five minutes, held and not held in turn, ten seconds each. `least`: so much later at least it looks, in seconds; `cost`: so much of its speed at most
static void compare(const char *name, Title t, double least, double most, double cost)
{
    title = t;
    seed = 7;
    lines = 0;
    count = tick_nr = 0;
    memset(all, 0, sizeof all);
    memset(side, 0, sizeof side);
    memset(&al_state, 0, sizeof al_state);
    memset(al_ring, 0, sizeof al_ring);
    memset(al_titles, 0, sizeof al_titles);
    memset(al_looks, 0, sizeof al_looks);
    al_look_n = al_aheads = al_presented = al_nr = 0;
    chip = bridge = tick = T += 100;
    const double end = T + 300;
    comes((Event){ .at = T, .what = LOOK, .nr = 1 });
    while (lines && T < end) until(line[lines - 1].at);
    const double off = side[0].look / side[0].n, on = side[1].look / side[1].n, rate = side[0].n / side[0].apart, lost = 1 - side[1].n / side[1].apart / rate;
    printf("%-46s %4.1f pictures/s, from the look to done %5.1f ms, with anti-lag %5.1f, %+.1f %% pictures\n", name, rate, off * 1e3, on * 1e3, -lost * 1e2);
    if (off - on < least || off - on > most) { bad++; printf("wrong: %s: %.1f ms less and not %.0f to %.0f\n", name, (off - on) * 1e3, least * 1e3, most * 1e3); }
    if (lost > cost) { bad++; printf("wrong: %s: costs %.1f %% and not at most %.1f\n", name, lost * 1e2, cost * 1e2); }
    if (side[0].wrong + side[1].wrong > (side[0].n + side[1].n) / 100) { bad++; printf("wrong: %s: %d looks of %d with the wrong picture\n", name, side[0].wrong + side[1].wrong, side[0].n + side[1].n); }
}

// The chip is done with a picture, `later` seconds behind the last one and `on` numbers further. The title looked 50 ms before the chip began with the pair, and
// `told` of it or not; the chip worked 12 ms for it. `out`: the last order of its pair is not over yet, and al_pair_over tells of it later.
static unsigned picture(double later, unsigned on, int told, int out)
{
    const unsigned nr = al_state.nr + on;
    const double from = al_state.from + later;
    al_presents_nr[0] = al_presented = nr;
    al_ring[nr % AL_RING] = (struct al_picture){ .f = { .nr = nr, .called = from - .001, .got = from - .001, .sent = from - .0005, .from = out ? 0 : from, .to = out ? 0 : from + .004, .parts = 1,
                                                        .part = { { from - .020, from - .020, from - .0199, from - .012, from } } }, .orders = out, .closed = 1 };
    al_titles[nr % AL_RING] = (struct al_title){ .nr = told ? nr : 0, .asked = from - .06, .origin = from - .05, .ready = from - .03, .settled = 1 };
    al_settle();
    return nr;
}

int main(void)
{
    setenv("WINMAC_ANTI_LAG", "3", 1);
    // Two of three parts side by side, the second over before the first: 6 ms are covered, not 9
    ALFrame f = { .nr = 5, .origin = .9, .asked = .9, .parts = 3, .part = { { .950, .951, .952, 1.000, 1.004 }, { .951, .952, .953, 1.001, 1.003 }, { .952, .953, .954, 1.004, 1.006 } } };
    near(al_work(&f, 0), .006, 1e-9, "parts side by side count once");
    near(al_work(&f, 1.002), .004, 1e-9, "and only behind the pair before");
    // A part that the chip had to wait for leaves no room, however long the chip took to begin; the pair behind it follows at once
    ALFrame g = { .nr = 5, .asked = .9, .origin = .9, .ready = .980, .called = 1.0, .got = 1.0, .sent = 1.0005, .from = 1.0206, .to = 1.0246, .parts = 2, .part = { { .950, .950, .9501, .9502, .960 }, { .9999, 1.0, 1.0001, 1.0006, 1.0206 } } };
    near(al_room(&g, .9400), 0, 2e-4, "a part the chip waited for leaves no room");
    g.part[0] = (ALPart){ .950, .950, .9501, .9502, 1.000 };
    g.part[1] = (ALPart){ .9799, .9800, .9801, 1.0001, 1.0206 };
    near(al_room(&g, .9400), 0, 2e-4, "the first part is what the chip waited for");
    g.part[0].from = .9700;
    near(al_room(&g, .9695), .0195, 6e-4, "the room up to when the chip was free");

    // The title's clock is what everything waits for: two pictures less stand in line, and none is lost
    compare("clock 30, chip 26 ms, title 25 ms", (Title){ .016, .009, 1 / 30., .022, .0044, .1, 0 }, .050, .064, .002);
    compare("clock 60, chip 13 ms, title 10 ms", (Title){ .006, .004, 1 / 60., .010, .003, .1, 0 }, .025, .034, .002);
    // The chip is
    compare("chip 32 ms, title 25 ms", (Title){ .016, .009, 0, .028, .0044, .1, 0 }, .060, .090, .015);
    compare("chip 32 ms, title 25 ms, rough", (Title){ .016, .009, 0, .028, .0044, .3, 0 }, .060, .090, .015);
    compare("clock 30, chip 38 ms, title 25 ms", (Title){ .016, .009, 1 / 30., .034, .0044, .1, 0 }, .070, .110, .015);
    compare("clock 30, chip 66 ms, title 30 ms", (Title){ .020, .010, 1 / 30., .060, .006, .1, 0 }, .140, .200, .015);
    // The title is: nothing to win, and nothing may be lost
    compare("chip 15 ms, title 39 ms", (Title){ .030, .009, 0, .012, .003, .1, 0 }, -.001, .002, .002);
    // Hitches of its own: no reason to be careful
    compare("clock 30, chip 30 ms, a hitch in 40", (Title){ .016, .009, 1 / 30., .026, .0044, .1, 40 }, .045, .064, .006);

    // Off, and turned on in the middle of it by the menu
    is(al_turn(0) == 0, "the menu turns it off");
    menu = 2000;
    compare("clock 30, chip 30 ms, turned on by the menu", (Title){ .016, .009, 1 / 30., .026, .0044, .1, 0 }, .045, .064, .002);
    is(al_turn(-1) == 3, "and what the environment says holds again");

    // The line of the log counts a picture once, with its own work and its own wait, and only where something was learned from it. After a gap or a number left
    // out all that is known is forgotten: what an older one has left behind (here a second each) must not go in again.
    compare("clock 30, chip 30 ms, before the gaps", (Title){ .016, .009, 1 / 30., .026, .0044, .1, 0 }, .045, .064, .002);
    memset(al_ring, 0, sizeof al_ring);
    memset(al_sums, 0, sizeof al_sums);
    static const struct { const char *what; double later; unsigned on; int told, counts, knows; } come[] = {        // knows: so many are known behind it, -1: one more
        { "one like any other",                     .036, 1, 1, 1, -1 },
        { "a slow one whose number goes on",        .150, 1, 1, 1, -1 },
        { "one after a gap",                        .250, 1, 1, 0,  0 },
        { "the first behind the gap",               .036, 1, 1, 1,  1 },
        { "the second",                             .036, 1, 1, 1,  2 },
        { "one behind a number left out",           .036, 2, 1, 0,  0 },
        { "the next",                               .036, 1, 1, 1,  1 },
        { "one the title did not tell of",          .036, 1, 0, 0,  1 },
        { "the next one after that",                .036, 1, 1, 1,  2 },
        { "the same number again",                  .036, 0, 1, 0,  2 },
    };
    const struct al_sum *sum = &al_sums[0];
    int n = 0;
    double lost = 0;
    for (unsigned i = 0; i < sizeof come / sizeof *come; i++) {
        const unsigned knew = al_state.needs;
        const double pair = al_state.to - al_state.from;
        al_state.did = al_state.lost = 1;
        picture(come[i].later, come[i].on, come[i].told, 0);
        n += come[i].counts;
        if (come[i].counts) lost += come[i].later - pair - .012;        // the chip had the pair before and this one's work to do, and waited for the rest
        is(sum->n == n && !al_sums[1].n && al_state.needs == (come[i].knows < 0 ? knew + 1 : (unsigned)come[i].knows), come[i].what);
        near(sum->lead, n * (.050 - .012), 1e-6, come[i].what);
        near(sum->lost, lost, 1e-6, come[i].what);
    }
    // One whose end is told late holds up those behind it; then each of them is counted, in order
    const unsigned late = picture(.036, 1, 1, 1);
    const double from = al_state.from + .036;
    picture(.072, 2, 1, 0);
    is(sum->n == n && al_state.nr == late - 1, "nothing goes ahead of one that is not over");
    al_presents_nr[1] = late;
    al_pair_over('p', 1, from, from + .004, 1);
    is(sum->n == n + 2 && al_state.nr == late + 1, "both once its end is told");
    near(sum->lost, lost + 2 * .020, 1e-6, "each with its own wait");
    // The screen shows pictures nothing was learned from as well, so the line says how many that were, and how many had a made one ahead
    const unsigned gap = picture(.250, 1, 1, 0);
    const double look = al_titles[gap % AL_RING].origin;
    al_shown(gap - 1, 1, al_titles[(gap - 1) % AL_RING].origin + .096);
    al_shown(gap, 0, look + .080);
    FILE *said = tmpfile(), *errors = stderr;
    char line[600] = "";
    al_told = look - 1000;
    stderr = said;
    al_shown(gap, 1, look + .100);
    stderr = errors;
    rewind(said);
    is(fgets(line, sizeof line, said) && strstr(line, "anti-lag off (measured only): 8 pictures; ") && strstr(line, "on the screen 98.0 ms, to the made one ahead of it 80.0, ")
       && strstr(line, "; the screen showed 2 pictures and 1 made ones\n") && fgetc(said) == EOF, "the line of the log says over how many pictures its times are");
    fclose(said);
    // More than one made picture ahead of a real one: the first of them says how long it takes until something shows, whichever is told first, and one that was left out says nothing
    const unsigned four = picture(.040, 1, 1, 0);
    const double looks = al_titles[four % AL_RING].origin;
    al_shown(four, 0, looks + .078);
    al_shown(four, 0, looks + .070);
    al_shown(four, 0, 0);
    al_shown(four, 0, looks + .086);
    said = tmpfile();
    al_told = looks - 1000;
    stderr = said;
    al_shown(four, 1, looks + .094);
    stderr = errors;
    rewind(said);
    is(fgets(line, sizeof line, said) && strstr(line, "on the screen 94.0 ms, to the made one ahead of it 70.0, ") && strstr(line, "; the screen showed 1 pictures and 3 made ones\n"), "and how many made ones there were");
    fclose(said);

    near(al_clock, 1 / 30., 1e-6, "how far apart the ticks of the title's clock are is known from its looks at the controller");

    // Nothing is held before enough is known, after a gap, or with a picture that is not whole
    ALState s;
    memset(&s, 0, sizeof s);
    is(al_hold(&s, 1, 1, NULL, 0) == 0, "nothing is known at first");
    for (unsigned k = 1; k <= 60; k++) {
        ALFrame p = { .nr = k, .asked = k * .035 - .05, .origin = k * .035 - .05, .ready = k * .035 - .03, .called = k * .035 - .001, .got = k * .035 - .001, .sent = k * .035 - .0005, .from = k * .035, .made = k * .035 + .003, .to = k * .035 + .004, .parts = 1,
                      .part = { { k * .035 - .035, k * .035 - .035, k * .035 - .0345, k * .035 - .030, k * .035 - .0001 } } };
        is(al_done(&s, &p) == (k > 1), "every picture but the first teaches something");
    }
    is(al_knows(&s), "sixty pictures are enough");
    is(al_hold(&s, 67, 61 * .035, NULL, 0) == 0, "too far ahead of what is known");
    const unsigned needs = s.needs;
    ALFrame p = { .nr = 61, .from = 61 * .035, .to = 61 * .035 + .004, .lost = 1 };
    is(!al_done(&s, &p) && s.needs == needs && s.nr == 61, "nothing is learned of a picture that is not whole");
    p = (ALFrame){ .nr = 75, .from = 75 * .035, .to = 75 * .035 + .004 };
    is(!al_done(&s, &p) && !al_knows(&s) && al_hold(&s, 76, 75 * .035 + .001, NULL, 0) == 0, "after a gap it learns anew");
    // The window keeps the pair back for 20 of 55 ms: the pictures come 55 ms apart, but the title and the chip take 35 of them. Where the chip still works on the picture meanwhile, or the
    // title is what everything waits for, nothing is taken off.
    static const struct { const char *what; double kept, work_to, own; } waits[] = {
        { "what the window kept the chip waiting for is not the title's pace", .020, .0205, .035 },
        { "the chip had work meanwhile",                                       .020, .0002, .0548 },
        { "nobody was kept waiting",                                           0,    .0205, .055 },
    };
    for (unsigned w = 0; w < sizeof waits / sizeof *waits; w++) {
        memset(&s, 0, sizeof s);
        for (unsigned k = 1; k <= 40; k++) {
            const double from = 1 + k * .055;
            const ALFrame q = { .nr = k, .asked = from - .070, .origin = from - .070, .ready = from - .030, .called = from - .0005 - waits[w].kept, .got = from - .0005, .sent = from - .0003, .from = from, .made = from + .003,
                                .to = from + .004, .parts = 1, .part = { { from - .049, from - .049, from - .0489, from - .0488, from - waits[w].work_to } } };
            al_done(&s, &q);
        }
        near(al_own(&s, 0), waits[w].own, 1e-6, waits[w].what);
        near(al_own(&s, 1 / 30.), waits[w].own, 1e-6, "nor where the title has a clock it does not keep up with");
        near(al_own(&s, .055), .055, 1e-6, "a title that keeps up with its clock has the clock's pace, whatever the window does");
        near(al_pace(&s), .055, 1e-6, "and the pictures come 55 ms apart all the same");
        // This is what the plan of made pictures gets to hear.
        const double last = 1 + 40 * .055;
        double took = 0;
        al_state = s;
        al_ring[41 % AL_RING] = (struct al_picture){ .f = { .nr = 41, .parts = 1, .part = { { last, last, last + .0001, last + .0045, 0 } } } };
        is(al_turn(1) == 1 && al_forecast(41, (u64)((last + .030) * 1e9), &took) > last + .030, "the plan hears when the chip will be done");
        near(took, waits[w].own, 1e-6, "and the title's own pace");
        al_clock = .055;
        is(al_forecast(41, (u64)((last + .030) * 1e9), &took) > last + .030, "the same with a slower clock");
        near(took, .055, 1e-6, "which is the title's pace then");
        al_clock = 1 / 30.;
        is(al_turn(-1) == 3, "back to what the environment says");
    }
    if (bad) return 1;
    puts("Anti-lag checks passed");
    return 0;
}
C
"$check"
