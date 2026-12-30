// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The page Controls. One part has the controller or the keyboard with everything it does in the game, the other what can be set and tried on it. Each fits into a window.
import SwiftUI

/// The card at the top. Its rows: which part of the page and which controller, where in the game, and the controller itself. With the other part it is only the first and how the
/// controller is connected, and the cards with what can be set are below it.
struct ControlsCard: View {
    @Environment(Starter.self) private var starter
    @Environment(\.isLow) private var low
    @Environment(\.isTold) private var told
    @Held private var width: CGFloat = 0
    let controls: Controls

    var body: some View {
        let m = Look.Controls.self
        VStack(spacing: low ? m.gapsLow : m.gaps) {
            HStack(spacing: Look.Card.gap) {
                Choices(title: "What to see here", values: parts, selected: controls.part.rawValue, layout: AnyLayout(HStackLayout(spacing: 0))) { controls.part = .init(rawValue: $0) ?? .buttons } style: {
                    Place(chosen: $0.id == controls.part.rawValue)
                } face: { Text($0.name) }
                .padding(m.frameSide).overlay { Look.pill.strokeBorder(.ring, lineWidth: Look.chosenLine) }
                .fixedSize().frame(maxWidth: .infinity, alignment: .leading)
                Segments(title: "What is shown", values: devices, selected: id(controls.shown), marked: Set(controls.hub.pads.map(\.kind.rawValue))) { new in
                    (controls.choosing, controls.key) = (nil, nil)
                    controls.stopCalibrating()
                    controls.picked = PadKind(rawValue: new).map { .pad($0) } ?? .keys
                }
                .fixedSize()
                Button("Undo all", action: undoAll).disabled(!changed).fixedSize().frame(maxWidth: .infinity, alignment: .trailing)
            }
            if controls.part == .buttons { board } else if !told { Caption(connection) }
        }
        .padding(low ? m.insideLow : m.inside).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .modifier(Cardboard())
        .onAppear { listen() }
        .onDisappear {
            (controls.choosing, controls.key) = (nil, nil)
            controls.stopCalibrating()
            controls.hub.listen(to: nil)
        }
        .onChange(of: controls.shown) { listen() }
    }

    private var board: some View {
        Group {
            if let status = controls.status {
                HStack(spacing: Look.Card.gap) {
                    Color.clear.frame(maxWidth: .infinity, maxHeight: 1)
                    Choices(title: "Where in the game", values: status.situations.map { .init($0.id, $0.title) }, selected: controls.situation, layout: AnyLayout(HStackLayout(spacing: 0))) { controls.situation = $0 } style: {
                        Place(chosen: $0.id == controls.situation)
                    } face: { Text($0.name) }
                    .fixedSize()
                    Group {
                        if status.schemes.count > 1 {
                            PopUp(title: "Control scheme in the game", values: status.schemes.map { .init($0.id, $0.name) }, selected: status.scheme, kind: .small) { controls.set(scheme: $0) }
                                .help("Has to be the same as in the game: Pause, Settings, Control Scheme.").disabled(controls.isLocked)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .trailing)
                }
            }
            Color.clear.frame(height: 0).onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
            if width > 0 {
                Group {
                    switch controls.shown {
                    case .pad(let kind): if controls.status != nil { PadBoard(kind: kind, controls: controls, width: width) }
                    case .keys: KeysBoard(controls: controls, width: width)
                    }
                }
                .frame(minWidth: 0, maxWidth: .infinity)        // or it would hold the card as wide as it was, and a window made smaller would cut it off
            }
            if case .pad(let kind) = controls.shown, let status = controls.status {
                let missing = controls.missing(kind)
                if !status.blocked.isEmpty { Caption(status.blocked) } else if !missing.isEmpty {
                    Label("No button does this now: " + missing.joined(separator: ", "), systemImage: "exclamationmark.triangle.fill").lettering(.small).foregroundStyle(.danger)
                } else if !told {
                    if let stick = controls.hub.turned { Caption("macOS makes its \(stick.rawValue) stick the D-pad: System Settings, Game Controllers. In the game it stays a stick.") } else {
                        Caption([connection + ".", status.note].filter { !$0.isEmpty }.joined(separator: " "))
                    }
                }
            }
        }
    }

    private func listen() { if case .pad(let kind) = controls.shown { controls.hub.listen(to: kind) } else { controls.hub.listen(to: nil) } }

    private func id(_ shown: Controls.Shown) -> String { if case .pad(let kind) = shown { kind.rawValue } else { Starter.keyboard } }

    private var devices: [Status.Value] {
        let other = controls.shown == .pad(.other) || controls.hub.pad(.other) != nil
        return PadKind.allCases.filter { $0 != .other || other }.map { .init($0.rawValue, $0.name) } + [.init(Starter.keyboard, "Keyboard and mouse")]
    }

    private var parts: [Status.Value] { [.init(Controls.Part.buttons.rawValue, controls.shown == .keys ? "Keys" : "Buttons"), .init(Controls.Part.settings.rawValue, "Settings")] }

    private var connection: String {
        guard case .pad(let kind) = controls.shown else { return "The keys of a MacBook" }
        guard let pad = controls.hub.pad(kind) else { return "Not connected" }
        return ["Connected", pad.battery.map { "battery \($0) %" + (pad.charging ? ", charging" : "") }].compactMap(\.self).joined(separator: " · ")
    }

    private var changed: Bool { if case .pad(let kind) = controls.shown { controls.isOwn(kind) && !controls.isLocked } else { (starter.keyChange?.own ?? 0) > 0 && starter.keyChange?.blocked == "" } }

    private func undoAll() { if case .pad(let kind) = controls.shown { controls.resetAll(kind) } else { controls.keys.reset() } }

    private struct Place: ButtonStyle {
        let chosen: Bool
        func makeBody(configuration: Configuration) -> some View { Face(chosen: chosen, down: configuration.isPressed, label: configuration.label) }

        private struct Face<Label: View>: View {
            @Held private var over = false
            let chosen, down: Bool
            let label: Label

            var body: some View {
                let m = Look.Controls.self
                label.lettering(m.placeName).lineLimit(1).foregroundStyle(chosen ? .onMain : over || down ? .text : .textSoft).padding(.horizontal, m.placeSide).frame(height: m.place)
                    .background { if chosen { Look.pill.fill(.main) } else if over || down { Look.pill.fill(.hover) } }
                    .modifier(FocusRing(radius: m.place / 2)).contentShape(.capsule).onHover { over = $0 }
            }
        }
    }
}

// MARK: The cards below

/// The sticks as they are now, and what helps one that is worn out
struct SticksCard: View {
    let kind: PadKind
    let controls: Controls

    var body: some View {
        let now = controls.hub.reading, kept = controls.settings(kind), dead = controls.deadZone(kind), calibration = controls.calibration
        Card(title: "Sticks") {} content: {
            HStack(spacing: 0) {
                ForEach([("Left", now.left, 0), ("Right", now.right, 1)], id: \.0) { side in
                    VStack(spacing: Look.Card.part) {
                        StickDial(at: side.1, dead: dead ?? 0.12, far: calibration.flatMap { $0.isResting ? nil : $0.far[side.2] })
                        Text(side.0).lettering(.small).foregroundStyle(.textSoft)
                    }
                    .frame(maxWidth: .infinity).accessibilityElement(children: .combine)
                }
            }
            HStack(spacing: Look.Card.gap) {
                if let calibration {
                    Button("Stop") { controls.stopCalibrating() }.fixedSize()
                    Caption(calibration.isResting ? "Let go of both sticks" : "Now move both once around, along the edge")
                } else {
                    Button("Calibrate") { controls.calibrate(kind) }.disabled(controls.hub.pad(kind) == nil).fixedSize()
                    if controls.hasOwnSticks(kind) {
                        Button("Undo") { controls.resetSticks(kind) }.help("Takes back the calibration and the dead zone.").accessibilityHint("Takes back the calibration and the dead zone.").fixedSize()
                    } else { Caption(controls.hub.pad(kind) == nil ? "Connect it first" : "Fixes a stick that drifts") }
                }
            }
            HStack(spacing: Look.Card.beside) {
                Text("Dead zone").lettering(.label).fixedSize()
                Slide(title: "Dead zone", value: Binding { (dead ?? 0.12) * 100 } set: { new in ["dead.left", "dead.right"].forEach { controls.set($0, String(format: "%.2f", new / 100), on: kind) } },
                      range: 0...40, step: 1, text: dead.map { "\(Int(($0 * 100).rounded())) %" } ?? "automatic")
                Text(dead.map { "\(Int(($0 * 100).rounded())) %" } ?? "auto").lettering(.label).monospacedDigit().fixedSize().frame(width: Look.Slider.number, alignment: .trailing).accessibilityHidden(true)
            }
            .frame(minHeight: Look.Card.row).help("Movements smaller than that do not count.")
            VStack(alignment: .leading, spacing: Look.Card.part) {
                Toggle("Swap sticks", isOn: flag("swap", kept?.swap)).toggleStyle(Check())
                Toggle("Up and down reversed", isOn: flag("invert", kept?.invert)).toggleStyle(Check())
            }
        }
        .disabled(controls.isLocked)
    }

    private func flag(_ key: String, _ kept: Bool?) -> Binding<Bool> { Binding { controls.isOn(key, kept ?? false, on: kind) } set: { controls.set(key, $0 ? "1" : "0", on: kind) } }
}

/// Where a stick is, and the dead zone in its middle. `far`: during calibration, where it has been already
private struct StickDial: View {
    @Environment(\.isTold) private var told
    let at: CGPoint
    let dead: Double
    let far: [Double]?

    var body: some View {
        let m = Look.Controls.self, much = max(1, hypot(at.x, at.y)), dial = told ? m.dialTold : m.dial, way = (dial - m.knob) / 2, middle = max(m.knob, dial * dead)
        ZStack {
            Circle().fill(.padLineGround).overlay { Circle().strokeBorder(.ring, lineWidth: Look.chosenLine) }
            Rectangle().fill(.track).frame(width: Look.line, height: dial * 0.8)
            Rectangle().fill(.track).frame(width: dial * 0.8, height: Look.line)
            if let far {
                ForEach(far.indices, id: \.self) { part in
                    if far[part] > 0 {
                        let start = 1 - Double(part + 1) / Double(far.count)       // clockwise from the right, and the parts go the other way
                        Circle().inset(by: Look.focusLine / 2).trim(from: start, to: start + 1 / Double(far.count)).stroke(.on, lineWidth: Look.focusLine * 1.6)
                    }
                }
            }
            Circle().stroke(.dot, style: StrokeStyle(lineWidth: Look.line, dash: [3.pt, 2.5.pt])).frame(width: middle, height: middle)
            Circle().fill(.on).frame(width: m.knob, height: m.knob).offset(x: at.x / much * way, y: -at.y / much * way)
        }
        .frame(width: dial, height: dial)
    }
}

/// How strong the triggers and the vibration are. Each can be off, and its slider stays where it was.
struct FeelCard: View {
    @Environment(\.isTold) private var told
    let kind: PadKind
    let controls: Controls

    var body: some View {
        let kept = controls.settings(kind)
        Card(title: kind.hasTriggers ? "Triggers and vibration" : "Vibration") {} content: {
            if kind.hasTriggers { row("Triggers", "trigger", kept?.trigger, ["resist.left", "resist.right"], kept?.resist.right ?? 0, .triggers) { controls.hub.feel(triggers: $0, on: kind) } }
            row("Vibration", "rumble", kept?.rumble, ["vibration"], kept?.vibration ?? 100, .vibration) { controls.hub.feel(vibration: $0, on: kind) }
            if !told { Caption(kind.hasTriggers ? "They push back when you shoot, brake hard and so on." : "The switch turns it off.") }
        }
        .disabled(controls.isLocked)
    }

    private func row(_ title: String, _ key: String, _ kept: Bool?, _ keys: [String], _ value: Int, _ what: PadHub.Feel, feel: @escaping (Int) -> Void) -> some View {
        let on = controls.isOn(key, kept, on: kind), number = controls.number(keys[0], value, on: kind)
        return HStack(spacing: Look.Card.gap) {
            Toggle(title, isOn: Binding { on } set: { controls.set(key, $0 ? "on" : "off", on: kind) }).toggleStyle(Switch())
            Text(title).lettering(.label).frame(width: Look.Controls.title, alignment: .leading).accessibilityHidden(true)
            Slide(title: "\(title), strength", value: Binding { Double(number) } set: { new in keys.forEach { controls.set($0, String(Int(new)), on: kind) } }, range: 0...100, step: 5, text: "\(number) %").disabled(!on)
            Text("\(number) %").lettering(.label).monospacedDigit().foregroundStyle(on ? .text : .textSoft).fixedSize().frame(width: Look.Slider.number, alignment: .trailing).accessibilityHidden(true)
            Button("Feel it") { feel(number) }.disabled(!on || controls.hub.pad(kind) == nil || controls.hub.feeling == what).buttonStyle(.push(.small)).fixedSize().accessibilityLabel("Feel it: \(title)")
        }
        .frame(minHeight: Look.Card.row)
    }
}

/// The colour of the light bar
struct LightCard: View {
    static let colours = [("#2F6BFF", "Blue"), ("#FFFFFF", "White"), ("#FF3B4E", "Red"), ("#FF9F2E", "Orange"), ("#35C759", "Green"), ("#17C9C0", "Turquoise"), ("#9B5CFF", "Purple"), ("#FF5FA8", "Pink")]
    @Environment(\.isTold) private var told
    let kind: PadKind
    let controls: Controls

    var body: some View {
        let light = controls.light(kind), on = light != "off", own = Color(hex: light).flatMap { colour in Self.colours.contains { $0.0 == light } ? nil : colour }
        Card(title: "Light") {
            Spacer(minLength: 0)
            Toggle("Light", isOn: Binding { on } set: { if $0 { controls.lightBack(on: kind) } else { controls.set(light: "off", on: kind) } }).toggleStyle(Switch())
        } content: {
            Choices(title: "Colour", values: Self.colours.map { .init($0.0, $0.1) }, selected: light, layout: AnyLayout(HStackLayout(spacing: Look.Controls.swatches))) { controls.set(light: $0, on: kind) } style: {
                Swatch(colour: Color(hex: $0.id) ?? .clear, chosen: $0.id == light)
            } face: { Text($0.name).hidden() }
            .disabled(!on).padding(.vertical, Look.Card.part)
            Flow {
                Button("Other colour…") { ColourPanel.shared.open(light) { controls.set(light: $0, on: kind) } }.disabled(!on)
                Button("Automatic") { controls.set(light: "auto", on: kind) }.disabled(!on || light == "auto")
                if let own { Circle().fill(own).frame(width: Look.Controls.swatch, height: Look.Controls.swatch).accessibilityHidden(true) }
            }
            if !told { Caption(!on ? "It is off." : light == "auto" ? "Automatic is a dim blue." : "Your controller shows it at once.") }
        }
        .disabled(controls.isLocked)
        .onChange(of: kind) { ColourPanel.shared.close() }.onDisappear { ColourPanel.shared.close() }       // or it would go on changing this one
    }

    private struct Swatch: ButtonStyle {
        @Environment(\.isEnabled) private var enabled
        let colour: Color
        let chosen: Bool

        func makeBody(configuration: Configuration) -> some View {
            let size = Look.Controls.swatch
            configuration.label.frame(width: size, height: size).background { Circle().fill(colour).overlay { Circle().strokeBorder(.line, lineWidth: Look.chosenLine) } }
                .overlay { if chosen { Circle().strokeBorder(.text, lineWidth: Look.focusLine).padding(-Look.focusLine * 1.6) } }
                .compositingGroup().opacity(enabled ? 1 : Look.faded).modifier(FocusRing(radius: size / 2)).contentShape(.circle)
        }
    }
}

/// Only for a Nintendo controller: its A is where the B of the others is.
struct LettersCard: View {
    let controls: Controls

    var body: some View {
        Card(title: "A and B") {} content: {
            HStack(spacing: Look.Card.beside) {
                Toggle("As printed on the buttons", isOn: Binding { controls.asPrinted } set: { controls.set(asPrinted: $0) }).toggleStyle(Switch())
                Text("As printed on the buttons").lettering(.label).accessibilityHidden(true)
            }
            .frame(minHeight: Look.Card.row)
            Caption("Off: the lower button jumps, as on every other controller.")
        }
        .disabled(controls.isLocked)
    }
}

/// The paddles on the back of an Elite controller. The drawing shows it from the front.
struct PaddlesCard: View {
    @Environment(Starter.self) private var starter
    let kind: PadKind
    let controls: Controls

    var body: some View {
        let m = Look.Controls.self, spots = (1...4).map(PadSpot.paddle), has = controls.hub.hasPaddles(kind)
        Card(title: "Buttons on the back") {} content: {
            if has || spots.contains(where: { controls.changed($0, on: kind) }) {
                ForEach(spots, id: \.self) { spot in
                    Button { controls.choosing = spot } label: {
                        HStack(spacing: m.gap) {
                            SpotSign(kind: kind, spot: spot).frame(width: m.sign)
                            ActWords(act: controls.act(spot, on: kind)).frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .padding(.horizontal, m.side).frame(height: m.choice)
                    }
                    .buttonStyle(Single(style: PadFace(pressed: controls.hub.paddles.contains(spot.paddle) || controls.choosing == spot, changed: controls.changed(spot, on: kind))))
                    .accessibilityLabel(kind.name(spot)).accessibilityValue(controls.act(spot, on: kind).spoken)
                    .popover(isPresented: Binding { controls.choosing == spot } set: { if !$0, controls.choosing == spot { controls.choosing = nil } }, arrowEdge: .top) {
                        PadField(kind: kind, spot: spot, controls: controls).environment(starter).look(on: .popover)
                    }
                }
            }
            Caption(has ? "They do nothing by themselves. Click one, then choose what it does." : "An Elite controller has up to four. Connect it, then choose what they do.")
        }
        .disabled(controls.isLocked)
    }
}

private extension PadSpot { var paddle: Int { if case .paddle(let number) = self { number } else { 0 } } }

/// The colours of macOS. It tells every colour that somebody picks there.
@MainActor
final class ColourPanel: NSObject {
    static let shared = ColourPanel()
    private var tell: ((String) -> Void)?

    func open(_ now: String, tell: @escaping (String) -> Void) {
        let panel = NSColorPanel.shared
        self.tell = nil                     // the one it opens with is no choice
        panel.showsAlpha = false
        if let (r, g, b) = Controls.rgb(now) { panel.color = NSColor(srgbRed: r, green: g, blue: b, alpha: 1) }
        panel.setTarget(self)
        panel.setAction(#selector(picked))
        self.tell = tell
        panel.orderFront(nil)
    }

    func close() {
        tell = nil
        if NSColorPanel.sharedColorPanelExists { NSColorPanel.shared.orderOut(nil) }
    }

    @objc private func picked(_ panel: NSColorPanel) {
        guard let colour = panel.color.usingColorSpace(.sRGB) else { return }
        tell?("#" + [colour.redComponent, colour.greenComponent, colour.blueComponent].map { String(format: "%02X", Int(($0 * 255).rounded())) }.joined())
    }
}
