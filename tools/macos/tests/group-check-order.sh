#!/bin/sh
# With the check of how many groups memory tells a program to run (tools/metal/bridge/group-check.h) nothing on the GPU waits for less than without it. The bridge's own text and its own macros, on both
# ways to the GPU, with made-up submissions, and a book of all that an encoder is told and of who has waited for whom. Every submission is made twice, without the check and with it.
#   Every number can be meant: the GPU is told the same, word for word. Only behind a wait of the processor it is told the number itself instead of its place.
#   Garbage among them: whoever came before a call still does, a program that looks at a number comes behind all that the call had waited for, the call takes it from there in an encoder that began behind that,
#   and every program has its own pipeline, tables and constants, also behind a pass that was parted for this.
# And with WINMAC_M4_RAY_START=6 and 7 (ray-start.h) nothing waits for less than with 5, the way of version 2026-12-28-6: every command still comes behind all that it came behind, and sees what it saw.
# With 6 and 8 that is so for all that the title asks for.
# And where the bridge waits instead of the processor ("ahead" of WINMAC_M4_TRIAL) the encoders are told the same, and every command comes behind all that it came behind.
# No GPU is asked for anything.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
bridge="$root/tools/macos/metal-bridge.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-group-check-order.XXXXXX")"
trap 'rm -f "$tmp/check.m" "$tmp/check"; rmdir "$tmp"' EXIT

# part FROM TO WHICH: the lines from the WHICH-th one that begins with FROM up to the first behind it that begins with TO, without that one
part() {
    awk -v from="$1" -v to="$2" -v which="$3" 'index($0, from) == 1 && ++n == which { on = 1; print; next } on && index($0, to) == 1 { exit } on' "$bridge"
}
# With the made-up things in the place of Metal's
ours() { sed 's/id<MTL4ComputeCommandEncoder>/Encoder */g; s/id<MTLComputeCommandEncoder>/Encoder */g; s/id<MTL4ArgumentTable>/Table */g; s/id<MTLBuffer>/Buffer */g; s/id<MTLComputePipelineState>/Pipe */g; s/id<MTLCommandBuffer>/Order */g; s/__unsafe_unretained Buffer \*/Buffer */g'; }
{
    cat <<'OBJC'
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <assert.h>
#include <errno.h>
#include <mach/mach.h>
#include <mach/mach_vm.h>
#include <os/lock.h>
#include <stdatomic.h>
#include <sys/uio.h>
typedef unsigned long long u64;
static u64 clock_is = 1000000000ull;                                // ns
static u64 now_ns(void) { return clock_is; }
static _Atomic u64 tm_bild = 100;
static u64 m4_ph_get(u64 h) { return h; }
static void hf_sag(const char *form, ...) { (void)form; }
enum { OP_COMPUTE, OP_DRAW, OP_KINDS, OP_ORDERS = 64, OP_MOST = 2048, PL_ALL = 1, PL_VERTICES = 4, PL_BLOCK = 8, PL_PARTED = 16, PL_SECOND = 32 };
struct op_list { uint32_t n; u64 program[OP_MOST]; };
static struct op_list op_orders[OP_ORDERS][OP_KINDS];
// ---- made-up things ----
enum { NUMBERS = 64, AWAY = 1ull << 40 };                            // AWAY: how far the GPU's addresses are from the processor's
@interface Buffer : NSObject { @public uint8_t *bytes; u64 size; } @property (readonly) void *contents; @property (readonly) u64 gpuAddress, length; @end
@implementation Buffer - (void *)contents { return bytes; } - (u64)gpuAddress { return (u64)bytes + AWAY; } - (u64)length { return size; } @end
@interface Pipe : NSObject { @public int number; } @end              // -1, -2: the two of the bridge that look at numbers
@implementation Pipe @end
@interface Table : NSObject { @public u64 at[31]; } @end
@interface Fence : NSObject { @public char name; u64 before, seen; } @end
@implementation Fence @end
#define OBJ(h) ((__bridge id)(void *)(uintptr_t)(h))
#define H(object) ((u64)(uintptr_t)(__bridge void *)(object))
static Buffer *buffer(u64 size) { Buffer *const b = [Buffer new]; b->bytes = calloc(1, size); b->size = size; return b; }
static u64 asked;
static u64 m4_bmeta_lookup(u64 h, u64 *len) { asked = h; if (!h) { if (len) *len = 0; return 0; } if (len) *len = ((Buffer *)OBJ(h)).length; return ((Buffer *)OBJ(h)).gpuAddress; }
static const uint8_t *m4_bmeta_cpu(u64 h) { assert(h == asked); return ((Buffer *)OBJ(h))->bytes; }
static int gk_resident(u64 h) { (void)h; return 1; }
// ---- the book ----
static char *book;
static size_t written, book_size;
static void note(const char *form, ...) __attribute__((format(printf, 1, 2)));
static void note(const char *form, ...)
{
    va_list l;
    va_start(l, form);
    if (written + 400 > book_size) book = realloc(book, book_size = book_size * 2 + 65536);
    written += (size_t)vsnprintf(book + written, book_size - written, form, l);
    va_end(l);
}
static struct { u64 encoders, waits, updates, barriers, orders; } count;
// Who comes before whom: a set has a bit for each command of the title. seen: the same with the option for memory with two addresses, once for all behind it.
enum { KINDS = 3 };                                                  // programs, copies, structures
static u64 all_done, all_before[KINDS], cpu_before;                  // of the submission: what an encoder was told so far; the same with all that comes before it, by kind; what the processor has waited for
static int cmd;                                                      // the command that is being made, -1: none of the title's
enum { WRITES, LOOKS, TOLD, GIVEN, CALLS };
struct work { void (*call)(void *with, int there); void *with; int what, cmd, encoder; u64 at, bit, before, seen, table[4]; uint32_t g[3]; };
static struct work work[4096];
static int works, over, encoders, looks_n;
enum { MOST = 48 };                                                  // commands of a submission. The bits behind that are of whoever looks at numbers
static u64 parts(MTLStages s) { assert(s); return (s & MTLStageDispatch ? 1 : 0) | (s & MTLStageBlit ? 2 : 0) | (s & MTLStageAccelerationStructure ? 4 : 0); }
static struct cmd { int kind, program, heap[2], place, wait, counted; uint32_t g[3]; uint8_t constants[48]; u64 length; } title[64];
static Buffer *heap[4], *tlab_is, *scratch_is, *numbers_is;
static Pipe *pipe_of[64], *looking[2];

@interface Encoder : NSObject {
    @public int number, serial, table_there, bound[3]; Pipe *pipe; Buffer *slot[3]; u64 offset[3], before[KINDS], seen[KINDS], done[KINDS], saw[KINDS]; uint8_t bytes[64];
}
@property (readonly) MTLDispatchType dispatchType;
@end
static Table *table_is;                                              // of Metal 4: one for all encoders, and what stands in it counts when a program is begun
@implementation Table - (void)setAddress:(u64)a atIndex:(NSUInteger)i { note("  table %lu\n", (unsigned long)i); at[i] = a; } @end
@implementation Encoder
- (MTLDispatchType)dispatchType { return serial ? MTLDispatchTypeSerial : MTLDispatchTypeConcurrent; }
- (void)waitForFence:(Fence *)f beforeEncoderStages:(MTLStages)s
{
    note("  waits for %c before %lx\n", f->name, (unsigned long)s);
    count.waits++;
    for (int k = 0; k < KINDS; k++) if (parts(s) >> k & 1) { before[k] |= f->before; seen[k] |= f->seen; }
}
- (void)updateFence:(Fence *)f afterEncoderStages:(MTLStages)s
{
    note("  tells %c behind %lx\n", f->name, (unsigned long)s);
    count.updates++;
    f->before = f->seen = 0;
    const u64 which = parts(s) ? parts(s) : 1;                       // a pass that draws has none of these, only what it has waited for
    for (int k = 0; k < KINDS; k++) if (which >> k & 1) { f->before |= done[k] | before[k]; f->seen |= saw[k] | seen[k]; }
}
- (void)updateFence:(Fence *)f afterStages:(MTLRenderStages)s { (void)s; [self updateFence:f]; }
- (void)waitForFence:(Fence *)f { [self waitForFence:f beforeEncoderStages:MTLStageDispatch | MTLStageBlit | MTLStageAccelerationStructure]; }
- (void)updateFence:(Fence *)f { [self updateFence:f afterEncoderStages:MTLStageDispatch | MTLStageBlit | MTLStageAccelerationStructure]; }
- (void)barrierAfterEncoderStages:(MTLStages)a beforeEncoderStages:(MTLStages)b visibilityOptions:(MTL4VisibilityOptions)v
{
    note("  barrier %lx %lx %lx\n", (unsigned long)a, (unsigned long)b, (unsigned long)v);
    count.barriers++;
    u64 all = 0, saw_all = 0, ahead = 0;
    for (int k = 0; k < KINDS; k++) if (parts(a) >> k & 1) { all |= done[k]; saw_all |= saw[k]; ahead |= before[k]; }
    if (v & MTL4VisibilityOptionResourceAlias) saw_all |= all | ahead;
    for (int k = 0; k < KINDS; k++) if (parts(b) >> k & 1) { before[k] |= all; seen[k] |= saw_all; }
}
- (void)barrierAfterQueueStages:(MTLStages)a beforeStages:(MTLStages)b visibilityOptions:(MTL4VisibilityOptions)v
{
    note("  barrier of the queue %lx %lx %lx\n", (unsigned long)a, (unsigned long)b, (unsigned long)v);
    count.barriers++;
    u64 all = 0;
    for (int k = 0; k < KINDS; k++) if (parts(a) >> k & 1) all |= all_before[k];
    for (int k = 0; k < KINDS; k++) if (parts(b) >> k & 1) { before[k] |= all; if (v & MTL4VisibilityOptionResourceAlias) seen[k] |= all; }
}
- (void)memoryBarrierWithScope:(MTLBarrierScope)s afterStages:(MTLRenderStages)a beforeStages:(MTLRenderStages)b { (void)s; (void)a; (void)b; assert(0); }
- (void)memoryBarrierWithScope:(MTLBarrierScope)s { note("  barrier of memory %lx\n", (unsigned long)s); count.barriers++; before[0] |= done[0]; seen[0] |= saw[0]; }
- (void)setArgumentTable:(Table *)t { note("  its table\n"); assert(t == table_is); table_there = 1; }
- (void)setComputePipelineState:(Pipe *)p { note("  program %d\n", p->number); pipe = p; }
- (void)setBuffer:(Buffer *)b offset:(NSUInteger)o atIndex:(NSUInteger)i { note("  buffer %lu\n", (unsigned long)i); slot[i] = b; offset[i] = o; bound[i] = 1; }
- (void)setBufferOffset:(NSUInteger)o atIndex:(NSUInteger)i { note("  buffer %lu, elsewhere\n", (unsigned long)i); assert(slot[i] && bound[i] == 1); offset[i] = o; }
- (void)setBytes:(const void *)b length:(NSUInteger)n atIndex:(NSUInteger)i { note("  bytes %lu\n", (unsigned long)i); assert(i == 2 && n <= sizeof bytes); memcpy(bytes, b, n); bound[i] = 2; }
- (void)endEncoding { note("end\n"); number = -1; }
// A command of an encoder: what it comes behind is what holds for its kind now, and whoever waits for that kind waits for all of it.
- (struct work *)does:(int)what kind:(int)k
{
    assert(number >= 0 && works < (int)(sizeof work / sizeof *work));
    struct work *const o = &work[works++];
    *o = (struct work){ .what = what, .cmd = cmd, .encoder = number, .before = before[k] | cpu_before, .seen = seen[k] | cpu_before };
    assert(what != LOOKS || looks_n < 64 - MOST);
    o->bit = 1ull << (what == LOOKS ? MOST + looks_n++ : cmd);
    done[k] |= o->before | o->bit;
    saw[k] |= o->seen;
    all_before[k] |= done[k];
    if (serial) { before[k] |= done[k]; seen[k] |= saw[k]; }
    return o;
}
- (void)copies { note("  copies\n"); (void)[self does:WRITES kind:1]; work[works - 1].at = 0; }
// A program of the title's begins: it has everything it needs, whatever went on before it.
- (void)ready
{
    const struct cmd *const c = &title[cmd];
    assert(pipe == pipe_of[c->program]);
    if (table_is) {
        assert(table_there);
        for (int i = 0; i < 2; i++) assert(!c->heap[i] || table_is->at[i] == heap[c->heap[i]].gpuAddress);
        assert(!c->length || !memcmp((const void *)(table_is->at[2] - AWAY), c->constants, c->length));
        return;
    }
    for (int i = 0; i < 2; i++) assert(!c->heap[i] || (bound[i] == 1 && slot[i] == heap[c->heap[i]] && !offset[i]));
    assert(!memcmp(bound[2] == 2 ? bytes : slot[2]->bytes + offset[2], c->constants, c->length));
}
- (void)dispatchThreadgroupsWithIndirectBuffer:(u64)at threadsPerThreadgroup:(MTLSize)t
{
    assert(t.width == 8 && t.height == 4 && t.depth == 2);
    note("runs %d\n", cmd);
    [self ready];
    [self does:TOLD kind:0]->at = at;
}
- (void)dispatchThreadgroupsWithIndirectBuffer:(Buffer *)b indirectBufferOffset:(u64)at threadsPerThreadgroup:(MTLSize)t { [self dispatchThreadgroupsWithIndirectBuffer:b.gpuAddress + at threadsPerThreadgroup:t]; }
- (void)dispatchThreadgroups:(MTLSize)g threadsPerThreadgroup:(MTLSize)t
{
    if (pipe == looking[0] || pipe == looking[1]) {
        note("looks at numbers\n");
        struct work *const o = [self does:LOOKS kind:0];
        for (int i = 0; i < 4; i++) o->table[i] = table_is ? table_is->at[i] : i < 3 ? slot[i].gpuAddress + offset[i] : 0;
        o->g[0] = pipe == looking[1] ? *(const uint32_t *)(o->table[3] - AWAY) : (uint32_t)g.width;       // how many
        return;
    }
    assert(t.width == 8 && t.height == 4 && t.depth == 2 && g.width && g.height && g.depth);
    note("runs %d\n", cmd);
    [self ready];
    struct work *const o = [self does:title[cmd].kind == 0 ? WRITES : GIVEN kind:0];
    o->g[0] = (uint32_t)g.width; o->g[1] = (uint32_t)g.height; o->g[2] = (uint32_t)g.depth;
}
@end
static void processor_waited(void);
@interface Order : NSObject @end
@implementation Order
- (Encoder *)computeCommandEncoder { note("begins\n"); count.encoders++; Encoder *const e = [Encoder new]; e->number = encoders++; return e; }
- (Encoder *)computeCommandEncoderWithDispatchType:(MTLDispatchType)t { note("%lu ", (unsigned long)t); Encoder *const e = [self computeCommandEncoder]; e->serial = t == MTLDispatchTypeSerial; return e; }
- (Encoder *)computeCommandEncoderWithDescriptor:(id)d { (void)d; assert(0); return nil; }
- (Encoder *)blitCommandEncoder { return [self computeCommandEncoder]; }
- (void)endCommandBuffer { note("order ends\n"); count.orders++; }
- (void)beginCommandBufferWithAllocator:(id)a { (void)a; }
- (void)waitUntilCompleted { processor_waited(); }
@end
@interface Event : NSObject @property (readonly) u64 signaledValue; @end
@implementation Event - (u64)signaledValue { return 0; } @end
OBJC
    sed -n '/^enum {$/,/^};$/{/K_DISPATCH = 1,/,/^};$/p;}' "$bridge" | sed '1s/^/enum { /'
    sed -n '/^enum { WIRE_COUNT, /p' "$root/tools/metal/bridge/wire-overlay.h"
    sed -n '/^struct clamp_job {/,/^};/p' "$bridge"
    cat "$root/tools/metal/bridge/group-counts.h"
    cat <<'OBJC'
static struct { int check, alias, needs, queue, fence, narrow, lazy, serial, direct, rays, early, fast, hoist, through, held; } set;       // the settings, another set of them for each submission
enum { TR_AHEAD = 131072 };
#define m4_k_drain_event_on() 0
static int hg_mode(void) { return 2; }
static id m4_cut_event, m4_queue;
static int m4_cut_there(void) { return m4_cut_event != nil; }
static void hg_call(id queue, id event, u64 value, void (*call)(void *with, int there), void *with);
static int gk_on(void);
OBJC
    sed 's/^static int gk_on(void)$/static int gk_on_by_itself(void)/' "$root/tools/metal/bridge/group-check.h"
    cat "$root/tools/metal/bridge/indirect-row.h"
    cat <<'OBJC'
static int gk_on(void) { return set.check; }
static MTLStages m4_compute_stages(MTLStages some) { return set.narrow ? some : MTLStageDispatch | MTLStageBlit | MTLStageAccelerationStructure; }
static MTLStages m4_render_stages(MTLStages some) { return some; }
static MTLStages og_stages(MTLStages narrow, MTLStages all) { (void)narrow; return all; }
static Pipe *clamp_batch_pipeline(void) { return looking[0]; }
static Pipe *clamp_batch_1_pipeline(void) { return looking[1]; }
static Table *m4_arg_c;
static u64 m4_tbl_addr[5][31], m4_cur_tlab_gpu;
static int mc_new;
static _Atomic u64 m4_clamp1_batches, m4_clamp1_jobs, m4_lazy_bar_elided_n, enc_compute, bar_sent, bar_auto, m4_bar_auto_elided_n, ind_direct_splits, ind_clamp_batches, ind_direct, ind_clamped, m4_ind_no_auto_n, m4_rc_dedup_n,
    m4_heap_skip_n, disp_n, m4_cb_split_sync_n, m4_cb_split_cut_n, m4_cb_split_cut_ev_n, bar_skipped;
OBJC
    { sed -n '/^static inline void m4_set_addr(/,/^}/p; /^static inline void m4_inval_arg_c(/,/^}/p; /^static inline MTLGPUAddress m4_tlab_push(/,/^}/p; /^static void dispatch_clamp_batch(/,/^}/p; /^static void dispatch_clamp_batch_m4(/,/^}/p' "$bridge"
      sed -n '/^static int va_spiel(/,/^}/p; /^static int va_fremd(/,/^}/p; /^static int va_vorbei(/,/^}/p' "$bridge"; } | ours
    cat <<'OBJC'
#define m4_tlab_push_rc_dedup(tlab, ptr, used, cap, src, len, ht) m4_tlab_push(tlab, ptr, used, cap, src, len)
#define GL_PROGRAM(p) .vertices = (uint32_t)(u64)(p), ._pad = (uint32_t)((u64)(p) >> 32)
struct ambient_words { uint32_t word[8]; };
struct gl_head { uint32_t rest[24]; };
enum { VA_RECHNEN, VA_RECHNEN_ANFANG, VA_ZEICHNEN, VA_ZEICHNEN_ANFANG, VA_STELLEN };
static u64 va_n[4][VA_STELLEN][2], va_wer[64];
enum { AW_ZEICHEN = 62 };
#define aw_frei() ((void)0)
// Structures for ray tracing in encoders of their own, and time marks: not here
static struct { int offen, n, voll; u64 z_abs, z_teil, z_frei, z_warte[8]; } nb;
static struct { int grund; } nb_l;
static struct { u64 z_wer[64]; } kt_d;
#define kt_weg() ((void)0)
#define NQ_BEGINN() do { } while (0)
#define NQ_ENDE(block) do { } while (0)
#define nq_haupt_wartet() ((void)0)
#define FM(way, ...) do { } while (0)
#define FP_COUNT(p) ((void)(p))
struct m4_prof_meas1 { int c_after, c_anchor_state, ind_recs_no_off, ind_recs_skip, ind_recs_enc, mesh_draws, pipe_binds, pipe_switches, r_flags, ziele, drawn, meshes, c_ind_recs, c_res_disp, c_res_ind_disp, c_res_ind_recs, gc_from, gc_n; u64 orig_pipe_h, mesh_groups; };
struct m4_prof_hcache_entry { int none; };
#define M4_PROF_OFF -1
#define M4_PROF_ANCHOR_DX 1ull
#define m4_prof_acquire() -1
#define m4_prof_stamp(slot, cb) 0
#define m4_prof_record_ex(...) do { } while (0)
#define m4_prof_is_target_pipe(p) 0
#define m4_prof_dx_cached(p, cache, hits, misses) 0ull
#define m4_prof_target_idx(dx) 0
#define m4_prof_is_resolve_dxil(dx) 0
#define m4_prof_enc_note_pipe(...) do { } while (0)
#define m4_bb_note_cs(bb, p) ((void)(p))
#define m4_bb_counts(b, kind) 0
static struct { int waits; } pl_none;
static u64 pl_ever, rs_good;                                         // passes so far; the last one that rays may begin right behind (ray-start.h)
#define pl_begin(kind, so_far) (pl_ever++, &pl_none)
#define pl_long() ((void)0)
#define sb_close(place) ((void)(place))
#define op_close(place) ((void)(place))
#define fm_close(place) ((void)(place))
#define GL_CLOSE(place) ((void)(place))
#define dc_waited(ns) ((void)(ns))
#define hd_told(at, o, bb, slot, cut) ((void)(cut))
#define hd_direct(at, o, bb, slot) ((void)(at))
static int hd_is;
#define m4_cb_split_diag_on() 0
#define m4_commit_cb(...) do { } while (0)
#define m4_acquire_pair(al, cb) do { *(al) = nil; *(cb) = [Order new]; } while (0)
#define hg_tell(queue, event, value) ((void)(value))
#define hg_wait(queue, event, value) do { (void)(value); if ((event) == m4_cut_event) bridge_waits(); } while (0)
#define nq_haupt_wartet() ((void)0)
static void bridge_waits(void);
#define hg_waited(event, value, limit) assert(0)
// Programs from number 40 on trace rays (ray-start.h)
static int nb_ohne_strahlen(u64 pipe) { return ((Pipe *)OBJ(pipe))->number < 40; }
OBJC
    cat "$root/tools/metal/bridge/ray-front.h"
    cat <<'OBJC'
static int hg_rays;
#define tr_ray(behind_option, first) ((void)(first))
// The one that takes its time is alone in its encoder at times. It comes behind all that this one waited for, and who waits for programs waits for it: so it hands that on, like any other.
static int rs_step(Encoder *e, Table *table, int large)
{
    (void)table;
    if (large == 2) { e->done[0] |= e->before[0] | cpu_before; e->saw[0] |= e->seen[0] | cpu_before; all_before[0] |= e->done[0]; }
    return 1;
}
static uint32_t m4_cb_bb_ring;
struct bb { u64 pres_val, pres_done_val, q4_pres_waited, words; int is_split; unsigned n_disp, n_ind_c, n_blas, n_tlas, n_rt_dec, n_rt_pos, n_as_cp, n_blit, n_comp_enc, n_ind_split, n_render; };
static struct bb m4_cb_bb[64];
static u64 m4_pres_val, m4_pres_done_val, m4_q4_pres_waited, m4_drain_val, m4_cut_val, m4_pres_inflight_ov, m4_pres_inflight_ov_parent;
static Event *m4_drain_event, *m4_pres_done_event;
static int nq_offen;
static Fence *m4_fence, *m4_fence_as, *m4_fence_comp, *m4_fence_r[2], *m4_ind_fence, *nq_fence, *fence;
static id device;
static u64 w[1 << 14], words;
static int cmd_at[1 << 14];                                          // the command that begins at this word
static int cmds;
OBJC
    part '#define VA_WEIT()' '        const MTLStages M4_COMP_STAGES' 1
    part '#define M4_RESET_COMPUTE_CACHE()' '#define M4_RT_SCRATCH(need)' 1
    cat <<'OBJC'
static uint32_t (*numbers)[3];
static double ran[64];
static int looked;
static void gpu_runs(void)                                           // all it has got, one after the other
{
    for (; over < works; over++) {
        struct work *const o = &work[over];
        const struct cmd *const c = &title[o->cmd];
        if (o->what == WRITES && c->kind == 0 && c->place >= 0) memcpy(numbers[c->place], c->g, 12);
        if (o->what == LOOKS) {                                      // clamp_batch, for calls of one record
            const struct clamp_job *const job = (const struct clamp_job *)(o->table[0] - AWAY);
            assert(o->table[2] == scratch_is.gpuAddress);
            for (uint32_t i = 0; i < o->g[0]; i++) {
                uint32_t g[3], *const d = (uint32_t *)(scratch_is->bytes + job[i].out_off);
                memcpy(g, (const void *)(job[i].in_gpu - AWAY), 12);
                assert(job[i].kind == 2 && job[i].records == 1 && job[i].out_off + 20 <= scratch_is->size);
                g[0] = g[0] <= job[i].widest ? g[0] : 65535; g[1] = MIN(g[1], 65535u); g[2] = MIN(g[2], 65535u);
                if ((double)g[0] * g[1] * g[2] > 1 << 20 || (job[i].counted && !*(const uint32_t *)(job[i].count_gpu - AWAY))) g[0] = g[1] = g[2] = 0;
                memcpy(d, g, 12);
                d[3] = (uint32_t)over + 1;                           // who has looked
                looked += !job[i].counted;
            }
        }
        if (o->what == CALLS) o->call(o->with, 1);
        if (o->what == TOLD) memcpy(o->g, (const void *)(o->at - AWAY), 12);
        if (o->what == TOLD || o->what == GIVEN) ran[o->cmd] += (double)o->g[0] * o->g[1] * o->g[2];
    }
}
// The queue gets nothing of what is made from here on before all of it is over. The processor does not wait, so nothing has run by now.
static void bridge_waits(void) { for (int k = 0; k < KINDS; k++) cpu_before |= all_before[k]; note("the processor has waited\n"); }
static void hg_call(id queue, id event, u64 value, void (*call)(void *with, int there), void *with)
{
    (void)queue; (void)value;
    assert(event == m4_cut_event && set.held);
    work[works++] = (struct work){ .what = CALLS, .cmd = cmd, .call = call, .with = with };
}
static void processor_waited(void) { gpu_runs(); for (int k = 0; k < KINDS; k++) cpu_before |= all_before[k]; note("the processor has waited\n"); }
static int hg_drained(id event, u64 value, u64 limit) { (void)event; (void)value; (void)limit; if (set.through) processor_waited(); return set.through; }

static void submit_new(void)
{
    struct { u64 words; } args = { words }, *const a = &args;
    rs_good = pl_ever + 9;                                           // nobody knows what ran ahead of the order
    const unsigned rs_bits = set.held ? TR_AHEAD : 0;
    const int ind_limit = 0, direct_ind_c = set.direct, m4_alias = set.alias, use_qbar = set.queue, tbdr_ov = set.narrow && !use_qbar, lazy_bar = set.lazy, serial_compute = set.serial, early_comp_opt = set.early,
        fast_submit = set.fast, root_tlab_dedup = 0, clamp_hoist = set.hoist, rs_way = set.rays, rs_on = 1, rs_marks = 1, stats_on = 1, prof_mode = 0, tbdr_r2r = 0, merge_pass = 0, nb_aktiv = 0, nq_hier = 0;
    const u64 clamp_head = 16;
    const MTLStages M4_COMP_STAGES = MTLStageDispatch | MTLStageBlit | MTLStageAccelerationStructure, M4_RENDER_ALL = MTLStageVertex | MTLStageFragment | MTLStageObject | MTLStageMesh,
        M4_RENDER_GEOM = MTLStageVertex | MTLStageObject | MTLStageMesh;
    const MTL4VisibilityOptions M4_VIS = MTL4VisibilityOptionDevice | (m4_alias ? MTL4VisibilityOptionResourceAlias : 0), disp_vis = MTL4VisibilityOptionDevice;
    (void)M4_RENDER_ALL; (void)M4_RENDER_GEOM;
OBJC
    part '        u64 indirect = 0, scratch_bytes = clamp_head' '        u64 done_serial = ' 1
    cat <<'OBJC'
    assert(scratch_bytes <= scratch_is->size && tlab_bytes <= tlab_is->size);
    Buffer *const scratch = scratch_is, *const tlab = tlab_is, *const rt_scratch = nil;
    const u64 scratch_gpu = scratch.gpuAddress, tlab_cap = tlab_bytes;
    uint8_t *const tlab_ptr = tlab->bytes;
    u64 clamped[64] = { 0 }, *const clamped_at = clamped, scratch_used = clamp_head, indirect_seen = 0, ind_row_end = 0, tlab_used = 0;
    Encoder *ce4 = nil, *re4 = nil;
    Order *m4_cb = [Order new];
    id m4_al = nil, cb_retain = nil;
    struct bb bb = { 0 };
    struct { u64 ga; u64 len; uint8_t data[64]; } m4_rc[5] = {{0}};
    int ok = 1, va_c = set.needs, va_r = set.needs, va_r_ohne = 0, va_eigen = 0, va_pix = 0, va_b = set.needs, va_vor = 0, va_nb = set.needs, va_nq = 0;
    int m4_as_seen_n = 0, m4_as_read_n = 0, m4_rt_sz_n = 0, m4_as_blas_dirty = 0, m4_as_tlas_dirty = 0, m4_as_tlas_src_n = 0, m4_bw_n = 0, m4_br_n = 0, m4_rtp_wn = 0, m4_rtp_rn = 0, m4_uav_wn = 0, cur_uav_clr_mode = -1;
    int render_dirty = 0, pass_had_draw = 0, m4_prev_pass_had_draw = 0, m4_r_gen = 0, m4_r_has_run = 0, m4_r_has_prev = 0, m4_r_frag_only = 0, m4_r_comp_synced = 0, m4_need_comp_sync_render = 0, so_next = 0, so_offen = 0, so_fi = 0;
    int cur_has_raster = 0, cur_has_blend = 0, cur_has_sref = 0, cur_has_vp = 0, cur_has_sc = 0, cur_pass_valid = 0, m4_deferred_bar = 0, rect_expanded_next = 0, cb_had_fsr4 = 0;
    int nb_enc = 0, nb_ziel = 0, nb_muss = 1, nq_im = 0, m4_c_bar_pending = 0, m4_ind_bar = 0, m4_c_last_no_auto = 0, rs_last = 0, rs_own = 0, rs_rays = 0;
    enum { M4_WAVE_NONE = 0 } m4_c_wave_kind = M4_WAVE_NONE;
    MTLStages va_ohne = 0, m4_c_dirty = 0, m4_c_used = 0, m4_queue_dirty = 0;
    u64 cur_cpipe = 0, cur_rpipe = 0, cur_rdstate = 0, cur_heap_h[5][2] = {{0}}, rs_empty = 0, rs_whole = 0, rs_pipe = 0, m4_bw_bloom = 0, m4_br_bloom = 0, so_bis = 0, pass_w = 0, pass_h = 0, fp_rp = 0, cur_pass_roots[10] = { 0 }, prev_pass_roots[10] = { 0 };
    int prof_slot = M4_PROF_OFF, prof_c_s = -1, prof_r_s = -1, prof_c_is_target = 0;
    u64 prof_c_pipe = 0, prof_r_pipe = 0, prof_c_orig_pipe = 0, prof_c_pipes[1], prof_r_pipes[1], prof_c_ovf_seen[1], prof_r_dir_verts = 0, prof_r_mesh_groups = 0, prof_cache_hits = 0, prof_cache_misses = 0;
    uint8_t prof_c_npipes = 0, prof_r_npipes = 0, prof_c_anchor_seen = 0, prof_c_anchor_state = 0, prof_c_last_tgt = 0, prof_c_after = 0, prof_r_flags = 0;
    uint32_t prof_c_ops = 0, prof_r_ops = 0, prof_c_disp = 0, prof_c_ind_disp = 0, prof_c_blas = 0, prof_c_tlas = 0, prof_c_dec = 0, prof_c_pos_cp = 0, prof_c_as_cp = 0, prof_c_blit = 0, prof_c_other = 0, prof_c_pipes_ovf = 0,
        prof_r_pipes_ovf = 0, prof_c_ind_recs = 0, prof_c_res_disp = 0, prof_c_res_ind_disp = 0, prof_c_res_ind_recs = 0, prof_c_gc = 0, prof_r_ind_draws = 0, prof_r_ind_recs = 0, prof_r_dir_draws = 0, prof_r_ind_recs_no_off = 0,
        prof_r_ind_recs_skip = 0, prof_r_ind_recs_enc = 0, prof_r_mesh_draws = 0, prof_r_pipe_binds = 0, prof_r_pipe_switches = 0, prof_r_ziele = 0, prof_r_drawn = 0, prof_r_meshes = 0;
    struct m4_prof_hcache_entry prof_hcache[1];
    for (u64 at = 0; ok && at < words;) {
        const u64 header = w[at], kind = header & 0xffff, len = header >> 16 & 0xffff, *const o = w + at + 1;
        cmd = cmd_at[at];
OBJC
    part '            if (m4_alias >= 2) {' '            nb_ziel = 0; nb_muss = 1;' 1
    echo '        switch (kind) {'
    part '            case K_INDIRECT: {' '                if (!re4) { ok = 0; break; }' 1
    echo '                ok = 0; break;'
    echo '            }'
    part '            case K_DISPATCH: {' '            case K_KEEP_WORLD: {' 1
    part '            case K_DRAIN: {' '            case K_RT_SIZE: {' 1
    cat <<'OBJC'
            case K_COPY: M4_COMPUTE; M4_FLUSH_PENDING_BAR(); M4_C_BARRIER(MTLStageBlit); [ce4 copies]; m4_c_dirty |= MTLStageBlit; m4_c_used |= MTLStageBlit; bb.n_blit++; break;
            case K_PASS: M4_END_COMPUTE; M4_END_RENDER; pl_ever++; re4 = [m4_cb computeCommandEncoder]; if (!use_qbar) { [re4 waitForFence:m4_fence]; if (tbdr_ov) [re4 waitForFence:m4_fence_comp]; } break;      // one that draws
            default: ok = 0;
        }
        at += len;
    }
    M4_END_COMPUTE;
    M4_END_RENDER;
    assert(ok && scratch_used <= scratch_bytes && indirect_seen == indirect && tlab_used <= tlab_bytes);
    gc_close(0);
}
OBJC
    cat <<'OBJC'
// ---- the older queues of Metal 3 ----
#define ALL_RENDER (MTLRenderStageVertex | MTLRenderStageFragment | MTLRenderStageObject | MTLRenderStageMesh)
#define ENC_LABEL(encoder, kind)
static struct times { u64 pipe, last_pipe; uint32_t pipes, tx, ty, tz, gx, gy, gz, calls, kind; } gt_rec[1], *gt_cur;
static id gt_sb;                                                     // nobody measures
static int gt_n;
@interface Mark : NSObject @property id sampleBuffer; @property NSUInteger startOfEncoderSampleIndex, endOfEncoderSampleIndex; @end
@implementation Mark @end
@interface Measured : NSObject @property MTLDispatchType dispatchType; @property (readonly) NSArray<Mark *> *sampleBufferAttachments; + (instancetype)computePassDescriptor; @end
@implementation Measured + (instancetype)computePassDescriptor { return [self new]; } @end
#define MTLComputePassDescriptor Measured
enum { GT_MAX = 1 };
#define GT_PRE() ((void)0)
static _Atomic u64 enc_blit;
#define conc_n 0
#define conc_pipe(p) 0
#define FLUSH_PRE_MFX() do { END_COMPUTE END_BLIT END_RENDER [commands endCommandBuffer]; commands = [Order new]; } while (0)
OBJC
    part '#define RESET_COMPUTE_CACHE()' '#define END_ACCEL if' 1
    cat <<'OBJC'
static void submit_old(void)
{
    struct { u64 words; } args = { words }, *const a = &args;
    const int direct_ind_c = set.direct, serial_compute = set.serial, stats_on = 1;
OBJC
    part '        u64 indirect = 0, scratch_bytes = 16, tlab_bytes = 0;' '        if (rt_scratch_bytes) {' 1
    cat <<'OBJC'
    assert(scratch_bytes <= scratch_is->size && tlab_bytes <= tlab_is->size);
    Buffer *const scratch = scratch_is, *const tlab = tlab_is;
    uint8_t *const tlab_ptr = tlab->bytes;
    u64 clamped[64] = { 0 }, *const clamped_at = clamped, scratch_used = 16, indirect_seen = 0, ind_row_end = 0, tlab_used = 0, cur_cpipe = 0, cur_ch0 = 0, cur_ch1 = 0, cur_ctlab = 0, cur_rpipe = 0, cur_rdstate = 0, cur_rh[10], cur_rtlab[10],
        pass_w = 0, pass_h = 0, fp_rp = 0;
    const u64 tlab_cap = tlab_bytes / 2;                             // so that some constants are given as bytes
    Encoder *compute = nil, *blit = nil, *render = nil;
    Order *commands = [Order new];
    int ok = 1, compute_dirty = 0, compute_conc = 0, want_conc = 0, compute_wrote_since_enc = 0, ind_c_saw_barrier = 0, enc_is_decode = 0, render_dirty = 0, rect_expanded_next = 0, cur_has_raster = 0, cur_has_blend = 0, cur_has_sref = 0;
    for (u64 at = 0; ok && at < words;) {
        const u64 header = w[at], kind = header & 0xffff, len = header >> 16 & 0xffff, *const o = w + at + 1;
        cmd = cmd_at[at];
        switch (kind) {
OBJC
    part '            case K_INDIRECT: {' '                if (!render) { ok = 0; break; }' 2 | ours
    echo '                ok = 0; break;'
    echo '            }'
    part '            case K_DISPATCH:' '            case K_KEEP_WORLD:' 2 | ours
    part '            case K_DRAIN: {' '            case K_RT_SIZE: {' 2 | ours
    cat <<'OBJC'
            case K_COPY: BLIT [blit copies]; break;
            case K_PASS: END_COMPUTE END_BLIT END_RENDER render = [commands computeCommandEncoder]; [render waitForFence:fence]; break;
            default: ok = 0;
        }
        at += len;
    }
    END_COMPUTE END_BLIT END_RENDER
    assert(ok && scratch_used <= scratch_bytes && indirect_seen == indirect && tlab_used <= tlab_bytes);
}
// ---- the submissions ----
static uint32_t dice = 11;
static uint32_t any(uint32_t below) { dice = dice * 1664525 + 1013904223; return (dice >> 8) % below; }
static void add(u64 kind, u64 len) { assert(words + len < sizeof w / sizeof *w); memset(w + words, 0, len * sizeof *w); w[words] = len << 16 | kind; cmd_at[words] = cmds; words += len; }
static int rays_too, told_too;                                       // more programs that trace rays; many calls, and only one program with rays among them
static struct cmd *next(int kind) { struct cmd *const c = &title[cmds]; *c = (struct cmd){ .kind = kind, .place = -1 }; c->program = 1 + (int)any(any(3) ? 4 : 60); if (rays_too && !any(told_too ? 12 : 3)) c->program = 40 + (int)any(told_too ? 1 : 3); return c; }
static void needs(struct cmd *c)
{
    for (int i = 0; i < 2; i++) c->heap[i] = (int)any(4);
    c->length = any(4) ? 4 * (1 + any(12)) : 0;
    for (u64 i = 0; i < c->length; i++) c->constants[i] = (uint8_t)(any(3) ? 1 : any(256));             // often those of another one, which are not written again
}
static int garbage_too, zero_too;                                    // what may be written
static int counted_too;                                              // calls with a second number that says whether they run at all: those the GPU has always looked at first
static void number(uint32_t g[3])
{
    g[0] = 1 + any(any(2) ? 60 : 60000); g[1] = 1 + any(3); g[2] = any(4) ? 1 : 4;
    if (zero_too && !any(6)) g[any(3)] = 0;
    if (garbage_too && !any(3)) for (int i = 0; i < 3; i++) g[i] = 2415919104u + any(1000);
}
static void barrier(int bits)                                        // of the title's. 32: only for pixels, 35 to 37: what WINMAC_M4_VIS_ALIAS=2 and 3 go by
{
    add(K_BARRIER, 2);
    for (int i = 35; i < 38; i++) if (!any(i == 36 ? 2 : 8)) w[words - 2] |= 1ull << i;
    if (bits && !any(8)) w[words - 2] |= 1ull << 32;
    (void)next(2);
    cmds++;
}
static void dispatch(void)
{
    struct cmd *const c = next(0);
    needs(c);
    c->place = any(3) ? (int)any(8) : -1;
    number(c->g);
    add(K_DISPATCH, 12);
    u64 *const o = w + words - 11;
    o[0] = H(pipe_of[c->program]); o[1] = c->heap[0] ? H(heap[c->heap[0]]) : 0; o[2] = c->heap[1] ? H(heap[c->heap[1]]) : 0; o[3] = (u64)(uintptr_t)c->constants; o[4] = c->length;
    o[5] = o[6] = o[7] = 1; o[8] = 8; o[9] = 4; o[10] = 2 | (u64)any(2) << 32 | (u64)!any(8) << 33;
    cmds++;
    if (c->place >= 0) barrier(0);                                   // the title has one behind each number that it writes
}
static void told(int wait)
{
    struct cmd *const c = next(1);
    needs(c);
    c->place = (int)any(8);
    c->wait = wait;
    add(K_INDIRECT, 17);
    u64 *const o = w + words - 16;
    o[0] = 2; o[1] = H(numbers_is); o[2] = 12 * (u64)c->place; o[3] = 12; o[4] = 1; o[7] = 65535;
    o[8] = H(pipe_of[c->program]); o[9] = c->heap[0] ? H(heap[c->heap[0]]) : 0; o[10] = c->heap[1] ? H(heap[c->heap[1]]) : 0; o[11] = (u64)(uintptr_t)c->constants; o[12] = c->length;
    o[13] = 8; o[14] = 4; o[15] = 2 | (u64)any(2) << 32 | (u64)!any(8) << 33;
    if ((c->counted = counted_too && !any(4))) { o[5] = o[1]; o[6] = 12 * (NUMBERS - 1); }
    cmds++;
}
static void make(void)
{
    words = 0; cmds = 0;
    const int n = 3 + (int)any(MOST - 6);
    while (cmds < n) switch (told_too && any(2) ? 3 : any(12)) {
        case 0: case 1: case 2: dispatch(); break;
        case 3: case 4: case 5: told(0); break;
        case 6: case 7: case 8: barrier(1); break;
        case 9: { const int wait = (int)any(2); add(K_DRAIN, 2); w[words - 1] = (u64)wait; next(3); cmds++; told(wait); break; }
        case 10: add(K_COPY, 2); next(4); cmds++; break;
        case 11: if (!any(3)) { add(K_PASS, 2); next(5); cmds++; }
    }
}
// ---- one submission, with the check or without it ----
struct result { char *book; typeof(count) count; double ran[64]; struct work work[sizeof work / sizeof *work]; int works, looked; };
static void run(struct result *r, int older, int check, uint32_t before[NUMBERS][3])
{
    set.check = check;
    memcpy(numbers, before, NUMBERS * 12);
    clock_is += 60000000000ull;
    m4_arg_c = table_is = older ? nil : [Table new];
    memset(m4_tbl_addr, 0, sizeof m4_tbl_addr);
    memset(scratch_is->bytes, 0, scratch_is->size);
    memset(ran, 0, sizeof ran); memset(&count, 0, sizeof count); memset(all_before, 0, sizeof all_before);
    works = over = encoders = looks_n = looked = 0; written = 0; cpu_before = 0; note("");
    m4_fence = [Fence new]; m4_fence->name = 'f'; m4_fence_comp = [Fence new]; m4_fence_comp->name = 'c'; m4_fence_as = [Fence new]; m4_fence_as->name = 's'; fence = [Fence new]; fence->name = 'o';
    m4_ind_fence = set.fence ? [Fence new] : nil; if (m4_ind_fence) m4_ind_fence->name = 'i';
    for (int i = 0; i < 2; i++) { m4_fence_r[i] = [Fence new]; m4_fence_r[i]->name = (char)('0' + i); }
    if (older) submit_old(); else submit_new();
    gpu_runs();
    free(r->book);
    r->book = strdup(book); r->count = count; r->works = works; r->looked = looked;
    memcpy(r->ran, ran, sizeof ran); memcpy(r->work, work, (size_t)works * sizeof *work);
}
// Whose bytes the command `c` may use through another address than they were written through, by what the title has recorded: all that comes before the last command that says so, or that does not deny it. With
// WINMAC_M4_VIS_ALIAS=1 every barrier has the option, so all of it. (A barrier between two others may have it as well, where one was still due. That is more than anybody asks for.)
static u64 needed(int c)
{
    if (set.alias < 2) return ~0ull;
    u64 all = 0;
    for (u64 at = 0; at < words; at += w[at] >> 16 & 0xffff) {
        const int i = cmd_at[at], kind = (int)(w[at] & 0xffff);
        if (i > c) break;
        const int own = set.alias == 3 ? va_fremd(w + at) : !va_spiel((u64)kind);
        if (own || (set.alias == 3 ? va_vorbei(w, at, at + 1) : kind == K_BARRIER && !(w[at] >> 35 & 1))) all = (1ull << i) - 1;
        if (own && i < c) all = (2ull << i) - 1;
    }
    return all;
}
static const struct work *of(const struct result *r, int c) { for (int i = 0; i < r->works; i++) if (r->work[i].cmd == c && r->work[i].what != LOOKS && r->work[i].what != CALLS) return &r->work[i]; return NULL; }
static struct result a, b;
static int round_is, older_is;
#define HOLDS(what) do { if (!(what)) { printf("line %d: %s does not hold: %s, submission %d, command %d\n", __LINE__, #what, older_is ? "Metal 3" : "Metal 4", round_is, c); if (getenv("BOOK")) printf("without:\n%swith:\n%s", a.book, b.book); return 1; } } while (0)

// Every submission twice: the processor waits where the stream says so, and the bridge waits there. What the encoders are told is the same but for the number behind such a wait: the call goes to a place of the
// bridge's for it, which has it by then. Everything comes behind all that it came behind, and as much runs.
static int held(void)
{
    int waits = 0, nothing = 0, calls = 0;
    for (round_is = 0; round_is < 30000; round_is++) {
        int c = -1;
        set = (typeof(set)){ .alias = (int)any(4), .queue = !any(6), .fence = !!any(6), .narrow = (int)any(2), .lazy = (int)any(2), .serial = (int)any(4), .direct = 1 + !any(4), .rays = any(2) ? (int)any(9) : 0, .early = (int)any(2), .fast = (int)any(2),
                             .hoist = (int)any(2), .through = 1 };
        set.needs = set.alias != 3 || any(2);
        garbage_too = zero_too = round_is % 3 != 0;
        counted_too = !any(5);
        uint32_t before[NUMBERS][3];
        for (int i = 0; i < NUMBERS; i++) number(before[i]);
        before[NUMBERS - 1][0] = any(4) ? 1 : 0;
        make();
        const int check = (int)any(3);
        set.held = 0; run(&a, 0, check, before);
        set.held = 1; run(&b, 0, check, before);
        // The two that differ: a program behind the wait of the processor may be given its number, or run nothing at all, and has then no command of its own.
        HOLDS(a.count.encoders == b.count.encoders && a.count.waits == b.count.waits && a.count.updates == b.count.updates && a.count.barriers == b.count.barriers);
        for (c = 0; c < cmds; c++) {
            const struct work *const was = of(&a, c), *const is = of(&b, c);
            HOLDS(is || !was);
            HOLDS(a.ran[c] == b.ran[c]);
            if (!is) continue;
            const int one = title[c].kind == 1 && title[c].wait && !title[c].counted && check;
            if (one) {
                HOLDS(is->what == TOLD && is->at >= tlab_is.gpuAddress && is->at < tlab_is.gpuAddress + tlab_is->size && (!was || was->what == GIVEN));
                waits++; nothing += !was;
            } else HOLDS(was && was->what == is->what && was->at == is->at);
            if (was) { HOLDS(!(was->before & ~is->before)); HOLDS(!(was->seen & ~is->seen)); HOLDS(!memcmp(was->g, is->g, sizeof was->g)); }
        }
        for (int i = 0; i < b.works; i++) calls += b.work[i].what == CALLS;
    }
    const int c = 0;
    HOLDS(waits > 8000 && nothing > 1000 && calls == waits);
    printf("ok, the bridge waits: %d calls behind a wait take their number from a place of the bridge's, %d of them run nothing. The encoders are told the same as when the processor waits\n", waits, nothing);
    return 0;
}

// Every submission four times: with 5, 7, 6 and 8. All that a command came behind with 5 it still comes behind with 7, whatever stands between the two and whether the title has asked for it or not, and what it saw
// with the option it still sees. 6 begins an encoder ahead of the barriers of its first program with rays, so one that nobody asked for can be gone further back: there only what the title asks for has to hold. 8 parts at more places, and there it is the same.
static int ways(void)
{
    u64 pairs = 0, saw = 0, more = 0;
    int parted = 0, fewer = 0, longer = 0;
    for (round_is = 0; round_is < 60000; round_is++) {
        int c = -1;
        // Every other one as an M3 or M4 has it in the game, the rest with anything that a switch can say
        set = round_is % 2 ? (typeof(set)){ .alias = 3, .fence = 1, .lazy = 1, .direct = 1, .through = 1, .fast = 1 }
                           : (typeof(set)){ .alias = (int)any(4), .queue = !any(6), .fence = !!any(6), .narrow = (int)any(2), .lazy = (int)any(2), .direct = 1 + !any(4), .fast = (int)any(2), .through = any(8) ? 1 : 2 * (int)any(2) };
        set.serial = (int)any(4); set.early = (int)any(2); set.hoist = (int)any(2);
        set.needs = set.alias != 3 || any(2);
        rays_too = 1; told_too = !any(3);
        uint32_t before[NUMBERS][3];
        for (int i = 0; i < NUMBERS; i++) number(before[i]);
        make();
        const int check = round_is % 4 / 2 * 2;
        set.rays = 5; run(&a, 0, check, before);
        set.rays = 7; run(&b, 0, check, before);
        const u64 with_7 = b.count.encoders;
        parted += with_7 > a.count.encoders;
        for (c = 0; c < cmds; c++) {
            const struct work *const was = of(&a, c), *const is = of(&b, c);
            HOLDS(!was == !is);
            if (!was) continue;
            HOLDS(!(was->before & ~is->before));
            HOLDS(!(was->seen & ~is->seen));
            pairs += (u64)__builtin_popcountll(was->before); saw += (u64)__builtin_popcountll(was->seen); more += (u64)__builtin_popcountll(is->before & ~was->before);
        }
        u64 with[2];
        for (int more_ways = 0; more_ways < 2; more_ways++) {
            set.rays = 6 + 2 * more_ways; run(&b, 0, check, before);
            with[more_ways] = b.count.encoders;
            for (c = 0; c < cmds; c++) {
                const struct work *const was = of(&a, c), *const is = of(&b, c);
                HOLDS(!was == !is);
                if (!was) continue;
                u64 row = 0;
                for (int i = c - 1; i >= 0 && title[i].kind < 2; i--) row |= 1ull << i;
                HOLDS(!(was->before & ~row & ~is->before));
                HOLDS(!(was->seen & ~row & needed(c) & ~is->seen));
            }
        }
        HOLDS(with[1] >= with[0]);
        fewer += with_7 < with[0];
        longer += with[1] > with[0];
    }
    const int c = 0;
    HOLDS(pairs > 100000 && more > 5000 && parted > 10000 && fewer > 1000 && longer > 1000);
    printf("ok, WINMAC_M4_RAY_START=7: %llu pairs of commands that had waited for each other with 5 still do, and so do %llu with the option. %llu more wait. It parts something in %d submissions of 60000, and less than 6 in %d\n", pairs, saw,
           more, parted, fewer);
    printf("ok, WINMAC_M4_RAY_START=8: all that the title asks for with 5 still waits, as with 6. In %d of the submissions it has more passes than 6\n", longer);
    return 0;
}

int main(int parts, char **part)
{
    freopen("/dev/null", "w", stderr);
    numbers_is = buffer(12 * NUMBERS); numbers = (uint32_t (*)[3])numbers_is->bytes;
    tlab_is = buffer(1 << 16); scratch_is = buffer(1 << 16);
    for (int i = 1; i < 4; i++) heap[i] = buffer(64);
    for (int i = 0; i < 64; i++) { pipe_of[i] = [Pipe new]; pipe_of[i]->number = i; }
    for (int i = 0; i < 2; i++) { looking[i] = [Pipe new]; looking[i]->number = -1 - i; }
    m4_drain_event = [Event new];
    m4_cut_event = [Event new];
    (void)ir_waits; (void)gk_on_by_itself;
    if (parts > 1 && !strcmp(part[1], "held")) return held();
    if (parts > 1 && !strcmp(part[1], "ways")) return ways();
    for (older_is = 0; older_is < 2; older_is++) {
        typeof(count) without = { 0 }, with = { 0 }, more[2] = { { 0 } };
        int same = 0, known = 0, looks = 0, left_out = 0, pairs = 0, missed = 0, plain;
        for (round_is = 0; round_is < 30000; round_is++) {
            int c = -1;
            plain = round_is % 3 == 0;
            garbage_too = zero_too = !plain;
            set = (typeof(set)){ .alias = (int)any(4), .queue = !any(6), .fence = !!any(6), .narrow = (int)any(2), .lazy = (int)any(2), .serial = (int)any(4), .direct = 1 + !any(4), .rays = any(2) ? (int)any(9) : 0, .early = (int)any(2), .fast = (int)any(2),
                                 .hoist = (int)any(2), .through = any(8) ? 1 : 2 * (int)any(2) };
            set.needs = set.alias != 3 || any(2);
            uint32_t before[NUMBERS][3];
            for (int i = 0; i < NUMBERS; i++) number(before[i]);
            before[NUMBERS - 1][0] = any(4) ? 1 : 0;
            counted_too = !any(5);
            make();
            run(&a, older_is, 0, before);
            run(&b, older_is, 2, before);
            HOLDS(!a.looked);
            const int all_through = older_is || set.through;
            if (plain && all_through) {
                // Every number can be meant: word for word the same.
                HOLDS(!strcmp(a.book, b.book) && a.works == b.works && !b.looked);
                same++;
                without.encoders += a.count.encoders; without.waits += a.count.waits; without.updates += a.count.updates; without.barriers += a.count.barriers; without.orders += a.count.orders;
                with.encoders += b.count.encoders; with.waits += b.count.waits; with.updates += b.count.updates; with.barriers += b.count.barriers; with.orders += b.count.orders;
            } else {
                more[0].encoders += a.count.encoders; more[0].waits += a.count.waits; more[0].barriers += a.count.barriers; more[1].encoders += b.count.encoders; more[1].waits += b.count.waits; more[1].barriers += b.count.barriers;
            }
            u64 there = 0;                                           // what runs with the check, too
            for (int i = 0; i < b.works; i++) if (b.work[i].what != LOOKS) there |= b.work[i].bit;
            for (c = 0; c < cmds; c++) {
                const struct work *const was = of(&a, c), *const is = of(&b, c);
                HOLDS(!!was == (title[c].kind == 0 || title[c].kind == 1 || title[c].kind == 4));
                if (!was) continue;
                const int nonsense = a.ran[c] > 1 << 20;
                if (title[c].kind == 1) {
                    // Behind a wait that has ended the GPU never goes to memory for the number.
                    if (title[c].counted) HOLDS(was->what == TOLD && !nonsense);
                    else if (title[c].wait && all_through) { HOLDS(is ? is->what == GIVEN && !nonsense : nonsense || !a.ran[c]); known += is != NULL; left_out += !is; }
                    if (title[c].counted || !title[c].wait || !all_through) HOLDS(is && is->what == TOLD);
                    HOLDS(nonsense ? !b.ran[c] || (b.ran[c] == a.ran[c] && !title[c].wait) : a.ran[c] == b.ran[c]);
                    if (is && !nonsense && a.ran[c]) HOLDS(!memcmp(was->g, is->g, sizeof was->g));       // in each direction
                    missed += nonsense && b.ran[c];
                }
                if (!is) continue;
                // Inside a row the title asks for no order, and what the bridge adds of its own accord can be elsewhere: ray-start.h has a barrier ahead of a program that traces rays only where the last one had
                // the option, WINMAC_M4_VIS_ALIAS=3 an additional one only where one without the option came before, two calls that need none between them have one if there is a third (early), and on the
                // older queues WINMAC_METAL_DIRECT_INDIRECT_COMPUTE=2 begins an encoder for the sake of a number, which such a call does not need. One of a call with a count can come for an earlier call already.
                // With the other settings it holds inside a row as well.
                u64 row = 0;
                if (counted_too || (older_is ? set.direct == 2 : set.rays || set.early || set.alias == 3)) for (int i = c - 1; i >= 0 && title[i].kind < 2; i--) row |= 1ull << i;
                HOLDS(!((was->before & there & ~row) & ~is->before));
                HOLDS(!((was->seen & there & ~row & needed(c)) & ~is->seen));
                pairs += __builtin_popcountll(was->before & there);
                if (is->what != TOLD || is->at < scratch_is.gpuAddress || is->at >= scratch_is.gpuAddress + scratch_is->size) continue;
                // It was looked at first: ahead of the encoder that the call is in, at this call or an earlier one of its row (dispatches with nothing between them: none can tell another one how much to run,
                // and with WINMAC_METAL_DIRECT_INDIRECT_COMPUTE=0 a whole row is always looked at together), and behind all from before that place that the call had waited for.
                const struct work *const by = &b.work[((const uint32_t *)(is->at - AWAY))[3] - 1];
                HOLDS(by->what == LOOKS && by < is && by->encoder != is->encoder && is->before & by->bit && by->cmd <= c);
                for (int i = by->cmd; i < c; i++) HOLDS(title[i].kind < 2);
                const u64 ahead = (1ull << by->cmd) - 1;
                HOLDS(!((was->before & there & ahead) & ~by->before));
                HOLDS(!((was->seen & there & ahead & needed(c)) & ~by->seen));
                looks++;
            }
        }
        const int c = 0;
        HOLDS(same > 8000 && known > 8000 && looks > 8000 && left_out > 1000 && pairs > 100000 && missed > 100);
        printf("ok, %s: in %d submissions whose numbers can all be meant the GPU is told the same with the check and without it: %llu encoders, %llu waits for a fence, %llu updates of one, %llu barriers, %llu orders\n",
               older_is ? "Metal 3" : "Metal 4", same, with.encoders, with.waits, with.updates, with.barriers, with.orders);
        printf("ok, %s: with garbage among them %d pairs of commands that had waited for each other still do. %d numbers were looked at on the GPU, %d calls behind a wait ran nothing. Encoders %llu, before %llu, waits for a fence %llu, "
               "before %llu, barriers %llu, before %llu\n", older_is ? "Metal 3" : "Metal 4", pairs, looks, left_out, more[1].encoders, more[0].encoders, more[1].waits, more[0].waits, more[1].barriers, more[0].barriers);
    }
    return 0;
}
OBJC
} > "$tmp/check.m"
xcrun clang -fobjc-arc -Wall -Wextra -Werror -Wno-unused-parameter -Wno-unused-function -Wno-unused-variable -Wno-unused-but-set-variable -Wno-objc-property-synthesis -Wno-unguarded-availability-new -Wno-missing-field-initializers -Wno-sign-compare \
    -O1 -framework Foundation "$tmp/check.m" -o "$tmp/check"
unset WINMAC_M4_GROUP_CHECK
"$tmp/check"
"$tmp/check" ways
"$tmp/check" held
