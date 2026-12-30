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
// More than one made picture ahead of a real one (WINMAC_FG_PICTURES, plan_many and plan_row) turns the plan round. With one there is room beside both, so the made one has its time and the real one follows
// it. With three at 30 pictures a second on a screen of 120 every picture of the screen is taken: what is late once pushes all behind it, and nothing ever makes up for that. So the real one has its time
// first, which goes by the title's pace and not by whether this pair is a little late. The made ones are spread over what lies between it and the real one before, as many as fit, and one that will not be
// done in time is left out. A trembling title loses a made picture now and then, and never a real one its time.
//
// All times are seconds on the clock of mach_absolute_time, as presentedTime, GPUEndTime and presentDrawable:atTime: have them.
#pragma once
#include <math.h>
#include <string.h>

enum { PLAN_MOST = 3 };         // so many made pictures ahead of a real one at the most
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
    // Of more than one made picture ahead of a real one. Nothing of it is looked at where `most` is 0 or 1
    int most; double cap;       // so many at the most; and the shortest time for which a picture may stand by the player's own limit (0: none)
    int many, before;           // how many there are now, and how many the last pair planned had
    double mean;                // what the title takes for a picture, over the last second about
    int known;                  // how many pairs with one made picture showed when they were to: the screen is learned with those, where there is room to tell what is whose doing
    int missed, push; unsigned freed;           // how often of late a real one showed after its time; whether the next pair leaves out one made picture for that, and the last one that did
    double rose, stay, more;    // since when there are more of them, how long they stayed fewer the last time, and when there may be more again
    double end, real, behind;   // when the last real one was due, on which picture of the screen that was, and by how much the last one known showed after that
    double spare;               // so long ahead of its time the first made one is to be done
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
    // With more than one made picture ahead of the real one: how many were asked for (told ahead of plan_pair; 0, 1: one, and none of this counts), how many of them are to show, when, how far each is
    // between the two real ones (0 to 1), and when it showed (0: never). `made` is the first one's time then.
    int many, n; double at[PLAN_MOST], part[PLAN_MOST], was[PLAN_MOST];
    // The first of them may be made without the networks (redstone-times.h), and then it is there long before the others: at `early`, told ahead of plan_pair (0: it waits like them). Where that is of use
    // the plan says so (quick), and `soon` is when it was done.
    double early, soon; int quick;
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

enum { PLAN_KNOWN = 20, PLAN_MISSES = 10 };      // so many pairs with one made picture have to show in time before there are more, and after so many that did not it begins with one again
#define PLAN_JOINS 0.06         // of a picture of the screen may be missing for one made picture more, and
#define PLAN_STAYS 0.25         // so much for one that is there already: between the two it stays as it is
// As plan_two, with more than one made picture ahead of the real one where the title leaves room for them: how many. A title that stays about there would go to and fro, and each time would be seen; so
// there are fewer at once, and more only after a while, twice as long each time it went back within half a minute.
static int plan_many(FGPlan *s, double now)
{
    const int two = plan_two(s, now);
    if (s->most < 2 || !s->own) { s->many = s->known = 0; return two; }
    const double stands = fmax(s->least, s->cap), pace = s->took < 0.8 * s->mean ? s->took : fmax(s->mean, s->limit);
    int many = two;
    if (two && s->known >= PLAN_KNOWN) while (many < s->most && many < PLAN_MOST && pace >= (many + 2 - (many < s->many ? PLAN_STAYS : PLAN_JOINS)) * stands) many++;
    if (many < s->many) {
        s->stay = s->rose && now - s->rose < 30 ? fmin(2 * s->stay, 60) : 2;
        s->more = now + s->stay;
    } else if (many > s->many && many > 1) {
        if (now < s->more) many = s->many > 1 ? s->many : 1;
        else s->rose = now;
    }
    return s->many = many;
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

// The plan of a pair with more than one made picture. The first one could show at `soonest`, and the title takes `took` for a picture.
// `end` is when the real one is due: a picture of the title's after the last one. It goes after how much ahead of its time the first made one is lately, a quarter of the way with each pair, so a title that
// only trembles leaves it where it is. What is late by more than a made picture moves it at once, and so does what is far too early, behind something that took long. On the screen's raster it takes the next
// picture, not the nearest: with the nearest the first made one would be too late for half of all titles. And there it stays for as long as that is about right, for each change is seen.
//
// How far each is between the two real ones goes by when it shows, not by its number: where the screen's raster moves it, what is seen moves with it.
static int plan_row(FGPlan *s, FGPair *p, double took, double soonest)
{
    const double first = p->early > 0 ? fmin(p->early + s->way, soonest) : soonest;
    // Where they fill the screen the real one goes by whole pictures of it: moved by half of one, a made one would have to go.
    const double gap = took / (p->many + 1), least = s->least, fine = p->step, step = p->step = fine > 0 && gap < 1.2 * least ? least : fine;
    if (!(s->spare > 0)) s->spare = 0.002;
    double end = s->end && s->due ? s->end + took : 0;
    const double slack = fmin(end - p->many * gap - first, end - (p->many - 1) * gap - soonest);
    const int anew = !end || s->before != p->many;
    if (anew) end += s->spare - slack;
    else if (slack < -gap) end -= slack + gap;
    else if (slack > s->spare + 0.004) end -= slack - s->spare - 0.004;
    else end -= 0.25 * (slack - s->spare);
    double real = end;
    if (step > 0) {
        const double loose = fmin(0.25 * step, 0.0015), base = s->seen + round((s->real - s->seen) / fine) * fine;
        if (anew) real = s->seen + ceil((end - s->seen) / fine - 0.05) * fine;
        else {
            real = base + round((end + s->off - base) / step) * step;
            while (real < end - loose) real += step;
            while (real > end + step + loose) real -= step;
        }
    }
    s->off = real - end;
    // What lies between: one made picture less if the last ones showed late, so that the screen gets back to its time.
    double from = s->due && s->real > real - 3 * took && s->real < real - least ? s->real : real - took;
    int fit = (int)floor((real - from) / least + 0.15) - 1;
    if (s->push) { fit = (fit < p->many ? fit : p->many) - 1; s->push = 0; s->freed = p->nr; }
    if (fit > p->many) fit = p->many;
    if (fit < 1) { fit = 1; if (real < from + 2 * least) { s->off += from + 2 * least - real; real = from + 2 * least; } }
    double last = from;
    int late = 0;
    p->n = p->quick = 0;
    for (int i = 1; i <= fit; i++) {
        const double even = (real - from) * i / (fit + 1.0), early = fmax(0.1 * step, 0.0003);
        const double at = fmin(fmax(from + (step > 0 ? round(even / step) * step : even), last + least), real - (fit + 1 - i) * least);
        last = at;
        // One that does without the networks is a little less sharp, and one that comes too late is not there at all: so it waits for them only where there is time to spare.
        const int quick = i == 1 && first < soonest && at < soonest + s->spare;
        if (at < (quick ? first : soonest) - early && i < fit) { late++; continue; }
        const double part = (at - from) / (real - from);
        if (quick) p->quick = 1;
        p->at[p->n] = at;
        p->part[p->n++] = fabs(part - 0.5) < 0.03 ? 0.5 : fmin(fmax(part, 0.08), 0.92);         // the one in the middle is there already, and so near to it nobody sees a difference
    }
    s->spare = late ? fmin(PLAN_OWN, s->spare + 0.0005) : fmax(0.001, s->spare - 0.00002);
    s->before = p->many;
    s->end = end;
    s->due = end - 0.5 * took;                  // for a plan of one made picture after this one
    s->real = p->real = real;
    p->made = p->at[0];
    return p->planned = 1;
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
        s->mean += s->mean > 0 ? 0.05 * (fmin(own, 2 * s->mean) - s->mean) : x;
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
    if (p->many > 1) {
        if (s->seen && !s->until) return plan_row(s, p, took, (chip ? p->guess_chip : p->guess_call) + s->way);
        p->many = 1;
    }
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
    s->before = 1;
    s->end = s->due + half;
    s->real = p->real;
    return p->planned = 1;
}
// Until when a made one has to be done with to show ahead of the one that shows at `next`: from there to the screen, and a picture of the screen's for itself. The one behind it never waits for one that is later.
static double plan_last(const FGPlan *s, double next) { return next - s->least - s->way; }
// What to ask the window for: a little before, so that it is not the one after.
static double plan_ask(const FGPair *p, double at) { return at - p->shift - 0.25 * p->step; }

// How long made picture `i` was done with before it showed. 1: nobody knows.
static double plan_gap(const FGPair *p, int i)
{
    const double done = p->quick && !i ? p->soon : p->ready;
    return p->was[i] > 0 && done > 0 ? p->was[i] - done : 1;
}
// A row of made pictures and the real one behind them were on the screen.
static void plan_row_shown(FGPlan *s, const FGPair *p)
{
    const double half = fmax(0.0005, 0.6 * (p->step > 0 && s->coarse <= 0 && s->fine < s->least * 0.9 ? s->fine : p->step)), later = p->shown_real - p->real, behind = s->behind;
    int first = -1, shown = 0;
    for (int i = p->n - 1; i >= 0; i--) if (p->was[i] > 0) { first = i; shown++; }
    // With one ahead that did without the networks there are two that may have too little time: that one, and the first that waited for them.
    const int second = p->quick && !first && p->n > 1;
    if (first || (second && !(p->was[1] > 0))) {    // it came too late for the window (fg-late.h), or the way was taken to be longer than it is: nothing else would say so
        s->spare = fmin(PLAN_OWN, s->spare + 0.0005);
        s->way = fmax(0, s->way - 0.0001);
    }
    s->behind = later;
    // Late by itself, for the one ahead of it had its time: it was done later than the plan took it to be, or the way is longer.
    const int late = first >= 0 && behind < half && p->was[first] - p->at[first] > half ? first : second && p->was[0] - p->at[0] < half && p->was[1] - p->at[1] > half ? 1 : -1;
    if (late >= 0) {
        s->spare = fmin(PLAN_OWN, s->spare + 0.0005);
        // Twice within ten pairs: once is the screen's doing.
        if (s->late > 0) s->way += 0.5 * fmax(0, fmin(3 * s->least, plan_gap(p, late) - half) - s->way);
        s->late = 10;
    } else if (s->late > 0) s->late--;
    if (p->step > 0 && p->step < s->least * 0.9) {                       // half a picture of the screen's off: it does whole ones only for now
        int odd = 0;
        for (int i = 0; i <= p->n; i++) {
            const double at = i < p->n ? p->was[i] - p->at[i] : later;
            odd |= (i == p->n || p->was[i] > 0) && fabs(at - round(at / s->least) * s->least) > s->least * 0.25;
        }
        if (odd && ++s->odd >= 3) { s->odd = 0; s->coarse = PLAN_COARSE; }
        if (odd) return;
        if (s->odd > 0) s->odd--;
    }
    if (later > half || 2 * shown < p->n) {
        // The screen is behind by a picture. Where they fill it that stays so until there is one less.
        if (later > half && p->nr > s->freed) s->push = 1;
        if (++s->missed >= PLAN_MISSES) s->missed = s->known = s->push = 0;
        return;
    }
    if (s->missed > 0) s->missed--;
    double gap = plan_gap(p, first);
    if (p->quick && !first) for (int i = 1; i < p->n; i++) if (p->was[i] > 0) { gap = fmin(gap, plan_gap(p, i)); break; }      // the first of those that waited for the networks
    if (gap > PLAN_DONE) s->way = fmax(s->blind ? PLAN_SPARE : 0, fmin(s->way, gap) - 0.000005);
}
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
    if (p->many > 1 && p->planned) { plan_row_shown(s, p); return; }
    if (s->most > 1 && p->planned) {
        const double near = fmax(0.0015, 0.6 * p->step);
        s->known = fabs(p->shown_real - p->real) < near && fabs(p->shown_made - p->made) < near ? s->known + 1 : s->known > 2 ? s->known - 2 : 0;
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
