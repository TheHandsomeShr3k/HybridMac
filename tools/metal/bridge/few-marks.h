// few-marks.h: a handful of time marks in every order, so that already the first hang says in which part of an order the GPU stood. Included by metal-bridge.sh behind order-programs.h.
//
// Marks at every pass say it to the pass, but there are some hundred in a picture and they cost time, so they come on only when an order was lost (marks-after-error.h). Most sessions that hang lose one
// order and end with it, and the one thing nobody knew afterwards was the place. These marks are few: one ahead of and one behind each pass that traces rays, for that is where nearly all the hangs of an
// M4 were, and besides them one at every eighth pass, which is none in a small order and about four in a large one. An upscaler that works inside the order has one on each side, too: FSR 4, and MetalFX where it is not an order of its own (mfx-direct.h).
// The wires that are drawn again behind it (wire-overlay.h) have one behind them.
//
// An order that never ends is lost as well, only that nobody reports it: the emergency brake ends the game first. So the flight recorder asks for its marks while it is open (HF_MEHR).
//
// WINMAC_M4_FEW_MARKS=1, 0 (off) without it: what they cost has to be measured in the game first. While every pass has marks anyway, these are left out.
// The GPU writes a mark when all work ahead of it is done, and what comes behind does not wait for it. So a mark that is missing says that a pass ahead of it had not ended.
enum { FM_ORDERS = 64, FM_MOST = 16, FM_EVERY = 8, FM_FIRST = 8, FM_KNOWN = 256 };
struct fm_mark { uint16_t behind; uint8_t rays, scaled, wires; };       // how many passes of the order are ahead of it; whether the last of them traces rays; whether an upscaler came behind them, too (1: FSR 4, 2: MetalFX); whether the last of them drew the wires again
struct fm_order { uint32_t n; struct fm_mark mark[FM_MOST]; };
static struct fm_order fm_open, fm_orders[FM_ORDERS];           // the order that is being made (submit_lock held), and the last ones by their place in m4_cb_bb
static id fm_heap;                                              // FM_MOST marks for each of these places
static u64 fm_first[FM_FIRST];                                  // what passes began with that turned out to trace rays
static uint32_t fm_first_n, fm_from;                            // fm_from: the changes of the program ahead of the open pass
static u64 fm_begins;                                           // and what that pass begins with

static int fm_on(void)
{
    static int on = -1;
    if (on < 0) {
        const char *e = getenv("WINMAC_M4_FEW_MARKS");
        on = e && atoi(e) > 0;
        if (on) fprintf(stderr, "winmac_metal: WINMAC_M4_FEW_MARKS=1: time marks around the passes that trace rays and at every %dth pass, for the case that the GPU stops\n", FM_EVERY);
    }
    return on > 0;
}
static int fm_rays(u64 program)                                 // whether it traces them. Asked some hundred times a picture, so the last answers are kept
{
    static struct { u64 program; int is; } known[FM_KNOWN];
    const size_t at = (size_t)((program ^ program >> 12) >> 4) & (FM_KNOWN - 1);
    if (known[at].program != program) { known[at].program = program; known[at].is = (m4_ph_marks(program) & PM_RAYS) != 0; }
    return known[at].is;
}
static void fm_set(id<MTL4CommandBuffer> cb, uint32_t place, struct fm_mark m) API_AVAILABLE(macos(26.0))
{
    static int none;
    const uint32_t n = fm_open.n;
    if (none || n >= FM_MOST) return;
    if (n && fm_open.mark[n - 1].behind == m.behind && fm_open.mark[n - 1].scaled == m.scaled) return;     // there is one already
    if (!fm_heap) {
        MTL4CounterHeapDescriptor *const d = [MTL4CounterHeapDescriptor new];
        d.type = MTL4CounterHeapTypeTimestamp;
        d.count = FM_ORDERS * FM_MOST;
        fm_heap = [device newCounterHeapWithDescriptor:d error:NULL];
        if (!fm_heap) { none = 1; fprintf(stderr, "winmac_metal: Metal gives out no memory for time marks, so there are none (WINMAC_M4_FEW_MARKS)\n"); return; }
    }
    const id<MTL4CounterHeap> heap = fm_heap;
    if (!n) [heap invalidateCounterRange:NSMakeRange(place * FM_MOST, FM_MOST)];
    [cb writeTimestampIntoHeap:heap atIndex:place * FM_MOST + n];
    fm_open.mark[fm_open.n++] = m;
}
// A pass is about to begin. `first`: the program it begins with, or the kind of the command where that builds a ray tracing structure; 0: anything else.
static void fm_ahead(id<MTL4CommandBuffer> cb, uint32_t place, u64 first) API_AVAILABLE(macos(26.0))
{
    const uint32_t behind = pl_open.all;
    const int wires = first == K_WIRE_RESOLVE;                  // the pass ahead of it has just drawn them
    int here = behind && (behind % FM_EVERY == 0 || wires);
    if (first > 0xffff && !here) here = fm_rays(first);
    for (uint32_t i = 0; i < fm_first_n && !here; i++) here = fm_first[i] == first;
    fm_from = op_open[OP_COMPUTE].n;
    if (here) fm_set(cb, place, (struct fm_mark){ .behind = (uint16_t)behind, .wires = (uint8_t)wires });
    fm_begins = first;
}
// A pass that computes has ended.
static void fm_behind(id<MTL4CommandBuffer> cb, uint32_t place) API_AVAILABLE(macos(26.0))
{
    const int known = fm_begins > 0xffff && fm_rays(fm_begins);
    int rays = known;
    for (uint32_t i = fm_from; i < op_open[OP_COMPUTE].n && !rays; i++) rays = fm_rays(op_open[OP_COMPUTE].program[i]);
    if (!rays) return;
    fm_set(cb, place, (struct fm_mark){ .behind = (uint16_t)pl_open.all, .rays = 1 });
    if (known || !fm_begins) return;                            // so the next one that begins like this has a mark ahead of it as well
    for (uint32_t i = 0; i < fm_first_n; i++) if (fm_first[i] == fm_begins) return;
    if (fm_first_n < FM_FIRST) fm_first[fm_first_n++] = fm_begins;
}
static void fm_close(int place) { if (fm_on()) { fm_orders[place] = fm_open; fm_open.n = 0; } }         // the open order gets its place among the last ones

// "pass 17 of 34 (compute, with rays)", or "one of the passes 9 to 16 of 34".
static int fm_place(char *s, size_t n, const struct pl_list *l, const struct fm_order *o, int from, int to)     // from the mark `from` (-1: the begin of the order) to the mark `to` (o->n: its end)
{
    const uint32_t a = from < 0 ? 0 : o->mark[from].behind, b = to < (int)o->n ? o->mark[to].behind : l->all;
    if (to < (int)o->n && o->mark[to].scaled) return snprintf(s, n, "the upscaling by %s behind pass %u of %u", o->mark[to].scaled == 2 ? "MetalFX" : "FSR 4", b, l->all);
    if (a >= b) return snprintf(s, n, "what came behind pass %u of %u", a, l->all);
    const int wires = to < (int)o->n && o->mark[to].wires;
    if (b > a + 1) return snprintf(s, n, "one of the passes %u to %u of %u%s", a + 1, b, l->all, wires ? ", and the last of these draws the wires again" : "");
    const struct pl_pass *const p = a < l->n && a < PL_MOST ? &l->pass[a] : NULL;
    const int k = snprintf(s, n, "pass %u of %u (", b, l->all);
    return k + (p && p->kind == OP_DRAW ? snprintf(s + k, n - (size_t)k, "draw %ux%u%s)", p->w, p->h, wires ? ", the wires again" : "") : snprintf(s + k, n - (size_t)k, "compute%s)", to < (int)o->n && o->mark[to].rays ? ", with rays" : ""));
}
// Where the marks of a lost order stop, or if all of them are there, between which two the most time went by. from_s, to_s: when it ran. Both 0: it has not ended, and then it stands behind the last mark that is there.
static void fm_say(int place, u64 submission, const char *queue, double from_s, double to_s) API_AVAILABLE(macos(26.0))
{
    const struct fm_order *const o = &fm_orders[place];
    const struct pl_list *const l = &pl_orders[place];
    const int n = (int)(o->n < FM_MOST ? o->n : FM_MOST);
    const int open = to_s <= 0;
    static _Atomic int often;                                   // an open one does not count: the flight recorder asks a few times in a session
    if (!fm_heap || (!open && atomic_fetch_add(&often, 1) >= 16)) return;
    char head[120], where[160];
    snprintf(head, sizeof head, "[winmac-hang] order of submission %llu (%s queue)", (unsigned long long)submission, queue);
    if (!n) { hf_sag("%s: it is too small for a time mark, it has %u passes\n", head, l->all); return; }
    NSData *const d = [(id<MTL4CounterHeap>)fm_heap resolveCounterRange:NSMakeRange((NSUInteger)place * FM_MOST, (NSUInteger)n)];
    if (d.length < (NSUInteger)n * sizeof(u64)) { hf_sag("%s: Metal does not give out its time marks\n", head); return; }
    u64 t[FM_MOST];
    memcpy(t, d.bytes, (size_t)n * sizeof *t);
    int last = -1, there = 0;
    for (int i = 0; i < n; i++) if (m4_marke_da(t[i])) { last = i; there++; }
    // Both clocks count from the start of the Mac. If they do not, the time ahead of the first mark and behind the last one is not known.
    const double from = from_s * 24e6, to = to_s * 24e6;
    const int same = from_s > 0 && last >= 0 && t[last] > from - 1.2e6 && t[last] < to + 1.2e6;
    if (last + 1 < n || open) {
        fm_place(where, sizeof where, l, o, last, last + 1);
        hf_sag("%s: of its few time marks %d of %d were written: the GPU had not ended %s%s\n", head, there, n, where, last < 0 ? ", or had not begun" : "");
    } else {
        double longest = 0;
        int at = -1;
        for (int i = same ? 0 : 1; i < n + same; i++) {        // from mark i - 1 to mark i
            if ((i && !m4_marke_da(t[i - 1])) || (i < n && !m4_marke_da(t[i]))) continue;
            const double took = (i < n ? (double)t[i] : to) - (i ? (double)t[i - 1] : from);
            if (took > longest) { longest = took; at = i; }
        }
        if (at >= 0) fm_place(where, sizeof where, l, o, at - 1, at);
        hf_sag(at < 0 ? "%s: of its few time marks all %d were written\n" : "%s: of its few time marks all %d were written: the longest time was %.2f ms in %s\n", head, n, longest / 24e3, where);
    }
    char s[FM_MOST * 32 + 1];
    int k = 0;
    const double zero = same ? from : last >= 0 ? (double)t[0] : 0;
    for (int i = 0; i < n; i++) {
        k += snprintf(s + k, sizeof s - (size_t)k, "%s %u%s%s", i ? "," : "", o->mark[i].behind, o->mark[i].rays ? "R" : "", o->mark[i].wires ? "W" : o->mark[i].scaled == 2 ? "X" : o->mark[i].scaled ? "F" : "");
        k += m4_marke_da(t[i]) ? snprintf(s + k, sizeof s - (size_t)k, " %.3f", ((double)t[i] - zero) / 24e3) : snprintf(s + k, sizeof s - (size_t)k, " -");
    }
    hf_sag("[winmac-hang]   behind how many passes each mark is, and its ms from %s (R: behind a pass with rays, F: behind FSR 4, X: behind MetalFX, W: behind the wires that are drawn again, -: not written):%s\n", same ? "the begin of the order" : "the first mark", s);
}
