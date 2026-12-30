// hang-dump.h: all there is to know about an order that the GPU stands in or has lost, in a file of its own. Included by metal-bridge.sh behind the books of the barriers.
//
// The session log has some lines about such an order and no more than that, for it has to last for hours. When somebody has a single try to catch what stops their GPU, nothing may be missing.
// WINMAC_M4_DUMP_DIR=<folder> (unset: off, and nothing below is kept): a file hang-<submission>.txt there for every such order, as soon as the GPU has been at it for 150 ms (or it has waited for a
// second for another queue that has nothing left to do), and once more when it is lost, or done after all. In it: the settings; every compute call in its order, with its program, its groups and the barriers ahead of it; the
// numbers that memory told the indirect ones, read while the GPU stands and again afterwards; the same of the last order like it that went well; the orders of all queues in the three seconds before;
// and every pass with its time marks (WINMAC_M4_PASS_PROFILE). Beside it hang-<submission>.stream, the commands of the submission as the title's side handed them over, and .pages, the memory around
// those numbers: pieces of an address for the GPU, a length and so many bytes. Both are the title's own data, so they are not for everybody. If the folder cannot be written to, a new one
// among the temporary files takes them, and the log says where.
// A thread of its own writes it, and it is on the disk before anything else is done, because the Mac may be the next to stop. One folder for one session: submissions begin at 1 in each.
// Nothing that the GPU does is changed. What it costs the processor says tools/macos/tests/hang-dump.sh.
enum { HD_RING = 64, HD_PAST = 2048, HD_FILES = 100, HD_WHOLE = 20, HD_PAGE = 4096, HD_PAGES = 4096, HD_DIRECT = 255 };
enum { HD_STANDS, HD_STILL, HD_LOST, HD_BACK };     // why something is written: the first look, a later one, the end with an error, the end without one
#define HD_BEFORE 3.0                               // seconds
#define HD_WAITS 1000000000ull                      // so long an order may wait for a queue that has nothing to do
static const uint32_t hd_due[4] = { 150, 500, 2000, 5000 };                         // after so many ms

struct hd_call {
    const uint8_t *here, *cut, *count;              // for the processor: where memory tells it how much to do, what the GPU was given after a check (by the bridge's own program or group-check.h), and how many records there are
    u64 there, program;                             // the first of these for the GPU; the pipeline
    uint32_t word, encoder, pass, groups[3], threads[3], stride, records, data, bytes;      // groups: of one that memory tells, the first is how wide it may be told to run
    uint16_t barriers, alias;                       // in its encoder since the call before, and those of them with the alias option
    uint8_t kind, row, parted;                      // HD_DIRECT, or the kind of K_INDIRECT; it waited as the first of a row (indirect-row.h); its encoder was parted right ahead of it
};
struct hd_list { struct hd_call *call; uint8_t *data; uint32_t n, room, used, data_room, rows, lost; u64 like[16]; };        // like: which programs it has, a bit for each
struct hd_number { uint32_t is[5], cut[5], count; uint8_t got; };                   // got: 1 the numbers, 2 the checked ones, 4 the count
struct hd_marks { struct m4_prof_pass *pass; u64 *mark; uint32_t passes, marks, unmarked; };
struct hd_order {
    struct hd_list list;
    struct hd_marks marks;                          // of one that went well
    struct hd_number *told;                         // the numbers when it was done, or at the first look
    struct m4_cb_blackbox box;
    struct zt_warten wait;
    u64 nr, submission, stream, picture;
    double at, from, to;                            // when it was handed over, began and ended
    int queue, part, over, read, looks, whole;      // over: 1 well, 2 lost. read: its numbers have been. looks: so often it was written that the GPU stands in it. whole: its commands have been written
    char kind;
};
struct hd_mem { uintptr_t *page; u64 *there; uint8_t *bytes, *ok; uint32_t n, room; uint16_t find[2 * HD_PAGES]; };         // copies of pages, each read once
struct hd_case {                                    // something to write, with its own copy of all that it takes
    struct hd_case *next;
    struct hd_order o, good;                        // good: the last one like it that went well
    struct hd_marks marks;
    struct hd_number *now;
    struct hd_mem mem;
    struct op_list *draws;
    u64 *stream, words;
    double like, stood;
    struct timespec clock;
    int why, busy, played, waits, first, whole;            // first: nothing has been written about it yet. whole: with its commands, and the memory
    long code, inner;
    char text[ER_TEXT];
};

#include <crt_externs.h>
static int hd_is = -1;                              // -1: nobody has asked yet
static const char *hd_dir;
static os_unfair_lock hd_lock = OS_UNFAIR_LOCK_INIT;            // the next three
static struct hd_order hd_orders[HD_RING];          // by their place in m4_cb_bb
static struct { u64 *word, n, room, number; } hd_streams[HD_RING];
static struct hd_case *hd_cases;
static struct hd_list hd_open;                      // the calls of the order that is being made. This and the next two: submit_lock held
static struct { u64 waits, bars[2]; uint32_t split; int part; } hd_ahead;           // at the call before
static u64 hd_submissions;
static dispatch_semaphore_t hd_work;
static _Atomic int hd_left, hd_files;               // cases that are not written yet; files so far
static double hd_born;
static char hd_mac[256];                            // the GPU and the version of macOS

static void *hd_same(const void *p, size_t n) { void *const q = p && n ? malloc(n) : NULL; return q ? memcpy(q, p, n) : NULL; }

// ---- while an order is made ----
static void hd_bars(u64 n[2])                       // the barriers inside compute encoders so far, without and with the alias option
{
    n[0] = n[1] = 0;
    for (int step = 0; step < 4; step++) for (int alias = 0; alias < 2; alias++) n[alias] += va_n[step][VA_RECHNEN][alias];
}
static void hd_start(void);
static void hd_begin(u64 stream, u64 words)
{
    if (hd_is < 0) hd_start();
    if (!hd_is) return;
    hd_open.n = hd_open.used = hd_open.rows = hd_open.lost = 0;
    memset(hd_open.like, 0, sizeof hd_open.like);
    hd_ahead.waits = atomic_load_explicit(&ir_waits, memory_order_relaxed);
    hd_bars(hd_ahead.bars);
    hd_ahead.split = 0;
    hd_ahead.part = 0;
    const u64 number = ++hd_submissions, at = number % HD_RING;
    os_unfair_lock_lock(&hd_lock);
    if (hd_streams[at].room < words) {
        free(hd_streams[at].word);
        hd_streams[at].word = malloc((words + words / 4) * sizeof(u64));
        hd_streams[at].room = hd_streams[at].word ? words + words / 4 : 0;
    }
    hd_streams[at].number = number;
    hd_streams[at].n = hd_streams[at].room >= words ? words : 0;
    if (hd_streams[at].n) memcpy(hd_streams[at].word, (const void *)(uintptr_t)stream, words * sizeof(u64));
    os_unfair_lock_unlock(&hd_lock);
}
// `marks`: the place of the order's time marks, below 0: none.
static struct hd_call *hd_note(u64 word, u64 program, int kind, u64 data, u64 bytes, uint32_t encoder, uint32_t split, int marks)
{
    struct hd_list *const l = &hd_open;
    if (l->n == l->room) {
        const uint32_t room = l->room ? 2 * l->room : 1024;
        struct hd_call *const more = realloc(l->call, room * sizeof *more);
        if (!more) { l->lost++; return NULL; }
        l->call = more;
        l->room = room;
    }
    if (l->used + bytes > l->data_room) {
        const u64 room = 2 * (l->used + bytes) + 65536;
        uint8_t *const more = room < 1u << 28 ? realloc(l->data, room) : NULL;
        if (more) { l->data = more; l->data_room = (uint32_t)room; } else bytes = 0;
    }
    if (bytes) memcpy(l->data + l->used, (const void *)(uintptr_t)data, bytes);
    u64 bars[2];
    hd_bars(bars);
    const u64 waits = atomic_load_explicit(&ir_waits, memory_order_relaxed);
    const u64 without = bars[0] - hd_ahead.bars[0], with = bars[1] - hd_ahead.bars[1];
    struct hd_call *const c = &l->call[l->n++];
    *c = (struct hd_call){ .program = program, .word = (uint32_t)word, .encoder = encoder, .pass = marks < 0 ? 0 : m4_prof_slots[marks].n_pass + 1, .data = l->used, .bytes = (uint32_t)bytes,
                           .barriers = (uint16_t)(without + with), .alias = (uint16_t)with, .kind = (uint8_t)kind, .row = waits != hd_ahead.waits, .parted = split != hd_ahead.split };
    l->used += (uint32_t)bytes;
    l->rows += c->row;
    const u64 bit = program * 0x9e3779b97f4a7c15ull >> 54;
    l->like[bit >> 6] |= 1ull << (bit & 63);
    memcpy(hd_ahead.bars, bars, sizeof bars);
    hd_ahead.waits = waits;
    hd_ahead.split = split;
    return c;
}
static void hd_direct(u64 word, const u64 *o, const struct m4_cb_blackbox *b, int marks)            // the operands of K_DISPATCH
{
    struct hd_call *const c = hd_note(word, o[0], HD_DIRECT, o[3], o[4], b->n_comp_enc, b->n_ind_split, marks);
    if (c) for (int i = 0; i < 3; i++) { c->groups[i] = (uint32_t)o[5 + i]; c->threads[i] = (uint32_t)o[8 + i]; }
}
// The operands of K_INDIRECT. `cut`: the checked numbers, which the GPU was given, for the processor. NULL: the GPU takes those of the title.
static void hd_told(u64 word, const u64 *o, const struct m4_cb_blackbox *b, int marks, const uint8_t *cut)
{
    const int compute = o[0] == 2;
    struct hd_call *const c = hd_note(word, compute ? o[8] : b->last_rs_pipe, (int)o[0], compute ? o[11] : 0, compute ? o[12] : 0, compute ? b->n_comp_enc : b->n_render, b->n_ind_split, marks);
    if (!c) return;
    const u64 there = m4_bmeta_lookup(o[1], NULL);
    const uint8_t *const here = o[1] ? m4_bmeta_cpu(o[1]) : NULL;
    c->there = there ? there + o[2] : 0;
    c->here = here ? here + o[2] : NULL;
    if (o[5]) {
        m4_bmeta_lookup(o[5], NULL);
        const uint8_t *const count = m4_bmeta_cpu(o[5]);
        c->count = count ? count + o[6] : NULL;
    }
    c->cut = cut;
    if (compute) c->groups[0] = (uint32_t)o[7];
    c->stride = (uint32_t)o[3];
    c->records = (uint32_t)o[4];
    if (compute || o[0] == 3) for (int i = 0; i < 3; i++) c->threads[i] = (uint32_t)o[(compute ? 13 : 8) + i];
}
// Right before it goes to the GPU. `number`: its place in hf_tab. The next order of the same submission begins here.
static void hd_commit(int place, int number, u64 submission, char kind, int queue, struct zt_warten wait)
{
    if (hd_is <= 0 || place < 0 || place >= HD_RING) return;
    const struct hd_order o = { .list = hd_open, .box = m4_cb_bb[place], .wait = wait, .nr = number < 0 ? 0 : hf_tab[number].nr, .submission = submission, .stream = hd_submissions,
                                .picture = atomic_load(&hf_bild), .at = tl_now(), .queue = queue, .part = ++hd_ahead.part, .kind = kind };
    os_unfair_lock_lock(&hd_lock);
    const struct hd_order was = hd_orders[place];
    hd_orders[place] = o;
    os_unfair_lock_unlock(&hd_lock);
    free(was.told); free(was.marks.pass); free(was.marks.mark);
    hd_open = was.list;
    hd_open.n = hd_open.used = hd_open.rows = hd_open.lost = 0;
    memset(hd_open.like, 0, sizeof hd_open.like);
    hd_ahead.split = 0;
}

// ---- the numbers memory tells ----
// The copy of the page that `at` lies in, NULL if it cannot be read: the title may have given the memory back since, and nothing may fail here.
static const uint8_t *hd_page(struct hd_mem *m, uintptr_t at, u64 there)
{
    const uintptr_t page = at & ~(uintptr_t)(HD_PAGE - 1);
    uint32_t i = (uint32_t)((u64)(page / HD_PAGE) * 0x9e3779b97f4a7c15ull >> 51);   // 13 bits
    for (; m->find[i]; i = (i + 1) & (2 * HD_PAGES - 1)) {
        const uint32_t k = m->find[i] - 1u;
        if (m->page[k] == page) return m->ok[k] ? m->bytes + (size_t)k * HD_PAGE : NULL;
    }
    if (m->n >= HD_PAGES) return NULL;
    if (m->n == m->room) {
        const uint32_t room = m->room ? 2 * m->room : 128;
        void *const a = realloc(m->page, room * sizeof *m->page); if (a) m->page = a;
        void *const b = realloc(m->there, room * sizeof *m->there); if (b) m->there = b;
        void *const c = realloc(m->ok, room); if (c) m->ok = c;
        void *const d = realloc(m->bytes, (size_t)room * HD_PAGE); if (d) m->bytes = d;
        if (!a || !b || !c || !d) return NULL;
        m->room = room;
    }
    const uint32_t k = m->n++;
    uint8_t *const to = m->bytes + (size_t)k * HD_PAGE;
    mach_vm_size_t got = 0;
    m->page[k] = page;
    m->there[k] = there ? there - (at - page) : 0;
    m->ok[k] = page && mach_vm_read_overwrite(mach_task_self(), page, HD_PAGE, (mach_vm_address_t)(uintptr_t)to, &got) == KERN_SUCCESS && got == HD_PAGE;
    if (!m->ok[k]) memset(to, 0, HD_PAGE);
    m->find[i] = (uint16_t)(k + 1);
    return m->ok[k] ? to : NULL;
}
static int hd_words(struct hd_mem *m, const uint8_t *at, u64 there, uint32_t *to, int n)
{
    for (int i = 0; i < n; i++) {
        const uintptr_t p = (uintptr_t)at + 4 * (uintptr_t)i;
        const uint8_t *const page = at && !(p & 3) ? hd_page(m, p, there ? there + 4 * (u64)i : 0) : NULL;
        if (!page) return 0;
        memcpy(&to[i], page + (p & (HD_PAGE - 1)), 4);
    }
    return 1;
}
static int hd_size(int kind) { static const uint8_t n[7] = { 4, 5, 3, 3, 4, 5, 4 }; return kind < 7 ? n[kind] : 0; }        // so many numbers has a record: a draw, an indexed one, groups (x y z)
static struct hd_number *hd_numbers(const struct hd_list *l, struct hd_mem *m)
{
    struct hd_number *const to = l->n ? calloc(l->n, sizeof *to) : NULL;
    if (to) for (uint32_t i = 0; i < l->n; i++) {
        const struct hd_call *const c = &l->call[i];
        if (c->kind == HD_DIRECT) continue;
        const int n = hd_size(c->kind);
        to[i].got = (uint8_t)(hd_words(m, c->here, c->there, to[i].is, n) | hd_words(m, c->cut, 0, to[i].cut, n) << 1 | hd_words(m, c->count, 0, &to[i].count, 1) << 2);
    }
    return to;
}
static void hd_forget(struct hd_mem *m) { free(m->page); free(m->there); free(m->ok); free(m->bytes); memset(m, 0, sizeof *m); }

// ---- the time marks ----
static struct hd_marks hd_marks_of(int place) API_AVAILABLE(macos(26.0))
{
    struct hd_marks m = { 0 };
    if (place < 0 || place >= M4_PROF_SLOTS) return m;
    const struct m4_prof_slot *const s = &m4_prof_slots[place];
    if (!atomic_load(&s->in_use) || !s->heap || !s->passes) return m;
    const uint32_t n = s->n_ts, p = s->n_pass;
    if (!n || n > M4_PROF_MAX_TS || !p || p > M4_PROF_MAX_PASS) return m;
    m.unmarked = s->ts_dropped + s->pass_dropped;
    m.pass = hd_same(s->passes, p * sizeof *m.pass);
    m.passes = m.pass ? p : 0;
    @autoreleasepool {
        NSData *const d = [s->heap resolveCounterRange:NSMakeRange(0, n)];
        if (d.length >= n * sizeof(MTL4TimestampHeapEntry)) m.mark = hd_same(d.bytes, n * sizeof *m.mark);
        m.marks = m.mark ? n : 0;
    }
    return m;
}
static int hd_is_open(u64 nr)
{
    for (int i = 0; i < 128; i++) if (hf_tab[i].nr == nr && atomic_load(&hf_tab[i].seit) > 1) return 1;
    return 0;
}
// Of an order the GPU still has. Metal is asked on another thread: should it not come back, everything else is written all the same, and nobody asks again.
static int hd_silent;
static struct hd_marks hd_marks_open(int place, u64 nr) API_AVAILABLE(macos(26.0))
{
    struct hd_marks m = { 0 };
    if (place < 0 || hd_silent) return m;
    struct hd_marks *const got = calloc(1, sizeof *got);
    if (!got) return m;
    const dispatch_semaphore_t done = dispatch_semaphore_create(0);
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{ WM_X86_ORDER *got = hd_marks_of(place); dispatch_semaphore_signal(done); });
    if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 300000000))) { hd_silent = 1; return m; }
    if (hd_is_open(nr)) m = *got;                   // else its place may be another order's by now
    else { free(got->pass); free(got->mark); }
    free(got);
    return m;
}

// ---- an order stands, or is over ----
static struct hd_case *hd_take(int place, u64 nr, int why)      // NULL: it is not the one at that place any more, or over by now, or there are files enough and it is not lost
{
    struct hd_case *const c = calloc(1, sizeof *c);
    if (!c) return NULL;
    c->why = why;
    c->busy = -1;
    clock_gettime(CLOCK_REALTIME, &c->clock);
    os_unfair_lock_lock(&hd_lock);
    struct hd_order *const o = &hd_orders[place];
    if (o->nr != nr || (why < HD_LOST && o->over) || (why == HD_STANDS && atomic_load(&hd_files) >= HD_FILES)) { os_unfair_lock_unlock(&hd_lock); free(c); return NULL; }
    const int first = c->first = !o->looks;
    if (why < HD_LOST) o->looks++;
    // The commands take the most room: with the first files at once, later only of one that is lost, or stands for longer.
    if (!o->whole && why != HD_BACK && (!first || why == HD_LOST || atomic_load(&hd_files) < HD_WHOLE)) {
        const u64 at = o->stream % HD_RING;
        o->whole = c->whole = 1;
        if (hd_streams[at].number == o->stream && (c->stream = hd_same(hd_streams[at].word, hd_streams[at].n * sizeof(u64)))) c->words = hd_streams[at].n;
    }
    c->o = *o;
    c->o.marks = (struct hd_marks){ 0 };
    c->o.told = hd_same(o->told, o->list.n * sizeof *o->told);
    c->o.list.call = hd_same(o->list.call, o->list.n * sizeof *o->list.call);
    c->o.list.data = hd_same(o->list.data, o->list.used);
    if (!c->o.list.call) c->o.list.n = 0;
    if (!c->o.list.data) c->o.list.used = 0;
    c->draws = hd_same(&op_orders[place][OP_DRAW], sizeof *c->draws);
    if (first) {
        // The one like it: of those that went well the one that shares the most programs with it, and of several as good the latest.
        double like[HD_RING] = { 0 }, most = 0;
        int best = -1;
        for (int i = 0; i < HD_RING; i++) {
            const struct hd_order *const g = &hd_orders[i];
            if (i == place || g->over != 1 || !g->read || !g->list.n) continue;
            int both = 0, any = 0;
            for (int k = 0; k < 16; k++) { both += __builtin_popcountll(g->list.like[k] & o->list.like[k]); any += __builtin_popcountll(g->list.like[k] | o->list.like[k]); }
            like[i] = any ? (double)both / any : 0;
            if (like[i] > most) most = like[i];
        }
        for (int i = 0; i < HD_RING; i++) if (like[i] > 0 && like[i] > most - .03 && (best < 0 || hd_orders[i].nr > hd_orders[best].nr)) best = i;
        if (best >= 0) {
            c->like = like[best];
            const struct hd_order *const g = &hd_orders[best];
            c->good = *g;
            c->good.told = hd_same(g->told, g->list.n * sizeof *g->told);
            c->good.list.call = hd_same(g->list.call, g->list.n * sizeof *g->list.call);
            c->good.list.data = NULL;
            c->good.marks.pass = hd_same(g->marks.pass, g->marks.passes * sizeof *g->marks.pass);
            c->good.marks.mark = hd_same(g->marks.mark, g->marks.marks * sizeof *g->marks.mark);
            if (!c->good.told || !c->good.list.call) c->good.list.n = 0;
            if (!c->good.marks.pass || !c->good.marks.mark) c->good.marks.passes = c->good.marks.marks = 0;
        }
    }
    os_unfair_lock_unlock(&hd_lock);
    c->now = hd_numbers(&c->o.list, &c->mem);
    if (first && why < HD_LOST) {                   // to compare with later
        struct hd_number *const told = hd_same(c->now, c->o.list.n * sizeof *told);
        os_unfair_lock_lock(&hd_lock);
        if (o->nr == c->o.nr && !o->told) o->told = told; else free(told);
        os_unfair_lock_unlock(&hd_lock);
    }
    return c;
}
static void hd_drop(struct hd_case *c)
{
    free(c->o.told); free(c->o.list.call); free(c->o.list.data); free(c->good.told); free(c->good.list.call); free(c->good.marks.pass); free(c->good.marks.mark);
    free(c->marks.pass); free(c->marks.mark); free(c->now); free(c->draws); free(c->stream);
    hd_forget(&c->mem);
    free(c);
}
// In the handler, as long as the time marks are still the order's own. `e`: nil if it is only played (WINMAC_M4_ERHOLUNG_TEST).
static void hd_end(int place, u64 submission, int lost, double from, double to, NSError *e, int marks) API_AVAILABLE(macos(26.0))
{
    static _Atomic int brief;
    if (hd_is <= 0 || place < 0 || place >= HD_RING) return;
    struct hd_order *const o = &hd_orders[place];
    os_unfair_lock_lock(&hd_lock);
    const int ours = o->submission == submission && !o->over, looks = o->looks;
    const u64 nr = o->nr;
    if (ours) { o->over = lost ? 2 : 1; o->from = from; o->to = to; }
    os_unfair_lock_unlock(&hd_lock);
    if (!ours) return;
    if (lost && !looks && !(to - from > 1e-5) && atomic_fetch_add(&brief, 1) >= 3) return;         // macOS runs nothing more, and a thousand of these may follow: they say no more than the first
    const struct hd_marks m = hd_marks_of(marks);
    if (!lost && !looks) {
        int kept = 0;
        os_unfair_lock_lock(&hd_lock);
        if (o->nr == nr && !o->marks.pass && !o->marks.mark) { o->marks = m; kept = 1; }
        os_unfair_lock_unlock(&hd_lock);
        if (!kept) { free(m.pass); free(m.mark); }
        dispatch_semaphore_signal(hd_work);
        return;
    }
    struct hd_case *const c = hd_take(place, nr, lost ? HD_LOST : HD_BACK);
    if (!c) { free(m.pass); free(m.mark); return; }
    c->marks = m;
    if (e) { c->code = e.code ? (long)e.code : -1; c->inner = er_code(e); er_whole(e, c->text); }
    else c->played = lost;
    atomic_fetch_add(&hd_left, 1);
    os_unfair_lock_lock(&hd_lock);
    struct hd_case **at = &hd_cases;
    while (*at) at = &(*at)->next;
    *at = c;
    os_unfair_lock_unlock(&hd_lock);
    dispatch_semaphore_signal(hd_work);
}

// The process is about to be ended (HF_SCHLUSS): what is being written gets a second for it.
static void hd_finish(void) { for (int i = 0; i < 100 && hd_is > 0 && atomic_load(&hd_left); i++) usleep(10000); }

// ---- the text. All from here on is the thread's ----
struct hd_text { char *s; size_t n, room; };
static void hd_put(struct hd_text *t, const char *form, ...) __attribute__((format(printf, 2, 3)));
static void hd_put(struct hd_text *t, const char *form, ...)
{
    for (int again = 0; again < 2; again++) {
        va_list l;
        va_start(l, form);
        const int k = t->s ? vsnprintf(t->s + t->n, t->room - t->n, form, l) : 0;
        va_end(l);
        if (k < 0) return;
        if (t->s && t->n + (size_t)k < t->room) { t->n += (size_t)k; return; }
        const size_t room = 2 * (t->room + (size_t)k) + 65536;
        char *const more = realloc(t->s, room);
        if (!more) return;
        t->s = more;
        t->room = room;
    }
}
// `end`: of the file's name. more: 1 at the end of what is there. It is on the disk when this returns.
static int hd_save(u64 submission, const char *end, const void *data, size_t n, int more)
{
    char path[1200];
    if (snprintf(path, sizeof path, "%s/hang-%llu%s", hd_dir, (unsigned long long)submission, end) >= (int)sizeof path) return 0;
    const int fd = open(path, O_WRONLY | O_CREAT | (more ? O_APPEND : O_TRUNC), 0644);
    size_t at = 0;
    if (fd >= 0) {
        while (at < n) { const ssize_t k = write(fd, (const char *)data + at, n - at); if (k <= 0) break; at += (size_t)k; }
        if (fcntl(fd, F_FULLFSYNC) < 0) fsync(fd);
        close(fd);
    }
    static int said;
    if (at < n && !said++) hf_sag("winmac_metal: WINMAC_M4_DUMP_DIR: hang-%llu%s cannot be written (%s)\n", (unsigned long long)submission, end, strerror(errno));
    return at == n;
}
static int hd_ours(u64 hash)                        // one of the programs we wrote in the place of the title's
{
    const char *const all = getenv("WINMAC_SHADER_REPLACE");
    char name[17];
    snprintf(name, sizeof name, "%016llx", (unsigned long long)hash);
    return all && strstr(all, name) != NULL;
}
static const char *hd_name(char s[40], u64 pipeline)
{
    const u64 hash = m4_ph_get(pipeline);
    if (hash) snprintf(s, 40, "%016llx%s", (unsigned long long)hash, hd_ours(hash) ? " (ours)" : "");
    else snprintf(s, 40, "pipe:0x%llx", (unsigned long long)pipeline);
    return s;
}
static void hd_settings(struct hd_text *t, u64 picture)
{
    hd_put(t, "== settings\n%s, process %d, %.1f s after the first submission\n", hd_mac, getpid(), tl_now() - hd_born);
    // Those of them that hold without being named, as they are used. The rest is the title's side's.
    hd_put(t, "in use: WINMAC_METAL_DIRECT_INDIRECT_COMPUTE=%d WINMAC_M4_GROUP_CHECK=%d WINMAC_M4_ROW_WAIT=%d WINMAC_M4_COUNTS_CLEAR=%d WINMAC_M4_RAY_START=%d\n", gl_now(picture), gk_on(), ir_on(), cm_whole(), rs_now());
    // What has a path in it may name somebody.
    for (char **e = *_NSGetEnviron(); e && *e; e++) {
        const char *const is = strchr(*e, '=');
        if (!strncmp(*e, "WINMAC_", 7) && is) hd_put(t, "%.*s=%s\n", (int)(is - *e), *e, strpbrk(is, "/\\") ? "<path>" : is + 1);
    }
}
static void hd_number_text(struct hd_text *t, const uint32_t *is, int kind) { for (int i = 0; i < hd_size(kind); i++) hd_put(t, i ? " %u" : "%u", is[i]); }
// More than anybody means: groups by the rules of the clamp, a draw with more vertices than a chip gets through in a frame.
static int hd_garbage(const uint32_t *is, const struct hd_call *k)
{
    return k->kind == 2 ? gc_garbage(is, k->groups[0]) : k->kind == 3 ? (double)is[0] * is[1] * is[2] > 1 << 22 : (double)is[0] * is[1] > 1 << 28;
}
static const char *const hd_kind[7] = { "draw", "indexed draw", "dispatch", "mesh draw", "geometry draw", "indexed geometry draw", "draw 6" };
// The k-th call of the same program in the order that went well, for each call of `l`: its place there + 1, 0: it has none.
static uint32_t *hd_pairs(const struct hd_list *l, const struct hd_list *good)
{
    uint32_t *const to = calloc((size_t)l->n + 1, sizeof *to);
    for (uint32_t i = 0; to && i < l->n; i++) {
        uint32_t from = 0;                          // behind the one that the call before of the same program has
        for (uint32_t back = i; back-- > 0;) if (l->call[back].program == l->call[i].program && l->call[back].kind == l->call[i].kind) { from = to[back] ? to[back] : good->n; break; }
        for (uint32_t k = from; k < good->n; k++) if (good->call[k].program == l->call[i].program && good->call[k].kind == l->call[i].kind) { to[i] = k + 1; break; }
    }
    return to;
}
static void hd_calls(struct hd_text *t, struct hd_case *c)
{
    const struct hd_list *const l = &c->o.list;
    uint32_t *const pair = hd_pairs(l, &c->good.list);
    char name[40];
    uint32_t garbage = 0;
    hd_put(t, "== the calls that calculate, and the draws memory tells how much, in their order: %u, %u of them behind a wait of a row, %u without room\n"
              "number | word of the stream | pass | encoder of its kind | program | groups, or what memory told and what was left of it after the check | threads | barriers ahead in the encoder (with alias), "
              "row: waited as the first of a row, parted: the encoder was parted ahead of it | the same call in the good order | constants\n", l->n, l->rows, l->lost);
    for (uint32_t i = 0; i < l->n; i++) {
        const struct hd_call *const k = &l->call[i];
        hd_put(t, "call %u | %u | %u | %u | %s | ", i + 1, k->word, k->pass, k->encoder, hd_name(name, k->program));
        if (k->kind == HD_DIRECT) hd_put(t, "groups %u %u %u", k->groups[0], k->groups[1], k->groups[2]);
        else {
            const struct hd_number *const n = c->now ? &c->now[i] : NULL;
            hd_put(t, "%s told ", hd_kind[k->kind < 7 ? k->kind : 6]);
            if (n && n->got & 1) hd_number_text(t, n->is, k->kind); else hd_put(t, "?");
            if (n && n->got & 1 && hd_garbage(n->is, k)) { hd_put(t, " GARBAGE"); garbage++; }
            if (k->cut) { hd_put(t, " cut "); if (n && n->got & 2) hd_number_text(t, n->cut, k->kind); else hd_put(t, "?"); }
            hd_put(t, " at 0x%llx", (unsigned long long)k->there);
            if (k->records != 1 || k->count) hd_put(t, ", %u records of %u bytes", k->records, k->stride);
            if (k->count) { if (n && n->got & 4) hd_put(t, ", count %u", n->count); else hd_put(t, ", count ?"); }
            uint32_t more[5];
            for (uint32_t r = 1; r < k->records && r < 4096; r++) {
                if (!hd_words(&c->mem, k->here ? k->here + (size_t)r * k->stride : NULL, k->there + (u64)r * k->stride, more, hd_size(k->kind))) { hd_put(t, "; ?"); break; }
                hd_put(t, "; ");
                hd_number_text(t, more, k->kind);
                if (hd_garbage(more, k)) { hd_put(t, " GARBAGE"); garbage++; }
            }
            if (k->records > 4096) hd_put(t, "; and %u more", k->records - 4096);
        }
        hd_put(t, " | %u %u %u | %u (%u)%s%s | ", k->threads[0], k->threads[1], k->threads[2], k->barriers, k->alias, k->row ? " row" : "", k->parted ? " parted" : "");
        if (pair && pair[i]) {
            const struct hd_call *const g = &c->good.list.call[pair[i] - 1];
            const struct hd_number *const n = c->good.told ? &c->good.told[pair[i] - 1] : NULL;
            hd_put(t, "good %u: ", pair[i]);
            if (g->kind == HD_DIRECT) hd_put(t, "%u %u %u", g->groups[0], g->groups[1], g->groups[2]);
            else if (n && n->got & 1) hd_number_text(t, n->is, g->kind);
            else hd_put(t, "?");
        } else hd_put(t, "-");
        hd_put(t, " | ");
        for (uint32_t b = 0; b < k->bytes && k->data + b < l->used; b++) hd_put(t, "%02x", l->data[k->data + b]);
        hd_put(t, "\n");
    }
    hd_put(t, "of these numbers, %u are more than anybody can mean (the word garbage in capitals marks them)\n", garbage);
    free(pair);
}
// The numbers once more. `old`: as they were at the first look.
static void hd_again(struct hd_text *t, const struct hd_case *c, int all)
{
    const struct hd_number *const old = c->o.told;
    uint32_t told = 0, changed = 0;
    for (uint32_t i = 0; i < c->o.list.n && c->now; i++) if (c->o.list.call[i].kind != HD_DIRECT) {
        told++;
        changed += old && memcmp(&old[i], &c->now[i], sizeof *old);
    }
    hd_put(t, "== what memory tells now: %u calls, %s", told, old ? "" : "not read before\n");
    if (old) hd_put(t, "%u of them something else than at the first look\n", changed);
    for (uint32_t i = 0; i < c->o.list.n && c->now; i++) {
        const struct hd_call *const k = &c->o.list.call[i];
        if (k->kind == HD_DIRECT) continue;
        const int other = old && memcmp(&old[i], &c->now[i], sizeof *old);
        if (!all && !other) continue;
        hd_put(t, "call %u told ", i + 1);
        if (c->now[i].got & 1) hd_number_text(t, c->now[i].is, k->kind); else hd_put(t, "?");
        if (c->now[i].got & 1 && hd_garbage(c->now[i].is, k)) hd_put(t, " GARBAGE");
        if (k->cut) { hd_put(t, " cut "); if (c->now[i].got & 2) hd_number_text(t, c->now[i].cut, k->kind); else hd_put(t, "?"); }
        if (other) { hd_put(t, ", before "); if (old[i].got & 1) hd_number_text(t, old[i].is, k->kind); else hd_put(t, "?"); if (k->cut && old[i].got & 2) { hd_put(t, " cut "); hd_number_text(t, old[i].cut, k->kind); } }
        hd_put(t, "\n");
    }
}
static void hd_good_text(struct hd_text *t, const struct hd_case *c)
{
    const struct hd_order *const g = &c->good;
    char name[40];
    if (!g->list.n) { hd_put(t, "== no order like it that went well is known\n"); return; }
    hd_put(t, "== the last order like it that went well: submission %llu, part %d (kind %c), picture %llu, %.0f %% of the programs are the same, it took %.3f ms; its numbers were read when it was over\n", (unsigned long long)g->submission, g->part, g->kind,
           (unsigned long long)g->picture, 100 * c->like, (g->to - g->from) * 1e3);
    for (uint32_t i = 0; i < g->list.n; i++) {
        const struct hd_call *const k = &g->list.call[i];
        hd_put(t, "good %u | %s | ", i + 1, hd_name(name, k->program));
        if (k->kind == HD_DIRECT) hd_put(t, "groups %u %u %u", k->groups[0], k->groups[1], k->groups[2]);
        else { hd_put(t, "%s told ", hd_kind[k->kind < 7 ? k->kind : 6]); if (g->told[i].got & 1) hd_number_text(t, g->told[i].is, k->kind); else hd_put(t, "?"); }
        hd_put(t, " | %u (%u)%s%s\n", k->barriers, k->alias, k->row ? " row" : "", k->parted ? " parted" : "");
    }
}
// The orders of all queues that are over, by their number, gathered from the table for the log before it writes over them.
static struct zt_zeile hd_past[HD_PAST];
static void hd_other(const struct zt_zeile *z);
static void hd_gather(void)
{
    static u64 had[ZT_ZEILEN];
    for (int i = 0; i < ZT_ZEILEN; i++) {
        const u64 is = atomic_load_explicit(&zt_stand[i], memory_order_acquire);
        if (is < 2 || is & 1 || is == had[i]) continue;
        struct zt_zeile z = zt_tab[i];
        atomic_thread_fence(memory_order_acquire);
        if (atomic_load_explicit(&zt_stand[i], memory_order_relaxed) != is) continue;
        had[i] = is;
        z.offen = 0;
        hd_past[z.nr % HD_PAST] = z;
        if (z.fehler && z.schlange == 2) hd_other(&z);
    }
}
static void hd_queues(struct hd_text *t, double from)
{
    struct zt_zeile *const all = calloc(HD_PAST + ZT_ZEILEN, sizeof *all);
    struct zt_bild *const open = malloc(sizeof *open);
    size_t n = 0;
    hd_gather();
    if (all && open) {
        for (int i = 0; i < HD_PAST; i++) if (hd_past[i].nr && (hd_past[i].bis > 0 ? hd_past[i].bis : hd_past[i].ab) > from - HD_BEFORE) all[n++] = hd_past[i];
        zt_abschreiben(open);
        for (int i = 0; i < open->n; i++) if (open->z[i].offen) all[n++] = open->z[i];
        qsort(all, n, sizeof *all, zt_reihe);
    }
    hd_put(t, "== the orders of all queues, the %g s before and all since, in ms from the begin of this one: %zu\nhanded over | begin | end | took | queue | submission | kind | how it went | waited for\n", HD_BEFORE, n);
    for (size_t i = 0; i < n; i++) {
        const struct zt_zeile *const z = &all[i];
        hd_put(t, "%.3f | ", (z->ab - from) * 1e3);
        if (z->offen) hd_put(t, "- | - | -");
        else if (z->von > 0) hd_put(t, "%.3f | %.3f%s | %.3f", (z->von - from) * 1e3, (z->bis - from) * 1e3, z->ohne_ende ? " (reported)" : "", (z->bis - z->von) * 1e3);
        else hd_put(t, "? | ? | ?");
        hd_put(t, " | %s | %llu | %c | ", zt_schlange(z->schlange), (unsigned long long)z->serie, z->art);
        if (z->offen) hd_put(t, z->offen > 1 ? "held back by the bridge, the GPU has not got it" : "not reported yet");
        else if (z->fehler) hd_put(t, "ERROR %ld%s", z->fehler, er_text(z->grund, (char[ER_TEXT]){0}));
        else hd_put(t, "ok");
        hd_put(t, " |");
        if (z->w.naht) hd_put(t, " %llu of the %s queue", (unsigned long long)z->w.naht, z->schlange ? "main" : "second");
        if (z->w.anzeige) hd_put(t, " picture %llu", (unsigned long long)z->w.anzeige);
        if (z->w.alt) hd_put(t, " %llu of the older queue", (unsigned long long)z->w.alt);
        if (z->meldet) hd_put(t, " (reports %llu)", (unsigned long long)z->meldet);
        hd_put(t, "\n");
    }
    u64 given, reached = hf_gemeldet(1, &given), given_back, back = hf_gemeldet(0, &given_back);
    hd_put(t, "the main queue has reported %llu of %llu to the second, the second %llu of %llu back; between Metal 4 and the older queue %llu of %llu; pictures shown %llu\n", (unsigned long long)reached, (unsigned long long)given,
           (unsigned long long)back, (unsigned long long)given_back, (unsigned long long)m4_handoff_event.signaledValue, (unsigned long long)__atomic_load_n(&m4_handoff_val, __ATOMIC_RELAXED),
           (unsigned long long)(m4_pres_done_event ? m4_pres_done_event.signaledValue : 0));
    free(all);
    free(open);
}
#define HD_MARK(m, i) ((i) < (m)->marks && m4_marke_da((m)->mark[i]) ? (m)->mark[i] : 0)
static void hd_passes(struct hd_text *t, const struct hd_case *c)
{
    static const char *const kinds[5] = { "draws", "calculates", "ray tracing structures", "copies", "FSR 4" };
    const struct hd_marks *const m = &c->marks, *const g = &c->good.marks;
    const int open = c->why < HD_LOST;
    uint32_t there = 0, last = 0, draws = 0, begun = 0;
    u64 first = 0;
    char name[40];
    for (uint32_t i = 0; i < m->marks; i++) if (HD_MARK(m, i)) { there++; last = i + 1; if (!first) first = m->mark[i]; }
    if (!m->passes) { hd_put(t, "== no time marks%s\n", open && hd_silent ? ": Metal did not answer when it was asked for them" : " (WINMAC_M4_PASS_PROFILE=1 has them from the start)"); return; }
    // Both clocks count from the start of the Mac, with 24 MHz.
    const double from = c->o.from > 0 ? c->o.from * 24e6 : 0;
    const int same = from > 0 && first && (double)first > from - .05 * 24e6 && (double)first < from + 60 * 24e6;
    const double null = same ? from : (double)first;
    hd_put(t, "== the passes: %u, and %u of their %u time marks are there, the last one is number %u%s; %u without room\nin ms from %s. A mark that is there: all work before it was done. One that is not: it was "
              "not written, no more than that (one at the end of a pass whose indirect calls were all told nothing is missing too)\npass | kind | begin | end | took | the same pass of the good order took | contents\n",
           m->passes, there, m->marks, last, open ? " so far" : "", m->unmarked, same ? "the begin of the order" : "the first mark");
    for (uint32_t i = 0; i < m->passes; i++) if (HD_MARK(m, m->pass[i].s_idx) && !HD_MARK(m, m->pass[i].e_idx)) hd_put(t, begun++ ? ", %u" : "begun and not known to have ended: pass %u", i + 1);
    if (begun) hd_put(t, "\n");
    if (open && there == m->marks) hd_put(t, "all of them are there: its work is done, and only the word of macOS about it is missing\n");
    uint32_t next = 0;
    for (uint32_t i = 0; i < m->passes; i++) {
        const struct m4_prof_pass *const p = &m->pass[i];
        const u64 a = HD_MARK(m, p->s_idx), b = HD_MARK(m, p->e_idx);
        hd_put(t, "pass %u | %s", i + 1, kinds[p->kind < 5 ? p->kind : 0]);
        if (!p->kind) hd_put(t, " %ux%u", p->w, p->h);
        hd_put(t, " | ");
        if (a) hd_put(t, "%.3f | ", ((double)a - null) / 24000); else hd_put(t, "- | ");
        if (b) hd_put(t, "%.3f | ", ((double)b - null) / 24000); else hd_put(t, "- | ");
        if (a && b) hd_put(t, "%.3f | ", ((double)b - (double)a) / 24000); else hd_put(t, "- | ");
        // The next pass there of the same kind that begins with the same program and is as large.
        uint32_t k = next;
        while (k < g->passes && !(g->pass[k].kind == p->kind && g->pass[k].pipe_h == p->pipe_h && g->pass[k].w == p->w && g->pass[k].h == p->h)) k++;
        if (k < g->passes) {
            const u64 x = HD_MARK(g, g->pass[k].s_idx), y = HD_MARK(g, g->pass[k].e_idx);
            if (x && y) hd_put(t, "%.3f", ((double)y - (double)x) / 24000); else hd_put(t, "?");
            next = k + 1;
        } else hd_put(t, "-");
        hd_put(t, " | %u dispatches and %u indirect, %u draws and %u indirect, %u and %u structures, %u copies, %u others |", p->disp, p->ind_disp, p->direct_draws, p->ind_draws, p->blas, p->tlas,
               p->blit + p->as_cp + p->pos_cp, p->other + p->dec);
        if (p->direct_draws + p->ind_draws) { hd_put(t, " draws %u to %u", draws + 1, draws + p->direct_draws + p->ind_draws); draws += p->direct_draws + p->ind_draws; }
        for (uint32_t q = 0; q < p->n_pipes; q++) hd_put(t, " %s", hd_name(name, p->pipes[q]));
        if (p->pipes_overflow) hd_put(t, " and %u more", p->pipes_overflow);
        hd_put(t, "\n");
    }
}
static void hd_draws(struct hd_text *t, const struct hd_case *c)
{
    const struct op_list *const l = c->draws;
    const uint32_t n = l ? l->n < OP_MOST ? l->n : OP_MOST : 0, all = c->o.box.n_draw_direct + c->o.box.n_ind_d;
    char name[40];
    hd_put(t, "== the programs that draw, in their order: %u changes%s, %u draws\n", n, l && l->all > l->n ? " (the list is full)" : "", all);
    for (uint32_t i = 0; i < n; i++) {
        const uint32_t end = i + 1 < n ? l->before[i + 1] : all;
        if (end > l->before[i]) hd_put(t, "draws %u to %u: %s\n", l->before[i] + 1, end, hd_name(name, l->program[i]));
    }
}
static void hd_pages(const struct hd_case *c, const char *end)
{
    const struct hd_mem *const m = &c->mem;
    uint8_t *const all = m->n ? malloc((size_t)m->n * (HD_PAGE + 16)) : NULL;
    size_t n = 0;
    for (uint32_t i = 0; all && i < m->n; i++) if (m->ok[i] && m->there[i]) {
        const u64 head[2] = { m->there[i], HD_PAGE };
        memcpy(all + n, head, 16);
        memcpy(all + n + 16, m->bytes + (size_t)i * HD_PAGE, HD_PAGE);
        n += HD_PAGE + 16;
    }
    if (n) hd_save(c->o.submission, end, all, n, 0);
    free(all);
}
static void hd_write(struct hd_case *c) API_AVAILABLE(macos(26.0))
{
    const struct hd_order *const o = &c->o;
    const struct m4_cb_blackbox *const b = &o->box;
    const int first = c->first;
    struct hd_text t = { 0 };
    char day[32] = "";
    struct tm tm;
    if (first && atomic_fetch_add(&hd_files, 1) >= 2 * HD_FILES) { hd_drop(c); return; }
    if (gmtime_r(&c->clock.tv_sec, &tm)) strftime(day, sizeof day, "%Y-%m-%dT%H:%M:%S", &tm);
    const char *const queue = zt_schlange(o->queue);
    hd_put(&t, "==== submission %llu, part %d, %s queue: ", (unsigned long long)o->submission, o->part, queue);
    if (c->why < HD_LOST) hd_put(&t, "%s for %.0f ms, the driver says %d %% busy", c->waits ? "still waiting for another queue" : "not over", c->stood, c->busy);
    else if (c->why == HD_BACK) hd_put(&t, "it is over after all and went well");
    else if (c->played) hd_put(&t, "taken for lost (WINMAC_M4_ERHOLUNG_TEST)");
    else hd_put(&t, "LOST, error %ld%s", c->code, c->text);
    hd_put(&t, " ==== %s.%03ldZ\n", day, c->clock.tv_nsec / 1000000);
    if (c->why >= HD_LOST && o->from > 0) hd_put(&t, "it ran on the GPU for %.3f ms and began %.3f ms after it was handed over\n", (o->to - o->from) * 1e3, (o->from - o->at) * 1e3);
    if (first) {
        hd_settings(&t, o->picture);
        hd_put(&t, "== the order\nkind %c (4 the last part of a submission, i one before it, b a block of ray tracing structures), picture %llu, handed over %.1f ms before this was written\n",
               o->kind, (unsigned long long)o->picture, (tl_now() - o->at) * 1e3);
        hd_put(&t, "encoders: %u draw, %u calculate; compute encoders parted ahead of an indirect call: %u; rows of indirect calls that waited: %u\n", b->n_render, b->n_comp_enc, b->n_ind_split, o->list.rows);
        hd_put(&t, "dispatches %u and %u indirect, draws %u and %u indirect (%u records), %llu vertices drawn directly, structures %u bottom %u top %u copied, triangles unpacked %u, positions copied %u, copies %u\n", b->n_disp,
               b->n_ind_c, b->n_draw_direct, b->n_ind_d, b->n_ind_d_recs, (unsigned long long)b->direct_verts, b->n_blas, b->n_tlas, b->n_as_cp, b->n_rt_dec, b->n_rt_pos, b->n_blit);
        hd_put(&t, "its queue was told to wait for: %llu of the %s queue, picture %llu, %llu of the older queue (0: nothing new)\n", (unsigned long long)o->wait.naht, o->queue ? "main" : "second",
               (unsigned long long)o->wait.anzeige, (unsigned long long)o->wait.alt);
        hd_calls(&t, c);
        hd_draws(&t, c);
        hd_good_text(&t, c);
    } else hd_again(&t, c, c->why == HD_LOST);
    if (first || c->why == HD_LOST) hd_queues(&t, o->from > 0 ? o->from : o->at);
    const int there = hd_save(o->submission, ".txt", t.s, t.n, 1);
    t.n = 0;
    // What needs Metal comes last, when all else is on the disk.
    if (c->why < HD_LOST) c->marks = hd_marks_open(b->marken - 1, o->nr);
    hd_passes(&t, c);
    if (first && !c->whole) hd_put(&t, "== beside this file: nothing yet, behind the first %d files only an order that stands for longer gets its commands and the memory there\n", HD_WHOLE);
    else if (first) hd_put(&t, "== beside this file: %s, %s\n", c->stream ? ".stream, its commands" : "no .stream, its commands were not kept",
                           c->mem.n ? ".pages, the memory around the numbers" : "no .pages, for memory told this order nothing");
    if (there) hd_save(o->submission, ".txt", t.s, t.n, 1);
    if (c->stream) hd_save(o->submission, ".stream", c->stream, c->words * sizeof(u64), 0);
    if (c->whole) hd_pages(c, ".pages");
    else if (c->why == HD_LOST) hd_pages(c, "-after.pages");
    if (there && c->why != HD_STILL) hf_sag("winmac_metal: WINMAC_M4_DUMP_DIR: hang-%llu.txt: submission %llu, part %d, %s queue, %s\n", (unsigned long long)o->submission, (unsigned long long)o->submission, o->part, queue,
                                            c->why == HD_STANDS ? "is not over yet" : c->why == HD_LOST ? "is lost" : "is over after all");
    free(t.s);
    hd_drop(c);
}
static void hd_other(const struct zt_zeile *z)      // an order of the older queue is lost: nothing is known of its contents
{
    struct hd_text t = { 0 };
    static int n;
    if (n++ >= 20) return;
    hd_put(&t, "==== submission %llu, %s queue, kind %c (m MetalFX, g and k frame generation, p a picture): LOST, error %ld%s ====\n", (unsigned long long)z->serie, zt_schlange(z->schlange), z->art, z->fehler,
           er_text(z->grund, (char[ER_TEXT]){0}));
    hd_settings(&t, 0);
    hd_queues(&t, z->von > 0 ? z->von : z->ab);
    hd_save(z->serie, "-other.txt", t.s, t.n, 1);
    free(t.s);
}

// ---- the looks ----
// Reads the numbers of the orders that went well, for the case that one like them does not.
static void hd_read(void)
{
    static struct hd_mem m;
    for (int i = 0; i < HD_RING; i++) {
        struct hd_list l = { 0 };
        u64 nr = 0;
        os_unfair_lock_lock(&hd_lock);
        if (hd_orders[i].over == 1 && !hd_orders[i].read) {
            nr = hd_orders[i].nr;
            l.n = hd_orders[i].list.n;
            l.call = hd_same(hd_orders[i].list.call, l.n * sizeof *l.call);
        }
        os_unfair_lock_unlock(&hd_lock);
        if (!nr) continue;
        if (!l.call) l.n = 0;
        m.n = 0;
        memset(m.find, 0, sizeof m.find);
        struct hd_number *const told = hd_numbers(&l, &m);
        free(l.call);
        os_unfair_lock_lock(&hd_lock);
        const int same = hd_orders[i].nr == nr && !hd_orders[i].told;
        if (same) hd_orders[i].told = told;
        if (hd_orders[i].nr == nr) hd_orders[i].read = 1;
        os_unfair_lock_unlock(&hd_lock);
        if (!same) free(told);
    }
}
// The oldest order of a queue that is not over: only those with a record count, and none whose report got lost.
static int hd_oldest(int queue, struct hf_auftrag *o)
{
    int found = 0;
    for (int i = 0; i < 128; i++) {
        const u64 since = atomic_load_explicit(&hf_tab[i].seit, memory_order_acquire);
        if (since < 2 || hf_tab[i].schlange != queue) continue;
        struct hf_auftrag p = { .nr = hf_tab[i].nr, .serie = hf_tab[i].serie, .braucht = hf_tab[i].braucht, .naht = hf_tab[i].naht, .ring = hf_tab[i].ring, .bb = hf_tab[i].bb };
        atomic_store_explicit(&p.seit, since, memory_order_relaxed);
        atomic_thread_fence(memory_order_acquire);
        if (atomic_load_explicit(&hf_tab[i].seit, memory_order_relaxed) != since || p.nr + 24 < atomic_load(&hf_hoch[queue])) continue;
        if (!found || p.nr < o->nr) { *o = p; found = 1; }
    }
    return found && o->bb >= 0 && o->bb < HD_RING && m4_cb_bb_ring - o->ring <= 60;
}
static int hd_any(int queue) { for (int i = 0; i < 128; i++) if (atomic_load(&hf_tab[i].seit) > 1 && hf_tab[i].schlange == queue) return 1; return 0; }
static int hd_came_back;                            // orders that were over after all: the more, the longer it takes to be called standing
static void hd_look(u64 t) API_AVAILABLE(macos(26.0))
{
    static struct { u64 highest, at; } done[2];     // the highest number of the queue that is over, and since when that is known
    static u64 last;
    const int slept = !last || t - last > 1000000000ull;                            // this process or the Mac stood still
    for (int queue = 0; queue < 2; queue++) {
        struct hf_auftrag o;
        const u64 highest = atomic_load(&hf_hoch[queue]);
        if (slept || highest != done[queue].highest) { done[queue].highest = highest; done[queue].at = t; }
        if (!hd_oldest(queue, &o)) continue;
        os_unfair_lock_lock(&hd_lock);
        const struct hd_order *const is = &hd_orders[o.bb];
        const int looks = is->nr == o.nr && !is->over ? is->looks : 4;
        const u64 older = is->wait.alt;
        os_unfair_lock_unlock(&hd_lock);
        u64 given, handed = atomic_load_explicit(&o.seit, memory_order_relaxed), since = handed > done[queue].at ? handed : done[queue].at;
        const int more = hd_came_back / 10 < 3 ? hd_came_back / 10 : 3, window = !queue && o.braucht > hf_gezeigt();
        const int other = o.naht > hf_gemeldet(queue, &given) ? 1 - queue : !queue && older > m4_handoff_event.signaledValue ? 2 : -1, waits = other >= 0;
        if (window || waits) done[queue].at = t;                                    // the GPU may not begin it yet: the time counts from when it may
        // As long as the queue it waits for has something to do, that is what there is to look at.
        if (looks >= 4 || window || (waits && (looks || hd_any(other)))) continue;
        if (waits) since = handed;
        if (t < since + (waits ? HD_WAITS : ((u64)hd_due[looks] << (looks ? 0 : more)) * 1000000ull)) continue;
        struct hd_case *const c = hd_take(o.bb, o.nr, looks ? HD_STILL : HD_STANDS);
        if (!c) continue;
        c->stood = (double)(t - since) / 1e6;
        c->busy = hf_auslastung();
        c->waits = waits;
        atomic_fetch_add(&hd_left, 1);
        hd_write(c);
        atomic_fetch_sub(&hd_left, 1);
    }
    last = now_ns();                                // what the writing took is no sleep
}
static void *hd_thread(void *arg) API_AVAILABLE(macos(26.0))
{ WM_X86_ORDER
    (void)arg;
    pthread_setname_np("winmac-hang-dump");
    pthread_set_qos_class_self_np(QOS_CLASS_USER_INITIATED, 0);
    @autoreleasepool { snprintf(hd_mac, sizeof hd_mac, "%s, %s", device.name.UTF8String ?: "?", NSProcessInfo.processInfo.operatingSystemVersionString.UTF8String ?: "?"); }
    for (;;) {
        dispatch_semaphore_wait(hd_work, dispatch_time(DISPATCH_TIME_NOW, 20000000));
        @autoreleasepool {
            hd_gather();
            for (;;) {
                os_unfair_lock_lock(&hd_lock);
                struct hd_case *const c = hd_cases;
                if (c) hd_cases = c->next;
                os_unfair_lock_unlock(&hd_lock);
                if (!c) break;
                hd_came_back += c->why == HD_BACK;
                hd_write(c);
                atomic_fetch_sub(&hd_left, 1);
            }
            hd_read();
            hd_look(now_ns());
        }
    }
    return NULL;
}
// Why nothing can be written to the folder `dir`, 0: it can. Tried and not asked, for the launcher's fence is no matter of rights.
static int hd_refused(const char *dir)
{
    char path[1200];
    const int ours = !mkdir(dir, 0755);
    if (!ours && errno != EEXIST) return errno;
    snprintf(path, sizeof path, "%s/hang-try-%d", dir, getpid());
    const int fd = open(path, O_WRONLY | O_CREAT | O_EXCL, 0600);
    if (fd < 0) {
        const int why = errno;
        if (ours) rmdir(dir);
        return why;
    }
    close(fd);
    unlink(path);
    return 0;
}
static void hd_start(void)                          // submit_lock held
{
    const char *const e = getenv("WINMAC_M4_DUMP_DIR");
    hd_is = 0;
    if (!e || !e[0]) return;
    if (!hf_an()) { fprintf(stderr, "winmac_metal: WINMAC_M4_DUMP_DIR: off, it needs WINMAC_M4_FLUG=1 or WINMAC_M4_NOTBREMSE\n"); return; }
    if (@available(macOS 26.0, *)) {
        static char dir[1024];
        pthread_t th;
        // The title's side writes it as Z:\folder.
        snprintf(dir, sizeof dir, "%s", (e[0] | 32) == 'z' && e[1] == ':' ? e + 2 : e);
        for (char *p = dir; *p; p++) if (*p == '\\') *p = '/';
        const int why = hd_refused(dir);
        if (why) {
            // The launcher lets the game write to few places, and the folder for temporary files is one. For somebody who has a single try, another folder is better than none.
            const size_t n = confstr(_CS_DARWIN_USER_TEMP_DIR, dir, sizeof dir);
            int still = !n || n + 32 > sizeof dir ? ENAMETOOLONG : 0;
            if (!still) {
                snprintf(dir + n - 1, sizeof dir - (n - 1), "winmac-hangs-%d", getpid());
                still = hd_refused(dir);
            }
            fprintf(stderr, "winmac_metal: WINMAC_M4_DUMP_DIR: nothing can be written to the folder it names (%s)", strerror(why));
            if (still) { fprintf(stderr, ", nor to one for temporary files (%s): off\n", strerror(still)); return; }
            fprintf(stderr, ". The launcher lets the game write to few places. This is one of them, and the files go there: %s\n", dir);
        }
        hd_dir = dir;
        hd_born = tl_now();
        hd_work = dispatch_semaphore_create(0);
        if (!hd_work || pthread_create(&th, NULL, hd_thread, NULL)) return;
        pthread_detach(th);
        hd_is = 1;
        fprintf(stderr, "winmac_metal: WINMAC_M4_DUMP_DIR: an order that is not over after %u ms, and one that is lost, gets a file of its own\n", hd_due[0]);
    }
}
