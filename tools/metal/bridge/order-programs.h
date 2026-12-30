// order-programs.h: every program an order runs, how many calls each of them got, and the passes of the order. Included by metal-bridge.sh ahead of the record of what an order holds (m4_cb_blackbox).
//
// When the GPU loses an order, the log says which programs were in it. An order can change its program a thousand times, and the log had the first 128 different ones and the last 128 changes: what lay
// between was missing, and the program that is looked for can be there. So every change is kept, with the number of calls the order had made by then. Only when an order has failed, or was very slow, is
// that worked out into what the log says: every program once with its calls, and the last changes in their order.
// Always on: a change costs five stores, and an order one copy of its list. That is less than the search through the first 128 that this takes the place of.
//
// The passes are for the question in which part of the order a program ran, and what that part did: each has its kind, its size, the formats of its targets and what it waits for. How many calls it had and
// which programs, the lists above say. A pass costs one record of 48 bytes, and an order has 10 to 60.
enum { OP_COMPUTE, OP_DRAW, OP_KINDS, OP_ORDERS = 64, OP_MOST = 2048, OP_LAST = 128, PL_MOST = 192 };
enum { PL_ALL = 1, PL_PARTS = 2, PL_VERTICES = 4, PL_BLOCK = 8, PL_PARTED = 16, PL_SECOND = 32, PL_LONG = 64 };       // what a pass waits for (pl_waits); PL_LONG: its end is a program that only takes its time (WINMAC_M4_RAY_START=8)
struct op_list { uint32_t n, all, before[OP_MOST], told[OP_MOST], cut, cut_told; u64 program[OP_MOST]; };          // `all` can be more than `n`, if there was no room. cut: the calls ahead of the first one without
struct pl_counts { uint32_t calls, told, builds, copies; };                         // of the order so far. told: calls whose groups or vertices are read from memory. builds: of ray tracing structures
struct pl_pass { uint8_t kind, waits, samples, layers; uint16_t w, h, format[9]; struct pl_counts so_far; };        // format: MTLPixelFormat of the colours and of the depth
struct pl_list { uint32_t n, all; int is_cut[OP_KINDS]; struct pl_counts cut[OP_KINDS]; struct pl_pass pass[PL_MOST]; };      // cut: what the order had made of each kind when the first pass of it without room began
static struct op_list op_open[OP_KINDS], op_orders[OP_ORDERS][OP_KINDS];           // the order that is being made (submit_lock held), and the last ones by their place in m4_cb_bb
static struct pl_list pl_open, pl_orders[OP_ORDERS];
static u64 pl_ever;                                                                // passes that have begun since the start, of all orders: the number of the open one
struct op_program { u64 program; uint32_t calls, told; };

static inline void op_note(int kind, u64 program, uint32_t before, uint32_t told)   // `before`: the calls of this kind so far, `told`: those of them that memory told how much to do
{
    struct op_list *const l = &op_open[kind];
    if (l->all++ >= OP_MOST) {
        if (l->all == OP_MOST + 1) { l->cut = before; l->cut_told = told; }
        return;
    }
    l->program[l->n] = program;
    l->told[l->n] = told;
    l->before[l->n++] = before;
}
static inline struct pl_pass *pl_begin(int kind, struct pl_counts so_far)           // a pass begins. The caller fills in the rest
{
    static struct pl_pass none;                                                     // for those there is no room for
    const int room = pl_open.all++ < PL_MOST;
    pl_ever++;
    if (pl_open.all == 1) memset(pl_open.is_cut, 0, sizeof pl_open.is_cut);
    if (!room && !pl_open.is_cut[kind]) { pl_open.is_cut[kind] = 1; pl_open.cut[kind] = so_far; }
    struct pl_pass *const p = room ? &pl_open.pass[pl_open.n++] : &none;
    *p = (struct pl_pass){ .kind = (uint8_t)kind, .waits = PL_ALL, .so_far = so_far };
    return p;
}
static inline void pl_long(void) { if (pl_open.n && pl_open.n == pl_open.all) pl_open.pass[pl_open.n - 1].waits |= PL_LONG; }
static void op_forget(int place);
static void op_close(int place)                                                     // the open order gets its place among the last ones
{
    op_forget(place);
    for (int k = 0; k < OP_KINDS; k++) {
        const struct op_list *const o = &op_open[k];
        struct op_list *const l = &op_orders[place][k];
        memcpy(l->program, o->program, o->n * sizeof *l->program);
        memcpy(l->before, o->before, o->n * sizeof *l->before);
        memcpy(l->told, o->told, o->n * sizeof *l->told);
        l->n = o->n;
        l->all = o->all;
        l->cut = o->cut;
        l->cut_told = o->cut_told;
        pl_orders[place].is_cut[k] = pl_open.all > PL_MOST && pl_open.is_cut[k];
        pl_orders[place].cut[k] = pl_open.cut[k];
        op_open[k].n = op_open[k].all = 0;
    }
    memcpy(pl_orders[place].pass, pl_open.pass, pl_open.n * sizeof *pl_open.pass);
    pl_orders[place].n = pl_open.n;
    pl_orders[place].all = pl_open.all;
    pl_open.n = pl_open.all = 0;
}
// Every program of a list once, in the order they came. `calls`: all of this kind that the order made, `told`: those that memory told how much to do. Returns how many there are. `to` has room for OP_MOST.
static uint32_t op_each(const struct op_list *l, uint32_t calls, uint32_t told, struct op_program *to)
{
    const uint32_t n = l->n < OP_MOST ? l->n : OP_MOST;
    uint16_t seen[2 * OP_MOST] = { 0 };                                             // by the program: its place in `to` + 1
    uint32_t each = 0;
    for (uint32_t i = 0; i < n; i++) {
        const u64 p = l->program[i];
        uint32_t at = (uint32_t)((p ^ p >> 13) >> 4) & (2 * OP_MOST - 1);
        while (seen[at] && to[seen[at] - 1].program != p) at = (at + 1) & (2 * OP_MOST - 1);
        if (!seen[at]) { to[each].program = p; to[each].calls = to[each].told = 0; seen[at] = (uint16_t)++each; }
        to[seen[at] - 1].calls += (i + 1 < n ? l->before[i + 1] : l->all > n ? l->cut : calls) - l->before[i];
        to[seen[at] - 1].told += (i + 1 < n ? l->told[i + 1] : l->all > n ? l->cut_told : told) - l->told[i];
    }
    return each;
}
// A program by its DXIL hash. One the title did not make has none: then the pipeline's handle.
static int op_name(char *s, size_t n, u64 program)
{
    const u64 dx = m4_ph_get(program);
    return snprintf(s, n, dx ? " %016llx" : " pipe:0x%llx", (unsigned long long)(dx ? dx : program));
}
// ":LI" behind the calls of a program. What the letters mean is said once, ahead of the first that has some.
static int op_letters(char *s, size_t n, const struct op_program *p)
{
    static const struct { uint32_t mark; char letter; } is[] = { { PM_LOCKS, 'L' }, { PM_ORDER, 'O' }, { PM_OWN64, 'A' }, { PM_RAYS, 'R' }, { PM_MESH, 'M' }, { PM_GEOMETRY, 'G' } };
    const uint32_t marks = m4_ph_marks(p->program);
    char l[sizeof is / sizeof is[0] + 2];
    int k = 0;
    for (size_t i = 0; i < sizeof is / sizeof is[0]; i++) if (marks & is[i].mark) l[k++] = is[i].letter;
    if (p->told) l[k++] = 'I';
    l[k] = 0;
    return k ? snprintf(s, n, ":%s", l) : 0;
}
// `what`: "slow-cb-cs". Eight programs in a line.
static void op_say(const char *what, const struct op_list *l, uint32_t calls, uint32_t told)
{
    struct op_program p[OP_MOST];
    const uint32_t each = op_each(l, calls, told, p), n = l->n < OP_MOST ? l->n : OP_MOST, from = n > OP_LAST ? n - OP_LAST : 0;
    char s[8 * 40 + 1];
    for (uint32_t i = 0; i < each;) {
        const uint32_t first = i;
        int k = 0;
        for (; i < each && i < first + 8; i++) {
            k += op_name(s + k, sizeof s - (size_t)k, p[i].program);
            k += snprintf(s + k, sizeof s - (size_t)k, " x%u", p[i].calls);
            k += op_letters(s + k, sizeof s - (size_t)k, &p[i]);
        }
        fprintf(stderr, "  [%s each once, with its calls %u-%u/%u]%s\n", what, first + 1, i, each, s);
    }
    if (l->all > n) fprintf(stderr, "  [%s] no room for the last %u changes of the program, so there may be more programs, and the last calls are not counted\n", what, l->all - n);
    for (uint32_t i = from; i < n;) {
        const uint32_t first = i;
        int k = 0;
        for (; i < n && i < first + 8; i++) k += op_name(s + k, sizeof s - (size_t)k, l->program[i]);
        fprintf(stderr, "  [%s in order %u-%u/%u]%s\n", what, first + 1, i, l->all, s);
    }
}

// ---- in words ----
struct pl_sum { uint32_t programs, unknown, own, calls, told, with[PM_GEOMETRY + 1][2]; };              // with[a mark]: programs that have it, and their calls. own: this library's own programs
static struct pl_sum pl_add(const struct op_program *p, uint32_t n)
{
    struct pl_sum s = { 0 };
    for (uint32_t i = 0; i < n; i++) {
        const uint32_t marks = m4_ph_marks(p[i].program);
        s.programs++;
        s.calls += p[i].calls;
        s.told += p[i].told;
        if (!(marks & PM_KNOWN)) { if (m4_ph_get(p[i].program)) s.unknown++; else s.own++; }
        for (uint32_t m = PM_LOCKS; m <= PM_GEOMETRY; m <<= 1) if (marks & m) { s.with[m][0]++; s.with[m][1] += p[i].calls; }
    }
    return s;
}
static const char *pl_end(uint32_t n) { return n == 1 ? "" : "s"; }
// ", 4 use locks (103 calls)" for each mark that some have. `none`: the marks to name even if no program has them.
static int pl_marks(char *s, size_t n, const struct pl_sum *is, uint32_t none)
{
    static const struct { uint32_t mark; const char *one, *more; } say[] = {
        { PM_LOCKS, "uses locks", "use locks" }, { PM_ORDER, "draws in the GPU's order", "draw in the GPU's order" }, { PM_OWN64, "uses the GPU's own 64-bit maximum", "use the GPU's own 64-bit maximum" },
        { PM_RAYS, "traces rays", "trace rays" }, { PM_MESH, "is a mesh program", "are mesh programs" }, { PM_GEOMETRY, "has a geometry program", "have a geometry program" } };
    int k = 0;
    for (size_t i = 0; i < sizeof say / sizeof say[0]; i++) {
        const uint32_t *const w = is->with[say[i].mark];
        if (!w[0] && !(none & say[i].mark)) continue;
        k += snprintf(s + k, n - (size_t)k, "%s%u %s", k ? ", " : "", w[0], w[0] == 1 ? say[i].one : say[i].more);
        if (w[0]) k += snprintf(s + k, n - (size_t)k, " (%u call%s)", w[1], pl_end(w[1]));
    }
    if (is->unknown) k += snprintf(s + k, n - (size_t)k, "%sof %u nothing is known", k ? ", " : "", is->unknown);
    return k;
}
// The line for people: what kind of work this was. `all`: the counts of the whole order, by the kind of its calls.
static void pl_words(int place, u64 submission, const char *queue, const struct pl_counts all[OP_KINDS])
{
    const struct pl_list *const l = &pl_orders[place];
    struct op_program p[OP_MOST];
    uint32_t passes[OP_KINDS] = { 0 };
    for (uint32_t i = 0; i < l->n; i++) passes[l->pass[i].kind == OP_DRAW]++;
    char s[2][900];
    struct pl_sum is[OP_KINDS];
    for (int k = 0; k < OP_KINDS; k++) {
        is[k] = pl_add(p, op_each(&op_orders[place][k], all[k].calls, all[k].told, p));
        pl_marks(s[k], sizeof s[k], &is[k], k == OP_DRAW ? PM_LOCKS : PM_LOCKS | PM_RAYS);
    }
    char more[200] = "";
    int k = 0;
    if (all[OP_COMPUTE].builds) k += snprintf(more + k, sizeof more - (size_t)k, "; %u build%s of ray tracing structures", all[OP_COMPUTE].builds, pl_end(all[OP_COMPUTE].builds));
    if (l->all > l->n || op_orders[place][0].all > op_orders[place][0].n || op_orders[place][1].all > op_orders[place][1].n) snprintf(more + k, sizeof more - (size_t)k, "; there was more than the lists have room for");
    fprintf(stderr, "[winmac-hang] order of submission %llu (%s queue) in words: %u drawing pass%s with %u call%s, %u computing pass%s with %u call%s (%u told by memory how much to do); "
            "of %u drawing program%s %s; of %u computing program%s %s%s\n", (unsigned long long)submission, queue, passes[OP_DRAW], passes[OP_DRAW] == 1 ? "" : "es", all[OP_DRAW].calls, pl_end(all[OP_DRAW].calls),
            passes[OP_COMPUTE], passes[OP_COMPUTE] == 1 ? "" : "es", all[OP_COMPUTE].calls, pl_end(all[OP_COMPUTE].calls), all[OP_COMPUTE].told,
            is[OP_DRAW].programs, pl_end(is[OP_DRAW].programs), s[OP_DRAW], is[OP_COMPUTE].programs, pl_end(is[OP_COMPUTE].programs), s[OP_COMPUTE], more);
}
static int pl_format(char *s, size_t n, uint16_t format)
{
    static const struct { uint16_t is; const char *name; } names[] = {
        { 10, "R8" }, { 13, "R8Uint" }, { 20, "R16" }, { 23, "R16Uint" }, { 25, "R16Float" }, { 30, "RG8" }, { 53, "R32Uint" }, { 55, "R32Float" }, { 60, "RG16" }, { 62, "RG16Snorm" }, { 63, "RG16Uint" },
        { 65, "RG16Float" }, { 70, "RGBA8" }, { 71, "RGBA8-sRGB" }, { 73, "RGBA8Uint" }, { 80, "BGRA8" }, { 81, "BGRA8-sRGB" }, { 90, "RGB10A2" }, { 92, "RG11B10Float" }, { 94, "BGR10A2" }, { 103, "RG32Uint" },
        { 105, "RG32Float" }, { 110, "RGBA16" }, { 113, "RGBA16Uint" }, { 115, "RGBA16Float" }, { 123, "RGBA32Uint" }, { 125, "RGBA32Float" }, { 250, "depth16" }, { 252, "depth32" }, { 253, "stencil8" },
        { 260, "depth32+stencil8" } };
    for (size_t i = 0; i < sizeof names / sizeof names[0]; i++) if (names[i].is == format) return snprintf(s, n, " %s", names[i].name);
    return snprintf(s, n, " format-%u", format);
}
static const char *pl_waits(uint8_t w)              // "" for the usual, all before it
{
    if (w & PL_PARTED) return "; goes on where the pass before was parted";
    if (w & PL_SECOND) return "; on the second queue";
    if (w & PL_PARTS) return w & PL_BLOCK ? "; its vertices wait for the last computing pass, its pixels for the last drawing pass, both for ray tracing structures"
                                          : "; its vertices wait for the last computing pass, its pixels for the last drawing pass";
    if (w & PL_VERTICES) return "; waits for the vertices of the pass before it, not for its pixels";
    return w & PL_BLOCK ? "; waits for all before it and for ray tracing structures" : "";
}
// Each pass in its order: its kind, its size, the formats of its targets, its calls, its programs.
static void pl_say(int place, const struct pl_counts all[OP_KINDS])
{
    const struct pl_list *const l = &pl_orders[place];
    const uint32_t n = l->n < PL_MOST ? l->n : PL_MOST;
    struct op_program p[OP_MOST];
    struct op_list part;                            // the changes of the program within one pass
    if (n) fprintf(stderr, "  [slow-cb-pass] %u pass%s in their order. Each waits for all before it, if it says nothing else\n", l->all, l->all == 1 ? "" : "es");
    for (uint32_t i = 0; i < n; i++) {
        const struct pl_pass *const a = &l->pass[i];
        struct pl_counts to = l->is_cut[a->kind] ? l->cut[a->kind] : all[a->kind];
        for (uint32_t j = i + 1; j < n; j++) if (l->pass[j].kind == a->kind) { to = l->pass[j].so_far; break; }
        const struct pl_counts from = a->so_far;
        const struct op_list *const o = &op_orders[place][a->kind];
        uint32_t e = 0, each = 0;
        const uint32_t most = o->n < OP_MOST ? o->n : OP_MOST;
        while (e + 1 < most && o->before[e + 1] <= from.calls) e++;                 // the one that is set when the first call comes
        part.n = part.all = 0;
        // Behind the last change of the program that had room nobody knows which programs ran.
        const int cut = o->all > most && o->cut < to.calls;
        const uint32_t known = !cut ? to.calls : o->cut > from.calls ? o->cut : from.calls, known_told = !cut ? to.told : o->cut_told > from.told ? o->cut_told : from.told;
        for (; e < most && o->before[e] < known; e++) {
            part.program[part.n] = o->program[e];
            part.before[part.n] = o->before[e] > from.calls ? o->before[e] - from.calls : 0;
            part.told[part.n++] = o->told[e] > from.told ? o->told[e] - from.told : 0;
        }
        part.all = part.n;
        if (known > from.calls) each = op_each(&part, known - from.calls, known_told - from.told, p);
        const struct pl_sum is = pl_add(p, each);
        char s[1200];
        int k = 0;
        if (a->kind == OP_DRAW) {
            k += snprintf(s + k, sizeof s - (size_t)k, "draw %ux%u", a->w, a->h);
            if (a->layers > 1) k += snprintf(s + k, sizeof s - (size_t)k, "x%u", a->layers);
            if (a->samples > 1) k += snprintf(s + k, sizeof s - (size_t)k, " %u samples", a->samples);
            for (int f = 0; f < 9; f++) if (a->format[f]) k += pl_format(s + k, sizeof s - (size_t)k, a->format[f]);
        } else k += snprintf(s + k, sizeof s - (size_t)k, "compute");
        const int computes = a->kind == OP_COMPUTE;                                 // builds and copies are never in a pass that draws
        const uint32_t calls = to.calls - from.calls, told = to.told - from.told, builds = computes ? to.builds - from.builds : 0, copies = computes ? to.copies - from.copies : 0;
        k += snprintf(s + k, sizeof s - (size_t)k, ", %u call%s", calls, pl_end(calls));
        if (told) k += snprintf(s + k, sizeof s - (size_t)k, " (%u told by memory)", told);
        if (builds) k += snprintf(s + k, sizeof s - (size_t)k, ", %u build%s of ray tracing structures", builds, pl_end(builds));
        if (copies) k += snprintf(s + k, sizeof s - (size_t)k, ", %u cop%s", copies, copies == 1 ? "y" : "ies");
        if (each) {
            k += snprintf(s + k, sizeof s - (size_t)k, ", %u program%s from", each, pl_end(each));
            k += op_name(s + k, sizeof s - (size_t)k, p[0].program);
            k += snprintf(s + k, sizeof s - (size_t)k, " on");
            char m[700];
            if (pl_marks(m, sizeof m, &is, 0)) k += snprintf(s + k, sizeof s - (size_t)k, ": %s", m);
        }
        if (each && known < to.calls) k += snprintf(s + k, sizeof s - (size_t)k, ", and %u call%s of programs that are not known", to.calls - known, pl_end(to.calls - known));
        else if (known < to.calls) k += snprintf(s + k, sizeof s - (size_t)k, ", of programs that are not known");
        fprintf(stderr, "  [slow-cb-pass %u] %s%s%s\n", i + 1, s, pl_waits(a->waits), a->waits & PL_LONG ? "; at its end a program that only takes its time" : "");
    }
    if (l->all > n) fprintf(stderr, "  [slow-cb-pass] no room for the last %u of them\n", l->all - n);
}

// ---- beside one that went well ----
// What was special about the order that hung? No log could say it, for it had no other one to compare. The lists of the last 64 orders are here anyway, so the last one like it that went well is laid beside
// it: how much more or less it did, and the programs that only one of the two had. An order that ends well costs the note that it did.
struct op_well { u64 submission; double ms; int queue; struct pl_counts all[OP_KINDS]; };
static struct op_well op_wells[OP_ORDERS];                                          // by their place
static _Atomic int op_is_well[OP_ORDERS];                                           // 0: that place has no order that went well, or its lists are being written
static void op_forget(int place) { atomic_store(&op_is_well[place], 0); }
static void op_went_well(int place, u64 submission, int queue, double ms, struct pl_counts computes, struct pl_counts draws)    // on a handler's thread
{
    op_wells[place] = (struct op_well){ submission, ms, queue, { computes, draws } };
    atomic_store(&op_is_well[place], 1);
}
static int op_by_program(const void *a, const void *b) { const u64 x = ((const struct op_program *)a)->program, y = ((const struct op_program *)b)->program; return x < y ? -1 : x > y; }
static uint32_t op_sorted(int place, int kind, const struct pl_counts *all, struct op_program *to)      // its programs once, by their handles
{
    const uint32_t n = op_each(&op_orders[place][kind], all[kind].calls, all[kind].told, to);
    qsort(to, n, sizeof *to, op_by_program);
    return n;
}
// Takes out of `a` what is in `b` as well, returns how many are left.
static uint32_t op_only(struct op_program *a, uint32_t n, const struct op_program *b, uint32_t m)
{
    uint32_t left = 0;
    for (uint32_t i = 0, k = 0; i < n; i++) {
        while (k < m && b[k].program < a[i].program) k++;
        if (k == m || b[k].program != a[i].program) a[left++] = a[i];
    }
    return left;
}
static int op_names(char *s, size_t n, const struct op_program *p, uint32_t have, const char *what)     // "9 drawing programs: abc x3:L ... and 1 more"
{
    int k = snprintf(s, n, "%u %s program%s:", have, what, pl_end(have));
    for (uint32_t i = 0; i < have && i < 8; i++) {
        k += op_name(s + k, n - (size_t)k, p[i].program);
        k += snprintf(s + k, n - (size_t)k, " x%u", p[i].calls);
        k += op_letters(s + k, n - (size_t)k, &p[i]);
    }
    if (have > 8) k += snprintf(s + k, n - (size_t)k, " and %u more", have - 8);
    return k;
}
static void op_beside(int place, u64 submission, int queue, const char *name, const struct pl_counts all[OP_KINDS])
{
    struct op_program mine[OP_MOST], its[OP_MOST];
    uint32_t have[OP_KINDS], same[OP_ORDERS] = { 0 }, more[OP_ORDERS] = { 0 };      // more: how many programs both have together, without the same ones
    for (int k = 0; k < OP_KINDS; k++) {
        have[k] = op_sorted(place, k, all, mine);
        for (int i = 0; i < OP_ORDERS; i++) {
            if (i == place || !atomic_load(&op_is_well[i]) || op_wells[i].queue != queue) continue;
            const uint32_t n = op_sorted(i, k, op_wells[i].all, its), only = op_only(its, n, mine, have[k]);
            same[i] += n - only;
            more[i] += have[k] + only - (n - only);
        }
    }
    int best = -1;
    double part = 0;
    for (int i = 0; i < OP_ORDERS; i++) {
        const double is = same[i] && atomic_load(&op_is_well[i]) ? (double)same[i] / (same[i] + more[i]) : 0;
        if (is >= .3 && (is > part || (is == part && op_wells[i].submission > op_wells[best].submission))) { part = is; best = i; }
    }
    if (best < 0) { fprintf(stderr, "[winmac-hang] order of submission %llu (%s queue), beside others: none of the last %d that went well is like it\n", (unsigned long long)submission, name, OP_ORDERS - 1); return; }
    const struct op_well w = op_wells[best];
    const uint32_t passes = pl_orders[best].all;
    char s[2][OP_KINDS][8 * 60 + 80] = { 0 };                                       // what only this one has, and what only that one
    for (int k = 0; k < OP_KINDS; k++) for (int there = 0; there < 2; there++) {
        const uint32_t a = op_sorted(place, k, all, mine), b = op_sorted(best, k, w.all, its), only = there ? op_only(its, b, mine, a) : op_only(mine, a, its, b);
        if (only) op_names(s[there][k], sizeof s[there][k], there ? its : mine, only, k == OP_DRAW ? "drawing" : "computing");
    }
    if (!atomic_load(&op_is_well[best])) return;                                    // its place went to a new order while this looked: nothing of it is sure
    fprintf(stderr, "[winmac-hang] order of submission %llu (%s queue), beside submission %llu, which went well in %.2f ms (%.0f %% of the programs of both are the same): %u passes, there %u; %u drawing calls, "
            "there %u; %u computing calls, there %u\n", (unsigned long long)submission, name, (unsigned long long)w.submission, w.ms, 100 * part, pl_orders[place].all, passes, all[OP_DRAW].calls,
            w.all[OP_DRAW].calls, all[OP_COMPUTE].calls, w.all[OP_COMPUTE].calls);
    for (int there = 0; there < 2; there++) {
        const char *const draws = s[there][OP_DRAW], *const computes = s[there][OP_COMPUTE];
        if (*draws || *computes) fprintf(stderr, "  [slow-cb-beside] only in %s: %s%s%s\n", there ? "that one" : "this one", draws, *draws && *computes ? "; " : "", computes);
    }
}
