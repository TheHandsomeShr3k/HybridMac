// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The pictures on the ticket after a long session (Ticket.swift): nine rides and nine heists. Those after a crash are in CrashScenes.swift. All of it is drawn, with
// people of its own and nothing from the game. Which one a session gets is up to the core (kern/popups.py, BILDER). Everything is written down for 452 x 222.
import SwiftUI

struct TicketPicture: View {
    nonisolated static let size = CGSize(width: 452, height: 222)
    let name: String

    /// Night stays night, whatever the window looks like
    static func scheme(_ name: String) -> ColorScheme { light.contains(name) ? .light : .dark }
    private static let light: Set = ["coast", "boat", "beach", "wetlands", "bridge", "bank", "chase", "pair", "hydrant", "trunk", "pool", "board", "beached", "gap", "nosedive", "donut", "tow", "gator", "spill", "crane"]

    var body: some View {
        Canvas { context, all in
            var c = context
            c.scaleBy(x: all.width / Self.size.width, y: all.height / Self.size.height)
            switch name {
            case "night": c.night()
            case "boat": c.boat()
            case "beach": c.beach()
            case "wetlands": c.wetlands()
            case "bridge": c.bridge()
            case "hotels": c.hotels()
            case "storm": c.storm()
            case "pier": c.pier()
            case "bank": c.bank()
            case "fuel": c.fuel()
            case "chase": c.chase()
            case "pair": c.pair()
            case "vault": c.vault()
            case "truck": c.truck()
            case "jewels": c.jewels()
            case "casino": c.casino()
            case "plan": c.plan()
            case "hydrant": c.hydrant()
            case "trunk": c.trunk()
            case "pool": c.pool()
            case "board": c.board()
            case "beached": c.beached()
            case "gap": c.gap()
            case "nosedive": c.nosedive()
            case "rooftop": c.rooftop()
            case "donut": c.donut()
            case "tow": c.tow()
            case "gator": c.gator()
            case "hood": c.hood()
            case "spill": c.spill()
            case "rails": c.rails()
            case "stuck": c.stuck()
            case "crane": c.crane()
            case "channel": c.channel()
            case "glitch": c.glitch()
            default: c.coast()          // also a name that only a newer core knows
            }
        }
        .environment(\.colorScheme, Self.scheme(name)).accessibilityHidden(true)
    }
}

private func p(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: x, y: y) }
/// The same by day and by night
private func flat(_ v: UInt32) -> Paint { Paint(v, v) }
private let skin = flat(0xE7A47C), skin2 = flat(0x8A5A44), black = flat(0x160A26), cream = flat(0xFFF1E6), plum = flat(0x3A2359)
private let pink = flat(0xFF5C9C), teal = flat(0x2FCFC8), gold = flat(0xFFC94A), orange = flat(0xFF8A4A), blue = flat(0x4B7BFF), red = flat(0xFF3F5E)
private let money = flat(0x7FD6A2), moneyLow = flat(0x3E9C74), sack = flat(0xD9A46A), sackLow = flat(0xB57F49)
private let warm = Color(red: 1, green: 0.95, blue: 0.77)

// MARK: What the pictures share

extension GraphicsContext {
    var w: CGFloat { TicketPicture.size.width }
    var h: CGFloat { TicketPicture.size.height }
    func moved(_ x: CGFloat, _ y: CGFloat, _ scale: CGFloat = 1, turned: Double = 0, flipped: Bool = false, draw: (GraphicsContext) -> Void) {
        var c = self
        c.translateBy(x: x, y: y)
        c.rotate(by: .degrees(turned))
        c.scaleBy(x: flipped ? -scale : scale, y: scale)
        draw(c)
    }
    func shape(_ corners: [CGPoint], _ paint: Paint) { fill(Path { $0.addLines(corners); $0.closeSubpath() }, paint) }
    func wave(_ y: CGFloat, _ swings: [CGFloat], _ paint: Paint) {
        fill(Seaside.Wave(y: y, swings: swings, paint: paint, width: w).path(in: CGSize(width: w, height: 900)), paint)
    }
    func sky(_ base: Paint = .dusk, _ bands: [(CGFloat, Paint)] = [(28, .sky2), (78, .sky3), (112, .sky4)]) {
        fill(Path(CGRect(x: 0, y: 0, width: w, height: h)), base)
        for (i, band) in bands.enumerated() { wave(band.0, i % 2 == 0 ? [9, -8, 9, -9, 8, -9, 7] : [-7, 8, -7, 8, -8, 7], band.1) }
    }
    func sea(_ y: CGFloat, _ next: CGFloat) {
        wave(y, [2, -2, 2, -2, 2, -2, 2], .sea1)
        wave(next, [-3, 3, -3, 3, -3, 3, -3], .sea2)
    }
    func road(_ y: CGFloat) {
        box(0, y, w, h - y, .road)
        line(p(8, y + 27), p(w, y + 27), .roadDash, width: 3.5, dash: [16, 15])
    }
    func stars(_ places: [(CGFloat, CGFloat)]) { for (i, s) in places.enumerated() { disc(s.0, s.1, radius: i % 3 == 0 ? 1.7 : 1.1, .onRoad) } }
    func gull(_ x: CGFloat, _ y: CGFloat, _ s: CGFloat) {
        let wings = Path { g in
            g.move(to: p(x - 9 * s, y - 3 * s))
            g.addQuadCurve(to: p(x, y), control: p(x - 4 * s, y - 6 * s))
            g.addQuadCurve(to: p(x + 9 * s, y - 3 * s), control: p(x + 4 * s, y - 6 * s))
        }
        stroke(wings, with: .style(Paint.text), style: StrokeStyle(lineWidth: 2 * s, lineCap: .round))
    }
    func cloud(_ x: CGFloat, _ y: CGFloat, _ s: CGFloat, _ paint: Paint) {
        for (dx, dy, r) in [(0, 0, 19), (24, -11, 25), (54, -7, 22), (78, 2, 16)] as [(CGFloat, CGFloat, CGFloat)] { disc(x + dx * s, y + dy * s, radius: r * s, paint) }
        box(x - 19 * s, y, 113 * s, 19 * s, paint, radius: 9.5 * s)
    }
    /// Light that fades from `from` to `to`
    func light(_ corners: [CGPoint], _ color: Color, _ from: CGPoint, _ to: CGPoint, _ strength: Double = 0.55) {
        let fades = Gradient(colors: [color.opacity(strength), color.opacity(0)])
        fill(Path { $0.addLines(corners); $0.closeSubpath() }, with: .linearGradient(fades, startPoint: from, endPoint: to))
    }
    func beam(_ x: CGFloat, _ y: CGFloat) { light([p(x, y - 1), p(x + 104, y - 10), p(x + 104, y + 18), p(x, y + 3)], warm, p(x, y), p(x + 104, y)) }
    func glow(_ x: CGFloat, _ y: CGFloat, _ r: CGFloat, _ color: Color, _ strength: Double = 0.7) {
        let fades = Gradient(colors: [color.opacity(strength), color.opacity(0)])
        fill(Path(ellipseIn: CGRect(x: x - r, y: y - r, width: 2 * r, height: 2 * r)), with: .radialGradient(fades, center: p(x, y), startRadius: 0, endRadius: r))
    }
    func words(_ text: String, _ x: CGFloat, _ y: CGFloat, _ size: CGFloat, _ color: Color, glows: Bool = false) {
        var c = self
        if glows { c.addFilter(.shadow(color: color.opacity(0.9), radius: 5)) }
        c.draw(c.resolve(Text(text).font(.system(size: size, weight: .black, design: .rounded)).tracking(size * 0.06).foregroundStyle(color)), at: p(x, y))
    }
    func note(_ x: CGFloat, _ y: CGFloat, _ turned: Double, _ s: CGFloat = 1) {
        moved(x, y, s, turned: turned) { n in
            n.box(-8, -4.5, 16, 9, money, radius: 1.5)
            n.disc(0, 0, radius: 2.6, moneyLow)
        }
    }
    func notes(_ s: CGFloat, _ places: [(CGFloat, CGFloat, Double)]) { for (x, y, turned) in places { note(x, y, turned, s) } }
    func bundle(_ x: CGFloat, _ y: CGFloat) {
        box(x, y, 22, 7, money, radius: 1)
        box(x + 8, y, 6, 7, cream)
    }
    /// `mirrored`: who carries it runs to the left. Its sign still reads from the left
    func bag(_ x: CGFloat, _ y: CGFloat, _ s: CGFloat = 1, mirrored: Bool = false) {
        moved(x, y, s) { b in
            b.fill(Path { k in
                k.move(to: p(-5, -20))
                k.addCurve(to: p(-15, 0), control1: p(-14, -14), control2: p(-18, -6))
                k.addLine(to: p(15, 0))
                k.addCurve(to: p(5, -20), control1: p(18, -6), control2: p(14, -14))
            }, sack)
            b.shape([p(-8, -27), p(8, -27), p(4, -19), p(-4, -19)], sack)
            b.box(-6, -21, 12, 3, sackLow, radius: 1.5)
            b.moved(0, 0, flipped: mirrored) { $0.words("$", 0.4, -8, 14, Color(red: 0.23, green: 0.14, blue: 0.35)) }
        }
    }
    /// The car of the other pictures in another colour
    func coupe(_ x: CGFloat, _ y: CGFloat, _ s: CGFloat = 1, _ body: Paint, _ low: Paint, police: Bool = false) {
        car(x, y, scale: s, body: body, low: low)
        guard police else { return }
        moved(x, y, s) { c in
            c.shape([p(36, 10.5), p(69, 10.5), p(70, 23), p(34, 23)], cream)
            c.box(48, -3, 7, 5, red, radius: 2)
            c.box(55, -3, 7, 5, blue, radius: 2)
        }
    }
    enum Pose { case runs, stands, points, carries }
    /// Somebody in a ski mask. It stands on (0, 0) and is 62 high, looking to the right
    func crook(_ x: CGFloat, _ y: CGFloat, _ s: CGFloat = 1, _ mask: Paint, _ coat: Paint, _ pose: Pose, flipped: Bool = false, bag has: Bool = false) {
        moved(x, y, s, flipped: flipped) { c in
            func limb(_ points: [CGPoint], _ paint: Paint, _ width: CGFloat) {
                c.stroke(Path { $0.addLines(points) }, with: .style(paint), style: StrokeStyle(lineWidth: width, lineCap: .round, lineJoin: .round))
            }
            let legs = plum
            if pose == .runs {
                limb([p(-1, -24), p(-9, -13), p(-20, -10)], legs, 6.5); limb([p(1, -24), p(11, -17), p(10, -3)], legs, 6.5); limb([p(-20, -10), p(-23, -6)], cream, 5)
                limb([p(10, -2.5), p(15, -2.5)], cream, 5)
            } else {
                limb([p(-4, -24), p(-6, -4)], legs, 6.5); limb([p(4, -24), p(7, -4)], legs, 6.5); limb([p(-6, -2.5), p(-1, -2.5)], cream, 5)
                limb([p(7, -2.5), p(12, -2.5)], cream, 5)
            }
            if pose == .runs || has { limb([p(-5, -42), p(-16, -36), p(-20, -46)], coat, 5.5) }
            if has { c.bag(-20, -30, 0.92, mirrored: flipped) }
            c.fill(Path(roundedRect: CGRect(x: -9, y: -47, width: 18, height: 26), cornerRadius: 6), coat)
            switch pose {
            case .runs: limb([p(4, -42), p(13, -34), p(21, -39)], coat, 5.5); c.disc(22, -39.5, radius: 3, skin)
            case .points: limb([p(4, -42), p(24, -42)], coat, 5.5); c.disc(27, -42, radius: 3, skin)
            case .carries: limb([p(4, -42), p(10, -31), p(18, -31)], coat, 5.5); c.disc(19, -31, radius: 3, skin)
            case .stands:
                limb([p(5, -42), p(11, -32), p(7, -25)], coat, 5.5); c.disc(7, -24, radius: 3, skin)
                if !has { limb([p(-5, -42), p(-11, -32), p(-7, -25)], coat, 5.5) }
            }
            c.disc(1, -55, radius: 9, mask); c.fill(Path(roundedRect: CGRect(x: -1.5, y: -59, width: 11.5, height: 6), cornerRadius: 3), skin)
            c.disc(3, -56, radius: 1.3, black); c.disc(7.5, -56, radius: 1.3, black); c.box(2, -51, 6, 2, black, radius: 1)
        }
    }
    /// It looks to the left. `whole`: with its rotor
    func copter(_ paint: Paint, whole: Bool = true) {
        fill(Path { b in
            b.move(to: p(-34, -2)); b.addCurve(to: p(4, -18), control1: p(-32, -14), control2: p(-14, -18))
            b.addCurve(to: p(26, 0), control1: p(20, -18), control2: p(26, -8)); b.addCurve(to: p(-20, 12), control1: p(20, 12), control2: p(-6, 13))
            b.addCurve(to: p(-34, -2), control1: p(-30, 11), control2: p(-35, 4))
        }, paint)
        fill(Path { b in
            b.move(to: p(-32, -3)); b.addCurve(to: p(-10, -15), control1: p(-29, -11), control2: p(-20, -15)); b.addLine(to: p(-10, -1)); b.closeSubpath()
        }, .carGlass)
        shape([p(20, -8), p(74, -13), p(74, -8), p(24, 3)], paint); shape([p(68, -11), p(82, -27), p(84, -8)], cream)
        if whole { box(-44, -25, 86, 3, cream, radius: 1.5) } else { moved(0, -23, turned: 17) { $0.box(-13, -1.5, 34, 3, cream, radius: 1.5) } }
        box(-2, -23, 4, 7, cream); line(p(-26, 18), p(18, 18), cream, width: 2.6); line(p(-14, 11), p(-16, 18), cream, width: 2)
        line(p(8, 11), p(10, 18), cream, width: 2); disc(-5, 13, radius: 4, .headLight)
    }
    func crookMask(_ x: CGFloat, _ y: CGFloat, _ paint: Paint) {
        fill(Path { m in
            m.move(to: p(x - 13, y + 8)); m.addCurve(to: p(x, y - 22), control1: p(x - 15, y - 12), control2: p(x - 10, y - 22))
            m.addCurve(to: p(x + 13, y + 8), control1: p(x + 10, y - 22), control2: p(x + 15, y - 12))
        }, paint)
        for dx: CGFloat in [-5.5, 5.5] { fill(Path(ellipseIn: CGRect(x: x + dx - 4, y: y - 10, width: 8, height: 6.5)), black) }; box(x - 5, y, 10, 3, black, radius: 1.5)
    }
}

// MARK: Rides

extension GraphicsContext {
    func coast() {
        sky(); sun(w - 92, 104, radius: 44)
        moved(w * 0.36, 139, 0.72) { $0.city(0, 0, width: 330) }
        sea(140, 168); box(w - 132, 148, 70, 3.6, .glint, radius: 1.8); box(w - 112, 158, 38, 3.6, .glint, radius: 1.8)
        road(178); palm(30, 178, height: 74, lean: -8); palm(w - 24, 178, height: 96, lean: 9)
        car(w * 0.44, 171, scale: 1)
    }
    func night() {
        sky(.sky1, [(70, Paint(0x3F1D7C, 0x34176A)), (112, .sky2)])
        stars([(300, 22), (330, 50), (352, 14), (24, 92), (60, 84), (430, 66), (270, 66), (408, 20), (244, 26), (180, 92)])
        disc(388, 42, radius: 21, .headLight); disc(397, 36, radius: 18, .sky1)
        moved(-6, 161, 1.18) { $0.city(0, 0, width: 392, height: 0.78) }
        sea(160, 178)
        for (x, y, l, paint) in [(196, 167, 26, .neonC), (262, 171, 40, .neonA), (330, 166, 22, .neonB), (120, 172, 30, .neonC)] as [(CGFloat, CGFloat, CGFloat, Paint)] {
            box(x, y, l, 3, paint, radius: 1.5)
        }
        road(182); beam(300, 193); car(204, 175, scale: 1)
    }
    func boat() {
        sky(.dusk, [(34, .sky2), (76, .sky3)]); sun(96, 118, radius: 36)
        moved(268, 124, 0.52) { $0.city(0, 0, width: 330) }
        sea(124, 158); wave(196, [3, -4, 4, -3, 4, -4, 3], Paint(0x0E8F98, 0x083A50))
        box(60, 132, 74, 3.6, .glint, radius: 1.8); box(78, 142, 40, 3.6, .glint, radius: 1.8); box(20, 178, 44, 3.6, .glintSea, radius: 1.8)
        box(392, 170, 40, 3.6, .glintSea, radius: 1.8)
        gull(330, 40, 1.1); gull(362, 56, 0.8); gull(300, 62, 0.7)
        // the wake
        fill(Path { k in
            k.move(to: p(226, 184)); k.addQuadCurve(to: p(20, 206), control: p(110, 186)); k.addQuadCurve(to: p(60, 216), control: p(34, 214))
            k.addQuadCurve(to: p(250, 200), control: p(150, 212))
        }, .foam)
        for (x, y, r) in [(206, 178, 9), (190, 186, 12), (168, 184, 8), (150, 192, 10), (222, 188, 11)] as [(CGFloat, CGFloat, CGFloat)] { disc(x, y, radius: r, .foam) }
        moved(218, 192, 1.12, turned: -6) { b in
            b.fill(Path { s in
                s.move(to: p(0, -20)); s.addLine(to: p(112, -26)); s.addQuadCurve(to: p(70, 6), control: p(98, 2)); s.addLine(to: p(8, 6))
                s.addQuadCurve(to: p(0, -20), control: p(-2, -6))
            }, .cloth)
            b.fill(Path { s in s.move(to: p(1, -9)); s.addLine(to: p(98, -13)); s.addLine(to: p(92, -7)); s.addLine(to: p(2, -2)) }, .neonA)
            b.fill(Path { s in s.move(to: p(44, -23)); s.addLine(to: p(56, -39)); s.addLine(to: p(78, -37)); s.addLine(to: p(84, -25)) }, .carGlass)
            b.box(4, -31, 13, 13, .tyre, radius: 3); b.disc(36, -31, radius: 6, Paint(0x6A3F63, 0x6A3F63)); b.box(29, -26, 14, 7, .neonC, radius: 3)
        }
    }
    func beach() {
        sky(.dusk, [(30, .sky2), (70, .sky3)]); sun(330, 96, radius: 38)
        sea(108, 128); box(292, 116, 78, 3.6, .glint, radius: 1.8); box(312, 124, 40, 3.6, .glint, radius: 1.8)
        moved(120, 112, 0.7) { s in
            s.shape([p(-1, -21), p(-1, -3), p(-11, -3)], .cloth); s.shape([p(1, -17), p(1, -3), p(9, -3)], .cloth); s.box(-12, -2, 24, 5, .trunk, radius: 2.5)
        }
        wave(142, [3, -3, 3, -4, 3, -3], .foam); wave(147, [3, -3, 3, -4, 3, -3], .sand)
        // the hut of the lifeguards
        moved(196, 186) { s in
            for x: CGFloat in [4, 44] { s.box(x, -34, 5, 40, .trunk) }
            s.shape([p(-22, 6), p(-16, 6), p(8, -30), p(2, -30)], .trunk)
            s.box(-3, -38, 60, 6, .cloth); s.box(2, -70, 50, 34, .neonB, radius: 2); s.box(22, -62, 18, 26, .carGlass, radius: 2)
            s.shape([p(-6, -68), p(60, -68), p(50, -83), p(4, -83)], .neonA); s.box(7, -62, 9, 13, .cloth, radius: 1)
        }
        func umbrella(_ x: CGFloat, _ y: CGFloat, _ s: CGFloat, _ one: Paint) {
            moved(x, y, s, turned: 7) { u in
                u.box(-1.5, -52, 3, 54, .trunk)
                for i in 0..<4 {
                    u.fill(Path { k in
                        k.move(to: p(0, -66)); let a = -34 + 17 * CGFloat(i); k.addQuadCurve(to: p(a, -38), control: p(a * 0.86, -60)); k.addLine(to: p(a + 17, -38))
                        k.addQuadCurve(to: p(0, -66), control: p((a + 17) * 0.86, -60))
                    }, i % 2 == 0 ? one : .cloth)
                }
            }
        }
        shape([p(296, 200), p(352, 200), p(364, 209), p(302, 209)], .neonC); umbrella(318, 200, 1.05, .neonA)
        shape([p(66, 206), p(120, 206), p(112, 215), p(54, 215)], .neonB); umbrella(92, 206, 1.12, .neonC)
        disc(268, 206, radius: 7, .cloth)
        fill(Path { $0.addArc(center: p(268, 206), radius: 7, startAngle: .degrees(-40), endAngle: .degrees(60), clockwise: false); $0.addLine(to: p(268, 206)) }, .neonA)
        palm(420, 214, height: 128, lean: 15); palm(26, 210, height: 98, lean: -9)
    }
    func wetlands() {
        sky(Paint(0xFFC9A8, 0x3F1D7C), [(26, Paint(0xFFB59A, 0x6B2A8C)), (64, Paint(0xFFD9A0, 0xBC2A74)), (100, Paint(0xFFE9BE, 0xFF7A4D))]); sun(312, 112, radius: 46)
        let far = Paint(0x4E8C84, 0x1B0B33), near = Paint(0x0B5E5F, 0x10061F)
        for (x, r) in [(8, 20), (40, 26), (74, 18), (104, 23), (140, 16), (396, 22), (430, 27), (366, 15)] as [(CGFloat, CGFloat)] {
            disc(x, 128 - r * 0.25, radius: r, far)
        }
        box(0, 126, 160, 8, far); box(350, 126, 110, 8, far)
        wave(131, [1, -1, 1, -1, 1, -1], Paint(0x6FC6B4, 0x12707F)); wave(166, [-2, 2, -2, 2, -2, 2], Paint(0x3FA79C, 0x0B4A63))
        box(276, 140, 74, 3.6, .glint, radius: 1.8); box(292, 150, 44, 3.6, .glint, radius: 1.8); box(300, 159, 24, 3.2, .glint, radius: 1.6)
        // an airboat
        moved(168, 184) { b in
            b.fill(Path { k in k.move(to: p(-32, 1)); k.addQuadCurve(to: p(-92, 6), control: p(-62, 0)); k.addQuadCurve(to: p(-30, 8), control: p(-60, 10)) }, .foam)
            b.fill(Path { s in
                s.move(to: p(-34, -8)); s.addLine(to: p(62, -8)); s.addQuadCurve(to: p(74, -14), control: p(70, -9)); s.addQuadCurve(to: p(58, 7), control: p(72, 4))
                s.addLine(to: p(-30, 7))
            }, .cloth)
            b.box(-33, -5, 98, 4, .neonC)
            b.stroke(Path(ellipseIn: CGRect(x: -46, y: -62, width: 26, height: 54)), with: .style(Paint.trunk), lineWidth: 3)
            for y: CGFloat in [-48, -35, -22] { b.line(p(-45, y), p(-21, y), .trunk, width: 1.6) }
            b.line(p(-33, -60), p(-33, -10), .trunk, width: 3); b.line(p(-20, -35), p(2, -20), .trunk, width: 3); b.box(-6, -24, 14, 17, .trunk, radius: 2)
            b.box(10, -30, 20, 5, .neonA, radius: 2); b.box(10, -30, 5, 22, .neonA, radius: 2); b.disc(22, -45, radius: 6.5, Paint(0x8A5A44, 0x8A5A44))
            b.box(15, -39, 14, 14, .neonB, radius: 4); b.shape([p(13, -48), p(33, -48), p(28, -53), p(18, -53)], .cloth)
        }
        // reeds in front, and a heron
        func reeds(_ x: CGFloat, _ y: CGFloat, _ s: CGFloat) {
            for (i, k) in [(-16, 34, -12), (-9, 48, -7), (-2, 60, -2), (5, 52, 5), (12, 40, 11), (19, 28, 15)].enumerated() {
                let (dx, high, lean) = (CGFloat(k.0) * s, CGFloat(k.1) * s, CGFloat(k.2) * s)
                stroke(Path { r in
                    r.move(to: p(x + dx, y)); r.addQuadCurve(to: p(x + dx + lean, y - high), control: p(x + dx, y - high * 0.6))
                }, with: .style(near), style: StrokeStyle(lineWidth: 3.2 * s, lineCap: .round))
                if i % 2 == 0 { moved(x + dx + lean, y - high, s, turned: Double(lean) * 1.4) { $0.box(-3, -4, 6, 17, .trunk, radius: 3) } }
            }
        }
        reeds(34, 224, 1.25); reeds(82, 226, 0.9); reeds(414, 224, 1.35); reeds(368, 226, 0.85)
        moved(334, 206, 1.05) { b in
            b.line(p(-2, 0), p(-2, -24), .trunk, width: 1.8); b.line(p(4, 0), p(3, -24), .trunk, width: 1.8)
            b.fill(Path(ellipseIn: CGRect(x: -15, y: -38, width: 30, height: 16)), .cloth)
            b.stroke(Path { n in
                n.move(to: p(-11, -32)); n.addCurve(to: p(-17, -58), control1: p(-24, -40), control2: p(-8, -48))
            }, with: .style(Paint.cloth), style: StrokeStyle(lineWidth: 4, lineCap: .round))
            b.disc(-17, -58, radius: 4, .cloth); b.shape([p(-20, -60), p(-20, -56), p(-33, -56)], .neonC)
        }
    }
    func bridge() {
        sky(); sun(118, 116, radius: 34)
        moved(300, 134, 0.42) { $0.city(0, 0, width: 330) }
        sea(134, 172); box(84, 142, 68, 3.6, .glint, radius: 1.8); box(100, 152, 38, 3.6, .glint, radius: 1.8)
        // an island behind it
        fill(Path(ellipseIn: CGRect(x: 372, y: 126, width: 96, height: 22)), .sand); palm(402, 136, height: 48, lean: -5, scale: 0.6)
        palm(430, 135, height: 40, lean: 6, scale: 0.6)
        // the arches
        let deck: CGFloat = 150
        for i in 0..<7 {
            let x = CGFloat(i) * 76 - 20
            box(x - 7, deck, 14, 60, .shellEdge)
            fill(Path { a in
                a.move(to: p(x + 7, deck + 7)); a.addLine(to: p(x + 69, deck + 7)); a.addLine(to: p(x + 69, deck + 34))
                a.addQuadCurve(to: p(x + 7, deck + 34), control: p(x + 38, deck - 8))
            }, .shellEdge)
        }
        box(0, deck, w, 11, .shell); box(0, deck + 8, w, 4, .shellEdge); box(0, deck - 9, w, 2.5, .shell)
        for x in stride(from: 4.0, to: 452, by: 19) { box(x, deck - 9, 2.5, 10, .shell) }
        moved(258, deck - 27, 0.86) { $0.car(0, 0, scale: 1) }
        moved(98, deck - 1, 0.86) { t in
            t.box(0, -42, 66, 34, .cloth, radius: 3); t.box(0, -28, 66, 6, .neonA); t.box(68, -32, 26, 24, .neonC, radius: 4)
            t.box(79, -28, 12, 10, .carGlass, radius: 2); for x: CGFloat in [14, 50, 82] { t.disc(x, -7, radius: 7, .tyre); t.disc(x, -7, radius: 3, .rim) }
        }
        for (x, y, l) in [(30, 196, 46), (166, 204, 60), (306, 194, 40), (392, 206, 50)] as [(CGFloat, CGFloat, CGFloat)] { box(x, y, l, 3.6, .glintSea, radius: 1.8) }
        gull(222, 88, 0.8); gull(248, 76, 1)
    }
    func hotels() {
        sky(.sky1, [(34, .dusk), (84, .sky2), (124, .sky3)]); stars([(300, 14), (340, 26), (262, 22), (418, 12), (386, 34)])
        moved(30, 180, 0.86) { $0.roundHotel(0, 0, width: 132, height: 78, House(1)) }
        moved(186, 180, 0.94) { $0.steppedHotel(0, 0, width: 124, height: 92, House(0)) }
        moved(322, 180, 1.1) { $0.towerHotel(0, 0, width: 66, height: 128, House(2)) }
        moved(404, 180, 0.8) { $0.roundHotel(0, 0, width: 118, height: 90, House(0)) }
        box(0, 176, w, 9, .pavement); road(184)
        palm(16, 182, height: 82, lean: -8); palm(158, 182, height: 74, lean: 6); palm(312, 182, height: 78, lean: -7)
        for (x, l, paint) in [(60, 60, .neonB), (214, 70, .neonA), (340, 40, .neonC)] as [(CGFloat, CGFloat, Paint)] {
            fill(Path(roundedRect: CGRect(x: x, y: 190, width: l, height: 3), cornerRadius: 1.5), with: .style(paint.opacity(0.7)))
        }
        beam(236, 197); car(140, 179, scale: 1)
    }
    func storm() {
        sky(Paint(0x1D1838, 0x1D1838), [(62, Paint(0x2C2552, 0x2C2552)), (108, Paint(0x443A74, 0x443A74))])
        shape([p(352, 40), p(330, 88), p(346, 88), p(328, 132), p(372, 78), p(354, 78), p(374, 40)], .headLight)
        for (x, y, s, paint) in [(276, 34, 1.0, Paint(0x5B4F8C, 0x5B4F8C)), (366, 30, 1.0, Paint(0x4B4078, 0x4B4078)), (320, 22, 1.2, Paint(0x6D60A0, 0x6D60A0)),
                (232, 18, 0.7, Paint(0x4B4078, 0x4B4078))] as [(CGFloat, CGFloat, CGFloat, Paint)] {
            cloud(x, y, s, paint)
        }
        moved(96, 148, 0.58) { $0.city(0, 0, width: 330) }
        wave(144, [5, -5, 6, -5, 5, -6, 5], .sea1); wave(162, [-6, 6, -5, 6, -6, 5], .sea2)
        for (x, y) in [(60, 150), (178, 158), (300, 151), (404, 157)] as [(CGFloat, CGFloat)] { box(x, y, 34, 3, .foam, radius: 1.5) }
        road(180); palm(28, 182, height: 72, lean: 30); palm(408, 182, height: 104, lean: 42)
        beam(290, 191); car(194, 173, scale: 1)
        for i in 0..<46 {
            let x = CGFloat((i * 97) % 470), y = CGFloat((i * 61) % 210) + 4
            stroke(Path { $0.addLines([p(x, y), p(x - 6, y + 15)]) }, with: .style(Paint.onRoad.opacity(0.34)), style: StrokeStyle(lineWidth: 1.6, lineCap: .round))
        }
        for (x, l) in [(120, 34), (214, 60), (330, 26)] as [(CGFloat, CGFloat)] {
            fill(Path(ellipseIn: CGRect(x: x, y: 209, width: l, height: 5)), with: .style(Paint.onRoad.opacity(0.18)))
        }
    }
    func pier() {
        sky(.sky1, [(66, .dusk), (114, .sky2)]); stars([(246, 20), (30, 88), (70, 96), (432, 16), (222, 60), (440, 96), (196, 26)])
        func burst(_ x: CGFloat, _ y: CGFloat, _ r: CGFloat, _ paint: Paint) {
            for i in 0..<12 {
                let a = Double(i) * .pi / 6, d = p(CGFloat(cos(a)), CGFloat(sin(a)))
                line(p(x + d.x * r * 0.38, y + d.y * r * 0.38), p(x + d.x * r, y + d.y * r), paint, width: 2.6)
                disc(x + d.x * r * 1.2, y + d.y * r * 1.2, radius: 1.5, paint)
            }
        }
        burst(276, 40, 21, .neonA); burst(420, 52, 17, .neonB); burst(228, 88, 12, .neonC)
        moved(6, 152, 0.6) { $0.city(0, 0, width: 330) }
        sea(152, 180)
        // the wheel
        let m = p(344, 92), r: CGFloat = 54
        shape([p(m.x - 3, m.y), p(m.x + 3, m.y), p(m.x + 34, 160), p(m.x + 27, 160)], .shellEdge)
        shape([p(m.x - 3, m.y), p(m.x + 3, m.y), p(m.x - 27, 160), p(m.x - 34, 160)], .shellEdge)
        stroke(Path(ellipseIn: CGRect(x: m.x - r, y: m.y - r, width: 2 * r, height: 2 * r)), with: .style(Paint.neonA), lineWidth: 4)
        stroke(Path(ellipseIn: CGRect(x: m.x - r + 9, y: m.y - r + 9, width: 2 * r - 18, height: 2 * r - 18)), with: .style(Paint.neonC), lineWidth: 1.6)
        for i in 0..<10 {
            let a = Double(i) * .pi / 5 + 0.2, e = p(m.x + r * CGFloat(cos(a)), m.y + r * CGFloat(sin(a)))
            line(m, e, .shellEdge, width: 1.6)
            box(e.x - 6, e.y + 1, 12, 9, [.neonB, .neonC, .neonA][i % 3], radius: 3); box(e.x - 7.5, e.y - 1, 15, 3, .shell, radius: 1.5)
        }
        disc(m.x, m.y, radius: 7, .headLight)
        // the pier with its stalls
        for x in stride(from: 196.0, to: 452, by: 28) { box(x, 164, 5, 34, .trunk) }
        box(186, 158, 270, 8, .houseLine); box(186, 164, 270, 3, .trunk)
        for (x, a) in [(204, Paint.neonB), (244, .neonA), (412, .neonC)] as [(CGFloat, Paint)] {
            box(x, 138, 30, 20, .house, radius: 2); box(x + 5, 145, 20, 9, .housePaneLit, radius: 1)
            for i in 0..<4 { box(x - 3 + CGFloat(i) * 9, 131, 9, 9, i % 2 == 0 ? a : .cloth, radius: 2) }
        }
        for (x, y, l, paint) in [(300, 188, 60, .neonA), (322, 196, 44, .neonC), (212, 192, 30, .neonB), (416, 190, 28, .neonC), (60, 172, 40, .glintSea),
                (120, 198, 54, .glintSea), (330, 206, 26, .neonA)] as [(CGFloat, CGFloat, CGFloat, Paint)] {
            box(x, y, l, 3.4, paint, radius: 1.7)
        }
    }
}

// MARK: Heists

extension GraphicsContext {
    func bank() {
        sky(); sun(30, 122, radius: 30); moved(12, 160, 0.5) { $0.city(0, 0, width: 330) }
        box(0, 158, 452, 64, .pavement); box(0, 184, 452, 38, .road); line(p(8, 206), p(452, 206), .roadDash, width: 3.5, dash: [16, 15])
        // the bank
        let wall = flat(0xFFF1D6), low = flat(0xE8C9A8)
        shape([p(176, 88), p(262, 52), p(348, 88)], wall); shape([p(196, 85), p(262, 58), p(328, 85)], low); disc(262, 76, radius: 8, gold)
        words("$", 262, 76, 11, Color(red: 0.35, green: 0.2, blue: 0.1))
        box(172, 88, 180, 14, wall); words("B A N K", 262, 95, 11, Color(red: 0.23, green: 0.1, blue: 0.35)); box(180, 102, 164, 54, low)
        for x: CGFloat in [184, 212, 296, 324] { box(x, 102, 16, 54, wall); box(x - 2, 102, 20, 4, cream); box(x - 2, 152, 20, 5, cream) }
        box(240, 112, 44, 44, plum); box(262, 114, 1.5, 42, gold); light([p(240, 156), p(284, 156), p(330, 182), p(214, 182)], .yellow, p(262, 150), p(262, 184), 0.5)
        box(166, 156, 192, 5, wall); box(158, 161, 208, 5, low); box(150, 166, 224, 5, wall)
        // the van and those who come out
        moved(356, 199) { v in
            v.box(0, -52, 84, 42, teal, radius: 6); v.box(0, -28, 84, 7, pink); v.box(-7, -50, 8, 38, flat(0x17A9AE), radius: 2); v.box(1, -47, 22, 34, black, radius: 2)
            v.box(62, -46, 20, 16, .carGlass, radius: 3); for x: CGFloat in [20, 66] { v.disc(x, -9, radius: 9, .tyre); v.disc(x, -9, radius: 3.8, .rim) }
        }
        crook(318, 196, 0.88, pink, orange, .runs, bag: true); crook(258, 184, 0.8, teal, cream, .runs, bag: true)
        notes(0.8, [(228, 178, 20), (210, 160, -30), (284, 172, 45), (296, 140, -15), (196, 188, 10), (240, 198, -20), (330, 128, 30)])
        palm(424, 160, height: 92, lean: 9); palm(146, 164, height: 58, lean: -6)
    }
    func fuel() {
        sky(.sky1, [(80, .dusk), (120, .sky2)]); stars([(300, 14), (24, 92), (420, 24), (340, 40), (120, 96), (262, 34), (440, 70), (190, 88)])
        box(0, 168, 452, 54, .road); fill(Path(ellipseIn: CGRect(x: 20, y: 172, width: 270, height: 26)), with: .style(Paint.neonC.opacity(0.18)))
        // the shop
        box(296, 112, 156, 62, .wallA); box(296, 104, 156, 12, .neonA); words("24/7", 334, 110, 9, .white); box(306, 126, 84, 36, .paneLit)
        box(400, 124, 34, 50, .paneLit); box(416, 124, 2, 50, .wallA)
        for x in stride(from: 312.0, to: 384, by: 14) { box(x, 146, 9, 16, [pink, teal, orange][Int(x) % 3], radius: 1) }; box(306, 143, 84, 2.5, .wallA)
        // the roof over the pumps, and its sign
        light([p(48, 108), p(262, 108), p(292, 184), p(20, 184)], .yellow, p(155, 108), p(155, 186), 0.34)
        for x: CGFloat in [70, 232] { box(x, 108, 9, 66, .shellEdge) }
        box(36, 90, 238, 18, .shell, radius: 3); box(36, 103, 238, 5, .neonB); words("GAS", 74, 98, 13, Color(red: 1, green: 0.36, blue: 0.61))
        for x: CGFloat in [112, 184] {
            box(x, 134, 24, 40, red, radius: 3); box(x + 4, 139, 16, 11, cream, radius: 1.5); box(x + 6, 142, 9, 2.4, plum)
            stroke(Path { h in
                h.move(to: p(x + 24, 144)); h.addCurve(to: p(x + 24, 168), control1: p(x + 38, 146), control2: p(x + 36, 172))
            }, with: .style(black), lineWidth: 2.4)
            box(x - 3, 172, 30, 5, .shellEdge, radius: 2)
        }
        // the car waits with its lights on
        coupe(26, 181, 1.02, pink, flat(0xC93A78)); light([p(126, 196), p(218, 188), p(218, 214), p(126, 201)], warm, p(126, 198), p(218, 200))
        crook(282, 206, 1.0, teal, cream, .runs, flipped: true, bag: true); crook(392, 178, 0.86, pink, orange, .points, flipped: true)
        notes(0.8, [(312, 186, 24), (334, 196, -20), (350, 180, 50), (366, 200, 12), (300, 160, -40)])
    }
    func chase() {
        sky(); sun(388, 104, radius: 40); moved(150, 138, 0.6) { $0.city(0, 0, width: 330) }
        wave(138, [2, -2, 2, -2, 2, -2, 2], .sea1); wave(160, [-3, 3, -3, 3, -3, 3, -3], .sea2); box(352, 146, 70, 3.6, .glint, radius: 1.8)
        box(24, 150, 44, 3.6, .glintSea, radius: 1.8)
        box(0, 170, 452, 5, .sand); road(174); palm(214, 175, height: 76, lean: 8); palm(438, 175, height: 90, lean: 8)
        for (x, y, l) in [(6, 184, 34), (150, 180, 30), (128, 212, 40), (420, 186, 28)] as [(CGFloat, CGFloat, CGFloat)] { box(x, y, l, 2.4, cream, radius: 1.2) }
        glow(64, 168, 40, .red, 0.55); glow(78, 168, 40, .blue, 0.5); coupe(16, 171, 1.1, black, flat(0x2B1C44), police: true)
        coupe(282, 168, 1.18, orange, flat(0xC9572A))
        moved(341, 170) { c in
            c.disc(0, -5, radius: 6, pink); c.box(-1, -8, 8, 4, skin, radius: 2); c.line(p(-4, 2), p(-20, -6), cream, width: 5); c.disc(-22, -7, radius: 3, skin)
        }
        for (x, y, a, s) in [(302, 158, -20, 1), (280, 146, 30, 1.05), (258, 160, 70, 0.9), (238, 140, 10, 1), (222, 162, -35, 0.95), (196, 148, 50, 0.9),
                (178, 166, 15, 0.85), (252, 124, -60, 0.8), (158, 154, -10, 0.8)] as [(CGFloat, CGFloat, Double, CGFloat)] {
            note(x, y, a, s)
        }
    }
    func pair() {
        sky(.dusk, [(30, .sky2), (74, .sky3)]); sun(300, 128, radius: 58)
        wave(136, [2, -2, 2, -2, 2, -2], .sea1); wave(158, [-2, 2, -2, 2, -2, 2], .sea2)
        for (x, y, l) in [(262, 144, 78), (278, 153, 46), (290, 163, 24)] as [(CGFloat, CGFloat, CGFloat)] { box(x, y, l, 3.6, .glint, radius: 1.8) }
        wave(178, [4, -3, 4, -4, 3, -4], .sand); palm(36, 208, height: 88, lean: -8); palm(430, 206, height: 124, lean: 12)
        // the car from behind, and the two of them on it
        moved(300, 212, 1.32) { c in
            c.fill(Path(roundedRect: CGRect(x: -36, y: -4, width: 72, height: 8), cornerRadius: 4), with: .style(Paint.tyre.opacity(0.35)))
            for x: CGFloat in [-29, 17] { c.box(x, -13, 12, 14, .tyre, radius: 3) }
            c.box(-33, -29, 66, 21, pink, radius: 7); c.box(-33, -17, 66, 10, flat(0xC93A78), radius: 4)
            for x: CGFloat in [-30, 16] { c.box(x, -25, 14, 5.5, .rearLight, radius: 2.7) }; c.box(-9, -22, 18, 7, cream, radius: 1.6)
        }
        func sits(_ x: CGFloat, _ hair: Paint, _ coat: Paint, _ tone: Paint, long: Bool, hat: Bool) {
            moved(x, 176, 1.28) { b in
                b.fill(Path(roundedRect: CGRect(x: -9, y: -25, width: 18, height: 27), cornerRadius: 7), coat); b.box(-3, -31, 6, 8, tone)
                b.disc(0, -36, radius: 8, hair)
                if long { b.fill(Path(roundedRect: CGRect(x: -8, y: -37, width: 16, height: 20), cornerRadius: 6), hair) }
                if hat {
                    b.fill(Path(ellipseIn: CGRect(x: -15, y: -42, width: 30, height: 7)), cream)
                    b.fill(Path(roundedRect: CGRect(x: -8, y: -50, width: 16, height: 11), cornerRadius: 4), cream); b.box(-8, -43, 16, 2.6, pink)
                }
            }
        }
        sits(283, flat(0x3B2030), teal, skin2, long: false, hat: true); sits(313, flat(0x7A2E3E), cream, skin, long: true, hat: false)
        stroke(Path { a in
            a.move(to: p(276, 152)); a.addQuadCurve(to: p(322, 154), control: p(299, 166))
        }, with: .style(teal), style: StrokeStyle(lineWidth: 6.5, lineCap: .round))
        disc(323, 154, radius: 3.6, skin2)
        bag(214, 212, 1.15); bag(240, 215, 0.95); notes(0.9, [(190, 209, 12), (256, 217, -14), (372, 212, 24)])
    }
    func vault() {
        let back = flat(0x2B1C52), wallLow = flat(0x221544), steel = flat(0xB9A8D9), steelLow = flat(0x8570B5), dark = flat(0x5C4793)
        box(0, 0, 452, 222, back); for x in stride(from: 0.0, to: 452, by: 56) { box(x, 0, 1.6, 178, wallLow) }
        for y: CGFloat in [44, 90, 136] { box(0, y, 452, 1.6, wallLow) }; box(0, 178, 452, 44, wallLow)
        var room = self; room.translateBy(x: 60, y: 22); room.scaleBy(x: 0.86, y: 0.86)
        // the opening, gold behind it
        room.disc(262, 104, radius: 82, steelLow); room.disc(262, 104, radius: 70, flat(0x120828)); room.glow(262, 134, 84, Color(red: 1, green: 0.8, blue: 0.3), 0.75)
        var hole = room; hole.clip(to: Path(ellipseIn: CGRect(x: 192, y: 34, width: 140, height: 140)))
        for (row, n) in [(0, 6), (1, 5), (2, 4), (3, 2)] {
            for i in 0..<n {
                let x = 262 - CGFloat(n) * 12 + CGFloat(i) * 24, y = 156 - CGFloat(row) * 12
                hole.shape([p(x + 3, y - 10), p(x + 19, y - 10), p(x + 22, y), p(x, y)], gold); hole.box(x + 4, y - 10, 14, 2.4, flat(0xFFE9AE))
            }
        }
        for i in 0..<4 { hole.bundle(196 + CGFloat(i % 2) * 4, 149 - CGFloat(i) * 8); hole.bundle(306 - CGFloat(i % 2) * 4, 149 - CGFloat(i) * 8) }
        // the door stands open
        room.moved(382, 104) { d in
            d.fill(Path(ellipseIn: CGRect(x: -50, y: -80, width: 104, height: 160)), steelLow)
            d.fill(Path(ellipseIn: CGRect(x: -56, y: -78, width: 100, height: 156)), steel)
            d.stroke(Path(ellipseIn: CGRect(x: -46, y: -64, width: 80, height: 128)), with: .style(dark), lineWidth: 3)
            for i in 0..<10 { let a = Double(i) * .pi / 5; d.disc(-6 + 34 * CGFloat(cos(a)), 56 * CGFloat(sin(a)), radius: 3.2, dark) }
            for i in 0..<3 {
                let a = Double(i) * .pi / 3 + 0.3
                d.line(p(-6 - 20 * CGFloat(cos(a)), -26 * CGFloat(sin(a))), p(-6 + 20 * CGFloat(cos(a)), 26 * CGFloat(sin(a))), plum, width: 4.5)
            }
            d.disc(-6, 0, radius: 7, gold)
        }
        light([p(112, 158), p(246, 98), p(276, 172)], warm, p(112, 158), p(250, 134), 0.6)
        crook(86, 206, 1.12, pink, teal, .points); crook(166, 210, 1.06, teal, orange, .carries, flipped: true, bag: true)
        bag(238, 208, 1.0); notes(0.9, [(268, 204, 12), (292, 212, -22), (318, 202, 34), (206, 214, 10)])
    }
    func truck() {
        sky(.sky1, [(64, .dusk), (112, .sky2)]); stars([(248, 18), (20, 96), (60, 82), (120, 92), (440, 110), (300, 88)])
        moved(-4, 170, 0.86) { $0.city(0, 0, width: 540, height: 0.8) }
        box(0, 168, 452, 6, .pavement); road(174)
        light([p(352, 58), p(360, 58), p(330, 206), p(196, 206)], Color(red: 1, green: 0.97, blue: 0.85), p(354, 58), p(270, 206), 0.62)
        // the helicopter
        moved(358, 44, 1.0) { $0.copter(blue) }
        // the truck
        moved(196, 206) { t in
            t.box(0, -66, 98, 54, flat(0xC9BBE6), radius: 4); t.box(0, -30, 98, 18, flat(0xA594CC), radius: 3); t.box(28, -58, 58, 12, plum, radius: 2)
            t.box(98, -52, 34, 40, flat(0xC9BBE6), radius: 5); t.box(108, -47, 20, 15, .carGlass, radius: 3); t.box(-14, -64, 14, 50, flat(0x8F7DBB), radius: 2)
            t.box(2, -62, 18, 46, black, radius: 1)
            for x: CGFloat in [28, 108] { t.disc(x, -9, radius: 10, .tyre); t.disc(x, -9, radius: 4.2, .rim) }
        }
        words("CASH", 253, 154, 9, Color(red: 1, green: 0.79, blue: 0.29))
        coupe(6, 180, 1.0, teal, flat(0x1FA9A4)); crook(148, 210, 0.98, pink, orange, .runs, flipped: true, bag: true)
        crook(184, 208, 0.9, teal, cream, .stands, flipped: true, bag: true)
        notes(0.8, [(166, 196, 24), (120, 206, -20), (196, 214, 12), (210, 196, 60)])
    }
    func jewels() {
        sky(.sky1, [(84, .dusk), (124, .sky2)]); stars([(300, 16), (420, 30), (20, 92), (96, 96), (436, 84), (350, 26), (262, 20)]); disc(404, 44, radius: 17, .headLight)
        disc(411, 39, radius: 14.5, .sky1)
        box(0, 184, 452, 38, .pavement); box(0, 206, 452, 16, .road)
        let shopWall = flat(0x5C3698), trim = flat(0xFF5FA8)
        box(128, 96, 236, 92, shopWall); shape([p(118, 96), p(374, 96), p(362, 82), p(130, 82)], trim)
        words("JEWELS", 246, 70, 21, Color(red: 0.24, green: 0.92, blue: 0.87), glows: true)
        for i in 0..<11 {
            fill(Path { a in
                a.addArc(center: p(130 + CGFloat(i) * 23.2, 96), radius: 11.6, startAngle: .degrees(0), endAngle: .degrees(180), clockwise: false)
            }, i % 2 == 0 ? trim : cream)
        }
        // the broken window
        box(144, 116, 134, 58, .paneLit); box(144, 160, 134, 14, plum)
        for (x, paint) in [(158, teal), (180, pink), (252, gold), (268, teal)] as [(CGFloat, Paint)] {
            box(x - 6, 148, 12, 12, cream, radius: 3); shape([p(x - 5, 140), p(x + 5, 140), p(x + 7, 144), p(x, 152), p(x - 7, 144)], paint)
            shape([p(x - 5, 140), p(x + 5, 140), p(x + 2, 144), p(x - 2, 144)], cream)
        }
        shape([p(196, 116), p(206, 128), p(198, 138), p(212, 146), p(208, 160), p(226, 152), p(236, 162), p(236, 146), p(246, 138), p(234, 130), p(238, 116),
            p(226, 124), p(218, 116), p(210, 122)], flat(0x120828))
        box(144, 114, 134, 3, cream); box(144, 172, 134, 4, cream); box(142, 114, 3, 62, cream); box(277, 114, 3, 62, cream); box(300, 116, 44, 72, .paneLit)
        box(304, 120, 36, 64, plum); disc(334, 152, radius: 2.4, gold)
        glow(290, 104, 44, .red, 0.75); box(285, 99, 10, 9, red, radius: 3)
        crook(222, 208, 1.06, teal, orange, .carries, bag: true); crook(312, 210, 1.02, pink, cream, .runs, bag: true)
        func gem(_ x: CGFloat, _ y: CGFloat, _ s: CGFloat, _ paint: Paint) {
            moved(x, y, s) { $0.shape([p(-5, -4), p(5, -4), p(8, 0), p(0, 8), p(-8, 0)], paint); $0.shape([p(-5, -4), p(5, -4), p(2, 0), p(-2, 0)], cream) }
        }
        gem(262, 196, 0.9, teal); gem(280, 206, 0.7, pink); gem(182, 200, 0.8, gold); gem(158, 208, 0.7, teal); gem(350, 202, 0.8, pink)
        coupe(6, 187, 0.98, pink, flat(0xC93A78)); palm(424, 186, height: 88, lean: 9)
    }
    func casino() {
        sky(.sky1, [(70, .dusk), (118, .sky2)]); stars([(20, 90), (440, 14), (60, 98), (300, 12), (120, 90), (424, 74)])
        for (x, a) in [(180, -16), (330, 14), (400, 26)] as [(CGFloat, CGFloat)] {
            light([p(x - 3, 120), p(x + 3, 120), p(x + a * 5 + 16, 0), p(x + a * 5 - 16, 0)], warm, p(x, 120), p(x + a * 5, 0), 0.4)
        }
        moved(-8, 172, 0.7) { $0.city(0, 0, width: 260, height: 0.9) }; box(0, 170, 452, 8, .pavement); road(176)
        let wall = flat(0x742F88), wall2 = flat(0x5C2A78)
        box(176, 98, 230, 76, wall); box(196, 74, 190, 26, wall2); box(236, 48, 110, 28, wall)
        for x in stride(from: 184.0, to: 400, by: 24) { box(x, 108, 14, 18, .paneLit, radius: 2) }
        for (y, x, l) in [(98, 176, 230), (74, 196, 190), (48, 236, 110)] as [(CGFloat, CGFloat, CGFloat)] { neon(p(x + 3, y), p(x + l - 3, y), .neonA, width: 3) }
        words("CASINO", 291, 87, 20, Color(red: 1, green: 0.79, blue: 0.29), glows: true)
        fill(Path { s in
            for i in 0..<10 {
                let a = Double(i) * .pi / 5 - .pi / 2, r: CGFloat = i % 2 == 0 ? 19 : 8, q = p(291 + r * CGFloat(cos(a)), 34 + r * CGFloat(sin(a)))
                if i == 0 { s.move(to: q) } else { s.addLine(to: q) }
            }
        }, gold)
        for (x, t) in [(252, "7"), (270, "7"), (312, "7"), (330, "7")] as [(CGFloat, String)] {
            box(x - 7, 54, 14, 17, cream, radius: 2); words(t, x, 62.5, 13, Color(red: 0.9, green: 0.2, blue: 0.4))
        }
        box(262, 130, 58, 44, .paneLit); box(290, 130, 2, 44, wall); shape([p(250, 130), p(332, 130), p(322, 120), p(260, 120)], teal)
        fill(Path { r in r.addLines([p(268, 174), p(314, 174), p(334, 190), p(248, 190)]); r.closeSubpath() }, red)
        for x in stride(from: 254.0, to: 332, by: 9) { disc(x, 131.5, radius: 2, gold) }
        func dice(_ x: CGFloat, _ y: CGFloat, _ a: Double, _ dots: [(CGFloat, CGFloat)]) {
            moved(x, y, 1, turned: a) { d in d.box(-9, -9, 18, 18, cream, radius: 4); for q in dots { d.disc(q.0, q.1, radius: 2, plum) } }
        }
        coupe(338, 182, 1.06, gold, flat(0xC98F1E)); crook(300, 210, 1.04, pink, cream, .runs, bag: true); crook(232, 208, 1.0, teal, orange, .runs, bag: true)
        dice(150, 206, 14, [(-4, -4), (4, 4), (0, 0)]); dice(174, 212, -12, [(-4, -4), (4, 4), (-4, 4), (4, -4)])
        for (x, paint) in [(120, pink), (106, teal), (92, gold)] as [(CGFloat, Paint)] { disc(x, 211, radius: 6.5, paint); disc(x, 211, radius: 3.4, cream) }
        notes(0.8, [(204, 196, 24), (188, 184, -30), (262, 204, 40), (320, 196, 12)])
    }
    func plan() {
        box(0, 0, 452, 222, flat(0x2B1C52)); for x in stride(from: 0.0, to: 452, by: 38) { box(x, 0, 19, 222, flat(0x302058)) }
        glow(300, 40, 190, Color(red: 1, green: 0.85, blue: 0.5), 0.5)
        // the board
        var board = self; board.translateBy(x: 74, y: 42); board.scaleBy(x: 0.83, y: 0.83)
        board.box(164, 24, 270, 132, flat(0x8A5A44), radius: 4); board.box(170, 30, 258, 120, flat(0xD9A46A), radius: 2)
        board.moved(238, 92, 1, turned: -3) { m in
            m.box(-52, -44, 104, 84, cream, radius: 2)
            m.fill(Path { s in
                s.move(to: p(-50, 12)); s.addCurve(to: p(50, 6), control1: p(-20, -8), control2: p(20, 26)); s.addLine(to: p(50, 38)); s.addLine(to: p(-50, 38))
            }, teal)
            for x: CGFloat in [-34, -6, 24] { m.line(p(x, -42), p(x + 4, 8), flat(0xE5CDB8), width: 2.4) }
            for y: CGFloat in [-28, -10] { m.line(p(-50, y), p(50, y + 4), flat(0xE5CDB8), width: 2.4) }
            m.stroke(Path { r in
                r.addLines([p(-38, -30), p(-8, -26), p(-4, -8), p(26, -5), p(34, 16)])
            }, with: .style(red), style: StrokeStyle(lineWidth: 2.6, lineCap: .round, dash: [5, 5]))
            m.line(p(29, 11), p(39, 21), red, width: 3); m.line(p(39, 11), p(29, 21), red, width: 3)
        }
        func photo(_ x: CGFloat, _ y: CGFloat, _ a: Double, draw: (GraphicsContext) -> Void) {
            board.moved(x, y, 1, turned: a) { f in
                f.box(-19, -22, 38, 44, cream, radius: 1.5); f.box(-15.5, -18.5, 31, 29, flat(0x5C3698)); draw(f); f.disc(0, -21, radius: 2.8, red)
            }
        }
        photo(326, 62, 5) { f in
            f.disc(0, -2, radius: 8, pink); f.box(-6, -5, 12, 5, skin, radius: 2.5); f.disc(-2.5, -2.6, radius: 1.2, black); f.disc(2.5, -2.6, radius: 1.2, black)
        }
        photo(378, 58, -6) { f in
            f.disc(0, -2, radius: 8, teal); f.box(-6, -5, 12, 5, skin2, radius: 2.5); f.disc(-2.5, -2.6, radius: 1.2, black); f.disc(2.5, -2.6, radius: 1.2, black)
        }
        photo(334, 120, -4) { f in
            f.shape([p(-12, -5), p(0, -14), p(12, -5)], cream); f.box(-12, -4, 24, 12, cream); for x: CGFloat in [-9, -2, 5] { f.box(x, -2, 3.4, 10, flat(0xB9A2F5)) }
        }
        photo(388, 118, 7) { f in f.coupe(-14, -7, 0.28, orange, flat(0xC9572A)) }
        for (a, b) in [((326, 41), (276, 60)), ((378, 37), (326, 41)), ((334, 99), (274, 106)), ((388, 97), (334, 99))] as [((CGFloat, CGFloat), (CGFloat, CGFloat))] {
            board.line(p(a.0, a.1), p(b.0, b.1), red, width: 1.8)
        }
        // the lamp, and the table with what they need
        line(p(300, 0), p(300, 12), black, width: 2.4); shape([p(290, 10), p(310, 10), p(324, 24), p(276, 24)], pink)
        fill(Path(ellipseIn: CGRect(x: 288, y: 20, width: 24, height: 9)), .headLight)
        shape([p(0, 178), p(452, 178), p(452, 222), p(0, 222)], flat(0x6A3F63)); box(0, 176, 452, 6, flat(0x8A5A7E))
        for (x, n) in [(196, 4), (222, 6), (248, 3)] { for i in 0..<n { bundle(CGFloat(x) + CGFloat(i % 2) * 2, 188 - CGFloat(i) * 8) } }
        bag(62, 206, 1.5); crookMask(126, 190, pink); crookMask(158, 194, teal)
        moved(318, 198, 1, turned: -4) { s in
            s.box(-24, -9, 48, 22, cream, radius: 1.5); for y: CGFloat in [-4, 1, 6] { s.box(-18, y, y > 5 ? 22 : 34, 1.8, flat(0xB9A2F5)) }
        }
        moved(384, 200) { r in
            r.box(-13, -26, 20, 34, black, radius: 4); r.line(p(-8, -26), p(-8, -44), black, width: 3); r.box(-9, -21, 12, 8, teal, radius: 1.5)
            for y: CGFloat in [-8, -3, 2] { r.box(-9, y, 12, 1.8, flat(0x5C4793)) }
        }
        disc(424, 200, radius: 9, cream); disc(424, 200, radius: 6.4, flat(0x5A2E1E))
    }
}
