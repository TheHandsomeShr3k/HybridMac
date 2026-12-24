// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// Draws what stands behind the two icons in HybridMac.dmg: the two steps. Once at normal size and once twice as fine, in one TIFF file.
//   Background OUT.tiff
// The names below the icons come from the Finder, black or white. This blue lies in the middle, so both can be read on it.
import AppKit

let canvas = NSSize(width: 1100, height: 760)      // larger than the window (window.py), in case someone pulls it open
let width: CGFloat = 660

func draw() {
    NSColor(srgbRed: 0.42, green: 0.47, blue: 0.56, alpha: 1).setFill()
    NSRect(origin: .zero, size: canvas).fill()
    func write(_ text: String, size: CGFloat, weight: NSFont.Weight = .regular, top: CGFloat, height: CGFloat) {
        let middle = NSMutableParagraphStyle()
        middle.alignment = .center
        middle.lineSpacing = 3
        text.draw(in: NSRect(x: 40, y: canvas.height - top - height, width: width - 80, height: height),
                  withAttributes: [.font: NSFont.systemFont(ofSize: size, weight: weight), .foregroundColor: NSColor.white, .paragraphStyle: middle])
    }
    write("1.  Drag HybridMac onto Applications", size: 19, weight: .semibold, top: 30, height: 28)
    write("2.  Open it there", size: 19, weight: .semibold, top: 296, height: 28)
    write("The first time, macOS does not open it. Click Done, then go to\nSystem Settings, Privacy & Security, scroll down and click Open Anyway.", size: 14, top: 328, height: 50)
    let arrow = NSBezierPath()
    arrow.move(to: NSPoint(x: 283, y: canvas.height - 165))
    arrow.line(to: NSPoint(x: 377, y: canvas.height - 165))
    arrow.move(to: NSPoint(x: 359, y: canvas.height - 147))
    arrow.line(to: NSPoint(x: 377, y: canvas.height - 165))
    arrow.line(to: NSPoint(x: 359, y: canvas.height - 183))
    arrow.lineWidth = 5
    (arrow.lineCapStyle, arrow.lineJoinStyle) = (.round, .round)
    NSColor.white.setStroke()
    arrow.stroke()
}

let pictures = [1, 2].map { scale in
    let picture = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(canvas.width) * scale, pixelsHigh: Int(canvas.height) * scale, bitsPerSample: 8, samplesPerPixel: 4,
                                   hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    picture.size = canvas
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: picture)
    draw()
    NSGraphicsContext.restoreGraphicsState()
    return picture
}
try NSBitmapImageRep.representationOfImageReps(in: pictures, using: .tiff, properties: [.compressionMethod: NSBitmapImageRep.TIFFCompression.lzw.rawValue])!
    .write(to: URL(filePath: CommandLine.arguments[1]))
