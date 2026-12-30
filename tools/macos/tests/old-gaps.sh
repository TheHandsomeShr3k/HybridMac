#!/bin/sh
# Four gaps in the order of the bridge's own commands (tools/metal/bridge/old-gaps.h): each is there with WINMAC_M4_ALTE_LUECKEN=0 and gone without it. The bridge's own text of the four places, with a book
# of who has waited for whom, and made-up buffers, encoders and submissions. No GPU is asked for anything.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
bridge="$root/tools/macos/metal-bridge.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-old-gaps.XXXXXX")"
trap 'rm -f "$tmp/check.m" "$tmp/check"; rmdir "$tmp"' EXIT

has() { [ "$(grep -cF "$2" "$bridge")" = "$1" ] || { echo "FAILED: not $1 times in the bridge: $2"; exit 1; }; }
has 2 'cb_retain = og_rest(cb_retain, &cb_own); \'                    # both cuts that come in the middle of a command
has 1 'cb_own = cb_retain ? cb_retain.count : 0;'                     # and each command says where its own begin
has 2 'og_refuse(cb_retain);'                                         # both ways to the GPU
has 2 'cb_retain = og_with_refused(cb_retain);'
has 1 'if (!blit_ov || (nb_ziel && og_copy()) || m4_blit_need_bar('
has 1 'kt_d.z_schranke++; og_out = 1; *at +='

{
    cat <<'OBJC'
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <stdatomic.h>
#include <time.h>
typedef unsigned long long u64;
static u64 now_ns(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW); }
#pragma clang diagnostic ignored "-Wunguarded-availability-new"
#pragma clang diagnostic ignored "-Wunused-but-set-variable"
#define M4_COMP_STAGES (MTLStageDispatch | MTLStageBlit | MTLStageAccelerationStructure)
static int narrow_stages;                               // WINMAC_METAL4_TBDR_OVERLAP
static MTLStages m4_compute_stages(MTLStages some) { return narrow_stages ? some : M4_COMP_STAGES; }
OBJC
    cat "$root/tools/metal/bridge/old-gaps.h"
    cat <<'OBJC'
#define IS(what, is) do { const int _v = (int)(what); if (_v != (is)) { printf("line %d: %s is %d, not %d\n", __LINE__, #what, _v, (is)); exit(1); } } while (0)
static uint32_t dice = 7;
static uint32_t any(uint32_t below) { dice = dice * 1664525 + 1013904223; return (dice >> 8) % below; }

// ---- 4: a barrier for one kind of work ----
#define M4_VIS (MTL4VisibilityOptionDevice | MTL4VisibilityOptionResourceAlias)
#define M4_WAVE_NONE 0
#define VA_ZAEHLE(place, vis) ((void)0)
enum { MOST = 40 };
static const MTLStages kinds[3] = { MTLStageDispatch, MTLStageBlit, MTLStageAccelerationStructure };
static int kind_of[MOST], n_work, waited[3][MOST];      // which commands the next one of each kind has waited for
@interface Encoder : NSObject @end
@implementation Encoder
- (void)barrierAfterEncoderStages:(MTLStages)after beforeEncoderStages:(MTLStages)before visibilityOptions:(MTL4VisibilityOptions)vis
{
    (void)vis;
    for (int k = 0; k < 3; k++) if (before & kinds[k]) for (int i = 0; i < n_work; i++) if (after & kinds[kind_of[i]]) waited[k][i] = 1;
}
@end
@interface Scratch : NSObject @end
@implementation Scratch - (NSUInteger)length { return 1024; } @end
// Chains of work: before some of it the bridge puts a barrier of its own for that kind, also where the builds have used up their memory and begin it again, and some of it comes behind one of the title's.
// How many did not wait for what is ahead of the title's?
static int chains(int m4_alias)
{
    static _Atomic u64 bar_sent, m4_rt_scratch_splits_n;
    static u64 hf_bau_byte;
    Scratch *const rt_scratch = [Scratch new];
    const MTL4VisibilityOptions disp_vis = MTL4VisibilityOptionNone;
    Encoder *const ce4 = [Encoder new];
    int wrong = 0;
    for (int round = 0; round < 3000; round++) {
        MTLStages m4_c_dirty = 0, va_ohne = 0;
        int m4_c_bar_pending = 0, va_c = m4_alias == 1, so_offen = 0, ahead = 0;
        int m4_c_last_no_auto, m4_as_seen_n, m4_as_read_n, m4_rt_sz_n, m4_as_blas_dirty, m4_as_tlas_dirty, m4_as_tlas_src_n, m4_bw_n, m4_br_n, m4_bw_bloom, m4_br_bloom, m4_rtp_wn, m4_rtp_rn, m4_uav_wn,
            cur_uav_clr_mode, m4_c_wave_kind;
        u64 rt_scratch_used = 0;
        n_work = 0;
        memset(waited, 0, sizeof waited);
OBJC
    sed -n '/^#define VA_VIS(/p; /^#define VA_ERLEDIGT(/p; /^#define M4_C_BARRIER_VA(/,/^#define M4_C_BARRIER(/p; /^#define M4_RT_SCRATCH(/,/[^\\]$/p' "$bridge"
    cat <<'OBJC'
        while (n_work < MOST) {
            if (any(4) == 0) { if (m4_c_dirty) m4_c_bar_pending = 1; ahead = n_work; }          // the title's (K_BARRIER)
            const int k = (int)any(3);
            if (m4_c_bar_pending) M4_C_BARRIER(M4_COMP_STAGES);
            else if (any(3) == 0) M4_C_BARRIER(kinds[k]);
            if (k == 2) { M4_RT_SCRATCH(200) (void)rt_at; }
            for (int i = 0; i < ahead; i++) if (!waited[k][i]) { wrong++; break; }
            kind_of[n_work++] = k;
            m4_c_dirty |= kinds[k];
        }
    }
    return wrong;
}

// ---- 8: a cut in the middle of a command ----
static NSMutableArray *parts;                           // what the command buffers that were handed over hold
#define NOTHING(...) ((void)0)
#define gc_close NOTHING
#define sb_close NOTHING
#define op_close NOTHING
#define fm_close NOTHING
#define GL_CLOSE NOTHING
#define m4_acquire_pair NOTHING
#define M4_PROF_OFF 0
static int m4_prof_acquire(void) { return 0; }
static void takes(NSMutableArray *held) { [parts addObject:held ?: (id)NSNull.null]; }
#define m4_commit_cb(al, cb, serial, last, fsr4, scratch, tlab, rt, alone, held, marks, box) takes(held)
#define nq_block_ab(al, cb, scratch, tlab, rt, held, marks, box) takes(held)
@interface Order : NSObject @end
@implementation Order - (void)endCommandBuffer {} - (void)beginCommandBufferWithAllocator:(id)a { (void)a; } @end
static void cuts(int block, int closed)
{
    struct { u64 words, pres_val, pres_done_val, q4_pres_waited; int is_split; } bb = {0}, m4_cb_bb[64];
    struct { u64 words; } args = {0}, *const a = &args;
    u64 m4_cb_bb_ring = 0, m4_pres_val = 0, m4_pres_done_val = 0, m4_q4_pres_waited = 0;
    int prof_slot = 0, prof_mode = 0, cb_had_fsr4 = 0;
    id m4_al = nil;
    Order *const m4_cb = [Order new];
    __weak id before, own, late;
    NSArray *rest;
    parts = [NSMutableArray new];
    @autoreleasepool {
        NSMutableArray *cb_retain = nil;
        NSUInteger cb_own = 0;
OBJC
    sed -n '/^#define NQ_ENDE(/,/while (0)$/p' "$bridge"
    cat <<'OBJC'
OBJC
    printf '#define NEXT() '; grep -F 'cb_own = cb_retain ? cb_retain.count : 0;' "$bridge"
    cat <<'OBJC'
        NEXT();                                         // one command made something and is over
        cb_retain = [NSMutableArray new];
        { id made = [NSObject new]; before = made; [cb_retain addObject:made]; }
        NEXT();                                         // the next one makes an image view, and is cut twice
        { id made = [NSObject new]; own = made; [cb_retain addObject:made]; }
        NQ_ENDE(block);
        { id made = [NSObject new]; late = made; if (!cb_retain) cb_retain = [NSMutableArray new]; [cb_retain addObject:made]; }
        NQ_ENDE(0);
        IS(parts.count, 2);
        IS([parts[0] count], 2);                        // the first part holds what it did up to now
        [parts removeObjectAtIndex:0];                  // it is done
        rest = cb_retain;
    }
    IS(before == nil, 1);                               // and what belonged to it alone is free
    IS(own != nil, closed);                             // what the rest still uses is not
    IS(late != nil, 1);
    parts = nil;                                        // the second one is done as well, and the third has only begun
    IS(own != nil, closed); IS(late != nil, closed);
    rest = nil;
    IS(own == nil && late == nil, 1);
}

// ---- 16: a refused submission ---- cut: a part of it was handed over
static void refused(int older, int cut, int closed)
{
    const struct { int is_split; } bb = { cut };
    u64 rt = ~0ull, last_serial = 7;
    __weak id held;
    @autoreleasepool {
        NSMutableArray *cb_retain = [NSMutableArray new];
        { id made = [NSObject new]; held = made; [cb_retain addObject:made]; }
        u64 *rt_scratch_serial_slot = &rt;
        const int scratch_slot = 1, tlab_slot = 0;
        u64 m4_scratch_serial[2] = { 3, 4 }, m4_tlab_serial[2] = { 5, 6 }, scratch_serial[2] = { 3, 4 }, tlab_serial[2] = { 5, 6 };
        if (!older) {
OBJC
    sed -n '/^            const u64 next = bb.is_split /,/og_refuse(cb_retain);/p; /^            if (rt_scratch_serial_slot) \*rt_scratch_serial_slot = og_free_after(0, last_serial/,/og_refuse(cb_retain);/p' "$bridge" | awk '{ print } /og_refuse/ { if (!n++) print "        } else {" }'
    cat <<'OBJC'
        }
        const u64 *const s = older ? scratch_serial : m4_scratch_serial, *const t = older ? tlab_serial : m4_tlab_serial;
        IS(rt, closed ? 8 : 0);                         // free when the next one is done
        IS(s[1], closed ? 8 : 4); IS(t[0], closed ? 8 : 5);
        IS(s[0], 3); IS(t[1], 6);
    }
    IS(held != nil, closed);
    @autoreleasepool {                                  // the next one goes through, with or without something of its own
        NSMutableArray *cb_retain = older ? [NSMutableArray arrayWithObject:@1] : nil;
        cb_retain = og_with_refused(cb_retain);
        IS(cb_retain.count, older + closed);
        cb_retain = og_with_refused(nil);
        IS(cb_retain == nil, 1);
    }
    IS(held == nil, 1);
}

// The size of the picture changes, MetalFX gets a new scaler for it, and just this submission is refused with nothing of it handed over. Orders of the pictures before may still use the scaler that was
// there, if it works in the picture's own order (mfx-direct.h): it stays until the next one is done. One of the older kind is held by its own orders.
static void replaced(int direct, int closed)
{
    enum { MFX_DIRECT_KEY = 32 };
    const struct { u64 cfg_flags; } mfx_temporal_k = { direct ? 8 | MFX_DIRECT_KEY : 8 };
    __weak id was;
    @autoreleasepool {
        NSMutableArray *cb_retain = nil;
        id mfx_temporal = [NSObject new];
        was = mfx_temporal;
OBJC
    awk '/const int direct = mfx_alone/ { seen = 1 } seen && /^ *if \(mfx_temporal\) \{$/ { on = 1 } on { print } on && /^                        \}$/ { exit }' "$bridge"
    cat <<'OBJC'
        IS(mfx_temporal == nil && cb_retain.count == 1, 1);
    }                                                   // and here it is refused
    IS(was != nil, direct && closed);
    @autoreleasepool { IS(og_with_refused(nil).count, direct && closed); }
    IS(was == nil, 1);
}

// ---- 32: the same memory under two names, in a block of builds ----
@interface Buffer : NSObject { @public char *at; } @end
@implementation Buffer - (void *)contents { return at; } - (u64)gpuAddress { return 0; } @end
#define OBJ(h) ((__bridge id)(void *)(uintptr_t)(h))
#define NB_ORTE 16
enum { K_COPY = 3, K_BARRIER = 5, NB_MUSS = 1, NB_BAU = 2, AW_ZEICHEN = 40 };
static struct { u64 pool; int n, voll; struct { u64 ab, bis; } ort[NB_ORTE]; } nb;
static struct { u64 z_schranke; } kt_d;
static u64 aw_groessen;
static void kt_schreibt(u64 h) { (void)h; }
static void aw_neu(int own) { (void)own; }
static void aw_frei(void) {}
OBJC
    sed -n '/^static u64 nb_adresse(/,/^}/p; /^static void nb_merk(/,/^}/p; /^static int nb_beruehrt(/,/^}/p' "$bridge"
    cat <<'OBJC'
struct run { int an; u64 bis; };
static int title_barrier(const u64 *w, u64 *at)
{
    const struct run run = { 59, 100 }, *const k = &run;
    const int bau_an = 1;
    const u64 h = w[*at];
OBJC
    grep -F 'if ((k->an & 8) && bau_an && (h & 0xffff) == K_BARRIER && *at < k->bis)' "$bridge"
    cat <<'OBJC'
    return 0;
}
static int copy(const u64 *o)                           // 1: it goes into the block, and the title's barrier has to be there again
{
    struct { u64 pos_ab; int grund; } run, *const l = &run;
    const int len = 6, neben = 1, bau_an = 1, r = NB_MUSS;
    const int what = ^{
        switch ((int)K_COPY) {
OBJC
    sed -n '/^    case K_COPY:  *\/\/ an answer/,/^    case K_FILL:/p' "$bridge" | sed '$d'
    cat <<'OBJC'
        }
        return 0;
    }();
    return (what & NB_BAU) && og_copy();
}
static void names(int closed)
{
    static char memory[4096];
    Buffer *const sizes = [Buffer new], *const again = [Buffer new], *const other = [Buffer new];
    sizes->at = memory; again->at = memory + 64; other->at = memory + 2048;
#define H(b) (u64)(uintptr_t)(__bridge void *)(b)
    const u64 barrier[1] = { K_BARRIER | 1 << 16 }, to_other[5] = { H(sizes), 64, H(other), 0, 8 }, by_name[5] = { H(again), 0, H(other), 8, 8 }, over[5] = { H(sizes), 0, H(again), 0, 8 };
    aw_groessen = H(sizes);
    nb_merk(H(sizes), 0, 128);                          // the builds of the block write sizes there
    u64 at = 0;
    IS(copy(by_name), 0);                               // the title has put no barrier there
    IS(title_barrier(barrier, &at), 1); IS(at, 1);
    IS(copy(to_other), 0);                              // the bridge knows that place by its name
    IS(copy(by_name), closed);                          // the same place by another one
    IS(copy(by_name), 0);                               // once is enough
    at = 0;
    IS(title_barrier(barrier, &at), 1);
    IS(copy(over), closed);                             // it writes what the block has written, by another name
}

int main(void)
{
    const char *const set = getenv("WINMAC_M4_ALTE_LUECKEN");
    const int closed = set ? atoi(set) == 1 ? 60 : atoi(set) : 60;
    IS(og_on(), closed);
    int open = 0;
    for (int alias = 0; alias < 4; alias++) {           // WINMAC_M4_VIS_ALIAS
        narrow_stages = 0;
        og_n[0] = 0;
        IS(chains(alias), 0);                           // on an M1 to M4 every barrier names all of it anyway
        IS(og_n[0], 0);                                 // and the log does not say that this changes anything there
        narrow_stages = 1;
        const int wrong = chains(alias);
        IS(og_n[0] > 100, (closed & 4) != 0);
        if (closed & 4) IS(wrong, 0);
        else IS(wrong > 100, 1);
        open += wrong;
    }
    for (int block = 0; block < 2; block++) cuts(block, (closed & 8) != 0);
    for (int older = 0; older < 2; older++) refused(older, 1, (closed & 16) != 0);
    refused(0, 0, 0);                                   // nothing of it was handed over: all is free at once, as it was before
    for (int direct = 0; direct < 2; direct++) replaced(direct, (closed & 16) != 0);
    names((closed & 32) != 0);
    og_say();
    printf("ok, WINMAC_M4_ALTE_LUECKEN=%s: %d of 480000 commands did not wait for what is ahead of a barrier of the title's\n", set ? set : "(unset)", open);
    return 0;
}
OBJC
} > "$tmp/check.m"
xcrun clang -fobjc-arc -fblocks -Wall -Wextra -Werror -Wno-unused-parameter -Wno-unused-variable -O1 -framework Foundation "$tmp/check.m" -o "$tmp/check"
unset WINMAC_M4_ALTE_LUECKEN
"$tmp/check"
for some in 1 0 4 8 16 32; do WINMAC_M4_ALTE_LUECKEN=$some "$tmp/check" 2>/dev/null; done
