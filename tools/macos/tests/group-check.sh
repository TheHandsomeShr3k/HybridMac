#!/bin/sh
# Garbage where memory tells a program how many groups to run does not reach the GPU as it stands there (tools/metal/bridge/group-check.h), on both ways to the GPU: the bridge's own text with made-up
# submissions, and a made-up GPU that runs what it gets in its order, reads the numbers when a call begins, and says how much each program ran. No GPU is asked for anything.
# Also where the bridge waits instead of the processor (WINMAC_M4_K_DRAIN_EVENT=1, "ahead" of WINMAC_M4_TRIAL): the same garbage runs nothing, and all else runs as it does behind a wait of the processor.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
bridge="$root/tools/macos/metal-bridge.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-group-check.XXXXXX")"
trap 'rm -f "$tmp/check.m" "$tmp/check"; rmdir "$tmp"' EXIT

# part FROM TO WHICH: the lines from the WHICH-th one that begins with FROM up to the first behind it that begins with TO, without that one
part() {
    awk -v from="$1" -v to="$2" -v which="$3" 'index($0, from) == 1 && ++n == which { on = 1; print; next } on && index($0, to) == 1 { exit } on' "$bridge"
}
{
    cat <<'OBJC'
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <assert.h>
#include <errno.h>
#include <mach/mach.h>
#include <mach/mach_vm.h>
#include <stdatomic.h>
#include <sys/mman.h>
#include <sys/uio.h>
#include <time.h>
typedef unsigned long long u64;
static u64 clock_is = 1000000000ull, real_clock;                    // ns
static u64 now_ns(void) { return real_clock ? clock_gettime_nsec_np(CLOCK_UPTIME_RAW) : clock_is; }
static _Atomic u64 tm_bild = 100;
static u64 m4_ph_get(u64 h) { return h > 9000 ? 0 : 0xa000000000000000ull + h; }
static char said[1 << 16];
static void hf_sag(const char *form, ...)
{
    va_list l;
    va_start(l, form);
    const size_t at = strlen(said);
    vsnprintf(said + at, sizeof said - at, form, l);
    va_end(l);
}
enum { OP_COMPUTE, OP_DRAW, OP_KINDS, OP_ORDERS = 64, OP_MOST = 2048, PL_PARTED = 16 };
struct op_list { uint32_t n; u64 program[OP_MOST]; };
static struct op_list op_open, op_orders[OP_ORDERS][OP_KINDS];
// The made-up memory of the title. 1: a buffer of 4096 numbers, 2: one that is gone for the processor, 3: one the processor never sees.
enum { NUMBERS = 4096, AWAY = 1ull << 40 };                          // AWAY: how far the GPU's addresses are from the processor's
@interface Buffer : NSObject { @public uint8_t *bytes; u64 size; } @property (readonly) void *contents; @property (readonly) u64 gpuAddress; @end
@implementation Buffer - (void *)contents { return bytes; } - (u64)gpuAddress { return (u64)bytes + AWAY; } @end
static Buffer *buffers[4];
static uint32_t *numbers, gone_is[3];                               // gone_is: what the GPU still finds in buffer 2
#define OBJ(h) (buffers[h])
static u64 asked;
static u64 m4_bmeta_lookup(u64 h, u64 *len) { asked = h; if (len) *len = buffers[h]->size; return buffers[h].gpuAddress; }
static const uint8_t *m4_bmeta_cpu(u64 h) { assert(h == asked); return h == 3 ? NULL : buffers[h]->bytes; }
static int resident = 1;
static int gk_resident(u64 h) { (void)h; return resident; }
static int pipe_full, pipe_upset;                                    // a pipe that takes no more than so many numbers; one that answers a read with a signal (1, once) or an error (2)
static ssize_t pipe_takes(int fd, const struct iovec *v, int n) { return writev(fd, v, pipe_full && n > pipe_full ? pipe_full : n); }
static ssize_t pipe_gives(int fd, void *to, size_t n)
{
    if (pipe_upset) { errno = pipe_upset == 1 ? EINTR : EIO; if (pipe_upset == 1) pipe_upset = 0; return -1; }
    return read(fd, to, n);
}
static int alone;                                                    // numbers that were read by themselves
#define writev pipe_takes
#define read(fd, to, n) pipe_gives(fd, to, n)
#define mach_vm_read_overwrite(...) (alone++, mach_vm_read_overwrite(__VA_ARGS__))
OBJC
    sed -n '/^enum {$/,/^};$/{/K_DISPATCH = 1,/,/^};$/p;}' "$bridge" | sed '1s/^/enum { /'
    sed -n '/^enum { WIRE_COUNT, /p' "$root/tools/metal/bridge/wire-overlay.h"
    sed -n '/^struct clamp_job {/,/^};/p' "$bridge"
    cat <<'OBJC'
static int held_is;                                                  // who waits: 0 the processor; the bridge, 1 with "ahead" of the trial, 2 with WINMAC_M4_K_DRAIN_EVENT=1
static int gate_is = 2;                                              // WINMAC_M4_HANDOFF_GATE
enum { TR_AHEAD = 131072 };
#define rs_bits (held_is == 1 ? (unsigned)TR_AHEAD : 0u)
static int hg_mode(void) { return gate_is; }
static int m4_k_drain_event_on(void) { return held_is == 2; }
static id m4_queue, m4_cut_event;
static int m4_cut_there(void) { return m4_cut_event != nil; }
static void hg_call(id queue, id event, u64 value, void (*call)(void *with, int there), void *with);
OBJC
    cat "$root/tools/metal/bridge/group-counts.h" "$root/tools/metal/bridge/group-check.h" "$root/tools/metal/bridge/indirect-row.h"
    cat <<'OBJC'
#define GL_PROGRAM(p) .vertices = (uint32_t)(u64)(p), ._pad = (uint32_t)((u64)(p) >> 32)
struct ambient_words { uint32_t word[8]; };
struct gl_head { uint32_t rest[24]; };
// ---- the made-up GPU ----
enum { WRITES, LOOKS, TOLD, GIVEN, PARTS, CALLS };
struct work { int what, record; u64 at, program; uint32_t g[3]; struct clamp_job job; void (*call)(void *with, int there); void *with; };
static struct work *work;
static int works, over, room;
static int lost;                                                    // the order fails: nothing that it would have written gets there
static double ran[64];                                              // groups, by program
static int endless, looked, parted, told_n, given_n;
static Buffer *scratch_is;
static int there_is = 1, calls;                                      // whether the GPU is through when a wait of the bridge is over: 0: it ran into its limit; how many steps of the bridge's own there were
static struct work *put(int what)
{
    if (works == room) work = realloc(work, (size_t)(room = room ? 2 * room : 4096) * sizeof *work);
    return memset(&work[works++], 0, sizeof *work), work[works - 1].what = what, &work[works - 1];
}
static const uint32_t *gpu_sees(u64 at) { return at >= buffers[2].gpuAddress && at < buffers[2].gpuAddress + buffers[2]->size ? gone_is : (const uint32_t *)(at - AWAY); }
static void gpu_runs(void)                                          // all it has got
{
    for (; over < works; over++) {
        const struct work *const o = &work[over];
        uint32_t g[3];
        if (o->what == WRITES && !lost) memcpy((void *)(o->at - AWAY), o->g, 12);
        if (o->what == LOOKS) {                                     // clamp_batch, for a dispatch
            memcpy(g, gpu_sees(o->job.in_gpu), 12);
            uint32_t *const d = (uint32_t *)(scratch_is->bytes + o->job.out_off);
            assert(o->job.kind == 2 && o->job.records == 1 && !o->job.counted && o->job.out_off + 20 <= scratch_is->size);
            g[0] = g[0] <= o->job.widest ? g[0] : 65535; g[1] = MIN(g[1], 65535u); g[2] = MIN(g[2], 65535u);
            if ((double)g[0] * g[1] * g[2] > 1 << 20) g[0] = g[1] = g[2] = 0;
            memcpy(d, g, 12);
            looked++;
        }
        if (o->what == PARTS) parted++;
        if (o->what == CALLS) o->call(o->with, 1);                  // all before it is over, and nothing behind it has begun
        if (o->what != TOLD && o->what != GIVEN) continue;
        memcpy(g, o->what == TOLD ? gpu_sees(o->at) : o->g, 12);
        const double groups = (double)g[0] * g[1] * g[2];
        ran[o->program] += groups;
        endless += groups > 1 << 20;
        *(o->what == TOLD ? &told_n : &given_n) += 1;
    }
}
// A step between a wait of the bridge and what comes behind it. If the wait runs into its limit, it is done although the GPU has not run what comes before.
static u64 cut_told, cut_waited;
static void hg_call(id queue, id event, u64 value, void (*call)(void *with, int there), void *with)
{
    (void)queue;
    assert(event && value == cut_told && value == cut_waited && held_is);                                      // behind the wait for this value
    calls++;
    if (!there_is) { call(with, 0); return; }
    struct work *const o = put(CALLS);
    o->call = call; o->with = with;
}
static u64 program_is;
@interface Encoder : NSObject @property (readonly) MTLDispatchType dispatchType; @end
@implementation Encoder
- (MTLDispatchType)dispatchType { return MTLDispatchTypeConcurrent; }
- (void)dispatchThreadgroupsWithIndirectBuffer:(u64)at threadsPerThreadgroup:(MTLSize)t { assert(t.width == 8 && t.height == 4 && t.depth == 2); struct work *const o = put(TOLD); o->at = at; o->program = program_is; }
- (void)dispatchThreadgroupsWithIndirectBuffer:(Buffer *)b indirectBufferOffset:(u64)at threadsPerThreadgroup:(MTLSize)t { [self dispatchThreadgroupsWithIndirectBuffer:b.gpuAddress + at threadsPerThreadgroup:t]; }
- (void)dispatchThreadgroups:(MTLSize)g threadsPerThreadgroup:(MTLSize)t
{
    assert(t.width == 8 && t.height == 4 && t.depth == 2 && g.width && g.height && g.depth);              // Metal wants no zero here
    struct work *const o = put(GIVEN);
    o->g[0] = (uint32_t)g.width; o->g[1] = (uint32_t)g.height; o->g[2] = (uint32_t)g.depth; o->program = program_is;
}
- (void)memoryBarrierWithScope:(MTLBarrierScope)s { (void)s; }
- (void)updateFence:(id)f afterEncoderStages:(MTLStages)s { (void)f; (void)s; }
- (void)waitForFence:(id)f beforeEncoderStages:(MTLStages)s { (void)f; (void)s; }
- (void)setArgumentTable:(id)t { (void)t; }
- (void)endEncoding { }
@end
@interface Order : NSObject @end
@implementation Order - (void)endCommandBuffer { } - (void)beginCommandBufferWithAllocator:(id)a { (void)a; } - (void)waitUntilCompleted { gpu_runs(); }
- (Encoder *)computeCommandEncoder { return [Encoder new]; } @end
@interface Event : NSObject @property (readonly) u64 signaledValue; @end
@implementation Event - (u64)signaledValue { return 0; } @end
static void looks(u64 jobs_off, u64 n) { for (u64 i = 0; i < n; i++) put(LOOKS)->job = ((struct clamp_job *)(scratch_is->bytes + jobs_off))[i]; }
#define dispatch_clamp_batch_m4(ce4, scratch, jobs_off, n, tlab, ptr, used, cap, hoist) looks(jobs_off, n)
#define dispatch_clamp_batch(compute, scratch, jobs_off, n) looks(jobs_off, n)
// ---- what the bridge's text needs around it ----
static int through_is = 1;                                          // how the processor's wait ends
static int hg_drained(id event, u64 value, u64 limit) { (void)event; (void)value; (void)limit; if (through_is) gpu_runs(); return through_is; }
#define hg_waited(event, value, limit) assert(0)
#define hg_tell(queue, event, value) do { if ((event) == m4_cut_event) cut_told = (value); } while (0)
#define hg_wait(queue, event, value) do { if ((event) == m4_cut_event) { cut_waited = (value); assert(cut_told == cut_waited); } } while (0)
static int rays_too;                                                 // waits that take in the second queue
#define nq_haupt_wartet() (void)(rays_too++)
#define dc_waited(ns) (void)(ns)
static uint32_t m4_cb_bb_ring;
struct bb { u64 pres_val, pres_done_val, q4_pres_waited, words; int is_split, n_comp_enc, n_ind_split; };
static struct bb m4_cb_bb[64];
static u64 m4_pres_val, m4_pres_done_val, m4_q4_pres_waited, m4_drain_val, m4_cut_val, m4_pres_inflight_ov, m4_pres_inflight_ov_parent;
static Event *m4_drain_event, *m4_pres_done_event;
static id device;
static _Atomic u64 m4_cb_split_sync_n, m4_cb_split_cut_n, m4_cb_split_cut_ev_n, ind_clamp_batches, enc_compute;
static struct { int waits; } pl_none;
#define op_close(place) do { op_orders[place][OP_COMPUTE] = op_open; op_open.n = 0; } while (0)
#define fm_close(place) (void)(place)
#define sb_close(place) (void)(place)
#define GL_CLOSE(place) (void)(place)
#define m4_cb_split_diag_on() 0
#define m4_prof_acquire() -1
#define M4_PROF_OFF -1
#define m4_commit_cb(...) do { } while (0)
#define m4_acquire_pair(al, cb) do { *(al) = nil; *(cb) = [Order new]; } while (0)
#define M4_END_RENDER do { } while (0)
#define M4_TBDR_RESET() do { } while (0)
#define M4_END_COMPUTE do { ce4 = nil; m4_c_dirty = 0; } while (0)
#define M4_COMPUTE do { if (!ce4) ce4 = [Encoder new]; } while (0)
#define M4_IND_SPLIT() do { put(PARTS); m4_c_dirty = 0; } while (0)
#define M4_C_BARRIER(before) do { (void)(before); m4_c_dirty = 0; } while (0)
#define M4_COMP_STAGES (MTLStageDispatch | MTLStageBlit | MTLStageAccelerationStructure)
#define M4_RESET_COMPUTE_CACHE() do { } while (0)
#define VA_MEHRERE(end) (void)(end)
#define RS_FRESH() do { } while (0)
#define m4_compute_stages(some) (some)
#define m4_bb_counts(b, kind) 0
#define pl_begin(kind, so_far) (&pl_none)
#define hd_told(at, o, bb, slot, cut) (hd_n++, hd_cut = (const void *)(cut))
#define FLUSH_PRE_MFX() do { commands = [Order new]; } while (0)
#define END_COMPUTE do { compute = nil; put(PARTS); } while (0);
#define COMPUTE if (!compute) compute = [Encoder new];
enum { M4_WAVE_NONE };
static int hd_is = 1, hd_n, noted;                                  // calls the dump of a hang knows; numbers the list of the order has (group-counts.h)
static const uint32_t *hd_cut;                                      // what the last one of them was given after a check, NULL: the title's
static u64 w[1 << 17], words;
static struct { int place; uint32_t g[3]; } writes[64];             // what a program writes that is not told anything
static int drains, scratch_most;
static u64 m4_cur_tlab_gpu;
OBJC
    sed -n '/^static inline MTLGPUAddress m4_tlab_push(/,/^}/p' "$bridge" | sed 's/__unsafe_unretained id<MTLBuffer>/Buffer */'
    # The walk through the stream ahead of the first command, and the two commands, once for each way
    echo 'static void submit_new(int direct_ind_c)'
    echo '{'
    echo '    struct { u64 words; } args = { words }, *a = &args; const int ind_limit = 0; const u64 clamp_head = 16;'
    part '        u64 indirect = 0, scratch_bytes = clamp_head' '        u64 done_serial = ' 1
    cat <<'OBJC'
    scratch_is = [Buffer new]; scratch_is->size = scratch_bytes; scratch_is->bytes = calloc(1, scratch_bytes);
    Buffer *const scratch = scratch_is; const u64 scratch_gpu = scratch.gpuAddress;
    u64 *const clamped_at = calloc(indirect + 1, sizeof *clamped_at), scratch_used = clamp_head, indirect_seen = 0, ind_row_end = 0, tlab_used = 0, tlab_cap = tlab_bytes;
    Buffer *const tlab = [Buffer new]; tlab->size = tlab_cap; tlab->bytes = calloc(1, tlab_cap + 1); uint8_t *tlab_ptr = tlab->bytes;
    Encoder *ce4 = nil; Order *m4_cb = [Order new]; id m4_al = nil, rt_scratch = nil, cb_retain = nil, m4_ind_fence = nil, m4_arg_c = nil; struct bb bb = { 0 };
    int ok = 1, m4_r_comp_synced = 0, prof_slot = -1, prof_mode = 0, cb_had_fsr4 = 0, clamp_hoist = 0, use_qbar = 0; MTLStages m4_c_dirty = 0, m4_c_used = 0; uint32_t prof_c_ops = 0, prof_c_other = 0;
    int m4_as_seen_n, m4_as_read_n, m4_rt_sz_n, m4_as_blas_dirty, m4_as_tlas_dirty, m4_as_tlas_src_n, m4_bw_n, m4_br_n, m4_rtp_wn, m4_rtp_rn, m4_uav_wn, cur_uav_clr_mode, m4_c_wave_kind; u64 m4_bw_bloom, m4_br_bloom;
    for (u64 at = 0; at < words;) {
        const u64 kind = w[at] & 0xffff, len = w[at] >> 16 & 0xffff, *o = w + at + 1;
        switch (kind) {
        case K_DISPATCH: {
            struct work *const p = put(WRITES);
            p->at = buffers[1].gpuAddress + 12 * (u64)writes[o[0]].place; memcpy(p->g, writes[o[0]].g, 12);
            op_open.program[op_open.n++ % OP_MOST] = o[0]; m4_c_dirty |= MTLStageDispatch; break;
        }
        case K_INDIRECT: {
            const u64 k = indirect_seen++, records = o[4], ind_tz = o[15] & 0xffffffffull; u64 off = ~0ull; program_is = o[8]; op_open.program[op_open.n++ % OP_MOST] = o[8];
            M4_COMPUTE;
OBJC
    part '                    const int row_first = ir_first(' '                    if (stats_on)' 1
    echo '            (void)row_first;'
    part '                    if (hd_is > 0 && told != GK_NOTHING) hd_told(at' '                    m4_c_last_no_auto = ' 1
    echo '            m4_c_dirty |= MTLStageDispatch; break;'
    echo '        }'
    part '            case K_DRAIN: {' '            case K_RT_SIZE: {' 1
    cat <<'OBJC'
        }
        assert(ok);
        at += len;
    }
    assert(scratch_used <= scratch_bytes && indirect_seen == indirect);
    scratch_most = (int)scratch_used;
    noted = (int)gc_open.all; gc_close(0);
    free(clamped_at);
    (void)m4_r_comp_synced; (void)tlab; (void)rt_scratch; (void)tlab_ptr; (void)tlab_used; (void)tlab_cap; (void)clamp_hoist; (void)m4_c_used; (void)prof_c_ops; (void)prof_c_other; (void)cb_retain; (void)m4_arg_c;
    (void)tlab_bytes; (void)rect_expands; (void)rect_scratch_bytes; (void)rt_scratch_bytes; (void)rt_scratch_one; (void)rt_scratch_serial_slot; (void)m4_as_seen_n; (void)m4_as_read_n; (void)m4_rt_sz_n;
    (void)m4_as_blas_dirty; (void)m4_as_tlas_dirty; (void)m4_as_tlas_src_n; (void)m4_bw_n; (void)m4_br_n; (void)m4_rtp_wn; (void)m4_rtp_rn; (void)m4_uav_wn; (void)cur_uav_clr_mode; (void)m4_c_wave_kind;
    (void)m4_bw_bloom; (void)m4_br_bloom; (void)cb_had_fsr4; (void)use_qbar; (void)m4_ind_fence; (void)m4_c_dirty;
}
static void submit_old(int direct_ind_c)
{
    struct { u64 words; } args = { words }, *a = &args;
OBJC
    part '        u64 indirect = 0, scratch_bytes = 16, tlab_bytes = 0;' '        if (rt_scratch_bytes) {' 1
    cat <<'OBJC'
    scratch_is = [Buffer new]; scratch_is->size = scratch_bytes; scratch_is->bytes = calloc(1, scratch_bytes);
    Buffer *const scratch = scratch_is;
    u64 *const clamped_at = calloc(indirect + 1, sizeof *clamped_at), scratch_used = 16, indirect_seen = 0, ind_row_end = 0, cur_cpipe = 0;
    Encoder *compute = nil; Order *commands = [Order new];
    int ok = 1, compute_dirty = 0, compute_wrote_since_enc = 0, ind_c_saw_barrier = 0; static _Atomic u64 ind_direct_splits;
    for (u64 at = 0; at < words;) {
        const u64 kind = w[at] & 0xffff, len = w[at] >> 16 & 0xffff, *o = w + at + 1;
        switch (kind) {
        case K_DISPATCH: {
            struct work *const p = put(WRITES);
            p->at = buffers[1].gpuAddress + 12 * (u64)writes[o[0]].place; memcpy(p->g, writes[o[0]].g, 12);
            compute_dirty = 1; break;
        }
        case K_INDIRECT: {
            const u64 k = indirect_seen++, records = o[4]; u64 off = ~0ull; program_is = o[8];
            COMPUTE
OBJC
    part '                    const int row_first = ir_first(' '                    if (stats_on)' 2
    echo '            (void)row_first;'
    awk '/^                        \[compute setBytes:\(const void \*\)\(uintptr_t\)o\[11\] length:o\[12\] atIndex:2\];/ { on = 1 } on && /^                    if \(direct\)/ { p = 1 } p && /^                    compute_dirty = 1;/ { exit } p' "$bridge"
    echo '            compute_dirty = 1; compute_wrote_since_enc = 1; break;'
    echo '        }'
    part '            case K_DRAIN: {' '            case K_RT_SIZE: {' 2 | sed 's/id<MTLCommandBuffer>/Order */'
    cat <<'OBJC'
        }
        assert(ok);
        at += len;
    }
    assert(scratch_used <= scratch_bytes && indirect_seen == indirect);
    free(clamped_at);
    (void)tlab_bytes; (void)rect_expands; (void)rect_scratch_bytes; (void)rt_scratch_bytes; (void)rt_scratch_one; (void)rt_scratch_serial_slot; (void)cur_cpipe; (void)commands;
}
// ---- the submissions ----
static void add(u64 kind, u64 len) { assert(words + len < sizeof w / sizeof *w); memset(w + words, 0, len * sizeof *w); w[words] = len << 16 | kind; words += len; }
static void anew(void)                                              // an empty submission, and the GPU has nothing left
{
    clock_is += GK_AGAIN + 1;                                       // long enough after the last one
    words = 0; works = over = 0; endless = looked = parted = told_n = given_n = hd_n = calls = rays_too = 0; said[0] = 0; through_is = there_is = 1; lost = 0; resident = 1;
    memset(ran, 0, sizeof ran); op_open.n = 0;
}
static void number(int place, uint32_t x, uint32_t y, uint32_t z) { numbers[3 * place] = x; numbers[3 * place + 1] = y; numbers[3 * place + 2] = z; }
static void writer(int program, int place, uint32_t x, uint32_t y, uint32_t z)        // a program that writes this number there
{
    add(K_DISPATCH, 12); w[words - 11] = (u64)program; writes[program].place = place;
    writes[program].g[0] = x; writes[program].g[1] = y; writes[program].g[2] = z;
}
static u64 widest = 65535;
static void told_in(int program, int buffer, u64 offset)
{
    add(K_INDIRECT, 17);
    u64 *const o = w + words - 16;
    o[0] = 2; o[1] = (u64)buffer; o[2] = offset; o[3] = 12; o[4] = 1; o[7] = widest; o[8] = (u64)program; o[13] = 8; o[14] = 4; o[15] = 2;
}
static void told(int program, int place) { told_in(program, 1, 12 * (u64)place); }
static void barrier(void) { add(K_BARRIER, 2); }
static void waits(int wait) { add(K_DRAIN, 2); w[words - 1] = (u64)(wait && held_is != 2); drains += wait; }
static int older;
static void submit(int direct) { if (older) submit_old(direct); else submit_new(direct); }
static void go(void) { submit(1); gpu_runs(); }
#define G 2415919105u, 2415919106u, 2415919107u                     // garbage
#define SAYS(what) do { if (!strstr(said, what)) { printf("line %d, older %d: \"%s\" is missing in\n%s", __LINE__, older, what, said); exit(1); } } while (0)
#define SAYS_NOT(what) do { if (strstr(said, what)) { printf("line %d, older %d: \"%s\" should not be in\n%s", __LINE__, older, what, said); exit(1); } } while (0)
#define IS(what, is) do { const double _v = (double)(what); if (_v != (double)(is)) { printf("line %d, older %d: %s is %g, not %g\n%s", __LINE__, older, #what, _v, (double)(is), said); exit(1); } } while (0)
static uint32_t dice = 11;
static uint32_t any(uint32_t below) { dice = dice * 1664525 + 1013904223; return (dice >> 8) % below; }

int main(void)
{
    const char *const set = getenv("WINMAC_M4_GROUP_CHECK");
    const int on = set ? atoi(set) : 2;
    freopen("/dev/null", "w", stderr);
    m4_drain_event = [Event new];
    m4_cut_event = [Event new];
    (void)ir_waits;
    for (int i = 1; i < 4; i++) { buffers[i] = [Buffer new]; buffers[i]->size = 12 * NUMBERS; buffers[i]->bytes = mmap(NULL, 12 * NUMBERS, PROT_READ | PROT_WRITE, MAP_ANON | MAP_PRIVATE, -1, 0); }
    numbers = (uint32_t *)buffers[1]->bytes;
    munmap(buffers[2]->bytes, 12 * NUMBERS);
    mach_vm_address_t held = (mach_vm_address_t)buffers[2]->bytes;                                          // and nobody else gets that place
    assert(mach_vm_map(mach_task_self(), &held, 12 * NUMBERS, 0, VM_FLAGS_FIXED, 0, 0, 0, VM_PROT_NONE, VM_PROT_NONE, VM_INHERIT_NONE) == KERN_SUCCESS);
    for (older = 0; older < 2; older++) {
        gk.lines = gk.nameds = 0;
        // 1. Behind the processor's wait. Garbage runs nothing, and the log says all that may tell where it came from.
        anew(); number(7, 5, 1, 1); writer(1, 7, G); waits(1); told(2, 7); go();
        IS(endless, on ? 0 : 1);
        if (on) {
            IS(ran[2], 0); IS(told_n + given_n + looked + parted, 0);
            SAYS("GARBAGE: 2415919105 x 2415919106 x 2415919107 groups for program a000000000000002, which runs nothing now");
            SAYS("something else stood there, so it was written since"); SAYS("which the GPU is told to keep in memory"); SAYS("around it:"); SAYS(" [ 90000001 90000002 90000003 ]");
            if (!older) { SAYS("what the order ahead of it calculated last: a000000000000001\n"); IS(noted, 0); IS(hd_n, 0); }
        }
        // Nobody has written the number: the same stood there before.
        anew(); number(7, G); waits(1); told(2, 7); resident = 0; go();
        if (on) { IS(endless, 0); IS(ran[2], 0); SAYS("the same stood there, so nobody has written the number"); SAYS("in NO list of what the GPU keeps in memory"); }
        // As in the one log there is of this: many views in one submission, each with a wait of its own, and the eighth has garbage. Nobody wrote its number, or the GPU made it garbage right before the wait.
        for (int late = 0; late < 2; late++) {
            anew(); for (int i = 0; i < 8; i++) number(i, G);
            for (int i = 0; i < 9; i++) {
                if (i != 7) writer(10 + i, i, 3 + (uint32_t)i, 1, 1); else if (late) { number(7, 4, 1, 1); writer(17, 7, G); }
                barrier(); waits(1); told(30 + i, i);
            }
            go();
            IS(endless, on ? 0 : 1);
            if (on) { for (int i = 0; i < 9; i++) IS(ran[30 + i], i == 7 ? 0 : 3 + i); IS(given_n, 8); IS(told_n + looked + parted, 0); SAYS("GARBAGE:"); }
        }
        // The number that is missing may have gone to the place of the view before. The log says so.
        if (on) {
            anew(); writer(10, 5, 8, 1, 1); waits(1); told(2, 5); writer(11, 5, 9, 1, 1); number(6, G); barrier(); waits(1); told(3, 6); go();
            IS(ran[2], 8); IS(ran[3], 0); SAYS(":8x1x1>9x1x1");
        }
        // 2. A number that can be meant is what runs, all of it, and the pass is not parted for it. It is the one that was looked at, whoever writes there afterwards.
        anew(); number(7, G); writer(1, 7, 12, 3, 2); waits(1); told(2, 7); submit(1); number(7, G); gpu_runs();
        IS(endless, on ? 0 : 1);
        if (on) { IS(ran[2], 72); IS(given_n, 1); IS(told_n + looked, 0); IS(said[0], 0); if (!older) { IS(noted, 1); IS(hd_n, 1); } }
        // What is said about a lost order names the number that the program was given, whatever stands in the title's memory by then. With none given it is the title's.
        if (on && !older) { IS(!memcmp(hd_cut, (uint32_t[]){ 12, 3, 2 }, 12) && !memcmp(gc_orders[0].place[0].here, hd_cut, 12), 1); }
        anew(); number(7, 5, 1, 1); told(2, 7); go();
        if (!older) IS(!hd_cut && gc_orders[0].place[0].here == (const uint8_t *)(numbers + 21), 1);
        // How many numbers behind a wait are still the ones from before is in the line a minute: this one is new, the next one is not, and what the processor cannot see is neither.
        gk.same = 0;
        anew(); number(7, 5, 1, 1); writer(1, 7, 6, 1, 1); waits(1); told(2, 7); go(); IS(gk.same, 0);
        anew(); number(7, 5, 1, 1); number(8, 6, 1, 1); writer(1, 7, 6, 1, 1); waits(1); told(2, 7); writer(4, 8, 5, 1, 1); waits(1); told(3, 8); go(); IS(gk.same, 0);       // each with its own
        anew(); number(7, 5, 1, 1); told(3, 7); writer(1, 8, 6, 1, 1); waits(1); told(2, 7); go(); IS(gk.same, on ? 1 : 0);
        anew(); told_in(3, 2, 0); waits(1); told_in(2, 2, 0); go(); IS(gk.same, on ? 1 : 0);
        anew(); writer(1, 7, 0, 1, 1); waits(1); told(2, 7); go();
        IS(ran[2], 0); IS(given_n, 0); IS(said[0], 0);
        anew(); writer(1, 7, 65535, 16, 1); waits(1); told(2, 7); go();
        IS(ran[2], 65535 * 16); IS(said[0], 0);
        anew(); writer(1, 7, 65536, 1, 1); waits(1); told(2, 7); go();
        IS(ran[2], on ? 0 : 65536);
        // Under Wine a call may be 2^20 groups wide (crates/winmac-gpu/src/indirect.rs): the widest of the title is no garbage, wherever it is looked at.
        widest = 1 << 20;
        anew(); number(7, 67440, 1, 1); number(8, 1 << 20, 1, 1); told(4, 7); told(5, 8); writer(1, 7, 67440, 1, 1); waits(1); told(2, 7); go();
        IS(ran[2], 67440); IS(ran[4], 67440); IS(ran[5], 1 << 20); IS(looked + parted, 0); IS(said[0], 0);
        anew(); writer(1, 7, (1 << 20) + 1, 1, 1); waits(1); told(2, 7); go();
        IS(ran[2], on ? 0 : (1 << 20) + 1);
        widest = 65535;
        if (!older) {
            // 3. The wait ran into its limit: nobody knows the number yet, so the GPU looks at it when it is there. Garbage runs nothing, and a real one runs as it is.
            anew(); number(7, 5, 1, 1); writer(1, 7, G); waits(1); told(2, 7); through_is = 0; go();
            IS(endless, on ? 0 : 1); if (on) { IS(ran[2], 0); IS(looked, 1); IS(parted, 1); }
            anew(); number(7, G); writer(1, 7, 9, 1, 1); waits(1); told(2, 7); through_is = 0; go();
            IS(endless, 0); IS(ran[2], 9); if (on) IS(looked, 1);
            // The GPU was through, but with an error: what the lost order should have written is not there. What stands there is looked at all the same.
            anew(); number(7, G); writer(1, 7, 9, 1, 1); waits(1); told(2, 7); through_is = 2; lost = 1; go();
            IS(endless, on ? 0 : 1); if (on) IS(ran[2], 0);
            anew(); number(7, 4, 1, 1); writer(1, 7, 9, 1, 1); waits(1); told(2, 7); through_is = 2; lost = 1; go();
            IS(ran[2], 4);
        }
        // ":cut" does not wait, so nothing is known behind it.
        anew(); number(7, 5, 1, 1); writer(1, 7, 6, 1, 1); waits(0); told(2, 7); go();
        IS(ran[2], 6); IS(told_n, 1); IS(given_n + looked, 0);
        // 4. All others. What can be meant when the submission begins changes nothing: the GPU reads the title's own number, and no pass is parted.
        anew(); number(7, 5, 1, 1); number(8, 0, 1, 1); writer(1, 7, 6, 1, 1); barrier(); told(2, 7); told(3, 8); go();
        IS(ran[2], 6); IS(ran[3], 0); IS(told_n, 2); IS(given_n + looked + parted, 0); IS(said[0], 0);
        // Garbage from earlier, and nobody writes the number: it runs nothing. The calls beside it stay as they are.
        anew(); number(6, 3, 1, 1); number(7, G); number(8, 2, 2, 1); told(2, 6); told(3, 7); told(4, 8); go();
        IS(endless, on == 2 ? 0 : 1); IS(ran[2], 3); IS(ran[4], 4);
        if (on == 2) { IS(ran[3], 0); IS(looked, 1); IS(parted, 1); IS(told_n, 3); SAYS("before a submission began (picture 100), 2415919105 x 2415919106 x 2415919107 groups stood where memory tells program a000000000000003"); }
        // That can be old data and is no find: it is said once for a program, and not with the lines that players are asked for. However often it happens, a find behind a wait still has its lines.
        SAYS_NOT("[winmac-garbage]");
        for (int i = 0; i < 3 * GK_LINES; i++) { anew(); number(7, G); number(8, G); told(3, 7); told(20 + i % 40, 8); go(); if (!on) continue; SAYS_NOT("[winmac-garbage]"); SAYS_NOT("program a000000000000003"); }
        if (on == 2) IS(gk.nameds, GK_NAMED);
        anew(); writer(1, 7, G); waits(1); told(2, 7); go();
        if (on) { SAYS("[winmac-garbage] picture 100: GARBAGE:"); }
        // Garbage from earlier, but a program writes the real number in time: that one runs.
        anew(); number(7, G); writer(1, 7, 21, 1, 1); barrier(); told(2, 7); go();
        IS(endless, 0); IS(ran[2], 21); IS(looked, on == 2);
        // Two of a row that the GPU looks at are looked at together: one pass is parted.
        anew(); number(7, G); number(8, G); told(2, 7); told(3, 8); go();
        if (on == 2) { IS(endless, 0); IS(looked, 2); IS(parted, 1); }
        // The next submission does not remember it.
        anew(); number(7, 5, 1, 1); number(8, 5, 1, 1); told(2, 7); told(3, 8); go();
        IS(ran[2] + ran[3], 10); IS(told_n, 2); IS(looked + parted, 0);
        // No more than GK_PARTS calls a picture have their number looked at on the GPU because of what stood there, for each of them parts a pass. More of them run as they did before anybody looked, but for
        // the ones behind a wait. The next picture begins anew, and so does a while without one.
        if (on == 2) {
            anew(); for (int i = 0; i < 40; i++) { number(i, G); told(2, i); barrier(); } go();
            IS(looked, GK_PARTS); IS(parted, GK_PARTS); IS(endless, 40 - GK_PARTS);
            anew(); clock_is -= GK_AGAIN + 1; number(7, G); told(2, 7); go(); IS(looked, 0); IS(endless, 1);
            anew(); clock_is -= GK_AGAIN + 1; writer(1, 7, G); waits(1); told(2, 7); go(); IS(looked, 0); IS(endless, 0);
            anew(); clock_is -= GK_AGAIN + 1; tm_bild++; number(7, G); told(2, 7); go(); IS(looked, 1); IS(endless, 0); tm_bild--;
            anew(); for (int i = 0; i < 40; i++) { told_in(2, 2, 12 * (u64)i); barrier(); } gone_is[0] = gone_is[1] = gone_is[2] = 0xffffffff; go();
            IS(looked, GK_PARTS); IS(endless, 40 - GK_PARTS);
            anew(); number(7, G); told(2, 7); go(); IS(looked, 1); IS(endless, 0);
        }
        // What this does not see: a number that is fine when the submission begins, and a program makes garbage of it where nobody waits.
        anew(); number(7, 5, 1, 1); writer(1, 7, G); barrier(); told(2, 7); go();
        IS(endless, 1);
        // Memory that is gone for the processor: the others are read all the same, and for that one the GPU looks. Memory the processor never sees stays as it was.
        anew(); number(7, G); gone_is[0] = gone_is[1] = gone_is[2] = 0xffffffff; told_in(2, 2, 24); told(3, 7); go();
        IS(endless, on == 2 ? 0 : 2); if (on == 2) { IS(looked, 2); IS(ran[2] + ran[3], 0); }
        anew(); number(7, 5, 1, 1); gone_is[0] = 8; gone_is[1] = gone_is[2] = 1; told_in(2, 2, 24); told(3, 7); go();
        IS(ran[2], 8); IS(ran[3], 5); IS(looked, on == 2);
        // The same behind a wait: nobody on the processor knows the number, so the GPU looks at it there, too.
        anew(); gone_is[0] = gone_is[1] = gone_is[2] = 0xffffffff; waits(1); told_in(2, 2, 24); go();
        IS(endless, on ? 0 : 1); if (on) { IS(ran[2], 0); IS(looked, 1); IS(parted, 1); IS(given_n, 0); SAYS_NOT("[winmac-garbage]"); }
        anew(); gone_is[0] = 8; gone_is[1] = gone_is[2] = 1; waits(1); told_in(2, 2, 24); go();
        IS(ran[2], 8); IS(looked, on ? 1 : 0); IS(given_n, 0);
        // A pipe that takes only a part: the numbers are read one by one, and the part is not taken for those of the next submission.
        anew(); number(7, 5, 1, 1); number(8, G); told(2, 7); told(3, 8); pipe_full = 1; go(); pipe_full = 0;
        IS(ran[2], 5); IS(endless, on == 2 ? 0 : 1); IS(looked, on == 2);
        anew(); number(7, 5, 1, 1); number(8, G); told(2, 7); told(3, 8); go();
        IS(ran[2], 5); IS(endless, on == 2 ? 0 : 1); IS(looked, on == 2);
        // The same with a signal while that part is thrown away.
        anew(); number(7, 5, 1, 1); number(8, G); told(2, 7); told(3, 8); pipe_full = pipe_upset = 1; go(); pipe_full = pipe_upset = 0;
        IS(ran[2], 5); IS(endless, on == 2 ? 0 : 1); IS(looked, on == 2);
        anew(); number(7, 5, 1, 1); number(8, G); told(2, 7); told(3, 8); go();
        IS(ran[2], 5); IS(endless, on == 2 ? 0 : 1); IS(looked, on == 2);
        anew(); memcpy(buffers[3]->bytes, (uint32_t[]){ 3, 1, 1 }, 12); told_in(2, 3, 0); go();
        IS(ran[2], 3); IS(told_n, 1); IS(looked, 0);
        // More calls than are read at once. Also with a place that is gone in each of the three heaps of them.
        for (int gone = 0; gone < 2; gone++) {
            anew(); for (int i = 0; i < 2500; i++) { number(i, 1, 1, 1); told(5, i); if (gone && i % 1000 == 900) told_in(6, 2, 0); }
            number(3, G); number(1500, G); number(2499, G); gone_is[0] = 1; gk.n_ahead = 0; go();
            IS(endless, on == 2 ? 0 : 3); if (on == 2) { IS(ran[5], 2497); IS(looked, 3 + (gone ? 2 : 0)); IS(gk.n_ahead, 2500 + 2 * gone); }       // the line a minute counts them all
        }
        // A place that is gone, or a pipe that holds little, does not make the processor read all the others one by one.
        for (int little = 0; little < 2; little++) {
            anew(); for (int i = 0; i < 1000; i++) { number(i, 1, 1, 1); if (!little && i == 700) told_in(6, 2, 0); told(5, i); }
            number(3, G); number(699, G); number(700, G); number(999, G); gone_is[0] = 1; alone = 0; pipe_full = little ? 40 : 0; go(); pipe_full = 0;
            IS(endless, on == 2 ? 0 : 4); if (on == 2) { IS(ran[5], 996); IS(ran[6], !little); IS(looked, 4 + !little); IS(alone < 8, 1); }
        }
        // However many finds there are: the log tells the first GK_LINES of them, and none of them runs.
        if (on) {
            int told_of = 0;
            gk.lines = 0;
            for (int i = 0; i < 3 * GK_LINES; i++) { anew(); number(7, G); waits(1); told(2, 7); go(); IS(ran[2] + endless, 0); told_of += !!strstr(said, "GARBAGE:"); if (i >= GK_LINES) IS(said[0], 0); }
            IS(told_of, GK_LINES);
        }
        // 5. Whatever a submission is like: what can be meant runs as often as without any of this, garbage never runs, but for the one case above.
        double all = 0; int bad = 0, made = 0, from_before = 0, called = 0;
        gk.lines = GK_LINES;
        for (int round = 0; round < (older ? 40000 : 120000); round++) {
            held_is = round / 40000;                                                                           // the wait is one of the processor's, or one of the bridge's
            uint32_t want[64] = { 0 }; int stands[32], was[32], gap = 0;                                       // 0: garbage, else x of (x, 1, 1)
            anew();
            for (int i = 0; i < 32; i++) { was[i] = stands[i] = any(4) ? 1 + (int)any(50) : 0; if (stands[i]) number(i, (uint32_t)stands[i], 1, 1); else number(i, G); }
            for (int n = 1 + (int)any(20), wait = 0; n > 0; n--) {
                const int place = (int)any(32), p = 32 + (int)any(32);
                switch (any(5)) {
                case 0: case 1: { const int x = any(5) ? 1 + (int)any(50) : 0, q = 1 + n; if (x) writer(q, place, (uint32_t)x, 1, 1); else writer(q, place, G); barrier(); stands[place] = x; break; }      // the title has a barrier behind what it reads later
                case 2: barrier(); break;
                case 3: waits(1); wait = 1; __attribute__((fallthrough));
                case 4:
                    told(p, place);
                    if (stands[place]) want[p] += (uint32_t)stands[place]; else bad++;
                    if (!stands[place] && !wait && was[place]) { gap++; made++; } else if (!stands[place] && !wait) from_before++;
                    wait = 0;
                }
            }
            go();
            if (on == 2) { IS(endless, gap); for (int p = 32; p < 64 && !gap; p++) { IS(ran[p], want[p]); all += want[p]; } }
            called += calls;
        }
        held_is = 0;
        assert(bad > 1000 && made > 100 && from_before > 100 && (called > 10000) == (on && !older));
        if (on == 2 && older) printf("ok: in 160000 made-up submissions no garbage ran but where a program made it within the submission and nobody waited\n");
        (void)all;
    }
    // 6. Behind a wait of the bridge. The call is made before anybody knows the number. It takes it from a place of the bridge's own, which has it before the order goes to the GPU.
    older = 0;
    for (held_is = 1; held_is < 3; held_is++) {
        gk.lines = 0;
        anew(); number(7, 5, 1, 1); writer(1, 7, 12, 3, 2); waits(1); told(2, 7); submit(1);
        IS(ran[2], 0); gpu_runs();                                                                             // nothing is waited for while the submission is made
        IS(ran[2], 72); IS(endless + looked + parted + given_n, 0); IS(told_n, 1); IS(calls, on ? 1 : 0); IS(rays_too, 1); IS(said[0], 0);
        if (on) { IS(hd_cut && !memcmp(hd_cut, (uint32_t[]){ 12, 3, 2 }, 12), 1); IS(gc_orders[0].place[0].here == (const uint8_t *)hd_cut, 1); IS(hd_cut != numbers + 21, 1); }
        // Garbage leaves the zeros there. The log says it with the next submission, and all that it says is from when the wait was over.
        anew(); number(7, 5, 1, 1); writer(1, 7, G); waits(1); told(2, 7); submit(1); IS(said[0], 0); gpu_runs();
        IS(endless, on ? 0 : 1);
        number(7, 9, 9, 9); number(8, 1, 2, 3); resident = 0; const uint32_t *const own = hd_cut;
        words = 0; submit(1);                                                                                  // an empty one
        if (on) {
            IS(ran[2], 0); IS(own[0] + own[1] + own[2], 0);
            SAYS("GARBAGE: 2415919105 x 2415919106 x 2415919107 groups for program a000000000000002, which runs nothing now. The GPU was through with all before it"); SAYS("something else stood there, so it was written since");
            SAYS("in NO list of what the GPU keeps in memory"); SAYS(" [ 90000001 90000002 90000003 ]"); SAYS("what the order ahead of it calculated last: a000000000000001\n"); SAYS_NOT("stands there: somebody is writing");
            said[0] = 0; submit(1); IS(said[0], 0);                                                            // once
        }
        // Many views in one submission, each with a wait and a place of its own, and the eighth has garbage.
        anew(); for (int i = 0; i < 8; i++) number(i, G);
        for (int i = 0; i < 9; i++) { if (i != 7) writer(10 + i, i, 3 + (uint32_t)i, 1, 1); barrier(); waits(1); told(30 + i, i); }
        go();
        IS(endless, on ? 0 : 1); if (on) { for (int i = 0; i < 9; i++) IS(ran[30 + i], i == 7 ? 0 : 3 + i); IS(calls, 9); IS(told_n, 9); IS(looked + parted, 0); }
        // A row behind the wait: only the first call is meant. The others are read ahead, as ever.
        anew(); number(7, 5, 1, 1); number(8, 6, 1, 1); waits(1); told(2, 7); told(3, 8); go(); IS(ran[2], 5); IS(ran[3], 6); IS(calls, on ? 1 : 0);
        // The wait ran into its limit. The number counts as it stands there then, if it can be meant.
        const u64 early = gk.early;
        anew(); number(7, 4, 1, 1); writer(1, 7, 9, 1, 1); waits(1); told(2, 7); there_is = 0; go(); IS(ran[2], on ? 4 : 9);
        anew(); number(7, G); writer(1, 7, 9, 1, 1); waits(1); told(2, 7); there_is = 0; go(); words = 0; submit(1);
        IS(ran[2], on ? 0 : 9); IS(endless, 0); IS(gk.early - early, on ? 2 : 0); if (on) SAYS("The GPU was NOT through with all before it, for the wait ran into its limit");
        // How many are still the ones from before is known here, too.
        gk.same = 0;
        anew(); number(7, 5, 1, 1); writer(1, 7, 6, 1, 1); waits(1); told(2, 7); go(); words = 0; submit(1); IS(gk.same, 0);
        anew(); number(7, 5, 1, 1); waits(1); told(2, 7); go(); words = 0; submit(1); IS(gk.same, on ? 1 : 0);
        // The widest call of the title is no garbage, and one that is wider is.
        widest = 1 << 20;
        anew(); writer(1, 7, 1 << 20, 1, 1); writer(4, 8, (1 << 20) + 1, 1, 1); waits(1); told(2, 7); waits(1); told(3, 8); go(); IS(ran[2], 1 << 20); IS(ran[3], on ? 0 : (1 << 20) + 1);
        widest = 65535;
        // Memory that is gone for the processor, or that it never sees: as behind a wait of its own.
        anew(); gone_is[0] = gone_is[1] = gone_is[2] = 0xffffffff; waits(1); told_in(2, 2, 24); go(); IS(endless, on ? 0 : 1); if (on) { IS(looked, 1); IS(parted, 1); } IS(calls, 0);
        anew(); gone_is[0] = 8; gone_is[1] = gone_is[2] = 1; waits(1); told_in(2, 2, 24); go(); IS(ran[2], 8); IS(calls, 0);
        // It is gone only when the wait is over: nobody knows the number then, and the zeros stay.
        if (on) {
            const u64 unread = gk.unread;
            anew(); number(7, 5, 1, 1); waits(1); told(2, 7); submit(1);
            for (int i = 0; i < works; i++) if (work[i].what == CALLS) ((struct gk_find *)work[i].with)->here = buffers[2]->bytes;
            gpu_runs(); words = 0; submit(1); IS(ran[2] + endless, 0); IS(gk.unread - unread, 1); IS(said[0], 0);
            // More of them than there is room for before any wait is over: the GPU looks at the rest itself. None is lost, and none is told a number twice.
            anew(); for (int i = 0; i < GK_HOLDS + 6; i++) { number(i, 1, 1, 1); waits(1); told(2, i); } go();
            IS(ran[2], GK_HOLDS + 6); IS(calls, GK_HOLDS); IS(looked, 6);
            anew(); for (int i = 0; i < GK_HOLDS; i++) { number(i, 1, 1, 1); waits(1); told(2, i); } go(); IS(ran[2], GK_HOLDS); IS(calls, GK_HOLDS); IS(looked, 0);
        }
        // Without WINMAC_M4_HANDOFF_GATE=2 nothing is held back in the bridge: the processor waits as ever, and ":cut" stays what it was.
        gate_is = 1;
        anew(); number(7, G); writer(1, 7, 12, 3, 2); waits(1); told(2, 7); go(); IS(ran[2], 72); IS(calls + endless, 0); IS(given_n, on && held_is == 1 ? 1 : 0);
        gate_is = 2;
        // The same if there is no event to be had. The processor waits, or, with ":cut", nobody does.
        id const event = m4_cut_event; m4_cut_event = nil;
        anew(); number(7, 5, 1, 1); writer(1, 7, 12, 3, 2); waits(1); told(2, 7); go(); IS(ran[2], 72); IS(calls + endless, 0);
        m4_cut_event = event;
    }
    held_is = 0;
    if (on != 2) { printf("ok, WINMAC_M4_GROUP_CHECK=%d: %s\n", on, on ? "only behind a wait" : "garbage reaches the GPU, as before"); return 0; }
    // The line a minute.
    older = 0; anew(); clock_is += 61000000000ull; submit(1); assert(!gk.n_ahead && !gk.bad_waited);
    // What it costs the processor: 800 such calls in 8 submissions, as in a picture of the title. The rest of the walk through the stream is not in it.
    int places[800]; for (int i = 0; i < 800; i++) { places[i] = (int)any(NUMBERS); number(places[i], 1, 1, 1); }
    u64 best = ~0ull, sum = 0; static uint8_t cold[32 << 20];
    real_clock = 1;
    for (int round = 0; round < 200; round++) {
        for (size_t i = 0; i < sizeof cold; i += 64) cold[i]++;
        const u64 from = now_ns();
        for (int s = 0; s < 8; s++) {
            gk_begin();
            for (u64 i = 0; i < 100; i++) { const u64 o[16] = { 2, 1, 12 * (u64)places[s * 100 + (int)i], 12, 1, 0, 0, 65535, 5 }; gk_see(i, o, i); }
            gk_look();
        }
        const u64 took = now_ns() - from; sum += took; if (took < best) best = took;
    }
    printf("ok: 800 numbers in 8 submissions take the processor %.3f ms, %.3f ms at best\n", sum / 200 / 1e6, best / 1e6);
    // A pipe that cannot be emptied is not used again: nobody would know whose number comes out of it.
    real_clock = 0;
    anew(); number(7, 5, 1, 1); number(8, G); told(2, 7); told(3, 8); pipe_full = 1; pipe_upset = 2; go(); pipe_full = pipe_upset = 0;
    IS(ran[2], 5); IS(endless, 0); IS(looked, 1);
    anew(); number(7, 5, 1, 1); number(8, G); told(2, 7); told(3, 8); go();
    IS(ran[2], 5); IS(endless, 0); IS(looked, 1);
    return 0;
}
OBJC
} > "$tmp/check.m"
xcrun clang -fobjc-arc -Wall -Wextra -Werror -Wno-unused-parameter -Wno-objc-property-synthesis -Wno-unused-function -Wno-unguarded-availability-new -Wno-missing-field-initializers -O1 -framework Foundation "$tmp/check.m" -o "$tmp/check"
unset WINMAC_M4_GROUP_CHECK
"$tmp/check"
WINMAC_M4_GROUP_CHECK=1 "$tmp/check"
WINMAC_M4_GROUP_CHECK=0 "$tmp/check"
