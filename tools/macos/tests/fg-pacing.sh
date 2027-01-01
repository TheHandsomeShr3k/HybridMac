#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Even gaps between made and real pictures (tools/metal/bridge/fg-pacing.h): titles of 10 to 80 pictures a second on screens of several kinds, worked out
# without one.
set -eu
cd "$(dirname "$0")/../../.."
check=$(mktemp "${TMPDIR:-/tmp}/winmac-pacing.XXXXXX")
trap 'rm -f "$check"' EXIT
clang -std=c11 -O1 -Wall -Werror -Wno-unused-function -fsanitize=bounds -fsanitize-trap=bounds -fstrict-flex-arrays=3 -x c -o "$check" - <<'C'
#include <stdio.h>
#include <stdlib.h>
#include "tools/metal/bridge/fg-pacing.h"
#include "tools/metal/bridge/anti-lag.h"

// `step`, `least`: what macOS says of a screen. What it does: it changes at multiples of `real` (0: at any time), a picture shows `way` after it is done at
// the soonest, and is given back `back` before the one after it shows. `later`: a time asked for comes one whole picture later (in a window). `asked`: that long
// before instead of `back`, if the one after it shows at a time asked for (0: as `back`). `blind`: it does not wait for the chip, and shows a made picture at the
// time asked for even if that is not done with it.
typedef struct { const char *name; double step, least, real, way, back; int later; double asked; int blind; } Screen;
static const Screen whole = { "MacBook Pro, whole screen", 1 / 240.0, 1 / 120.0, 1 / 240.0, .0038, -.0004, 0 };
static const Screen window = { "MacBook Pro, window", 1 / 240.0, 1 / 120.0, 1 / 120.0, .0168, .0165, 1 };
static const Screen slow = { "", 1 / 240.0, 1 / 120.0, 1 / 120.0, .0232, -.0004, 0 };           // that one, whole, for two seconds at times
static const Screen sixty = { "60 Hz, whole screen", 1 / 60.0, 1 / 60.0, 1 / 60.0, .0045, -.0004, 0 };
static const Screen sixty_window = { "60 Hz, window", 1 / 60.0, 1 / 60.0, 1 / 60.0, .0335, .0330, 1 };
static const Screen saving = { "MacBook Pro that saves power", 1 / 240.0, 1 / 120.0, 1 / 60.0, .0045, -.0004, 0 };      // macOS says what it could do
static const Screen mini = { "60 Hz, Mac mini", 1 / 60.0, 1 / 60.0, 1 / 60.0, .0135, .0161, 0, -.0004 };               // measured on an M6 with AMD Redstone
static const Screen behind = { "60 Hz, shown late", 1 / 60.0, 1 / 60.0, 1 / 60.0, .0240, .0161, 0, -.0004 };             // measured on an M5
static const Screen steps = { "120 Hz, whole steps", 1 / 120.0, 1 / 120.0, 1 / 120.0, .0060, .0080, 0, -.0004 };
static const Screen steps_late = { "120 Hz, whole steps, late", 1 / 120.0, 1 / 120.0, 1 / 120.0, .0090, .0080, 0, -.0004 };        // measured on two M5
static const Screen hundred = { "100 Hz, shown late", 1 / 100.0, 1 / 100.0, 1 / 100.0, .0140, .0095, 0, -.0004 };               // supposed, after those of 60 and 120
static const Screen blind = { "MacBook Pro, whole screen, does not wait", 1 / 240.0, 1 / 120.0, 1 / 240.0, .0025, -.0004, 0, 0, 1 };      // read in the log of an M3 Pro
static const Screen any = { "Adaptive-Sync up to 144 Hz", 0, 1 / 144.0, 0, .0038, -.0004, 0 };
static const Screen variable = { "variable, 40 to 60 Hz", 0, 1 / 60.0, 0, .0045, -.0004, 0 };          // read in the report of an M5 Pro with a screen of its own

static double other_from, other_to, other_steps;        // for so long the screen changes at multiples of `other_steps` (0: at any time), whatever it did before
static double at(double from, Screen s)
{
    const double real = from >= other_from && from < other_to ? other_steps : s.real;
    return real > 0 ? ceil(from / real - 1e-6) * real : from;
}
static unsigned seed;
static double noise(void)               // -1 to 1, mostly near 0
{
    double sum = 0;
    for (int i = 0; i < 4; i++) { seed = seed * 1664525u + 1013904223u; sum += (seed >> 8) / 16777216.0 - .5; }
    return sum / 2;
}
enum { REAL_ONLY, AT_ONCE, HALVES, PLANNED };   // no made pictures; both at once; both wait for half the time between two real ones; this rule
// pictures a second, ms from the title's clock, share of real ones by themselves, ms from done to the screen, share of made ones on it before they were done, how much at most
typedef struct { double rate, off, alone, delay, early, most; } Result;

// 0: the title hands over a picture some 17 ms before the graphics chip is done with it. Else the chip is at its limit: the title hands over the next one so
// long after the last call came back, and the chip has work ahead of it all the time.
static double busy;
static int deaf;                        // the rule does not hear when the chip is done
static double heavy;                    // the first hundred pictures take so long (0: as the others)
static double unsure = .0007;           // with anti-lag the rule knows to so much when the chip will be done: measured
static int lagless;                     // anti-lag tells the rule when the chip will be done, and what the title takes: 1 by itself, 2 with what the window kept it waiting for, 3 as if it had no clock
static double clocked;                  // the title's own clock lets it call once in so long, and the chip still has more than half of the picture to do then (0: it is not the clock it waits for)

static int learnt, learnt_row;          // how many plans took the steps of a screen for other ones than macOS says, though they are what it says

// `took`: what the title needs for a picture, `then`: every other 45 pictures. `every`: the screen is slow for two seconds of so many. `miss`: it misses one of so many.
static Result run(double took, double then, double limit, Screen screen, int rule, double every, int miss)
{
    enum { ALL = 1200, FROM = 60 };
    static double shown[2 * ALL + 2], call[ALL];
    static char timed[2 * ALL + 2];
    static struct { FGPair pair; ALFrame lag; } way[ALL];
    ALState lag = { .nr = 0 };
    FGPlan plan = { .least = screen.least, .fine = screen.step, .limit = limit };
    double done = 1, returned = 1, tick = 1, real = 0, mean = took, began = 0, ended = 0, off = 0, delay = 0, most = 0;
    int count = 0, alone = 0, told = 0, known = 0, gaps = 0, early = 0;
    const double make = busy > 0 ? .0043 : .0015;               // the least from having the window's pictures until the chip is done
    seed = 7;
    for (int i = 0; i < ALL; i++) {
        const double own = fmax((heavy > 0 && i < 100 ? heavy : i / 45 % 2 ? then : took) * (1 + .03 * noise()), clocked > 0 ? 0 : limit);
        if (clocked > 0) tick += fmax(1, floor((returned + .002 - tick) / clocked)) * clocked;         // its next tick, or the last one that has passed
        const double free = fmax(tick, returned + .002), ready = clocked > 0 ? fmax(done, free - own * .4) + own : fmax(done, returned + .001) + own;
        const double called = call[i] = clocked > 0 ? free : busy > 0 ? returned + .0016 + busy * (1 + .5 * noise()) : fmax(returned + .002, ready - fmin(.017, own * .6) + .0012 * noise());
        const Screen s = every > 0 && fmod(called, every) < 2 ? slow : screen;
        for (; known < i && way[known].pair.ready + .0005 < called; known++) if (!deaf) { plan_done(&plan, &way[known].pair); al_done(&lag, &way[known].lag); }
        for (; told < i && way[told].pair.shown_real + .0005 < called; told++) plan_shown(&plan, &way[told].pair);
        const int two = rule == REAL_ONLY ? 0 : rule != PLANNED || plan_two(&plan, called);
        // Three pictures to go round: all but one, or all but two, have to be back.
        const int needed = count - (two ? 1 : 2);
        returned = needed >= 0 ? fmax(called, shown[needed] - (timed[needed] && s.asked ? s.asked : s.back)) : called;
        for (; known < i && way[known].pair.ready + .0005 < returned; known++) if (!deaf) { plan_done(&plan, &way[known].pair); al_done(&lag, &way[known].lag); }
        done = fmax(ready, returned + make);
        if (i) mean = .85 * mean + .15 * (called - call[i - 1]);
        const double first = at(fmax(done + s.way, real + s.least - 1e-4), s);
        FGPair *p = &way[i].pair;
        *p = (FGPair){ .planned = 0 };
        plan.sure = lagless && two && al_knows(&lag) ? done + unsure * noise() : 0;
        plan.sure_took = lagless == 2 ? al_pace(&lag) : al_own(&lag, lagless == 3 ? 0 : clocked > 0 ? clocked : limit);
        const int planned = rule == PLANNED && plan_pair(&plan, p, called, returned - called, !two, !i);
        const double half = rule == HALVES ? mean * .5 - .0005 : 0, late = s.later ? s.least : 0;
        double made = planned ? fmax(s.blind ? at(real + s.least - 1e-4, s) : first, at(plan_ask(p, p->made), s) + late) : at(fmax(first, real + half), s);
        if (miss && i % miss == 0) made += s.least;
        double second = at(made + s.least - 1e-4, s);
        if (planned) second = fmax(second, at(plan_ask(p, p->real), s) + late);
        else if (rule == HALVES) second = fmax(second, at(made + half, s));
        if (!two) second = made;
        if (i > FROM) {
            const double clock = (clocked > 0 ? clocked : busy > 0 ? fmax(took, busy + .0016) : call[i - 1] - call[i - 2]) * .5;
            if (two) { off += fabs(made - real - clock) + fabs(second - made - clock); gaps += 2; early += made < done; most = fmax(most, done - made); }
            else alone++;
            delay += second - done;
        }
        p->given = returned + .0005;
        p->begun = fmax(p->given, done - make + .0005);
        p->ready = done;
        const double end = ready - make + .0005;                // the chip was done with the title's own work
        way[i].lag = (ALFrame){ .nr = (unsigned)i + 1, .asked = called - .02, .origin = called - .02, .ready = called, .called = called, .got = returned, .sent = p->given, .from = p->begun, .made = done - .001,
                                .to = done, .parts = 1, .part = { { called - .02, called - .02, called - .02, fmin(end, p->begun) - .001, fmin(end, p->begun) } } };
        p->shown_made = two ? made : 0;
        p->shown_real = real = second;
        if (two) timed[count] = planned, shown[count++] = made;
        timed[count] = planned;
        shown[count++] = second;
        if (i == FROM) began = done;
        ended = done;
    }
    learnt += plan.learn > 0;
    return (Result){ (ALL - 1 - FROM) / (ended - began), gaps ? off / gaps * 1e3 : 0, (double)alone / (ALL - 1 - FROM), delay / (ALL - 1 - FROM) * 1e3, gaps ? early * 2.0 / gaps : 0, most * 1e3 };
}

// More than one made picture ahead of a real one (plan_many, plan_row), with textures of the bridge's own: a thread copies each to the window when it is drawn, in their order, and leaves out a made one that would hold up the next.
typedef struct {
    double rate, then, turn;    // how often the title's clock lets it call, and the other half of the time, `turn` s each
    double shake;               // each call is up to so much off
    double chip, nets;          // the title's own work on the graphics chip, and the networks behind it on the Neural Engine (0: the chip makes the pictures, in 2 ms)
    double limit;
    int bound;                  // it has no clock: it calls 8 ms after the last call came back
    int hitch, lost, none;      // every so many pictures it stops for 40 ms; every so many the made ones never come; every so many none could be made (fr_draw)
    double missed;              // so much of all pictures the screen shows one of its own later
    double shown;               // the player wants no more pictures a second than that, real and made (0: any)
    double first;               // the first of a row is made without the networks, so long behind the title's own work (0: it waits for them like the others)
    int any;                    // rows of one made picture too, where two pictures fill the screen
    double wild;                // the title's own work is up to so much of itself more or less (0: a twentieth)
    double heavy;               // so much more of it in every other second
    int engaged;                // every so many pictures the Neural Engine is still at the one before for two: they have no made one, and the plan does not hear of them
    int stuck;                  // every so many the window gives nothing to copy to for 60 ms
    double stop;                // for how long it stops with `hitch` (0: 40 ms)
    int amiss;                  // every so many pictures the plan is told for five of them that the title was held up for half a picture more than it was, so by itself it seems that much faster
    double each;                // so long the graphics chip is at each made picture of a row: a title that keeps it busy is slower by that with every one of them
    int spurt;                  // every so many pictures its clock holds one back for half a picture, and the next three each come a sixth of one sooner
    int ramp;                   // it goes from the one rate to the other little by little, and back
    double less;                // the plan is told a pace that is short of the title's by so much of it
    double behind, lasts, again;                // every `again` s, for `lasts` s, each picture is copied to the window up to `behind` s late
    double copy;                // and in that time the copy itself is over up to so much later, which nobody tells the plan: it looks as if the way to the screen were longer
} Title;
// real ones a second, and all; ms from the call to the screen, in the first third of the time and in the last; ms between two pictures at the most, and how uneven; made ones left out a second; how often their number changed
// how long after the call the first made one shows; how far what is seen on a made one is from where it belongs at that time, on average (nothing, where fewer than half were in a row); and how often the first one did
// without the networks
typedef struct { double rate, all, first, last, most, uneven, left; int changes; double soon, beside; int quick; double shift; int late; double jerk, leap, wide; } Row;       // and what the plan takes for the window's doing in the end, ms, and how many made ones were planned for a time at which they were not done
// `jerk`: from one picture to the next the world goes on by the title's clock and the screen by its own. How far these are apart, on average, ms; `leap`: the same from one real one to the next, at the most. `wide`: how many pictures a
// second stand for more than one and a half of the screen's.
static int blindfold;                   // the rule is told that every picture showed when it was to
static double unlike; static int split;    // how far the parts of plan_parts are from the whole at the most, and of how many pairs
static int nobody_holds;                // a title that fills the screen by itself runs ahead for as long as there are textures
// When no more than `keep` of the places taken so far are taken. They do not come free in the order they were taken in: one that was not needed does at once.
static double frees(const double *at, int n, int keep)
{
    enum { LAST = 32 };
    double of[LAST];
    int have = 0;
    for (int i = n > LAST ? n - LAST : 0; i < n; i++) {
        int k = have++;
        for (; k > 0 && of[k - 1] < at[i]; k--) of[k] = of[k - 1];
        of[k] = at[i];
    }
    return keep < have ? of[keep] : 0;
}
static double even(void) { seed = seed * 1664525u + 1013904223u; return (seed >> 8) / 8388608.0 - 1; }
static Row row(Title t, Screen s, int most, double seconds)
{
    enum { ALL = 6000, BEGINS = 4 };
    static FGPair way[ALL];
    static double pics[ALL * 4], free_at[ALL * 4];
    FGPlan plan = { .least = s.least, .fine = s.step, .limit = t.limit, .most = most, .own = 1, .any = t.any, .cap = t.shown > 0 ? 1 / t.shown : 0 };
    double tick = 1, returned = 1, chip = 1, began = 0, pace = 0, thread = 0, engine = 0, before = 0, real = 0, from = 0, to = 0, sum[2] = { 0 }, longest = 0, uneven = 0;
    int taken = 0, copied = 0, known = 0, told = 0, all = 0, reals = 0, n[2] = { 0 }, left = 0, changes = 0, had = 0, quicks = 0, firsts = 0, seen = 0;
    double soon = 0, beside = 0, world = 0, jerk = 0, leap = 0;
    int late = 0, jerks = 0, wide = 0;
    static char unknown[ALL];
    memset(unknown, 0, sizeof unknown);
    seed = 7;
    for (int i = 0; i < ALL && tick < 1 + seconds; i++) {
        const double rate = t.ramp ? t.rate + (t.then - t.rate) * fabs(fmod(tick / t.turn, 2) - 1) : t.then > 0 && fmod(tick, 2 * t.turn) > t.turn ? t.then : t.rate;
        tick += 1 / rate + (t.spurt && i % t.spurt < 4 ? (i % t.spurt ? -.5 / 3 : .5) / rate : 0) + (t.hitch && i % t.hitch == t.hitch - 1 ? t.stop > 0 ? t.stop : .040 : 0);
        const double called = fmax(returned + (t.bound ? .008 : .002), t.bound ? 0 : tick + t.shake * even()), ready = fmax(chip, called - .005) + t.chip * (1 + (t.wild > 0 ? t.wild : .05) * even()) + (fmod(tick, 2) > 1 ? t.heavy : 0);
        tick = fmax(tick, called - .1);
        for (; known < i && way[known].ready + .0005 < called; known++) if (!unknown[known]) plan_done(&plan, &way[known]);
        for (; told < i && way[told].shown_real + .0005 < called; told++) if (!unknown[told]) plan_shown(&plan, &way[told]);
        unknown[i] = t.engaged && i % t.engaged >= t.engaged - 2;
        const int many = unknown[i] ? 0 : plan_many(&plan, called), places = many > 1 ? 2 * (many + 1) + 2 : 6;
        if (called > BEGINS) changes += many != had;
        had = many;
        // The title is held as by fl_lets, and until there is something to draw to.
        returned = fmax(fmax(called, began + fmin(.7 * pace, .040)), frees(free_at, taken, places - many - 1));
        if (!unknown[i] && plan_bare(&plan) && !nobody_holds && copied > 1) returned = fmax(returned, fmax(frees(free_at, taken, 0), pics[copied - 2] - fmax(0, s.back)));
        FGPair *const p = &way[i];
        *p = (FGPair){ .many = many };
        const double given = returned + .0005, begun = fmax(ready, given);
        if (began > 0 && begun - began < .5) pace = pace > 0 ? pace + .2 * (begun - began - pace) : begun - began;
        began = begun;
        const double act = begun + .0005, done = t.nets > 0 ? fmax(act, engine) + t.nets * (1.05 + .15 * even()) + .0015 : begun + .002;
        engine = done;
        plan.sure = t.nets > 0 ? act + t.nets * 1.05 + .0025 : 0;
        p->early = t.nets > 0 && t.first > 0 ? act + t.first : 0;
        plan.sure_took = (plan.took > 0 ? plan.took : 1 / 30.0) * (1 - t.less);
        const int planned = !unknown[i] && plan_pair(&plan, p, called, returned - called + (t.amiss && i % t.amiss >= t.amiss - 5 ? .5 / t.rate : 0), !many, !i), row = p->row, made = !many ? 0 : !row ? 1 : t.none && i % t.none == t.none - 1 ? (p->n = 0) : p->n, lost = t.lost && i % t.lost == t.lost - 1;
        p->given = given;
        p->begun = begun;
        p->ready = done;
        if (called > BEGINS && row && p->n && p->at[p->quick ? p->n - 1 : 0] < done) late++;
        p->soon = p->quick ? act + t.first * (1.05 + .1 * even()) : 0;
        const double own = chip = t.nets > 0 ? fmax(act, p->soon) + .0003 : done + .0003;      // the chip is done with the title's own picture
        chip += t.each * (row ? p->n : made);
        const double was = world, now = world = t.bound ? called : tick;            // where the world is on this one
        if (p->quick && called > BEGINS) quicks++;
        const double named = t.nets > 0 ? fmin(done, planned ? plan_last(&plan, p->real) : 1e9) : given;
        double had_real = real, last = real, off = 0;
        int shown = 0;
        double gaps[4], between = 0;
        for (int k = 0; k <= made; k++) {
            const int is_made = k < made;
            const int quick = p->quick && !k;       // it goes to the window with an order of its own
            const double until = is_made && row ? plan_last(&plan, k + 1 < made ? p->at[k + 1] : p->real) : 1e9, drawn = fmax(fmax(thread, quick ? 0 : named), quick ? p->soon : is_made ? done : own);
            const double got = fmax(drawn, copied > 1 ? pics[copied - 2] - fmax(0, s.back) : 0) + (t.stuck && i % t.stuck == t.stuck - 1 && k == made ? .060 : 0) + (t.again > 0 && fmod(called, t.again) < t.lasts ? t.behind * (.6 + .4 * even()) : 0);
            thread = got + .0002;
            p->got[is_made ? k : PLAN_MOST] = got;
            free_at[taken++] = got + .0004;
            if (is_made && ((lost && !quick) || got > until)) { left++; continue; }
            const double ask = !planned ? (unknown[i] ? real + .85 / t.rate : 0) : plan_ask(p, !is_made ? p->real : row ? p->at[k] : p->made) + (s.later ? s.least : 0);
            const double held = t.again > 0 && t.copy > 0 && fmod(called, t.again) < t.lasts ? t.copy * (.6 + .4 * even()) : 0;
            double shows = at(fmax(fmax(got + .0004 + held + s.way, ask), before + s.least - 1e-5), s);
            if (t.missed > 0 && fabs(even()) < t.missed) shows += s.least;
            pics[copied++] = before = shows;
            if (is_made && called > BEGINS) {
                if (!k) { soon += shows - called; firsts++; }
                if (row && had_real) { beside += fabs(shows - (had_real + p->part[k] * (fmax(p->real, had_real + .001) - had_real))); seen++; }
            }
            if (!is_made) p->shown_real = real = shows; else { if (!p->shown_made) p->shown_made = shows; if (row) p->was[k] = shows; }
            const double part = !is_made ? 1 : row ? p->part[k] : .5, beyond = shows - last - (part - between) * (now - was);
            gaps[shown++] = shows - last;
            last = shows;
            between = part;
            if (called < BEGINS) continue;
            jerk += fabs(beyond);
            jerks++;
            wide += gaps[shown - 1] > 1.6 * s.least;
            longest = fmax(longest, gaps[shown - 1]);
            if (!from) from = shows; else all++;
            to = shows;
        }
        for (int k = made; k < many; k++) free_at[taken++] = given;
        const PlanParts of = plan_parts(p);
        if (of.known) unlike = fmax(unlike, fabs(of.guess + of.way + of.screen + of.slack + of.off - (p->was[0] - p->ready))), split++;
        if (blindfold && row) { p->shown_real = p->real; for (int k = 0; k < made; k++) p->was[k] = p->at[k]; }
        if (called < BEGINS) continue;
        for (int k = 0; k < shown; k++) off += fabs(gaps[k] - (real - had_real) / shown) / shown;
        uneven += off;
        leap = fmax(leap, fabs(real - had_real - (now - was)));
        reals++;
        const int third = (int)((called - BEGINS) * 3 / (seconds + 1 - BEGINS));
        if (third != 1) { sum[third > 1] += real - called; n[third > 1]++; }
    }
    learnt_row += plan.learn > 0 && fabs(s.real - s.step) < 1e-6 && !(other_to > other_from);            // the screen does what macOS says of it, all the time
    return (Row){ reals / (to - from), all / (to - from), sum[0] / n[0] * 1e3, sum[1] / n[1] * 1e3, longest * 1e3, uneven / reals * 1e3, left / (to - from), changes, soon / fmax(1, firsts) * 1e3, 2 * seen < firsts ? 0 : beside / fmax(1, seen) * 1e3, quicks, plan.shift * 1e3, late, jerk / jerks * 1e3, leap * 1e3, wide / (to - from) };
}

static int bad;
static void holds(int good, const char *what, const char *title, const char *screen, int most, Row r, Row one)
{
    if (good) return;
    printf("%s, %s, up to %d pictures: %s (%.1f a second for %.1f real ones, %.1f and %.1f ms behind the call, %.1f ms between two at the most, uneven by %.1f, %.1f left out a second, %d changes; with 2: %.1f, %.1f ms)\n",
           screen, title, most + 1, what, r.all, r.rate, r.first, r.last, r.most, r.uneven, r.left, r.changes, one.all, one.last);
    bad = 1;
}
static void rows(void)
{
    static const struct { const char *name; Title t; } of[] = {
        { "30 a second", { .rate = 30, .chip = .012, .limit = 1 / 30.0 } },
        { "30 a second, trembling", { .rate = 30, .shake = .002, .chip = .012, .limit = 1 / 30.0 } },
        { "30 a second, trembling, networks of 8 ms", { .rate = 30, .shake = .002, .chip = .012, .nets = .008, .limit = 1 / 30.0 } },
        { "30 a second, trembling, networks of 20 ms", { .rate = 30, .shake = .002, .chip = .012, .nets = .020, .limit = 1 / 30.0 } },
        { "29.97 a second, trembling", { .rate = 29.97, .shake = .002, .chip = .012, .limit = 1 / 30.0 } },         // a little beside the screen's own clock
        { "30.6 a second, trembling", { .rate = 30.6, .shake = .002, .chip = .012, .limit = 1 / 60.0 } },           // a little more than there is room for
        { "40 a second, trembling", { .rate = 40, .shake = .002, .chip = .012, .limit = 1 / 40.0 } },
        { "60 a second", { .rate = 60, .shake = .001, .chip = .008, .limit = 1 / 60.0 } },
        { "30 a second, stops now and then", { .rate = 30, .shake = .002, .chip = .012, .limit = 1 / 30.0, .hitch = 45 } },
        { "30 a second, the screen misses one of a hundred", { .rate = 30, .shake = .002, .chip = .012, .limit = 1 / 30.0, .missed = .01 } },
        { "30 a second, every fortieth time the made ones are lost", { .rate = 30, .shake = .002, .chip = .012, .nets = .008, .limit = 1 / 30.0, .lost = 40 } },
        { "30 a second, every fortieth time none can be made", { .rate = 30, .shake = .002, .chip = .012, .nets = .008, .limit = 1 / 30.0, .none = 40 } },
        { "it keeps the graphics chip busy", { .bound = 1, .rate = 30, .chip = .0305, .limit = 1 / 60.0 } } };
    const Screen fast[4] = { whole, window, steps, any };
    for (size_t k = 0; k < sizeof of / sizeof *of; k++) for (int s = 0; s < 4; s++) {
        const Title t = of[k].t;
        const Row one = row(t, fast[s], 1, 40);
        for (int most = 2; most <= PLAN_MOST; most++) {
            const Row r = row(t, fast[s], most, 40);
            const double least = fast[s].least, rate = t.bound ? one.rate : t.rate;
            int fits = 1;
            while (fits < most && (fits + 2) * least <= 1.06 / rate) fits++;
            const double odd = t.hitch || t.lost || t.none ? .93 : t.missed > 0 || rate > 1 / least / 4 ? .96 : .98;            // of all the pictures there is room for
            if (getenv("SHOW")) printf("%-42s %-50s %d: %5.1f of %5.1f, %5.1f %5.1f ms (with 2 %5.1f), %4.1f at the most, uneven %.1f (%.1f), %.1f left out, %d changes\n", fast[s].name, of[k].name, most + 1, r.all, r.rate, r.first, r.last, one.last, r.most, r.uneven, one.uneven, r.left, r.changes);
            holds(r.rate > one.rate * .995, "it holds the title up", of[k].name, fast[s].name, most, r, one);
            holds(r.all > fmin(1 / least, (fits + 1) * one.rate) * odd, "made pictures are missing", of[k].name, fast[s].name, most, r, one);
            holds(r.last < r.first + 5, "the real ones show later and later", of[k].name, fast[s].name, most, r, one);
            // What it has to cost: with one made picture the real one shows half of the title's time behind that, with three it is three quarters.
            holds(r.last < one.last + (fits / (fits + 1.0) - .5) * 1e3 / rate + 1100 * least + (t.missed > 0 ? 4 : 0), "the real ones show much later than they have to", of[k].name, fast[s].name, most, r, one);
            holds(r.changes <= 2, "it goes to and fro", of[k].name, fast[s].name, most, r, one);
            // Where they fill the screen every picture of it is a new one, but for one now and then.
            if (fits == most && most == 3 && !t.hitch && !t.lost && !t.none && s < 3) holds(r.most < (t.missed > 0 ? 4.1e3 : 3.1e3) * least && r.uneven < .4, "uneven", of[k].name, fast[s].name, most, r, one);
        }
    }
    // Where the first one does without the networks, all of them show sooner, by what the networks would have had to be ahead of it, and no more often late. And where these are quick enough nothing changes.
    for (int s = 0; s < 4; s++) for (int most = 2; most <= PLAN_MOST; most++) for (int nets = 0; nets < 3; nets++) {
        Title t = of[1].t;
        t.nets = (const double[3]){ .0025, .008, .020 }[nets];
        const Row waits = row(t, fast[s], most, 40);
        t.first = .0015;
        const Row r = row(t, fast[s], most, 40);
        const char *const name = (const char *const[3]){ "30 a second, networks of 2.5 ms", "30 a second, networks of 8 ms", "30 a second, networks of 20 ms" }[nets];
        if (getenv("SHOW")) printf("%-42s %-32s %d: %5.1f, first made %5.1f ms (%5.1f), real %5.1f (%5.1f), %4.1f at the most, uneven %.1f (%.1f), beside its time %.2f (%.2f), %.1f left out (%.1f), %d of them without\n", fast[s].name, name, most + 1, r.all, r.soon, waits.soon,
                                   r.last, waits.last, r.most, r.uneven, waits.uneven, r.beside, waits.beside, r.left, waits.left, r.quick);
        const double gap = 1e3 / 30 / (most + 1);
        if (nets) holds(r.quick > 800 && r.last < waits.last - fmin(.6 * gap, .6e3 * t.nets) + (s < 3 && nets == 1 ? 1100 * fast[s].step : 0), "it shows no sooner without the networks", name, fast[s].name, most, r, waits);
        holds(r.last < waits.last + .3 && r.soon < waits.soon + .3, "it shows later without the networks", name, fast[s].name, most, r, waits);
        holds(r.all > waits.all * .985 && r.left < waits.left + 1 && r.uneven < waits.uneven + .5, "more are late", name, fast[s].name, most, r, waits);
        holds(r.beside < .9 && waits.beside < .9, "what is seen is beside its time", name, fast[s].name, most, r, waits);
    }
    // One made picture where two fill the screen: a row of it as well, instead of everything at once.
    static const struct { const char *name; Title t; int on; } tight[] = {
        { "60 a second on 120", { .rate = 60, .shake = .001, .chip = .008, .limit = 1 / 60.0 }, 0 },
        { "60 a second on 120, networks of 8 ms", { .rate = 60, .shake = .001, .chip = .008, .nets = .008, .limit = 1 / 60.0 }, 0 },
        { "61 a second on 120", { .rate = 61, .shake = .001, .chip = .008, .limit = 1 / 120.0 }, 0 },
        { "50 a second on 120", { .rate = 50, .shake = .001, .chip = .010, .limit = 1 / 60.0 }, 0 },
        { "70 a second on 120", { .rate = 70, .shake = .001, .chip = .008, .limit = 1 / 120.0 }, 0 },
        { "30 a second on 60", { .rate = 30, .shake = .002, .chip = .012, .limit = 1 / 30.0 }, 1 },
        { "30 a second on 60, networks of 8 ms", { .rate = 30, .shake = .002, .chip = .012, .nets = .008, .limit = 1 / 30.0 }, 1 },
        { "30 a second on 60, networks of 20 ms", { .rate = 30, .shake = .002, .chip = .012, .nets = .020, .limit = 1 / 30.0 }, 1 },
        { "30.5 a second on 60", { .rate = 30.5, .shake = .002, .chip = .012, .limit = 1 / 60.0 }, 1 },
        { "31 a second on 60", { .rate = 31, .shake = .002, .chip = .012, .limit = 1 / 60.0 }, 1 },
        { "35 a second on 60, networks of 8 ms", { .rate = 35, .shake = .002, .chip = .012, .nets = .008, .limit = 1 / 60.0 }, 1 },
        { "42 a second on 60", { .rate = 42, .shake = .002, .chip = .012, .limit = 1 / 60.0 }, 1 },
        { "25 a second on 60", { .rate = 25, .shake = .002, .chip = .014, .limit = 1 / 30.0 }, 1 },
        { "it keeps the chip busy, 35 on 60", { .bound = 1, .rate = 35, .chip = .0265, .limit = 1 / 60.0 }, 1 },
        { "it keeps the chip busy, 60 on 120", { .bound = 1, .rate = 60, .chip = .0147, .limit = 1 / 60.0 }, 0 } };
    for (size_t k = 0; k < sizeof tight / sizeof *tight; k++) for (int s = 0; s < (tight[k].on ? 1 : 3); s++) {
        Title t = tight[k].t;
        const Screen on = tight[k].on ? sixty : fast[s];
        const Row was = row(t, on, 1, 40);
        t.any = 1;
        const Row r = row(t, on, 1, 40);
        if (getenv("SHOW")) printf("%-28s %-40s %5.1f of %5.1f (%5.1f of %5.1f), real %5.1f %5.1f (%5.1f %5.1f), first made %5.1f (%5.1f), %4.1f at the most (%4.1f), uneven %.1f (%.1f), beside its time %.2f, %.1f left out (%.1f) tight\n", on.name, tight[k].name, r.all, r.rate, was.all, was.rate,
                                   r.first, r.last, was.first, was.last, r.soon, was.soon, r.most, was.most, r.uneven, was.uneven, r.beside, r.left, was.left);
        // Where there is room for both as before nothing changes. Where the two fill the screen, or are a little more than it can show, they piled up; and where there is no room for both a player who
        // wants made pictures got none: that costs the player what one picture of the screen takes, about.
        const double pace = 1 / was.rate;
        holds(r.rate > was.rate * .99, "it holds the title up", tight[k].name, on.name, 1, r, was);
        holds(r.all > fmin(1 / on.least, 2 * r.rate) * .95, "made pictures are missing", tight[k].name, on.name, 1, r, was);
        holds(r.last < was.last + (pace < 1.98 * on.least ? 1.4e3 * on.least : .3), "the real ones show much later than they have to", tight[k].name, on.name, 1, r, was);
        holds(k > 2 || r.last < was.last - 5, "it gains nothing", tight[k].name, on.name, 1, r, was);
        holds(!strstr(tight[k].name, "30.5") || r.last < was.last - 60, "it gains nothing", tight[k].name, on.name, 1, r, was);
        holds(r.uneven < was.uneven + .4 && r.beside < 1.1, "uneven", tight[k].name, on.name, 1, r, was);
    }
    // A title as fast as the screen fills it by itself. It is held as by the window then: `as_before` is from the call to the screen where the window keeps back its three pictures (run(), REAL_ONLY). And it is no slower for that.
    static const struct { Screen on; double as_before; } full[] = { { sixty, 48 }, { sixty_window, 81 }, { mini, 64.2 } };
    for (size_t s = 0; s < sizeof full / sizeof *full; s++) for (int k = 0; k < 16; k++) {
        const Title t = { .rate = (const double[]){ 60, 60.5, 62, 75 }[k & 3], .shake = k & 4 ? .002 : .0005, .chip = .012, .nets = k & 8 ? .008 : 0, .any = 1 };
        const Row r = row(t, full[s].on, 1, 40);
        nobody_holds = 1;
        const Row runs = row(t, full[s].on, 1, 40);
        nobody_holds = 0;
        char title[60];
        snprintf(title, sizeof title, "%.1f a second, trembling by %.1f ms%s", t.rate, t.shake * 1e3, t.nets > 0 ? ", networks" : "");
        if (getenv("SHOW")) printf("%-28s %-50s %5.1f of %5.1f, real %5.1f %5.1f, not held %5.1f %5.1f full by itself\n", full[s].on.name, title, r.all, r.rate, r.first, r.last, runs.first, runs.last);
        holds(r.last < full[s].as_before + 1 && r.first < full[s].as_before + 2, "it runs ahead of the screen", title, full[s].on.name, 1, r, runs);
        holds(r.rate > runs.rate * .998, "it holds the title up", title, full[s].on.name, 1, r, runs);
        holds(t.rate < 60.2 || runs.last > r.last + 45, "the stand-in does not see what it is about", title, full[s].on.name, 1, r, runs);
    }
    // And no title may run away from it, however fast it is, much it trembles and long the networks take: one of 30.5 in a window of 60 Hz trembled just so that the plan gave up for ten seconds, again and again,
    // while two for each of its own queued up, until the real ones showed 197 ms behind the call.
    for (int s = 0; s < 6; s++) for (int k = 0; k < 14 * 4 * 3; k++) {
        static const double rates[] = { 54, 56, 57, 58, 59, 60, 60.5, 61, 62, 63, 64, 65, 67, 70 }, shakes[] = { 0, .001, .002, .003 }, nets[] = { 0, .005, .008 };
        const Screen on = (const Screen[]){ whole, window, steps, any, sixty, sixty_window }[s];
        const Title t = { .rate = rates[k % 14] * (s > 3 ? .5 : s == 3 ? 1.2 : 1), .shake = shakes[k / 14 % 4], .chip = s > 3 ? .012 : .0066, .nets = nets[k / 56], .any = 1 };
        const Row r = row(t, on, 1, 30);
        char title[90];
        snprintf(title, sizeof title, "%.2f a second, trembling by %.0f ms, networks of %.0f ms", t.rate, t.shake * 1e3, t.nets * 1e3);
        holds(r.last < (t.chip + 1.2 * t.nets + on.way + (on.later + 2.2) * on.least) * 1e3, "it runs away", title, on.name, 1, r, r);
        holds(r.all > fmin(1 / on.least, 2 * t.rate) * (s == 3 ? .8 : .92), "made pictures are missing", title, on.name, 1, r, r);
    }
    // A screen without steps has as little to spare where they fill it: one of 144 with 36 a second, four each, and with 48, three each.
    double filled = 0, behind_two = 0;
    for (int e = 0; e < 4; e++) for (int i = 0; i < 5; i++) {
        const Title t = { .rate = e & 1 ? 48 : 36, .shake = .002 + i * 1e-6, .chip = .010, .nets = e & 2 ? .008 : 0, .limit = 1 / 60.0 };
        const Row r = row(t, any, 3, 40);
        filled += r.all * any.least / 20;
        behind_two += (r.last - row(t, any, 1, 40).last) / 20;
    }
    if (getenv("SHOW") || filled < .9 || behind_two > 12) printf("%s, 36 and 48 a second: %.0f %% of its pictures are new ones, and the real ones show %.1f ms later than with two\n", any.name, filled * 100, behind_two);
    bad |= filled < .9 || behind_two > 12;
    // A screen that misses two of its pictures in a hundred does so twice within ten pairs every few seconds. That says nothing of the way to it, and must not make the player wait more and more:
    // two minutes of it, against as many without a miss.
    double later = 0, latest = 0;
    int titles = 0, changed = 0;
    for (int s = 0; s < 4; s++) for (int most = 2; most <= PLAN_MOST; most++) for (int i = 0; i < 5; i++) {
        Title t = { .rate = 30, .shake = .002 + i * 1e-6, .chip = .012, .limit = 1 / 30.0, .missed = .02 };
        const Row missing = row(t, fast[s], most, 150);
        const double misses = missing.last;
        changed += most == PLAN_MOST ? missing.changes : 0;
        t.missed = 0;
        const double none = row(t, fast[s], most, 150).last;
        later += misses - none;
        latest = fmax(latest, misses - none);
        titles++;
    }
    if (getenv("SHOW")) printf("two of a hundred pictures missed: the real ones show %.1f ms later after two minutes, %.1f at the most\n", later / titles, latest);
    // Nor is it a reason to make fewer: 20 times two minutes and a half.
    if (getenv("SHOW")) printf("two of a hundred pictures missed: %d changes of their number in %.0f minutes\n", changed, titles / 2 * 2.5);
    if (changed > 20) printf("two of a hundred pictures missed: %d changes of their number in %.0f minutes\n", changed, titles / 2 * 2.5), bad = 1;
    if (later / titles > 2.5) printf("two of a hundred pictures missed: the real ones show %.1f ms later after two minutes, %.1f at the most\n", later / titles, latest), bad = 1;
    // Every picture the screen misses stays missing where they fill it, unless a made one is left out for it.
    blindfold = 1;
    const Row stuck = row(of[9].t, steps, 3, 40);
    blindfold = 0;
    const Row freed = row(of[9].t, steps, 3, 40);
    holds(stuck.last > freed.last + 8, "the stand-in does not see what a missed picture does to a full screen", of[9].name, steps.name, 3, stuck, freed);
    // A screen of 60 has room for two pictures at 30 a second and for three at 20. One that is slower than macOS says is found out, and then it is as with two.
    const Row narrow = row(of[1].t, sixty, 3, 40), two = row(of[1].t, sixty, 1, 40), slower = row(of[1].t, saving, 3, 40);
    holds(narrow.all > 59 && narrow.last < two.last + .1 && !narrow.changes, "not as with two", of[1].name, sixty.name, 3, narrow, two);
    holds(slower.all > 59 && slower.last < two.last + 25, "it does not find out", of[1].name, saving.name, 3, slower, two);
    const Title twenty = { .rate = 20, .shake = .002, .chip = .012, .limit = 1 / 30.0 };
    const Row three = row(twenty, sixty, 3, 40);
    holds(three.all > 59 && three.uneven < .4, "no third one", "20 a second", sixty.name, 3, three, two);
    // A screen that does other than macOS says: it is seen by when the pictures show, and then there are as many as on one that is what macOS says. "At any time, up to 150 Hz" it says of the first four.
    static const struct { double steps; double all[4]; } does[] = { { 1 / 150.0, { 48, 75, 105, 122 } }, { 1 / 144.0, { 47, 78, 108, 124 } }, { 1 / 120.0, { 47, 74, 107, 114 } }, { 1 / 100.0, { 47, 74, 94, 94 } }, { 1 / 60.0, { 47, 57, 55, 58 } } };
    for (int k = 0; k < 6; k++) for (int r = 0; r < 4; r++) {
        const double rate = (const double[4]){ 12.8, 20, 28, 35 }[r];
        const Title t = { .rate = rate, .shake = .004, .chip = .030, .nets = .010, .any = 1, .wild = .15 };
        const Screen says = { "said to be variable, 48 to 150 Hz, in fixed steps", 0, 1 / 150.0, k < 5 ? does[k].steps : 0, .0114, -.0004, 0 }, on = k < 5 ? says : saving;
        const Row one = row(t, on, 1, 60), r3 = row(t, on, 3, 60);
        char name[48];
        snprintf(name, sizeof name, "%.1f a second, steps of %.2f ms", rate, on.real * 1e3);
        if (getenv("SHOW")) printf("%-50s %-34s %5.1f of %4.1f, %4.1f at the most, uneven %.1f, %d changes\n", on.name, name, r3.all, r3.rate, r3.most, r3.uneven, r3.changes);
        holds(r3.all > does[k < 5 ? k : 4].all[r] && r3.changes < 5, "it does not find out what the screen does", name, on.name, 3, r3, one);
        holds(one.all > 1.99 * fmin(one.rate, .5 / fmax(on.real, 1 / 150.0)) - .5, "one made picture is missing", name, on.name, 1, one, one);
    }
    // And it is known when that is over: a MacBook that saves power for a third of the time. In the end it is as if it had not.
    for (int most = 1; most <= 3; most += 2) for (int r = 0; r < 4; r++) {
        const double rate = (const double[4]){ 12.8, 20, 28, 35 }[r];
        const Title t = { .rate = rate, .shake = .004, .chip = .020, .nets = .010, .any = 1, .wild = .15 };
        const Row never = row(t, whole, most, 60);
        other_from = 21; other_to = 41; other_steps = 1 / 60.0;
        const Row was = row(t, whole, most, 60);
        other_from = other_to = 0;
        char name[48];
        snprintf(name, sizeof name, "%.1f a second, saves power in between", rate);
        if (getenv("SHOW")) printf("%-26s %-40s up to %d: %5.1f of %4.1f (never: %5.1f), %5.1f ms in the end (%5.1f), %d changes\n", whole.name, name, most + 1, was.all, was.rate, never.all, was.last, never.last, was.changes);
        // For 20 of 56 seconds there are no more than 60, and for up to 5 it learns.
        holds(was.all > (never.all * 36 + fmin(never.all, 59) * 20) / 56 * .9, "it does not find back", name, whole.name, most, was, never);
        // With three of them at 12.8 all of it fits a screen of 60 as well, so nothing had to be learned, and the way to the screen is still taken to be as long as it was there. That wears off.
        holds(was.last < never.last + (most > 1 && !r ? 25 : 6), "the real ones show later in the end", name, whole.name, most, was, never);
    }
    // 30 a second with one made picture each fill a screen of 60. Where that has no steps, what is late stays late until one is left out. Ten seconds of showing all at once, as elsewhere, are the worst then: the copies to the
    // window were late now and then in the log of a player, and the time from done to the screen went from 10 ms to 60 and back.
    const Title thirty_full = { .rate = 30, .shake = .002, .chip = .018, .nets = .008, .limit = 1 / 30.0, .any = 1, .wild = .15, .shown = 60, .behind = .045, .lasts = .8, .again = 7 };
    const Row copies_late = row(thirty_full, variable, 1, 90);
    Title copies_calm = thirty_full;
    copies_calm.again = 0;
    const Row none_late = row(copies_calm, variable, 1, 90);
    if (getenv("SHOW")) printf("%s, 30 a second, copies late now and then: %.1f of %.1f, %.1f ms from the call to the screen (never late: %.1f)\n", variable.name, copies_late.all, copies_late.rate, copies_late.last, none_late.last);
    holds(copies_late.last < none_late.last + 25 && copies_late.all > 52, "what is late stays late", "30 a second, copies late now and then", variable.name, 1, copies_late, none_late);
    // The player's own limit of what is shown (WINMAC_FRAME_HZ_SHOWN) holds for them as well.
    Title few = of[1].t;
    few.shown = 60;
    const Row sixty_only = row(few, steps, 3, 40), plain = row(of[1].t, steps, 1, 40);
    few.shown = 90;
    const Row ninety = row(few, steps, 3, 40);
    holds(sixty_only.all < 60.5 && sixty_only.all > 59 && sixty_only.last < plain.last + .1, "more than the player wants", "30 a second, 60 shown", steps.name, 3, sixty_only, plain);
    holds(ninety.all < 90.5 && ninety.all > 88, "not what the player wants", "30 a second, 90 shown", steps.name, 3, ninety, plain);
    // A scene of 28 to 32 a second, a second each: there is about room for four. It stays with what it has. One that goes from 30 to 60 every two seconds changes with it, and is not held up.
    const Title about = { .rate = 28, .then = 32, .turn = 1, .shake = .002, .chip = .012, .limit = 1 / 60.0 }, turns = { .rate = 30, .then = 60, .turn = 2, .shake = .002, .chip = .010, .limit = 1 / 60.0 };
    const Row stays = row(about, steps, 3, 40), goes = row(turns, steps, 3, 40), alone = row(turns, steps, 1, 40);
    holds(stays.changes <= 6, "it goes to and fro", "28 to 32 a second", steps.name, 3, stays, two);
    holds(goes.rate > alone.rate * .99 && goes.last < alone.last + 9, "it does not follow", "30 and 60 a second", steps.name, 3, goes, alone);
    // One of 30 and of 45, a second and a half each, has room for four and for two. It must not change with every turn: 56 times in 36 seconds, before it waited at all.
    const Title streets = { .rate = 30, .then = 45, .turn = 1.5, .shake = .002, .chip = .010, .limit = 1 / 60.0 };
    for (int s = 0; s < 4; s++) {
        const Row often = row(streets, fast[s], 3, 40), calm = row(streets, fast[s], 1, 40);
        holds(often.changes <= 12, "it goes to and fro", "30 and 45 a second", fast[s].name, 3, often, calm);
    }
    // Behind a stop it is held up for longer than the plan knows a reason for, and by itself it seems to take next to nothing then. That was no reason for fewer: it was one made picture for seconds, each time for longer,
    // and 57 pictures a second for 29 real ones where the screen has room for four of each.
    for (int s = 0; s < 4; s++) for (int e = 0; e < 2; e++) {
        const Title t = { .rate = s < 3 ? 30 : 36, .shake = e ? .002 : .001, .chip = .012, .limit = 1 / 60.0, .hitch = 60, .stop = .120 };
        const Row r = row(t, fast[s], 3, 40), with_two = row(t, fast[s], 1, 40);
        if (getenv("SHOW")) printf("%-42s %.0f a second, stops for 120 ms at times: %5.1f of %5.1f, real %5.1f (%5.1f), %d changes\n", fast[s].name, t.rate, r.all, r.rate, r.last, with_two.last, r.changes);
        holds(!r.changes && r.all > 105, "a stop costs it the made pictures", "stops for 120 ms at times", fast[s].name, 3, r, with_two);
    }
    // The same without a stop, as the log of a drive has it: the pictures come as they did, and the title's own clock says for a moment that it takes much less. How the title is held does not matter here.
    // Twice is no more than anywhere here: in a window the plan may still try whether the title is faster without any (plan_two).
    for (int s = 0; s < 4; s++) for (int e = 0; e < 6; e++) {
        const Title t = { .rate = (s < 3 ? 30 : 36) + e / 2 * 1.5, .shake = e % 2 ? .002 : .0005, .chip = .012, .limit = 1 / 60.0, .amiss = 150 };
        const Row r = row(t, fast[s], 3, 40), one = row(t, fast[s], 1, 40);
        if (getenv("SHOW")) printf("%-42s %.1f a second, its clock is amiss at times: %5.1f of %5.1f, real %5.1f (%5.1f), %d changes\n", fast[s].name, t.rate, r.all, r.rate, r.last, one.last, r.changes);
        holds(r.changes <= 2 && r.all > 2.9 * r.rate, "a clock that is amiss for a moment costs it the made pictures", "its clock is amiss at times", fast[s].name, 3, r, one);
    }
    // In a window the pictures go by whole ones of the screen, though macOS names half ones. Around these rates a row fills the screen at times and at times does not, and there it once stood half of one off.
    static const double about_full[] = { 25, 25.25, 25.5, 25.75, 33.5, 33.75 };
    for (size_t i = 0; i < sizeof about_full / sizeof *about_full; i++) for (int e = 0; e < 4; e++) {
        const Title t = { .rate = about_full[i], .shake = e & 1 ? .002 : .001, .chip = .014, .nets = e & 2 ? .007 : 0, .limit = 1 / 60.0 };
        const Row r = row(t, window, 3, 40), with_two = row(t, window, 1, 40);
        char title[80];
        snprintf(title, sizeof title, "%.2f a second", about_full[i]);
        holds(r.changes <= 1 && r.all > 97, "it takes its pictures for late ones", title, window.name, 3, r, with_two);
    }
    // Where a row fills a screen with steps it need not have the same number each time: 31 to 34 real ones a second on one of 120 have three and two made ones in turn, 41 to 43 two and one, and a screen of 60 has it at half of
    // that. Every picture of the screen is a new one then, in its time. With as many each time it was 93 to 102 a second at the first and 82 to 86 at the second, and a title that went there came back only after seconds.
    static const struct { double rate; int most, on; } fills[] = { { 30.75, 3, 0 }, { 31, 3, 0 }, { 31.5, 3, 0 }, { 32, 3, 0 }, { 33, 3, 0 }, { 34, 3, 0 }, { 36, 3, 0 }, { 41.5, 3, 0 }, { 43, 3, 0 }, { 41.5, 2, 0 }, { 42, 2, 0 }, { 43, 2, 0 },
                                                                   { 15.5, 3, 1 }, { 16.5, 3, 1 }, { 20.75, 2, 1 }, { 21.25, 2, 1 } };
    for (size_t k = 0; k < sizeof fills / sizeof *fills; k++) for (int s = 0; s < (fills[k].on ? 1 : 3); s++) for (int e = 0; e < 6; e++) {
        const Screen on = fills[k].on ? sixty : fast[s];
        Title t = { .rate = fills[k].rate, .shake = e & 1 ? .002 : .0005, .chip = .012, .nets = e > 1 ? .008 : 0, .first = e > 3 ? .0015 : 0, .limit = 1 / 60.0 };      // with networks the first one waits for them, or goes ahead (WINMAC_FG_QUICK=1)
        const Row r = row(t, on, fills[k].most, 40), as_two = row(t, on, 1, 40);
        t.rate = 1 / on.least / ceil(1 / t.rate / on.least);            // the next slower title, which has as many each time
        const Row full = row(t, on, fills[k].most, 40);
        char title[60];
        snprintf(title, sizeof title, "%.2f a second, trembling by %.1f ms%s", fills[k].rate, t.shake * 1e3, t.first > 0 ? ", the first ahead of the networks" : t.nets > 0 ? ", networks" : "");
        if (getenv("SHOW")) printf("%-28s %-50s %d: %5.1f of %5.1f (%5.1f at %.0f), real %5.1f (%5.1f; with 2 %5.1f), jerk %.2f, leap %4.1f, %.2f wide a second, %d changes fills\n", on.name, title, fills[k].most + 1, r.all, r.rate, full.all, t.rate, r.last, full.last, as_two.last,
                                   r.jerk, r.leap, r.wide, r.changes);
        holds(r.rate > as_two.rate * .995, "it holds the title up", title, on.name, fills[k].most, r, full);
        holds(r.all > .975 / on.least && r.wide < 2, "the screen is not full", title, on.name, fills[k].most, r, full);
        // How the title's clock stands to the screen's is by chance there, and here it changes all the time: that is half a picture of the screen's.
        holds(r.last < full.last + 500 * on.least, "the real ones show later than where there are as many each time", title, on.name, fills[k].most, r, full);
        holds(r.changes <= 1 && r.jerk < 170 * on.least, "it is seen", title, on.name, fills[k].most, r, full);
    }
    // What lies about there and changes, little by little or with a few pictures one right behind the other, stays full.
    static const struct { const char *name; Title t; double all; } about_there[] = {
        { "28 to 34 a second and back every three seconds", { .rate = 28, .then = 34, .turn = 3, .ramp = 1 }, 117 },
        { "24 to 40 a second and back every four seconds", { .rate = 24, .then = 40, .turn = 4, .ramp = 1 }, 112 },          // there is not always room for less than five
        { "31.5 a second, one late and three to make up for it", { .rate = 31.5, .spurt = 40 }, 116 },
        { "33 a second, the same more often", { .rate = 33, .spurt = 20 }, 114 },
        { "31.5 a second, stops for 90 ms at times", { .rate = 31.5, .hitch = 60, .stop = .090 }, 110 } };
    for (size_t k = 0; k < sizeof about_there / sizeof *about_there; k++) for (int s = 0; s < 3; s++) for (int e = 0; e < 2; e++) {
        Title t = about_there[k].t;
        t.shake = e ? .002 : .0005;
        t.chip = .012;
        t.limit = 1 / 60.0;
        const Row r = row(t, fast[s], 3, 40), as_two = row(t, fast[s], 1, 40);
        if (getenv("SHOW")) printf("%-28s %-52s: %5.1f of %5.1f, real %5.1f (%5.1f), jerk %.2f, %.2f wide a second, %d changes about\n", fast[s].name, about_there[k].name, r.all, r.rate, r.last, as_two.last, r.jerk, r.wide, r.changes);
        holds(r.all > about_there[k].all && r.rate > as_two.rate * .995, "the screen is not full", about_there[k].name, fast[s].name, 3, r, as_two);
        holds(!r.changes, "it goes to and fro", about_there[k].name, fast[s].name, 3, r, as_two);
    }
    // A title that keeps the graphics chip busy takes 1.2 ms longer for each made picture (measured at 2560x1440): 31.0 ms a picture with one of them, 33.6 with three. So there was room for three only for as long as there were three.
    // Now their number goes with the room there is. It may not swing between the two, and it may not cost more than those pictures do.
    for (int k = 0; k < 10; k++) for (int s = 0; s < 3; s++) {
        static const double works[] = { .0270, .0278, .0285, .0292, .0300, .0190, .0200, .0210, .0220, .0230 };
        const Title t = { .bound = 1, .rate = k < 5 ? 30 : 45, .chip = works[k], .each = .0012, .nets = .006, .limit = 1 / 60.0, .heavy = s == 2 ? .003 : 0 };
        const Row r = row(t, fast[s], 3, 60), as_two = row(t, fast[s], 1, 60);
        char title[80];
        snprintf(title, sizeof title, "it keeps the chip busy for %.1f ms%s, and 1.2 with each made one", t.chip * 1e3, t.heavy > 0 ? " and 3 more" : "");
        if (getenv("SHOW")) printf("%-28s %-76s: %5.1f of %5.2f (%5.1f of %5.2f), real %5.1f (%5.1f), jerk %.2f (%.2f), leap %4.1f, %.2f wide a second, %d changes costs\n", fast[s].name, title, r.all, r.rate, as_two.all, as_two.rate, r.last, as_two.last, r.jerk, as_two.jerk, r.leap, r.wide, r.changes);
        holds(r.changes <= 1, "it goes to and fro", title, fast[s].name, 3, r, as_two);
        holds(k > 4 || r.all > fmin(1 / fast[s].least, 4 * r.rate) * .97, "the screen is not full", title, fast[s].name, 3, r, as_two);
        holds(1 / r.rate < 1 / as_two.rate + 2.1 * t.each, "it costs more than the pictures do", title, fast[s].name, 3, r, as_two);
        holds(r.jerk < fmax(1.5, as_two.jerk + .1), "it is seen", title, fast[s].name, 3, r, as_two);
    }
    // A pace told too short must not cost the made pictures either: each ms of it is one that the first is late by.
    for (int s = 0; s < 3; s++) for (int ahead = 0; ahead < 2; ahead++) {
        const Title t = { .rate = 30, .shake = .002, .chip = .012, .nets = .006, .first = ahead ? .001 : 0, .limit = 1 / 60.0, .less = .1 };
        const Row r = row(t, fast[s], 3, 40), as_two = row(t, fast[s], 1, 40);
        if (getenv("SHOW")) printf("%-28s 30 a second, taken for 33: %5.1f of %5.1f, real %5.1f (%5.1f) short\n", fast[s].name, r.all, r.rate, r.last, as_two.last);
        holds(r.all > 115, "made pictures are missing", "30 a second, taken for 33", fast[s].name, 3, r, as_two);
    }
    // Where the Neural Engine is still at the one before for two pictures of forty, those have none of their own, and the plan does not hear of them. Where the window gives nothing to copy to for 60 ms, as many wait behind
    // that. And where the title's work takes 5 ms more for a second the next ones are late as well. The next made picture was planned for a time at which it was not done then, one after the other up to 55 times in 36
    // seconds (which cost the title the Neural Engine), and what stood ahead of it on a full screen was taken for the window's doing: all showed 25 ms later than they could for the rest of the session.
    static const char *const between[3] = { "the Neural Engine is busy at times", "the window is stuck at times", "the title's work changes" };
    for (int s = 0; s < 2; s++) for (int most = 1; most <= 3; most += 2) for (int what = 0; what < 3; what++) for (int ahead = 0; ahead < 2; ahead++) {
        const Screen on = s ? steps : whole;
        const Title calm = { .rate = most > 1 ? 30 : 60, .shake = .002, .chip = most > 1 ? .022 : .0066, .nets = .006, .any = 1, .first = ahead ? .001 : 0 };
        Title t = calm;
        if (what == 0) t.engaged = 40; else if (what == 1) t.stuck = 200; else t.heavy = .005;
        const Row r = row(t, on, most, 40), as_ever = row(calm, on, most, 40);
        if (getenv("SHOW")) printf("%s, up to %d pictures, %s: %d planned for too soon, the window's doing %.1f ms, uneven by %.2f, %.1f ms behind the call (as ever %.1f)\n", on.name, most + 1, between[what], r.late, r.shift, r.uneven, r.last, as_ever.last);
        holds(r.late <= as_ever.late, "made pictures are planned for a time at which they are not done", between[what], on.name, most, r, as_ever);
        holds(r.shift < 1, "what waits ahead is taken for the window's doing", between[what], on.name, most, r, as_ever);
        holds(r.uneven < .25 && r.last < as_ever.last + 13, "it does not find back", between[what], on.name, most, r, as_ever);
    }
}
// 25 a second on a screen of 40 to 60 (issue 141). Every 15 s the copies to the window are late for 0.3 s, after the window gave something to copy to. The way is taken to be that long then, and every picture waits for it
// long after they are in time again. The plan is not given up here: the ten seconds without one, which the game had with it, do not come in this stand-in.
static void copies_late(void)
{
    static const double copies[] = { .025, .035, .045 }, chips[] = { .020, .034 };
    for (int c = 0; c < 2; c++) for (int k = 0; k < 3; k++) {
        const Title calm = { .rate = 25, .shake = .002, .chip = chips[c], .limit = 1 / 25.0, .any = 1 };
        Title t = calm;
        t.copy = copies[k];
        t.lasts = .3;
        t.again = 15;
        const Row as_ever = row(calm, variable, 1, 60), r = row(t, variable, 1, 60);
        char title[80];
        snprintf(title, sizeof title, "25 a second, %.0f ms of work, copies up to %.0f ms late at times", t.chip * 1e3, t.copy * 1e3);
        if (getenv("SHOW")) printf("%-28s %s: real %.1f and %.1f ms behind the call, uneven %.2f, %.0f at the most, %.2f left out (never late %.1f, %.2f)\n", variable.name, title, r.first, r.last, r.uneven, r.most, r.left, as_ever.last, as_ever.uneven);
        holds(r.last < as_ever.last + 13, "the real ones stay late after the copies are in time again", title, variable.name, 1, r, as_ever);
    }
}
// Where the time from done to the screen comes from (plan_parts). Worked out by hand: done at 100 ms, the plan guessed 103 and took the way for 7, so 110 at the soonest. The real one ahead kept the screen until 115,
// it was planned for 121 and showed at 125.
static void parts(void)
{
    const FGPair p = { .row = 1, .n = 1, .ready = .100, .soonest = .110, .way = .007, .room = .115, .at = { .121 }, .was = { .125 } };
    const PlanParts of = plan_parts(&p);
    if (fabs(of.guess - .003) + fabs(of.way - .007) + fabs(of.screen - .005) + fabs(of.slack - .006) + fabs(of.off - .004) > 1e-9) {
        printf("the time from done to the screen in parts: %.1f, %.1f, %.1f, %.1f, %.1f ms, and not 3, 7, 5, 6, 4\n", of.guess * 1e3, of.way * 1e3, of.screen * 1e3, of.slack * 1e3, of.off * 1e3);
        bad = 1;
    }
    if (!of.known || plan_parts(&(FGPair){ .row = 1 }).known) { printf("parts of a pair without a made picture, or none of one with it\n"); bad = 1; }
}
static void check(int good, const char *what, const char *screen, double rate, Result r, Result other)
{
    if (good) return;
    printf("%s, %.0f a second: %s (%.1f a second, %.2f ms off, %.0f %% alone; compared with %.1f, %.2f ms)\n", screen, rate, what, r.rate, r.off, r.alone * 100, other.rate, other.off);
    bad = 1;
}

int main(void)
{
    static const double rates[] = { 10, 12, 15, 17, 20, 24, 27, 30, 40, 50, 60 };
    enum { SCREENS = 6 };
    const Screen screens[SCREENS] = { whole, window, sixty, sixty_window, saving, any };
    double later[SCREENS] = { 0 };
    int seen[SCREENS] = { 0 };
    for (int s = 0; s < SCREENS; s++) for (int i = 0; i < 11; i++) for (int capped = 0; capped < 2; capped++) {
        const double took = 1 / rates[i], limit = !capped ? 0 : rates[i] > 40 ? 1 / 60.0 : rates[i] > 30 ? 1 / 40.0 : 1 / 30.0;
        const Result alone = run(took, took, limit, screens[s], REAL_ONLY, 0, 0), once = run(took, took, limit, screens[s], AT_ONCE, 0, 0), r = run(took, took, limit, screens[s], PLANNED, 0, 0);
        const double least = fmax(screens[s].least, screens[s].real);
        const int room = 2 * least <= took * 1.005;          // the screen can show two for each
        check(r.rate > alone.rate * .98, "it holds the title up", screens[s].name, rates[i], r, alone);
        // Where macOS promises more than the screen does, some may be missing.
        check(room ? r.alone < (least > screens[s].least * 1.5 ? .35 : .04) : r.alone > .9, room ? "made pictures are missing" : "made pictures without room for them", screens[s].name, rates[i], r, alone);
        if (!room) continue;
        check(r.off < once.off + .7, "less even than at once", screens[s].name, rates[i], r, once);
        later[s] += r.delay - alone.delay - took * 5e2;         // half of the time between two real ones is what a picture between them costs
        seen[s]++;
    }
    for (int s = 0; s < SCREENS; s++) if (later[s] / seen[s] > fmax(screens[s].least, screens[s].real) * 7e2) {
        printf("%s: the pictures show %.1f ms later than they need to\n", screens[s].name, later[s] / seen[s]);
        bad = 1;
    }
    // Faster than the screen has room for: also one of 120.
    const Result fast = run(1 / 80.0, 1 / 80.0, 0, whole, PLANNED, 0, 0);
    check(fast.rate > 78 && fast.alone > .9, "it holds the title up", whole.name, 80, fast, fast);

    // In steps of 4.2 ms the gaps are even at any rate a title may have. At once they were not.
    for (int i = 0; i < 8; i++) {
        const double took = 1 / rates[i];
        const Result r = run(took, took, 1 / 30.0, whole, PLANNED, 0, 0), once = run(took, took, 1 / 30.0, whole, AT_ONCE, 0, 0);
        check(r.off < 2.6, "uneven", whole.name, rates[i], r, once);
        // A picture the screen misses now and then upsets nothing.
        const Result m = run(took, took, 1 / 30.0, whole, PLANNED, 0, 80);
        check(m.off < 3.2 && m.alone < .02 && m.rate > r.rate * .985, "a missed picture upsets it", whole.name, rates[i], m, r);
    }
    // From 34 to 17 pictures a second and back.
    const Result jump = run(1 / 34.0, 1 / 17.0, 1 / 60.0, whole, PLANNED, 0, 0), free = run(1 / 34.0, 1 / 17.0, 1 / 60.0, whole, REAL_ONLY, 0, 0);
    check(jump.rate > free.rate * .97 && jump.off < 4 && jump.alone < .02, "it does not follow", whole.name, 34, jump, free);

    // While the screen is slow the made ones are left out. Without that the title is held up; and afterwards they are back.
    for (int i = 5; i < 11; i++) {
        const double took = 1 / rates[i], limit = rates[i] > 40 ? 1 / 60.0 : rates[i] > 30 ? 1 / 40.0 : 1 / 30.0;
        const Result r = run(took, took, limit, whole, PLANNED, 8, 0), once = run(took, took, limit, whole, AT_ONCE, 8, 0), alone = run(took, took, limit, whole, REAL_ONLY, 8, 0);
        check(r.rate > alone.rate * .95 && (rates[i] < 30 || r.rate > once.rate * 1.02), "it holds the title up while the screen is slow", whole.name, rates[i], r, once);
        check(r.alone < .4, "the made pictures do not come back", whole.name, rates[i], r, once);
    }
    // With the graphics chip at its limit the title's calls say little, and the chip's own pace is gone by: even there too, and not a picture a second is lost.
    // Half of that is gone where the rule does not hear of it.
    for (int i = 2; i < 7; i++) {
        const double took = 1 / rates[i];
        busy = .0085;
        const Result r = run(took, took, 1 / 30.0, whole, PLANNED, 0, 0), once = run(took, took, 1 / 30.0, whole, AT_ONCE, 0, 0), w = run(took, took, 1 / 30.0, window, PLANNED, 0, 0),
                     single = run(took, took, 1 / 30.0, window, AT_ONCE, 0, 0), alone = run(took, took, 1 / 30.0, window, REAL_ONLY, 0, 0);
        deaf = 1;
        const Result before = run(took, took, 1 / 30.0, whole, PLANNED, 0, 0);
        deaf = 0;
        busy = 0;
        check(r.rate > once.rate * .995 && r.alone == 0, "it holds up a title that keeps the graphics chip busy", whole.name, rates[i], r, once);
        check(w.rate > alone.rate * .985 && w.alone == 0, "it holds up a title that keeps the graphics chip busy", window.name, rates[i], w, alone);
        check(r.off < 2.4 && r.off < once.off * .6, "uneven with the graphics chip busy", whole.name, rates[i], r, once);
        check(w.off < 4.8, "uneven with the graphics chip busy", window.name, rates[i], w, single);
        check(before.off > r.off * 1.4, "the stand-in does not see what the chip's pace is good for", whole.name, rates[i], before, r);
    }
    // A picture shown at a time asked for gives the one before it back later. On a screen of 60 that held a title at 20 a second for 44 minutes, the graphics chip idle for a
    // fifth of the time: a heavier place brought it there, and it stayed at the lighter ones after it. On one of 120 the same rule keeps the gaps even and must stay as it is.
    for (int ms = 30; ms < 47; ms += 4) {
        const double took = ms * 1e-3;
        busy = .005;
        const Result r = run(.050, took, 1 / 30.0, mini, PLANNED, 0, 0), once = run(.050, took, 1 / 30.0, mini, AT_ONCE, 0, 0), even = run(took, took, 1 / 30.0, steps, PLANNED, 0, 0),
                     single = run(took, took, 1 / 30.0, steps, AT_ONCE, 0, 0);
        busy = 0;
        if (getenv("SHOW")) printf("%d ms: 60 Hz %.1f (at once %.1f), uneven %.1f (%.1f) | 120 Hz %.1f (%.1f), uneven %.1f (%.1f)\n", ms, r.rate, once.rate, r.off, once.off, even.rate, single.rate, even.off, single.off);
        check(r.rate > once.rate * .95, "it holds the title at three pictures of the screen", mini.name, 1 / took, r, once);
        check(even.rate > single.rate * .98 && even.off < (ms < 36 ? 2.5 : 4.6), "less even on a screen that has room", steps.name, 1 / took, even, single);
    }
    // Three pictures of the one of 120, where a title of 40 a second is: letting go there as on one of 60 makes the gaps a quarter less even, for about one picture a second.
    for (int ms = 23; ms < 26; ms++) {
        busy = .005;
        const Result r = run(.030, ms * 1e-3, 0, steps, PLANNED, 0, 0), once = run(.030, ms * 1e-3, 0, steps, AT_ONCE, 0, 0);
        busy = 0;
        if (getenv("SHOW")) printf("%d ms: 120 Hz %.1f (at once %.1f), uneven %.2f (%.2f)\n", ms, r.rate, once.rate, r.off, once.off);
        check(r.off < 4.7, "less even on a screen that has room", steps.name, 1e3 / ms, r, once);
    }
    // With anti-lag it is the chip's own pace that counts. While that had the wait for the window in it, a heavier place kept the title slow for good: 10 pictures a second for 15 seconds,
    // the chip idle for four tenths of them (measured on an M5). The stand-in shows it, too.
    for (int ms = 34; ms < 51; ms += 8) {
        const double took = ms * 1e-3;
        busy = .005;
        heavy = .100;
        const Result once = run(took, took, 1 / 30.0, behind, AT_ONCE, 0, 0);
        lagless = 2;
        const Result before = run(took, took, 1 / 30.0, behind, PLANNED, 0, 0), as_before = run(took, took, 1 / 30.0, steps, PLANNED, 0, 0), own_before = run(took, took, 1 / 30.0, whole, PLANNED, 0, 0);
        lagless = 1;
        const Result r = run(took, took, 1 / 30.0, behind, PLANNED, 0, 0), even = run(took, took, 1 / 30.0, steps, PLANNED, 0, 0), own = run(took, took, 1 / 30.0, whole, PLANNED, 0, 0);
        lagless = 0;
        busy = heavy = 0;
        if (getenv("SHOW")) printf("%d ms after 100, anti-lag: 60 Hz %.1f (at once %.1f, with the wait %.1f), uneven %.1f | 120 Hz %.1f (%.1f), uneven %.1f (%.1f) | MacBook Pro %.1f (%.1f), uneven %.1f (%.1f)\n", ms, r.rate, once.rate, before.rate, r.off, even.rate, as_before.rate, even.off, as_before.off, own.rate, own_before.rate, own.off, own_before.off);
        check(r.rate > once.rate * .95, "it stays slow after a heavier place", behind.name, 1 / took, r, once);
        check(before.rate < r.rate * .95, "the stand-in does not see what the wait does to it", behind.name, 1 / took, before, r);
        // Where the screen has room for a plan nothing changes.
        check(even.rate > as_before.rate * .99 && even.off < as_before.off + .3, "less even on a screen that has room", steps.name, 1 / took, even, as_before);
        check(own.rate > own_before.rate * .99 && own.off < own_before.off + .3, "less even on a screen that has room", whole.name, 1 / took, own, own_before);
    }
    // A title that keeps up with its own clock has nothing to make up. Were what the window keeps it waiting for taken off there as well, the plan would be too short, and the gaps uneven.
    int short_seen = 0;
    for (int hz = 25; hz < 31; hz += 5) for (int ms = 14; ms < 27; ms += 4) {
        const Screen s = hz < 30 ? hundred : steps_late;
        const double took = ms * 1e-3;
        clocked = 1.0 / hz;
        busy = .005;
        lagless = 2;
        const Result before = run(took, took, clocked, s, PLANNED, 0, 0);
        lagless = 3;
        const Result without = run(took, took, clocked, s, PLANNED, 0, 0);
        lagless = 1;
        const Result r = run(took, took, clocked, s, PLANNED, 0, 0);
        lagless = 0;
        clocked = busy = 0;
        if (getenv("SHOW")) printf("%s, %d a second by its clock, chip %d ms: %.1f, uneven %.2f (with the wait %.1f, %.2f; as if it had no clock %.1f, %.2f)\n", s.name, hz, ms, r.rate, r.off, before.rate, before.off, without.rate, without.off);
        check(r.off < before.off + .3 && r.rate > before.rate * .99, "less even at the title's own limit", s.name, hz, r, before);
        short_seen += without.off > before.off + 2;
    }
    if (!short_seen) { puts("the stand-in does not see what a plan too short does to a title at its own limit"); bad = 1; }
    // A fast graphics chip and a title whose own work takes the time: whatever it waits for the window is lost.
    for (int i = 7; i < 11; i++) for (int s = 0; s < 2; s++) for (int share = 5; share < 10; share += 2) {
        const double took = 1 / rates[i];
        busy = took - .0016;
        const Result r = run(took * share * .1, took * share * .1, 0, screens[s], PLANNED, 0, 0), once = run(took * share * .1, took * share * .1, 0, screens[s], AT_ONCE, 0, 0);
        busy = 0;
        check(r.rate > once.rate * (s ? .975 : .985), "it holds up a title with much to do", screens[s].name, rates[i], r, once);
        check(r.off < once.off + .4, "less even than at once", screens[s].name, rates[i], r, once);
    }
    // A screen that does not wait for the chip shows what that has drawn so far. The plan heard of no picture that came late there and took the way to the screen to be shorter and
    // shorter: 1.5 to 2.9 ms from done to the screen (read in the log of an M3 Pro), where all others have 5 to 7, and up to a quarter of the height was missing at the top. It has
    // to keep as far away as from a screen that waits, at no cost in pictures.
    for (int i = 2; i < 8; i++) for (int l = 0; l < 2; l++) for (int e = 0; e < 3; e++) {
        const double took = 1 / rates[i];
        busy = .0085;
        lagless = l;
        unsure = e == 0 ? .0007 : e == 1 ? .0015 : .003;
        const Result r = run(took, took, 1 / 30.0, blind, PLANNED, 0, 0), waits = run(took, took, 1 / 30.0, whole, PLANNED, 0, 0);
        busy = lagless = 0;
        unsure = .0007;
        if (getenv("SHOW")) printf("%.0f a second, %s to %.1f ms, does not wait: %.2f %% shown before they were done, by %.1f ms at most, %.1f a second (waits: %.1f), %.1f ms late (%.1f), uneven %.2f (%.2f)\n",
                                   rates[i], l ? "anti-lag" : "guessed", e == 0 ? .7 : e == 1 ? 1.5 : 3, r.early * 100, r.most, r.rate, waits.rate, r.delay, waits.delay, r.off, waits.off);
        check(r.early < .01, "made pictures show before the chip is done with them", blind.name, rates[i], r, waits);
        check(r.rate > waits.rate * .985 && r.alone <= waits.alone + .01, "it holds the title up", blind.name, rates[i], r, waits);
        check(r.delay < waits.delay + 3 && r.off < waits.off + .7, "the pictures show later or less evenly than on a screen that waits", blind.name, rates[i], r, waits);
        check(waits.early == 0, "the stand-in shows a picture that is not done on a screen that waits", whole.name, rates[i], waits, r);
    }
    rows();
    copies_late();
    parts();
    if (unlike > 1e-9 || split < 1000) { printf("the parts are %.3f ms from the whole, of %d pairs\n", unlike * 1e3, split); bad = 1; }
    // The pictures of a title at 30 a second are 16.7 ms apart with one made one ahead of each, on a screen of 120 as well, and at 25 a second 20 ms on one of 100. That is the title's step and not the screen's. Taken for
    // the screen's it cost the plan, and both showed at once for ten seconds.
    if (learnt || learnt_row) { printf("the steps of a screen were taken for longer than they are: %d plans with the window's own pictures, %d with the bridge's\n", learnt, learnt_row); bad = 1; }
    // This stand-in sees what was measured in a window with a rule that lets both wait for half the time: 28 pictures a second become 20.
    const Result halves = run(1 / 28.0, 1 / 28.0, 1 / 30.0, window, HALVES, 0, 0), planned = run(1 / 28.0, 1 / 28.0, 1 / 30.0, window, PLANNED, 0, 0);
    check(halves.rate < 22 && planned.rate > 27.3, "the stand-in does not see a title that is held up", window.name, 28, halves, planned);
    return bad;
}
C
"$check"
echo 'Even pacing checks passed'
