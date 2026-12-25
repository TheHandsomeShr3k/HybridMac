#!/bin/sh
# Check the Metal bridge's presentation rectangle without launching a game.
set -eu
root="$(cd "$(dirname "$0")/../../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/winmac-viewport.XXXXXX")"
trap 'rm -f "$tmp/check.m" "$tmp/check"; rmdir "$tmp"' EXIT

{
    printf '%s\n' '#import <Metal/Metal.h>' '#include <assert.h>' '#include <math.h>'
    # The Objective-C source is embedded in the bridge's build script.
    sed -n '/^static int m4_present_direct_16_9_on(void)$/,/^}/p; /^static BOOL picture_fit_enabled(void)$/,/^}/p
        /^static MTLViewport picture_viewport(/,/^}/p' "$root/tools/macos/metal-bridge.sh"
    cat <<'OBJC'
static void check(NSUInteger width, NSUInteger height, BOOL fit, MTLViewport expected)
{
    MTLViewport actual = picture_viewport(width, height, fit);
    assert(actual.originX == expected.originX);
    assert(actual.originY == expected.originY);
    assert(actual.width == expected.width);
    assert(actual.height == expected.height);
}

int main(void)
{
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

/usr/bin/clang -Wall -Wextra -Werror "$tmp/check.m" -o "$tmp/check"
"$tmp/check"
echo "Metal picture viewport tests passed"
