// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// Draws the window into a PNG file without showing it. Only for looking at it after a change, see bilder.sh.
//   Picture STATUS.json SHADERS.json OUT.png [SCENE] [TAB] [dark] [SIZE]
//   SIZE of the window, for example 900x600. Without one it is the first window of a new user. A sheet is as large as it is over such a window.
//   TAB: game, picture, shaders, performance or mac. A scene without one is on the tab where it happens.
//   SCENE of the window: idle, loading, starting, playing, preparing (the shaders), paused, setup, updating, update (one was found), result
//   SCENE for a sheet or another window: benchmark, log, share, inside, messages, keys, guide=REPO, import=FOUND.json, install=NAME
//   NAME, the pages of the first start: question, full, begin, build, wait, failed, stopped, log=FILE. For these the two JSON files may be missing.
// In a dark picture the guide's list on the left comes out black. Only here: macOS colours a sidebar on the screen, after it was drawn.
// The scene import=FOUND.json draws the sheet "Import a save" with what `starter.py saves list --json` has said.
// The scene popup=ID draws one of the "popups" in STATUS.json over the window, about where macOS puts it.
import SwiftUI

extension Installer {
    static func scene(_ name: String) -> Installer {
        func part(_ id: String, _ text: String, _ state: State = .waiting) -> Part { Part(id: id, text: text, state: state) }
        let own: [Step] = [.tools, .rosetta, .homebrew, .toolkit]
        return switch name {
        case "question": Installer(page: .question)
        case "full": Installer(page: .question, done: [.tools, .rosetta], free: 12.4)
        case "old": Installer(page: .question, done: [.tools, .rosetta], outside: Outside(macOS: 26))
        case "begin": Installer(page: .steps, yours: [.tools, .rosetta, .toolkit], working: [.homebrew], loaded: 48_300_000)
        case "wait": Installer(page: .steps, yours: [.toolkit], working: [.setup], done: [.tools, .rosetta, .homebrew, .files], parts: [
            part("tools", "Build tools", .done), part("wine-hybrid", "Wine for the Hybrid"), part("version", "HybridMac itself"),
            part("raytracing", "Ray tracing programs")], hint: "gptk-notes.dmg is not Apple's Game Porting Toolkit. Waiting for Apple's toolkit in Downloads.", waits: true)
        case "failed": Installer(page: .steps, done: own + [.files], failed: [.setup: "Wine for the Hybrid did not work. If this Mac was offline, just try again."], parts: [
            part("tools", "Build tools", .done), part("wine-hybrid", "Wine for the Hybrid"), part("version", "HybridMac itself"),
            part("raytracing", "Ray tracing programs")])
        case "stopped": Installer(page: .steps, yours: [.toolkit], done: [.tools, .rosetta, .homebrew, .files], stopped: true)
        default: Installer(page: .steps, working: [.setup], done: own + [.files], parts: [
            part("tools", "Build tools", .done), part("wine-hybrid", "Wine for the Hybrid", .working(since: .now - 154)),
            part("version", "HybridMac itself"), part("raytracing", "Ray tracing programs")],
            saying: "Building Wine for the Hybrid (about 3 minutes on an M5 Pro)")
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
        let said = [Message(text: "Everything is checked."), Message(text: "Making fresh copies of the Wine profile, your save and the prepared shaders …"),
                    Message(text: "macOS checks for malware at 14:20 at the latest, even in the middle of a game. It takes 3 to 8 minutes and slows things down that long.")]
        let found = Message(art: "done", text: "3 new changes.", state: "new", subjects: ["Example: first change", "Example: second change", "Example: third change"])
        let starter: Starter = switch scene {
        case _ where install != nil: Starter(status: nil, shaders: nil, installer: .scene(install!))
        case "loading": Starter(status: nil, shaders: nil)
        case "starting": Starter(status: status, shaders: shaders, work: .starting, messages: Array(said.prefix(2)))
        case "playing": Starter(status: status, shaders: shaders, work: .playing(since: .now - 754), messages: said)
        case "preparing": Starter(status: status, shaders: shaders, work: .shaders,
                                  progress: Message(art: "progress", text: "Translating: 1,204 of 3,782, about 18 min left", fertig: 1204, gesamt: 3782))
        case "paused": Starter(status: status, shaders: shaders, messages: [Message(art: "paused", text: "Paused. What is finished stays, you can go on any time.")])
        case "setup": Starter(status: status, shaders: shaders, work: .setup, messages: [
            Message(text: "Checking this Mac …"), Message(text: "Building Wine for the Hybrid (about 3 minutes on an M5 Pro)")])
        case "updating": Starter(status: status, shaders: shaders, work: .updating, progress: Message(art: "progress", text: "Building the new version, step 2 of 5", fertig: 2, gesamt: 5), update: found)
        case "update": Starter(status: status, shaders: shaders, update: found)
        default: Starter(status: status, shaders: shaders)
        }
        starter.page = PageName.allCases.first { words.contains($0.rawValue) } ?? (scene == "preparing" ? .shaders : scene.hasPrefix("updat") ? .mac : .game)
        let behind = words.compactMap { $0.wholeMatch(of: /([0-9]+)x([0-9]+)/) }.first.map { CGSize(width: Int($0.1)!, height: Int($0.2)!) } ?? Fit.first(on: CGSize(width: 1512, height: 884))
        Look.fit = Fit(window: behind, page: scene == "result" ? .result : install == nil ? .tabs : .install)
        let root: AnyView = switch scene {
        case _ where scene.hasPrefix("import="):
            AnyView(ImportSheet(model: SaveImport(try JSONDecoder().decode(SaveImport.Answer.self, from: Data(contentsOf: URL(filePath: String(scene.dropFirst(7))))))))
        case _ where scene.hasPrefix("popup="):
            AnyView(MainWindow().overlay {
                GeometryReader { window in
                    PopupSheet(popup: status!.popups!.list.first { $0.id == scene.dropFirst(6) }!, room: window.size.height)
                        .clipShape(.rect(cornerRadius: 16)).shadow(radius: 24).frame(maxWidth: .infinity, maxHeight: .infinity)
                }
                .background(.black.opacity(0.25)).ignoresSafeArea()
            })
        case "keys": AnyView(KeysPanel(title: "Keyboard and mouse", keys: status!.keys!))
        case "log": AnyView(LogSheet(log: status!.logs.list[0]))
        case "result": AnyView(LogSheet(log: status!.logs.list.first { !$0.benchmark.result.isEmpty } ?? status!.logs.list[0]))      // of a benchmark
        case "inside": AnyView(Contents(log: status!.logs.list[0]).padding().frame(width: Look.Sheet.width))
        case "benchmark": AnyView(BenchmarkSheet(benchmark: status!.benchmark))
        case "share": AnyView(BenchmarkPart(log: status!.logs.list[0]).padding().frame(width: Look.Sheet.width))
        case "messages": AnyView(Messages(list: said).fixedSize())
        case _ where scene.hasPrefix("install=log="): AnyView(LogFileSheet(file: URL(filePath: String(scene.dropFirst(12)))))
        case _ where scene.hasPrefix("guide="): AnyView(GuideWindow(repo: URL(filePath: String(scene.dropFirst(6)))))
        default: AnyView(MainWindow())
        }
        let sheet = ["log", "inside", "share", "benchmark", "messages", "import=", "install=log="].contains { scene.hasPrefix($0) }, looks = root.look().environment(starter).environment(\.controlActiveState, .key)
        var size = scene.hasPrefix("guide=") ? CGSize(width: 980.pt, height: 820.pt) : behind
        if sheet || scene == "keys" { size = NSHostingView(rootView: looks.fixedSize()).fittingSize }
        let view = NSHostingView(rootView: looks.frame(width: size.width, height: size.height - (sheet || scene == "keys" ? 0 : Look.titleBar), alignment: .top))
        // Like the window of the app: what is in it goes up to the edge, behind the three buttons
        let window = KeyWindow(contentRect: CGRect(origin: .zero, size: size), styleMask: sheet ? [.titled] : [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                               backing: .buffered, defer: false)
        (window.titlebarAppearsTransparent, window.titleVisibility) = (true, .hidden)
        window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        window.colorSpace = .sRGB            // the numbers in Look.swift are, the screen of this Mac need not be
        window.contentView = view
        RunLoop.main.run(until: .now + 1)
        let whole = sheet ? view : view.superview ?? view
        whole.layoutSubtreeIfNeeded()
        guard let picture = whole.bitmapImageRepForCachingDisplay(in: whole.bounds) else { throw Trouble(text: "no picture") }
        whole.cacheDisplay(in: whole.bounds, to: picture)
        try picture.representation(using: .png, properties: [:])!.write(to: URL(filePath: words[3]))
        func scrolls(_ view: NSView) -> [NSScrollView] { (view as? NSScrollView).map { [$0] } ?? view.subviews.flatMap(scrolls) }
        let hidden = scrolls(whole).map { Int((($0.documentView?.frame.height ?? 0) - $0.contentView.bounds.height).rounded(.up)) }.filter { $0 > 0 }
        print("\(Int(size.width)) × \(Int(size.height)), \(Look.fit.percent) %, \(Look.fit.columns) columns" + (hidden.isEmpty ? "" : ", to scroll: \(hidden)"))
    }
}
