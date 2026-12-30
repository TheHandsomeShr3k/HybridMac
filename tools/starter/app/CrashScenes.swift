// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The pictures on the ticket after a crash (Ticket.swift): eighteen things that went wrong. Nobody is hurt in any of them. Drawn like those of a good ride, with what
// TicketScenes.swift has for all of them. Which one a session gets is up to the core (kern/popups.py, PANNEN).
import SwiftUI

private func p(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: x, y: y) }
private func flat(_ v: UInt32) -> Paint { Paint(v, v) }
private let skin = flat(0xE7A47C), skin2 = flat(0x8A5A44), black = flat(0x160A26), cream = flat(0xFFF1E6), plum = flat(0x3A2359)
private let pink = flat(0xFF5C9C), pinkLow = flat(0xC93A78), teal = flat(0x2FCFC8), tealLow = flat(0x1FA9A4), gold = flat(0xFFC94A), goldLow = flat(0xC98F1E)
private let orange = flat(0xFF8A4A), orangeLow = flat(0xC9572A), blue = flat(0x4B7BFF), blueLow = flat(0x2F57C9), red = flat(0xFF3F5E), redLow = flat(0xB9264A)
private let hair = flat(0x3B2030), hair2 = flat(0x7A2E3E), steel = flat(0xB9A8D9), steelLow = flat(0x8570B5), dark = flat(0x5C4793)

// MARK: What went wrong is drawn with

private extension GraphicsContext {
    func oval(_ x: CGFloat, _ y: CGFloat, _ width: CGFloat, _ height: CGFloat, _ paint: Paint, _ strength: Double = 1) {
        fill(Path(ellipseIn: CGRect(x: x - width / 2, y: y - height / 2, width: width, height: height)), with: .style(paint.opacity(strength)))
    }
    func bow(_ from: CGPoint, _ over: CGPoint, _ to: CGPoint, _ paint: Paint, _ width: CGFloat) {
        stroke(Path { $0.move(to: from); $0.addQuadCurve(to: to, control: over) }, with: .style(paint), style: StrokeStyle(lineWidth: width, lineCap: .round))
    }
    func rod(_ corners: [CGPoint], _ paint: Paint, _ width: CGFloat) {
        stroke(Path { $0.addLines(corners) }, with: .style(paint), style: StrokeStyle(lineWidth: width, lineCap: .round, lineJoin: .round))
    }
    /// It rises from (x, y)
    func smoke(_ x: CGFloat, _ y: CGFloat, _ s: CGFloat = 1, _ paint: Paint = flat(0xE4D8F0)) {
        for (dx, dy, r, strength) in [(-2, -57, 15, 0.34), (7, -40, 13, 0.5), (-4, -25, 11, 0.66), (6, -12, 9, 0.8), (0, 0, 7, 0.92)] as [(CGFloat, CGFloat, CGFloat, Double)] {
            oval(x + dx * s, y + dy * s, 2 * r * s, 2 * r * s, paint, strength)
        }
    }
    /// Where it hit
    func bang(_ x: CGFloat, _ y: CGFloat, _ r: CGFloat) {
        for (share, paint) in [(1, orange), (0.68, gold), (0.36, cream)] as [(CGFloat, Paint)] {
            shape((0..<22).map { i in
                let a = CGFloat(i) * .pi / 11 + 0.2, far = r * share * (i % 2 == 1 ? 0.56 : i % 4 == 0 ? 1.14 : 0.9)
                return p(x + far * cos(a), y + far * sin(a))
            }, paint)
        }
    }
    /// Its outline, without the wheels
    static var carShape: Path {
        Path { s in
            s.move(to: p(2, 21)); s.addCurve(to: p(12, 11.5), control1: p(2, 15), control2: p(5, 12)); s.addLine(to: p(33, 9.5))
            s.addCurve(to: p(54, 1.5), control1: p(38, 4.5), control2: p(45, 1.5)); s.addCurve(to: p(71, 9.5), control1: p(60, 1.5), control2: p(64, 3.5))
            s.addCurve(to: p(98, 16.5), control1: p(83, 10), control2: p(93, 12)); s.addCurve(to: p(97, 24), control1: p(100, 18.5), control2: p(100, 24)); s.addLine(to: p(4, 24)); s.closeSubpath()
        }
    }
    /// The car of the other pictures with its front pushed in and its hood up. As there, (x, y) is its upper left corner, and it looks to the right
    func wreck(_ x: CGFloat, _ y: CGFloat, _ s: CGFloat, _ body: Paint, _ low: Paint, turned: Double = 0, smokes: Bool = true) {
        moved(x, y, s, turned: turned) { c in
            c.shape([p(68, 10), p(82, 9), p(84, 18), p(68, 18)], black)
            c.fill(Path { b in
                b.move(to: p(2, 21)); b.addCurve(to: p(12, 11.5), control1: p(2, 15), control2: p(5, 12)); b.addLine(to: p(33, 9.5))
                b.addCurve(to: p(54, 1.5), control1: p(38, 4.5), control2: p(45, 1.5)); b.addCurve(to: p(69, 9.5), control1: p(60, 1.5), control2: p(63, 3.5))
                for (x, y) in [(73, 14), (79, 12.5), (82, 16.5), (87, 15), (85, 19.5), (88, 24), (4, 24)] as [(CGFloat, CGFloat)] { b.addLine(to: p(x, y)) }
                b.closeSubpath()
            }, body)
            c.shape([p(4, 17.5), p(84, 17.5), p(88, 24), p(4, 24), p(2.6, 21)], low)
            c.shape([p(39, 10), p(44, 6.6), p(53.5, 5), p(53.5, 10)], .carGlass); c.shape([p(56.5, 10), p(56.5, 5), p(62, 6.6), p(65.5, 10)], .carGlass)
            c.rod([p(60, 5.6), p(61.5, 8), p(59, 9.6)], cream, 0.9); c.rod([p(61.5, 8), p(64, 8.6)], cream, 0.9)
            c.shape([p(67, 9.5), p(71, 10.5), p(87, -8), p(82, -10.5)], body); c.rod([p(75, 9), p(80, 0)], steelLow, 1.4)
            c.box(1.5, 13, 5, 3.6, .rearLight, radius: 1.8); c.rod([p(86, 19), p(90, 24)], black, 1); c.disc(91, 26, radius: 2.6, .headLight)
            c.disc(21, 24, radius: 7.6, .tyre); c.disc(21, 24, radius: 3.2, .rim)
            c.moved(76, 24.5, turned: 18) { $0.oval(0, 0, 11, 15.2, .tyre); $0.oval(0.8, 0, 4.8, 6.4, .rim) }
            if smokes { c.smoke(78, 2, 0.72) }
        }
    }
    enum Mood { case oh, waves, calls, sits, runs, sighs }
    /// Who was in it, whole and unhurt. As with `crook`, (0, 0) is where they stand, 62 high, and they look to the right. Somebody who sits does so on (0, 0)
    func driver(_ x: CGFloat, _ y: CGFloat, _ s: CGFloat, _ top: Paint, _ coat: Paint, _ tone: Paint, _ mood: Mood, flipped: Bool = false) {
        moved(x, y, s, flipped: flipped) { whole in
            var c = whole
            switch mood {
            case .sits:
                c.rod([p(-3, -3), p(11, -4), p(12, 11)], plum, 6.5); c.rod([p(3, -3), p(17, -3), p(19, 11)], plum, 6.5); c.rod([p(12, 12), p(17, 12)], cream, 5); c.rod([p(19, 12), p(24, 12)], cream, 5)
                c.translateBy(x: 0, y: 21)
            case .runs:
                c.rod([p(-1, -24), p(-9, -13), p(-20, -10)], plum, 6.5); c.rod([p(1, -24), p(11, -17), p(10, -3)], plum, 6.5); c.rod([p(-20, -10), p(-23, -6)], cream, 5)
                c.rod([p(10, -2.5), p(15, -2.5)], cream, 5)
            default:
                c.rod([p(-4, -24), p(-6, -4)], plum, 6.5); c.rod([p(4, -24), p(7, -4)], plum, 6.5); c.rod([p(-6, -2.5), p(-1, -2.5)], cream, 5); c.rod([p(7, -2.5), p(12, -2.5)], cream, 5)
            }
            c.fill(Path(roundedRect: CGRect(x: -9, y: -47, width: 18, height: 26), cornerRadius: 6), coat)
            c.disc(1, -55, radius: 9, tone)
            c.fill(Path { h in
                h.move(to: p(-8.6, -52)); h.addCurve(to: p(1, -65.5), control1: p(-10.5, -60), control2: p(-6, -65.5)); h.addCurve(to: p(10, -57), control1: p(7, -65.5), control2: p(10, -62))
                h.addQuadCurve(to: p(-3, -58), control: p(2, -60)); h.addQuadCurve(to: p(-8.6, -52), control: p(-3.5, -53)); h.closeSubpath()
            }, top)
            c.disc(3, -55, radius: 1.3, black); c.disc(7.5, -55, radius: 1.3, black)
            if mood == .sighs { c.bow(p(2.5, -49.6), p(5, -52), p(7.5, -49.6), black, 1.6) } else { c.oval(5.2, -50, 4, mood == .calls ? 2.2 : 4.6, black) }
            func arm(_ corners: [CGPoint]) { c.rod(corners, coat, 5.5); c.disc(corners.last!.x, corners.last!.y, radius: 3, tone) }
            switch mood {
            case .oh, .sits: arm([p(-6, -42), p(-17, -50), p(-9, -60)]); arm([p(6, -42), p(18, -50), p(12, -60)])
            case .waves: arm([p(5, -42), p(17, -48), p(20, -62)]); arm([p(-5, -42), p(-12, -33), p(-9, -25)])
            case .calls: arm([p(5, -42), p(17, -44), p(11.5, -52)]); c.box(9.6, -60, 3.6, 9, black, radius: 1.2); arm([p(-5, -42), p(-13, -34), p(-7, -28)])
            case .runs: arm([p(4, -42), p(13, -34), p(21, -39)]); arm([p(-5, -42), p(-16, -36), p(-20, -46)])
            case .sighs: arm([p(5, -42), p(10, -33), p(9, -24)]); arm([p(-5, -42), p(-10, -33), p(-8, -24)])
            }
        }
    }
    func cone(_ x: CGFloat, _ y: CGFloat, _ s: CGFloat = 1, turned: Double = 0) {
        moved(x, y, s, turned: turned) { $0.shape([p(-3, -22), p(3, -22), p(8, 0), p(-8, 0)], orange); $0.shape([p(-4.6, -14), p(4.6, -14), p(6.2, -8), p(-6.2, -8)], cream); $0.box(-11, -2, 22, 4, orangeLow, radius: 1.5) }
    }
    func swamp() {
        sky(Paint(0xFFC9A8, 0x3F1D7C), [(26, Paint(0xFFB59A, 0x6B2A8C)), (64, Paint(0xFFD9A0, 0xBC2A74)), (100, Paint(0xFFE9BE, 0xFF7A4D))])
        for (x, r) in [(8, 20), (40, 26), (74, 18), (104, 23), (140, 16), (396, 22), (430, 27), (366, 15)] as [(CGFloat, CGFloat)] { disc(x, 128 - r * 0.25, radius: r, flat(0x4E8C84)) }
        box(0, 126, 160, 8, flat(0x4E8C84)); box(350, 126, 110, 8, flat(0x4E8C84)); wave(131, [1, -1, 1, -1, 1, -1], flat(0x6FC6B4)); wave(166, [-2, 2, -2, 2, -2, 2], flat(0x3FA79C))
    }
    func reeds(_ x: CGFloat, _ y: CGFloat, _ s: CGFloat) {
        for (i, k) in ([(-16, 34, -12), (-9, 48, -7), (-2, 60, -2), (5, 52, 5), (12, 40, 11), (19, 28, 15)] as [(CGFloat, CGFloat, CGFloat)]).enumerated() {
            bow(p(x + k.0 * s, y), p(x + k.0 * s, y - k.1 * 0.6 * s), p(x + (k.0 + k.2) * s, y - k.1 * s), flat(0x0B5E5F), 3.2 * s)
            if i % 2 == 0 { moved(x + (k.0 + k.2) * s, y - k.1 * s, s, turned: Double(k.2) * 1.4) { $0.box(-3, -4, 6, 17, .trunk, radius: 3) } }
        }
    }
}

// MARK: The pictures

extension GraphicsContext {
    func hydrant() {
        sky(); sun(40, 126, radius: 28); moved(6, 160, 0.6) { $0.city(0, 0, width: 330) }; moved(346, 166, 0.92) { $0.roundHotel(0, 0, width: 132, height: 84, House(1)) }
        box(0, 160, 452, 24, .pavement); road(180)
        let jet = flat(0xC4F2F6), drop = flat(0x84DDE8)
        for (x, y, over) in [(222, 142, 240), (244, 112, 258), (366, 146, 344), (346, 112, 332)] as [(CGFloat, CGFloat, CGFloat)] { bow(p(293, 74), p(over, 34), p(x, y), jet, 6) }
        fill(Path { k in
            k.move(to: p(286, 196)); k.addQuadCurve(to: p(272, 62), control: p(288, 110)); k.addQuadCurve(to: p(316, 62), control: p(294, 30)); k.addQuadCurve(to: p(302, 196), control: p(298, 110))
        }, jet)
        for (x, y, r) in [(214, 158, 3.4), (236, 128, 2.6), (374, 162, 3.4), (354, 130, 2.8), (258, 66, 2.6), (330, 62, 3), (206, 176, 2.4), (384, 180, 2.6), (342, 84, 2.4), (246, 90, 2.2)] as [(CGFloat, CGFloat, CGFloat)] {
            disc(x, y, radius: r, drop)
        }
        oval(306, 209, 170, 15, drop, 0.75); wreck(182, 171, 1.12, pink, pinkLow, smokes: false); bang(284, 184, 19)
        moved(302, 206, 1.1, turned: 26) { f in
            f.box(-7, -24, 14, 24, red, radius: 3); f.disc(0, -24, radius: 7, red); f.box(-12, -18, 24, 7, redLow, radius: 3); f.disc(0, -14.5, radius: 3, cream); f.box(-10, -4, 20, 5, redLow, radius: 2)
        }
        driver(402, 208, 0.98, hair, teal, skin, .oh, flipped: true); palm(438, 176, height: 100, lean: 7)
    }
    func trunk() {
        sky(); sun(410, 118, radius: 34); sea(134, 158); box(386, 140, 56, 3.6, .glint, radius: 1.8); box(398, 149, 32, 3.6, .glint, radius: 1.8); box(40, 148, 50, 3.6, .glintSea, radius: 1.8)
        box(0, 168, 452, 9, .sand); road(176); palm(30, 176, height: 66, lean: -7); palm(312, 204, height: 146, lean: 42)
        wreck(202, 171, 1.16, teal, tealLow); bang(304, 186, 20)
        for (x, y, r, line) in [(252, 150, 6.5, 16), (330, 128, 6, 18), (372, 146, 6.5, 14), (292, 112, 5.5, 12)] as [(CGFloat, CGFloat, CGFloat, CGFloat)] {
            for dx: CGFloat in [-3, 3] { rod([p(x + dx, y - r - 5), p(x + dx, y - r - 5 - line)], cream, 1.5) }
            disc(x, y, radius: r, .trunk); disc(x - 2, y - 2, radius: 1.1, black); disc(x + 1.4, y - 2.4, radius: 1.1, black)
        }
        disc(346, 211, radius: 6.5, .trunk); disc(176, 212, radius: 6, .trunk); driver(404, 210, 1, hair2, cream, skin2, .calls, flipped: true)
    }
    func pool() {
        sky(.dusk, [(26, .sky2), (70, .sky3), (108, .sky4)]); moved(292, 136, 1) { $0.steppedHotel(0, 0, width: 164, height: 112, House(0)) }; palm(278, 140, height: 84, lean: -9)
        box(0, 132, 452, 90, .pavement); box(0, 132, 452, 3, cream)
        fill(Path(roundedRect: CGRect(x: 92, y: 152, width: 344, height: 100), cornerRadius: 30), cream); fill(Path(roundedRect: CGRect(x: 101, y: 161, width: 326, height: 90), cornerRadius: 23), flat(0x3BD3E3))
        func car(_ c: GraphicsContext) { c.moved(196, 116, 1.26, turned: 33) { $0.car(0, 0, scale: 1, body: orange, low: orangeLow) } }
        var under = self; under.clip(to: Path(CGRect(x: 101, y: 189, width: 326, height: 33))); under.opacity = 0.34; car(under)
        for (width, strength) in [(150, 0.35), (112, 0.5)] as [(CGFloat, Double)] { oval(274, 191, width, width * 0.14, cream, strength) }
        var over = self; over.clip(to: Path(CGRect(x: 0, y: 0, width: 452, height: 190))); car(over)
        for (x, y, r) in [(226, 190, 7), (240, 192, 9), (258, 193, 7), (276, 193, 9), (294, 192, 8), (310, 190, 6)] as [(CGFloat, CGFloat, CGFloat)] { disc(x, y, radius: r, .foam) }
        for (x, y, r) in [(306, 162, 3), (322, 148, 2.4), (330, 168, 3.2), (214, 172, 2.4), (344, 156, 2.2)] as [(CGFloat, CGFloat, CGFloat)] { disc(x, y, radius: r, .foam) }
        // a swim ring with a bird's head on it
        moved(382, 196) { f in
            f.oval(0, 0, 58, 20, pink); f.oval(0, -2, 30, 7, flat(0x2AB7CB)); f.bow(p(-20, -4), p(-34, -30), p(-15, -34), pink, 7); f.disc(-13, -34, radius: 5.6, pink)
            f.shape([p(-9, -37), p(1, -31), p(-8, -30)], black); f.disc(-12, -35.5, radius: 1.2, black)
        }
        // and somebody who has not even looked up
        moved(48, 206) { l in
            l.shape([p(-34, -8), p(18, -8), p(40, -30), p(45, -27), p(22, -2), p(-34, -2)], cream); for x: CGFloat in [-28, 16] { l.box(x, -3, 4, 14, steelLow) }
            l.rod([p(-26, -13), p(2, -13), p(20, -15)], skin2, 6); l.rod([p(14, -15), p(30, -29)], pink, 11); l.disc(38, -39, radius: 8, skin2); l.fill(Path(ellipseIn: CGRect(x: 24, y: -51, width: 30, height: 8)), cream)
            l.box(31, -42, 10, 4, black, radius: 2)
        }
    }
    func board() {
        sky(); moved(-6, 160, 0.52) { $0.city(0, 0, width: 330) }; box(0, 166, 452, 9, .sand); road(174)
        for x: CGFloat in [222, 396] { box(x, 130, 9, 44, .trunk) }
        box(184, 56, 250, 82, cream, radius: 4); box(191, 63, 236, 68, teal, radius: 2); box(191, 63, 236, 5, flat(0x6FE3DD))
        words("DRIVE", 238, 86, 21, Color(red: 0.23, green: 0.14, blue: 0.35)); words("SAFELY", 243, 110, 21, .white)
        moved(306, 76, 1.02, turned: 8) { c in
            c.fill(Self.carShape, .sky3); for x: CGFloat in [21, 79] { c.disc(x, 24, radius: 7.6, .sky3) }
            for (a, b) in [((-1, 14), (-9, 10)), ((30, 8), (25, -4)), ((55, 0), (58, -10)), ((74, 9), (82, -2)), ((99, 20), (108, 24)), ((50, 26), (47, 38)), ((90, 31), (97, 39))] as [((CGFloat, CGFloat), (CGFloat, CGFloat))] {
                c.rod([p(a.0, a.1), p((a.0 + b.0) / 2 + 2, (a.1 + b.1) / 2), p(b.0, b.1)], .sky3, 1.8)
            }
        }
        wreck(286, 171, 1.12, red, redLow); bang(392, 196, 13)
        for (x, y, turned, s) in [(268, 156, 20, 1), (246, 190, -30, 0.9), (410, 158, 48, 1), (262, 208, 10, 0.8), (418, 210, -18, 0.9), (232, 168, 66, 0.7)] as [(CGFloat, CGFloat, Double, CGFloat)] {
            moved(x, y, s, turned: turned) { $0.shape([p(-7, -5), p(6, -6), p(8, 3), p(0, 7), p(-8, 4)], teal) }
        }
        driver(166, 210, 1, hair2, gold, skin, .oh); palm(30, 174, height: 62, lean: -7)
    }
    func beached() {
        sky(.dusk, [(30, .sky2), (70, .sky3)]); sun(66, 112, radius: 32); sea(120, 140); box(34, 127, 66, 3.6, .glint, radius: 1.8); box(48, 135, 36, 3.6, .glint, radius: 1.8)
        wave(156, [3, -3, 3, -4, 3, -3], .foam); wave(161, [3, -3, 3, -4, 3, -3], .sand); palm(428, 206, height: 134, lean: 10)
        fill(Path { t in t.move(to: p(118, 160)); t.addQuadCurve(to: p(262, 206), control: p(180, 172)); t.addLine(to: p(330, 206)); t.addQuadCurve(to: p(164, 160), control: p(240, 176)) }, flat(0xDDB088))
        // the boat, with somebody's parasol on its bow
        moved(222, 200, 1.3, turned: -15) { b in
            b.moved(108, -26, 0.92, turned: 42) { u in
                u.box(-1.5, -52, 3, 60, .trunk)
                for i in 0..<4 {
                    let a = -34 + 17 * CGFloat(i)
                    u.fill(Path { k in k.move(to: p(0, -66)); k.addQuadCurve(to: p(a, -38), control: p(a * 0.86, -60)); k.addLine(to: p(a + 17, -38)); k.addQuadCurve(to: p(0, -66), control: p((a + 17) * 0.86, -60)) }, i % 2 == 0 ? pink : cream)
                }
            }
            b.fill(Path { s in
                s.move(to: p(0, -20)); s.addLine(to: p(112, -26)); s.addQuadCurve(to: p(70, 6), control: p(98, 2)); s.addLine(to: p(8, 6)); s.addQuadCurve(to: p(0, -20), control: p(-2, -6))
            }, .cloth)
            b.shape([p(1, -9), p(98, -13), p(92, -7), p(2, -2)], .neonC); b.shape([p(44, -23), p(56, -39), p(78, -37), p(84, -25)], .carGlass); b.rod([p(60, -34), p(66, -30), p(63, -26)], cream, 1)
            b.box(-10, -28, 13, 20, .tyre, radius: 3); b.rod([p(-5, -9), p(-7, 6)], .tyre, 4); b.smoke(-4, -34, 0.62)
        }
        fill(Path { m in m.move(to: p(286, 218)); m.addQuadCurve(to: p(356, 200), control: p(322, 192)); m.addQuadCurve(to: p(404, 218), control: p(386, 202)) }, flat(0xE9C39A))
        gull(300, 104, 1); gull(262, 118, 0.8); driver(196, 210, 0.98, hair, orange, skin2, .sighs)
        // a crab that saw it all
        moved(96, 206) { k in
            for side: CGFloat in [-1, 1] {
                k.bow(p(side * 9, -5), p(side * 22, -8), p(side * 19, -20), red, 3); k.disc(side * 19, -22, radius: 5, red); k.shape([p(side * 19, -22), p(side * 16, -29), p(side * 23, -29)], .sand)
                for y: CGFloat in [-2, 2] { k.rod([p(side * 9, y), p(side * 18, y + 5)], redLow, 2) }; k.rod([p(side * 4, -10), p(side * 4, -15)], red, 1.8); k.disc(side * 4, -17, radius: 2.6, cream); k.disc(side * 4 + 0.8, -17, radius: 1.2, black)
            }
            k.oval(0, -4, 25, 15, red)
        }
    }
    func gap() {
        sky(); sun(414, 104, radius: 28); moved(-4, 142, 0.42) { $0.city(0, 0, width: 330) }; sea(142, 178); box(390, 150, 52, 3.6, .glint, radius: 1.8); box(400, 160, 32, 3.6, .glint, radius: 1.8)
        let deck: CGFloat = 130
        for x: CGFloat in [26, 120, 206, 366, 436] { box(x, deck + 10, 17, 82, .shellEdge) }
        for x in stride(from: 6.0, to: 190, by: 19) { box(x, deck - 11, 2.5, 12, .shell) }; box(0, deck - 11, 184, 2.5, .shell); rod([p(182, deck - 10), p(196, deck - 16), p(202, deck - 8)], .shell, 2.5)
        shape([p(0, deck), p(266, deck), p(255, deck + 5), p(269, deck + 9), p(258, deck + 15), p(0, deck + 15)], .shell); shape([p(0, deck + 11), p(262, deck + 11), p(258, deck + 15), p(0, deck + 15)], .shellEdge)
        shape([p(452, deck), p(350, deck), p(360, deck + 5), p(345, deck + 10), p(357, deck + 15), p(452, deck + 15)], .shell); shape([p(452, deck + 11), p(350, deck + 11), p(357, deck + 15), p(452, deck + 15)], .shellEdge)
        for (x, y, dx) in [(266, deck + 3, 13), (262, deck + 8, 17), (351, deck + 3, -12), (350, deck + 8, -15)] as [(CGFloat, CGFloat, CGFloat)] { rod([p(x, y), p(x + dx * 0.6, y + 1), p(x + dx, y + 6)], .trunk, 1.8) }
        moved(203, deck - 43, 1.22, turned: 19) { c in c.car(0, 0, scale: 1, body: gold, low: goldLow); c.rod([p(-4, 14), p(-12, 12)], cream, 1.5); c.rod([p(-4, 19), p(-14, 19)], cream, 1.5) }
        for (x, y, turned, s) in [(292, 172, 20, 1), (318, 184, -34, 0.8), (282, 190, 55, 0.7), (334, 158, 12, 0.6)] as [(CGFloat, CGFloat, Double, CGFloat)] {
            moved(x, y, s, turned: turned) { $0.shape([p(-8, -5), p(6, -7), p(9, 3), p(-3, 7)], .shell) }
        }
        for (x, over, y) in [(276, 286, 192), (340, 330, 192), (290, 298, 184), (326, 318, 184)] as [(CGFloat, CGFloat, CGFloat)] { bow(p(308, 210), p(over, 176), p(x, y), .foam, 4) }; oval(308, 211, 84, 10, .foam)
        driver(170, deck, 0.92, hair2, teal, skin, .oh)
        moved(402, deck) { s in s.box(-2, -30, 4, 30, .trunk); s.moved(0, -40, turned: 45) { $0.box(-14, -14, 28, 28, gold, radius: 4) }; s.words("!", 0.6, -40, 24, Color(red: 0.23, green: 0.14, blue: 0.35)) }
        gull(330, 60, 1); gull(356, 74, 0.8)
    }
    func nosedive() {
        swamp(); sun(214, 124, radius: 40); wave(131, [1, -1, 1, -1, 1, -1], flat(0x6FC6B4)); wave(166, [-2, 2, -2, 2, -2, 2], flat(0x3FA79C)); box(186, 140, 60, 3.6, .glint, radius: 1.8); box(196, 150, 38, 3.6, .glint, radius: 1.8)
        oval(304, 211, 236, 34, .sand)
        // the plane stands on its nose, seen from above
        moved(300, 206, 1.12, turned: 13) { a in
            a.shape([p(-7, -58), p(-68, -50), p(-72, -42), p(-70, -36), p(-7, -34)], red); a.shape([p(7, -58), p(68, -50), p(72, -42), p(70, -36), p(7, -34)], red)
            a.shape([p(-7, -40), p(-70, -40), p(-70, -36), p(-7, -34)], redLow); a.shape([p(7, -40), p(70, -40), p(70, -36), p(7, -34)], redLow)
            for x: CGFloat in [-52, 52] { a.disc(x, -46, radius: 5.4, cream); a.disc(x, -46, radius: 2.4, blue) }
            a.shape([p(-3, -116), p(-26, -112), p(-28, -104), p(-4, -101)], red); a.shape([p(3, -116), p(26, -112), p(28, -104), p(4, -101)], red)
            a.fill(Path { f in
                f.move(to: p(-7, 4)); f.addCurve(to: p(-10, -48), control1: p(-12, -8), control2: p(-11, -30)); f.addLine(to: p(-3.4, -118)); f.addQuadCurve(to: p(3.4, -118), control: p(0, -123)); f.addLine(to: p(10, -48))
                f.addCurve(to: p(7, 4), control1: p(11, -30), control2: p(12, -8)); f.closeSubpath()
            }, cream)
            a.fill(Path(roundedRect: CGRect(x: -6.4, y: -52, width: 12.8, height: 21), cornerRadius: 6), .carGlass); a.rod([p(-3, -46), p(0, -42), p(-2, -37)], cream, 1); a.box(-1.6, -118, 3.2, 28, redLow, radius: 1.6); a.box(-9.6, -24, 19.2, 5, red)
            a.bow(p(-4, 2), p(-22, -2), p(-25, -14), plum, 4); a.bow(p(4, 2), p(20, 2), p(30, 8), plum, 4)
        }
        fill(Path { m in m.move(to: p(262, 214)); m.addQuadCurve(to: p(300, 192), control: p(280, 192)); m.addQuadCurve(to: p(344, 214), control: p(326, 190)) }, flat(0xE9C39A)); smoke(322, 178, 0.9)
        for (x, y) in [(270, 184), (258, 194), (342, 188), (352, 198)] as [(CGFloat, CGFloat)] { disc(x, y, radius: 2.4, .sand) }
        // its pilot had a parachute
        moved(404, 66, 1, turned: 6) { c in
            for x: CGFloat in [-33, -11, 11, 33] { c.line(p(x, 0), p(0, 48), cream, width: 1.2) }
            for i in 0..<4 {
                let a = -36 + 18 * CGFloat(i)
                c.fill(Path { k in k.move(to: p(0, -36)); k.addQuadCurve(to: p(a, 1), control: p(a * 0.98, -30)); k.addQuadCurve(to: p(a + 18, 1), control: p(a + 9, -5)); k.addQuadCurve(to: p(0, -36), control: p((a + 18) * 0.98, -30)) }, i % 2 == 0 ? pink : cream)
            }
        }
        driver(399, 152, 0.66, hair, blue, skin, .waves, flipped: true); reeds(34, 224, 1.2); reeds(82, 226, 0.85); reeds(434, 226, 1.05)
    }
    func rooftop() {
        sky(.sky1, [(74, .dusk), (120, .sky2)]); stars([(300, 16), (20, 96), (60, 86), (440, 20), (130, 92), (252, 30), (404, 14), (344, 34)]); moved(-6, 200, 0.74) { $0.city(0, 0, width: 300, height: 0.9) }
        let wall = flat(0x742F88), wall2 = flat(0x5C2A78)
        box(196, 128, 256, 94, wall); box(188, 120, 272, 10, wall2); neon(p(192, 131), p(452, 131), .neonA, width: 3)
        for y: CGFloat in [146, 180] { for (i, x) in stride(from: 212.0, to: 440, by: 30).enumerated() { box(x, y, 18, 22, (i + Int(y)) % 3 == 0 ? wall2 : .paneLit, radius: 2) } }
        // the sign it came down on
        for x: CGFloat in [222, 300] { box(x, 84, 4, 38, steelLow) }
        for (text, x, y, turned) in [("H", 220, 98, 0), ("O", 243, 98, 0), ("T", 268, 112, 38), ("E", 289, 98, 0), ("L", 309, 98, -8)] as [(String, CGFloat, CGFloat, Double)] {
            moved(x, y, turned: turned) { $0.words(text, 0, 0, 25, text == "T" ? Color(red: 0.55, green: 0.42, blue: 0.7) : Color(red: 1, green: 0.36, blue: 0.61), glows: text != "T") }
        }
        moved(372, 92, 1.16, turned: 21) { $0.copter(gold, whole: false) }; bang(330, 112, 15); smoke(394, 72, 0.86)
        for (x, y, turned, l) in [(300, 58, -32, 38), (430, 34, 24, 30)] as [(CGFloat, CGFloat, Double, CGFloat)] { moved(x, y, turned: turned) { $0.box(-l / 2, -1.5, l, 3, cream, radius: 1.5) } }
        for (x, y) in [(278, 88), (284, 80), (270, 78), (290, 90), (262, 90)] as [(CGFloat, CGFloat)] { rod([p(x, y), p(x + (x - 276) * 0.5, y - 6)], gold, 1.8) }
        driver(200, 119, 0.86, hair, cream, skin2, .sits, flipped: true); palm(168, 222, height: 74, lean: -7)
    }
    func donut() {
        sky(); sun(36, 122, radius: 26); moved(20, 162, 0.5) { $0.city(0, 0, width: 330) }; box(0, 160, 452, 20, .pavement); road(178)
        box(214, 92, 226, 76, flat(0xFFF1D6)); box(214, 92, 226, 12, pink); words("DONUTS", 384, 78, 21, Color(red: 0.55, green: 0.2, blue: 0.5)); box(334, 120, 66, 34, .paneLit); box(408, 118, 24, 50, plum); disc(427, 144, radius: 1.8, gold)
        for i in 0..<10 { fill(Path { a in a.addArc(center: p(225 + CGFloat(i) * 22.6, 104), radius: 11.3, startAngle: .degrees(0), endAngle: .degrees(180), clockwise: false) }, i % 2 == 0 ? pink : cream) }
        // where it stood on the roof
        rod([p(276, 92), p(276, 78), p(284, 72)], steelLow, 4); rod([p(304, 92), p(304, 82), p(298, 76)], steelLow, 4)
        moved(172, 178, 1.2) { c in var low = c; low.scaleBy(x: 1, y: 0.86); low.car(0, 4, scale: 1, body: blue, low: blueLow) }
        bang(206, 176, 17); bang(276, 178, 15)
        moved(240, 140, 1.02, turned: -14) { d in
            func ring(_ outer: CGFloat, _ inner: CGFloat, _ wavy: CGFloat) -> Path {
                Path { r in
                    for (radius, wave) in [(outer, wavy), (inner, wavy * 0.7)] {
                        r.addLines((0..<72).map { i in let a = CGFloat(i) * .pi / 36, far = radius + wave * sin(a * 9); return p(far * cos(a), far * sin(a)) }); r.closeSubpath()
                    }
                }
            }
            d.fill(ring(46, 13, 0), with: .style(flat(0xD9914F)), style: FillStyle(eoFill: true)); d.fill(ring(40, 17, 2.2), with: .style(flat(0xFF8FBE)), style: FillStyle(eoFill: true))
            for i in 0..<22 {
                let a = CGFloat(i) * 2.4, far = 23 + CGFloat(i * 7 % 13)
                d.moved(far * cos(a), far * sin(a), turned: Double(i * 47)) { $0.box(-3.6, -1.2, 7.2, 2.4, [cream, teal, gold, plum][i % 4], radius: 1.2) }
            }
        }
        for (x, y, r) in [(304, 204, 3.4), (316, 210, 2.4), (170, 210, 3), (158, 204, 2.2), (326, 200, 2)] as [(CGFloat, CGFloat, CGFloat)] { disc(x, y, radius: r, flat(0xD9914F)) }
        driver(372, 210, 1, hair, gold, skin, .oh, flipped: true); driver(134, 210, 0.96, hair2, cream, skin2, .sighs)
    }
    func tow() {
        sky(); sun(64, 128, radius: 36); sea(140, 166); box(30, 148, 68, 3.6, .glint, radius: 1.8); box(44, 157, 40, 3.6, .glint, radius: 1.8); moved(236, 140, 0.56) { $0.city(0, 0, width: 390) }
        box(0, 172, 452, 5, .sand); road(176); palm(432, 176, height: 96, lean: 8)
        wreck(144, 176, 1.12, pink, pinkLow, turned: -17, smokes: false); smoke(226, 142, 0.7)
        moved(262, 210) { t in
            t.rod([p(20, -34), p(-22, -76)], goldLow, 7); t.rod([p(48, -34), p(-18, -74)], gold, 4); t.disc(-22, -76, radius: 5, plum); t.line(p(-23, -72), p(-25, -52), plum, width: 2); t.bow(p(-25, -52), p(-31, -46), p(-23, -44), plum, 3)
            t.box(0, -36, 88, 22, gold, radius: 3); t.box(0, -24, 88, 5, plum); t.shape([p(72, -36), p(78, -64), p(108, -64), p(120, -38), p(138, -34), p(140, -14), p(72, -14)], gold)
            t.shape([p(83, -40), p(87, -58), p(104, -58), p(113, -40)], .carGlass); t.box(132, -30, 8, 6, .headLight, radius: 2); t.box(72, -24, 68, 5, plum); t.box(86, -71, 16, 7, orange, radius: 3); t.words("TOW", 40, -47, 14, Color(red: 0.23, green: 0.14, blue: 0.35))
            for x: CGFloat in [22, 112] { t.disc(x, -10, radius: 11, .tyre); t.disc(x, -10, radius: 4.6, .rim) }
        }
        glow(356, 142, 30, .orange, 0.5); driver(118, 210, 0.98, hair2, teal, skin, .sighs)
        moved(66, 206) { $0.disc(0, 0, radius: 9, .tyre); $0.disc(0, 0, radius: 3.8, .rim) }; for y: CGFloat in [199, 206, 212] { rod([p(36, y), p(50, y)], cream, 1.8) }
    }
    func gator() {
        swamp(); sun(412, 104, radius: 30); wave(131, [1, -1, 1, -1, 1, -1], flat(0x6FC6B4)); wave(160, [-2, 2, -2, 2, -2, 2], flat(0x3FA79C))
        func car(_ c: GraphicsContext) { c.moved(154, 142, 1.42, turned: 7) { $0.car(0, 0, scale: 1, body: red, low: redLow) } }
        var over = self; over.clip(to: Path(CGRect(x: 0, y: 0, width: 452, height: 180))); car(over)
        oval(232, 181, 174, 11, flat(0x9BE0CF), 0.8); for (x, y, r) in [(316, 176, 4), (326, 168, 3), (320, 158, 2.2), (152, 176, 3)] as [(CGFloat, CGFloat, CGFloat)] { disc(x, y, radius: r, flat(0xC8F3E8)) }
        driver(230, 146, 0.94, hair, cream, skin, .sits)
        // it has all day
        let green = flat(0x3E8E5A), greenLow = flat(0x2B6B45)
        moved(424, 196, 1.12, flipped: true) { a in
            a.fill(Path { b in
                b.move(to: p(-26, 8)); b.addQuadCurve(to: p(20, -12), control: p(-8, -12)); b.addQuadCurve(to: p(52, -6), control: p(40, -14)); b.addLine(to: p(104, -34)); b.addQuadCurve(to: p(100, -24), control: p(108, -28)); b.addLine(to: p(58, 2))
                b.addLine(to: p(108, -2)); b.addQuadCurve(to: p(108, 8), control: p(114, 4)); b.closeSubpath()
            }, green)
            a.shape([p(58, 2), p(108, -2), p(110, 8), p(20, 8)], greenLow); a.shape([p(58, 1), p(98, -21), p(101, -3)], flat(0xE8788A))
            for i in 0..<5 {
                let x = 66 + CGFloat(i) * 8.4
                a.shape([p(x, -2.4 - CGFloat(i) * 4.5), p(x + 6, -5.6 - CGFloat(i) * 4.5), p(x + 4.4, 1.6 - CGFloat(i) * 4.5)], cream); a.shape([p(x + 1, 1.2), p(x + 7, 0.8), p(x + 4, -5)], cream)
            }
            a.disc(46, -13, radius: 6, green); a.disc(47.5, -14, radius: 3.4, gold); a.box(47, -17, 1.6, 6, black, radius: 0.8); a.disc(100, -31, radius: 2.4, greenLow); for x: CGFloat in [-12, 0, 12, 24] { a.shape([p(x - 5, -7), p(x, -15), p(x + 5, -8)], greenLow) }
        }
        wave(204, [-2, 2, -2, 2, -2, 2], flat(0x2C8C86)); reeds(36, 224, 1.25); reeds(86, 226, 0.9); reeds(440, 228, 0.8)
    }
    func hood() {
        sky(.sky1, [(84, Paint(0x3F1D7C, 0x34176A)), (124, .sky2)]); stars([(300, 22), (336, 44), (24, 96), (60, 88), (430, 70), (270, 60), (408, 18), (244, 30), (180, 96), (384, 92)]); disc(410, 42, radius: 19, .headLight); disc(418, 36, radius: 16.5, .sky1)
        fill(Path { m in m.move(to: p(0, 168)); m.addQuadCurve(to: p(150, 164), control: p(70, 124)); m.addQuadCurve(to: p(330, 164), control: p(236, 138)); m.addQuadCurve(to: p(452, 168), control: p(400, 128)); m.addLine(to: p(452, 184)); m.addLine(to: p(0, 184)) }, flat(0x2A1259))
        box(0, 170, 452, 8, flat(0x3B1C6E)); road(176)
        // a sign that is no help
        for x: CGFloat in [342, 398] { box(x, 120, 5, 54, steelLow) }
        box(326, 88, 94, 42, flat(0x1F7A64), radius: 5); stroke(Path(roundedRect: CGRect(x: 329, y: 91, width: 88, height: 36), cornerRadius: 3), with: .style(cream), lineWidth: 1.6); words("NEXT GAS", 373, 102, 11, .white); words("88 MILES", 373, 117, 11, Color(red: 1, green: 0.79, blue: 0.29))
        glow(150, 190, 26, .orange, 0.7); glow(262, 190, 26, .orange, 0.7)
        moved(150, 170, 1.2) { c in
            c.car(0, 0, scale: 1, body: teal, low: tealLow); c.shape([p(70, 9.5), p(74, 11), p(86, -14), p(81, -16)], teal); c.shape([p(71, 10), p(92, 13.4), p(90, 15), p(72, 12.5)], black); c.box(90, 13.8, 7, 3.4, orange, radius: 1.6); c.box(1.5, 13, 5, 3.6, orange, radius: 1.8)
            c.oval(79, 29.4, 21, 5.6, .tyre)
        }
        smoke(252, 158, 0.95, flat(0xCDBBE8)); driver(312, 210, 1.02, hair2, pink, skin, .waves)
        moved(108, 206) { b in b.box(-15, -11, 30, 14, red, radius: 2); b.rod([p(-7, -11), p(-7, -16), p(7, -16), p(7, -11)], redLow, 2.4); b.box(-15, -5, 30, 2, redLow) }
        moved(76, 206) { $0.oval(0, 0, 24, 9, .tyre); $0.oval(0, -1, 9, 3.2, .rim) }
    }
    func spill() {
        sky(); sun(424, 116, radius: 28); moved(-4, 162, 0.56) { $0.city(0, 0, width: 330) }; box(0, 162, 452, 14, .pavement); road(174)
        for (x, y) in [(120, 198), (138, 206), (156, 200)] as [(CGFloat, CGFloat)] { rod([p(x - 34, y), p(x, y)], flat(0x2A1C44), 3) }
        // the van lies on its roof
        moved(348, 136, 1.1, turned: 183) { t in
            t.box(0, -66, 98, 54, flat(0xC9BBE6), radius: 4); t.box(0, -30, 98, 18, flat(0xA594CC), radius: 3); t.box(26, -58, 60, 15, plum, radius: 2); t.words("CASH", 56, -50.4, 12, Color(red: 1, green: 0.79, blue: 0.29))
            t.box(98, -52, 34, 40, flat(0xC9BBE6), radius: 5); t.box(108, -47, 20, 15, .carGlass, radius: 3); t.box(2, -62, 18, 46, black, radius: 1); t.box(0, -14, 134, 5, dark, radius: 2)
            for x: CGFloat in [28, 108] { t.disc(x, -7, radius: 10, .tyre); t.disc(x, -7, radius: 4.2, .rim) }
            t.moved(2, -40, turned: 24) { $0.box(-26, -20, 26, 46, flat(0x8F7DBB), radius: 2) }
        }
        for (x, y) in [(309, 110), (222, 114)] as [(CGFloat, CGFloat)] { bow(p(x - 13, y - 2), p(x, y - 14), p(x + 13, y - 2), cream, 1.8) }
        smoke(222, 128, 0.7); bag(366, 206, 1.1); bag(392, 212, 0.9); for (i, x) in ([352, 376, 340] as [CGFloat]).enumerated() { bundle(x, 208 + CGFloat(i % 2) * 5) }
        notes(1, [(372, 150, 20), (394, 130, -30), (414, 158, 45), (356, 172, -12), (430, 134, 10), (402, 178, 60), (382, 102, 24), (330, 86, -40), (290, 78, 16), (420, 90, -22), (350, 118, 70), (438, 182, 30), (262, 88, 50)])
        driver(430, 212, 0.98, hair, cream, skin2, .waves, flipped: true); driver(158, 210, 0.98, hair2, orange, skin, .runs); notes(0.9, [(186, 176, 24), (134, 170, -20)]); cone(92, 208, 0.9, turned: -78)
    }
    func rails() {
        sky(.sky1, [(80, .dusk), (120, .sky2)]); stars([(300, 14), (24, 94), (420, 22), (338, 36), (120, 98), (262, 28), (70, 88), (190, 92), (390, 50)]); moved(-6, 170, 0.6) { $0.city(0, 0, width: 330) }
        box(0, 168, 452, 54, flat(0x2C1A4E)); for x in stride(from: -4.0, to: 452, by: 22) { box(x, 196, 13, 9, .trunk, radius: 1) }; box(0, 193, 452, 4, steel); box(0, 197, 452, 1.6, steelLow)
        // it stopped in time
        light([p(352, 142), p(352, 154), p(120, 200), p(120, 108)], warmLight, p(352, 148), p(130, 152), 0.72)
        moved(346, 194) { t in
            t.fill(Path { b in b.move(to: p(4, -6)); b.addLine(to: p(4, -58)); b.addQuadCurve(to: p(34, -96), control: p(6, -92)); b.addLine(to: p(120, -96)); b.addLine(to: p(120, -6)) }, red)
            t.box(4, -46, 116, 9, cream); t.box(4, -34, 116, 5, gold); t.shape([p(16, -62), p(22, -78), p(32, -86), p(52, -86), p(52, -62)], .carGlass); t.box(64, -84, 26, 22, .paneLit, radius: 3); t.box(98, -84, 26, 22, .paneLit, radius: 3)
            t.shape([p(4, -14), p(-8, 0), p(120, 0), p(120, -14)], steelLow); t.disc(8, -46, radius: 7.5, warm2); t.disc(8, -46, radius: 4.6, cream); for x: CGFloat in [24, 50, 92] { t.disc(x, -3, radius: 9, black); t.disc(x, -3, radius: 3.6, steel) }
        }
        for (x, y) in [(362, 198), (356, 190), (350, 201), (388, 200), (382, 206)] as [(CGFloat, CGFloat)] { rod([p(x, y), p(x - 9, y + 3)], gold, 1.8) }
        moved(214, 162, 1.2) { $0.car(0, 0, scale: 1, body: orange, low: orangeLow) }
        // the barrier came down on it
        moved(172, 206) { b in
            b.box(-5, -64, 10, 64, steel, radius: 2); b.box(-11, -8, 22, 10, dark, radius: 2); b.box(-17, -84, 34, 16, black, radius: 5); b.disc(-8, -76, radius: 5.4, red); b.disc(8, -76, radius: 5.4, redLow)
            b.moved(2, -40, turned: -9) { a in for i in 0..<4 { a.box(CGFloat(i) * 14, -3, 14, 6, i % 2 == 0 ? red : cream) } }; b.moved(58, -50, turned: 27) { a in for i in 0..<4 { a.box(CGFloat(i) * 14, -3, 14, 6, i % 2 == 0 ? cream : red) } }
        }
        glow(164, 130, 26, .red, 0.75); driver(118, 210, 1.02, hair, teal, skin, .runs, flipped: true)
    }
    func stuck() {
        let back = flat(0x2B1C52), wallLow = flat(0x221544); box(0, 0, 452, 222, back); for x in stride(from: 0.0, to: 452, by: 56) { box(x, 0, 1.6, 178, wallLow) }; for y: CGFloat in [44, 90, 136] { box(0, y, 452, 1.6, wallLow) }; box(0, 178, 452, 44, wallLow)
        glow(408, 34, 150, .red, 0.55); glow(408, 34, 44, .red, 0.8); box(396, 14, 24, 7, steelLow, radius: 2); box(399, 20, 18, 17, red, radius: 7); for (a, b) in [((384, 30), (374, 26)), ((386, 42), (377, 47)), ((432, 30), (442, 26)), ((430, 42), (439, 47))] as [((CGFloat, CGFloat), (CGFloat, CGFloat))] { rod([p(a.0, a.1), p(b.0, b.1)], red, 2.6) }
        // the hole, and the half of him that did not fit
        disc(312, 106, radius: 45, steelLow); disc(312, 106, radius: 37, flat(0x120828)); for i in 0..<8 { let a = CGFloat(i) * .pi / 4 + 0.2; disc(312 + 41 * cos(a), 106 + 41 * sin(a), radius: 2.4, dark) }
        shape([p(268, 72), p(280, 60), p(288, 74)], back); shape([p(352, 128), p(362, 142), p(342, 144)], back); bag(328, 122, 1.35); fill(Path(roundedRect: CGRect(x: 290, y: 88, width: 34, height: 27), cornerRadius: 10), orange)
        rod([p(294, 98), p(268, 92), p(252, 106)], plum, 11); rod([p(294, 108), p(270, 116), p(250, 130)], plum, 11); rod([p(250, 107), p(245, 98)], cream, 8.5); rod([p(247, 131), p(240, 123)], cream, 8.5)
        for (a, b, c) in [((232, 92), (226, 97), (232, 103)), ((226, 114), (219, 120), (225, 127))] as [((CGFloat, CGFloat), (CGFloat, CGFloat), (CGFloat, CGFloat))] { bow(p(a.0, a.1), p(b.0, b.1), p(c.0, c.1), cream, 2) }
        crook(208, 208, 1.12, pink, teal, .points); crook(388, 208, 1.06, teal, cream, .stands, flipped: true); notes(0.9, [(300, 172, 12), (324, 186, -22), (282, 196, 34), (344, 168, 50), (310, 208, 8), (260, 178, -40)])
        // where they were seen
        moved(150, 112, turned: 18) { c in c.rod([p(-10, -2), p(-24, -12)], steelLow, 4); c.box(-12, -8, 34, 16, steel, radius: 3); c.box(20, -5, 7, 10, black, radius: 2); c.disc(-6, 0, radius: 2, red) }
        light([p(170, 124), p(176, 114), p(262, 168), p(232, 206)], .red, p(174, 120), p(246, 188), 0.42)
    }
    func crane() {
        sky(); sun(40, 118, radius: 28); sea(138, 166); box(14, 146, 54, 3.6, .glint, radius: 1.8); box(24, 155, 34, 3.6, .glint, radius: 1.8)
        for (x, y, l, paint) in [(76, 146, 70, teal), (92, 124, 60, pink), (394, 146, 80, pink), (408, 124, 60, gold)] as [(CGFloat, CGFloat, CGFloat, Paint)] { box(x, y, l, 22, paint, radius: 1.5); for i in 1..<Int(l / 9) { fill(Path(CGRect(x: x + CGFloat(i) * 9, y: y + 3, width: 1.6, height: 16)), with: .style(plum.opacity(0.3))) } }
        box(0, 168, 452, 54, flat(0xB79BC9)); box(0, 168, 452, 5, cream); for x in stride(from: 8.0, to: 452, by: 58) { box(x, 212, 34, 4, gold, radius: 2) }
        // the crane, and what is left of its cable
        for (a, b) in [((372, 20), (356, 172)), ((372, 20), (444, 172))] as [((CGFloat, CGFloat), (CGFloat, CGFloat))] { rod([p(a.0, a.1), p(b.0, b.1)], orange, 8) }; rod([p(364, 100), p(410, 100)], orange, 6); rod([p(367, 98), p(424, 128)], orangeLow, 3); box(236, 12, 216, 10, orange, radius: 2)
        for x in stride(from: 240.0, to: 440, by: 20) { rod([p(x, 21), p(x + 10, 13), p(x + 20, 21)], orangeLow, 1.8) }; box(356, 20, 30, 20, plum, radius: 3); box(360, 24, 13, 9, .carGlass, radius: 1.5); box(268, 20, 22, 8, plum, radius: 2)
        rod([p(279, 28), p(279, 52), p(275, 62), p(282, 70)], plum, 2.4); for (dx, dy) in [(-5, 7), (0, 9), (6, 6)] as [(CGFloat, CGFloat)] { rod([p(282, 70), p(282 + dx, 70 + dy)], plum, 1.4) }
        moved(190, 181, 1.24) { c in var low = c; low.scaleBy(x: 1, y: 0.88); low.car(0, 3, scale: 1, body: teal, low: tealLow) }; bang(222, 184, 15); bang(302, 182, 14)
        moved(262, 151, turned: -5) { c in
            c.box(-60, -34, 120, 66, orange, radius: 2); for i in 0..<12 { c.box(-54 + CGFloat(i) * 9.4, -28, 3.4, 54, orangeLow) }; c.box(-60, -34, 120, 5, orangeLow); c.box(-60, 27, 120, 5, orangeLow); c.box(-26, -13, 52, 22, cream, radius: 2); c.words("OOPS", 1, -2, 15, Color(red: 0.23, green: 0.14, blue: 0.35))
            for x: CGFloat in [-56, 56] { c.rod([p(x, -34), p(x * 0.6, -46)], plum, 2) }
        }
        for (x, y, r) in [(182, 206, 8), (196, 210, 6), (338, 206, 8), (326, 211, 6), (350, 210, 5)] as [(CGFloat, CGFloat, CGFloat)] { disc(x, y, radius: r, flat(0xD9C6E6)) }; driver(158, 208, 1, hair, red, skin2, .oh); gull(214, 56, 0.9); gull(190, 72, 0.7)
    }
    func channel() {
        box(0, 0, 452, 222, flat(0x3B2169)); for x in stride(from: 0.0, to: 452, by: 30) { box(x, 0, 15, 172, flat(0x412575)) }; box(0, 168, 452, 6, flat(0x6A3F9A)); box(0, 174, 452, 48, flat(0x24123F))
        glow(300, 104, 150, Color(red: 0.4, green: 0.85, blue: 1), 0.4)
        // a motel lamp that still works
        glow(424, 84, 60, Color(red: 1, green: 0.8, blue: 0.4), 0.7); rod([p(424, 96), p(424, 170)], goldLow, 4); box(412, 168, 24, 5, goldLow, radius: 2); shape([p(412, 66), p(436, 66), p(446, 98), p(402, 98)], gold)
        box(196, 172, 196, 12, flat(0x8A5A7E), radius: 2); for x: CGFloat in [206, 374] { box(x, 184, 9, 22, flat(0x5E3B5C)) }
        // the television
        rod([p(286, 62), p(262, 26)], steel, 3); rod([p(300, 62), p(326, 40), p(334, 54)], steel, 3); disc(262, 26, radius: 3.6, steel); disc(334, 54, radius: 3.6, steel)
        box(212, 60, 166, 112, flat(0xD98A5A), radius: 13); box(212, 160, 166, 12, flat(0xB56C43), radius: 6); box(222, 70, 116, 90, black, radius: 13)
        var screen = self; screen.clip(to: Path(roundedRect: CGRect(x: 227, y: 75, width: 106, height: 80), cornerRadius: 10))
        for (i, paint) in [cream, gold, teal, flat(0x6EDB8A), pink, red, blue].enumerated() { screen.box(227 + CGFloat(i) * 15.2, 75, 15.4, 58, paint) }; for (i, paint) in [blue, black, pink, black, teal, black, cream].enumerated() { screen.box(227 + CGFloat(i) * 15.2, 133, 15.4, 8, paint) }
        screen.box(227, 141, 106, 14, plum); screen.box(227, 98, 40, 7, cream); screen.box(238, 100, 84, 23, black, radius: 3); screen.words("NO SIGNAL", 280.5, 111.5, 12, .white)
        for y in stride(from: 77.0, to: 155, by: 4) { screen.fill(Path(CGRect(x: 227, y: y, width: 106, height: 1)), with: .style(black.opacity(0.16))) }
        for (y, turned) in [(86, 40), (108, -20)] as [(CGFloat, Double)] { moved(358, y, turned: turned) { $0.disc(0, 0, radius: 7.4, plum); $0.box(-1.2, -7, 2.4, 8, cream) } }; for y: CGFloat in [126, 132, 138, 144] { box(348, y, 20, 2.4, flat(0xB56C43), radius: 1.2) }
        smoke(352, 56, 0.6, flat(0xCDBBE8)); for (x, y, dx) in [(372, 66, 9), (378, 78, 10), (216, 62, -9)] as [(CGFloat, CGFloat, CGFloat)] { rod([p(x, y), p(x + dx * 0.5, y - 5), p(x + dx * 0.6, y), p(x + dx, y - 6)], gold, 2) }
        // who was playing
        moved(150, 206) { c in
            c.rod([p(48, -6), p(86, -4), p(96, -16)], black, 1.8)
            c.fill(Path { g in
                g.move(to: p(8, -16)); g.addQuadCurve(to: p(48, -16), control: p(28, -20)); g.addCurve(to: p(56, 10), control1: p(56, -14), control2: p(62, 6)); g.addQuadCurve(to: p(38, 0), control: p(48, 12)); g.addLine(to: p(18, 0))
                g.addQuadCurve(to: p(0, 10), control: p(8, 12)); g.addCurve(to: p(8, -16), control1: p(-6, 6), control2: p(0, -14))
            }, cream)
            c.box(11, -11, 10, 3, plum, radius: 1); c.box(14.5, -14.5, 3, 10, plum, radius: 1); for (x, y, paint) in [(40, -13, teal), (44.5, -9.5, pink), (35.5, -9.5, gold), (40, -6, blue)] as [(CGFloat, CGFloat, Paint)] { c.disc(x, y, radius: 2.3, paint) }; c.disc(22, -3.5, radius: 3.4, dark); c.disc(34, -3.5, radius: 3.4, dark)
        }
        moved(86, 206) { c in c.shape([p(-26, -4), p(30, -4), p(38, 8), p(-34, 8)], cream); c.shape([p(-14, 5), p(14, 5), p(2, -3)], gold); for (x, y) in [(-4, 3), (3, 2), (1, -0.6)] as [(CGFloat, CGFloat)] { c.disc(x, y, radius: 1.5, red) } }
    }
    /// The good night of the other pictures, come apart
    func glitch() {
        night()
        for (y, high, dx) in [(88, 7, 34), (95, 10, -20), (118, 5, 52), (123, 9, -42), (146, 8, 26), (160, 6, -30), (172, 9, 60), (181, 12, -26), (193, 6, 44), (199, 8, -48), (207, 6, 22)] as [(CGFloat, CGFloat, CGFloat)] {
            var strip = self
            strip.clip(to: Path(CGRect(x: 0, y: y, width: w, height: high))); strip.translateBy(x: dx, y: 0)
            strip.night(); strip.translateBy(x: dx > 0 ? -w : w, y: 0); strip.night()
        }
        for (x, y, width, high, paint) in [(236, 95, 120, 3, .neonA), (300, 118, 152, 2.4, .neonC), (180, 146, 90, 3, .neonB), (330, 172, 122, 3, .neonA), (0, 181, 90, 2.4, .neonC), (60, 199, 130, 3, .neonB), (270, 207, 120, 2.4, .neonC)] as [(CGFloat, CGFloat, CGFloat, CGFloat, Paint)] {
            box(x, y, width, high, paint)
        }
        // blocks that are not there yet, or not any more
        let size: CGFloat = 11
        for (column, row, paint) in [(26, 15, black), (27, 15, black), (27, 16, pink), (28, 16, black), (29, 15, teal), (30, 16, black), (30, 17, black), (31, 14, black), (32, 15, pink), (33, 16, black), (29, 18, black), (31, 18, teal), (34, 13, black), (35, 14, black), (35, 15, gold),
            (36, 12, black), (37, 14, teal), (38, 11, black), (38, 13, pink), (39, 9, black), (37, 10, black), (36, 8, teal), (39, 6, pink), (38, 5, black), (40, 11, black), (33, 11, black), (31, 10, pink), (40, 15, black), (39, 17, gold), (36, 17, black), (34, 18, black)] as [(CGFloat, CGFloat, Paint)] {
            box(column * size, row * size, size, size, paint)
        }
        for (x, y) in [(300, 40), (344, 28), (392, 62), (420, 96), (268, 74)] as [(CGFloat, CGFloat)] { for i in 0..<3 { box(x + CGFloat(i) * 6, y, 4, 4, [pink, teal, cream][i]) } }
        moved(330, 74, 1.05) { m in
            m.box(-62, -26, 124, 52, cream, radius: 6); m.box(-62, -26, 124, 14, pink, radius: 6); m.box(-62, -18, 124, 6, pink); for i in 0..<3 { m.disc(-54 + CGFloat(i) * 9, -19, radius: 2.8, [cream, gold, teal][i]) }
            m.disc(-40, 7, radius: 11, plum); m.disc(-44, 4, radius: 1.8, cream); m.disc(-36, 4, radius: 1.8, cream); m.bow(p(-45, 12), p(-40, 7), p(-35, 12), cream, 1.8); m.words("Oh no.", 16, 7, 17, Color(red: 0.23, green: 0.14, blue: 0.35))
        }
    }
}

private let warmLight = Color(red: 1, green: 0.95, blue: 0.77), warm2 = flat(0xFFE9AE)
