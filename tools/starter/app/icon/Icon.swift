// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// Draws the icon of HybridMac: a place by the sea by day, and in the mirror of the water the same place by night. build.sh and pruefen/bilder.sh
// compile this file alone, so the colours (Look.swift) and the shapes (Seaside.swift) it has in common with the window stand here once more.
import AppKit
import SwiftUI

/// The colours of the place: those of the light and of the dark look of the window. `edge`: around the outermost sky, so that the night does not
/// melt into a dark ground. `lit`: a window with a light on, by day like the others. `glow`: how strongly the lights of the hotel shine
struct Tones {
    let edge: UInt32, sky: [UInt32], sun, core, sea, palm, palmBack, trunk, wall, pane, lit, fin, sign, tube: UInt32, glow: CGFloat

    static let day = Tones(edge: 0xB9A2F5, sky: [0xB9A2F5, 0xFF9EC6, 0xFFBE94, 0xFFBE94], sun: 0xFFD38A, core: 0xFFE9AE, sea: 0x36CFC9, palm: 0x0B6E70, palmBack: 0x0A5A5E,
                           trunk: 0x6A3F63, wall: 0xFFF1D6, pane: 0x8776BF, lit: 0x8776BF, fin: 0xFFFFFF, sign: 0xFF5C9C, tube: 0x17A9AE, glow: 0)
    static let night = Tones(edge: 0x6B2A8C, sky: [0x25104F, 0x6B2A8C, 0xBC2A74, 0xFF7A4D], sun: 0xFF7A3D, core: 0xFFB24A, sea: 0x12707F, palm: 0x10061F, palmBack: 0x1B0B33,
                             trunk: 0x10061F, wall: 0x5C3698, pane: 0x2A1556, lit: 0xFFD97A, fin: 0x2A1556, sign: 0xFF5FA8, tube: 0x3DEBDD, glow: 0.28)
}

/// A smaller picture has fewer parts, and thicker ones.
enum Size { case tiny, small, full }

let whole = CGRect(x: 0, y: 0, width: 1024, height: 1024), water: CGFloat = 512

/// The outline of Apple's own icons: 824 of 1024, with corners that begin softly. From macOS 26 on an icon with another one gets a grey frame.
func tile(inset: CGFloat = 0, corner: CGFloat = 185.4) -> Path { Path(roundedRect: whole.insetBy(dx: 100 + inset, dy: 100 + inset), cornerRadius: corner, style: .continuous) }

/// Everything below a wave across the picture: its crests and troughs, from the left to the right
func wave(_ points: (x: CGFloat, y: CGFloat)...) -> Path {
    Path { path in
        path.move(to: CGPoint(x: 0, y: points[0].y))
        for (from, to) in zip([(0, points[0].y)] + points, points + [(1024, points.last!.y)]) {
            path.addCurve(to: CGPoint(x: to.x, y: to.y), control1: CGPoint(x: from.x * 0.55 + to.x * 0.45, y: from.y), control2: CGPoint(x: from.x * 0.45 + to.x * 0.55, y: to.y))
        }
        path.addLine(to: CGPoint(x: 1024, y: 1024))
        path.addLine(to: CGPoint(x: 0, y: 1024))
    }
}

/// The place, the right way up. `x` and `y` count from the upper left corner of the icon, and everything goes on behind the water, down to its middle.
struct Place {
    let context: CGContext, tones: Tones, size: Size

    func draw() {
        fill(Path(whole), tones.edge)
        if size != .tiny { fill(tile(inset: size == .full ? 12 : 16, corner: 196), tones.sky[0]) }
        switch size {
        case .tiny:                                     // 32 pixels: every edge that can lies between two of them
            fill(wave((512, 192)), tones.sky[1])
            fill(wave((512, 384)), tones.sky[2])
            sun(608, radius: 224)
            palm(CGPoint(x: 320, y: 240), foot: 320, trunk: 32...32, reach: 196)
            fill(wave((512, 480)), tones.sea)
        case .small:
            fill(wave((60, 208), (280, 176), (740, 256), (964, 240)), tones.sky[1])
            fill(wave((60, 356), (286, 390), (512, 354), (738, 390), (964, 358)), tones.sky[2])
            fill(wave((60, 454), (286, 428), (512, 456), (738, 430), (964, 454)), tones.sky[3])
            sun(596, radius: 232)
            palm(CGPoint(x: 298, y: 244), foot: 304, trunk: 16...22, reach: 190)
            fill(wave((60, 484), (286, 472), (512, 484), (738, 472), (964, 484)), tones.sea)
        case .full:
            fill(wave((60, 216), (264, 184), (770, 322), (964, 296)), tones.sky[1])
            fill(wave((60, 368), (286, 406), (512, 366), (738, 410), (964, 374)), tones.sky[2])
            fill(wave((60, 460), (286, 430), (512, 462), (738, 432), (964, 460)), tones.sky[3])
            sun(556, radius: 216)
            hotel(774)
            palm(CGPoint(x: 284, y: 228), foot: 292, trunk: 11...18, reach: 162)
            fill(wave((60, 492), (286, 471), (512, 493), (738, 471), (964, 492)), tones.sea)
        }
    }

    func fill(_ path: Path, _ color: UInt32) {
        context.setFillColor(paint(color))
        context.addPath(path.cgPath)
        context.fillPath()
    }

    func line(_ path: Path, _ color: UInt32, width: CGFloat, opacity: CGFloat = 1) {
        context.setStrokeColor(paint(color, opacity))
        context.setLineWidth(width)
        context.setLineCap(.round)
        context.setLineJoin(.round)
        context.addPath(path.cgPath)
        context.strokePath()
    }

    private func paint(_ color: UInt32, _ opacity: CGFloat = 1) -> CGColor {
        func part(_ shift: UInt32) -> CGFloat { CGFloat(color >> shift & 0xFF) / 255 }
        return CGColor(srgbRed: part(16), green: part(8), blue: part(0), alpha: opacity)
    }

    func box(_ x: CGFloat, _ y: CGFloat, _ width: CGFloat, _ height: CGFloat, _ color: UInt32, radius: CGFloat) {
        fill(Path(roundedRect: CGRect(x: x, y: y, width: width, height: height), cornerRadius: radius, style: .circular), color)
    }

    /// Half of it stands above the water. The other half is that of the night.
    func sun(_ x: CGFloat, radius: CGFloat) {
        for (radius, color) in [(radius, tones.sun), (radius * 0.8, tones.core)] { fill(Path(ellipseIn: CGRect(x: x - radius, y: water - radius, width: 2 * radius, height: 2 * radius)), color) }
    }

    /// `top`: the middle of the crown. `trunk`: half its width there and at the foot
    func palm(_ top: CGPoint, foot: CGFloat, trunk: ClosedRange<CGFloat>, reach: CGFloat) {
        let bend = CGPoint(x: foot + (top.x - foot) * 0.1, y: (top.y + water) / 2), wide = trunk.upperBound * 0.8
        fill(Path { path in
            path.addLines([CGPoint(x: foot + trunk.upperBound, y: 560), CGPoint(x: foot - trunk.upperBound, y: 560), CGPoint(x: foot - trunk.upperBound, y: water)])
            path.addQuadCurve(to: CGPoint(x: top.x - trunk.lowerBound, y: top.y), control: CGPoint(x: bend.x - wide, y: bend.y))
            path.addLine(to: CGPoint(x: top.x + trunk.lowerBound, y: top.y))
            path.addQuadCurve(to: CGPoint(x: foot + trunk.upperBound, y: water), control: CGPoint(x: bend.x + wide, y: bend.y))
        }, tones.trunk)
        let back: [(Double, CGFloat)] = size == .tiny ? [] : [(-52, 0.97), (-14, 1)]
        let front: [(Double, CGFloat)] = size == .tiny ? [(-68, 0.72), (-35, 1), (10, 0.9)] : [(-30, 1.06), (17, 0.92)]
        // the heart of the crown, so that no sky shines through between the leaves
        if size != .tiny { fill(Path(ellipseIn: CGRect(x: top.x - reach * 0.37, y: top.y - reach * 0.41, width: reach * 0.74, height: reach * 0.48)), tones.palmBack) }
        for (leaves, color) in [(back, tones.palmBack), (front, tones.palm)] {
            for (angle, share) in leaves { for side in [CGFloat(-1), 1] { leaf(top, side, angle, reach * share, color) } }
        }
        fill(Path(ellipseIn: CGRect(x: top.x - reach * 0.12, y: top.y - reach * 0.08, width: reach * 0.24, height: reach * 0.21)), tones.palm)
    }

    /// Smooth above, jagged below where there is room for it, with a tip that hangs down. `side`: -1 to the left, 1 to the right
    func leaf(_ top: CGPoint, _ side: CGFloat, _ degrees: Double, _ length: CGFloat, _ color: UInt32) {
        let angle = CGFloat(degrees) * .pi / 180, out = cos(angle) * length, up = sin(angle) * length, width = length * (size == .tiny ? 0.3 : 0.2)
        let bend = CGPoint(x: out * 0.5, y: up * 0.62 - length * 0.22), tip = CGPoint(x: out, y: up * 0.86 + length * 0.34)
        /// A point beside the rib, `t` of the way from the trunk to the tip
        func point(_ t: CGFloat, above: CGFloat, along: CGFloat = 0) -> CGPoint {
            let s = 1 - t, x = 2 * s * t * bend.x + t * t * tip.x, y = 2 * s * t * bend.y + t * t * tip.y
            var dx = s * bend.x + t * (tip.x - bend.x), dy = s * bend.y + t * (tip.y - bend.y)
            let far = hypot(dx, dy)
            (dx, dy) = (dx / far, dy / far)
            let full = width * pow(sin(.pi * min(1, 0.12 + t * 0.93)), 0.7), off = above * full     // thin at both ends
            return CGPoint(x: top.x + side * (x + dy * off + dx * along * full), y: top.y + y - dx * off + dy * along * full)
        }
        var outline = (0...16).map { point(CGFloat($0) / 16, above: 0.42) }
        if size == .full {
            for i in (1...6).reversed() { outline += [point(CGFloat(i) / 6, above: -1.05, along: 0.55), point((CGFloat(i) - 0.62) / 6, above: -0.16)] }
        } else {
            outline += (0...16).reversed().map { point(CGFloat($0) / 16, above: -0.55) }
        }
        let shape = Path { $0.addLines(outline); $0.closeSubpath() }
        fill(shape, color)
        line(shape, color, width: 3)
    }

    /// Three steps up to a fin in the middle, and a line of light above every row of windows. `x` is its middle.
    func hotel(_ x: CGFloat) {
        func light(_ from: CGPoint, _ to: CGPoint, _ color: UInt32, _ width: CGFloat) {
            let tube = Path { $0.addLines([from, to]) }
            line(tube, color, width: width * 3.4, opacity: tones.glow)
            line(tube, color, width: width)
        }
        for (half, height) in [(32, 220), (58, 206), (82, 190)] as [(CGFloat, CGFloat)] { box(x - half, water - height, 2 * half, height + 20, tones.wall, radius: 6) }
        for (row, up) in [CGFloat(164), 125, 86].enumerated() {
            for side in [CGFloat(-1), 1] {
                light(CGPoint(x: x + side * 16, y: water - up - 9), CGPoint(x: x + side * 86, y: water - up - 9), tones.tube, 4.4)
                box(x + side * 45 - 24, water - up, 48, 22, (side < 0) == (row == 1) ? tones.lit : tones.pane, radius: 4)
            }
        }
        box(x - 10, water - 246, 20, 192, tones.fin, radius: 10)
        light(CGPoint(x: x, y: water - 234), CGPoint(x: x, y: water - 66), tones.sign, 5.4)
    }
}

/// A picture of 1024 by 1024, whatever its pixels. `y` counts from below, as pictures are laid into one another
func picture(_ pixels: Int, _ draw: (CGContext) -> Void) -> CGImage {
    let context = CGContext(data: nil, width: pixels, height: pixels, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    context.scaleBy(x: CGFloat(pixels) / 1024, y: CGFloat(pixels) / 1024)
    draw(context)
    return context.makeImage()!
}

func icon(_ pixels: Int) -> CGImage {
    let size: Size = pixels <= 32 ? .tiny : pixels <= 64 ? .small : .full
    func turn(_ context: CGContext) {                   // from here on `y` counts from above, and a picture laid in stands on its head
        context.translateBy(x: 0, y: 1024)
        context.scaleBy(x: 1, y: -1)
    }
    func place(_ tones: Tones) -> CGImage { picture(pixels) { turn($0); Place(context: $0, tones: tones, size: size).draw() } }
    let (day, night) = (place(.day), place(.night))
    let line = size == .full ? wave((60, 516), (286, 508), (512, 516), (738, 508), (964, 516)) : wave((512, water))
    let both = picture(pixels) { context in
        context.draw(day, in: whole)
        turn(context)
        context.addPath(line.cgPath)
        context.clip()
        context.draw(night, in: whole)
    }
    return picture(pixels) { context in                 // one cut for all of it, or colours from below would shine through at the edge
        context.addPath(tile().cgPath)
        context.clip()
        context.draw(both, in: whole)
    }
}

// The pictures of 16 and 32 pixels for a screen that is not Retina are missing on purpose: with them macOS 27.2 shows just these two in the grey
// frame, although their outline is the same. Without them it makes both from the larger ones, and without a frame.
for (size, scale) in [(16, 2), (32, 2), (128, 1), (128, 2), (256, 1), (256, 2), (512, 1), (512, 2)] {
    let name = "icon_\(size)x\(size)" + (scale == 2 ? "@2x" : "") + ".png"
    try NSBitmapImageRep(cgImage: icon(size * scale)).representation(using: .png, properties: [:])!.write(to: URL(filePath: CommandLine.arguments[1]).appending(path: name))
}
