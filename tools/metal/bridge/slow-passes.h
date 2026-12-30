// slow-passes.h: when the pictures suddenly take the GPU many times as long, the log names the pass that does it. Included by metal-bridge.sh behind what the time marks say.
//
// A session can run well for minutes and with four pictures a second from then on, and nothing fails: one order takes a fifth of a second in every picture. The log had the order, but not which of its
// passes it was. Time marks at every pass say that. They cost some time in each picture, though, so nobody has them on when it begins, and later it does not come again. So this looks at how long the GPU
// needed for each picture, which the bridge knows anyway, and sets the marks once it has happened: for one picture at every pass, and if the longest turns out to be a computing one, which can run two
// hundred programs, for one more picture around each program. Nothing runs side by side in that one, so it takes longer still, and it is one slow picture among many. Where the longest order
// would then be one that macOS may end, there is no such picture: the game would lose the order only because somebody looked.
//
// It has happened when five pictures in a row, 1.5 s of them together, took 100 ms or more each and three times as long as the middle of the 32 before them. A long picture now and then is not that: in 197
// rides of ours, 930,000 pictures, it did not happen once.
// WINMAC_M4_SLOW_PASSES=<times>: how often in a session, 3 without it, 0: never. A minute or more is between two of them. As long as nothing is slow, no mark is set and no memory is taken for any.
enum { SP_BEFORE = 32, SP_ENOUGH = 16, SP_ROW = 5, SP_ORDERS = 8, SP_LISTED = 6 };
#define SP_SLOW 100.                                // ms: a picture under it is never slow
#define SP_TOGETHER 1500.                           // ms: so long all of the row
#define SP_SMALL 10.                                // ms: less than that is a menu or a loading screen, and the way from there into the title is no sudden slowness
#define SP_AGAIN 60.                                // s
#define SP_PARTED 250.                              // ms: if the longest order takes this long, nothing is measured program by program. Twice as long is half a second, and such an order macOS ends when it needs the GPU
static struct {
    u64 picture;                                    // the one whose orders are ending
    double ms, longest;                             // how long they took so far, and the longest of them
    char kind;                                      // which kind that was, as in the lines with GPUCLOCK
    float before[SP_BEFORE];                        // the last pictures that were not slow
    uint32_t n, row;                                // how many there were; how many slow ones in a row
    double since, took, again;                      // s: when the row began; ms: how long it took together; s: from when on it may be measured again
    int times, open;                                // how often it was measured; it goes on
} sp;
static os_unfair_lock sp_lock = OS_UNFAIR_LOCK_INIT;
static _Atomic u64 sp_passes, sp_programs;          // the picture that gets a mark at every pass, and the one that gets one around every computing program. 0: none
static _Atomic uint32_t sp_worth, sp_told;          // ms: an order under it is not worth telling, a tenth of such a picture. How many orders of this time were told
static _Atomic int sp_finer;                        // the second picture may still be asked for

static int sp_times(void)
{
    static int n = -1;
    if (n < 0) { const char *e = getenv("WINMAC_M4_SLOW_PASSES"); n = e && e[0] ? atoi(e) : 3; n = n < 0 ? 0 : n; }
    return n;
}
static const char *sp_kind(char kind)
{
    return kind == '4' || kind == 'i' ? "the title's own work" : kind == 'm' ? "the upscaling by MetalFX" : kind == 'p' ? "the picture for the screen" : "frame generation";
}
static double sp_middle(void)
{
    float a[SP_BEFORE];
    const uint32_t n = sp.n < SP_BEFORE ? sp.n : SP_BEFORE;
    for (uint32_t i = 0, k; i < n; i++) { for (k = i; k && a[k - 1] > sp.before[i]; k--) a[k] = a[k - 1]; a[k] = sp.before[i]; }
    return n ? a[n / 2] : 0;
}
// A picture is complete: at `now` (s) an order of a later one has ended. sp_lock held.
static void sp_over(double now)
{
    const double ms = sp.ms, middle = ms >= SP_SLOW ? sp_middle() : 0;
    const int marks = sp.picture == atomic_load_explicit(&sp_passes, memory_order_relaxed) ? 1 : sp.picture == atomic_load_explicit(&sp_programs, memory_order_relaxed) ? 2 : 0;
    if (marks && sp.picture) hf_sag("[winmac-slow] picture %llu, the one with a mark %s, took the GPU %.0f ms\n", (unsigned long long)sp.picture, marks == 1 ? "at every pass" : "around every program", ms);
    if (ms < SP_SLOW || sp.n < SP_ENOUGH || ms < 3 * middle) {
        if (sp.open) hf_sag("[winmac-slow] over after %.0f s and %u pictures: picture %llu took the GPU %.0f ms\n", now - sp.since, sp.row, (unsigned long long)sp.picture, ms);
        if (ms >= SP_SMALL) sp.before[sp.n++ % SP_BEFORE] = (float)ms;
        sp.open = 0;
        sp.row = 0;
        sp.took = 0;
        return;
    }
    if (!sp.row++) sp.since = now - ms / 1e3;
    sp.took += ms;
    if (sp.row < SP_ROW || sp.took < SP_TOGETHER || sp.times >= sp_times() || now < sp.again) return;
    const u64 next = atomic_load_explicit(&tm_bild, memory_order_relaxed) + 1;
    sp.times++;
    sp.open = 1;
    sp.again = now + SP_AGAIN;
    atomic_store(&sp_worth, (uint32_t)(sp.took / sp.row / 10));
    atomic_store(&sp_told, 0);
    atomic_store(&sp_finer, sp.longest < SP_PARTED);
    atomic_store(&sp_passes, next);
    hf_sag("[winmac-slow] the last %u pictures took the GPU %.0f ms each, %.0f ms was the middle of those before. The longest order of picture %llu took %.0f ms, %s. Picture %llu gets a mark at every pass, "
           "to say where the time goes (%d of %d times at most, WINMAC_M4_SLOW_PASSES)\n", sp.row, sp.took / sp.row, middle, (unsigned long long)sp.picture, sp.longest, sp_kind(sp.kind), (unsigned long long)next,
           sp.times, sp_times());
    if (ov_slow()) hf_sag("[winmac-slow] that began right after an error of the GPU. The player reads over the picture that the game has to be started again (WINMAC_SLOW_NOTE)\n");
}
// An order has ended: its kind, the picture it belongs to (0: the one whose orders are ending), when it ran (s), and whether it went well. For one that did not there are the lines of a hang.
static void sp_order(char kind, u64 picture, double from, double to, int well)
{
    if (!sp_times() || !well || !(from > 0 && to > from && to - from < 60)) return;
    const double ms = (to - from) * 1e3;
    os_unfair_lock_lock(&sp_lock);
    if (picture > sp.picture) { sp_over(to); sp.picture = picture; sp.ms = sp.longest = 0; }
    sp.ms += ms;                                    // the orders of a picture end in turn, those of the next one behind them
    if (ms > sp.longest) { sp.longest = ms; sp.kind = kind; }
    os_unfair_lock_unlock(&sp_lock);
}
// How the passes of the submission that is being made get their marks: 0 none, 1 at every pass, 2 around every computing program, too. `anyway`: how they would without this. submit_lock held.
static int sp_now(u64 picture, int anyway)
{
    sp_how = !picture ? 0 : picture == atomic_load_explicit(&sp_passes, memory_order_relaxed) ? 1 : picture == atomic_load_explicit(&sp_programs, memory_order_relaxed) ? 2 : 0;
    if (mk_none) sp_how = 0;
    sp_only = sp_how && !anyway;
    if (anyway && sp_how) sp_how = anyway;
    return anyway ? anyway : sp_how;
}

struct sp_part { u64 program, ticks; const struct m4_prof_pass *pass; uint32_t place, parts, calls, told; double groups; };       // place: of the pass in its order, from 1 on
static int sp_by_program(const void *a, const void *b)
{
    const struct sp_part *const x = a, *const y = b;
    return x->program != y->program ? x->program < y->program ? -1 : 1 : x->place < y->place ? -1 : x->place > y->place;
}
static int sp_by_time(const void *a, const void *b)
{
    const struct sp_part *const x = a, *const y = b;
    return x->ticks != y->ticks ? x->ticks > y->ticks ? -1 : 1 : x->place < y->place ? -1 : x->place > y->place;
}
// "; 271 dispatches (41 told 12345 groups together by memory); with locks (1), rays (3)". The number in the brackets: so many of its programs.
static void sp_what(char *s, size_t n, const struct sp_part *a)
{
    static const struct { uint32_t mark; const char *does; } say[] = { { PM_LOCKS, "locks" }, { PM_ORDER, "the GPU's order" }, { PM_OWN64, "the GPU's own 64-bit maximum" }, { PM_RAYS, "rays" },
                                                                       { PM_MESH, "mesh programs" }, { PM_GEOMETRY, "geometry programs" } };
    const struct m4_prof_pass *const p = a->pass;
    const struct { uint32_t n; const char *of; } is[] = { { a->calls, "dispatches" }, { p->direct_draws + p->ind_draws, "draws" }, { p->blas, "ray tracing structures" }, { p->tlas, "scenes of them" },
                                                          { p->kind == 3 ? p->ops : p->blit + p->as_cp + p->pos_cp, "copies" } };
    int k = 0;
    s[0] = 0;
    for (size_t i = 0; i < sizeof is / sizeof is[0]; i++) if (is[i].n && k < (int)n) k += snprintf(s + k, n - (size_t)k, "%s%u %s", k ? ", " : "; ", is[i].n, is[i].of);
    if (a->told && k < (int)n) k += snprintf(s + k, n - (size_t)k, " (%u told %.0f groups together by memory)", a->told, a->groups);
    int with = 0;
    for (size_t i = 0; i < sizeof say / sizeof say[0]; i++) {
        uint32_t have = 0;
        for (int q = 0; q < p->n_pipes; q++) have += (m4_ph_marks(p->pipes[q]) & say[i].mark) != 0;
        if (!have || k >= (int)n) continue;
        k += snprintf(s + k, n - (size_t)k, p->n_pipes > 1 ? "%s%s (%u)" : "%s%s", with++ ? ", " : "; with ", say[i].does, have);
    }
}
// An order whose marks were set because of this has ended. `t`: its `marks` time marks. `without`: passes that got none. `place`: of the order in m4_cb_bb.
static void sp_tell(const struct m4_prof_pass *pass, uint32_t n, const u64 *t, uint32_t marks, uint32_t without, int how, u64 submission, const char *queue, double ms, int place)
{
    const uint32_t worth = atomic_load(&sp_worth);
    if (!n || ms < worth || atomic_fetch_add(&sp_told, 1) >= 2 * SP_ORDERS) return;
    struct sp_part *const part = malloc(n * sizeof *part);
    if (!part) return;
    uint32_t m = 0;
    u64 all = 0;
    for (uint32_t i = 0; i < n; i++) {
        const struct m4_prof_pass *const p = &pass[i];
        const u64 a = p->s_idx < marks ? t[p->s_idx] : 0, b = p->e_idx < marks ? t[p->e_idx] : 0;
        if (!m4_marke_da(a) || !m4_marke_da(b)) { without++; continue; }
        struct sp_part *const is = &part[m++];
        *is = (struct sp_part){ .program = how == 2 && p->kind == 1 && p->n_pipes == 1 ? p->pipes[0] : 0, .ticks = b > a ? b - a : 0, .pass = p, .place = i + 1, .parts = 1, .calls = p->disp + p->ind_disp };
        if (p->ind_disp) is->told = gc_told(place, p->gc_from, p->gc_n, &is->groups);
        all += is->ticks;
    }
    if (how == 2) {                                 // a program can run in many places of an order: all of them together
        const uint32_t alone = m;
        qsort(part, m, sizeof *part, sp_by_program);
        m = 0;
        for (uint32_t i = 0; i < alone; i++) {
            struct sp_part *const to = m ? &part[m - 1] : NULL, is = part[i];
            if (!to || !is.program || to->program != is.program) { part[m++] = is; continue; }
            to->ticks += is.ticks; to->parts += is.parts; to->calls += is.calls; to->told += is.told; to->groups += is.groups;
        }
    }
    qsort(part, m, sizeof *part, sp_by_time);
    hf_sag("[winmac-slow] order of submission %llu (%s queue): %.1f ms, %.1f of them in its %u %s. The longest:\n", (unsigned long long)submission, queue, ms, (double)all / 24e3, n,
           how == 2 ? "parts, with every computing program by itself" : "passes");
    for (uint32_t i = 0; i < m && i < SP_LISTED && (!i || part[i].ticks * 50 >= all); i++) {
        const struct sp_part *const a = &part[i];
        char is[200], what[400], where[60];
        m4_marken_pass(is, sizeof is, a->pass);
        sp_what(what, sizeof what, a);
        if (a->parts > 1) snprintf(where, sizeof where, "%u places, the first %u", a->parts, a->place);
        else snprintf(where, sizeof where, "%s %u of %u", how == 2 ? "part" : "pass", a->place, n);
        hf_sag("[winmac-slow]   %.2f ms: %s (%s%s)\n", (double)a->ticks / 24e3, where, is, what);
    }
    if (without) hf_sag("[winmac-slow]   %u more have no time\n", without);
    const struct m4_prof_pass *const p = m ? part[0].pass : NULL;
    if (p && p->n_pipes > 2) {
        char s[M4_PROF_PASS_MAX_PIPES * 20 + 1];
        int k = 0;
        for (int q = 0; q < p->n_pipes && k < (int)sizeof s - 24; q++) { char name[32]; k += snprintf(s + k, sizeof s - (size_t)k, " %s", m4_marken_prog(name, p->pipes[q])); }
        hf_sag("[winmac-slow]   the programs of the longest%s:%s\n", p->pipes_overflow ? ", the first 64" : "", s);
    }
    // Which of its programs is it? The next picture says it.
    if (how == 1 && p && p->kind == 1 && p->n_pipes > 1 && (double)part[0].ticks / 24e3 >= worth && atomic_exchange(&sp_finer, 0))
        atomic_store(&sp_programs, atomic_load_explicit(&tm_bild, memory_order_relaxed) + 1);
    free(part);
}
