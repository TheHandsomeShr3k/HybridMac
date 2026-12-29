// SPDX-License-Identifier: GPL-3.0-or-later
// Even gaps between made and real pictures ("FG even pacing", WINMAC_METALFX_FG_PACING), whatever the title takes for a picture and however that changes.
//
// Every pair gets the two times at which it is to show: the made one half a picture's time after the real one ahead of it, on the raster the screen really
// has. The plan follows the title and never holds it up. A window has three pictures to go round and gives one back only when the next one shows, so
// waits that are too long hold the title up, and the time it is held up looks like time it takes. That is why the frame pacing of AMD's FidelityFX SDK,
// which lets both pictures wait for half of the time measured, does not work here: a title that could make 28 pictures a second stays at 20 (measured, with
// that rule and with one of our own). Here the time a title was held up is taken out of what it takes, and the plan never goes so far that the next pair
// would find no picture to draw to.
//
// When a picture will be done is guessed in two ways, and the one that was closer lately counts: from the title's call, and from the pace of the graphics
// chip. While that is at its limit, in the heavy scenes, a title hands over its picture long before it is drawn, whenever the window happens to have given
// back one to draw to. Its calls then come at uneven times, but the chip goes on evenly, picture by picture (measured in the game: half of them within
// 0.5 ms of their neighbors). There a plan may also use up what the chip still has to do before it needs the next pair, and no more.
//
// Two pictures for one of the title's need two of the screen's. Where a title is faster than that, on a screen of 60 with a title of 40, only real ones are
// shown. And where they fill the screen all but whole, from 44 a second on one of 120, both show at once: a plan has next to nothing to choose there, and
// it would cost up to a picture a second (measured). What the screen has room for is not asked but tried, for a Mac that saves power shows less than macOS
// says.
//
// With anti-lag nobody has to guess: what the chip has done of a picture when its pair is planned tells when it will be done with the rest, to 0.7 ms
// (measured). A pause it made because the title was late is then not taken for its pace.
//
// What the screen of a MacBook Pro does (measured): in a window it changes every 8.3 ms, and a picture shows 17 ms after it is done at the soonest. Over
// the whole screen it takes steps of 4.2 ms, and a picture shows after 4 ms; after 8 where it is to follow 12.5 ms after one that itself came 8.3 ms after
// the one before. But there, for some two seconds after the window has filled the screen, again after fifteen seconds and perhaps at other times, it takes
// 23 to 32 ms and gives nothing back meanwhile. With two pictures for each of its own a title of 60 falls to 20 then; so the made ones are left out until
// that has passed.
//
// Not every screen waits for the graphics chip. A made picture has a time to show at, and in the log of an M3 Pro, over the whole screen, two showed at theirs to the tenth of a
// millisecond although the chip was done with them 1.0 ms after that, on average. What it has not drawn by then cannot be there. The screen begins at the top, and 2 ms are a
// quarter of the height at 120 Hz: with what stood there before, that is a broken upper part, seen only while the camera moves, and that is what the player told (assumed, not
// seen here). The plan did not hear of it: no picture came late, so the way from the chip to the screen was taken to be ever shorter, until there was none, and about one picture
// in fifteen was shown too soon (worked out). Now a picture that was on the screen before the chip was done says that this screen does not wait, and from then on the plan keeps
// as far away from the chip as with one that does.
//
// All times are seconds on the clock of mach_absolute_time, as presentedTime, GPUEndTime and presentDrawable:atTime: have them.
#pragma once
#include <math.h>
#include <string.h>

typedef struct {
    double fine, least;         // the steps macOS names for the screen (0: none), and the shortest time it shows a picture for
    double limit;               // the shortest time the title is allowed to take for a picture (0: any)
    double due;                 // when the last made picture was due on the screen, 0: no plan yet
    double took;                // what the title takes for a picture by itself
    double last[6]; unsigned n; // the last six of them
    double called, held, over;  // the call before, how long it waited for the window's pictures, and how much the title lost by it
    double clock;               // between the call before and the one before that: how far the title's own clock went, about
    double done, way;           // from the call until the graphics chip is done, and from there to the screen at the soonest
    double back;                // a picture is given back so long after the one that follows it shows (in a window: ahead of that, less than 0)
    double shift;               // so much later than asked for the window shows a picture (0 where it is alone on the screen)
    double seen, off;           // a time at which the screen changed: it does so at multiples from there. And how far the last picture was moved to one of them
    int coarse, odd;            // for so many pairs more only whole `least` count; and how often a fine step was not done
    int late, moved;            // how many made ones in a row were not there in time; and how many real ones showed at another time than the window's
    double shift_seen;          // by so much
    int hurt, slow_pairs;       // how many pairs in a row held the title up, and how many of them because the window was slow to show and to give back
    double until, rest, since;  // until when made pictures are left out (0: they are not), for how long the next time, and since when they are back
    double slow; int alone, calm;       // what a real picture by itself took to the screen then, how many there were, and how many in a row took much less
    int idle; double loose;     // how many pairs in a row found the graphics chip with nothing left to do, the window having kept them back; until when pairs show at once for that
    int full, trial; double pace;               // how many pairs in a row held the title up a little, what they took, and whether made ones are left out to see if it is faster by itself
    int tight; double again, wait;              // it is, and there is no room for two; when to try again, and how long after that
    int blind;                  // this screen shows a made picture at its time even if the chip is not done with it
    unsigned nr, chip_nr; double chip;          // which pair this is, the last one the graphics chip is done with, and when it was
    double pair, pairs[6]; unsigned chip_n;     // what the chip takes from one pair to the next, and the last six of them
    double need;                // from having the window's pictures until the chip is done, with nothing else in its way
    double miss_call, miss_chip; int by_chip;   // by how much the two guesses were wrong lately, and whether the chip's pace is the better one
    int own;                    // both are drawn to textures of the bridge's own, and the window is asked for its pictures when they are (fg-late.h): so the next pair never waits for these to show
    double sure, sure_took;     // told ahead of plan_pair by who knows better (anti-lag.h): when the chip will be done with this pair, and what it takes from one to the next. 0: nobody
} FGPlan;
typedef struct {
    double called, held, ready; // the call, how long it waited for the window's pictures, and when the graphics chip was done
    double made, real;          // when the two should show
    double step, shift;         // what they were planned with
    double clock, before;       // how far the title's clock went for this pair, about, and when the real one ahead of it showed
    double shown_made, shown_real;
    int planned, alone;         // alone: without a made picture
    unsigned nr; double guess_call, guess_chip; // which pair it is, and when the chip will be done with it, guessed from the call and from its pace (0: none)
    int by_chip; double given, begun;           // the second one counted; and when the pair was handed to the chip, and begun
} FGPair;
enum { PLAN_COARSE = 90 };
#define PLAN_DONE 0.0005        // sooner after the chip is done than this a screen that waits for it shows nothing: 0.96 ms was the least of 16,000 on an M5 Pro
#define PLAN_SPARE 0.0025       // and so long before its time a picture is to be done on one that does not
#define PLAN_OWN 0.004          // where the next pair waits for nothing (FGPlan.own) there is room to show both much later. That much of it is taken for even gaps, as there was before: it all adds to what the player waits

static double plan_middle(double a, double b, double c) { return fmax(fmin(a, b), fmin(fmax(a, b), c)); }
static double plan_slot(FGPlan *s, double due, double step)
{
    if (!s->seen || !(step > 0)) return due;
    const double at = s->seen + round((due + 0.55 * s->off - s->seen) / step) * step;
    s->off = at - due;
    return at;
}

// Ahead of asking the window for its pictures. 1: for a made one too. 0: for the real one alone.
static int plan_two(FGPlan *s, double now)
{
    if (s->tight) {
        // Until the title takes as long by itself as two pictures did. Those of the screen itself take what they take; anything else may have passed.
        if (s->took < s->pace * 1.03 && (s->pace < 2.1 * s->least || now < s->again)) return 0;
        s->tight = 0;
        s->until = 1;                           // and begin anew, below
    } else if (s->trial) {
        // A dozen real ones by themselves say what the title makes when nothing holds it up.
        if (++s->trial <= 12) return 0;
        s->trial = s->full = 0;
        s->wait = fmin(120, fmax(10, s->wait * 2));
        s->again = now + s->wait;
        if (s->took < s->pace * 0.93) { s->tight = 1; return 0; }
        s->until = 1;
    } else if (s->full >= 20 && now >= s->again && (!s->limit || s->limit < s->pace * 0.93)) { s->trial = 1; return 0; }
    if (!s->until) return 1;
    if (now < s->until && s->calm < 4) return 0;
    s->until = s->due = 0;
    s->calm = s->alone = s->hurt = s->slow_pairs = 0;
    s->way = s->least * 0.5;
    s->since = now;
    return 1;
}

// The graphics chip had nothing left to do when it was given this pair, and it was the window that kept that back.
static int plan_idle(const FGPair *p) { return p->held > 0.0005 && p->begun - p->given < 0.0005; }

// The graphics chip is done with a pair: p->given, p->begun and p->ready.
static void plan_done(FGPlan *s, const FGPair *p)
{
    const double ready = p->ready;
    if (s->chip && p->nr <= s->chip_nr) return;
    s->idle = !p->alone && plan_idle(p) ? s->idle + 1 : 0;
    if (!p->alone) {
        const double need = p->given - p->called - p->held + ready - p->begun;
        s->need = s->need ? s->need + 0.1 * (need - s->need) : need;
    }
    if (p->guess_chip) {
        s->miss_chip += 0.1 * (fabs(ready - p->guess_chip) - s->miss_chip);
        s->miss_call += 0.1 * (fabs(ready - p->guess_call) - s->miss_call);
        s->by_chip = s->miss_chip < s->miss_call * (s->by_chip ? 1.1 : 0.8);
    }
    if (s->chip && p->nr == s->chip_nr + 1 && ready - s->chip < 0.25) {
        // For how long it had nothing to do nobody knows: some of it is taken off, every time
        const double own = fmax(0.006, ready - s->chip - (plan_idle(p) ? fmin(0.003, p->held - 0.0005) : 0));
        s->pairs[s->chip_n++ % 6] = own;
        const double x = s->chip_n < 3 ? own : plan_middle(s->pairs[(s->chip_n - 1) % 6], s->pairs[(s->chip_n - 2) % 6], s->pairs[(s->chip_n - 3) % 6]);
        s->pair = s->chip_n > 1 ? s->pair + 0.3 * (x - s->pair) : own;
    } else s->chip_n = 0;
    s->chip = ready;
    s->chip_nr = p->nr;
}

// 1: p->made and p->real say when the two are to show. 0: at once, and the real one a moment later: there is no room for a plan.
static int plan_pair(FGPlan *s, FGPair *p, double called, double held, int alone, int fresh)
{
    if (!s->took) { s->took = 1 / 30.0; s->done = 0.012; s->way = s->least * 0.5; s->rest = 0.5; }
    const double over = fmax(0, held - fmax(0.002, s->done - 0.004));      // held up for longer than the graphics chip had work for
    const double between = called + held - s->called - s->held;            // from the pictures for the last one to those for this one
    if (fresh || !s->called || called - s->called > 0.5) { s->n = 0; s->due = 0; }
    else {
        const double own = fmax(0.006, called - s->called - s->over);
        s->last[s->n++ % 6] = own;
        const double x = s->n < 3 ? own : plan_middle(s->last[(s->n - 1) % 6], s->last[(s->n - 2) % 6], s->last[(s->n - 3) % 6]);
        s->took += 0.5 * (x - s->took);
    }
    p->nr = ++s->nr;
    p->clock = s->clock;
    s->clock = s->called ? called - s->called : 0;
    s->called = p->called = called;
    s->held = held;
    s->over = over;
    p->held = held;
    p->shift = s->shift;
    p->alone = alone;
    p->planned = 0;
    if (alone) { s->due = 0; s->full = 0; return 0; }
    s->pace = s->full ? s->pace + 0.2 * (between - s->pace) : between;
    s->full = over > 0.001 && s->n > 1 ? s->full + 1 : 0;
    // Once is the screen's doing, twice in a row may be the plan's; and if that goes on, it begins anew
    if (over > 0.001) { if (++s->hurt >= 2) s->way = fmax(0, s->way - 0.5 * over); }
    else if (s->hurt > 0) s->hurt--;
    if (s->hurt >= 10) { s->hurt = 0; s->due = 0; s->way = s->least * 0.5; }
    if (s->slow_pairs >= 2) { s->until = called + s->rest; s->rest = fmin(8, s->rest * 2); s->slow = 0; }
    else if (called - s->since > 3) s->rest = 0.5;
    p->guess_call = called + fmax(s->done, held + 0.002);
    const unsigned on = p->nr - s->chip_nr;                                 // so many pairs after the last one known to be done
    p->guess_chip = s->chip_n > 1 && on < 6 ? fmax(s->chip + on * s->pair, called + held + s->need) : 0;
    const int sure = s->sure > 0;
    if (sure) p->guess_chip = fmax(s->sure, called + held + s->need);
    const int chip = p->by_chip = sure || (s->by_chip && p->guess_chip);
    const double took = sure ? s->sure_took : chip ? s->pair : s->took, *last = chip ? s->pairs : s->last;
    const unsigned n = chip ? s->chip_n : s->n;
    double low = took;
    for (unsigned i = 0; i < 6 && i < n; i++) low = fmin(low, last[i]);
    const int fine = s->fine < s->least * 0.9 && s->coarse <= 0;
    const double step = p->step = fine ? s->fine : s->least;
    if (s->coarse > 0) s->coarse--;
    // From when the real one shows until the next made one can: the window gives a picture back, the pair is made, and it goes to the screen
    const double room = s->own ? 0.001 : s->need + fmax(0, fmin(s->way + s->back, 0.0045)) + 0.001 + 0.25 * step;
    // A picture shown at a time of its own gives the one ahead back later than one shown at once. On a screen of 60 that can hold a title at three of its pictures, which
    // cannot be halved anyway, while the graphics chip has nothing to do for part of each.
    if (s->idle >= 8 && s->least > 0.012 && s->fine > s->least * 0.9 && took < 3.3 * s->least) { s->loose = called + 10; s->idle = 0; }
    if (low < s->least + room || took < 2.75 * s->least || s->until || called < s->loose) { s->due = 0; return 0; }
    const double half = fmax(s->least, fmin(took * 0.5, low - room)), most = fmin(fmax(0, low - half - room), s->own ? PLAN_OWN : 1);
    const double soonest = (chip ? p->guess_chip : p->guess_call) + s->way;
    double due = s->due ? s->due + took : soonest;
    const double slack = due - soonest, want = sure ? fmin(0.5 * most, 0.003) : chip ? fmin(0.5 * most, fmax(step, 0.004)) : fmin(most, fmax(step, 0.002));
    if (slack < 0) due = soonest;
    else if (slack > most) due = soonest + most;
    else due -= (sure ? 0.5 : 0.25) * (slack - want);
    p->made = plan_slot(s, due, step);
    if (s->seen && p->made < soonest - 0.1 * step) { p->made += step; due = p->made; s->off = 0; }      // it would come too late for that one
    s->due = due;
    p->real = fmax(plan_slot(s, due + half, step), p->made + s->least);
    if (p->real > soonest + low - room + 0.75 * step) {
        // The next pair would have to wait for that: the real one a step sooner, or both
        if (p->real - step > p->made + s->least - 0.0001) { p->real -= step; s->off -= step; }
        else if (s->seen && p->made - step > soonest - 0.1 * step) {
            p->made -= step;
            p->real -= step;
            s->off -= step;
            s->due = fmin(due, p->made + 0.5 * step);
        }
    }
    return p->planned = 1;
}
// What to ask the window for: a little before, so that it is not the one after.
static double plan_ask(const FGPair *p, double at) { return at - p->shift - 0.25 * p->step; }

// All of it was on the screen.
static void plan_shown(FGPlan *s, const FGPair *p)
{
    const double before = s->seen, had = p->called + p->held, back = had - before;
    s->done += 0.1 * (p->ready - p->called - s->done);
    s->seen = p->shown_real;
    if (p->alone) {
        const double took = p->shown_real - p->ready;
        if (++s->alone <= 3) s->slow = fmax(s->slow, took);
        else s->calm = took < s->slow * 0.6 ? s->calm + 1 : 0;
        return;
    }
    // Waited for: that says when the window gives one back. Sooner believed if it is late, for the plan must not be too long
    if (p->held > 0.002 && before && back < 0.002 && back > -3 * s->least) s->back += (back > s->back ? 0.5 : 0.1) * (back - s->back);
    // Given back only when the real one ahead of it showed, and then shown long after it was done and asked for: no room for two
    if (p->held > 0.002 && had > before - 0.002 && p->shown_made - fmax(p->ready, p->planned ? plan_ask(p, p->made) : 0) > 2.2 * s->least) s->slow_pairs++;
    else s->slow_pairs = 0;
    if (!p->planned) return;
    const double gap = p->shown_made - p->ready;
    if (gap < PLAN_DONE) {
        // As much more as was missing, at once: every one of them is seen. It wears off so slowly that it takes most of a minute until the next.
        s->blind = 1;
        s->late = 0;
        s->way = fmin(s->least, s->way + PLAN_SPARE - gap);
        return;
    }
    const double half = fmax(0.0005, 0.5 * p->step), late = p->shown_made - p->made, later = p->shown_real - p->real;
    const double took = fmin(3 * s->least, gap - half);            // from done to the screen, if it was not there in time
    const int apart = p->real > p->made + s->least * 1.2, pushed = p->shown_real < p->shown_made + s->least * 1.2;
    if (pushed && !apart && later > half) return;               // it cannot be told why
    // The real one is there long before its time. If it still shows at another, that is the window's way: some whole pictures later while others draw on
    // the same screen, and with whole pictures only. A single one is a picture the screen has missed.
    if (!pushed || !apart) {
        const double whole = round(later / s->least) * s->least;
        if (fabs(later - whole) > s->least * 0.25) { if (++s->odd >= 3) { s->odd = 0; s->coarse = PLAN_COARSE; } return; }
        if (p->step < s->least * 0.9 && fabs(whole) < 0.001 && s->odd > 0) s->odd--;
        const double shift = fmin(3 * s->least, fmax(0, p->shift + whole));
        if (fabs(shift - s->shift) > 0.001) {
            if (fabs(shift - s->shift_seen) > 0.001) s->moved = 0;
            s->shift_seen = shift;
            if (++s->moved >= 3) { s->shift = shift; s->moved = 0; }
            return;
        }
        s->moved = 0;
        if (fabs(whole) > 0.001) return;                        // asked for before that was known
    }
    if (late > half) { if (++s->late >= 2 && took > s->way) s->way += 0.5 * (took - s->way); }
    else { s->late = 0; s->way = s->blind ? fmax(PLAN_SPARE, s->way - 0.000002) : fmax(0, fmin(s->way, gap) - 0.00001); }
}
