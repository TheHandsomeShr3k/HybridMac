// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The six pages of the window: which card lies where, in a window with room for two columns and in one with three. The bar with the tabs,
// the message above a page and the room around it belong to Window.swift. While something is running only the button that stops it can be used.
import SwiftUI

struct GamePage: View {
    @Environment(Starter.self) private var starter

    var body: some View {
        Page { status in
            let steps = StepsCard.needed(status, starter.shaders), next = steps ? 1 : 0
            let version = status.option("version").flatMap { $0.values.count > 1 ? $0 : nil }
            if steps { StepsCard(status: status).column(0, ofThree: 0) }
            if let version { VersionCard(option: version).column(0, ofThree: next) }       // only next to the original WinMac
            GameCard(status: status).column(version == nil ? 0 : 1, ofThree: version == nil ? next : next + 1)
            ProfileCard(status: status).column(1, ofThree: next)
            PlayCard(options: status.options(on: "game", but: ["version"]), fixed: status.fixed, isBrief: version != nil).column(1, ofThree: next + 1)
            if !steps, !status.notes.isEmpty { NotesCard(notes: status.notes).column(0, ofThree: 2) }        // one thing after the other
        }
        .disabled(starter.busy)
    }
}

struct ControlsPage: View {
    @Environment(Starter.self) private var starter
    @Environment(\.isTold) private var told

    var body: some View {
        Page { status in
            let controls = starter.controls
            ControlsCard(controls: controls).columns(0...1, ofThree: 0...2)
            if controls.part == .settings { settings(controls, status) }
        }
    }

    /// The sticks beside all of the others: their card is the highest. So this part fits into a window too.
    @ViewBuilder private func settings(_ controls: Controls, _ status: Status) -> some View {
        let isKeys = controls.shown == .keys
        if case .pad(let kind) = controls.shown, status.controller != nil {
            let paddles = kind.hasPaddles || controls.hub.hasPaddles(kind)
            SticksCard(kind: kind, controls: controls).column(0, ofThree: 0)
            FeelCard(kind: kind, controls: controls).columns(1...1, ofThree: 1...(kind.hasLight || kind == .nintendo || paddles ? 1 : 2))
            if kind.hasLight { LightCard(kind: kind, controls: controls).column(1, ofThree: 2) }
            if kind == .nintendo { LettersCard(controls: controls).column(1, ofThree: 2) }
            if paddles { PaddlesCard(kind: kind, controls: controls).column(1, ofThree: 2) }
        }
        if isKeys, status.keys?.change != nil {
            KeysCard(controls: controls).column(0, ofThree: 0)
            let mouse = status.options(on: "mouse")
            if !mouse.isEmpty { MouseCard(options: mouse).disabled(starter.busy).column(1, ofThree: 1) }
        }
        PlayCard(options: status.options(on: "controls"), fixed: status.fixed, isWide: !isKeys, isBrief: told).disabled(starter.busy).columns(0...1, ofThree: isKeys ? 2...2 : 1...2)
    }
}

struct PicturePage: View {
    @Environment(Starter.self) private var starter
    private let world = ["draw_distance", "pedestrians", "traffic"], own = ["raytracing", "frame_rate", "frame_generation", "frame_multiplier", "redstone_neural", "frame_rate_shown", "anti_lag", "hdr"]
    private let effects = ["heat_haze", "distance_blur", "depth_of_field", "vignette"]

    var body: some View {
        Page { status in
            SizeCard(status: status, options: status.options(on: "picture", but: world + own + effects)).column(0, ofThree: 0)
            WorldCard(options: world.compactMap(status.option), effects: effects.compactMap(status.option), fixed: status.fixed).column(1, ofThree: 1)
            if let rays = status.option("raytracing") { SwitchCard(option: rays, fixed: status.fixed).column(1, ofThree: 1) }
            if let hdr = status.option("hdr") { SwitchCard(option: hdr, fixed: status.fixed).column(1, ofThree: 1) }
            if let rate = status.option("frame_rate") { ChoiceCard(option: rate, fixed: status.fixed).column(0, ofThree: 2) }
            if let frames = status.option("frame_generation") { SwitchCard(option: frames, fixed: status.fixed, below: ["frame_multiplier", "redstone_neural"].compactMap(status.option), more: status.option("frame_rate_shown"), small: status.option("anti_lag")).column(1, ofThree: 2) }
        }
        .disabled(starter.busy)
    }
}

struct ShadersPage: View {
    @Environment(Starter.self) private var starter

    var body: some View {
        Page { status in
            ShaderCard().columns(0...1, ofThree: 0...1)
            ForEach(status.options(on: "shaders")) { SwitchCard(option: $0, fixed: status.fixed).disabled(starter.busy).columns(0...1, ofThree: 2...2) }
        }
    }
}

struct PerformancePage: View {
    @Environment(Starter.self) private var starter

    var body: some View {
        Page { status in
            BenchmarkCard(benchmark: status.benchmark).disabled(status.running || !status.blocked.isEmpty).column(0, ofThree: 0)
            if let display = status.option("hud") { DisplayCard(option: display, fixed: status.fixed).column(0, ofThree: 1) }
            if let log = status.option("log") { LogCard(log: log, options: status.options(on: "log", but: ["log"]), logs: status.logs).column(1, ofThree: 2) }
            GuardCard(hangs: status.guard).columns(1...1, ofThree: 0...2)
        }
        .disabled(starter.busy)
    }
}

struct MacPage: View {
    @Environment(Starter.self) private var starter

    var body: some View {
        Page { status in
            MacCard(mac: status.mac, ready: status.setup.done).column(0, ofThree: 0)
            SetupCard(setup: status.setup).disabled(starter.busy).column(0, ofThree: 1)
            if let updates = status.updates { UpdateCard(updates: updates).column(1, ofThree: 2) }
        }
    }
}

private extension Status {
    /// The options of a page but those with a card of their own. One that is new in the core is among them, so none is ever lost.
    func options(on card: String, but placed: [String]) -> [Option] { options(on: card).filter { !placed.contains($0.id) } }
}

/// The cards on their board, as soon as the core has answered
private struct Page<Content: View>: View {
    @Environment(Starter.self) private var starter
    @Environment(\.isLow) private var low
    @ViewBuilder let content: (Status) -> Content

    var body: some View { if let status = starter.status { Board(columns: Look.fit.columns, gap: low ? Look.gapLow : Look.gap) { content(status) } } }
}

private extension View {
    /// Which column a card stands in: in a window with two of them, and in one with three. That is fixed, so none wanders about when a switch
    /// brings a new row somewhere.
    func column(_ two: Int, ofThree three: Int) -> some View { columns(two...two, ofThree: three...three) }
    /// The same for a card that is wider than one column.
    func columns(_ two: ClosedRange<Int>, ofThree three: ClosedRange<Int>) -> some View { layoutValue(key: Board.Place.self, value: Board.Place(two: two, three: three)) }
}

/// Cards in columns of the same width. All of them end on one line: what is left of a column goes to its last card.
private struct Board: Layout {
    struct Place: LayoutValueKey {
        static let defaultValue = Place(two: 0...0, three: 0...0)
        let two, three: ClosedRange<Int>
    }

    let columns: Int
    let gap: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Void) -> CGSize {
        let width = proposal.replacingUnspecifiedDimensions().width
        return CGSize(width: width, height: places(of: subviews, in: width).map(\.maxY).max() ?? 0)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Void) {
        for (card, place) in zip(subviews, places(of: subviews, in: bounds.width)) {
            card.place(at: CGPoint(x: bounds.minX + place.minX, y: bounds.minY + place.minY), proposal: ProposedViewSize(place.size))
        }
    }

    private func places(of cards: Subviews, in width: CGFloat) -> [CGRect] {
        let wide = (width - CGFloat(columns - 1) * gap) / CGFloat(columns), over = cards.map { columns == 2 ? $0[Place.self].two : $0[Place.self].three }
        var ends = Array(repeating: CGFloat(0), count: columns), places: [CGRect] = []
        for (card, over) in zip(cards, over) {
            let left = CGFloat(over.lowerBound) * (wide + gap), size = CGSize(width: CGFloat(over.count) * (wide + gap) - gap, height: 0)
            let top = ends[over].max()!, height = card.sizeThatFits(ProposedViewSize(width: size.width, height: nil)).height
            places.append(CGRect(x: left, y: top, width: size.width, height: height))
            for column in over { ends[column] = top + height + gap }
        }
        let end = places.map(\.maxY).max() ?? 0
        return zip(places.indices, places).map { i, place in
            let below = places.indices.filter { $0 > i && over[$0].overlaps(over[i]) }.map { places[$0].minY - gap }.min() ?? end
            return CGRect(x: place.minX, y: place.minY, width: place.width, height: below - place.minY)
        }
    }
}
