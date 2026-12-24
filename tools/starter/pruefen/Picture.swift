// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// Draws the window into a PNG file without showing it. Only for looking at it after a change, see bilder.sh.
//   Picture STATUS.json SHADERS.json OUT.png [idle|playing|shaders|benchmark|log|share|inside|update|guide=REPO|install=NAME] [dark] [small]
//   NAME, the pages of the first start: question, full, begin, build, wait, failed, stopped, log=FILE. For these the two JSON files may be missing.
// In a dark picture the guide's list on the left comes out black. Only here: macOS colours a sidebar on the screen, after it was drawn.
// The scene import=FOUND.json draws the sheet "Import a save" with what `starter.py saves list --json` has said.
import SwiftUI

extension Installer {
    static func scene(_ name: String) -> Installer {
        func part(_ id: String, _ text: String, _ state: State = .waiting) -> Part { Part(id: id, text: text, state: state) }
        let own: [Step] = [.tools, .rosetta, .homebrew, .toolkit]
        return switch name {
        case "question": Installer(page: .question)
        case "full": Installer(page: .question, done: [.tools, .rosetta], free: 12.4)
        case "begin": Installer(page: .steps, yours: [.tools, .rosetta, .toolkit], working: [.homebrew], loaded: 48_300_000)
        case "wait": Installer(page: .steps, yours: [.toolkit], working: [.setup], done: [.tools, .rosetta, .homebrew, .files], parts: [
            part("tools", "Build tools", .done), part("wine-klassisch", "Wine for Classic"), part("wine-hybrid", "Wine for the Hybrid"), part("version", "HybridMac itself"),
            part("raytracing", "Ray tracing programs")], hint: "gptk-notes.dmg is not Apple's Game Porting Toolkit. Waiting for Apple's toolkit in Downloads.", waits: true)
        case "failed": Installer(page: .steps, done: own + [.files], failed: [.setup: "Wine for Classic did not work. If this Mac was offline, just try again."], parts: [
            part("tools", "Build tools", .done), part("wine-klassisch", "Wine for Classic"), part("wine-hybrid", "Wine for the Hybrid"), part("version", "HybridMac itself"),
            part("raytracing", "Ray tracing programs")])
        case "stopped": Installer(page: .steps, yours: [.toolkit], done: [.tools, .rosetta, .homebrew, .files], stopped: true)
        default: Installer(page: .steps, working: [.setup], done: own + [.files], parts: [
            part("tools", "Build tools", .done), part("wine-klassisch", "Wine for Classic", .working(since: .now - 254)), part("wine-hybrid", "Wine for the Hybrid"),
            part("version", "HybridMac itself"), part("raytracing", "Ray tracing programs")],
            saying: "Building Wine for Classic (about 10 minutes on an M5 Pro)")
        }
    }
}

/// Controls look inactive in a window that is not in front. This one is never shown but says it is.
final class KeyWindow: NSWindow {
    override var isKeyWindow: Bool { true }
    override var isMainWindow: Bool { true }
}

@main
struct Picture {
    @MainActor static func main() throws {
        let words = CommandLine.arguments, scene = words.count > 4 ? words[4] : "idle", dark = words.contains("dark")
        let install = scene.hasPrefix("install=") ? String(scene.dropFirst(8)) : nil
        let status = install == nil ? try JSONDecoder().decode(Status.self, from: Data(contentsOf: URL(filePath: words[1]))) : nil
        let shaders = try? JSONDecoder().decode(Shaders.self, from: Data(contentsOf: URL(filePath: words[2])))
        NSApplication.shared.setActivationPolicy(.prohibited)
        if let icon = NSImage(contentsOf: Bundle.main.bundleURL.appending(path: "WinMac.icns")) { NSApplication.shared.applicationIconImage = icon }
        let starter: Starter = switch scene {
        case _ where install != nil: Starter(status: nil, shaders: nil, installer: .scene(install!))
        case "playing": Starter(status: status, shaders: shaders, work: .playing(since: .now - 754), messages: [
            Message(text: "Making fresh copies of the Wine profile, your save and the prepared shaders …"),
            Message(text: "macOS checks for malware at 14:20 at the latest, even in the middle of a game. It takes 3 to 8 minutes and slows things down that long.")])
        case "shaders": Starter(status: status, shaders: shaders, work: .shaders,
                                progress: Message(art: "progress", text: "Translating: 1,204 of 3,782, about 18 min left", fertig: 1204, gesamt: 3782))
        case "update": Starter(status: status, shaders: shaders, update: Message(art: "done", text: "3 new changes.", state: "new", subjects: [
            "Example: first change", "Example: second change", "Example: third change"]))
        default: Starter(status: status, shaders: shaders)
        }
        let size = ["log", "inside", "share", "benchmark"].contains(scene) ? CGSize(width: 560, height: 620) : install?.hasPrefix("log=") == true ? CGSize(width: 720, height: 520)
            : words.contains("small") ? CGSize(width: 860, height: 760) : install != nil ? CGSize(width: 960, height: 880) : CGSize(width: 960, height: 1060)
        let root: AnyView = switch scene {
        case _ where scene.hasPrefix("import="):
            AnyView(ImportSheet(model: SaveImport(try JSONDecoder().decode(SaveImport.Answer.self, from: Data(contentsOf: URL(filePath: String(scene.dropFirst(7))))))))
        case "log": AnyView(LogSheet(log: status!.logs.list[0]))
        case "inside": AnyView(Contents(log: status!.logs.list[0]).padding())
        case "benchmark": AnyView(BenchmarkSheet(benchmark: status!.benchmark))
        case "share": AnyView(BenchmarkPart(log: status!.logs.list[0]).padding())
        case _ where scene.hasPrefix("install=log="): AnyView(LogFileSheet(file: URL(filePath: String(scene.dropFirst(12)))))
        case _ where scene.hasPrefix("guide="): AnyView(GuideWindow(repo: URL(filePath: String(scene.dropFirst(6)))))
        default: AnyView(MainWindow())
        }
        let view = NSHostingView(rootView: root.environment(starter).environment(\.controlActiveState, .key)
            .frame(width: size.width, height: size.height, alignment: .top).background(Color(nsColor: .windowBackgroundColor)))
        let window = KeyWindow(contentRect: CGRect(origin: .zero, size: size), styleMask: [.titled], backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        window.contentView = view
        RunLoop.main.run(until: .now + 1)
        view.layoutSubtreeIfNeeded()
        guard let picture = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { throw Trouble(text: "no picture") }
        view.cacheDisplay(in: view.bounds, to: picture)
        try picture.representation(using: .png, properties: [:])!.write(to: URL(filePath: words[3]))
    }
}
