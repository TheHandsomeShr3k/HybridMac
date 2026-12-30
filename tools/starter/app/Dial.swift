// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The window that says once what is new with AMD Redstone: up to three made pictures for each real one. On the left a dial with the pictures a second for the marked
// value, real ones and made ones, on the right what it brings. Every word and every number comes from the core (kern/popups.py).
import SwiftUI

extension Status.Popup {
    struct Frames: Decodable, Sendable {
        /// `shown`: all pictures a second on the screen, with the `real` ones
        struct Value: Decodable, Sendable, Identifiable { let id, name: String; let real, shown: Int }
        let name, chosen: String        // of the option, and the one that is marked when it opens
        let values: [Value]
        let facts, soon: [String]       // each a title and then its sentence
    }
}

/// Every value has a button of this popup, or one gets AMD's files first. What is left is what Esc means.
struct FramesSheet: View {
    @Environment(Starter.self) private var starter
    @Held private var chosen: String
    @Held private var awake = false         // as in PopupSheet
    let popup: Status.Popup
    let frames: Status.Popup.Frames

    init(popup: Status.Popup, frames: Status.Popup.Frames, chosen: String? = nil) {
        (self.popup, self.frames) = (popup, frames)
        _chosen = State(initialValue: chosen ?? frames.chosen)
    }

    var body: some View {
        Sheet(title: popup.title, width: 892.pt) {
            Sticker(text: "What's new", symbol: "sparkles")
        } content: {
            HStack(alignment: .top, spacing: 18.pt) {
                Dial(value: frames.values.first { $0.id == chosen } ?? frames.values[0])
                VStack(alignment: .leading, spacing: 0) {
                    VStack(alignment: .leading, spacing: 13.pt) {
                        ForEach(Array(zip(["sparkles", "timer", "brain.head.profile"], pairs(frames.facts))), id: \.0) { sign, words in fact(sign, words.0, words.1) }
                    }
                    Caption(popup.text).padding(.top, 10.pt).padding(.leading, 45.pt)
                    Spacer(minLength: 12.pt)
                    if let words = pairs(frames.soon).first { soon(words.0, words.1) }
                    Segments(title: frames.name, values: frames.values.map { Status.Value($0.id, $0.name) }, selected: chosen) { chosen = $0 }.padding(.top, 14.pt)
                    HStack(spacing: Look.Sheet.between) {
                        Spacer(minLength: 0)
                        if let leave { Button(leave.title) { starter.answer(popup, with: leave) }.keyboardShortcut(awake ? .cancelAction : nil) }
                        // Not with Return: this changes the settings, and nobody does that by accident
                        if let use { Button(use.title) { starter.answer(popup, with: use) }.monospacedDigit().buttonStyle(.push(.main)) }
                    }
                    .allowsHitTesting(awake).padding(.top, 12.pt)
                }
                .frame(width: 306.pt)
            }
            .fixedSize(horizontal: false, vertical: true)
        }
        .background { if awake { keys } }
        .background(NotInTheWay()).interactiveDismissDisabled()
        .task {
            try? await Task.sleep(for: .milliseconds(500))
            awake = true
        }
    }

    private var use: Status.Popup.Button? { popup.buttons.first { $0.id == chosen } ?? popup.buttons.first(where: \.main) }
    private var leave: Status.Popup.Button? { popup.buttons.first { button in !button.main && !frames.values.contains { $0.id == button.id } } }
    private func pairs(_ words: [String]) -> [(String, String)] { stride(from: 0, to: words.count - 1, by: 2).map { (words[$0], words[$0 + 1]) } }

    /// The arrow keys go from value to value, also where macOS does not let the keyboard go to every control.
    private var keys: some View {
        ForEach([-1, 1], id: \.self) { way in
            Button("") {
                guard let next = frames.values.firstIndex(where: { $0.id == chosen }).map({ $0 + way }), frames.values.indices.contains(next) else { return }
                chosen = frames.values[next].id
            }
            .keyboardShortcut(way < 0 ? .leftArrow : .rightArrow, modifiers: [])
        }
        .buttonStyle(.plain).focusable(false).opacity(0).accessibilityHidden(true)
    }

    private func fact(_ sign: String, _ title: String, _ text: String) -> some View {
        HStack(alignment: .top, spacing: 11.pt) {
            Image(systemName: sign).lettering(.symbol(16, .bold)).foregroundStyle(.onMark).frame(width: 34.pt, height: 34.pt).background(.on, in: Look.corner(10.pt))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 1.pt) {
                Text(title).lettering(.lead)
                Text(text.together).lines(.smallInside).foregroundStyle(.textSoft)
            }
        }
        .accessibilityElement(children: .combine)
    }

    /// What is not there yet
    private func soon(_ title: String, _ text: String) -> some View {
        let shape = Look.corner(12.pt)
        return HStack(spacing: 10.pt) {
            Image(systemName: "hourglass").lettering(.symbol(15, .bold)).foregroundStyle(.ink).frame(width: 30.pt, height: 30.pt).background(.turn, in: Look.corner(9.pt))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 0) {
                Text(title).lettering(.label)
                Text(text).lettering(.small).foregroundStyle(.textSoft)
            }
            Spacer(minLength: 0)
        }
        .padding(10.pt).background(.changed, in: shape).overlay { shape.strokeBorder(.line, style: StrokeStyle(lineWidth: 2, dash: [6, 4])) }
        .accessibilityElement(children: .combine)
    }
}

/// Up to 120 pictures a second: the real ones, then the made ones, and a mark where they end
private struct Dial: View {
    let value: Status.Popup.Frames.Value
    private static let full = 120.0

    var body: some View {
        let frame = Look.corner(Look.Banner.radius)
        ZStack {
            Canvas { context, all in
                var c = context
                c.scaleBy(x: Look.zoom, y: Look.zoom)
                draw(in: c, CGSize(width: all.width / Look.zoom, height: all.height / Look.zoom))
            }
            VStack(spacing: 0) {
                Text("\(value.shown)").lettering(Lettering(76, .black, tracking: -0.03)).monospacedDigit()
                Text("pictures a second").lettering(.strong)
                HStack(spacing: 14.pt) {
                    part(.neonA, "\(value.real) real")
                    part(.neonB, "\(value.shown - value.real) made")
                }
                .padding(.top, 32.pt)
            }
            .foregroundStyle(.onRoad).frame(maxHeight: .infinity, alignment: .top).padding(.top, 148.pt)
        }
        .frame(maxWidth: .infinity, minHeight: 412.pt, maxHeight: .infinity)
        .clipShape(frame).overlay { frame.strokeBorder(.line, lineWidth: Look.line) }
        .accessibilityElement(children: .combine)
    }

    private func part(_ paint: Paint, _ text: String) -> some View {
        HStack(spacing: 5.pt) {
            Circle().fill(paint).frame(width: 10.pt, height: 10.pt)
            Text(text).lettering(.label).monospacedDigit()
        }
    }

    private static let sky = [wave(92, [10, -8, 9, -10, 8, -9, 7], .sky2), wave(142, [-7, 8, -7, 8, -8, 7], .sky3), wave(176, [5, -6, 6, -5, 6, -4, 5], .sky4)]
    private static let sea = [wave(204, [2, -2, 2, -2, 2, -2, 2], .sea1), wave(232, [-3, 3, -3, 3, -3, 3, -3], .sea2)]
    private static func wave(_ y: CGFloat, _ swings: [CGFloat], _ paint: Paint) -> Seaside.Wave { Seaside.Wave(y: y, swings: swings, paint: paint, width: 540) }

    private func draw(in c: GraphicsContext, _ size: CGSize) {
        let (w, h) = (size.width, size.height), middle = CGPoint(x: w / 2, y: 206)
        c.fill(Path(CGRect(origin: .zero, size: size)), .dusk)
        for wave in Self.sky { c.fill(wave.path(in: size), wave.paint) }
        var low = c
        low.translateBy(x: 0, y: h - 316)
        for wave in Self.sea { low.fill(wave.path(in: CGSize(width: w, height: 600)), wave.paint) }
        for (x, high, lean) in [(34, 176, 16), (82, 118, 12)] as [(CGFloat, CGFloat, CGFloat)] {
            c.palm(x, h + 4, height: high, lean: -lean)
            c.palm(w - x, h + 4, height: high, lean: lean)
        }
        // Its face
        c.disc(middle.x, middle.y + 5, radius: 172, .edge)
        c.disc(middle.x, middle.y, radius: 172, .shell)
        c.disc(middle.x, middle.y, radius: 161, .road)
        func at(_ value: Double) -> Angle { .degrees(140 + 260 * min(value, Self.full) / Self.full) }
        func point(_ value: Double, _ r: CGFloat) -> CGPoint { CGPoint(x: middle.x + r * cos(at(value).radians), y: middle.y + r * sin(at(value).radians)) }
        let (real, shown) = (Double(value.real), Double(value.shown))
        for (from, to, paint) in [(0, Self.full, .padDarkHigh), (real, shown, .neonB), (0, real, .neonA)] as [(Double, Double, Paint)] {
            let arc = Path { $0.addArc(center: middle, radius: 136, startAngle: at(from), endAngle: at(to), clockwise: false) }
            c.stroke(arc, with: .style(paint), style: StrokeStyle(lineWidth: 20))
        }
        for tick in stride(from: 0, through: Self.full, by: 10) {
            let big = Int(tick) % 20 == 0
            c.line(point(tick, big ? 113 : 118), point(tick, 122), .onRoad, width: big ? 3.5 : 2)
            guard big else { continue }
            let place = point(tick, 97)
            c.write(Text("\(Int(tick))").font(Lettering.scale.font.monospacedDigit()).foregroundStyle(Paint.onRoad), place.x, place.y + 5, .center)
        }
        c.line(point(shown, 120), point(shown, 153), .turn, width: 7)
    }
}
