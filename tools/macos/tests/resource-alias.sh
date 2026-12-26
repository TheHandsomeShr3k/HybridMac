#!/bin/sh
# Memory with two GPU addresses must read the same through both, with WINMAC_M4_VIS_ALIAS=1 and =2. Needs a GPU with Metal 4, no game.
#
# Builds the Objective-C source inside metal-bridge.sh with a main of its own, and hands command words to its real submit. One piece of memory has two Metal
# buffers (two addresses), another has one. Programs write through one address and read through the other, in chains written down here and in random ones; the
# words' barriers are marked as winmac.exe marks them: with bit 35 only where all that they name has one address. Every number read must be the one written last.
#
#   resource-alias.sh [ROUNDS]      each chain so often (default 6), and 40 random ones a round
#
# The last run marks every barrier with bit 35, also where it is wrong. No barrier is missing there, they only lack the option: if that does not find old
# numbers, the other runs prove nothing on this GPU.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/hybridmac-alias.XXXXXX")"
trap 'rm -f "$tmp/check.m" "$tmp/check" "$tmp/ausgabe"; rmdir "$tmp"' EXIT

{
    sed -n "/<<'OBJC'\$/,/^OBJC\$/p" "$root/tools/macos/metal-bridge.sh" | sed '1d;$d'
    cat <<'TEST'

#include <sys/mman.h>
static NSString *const PROGRAMS = @R"MSL(
#include <metal_stdlib>
using namespace metal;
struct A { device uint *p; device atomic_uint *found; uint value, count; };
static uint of(uint i, uint value) { return (i * 2654435761u) ^ (value * 40503u + 7u); }
kernel void put(constant A &a [[buffer(2)]], uint i [[thread_position_in_grid]]) { a.p[i] = of(i, a.value); }
kernel void see(constant A &a [[buffer(2)]], uint i [[thread_position_in_grid]]) { if (a.p[i] != of(i, a.value)) atomic_fetch_add_explicit(a.found, 1, memory_order_relaxed); }
struct P { float4 at [[position]]; };
vertex P all(uint i [[vertex_id]]) { return { float4(i == 1 ? 3 : -1, i == 2 ? 3 : -1, 0, 1) }; }
fragment void look(P p [[stage_in]], constant A &a [[buffer(2)]]) { uint i = uint(p.at.y) * 64 + uint(p.at.x); if (i < a.count && a.p[i] != of(i, a.value)) atomic_fetch_add_explicit(a.found, 1, memory_order_relaxed); }
vertex P vsee(uint i [[vertex_id]], constant A &a [[buffer(2)]]) { uint k = i / 3; if (a.p[k] != of(k, a.value)) atomic_fetch_add_explicit(a.found, 1, memory_order_relaxed); return { float4(-2, -2, 0, 1) }; }
)MSL";
struct args { u64 p, found; uint32_t value, count; };
enum { BYTES = 1 << 20, SLOTS = 4096, NARROW = 35 };
static id<MTLBuffer> twice[2], once, copied, found;     // the same pages twice; memory with one address; the library's copies go there; numbers that were old
static id<MTLTexture> target;
static u64 p_put, p_see, p_look, p_vsee;
static u64 words[1 << 15], n_words, serial_no;
static struct args args[SLOTS];
static uint32_t n_args, count, value[2], next_value = 1;       // value: what the memory with two addresses and that with one hold
static int all_narrow, in_pass;
static _Atomic u64 completion, errors, gpu_ns;

static u64 handle(id o) { return (u64)(uintptr_t)(__bridge void *)o; }
static void word(u64 kind, u64 flags, int n, const u64 *o) { words[n_words++] = kind | (u64)(n + 1) << 16 | flags; for (int i = 0; i < n; i++) words[n_words++] = o[i]; }
static void barrier(int narrow) { word(K_BARRIER, narrow || all_narrow ? 1ull << NARROW : 0, 0, NULL); }
static struct args *arg(u64 at, uint32_t v)
{
    struct args *a = &args[n_args];
    *a = (struct args){ at, found.gpuAddress + 4 * n_args, v, count };
    n_args++;
    return a;
}
static void dispatch(u64 pipeline, id<MTLBuffer> b, uint32_t v) { word(K_DISPATCH, 0, 11, (u64[]){ pipeline, 0, 0, (u64)(uintptr_t)arg(b.gpuAddress, v), sizeof(struct args), count / 64, 1, 1, 64, 1, 1 }); }
static void pass_begin(void)
{
    u64 o[52] = { handle(target), 0, 0, 0, 0 };
    o[48] = o[49] = 64; o[50] = o[51] = 1;
    word(K_PASS, 0, 52, o);
    word(K_VIEWPORTS, 0, 4, (u64[]){ 1, 0, (u64)0x42800000 << 32 | 0x42800000, (u64)0x3f800000 << 32 });
    word(K_SCISSORS, 0, 3, (u64[]){ 1, 0, 64ull << 32 | 64 });
    in_pass = 1;
}
static void pass_end(void) { word(K_END_PASS, 0, 0, NULL); in_pass = 0; }
static void draw(u64 pipeline, u64 stage, id<MTLBuffer> b, uint32_t v, u64 vertices)
{
    word(K_RENDER_PIPELINE, 0, 2, (u64[]){ pipeline, 0 });
    word(K_ARGS, 0, 5, (u64[]){ stage, (u64)(uintptr_t)arg(b.gpuAddress, v), sizeof(struct args), 0, 0 });
    word(K_DRAW, 0, 5, (u64[]){ 3, 0, vertices, 1, 0 });
}
static void hand_in(void)
{
    if (!n_words) return;
    struct submit_args s = { (u64)(uintptr_t)words, n_words, 0, 0, 0 };
    submit(&s);
    if (!s.ok) { printf("a submission was refused at word %llu\n", s.bad); exit(2); }
    serial_no = s.serial;
    n_words = 0;
}
// Signs: a b write through the first or second address of the memory with two, A B read through it; s S write and read memory with one address; D pixels and V vertices read
// through the second; W a barrier about the memory with two, N one about the other alone; | another encoder, # another submission, c C the library copies to and from it through the first
// address, which the title's barriers say nothing about.
static void step(char z)
{
    if (in_pass && strchr("abABsS|#cC", z)) pass_end();
    if (!in_pass && strchr("DV", z)) pass_begin();
    switch (z) {
    case 'a': case 'b': value[0] = next_value++; dispatch(p_put, twice[z == 'b'], value[0]); break;
    case 'A': case 'B': dispatch(p_see, twice[z == 'B'], value[0]); break;
    case 's': value[1] = next_value++; dispatch(p_put, once, value[1]); break;
    case 'S': dispatch(p_see, once, value[1]); break;
    case 'D': draw(p_look, 1, twice[1], value[0], 3); break;
    case 'V': draw(p_vsee, 0, twice[1], value[0], 3 * (count < 4096 ? count : 4096)); break;
    case 'W': barrier(0); break;
    case 'N': barrier(1); break;
    case '|': pass_begin(); pass_end(); break;
    case '#': hand_in(); break;
    case 'c': word(K_COPY, 0, 5, (u64[]){ handle(copied), 0, handle(twice[0]), 0, count * 4ull }); value[0] = 0; break;
    case 'C': word(K_COPY, 0, 5, (u64[]){ handle(twice[0]), 0, handle(once), 0, count * 4ull }); value[1] = value[0]; break;
    }
}
static u64 longest;
static u64 run(const char *chain)
{
    const u64 before = atomic_load(&gpu_ns);
    n_args = 0;
    memset(found.contents, 0, found.length);
    for (const char *z = chain; *z; z++) step(*z);
    if (in_pass) pass_end();
    hand_in();
    struct wait_args wait = { serial_no, 5000, 0 };
    wait_serial(&wait);
    if (wait.done < serial_no || atomic_load(&errors)) { printf("the GPU did not finish, or reported an error\n"); exit(2); }
    const u64 took = atomic_load(&gpu_ns) - before;
    if (took > longest) longest = took;
    u64 old = 0;
    for (uint32_t i = 0; i < n_args; i++) old += ((uint32_t *)found.contents)[i];
    return old;
}
static uint32_t dice(void) { static uint32_t x = 2463534242u; x ^= x << 13; x ^= x >> 17; x ^= x << 5; return x; }
// A chain a title could write: between two uses of some memory of which one writes there is a barrier that names it, anywhere between them.
static void random_chain(char *z, int steps)
{
    int dirty[2] = { 1, 1 };                            // may something of it still be under way, or be written by the next
    char *const end = z + 6 * steps;
    *z++ = 'W';
    dirty[0] = dirty[1] = 0;
    while (z < end - 6) {
        const uint32_t w = dice() % 16;
        const char op = "aabbABABssSSDVcC"[w];
        const int one = op == 's' || op == 'S';
        if (op == 'c' || op == 'C') {
            if (dice() % 3 == 0) *z++ = "N|#"[dice() % 3];
            *z++ = op;
            dirty[0] = dirty[1] = 0;
            continue;
        }
        // Before every use: the barrier that names the memory, and others about memory with one address around it.
        if (dirty[one]) {
            if (dice() % 3 == 0) *z++ = 'N';
            if (dice() % 5 == 0 && op != 'D' && op != 'V') *z++ = '|';
            if (dice() % 7 == 0) *z++ = '#';
            *z++ = one ? 'N' : 'W';
            dirty[one] = 0;
            if (dice() % 4 == 0) *z++ = 'N';
        }
        if (dice() % 9 == 0) *z++ = "|#"[dice() % 2];
        *z++ = op;
        dirty[one] = 1;                                 // reads too: the next may write
    }
    *z = 0;
}
int main(int argc, char **argv)
{
    const int rounds = argc > 1 ? atoi(argv[1]) : 6;
    all_narrow = argc > 2 && !strcmp(argv[2], "narrow");
    struct init_args i = { ABI, 0, (u64)(uintptr_t)&completion, (u64)(uintptr_t)&errors, (u64)(uintptr_t)&gpu_ns };
    init(&i);
    if (!i.ok || !metal4_active()) { printf("skipped: no Metal 4 here (%s)\n", i.err); return 77; }
    void *pages = mmap(NULL, BYTES, PROT_READ | PROT_WRITE, MAP_ANON | MAP_PRIVATE, -1, 0);
    const MTLResourceOptions how = MTLResourceStorageModeShared | MTLResourceHazardTrackingModeUntracked;
    for (int k = 0; k < 2; k++) twice[k] = [device newBufferWithBytesNoCopy:pages length:BYTES options:how deallocator:nil];
    once = [device newBufferWithLength:BYTES options:how];
    copied = [device newBufferWithLength:BYTES options:how];
    found = [device newBufferWithLength:4 * SLOTS options:how];
    for (uint32_t k = 0; k < BYTES / 4; k++) ((uint32_t *)copied.contents)[k] = (k * 2654435761u) ^ 7u;       // value 0
    MTLTextureDescriptor *t = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm width:64 height:64 mipmapped:NO];
    t.usage = MTLTextureUsageRenderTarget;
    t.storageMode = MTLStorageModePrivate;
    target = [device newTextureWithDescriptor:t];
    NSError *e = nil;
    id<MTLLibrary> l = [device newLibraryWithSource:PROGRAMS options:nil error:&e];
    if (!l || twice[0].gpuAddress == twice[1].gpuAddress) { printf("cannot start: %s\n", e.localizedDescription.UTF8String ?: "one address only"); return 2; }
    p_put = hand_out([device newComputePipelineStateWithFunction:[l newFunctionWithName:@"put"] error:&e]);
    p_see = hand_out([device newComputePipelineStateWithFunction:[l newFunctionWithName:@"see"] error:&e]);
    for (int k = 0; k < 2; k++) {
        MTLRenderPipelineDescriptor *d = [MTLRenderPipelineDescriptor new];
        d.vertexFunction = [l newFunctionWithName:k ? @"vsee" : @"all"];
        d.fragmentFunction = k ? nil : [l newFunctionWithName:@"look"];
        d.colorAttachments[0].pixelFormat = MTLPixelFormatRGBA8Unorm;
        const u64 p = hand_out([device newRenderPipelineStateWithDescriptor:d error:&e]);
        if (k) p_vsee = p; else p_look = p;
    }
    if (!p_put || !p_see || !p_look || !p_vsee) { printf("cannot start: %s\n", e.localizedDescription.UTF8String); return 2; }
    for (id<MTLAllocation> a in @[ twice[0], twice[1], once, copied, found, target ]) make_resident(a);
    // Each first reads through the other address, so that the old numbers are in the GPU's caches.
    static const char *const chains[] = {
        "WaWBWaWB", "WaWAWbWA",                         // written, a barrier that names it, read
        "WaWBWaWNB", "WaWBWaNWB",                       // one about other memory behind it, or in front
        "WaWBWasWNSB", "WaWBWasNSWB",                   // with work in between
        "WaWBWaW|B", "WaWBWa|WB", "WaWBWaN|WB",         // the encoder ends between them; the barrier is at its end, or at the start of the next
        "WaWBWaNsN|sNsWB", "WaWBWasNsW|sNsB",
        "WaWBWaW#B", "WaWBWa#WB", "WaWBWaN#sNsWB",      // a submission does
        "WaWBWaN#sNsW#sNsB", "WaWBWaNs|sN|sW|NsB",
        "WcWBWcWB", "WaWBcB", "WaWBcNsN|sNB",           // the library's copies: it waits for what is before them, and what comes next waits for them
        "WaWAWbN|CS", "WaWAWbNsN|CNS", "WaWAWbNsN#CS", "WaWBcN#B", "WaWDcND",
        "WaWDWaWDWaNWD", "WaWVWaWVWaNWV",               // read by pixels and vertices
        "WaWVWaNsW|sNVB", "WaWDWbWsN|sNDA",
        "sNSNsNSNsN|SNsN#S", "sNSNsN|NSNsNNS",             // memory with one address, only narrow ones
    };
    u64 wrong = 0, of = 0, bad_random = 0, random = 0;
    static const uint32_t sizes[] = { 4096 / 4, 65536 / 4, BYTES / 4 };
    for (int s = 0; s < 3; s++) {
        count = sizes[s];
        for (size_t k = 0; k < sizeof chains / sizeof *chains; k++) {
            int bad = 0;
            for (int r = 0; r < rounds; r++) @autoreleasepool { run("WaWcWbW"); bad += run(chains[k]) != 0; }
            of += (u64)rounds;
            wrong += (u64)bad;
            if (bad && !all_narrow) printf("  %-24s %7u bytes: old numbers in %d of %d\n", chains[k], count * 4, bad, rounds);
        }
        for (int r = 0; r < 40 * rounds; r++) @autoreleasepool {
            char z[6 * 40 + 8];
            random_chain(z, 40);
            const int bad = run(z) != 0;
            random++;
            bad_random += (u64)bad;
            if (bad && !all_narrow) printf("  %7u bytes: old numbers in %s\n", count * 4, z);
        }
    }
    printf("chains with old numbers: %llu of %llu; random ones: %llu of %llu; longest job %.1f ms\n", wrong, of, bad_random, random, longest / 1e6);
    for (int stufe = 1; stufe < 3; stufe++) {
        u64 ohne = 0, mit = 0;
        for (int k = 0; k < VA_STELLEN; k++) { ohne += va_n[stufe][k][0]; mit += va_n[stufe][k][1]; }
        if (ohne + mit) printf("barriers with the option %llu, without %llu\n", mit, ohne);
    }
    return all_narrow ? !(wrong && bad_random) : wrong || bad_random;
}
TEST
} > "$tmp/check.m"

xcrun clang -arch arm64 -O1 -mmacosx-version-min=26.0 -fobjc-arc -w -I"$root/tools/metal/bridge" "$tmp/check.m" "$root/tools/macos/dualsense.m" -o "$tmp/check" \
    -framework Metal -framework MetalFX -framework QuartzCore -framework Foundation -framework AppKit -framework GameController -framework CoreHaptics -framework IOKit -lz

# The Metal switches a game starts with.
schalter() {
    /usr/bin/python3 -B - "$root/tools/starter/kern/grundschalter.json" <<'PY'
import json, sys
for name, wert in (paar for gruppe in json.load(open(sys.argv[1])).values() for paar in gruppe.items()):
    if name.startswith(('WINMAC_M4_', 'WINMAC_METAL4', 'WINMAC_METAL_RESIDENCY', 'WINMAC_METAL_SERIAL')) and isinstance(wert, str) and '/' not in wert and ' ' not in wert:
        print(f'{name}={wert}')
PY
}
lauf() {        # what it is, the switch, its arguments
    was=$1 stufe=$2; shift 2
    r=0
    # shellcheck disable=SC2046
    env $(schalter) WINMAC_M4_VIS_ALIAS="$stufe" "$tmp/check" "$@" > "$tmp/ausgabe" 2>&1 || r=$?
    echo "$was:"
    grep -v -e '^winmac_metal' -e '^GPUCLOCK' "$tmp/ausgabe" | sed 's/^/  /'
    if [ "$r" = 77 ]; then exit 0; fi
    if [ "$r" != 0 ]; then echo "FAILED ($r)"; exit 1; fi
}
runden=${1:-6}
lauf "WINMAC_M4_VIS_ALIAS=1" 1 "$runden"
lauf "WINMAC_M4_VIS_ALIAS=2" 2 "$runden"
lauf "WINMAC_M4_VIS_ALIAS=2 with wrong marks (must find old numbers)" 2 "$runden" narrow
echo "Metal resource alias tests passed"
