#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# tools/metal/bridge/redstone-turn.h without a graphics chip, a Neural Engine or a window: every way a made picture can come to its end, by a clock of the test's own, and then ten thousand pictures
# with a thread for each part and times by chance, once more under ThreadSanitizer. What has to hold: the title's own picture is named to the window exactly once and never behind its time, a made one
# never behind it, nothing is handed to the chip for a picture that was given up, and nobody works in the buffers while another one does.
set -eu
here="$(cd "$(dirname "$0")/../../metal/bridge" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/winmac-redstone-turn.XXXXXX")"
trap 'rm -r "$work"' EXIT
cat > "$work/test.c" <<'C'
#include "redstone-turn.h"
#include <dispatch/dispatch.h>
#include <pthread.h>
#include <time.h>
#include <unistd.h>
static int bad, checked;
#define IS(x, ...) do { checked++; if (!(x)) { if (bad++ < 20) { printf("not so (line %d): ", __LINE__); printf(__VA_ARGS__); printf("\n"); } } } while (0)

// ---- One after the other, by a clock that only goes when somebody says so -----------------------------------------------------
static struct rt t;
static struct rt_job j;
static double now_is, takes[5];                     // act 0, network 1, act 1, network 2, act 2
static int loses, says_no, hangs, up_said;          // the act that the chip loses (-1: none), the network that fails, and the one that hangs
static char told[4000], line[1000];
static double shown_at, real_at;
static double title;                                // the chip is with the title's own picture for so long behind the call: act 0 waits for that. With this the turn is told how long everything took (rt_told)
static int unseen;                                  // none of what is made is to show
static int tells;
static void tell(const char *what) { snprintf(told + strlen(told), sizeof told - strlen(told), "%s%s", told[0] ? " " : "", what); }
static int away;                                    // the step in which the thread is held up behind its look at the clock, for longer than anybody waits for it: the title goes on meanwhile
static double s_now(void)
{
    const double looked = now_is;
    if (away && atomic_load(&t.at) == away) {
        away = 0;
        now_is = j.last + RT_HANGS + 0.001;
        for (int i = 0; i < RT_ROW; i++) IS(!rt_free(&t, now_is, line, sizeof line), "it is not free");
        IS(strstr(line, "does not come back") && atomic_load(&t.at) == RT_GONE, "the title gives it up: %s", line);
        now_is = looked;
        line[0] = 0;
    }
    return looked;
}
static const struct rt_hands hands;
static void goes(double to)                         // the clock of the time that is up runs beside everything else
{
    if (!up_said && j.last <= to) { now_is = j.last; up_said = 1; if (atomic_load(&j.is) <= RT_DRAWS) tell("up"); rt_time_is_up(&j, &hands, NULL); }
    now_is = fmax(now_is, to);
}
static int s_reached(void *who, int act, double until)
{
    const double done = act == 0 ? fmax(j.given, j.asked + title) + takes[0] : now_is + takes[2 * act];
    if (loses == act) { goes(until > 0 ? fmin(done, until) : done); tell("lost"); return -1; }
    if (until > 0 && done > until) { goes(until); return 0; }
    goes(done);
    return 1;
}
static int s_calculates(void *who, int network, char *why, size_t room)
{
    tell(network ? "net2" : "net1");
    IS(atomic_load(&t.at) == (network ? RT_NET2 : RT_NET1), "the state while network %d is at work", network + 1);
    if (hangs == network + 1) {
        goes(j.last + 0.001);
        for (int i = 0; i < 40; i++) {              // the title goes on meanwhile
            goes(j.last + 0.0011 + 0.034 * i);
            const int free = rt_free(&t, now_is, line, sizeof line);
            IS(free == (i > 30), "picture %d while the Neural Engine hangs", i);
            if (line[0]) { tell("|"); tell(line); tell("|"); }
        }
        line[0] = 0;
    }
    goes(now_is + takes[1 + 2 * network]);
    if (says_no == network + 1) { snprintf(why, room, "no more"); return 0; }
    return 1;
}
static void s_gives(void *who, int act)
{
    tell(act == 1 ? "act1" : "act2");
    IS(atomic_load(&t.at) == (act == 1 ? RT_ACT1 : RT_ACT2), "the state while the chip has act %d", act);
}
static void s_made(void *who, int shows)
{
    tell(shows ? "MADE" : "let-go");
    if (shows) { shown_at = now_is; IS(!real_at, "the made one behind the title's own"); }
}
static void s_real(void *who) { tell("REAL"); IS(!real_at, "the title's own is named twice"); real_at = now_is; }
static const struct rt_hands hands = { s_now, s_reached, s_calculates, s_gives, s_made, s_real };
// One picture that has `room` until it has to be there.
static double needs, took;                          // both networks in Setup's test, and the title for a picture
static const char *picture(double room)
{
    told[0] = line[0] = 0;
    shown_at = real_at = 0;
    up_said = 0;
    if (!rt_takes(&t, now_is, needs, took, line, sizeof line)) return "the chip";
    if (line[0]) { tell("|"); tell(line); tell("|"); }
    j = (struct rt_job){ .asked = now_is, .given = now_is, .last = now_is + room, .unseen = unseen };
    rt_begins(&t, &j);
    IS(rt_until(&t) == j.last && atomic_load(&t.at) == RT_ACT0, "it has the turn");
    rt_run(&t, &j, &hands, NULL, line, sizeof line);
    if (line[0]) { tell("|"); tell(line); tell("|"); }
    IS(real_at > 0 && real_at <= j.last + 1e-9, "the title's own was named at %.4f, its time was up at %.4f (%s)", real_at, j.last, told);
    IS(!shown_at || shown_at <= j.last, "shown too late");
    IS(shown_at ? atomic_load(&j.is) == RT_SHOWN : atomic_load(&j.is) >= RT_LEFT, "what became of it (%s)", told);
    goes(now_is + 0.02);
    if (tells) rt_told(&t, &j, fmax(j.given, j.asked + title), (double[3]){ takes[0], takes[2], takes[4] }, now_is, line, sizeof line);
    return told;
}
static void anew(void)
{
    t = (struct rt)RT_INIT;
    now_is += 1000;
    const double usual[5] = { 0.002, 0.003, 0.001, 0.005, 0.001 };
    memcpy(takes, usual, sizeof takes);
    loses = -1;
    says_no = hangs = tells = unseen = 0;
    title = 0;
    needs = took = 0;
}
static double done(double held) { return rt_done(&t, now_is - held, now_is, 0, 1) - now_is; }
#define NEAR(x, y) (fabs((x) - (y)) < 1e-6)
#define TOLD(room, should) do { const char *is = picture(room); IS(!strcmp(is, should), "\n  %s\n  and not\n  %s", is, should); } while (0)
static void one_by_one(void)
{
    now_is = 1000;
    anew();
    TOLD(0.020, "net1 act1 net2 act2 MADE REAL");
    IS(fabs(j.ready - j.given - 0.012) < 1e-9 && atomic_load(&t.at) == RT_FREE && !rt_until(&t), "done after 12 ms, and the turn is free");
    TOLD(0.0121, "net1 act1 net2 act2 MADE REAL");

    // Each part late, at first with nothing known of what the rest takes, then with that.
    static const char *const late[5] = { "up let-go REAL", "net1 up let-go REAL", "net1 act1 up let-go REAL", "net1 act1 net2 up let-go REAL", "net1 act1 net2 act2 up REAL let-go" };
    for (int i = 0; i < 5; i++) {
        anew();
        takes[i] = 0.050;
        TOLD(0.020, late[i]);
        IS(atomic_load(&t.at) == RT_FREE, "free behind a late one");
        anew();
        picture(0.020);
        takes[i] = 0.050;
        const char *is = picture(0.020);
        IS(!strstr(is, "MADE") && strstr(is, "REAL"), "late with the times known: %s", is);
        if (i == 0) IS(!strcmp(is, "let-go REAL") && real_at < j.last - 0.007, "no word from the first act: given up as soon as the rest does not fit any more (%s)", is);
    }
    anew();
    picture(0.020);
    takes[1] = 0.014;                               // the rest takes 7 and has 4
    TOLD(0.020, "net1 let-go REAL");
    takes[1] = 0.003;
    TOLD(0.020, "net1 act1 net2 act2 MADE REAL");

    // The chip loses an act. The next picture goes on.
    static const char *const lost[3] = { "lost let-go REAL", "net1 act1 lost let-go REAL", "net1 act1 net2 act2 lost let-go REAL" };
    for (int i = 0; i < 3; i++) {
        anew();
        loses = i;
        TOLD(0.020, lost[i]);
        IS(j.failed && !j.ready && !t.seen && atomic_load(&t.at) == RT_FREE, "a lost act says nothing of the times");
        loses = -1;
        TOLD(0.020, "net1 act1 net2 act2 MADE REAL");
    }

    // The Neural Engine says no: never again.
    for (int i = 1; i < 3; i++) {
        anew();
        says_no = i;
        TOLD(0.020, i == 1 ? "net1 let-go REAL | AMD Redstone computes on the graphics chip again, for good: the Neural Engine says: no more |"
                           : "net1 act1 net2 let-go REAL | AMD Redstone computes on the graphics chip again, for good: the Neural Engine says: no more |");
        now_is += 100000;
        TOLD(0.020, "the chip");
        IS(atomic_load(&t.at) == RT_FREE, "the turn is free all the same");
    }

    // It hangs: the window has its picture back when the time is up, the third picture behind it gives it up, and when it comes back after all nothing is handed over.
    for (int i = 1; i < 3; i++) {
        anew();
        hangs = i;
        TOLD(0.020, i == 1 ? "net1 up let-go REAL | AMD Redstone computes on the graphics chip again, for good: the Neural Engine does not come back |"
                           : "net1 act1 net2 up let-go REAL | AMD Redstone computes on the graphics chip again, for good: the Neural Engine does not come back |");
        IS(atomic_load(&t.at) == RT_GONE && !rt_until(&t) && rt_free(&t, now_is, line, sizeof line), "gone, and nobody waits for it");
        now_is += 100000;
        TOLD(0.020, "the chip");
    }
    // The Neural Engine is done in time, but then the thread itself is held up for so long, and its clock with it, that the title has given the turn up when it goes on: no act of that picture is
    // handed over any more.
    for (int i = 0; i < 2; i++) {
        anew();
        away = i ? RT_NET2 : RT_NET1;
        TOLD(0.020, i ? "net1 act1 net2 let-go REAL" : "net1 let-go REAL");
        IS(atomic_load(&t.at) == RT_GONE && !away, "it stays gone");
        TOLD(0.020, "the chip");
    }
    // While the chip has an act nobody gives it up.
    for (int at = RT_ACT0; at <= RT_ACT2; at++) {
        if (at == RT_NET1 || at == RT_NET2) continue;
        anew();
        atomic_store(&t.at, at);
        for (int i = 0; i < 100; i++) IS(!rt_free(&t, now_is + i, line, sizeof line) && !line[0] && atomic_load(&t.at) == at, "waits for the chip");
        IS(t.sum.none == 100, "each of them is counted");
    }

    // One picture that took long says nothing about the next, however few there have been. Two of the last eight do.
    for (int n = 3; n < 30; n++) for (int slow = 0; slow < n; slow++) {
        anew();
        tells = 1;
        for (int i = 0; i < n; i++) picture(0.1);
        const double usual = done(0);
        anew();
        tells = 1;
        for (int i = 0; i < n; i++) { takes[1] = i == slow ? 0.030 : 0.003; picture(0.1); }
        IS(done(0) < usual + 0.0005, "%d pictures, and number %d of them took long: the next is to be done after %.1f ms, not %.1f", n, slow + 1, done(0) * 1e3, usual * 1e3);
        takes[1] = 0.030;
        picture(0.1);
        if (n - slow < 8) IS(done(0) > 0.030, "%d pictures, two of the last eight took long: the next is to be done after %.1f ms", n + 1, done(0) * 1e3);
    }
    // Core ML's first time takes long. The pictures behind it are not ruled out by that, and the chip does not have it back. Nor by one that takes long later on.
    for (int first = 0; first < 2; first++) for (int part = 1; part < 5; part++) for (double slow = 0.05; slow < 1; slow *= 2) {
        anew();
        tells = 1;
        const double usual = takes[part];
        for (int i = 0; i < 30 && !first; i++) picture(0.020);
        takes[part] = slow;
        picture(0.020);
        takes[part] = usual;
        int none = 0, last = 0;
        for (int i = 1; i < 40; i++) { picture(0.020); if (atomic_load(&j.is) != RT_SHOWN) { none++; last = i; } }
        IS(none < (first ? 4 : 2) && last < 6 && !t.again, "part %d takes %.0f ms once, %s: then %d are not shown, the last of them number %d%s", part, slow * 1e3, first ? "at first" : "later", none, last, t.again ? ", and the chip has it back" : "");
    }
    // And nobody waits longer than the title's pace allows, however long they take.
    for (int slow = 0; slow < 2; slow++) for (double most = 0.004; most < 0.05; most += 0.003) for (double room = 0; room < 0.01; room += 0.002) {
        anew();
        tells = 1;
        takes[3] = slow ? 0.060 : 0.005;
        for (int i = 0; i < 30; i++) picture(0.1);
        const double by = fmin(most, RT_MOST), so = rt_done(&t, now_is, now_is, room, most) - now_is, behind = rt_behind(&t, room, most);
        IS(so <= 0.002 + by + 1e-9 && behind <= by + 1e-9, "with %.0f ms at the most: %.1f, and %.1f behind the first act", most * 1e3, so * 1e3, behind * 1e3);
        IS(!slow || (NEAR(so, 0.002 + by) && NEAR(behind, by)), "that long it does: %.1f and %.1f of %.1f", so * 1e3, behind * 1e3, by * 1e3);
    }
    anew();

    // Late three times in a row: a break of five seconds, twice as long each time it happens again soon, five minutes at the most, and never for good. The first eight only say how long it takes.
    anew();
    for (int i = 0; i < RT_LEARNS; i++) picture(0.020);
    for (int time = 0; time < 9; time++) {
        const double rest = fmin(5 * (1 << time), 300);
        char should[400];
        takes[3] = 0.030;
        if (time) IS(!strncmp(picture(0.020), "| AMD Redstone tries the Neural Engine again | net1 act1 ", 56) && strstr(told, "let-go REAL"), "another try: %s", told);
        for (int i = 1; time && i < RT_LEARNS; i++) IS(!strchr(picture(0.020), '|'), "it still learns: %s", told);
        if (time) picture(0.020);
        else TOLD(0.020, "net1 act1 net2 up let-go REAL");
        picture(0.020);
        snprintf(should, sizeof should, " | AMD Redstone computes on the graphics chip again, for %.0f s: with the Neural Engine it was late 3 times in a row (the last one was to be done after 20.0 ms and took ", rest);
        const char *is = picture(0.020);
        IS(strstr(is, should), "\n  %s\n  without\n  %s", is, should);
        const double off = now_is;
        for (; now_is < off + rest - 1; now_is += 1) IS(!strcmp(picture(0.020), "the chip"), "it is off for now");
        now_is = off + rest;
        takes[3] = 0.005;
    }
    // Once it went well for ten times as long as the last break, or for ten minutes, the next one is short again. A title that stumbles now and then does not lose the Neural Engine for that.
    for (int i = 0; i < 4; i++) {
        static const struct { double rests, well; const char *is; } of[4] = { { 40, 200, "for 80 s" }, { 40, 410, "for 5 s" }, { 300, 580, "for 300 s" }, { 300, 610, "for 5 s" } };
        anew();
        t.rests = of[i].rests;
        picture(0.020);
        for (const double begun = now_is; now_is < begun + of[i].well;) picture(0.020);
        takes[3] = 0.030;
        for (int k = 0; k < 3; k++) picture(0.020);
        IS(strstr(told, of[i].is), "after %.0f good seconds behind a break of %.0f: %s", of[i].well, of[i].rests, told);
    }

    // Seven of sixty, never two in a row. Six are none.
    for (int many = 6; many <= 7; many++) {
        anew();
        int went = 0;
        for (int i = 0; i < 300 && !went; i++) {
            takes[3] = i % 60 < 2 * many && i % 2 ? 0.030 : 0.005;
            went = strstr(picture(0.020), "7 times in 60 pictures") != NULL;
        }
        IS(went == (many == 7), "%d of 60", many);
    }

    // One that had less time than all this takes is late for that, and says nothing about the Neural Engine where the window holds nobody up. A third of them does, and so do three that had the time. Where the
    // window does, or did in the usual way, three are enough whatever they had.
    for (int late = 0; late < 2; late++) for (int why = 0; why < 2; why++) {
        anew();
        t.late = late;
        for (int i = 0; i < 20; i++) picture(0.020);
        int n = 0, went = 0;
        title = why ? 0.012 : 0;                    // the title's own takes too long, or it was planned too soon
        while (n < 40 && !went) { went = strstr(picture(why ? 0.020 : 0.010), "graphics chip again") != NULL; n++; }
        IS(went && n == (late ? RT_SHORT + 1 : RT_ROW), "%s, %s: the chip has it after %d", why ? "a long picture of the title's" : "planned too soon", late ? "late" : "as ever", n);
        IS(t.sum.hurried == (late ? n : 0), "%d of them with too little time", t.sum.hurried);
    }
    anew();
    t.late = 1;
    for (int i = 0; i < 600; i++) IS(!strstr(picture(i > 20 && i % 3 == 0 ? 0.010 : 0.020), "graphics chip again"), "every third had too little time: picture %d", i);
    for (int i = 0; i < RT_LOOKS; i++) picture(0.020);
    takes[3] = 0.030;
    for (int i = 0; i < 3; i++) picture(0.020);
    IS(strstr(told, "graphics chip again, for 5 s: with the Neural Engine it was late 3 times in a row"), "three that had the time: %s", told);
    // None of what it makes is to show: whatever becomes of that is nobody's loss, and nothing is counted.
    anew();
    for (int i = 0; i < 20; i++) picture(0.020);
    unseen = 1;
    const int counted = t.sum.n;
    for (int i = 0; i < 100; i++) IS(!strstr(picture(i % 2 ? 0.010 : 0.020), "graphics chip again"), "nobody was to see it: %s", told);
    IS(t.sum.n == counted && !t.sum.late, "%d counted, %d late", t.sum.n - counted, t.sum.late);
    says_no = 1;
    IS(strstr(picture(0.020), "for good: the Neural Engine says: no more"), "but one that says no does so for good: %s", told);

    // What is known of the times.
    anew();
    tells = 1;
    IS(NEAR(done(0), 0.025) && NEAR(rt_behind(&t, 0, 1), 0.012), "nothing yet");
    title = 0.035;                                  // the chip is through with the title's own after 35 ms: the first one is late, and then that is known
    for (int i = 0; i < 4; i++) { picture(done(0)); IS((atomic_load(&j.is) == RT_SHOWN) == (i > 0), "picture %d of a heavy scene", i); }
    anew();
    tells = 1;
    for (int i = 0; i < 119; i++) picture(0.030);
    IS(NEAR(done(0), 0.013) && NEAR(rt_behind(&t, 0, 1), 0.011), "12 ms, 10 of them behind the first act: %.4f %.4f", done(0), rt_behind(&t, 0, 1));
    IS(NEAR(rt_behind(&t, 0.0005, 1), 0.0105) && NEAR(rt_behind(&t, 0.005, 1), 0.010), "with time to spare nobody waits for the slow ones, but for half of them");
    takes[4] = 0.005;
    picture(0.030);
    IS(NEAR(done(0), 0.013), "one that took longer is nothing yet: %.4f", done(0));
    picture(0.030);
    IS(NEAR(done(0), 0.017) && NEAR(rt_behind(&t, 0.02, 1), 0.010), "two of eight are: %.4f", done(0));
    takes[4] = 0.001;
    for (int i = 0; i < 8; i++) picture(0.030);
    IS(NEAR(done(0), 0.013), "and forgotten again: %.4f", done(0));
    // The title's own work ahead of it. A title that waited for the window has that behind it when it hands over.
    title = 0.020;
    for (int i = 0; i < 8; i++) picture(0.050);
    IS(NEAR(done(0), 0.033) && NEAR(done(0.030), 0.013) && NEAR(done(0.015), 0.018), "with 20 ms of the title's: %.4f, 30 and 15 ms behind the call %.4f %.4f", done(0), done(0.030), done(0.015));
    IS(NEAR(rt_front(&t), 0.022), "and that is what it says of the title's own: %.4f", rt_front(&t));
    title = 0;
    for (int i = 0; i < 119; i++) picture(0.050);
    IS(NEAR(done(0), 0.013), "a light scene again: %.4f", done(0));
    // It gets heavier for good, as behind a fast scene. Where the title's own shows long after the made one nobody waits for the slow ones, so half of the last 120 would say it after two seconds
    title = 0.012;
    for (int i = 0; i < 4; i++) picture(0.050);
    IS(rt_done(&t, now_is, now_is, 0.010, 1) - now_is < 0.0155, "four pictures are not half of eight: %.4f", rt_done(&t, now_is, now_is, 0.010, 1) - now_is);
    picture(0.050);
    IS(NEAR(rt_done(&t, now_is, now_is, 0.010, 1) - now_is, 0.024), "a heavier scene is known after five pictures: %.4f", rt_done(&t, now_is, now_is, 0.010, 1) - now_is);
    title = 0;
    for (int i = 0; i < 119; i++) picture(0.050);
    // While the chip makes the pictures, the same is known from those.
    for (int i = 0; i < 8; i++) rt_chip(&t, now_is + 0.04 * i, now_is + 0.04 * i + 0.002, now_is + 0.04 * i + 0.030);
    IS(NEAR(rt_front(&t), 0.032), "30 ms of the title's, and 2 of the first act: %.4f", rt_front(&t));
    for (int i = 0; i < 8; i++) rt_chip(&t, now_is + 0.04 * i, now_is + 0.04 * i + 0.002, now_is + 0.04 * i + 0.0021);
    IS(NEAR(rt_front(&t), 0.0041), "and when it did not have to wait: %.4f", rt_front(&t));
    // Late ones get more and more time, for who goes by that. With a plan of its own the third one goes back to the chip.
    anew();
    tells = 1;
    for (int i = 0; i < 20; i++) picture(done(0));
    IS(atomic_load(&j.is) == RT_SHOWN, "on time");
    for (int i = 0; i < 5; i++) takes[i] *= 1.4;    // from 12 to 16.8 ms, all at once
    int misses = 0;
    for (int i = 0; i < 20; i++) { picture(done(0)); misses += atomic_load(&j.is) != RT_SHOWN; }
    IS(misses == 2 && !t.again, "a heavier scene costs two made pictures: %d", misses);
    takes[3] = 0.050;                               // so late that waiting for it would be worse than having none
    for (int i = 0; i < 3; i++) { IS(done(0) < 0.040, "picture %d would get %.4f", i, done(0)); picture(done(0)); }
    IS(t.again > now_is, "and the chip has it back");
}

// A title that is too fast for both networks: the chip makes those, none of them counts as late, and the log hears of every change, but not for ever.
static void the_pace(void)
{
    anew();
    static const char *const all = "net1 act1 net2 act2 MADE REAL";
    needs = 0.0089;
    took = 1 / 30.0;
    for (int i = 0; i < 20; i++) TOLD(0.020, all);
    took = 0.020;
    IS(!strcmp(picture(0.020), "the chip") && !strcmp(line, "AMD Redstone computes on the graphics chip for now: both networks take 8.9 ms on the Neural Engine (8.9 in Setup's test), and while the title takes 20.0 ms for a picture "
                                                              "there is time for 5.0"), "too fast: %s", line);
    for (int i = 0; i < 200; i++) IS(!strcmp(picture(0.020), "the chip") && !line[0], "it stays there: %s", line);
    took = 1 / 30.0;
    for (int i = 0; i < 19; i++) { IS(!strcmp(picture(0.020), "the chip"), "and for two seconds at the least"); now_is += 0.1; }
    now_is += 0.2;
    TOLD(0.020, "| AMD Redstone has time for the Neural Engine again: the title takes 33.3 ms for a picture | net1 act1 net2 act2 MADE REAL");
    // A title that stays about the limit stays where it is: 1.5 ms either way is nothing. At 30 a second 8.9 ms are in time, also behind a fast scene.
    const double limit = (needs + 0.001 - RT_OVER / 2) / 0.3;
    for (int i = 0; i < 100; i++) { took = limit + (i & 1 ? 0.0015 : -0.0015); TOLD(0.020, all); }
    took = limit - 0.002;
    IS(!strcmp(picture(0.020), "the chip"), "two milliseconds are something");
    for (int i = 0; i < 100; i++) { took = limit + (i & 1 ? 0.0015 : -0.0015); IS(!strcmp(picture(0.020), "the chip"), "and there it stays as well"); }
    // One that goes from side to side of it all the time (at 1440p and 30 a second, in the game): five minutes, and not even twenty changes. A scene that is too fast once a minute has its two seconds.
    anew();
    needs = 0.0089;
    int changes = 0, by = 0;
    for (const double begun = now_is; now_is < begun + 300;) { took = fmod(now_is, 2) < 1 ? limit + 0.003 : limit - 0.003; const int is = !strcmp(picture(0.020), "the chip"); changes += is != by; by = is; if (is) now_is += 0.033; }
    IS(changes > 4 && changes < 20, "%d changes", changes);
    anew();
    needs = 0.0089;
    double off = 0;
    for (const double begun = now_is; now_is < begun + 300;) { took = fmod(now_is - begun, 60) < 1 ? limit - 0.003 : limit + 0.003; const double was = now_is; if (!strcmp(picture(0.020), "the chip")) { now_is += 0.033; off += now_is - was; } }
    IS(off > 8 && off < 12, "%.1f s of five minutes by the chip", off);
    anew();
    needs = 0.0089;
    int lines = 0;
    for (int i = 0; i < 100; i++) { took = i & 1 ? 0.020 : 0.040; picture(0.020); lines += strstr(told, "AMD") || line[0]; }
    IS(lines <= RT_PACES, "%d lines in the log", lines);
    IS(!t.looks && !t.row && !t.rests && !t.never && !t.again, "that is nothing to be judged by");
    // Beside a busy graphics chip they take longer than in Setup's test: then that counts. The chip has them for a minute, then they are tried again, and from then on every five. One long one says nothing,
    // also where it is close. And in a scene that leaves time for them as they are, they are back at once.
    anew();
    needs = 0.005;
    took = 1 / 30.0;
    takes[1] = 0.002; takes[3] = 0.003;
    for (int i = 0; i < 100; i++) TOLD(0.040, all);
    takes[3] = 0.020;
    TOLD(0.040, all);
    takes[3] = 0.003;
    for (int i = 0; i < 100; i++) TOLD(0.040, all);
    takes[1] = 0.005; takes[3] = 0.010;
    for (int i = 0; i < 3; i++) {
        int over = 0, by_chip = 0;
        while (over < 300 && strcmp(picture(0.040), "the chip")) over++;
        IS(over > 5 && over < 60 && strstr(line, "for now: both networks take 10.") && strstr(line, "(5.0 in Setup's test)"), "after %d pictures: %s", over, line);
        while (by_chip < 10000 && !strcmp(picture(0.040), "the chip")) { by_chip++; now_is += 0.040; }
        const double after = by_chip * 0.040;
        IS(fabs(after - (i ? 300 : 60)) < 1, "tried again after %.1f s", after);
    }
    while (strcmp(picture(0.040), "the chip")) {}
    took = 0.060;
    now_is = t.stays + 0.01;
    TOLD(0.060, all);
    took = 1 / 30.0;
    IS(!strcmp(picture(0.040), "the chip"), "and not where they are not");
    needs = 0.004;
    now_is = t.stays + 0.01;
    TOLD(0.040, all);                               // pictures of another size say nothing about that
    anew();
    needs = 0.0089;
    took = 1 / 30.0;
    takes[1] = 0.004; takes[3] = 0.0049;
    TOLD(0.040, all);
    takes[3] = 0.020;
    TOLD(0.040, all);
    takes[3] = 0.0049;
    for (int i = 0; i < 100; i++) TOLD(0.040, all);
    // Slower titles have more time, and where nobody measured the networks nobody asks.
    IS(fabs(rs_spare(1 / 30.0) - 0.009) < 1e-6 && fabs(rs_spare(0.050) - 0.014) < 1e-6 && rs_spare(1 / 360.0) < 0, "30, 20 and 360 a second");
    needs = 0;
    took = 0.004;
    TOLD(0.020, all);
    TOLD(0.020, all);
}

// How long the title takes for a picture of its own: without what the window held it up for longer than the chip had work. While the chip makes the pictures as well. Without what those say a title that
// keeps the chip busy all the time was taken for one of 13 ms, and never had the Neural Engine again (in the game, 29.12.2026: the second of these).
static void its_own_pace(void)
{
    static const struct { double every, held, busy, works, takes; const char *what; } of[] = {
        { 0.0100, 0.0005, 0.0080, 0.0080, 0.0100, "nobody holds it up" },
        { 0.0303, 0.0234, 0.0280, 0.0280, 0.0303, "the chip holds it up" },
        { 0.0333, 0.0200, 0.0120, 0.0120, 0.0213, "the window holds it up, and the chip is long through" },
        // As at 2560x1440 without a limit, in the game: by the first rule alone it was taken for one of 30 ms
        { 0.0339, 0.0262, 0.0263, 0.0330, 0.0339, "it keeps the chip busy all the time" },
        { 0.0339, 0.0262, 0.0263, 0.0310, 0.03193, "it keeps the chip busy for most of it" } };
    for (size_t k = 0; k < sizeof of / sizeof *of; k++) {
        anew();
        struct rt_pace p = { .takes = 1 / 30.0 };
        double is = 0;
        struct rt_work w = { .lock = OS_UNFAIR_LOCK_INIT };
        for (int i = 0; i < 60; i++) {
            const double at = now_is + of[k].every * i;
            is = rt_paced(&t, &p, at, of[k].held, rt_worked(&w));
            // Two orders, and two of another queue beside them that come back first: that time counts once. And one macOS has no times for
            const double from = at + 0.001, all = of[k].works;
            rt_works(&w, from + 0.2 * all, from + 0.3 * all); rt_works(&w, from + 0.4 * all, from + 0.7 * all);
            rt_works(&w, from, from + 0.6 * all); rt_works(&w, from + 0.65 * all, from + all); rt_works(&w, 0, 0);
            rt_chip(&t, at, at + 0.001, at + of[k].busy);
        }
        IS(fabs(is - of[k].takes) < 1e-4, "%s: %.1f ms for a picture, not %.1f", of[k].what, is * 1e3, of[k].takes * 1e3);
        // It stood for a second: that is no pace.
        IS(rt_paced(&t, &p, now_is + 3, 0, rt_worked(&w) + 1) == is, "a title that stood");
    }
}

// The line of a minute.
static void a_minute(void)
{
    anew();
    char is[1000] = "";
    const double act[3] = { 0.00023, 0.00022, 0.00043 };
    int first = 0, second = 0;
    for (int i = 1; i <= 4000 && !second; i++) {
        takes[1] = i % 10 ? 0.003 : 0.0052;
        if (i == 50) loses = 1;
        if (i == 60) takes[3] = 0.040;
        picture(0.020);
        loses = -1;
        takes[3] = 0.005;
        rt_told(&t, &j, j.given + 0.001, act, now_is, is, sizeof is);
        if (!is[0]) continue;
        if (!first) {
            first = i;
            const char *should = "AMD Redstone over the Neural Engine (10 s): 310 pictures, 308 shown, 2 late, 0 not begun because the one before was not over; done 11.21 ms after the chip began (95 of 100 within 13.20), "
                                 "7.79 ms ahead of time; the graphics chip 0.23 + 0.22 + 0.43 = 0.88 ms a picture, the networks 3.21 + 5.00";
            IS(!strcmp(is, should), "\n  %s\n  and not\n  %s", is, should);
        } else second = i;
    }
    IS(first && second && strstr(is, "(60 s)"), "ten seconds, then sixty: %s", is);
    // Going back to the chip it says at once how that went.
    for (int i = 0; i < 3; i++) { takes[3] = 0.040; picture(0.020); rt_told(&t, &j, 0, act, now_is, is, sizeof is); }
    IS(strstr(is, "3 pictures, 0 shown, 3 late"), "the last word: %s", is);
}

// ---- All at once ---------------------------------------------------------------------------------------------------------------
// A second here is ten of the clock's.
static double m_now(void) { struct timespec s; clock_gettime(CLOCK_MONOTONIC, &s); return (s.tv_sec % 100000 + s.tv_nsec * 1e-9) * 10; }
static void m_wait(double ms) { usleep((useconds_t)fmax(1, ms * 100)); }
struct one { struct rt_job j; double takes[5]; _Atomic int made, real, given[3], refs; double real_at, due; int hang; };
static struct rt m;
static _Atomic int in_use, wrong, let_loose, hung;  // who works in the buffers
static dispatch_semaphore_t comes;
static struct one *_Atomic next;
// Both are through with it: by then the made one and the title's have each been handed over once. Not when rt_run is back: the clock may just have taken it from there, and shows the title's a moment later.
static void drop(struct one *o)
{
    if (atomic_fetch_sub(&o->refs, 1) != 1) return;
    if (atomic_load(&o->made) != 1 || atomic_load(&o->real) != 1) atomic_fetch_add(&wrong, 100000000);
    free(o);
}
static void enter(void) { if (atomic_fetch_add(&in_use, 1)) atomic_fetch_add(&wrong, 1); }
static void leave(void) { atomic_fetch_sub(&in_use, 1); }
static int m_reached(void *who, int act, double until)
{
    struct one *o = who;
    if (act == 0) {
        const double done = o->j.given + o->takes[0];
        while (m_now() < done) { if (until > 0 && m_now() >= until) return 0; m_wait(0.1); }
        return 1;
    }
    enter(); m_wait(o->takes[2 * act] * 1e3); leave();
    return 1;
}
static int m_calculates(void *who, int network, char *why, size_t room)
{
    struct one *o = who;
    m_wait(o->takes[1 + 2 * network] * 1e3);
    if (o->hang == network + 1 && !atomic_exchange(&hung, 1)) while (!atomic_load(&let_loose)) m_wait(0.5);
    return 1;
}
static void m_gives(void *who, int act)
{
    struct one *o = who;
    if (atomic_load(&m.at) == RT_GONE || atomic_fetch_add(&o->given[act], 1)) atomic_fetch_add(&wrong, 100);
}
static void m_made(void *who, int shows)
{
    struct one *o = who;
    if (atomic_fetch_add(&o->made, 1) || (shows && atomic_load(&o->real))) atomic_fetch_add(&wrong, 10000);
}
static void m_real(void *who)
{
    struct one *o = who;
    if (atomic_fetch_add(&o->real, 1) || !(atomic_load(&o->made) || atomic_load(&o->j.is) == RT_LATE)) atomic_fetch_add(&wrong, 1000000);
}
static const struct rt_hands many_hands = { m_now, m_reached, m_calculates, m_gives, m_made, m_real };
static _Atomic int runs;
static void *thread(void *arg)
{
    for (;;) {
        dispatch_semaphore_wait(comes, DISPATCH_TIME_FOREVER);
        struct one *o = atomic_exchange(&next, NULL);
        if (!o) return NULL;
        char said[1000];
        rt_run(&m, &o->j, &many_hands, o, said, sizeof said);
        rt_told(&m, &o->j, o->j.given, o->takes, m_now(), said, sizeof said);
        drop(o);
        atomic_fetch_add(&runs, 1);
    }
}
static double chance(double from, double to) { static unsigned seed = 7; return from + (to - from) * (rand_r(&seed) % 10001) / 10000; }
static int counts[4];                               // over the Neural Engine, by the chip, nobody, and those shown
static void many(int pictures, int hang_at)
{
    m = (struct rt)RT_INIT;
    atomic_store(&let_loose, 0);
    atomic_store(&hung, 0);
    comes = dispatch_semaphore_create(0);
    pthread_t th;
    pthread_create(&th, NULL, thread, NULL);
    dispatch_queue_t clock = dispatch_queue_create("clock", DISPATCH_QUEUE_CONCURRENT);
    dispatch_group_t clocks = dispatch_group_create();
    char said[1000];
    for (int i = 0; i < pictures || (hang_at >= 0 && atomic_load(&m.at) != RT_GONE && i < 100000); i++) {
        const double until = rt_until(&m);
        while (until && rt_until(&m) && m_now() < until) m_wait(0.2);
        if (!rt_free(&m, m_now(), said, sizeof said)) { counts[2]++; m_wait(chance(0, 3)); continue; }
        if (!rt_takes(&m, m_now(), 0, 0, said, sizeof said)) {
            counts[1]++;
            enter(); m_wait(chance(0, 1)); leave();
            if (i % 2 == 0) { os_unfair_lock_lock(&m.lock); m.never = 0; m.rests = 0; m.again = fmin(m.again, m_now()); os_unfair_lock_unlock(&m.lock); }      // a break is too long here
            continue;
        }
        counts[0]++;
        struct one *o = calloc(1, sizeof *o);
        atomic_store(&o->refs, 2);
        for (int k = 0; k < 5; k++) o->takes[k] = chance(0.1, 2) * (chance(0, 1) < 0.02 ? 9 : 1) * 1e-3;
        o->hang = hang_at >= 0 && i >= hang_at ? 1 + (hang_at & 1) : 0;
        enter(); leave();                           // the first act is written down and works in them as well
        o->j.asked = o->j.given = m_now();
        o->j.last = o->j.given + chance(0.004, 0.04);
        rt_begins(&m, &o->j);
        const double last = o->j.last;
        atomic_store(&next, o);
        dispatch_semaphore_signal(comes);
        dispatch_group_enter(clocks);
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)((last - m_now()) * 1e8)), clock, ^{ rt_time_is_up(&o->j, &many_hands, o); drop(o); dispatch_group_leave(clocks); });
        m_wait(chance(0, 4));
    }
    if (hang_at >= 0) IS(atomic_load(&m.at) == RT_GONE, "one that hangs is given up (%d)", atomic_load(&m.at));
    atomic_store(&let_loose, 1);
    while (atomic_load(&runs) < counts[0]) m_wait(1);
    dispatch_semaphore_signal(comes);
    pthread_join(th, NULL);
    dispatch_group_wait(clocks, DISPATCH_TIME_FOREVER);
    IS(atomic_load(&m.at) == (hang_at >= 0 ? RT_GONE : RT_FREE), "the turn at the end: %d", atomic_load(&m.at));
    IS(!atomic_load(&wrong) && !atomic_load(&in_use), "%d at once in the buffers, or out of order (100: handed over twice or when given up, 10000: the made one twice or behind, 1000000: the title's twice or too soon)", atomic_load(&wrong));
}
int main(int argc, char **argv)
{
    if (argc < 2) { one_by_one(); the_pace(); its_own_pace(); a_minute(); }
    many(10000, -1);
    for (int i = 0; i < 24; i++) many(20, i % 12);
    IS(counts[0] > 5000 && counts[1] > 20 && counts[2] > 20, "all kinds came: %d %d %d", counts[0], counts[1], counts[2]);
    printf("%d checks, %d wrong; %d pictures over the Neural Engine, %d by the chip, %d by nobody\n", checked, bad, counts[0], counts[1], counts[2]);
    return bad != 0;
}
C
flags="-std=gnu11 -Wall -Wextra -Wno-unused-parameter -Werror -fblocks -I$here"
xcrun clang $flags -O1 "$work/test.c" -o "$work/test"
"$work/test"
xcrun clang $flags -O1 -g -fsanitize=thread "$work/test.c" -o "$work/threads"
TSAN_OPTIONS=halt_on_error=1 "$work/threads" threads
echo "redstone-turn: right"
