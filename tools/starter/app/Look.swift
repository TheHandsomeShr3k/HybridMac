// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// How the app looks: every colour, every kind of type and every measure. The views only use the names from here, so a new look
// is a change of this one file. What the drawn place at the top of the window is made of stands in Seaside.swift, its colours here.
import AppKit
import Observation
import SwiftUI
import Synchronization

// MARK: Colours

/// A colour with one value for the light and one for the dark look. Where two more are given, they take over with Increase Contrast.
struct Paint: ShapeStyle {
    let light, dark: UInt32
    var strong: (light: UInt32, dark: UInt32)?

    init(_ light: UInt32, _ dark: UInt32, strong: (UInt32, UInt32)? = nil) { (self.light, self.dark, self.strong) = (light, dark, strong) }

    func resolve(in environment: EnvironmentValues) -> Color.Resolved {
        let strong = environment.colorSchemeContrast == .increased ? strong : nil
        let value = environment.colorScheme == .dark ? strong?.dark ?? dark : strong?.light ?? light
        func part(_ shift: UInt32) -> Float { Float(value >> shift & 0xFF) / 255 }
        return Color.Resolved(red: part(16), green: part(8), blue: part(0))
    }
}

extension Color {
    /// For the words of an attributed text, which take nothing but a colour. It turns with the appearance of the window.
    init(_ paint: Paint) {
        self.init(nsColor: NSColor(name: nil) { appearance in
            var environment = EnvironmentValues()
            environment.colorScheme = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? .dark : .light
            return NSColor(Color(paint.resolve(in: environment)))
        })
    }
}

extension ShapeStyle where Self == Paint {
    // The window, the cards and what is written on them
    static var ground: Paint { Paint(0xFFF1E6, 0x180C2E) }
    static var card: Paint { Paint(0xFFFBF6, 0x251640) }
    static var popover: Paint { Paint(0xFFFFFF, 0x322150) }
    static var text: Paint { Paint(0x2E1248, 0xFFF1E6) }
    static var textSoft: Paint { Paint(0x694A7E, 0xCDB9E8, strong: (0x2E1248, 0xFFF1E6)) }
    static var line: Paint { Paint(0xEBD0D8, 0x432C68, strong: (0x6E5486, 0xA993CF)) }
    static var edge: Paint { Paint(0xE0BECB, 0x0E0620) }                // the hard edge below a card
    static var hover: Paint { Paint(0xF9EBEE, 0x322150) }

    // Buttons: the one that matters most, the others, those on the sky, and the one it is your turn to press
    static var main: Paint { Paint(0x2E1248, 0xFFD36B) }
    static var mainEdge: Paint { Paint(0x12041F, 0xB98A2C) }
    static var mainHover: Paint { Paint(0x47246B, 0xFFE093) }
    static var onMain: Paint { Paint(0xFFF1E6, 0x2E1248) }
    static var button: Paint { Paint(0xFFE0E8, 0x3B2560) }
    static var buttonEdge: Paint { Paint(0xEDBCCB, 0x120824) }
    static var buttonHover: Paint { Paint(0xFFD0DD, 0x4C3376) }
    static var headButton: Paint { Paint(0xFFFBF6, 0x3F2767) }
    static var headButtonEdge: Paint { Paint(0x927AC5, 0x0E0620) }
    static var headButtonHover: Paint { Paint(0xFFE9EF, 0x523680) }
    static var turn: Paint { Paint(0xFFD27A, 0xFFB45E) }
    static var turnEdge: Paint { Paint(0xE8A93F, 0xA9661E) }
    static var turnHover: Paint { Paint(0xFFDF9E, 0xFFC683) }
    static var ink: Paint { Paint(0x2E1248, 0x2E1248) }                 // written on turn

    // Switches, sliders, choices and signs
    static var chosen: Paint { Paint(0xC8F3EE, 0x17465A) }
    static var on: Paint { Paint(0x0C8F8F, 0x2FBDB7, strong: (0x066E6E, 0x5FE3D9)) }
    static var onMark: Paint { Paint(0xFFFFFF, 0x0B2C38) }
    static var off: Paint { Paint(0xCDB7D3, 0x5A4480, strong: (0x7E6491, 0x8069AB)) }
    static var knob: Paint { Paint(0xFFFFFF, 0xFFFFFF, strong: (0xFFFFFF, 0x180C2E)) }
    static var track: Paint { Paint(0xEBD9E2, 0x3E2A62, strong: (0xD6BFCE, 0x55407C)) }
    static var ring: Paint { Paint(0xCDB2E0, 0x7D62A8, strong: (0x6E5486, 0xA993CF)) }
    static var field: Paint { Paint(0x8A6F9F, 0x9A84C2, strong: (0x6E5486, 0xB7A4DA)) }       // and what is written on something not available
    static var good: Paint { Paint(0x0A6A6C, 0x5FE3D9) }
    static var danger: Paint { Paint(0xC42C50, 0xFF8596) }
    static var onDanger: Paint { Paint(0xFFFFFF, 0x2E1248) }
    static var sticker: Paint { Paint(0x2E1248, 0xFFF1E6) }
    static var onSticker: Paint { Paint(0xFFD98A, 0x2E1248) }
    static var marker: Paint { Paint(0xFFAFCF, 0x8A3BB0) }
    static var stackBack: Paint { Paint(0xFFC6DA, 0x6B2A8C) }
    static var dot: Paint { Paint(0xE8347F, 0xFF5FA8) }

    // The page Controls: a line beside the controller, one that was changed, the way to its button, the frame around four of them, and the small words "hold" and "twice"
    static var padLineGround: Paint { Paint(0xFFFFFF, 0x2D1B4C) }
    static var changed: Paint { Paint(0xFFF3F8, 0x431C4C) }
    static var padWay: Paint { Paint(0x9A72B5, 0xA68CD0, strong: (0x5E4080, 0xD8C8F0)) }
    static var padGroup: Paint { Paint(0x17B1B5, 0x3FD0CC) }
    static var padDotEdge: Paint { Paint(0xFFFFFF, 0x1D0F2E) }
    static var tag: Paint { Paint(0xF1E6F6, 0x47306C) }
    static var tagText: Paint { Paint(0x7A4B92, 0xE3D3F7) }
    static var tagStrong: Paint { Paint(0xDDF6F3, 0x17465A) }
    static var padOff: Paint { Paint(0xCDB7D3, 0x3E2A62) }              // a light bar that is off

    // The place: sky from top to bottom, sea, sun, palms, houses and their lights
    static var sky1: Paint { Paint(0xB9A2F5, 0x25104F) }
    static var sky2: Paint { Paint(0xFF9EC6, 0x6B2A8C) }
    static var sky3: Paint { Paint(0xFFBE94, 0xBC2A74) }
    static var sky4: Paint { Paint(0xFFBE94, 0xFF7A4D) }                // by day the same as the band above it
    static var sea1: Paint { Paint(0x36CFC9, 0x12707F) }
    static var sea2: Paint { Paint(0x17B1B5, 0x0B4A63) }
    static var glint: Paint { Paint(0xFFF0C4, 0xFF9A62) }
    static var glintSea: Paint { Paint(0x8FEBE3, 0x3DEBDD) }
    static var sun: Paint { Paint(0xFFD38A, 0xFF7A3D) }
    static var sunCore: Paint { Paint(0xFFE9AE, 0xFFB24A) }
    static var palm: Paint { Paint(0x0B6E70, 0x10061F) }
    static var palmBack: Paint { Paint(0x0A5A5E, 0x1B0B33) }
    static var trunk: Paint { Paint(0x6A3F63, 0x10061F) }
    static var tower: Paint { Paint(0xE3A0D0, 0x451F78) }
    static var towerLight: Paint { Paint(0xF9CFE4, 0xFFC977) }
    static var wallA: Paint { Paint(0xFFF1D6, 0x5C3698) }
    static var wallB: Paint { Paint(0xA9EBDD, 0x3B3E96) }
    static var wallC: Paint { Paint(0xFFC2D2, 0x742F88) }
    static var pane: Paint { Paint(0x8776BF, 0x2A1556) }
    static var paneLit: Paint { Paint(0xFFF0BE, 0xFFD97A) }
    static var fin: Paint { Paint(0xFFFFFF, 0x2A1556) }
    static var column: Paint { Paint(0xFFFFFF, 0x8A5BC4) }
    static var neonA: Paint { Paint(0xFF5C9C, 0xFF5FA8) }
    static var neonB: Paint { Paint(0x17A9AE, 0x3DEBDD) }
    static var neonC: Paint { Paint(0xFF8A4A, 0xFFC24D) }

    // The hotel whose floors light up while HybridMac is installed, and the road of the benchmark
    static var house: Paint { Paint(0xFFD3DC, 0x4C2B80) }
    static var houseLine: Paint { Paint(0xD9A9BE, 0x6D4BA3) }
    static var housePane: Paint { Paint(0xA08CC4, 0x28134F) }
    static var housePaneLit: Paint { Paint(0xFFC94A, 0xFFD97A) }
    static var road: Paint { Paint(0x3A2359, 0x3A2560) }
    static var onRoad: Paint { Paint(0xFFF1E6, 0xFFF1E6) }
    static var roadDash: Paint { Paint(0xCDB9E8, 0xA98BD6) }
    static var car: Paint { Paint(0x17A9AE, 0x3DEBDD) }
    static var carLow: Paint { Paint(0x0C7F86, 0x1FA9A4) }
    static var carGlass: Paint { Paint(0xDFF6F4, 0x1C3A5A) }
    static var rearLight: Paint { Paint(0xFF4B6E, 0xFF4B6E) }
    static var headLight: Paint { Paint(0xFFF3C4, 0xFFF3C4) }
    static var tyre: Paint { Paint(0x160A26, 0x160A26) }
    static var rim: Paint { Paint(0xCDB9E8, 0xCDB9E8) }

    // The screens on a desk, where somebody chooses the shape of the picture, and the drive along the coast on them
    static var room: Paint { Paint(0xFFD3DC, 0x3A2168) }
    static var desk: Paint { Paint(0xF7B9A2, 0x5B3A92) }
    static var shell: Paint { Paint(0xFFFBF6, 0xDCCBF0) }               // light, so that black bars stand out from it
    static var shellEdge: Paint { Paint(0xC4A8DB, 0x8B6CB8) }
    static var bars: Paint { Paint(0x000000, 0x000000) }
    static var dusk: Paint { Paint(0xB9A2F5, 0x3F1D7C) }                // the sky at the top. By night it is lighter than that of the window, for the same reason
    static var sand: Paint { Paint(0xFFE3B8, 0x6A3474) }
    static var foam: Paint { Paint(0xFFF6E4, 0x2FA3A8) }
    static var pavement: Paint { Paint(0xFFD3DC, 0x7A4BA8) }
    static var lawn: Paint { Paint(0x86DBC0, 0x1C4A60) }
    static var cloth: Paint { Paint(0xFFFFFF, 0xCDB9E8) }

    // A drawn key: its outline, one that somebody has changed, and what it does on foot and in a car
    static var capLine: Paint { Paint(0x2E1248, 0xA98BE0) }
    static var capChanged: Paint { Paint(0xFFE6F0, 0x54204F) }
    static var onFoot: Paint { Paint(0x0A6A6C, 0x5FE3D9) }
    static var inCar: Paint { Paint(0xC2255C, 0xFF9DBE) }

    // The controllers on the page Controls: outline, light case with its shade and grips, dark parts, buttons, and the colours of their signs
    static var padLine: Paint { Paint(0x2E1248, 0x0E0620) }
    static var padRim: Paint { Paint(0xA98BE0, 0xA98BE0) }              // around it, only by night
    static var padBody: Paint { Paint(0xFFFFFF, 0xF3ECFC) }
    static var padShade: Paint { Paint(0xE7DBF4, 0xCBB9E6) }
    static var padGrip: Paint { Paint(0xD9CCE8, 0xB7A4D6) }
    static var padDark: Paint { Paint(0x3D2459, 0x573A85) }
    static var padDarkHigh: Paint { Paint(0x533876, 0x7352A6) }
    static var padDarkLow: Paint { Paint(0x48306A, 0x654696) }
    static var padDarkTop: Paint { Paint(0x6D5096, 0x8A68BE) }
    static var padDeep: Paint { Paint(0x1C0C31, 0x1C0C31) }
    static var padKey: Paint { Paint(0xFFF0F6, 0xFFF0F6) }
    static var padRest: Paint { Paint(0xFFF0F6, 0x573A85) }
    static var padKeyShade: Paint { Paint(0xF3D9E8, 0xE3C6DC) }
    static var padText: Paint { Paint(0xFFF1E6, 0xFFF1E6) }
    static var padGrey: Paint { Paint(0x6B5485, 0x6B5485) }
    static var padTeal: Paint { Paint(0x0FA39D, 0x0FA39D) }
    static var padPink: Paint { Paint(0xE8347F, 0xE8347F) }
    static var padBlue: Paint { Paint(0x5468F2, 0x5468F2) }
    static var padLilac: Paint { Paint(0xC653D3, 0xC653D3) }
    static var padGreen: Paint { Paint(0x2FB457, 0x2FB457) }
    static var padRed: Paint { Paint(0xF0483E, 0xF0483E) }
    static var padYellow: Paint { Paint(0xF2A71B, 0xF2A71B) }
    static var padLight: Paint { Paint(0x2F6BFF, 0x3F7BFF) }            // the light bar, as long as nobody has chosen a colour
    static var padLit: Paint { Paint(0x19D3C5, 0x19D3C5) }              // pressed, or pulled so far
    static var padLitLow: Paint { Paint(0x10B3A8, 0x10B3A8) }           // the same on the lower face of a trigger or a bumper
}

// MARK: Size

/// How a window is filled: how large everything in it is drawn, and how it is laid out. Only the size of the window counts, not the tab that
/// is open: the type never jumps from page to page.
struct Fit: Hashable, Sendable {
    var percent = 100                       // 100 is the size the look was drawn in
    var columns = 2                         // of cards on a page
    var flat = false                        // the big button stands beside the name, and the sky is lower
    var low = false                         // everything is a little closer together
    var height: CGFloat = 0                 // of a window that is just high enough for it, at 100 percent
    var zoom: CGFloat { CGFloat(percent) / 100 }
}

extension Fit {
    static let smallest = 80, largest = 160, step = 2       // percent. The steps are too small to be seen while the window is dragged larger
    static let least = CGSize(width: 900, height: 600)      // the smallest window: every page still fits
    /// The window somebody gets who has never had one: everything at 100 percent, but never more than the screen has room for.
    static func first(on screen: CGSize) -> CGSize { CGSize(width: min(1240, screen.width), height: min(860, screen.height)) }

    /// The room a page needs at 100 percent below the tabs, with a message of two lines above its cards: for so many columns and from this width
    /// of the window on, closer together and not. In a wider window the lines are longer, so there are fewer. Measured over all pages with
    /// everything on them that is usual (pruefen/Click.swift checks it). Of two that come out equally large the first is taken.
    private static let pages: [(columns: Int, width: CGFloat, low: CGFloat, high: CGFloat)] = [
        (3, 1500, 510, 556), (3, 1400, 514, 556), (3, 1240, 547, 594), (2, 960, 741, 801), (3, 1120, 565, 598)]

    /// What stands in the window. The tabs share one size. The two pages without tabs need another height, so theirs can be a little smaller.
    enum Page: Sendable { case tabs, install, result }

    /// The height one of these two needs at 100 percent, from the upper edge of the window on, with the sky of the flat head. In a window narrower
    /// than 1120 it is more, but there the tabs need still more.
    private static func whole(_ page: Page, low: Bool) -> CGFloat {
        switch page {
        case .tabs: 0
        case .install: 748
        case .result: low ? 719 : 748
        }
    }

    /// The best way to fill a window: as large as every page fits into it without scrolling. A narrow window sets a limit to that. The head is tall
    /// and the cards have more room between them only where that limit is reached with it. Everywhere else both would cost size, or go back and forth
    /// while the window is dragged larger.
    init(window: CGSize, page: Page = .tabs) {
        func best(flat: Bool, low: Bool) -> Fit {
            let head = flat ? Units.Head.flat : low ? Units.Head.low : Units.Head.high
            return Self.pages.reduce(into: Fit(percent: 0)) { best, row in
                let height = max(head + (low ? row.low : row.high), Self.whole(page, low: low) + (flat ? 0 : Units.Page().lower))
                let percent = min(flat || low ? 100 : Self.largest, Self.stepped(min(window.width / row.width, window.height / height)))
                if percent > best.percent { best = Fit(percent: percent, columns: row.columns, flat: flat, low: low, height: height) }
            }
        }
        let limit = Self.pages.map { min(100, Self.stepped(window.width / $0.width)) }.max()!
        self = [(false, false), (false, true), (true, false)].lazy.map { best(flat: $0, low: $1) }.first { $0.percent >= limit } ?? best(flat: true, low: true)
        percent = max(Self.smallest, percent)
    }

    private static func stepped(_ share: CGFloat) -> Int { Int(share * 100) / step * step }
}

/// Keeps how the window is filled, and has every view drawn again that has read it.
private final class Filling: Observable, Sendable {
    static let shared = Filling()
    private let kept = Mutex(Fit()), watched = ObservationRegistrar()

    var fit: Fit {
        get {
            watched.access(self, keyPath: \.fit)
            return kept.withLock { $0 }
        }
        set {
            if newValue != kept.withLock({ $0 }) { watched.withMutation(of: self, keyPath: \.fit) { kept.withLock { $0 = newValue } } }
        }
    }
}

extension Look {
    /// One for all windows of the app, so two sizes never stand side by side. What is read here while a view says what is in it is always
    /// up to date. A closure that draws or lays out runs later and is not asked again: it needs its measures from the view around it.
    static var fit: Fit {
        get { Filling.shared.fit }
        set { Filling.shared.fit = newValue }
    }
    static var zoom: CGFloat { fit.zoom }
}

/// Something that is written down for a zoom of 1. `pt`: how much that is in the window now, on whole and half points, or thin lines would blur.
protocol Measure { var pt: Self { get } }

extension CGFloat: Measure {
    var pt: CGFloat {
        let zoom = Look.zoom
        return zoom == 1 ? self : (self * zoom * 2).rounded() / 2
    }
}
extension Int { var pt: CGFloat { CGFloat(self).pt } }
extension Double { var pt: CGFloat { CGFloat(self).pt } }
extension CGSize: Measure { var pt: CGSize { CGSize(width: width.pt, height: height.pt) } }
extension EdgeInsets: Measure { var pt: EdgeInsets { EdgeInsets(top: top.pt, leading: leading.pt, bottom: bottom.pt, trailing: trailing.pt) } }
extension ClosedRange<CGFloat>: Measure { var pt: ClosedRange<CGFloat> { lowerBound.pt...upperBound.pt } }
extension Lettering: Measure { var pt: Lettering { self } }                 // a text zooms its type itself

/// A group of measures, each as large as it is in the window now. `units`: as they are written down, for a drawing that is zoomed as a whole.
@dynamicMemberLookup
struct Zoomed<Units: Sendable>: Sendable {
    let units: Units
    init(_ units: Units) { self.units = units }
    subscript<Kind: Measure>(dynamicMember measure: KeyPath<Units, Kind>) -> Kind { units[keyPath: measure].pt }
}

// MARK: Type

/// One kind of type: the rounded system font in a size and weight, with the space between letters and lines that belongs to it. Its numbers
/// are written down for a zoom of 1, and it becomes larger or smaller where a text is set in it.
struct Lettering {
    private let size, line, wide: CGFloat, weight: Font.Weight, design: Font.Design

    init(_ size: CGFloat, _ weight: Font.Weight, line: CGFloat = 0, tracking: CGFloat = 0, design: Font.Design = .rounded) {
        (self.size, self.line, self.wide, self.weight, self.design) = (size, line, tracking, weight, design)
    }

    /// The look was drawn with the strengths 800 and 900 of the rounded font. What macOS calls heavy and black is 858 and 1000, and wider.
    var font: Font {
        let size = size * Look.zoom, plain = Font.system(size: size, weight: weight, design: design)
        guard design == .rounded, let strength = [Font.Weight.heavy: 800, .black: 900][weight],
              let rounded = NSFont.systemFont(ofSize: size, weight: weight == .black ? .black : .heavy).fontDescriptor.withDesign(.rounded) else { return plain }
        let axis = 0x7767_6874                                          // "wght", the name of the strength inside the font
        return NSFont(descriptor: rounded.addingAttributes([.variation: [axis: strength]]), size: size).map { Font($0 as CTFont) } ?? plain
    }

    var tracking: CGFloat { wide * size * Look.zoom }
    var spacing: CGFloat { max(0, line - size * 1.193) * Look.zoom }    // a line of the system font is that much higher than its size
}

extension Lettering {
    static let brand = Lettering(58, .black, tracking: -0.025)          // the name of the app on the big sky
    static let page = Lettering(46, .black, tracking: -0.025)           // the title of a page with the small sky
    static let sheet = Lettering(27, .black, tracking: -0.02)           // the title of a sheet
    static let below = Lettering(14, .bold, line: 19)                   // the line below such a title
    static let start = Lettering(23, .black, tracking: -0.01)
    static let startSmall = Lettering(13, .bold)
    static let heading = Lettering(19, .black, tracking: -0.015)        // the title of a card
    static let lead = Lettering(16, .black, line: 21)                   // the one thing a card is about
    static let choice = Lettering(15, .black, line: 20)
    static let step = Lettering(15, .heavy, line: 20)                   // steps and tabs
    static let stepQuiet = Lettering(15, .bold, line: 20)               // one that is done, or not there yet
    static let label = Lettering(14, .heavy)                            // buttons, names of options, values
    static let number = Lettering(17, .black)                           // on the road of the benchmark,
    static let scale = Lettering(13, .bold)                             // and below it
    static let plain = Lettering(14, .semibold, line: 19)
    static let strong = Lettering(14, .heavy, line: 19)                 // the sentence in a card that counts
    static let tick = Lettering(14, .bold)                              // the words beside a tick box
    static let small = Lettering(13, .semibold, line: 18)               // explanations and reasons,
    static let smallInside = Lettering(13, .semibold, line: 17)         // and in the field of a choice
    static let reading = Lettering(14, .semibold, line: 21)             // the guide: a text to read
    static let part = Lettering(13, .bold), partChosen = Lettering(13, .heavy)  // the list of the guide
    static let time = Lettering(13, .heavy)                             // how long a step has taken
    static let floor = Lettering(13.5, .heavy)                          // on the house of the first setup
    static let marker = Lettering(13, .black)
    static let sticker = Lettering(14, .black)                          // and the number of a step
    static let key = Lettering(13, .semibold)                           // what a key does
    static let cap = Lettering(12.5, .black, line: 15)                  // on a drawn key: its letter,
    static let does = Lettering(11, .heavy, line: 13)                   // and what it does
    static let code = Lettering(13, .medium, line: 17, design: .monospaced)
    static let codeInText = Lettering(13, .semibold, design: .monospaced)       // the name of a file or a key in a sentence

    /// For symbols, not for words
    static func symbol(_ size: CGFloat, _ weight: Font.Weight = .heavy) -> Lettering { Lettering(size, weight, design: .default) }
}

extension View {
    func lettering(_ kind: Lettering) -> some View { font(kind.font).tracking(kind.tracking).lineSpacing(kind.spacing) }
    /// For sentences: every line is as high as its kind says, the first and the last too.
    func lines(_ kind: Lettering) -> some View { lettering(kind).padding(.vertical, kind.spacing / 2).fixedSize(horizontal: false, vertical: true) }
}

// MARK: Measures

/// All measures as they are written down, for a zoom of 1. The views take them from `Look`, where they are as large as they are in the window
/// now: `Look.Card.title` is `Units.Card().title` in points.
enum Units {
    static let side: CGFloat = 32, gap: CGFloat = 16, gapLow: CGFloat = 13      // beside a page, and between its cards
    static let end: CGFloat = 16, endLow: CGFloat = 13      // below the last card
    static let widest: CGFloat = 1680                       // of a page. In a wider window it stands in the middle

    /// The sky of the main window. The two buttons on the right, the name and the tabs hang below the upper edge, the others below the name. In a
    /// low window some of them hang a little higher, and in the flat head the big button stands beside the name.
    struct Head {
        let buttons: CGFloat = 16, between: CGFloat = 10, light: CGFloat = 16       // the moon is narrower than the sun
        let name: CGFloat = 50, nameFlat: CGFloat = 27, nameHeight: CGFloat = 60, nameLeft: CGFloat = -2       // a big letter begins right of its place
        let mac: CGFloat = 2, macHeight: CGFloat = 19, macLeft: CGFloat = 1, houses: CGFloat = 376             // that much of a page is theirs
        let start: CGFloat = 27, startLow: CGFloat = 15, startFlat: CGFloat = 11, beside: CGFloat = 30, startLine: CGFloat = 24, startSmall: CGFloat = 16, ring: CGFloat = 24
        let tabs: CGFloat = 274, tabsLow: CGFloat = 256, tabsFlat: CGFloat = 128
        static let high: CGFloat = 330, low: CGFloat = 312, flat: CGFloat = 184         // to the lower edge of the tabs
        let grows: CGFloat = 128                            // so much higher the sky gets in a window with room to spare
        let pageLow: CGFloat = 10, fade: CGFloat = 12       // above the first card in a low window, and how much of a card fades below the tabs
        let waiting: CGFloat = 106, waitingGap: CGFloat = 14
        let sunDown: CGFloat = 60                           // how low the sun stands before the shaders are ready
    }

    struct Popover { let width: CGFloat = 440, height: CGFloat = 360, gap: CGFloat = 9, inside = EdgeInsets(top: 14, leading: 18, bottom: 14, trailing: 18) }
    struct Drop { let radius: CGFloat = 14, line: CGFloat = 3, inside: CGFloat = 5 }        // the frame while a file is held over the window

    struct Card {
        let radius: CGFloat = 24, edge: CGFloat = 3
        let inside = EdgeInsets(top: 17.5, leading: 21.5, bottom: 19.5, trailing: 21.5)
        let insideLow = EdgeInsets(top: 14.5, leading: 19.5, bottom: 15.5, trailing: 19.5)
        let title: CGFloat = 26, below: CGFloat = 10, belowLow: CGFloat = 7
        let row: CGFloat = 36, gap: CGFloat = 8             // rows with and without a button are equally high
        let fact: CGFloat = 44                              // a row with two lines
        let note: CGFloat = 6, after: CGFloat = 2           // from a row to the sentence about it, and that much more before the next row
        let lines: CGFloat = 11                             // between two lines of buttons
        let part: CGFloat = 4                               // that much more room above and below a line
        let beside: CGFloat = 12, columns: CGFloat = 40     // from a button to the sentence beside it, and between two halves of a wide card
        let words: CGFloat = 160, reason: CGFloat = 230     // if that sentence, or the reason beside the name of something missing, would get less room, it is below
        let list: CGFloat = 140, notes: CGFloat = 340       // a longer list rolls inside its card, and that much of the notes is in sight
        let stack: CGFloat = 18                             // that much of the two cards behind it looks out below
        let behind: [(inset: CGFloat, up: CGFloat, paint: Paint)] = [(30, 0, .stackBack), (14, 9, .button)]
    }

    struct Banner {
        let radius: CGFloat = 18, height: CGFloat = 52, gap: CGFloat = 12, line: CGFloat = 6
        let inside = EdgeInsets(top: 11.5, leading: 15.5, bottom: 12.5, trailing: 15.5)
    }

    /// A card with one step per row. It is tighter than other cards, so that every step is in sight.
    struct Step {
        let inside = EdgeInsets(top: 15.5, leading: 21.5, bottom: 12.5, trailing: 21.5), belowTitle: CGFloat = 3
        let sign: CGFloat = 26, tick = Lettering.symbol(21, .bold), gap: CGFloat = 12, height: CGFloat = 28
        let around: CGFloat = 7.5, after: CGFloat = 4       // above and below the next step, and below the line that ends it
        let words: CGFloat = 230                            // if a sentence beside a button would get less room, the button is below it
    }

    struct Tabs { let height: CGFloat = 56, inside: CGFloat = 7.5, side: CGFloat = 18, gap: CGFloat = 8, between: CGFloat = 2, symbol = Lettering.symbol(15, .bold), dot: CGFloat = 9 }

    struct Pill { let height: CGFloat = 34, side: CGFloat = 14.5, gap: CGFloat = 6, sign = Lettering.symbol(11) }

    struct Tile {
        let radius: CGFloat = 18, between: CGFloat = 8, ring: CGFloat = 22, sign = Lettering.symbol(10), text: CGFloat = 34
        let inside = EdgeInsets(top: 10.5, leading: 13.5, bottom: 11.5, trailing: 15.5)
    }

    struct Switch { let width: CGFloat = 50, height: CGFloat = 30, inset: CGFloat = 3, knob: CGFloat = 24, pressed: CGFloat = 28, sign = Lettering.symbol(11) }
    struct Check { let size: CGFloat = 22, radius: CGFloat = 8, sign = Lettering.symbol(12) }
    struct Slider { let width: CGFloat = 168, knob: CGFloat = 26, pressed: CGFloat = 28, track: CGFloat = 10, mark = CGSize(width: 2.5, height: 24), number: CGFloat = 46 }
    struct Bar { let height: CGFloat = 12, thick: CGFloat = 18 }
    struct Bullet { let size: CGFloat = 5, down: CGFloat = 7, between: CGFloat = 3 }
    struct Fold { let gap: CGFloat = 8, arrow: CGFloat = 12, inside: CGFloat = 20 }     // `inside`: as far to the right as its title
    struct Field { let height: CGFloat = 36, radius: CGFloat = 12, side: CGFloat = 13.5, above: CGFloat = 7, roomy: CGFloat = 11.5 }        // `roomy`: with several lines
    struct Sign {
        let disc: CGFloat = 28, symbol = Lettering.symbol(14), small = Lettering.symbol(13), plain = Lettering.symbol(20, .bold)
        let ring: CGFloat = 20, stroke: CGFloat = 4, middle: CGFloat = 12       // middle: of the first line beside it
    }

    struct Sheet {
        let width: CGFloat = 560, side: CGFloat = 24, gap: CGFloat = 14, title: CGFloat = 15, top: CGFloat = 8
        let between: CGFloat = 10                           // between two buttons or fields, and between two steps
        let list: CGFloat = 240, log: CGFloat = 196         // a longer list of saves rolls inside the sheet, and the text of a log
        let around: CGFloat = 290                           // around the versions to go back to, with the longest note under them
        let steps = EdgeInsets(top: 14, leading: 17.5, bottom: 14, trailing: 17.5)
    }

    /// One save in the list: from its mark to its text, from where it comes from to its place, and the height of a line with one slot
    struct Save { let gap: CGFloat = 12, place: CGFloat = 9, slot: CGFloat = 20 }

    /// The result of the benchmark, below that sky: where what is scrolled begins, and from there to the road and to a page without one
    struct Result {
        let top: CGFloat = 212, fade: CGFloat = 10, road: CGFloat = 16, roadLow: CGFloat = 12, noRoad: CGFloat = 24, gap: CGFloat = 14, end: CGFloat = 20
        let row: CGFloat = 28, names: CGFloat = 22, column: CGFloat = 91        // of the table with the minutes
    }

    /// One frame as a road: its height, the way it begins and ends beside the page, and the room for the scale below it
    struct Road { let height: CGFloat = 78, low: CGFloat = 72, side: CGFloat = 40, scale: CGFloat = 41 }

    /// The small sky of a page: how far below the upper edge its title, the sentence under it and its button are, and how much room that sentence
    /// leaves. In a window that gets the flat head the words are that much higher `up`, and the sky is that much `lower`.
    struct Page { let title: CGFloat = 42, titleHeight: CGFloat = 50, text: CGFloat = 95, corner: CGFloat = 16, free: CGFloat = 400, up: CGFloat = 14, lower: CGFloat = 32 }

    /// The first start: a column with cards, and to the right of it the house with a floor for every step
    struct Setup {
        let top: CGFloat = 221, gap: CGFloat = 13                       // of the cards
        let sky: CGFloat = 196, fade: CGFloat = 11, foot: CGFloat = 64, fadeFoot: CGFloat = 14, below: CGFloat = 15     // what is scrolled fades out below the sky and above the buttons
        let house: CGFloat = 236, left: CGFloat = 34, right: CGFloat = 46, ground: CGFloat = 30                         // the house and the room around it
        let floor: ClosedRange<CGFloat> = 40...96, windows: CGFloat = 62        // how high a floor can be, and from where on it has windows
        let scroller: CGFloat = 17                                      // a scroll bar has its place beside the cards
        /// The rows of the question
        let need: CGFloat = 25, symbol = Lettering.symbol(15, .semibold), column: CGFloat = 22, line: CGFloat = 3, between: CGFloat = 18, above: CGFloat = 7
        let row: CGFloat = 7, words: CGFloat = 190                      // around a step with a sentence. If that would get less room, its buttons are below it
    }

    /// The window of the guide: on the left its parts, on the right the text
    struct Guide {
        let title: CGFloat = 12, corner: CGFloat = 13
        let top: CGFloat = 120, side: CGFloat = 14, list: CGFloat = 238, gap: CGFloat = 10, right: CGFloat = 20
        let entry: CGFloat = 32, entryRadius: CGFloat = 11, entrySide: CGFloat = 12, between: CGFloat = 2
        let above: CGFloat = 22, inside: CGFloat = 28, widest: CGFloat = 720    // a longer line is hard to read
        let block: CGFloat = 12, row: CGFloat = 6, cell: CGFloat = 7, number: CGFloat = 18, first: CGFloat = 176, firstLong: CGFloat = 250
        let radius: CGFloat = 14, copy: CGFloat = 28, missing: CGFloat = 156
    }

    /// The popover with the keys, a drawn key, and the question mark that opens the popover
    struct Keys {
        let width: CGFloat = 440, inside = EdgeInsets(top: 18, leading: 20, bottom: 18, trailing: 20)
        let below: CGFloat = 5, line: CGFloat = 11, foot: CGFloat = 13, note: CGFloat = 150
        let between: CGFloat = 14, left: CGFloat = 201, leftKeys: CGFloat = 97, right: CGFloat = 185, rightKeys: CGFloat = 76
        let title: CGFloat = 18, groups: CGFloat = 10, rows: CGFloat = 3, text: CGFloat = 9
        let height: CGFloat = 23, letter: CGFloat = 22, side: CGFloat = 7.5, radius: CGFloat = 6, depth: CGFloat = 2, next: CGFloat = 3
        let letters = Lettering.symbol(13), arrow = Lettering.symbol(11)
        let mark: CGFloat = 22, click: CGFloat = 28, room: CGFloat = 6
    }

    /// The sheet that puts actions on other keys. Its keys are drawn like those above.
    struct KeySheet {
        let width: CGFloat = 892, around = EdgeInsets(top: 11, leading: 10, bottom: 9, trailing: 10), title: CGFloat = 4
        let row: CGFloat = 30, above: CGFloat = 3, inside: CGFloat = 8, radius: CGFloat = 9, name: CGFloat = 126, next: CGFloat = 5
        let cross: CGFloat = 16, crossSign = Lettering.symbol(8, .black), telling: CGFloat = 58
    }

    /// The page Controls: the controller in the middle, the lines on both sides of it, the ways between them, and the cards below
    struct Controls {
        let inside = EdgeInsets(top: 12, leading: 14, bottom: 10, trailing: 14), insideLow = EdgeInsets(top: 9, leading: 14, bottom: 8, trailing: 14), gaps: CGFloat = 8, gapsLow: CGFloat = 4
        let step: CGFloat = 42.4, stepLow: CGFloat = 40.5, stepTold: CGFloat = 34.6, stepTight: CGFloat = 32, between: CGFloat = 3.6, narrow: CGFloat = 214, widest: CGFloat = 340, way: CGFloat = 8
        let bend: CGFloat = 11, line: CGFloat = 1.7, lineStrong: CGFloat = 2.8, frame: CGFloat = 2.4, dot: CGFloat = 7.6, hit: CGFloat = 24
        let radius: CGFloat = 12, side: CGFloat = 9, gap: CGFloat = 8, sign: CGFloat = 40, back: CGFloat = 24, backSign = Lettering.symbol(14, .black)
        let words = Lettering(13.5, .heavy), small = Lettering(11.5, .bold), tag = Lettering(10.5, .heavy), tagGap: CGFloat = 5, tagSide: CGFloat = 5, tagRadius: CGFloat = 6
        let place: CGFloat = 30, placeSide: CGFloat = 13, frameSide: CGFloat = 2, placeName = Lettering(13, .heavy)
        let field: CGFloat = 500, fieldGap: CGFloat = 10, choice: CGFloat = 34, choiceSign: CGFloat = 26, keyField: CGFloat = 640, keyChoice: CGFloat = 28
        let dial: CGFloat = 136, dialTold: CGFloat = 92, knob: CGFloat = 20, title: CGFloat = 68, apart: CGFloat = 36, swatch: CGFloat = 27, swatches: CGFloat = 9
    }

    /// The sign of a button of a controller, in a list or a sentence
    struct Pads { let glyph: CGFloat = 30 }

    /// The drawn keyboard: how high its keys are (below a message, and with a line of its own as well; those of the uppermost row are lower), and the mouse beside it
    struct Board {
        let key: CGFloat = 54, keyTold: CGFloat = 49.5, keyTight: CGFloat = 44.3, low: CGFloat = 38, gap: CGFloat = 5, radius: CGFloat = 9, depth: CGFloat = 2.5, side: CGFloat = 6, sideLow: CGFloat = 3.5, top: CGFloat = 4.5, next: CGFloat = 4
        let mouse: CGFloat = 156, beside: CGFloat = 24, rowSide: CGFloat = 15, wheel = CGSize(width: 21, height: 48), above: CGFloat = 9, back: CGFloat = 46
        let sign = Lettering.symbol(11.5)
    }
}

/// The look as it is in the window now.
enum Look {
    static let Head = Zoomed(Units.Head()), Popover = Zoomed(Units.Popover()), Drop = Zoomed(Units.Drop()), Card = Zoomed(Units.Card()), Banner = Zoomed(Units.Banner())
    static let Step = Zoomed(Units.Step()), Tabs = Zoomed(Units.Tabs()), Pill = Zoomed(Units.Pill()), Tile = Zoomed(Units.Tile()), Switch = Zoomed(Units.Switch())
    static let Check = Zoomed(Units.Check()), Slider = Zoomed(Units.Slider()), Bar = Zoomed(Units.Bar()), Bullet = Zoomed(Units.Bullet()), Fold = Zoomed(Units.Fold())
    static let Field = Zoomed(Units.Field()), Sign = Zoomed(Units.Sign()), Sheet = Zoomed(Units.Sheet()), Save = Zoomed(Units.Save()), Result = Zoomed(Units.Result())
    static let Road = Zoomed(Units.Road()), Page = Zoomed(Units.Page()), Setup = Zoomed(Units.Setup()), Guide = Zoomed(Units.Guide()), Keys = Zoomed(Units.Keys()), KeySheet = Zoomed(Units.KeySheet())
    static let Pads = Zoomed(Units.Pads()), Board = Zoomed(Units.Board()), Controls = Zoomed(Units.Controls())

    static var side: CGFloat { Units.side.pt }
    static var gap: CGFloat { Units.gap.pt }
    static var gapLow: CGFloat { Units.gapLow.pt }
    static var end: CGFloat { Units.end.pt }
    static var endLow: CGFloat { Units.endLow.pt }
    static var widest: CGFloat { Units.widest.pt }

    static var line: CGFloat { 1.5.pt }
    static var chosenLine: CGFloat { 2.pt }
    static var focusLine: CGFloat { 2.5.pt }

    static let faded = 0.45                                 // switches and sliders that are not available
    static let pressed = 0.92                               // how small a round sign is while it is pressed
    static let marked = 0.56...0.94                         // the part of a line that is behind a marked number
    static let quick = Animation.easeOut(duration: 0.12), slide = Animation.easeOut(duration: 0.16), turnPage = Animation.easeInOut(duration: 0.18), light = Animation.easeOut(duration: 0.3)

    /// A plain quarter circle, and half a circle at each end. Without `style` SwiftUI draws a longer, softer curve.
    static func corner(_ radius: CGFloat) -> RoundedRectangle { RoundedRectangle(cornerRadius: radius, style: .circular) }
    static let pill = Capsule(style: .circular)

    /// The three buttons of a window are always the same size. In the guide the title stands beside them.
    static let titleLeft: CGFloat = 92
    /// macOS adds this to the height a window asks for, also where the content goes up to the edge.
    @MainActor static let titleBar = NSWindow.frameRect(forContentRect: .zero, styleMask: .titled).height
}

extension Push {
    /// One kind of button: the colours of its face, of the hard edge it stands on and of its title, and its measures.
    struct Kind {
        let face, hover, edge, title: Paint
        var height: CGFloat = 34, radius: CGFloat = 12, depth: CGFloat = 2, left: CGFloat = 13, right: CGFloat = 13, gap: CGFloat = 7
        var lettering = Lettering.label, symbol = Lettering.symbol(13, .semibold)

        static let normal = Kind(face: .button, hover: .buttonHover, edge: .buttonEdge, title: .text)
        static let main = Kind(face: .main, hover: .mainHover, edge: .mainEdge, title: .onMain, depth: 3)               // at most one in a sheet
        static let small = Kind(face: .button, hover: .buttonHover, edge: .buttonEdge, title: .text, height: 26, radius: 10, left: 10, right: 9, gap: 5, lettering: Lettering(12, .heavy))
        static let sky = Kind(face: .headButton, hover: .headButtonHover, edge: .headButtonEdge, title: .text)
        static let wide = Kind(face: .button, hover: .buttonHover, edge: .buttonEdge, title: .text, gap: 77, lettering: Lettering(16, .heavy))    // the profile
        static let large = Kind(face: .main, hover: .mainHover, edge: .mainEdge, title: .onMain, height: 44, radius: 15, depth: 3, left: 26, right: 26,
                                lettering: Lettering(17, .black))                                                      // the one button of a page
        static let turn = Kind(face: .turn, hover: .turnHover, edge: .turnEdge, title: .ink)                            // it is your turn
        static let start = Kind(face: .main, hover: .mainHover, edge: .mainEdge, title: .onMain, height: 64, radius: 20, depth: 5, left: 26, right: 30, gap: 12,
                                lettering: .start, symbol: .symbol(21))
    }
}
