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
    }
    var popups: [Popup]?, auto: Bool?, note: String?        // nil: an older core does not know these
    var answers: [[String]] = []
    var deaf = false                        // it cannot write an answer down
    var running = false                     // the game was started somewhere else
    var checks = 0, slow = false            // how often it has looked for updates, and whether that takes long
    var found: Popup?                       // what it finds then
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
            text: "M3/M4 Experimental Shader Speedup leaves out a safety check that costs your graphics chip time. We recommend it for M3 and M4. We know of only one Mac that ran it so far, an M4 Max, so please watch the picture.",
            points: ["Play with the session log on Medium while you try it. \"Turn it on\" sets that too.", "If the picture looks wrong, take a screenshot and share it together with the log.",
                     "If the graphics chip hangs, you have to restart the Mac, and the setting turns itself off.",
                     "It needs a second set of shaders: up to 6 GB, and about as long as the first time."], advice: .init(text: "Recommended for your M3 Ultra."), wait: 3)
        let update = Script.Popup(id: "update", title: "There is an update", points: ["One", "Two"], advice: .init(text: "Recommended for your M3 Ultra."),
                                  buttons: [.init(id: "now", title: "Update now", main: true, go: "update"), .init(id: "later", title: "Later")])
        /// A window that is never shown, with the sheet in it
        func sheet() -> NSWindow {
            let window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 640, height: 500), styleMask: .borderless, backing: .buffered, defer: false)
            window.contentView = NSHostingView(rootView: PopupSheet(popup: starter.popup!).environment(starter))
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
        let back = "\"Go back\" makes everything as it was.", said = { Lines(MacPage(), starter).texts.contains(back) }, before = said()
        await say(Script(note: back))
        check("what going back does stands beside the button, and an older core says nothing about it", !before && said())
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

        // As high as what is in it, but never higher than the smallest window
        func height(_ popup: Script.Popup, room: CGFloat = .infinity) throws -> CGFloat {
            let popup = try JSONDecoder().decode(Status.Popup.self, from: JSONEncoder().encode(popup))
            return NSHostingController(rootView: PopupSheet(popup: popup, room: room).environment(starter)).sizeThatFits(in: CGSize(width: 1000, height: CGFloat.infinity)).height
        }
        Look.fit = Fit(window: Fit.least)
        defer { Look.fit = Fit() }
        let small = Fit.least.height - Look.titleBar, long = String(repeating: "This line is as long as it can be. ", count: 5)
        var much = update
        much.points = Array(repeating: long, count: 40)
        let heights = try [height(setting), height(setting, room: small), height(update), height(update, room: small), height(much), height(much, room: small)]
        check("both are seen whole in the smallest window \(heights)", heights[0] == heights[1] && heights[2] == heights[3] && heights[0] < small && heights[2] < heights[0])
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
