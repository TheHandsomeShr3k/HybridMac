// swiftc tools/macos/{launcher/Launch,tests/Launcher}.swift -o target/test-launcher && target/test-launcher
import Foundation

@main
struct LauncherTests {
    static func main() throws {
        precondition(Settings.validCustomKey("WINMAC_OVERRIDE_2"))
        precondition(!Settings.validCustomKey("WINMAC_BAD; echo"))
        precondition(!Settings.validCustomKey("PATH"))
        let fm = FileManager.default
        let temp = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let repo = temp.appendingPathComponent("Test repo")
        let scripts = repo.appendingPathComponent("tools/macos")
        try fm.createDirectory(at: scripts, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: temp) }
        for file in ["repro-native.sh", "play-main-mac.sh", "rays-compute.sh", "rays.sh"] {
            try fm.copyItem(at: URL(fileURLWithPath: "tools/macos/" + file), to: scripts.appendingPathComponent(file))
        }
        let stub = scripts.appendingPathComponent("winmac.sh")
        try """
        #!/bin/bash
        printf '%s\\n' "$@" "$WINMAC_GAME_DIR" "$WINMAC_KEYS" "$WINMAC_BVH_BRANCH" "$WINMAC_METAL_HITCH_MS"
        """.write(to: stub, atomically: true, encoding: .utf8)
        try fm.setAttributes([.posixPermissions: 0o755], ofItemAtPath: stub.path)
        let exe = temp.appendingPathComponent("Player's Game.exe")
        try Data().write(to: exe)
        var settings = Settings(exe: exe.path, folder: temp.path)
        let aspect = "WINMAC_METAL_ASPECT_16_9"
        precondition(settings.environment[aspect] == nil)
        settings.extra[aspect] = "0"
        settings.migrateAspectRatio()
        precondition(settings.extra[aspect] == nil && settings.values[aspect] == "0")
        precondition(settings.process(root: repo).environment?[aspect] == "0")
        precondition(settings.command.contains("WINMAC_METAL_ASPECT_16_9='0'"))
        settings.values[aspect] = nil
        settings.extra[aspect] = "1"
        settings.migrateAspectRatio()
        precondition(settings.extra[aspect] == nil && settings.environment[aspect] == nil)
        precondition(settings.problem(root: repo) == nil)
        settings.folder = repo.path
        precondition(settings.problem(root: repo) != nil)
        settings.folder = temp.path
        settings.values = ["WINMAC_KEYS": "", "RAYS": "compute", "WINMAC_CONSOLE": "series-x",
                           "WINMAC_BVH_BRANCH": "4", "WINMAC_FIDELITYFX_METALFX": "spatial", "WINMAC_METALFX_FG": "1"]
        settings.keepLog = true
        settings = try JSONDecoder().decode(Settings.self, from: JSONEncoder().encode(settings))
        precondition(settings.environment["WINMAC_METALFX_FG"] == nil)
        func run(_ p: Process) throws -> String {
            let pipe = Pipe()
            p.standardOutput = pipe
            try p.run()
            let output = pipe.fileHandleForReading.readDataToEndOfFile()
            p.waitUntilExit()
            precondition(p.terminationStatus == 0)
            return String(decoding: output, as: UTF8.self)
        }
        let setup = repo.appendingPathComponent("setup.sh")
        try """
        [[ -f ./tools/macos/winmac.sh ]] || exit 1
        printf '%s\\n' "$GPTK_DMG" "$WINMAC_SKIP_LAUNCHER_BUILD"
        """.write(to: setup, atomically: true, encoding: .utf8)
        let image = temp.appendingPathComponent("Player's Toolkit.dmg")
        let install = try run(Settings.setupProcess(root: repo, dmg: image))
        precondition(install == "\(image.path)\n1\n", install)
        let actual = try run(settings.process(root: repo))
        let wine = "Z:" + exe.path.replacingOccurrences(of: "/", with: "\\")
        precondition(actual == "run\n--execute\n\(wine)\n--console\nseries-x\n\(settings.environment["WINMAC_GAME_DIR"]!)\n\n4\n100\n", actual)
        let copy = Process()
        copy.currentDirectoryURL = repo
        copy.executableURL = URL(fileURLWithPath: "/bin/bash")
        copy.arguments = ["-c", settings.command]
        let pasted = try run(copy)
        precondition(actual == pasted)
        // Old preferences may still select the retired launcher backend.
        var legacy = try JSONSerialization.jsonObject(with: JSONEncoder().encode(settings)) as! [String: Any]
        legacy["metal"] = false
        legacy["extra"] = ["WINMAC_GPU": "d3dmetal"]
        let restored = try JSONDecoder().decode(Settings.self, from: JSONSerialization.data(withJSONObject: legacy))
        precondition(restored.arguments == ["tools/macos/repro-native.sh", exe.path])
        precondition(restored.process(root: repo).environment?["WINMAC_GPU"] == "metal")
        precondition(restored.command.contains("WINMAC_GPU='metal'"))
        precondition(restored.environment["RAYS"] == "compute" && restored.keepLog)
        // Exercise real shader discovery with the project sources and a stub game.
        let pack = URL(fileURLWithPath: "shaders/replace", isDirectory: true)
        try fm.createDirectory(at: repo.appendingPathComponent("shaders"), withIntermediateDirectories: true)
        try fm.createSymbolicLink(at: repo.appendingPathComponent("shaders/replace"), withDestinationURL: pack)
        try """
        #!/bin/bash
        printf '%s\\n' "$RAYS" "$RAYS_PLUS" "$WINMAC_METAL_RT" "$WINMAC_RAY_SKIP" "$WINMAC_SHADER_REPLACE"
        """.write(to: stub, atomically: false, encoding: .utf8)
        settings.values["RAYS"] = "1"
        settings.values["RAYS_PLUS"] = "0"
        settings.extra = ["WINMAC_SHADER_REPLACE": "off", "WINMAC_SHADER_REPLACE_DIR": "/missing",
                          "WINMAC_METAL_RT": "0", "WINMAC_RAY_SKIP": "shadow"]
        let hardware = try run(settings.process(root: repo))
        let lines = hardware.components(separatedBy: "\n")
        precondition(Array(lines.prefix(4)) == ["1", "1", "only", "0"])
        let hashes = Set(lines[4].components(separatedBy: ","))
        for dir in [pack, pack.appendingPathComponent("rt")] {
            for name in try fm.contentsOfDirectory(atPath: dir.path) where name.hasSuffix(".compute.hlsl") {
                precondition(hashes.contains(String(name.prefix(16))))
            }
        }
        precondition(hashes.count >= 72)
        let hardwareCopy = Process()
        hardwareCopy.currentDirectoryURL = repo
        hardwareCopy.executableURL = URL(fileURLWithPath: "/bin/bash")
        hardwareCopy.arguments = ["-c", settings.command]
        hardwareCopy.environment = Settings.baseEnvironment.merging(settings.extra) { _, override in override }
        let copiedHardware = try run(hardwareCopy)
        precondition(copiedHardware == hardware)
        settings.values["RAYS"] = "0"
        precondition(settings.environment["RAYS_PLUS"] == nil)
        precondition(settings.environment["WINMAC_SHADER_REPLACE"] == "off")
        settings.extra = [:]
        let fill = try run(settings.process(root: repo))
        precondition(fill == "0\n\n\nactivate,shadow\n\n")
        settings.values["RAYS"] = "compute"
        let compute = try run(settings.process(root: repo))
        precondition(compute.hasPrefix("compute\n\n\n0\n") && compute.split(separator: ",").count == 8)
        try """
        #!/bin/bash
        echo "$WINMAC_UPSCALER_MODE"
        """.write(to: stub, atomically: false, encoding: .utf8)
        settings = Settings(exe: exe.path, folder: temp.path)
        let launch = settings.process(root: repo)
        launch.environment?.removeValue(forKey: renderQuality.id)
        let mode = try run(launch)
        precondition(mode == "balanced\n")
        for override in ["quality", "60%"] {
            settings.values[renderQuality.id] = override
            let explicit = try run(settings.process(root: repo))
            precondition(explicit == override + "\n")
        }
        print("Launcher tests passed with \(hashes.count) hardware replacements")
    }
}
