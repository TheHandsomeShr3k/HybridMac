// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The window right before the game, when it does not fit into the memory (Memory.swift). Click.swift calls this, in a run of its own. What is open beside it stands in popups.json,
// and so does what the core was asked: test_fenster.py puts that in front of the real one. No app of this Mac is quit here: `leave` is a stand-in.
import SwiftUI

extension Click {
    @MainActor static var left: [Set<String>] = []          // what would have been quit
    @MainActor static var stubborn: Set<String> = []        // and what would not go

    @MainActor static func memory(_ starter: Starter, act: (String) throws -> Void, check: (String, Bool) -> Void, wait: @MainActor (String, () -> Bool) async -> Void) async throws {
        let file = starter.core!.repo.deletingLastPathComponent().appending(path: "popups.json")
        func asked() -> [[String]] { (try? JSONDecoder().decode(Script.self, from: Data(contentsOf: file)).answers) ?? [] }
        func open(_ apps: String) {
            try! JSONEncoder().encode(Script(popups: [], auto: false, open: apps)).write(to: file, options: .atomic)
            (left, stubborn) = ([], [])
        }
        func playing() -> Bool { if case .playing = starter.work { true } else { false } }
        func ended() -> Bool { !starter.busy }
        func lines(_ picked: Set<String> = []) -> Lines { Lines(MemorySheet(popup: starter.popup!, memory: starter.popup!.memory!, picked: picked), starter) }
        /// "Start game", and the window that comes instead
        func full(_ what: String) async {
            starter.play()
            await wait(what) { starter.popup?.memory != nil && ended() }
        }
        try act("gut")

        open("Something Big=2")
        starter.play()
        await wait("the game starts right away if it fits", playing)
        await wait("and it ends", ended)
        check("the core was asked once, and nobody else", asked() == [["room"], ["start"]] && starter.popup == nil)

        let two = "Secret Diary=5.5,Something Big=4"
        open(two)
        await full("if it does not fit, a window comes instead")
        let popup = starter.popup!, memory = popup.memory!
        check("with what the core counted", memory.apps.map(\.name) == ["Secret Diary", "Something Big"] && memory.apps.map(\.gb) == [5.5, 4] && memory.mac == 24 && memory.macos == 4)
        check("it fits without both, and not without one of them", memory.fits(without: ["Secret Diary", "Something Big"]) && !memory.fits(without: ["Something Big"]) && memory.held(by: ["Secret Diary"]) == 5.5)
        let texts = lines().texts
        check("it says for which settings that is, and what each button does",
              texts.contains { $0.hasPrefix("With your settings (Series ") } && ["Quit all 2 and start", "Start anyway", "Cancel", "Don't ask again", "That frees 9.5 GB, and then the game fits."].allSatisfy(texts.contains))
        check("one that is picked is the only one to go", lines(["Something Big"]).texts.contains("Quit Something Big and start") && lines(["Something Big"]).texts.contains { $0.hasPrefix("That frees 4.0 GB.") })
        starter.play()
        check("the game does not start under it", ended())

        // The keys: Return does nothing, for nobody quits their apps by accident. Esc is Cancel
        let window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 700, height: 700), styleMask: .borderless, backing: .buffered, defer: false)
        window.contentView = NSHostingView(rootView: PopupSheet.of(popup).environment(starter))
        window.contentView!.layoutSubtreeIfNeeded()
        func press(_ key: String, _ code: UInt16) -> Bool {
            window.performKeyEquivalent(with: NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil,
                                                               characters: key, charactersIgnoringModifiers: key, isARepeat: false, keyCode: code)!)
        }
        for _ in 0..<5 {
            check("Return quits nothing", !press("\r", 36) && starter.popup?.id == popup.id && left.isEmpty)
            try await Task.sleep(for: .milliseconds(200))
        }
        await wait("Esc means Cancel") { press("\u{1b}", 53) }
        try await Task.sleep(for: .milliseconds(300))
        check("then nothing starts and nothing is quit", starter.popup == nil && ended() && left.isEmpty && asked() == [["room"]])

        await full("the next click asks again")
        lines().press("Start anyway")
        await wait("“Start anyway” starts the game", playing)
        check("without quitting anything, and the log will say so", left.isEmpty && asked().dropFirst() == [["room"], ["start", "--warned", "anyway"]] && starter.popup == nil)
        await wait("and it ends", ended)

        open(two)
        await full("once more")
        lines().press("Quit all 2 and start")
        await wait("“Quit all” quits them first, and then the game starts", playing)
        check("both, once", left == [["Secret Diary", "Something Big"]] && asked() == [["room"], ["start", "--warned", "quit"]])
        await wait("and it ends", ended)

        open(two)
        await full("and again")
        lines(["Secret Diary"]).press("Quit Secret Diary and start")
        await wait("only the one that was picked", playing)
        check("the other one stays", left == [["Secret Diary"]] && asked().last == ["start", "--warned", "quit"])
        await wait("and it ends", ended)

        open(two)
        stubborn = ["Something Big"]
        await full("one that will not go")
        let shown = lines()
        shown.press("Quit all 2 and start")
        await wait("it asks whether to save, perhaps, and the window says so") { shown.texts.contains("Something Big is still open. Maybe it is asking you something.") }
        check("the game waits for it, and the button is there again", ended() && starter.popup?.id == popup.id && asked() == [["room"]] && shown.texts.contains("Quit all 2 and start"))
        stubborn = []
        lines().press("Quit all 2 and start")
        await wait("a second click tries again", playing)
        await wait("and it ends", ended)

        open(two)
        starter.play()
        await wait("while the core counts") { starter.work == .starting }
        starter.stop()
        await wait("somebody stops the start", ended)
        check("then there is no window and no game", starter.popup == nil && !asked().contains { $0.first == "start" })

        open(two)
        await full("nobody wants to see it any more")
        lines().press("Don't ask again")
        await wait("the game starts", playing)
        check("and the core knows", asked() == [["room"], ["room", "--never"], ["start", "--warned", "anyway"]])
        await wait("and it ends", ended)
        starter.play()
        await wait("from then on it starts right away", playing)
        check("without a window", starter.popup == nil && asked().last == ["start"])
        await wait("and it ends", ended)

        open("old")
        starter.play()
        await wait("an older core does not know the question, and the game starts", playing)
        await wait("and it ends", ended)

        // The real one, with names no app has
        let nobody = await Outside.leave(["No App Is Called This", "Nor This"], within: 1)
        check("what is not open is gone", nobody.isEmpty && Outside.open(["No App Is Called This"]).isEmpty)
    }
}
