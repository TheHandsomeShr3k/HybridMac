#!/bin/sh
# What a program that traces rays starts behind (WINMAC_M4_RAY_START), and the ways that take turns (WINMAC_M4_TRIAL), tools/metal/bridge/ray-start.h. The bridge's own text with made-up commands, and a
# book of what the chip was told. No GPU is asked for anything. Three programs: how it begins and how dropouts are counted, where structures are built and what WINMAC_DRAIN_BEFORE waits for, and the
# barriers around their copies.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
bridge="$root/tools/macos/metal-bridge.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-ray-start.XXXXXX")"
trap 'rm -f "$tmp"/submit.text "$tmp"/check* "$tmp"/order* "$tmp"/batch*; rmdir "$tmp"' EXIT
# What takes a submission to Metal 4. The older queues have the same commands once more, further down in the bridge
sed -n '/^static NTSTATUS submit_metal4_impl(/,/^static NTSTATUS submit_metal4(/p' "$bridge" > "$tmp/submit.text"

{
    cat <<'OBJC'
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <assert.h>
#include <os/lock.h>
#include <pthread.h>
#include <stdarg.h>
#include <stdatomic.h>
typedef unsigned long long u64;
static u64 now = 1000000000000ull;
static int nq_da = 1;
static u64 now_ns(void) { return now; }
static _Atomic int hf_ohne_strahlen;
static const char *er_name(long code) { return code == 3 ? "hang" : NULL; }
static id<MTLDevice> device;
static void make_resident(id<MTLAllocation> a) { (void)a; }
static char said[1 << 18];
OBJC
    sed 's/^static int rs_step(/static int real_step(/' "$root/tools/metal/bridge/ray-start.h"
    cat <<'OBJC'
static u64 rl_next(void) { return 0; }               // ray-last.sh
static void hf_sag(const char *form, ...)
{
    va_list l;
    va_start(l, form);
    const size_t at = strlen(said);
    vsnprintf(said + at, sizeof said - at, form, l);
    va_end(l);
}
// ---- an encoder that only writes down what it is told ----
// N a new encoder, F its wait, O a barrier with the option, B one without it, D a program, R one that traces rays, S the small one, s the longer one, L the one that takes its time, E the end
static char book[4096];
static int written;
static void note(char c) { if (written < (int)sizeof book - 1) { book[written++] = c; book[written] = 0; } }
static char passes[4096];                            // the same with a P for each pass that draws, and without barriers
static void pass_note(char c) { const size_t n = strlen(passes); assert(n + 1 < sizeof passes); passes[n] = c; passes[n + 1] = 0; }
static u64 pl_ever;                                  // order-programs.h
@interface Encoder : NSObject @end
@implementation Encoder
- (void)barrierAfterEncoderStages:(MTLStages)a beforeEncoderStages:(MTLStages)b visibilityOptions:(MTL4VisibilityOptions)v { assert(a && b); note(v & MTL4VisibilityOptionResourceAlias ? 'O' : 'B'); }
- (void)waitForFence:(id)f beforeEncoderStages:(MTLStages)b { (void)f; assert(b); note('F'); }
- (void)updateFence:(id)f afterEncoderStages:(MTLStages)a { (void)f; assert(a & MTLStageDispatch); }
- (void)setArgumentTable:(id)t { (void)t; }
- (void)endEncoding { note('E'); }
@end
@interface Commands : NSObject @end
@implementation Commands - (Encoder *)computeCommandEncoder { note('N'); pass_note('N'); return [Encoder new]; } - (void)endCommandBuffer { } @end
static int no_step;                                  // the small programs did not build
static int rs_step(Encoder *e, id table, int large) { (void)e; (void)table; if (no_step) return 0; note(large == 2 ? 'L' : large ? 's' : 'S'); if (large == 2) pass_note('L'); return 1; }
static int longs;                                    // how many the log is told of
static void pl_long(void) { longs++; }
static int nq_schalter(void) { return 0; }
#define OBJ(handle) ((__bridge id)(void *)(uintptr_t)(handle))
OBJC
    sed -n '/^\/\/ ---- begin neben_kopf.inc.m/,/^\/\/ ---- end neben_kopf.inc.m/p; /^static int nb_ohne_strahlen(/p' "$bridge"
    cat <<'OBJC'
static u64 program[3];                               // D, R and r of run(), noted as make_pipeline() does it with what the converter says of them
static void programs(void)
{
    NSString *const says[] = { @"{\"ShaderType\":\"Compute\",\"UsesRayQuery\":false,\"UsesTraceRay\":false}", @"{\"ShaderType\":\"Compute\",\"UsesRayQuery\":true,\"UsesTraceRay\":false}", nil };
    for (int i = 0; i < 3; i++) { NSObject *const pipeline = [NSObject new]; nb_programm(says[i]); nb_pipe_neu(pipeline); program[i] = (u64)(uintptr_t)CFBridgingRetain(pipeline); }
}
static int hg_rays;                                  // handoff-gate.h: the order that is being made has a program that traces rays (WINMAC_M4_TURNS=2)
static int hg_turns_on(void) { return atoi(getenv("WINMAC_M4_TURNS") ?: "0"); }
static int asked = 1;                                // whether anybody asks which orders those are
static MTLStages m4_compute_stages(MTLStages some) { return some; }      // as with WINMAC_METAL4_TBDR_OVERLAP=1; stages.sh looks at 0
enum { VA_RECHNEN, VA_RECHNEN_ANFANG, VA_ZEICHNEN, VA_ZEICHNEN_ANFANG, VA_STELLEN };
static u64 va_n[4][VA_STELLEN][2];
static _Atomic u64 enc_compute;
#define M4_RESET_COMPUTE_CACHE() do { cur_cpipe = 0; } while (0)
OBJC
    sed -n '/^enum {$/,/^};$/{/K_DISPATCH = 1,/,/^};$/p;}' "$bridge" | sed '1s/^/enum { /'
    cat "$root/tools/metal/bridge/ray-front.h"
    sed -n '/^#define VA_ZAEHLE(/,/^#define RS_LONG(/p' "$bridge"
    cat <<'OBJC'
enum { OP_COMPUTE, PL_ALL = 1, PL_VERTICES = 4, PL_BLOCK = 8, PL_PARTED = 16, PL_SECOND = 32 };       // what the log says about a pass (order-programs.h) is not looked at here
static struct { int waits; } pl_none;
#define m4_bb_counts(b, kind) 0
#define pl_begin(kind, so_far) (pl_ever++, &pl_none)
#define FM(way, ...) do { } while (0)                // nor are the few time marks (few-marks.h)
OBJC
    cat <<'OBJC'
#define VA_ANFANG() do { [ce4 barrierAfterEncoderStages:M4_COMP_STAGES beforeEncoderStages:M4_COMP_STAGES visibilityOptions:M4_VIS]; VA_ZAEHLE(VA_RECHNEN_ANFANG, M4_VIS); } while (0)
#define M4_END_COMPUTE assert(0)                     // the other way to part an encoder, where the counts are not read ahead of barriers
#define M4_COMPUTE assert(0)
static const int stats_on = 0;
static _Atomic u64 ind_direct_splits, m4_lazy_bar_elided_n;
OBJC
    sed -n '/^#define M4_IND_SPLIT(/,/^        } while (0)$/p; /^#define RS_FRONT(/p; /^#define RS_PART() /,/^        } while (0)$/p; /^#define M4_RAY_START(/,/^        } while (0)$/p' "$bridge"
    cat <<'OBJC'
// One submission. D a program, R one that traces rays (r: another one, of which nothing is known), T a program that memory tells how much to run, | a barrier of the title's, P a pass that draws: the encoder ends
// and the next one begins behind a barrier. X: the encoder ends, and nothing is drawn. A number ahead of a T: so many. goes_on: the order before ended with what `passes` still has.
static int goes_on;
static u64 program_of(char c) { return program[c == 'R' ? 1 : c == 'r' ? 2 : 0]; }
static void run(const char *text, unsigned rs_way, int option)
{
    static u64 w[1 << 14];                           // the commands as the bridge gets them, for ray-front.h
    char all[1 << 10], *s = all;
    struct { u64 words; } args = { 0 }, *const a = &args;
    for (; *text; text++) {
        int n = 1;
        if (*text >= '0' && *text <= '9') { n = (int)strtol(text, (char **)&text, 10); assert(*text == 'T'); }
        while (n--) {
            const u64 kind = *text == 'P' || *text == 'X' ? K_PASS : *text == '|' ? K_BARRIER : *text == 'T' ? K_INDIRECT : K_DISPATCH, len = kind == K_DISPATCH ? 12 : kind == K_INDIRECT ? 17 : 2;
            assert(s < all + sizeof all - 1 && a->words + len < sizeof w / sizeof *w);
            memset(w + a->words, 0, len * sizeof *w);
            w[a->words] = len << 16 | kind;
            if (kind == K_DISPATCH) w[a->words + 1] = program_of(*text);
            if (kind == K_INDIRECT) { w[a->words + 1] = 2; w[a->words + 9] = program_of('D'); }
            a->words += len;
            *s++ = *text;
        }
    }
    *s = 0;
    s = all;
    u64 at = 0, rs_whole = 0;
OBJC
    sed -n '/^        const int rs_on = /p; /^        const int rs_marks = /p' "$bridge"
    cat <<'OBJC'
    const int m4_alias = option ? 1 : 0, use_qbar = 0, nb_enc = 0, nq_im = 0;
    const MTLStages M4_COMP_STAGES = MTLStageDispatch | MTLStageBlit | MTLStageAccelerationStructure;
    const MTL4VisibilityOptions M4_VIS = MTL4VisibilityOptionDevice | (option ? MTL4VisibilityOptionResourceAlias : 0);
    struct { unsigned n_disp, n_ind_c, n_blas, n_tlas, n_rt_dec, n_rt_pos, n_as_cp, n_blit, n_comp_enc, n_ind_split; } bb = { 0 };
    Encoder *ce4 = nil;
    Commands *const m4_cb = [Commands new];
    id m4_arg_c = nil, m4_ind_fence = m4_cb;
    MTLStages m4_c_dirty = 0, m4_c_used = 0, va_ohne = 0;
    u64 cur_cpipe = 0, rs_empty = 0, rs_pipe = 0, m4_bw_bloom = 0, m4_br_bloom = 0;
    int rs_own = 0, rs_rays = 0, va_c = 0, m4_c_bar_pending = 0, m4_ind_bar = 0;
    const int prof_slot = -1;
    uint32_t prof_c_ops = 0, prof_c_other = 0;
    if (!goes_on) { rs_good = pl_ever + 9; passes[0] = 0; }
    int rs_last = 0, m4_as_seen_n = 0, m4_as_read_n = 0, m4_rt_sz_n = 0, m4_as_blas_dirty = 0, m4_as_tlas_dirty = 0, m4_as_tlas_src_n = 0, m4_bw_n = 0, m4_br_n = 0, m4_rtp_wn = 0, m4_rtp_rn = 0, m4_uav_wn = 0,
        cur_uav_clr_mode = -1;
    enum { M4_WAVE_NONE = 0 } m4_c_wave_kind = M4_WAVE_NONE;
    const int rays = strchr(s, 'R') || strchr(s, 'r');
    hg_rays = 0;
    written = 0; book[0] = 0;
    for (; *s; at += w[at] >> 16 & 0xffff, s++) {
        if (*s == 'P' || *s == 'X') { if (ce4) [ce4 endEncoding]; ce4 = nil; if (*s == 'P') { pl_ever++; pass_note('P'); } continue; }
        if (*s == '|') { if (ce4 && m4_c_dirty) { [ce4 barrierAfterEncoderStages:m4_c_dirty beforeEncoderStages:M4_COMP_STAGES visibilityOptions:M4_VIS]; VA_ZAEHLE(VA_RECHNEN, M4_VIS); m4_c_dirty = 0; } continue; }
        if (!ce4) {
            ce4 = [m4_cb computeCommandEncoder];
            bb.n_comp_enc++;
            pl_ever++;
            RS_FRESH();
            [ce4 waitForFence:m4_ind_fence beforeEncoderStages:M4_COMP_STAGES];
            m4_c_dirty = 0; m4_c_used = 0; cur_cpipe = 0;
            if (m4_alias) { [ce4 barrierAfterEncoderStages:M4_COMP_STAGES beforeEncoderStages:M4_COMP_STAGES visibilityOptions:M4_VIS]; VA_ZAEHLE(VA_RECHNEN_ANFANG, M4_VIS); }
        }
        const u64 pipe = program_of(*s);
        if (RS_PARTS(pipe)) M4_IND_SPLIT();
        M4_RAY_START(pipe);
        cur_cpipe = pipe;
        bb.n_disp++;
        note(pipe == program[0] ? 'D' : 'R');
        pass_note(pipe == program[0] ? 'D' : 'R');
        m4_c_dirty |= MTLStageDispatch;
        m4_c_used |= MTLStageDispatch;
    }
    if (ce4) [ce4 endEncoding];
    assert(hg_rays == (rays && asked));
    (void)m4_c_wave_kind; (void)m4_as_seen_n; (void)m4_as_read_n; (void)m4_rt_sz_n; (void)m4_as_blas_dirty; (void)m4_as_tlas_dirty; (void)m4_as_tlas_src_n; (void)m4_bw_n; (void)m4_br_n; (void)m4_bw_bloom; (void)m4_br_bloom;
    (void)m4_rtp_wn; (void)m4_rtp_rn; (void)m4_uav_wn; (void)cur_uav_clr_mode; (void)va_ohne; (void)cur_cpipe; (void)va_c; (void)m4_ind_bar;
    (void)prof_c_ops; (void)prof_c_other;
}
OBJC
    cat "$root/tools/metal/bridge/old-gaps.h"
    cat <<'OBJC'
// The submission has a command that cannot be read: the bridge's own text for throwing the open order away. Returns 0 as it does there. If a part of it was handed over, what it used is free once the next
// submission is done, else at once.
static int thrown_away(int cut)
{
    const struct { int is_split; } bb = { cut };
    static pthread_mutex_t submit_lock = PTHREAD_MUTEX_INITIALIZER;
    static struct { _Atomic int in_use; } m4_prof_slots[1];
    static _Atomic int cb_inflight;
    struct { u64 bad; } args = { 0 }, *const a = &args;
    struct { int an, offen, voll, antwort; } nb_l = { 1, 0, 0, 0 }, nb = nb_l, kt_d = nb_l;
    const int ok = 0, rt_scratch_standalone = 1, prof_slot = 0;
    const u64 at = 5;
    u64 serial_slot = 1, *const rt_scratch_serial_slot = &serial_slot;
    id rt_scratch = [NSObject new], m4_al = nil;
    u64 m4_scratch_serial[2] = { 3, 3 }, m4_tlab_serial[2] = { 3, 3 };
    const u64 last_serial = 8;
    const int scratch_slot = 1, tlab_slot = 0;
    NSMutableArray *cb_retain = [NSMutableArray arrayWithObject:[NSObject new]];
    Commands *const m4_cb = [Commands new];
    const int cb_had_fsr4 = cut ? 0 : 2;                // MetalFX's scaler is in it, or in the part that was handed over: only the first is missing in its past
    _Atomic int erh_mfx_anew = 0;
    pthread_mutex_lock(&submit_lock);
#define return assert(erh_mfx_anew == !cut); assert(serial_slot == (cut ? 9 : 0) && m4_scratch_serial[1] == (cut ? 9 : 3) && m4_scratch_serial[0] == 3 && m4_tlab_serial[0] == (cut ? 9 : 3) && og_refused.count == cut); return
#define aw_art() 1
#define m4_defer_unresident_rt(buffer) ((void)(buffer))
#define m4_drain_deferred_unresident_rt() ((void)0)
#define m4_return_pair(al, cb) ((void)(al), (void)(cb))
OBJC
    sed -n '/^        if (!ok) {$/,/^        }$/p' "$tmp/submit.text"
    cat <<'OBJC'
#undef return
    return 1;
}
// The emergency brake ends the game, and the chip still has these: an older one that shows a picture, which is not of Metal 4, and three of the main and the second queue.
#define HF_SCHLUSS() ((void)0)
#define hf_zaehler() ((void)0)
#define hf_flug(open, n, t, load, all) ((void)(t), (void)(load))
OBJC
    sed -n '/^struct hf_auftrag {/p; /^static int hf_aus(/,/^}/p' "$bridge"
    cat <<'OBJC'
static void brake(u64 oldest)
{
    struct hf_auftrag open[4];
    memset(open, 0, sizeof open);
    open[0].serie = oldest - 2; open[0].schlange = 2;
    open[1].serie = oldest + 1;
    open[2].serie = oldest; open[2].schlange = 1;
    open[3].serie = oldest + 1; open[3].schlange = 1;
    assert(hf_aus(open, 4, now, 100) == 1);
}
// The title ends. What is left to write of the converted programs then is not looked at here.
typedef uint32_t NTSTATUS;
#define aw_bericht(last) ((void)0)
static void archive_flush(const char *why, u64 ms, u64 *ok, u64 *dirty, u64 *pending) { (void)why; (void)ms; (void)dirty; (void)pending; *ok = 1; }
OBJC
    sed -n '/^struct archive_flush_args {/p; /^static NTSTATUS archive_flush_entry(/,/^}/p' "$bridge"
    cat <<'OBJC'
static void title_ends(void) { struct archive_flush_args a = { 0 }; assert(!archive_flush_entry(&a) && a.ok); }
#define IS(commands, way, option, is) do { run(commands, way, option); if (strcmp(book, is)) { printf("line %d: %s with %d is %s, not %s\n", __LINE__, commands, way, book, is); return 1; } } while (0)
// Is a program that traces rays right behind the option, that is, has nothing ended between the two?
static int right_behind(void)
{
    int option = 0, work = 0;
    for (const char *c = book; *c; c++) {
        if (*c == 'N') option = work = 0;
        else if (*c == 'O') { option = 1; work = 0; }
        else if (*c == 'B') { if (work) option = 0; work = 0; }
        else if (*c == 'R') { if (option) return 1; work = 1; }
        else if (*c == 'D' || *c == 'S' || *c == 's') work = 1;
    }
    return 0;
}
// Is what ran right ahead of a pass that begins with rays one that traces rays too, or one that takes its time? The first of all has nothing ahead of it that anybody knows of.
static int never_short(void)
{
    const char *before = NULL;
    for (const char *c = passes; *c;) {
        const char *const next = c + 1 + strcspn(c + 1, "NP");
        const int drawn = *c == 'P', rays = !drawn && c[1] == 'R';
        if (rays && !(before && *before != 'P' && strcspn(before, "RL") < (size_t)(c - before))) return 0;
        before = c;
        c = next;
    }
    return 1;
}
static int turns_set = -1, turns_n;                 // what the trial told handoff-gate.h last, and how often
static void hg_turns_set(int on) { turns_set = on; turns_n++; }
static uint32_t dice = 7;
static uint32_t any(uint32_t below) { dice = dice * 1664525 + 1013904223; return (dice >> 8) % below; }

// A submission `ms` after the last one, with so many programs that trace rays, and a picture of its own.
static void submission(u64 number, u64 ms, int rays) { now += ms * 1000000; tm_bild++; (void)tr_begin(number); for (int i = 0; i < rays; i++) tr_ray(1, !i); }
static void back(u64 number, int lost, long reason, double ago) { const double t = now / 1e9; tr_back(number, lost, reason, ago ? t - ago : 0, t); }
static int lost(int way) { return tr_ways[way].early.lost + tr_ways[way].late.lost; }
static int all_lost(void) { int n = 0; for (int i = 0; i < tr_n; i++) n += lost(i); return n; }
static int tables(void) { int n = 0; for (const char *s = said; (s = strstr(s, "[winmac-trial] table ")); s++) n += !strstr(s, " ends\n") || strstr(s, " ends\n") > strchr(s, '\n'); return n; }
// Frames until the turn of `way` is at least `ns` old. Returns the number of the last submission.
static u64 until(u64 n, int way, u64 ns)
{
    for (int i = 0; i < 100000; i++) { submission(++n, 16, 3); if (tr_at == way && tr_turn >= ns && now >= tr_quiet) return n; }
    assert(0);
    return n;
}

int main(int count, char **word)
{
    @autoreleasepool {
        programs();
        if (count > 2 && !strcmp(word[1], "begin")) {       // which way comes first
            now += (u64)atoi(word[2]) * 1000000;
            submission(1, 0, 0);
            printf("%s\n", tr_ways[tr_at].name);
            return 0;
        }
        if (count > 1 && !strcmp(word[1], "trial")) {       // asis, start1 and nooption, two seconds each
            u64 n = 0;
            int turns[3] = { 0 }, last = -1, lost_in = 0, orders = 0;       // last: the place in the round, another one with every turn
            char order[8] = "", before[8] = "";
            submission(++n, 0, 0);
            for (int i = 0; i < 40; i++) submission(++n, 16, 0);     // a menu: no rays, no time, no pictures
            assert(tr_n == 3 && tr_at == tr_order[0]);
            for (int i = 0; i < 3; i++) assert(!tr_ways[i].early.ns && !tr_ways[i].late.ns && !tr_ways[i].early.pictures);
            for (int i = 0; i < 3000; i++) {
                submission(++n, 16, 3);
                if (tr_pos != last) {
                    last = tr_pos;
                    turns[tr_at]++;
                    if (lost(2) < 3) {                      // every round has each way once, and not always in the same order
                        const size_t k = strlen(order);
                        order[k] = (char)('0' + tr_at); order[k + 1] = 0;
                        if (k == 2) { assert(strchr(order, '0') && strchr(order, '1') && strchr(order, '2')); orders += before[0] && strcmp(order, before); strcpy(before, order); order[0] = 0; }
                    }
                }
                if (tr_at == 0 && i % 400 == 50) { back(n, 1, 3, .1); back(n, 1, 5, .1); back(n + 1, 1, 5, .1); }   // three orders fall together: one dropout
                if (tr_at == 2 && lost_in != turns[2]) { lost_in = turns[2]; now += 2100000000ull; back(n, 1, 3, .1); }        // one a turn
            }
            assert(lost(2) == 3 && turns[2] == 3);          // out after the third, and it gets no more turns
            assert(orders > 0);
            assert(!lost(1) && turns[1] > 4 && turns[0] > 4);
            assert(lost(0) > 1 && lost(0) < 9);             // the first one stays, whatever it loses
            double all = 0;
            u64 pictures = 0;
            for (int i = 0; i < 3; i++) {
                const struct tr_way *const w = &tr_ways[i];
                all += (w->early.ns + w->late.ns) / 1e9;
                pictures += w->early.pictures + w->late.pictures;
                assert(w->early.ns <= (u64)turns[i] * 1016000000ull && w->early.ns >= ((u64)turns[i] - 1) * 900000000ull);      // of each turn the first second, but not where it was quiet
            }
            assert(all < 48.1 && all > 48 - 2.1 * (lost(0) + 3));               // the two seconds behind a loss do not count
            assert(pictures * .016 > all - .1 && pictures * .016 < all + .1);   // and neither do their pictures
            assert(strstr(said, "nooption") && strstr(said, "| out") && strstr(said, "the way was asis, its number 1") && strstr(said, "(hang), "));
            now += 3000000000ull;
            back(n - 5000, 1, 3, .1);
            assert(strstr(said, "too long ago"));
            hf_ohne_strahlen = 1;
            submission(++n, 16, 3);
            assert(!tr_n && strstr(said, "the trial ends here"));
            printf("ok: %d and %d turns, %d dropouts of the first way, the third way is out\n", turns[0], turns[1], lost(0));
            return 0;
        }
        if (count > 1 && !strcmp(word[1], "count")) {       // asis and calm, 30 seconds each, none is ever out: whose dropout is it, and is it one?
            submission(1, 0, 0);
            u64 n = until(1, 0, 5000000000ull);
            assert(hf_at_end == tr_brake && !strcmp(tr_ways[1].name, "calm"));
            back(n, 0, 0, .02);                             // an order like any other
            back(n, 0, 0, 0);                               // one whose times are not known
            back(n, 0, 0, .2);
            assert(!all_lost());
            // Reported ten seconds late and without an error, and those behind it with one, although they never stood: one dropout, without an error, of the way of the first
            submission(++n, 16, 3); submission(++n, 16, 3);
            n -= 2;
            now += 10000000000ull;
            back(n, 0, 0, 10.);
            back(n + 1, 1, 5, .01); back(n + 2, 1, 5, .001);
            assert(all_lost() == 1 && tr_ways[0].late.lost == 1 && tr_ways[0].late.quiet == 1 && tables() == 1);
            n += 2;
            // It is the turn of the other one by the time the error comes: the number of the submission says whose it was
            n = until(n, 0, 29950000000ull);
            const u64 asis = n;
            n = until(n, 1, 100000000ull);
            back(asis, 1, 3, .5);
            assert(lost(0) == 2 && !lost(1) && tr_ways[0].late.lost == 2);
            // The victim is told first, of the next way. Then the one that hung. It moves, and does not count twice
            n = until(n, 0, 29950000000ull);
            const u64 hung = n;
            for (int w = 0; !w;) { submission(++n, 16, 3); w = tr_at == 1; }
            back(n, 1, 5, .1);
            assert(lost(1) == 1 && tr_ways[1].early.lost == 1);
            back(hung, 1, 3, .6);
            assert(!lost(1) && lost(0) == 3 && strstr(said, "it was rather this one"));
            // An older one that only came back late does not take it from the one in which the GPU says it hung
            back(hung - 1, 0, 0, .6);
            assert(lost(0) == 3 && tr_ways[0].late.quiet == 1);
            n = until(n, 1, 200000000ull);
            back(n, 1, 3, .1);                              // in the first second
            assert(tr_ways[1].early.lost == 1 && !tr_ways[1].late.lost);
            // Where no rays are traced a late one says nothing, an error does
            for (int i = 0; i < 200; i++) submission(++n, 16, 0);
            back(n, 0, 0, 5.);
            const int so_far = all_lost();
            assert(so_far == 4);
            back(n, 1, 2, .1);
            assert(all_lost() == 5);
            // A table every minute
            const int before = tables();
            now += 3000000000ull;
            for (int i = 0; i < 40 * 625 / 10; i++) submission(++n, 16, 3);
            const int soon = tables();
            for (int i = 0; i < 60 * 63; i++) submission(++n, 16, 3);
            assert(soon <= before + 1 && tables() >= before + 1 && tables() <= before + 2 && strstr(said, "(every minute)"));
            // The emergency brake: the order that never came back counts, but not if it is the dropout that was just told
            n = until(n, 1, 2000000000ull);
            brake(n);
            assert(tr_ways[1].late.lost + tr_ways[1].early.lost + lost(0) == 6 && tr_last.submission == n);
            now += 6000000000ull;
            brake(n + 1);
            assert(all_lost() == 6 && strstr(said, "(the game is ended)"));
            title_ends();
            char *end = NULL;
            for (char *s = said; (s = strstr(s, "[winmac-trial] table ")); s++) if (strstr(s, "(the end)")) end = strstr(s, "(the end)") - 30 > said ? s : end;
            assert(end && strstr(said, "(the end)"));
            printf("ok: whose dropout it is. The last table:\n%s", strstr(strstr(said, "(the end)"), "\n") + 1);
            return 0;
        }
        if (count > 1 && !strcmp(word[1], "end")) {         // one way for the 31 seconds of its turn, then the title ends: the last table has them, the first second and the 30 behind it
            submission(1, 0, 0);
            const int way = tr_at;
            for (u64 n = 1; tr_at == way;) submission(++n, 16, 3);
            title_ends();
            const char *const table = strstr(said, "(the end)");
            char line[300];
            snprintf(line, sizeof line, "  %s: dropouts 0 (0 without an error) in 30.0 s and 1875 pictures; in the first second of its turns 0 (0) in 1.0 s and 63 pictures | ", tr_ways[way].name);
            if (!table || !strstr(table, ": 2 ways in turns of 31 s\n") || !strstr(table, line)) { printf("the last table is not of 31 s, or it does not have\n%s\n%s", line, table ? table : "there is none\n"); return 1; }
            printf("ok: the last table\n");
            return 0;
        }
        if (count > 1 && !strcmp(word[1], "ways")) {
            submission(1, 0, 0);
            assert(tr_n == 5 && tr_ways[0].bits == 0 && tr_ways[1].bits == (TR_OPTION | TR_START | 5) && tr_ways[2].bits == (TR_START | TR_NO_CHAIN | 7) && tr_ways[3].bits == (TR_START | 6) && tr_ways[4].bits == (TR_START | TR_ONE_QUEUE | 8));
            // what the encoder gets of each: "asis" is what the environment says, and no number loses anything on the way
            const unsigned starts[5] = { (unsigned)atoi(getenv("WINMAC_M4_RAY_START")), 5, 7, 6, 8 };
            u64 n = 1;
            for (int way = 0; way < 5; way++) { n = until(n, way, 0); assert((tr_begin(++n) & RS_BITS) == starts[way]); }
            printf("ok: %s\n", getenv("WINMAC_M4_TRIAL"));
            return 0;
        }
        if (count > 1 && !strcmp(word[1], "calm")) {        // calm is the sum of its words, turns are switched with the way, and only where it changes something
            submission(1, 0, 0);
            const unsigned calm = tr_ways[1].bits;
            assert(tr_n == 4 && calm == tr_ways[2].bits && calm == (TR_ONE_QUEUE | TR_CUT | TR_STRICT | TR_NO_CHAIN | TR_NO_BATCH | TR_NO_LAZY | TR_REBUILD));
            const int usual = getenv("WINMAC_M4_TURNS") ? atoi(getenv("WINMAC_M4_TURNS")) : 0;
            u64 n = until(1, 0, 0);
            assert(turns_set == (turns_n ? usual : -1));
            n = until(n, 3, 0);
            assert(usual ? turns_set == 0 && turns_n : !turns_n);
            n = until(n, 0, 0);
            assert(usual ? turns_set == usual : !turns_n);      // 2 stays 2
            printf("ok: calm, and orders take turns %s\n", usual ? "but in noturns" : "never");
            return 0;
        }
        if (count > 2 && !strcmp(word[1], "ahead")) {       // the bridge gets the word with each of these ways and no other, and the log says if it can do nothing
            submission(1, 0, 0);
            assert(tr_n == 4 && tr_ways[1].bits == TR_AHEAD && tr_ways[2].bits == (TR_AHEAD | TR_NO_TURNS) && tr_ways[3].bits == (TR_AHEAD | TR_START | 8));
            u64 n = 1;
            for (int way = 0; way < 4; way++) { n = until(n, way, 0); assert(!(tr_begin(++n) & TR_AHEAD) == !way); }
            assert(!strstr(said, "\"ahead\" needs WINMAC_M4_HANDOFF_GATE=2") == (atoi(word[2]) == 2) && !strstr(said, "\"turns\" needs"));
            printf("ok: ahead, WINMAC_M4_HANDOFF_GATE=%s\n", word[2]);
            return 0;
        }
        if (count > 1 && !strcmp(word[1], "later")) {       // the first lost order brings WINMAC_M4_RAY_START_AFTER_ERROR, and that stays
            const char *const first = getenv("WINMAC_M4_RAY_START"), *const second = getenv("WINMAC_M4_RAY_START_AFTER_ERROR");
            const unsigned is = first ? (unsigned)atoi(first) : 0, then = is && second && atoi(second) > 0 && atoi(second) <= 8 && !getenv("WINMAC_M4_TRIAL") ? (unsigned)atoi(second) : is;
            u64 n = 0;
            for (int i = 0; i < 9; i++) assert((tr_begin(++n) & RS_BITS) == is && (unsigned)rs_now() == is);
            said[0] = 0;
            for (int i = 0; i < 3; i++) {
                rs_lost(7);
                assert((tr_begin(++n) & RS_BITS) == then && (unsigned)rs_now() == then);
            }
            char want[80];
            snprintf(want, sizeof want, "submission 7 was lost: from here on programs that trace rays start as with W");
            const char *const line = strstr(said, want);
            assert(!line == (is == then) && !(line && strstr(line + 1, want)));             // said once, and only where something changes
            snprintf(want, sizeof want, "WINMAC_M4_RAY_START=%u, no longer as with %u,", then, is);
            assert(!line || strstr(line, want));
            printf("ok: programs that trace rays start as with %u, and as with %u behind a lost order\n", is, then);
            return 0;
        }
        if (count > 2 && !strcmp(word[1], "asks")) {        // an order with rays is known as one if anybody asks, and then no other one is. Nothing else changes
            asked = atoi(word[2]);
            IS("R", 0, 1, "NFORE"); IS("D|R", 0, 1, "NFODORE"); IS("DPr", 0, 0, "NFDENFRE"); IS("D|D", 0, 1, "NFODODE");
            run("R", 0, 1);
            assert(!thrown_away(0) && !hg_rays);            // else the next order would wait for its turn, though it traces none
            thrown_away(1);
            return 0;
        }
        if (count > 1) {                                    // a list nobody can read
            submission(1, 0, 0);
            assert(!tr_n && strstr(said, "cannot be read"));
            printf("ok: %s\n", getenv("WINMAC_M4_TRIAL"));
            return 0;
        }
        // as it was
        IS("R", 0, 1, "NFORE"); IS("RR", 0, 1, "NFORRE"); IS("D|R", 0, 1, "NFODORE"); IS("R", 0, 0, "NFRE");
        // 1 the small program and an ordinary barrier, once for a row
        IS("R", 1, 1, "NFOSBRE"); IS("RrR", 1, 1, "NFOSBRRRE"); IS("D|R", 1, 1, "NFODOSBRE"); IS("DR", 1, 1, "NFODBRE"); IS("DD|DRR|R", 1, 1, "NFODDODBRROSBRE"); IS("RPR", 1, 1, "NFOSBRENFOSBRE");
        // 2 the option on both sides of it, 3 a new encoder, 4 the longer one, also where another program is on its way
        IS("Rr", 2, 1, "NFOSORRE"); IS("D|Rr", 3, 1, "NFODOSENFBRRE"); IS("DR", 3, 1, "NFODENFBRE"); IS("R", 4, 1, "NFOsBRE"); IS("DR", 4, 1, "NFODsBRE");
        // 5 as 1, and never the first of its encoder, whatever its barrier has
        IS("R", 5, 1, "NFOSBRE"); IS("Rr|R", 5, 1, "NFOSBRROSBRE"); IS("DR|R", 5, 1, "NFODBROSBRE"); IS("R|R", 5, 0, "NFSBRBRE"); IS("DR|RPR", 5, 0, "NFDRBRENFSBRE"); IS("D|DPD", 5, 0, "NFDBDENFDE");
        // 6 as 5, and an encoder that began with something else is parted once, ahead of the first program that traces rays. One that began with such a program stays whole
        IS("R", 6, 1, "NFOSBRE"); IS("DR", 6, 1, "NFODENFOSBRE"); IS("D|r", 6, 1, "NFODOENFOSBRE"); IS("DDRDR|D", 6, 1, "NFODDENFOSBRDRODE"); IS("RDR", 6, 1, "NFOSBRDRE"); IS("D|DPD", 6, 1, "NFODODENFODE");
        IS("DR", 6, 0, "NFDENFSBRE"); IS("DR|RPDR", 6, 0, "NFDENFSBRBRENFDENFSBRE"); IS("RD|RPD", 6, 0, "NFSBRDBRENFDE");
        // 7 as 6 where few calls behind the program are told by memory or where another one traces rays in the same pass, else as 5
        IS("R", 7, 1, "NFOSBRE"); IS("D|R|TT", 7, 1, "NFODOENFBSBRODDE"); IS("D|R|15T", 7, 0, "NFDBENFBSBRBDDDDDDDDDDDDDDDE"); IS("D|R|16T", 7, 0, "NFDBRBDDDDDDDDDDDDDDDDE"); IS("DR|20TrD", 7, 0, "NFDENFBSBRBDDDDDDDDDDDDDDDDDDDDRDE");
        IS("D|R|20T|RT", 7, 1, "NFODOSBRODDDDDDDDDDDDDDDDDDDDOSBRDE"); IS("DR20TPr", 7, 0, "NFDRDDDDDDDDDDDDDDDDDDDDENFSBRE"); IS("DR20TPDR", 7, 0, "NFDRDDDDDDDDDDDDDDDDDDDDENFDENFBSBRE");
        // 8 as 6, and what is right ahead of a pass with rays takes its time: what 6 parts off, or a pass of its own behind one that draws or computes something else. Behind other rays there is nothing to do
        IS("DR", 8, 1, "NFODLENFOSBRE"); IS("D|r", 8, 1, "NFODOLENFOSBRE"); IS("DDRDR|D", 8, 1, "NFODDLENFOSBRDRODE"); IS("D|DPD", 8, 1, "NFODODENFODE"); IS("DR", 8, 0, "NFDLENFSBRE");
        IS("R", 8, 1, "NFOLENFOSBRE"); IS("RDR", 8, 1, "NFOLENFOSBRDRE"); IS("RPR", 8, 1, "NFOLENFOSBRENFOLENFOSBRE"); IS("DXR", 8, 0, "NFDENFLENFSBRE");
        IS("RXR", 8, 1, "NFOLENFOSBRENFOSBRE"); IS("RDXRXDR", 8, 0, "NFLENFSBRDENFSBRENFDLENFSBRE"); IS("RXDXR", 8, 0, "NFLENFSBRENFDENFLENFSBRE");
        longs = 0;
        run("DRPR|D", 8, 1);
        assert(longs == 2);
        // It goes on from one order to the next: this one begins right behind the rays that ended the one before
        run("DR", 8, 0); goes_on = 1; IS("R|DPR", 8, 0, "NFSBRBDENFLENFSBRE"); IS("R", 8, 0, "NFSBRE"); run("RD", 8, 0); run("P", 8, 0); IS("R", 8, 0, "NFLENFSBRE"); goes_on = 0;
        // The small programs did not build: parted as with 6, and nothing else
        no_step = 1; IS("R", 8, 1, "NFORE"); IS("DR", 8, 1, "NFODENFORE"); IS("DR|RPDR", 8, 0, "NFDENFRBRENFDENFRE"); no_step = 0;
        // A command that is said to go on behind the last word is not looked at: nobody knows what lies there
        u64 cut_off[17 * 17] = { 0 }, stays = 0;
        for (int i = 0; i < 17; i++) { cut_off[17 * i] = 17 << 16 | K_INDIRECT; cut_off[17 * i + 1] = 2; cut_off[17 * i + 9] = program[i < 16 ? 0 : 2]; }
        assert(!rs_front(cut_off, 0, 17 * 16 + 9, program[1], &stays) && stays == 17 * 16 && rs_front(cut_off, 0, 17 * 17, program[1], &(u64){ 0 }));
        // nothing has the option: nothing to do
        for (unsigned way = 0; way < 5; way++) { IS("D|RrPR|D", way, 0, "NFDBRRENFRBDE"); IS("D|DPD", way, 1, "NFODODENFODE"); }
        int behind = 0, shorter = 0;
        for (int round = 0; round < 40000; round++) {
            char s[40], was[4096];
            const int n = 1 + (int)any(sizeof s - 2);
            for (int i = 0; i < n; i++) s[i] = "DDRr||PX"[any(8)];
            s[n] = 0;
            run(s, 0, 1);
            behind += right_behind();
            strcpy(was, book);
            for (unsigned way = 5; way < 9; way++) { run(s, way, 0); for (const char *c = book; *c; c++) if (*c == 'N') { c += strspn(c, "NFB"); assert(*c != 'R'); } if (way == 8) assert(never_short()); }
            for (unsigned way = 1; way < 9; way++) {
                run(s, way, 1);
                if (way == 8) assert(never_short());
                else if (way < 8) shorter += !never_short();
                if (way == 6 || way == 8) for (const char *c = book; (c = strchr(c, 'N')); c++) { const char *const first = strpbrk(c, "DRE"), *const ray = strpbrk(c, "RE"); assert(*ray == 'E' || first == ray); }
                if (way != 2) assert(!right_behind());
                // everything that was there is still there, in the same order: only the small program, barriers and starts of encoders have come in between
                const char *c = book;
                for (const char *w = was; *w; w++) { while (*c && *c != *w) { assert(strchr("SsLBOENF", *c)); c++; } assert(*c == *w); c++; }
            }
        }
        assert(behind > 1000 && shorter > 100000);
        // 7 is 5 or 6 in every pass, and nothing else: the one that a pass gets is what the commands of it say. Only the barrier at the start of the new encoder never has the option: whatever of 5's needs it is ahead
        int parted = 0, whole = 0;
        for (int round = 0; round < 40000; round++) {
            char s[200] = "", want[4096] = "";
            const int passes = 1 + (int)any(4), option = (int)any(2);
            for (int p = 0; p < passes; p++) {
                char one[40] = "";
                int n = 0, told = 0;
                if (any(3)) n = snprintf(one, sizeof one, "%s", any(2) ? "D" : "D|");
                const int late = n;
                one[n++] = 'R';
                for (int k = 0; k < 6; k++) switch (any(6)) {
                    case 0: one[n++] = '|'; break;
                    case 1: one[n++] = 'D'; break;
                    case 2: one[n++] = 'R'; break;
                    case 3: if (!any(4)) one[n++] = 'r'; break;
                    default: { const int more = 1 + (int)any(12); told += more; n += snprintf(one + n, sizeof one - (size_t)n, "%dT", more); }
                }
                one[n] = 0;
                const int parts = late && (strchr(one, 'r') || told < 16);
                parted += parts; whole += late && !parts;
                run(one, parts ? 6 : 5, option);
                char *const second = parts ? strstr(book, "ENF") : NULL;
                assert(!second == !parts);
                if (parts) { strncat(want, book, (size_t)(second - book)); strcat(want, "ENFB"); strcat(want, second + 3 + (second[3] == 'O')); }
                else strcat(want, book);
                if (p) strcat(s, "P");
                strcat(s, one);
            }
            run(s, 7, option);
            if (strcmp(book, want)) { printf("%s with 7 is %s, not %s\n", s, book, want); return 1; }
        }
        assert(parted > 10000 && whole > 10000);
        printf("ok: %d passes are parted ahead of their rays with 7, as with 6, and %d stay whole, as with 5\n", parted, whole);
        printf("ok: in %d of 40000 made-up streams rays began right behind the option, with 1, 3, 4, 5, 6, 7 and 8 in none. With 8 what ran right ahead of a pass with rays was never short\n", behind);
    }
    return 0;
}
OBJC
} > "$tmp/check.m"
xcrun clang -fobjc-arc -Wall -Wextra -Wno-unused-function -Wno-unused-parameter -Wno-unused-variable -Wno-objc-method-access -mmacosx-version-min=26.0 -O1 -framework Foundation -framework Metal "$tmp/check.m" -o "$tmp/check"
unset WINMAC_M4_RAY_START WINMAC_M4_RAY_START_AFTER_ERROR WINMAC_M4_TRIAL WINMAC_M4_TRIAL_OUT WINMAC_M4_TURNS
WINMAC_M4_RAY_START=1 "$tmp/check"
"$tmp/check" asks 0
WINMAC_M4_TURNS=1 "$tmp/check" asks 0
WINMAC_M4_TURNS=2 "$tmp/check" asks 1
for start in 5 6 7 8; do WINMAC_M4_RAY_START=$start "$tmp/check" asks 1; done
WINMAC_M4_TRIAL=30:asis,calm "$tmp/check" asks 1
# What an M3 or M4 has, then the same without one of the two, with a number there is not, twice the same one, and in a trial
WINMAC_M4_RAY_START=6 WINMAC_M4_RAY_START_AFTER_ERROR=8 "$tmp/check" later
WINMAC_M4_RAY_START=6 "$tmp/check" later
WINMAC_M4_RAY_START_AFTER_ERROR=8 "$tmp/check" later
for no in 0 9 -1; do WINMAC_M4_RAY_START=5 WINMAC_M4_RAY_START_AFTER_ERROR=$no "$tmp/check" later; done
WINMAC_M4_RAY_START=8 WINMAC_M4_RAY_START_AFTER_ERROR=8 "$tmp/check" later
WINMAC_M4_RAY_START=6 WINMAC_M4_RAY_START_AFTER_ERROR=8 WINMAC_M4_TRIAL=30:asis "$tmp/check" later
grep -q '^ *if (hf_weiter()) { mk_lost(teil_von); rs_lost(teil_von); }$' "$bridge" || { echo "nobody tells ray-start.h of a lost order"; exit 1; }
# The bridge starts a program of the title's at two places, one with a size of its own (o[0]) and one that reads it from memory (o[8]). M4_RAY_START is right ahead of both.
for at in 0 8; do
    sed -n "/^ *M4_RAY_START(o\[$at\]);\$/{n;p;}" "$bridge" | grep -q "^ *if (cur_cpipe != o\[$at\]) { \[ce4 setComputePipelineState:OBJ(o\[$at\])\]" || { echo "a program that traces rays is not known as one where o[$at] starts"; exit 1; }
done
# And at both the encoder is parted ahead of it with 6, before any barrier: with time marks as a pass of its own, else as ahead of the counts that memory tells
for at in 0 8; do
    [ "$(grep -c "^ *if (RS_PARTS(o\[$at\]) || want_split) RS_ANEW();\$" "$bridge")" = 1 ] && [ "$(grep -A2 "^ *if (RS_PARTS(o\[$at\]) || want_split) RS_ANEW();\$" "$bridge" | grep -cE "^ *(else M4_COMPUTE;|if \(RS_PARTS\(o\[$at\]\)\) RS_ANEW\(\);)")" = 2 ] \
        && sed -n '/^ *} else {$/{n;/^ *M4_COMPUTE;$/{n;p;};}' "$bridge" | grep -q "^ *if (RS_PARTS(o\[$at\])) M4_IND_SPLIT();\$" \
        || { echo "WINMAC_M4_RAY_START=6 does not part the encoder where o[$at] starts"; exit 1; }
done
[ "$(grep -c 'ce4 setComputePipelineState:OBJ(o\[' "$bridge")" = 2 ] || { echo "the title's programs start at another place too: does it have M4_RAY_START?"; exit 1; }
WINMAC_M4_TRIAL=2:asis,start1,nooption "$tmp/check" trial
for start in 0 5 6 8; do WINMAC_M4_RAY_START=$start WINMAC_M4_TRIAL=2:asis,option+start5,start7+nochain,start6,start8+onequeue "$tmp/check" ways; done
WINMAC_M4_TRIAL=30:asis,calm WINMAC_M4_TRIAL_OUT=0 "$tmp/check" count
WINMAC_M4_TRIAL=31:asis,calm "$tmp/check" end
sum=onequeue+cut+strict+nochain+nobatch+nolazy+rebuild
WINMAC_M4_TRIAL=2:asis,calm,$sum,noturns "$tmp/check" calm
for gate in 1 2; do WINMAC_M4_HANDOFF_GATE=$gate WINMAC_M4_TRIAL=2:asis,ahead,ahead+noturns,ahead+start8 "$tmp/check" ahead $gate; done
for turns in 1 2; do WINMAC_M4_TURNS=$turns WINMAC_M4_TRIAL=2:asis,calm,$sum,noturns "$tmp/check" calm; done
first="$(for i in 1 2 3 4 5 6 7 8 9 10 11 12; do WINMAC_M4_TRIAL=30:asis,calm "$tmp/check" begin $i; done | sort -u | tr '\n' ' ')"
[ "$first" = "asis calm " ] || { echo "the first round always begins with $first"; exit 1; }
for bad in 5 0:asis 5:asis,nonsense 5:start9 x:asis 5:asis,turns+noturns; do WINMAC_M4_TRIAL=$bad "$tmp/check" bad; done

# The ways that change where structures are built: the bridge's own text once more, from the levers to the queues, with encoders, fences, events and queues that only write down what they are told. From that
# follows what the GPU must have ended before each encoder begins, and that is compared. It also follows what has ended when the processor goes on that has waited for the GPU (WINMAC_DRAIN_BEFORE).
{
    cat <<'OBJC'
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <assert.h>
#include <os/lock.h>
#include <stdatomic.h>
typedef unsigned long long u64;
#undef API_AVAILABLE
#define API_AVAILABLE(...)
static int nq_schalter(void) { return 1; }
static int nb_schalter(void) { return 1; }
static int nb_tops_an(void) { return 1; }
static int m4_rt_batch_mega_on(void) { return 1; }
static int m4_rt_batch_v2_on(void) { return 1; }
static int m4_lazy_barrier_on(void) { return 1; }
static u64 last_serial;
static uint32_t dice = 7;
static uint32_t any(uint32_t below) { dice = dice * 1664525 + 1013904223; return (dice >> 8) % below; }

// ---- what is written down ----
enum { MOST = 640, SET = MOST / 64 };
typedef struct { u64 w[SET]; } set;                 // of encoders
static void put(set *s, int i) { s->w[i / 64] |= 1ull << i % 64; }
static int has(const set *s, int i) { return s->w[i / 64] >> i % 64 & 1; }
static void join(set *s, const set *t) { for (int i = 0; i < SET; i++) s->w[i] |= t->w[i]; }
@interface Fence : NSObject { @public set done[2]; } @end                      // by queue: a fence holds only within one
@implementation Fence @end
@interface Event : NSObject { @public set done[256]; int given[256]; u64 most; } @property u64 signaledValue; @end
@implementation Event @end
@interface Queue : NSObject { @public set got, before; int number; } @end      // all it got so far with what came before that; what an order it gets now has to wait for
@implementation Queue @end
@interface Encoder : NSObject { @public int number; NSMutableArray<Fence *> *waits, *tells; } @end
static int encoders;
@implementation Encoder
- (instancetype)init { if ((self = [super init])) { waits = [NSMutableArray new]; tells = [NSMutableArray new]; number = encoders++; assert(number < MOST); } return self; }
- (void)waitForFence:(Fence *)f beforeEncoderStages:(MTLStages)b { assert(f && b); [waits addObject:f]; }
- (void)updateFence:(Fence *)f afterEncoderStages:(MTLStages)a { assert(f && a); [tells addObject:f]; }
- (void)barrierAfterEncoderStages:(MTLStages)a beforeEncoderStages:(MTLStages)b visibilityOptions:(MTL4VisibilityOptions)v { (void)a; (void)b; (void)v; }
- (void)barrierAfterQueueStages:(MTLStages)a beforeStages:(MTLStages)b visibilityOptions:(MTL4VisibilityOptions)v { (void)a; (void)b; (void)v; assert(0); }
- (void)setArgumentTable:(id)t { (void)t; }
- (void)endEncoding { }
@end
@interface Order : NSObject { @public NSMutableArray<Encoder *> *all; int ended; } @end
@implementation Order
- (instancetype)init { if ((self = [super init])) all = [NSMutableArray new]; return self; }
- (Encoder *)computeCommandEncoder { assert(!ended); Encoder *const e = [Encoder new]; [all addObject:e]; return e; }
- (void)endCommandBuffer { ended = 1; }
- (void)beginCommandBufferWithAllocator:(id)a { (void)a; }
@end
static set before[MOST];                            // of an encoder: all that has ended when it begins
static int order_of[MOST], queue_of[MOST], orders;
static Queue *m4_queue, *second;
static Event *m4_handoff_event;
static u64 m4_handoff_val;
static int m4_need_wait_m3;
static uint8_t nh_mine_nach[256];
static struct { u64 nr; } hf_tab[1];                 // the table for the log, for nq_liste(): no block of this test has a place there
static void hg_wait(Queue *q, Event *e, u64 v) { assert(v && v < 256 && e->given[v]); join(&q->before, &e->done[v]); }       // told already, or it would never come
static void hg_tell(Queue *q, Event *e, u64 v)
{
    assert(v == e->most + 1 && v < 256);
    e->most = v; e->given[v] = 1;
    e->done[v] = q->got;
    join(&e->done[v], &q->before);
}
OBJC
    sed -n '/^\/\/ ---- begin schlange_kopf.inc.m/,/^\/\/ ---- end schlange_kopf.inc.m/p' "$bridge" | sed '/^static int nq_schalter(void)$/,/^}$/d; s/id<MTL4CommandQueue> nq_queue/Queue *nq_queue/; s/id<MTLFence>/Fence */; s/id<MTLSharedEvent> nq_vor, nq_nach/Event *nq_vor, *nq_nach/'
    cat <<'OBJC'
static void m4_note_completed_serial(u64 serial) { (void)serial; }
static void nx_block(int place, u64 value, id order, id scratch, int marks) { (void)place; (void)value; (void)order; (void)scratch; (void)marks; }       // ray-queue.h: new-queue.sh
static int nx_place(u64 submission, u64 value) { return nq_platz(submission, value); }
static Fence *m4_fence, *m4_fence_comp, *m4_fence_r[2], *m4_fence_as;
static set over;                                    // what the processor has waited for (WINMAC_DRAIN_BEFORE), and how often it did
static int drains;
static int hg_drained(Event *e, u64 v, u64 limit) { assert(v && v < 256 && e->given[v] && limit >= 1000000000ull); join(&over, &e->done[v]); drains++; return 1; }
static void dc_waited(u64 took) { (void)took; }        // drain-cost.h
static void gk_waited(u64 next, int through, int order) { (void)next; (void)through; (void)order; }    // group-check.h
static int behind_a_wait;                           // of the bridge: a number is read there
static void gk_will_be(u64 next, Event *e, u64 v, int order) { (void)next; (void)order; assert(e->given[v]); behind_a_wait++; }
static void m4_commit_cb(id al, Order *o, u64 serial, int is_final, int fsr4, id scratch, id tlab, id rt, int unres, NSMutableArray *keep, int prof, int bb)
{
    (void)al; (void)serial; (void)is_final; (void)fsr4; (void)scratch; (void)tlab; (void)rt; (void)unres; (void)keep; (void)prof; (void)bb;
    Queue *const q = nq_block_jetzt ? second : m4_queue;
    nq_block_jetzt = 0;
    assert(o->ended == 1);
    o->ended = 2;
    set at_start = q->before;
    join(&at_start, &over);                         // the processor has waited for that before it hands this over
    for (Encoder *e in o->all) {
        const int n = e->number;
        before[n] = at_start; order_of[n] = orders; queue_of[n] = q->number;
        for (Fence *f in e->waits) { assert((f == nq_fence) == (q == second)); join(&before[n], &f->done[q->number]); }        // each queue has fences of its own
        set with = before[n];
        put(&with, n);
        for (Fence *f in e->tells) { assert((f == nq_fence) == (q == second)); join(&f->done[q->number], &with); }
        join(&q->got, &with);
    }
    orders++;
}
OBJC
    sed -n '/^\/\/ ---- begin schlange.inc.m/,/^\/\/ ---- end schlange.inc.m/p' "$bridge" | sed 's/id<MTL4CommandAllocator>/id/; s/id<MTL4CommandBuffer>/Order */; s/id<MTLBuffer>/id/g'
    sed -n '/^enum { RS_BITS = /,/ TR_WAYS = /p' "$root/tools/metal/bridge/ray-start.h"
    cat <<'OBJC'
static int gate;                                    // WINMAC_M4_HANDOFF_GATE
static int hg_mode(void) { return gate; }
enum { NB_BAU = 1, NB_LAUF = 2, NB_AUS = 4, NB_MUSS = 8, M4_WAVE_NONE = 0 };
static struct { int offen, voll, n; u64 z_abs, z_frei, z_warte[5], z_teil; } nb;
struct nb_lauf { int an, eigen, tops, grund; };
static struct { u64 z_wer[64]; } kt_d;
static void kt_weg(void) { }
static unsigned nb_phase = 7;
static _Atomic int nb_zeichen, enc_compute;
static uint32_t m4_cb_bb_ring;
static u64 m4_pres_val, m4_pres_done_val, m4_q4_pres_waited;
struct bb { u64 pres_val, pres_done_val, q4_pres_waited, words; int is_split, n_render, n_comp_enc; };
static struct bb m4_cb_bb[64];
static MTLStages m4_queue_dirty;
#define gc_close(place) (void)(place)
#define sb_close(place) (void)(place)
#define op_close(place) (void)(place)
#define fm_close(place) (void)(place)
enum { OP_COMPUTE, PL_ALL = 1, PL_VERTICES = 4, PL_BLOCK = 8, PL_PARTED = 16, PL_SECOND = 32 };       // what the log says about a pass (order-programs.h) is not looked at here
static struct { int waits; } pl_none;
#define m4_bb_counts(b, kind) 0
#define pl_begin(kind, so_far) (&pl_none)
#define FM(way, ...) do { } while (0)                // nor are the few time marks (few-marks.h)
#define GL_CLOSE(place) (void)(place)
#define m4_prof_acquire() -1
#define M4_PROF_OFF -1
#define m4_compute_stages(some) (some)
#define M4_TBDR_RESET() do { } while (0)
#define M4_RESET_COMPUTE_CACHE() do { } while (0)
#define m4_acquire_pair(al, cb) do { *(al) = nil; *(cb) = [Order new]; } while (0)
#define RS_FRESH() do { } while (0)
#define VA_GEWARTET() do { } while (0)
#define VA_BLOCK() do { } while (0)
#define VA_ANFANG() do { } while (0)
#define VA_ZAEHLE(place, vis) do { } while (0)
#define M4_END_RENDER do { } while (0)
static _Atomic u64 m4_lazy_bar_elided_n, m4_cb_split_sync_n, m4_cb_split_cut_n, m4_cb_split_cut_ev_n;
#define m4_cb_split_diag_on() 0
#define hg_waited(event, value, limit) assert(0)    // there are no presents here
static int cut_event;                               // WINMAC_M4_K_DRAIN_EVENT
#define m4_k_drain_event_on() cut_event
static id device;
static Event *m4_drain_event, *m4_cut_event, *m4_pres_done_event;
static int m4_cut_there(void) { return m4_cut_event != nil; }
OBJC
    sed -n '/^static int gk_ahead(/p' "$root/tools/metal/bridge/group-check.h"
    cat <<'OBJC'
static u64 m4_drain_val, m4_cut_val, m4_pres_inflight_ov, m4_pres_inflight_ov_parent;
static u64 now_ns(void) { return 0; }
OBJC
    cat "$root/tools/metal/bridge/old-gaps.h"
    grep '^    K_DRAIN = ' "$bridge" | sed 's/^ *\(K_DRAIN = [0-9]*\).*/enum { \1 };/'
    # The macros without what is only for time marks
    sed -n '/^#define M4_END_COMPUTE do {/,/^        } while (0)$/p; /^#define M4_COMPUTE do {/,/^        } while (0)$/p; /^#define NQ_ENDE(/,/^        } while (0)$/p; /^#define NQ_TEILEN(/,/^        } while (0)$/p; /^#define NQ_BEGINN(/,/^        } while (0)$/p' "$bridge" |
        sed '/if (prof_slot >= 0.*{ \\$/,/^                } \\$/d; /^            prof_c_/d; s/^\(.*\)uint8_t _nb_a.*$/            (void)0; \\/; /prof_c_orig_pipe = _nb_o/d; s/^                u64 _nb_o.*$/                (void)0; \\/'
    cat <<'OBJC'
// A stream: B a build, C a copy of positions for one, D a program that traces no rays, R one that does, P a pass that draws, ";" the end of a submission. W: here the processor waits until all of it is done
// (WINMAC_DRAIN_BEFORE), or with "ahead" the bridge, w: here the order is only cut (":cut", with WINMAC_M4_K_DRAIN_EVENT in every other stream, and then the bridge waits if it holds orders back). ways: of each submission. free: the chain lets copies go without a wait (kt_frei),
// and here none of them ever needs one.
static int op_encoder[MOST], op_submission[MOST], ops;
static char op_kind[MOST];
static void run(const char *s, const unsigned *ways)
{
    const char *const all = s;
    encoders = orders = ops = 0;
    memset(before, 0, sizeof before);
    memset(&nb, 0, sizeof nb);
    m4_queue = [Queue new]; second = [Queue new]; second->number = 1;
    nq_queue = second; nq_da = 1; nq_offen = nq_block_jetzt = nq_hier = 0; nq_vor_n = nq_nach_n = 0; memset(nq_b, 0, sizeof nq_b);
    nq_vor = [Event new]; nq_nach = [Event new]; nq_fence = [Fence new];
    m4_fence = [Fence new]; m4_fence_comp = [Fence new]; m4_fence_r[0] = [Fence new]; m4_fence_r[1] = [Fence new]; m4_fence_as = [Fence new];
    m4_drain_event = [Event new]; m4_cut_event = [Event new];
    m4_drain_val = m4_cut_val = last_serial = 0;
    memset(&over, 0, sizeof over);
    for (int submission = 0; *s; submission++) {
        const unsigned rs_bits = ways[submission];
        const int use_qbar = 0, tbdr_ov = 0, m4_alias = 3, clear_compute = 0;
        const MTLStages M4_COMP_STAGES = MTLStageDispatch | MTLStageBlit | MTLStageAccelerationStructure;
        const MTL4VisibilityOptions M4_VIS = MTL4VisibilityOptionDevice;
        Order *m4_cb = [Order new];
        id m4_al = nil, scratch = nil, tlab = nil, rt_scratch = nil, m4_arg_c = nil;
        NSMutableArray *cb_retain = nil;
        NSUInteger cb_own = 0;
        Encoder *ce4 = nil;
        struct { u64 words; } args = { 0 }, *a = &args;
        struct bb bb = { 0 };
        MTLStages m4_c_dirty = 0, m4_c_used = 0, va_ohne = 0;
        int prof_slot = -1, prof_mode = 0, cb_had_fsr4 = 0, ok = 1, m4_r_comp_synced = 0, so_offen = 0, so_fi = 0, m4_c_bar_pending = 0, m4_ind_bar = 0;
        int va_c = 0, va_r = 0, va_nb = 0, va_vor = 0, m4_as_seen_n = 0, m4_as_read_n = 0, m4_rt_sz_n = 0, m4_as_blas_dirty = 0, m4_as_tlas_dirty = 0, m4_as_tlas_src_n = 0, m4_bw_n = 0, m4_br_n = 0;
        u64 m4_bw_bloom = 0, m4_br_bloom = 0, so_bis = 0, kind = 0, at = 0;
        int m4_rtp_wn = 0, m4_rtp_rn = 0, m4_uav_wn = 0, cur_uav_clr_mode = 0, m4_c_wave_kind = 0;
OBJC
    sed -n '/^        const int rt_alone = /p; /^        const int rt_mega = /p; /^        const int rt_batch_v2 = /p; /^        const int lazy_bar = /p; /^        const unsigned nb_ph = /,/^        if (!nq_an) nq_haupt_wartet();/p' "$bridge" |
        sed '/tr_rebuild = /d; /const u64 \*nb_g = /d; s/, nb_oben = 0//'
    cat <<'OBJC'
        assert(rt_mega == !(rs_bits & TR_NO_BATCH) && rt_batch_v2 == rt_mega && rt_alone == !rt_mega && lazy_bar == !(rs_bits & TR_NO_LAZY));
        assert(nb_l.an == (rs_bits & TR_STRICT ? 2 : 1) && nb_l.tops == (lazy_bar && !(rs_bits & TR_NO_CHAIN)) && nb_l.eigen == !(rs_bits & TR_ONE_ENCODER));
        assert(nq_an == (nb_l.eigen && (!(rs_bits & TR_ONE_QUEUE) || rs_bits & TR_CUT)));
        const int chain = nb_l.eigen && nb_l.an == 1 && !(rs_bits & TR_NO_CHAIN);
        for (; *s && *s != ';'; s++) {
            const char c = *s;
            if (c == 'W' || c == 'w') {
                const u64 len = 2, o[1] = { c == 'W' };
                const int before_it = drains, read_before = behind_a_wait, ahead = gate == 2 && (c == 'W' ? (rs_bits & TR_AHEAD) != 0 : cut_event);
                switch (K_DRAIN) {
OBJC
    sed -n '/^            case K_DRAIN: {$/,/^            case K_RT_SIZE: {$/p' "$tmp/submit.text" | sed '$d'
    cat <<'OBJC'
                }
                assert(ok && drains == before_it + (c == 'W' && !ahead) && behind_a_wait == read_before + ahead);
                for (int i = 0; i < ops; i++) {
                    if (ahead && !has(&m4_queue->before, op_encoder[i])) { printf("%s: what is held back in the bridge goes on ahead of %d (%c)\n", all, i, op_kind[i]); exit(1); }        // of both queues
                    if (c == 'W' && !ahead && !has(&over, op_encoder[i])) { printf("%s: the processor goes on ahead of %d (%c)\n", all, i, op_kind[i]); exit(1); }
                    if (c == 'w' && cut_event) assert(queue_of[op_encoder[i]] || has(&m4_queue->before, op_encoder[i]));      // the main queue waits for itself there
                }
                continue;
            }
            if (c == 'P') {                         // K_PASS: what the bridge does there with all stages, but for its programs
                M4_END_COMPUTE;
                Encoder *const e = [Encoder new];
                [m4_cb->all addObject:e];
                [e waitForFence:m4_fence beforeEncoderStages:MTLStageVertex];
                if (nb.offen && !nb_l.eigen) [e waitForFence:m4_fence_as beforeEncoderStages:MTLStageVertex];
                [e updateFence:m4_fence afterEncoderStages:MTLStageFragment];
                bb.n_render++;
                op_encoder[ops] = e->number;
            } else {                                // what nb_befehl() says to it
                const int nb_r = c == 'B' ? NB_BAU | NB_MUSS : c == 'R' ? NB_MUSS : c == 'C' ? (chain ? 0 : NB_MUSS) : 0;
                (void)kind;
OBJC
    sed -n '/^                    nb_ziel = nb_l.eigen && (nb_r & NB_BAU);/,/^                    if (!nb_muss && nb_l.an == 2)/p' "$bridge"
    cat <<'OBJC'
                M4_COMPUTE;
                m4_c_dirty |= MTLStageDispatch; m4_c_used |= MTLStageDispatch;
                op_encoder[ops] = ce4->number;
            }
            op_kind[ops] = c; op_submission[ops++] = submission;
            assert(ops < MOST);
        }
        M4_END_COMPUTE;
        [m4_cb endCommandBuffer];
        // The last order of a submission: when it has ended, the memory of all of it is given back. Blocks on the second queue have a book of their own for that (nq_melde).
        const set at_start = m4_queue->before;
        for (int i = 0; i < ops; i++) if (op_submission[i] == submission && op_kind[i] == 'B' && order_of[op_encoder[i]] < orders && nq_hier && nq_an) assert(has(&at_start, op_encoder[i]));
        m4_commit_cb(m4_al, m4_cb, ++last_serial, 1, 0, nil, nil, nil, 0, nil, -1, 0);
        if (*s) s++;
        (void)m4_r_comp_synced; (void)va_r; (void)va_c; (void)va_ohne; (void)va_vor; (void)m4_c_dirty; (void)m4_as_seen_n; (void)m4_as_read_n; (void)m4_rt_sz_n; (void)m4_as_blas_dirty; (void)m4_as_tlas_dirty;
        (void)m4_as_tlas_src_n; (void)m4_bw_n; (void)m4_br_n; (void)m4_bw_bloom; (void)m4_br_bloom; (void)m4_rtp_wn; (void)m4_rtp_rn; (void)m4_uav_wn; (void)cur_uav_clr_mode; (void)m4_c_wave_kind; (void)so_fi;
        (void)m4_ind_bar; (void)M4_VIS; (void)nb_aktiv; (void)nq_im; (void)bb;
    }
}
static int after(int i, int j) { return has(&before[op_encoder[j]], op_encoder[i]); }          // the j-th begins when the i-th has ended
int main(void)
{
    @autoreleasepool {
        static const unsigned calm = TR_ONE_QUEUE | TR_CUT | TR_STRICT | TR_NO_CHAIN | TR_NO_BATCH | TR_NO_LAZY | TR_REBUILD;
        static const unsigned words[] = { 0, TR_ONE_QUEUE | TR_CUT, TR_STRICT, TR_NO_CHAIN, TR_NO_BATCH | TR_NO_LAZY, TR_ONE_QUEUE, TR_ONE_QUEUE | TR_ONE_ENCODER, TR_AHEAD, TR_AHEAD | calm, calm };
        enum { WORDS = sizeof words / sizeof *words };
        static unsigned char was[MOST][MOST];
        long more[WORDS + 1] = { 0 }, blocks = 0, ahead_of = 0;
        for (int round = 0; round < 6000; round++) { @autoreleasepool {
            char s[100];
            const int n = 8 + (int)any(80);
            for (int i = 0; i < n; i++) s[i] = "CCBBDDRPP;"[any(10)];
            for (int i = round % 3 ? 2 : 0; i--;) s[any((uint32_t)n)] = i ? 'W' : 'w';
            cut_event = round % 2;
            gate = 1 + round % 4 / 2;
            s[n] = 0;
            for (int way = -1; way <= WORDS; way++) {                           // -1: as ever, to compare with; the last: another one for every submission
                unsigned ways[101];
                for (int i = 0; i <= n; i++) ways[i] = way < 0 ? 0 : way < WORDS ? words[way] : words[any(WORDS)];
                const int read_before = behind_a_wait;
                run(s, ways);
                if (way >= 0 && way < WORDS && words[way] == TR_AHEAD) ahead_of += behind_a_wait - read_before;
                for (int j = 0; j < ops; j++) for (int i = 0; i < j; i++) {
                    const int a = after(i, j), same = op_encoder[i] == op_encoder[j];
                    const char x = op_kind[i], y = op_kind[j];
                    // What must hold whatever the way: a build behind all before it, rays behind all builds, and all that is not a build in its order. (Within one encoder the barriers of the title see to that.)
                    if (y == 'B' || x != 'B' || y == 'R') if (!a && !same) { printf("%s: %d (%c) does not wait for %d (%c), way %d\n", s, j, y, i, x, way); return 1; }
                    if (way < 0) was[i][j] = (unsigned char)a;
                    else if (was[i][j] && !a && !same) { printf("%s: %d (%c) waited for %d (%c), and with way %d it does not\n", s, j, y, i, x, way); return 1; }
                    else if (a && !was[i][j]) more[way]++;
                }
                for (int j = 0; j < ops; j++) {
                    const unsigned w = ways[op_submission[j]];
                    const int e = op_encoder[j];
                    if (op_kind[j] != 'B') { assert(!queue_of[e]); continue; }
                    assert(queue_of[e] == !(w & TR_ONE_QUEUE));                 // on the second queue, unless the way says otherwise
                    if (!(w & TR_CUT)) continue;
                    blocks++;
                    for (int i = 0; i < ops; i++) if (order_of[op_encoder[i]] == order_of[e]) assert(op_kind[i] == 'B' && op_encoder[i] == e);      // an order of its own, with nothing else in it
                    for (int i = 0; i < ops; i++) if (i < j ? op_encoder[i] != e : order_of[op_encoder[i]] > order_of[e]) assert(i < j ? after(i, j) : after(j, i));      // and in full order
                }
            }
        } }
        assert(!more[0] && more[1] > 1000 && more[2] > 1000 && more[WORDS - 1] >= more[1] && blocks > 10000 && ahead_of > 1000);
        printf("ok: 6000 made-up streams: no way waits less than asis, also when they take turns; calm adds %ld waits, cut %ld, strict %ld, nochain %ld\n", more[WORDS - 1], more[1], more[2], more[3]);
    }
    return 0;
}
OBJC
} > "$tmp/order.m"
xcrun clang -fobjc-arc -Wall -Wextra -Wno-unused-function -Wno-unused-parameter -Wno-unused-variable -Wno-objc-method-access -Wno-unguarded-availability-new -O1 -framework Foundation -framework Metal "$tmp/order.m" -o "$tmp/order"
"$tmp/order"

# "nobatch" and "nolazy": the bridge's own text for copies and decodings of positions and for the title's barriers, with an encoder that only writes down its barriers. What waited for what must still do so.
{
    cat <<'OBJC'
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <assert.h>
#include <stdatomic.h>
typedef unsigned long long u64;
static uint32_t dice = 7;
static uint32_t any(uint32_t below) { dice = dice * 1664525 + 1013904223; return (dice >> 8) % below; }
OBJC
    sed -n '/^#define RT_GEOMETRY_WORDS /p; /^struct m4_blit_rng {/p; /^enum { RT_BATCH_DECODE = /p; /^struct rt_run {/p; /^static inline int rt_continue(/,/^}/p; /^static inline int m4_rtp_job_conflicts(/,/^}/p' "$bridge"
    sed -n '/^struct rt_decode_args {/p; /^struct rt_decode_batch_job {/,/^};/p; /^struct rt_positions_args {/p; /^struct rt_pos_batch_job {/,/^};/p' "$bridge"
    grep -o '^    K_[A-Z0-9_]* = [0-9]*' "$bridge" | sed 's/^    \(.*\)$/enum { \1 };/' | sort -u
    sed -n '/^static int va_spiel(u64 kind)$/,/^}/p; /^static int va_fremd(const u64 \*w)$/,/^}/p; /^static int va_vorbei(/,/^}/p' "$bridge"
    sed -n '/^enum { RS_BITS = /,/ TR_WAYS = /p' "$root/tools/metal/bridge/ray-start.h"
    cat <<'OBJC'
@class Memory;
typedef Memory *Buffer;
#define OBJ(handle) ((__bridge Buffer)(void *)(uintptr_t)(handle))
@interface Memory : NSObject { @public int twice; u64 at; } @property (readonly) NSUInteger length; @property (readonly) u64 gpuAddress; @end
@implementation Memory - (NSUInteger)length { return 1 << 20; } - (u64)gpuAddress { return at; } @end
static int m4_buf_aliasable(id b) { return b && ((Memory *)b)->twice; }
// ---- the encoder: where its barriers are among the commands, for which stages, and whether with the option ----
enum { MOST = 64 };
static struct { int at; MTLStages after, before; int option; } bars[MOST * 4];
static int n_bars, ops;
static MTLStages stage[MOST];
@interface Encoder : NSObject @end
@implementation Encoder
- (void)barrierAfterEncoderStages:(MTLStages)a beforeEncoderStages:(MTLStages)b visibilityOptions:(MTL4VisibilityOptions)v
{
    assert(a && b && n_bars < MOST * 4);
    bars[n_bars].at = ops; bars[n_bars].after = a; bars[n_bars].before = b; bars[n_bars++].option = (v & MTL4VisibilityOptionResourceAlias) != 0;
}
- (void)setComputePipelineState:(id)p { (void)p; }
- (void)dispatchThreadgroups:(MTLSize)a threadsPerThreadgroup:(MTLSize)b { (void)a; (void)b; }
@end
@interface Table : NSObject @end
@implementation Table - (void)setAddress:(u64)a atIndex:(NSUInteger)i { (void)a; (void)i; } @end
static int rt_batch_mode(void) { return RT_BATCH_DECODE | RT_BATCH_COPY; }
static int m4_rt_batch_mega_on(void) { return 1; }
static int m4_rt_batch_v2_on(void) { return 1; }
static int m4_lazy_barrier_on(void) { return 1; }
static NSObject *some;
#define rt_decode_batch_pipeline(kind) ((void)(kind), some)
#define rt_decode_pipeline(kind) ((void)(kind), some)
#define rt_positions_batch_pipeline() some
#define rt_positions_pipeline() some
#define m4_tlab_push(...) 4096
#define m4_inval_arg_c() do { } while (0)
#define m4_compute_stages(some) (some)
#define M4_PROF3_SPLIT_NON_TARGET() do { } while (0)
#define M4_COMPUTE do { } while (0)
#define M4_RESET_COMPUTE_CACHE() do { } while (0)
#define VA_ZAEHLE(place, vis) do { } while (0)
#define MTLGPUAddress u64
static Buffer rt_ecken_buf;
static _Atomic u64 m4_rt_prep_conc_n, m4_rt_mega_n, m4_rt_mega_jobs, bar_sent;
static u64 now_ns(void) { return 0; }
OBJC
    cat "$root/tools/metal/bridge/old-gaps.h"
    for name in VA_VIS VA_ERLEDIGT 'VA_ZUSATZ' VA_MEHRERE M4_C_BARRIER_VA M4_C_BARRIER M4_FLUSH_PENDING_BAR VA_SPUELEN VA_WEIT; do
        sed -n "/^#define $name(.*[^\\\\]\$/p; /^#define $name(.*\\\\\$/,/[^\\\\]\$/p" "$bridge"
    done
    cat <<'OBJC'
static int joined;
enum { AW_ZEICHEN = 33 };
static void aw_frei(void) { }
static void run(const u64 *w, u64 words, unsigned rs_bits, int m4_alias)
{
    struct { u64 words; } args = { words }, *a = &args;
    Encoder *const ce4 = [Encoder new];
    Table *const m4_arg_c = [Table new];
    id re4 = nil;
    const MTLStages M4_COMP_STAGES = MTLStageDispatch | MTLStageBlit | MTLStageAccelerationStructure;
    const MTL4VisibilityOptions M4_VIS = MTL4VisibilityOptionDevice | (m4_alias ? MTL4VisibilityOptionResourceAlias : 0), disp_vis = MTL4VisibilityOptionDevice;
    MTLStages m4_c_dirty = 0, m4_c_used = 0, va_ohne = 0;
    int va_c = 1, va_r = 1, va_b = 1, va_nb = 1, va_vor = 0, va_eigen = 0, so_offen = 0, m4_c_bar_pending = 0, m4_ind_bar = 0, m4_c_last_no_auto = 0, prof_slot = -1;
    int m4_as_seen_n = 0, m4_as_read_n = 0, m4_rt_sz_n = 0, m4_as_blas_dirty = 0, m4_as_tlas_dirty = 0, m4_as_tlas_src_n = 0, m4_bw_n = 0, m4_br_n = 0, m4_uav_wn = 0, cur_uav_clr_mode = -1;
    u64 m4_bw_bloom = 0, m4_br_bloom = 0, va_wer[64] = { 0 };
    struct m4_blit_rng m4_rtp_w[256];
    u64 m4_rtp_r[512];
    int m4_rtp_wn = 0, m4_rtp_rn = 0;
    enum { M4_WAVE_NONE = 0, M4_WAVE_RT_PREP = 1 };
    int m4_c_wave_kind = M4_WAVE_NONE;
    const int serial_compute = 3;
    id tlab = nil; uint8_t *tlab_ptr = NULL; u64 tlab_used = 0, tlab_cap = 0;
    u64 prof_c_ops = 0, prof_c_dec = 0, prof_c_pos_cp = 0;
    struct { u64 n_rt_dec, n_rt_pos; } bb = { 0 };
OBJC
    sed -n '/^        const int rt_alone = /p; /^        const int rt_mega = /p; /^        const int rt_batch_v2 = /p; /^        const int lazy_bar = /p; /^        struct rt_run rt_run = /p' "$tmp/submit.text"
    cat <<'OBJC'
    n_bars = ops = joined = 0;
    u64 at = 0;
    int ok = 1;
    while (at < a->words) {
        const u64 header = w[at], kind = header & 0xffff, *o = w + at + 1, first = at;
        u64 len = (header >> 16) & 0xffff;
OBJC
    sed -n '/^            if (m4_alias >= 2) {$/,/^            }$/p' "$tmp/submit.text"
    cat <<'OBJC'
        const int bars_before = n_bars;
        MTLStages its = MTLStageDispatch;
        switch (kind) {
        case K_DISPATCH: VA_SPUELEN(); m4_c_dirty |= MTLStageDispatch; m4_c_used |= MTLStageDispatch; m4_c_wave_kind = M4_WAVE_NONE; break;
        case K_FILL: M4_FLUSH_PENDING_BAR(); M4_C_BARRIER(MTLStageBlit); m4_c_dirty |= MTLStageBlit; m4_c_used |= MTLStageBlit; its = MTLStageBlit; m4_c_wave_kind = M4_WAVE_NONE; break;
OBJC
    sed -n '/^            case K_RT_DECODE: {$/,/^            case K_RT_DIAG: {$/p; /^            case K_RT_POSITIONS: {$/,/^            case K_EXPAND_RECTS_INDIRECT: {$/p' "$tmp/submit.text" | sed '/case K_RT_DIAG: {$/d; /case K_EXPAND_RECTS_INDIRECT: {$/d; s/id<MTLBuffer>/Buffer/g; s/id<MTLComputePipelineState>/id/g'
    sed -n '/^            case K_BARRIER: {$/,/^                if (re4 && va_mit/p' "$tmp/submit.text" | sed '$d'
    cat <<'OBJC'
                break;
            }
        }
        assert(ok);
        const u64 done = at + ((w[at] >> 16) & 0xffff);         // a row that went in one piece ends behind its last command
        int row = 0;
        if (kind != K_BARRIER) for (u64 p = first; p < done; p += (w[p] >> 16) & 0xffff) { stage[ops++] = its; row++; }
        if (row > 1 || (kind != K_BARRIER && n_bars == bars_before)) joined++;
        at = done;
    }
    (void)m4_as_seen_n; (void)m4_as_read_n; (void)m4_rt_sz_n; (void)m4_as_blas_dirty; (void)m4_as_tlas_dirty; (void)m4_as_tlas_src_n; (void)m4_bw_n; (void)m4_br_n; (void)m4_uav_wn; (void)cur_uav_clr_mode;
    (void)m4_bw_bloom; (void)m4_br_bloom; (void)va_wer; (void)va_r; (void)va_b; (void)va_nb; (void)va_vor; (void)m4_ind_bar; (void)m4_c_last_no_auto; (void)tlab_ptr; (void)tlab_used; (void)tlab_cap; (void)tlab;
    (void)re4; (void)prof_c_ops; (void)prof_c_dec; (void)prof_c_pos_cp; (void)bb; (void)m4_c_used; (void)rt_mega;
}
// waits[i][j]: the j-th command begins when the i-th has ended. 2: and with the option in between. Over others too.
static void what_waits(unsigned char waits[MOST][MOST])
{
    memset(waits, 0, MOST * MOST);
    for (int b = 0; b < n_bars; b++) for (int i = 0; i < bars[b].at; i++) for (int j = bars[b].at; j < ops; j++)
        if (stage[i] & bars[b].after && stage[j] & bars[b].before && waits[i][j] < 1 + bars[b].option) waits[i][j] = (unsigned char)(1 + bars[b].option);
    for (int k = 0; k < ops; k++) for (int i = 0; i < k; i++) if (waits[i][k]) for (int j = k + 1; j < ops; j++) if (waits[k][j]) {
        const unsigned char m = waits[i][k] > waits[k][j] ? waits[i][k] : waits[k][j];
        if (waits[i][j] < m) waits[i][j] = m;
    }
}
int main(void)
{
    @autoreleasepool {
        some = [NSObject new];
        static Memory *buffers[10];
        u64 handle[10];
        for (int i = 0; i < 10; i++) { buffers[i] = [Memory new]; buffers[i]->twice = i == 3 || i == 7; buffers[i]->at = (u64)(i + 1) << 24; handle[i] = (u64)(uintptr_t)(__bridge void *)buffers[i]; }
        static const unsigned ways[] = { TR_NO_BATCH, TR_NO_LAZY, TR_NO_BATCH | TR_NO_LAZY };
        long more[3] = { 0 }, rows = 0, options = 0, clashes = 0;
        for (int round = 0; round < 60000; round++) { @autoreleasepool {
            u64 w[MOST * 24], n = 0, next = 0;
            struct { int from, to, asks, part; u64 lo, hi; } touch[MOST];         // from -1: no copy. asks: for the option. part: how many of the title's barriers are ahead of it
            int count = 0, part = 0, from = 0, to = 6, kind = K_RT_DECODE;
            const int commands = 4 + (int)any(24);
            for (int c = 0; c < commands; c++) {
                const uint32_t what = any(20);
                if (!any(4)) { from = (int)any(10); if (!any(3)) to = 5 + (int)any(4); if (!any(4)) next = 256 * any(4); if (!any(4)) kind = any(2) ? K_RT_DECODE : K_RT_POSITIONS; }
                const u64 near = (u64)any(2) << 36, list = (u64)!any(30) << 37;
                u64 *const s = w + n;
                touch[count].part = part;
                if (what < 2) { memset(s, 0, 96); s[0] = K_DISPATCH | 12 << 16 | list; s[11] = (u64)!any(6) << 33; n += 12; touch[count].asks = s[11] != 0; touch[count++].from = -1; continue; }
                if (what < 3) { memset(s, 0, 40); s[0] = K_FILL | 5 << 16 | near | list; n += 5; touch[count].asks = !near; touch[count++].from = -1; continue; }
                if (what < 6) { s[0] = K_BARRIER | 1 << 16 | (u64)any(2) << 35 | near; n += 1; part++; continue; }
                if (from == to) from = (to + 1) % 10;
                touch[count].from = from; touch[count].to = to; touch[count].asks = !near;
                if (kind == K_RT_DECODE) {
                    const u64 threads = 8 + any(3);
                    const u64 words[10] = { K_RT_DECODE | 10 << 16 | near, 1, handle[from], 0, handle[to], next, threads, 12, 0, 0 };
                    memcpy(s, words, sizeof words); n += 10;
                    touch[count].lo = next; touch[count++].hi = next + 12 * threads;
                    next += 12 * threads;
                } else {
                    const u64 triangles = 4 + any(3), at = next / 16 * 16, header = next - at;
                    const u64 words[7 + RT_GEOMETRY_WORDS] = { K_RT_POSITIONS | (7 + RT_GEOMETRY_WORDS) << 16 | near, handle[to], at, header, 0, 100, 0, handle[from], 0, 12, 30, 0, 0, 0, triangles, 100 };
                    memcpy(s, words, sizeof words); n += 7 + RT_GEOMETRY_WORDS;
                    touch[count].lo = next; touch[count++].hi = next + 36 * triangles;
                    next += 36 * triangles;
                }
            }
            for (int alias = 0; alias < 4; alias++) {
                static unsigned char was[MOST][MOST], is[MOST][MOST];
                run(w, n, 0, alias);
                assert(ops == count);
                rows += joined;
                what_waits(was);
                for (int k = 0; k < 3; k++) {
                    run(w, n, ways[k], alias);
                    assert(ops == count);
                    what_waits(is);
                    for (int j = 0; j < ops; j++) for (int i = 0; i < j; i++) {
                        const int copies = touch[i].from >= 0 && touch[j].from >= 0, clash = copies && (touch[i].to == touch[j].from || touch[i].from == touch[j].to ||
                                                                                                        (touch[i].to == touch[j].to && touch[i].lo < touch[j].hi && touch[j].lo < touch[i].hi));
                        const int twice = copies && (buffers[touch[i].from]->twice || buffers[touch[i].to]->twice) && (buffers[touch[j].from]->twice || buffers[touch[j].to]->twice);
                        // Two that have nothing to do with each other, with no barrier of the title's between them, need no wait: they had one where a third one needed it, and that may be elsewhere now.
                        // And the option where neither of the two asks for it came with a neighbour that went in the same piece. That one still has it.
                        const int apart = !clash && !twice && touch[i].part == touch[j].part;
                        const int least = apart ? 0 : ways[k] & TR_NO_BATCH && !touch[i].asks && !touch[j].asks && was[i][j] ? 1 : was[i][j];
                        if (is[i][j] < least) { printf("round %d, option %d, way %d: command %d waited for %d (%d), and now it does so less (%d)\n", round, alias, k, j, i, was[i][j], is[i][j]); return 1; }
                        more[k] += !was[i][j] && is[i][j];
                        options += is[i][j] == 2;
                        if (clash) { clashes++; assert(is[i][j]); }
                    }
                }
            }
        } }
        assert(more[0] > 1000 && rows > 1000 && options > 1000 && clashes > 1000);
        printf("ok: 60000 made-up streams of copies, programs and barriers: no wait that anything needs is gone with nobatch (%ld more), with nolazy (%ld more) or with both\n", more[0], more[1]);
    }
    return 0;
}
OBJC
} > "$tmp/batch.m"
xcrun clang -fobjc-arc -Wall -Wextra -Wno-unused-function -Wno-unused-parameter -Wno-unused-value -Wno-unused-variable -Wno-unused-but-set-variable -Wno-objc-method-access -mmacosx-version-min=26.0 -O1 -framework Foundation -framework Metal "$tmp/batch.m" -o "$tmp/batch"
"$tmp/batch"
