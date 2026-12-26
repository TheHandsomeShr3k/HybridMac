// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The place at the top of the window: an evening by the sea, with a sun, palms, hotels and their lights on the water.
// Everything is drawn from plain shapes, once: nothing in here moves, so it costs nothing while the game runs.
import SwiftUI

/// The drawn top of a window, a page or a sheet. It is decoration: VoiceOver does not see it, and clicks go through it. Everything in here is
/// written down for a zoom of 1, and the whole drawing is zoomed at once.
struct Seaside: View {
    /// A wave across the whole width, and everything below it. `swings`: how far it is off at points spread evenly over `width`.
    struct Wave {
        var y: CGFloat, swings: [CGFloat], paint: Paint
        var width: CGFloat = 960
        var day: CGFloat?           // its `y` by day, if that is another one

        func moved(down: CGFloat) -> Wave {
            var wave = self
            wave.y += down
            wave.day = day.map { $0 + down }
            return wave
        }

        /// Laid out from the right edge, where the houses stand. In a wider window it goes on to the left, there and back again.
        func path(in size: CGSize, _ scheme: ColorScheme = .dark) -> Path {
            let y = scheme == .light ? day ?? y : y
            let last = swings.count - 1, step = width / CGFloat(last), count = Int((size.width / step).rounded(.up))
            let points = (0...count).reversed().map { i in
                let at = i % (2 * last)
                return CGPoint(x: size.width - CGFloat(i) * step, y: y + swings[at > last ? at - last : last - at])
            }
            return Path { path in
                path.move(to: points[0])
                for (from, to) in zip(points, points.dropFirst()) {
                    path.addCurve(to: to, control1: CGPoint(x: from.x + step * 0.45, y: from.y), control2: CGPoint(x: from.x + step * 0.55, y: to.y))
                }
                path.addLine(to: CGPoint(x: size.width, y: size.height))
                path.addLine(to: CGPoint(x: points[0].x, y: size.height))
            }
        }
    }

    /// The waves of the sky, and in front of them those of the sea. The last one is the ground everything else stands on.
    struct Stage {
        let height: CGFloat, sky, sea: [Wave]
        var houses: CGFloat?        // how large they are drawn, if there are any
        var free: CGFloat = 386     // that much of the page stays free of them and of the sun, for the name and the big button

        /// The same place with a higher sky. Its bands share the room, and what is far away comes closer.
        func grown(by more: CGFloat) -> Stage {
            Stage(height: height + more, sky: sky.enumerated().map { $1.moved(down: more * CGFloat($0 + 1) / CGFloat(sky.count + 1)) },
                  sea: sea.map { $0.moved(down: more) }, houses: houses.map { min(1, $0 + more / 230) }, free: free)
        }

        /// The main window. In a low one everything moves up a little, and with the big button beside the name the houses are farther away.
        static let tall = big(334, 208, 228, 248, 274, 302), low = big(318, 200, 216, 230, 254, 284)
        static let flat = Stage(height: 188, sky: [Wave(y: 62, swings: [6, -5, 5, -6, 4, -5, 3], paint: .sky2), Wave(y: 88, swings: [-4, 5, -4, 5, -5, 4], paint: .sky3),
                                                   Wave(y: 108, swings: [3, -4, 4, -3, 4, -2, 3], paint: .sky4)],
                                sea: [Wave(y: 116, swings: [3, -4, 4, -3, 4, -4, 3, -3], paint: .sea1), Wave(y: 134, swings: [-3, 4, -4, 3, -4, 5, -3], paint: .sea2),
                                      Wave(y: 156, swings: [4, -3, 3, -5, 4, -2, 1], paint: .ground)], houses: 0.45, free: 712)
        /// A page with a title of its own
        static var page: Stage { Look.fit.flat ? wide.grown(by: -Look.Page.units.lower) : wide }
        private static let wide = Stage(height: 218, sky: [Wave(y: 142, swings: [6, -5, 6, -6, 5, -6, 4], paint: .sky2), Wave(y: 160, swings: [4, -5, 5, -6, 5, -5, 3], paint: .sky3, day: 163),
                                                   Wave(y: 175, swings: [4, -5, 5, -5, 5, -5, 3], paint: .sky4)],
                                sea: [Wave(y: 190, swings: [3, -5, 5, -4, 4, -5, 3], paint: .sea1), Wave(y: 206, swings: [4, -4, 4, -5, 4, -3, 1], paint: .ground)])
        static let sheet = Stage(height: 96, sky: [Wave(y: 62, swings: [4, -3, 4, -4, 3], paint: .sky2, width: 560), Wave(y: 72, swings: [-2, 4, -4, 3, -3], paint: .sky3, width: 560)],
                                 sea: [Wave(y: 81, swings: [3, -3, 3, -3, 2], paint: .sea1, width: 560), Wave(y: 89, swings: [2, -3, 3, -3, 1], paint: .ground, width: 560)])

        /// The window of the guide
        static let guide = Stage(height: 108, sky: [Wave(y: 70, swings: [5, -4, 5, -5, 4, -5, 4], paint: .sky2, width: 980), Wave(y: 81, swings: [-3, 4, -4, 4, -4, 3], paint: .sky3, width: 980)],
                                 sea: [Wave(y: 91, swings: [3, -4, 3, -3, 4, -3, 2], paint: .sea1, width: 980), Wave(y: 100, swings: [3, -3, 3, -4, 3, -2, 1], paint: .ground, width: 980)])

        private static func big(_ height: CGFloat, _ sky3: CGFloat, _ sky4: CGFloat, _ sea1: CGFloat, _ sea2: CGFloat, _ beach: CGFloat) -> Stage {
            Stage(height: height, sky: [Wave(y: 146, swings: [8, -6, 7, -9, 5, -7, 4], paint: .sky2), Wave(y: sky3, swings: [-5, 7, -6, 6, -8, 5], paint: .sky3),
                                        Wave(y: sky4, swings: [4, -5, 5, -4, 6, -3, 4], paint: .sky4)],
                  sea: [Wave(y: sea1, swings: [3, -4, 4, -3, 4, -4, 3, -3], paint: .sea1), Wave(y: sea2, swings: [-4, 5, -5, 4, -5, 6, -4], paint: .sea2),
                        Wave(y: beach, swings: [5, -4, 4, -6, 5, -3, 1], paint: .ground)], houses: 1)
        }
    }

    let stage: Stage
    var sunDown: CGFloat = 0        // how far the sun is below its place. It rises while the shaders are prepared
    /// What stands between the sky and the sea of a page: the drawing, its width and the height of the sea
    var motif: (GraphicsContext, CGFloat, CGFloat) -> Void = { _, _, _ in }

    var body: some View {
        let zoom = Look.zoom
        Canvas { context, size in
            var context = context, size = size
            context.scaleBy(x: zoom, y: zoom)
            size = CGSize(width: size.width / zoom, height: size.height / zoom)
            let shore = stage.sea[0].y, taken = max(0, (size.width - Units.widest) / 2) + stage.free
            let small = min(stage.houses ?? 1, max(0.3, (size.width - taken) / Promenade.least))          // never so large that the big button covers the sun
            let promenade = Promenade(width: size.width / small, shore: shore / small, taken: taken / small, sunDown: sunDown)
            var houses = context
            houses.scaleBy(x: small, y: small)
            context.fill(Path(CGRect(origin: .zero, size: size)), .sky1)
            for wave in stage.sky { context.fill(wave.path(in: size, context.environment.colorScheme), wave.paint) }
            if stage.houses != nil { promenade.draw(in: houses) }
            motif(context, size.width, shore)
            for (i, wave) in stage.sea.enumerated() {
                context.fill(wave.path(in: size), wave.paint)
                if stage.houses != nil { promenade.shine(in: houses, on: i) }
            }
        }
        .frame(height: stage.height.pt)
        .accessibilityHidden(true)
        .allowsHitTesting(false)
    }
}

/// The sun and the row of hotels with palms, counted from the right edge. The title and the start button on the left stay free: in a
/// narrow window everything moves closer together, in a wide one the row goes on to the left.
private struct Promenade {
    let width, shore, taken, sunDown: CGFloat       // `taken`: on the left, by the title and the room beside the page
    private static let length: CGFloat = 372, sunny: CGFloat = 154      // of the row that is repeated, and of the sun beside the last one
    static let least = length + sunny

    /// As many as fit beside the title, which stands at the left end of the page, and beside the sun
    private var rows: Int { max(1, Int((width - taken - Self.sunny) / Self.length)) }
    private var close: CGFloat { 1 - 0.1 * min(1, max(0, (960 - width) / 100)) }
    private var sun: CGFloat { width - (CGFloat(rows) * Self.length + 80) * close }

    func draw(in context: GraphicsContext) {
        context.sun(sun, shore - 20 + sunDown, radius: 74)
        for i in 0..<rows {
            var row = context
            row.translateBy(x: width - CGFloat(i) * Self.length, y: shore + 7)
            if i % 2 == 1 {                         // every other one the other way round, or it would look like a pattern
                row.translateBy(x: -Self.length, y: 0)
                row.scaleBy(x: -1, y: 1)
            }
            houses(i, in: row)
        }
        // the two palms beside the sun, in front of everything
        var end = context
        end.translateBy(x: width - CGFloat(rows - 1) * Self.length, y: shore + 7)
        end.palm(-372 * close, 0, height: 146, lean: -20)
        end.palm(-350 * close, 0, height: 98, lean: 15)
    }

    private func houses(_ row: Int, in context: GraphicsContext) {
        context.city(-Self.length * close, 0, width: Self.length * close)
        context.steppedHotel(-330 * close, 0, width: 116, height: 106, House(row))
        context.roundHotel(-206 * close, 0, width: 118, height: 74, House(row + 1))
        context.towerHotel(-79 * close, 0, width: 63, height: 112, House(row + 2))
        if row % 2 == 0 {
            context.palm(-212 * close, 0, height: 66, lean: 4, scale: 0.8)
            context.palm(-86 * close, 0, height: 128, lean: 10)
        } else {
            context.palm(-346, 0, height: 118, lean: -12)
        }
    }

    /// Sun and lights on the water, above the wave they lie on.
    func shine(in context: GraphicsContext, on wave: Int) {
        func light(_ x: CGFloat, _ y: CGFloat, _ width: CGFloat, _ paint: Paint) { context.box(x, shore + y, width, 3.4, paint, radius: 1.7) }
        if wave == 0 {
            light(sun - 46, 10, 92, .glint)
            light(sun - 27, 20, 54, .glint)
        } else if wave == 1 {
            let night: [(CGFloat, CGFloat, CGFloat, Paint)] = [(304, 12, 52, .neonA), (176, 12, 60, .neonB), (160, 34, 34, .neonB), (66, 14, 38, .neonC), (60, 36, 24, .neonA), (108, 24, 30, .neonC)]
            let day: [(CGFloat, CGFloat, CGFloat, Paint)] = [(176, 13, 54, .glintSea), (66, 16, 36, .glintSea), (110, 33, 44, .glintSea), (60, 40, 22, .glintSea)]
            for i in 0..<rows {
                for (x, y, length, paint) in context.isNight ? night : day { light(width - CGFloat(i) * Self.length - x, y, length, paint) }
            }
        }
    }
}

/// The colours of one hotel. The next one in the row has the next ones.
struct House {
    let wall, neon, second: Paint

    init(_ number: Int) {
        let walls: [Paint] = [.wallA, .wallB, .wallC], neons: [Paint] = [.neonA, .neonB, .neonC]
        (wall, neon, second) = (walls[number % 3], neons[number % 3], neons[(number + 1) % 3])
    }
}

/// The shapes everything here is drawn from. The y axis points down, and houses and palms stand on `y`.
extension GraphicsContext {
    var isNight: Bool { environment.colorScheme == .dark }

    func fill(_ path: Path, _ paint: Paint) { fill(path, with: .style(paint)) }

    func box(_ x: CGFloat, _ y: CGFloat, _ width: CGFloat, _ height: CGFloat, _ paint: Paint, radius: CGFloat = 0) {
        fill(Path(roundedRect: CGRect(x: x, y: y, width: width, height: height), cornerRadius: min(radius, width / 2, height / 2), style: .circular), paint)
    }

    func disc(_ x: CGFloat, _ y: CGFloat, radius: CGFloat, _ paint: Paint) {
        fill(Path(ellipseIn: CGRect(x: x - radius, y: y - radius, width: 2 * radius, height: 2 * radius)), paint)
    }

    /// A tube of light. At night it glows.
    func neon(_ from: CGPoint, _ to: CGPoint, _ paint: Paint, width: CGFloat) {
        let tube = Path { $0.addLines([from, to]) }
        if isNight { stroke(tube, with: .style(paint.opacity(0.28)), style: StrokeStyle(lineWidth: width * 3.4, lineCap: .round)) }
        stroke(tube, with: .style(paint), style: StrokeStyle(lineWidth: width, lineCap: .round))
    }

    func sun(_ x: CGFloat, _ y: CGFloat, radius: CGFloat) {
        disc(x, y, radius: radius, .sun)
        disc(x, y, radius: radius * 0.8, .sunCore)
    }

    /// `lean`: how far the crown is to the right of the foot
    func palm(_ x: CGFloat, _ y: CGFloat, height: CGFloat, lean: CGFloat, scale: CGFloat = 1) {
        let top = CGPoint(x: x + lean, y: y - height), foot = 5.2 * scale, neck = 2.7 * scale, length = height * 0.36 + 10
        let bend = CGPoint(x: x + lean * 0.1, y: y - height * 0.5)
        fill(Path { trunk in
            trunk.move(to: CGPoint(x: x - foot, y: y))
            trunk.addQuadCurve(to: CGPoint(x: top.x - neck, y: top.y), control: CGPoint(x: bend.x - foot * 0.8, y: bend.y))
            trunk.addLine(to: CGPoint(x: top.x + neck, y: top.y))
            trunk.addQuadCurve(to: CGPoint(x: x + foot, y: y), control: CGPoint(x: bend.x + foot * 0.8, y: bend.y))
        }, .trunk)
        let back: [(Double, CGFloat)] = [(-172, 0.92), (-8, 0.95), (-128, 0.86), (-52, 0.88)]
        let front: [(Double, CGFloat)] = [(-196, 0.82), (-150, 1), (-104, 0.72), (-74, 0.74), (-30, 1), (16, 0.82)]
        for (angle, share) in back { frond(top, angle, length * share, width: length * 0.17, .palmBack) }
        for (angle, share) in front { frond(top, angle, length * share, width: length * 0.17, .palm) }
        disc(top.x, top.y + length * 0.03, radius: length * 0.1, .palm)
    }

    /// Smooth above, jagged below, with a tip that hangs down
    private func frond(_ start: CGPoint, _ degrees: Double, _ length: CGFloat, width: CGFloat, _ paint: Paint) {
        let angle = CGFloat(degrees) * .pi / 180, out = cos(angle) * length, up = sin(angle) * length, side: CGFloat = out >= 0 ? 1 : -1
        let bend = CGPoint(x: start.x + out * 0.5, y: start.y + up * 0.62 - length * 0.22)
        let tip = CGPoint(x: start.x + out, y: start.y + up * 0.86 + length * 0.34)
        /// A point beside the rib, `t` of the way from the trunk to the tip
        func point(_ t: CGFloat, above: CGFloat, along: CGFloat = 0) -> CGPoint {
            let s = 1 - t
            let x = s * s * start.x + 2 * s * t * bend.x + t * t * tip.x, y = s * s * start.y + 2 * s * t * bend.y + t * t * tip.y
            var dx = s * (bend.x - start.x) + t * (tip.x - bend.x), dy = s * (bend.y - start.y) + t * (tip.y - bend.y)
            let size = hypot(dx, dy)
            (dx, dy) = (dx / size, dy / size)
            let full = width * pow(sin(.pi * min(1, 0.12 + t * 0.93)), 0.7), off = above * full * side     // thin at both ends
            return CGPoint(x: x + dy * off + dx * along * full, y: y - dx * off + dy * along * full)
        }
        var outline = (0...16).map { point(CGFloat($0) / 16, above: 0.42) }
        for i in (1...8).reversed() {
            outline.append(point(CGFloat(i) / 8, above: -1.05, along: 0.55))
            outline.append(point((CGFloat(i) - 0.62) / 8, above: -0.16))
        }
        let shape = Path { $0.addLines(outline); $0.closeSubpath() }
        fill(shape, paint)
        stroke(shape, with: .style(paint), style: StrokeStyle(lineWidth: 1, lineJoin: .round))
    }

    /// The tall houses far behind: place and width as a share of `width`, height, and what is on the roof
    func city(_ x: CGFloat, _ y: CGFloat, width: CGFloat, height: CGFloat = 1) {
        enum Roof { case flat, mast, slope }
        let towers: [(CGFloat, CGFloat, CGFloat, Roof)] = [
            (0, 0.05, 34, .flat), (0.055, 0.075, 58, .slope), (0.14, 0.05, 30, .flat), (0.2, 0.075, 74, .mast), (0.285, 0.06, 46, .flat), (0.35, 0.09, 88, .slope), (0.45, 0.055, 60, .flat),
            (0.515, 0.075, 70, .mast), (0.6, 0.06, 96, .flat), (0.67, 0.085, 66, .slope), (0.765, 0.05, 44, .flat), (0.825, 0.08, 80, .flat), (0.915, 0.085, 54, .flat)]
        for (place, share, tall, roof) in towers {
            let left = x + place * width, wide = share * width, high = tall * height, top = y - high
            box(left, top, wide, high, .tower, radius: 2)
            switch roof {
            case .flat: break
            case .mast:
                box(left + wide * 0.22, top - 9, wide * 0.56, 14, .tower, radius: 2)
                box(left + wide * 0.44, top - 20, wide * 0.12, 14, .tower, radius: 1)
            case .slope:
                fill(Path { $0.addLines([CGPoint(x: left, y: top + 2), CGPoint(x: left + wide, y: top - 12), CGPoint(x: left + wide, y: top + 6), CGPoint(x: left, y: top + 6)]) }, .tower)
            }
            for floor in 0..<Int(high / 13) {
                for window in 0..<max(1, Int(wide / 10)) where (floor * 7 + window * 5 + Int((place * 90).rounded())) % 4 == 0 {
                    box(left + 4 + CGFloat(window) * 9.5, top + 7 + CGFloat(floor) * 12, 3.6, 4.6, .towerLight, radius: 1)
                }
            }
        }
    }

    /// Three steps up to a fin in the middle, and a line of light above every row of windows
    func steppedHotel(_ x: CGFloat, _ y: CGFloat, width: CGFloat, height: CGFloat, _ house: House) {
        let s = height / 122, middle = x + width / 2, top = y - height
        box(x + width * 0.3, top - 16 * s, width * 0.4, 30 * s, house.wall, radius: 4)
        box(x + width * 0.14, top - 7 * s, width * 0.72, 24 * s, house.wall, radius: 4)
        box(x, top + 3 * s, width, height - 3 * s, house.wall, radius: 5)
        let windows: [(CGFloat, CGFloat)] = [(0.1, 0.15), (0.27, 0.13), (0.6, 0.13), (0.75, 0.15)], lit = [[0, 3], [1], [0, 2]]
        for row in 0..<3 {
            let sill = top + CGFloat(24 + 27 * row) * s
            neon(CGPoint(x: x - 3, y: sill - 5 * s), CGPoint(x: middle - 10 * s, y: sill - 5 * s), house.second, width: 2.2 * s)
            neon(CGPoint(x: middle + 10 * s, y: sill - 5 * s), CGPoint(x: x + width + 3, y: sill - 5 * s), house.second, width: 2.2 * s)
            for (i, window) in windows.enumerated() {
                box(x + width * window.0, sill, width * window.1, 14 * s, lit[row].contains(i) ? .paneLit : .pane, radius: 2.5)
            }
        }
        box(middle - 6 * s, top - 34 * s, 12 * s, height * 0.86, .fin, radius: 5 * s)
        neon(CGPoint(x: middle, y: top - 26 * s), CGPoint(x: middle, y: top + height * 0.7), house.neon, width: 3 * s)
        box(x - 4, y - 19 * s, width + 8, 5 * s, house.neon, radius: 2.5 * s)
    }

    /// A long low house with one round corner, portholes on the roof and windows in bands
    func roundHotel(_ x: CGFloat, _ y: CGFloat, width: CGFloat, height: CGFloat, _ house: House) {
        let s = height / 84, top = y - height, corner = 26 * s, band = width - 13 * s
        box(x + width * 0.52, top - 13 * s, width * 0.4, 20 * s, house.wall, radius: 5)
        fill(Path { wall in
            wall.move(to: CGPoint(x: x, y: y))
            wall.addLine(to: CGPoint(x: x, y: top + corner))
            wall.addQuadCurve(to: CGPoint(x: x + corner, y: top), control: CGPoint(x: x, y: top))
            wall.addLine(to: CGPoint(x: x + width, y: top))
            wall.addLine(to: CGPoint(x: x + width, y: y))
        }, house.wall)
        for i in 0..<3 { disc(x + width * (0.61 + CGFloat(i) * 0.11), top - 2 * s, radius: 3.4 * s, i == 1 ? .pane : .paneLit) }
        for row in 0..<2 {
            let sill = top + CGFloat(17 + 26 * row) * s, light = sill - 6 * s
            box(x + 7 * s, sill, band, 12 * s, .pane, radius: 5 * s)
            if row == 0 { box(x + 7 * s, sill, band * 0.3, 12 * s, .paneLit, radius: 5 * s) } else { box(x + 7 * s + band * 0.55, sill, band * 0.25, 12 * s, .paneLit, radius: 1) }
            neon(CGPoint(x: x + (row == 0 ? 4 : -2), y: light), CGPoint(x: x + width + 2, y: light), row == 0 ? house.neon : house.second, width: 2.4 * s)
        }
        box(x - 4, y - 20 * s, width + 8, 5 * s, house.neon, radius: 2.5 * s)
        for i in 0..<5 { box(x + width * (0.08 + CGFloat(i) * 0.19), y - 15 * s, 2.6 * s, 16 * s, .column, radius: 1) }
    }

    /// A narrow tower in three steps with two tubes of light down its front
    func towerHotel(_ x: CGFloat, _ y: CGFloat, width: CGFloat, height: CGFloat, _ house: House) {
        let s = height / 138, middle = x + width / 2, top = y - height
        box(middle - 3.5 * s, top - 30 * s, 7 * s, 40 * s, .fin, radius: 3)
        box(x + width * 0.3, top - 12 * s, width * 0.4, 30 * s, house.wall, radius: 3)
        box(x + width * 0.15, top, width * 0.7, 30 * s, house.wall, radius: 3)
        box(x, top + 13 * s, width, height - 13 * s, house.wall, radius: 4)
        let columns: [CGFloat] = [0.13, 0.39, 0.65], lit = [[1], [0, 3], [2]]
        for (i, column) in columns.enumerated() {
            for row in 0..<4 { box(x + width * column, top + CGFloat(28 + 22 * row) * s, width * 0.2, 15 * s, lit[i].contains(row) ? .paneLit : .pane, radius: 2.5) }
        }
        for tube in [x + width * 0.36, x + width * 0.62] { neon(CGPoint(x: tube, y: top + 112 * s), CGPoint(x: tube, y: top + 8 * s), house.neon, width: 2.2 * s) }
        neon(CGPoint(x: x + width * 0.3, y: top - 12 * s), CGPoint(x: x + width * 0.7, y: top - 12 * s), house.second, width: 2.4 * s)
        box(x - 3, y - 15 * s, width + 6, 5 * s, house.second, radius: 2.5 * s)
    }
}
