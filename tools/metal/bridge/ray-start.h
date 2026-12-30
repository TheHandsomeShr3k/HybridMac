// ray-start.h: what a program that traces rays starts behind, and several ways to start it in turns within one run. Included by metal-bridge.sh.
//
// On an M4 Pro every hang that the time marks could place began at a program that traces rays, and how often it hung went with where an encoder begins (22 starts of one player): 1.25 hangs in 1,000 frames with
// the encoder parted ahead of many of these programs, 0.09 without that, 0.96 with an encoder for every program. An encoder begins with a fence and a barrier with MTL4VisibilityOptionResourceAlias. That
// option has the chip write its caches back to memory, and a barrier orders work, not other barriers (MTL4CommandEncoder.h). Whether it is the option, or that rays are the first work of an encoder, is not known:
// 2, 3 and "nooption" below tell the two apart. On an M5 nothing of the kind was ever seen.
//
// WINMAC_M4_RAY_START, where the last barrier ahead of such a program has the option:
//   0  nothing more, as it always was
//   1  a program of the bridge's own goes ahead, one thread that writes one word, and behind it an ordinary barrier: the barrier with the option is over before rays are traced
//   2  the same with the option on the second barrier too: the program is no longer the first of its encoder, but still right behind the option. For telling the two apart
//   3  the small program, then a new encoder, whose barrier goes without the option: the program is the first of its encoder, but not behind the option
//   4  as 1, but the small program takes some 40 us (4,096 steps of one thread, one behind the other): time for whatever may still be going on behind the barrier
//   5  as 1, and also where the program would be the first of its encoder behind a barrier without the option: rays are never the first work of an encoder
//   6  as 5, and an encoder that began with other work of the title's is parted ahead of the first of these programs, so that they begin an encoder there too, behind the small program. With 5 an M4 Pro stood
//      still 99 times in 116 minutes. For 16 of those the marks say where: 18 lost orders, all in encoders that began with something else and traced rays later on, none in one that began with them, and 15 in
//      the one that works out the shadows on hair. There a program with many waits between its threads goes ahead of the rays. What stops the GPU in there is not known: this parts the two
//   7  as 5, and only the encoders for the shadows on hair and for reflections are parted (ray-front.h). For comparing only, no chip has it by itself
//   8  as 6, and what runs right ahead of an encoder that traces rays either traces rays itself or takes some 100 us: at the end of what 6 parts off a program of one thread takes its time, beside the title's
//      work in there, and where rays begin right behind a pass that draws or another encoder, it gets an encoder of its own between the two. A program without a game (raytest) made an M4 Pro stand still 23
//      times: in 16 of them an encoder of a few microseconds had run right ahead of the rays, in 3 two small passes that draw, and never one that traced rays, though a quarter of all starts were like that. In
//      logs of the game it was an encoder of 5 to 7 us each time that could be seen, or a pass that draws nothing, and some of the short ones are those that 6 parts off. Not proven yet, so no chip has it by itself
// No barrier is ever left out, there is only more waiting.
//
// WINMAC_M4_RAY_START_AFTER_ERROR (0 without it, M3 and M4 have 8): takes the place of WINMAC_M4_RAY_START as soon as an order was lost, until the game is started again. Of 207 losses in the logs of these chips 191
// came within ten minutes of another one. So whoever has none pays nothing for it, and nearly all of them could be spared the others if 8 is what helps. How often a chip stops before and behind that line of
// the log says whether it does. A trial keeps its ways as they are.
//
// WINMAC_M4_TRIAL=SECONDS:WAY,WAY,... for a chip that loses orders: the ways take turns of so many seconds within one run, and the log counts for each how often the GPU stood still. So all of them see the
// same place, the same picture and the same state of the Mac. A way is one word, or several with "+" between them:
//   asis         as the other switches have it
//   start0 to 8  WINMAC_M4_RAY_START for this turn
//   option       every barrier has the option, as with WINMAC_M4_VIS_ALIAS=1. For a run with 3, where hardly any has it
//   nooption     every barrier stays where it is, but none has the option. Memory with two addresses may then show old bytes, so pictures can be wrong
//   onequeue     ray tracing structures are built on the main queue, in an encoder of their own
//   cut          the same, but in an order of their own, as on the second queue: it begins when all before it is done, and what comes behind it waits for its end. An order that is lost with the rays in it
//                takes no structures with it then. Needs WINMAC_M4_RT_QUEUE2, without which there are no such cuts
//   oneencoder   the same, and everything behind them waits for them
//   nochain      every call of the title's gets its builds in a block of its own, with its barriers between them (WINMAC_M4_RT_KETTE and WINMAC_M4_RT_TOPS off)
//   rebuild      a structure that would be refitted is built anew in its place, if it has the room. Costs time
//   strict       every compute encoder behind a build waits for it, whatever it does, as with WINMAC_M4_RT_NEBEN=2. Implies nochain, but for the top levels
//   nobatch      every copy and every decoding of positions is a program of its own (WINMAC_M4_RT_BATCH_MEGA and WINMAC_M4_RT_BATCH_V2 off)
//   nolazy       a barrier of the title's goes to the GPU where the title has it, not only when something comes behind it (WINMAC_M4_LAZY_BARRIER off)
//   turns        every order goes to the main queue when the one before it is done, noturns: at once (WINMAC_M4_TURNS=1 and 0, handoff-gate.h)
//   ahead        where the processor waits until the GPU is through (WINMAC_DRAIN_BEFORE without ":cut") it goes on with the frame instead, and the bridge holds back what it makes until then. The GPU gets
//                everything in the same order and has the same waits, only what comes next is ready by then (group-check.h; needs WINMAC_M4_HANDOFF_GATE=2)
//   grid         lamps are sorted into their grid on all cores, nogrid: on two (WINMAC_M4_GRID_LAYERS, lamp-grid.h). Not against dropouts, only for measuring
//   calm         all of them that only add waiting to how structures are built: onequeue+cut+strict+nochain+nobatch+nolazy+rebuild
// But for "nooption", "noturns" and a "start" below that of WINMAC_M4_RAY_START none of them takes away a wait of the GPU that anything needs. What an earlier way has built stays, and the next one goes on with it.
//
// Their order is another one in every round, the first one too, so that what a loss leaves behind does not always meet the same way. The way that is named first stays in to the end. Another one is out once
// the GPU has stood still three times in it (WINMAC_M4_TRIAL_OUT, 0: never). Time and pictures count only while rays are traced, and not in the two seconds behind a loss.
//
// A dropout counts for the way of the order that the GPU stood in, by the number of its submission, however late macOS reports it. An order that came back without an error, but TR_STOOD or more after it had
// begun, counts as well: on an M4 Max one was reported ten seconds late, and only those behind it had an error. All that comes within two seconds is one dropout, and it is that of an order with the reason
// "hang" or "timeout", or else of the oldest. The first second of each turn has a count of its own: there, orders of the way before may still be on the GPU.
enum { RS_BITS = 15, RS_MOST = 8, TR_NO_OPTION = 16, TR_ONE_QUEUE = 32, TR_ONE_ENCODER = 64, TR_START = 128, TR_NO_CHAIN = 256, TR_REBUILD = 512, TR_OPTION = 1024, TR_CUT = 2048, TR_STRICT = 4096,
       TR_NO_BATCH = 8192, TR_NO_LAZY = 16384, TR_TURNS = 32768, TR_NO_TURNS = 65536, TR_AHEAD = 131072, TR_GRID = 262144, TR_NO_GRID = 524288,
       TR_WAYS = 12 };
#define TR_STOOD .25                                 // s
#define TR_EVERY 60000000000ull                      // ns from one table to the next. The game often ends without a last one: then no more than this is missing

static int rs_set(void)
{
    static int set = -1;
    if (set < 0) {
        const char *e = getenv("WINMAC_M4_RAY_START");
        const int n = e ? atoi(e) : 0;
        set = n < 0 || n > RS_MOST ? 0 : n;
        if (set) fprintf(stderr, "winmac_metal: WINMAC_M4_RAY_START=%d: a program that traces rays does not start right behind a barrier with ResourceAlias%s\n", set,
                         set == 8 ? ", nor as the first work of an encoder, an encoder that began with something else is parted ahead of it, and what runs right ahead of it is never short" :
                         set == 7 ? ", nor as the first work of an encoder, and an encoder that began with something else is parted ahead of it for hair and reflections only" :
                         set == 6 ? ", nor as the first work of an encoder, and an encoder that began with something else is parted ahead of it" : set == 5 ? ", nor as the first work of an encoder" : "");
    }
    return set;
}

static void hf_sag(const char *form, ...) __attribute__((format(printf, 1, 2)));
static void hg_turns_set(int on);                   // handoff-gate.h
static _Atomic u64 tm_bild;                         // pictures of the title so far
static void (*hf_at_end)(u64 oldest);               // the emergency brake calls it right before it ends the game
// ---- the ways in turns. What the counts are is under tr_lock, for a handler's thread comes here too. All else under submit_lock ----
struct tr_count { u64 ns, pictures; int lost, quiet; };             // quiet: those of them without an error
static struct tr_way {
    char name[48];
    unsigned bits;
    struct tr_count early, late;                    // in the first second of its turns; behind it
    u64 rays, behind, first;                        // programs that trace rays; those right behind the option; those that were the first of their encoder
} tr_ways[TR_WAYS];
static os_unfair_lock tr_lock = OS_UNFAIR_LOCK_INIT;
static int tr_n, tr_at, tr_order[TR_WAYS], tr_pos;  // how many; the one whose turn it is; the order of this round, and how far it is
static uint32_t tr_dice;                            // what the order of the next round comes from
static int tr_rebuild __attribute__((unused));      // the submission that is being made goes that way
static u64 tr_built, tr_kept;                       // refits it built anew, and those it could not
static u64 tr_beat, tr_turn, tr_seen, tr_rays_at;   // the length of a turn; what this one has had; when a submission was last made, and when one traced rays
static u64 tr_pictures;                             // tm_bild, when a submission was last made
static u64 tr_quiet;                                // nothing counts until then
static u64 tr_said;                                 // when there was a table last
static int tr_tables;
static struct { u64 submission; int way, early, counts; } tr_of[1024];              // which way a submission went, whether that was in the first second, and whether time counted then
static struct { u64 submission, at; int way, early, quiet, rank; } tr_last;         // the dropout that was counted last; rank 2: the GPU says that it stood in this order

static int tr_out(void)
{
    static int n = -1;
    if (n < 0) { const char *e = getenv("WINMAC_M4_TRIAL_OUT"); n = e && e[0] ? atoi(e) : 3; if (n < 0) n = 0; }
    return n;
}
static int tr_asked(void) { static int on = -1; if (on < 0) { const char *e = getenv("WINMAC_M4_TRIAL"); on = e && e[0]; } return on; }
static int rs_watch(void) { return rs_set() || tr_asked(); }
static _Atomic int rs_after;                        // an order was lost
static int rs_later(void)
{
    static int later = -1;
    if (later < 0) { const char *e = getenv("WINMAC_M4_RAY_START_AFTER_ERROR"); const int n = e ? atoi(e) : 0; later = n < 0 || n > RS_MOST || !rs_set() || tr_asked() ? 0 : n; }
    return later;
}
static int rs_now(void) { return rs_later() && atomic_load_explicit(&rs_after, memory_order_relaxed) ? rs_later() : rs_set(); }
static void rs_lost(u64 submission)                 // on a handler's thread
{
    if (!rs_later() || rs_later() == rs_set() || atomic_exchange(&rs_after, 1)) return;
    hf_sag("[winmac-hang] submission %llu was lost: from here on programs that trace rays start as with WINMAC_M4_RAY_START=%d, no longer as with %d, until the game is started again (WINMAC_M4_RAY_START_AFTER_ERROR)\n",
           (unsigned long long)submission, rs_later(), rs_set());
}
static int tr_is_out(int way) { return way && tr_out() && tr_ways[way].early.lost + tr_ways[way].late.lost >= tr_out(); }

static void tr_mix(void)                            // the order of the next round
{
    for (int i = tr_n - 1; i > 0; i--) {
        tr_dice = tr_dice * 1664525u + 1013904223u;
        const int k = (int)((tr_dice >> 8) % (uint32_t)(i + 1)), other = tr_order[i];
        tr_order[i] = tr_order[k];
        tr_order[k] = other;
    }
}
static void tr_brake(u64 submission);
static void tr_read(void)
{
    static int done;
    if (done || !tr_asked()) return;
    done = 1;
    static const struct { const char *name; unsigned bits; } words[] = {
        { "asis", 0 }, { "start0", TR_START }, { "start1", TR_START | 1 }, { "start2", TR_START | 2 }, { "start3", TR_START | 3 }, { "start4", TR_START | 4 },
        { "start5", TR_START | 5 }, { "start6", TR_START | 6 }, { "start7", TR_START | 7 }, { "start8", TR_START | 8 }, { "option", TR_OPTION }, { "nooption", TR_NO_OPTION }, { "onequeue", TR_ONE_QUEUE }, { "oneencoder", TR_ONE_QUEUE | TR_ONE_ENCODER },
        { "cut", TR_ONE_QUEUE | TR_CUT }, { "nochain", TR_NO_CHAIN }, { "rebuild", TR_REBUILD }, { "strict", TR_STRICT }, { "nobatch", TR_NO_BATCH }, { "nolazy", TR_NO_LAZY },
        { "turns", TR_TURNS }, { "noturns", TR_NO_TURNS }, { "ahead", TR_AHEAD }, { "grid", TR_GRID }, { "nogrid", TR_NO_GRID }, { "calm", TR_ONE_QUEUE | TR_CUT | TR_STRICT | TR_NO_CHAIN | TR_NO_BATCH | TR_NO_LAZY | TR_REBUILD },
    };
    char text[512];
    snprintf(text, sizeof text, "%s", getenv("WINMAC_M4_TRIAL"));
    char *list = strchr(text, ':'), *next = NULL;
    const double seconds = atof(text);
    int bad = !list || !(seconds >= 1 && seconds <= 3600), n = 0;
    unsigned all = 0;
    for (char *one = bad ? NULL : strtok_r(list + 1, ",", &next); one && !bad; one = strtok_r(NULL, ",", &next)) {
        if (n == TR_WAYS) { bad = 1; break; }
        struct tr_way *const way = &tr_ways[n++];
        snprintf(way->name, sizeof way->name, "%s", one);
        char *more = NULL;
        for (char *word = strtok_r(one, "+", &more); word && !bad; word = strtok_r(NULL, "+", &more)) {
            int known = 0;
            for (size_t i = 0; i < sizeof words / sizeof *words; i++) if (!strcmp(word, words[i].name)) { way->bits |= words[i].bits; known = 1; }
            if (!known) bad = 1;
        }
        if ((way->bits & TR_TURNS && way->bits & TR_NO_TURNS) || (way->bits & TR_GRID && way->bits & TR_NO_GRID)) bad = 1;
        all |= way->bits;
    }
    if (bad || !n) {
        hf_sag("[winmac-trial] WINMAC_M4_TRIAL=%s cannot be read, so there is no trial (ray-start.h)\n", getenv("WINMAC_M4_TRIAL"));
        return;
    }
    tr_beat = (u64)(seconds * 1e9);
    for (int i = 0; i < n; i++) tr_order[i] = i;
    tr_dice = (uint32_t)(now_ns() >> 10);
    const uint32_t dice = tr_dice;
    os_unfair_lock_lock(&tr_lock);
    tr_n = n;
    tr_mix();
    tr_at = tr_order[0];
    tr_said = now_ns();
    tr_pictures = atomic_load_explicit(&tm_bild, memory_order_relaxed);
    os_unfair_lock_unlock(&tr_lock);
    hf_at_end = tr_brake;
    hf_sag("[winmac-trial] %d ways in turns of %g s, it begins with %s. The order of the rounds comes from %u\n", tr_n, seconds, tr_ways[tr_at].name, dice);
    if (all & TR_CUT && !nq_da) hf_sag("[winmac-trial] \"cut\" and \"calm\" need WINMAC_M4_RT_QUEUE2: structures are built on the main queue then, but in no order of their own\n");
    const char *const gate = getenv("WINMAC_M4_HANDOFF_GATE");
    for (int i = 0; i < 2; i++)
        if (all & (i ? TR_AHEAD : TR_TURNS) && !(gate && atoi(gate) >= 2)) hf_sag("[winmac-trial] \"%s\" needs WINMAC_M4_HANDOFF_GATE=2: it changes nothing here\n", i ? "ahead" : "turns");
}
// The starter reads it (tools/starter/kern/protokoll.py, VERGLEICH). tr_lock is held. One text, so that no other line comes in between.
static void tr_table(const char *why)
{
    char s[5000];
    int k = snprintf(s, sizeof s, "[winmac-trial] table %d (%s): %d ways in turns of %g s", ++tr_tables, why, tr_n, tr_beat / 1e9);
    if (tr_built + tr_kept) k += snprintf(s + k, sizeof s - (size_t)k, "; rebuild: %llu built anew, %llu refitted as ever for want of room", (unsigned long long)tr_built, (unsigned long long)tr_kept);
    k += snprintf(s + k, sizeof s - (size_t)k, "\n");
    for (int i = 0; i < tr_n; i++) {
        const struct tr_way *const way = &tr_ways[i];
        const struct tr_count *const l = &way->late, *const e = &way->early;
        k += snprintf(s + k, sizeof s - (size_t)k, "[winmac-trial]   %s: dropouts %d (%d without an error) in %.1f s and %llu pictures; in the first second of its turns %d (%d) in %.1f s and %llu pictures | "
                      "%llu programs traced rays, %llu right behind the option, %llu first of their encoder%s\n", way->name, l->lost, l->quiet, l->ns / 1e9, (unsigned long long)l->pictures, e->lost, e->quiet,
                      e->ns / 1e9, (unsigned long long)e->pictures, (unsigned long long)way->rays, (unsigned long long)way->behind, (unsigned long long)way->first, tr_is_out(i) ? " | out" : "");
    }
    snprintf(s + k, sizeof s - (size_t)k, "[winmac-trial] table %d ends\n", tr_tables);
    hf_sag("%s", s);
    tr_said = now_ns();
}
static void tr_end(void)                            // the title ends
{
    os_unfair_lock_lock(&tr_lock);
    if (tr_n) tr_table("the end");
    os_unfair_lock_unlock(&tr_lock);
}
static void tr_turns(unsigned bits)                 // whether orders take turns from here on: as the way says, or as WINMAC_M4_TURNS does
{
    static int usual = -1, is;
    if (usual < 0) { const char *e = getenv("WINMAC_M4_TURNS"); const int is_set = e ? atoi(e) : 0; is = usual = is_set < 1 ? 0 : is_set > 1 ? 2 : 1; }
    const int now = bits & TR_NO_TURNS ? 0 : bits & TR_TURNS ? 1 : usual;
    if (now != is) hg_turns_set(is = now);
}
// Once for every submission, as it is begun: the bits of the way it goes.
static unsigned tr_begin(u64 submission)
{
    tr_read();
    if (!tr_n) return (unsigned)rs_now();
    os_unfair_lock_lock(&tr_lock);
    if (atomic_load(&hf_ohne_strahlen)) {           // an order that built structures was lost. The programs run on, but there is nothing for a ray to hit any more: no longer what is to be compared
        tr_table("rays are switched off since the last loss, so the trial ends here");
        tr_n = 0;
        os_unfair_lock_unlock(&tr_lock);
        tr_turns(0);
        return (unsigned)rs_set();
    }
    const u64 now = now_ns(), step = tr_seen ? now - tr_seen : 0, pictures = atomic_load_explicit(&tm_bild, memory_order_relaxed);
    const int counts = now - tr_rays_at < 250000000ull && step < 250000000ull && now >= tr_quiet;
    tr_seen = now;
    if (counts) {
        struct tr_count *const c = tr_turn < 1000000000ull ? &tr_ways[tr_at].early : &tr_ways[tr_at].late;
        c->ns += step;
        c->pictures += pictures - tr_pictures;
        tr_turn += step;
    }
    tr_pictures = pictures;
    if (tr_turn >= tr_beat) {
        tr_turn = 0;
        do {
            if (++tr_pos == tr_n) { tr_pos = 0; tr_mix(); }
            tr_at = tr_order[tr_pos];
        } while (tr_is_out(tr_at));
        hf_sag("[winmac-trial] from submission %llu on: %s\n", (unsigned long long)submission, tr_ways[tr_at].name);
    }
    if (now - tr_said >= TR_EVERY) tr_table("every minute");
    tr_of[submission & 1023] = (typeof(*tr_of)){ submission, tr_at, tr_turn < 1000000000ull, counts };
    const unsigned bits = tr_ways[tr_at].bits;
    os_unfair_lock_unlock(&tr_lock);
    tr_turns(bits);
    return bits & TR_START ? bits : (bits & ~(unsigned)RS_BITS) | (unsigned)rs_set();
}
// Such a program is about to be encoded.
static void tr_ray(int behind, int first)
{
    if (!tr_n) return;
    os_unfair_lock_lock(&tr_lock);
    struct tr_way *const way = &tr_ways[tr_at];
    way->rays++;
    way->behind += behind != 0;
    way->first += first != 0;
    os_unfair_lock_unlock(&tr_lock);
    tr_rays_at = tr_seen;
}
static void tr_add(int sign)                        // the dropout in tr_last. tr_lock is held
{
    struct tr_count *const c = tr_last.early ? &tr_ways[tr_last.way].early : &tr_ways[tr_last.way].late;
    c->lost += sign;
    if (tr_last.quiet) c->quiet += sign;
}
// The GPU stood still in an order of this submission. Several orders come back together then: they are one dropout. tr_lock is held.
static void tr_dropout(u64 submission, const char *how, int quiet, int rank)
{
    const u64 now = now_ns();
    const int same = now < tr_quiet, known = tr_of[submission & 1023].submission == submission;
    tr_quiet = now + 2000000000ull;
    if (same && (!known || (tr_last.submission && (rank < tr_last.rank || (rank == tr_last.rank && submission >= tr_last.submission))))) return;
    if (!known) { tr_last.submission = 0; tr_last.at = now; hf_sag("[winmac-trial] a dropout: submission %llu, too long ago to say which way it went\n", (unsigned long long)submission); return; }
    const int again = same && tr_last.submission;
    if (again) tr_add(-1);
    tr_last = (typeof(tr_last)){ submission, now, tr_of[submission & 1023].way, tr_of[submission & 1023].early, quiet, rank };
    tr_add(1);
    const struct tr_way *const way = &tr_ways[tr_last.way];
    hf_sag("[winmac-trial] a dropout%s: submission %llu (%s), the way was %s, its number %d%s\n", again ? ", and it was rather this one" : "", (unsigned long long)submission, how, way->name,
           way->early.lost + way->late.lost, tr_last.early ? ", in the first second of a turn" : "");
    tr_table("a dropout");
}
// An order is back, on a handler's thread. begun: on the GPU, 0: not known; now: the same clock.
static void tr_back(u64 submission, int lost, long reason, double begun, double now)
{
    if (!tr_n || !(lost || (begun > 0 && now - begun >= TR_STOOD))) return;
    char how[64];
    if (lost) snprintf(how, sizeof how, "%s", er_name(reason) ?: "no reason given");
    else snprintf(how, sizeof how, "no error, but back %.0f ms after it began", (now - begun) * 1e3);
    os_unfair_lock_lock(&tr_lock);
    // Without an error it says something only where rays were being traced: a menu or a covered window has long pauses of its own.
    if (tr_n && (lost || (tr_of[submission & 1023].submission == submission && tr_of[submission & 1023].counts))) tr_dropout(submission, how, !lost, lost && (reason == 2 || reason == 3) ? 2 : 1);
    os_unfair_lock_unlock(&tr_lock);
}
// The emergency brake ends the game, and this is the oldest submission that is still on the GPU. It counts, unless it belongs to a dropout just counted. No waiting for the lock: whoever holds it may be stuck.
static void tr_brake(u64 submission)
{
    if (!tr_n || !os_unfair_lock_trylock(&tr_lock)) return;
    if (submission && !(tr_last.at && now_ns() - tr_last.at < 15000000000ull)) tr_dropout(submission, "it never came back, and the game is ended", 1, 1);
    else tr_table("the game is ended");
    os_unfair_lock_unlock(&tr_lock);
}

// ---- the small program ----
// Where each of them writes its word: ray-last.h
enum { RL_ORDERS = 64, RL_MOST = 32, RL_STEP = 16, RL_SPARE = RL_ORDERS * RL_MOST * RL_STEP };
static uint8_t *rl_words;
static u64 rl_next(void);
static u64 rs_good;                                 // 8: the last pass that rays may begin right behind, by pl_ever: it traces rays itself, or it takes its time
static int rs_step(id<MTL4ComputeCommandEncoder> encoder, id<MTL4ArgumentTable> usual, int large) API_AVAILABLE(macos(26.0))      // submit_lock held. large: 1 some 50 us, 2 some 100 (on an M5 Pro). 0: there is none
{
    static id<MTLComputePipelineState> pipeline, longer, longest;
    static id<MTL4ArgumentTable> table;
    static id<MTLBuffer> word;
    static int asked;
    if (!asked) {
        asked = 1;
        NSError *e = nil;
        id<MTLLibrary> library = [device newLibraryWithSource:@"#include <metal_stdlib>\nusing namespace metal;\nkernel void ray_start(device uint *word [[buffer(0)]]) { word[0] = 1; }\n"
            "static void take_time(device uint *word, uint steps) { uint x = word[1] | 1; for (uint i = 0; i < steps; i++) x = (x * 1664525u + 1013904223u) ^ (x >> 7); word[1] = x; }\n"
            "kernel void ray_start_longer(device uint *word [[buffer(0)]]) { take_time(word, 4096); }\n"
            "kernel void ray_start_longest(device uint *word [[buffer(0)]]) { take_time(word, 8192); }" options:nil error:&e];
        id<MTLFunction> function = [library newFunctionWithName:@"ray_start"], second = [library newFunctionWithName:@"ray_start_longer"], third = [library newFunctionWithName:@"ray_start_longest"];
        pipeline = function ? [device newComputePipelineStateWithFunction:function error:&e] : nil;
        longer = second ? [device newComputePipelineStateWithFunction:second error:&e] : nil;
        longest = third ? [device newComputePipelineStateWithFunction:third error:&e] : nil;
        word = [device newBufferWithLength:RL_SPARE + RL_STEP options:MTLResourceStorageModeShared | MTLResourceHazardTrackingModeUntracked];
        MTL4ArgumentTableDescriptor *d = [MTL4ArgumentTableDescriptor new];
        d.maxBufferBindCount = 1;
        table = [device newArgumentTableWithDescriptor:d error:&e];
        if (!pipeline || !longer || !longest || !word || !table) {
            fprintf(stderr, "winmac_metal: WINMAC_M4_RAY_START: the small program did not build, so programs that trace rays start as before: %s\n", e.localizedDescription.UTF8String ?: "?");
            pipeline = nil;
        } else {
            make_resident(word);
            rl_words = word.contents;
        }
    }
    if (!pipeline) return 0;
    [table setAddress:word.gpuAddress + (large ? RL_SPARE : rl_next()) atIndex:0];
    [encoder setComputePipelineState:large == 2 ? longest : large ? longer : pipeline];
    [encoder setArgumentTable:table];
    [encoder dispatchThreadgroups:MTLSizeMake(1, 1, 1) threadsPerThreadgroup:MTLSizeMake(1, 1, 1)];
    [encoder setArgumentTable:usual];
    return 1;
}
