// `WINMAC_WIRE_OVERLAY` (crates/winmac-gpu/src/metal/wire_overlay.rs): overhead wires drawn again at output
// resolution after the temporal upscale. Adapted from earlier GPL-3.0-or-later projects (see NOTICE).
//
// make_graphics with kind flag WIRE_OVERLAY builds the title's vertex or mesh program with the coverage
// fragment program below in place of the title's: it tests the scene depth (the 4 texels around the pixel, at
// `(position - offset) * scale`; reversed when flags bit 0, else forward with k an absolute bias) and writes a
// coverage weight, faded with view distance near / z when fade > 0. Its arguments are the fragment root arguments
// (buffer 2). What of the pixel is behind something is known only in pixels of the render size, so each of the four
// texels hides as much of it as it is near: one that is in front no longer takes the wire away from all that is
// around it (flags bit 1: it does, as before), which cut wires beside every edge and broke them in front of leaves.
// By our own calculation (house edges, masts and leaves, at a third, half and two thirds of the output, eight places
// of the jitter) that is wrong by a third to less than half of what it was, and flickers by 60 to 70 % of that. The slope
// of 1.5 leaves 25 to 45 % less of a wire on what covers all of the pixel, and is no worse otherwise. K_WIRE_RESOLVE then darkens the upscaled output by
// the coverage. A target with an alpha keeps the wire's depth there (the caller blends for the nearest), and the
// resolve can list every pixel of a wire with it: AMD Redstone gets the whole wires that way (redstone.h).
// WINMAC_WIRE_AA: the same with 4 or 8 samples for each pixel of a draw, into a picture that is in tile memory only. The render pass has WIRE_TILE and that
// picture beside the coverage target, which gets the mean of them when it ends. An M1 or M2 is not asked to: see wire_tile_for.
// Ahead of all that, K_WIRE_GUARD sees to it that these draws cannot hold the graphics chip (below).

#define WIRE_OVERLAY (1ull << 34)
#define WIRE_TILE (1ull << 63)              // on the actions of the first target of a pass: it gets the mean of what is drawn into the texture in the place word of the second target

static const char *WIRE_OVERLAY_SOURCE =
    "#include <metal_stdlib>\n"
    "using namespace metal;\n"
    "struct WireIn { float4 pos [[position]]; };\n"
    "struct WireArgs { depth2d<float, access::read> depth; float2 scale; float2 offset;\n"
    "    float k; float near_z; float fade; float weight; uint flags; uint pad; };\n"
    // How much of a wire at `at` and as deep as `z` is in front of the scene: 0 to 1.
    "static inline float wire_seen(constant WireArgs &a, float2 at, float z) {\n"
    "    bool rev = (a.flags & 1u) != 0u;\n"
    "    float2 ip = (at - a.offset) * a.scale - 0.5f;\n"
    "    float2 corner = floor(ip), f = ip - corner;\n"
    "    int2 base = int2(corner);\n"
    "    int2 hi = int2(int(a.depth.get_width()) - 1, int(a.depth.get_height()) - 1);\n"
    "    float seen = 0.0f;\n"
    "    bool all = true;\n"
    "    for (int i = 0; i < 4; i++) {\n"
    "        uint2 t = uint2(clamp(base + int2(i & 1, i >> 1), int2(0), hi));\n"
    "        float d = a.depth.read(t);\n"
    "        bool hidden = rev ? (z * a.k < d) : (z > d + a.k);\n"
    "        all = all && !hidden;\n"
    "        if (!hidden) seen += ((i & 1) != 0 ? f.x : 1.0f - f.x) * (i > 1 ? f.y : 1.0f - f.y);\n"
    "    }\n"
    "    if (all) return 1.0f;\n"
    "    if ((a.flags & 2u) != 0u) return 0.0f;\n"
    "    seen = saturate(seen * 1.5f - 0.25f);\n"
    // Redstone moves a pixel with the wire as a whole or not at all (flags bit 2).
    "    return (a.flags & 4u) != 0u && seen < 0.5f ? 0.0f : seen;\n"
    "}\n"
    "static inline half4 wire_covers(constant WireArgs &a, float2 at, float z) {\n"
    "    float seen = wire_seen(a, at, z);\n"
    "    if (seen <= 0.0f) discard_fragment();\n"
    "    float w = a.weight * seen;\n"
    "    if (a.fade > 0.0f && z > 0.0f) w *= saturate((a.fade - a.near_z / z) / (0.5f * a.fade));\n"
    "    return half4(half(w), 0.0h, 0.0h, half(z));\n"
    "}\n"
    "fragment half4 winmac_wire_overlay(WireIn in [[stage_in]], constant WireArgs &a [[buffer(2)]]) {\n"
    "    return wire_covers(a, in.pos.xy, in.pos.z);\n"
    "}\n"
    // The middle of the pixel may lie beside the wire here, and a side of a cable that is seen edge on is much nearer or farther there than on the cable. So this
    // looks at the middle of the samples that are on it. How deep a triangle is goes evenly, so the slopes say it exactly.
    "fragment half4 winmac_wire_samples(WireIn in [[stage_in]], uint on [[sample_mask]], constant WireArgs &a [[buffer(2)]]) {\n"
    "    float2 at = float2(0.0f);\n"
    "    for (uint i = 0u; i < get_num_samples(); i++) if ((on >> i & 1u) != 0u) at = at + get_sample_position(i);\n"
    "    at = at / float(max(popcount(on), 1u)) - 0.5f;\n"
    "    return wire_covers(a, in.pos.xy + at, in.pos.z + dfdx(in.pos.z) * at.x + dfdy(in.pos.z) * at.y);\n"
    "}\n"
    "fragment half4 winmac_wire_seen() { return half4(1.0h); }\n";

// `which`: 1 is the one for the small picture in which the guard counts (K_WIRE_GUARD), 2 the one for several samples a pixel.
static id<MTLFunction> wire_overlay_fragment(int which, char *err, size_t errlen)
{
    static id<MTLFunction> fns[3];
    static dispatch_once_t once;
    static char why[200];
    dispatch_once(&once, ^{
        MTLCompileOptions *o = [MTLCompileOptions new];
        o.languageVersion = MTLLanguageVersion3_1;
        NSError *e = nil;
        id<MTLLibrary> lib = [device newLibraryWithSource:@(WIRE_OVERLAY_SOURCE) options:o error:&e];
        fns[0] = lib ? [lib newFunctionWithName:@"winmac_wire_overlay"] : nil;
        fns[1] = lib ? [lib newFunctionWithName:@"winmac_wire_seen"] : nil;
        fns[2] = lib ? [lib newFunctionWithName:@"winmac_wire_samples"] : nil;
        if (!fns[0] || !fns[1] || !fns[2]) snprintf(why, sizeof(why), "wire overlay fragment: %s", e.localizedDescription.UTF8String ?: "no function");
    });
    if (!fns[which]) snprintf(err, errlen, "%s", why);
    return fns[which];
}

// The overlay's render pipeline: `first` (a vertex program, or a mesh program when `mesh`) with the coverage
// fragment program, one target (the caller's colors[0] and blend[0]: R16Float, or RGBA16Float to keep the depth), no
// depth. R8Unorm is the target the guard counts in. `samples`: of each pixel (WIRE_TILE). Built directly, never through binary archives or the Metal 4 compiler.
static id<MTLRenderPipelineState> wire_overlay_pipeline(id<MTLFunction> first, int mesh, u64 topology,
                                                        const u64 threads[3], u64 color, u64 blend, u64 samples,
                                                        char *err, size_t errlen)
{
    if (samples > 1 && ![device supportsTextureSampleCount:samples]) { snprintf(err, errlen, "wire overlay pipeline: this chip has no %llu samples", samples); return nil; }
    id<MTLFunction> fragment = wire_overlay_fragment(color == MTLPixelFormatR8Unorm ? 1 : samples > 1 ? 2 : 0, err, errlen);
    if (!fragment) return nil;
    NSError *e = nil;
    id<MTLRenderPipelineState> pipeline = nil;
    void (^target)(MTLRenderPipelineColorAttachmentDescriptor *) = ^(MTLRenderPipelineColorAttachmentDescriptor *c) {
        c.pixelFormat = (MTLPixelFormat)color;
        c.blendingEnabled = blend & 1;
        c.sourceRGBBlendFactor = (MTLBlendFactor)(blend >> 1 & 31);
        c.destinationRGBBlendFactor = (MTLBlendFactor)(blend >> 6 & 31);
        c.rgbBlendOperation = (MTLBlendOperation)(blend >> 11 & 7);
        c.sourceAlphaBlendFactor = (MTLBlendFactor)(blend >> 14 & 31);
        c.destinationAlphaBlendFactor = (MTLBlendFactor)(blend >> 19 & 31);
        c.alphaBlendOperation = (MTLBlendOperation)(blend >> 24 & 7);
        c.writeMask = (MTLColorWriteMask)(blend >> 27 & 15);
    };
    if (!mesh) {
        MTLRenderPipelineDescriptor *d = [MTLRenderPipelineDescriptor new];
        d.vertexFunction = first;
        d.fragmentFunction = fragment;
        target(d.colorAttachments[0]);
        d.rasterSampleCount = samples > 1 ? samples : 1;
        d.inputPrimitiveTopology = (MTLPrimitiveTopologyClass)topology;
        pipeline = [device newRenderPipelineStateWithDescriptor:d error:&e];
    } else {
        MTLMeshRenderPipelineDescriptor *d = [MTLMeshRenderPipelineDescriptor new];
        d.meshFunction = first;
        d.fragmentFunction = fragment;
        target(d.colorAttachments[0]);
        d.rasterSampleCount = samples > 1 ? samples : 1;
        u64 mx = threads[0], my = threads[1] ? threads[1] : 1, mz = threads[2] ? threads[2] : 1;
        u64 n = mx * my * mz;
        if (n) {
            d.maxTotalThreadsPerMeshThreadgroup = n;
            if ((n & 31) == 0) d.meshThreadgroupSizeIsMultipleOfThreadExecutionWidth = YES;
            // B.3d uses the thread count set above, as in its main mesh pipeline.
        }
        pipeline = [device newRenderPipelineStateWithMeshDescriptor:d options:MTLPipelineOptionNone reflection:nil error:&e];
    }
    if (!pipeline) snprintf(err, errlen, "wire overlay pipeline: %s", e.localizedDescription.UTF8String ?: "?");
    return pipeline;
}

// The picture a pass with WIRE_TILE draws into: the one the caller has made, in tile memory only (memoryless), as long as that goes. Such a pass has to be done in one go. Where the chip would have to interrupt it,
// macOS gives the whole order up: "Too many unique viewports, scissor rectangles or depth-bias values to support memoryless render pass attachments", or "Too much geometry" (er_interrupted). In 2026-12-30-2 and
// -3 an M1 Max and an M2 Max did so in every picture with power lines in it, until the game ended: 120 wires in 600 draws, each behind a viewport of its own. An M4 never did, with 1480 draws (logs of
// players), and neither did the M2 of an iPad with 8192 of them outside of the game. There it took 65536 different scissor rectangles or depth-bias values, and with the picture in memory those went too
// (measured). So what an M1 Max runs out of I do not know, but `interrupted` once is enough: from then on the picture is one in memory, with as many samples in the same places, so the same comes out. It takes
// 17 MB at 1080p with four samples and 133 MB at 4K with eight. submit_lock held. `hold`: makes it resident. One of another size stays until the game ends, an order may still use it.
static id<MTLTexture> wire_tile_for(id<MTLTexture> asked, int interrupted, void (*hold)(id<MTLAllocation>))
{
    static NSMutableArray<id<MTLTexture>> *made;
    if (!interrupted || !asked || asked.storageMode != MTLStorageModeMemoryless) return asked;
    for (id<MTLTexture> t in made) if (t.width == asked.width && t.height == asked.height && t.sampleCount == asked.sampleCount && t.pixelFormat == asked.pixelFormat) return t;
    MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:asked.pixelFormat width:asked.width height:asked.height mipmapped:NO];
    d.textureType = asked.textureType;
    d.sampleCount = asked.sampleCount;
    d.usage = asked.usage;
    d.storageMode = MTLStorageModePrivate;
    d.hazardTrackingMode = MTLHazardTrackingModeUntracked;
    id<MTLTexture> const t = [asked.device newTextureWithDescriptor:d];
    if (!t) return asked;
    hold(t);
    if (!made) made = [NSMutableArray new];
    [made addObject:t];
    fprintf(stderr, "winmac_metal: WINMAC_WIRE_AA: macOS gave up an order because the chip had to interrupt a pass that draws into tile memory only. The wires are drawn into a picture in memory from now on (%.0f MB)\n",
            (double)t.allocatedSize / 1048576);
    return t;
}

// K_WIRE_RESOLVE: darkens the output toward the wire colour by the coverage, blending in tone-mapped
// (Reinhard, v / (1 + v)) space so sub-pixel edges against bright linear HDR sky stay smooth after the
// title's tone mapping. The output is float, or RGB9E5 packed in R32Uint (MetalFX's).
// What the resolve lists (redstone.h, REDSTONE_WIRES of them): the size of an indirect call of 64 threads each, how many there
// are, then x | y << 16 in pixels of the output and the title's depth of each. What does not fit is left out.
static const char *WIRE_RESOLVE_SOURCE =
    "#include <metal_stdlib>\n"
    "using namespace metal;\n"
    "struct Wires { atomic_uint groups; uint one[2]; atomic_uint count; uint2 at[131072]; };\n"
    "static_assert(sizeof(Wires) == 16 + 131072 * 8, \"as redstone.h says\");\n"
    "kernel void wires_begin(device uint *head [[buffer(1)]], uint i [[thread_position_in_grid]]) { head[i] = i == 1u || i == 2u ? 1u : 0u; }\n"
    "static inline void list_wire(device Wires &wires, uint2 p, float z) {\n"
    "    uint n = atomic_fetch_add_explicit(&wires.count, 1u, memory_order_relaxed);\n"
    "    if (n >= 131072u) return;\n"
    "    wires.at[n] = uint2(p.x | p.y << 16u, as_type<uint>(z));\n"
    "    atomic_fetch_max_explicit(&wires.groups, n / 64u + 1u, memory_order_relaxed);\n"
    "}\n"
    "struct P { uint2 size; float gain; float pad; float4 color; };\n"
    "static inline float3 blend_wire(float3 v, float3 target, float c) {\n"
    "    float3 d = min(v, target);\n"
    "    float3 vt = max(v, float3(0.0f));\n"
    "    float3 tv = vt / (1.0f + vt);\n"
    "    float3 td = max(d, float3(0.0f)) / (1.0f + max(d, float3(0.0f)));\n"
    "    float3 tm = mix(tv, min(tv, td), c);\n"
    "    return min(v, tm / max(1.0f - tm, 1e-4f));\n"
    "}\n"
    "static inline float3 unpack_rgb9e5(uint v) {\n"
    "    float s = exp2(float(int(v >> 27u)) - 24.0f);\n"
    "    return float3(float(v & 511u), float((v >> 9u) & 511u), float((v >> 18u) & 511u)) * s;\n"
    "}\n"
    "static inline uint pack_rgb9e5(float3 v) {\n"
    "    float3 c = clamp(select(float3(0.0f), v, isfinite(v)), float3(0.0f), float3(65408.0f));\n"
    "    float max_c = max(c.r, max(c.g, c.b));\n"
    "    int exp_shared = max(-16, (max_c > 0.0f) ? int(floor(log2(max_c))) : -16) + 16;\n"
    "    float denom = exp2(float(exp_shared - 24));\n"
    "    int max_m = int(floor(max_c / denom + 0.5f));\n"
    "    if (max_m == 512) { denom *= 2.0f; exp_shared += 1; }\n"
    "    uint r = min(511u, uint(floor(c.r / denom + 0.5f)));\n"
    "    uint g = min(511u, uint(floor(c.g / denom + 0.5f)));\n"
    "    uint b = min(511u, uint(floor(c.b / denom + 0.5f)));\n"
    "    return r | (g << 9u) | (b << 18u) | (uint(clamp(exp_shared, 0, 31)) << 27u);\n"
    "}\n"
    "kernel void wire_resolve(texture2d<half, access::read> cov [[texture(0)]],\n"
    "    texture2d<float, access::read_write> dst [[texture(1)]], constant P &a [[buffer(0)]],\n"
    "    uint2 p [[thread_position_in_grid]]) {\n"
    "    if (any(p >= a.size)) return;\n"
    "    float c = saturate(float(cov.read(p).r) * a.gain);\n"
    "    if (c <= 0.0f) return;\n"
    "    float4 v = dst.read(p);\n"
    "    v.rgb = blend_wire(v.rgb, a.color.rgb, c);\n"
    "    dst.write(v, p);\n"
    "}\n"
    "kernel void wire_resolve_listed(texture2d<half, access::read> cov [[texture(0)]],\n"
    "    texture2d<float, access::read_write> dst [[texture(1)]], constant P &a [[buffer(0)]],\n"
    "    device Wires &wires [[buffer(1)]], uint2 p [[thread_position_in_grid]]) {\n"
    "    if (any(p >= a.size)) return;\n"
    "    half4 wire = cov.read(p);\n"
    "    float c = saturate(float(wire.r) * a.gain);\n"
    "    if (c <= 0.0f) return;\n"
    "    list_wire(wires, p, float(wire.a));\n"
    "    float4 v = dst.read(p);\n"
    "    v.rgb = blend_wire(v.rgb, a.color.rgb, c);\n"
    "    dst.write(v, p);\n"
    "}\n"
    "kernel void wire_resolve_rgb9e5(texture2d<half, access::read> cov [[texture(0)]],\n"
    "    texture2d<uint, access::read_write> dst [[texture(1)]], constant P &a [[buffer(0)]],\n"
    "    uint2 p [[thread_position_in_grid]]) {\n"
    "    if (any(p >= a.size)) return;\n"
    "    float c = saturate(float(cov.read(p).r) * a.gain);\n"
    "    if (c <= 0.0f) return;\n"
    "    float3 v = unpack_rgb9e5(dst.read(p).r);\n"
    "    v = blend_wire(v, a.color.rgb, c);\n"
    "    dst.write(uint4(pack_rgb9e5(v), 0u, 0u, 0u), p);\n"
    "}\n"
    "kernel void wire_resolve_rgb9e5_listed(texture2d<half, access::read> cov [[texture(0)]],\n"
    "    texture2d<uint, access::read_write> dst [[texture(1)]], constant P &a [[buffer(0)]],\n"
    "    device Wires &wires [[buffer(1)]], uint2 p [[thread_position_in_grid]]) {\n"
    "    if (any(p >= a.size)) return;\n"
    "    half4 wire = cov.read(p);\n"
    "    float c = saturate(float(wire.r) * a.gain);\n"
    "    if (c <= 0.0f) return;\n"
    "    list_wire(wires, p, float(wire.a));\n"
    "    float3 v = unpack_rgb9e5(dst.read(p).r);\n"
    "    v = blend_wire(v, a.color.rgb, c);\n"
    "    dst.write(uint4(pack_rgb9e5(v), 0u, 0u, 0u), p);\n"
    "}\n";

static float wire_f32(u64 bits) { uint32_t b = (uint32_t)bits; float f; memcpy(&f, &b, 4); return f; }

struct wire_resolve_params { uint32_t size[2]; float gain, pad; float color[4]; };

// `packed`: the output is RGB9E5. `listed`: every pixel of a wire goes on the list at buffer 1 as well, which WIRES_BEGIN has emptied.
enum { WIRES_BEGIN = 4 };
static id<MTLComputePipelineState> wire_program(int which);
static id<MTLComputePipelineState> wire_resolve_pipeline(int packed, int listed) { return wire_program((packed ? 1 : 0) | (listed ? 2 : 0)); }
static id<MTLComputePipelineState> wire_program(int which)
{
    static id<MTLComputePipelineState> pipelines[5];
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        NSError *e = nil;
        id<MTLLibrary> lib = [device newLibraryWithSource:@(WIRE_RESOLVE_SOURCE) options:nil error:&e];
        NSString *names[5] = { @"wire_resolve", @"wire_resolve_rgb9e5", @"wire_resolve_listed", @"wire_resolve_rgb9e5_listed", @"wires_begin" };
        for (int i = 0; i < 5; i++) {
            id<MTLFunction> f = [lib newFunctionWithName:names[i]];
            if (f) pipelines[i] = [device newComputePipelineStateWithFunction:f error:&e];
            if (!pipelines[i]) fprintf(stderr, "winmac_metal: wire overlay resolve (%s): %s\n",
                names[i].UTF8String, e.localizedDescription.UTF8String ?: "?");
        }
    });
    return pipelines[which];
}

// K_WIRE_RESOLVE's operands `o`: coverage texture, output texture, width | height << 32, gain | 0, red | green,
// blue | 0 (float bits). Encoded on `compute`; 1 when dispatched.
static int wire_resolve(id<MTLComputeCommandEncoder> compute, id<MTLTexture> cov, id<MTLTexture> dst, const u64 *o)
{
    if (!cov || !dst) return 0;
    id<MTLComputePipelineState> pipeline = wire_resolve_pipeline(dst.pixelFormat == MTLPixelFormatR32Uint, 0);
    if (!pipeline) return 0;
    struct wire_resolve_params wp = {
        { (uint32_t)(o[2] & 0xffffffffull), (uint32_t)(o[2] >> 32) },
        wire_f32(o[3] & 0xffffffffull), 0.0f,
        { wire_f32(o[4] & 0xffffffffull), wire_f32(o[4] >> 32), wire_f32(o[5] & 0xffffffffull), 0.0f },
    };
    [compute setComputePipelineState:pipeline];
    [compute setTexture:cov atIndex:0];
    [compute setTexture:dst atIndex:1];
    [compute setBytes:&wp length:sizeof(wp) atIndex:0];
    [compute dispatchThreadgroups:MTLSizeMake((wp.size[0] + 7) / 8, (wp.size[1] + 7) / 8, 1)
            threadsPerThreadgroup:MTLSizeMake(8, 8, 1)];
    [compute memoryBarrierWithScope:MTLBarrierScopeTextures];
    return 1;
}

// K_WIRE_GUARD: what these draws may cost, and whether what they read is still theirs.
//
// The title's program runs here a second time, some 35 ms behind the first, and the title may have been told by then that the GPU is done with the
// list: it can use that memory for something else. A program that takes any numbers for the points of a cable makes triangles as large as the
// picture of them, 128 a group, and as nobody clips or hides them the GPU paints all of them, nine times each. A session ended after 152 minutes
// in an order that took it more than 6 s, very likely here.
//
// So each wire is first drawn once into a picture of 63 x 35 pixels, where the GPU counts its samples as it does for a visibility test: a real wire
// has none or a few of them, and even the worst of these draws together take a few ms. wire_decide then writes the numbers that the real draws
// begin with (they are indirect). A wire that has more samples than the caller allows for one gets zeros, and so does each that does not fit any
// more with those ahead of it into what the caller allows for all.
//
// And whether it is still what the title drew can be seen: in the order in which the title draws a wire, behind its draws, WIRE_LOOK notes what the wire
// reads, before the title can be told that the GPU is done with it. That is each entry of its tables, and what is in the constants and buffers they
// name. Right ahead of the real draws it looks again, on the GPU, once for all wires. The first of them reads the same some microseconds later, but the
// last of a thousand draws nearly 1 ms later, and of two thousand 1.5 ms (calculated from 0.8 us for each on an M5 Pro): what the title changes in
// that time nobody sees. But it was 35 ms before. A wire that has another buffer in an entry, or other numbers in a buffer of up to 4 KB, gets zeros too.
// Of a larger buffer only the beginning is looked at, and that need not be this wire's: such a wire is drawn and counted, but only up to an
// eighth of what one may fill otherwise. So is one that has another texture. No processor reads any of it.
//
// Its operands: WIRE_COUNT, which: the samples of the draws that follow are that wire's (in a pass with WIRE_SEES). WIRE_DECIDE, struct wire_ask,
// as many struct wire_one as it says (outside of a pass). WIRE_DRAW, which, the kind (0 a draw, 1 with indices, 3 of mesh groups), then what a draw has
// besides its counts: the primitive (0, 1), whether the indices are wide, their buffer and the offset (1), threads x y z of a mesh group (3).
// WIRE_LOOK, 0 to note and 1 to compare, the title's heap of views, the first place among the notes and how many, then as many numbers of entries, two in
// a word (outside of a pass).
enum { WIRE_COUNT, WIRE_DECIDE, WIRE_DRAW, WIRE_LOOK };
#define WIRE_SEES (1ull << 62)              // on the actions of the first target of a pass
enum { WIRES_MOST = 4096, WIRE_GUARD_BYTES = WIRES_MOST * 20, WIRE_TURNS = 3 };       // wire_guard has the numbers told, for so many pictures one after the other
enum { WIRE_LOOKS = 32768, WIRE_NOTE = 48 };                                        // wire_notes: so many notes of that size, then a word for each that says what became of it. The caller goes round
struct wire_ask { uint32_t wires, one, all, picture; };                             // one, all: the most samples of a wire and of all together; picture: how many it has
struct wire_one { uint32_t asked[5], look, looks, pad; };                           // asked: the draw's counts as an indirect draw reads them; look, looks: which notes are its
_Static_assert(sizeof(struct wire_ask) == 16 && sizeof(struct wire_one) == 32, "as the caller writes them");
struct wire_said { uint32_t large, other, beside, one, all, pictures; };            // left out as too large and as changed; drawn though the beginning of a larger buffer had changed; the most samples of a wire and of all together that were drawn; how often it was asked

static const char *WIRE_GUARD_SOURCE =
    "#include <metal_stdlib>\n"
    "using namespace metal;\n"
    "constant uint WHOLE = 1024u;\n"                                                // the dwords that are looked at
    "struct Ask { uint wires, one, all, picture; };\n"
    "struct One { uint asked[5], look, looks, pad; };\n"
    "struct Look { uint first, count, compares, pad; };\n"
    "struct Entry { device const uint *at; ulong view, bytes; };\n"                 // as the converter's programs read it
    "struct Note { ulong at, view, bytes, pad; uint4 sum; };\n"
    "struct Said { uint large, other, beside, one, all, pictures; };\n"
    "kernel void wire_look(constant Look &a [[buffer(0)]], constant uint *slots [[buffer(1)]], device const Entry *heap [[buffer(2)]],\n"
    "    device Note *notes [[buffer(3)]], device uint *same [[buffer(4)]], uint i [[thread_position_in_grid]]) {\n"
    "    if (i >= a.count) return;\n"
    "    const Entry e = heap[slots[i]];\n"                                       // once: the title may be at it
    "    const ulong at = ulong(e.at), view = e.view, bytes = e.bytes;\n"
    "    device Note &n = notes[a.first + i];\n"
    "    const bool entry = a.compares == 0u || (n.at == at && n.view == view && n.bytes == bytes);\n"
    "    const uint words = uint(bytes) / 4u, looked = min(words, WHOLE);\n"
    "    uint4 sum = uint4(1u, 2u, 3u, 4u);\n"
    // Four at a time. A buffer need not end with four: zeros stand for what it does not have.
    "    if (entry && at != 0ul) for (uint k = 0; k < looked; k += 4u)\n"
    "        sum = (sum ^ uint4(e.at[k], k + 1u < looked ? e.at[k + 1u] : 0u, k + 2u < looked ? e.at[k + 2u] : 0u, k + 3u < looked ? e.at[k + 3u] : 0u)) * 0x9E3779B1u;\n"
    "    if (a.compares == 0u) { n.at = at; n.view = view; n.bytes = bytes; n.sum = sum; return; }\n"
    // 1: as noted. 0: the wire is left out. 2: it is drawn, and counted.
    "    uint is = 1u;\n"
    "    if (!entry) is = at != 0ul || n.at != 0ul ? 0u : 2u;\n"                   // another buffer; another texture
    "    else if (!all(sum == n.sum)) is = words <= WHOLE ? 0u : 2u;\n"            // other numbers; of a larger buffer that is only its beginning
    "    same[a.first + i] = is;\n"
    "}\n"
    "kernel void wire_decide(constant Ask &a [[buffer(0)]], constant One *wires [[buffer(1)]], device const uint *same [[buffer(2)]],\n"
    "    device const ulong *seen [[buffer(3)]], device uint *told [[buffer(4)]], device Said &said [[buffer(5)]]) {\n"
    "    ulong all = 0;\n"
    "    uint one = 0;\n"
    "    for (uint i = 0; i < a.wires; i++) {\n"
    "        constant One &w = wires[i];\n"
    "        bool was = true, beside = false;\n"
    "        for (uint k = 0; k < w.looks; k++) { was = was && same[w.look + k] != 0u; beside = beside || same[w.look + k] == 2u; }\n"
    // Something else at the beginning of a larger buffer may be another's, or the very numbers of this wire: it is drawn only as long as it is small.
    "        bool fits = seen[i] <= ulong(beside ? a.one / 8u : a.one) && all + seen[i] <= ulong(a.all);\n"
    "        if (was && fits) { all += seen[i]; one = max(one, uint(seen[i])); said.beside += beside ? 1u : 0u; }\n"
    "        else if (was) said.large += 1u;\n"
    "        else said.other += 1u;\n"
    "        for (uint k = 0; k < 5u; k++) told[5u * i + k] = was && fits ? w.asked[k] : 0u;\n"
    "    }\n"
    "    said.one = max(said.one, one);\n"
    "    said.all = max(said.all, uint(all));\n"
    "    said.pictures += 1u;\n"
    "}\n";

static id<MTLBuffer> wire_seen[WIRE_TURNS], wire_guard, wire_guard_said, wire_notes;       // submit_lock held, for these and wire_turn. The results of a visibility test must be near the start of their buffer, so each picture has one of its own
static uint32_t wire_turn;                                      // which of them the open picture has

// The two programs: 0 wire_look, 1 wire_decide.
static id<MTLComputePipelineState> wire_guard_program(int which)
{
    static id<MTLComputePipelineState> made[2];
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        MTLCompileOptions *o = [MTLCompileOptions new];
        o.languageVersion = MTLLanguageVersion3_1;
        NSError *e = nil;
        id<MTLLibrary> lib = [device newLibraryWithSource:@(WIRE_GUARD_SOURCE) options:o error:&e];
        NSString *names[2] = { @"wire_look", @"wire_decide" };
        for (int i = 0; i < 2; i++) {
            id<MTLFunction> f = [lib newFunctionWithName:names[i]];
            if (f) made[i] = [device newComputePipelineStateWithFunction:f error:&e];
            if (!made[i]) fprintf(stderr, "winmac_metal: wire guard (%s): %s\n", names[i].UTF8String, e.localizedDescription.UTF8String ?: "?");
        }
    });
    return made[which];
}

// Whether there is memory for all of it, and the programs. If not nothing is counted, and no wire is drawn.
static int wire_guard_made(void)
{
    static int none;
    if (!wire_guard && !none) {
        const MTLResourceOptions untracked = MTLResourceHazardTrackingModeUntracked;
        int all = 1;
        for (int i = 0; i < WIRE_TURNS; i++) all &= (wire_seen[i] = [device newBufferWithLength:WIRES_MOST * 8 options:MTLResourceStorageModePrivate | untracked]) != nil;
        wire_guard = [device newBufferWithLength:WIRE_GUARD_BYTES * WIRE_TURNS options:MTLResourceStorageModePrivate | untracked];
        wire_guard_said = [device newBufferWithLength:sizeof(struct wire_said) options:MTLResourceStorageModeShared | untracked];
        wire_notes = [device newBufferWithLength:WIRE_LOOKS * (WIRE_NOTE + 4) options:MTLResourceStorageModePrivate | untracked];
        if (!all || !wire_guard || !wire_guard_said || !wire_notes || !wire_guard_program(0) || !wire_guard_program(1)) {
            none = 1; wire_guard = nil;
            fprintf(stderr, "winmac_metal: the wires are not drawn again: what is to guard them cannot be made\n");
        } else memset(wire_guard_said.contents, 0, sizeof(struct wire_said));
    }
    return wire_guard != nil;
}
// A pass begins that counts: its buffer for the results.
static id<MTLBuffer> wire_guard_begins(void)
{
    wire_turn = (wire_turn + 1) % WIRE_TURNS;
    return wire_guard_made() ? wire_seen[wire_turn] : nil;
}
static inline u64 wire_told_at(u64 which) { return (u64)wire_turn * WIRE_GUARD_BYTES + 20 * which; }

// WIRE_DECIDE's operands behind the first, `words` of them, with their places. NULL if they are not as they must be: the programs would read past what they are given.
static const struct wire_one *wire_guard_ones(const u64 *o, u64 words, struct wire_ask *ask)
{
    if (words < 2) return NULL;
    memcpy(ask, o, sizeof *ask);
    const struct wire_one *const one = (const void *)(o + 2);
    if (!ask->wires || ask->wires > WIRES_MOST || words != 2 + 4ull * ask->wires) return NULL;
    for (uint32_t i = 0; i < ask->wires; i++) if (one[i].looks > WIRE_LOOKS || one[i].look > WIRE_LOOKS - one[i].looks) return NULL;
    return one;
}
// The same of WIRE_LOOK: what its program is told, then come the numbers of the entries. 0 if they are not as they must be, or are entries that the heap does not have.
struct wire_looks { uint32_t first, count, compares, pad; };
static int wire_guard_looks(const u64 *o, u64 words, u64 heap_bytes, struct wire_looks *look)
{
    if (words < 4) return 0;
    *look = (struct wire_looks){ (uint32_t)o[2], (uint32_t)(o[2] >> 32), o[0] != 0, 0 };
    if (!look->count || look->count > WIRE_LOOKS || look->first > WIRE_LOOKS - look->count || words != 3 + (look->count + 1ull) / 2) return 0;
    const uint32_t *const slots = (const void *)(o + 3);
    for (uint32_t i = 0; i < look->count; i++) if (slots[i] >= heap_bytes / 24) return 0;
    return 1;
}

// For the log, when something was left out (the first time, then each time their number has doubled) and now and then how much the wires fill at most.
static void wire_guard_tell(const struct wire_said *said, uint32_t picture)
{
    static uint32_t left, due = 600;
    const uint32_t large = said->large, other = said->other, pictures = said->pictures;
    const int more = large + other > left;
    if (!more && pictures < due) return;
    if (more) left = 2 * (large + other) - 1;
    while (due && pictures >= due) due *= 2;
    fprintf(stderr, "winmac_metal: wires drawn again: in %u pictures %u were left out because they were too large for a wire, and %u because the title had written over what they are made of (%u more had something else "
            "at the beginning of a larger buffer, which alone does not count); the largest filled %.1f %% of the picture, and all of a picture together at most %.1f %%\n",
            pictures, large, other, said->beside, 100.0 * said->one / picture, 100.0 * said->all / picture);
}
