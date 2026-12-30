// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// Everything the window shows and does. Each action is one call of the core, nothing here knows a switch or a rule.
import AppKit
import Observation
import UniformTypeIdentifiers

@MainActor @Observable
final class Starter {
    enum Work: Equatable { case none, starting, playing(since: Date), shaders, updating, setup, saving }
    struct Notice: Identifiable { let id = UUID(); let title, text: String; var unsaved: String?; var setup = false; var photo: URL? }

    private(set) var core: Core?
    let installer: Installer
    private(set) var status: Status?
    private(set) var shaders: Shaders?
    private(set) var work = Work.none
    private(set) var messages: [Message] = []       // of the current or last session, update or shader run
    private(set) var progress: Message?
    private(set) var stopping = false
    private(set) var update: Message?               // answers of the two update checks
    private(set) var checking = false               // the core looks for updates, or for versions to go back to
    private(set) var uploads = false                // may logs go to the own private repo?
    var page = PageName.game { didSet { showingKeys = false } }     // the open tab. It is not kept: the window opens with the game
    var openLog: SessionLog? {
        didSet {
            if openLog == nil { (trouble, photos) = (nil, nil) }
            shut(oldValue, openLog)
        }
    }
    private(set) var photos: Notice?                // the photos of this session, until somebody has read of them: with its log, or by themselves
    private(set) var trouble: Notice?               // what went wrong in the session whose log or ticket is open. It stands there too
    var notice: Notice? { didSet { shut(oldValue, notice) } }
    var importing: SaveImport? { didSet { shut(oldValue, importing) } }     // the sheet "Import a save" is open
    var goingBack: Versions? { didSet { shut(oldValue, goingBack) } }       // the sheet "Go back to previous version" is open
    var switchTo: Message? { didSet { shut(oldValue, switchTo) } }          // a built version that waits for a yes
    var question: Message? { didSet { shut(oldValue, question) } }          // waits for a yes, mostly about a download
    var showingKeys = false                         // the popover beside the controller is open
    let hub: PadHub                                 // the controllers that are connected
    @ObservationIgnored private(set) lazy var controls = Controls(self)     // what the page Controls shows
    var changingKeys: KeyEditor? { didSet { shut(oldValue, changingKeys) } }        // the sheet "Change keys" is open (KeyBindings.swift)
    var popup: Status.Popup? {              // the one that is open. Everything about them is in Popups.swift
        didSet {
            if popup == nil, oldValue?.ride != nil { trouble = nil }
            shut(oldValue, popup)
        }
    }
    var replying = false                            // the core has not taken in the answer to one yet
    private(set) var reading = 0                    // so many answers of the core are on their way: whether the game runs is not known until then
    private(set) var newer: NewWindow?              // lies where this app was started. This one makes room for it (Renewal.swift)
    var renewed = false                             // tried once, whatever came of it
    var leaving = false                             // the other one is just opening, and this one quits: nobody starts anything here now
    @ObservationIgnored var own = NewWindow.Own()
    @ObservationIgnored var answered: [String: Date] = [:]
    private(set) var played: String?                // the log of the session that has just ended, if there is a ticket for it: that comes at once and says so
    @ObservationIgnored var closed = Date.distantPast                       // when the last sheet or message over this window was closed
    @ObservationIgnored var back = Date.now                                 // when somebody opened this window or came back to it
    @ObservationIgnored private var screens = ""            // those the core heard of last
    @ObservationIgnored private var waiting: Notice?        // what went wrong just now, as long as nobody knows whether there is a log
    @ObservationIgnored private var said: Notice.ID?
    @ObservationIgnored private var packed: SessionLog?     // of the session that has just ended

    private var pending: [String: Setting] = [:]    // changed here, not yet confirmed by the core
    private var saving: Task<Void, Never>?
    private var job: Running?
    private(set) var quiet: (job: Running, end: Task<Void, Never>)?         // looks for updates by itself
    private let drawn: Bool                         // a picture: nothing is asked and nothing is started

    init(core: Core?, installer: Installer = Installer(), hub: PadHub = PadHub()) { (self.core, self.installer, drawn, self.hub) = (core, installer, false, hub) }

    /// For pictures of the window in every state (pruefen/Picture.swift).
    init(status: Status?, shaders: Shaders?, work: Work = .none, messages: [Message] = [], progress: Message? = nil, update: Message? = nil, trouble: Notice? = nil, photos: Notice? = nil, installer: Installer = Installer(), hub: PadHub = PadHub()) {
        (core, self.installer, self.trouble, self.photos, drawn, self.hub) = (nil, installer, trouble, photos, true, hub)
        (self.status, self.shaders, self.work, self.messages, self.progress, self.update) = (status, shaders, work, messages, progress, update)
    }

    var busy: Bool { work != .none || leaving }

    private func shut<T>(_ before: T?, _ now: T?) { if before != nil, now == nil { closed = .now } }

    /// How much of the running work is done, nil as long as it does not say so
    var share: Double? {
        guard let ready = progress?.fertig, let total = progress?.gesamt, total > 0 else { return nil }
        return min(1, Double(ready) / Double(total))
    }

    /// Why the game cannot be started now, empty if it can
    var obstacle: String {
        guard let status else { return "" }
        if !status.blocked.isEmpty { return "Restart your Mac first." }
        if busy { return "Not while something else is running." }
        if status.running { return "The game or the shader work is running already." }
        return status.start.ok ? "" : status.start.reason
    }

    /// The game is there but parts of HybridMac are not, and Setup can build them.
    var needsSetup: Bool {
        guard let status, status.setup.possible, status.choice["version"]?.name != "original" else { return false }
        return !status.start.ok && status.start.reason != status.game.reason
    }

    /// This version needs new shaders before the game starts, and the big button makes them. The original WinMac has its own.
    var mustPrepare: Bool { shaders?.must == true && !isOriginal }
    /// It should be so, but "Make native" failed again and again because of us. Then the game starts all the same, and this says so.
    var playsAnyway: String { shaders?.must == true || isOriginal ? "" : shaders?.why ?? "" }
    /// "Make native" cannot begin: the disk is too full. How much it needs says the strip.
    var noRoom: Bool { shaders?.fix == "space" }
    private var isOriginal: Bool { status?.choice["version"]?.name == "original" }

    // MARK: Settings

    /// The choice of the option "Controller" that needs an explanation
    static let keyboard = "keyboard"

    func value(_ option: Status.Option) -> Setting { pending[option.id] ?? option.value }

    func set(_ option: String, to value: Setting) {
        guard pending[option] ?? status?.option(option)?.value != value else { return }
        pending[option] = value
        if value == .name(Self.keyboard), status?.keys?.shown == false {
            // Once the menu is gone: the click that closes it would close a popover too.
            RunLoop.main.perform(inModes: [.default]) { MainActor.assumeIsolated { self.showingKeys = true } }
        }
        saving?.cancel()
        saving = Task {
            try? await Task.sleep(for: .milliseconds(200))      // a slider sends many values
            if !Task.isCancelled { await save() }
        }
    }

    private func save() async {
        let sent = pending
        guard !sent.isEmpty, let data = try? JSONEncoder().encode(sent) else { return }
        await load(["--choice", String(decoding: data, as: UTF8.self), "--save"])
        pending = pending.filter { sent[$0.key] != $0.value }
    }

    func use(profile: String) { Task { await load(["--profile", profile, "--save"]) } }

    /// Said once, by the app at its new place: the old one is gone, and an icon in the Dock may still point to it.
    static let moved = "--moved"
    func welcome(_ words: [String], at app: URL = Bundle.main.bundleURL) {
        guard words.contains(Self.moved) else { return }
        let home = app.path.hasPrefix(URL.homeDirectory.path + "/")
        notice = Notice(title: "HybridMac is in \(home ? "the folder Applications in your home folder" : "your Applications folder")",
                        text: "Open it there from now on. If you had it in the Dock, drag it there again from the new place.")
    }

    /// The first thing the window does. Without Apple's developer tools python3 is an empty shell that opens a window of macOS, so that comes
    /// first. An app that was downloaded has no folder of its own: it installs, and hands over to the one that is built here.
    func open() async {
        guard !drawn else { return }
        let outside = installer.outside, built = Core.noted != nil, ready = core == nil ? false : await outside.toolsAreThere()
        if ready, built, let app = await core?.settled(Bundle.main.bundleURL, outside), await outside.openApp(app, [Self.moved]) { return outside.quit() }
        if ready, built { await load() }
        if !ready || !built || status?.setup.done == false { return installer.begin(for: self) }
        welcome(CommandLine.arguments)
        await rescue()
        await installed()
    }

    /// The Mac went off while somebody played: the log and the progress of that session are saved now, and not only when the next one begins. Then there is a ticket for it.
    func rescue() async {
        guard status?.logs.lost == true, status?.running == false, status?.blocked.isEmpty == true else { return }
        var notes: [String] = []
        await perform(.saving, .starter, ["logs", "rescue", "--json"]) { if $0.art == "note", let text = $0.text { notes.append(text) } }
        if !notes.isEmpty, status?.popups?.list.first?.ride?.what != nil { trouble = Notice(title: "Your last session was cut off", text: notes.joined(separator: " ")) }
    }

    /// Is Setup through? Only this one word is read here: an app that was downloaded is older than the project it loads.
    func isSetUp() async -> Bool {
        struct Answer: Decodable { struct Setup: Decodable { let done: Bool }; let setup: Setup }
        return (try? await core?.ask(["state", "--json"], as: Answer.self).setup.done) ?? false
    }

    /// The installation has loaded the files.
    func found(_ core: Core) { self.core = core }

    /// Everything is there. What Setup had to say at its end is shown once.
    func installed() async {
        if let notes = Agreed.takeNotes(installer.outside) { notice = Notice(title: "Setup is finished", text: notes) }
        await loadShaders()
        lookForUpdates()
    }

    /// The app is in front again. Meanwhile somebody may have started something in Terminal, made the shaders there, or made room for them on the disk.
    func comeBack() async {
        guard status != nil, !busy else { return }
        back = .now
        await load()
        if shaders?.must == true { await loadShaders() }        // also beside the original WinMac: there the button on the tab Shaders waits for room, too
        lookForUpdates()
    }

    /// A screen was plugged in or pulled out. Which shapes of the picture there are to choose from goes by them.
    func screensChanged() async {
        guard let core, status?.option("aspect") != nil, !busy, core.screens() != screens else { return }
        await load()
        // Is the question about them open right now, it draws the ones that are there
        if let open = popup, open.shapes != nil, let fresh = status?.popups?.list.first(where: { $0.id == open.id }) { popup = fresh }
    }

    func load(_ more: [String] = []) async {
        guard let core else { return }
        Letters.look()
        screens = core.screens()
        reading += 1
        defer { reading -= 1 }
        let before = status?.option("m5_shaders")?.value
        do {
            status = try await core.ask(["state", "--json"] + more, as: Status.self)
            // It has shaders of its own, so what is ready changes with it. The core may also have turned it off after a hang.
            if let before, before != status?.option("m5_shaders")?.value { await loadShaders() }
        } catch {
            show("HybridMac cannot read its settings", error)
        }
        newer = NewWindow.find(instead: own, of: core, installer.outside)
    }

    func loadShaders() async {
        guard let core else { return }
        reading += 1
        defer { reading -= 1 }
        shaders = try? await core.ask(["shaders", "status", "--json"], as: Shaders.self)
    }

    // MARK: The game

    func chooseGame() {
        let panel = NSOpenPanel()
        panel.message = "Choose the .exe file of your own copy of the game. It is only read, never copied or changed."
        panel.prompt = "Choose"
        panel.allowedContentTypes = [UTType(filenameExtension: "exe") ?? .data]
        if panel.runModal() == .OK, let url = panel.url { choose(game: url) }
    }

    func choose(game url: URL) {
        struct Answer: Decodable { let ok: Bool }
        Task {
            do { _ = try await core?.ask(["game", url.path, "--json"], as: Answer.self) } catch { show("This is not the game", error) }
            await load()
        }
    }

    func play() { start([], before: .room) }

    /// After the window about the memory. `warned`: what was done there, for the log. `never`: it is not to come again
    func play(warned: String, never: Bool) { start([], warned: ["--warned", warned], before: never ? .notAgain : nil) }

    /// Its save and its settings come with HybridMac. Yours are not touched.
    func play(benchmark console: String) { start(["--benchmark", console]) }

    /// What the core is asked before the game starts: whether it fits into the memory (Memory.swift), or not to ask that again
    enum Before { case room, notAgain }

    private func start(_ more: [String], warned: [String] = [], before: Before? = nil) {
        guard popup == nil, !mustPrepare else { return }        // nothing starts under a popup or before "Make native", whatever key got here
        Task {
            saving?.cancel()
            (photos, played) = (nil, nil)
            await save()
            await perform(.starting, .starter, ["start"] + more + warned + ["--for-app"], before: before) { [self] message in
                switch message.art {
                case "running": work = .playing(since: .now)
                case "hang": wait(with: Notice(title: "Please restart your Mac", text: message.text ?? ""), now: message.now == true)
                case "end" where message.code != 0: wait(with: Notice(title: "The game did not end normally", text: message.text ?? ""))
                case "dropout": wait(with: Notice(title: "The graphics chip dropped out", text: message.text ?? ""))
                case "photos": photos = message.photo.map { Notice(title: message.title ?? "", text: message.text ?? "", photo: URL(filePath: $0)) }
                case "log": finish(message)
                default: break
                }
            }
            sayWhatWaits()
            waiting = nil
            if let log = packed {       // the core knows by now whether there is a ticket for it. Otherwise it opens
                packed = nil
                if let trouble, notice?.id == trouble.id { notice = nil }       // it stands there from now on
                if status?.popups?.list.first(where: { $0.log == log.name })?.ride != nil { played = log.name } else { openLog = log }
            }
            if notice == nil, openLog == nil { (notice, photos) = (photos, nil) }
        }
    }

    /// What went wrong is said on top of the log and nowhere else. Until the log is there it waits, but not for long: packing one takes some seconds,
    /// and nobody should miss that the Mac needs a restart. Without a log it is said when the session is over. `now`: before the Mac freezes.
    private func wait(with new: Notice, now: Bool = false) {
        if let waiting, notice?.id == waiting.id { notice = nil }       // the new one knows more
        waiting = new
        if now { return sayWhatWaits() }
        Task {
            try? await Task.sleep(for: .seconds(20))
            if waiting?.id == new.id { sayWhatWaits() }
        }
    }

    private func sayWhatWaits() {
        if let waiting, waiting.id != said { (notice, said) = (waiting, waiting.id) }
    }

    /// The log of this session is there, or an offer to save one. A ticket may come instead of the log, and that is known in a moment.
    private func finish(_ message: Message) {
        if let log = message.log {
            (packed, trouble, waiting) = (log, waiting, nil)
        } else {
            waiting?.unsaved = message.offer
            if notice?.id == waiting?.id { notice = waiting }
        }
    }

    func useSave(_ words: String...) {
        Task {
            do { _ = try await core?.ask(["saves"] + words + ["--json"], as: Status.Saves.self) } catch { show("The save was not changed", error) }
            await load()
        }
    }

    /// The one that is offered while nobody has played here yet, so there is nothing to ask. Every other way is in Import.swift.
    /// --play: if the Mac went off during the very first session, the core only finds its progress now, and the button still does what it says.
    func take(save path: String) {
        Task {
            do {
                let saves = try await core?.ask(["saves", "take", path, "--play", "--json"], as: Status.Saves.self)
                notice = Notice(title: "Your save is here", text: saves?.note ?? "")
            } catch { show("The save was not copied", error) }
            await load()
        }
    }

    // MARK: Shaders

    func prepareShaders(all: Bool) {
        Task {
            await perform(.shaders, .starter, ["shaders", all ? "all" : "warm", "--json"])
        }
    }

    // MARK: Session logs

    func saveLog(of session: String) {
        Task {
            do { openLog = try await core?.ask(["logs", "pack", session, "--json"], as: SessionLog.self) } catch { show("The log was not saved", error) }
            await load()
        }
    }

    func note(_ text: String, on log: SessionLog) async -> SessionLog? {
        do { return try await core?.ask(["logs", "note", log.path, "--text", text, "--json"], as: SessionLog.self) } catch {
            show("The note was not saved", error)
            return nil
        }
    }

    /// `issue`: a message to HybridMac about a log, filled in. It is only opened, and only the player can send it.
    struct Share: Decodable, Sendable { let issue: URL; let title: String; let log: SessionLog }

    /// It opens in the browser, and the file for it is copied. What the player has written goes into the message and into the log. Returns that log, as it is now.
    @discardableResult
    func send(_ text: String, on log: SessionLog) async -> SessionLog? {
        do {
            guard let message = try await core?.ask(["logs", "share", log.path, "--text=" + text, "--copied", "--json"], as: Share.self) else { return nil }
            for popup in status?.popups?.list ?? [] where popup.log == log.name { answered[popup.id] = .now }       // nobody has to ask about this session any more
            installer.outside.hand(message.log.url)
            installer.outside.browse(message.issue)
            return message.log
        } catch {
            show("The message was not made", error)
            return nil
        }
    }

    struct Report: Decodable, Sendable { let text, name, line: String; let link, issue: URL }

    /// The speed of a session in a few lines that others can compare. `issue` is a message to HybridMac and `link` MetalWatch's form, both
    /// filled in with them. Nothing is sent.
    func report(_ scene: String, _ what: String, on log: SessionLog) async -> Report? {
        do {
            let report = try await core?.ask(["logs", "report", log.path, "--scene", scene, "--text=" + what, "--json"], as: Report.self)
            for popup in status?.popups?.list ?? [] where popup.log == log.name { answered[popup.id] = .now }       // nobody has to ask about this session any more
            return report
        } catch {
            show("The benchmark was not made", error)
            return nil
        }
    }

    func upload(_ log: SessionLog) async -> String? {
        struct Answer: Decodable { let text: String }
        do { return try await core?.ask(["logs", "upload", log.path, "--json"], as: Answer.self).text } catch {
            show("The log was not uploaded", error)
            return nil
        }
    }

    func findOutAboutUploads() async {
        struct Answer: Decodable { let ok: Bool }
        uploads = (try? await core?.ask(["logs", "can-upload", "--json"], as: Answer.self).ok) ?? false
    }

    func deleteLogs() {
        struct Answer: Decodable { let ok: Bool }
        Task {
            do { _ = try await core?.ask(["logs", "delete", "--yes", "--json"], as: Answer.self) } catch { show("The logs were not deleted", error) }
            await load()
        }
    }

    // MARK: Updates

    func checkForUpdates() {
        Task {
            update = await answer(["--json", "check"])
            if update?.state == "new" { await load() }      // now there is a popup for it: what has changed, and whether this Mac needs it
        }
    }

    /// The same without a click, and without a word: nothing shows that it looks, or that it could not. Whether it is time for that at all is
    /// decided by the core. If there is something new it has a popup for it, and the card of the updates shows it too. Not while that popup is
    /// open: "Later" would put off what nobody has seen yet.
    func lookForUpdates() {
        guard status?.updates?.auto == true, status?.running == false, !busy, !checking, quiet == nil, popup?.id != "update",
              let (job, lines) = try? core?.run(.update, ["--json", "check", "--auto"]) else { return }
        quiet = (job, Task {
            var found: Message?
            for await message in lines where message.state != nil { found = message }
            quiet = nil
            guard let found, found.state != "quiet", !busy, !checking else { return }
            update = found.state == "new" ? found : nil
            await load()
        })
    }

    /// Two at once would be in each other's way in Git, and beside the game nothing else runs. So it makes room for everything somebody has clicked.
    func stopLooking() async {
        quiet?.job.stop()
        await quiet?.end.value
    }

    private func answer(_ words: [String]) async -> Message? {
        guard let core, !checking else { return nil }
        checking = true
        defer { checking = false }
        await stopLooking()
        do {
            var last: Message?
            for await message in try core.run(.update, words).1 where message.art != "exit" { last = message }
            return last
        } catch {
            show("The check did not work", error)
            return nil
        }
    }

    func install() { change(["--json", "install"]) }
    func use(version: String, agreed: Bool = false) { change(["--json", "switch", version] + (agreed ? ["--yes"] : [])) }

    /// It takes a moment to find the versions there are, so the core is only asked when somebody wants to see them.
    func chooseVersion() {
        guard let core, !checking else { return }
        checking = true
        Task {
            do { goingBack = try await core.ask(["--json", "versions"], as: Versions.self, of: .update) } catch { show("That did not work", error) }
            checking = false
        }
    }

    /// The window of that time says nothing about it, so this one does, before it makes room.
    func goBack(to version: String) {
        goingBack = nil
        change(["--json", "back", version]) { [self] in
            if newer != nil, justUpdated, let text = update?.text { notice = Notice(title: "You are back", text: text) }
        }
    }

    private func change(_ words: [String], then: @escaping () -> Void = {}) {
        Task {
            await perform(.updating, .update, words) { [self] message in
                switch message.art {
                case "confirm": switchTo = message
                case "question": question = message
                case "done": update = message
                default: break
                }
            }
            then()
        }
    }

    // MARK: Setup

    /// Checks this Mac and builds what is missing. The first time Installer does that.
    func runSetup() { setUp(["setup", "--json"], title: "Setup") }

    func choosePrivateFolder() {
        if let url = folder("Choose the private folder from your other Mac: nur-lokal, or a folder around it. It is copied, and nothing of yours is overwritten.") {
            use(privateFolder: url)
        }
    }

    func use(privateFolder url: URL) { setUp(["private", url.path, "--json"], title: "Private folder") }

    /// The FSR 4 runtime: from the WinMac on this Mac, or from a folder the user picks. It is copied, tested and built in.
    func addFSR4(asking: Bool) {
        if !asking {
            setUp(["fsr4", "--json"], title: "FSR 4")
        } else if let url = folder("Choose the FSR 4 runtime: a folder with src and build in it, a WinMac that has FSR 4, or the private folder of your other Mac. It is copied.") {
            setUp(["fsr4", url.path, "--json"], title: "FSR 4")
        }
    }

    /// What is missing of FSR 4 and AMD Redstone, from their makers. Setup says what, from where and how big, and asks.
    /// `again`: even if they are there
    func getAMD(again: Bool = false) { setUp(["amd"] + (again ? ["--again"] : []) + ["--json"], title: "FSR 4 and Redstone") }

    private func folder(_ message: String) -> URL? {
        let panel = NSOpenPanel()
        (panel.canChooseFiles, panel.canChooseDirectories) = (false, true)
        (panel.message, panel.prompt) = (message, "Choose")
        return panel.runModal() == .OK ? panel.url : nil
    }

    private func setUp(_ words: [String], title: String) {
        Task {
            await perform(.setup, .starter, words) { [self] message in
                switch message.art {
                case "question": question = message
                case "done": notice = Notice(title: title, text: message.text ?? "", setup: message.setup == true)
                default: break
                }
            }
            if messages.last?.art == "you" {        // it stopped at something only you can do
                notice = Notice(title: "Your turn", text: messages.filter { $0.art == "you" }.compactMap(\.text).joined(separator: "\n\n"))
            }
        }
    }

    // MARK: Running a command of the core

    private func perform(_ kind: Work, _ script: Core.Script, _ words: [String], before: Before? = nil, each: @escaping (Message) -> Void = { _ in }) async {
        guard let core, !busy, installer.page == .none else { return }
        (work, messages, progress, stopping) = (kind, [], nil, false)
        await stopLooking()
        if let before {
            let window = await room(never: before == .notAgain)
            if window != nil || stopping {         // it opens instead
                (work, popup) = (.none, stopping ? nil : window)
                return
            }
        }
        do {
            let (job, lines) = try core.run(script, words, more: kind == .setup ? ["WINMAC_HYBRID_WINDOW": "1"] : [:])
            self.job = job
            if stopping { job.stop() }
            for await message in lines where message.art != "exit" {
                if message.art == "progress" { progress = message } else if message.art != "question", message.text != nil { messages.append(message) }
                if message.art == "error" { notice = Notice(title: "That did not work", text: message.text ?? "") }
                each(message)
            }
        } catch { show("That did not work", error) }
        (job, question) = (nil, nil)
        await load()            // before the buttons work again, so that they already know what has changed
        if kind != .starting || messages.last?.must == true { await loadShaders() }     // a start that was refused for them: the core knew more than this window
        (work, progress) = (.none, nil)
    }

    func stop() {
        stopping = true
        job?.stop()
    }

    /// Before the app closes: what was stopped has ended, or 15 seconds are over.
    func quiet() async {
        for _ in 0..<150 where job != nil { try? await Task.sleep(for: .milliseconds(100)) }
    }

    func answer(_ yes: Bool) {
        question = nil
        job?.answer(yes)
    }

    func show(_ title: String, _ error: Error) { notice = Notice(title: title, text: error.localizedDescription) }
}
