// anti-lag-glue.h: where the times for anti-lag.h come from, and where the title is held. Included by metal-bridge.sh behind the pacing of frame generation.
//
// WINMAC_ANTI_LAG: unset or 0: off, and nothing is noted. 1: on. 2: the title is never held, but all of it is measured and told. 3: both in turn, AL_TURN
// seconds each, to compare the two in one session.
// WINMAC_ANTI_LAG_TIMES=1: a line for every picture shown, for whoever measures.
// The menu in the game (F10) turns it on and off as well.
//
// A picture's number is that of its present. What the title hands over between two presents belongs to the second of them, for one thread takes up both in
// their order. The title looks at the controller long before that, once for every picture; which look became which picture is worked out in al_look_of.
enum { AL_RING = 8, AL_LOOKS = 16, AL_TURN = 10 };
static _Atomic int al_menu = -1;                    // what the menu says (al_turn), -1: nothing, and the environment does
static int al_mode(void)
{
    static int mode = -1;
    const int menu = atomic_load_explicit(&al_menu, memory_order_relaxed);
    if (menu >= 0) return menu;
    if (mode < 0) { const char *e = getenv("WINMAC_ANTI_LAG"); const int m = e ? atoi(e) : 0; mode = m < 0 || m > 3 ? 0 : m; }
    return mode;
}
static int al_times(void)
{
    static int on = -1;
    if (on < 0) { const char *e = getenv("WINMAC_ANTI_LAG_TIMES"); on = e && e[0] == '1'; }
    return on;
}
static double al_now(void) { return now_ns() * 1e-9; }
// Whether the title is held just now, and whether it has been like that for long enough to say something about it.
static int al_side(double now, int *settled)
{
    static double began;                            // under al_lock
    if (!began) began = now;
    const double turn = (now - began) / AL_TURN;
    *settled = al_mode() != 3 || (turn - floor(turn)) * AL_TURN > 1.5;
    return al_mode() == 1 || (al_mode() == 3 && ((long)turn & 1));
}
static os_unfair_lock al_lock = OS_UNFAIR_LOCK_INIT;
static ALState al_state;                            // all of these under al_lock
static struct al_picture { ALFrame f; int open, orders, closed, made; double shown_made, room, lost, cost, did, reserve; } al_ring[AL_RING];     // orders: so many of the pair's are not done yet; closed: there are no more
static struct al_title { unsigned nr; double asked, origin, slack, flip, ready; int side, settled; } al_titles[AL_RING];        // what the title's own threads tell of one
static struct al_look { double asked, went; int side, settled; } al_looks[AL_LOOKS];    // when the title wanted to look at the controller, and when it did
static unsigned al_look_n;                          // how often it has
static double al_clock;                             // how far apart the ticks of its own clock are, as it last told; 0: it has none
static int al_ahead[AL_LOOKS];                      // the number of a picture less that of its look, as the last pictures tell it
static unsigned al_aheads;
static unsigned al_presents_nr[AL_RING];            // which picture the present was that tm_bild counted
static struct al_sum { int n, shown, made_n, made_all, held_n; double held, lead, lost, done, real, made, most; } al_sums[2];
static double al_told;                              // when the log had its last line of this, and how many it had
static int al_lines;
static unsigned al_presented;                       // the last picture whose present came in
static unsigned al_nr;                              // the picture whose parts come in now: the submitting thread's, like the two below
static double al_begun, al_handed;                  // of the submission at work: when the bridge took it up, and when the title had handed it over

// The menu turns it on or off, less than 0: as the environment says. Returns what it is then. It begins anew, for nothing was noted while it was off.
static int al_turn(int menu)
{
    os_unfair_lock_lock(&al_lock);
    const int before = al_mode();
    atomic_store_explicit(&al_menu, menu, memory_order_relaxed);
    const int now = al_mode();
    if (now && !before) {
        memset(&al_state, 0, sizeof al_state);
        memset(al_ring, 0, sizeof al_ring);
        memset(al_titles, 0, sizeof al_titles);
        memset(al_looks, 0, sizeof al_looks);
        memset(al_sums, 0, sizeof al_sums);
        al_look_n = al_aheads = al_presented = al_nr = 0;
        al_told = al_clock = 0;
        al_lines = 0;
    }
    os_unfair_lock_unlock(&al_lock);
    return now;
}
static void al_open(unsigned nr)
{
    struct al_picture *p = &al_ring[nr % AL_RING];
    memset(p, 0, sizeof *p);
    p->f.nr = nr;
}
// A submission comes in that has been standing in line for `waited` ns.
static void al_takes(u64 waited)
{
    if (!al_mode()) return;
    al_begun = al_now();
    al_handed = al_begun - waited * 1e-9;
}
// Right before the commit of a part of it. Returns what al_part_over wants, 0: it is not noted.
static u64 al_part(void)
{
    if (!al_mode() || !al_nr) return 0;
    const double now = al_now();
    u64 which = 0;
    os_unfair_lock_lock(&al_lock);
    struct al_picture *p = &al_ring[al_nr % AL_RING];
    if (p->f.parts < AL_PARTS) {
        p->f.part[p->f.parts] = (ALPart){ .ready = al_handed, .begun = al_begun, .sent = now };
        which = (u64)al_nr << 8 | (u64)++p->f.parts;
        p->open++;
    } else p->f.lost = 1;
    os_unfair_lock_unlock(&al_lock);
    al_begun = now;
    return which;
}
static void al_settle(void);
static void al_part_over(u64 which, double from, double to, int well)
{
    if (!which) return;
    os_unfair_lock_lock(&al_lock);
    struct al_picture *p = &al_ring[(which >> 8) % AL_RING];
    if (p->f.nr == (unsigned)(which >> 8)) {
        ALPart *q = &p->f.part[(which & 255) - 1];
        if (!well || !(from > 0 && to >= from)) { p->f.lost = 1; from = to = al_now(); }
        q->from = from;
        q->to = to;
        p->open--;
        al_settle();
    }
    os_unfair_lock_unlock(&al_lock);
}
// The bridge takes up a present, the `count`th by tm_bild.
static void al_presents(u64 count, u64 frame)
{
    if (!al_mode()) return;
    os_unfair_lock_lock(&al_lock);
    al_presents_nr[count % AL_RING] = al_presented = (unsigned)frame;
    al_nr = (unsigned)frame + 1;                    // what comes in from here on is the next one's
    al_open(al_nr);
    os_unfair_lock_unlock(&al_lock);
}
static struct al_picture *al_of(unsigned nr) { struct al_picture *p = &al_ring[nr % AL_RING]; return p->f.nr == nr ? p : NULL; }
static void al_got(u64 frame, u64 called, u64 got)  // it has the window's pictures
{
    if (!al_mode()) return;
    os_unfair_lock_lock(&al_lock);
    struct al_picture *p = al_of((unsigned)frame);
    if (p) { p->f.called = called * 1e-9; p->f.got = got * 1e-9; }
    os_unfair_lock_unlock(&al_lock);
}
static void al_sends(u64 frame, int last)           // right before the commit of one of the pair's orders
{
    if (!al_mode()) return;
    const double now = al_now();
    os_unfair_lock_lock(&al_lock);
    struct al_picture *p = al_of((unsigned)frame);
    if (p) { if (!p->f.sent) p->f.sent = now; p->orders++; p->closed |= last; }
    os_unfair_lock_unlock(&al_lock);
}
static void al_drop(u64 frame)                      // the window had no picture for it: it is not shown
{
    if (!al_mode()) return;
    os_unfair_lock_lock(&al_lock);
    struct al_picture *p = al_of((unsigned)frame);
    if (p) { p->f.lost = p->closed = 1; p->f.from = p->f.to = al_now(); al_settle(); }
    os_unfair_lock_unlock(&al_lock);
}
// One of the pair's orders is over: g the made picture, k one that was not made after all, p the title's own.
static void al_pair_over(char art, u64 count, double from, double to, int well)
{
    if (!al_mode()) return;
    os_unfair_lock_lock(&al_lock);
    struct al_picture *p = al_of(al_presents_nr[count % AL_RING]);
    if (p && p->orders > 0) {
        if (!well || !(from > 0 && to >= from)) { p->f.lost = 1; from = to = al_now(); }
        if (!p->f.from || from < p->f.from) p->f.from = from;
        if (art == 'g') p->f.made = to;
        p->f.to = fmax(p->f.to, to);
        p->orders--;
        al_settle();
    }
    os_unfair_lock_unlock(&al_lock);
}
static void al_settle(void)                         // hands on what the chip is done with, in order; al_lock held
{
    for (;;) {
        struct al_picture *p = NULL;                // the oldest that is still to come
        for (int i = 0; i < AL_RING; i++) {
            struct al_picture *q = &al_ring[i];
            if (q->f.nr <= al_state.nr || (!q->closed && q->f.nr < al_presented)) continue;     // that one was never presented, and will not be
            if (!p || q->f.nr < p->f.nr) p = q;
        }
        if (!p || !p->closed || p->orders || p->open) return;
        const struct al_title *t = &al_titles[p->f.nr % AL_RING];
        if (t->nr == p->f.nr && t->ready > 0) { p->f.asked = t->asked; p->f.origin = t->origin; p->f.slack = t->slack; p->f.flip = t->flip; p->f.ready = t->ready; }
        else p->f.lost = 1;
        const double before = al_state.to;
        al_state.idle = !t->side;
        if (!al_done(&al_state, &p->f)) continue;
        p->room = al_room(&p->f, before);
        p->lost = al_state.lost;
        p->cost = al_state.cost;
        p->did = al_state.did;
        p->reserve = al_state.reserve;
        if (!t->settled) continue;
        struct al_sum *s = &al_sums[t->side];
        const double held = t->origin - t->asked;
        s->n++;
        s->held += held;
        s->held_n += held > 0.0003;
        s->most = fmax(s->most, held);
        s->lead += p->f.from - p->f.origin - p->did;
        s->lost += p->lost;
        s->done += p->f.to - p->f.origin;
    }
}
// What is known of when the chip will be done with the made picture of this pair, whose parts are all under way; and what it takes for a pair. 0: nothing.
static double al_forecast(u64 frame, u64 now, double *took)
{
    double done = 0;
    int settled;
    if (!al_mode()) return 0;
    os_unfair_lock_lock(&al_lock);
    const struct al_picture *p = al_of((unsigned)frame);
    if (p && al_side(now * 1e-9, &settled) && (done = al_ready(&al_state, &p->f, now * 1e-9)) > 0) {
        done += al_sorted(al_state.made, AL_WORKS, AL_WORKS / 2);
        *took = al_own(&al_state, al_clock);
    }
    os_unfair_lock_unlock(&al_lock);
    return done;
}
static void al_shown(u64 frame, int real, double time)     // when the window really showed it
{
    if (!al_mode() || !(time > 0)) return;
    char line[2][480];
    int lines = 0;
    os_unfair_lock_lock(&al_lock);
    struct al_picture *p = al_of((unsigned)frame);
    const struct al_title *t = &al_titles[(unsigned)frame % AL_RING];
    if (p && real && al_times() && t->nr == (unsigned)frame) {
        const double o = t->origin;                 // all in ms from the title's look at the controller
        const ALFrame *f = &p->f;
        fprintf(stderr, "ANTILAG %u %d%d at %.6f held %.3f slack %.3f ready %.3f flip %.3f called %.3f got %.3f sent %.3f from %.3f made %.3f to %.3f shown %.3f %.3f | did %.3f room %.3f lost %.3f cost %.3f reserve %.3f parts %d%s\n", f->nr, t->side, t->settled, o,
                (o - t->asked) * 1e3, t->slack * 1e3, (f->ready - o) * 1e3, f->flip > 0 ? (f->flip - o) * 1e3 : 0.0, (f->called - o) * 1e3, (f->got - o) * 1e3, (f->sent - o) * 1e3, (f->from - o) * 1e3, f->made > 0 ? (f->made - o) * 1e3 : 0.0,
                (f->to - o) * 1e3, p->shown_made > 0 ? (p->shown_made - o) * 1e3 : 0.0, (time - o) * 1e3, p->did * 1e3, p->room * 1e3, p->lost * 1e3, p->cost * 1e3, p->reserve * 1e3, f->parts, f->lost ? " incomplete" : "");
    }
    if (p && !real) { p->shown_made = p->made++ ? fmin(p->shown_made, time) : time; }         // of several the first: what is told is how long it takes until the player sees something of it
    else if (p && t->nr == (unsigned)frame && t->settled && time > t->origin && time - t->origin < 1) {
        struct al_sum *s = &al_sums[t->side];
        s->shown++;
        s->real += time - t->origin;
        if (p->shown_made > t->origin) { s->made += p->shown_made - t->origin; s->made_n++; s->made_all += p->made; }
    }
    if (!al_told) al_told = time;
    if (time - al_told > (al_mode() == 3 ? 2 * AL_TURN : al_lines ? 30 : 5)) {      // the first one soon: it says that it works
        al_lines++;
        for (int i = 0; i < 2; i++) {
            const struct al_sum *s = &al_sums[i];
            if (!s->n || !s->shown) continue;
            snprintf(line[lines++], sizeof line[0], "winmac_metal: anti-lag %s: %d pictures; from the title's look at the controller to its picture on the screen %.1f ms, to the made one ahead of it %.1f, "
                     "to the graphics chip done with both %.1f; held %.1f ms a picture (%d of them, %.1f at most), %.1f ms ahead of the chip, which waited %.2f ms for it; reserve %.1f ms; "
                     "the screen showed %d pictures and %d made ones",      // the first two times are over these; nothing need be known of what the chip did for them
                     i ? "on" : "off (measured only)", s->n, s->real * 1e3 / s->shown, s->made_n ? s->made * 1e3 / s->made_n : 0.0, s->done * 1e3 / s->n, s->held * 1e3 / s->n, s->held_n, s->most * 1e3,
                     s->lead * 1e3 / s->n, s->lost * 1e3 / s->n, al_state.reserve * 1e3, s->shown, s->made_all);
        }
        memset(al_sums, 0, sizeof al_sums);
        al_told = time;
    }
    os_unfair_lock_unlock(&al_lock);
    for (int i = 0; i < lines; i++) fprintf(stderr, "%s\n", line[i]);
}

// Which look at the controller was picture `nr`'s, the first list of which was recorded by `recorded`; -1: not known. al_lock held.
//
// Every look becomes one picture, in order. So the number of a picture and that of its look are always as far apart, and only that has to be found. The look
// came before anything of the picture was recorded, by what it takes to work out the world: the last one that did is its look. Or it is one of a later picture,
// for the title goes on to that as soon as it records this one (measured: at the very moment its first list is done). So the most that any of the last
// pictures says is right.
#define AL_WORLD 0.004          // the least there is between a look and the first list
static int al_look_of(unsigned nr, double recorded)
{
    const unsigned oldest = al_look_n > AL_LOOKS ? al_look_n - AL_LOOKS : 0;
    unsigned last = al_look_n;                      // they are counted from 1
    while (last > oldest && al_looks[(last - 1) % AL_LOOKS].went > recorded - AL_WORLD) last--;
    if (last == oldest) return -1;
    al_ahead[al_aheads++ % AL_LOOKS] = (int)(nr - last);
    int ahead = al_ahead[0];
    for (unsigned i = 1; i < al_aheads && i < AL_LOOKS; i++) if (al_ahead[i] > ahead) ahead = al_ahead[i];
    last = nr - (unsigned)ahead;
    return last > oldest && last <= al_look_n ? (int)((last - 1) % AL_LOOKS) : -1;
}

// 27: the title's own threads, all times in ns. `what` 0: it begins to hand over picture `picture`, the first list of which it had recorded `ago`. 1: it presents
// that picture, was done with it `ago`, and its lists had lain there for `slack` at least; its clock's tick for it was at `tick` from now, if `apart`. 2: it is
// about to look at the controller, and is held here; `picture` took the last tick of its clock, at `tick`, and they are `apart`, 0: it has no clock.
struct anti_lag_args { u64 what, picture, ago; int64_t tick; u64 apart, slack; };
static NTSTATUS anti_lag(void *args)
{
    const struct anti_lag_args *a = args;
    if (!al_mode()) return 0;
    const unsigned nr = (unsigned)a->picture;
    struct al_title *t = &al_titles[nr % AL_RING];
    const double now = al_now(), tick = now + a->tick * 1e-9, apart = a->apart * 1e-9;
    if (a->what == 0) {
        os_unfair_lock_lock(&al_lock);
        const int look = al_look_of(nr, now - a->ago * 1e-9);
        if (look < 0) t->nr = 0;
        else {
            const struct al_look *l = &al_looks[look];
            *t = (struct al_title){ .nr = nr, .asked = l->asked, .origin = l->went, .side = l->side, .settled = l->settled };
        }
        os_unfair_lock_unlock(&al_lock);
    } else if (a->what == 1) {
        os_unfair_lock_lock(&al_lock);
        if (t->nr == nr) { t->ready = now - a->ago * 1e-9; t->flip = a->apart ? tick : 0; t->slack = a->slack * 1e-9; }
        os_unfair_lock_unlock(&al_lock);
    } else if (a->what == 2) {
        // Held for a little at a time: what the chip has done meanwhile tells better when it will be ready.
        struct al_look l = { .asked = now };
        for (;;) {
            os_unfair_lock_lock(&al_lock);
            l.went = al_now();
            l.side = al_side(now, &l.settled);
            al_clock = apart;
            double held = 0;
            if (l.side && al_aheads >= AL_LOOKS) {
                int ahead = al_ahead[0];
                for (int i = 1; i < AL_LOOKS; i++) if (al_ahead[i] > ahead) ahead = al_ahead[i];
                const unsigned mine = al_look_n + 1 + (unsigned)ahead;
                const struct al_picture *flying = al_of(al_state.nr + 1);
                held = al_hold(&al_state, mine, l.went, flying ? &flying->f : NULL, a->apart ? tick + (int)(mine - nr) * apart : 0);
                held = fmin(held, now + 0.9 * al_pace(&al_state) - l.went);
            }
            if (held < 0.0003) al_looks[al_look_n++ % AL_LOOKS] = l;
            os_unfair_lock_unlock(&al_lock);
            if (held < 0.0003) return 0;
            al_sleep(fmin(held, 0.002));
        }
    }
    return 0;
}
