// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// How the app looks: every colour, every kind of type and every measure. The views only use the names from here, so a new look
// is a change of this one file. What the drawn place at the top of the window is made of stands in Seaside.swift, its colours here.
import AppKit
import SwiftUI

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
}

// MARK: Type

/// One kind of type: the rounded system font in a size and weight, with the space between letters and lines that belongs to it.
struct Lettering {
    let font: Font, tracking: CGFloat, spacing: CGFloat
}

extension Lettering {
    init(_ size: CGFloat, _ weight: Font.Weight, line: CGFloat = 0, tracking: CGFloat = 0, design: Font.Design = .rounded) {
        self.init(font: Self.drawn(size, weight) ?? .system(size: size, weight: weight, design: design), tracking: tracking * size,
                  spacing: max(0, line - size * 1.193))                 // a line of the system font is that much higher than its size
    }

    /// The look was drawn with the strengths 800 and 900 of the rounded font. What macOS calls heavy and black is 858 and 1000, and wider.
    private static func drawn(_ size: CGFloat, _ weight: Font.Weight) -> Font? {
        guard let strength = [Font.Weight.heavy: 800, .black: 900][weight],
              let rounded = NSFont.systemFont(ofSize: size, weight: weight == .black ? .black : .heavy).fontDescriptor.withDesign(.rounded) else { return nil }
        let axis = 0x7767_6874                                          // "wght", the name of the strength inside the font
        return NSFont(descriptor: rounded.addingAttributes([.variation: [axis: strength]]), size: size).map { Font($0 as CTFont) }
    }

    static let brand = Lettering(58, .black, tracking: -0.025)          // the name of the app on the big sky
    static let page = Lettering(46, .black, tracking: -0.025)           // the title of a page with the small sky
    static let sheet = Lettering(27, .black, tracking: -0.02)           // the title of a sheet
    static let below = Lettering(14, .bold, line: 19)                   // the line below such a title,
    static let belowSmall = Lettering(13, .bold, line: 18)              // and in a narrow window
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
    static let code = Lettering(12, .medium, line: 16, design: .monospaced)
    static let codeInText = Lettering(13, .semibold, design: .monospaced)       // the name of a file or a key in a sentence

    /// For symbols, not for words
    static func symbol(_ size: CGFloat, _ weight: Font.Weight = .heavy) -> Lettering { Lettering(font: .system(size: size, weight: weight), tracking: 0, spacing: 0) }
}

extension View {
    func lettering(_ kind: Lettering) -> some View { font(kind.font).tracking(kind.tracking).lineSpacing(kind.spacing) }
    /// For sentences: every line is as high as its kind says, the first and the last too.
    func lines(_ kind: Lettering) -> some View { lettering(kind).padding(.vertical, kind.spacing / 2).fixedSize(horizontal: false, vertical: true) }
}

// MARK: Measures

enum Look {
    static let side: CGFloat = 32, gap: CGFloat = 16, gapLow: CGFloat = 13      // beside a page, and between its cards
    static let end: CGFloat = 20                            // below the last card
    static let low: CGFloat = 790                           // below this height of the window everything is a little tighter
    static let narrow: CGFloat = 920                        // below this width the line under the name is smaller
    static let widest: CGFloat = 1120                       // of a page. In a wider window it stands in the middle

    static let line: CGFloat = 1.5, chosenLine: CGFloat = 2, focusLine: CGFloat = 2.5
    static let faded = 0.45                                 // switches and sliders that are not available
    static let quick = Animation.easeOut(duration: 0.12), slide = Animation.easeOut(duration: 0.16), turnPage = Animation.easeInOut(duration: 0.18), light = Animation.easeOut(duration: 0.3)

    /// The sky of the main window. Its things hang at a height below the upper edge, in a low window some of them a little higher.
    enum Head {
        static let buttons: CGFloat = 16, between: CGFloat = 10
        static let name: CGFloat = 50, nameHeight: CGFloat = 60, nameLeft: CGFloat = -2     // a big letter begins right of its place
        static let mac: CGFloat = 112, macHeight: CGFloat = 19, macLeft: CGFloat = 1, houses: CGFloat = 376     // that much of a page is theirs
        static let start: CGFloat = 158, startLow: CGFloat = 146, startLine: CGFloat = 24, startSmall: CGFloat = 16, ring: CGFloat = 24
        static let tabs: CGFloat = 274, tabsLow: CGFloat = 256
        static let pageLow: CGFloat = 10, fade: CGFloat = 12        // above the first card in a low window, and how much of a card fades below the tabs
        static let waiting: CGFloat = 106, waitingGap: CGFloat = 14
        static let sunDown: CGFloat = 60                    // how low the sun stands before the shaders are ready
    }

    enum Popover { static let width: CGFloat = 440, height: CGFloat = 360, gap: CGFloat = 9, inside = EdgeInsets(top: 14, leading: 18, bottom: 14, trailing: 18) }
    enum Drop { static let radius: CGFloat = 14, line: CGFloat = 3, inside: CGFloat = 5 }      // the frame while a file is held over the window

    enum Card {
        static let radius: CGFloat = 24, edge: CGFloat = 3
        static let inside = EdgeInsets(top: 17.5, leading: 21.5, bottom: 19.5, trailing: 21.5)
        static let insideLow = EdgeInsets(top: 14.5, leading: 19.5, bottom: 15.5, trailing: 19.5)
        static let title: CGFloat = 26, below: CGFloat = 10, belowLow: CGFloat = 7
        static let row: CGFloat = 36, gap: CGFloat = 8      // rows with and without a button are equally high
        static let fact: CGFloat = 44                       // a row with two lines
        static let note: CGFloat = 6, after: CGFloat = 2    // from a row to the sentence about it, and that much more before the next row
        static let lines: CGFloat = 11                      // between two lines of buttons
        static let part: CGFloat = 4                        // that much more room above and below a line
        static let beside: CGFloat = 12, columns: CGFloat = 40      // from a button to the sentence beside it, and between two halves of a wide card
        static let list: CGFloat = 140                      // a longer list rolls inside its card
        static let stack: CGFloat = 18                      // that much of the two cards behind it looks out below
        static let behind: [(inset: CGFloat, up: CGFloat, paint: Paint)] = [(30, 0, .stackBack), (14, 9, .button)]
    }

    enum Banner {
        static let radius: CGFloat = 18, height: CGFloat = 52, gap: CGFloat = 12, line: CGFloat = 6
        static let inside = EdgeInsets(top: 11.5, leading: 15.5, bottom: 12.5, trailing: 15.5)
    }

    /// A card with one step per row. It is tighter than other cards, so that every step is in sight.
    enum Step {
        static let inside = EdgeInsets(top: 15.5, leading: 21.5, bottom: 12.5, trailing: 21.5), belowTitle: CGFloat = 3
        static let sign: CGFloat = 26, tick: CGFloat = 21, gap: CGFloat = 12, height: CGFloat = 28
        static let around: CGFloat = 7.5, after: CGFloat = 4        // above and below the next step, and below the line that ends it
    }

    enum Tabs { static let height: CGFloat = 56, inside: CGFloat = 7.5, side: CGFloat = 18, gap: CGFloat = 8, between: CGFloat = 2, symbol: CGFloat = 15, dot: CGFloat = 9 }

    enum Pill { static let height: CGFloat = 34, side: CGFloat = 14.5, gap: CGFloat = 6, sign: CGFloat = 11 }

    enum Tile {
        static let radius: CGFloat = 18, between: CGFloat = 8, ring: CGFloat = 22, sign: CGFloat = 10, text: CGFloat = 34
        static let inside = EdgeInsets(top: 10.5, leading: 13.5, bottom: 11.5, trailing: 15.5)
    }

    enum Switch { static let width: CGFloat = 50, height: CGFloat = 30, inset: CGFloat = 3, knob: CGFloat = 24, pressed: CGFloat = 28, sign: CGFloat = 11 }
    enum Check { static let size: CGFloat = 22, radius: CGFloat = 8, sign: CGFloat = 12 }
    enum Slider { static let width: CGFloat = 168, knob: CGFloat = 26, pressed: CGFloat = 28, track: CGFloat = 10, mark = CGSize(width: 2.5, height: 24), number: CGFloat = 46 }
    enum Bar { static let height: CGFloat = 12, thick: CGFloat = 18 }
    enum Bullet { static let size: CGFloat = 5, down: CGFloat = 7, between: CGFloat = 3 }
    enum Fold { static let gap: CGFloat = 8, arrow: CGFloat = 12, inside: CGFloat = 20 }      // `inside`: as far to the right as its title
    enum Field { static let height: CGFloat = 36, radius: CGFloat = 12, side: CGFloat = 13.5, above: CGFloat = 7, roomy: CGFloat = 11.5 }       // `roomy`: with several lines
    enum Sign { static let disc: CGFloat = 28, symbol: CGFloat = 14, small: CGFloat = 13, ring: CGFloat = 20, stroke: CGFloat = 4, middle: CGFloat = 12 }     // middle: of the first line beside it

    enum Sheet {
        static let width: CGFloat = 560, side: CGFloat = 24, gap: CGFloat = 14, title: CGFloat = 15, top: CGFloat = 8
        static let between: CGFloat = 10                    // between two buttons or fields, and between two steps
        static let list: CGFloat = 240, log: CGFloat = 196  // a longer list of saves rolls inside the sheet, and the text of a log
        static let steps = EdgeInsets(top: 14, leading: 17.5, bottom: 14, trailing: 17.5)
    }

    /// One save in the list: from its mark to its text, from where it comes from to its place, and the height of a line with one slot
    enum Save { static let gap: CGFloat = 12, place: CGFloat = 9, slot: CGFloat = 20 }

    /// The result of the benchmark, below that sky: where what is scrolled begins, and from there to the road and to a page without one
    enum Result {
        static let top: CGFloat = 212, fade: CGFloat = 10, road: CGFloat = 16, roadLow: CGFloat = 12, noRoad: CGFloat = 24, gap: CGFloat = 14, end: CGFloat = 20
        static let row: CGFloat = 28, names: CGFloat = 22, column: CGFloat = 91         // of the table with the minutes
        static let marked: ClosedRange<CGFloat> = 0.56...0.94                           // the part of a line that is behind a marked number
    }

    /// One frame as a road: its height, the way it begins and ends beside the page, and the room for the scale below it
    enum Road { static let height: CGFloat = 78, low: CGFloat = 72, side: CGFloat = 40, scale: CGFloat = 41 }

    /// The small sky of a page: how far below the upper edge its title, the sentence under it and its button are, and how much room that sentence leaves
    enum Page { static let title: CGFloat = 42, titleHeight: CGFloat = 50, text: CGFloat = 95, corner: CGFloat = 16, free: CGFloat = 400, freeNarrow: CGFloat = 360 }

    /// The first start: a column with cards, and to the right of it the house with a floor for every step
    enum Setup {
        static let top: CGFloat = 221, gap: CGFloat = 13                        // of the cards
        static let sky: CGFloat = 196, fade: CGFloat = 11, foot: CGFloat = 64, fadeFoot: CGFloat = 14, below: CGFloat = 15      // what is scrolled fades out below the sky and above the buttons
        static let house: CGFloat = 236, left: CGFloat = 34, right: CGFloat = 46, ground: CGFloat = 30                          // the house and the room around it
        static let floor: ClosedRange<CGFloat> = 40...96, windows: CGFloat = 62 // how high a floor can be, and from where on it has windows
        static let scroller: CGFloat = 17                                       // a scroll bar has its place beside the cards
        static let need: CGFloat = 25, symbol: CGFloat = 15, column: CGFloat = 22, line: CGFloat = 3, between: CGFloat = 18, above: CGFloat = 7       // the rows of the question
        static let row: CGFloat = 7, words: CGFloat = 190                       // around a step with a sentence. If that would get less room, its buttons are below it
    }

    /// The window of the guide: on the left its parts, on the right the text
    enum Guide {
        static let title: CGFloat = 12, left: CGFloat = 92, corner: CGFloat = 13             // the title stands beside the window buttons
        static let top: CGFloat = 120, side: CGFloat = 14, list: CGFloat = 238, gap: CGFloat = 10, right: CGFloat = 20
        static let entry: CGFloat = 32, entryRadius: CGFloat = 11, entrySide: CGFloat = 12, between: CGFloat = 2
        static let above: CGFloat = 22, inside: CGFloat = 28, widest: CGFloat = 720            // a longer line is hard to read
        static let block: CGFloat = 12, row: CGFloat = 6, cell: CGFloat = 7, number: CGFloat = 18, first: CGFloat = 176, firstLong: CGFloat = 250
        static let radius: CGFloat = 14, copy: CGFloat = 28, missing: CGFloat = 156
    }

    /// The popover with the keys, a drawn key, and the question mark that opens the popover
    enum Keys {
        static let width: CGFloat = 440, inside = EdgeInsets(top: 18, leading: 20, bottom: 18, trailing: 20)
        static let below: CGFloat = 5, line: CGFloat = 11, foot: CGFloat = 13, note: CGFloat = 150
        static let between: CGFloat = 14, left: CGFloat = 201, leftKeys: CGFloat = 97, right: CGFloat = 185, rightKeys: CGFloat = 76
        static let title: CGFloat = 18, groups: CGFloat = 10, rows: CGFloat = 3, text: CGFloat = 9
        static let height: CGFloat = 23, letter: CGFloat = 22, side: CGFloat = 7.5, radius: CGFloat = 6, depth: CGFloat = 2, next: CGFloat = 3
        static let letters: CGFloat = 13, arrow: CGFloat = 11
        static let mark: CGFloat = 22, click: CGFloat = 28, pressed: CGFloat = 0.92, room: CGFloat = 6
    }

    /// A plain quarter circle, and half a circle at each end. Without `style` SwiftUI draws a longer, softer curve.
    static func corner(_ radius: CGFloat) -> RoundedRectangle { RoundedRectangle(cornerRadius: radius, style: .circular) }
    static let pill = Capsule(style: .circular)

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
        static let sky = Kind(face: .headButton, hover: .headButtonHover, edge: .headButtonEdge, title: .text)
        static let wide = Kind(face: .button, hover: .buttonHover, edge: .buttonEdge, title: .text, gap: 77, lettering: Lettering(16, .heavy))    // the profile
        static let large = Kind(face: .main, hover: .mainHover, edge: .mainEdge, title: .onMain, height: 44, radius: 15, depth: 3, left: 26, right: 26,
                                lettering: Lettering(17, .black))                                                      // the one button of a page
        static let turn = Kind(face: .turn, hover: .turnHover, edge: .turnEdge, title: .ink)                            // it is your turn
        static let start = Kind(face: .main, hover: .mainHover, edge: .mainEdge, title: .onMain, height: 64, radius: 20, depth: 5, left: 26, right: 30, gap: 12,
                                lettering: .start, symbol: .symbol(21))
    }
}
