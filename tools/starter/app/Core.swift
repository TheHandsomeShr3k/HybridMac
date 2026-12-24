// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The window calculates nothing itself. It asks tools/starter/starter.py, the same program you can use in Terminal,
// so both always say the same and start the game the same way.
import Foundation

struct Trouble: LocalizedError {
    let text: String
    var errorDescription: String? { text }
}

/// One line the core prints while it works. `art` is its kind: text, step, note, running, hang, end, log, progress,
/// question, confirm, done, paused, error. Update checks answer with the fields at the bottom.
struct Message: Decodable, Sendable, Identifiable {
    let id = UUID()
    var art = "text"
    var text: String?
    var code: Int?
    var log: SessionLog?
    var offer: String?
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

    enum CodingKeys: String, CodingKey {
        case art, text, code, log, offer, fertig, gesamt, rest_s, state, subjects, newest, installed, title, yes, no, setup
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
    func answer(_ yes: Bool) { if process.isRunning { try? input.fileHandleForWriting.write(contentsOf: Data((yes ? "yes\n" : "no\n").utf8)) } }
}

struct Core: Sendable {
    enum Script: String { case starter = "tools/starter/starter.py", update = "tools/update/update.py" }
    let repo: URL
    var paths: String?      // another pfade.json, only for tests

    /// The repo this app was built in: a folder above the app, or the place noted at build time.
    static func find() -> Core? {
        var places = [Bundle.main.object(forInfoDictionaryKey: "WinMacRepo") as? String].compactMap { $0 }.map { URL(filePath: $0) }
        var folder = Bundle.main.bundleURL
        while folder.path != "/" {
            folder.deleteLastPathComponent()
            places.insert(folder, at: 0)
        }
        return places.first { FileManager.default.fileExists(atPath: $0.appending(path: Script.starter.rawValue).path) }.map { Core(repo: $0) }
    }

    /// An app in aus/ puts itself into Applications, as Start.command does: the updater of the first version leaves it in aus/.
    /// Returns the app that should run instead of this one, nil if this one stays.
    func settled(_ app: URL = Bundle.main.bundleURL) async -> URL? {
        guard paths == nil, ProcessInfo.processInfo.environment["WINMAC_HYBRID_PFADE"] == nil,
              app.deletingLastPathComponent().path == repo.appending(path: "aus").path else { return nil }
        return await withCheckedContinuation { done in
            DispatchQueue.global(qos: .userInitiated).async {
                let p = Process(), pipe = Pipe()
                p.executableURL = URL(filePath: "/bin/zsh")
                p.arguments = [repo.appending(path: "tools/starter/app/applications.sh").path]
                p.currentDirectoryURL = repo
                p.standardInput = FileHandle.nullDevice
                p.standardOutput = pipe
                p.standardError = FileHandle.nullDevice
                guard (try? p.run()) != nil else { return done.resume(returning: nil) }
                let said = String(decoding: pipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
                p.waitUntilExit()
                guard p.terminationStatus == 0, let path = said.split(separator: "\n").last.map(String.init), path.hasPrefix("/"),
                      path != app.path, FileManager.default.fileExists(atPath: path) else { return done.resume(returning: nil) }
                done.resume(returning: URL(filePath: path))
            }
        }
    }

    private func process(_ script: Script, _ words: [String]) -> Process {
        let p = Process()
        p.executableURL = URL(filePath: "/usr/bin/python3")
        p.arguments = ["-I", "-B", "-S", "-u", repo.appending(path: script.rawValue).path] + (paths.map { ["--pfade", $0] } ?? []) + words
        p.currentDirectoryURL = repo
        p.standardInput = FileHandle.nullDevice
        return p
    }

    /// One question, one line of JSON as the answer.
    func ask<Answer: Decodable & Sendable>(_ words: [String], as answer: Answer.Type) async throws -> Answer {
        try await withCheckedThrowingContinuation { done in
            DispatchQueue.global(qos: .userInitiated).async {
                done.resume(with: Result {
                    let p = process(.starter, words), pipe = Pipe()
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
                        "This window is older than its files. Please quit HybridMac and open Start.command in \(repo.path) once." :
                        "The files in \(repo.path) do not answer. If macOS asked for access to this folder, allow it in System Settings, "
                        + "Privacy & Security, Files and Folders.\n\n\(String(decoding: line.prefix(300), as: UTF8.self))")
                })
            }
        }
    }

    /// Something that takes a while. The stream ends when the program has ended, its last message is the exit code.
    func run(_ script: Script, _ words: [String]) throws -> (Running, AsyncStream<Message>) {
        let pipe = Pipe(), job = Running(process(script, words))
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
