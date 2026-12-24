// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// Draws the icon of WinMac Hybrid: the peak of the WinMac launcher (tools/macos/launcher/Icon.swift) in two halves.
import AppKit

for size in [16, 32, 128, 256, 512] {
    for scale in 1...2 {
        let pixels = size * scale
        let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels, bitsPerSample: 8, samplesPerPixel: 4,
                                   hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
        NSGraphicsContext.current!.cgContext.scaleBy(x: CGFloat(pixels) / 100, y: CGFloat(pixels) / 100)
        let tile = NSBezierPath(roundedRect: NSRect(x: 6, y: 6, width: 88, height: 88), xRadius: 21, yRadius: 21)
        NSGradient(starting: .init(srgbRed: 0.05, green: 0.06, blue: 0.10, alpha: 1), ending: .init(srgbRed: 0.16, green: 0.18, blue: 0.27, alpha: 1))!
            .draw(in: tile, angle: 75)
        for (color, points) in [(NSColor(srgbRed: 0.38, green: 0.95, blue: 0.77, alpha: 1), [(16, 26), (50, 76), (50, 26)]),
                                (NSColor(srgbRed: 0.42, green: 0.62, blue: 1.00, alpha: 1), [(50, 26), (50, 76), (84, 26)])] {
            color.setFill()
            let half = NSBezierPath()
            half.move(to: NSPoint(x: points[0].0, y: points[0].1))
            for (x, y) in points.dropFirst() { half.line(to: NSPoint(x: x, y: y)) }
            half.fill()
        }
        NSGraphicsContext.restoreGraphicsState()
        let name = "icon_\(size)x\(size)" + (scale == 2 ? "@2x" : "") + ".png"
        try rep.representation(using: .png, properties: [:])!.write(to: URL(filePath: CommandLine.arguments[1]).appending(path: name))
    }
}
