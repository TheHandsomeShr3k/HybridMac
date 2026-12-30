#!/bin/sh
# Which barriers get MTL4VisibilityOptionResourceAlias with WINMAC_M4_VIS_ALIAS=3, and what a program that traces rays starts behind with WINMAC_M4_RAY_START=5, 6 and 8. Needs a GPU with Metal 4, no game.
#
# Command words go through the real submit of metal-bridge.sh, and every call to Metal's encoders is looked at as it is made. A test program writes memory with two addresses
# through the one and reads it through the other: between the two there must be a barrier with the option that is behind the writing. resource-alias.sh sees what is missing
# only where this GPU then reads old numbers; here it is seen each time. The other half: as long as every word says that nothing needs the option, no barrier has it. And no
# program that traces rays is the first work of its encoder, nor right behind the option.
#
#   option-places.sh [CHAINS]       so many chains of random words for each set of switches (default 400)
#   OPTION_TRACE=1                  prints what Metal is told for each chain written down here
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-option.XXXXXX")"
trap 'rm -f "$tmp/check" "$tmp/out"; rmdir "$tmp"' EXIT

"$root/tools/macos/tests/with-bridge.sh" "$tmp/check" <<'TEST'
static NSString *const PROGRAMS = @R"MSL(
#include <metal_stdlib>
using namespace metal;
struct A { device uint *p; uint value, all; };
kernel void put(constant A &a [[buffer(2)]], uint i [[thread_position_in_grid]]) { a.p[i] = a.value + i; }
kernel void see(constant A &a [[buffer(2)]], uint i [[thread_position_in_grid]]) { if (a.p[i] == 0xffffffff) a.p[i] = 0; }
vertex float4 all(uint i [[vertex_id]], constant A &a [[buffer(2)]]) { return float4(i == 1 ? 3 : -1, i == 2 ? 3 : -1, a.p[i] == 0xffffffff ? 1 : 0, 1); }
fragment float4 paint(constant A &a [[buffer(2)]]) { return a.p[0] == 0xffffffff ? 0 : 1; }
fragment float4 paint_and_put(constant A &a [[buffer(2)]]) { a.p[0] = a.value; return 1; }
)MSL";
enum { BYTES = 1 << 16, NARROW = 35, NEAR = 36, WIDE = 37, START = 38, ANY = 33, FREES = 33 };
struct args { u64 p; uint32_t value, all; };
// ---- what is known of the memory with two addresses ----
// Of a program: traces rays, is called indirectly, its counts are cut first, writes, uses other memory, uses the second address, its counts lie in other memory.
enum { RAYS = 2, INDIRECT = 4, CLAMPED = 8, WRITES = 16, OTHER = 32, SECOND = 64, ELSEWHERE = 128 };
enum { PROGRAMS_, BLOCKS, CORNERS, PIXELS, WHO };       // who uses it: programs and copies on the main queue, or in a block on the second one, a draw's corners, its pixels
// Through which address it was written last (1, 2), by which stage; block: in which one on the second queue, if so.
// open: for whom no barrier with the option is between that and now.
static struct { int of, open[WHO]; u64 block; MTLStages stage; } dirty;
// The last block the main queue has waited for, as an encoder begins: for all there are, or for one whose answers the title may read.
static u64 waited;
static void look_at_blocks(void) { const u64 to = nq_offen ? aw_bis_n : nq_nach_n; if (to > waited) waited = to; }
static __unsafe_unretained id<MTLComputePipelineState> set;     // of the open compute encoder
static __unsafe_unretained id bound;                    // its argument table
static int coming[4096], n_coming, at_coming;           // the programs of this submission, in order
static int draws[4096], n_draws, at_draw;               // of a draw, by who uses the memory: 1 reads through the second address, 2 writes through the first
// What the bridge gives a program: the addresses in its argument tables, and where the CPU sees them.
static struct { MTLGPUAddress gpu; const uint8_t *cpu; u64 bytes; } made[4096];
static struct { __unsafe_unretained id table; MTLGPUAddress at[8]; } tables[32];
static int n_made;
// Of this encoder: work: how much it has; last: its last barrier, 1 with the option, 2 without; since: work behind the last one with it. light: the bridge's small programs.
static int in_block, corners_waited, work, light, last, since;
static int bad, trace, options, plain, rays, clamps, copied, builds, checking;
static char book[8192];
static int written;
static const char *chain = "";
static void note(char c) { if (written < (int)sizeof book - 1) { book[written++] = c; book[written] = 0; } }
static void wrong(const char *what) { if (bad++ < 12) printf("  %s\n    words %s\n    told  %s\n", what, chain, book); }
static id<MTLBuffer> twice[2], once, counts, pool, sizes, copies;
static u64 p_put[2], p_see[2], p_draw, p_put_draw;      // the second of each program traces rays, for all the bridge knows
static const void *cpu(MTLGPUAddress a) { for (int k = n_made; k--;) if (a >= made[k].gpu && a < made[k].gpu + made[k].bytes) return made[k].cpu + (a - made[k].gpu); return NULL; }
static MTLGPUAddress *held(id table) { int k = 0; while (k < 31 && tables[k].table && tables[k].table != table) k++; tables[k].table = table; return tables[k].at; }
static int address_of(MTLGPUAddress a) { for (int k = 0; k < 2; k++) if (a >= twice[k].gpuAddress && a < twice[k].gpuAddress + BYTES) return k + 1; return 0; }
static int here(void) { return in_block ? BLOCKS : PROGRAMS_; }
static void reads(int by, int who) { if (by && dirty.of && dirty.of != by && dirty.open[who]) wrong("written through one address, read through the other, and no barrier with the option between"); }
static void writes(int by, int who, MTLStages stage)
{
    if (!by) return;
    if (dirty.of && dirty.of != by && dirty.open[who]) wrong("written through both addresses, and no barrier with the option between");
    dirty.of = by; dirty.stage = stage; dirty.block = in_block ? nq_nach_n + 1 : 0;
    for (int k = 0; k < WHO; k++) dirty.open[k] = 1;
}
static void barrier_told(MTLStages after, MTLStages before, NSUInteger visibility, int compute, int across)
{
    const int option = (visibility & MTL4VisibilityOptionResourceAlias) != 0;
    note(option ? 'O' : 'o');
    (option ? options++ : plain++);
    if (compute) { if (option) since = 0; last = option ? 1 : work ? 2 : last; }
    // A block is behind all that the main queue had before it. That one goes on beside it: what a block wrote holds there once it has waited for the block.
    const MTLStages all = MTLStageDispatch | MTLStageBlit | MTLStageAccelerationStructure;
    if (!option || (!in_block && dirty.block > waited)) return;
    if (compute) {
        // It is behind what the encoder has waited for as well: behind pixels only if it names all stages, as the one at the start.
        if (dirty.stage & all ? !(after & dirty.stage) : (after & all) != all) return;
        dirty.open[here()] = 0;
        return;
    }
    // One in a pass is behind its corners, and with them behind all they have waited for: the pixels of the pass before are often not in that.
    if (across ? !(after & dirty.stage) : (dirty.stage & MTLStageFragment) && !corners_waited) return;
    if (before & MTLStageVertex) dirty.open[CORNERS] = 0;
    if (before & MTLStageFragment) dirty.open[PIXELS] = 0;
}
// Whether it may go to the GPU: not without its own pipeline and arguments.
static int a_program(int counted, u64 groups)
{
    const MTLGPUAddress *const at = held(bound);
    // The counts that are cut, and the triangles that are copied, may lie in it.
    if (set && (set == clamp_batch_pso[0] || set == clamp_batch_pso[1])) {
        const struct clamp_job *j = (const struct clamp_job *)cpu(at[0]);
        note('c');
        if (!j) { wrong("counts are cut, and nobody knows whose"); return 0; }
        for (u64 k = 0; k < groups; k++) { reads(address_of(j[k].in_gpu), here()); reads(address_of(j[k].count_gpu), here()); }
        clamps++; work++; since++;
        return 1;
    }
    if (set && (set == rt_positions_pipeline() || set == rt_positions_batch_pipeline())) {
        const int many = set == rt_positions_batch_pipeline();
        const struct rt_pos_batch_job *j = (const struct rt_pos_batch_job *)cpu(at[0]);
        const uint32_t *n = (const uint32_t *)cpu(at[1]);
        note('g');
        if (many && (!j || !n)) { wrong("positions are copied, and nobody knows whose"); return 0; }
        if (many) for (uint32_t k = 0; k < *n; k++) reads(address_of(j[k].vb_gpu), here()); else reads(address_of(at[0]), here());
        copied++; work++; since++;
        return 1;
    }
    const u64 h = (u64)(uintptr_t)(__bridge void *)set;
    if (h != p_put[0] && h != p_put[1] && h != p_see[0] && h != p_see[1]) {
        note(set ? 'l' : '!');
        if (!set || bound == m4_arg_c) { wrong("a program of the title's without its pipeline"); return 0; }
        light++; work++; since++;
        return 1;
    }
    if (at_coming == n_coming) { wrong("more programs than there were words"); return 0; }
    const int what = coming[at_coming++], writer = (what & WRITES) != 0, ray = (what & RAYS) != 0, by = what & OTHER ? 0 : what & SECOND ? 2 : 1;
    const struct args *const a = (const struct args *)cpu(at[2]);
    note(ray ? (writer ? 'R' : 'r') : writer ? 'P' : 'p');
    if (h != (writer ? p_put : p_see)[ray] || counted != ((what & INDIRECT) != 0)) { wrong("another program than the word said"); return 0; }
    if (bound != m4_arg_c || !a || address_of(a->p) != by) { wrong("a program of the title's without its arguments"); return 0; }
    if (ray && checking) {
        rays++;
        if (!work) wrong("a program that traces rays is the first work of its encoder");
        else if (last == 1 && !since) wrong("a program that traces rays is right behind a barrier with the option");
        else if (last == 1) wrong("nothing waits between the barrier with the option and a program that traces rays");
    }
    if (writer) writes(by, here(), MTLStageDispatch); else reads(by, here());
    work++; since++;
    return 1;
}
static void a_draw(void)
{
    if (at_draw == n_draws) { wrong("more draws than there were words"); return; }
    const int what = draws[at_draw++];
    note(what ? 'D' : 'd');
    for (int who = CORNERS; who <= PIXELS; who++) {
        const int does = what >> 2 * (who - CORNERS) & 3;
        if (does & 1) reads(2, who);
        if (does & 2) writes(1, who, MTLStageFragment);
    }
}
static IMP put_in(Class c, SEL s, IMP (^with)(IMP was)) { Method m = class_getInstanceMethod(c, s); const IMP was = method_getImplementation(m), now = with(was); if (!class_addMethod(c, s, now, method_getTypeEncoding(m))) method_setImplementation(m, now); return was; }
static void look_at_barriers(Class c, int compute) API_AVAILABLE(macos(26.0))
{
    SEL i = @selector(barrierAfterEncoderStages:beforeEncoderStages:visibilityOptions:), q = @selector(barrierAfterQueueStages:beforeStages:visibilityOptions:), f = @selector(waitForFence:beforeEncoderStages:);
    put_in(c, i, ^(IMP was) { return imp_implementationWithBlock(^(id e, MTLStages a, MTLStages b, NSUInteger v) { barrier_told(a, b, v, compute, 0); ((void (*)(id, SEL, MTLStages, MTLStages, NSUInteger))was)(e, i, a, b, v); }); });
    put_in(c, q, ^(IMP was) { return imp_implementationWithBlock(^(id e, MTLStages a, MTLStages b, NSUInteger v) { barrier_told(a, b, v, compute, 1); ((void (*)(id, SEL, MTLStages, MTLStages, NSUInteger))was)(e, q, a, b, v); }); });
    put_in(c, f, ^(IMP was) { return imp_implementationWithBlock(^(id e, id fence, MTLStages b) { if (fence == nq_fence && !in_block) { in_block = 1; note('2'); } if (fence == m4_fence && (b & MTLStageVertex)) corners_waited = 1; ((void (*)(id, SEL, id, MTLStages))was)(e, f, fence, b); }); });
}
// Ahead of the first submission: what the bridge makes for itself, and what it puts into its tables.
static void look_at_arguments(void) API_AVAILABLE(macos(26.0))
{
    SEL n = @selector(newBufferWithLength:options:), a = @selector(setAddress:atIndex:);
    put_in(object_getClass(device), n, ^(IMP was) {
        return imp_implementationWithBlock(^id(id d, NSUInteger bytes, MTLResourceOptions how) {
            typedef id (*Make)(id, SEL, NSUInteger, MTLResourceOptions) __attribute__((ns_returns_retained));
            id<MTLBuffer> b = ((Make)was)(d, n, bytes, how);
            if (b && b.storageMode == MTLStorageModeShared && n_made < 4096) { made[n_made].gpu = b.gpuAddress; made[n_made].cpu = (const uint8_t *)b.contents; made[n_made++].bytes = bytes; }
            return (__bridge id)CFRetain((__bridge CFTypeRef)b);
        });
    });
    MTL4ArgumentTableDescriptor *d = [MTL4ArgumentTableDescriptor new];
    d.maxBufferBindCount = 1;
    put_in(object_getClass([device newArgumentTableWithDescriptor:d error:nil]), a, ^(IMP was) {
        return imp_implementationWithBlock(^(id t, MTLGPUAddress to, NSUInteger k) { if (k < 8) held(t)[k] = to; ((void (*)(id, SEL, MTLGPUAddress, NSUInteger))was)(t, a, to, k); });
    });
}
static void look_at_all(id<MTL4CommandBuffer> orders, MTL4RenderPassDescriptor *pass) API_AVAILABLE(macos(26.0))
{
    id<MTL4ComputeCommandEncoder> c = [orders computeCommandEncoder];
    Class compute = object_getClass(c);
    [c endEncoding];
    id<MTL4RenderCommandEncoder> r = [orders renderCommandEncoderWithDescriptor:pass];
    Class render = object_getClass(r);
    [r endEncoding];
    look_at_barriers(compute, 1);
    look_at_barriers(render, 0);
    SEL s = @selector(setComputePipelineState:), d = @selector(dispatchThreadgroups:threadsPerThreadgroup:), t = @selector(dispatchThreadgroupsWithIndirectBuffer:threadsPerThreadgroup:);
    put_in(compute, s, ^(IMP was) { return imp_implementationWithBlock(^(id e, id<MTLComputePipelineState> p) { set = p; ((void (*)(id, SEL, id))was)(e, s, p); }); });
    put_in(compute, d, ^(IMP was) { return imp_implementationWithBlock(^(id e, MTLSize a, MTLSize b) { if (a_program(0, a.width)) ((void (*)(id, SEL, MTLSize, MTLSize))was)(e, d, a, b); }); });
    put_in(compute, t, ^(IMP was) { return imp_implementationWithBlock(^(id e, MTLGPUAddress a, MTLSize b) { reads(address_of(a), here()); if (a_program(1, 0)) ((void (*)(id, SEL, MTLGPUAddress, MTLSize))was)(e, t, a, b); }); });
    SEL g = @selector(setArgumentTable:);
    put_in(compute, g, ^(IMP was) { return imp_implementationWithBlock(^(id e, id table) { bound = table; ((void (*)(id, SEL, id))was)(e, g, table); }); });
    SEL y = @selector(copyFromBuffer:sourceOffset:toBuffer:destinationOffset:size:);
    put_in(compute, y, ^(IMP was) {
        return imp_implementationWithBlock(^(id e, id<MTLBuffer> from, NSUInteger at, id<MTLBuffer> to, NSUInteger there, NSUInteger n) {
            note('y');
            reads(address_of(from.gpuAddress + at), here()); writes(address_of(to.gpuAddress + there), here(), MTLStageBlit);
            work++; since++;
            ((void (*)(id, SEL, id, NSUInteger, id, NSUInteger, NSUInteger))was)(e, y, from, at, to, there, n);
        });
    });
    // What a structure is built from: the memory itself, or a copy of it.
    SEL z = @selector(buildAccelerationStructure:descriptor:scratchBuffer:);
    put_in(compute, z, ^(IMP was) {
        return imp_implementationWithBlock(^(id e, id<MTLAccelerationStructure> s, MTL4PrimitiveAccelerationStructureDescriptor *from, MTL4BufferRange room) {
            note('h');
            builds++;
            for (MTL4AccelerationStructureTriangleGeometryDescriptor *g in from.geometryDescriptors) reads(address_of(g.vertexBuffer.bufferAddress), here());
            work++; since++;
            ((void (*)(id, SEL, id, id, MTL4BufferRange))was)(e, z, s, from, room);
        });
    });
    SEL w = @selector(drawPrimitives:vertexStart:vertexCount:instanceCount:baseInstance:), x = @selector(drawPrimitives:indirectBuffer:);
    put_in(render, w, ^(IMP was) {
        return imp_implementationWithBlock(^(id e, MTLPrimitiveType a, NSUInteger b, NSUInteger n, NSUInteger i, NSUInteger k) {
            a_draw();
            ((void (*)(id, SEL, MTLPrimitiveType, NSUInteger, NSUInteger, NSUInteger, NSUInteger))was)(e, w, a, b, n, i, k);
        });
    });
    put_in(render, x, ^(IMP was) { return imp_implementationWithBlock(^(id e, MTLPrimitiveType a, MTLGPUAddress b) { note('x'); ((void (*)(id, SEL, MTLPrimitiveType, MTLGPUAddress))was)(e, x, a, b); }); });
    Class buffers = object_getClass(orders);
    SEL n = @selector(computeCommandEncoder), m = @selector(renderCommandEncoderWithDescriptor:);
    put_in(buffers, n, ^(IMP was) {
        return imp_implementationWithBlock(^id(id o) { look_at_blocks(); work = since = last = in_block = 0; set = nil; bound = nil; note('['); return ((id (*)(id, SEL))was)(o, n); });
    });
    put_in(buffers, m, ^(IMP was) { return imp_implementationWithBlock(^id(id o, id p) { look_at_blocks(); in_block = corners_waited = 0; note('('); return ((id (*)(id, SEL, id))was)(o, m, p); }); });
}

// ---- words ----
static id<MTLTexture> target;
static id<MTLAccelerationStructure> built[16];
static u64 words[1 << 15], n_words, serial_no, first_bits, next_bits, build_scratch, n_built, at_pass_end;
static struct args args[4096];
static uint32_t n_args, value;
static int in_pass;
static _Atomic u64 completion, errors, gpu_ns;
static u64 handle(id o) { return (u64)(uintptr_t)(__bridge void *)o; }
static void word(u64 kind, u64 flags, int n, const u64 *o)
{
    words[n_words++] = kind | (u64)(n + 1) << 16 | flags | next_bits;
    next_bits = 0;
    for (int i = 0; i < n; i++) words[n_words++] = o[i];
}
static u64 arg(int what) { args[n_args] = (struct args){ (what & OTHER ? once : twice[(what & SECOND) != 0]).gpuAddress, ++value, 0 }; return (u64)(uintptr_t)&args[n_args++]; }
static void program(int what, u64 any)
{
    const u64 p = (what & WRITES ? p_put : p_see)[(what & RAYS) != 0];
    coming[n_coming++] = what;
    if (!(what & INDIRECT)) { word(K_DISPATCH, 0, 11, (u64[]){ p, 0, 0, arg(what), sizeof(struct args), 4, 1, 1, 64, 1, 1 | any << ANY }); return; }
    // One call whose counts the GPU reads itself, out of memory with one address; or one with two records, whose counts lie in the memory with two and are cut first.
    if (what & CLAMPED) coming[n_coming++] = what;
    const int in = what & CLAMPED && !(what & ELSEWHERE);
    word(K_INDIRECT, 0, 16, (u64[]){ 2, handle(in ? twice[1] : counts), in ? BYTES / 2 : 0, 20, what & CLAMPED ? 2 : 1, 0, 0, 65535, p, 0, 0, arg(what), sizeof(struct args), 64, 1, 1 | any << ANY });
}
static void pass_begin(void)
{
    u64 o[52] = { handle(target) };
    o[48] = o[49] = 16; o[50] = o[51] = 1;
    word(K_PASS, 0, 52, o);
    in_pass = 1;
}
static void pass_end(void) { word(K_END_PASS, 0, 0, NULL); in_pass = 0; at_pass_end = n_words; }
static void draw(u64 with, int corners, int pixels)     // each: 0 looks at memory with one address, 1 reads the memory through the second address, 2 writes it through the first
{
    if (!in_pass) pass_begin();
    word(K_RENDER_PIPELINE, 0, 2, (u64[]){ with, 0 });
    word(K_ARGS, 0, 5, (u64[]){ 0, arg(corners ? SECOND : OTHER), sizeof(struct args), 0, 0 });
    word(K_ARGS, 0, 5, (u64[]){ 1, arg(pixels == 1 ? SECOND : pixels ? 0 : OTHER), sizeof(struct args), 0, 0 });
    draws[n_draws++] = corners | pixels << 2;
    word(K_DRAW, 0, 5, (u64[]){ 3, 0, 3, 1, 0 });
}
// Its triangle, copied into a place of its own, and a structure built from it.
static void geometry(u64 *g, int second) { memcpy(g, (u64[]){ handle(second ? twice[1] : pool), 0, 12, MTLAttributeFormatFloat3, 0, 0, 0, 1, 1, 0, 0, 36, 0 }, RT_GEOMETRY_WORDS * 8); }
static void positions(int second)
{
    u64 o[6 + RT_GEOMETRY_WORDS] = { handle(copies), 256 * (n_built % 256), 16, 0, 3, 0 };
    geometry(o + 6, second);
    word(K_RT_POSITIONS, second ? 0 : 1ull << NEAR, 6 + RT_GEOMETRY_WORDS, o);
    n_built++;
}
static void build(int second)
{
    u64 o[5 + RT_GEOMETRY_WORDS] = { handle(built[n_built % 16]), 0, build_scratch, 1, 0 };
    geometry(o + 5, second);
    word(K_BUILD_BOTTOM, second ? 0 : 1ull << NEAR, 5 + RT_GEOMETRY_WORDS, o);
    n_built++;
}
static void hand_in(void)
{
    if (!n_words) return;
    words[0] |= first_bits;
    struct submit_args s = { (u64)(uintptr_t)words, n_words, 0, 0, 0 };
    submit(&s);
    if (!s.ok) { printf("a submission was refused at word %llu: %s\n", s.bad, chain); exit(2); }
    if (at_coming != n_coming || at_draw != n_draws) wrong("fewer programs or draws than there were words");
    serial_no = s.serial;
    n_words = 0; n_coming = at_coming = n_draws = at_draw = 0;
    first_bits = 1ull << START;
}
// The signs of a chain. "The memory" is the one with two addresses, "other" has one.
//   a b  a program writes the memory through the first, the second address       A B  reads it
//   e    a program that traces rays writes it through the first                  E    reads it through the second
//   i    one called indirectly writes it through the first                       I    reads it through the second
//   j J  called indirectly, with counts in the memory that are cut first; J reads it as well (second)
//   y Y  the same with counts elsewhere; y writes other memory                   f F  called indirectly, traces rays, uses other memory; F's counts lie in the memory and are cut
//   s S r  writes, reads, reads with rays other memory
//   t T  finds memory by itself: writes the memory through the second, reads it through the first; u as t, called indirectly
//   V v  a draw whose corners, whose pixels read it through the second           d    a pass whose pixels write it through the first
//   o x  a draw that looks at other memory; x called indirectly, its counts lie in the memory
//   ( |  a pass begins; the same, and it ends
//   W w  a barrier about the memory; w for pixels alone                          N n  the same about other memory
//   # %  another submission; % one that does not say whether anything needs the option
//   ^    the next word begins a list behind which something does
//   c C  the library copies into it through the first, out of it through the second, and does not say what that needs
//   k K  the same, and it says that they need nothing
//   q Q  the size of a structure, asked for beside the rest, comes into it through the first; Q a barrier that lets the title read it
//   g G  positions are copied out of it through the second, out of other memory  h z  g, G and a structure from the copy      H Z  only the structure, H from the memory itself
static void step(char z)
{
    if (in_pass && !strchr("VvoxWwNnQ^", z)) pass_end();
    switch (z) {
    case 'a': case 'b': program(WRITES | (z == 'b' ? SECOND : 0), 0); break;
    case 'A': case 'B': program(z == 'B' ? SECOND : 0, 0); break;
    case 'e': program(WRITES | RAYS, 0); break;
    case 'E': program(RAYS | SECOND, 0); break;
    case 'i': program(WRITES | INDIRECT, 0); break;
    case 'I': program(INDIRECT | SECOND, 0); break;
    case 'j': program(OTHER | INDIRECT | CLAMPED, 0); break;
    case 'J': program(INDIRECT | CLAMPED | SECOND, 0); break;
    case 'y': program(WRITES | OTHER | INDIRECT | CLAMPED | ELSEWHERE, 0); break;
    case 'Y': program(INDIRECT | CLAMPED | ELSEWHERE | SECOND, 0); break;
    case 'f': program(OTHER | RAYS | INDIRECT, 0); break;
    case 'F': program(OTHER | RAYS | INDIRECT | CLAMPED, 0); break;
    case 's': program(WRITES | OTHER, 0); break;
    case 'S': program(OTHER, 0); break;
    case 'r': program(OTHER | RAYS, 0); break;
    case 't': program(WRITES | SECOND, 1); break;
    case 'T': program(0, 1); break;
    case 'u': program(WRITES | INDIRECT | SECOND, 1); break;
    case 'V': draw(p_draw, 1, 0); break;
    case 'v': draw(p_draw, 0, 1); break;
    case 'o': draw(p_draw, 0, 0); break;
    case 'd': pass_begin(); draw(p_put_draw, 0, 2); pass_end(); break;
    case 'x':
        if (!in_pass) pass_begin();
        word(K_RENDER_PIPELINE, 0, 2, (u64[]){ p_draw, 0 });
        for (int k = 0; k < 2; k++) word(K_ARGS, 0, 5, (u64[]){ (u64)k, arg(OTHER), sizeof(struct args), 0, 0 });
        word(K_INDIRECT, 0, 16, (u64[]){ 0, handle(twice[1]), BYTES / 2, 20, 2, 0, 0, 65535, 3, 0, 0, 0, 0, 0, 0, 0 });
        break;
    case '(': pass_begin(); break;
    case 'W': word(K_BARRIER, 0, 0, NULL); break;
    case 'w': word(K_BARRIER, 1ull << 32, 0, NULL); break;
    case 'N': word(K_BARRIER, 1ull << NARROW | 1ull << NEAR, 0, NULL); break;
    case 'n': word(K_BARRIER, 1ull << 32 | 1ull << NEAR, 0, NULL); break;
    case '|': if (at_pass_end != n_words || !n_words) { pass_begin(); pass_end(); } break;
    case '#': hand_in(); break;
    case '%': hand_in(); first_bits = 0; break;
    case '^': next_bits = 1ull << WIDE; break;
    case 'c': case 'k': word(K_COPY, z == 'k' ? 1ull << NEAR : 0, 5, (u64[]){ handle(once), 0, handle(twice[0]), 0, 1024 }); break;
    case 'C': case 'K': word(K_COPY, z == 'K' ? 1ull << NEAR : 0, 5, (u64[]){ handle(twice[1]), 0, handle(once), 0, 1024 }); break;
    case 'q':
        word(K_RT_SIZE, 1ull << NEAR, 3, (u64[]){ handle(built[0]), handle(sizes), 0 });
        word(K_COPY, 1ull << NEAR, 5, (u64[]){ handle(sizes), 0, handle(twice[0]), 0, 4 });
        break;
    case 'Q': word(K_BARRIER, 1ull << FREES, 0, NULL); break;
    case 'g': case 'G': positions(z == 'g'); break;
    case 'h': case 'z': positions(z == 'h'); word(K_BARRIER, 1ull << NARROW | 1ull << NEAR, 0, NULL); build(z == 'h'); break;
    case 'H': case 'Z': build(z == 'H'); break;
    }
}
static void run(const char *z)
{
    chain = z;
    written = 0; book[0] = 0;
    n_args = 0;
    for (; *z; z++) { step(*z); if (n_words > sizeof words / sizeof *words / 2) hand_in(); }
    if (in_pass) pass_end();
    hand_in();
    if (trace) printf("%-28s %s\n", chain, book);
    struct wait_args wait = { serial_no, 5000, 0 };
    wait_serial(&wait);
    if (wait.done < serial_no || atomic_load(&errors)) { printf("the GPU did not finish, or reported an error: %s\n", chain); exit(2); }
}
static uint32_t dice = 11;
static uint32_t any(uint32_t below) { dice = dice * 1664525 + 1013904223; return (dice >> 8) % below; }
// What a title and the library could do: where the memory with two addresses was used, a barrier that names it, or something that says of itself what it is, goes ahead of its next use.
static void random_chain(char *z, int steps)
{
    int used = 1;                                       // it may have been written
    char last_op = 0;
    for (char *const end = z + steps; z < end;) {
        static const char OPS[] = "aabbABeEiIJjYyfFsSrrVvdxcCtTuqghGHzZ";
        const char op = OPS[any(sizeof OPS - 1)];
        if (any(4) == 0) *z++ = "NnN|#%"[any(6)];
        if (any(24) == 0) *z++ = '^';
        if (strchr("sSrfGyzZ", op)) { *z++ = op; if (op != 'S') *z++ = 'N'; continue; }
        if (strchr("cCtTughH", op)) { if (used) *z++ = 'N'; if (any(3) == 0) *z++ = 'S'; *z++ = op; used = 1; continue; }     // these say themselves that they need it
        if (op == 'q') { if (used) *z++ = 'W'; *z++ = 'q'; if (any(2)) *z++ = "NS|"[any(3)]; *z++ = 'Q'; used = 0; continue; }
        // (What pixels wrote may come with a barrier for pixels alone; one for corners ends the pass. Counts of draws are cut before their pass, and a barrier inside one is not for them.)
        if (used && op == 'V') *z++ = '|';
        if (used) { *z++ = op == 'v' && last_op == 'd' && any(2) ? 'w' : 'W'; if (any(3) == 0) *z++ = "N|#%srzZ"[any(8)]; used = 0; }
        if (op == 'x') *z++ = '|';
        *z++ = last_op = op;
        used = 1;
        if (strchr("abeiF", op) && any(3) == 0) *z++ = 'N', last_op = 0;
    }
    *z = 0;
}
int main(int argc, char **argv)
{
    const int rounds = argc > 1 ? atoi(argv[1]) : 400;
    trace = getenv("OPTION_TRACE") != NULL;
    checking = rs_set() == 5 || rs_set() == 6 || rs_set() == 8;
    struct init_args i = { ABI, 0, (u64)(uintptr_t)&completion, (u64)(uintptr_t)&errors, (u64)(uintptr_t)&gpu_ns };
    memcpy(&i.max_samplers, "answers?", 8);             // as winmac.exe: it says which barrier lets the title read an answer
    init(&i);
    if (!i.ok || !metal4_active()) { printf("skipped: no Metal 4 here (%s)\n", i.err); return 77; }
    look_at_arguments();
    void *const pages = mmap(NULL, BYTES, PROT_READ | PROT_WRITE, MAP_ANON | MAP_PRIVATE, -1, 0);
    const MTLResourceOptions how = MTLResourceStorageModeShared | MTLResourceHazardTrackingModeUntracked;
    for (int k = 0; k < 2; k++) twice[k] = [device newBufferWithBytesNoCopy:pages length:BYTES options:how deallocator:nil];
    once = [device newBufferWithLength:BYTES options:how];
    counts = [device newBufferWithLength:256 options:how];
    sizes = [device newBufferWithLength:256 options:how];
    pool = [device newBufferWithLength:256 options:how];
    copies = [device newBufferWithLength:BYTES options:how];
    for (int k = 0; k < 2; k++) memcpy((char *)counts.contents + 20 * k, (uint32_t[]){ 4, 1, 1 }, 12);
    for (int k = 0; k < 2; k++) memcpy((char *)pages + BYTES / 2 + 20 * k, (uint32_t[]){ 1, 1, 1 }, 12);
    memcpy(pool.contents, (float[]){ 0, 0, 0, 1, 0, 0, 0, 1, 0 }, 36);
    MTLTextureDescriptor *t = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm width:16 height:16 mipmapped:NO];
    t.usage = MTLTextureUsageRenderTarget;
    t.storageMode = MTLStorageModePrivate;
    target = [device newTextureWithDescriptor:t];
    NSError *e = nil;
    id<MTLLibrary> l = [device newLibraryWithSource:PROGRAMS options:nil error:&e];
    id<MTLFunction> one = [l newFunctionWithName:@"put"], other = [l newFunctionWithName:@"see"];
    for (int k = 0; k < 2; k++) {
        // As make_pipeline does it: what the converter says of a program decides which of them traces rays.
        for (int w = 0; w < 2; w++) {
            MTLComputePipelineDescriptor *d = [MTLComputePipelineDescriptor new];
            d.computeFunction = w ? one : other;
            d.maxTotalThreadsPerThreadgroup = 64 + 64 * k;      // (another object for each)
            id<MTLComputePipelineState> made = [device newComputePipelineStateWithDescriptor:d options:0 reflection:nil error:&e];
            nb_programm(k ? @"{\"ShaderType\":\"Compute\",\"UsesRayQuery\":true,\"UsesTraceRay\":false}" : @"{\"ShaderType\":\"Compute\",\"UsesRayQuery\":false,\"UsesTraceRay\":false}");
            nb_pipe_neu(made);
            (w ? p_put : p_see)[k] = hand_out(made);
        }
        if (!p_put[k] || !p_see[k] || nb_ohne_strahlen(p_put[k]) != !k || nb_ohne_strahlen(p_see[k]) != !k) { printf("FAILED: which program traces rays is not known (%s)\n", e.localizedDescription.UTF8String ?: "no error"); return 1; }
    }
    MTLRenderPipelineDescriptor *d = [MTLRenderPipelineDescriptor new];
    d.vertexFunction = [l newFunctionWithName:@"all"];
    d.fragmentFunction = [l newFunctionWithName:@"paint"];
    d.colorAttachments[0].pixelFormat = MTLPixelFormatRGBA8Unorm;
    d.supportIndirectCommandBuffers = NO;
    p_draw = hand_out([device newRenderPipelineStateWithDescriptor:d error:&e]);
    d.fragmentFunction = [l newFunctionWithName:@"paint_and_put"];
    p_put_draw = hand_out([device newRenderPipelineStateWithDescriptor:d error:&e]);
    if (!l || !p_draw || !p_put_draw || twice[0].gpuAddress == twice[1].gpuAddress) { printf("cannot start: %s\n", e.localizedDescription.UTF8String ?: "one address only"); return 2; }
    u64 g[RT_GEOMETRY_WORDS];
    geometry(g, 0);
    const MTLAccelerationStructureSizes room = [device accelerationStructureSizesWithDescriptor:rt_bottom_m4(g, 1, 0, 0, 0)];
    build_scratch = 2 * room.buildScratchBufferSize;
    for (id<MTLAllocation> a in @[ twice[0], twice[1], once, counts, sizes, pool, copies, target ]) make_resident(a);
    first_bits = 1ull << START;
    while (n_built < 16) {
        built[n_built] = [device newAccelerationStructureWithSize:2 * room.accelerationStructureSize];
        make_resident(built[n_built]);
        build(0);
    }
    run("");
    // The classes that encode, looked at once the bridge's own ways are warm.
    id<MTL4CommandAllocator> allocator = [device newCommandAllocator];
    id<MTL4CommandBuffer> orders = [device newCommandBuffer];
    [orders beginCommandBufferWithAllocator:allocator];
    MTL4RenderPassDescriptor *pass = [MTL4RenderPassDescriptor new];
    pass.colorAttachments[0].texture = target;
    look_at_all(orders, pass);
    [orders endCommandBuffer];

    static const char *const chains[] = {
        "aWB", "aNWB", "aWNB", "aW|B", "a|WB", "aW#B", "a#WB", "aN#NW#NB", "aNsN|sNsWB", "aWNsN|NB", "aWbNWA", "aWbWA", "aWsNSNB",
        "aWV", "a|WV", "aWVwV", "aWVWV", "aW|V", "aNsNwo", "aWVbWA", "aWv", "aW|v", "aWVv", "aN(WV", "aNoWV", "aN(Wv", "aNoWVwv", "aWo|V", "aNo|WV", "aNo|^V", "aNo|^v", "aNo|o|^o|V", "aW#V", "aN#(WV",
        "dWv", "dwv", "dw|v", "dwv|v", "dNowov|wv", "dWV", "dWB", "dw#v", "dN|wv", "dwo|nv", "dWdWv", "d|wv", "dNo|nWv", "dnoWv", "dno|WV", "dw(nv", "dn(Wv", "aNdwv", "dwvWB",
        "aN^Y", "aNy^J", "aNyS^J", "aWyJ", "aNyWJ",
        "aWx", "aNWx", "aW|x", "aWo|x", "aWVwx", "aW#x", "aNsNWx", "aN(^x", "aNo^|x", "aNo|^x", "aWxWB", "xaWx",
        "iWI", "aWI", "iW|I", "iW#I", "aWJ", "iNWJ", "aNsNWJ", "aW#J", "aWjB", "aWjNB", "aWjSB", "aWSJ",
        "cB", "cNsNB", "aC", "aNsC", "aNsNC", "cNs|NB", "cN#B", "c#B", "aN#C", "cV", "cN|V",
        "bNST", "bNsNST", "aNSC", "aNsNSC", "tNA", "tN|A", "tN#A", "aNtNA", "uNA", "uNsNA", "uN|A", "uN#A", "aWB|tN", "aWBNt|NsNA", "bNT", "bN|T", "bN#T", "bNsNT",
        "aN^sB", "aN^SNB", "aN#^NB", "aNs^NsNB", "aN|^B", "aN^|V", "aN%B", "aN%NB", "aN%sNB", "aN%V", "aNs%|V",
        "bWqQA", "WqQB", "WqNQB", "WqQ|B", "WqQV", "WqQsNB", "WqSQsNB", "Wq#QB", "WqQ#B", "WqQE", "WqQrNB", "aWBWqNsQB",
        "kWB", "aWK", "kNsWB", "aNsWK", "k#SWB", "k|SWB",
        "aWg", "aNg", "aNGg", "aNsNGg", "aNGNg", "aWgNsNg", "aN#g", "aN|g", "gNaWB", "aWh", "aNh", "aNsNh", "aWhNsNh", "aNGh", "aN#h", "aNqh", "hNaWh", "aWH", "aNH", "aNsNH", "aNhH", "hWqQhNaWB", "aWqhQh",
        "aNSg", "aNSH", "aWz", "aNGWZB", "aNGWZ|V", "aNGWZNZ|NB", "aNGWZ#B", "aNGW#ZB", "bWBqQ", "bWSqQA", "bW#SqQA", "aNzNg", "zNaWzNh", "GNGNZWgNh", "aNGNZNh",
        "rr", "r|r", "sNr", "srSr", "aWE", "eWE", "eWEWe", "f", "fNf", "F", "FF", "sNF", "sNf", "aWErrNr", "r#r", "rNr|rNf", "sfsF", "aWf", "cE", "tNr", "Wqr", "WqQr", "W|r", "aWVr", "jrj", "aW#r", "aWsNr",
    };
    // Each behind work that left the option open for all, and behind such that left nothing.
    static const char *const before[] = { "WsNW", "WqQsNo|sNqNr|sNo|s" };
    for (size_t k = 0; k < 2 * sizeof chains / sizeof *chains; k++) @autoreleasepool { run(before[k % 2]); if (k % 2) dirty.of = 0; run(chains[k / 2]); }
    static char z[256];
    for (int k = 0; k < rounds; k++) @autoreleasepool { random_chain(z, 60); run(z); }
    if (!options || !plain || !clamps || !copied || !builds || (checking && (!rays || !light))) {
        printf("FAILED: %d barriers with the option, %d without, %d cut counts, %d copies of positions, %d builds, %d programs with rays, %d small ones: the words did not do what they are for\n", options, plain, clamps, copied, builds, rays, light);
        return 1;
    }
    const int with = options, without = plain;
    // As long as every word says that nothing needs it, and what did is behind a barrier with it for programs, for draws and for the second queue.
    run(before[1]);
    static const char *const nears[] = { "sNSNs", "s|S#sN|S", "kNsNk", "frNF|r#r", "iNi#Ni", "sNSno", "GNGNr", "o|no|x" };
    for (size_t k = 0; k < sizeof nears / sizeof *nears; k++) @autoreleasepool {
        dirty.of = options = 0;
        run(nears[k]);
        if (options) wrong("a barrier has the option although every word says that nothing needs it");
    }
    printf("%d barriers with the option, %d without; %d programs that trace rays, %d small ones ahead of them; %d wrong\n", with, without, rays, light, bad);
    return bad != 0;
}
TEST

# The Metal switches a game starts with.
switches() {
    /usr/bin/python3 -B - "$root/tools/starter/kern/grundschalter.json" <<'PY'
import json, sys
for name, value in (pair for group in json.load(open(sys.argv[1])).values() for pair in group.items()):
    if name.startswith(('WINMAC_M4_', 'WINMAC_METAL4', 'WINMAC_METAL_RESIDENCY', 'WINMAC_METAL_SERIAL', 'WINMAC_METAL_DIRECT')) and isinstance(value, str) and '/' not in value and ' ' not in value:
        print(f'{name}={value}')
PY
}
chains=${1:-400}
with() {        # what is different
    r=0
    # shellcheck disable=SC2046
    env $(switches) WINMAC_M4_VIS_ALIAS=3 "$@" "$tmp/check" "$chains" > "$tmp/out" 2>&1 || r=$?
    echo "$*:"
    grep -v -e '^winmac_metal' -e '^GPUCLOCK' "$tmp/out" | sed 's/^/  /'
    if [ "$r" = 77 ]; then exit 0; fi
    if [ "$r" != 0 ]; then echo "FAILED ($r)"; exit 1; fi
}
with WINMAC_M4_RAY_START=6 WINMAC_METAL4_TBDR_OVERLAP=0      # an M3 or M4
with WINMAC_M4_RAY_START=5 WINMAC_METAL4_TBDR_OVERLAP=0
with WINMAC_M4_RAY_START=8 WINMAC_METAL4_TBDR_OVERLAP=0
with WINMAC_M4_RAY_START=0 WINMAC_METAL4_TBDR_OVERLAP=0      # an M1 or M2
with WINMAC_M4_RAY_START=5 WINMAC_METAL4_TBDR_OVERLAP=1
with WINMAC_M4_RAY_START=5 WINMAC_METAL4_TBDR_OVERLAP=0 WINMAC_METAL_DIRECT_INDIRECT_COMPUTE=2
with WINMAC_M4_RAY_START=5 WINMAC_METAL4_TBDR_OVERLAP=0 WINMAC_M4_RT_QUEUE2=0
with WINMAC_M4_RAY_START=5 WINMAC_METAL4_TBDR_OVERLAP=0 WINMAC_M4_RT_QUEUE2=0 WINMAC_M4_RT_NEBEN=0 WINMAC_M4_MERGE_PASS=1
echo "ok"
