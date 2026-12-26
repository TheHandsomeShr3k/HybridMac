// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// Uses the window without a window: everything a click does, against a small made-up Mac (bausteine.py). Started by test_fenster.py.
//   Click REPO PFADE.JSON GAME.exe WRONG.exe FOLDER-WITH-A-PRIVATE-FOLDER WINMAC-WITH-A-SAVE ONE-SLOT.zip OTHER-MACS.jsonl
import SwiftUI

extension GuidePage.Kind {
    var texts: [AttributedString] {
        switch self {
        case .heading(let text), .text(let text): [text]
        case .points(let entries), .steps(let entries): entries
        case .table(let rows): rows.flatMap { $0 }
        case .command(let text): [AttributedString(text)]
        }
    }
}

extension Status {
    /// The same Mac with something else about it
    func but(mac: Mac? = nil, setup: Setup? = nil, options: [Option]? = nil, saves: Saves? = nil, start: Start? = nil, blocked: String? = nil,
             updates: Updates? = nil) -> Status {
        Status(mac: mac ?? self.mac, setup: setup ?? self.setup, profile: profile, recommended: recommended, recommendation: recommendation, profiles: profiles, game: game, choice: choice,
               notes: notes, options: options ?? self.options, size: size, saves: saves ?? self.saves, guard: self.guard, start: start ?? self.start, benchmark: benchmark, blocked: blocked ?? self.blocked,
               running: running, logs: logs, keys: keys, updates: updates ?? self.updates)
    }
}

extension SessionLog {
    /// The same session, long enough for others to compare
    var long: SessionLog {
        SessionLog(path: path, name: name, day: day, version: version, level: level, note: note, summary: summary, bytes: bytes, seconds: seconds, fps: fps, files: files,
                   benchmark: Benchmark(reason: "", builtin: "", result: "", scenes: benchmark.scenes, numbers: nil))
    }
}

/// What a view shows and offers, without a window: SwiftUI makes a menu of it (NSHostingMenu), and nobody opens that. Every text and button is a line in it, and a
/// menu a line with those a click would show. What draws itself lazily stays empty.
@MainActor
struct Lines {
    private let root: NSMenu
    let all: [NSMenuItem]

    init(_ view: some View, _ starter: Starter) {
        func deep(_ menu: NSMenu) -> [NSMenuItem] {
            menu.update()
            return menu.items.flatMap { [$0] + ($0.submenu.map(deep) ?? []) }
        }
        root = NSHostingMenu(rootView: view.look().environment(starter))         // the same around it as in App.swift
        all = deep(root)
    }

    static func pages(_ starter: Starter) -> [Lines] {
        [Lines(GamePage(), starter), Lines(PicturePage(), starter), Lines(ShadersPage(), starter), Lines(PerformancePage(), starter), Lines(MacPage(), starter)]
    }

    var texts: [String] { Self.texts(root) }
    /// A line without a title is a view that can lie in several ways (ViewThatFits), with the lines of all of them. Only one is shown, so each text in it counts once.
    private static func texts(_ menu: NSMenu) -> [String] {
        menu.items.flatMap { line in
            let inside = line.submenu.map(texts) ?? []
            return line.title.isEmpty ? Array(Set(inside)) : [line.title.replacing("\u{A0}", with: " ")] + inside
        }
    }
    /// The lines of each menu, in every way it can lie
    var menus: [[NSMenuItem]] { all.filter { !$0.title.isEmpty }.compactMap { $0.submenu?.items } }

    func press(_ title: String) {
        guard let line = all.first(where: { $0.title == title }), let menu = line.menu else { return }
        menu.performActionForItem(at: menu.index(of: line))
    }
}

@main
struct Click {
    @MainActor static func main() async throws {
        let words = CommandLine.arguments, game = URL(filePath: words[3]), wrong = URL(filePath: words[4])
        let starter = Starter(core: Core(repo: URL(filePath: words[1]), paths: words[2]))

        func check(_ what: String, _ good: Bool) {
            print(good ? "ok     " : "WRONG  ", what)
            guard !good else { return }
            print("        work \(starter.work), notice \(starter.notice?.text ?? "-"), last \(starter.messages.last?.text ?? "-"), start \(starter.status?.start.reason ?? "-")")
            exit(1)
        }
        func wait(_ what: String, seconds: Double = 25, until done: () -> Bool) async {
            let end = Date.now + seconds
            while !done(), .now < end { try? await Task.sleep(for: .milliseconds(20)) }
            check(what, done())
        }
        /// What is wrong with the options and menus on these pages
        func faults(_ status: Status, _ pages: [Lines]) -> [String] {
            let texts = pages.flatMap(\.texts), values = status.options.filter(\.applies).flatMap(\.values)
            // Whatever is grey says why: with its name in front, or alone where one reason is meant for all
            let silent = values.filter { value in !value.blocked.isEmpty && !texts.contains { $0 == value.blocked || $0.contains(value.name) && $0.hasSuffix(": \(value.blocked)") } }
            // macOS ticks the chosen line itself. A picture in a line is a second tick: once the style for the tick boxes of the window put one there
            let twice = pages.flatMap(\.menus).filter { lines in lines.contains { $0.image != nil } || lines.count { $0.state == .on } > 1 }
            let way = status.choice["console"] == .name("s") && status.option("console")?.values.first { $0.id == "x" }?.blocked == ""
            return silent.map { "\($0.name) is grey without a reason" } + twice.map { "a second tick in the menu \($0.map(\.title))" }
                + (texts.contains("Use Series X") == way ? [] : ["Use Series X is \(way ? "missing" : "there")"])
        }
        func script(_ text: String) throws { try text.write(to: game.deletingLastPathComponent().appending(path: "drehbuch"), atomically: true, encoding: .utf8) }

        // The guide: every text it can open is shown completely, and every link in it leads somewhere
        for name in ["GUIDE.md", "README.md", "tools/einrichten/README.md", "tools/starter/README.md", "tools/shader-werkstatt/README.md", "tools/update/README.md", "docs/asset-policy.md"] {
            let file = URL(filePath: words[1]).appending(path: name)
            guard FileManager.default.fileExists(atPath: file.path) else { continue }
            let page = try GuidePage(file: file), texts = page.parts.flatMap(\.blocks).flatMap(\.kind.texts)
            let left = texts.map { String($0.characters) }.filter { $0.isEmpty == false && ["**", "](", "| ", "```"].contains(where: $0.contains) }
            let lost = texts.flatMap { $0.runs.compactMap(\.link) }.filter { $0.isFileURL && !FileManager.default.fileExists(atPath: $0.path) }
            check("\(name) is shown as it is meant \(left.first ?? "") \(lost.first?.path ?? "")", page.parts.count > 1 && !texts.isEmpty && left.isEmpty && lost.isEmpty)
        }
        let small = GuidePage("# T\n\nOne\ntwo **three**\n\n## A\n1. a\n   b\n2. c\n\n- d\n\n| x | y \\| z |\n|---|---|\n| 1 | |\n\n```sh\nls\n```", beside: game)
        check("headings, lists, tables and commands are told apart", small.title == "T" && small.parts.map(\.title) == ["", "A"]
            && small.parts[1].blocks.map { $0.kind.texts.map { String($0.characters) } } == [["a b", "c"], ["d"], ["x", "y | z", "1", ""], ["ls"]]
            && String(small.parts[0].blocks[0].kind.texts[0].characters) == "One two three")

        // An app in aus/ moves to Applications by itself, everywhere else it stays
        let yard = game.deletingLastPathComponent().appending(path: "yard"), place = yard.appending(path: "tools/starter/app")
        try FileManager.default.createDirectory(at: place, withIntermediateDirectories: true)
        var outside = Outside()
        outside.home = yard                                                                     // its log too, not the one of this Mac
        func settled(_ app: String, paths: String? = nil, _ text: String) async throws -> String? {
            try text.write(to: place.appending(path: "applications.sh"), atomically: true, encoding: .utf8)
            return await Core(repo: yard, paths: paths).settled(yard.appending(path: app), outside)?.path
        }
        let moved = "print 'It is there.'; print -r -- \"${0:A:h:h}\"", there = yard.path + "/tools/starter"      // any folder that exists
        let first = try await settled("aus/A.app", moved), away = try await settled("apps/A.app", moved), preview = try await settled("aus/A.app", paths: "x", moved)
        check("an app in aus/ moves to Applications \(first ?? "-")", first == there)
        check("an app in another place stays", away == nil)
        check("a preview stays in aus/", preview == nil)
        let failed = try await settled("aus/A.app", moved + "; exit 1"), nowhere = try await settled("aus/A.app", "print /nowhere"), same = try await settled("aus/A.app", "print -r -- '\(yard.path)/aus/A.app'")
        check("an app that could not move stays", failed == nil && nowhere == nil && same == nil)
        starter.welcome(["x"])
        check("without a move nothing is said", starter.notice == nil)
        starter.welcome(["x", Starter.moved], at: URL(filePath: "/Applications/HybridMac.app"))
        check("after the move it says where it is", starter.notice?.title == "HybridMac is in your Applications folder")
        starter.welcome([Starter.moved], at: URL.homeDirectory.appending(path: "Applications/HybridMac.app"))
        check("in the home folder too", starter.notice?.title == "HybridMac is in the folder Applications in your home folder")
        starter.notice = nil

        // The shader card: a finished store needs no words, only a new version that may know more shaders says so
        func shaders(ok: Bool = true, done: Bool, small: Bool = false, unread: Bool? = nil) throws -> Shaders {
            let more = unread.map { ", \"unread\": \($0)" } ?? ""
            return try JSONDecoder().decode(Shaders.self, from: Data("{\"ok\": \(ok), \"done\": \(done), \"small\": \(small)\(more), \"running\": false, \"ready\": 9, \"total\": 9, \"text\": \"t\"}".utf8))
        }
        let ready = try shaders(done: true, unread: false), new = try shaders(done: true, unread: true), part = try shaders(done: false, small: true, unread: true), old = try shaders(done: true)
        check("a new version says that one click may add shaders", [ready.hint, new.hint, part.hint, old.hint] == ["", "t", "t", ""] && [ready, new, part, old].allSatisfy(\.usable))

        // Settings
        await starter.load()
        check("a new user sees the steps that are left", starter.page == .game && StepsCard.needed(starter.status!, nil))
        check("the strip says why there is no start, but not twice beside the steps", PageName.allCases.map(starter.topic) == [nil, .locked, .locked, .locked, .locked]
            && starter.obstacle == "Choose the game first." && !starter.needsSetup)
        check("the window has everything it shows", starter.status != nil && starter.notice == nil)
        check("a new user gets the recommended profile", starter.status?.profile == starter.status?.recommended)
        starter.choose(game: wrong)
        await wait("a wrong file is refused with a reason") { !(starter.notice?.text ?? "").isEmpty }
        starter.notice = nil
        check("without a game there is no start", starter.status?.start.ok == false)
        starter.choose(game: game)
        await wait("the right file is taken") { starter.status?.game.ok == true && starter.status?.start.ok == true }
        check("then there is nothing to say", PageName.allCases.allSatisfy { starter.topic(on: $0) == nil && starter.news(on: $0).isEmpty })
        let big = NSHostingController(rootView: PlayButton().environment(starter))
        let widths = [60, 1000].map { big.sizeThatFits(in: CGSize(width: $0, height: 200)).width }
        check("the title of the big button is never cut off \(widths)", widths[0] == widths[1] && widths[1] > 60)

        // The strip above the cards: one message, always the one that matters most. Work with a card of its own is not shown twice
        let fine = starter.status!, lacking = fine.but(setup: .init(done: true, possible: true, own: ""), start: .init(ok: false, reason: "A file is missing: wine."))
        func strip(_ status: Status, _ work: Starter.Work = .none) -> [Topic?] {
            let one = Starter(status: status, shaders: nil, work: work, messages: [Message(text: "Something")])
            return PageName.allCases.map(one.topic)
        }
        check("the last message comes last", strip(fine) == Array(repeating: .last, count: 5))
        check("before that what keeps the game from starting", strip(lacking) == Array(repeating: .locked, count: 5))
        check("before that what is at work", strip(lacking, .setup) == Array(repeating: .working, count: 5) && strip(lacking, .shaders) == [.working, .working, nil, .working, .working]
            && strip(lacking, .updating) == [.working, .working, .working, .working, nil])
        check("while the game runs its messages", strip(fine, .playing(since: .now)) == Array(repeating: .last, count: 5))
        check("first of all a hang", strip(lacking.but(blocked: "Restart"), .setup) == Array(repeating: .blocked, count: 5))
        let missing = try shaders(done: false), unknown = try shaders(ok: false, done: false)
        func dots(_ status: Status, _ work: Starter.Work = .none, shaders: Shaders? = nil, found: Bool = false) -> [PageName] {
            let one = Starter(status: status, shaders: shaders ?? missing, work: work, update: found ? Message(state: "new") : nil)
            return PageName.allCases.filter { !one.news(on: $0).isEmpty }
        }
        check("a dot is where there is something to do", dots(lacking) == [.shaders, .mac] && dots(fine, found: true) == [.shaders, .mac])
        check("and gone while it is being done", dots(fine, .shaders).isEmpty && dots(lacking, .setup) == [.shaders] && dots(fine, .updating, found: true) == [.shaders])
        check("a click that may add shaders has one, wherever the window is open", [ready, new, part, old].map { dots(fine, shaders: $0) } == [[], [.shaders], [.shaders], []])
        check("before Setup only Setup has one", dots(lacking, shaders: unknown) == [.mac])

        // A save from somewhere else
        check("nothing is offered to somebody who has a save", starter.status?.saves?.kind == "original" && starter.status?.saves?.offer == nil)
        starter.take(save: words[5])
        await wait("a folder without a save is refused") { starter.notice?.title == "The save was not copied" && starter.notice?.text.hasPrefix("There is no save of this game") == true }
        await wait("the Mac went off during the first session: that one is saved before anything else") { starter.status?.saves?.kind == "session" }
        starter.notice = nil
        starter.take(save: words[6])
        await wait("the save of a WinMac is copied, and it says what comes next") { starter.notice?.title == "Your save is here" && starter.notice?.text.contains("The next start begins with it. Your own session is not lost") == true }
        starter.notice = nil
        await wait("and the session is kept beside it") { starter.status?.saves?.kind == "original" && starter.status?.saves?.earlier.count == 1 }
        func sheet(_ place: String? = nil) async -> SaveImport {
            starter.importSave()
            let model = starter.importing!
            await model.look()
            if let place { await model.look(in: URL(filePath: place)) }
            return model
        }
        let found = await sheet()
        check("the save of a WinMac on this Mac is found, with its slots", found.saves?.count == 1 && found.chosen?.port == "WinMac" && found.chosen?.place == "~/WinMac"
            && found.chosen?.slots.map(\.name) == ["Chapter 1"] && found.trouble.isEmpty)
        check("without a session nobody is asked, but it says where the one before goes", found.uses == [.play]
            && found.meaning == "The next start begins with this save and its settings. The one you copied before is not lost: it moves to “Go back…”.")
        await found.look(in: URL(filePath: words[5]))
        check("a folder without a save is refused, and the sheet stays as it was", found.trouble.hasPrefix("There is no save of this game") && found.saves?.count == 1 && starter.importing != nil)
        await found.look(in: URL(filePath: words[7]))
        check("a ZIP file comes first in the list", found.saves?.map(\.port) == ["Chapter 2.zip", "WinMac"] && found.chosen?.slots.map(\.name) == ["Chapter 2"]
            && found.chosen?.place == "Größe é" && found.trouble.isEmpty)
        starter.importing = nil
        func height(_ saves: Int, slots: Int, damaged: Int = 0) throws -> CGFloat {
            let slot = "{\"name\": \"Chapter\", \"label\": \"27 Nov 2026, 18:01\"}"
            let list = (0..<saves).map { "{\"path\": \"/\($0)\", \"port\": \"All.zip\", \"place\": \"\($0)\", \"label\": \"27 Nov 2026, 18:01\", \"slots\": [\(Array(repeating: slot, count: slots).joined(separator: ", "))], \"free\": 1, \"damaged\": \(damaged), \"settings\": true}" }
            let answer = try JSONDecoder().decode(SaveImport.Answer.self, from: Data("{\"kind\": \"session\", \"found\": [\(list.joined(separator: ", "))]}".utf8))
            return NSHostingController(rootView: ImportSheet(model: SaveImport(answer)).environment(starter)).sizeThatFits(in: CGSize(width: 560, height: CGFloat.infinity)).height
        }
        let few = try [height(1, slots: 1), height(1, slots: 2), height(2, slots: 2), height(2, slots: 2, damaged: 1)], many = try [height(10, slots: 4), height(11, slots: 1, damaged: 1), height(40, slots: 30)]
        check("the sheet is as high as its list, and fits on every screen \(few) \(many)", few == few.sorted() && Set(few).count == 4 && Set(many).count == 1 && many[0] > few[3] && many[0] < 640)
        starter.set("traffic", to: .number(0.8))
        check("a slider moves at once", starter.status?.option("traffic").map { starter.value($0) } == .number(0.8))
        await wait("a change makes the profile Custom") { starter.status?.choice["traffic"] == .number(0.8) && starter.status?.profile == "custom" }
        starter.use(profile: "standard")
        await wait("a profile brings its settings back") { starter.status?.profile == "standard" && starter.status?.choice["traffic"] == .number(0.5) }
        // Every size and every frame rate. A new output brings its own inner size, and what does not go with them is grey, with the reason
        func reason(_ option: String, _ value: String) -> String { starter.status?.option(option)?.values.first { $0.id == value }?.blocked ?? "?" }
        for (output, first, others) in [("4k", "1472x828", ["1664x936", "1920x1080", "2560x1440", "game"]), ("1440p", "1472x828", ["1280x720", "1664x936", "1920x1080", "2560x1440", "game"]),
                                        ("1080p", "1280x720", ["1472x828", "1664x936", "1920x1080"])] {
            starter.set("output", to: .name(output))
            await wait("\(output) begins with \(first)") { starter.status?.choice["output"] == .name(output) && starter.status?.choice["inner"] == .name(first) }
            for inner in others {
                starter.set("inner", to: .name(inner))
                await wait("\(inner) goes with it") { starter.status?.choice["inner"] == .name(inner) }
            }
            check("the others are grey", reason("inner", "1280x720").isEmpty == (output != "4k") && reason("inner", "2560x1440").isEmpty == (output != "1080p"))
            check("one of them is native", starter.status?.option("inner")?.values.filter { $0.name.hasSuffix(", native") }.map(\.id) == ["1080p": ["1920x1080"], "1440p": ["2560x1440"], "4k": []][output])
            check("FSR 4 is off where its runtime has no parts for it", (starter.status?.choice["fsr4"] == .name("on")) == (output == "1080p") && reason("fsr4", "on").contains("only has the parts for 1080p") == (output != "1080p"))
        }
        for rate in ["40", "60", "max"] {
            starter.set("frame_rate", to: .name(rate))
            await wait("a frame rate of \(rate)") { starter.status?.choice["frame_rate"] == .name(rate) }
            check("then no generated frames", reason("frame_generation", "on").hasPrefix("Only with a frame rate of 30"))
        }
        let sizes = starter.status!, page = NSHostingController(rootView: ChoiceCard(option: sizes.option("frame_rate")!, fixed: "").environment(starter))
        let room = NSHostingController(rootView: OptionControl(option: sizes.option("frame_rate")!).fixedSize().environment(starter)).sizeThatFits(in: CGSize(width: 1000, height: 100)).width
        check("its card has room for all of them \(room)", room > 200 && room < 340 && page.sizeThatFits(in: CGSize(width: 390, height: CGFloat.infinity)).height > 100)
        starter.use(profile: "standard")
        await wait("Standard is 1080p, 1280 × 720 and 30 again") { starter.status?.profile == "standard" && starter.status?.choice["frame_rate"] == .name("30") && starter.status?.choice["inner"] == .name("1280x720") }
        // Series S leaves no size to choose. The page says why, and has the way out: the console itself is on another page
        func free(_ option: String) -> [String] { starter.status?.option(option)?.values.filter(\.blocked.isEmpty).map(\.id) ?? [] }
        starter.set("console", to: .name("s"))
        await wait("with Series S there is one size of each") { free("output") == ["1080p"] && free("inner") == ["1280x720"] }
        let picture = Lines(PicturePage(), starter), trouble = faults(starter.status!, Lines.pages(starter))
        let why = [reason("output", "4k"), reason("inner", "1920x1080")], said = why.map { reason in picture.texts.count { $0.contains(reason) } }
        check("the page says why, once for all of them \(said)", said == [1, 1] && why.allSatisfy { $0.hasPrefix("Series S ") })
        check("and nothing is wrong with it \(trouble)", trouble.isEmpty)
        picture.press("Use Series X")
        await wait("one click is Series X, and all is as it was") { starter.status?.choice["console"] == .name("x") && starter.status?.profile == "standard" }
        check("then the button is gone, and there is something to choose", !Lines(PicturePage(), starter).texts.contains("Use Series X") && free("output").count == 3 && free("inner").count == 4)
        // The same on other Macs: with less memory, with an older chip, without the title notes
        let others = try String(contentsOf: URL(filePath: words[8]), encoding: .utf8).split(separator: "\n").map { try JSONDecoder().decode(Status.self, from: Data($0.utf8)) }
        let bad = others.compactMap { other in faults(other, Lines.pages(Starter(status: other, shaders: nil))).first.map { "\(other.mac.line): \($0)" } }
        check("whatever is grey says why, on other Macs too \(others.count) \(bad.first ?? "")", others.count > 20 && bad.isEmpty)
        // HDR belongs to no profile, and generated frames switch it off, with the reason
        starter.set("hdr", to: .name("on"))
        await wait("HDR is on, and it is still Standard") { starter.status?.choice["hdr"] == .name("on") && starter.status?.profile == "standard" }
        starter.set("frame_generation", to: .name("on"))
        await wait("generated frames switch HDR off") { starter.status?.choice["frame_generation"] == .name("on") && starter.status?.choice["hdr"] == .name("off") }
        check("its card says why", reason("hdr", "on").hasPrefix("Not together with frame generation"))
        starter.use(profile: "standard")
        await wait("without them it goes again") { starter.status?.choice["frame_generation"] == .name("off") && reason("hdr", "on").isEmpty }
        starter.set("log", to: .name("on"))
        await wait("the log is on") { starter.status?.choice["log"] == .name("on") }

        // The keys show themselves once: when the keyboard is chosen here. Not before the menu is gone, and without waiting for the core
        func turn(_ mode: RunLoop.Mode) { RunLoop.main.run(mode: mode, before: .now + 0.05) }
        check("no other setting and no profile shows the keys", !starter.showingKeys && starter.status?.keys?.shown == false)
        starter.set("controller", to: .name("keyboard"))
        turn(.eventTracking)
        check("nor does the keyboard while the menu is open", !starter.showingKeys)
        await wait("then they are there at once") { starter.showingKeys && starter.status?.keys?.shown == false }
        starter.showingKeys = false
        await wait("the core remembers it") { starter.status?.keys?.shown == true }
        for controller in ["xbox", "keyboard"] {
            starter.set("controller", to: .name(controller))
            turn(.default)
            check("\(controller): from now on only the question mark shows them", !starter.showingKeys)
            await wait("and it is chosen") { starter.status?.choice["controller"] == .name(controller) }
        }
        // Return and Esc close them. The window they stand in for this is never shown
        let panel = NSWindow(contentRect: CGRect(x: 0, y: 0, width: Look.Keys.width, height: 535), styleMask: .borderless, backing: .buffered, defer: false)
        panel.contentView = NSHostingView(rootView: KeysPanel(title: "", keys: starter.status!.keys!).environment(starter))
        for (name, key, code) in [("Return", "\r", 36), ("Esc", "\u{1b}", 53)] as [(String, String, UInt16)] {
            let press = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: panel.windowNumber, context: nil, characters: key,
                                         charactersIgnoringModifiers: key, isARepeat: false, keyCode: code)!
            starter.showingKeys = true
            await wait("\(name) closes them") { panel.performKeyEquivalent(with: press) && !starter.showingKeys }
        }

        // The game
        try script("gut")
        starter.play()
        await wait("the game runs") { if case .playing = starter.work { true } else { false } }
        check("its messages are on every page", !starter.messages.isEmpty && PageName.allCases.allSatisfy { starter.topic(on: $0) == .last })
        await wait("the game ends") { !starter.busy }
        check("a clean end only shows the log", starter.notice == nil && starter.openLog != nil)
        let noted = await starter.note("It ran fine.", on: starter.openLog!)
        check("a note goes into the log", noted?.note == "It ran fine." && noted?.summary.contains("It ran fine.") == true)
        check("a short session says why it makes no benchmark", noted?.benchmark.reason.hasPrefix("Too short") == true && noted?.benchmark.scenes.count == 6)
        let report = await starter.report("world", "- fine", on: starter.openLog!)
        check("and it was not the built-in one", noted?.benchmark.builtin == "" && noted?.benchmark.result == "")
        check("and makes none", report == nil && starter.notice?.title == "The benchmark was not made" && starter.notice?.text.hasPrefix("Too short") == true)
        starter.notice = nil
        starter.openLog = nil
        check("the session is where the next start goes on", starter.status?.saves?.kind == "session")
        let asked = await sheet()
        check("whoever has played is asked first", asked.uses == [.play, .keep] && asked.use == .play && asked.meaning.hasSuffix("Your own progress is not lost: it moves to “Go back…”."))
        asked.use = .keep
        check("a copy for later says where to find it", asked.meaning.hasSuffix("choose “To your original save” under “Go back…”."))
        await starter.finish(asked)
        check("only copied, the session stays", starter.importing == nil && starter.notice?.text.contains("the next start still continues from your last session") == true && starter.status?.saves?.kind == "session")
        starter.notice = nil
        await starter.finish(sheet())
        check("the sheet closes and says what comes next", starter.importing == nil && starter.notice?.text.contains("The next start begins with it. Your own session is not lost") == true)
        starter.notice = nil
        await wait("a yes switches, and the session can come back") { starter.status?.saves?.kind == "original" && starter.status?.saves?.earlier.count == 2 }
        let one = await sheet(words[7])
        check("one slot from the net belongs beside the own ones", one.use == .add && one.uses == [.play, .add] && one.meaning == "It comes in beside your own slots. None of yours is replaced.")
        await starter.finish(one)
        check("and is there", starter.notice?.text == "Added to your save: “Chapter 2”." && starter.status?.saves?.kind == "session" && starter.status?.saves?.earlier.count == 2)
        starter.notice = nil
        let twice = await sheet(words[7])
        check("a second time its place is taken", twice.use == .play && !twice.uses.contains(.add))
        await starter.finish(twice)
        let earlier = starter.status?.saves?.earlier ?? []
        check("what has to make way can come back, a copied save too \(earlier.map(\.label))", starter.notice?.text.hasSuffix("The one you copied before is kept too, you can go back to it at any time.") == true
            && earlier.count == 4 && zip(earlier, ["Your progress until ", "Copied save, replaced on ", "Your progress until ", "Your progress until "]).allSatisfy { $0.label.hasPrefix($1) })
        starter.notice = nil
        starter.useSave("restore", earlier[1].id)
        await wait("and does") { starter.status?.saves?.kind == "session" }

        // The benchmark: own save, own settings, it ends by itself, and nothing of it stays
        let before = starter.status!, offered = before.benchmark
        check("the benchmark offers both consoles and says what to do", offered.values.map(\.id) == ["x", "s"] && offered.reason.isEmpty && offered.steps.count == 4)
        try script("benchmark")
        starter.play(benchmark: "s")
        await wait("the benchmark runs") { if case .playing = starter.work { true } else { false } }
        await wait("the game closes by itself") { !starter.busy }
        let result = starter.openLog?.benchmark
        check("the result is there at once", starter.notice == nil && result?.builtin == "Xbox Series S" && result?.result == "28.6 FPS on average, 28.6 in the median" && result?.reason == "")
        let sent = await starter.report("", "", on: starter.openLog!)
        check("a message to HybridMac is filled in", sent?.issue.host() == "github.com" && sent?.issue.path() == "/TheHandsomeShr3k/HybridMac/issues/new" && sent?.text.contains("native_fps=28.57") == true)
        check("settings and save are the ones from before", starter.status?.choice == before.choice && starter.status?.saves?.kind == before.saves?.kind && starter.status?.saves?.earlier.count == before.saves?.earlier.count)
        starter.openLog = nil

        try script("laeuft")
        starter.play()
        await wait("the game runs again") { if case .playing = starter.work { true } else { false } }
        starter.stop()
        check("the button is off while the game closes", starter.stopping)
        await wait("Quit game closes it") { !starter.busy }
        check("quitting is not an error", starter.notice == nil)
        starter.openLog = nil

        starter.set("log", to: .name("off"))
        await wait("the log is off") { starter.status?.choice["log"] == .name("off") }
        try script("absturz")
        starter.play()
        await wait("a crash is said") { !starter.busy && starter.notice != nil }
        check("its log can still be saved", starter.notice?.unsaved != nil && !starter.news(on: .performance).isEmpty)
        starter.saveLog(of: starter.notice!.unsaved!)
        await wait("and is saved") { starter.openLog != nil }
        await wait("four logs are listed") { starter.status?.logs.list.count == 4 }
        check("the dot stays for the session the Mac went off in", !starter.news(on: .performance).isEmpty)
        starter.openLog = nil
        starter.saveLog(of: starter.status!.logs.unsaved)
        await wait("its log is saved too") { starter.openLog != nil && starter.status?.logs.list.count == 5 }
        check("and the dot is gone", starter.news(on: .performance).isEmpty)
        // By now every menu of the window has something in it. The one for the scene is in the sheet of a log
        let pages = Lines.pages(starter) + [Lines(BenchmarkPart(log: noted!.long), starter)], wrongs = faults(starter.status!, pages)
        let ticked = Set(pages.flatMap(\.menus).joined().filter { $0.state == .on }.map(\.title))
        check("the menus tick what is chosen \(ticked.sorted())", ticked == ["Standard", "Keyboard and mouse", "Full screen, Game Mode", "1280 × 720", "Choose where you played"])
        check("only once, and nothing else is wrong \(wrongs)", wrongs.isEmpty && Set(pages.flatMap(\.texts)).isSuperset(of: ["Go back…", "To your original save", "Delete logs…"]))
        (starter.openLog, starter.notice) = (nil, nil)

        // Updates, with a question on the way
        starter.checkForUpdates()
        await wait("an update is found") { starter.update?.state == "new" && starter.update?.subjects?.count == 2 }
        check("its page has a dot", !starter.news(on: .mac).isEmpty)
        for yes in [false, true] {
            starter.install()
            await wait("a download asks first") { starter.question != nil }
            starter.answer(yes)
            await wait(yes ? "yes goes on" : "no loads nothing") { !starter.busy && (yes ? starter.switchTo != nil : starter.notice != nil) }
            starter.notice = nil
        }
        starter.use(version: starter.switchTo!.version!, agreed: true)
        starter.switchTo = nil
        await wait("the new version is used") { !starter.busy && starter.update?.text == "switched" }
        starter.goBack()
        await wait("a longer step shows how far it is") { starter.work == .updating && starter.progress?.fertig == 1 }
        check("on every page but its own", starter.share == 0.5 && PageName.allCases.map(starter.topic) == [.working, .working, .working, .working, nil])
        starter.stop()
        await wait("Stop ends it") { !starter.busy }
        try await popups(starter, act: script, check: check) { await wait($0, until: $1) }

        // FSR 4: nothing to offer while its runtime is there; a click takes the one of WinMac, the other one asks for a folder first
        check("no button without a reason", starter.status?.options.allSatisfy { $0.buttons.isEmpty } == true)
        starter.addFSR4(asking: false)
        await wait("FSR 4 is taken over and built in") { !starter.busy && starter.notice?.title == "FSR 4" && starter.notice?.text == "FSR 4: --json" }
        starter.notice = nil

        // Setup: the private folder of another Mac, and what is still missing
        starter.use(privateFolder: game.deletingLastPathComponent())
        await wait("a wrong folder is refused with a reason") { !starter.busy && starter.notice?.text.contains("not a private folder") == true }
        starter.notice = nil
        starter.use(privateFolder: URL(filePath: words[5]))
        await wait("parts that are not the same ask first") { starter.question?.yes == "Take the chosen ones" && starter.question?.no == "Keep mine" }
        check("its own words, not those of a download", starter.question?.title == "Which ones should count?" && starter.work == .setup)
        starter.answer(false)
        await wait("one sentence says what was found") { !starter.busy && starter.notice?.text.hasPrefix("Taken over: list for the shadows. Kept as they are: title notes.") == true }
        check("and that Setup has to run", starter.notice?.setup == true)
        for yes in [false, true] {
            starter.notice = nil
            starter.runSetup()
            await wait("Setup asks in the window") { starter.question?.version == "downloads" }
            starter.answer(yes)
            await wait(yes ? "and says when it is finished" : "a no says what is missing") { !starter.busy && starter.notice?.title == (yes ? "Setup" : "Your turn") }
        }
        starter.notice = nil

        // A hang: nothing starts any more
        try script("bremse")
        starter.play()
        await wait("a hang is said") { !starter.busy && starter.notice?.title == "Please restart your Mac" }
        check("the start stays locked", starter.status?.blocked.isEmpty == false && starter.obstacle == "Restart your Mac first." && PageName.allCases.allSatisfy { starter.topic(on: $0) == .blocked })
        try await everySize(starter.core!, others: others, check: check)
        starter.deleteLogs()
        await wait("the logs are deleted") { starter.status?.logs.list.isEmpty == true }
        print("everything works")
    }
}

extension Click {
    /// Every page is there completely in every window that can be set, in all the states that are usual, with a message of two lines above it: nobody has
    /// to scroll. A larger window never has smaller type, and one that was dragged looks like one that was that large from the start.
    @MainActor static func everySize(_ core: Core, others: [Status], check: (String, Bool) -> Void) async throws {
        let sizes = [Fit.least] + [(960, 640), (960, 800), (1100, 760), (1240, 860), (1280, 800), (1512, 860), (1512, 982), (1728, 1080), (2560, 1400)].map { CGSize(width: $0, height: $1) }
        let steps = (0...80).flatMap { w in (0...50).map { h in CGSize(width: 900 + 23 * w, height: 600 + 19 * h) } }
        check("a larger window never has smaller type", steps.allSatisfy { size in
            let here = Fit(window: size).percent
            return here <= Fit(window: CGSize(width: size.width + 23, height: size.height)).percent && here <= Fit(window: CGSize(width: size.width, height: size.height + 19)).percent
        })
        let screens = [CGSize(width: 1512, height: 884), CGSize(width: 1470, height: 848), CGSize(width: 1440, height: 800), CGSize(width: 1024, height: 560)], first = screens.map(Fit.first)
        // On one width the head changes once from flat to tall, and the room between the cards goes with it. It does not go back and forth
        let ways = stride(from: 900.0, through: 2560, by: 20).map { width in stride(from: 600.0, through: 1420, by: 4).map { Fit(window: CGSize(width: width, height: $0)) } }
        func turns(_ way: [Fit], _ what: (Fit) -> Bool) -> Int { zip(way, way.dropFirst()).count { what($0) != what($1) } }
        check("while a window is dragged higher the head becomes tall once", ways.allSatisfy { turns($0, \.flat) <= 1 && turns($0, \.low) <= 3 && !$0.last!.flat })
        check("the first window fits on the screen, and there everything has its full size", zip(screens, first).allSatisfy { $1.width <= $0.width && $1.height <= $0.height }
            && first.prefix(3).allSatisfy { Fit(window: $0).percent == 100 } && !Fit(window: first[0]).flat)

        // The states: what the core says about other choices, about a Mac without the parts of FSR 4, like most after the first setup, and about one without the title notes too
        var parts = try JSONSerialization.jsonObject(with: Data(contentsOf: URL(filePath: core.paths!))) as! [String: Any]
        func less(_ part: String) throws -> Core {
            parts[part] = nil
            let fewer = URL(filePath: core.paths!).deletingLastPathComponent().appending(path: "no \(part).json")
            try JSONSerialization.data(withJSONObject: parts).write(to: fewer)
            return Core(repo: core.repo, paths: fewer.path)
        }
        let bare = try less("fsr4"), empty = try less("titel"), frames = "\"frame_generation\": \"on\", \"frame_generation_cleanup\": \"on\""
        var states: [(String, Status)] = []
        for (name, core, choice) in [("Series X", core, ""), ("Series S", core, "\"console\": \"s\""), ("keyboard", core, "\"controller\": \"keyboard\", \"log\": \"on\""),
                                     ("1440p with frame generation", core, "\"output\": \"1440p\", \"inner\": \"1472x828\", " + frames), ("Series S with frame generation", core, "\"console\": \"s\", " + frames),
                                     ("Series X without FSR 4", bare, ""), ("Series S without FSR 4", bare, "\"console\": \"s\""),
                                     ("Series X without title notes", empty, ""), ("Series X without title notes, with frame generation", empty, frames)] {
            states.append((name, try await core.ask(["state", "--json", "--choice", "{\(choice)}"], as: Status.self).but(start: .init(ok: true, reason: ""), blocked: "")))
        }
        // An M3 or M4 has one more card on the page for the shaders, and a long one
        let chip = others.first { $0.option("m5_shaders") != nil }!
        states.append((chip.mac.line, chip.but(start: .init(ok: true, reason: ""), blocked: "")))
        func shaders(_ done: Bool) throws -> Shaders {
            try JSONDecoder().decode(Shaders.self, from: Data("{\"ok\": true, \"done\": \(done), \"small\": false, \"running\": false, \"ready\": 9, \"total\": 12, \"text\": \"Shaders are not prepared for this graphics chip yet.\"}".utf8))
        }
        let due = try shaders(false), done = try shaders(true)
        // More on the page Game: a save that was found, and the original beside HybridMac
        let (_, small) = states[1], version = small.option("version")!, both = version.values + [.init(id: "original", name: "Original", text: "WinMac by its author, unchanged.", blocked: "", rule: false)]
        let fuller = [("Series S and a save in WinMac", small.but(saves: .init(kind: "new", text: "Starts a new game.", original: false, earlier: [], offer: .init(path: "/x", port: "WinMac", label: "24 Dec, 21:40"), note: nil))),
                      ("Series S beside the original, played once", small.but(options: small.options.map { option in
                          option.id != "version" ? option : .init(id: option.id, title: option.title, card: option.card, text: option.text, shown: option.shown, badge: option.badge, remark: option.remark, value: option.value,
                                                                  applies: option.applies, values: both, range: nil, buttons: [], instead: nil)
                      }, saves: .init(kind: "session", text: "Continues from your last session.", original: false, earlier: [.init(id: "1", label: "24 Dec, 21:40")], offer: nil, note: nil)))]
        let long = Message(text: "The log of the last session is saved.\nmacOS checks for malware at 14:20 at the latest, even in the middle of a game.")

        /// The window of the app, but it is never shown
        func window(_ starter: Starter, _ size: CGSize) -> NSWindow {
            let window = NSWindow(contentRect: CGRect(origin: .zero, size: size), styleMask: [.titled, .resizable, .fullSizeContentView], backing: .buffered, defer: true), view = NSHostingView(rootView: MainWindow().look().environment(starter))
            view.sizingOptions = []
            window.setFrame(CGRect(origin: .zero, size: size), display: false)       // first, or for a moment the view is as high as with a title bar
            window.contentView = view
            view.layoutSubtreeIfNeeded()
            return window
        }
        func scrolls(_ view: NSView) -> [NSScrollView] { (view as? NSScrollView).map { [$0] } ?? view.subviews.flatMap(scrolls) }
        /// What does not fit there. Each window has to be gone before the next: SwiftUI has no room for a thousand of them
        func hidden(_ name: String, _ starter: Starter, _ size: CGSize, _ page: Fit.Page = .tabs) -> [String] {
            Look.fit = Fit(window: size, page: page)
            let more = autoreleasepool { scrolls(window(starter, size).contentView!).map { $0.documentView!.frame.height - $0.contentView.bounds.height } }
            return more.count == (page == .result ? 2 : 1) && more.last! < 0.5 && Look.fit == Fit(window: size, page: page) ? [] : ["\(name) \(Int(size.width))×\(Int(size.height)) at \(Look.fit.percent) %: \(more)"]
        }
        func hidden(_ page: PageName, _ status: Status, _ shaders: Shaders, _ size: CGSize) -> [String] {
            let starter = Starter(status: status, shaders: shaders, messages: [long, long])
            starter.page = page
            return hidden("\(page)", starter, size)
        }
        for (name, status) in states {
            let missing = sizes.flatMap { size in
                PageName.allCases.flatMap { hidden($0, status, due, size) } + hidden(.game, status, done, size) + hidden(.shaders, status, done, size)
            }
            check("\(name): every page fits into every window \(missing.prefix(4).joined(separator: ", "))", missing.isEmpty)
        }
        for (name, status) in fuller {
            let missing = sizes.flatMap { hidden(.game, status, due, $0) + hidden(.game, status, done, $0) }
            check("\(name): the page Game fits into every window \(missing.prefix(4).joined(separator: ", "))", missing.isEmpty)
        }
        // A version to go back to: its sentence stands on the card with every other line it can have
        let (_, large) = states[0], now = large.updates!, was = Status.Built(id: "before", commit: "0123456", built: "2026-12-24 10:00")
        let back = "\"Go back\" makes everything as it was with version 0123456 of 24 Dec 2026. Your settings and saves stay. Click \"Make native\" afterwards: the shaders have to be prepared again."
        let older = large.but(updates: .init(commit: now.commit, date: now.date, base: now.base, version: now.version, previous: was.id, versions: [was], original: now.original, auto: true, note: back, unfinished: ""))
        let news = Message(text: "4 new changes.", state: "new", subjects: Array(repeating: "The shaders are ready sooner, and the game no longer stops for a moment", count: 4))
        // Stopped before its end: the card says so whatever a look before has found, and only "Update" is offered, which finishes it
        let halfway = "The update is not finished yet. \"Update\" finishes it, and nothing has to be loaded again."
        let next = Status.Built(id: "next", commit: "89abcde", built: "2026-12-26 10:00")
        func built(_ unfinished: String) -> Status {
            large.but(updates: .init(commit: now.commit, date: now.date, base: now.base, version: now.version, previous: was.id, versions: [next, was], original: now.original, auto: true, note: back, unfinished: unfinished))
        }
        for (name, update) in [("without a look", nil), ("after a look", news)] {
            let texts = Lines(MacPage(), Starter(status: built(halfway), shaders: done, update: update)).texts
            check("an update that is not finished says so, \(name) \(texts)", texts.contains(halfway) && texts.count { $0 == "Update" } == 1 && !texts.contains("Use the new version") && !texts.contains("4 new changes."))
        }
        check("a version that waits for its use is offered as before", Lines(MacPage(), Starter(status: built(""), shaders: done)).texts.contains("Use the new version"))
        for (name, older, update) in [("a way back", older, nil), ("a way back and an update", older, news), ("an update that is not finished", built(halfway), nil)] {
            let missing = sizes.flatMap { size in
                let starter = Starter(status: older, shaders: done, messages: [long, long], update: update)
                starter.page = .mac
                return hidden(name, starter, size)
            }
            check("\(name): the page This Mac fits into every window \(missing.prefix(4).joined(separator: ", "))", missing.isEmpty)
        }
        // And the highest pages into the lowest and narrowest window of every kind, at every tenth percent
        var least: [Fit: CGSize] = [:]
        for width in stride(from: 900.0, through: 2560, by: 10) {
            for height in stride(from: 600.0, through: 1420, by: 5) {
                let size = CGSize(width: width, height: height), fit = Fit(window: size)
                if fit.percent % 10 == 0, (least[fit]?.height ?? .infinity) > height { least[fit] = size }
            }
        }
        let missing = least.values.flatMap { size in [4, 6].flatMap { hidden(.picture, states[$0].1, due, size) } + hidden(.game, states[1].1, due, size) + hidden(.performance, states[2].1, due, size) }
        check("and into \(least.count) more, each just high enough for its kind \(missing.prefix(6).joined(separator: ", "))", missing.isEmpty)

        // The two pages without tabs, also in wide windows that are not high
        let wide = [(1240, 640), (1400, 700), (1500, 690), (1500, 710), (1700, 620)].map { CGSize(width: $0, height: $1) }, ready = Installer.Step.allCases.filter { ![.setup, .app].contains($0) }
        let rest = ["Build tools", "Wine for the Hybrid", "HybridMac itself", "Ray tracing programs"].map { Installer.Part(id: $0, text: $0, state: .waiting) }
        let installers = [("the question", Installer(page: .question)), ("all is to do", Installer(page: .steps, yours: Installer.Step.own, working: [.files])),
                          ("a step that failed", Installer(page: .steps, done: ready, failed: [.setup: "Wine for the Hybrid did not work. If this Mac was offline, just try again."], parts: rest))]
        for (name, installer) in installers {
            let missing = (sizes + wide).flatMap { hidden(name, Starter(status: nil, shaders: nil, installer: installer), $0, .install) }
            check("installing, \(name): it fits into every window \(missing.prefix(4).joined(separator: ", "))", missing.isEmpty)
        }
        let result = SessionLog(path: "/x.zip", name: "x", day: "26 Dec", version: "Hybrid", level: "Medium", note: "", summary: "", bytes: 9, seconds: 240, fps: 30, files: [], benchmark: .init(
            reason: "", builtin: "Series X", result: "30.0 FPS on average, 33.3 ms in the median, slowest 1 % 24.1 FPS", scenes: [],
            numbers: .init(text: "The graphics chip needs **29.3 ms** for a frame, and the next one is due after 33.3 ms. So it has 4.0 ms to spare.", chip: 29.3, next: 33.3, rows: Array(repeating: [30, 33.3, 88], count: 4))))
        let cut = (sizes + wide).flatMap { size in
            let starter = Starter(status: states[0].1, shaders: done)
            starter.openLog = result
            return hidden("result", starter, size, .result)
        }
        check("the result of the benchmark fits into every window \(cut.prefix(4).joined(separator: ", "))", cut.isEmpty)
        let opened = Starter(status: states[0].1, shaders: done), low = CGSize(width: 1500, height: 690), under = window(opened, low)
        for (log, page) in [(result, .result), (nil, .tabs)] as [(SessionLog?, Fit.Page)] {
            opened.openLog = log
            try await Task.sleep(for: .milliseconds(200))
            under.contentView!.layoutSubtreeIfNeeded()
            check("while it is open the window is filled for it, and then for the tabs again", Look.fit == Fit(window: low, page: page) && Fit(window: low, page: .result) != Fit(window: low))
        }

        /// `corner`: only that much of the upper right one, as fast as possible
        func picture(_ window: NSWindow, corner: CGSize? = nil) -> Data {
            RunLoop.main.run(until: .now + (corner == nil ? 0.2 : 0.01))
            let view = window.contentView!, part = corner.map { CGRect(x: view.bounds.width - $0.width, y: view.isFlipped ? 0 : view.bounds.height - $0.height, width: $0.width, height: $0.height) } ?? view.bounds
            let picture = view.bitmapImageRepForCachingDisplay(in: part)!
            view.layoutSubtreeIfNeeded()
            view.cacheDisplay(in: part, to: picture)
            return Data(bytes: picture.bitmapData!, count: picture.bytesPerRow * picture.pixelsHigh)
        }
        // Whatever this Mac is called, the name and the big button never reach the button on the right
        let over = stride(from: 900.0, through: 1300, by: 20).flatMap { width in
            [640.0, 860].compactMap { height in
                let size = CGSize(width: width, height: height)
                Look.fit = Fit(window: size)
                let seen = ["M4", "MacBook Pro · M4 Max · 40 GPU cores · 128 GB · macOS 27.2.1"].map { name in
                    let status = states[0].1.but(mac: .init(line: name, missing: []), setup: .init(done: false, possible: true, own: ""))
                    return autoreleasepool { picture(window(Starter(status: status, shaders: done), size), corner: CGSize(width: 96 * Look.zoom, height: 60 * Look.zoom)) }
                }
                return seen[0] == seen[1] && Set(seen[0]).count > 9 ? nil : "\(Int(width))×\(Int(height))"
            }
        }
        check("the buttons of the head never lie on each other \(over.prefix(4))", over.isEmpty)

        let frame = states[3].1
        for page in PageName.allCases {
            let starter = Starter(status: frame, shaders: due, messages: [long])
            starter.page = page
            let dragged = window(starter, CGSize(width: 1512, height: 982))
            _ = picture(dragged)
            check("the window itself says how large it is", Look.fit == Fit(window: CGSize(width: 1512, height: 982)))
            dragged.setFrame(CGRect(origin: .zero, size: Fit.least), display: false)
            let smaller = picture(dragged)
            check("\(page): after dragging nothing is left of the old size", Look.fit == Fit(window: Fit.least) && smaller == picture(window(starter, Fit.least)))
        }
        Look.fit = Fit()
    }
}
