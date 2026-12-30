// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// What the pages and sheets are put together from: cards, messages, the bar with the tabs, the frame of a sheet, and small signs.
import SwiftUI

/// A piece of card: its ground, a thin border, and the hard edge below it instead of a soft shadow.
struct Cardboard: ViewModifier {
    var radius = Look.Card.radius
    var edge = Look.Card.edge
    var paint = Paint.card

    func body(content: Content) -> some View {
        let shape = Look.corner(radius)
        content.background(paint, in: shape)
            .overlay { shape.strokeBorder(.line, lineWidth: Look.line) }
            .background { shape.fill(.edge).offset(y: edge) }
    }
}

/// A group of things that belong together, with a heading. `corner`: what stands beside the heading, a switch for example.
/// `sticker`: a word on its edge. `stacked`: more of the same lies behind it.
struct Card<Corner: View, Content: View>: View {
    @Environment(\.isLow) private var low
    let title: String
    var sticker: Sticker?
    var stacked = false
    @ViewBuilder let corner: Corner
    @ViewBuilder let content: Content

    var body: some View {
        let m = Look.Card.self
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: m.gap) {
                // A title that is too long for its card takes two lines and does not push the switch out of it. It is asked first: a badge gives way before that
                Text(title).lettering(.heading).fixedSize(horizontal: false, vertical: true).layoutPriority(2).accessibilityAddTraits(.isHeader)
                corner.frame(height: m.title)       // a switch is a little higher than that, and the titles of two cards stay on one line
            }
            .frame(minHeight: m.title).padding(.bottom, low ? m.belowLow : m.below)
            VStack(alignment: .leading, spacing: m.gap) { content }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(low ? m.insideLow : m.inside)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .modifier(Cardboard())
        .overlay(alignment: .topTrailing) { sticker.padding(.leading, 120.pt).offset(x: -19.5.pt, y: -8.5.pt) }         // a long one breaks before it reaches the title
        .padding(.bottom, stacked ? m.stack : 0)
        .background(alignment: .bottom) {
            if stacked {
                ZStack(alignment: .bottom) {
                    ForEach(m.units.behind, id: \.inset) { sheet in
                        Color.clear.frame(height: 60.pt).modifier(Cardboard(edge: 2.pt, paint: sheet.paint)).padding(.horizontal, sheet.inset.pt).padding(.bottom, sheet.up.pt)
                    }
                }
            }
        }
        .accessibilityElement(children: .contain).accessibilityLabel(title)     // or VoiceOver reads across two cards that stand side by side
    }
}

extension Card where Corner == EmptyView {
    init(title: String, sticker: Sticker? = nil, stacked: Bool = false, @ViewBuilder content: () -> Content) {
        self.init(title: title, sticker: sticker, stacked: stacked, corner: { EmptyView() }, content: content)
    }
}

/// A word that was stuck on a card. `turn`: it says that it is your turn.
struct Sticker: View {
    let text: String
    var symbol = "checkmark.seal.fill"
    var turn = false

    var body: some View {
        HStack(spacing: 6.pt) {
            Image(systemName: turn ? "hand.point.up.left.fill" : symbol).lettering(.symbol(turn ? 13 : 14, .bold)).accessibilityHidden(true)
            Text(text).lettering(.sticker).fixedSize(horizontal: false, vertical: true)
        }
        .foregroundStyle(turn ? .ink : .onSticker)
        .padding(.horizontal, 12.pt).padding(.vertical, turn ? 6.pt : 8.pt).frame(minHeight: 30.pt)
        .background(turn ? .turn : .sticker, in: Look.corner(12.pt))
        .rotationEffect(.degrees(5), anchor: .leading)       // about its middle a long one rose out of the page
    }
}

/// "Your turn", beside the step that waits for you
struct Marker: View {
    let text: String

    var body: some View {
        Text(text).lettering(.marker).foregroundStyle(.ink).fixedSize()
            .padding(.horizontal, 10.pt).frame(height: 25.pt)
            .background(.turn, in: Look.corner(10.pt))
            .rotationEffect(.degrees(3))
    }
}

extension String {
    private static let pairs = [" × ", " GB", " MB", " Hz", " FPS", " ms", " min", " %", "FSR 4", " 4K"]
    /// A number and its unit stay on one line, and so does "FSR 4".
    var together: String { Self.pairs.reduce(self) { $0.replacing($1, with: $1.replacing(" ", with: "\u{A0}")) } }
}

/// A quiet sentence
struct Caption: View {
    let text: String
    init(_ text: String) { self.text = text.together }
    var body: some View { Text(text).lines(.small).foregroundStyle(.textSoft) }
}

/// Buttons side by side. What does not fit any more goes into the next line.
struct Flow: Layout {
    var gap = Look.Card.gap, lines = Look.Card.lines

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize { places(subviews, in: proposal.width ?? .infinity).size }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for (view, place) in zip(subviews, places(subviews, in: bounds.width).corners) {
            view.place(at: CGPoint(x: bounds.minX + place.x, y: bounds.minY + place.y), proposal: .unspecified)
        }
    }

    private func places(_ views: Subviews, in width: CGFloat) -> (corners: [CGPoint], size: CGSize) {
        var corners: [CGPoint] = [], x: CGFloat = 0, y: CGFloat = 0, size = CGSize.zero
        for view in views.map({ $0.sizeThatFits(.unspecified) }) {
            if x > 0, x + view.width > width { (x, y) = (0, size.height + lines) }
            corners.append(CGPoint(x: x, y: y))
            size = CGSize(width: max(size.width, x + view.width), height: max(size.height, y + view.height))
            x += view.width + gap
        }
        return (corners, size)
    }
}

/// Offers what is in it this height and no more.
struct Within: Layout {
    let height: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        subviews.first?.sizeThatFits(ProposedViewSize(width: proposal.width, height: height)) ?? .zero
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(width: bounds.width, height: height))
    }
}

/// A line between two parts of a card.
struct Line: View {
    var body: some View { Rectangle().fill(.line).frame(height: Look.line).accessibilityHidden(true) }
}

/// The text of a log, to scroll through and to select.
struct Printout: View {
    let text: String
    let height: CGFloat

    var body: some View {
        let shape = Look.corner(Look.Field.radius)
        ScrollView {
            Text(verbatim: text).lettering(.code).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, Look.Field.side).padding(.vertical, Look.Field.roomy)
        }
        .frame(height: height).background(.ground, in: shape).clipShape(shape)
        .overlay { shape.strokeBorder(.line, lineWidth: Look.line) }
    }
}

/// The round sign in front of a message or a step. `small`: in a row of steps
struct Sign: View {
    enum Kind: Equatable { case note, attention, full, trouble, done, number(Int), yours, open, working, fine, unknown, guarded, waiting, unguarded }
    let kind: Kind, small: Bool
    init(_ kind: Kind, small: Bool = false) { (self.kind, self.small) = (kind, small) }

    var body: some View {
        picture.accessibilityElement().accessibilityLabel(name).accessibilityAddTraits(.isStaticText)
    }

    @ViewBuilder private var picture: some View {
        switch kind {
        case .note: disc("info", .text, on: .chosen)
        case .attention: disc("exclamationmark", .ink, on: .turn)
        case .full: disc("externaldrive.badge.exclamationmark", .ink, on: .turn)
        case .done where small: Image(systemName: "checkmark.circle.fill").lettering(Look.Step.tick).foregroundStyle(.good)
        case .trouble: disc("exclamationmark.triangle.fill", .onDanger, on: .danger)
        case .done: disc("checkmark", .card, on: .good)
        case .yours: disc("hand.point.up.left.fill", .ink, on: .turn)
        case .number(let number): Text("\(number)").lettering(.sticker).foregroundStyle(.text).modifier(Disc(paint: .chosen))
        case .open: Circle().strokeBorder(.ring, lineWidth: Look.chosenLine).frame(width: Look.Sign.ring, height: Look.Sign.ring)
        case .working: Ring()
        case .fine: plain("checkmark.circle.fill", .good)
        case .unknown: plain("questionmark.circle", .textSoft)
        case .guarded: plain("lock.shield.fill", .good)
        case .waiting: disc("clock", .ink, on: .turn)
        case .unguarded: disc("exclamationmark.shield.fill", .ink, on: .turn)
        }
    }

    private func plain(_ symbol: String, _ paint: Paint) -> some View {
        Image(systemName: symbol).lettering(Look.Sign.plain).foregroundStyle(paint)
    }

    private func disc(_ symbol: String, _ paint: Paint, on ground: Paint) -> some View {
        Image(systemName: symbol).lettering(small ? Look.Sign.small : Look.Sign.symbol).foregroundStyle(paint).modifier(Disc(paint: ground, size: small ? Look.Step.sign : Look.Sign.disc))
    }

    private struct Disc: ViewModifier {
        let paint: Paint
        var size = Look.Sign.disc
        func body(content: Content) -> some View { content.frame(width: size, height: size).background(paint, in: .circle) }
    }

    private var name: String {
        switch kind {
        case .note: "Note"
        case .attention, .full: "Attention"
        case .trouble: "Problem"
        case .done: "Done"
        case .number(let number): "Step \(number)"
        case .yours: "Your turn"
        case .open: "Not started"
        case .working: "Working"
        case .fine, .guarded: "Good"
        case .unknown, .waiting: "Not ready"
        case .unguarded: "Attention"
        }
    }
}

/// The one thing a card is about: a sign, a few large words, and small print below them. `lines`: of the large words, if they may be cut off.
struct Fact: View {
    let kind: Sign.Kind
    let text: String
    var more: [String] = []
    var lines: Int?
    var middle = false                      // the sign beside the middle of it all, not beside the large words

    var body: some View {
        HStack(alignment: middle || more.isEmpty ? .center : .top, spacing: Look.Card.gap) {
            Sign(kind).alignmentGuide(.top) { $0.height / 2 - Look.Sign.middle }
            VStack(alignment: .leading, spacing: 0) {
                Text(text).lines(.lead).lineLimit(lines).truncationMode(.middle)
                ForEach(more, id: \.self) { Caption($0) }
            }
        }
        .accessibilityElement(children: .combine)
    }
}

/// Something is going on. It stands still on purpose: what moves is the text beside it, and only when there is news.
struct Ring: View {
    var size = Look.Sign.ring
    var paint: Paint?                       // on a button the colour of its title

    var body: some View {
        ZStack {
            Circle().stroke(paint.map { AnyShapeStyle($0.opacity(0.35)) } ?? AnyShapeStyle(.track), lineWidth: Look.Sign.stroke)
            Circle().trim(from: 0, to: 0.5).stroke(paint ?? .on, lineWidth: Look.Sign.stroke).rotationEffect(.degrees(-115))
        }
        .padding(Look.Sign.stroke / 2).frame(width: size, height: size).accessibilityHidden(true)
    }
}

/// A message across the page: a sign, a sentence, and what can be done about it.
struct Banner<Content: View>: View {
    let kind: Sign.Kind
    let text: String
    @ViewBuilder var content: Content

    init(_ kind: Sign.Kind, _ text: String, @ViewBuilder content: () -> Content) { (self.kind, self.text, self.content) = (kind, text, content()) }

    var body: some View {
        HStack(spacing: Look.Banner.gap) {
            Sign(kind)
            Text(text.together).lines(.plain).frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: Look.Card.gap) { content }.fixedSize()
        }
        .modifier(Strip())
    }
}

extension Banner where Content == EmptyView {
    init(_ kind: Sign.Kind, _ text: String) { self.init(kind, text) { EmptyView() } }
}

/// The card a message is written on
struct Strip: ViewModifier {
    func body(content: Content) -> some View {
        content.padding(Look.Banner.inside).frame(maxWidth: .infinity, minHeight: Look.Banner.height, alignment: .leading)
            .modifier(Cardboard(radius: Look.Banner.radius))
    }
}

/// The name of the app or of a page, with its dot.
struct Wordmark: View {
    let text: String
    var small = false

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: small ? 2.1.pt : 2.6.pt) {
            Text(text).lettering(small ? .page : .brand).lineLimit(1)
            Circle().fill(.dot).frame(width: small ? 9.5.pt : 12.pt, height: small ? 9.5.pt : 12.pt).accessibilityHidden(true)
        }
        .fixedSize()
        .accessibilityElement(children: .combine).accessibilityAddTraits(.isHeader)
    }
}

/// The top of a page with the small sky: its title, one sentence, and what stands in the corner.
struct PageHead<Corner: View>: View {
    let title, text: String
    @ViewBuilder let corner: Corner

    var body: some View {
        let m = Look.Page.self, up = Look.fit.flat ? m.up : 0
        GeometryReader { _ in
            ZStack(alignment: .topLeading) {
                Wordmark(text: title, small: true).frame(height: m.titleHeight).padding(.leading, -2.pt).padding(.top, m.title - up)  // a big letter begins right of its place
                Balanced { Text(text).lettering(.below).fixedSize(horizontal: false, vertical: true) }
                    .padding(.leading, 1.pt).padding(.trailing, m.free - 2 * Look.side).padding(.top, m.text - up)
                HStack(spacing: 10.pt) { corner }.frame(maxWidth: .infinity, alignment: .trailing).padding(.top, m.corner)
            }
            .padding(.horizontal, Look.side)
        }
    }
}

/// The moon and the sun at the top of the window. The app is as light or dark as macOS until somebody clicks there, and then it stays the way it was chosen. Whoever
/// comes back to what macOS has at that moment follows it again.
enum Daylight {
    static let key = "look"                                 // "light" or "dark", nothing as long as it does as macOS does
    /// For the menu in the game, which looks like the window (kern/umgebung.py)
    static let now: @Sendable () -> String = { Outside().kept(key) ?? "" }

    @MainActor static var isNight: Bool { NSApplication.shared.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua }

    /// For every window of the app, with its sheets and menus
    @MainActor static func show(_ look: String?) {
        NSApplication.shared.appearance = look == "dark" ? NSAppearance(named: .darkAqua) : look == "light" ? NSAppearance(named: .aqua) : nil
    }

    @MainActor static func turn(_ outside: Outside) {
        let night = !isNight
        show(nil)                                           // from here on `isNight` is what macOS has. Nothing is drawn in between
        let look = isNight == night ? nil : night ? "dark" : "light"
        show(look)
        outside.keep(key, look)
    }
}

/// The moon by day and the sun by night (Daylight). Both have the same room, so nothing beside them moves.
struct DaylightButton: View {
    @Environment(\.colorScheme) private var scheme
    let outside: Outside

    var body: some View {
        let night = scheme == .dark
        Button { Daylight.turn(outside) } label: {
            Label("Dark mode", systemImage: night ? "sun.max.fill" : "moon.fill").labelStyle(.iconOnly).lettering(Push.Kind.sky.symbol).frame(width: Look.Head.light)
        }
        .buttonStyle(.push(.sky)).fixedSize()
        .help(night ? "Light mode" : "Dark mode").accessibilityValue(night ? "On" : "Off").accessibilityAddTraits(.isToggle)
    }
}

/// Lines of about the same length: the text is as narrow as it can be without needing one line more.
struct Balanced: Layout {
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Void) -> CGSize {
        let full = subviews[0].sizeThatFits(proposal)
        var narrow = full.width / 2, wide = full.width
        while wide - narrow > 1 {
            let middle = (narrow + wide) / 2
            if subviews[0].sizeThatFits(ProposedViewSize(width: middle, height: nil)).height > full.height { narrow = middle } else { wide = middle }
        }
        return CGSize(width: wide.rounded(.up), height: full.height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Void) {
        subviews[0].place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
}

/// The bar with the pages of the window. The arrow keys go from tab to tab.
struct Tabs: View {
    /// `news`: what there is to do on it. A dot shows that there is something, VoiceOver says what.
    struct Page: Identifiable { let id, title, symbol: String; var news = "" }

    @Environment(\.accessibilityReduceMotion) private var still
    @Namespace private var bar
    let pages: [Page]
    let selected: String
    let choose: (String) -> Void

    var body: some View {
        Choices(title: "Pages", values: pages.map { Status.Value($0.id, $0.title) }, selected: selected, layout: AnyLayout(HStackLayout(spacing: Look.Tabs.between)), choose: choose) {
            Tab(chosen: $0.id == selected, bar: bar)
        } face: { value in
            let page = pages.first { $0.id == value.id }!
            HStack(spacing: Look.Tabs.gap) {
                Image(systemName: page.symbol).lettering(Look.Tabs.symbol)
                    .overlay(alignment: .topTrailing) { if !page.news.isEmpty { Dot(ground: page.id == selected ? .main : .card) } }
                    .accessibilityHidden(true)
                Text(page.title).lettering(.step)
            }
            .accessibilityElement(children: .combine).accessibilityValue(page.news)
        }
        .padding(Look.Tabs.inside).frame(height: Look.Tabs.height)
        .modifier(Cardboard(radius: Look.Tabs.height / 2))
        .animation(still ? nil : Look.turnPage, value: selected)
        .fixedSize()
        .accessibilityAddTraits(.isTabBar)
    }

    private struct Dot: View {
        let ground: Paint
        var body: some View { Circle().fill(.dot).frame(width: Look.Tabs.dot, height: Look.Tabs.dot).padding(2.pt).background(ground, in: .circle).offset(x: 6.5.pt, y: -6.5.pt) }
    }

    private struct Tab: ButtonStyle {
        let chosen: Bool
        let bar: Namespace.ID
        func makeBody(configuration: Configuration) -> some View { Face(chosen: chosen, bar: bar, configuration: configuration) }
    }

    private struct Face: View {
        @Environment(\.accessibilityDifferentiateWithoutColor) private var needsSign
        @Held private var over = false
        let chosen: Bool
        let bar: Namespace.ID
        let configuration: ButtonStyleConfiguration

        var body: some View {
            configuration.label.underline(chosen && needsSign).lineLimit(1).foregroundStyle(chosen ? .onMain : .text)
                .padding(.horizontal, Look.Tabs.side).frame(maxHeight: .infinity)
                .background {
                    if chosen { Look.pill.fill(.main).matchedGeometryEffect(id: "chosen", in: bar) } else if configuration.isPressed || over { Look.pill.fill(configuration.isPressed ? .button : .hover) }
                }
                .modifier(FocusRing(radius: Look.Tabs.height / 2))
                .contentShape(.capsule)
                .onHover { over = $0 }
        }
    }
}

/// The frame of a sheet: its title on a strip of sky, everything else below. `corner`: what stands beside the title.
struct Sheet<Corner: View, Content: View>: View {
    let title: String
    var width = Look.Sheet.width
    @ViewBuilder let corner: Corner
    @ViewBuilder let content: Content

    var body: some View {
        WholePoints {
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 10.pt) {
                    Text(title).lettering(.sheet).lineLimit(1).accessibilityAddTraits(.isHeader)
                    Spacer(minLength: 12.pt)
                    corner
                }
                .frame(height: 34.pt).padding(.top, Look.Sheet.title).padding(.horizontal, Look.Sheet.side)
                .frame(height: Seaside.Stage.sheet.height.pt, alignment: .top)
                .background { Seaside(stage: .sheet) }
                VStack(alignment: .leading, spacing: Look.Sheet.gap) { content }.padding([.horizontal, .bottom], Look.Sheet.side).padding(.top, Look.Sheet.top)
            }
        }
        .frame(width: width).look()
    }
}

/// A list in a sheet: as high as what is in it, but the sheet has to fit on a small screen. A longer one than `most` rolls inside it.
struct Rolling<Content: View>: View {
    let most: CGFloat
    @ViewBuilder let content: Content

    var body: some View {
        let ring = 2 * Look.focusLine           // room for the ring around what the keyboard is on
        ScrollView { content.padding(.horizontal, ring) }.contentMargins(.vertical, ring, for: .scrollContent)
            .frame(maxHeight: most + 2 * ring).fixedSize(horizontal: false, vertical: true)
            .scrollIndicatorsFlash(onAppear: true).padding(-ring)
    }
}

/// A sheet is never half a point high: its window is not either, and would show as a thin line above it.
private struct WholePoints: Layout {
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Void) -> CGSize {
        let size = subviews[0].sizeThatFits(proposal)
        return CGSize(width: size.width, height: size.height.rounded(.up))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Void) {
        subviews[0].place(at: bounds.origin, proposal: ProposedViewSize(width: bounds.width, height: nil))
    }
}

extension Sheet where Corner == EmptyView {
    init(title: String, width: CGFloat = Look.Sheet.width, @ViewBuilder content: () -> Content) { self.init(title: title, width: width, corner: { EmptyView() }, content: content) }
}

/// Whether the window is low, so that cards are a little tighter
private struct LowWindow: EnvironmentKey { static let defaultValue = false }
/// Whether a message is above the page, so that a page without room for it is tighter
private struct TellsPage: EnvironmentKey { static let defaultValue = false }

extension EnvironmentValues {
    var isLow: Bool {
        get { self[LowWindow.self] }
        set { self[LowWindow.self] = newValue }
    }
    var isTold: Bool {
        get { self[TellsPage.self] }
        set { self[TellsPage.self] = newValue }
    }
}
