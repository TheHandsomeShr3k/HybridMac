// SPDX-License-Identifier: GPL-3.0-or-later
// Pictures at other times than the middle, out of the one in the middle that AMD Redstone's networks made (WINMAC_FG_PICTURES=3 or 4). Included by metal-bridge.sh ahead of present().
// The step itself is on the other side: redstone-times.h.
#pragma once

// Whether it can, for pictures of this format and size: 1 yes, 0 not yet (the first question has it made in the background), -1 never. Under submit_lock.
__attribute__((unused)) static int rb_ready(MTLPixelFormat format, NSUInteger w, NSUInteger h)
{
    return redstone_times_ready(format, w, h);
}
// Writes the picture at `t` (0 to 1; the middle is there already) between `before` and `now` into `to`, which is like `middle`. In `cb`, behind the last step of the one in the middle: `between` is the fence
// that this updated, and whoever draws waits for the same one. `ahead`: the way that went over the Neural Engine, NULL: the chip's own. 0: it did not, and `to` holds nothing.
__attribute__((unused)) static int rb_make(id<MTLCommandBuffer> cb, struct redstone_ahead *ahead, float t, id<MTLTexture> before, id<MTLTexture> now, id<MTLTexture> middle, id<MTLTexture> to, id<MTLFence> between)
{
    char why[300] = "";
    if (redstone_times(cb, ahead, t, before, now, middle, to, between, why, sizeof why)) return 1;
    static int told;
    if (told < 3) { told++; fprintf(stderr, "winmac_metal: AMD Redstone made no picture at %.2f: %s\n", t, why); }
    return 0;
}
// The same without the networks, for the first of several (WINMAC_FG_QUICK=1): right behind act 0 (or redstone_make), in the same `cb`. `between`: the fence that this updated.
__attribute__((unused)) static int rb_first(id<MTLCommandBuffer> cb, struct redstone_ahead *ahead, float t, id<MTLTexture> before, id<MTLTexture> now, id<MTLTexture> to, id<MTLFence> between)
{
    return rb_make(cb, ahead, t, before, now, nil, to, between);
}
