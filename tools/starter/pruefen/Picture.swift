// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// Draws the window into a PNG file without showing it. Only for looking at it after a change, see bilder.sh.
//   Picture STATUS.json SHADERS.json OUT.png [idle|playing|shaders|benchmark|log|share|inside|update|guide=REPO] [dark] [small]
// In a dark picture the guide's list on the left comes out black. Only here: macOS colours a sidebar on the screen, after it was drawn.
// The scene import=FOUND.json draws the sheet "Import a save" with what `starter.py saves list --json` has said.
import SwiftUI

/// Controls look inactive in a window that is not in front. This one is never shown but says it is.
final class KeyWindow: NSWindow {
    override var isKeyWindow: Bool { true }
    override var isMainWindow: Bool { true }
}

@main
struct Picture {
    @MainActor static func main() throws {
        let words = CommandLine.arguments, scene = words.count > 4 ? words[4] : "idle", dark = words.contains("dark")
        let status = try JSONDecoder().decode(Status.self, from: Data(contentsOf: URL(filePath: words[1])))
        let shaders = try? JSONDecoder().decode(Shaders.self, from: Data(contentsOf: URL(filePath: words[2])))
        NSApplication.shared.setActivationPolicy(.prohibited)
        let starter: Starter = switch scene {
        case "playing": Starter(status: status, shaders: shaders, work: .playing(since: .now - 754), messages: [
            Message(text: "Making fresh copies of the Wine profile, your save and the prepared shaders …"),
            Message(text: "macOS checks for malware at 14:20 at the latest, even in the middle of a game. It takes 3 to 8 minutes and slows things down that long.")])
        case "shaders": Starter(status: status, shaders: shaders, work: .shaders,
                                progress: Message(art: "progress", text: "Translating: 1,204 of 3,782, about 18 min left", fertig: 1204, gesamt: 3782))
        case "update": Starter(status: status, shaders: shaders, update: Message(art: "done", text: "3 new changes.", state: "new", subjects: [
            "Example: first change", "Example: second change", "Example: third change"]))
        default: Starter(status: status, shaders: shaders)
        }
        let size = ["log", "inside", "share", "benchmark"].contains(scene) ? CGSize(width: 560, height: 620) : words.contains("small") ? CGSize(width: 860, height: 760)
            : CGSize(width: 960, height: 1060)
        let root: AnyView = switch scene {
        case _ where scene.hasPrefix("import="):
            AnyView(ImportSheet(model: SaveImport(try JSONDecoder().decode(SaveImport.Answer.self, from: Data(contentsOf: URL(filePath: String(scene.dropFirst(7))))))))
        case "log": AnyView(LogSheet(log: status.logs.list[0]))
        case "inside": AnyView(Contents(log: status.logs.list[0]).padding())
        case "benchmark": AnyView(BenchmarkSheet(benchmark: status.benchmark))
        case "share": AnyView(BenchmarkPart(log: status.logs.list[0]).padding())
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
