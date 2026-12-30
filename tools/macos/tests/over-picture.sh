#!/bin/sh
# The words over the picture (tools/metal/bridge/over-picture.h): when they come, where they are, that all of them can be read, and that they go. The bridge's own text with a layer in no window, and what
# macOS draws of it on the processor. Nothing opens and no GPU is asked for anything.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-over-picture.XXXXXX")"
trap 'rm -f "$tmp/check.m" "$tmp/check"; rmdir "$tmp"' EXIT
{
    cat <<'OBJC'
#import <Cocoa/Cocoa.h>
#import <QuartzCore/QuartzCore.h>
#include <assert.h>
#include <stdatomic.h>
typedef unsigned long long u64;
#define WM_X86_ORDER
static CALayer *layer;
static void *metal_view;
static u64 clock_is = 1000000000000ull;
static u64 now_ns(void) { return clock_is; }
static double camera;
static double beside_camera_main(void) { return camera; }
static _Atomic u64 hf_fehler_zuletzt;
OBJC
    cat "$root/tools/metal/bridge/over-picture.h"
    cat <<'OBJC'
#define IS(what, is) do { const double a_ = (double)(what), b_ = (double)(is); if (a_ != b_) { printf("line %d: %s is %g, not %g\n", __LINE__, #what, a_, b_); return 1; } } while (0)
#define HOLDS(what) do { if (!(what)) { printf("line %d: %s\n", __LINE__, #what); return 1; } } while (0)
static CALayer *screen;                              // what the title's layer lies in: here y counts from below, as on a screen of macOS
static void picture(double w, double h, int flipped)
{
    screen = [CALayer layer];
    screen.frame = CGRectMake(0, 0, w, h);
    layer = [CALayer layer];
    layer.frame = screen.bounds;
    layer.geometryFlipped = flipped;                 // as AppKit has it in a view that counts from above
    [screen addSublayer:layer];
    ov_box = nil;
}
// How many points of the letters macOS draws, and in which rows from above they are
static long letters(int *first, int *last)
{
    const size_t w = (size_t)screen.bounds.size.width, h = (size_t)screen.bounds.size.height;
    unsigned char *const p = calloc(w * h, 4);
    CGColorSpaceRef const space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef const c = CGBitmapContextCreate(p, w, h, 8, w * 4, space, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    [screen renderInContext:c];
    long n = 0;
    *first = -1; *last = -1;
    for (size_t y = 0; y < h; y++) for (size_t x = 0; x < w; x++) if (p[(y * w + x) * 4] > 160) { n++; if (*first < 0) *first = (int)y; *last = (int)y; }
    CGContextRelease(c); CGColorSpaceRelease(space); free(p);
    return n;
}
static void wait_s(double s) { [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:s]]; }
int main(void)
{
    @autoreleasepool {
        if (getenv("WINMAC_SLOW_NOTE")) {            // turned off
            picture(1512, 982, 0);
            hf_fehler_zuletzt = clock_is;
            IS(ov_slow(), 0); wait_s(.05); IS(layer.sublayers.count, 0);
            printf("ok: WINMAC_SLOW_NOTE=0, nobody says it\n");
            return 0;
        }
        NSString *const words = @"The graphics chip had an error, and macOS has kept it slow since then.\nSave, quit the game and start it again.";
        static const struct { double w, h, camera; } windows[] = { { 1512, 982, 32 }, { 1728, 1117, 32 }, { 1470, 956, 32 }, { 1280, 720, 0 }, { 3440, 1440, 0 }, { 3024, 1964, 0 }, { 640, 400, 0 } };
        for (size_t i = 0; i < sizeof windows / sizeof *windows; i++) for (int flipped = 0; flipped < 2; flipped++) {
            const double w = windows[i].w, h = windows[i].h;
            picture(w, h, flipped);
            camera = windows[i].camera;
            ov_show_main(words, 60);
            IS(layer.sublayers.count, 1);
            CALayer *const box = layer.sublayers[0];
            CATextLayer *const line = (CATextLayer *)box.sublayers[0];
            HOLDS([[line.string string] isEqualToString:words]);
            const CGRect at = [layer convertRect:box.frame toLayer:screen];
            const double top = h - CGRectGetMaxY(at), left = CGRectGetMinX(at), right = w - CGRectGetMaxX(at);
            HOLDS(top > camera && top < camera + h / 20 && fabs(left - right) <= 1.5 && left > w / 20 && at.size.height < h / 3);
            int first, last, first2, last2;
            const long n = letters(&first, &last);
            HOLDS(n > 300 && first > top && last < top + at.size.height);
            // All the words are there: with much more room macOS draws as many, in the same rows. (The letters lie a part of a point elsewhere then, so their edges differ a little.)
            CGRect more = line.frame;
            box.masksToBounds = NO;
            more.size.height += 200;
            if (!layer.contentsAreFlipped) more.origin.y -= 200;
            line.frame = more;
            HOLDS(labs(letters(&first2, &last2) - n) <= n / 12 && abs(last2 - last) <= 1 && abs(first2 - first) <= 1);
        }
        camera = 0;
        // They go by themselves, and newer ones stay for their own time
        picture(1512, 982, 1);
        ov_show_main(@"one", .15); ov_show_main(@"two", .5);
        IS(layer.sublayers.count, 1);
        wait_s(.3); IS(layer.sublayers.count, 1); HOLDS([[((CATextLayer *)layer.sublayers[0].sublayers[0]).string string] isEqualToString:@"two"]);
        wait_s(.4); IS(layer.sublayers.count, 0); HOLDS(!ov_box);
        picture(150, 100, 0); ov_show_main(words, 1); IS(layer.sublayers.count, 0);                  // no room
        layer = nil; ov_show_main(words, 1);                                                          // no window yet
        // Only what gets slow within a minute after an error
        picture(1512, 982, 0);
        IS(ov_slow(), 0); wait_s(.05); IS(layer.sublayers.count, 0);
        hf_fehler_zuletzt = clock_is - 61000000000ull; IS(ov_slow(), 0);
        hf_fehler_zuletzt = clock_is - 59000000000ull; IS(ov_slow(), 1); IS(layer.sublayers.count, 0);      // it does not wait for the window
        wait_s(.05); IS(layer.sublayers.count, 1);
        HOLDS([[((CATextLayer *)layer.sublayers[0].sublayers[0]).string string] isEqualToString:words]);
        printf("ok: the words over the picture come after an error alone, lie below the camera, can be read whole in %zu windows, and go\n", sizeof windows / sizeof *windows);
    }
    return 0;
}
OBJC
} > "$tmp/check.m"
xcrun clang -fobjc-arc -Wall -Wextra -Werror -Wno-unused-function -mmacosx-version-min=15.0 -framework Cocoa -framework QuartzCore "$tmp/check.m" -o "$tmp/check"
unset WINMAC_SLOW_NOTE
"$tmp/check"
WINMAC_SLOW_NOTE=0 "$tmp/check"
