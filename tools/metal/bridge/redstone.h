// SPDX-License-Identifier: GPL-3.0-or-later
// AMD's frame generation ("Redstone") beside Apple's: all the bridge (tools/macos/metal-bridge.sh) knows of it. Its model and its programs are never part
// of this repository: Setup makes a folder out of AMD's own file on each Mac (WINMAC_REDSTONE_ROOT). Without that folder nothing here does anything.
// redstone-glue.h has the other side. Every call is under the bridge's submit lock.
#pragma once
#import <Metal/Metal.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#ifdef __cplusplus
extern "C" {
#endif

// WINMAC_REDSTONE_FG asks for it.
int redstone_asked(void);
// Its files are where WINMAC_REDSTONE_ROOT says and this Mac can run them; else `why` says what is missing.
int redstone_there(id<MTLDevice> device, char *why, size_t room);

// Its own depth and motion, taken from the upscale's: near / distance for a near plane of 0.1, and pixels of the render size. Textures 0 depth,
// 1 motion, 2 depth out (R32Float), 3 motion out (RG16Float), buffer 0 the arguments, threadgroups of 8 x 8. Nil until the program is made.
struct redstone_take { uint32_t w, h; float mv_sx, mv_sy, z_scale, z_bias; };
id<MTLComputePipelineState> redstone_take_program(int depth_is_r32f);
struct redstone_take redstone_take_args(uint32_t w, uint32_t h, float mv_sx, float mv_sy, float near_plane, float far_plane, int reversed);

// 1 ready for pictures of this format and size, 0 being made in the background, -1 refused (`why`).
int redstone_ready(MTLPixelFormat format, uint64_t w, uint64_t h, uint64_t in_w, uint64_t in_h, char *why, size_t room);

// The list of whole wires below: this many at most.
enum { REDSTONE_WIRES = 131072, REDSTONE_WIRES_BYTES = 16 + REDSTONE_WIRES * 8 };
struct redstone_picture {
    __unsafe_unretained id<MTLTexture> now, before, depth, motion, out;
    __unsafe_unretained id<MTLTexture> depth_before;   // the `depth` of the last call that did not return -1. Nil: overwritten since, or AMD's own last step is wanted
    __unsafe_unretained id<MTLFence> fence;      // waited for before all of it, updated behind it
    float fov;                                   // vertical, in degrees
    int reset;                                   // nothing before this one counts
    // Every pixel of a wire, for a wire thinner than a pixel is in depth and motion only in places: the size of an indirect call of 64 threads each,
    // how many there are, then x | y << 16 in pixels of `now` and the title's depth of each. They are written into `depth` and `motion`, as part of
    // the world that stands still. `take` turns that depth into ours. Nil: none.
    __unsafe_unretained id<MTLBuffer> wires;
    struct redstone_take take;
};
// 1: `out` gets the picture between `before` and `now`. 0: `now` begins a history, there is none this time. -1: nothing was encoded (`why`).
// `before` has to be the `now` of the last call.
int redstone_make(id<MTLCommandBuffer> commands, const struct redstone_picture *picture, char *why, size_t room);

// The way over the Neural Engine (WINMAC_REDSTONE_NEURAL, fg-neural.h): the same picture in three acts of the graphics chip, with one network calculated behind each of the first two.
// Without the switch nothing of all this is looked for.
// 1 is a yes. 2 as well, and then it goes that way however fast the title is: to see what that is like (rt_fits in redstone-turn.h).
static inline int redstone_neural_asked(void) { const char *e = getenv("WINMAC_REDSTONE_NEURAL"); return !e ? 0 : !strcmp(e, "1") ? 1 : !strcmp(e, "2") ? 2 : 0; }
// 1: it is there for the pictures that redstone_ready said 1 to last. Always 0 without the switch.
int redstone_neural(void);
// And what both networks took for one in Setup's test, at the pace of a title (s). 0: that did not say.
double redstone_neural_takes(void);
// Act 0, in the place of redstone_make, on the same history and with the same answers. After a 1 `ahead` is what the rest goes by, and stays until redstone_let_go.
struct redstone_ahead;
int redstone_ahead(id<MTLCommandBuffer> commands, const struct redstone_picture *picture, struct redstone_ahead **ahead, char *why, size_t room);
// Act 1 or 2, right behind that and under the same lock, into command buffers of any queue. They may be handed to the chip when what lies ahead of them is over, or never. No other picture is begun
// until then. `fence`: updated behind it for what follows in the same command buffer. 0: refused (`why`).
int redstone_act(struct redstone_ahead *ahead, int act, id<MTLCommandBuffer> commands, id<MTLFence> fence, char *why, size_t room);
// Calculates network 0 (when act 0 is done) or 1 (when act 1 is done), and is back when that is over. On whatever thread. 0: the Neural Engine refused (`why`).
int redstone_network(struct redstone_ahead *ahead, int which, char *why, size_t room);
void redstone_let_go(struct redstone_ahead *ahead);

// Pictures at other times than the middle, out of the one there (redstone-times.h, WINMAC_FG_PICTURES). 1 ready for the pictures that redstone_ready said 1 to last, if they are of this format and size,
// 0 not yet: the first question has it made in the background, -1 never.
int redstone_times_ready(MTLPixelFormat format, uint64_t w, uint64_t h);
// Behind the last step of the picture in the middle, that is redstone_make, or act 2 of `ahead`, and before the next picture is begun: `out` gets the one at `t`, 0 to 1. The textures are all like `now`.
// `fence`: waited for before it, updated behind it. 0: nothing was encoded (`why`).
// `middle` nil: one that does without the networks. Then it may stand right behind act 0, or redstone_make, in the same command buffer, and is done long before they are.
int redstone_times(id<MTLCommandBuffer> commands, struct redstone_ahead *ahead, float t, id<MTLTexture> before, id<MTLTexture> now, id<MTLTexture> middle, id<MTLTexture> out, id<MTLFence> fence,
                   char *why, size_t room);

// How many of the points looked at fit the camera's movement as it was found, 0 to 1, a few pictures ago.
float redstone_camera_share(void);
// How it computes on this Mac, for the log.
const char *redstone_way(void);

#ifdef __cplusplus
}
#endif
