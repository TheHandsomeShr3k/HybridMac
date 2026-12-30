// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// Right before the game starts: it does not fit into the memory next to what is open. Its suitcase waits beside a car that is full of other luggage, one suitcase for each app that can be quit.
// Whether that is so, which apps they are and how much the game needs with these settings comes from the core (kern/passt.py). Their names are shown here and written down nowhere.
import SwiftUI

extension Status.Popup {
    /// In GB: what the Mac has, what the game needs, what macOS and everything small holds, and the apps that can be quit, the largest first
    struct Memory: Decodable, Sendable {
        struct App: Decodable, Sendable, Identifiable { let name: String; let gb: Double; var id: String { name } }
        let mac: Int
        let game, macos, other: Double
        let apps: [App]

        func held(by names: Set<String>) -> Double { apps.reduce(0) { $0 + (names.contains($1.name) ? $1.gb : 0) } }
        /// Does the game fit once these are gone?
        func fits(without names: Set<String>) -> Bool { game + macos + other + apps.reduce(0) { $0 + $1.gb } - held(by: names) <= Double(mac) }
    }
}

extension Starter {
    /// Asked before each start: does the game fit next to what is open? nil is a yes. So is a core that does not know the question or cannot tell: it only ever keeps the game waiting for a good reason.
    /// `never`: nobody wants to be asked that again
    func room(never: Bool) async -> Status.Popup? {
        struct Room: Decodable { let popup: Status.Popup? }
        let room = try? await core?.ask(["room", "--json"] + (never ? ["--never"] : []), as: Room.self)
        return room?.popup.flatMap { $0.memory?.apps.isEmpty == false ? $0 : nil }
    }

    /// What was clicked in it. `quit`: the apps are gone, `anyway`: they stay, `never`: they stay, and nobody wants to be asked again, `no`: no game now
    func answer(memory popup: Status.Popup, _ what: String) {
        guard self.popup?.id == popup.id else { return }        // twice in a row
        self.popup = nil
        guard what != "no" else { return }
        play(warned: what == "quit" ? "quit" : "anyway", never: what == "never")
    }
}

extension Outside {
    /// The name of an app as the core knows it: that of its folder
    @MainActor static func open(_ names: Set<String>) -> [NSRunningApplication] {
        NSWorkspace.shared.runningApplications.filter { !$0.isTerminated && names.contains($0.bundleURL?.deletingPathExtension().lastPathComponent ?? "") }
    }

    /// Quits apps the way ⌘Q does, so that each of them can still ask whether to save. Gives those that are open after so many seconds
    @MainActor static func leave(_ names: Set<String>, within seconds: Int = 15) async -> Set<String> {
        for app in open(names) { app.terminate() }
        for _ in 0..<seconds * 5 where !open(names).isEmpty { try? await Task.sleep(for: .milliseconds(200)) }
        return names.filter { !open([$0]).isEmpty }
    }
}

private func gb(_ amount: Double) -> String { amount >= 9.95 ? "\(Int(amount.rounded()))" : String(format: "%.1f", amount) }

struct MemorySheet: View {
    @Environment(Starter.self) private var starter
    @Environment(\.accessibilityReduceMotion) private var still
    @Held private var awake = false             // as in PopupSheet: what comes sooner was meant for the window under it
    @Held private var picked: Set<String>       // these are to go. None: all of them
    @Held private var leaving = false
    @Held private var open: Set<String> = []    // these did not go
    let popup: Status.Popup
    let memory: Status.Popup.Memory

    /// `picked`: for a picture of it (pruefen/Picture.swift)
    init(popup: Status.Popup, memory: Status.Popup.Memory, picked: Set<String> = []) {
        (self.popup, self.memory) = (popup, memory)
        _picked = State(initialValue: picked)
    }

    private var going: Set<String> { picked.isEmpty ? Set(memory.apps.map(\.name)) : picked }

    var body: some View {
        Sheet(title: popup.title, width: 640.pt) {
            Text(popup.text.together).lines(.plain)
            Luggage(memory: memory, picked: picked) { name in
                withAnimation(still ? nil : .spring(duration: 0.35, bounce: 0.25)) { picked.formSymmetricDifference([name]) }
                open = []
            }
            .disabled(leaving).frame(height: Luggage.size.height.pt).clipShape(Look.corner(Look.Banner.radius))
            HStack(alignment: .top, spacing: Look.Banner.gap) {
                Sign(open.isEmpty && memory.fits(without: going) ? .fine : .note).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 3.pt) {
                    Text(verbatim: said.together).lines(.strong)
                    Text("Click a suitcase to take only that one out. Quitting works like ⌘Q, so every app can still ask you to save.".together).lines(.small).foregroundStyle(.textSoft)
                }
            }
            HStack(spacing: Look.Sheet.between) {
                Button("Don't ask again") { starter.answer(memory: popup, "never") }.buttonStyle(.plain).lettering(.small).foregroundStyle(.textSoft).underline()
                Spacer(minLength: 0)
                Button("Cancel") { starter.answer(memory: popup, "no") }.keyboardShortcut(awake ? .cancelAction : nil)
                Button("Start anyway") { starter.answer(memory: popup, "anyway") }
                // Not with Return: nobody quits their apps by accident
                Button { quit() } label: { Text(verbatim: title) }.buttonStyle(.push(.main))
            }
            .disabled(leaving).allowsHitTesting(awake)
        }
        .background(NotInTheWay()).interactiveDismissDisabled()
        .task {
            try? await Task.sleep(for: .milliseconds(500))
            awake = true
        }
    }

    private var title: String {
        if leaving { return "Quitting …" }
        let names = going.sorted()
        return names.count == 1 ? "Quit \(names[0]) and start" : picked.isEmpty ? "Quit all \(names.count) and start" : "Quit \(names.count) and start"
    }

    private var said: String {
        if let name = open.sorted().first { return open.count == 1 ? "\(name) is still open. Maybe it is asking you something." : "\(open.sorted().joined(separator: " and ")) are still open. Maybe they are asking you something." }
        let free = "That frees \(gb(memory.held(by: going))) GB"
        return memory.fits(without: going) ? free + ", and then the game fits." : free + ". " + (popup.points.first ?? "It stays tight.")
    }

    private func quit() {
        let names = going
        (leaving, open) = (true, [])
        Task {
            let left = await starter.installer.outside.leave(names)
            (leaving, open) = (false, left)
            if left.isEmpty { starter.answer(memory: popup, "quit") }
        }
    }
}

/// The car and what is in it. A click on a suitcase puts it on the pavement, and another one puts it back.
struct Luggage: View {
    static let size = CGSize(width: 592, height: 262)
    private static let ground: CGFloat = 226, deck: CGFloat = 171
    private static let sky = [Seaside.Wave(y: 46, swings: [6, -5, 5, -6, 5, -5, 4], paint: .sky2, width: size.width), Seaside.Wave(y: 92, swings: [-4, 5, -4, 5, -5, 4], paint: .sky3, width: size.width),
                              Seaside.Wave(y: 132, swings: [3, -4, 4, -3, 4, -2, 3], paint: .sky4, width: size.width)]
    let memory: Status.Popup.Memory
    let picked: Set<String>
    let click: (String) -> Void

    var body: some View {
        GeometryReader { place in
            let unit = place.size.width / Self.size.width
            ZStack(alignment: .topLeading) {
                Canvas { context, _ in draw(in: context) }.accessibilityHidden(true)
                ForEach(memory.apps) { suitcase($0) }
                GameCase(amount: "\(gb(memory.game)) GB").frame(width: 122, height: 112).position(x: 72, y: Self.ground - 56)
                    .accessibilityElement(children: .ignore).accessibilityLabel("The game needs \(gb(memory.game)) GB")
            }
            .frame(width: Self.size.width, height: Self.size.height).scaleEffect(unit, anchor: .topLeading)
        }
    }

    /// They lie on each other, the largest at the bottom, in the car or beside it
    private func suitcase(_ app: Status.Popup.Memory.App) -> some View {
        let out = picked.contains(app.name), pile = memory.apps.filter { picked.contains($0.name) == out }, i = pile.firstIndex { $0.id == app.id } ?? 0, n = memory.apps.firstIndex { $0.id == app.id } ?? 0
        let high = min(46, 158 / CGFloat(max(pile.count, 1))), wide = min(156, 118 + 14 * app.gb)
        return Button { click(app.name) } label: { Suitcase(app: app, paint: Suitcase.paints[n % Suitcase.paints.count]).frame(width: wide, height: high - 3) }
            .buttonStyle(Single(style: Lifted())).rotationEffect(.degrees([0, -1.6, 1.8, -1.2, 1.5][n % 5]))
            .position(x: (out ? 505 : 219) + [0, 5, -4, 3, -2][n % 5], y: (out ? Self.ground - 1 : Self.deck) - high / 2 - high * CGFloat(i))
            .accessibilityLabel("\(app.name), \(gb(app.gb)) GB").accessibilityAddTraits(out ? .isSelected : []).accessibilityHint(out ? "It is taken out. Click to put it back." : "Click to take only this one out.")
            .help(out ? "Put it back" : "Take it out")
    }

    private struct Lifted: ButtonStyle {
        @Held private var over = false
        func makeBody(configuration: Configuration) -> some View {
            configuration.label.contentShape(.rect).modifier(FocusRing(radius: 8)).scaleEffect(configuration.isPressed ? 0.97 : over ? 1.04 : 1).onHover { over = $0 }.animation(Look.quick, value: over)
        }
    }

    private func draw(in c: GraphicsContext) {
        c.fill(Path(CGRect(origin: .zero, size: Self.size)), .dusk)
        for wave in Self.sky { c.fill(wave.path(in: Self.size), wave.paint) }
        c.sun(474, 118, radius: 44)
        c.city(0, 168, width: Self.size.width)
        c.box(0, 166, 592, 40, .sea1)
        c.box(0, 182, 592, 30, .sea2)
        c.box(438, 174, 74, 3, .glint, radius: 1.5)
        c.box(456, 181, 42, 3, .glint, radius: 1.5)
        c.box(0, 196, 592, 30, .foam)
        c.box(0, 200, 592, 30, .sand)
        c.palm(14, 206, height: 128, lean: -10)
        c.palm(570, 208, height: 150, lean: 12)
        c.box(0, 221, 592, 8, .pavement)
        c.box(0, 229, 592, 40, .road)
        for x in stride(from: CGFloat(-10), to: 600, by: 74) { c.box(x, 246, 40, 5, .roadDash, radius: 2.5) }
        var moved = c
        moved.translateBy(x: -27, y: 0)
        car(in: moved)
    }

    private func car(in c: GraphicsContext) {
        func p(_ x: CGFloat, _ y: CGFloat) -> CGPoint { CGPoint(x: x, y: y) }
        func area(_ corners: [CGPoint], _ paint: Paint) { c.fill(Path { $0.addLines(corners); $0.closeSubpath() }, paint) }
        let low = Self.ground + 9
        c.fill(Path(ellipseIn: CGRect(x: 166, y: low - 6, width: 266, height: 13)), with: .style(Paint.tyre.opacity(0.35)))
        c.box(318, 160, 18, 34, .trunk, radius: 7)
        area([p(352, 178), p(334, 147), p(341, 145), p(372, 178)], .carGlass)
        c.stroke(Path { $0.addLines([p(353, 179), p(334, 146)]) }, with: .style(Paint.onRoad), style: StrokeStyle(lineWidth: 3.6, lineCap: .round))
        c.fill(Path { body in
            body.move(to: p(170, 214))
            body.addCurve(to: p(178, 180), control1: p(163, 200), control2: p(166, 183))
            body.addLine(to: p(352, 176))
            body.addCurve(to: p(432, 188), control1: p(388, 175), control2: p(420, 177))
            body.addCurve(to: p(434, 211), control1: p(440, 195), control2: p(439, 205))
            body.addLine(to: p(170, 219))
            body.closeSubpath()
        }, .neonA)
        area([p(168, 204), p(438, 198), p(434, 212), p(170, 220)], .dot)
        area([p(176, 193), p(434, 188), p(434, 191), p(176, 196)], .onRoad)
        c.box(424, 186, 12, 9, .glint, radius: 4)
        c.box(168, 187, 9, 11, .rearLight, radius: 3)
        c.stroke(Path { $0.addLines([p(312, 179), p(309, 208)]) }, with: .style(Paint.trunk.opacity(0.5)), lineWidth: 1.6)
        for x: CGFloat in [218, 389] {
            for (radius, paint) in [(22, Paint.tyre), (12, .onRoad), (4.5, .tyre)] as [(CGFloat, Paint)] { c.disc(x, low - 20, radius: radius, paint) }
        }
    }
}

/// Always in light colours, as what is written on them is always dark
private struct Suitcase: View {
    static let paints = [0xFF9EC6, 0xFFD27A, 0x5FD3CF, 0xCDB9F5, 0xFFA978].map { Paint($0, $0) }
    let app: Status.Popup.Memory.App
    let paint: Paint

    var body: some View {
        let shape = Look.corner(8)
        ZStack {
            shape.fill(paint)
            HStack {
                Rectangle().frame(width: 6)
                Spacer()
                Rectangle().frame(width: 6)
            }
            .foregroundStyle(.ink.opacity(0.18)).padding(.horizontal, 12)
            shape.strokeBorder(.ink.opacity(0.35), lineWidth: 2)
            HStack(spacing: 6) {
                Image(nsImage: Outside.open([app.name]).first?.icon ?? NSWorkspace.shared.icon(for: .applicationBundle)).resizable().interpolation(.high).aspectRatio(contentMode: .fit).frame(maxWidth: 25, maxHeight: 25)
                VStack(alignment: .leading, spacing: -1) {
                    Text(verbatim: app.name).lineLimit(1).truncationMode(.tail)
                    Text(verbatim: "\(gb(app.gb)) GB").monospacedDigit()
                }
                .font(.system(size: 12, weight: .heavy, design: .rounded)).foregroundStyle(.ink)
                Spacer(minLength: 0)
            }
            .padding(.leading, 23).padding(.trailing, 20)
        }
        .overlay(alignment: .trailing) { Look.pill.strokeBorder(.ink.opacity(0.7), lineWidth: 3).frame(width: 9, height: 20).offset(x: 6) }
    }
}

/// The big one stands on the pavement and waits
private struct GameCase: View {
    let amount: String

    var body: some View {
        let shape = Look.corner(12)
        ZStack {
            shape.fill(.on)
            VStack(spacing: 13) { ForEach(0..<6, id: \.self) { _ in Rectangle().fill(.ink.opacity(0.13)).frame(height: 3) } }
            shape.strokeBorder(.ink.opacity(0.4), lineWidth: 2.5)
            VStack(spacing: 0) {
                Text("The game").font(.system(size: 15, weight: .heavy, design: .rounded))
                Text(verbatim: amount).font(.system(size: 25, weight: .black, design: .rounded))
            }
            .foregroundStyle(.ink).padding(.horizontal, 9).padding(.vertical, 5).background(Look.corner(8).fill(.glint)).rotationEffect(.degrees(-4))
        }
        .overlay(alignment: .top) { Look.corner(6).strokeBorder(.ink.opacity(0.75), lineWidth: 4).frame(width: 40, height: 18).offset(y: -13) }
        .overlay(alignment: .bottom) {
            HStack {
                Circle().frame(width: 11)
                Spacer()
                Circle().frame(width: 11)
            }
            .foregroundStyle(.tyre).padding(.horizontal, 14).offset(y: 6)
        }
    }
}
