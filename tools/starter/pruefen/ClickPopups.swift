// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The popups and the search for updates that runs by itself, without a window. Click.swift calls this. What the core has to say stands in
// popups.json, and what it was told is written there too: test_fenster.py puts that in front of the real one.
import SwiftUI

/// What the stand-in of the core has, and what it has heard
struct Script: Codable {
    struct Popup: Codable {
        struct Advice: Codable { var level = "yes", text = "" }
        struct Button: Codable { var id, title: String; var main = false, go = "" }
        var id = "m5_shaders", title = "HybridMac may run faster on your M3 Ultra", text = "", points: [String] = [], advice: Advice?, wait = 0
        var buttons = [Button(id: "on", title: "Turn it on", main: true, go: "shaders"), Button(id: "later", title: "Not now")]
        var log: String?
        struct Frames: Codable {
            struct Value: Codable { var id, name: String; var real, shown: Int }
            var name = "Frame multiplier", chosen = "4", facts = ["Smoother gameplay", "Even gaps."], soon = ["MetalFX with more than 2×", "Coming soon!"]
            var values = [Value(id: "2", name: "2×", real: 27, shown: 54), Value(id: "3", name: "3×", real: 26, shown: 78), Value(id: "4", name: "4×", real: 26, shown: 93)]
        }
        struct Ride: Codable { var now = "Enjoyed the ride?", picture = "bank", time = "3 h 34 min", line = "without a crash", fps = "24.1", chip = "M3 Max", mac = "36 GB, macOS 27.2"; var what: String? }
        var frames: Frames?, ride: Ride?
    }
    struct Report: Codable { var text = "t", name = "n.txt", line = "l", link = "https://example.org/form?metrics=1", issue = "https://example.org/issue" }
    var popups: [Popup]?, auto: Bool?, note: String?        // nil: an older core does not know these
    var answers: [[String]] = []
    var deaf = false                        // it cannot write an answer down
    var running = false                     // the game was started somewhere else
    var checks = 0, slow = false            // how often it has looked for updates, and whether that takes long
    var found: Popup?                       // what it finds then
    var report: Report?                     // the text about a session, ready made
    var open: String?                       // what is open beside the game (ClickMemory.swift)
}

extension Click {
    @MainActor static func popups(_ starter: Starter, act: (String) throws -> Void, check: (String, Bool) -> Void, wait: @MainActor (String, () -> Bool) async -> Void) async throws {
        let file = starter.core!.repo.deletingLastPathComponent().appending(path: "popups.json")
        func now() -> Script { try! JSONDecoder().decode(Script.self, from: Data(contentsOf: file)) }
        func say(_ script: Script) async {
            try! JSONEncoder().encode(script).write(to: file, options: .atomic)
            await starter.load()
        }
        let setting = Script.Popup(
            text: "M3/M4 Experimental Shader Speedup leaves out a safety check that costs your graphics chip time. I recommend it for M3 and M4. Players have run it for up to an hour at a time. Some of these sessions ended with a hang, as some do without it. So please watch the picture.",
            points: ["Play with the session log on Medium while you try it. \"Turn it on\" sets that too.", "If the picture looks wrong, take a screenshot and share it together with the log.",
                     "If the graphics chip hangs so that you have to restart the Mac, the setting turns itself off.",
                     "It needs a second set of shaders: up to 6 GB, and about as long as the first time. The game waits for them unless you turn it off again."], advice: .init(text: "Recommended for your M3 Ultra."), wait: 3)
        let update = Script.Popup(id: "update", title: "There is an update", points: ["One", "Two"], advice: .init(text: "Recommended for your M3 Ultra."),
                                  buttons: [.init(id: "now", title: "Update now", main: true, go: "update"), .init(id: "later", title: "Later")])
        /// A window that is never shown, with the sheet in it
        func sheet() -> NSWindow {
            let window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 640, height: 500), styleMask: .borderless, backing: .buffered, defer: false)
            window.contentView = NSHostingView(rootView: PopupSheet.of(starter.popup!, played: starter.played).environment(starter))
            window.contentView!.layoutSubtreeIfNeeded()
            return window
        }
        func press(_ key: String, _ code: UInt16, in window: NSWindow) -> Bool {
            window.performKeyEquivalent(with: NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil,
                                                               characters: key, charactersIgnoringModifiers: key, isARepeat: false, keyCode: code)!)
        }
        func enter(in window: NSWindow) -> Bool { press("\r", 36, in: window) }
        func esc(in window: NSWindow) -> Bool { press("\u{1b}", 53, in: window) }
        func playing() -> Bool { if case .playing = starter.work { true } else { false } }

        // What is not there, and what cannot be read
        await say(Script())
        starter.lookForUpdates()
        starter.showPopup()
        check("an older core has no popups, and nobody asks it for one", starter.status != nil && starter.status?.popups == nil && starter.due == nil && starter.popup == nil && starter.notice == nil && now().checks == 0)
        let back = "You went back to an older version.", said = { Lines(MacPage(), starter).texts.contains(back) }, before = said()
        await say(Script(note: back))
        check("that somebody went back stands on the card, and an older core says nothing about it", !before && said())
        let strange = try JSONDecoder().decode(Status.Popups.self, from: Data(#"[{"id": 7, "title": "From the future"}]"#.utf8))
        check("a newer one that says it in another way does not stop the window", strange.list.isEmpty)

        await say(Script(popups: [Script.Popup(id: "stuck", buttons: [])], auto: true))
        check("one without a button could never be closed, so it never opens", starter.status?.popups?.list.count == 1 && starter.due == nil)

        // When one opens
        await say(Script(popups: [setting, update], auto: true))
        check("the first one is due", starter.due?.id == "m5_shaders" && starter.popup == nil)
        func open(_ what: String, _ begin: () -> Void, _ end: () -> Void) {
            begin()
            starter.showPopup()
            check("none over \(what)", starter.due == nil && starter.popup == nil)
            end()
        }
        open("a message", { starter.notice = .init(title: "", text: "") }, { starter.notice = nil })
        open("a question", { starter.question = Message() }, { starter.question = nil })
        open("a new version that waits for a yes", { starter.switchTo = Message() }, { starter.switchTo = nil })
        open("a session log", { starter.openLog = starter.status!.logs.list[0] }, { starter.openLog = nil })
        open("the import of a save", { starter.importSave() }, { starter.importing = nil })
        open("the versions to go back to", { starter.goingBack = Versions(now: "", chosen: "", missing: "", versions: []) }, { starter.goingBack = nil })
        open("the keys", { starter.showingKeys = true }, { starter.showingKeys = false })
        let other = Covered(contentRect: .zero, styleMask: .borderless, backing: .buffered, defer: true)
        starter.showPopup()
        check("none over a sheet that belongs to a card", starter.due != nil && starter.popup == nil)
        other.covered = false
        func turn(_ mode: RunLoop.Mode) {
            RunLoop.main.perform(inModes: [mode]) { MainActor.assumeIsolated { starter.showPopup() } }
            RunLoop.main.run(mode: mode, before: .now + 0.05)
        }
        for (what, mode) in [("a menu", .eventTracking), ("a file dialog", .modalPanel)] as [(String, RunLoop.Mode)] {
            turn(mode)
            check("none while \(what) is open", starter.due != nil && starter.popup == nil)
        }
        let again = Task { await starter.load() }
        await wait("the window comes back to the front and asks the core") { starter.reading == 1 }
        starter.showPopup()
        check("none before it has said whether the game runs", starter.due == nil && starter.popup == nil)
        await again.value
        check("but then", starter.due?.id == "m5_shaders")
        await say(Script(popups: [setting], auto: true, running: true))
        starter.lookForUpdates()
        check("none while the game runs that was started in Terminal, and nothing is looked for", starter.due == nil && now().checks == 0)
        await say(Script(popups: [setting, update], auto: true))
        try act("laeuft")
        starter.play()
        await wait("the game runs with a popup waiting", playing)
        starter.lookForUpdates()
        starter.showPopup()
        check("none while the game runs, and nothing is looked for", starter.due == nil && starter.popup == nil && now().checks == 0)
        starter.stop()
        await wait("and it ends") { !starter.busy }
        check("then it is due again", starter.due?.id == "m5_shaders")

        // It opens by itself, when the window comes to the front and nobody reads in a popover
        let main = Front(contentRect: CGRect(x: 0, y: 0, width: 640, height: 500), styleMask: .borderless, backing: .buffered, defer: true)
        main.contentView = NSHostingView(rootView: Color.clear.modifier(OpenPopup()).environment(starter))
        main.contentView!.layoutSubtreeIfNeeded()
        try await Task.sleep(for: .seconds(1))
        check("none while another window is in front", starter.due != nil && starter.popup == nil)
        NotificationCenter.default.post(name: NSPopover.willShowNotification, object: nil)
        main.front = true
        try await Task.sleep(for: .seconds(1))
        check("none beside a popover", starter.due != nil && starter.popup == nil)
        NotificationCenter.default.post(name: NSPopover.didCloseNotification, object: nil)
        await wait("now it opens by itself") { starter.popup != nil }
        main.contentView = nil

        // Three seconds
        starter.showPopup()
        check("it stays open, and no second one comes", starter.popup?.id == "m5_shaders" && starter.due == nil)
        var window = sheet(), begin = Date.now, tries = 0
        starter.play()
        while Date.now.timeIntervalSince(begin) < 2.8 {
            check("for three seconds neither Return nor Esc does anything", !enter(in: window) && !esc(in: window) && starter.popup != nil)
            tries += 1
            try await Task.sleep(for: .milliseconds(350))
        }
        check("that was tried \(tries) times, the core has not heard anything, and the game does not start under it", tries > 2 && now().answers.isEmpty && !starter.busy)
        await wait("then Return means the big button") { enter(in: window) }
        check("after \(Date.now.timeIntervalSince(begin)) seconds", Date.now.timeIntervalSince(begin) < 6)
        check("it closes at once, the window shows the shaders, and none comes before the core has heard the answer", starter.popup == nil && starter.page == .shaders && starter.due == nil)
        await wait("the core has it") { now().answers == [["m5_shaders", "on"]] }
        await wait("the next one is due") { starter.due?.id == "update" }

        // Esc is the quiet button. One without a wait can be answered at once, but not by a Return that was meant for "Start game"
        starter.showPopup()
        window = sheet()
        check("not in the very moment it opens", !enter(in: window) && !esc(in: window) && starter.popup?.id == "update")
        await wait("Esc means Later") { esc(in: window) }
        await wait("the core has that too") { now().answers.last == ["update", "later"] && !starter.replying }
        check("and nothing is left", starter.due == nil && !starter.busy && starter.page == .shaders)
        await say(Script(popups: [update], auto: true))
        check("whatever the core says, the same one does not come twice in an hour", starter.due == nil)
        starter.answered = ["update": .now - 3601]
        check("but later on", starter.due?.id == "update")
        await say(Script(popups: [setting], auto: true, deaf: true))
        starter.answered = [:]
        starter.showPopup()
        starter.answer(starter.popup!, with: starter.popup!.buttons[1])
        await wait("an answer that the core cannot keep") { !starter.replying && now().answers.count == 1 }
        check("is not asked for again and again", starter.status?.popups?.list.count == 1 && starter.due == nil)

        // The update goes the way of the button in the card
        await say(Script(popups: [update, setting], auto: true))
        starter.answered = [:]
        starter.showPopup()
        starter.lookForUpdates()
        window = sheet()
        await wait("Return means Update now") { enter(in: window) }
        check("while it was open nothing newer was looked for", now().checks == 0)
        await wait("a download asks first, as with the button in the card") { starter.work == .updating && starter.question != nil }
        check("none during an update, and the window shows the card of it", starter.due == nil && starter.page == .mac && now().answers == [["update", "now"]])
        starter.answer(false)
        await wait("a no loads nothing") { !starter.busy && starter.notice != nil }
        starter.notice = nil

        // Looking for updates without a click
        starter.lookForUpdates()
        check("it shows nothing of that", !starter.checking && !starter.busy)
        await wait("nothing new") { now().checks == 1 }
        try await Task.sleep(for: .milliseconds(300))
        check("is not said", starter.notice == nil && starter.update?.state == nil)
        await starter.stopLooking()
        await say(Script(popups: [setting], auto: true))
        starter.answered = [:]
        starter.checkForUpdates()
        await wait("somebody clicks and wants to know") { starter.checking }
        check("none before that is answered", starter.due == nil)
        await wait("it is") { !starter.checking && starter.due != nil }
        await say(Script(popups: [], auto: true, found: update))
        starter.checkForUpdates()
        await wait("something new that a click has found has a popup") { starter.due?.id == "update" && starter.update?.subjects?.count == 2 }
        await say(Script(popups: [], auto: true, found: update))
        starter.lookForUpdates()
        starter.lookForUpdates()
        await wait("and so it has without a click") { starter.due?.id == "update" }
        check("it looked once, and the card and its tab know it too", now().checks == 1 && starter.update?.subjects?.count == 1 && !starter.news(on: .mac).isEmpty)
        await say(Script(popups: [], auto: true, slow: true))
        starter.lookForUpdates()
        await wait("it takes long this time") { now().checks == 1 }
        starter.checkForUpdates()
        await wait("a click does not wait for that") { !starter.checking && starter.update?.subjects?.count == 2 }
        starter.lookForUpdates()
        await wait("once more") { now().checks == 2 }
        try act("gut")
        starter.play()
        await wait("nor does the game", playing)
        await wait("and it ends") { !starter.busy }
        await starter.look(byItself: false)
        starter.lookForUpdates()
        check("switched off, it does not look", starter.status?.updates?.auto == false && now().checks == 2 && starter.notice == nil)
        await starter.look(byItself: true)
        check("and on again", starter.status?.updates?.auto == true)

        // The one for AMD Redstone leads to the tab Picture, and there Setup asks before it loads anything
        let redstone = Script.Popup(
            id: "redstone", title: "New: AMD Redstone",
            text: "A neural network by AMD makes a picture between every two real ones, so motion looks smoother. One click gets it for your Mac.",
            points: ["FSR 4 is not on this Mac yet, and the same click gets it: it makes a sharp large picture out of a small one.",
                     "Setup says what it loads, from whom and how big it is, and asks first.", "When it is ready, choose it on the tab Picture under Frame generation.",
                     "The game itself gets no faster. Each made picture costs graphics time and a little input delay.",
                     "It works with every output size. So far it was only played at 1080p, rendered at 1280 × 720. F10 switches it in the game."],
            advice: .init(level: "no", text: "Made for the M5. Fastest here is frame generation off, then MetalFX. Per picture, AMD Redstone takes about 12 ms longer than MetalFX (estimated)."),
            buttons: [.init(id: "get", title: "Get FSR 4 and Redstone", main: true, go: "amd"), .init(id: "no", title: "Not now")])
        for yes in [true, false] {
            (starter.page, starter.answered) = (.game, [:])
            await say(Script(popups: [redstone]))
            starter.showPopup()
            guard let popup = starter.popup, popup.id == "redstone" else { return check("Redstone has a popup", false) }
            starter.answer(popup, with: popup.buttons[0])
            await wait("its button asks for AMD's files") { starter.page == .picture && starter.question?.title == "Get FSR 4 and AMD Redstone?" && now().answers == [["redstone", "get"]] }
            starter.answer(yes)
            await wait(yes ? "a yes gets them" : "a no loads nothing") { !starter.busy && starter.notice?.text == (yes ? "FSR 4 and AMD Redstone are ready." : "Nothing was downloaded.") }
            starter.notice = nil
        }

        // After a long session: "Share my results" opens the form in the browser. Only a click does, and then only the player can send it
        let session = starter.status!.logs.list[0].name
        let shared = Script.Popup(
            id: "long-session-" + session, title: "Enjoyed your last ride?", text: "Share your results with MetalWatch!",
            points: ["It shows everybody how well HybridMac runs on which Mac.",
                     "“Share my results” opens MetalWatch right away, with everything filled in and the open world as the scene. Tick its two boxes and submit it with your GitHub account.",
                     "No names, no folders. Nothing is sent before you do that."],
            buttons: [.init(id: "share", title: "Share my results", main: true, go: "share"), .init(id: "no", title: "Not now"), .init(id: "never", title: "Don't ask again")], log: session, ride: .init())
        func ask(_ script: Script) async {
            (starter.page, starter.answered, starter.closed, opened) = (.game, [:], .distantPast, [])
            await say(script)
            starter.showPopup()
        }
        await ask(Script(popups: [shared], report: .init()))
        window = sheet()
        begin = .now
        while Date.now.timeIntervalSince(begin) < 1 {
            check("Return shares nothing", !enter(in: window) && starter.popup?.id == shared.id)
            try await Task.sleep(for: .milliseconds(200))
        }
        await wait("Esc means Not now") { esc(in: window) }
        await wait("and nothing was made or opened") { now().answers == [[shared.id, "no"]] && !starter.replying && opened.isEmpty }
        await ask(Script(popups: [shared, update], report: .init()))
        starter.answer(starter.popup!, with: starter.popup!.buttons[0])
        check("no other one comes while the text is made", starter.due == nil)
        await wait("a click opens the form of MetalWatch, once, with this session in it") {
            !starter.replying && opened == [URL(string: Script.Report().link)!] && now().answers == [[shared.id, "share"], ["report", session, "world"]]
        }
        check("and the window stays where it was", starter.page == .game && starter.notice == nil)
        await ask(Script(popups: [shared]))
        starter.answer(starter.popup!, with: starter.popup!.buttons[0])
        await wait("if the text cannot be made, that is said, and nothing opens") { !starter.replying && starter.notice?.title == "The benchmark was not made" && opened.isEmpty }
        starter.notice = nil
        var gone = shared
        gone.log = "gone.zip"
        await ask(Script(popups: [gone], report: .init()))
        starter.answer(starter.popup!, with: starter.popup!.buttons[0])
        await wait("nor if the log is gone") { !starter.replying && opened.isEmpty && now().answers == [[shared.id, "share"]] }
        await ask(Script(popups: [shared]))
        check("it is the ticket, with everything on it", Lines(PopupSheet.of(starter.popup!), starter).texts.contains("Enjoyed your last ride?"))
        starter.answer(starter.popup!, with: starter.popup!.buttons[2])
        await wait("“Don't ask again” is told to the core, and nothing opens") { !starter.replying && now().answers == [[shared.id, "never"]] && opened.isEmpty }

        // Right after the game its ticket comes at once, instead of its log. If the core has none for it, or something went wrong, the log opens as always
        starter.set("log", to: .name("on"))
        await wait("the log is on for this") { starter.status?.choice["log"] == .name("on") }
        var fresh = shared
        (fresh.id, fresh.log) = ("long-session-newest", "newest")
        (starter.answered, starter.page) = ([:], .game)
        try act("gut")
        await say(Script(popups: [fresh]))
        starter.closed = .now
        check("no ticket for a session from before, just after another window was closed", starter.free && starter.due == nil)
        starter.play()
        await wait("the game runs, and there is no ticket", playing)
        check("nobody has just played before it ends", starter.played == nil && starter.due == nil)
        await wait("it ends") { !starter.busy }
        check("the ticket is due at once, and the log stays closed", starter.openLog == nil && starter.played == starter.status?.logs.list.first?.name && starter.due?.id == fresh.id)
        starter.showPopup()
        check("it asks about the ride that has just ended", Lines(PopupSheet.of(starter.popup!, played: starter.played), starter).texts.contains("Enjoyed the ride?"))
        window = sheet()
        try await Task.sleep(for: .milliseconds(700))
        check("Return shares nothing here either", !enter(in: window) && starter.popup?.id == fresh.id)
        await wait("Esc means Not now here too") { esc(in: window) }
        await wait("and that was it") { now().answers == [[fresh.id, "no"]] && !starter.replying && starter.due == nil && starter.openLog == nil }
        await say(Script(popups: []))
        starter.play()
        await wait("one without a ticket") { !starter.busy && starter.openLog != nil }
        check("opens its log, and nobody asks", starter.played == nil && starter.popup == nil && starter.openLog?.name == starter.status?.logs.list.first?.name)
        starter.openLog = nil
        try act("absturz")
        (starter.answered, starter.closed) = ([:], .distantPast)
        await say(Script(popups: []))
        starter.play()
        await wait("one that crashed") { !starter.busy && starter.openLog != nil }
        check("opens its log with what went wrong, if there is no ticket for it", starter.played == nil && starter.trouble != nil && starter.notice == nil && starter.due == nil)
        starter.openLog = nil

        // After a crash there is a ticket, too. It says what happened, and its button opens the message to HybridMac and copies the log for it. Nothing else does
        var crash = fresh
        (crash.id, crash.title, crash.text, crash.points) = ("crash-newest", "Crashed last time?", "Share your log!", ["One.", "Two.", "Three."])
        crash.ride = .init(now: "Crashed?", picture: "tow", time: "<1 min", line: "and then it crashed", fps: "", what: "Game closed by itself")
        crash.buttons = [.init(id: "share", title: "Share my log", main: true, go: "report"), .init(id: "no", title: "Not now"), .init(id: "never", title: "Don't ask again")]
        for shares in [false, true] {
            (starter.answered, starter.closed, opened, handed) = ([:], .now, [], [])
            await say(Script(popups: [crash]))
            starter.play()
            await wait("the game begins") { starter.busy }
            await wait("and crashes") { !starter.busy }
            check("its ticket is due at once, and the log stays closed", starter.openLog == nil && starter.notice == nil && starter.trouble != nil && starter.due?.id == crash.id && starter.due?.log == starter.played)
            starter.showPopup()
            let says = Lines(PopupSheet.of(starter.popup!, played: starter.played), starter).texts
            check("it says what happened, and what the core had to say about it \(says)", ["Crashed?", "Game closed by itself", "<1 min", "and then it crashed"].allSatisfy(says.contains)
                && says.contains { $0.contains("did not end normally") } && !says.contains { $0.contains("real FPS") })
            window = sheet()
            try await Task.sleep(for: .milliseconds(700))
            check("Return sends nothing", !enter(in: window) && starter.popup?.id == crash.id && opened.isEmpty && handed.isEmpty)
            if shares {
                starter.answer(starter.popup!, with: starter.popup!.buttons[0])
                await wait("a click opens the message about this log, once, and the file is copied for it") { !starter.replying && opened.count == 1 && handed == [starter.status!.logs.list[0].url] }
                check("it is filled in", opened[0].path() == "/TheHandsomeShr3k/HybridMac/issues/new" && opened[0].query()?.contains("title=Game%20closed%20by%20itself") == true
                    && opened[0].query()?.contains(starter.status!.logs.list[0].name) == true && now().answers == [[crash.id, "share"]])
            } else {
                await wait("Esc means Not now here as well") { esc(in: window) }
                await wait("and nothing was copied or opened") { now().answers == [[crash.id, "no"]] && !starter.replying && opened.isEmpty && handed.isEmpty }
            }
            check("what went wrong is not kept for the next log", starter.trouble == nil && starter.openLog == nil && starter.notice == nil)
        }

        // The Mac went off while somebody played. That session has no log yet: the window has it made when it opens, and then there is a ticket for it
        struct Paths: Decodable { let laeufe: String }
        let runs = try JSONDecoder().decode(Paths.self, from: Data(contentsOf: URL(filePath: starter.core!.paths!))).laeufe
        let run = URL(filePath: runs).appending(path: "20991231-100000-000001_Hybrid_1")
        try FileManager.default.createDirectory(at: run, withIntermediateDirectories: true)
        let chosen = try JSONSerialization.jsonObject(with: JSONEncoder().encode(starter.status!.choice))
        try JSONSerialization.data(withJSONObject: ["starter": "WinMac Hybrid", "command": ["x"], "wahl": chosen]).write(to: run.appending(path: "Start.json"))
        try Data("cut off\n".utf8).write(to: run.appending(path: "Spiel.log"))
        (starter.answered, starter.closed) = ([:], .distantPast)
        await say(Script(popups: [crash]))
        check("the core says that a session was cut off", starter.status?.logs.lost == true && starter.status!.logs.list.allSatisfy { !$0.name.contains("20991231") })
        await starter.rescue()
        let late = starter.status!.logs.list[0]
        check("its log is there now, and its ticket is due: \(late.name), \(starter.due?.id ?? "-") \(starter.due?.log ?? "-")", !starter.busy && starter.status?.logs.lost == false && late.name.contains("20991231") && starter.due?.log == late.name)
        starter.showPopup()
        check("it asks about the last time", starter.openLog == nil && Lines(PopupSheet.of(starter.popup!, played: starter.played), starter).texts.contains("Crashed last time?"))
        starter.answer(starter.popup!, with: starter.popup!.buttons[1])
        await wait("and that was it, too") { !starter.replying && starter.due == nil && starter.trouble == nil }
        let words = starter.messages.count
        await starter.rescue()
        check("a second time there is nothing to save", starter.messages.count == words)
        try FileManager.default.removeItem(at: late.url)
        await starter.load()
        let saves = Starter(status: starter.status, shaders: starter.shaders, work: .saving, messages: [Message(text: "Your last session was cut off. Checking what can be saved …")])
        check("while it is saved every page says so, and nobody starts or stops anything", PageName.allCases.allSatisfy { saves.topic(on: $0) == .working } && !saves.obstacle.isEmpty)
        (starter.openLog, starter.notice, starter.answered) = (nil, nil, [:])
        starter.set("log", to: .name("off"))
        await wait("the log is off again") { starter.status?.choice["log"] == .name("off") }
        try act("gut")

        // Otherwise a question about a session never comes beside or right after something else
        (starter.answered, starter.openLog, opened) = ([:], starter.status!.logs.list[0], [])
        await say(Script(popups: [shared], report: .init()))
        check("nothing beside the log of a session", starter.due == nil)
        starter.openLog = nil
        check("nor right after it", starter.free && starter.due == nil)
        await starter.comeBack()
        check("nor if somebody was gone for a moment", starter.free && starter.due == nil)
        (starter.back, starter.closed) = (.now - 3600, .now - 1800)
        await starter.load()
        check("nor half an hour later, while somebody changes something in the window", starter.free && starter.due == nil)
        await starter.comeBack()
        check("but when somebody comes back to the window later", starter.due?.id == shared.id)
        let others: [(String, () -> Void, () -> Void)] = [
            ("a message", { starter.notice = .init(title: "", text: "") }, { starter.notice = nil }), ("a question", { starter.question = Message() }, { starter.question = nil }),
            ("a new version that waits for a yes", { starter.switchTo = Message() }, { starter.switchTo = nil }), ("the import of a save", { starter.importSave() }, { starter.importing = nil }),
            ("the versions to go back to", { starter.goingBack = Versions(now: "", chosen: "", missing: "", versions: []) }, { starter.goingBack = nil }),
            ("another popup", { starter.popup = starter.due }, { starter.popup = nil })]
        for (what, begin, end) in others {
            starter.closed = .distantPast
            begin()
            end()
            check("not right after \(what)", starter.free && starter.due == nil)
        }
        starter.closed = .distantPast
        await say(Script(popups: [shared], auto: true, slow: true))
        starter.lookForUpdates()
        check("not while it looks for updates: the one it finds has a window as well", starter.free && starter.due == nil)
        await starter.stopLooking()
        check("it would be due", starter.due?.id == shared.id)
        await say(Script(popups: [shared], report: .init()))
        _ = await starter.report("street", "", on: starter.status!.logs.list.first { $0.name == session }!)
        check("but whoever has shared this session already is not asked", starter.due == nil && opened.isEmpty)

        // The dial: the arrow keys turn it, only a click changes the settings, and Esc leaves them
        let more = Script.Popup(id: "more-pictures", title: "AMD Redstone: now up to 4×", text: "The controls still follow the real pictures.",
                                buttons: [.init(id: "2", title: "Use 2×"), .init(id: "3", title: "Use 3×"), .init(id: "4", title: "Use 4×"), .init(id: "no", title: "Not now")], frames: .init())
        func arrow(_ key: Int, _ code: UInt16) async throws {
            let press = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [.function, .numericPad], timestamp: 0, windowNumber: window.windowNumber, context: nil,
                                         characters: String(UnicodeScalar(key)!), charactersIgnoringModifiers: String(UnicodeScalar(key)!), isARepeat: false, keyCode: code)!
            check("an arrow key turns the dial", window.performKeyEquivalent(with: press))
            try await Task.sleep(for: .milliseconds(100))
        }
        /// What is on it now. Its values are drawn, so this asks for the buttons: only one value has one at a time
        func seen(_ value: String) -> Set<String> { Set(Lines(FramesSheet(popup: starter.popup!, frames: starter.popup!.frames!, chosen: value), starter).texts) }
        await ask(Script(popups: [more]))
        check("each value has its number and its button", [("2", "54", "27 made"), ("3", "78", "52 made"), ("4", "93", "67 made")].allSatisfy { value, shown, made in
            seen(value).isSuperset(of: [shown, made, "Use \(value)×", "Not now", "What's new", "Coming soon!"]) && seen(value).filter { $0.hasPrefix("Use ") }.count == 1
        })
        window = sheet()
        try await Task.sleep(for: .milliseconds(700))
        check("Return changes nothing", !enter(in: window) && starter.popup?.id == more.id)
        for _ in 0..<3 { try await arrow(NSLeftArrowFunctionKey, 123) }
        for _ in 0..<3 { try await arrow(NSRightArrowFunctionKey, 124) }
        await wait("Esc means Not now for the dial") { esc(in: window) }
        await wait("the core hears that") { now().answers == [[more.id, "no"]] && !starter.replying }
        await ask(Script(popups: [more]))
        starter.answer(starter.popup!, with: starter.popup!.buttons[1])
        await wait("a click tells the core which one, and the page stays") { now().answers == [[more.id, "3"]] && starter.popup == nil && starter.page == .game }
        var get = more
        get.buttons = [.init(id: "get", title: "Get AMD Redstone", main: true, go: "amd"), .init(id: "no", title: "Not now")]
        await ask(Script(popups: [get]))
        check("without AMD's files every value has the button that gets them", ["2", "3", "4"].allSatisfy { seen($0).isSuperset(of: ["Get AMD Redstone", "Not now"]) && !seen($0).contains("Use \($0)×") })
        starter.answer(starter.popup!, with: starter.popup!.buttons[0])
        await wait("and it asks for them") { starter.page == .picture && starter.question?.title == "Get FSR 4 and AMD Redstone?" && now().answers == [[more.id, "get"]] }
        starter.answer(false)
        await wait("a no loads nothing here") { !starter.busy && starter.notice?.text == "Nothing was downloaded." }
        starter.notice = nil

        // New recommended settings: only a click takes them, and the core changes them, nobody else
        let better = Script.Popup(
            id: "better-compact", title: "I have faster settings for your M3 Max", text: "You play with the ones I recommended until now. Nothing changes unless you click \"Use them\".",
            points: ["Series S instead of Series X: less work for the graphics chip, but also less detail.", "FSR 4 instead of MetalFX.",
                     "With these settings a player measured 24.7 frames per second in the benchmark, on an M3 Max with 30 graphics cores like yours. With the ones you have I calculated about 22.",
                     "Your shaders stay. To go back: \"MetalFX Max\" on the tab Game under Profile."],
            buttons: [.init(id: "use", title: "Use them", main: true), .init(id: "no", title: "Keep mine")])
        let choice = starter.status?.choice
        await ask(Script(popups: [better]))
        window = sheet()
        begin = .now
        while Date.now.timeIntervalSince(begin) < 1 {
            check("Return changes no settings", !enter(in: window) && starter.popup?.id == better.id)
            try await Task.sleep(for: .milliseconds(200))
        }
        await wait("Esc keeps them") { esc(in: window) }
        await wait("and the core hears it") { now().answers == [[better.id, "no"]] && starter.popup == nil }
        await ask(Script(popups: [better]))
        starter.answer(starter.popup!, with: starter.popup!.buttons[0])
        await wait("a click tells the core, and the page stays") { now().answers == [[better.id, "use"]] && starter.popup == nil && starter.page == .game }
        check("the app itself changes nothing", starter.status?.choice == choice)

        // As high as what is in it, but never higher than the smallest window
        func height(_ popup: Script.Popup, room: CGFloat = .infinity) throws -> CGFloat {
            let popup = try JSONDecoder().decode(Status.Popup.self, from: JSONEncoder().encode(popup))
            return NSHostingController(rootView: PopupSheet.of(popup, room: room).environment(starter)).sizeThatFits(in: CGSize(width: 1000, height: CGFloat.infinity)).height
        }
        Look.fit = Fit(window: Fit.least)
        defer { Look.fit = Fit() }
        let small = Fit.least.height - Look.titleBar, long = String(repeating: "This line is as long as it can be. ", count: 5)
        var much = update
        much.points = Array(repeating: long, count: 40)
        let heights = try [height(setting), height(setting, room: small), height(update), height(update, room: small), height(much), height(much, room: small)]
        check("both are seen whole in the smallest window \(heights)", heights[0] == heights[1] && heights[2] == heights[3] && heights[0] < small && heights[2] < heights[0])
        check("so is the one for Redstone, with every line it can have", try height(redstone) == height(redstone, room: small))
        check("and the ticket", try height(shared) <= small)
        var wordy = get
        wordy.text = "When it is ready, choose 3× or 4× on the tab Picture, in the menu under Frame generation. The numbers were measured on an M5 Pro at 1440p, and nobody has measured it on an M3 Ultra yet."
        wordy.frames!.facts = ["Smoother gameplay", "Up to three made pictures for each real one, and all of them at even gaps.", "A little later than 2×", "All of them come from what the networks of AMD made. What you do shows about 9 ms later (measured).",
                               "On the Neural Engine", "From M3 on it does most of the work, at 4K as well. That leaves the graphics chip to the game."]
        check("and the dial, with every line it can have", try height(wordy) <= small)
        check("and the one with new settings", try height(better) == height(better, room: small))
        check("and a long list rolls", heights[4] > 2 * small && heights[5] <= small && heights[5] > small - 60)

        try FileManager.default.removeItem(at: file)
        starter.answered = [:]
        starter.page = .game
        await starter.load()
    }
}

/// The window of the app, in front or not. Nobody sees it, nor a sheet on it
private final class Front: NSWindow {
    var front = false { didSet { NotificationCenter.default.post(name: front ? NSWindow.didBecomeKeyNotification : NSWindow.didResignKeyNotification, object: self) } }
    override var isKeyWindow: Bool { front }
    override func beginSheet(_ sheet: NSWindow, completionHandler: ((NSApplication.ModalResponse) -> Void)? = nil) {}
}

/// A window with a sheet on it that nobody sees
private final class Covered: NSWindow {
    var covered = true
    override var attachedSheet: NSWindow? { covered ? self : nil }
}
