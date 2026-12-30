// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// Draws the window into a PNG file without showing it. Only for looking at it after a change, see bilder.sh.
//   Picture STATUS.json SHADERS.json OUT.png [SCENE] [TAB] [dark] [open] [SIZE]
//   open: in the sheet of a log everything is unfolded.   below: the page is rolled down to its end
//   SIZE of the window, for example 900x600. Without one it is the first window of a new user. A sheet is as large as it is over such a window.
//   TAB: game, controls, picture, shaders, performance or mac. A scene without one is on the tab where it happens.
//   SCENE of the window: idle, loading, starting, playing, preparing (the shaders), paused, setup, updating, update (one was found), result
//   SCENE for a sheet or another window: benchmark, log, hung (the log after the graphics chip hung), photos (the log of a session with some), share, inside, messages, keys, signs, ways, guide=REPO, import=FOUND.json, back=VERSIONS.json, install=NAME
//   NAME, the pages of the first start: question, full, begin, build, wait, failed, stopped, log=FILE. For these the two JSON files may be missing.
// In a dark picture the guide's list on the left comes out black. Only here: macOS colours a sidebar on the screen, after it was drawn.
// The scene import=FOUND.json draws the sheet "Import a save" with what `starter.py saves list --json` has said, and
// back=VERSIONS.json the sheet "Go back to previous version" with what `update.py --json versions` has said.
// The scene change draws the sheet "Change keys" over the window, change=ACTION/SLOT with the keyboard on that key, and change=ACTION/SLOT/wait while that key is being chosen.
// The scene pad=KIND/SITUATION draws the page Controls with that controller connected (KIND keyboard: the keys). More words may follow, each after a /: none (nothing is
// connected), the name of a button (it is pressed), settings (the other part of the page), told (a message is above it), stick (the left one is up), round (calibrating), field=BUTTON or key=KEY (the field that changes it, about where macOS puts it).
// The scene popup=ID draws one of the "popups" in STATUS.json or SHADERS.json over the window, about where macOS puts it. With the word now a ticket is the one right after the game, and with told it says what the core had to say about a crash.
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

extension PadHub {
    static func scene(_ words: [String]) -> PadHub {
        guard let kind = words.first.flatMap(PadKind.init), !words.contains("none") else { return PadHub(drawn: []) }
        var now = PadReading()
        now.pressed = Set(words.compactMap(PadButton.init))
        if now.pressed.contains(.r2) { now.r2 = 0.7 }
        if words.contains("stick") { now.left = CGPoint(x: 0, y: 0.8) }
        return PadHub(drawn: [Pad(id: ObjectIdentifier(PadHub.self), kind: kind, battery: 80)], reading: now, turned: words.contains("turned") ? .left : nil)
    }
}

extension Calibration {
    static var scene: Calibration {
        let half = Calibration()
        half.rested(at: PadReading(), before: PadReading())
        for turn in 0..<10 { _ = half.heard(PadReading(left: CGPoint(x: cos(Double(turn) * 0.4), y: sin(Double(turn) * 0.4)), right: CGPoint(x: 0, y: turn < 4 ? 1 : 0))) }
        return half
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
        let pad = scene.hasPrefix("pad=") ? scene.dropFirst(4).split(separator: "/").map(String.init) : [], field = pad.first { $0.hasPrefix("field=") }?.dropFirst(6)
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
        case "hung": Starter(status: status, shaders: shaders, trouble: .init(title: "Please restart your Mac", text: "The graphics chip hung. The game was closed right away so that the Mac "
            + "does not freeze with it. It is still busy.\n\nPlease restart your Mac before you play again (Apple menu, Restart…). Until then the game does not start here. Your original save is safe."))
        case "photos": Starter(status: status, shaders: shaders, photos: .init(title: "3 photos saved", text: "3 photos saved in Pictures > HybridMac.", photo: URL(filePath: "/x.png")))
        case "saving": Starter(status: status, shaders: shaders, work: .saving, messages: [Message(text: "Your last session was cut off. Checking what can be saved …")])
        case _ where scene.hasPrefix("popup=") && words.contains("told"): Starter(status: status, shaders: shaders, trouble: .init(title: "The game did not end normally", text: "The graphics chip hung. The game "
            + "was closed right away so that the Mac does not freeze with it. “3×” was on. It is off again now.\n\nThe chip is free again, so you can start the game again right away. If this happens again, restart your Mac "
            + "first. Your original save is safe."))
        case _ where scene.hasPrefix("pad="): Starter(status: status, shaders: shaders, messages: pad.contains("told") ? said : [], hub: .scene(pad))
        default: Starter(status: status, shaders: shaders)
        }
        if let first = pad.first {
            (starter.controls.picked, starter.controls.situation) = (PadKind(rawValue: first).map { .pad($0) } ?? .keys, pad[1])
            if pad.contains("settings") { starter.controls.part = .settings }
            if pad.contains("round") { starter.controls.calibration = .scene }
        }
        starter.page = PageName.allCases.first { words.contains($0.rawValue) } ?? (scene == "preparing" ? .shaders : !pad.isEmpty ? .controls : scene.hasPrefix("updat") ? .mac : .game)
        let behind = words.compactMap { $0.wholeMatch(of: /([0-9]+)x([0-9]+)/) }.first.map { CGSize(width: Int($0.1)!, height: Int($0.2)!) } ?? Fit.first(on: CGSize(width: 1512, height: 884))
        Look.fit = Fit(window: behind, page: scene == "result" ? .result : install == nil ? .tabs : .install)
        let root: AnyView = switch scene {
        case _ where scene.hasPrefix("import="):
            AnyView(ImportSheet(model: SaveImport(try JSONDecoder().decode(SaveImport.Answer.self, from: Data(contentsOf: URL(filePath: String(scene.dropFirst(7))))))))
        case _ where scene.hasPrefix("back="):
            AnyView(BackSheet(choice: try JSONDecoder().decode(Versions.self, from: Data(contentsOf: URL(filePath: String(scene.dropFirst(5)))))))
        case _ where scene.hasPrefix("popup="):
            AnyView(MainWindow().overlay {
                GeometryReader { window in
                    let popup = [status!.popups, shaders?.popups].compactMap(\.?.list).joined().first { $0.id == scene.dropFirst(6) }!
                    PopupSheet.of(popup, room: window.size.height, played: words.contains("now") ? popup.log : nil)
                        .clipShape(.rect(cornerRadius: 16)).shadow(radius: 24).frame(maxWidth: .infinity, maxHeight: .infinity)
                }
                .background(.black.opacity(0.25)).ignoresSafeArea()
            })
        case _ where field != nil:
            AnyView(MainWindow().overlay {
                PadField(kind: PadKind(rawValue: pad[0])!, spot: .button(PadButton(rawValue: String(field!))!), controls: starter.controls).look(on: .popover)
                    .background { RoundedRectangle(cornerRadius: 14).fill(.card).shadow(radius: 18) }
            })
        case _ where pad.contains { $0.hasPrefix("key=") }:
            AnyView(MainWindow().overlay {
                KeyField(key: String(pad.first { $0.hasPrefix("key=") }!.dropFirst(4)), controls: starter.controls).look(on: .popover).background { RoundedRectangle(cornerRadius: 14).fill(.card).shadow(radius: 18) }
            })
        case _ where scene.hasPrefix("change"):
            AnyView(MainWindow().overlay {
                GeometryReader { window in
                    let words = scene.split(separator: "=").dropFirst().first?.split(separator: "/") ?? [], place = words.isEmpty ? nil : KeyEditor.Place(action: String(words[0]), slot: Int(words[1])!)
                    let waits = words.count > 2, told = status!.keys!.change!.told
                    let editor = KeyEditor(starter, waiting: waits ? place : nil, at: waits ? nil : place, said: told.isEmpty ? .nothing : .lost(told))
                    KeySheet(editor: editor, room: window.size.height).onAppear { if waits { editor.choose(place!) } }
                        .clipShape(.rect(cornerRadius: 16)).shadow(radius: 24).frame(maxWidth: .infinity, maxHeight: .infinity)
                }
                .background(.black.opacity(0.25)).ignoresSafeArea()
            })
        case "keys": AnyView(KeysPanel(title: "Keyboard and mouse", keys: status!.keys!))
        case "signs": AnyView(ExplainedPanel(options: status!.options.filter { ["input_guide", "first_person"].contains($0.id) }))
        case "effects": AnyView(EffectsPanel(options: ["heat_haze", "distance_blur", "depth_of_field", "vignette"].compactMap(status!.option)))
        case "ways": AnyView(ExplainedPanel(options: status!.options.filter { $0.id == "controller" }))
        case "log", "hung", "photos": AnyView(LogSheet(log: status!.logs.list[0], room: behind.height - Look.titleBar, inside: words.contains("open"), sharing: words.contains("open")))
        case "result": AnyView(LogSheet(log: status!.logs.list.first { !$0.benchmark.result.isEmpty } ?? status!.logs.list[0]))      // of a benchmark
        case "inside": AnyView(Contents(log: status!.logs.list[0]).padding().frame(width: Look.Sheet.width))
        case "benchmark": AnyView(BenchmarkSheet(benchmark: status!.benchmark))
        case "share": AnyView(BenchmarkPart(log: status!.logs.list[0]).padding().frame(width: Look.Sheet.width))
        case "messages": AnyView(Messages(list: said).fixedSize())
        case _ where scene.hasPrefix("install=log="): AnyView(LogFileSheet(file: URL(filePath: String(scene.dropFirst(12)))))
        case _ where scene.hasPrefix("guide="): AnyView(GuideWindow(repo: URL(filePath: String(scene.dropFirst(6)))))
        default: AnyView(MainWindow())
        }
        let sheet = ["log", "hung", "photos", "inside", "share", "benchmark", "messages", "import=", "back=", "install=log="].contains { scene.hasPrefix($0) }, looks = root.look().environment(starter).environment(\.controlActiveState, .key)
        let panel = ["keys", "signs", "ways"].contains(scene)
        var size = scene.hasPrefix("guide=") ? CGSize(width: 980.pt, height: 820.pt) : behind
        if sheet || panel { size = NSHostingView(rootView: looks.fixedSize()).fittingSize }
        let view = NSHostingView(rootView: looks.frame(width: size.width, height: size.height - (sheet || panel ? 0 : Look.titleBar), alignment: .top))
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
        if words.contains("below") {            // rolled down to its end
            func roll(_ view: NSView) { if let all = (view as? NSScrollView)?.documentView { all.scroll(CGPoint(x: 0, y: all.isFlipped ? all.frame.height : 0)) } else { view.subviews.forEach(roll) } }
            roll(whole)
            RunLoop.main.run(until: .now + 0.3)
        }
        guard let picture = whole.bitmapImageRepForCachingDisplay(in: whole.bounds) else { throw Trouble(text: "no picture") }
        whole.cacheDisplay(in: whole.bounds, to: picture)
        try picture.representation(using: .png, properties: [:])!.write(to: URL(filePath: words[3]))
        func scrolls(_ view: NSView) -> [NSScrollView] { (view as? NSScrollView).map { [$0] } ?? view.subviews.flatMap(scrolls) }
        let hidden = scrolls(whole).map { Int((($0.documentView?.frame.height ?? 0) - $0.contentView.bounds.height).rounded(.up)) }.filter { $0 > 0 }
        print("\(Int(size.width)) × \(Int(size.height)), \(Look.fit.percent) %, \(Look.fit.columns) columns" + (hidden.isEmpty ? "" : ", to scroll: \(hidden)"))
    }
}
