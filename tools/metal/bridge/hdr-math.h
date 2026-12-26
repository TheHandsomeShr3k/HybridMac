// The arithmetic of HDR output (`WINMAC_HDR`, hdr.h), without a graphics chip: tools/macos/tests/hdr-math.sh checks it against the
// norms it is from. A picture of the title holds PQ codes of BT.2020 light. The window gets linear light, in which 1.0 is the Mac's own
// white and everything above it is what macOS calls headroom. All of the way from the one to the other is in one table with a row for
// every 10-bit code, so the shader does nothing but look things up, and the picture is fitted to the screen in this one place only.
#include <math.h>
#include <string.h>

enum { HDR_CODES = 1024 };
struct hdr_row { float light, now, sdr, none; };       // the light of a code; what it is dimmed by for the screen, and for an SDR picture

// SMPTE ST 2084 (PQ): the light in nits that a code from 0 to 1 stands for, and back.
static double hdr_nits(double code)
{
    const double p = pow(fmin(fmax(code, 0.0), 1.0), 1.0 / (2523.0 / 32.0));
    return 10000.0 * pow(fmax(p - 3424.0 / 4096.0, 0.0) / (2413.0 / 128.0 - 2392.0 / 128.0 * p), 1.0 / (2610.0 / 16384.0));
}
static double hdr_code(double nits)
{
    const double y = pow(fmin(fmax(nits, 0.0), 10000.0) / 10000.0, 2610.0 / 16384.0);
    return pow((3424.0 / 4096.0 + 2413.0 / 128.0 * y) / (1.0 + 2392.0 / 128.0 * y), 2523.0 / 32.0);
}

// ITU-R BT.2390, the reference EETF: a picture made for `peak` nits on a screen that shows `top`. Dark and middle tones stay, the
// highlights bend. A screen that shows as much as the picture was made for changes nothing, up to its own limit.
static double hdr_fitted(double nits, double peak, double top)
{
    if (top >= peak) return fmin(nits, top);
    const double whole = hdr_code(peak), most = hdr_code(top) / whole, knee = 1.5 * most - 0.5;
    const double e = fmin(hdr_code(nits) / whole, 1.0);
    if (e < knee) return nits;
    const double t = (e - knee) / (1.0 - knee), t2 = t * t, t3 = t2 * t;
    return hdr_nits(((2 * t3 - 3 * t2 + 1) * knee + (t3 - 2 * t2 + t) * (1 - knee) + (3 * t2 - 2 * t3) * most) * whole);
}

// What the title hears as the brightest the screen can show: macOS's white at `white` nits times the room the screen may give above it.
// Never more than 1000, which is what the public documentation of XDisplayTryEnableHdrMode names as the usual answer.
static double hdr_peak_for(double white, double possible) { return fmin(1000.0, floor(white * possible)); }

// The table for a title that heard `peak`, on a screen that now has `room` times white (1: none).
static void hdr_fill(struct hdr_row *rows, double white, double peak, double room)
{
    for (int i = 0; i < HDR_CODES; i++) {
        const double nits = hdr_nits(i / (double)(HDR_CODES - 1)), some = fmax(nits, 1e-9);
        rows[i] = (struct hdr_row){ (float)(nits / white), (float)(hdr_fitted(some, peak, white * fmax(room, 1.0)) / some),
                                    (float)(hdr_fitted(some, peak, white) / some), 0.0f };
    }
}

// The room the picture is fitted to follows the screen's within about a quarter of a second, so a change of brightness is no jump.
static double hdr_follow(double have, double want, double seconds)
{
    if (!(have >= 1.0)) return want;
    const double next = have + (want - have) * (1.0 - exp(-fmin(fmax(seconds, 0.0), 0.1) / 0.1));
    return fabs(next / want - 1.0) < 0.002 ? want : next;
}

// `WINMAC_HDR_SCREEN=<now>:<possible>`: a screen for tests, in multiples of white. 0 without one or for a text that is none.
static int hdr_screen_named(const char *text, double *now, double *possible)
{
    double a = 0.0, b = 0.0;
    char more;
    if (!text || sscanf(text, "%lf:%lf%c", &a, &b, &more) != 2 || !(a >= 1.0) || !(b >= a) || b > 100.0) return 0;
    *now = a;
    *possible = b;
    return 1;
}
// `WINMAC_HDR_WHITE=<nits>`: how many nits of the title are the Mac's white. 203 is the reference white of ITU-R BT.2408.
static double hdr_white_named(const char *text)
{
    const double v = text ? atof(text) : 0.0;
    return v >= 80.0 && v <= 500.0 ? v : 203.0;
}
