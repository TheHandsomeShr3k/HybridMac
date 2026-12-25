// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// Everything the window shows and does. Each action is one call of the core, nothing here knows a switch or a rule.
import AppKit
import Observation
import UniformTypeIdentifiers

@MainActor @Observable
final class Starter {
    enum Work: Equatable { case none, starting, playing(since: Date), shaders, updating, setup }
    struct Notice: Identifiable { let id = UUID(); let title, text: String; var unsaved: String?; var setup = false }

    let core: Core?
    private(set) var status: Status?
    private(set) var shaders: Shaders?
    private(set) var work = Work.none
    private(set) var messages: [Message] = []       // of the current or last session, update or shader run
    private(set) var progress: Message?
    private(set) var stopping = false
    private(set) var update: Message?               // answers of the two update checks
    private(set) var checking = false
    private(set) var uploads = false                // may logs go to the own private repo?
    var openLog: SessionLog?
    var notice: Notice?
    var newSave: String?                            // a copied save, while the next start still goes on with the last session
    var switchTo: Message?                          // a built version that waits for a yes
    var question: Message?                          // waits for a yes, mostly about a download

    private var pending: [String: Setting] = [:]    // changed here, not yet confirmed by the core
    private var saving: Task<Void, Never>?
    private var job: Running?

    init(core: Core?) { self.core = core }

    /// For pictures of the window in every state (pruefen/Picture.swift).
    init(status: Status, shaders: Shaders?, work: Work = .none, messages: [Message] = [], progress: Message? = nil, update: Message? = nil) {
        core = nil
        (self.status, self.shaders, self.work, self.messages, self.progress, self.update) = (status, shaders, work, messages, progress, update)
    }

    var busy: Bool { work != .none }

    // MARK: Settings

    func value(_ option: Status.Option) -> Setting { pending[option.id] ?? option.value }

    func set(_ option: String, to value: Setting) {
        guard pending[option] ?? status?.option(option)?.value != value else { return }
        pending[option] = value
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

    /// The first thing the window does.
    func open() async {
        if let app = await core?.settled() {
            let how = NSWorkspace.OpenConfiguration()
            how.createsNewApplicationInstance = true        // the same app from another place, not this window again
            how.arguments = [Self.moved]
            if (try? await NSWorkspace.shared.openApplication(at: app, configuration: how)) != nil { return NSApp.terminate(nil) }
        }
        await load()
        welcome(CommandLine.arguments)
    }

    func load(_ more: [String] = []) async {
        guard let core else { return }
        do {
            status = try await core.ask(["state", "--json"] + more, as: Status.self)
        } catch {
            show("HybridMac cannot read its settings", error)
        }
    }

    func loadShaders() async {
        guard let core else { return }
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

    func play() { start([]) }

    /// Its save and its settings come with HybridMac. Yours are not touched.
    func play(benchmark console: String) { start(["--benchmark", console]) }

    private func start(_ more: [String]) {
        Task {
            saving?.cancel()
            await save()
            await perform(.starting, .starter, ["start"] + more + ["--for-app"]) { [self] message in
                switch message.art {
                case "running": work = .playing(since: .now)
                case "hang": notice = Notice(title: "Please restart your Mac", text: message.text ?? "")
                case "end" where message.code != 0: notice = Notice(title: "The game did not end normally", text: message.text ?? "")
                case "log":
                    openLog = message.log ?? openLog
                    if let offer = message.offer, notice != nil { notice?.unsaved = offer }
                default: break
                }
            }
        }
    }

    func useSave(_ words: String...) {
        Task {
            do { _ = try await core?.ask(["saves"] + words + ["--json"], as: Status.Saves.self) } catch { show("The save was not changed", error) }
            await load()
        }
    }

    func chooseSave() {
        if let url = folder("Choose the folder of a save, the folder of a WinMac you have played with, or the folder Saves of another HybridMac. It is only read, and copied.") {
            take(save: url.path)
        }
    }

    /// The core copies it. Whoever has already played here keeps that session, unless the answer is yes.
    func take(save path: String) {
        Task {
            do {
                let saves = try await core?.ask(["saves", "take", path, "--json"], as: Status.Saves.self)
                if saves?.kind == "session" { newSave = saves?.note } else { notice = Notice(title: "Your save is here", text: saves?.note ?? "") }
            } catch { show("The save was not copied", error) }
            await load()
        }
    }

    // MARK: Shaders

    func prepareShaders(all: Bool) {
        Task {
            await perform(.shaders, .starter, ["shaders", all ? "all" : "warm", "--json"])
            await loadShaders()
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

    struct Report: Decodable, Sendable { let text, name, line: String; let link, issue: URL; let attach: Bool }

    /// The speed of a session in a few lines that others can compare. `issue` is a message to HybridMac and `link` MetalWatch's form, both
    /// filled in with them. Nothing is sent. `attach`: the log belongs into the message, as after the built-in benchmark.
    func report(_ scene: String, _ what: String, on log: SessionLog) async -> Report? {
        do { return try await core?.ask(["logs", "report", log.path, "--scene", scene, "--text=" + what, "--json"], as: Report.self) } catch {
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

    func checkForUpdates() { Task { update = await answer(["--json", "check"]) } }

    private func answer(_ words: [String]) async -> Message? {
        guard let core, !checking else { return nil }
        checking = true
        defer { checking = false }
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
    func goBack() { change(["--json", "back"]) }

    private func change(_ words: [String]) {
        Task {
            await perform(.updating, .update, words) { [self] message in
                switch message.art {
                case "confirm": switchTo = message
                case "question": question = message
                case "done": update = message
                default: break
                }
            }
            await loadShaders()
        }
    }

    // MARK: Setup

    /// The first setup asks and waits in Terminal. Later everything happens here.
    func openSetup() { if let core { NSWorkspace.shared.open(core.repo.appending(path: "tools/starter/Setup.command")) } }

    func runSetup() { if status?.setup.done == true { setUp(["setup", "--json"], title: "Setup") } else { openSetup() } }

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
            await loadShaders()
        }
    }

    // MARK: Running a command of the core

    private func perform(_ kind: Work, _ script: Core.Script, _ words: [String], each: @escaping (Message) -> Void = { _ in }) async {
        guard let core, !busy else { return }
        (work, messages, progress, stopping) = (kind, [], nil, false)
        do {
            let (job, lines) = try core.run(script, words)
            self.job = job
            for await message in lines where message.art != "exit" {
                if message.art == "progress" { progress = message } else if message.art != "question", message.text != nil { messages.append(message) }
                if message.art == "error" { notice = Notice(title: "That did not work", text: message.text ?? "") }
                each(message)
            }
        } catch { show("That did not work", error) }
        (job, question) = (nil, nil)
        await load()            // before the buttons work again, so that they already know what has changed
        (work, progress) = (.none, nil)
    }

    func stop() {
        stopping = true
        job?.stop()
    }

    func answer(_ yes: Bool) {
        question = nil
        job?.answer(yes)
    }

    func show(_ title: String, _ error: Error) { notice = Notice(title: title, text: error.localizedDescription) }
}
