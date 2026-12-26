#!/bin/sh
# The arithmetic of HDR output (WINMAC_HDR, tools/metal/bridge/hdr-math.h) against the norms it is from: written out here once more, from
# their text, and against numbers they print. No graphics chip, no window.
set -eu
cd "$(dirname "$0")/../../.."
check=$(mktemp "${TMPDIR:-/tmp}/winmac-hdr.XXXXXX")
trap 'rm -f "$check"' EXIT
clang -std=c11 -Wall -Werror -x c -o "$check" - <<'C'
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include "tools/metal/bridge/hdr-math.h"

static int near(double a, double b, double part) { return fabs(a - b) <= part * fmax(fabs(b), 1e-12); }

// SMPTE ST 2084 with its constants as decimal numbers.
static double pq_light(double e)
{
    const double m1 = 0.1593017578125, m2 = 78.84375, c1 = 0.8359375, c2 = 18.8515625, c3 = 18.6875, x = pow(e, 1 / m2);
    return 10000 * pow(fmax(x - c1, 0) / (c2 - c3 * x), 1 / m1);
}
static double pq_code(double f)
{
    const double m1 = 0.1593017578125, m2 = 78.84375, c1 = 0.8359375, c2 = 18.8515625, c3 = 18.6875, y = pow(f / 10000, m1);
    return pow((c1 + c2 * y) / (1 + c3 * y), m2);
}
// ITU-R BT.2390, 5.4.1, with black at 0: E1 to E2 to E4.
static double eetf(double nits, double lw, double lmax)
{
    const double e1 = pq_code(fmin(nits, lw)) / pq_code(lw), max = pq_code(lmax) / pq_code(lw), ks = 1.5 * max - 0.5;
    if (e1 < ks) return nits;
    const double t = (e1 - ks) / (1 - ks);
    return pq_light(((2 * t * t * t - 3 * t * t + 1) * ks + (t * t * t - 2 * t * t + t) * (1 - ks) + (-2 * t * t * t + 3 * t * t) * max) * pq_code(lw));
}

int main(void)
{
    // PQ: the codes of ITU-R BT.2408 for 100, 203 and 1000 nits, and 10-bit codes of BT.2100's full range.
    assert(near(hdr_code(100), 0.508, 0.001) && near(hdr_code(203), 0.581, 0.001) && near(hdr_code(1000), 0.752, 0.001));
    assert(hdr_nits(0) == 0 && near(hdr_nits(1), 10000, 1e-12) && hdr_nits(-1) == 0 && hdr_nits(2) == hdr_nits(1));
    assert(lround(hdr_code(1000) * 1023) == 769 && lround(hdr_code(203) * 1023) == 594);
    for (int i = 1; i < 1024; i++) {
        const double e = i / 1023.0;
        assert(near(hdr_nits(e), pq_light(e), 1e-9) && near(hdr_code(hdr_nits(e)), e, 1e-9) && near(hdr_code(i * 9.7), pq_code(i * 9.7), 1e-9));
    }
    // The bend for the highlights: as the norm, never up, never down, and the brightest of the title is the brightest of the screen.
    for (double peak = 400; peak <= 1000; peak += 150) for (double top = 203; top < peak; top += 37) {
        double last = 0;
        for (double n = 0.01; n < 10000; n *= 1.01) {
            const double f = hdr_fitted(n, peak, top);
            assert(near(f, eetf(n, peak, top), 1e-9) && f >= last * (1 - 1e-12) && f <= n * (1 + 1e-9) && f <= top * (1 + 1e-9));
            last = f;
        }
        assert(near(hdr_fitted(peak, peak, top), top, 1e-9) && hdr_fitted(50, peak, top) == 50);
    }
    // A screen with room for all of it gets it unchanged, up to what it can show, and there is no jump between the two cases.
    assert(hdr_fitted(900, 1000, 3248) == 900 && hdr_fitted(2000, 1000, 3248) == 2000 && hdr_fitted(5000, 1000, 3248) == 3248);
    for (double n = 1; n < 10000; n *= 1.1) assert(near(hdr_fitted(n, 1000, 999.999), hdr_fitted(n, 1000, 1000), 1e-4));
    // What the title hears.
    assert(hdr_peak_for(203, 16) == 1000 && hdr_peak_for(203, 2) == 406 && hdr_peak_for(100, 4) == 400);
    // The table: a row for every 10-bit code, and between two of them a straight line is off by less than a hundredth of a stop.
    struct hdr_row t[HDR_CODES];
    for (int k = 0; k < 4; k++) {
        const double white = k == 3 ? 300 : 203, peak = k == 2 ? 406 : 1000, room = (double[]){ 1.2, 16, 1.5, 3 }[k];
        hdr_fill(t, white, peak, room);
        for (int i = 0; i < HDR_CODES; i++) {
            const double n = pq_light(i / 1023.0), some = fmax(n, 1e-9), top = white * room;
            assert(near(t[i].light, n / white, 1e-6));
            assert(near(t[i].now * some, top >= peak ? fmin(some, top) : eetf(some, peak, top), 1e-6));
            assert(near(t[i].sdr * some, eetf(some, peak, white), 1e-6) && t[i].light * t[i].sdr <= 1.00001 && t[i].light * t[i].now <= room * 1.00001);
            if (i > 100 && i < 1023) {
                const double m = pq_light((i + 0.5) / 1023);
                assert(near((t[i].light + t[i + 1].light) * 0.5 * white, m, 0.002));
            }
        }
    }
    assert(t[0].light == 0 && t[0].now == 1);
    // The room above white follows the screen: at once the first time, then without a jump, and it arrives.
    assert(hdr_follow(0, 3.5, 0) == 3.5 && hdr_follow(1.2, 1.2, 5) == 1.2);
    double room = 1.2, seconds = 0;
    while (room != 4.0) { const double next = hdr_follow(room, 4.0, 1 / 60.0); assert(next > room && next - room < 0.5); room = next; seconds += 1 / 60.0; assert(seconds < 1); }
    assert(hdr_follow(1.0, 9.0, 1000) < 7);
    // The two texts for tests.
    double now = 0, most = 0;
    assert(hdr_screen_named("1.2:16", &now, &most) && now == 1.2 && most == 16);
    assert(!hdr_screen_named(NULL, &now, &most) && !hdr_screen_named("", &now, &most) && !hdr_screen_named("2", &now, &most) && !hdr_screen_named("3:2", &now, &most)
           && !hdr_screen_named("1:2:3", &now, &most) && !hdr_screen_named("0:2", &now, &most) && !hdr_screen_named("nan:2", &now, &most));
    assert(hdr_white_named(NULL) == 203 && hdr_white_named("100") == 100 && hdr_white_named("x") == 203 && hdr_white_named("9000") == 203);
    // Why the interface is not blended in PQ codes: half of a white of 100 nits over black is 50 nits of light, a tenth of that in codes.
    assert(near(hdr_nits(hdr_code(100) * 0.5), 5, 0.15));
    return 0;
}
C
"$check"
echo 'hdr math: ok'
