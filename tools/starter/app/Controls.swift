// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// What can be pressed, switched, dragged and chosen, and the rows for the options. How it looks stands in Look.swift. Which values
// exist, which are grey and why comes from the core.
import SwiftUI

/// `@State`, but always as the property wrapper it used to be. Since the macOS 27 SDK that name is a macro, and only Xcode has the
/// program that expands it. This way Apple's Command Line Tools are enough to build the app.
typealias Held<Value> = State<Value>

extension View {
    /// For the content of a window, a sheet or a popover: everything in it gets the type, the colours and the controls of this app.
    func look(on ground: Paint = .ground) -> some View { modifier(Dress(ground: ground)) }
}

private struct Dress: ViewModifier {
    let ground: Paint

    func body(content: Content) -> some View {
        content.lettering(.plain).foregroundStyle(.text).tint(Paint.on)
            .buttonStyle(.push).menuStyle(Unfolding()).toggleStyle(Check()).disclosureGroupStyle(Fold()).progressViewStyle(Still())
            .focusEffectDisabled()          // everything here has its own ring, see FocusRing
            .background(ground)
    }
}

/// The ring around what the keyboard is on. It has the colour of the text, so it is seen on every ground.
struct FocusRing: ViewModifier {
    @Environment(\.hasKeyboard) private var focused
    let radius: CGFloat

    func body(content: Content) -> some View {
        let away = 2 * Look.focusLine
        content.overlay { if focused { Look.corner(radius + away).strokeBorder(.text, lineWidth: Look.focusLine).padding(-away) } }
    }
}

/// Belongs around a control: it tells the ring in the style that the keyboard is on it. SwiftUI does not, `isFocused` stays false in there.
struct KeyboardStop: ViewModifier {
    @FocusState private var focused: Bool
    func body(content: Content) -> some View { content.focused($focused).environment(\.hasKeyboard, focused) }
}

private struct HasKeyboard: EnvironmentKey { static let defaultValue = false }

extension EnvironmentValues {
    var hasKeyboard: Bool {
        get { self[HasKeyboard.self] }
        set { self[HasKeyboard.self] = newValue }
    }
}

/// Makes a button style out of `style` for a single button, which is a stop for the Tab key. `.push` and `.textLink` are such ones.
struct Single<Style: ButtonStyle>: PrimitiveButtonStyle {
    let style: Style
    func makeBody(configuration: Configuration) -> some View { Button(configuration).buttonStyle(style).modifier(KeyboardStop()) }
}

// MARK: Buttons

/// A button that stands on a hard edge and goes down onto it when it is pressed. The kinds are in Look.swift.
struct Push: ButtonStyle {
    var kind = Kind.normal
    var arrow: String?                      // of a button with a menu

    func makeBody(configuration: Configuration) -> some View { Face(kind: kind, arrow: arrow, configuration: configuration) }

    private struct Face: View {
        @Environment(\.isEnabled) private var enabled
        @Environment(\.colorSchemeContrast) private var contrast
        @Environment(\.accessibilityReduceMotion) private var still
        @Held private var over = false
        let kind: Kind
        let arrow: String?
        let configuration: Configuration

        var body: some View {
            let m = Zoomed(kind), shape = Look.corner(m.radius), down = configuration.isPressed
            HStack(spacing: m.gap + 1.pt) {
                configuration.label.labelStyle(Titled(kind: kind))
                if let arrow { Image(systemName: arrow).lettering(.symbol(9)).opacity(0.75).accessibilityHidden(true) }
            }
            .lettering(kind.lettering).lineLimit(1).foregroundStyle(enabled ? kind.title : .field)
            .padding(.leading, m.left).padding(.trailing, m.right).frame(minHeight: m.height)
            .background(!enabled ? .track : down || over ? kind.hover : kind.face, in: shape)
            .overlay { if contrast == .increased { shape.strokeBorder(enabled ? kind.title : .field, lineWidth: Look.line) } }
            .offset(y: down && !still ? m.depth : 0)
            .background { if enabled { shape.fill(kind.edge).offset(y: m.depth) } }
            .modifier(FocusRing(radius: m.radius))
            .contentShape(shape)
            .onHover { over = $0 }
            .animation(Look.quick, value: over)
            .animation(down ? nil : Look.quick, value: down)
        }
    }

    private struct Titled: LabelStyle {
        let kind: Kind

        func makeBody(configuration: Configuration) -> some View {
            HStack(spacing: kind.gap.pt) {
                configuration.icon.lettering(kind.symbol)
                configuration.title
            }
        }
    }
}

extension PrimitiveButtonStyle where Self == Single<Push> {
    static var push: Self { push(.normal) }
    static func push(_ kind: Push.Kind) -> Self { Single(style: Push(kind: kind)) }
}

/// Words that can be clicked, without a face around them.
struct TextLink: ButtonStyle {
    var underlined = true

    func makeBody(configuration: Configuration) -> some View { Face(underlined: underlined, configuration: configuration) }

    private struct Face: View {
        @Environment(\.isEnabled) private var enabled
        @Held private var over = false
        let underlined: Bool
        let configuration: Configuration

        var body: some View {
            configuration.label.lettering(.label).underline(underlined)
                .foregroundStyle(!enabled ? .field : over || configuration.isPressed ? .textSoft : .text)
                .modifier(FocusRing(radius: 4.pt))
                .contentShape(.rect)
                .onHover { over = $0 }
        }
    }
}

extension PrimitiveButtonStyle where Self == Single<TextLink> {
    static var textLink: Self { textLink() }
    static func textLink(underlined: Bool = true) -> Self { Single(style: TextLink(underlined: underlined)) }
}

/// A menu looks like a button with a small arrow. One with commands points down, one with values up and down.
struct Unfolding: MenuStyle {
    var kind = Push.Kind.normal
    var arrow = "chevron.down"

    func makeBody(configuration: Configuration) -> some View {
        Menu(configuration).menuStyle(.button).menuIndicator(.hidden).buttonStyle(Push(kind: kind, arrow: arrow)).fixedSize()
            .modifier(KeyboardStop())
    }
}

/// Something to fold out. The whole title is the button.
struct Fold: DisclosureGroupStyle {
    func makeBody(configuration: Configuration) -> some View {
        VStack(alignment: .leading, spacing: 6.pt) {
            Button { configuration.isExpanded.toggle() } label: {
                HStack(spacing: Look.Fold.gap) {
                    Image(systemName: configuration.isExpanded ? "chevron.down" : "chevron.right").lettering(.symbol(10)).frame(width: Look.Fold.arrow).accessibilityHidden(true)
                    configuration.label
                }
                .frame(minHeight: 28.pt)
            }
            .buttonStyle(.textLink(underlined: false))
            .accessibilityValue(configuration.isExpanded ? "Open" : "Closed")
            if configuration.isExpanded { configuration.content }
        }
    }
}

// MARK: On and off

/// A switch. It has a tick while it is on, so that colour is not the only sign. Its title is only for VoiceOver: the row shows it.
struct Switch: ToggleStyle {
    func makeBody(configuration: Configuration) -> some View {
        Button { configuration.isOn.toggle() } label: { configuration.label }
            .buttonStyle(Single(style: Lever(on: configuration.isOn)))
            .accessibilityRepresentation { Toggle(isOn: configuration.$isOn) { configuration.label }.toggleStyle(.switch).labelsHidden() }
    }

    private struct Lever: ButtonStyle {
        let on: Bool
        func makeBody(configuration: Configuration) -> some View { Face(on: on, down: configuration.isPressed) }
    }

    private struct Face: View {
        @Environment(\.isEnabled) private var enabled
        @Environment(\.accessibilityReduceMotion) private var still
        let on, down: Bool

        var body: some View {
            let m = Look.Switch.self, knob = down ? m.pressed : m.knob
            Look.pill.fill(on ? .on : .off)
                .overlay(alignment: .leading) { if on { Image(systemName: "checkmark").lettering(m.sign).foregroundStyle(.onMark).padding(.leading, 9.pt) } }
                .overlay(alignment: on ? .trailing : .leading) {
                    Look.pill.fill(.knob).frame(width: knob, height: m.knob)
                        .background { Look.pill.fill(.ink.opacity(0.22)).offset(y: 2.pt) }
                        .padding(.horizontal, m.inset)
                }
                .frame(width: m.width, height: m.height)
                .compositingGroup().opacity(enabled ? 1 : Look.faded)           // as one picture, or what is covered shines through
                .modifier(FocusRing(radius: m.height / 2))
                .contentShape(.capsule)
                .animation(still ? nil : Look.slide, value: on)
        }
    }
}

/// A tick box with its title beside it.
struct Check: ToggleStyle {
    func makeBody(configuration: Configuration) -> some View {
        Button { configuration.isOn.toggle() } label: { configuration.label }
            .buttonStyle(Single(style: Box(on: configuration.isOn)))
            .accessibilityRepresentation { Toggle(isOn: configuration.$isOn) { configuration.label }.toggleStyle(.checkbox) }
    }

    private struct Box: ButtonStyle {
        let on: Bool
        func makeBody(configuration: Configuration) -> some View { Face(on: on, title: configuration.label) }
    }

    private struct Face<Title: View>: View {
        @Environment(\.isEnabled) private var enabled
        let on: Bool
        let title: Title

        var body: some View {
            let m = Look.Check.self, shape = Look.corner(m.radius)
            HStack(spacing: Look.Card.gap) {
                shape.fill(on ? .on : .card)
                    .overlay { if !on { shape.strokeBorder(.field, lineWidth: Look.chosenLine) } }
                    .overlay { if on { Image(systemName: "checkmark").lettering(m.sign).foregroundStyle(.onMark) } }
                    .frame(width: m.size, height: m.size)
                    .compositingGroup().opacity(enabled ? 1 : Look.faded)
                    .modifier(FocusRing(radius: m.radius))
                title.lettering(.tick).foregroundStyle(enabled ? .text : .field)
            }
            .contentShape(.rect)
        }
    }
}

// MARK: One of several

extension Status.Value {
    /// For choices that do not come from the options of the core
    init(_ id: String, _ name: String, text: String = "") { self.init(id: id, name: name, text: text, blocked: "", rule: false) }
}

/// The part all choices share whose values are all in sight. Like radio buttons they are one stop for the Tab key, and the arrow keys go
/// from value to value. A value that is not possible says why when the pointer rests on it, and to VoiceOver.
struct Choices<Style: ButtonStyle, Face: View>: View {
    @Environment(\.isEnabled) private var enabled
    @FocusState private var focused: Bool
    let title: String
    let values: [Status.Value]
    let selected: String
    let layout: AnyLayout
    let choose: (String) -> Void
    let style: (Status.Value) -> Style
    @ViewBuilder let face: (Status.Value) -> Face

    var body: some View {
        let here = values.firstIndex { $0.id == selected } ?? values.firstIndex(where: \.blocked.isEmpty)
        layout {
            ForEach(values) { value in
                Button { choose(value.id) } label: { face(value) }
                    .buttonStyle(style(value))
                    .focusable(false).environment(\.hasKeyboard, focused && value.id == here.map { values[$0].id })
                    .disabled(!value.blocked.isEmpty)
                    .help(value.blocked.isEmpty ? value.text : value.blocked)
                    .accessibilityHint(value.blocked)
                    .accessibilityAddTraits(value.id == selected ? .isSelected : [])
            }
        }
        .focusable(enabled && values.contains(where: \.blocked.isEmpty), interactions: .activate).focused($focused)
        .onMoveCommand { direction in
            guard let here else { return }
            let way = [.left, .up].contains(direction) ? values[..<here].reversed() : Array(values[(here + 1)...])
            if let next = way.first(where: \.blocked.isEmpty) { choose(next.id) }
        }
        .onKeyPress(.space) {
            if let here, values[here].id != selected, values[here].blocked.isEmpty { choose(values[here].id) }
            return .handled
        }
        .accessibilityElement(children: .contain).accessibilityLabel(title)
    }
}

/// A few short values side by side. The chosen one has a tick, a thicker border and another ground.
struct Segments: View {
    let title: String
    let values: [Status.Value]
    let selected: String
    var marked: Set<String> = []            // these have a green dot: they are connected
    let choose: (String) -> Void

    var body: some View {
        Choices(title: title, values: values, selected: selected, layout: AnyLayout(HStackLayout(spacing: Look.Pill.gap)), choose: choose) {
            Pill(chosen: $0.id == selected)
        } face: { value in
            if marked.contains(value.id) {
                HStack(spacing: Look.Controls.tagGap) {
                    Text(value.name)
                    Circle().fill(.on).frame(width: Look.Controls.dot, height: Look.Controls.dot)
                }
                .accessibilityElement(children: .ignore).accessibilityLabel("\(value.name), connected")
            } else { Text(value.name) }
        }
    }

    private struct Pill: ButtonStyle {
        let chosen: Bool

        func makeBody(configuration: Configuration) -> some View {
            HStack(spacing: Look.Pill.gap) {
                if chosen { Image(systemName: "checkmark").lettering(Look.Pill.sign).accessibilityHidden(true) }
                configuration.label.lettering(.label).lineLimit(1)
            }
            .padding(.leading, Look.Pill.side - (chosen ? 2.5.pt : 0)).padding(.trailing, Look.Pill.side - (chosen ? 0.5.pt : 0)).frame(height: Look.Pill.height)
            .modifier(Frame(chosen: chosen, down: configuration.isPressed, radius: Look.Pill.height / 2, quiet: .card))
        }
    }
}

/// Values that need a sentence each: one field below the other, with what the value means, or why it is not possible.
struct Tiles: View {
    @Environment(\.isEnabled) private var enabled
    let title: String
    let values: [Status.Value]
    let selected: String
    let choose: (String) -> Void

    var body: some View {
        Choices(title: title, values: values, selected: selected, layout: AnyLayout(VStackLayout(spacing: Look.Tile.between)), choose: choose) {
            Tile(chosen: $0.id == selected)
        } face: { value in
            let chosen = value.id == selected, possible = enabled && value.blocked.isEmpty, text = value.blocked.isEmpty ? value.text : value.blocked
            VStack(alignment: .leading, spacing: 2.pt) {
                HStack(spacing: 10.pt) {
                    Mark(chosen: chosen, possible: possible).frame(width: Look.Tile.text - 10.pt)
                    Text(value.name).lettering(.choice).foregroundStyle(possible ? .text : .field)
                }
                if !text.isEmpty { Text(text).lines(.smallInside).foregroundStyle(chosen && possible ? .text : .textSoft).padding(.leading, Look.Tile.text) }
            }
            .multilineTextAlignment(.leading).fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// The field a value stands in
struct Tile: ButtonStyle {
    let chosen: Bool

    func makeBody(configuration: Configuration) -> some View {
        configuration.label.padding(Look.Tile.inside).frame(maxWidth: .infinity, alignment: .leading)
            .modifier(Frame(chosen: chosen, down: configuration.isPressed, radius: Look.Tile.radius))
    }
}

/// The round mark in front of a value: a ring, and a tick in it when the value is chosen.
struct Mark: View {
    let chosen: Bool
    var possible = true

    var body: some View {
        let ink: Paint = possible ? .text : .field
        Circle().strokeBorder(chosen ? ink : possible ? .ring : .off, lineWidth: Look.chosenLine)
            .overlay { if chosen { Image(systemName: "checkmark").lettering(Look.Tile.sign).foregroundStyle(.card).padding(5.pt).background(ink, in: .circle) } }
            .frame(width: Look.Tile.ring, height: Look.Tile.ring).accessibilityHidden(true)
    }
}

/// The ground and border of a value: quiet, under the pointer, pressed or chosen. While nothing can be changed a chosen one is grey, but keeps its tick.
private struct Frame: ViewModifier {
    @Environment(\.isEnabled) private var enabled
    @Held private var over = false
    let chosen, down: Bool
    let radius: CGFloat
    var quiet: Paint?                       // its ground while nothing happens to it. Without one what is below shows through

    func body(content: Content) -> some View {
        let shape = Look.corner(radius), strong = chosen && enabled
        let ground: Paint? = strong ? .chosen : chosen ? .track : !enabled ? quiet : down ? .button : over ? .hover : quiet
        content.foregroundStyle(enabled ? .text : .field)
            .background { if let ground { shape.fill(ground) } }
            .overlay { shape.strokeBorder(strong ? .text : .line, lineWidth: strong ? Look.chosenLine : Look.line) }
            .modifier(FocusRing(radius: radius))
            .contentShape(shape)
            .onHover { over = $0 }
    }
}

/// One of many values, in a menu. Its button shows the chosen one, or `short` where the whole name is too long for a button.
struct PopUp: View {
    let title: String
    let values: [Status.Value]
    let selected: String
    var kind = Push.Kind.normal
    var short: String?
    var saysWhy = false                     // every grey line has its reason: around this menu there is no row that would give it
    var below: [Below] = []                 // what else can be set under the values, for the chosen one alone: a switch, or a choice with its name above it
    let choose: (String) -> Void
    struct Below { let title: String, values: [Status.Value], selected: String, set: (String) -> Void }

    var body: some View {
        let chosen = values.first { $0.id == selected }?.name ?? "", grey = values.filter { !$0.blocked.isEmpty }
        // A grey line of a menu has no help, so it says itself why. The row around it does so for what this Mac lacks, and once for all of them where
        // nothing is left to choose.
        let alone = grey.count > values.count - 2 && (saysWhy ? Set(grey.map(\.blocked)).count == 1 : grey.allSatisfy(\.rule))
        Menu(short ?? chosen) {
            Picker(title, selection: Binding { selected } set: { choose($0) }) {
                ForEach(values) { value in
                    Text(!alone && (value.rule || saysWhy) && !value.blocked.isEmpty ? "\(value.name): \(value.blocked)" : value.name).tag(value.id).selectionDisabled(!value.blocked.isEmpty)
                }
            }
            .pickerStyle(.inline).labelsHidden()
            .toggleStyle(.automatic)            // the menu ticks the chosen line itself: the tick box of this window would be a second tick
            ForEach(below, id: \.title) { more in
                Divider()
                if more.values.map(\.id) == ["on", "off"] {
                    Toggle(more.title, isOn: Binding { more.selected == "on" } set: { more.set($0 ? "on" : "off") }).toggleStyle(.automatic)
                } else {
                    Picker(more.title, selection: Binding { more.selected } set: { more.set($0) }) { ForEach(more.values) { Text($0.name).tag($0.id) } }
                        .pickerStyle(.inline).toggleStyle(.automatic)
                }
            }
        }
        .menuStyle(Unfolding(kind: kind, arrow: "chevron.up.chevron.down"))
        .accessibilityLabel(title).accessibilityValue(chosen)
    }
}

// MARK: How much

/// A slider. The mark on its track shows where 100 % is.
struct Slide: View {
    @Environment(\.isEnabled) private var enabled
    @FocusState private var focused: Bool
    @GestureState private var held = false
    @Held private var over = false
    let title: String
    @Binding var value: Double
    let range: ClosedRange<Double>
    let step: Double
    var mark: Double?
    let text: String                        // the value as VoiceOver says it

    private func set(_ new: Double) {
        let near = min(range.upperBound, max(range.lowerBound, (new / step).rounded() * step))
        if near != value { value = near }
    }

    var body: some View { GeometryReader { track(as: $0.size.width) }.frame(height: Look.Slider.knob) }

    private func track(as wide: CGFloat) -> some View {
        let m = Look.Slider.self, way = max(1, wide - m.knob), knob = held ? m.pressed : m.knob
        func place(_ value: Double) -> CGFloat { way * (min(range.upperBound, max(range.lowerBound, value)) - range.lowerBound) / (range.upperBound - range.lowerBound) }
        let x = place(value)
        return ZStack(alignment: .leading) {
            Look.pill.fill(.track).frame(height: m.track)
            if let mark { Look.pill.fill(.ring).frame(width: m.mark.width, height: m.mark.height).offset(x: place(mark) + (m.knob - m.mark.width) / 2) }
            Look.pill.fill(.on).frame(width: x + m.knob / 2, height: m.track)
            Circle().fill(held || over ? .button : .card).overlay { Circle().strokeBorder(.text, lineWidth: Look.chosenLine) }
                .background { Circle().fill(.edge).offset(y: 2.pt) }
                .frame(width: knob, height: knob)
                .modifier(FocusRing(radius: knob / 2)).environment(\.hasKeyboard, focused)
                .offset(x: x - (knob - m.knob) / 2)
        }
        .frame(width: wide, height: m.knob)
        .compositingGroup().opacity(enabled ? 1 : Look.faded)
        .contentShape(.rect)
        .onHover { over = $0 }
        .gesture(DragGesture(minimumDistance: 0).updating($held) { _, held, _ in held = true }.onChanged { drag in
            set(range.lowerBound + (drag.location.x - m.knob / 2) / way * (range.upperBound - range.lowerBound))
        })
        .focusable(interactions: .activate).focused($focused)
        .onMoveCommand { set(value + ([.left, .down].contains($0) ? -step : step)) }
        .accessibilityRepresentation { Slider(value: Binding { value } set: { set($0) }, in: range, step: step) { Text(title) }.accessibilityValue(text) }
    }
}

/// How far something is: a bar if that is known, a ring if not. Neither moves by itself: the game beside this window needs the Mac.
struct Still: ProgressViewStyle {
    var height = Look.Bar.height

    func makeBody(configuration: Configuration) -> some View {
        if let share = configuration.fractionCompleted {
            Look.pill.fill(.track)
                .overlay { if share > 0 { GeometryReader { Look.pill.fill(.on).frame(width: max($0.size.height, $0.size.width * min(1, share))) } } }
                .frame(height: height)
                .accessibilityRepresentation { ProgressView(value: share) { configuration.label }.progressViewStyle(.linear) }
        } else {
            HStack(spacing: Look.Card.gap) {
                Sign(.working)
                configuration.label
            }
            .accessibilityElement(children: .combine)
        }
    }
}

/// Something to type in. What it is for stands in it until then.
struct Entry: View {
    let title: String
    @Binding var text: String
    var lines = 1...1
    var above = Look.Field.above

    var body: some View {
        TextField(title, text: $text, prompt: Text(title).font(Lettering.plain.font).foregroundStyle(.textSoft), axis: lines.upperBound > 1 ? .vertical : .horizontal)
            .lineLimit(lines).accessibilityLabel(title).modifier(Field(above: above))
    }
}

/// The ground and border of a text field, with the ring while it is typed in.
struct Field: ViewModifier {
    @FocusState private var focused: Bool
    var above = Look.Field.above            // and as much below the text

    func body(content: Content) -> some View {
        let shape = Look.corner(Look.Field.radius)
        content.textFieldStyle(.plain).focused($focused)
            .padding(.horizontal, Look.Field.side).padding(.vertical, above).frame(minHeight: Look.Field.height)
            .background(.card, in: shape)
            .overlay { shape.strokeBorder(.field, lineWidth: Look.line) }
            .modifier(FocusRing(radius: Look.Field.radius)).environment(\.hasKeyboard, focused)
    }
}

// MARK: The options of the core

/// One option: name, a small "untested" where that is true, the control, and why a value is grey on this Mac. `note`: a sentence about it.
struct OptionRow: View {
    @Environment(Starter.self) private var starter
    let option: Status.Option
    var note = ""
    var reasons = true      // why something is grey; without it the card says so
    var explained = false   // a question mark beside the name says what it does
    var saysWhy = false     // its menu says it, see OptionControl

    /// Of a choice between sizes only what this Mac lacks: the rest follows from the other settings. A grey switch always says why, and so does
    /// a choice with nothing left to choose. Values that are grey for the same reason share a line.
    private var blocked: [Blocked] {
        let grey = option.values.filter { !$0.blocked.isEmpty }, lacking = grey.filter { !$0.rule || option.isSwitch }
        let alone = lacking.isEmpty && !grey.isEmpty && grey.count >= option.values.count - 1
        let lines: [Blocked] = (alone ? grey : lacking).reduce(into: []) { lines, value in
            if let same = lines.firstIndex(where: { $0.reason == value.blocked }) {
                lines[same].names += ", " + value.name
            } else {
                lines.append(Blocked(names: value.name, reason: value.blocked))
            }
        }
        return alone && lines.count == 1 || option.isSwitch ? lines.map { Blocked(names: "", reason: $0.reason) } : lines
    }

    private struct Blocked: Hashable { var names: String; let reason: String }

    var body: some View {
        let blocked = reasons ? blocked : []
        VStack(alignment: .leading, spacing: Look.Card.note) {
            VStack(alignment: .trailing, spacing: Look.Card.after) {
                OptionLine {
                    HStack(spacing: Look.Card.part) {
                        Text(option.title).lettering(.label).foregroundStyle(option.applies ? .text : .field)
                        if explained { Explained(options: [option]) }
                    }
                    Badge(option: option)
                    OptionControl(option: option, saysWhy: saysWhy).fixedSize()
                }
                if !option.values.isEmpty { Percent(option: option) }
            }
            let words = VStack(alignment: .leading, spacing: Look.Card.note) {
                ForEach(blocked, id: \.self) { Caption($0.names.isEmpty ? $0.reason : "\($0.names): \($0.reason)") }
                if !note.isEmpty { Caption(note) }
            }
            .frame(minWidth: Look.Card.words, idealWidth: Look.Card.words, maxWidth: .infinity, alignment: .leading).padding(.bottom, Look.Card.after)
            let others = option.buttons.count + (option.instead == nil ? 0 : 1), count = others + (option.get == nil ? 0 : 1)
            if count > 0 {
                ViewThatFits(in: .horizontal) {
                    if count == 1 { HStack(spacing: Look.Card.beside) { words; remedies.fixedSize() } }
                    VStack(alignment: .leading, spacing: Look.Card.note) { words; HStack(spacing: Look.Card.gap) { remedies }.padding(.vertical, Look.Card.part) }
                    if option.get != nil, others > 0 {              // the one button stays in sight, only the other ways go into a menu
                        VStack(alignment: .leading, spacing: Look.Card.note) { words; HStack(spacing: Look.Card.gap) { GetButton(option: option); Menu("More") { ways } }.padding(.vertical, Look.Card.part) }
                        VStack(alignment: .leading, spacing: Look.Card.note) { words; GetButton(option: option).padding(.top, Look.Card.part); Menu("More") { ways }.padding(.bottom, Look.Card.part) }
                    }
                    VStack(alignment: .leading, spacing: Look.Card.note) { words; Menu("Add \(option.title)") { remedies }.padding(.vertical, Look.Card.part) }
                }
            } else if !blocked.isEmpty || !note.isEmpty { words }
        }
        .help(option.text)
        .disabled(!option.applies)
    }

    /// What can be done about a value that is not possible
    @ViewBuilder private var remedies: some View {
        GetButton(option: option)
        ways
    }

    @ViewBuilder private var ways: some View {
        ForEach(option.buttons) { remedy in Button(remedy.title) { starter.addFSR4(asking: remedy.folder) } }
        if let other = option.instead { Button(other.title) { starter.set(other.option, to: .name(other.value)) } }
    }
}

/// Gets FSR 4 and AMD Redstone from their makers, where the core names the button. It says what is missing.
struct GetButton: View {
    @Environment(Starter.self) private var starter
    let option: Status.Option

    var body: some View { if let get = option.get { Button(get) { starter.getAMD() } } }
}

/// The name of an option, "untested" if there is one, and at the right end the control. If that is too much for one line, "untested" goes below the
/// name, and if it still is, the control goes below both. It stays the same control all the time, so the keyboard stays on it.
private struct OptionLine: Layout {
    private let row = Look.Card.row, beside = Look.Card.beside, between = 7.pt

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Void) -> CGSize { places(subviews, in: proposal.width).size }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Void) {
        for (view, corner) in zip(subviews, places(subviews, in: bounds.width).corners) {
            view.place(at: CGPoint(x: bounds.minX + corner.x, y: bounds.minY + corner.y), proposal: .unspecified)
        }
    }

    private func places(_ views: Subviews, in proposed: CGFloat?) -> (corners: [CGPoint], size: CGSize) {
        let sizes = views.map { $0.sizeThatFits(.unspecified) }, name = sizes.first!, control = sizes.last!, badge = sizes.count > 2 ? sizes[1] : .zero
        let line = name.width + (badge.width > 0 ? between + badge.width : 0), block = max(name.width, badge.width)
        let width = max(proposed ?? line + beside + control.width, block, control.width), free = width - beside - control.width
        let below = block > free, under = !below && line > free         // the control, and "untested"
        let words = under ? name.height + badge.height : max(name.height, badge.height), half = max(row, words) / 2
        // The middle of the control is where it says: the field with the keys has room above it that does not count (Keys.swift)
        let up = views.last!.dimensions(in: .unspecified)[VerticalAlignment.center], down = control.height - up
        let middle = below ? half : max(half, up), first = middle + (below ? half : max(half, down)), second = below ? max(row / 2, up) + max(row / 2, down) : 0
        func top(_ height: CGFloat) -> CGFloat { (2 * middle - height).rounded() / 2 }        // on a half point, or its lines would blur
        var corners = [CGPoint(x: 0, y: top(under ? words : name.height))]
        if sizes.count > 2 { corners.append(under ? CGPoint(x: 0, y: corners[0].y + name.height) : CGPoint(x: name.width + between, y: top(badge.height))) }
        corners.append(CGPoint(x: width - control.width, y: below ? first + max(row / 2, up) - up : ((middle - up) * 2).rounded() / 2))
        return (corners, CGSize(width: width, height: first + second))
    }
}

/// "untested" in small letters where that is true, with the reason when the pointer rests on it.
struct Badge: View {
    let option: Status.Option

    var body: some View {
        if option.applies, !option.badge.isEmpty { Text(option.badge).lettering(.small).foregroundStyle(.textSoft).help(option.remark) }
    }
}

struct OptionControl: View {
    @Environment(Starter.self) private var starter
    let option: Status.Option
    var saysWhy = false                     // see PopUp. A choice of several values is a menu then, however short: only its lines can say it
    var below: [Status.Option] = []         // see PopUp

    var body: some View {
        let value = starter.value(option)
        if let range = option.range {
            if let named = option.values.first {            // "The game's choice", or a number: its slider has a line of its own, see OptionRow
                Toggle(named.name, isOn: Binding { value.number == nil } set: { starter.set(option.id, to: $0 ? .name(named.id) : .number(range.high / 2)) })
                    .toggleStyle(Check())
            } else {
                Percent(option: option)
            }
        } else if option.isSwitch {
            let reason = option.values.first { $0.id == "on" }?.blocked ?? ""
            Toggle(option.title, isOn: Binding { value.name == "on" } set: { starter.set(option.id, to: .name($0 ? "on" : "off")) })
                .toggleStyle(Switch())
                .disabled(!reason.isEmpty).accessibilityHint(reason)
        } else if saysWhy || option.values.map(\.name.count).reduce(0, +) > 28 {
            let more = below.map { more in PopUp.Below(title: more.title, values: more.values, selected: starter.value(more).name) { starter.set(more.id, to: .name($0)) } }
            PopUp(title: option.title, values: option.values, selected: value.name, saysWhy: saysWhy, below: more) { starter.set(option.id, to: .name($0)) }.keysHelp(option)
        } else {
            Segments(title: option.title, values: option.values, selected: value.name) { starter.set(option.id, to: .name($0)) }
        }
    }
}

/// A slider in percent, or in times what it was at first, with its number, as long as the value is one.
struct Percent: View {
    @Environment(Starter.self) private var starter
    @Environment(\.isEnabled) private var enabled
    let option: Status.Option
    var longest = Look.Slider.width

    var body: some View {
        if let range = option.range, let number = starter.value(option).number {
            let times = range.times == true, share: Double = times || range.high > 2 ? 1 : 100
            let text = times ? "\(number.formatted(.number.precision(.fractionLength(0...2)).locale(Locale(identifier: "en_US"))))×" : "\(Int((number * share).rounded())) %"
            HStack(spacing: Look.Card.gap) {
                Slide(title: option.title, value: Binding { number } set: { starter.set(option.id, to: .number($0)) },
                      range: range.low...range.high, step: range.step, mark: times ? 1 : range.high * share > 100 ? 100 / share : nil, text: text)
                    .frame(idealWidth: Look.Slider.width, maxWidth: longest)
                Text(text).lettering(.label).monospacedDigit().foregroundStyle(enabled ? .text : .field).fixedSize().frame(width: Look.Slider.number, alignment: .trailing).accessibilityHidden(true)
            }
            .frame(minHeight: Look.Card.row)
        }
    }
}

extension Status.Option {
    var isSwitch: Bool { values.map(\.id) == ["on", "off"] }
    /// Nothing is left to choose. Its row says why.
    var isFixed: Bool { values.count > 1 && values.filter(\.blocked.isEmpty).count < 2 }

    /// What the core says about one of the values
    func text(of value: Setting) -> String { values.first { $0.id == value.name }?.text ?? "" }
}
