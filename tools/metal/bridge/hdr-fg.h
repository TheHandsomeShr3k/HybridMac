// HDR output and frame generation together (`WINMAC_HDR_FG=1` with `WINMAC_HDR=1`, off unless set). Without it the title hears no to HDR while frame
// generation is on. hdr.h includes this once, behind its programs. With it:
//   - a picture of 10 bits is drawn once into a texture of 16, its codes as they are (hdr_keep_picture). MetalFX and AMD Redstone make theirs of two such
//     pictures, in codes as well: steps of PQ are even to the eye as those of sRGB are, which light is not, and all of them are below 1.
//   - a made picture goes to the window by the same programs and the same table as a real one, and the real one is shown from its copy as well. So the two
//     differ in nothing but what was made: they take turns 60 times a second, and any difference in brightness would flicker.
//   - pictures of 8 bits (films) are made as without HDR. No history goes from the one to the other.
// Everything here runs under submit_lock, but for the making of the programs.
enum { HDR_REST, HDR_MARK, HDR_MARKS };
static int hdr_fg;                                      // the switch is on and the programs are there. Set before hdr_told is
static id<MTLRenderPipelineState> hdr_keep, hdr_marks[2][HDR_MARKS];    // [WINMAC_HDR_LOOK][which]

static int hdr_fg_wanted(void) { const char *e = getenv("WINMAC_HDR_FG"); return e && strcmp(e, "0") != 0; }

static NSString *const HDR_FG_MARKS =
#define FG_MARKS_LINES
#define FG_MARKS_DRAWS
#include "fg-marks.h"
#undef FG_MARKS_DRAWS
#undef FG_MARKS_LINES
    ;
static NSString *const HDR_FG_PROGRAMS =
#include "hdr-fg-programs.h"
    ;
static int hdr_fg_make(void)
{
    static const char *const names[2][HDR_MARKS] = { { "hdr_rest", "hdr_mark" }, { "hdr_rest_codes", "hdr_mark_codes" } };
    NSString *all = [@[ @"#include <metal_stdlib>\nusing namespace metal;\n#define fragment\n", PRESENT_SOURCE, HI_PROGRAMM, HDR_FG_MARKS,
#include "hdr-programs.h"
    , @"#undef fragment\n", HDR_FG_PROGRAMS ] componentsJoinedByString:@""];
    NSError *e = nil;
    id<MTLLibrary> library = [device newLibraryWithSource:all options:nil error:&e];
    MTLFunctionConstantValues *v = [MTLFunctionConstantValues new];
    const bool no = false;                              // an interface in sRGB codes, into light
    [v setConstantValue:&no type:MTLDataTypeBool atIndex:0];
    [v setConstantValue:&no type:MTLDataTypeBool atIndex:1];
    MTLRenderPipelineDescriptor *d = [MTLRenderPipelineDescriptor new];
    MTLRenderPipelineColorAttachmentDescriptor *c = d.colorAttachments[0];
    c.pixelFormat = MTLPixelFormatRGBA16Float;
    d.vertexFunction = [library newFunctionWithName:@"present_vertex"];
    d.fragmentFunction = [library newFunctionWithName:@"hdr_keep" constantValues:v error:&e];
    if (d.vertexFunction && d.fragmentFunction) hdr_keep = [device newRenderPipelineStateWithDescriptor:d error:&e];
    int have = hdr_keep != nil;
    for (int look = 0; look < 2; look++) for (int i = 0; i < HDR_MARKS; i++) {
        d.vertexFunction = [library newFunctionWithName:i == HDR_MARK ? @"mk_vertex" : @"present_vertex"];
        d.fragmentFunction = [library newFunctionWithName:@(names[look][i]) constantValues:v error:&e];
        c.blendingEnabled = !look;                      // as hdr_overlay, and as hdr_overlay_codes, which does it itself
        c.sourceRGBBlendFactor = MTLBlendFactorSourceAlpha;
        c.destinationRGBBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
        c.sourceAlphaBlendFactor = MTLBlendFactorZero;
        c.destinationAlphaBlendFactor = MTLBlendFactorOne;
        if (d.vertexFunction && d.fragmentFunction) hdr_marks[look][i] = [device newRenderPipelineStateWithDescriptor:d error:&e];
        have += hdr_marks[look][i] != nil;
    }
    if (have != 1 + 2 * HDR_MARKS) fprintf(stderr, "winmac_metal: HDR: no programs for frame generation: %s\n", e.localizedDescription.UTF8String ?: "?");
    return have == 1 + 2 * HDR_MARKS;
}

// The format frame generation, and the scaler behind it, keep a picture in: its own, or 16 bits for one of 10.
static MTLPixelFormat hdr_kept(id<MTLTexture> plane)
{
    return atomic_load(&hdr_told) && hdr_fg && mfx_fg_enabled && plane.pixelFormat == MTLPixelFormatRGB10A2Unorm ? MTLPixelFormatRGBA16Float : plane.pixelFormat;
}
// Its codes into `to`, a render target of that format and of its size.
static void hdr_keep_picture(id<MTLCommandBuffer> cb, id<MTLTexture> plane, id<MTLTexture> to)
{
    MTLRenderPassDescriptor *pass = [MTLRenderPassDescriptor renderPassDescriptor];
    pass.colorAttachments[0].texture = to;
    pass.colorAttachments[0].loadAction = MTLLoadActionDontCare;
    pass.colorAttachments[0].storeAction = MTLStoreActionStore;
    id<MTLRenderCommandEncoder> e = [cb renderCommandEncoderWithDescriptor:pass];
    [e waitForFence:fence beforeStages:MTLRenderStageFragment];
    [e setRenderPipelineState:hdr_keep];
    [e setFragmentTexture:plane atIndex:0];
    [e drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    [e updateFence:fence afterStages:MTLRenderStageFragment];
    [e endEncoding];
}

// Whether a picture may be made ahead of this one, behind hdr_begin. `interface`: the title's displays came as a picture of their own. In the title's picture
// they would be moved with the world, and to tell them apart takes a copy in the middle of its work, which is made for 8 bits.
static int hdr_makes(int interface)
{
    static int layered, bare;
    if (!hdr_now.on || !hdr_now.scene) return 1;
    layered |= interface;
    if (!layered && ++bare == 300) fg_idle(14, "with HDR it needs the title's displays as a picture of their own, and this title draws them into its picture");
    return layered && hdr_now.wide;                     // not wide: the window's layer is on its way to 16 bits
}

// What lays the interface over a made picture (fg-marks.h): the marks that go (1) and all the rest (0). Nil: it is laid over it whole.
static id<MTLRenderPipelineState> hdr_mark(int which) { return hdr_fg && hdr_now.wide && !hdr_now.overlay ? hdr_marks[hdr_look > 0][which] : nil; }
// The code of white in this picture, for the guard (fg-guard.h).
static float hdr_white_code(void) { return (float)hdr_code(hdr_white); }
