#!/bin/sh
# The file about an order that the GPU stands in or has lost (tools/metal/bridge/hang-dump.h, WINMAC_M4_DUMP_DIR): what it holds while the order is not over, after it is lost, and after it went well
# all the same. The bridge's own text with made-up orders, numbers and time marks. No GPU is asked for anything. It says at the end what keeping all of it costs the processor.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
bridge="$root/tools/macos/metal-bridge.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-hang-dump.XXXXXX")"
trap 'rm -f "$tmp"/out/hang-* "$tmp/check.m" "$tmp/check" "$tmp/quick" "$tmp/said"; rmdir "$tmp/out" 2>/dev/null || :; rmdir "$tmp"' EXIT

# The places where the bridge tells it something: each once, the draws and the calls that calculate each by themselves.
for line in 'hd_begin(a->stream, a->words);' 'if (hd_is > 0) hd_direct(at, o, &bb, prof_slot);' \
        'if (hd_is > 0 && told != GK_NOTHING) hd_told(at, o, &bb, prof_slot, direct ? gk_given(told) : (const uint8_t \*)scratch.contents + off);' \
        'if (hd_is > 0) hd_told(at, o, &bb, prof_slot, (const uint8_t \*)scratch.contents + off);' \
        'hd_commit(bb_slot, hf_platz, teil_von, ' 'hd_end(bb_slot, teil_von, verloren, start, end, fb.error, prof_slot);'; do
    [ "$(grep -c "^ *$line" "$bridge")" = 1 ] || { echo "not once in the bridge: $line"; exit 1; }
done

{
    cat <<'OBJC'
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <assert.h>
#include <fcntl.h>
#include <mach/mach.h>
#include <mach/mach_vm.h>
#include <os/lock.h>
#include <pthread.h>
#include <stdatomic.h>
#include <sys/mman.h>
#include <sys/resource.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>
typedef unsigned long long u64;
#define WM_X86_ORDER
static u64 now_ns(void) { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW); }
static double tl_now(void) { return (double)now_ns() / 1e9; }
@interface Event : NSObject { @public _Atomic u64 value; } @end
@implementation Event - (uint64_t)signaledValue { return value; } @end
static id<MTLSharedEvent> nq_vor, nq_nach, m4_pres_done_event, m4_handoff_event;
static u64 nq_vor_n, nq_nach_n, m4_handoff_val;
#define P "abc0" "0000" "0000"        // how the made-up programs begin, each with four more digits
static u64 m4_ph_get(u64 h) { return h > 0x7000 ? 0 : ((u64)0xabc << 52) + h; }   // the pipelines of this library's own programs have no hash
static uint32_t m4_ph_marks(u64 h) { (void)h; return 0; }
// The handle of a buffer is where the processor sees it, and the GPU sees it somewhere else.
#define THERE 0x100000000000ull
static u64 m4_bmeta_lookup(u64 h, u64 *len) { (void)len; return h ? h + THERE : 0; }
static const uint8_t *m4_bmeta_cpu(u64 h) { return (const uint8_t *)(uintptr_t)h; }
@interface Chip : NSObject @end
@implementation Chip - (NSString *)name { return @"Made-up GPU"; } @end
static id<MTLDevice> device;
@interface Heap : NSObject { @public u64 at[4096]; } @end
@implementation Heap
- (NSData *)resolveCounterRange:(NSRange)r { return [NSData dataWithBytes:at + r.location length:r.length * sizeof(u64)]; } @end
static int hf_an(void) { return 1; }
static int hf_auslastung(void) { return 87; }
static void hw_hoch(_Atomic u64 *a, u64 b) { u64 is = atomic_load(a); while (is < b && !atomic_compare_exchange_weak(a, &is, b)) ; }
static _Atomic u64 ir_waits;
static int ir_on(void) { return 1; }
static int gk_on(void) { return 1; }
static int cm_whole(void) { return 0; }
static int gl_now(u64 picture) { return 2; }
static int rs_now(void) { return 0; }
OBJC
    cat "$root/tools/metal/bridge/error-reason.h"
    sed -n '/^\/\/ ---- begin zeittafel/,/^\/\/ ---- end zeittafel/p' "$bridge"
    sed -n '/^struct hf_auftrag {/,/^static u64 hf_bau_byte/p; /^static int hf_neu(/,/^}/p; /^static _Atomic u64 hf_gut, /p; /^static _Atomic u64 hf_fehler_ns, /p; /^static _Atomic u64 hf_fehler_ab, /p; /^static void hf_ende(/,/^}/p' "$bridge"
    sed -n '/^static void hf_sag(.*)  *\/\/ past/,/^}/p; /^static u64 hf_gezeigt(/p; /^static u64 hf_gemeldet(/,/^}/p' "$bridge"
    sed -n '/^#define M4_PROF_SLOTS/,/^#define M4_PROF_PASS_MAX_PIPES/p; /^struct m4_prof_pass {/,/^};/p; /^struct m4_prof_slot {/,/^};/p; /^static struct m4_prof_slot m4_prof_slots/p' "$bridge"
    sed -n '/^static inline int m4_marke_da(/p' "$bridge"
    cat "$root/tools/metal/bridge/program-marks.h"
    cat "$root/tools/metal/bridge/order-programs.h"
    sed -n '/^struct m4_cb_blackbox {/,/^static uint32_t m4_cb_bb_ring/p; /^static inline void m4_bb_note_[cr]s/,/^}/p' "$bridge"
    sed -n '/^enum { VA_RECHNEN, /p; /^static u64 va_n\[4\]/p' "$bridge"
    cat "$root/tools/metal/bridge/group-counts.h"
    cat "$root/tools/metal/bridge/hang-dump.h"
    cat <<'OBJC'
static char *text;                                      // the file that was read last
static const char *dir;
static int have(u64 submission, const char *end) { char p[1200]; snprintf(p, sizeof p, "%s/hang-%llu%s", dir, submission, end); return !access(p, R_OK); }
static size_t get(u64 submission, const char *end)
{
    char p[1200];
    snprintf(p, sizeof p, "%s/hang-%llu%s", dir, submission, end);
    FILE *const f = fopen(p, "rb");
    if (!f) { printf("there is no %s\n", p); exit(1); }
    fseek(f, 0, SEEK_END);
    const size_t n = (size_t)ftell(f);
    rewind(f);
    text = realloc(text, n + 1);
    assert(fread(text, 1, n, f) == n);
    text[n] = 0;
    fclose(f);
    return n;
}
static int count(const char *what) { int n = 0; for (const char *p = text; (p = strstr(p, what)); p++) n++; return n; }
static void missing(int line, const char *what, int is)
{
    const size_t n = strlen(text);
    printf("line %d: \"%s\" %s in\n%.5000s\n[...]\n%s", line, what, is ? "should not be" : "is missing", text, n > 13000 ? text + n - 8000 : "");
    exit(1);
}
#define SAYS(what) do { if (!strstr(text, what)) missing(__LINE__, what, 0); } while (0)
#define SAYS_NOT(what) do { if (strstr(text, what)) missing(__LINE__, what, 1); } while (0)
static char told[256];
#define SAYS_F(...) do { snprintf(told, sizeof told, __VA_ARGS__); SAYS(told); } while (0)
static NSError *lost(long inner) { return [NSError errorWithDomain:@"MTL4CommandQueueErrorDomain" code:1 userInfo:@{NSUnderlyingErrorKey: [NSError errorWithDomain:@"IOGPUCommandQueueErrorDomain" code:inner userInfo:nil]}]; }

// ---- orders as the bridge makes them ----
static u64 w[40000], words, submission;
static struct m4_cb_blackbox bb;
static uint32_t *memory;                                // the title's: numbers of groups, 16 bytes for each call, so 256 to a page
static uint32_t cut[8192];                              // the bridge's own
static int calls, marks_of = -1;
static uint8_t constants[32];
struct made { int place, number, marks; u64 submission, zt; int queue; double at; };
static void begin(void)                                 // of a submission. Its commands stand in w before they are encoded
{
    words = 0;
    calls = 0;
    submission++;
    memset(&bb, 0, sizeof bb);
    for (int k = 0; k < OP_KINDS; k++) op_open[k].n = op_open[k].all = 0;
}
enum { DISPATCH = 12, TOLD = 17 };
static void direct(u64 program, u64 x, u64 y, u64 z)
{
    u64 *const o = w + words + 1;
    memset(o, 0, 11 * 8);
    w[words] = DISPATCH << 16 | 1;
    o[0] = program; o[3] = (u64)(uintptr_t)constants; o[4] = 8; o[5] = x; o[6] = y; o[7] = z; o[8] = o[9] = 8; o[10] = 1 | 1ull << 32;
    words += DISPATCH;
}
static void by_memory(int kind, u64 program, int at, int records)
{
    u64 *const o = w + words + 1;
    memset(o, 0, 16 * 8);
    w[words] = TOLD << 16 | 2;
    o[0] = (u64)kind; o[1] = (u64)(uintptr_t)memory; o[2] = (u64)at * 16; o[3] = 16; o[4] = (u64)records;
    if (records > 1) { o[5] = (u64)(uintptr_t)memory; o[6] = 60000; }
    if (kind == 2) { o[8] = program; o[11] = (u64)(uintptr_t)constants; o[12] = 12; o[13] = 4; o[14] = 4; o[15] = 1; }
    words += TOLD;
}
// Encodes the words from `from` on. Every third call has a barrier ahead of it, every fifth told one waits for its row, every seventh parts the encoder.
static void encode(u64 from, int as_cut)
{
    for (u64 at = from; at < words; at += w[at] >> 16) {
        const u64 *const o = w + at + 1;
        calls++;
        if (calls % 3 == 0) va_n[1][VA_RECHNEN][calls % 2]++;
        if ((w[at] & 0xffff) == 1) {
            m4_bb_note_cs(&bb, o[0]);
            bb.n_disp++;
            if (hd_is > 0) hd_direct(at, o, &bb, marks_of);
            continue;
        }
        if (o[0] != 2) { bb.n_ind_d++; if (hd_is > 0) hd_told(at, o, &bb, marks_of, (const uint8_t *)cut); continue; }
        if (calls % 5 == 0) { atomic_fetch_add(&ir_waits, 1); va_n[1][VA_RECHNEN][1]++; }
        if (calls % 7 == 0) { bb.n_ind_split++; bb.n_comp_enc++; }
        m4_bb_note_cs(&bb, o[8]);
        bb.n_ind_c++;
        if (hd_is > 0) hd_told(at, o, &bb, marks_of, as_cut ? (const uint8_t *)cut : NULL);
    }
}
static struct made commit(char kind, int queue, struct zt_warten wait)
{
    struct made m = { .place = (int)(m4_cb_bb_ring++ & 63), .queue = queue, .marks = marks_of, .submission = submission, .at = tl_now() };
    m4_cb_bb[m.place] = bb;
    op_close(m.place);
    memset(&bb, 0, sizeof bb);
    hf_dazu = (struct hf_zusatz){ .naht = wait.naht };
    m.number = hf_neu(kind, queue, submission, m.place, m4_cb_bb_ring, wait.anzeige, 0);
    m4_cb_bb[m.place].marken = marks_of + 1;
    hd_commit(m.place, m.number, submission, kind, queue, wait);
    m.zt = zt_neu(kind, queue, submission, wait, 0);
    marks_of = -1;
    return m;
}
static void over(struct made m, double from, double to, NSError *e, int played)
{
    hf_ende(m.number, !e);
    zt_ende(m.zt, from, to, e);
    hd_end(m.place, m.submission, e != nil || played, from, to, e, m.marks);
    if (m.marks >= 0) atomic_store(&m4_prof_slots[m.marks].in_use, 0);
}
// Time marks: a pass that draws, and two that calculate, of 1 ms each; those from number `gone` on are not written.
static void mark(double began, int gone)
{
    int k = 0;
    while (atomic_load(&m4_prof_slots[k].in_use)) k++;
    struct m4_prof_slot *const s = &m4_prof_slots[k];
    if (!s->passes) { s->passes = calloc(M4_PROF_MAX_PASS, sizeof *s->passes); s->heap = (id)[Heap new]; }
    s->n_ts = 6;
    s->n_pass = 3;
    s->ts_dropped = s->pass_dropped = 0;
    for (int i = 0; i < 3; i++) {
        s->passes[i] = (struct m4_prof_pass){ .kind = i ? 1 : 0, .n_pipes = 1, .s_idx = (uint16_t)(2 * i), .e_idx = (uint16_t)(2 * i + 1), .w = i ? 0 : 640, .h = i ? 0 : 360, .pipe_h = 0x7030 + (u64)i };
        s->passes[i].pipes[0] = 0x7030 + (u64)i;
        if (i) { s->passes[i].disp = 2; s->passes[i].ind_disp = 5; } else s->passes[i].direct_draws = 4;
    }
    Heap *const h = (Heap *)s->heap;
    for (int i = 0; i < 6; i++) h->at[i] = i < gone ? (u64)((began + (i / 2) * .001 + (i % 2) * .001) * 24e6) : 0;
    atomic_store(&s->in_use, 1);
    marks_of = k;
}
static const struct zt_warten none = { 0 };
static int stands;                                      // the GPU does: a part and a block that are handed over now are not over, but held here
static struct made held[2];
// A frame: a part, a block of the second queue, and the last part, which waits for it and has `many` calls of the 40 programs from `program` on, among them a dispatch in four. The last is open.
static struct made frame(int many, u64 program, int gone)
{
    begin();
    direct(program, 1, 2, 3);
    for (int i = 1; i < 20; i++) by_memory(2, program + (u64)i, i, 1);
    const u64 second = words;
    for (int i = 0; i < many; i++) if (i % 4 == 0) direct(program + (u64)(i % 40), (u64)i, 1, 1); else by_memory(2, program + (u64)(i % 40), i, 1);
    by_memory(0, 0, 3, 1);                              // a draw
    by_memory(1, 0, 4, 3);                              // an indexed one with three records and a count
    const u64 all = words;
    hd_begin((u64)(uintptr_t)w, words);
    words = second;
    encode(0, 0);
    const double t = tl_now();
    struct made part = commit('i', 0, none);
    nq_vor_n = submission;
    if (!stands) ((Event *)nq_vor)->value = submission;
    struct made block = commit('b', 1, (struct zt_warten){ submission, 0, 0 });
    nq_nach_n = submission;
    if (!stands) ((Event *)nq_nach)->value = submission;
    if (stands) { held[0] = part; held[1] = block; }
    else { over(part, t, t + .001, nil, 0); over(block, t + .001, t + .002, nil, 0); }
    words = all;
    m4_bb_note_rs(&bb, program + 50);
    bb.n_draw_direct += 4;
    bb.n_render = 1;
    if (gone >= 0) mark(t + .002, gone);
    bb.n_comp_enc = 1;
    if (gone >= 0) m4_prof_slots[marks_of].n_pass = 1;  // the one that draws is over, those that calculate are being made
    encode(second, 1);
    if (gone >= 0) m4_prof_slots[marks_of].n_pass = 3;
    return commit('4', 0, (struct zt_warten){ submission, 0, 0 });
}
static void wait_ms(int ms) { usleep((useconds_t)ms * 1000); }

static void hangs(void)
{
    // Frames that go well, until every ring has gone round. Two kinds of them by turns, so the one like the one that hangs is not the last one.
    for (int i = 0; i < 80; i++) {
        struct made m = frame(i & 1 ? 60 : 1500, i & 1 ? 0x2000 : 0x1000, 6);
        over(m, tl_now(), tl_now() + .003, nil, 0);
        wait_ms(4);
    }
    wait_ms(60);
    for (u64 s = 1; s <= submission; s++) assert(!have(s, ".txt"));

    // One does not end. The other queue has nothing to do with it, and what is handed over behind it neither.
    for (int i = 0; i < 1500; i++) memory[4 * i] = 5000 + (uint32_t)i;
    struct made bad = frame(1500, 0x1000, 3);
    const u64 number = submission, size = words;
    u64 *const stream = malloc(size * 8);
    memcpy(stream, w, size * 8);
    wait_ms(70);
    assert(!have(number, ".txt"));                      // 150 ms have not passed
    stands = 1;
    struct made behind = frame(60, 0x2000, 6);
    stands = 0;
    wait_ms(250);
    assert(have(number, ".txt") && !have(number + 1, ".txt"));
    get(number, ".txt");
    SAYS_F("==== submission %llu, part 3, main queue: not over for ", number);
    SAYS("ms, the driver says 87 % busy ====");
    SAYS("Made-up GPU, Version "); SAYS("\nin use: WINMAC_METAL_DIRECT_INDIRECT_COMPUTE=2 WINMAC_M4_GROUP_CHECK=1 WINMAC_M4_ROW_WAIT=1 WINMAC_M4_COUNTS_CLEAR=0 WINMAC_M4_RAY_START=0\n");
    SAYS("\nWINMAC_M4_PLAIN=7\n"); SAYS("\nWINMAC_A_FOLDER=<path>\n"); SAYS("\nWINMAC_ANOTHER_FOLDER=<path>\n"); SAYS("\nWINMAC_M4_DUMP_DIR=<path>\n"); SAYS_NOT("somebody");
    SAYS("kind 4 (4 the last part"); SAYS("dispatches 375 and 1125 indirect, draws 4 and 2 indirect");
    // Every call, more than the 1024 that the log keeps: 1500 that calculate and the two draws.
    assert(count("\ncall ") == 1502);
    SAYS_F("\ncall 1 | %u | 2 | 1 | " P "1000 | groups 0 1 1 | 8 8 1 | ", 12 + 19 * 17);
    SAYS_F(" | " P "1001 (ours) | dispatch told 5001 1 1 cut 77 78 79 at 0x%llx | 4 4 1 | ", (u64)(uintptr_t)memory + THERE + 16);
    SAYS(" | good 2: 1 1 1 | 101112131415161718191a1b\n");                        // the same call in the good order, and the constants
    SAYS_F("\ncall 10 | 473 | 2 | 2 | " P "1009 | dispatch told 5009 1 1 cut 77 78 79 at 0x%llx | 4 4 1 | 2 (1) row | good 10: 1 1 1 | ", (u64)(uintptr_t)memory + THERE + 9 * 16);
    SAYS(" | 4 4 1 | 0 (0) parted | good 8: 1 1 1 | "); SAYS(" | groups 8 1 1 | 8 8 1 | 0 (0) | good 9: 8 1 1 | "); SAYS(" | groups 40 1 1 | 8 8 1 | 0 (0) | good 41: 40 1 1 | ");
    SAYS("\ncall 1500 | "); SAYS("dispatch told 6499 1 1 cut 77 78 79 at "); SAYS(" | good 1500: 1 1 1 | ");
    SAYS(" | " P "1032 | draw told 5003 1 1 1 cut 77 78 79 80 at "); SAYS("indexed draw told 5004 1 1 1 5005 cut 77 78 79 80 81 at "); SAYS(", 3 records of 16 bytes, count "); SAYS("; 5005 1 1 1 5006; 5006 1 1 1 5007");
    SAYS_NOT("told ?"); SAYS("\nof these numbers, 0 are more than anybody can mean "); SAYS_NOT("GARBAGE");
    SAYS("\n== beside this file: .stream, its commands, .pages, the memory around the numbers\n");
    SAYS(" row"); SAYS(" parted"); SAYS("draws 1 to 6: " P "1032\n");
    SAYS_F("== the last order like it that went well: submission %llu, part 3 (kind 4), picture 0, 100 %% of the programs are the same, it took 3.000 ms; its numbers were read when it was over\n", number - 2);
    assert(count("\ngood ") == 1502);
    SAYS("== the orders of all queues, the 3 s before and all since");
    SAYS_F(" | second | %llu | b | ok | %llu of the main queue\n", number, number);
    SAYS_F("- | - | - | main | %llu | 4 | not reported yet | %llu of the second queue\n", number, number);
    assert(count(" | second | ") >= 70);
    SAYS("== the passes: 3, and 3 of their 6 time marks are there, the last one is number 3 so far"); SAYS("\nbegun and not known to have ended: pass 2\n"); SAYS_NOT("its work is done");
    SAYS("pass 1 | draws 640x360 | 0.000 | 1.000 | 1.000 | 1.000 | "); SAYS("pass 2 | calculates | 1.000 | - | - | 1.000 | 2 dispatches and 5 indirect"); SAYS("pass 3 | calculates | - | - | - | 1.000 | "); SAYS("structures, 0 copies, 0 others | pipe:0x7031\n");
    // The commands as they were, and the pages with the numbers.
    assert(get(number, ".stream") == size * 8 && !memcmp(text, stream, size * 8));
    const size_t pages = get(number, ".pages");
    assert(pages % (4096 + 16) == 0 && pages / (4096 + 16) >= 6);
    u64 head[2];
    memcpy(head, text, 16);
    assert(head[1] == 4096 && !(head[0] & 4095) && !memcmp(text + 16, (const void *)(uintptr_t)(head[0] - THERE), 4096));

    // Later looks: only what has changed. One number has, and one page is gone.
    memory[4 * 1001] = 4000000000u;
    assert(!munmap(memory + 4096, 16384));              // that of the calls 1025 to 2048
    wait_ms(330);
    get(number, ".txt");
    assert(count(": not over for ") == 2);
    SAYS("== what memory tells now: 1127 calls, "); SAYS("told 4000000000 1 1 GARBAGE cut 77 78 79, before 6001 1 1 cut 77 78 79\n"); assert(count("GARBAGE cut") == 1);
    wait_ms(1500);
    get(number, ".txt");
    assert(count(": not over for ") == 3 && count("== settings") == 1);
    // Then it is lost.
    over(bad, bad.at, tl_now(), lost(3), 0);
    ((Event *)nq_vor)->value = ((Event *)nq_nach)->value = submission;
    for (int i = 0; i < 2; i++) over(held[i], tl_now(), tl_now() + .001, nil, 0);
    over(behind, tl_now(), tl_now() + .001, nil, 0);
    wait_ms(150);
    get(number, ".txt");
    SAYS_F("==== submission %llu, part 3, main queue: LOST, error 1, inner 3, hang ==== ", number);
    const char *const end = strstr(text, "LOST, error 1");
    assert(strstr(end, "it ran on the GPU for 2") && strstr(end, "== what memory tells now: 1127 calls, ") && strstr(end, "told 4000000000 1 1 GARBAGE cut 77 78 79, before 6001"));
    assert(strstr(end, "told ? cut 77 78 79, before 6025 1 1 cut 77 78 79\n") && strstr(end, "\ncall 1502 told 5004 1 1 1 5005 cut"));       // all of them once more
    assert(strstr(end, "| 4 | ERROR 1, inner 3, hang | ") && strstr(end, "3 of their 6 time marks are there, the last one is number 3;"));
    assert(have(number, "-after.pages") && !have(number + 1, ".txt"));
    mmap(memory + 4096, 16384, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON | MAP_FIXED, -1, 0);
    free(stream);

    // One that takes long, and is done after all.
    for (int i = 0; i < 3; i++) { struct made m = frame(60, 0x2000, 6); over(m, tl_now(), tl_now() + .003, nil, 0); }
    struct made slow = frame(60, 0x2000, -1);
    wait_ms(230);
    over(slow, slow.at, tl_now(), nil, 0);
    wait_ms(80);
    get(submission, ".txt");
    SAYS(": not over for "); SAYS("it is over after all and went well"); SAYS("== no time marks"); SAYS("== what memory tells now: 47 calls, 0 of them something else");
    SAYS_NOT("LOST");

    // Lost before anybody noticed: the one file has it all. Then macOS runs nothing more: the first three of those say enough.
    const uint32_t was[2] = { memory[4 * 4], memory[4 * 5 + 1] };
    memory[4 * 4] = 0xffff0001u;                        // the indexed draw takes this one
    memory[4 * 5 + 1] = 70000;                          // and a call that calculates this one
    struct made quick = frame(60, 0x2000, 4);
    over(quick, tl_now(), tl_now() + .035, lost(11), 0);
    hd_finish();                                        // the process is ended right after this
    get(submission, ".txt");
    SAYS("LOST, error 1, inner 11, page fault"); SAYS("it ran on the GPU for 35.000 ms"); SAYS("== settings"); SAYS("\ncall 62 | "); SAYS("\ngood 62 | "); SAYS("4 of their 6 time marks are there, the last one is number 4;");
    assert(have(submission, ".stream") && have(submission, ".pages") && count("====") == 2);
    SAYS("indexed draw told 4294901761 1 1 1 "); SAYS(" 70000 1 GARBAGE cut 77 78 79"); SAYS_F("\nof these numbers, %d are more than anybody can mean ", count(" GARBAGE")); assert(count(" GARBAGE") >= 2);
    memory[4 * 4] = was[0]; memory[4 * 5 + 1] = was[1];
    struct made played = frame(60, 0x2000, 6);
    over(played, tl_now(), tl_now() + .004, nil, 1);
    wait_ms(80);
    get(submission, ".txt");
    SAYS("taken for lost (WINMAC_M4_ERHOLUNG_TEST)");
    const u64 before = submission;
    for (int i = 0; i < 10; i++) { struct made m = frame(20, 0x3000, -1); over(m, 0, 0, lost(4), 0); }
    wait_ms(200);
    int files = 0;
    for (u64 s = before + 1; s <= submission; s++) files += have(s, ".txt");
    assert(files == 3);

    // An order of the older queue: nothing is known of its contents, but what ran beside it is.
    submission++;
    const double t = tl_now();
    zt_ende(zt_neu('m', 2, submission, (struct zt_warten){ 0 }, 0), t, t + 5, [NSError errorWithDomain:@"MTLCommandBufferErrorDomain" code:2 userInfo:@{NSLocalizedDescriptionKey: @"Caused GPU Timeout Error (00000002:kIOGPUCommandBufferCallbackErrorTimeout)"}]);
    wait_ms(60);
    get(submission, "-other.txt");
    SAYS("other queue, kind m (m MetalFX"); SAYS("LOST, error 2, inner 2, timeout"); SAYS("== settings"); SAYS(" | second | "); SAYS_NOT(" | second | 1 | b |");      // the first was more than 3 s before

    // All of its marks are there: it is done, and only macOS has not said so. With many files the commands are written only when it takes longer.
    const int before_that = atomic_exchange(&hd_files, HD_WHOLE);
    struct made silent = frame(60, 0x2000, 6);
    wait_ms(230);
    get(submission, ".txt");
    SAYS("6 of their 6 time marks are there, the last one is number 6 so far"); SAYS("its work is done, and only the word of macOS about it is missing"); SAYS_NOT("begun and not known");
    assert(!have(submission, ".stream") && !have(submission, ".pages")); SAYS("\n== beside this file: nothing yet, behind the first 20 files only an order that stands for longer ");
    wait_ms(400);
    assert(have(submission, ".stream") && have(submission, ".pages"));
    over(silent, silent.at, tl_now(), nil, 0);
    atomic_store(&hd_files, HD_FILES);                  // and at some point only those that are lost get one
    silent = frame(60, 0x2000, 6);
    wait_ms(230);
    assert(!have(submission, ".txt"));
    over(silent, silent.at, tl_now(), lost(3), 0);
    hd_finish();
    get(submission, ".txt");
    SAYS("LOST, error 1, inner 3, hang"); SAYS("== settings"); assert(count("====") == 2 && have(submission, ".stream"));
    atomic_store(&hd_files, before_that);
    // After ten that were over after all it takes twice as long.
    wait_ms(60);
    const int back = hd_came_back;
    assert(back == 2);
    hd_came_back = 10;
    silent = frame(60, 0x2000, 6);
    wait_ms(230);
    assert(!have(submission, ".txt"));
    wait_ms(150);
    assert(have(submission, ".txt"));
    over(silent, silent.at, tl_now(), nil, 0);
    wait_ms(60);
    hd_came_back = back;

    // One that may not begin yet does not stand, and the time counts only from when it may.
    begin();
    direct(0x3000, 1, 1, 1);
    hd_begin((u64)(uintptr_t)w, words);
    encode(0, 0);
    nq_nach_n = submission;
    struct made waits = commit('4', 0, (struct zt_warten){ submission, 0, 0 });
    wait_ms(400);
    assert(!have(submission, ".txt"));
    ((Event *)nq_nach)->value = submission;
    wait_ms(100);
    assert(!have(submission, ".txt"));
    wait_ms(150);
    assert(have(submission, ".txt"));
    over(waits, waits.at, tl_now(), nil, 0);
    m4_handoff_val = 9;                                 // the same with the older queue
    begin();
    direct(0x3000, 1, 1, 1);
    hd_begin((u64)(uintptr_t)w, words);
    encode(0, 0);
    waits = commit('4', 0, (struct zt_warten){ 0, 0, 9 });
    wait_ms(300);
    assert(!have(submission, ".txt"));
    ((Event *)m4_handoff_event)->value = 9;
    wait_ms(60);
    over(waits, waits.at, tl_now(), nil, 0);
    wait_ms(60);
    assert(!have(submission, ".txt"));
    begin();                                            // but for a second it is not told to wait by a queue that works
    direct(0x3000, 1, 1, 1);
    hd_begin((u64)(uintptr_t)w, words);
    encode(0, 0);
    nq_nach_n = submission;
    waits = commit('4', 0, (struct zt_warten){ submission, 0, 0 });
    wait_ms(1500);
    get(submission, ".txt");
    SAYS("main queue: still waiting for another queue for 10"); assert(count("====") == 2);
    SAYS_F("the second %llu of %llu back;", ((Event *)nq_nach)->value, submission);
    ((Event *)nq_nach)->value = submission;
    over(waits, waits.at, tl_now(), nil, 0);
    m4_pres_done_event = (id)[Event new];               // and one that waits for the window has nothing to do with the GPU
    begin();
    direct(0x3000, 1, 1, 1);
    hd_begin((u64)(uintptr_t)w, words);
    encode(0, 0);
    waits = commit('4', 0, (struct zt_warten){ 0, 5, 0 });
    wait_ms(1300);
    assert(!have(submission, ".txt"));
    ((Event *)m4_pres_done_event)->value = 5;
    over(waits, waits.at, tl_now(), nil, 0);
}
static double took(int rounds, int on)                  // microseconds for a frame of the size of the largest seen: 30000 words, 530 calls that calculate
{
    begin();
    for (int i = 0; i < 530; i++) if (i % 6 == 0) direct(0x1000 + (u64)(i % 400), 1, 1, 1); else by_memory(2, 0x1000 + (u64)(i % 400), i, 1);
    const u64 all = words;
    words = 30000;                                      // what is behind the calls is only copied
    const u64 t = now_ns();
    for (int r = 0; r < rounds; r++) {
        submission++;
        if (on) hd_begin((u64)(uintptr_t)w, words);
        words = all;
        encode(0, 0);
        words = 30000;
        over(commit('4', 0, none), 1, 1.001, nil, 0);
    }
    return (double)(now_ns() - t) / rounds / 1000;
}
int main(int argc, char **argv)
{
    @autoreleasepool {
        nq_vor = (id)[Event new]; nq_nach = (id)[Event new]; m4_pres_done_event = (id)[Event new]; m4_handoff_event = (id)[Event new];
        ((Event *)m4_pres_done_event)->value = 1ull << 60;
        device = (id)[Chip new];
        dir = getenv("WINMAC_M4_DUMP_DIR");
        memory = mmap(NULL, 1 << 16, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0);
        for (int i = 0; i < 4096; i++) for (int k = 0; k < 4; k++) memory[4 * i + k] = 1;
        for (int i = 0; i < 8192; i++) cut[i] = 77 + (uint32_t)i;
        for (int i = 0; i < 32; i++) constants[i] = (uint8_t)(0x10 + i);
        const int off = !strcmp(argv[argc - 1], "off");
        if (off) {                                      // nothing is kept, and nothing is written
            struct made m = frame(60, 0x1000, 6);
            wait_ms(300);
            over(m, 1, 2, lost(3), 0);
            assert(!hd_is && !hd_open.call && !hd_work && !hd_cases && !hd_submissions && !hd_past[1].nr);
            for (int i = 0; i < HD_RING; i++) assert(!hd_orders[i].nr && !hd_streams[i].word);
            puts("ok, off");
            return 0;
        }
        if (!strcmp(argv[argc - 1], "elsewhere")) {     // the folder it is told cannot be written to
            const int none = argc > 2;                  // and no other either
            if (none) setrlimit(RLIMIT_NOFILE, &(struct rlimit){ 3, 3 });
            hd_begin((u64)(uintptr_t)w, 1);
            assert(none ? !hd_is && !hd_work : hd_is == 1);
            if (none) return 0;
            dir = hd_dir;
            struct made m = frame(60, 0x1000, 6);
            over(m, tl_now(), tl_now() + .003, lost(3), 0);
            hd_finish();
            assert(have(submission, ".txt") && have(submission, ".stream") && have(submission, ".pages"));
            puts(hd_dir);
            return 0;
        }
        if (!strcmp(argv[argc - 1], "quick")) {
            took(200, 0);
            const double without = took(4000, 0);
            hd_begin((u64)(uintptr_t)w, 1);
            took(200, 1);
            assert(!strcmp(hd_dir, argv[1]));
            printf("a submission with 30000 words and 530 calls takes the processor %.1f us more with it, on the thread that makes it and the one that hears of its end\n", took(4000, 1) - without);
            return 0;
        }
        hangs();
        puts("ok");
    }
    return 0;
}
OBJC
} > "$tmp/check.m"

flags="-Wall -Wno-unused-function -Wno-unused-variable -Wno-unguarded-availability-new -Wno-format -fobjc-arc -mmacosx-version-min=26.0 -framework Foundation -framework Metal"
clang $flags -fsanitize=address,undefined "$tmp/check.m" -o "$tmp/check"
clang $flags -O2 "$tmp/check.m" -o "$tmp/quick"
mkdir "$tmp/out"
unset WINMAC_M4_DUMP_DIR
"$tmp/check" off
"$tmp/quick" off
export WINMAC_M4_PLAIN=7 WINMAC_A_FOLDER=/folder/somebody/x 'WINMAC_ANOTHER_FOLDER=Z:\folder\somebody' WINMAC_SHADER_REPLACE="0123456789abcdef,abc0""000000001001"
WINMAC_M4_DUMP_DIR="$tmp/out" "$tmp/check" 2>"$tmp/said" || { tail -3 "$tmp/said"; exit 1; }
rm -f "$tmp"/out/hang-*
WINMAC_M4_DUMP_DIR="Z:$(printf %s "$tmp/out" | tr / '\\')" "$tmp/quick" "$tmp/out" quick 2>"$tmp/said" || { tail -3 "$tmp/said"; exit 1; }
# A folder that cannot be written to: the files go to a new one among the temporary files, and the log says why and where. Without that one it is off, and leaves nothing behind.
there="$(WINMAC_M4_DUMP_DIR="$tmp/check.m" "$tmp/quick" elsewhere 2>"$tmp/said")" || { tail -3 "$tmp/said"; exit 1; }
case "$there" in "$(getconf DARWIN_USER_TEMP_DIR)"winmac-hangs-*) rm -f "$there"/hang-*; rmdir "$there" ;; *) echo "not among the temporary files: $there"; exit 1 ;; esac
said() { grep -qF "$1" "$tmp/said" || { echo "the log does not say: $1"; tail -3 "$tmp/said"; exit 1; }; }
said "nothing can be written to the folder it names (Not a directory). The launcher lets the game write to few places. This is one of them, and the files go there: $there"
WINMAC_M4_DUMP_DIR="$tmp/check.m" "$tmp/quick" none elsewhere 2>"$tmp/said" || { tail -3 "$tmp/said"; exit 1; }
said "nothing can be written to the folder it names (Too many open files), nor to one for temporary files (Too many open files): off"
[ -z "$(find "$(getconf DARWIN_USER_TEMP_DIR)" -maxdepth 1 -name 'winmac-hangs-*' -newer "$tmp/check.m" 2>/dev/null)" ] || { echo "an empty folder is left behind"; exit 1; }
echo "ok, a folder that cannot be written to"
