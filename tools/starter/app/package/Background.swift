// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// Draws what stands behind the two icons in HybridMac.dmg: the two steps, at the seaside of the app (Look.swift and Seaside.swift belong to it).
// Once at normal size and once twice as fine, in one TIFF file.
//   Background OUT.tiff
import SwiftUI

/// Look.swift also says how the buttons of the app look. This picture has none.
struct Push {}

/// The names below the icons come from the Finder, black or white. This violet lies in the middle, so both can be read on it.
private let dusk = Paint(0x7A6BB2, 0x7A6BB2)

struct Background: View {
    static let canvas = CGSize(width: 1100, height: 760)        // larger than the window (window.py), in case someone pulls it open
    static let window = CGSize(width: 660, height: 440)

    var body: some View {
        ZStack(alignment: .topLeading) {
            Canvas { context, size in
                context.fill(Path(CGRect(origin: .zero, size: size)), dusk)
                context.sun(330, 268, radius: 46)               // between the two names
                for (y, swings, paint): (CGFloat, [CGFloat], Paint) in [(258, [4, -3, 4, -4, 3], .sky2), (270, [-2, 4, -4, 3, -3], .sky3), (281, [3, -3, 3, -3, 2], .sea1), (293, [2, -3, 3, -3, 1], .ground)] {
                    context.fill(Seaside.Wave(y: y, swings: swings, paint: paint, width: Self.window.width).path(in: size), paint)
                }
                context.palm(30, 306, height: 156, lean: 12)
                context.palm(66, 312, height: 74, lean: 9, scale: 0.8)
                context.palm(632, 308, height: 128, lean: -10)
                var arrow = Path()
                arrow.addLines([CGPoint(x: 285, y: 165), CGPoint(x: 375, y: 165)])
                arrow.addLines([CGPoint(x: 356, y: 146), CGPoint(x: 375, y: 165), CGPoint(x: 356, y: 184)])
                context.stroke(arrow, with: .style(.turn), style: StrokeStyle(lineWidth: 7, lineCap: .round, lineJoin: .round))
            }
            VStack(spacing: 0) {
                step(1, "Drag HybridMac onto Applications").foregroundStyle(.white).padding(.top, 30)
                Spacer()
                step(2, "Open it there")
                Text("The first time, macOS does not open it. Click Done, then go to\nSystem Settings, Privacy & Security, scroll down and click Open Anyway.")
                    .lettering(.plain).multilineTextAlignment(.center).padding(.top, 8).padding(.bottom, 32)
            }
            .foregroundStyle(.text)
            .frame(width: Self.window.width, height: Self.window.height)
        }
        .frame(width: Self.canvas.width, height: Self.canvas.height)
    }

    private func step(_ number: Int, _ text: String) -> some View {
        HStack(spacing: 10) {
            Text("\(number)").lettering(.lead).foregroundStyle(.ink).frame(width: 28, height: 28).background(.turn, in: .circle)
            Text(text).lettering(.heading)
        }
    }
}

@main
struct Draw {
    @MainActor static func main() throws {
        let pictures = [1, 2].map { scale in
            let drawing = ImageRenderer(content: Background().environment(\.colorScheme, .light))
            (drawing.scale, drawing.isOpaque) = (scale, true)
            let picture = NSBitmapImageRep(cgImage: drawing.cgImage!)
            picture.size = Background.canvas
            return picture
        }
        try NSBitmapImageRep.representationOfImageReps(in: pictures, using: .tiff, properties: [.compressionMethod: NSBitmapImageRep.TIFFCompression.lzw.rawValue])!
            .write(to: URL(filePath: CommandLine.arguments[1]))
    }
}
