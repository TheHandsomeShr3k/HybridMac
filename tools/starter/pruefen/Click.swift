// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// Uses the window without a window: everything a click does, against a small made-up Mac (bausteine.py). Started by test_fenster.py.
//   Click REPO PFADE.JSON GAME.exe WRONG.exe FOLDER-WITH-A-PRIVATE-FOLDER WINMAC-WITH-A-SAVE ONE-SLOT.zip OTHER-MACS.jsonl
import SwiftUI
import Synchronization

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
    func but(mac: Mac? = nil, setup: Setup? = nil, choice: [String: Setting]? = nil, options: [Option]? = nil, saves: Saves? = nil, start: Start? = nil, blocked: String? = nil,
             updates: Updates? = nil) -> Status {
        Status(mac: mac ?? self.mac, setup: setup ?? self.setup, profile: profile, recommended: recommended, recommendation: recommendation, profiles: profiles, game: game, choice: choice ?? self.choice,
               notes: notes, options: options ?? self.options, size: size, saves: saves ?? self.saves, guard: self.guard, start: start ?? self.start, benchmark: benchmark, blocked: blocked ?? self.blocked,
               running: running, logs: logs, keys: keys, updates: updates ?? self.updates, controller: controller)
    }
}

extension Status {
    /// The same Mac without AMD Redstone: its button stands under the option for the pictures in between
    var withoutRedstone: Status {
        but(options: options.map { option in
            var other = option
            other.get = option.id == "frame_generation" ? "Get AMD Redstone" : nil
            return other
        })
    }
}

extension SessionLog {
    /// The same session, long enough for others to compare
    var long: SessionLog {
        SessionLog(path: path, name: name, day: day, version: version, level: level, note: note, summary: summary, bytes: bytes, seconds: seconds, hours: hours, fps: fps, files: files,
                   benchmark: Benchmark(reason: "", builtin: "", result: "", scenes: benchmark.scenes, numbers: nil))
    }
}

@MainActor private extension Starter {
    var effects: [Status.Option] { ["heat_haze", "distance_blur", "depth_of_field", "vignette"].compactMap { status?.option($0) } }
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
        [Lines(GamePage(), starter), controls(starter), Lines(PicturePage(), starter), Lines(ShadersPage(), starter), Lines(PerformancePage(), starter), Lines(MacPage(), starter),
         Lines(EffectsPanel(options: starter.effects), starter), controls(starter, .buttons)]
    }

    /// The page Controls: the part with what can be set, or the other one
    static func controls(_ starter: Starter, _ part: Controls.Part = .settings) -> Lines {
        starter.controls.part = part
        return Lines(ControlsPage(), starter)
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
    @MainActor static var opened: [URL] = []            // the pages a real browser would have shown
    @MainActor static var handed: [URL] = []            // and the files that would have been copied for them
    private static let settings = Mutex<[String: String]>([:])      // what the app would have kept in its settings of macOS

    @MainActor static func main() async throws {
        let words = CommandLine.arguments, game = URL(filePath: words[3]), wrong = URL(filePath: words[4])
        var noBrowser = Outside()
        noBrowser.browse = { opened.append($0) }
        noBrowser.hand = { handed.append($0) }
        noBrowser.leave = { names in
            left.append(names)
            return names.intersection(stubborn)
        }
        noBrowser.kept = { name in settings.withLock { $0[name] } }
        noBrowser.keep = { name, value in settings.withLock { $0[name] = value } }
        let starter = Starter(core: Core(repo: URL(filePath: words[1]), paths: words[2]), installer: Installer(noBrowser))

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
            // macOS ticks the chosen line itself. A picture in a line is a second tick: once the style for the tick boxes of the window put one there. How many pictures AMD Redstone makes and the switch
            // for the Neural Engine, each below a line of its own, have their own tick
            let own = ["frame_multiplier", "redstone_neural"].compactMap(status.option).flatMap { $0.isSwitch ? [$0.title] : $0.values.map(\.name) }
            let twice = pages.flatMap(\.menus).filter { lines in
                let apart = lines.contains { $0.title == "AMD Redstone" } ? own : []
                return lines.contains { $0.image != nil } || lines.count { $0.state == .on && !apart.contains($0.title) } > 1
            }
            let unseen = status.options.compactMap(\.get).filter { !texts.contains($0) }
            return silent.map { "\($0.name) is grey without a reason" } + unseen.map { "the button \($0) is not on the page" } + twice.map { "a second tick in the menu \($0.map(\.title))" }
        }
        func script(_ text: String) throws { try text.write(to: game.deletingLastPathComponent().appending(path: "drehbuch"), atomically: true, encoding: .utf8) }

        if words.last == "native" {         // a run of its own (test_fenster.py, ErstNative)
            await starter.load()
            starter.choose(game: game)
            await wait("the game is chosen") { starter.status?.start.ok == true }
            try await native(starter, act: script, check: check) { await wait($0, until: $1) }
            return print("everything works")
        }
        if words.last == "renewal" {        // another one (Neustart)
            try await renewal(starter.core!, check: check) { await wait($0, until: $1) }
            return print("everything works")
        }
        if words.last == "memory" {         // this one too (Gepaeck)
            await starter.load()
            starter.choose(game: game)
            await wait("the game is chosen") { starter.status?.start.ok == true }
            try await memory(starter, act: script, check: check) { await wait($0, until: $1) }
            return print("everything works")
        }
        if words.last == "shapes" {         // and one more (Bildwahl)
            try await shapes(starter.core!, game, check: check) { await wait($0, until: $1) }
            return print("everything works")
        }
        if words.last == "pads" {           // and one that only draws (Zeichnungen)
            pads(check: check)
            return print("everything works")
        }
        if words.last == "controls" {       // the page Controls (Steuerung)
            try await controls(starter.core!, check: check) { await wait($0, until: $1) }
            return print("everything works")
        }
        if words.last == "keys" {           // and one for the sheet with the keys (Tastenwahl)
            try await keys(starter.core!, check: check) { await wait($0, until: $1) }
            return print("everything works")
        }
        let others = try String(contentsOf: URL(filePath: words[8]), encoding: .utf8).split(separator: "\n").map { try JSONDecoder().decode(Status.self, from: Data($0.utf8)) }
        if words.last == "sizes" {          // and the last one: every page in every window (Groessen)
            await starter.load()
            starter.choose(game: game)
            await wait("the game is chosen") { starter.status?.start.ok == true }
            try await everySize(starter.core!, others: others, check: check)
            return print("everything works")
        }

        // The moon and the sun: a click turns the app over and is kept. The next one goes back to what macOS has, and from then on the app follows macOS again
        let asMac = Daylight.isNight
        func looks(_ night: Bool, kept: String?) -> Bool { Daylight.isNight == night && settings.withLock { $0["look"] } == kept && (NSApplication.shared.appearance == nil) == (kept == nil) }
        check("without a click the app is as macOS is", looks(asMac, kept: nil))
        func click() {              // a sign without words is a line without a title, and the only one
            let sign = Lines(DaylightButton(outside: starter.installer.outside), starter)
            check("the moon and the sun are one button", sign.all.count == 1)
            sign.press(sign.all[0].title)
        }
        for _ in 0..<2 {
            click()
            await wait("a click turns it over") { looks(!asMac, kept: asMac ? "light" : "dark") }
            click()
            await wait("the next one turns it back, and nothing is kept") { looks(asMac, kept: nil) }
        }
        for (look, night) in [("light", false), ("dark", true), (nil, asMac), ("purple", asMac)] {
            Daylight.show(look)
            check("what was kept counts from the start: \(look ?? "-")", Daylight.isNight == night)
        }
        Daylight.show(nil)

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
        func shaders(ok: Bool = true, done: Bool, small: Bool = false, faster: Bool? = nil, unread: Bool? = nil) throws -> Shaders {
            let more = [("faster", faster), ("unread", unread)].compactMap { name, on in on.map { ", \"\(name)\": \($0)" } }.joined()
            return try JSONDecoder().decode(Shaders.self, from: Data("{\"ok\": \(ok), \"done\": \(done), \"small\": \(small)\(more), \"running\": false, \"ready\": 9, \"total\": 9, \"text\": \"t\"}".utf8))
        }
        let ready = try shaders(done: true, unread: false), new = try shaders(done: true, unread: true), part = try shaders(done: false, small: true, unread: true), old = try shaders(done: true)
        check("a new version says that one click may add shaders", [ready.hint, new.hint, part.hint, old.hint] == ["", "t", "t", ""] && [ready, new, part, old].allSatisfy(\.usable))
        let faster = try shaders(done: false, faster: true, unread: true), missing = try shaders(done: false)
        check("shaders that could be faster are good enough to play", faster.usable && faster.hint == "t" && !missing.usable)

        // Settings
        await starter.load()
        check("a new user sees the steps that are left", starter.page == .game && StepsCard.needed(starter.status!, nil))
        check("the strip says why there is no start, but not twice beside the steps", PageName.allCases.map(starter.topic) == [nil, .locked, .locked, .locked, .locked, .locked]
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
        check("the last message comes last", strip(fine) == Array(repeating: .last, count: 6))
        check("before that what keeps the game from starting", strip(lacking) == Array(repeating: .locked, count: 6))
        check("before that what is at work", strip(lacking, .setup) == Array(repeating: .working, count: 6) && strip(lacking, .shaders) == [.working, .working, .working, nil, .working, .working]
            && strip(lacking, .updating) == [.working, .working, .working, .working, .working, nil])
        check("while the game runs its messages", strip(fine, .playing(since: .now)) == Array(repeating: .last, count: 6))
        check("first of all a hang", strip(lacking.but(blocked: "Restart"), .setup) == Array(repeating: .blocked, count: 6))
        let unknown = try shaders(ok: false, done: false)
        func dots(_ status: Status, _ work: Starter.Work = .none, shaders: Shaders? = nil, found: Bool = false) -> [PageName] {
            let one = Starter(status: status, shaders: shaders ?? missing, work: work, update: found ? Message(state: "new") : nil)
            return PageName.allCases.filter { !one.news(on: $0).isEmpty }
        }
        check("a dot is where there is something to do", dots(lacking) == [.shaders, .mac] && dots(fine, found: true) == [.shaders, .mac])
        check("and gone while it is being done", dots(fine, .shaders).isEmpty && dots(lacking, .setup) == [.shaders] && dots(fine, .updating, found: true) == [.shaders])
        check("a click that may add shaders has one, wherever the window is open", [ready, new, part, old, faster].map { dots(fine, shaders: $0) } == [[], [.shaders], [.shaders], [], [.shaders]])
        check("a dot says what a click does", [missing, faster].map { Starter(status: fine, shaders: $0).news(on: .shaders) } == ["Make native is needed", "Make native can make some shaders faster"])
        check("the first steps do not come back for them", [missing, part, faster].map { StepsCard.needed(fine, $0) } == [true, false, false])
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
        let finer = "Far houses are finer at 100 %, for about 4 % graphics time.", card = { Lines(PicturePage(), starter).texts.contains(finer) }
        check("nothing about the full draw distance yet", !card())
        starter.set("draw_distance", to: .number(1))
        check("the card says at once what the full draw distance brings and costs", card())
        await wait("and it is kept") { starter.status?.choice["draw_distance"] == .number(1) && card() }
        starter.use(profile: "standard")
        await wait("a profile brings its settings back") { starter.status?.profile == "standard" && starter.status?.choice["traffic"] == .number(0.5) }
        // Every size and every frame rate. A new output brings its own inner size, and only what is larger than the output is grey, with the reason
        func reason(_ option: String, _ value: String) -> String { starter.status?.option(option)?.values.first { $0.id == value }?.blocked ?? "?" }
        let lesser = ["960x544", "992x560", "1120x624"]
        for (output, first, others) in [("4k", "1472x828", lesser + ["1280x720", "1664x936", "1920x1080", "2560x1440", "game"]), ("1440p", "1472x828", lesser + ["1280x720", "1664x936", "1920x1080", "2560x1440", "game"]),
                                        ("1080p", "1280x720", lesser + ["1472x828", "1664x936", "1920x1080"])] {
            starter.set("output", to: .name(output))
            await wait("\(output) begins with \(first)") { starter.status?.choice["output"] == .name(output) && starter.status?.choice["inner"] == .name(first) }
            for inner in others {
                starter.set("inner", to: .name(inner))
                await wait("\(inner) goes with it") { starter.status?.choice["inner"] == .name(inner) }
            }
            check("only what is larger than the output is grey", reason("inner", "2560x1440").isEmpty == (output != "1080p") && (lesser + ["1280x720"]).allSatisfy { reason("inner", $0).isEmpty })
            check("one of them is native", starter.status?.option("inner")?.values.filter { $0.name.hasSuffix(", native") }.map(\.id) == ["1080p": ["1920x1080"], "1440p": ["2560x1440"], "4k": []][output])
            check("FSR 4 is off where its runtime has no parts for it", (starter.status?.choice["fsr4"] == .name("on")) == (output == "1080p") && reason("fsr4", "on").contains("only has the parts for 1080p") == (output != "1080p"))
        }
        for rate in ["40", "60", "max"] {
            starter.set("frame_rate", to: .name(rate))
            await wait("a frame rate of \(rate)") { starter.status?.choice["frame_rate"] == .name(rate) }
            check("generated frames go with it", reason("frame_generation", "on").isEmpty)
        }
        let sizes = starter.status!, page = NSHostingController(rootView: ChoiceCard(option: sizes.option("frame_rate")!, fixed: "").environment(starter))
        let room = NSHostingController(rootView: OptionControl(option: sizes.option("frame_rate")!).fixedSize().environment(starter)).sizeThatFits(in: CGSize(width: 1000, height: 100)).width
        check("its card has room for all of them \(room)", room > 200 && room < 340 && page.sizeThatFits(in: CGSize(width: 390, height: CGFloat.infinity)).height > 100)
        starter.use(profile: "standard")
        await wait("Standard is 1080p, 1280 × 720 and 30 again") { starter.status?.profile == "standard" && starter.status?.choice["frame_rate"] == .name("30") && starter.status?.choice["inner"] == .name("1280x720") }
        // Series S has the same sizes to choose from as Series X
        func free(_ option: String) -> [String] { starter.status?.option(option)?.values.filter(\.blocked.isEmpty).map(\.id) ?? [] }
        starter.set("console", to: .name("s"))
        await wait("with Series S there are the same sizes") { starter.status?.choice["console"] == .name("s") && free("output").count == 3 && free("inner").count == 7 }
        let trouble = faults(starter.status!, Lines.pages(starter))
        check("and nothing is wrong with the page \(trouble)", trouble.isEmpty)
        starter.set("console", to: .name("x"))
        await wait("back to Series X, and all is as it was") { starter.status?.choice["console"] == .name("x") && starter.status?.profile == "standard" }
        // The same on other Macs: with less memory, with an older chip, without the title notes
        check("a button for Redstone alone is on the page", faults(starter.status!.withoutRedstone, Lines.pages(Starter(status: starter.status!.withoutRedstone, shaders: nil))).isEmpty)
        let bad = others.compactMap { other in faults(other, Lines.pages(Starter(status: other, shaders: nil))).first.map { "\(other.mac.line): \($0)" } }
        check("whatever is grey says why, on other Macs too \(others.count) \(bad.first ?? "")", others.count > 20 && bad.isEmpty)
        // HDR and frame generation belong to no profile, and they go together
        starter.set("hdr", to: .name("off"))
        await wait("HDR is off, and it is still Standard") { starter.status?.choice["hdr"] == .name("off") && starter.status?.profile == "standard" }
        starter.set("hdr", to: .name("on"))
        await wait("HDR is on, and it is still Standard") { starter.status?.choice["hdr"] == .name("on") && starter.status?.profile == "standard" }
        let limited = "Limit"         // of the generated pictures: in their card it needs no longer name
        check("without generated frames there is no limit for them", !Lines(PicturePage(), starter).texts.contains(limited))
        starter.set("frame_generation", to: .name("on"))
        await wait("generated frames leave HDR on, and it is still Standard") {
            starter.status?.choice["frame_generation"] == .name("on") && starter.status?.choice["hdr"] == .name("on") && starter.status?.profile == "standard"
        }
        // Their limit has a line in the same card. More than twice the frame rate it cannot be
        check("their limit is there \(free("frame_rate_shown"))", Lines(PicturePage(), starter).texts.contains(limited) && free("frame_rate_shown") == ["max", "30", "40", "50", "60"])
        check("what is grey says why", reason("frame_rate_shown", "80") == "A frame rate of 30 gives 60 at most.")
        starter.set("frame_rate_shown", to: .name("40"))
        await wait("a limit of 40, and it is still Standard") { starter.status?.choice["frame_rate_shown"] == .name("40") && starter.status?.profile == "standard" }
        check("it says how many of them are real", Lines(PicturePage(), starter).texts.contains { $0.hasPrefix("20 of them are real") })
        starter.set("frame_rate_shown", to: .name("max"))
        await wait("no extra limit again") { starter.status?.choice["frame_rate_shown"] == .name("max") }
        for profile in ["compact", "standard"] {
            starter.use(profile: profile)
            await wait("the profile \(profile) leaves them on") { starter.status?.profile == profile && starter.status?.choice["frame_generation"] == .name("on") }
        }
        starter.set("frame_generation", to: .name("off"))
        await wait("without them HDR stays as well") { starter.status?.choice["frame_generation"] == .name("off") && reason("hdr", "on").isEmpty }
        // The files for AMD Redstone are not part of the project. Its line in the menu says so itself and names the way, and the text of the card stays what it is
        let lines = Lines(PicturePage(), starter).texts, needs = "Needs a file from AMD, which may not be part of this project. Setup gets it: \"Get AMD Redstone\"."
        check("the menu says what AMD Redstone needs", lines.contains("AMD Redstone: \(needs)") && lines.contains { $0.hasPrefix("Adds a picture between") } && !lines.contains(needs))
        check("nobody recommends it there", !lines.contains { $0.contains("Recommended") })
        starter.set("log", to: .name("on"))
        await wait("the log is on") { starter.status?.choice["log"] == .name("on") }
        // A question mark beside an option says more about it: what the button guide is, and which way for a controller is the best
        func told(_ ids: String...) -> [String] { Lines(ExplainedPanel(options: starter.status!.options.filter { ids.contains($0.id) }), starter).texts }
        let more = told("input_guide", "first_person"), ways = told("controller"), names = Lines.controls(starter).texts
        check("what the two switches do \(more)", ["Button guide in the game", "First person"].allSatisfy(more.contains) && more.contains { $0.hasPrefix("A small strip in the game") }
            && more.contains { $0.contains("first-person view") })
        check("every switch on the page Controls has its name beside it", ["Controller", "Mouse beside the controller", "Button guide in the game", "Button symbols"].allSatisfy(names.contains) && Lines(GamePage(), starter).texts.contains("First person"))
        // Anti-lag is on by itself. Its switch is a line in the card of the generated pictures, whether there are any or not
        check("anti-lag starts on, and says to leave it so", starter.status?.choice["anti_lag"] == .name("on") && starter.status?.option("frame_generation") != nil
            && Lines(PicturePage(), starter).texts.contains("Anti-lag") && told("anti_lag").contains { $0.contains("Leave it on.") })
        // What the game does to the finished picture is behind a button beside "World": three switches and a slider. All of them begin as the game has them
        let effects = ["Heat haze", "Distance blur", "Depth of field", "Vignette"], shown = Lines(EffectsPanel(options: starter.effects), starter).texts
        func soft() -> [Bool] { starter.effects.map { starter.value($0) == .name("on") } }
        check("the button is on the page, and what it opens has a line for each \(shown)", Lines(PicturePage(), starter).texts.contains("Effects") && effects.allSatisfy(shown.contains))
        check("the picture is as the game draws it", soft() == [true, true, true, false] && starter.status?.choice["vignette"] == .number(100))
        starter.set("vignette", to: .number(40))
        await wait("the corners are less dark, and it is still Standard") { starter.status?.choice["vignette"] == .number(40) && starter.status?.profile == "standard" }
        starter.set("vignette", to: .number(100))
        await wait("and as before") { starter.status?.choice["vignette"] == .number(100) }
        starter.set("distance_blur", to: .name("off"))
        await wait("one of them is off, and it is still Standard") { starter.status?.choice["distance_blur"] == .name("off") && starter.status?.profile == "standard" && soft() == [true, false, true, false] }
        starter.set("distance_blur", to: .name("on"))
        await wait("and on again") { starter.status?.choice["distance_blur"] == .name("on") && soft() == [true, true, true, false] }
        let hazy = told("heat_haze", "distance_blur", "depth_of_field", "vignette")
        check("the question mark says what each of them is \(hazy)", effects.allSatisfy(hazy.contains) && hazy.count { $0.contains("Off ") } == 3 && hazy.contains { $0.contains("0 % leaves it out") })
        check("which way for a controller is the best \(ways)", ways.contains("Controller (backup)") && ways.contains { $0.hasPrefix("Only if yours does not work") })
        check("the button guide starts off", starter.status?.choice["input_guide"] == .name("off"))
        starter.set("input_guide", to: .name("on"))
        await wait("the button guide stays outside the graphics profile") {
            starter.status?.choice["input_guide"] == .name("on") && starter.status?.profile == "standard"
        }
        starter.set("input_guide", to: .name("off"))
        await wait("the button guide is off again") { starter.status?.choice["input_guide"] == .name("off") }
        check("the mouse beside a controller has a line of its own", names.contains("Mouse beside the controller") && !Lines(GamePage(), starter).texts.contains("Mouse beside the controller"))
        starter.set("mouse", to: .name("off"))
        await wait("a controller can have the game to itself, and it is still Standard") { starter.status?.choice["mouse"] == .name("off") && starter.status?.profile == "standard" }

        // The keys show themselves once: when the keyboard is chosen here. Not before the menu is gone, and without waiting for the core
        func turn(_ mode: RunLoop.Mode) { RunLoop.main.run(mode: mode, before: .now + 0.05) }
        check("no other setting and no profile shows the keys", !starter.showingKeys && starter.status?.keys?.shown == false)
        starter.set("controller", to: .name("keyboard"))
        turn(.eventTracking)
        check("nor does the keyboard while the menu is open", !starter.showingKeys)
        await wait("then they are there at once") { starter.showingKeys && starter.status?.keys?.shown == false }
        starter.showingKeys = false
        await wait("the core remembers it") { starter.status?.keys?.shown == true }
        check("with the keyboard the switch of the mouse says nothing", starter.status?.option("mouse")?.applies == false)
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
        check("a clean end only shows the log, and it is on from the start", starter.notice == nil && starter.openLog?.level == "medium" && starter.trouble == nil)
        let noted = await starter.note("It ran fine.", on: starter.openLog!)
        check("a note goes into the log", noted?.note == "It ran fine." && noted?.summary.contains("It ran fine.") == true)
        // Where it was: a click on the sheet, and one on Done. It is taken out of the note when the sheet opens again, and a second click takes it back
        for (word, before, after) in [("Cutscene", "It ran fine.", "Cutscene: It ran fine."), ("Driving", "Cutscene: It ran fine.", "Driving: It ran fine."), ("Driving", "Driving: It ran fine.", "It ran fine."),
                                      ("Menu", "", "Menu"), ("On foot", "Menus were fine", "On foot: Menus were fine")] {
            let log = await starter.note(before, on: starter.openLog ?? noted!)!, sheet = Lines(LogSheet(log: log), starter)
            starter.openLog = log
            sheet.press(word)
            sheet.press("Done")
            await wait("“\(word)” is chosen, and the sheet closes") { starter.openLog == nil }
            await starter.load()
            check("the log says “\(after)”", starter.status?.logs.list.first?.note == after)
        }
        starter.openLog = await starter.note("It ran fine.", on: noted!)
        check("a short session says why it makes no benchmark", noted?.benchmark.reason.hasPrefix("Too short") == true && noted?.benchmark.scenes.count == 6)
        let report = await starter.report("world", "- fine", on: starter.openLog!)
        check("and it was not the built-in one", noted?.benchmark.builtin == "" && noted?.benchmark.result == "")
        check("and makes none", report == nil && starter.notice?.title == "The benchmark was not made" && starter.notice?.text.hasPrefix("Too short") == true)
        starter.notice = nil
        let shared = await starter.send("- It ran fine, really.", on: starter.openLog!), issue = opened.last
        check("a message about the log is filled in, and what was written stands in both", issue?.host() == "github.com" && issue?.path() == "/TheHandsomeShr3k/HybridMac/issues/new" && opened.count == 1
            && issue?.query()?.contains("It%20ran%20fine%2C%20really.") == true && issue?.query()?.contains("title=Log%20") == true && shared?.note == "- It ran fine, really." && shared?.hours == 72)
        check("the file for it is copied, and the message says how it gets there", handed == [shared?.url] && issue?.query()?.contains("the%20log%20is%20copied%20already") == true)
        (opened, handed) = ([], [])
        // Return and Esc only close the sheet. Whatever is unfolded, it is never higher than the window under it. It is never shown for this
        for (name, key, code) in [("Return", "\r", 36), ("Esc", "\u{1b}", 53)] as [(String, String, UInt16)] {
            let log = shared!, view = NSHostingView(rootView: LogSheet(log: log).environment(starter)), window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 560, height: 700), styleMask: .borderless, backing: .buffered, defer: false)
            window.contentView = view
            view.layoutSubtreeIfNeeded()
            let press = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, characters: key,
                                         charactersIgnoringModifiers: key, isARepeat: false, keyCode: code)!
            starter.openLog = log
            check("\(name) is for the sheet of a log", window.performKeyEquivalent(with: press))
            await wait("\(name) closes it, and nothing was shared") { starter.openLog == nil && starter.notice == nil }
            let high = [420.0, 572, 832].filter { NSHostingView(rootView: LogSheet(log: log, room: $0, inside: true, sharing: true).environment(starter)).fittingSize.height > $0 }
            check("it is never higher than the window \(high)", high.isEmpty)
        }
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
        check("a message to HybridMac and the form of MetalWatch are filled in", sent?.link.path() == "/metalwatch-vi/metalwatch-vi.github.io/issues/new" && sent?.issue.host() == "github.com" && sent?.issue.path() == "/TheHandsomeShr3k/HybridMac/issues/new" && sent?.text.contains("native_fps=28.57") == true)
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

        // After a crash the core has a ticket for it, and the log stays closed. For whoever wants no more of them the log opens, and what went wrong stands on top of it.
        // Without a log it is said on its own
        try script("absturz")
        starter.play()
        await wait("the game begins once more") { starter.busy }
        await wait("a crash is over") { !starter.busy && starter.due != nil }
        check("there is a ticket for it, and it names what happened \(starter.due!.id) \(starter.due!.ride?.what ?? "-")", starter.openLog == nil && starter.notice == nil && starter.due?.log == starter.played
            && starter.due?.id == "crash-" + starter.status!.logs.list[0].name && starter.due?.ride?.what == "Game closed by itself" && starter.trouble?.title == "The game did not end normally")
        starter.showPopup()
        starter.answer(starter.popup!, with: starter.popup!.buttons.last!)
        await wait("no more tickets, and nothing was opened or copied") { !starter.replying && starter.due?.ride == nil && starter.trouble == nil && opened.isEmpty && handed.isEmpty }
        starter.play()
        await wait("another crash is over") { !starter.busy && starter.openLog != nil }
        check("it stands on top of the log and nowhere else", starter.notice == nil && starter.openLog != nil && starter.trouble?.title == "The game did not end normally" && starter.trouble?.text.contains("(code ") == true)
        starter.openLog = nil
        check("and is gone with it", starter.trouble == nil)
        try await whatWentWrong(starter.core!, in: yard, check: check, wait: { await wait($0, until: $1) })
        starter.set("log", to: .name("off"))
        await wait("the log is off") { starter.status?.choice["log"] == .name("off") }
        starter.play()
        await wait("a crash is said") { !starter.busy && starter.notice != nil }
        check("its log can still be saved", starter.notice?.unsaved != nil && !starter.news(on: .performance).isEmpty)
        starter.saveLog(of: starter.notice!.unsaved!)
        await wait("and is saved") { starter.openLog != nil }
        await wait("six logs are listed") { starter.status?.logs.list.count == 6 }
        check("the dot stays for the session the Mac went off in", !starter.news(on: .performance).isEmpty)
        starter.openLog = nil
        starter.saveLog(of: starter.status!.logs.unsaved)
        await wait("its log is saved too") { starter.openLog != nil && starter.status?.logs.list.count == 7 }
        check("and the dot is gone", starter.news(on: .performance).isEmpty)
        // By now every menu of the window has something in it. The one for the scene is in the sheet of a log
        let pages = Lines.pages(starter) + [Lines(BenchmarkPart(log: noted!.long), starter)], wrongs = faults(starter.status!, pages)
        let ticked = Set(pages.flatMap(\.menus).joined().filter { $0.state == .on }.map(\.title))
        check("the menus tick what is chosen \(ticked.sorted())", ticked == Set(["Standard", "Keyboard and mouse", "Default", "Full screen, Game Mode", "1280 × 720", "Off", "Automatic", "Automatic, 16×", "Choose where you played"]))
        check("only once, and nothing else is wrong \(wrongs)", wrongs.isEmpty && Set(pages.flatMap(\.texts)).isSuperset(of: ["Go back…", "To your original save", "Delete logs…", "Submit to MetalWatch", "Send to HybridMac…", "Copy text"]))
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
        for (pick, version) in [(nil, "2026-12-28-2"), ("28 Dec 2026 · version 3", "2026-12-28-3")] {
            starter.chooseVersion()
            check("while the core looks for the versions there are, the card waits", starter.checking && starter.goingBack == nil)
            await wait("they come with their days") { !starter.checking && starter.goingBack?.versions.map(\.title) == ["28 Dec 2026 · version 3", "28 Dec 2026 · version 2"] }
            let sheet = Lines(BackSheet(choice: starter.goingBack!), starter)
            check("the sheet says which one is in use \(sheet.texts)", sheet.texts.contains("You have 28 Dec 2026 · version 4. Which one do you want back?"))
            if let pick {
                sheet.press(pick)
                try await Task.sleep(for: .milliseconds(100))           // the button learns of it with the next turn of the window
            }
            sheet.press("Go back")
            await wait("\(pick == nil ? "without a choice it is the one the core suggests" : "or the one that was clicked"), and a longer step shows how far it is") {
                starter.goingBack == nil && starter.work == .updating && starter.progress?.text == "Back to \(version)" && starter.progress?.fertig == 1
            }
            check("on every page but its own", starter.share == 0.5 && PageName.allCases.map(starter.topic) == [.working, .working, .working, .working, .working, nil])
            starter.stop()
            await wait("Stop ends it") { !starter.busy }
        }
        check("without an earlier one the sheet says so", Lines(BackSheet(choice: Versions(now: "", chosen: "", missing: "Why.", versions: [])), starter).texts.contains("There is no earlier version to go back to."))
        try await popups(starter, act: script, check: check) { await wait($0, until: $1) }

        // FSR 4: nothing to offer while its runtime is there; a click takes the one of WinMac, the other one asks for a folder first
        check("no button without a reason", starter.status?.options.allSatisfy { $0.buttons.isEmpty && ($0.get == nil || $0.id == "frame_generation") } == true)
        starter.addFSR4(asking: false)
        await wait("FSR 4 is taken over and built in") { !starter.busy && starter.notice?.title == "FSR 4" && starter.notice?.text == "FSR 4: --json" }
        // The same from their makers: nothing is loaded before a yes
        starter.getAMD()
        await wait("AMD's files need a yes, with a question that has its own title and answers") { starter.question?.title == "Get FSR 4 and AMD Redstone?" && starter.question?.no == "Not now" }
        starter.answer(true)
        await wait("FSR 4 and Redstone are there") { !starter.busy && starter.notice?.title == "FSR 4 and Redstone" && starter.notice?.text == "FSR 4 and AMD Redstone are ready." }
        starter.notice = nil
        // Beside Setup a button gets what is missing too, or both anew
        for again in [false, true] {
            let title = again ? "Reinstall FSR 4 and Redstone" : "Get AMD Redstone"
            let page = Lines(MacPage(), Starter(status: starter.status!.but(setup: .init(done: true, possible: true, own: "", amd: .init(title: title, again: again))), shaders: nil)).texts
            check("the button beside Setup says what it does: \(title)", page.contains(title) && page.contains("Run Setup"))
        }
        starter.getAMD(again: true)
        await wait("both anew need a yes too") { starter.question?.title == "Reinstall FSR 4 and AMD Redstone?" }
        starter.answer(false)
        await wait("and a no leaves them as they are") { !starter.busy && starter.notice?.text == "Nothing was downloaded." }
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
        starter.set("log", to: .name("on"))
        await wait("the log is on again") { starter.status?.choice["log"] == .name("on") }
        try script("bremse")
        starter.play()
        await wait("a hang is said on top of its log") { !starter.busy && starter.openLog != nil && starter.trouble?.title == "Please restart your Mac" }
        check("with the words about the restart, and nowhere else", starter.trouble?.text.contains("Please restart your Mac before you play again") == true && starter.notice == nil)
        starter.openLog = nil
        check("the start stays locked", starter.status?.blocked.isEmpty == false && starter.obstacle == "Restart your Mac first." && PageName.allCases.allSatisfy { starter.topic(on: $0) == .blocked })
        starter.deleteLogs()
        await wait("the logs are deleted") { starter.status?.logs.list.isEmpty == true }
        print("everything works")
    }
}

extension Click {
    /// Whatever comes from the core and in which order: one log or one message, and never without the restart. Here a stand-in for the core says these lines. "wait" is a second
    @MainActor static func whatWentWrong(_ real: Core, in yard: URL, check: (String, Bool) -> Void, wait: @MainActor (String, @MainActor () -> Bool) async -> Void) async throws {
        let place = yard.appending(path: "stand-in/tools/starter")
        func write(_ text: String, _ name: String) throws { try text.write(to: place.appending(path: name), atomically: true, encoding: .utf8) }
        try FileManager.default.createDirectory(at: place, withIntermediateDirectories: true)
        try write("""
            import sys, time
            for z in open(__file__.rsplit('/', 1)[0] + ('/lines' if 'start' in sys.argv else '/state')):
                time.sleep(1) if z == 'wait\\n' else print(z, end='', flush=True)
            """, "starter.py")
        var state = ""
        for await message in try real.run(.starter, ["state", "--json"]).1 where message.text?.hasPrefix("{") == true { state = message.text! }
        try write(state, "state")
        let logs = (try JSONSerialization.jsonObject(with: Data(state.utf8)) as! [String: Any])["logs"] as! [String: Any]
        let log = String(decoding: try JSONSerialization.data(withJSONObject: (logs["list"] as! [Any])[0]), as: UTF8.self)
        let starter = Starter(core: Core(repo: yard.appending(path: "stand-in"))), restart = "Please restart your Mac"
        await starter.load()
        func session(_ said: [String]) throws {
            (starter.openLog, starter.notice) = (nil, nil)
            try write((["{\"art\": \"running\"}"] + said).map { $0 + "\n" }.joined(), "lines")
            starter.play()
        }
        let stuck = "{\"art\": \"hang\", \"text\": \"Now\", \"now\": true}", hang = "{\"art\": \"hang\", \"text\": \"Later\"}", ready = "{\"art\": \"log\", \"log\": \(log)}"
        try session([stuck, "wait", "wait", hang, "wait", ready])
        await wait("a game that cannot be closed is said at once") { starter.busy && starter.notice?.title == restart && starter.notice?.text == "Now" }
        await wait("then its log is there") { !starter.busy && starter.openLog != nil }
        check("and it is said on top of the log alone, in the newest words", starter.notice == nil && starter.trouble?.title == restart && starter.trouble?.text == "Later")
        for (what, more) in [("the core stops without a word", []), ("no log could be packed", ["{\"art\": \"note\", \"text\": \"The session log could not be saved\"}"]),
                             ("something else fails after it", ["{\"art\": \"error\", \"text\": \"x\"}"]), ("the log is off", ["{\"art\": \"log\", \"offer\": \"/x\"}"])] {
            try session([hang] + more)
            await wait("the session is over: \(what)") { !starter.busy && starter.notice != nil }
            check("the restart is said, and once", starter.notice?.title == restart && starter.openLog == nil && starter.trouble == nil && (starter.notice?.unsaved != nil) == (what == "the log is off"))
        }
        try session(["{\"art\": \"end\", \"code\": 0, \"text\": \"The game has ended.\"}", "{\"art\": \"dropout\", \"text\": \"It dropped out\"}", ready])
        await wait("a dropout is on top of its log") { !starter.busy && starter.openLog != nil }
        check("and nowhere else", starter.notice == nil && starter.trouble?.title == "The graphics chip dropped out")

        // The stand-in can do nothing else. What does not work is said on the sheet itself, and nobody is caught in it: the second "Done" closes it. It is never shown for this
        let open = starter.openLog!, view = NSHostingView(rootView: LogSheet(log: open).environment(starter)), window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 560, height: 700), styleMask: .borderless, backing: .buffered, defer: false)
        window.contentView = view
        view.layoutSubtreeIfNeeded()
        func fields(_ view: NSView) -> [NSTextField] { (view as? NSTextField).map { [$0] } ?? view.subviews.flatMap(fields) }
        func done() { _ = window.performKeyEquivalent(with: NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53)!) }
        window.makeFirstResponder(fields(view).first)
        (window.firstResponder as? NSTextView)?.insertText("It got slow", replacementRange: NSRange(location: NSNotFound, length: 0))
        await wait("words that cannot be saved are said to be lost") { starter.notice?.title == "The note was not saved" }
        check("on the sheet itself", Lines(LogSheet(log: open), starter).texts.contains("The note was not saved") && starter.openLog != nil)
        starter.notice = nil
        try? await Task.sleep(for: .milliseconds(100))
        done()
        await wait("the first Done tries once more and says it again") { starter.notice?.title == "The note was not saved" }
        try? await Task.sleep(for: .milliseconds(100))
        check("and the sheet stays", starter.openLog != nil)
        done()
        await wait("the second one closes it") { starter.openLog == nil }
    }

    /// The window of the app, but it is never shown
    @MainActor private static func window(_ starter: Starter, _ size: CGSize) -> NSWindow {
        let window = NSWindow(contentRect: CGRect(origin: .zero, size: size), styleMask: [.titled, .resizable, .fullSizeContentView], backing: .buffered, defer: true), view = NSHostingView(rootView: MainWindow().look().environment(starter))
        view.sizingOptions = []
        window.setFrame(CGRect(origin: .zero, size: size), display: false)       // first, or for a moment the view is as high as with a title bar
        window.contentView = view
        view.layoutSubtreeIfNeeded()
        return window
    }
    @MainActor private static func scrolls(_ view: NSView) -> [NSScrollView] { (view as? NSScrollView).map { [$0] } ?? view.subviews.flatMap(scrolls) }
    /// What does not fit there. Each window has to be gone before the next: SwiftUI has no room for a thousand of them
    @MainActor static func tooHigh(_ name: String, _ starter: Starter, _ size: CGSize, _ page: Fit.Page = .tabs) -> [String] {
        Look.fit = Fit(window: size, page: page)
        let more = autoreleasepool { scrolls(window(starter, size).contentView!).map { $0.documentView!.frame.height - $0.contentView.bounds.height } }
        return more.count == (page == .result ? 2 : 1) && more.last! < 0.5 && Look.fit == Fit(window: size, page: page) ? [] : ["\(name) \(Int(size.width))×\(Int(size.height)) at \(Look.fit.percent) %: \(more)"]
    }

    static let sizes = [Fit.least] + [(960, 640), (960, 800), (1100, 760), (1240, 860), (1280, 800), (1512, 860), (1512, 982), (1728, 1080), (2560, 1400)].map { CGSize(width: $0, height: $1) }
    static let long = Message(text: "The log of the last session is saved.\nmacOS checks for malware at 14:20 at the latest, even in the middle of a game.")

    /// Every page is there completely in every window that can be set, in all the states that are usual, with a message of two lines above it: nobody has to scroll.
    /// The page Controls is tried with every controller in a run of its own (ClickControls.swift). A larger window never has smaller type, and one that was dragged looks like one that was that large from the start.
    @MainActor static func everySize(_ core: Core, others: [Status], check: (String, Bool) -> Void) async throws {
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
        // The versions to go back to, with the most the core can say about them
        let bad = "28 Dec 2026 · version 12 is not offered any more. It can stop the graphics chip of an M1 or M2, and then only a restart helps."
        let wordy = Versions(now: "28 Dec 2026 · version 12", chosen: "0", missing: Array(repeating: bad, count: 4).joined(separator: " "), versions: (0..<5).map {
            .init(id: "\($0)", title: "28 Dec 2026 · version 1\($0)", text: String(repeating: "Some word ", count: 14), cost: "Built first, about 12 min + Make native",
                  note: "This Mac builds it first. Until then the version you have stays in use. Your settings and saves stay. Click \"Make native\" afterwards: the shaders have to be prepared again, about 125 minutes on this Mac.")
        })
        let left = zip(screens, first).map { screen, window in
            Look.fit = Fit(window: window)
            let sheet = NSHostingController(rootView: BackSheet(choice: wordy, screen: screen.height).environment(Starter(core: nil)))
            return screen.height - Look.titleBar - sheet.sizeThatFits(in: CGSize(width: Look.Sheet.width, height: CGFloat.infinity)).height
        }
        check("the sheet with them fits on every screen \(left)", left.allSatisfy { (0..<40).contains($0) })

        // The states: what the core says about other choices, about a Mac without the parts of FSR 4, like most after the first setup, and about one without the title notes too
        var parts = try JSONSerialization.jsonObject(with: Data(contentsOf: URL(filePath: core.paths!))) as! [String: Any]
        func less(_ part: String) throws -> Core {
            parts[part] = nil
            let fewer = URL(filePath: core.paths!).deletingLastPathComponent().appending(path: "no \(part).json")
            try JSONSerialization.data(withJSONObject: parts).write(to: fewer)
            return Core(repo: core.repo, paths: fewer.path)
        }
        let bare = try less("fsr4"), empty = try less("titel"), frames = "\"frame_generation\": \"on\""
        var states: [(String, Status)] = []
        for (name, core, choice) in [("Series X", core, ""), ("Series S", core, "\"console\": \"s\""), ("keyboard", core, "\"controller\": \"keyboard\", \"log\": \"on\""),
                                     ("1440p with frame generation", core, "\"output\": \"1440p\", \"inner\": \"1472x828\", " + frames), ("Series S with frame generation", core, "\"console\": \"s\", " + frames),
                                     ("Series X without FSR 4", bare, ""), ("Series S without FSR 4", bare, "\"console\": \"s\""),
                                     ("Series X without title notes", empty, ""), ("Series X without title notes, with frame generation", empty, frames)] {
            states.append((name, try await core.ask(["state", "--json", "--choice", "{\(choice)}"], as: Status.self).but(start: .init(ok: true, reason: ""), blocked: "")))
        }
        // AMD Redstone, on an M5 that has its files. There it is recommended, and the first choice. Below the menu there is nothing more to choose
        let home = URL(filePath: core.paths!).deletingLastPathComponent().appending(path: "with redstone"), files = home.appending(path: "nur-lokal/redstone")
        try FileManager.default.createDirectory(at: files.deletingLastPathComponent(), withIntermediateDirectories: true)
        try FileManager.default.copyItem(at: URL(filePath: CommandLine.arguments[9]), to: files)
        try FileManager.default.copyItem(at: URL(filePath: core.paths!), to: home.appending(path: "pfade.json"))
        let full = Core(repo: core.repo, paths: home.appending(path: "pfade.json").path), fresh = try await full.ask(["state", "--json"], as: Status.self)
        check("a new HybridMac begins with it, as Standard", fresh.choice["frame_generation"] == .name("redstone") && fresh.profile == "standard")
        for (name, title, choice) in [("redstone", "AMD Redstone", ""), ("redstone", "AMD Redstone", "\"console\": \"s\", "), ("on", "Apple MetalFX", "")] {
            let status = try await full.ask(["state", "--json", "--choice", "{\(choice)\"frame_generation\": \"\(name)\"}"], as: Status.self)
            let page = Lines(PicturePage(), Starter(status: status, shaders: nil))
            check("\(title): the menu ticks it, and the card recommends AMD Redstone", page.menus.joined().filter { $0.state == .on }.map(\.title).contains(title)
                && page.texts.contains { $0.contains(" Recommended for your M5 Pro: AMD Redstone.") } && !page.texts.contains { $0.hasPrefix("FG ") }
                && !page.texts.contains { $0.contains("only driven with Series") } && status.option("frame_generation")!.values.allSatisfy(\.blocked.isEmpty))
            let engine = page.menus.joined().filter { $0.title == "Redstone on the Neural Engine (experimental)" }
            check("\(title): the menu has the switch for the Neural Engine only with AMD Redstone, and it is on by itself", engine.map(\.state) == (name == "redstone" ? [.on] : []))
            let menu = page.menus.first { $0.contains { $0.title == title } } ?? [], many = menu.filter { ["2×", "3×", "4×"].contains($0.title) }
            check("\(title): the same menu has 2×, 3× and 4× only with AMD Redstone, and begins with 2×", many.map(\.title) == (name == "redstone" ? ["2×", "3×", "4×"] : []) && many.filter { $0.state == .on }.map(\.title) == (name == "redstone" ? ["2×"] : [])
                && page.texts.contains { $0.contains("The menu also has 3× and 4×.") } == (name == "redstone"))
            states.append(("\(title) with\(choice.isEmpty ? " Series X" : " Series S")", status.but(start: .init(ok: true, reason: ""), blocked: "")))
        }
        // One click on 3×, and the card says so. A 4× has the texture filter as well
        let more = Starter(core: full), end = Date.now + 25
        await more.load()
        more.set("frame_generation", to: .name("redstone"))
        Lines(PicturePage(), more).press("3×")
        while more.status?.choice["frame_multiplier"] != .name("3"), .now < end { try? await Task.sleep(for: .milliseconds(20)) }
        let three = Lines(PicturePage(), more)
        check("3× is one click away, and then the card says what it does", three.texts.contains { $0.hasPrefix("Adds up to two pictures between real ones.") && $0.hasSuffix("3× ran for a few minutes only so far.") }
            && three.menus.contains { $0.filter { $0.state == .on }.map(\.title) == ["AMD Redstone", "3×", "Redstone on the Neural Engine (experimental)"] })
        states.append(("AMD Redstone 3×", more.status!.but(start: .init(ok: true, reason: ""), blocked: "")))
        // On a chip before the M5 the card says more, and no value is grey for it
        let hints = [" Made for the M5. ", " AMD Redstone takes "]
        let slower = others.filter { $0.choice["frame_generation"] == .name("redstone") }
        for status in slower {
            check("\(status.mac.line): the card says that \(status.option("frame_generation")!.shown) takes longer here", Lines(PicturePage(), Starter(status: status, shaders: nil)).texts.contains { text in hints.allSatisfy(text.contains) && !text.contains("Recommended") }
                && status.option("frame_generation")!.values.allSatisfy(\.blocked.isEmpty))
        }
        check("that is an M1 and an M4 Max", slower.count == 2)
        states.append(("Series X with frame generation, without Redstone", states[3].1.withoutRedstone))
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

        func hidden(_ name: String, _ starter: Starter, _ size: CGSize, _ page: Fit.Page = .tabs) -> [String] { tooHigh(name, starter, size, page) }
        func hidden(_ page: PageName, _ status: Status, _ shaders: Shaders, _ size: CGSize) -> [String] {
            let starter = Starter(status: status, shaders: shaders, messages: [long, long])
            starter.page = page
            return hidden("\(page)", starter, size)
        }
        let whole = PageName.allCases
        for (name, status) in states {
            let missing = sizes.flatMap { size in
                whole.flatMap { hidden($0, status, due, size) } + hidden(.game, status, done, size) + hidden(.shaders, status, done, size)
            }
            check("\(name): every page fits into every window \(missing.prefix(4).joined(separator: ", "))", missing.isEmpty)
        }
        // Why the game waits for "Make native", in the longest words there are, and with a button beside them
        let why = "\"Make native\" stopped. Apple's shader converter did not load. It is a part of Apple's toolkit, and every shader needs it. Restart the Mac and click \"Make native\" again. "
            + "If that does not help, the guide says how to get Apple's toolkit once more."
        let waits = try JSONDecoder().decode(Shaders.self, from: JSONSerialization.data(withJSONObject: [
            "ok": true, "done": false, "running": false, "ready": 9, "total": 12, "text": why, "must": true, "why": why, "fix": "setup"] as [String: Any]))
        for ((name, status), pages) in [(states[0], whole), (states[1], [.game]), (states.last!, [.shaders])] {
            let missing = sizes.flatMap { size in pages.flatMap { hidden($0, status, waits, size) } }
            check("\(name), waiting for Make native: \(pages.count) of the pages fit into every window \(missing.prefix(4).joined(separator: ", "))", missing.isEmpty)
        }
        for (name, status) in fuller {
            let missing = sizes.flatMap { hidden(.game, status, due, $0) + hidden(.game, status, done, $0) }
            check("\(name): the page Game fits into every window \(missing.prefix(4).joined(separator: ", "))", missing.isEmpty)
        }
        // A version to go back to, and somebody went back already: that stands on the card with every other line it can have. Beside it is the longest of the buttons that get FSR 4 and Redstone
        let again = Status.Makers(title: "Reinstall FSR 4 and Redstone", again: true), setup = states[0].1.setup
        check("who has both can get them anew", states.contains { $0.1.setup.amd?.title == again.title && $0.1.setup.amd?.again == true } && setup.amd?.again == false)
        let large = states[0].1.but(setup: .init(done: setup.done, possible: setup.possible, own: setup.own, amd: again)), now = large.updates!, was = Status.Built(id: "before", commit: "0123456", built: "2026-12-24 10:00")
        let back = "\"Go back\" makes everything as it was with version 0123456 of 24 Dec 2026. Your settings and saves stay. Click \"Make native\" afterwards: the shaders have to be prepared again."
        let went = "You went back to an older version. HybridMac does not offer you the one you left again. \"Check for updates\" gets you the newest one."
        func older(_ previous: String, _ note: String, _ earlier: Bool?) -> Status {
            large.but(updates: .init(commit: now.commit, date: now.date, base: now.base, version: now.version, previous: previous, versions: previous.isEmpty ? [] : [was], original: now.original, auto: true, note: note, unfinished: "", earlier: earlier))
        }
        let button = "Go back to previous version…"
        let shown = [older(was.id, back, true), older("", went, true), older("", went, nil), older("", "", false)].map { status in
            let texts = Lines(MacPage(), Starter(status: status, shaders: done)).texts
            return [button, back, went].map(texts.contains)
        }
        check("what going back does says the sheet, and that somebody went back the card \(shown)", shown == [[true, false, false], [true, false, true], [false, false, true], [false, false, false]])
        let news = Message(text: "4 new changes.", state: "new", subjects: Array(repeating: "The shaders are ready sooner, and the game no longer stops for a moment", count: 4))
        // Stopped before its end: the card says so whatever a look before has found, and only "Update" is offered, which finishes it
        let halfway = "The update is not finished yet. \"Update\" finishes it, and nothing has to be loaded again."
        let next = Status.Built(id: "next", commit: "89abcde", built: "2026-12-26 10:00")
        func built(_ unfinished: String) -> Status {
            large.but(updates: .init(commit: now.commit, date: now.date, base: now.base, version: now.version, previous: was.id, versions: [next, was], original: now.original, auto: true, note: back, unfinished: unfinished, earlier: true))
        }
        for (name, update) in [("without a look", nil), ("after a look", news)] {
            let texts = Lines(MacPage(), Starter(status: built(halfway), shaders: done, update: update)).texts
            check("an update that is not finished says so, \(name) \(texts)", texts.contains(halfway) && texts.count { $0 == "Update" } == 1 && !texts.contains("Use the new version") && !texts.contains("4 new changes."))
        }
        check("a version that waits for its use is offered as before", Lines(MacPage(), Starter(status: built(""), shaders: done)).texts.contains("Use the new version"))
        for (name, older, update) in [("a way back", older("", went, true), nil), ("a way back and an update", older("", went, true), news), ("an update that is not finished", built(halfway), nil)] {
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
        let longer = (slower + [fresh, more.status!]).map { $0.but(start: .init(ok: true, reason: ""), blocked: "") }.flatMap { status in (sizes + least.values).flatMap { hidden(.picture, status, due, $0) }.map { "\(status.mac.line), \(status.option("frame_generation")!.shown): \($0)" } }
        check("so does the page Picture with the longer text about AMD Redstone \(longer.prefix(6).joined(separator: ", "))", longer.isEmpty)

        // The two pages without tabs, also in wide windows that are not high
        let wide = [(1240, 640), (1400, 700), (1500, 690), (1500, 710), (1700, 620)].map { CGSize(width: $0, height: $1) }, ready = Installer.Step.allCases.filter { ![.setup, .app].contains($0) }
        let rest = ["Build tools", "Wine for the Hybrid", "HybridMac itself", "Ray tracing programs"].map { Installer.Part(id: $0, text: $0, state: .waiting) }
        let installers = [("the question", Installer(page: .question)), ("all is to do", Installer(page: .steps, yours: Installer.Step.own, working: [.files])),
                          ("a step that failed", Installer(page: .steps, done: ready, failed: [.setup: "Wine for the Hybrid did not work. If this Mac was offline, just try again."], parts: rest))]
        for (name, installer) in installers {
            let missing = (sizes + wide).flatMap { hidden(name, Starter(status: nil, shaders: nil, installer: installer), $0, .install) }
            check("installing, \(name): it fits into every window \(missing.prefix(4).joined(separator: ", "))", missing.isEmpty)
        }
        let result = SessionLog(path: "/x.zip", name: "x", day: "26 Dec", version: "Hybrid", level: "Medium", note: "", summary: "", bytes: 9, seconds: 240, hours: 0, fps: 30, files: [], benchmark: .init(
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
