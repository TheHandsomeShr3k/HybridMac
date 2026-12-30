// SPDX-License-Identifier: GPL-3.0-or-later
// HybridMac's F10 menu, drawn on the processor when it changes and only then. No window, no second input handler, no game resource and
// no font file: the letters, the arrows and the signs on the key caps come from the system's own font when it runs, every other shape
// is drawn here. Colours, rounded lettering, the dot and the coast follow HybridMac's window (tools/starter/app, Look.swift and Seaside.swift).
#pragma once
#import <AppKit/AppKit.h>
#import <CoreText/CoreText.h>

enum { HM_WIDTH = 790, HM_HEADER = 112, HM_ROW = 48, HM_ROWS = 14, HM_KEYS = 20, HM_TABS = 4, HM_ANSWERS = 3, HM_HANDS = 5 };
// The rows of the longest page. Every page leaves room for as many: the menu, and its letters, keep their size from page to page.
enum { HM_LONGEST = 10 };
// What the menu does: it shows a page, a value is being chosen, it asks something, or the game is closing.
enum { HM_LOOK, HM_CHOOSE, HM_ASK, HM_END };

static int hm_cut;      // lines that did not fit and end in dots, for the test


typedef struct {
    unsigned ground, card, border, ink, soft, selected, focus, tint, on, off, badge, bad;
} HMColours;

static const HMColours hm_night = {
    0x180C2E, 0x251640, 0x493369, 0xFFF1E6, 0xCDB9E8, 0x17465A, 0x5FE3D9, 0x5FE3D9, 0x22A19F, 0x9B88BC, 0x3B2560, 0xFF93A3,
};
static const HMColours hm_day = {
    0xFFF1E6, 0xFFFBF6, 0xEBD0D8, 0x2E1248, 0x694A7E, 0xC8F3EE, 0x066E6E, 0x0A6569, 0x087C7D, 0x937CA5, 0xF5DFEB, 0xB92947,
};

static void hm_fill(CGContextRef c, unsigned rgb)
{
    CGContextSetRGBFillColor(c, (rgb >> 16) / 255., ((rgb >> 8) & 255) / 255., (rgb & 255) / 255., 1);
}

static void hm_round(CGContextRef c, CGFloat x, CGFloat y, CGFloat w, CGFloat h, CGFloat r)
{
    CGPathRef path = CGPathCreateWithRoundedRect(CGRectMake(x, y, w, h), r, r, NULL);
    CGContextAddPath(c, path);
    CGPathRelease(path);
}

static void hm_box(CGContextRef c, CGFloat x, CGFloat y, CGFloat w, CGFloat h, CGFloat r, unsigned colour)
{
    hm_fill(c, colour);
    if (r <= 0) CGContextFillRect(c, CGRectMake(x, y, w, h));
    else {
        hm_round(c, x, y, w, h, r);
        CGContextFillPath(c);
    }
}

static void hm_disc(CGContextRef c, CGFloat x, CGFloat y, CGFloat r, unsigned colour)
{
    hm_fill(c, colour);
    CGContextFillEllipseInRect(c, CGRectMake(x - r, y - r, 2 * r, 2 * r));
}

static NSFont *hm_font(CGFloat size, NSFontWeight weight)
{
    NSFont *base = [NSFont systemFontOfSize:size weight:weight];
    NSFontDescriptor *rounded = [base.fontDescriptor fontDescriptorWithDesign:NSFontDescriptorSystemDesignRounded];
    return (rounded ? [NSFont fontWithDescriptor:rounded size:size] : nil) ?: base;
}

static NSAttributedString *hm_letters(NSString *text, NSFont *font)
{
    return [[NSAttributedString alloc] initWithString:text attributes:@{
        (__bridge id)kCTFontAttributeName:font, (__bridge id)kCTForegroundColorFromContextAttributeName:@YES
    }];
}

// Left, centred or right aligned at x. Cut at grapheme boundaries with a real ellipsis on overflow.
static CGFloat hm_line(CGContextRef c, NSString *text, CGFloat x, CGFloat y, CGFloat max, int align,
                       CGFloat size, NSFontWeight weight, unsigned colour)
{
    if (!text.length || max <= 0) return 0;
    NSFont *font = hm_font(size, weight);
    CTLineRef line = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)hm_letters(text, font));
    if (!line) return 0;
    CGFloat width = CTLineGetTypographicBounds(line, NULL, NULL, NULL);
    if (width > max) {
        if (c) hm_cut++;
        CTLineRef dots = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)hm_letters(@"…", font));
        CTLineRef shorter = CTLineCreateTruncatedLine(line, max, kCTLineTruncationEnd, dots);
        if (dots) CFRelease(dots);
        CFRelease(line);
        line = shorter;
        if (!line) return 0;
        width = CTLineGetTypographicBounds(line, NULL, NULL, NULL);
    }
    if (c) {
        hm_fill(c, colour);
        CGContextSetTextMatrix(c, CGAffineTransformMakeScale(1, -1));
        CGContextSetTextPosition(c, x - width * .5 * (1 + align), y + font.capHeight * .5);
        CTLineDraw(line, c);
    }
    CFRelease(line);
    return width;
}

// Up to three lines. What is left over then ends in dots.
static void hm_help(CGContextRef c, NSString *text, CGFloat x, CGFloat y, CGFloat width, unsigned colour)
{
    NSFont *font = hm_font(17, NSFontWeightMedium);
    CTTypesetterRef typesetter = CTTypesetterCreateWithAttributedString((__bridge CFAttributedStringRef)hm_letters(text, font));
    if (!typesetter) return;
    CFIndex at = 0;
    const CFIndex end = (CFIndex)text.length;
    for (int i = 0; i < 3 && at < end; i++) {
        CFIndex count = i < 2 ? CTTypesetterSuggestLineBreak(typesetter, at, width) : end - at;
        if (count <= 0) break;
        NSString *line = [text substringWithRange:NSMakeRange((NSUInteger)at, (NSUInteger)count)];
        hm_line(c, [line stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet], x, y + 22 * i, width, -1, 17,
                NSFontWeightMedium, colour);
        at += count;
    }
    CFRelease(typesetter);
}

// Two overlapping curved silhouettes and rows of light cut into the sea.
static void hm_wave(CGContextRef c, CGFloat x, CGFloat y, CGFloat rise, unsigned colour)
{
    hm_fill(c, colour);
    CGContextMoveToPoint(c, x, HM_HEADER);
    CGContextAddCurveToPoint(c, x + 58, HM_HEADER - 2, x + 76, y + 5, x + 147, y);
    CGContextAddCurveToPoint(c, x + 245, y - 10, HM_WIDTH - 116, y + 3 - rise, HM_WIDTH, y - rise);
    CGContextAddLineToPoint(c, HM_WIDTH, HM_HEADER + 1);
    CGContextAddLineToPoint(c, x, HM_HEADER + 1);
    CGContextFillPath(c);
}

static void hm_palm(CGContextRef c, CGFloat x, CGFloat y, CGFloat scale, unsigned colour)
{
    CGContextSaveGState(c);
    CGContextTranslateCTM(c, x, y);
    CGContextScaleCTM(c, scale, scale);
    hm_fill(c, colour);
    CGContextMoveToPoint(c, -2, 0);
    CGContextAddQuadCurveToPoint(c, 5, 36, -4, 74);
    CGContextAddLineToPoint(c, 5, 74);
    CGContextAddQuadCurveToPoint(c, 10, 41, 2, 0);
    CGContextFillPath(c);
    for (int i = 0; i < 7; ++i) {
        const double angles[] = { -1.32, -.78, -.33, .24, .69, 1.18, 1.73 };
        const double sizes[] = { .69, .94, 1, .74, .94, 1.16, .86 };
        CGContextSaveGState(c);
        CGContextRotateCTM(c, angles[i]);
        CGContextScaleCTM(c, sizes[i], sizes[i]);
        CGContextMoveToPoint(c, 0, 0);
        CGContextAddCurveToPoint(c, 6, -12, 24, -23, 38, -7);
        CGContextAddQuadCurveToPoint(c, 33, -10, 24, -9);
        CGContextAddLineToPoint(c, 25, -12);
        CGContextAddLineToPoint(c, 21, -8);
        CGContextAddLineToPoint(c, 15, -5);
        CGContextAddLineToPoint(c, 17, -10);
        CGContextAddLineToPoint(c, 12, -5);
        CGContextClosePath(c);
        CGContextFillPath(c);
        CGContextRestoreGState(c);
    }
    CGContextRestoreGState(c);
}

#define HM_SKY(day) ((day) ? 0xCCB5FF : 0x25104F)

static void hm_name(CGContextRef c, CGFloat x, CGFloat y, CGFloat size, BOOL day)
{
    CGFloat width = hm_line(c, @"HybridMac", x, y, 225, -1, size, NSFontWeightBlack, day ? 0x2E1248 : 0xFFF1E6);
    hm_disc(c, x + width + size * .16, y + size * .27, size * .127, day ? 0xE8347F : 0xFF5FA8);
}

static void hm_coast(CGContextRef c, BOOL day)
{
    CGContextSaveGState(c);
    CGContextClipToRect(c, CGRectMake(0, 0, HM_WIDTH, HM_HEADER));
    hm_box(c, 0, 0, HM_WIDTH, HM_HEADER, 0, HM_SKY(day));
    hm_wave(c, 183, 57, 48, day ? 0xFF9EC6 : 0x6B2A8C);
    hm_wave(c, 249, 69, 41, day ? 0xFFB7A1 : 0xBC2A74);
    hm_wave(c, 321, 78, 20, day ? 0xFFD091 : 0xFF7A4D);
    unsigned gold = day ? 0xFFF2C4 : 0xFFDA77;
    hm_disc(c, 614, 68, 51, day ? 0xFFD38A : 0xFF9449);
    hm_disc(c, 614, 68, 43, gold);
    hm_box(c, 565, 53, 105, 3, 1.5, day ? 0xFFD38A : 0xFF9449);
    hm_box(c, 562, 65, 110, 5, 2.5, day ? 0xFFD38A : 0xFF9449);
    hm_box(c, 559, 75, 120, 7, 3.5, day ? 0xFFD38A : 0xFF9449);
    unsigned far = day ? 0x80538D : 0x451F78, near = day ? 0x374372 : 0x1B0B33;
    const int towers[][3] = { {386,69,24}, {413,57,15}, {430,68,31}, {452,43,20}, {472,56,11},
        {487,33,18}, {508,63,26}, {532,58,12}, {545,71,16}, {680,64,21}, {711,49,21}, {738,69,42} };
    for (int i = 0; i < (int)(sizeof towers / sizeof towers[0]); ++i) {
        int x = towers[i][0], y = towers[i][1], w = towers[i][2];
        hm_box(c, x, y, w, 91 - y, 0, i % 2 ? near : far);
        if (y < 50) {
            hm_box(c, x + 4, y - 4, w - 8, 5, 0, far);
            hm_box(c, x + w / 2, y - 11, 1, 10, 0, near);
        }
        for (int j = 0; j < 5; j++) if (y + 6 + j * 7 < 84)
            hm_box(c, x + 3, y + 4 + j * 7, (i + j) % 3 ? 3 : w - 6, 2, 0, (i + j) % 4 ? 0xFFB867 : 0x3DEBDD);
    }
    hm_wave(c, 305, 83, 4, day ? 0x18BEBA : 0x12707F);
    hm_wave(c, 352, 96, 3, day ? 0x168D9B : 0x0B4A63);
    hm_box(c, 579, 84, 70, 3, 1.5, gold);
    hm_box(c, 599, 90, 43, 2, 1, 0xFFB24A);
    hm_box(c, 583, 96, 39, 2, 1, 0xFF9A62);
    hm_box(c, 458, 93, 44, 2, 1, 0x3DEBDD);
    hm_box(c, 526, 103, 26, 2, 1, 0x3DEBDD);
    hm_box(c, 649, 102, 14, 2, 1, 0x3DEBDD);
    hm_palm(c, 666, 56, .78, near);
    hm_palm(c, 712, 34, 1.19, day ? 0x0B576E : 0x10061F);
    hm_wave(c, 536, 110, 25, day ? 0x0B576E : 0x10061F);
    const int stars[][2] = { {271,21}, {307,43}, {347,22}, {445,18}, {543,28}, {763,24} };
    for (int i = 0; i < 6; ++i) {
        CGFloat r = i % 2 ? 1.5 : 2;
        hm_disc(c, stars[i][0], stars[i][1], r, 0xFFF1E6);
    }
    hm_name(c, 28, 33, 37, day);
    CGContextRestoreGState(c);
}

// The pages. Its right edge is at `right`, or its left one at -right.
static void hm_tabs(CGContextRef c, NSArray<NSString *> *names, NSInteger page, CGFloat right, CGFloat y)
{
    const CGFloat each = 100, w = each * names.count + 6, x0 = right > 0 ? right - w : -right;
    hm_box(c, x0, y - 20, w, 40, 20, 0x180C2E);
    for (NSUInteger i = 0; i < names.count; ++i) {
        CGFloat x = x0 + 3 + each * i;
        BOOL active = page == (NSInteger)i;
        if (active) hm_box(c, x, y - 17, each, 34, 17, 0xFFD36B);
        hm_line(c, names[i], x + each / 2, y, each - 10, 0, 17, NSFontWeightBold, active ? 0x2E1248 : 0xFFF1E6);
    }
}

static void hm_stroke(CGContextRef c, unsigned rgb, CGFloat width)
{
    CGContextSetRGBStrokeColor(c, (rgb >> 16) / 255., ((rgb >> 8) & 255) / 255., (rgb & 255) / 255., 1);
    CGContextSetLineWidth(c, width);
    CGContextSetLineJoin(c, kCGLineJoinRound);
    CGContextSetLineCap(c, kCGLineCapRound);
}

static void hm_segment(CGContextRef c, CGFloat x1, CGFloat y1, CGFloat x2, CGFloat y2)
{
    CGContextMoveToPoint(c, x1, y1);
    CGContextAddLineToPoint(c, x2, y2);
}

// Small line drawings of our own, one for each option by its key in settings.ini. An option without one gets three dots.
static void hm_symbol(CGContextRef c, NSString *key, CGFloat x, CGFloat y, unsigned colour)
{
    CGContextSaveGState(c);
    CGContextTranslateCTM(c, x, y);
    hm_stroke(c, colour, 2.1);
    if ([key isEqual:@"frame_generation"]) {
        hm_round(c, -6, -9, 16, 13, 3.5);
        CGContextStrokePath(c);
        CGContextMoveToPoint(c, -10, -5);
        CGContextAddLineToPoint(c, -10, 4);
        CGContextAddQuadCurveToPoint(c, -10, 9, -5, 9);
        CGContextAddLineToPoint(c, 5, 9);
        hm_segment(c, 2, -5, 2, 0);
        hm_segment(c, -.5, -2.5, 4.5, -2.5);
    } else if ([key isEqual:@"upscaler"]) {
        hm_segment(c, -9, -3, -9, -9);
        hm_segment(c, -9, -9, -3, -9);
        hm_segment(c, 9, 3, 9, 9);
        hm_segment(c, 9, 9, 3, 9);
        hm_segment(c, -9, 3, -9, 9);
        hm_segment(c, -9, 9, -3, 9);
        hm_segment(c, 9, -3, 9, -9);
        hm_segment(c, 9, -9, 3, -9);
        hm_segment(c, -3, 3, 3, -3);
    } else if ([key isEqual:@"anti_lag"]) {
        CGContextAddArc(c, 0, 1.5, 8, 0, 2 * M_PI, 0);
        CGContextStrokePath(c);
        hm_segment(c, 0, 1.5, 3.5, -2);
        hm_segment(c, -2.5, -10, 2.5, -10);
    } else if ([key isEqual:@"present_filter"]) {
        hm_round(c, -10, -8, 20, 16, 3);
        hm_segment(c, -10, -3, 10, -3);
    } else if ([key isEqual:@"frame_counter"]) {
        for (int i = 0; i < 4; ++i) {
            const CGFloat ys[] = { 0, -6, -2, -10 };
            hm_box(c, -10 + 5.7 * i, ys[i], 3.4, 9 - ys[i], 1.7, colour);
        }
    } else if ([key isEqual:@"hdr_look"]) {
        // From dark to light: a disc, half of it filled.
        CGContextAddArc(c, 0, 0, 9, 0, 2 * M_PI, 0);
        CGContextStrokePath(c);
        hm_fill(c, colour);
        CGContextAddArc(c, 0, 0, 5.4, -M_PI_2, M_PI_2, 0);
        CGContextFillPath(c);
    } else if ([key isEqual:@"heat_haze"]) {
        // Hot air that rises.
        for (int i = -1; i <= 1; ++i) {
            const CGFloat x = 7 * i, low = 9 - ABS(i), high = ABS(i) * 2 - 10;
            CGContextMoveToPoint(c, x, low);
            CGContextAddCurveToPoint(c, x - 6.5, low - (low - high) * .36, x + 6.5, high + (low - high) * .36, x, high);
        }
    } else if ([key isEqual:@"distance_blur"]) {
        // A hill that stands in mist.
        CGContextMoveToPoint(c, -10, 1.5);
        CGContextAddLineToPoint(c, -3, -8.5);
        CGContextAddLineToPoint(c, 1.5, -2);
        CGContextAddLineToPoint(c, 4, -5);
        CGContextAddLineToPoint(c, 9, 1.5);
        hm_segment(c, -10.5, 5.5, 4, 5.5);
        hm_segment(c, 8, 5.5, 10.5, 5.5);
        hm_segment(c, -5, 9.5, 10.5, 9.5);
    } else if ([key isEqual:@"depth_of_field"]) {
        // The blades of a lens.
        CGContextAddArc(c, 0, 0, 10, 0, 2 * M_PI, 0);
        CGContextStrokePath(c);
        CGContextSetLineWidth(c, 1.6);
        for (int i = 0; i < 6; ++i) {
            const CGFloat a = i * M_PI / 3;
            hm_segment(c, 4.4 * cos(a), 4.4 * sin(a), 9.6 * cos(a + M_PI / 2.6), 9.6 * sin(a + M_PI / 2.6));
        }
    } else if ([key isEqual:@"vignette"]) {
        // A picture with dark corners.
        CGContextAddRect(c, CGRectMake(-10.5, -8, 21, 16));
        CGContextStrokePath(c);
        hm_fill(c, colour);
        for (int i = 0; i < 4; ++i) {
            const CGFloat x = i % 2 ? 10.5 : -10.5, y = i / 2 ? 8 : -8;
            CGContextMoveToPoint(c, x, y);
            CGContextAddLineToPoint(c, x * .2, y);
            CGContextAddQuadCurveToPoint(c, x * .82, y * .82, x, y * .1);
            CGContextClosePath(c);
        }
        CGContextFillPath(c);
    } else if ([key isEqual:@"first_person"]) {
        CGContextMoveToPoint(c, -11, 0);
        CGContextAddCurveToPoint(c, -5, -9, 5, -9, 11, 0);
        CGContextAddCurveToPoint(c, 5, 9, -5, 9, -11, 0);
        CGContextStrokePath(c);
        hm_disc(c, 0, 0, 3.4, colour);
    } else if ([key isEqual:@"quit"]) {
        CGContextMoveToPoint(c, 0, -9);
        CGContextAddLineToPoint(c, -9, -9);
        CGContextAddLineToPoint(c, -9, 9);
        CGContextAddLineToPoint(c, 0, 9);
        hm_segment(c, -3, 0, 10, 0);
        hm_segment(c, 5, -5, 10, 0);
        hm_segment(c, 5, 5, 10, 0);
    } else if ([key isEqual:@"mouse_speed"]) {
        hm_round(c, -7.5, -10, 15, 20, 7.5);
        hm_segment(c, 0, -6, 0, -2);
    } else if ([key isEqual:@"mouse_updown"]) {
        hm_segment(c, 0, -9.5, 0, 9.5);
        for (int i = -1; i <= 1; i += 2) {
            hm_segment(c, 0, 10 * i, -4.5, 5.5 * i);
            hm_segment(c, 0, 10 * i, 4.5, 5.5 * i);
        }
    } else if ([key isEqual:@"mouse_aim"]) {
        CGContextAddArc(c, 0, 0, 7, 0, 2 * M_PI, 0);
        CGContextStrokePath(c);
        for (int i = -1; i <= 1; i += 2) {
            hm_segment(c, 4 * i, 0, 11 * i, 0);
            hm_segment(c, 0, 4 * i, 0, 11 * i);
        }
    } else if ([key isEqual:@"control_scheme"]) {
        hm_round(c, -11, -7, 22, 14, 3);
        hm_segment(c, -5, 3, 5, 3);
        for (int i = 0; i < 4; ++i) hm_segment(c, -7 + i * 4.5, -2, -6 + i * 4.5, -2);
    } else {
        for (int k = -1; k <= 1; ++k) hm_disc(c, 6 * k, 0, 1.8, colour);
    }
    CGContextStrokePath(c);
    CGContextRestoreGState(c);
}

static void hm_arrow(CGContextRef c, CGFloat x, CGFloat y, int dir, unsigned colour)
{
    hm_stroke(c, colour, 2.4);
    CGContextMoveToPoint(c, x - 3 * dir, y - 5);
    CGContextAddLineToPoint(c, x + 2 * dir, y);
    CGContextAddLineToPoint(c, x - 3 * dir, y + 5);
    CGContextStrokePath(c);
}

// One of the fields that hold a list.
static NSArray<NSString *> *hm_parts(NSString *field)
{
    return [field componentsSeparatedByString:@"\x1e"];
}

// The row's number of the answer the cursor is on, or -1: "ask0", "ask1", ...
static NSInteger hm_answer(NSString *style)
{
    return style.length == 4 && [style hasPrefix:@"ask"] ? [style characterAtIndex:3] - '0' : -1;
}

static void hm_row(CGContextRef c, HMColours p, NSArray<NSString *> *fields, NSUInteger at, CGFloat y, BOOL focus, BOOL edit)
{
    NSString *key = fields[at], *name = fields[at + 1], *value = fields[at + 2], *style = fields[at + 3];
    const NSInteger answer = hm_answer(style);
    const BOOL action = answer >= 0 || [style isEqual:@"action"];
    const unsigned quiet = action ? p.bad : focus ? p.focus : p.soft;
    if (focus) {
        hm_box(c, 14, y - 22, HM_WIDTH - 28, 44, 13, p.selected);
        hm_box(c, 15, y - 11, 4, 22, 2, p.focus);
    }
    hm_symbol(c, key, 44, y, quiet);
    hm_line(c, name, 70, y, 380, -1, 19, focus ? NSFontWeightHeavy : NSFontWeightSemibold, action ? p.bad : p.ink);
    const CGFloat r = HM_WIDTH - 34;
    if (answer >= 0) {
        // The first answer is the harmless one. Every other one is red while the cursor is on it.
        NSArray<NSString *> *all = hm_parts(value);
        CGFloat right = r + 10;
        for (NSInteger i = (NSInteger)all.count - 1; i >= 0; --i) {
            const BOOL chosen = i == answer;
            const CGFloat w = MAX(96, ceil(hm_line(NULL, all[(NSUInteger)i], 0, 0, 150, 0, 17, NSFontWeightBold, 0)) + 30);
            hm_box(c, right - w, y - 17, w, 34, 11, chosen ? (i ? 0xFF8596 : 0xFFD36B) : p.badge);
            hm_line(c, all[(NSUInteger)i], right - w / 2, y, w - 18, 0, 17, NSFontWeightBold, chosen ? 0x2E1248 : p.ink);
            right -= w + 7;
        }
    } else if (edit) {
        const CGFloat w = MAX(138, hm_line(NULL, value, 0, 0, 240, 0, 18, NSFontWeightBold, 0) + 64);
        hm_box(c, r - w + 10, y - 17, w, 34, 11, 0xFFD36B);
        hm_arrow(c, r - w + 27, y, -1, 0x2E1248);
        hm_arrow(c, r - 7, y, 1, 0x2E1248);
        hm_line(c, value, r - w / 2 + 10, y, w - 52, 0, 18, NSFontWeightBold, 0x2E1248);
    } else if ([style isEqual:@"on"] || [style isEqual:@"off"]) {
        const BOOL on = [style isEqual:@"on"];
        hm_box(c, r - 46, y - 13, 46, 26, 13, on ? p.on : p.off);
        hm_disc(c, r - (on ? 13 : 33), y, 10, 0xFFFFFF);
        hm_line(c, value, r - 58, y, 142, 1, 17, NSFontWeightBold, on || focus ? p.tint : p.soft);
    } else if (![style isEqual:@"none"]) {
        hm_line(c, value, r - 22, y, 270, 1, 18, NSFontWeightSemibold, quiet);
        hm_arrow(c, r - 4, y, 1, quiet);
    }
}

// What chooses, closes and goes back, for whoever pressed something last: nobody yet, the keyboard, a controller of PlayStation's, of
// Xbox's, of Nintendo's. The last two have the same places, with each other's letter on them.
static const char *const hm_signs[HM_HANDS][3] = {
    { "↵ / A / ✕", "F10 / Esc / B / ○", "Esc / B / ○" }, { "↵", "F10 / Esc", "Esc" }, { "✕", "○", "○" }, { "A", "B", "B" }, { "B", "A", "A" },
};

// The keys and what they do, with the same space between all of them.
static void hm_hints(CGContextRef c, HMColours p, CGFloat y, const char *const (*hints)[2], int count)
{
    CGFloat widths[2][4], used = 0;
    for (int i = 0; i < count; ++i) {
        widths[0][i] = hm_line(NULL, @(hints[i][0]), 0, 0, 190, 0, 15, NSFontWeightBold, 0) + 18;
        widths[1][i] = hm_line(NULL, @(hints[i][1]), 0, 0, 190, 0, 16, NSFontWeightSemibold, 0);
        used += widths[0][i] + 9 + widths[1][i];
    }
    const CGFloat gap = count > 1 ? MIN(90, (HM_WIDTH - 60 - used) / (count - 1)) : 0;
    CGFloat x = 30;
    for (int i = 0; i < count; ++i) {
        const CGFloat w = widths[0][i];
        hm_box(c, x, y - 12, w, 27, 8, p.border);
        hm_box(c, x, y - 13, w, 26, 8, p.badge);
        hm_line(c, @(hints[i][0]), x + w / 2, y, w, 0, 15, NSFontWeightBold, p.ink);
        hm_line(c, @(hints[i][1]), x + w + 9, y, widths[1][i] + 1, -1, 16, NSFontWeightSemibold, p.soft);
        x += w + 9 + widths[1][i] + gap;
    }
}

// NSString.integerValue takes text for zero. Only the decimal form that the menu sends counts.
static NSInteger hm_index(NSString *text, NSInteger limit)
{
    if (!text.length || text.length > 2) return -1;
    NSInteger value = text.integerValue;
    return value >= 0 && value <= limit && [text isEqual:@(value).stringValue] ? value : -1;
}

static BOOL hm_style(NSString *style, NSString *value)
{
    if ([@[@"on", @"off", @"choice", @"action", @"none"] containsObject:style]) return YES;
    const NSInteger answer = hm_answer(style);
    const NSUInteger all = hm_parts(value).count;
    return answer >= 0 && all <= HM_ANSWERS && answer < (NSInteger)all;
}

// WINMAC_MENU_LOOK=light or dark: as HybridMac's window was made at its top (app/Look.swift, Daylight). Without it the menu is as macOS is.
static BOOL hm_is_day(void)
{
    const char *look = getenv("WINMAC_MENU_LOOK");
    if (look && (!strcmp(look, "light") || !strcmp(look, "dark"))) return !strcmp(look, "light");
    return ![[NSUserDefaults.standardUserDefaults stringForKey:@"AppleInterfaceStyle"] isEqual:@"Dark"];
}

// The message of crates/winmac-hle/src/settings/menu/hybrid.rs, which says what its fields are. Every number is checked before anything is
// read or made by it. NULL, whatever is wrong: then the classic panel is shown.
static CGContextRef hm_menu(const void *bytes, size_t count, size_t width, size_t height, BOOL day)
{
    enum { MAGIC, TABS, PAGE, ROW, MODE, ROWS, HELP, STATUS, WARNING, KEYS_TITLE, HAND, FIRST };
    if (!bytes || !count || count > 16384 || width < 320 || height < 180 || width > 16384 || height > 16384) return NULL;
    NSString *msg = [[NSString alloc] initWithBytes:bytes length:count encoding:NSUTF8StringEncoding];
    NSArray<NSString *> *a = [msg componentsSeparatedByString:@"\x1f"];
    if (a.count < FIRST + 4 || ![a[MAGIC] isEqual:@"HM3"]) return NULL;
    NSArray<NSString *> *tabs = hm_parts(a[TABS]);
    if (tabs.count > HM_TABS) return NULL;
    const NSInteger page = hm_index(a[PAGE], (NSInteger)tabs.count - 1), selected = hm_index(a[ROW], HM_ROWS - 1);
    const NSInteger rows = hm_index(a[ROWS], HM_ROWS), mode = hm_index(a[MODE], HM_END), warning = hm_index(a[WARNING], 1);
    const NSInteger hand = hm_index(a[HAND], HM_HANDS - 1);
    if (page < 0 || rows < 1 || selected < 0 || selected >= rows || mode < 0 || warning < 0 || hand < 0) return NULL;
    const NSUInteger first_key = FIRST + 4 * (NSUInteger)rows;
    if (a.count < first_key || (a.count - first_key) % 2 || a.count - first_key > 2 * HM_KEYS) return NULL;
    for (NSUInteger i = FIRST; i < first_key; i += 4) if (!hm_style(a[i + 3], a[i + 2])) return NULL;
    const NSUInteger keys = (a.count - first_key) / 2, half = (keys + 1) / 2;
    const HMColours p = day ? hm_day : hm_night;
    // A small picture gets no coast and hardly a margin: every pixel goes to the letters.
    const BOOL small = height < 560;
    const CGFloat edge = small ? 7 : 14, header = small ? 60 : HM_HEADER, room = small ? .98 : .9;
    const CGFloat rows_end = header + 12 + rows * HM_ROW;
    const CGFloat help = MAX(header + 12 + HM_LONGEST * HM_ROW, rows_end + (keys ? 44 + 26 * half : 0)) + 12;
    const CGFloat h = help + 166, full_w = HM_WIDTH + 2 * edge, full_h = h + 2 * edge;
    // As large as the picture allows, in every size of it, and not in whole steps.
    const CGFloat scale = MIN(3, MIN(width * (small ? .98 : .92) / full_w, height * room / full_h));
    const size_t wpx = (size_t)ceil(full_w * scale), hpx = (size_t)ceil(full_h * scale);
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!space) return NULL;
    CGContextRef c = CGBitmapContextCreate(NULL, wpx, hpx, 8, wpx * 4, space,
                                           kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst);
    CGColorSpaceRelease(space);
    if (!c) return NULL;
    CGContextClearRect(c, CGRectMake(0, 0, wpx, hpx));
    CGContextTranslateCTM(c, 0, hpx);
    CGContextScaleCTM(c, scale, -scale);
    CGContextTranslateCTM(c, edge, edge);
    CGContextSetShouldSmoothFonts(c, false);
    // The shadow, as rims that lie over each other and get wider. One of Core Graphics' own blurs the whole sheet: three times the time at 4K.
    for (int i = 1; i <= 12; ++i) {
        CGContextSetRGBStrokeColor(c, .035, .01, .08, .0085 * (13 - i));
        CGContextSetLineWidth(c, i * (small ? .6 : 1.8));
        hm_round(c, 0, 3, HM_WIDTH, h, 27);
        CGContextStrokePath(c);
    }
    hm_box(c, 0, 3, HM_WIDTH, h, 27, day ? 0xE0BECB : 0x0E0620);
    hm_round(c, 0, 0, HM_WIDTH, h, 27);
    CGContextClip(c);
    hm_box(c, 0, 0, HM_WIDTH, h, 0, p.card);
    if (small) {
        hm_box(c, 0, 0, HM_WIDTH, header, 0, HM_SKY(day));
        hm_name(c, 28, header / 2, 34, day);
        hm_tabs(c, tabs, page, HM_WIDTH - 24, header / 2);
    } else {
        hm_coast(c, day);
        hm_tabs(c, tabs, page, -24, 82);
    }
    for (NSInteger i = 0; i < rows; ++i) {
        const CGFloat y = header + 12 + (i + .5) * HM_ROW;
        if (i && selected != i && selected != i - 1) hm_box(c, 70, y - 24, HM_WIDTH - 105, 1, 0, p.border);
        hm_row(c, p, a, FIRST + 4 * (NSUInteger)i, y, i == selected && mode != HM_END, i == selected && mode == HM_CHOOSE);
    }
    if (keys) {
        const CGFloat w = hm_line(c, a[KEYS_TITLE], 30, rows_end + 21, HM_WIDTH - 60, -1, 17, NSFontWeightBold, p.ink);
        if (w < HM_WIDTH - 100) hm_box(c, 30 + w + 14, rows_end + 21, HM_WIDTH - 74 - w, 1, 0, p.border);
        for (NSUInteger i = 0; i < keys; ++i) {
            const CGFloat x = 30 + (i / half) * 377, y = rows_end + 53 + (i % half) * 26;
            hm_line(c, a[first_key + 2 * i], x, y, 79, -1, 16, NSFontWeightBold, p.tint);
            hm_line(c, a[first_key + 2 * i + 1], x + 86, y, 270, -1, 16, NSFontWeightMedium, p.ink);
        }
    }
    hm_box(c, 0, help, HM_WIDTH, h - help, 0, p.ground);
    hm_box(c, 0, help, HM_WIDTH, 1, 0, p.border);
    if (mode == HM_ASK) {
        hm_disc(c, 44, help + 43, 13, p.bad);
        hm_line(c, @"!", 44, help + 43, 20, 0, 18, NSFontWeightHeavy, p.ground);
        hm_help(c, a[HELP], 70, help + 43, HM_WIDTH - 100, p.ink);
    } else {
        hm_help(c, a[HELP], 30, help + 24, HM_WIDTH - 60, p.ink);
    }
    hm_line(c, a[STATUS], 30, help + 97, HM_WIDTH - 60, -1, 16, NSFontWeightSemibold, warning ? p.bad : p.tint);
    const char *const yes = hm_signs[hand][0], *const closes = hm_signs[hand][1], *const no = hm_signs[hand][2];
    const char *const looking[][2] = { { "↑  ↓", "Move" }, { "←  →", "Page" }, { yes, "Change" }, { closes, "Close" } };
    const char *const doing[][2] = { { "↑  ↓", "Move" }, { "←  →", "Page" }, { yes, "Choose" }, { closes, "Close" } };
    const char *const choosing[][2] = { { "←  →", "Choose" }, { yes, "Set" }, { no, "Cancel" } };
    const char *const asking[][2] = { { "←  →", "Choose" }, { yes, "Do it" }, { no, "Cancel" } };
    const CGFloat y = h - 29;
    if (mode == HM_LOOK) hm_hints(c, p, y, [a[FIRST + 4 * (NSUInteger)selected + 3] isEqual:@"action"] ? doing : looking, 4);
    else if (mode != HM_END) hm_hints(c, p, y, mode == HM_ASK ? asking : choosing, 3);
    return c;
}
