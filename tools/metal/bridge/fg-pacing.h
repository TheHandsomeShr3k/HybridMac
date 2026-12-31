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
// The same is so with one of them where two pictures fill the screen: at 60 pictures a second on a screen of 120, or at 30 on one of 60. There was no plan for that. Both were shown at once, one behind the other,
// so the window held the title up, or, where it cannot (fg-late.h), they queued up until there was no texture left: at 60 a second the real one showed 65 ms after the call. And at 35 a second on a screen of
// 60 they stood for one of its pictures or for two as it happened. Now those have a row as well (FGPlan.any), of one made picture or, where the next real one is due already, of none.
//
// All times are seconds on the clock of mach_absolute_time, as presentedTime, GPUEndTime and presentDrawable:atTime: have them.
#pragma once
#include <math.h>
#include <string.h>

enum { PLAN_MOST = 3, PLAN_SHOWS = 32 };         // so many made pictures ahead of a real one at the most; and of so many pictures it is kept when they showed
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
    int coarse, odd, rough;     // for so many pairs more only whole `least` count (below 0: since so many it is tried again); how often a fine step was not done; and for how many pairs it was left alone then
    int late, moved;            // how many made ones in a row were not there in time; and how many real ones showed at another time than the window's
    double shift_seen;          // by so much
    int drops;                  // how many made ones were left out in vain since rows of one show later than planned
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
    double comes; int brief;    // how far apart its pictures come over as long, whatever they waited for; and how many of them in a row came much sooner
    int known;                  // how many pairs with one made picture showed when they were to: the screen is learned with those, where there is room to tell what is whose doing
    int missed, push; unsigned freed;           // how often of late a real one showed after its time; whether the next pair leaves out one made picture for that, and the last one that did
    double longer[2]; int longer_n[2];          // since the log last said so: by how much the way was taken to be longer, and how often. For one that was late by itself, and for ten that were late after all
    int anew, at_once;          // and how often that was too often since the log last said so: the row began anew, or all showed at once for ten seconds
    double rose, stay, more;    // since when there are more of them, how long they stayed fewer the last time, and when there may be more again
    double end, real;           // when the last real one was due, and on which picture of the screen that was
    double spare;               // so long ahead of its time the first made one is to be done
    double slim;                // so much time the last one had that was late by itself, of several the least
    double firm, low;           // until then the way from the chip to the screen is not taken to be shorter: it was not, the last time. And the shortest it was of late while they showed after their time
    int placed;                 // the last real one that was seen showed when it was to, but for whole pictures of the screen
    int bare;                   // so many of the title's in a row have no made one ahead of them: there is no room for one on the screen
    // Where the screen does other than macOS says (plan_learns)
    double says_fine, says_least;               // what macOS says, while the plan goes by what was seen (says_least 0: it goes by that)
    double shows[PLAN_SHOWS]; unsigned shows_n; // when the last ones showed, made and real
    int fits, unsure, finer;                    // as `known`, with any number of made ones; for how many pairs it was not enough; and how often of late the screen was not as it was seen to be
    double learn, rests;                        // when to look again, or since when it goes by what was seen; and how long it was left alone the last time
    int any, row;               // a made picture can be of any time between the two real ones: so there are rows of one as well, where two pictures fill the screen. And for how many the last pair had a row (0: it had none)
} FGPlan;
typedef struct {
    double called, held, ready; // the call, how long it waited for the window's pictures, and when the graphics chip was done
    double made, real;          // when the two should show
    double step, shift;         // what they were planned with
    double clock, before;       // how far the title's clock went for this pair, about, and when the real one ahead of it showed
    double shown_made, shown_real;
    int planned, alone;         // alone: without a made picture
    int learned;                // it goes by what the screen was seen to do
    unsigned nr; double guess_call, guess_chip; // which pair it is, and when the chip will be done with it, guessed from the call and from its pace (0: none)
    int by_chip; double given, begun;           // the second one counted; and when the pair was handed to the chip, and begun
    // With more than one made picture ahead of the real one: how many were asked for (told ahead of plan_pair; 0: one, and none of this counts; 1: it may be a row of one), how many of them are to show, when, how far each is
    // between the two real ones (0 to 1), and when it showed (0: never). `made` is the first one's time then.
    // `row`: this is how it was planned. There may be one of them then, or none.
    int many, n, row; double at[PLAN_MOST], part[PLAN_MOST], was[PLAN_MOST];
    // The first of them may be made without the networks (redstone-times.h), and then it is there long before the others: at `early`, told ahead of plan_pair (0: it waits like them). Where that is of use
    // the plan says so (quick), and `soon` is when it was done.
    double early, soon; int quick;
    // When the window had something to draw to for each of them, and behind those for the real one (fg-late.h; 0: nobody says). While pictures queue up that is later than when they were done, and it is no part of the way.
    double got[PLAN_MOST + 1];
    double soonest, way, room;  // of a row, for the log: when the plan took the first one that waits for the networks to show at the soonest, the way in that, and from when on the screen had room behind the real one ahead
} FGPair;
enum { PLAN_COARSE = 90, PLAN_AGAIN = 12, PLAN_UNSURE = 60, PLAN_FINER = 8 };
// It does not do fine steps after all, for now. Tried again after a while, and each time in vain costs a few late pictures: so after twice as long the next time, up to 15 to 30 seconds.
static void plan_coarse(FGPlan *s)
{
    s->rough = s->rough && s->coarse > -PLAN_AGAIN ? (int)fmin(2 * s->rough, 10 * PLAN_COARSE) : PLAN_COARSE;
    s->coarse = s->rough;
    s->odd = 0;
}
#define PLAN_DONE 0.0005        // sooner after the chip is done than this a screen that waits for it shows nothing: 0.96 ms was the least of 16,000 on an M5 Pro
#define PLAN_SPARE 0.0025       // and so long before its time a picture is to be done on one that does not
#define PLAN_OWN 0.004          // where the next pair waits for nothing (FGPlan.own) there is room to show both much later. That much of it is taken for even gaps, as there was before: it all adds to what the player waits

#define PLAN_PROBES 0.55        // of a step ahead of its time a picture is asked for where the steps were learned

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
enum { PLAN_BRIEF = 8 };        // and so many have to come one right behind the other before there are fewer for that. With five a title that goes from 30 to 45 a second and back changes with it (worked out)
#define PLAN_JOINS 0.06         // of a picture of the screen may be missing for one made picture more, and
#define PLAN_STAYS 0.25         // so much for one that is there already: between the two it stays as it is
// As plan_two, with more than one made picture ahead of the real one where the title leaves room for them: how many. A title that stays about there would go to and fro, and each time would be seen; so
// there are fewer at once, and more only after a while, twice as long each time it went back within half a minute.
static double plan_pace(const FGPlan *s) { return s->took < 0.8 * s->mean ? s->took : fmax(s->mean, s->limit); }
// The player's own limit asks for no more than what the screen shows each picture for anyway.
static int plan_free(const FGPlan *s) { return s->cap < 1.001 * s->least; }
// For what is there already it counts how often pictures come. What the title takes by itself is much less for a while where it was held longer than the plan knows a reason for, as behind a picture that took long, and
// for each such time there was one made picture for seconds. A title that really is that much faster is no trouble in the meantime: a row has no more than there is room for (plan_row). But it knows nothing of the
// player's limit.
static double plan_steady(const FGPlan *s) { return s->brief < PLAN_BRIEF && plan_free(s) ? fmax(s->comes, s->limit) : plan_pace(s); }
// A screen with steps needs none of that. A row that fills it has as many made pictures as there is room for until the title's next one, and that may be another number each time (plan_row): at 31 a second on a screen of
// 120 it is three, three, three and two. Each picture of the screen is a new one then, at its own time, and nobody sees a change. So `most` of them are asked for as soon as two leave next to nothing of the screen unused, and that
// is so until there is room for little more than one. Only where the player wants fewer pictures than the screen shows their number has to be the same each time.
#define PLAN_BEGINS 2.75        // pictures of the screen for one of the title's: where there is less there is no plan for one made picture either, and nobody learns how the screen is
#define PLAN_LEAVES 2.6
static int plan_fills(const FGPlan *s) { return s->fine > 0 && plan_free(s); }
// Whether the title leaves room on the screen for so many made pictures and its own, each standing for `stands` at the least (and for a picture of the screen's anyway).
static int plan_fits(const FGPlan *s, int made, double stands)
{
    const int there = made <= s->many;
    if (plan_fills(s)) return (there ? plan_steady(s) : plan_pace(s)) >= (there ? PLAN_LEAVES : PLAN_BEGINS) * s->least;
    return (there ? plan_steady(s) : plan_pace(s)) >= (made + 1 - (there ? PLAN_STAYS : PLAN_JOINS)) * fmax(s->least, stands);
}
static int plan_many(FGPlan *s, double now)
{
    const int two = plan_two(s, now);
    if (s->most < 2 || !s->own) { s->many = s->known = 0; return two; }
    int many = two;
    if (two && s->known >= PLAN_KNOWN) while (many < s->most && many < PLAN_MOST && plan_fits(s, many + 1, s->cap)) many++;
    if (many < s->many) {
        s->stay = s->rose && now - s->rose < 30 ? fmin(fmax(2 * s->stay, 2), 60) : 2;       // the first time as well: twice nothing is nothing
        s->more = now + s->stay;
    } else if (many > s->many && many > 1) {
        if (now < s->more) many = s->many > 1 ? s->many : 1;
        else s->rose = now;
    }
    return s->many = many;
}

// A title as fast as the screen fills it by itself. The window held such a title up, for it has no more than three pictures. With textures of the bridge's own (own) nothing does, and the title runs ahead until those are
// used up: at 60 a second on a screen of 60 its pictures show 131 ms after the call, not 48 (worked out). So then it has to be held as by the window (fl_lets).
static int plan_bare(const FGPlan *s) { return s->own && s->bare > 2 && s->took < 1.08 * s->least; }

// Why there is one made picture ahead of each real one where more were asked for, for the log. NULL: there are more or none, or nobody asked.
static const char *plan_why(const FGPlan *s, double now)
{
    if (s->most < 2 || !s->own || s->many != 1) return NULL;
    if (s->known < PLAN_KNOWN) return "the plan is not sure of this screen yet";
    if (!plan_fits(s, 2, 0)) return "the title is too fast for more on this screen";
    if (!plan_fits(s, 2, s->cap)) return "the player's limit of pictures shown has no room for more";
    return now < s->more ? "there were fewer a moment ago, and each change is seen" : NULL;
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
// only trembles leaves it where it is. What is late by more than a quarter of what lies between two moves it at once, and where there is only one made picture whatever is late at all, for the next ones would be
// as late; and so does what is far too early, behind something that took long. On the screen's raster it takes the next
// picture, not the nearest: with the nearest the first made one would be too late for half of all titles. And there it stays for as long as that is about right, for each change is seen.
//
// How far each is between the two real ones goes by when it shows, not by its number: where the screen's raster moves it, what is seen moves with it.
static int plan_row(FGPlan *s, FGPair *p, double took, double soonest)
{
    p->row = 1;
    const double first = p->early > 0 && p->many > 1 ? fmin(p->early + s->way, soonest) : soonest;           // the only one is worth the networks
    // Where they fill the screen the real one goes by whole pictures of it: moved by half of one, a made one would have to go.
    const double gap = took / (p->many + 1), least = s->least, fine = p->step, step = p->step = fine > 0 && gap < 1.2 * least ? least : fine;
    if (!(s->spare > 0)) s->spare = 0.002;
    // Pictures that had no plan lie between this and the last one, as while the Neural Engine is still at one, or the title took long: then it is as many further.
    double end = s->end && s->due ? s->end + (s->clock > 1.5 * took ? round(s->clock / took) * took : took) : 0;
    // Of a row that fills the screen the first shows one picture of the screen after the last real one. That is nearer to the next one than so many gaps where there is not always room for all of them, and with it the
    // real one stays where it was, however many this row has. `took` may be short of the title's pace, and there each ms of that is one the first is late by: so how often its pictures come counts as well.
    const int fills = p->many > 1 && plan_fills(s) && gap < 1.2 * least;
    const double each = fmax(took, fmin(s->comes, 1.15 * took)), stands = fmax(each / (p->many + 1), least);
    const double slack = fills ? end - each + fmin(stands - first, 2 * stands - soonest) : fmin(end - p->many * gap - first, end - (p->many - 1) * gap - soonest);
    const int anew = !end || s->before != p->many;
    if (anew) end += s->spare - slack;
    else if (slack < (p->many > 1 ? -0.25 * gap : 0)) end -= slack;
    else if (slack > s->spare + 0.004) end -= slack - s->spare - 0.004;
    else end -= 0.25 * (slack - s->spare);
    double real = end;
    if (step > 0) {
        // With a screen that is taken to do whole pictures only the row goes by where the last real one was seen, and that was planned two rows ago. On one that does half ones after all each of two rows kept to a raster of its own
        // then, half a picture beside the other's, and every other row had one made picture less. So where that one showed as planned the raster is the one of the row before.
        const double raster = fills && s->placed ? fmin(fine, s->fine) : fine;
        const double loose = fmin(0.25 * step, 0.0015), base = s->seen + round((s->real - s->seen) / raster) * raster;
        if (anew) real = s->seen + ceil((end - s->seen) / fine - 0.05) * fine;
        else {
            real = base + round((end + s->off - base) / step) * step;
            while (real < end - loose) real += step;
            while (real > end + step + loose) real -= step;
        }
    }
    s->off = real - end;
    // What lies between: one made picture less if the last ones showed late, so that the screen gets back to its time.
    double from = s->due && s->real > real - 3 * took && s->real < real - 0.6 * least ? s->real : real - took;
    // A screen without steps: where they just about fill it the real one waits a little sooner than that a made one is left out.
    const double full = from + (p->many + 1) * least;
    if (!(step > 0) && real < full && full < end + 0.35 * least) real = full;
    int fit = (int)floor((real - from) / least + 0.15) - 1;
    if (s->push && (fit > 0 || p->many > 1)) { fit = (fit < p->many ? fit : p->many) - 1; s->push = 0; s->freed = p->nr; }       // of none there is none to leave out: the next one then
    if (fit > p->many) fit = p->many;
    if (fit < 1 && p->many < 2) fit = 0;        // two real ones in a row
    else if (fit < 1) { fit = 1; if (real < from + 2 * least) { s->off += from + 2 * least - real; real = from + 2 * least; } }
    // Evenly between the two. One that is not there by then shows as soon as it is, and those behind it come closer together, or are one less where the screen has no room for that.
    double last = from, base = from;
    int late = 0, k = 0, of = fit + 1;
    p->n = p->quick = 0;
    for (int left = fit; left > 0; left--) {
        const double even = base - from + (real - base) * ++k / of, early = fmax(0.1 * step, 0.0003);
        double at = fmin(fmax(from + (step > 0 ? round(even / step) * step : even), last + least), real - left * least);
        // One that does without the networks is a little less sharp, and one that comes too late is not there at all: so the first waits for them only where there is time to spare.
        const int quick = !p->n && first < soonest && at < soonest + s->spare;
        const double there = (quick ? first : soonest) - early;
        if (at < there) {
            at = from + (step > 0 ? ceil((there - from) / step) * step : there + early - from);
            const int fits = (int)floor((real - at) / least + 0.15);
            if (fits < left) { late++; left = fits; }
            if (left < 1) {                         // the window will know whether that is so: it leaves out what is not there
                if (p->n || real < from + 1.85 * least) break;
                at = real - least;
                left = 1;
            }
            base = at;
            k = 0;
            of = left;
        }
        last = at;
        const double part = (at - from) / (real - from);
        if (quick) p->quick = 1;
        p->at[p->n] = at;
        p->part[p->n++] = fabs(part - 0.5) < 0.03 ? 0.5 : fmin(fmax(part, 0.08), 0.92);         // the one in the middle is there already, and so near to it nobody sees a difference
    }
    s->spare = late ? fmin(PLAN_OWN, s->spare + 0.0005) : fmax(0.001, s->spare - (p->many < 2 ? 0.000005 : 0.00002));       // one that is late is all a row of one has
    p->soonest = soonest;
    p->way = s->way;
    p->room = from + least;
    s->before = p->many;
    s->end = end;
    s->due = end - 0.5 * took;                  // for a plan of one made picture after this one
    s->real = p->real = real;
    p->made = p->n ? p->at[0] : real;
    s->bare = p->n ? 0 : s->bare + 1;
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
        s->brief = called - s->called < 0.8 * s->comes ? s->brief + 1 : 0;
        s->comes += s->comes > 0 ? 0.05 * (fmin(called - s->called, 2 * s->comes) - s->comes) : called - s->called;
    }
    p->nr = ++s->nr;
    p->clock = s->clock;
    s->clock = s->called ? called - s->called : 0;
    s->called = p->called = called;
    s->held = held;
    s->over = over;
    p->held = held;
    p->shift = s->shift;
    p->learned = s->says_least > 0;
    p->alone = alone;
    p->planned = p->row = 0;
    if (alone) { s->due = 0; s->full = 0; s->bare++; return 0; }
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
    if (s->coarse > -PLAN_AGAIN) s->coarse--;
    // From when the real one shows until the next made one can: the window gives a picture back, the pair is made, and it goes to the screen
    const double room = s->own ? 0.001 : s->need + fmax(0, fmin(s->way + s->back, 0.0045)) + 0.001 + 0.25 * step;
    // A picture shown at a time of its own gives the one ahead back later than one shown at once. On a screen of 60 that can hold a title at three of its pictures, which
    // cannot be halved anyway, while the graphics chip has nothing to do for part of each.
    // One of them has a row only where two pictures fill the screen or there is not even room for them. With a little more room two at once are as even on a screen with steps, and sooner; without steps they are not.
    const int had = s->row, fills = p->many == 1 && s->own && s->any && called >= s->loose && plan_pace(s) < (step > 0 ? had == 1 ? 2.03 : 2.015 : 2.75) * s->least;
    s->row = 0;
    if (p->many > 1 || fills) {
        if (s->seen && !s->until) {
            s->row = p->many;
            return plan_row(s, p, took, (chip ? p->guess_chip : p->guess_call) + s->way);
        }
        p->many = 1;
    }
    s->bare = 0;
    if (!s->own && s->idle >= 8 && s->least > 0.012 && s->fine > s->least * 0.9 && took < 3.3 * s->least) { s->loose = called + 10; s->idle = 0; }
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
static double plan_ask(const FGPair *p, double at) { return at - p->shift - (p->learned ? PLAN_PROBES : 0.25) * p->step; }

// How long made picture `i` took from when it was done, and the window had room for it, until it showed. 1: nobody knows. PLAN_MOST: the real one.
static double plan_gap(const FGPair *p, int i)
{
    const double done = p->quick && !i ? p->soon : p->ready, was = i < PLAN_MOST ? p->was[i] : p->shown_real;
    return was > 0 && done > 0 ? was - fmax(done, p->got[i]) : 1;
}
// Where the time from when the made picture of a row was done to when it showed comes from, s, for the log. Together they are all of it: `guess`: it was done sooner than the plan thought; `way`: what the plan took
// for the way to the screen; `screen`: the real one ahead of it was planned so late that there was no room sooner; `slack`: the plan let it wait although there was; `off`: it showed later than planned.
typedef struct { int known; double guess, way, screen, slack, off; } PlanParts;
static PlanParts plan_parts(const FGPair *p)
{
    if (!p->row || p->n < 1 || p->quick || !(p->was[0] > 0) || !(p->ready > 0)) return (PlanParts){ .known = 0 };
    const double screen = fmax(0, fmin(p->at[0], p->room) - p->soonest);
    return (PlanParts){ 1, p->soonest - p->way - p->ready, p->way, screen, p->at[0] - p->soonest - screen, p->was[0] - p->at[0] };
}
// A row of made pictures and the real one behind them were on the screen.
static void plan_row_shown(FGPlan *s, const FGPair *p, double before)
{
    const double half = p->step > 0 ? 0.6 * (s->coarse <= 0 && s->fine < s->least * 0.9 ? s->fine : p->step) : 0.2 * s->least, later = p->shown_real - p->real;
    int first = p->n ? -1 : 0, shown = 0;           // with none of them there is none to be late
    for (int i = p->n - 1; i >= 0; i--) if (p->was[i] > 0) { first = i; shown++; }
    // With one ahead that did without the networks there are two that may have too little time: that one, and the first that waited for them.
    const int second = p->quick && !first && p->n > 1;
    if (first || (second && !(p->was[1] > 0))) {    // it came too late for the window (fg-late.h), or the way was taken to be longer than it is: nothing else would say so
        s->spare = fmin(PLAN_OWN, s->spare + 0.0005);
        s->way = fmax(0, s->way - 0.0001);
    }
    // Late by itself, for the screen had nothing new to show just ahead of it: it was done later than the plan took it to be, or the way is longer. Right behind another it had to wait for that.
    const double alone = 1.2 * s->least;
    const int late = p->n && first >= 0 && p->was[first] - before > alone && p->was[first] - p->at[first] > half ? first :
                     second && p->was[1] - p->was[0] > alone && p->was[1] - p->at[1] > half ? 1 : -1;
    if (late >= 0) {
        s->spare = fmin(PLAN_OWN, s->spare + 0.0005);
        // So much time it had (`had`). A screen that misses one of its pictures in a hundred makes one late every second or two, by itself, and the way is no longer for it: where this had far more time than the way
        // takes, or one of the next is in time with less (below), it was that. The way is longer when nothing speaks against it twice within ten pairs, and with more than one, where such a screen has more to miss,
        // three times. And all of it is the screen's doing where fine steps are only just tried again.
        const double had = plan_gap(p, late) - p->was[late] + fmax(p->at[late], (late ? p->was[0] : before) + s->least), own = p->was[late] - p->at[late] - fmax(0, (late ? p->was[0] : before) + s->least - p->at[late]);
        const int odds = had - s->way > 0.008 + (p->step > 0 ? p->step : 0.25 * s->least);
        if (!odds && s->late > (p->many < 2 ? 0 : 10) && !(s->rough && s->coarse <= 0 && s->coarse > -PLAN_AGAIN)) {
            const double more = fmax(0, fmin(3 * s->least, had + fmin(own, p->step > 0 ? p->step : s->least) - half) - s->way);
            s->way += 0.5 * more;
            if (more > 0) { s->longer[0] += 0.5 * more; s->longer_n[0]++; }
            if (p->many < 2 && more > 0.002) s->missed = 0;         // those were with a way that was too short
            if (more < half) s->firm = p->called + 60;          // not where it was much more: something else was on the way as well
        }
        if (!odds) {
            s->slim = s->late > 0 ? fmin(s->slim, had) : had;
            s->late = s->late > 0 ? 20 : 10;
        }
    } else if (s->late > 0) s->late--;
    // A row that fills the screen goes by whole pictures of it, but behind one that did not it may stand half of one beside those of a window. Then all of it shows that much later than planned, for good. Where
    // the screen really is behind one made picture less brings the real one back to its time, and here it does not.
    if (p->many > 1 && p->nr == s->freed && s->coarse <= 0 && s->fine < s->least * 0.9 && p->step > s->least * 0.9 && fabs(later - round(later / s->least) * s->least) > s->least * 0.25) plan_coarse(s);
    // Half a picture of the screen's off: it does whole ones only for now, and the row stands between them. A row of whole ones is off by that when its first had too little time, and right again at once; not so
    // a row of one where the window shows all of it later than asked for.
    const double odd_step = p->many < 2 ? s->fine : p->step;
    if (odd_step > 0 && odd_step < s->least * 0.9 && s->coarse <= 0) {
        int odd = 0;
        for (int i = 0; i <= p->n; i++) {
            const double at = i < p->n ? p->was[i] - p->at[i] : later;
            odd |= (i == p->n || p->was[i] > 0) && fabs(at - round(at / s->least) * s->least) > s->least * 0.25;
        }
        if (odd && ++s->odd >= 3) plan_coarse(s);
        if (odd) return;
        if (s->odd > 0) s->odd--;
    }
    // Rows of one are planned without the usual plan ahead of them, which learns how much later than asked for a window shows everything while others draw on the same screen. So that is learned here: it is still as
    // late when one was left out for it, and longer than a picture is under way. And when a second one was: behind others that wait ahead of it, it shows just as late, and where they fill the screen for good. Taken
    // for the window's doing that cost a picture of the screen's more from the call to the screen, and the Neural Engine its time.
    const int waits = later > half && (s->push || p->nr < s->freed);            // one is left out for it, and nobody can tell yet whether that helps
    if (p->many < 2) {
        const double whole = round(later / s->least) * s->least, shift = fmin(3 * s->least, fmax(0, p->shift + whole));
        if (fabs(later) <= half) s->drops = 0;
        if (waits || (later > half && s->drops < 2)) {
            if (!waits) { s->push = 1; s->drops++; }
            s->moved = 0;
        } else if (fabs(later - whole) < 0.25 * s->least && fabs(shift - s->shift) > 0.001) {
            if (fabs(shift - s->shift_seen) > 0.001) s->moved = 0;
            s->shift_seen = shift;
            if (++s->moved >= 6) { s->shift = shift; s->moved = s->missed = s->push = s->drops = 0; }
        } else s->moved = 0;
        if (fabs(p->shift - s->shift) > 0.001) return;           // asked for before that was known
    }
    if (later > half || 2 * shown < p->n) {
        // The screen is behind by a picture. Where they fill it that stays so until there is one less.
        // It is told once: the rows that were planned before anybody knew show late as well, for the same picture.
        if (p->many > 1 && later > half && p->nr > s->freed) s->push = 1;
        const double gap = plan_gap(p, p->n && first >= 0 ? first : PLAN_MOST);
        s->low = s->missed ? fmin(s->low, gap) : gap;
        if (!waits && ++s->missed >= PLAN_MISSES) {
            s->missed = s->known = s->push = s->fits = 0;
            s->unsure = PLAN_UNSURE;                    // the screen may do other than macOS says: it is looked into at once
            // One less did not help: it is not behind, it takes that long. Is the way as long as that already it does as it likes: at once for a while.
            if (p->many < 2 && s->low - half > s->way + 0.001 && s->low < 4 * s->least) { s->longer[1] += s->low - half - s->way; s->longer_n[1]++; s->way = s->low - half; }
            // Not so where two are more than the screen shows: at once they would queue up, a picture of it later each second. There the row begins anew.
            // On a screen without steps nothing ever makes up for what is late, so there it needs a little to spare: with 30 on one of 40 to 60 the ten seconds were spent 60 ms late. sashalikesplanes
            // worked that out from this code, and that the row should begin anew here as well (issue 141).
            else if (p->many < 2 && plan_pace(s) < (p->step > 0 ? 1.995 : 2.1) * s->least) { s->due = 0; s->anew++; }
            else if (p->many < 2) { s->loose = p->called + 10; s->at_once++; }
        }
        return;
    }
    if (s->missed > 0) s->missed--;
    if (!p->n) return;
    double gap = plan_gap(p, first);
    if (p->quick && !first) for (int i = 1; i < p->n; i++) if (p->was[i] > 0) { gap = fmin(gap, plan_gap(p, i)); break; }      // the first of those that waited for the networks
    if (s->late > 0 && gap < s->slim) s->late = 0;
    // Whether less would do is tried a little at a time, until it does not; that costs two late pictures, so it is then left alone for a minute.
    if (gap > PLAN_DONE) s->way = fmax(s->blind ? PLAN_SPARE : 0, fmin(s->way, gap) - (s->blind ? 0.000002 : p->called < s->firm ? 0 : 0.00001));
}
// A screen does not always do what macOS says of it. One that was set to 48 to 150 pictures a second, "at any time", showed each of them 2.8 ms beside its time on average, for 95 seconds (the log of an M4 with a
// screen of its own). The same comes out for one that goes on at 120 a second in fixed steps all the while (worked out). A MacBook that saves power may be another: 120 said and 60 shown (supposed, no log has it).
// The plan was never sure of such a screen, and so three or four pictures were two for as long as the game ran.
//
// So when it has not been sure for PLAN_UNSURE pairs, or gave up a row, it looks at when the last pictures showed: the longest step of which all of them are apart by whole numbers is what the screen does. The plan goes
// by that then, and each picture is asked for more than half a step ahead of its time. A screen with these steps shows none sooner for that. One that has finer ones after all does, and then macOS is believed again:
// four pictures after the player turns the saving off.
#define PLAN_SLOWEST (1 / 47.0) // no screen is taken to be slower than that: pictures of a slow title are as far apart by themselves
static double plan_steps(const FGPlan *s, double least)
{
    double gap[PLAN_SHOWS], low[5] = { 1, 1, 1, 1, 1 }, best = 0;
    int n = 0;
    for (unsigned i = s->shows_n > PLAN_SHOWS ? s->shows_n - PLAN_SHOWS + 1 : 1; i < s->shows_n; i++) {
        const double g = s->shows[i % PLAN_SHOWS] - s->shows[(i - 1) % PLAN_SHOWS];
        if (!(g > 0.9 * least && g < 0.2)) continue;
        gap[n++] = g;
        for (int k = 0; k < 5; k++) if (g < low[k]) { memmove(low + k + 1, low + k, sizeof *low * (size_t)(4 - k)); low[k] = g; break; }
    }
    if (n < PLAN_SHOWS / 2) return 0;
    for (int k = 0; k < 5; k++) for (int of = 1; low[k] < 1 && low[k] / of > 0.98 * least; of++) {
        double step = low[k] / of;
        int good = 0;
        for (int again = 0; again < 3; again++) {               // the step from one gap, then from all that go by it
            double sum = 0, many = 0;
            good = 0;
            for (int i = 0; i < n; i++) {
                const double times = round(gap[i] / step);
                if (times < 1 || fabs(gap[i] - times * step) > 0.0004) continue;
                sum += gap[i];
                many += times;
                good++;
            }
            if (good < n * 0.88) break;
            step = sum / many;
        }
        if (good >= n * 0.88 && step > best && step < PLAN_SLOWEST) best = step;
    }
    return best;
}
static void plan_goes_by(FGPlan *s, double least, double fine)
{
    s->least = least;
    s->fine = fine;
    s->way = least * 0.5;
    s->due = s->end = s->shift = s->shift_seen = s->off = s->firm = 0;
    s->known = s->coarse = s->odd = s->rough = s->moved = s->missed = s->push = s->late = s->before = s->fits = s->unsure = s->finer = 0;
}
static void plan_learns(FGPlan *s, const FGPair *p)
{
    double at[PLAN_MOST + 1];
    int n = 0, off = 0;
    if (p->row) for (int i = 0; i < p->n; i++) at[n++] = p->was[i];
    else if (!p->alone) at[n++] = p->shown_made;
    at[n++] = p->shown_real;
    for (int i = 0; i < n; i++) {
        const double last = s->shows_n ? s->shows[(s->shows_n - 1) % PLAN_SHOWS] : 0, gap = at[i] - last;
        if (!(gap > 0)) continue;                   // that one never showed
        if (gap > 0.2) s->shows_n = 0;
        else off |= fabs(gap - round(gap / s->least) * s->least) > 0.15 * s->least;
        s->shows[s->shows_n++ % PLAN_SHOWS] = at[i];
    }
    if (s->says_least > 0) {
        // Ahead of its time, or not by whole steps from the one before: the screen has finer ones after all.
        off |= p->planned && p->learned && p->shown_real < p->real - 0.2 * p->step;
        s->finer = off ? s->finer + 2 : s->finer > 0 ? s->finer - 1 : 0;
        if (s->finer < PLAN_FINER) return;
        s->rests = p->called - s->learn > 60 ? 10 : fmin(160, 2 * s->rests);
        s->learn = p->called + s->rests;
        const double least = s->says_least;
        s->says_least = 0;
        plan_goes_by(s, least, s->says_fine);
        return;
    }
    // Only where it can be told whose doing it is: where a row fills the screen, one that is late pushes all behind it. Real ones by themselves are as far apart as the title makes them. And only where there may be
    // more than one made picture, or a row of one: with the window's own three pictures (own is 0) nothing hangs on it, and a title of 30 on a screen of 120 has every picture 16.7 ms behind the one before, as on a slower one.
    if (p->row || p->alone || !s->own) return;
    const double near = fmax(0.0015, 0.6 * p->step);
    const int good = p->planned && fabs(p->shown_real - p->real) < near && fabs(p->shown_made - p->made) < near;
    s->fits = good ? (s->fits < 2 * PLAN_KNOWN ? s->fits + 1 : s->fits) : s->fits > 2 ? s->fits - 2 : 0;
    s->unsure = s->fits < PLAN_KNOWN ? s->unsure + 1 : 0;
    // Where the last ones were in time it is about to be sure: then the screen does as it says, whatever was before.
    if (s->unsure < PLAN_UNSURE || p->called < s->learn || s->fits > PLAN_KNOWN / 3) return;
    s->unsure = 0;
    const double step = plan_steps(s, s->least);
    if (!(step > 0) || (s->fine > 0 && step < 1.015 * s->least)) return;       // none, or as macOS says
    // Pictures that all stand for the shortest time macOS names say nothing about steps: the screen may just be full.
    if (step < 1.015 * s->least) {
        int more = 0;
        for (unsigned i = s->shows_n > PLAN_SHOWS ? s->shows_n - PLAN_SHOWS + 1 : 1; i < s->shows_n; i++) more += s->shows[i % PLAN_SHOWS] - s->shows[(i - 1) % PLAN_SHOWS] > 1.5 * step;
        if (more < 4) return;
    }
    if (!(s->rests > 0)) s->rests = 5;
    s->learn = p->called;
    s->says_least = s->least;
    s->says_fine = s->fine;
    plan_goes_by(s, step, step);
}
// All of it was on the screen.
static void plan_shown(FGPlan *s, const FGPair *p)
{
    plan_learns(s, p);
    const double before = s->seen, had = p->called + p->held, back = had - before;
    s->done += 0.1 * (p->ready - p->called - s->done);
    s->seen = p->shown_real;
    s->placed = p->planned && fabs(p->shown_real - p->real - round((p->shown_real - p->real) / s->least) * s->least) < 0.25 * s->least;
    if (p->alone) {
        const double took = p->shown_real - p->ready;
        if (++s->alone <= 3) s->slow = fmax(s->slow, took);
        else s->calm = took < s->slow * 0.6 ? s->calm + 1 : 0;
        return;
    }
    if (p->row) { plan_row_shown(s, p, before); return; }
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
    const double gap = p->shown_made - fmax(p->ready, p->got[0]);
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
        if (fabs(later - whole) > s->least * 0.25) { if (++s->odd >= 3) plan_coarse(s); return; }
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
