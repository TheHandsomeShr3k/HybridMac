// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// How should the game fill the screen? The popup that asks, and the choice on the tab Picture, with screens that come and go, without a window. Click.swift calls this, in a
// run of its own. The made-up Mac has a program that can show every shape, and all of the core is the real one.
import SwiftUI
import Synchronization

/// The screens somebody has plugged in
private final class Plugged: Sendable {
    private let value: Mutex<String>
    init(_ first: String) { value = Mutex(first) }
    var now: String { get { value.withLock { $0 } } set { value.withLock { $0 = newValue } } }
}

/// As OpenPopup shows it: whatever the starter has open right now
private struct Open: View {
    @Environment(Starter.self) private var starter
    var body: some View { if let popup = starter.popup, let shapes = popup.shapes { ShapeSheet(popup: popup, shapes: shapes).id(popup.id) } }
}

extension Click {
    @MainActor static func shapes(_ real: Core, _ game: URL, check: (String, Bool) -> Void, wait: @MainActor (String, () -> Bool) async -> Void) async throws {
        let macbook = "built-in 1512x982", both = macbook + ";external 3440x1440", plugged = Plugged(macbook)
        let core = Core(repo: real.repo, paths: real.paths, screens: { plugged.now }), starter = Starter(core: core)
        let asked = URL(filePath: real.paths!).deletingLastPathComponent().appending(path: "bildformat-gefragt")
        func option(_ status: Status? = nil) -> Status.Option? { (status ?? starter.status)?.option("aspect") }
        func aspect() -> Setting? { starter.status?.choice["aspect"] }

        check("this Mac names its own screens in the way the core reads them \(Screens.now())", Screens.now().split(separator: ";").allSatisfy { $0.wholeMatch(of: /(built-in|external) [0-9]+x[0-9]+( mirrored)?/) != nil })
        await starter.load()
        starter.choose(game: game)
        await wait("the game is chosen") { starter.status?.start.ok == true }

        /// A window that is never shown, with the sheet in it. The first half second nothing in it works
        func sheet() async throws -> NSWindow {
            check("the question is due", starter.due?.id == "aspect" && starter.due?.shapes != nil)
            starter.popup = starter.due
            let window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 892, height: 604), styleMask: .borderless, backing: .buffered, defer: false)
            window.contentView = NSHostingView(rootView: ShapeSheet(popup: starter.popup!, shapes: starter.popup!.shapes!).environment(starter))
            window.contentView!.layoutSubtreeIfNeeded()
            check("a Return or Esc that comes at once was meant for something else", !enter(in: window) && !esc(in: window) && starter.popup != nil)
            try await Task.sleep(for: .milliseconds(900))
            return window
        }
        func press(_ key: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags = [], in window: NSWindow) -> Bool {
            defer { window.contentView!.layoutSubtreeIfNeeded() }
            return window.performKeyEquivalent(with: NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: window.windowNumber, context: nil,
                                                                      characters: key, charactersIgnoringModifiers: key, isARepeat: false, keyCode: code)!)
        }
        func enter(in window: NSWindow) -> Bool { press("\r", 36, in: window) }
        func esc(in window: NSWindow) -> Bool { press("\u{1b}", 53, in: window) }
        func arrow(_ key: Int, _ code: UInt16, in window: NSWindow) async throws {
            check("an arrow key is taken", press(String(UnicodeScalar(key)!), code, [.function, .numericPad], in: window))
            try await Task.sleep(for: .milliseconds(100))
        }
        func up(in window: NSWindow) async throws { try await arrow(NSUpArrowFunctionKey, 126, in: window) }
        func down(in window: NSWindow) async throws { try await arrow(NSDownArrowFunctionKey, 125, in: window) }
        /// As on the first day
        func anew() async {
            try? FileManager.default.removeItem(at: asked)
            starter.answered = [:]
            await starter.load()
        }

        // What the drawn pictures show is what the game shows: as much up and down in every shape, in 16:10 a tenth less at the sides and in 21:9 a third more
        let forms: [CGFloat] = [1.6, 16 / 9, 64 / 27], drawn: [CGSize] = forms.map { Drive.shown($0) }
        let high = drawn.map(\.height), wide = drawn.map { Int(($0.width / drawn[1].width * 1000).rounded()) }
        check("the drawn pictures show what the game does \(drawn)", Set(high).count == 1 && wide == [900, 1000, 1333])

        // The small signs have black bars where the sentence beside them says so
        func bars(_ screen: CGFloat) -> (above: [CGFloat], beside: [CGFloat]) {
            let all: [CGSize] = forms.map { Sketch.bars($0, on: screen) }
            return (all.map(\.height), all.map(\.width))
        }
        check("on a MacBook only 16:9 has bars, above and below \(bars(1.6))", bars(1.6) == ([0, 4.5, 0], [0, 0, 0]))
        check("on a screen of 4:3 those of 16:10 are the thinner ones \(bars(1.33))", bars(1.33) == ([3, 4.5, 0], [0, 0, 0]))
        check("on an iMac only 16:10 has some, at the sides \(bars(16 / 9))", bars(16 / 9) == ([0, 0, 0], [4.5, 0, 0]))
        let beside = bars(64 / 27).beside
        check("on a wide screen 16:10 and 16:9 have some, at the sides \(beside)", bars(64 / 27).above == [0, 0, 0] && beside[0] > beside[1] && beside[1] > 4.5 && beside[2] == 0)

        // A MacBook alone. Esc leaves everything as it is, and nobody asks again
        check("on a MacBook there are two shapes to choose from", option()?.values.map(\.name) == ["16:9", "16:10"] && aspect() == .name("16x9"))
        var window = try await sheet(), shapes = starter.popup!.shapes!
        check("its screen is drawn, and 16:10 is marked", shapes.screens.map(\.laptop) == [true] && shapes.values.map(\.name) == ["16:10", "16:9"] && shapes.chosen == "16x10")
        let words = Lines(ShapeSheet(popup: starter.popup!, shapes: shapes), starter).texts
        check("the shapes and one button are there \(words)", ["16:10", "16:9", "You can change this later on the tab Picture."].allSatisfy(words.contains) && words.contains("Use 16:10") && !words.contains("Use 16:9") && !words.contains("Keep 16:9"))
        check("Esc closes it", esc(in: window) && starter.popup == nil)
        await wait("the core has written it down") { FileManager.default.fileExists(atPath: asked.path) && !starter.replying }
        check("the picture stays 16:9, and nobody is asked again", aspect() == .name("16x9") && starter.due?.id != "aspect")

        // The keyboard alone
        await anew()
        window = try await sheet()
        try await down(in: window)
        try await down(in: window)          // there is no third one: it stays at the last
        check("Return uses what is marked", enter(in: window) && starter.popup == nil)
        await wait("that was 16:9") { !starter.replying && starter.due?.id != "aspect" }
        check("nothing has changed", aspect() == .name("16x9"))
        await anew()
        window = try await sheet()
        try await down(in: window)
        try await up(in: window)
        check("and back up is 16:10", enter(in: window) && starter.popup == nil)
        check("a second Return in a row is not meant for anything", enter(in: window) && starter.replying)
        await wait("the core uses it") { aspect() == .name("16x10") && !starter.replying }
        check("the sizes on the page go with it", starter.status?.option("output")?.values.map(\.name) == ["1200p", "1600p", "4K"] && starter.status?.option("inner")?.shown == "1280 × 800")
        let page = Lines(PicturePage(), starter)
        check("the choice is a menu, and with the sizes stands what it costs", page.menus.contains { $0.filter { $0.state == .on }.map(\.title) == ["16:10"] && $0.map(\.title).contains("16:9") }
            && page.texts.contains("Rendered at 1280 × 800, shown at 1920 × 1200. 11 % more pixels than 16:9, and they cost time."))

        // A wide screen is plugged in, and pulled out again
        starter.set("aspect", to: .name("16x9"))
        await wait("back to 16:9 by hand") { aspect() == .name("16x9") }
        check("whoever chose by hand is not asked", starter.due?.id != "aspect")
        await starter.screensChanged()
        check("the same screens change nothing", option()?.values.count == 2)
        plugged.now = both
        await starter.screensChanged()
        check("with a wide screen 21:9 is there by itself", option()?.values.map(\.name) == ["16:9", "16:10", "21:9"])
        await anew()
        window = try await sheet()
        shapes = starter.popup!.shapes!
        check("both screens are drawn, and 21:9 is marked", shapes.screens.map(\.laptop) == [true, false] && shapes.values.map(\.name) == ["16:10", "16:9", "21:9"] && shapes.chosen == "21x9")
        check("Return uses it", enter(in: window))
        await wait("the core has it") { aspect() == .name("21x9") && !starter.replying }
        plugged.now = macbook
        await starter.screensChanged()
        check("without the wide screen it stays chosen, and the page says where the black bars are", aspect() == .name("21x9") && option()?.values.count == 3
            && Lines(PicturePage(), starter).texts.contains("No wide screen is connected, so black bars stay."))

        // The question is open while a wide screen is plugged in, and pulled out again
        plugged.now = macbook
        await anew()
        starter.set("aspect", to: .name("16x9"))
        await wait("16:9 again") { aspect() == .name("16x9") && !starter.replying }
        await anew()
        starter.popup = starter.due
        let open = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 892, height: 604), styleMask: .borderless, backing: .buffered, defer: false)
        open.contentView = NSHostingView(rootView: Open().environment(starter))
        open.contentView!.layoutSubtreeIfNeeded()
        func screens(_ now: String) async throws {
            plugged.now = now
            await starter.screensChanged()
            open.contentView!.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(700))
        }
        try await screens(both)
        check("it draws the wide one too", starter.popup?.shapes?.screens.map(\.laptop) == [true, false] && starter.popup?.shapes?.values.count == 3)
        try await screens(macbook)
        check("and without it, it is as before", starter.popup?.shapes?.screens.map(\.laptop) == [true] && starter.popup?.shapes?.values.count == 2)
        try await screens(both)
        check("what fits best is marked then, as nobody has marked anything: Return uses 21:9", enter(in: open))
        await wait("the core has 21:9") { aspect() == .name("21x9") && !starter.replying }
        plugged.now = "external 1920x1080"
        starter.set("aspect", to: .name("16x9"))
        await wait("16:9 for the next") { aspect() == .name("16x9") && !starter.replying }
        await anew()
        window = try await sheet()
        shapes = starter.popup!.shapes!
        check("on an iMac the question comes too, with its own shape marked", shapes.screens.map(\.laptop) == [false] && shapes.values.map(\.name) == ["16:10", "16:9"] && shapes.chosen == "16x9")
        check("Return keeps 16:9", enter(in: window))
        await wait("and nobody asks again") { !starter.replying && aspect() == .name("16x9") && starter.due?.id != "aspect" }

        // A window of any size has room for the sheet, with the most it can say, and for the page Picture, whatever is chosen
        let sizes = [Fit.least] + [(960, 640), (960, 800), (1100, 760), (1240, 860), (1280, 800), (1512, 860), (1512, 982), (1728, 1080), (2560, 1400), (1600, 600)].map { CGSize(width: $0, height: $1) }
        await anew()
        starter.set("aspect", to: .name("16x9"))
        await wait("16:9 once more") { aspect() == .name("16x9") }
        try? FileManager.default.removeItem(at: asked)
        for (name, screens) in [("a MacBook", macbook), ("both", both), ("a very wide screen", macbook + ";external 5120x1440"), ("a wide screen alone", "external 3440x1440"), ("an iMac", "external 2560x1440"),
                                ("a MacBook with everything", macbook + ";external 3440x1440;external 1600x1200"), ("an iPad beside a MacBook", macbook + ";external 1366x1024"),
                                ("a screen of 4:3", "external 1600x1200")] {
            plugged.now = screens
            await starter.load()
            let popup = starter.due!, plain = popup.shapes!
            let most = Status.Popup.Shapes(screens: plain.screens, values: plain.values, chosen: plain.chosen, note: plain.note.replacing(". A slower chip needs more", with: ", here more") + " \(plain.values.count > 2 ? "Both take" : "16:10 takes") more memory. Your 16 GB can run out.")
            let left = sizes.map { size in
                Look.fit = Fit(window: size)
                let sheet = NSHostingView(rootView: ShapeSheet(popup: popup, shapes: most).environment(starter)).fittingSize
                return min(size.width - sheet.width, size.height - Look.titleBar - sheet.height)
            }
            check("\(name): the sheet fits into every window \(left)", left.allSatisfy { $0 >= 0 })
        }
        plugged.now = macbook
        for (name, choice) in [("Series X", ""), ("Series S", ", \"console\": \"s\""), ("with frame generation", ", \"output\": \"1440p\", \"inner\": \"1472x828\", \"frame_generation\": \"on\"")] {
            let status = try await core.ask(["state", "--json", "--choice", "{\"aspect\": \"21x9\"\(choice)}"], as: Status.self), page = Starter(status: status, shaders: nil)
            page.page = .picture
            let high = sizes.flatMap { tooHigh("Picture", page, $0) }
            check("21:9, \(name): the page Picture fits into every window \(high.prefix(4).joined(separator: ", "))", option(status)?.values.count == 3 && high.isEmpty)
        }
        // The same with two messages above it, as in everySize (Click.swift): on an M5, an M1 and an M4 Max, in every shape
        let long = Message(text: "The log of the last session is saved.\nmacOS checks for malware at 14:20 at the latest, even in the middle of a game.")
        let due = try JSONDecoder().decode(Shaders.self, from: Data("{\"ok\": true, \"done\": false, \"running\": false, \"ready\": 9, \"total\": 12, \"text\": \"Shaders are not prepared for this graphics chip yet.\"}".utf8))
        let macs = try String(contentsOf: URL(filePath: CommandLine.arguments[8]), encoding: .utf8).split(separator: "\n").map { try JSONDecoder().decode(Status.self, from: Data($0.utf8)) }
        check("in every shape", macs.count == 20 && Set(macs.compactMap { option($0)?.shown }) == ["16:9", "16:10", "21:9", "Whole screen"])
        for status in macs {
            let page = Starter(status: status.but(start: .init(ok: true, reason: ""), blocked: ""), shaders: due, messages: [long, long])
            page.page = .picture
            let high = sizes.dropLast().flatMap { tooHigh("Picture", page, $0) }
            check("\(status.mac.line), \(option(status)!.shown), \(status.option("frame_generation")!.shown): with two messages the page Picture fits too \(high.prefix(4).joined(separator: ", "))", high.isEmpty)
        }

        // This version needs new shaders too (the workshop is the stand-in of ClickNative.swift). That takes minutes, so the question about the screen comes before it
        let mac = asked.deletingLastPathComponent().deletingLastPathComponent()
        try FileManager.default.copyItem(at: core.repo.deletingLastPathComponent().appending(path: "werkstatt.py"), to: mac.appending(path: "werkstatt.py"))
        try "{}".write(to: mac.appending(path: "hybrid/warm/WERKSTATT.json"), atomically: true, encoding: .utf8)
        try JSONSerialization.data(withJSONObject: ["stand": ["noetig": true, "warum": "New shaders.", "fassung": "f1", "gesamt": 9, "text": "t"], "alles": [], "danach": [:]] as [String: Any])
            .write(to: mac.appending(path: "werkstatt.json"))
        await anew()
        await starter.loadShaders()
        check("the question comes before the one about new shaders", starter.mustPrepare && starter.due?.id == "aspect")
        window = try await sheet()
        check("Esc", esc(in: window))
        await wait("then that one is due") { starter.due?.id == "native-f1" }
    }
}
