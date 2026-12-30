#!/bin/sh
# Which stages the fences and barriers of the Metal 4 way name (WINMAC_METAL4_TBDR_OVERLAP). Needs a GPU with Metal 4, no game.
#
# First the text of the bridge: every fence there goes through m4_render_stages or m4_compute_stages, or names all of compute. Then what Metal is really told. Command words made up at random (passes,
# shadow maps and what picks the draws behind them, programs, copies, indirect calls, structure builds, the title's barriers with every mark they can have) go through the real submit, and a
# picture is shown in between, all three ways that go without a window. Every call with a fence or a barrier is written down:
#
#   0   none names fewer stages than its encoder has, and every encoder waits for a fence that is behind everything before it (but for structure builds that may run beside the rest)
#   1   some do. Else the rest proves nothing
#
# STAGES_TRACE=1 prints every call as well, to compare two bridges.
#
#   stages.sh cost      instead: how much longer this GPU takes with 0, for rows of passes made up here. Not a test, and not the game
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-stages.XXXXXX")"
trap 'rm -f "$tmp/check" "$tmp/out" "$tmp/list" "$tmp/calls"; rmdir "$tmp"' EXIT

grep -ho '\[[a-z0-9]* \(waitForFence\|updateFence\):[^;]*EncoderStages:[^;]*;' "$root/tools/macos/metal-bridge.sh" "$root"/tools/metal/bridge/*.h > "$tmp/calls"
if grep -v -e 'EncoderStages:m4_render_stages(' -e 'EncoderStages:m4_compute_stages(' -e 'EncoderStages:M4_COMP_STAGES\];' "$tmp/calls"; then echo "FAILED: these name their stages themselves"; exit 1; fi
if grep -ho '\[ce4 barrierAfterEncoderStages:[^;]*;' "$root/tools/macos/metal-bridge.sh" |
    grep -v -e 'After\(EncoderStages:m4_compute_stages([^:]*\|EncoderStages:M4_COMP_STAGES\) beforeEncoderStages:\(m4_compute_stages(\|M4_COMP_STAGES \)'; then echo "FAILED: these name their stages themselves"; exit 1; fi
n=$(wc -l < "$tmp/calls"); [ "$n" -ge 30 ] || { echo "FAILED: only $n fences found in the text"; exit 1; }
echo "all $((n)) fences in the text of the bridge go by WINMAC_METAL4_TBDR_OVERLAP"

"$root/tools/macos/tests/with-bridge.sh" "$tmp/check" <<'TEST'
static NSString *const PROGRAMS = @R"MSL(
#include <metal_stdlib>
using namespace metal;
struct A { device uint *p; };
kernel void put(constant A &a [[buffer(2)]], uint i [[thread_position_in_grid]]) { a.p[i] = i; }
kernel void pick(constant A &a [[buffer(2)]], uint i [[thread_position_in_grid]]) { a.p[i] = i + 1; }
vertex float4 all(uint i [[vertex_id]]) { return float4(i == 1 ? 3 : -1, i == 2 ? 3 : -1, 0.5, 1); }
fragment float4 paint() { return 1; }
// For "cost": corners that are nowhere in the picture, pixels that take long.
vertex float4 corners(uint i [[vertex_id]]) { return float4(9 + i, 9, 0.5, 1); }
fragment float4 pixels(float4 at [[position]]) { float x = at.x + at.y; for (int k = 0; k < 96; k++) x = sin(x) + 1.5; return x; }
)MSL";
// ---- what Metal is told ----
enum { WAIT, UPDATE, INSIDE, ACROSS };                  // a fence's two, a barrier inside an encoder, one to the encoders before it
static const char *const WHAT[] = { "wait", "update", "barrier", "queue barrier" };
static const MTLStages GEOMETRY = MTLStageVertex | MTLStageObject | MTLStageMesh, RENDER = GEOMETRY | MTLStageFragment | MTLStageTile, COMPUTE = MTLStageDispatch | MTLStageBlit | MTLStageAccelerationStructure;
static struct call { int what; __unsafe_unretained id fence; MTLStages after, before; } calls[512];     // of the open encoder
static struct { __unsafe_unretained id fence; long behind; } fences[16];    // behind: how many encoders in a row, from the first, are over once it has been updated
static int n_calls, foreign, show, wrong;               // foreign: MetalFX is encoding
static long encoders, in_row, beside, few[2][4], full[2][4], fx[2][2];
static const char *name(id f)
{
    return f == m4_fence ? "main" : f == m4_fence_comp ? "compute" : f == m4_fence_r[0] ? "pass 0" : f == m4_fence_r[1] ? "pass 1" : f == m4_fence_as ? "builds" : f == nq_fence ? "second queue" : f == m4_ind_fence ? "split"
         : f == m4_present_fence ? "present" : f ? "another" : "";
}
static long *behind(id f) { int i = 0; while (fences[i].fence && fences[i].fence != f) i++; fences[i].fence = f; return &fences[i].behind; }
static void ended(int render)
{
    long over = 0;
    int second = 0, build = 0;
    for (int i = 0; i < n_calls; i++) {
        const struct call c = calls[i];
        const MTLStages lacks = c.what == WAIT ? (render ? RENDER : COMPUTE) & ~c.before : c.what == UPDATE ? (render ? RENDER : COMPUTE) & ~c.after
                              : !render ? (COMPUTE & ~c.after) | (COMPUTE & ~c.before) : c.what == INSIDE ? (GEOMETRY & ~c.after) | ((RENDER & ~MTLStageTile) & ~c.before) : (RENDER & ~c.after) | (RENDER & ~c.before);
        if (show) printf("%s%s %s %s %llx %llx\n", foreign ? "MetalFX " : "", render ? "render" : "compute", WHAT[c.what], name(c.fence), (u64)c.after, (u64)c.before);
        if (foreign) { if (c.what < 2) fx[lacks != 0][c.what]++; }
        else (lacks ? few : full)[render][c.what]++;
        if (!m4_tbdr_overlap_on() && !foreign && (lacks || c.what == ACROSS) && wrong++ < 8)
            printf("  a %s of %s encoder %ld (fence: %s) lacks stages %llx\n", WHAT[c.what], render ? "render" : "compute", encoders, name(c.fence), (u64)lacks);
        if (c.what == WAIT && *behind(c.fence) > over) over = *behind(c.fence);
        second |= c.fence && c.fence == nq_fence;
        build |= c.what == UPDATE && c.fence == m4_fence_as;
    }
    if (show) printf("end\n");
    encoders++;
    // On the second queue events do this.
    if (!m4_tbdr_overlap_on() && !second && over < in_row && wrong++ < 8) printf("  %s encoder %ld waits for %ld of the %ld before it\n", render ? "render" : "compute", encoders - 1, over, in_row);
    if (second || build) beside++; else in_row++;
    for (int i = 0; i < n_calls; i++) if (calls[i].what == UPDATE) *behind(calls[i].fence) = over < in_row - !(second || build) ? over : in_row;
    n_calls = 0;
}
static void told(int what, id fence, MTLStages after, MTLStages before) { if (n_calls < 512) calls[n_calls++] = (struct call){ what, fence, after, before }; }
static IMP put_in(Class c, SEL s, IMP (^with)(IMP was)) { Method m = class_getInstanceMethod(c, s); const IMP was = method_getImplementation(m), now = with(was); if (!class_addMethod(c, s, now, method_getTypeEncoding(m))) method_setImplementation(m, now); return was; }
static void write_down(Class c, int render) API_AVAILABLE(macos(26.0))
{
    SEL s = @selector(waitForFence:beforeEncoderStages:);
    put_in(c, s, ^(IMP was) { return imp_implementationWithBlock(^(id e, id f, MTLStages b) { told(WAIT, f, 0, b); ((void (*)(id, SEL, id, MTLStages))was)(e, s, f, b); }); });
    SEL u = @selector(updateFence:afterEncoderStages:);
    put_in(c, u, ^(IMP was) { return imp_implementationWithBlock(^(id e, id f, MTLStages a) { told(UPDATE, f, a, 0); ((void (*)(id, SEL, id, MTLStages))was)(e, u, f, a); }); });
    SEL i = @selector(barrierAfterEncoderStages:beforeEncoderStages:visibilityOptions:);
    put_in(c, i, ^(IMP was) { return imp_implementationWithBlock(^(id e, MTLStages a, MTLStages b, NSUInteger v) { told(INSIDE, nil, a, b); ((void (*)(id, SEL, MTLStages, MTLStages, NSUInteger))was)(e, i, a, b, v); }); });
    SEL q = @selector(barrierAfterQueueStages:beforeStages:visibilityOptions:);
    put_in(c, q, ^(IMP was) { return imp_implementationWithBlock(^(id e, MTLStages a, MTLStages b, NSUInteger v) { told(ACROSS, nil, a, b); ((void (*)(id, SEL, MTLStages, MTLStages, NSUInteger))was)(e, q, a, b, v); }); });
    SEL n = @selector(endEncoding);
    put_in(c, n, ^(IMP was) { return imp_implementationWithBlock(^(id e) { ((void (*)(id, SEL))was)(e, n); if (!foreign) ended(render); }); });
}

// ---- words made up at random ----
static _Atomic u64 completion, errors, gpu_ns;
static id<MTLBuffer> some, told_by, corners, indices;
static id<MTLTexture> colour[2], lit[4], plane, small, target, overlay;
static id<MTLAccelerationStructure> built[3];
static u64 p_put, p_pick, p_paint, p_depth, writes_depth, words[1 << 16], n_words, build_scratch, args[1];
static uint32_t dice = 7;
static uint32_t any(uint32_t below) { dice = dice * 1664525 + 1013904223; return (dice >> 8) % below; }
static u64 handle(id o) { return (u64)(uintptr_t)(__bridge void *)o; }
static void word(u64 kind, int n, const u64 *o) { words[n_words++] = kind | (u64)(n + 1) << 16; for (int i = 0; i < n; i++) words[n_words++] = o ? o[i] : 0; }
static void barrier(void)
{
    static const u64 marks[] = { 0, 0, 1ull << 32, 1ull << 32, 1ull << 32 | 1ull << 35 | 1ull << 36, 1ull << 35 | 1ull << 36, 1ull << 36, 1ull << 34, 1ull << 32 | 1ull << 34, 1ull << 33 };
    word(K_BARRIER | marks[any(sizeof marks / sizeof *marks)], 0, NULL);
}
static void program(u64 p) { word(K_DISPATCH, 11, (u64[]){ p, 0, 0, (u64)(uintptr_t)args, 8, 1, 1, 1, 16, 1, 1 }); }
static void indirect(int kind, u64 records) { word(K_INDIRECT, 16, (u64[]){ (u64)kind, handle(told_by), 0, 20, records, 0, 0, 65535, kind == 2 ? p_put : 3, 0, handle(kind == 2 ? nil : indices), kind == 2 ? (u64)(uintptr_t)args : 0, kind == 2 ? 8 : 0, 16, 1, 1 }); }
static void pass(int depth_only, int which, int draws)
{
    u64 o[52] = { 0 };
    if (!depth_only) o[0] = handle(colour[which]);
    if (depth_only) { o[40] = handle(lit[which]); o[42] = any(3) == 0; o[43] = 0x3f800000; }
    o[48] = o[49] = 16; o[50] = o[51] = 1;
    word(K_PASS, 52, o);
    word(K_VIEWPORTS, 4, (u64[]){ 1, 0, (u64)0x41800000 << 32 | 0x41800000, (u64)0x3f800000 << 32 });
    word(K_RENDER_PIPELINE, 2, (u64[]){ depth_only ? p_depth : p_paint, depth_only ? writes_depth : 0 });
    for (int i = 0; i < draws; i++) {
        const uint32_t w = any(8);
        if (w == 0) barrier();
        if (w < 3) indirect((int)any(2), 1 + any(3)); else word(K_DRAW, 5, (u64[]){ 3, 0, 3, 1, 0 });
    }
    word(K_END_PASS, 0, NULL);
}
static void build(int which)
{
    u64 o[18] = { handle(built[which]), 0, build_scratch, 1, 0, handle(corners), 0, 12, MTLAttributeFormatFloat3, 0, 0, 0, 1, 1, 0, 0, 36, 0 };
    word(K_BUILD_BOTTOM, 18, o);
}
static void anything(void)
{
    switch (any(12)) {
    case 0: case 1: case 2: barrier(); break;
    case 3: program(p_put); break;
    case 4: word(K_COPY, 5, (u64[]){ handle(some), 0, handle(some), 4096, 256 }); break;
    case 5: word(K_FILL, 4, (u64[]){ handle(some), 8192, 64, 7 }); break;
    case 6: indirect(2, 1); break;
    case 7: pass(0, (int)any(2), 1 + (int)any(4)); break;
    case 8: pass(1, (int)any(2), 1 + (int)any(4)); break;
    case 9: case 10: {                                  // a shadow map, what picks the draws of the next one, and that
        const int which = (int)any(2), depth = any(3) != 0;
        pass(depth, which, 1);
        for (int i = (int)any(3); i--;) barrier();
        program(p_pick);
        if (any(2)) barrier();
        pass(any(4) ? depth : !depth, any(4) ? which : !which, 1);
        break;
    }
    case 11:                                            // a copy of a structure goes into an encoder of its own, or to the second queue (WINMAC_M4_RT_NEBEN and _QUEUE2)
        if (!built[0]) break;
        if (any(2)) build((int)any(2)); else word(K_RT_COPY, 3, (u64[]){ handle(built[2]), handle(built[any(2)]), 0 });
        break;
    }
}
static u64 serial, shown;
static _Atomic u64 seen;
static void hand_in(int pieces)
{
    n_words = 0;
    if (!serial && built[0]) { build(0); build(1); }
    for (int i = 0; i < pieces; i++) anything();
    if (!n_words) return;
    struct submit_args s = { (u64)(uintptr_t)words, n_words, 0, 0, 0 };
    submit(&s);
    if (!s.ok) { printf("a submission was refused at word %llu\n", s.bad); exit(2); }
    serial = s.serial;
}
static void present_one(int way)                        // 0 as it is, 1 with a scaler of MetalFX in front, 2 the scaler writes the picture itself and the displays come over it; the levels are measured in some
{
    pthread_mutex_lock(&submit_lock);
    id<MTLTexture> from = way ? small : plane, scaled = way ? m4_fx_prepare(small, target.pixelFormat, target.width, target.height) : nil;
    if (way && !scaled) { pthread_mutex_unlock(&submit_lock); return; }
    m4_present_native(target, from, scaled, way == 2 || any(2) ? overlay : nil, make_present_pipeline(), way != 2 && any(2), (MTLViewport){ 0, 0, target.width, target.height, 0, 1 }, ++shown, nil, way != 2 && any(3) == 0,
                      ^(double a, double b, NSError *e) { atomic_fetch_add(&seen, 1); });
    pthread_mutex_unlock(&submit_lock);
}
static id<MTLTexture> picture(MTLPixelFormat f, NSUInteger size, MTLTextureUsage usage)
{
    MTLTextureDescriptor *t = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:f width:size height:size mipmapped:NO];
    t.usage = usage; t.storageMode = MTLStorageModePrivate; t.hazardTrackingMode = MTLHazardTrackingModeUntracked;
    id<MTLTexture> p = [device newTextureWithDescriptor:t];
    make_resident(p);
    return p;
}
// ---- what it costs ----
// Rows of passes, each with corners first and then pixels: `only` of them stand behind a barrier for pixels alone, evenly spread, the others behind one for everything. None is about memory with two
// addresses, and says so. Then programs in one encoder with a barrier between any two. The middle one of 25 times on the GPU.
static u64 p_corners, p_pixels;
static double took(void (^fill)(void))
{
    double t[25];
    for (int r = 0; r < 25; r++) @autoreleasepool {
        n_words = 0;
        fill();
        const u64 before = atomic_load(&gpu_ns);
        struct submit_args s = { (u64)(uintptr_t)words, n_words, 0, 0, 0 };
        submit(&s);
        struct wait_args wait = { s.serial, 5000, 0 };
        wait_serial(&wait);
        if (!s.ok || wait.done < s.serial || atomic_load(&errors)) { printf("the GPU did not finish, or reported an error\n"); exit(2); }
        t[r] = (atomic_load(&gpu_ns) - before) / 1e6;
    }
    for (int a = 0; a < 25; a++) for (int b = a + 1; b < 25; b++) if (t[b] < t[a]) { const double x = t[a]; t[a] = t[b]; t[b] = x; }
    return t[12];
}
static void row(int passes, int only, uint32_t vertices, int programs)
{
    const u64 one = K_BARRIER | 1ull << 35 | 1ull << 36;
    for (int k = 0; k < passes; k++) {
        if (programs && k % 2) { word(one, 0, NULL); program(p_put); }
        word(one | (only && k % (passes / only) == passes / only - 1 ? 1ull << 32 : 0), 0, NULL);
        u64 o[52] = { handle(lit[2 + k % 2]) };
        o[48] = o[49] = 512; o[50] = o[51] = 1;
        word(K_PASS, 52, o);
        word(K_VIEWPORTS, 4, (u64[]){ 1, 0, (u64)0x44000000 << 32 | 0x44000000, (u64)0x3f800000 << 32 });
        if (vertices) { word(K_RENDER_PIPELINE, 2, (u64[]){ p_corners, 0 }); word(K_DRAW, 5, (u64[]){ 3, 0, vertices, 1, 0 }); }
        word(K_RENDER_PIPELINE, 2, (u64[]){ p_pixels, 0 });
        word(K_DRAW, 5, (u64[]){ 3, 0, 3, 1, 0 });
        word(K_END_PASS, 0, NULL);
    }
}
static int cost(void)
{
    enum { MANY = 1200000, FEW = 300000 };
    const double pixels = took(^{ row(24, 0, 0, 0); }) / 24;
    printf("one pass: %.3f ms of pixels, %.3f ms more with many corners, %.3f ms with few\n", pixels, took(^{ row(24, 0, MANY, 0); }) / 24 - pixels, took(^{ row(24, 0, FEW, 0); }) / 24 - pixels);
    printf("24 passes with many corners, each behind a barrier for pixels alone: %.2f ms\n", took(^{ row(24, 24, MANY, 0); }));
    printf("138 passes with few, 3 of them behind one, 69 programs between them: %.2f ms\n", took(^{ row(138, 3, FEW, 1); }));
    printf("the same, none behind one: %.2f ms\n", took(^{ row(138, 0, FEW, 1); }));
    printf("2000 small programs with a barrier between any two: %.2f ms\n", took(^{ for (int k = 0; k < 2000; k++) { word(K_BARRIER | 1ull << 35 | 1ull << 36, 0, NULL); program(p_put); } }));
    return 0;
}
int main(int argc, char **argv)
{
    struct init_args i = { ABI, 0, (u64)(uintptr_t)&completion, (u64)(uintptr_t)&errors, (u64)(uintptr_t)&gpu_ns };
    init(&i);
    if (!i.ok || !metal4_active()) { printf("skipped: no Metal 4 here (%s)\n", i.err); return 77; }
    // Everything below goes by what the bridge says, so it has to say what it was told.
    if (m4_tbdr_overlap_on() != atoi(getenv("WINMAC_METAL4_TBDR_OVERLAP") ?: "0")) { printf("the bridge does not go by WINMAC_METAL4_TBDR_OVERLAP\n"); return 1; }
    show = getenv("STAGES_TRACE") != NULL;
    const MTLResourceOptions how = MTLResourceStorageModeShared | MTLResourceHazardTrackingModeUntracked;
    some = [device newBufferWithLength:65536 options:how]; told_by = [device newBufferWithLength:256 options:how]; corners = [device newBufferWithLength:256 options:how]; indices = [device newBufferWithLength:256 options:how];
    for (id b in @[ some, told_by, corners, indices ]) make_resident(b);
    args[0] = some.gpuAddress;
    for (int r = 0; r < 4; r++) memcpy((uint8_t *)told_by.contents + 20 * r, (uint32_t[]){ 3, 1, 0, 0, 0 }, 20);
    memcpy(corners.contents, (float[]){ 0, 0, 0, 1, 0, 0, 0, 1, 0 }, 36);
    const MTLTextureUsage both = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
    for (int k = 0; k < 2; k++) { colour[k] = picture(MTLPixelFormatRGBA8Unorm, 16, both); lit[k] = picture(MTLPixelFormatDepth16Unorm, 16, both); }
    plane = picture(MTLPixelFormatBGRA8Unorm, 128, both); small = picture(MTLPixelFormatBGRA8Unorm, 64, both | MTLTextureUsageShaderWrite);
    overlay = picture(MTLPixelFormatBGRA8Unorm, 128, both); target = picture(MTLPixelFormatBGRA8Unorm, 128, both | MTLTextureUsageShaderWrite);
    NSError *e = nil;
    id<MTLLibrary> l = [device newLibraryWithSource:PROGRAMS options:nil error:&e];
    p_put = hand_out([device newComputePipelineStateWithFunction:[l newFunctionWithName:@"put"] error:&e]);
    p_pick = hand_out([device newComputePipelineStateWithFunction:[l newFunctionWithName:@"pick"] error:&e]);
    for (int k = 0; k < 2; k++) {
        MTLRenderPipelineDescriptor *d = [MTLRenderPipelineDescriptor new];
        d.vertexFunction = [l newFunctionWithName:@"all"];
        if (k) d.depthAttachmentPixelFormat = MTLPixelFormatDepth16Unorm; else { d.fragmentFunction = [l newFunctionWithName:@"paint"]; d.colorAttachments[0].pixelFormat = MTLPixelFormatRGBA8Unorm; }
        const u64 p = hand_out([device newRenderPipelineStateWithDescriptor:d error:&e]);
        if (k) p_depth = p; else p_paint = p;
    }
    MTLDepthStencilDescriptor *dd = [MTLDepthStencilDescriptor new];
    dd.depthWriteEnabled = YES;
    writes_depth = hand_out([device newDepthStencilStateWithDescriptor:dd]);
    if (!p_put || !p_pick || !p_paint || !p_depth) { printf("cannot start: %s\n", e.localizedDescription.UTF8String); return 2; }
    if (!strcmp(argv[1], "cost")) {
        for (int k = 0; k < 2; k++) {
            MTLRenderPipelineDescriptor *d = [MTLRenderPipelineDescriptor new];
            d.vertexFunction = [l newFunctionWithName:k ? @"all" : @"corners"]; d.fragmentFunction = [l newFunctionWithName:k ? @"pixels" : @"paint"]; d.colorAttachments[0].pixelFormat = MTLPixelFormatRGBA8Unorm;
            const u64 p = hand_out([device newRenderPipelineStateWithDescriptor:d error:&e]);
            if (k) p_pixels = p; else p_corners = p;
            lit[2 + k] = picture(MTLPixelFormatRGBA8Unorm, 512, both);
        }
        return cost();
    }
    // What the list of WINMAC_M4_SHADOW_LISTEN names (see the end of this file).
    m4_ph_set(p_pick, 0x1111111111111111); so_pipe_neu(p_paint, 0x3333333333333333, 1); so_pipe_neu(p_depth, 0, 0); so_tiefe_neu(writes_depth, 1);
    // No program here traces a ray: it may run beside the structure builds. With WINMAC_M4_RAY_START one counts as if it did, so that what goes ahead of it is written down too.
    for (int k = 0; k < (atoi(getenv("WINMAC_M4_RAY_START") ?: "0") ? 1 : 2); k++) objc_setAssociatedObject((__bridge id)(void *)(uintptr_t)(k ? p_pick : p_put), &nb_frei_key, @1, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    if (device.supportsRaytracing) {
        const u64 g[13] = { handle(corners), 0, 12, MTLAttributeFormatFloat3, 0, 0, 0, 1, 1, 0, 0, 36, 0 };
        const MTLAccelerationStructureSizes z = [device accelerationStructureSizesWithDescriptor:rt_bottom(g, 1, 0, 0)];
        build_scratch = z.buildScratchBufferSize;
        for (int k = 0; k < 3; k++) make_resident(built[k] = [device newAccelerationStructureWithSize:z.accelerationStructureSize]);
    }
    id<MTL4CommandBuffer> look = [device newCommandBuffer];
    [look beginCommandBufferWithAllocator:[device newCommandAllocator]];
    MTL4RenderPassDescriptor *rp = [MTL4RenderPassDescriptor new];
    rp.colorAttachments[0].texture = colour[0];
    id<MTL4ComputeCommandEncoder> ce = [look computeCommandEncoder]; [ce endEncoding];
    id<MTL4RenderCommandEncoder> re = [look renderCommandEncoderWithDescriptor:rp]; [re endEncoding];
    [look endCommandBuffer];
    write_down([ce class], 0);
    write_down([re class], 1);
    id scaler = m4_fx_prepare(small, target.pixelFormat, 128, 128) ? m4_fx_scaler : nil;
    SEL s = @selector(encodeToCommandBuffer:);
    if (scaler) put_in([scaler class], s, ^(IMP was) { return imp_implementationWithBlock(^(id x, id cb) { foreign = 1; ((void (*)(id, SEL, id))was)(x, s, cb); ended(0); foreign = 0; }); });

    for (int r = 0; r < atoi(argv[1]) && wrong < 8; r++) @autoreleasepool {
        hand_in(1 + (int)any(40));
        if (r % 3 == 0) present_one((int)any(3));
        if (r % 8 == 7) { struct wait_args wait = { serial, 5000, 0 }; wait_serial(&wait); if (wait.done < serial) { printf("the GPU did not finish\n"); return 2; } }
    }
    struct wait_args wait = { serial, 5000, 0 };
    wait_serial(&wait);
    for (int k = 0; k < 500 && atomic_load(&seen) < shown; k++) usleep(10000);
    if (wait.done < serial || atomic_load(&seen) < shown || atomic_load(&errors)) { printf("the GPU did not finish, or reported an error\n"); return 2; }
    printf("%ld encoders, %ld of them beside the others, %llu pictures shown; fences of a render encoder with every stage %ld, with some %ld; of a compute encoder %ld and %ld; barriers in render encoders %ld and %ld, in compute encoders %ld and %ld",
           encoders, beside, shown, full[1][WAIT] + full[1][UPDATE], few[1][WAIT] + few[1][UPDATE], full[0][WAIT] + full[0][UPDATE], few[0][WAIT] + few[0][UPDATE],
           full[1][INSIDE] + full[1][ACROSS], few[1][INSIDE] + few[1][ACROSS], full[0][INSIDE], few[0][INSIDE]);
    printf("; MetalFX's own fences %ld and %ld\n", fx[0][WAIT] + fx[0][UPDATE], fx[1][WAIT] + fx[1][UPDATE]);
    if (m4_tbdr_overlap_on()) return !few[1][WAIT] || !few[1][UPDATE] || !few[0][UPDATE] || !few[0][INSIDE];
    return wrong != 0;
}
TEST

# The Metal switches a game starts with.
schalter() {
    /usr/bin/python3 -B - "$root/tools/starter/kern/grundschalter.json" <<'PY'
import json, sys
for name, wert in (paar for gruppe in json.load(open(sys.argv[1])).values() for paar in gruppe.items()):
    if name.startswith(('WINMAC_M4_', 'WINMAC_METAL4', 'WINMAC_METAL_RESIDENCY', 'WINMAC_METAL_SERIAL', 'WINMAC_METAL_PRESENT')) and isinstance(wert, str) and '/' not in wert and ' ' not in wert:
        print(f'{name}={wert}')
PY
}
printf 'pick 1111111111111111\ncolor 3333333333333333\n' > "$tmp/list"
look() {        # the switches on top
    echo "$*:"
    r=0
    # shellcheck disable=SC2046
    env $(schalter) WINMAC_M4_SHADOW_LISTEN="$tmp/list" "$@" "$tmp/check" "${ROUNDS:-300}" > "$tmp/out" 2>&1 || r=$?
    grep -v -e '^winmac_metal' -e '^GPUCLOCK' "$tmp/out" | sed 's/^/  /'
    if [ "$r" = 77 ]; then exit 0; fi
    if [ "$r" != 0 ]; then echo "FAILED ($r)"; exit 1; fi
}
if [ "${1:-}" = cost ]; then
    ROUNDS=cost
    for alias in 1 3; do for turn in 1 2 3; do for overlap in 1 0; do look WINMAC_M4_VIS_ALIAS=$alias WINMAC_METAL4_TBDR_OVERLAP=$overlap; done; done; done
    exit 0
fi
look WINMAC_METAL4_TBDR_OVERLAP=1
for more in WINMAC_M4_VIS_ALIAS=1 WINMAC_M4_VIS_ALIAS=3 WINMAC_M4_VIS_ALIAS=0 WINMAC_METAL_DIRECT_INDIRECT_COMPUTE=0 WINMAC_METAL_DIRECT_INDIRECT_COMPUTE=2 WINMAC_METAL_DIRECT_INDIRECT_COMPUTE=3 \
            'WINMAC_M4_MERGE_PASS=1 WINMAC_M4_TBDR_R2R=1' WINMAC_M4_LAZY_BARRIER=0 WINMAC_M4_CLAMP_HOIST=0 WINMAC_M4_RAY_START=3 WINMAC_M4_RAY_START=5 WINMAC_M4_RAY_START=6 WINMAC_M4_RAY_START=8; do
    # Structure builds in the row, beside it and on the second queue.
    for builds in 'WINMAC_M4_RT_NEBEN=0 WINMAC_M4_RT_QUEUE2=0' 'WINMAC_M4_RT_NEBEN=1 WINMAC_M4_RT_QUEUE2=0' 'WINMAC_M4_RT_NEBEN=1 WINMAC_M4_RT_QUEUE2=1'; do
        # shellcheck disable=SC2086
        look WINMAC_METAL4_TBDR_OVERLAP=0 $builds $more
    done
done
echo "Metal stages tests passed"
