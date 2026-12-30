// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The first start on a Mac that has nothing yet: one question, then every step until this project is built here.
// It looks at this Mac again and again and starts whatever can start now. So the order in which things arrive does not matter,
// and it goes on by itself after the app, the Mac or the network was off.
import AppKit
import Observation

@MainActor @Observable
final class Installer {
    enum Page { case none, looking, question, steps }
    /// The first four need the user, the others go by themselves.
    enum Step: String, CaseIterable { case tools, rosetta, homebrew, toolkit, files, setup, app }
    enum State: Equatable {
        case waiting                        // for another step
        case yours                          // for the user
        case working(since: Date)
        case done
        case failed(String)
        var isWorking: Bool { if case .working = self { true } else { false } }
        var isFailed: Bool { if case .failed = self { true } else { false } }
    }
    /// A part of Setup with a line of its own. Setup says which ones are left (`plan`).
    struct Part: Identifiable, Equatable { let id, text: String; var state = State.waiting }

    let outside: Outside
    private(set) var page = Page.none
    private(set) var states = Dictionary(uniqueKeysWithValues: Step.allCases.map { ($0, State.waiting) })
    private(set) var tools = Outside.Tools.missing
    private(set) var parts: [Part] = []
    private(set) var saying = ""                // Setup's last sentence
    private(set) var hint = ""                  // why a file is not the toolkit, or what macOS asks before it opens it
    private(set) var loaded = 0                 // bytes of Homebrew's package
    private(set) var found = ""                 // the name of the toolkit's file
    private(set) var free = 0.0                 // GB
    private(set) var stopped = false
    private(set) var question: Message?         // from Setup, about something the user has not agreed to yet
    private(set) var log: URL                   // of what went wrong last
    var openLog: LogFile?

    @ObservationIgnored private weak var starter: Starter?
    @ObservationIgnored private let list: [Download]
    @ObservationIgnored private var agreed: Agreed?
    @ObservationIgnored private var tasks: [Step: Task<Void, Never>] = [:]
    @ObservationIgnored private var loop: Task<Void, Never>?
    @ObservationIgnored private var job: Running?
    @ObservationIgnored private var seen = 0                        // how often Homebrew was there
    @ObservationIgnored private var sent: Set<String> = []          // files Setup knows: the user's choice, handed over
    @ObservationIgnored private var refused: Set<String> = []       // names in Downloads that Setup did not take,
    @ObservationIgnored private var reason = ""                     // and why the last one
    @ObservationIgnored private var awake: (any NSObjectProtocol)?

    init(_ outside: Outside = Outside(), list: [Download] = Download.list()) {
        (self.outside, self.list, log) = (outside, list, outside.log)
    }

    /// For pictures of its pages (pruefen/Picture.swift).
    convenience init(page: Page, yours: [Step] = [], working: [Step] = [], done: [Step] = [], failed: [Step: String] = [:], parts: [Part] = [], saying: String = "", hint: String = "",
                     loaded: Int = 0, free: Double = 214, stopped: Bool = false, waits: Bool = false, tools: Outside.Tools = .missing, outside: Outside = Outside()) {
        self.init(outside)
        waitsForToolkit = waits
        (self.page, self.parts, self.saying, self.hint, self.loaded, self.free, self.stopped, self.tools) = (page, parts, saying, hint, loaded, free, stopped, tools)
        for step in yours { states[step] = .yours }
        for step in working { states[step] = .working(since: .now - 42) }
        for step in done { states[step] = .done }
        for (step, why) in failed { states[step] = .failed(why) }
    }

    var working: Bool { states.values.contains(where: \.isWorking) }
    /// Does it get on without the user? Setup may work and still wait for the toolkit.
    var goesOn: Bool { working && !waitsForToolkit }
    private var waitsForToolkit = false
    func done(_ step: Step) -> Bool { states[step] == .done }
    private func idle(_ step: Step) -> Bool { tasks[step] == nil && !done(step) && states[step]?.isFailed != true }

    // MARK: The question

    /// Everything that will be loaded here, as far as it is known before anything is loaded. The toolkit is not in it: only the user can load that.
    var downloads: [Download] {
        var all: [Download] = []
        if !done(.tools) { all.append(Download(id: "tools", was: "Apple's Command Line Tools", woher: "Apple", mb: 1347, kurz: "Apple's developer tools", platte: true)) }
        if !done(.rosetta) { all.append(Download(id: "rosetta", was: "Rosetta", woher: "Apple", mb: 0.5, kurz: "Rosetta", platte: true)) }
        if !done(.homebrew) { all.append(Download(id: "homebrew", was: "Homebrew", woher: "github.com/Homebrew", mb: Double(Outside.packageBytes) / 1e6, kurz: "Homebrew")) }
        if !done(.files) { all.append(Download(id: "files", was: "HybridMac", woher: "github.com/TheHandsomeShr3k", mb: 7, kurz: "HybridMac")) }
        return all + list
    }
    var space: Double { Outside.space + (done(.tools) ? 0 : 2) }
    var hasSpace: Bool { free >= space }
    /// Setup would say the same, but only after everything before it was loaded.
    var newEnough: Bool { outside.macOS >= Outside.needed }

    /// Nothing is loaded, written or opened before this.
    func agree() {
        guard page == .question, hasSpace, newEnough else { return }
        let all = downloads
        change { $0.yes = true; $0.downloads = Dictionary(all.map { ($0.id, $0.mb) }) { $1 } }
        page = .steps
        outside.note("Agreed to: \(all.map { "\($0.was), \($0.size)" }.joined(separator: "; "))")
        if tools == .missing { press(.tools) }
        next()
    }

    private func change(_ how: (inout Agreed) -> Void) {
        var new = agreed ?? Agreed()
        how(&new)
        agreed = new
        new.write(outside)
    }

    // MARK: Going on

    /// Shows its page until everything is there. `starter` gets the files as soon as they are loaded.
    func begin(for starter: Starter) {
        guard loop == nil else { return }
        page = .looking
        self.starter = starter
        agreed = Agreed.read(outside)
        loop = Task {
            await see()
            if tools != .missing, done(.files), await starter.isSetUp() { for step in Step.allCases where step != .app { states[step] = .done } }
            page = newEnough && agreed?.yes == true || done(.setup) ? .steps : .question      // someone may have agreed in an earlier version, on an older macOS
            while !Task.isCancelled {
                next()
                try? await Task.sleep(for: outside.pause)
                await see()
            }
        }
    }

    /// One look at this Mac. What is there gets its check mark, in whatever way it came.
    private func see() async {
        free = outside.freeGB
        if !done(.tools) {
            tools = await outside.tools()
            states[.tools] = tools == .ready ? .done : .yours
        }
        if outside.hasRosetta { states[.rosetta] = .done } else if idle(.rosetta) { states[.rosetta] = .yours }
        if !done(.homebrew) { await seeHomebrew() }
        if !done(.files), let core = starter?.core, Core.isIn(core.repo) { states[.files] = .done }
        if !done(.toolkit) { await seeToolkit() }
    }

    private func seeHomebrew() async {
        guard outside.hasHomebrew else { seen = 0; return }
        // One that was here before is taken at once. While it is being installed, it is there before it is complete.
        var complete = page == .looking && !outside.exists(outside.packageFile)
        seen += 1
        if !complete { complete = await outside.packageIsThrough() }
        guard complete || seen > 15 else { return }
        tasks[.homebrew]?.cancel()
        states[.homebrew] = .done
        outside.deletePackage()
    }

    /// The file chosen by hand, until Setup has it
    private var chosen: String? { agreed?.toolkit.flatMap { !sent.contains($0) && outside.exists(URL(filePath: $0)) ? $0 : nil } }

    private func seeToolkit() async {
        if outside.hasToolkit { states[.toolkit] = .done; return }
        if let chosen {
            (states[.toolkit], found) = (.done, URL(filePath: chosen).lastPathComponent)
            return
        }
        states[.toolkit] = .yours
        guard agreed?.looks == true, !waitsForToolkit else { return }       // then Setup looks itself, and into the file too
        let outside = outside, refused = refused
        switch await Task.detached(operation: { Result { try outside.toolkitFile(except: refused) } }).value {
        case .success(let file?): if !waitsForToolkit { (states[.toolkit], found, hint) = (.done, file.lastPathComponent, "") }
        case .success: hint = reason
        case .failure: hint = "macOS does not let HybridMac look into Downloads. Choose the file with the button."
        }
    }

    /// Starts everything that can start now.
    private func next() {
        guard page == .steps, !stopped else { return }
        if idle(.homebrew), states[.homebrew] != .yours { begin(.homebrew, then: .yours) { try await self.loadHomebrew() } }
        if done(.tools), idle(.files) { begin(.files) { try await self.loadFiles() } }
        if [.tools, .rosetta, .homebrew, .files].allSatisfy(done), idle(.setup) { begin(.setup) { try await self.setUp() } }
        if done(.setup), idle(.app) { begin(.app) { try await self.handOver() } }
        keepAwake()
    }

    private func begin(_ step: Step, then: State = .done, _ work: @escaping () async throws -> Void) {
        states[step] = .working(since: .now)
        tasks[step] = Task {
            var state = then
            do { try await work() } catch is CancellationError { state = .waiting } catch {
                state = .failed(error.localizedDescription)
                outside.note("\(step.rawValue): \(error.localizedDescription)")
            }
            tasks[step] = nil
            if !done(step) { states[step] = stopped && state != .done ? .waiting : state }
            keepAwake()
            if state != .done, state != .waiting { NSApp?.requestUserAttention(.informationalRequest) }     // the icon jumps once, if this app is not in front
        }
    }

    /// The Mac does not fall asleep in the middle. That ends by itself when there is nothing to do, and changes no setting.
    private func keepAwake() {
        if goesOn, awake == nil { awake = ProcessInfo.processInfo.beginActivity(options: .userInitiated, reason: "Installing HybridMac") }
        if !goesOn, let now = awake { ProcessInfo.processInfo.endActivity(now); awake = nil }
    }

    // MARK: Buttons

    /// The button of a step that waits for the user.
    func press(_ step: Step) {
        switch step {
        case .tools: if tools == .old { openSoftwareUpdate() } else { Task { _ = await outside.run(.xcodeSelect, ["--install"]) } }
        case .rosetta: begin(.rosetta) { try await self.installRosetta() }
        case .homebrew: begin(.homebrew, then: .yours) { try await self.openHomebrew() }
        case .toolkit:
            change { $0.looks = true }
            Task {
                await seeToolkit()              // here macOS may ask for Downloads, and perhaps the file is there already
                if !done(.toolkit) { _ = await outside.run(.open, [Outside.toolkitPage]) }
            }
        default: break
        }
    }

    func openSoftwareUpdate() { Task { _ = await outside.run(.open, [Outside.updatePage]) } }

    func again(_ step: Step) {
        guard states[step]?.isFailed == true else { return }
        (states[step], stopped, log) = (.waiting, false, outside.log)
        next()
    }

    /// A file or folder the user has picked. Setup has the last word on it.
    func choose(toolkit file: URL) {
        change { $0.toolkit = file.path }
        (states[.toolkit], found, hint) = (.done, file.lastPathComponent, "")
        if waitsForToolkit { send(file.path) } else { sent.remove(file.path) }
    }

    private func send(_ file: String) {
        sent.insert(file)
        job?.send(file)
    }

    func chooseToolkit() {
        let panel = NSOpenPanel()
        panel.message = "Choose the file from Apple, Game_Porting_Toolkit_….dmg."
        panel.prompt = "Choose"
        panel.directoryURL = outside.home.appending(path: "Downloads")
        if panel.runModal() == .OK, let url = panel.url { choose(toolkit: url) }
    }

    func answer(_ yes: Bool) {
        if yes, let more = question?.posten { change { for load in more { $0.downloads[load.id] = load.mb } } }
        question = nil
        job?.answer(yes)
    }

    /// Everything stops cleanly. What is finished stays, and `go` or the next start goes on from there.
    func stop() {
        stopped = true
        for (step, task) in tasks where step != .setup { task.cancel() }
        job?.stop()
    }

    func go() {
        stopped = false
        next()
    }

    /// Before the app closes: everything has ended, or 15 seconds are over.
    func quiet() async {
        for _ in 0..<150 where !tasks.isEmpty { try? await Task.sleep(for: .milliseconds(100)) }
    }

    // MARK: The steps

    private func installRosetta() async throws {
        let answer = await outside.run(.softwareupdate, ["--install-rosetta", "--agree-to-license"])
        try Task.checkCancellation()
        guard outside.hasRosetta else { throw Trouble(text: answer.code == 0 ? "macOS did not install Rosetta." : "Rosetta could not be installed. Is this Mac online?") }
    }

    /// Loads the package until its signature is right. A piece from an earlier try may belong to an older version, so then it is loaded once more.
    private func loadHomebrew() async throws {
        while true {
            let pieced = outside.exists(outside.packageFile) ? true : try await outside.loadPackage { self.loaded = $0 }
            if await outside.packageIsGood() { return }
            try Task.checkCancellation()
            outside.deletePackage()
            loaded = 0
            if !pieced { throw Trouble(text: "The file from Homebrew is not signed by its makers. It was not opened, and is deleted. Please try again later.") }
        }
    }

    private func openHomebrew() async throws {
        try await loadHomebrew()                // checked once more, right before it opens
        guard await outside.openPackage() else { throw Trouble(text: "Apple's Installer did not open.") }
    }

    private func loadFiles() async throws {
        let folder = try await outside.loadFiles()
        change { $0.folder = folder.path }
        starter?.found(Core(repo: folder))
    }

    private func setUp() async throws {
        guard let core = starter?.core else { throw Trouble(text: "The files of HybridMac are missing.") }
        let (job, lines) = try core.run(.starter, ["setup", "--json"], more: ["WINMAC_HYBRID_WINDOW": "1"])
        self.job = job
        (parts, saying) = ([], "Looking at this Mac…")
        defer { (self.job, question, waitsForToolkit, saying) = (nil, nil, false, "") }
        if stopped { job.stop() }
        var trouble: Message?, own: [String] = [], code = 1
        for await message in lines {
            if message.art == "exit" { code = message.code ?? 1 } else { outside.note("Setup: \(message.art): \(message.text ?? "")") }
            switch message.art {
            case "plan": parts = (message.teile ?? []).map { Part(id: $0.id, text: $0.text) }
            case "step": now(message.teil, message.text ?? "")
            case "waiting": wait(message.text ?? "")
            case "question": ask(message)
            case "you" where message.version == "gptk": break       // the toolkit has a line of its own
            case "you" where message.version == "dmg": (states[.toolkit], hint) = (.yours, message.text ?? "")
            case "you": own.append(message.text ?? "")
            case "note" where message.version == "gptk": refuse(message)
            case "error": trouble = message
            case "note", "text": if let text = message.text, !waitsForToolkit { saying = text }
            default: break
            }
        }
        if code == 0 {
            for part in parts.indices { parts[part].state = .done }
            states[.toolkit] = .done
            if !own.isEmpty { change { $0.notes = own } }
            if Core.noted != nil { await starter?.load() }
            return
        }
        let part = parts.first(where: \.state.isWorking)?.text ?? "This step"
        for part in parts.indices where parts[part].state != .done { parts[part].state = .waiting }
        if code == 3 || stopped { throw CancellationError() }
        // Setup's own words name programs and codes when one of them fails. Here one sentence is enough, the rest is behind "Show log".
        var why = own.isEmpty ? trouble?.text ?? "Setup ended unexpectedly." : own.joined(separator: " ")
        if let file = trouble?.protokoll { (log, why) = (URL(filePath: file), "\(part) did not work. If this Mac was offline, just try again.") }
        throw Trouble(text: why)
    }

    private func now(_ part: String?, _ text: String) {
        (waitsForToolkit, saying) = (false, text)
        if part == "gptk" { (states[.toolkit], hint, reason) = (.done, "", "") }
        for i in parts.indices {
            if parts[i].id != part { if parts[i].state.isWorking { parts[i].state = .done } } else if !parts[i].state.isWorking { parts[i].state = .working(since: .now) }
        }
        keepAwake()
    }

    /// A file in Downloads was only called like the toolkit.
    private func refuse(_ message: Message) {
        if let file = message.datei { refused.insert(file) }
        reason = message.text ?? ""
        if chosen == nil { (states[.toolkit], hint) = (.yours, reason) }
    }

    /// Setup has done everything it can do without the toolkit. Its sentence says why it did not take a file.
    private func wait(_ text: String) {
        now(nil, text)
        waitsForToolkit = true
        if let chosen {
            send(chosen)                        // only once: if it is not the right one, Setup says so
        } else {
            (states[.toolkit], hint) = (.yours, text)
        }
        keepAwake()
    }

    /// What the user has seen on the first page is not asked again.
    private func ask(_ message: Message) {
        if let list = message.posten, agreed?.covers(list) == true { job?.answer(true) } else {
            question = message
            NSApp?.requestUserAttention(.informationalRequest)
        }
    }

    /// The app that was built here takes over. One that was downloaded only installs.
    private func handOver() async throws {
        guard let core = starter?.core else { throw Trouble(text: "The files of HybridMac are missing.") }
        let place = try await outside.buildApp(core.repo)
        change { ($0.yes, $0.downloads, $0.toolkit) = (false, [:], nil) }
        if Core.noted != nil, Outside.same(Bundle.main.bundleURL, place) {
            page = .none
            await starter?.installed()
        } else {
            guard await outside.openApp(place) else { throw Trouble(text: "HybridMac is ready in \(place.deletingLastPathComponent().path). Please open it there.") }
            tasks[.app] = nil
            outside.quit()
        }
        loop?.cancel()
        loop = nil
    }
}

/// Closing the app during the installation or while it makes the shaders: what is working ends cleanly first. It goes on from there next time.
@MainActor final class Closing: NSObject, NSApplicationDelegate {
    var installer: Installer?
    var starter: Starter?

    /// Before the first window is there, so nobody sees it turn
    func applicationWillFinishLaunching(_ note: Notification) { Daylight.show(Outside().kept(Daylight.key)) }

    func applicationShouldTerminate(_ app: NSApplication) -> NSApplication.TerminateReply {
        let installs = installer?.working == true, shaders = starter?.work == .shaders
        guard installs || shaders else { return .terminateNow }
        if installs { installer?.stop() }
        if shaders { starter?.stop() }
        Task {
            if installs { await installer?.quiet() }
            if shaders { await starter?.quiet() }
            app.reply(toApplicationShouldTerminate: true)
        }
        return .terminateLater
    }
}

struct LogFile: Identifiable { let url: URL; var id: URL { url } }
