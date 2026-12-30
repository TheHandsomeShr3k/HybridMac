// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// What the installation touches outside of this app: programs of macOS, Homebrew's package, a few folders. All of it is here, so that the tests
// can put stand-ins in its place (pruefen/test_erststart.py): there nothing is loaded, installed or opened.
import AppKit

struct Outside: Sendable {
    enum Program: String {
        case xcodeSelect = "/usr/bin/xcode-select", xcrun = "/usr/bin/xcrun", softwareupdate = "/usr/sbin/softwareupdate", pkgutil = "/usr/sbin/pkgutil"
        case curl = "/usr/bin/curl", git = "/usr/bin/git", open = "/usr/bin/open", zsh = "/bin/zsh"
    }
    struct Answer: Sendable { let code: Int32; let text: String }

    var home = URL(filePath: NSHomeDirectory())
    var applications = URL(filePath: "/Applications")
    var programs: URL?                                      // tests: a folder with stand-ins. Then nothing real is ever started
    var brew = URL(filePath: "/opt/homebrew/bin/brew")
    var rosetta = URL(filePath: "/Library/Apple/usr/libexec/oah/libRosettaRuntime")
    var source = "https://github.com/TheHandsomeShr3k/HybridMac"
    var package = URL(string: "https://github.com/Homebrew/brew/releases/latest/download/Homebrew.pkg")!
    var free: (@Sendable () -> Double)?                     // tests: so many GB
    var macOS = ProcessInfo.processInfo.operatingSystemVersion.majorVersion
    var pause = Duration.seconds(2)                         // between two looks
    /// From the run loop, never from inside a task: there the app would wait for `Closing`, and `Closing` for the end of that task.
    var quit: @MainActor @Sendable () -> Void = { RunLoop.main.perform { MainActor.assumeIsolated { NSApp.terminate(nil) } } }

    var leave: @MainActor @Sendable (Set<String>) async -> Set<String> = { await Outside.leave($0) }        // quits other apps that somebody has picked for it (Memory.swift)
    var browse: @MainActor @Sendable (URL) -> Void = { NSWorkspace.shared.open($0) }       // a page in the browser
    /// A file for that page: ⌘V puts it there, and from Finder it can be dragged there, if the browser does not take it that way
    var hand: @MainActor @Sendable (URL) -> Void = { file in
        NSPasteboard.general.clearContents()
        NSPasteboard.general.writeObjects([file as NSURL])
        NSWorkspace.shared.activateFileViewerSelecting([file])
    }

    /// What only the window remembers, in its settings of macOS: whether it is light or dark (Daylight)
    var kept: @Sendable (String) -> String? = { UserDefaults.standard.string(forKey: $0) }
    var keep: @Sendable (String, String?) -> Void = { UserDefaults.standard.set($1, forKey: $0) }

    static let packageBytes = 162_525_532                   // of Homebrew 7.0.22, only for the progress
    static let team = "927JGANW46"                          // whose signature Homebrew's package has to carry
    // The same as in tools/einrichten/einrichten.py, compared by pruefen/test_erststart.py
    static let sdk = 26
    static let needed = 27                                  // macOS, for the Hybrid (geraet.py)
    static let space = 20.0                                 // GB
    static let toolkitPage = "https://developer.apple.com/games/game-porting-toolkit/"
    static let licencePage = "https://www.apple.com/legal/sla/"
    static let updatePage = "x-apple.systempreferences:com.apple.Software-Update-Settings.extension"
    static let guidePage = "https://github.com/TheHandsomeShr3k/HybridMac/blob/main/GUIDE.md"

    /// The folder of Setup and the starter
    var support: URL { home.appending(path: "Library/Application Support/WinMac-Hybrid") }
    var log: URL { support.appending(path: "protokolle/installation.log") }
    var packageFile: URL { home.appending(path: "Library/Caches/winmac-hybrid/Homebrew.pkg") }

    // MARK: Programs

    /// Runs a program to its end. When the task is stopped, the program is too. What it says goes into the log of the installation.
    func run(_ program: Program, _ words: [String], more: [String: String] = [:], quiet: Bool = false) async -> Answer {
        let real = URL(filePath: program.rawValue), process = Process(), pipe = Pipe()
        process.executableURL = programs?.appending(path: real.lastPathComponent) ?? real
        process.arguments = words
        process.environment = ProcessInfo.processInfo.environment.merging(more) { $1 }
        process.standardInput = FileHandle.nullDevice
        process.standardOutput = pipe
        process.standardError = pipe
        let child = Child(process)
        let answer = await withTaskCancellationHandler {
            await withCheckedContinuation { done in
                DispatchQueue.global(qos: .userInitiated).async {
                    guard let text = child.run({ pipe.fileHandleForReading.readDataToEndOfFile() }) else { return done.resume(returning: Answer(code: 127, text: "")) }
                    done.resume(returning: Answer(code: child.code, text: String(decoding: text, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)))
                }
            }
        } onCancel: { child.stop() }
        if !quiet { note("\(real.lastPathComponent) \(words.joined(separator: " ")): code \(answer.code)\n\(answer.text)") }
        return answer
    }

    /// Foundation's own `Process` is not marked for several threads. This one can be stopped before, while and after it runs.
    private final class Child: @unchecked Sendable {
        private let process: Process, lock = NSLock()
        private var stopped = false, started = false
        init(_ process: Process) { self.process = process }

        func run(_ read: () -> Data) -> Data? {
            lock.lock()
            if !stopped { started = (try? process.run()) != nil }
            lock.unlock()
            guard started else { return nil }
            let text = read()
            process.waitUntilExit()
            return text
        }
        var code: Int32 { process.terminationStatus }
        func stop() {
            lock.lock()
            defer { lock.unlock() }
            stopped = true
            if started, process.isRunning { process.terminate() }
        }
    }

    func note(_ text: String) {
        try? FileManager.default.createDirectory(at: log.deletingLastPathComponent(), withIntermediateDirectories: true)
        if !FileManager.default.fileExists(atPath: log.path) { FileManager.default.createFile(atPath: log.path, contents: nil) }
        guard let file = try? FileHandle(forWritingTo: log) else { return }
        defer { try? file.close() }
        _ = try? file.seekToEnd()
        try? file.write(contentsOf: Data("\(Date.now.formatted(.iso8601)) \(text.trimmingCharacters(in: .whitespacesAndNewlines))\n".utf8))
    }

    // MARK: Is it there?

    func exists(_ url: URL) -> Bool { FileManager.default.fileExists(atPath: url.path) }

    /// Apple's developer tools. This only asks xcode-select and looks: without them, git and python3 are empty shells that open a window of macOS.
    func toolsAreThere() async -> Bool {
        let answer = await run(.xcodeSelect, ["-p"], quiet: true)
        return answer.code == 0 && ["git", "python3"].allSatisfy { FileManager.default.isExecutableFile(atPath: "\(answer.text)/usr/bin/\($0)") }
    }

    enum Tools { case missing, licence, old, ready }

    /// Are they complete, new enough and allowed? While Apple's installer still works, there is no SDK yet, and they count as missing.
    func tools() async -> Tools {
        guard await toolsAreThere() else { return .missing }
        let answer = await run(.xcrun, ["--sdk", "macosx", "--show-sdk-version"], quiet: true)
        if answer.text.localizedCaseInsensitiveContains("license") { return .licence }
        guard answer.code == 0, let version = answer.text.split(separator: ".").first.flatMap({ Int($0) }) else { return .missing }
        return version < Self.sdk ? .old : .ready
    }

    var hasHomebrew: Bool { FileManager.default.isExecutableFile(atPath: brew.path) }
    /// Apple's Installer writes this down when Homebrew's package is through with everything, also with its own last steps.
    func packageIsThrough() async -> Bool { await run(.pkgutil, ["--pkg-info", "sh.brew.homebrew"], quiet: true).code == 0 }
    var hasRosetta: Bool { exists(rosetta) }
    /// Setup has taken it over already. An older one without all its parts does not count (GPTK_TEILE in tools/einrichten/einrichten.py): Setup asks for another
    var hasToolkit: Bool { ["D3DMetal", "CrossArchitecture"].allSatisfy { exists(support.appending(path: "apple/gptk/lib/external/\($0).framework")) } }

    var freeGB: Double {
        free?() ?? Double((try? URL(filePath: home.path).resourceValues(forKeys: [.volumeAvailableCapacityKey]).volumeAvailableCapacity) ?? 0) / 1e9
    }

    /// A completely loaded file in Downloads that is called like Apple's toolkit, the newest first. Setup has the same names (GPTK_NAME in
    /// tools/einrichten/einrichten.py) and looks inside later. The first look can take long: macOS asks whether this app may.
    func toolkitFile(except refused: Set<String> = []) throws -> URL? {
        let folder = home.appending(path: "Downloads")
        let names = Set(try FileManager.default.contentsOfDirectory(atPath: folder.path))
        let good = names.filter { name in
            name.wholeMatch(of: /(?:game.?porting.?toolkit|evaluation.environment|gptk).*\.dmg/.ignoresCase()) != nil
                && !refused.contains(name) && !["download", "crdownload", "part", "partial"].contains { names.contains("\(name).\($0)") }
        }
        return good.compactMap { name -> (url: URL, day: Date)? in
            let url = folder.appending(path: name)
            guard let values = try? url.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey, .contentModificationDateKey]),
                  values.isRegularFile == true, values.fileSize ?? 0 > 0 else { return nil }
            return (url, values.contentModificationDate ?? .distantPast)
        }
        .max { $0.day < $1.day }?.url
    }

    // MARK: Homebrew's package

    /// Loads it, or goes on where an earlier attempt stopped. `heard` learns how many bytes are there. Returns whether there was an earlier piece.
    func loadPackage(heard: @escaping @MainActor (Int) -> Void) async throws -> Bool {
        let part = packageFile.appendingPathExtension("part"), files = FileManager.default
        @Sendable func size() -> Int { (try? FileManager.default.attributesOfItem(atPath: part.path)[.size] as? Int) ?? 0 }
        try files.createDirectory(at: part.deletingLastPathComponent(), withIntermediateDirectories: true)
        var old = size()
        while true {
            let watch = Task { @MainActor in
                while !Task.isCancelled {
                    heard(size())
                    try? await Task.sleep(for: .milliseconds(300))
                }
            }
            let answer = await run(.curl, ["--fail", "--silent", "--show-error", "--location", "--proto", "=\(package.scheme ?? "https")", "--connect-timeout", "20",
                                           "--speed-limit", "1000", "--speed-time", "60", "--retry", "3", "--max-filesize", "2000000000", "--continue-at", "-",
                                           "--output", part.path, package.absoluteString])
            watch.cancel()
            try Task.checkCancellation()
            if answer.code == 0 { break }
            if old > 0, [22, 33, 36].contains(answer.code) {     // the server does not go on with this piece: once more from the start
                try? files.removeItem(at: part)
                old = 0
                continue
            }
            throw Trouble(text: answer.code == 23 ? "The file could not be written. Is the disk full?" : "The download stopped. Is this Mac online?")
        }
        try? files.removeItem(at: packageFile)
        try files.moveItem(at: part, to: packageFile)
        return old > 0
    }

    func deletePackage() { for file in [packageFile, packageFile.appendingPathExtension("part")] { try? FileManager.default.removeItem(at: file) } }

    /// Is this file signed by the makers of Homebrew, and unchanged? Apple's own pkgutil checks it. Nothing else is ever opened.
    func packageIsGood() async -> Bool {
        guard exists(packageFile) else { return false }
        let answer = await run(.pkgutil, ["--check-signature", packageFile.path])
        let lines = answer.text.split(separator: "\n").map { $0.trimmingCharacters(in: .whitespaces) }
        let first = lines.first { $0.hasPrefix("1. ") } ?? ""
        return answer.code == 0 && lines.contains("Status: signed by a developer certificate issued by Apple for distribution")
            && first.hasPrefix("1. Developer ID Installer: ") && first.hasSuffix(" (\(Self.team))")
    }

    /// Opens it in Apple's Installer. It is marked as a download before, like every file from a browser, so macOS checks it once more itself.
    func openPackage() async -> Bool {
        var file = packageFile, values = URLResourceValues()
        values.quarantineProperties = [kLSQuarantineTypeKey as String: kLSQuarantineTypeOtherDownload as String, kLSQuarantineAgentNameKey as String: "HybridMac",
                                       kLSQuarantineDataURLKey as String: package]
        try? file.setResourceValues(values)
        return await run(.open, [packageFile.path]).code == 0
    }

    // MARK: This project

    /// Where it goes: WinMac-Hybrid in the home folder, or the next free name when something else is there. That stays as it is.
    var folder: URL {
        let names = ["WinMac-Hybrid"] + (2...99).map { "WinMac-Hybrid-\($0)" }
        return names.map { home.appending(path: $0) }.first { Core.isIn($0) || (try? FileManager.default.attributesOfItem(atPath: $0.path)) == nil }
            ?? home.appending(path: "WinMac-Hybrid")
    }

    /// Loads it. It gets its name only when it is complete, so there is never half of it.
    func loadFiles() async throws -> URL {
        let folder = folder, files = FileManager.default, new = support.appending(path: "loading.noindex")
        guard !Core.isIn(folder) else { return folder }
        try? files.removeItem(at: new)
        try files.createDirectory(at: support, withIntermediateDirectories: true)
        let answer = await run(.git, ["clone", "--quiet", source, new.path], more: ["GIT_TERMINAL_PROMPT": "0"])
        try Task.checkCancellation()
        guard answer.code == 0, Core.isIn(new) else {
            try? files.removeItem(at: new)
            throw Trouble(text: answer.text.contains("No space left") ? "The disk is full." : "HybridMac could not be loaded. Is this Mac online?")
        }
        try files.moveItem(at: new, to: folder)
        return folder
    }

    /// Builds this app from the loaded files, puts it into Applications and says where it is. A project of the first version, from 24 Dec 2026, only
    /// has build.sh: its own window opens then, and that has the button for updates.
    func buildApp(_ repo: URL) async throws -> URL {
        let scripts = ["applications.sh", "build.sh"].map { repo.appending(path: "tools/starter/app/\($0)") }
        let answer = await run(.zsh, [(scripts.first(where: exists) ?? scripts[0]).path])
        guard answer.code == 0, let place = answer.text.split(separator: "\n").last(where: { $0.hasPrefix("/") }).map({ URL(filePath: String($0)) }), exists(place) else {
            throw Trouble(text: "The app could not be built.")
        }
        return place
    }

    /// The same place? A URL of a folder is written with or without a slash at its end, and those two are not equal.
    static func same(_ a: URL?, _ b: URL) -> Bool { a?.resolvingSymlinksInPath().path == b.resolvingSymlinksInPath().path }

    /// Opens the app at this place, also when this one is from the same place and has just been replaced
    func openApp(_ place: URL, _ words: [String] = []) async -> Bool {
        let already = NSWorkspace.shared.runningApplications.contains { Self.same($0.bundleURL, place) && $0.processIdentifier != getpid() }
        return await run(.open, (already ? [] : ["-n"]) + [place.path] + (words.isEmpty ? [] : ["--args"] + words)).code == 0
    }
}

/// What the user has agreed to, kept so that the installation goes on after the app or the Mac was off.
struct Agreed: Codable, Equatable {
    var v = 1
    var yes = false                             // until everything is there
    var downloads: [String: Double] = [:]       // MB by name, as in Setup's list
    var folder: String?                         // where this project was put
    var toolkit: String?                        // a file chosen by hand
    var looks = false                           // may this app look into Downloads? Before that, macOS would ask out of the blue
    var notes: [String]?                        // what Setup had to say at the end, for the app that opens then

    static func file(_ outside: Outside) -> URL { outside.support.appending(path: "install.json") }
    /// Shown once
    static func takeNotes(_ outside: Outside) -> String? {
        guard var old = read(outside), let notes = old.notes, !notes.isEmpty else { return nil }
        old.notes = nil
        old.write(outside)
        return notes.joined(separator: "\n\n")
    }
    static func read(_ outside: Outside) -> Agreed? { (try? Data(contentsOf: file(outside))).flatMap { try? JSONDecoder().decode(Agreed.self, from: $0) } }
    func write(_ outside: Outside) {
        try? FileManager.default.createDirectory(at: outside.support, withIntermediateDirectories: true)
        try? JSONEncoder().encode(self).write(to: Self.file(outside), options: .atomic)
    }
    /// Is everything in this list among what the user has seen? A few percent more count as the same.
    func covers(_ list: [Download]) -> Bool { yes && !list.isEmpty && list.allSatisfy { load in downloads[load.id].map { load.mb <= $0 * 1.1 + 1 } == true } }
}

/// One line of the list of downloads. Setup makes the list (einrichten.py downloads), build.sh puts it into this app.
struct Download: Decodable, Sendable, Identifiable {
    var id, was, woher: String
    var mb: Double
    var kurz: String?
    var platte: Bool?       // the size is meant on the disk
    var size: String { (mb < 1 ? "under 1 MB" : Int(mb * 1e6).asSize) + (platte == true ? " on disk" : "") }

    static func list() -> [Download] {
        struct List: Decodable { let posten: [Download] }
        return Bundle.main.url(forResource: "downloads", withExtension: "json").flatMap { try? Data(contentsOf: $0) }.flatMap { try? JSONDecoder().decode(List.self, from: $0) }?.posten ?? []
    }
}
