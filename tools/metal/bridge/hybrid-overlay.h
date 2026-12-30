// SPDX-License-Identifier: GPL-3.0-or-later
// The F10 menu over a picture (hybrid-menu.h draws it). Included once, behind hdr.h. The menu goes through the program that lays the game's
// interface over the picture, which takes transparency; the one of the other panels (panel_pipeline) does not.
#pragma once
#include "hybrid-menu.h"

static int hm_shown;    // place 0 holds this menu, not the classic panel
static void set_picture_viewport(id<MTLRenderCommandEncoder> encoder, MTLViewport viewport);
static MTLViewport picture_viewport(NSUInteger width, NSUInteger height, BOOL fit);
static BOOL picture_fit_enabled(void);

// nil, whatever went wrong: the caller then sends the classic panel.
static id<MTLTexture> hm_upload(const struct panel_args *a)
{
    CGContextRef c = NULL;
    id<MTLTexture> t = nil;
    if (!overlay_pipeline) return nil;
    @try {
        // For the picture, not for the bars beside it: in a window as tall as a MacBook's screen its letters would be scaled once more.
        const MTLViewport v = picture_viewport(a->width, a->height, picture_fit_enabled());
        c = hm_menu((const void *)(uintptr_t)a->pixels, a->value, (size_t)v.width, (size_t)v.height, hm_is_day());
        if (!c) return nil;
        const size_t w = CGBitmapContextGetWidth(c), h = CGBitmapContextGetHeight(c);
        uint8_t *bytes = CGBitmapContextGetData(c);
        // Core Graphics multiplied the colours by their opacity; the program does that itself.
        for (size_t i = 0; i < w * h; i++) {
            uint8_t *px = bytes + i * 4;
            const unsigned alpha = px[3];
            if (alpha && alpha < 255)
                for (int k = 0; k < 3; k++) px[k] = (uint8_t)MIN(255u, (px[k] * 255u + alpha / 2) / alpha);
        }
        MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm
                                                                                     width:w height:h mipmapped:NO];
        d.usage = MTLTextureUsageShaderRead;
        d.storageMode = MTLStorageModeShared;
        // A new texture each time: a present still on its way keeps the one before.
        t = [device newTextureWithDescriptor:d];
        [t replaceRegion:MTLRegionMake2D(0, 0, w, h) mipmapLevel:0 withBytes:bytes bytesPerRow:w * 4];
    } @catch (NSException *e) {
        static int said;
        if (!said++) fprintf(stderr, "winmac_metal: the menu was not drawn (%s), the classic panel stands in\n", e.reason.UTF8String ?: "?");
        t = nil;
    }
    if (c) CGContextRelease(c);
    return t;
}

// In the middle of `outer`, for the real picture and for the one made between two alike: both get it after everything else, so nothing is
// ever made out of a picture that has the menu in it. Never larger than the picture, whatever size the menu was drawn for.
static int hm_overlay(id<MTLRenderCommandEncoder> encoder, MTLViewport outer, id<MTLTexture> t)
{
    id<MTLRenderPipelineState> pipe = overlay_pipeline;
    if (hdr_now.wide) {
        // The menu is sRGB even when the game's interface has PQ codes. Its table is bound anew: the frame counter uses the same slot.
        pipe = hdr_programs[1][0][HDR_OVERLAY];
        if (!hdr_tables) return 0;
        [encoder setFragmentBuffer:hdr_tables offset:hdr_table_at() atIndex:0];
    }
    if (!pipe || outer.width < 1 || outer.height < 1 || !t.width || !t.height) return 0;
    const double scale = fmin(1.0, fmin(outer.width / t.width, outer.height / t.height));
    MTLViewport v = outer;
    v.width = fmax(1.0, floor(t.width * scale));
    v.height = fmax(1.0, floor(t.height * scale));
    v.originX = floor(outer.originX + (outer.width - v.width) * .5);
    v.originY = floor(outer.originY + (outer.height - v.height) * .5);
    set_picture_viewport(encoder, v);
    [encoder setRenderPipelineState:pipe];
    [encoder setFragmentTexture:t atIndex:0];
    [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    set_picture_viewport(encoder, outer);
    return 1;
}
