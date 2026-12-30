// SPDX-License-Identifier: GPL-3.0-or-later
// A made picture's way over the Neural Engine: who has it when, until when it may still be shown, and what happens if it is late. The graphics chip does its three acts (redstone-net.h), the Neural
// Engine calculates both networks in between, and the title's own picture waits for none of it. Nothing in here knows Metal, Core ML or the window: fg-neural.h has the hands, and
// tools/macos/tests/redstone-turn.sh has others and a clock of its own. Idea and first working version of this way: 6e656f73, issue 73.
//
// There is one turn, for there is one set of buffers to work in:
//
//   RT_FREE   nobody has it. present() gives it to a picture whose three acts are written down, but only the first of them handed over
//   RT_ACT0   the thread waits until the chip is through with the first act
//   RT_NET1   the Neural Engine finds the motion
//   RT_ACT1   the chip has the second act
//   RT_NET2   the Neural Engine finds the shares
//   RT_ACT2   the chip has the third act, which draws the picture as the window is to show it
//   RT_GONE   the Neural Engine did not come back. For good: nothing of that picture is ever handed over
//
// Every step from one to the next is one atomic exchange, so nobody hands over an act of a picture that was given up. What was never handed over can be thrown away.
//
// What becomes of the picture is one atomic word of its own (rt_job.is). The title's own picture is named to the window when the made one was, or was left out; and at `last`, by a clock that asks
// nobody, the made one is left out. So a made picture never comes behind the one it belongs in front of, and the title's own is always there for its time.
#pragma once
#include <math.h>
#include <os/lock.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "redstone-spare.h"

enum { RT_FREE, RT_ACT0, RT_NET1, RT_ACT1, RT_NET2, RT_ACT2, RT_GONE };
// rt_job.is: it may still be shown; the chip draws it; it was shown; it was left out before the chip drew it; it came too late.
enum { RT_OPEN, RT_DRAWS, RT_SHOWN, RT_LEFT, RT_LATE };
enum { RT_LATELY = 120, RT_LOOKS = 60, RT_ROW = 3, RT_MANY = 6, RT_SHORT = 20, RT_LEARNS = 8, RT_MINUTE = 4096, RT_PACES = 6 };
#define RT_HANGS 1.0                                // s behind its time: a Neural Engine that is not back by then does not come back
#define RT_MOST 0.035                               // s behind the first act that somebody waits for a made picture at the most: the title's own is on the screen that much later
#define RT_REST 5.0                                 // s of a break after it was late too often; twice as long each time it happens again soon, up to RT_LONGEST
#define RT_LONGEST 300.0
#define RT_STAYS 2.0                                // s that the graphics chip has it at the least once the title is too fast, and twice as long each time that happens within RT_SOON of its return, up to
#define RT_SOON 30.0                                // RT_STAYS_MOST: a title right at the pace where there is no time for it would go to and fro with every other picture
#define RT_STAYS_MOST 60.0
#define RT_OVER 0.001                               // s that both networks may take longer than there is time for before they go back to it. At 2560x1440 they take 9.0 to 9.2 ms in the game, with time for 8.4 to 9.5
#define RT_FIRST_LINE 10.0                          // s until the log has its first line of it; then one every minute

struct rt_hands {
    double (*now)(void);
    int (*reached)(void *who, int act, double until);       // the chip is through with this act: 1. Not by then: 0 (until 0: however long it takes). It lost it: -1
    int (*calculates)(void *who, int network, char *why, size_t room);
    void (*gives)(void *who, int act);              // act 1 or 2 to the chip
    void (*made)(void *who, int shows);             // the made picture to the window, or let go of
    void (*real)(void *who);                        // the title's own to the window
};
// One picture on its way.
struct rt_job {
    double asked, given, last;                      // when the title called, when the first act was handed over, and until when the made picture can be named to the window
    _Atomic int is;
    double ready;                                   // when the third act was done; 0: it was not
    double at;                                      // or when it would have been, as far as anybody knows
    int unseen;                                     // told ahead: none of what it makes is to show, so nobody waits for it, and what becomes of it says nothing
    int failed, unbegun;                            // the chip lost an act of it; or it was given up before the first act was over, and nobody knows how long the rest would have taken
};
// What the log is told of a minute.
struct rt_sum { double since; int n, shown, late, hurried, none, ready, told; double left, net[2], done, act[3]; float each[RT_MINUTE]; };
struct rt {
    _Atomic int at;
    os_unfair_lock lock;                            // for all below
    double until;                                   // the `last` of the picture that has the turn
    double takes[RT_ACT2 + 1], usual;               // what each step takes, about: RT_NET1 to RT_ACT2; and all of them together
    // Of the last pictures: from the title's call until the chip was through with the first act, where that waited for the title's own work; what the first act takes; and from its end until all was done.
    double front[RT_LATELY], first, behind[RT_LATELY]; unsigned fronts, behinds;
    unsigned seen;                                  // how many went this way since it is on
    uint64_t looks, hurried; int row, waits;        // which of the last ones were late, and which of them because they had too little time; how many in a row, and how many times in a row the turn was not free
    double rests, again, since;                     // how long the last break was, when to try again (0: it is not off), and since when it is on
    int never, lines;
    int tight, paces;                               // the title is too fast for it now; and how often the log heard of that
    double needs, nets, keeps;                      // what both networks took in Setup's test and take in this title lately (0: nobody asked), and until when that counts while the chip has it
    int late;                                       // the window is asked for its pictures only when they are drawn (fg-late.h), so both networks may take longer
    double stays, stay, back;                       // until when the chip has it at the least once the title is too fast, how long that was the last time, and when the Neural Engine had it again
    struct rt_sum sum;
};
#define RT_INIT { .lock = OS_UNFAIR_LOCK_INIT }

static int rt_less(const void *a, const void *b) { const float x = *(const float *)a, y = *(const float *)b; return x < y ? -1 : x > y; }
static double rt_share(const double *of, unsigned n, double share)      // the smallest that so much of them is not above
{
    double v[RT_LATELY];
    memcpy(v, of, sizeof *v * n);
    for (unsigned i = 1; i < n; i++) for (unsigned j = i; j > 0 && v[j - 1] > v[j]; j--) { const double x = v[j]; v[j] = v[j - 1]; v[j - 1] = x; }
    unsigned k = (unsigned)ceil(share * n);
    if (k == n && n > 2) k--;                         // of fewer than twenty, 95 of 100 are all of them: but one alone says nothing
    return v[k ? k - 1 : 0];
}
// How long one of these takes: half of them, and on a bad day: 95 of 100. Two that took longer within the last eight count at once: a heavier scene has begun. The first few are given `unknown`, or
// what the longest of them took, but for one: a title that has just begun often stops for a moment, and would wait that long for each of the next twenty. The lock is held.
static void rt_known(const double *of, unsigned count, double unknown, double *half, double *bad)
{
    const unsigned n = count < RT_LATELY ? count : RT_LATELY;
    if (n < RT_LEARNS) {
        *half = *bad = n ? fmax(unknown, rt_share(of, n, 1)) : unknown;
        return;
    }
    double most = 0, next = 0;
    for (unsigned i = 1; i <= RT_LEARNS; i++) {
        const double y = of[(count - i) % RT_LATELY];
        if (y > most) { next = most; most = y; } else next = fmax(next, y);
    }
    *bad = fmax(rt_share(of, n, 0.95), next);
    *half = rt_share(of, n, 0.5);
}
// From the title's call until the chip is through with what the title wants of it, as it was for the last few: a scene may be heavier all at once. The lock is held.
static double rt_lately(struct rt *t)
{
    double v[RT_LEARNS];
    unsigned n = 0;
    for (; n < RT_LEARNS && n < t->fronts; n++) v[n] = t->front[(t->fronts - 1 - n) % RT_LATELY];
    return n ? rt_share(v, n, 0.5) : 0.013;
}
static double rt_front(struct rt *t)
{
    os_unfair_lock_lock(&t->lock);
    const double x = rt_lately(t);
    os_unfair_lock_unlock(&t->lock);
    return x;
}
// When a picture will be done that is handed over at `now`, by a title that called at `asked`. The chip begins with it when it is through with the title's own, or at once if that is over. `room`: so
// much later is still in time, and nobody has to wait for the slow ones then; but half of them are to be done by what this says. And a millisecond to spare. `most`: longer than that behind
// the first act nobody waits, whatever they take: the title's own picture waits for the made one, and behind it the title. So that goes by the title's pace, and what does not fit is late.
static double rt_done(struct rt *t, double asked, double now, double room, double most)
{
    double front[2], behind[2];
    os_unfair_lock_lock(&t->lock);
    rt_known(t->front, t->fronts, 0.013, &front[0], &front[1]);
    front[0] = fmax(front[0], rt_lately(t));        // half of the last 120 say so only after two seconds, and until then every picture of a heavier scene was late
    rt_known(t->behind, t->behinds, 0.011, &behind[0], &behind[1]);
    const double first = now + t->first;
    os_unfair_lock_unlock(&t->lock);
    const double from = fmax(first, asked + front[0]);
    return fmin(fmin(fmax(from + behind[0], fmax(first, asked + front[1]) + behind[1] + 0.001 - room), from + fmin(most, RT_MOST)), now + 0.1);
}
// And how long behind the first act, for who knows when that will be over (anti-lag.h).
static double rt_behind(struct rt *t, double room, double most)
{
    double half, bad;
    os_unfair_lock_lock(&t->lock);
    rt_known(t->behind, t->behinds, 0.011, &half, &bad);
    os_unfair_lock_unlock(&t->lock);
    return fmin(fmax(half, bad + 0.001 - room), fmin(most, RT_MOST));
}
// How long the title takes for a picture of its own, without what the window held it up for longer than the chip had work. `at`: when it called; `held`: how long it had nothing from the window then.
// With every picture, whoever makes one ahead of it: what is known of the chip's work (rt_front) has to be of now as well (rt_chip).
// `worked`: how long the chip has been busy, all in all (rt_work). A title that keeps it busy all the time is no faster than that, and what is left of it by the first rule was up to 4 ms less: at 2560x1440
// one of 34 ms a picture was taken for one of 30, and the Neural Engine had no time for what it could have done (seen in the game). Between two orders the chip has a little nothing: hence 3 % more.
struct rt_pace { double takes, was, over, every, work, worked; };
static double rt_paced(struct rt *t, struct rt_pace *p, double at, double held, double worked)
{
    const double every = at - p->was, own = every - p->over;
    if (p->was > 0 && every < 0.5) {
        const double share = p->every > 0 ? 0.1 : 1;
        p->takes += 0.3 * (fmax(0.004, own) - p->takes);
        p->every += share * (every - p->every);
        p->work += share * (worked - p->worked - p->work);
    }
    p->over = fmax(0, held - fmax(0.002, rt_front(t) - 0.004));
    p->was = at;
    p->worked = worked;
    return fmax(p->takes, fmin(p->every, 1.03 * p->work));
}
// All the time the chip was busy, whoever gave it the work: `from` to `to` for each order, as they come back. Where two were on it at once that counts once. A short one beside a long one comes back first, so
// the last times are kept and put together: without that 29 of 34 ms were left at 2560x1440 (worked out from a drive). Of so many at once, with nothing between them, there are never this many.
enum { RT_SPANS = 16 };
struct rt_work { os_unfair_lock lock; double all, from[RT_SPANS], to[RT_SPANS]; int n; };
static void rt_works(struct rt_work *w, double from, double to)
{
    if (!(from > 0) || !(to > from)) return;
    os_unfair_lock_lock(&w->lock);
    int n = 0, first = 0;
    for (int i = 0; i < w->n; i++) {
        if (w->to[i] < from || w->from[i] > to) { w->from[n] = w->from[i]; w->to[n] = w->to[i]; n++; continue; }
        w->all -= w->to[i] - w->from[i];
        from = fmin(from, w->from[i]);
        to = fmax(to, w->to[i]);
    }
    if (n == RT_SPANS) {                            // the one that is over for the longest stays counted, and that is all
        for (int i = 1; i < n; i++) if (w->to[i] < w->to[first]) first = i;
        n--;
        w->from[first] = w->from[n]; w->to[first] = w->to[n];
    }
    w->from[n] = from; w->to[n] = to;
    w->n = n + 1;
    w->all += to - from;
    os_unfair_lock_unlock(&w->lock);
}
static double rt_worked(struct rt_work *w)
{
    os_unfair_lock_lock(&w->lock);
    const double all = w->all;
    os_unfair_lock_unlock(&w->lock);
    return all;
}
// What is still to come from this step on, at the least: with less time than that nobody needs to begin.
static double rt_rest(struct rt *t, int from)
{
    double x = 0;
    os_unfair_lock_lock(&t->lock);
    for (int i = from; i <= RT_ACT2; i++) x += t->takes[i];
    os_unfair_lock_unlock(&t->lock);
    return 0.8 * x;
}
// A picture was given up by that guess alone, so nobody measured what is guessed. One long first time, as when Core ML begins, would rule out every picture behind it, for good: now it is half of that.
static void rt_doubts(struct rt *t, int from)
{
    os_unfair_lock_lock(&t->lock);
    for (int i = from; i <= RT_ACT2; i++) t->takes[i] *= 0.5;
    os_unfair_lock_unlock(&t->lock);
}
static int rt_moves(struct rt *t, int from, int to) { return atomic_compare_exchange_strong(&t->at, &from, to); }
static int rt_turns(struct rt_job *j, int from, int to) { return atomic_compare_exchange_strong(&j->is, &from, to); }

// The line every minute: what a player can send us, and what a test run is read by. The lock is held.
static void rt_line(struct rt *t, double now, char *to, size_t room)
{
    struct rt_sum *s = &t->sum;
    if (s->n + s->none) {
        const int k = s->told < RT_MINUTE ? s->told : RT_MINUTE;
        qsort(s->each, (size_t)k, sizeof *s->each, rt_less);
        const double c = s->told ? 1e3 / s->told : 0, d = s->ready ? 1e3 / s->ready : 0;
        char hurried[40] = "";
        if (s->hurried) snprintf(hurried, sizeof hurried, " (%d of them with too little time)", s->hurried);
        snprintf(to, room, "AMD Redstone over the Neural Engine (%.0f s): %d pictures, %d shown, %d late%s, %d not begun because the one before was not over; done %.2f ms after the chip began (95 of 100 within %.2f), "
                 "%.2f ms ahead of time; the graphics chip %.2f + %.2f + %.2f = %.2f ms a picture, the networks %.2f + %.2f",
                 now - s->since, s->n, s->shown, s->late, hurried, s->none, s->done * c, k ? (double)s->each[(k * 95 + 99) / 100 - 1] * 1e3 : 0.0, s->left * d,
                 s->act[0] * c, s->act[1] * c, s->act[2] * c, (s->act[0] + s->act[1] + s->act[2]) * c, s->net[0] * d, s->net[1] * d);
        t->lines++;
    }
    memset(s, 0, sizeof *s);
    s->since = now;
}

// Until when it is worth while to wait for the turn: no made picture is asked for without it, and until then the window has none to give back anyway. 0: it is free, or gone.
static double rt_until(struct rt *t)
{
    const int at = atomic_load(&t->at);
    if (at == RT_FREE || at == RT_GONE) return 0;
    os_unfair_lock_lock(&t->lock);
    const double x = t->until;
    os_unfair_lock_unlock(&t->lock);
    return x;
}
// Ahead of asking the window for its pictures, and after waiting for as long as that says. 1: the turn is free, or gone. 0: nobody can make one ahead of this picture, and a history begins with it.
// `line` gets what the log is to be told, or nothing.
static int rt_free(struct rt *t, double now, char *line, size_t room)
{
    line[0] = 0;
    const int at = atomic_load(&t->at), free = at == RT_FREE || at == RT_GONE;
    os_unfair_lock_lock(&t->lock);
    t->waits = free ? 0 : t->waits + 1;
    t->sum.none += !free;
    const int hangs = t->waits >= RT_ROW && now > t->until + RT_HANGS;
    os_unfair_lock_unlock(&t->lock);
    if (free) return 1;
    // While the chip has an act of it there is nothing to do but to wait: it writes to what the next picture needs. The Neural Engine only sees memory of its own.
    if (hangs && (rt_moves(t, RT_NET1, RT_GONE) || rt_moves(t, RT_NET2, RT_GONE)))
        snprintf(line, room, "AMD Redstone computes on the graphics chip again, for good: the Neural Engine does not come back");
    return 0;
}
// Is there time for it at the title's pace? Both networks took `needs` in Setup's test (0: nobody knows, and nobody asks), the title takes `took` for a picture. Without that they would be tried in every
// fast scene, and after three times the graphics chip would have it for good. Beside a graphics chip that is busy they take longer than in that test, on an iPhone 15 Pro twice as long: so what they took
// lately in this title counts, if that is more. While the graphics chip has it nobody measures them: that counts for a minute, later for five, and then they are tried again. It goes back a little later
// than it comes, so a title that stays about there does not go to and fro. The lock is held.
static int rt_fits(struct rt *t, double now, double needs, double took, char *line, size_t room)
{
    if (!(needs > 0)) return 1;
    if (t->needs != needs || (t->tight && now >= t->keeps)) t->nets = t->needs = needs;      // another size, or time to try again
    const double take = fmax(needs, t->nets), spare = t->late ? rs_spare_late(took) : rs_spare(took);
    const int tight = take > spare + (t->tight ? 0 : RT_OVER) || (t->tight && now < t->stays);
    if (tight != t->tight) {
        t->tight = tight;
        if (tight) {
            t->keeps = now + (t->paces < 2 ? 60 : 300);
            t->stay = t->stay > 0 && now - t->back < RT_SOON ? fmin(2 * t->stay, RT_STAYS_MOST) : RT_STAYS;
            t->stays = now + t->stay;
        } else {
            t->back = now;
            t->seen = 0;                            // what is known of the chip's work is that of the fast scene, so the next few may be late: they only say how long it takes now (rt_judge)
            t->looks = 0;
            t->row = 0;
        }
        if (t->paces++ >= RT_PACES) return !tight;
        if (!tight) snprintf(line, room, "AMD Redstone has time for the Neural Engine again: the title takes %.1f ms for a picture", took * 1e3);
        else snprintf(line, room, "AMD Redstone computes on the graphics chip for now: both networks take %.1f ms on the Neural Engine (%.1f in Setup's test), and while the title takes %.1f ms for a picture there is time for %.1f",
                      take * 1e3, needs * 1e3, took * 1e3, fmax(0, spare) * 1e3);
    }
    return !tight;
}
// With the turn free or gone, whether the next picture goes over the Neural Engine. `needs`, `took`: as for rt_fits. `line`: as above.
static int rt_takes(struct rt *t, double now, double needs, double took, char *line, size_t room)
{
    line[0] = 0;
    int yes = 0;
    os_unfair_lock_lock(&t->lock);
    if (atomic_load(&t->at) == RT_FREE && !t->never && now >= t->again && rt_fits(t, now, needs, took, line, room)) {
        if (t->again) {                             // once more. What it took then says little about now
            t->again = 0;
            t->behinds = t->seen = 0;
            memset(t->takes, 0, sizeof t->takes);
            t->looks = 0;
            t->row = 0;
            snprintf(line, room, "AMD Redstone tries the Neural Engine again");
        }
        if (!t->since) t->since = now;
        if (!t->sum.since) t->sum.since = now;
        yes = 1;
    }
    os_unfair_lock_unlock(&t->lock);
    return yes;
}
// It gets the turn: from here on the thread has it (rt_run).
static void rt_begins(struct rt *t, struct rt_job *j)
{
    os_unfair_lock_lock(&t->lock);
    t->until = j->last;
    os_unfair_lock_unlock(&t->lock);
    atomic_store(&t->at, RT_ACT0);
}

// The time is up, by a clock of its own that is set to j->last. Whoever comes first decides.
static void rt_time_is_up(struct rt_job *j, const struct rt_hands *h, void *who)
{
    if (rt_turns(j, RT_OPEN, RT_LEFT)) { h->made(who, 0); h->real(who); }       // the window has it back at once, however long the Neural Engine takes
    else if (rt_turns(j, RT_DRAWS, RT_LATE)) h->real(who);                      // the chip still draws to it
}

// A picture is through: does the next one go this way? `hurried`: it is late, but it had less time than all this takes, for the title's own work took longer than it was said to, or because it was planned too
// soon. Where the window holds nobody up (rt.late) that is no fault of the Neural Engine's, and there is time for the next one: a title that stumbled for three pictures lost the Neural Engine for five seconds,
// then for ten and for twenty (three times in a minute, seen in the game on a screen of 60). Only if a third of them are late the chip has it, for its own are never left out. The lock is held.
static void rt_judge(struct rt *t, const struct rt_job *j, int late, int hurried, const char *broken, double now, char *line, size_t room)
{
    if (t->seen > RT_LEARNS) {                        // the first few only say how long it takes
        const uint64_t all = (1ull << RT_LOOKS) - 1;
        t->looks = (t->looks << 1 | (uint64_t)late) & all;
        t->hurried = (t->hurried << 1 | (uint64_t)hurried) & all;
        if (!late) t->row = 0;
        else if (!hurried) t->row++;
    }
    const int late_ones = __builtin_popcountll(t->looks), many = late_ones > RT_SHORT ? late_ones : __builtin_popcountll(t->looks & ~t->hurried);
    if (broken) {
        t->never = 1;
        snprintf(line, room, "AMD Redstone computes on the graphics chip again, for good: the Neural Engine says: %s", broken);
        return;
    }
    if (t->row < RT_ROW && many <= RT_MANY) return;
    // What held it up is mostly over in a moment, as when the title loads: three pictures that nobody had is all there was. So a break is short, unless the one before was only a little while ago. Where
    // it is always late, it is tried less and less often, and every try costs a few made pictures and none of the title's.
    if (now - t->since > fmin(10 * t->rests, 600)) t->rests = 0;
    t->rests = fmin(t->rests > 0 ? 2 * t->rests : RT_REST, RT_LONGEST);
    t->again = now + t->rests;
    char how[64];
    if (t->row >= RT_ROW) snprintf(how, sizeof how, "%d times in a row", t->row);
    else snprintf(how, sizeof how, "%d times in %d pictures", many, RT_LOOKS);
    t->since = 0;
    snprintf(line, room, "AMD Redstone computes on the graphics chip again, for %.0f s: with the Neural Engine it was late %s (the last one was to be done after %.1f ms and took %.1f)", t->rests, how,
             (j->last - j->given) * 1e3, (j->at - j->given) * 1e3);
}

// The turn from RT_ACT0 on, by a thread that does nothing else. `line`: as above.
static void rt_run(struct rt *t, struct rt_job *j, const struct rt_hands *h, void *who, char *line, size_t room)
{
    char why[400] = "";
    const char *broken = NULL;
    double net[2] = { 0, 0 };
    int gone = 0, step = RT_ACT0;
    line[0] = 0;
    const int first = h->reached(who, 0, fmax(h->now(), j->last - rt_rest(t, RT_NET1)));
    const double begun = h->now();
    double from = begun;
    j->failed = first < 0;
    if (!first) rt_doubts(t, RT_NET1);
    if (first > 0) for (step = RT_NET1; step <= RT_ACT2; step++) {
        const int second = step == RT_NET2 || step == RT_ACT2, chip = step == RT_ACT1 || step == RT_ACT2;
        if (atomic_load(&j->is) != RT_OPEN) break;  // nothing of it is on the chip now, and nobody would see it
        if (from + rt_rest(t, step) > j->last) { rt_doubts(t, step); break; }
        if (step == RT_ACT2 && !rt_turns(j, RT_OPEN, RT_DRAWS)) break;
        if (!rt_moves(t, step - 1, step)) { gone = 1; break; }
        if (chip) {
            h->gives(who, 1 + second);
            if (h->reached(who, 1 + second, 0) < 0) { j->failed = 1; break; }
        } else if (!h->calculates(who, second, why, sizeof why)) { broken = why[0] ? why : "nothing"; break; }
        const double now = h->now();
        if (!chip) net[second] = now - from;
        os_unfair_lock_lock(&t->lock);
        t->takes[step] += (t->takes[step] ? 0.1 : 1) * (fmin(now - from, 2 * RT_MOST) - t->takes[step]);
        os_unfair_lock_unlock(&t->lock);
        from = now;
    }
    const double now = h->now();
    j->ready = step > RT_ACT2 ? now : 0;
    // One that was cut off would have taken nobody knows how long: half as much again as it had. Without that the next one would get as little time.
    j->unbegun = first <= 0;
    const double had = first > 0 ? begun : j->given;
    j->at = j->ready ? j->ready : had + 1.5 * (fmax(now, j->last) - had);
    const int shows = j->ready && now <= j->last && rt_turns(j, RT_DRAWS, RT_SHOWN);
    // What is still to be done about the two pictures, where the clock was not faster: 1 the made one, 2 the title's own, 3 both.
    const int todo = shows || rt_turns(j, RT_DRAWS, RT_LATE) || rt_turns(j, RT_OPEN, RT_LEFT) ? 3 : atomic_load(&j->is) == RT_LATE ? 1 : 0;
    if (!gone) {
        os_unfair_lock_lock(&t->lock);
        t->seen += !broken && !j->failed;
        if (!j->unseen) {
            t->sum.n++;
            t->sum.shown += shows;
            t->sum.late += !shows;
        }
        if (j->ready) {
            t->sum.ready++;
            t->sum.left += j->last - j->ready;
            t->sum.net[0] += net[0];
            t->sum.net[1] += net[1];
            t->nets += 0.05 * (fmin(net[0] + net[1], 2 * t->nets) - t->nets);       // one long picture says nothing: it counts as twice the usual at the most
        }
        const int hurried = t->late && !shows && !j->unseen && !broken && !j->failed && t->usual > 0 && (first <= 0 || j->last - begun < 1.1 * t->usual + 0.0005);
        if (j->ready) t->usual += (t->usual > 0 ? 0.1 : 1) * (j->ready - begun - t->usual);
        t->sum.hurried += hurried;
        if (!j->unseen || broken) rt_judge(t, j, !shows, hurried, broken, now, line, room);
        os_unfair_lock_unlock(&t->lock);
        // Free before the window hears of this one: the title waits for the window's pictures, and what gives one back is that this one shows or is let go. Not if it was given up meanwhile.
        for (int at = atomic_load(&t->at); at != RT_GONE && !rt_moves(t, at, RT_FREE); at = atomic_load(&t->at)) { }
    }
    if (todo & 1) h->made(who, shows);
    if (todo & 2) h->real(who);
}

// What the chip has behind the title's own began at `began`, was handed over at `given`, and the first of it takes `takes`: so long after the title's call it was through with all the title wants of it.
// The lock is held.
static void rt_waited(struct rt *t, double asked, double given, double began, double takes)
{
    const double front = began + takes - asked;
    // One that did not have to wait only says that the title's own was over by then: nothing new, unless that is sooner than it was.
    const int waited = began > given + 0.0005;
    const double before = t->fronts ? t->front[(t->fronts - 1) % RT_LATELY] : INFINITY;
    if (!waited && t->fronts < RT_LEARNS && front < before) t->fronts = 0;
    if (waited || front < before + 0.0005) t->front[t->fronts++ % RT_LATELY] = front;
}
// The same of a picture the chip made by itself. Without that nobody knows, while the chip has it, how much of what the window holds the title up is the chip's own work: a title that keeps the chip busy
// all the time was taken for one that is too fast, and the Neural Engine never had its turn again.
static void rt_chip(struct rt *t, double asked, double given, double began)
{
    os_unfair_lock_lock(&t->lock);
    rt_waited(t, asked, given, began, t->first);
    os_unfair_lock_unlock(&t->lock);
}

// All orders of a picture are back: when the chip began with the first act, and what it took for each. `line`: once a minute.
static void rt_told(struct rt *t, const struct rt_job *j, double began, const double act[3], double now, char *line, size_t room)
{
    line[0] = 0;
    os_unfair_lock_lock(&t->lock);
    if (began > 0 && act[0] > 0) {
        const double over = began + act[0];
        t->first += (t->first ? 0.1 : 1) * (act[0] - t->first);
        rt_waited(t, j->asked, j->given, began, act[0]);
        if (!j->unbegun && !j->failed && j->at > over) t->behind[t->behinds++ % RT_LATELY] = j->at - over;
    }
    struct rt_sum *s = &t->sum;
    if (j->ready && began > 0) {
        if (s->told < RT_MINUTE) s->each[s->told] = (float)(j->ready - began);
        s->told++;
        s->done += j->ready - began;
        for (int i = 0; i < 3; i++) s->act[i] += act[i];
    }
    if (now - s->since >= (t->lines ? 60 : RT_FIRST_LINE) || !t->since) rt_line(t, now, line, room);         // or it has just gone back to the chip
    os_unfair_lock_unlock(&t->lock);
}
