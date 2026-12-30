// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The result of the built-in benchmark, a page of its own. One frame is a stretch of road on it, and the car has come as far as the graphics
// chip needed. All numbers and the sentence about them come from the core.
import SwiftUI

/// Where an open log is shown: the result of a benchmark covers the window, any other log comes as a sheet.
struct OpenLog: ViewModifier {
    @Environment(Starter.self) private var starter
    @Held private var room = CGFloat.infinity

    func body(content: Content) -> some View {
        let log = starter.openLog, page = log?.benchmark.builtin.isEmpty == false
        content
            .disabled(page).accessibilityHidden(page)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { room = $0 }
            .overlay { if page, let log { LogSheet(log: log).id(log.id) } }
            .sheet(item: Binding { page ? nil : log } set: { starter.openLog = $0 }) { LogSheet(log: $0, room: room) }
    }
}

/// `corner`: the button back to the window. `session`: what there is to say and to do about any log.
struct ResultPage<Corner: View, Session: View>: View {
    @Environment(Starter.self) private var starter
    @Environment(\.accessibilityReduceMotion) private var still
    @Held private var way = 0.0             // how much of its way the car has made. It rolls there once
    let log: SessionLog
    @ViewBuilder let corner: Corner
    @ViewBuilder let session: Session

    var body: some View {
        GeometryReader { window in
            let m = Look.Result.self, low = Look.fit.low, lower = Look.fit.flat ? Look.Page.lower : 0
            ZStack(alignment: .top) {
                Seaside(stage: .page) { context, width, shore in
                    context.sun(width - 250, shore - 24, radius: 50)
                    context.city(width - 215, shore + 7, width: 215, height: 0.72)
                    for (right, height, lean) in [(196.0, 104.0, -12.0), (172, 72, 12), (34, 92, -8)] { context.palm(width - right, shore + 7, height: height, lean: lean) }
                }
                ScrollView {
                    VStack(spacing: 0) {
                        if let numbers {
                            FrameRoad(chip: numbers.chip, next: numbers.next, low: low, way: still ? 1 : way).padding(.top, low ? m.roadLow : m.road)
                                .onAppear { withAnimation(.easeOut(duration: 0.9)) { way = 1 } }
                        }
                        VStack(spacing: m.gap) { cards }
                            .padding(.horizontal, Look.side).frame(maxWidth: Look.widest).padding(.top, numbers == nil ? m.noRoad : 0).padding(.bottom, m.end)
                    }
                    .frame(width: window.size.width).frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
                }
                .scrollClipDisabled()       // the road goes on below a scroll bar
                .mask { VStack(spacing: 0) { LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom).frame(height: m.fade); Color.black } }
                .padding(.top, m.top - lower)
                PageHead(title: title, text: more) { corner }.frame(maxWidth: Look.widest)
            }
            .environment(\.isLow, low)
        }
        .look().ignoresSafeArea()
    }

    private var numbers: SessionLog.Numbers? { log.benchmark.numbers }

    /// "30.0 FPS on average", and the rest of that line below it
    private var title: String { log.benchmark.result.isEmpty ? "Benchmark not finished" : String(log.benchmark.result.prefix { $0 != "," }) }
    private var more: String {
        let rest = log.benchmark.result.dropFirst(title.count + 2)
        return (rest.isEmpty ? "" : rest + "\n") + "Benchmark, \(log.benchmark.builtin)"
    }

    @ViewBuilder private var cards: some View {
        if let trouble = starter.trouble { WentWrong(trouble) }
        if log.benchmark.reason.isEmpty {
            HStack(alignment: .top, spacing: Look.gap) {
                if let numbers { Card(title: "One frame, one stretch of road") { Minutes(numbers: numbers) } }
                Card(title: "Compare it with other Macs") { BenchmarkPart(log: log) }
            }
        } else {
            Banner(.attention, log.benchmark.reason)
        }
        Card(title: "Session log") { session }
    }
}

/// What the road says in words, and how every minute went.
private struct Minutes: View {
    let numbers: SessionLog.Numbers

    var body: some View {
        Balanced { sentence.textRenderer(Marker()).fixedSize(horizontal: false, vertical: true) }
        VStack(spacing: 0) {
            row("", ["FPS", "median", "chip busy"]).lettering(.scale).foregroundStyle(.textSoft).frame(height: Look.Result.names).accessibilityHidden(true)
            ForEach(Array(numbers.rows.enumerated()), id: \.offset) { i, minute in
                let values = ["\(minute[0].tenths)", "\(minute[1].tenths) ms", "\(Int(minute[2])) %"]
                row("Minute \(i + 1)", values).lettering(.label).frame(height: Look.Result.row)
                    .overlay(alignment: .top) { Line().offset(y: -Look.line / 2) }
                    .accessibilityElement().accessibilityAddTraits(.isStaticText)
                    .accessibilityLabel("Minute \(i + 1): \(values[0]) FPS, median \(values[1]), chip \(values[2]) busy")
            }
        }
    }

    private func row(_ name: String, _ values: [String]) -> some View {
        HStack(spacing: 0) {
            Text(name).frame(maxWidth: .infinity, alignment: .leading)
            ForEach(values, id: \.self) { Text($0).monospacedDigit().frame(width: Look.Result.column, alignment: .trailing) }
        }
    }

    /// The core puts ** around the number that matters. It stays on one line.
    private var sentence: Text {
        let parts = numbers.text.components(separatedBy: "**")
        guard parts.count == 3 else { return Text(numbers.text) }
        return Text("\(parts[0])\(Text(parts[1].replacing(" ", with: "\u{A0}")).fontWeight(.black).customAttribute(Marked()))\(parts[2])")
    }

    private struct Marked: TextAttribute {}

    /// Draws a stroke behind the lower half of that number.
    private struct Marker: TextRenderer {
        func draw(layout: Text.Layout, in context: inout GraphicsContext) {
            for line in layout {
                for run in line where run[Marked.self] != nil {
                    let box = run.typographicBounds.rect, m = Look.marked
                    context.box(box.minX, box.minY + box.height * m.lowerBound, box.width, box.height * (m.upperBound - m.lowerBound), .marker)
                }
                context.draw(line)
            }
        }
    }
}

/// From the line on the left to the one on the right it is the time from one frame to the next, and the car has come as far as the graphics
/// chip needed for one. What lies before it is the time the chip has left. The card below says the same in words, so VoiceOver does not see it.
struct FrameRoad: View, Animatable {
    let chip, next: Double                  // both in ms and in the median
    let low: Bool
    var way: Double

    nonisolated var animatableData: Double {
        get { way }
        set { way = newValue }
    }

    private let measures = Look.Road.units
    private var road: CGFloat { low ? measures.low : measures.height }

    var body: some View {
        let zoom = Look.zoom
        Canvas { context, size in
            var context = context
            context.scaleBy(x: zoom, y: zoom)
            draw(in: context, width: size.width / zoom)
        }
        .frame(height: road.pt + Look.Road.scale).accessibilityHidden(true)
    }

    /// Everything but the letters is written down for a zoom of 1.
    private func draw(in context: GraphicsContext, width: CGFloat) {
        let top: CGFloat = 2, start = max(0, (width - Units.widest) / 2) + measures.side, end = width - start, lane = top + road - 20, words = top + (low ? 25 : 27)
        func place(_ ms: Double) -> CGFloat { start + (end - start) * CGFloat(min(1, ms / next)) }
        let first = start + 118, nose = first + max(0, place(chip) - first) * CGFloat(way)      // the car never stands behind the first line
        context.fill(Path(CGRect(x: 0, y: top, width: width, height: road)), .road)
        for y in [top, top + road] { context.line(CGPoint(x: -3, y: y), CGPoint(x: width + 3, y: y), .edge, width: 4) }
        for x in [start, end] { context.line(CGPoint(x: x, y: top + 8), CGPoint(x: x, y: top + road - 8), .onRoad, width: 5) }
        if nose - 102 > start + 10 { context.line(CGPoint(x: start + 10, y: lane), CGPoint(x: nose - 102, y: lane), .neonA, width: 9) }
        if nose + 20 < end - 14 { context.line(CGPoint(x: nose + 18, y: lane), CGPoint(x: end - 14, y: lane), .roadDash, width: 5, dash: [20, 18]) }
        context.car(nose - 107, lane - 26, scale: 1.08)

        context.write(label(chip, "graphics chip"), start + 16, words)
        if next - chip >= 0.05 { context.write(label(next - chip, "left"), end - 14, words, .trailing) }

        // the scale below the road: every 10 ms, and none where the last one is written
        for ms in stride(from: 0, to: next, by: next > 70 ? 20 : 10) where ms == 0 || end - place(ms) > 170 {
            mark(place(ms), "\(Int(ms)) ms", ms == 0 ? .leading : .center, in: context)
        }
        mark(end, "\(next.tenths) ms, next frame", .trailing, in: context)
    }

    private func mark(_ x: CGFloat, _ text: String, _ side: HorizontalAlignment, in context: GraphicsContext) {
        context.line(CGPoint(x: x, y: road + 8.5), CGPoint(x: x, y: road + 13), .textSoft, width: 2.5)
        context.write(Text(text).font(Lettering.scale.font.monospacedDigit()).foregroundStyle(.textSoft), x + (side == .leading ? -2 : side == .trailing ? 2 : 0), road + 29, side)
    }

    private func label(_ ms: Double, _ words: String) -> Text {
        Text("\(Text("\(ms.tenths) ms").font(Lettering.number.font.monospacedDigit())) \(Text(words).font(Lettering.label.font))").foregroundStyle(.onRoad)
    }
}

private extension Double {
    var tenths: String { formatted(.number.precision(.fractionLength(1)).locale(.english)) }
}

extension GraphicsContext {
    func line(_ from: CGPoint, _ to: CGPoint, _ paint: Paint, width: CGFloat, dash: [CGFloat] = []) {
        stroke(Path { $0.addLines([from, to]) }, with: .style(paint), style: StrokeStyle(lineWidth: width, lineCap: .round, dash: dash))
    }

    /// One line of text that stands on `y` and begins, ends or has its middle at `x`. Its type is zoomed already, so the drawing around it must not zoom it again.
    func write(_ text: Text, _ x: CGFloat, _ y: CGFloat, _ side: HorizontalAlignment = .leading) {
        var c = self
        c.translateBy(x: x, y: y)
        c.scaleBy(x: 1 / Look.zoom, y: 1 / Look.zoom)
        let line = c.resolve(text), size = line.measure(in: CGSize(width: CGFloat.infinity, height: .infinity))
        c.draw(line, at: CGPoint(x: side == .leading ? 0 : side == .trailing ? -size.width : -size.width / 2, y: -line.firstBaseline(in: size)), anchor: .topLeading)
    }

    /// (x, y) is its upper left corner. Without `scale` it is 100 long and 32 high. It drives to the right.
    func car(_ x: CGFloat, _ y: CGFloat, scale: CGFloat, body: Paint = .car, low: Paint = .carLow) {
        func p(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: x, y: y) }
        var c = self
        c.translateBy(x: x, y: y)
        c.scaleBy(x: scale, y: scale)
        c.fill(Path { s in
            s.move(to: p(2, 21))
            s.addCurve(to: p(12, 11.5), control1: p(2, 15), control2: p(5, 12))
            s.addLine(to: p(33, 9.5))
            s.addCurve(to: p(54, 1.5), control1: p(38, 4.5), control2: p(45, 1.5))
            s.addCurve(to: p(71, 9.5), control1: p(60, 1.5), control2: p(64, 3.5))
            s.addCurve(to: p(98, 16.5), control1: p(83, 10), control2: p(93, 12))
            s.addCurve(to: p(97, 24), control1: p(100, 18.5), control2: p(100, 24))
            s.addLine(to: p(4, 24))
            s.addCurve(to: p(2, 21), control1: p(2.5, 24), control2: p(2, 23))
        }, body)
        c.fill(Path { s in
            s.move(to: p(39, 10))
            s.addCurve(to: p(53.5, 5), control1: p(43, 6.5), control2: p(48, 5))
            s.addLine(to: p(53.5, 10))
            s.closeSubpath()
            s.move(to: p(56.5, 10))
            s.addLine(to: p(56.5, 5))
            s.addCurve(to: p(66.5, 10), control1: p(60, 5), control2: p(63, 6.8))
        }, .carGlass)
        c.fill(Path { s in
            s.move(to: p(4, 17.5))
            s.addLine(to: p(97.5, 17.5))
            s.addCurve(to: p(97, 24), control1: p(98.5, 19), control2: p(98.6, 24))
            s.addLine(to: p(4, 24))
            s.addCurve(to: p(4, 17.5), control1: p(2.3, 24), control2: p(2, 21))
        }, low)
        c.box(1.5, 13, 5, 3.6, .rearLight, radius: 1.8)
        c.box(90, 14, 7, 3.2, .headLight, radius: 1.6)
        for wheel: CGFloat in [21, 79] {
            c.disc(wheel, 24, radius: 7.6, .tyre)
            c.disc(wheel, 24, radius: 3.2, .rim)
        }
    }
}
