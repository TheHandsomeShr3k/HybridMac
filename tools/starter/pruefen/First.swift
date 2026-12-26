// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The first start without a window: every button is a word on standard input, and the answer is what the page shows now, as one line of JSON.
// Everything outside of the app is a stand-in from the folder D. Started by test_erststart.py, never by hand.
import AppKit

@main
struct First {
    /// How the real app ends when it hands over: from inside a task, while its last step still counts as working. No window, nothing in the Dock.
    @MainActor static func end() {
        let app = NSApplication.shared, closing = Closing()
        app.setActivationPolicy(.prohibited)
        closing.installer = Installer(page: .steps, working: [.app])
        app.delegate = closing
        Task { Outside().quit() }
        app.run()
    }

    @MainActor static func main() async throws {
        if CommandLine.arguments.last == "end" {
            RunLoop.main.perform { MainActor.assumeIsolated { end() } }
            try await Task.sleep(for: .seconds(60))
        }
        let env = ProcessInfo.processInfo.environment, d = URL(filePath: env["D"]!)
        var outside = Outside()
        outside.home = d.appending(path: "heim")
        outside.programs = d.appending(path: "bin")
        outside.brew = d.appending(path: "brew/bin/brew")
        outside.rosetta = d.appending(path: "rosetta")
        outside.source = d.appending(path: "source").path
        outside.package = URL(string: env["PACKAGE"]!)!
        outside.pause = .milliseconds(60)
        outside.macOS = (try? String(contentsOf: d.appending(path: "macos"), encoding: .utf8)).flatMap { Int($0) } ?? Outside.needed
        outside.free = { (try? String(contentsOf: d.appending(path: "free"), encoding: .utf8)).flatMap { Double($0) } ?? 100 }
        outside.quit = {
            print(#"{"quit": true}"#)
            exit(0)
        }
        let installer = Installer(outside), starter = Starter(core: .find(outside), installer: installer)

        func state(_ state: Installer.State?) -> String {
            switch state {
            case .waiting, nil: "waiting"
            case .yours: "yours"
            case .working: "working"
            case .done: "done"
            case .failed(let why): "failed: \(why)"
            }
        }
        func show() throws {
            let now: [String: Any] = [
                "page": "\(installer.page)", "steps": Dictionary(uniqueKeysWithValues: Installer.Step.allCases.map { ($0.rawValue, state(installer.states[$0])) }),
                "parts": installer.parts.map { [$0.id, state($0.state)] }, "tools": "\(installer.tools)", "saying": installer.saying, "hint": installer.hint, "found": installer.found,
                "loaded": installer.loaded, "downloads": installer.downloads.map(\.id), "space": installer.hasSpace, "stopped": installer.stopped, "working": installer.working,
                "goesOn": installer.goesOn, "question": installer.question?.text ?? "", "log": installer.log.path, "repo": starter.core?.repo.path ?? "",
                "notice": starter.notice?.text ?? "", "due": starter.due?.id ?? "", "text": LogFileSheet.text(installer.log),
            ]
            print(String(decoding: try JSONSerialization.data(withJSONObject: now, options: .sortedKeys), as: UTF8.self))
        }

        setvbuf(stdout, nil, _IOLBF, 0)
        await starter.open()
        for try await line in FileHandle.standardInput.bytes.lines {
            let words = line.split(separator: " ", maxSplits: 1).map(String.init), rest = words.count > 1 ? words[1] : ""
            switch words.first {
            case "agree": installer.agree()
            case "press": installer.press(Installer.Step(rawValue: rest)!)
            case "again": installer.again(Installer.Step(rawValue: rest)!)
            case "choose": installer.choose(toolkit: URL(filePath: rest))
            case "answer": installer.answer(rest == "yes")
            case "stop": installer.stop()
            case "go": installer.go()
            case "read": starter.notice = nil
            case "close":               // what the app does when the user quits it (Closing)
                installer.stop()
                await installer.quiet()
                outside.quit()
            default: break
            }
            try show()
        }
    }
}
