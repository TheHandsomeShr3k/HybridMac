#!/bin/sh
# Check the Metal bridge's presentation rectangle without launching a game.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-viewport.XXXXXX")"
trap 'rm -f "$tmp/check.m" "$tmp/check" "$tmp/said" "$tmp/want"; rmdir "$tmp"' EXIT

{
    printf '%s\n' '#import <Metal/Metal.h>' '#import <QuartzCore/QuartzCore.h>' '#include <assert.h>' '#include <math.h>' '#include <stdatomic.h>' \
        'typedef uint64_t u64;' 'static CAMetalLayer *layer;' 'static int fits;' 'static CGSize fit_layer(void) { fits++; return CGSizeZero; }'
    # The Objective-C source is embedded in the bridge's build script.
    sed -n '/^static _Atomic int picture_world;$/p; /^static _Atomic uint32_t picture_has;$/,/^}/p; /^static int picture_covers(/,/^}/p
        /^static int m4_present_direct_16_9_on(void)$/,/^}/p; /^static BOOL picture_fit_enabled(void)$/,/^}/p
        /^static int picture_low(/,/^}/p; /^static MTLViewport picture_viewport(/,/^}/p; /^static const struct { const char \*name; int across, down; } shape_forms/,/^}/p
        /^static uint32_t picture_form_of(/,/^}/p; /^enum { SHOWS_WORLD = /p; /^static void picture_follow(/,/^}/p' "$root/tools/macos/metal-bridge.sh"
    sed -n '/^static int cloud_shape(/,/^}/p' "$root/tools/metal/bridge/cloud-motion.h"
    # What fit_layer_main() does to the size of a window's picture, without the window.
    printf '%s\n' 'static double beside;' 'static double beside_camera_main(void) { return beside; }' 'static CGSize drawable(CGSize pixels)' '{' '    const int forced_w = 0;' '    const double scale = 2;'
    sed -n '/^    if (forced_w == 0 && m4_present_direct_16_9_on()/,/^    }$/p' "$root/tools/macos/metal-bridge.sh"
    printf '%s\n' '    return pixels;' '}'
    cat <<'OBJC'
// What winmac.exe says the picture shows (present_args.refit).
static u64 shows;
static void follow(id<MTLTexture> plane, id<MTLTexture> interface) { picture_follow(plane, interface, shows); }

static void check(NSUInteger width, NSUInteger height, BOOL fit, MTLViewport expected)
{
    MTLViewport actual = picture_viewport(width, height, fit);
    assert(actual.originX == expected.originX);
    assert(actual.originY == expected.originY);
    assert(actual.width == expected.width);
    assert(actual.height == expected.height);
}

// The two as they were before there was another shape than 16:9.
static MTLViewport viewport_before(NSUInteger width, NSUInteger height, BOOL fit, int direct)
{
    if (fit && direct && llabs((long long)width * 9LL - (long long)height * 16LL) < 32LL)
        return (MTLViewport){ 0, 0, (double)width, (double)height, 0, 1 };
    double w = width, h = height;
    if (fit && width * 9 > height * 16) w = fmax(1, floor(h * 16 / 9));
    if (fit && width * 9 < height * 16) h = fmax(1, floor(w * 9 / 16));
    return (MTLViewport){ floor((width - w) / 2), floor((height - h) / 2), w, h, 0, 1 };
}
static CGSize drawable_before(CGSize pixels)
{
    double orig_w = floor(pixels.width + 0.5), orig_h = floor(pixels.height + 0.5);
    if (pixels.width * 9.0 > pixels.height * 16.0 + 0.5) {
        pixels.width = fmax(1.0, floor(pixels.height * 16.0 / 9.0));
        if ((((long long)orig_w - (long long)pixels.width) & 1LL) && pixels.width >= 2.0) pixels.width -= 1.0;
    } else if (pixels.width * 9.0 + 0.5 < pixels.height * 16.0) {
        pixels.height = fmax(1.0, floor(pixels.width * 9.0 / 16.0));
        if ((((long long)orig_h - (long long)pixels.height) & 1LL) && pixels.height >= 2.0) pixels.height -= 1.0;
    }
    return pixels;
}
static void all_as_before(void)
{
    const int direct = m4_present_direct_16_9_on();
    for (NSUInteger w = 1; w < 5200; w += w < 40 ? 1 : 37)
        for (NSUInteger h = 1; h < 3000; h += h < 40 ? 1 : 29) {
            for (int fit = 0; fit < 2; fit++) {
                const MTLViewport now = picture_viewport(w, h, fit), before = viewport_before(w, h, fit, direct);
                assert(memcmp(&now, &before, sizeof now) == 0);
            }
            const CGSize size = { w + (w % 3) * 0.5, h + (h % 5) * 0.25 }, now = drawable(size), before = direct ? drawable_before(size) : size;
            assert(memcmp(&now, &before, sizeof now) == 0);
        }
}
static void check_drawable(double w, double h, double want_w, double want_h)
{
    const CGSize is = drawable((CGSize){ w, h });
    assert(is.width == want_w && is.height == want_h);
}

// Where the picture of a window of w x h pixels goes, with so many points of the window beside a camera: 1 to the lower edge, 0 to the middle.
static int goes_low(double w, double h, double points)
{
    layer = [CAMetalLayer layer];
    beside = points;
    drawable((CGSize){ w, h });
    NSString *const upright = layer.contentsGravity;
    CALayer *const above = [CALayer layer];
    above.geometryFlipped = YES;
    [above addSublayer:layer];
    drawable((CGSize){ w, h });
    NSString *const flipped = layer.contentsGravity;
    layer = nil;
    beside = 0;
    const int low = [upright isEqualToString:kCAGravityBottom];
    assert(low ? [flipped isEqualToString:kCAGravityTop] : [upright isEqualToString:kCAGravityResizeAspect] && [flipped isEqualToString:kCAGravityResizeAspect]);
    return low;
}

// A picture that only has a size: no Metal device is needed for it.
@interface Sized : NSObject
@property NSUInteger width, height;
@end
@implementation Sized
@end
static id<MTLTexture> sized(NSUInteger w, NSUInteger h)
{
    Sized *s = [Sized new];
    s.width = w;
    s.height = h;
    return (id<MTLTexture>)s;
}

// What the title puts out in another shape, and what it renders at behind that (crates/winmac-loader/src/shape.rs).
static const NSUInteger outputs[9][2] = { { 1920, 1200 }, { 2560, 1600 }, { 3456, 2160 }, { 2560, 1080 }, { 3440, 1440 }, { 3840, 1600 }, { 1920, 1248 }, { 2560, 1664 }, { 3200, 2080 } };
static const uint64_t renders[21][2] = { { 960, 600 }, { 992, 620 }, { 1120, 700 }, { 1280, 800 }, { 1472, 920 }, { 1664, 1040 }, { 1920, 1200 },
                                         { 1296, 544 }, { 1344, 560 }, { 1488, 624 }, { 1712, 720 }, { 1984, 828 }, { 2240, 936 }, { 2560, 1080 },
                                         { 960, 624 }, { 992, 644 }, { 1120, 728 }, { 1280, 828 }, { 1472, 956 }, { 1664, 1080 }, { 1920, 1248 } };
// The clouds of a picture have their own motion if they are of its shape (cloud-motion.h): half as wide or less, in whole tiles of eight.
static void clouds_fit(void)
{
    for (int i = 0; i < 21; i++) {
        const uint64_t w = renders[i][0], h = renders[i][1];
        for (uint64_t tiles = 16; tiles <= 64; tiles *= 2) assert(cloud_shape((w + tiles - 1) / tiles * 8, (h + tiles - 1) / tiles * 8, w, h));
        assert(!cloud_shape(w / 2, w / 2 * 9 / 16, w, h));
    }
}

int main(int argc, char **argv)
{
    // "direct": with a window's picture in the size it is shown in, as the app has it. Else the shape of the picture that is asked for.
    const char *shape = "";
    for (int i = 1; i < argc; i++) {
        const int is = strcmp(argv[i], "direct") == 0;
        if (!is) shape = argv[i];
        setenv(is ? "WINMAC_M4_PRESENT_DIRECT_16_9" : "WINMAC_PICTURE_ASPECT", is ? "1" : argv[i], 1);
    }
    const int asked = shape_asked(), direct = m4_present_direct_16_9_on();
    assert(asked == (strcmp(shape, "16x10") == 0 ? 1 : strcmp(shape, "21x9") == 0 ? 2 : strcmp(shape, "20x13") == 0 ? 3 : 0));
    all_as_before();
    if (!asked) {                                       // no picture brings another shape without the switch, whether of the world or not
        atomic_store(&picture_world, 1);
        for (int i = 0; i < 9; i++) { follow(sized(outputs[i][0], outputs[i][1]), sized(3840, 2400)); assert(picture_has == 0); }
        assert(fits == 0);
        all_as_before();
        clouds_fit();
    }
    if (asked) {
        // The logo and the loading pictures come first. The title stretches them over a picture of any shape, so in 16:9 they are right: with bars, and the
        // window's own size as without the switch.
        // Not in the shape of a MacBook's whole screen: there they take all of it.
        for (int i = 0; i < 9; i++) {
            const int all = asked == 3 && i >= 6;
            follow(sized(outputs[i][0], outputs[i][1]), sized(3840, 2400));
            assert((picture_has != 0) == all && fits == all);
        }
        if (asked == 3) { follow(sized(1920, 1080), sized(3840, 2400)); assert(picture_has == 0 && fits == 2); fits = 0; }
        all_as_before();
        check(1920, 1200, YES, (MTLViewport){0, 60, 1920, 1080, 0, 1});
        check(3440, 1440, YES, (MTLViewport){440, 0, 2560, 1440, 0, 1});
        atomic_store(&picture_world, 1);
        // The switch alone changes nothing: no picture, and one of the title's own shape.
        follow(nil, nil);
        follow(sized(3840, 2160), nil);
        all_as_before();
        assert(picture_has == 0 && fits == 0);
    }
    if (asked == 1) {
        id<MTLTexture> const plane = sized(1920, 1200), interface = sized(3840, 2400);
        for (int i = 0; i < 3; i++) follow(plane, interface);
        assert(picture_form().across == 8 && picture_form().down == 5 && fits == 1);
        check(1920, 1200, YES, (MTLViewport){0, 0, 1920, 1200, 0, 1});
        check(3840, 2400, YES, (MTLViewport){0, 0, 3840, 2400, 0, 1});
        check(3024, 1898, YES, (MTLViewport){0, 4, 3024, 1890, 0, 1});     // the screen of a MacBook Pro below its camera
        check(1920, 1080, YES, (MTLViewport){96, 0, 1728, 1080, 0, 1});
        check(3440, 1440, YES, (MTLViewport){568, 0, 2304, 1440, 0, 1});
        check(3024, 1898, NO, (MTLViewport){0, 0, 3024, 1898, 0, 1});
        if (direct) {
            check_drawable(3024, 1898, 3024, 1890);
            check_drawable(3024, 1890, 3024, 1890);
            check_drawable(3840, 2160, 3456, 2160);
            // The camera of a MacBook never stands in it: MacBook Pro 14 and 16, MacBook Air 13 and 15, as they come and with "More Space".
            assert(goes_low(3024, 1964, 32) && goes_low(3456, 2234, 32) && goes_low(2940, 1912, 32) && goes_low(3420, 2224, 32) && goes_low(3600, 2338, 38));
            assert(!goes_low(3024, 1964, 0) && !goes_low(3024, 1898, 0) && !goes_low(3840, 2160, 0));      // no camera, or the window is below it; a screen of 16:9
            assert(!goes_low(3024, 1930, 32));                                                              // no room for all of it below the camera: the middle hides the least
        }
        // The other two sizes are the same shape, so nothing is fitted anew.
        follow(sized(2560, 1600), interface);
        follow(sized(3456, 2160), interface);
        assert(picture_form().across == 8 && picture_form().down == 5 && fits == 1);
        // A picture of the shape that was not asked for is shown as without the switch, and so is one of 16:9 again.
        follow(sized(3440, 1440), interface);
        assert(picture_has == 0 && fits == 2);
        follow(sized(1920, 1080), interface);
        assert(picture_has == 0 && fits == 2);
        all_as_before();
    }
    if (asked == 2) {
        // Each of the three is shown in its own form: they are 64:27, 43:18 and 12:5.
        follow(sized(3440, 1440), sized(5160, 2160));
        assert(picture_form().across == 43 && picture_form().down == 18 && fits == 1);
        check(3440, 1440, YES, (MTLViewport){0, 0, 3440, 1440, 0, 1});
        check(3024, 1898, YES, (MTLViewport){0, 316, 3024, 1265, 0, 1});   // on a MacBook with bars above and below
        check(3840, 2160, YES, (MTLViewport){0, 276, 3840, 1607, 0, 1});
        check(5120, 1440, YES, (MTLViewport){840, 0, 3440, 1440, 0, 1});   // and beside it on a screen of 32:9
        if (direct) {
            assert(!goes_low(3024, 1964, 32));
            check_drawable(3440, 1440, 3440, 1440);
            check_drawable(3024, 1898, 3024, 1264);
            check_drawable(5120, 1440, 3440, 1440);
        }
        follow(sized(2560, 1080), sized(5120, 2160));
        assert(picture_form().across == 64 && picture_form().down == 27 && fits == 2);
        check(2560, 1080, YES, (MTLViewport){0, 0, 2560, 1080, 0, 1});
        check(5120, 2160, YES, (MTLViewport){0, 0, 5120, 2160, 0, 1});
        check(3440, 1440, YES, (MTLViewport){13, 0, 3413, 1440, 0, 1});
        follow(sized(3840, 1600), sized(5184, 2160));
        assert(picture_form().across == 12 && picture_form().down == 5 && fits == 3);
        check(3840, 1600, YES, (MTLViewport){0, 0, 3840, 1600, 0, 1});
        check(5120, 2160, YES, (MTLViewport){0, 13, 5120, 2133, 0, 1});
        follow(sized(1920, 1200), sized(3840, 2400));
        assert(picture_has == 0 && fits == 4);
        all_as_before();
    }
    if (asked == 3) {
        // The whole screen of a MacBook, beside its camera too, without a bar of a few pixels: MacBook Pro 14 and 16, MacBook Air 13 and 15.
        static const NSUInteger screens[][2] = { { 3024, 1964 }, { 3456, 2234 }, { 2560, 1664 }, { 2940, 1912 }, { 2880, 1864 }, { 3420, 2224 }, { 3600, 2338 } };
        follow(sized(1920, 1248), sized(3840, 2496));
        assert(picture_form().across == 20 && picture_form().down == 13 && fits == 1);
        for (int i = 0; i < 7; i++) {
            const double w = screens[i][0], h = screens[i][1];
            check(screens[i][0], screens[i][1], YES, (MTLViewport){0, 0, w, h, 0, 1});
            if (direct) check_drawable(w, h, w, h);
            if (direct) assert(!goes_low(w, h, 32));
        }
        check(3024, 1890, YES, (MTLViewport){58, 0, 2907, 1890, 0, 1});     // a window below the camera has another shape, and bars again
        check(3840, 2160, YES, (MTLViewport){258, 0, 3323, 2160, 0, 1});
        follow(sized(2560, 1664), sized(3840, 2496));
        follow(sized(3200, 2080), sized(3840, 2496));
        assert(picture_form().across == 20 && picture_form().down == 13 && fits == 1);
        follow(sized(1920, 1200), sized(3840, 2400));
        assert(picture_has == 0 && fits == 2);
        all_as_before();
    }
    if (asked == 3) {
        // The start, the world, loading, and the world again: always all of the screen.
        id<MTLTexture> const plane = sized(1920, 1248), interface = sized(3840, 2400);
        atomic_store(&picture_world, 0);
        fits = 0;
        for (int i = 0; i < 4; i++) {
            shows = i == 2 ? SHOWS_LOADING : 0;
            if (i == 1) atomic_store(&picture_world, 1);
            for (int k = 0; k < 2; k++) follow(plane, interface);
            assert(picture_has == (20 << 16 | 13) && fits == 1);
            const MTLViewport v = picture_viewport(3024, 1964, YES);
            assert(v.originX == 0 && v.originY == 0 && v.width == 3024 && v.height == 1964);
        }
        shows = 0;
    } else if (asked) {
        // As in the title: the picture keeps its size when the world comes, and that alone gives it its shape.
        const NSUInteger *const of = outputs[3 * asked - 3];
        id<MTLTexture> const plane = sized(of[0], of[1]), interface = sized(3840, 2400);
        atomic_store(&picture_world, 0);
        follow(plane, interface);
        const int before = fits;
        assert(picture_has == 0);
        atomic_store(&picture_world, 1);
        for (int i = 0; i < 2; i++) follow(plane, interface);
        assert(picture_has && picture_has == picture_form_of(of[0], of[1]) && fits == before + 1);
        // And should nothing ever be scaled up, as much drawn as only the world has does the same, once and for good.
        atomic_store(&picture_world, 0);
        follow(plane, interface);
        shows = 1 | 3 << 8;                             // the other parts of that word say nothing of it
        follow(plane, interface);
        assert(picture_has == 0 && fits == before + 2);
        shows |= SHOWS_WORLD;
        follow(plane, interface);
        assert(picture_has == picture_form_of(of[0], of[1]) && fits == before + 3);
        shows = 0;
        for (int i = 0; i < 2; i++) follow(plane, interface);
        assert(picture_has == picture_form_of(of[0], of[1]) && fits == before + 3);
        // While the title loads later its pictures are those of the start again, and what comes after them has its shape at once.
        shows = SHOWS_LOADING | 1 | 3 << 8;
        for (int i = 0; i < 2; i++) follow(plane, interface);
        assert(picture_has == 0 && fits == before + 4);
        all_as_before();
        shows = 0;
        for (int i = 0; i < 2; i++) follow(plane, interface);
        assert(picture_has == picture_form_of(of[0], of[1]) && fits == before + 5);
        // Loading at the start is not the world, whatever is said of it, and is told like before.
        atomic_store(&picture_world, 0);
        shows = SHOWS_LOADING;
        follow(plane, interface);
        assert(picture_has == 0 && fits == before + 6 && !atomic_load(&picture_world));
        atomic_store(&picture_world, 1);
        follow(plane, interface);
        assert(picture_has == 0 && fits == before + 6);
        shows = 0;
    }
    // Wherever a picture of any shape is shown, it is whole, in its own proportions to a line, in the middle, and touches two edges.
    for (int i = 0; i < 9; i++) {
        const uint32_t has = picture_form_of(outputs[i][0], outputs[i][1]);
        assert((has != 0) == (asked && i / 3 == asked - 1));
        if (!has) continue;
        picture_has = has;
        for (NSUInteger w = 640; w < 6100; w += 83) for (NSUInteger h = 400; h < 3500; h += 71) {
            const MTLViewport v = picture_viewport(w, h, YES);
            assert(v.originX >= 0 && v.originY >= 0 && v.originX + v.width <= w && v.originY + v.height <= h);
            assert((v.width == w || v.height == h) && fabs(w - v.width - 2 * v.originX) <= 1 && fabs(h - v.height - 2 * v.originY) <= 1);
            const int whole = v.width == w && v.height == h && direct;      // less than two lines off is not worth a bar there
            if (v.width == w && v.height == h && picture_covers(w, h)) continue;
            assert(fabs(v.width * outputs[i][1] / outputs[i][0] - v.height) <= (whole ? 2 : 1.0));
        }
    }
    if (direct && !asked) assert(!goes_low(3024, 1964, 32) && !goes_low(2940, 1912, 32) && !goes_low(3024, 1964, 0));      // 16:9 has more black above it than the camera takes
    assert(!picture_low(1964, 1890, 0) && picture_low(1964, 1890, 64) && picture_low(1964, 1900, 64) && !picture_low(1964, 1901, 64) && picture_low(1964, 1837, 64) && !picture_low(1964, 1836, 64));
    if (direct || asked) return 0;
    const char *key = "WINMAC_METAL_ASPECT_16_9";
    unsetenv(key);
    check(3024, 1898, picture_fit_enabled(), (MTLViewport){0, 98, 3024, 1701, 0, 1});
    setenv(key, "0", 1);
    check(3024, 1898, picture_fit_enabled(), (MTLViewport){0, 0, 3024, 1898, 0, 1});
    setenv(key, "1", 1);
    check(3024, 1898, picture_fit_enabled(), (MTLViewport){0, 98, 3024, 1701, 0, 1});
    check(2560, 1600, YES, (MTLViewport){0, 80, 2560, 1440, 0, 1});
    check(2560, 1080, YES, (MTLViewport){320, 0, 1920, 1080, 0, 1});
    check(1920, 1080, YES, (MTLViewport){0, 0, 1920, 1080, 0, 1});
    check(1512, 983, YES, (MTLViewport){0, 66, 1512, 850, 0, 1});
    check(2560, 1600, NO,  (MTLViewport){0, 0, 2560, 1600, 0, 1});
    check(1, 1, YES, (MTLViewport){0, 0, 1, 1, 0, 1});
}
OBJC
} > "$tmp/check.m"

/usr/bin/clang -fobjc-arc -Wall -Wextra -Werror -framework Foundation -framework QuartzCore -framework CoreGraphics "$tmp/check.m" -o "$tmp/check"
for how in "" direct 16x9 16:10 1; do
    # shellcheck disable=SC2086
    "$tmp/check" $how 2> "$tmp/said" || { cat "$tmp/said" >&2; exit 1; }
    ! grep -v 'shown in 16:9$' "$tmp/said"
done
said() { printf 'winmac_metal: picture shape: picture %s, interface %s, shown in %s\n' "$@"; }
for shape in 16x10 21x9 20x13; do
    for how in "" direct; do
        # shellcheck disable=SC2086
        "$tmp/check" $how "$shape" 2> "$tmp/said" || { cat "$tmp/said" >&2; exit 1; }
        for first in 1920x1200 2560x1600 3456x2160 2560x1080 3440x1440 3840x1600; do said $first 3840x2400 '16:9 until the world comes'; done > "$tmp/want"
        case $shape in 20x13) is=20:13 ;; *) is=16:9 ;; esac
        for first in 1920x1248 2560x1664 3200x2080; do said $first 3840x2400 "$is until the world comes"; done >> "$tmp/want"
        [ $shape != 20x13 ] || said 1920x1080 3840x2400 '16:9 until the world comes' >> "$tmp/want"
        said 3840x2160 0x0 16:9 >> "$tmp/want"
        case $shape in
            16x10) said 1920x1200 3840x2400 8:5 2560x1600 3840x2400 8:5 3456x2160 3840x2400 8:5 3440x1440 3840x2400 16:9 1920x1080 3840x2400 16:9 \
                1920x1200 3840x2400 '16:9 until the world comes' 1920x1200 3840x2400 8:5 \
                1920x1200 3840x2400 '16:9 until the world comes' 1920x1200 3840x2400 8:5 \
                1920x1200 3840x2400 '16:9 while the title loads' 1920x1200 3840x2400 8:5 1920x1200 3840x2400 '16:9 until the world comes' ;;
            21x9) said 3440x1440 5160x2160 43:18 2560x1080 5120x2160 64:27 3840x1600 5184x2160 12:5 1920x1200 3840x2400 16:9 \
                2560x1080 3840x2400 '16:9 until the world comes' 2560x1080 3840x2400 64:27 \
                2560x1080 3840x2400 '16:9 until the world comes' 2560x1080 3840x2400 64:27 \
                2560x1080 3840x2400 '16:9 while the title loads' 2560x1080 3840x2400 64:27 2560x1080 3840x2400 '16:9 until the world comes' ;;
            20x13) said 1920x1248 3840x2496 20:13 2560x1664 3840x2496 20:13 3200x2080 3840x2496 20:13 1920x1200 3840x2400 16:9 \
                1920x1248 3840x2400 '20:13 until the world comes' 1920x1248 3840x2400 20:13 \
                1920x1248 3840x2400 '20:13 while the title loads' 1920x1248 3840x2400 20:13 ;;
        esac >> "$tmp/want"
        cmp "$tmp/want" "$tmp/said"
    done
done
# Everything that scales a picture up says that the world has come, with either of Metal's queues: else it would stay in 16:9 for good.
told="$(awk '/^            case K_(TEMPORAL|SPATIAL)_UPSCALE: \{$/ { from = NR; next } from && NR < from + 13 && /^                atomic_store_explicit\(&picture_world, 1, memory_order_relaxed\);$/ { n++; from = 0 } END { print n + 0 }' "$root/tools/macos/metal-bridge.sh")"
[ "$told $(grep -c '^            case K_[A-Z]*_UPSCALE: {$' "$root/tools/macos/metal-bridge.sh")" = "4 4" ] || { echo "$told of the 4 places that scale a picture up tell of the world" >&2; exit 1; }
echo "Metal picture viewport tests passed"
