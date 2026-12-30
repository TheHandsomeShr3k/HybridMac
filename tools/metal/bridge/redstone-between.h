// SPDX-License-Identifier: GPL-3.0-or-later
// Pictures at other times than the middle, out of the one in the middle that AMD Redstone's networks made (WINMAC_FG_PICTURES=3 or 4). Included by metal-bridge.sh ahead of present().
// A stand-in: it copies the one in the middle.
#pragma once

// Whether it can, for pictures of this format and size. Under submit_lock.
__attribute__((unused)) static int rb_ready(MTLPixelFormat format, NSUInteger w, NSUInteger h)
{
    (void)format;
    return w && h;
}
// Writes the picture at `t` (0 to 1; the middle is there already) between `before` and `now` into `to`, which is like `middle`. In `cb`, behind the last step of the one in the middle: `between` is the fence
// that this updated, and whoever draws waits for the same one. `ahead`: the way that went over the Neural Engine, NULL: the chip's own. 0: it did not, and `to` holds nothing.
__attribute__((unused)) static int rb_make(id<MTLCommandBuffer> cb, struct redstone_ahead *ahead, float t, id<MTLTexture> before, id<MTLTexture> now, id<MTLTexture> middle, id<MTLTexture> to, id<MTLFence> between)
{
    (void)ahead; (void)t; (void)before; (void)now;
    id<MTLBlitCommandEncoder> const b = [cb blitCommandEncoder];
    [b waitForFence:between];
    [b copyFromTexture:middle toTexture:to];
    [b updateFence:between];
    [b endEncoding];
    return 1;
}
