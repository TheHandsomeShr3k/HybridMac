import Foundation

struct Option: Identifiable {
    let id: String
    let name: String
    let choices: [(String, String)]
    let hint: String
    var defaultLabel: String {
        switch id {
        case "WINMAC_CONSOLE": "Series S (default)"
        case "WINMAC_METAL_ASPECT_16_9": "Fit 16:9 (default)"
        case "WINMAC_UPSCALER_MODE": "Balanced (58%)"
        case "WINMAC_OUTPUT": "Game default"
        case "RAYS": "Automatic"
        case "WINMAC_KEYS", "WINMAC_METALFX_FG_CLEAN": "On (default)"
        case "WINMAC_METALFX_FG": "Off (default)"
        default: "Default"
        }
    }
    init(_ key: String, _ name: String, _ values: String = "1:On|0:Off", _ hint: String = "") {
        id = ["RAYS", "RAYS_PLUS"].contains(key) ? key : "WINMAC_" + key
        self.name = name
        self.hint = hint
        choices = values.components(separatedBy: "|").map {
            let parts = $0.components(separatedBy: ":")
            return (parts[0], parts.last!)
        }
    }
}

let quick = [
    Option("CONSOLE", "Console profile", "series-x:Series X", "Series X needs more memory and GPU power."),
    Option("OUTPUT", "Output size", "1280x720:1280 × 720|1664x936:1664 × 936|1920x1080:1920 × 1080|2560x1440:2560 × 1440|3840x2160:3840 × 2160", "Series S normally outputs 1920 × 1080."),
    Option("RAYS", "Lighting", "0:No rays (fill)|1:Hardware rays|compute:Compute rays|hybrid:Hybrid (experimental)")
]
let renderQuality = Option("UPSCALER_MODE", "Render quality",
    "quality:Quality|" + (59...66).map { "\($0)%" }.joined(separator: "|"),
    "Balanced (58%) is the default. Quality uses the game’s original render size.")
let upscaler = Option("FIDELITYFX_METALFX", "Upscaler",
    "fsr4-lite:FSR 4 Lite|temporal:MetalFX Temporal|spatial:MetalFX Spatial|bilinear:Bilinear|0:Game")
let display = [
    upscaler,
    renderQuality,
    Option("METALFX_FG", "Frame generation", "1:On|0:Off", "One made picture between every two real ones: it looks smoother, the game gets no faster. Costs GPU time and a little input delay, and fast pans can show streaks. Requires macOS 26 and a temporal upscaler."),
    Option("METALFX_FG_CLEAN", "FG motion clean-up", "1:On|0:Off", "Mended motion vectors for frame generation, for less flicker around moving things."),
    Option("METAL_ASPECT_16_9", "Aspect ratio", "0:Stretch to fill", "Fit keeps the picture in proportion with black bars where needed. Stretch fills the window or fullscreen display."),
    Option("METAL_PRESENT_FILTER", "Scaling filter", "nearest:Nearest|linear:Linear|metalfx:MetalFX"),
    Option("METAL_RETINA", "Retina resolution", "1:On|0:Off", "Try Off if the window stays black."),
    Option("METAL_FPS_OVERLAY", "Frame rate and shader progress"),
    Option("METAL_HUD_SCALE", "Counter size", "1|2|3|4|5|6"),
    Option("SETTINGS_MENU", "In-game settings (F10)")
]
func percentages(_ low: Int) -> String {
    stride(from: low, through: 150, by: 10).map { "\(Double($0)/100):\($0)%" }.joined(separator: "|")
}
let world = [
    Option("CROWD_DENSITY", "Crowds", percentages(0)),
    Option("TRAFFIC_DENSITY", "Traffic", percentages(0)),
    Option("DRAW_SCALE", "Draw distance", percentages(20))
]
let inputOptions = [
    Option("KEYS", "Press Enter on startup", ":Off", "By default, presses Enter after 20, 30 and 40 seconds."),
    Option("KEYMAP", "Keyboard layout", "pc:PC|legacy:Legacy"),
    Option("MOUSE_PAD", "Mouse look"),
    Option("MOUSE_SENS", "Mouse speed", "0.5|0.75|1|1.25|1.5|1.75|2|2.5|3"),
    Option("MOUSE_DEADZONE", "Mouse dead zone", "0|0.05|0.1|0.15|0.2|0.25|0.3"),
    Option("STEER_RAMP", "Gradual steering"),
    Option("STICK_DEADZONE", "Stick dead zone", "0|0.05|0.1|0.15|0.2|0.25|0.3"),
    Option("PAD_RUMBLE", "Controller vibration")
]
let memoryOptions = [
    Option("SET", "Memory preset", "16gb:16 GB Mac", "Use the 16 GB preset on Macs with 16 GB of memory."),
    Option("METAL_TEX_MIP_DROP", "Texture levels to skip", "0|1|2|3", "Higher values save memory and soften textures."),
    Option("METAL_BUDGET_GB", "Metal budget (GB)", (4...48).map(String.init).joined(separator: "|")),
    Option("METAL_GOVERNOR", "Release unused textures"),
    Option("METAL_NO_APP_NAP", "Prevent App Nap"),
    Option("METAL_NO_CACHE", "Bypass shader cache"),
    Option("DIAGNOSTICS", "Build with diagnostics")
]
let compute = [Option("COMPUTE_PACK", "Bundled compute helpers"), Option("BVH_BRANCH", "Traversal mode", "2:Previous|3:Standard|4:Experimental")]
let hybrid = [Option("RAYS_PLUS", "Load all replacements")]
let allOptions = quick + display + world + inputOptions + memoryOptions + compute + hybrid

struct Settings: Codable {
    var exe = ""
    var folder = ""
    var profile = ""
    var keepLog = false
    var values: [String: String] = [:]
    var extra: [String: String] = [:]

    // The switch could previously be saved as a custom Advanced override.
    mutating func migrateAspectRatio() {
        let key = "WINMAC_METAL_ASPECT_16_9"
        if let old = extra.removeValue(forKey: key), values[key] == nil, old == "0" {
            values[key] = old
        }
    }

    static func validCustomKey(_ name: String) -> Bool {
        name.range(of: #"^WINMAC_[A-Z0-9_]+$"#, options: .regularExpression) != nil && !name.contains("\n")
    }

    func supportsOutput(_ size: String) -> Bool {
        values["WINMAC_CONSOLE"] == "series-x" || !["2560x1440", "3840x2160"].contains(size)
    }

    var hardwareRays: Bool { values["RAYS"] == "1" }

    var seriesX1080: Bool {
        values["WINMAC_CONSOLE"] == "series-x" && values["WINMAC_OUTPUT"] == "1920x1080"
    }

    var wantsFSR: Bool { values[upscaler.id] == "fsr4-lite" }

    var fixedTemporalSize: Bool {
        seriesX1080 && (wantsFSR || values[upscaler.id] == "temporal")
    }

    func hint(for option: Option) -> String {
        switch option.id {
        case "RAYS": return lightingHint
        case upscaler.id:
            if wantsFSR {
                if !seriesX1080 { return "To use FSR 4 Lite, select Series X and 1920 × 1080 on Play. The standard temporal path is selected for other settings." }
                return "FSR 4.1.2 INT8 Lite uses the optional M5 bridge. MetalFX Temporal takes over if FSR is unavailable. Changes apply on the next launch."
            }
            return "FSR 4 Lite requires Series X and 1920 × 1080 on Play. Changes apply on the next launch."
        case renderQuality.id where fixedTemporalSize:
            return "The Series X temporal path uses a fixed 1280 × 720 input."
        default: return option.hint
        }
    }

    func fixedLabel(for option: Option) -> String? {
        if fixedTemporalSize && option.id == renderQuality.id { return "1280 × 720" }
        return nil
    }

    var lightingHint: String {
        switch values["RAYS"] {
        case "0": "Usually fastest overall. Even fill lighting without ray tracing."
        case "1": "Usually the fastest ray tracing on supported Macs. Uses Metal ray queries."
        case "compute": "Slower ray tracing without hardware ray queries. Try 1280 × 720 for better performance."
        case "hybrid": "Experimental. Combines hardware and compute rays and runs both builders."
        default: "Normally uses fill lighting. Choose No rays for speed or Hardware rays for fast ray tracing."
        }
    }

    // Let rays.sh discover the full pack even when a saved override or a parent
    // shell specifies a partial list, an external folder or disabled tracing.
    var ignoredOverrides: [String] {
        hardwareRays ? ["WINMAC_SHADER_REPLACE", "WINMAC_SHADER_REPLACE_DIR", "WINMAC_METAL_RT",
                        "WINMAC_RAY_SKIP", "WINMAC_AMBIENT", "WINMAC_ALPHA_LIGHT"] : []
    }

    var active: [Option] {
        var options = quick + display + world + inputOptions + memoryOptions
        switch values["RAYS"] {
        case "compute": options += compute
        case "hybrid": options += hybrid
        default: break
        }
        // Frame generation takes the depth and motion a temporal upscale gets, FSR 4's as well as MetalFX's (WinMac 2d891d0).
        if !ProcessInfo.processInfo.isOperatingSystemAtLeast(.init(majorVersion: 26, minorVersion: 0, patchVersion: 0))
            || (!wantsFSR && (values[upscaler.id] ?? "temporal") != "temporal") {
            options.removeAll { $0.id.hasPrefix("WINMAC_METALFX_FG") }
        }
        if values["WINMAC_METALFX_FG"] != "1" { options.removeAll { $0.id == "WINMAC_METALFX_FG_CLEAN" } }
        if fixedTemporalSize { options.removeAll { $0.id == renderQuality.id } }
        return options
    }

    var environment: [String: String] {
        let keys = Set(active.map(\.id))
        var result = values.filter { keys.contains($0.key) }
        if !profile.isEmpty { result["WINMAC_TITLE_PROFILE"] = profile }
        if !folder.isEmpty { result["WINMAC_GAME_DIR"] = "Z:" + folder.replacingOccurrences(of: "/", with: "\\") }
        if keepLog { result["WINMAC_METAL_HITCH_MS"] = "100" }
        result.merge(extra.filter { $0.key == "WINEMSYNC" || Self.validCustomKey($0.key) }) { _, new in new }
        // The FSR choice is a launcher preference. Both temporal implementations
        // receive the title's depth, motion and jitter via the same interface.
        if let selection = values[upscaler.id] {
            result[upscaler.id] = wantsFSR ? "temporal" : selection
            result["WINMAC_FSR4"] = wantsFSR && seriesX1080 ? "412" : "0"
            result["WINMAC_SERIES_X_TEMPORAL"] = fixedTemporalSize ? "1" : "0"
        }
        result["WINMAC_GPU"] = "metal"
        if hardwareRays {
            result["RAYS_PLUS"] = "1"
            for key in ignoredOverrides { result.removeValue(forKey: key) }
        }
        return result
    }

    var arguments: [String] { ["tools/macos/repro-native.sh", exe] }

    var command: String {
        func quote(_ s: String) -> String { "'" + s.replacingOccurrences(of: "'", with: "'\\''") + "'" }
        let unset = ignoredOverrides.isEmpty ? [] : ["env"] + ignoredOverrides.flatMap { ["-u", $0] }
        return (unset + environment.sorted { $0.key < $1.key }.map { $0.key + "=" + quote($0.value) }
            + arguments.map(quote)).joined(separator: " ")
    }

    func problem(root: URL) -> String? {
        let fm = FileManager.default
        let base = root.resolvingSymlinksInPath().path.lowercased()
        for file in [exe, folder, profile] where !file.isEmpty {
            let path = URL(fileURLWithPath: file).resolvingSymlinksInPath().path.lowercased()
            if path == base || path.hasPrefix(base + "/") { return "Keep game files and profiles outside the WinMac folder." }
            var dir: ObjCBool = false
            if !fm.fileExists(atPath: file, isDirectory: &dir) || !fm.isReadableFile(atPath: file) || dir.boolValue != (file == folder) {
                return "Choose a readable path for \(file)."
            }
        }
        if !fm.isExecutableFile(atPath: root.appendingPathComponent(arguments[0]).path) {
            return "Keep WinMac.app in the main WinMac folder next to setup.sh."
        }
        if exe.isEmpty || !exe.lowercased().hasSuffix(".exe") { return "Choose your game’s .exe file." }
        if folder.isEmpty { return "Choose your game folder." }
        return nil
    }

    func process(root: URL) -> Process {
        let p = Process()
        p.currentDirectoryURL = root
        p.executableURL = root.appendingPathComponent(arguments[0])
        p.arguments = Array(arguments.dropFirst())
        var base = Self.baseEnvironment
        for key in ignoredOverrides { base.removeValue(forKey: key) }
        p.environment = base.merging(environment) { _, new in new }
        return p
    }

    static var baseEnvironment: [String: String] {
        var env = ProcessInfo.processInfo.environment
        env["PATH"] = "/opt/homebrew/bin:/usr/local/bin:\(NSHomeDirectory())/.cargo/bin:" + (env["PATH"] ?? "/usr/bin:/bin:/usr/sbin:/sbin")
        return env
    }

    static func setupProcess(root: URL, dmg: URL?) -> Process {
        let p = Process()
        p.currentDirectoryURL = root
        p.executableURL = URL(fileURLWithPath: "/bin/zsh")
        p.arguments = [root.appendingPathComponent("setup.sh").path]
        var env = baseEnvironment
        env["WINMAC_SKIP_LAUNCHER_BUILD"] = "1"
        if let dmg { env["GPTK_DMG"] = dmg.path }
        p.environment = env
        return p
    }
}
