// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The window calculates nothing itself. It asks tools/starter/starter.py, the same program you can use in Terminal,
// so both always say the same and start the game the same way.
import Foundation

struct Trouble: LocalizedError {
    let text: String
    var errorDescription: String? { text }
}

/// One line the core prints while it works. `art` is its kind: text, step, note, running, hang, end, log, photos, progress,
/// question, confirm, done, paused, error, and from Setup plan, you, waiting. Update checks answer with the fields from `state` on.
struct Message: Decodable, Sendable, Identifiable {
    let id = UUID()
    var art = "text"
    var text: String?
    var code: Int?
    var log: SessionLog?
    var offer: String?
    var now: Bool?          // of a hang: the game is still there and cannot be closed
    var fertig: Int?
    var gesamt: Int?
    var rest_s: Double?
    var version: String?
    var state: String?
    var subjects: [String]?
    var newest: String?
    var installed: String?
    var title: String?      // of a question that is not about a download, with its two answers
    var yes: String?
    var no: String?
    var setup: Bool?        // Setup has to run once more
    var must: Bool?         // of an error: the game waits for "Make native"
    var teil: String?       // to which part of the plan a step of Setup belongs
    var teile: [Part]?      // the plan
    var posten: [Download]? // what a question about downloads is about
    var protokoll: String?  // the file with the whole output of what failed
    var datei: String?      // the name of a file that is not Apple's toolkit
    var photo: String?      // the last photo of this session from the game's photo mode

    struct Part: Decodable, Sendable { let id, text: String }

    enum CodingKeys: String, CodingKey {
        case art, text, code, log, offer, now, fertig, gesamt, rest_s, state, subjects, newest, installed, title, yes, no, setup, must, teil, teile, posten, protokoll, datei, photo
        case version = "id"
    }
}

/// Holds a process that several threads may stop or wait for. Foundation's own `Process` is not marked for that.
final class Running: @unchecked Sendable {
    fileprivate let process: Process
    private let input = Pipe()
    fileprivate init(_ process: Process) {
        self.process = process
        process.standardInput = input
    }
    /// Ctrl+C: the core closes the game or the build and finishes its own work first.
    func stop() { if process.isRunning { process.interrupt() } }
    /// The answer to a question. No answer means no.
    func answer(_ yes: Bool) { send(yes ? "yes" : "no") }
    /// One line, for example the place of a file Setup waits for
    func send(_ line: String) { if process.isRunning { try? input.fileHandleForWriting.write(contentsOf: Data("\(line)\n".utf8)) } }
}

struct Core: Sendable {
    enum Script: String { case starter = "tools/starter/starter.py", update = "tools/update/update.py" }
    let repo: URL
    var paths: String?      // another pfade.json, only for tests
    var screens = Screens.now, hz = Screens.hz, letters = Letters.now, look = Daylight.now

    /// The place noted when this app was built. An app that was downloaded has none: it only installs, and then hands over to the one built here.
    static let noted = (Bundle.main.object(forInfoDictionaryKey: "WinMacRepo") as? String).map { URL(filePath: $0) }
    static let source = Bundle.main.object(forInfoDictionaryKey: "HybridMacSource") as? String ?? ""

    static func isIn(_ folder: URL) -> Bool { FileManager.default.fileExists(atPath: folder.appending(path: Script.starter.rawValue).path) }

    /// The repo this app belongs to: a folder above the app, the place noted at build time, or where the installation puts it.
    static func find(_ outside: Outside = Outside()) -> Core? {
        var places = [noted, Agreed.read(outside)?.folder.map { URL(filePath: $0) }, outside.home.appending(path: "WinMac-Hybrid")].compactMap { $0 }
        var folder = Bundle.main.bundleURL
        while folder.path != "/" {
            folder.deleteLastPathComponent()
            places.insert(folder, at: 0)
        }
        return places.first(where: isIn).map { Core(repo: $0) }
    }

    /// An app in aus/ puts itself into Applications, as Start.command does: the updater of the first version leaves it in aus/.
    /// Returns the app that should run instead of this one, nil if this one stays.
    func settled(_ app: URL = Bundle.main.bundleURL, _ outside: Outside = Outside()) async -> URL? {
        guard paths == nil, ProcessInfo.processInfo.environment["WINMAC_HYBRID_PFADE"] == nil,
              app.deletingLastPathComponent().path == repo.appending(path: "aus").path,
              let place = try? await outside.buildApp(repo), place.path != app.path else { return nil }
        return place
    }

    private func process(_ script: Script, _ words: [String], _ more: [String: String] = [:]) -> Process {
        let p = Process()
        // Where a popup can lead to and what it can show that the first window did not know, and "use": Return does not press that button (kern/popups.py). Which source
        // this window is from (kern/quelle.py), that it makes room for a newer one by itself (kern/wechsel.py), the screens of this Mac (kern/bildformat.py), what stands on its keys (kern/tasten.py), and
        // whether somebody made it light or dark, for the menu in the game (kern/umgebung.py)
        let buttons = ["WINMAC_HYBRID_BUTTONS": "amd share use aspect frames ride crash", "WINMAC_HYBRID_SCREENS": screens(), "WINMAC_HYBRID_HZ": hz(), "WINMAC_HYBRID_LETTERS": letters(),
                       "WINMAC_HYBRID_LOOK": look(), "WINMAC_HYBRID_WINDOW": Core.source, "WINMAC_HYBRID_RENEWS": "1"]
        p.environment = ProcessInfo.processInfo.environment.merging(buttons) { $1 }.merging(more) { $1 }
        p.executableURL = URL(filePath: "/usr/bin/python3")
        p.arguments = ["-I", "-B", "-S", "-u", repo.appending(path: script.rawValue).path] + (paths.map { ["--pfade", $0] } ?? []) + words
        p.currentDirectoryURL = repo
        p.standardInput = FileHandle.nullDevice
        return p
    }

    /// One question, one line of JSON as the answer.
    func ask<Answer: Decodable & Sendable>(_ words: [String], as answer: Answer.Type, of script: Script = .starter) async throws -> Answer {
        try await withCheckedThrowingContinuation { done in
            DispatchQueue.global(qos: .userInitiated).async {
                done.resume(with: Result {
                    let p = process(script, words), pipe = Pipe()
                    p.standardOutput = pipe
                    p.standardError = pipe
                    try p.run()
                    let line = pipe.fileHandleForReading.readDataToEndOfFile().split(separator: 10).last ?? Data()
                    p.waitUntilExit()
                    if let trouble = try? JSONDecoder().decode(Message.self, from: line), trouble.art == "error" {
                        throw Trouble(text: trouble.text ?? "Something went wrong.")
                    }
                    if let answer = try? JSONDecoder().decode(Answer.self, from: line) { return answer }
                    throw Trouble(text: line.first == UInt8(ascii: "{") || line.first == UInt8(ascii: "[") ?
                        "This window is older than its files. Quit HybridMac with ⌘Q, then open it again. If this comes back, open Start.command in \(repo.path) once." :
                        "The files in \(repo.path) do not answer. If macOS asked for access to this folder, allow it in System Settings, "
                        + "Privacy & Security, Files & Folders.\n\n\(String(decoding: line.prefix(300), as: UTF8.self))")
                })
            }
        }
    }

    /// Something that takes a while. The stream ends when the program has ended, its last message is the exit code.
    func run(_ script: Script, _ words: [String], more: [String: String] = [:]) throws -> (Running, AsyncStream<Message>) {
        let pipe = Pipe(), job = Running(process(script, words, more))
        job.process.standardOutput = pipe
        job.process.standardError = pipe
        try job.process.run()
        let stream = AsyncStream<Message> { out in
            let reader = pipe.fileHandleForReading
            Thread.detachNewThread {
                var rest = Data()
                while case let piece = reader.availableData, !piece.isEmpty {
                    rest.append(piece)
                    while let end = rest.firstIndex(of: 10) {
                        let line = Data(rest[rest.startIndex..<end])
                        rest = Data(rest[rest.index(after: end)...])
                        if let message = try? JSONDecoder().decode(Message.self, from: line) {
                            out.yield(message)
                        } else if case let text = String(decoding: line, as: UTF8.self).trimmingCharacters(in: .whitespaces), !text.isEmpty {
                            out.yield(Message(text: text))
                        }
                    }
                }
                job.process.waitUntilExit()
                out.yield(Message(art: "exit", code: Int(job.process.terminationStatus)))
                out.finish()
            }
        }
        return (job, stream)
    }
}
