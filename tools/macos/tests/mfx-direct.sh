#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# MetalFX inside the picture's own order (WINMAC_METALFX_DIRECT, tools/metal/bridge/mfx-direct.h): on which chip and when, which kind of scaler is made, and that the bridge closes its encoders, hands it
# the fence and keeps none of the title's pictures for good, and what an error of the GPU does. The bridge's own lines run here with names in place of Metal. No graphics chip is asked for anything;
# mfx-direct-chip.sh does that.
set -eu
cd "$(dirname "$0")/../../.."
check=$(mktemp "${TMPDIR:-/tmp}/winmac-mfx-direct.XXXXXX")
lines=$(mktemp "${TMPDIR:-/tmp}/winmac-mfx-direct.XXXXXX")
trap 'rm -f "$check" "$lines"' EXIT
{
    cat <<'C'
#include <assert.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
static char wrote[512];                          // what the log says
#define fprintf(to, ...) snprintf(wrote, sizeof wrote, __VA_ARGS__)
#include "tools/metal/bridge/mfx-direct.h"
#undef fprintf
typedef uint64_t u64;
static char said[4096];
static void say(const char *what) { strcat(strcat(said, what), " "); }
struct fm_mark { uint16_t behind; uint8_t rays, scaled; };
struct mfx_temporal_key { uint64_t cfg_flags, in_w, in_h, out_w, out_h, color_fmt, depth_fmt, motion_fmt, reactive_fmt; };
static struct mfx_temporal_key mfx_temporal_k;
static const char *mfx_temporal = "V4";
static struct { uint32_t all; } pl_open = { 7 };
#define M4_COMPUTE say("encoder")
#define M4_END_COMPUTE say("no-compute")
#define M4_END_RENDER say("no-render")
#define M4_TBDR_RESET() say("reset")
#define FM(way, ...) mark(__VA_ARGS__)
static void mark(struct fm_mark m) { char s[32]; assert(m.behind == 7); snprintf(s, sizeof s, "mark%u", m.scaled); say(s); }
static void m4_ensure_resident(const char *what) { char s[64]; snprintf(s, sizeof s, "hold:%s", what); say(s); }
static int m4_prof_stamp(int slot, int cb) { (void)slot; (void)cb; say("time"); return 0; }
static void m4_prof_record(int slot, int kind, int from, int to, u64 w, u64 h, int n, u64 name) { assert(kind == 4 && n == 1 && name == MFX_DIRECT_PASS && w == 1920 && h == 1080); (void)slot; (void)from; (void)to; say("noted"); }
static void mfx_direct_encode(const char *scaler, int cb, const char *fence) { assert(cb == 5); say(scaler); say(fence); }
static int cb_had_fsr4;                          // which upscaler the open command buffer holds
static const char *behind(int encoded_fsr4, u64 flags, int so_offen, int auto_exp, const char *exp_r16, int use_reactive, int tbdr_ov)
{
    const char *const color_view = "color", *const deep = "deep", *const motion_tex = "motion", *const out_tex = "out", *const reactive_tex = "reactive", *const mfx_temporal = "scaler", *const m4_fence = "fence";
    const int prof_slot = 0, m4_cb = 5, out_w = 1920, out_h = 1080;
    int m4_r_comp_synced = 1;
    mfx_temporal_k.cfg_flags = flags;
    said[0] = 0;
C
    # from the bridge: the branch that encodes the scaler, up to the one that hands it to the older queue
    sed -n '/^ *if (!encoded_fsr4 && (mfx_temporal_k.cfg_flags & MFX_DIRECT_KEY)) {$/,/^ *} else if (!encoded_fsr4) {$/p' tools/macos/metal-bridge.sh
    cat <<'C'
        say("older");
    }
    if (tbdr_ov && strstr(said, "scaler")) assert(!m4_r_comp_synced);
    return said;
}
// The next command builds ray tracing structures, on a queue of their own: is the main queue cut ahead of it? If not, what the open command buffer `m4_cb` holds goes to that other queue with it.
#define NQ_ENDE(block) say("cut")
C
    sed -n '/^#define NQ_TEILEN() do {/,/^        } while (0)$/p' tools/macos/metal-bridge.sh
    cat <<'C'
static const char *cut(uint32_t passes)
{
    struct { uint32_t n_render, n_comp_enc; } bb = { 0, passes };
    int m4_r_comp_synced = 1, nq_z_teil = 0;
    said[0] = 0;
    NQ_TEILEN();
    assert(!said[0] || (nq_z_teil == 1 && !m4_r_comp_synced));
    return said;
}
// The submission is refused and its open command buffer thrown away: does the scaler's next picture begin without a past?
static _Atomic int erh_mfx_anew;
static int thrown(void)
{
    erh_mfx_anew = 0;
C
    awk '/^        if \(!ok\) \{$/ { on = 1 } on && /mfx/ { print } on && /^        \}$/ { exit }' tools/macos/metal-bridge.sh
    cat <<'C'
    return erh_mfx_anew;
}
// An order with this upscaler in it had an error: who is told? `again`: WINMAC_M4_ERHOLUNG is on.
#define WINMAC_HAVE_FSR4
#define ERH_FSR4_ERRORS 3
static _Atomic int fsr4_failed;
static int again, gpu_family = 1010;
static u64 clock_ns;
static int erh_on(void) { return again; }
static u64 now_ns(void) { return clock_ns; }
static void erh_failed(u64 submission, int with_fsr4) { assert(submission == 77); say(with_fsr4 ? "error-fsr4" : "error"); }
// Whose fault it was says fsr4-blame.h, which has a test of its own. Here it believes what it is told
#define er_code(error) (error)
static int fb_whose(int with_fsr4, u64 submission, int place, int slot, long reason, double until_s) { assert(submission == 77 && place == 5 && slot == 6 && reason == 8 && until_s == 9); return with_fsr4; }
static void ended_badly(int had_fsr4)
{
    const u64 teil_von = 77;
    const int bb_slot = 5, prof_slot = 6;
    const struct { long error; } fb = { 8 };
    const double end = 9;
C
    sed -n '/^            if (erh_on()) erh_failed(/,/^            if (had_fsr4 == 2) /p' tools/macos/metal-bridge.sh
    cat <<'C'
}
// An order came back. `timed`: without an error, and the GPU was at it for `raw_ms`
static void ended(int had_fsr4, int timed, double raw_ms)
{
C
    sed -n '/^        if (timed && had_fsr4 == 2) mfx_direct_stood(/p' tools/macos/metal-bridge.sh
    cat <<'C'
}
// Which kind is made. `gives_new`: the class of what macOS gives for Metal 4 (0: nothing), `gives_old`: whether it gives one of the older kind.
static const char *gives_new, *mfx_direct_other;
static int gives_old, refused_before, mfx_direct_compiler, mfx_direct_refused;
#define nil 0
#define fprintf(to, ...) snprintf(wrote, sizeof wrote, __VA_ARGS__)
static const char *newer(void) { assert(mfx_direct_compiler); return gives_new; }
static const char *older(void) { return gives_old ? "old" : 0; }
C
    # from the header: what it takes of that, and what it says when it takes none
    sed -n '/^static int mfx_direct_on(void)$/,/^}/p; /^static id<MTLFXTemporalScaler> mfx_direct_make(/,/^}/p; /^static void mfx_direct_refuse(void)$/,/^}/p' tools/metal/bridge/mfx-direct.h | sed -e 's/\[MTLFXTemporalScalerDescriptor supportsMetal4FX:device\]/1/' -e 's/id<MTLFXTemporalScaler>/const char */g' -e 's/MTLFXTemporalScalerDescriptor \*md/int md/' \
        -e 's/@available(macOS 26.0, \*)/1/' -e 's/\[device newCompilerWithDescriptor:.* error:NULL\]/1/' -e 's/\[md newTemporalScalerWithDevice:device compiler:mfx_direct_compiler\]/newer()/' \
        -e 's/object_getClassName(made)/made/g' -e 's/defined(__MAC_26_0)/1/'
    # from the bridge: what the log says about a scaler that was made
    sed -n '/^static void say_mfx_temporal(/,/^}/p' tools/macos/metal-bridge.sh | sed 's/object_getClassName(mfx_temporal)/mfx_temporal/'
    cat <<'C'
#undef fprintf
static int mfx_refused(const struct mfx_temporal_key *k) { (void)k; return refused_before; }
static const char *made(int direct, const char *n, int o, int refused, struct mfx_temporal_key *k)
{
    const char *mfx_temporal = 0;
    const int md = 0;
    struct mfx_temporal_key want = { 9u | (direct ? MFX_DIRECT_KEY : 0u) };
    gives_new = n; gives_old = o; refused_before = refused; mfx_direct_refused = 0; wrote[0] = 0;
C
    awk '/^ *if \(!mfx_refused\(&want\)\) \{$/ { on = 1 } on { print } on && /^                        \}$/ { exit }' tools/macos/metal-bridge.sh | sed 's/\[md newTemporalScalerWithDevice:device\]/older()/'
    cat <<'C'
    *k = want;
    return mfx_temporal ? mfx_temporal : "none";
}
int main(int argc, char **argv)
{
    if (argc > 1) {                                                     // this chip, with the switches as they stand: which way does the first picture go?
        gpu_family = atoi(argv[1]);
        printf("%d", mfx_direct_on());
        assert(strstr(wrote, mfx_direct_on() ? "inside the picture's own order" : "as an order of its own"));
        return 0;
    }
    const u64 s = 1000000000ull;
    struct mfx_direct d = mfx_direct_read(0, 0, 1010, 5 * s);
    assert(d.asked && !d.beat && mfx_direct_now(&d, 1, 5 * s) && mfx_direct_now(&d, 1, 500 * s) && !mfx_direct_now(&d, 0, 5 * s));
    d = mfx_direct_read("0", 0, 1010, 0);
    assert(!d.asked && !mfx_direct_now(&d, 1, s));
    d = mfx_direct_read(0, "10", 1007, 5 * s);
    assert(!d.asked && d.beat == 10 && !mfx_direct_now(&d, 1, 14 * s) && !mfx_direct_now(&d, 1, 25 * s));       // the beat turns nothing on
    d = mfx_direct_read("1", "10", 1009, 5 * s);
    assert(d.beat == 10 && mfx_direct_now(&d, 1, 14 * s) && !mfx_direct_now(&d, 1, 15 * s) && !mfx_direct_now(&d, 1, 24 * s) && mfx_direct_now(&d, 1, 25 * s) && !mfx_direct_now(&d, 0, 25 * s));
    d = mfx_direct_read("", "-3", 1010, 0);
    assert(d.asked && !d.beat);
    mfx_temporal_k.cfg_flags = MFX_DIRECT_KEY | 8;
    say_mfx_temporal(0, 1);
    assert(strstr(wrote, " kind=V4 way=inside)\n"));
    mfx_temporal_k.cfg_flags = 8;
    say_mfx_temporal(0, 1);
    assert(strstr(wrote, " kind=V4 way=beside)\n"));
#define SAME(a, b) do { const char *x = (a); if (strcmp(x, b)) { fprintf(stderr, "mfx-direct.sh: line %d:\n  %s\nnot\n  %s\n", __LINE__, x, b); return 1; } } while (0)
    const u64 key = MFX_DIRECT_KEY | 8;
    SAME(behind(0, key, 0, 0, "light", 0, 0), "no-compute no-render time mark0 scaler fence time noted mark2 ");
    SAME(behind(0, key, 1, 1, "light", 1, 1), "encoder no-compute no-render time mark0 scaler fence time noted mark2 reset ");
    SAME(behind(0, key, 0, 0, 0, 0, 0), "no-compute no-render time mark0 scaler fence time noted mark2 ");
    SAME(behind(0, 8, 0, 0, "light", 0, 0), "older ");
    SAME(behind(1, key, 0, 0, "light", 0, 0), "");                      // FSR 4 did it
    cb_had_fsr4 = 0;
    behind(0, key, 0, 0, "light", 0, 0);
    assert(cb_had_fsr4 == 2);
    SAME(cut(0), "cut reset ");                                         // the scaler is all the open command buffer holds: it stays on the main queue
    assert(thrown());                                                   // the picture that went with the buffer is missing in the scaler's past
    cb_had_fsr4 = 0;                                                    // the next one is empty, as after every cut; what was handed over before is not missing
    SAME(cut(0), "");
    SAME(cut(1), "cut reset ");
    assert(!thrown());
    behind(0, 8, 0, 0, "light", 0, 0);
    assert(!cb_had_fsr4);                                               // the older queue has it
    cb_had_fsr4 = 1;
    SAME(cut(0), "cut reset ");
    assert(!thrown());
    behind(1, key, 0, 0, "light", 0, 0);
    assert(cb_had_fsr4 == 1);
    // Errors of the GPU. Two are borne, and one more that comes two minutes after them; the third in a row is one too many, and nothing takes that back.
    assert(mfx_direct_on());
    again = 1;
    #define FAILS(kind, at, told) do { said[0] = wrote[0] = 0; clock_ns = (at) * s; ended_badly(kind); SAME(said, told); } while (0)
    FAILS(2, 1000, "error "); FAILS(2, 1001, "error "); FAILS(2, 1121, "error "); FAILS(2, 1240, "error ");
    FAILS(0, 1241, "error "); FAILS(1, 1242, "error-fsr4 ");
    assert(!wrote[0] && mfx_direct_on() && !fsr4_failed);
    FAILS(2, 1243, "error ");
    assert(strstr(wrote, "off until the game ends") && !mfx_direct_on() && strstr(wrote, "an order of its own") && !fsr4_failed);
    FAILS(2, 1244, "error "); assert(!wrote[0]);
    FAILS(2, 9999, "error "); assert(!wrote[0] && !mfx_direct_on());
    // Without WINMAC_M4_ERHOLUNG the first is one too many, and each upscaler answers for its own.
    again = 0; mfx_direct_given_up = 0;
    FAILS(0, 20000, ""); FAILS(1, 20000, ""); assert(fsr4_failed && !wrote[0] && mfx_direct_on());
    fsr4_failed = 0;
    FAILS(2, 20000, ""); assert(!fsr4_failed && wrote[0] && !mfx_direct_on());
    // With an M1 to M4 the first lost order with the scaler in it is one too many. The others are not its own.
    again = 1;
    for (gpu_family = 1007; gpu_family <= 1011; gpu_family++) {
        mfx_direct_given_up = mfx_direct_errors = 0;
        FAILS(0, 30000, "error "); FAILS(1, 30000, "error-fsr4 "); assert(!wrote[0] && mfx_direct_on());
        FAILS(2, 30001, "error "); assert(!mfx_direct_on() == (gpu_family < 1010));
    }
    gpu_family = 1010;
    // The GPU stands in an order with the scaler in it and goes on after four seconds, and there is no error: once is enough, on every chip.
    mfx_direct_given_up = mfx_direct_errors = 0;
    wrote[0] = 0;
    ended(2, 1, 1999); ended(0, 1, 4001.5); ended(1, 1, 4001.5); ended(2, 0, 4001.5);
    assert(!wrote[0] && mfx_direct_on());
    ended(2, 1, 4001.5);
    assert(strstr(wrote, "off until the game ends, the GPU stood for 4.0 s") && !mfx_direct_on() && strstr(wrote, "an order of its own"));
    wrote[0] = 0;
    ended(2, 1, 4001.5); assert(!wrote[0] && !mfx_direct_on());
    struct mfx_temporal_key k;
    const char *const v4 = "_M4FXTemporalScalingEffectV4", *const bbr = "_M4FXTemporalScalingEffectBBR", *const next = "_M4FXTemporalScalingEffectV5";      // two of macOS 27, and one nobody knows
    #define TOLD(word) (mfx_direct_refused && strstr(wrote, word))
    SAME(made(1, v4, 1, 0, &k), v4); assert(k.cfg_flags == (9 | MFX_DIRECT_KEY) && !mfx_direct_refused && !wrote[0]);
    SAME(made(1, 0, 1, 0, &k), "old"); assert(k.cfg_flags == 9 && TOLD("refused by macOS"));       // from here on the older kind, and its key says so
    SAME(made(1, bbr, 1, 0, &k), "old"); assert(k.cfg_flags == 9 && TOLD(bbr));                     // the picture's order would wait on the GPU for a queue of its own
    SAME(made(1, next, 1, 0, &k), "old"); assert(k.cfg_flags == 9 && TOLD(next));
    SAME(made(1, 0, 1, 0, &k), "old"); assert(TOLD("refused by macOS"));
    SAME(made(1, 0, 0, 0, &k), "none"); assert(k.cfg_flags == (9 | MFX_DIRECT_KEY) && !mfx_direct_refused);       // too large for the chip: no word against the new kind
    SAME(made(0, v4, 1, 0, &k), "old"); assert(k.cfg_flags == 9 && !mfx_direct_refused);
    SAME(made(1, v4, 1, 1, &k), "none"); assert(!mfx_direct_refused);
    assert(mfx_kind_tried("_MFXTemporalScalingEffectV4") && !mfx_kind_tried("_MFXTemporalScalingEffectV3") && !mfx_kind_tried("V") && !mfx_kind_tried("") && !mfx_kind_tried(0));
    return 0;
}
C
} > "$lines"
[ "$(grep -c 'mfx_direct_encode(mfx_temporal, m4_cb, m4_fence);' "$lines")" = 1 ] && [ "$(grep -c '^#define NQ_TEILEN() do {' "$lines")" = 1 ] && [ "$(grep -c 'mfx_direct_stood(raw_ms);' "$lines")" = 1 ] && [ "$(grep -c 'newer()' "$lines")" = 1 ] && [ "$(grep -c 'older() *;\|older();' "$lines")" = 1 ] || { echo "mfx-direct.sh: the bridge's lines are not where they were"; exit 1; }
clang -std=gnu11 -Wall -Werror -Wno-unused-variable -Wno-unused-function -I. -x c -o "$check" "$lines"
"$check"
# On which chip: by itself from the M2 on (family 1008). An M1, or a chip nobody could name, has it only when it is asked for.
way() { env -u WINMAC_METALFX_DIRECT -u WINMAC_METALFX_DIRECT_BEAT "$@"; }
[ "$(for f in 0 1007 1008 1009 1010 1011; do way "$check" $f; done)" = 001111 ]
[ "$(way WINMAC_METALFX_DIRECT=1 "$check" 1007; way WINMAC_METALFX_DIRECT=0 "$check" 1010; way WINMAC_METALFX_DIRECT=0 "$check" 1009; way WINMAC_METALFX_DIRECT= "$check" 1008; way WINMAC_METALFX_DIRECT= "$check" 1007)" = 10010 ]
# The starter sets the same for each chip, and nothing that starts the title without it says a word about this.
grep -q "^ *'WINMAC_METALFX_DIRECT': *('1', *'1', *'1')" tools/starter/kern/umgebung.py && grep -q "^NUR_M1 = {'WINMAC_METALFX_DIRECT': '0'}" tools/starter/kern/umgebung.py
! grep -l WINMAC_METALFX_DIRECT tools/macos/play-*.sh tools/macos/rays*.sh tools/macos/winmac.sh tools/macos/sets/* tools/starter/kern/grundschalter.json || { echo "mfx-direct.sh: one of these sets it for every chip"; exit 1; }
# The scaler gets the fence ahead of its work: nothing else on the GPU makes it wait for the picture, or what comes behind it for the scaler. And it does not keep it.
[ "$(sed -n '/^static void mfx_direct_encode(/,/^}/p' tools/metal/bridge/mfx-direct.h | grep '^    ' | tr -s ' \n' ' ')" = " scaler.fence = fence; [(id<MTL4FXTemporalScaler>)scaler encodeToCommandBuffer:cb]; scaler.fence = nil; " ]
# With queue barriers it does not begin: they are not the scaler's. And FSR 4 keeps the older kind, which only carries its numbers.
[ "$(grep -c 'const int direct = mfx_alone && !use_qbar && mfx_direct_on();' tools/macos/metal-bridge.sh)" = 1 ]
[ "$(grep -c '(direct ? MFX_DIRECT_KEY : 0u)' tools/macos/metal-bridge.sh)" = 1 ]
echo "ok"
