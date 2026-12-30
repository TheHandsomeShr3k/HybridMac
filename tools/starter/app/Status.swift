// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// What the core knows about this Mac and your settings (tools/starter/kern/fenster.py), field for field.
import Foundation

/// The value of an option: one of its names, or a number from a slider.
enum Setting: Codable, Hashable, Sendable {
    case name(String), number(Double)

    init(from decoder: Decoder) throws {
        let box = try decoder.singleValueContainer()
        self = if let number = try? box.decode(Double.self) { .number(number) } else { .name(try box.decode(String.self)) }
    }

    func encode(to encoder: Encoder) throws {
        var box = encoder.singleValueContainer()
        switch self {
        case .name(let name): try box.encode(name)
        case .number(let number): try box.encode(number)
        }
    }

    var name: String { if case .name(let name) = self { name } else { "" } }
    var number: Double? { if case .number(let number) = self { number } else { nil } }
}

struct Status: Decodable, Sendable {
    struct Missing: Decodable, Sendable, Hashable { let name, reason: String }
    /// `hanglog`: a sentence while the log for hangs of the graphics chip or the speed log is on. A core of an earlier version does not have it.
    struct Mac: Decodable, Sendable { let line: String; let missing: [Missing]; var hanglog: String? }
    /// `own`: what the private folder of this Mac has in it.
    struct Setup: Decodable, Sendable { let done, possible: Bool; let own: String; var amd: Makers? }
    /// The button beside Setup for FSR 4 and AMD Redstone (getAMD in Starter.swift). With `again` both are there, and it gets them anew.
    struct Makers: Decodable, Sendable { let title: String; let again: Bool }
    struct Profile: Decodable, Sendable, Identifiable { let id, name, note, label: String; let tested: Bool }
    struct Game: Decodable, Sendable { let ok: Bool; let reason, folder, file: String }
    struct Value: Decodable, Sendable, Identifiable, Hashable { let id, name, text, blocked: String; let rule: Bool }
    struct Span: Decodable, Sendable {
        let low, high, step: Double
        var times: Bool?        // 1.5× and not percent
    }
    /// A button that gets what an option needs (addFSR4 in Starter.swift). With `folder` it asks for a folder first.
    struct Remedy: Decodable, Sendable, Identifiable { let title: String; let folder: Bool; var id: String { title } }
    /// A button that changes another option, because this one has nothing to choose
    struct Instead: Decodable, Sendable { let title, option, value: String }
    struct Option: Decodable, Sendable, Identifiable {
        let id, title, card, text, shown, badge, remark: String
        let value: Setting
        let applies: Bool
        let values: [Value]
        let range: Span?
        let buttons: [Remedy]
        let instead: Instead?
        /// The button that gets FSR 4 and AMD Redstone from their makers (getAMD in Starter.swift). A core of an earlier version does not have it.
        var get: String?
    }
    struct Earlier: Decodable, Sendable, Identifiable { let id, label: String }
    /// The save of another port on this Mac that nobody has taken yet
    struct Offer: Decodable, Sendable { let path, port, label: String }
    struct Saves: Decodable, Sendable { let kind, text: String; let original: Bool; let earlier: [Earlier]; let offer: Offer?; let note: String? }
    struct Guard: Decodable, Sendable { let on: Bool; let text: String }
    struct Start: Decodable, Sendable { let ok: Bool; let reason: String }
    /// The built-in benchmark: Series X or Series S, and what to do in the game. `reason`: why it is not possible here, empty if it is.
    struct Benchmark: Decodable, Sendable { let values: [Value]; let steps: [String]; let chosen, reason, settings, shaders: String }
    /// `lost`: nobody has brought the last session to its end, because the Mac went off. It has no log yet
    struct Logs: Decodable, Sendable { let list: [SessionLog]; let bytes: Int; let unsaved: String; var lost: Bool? }
    struct Built: Decodable, Sendable, Identifiable { let id, commit, built: String }
    struct Original: Decodable, Sendable { let tag, commit: String; let ready: Bool }
    /// The most important keys. `shown`: the window has shown them on its own already. `spoken`: a row as VoiceOver says it.
    struct Keys: Decodable, Sendable {
        struct Row: Decodable, Sendable, Identifiable { let keys: [String]; let hold: Bool; let text, spoken: String; var id: String { spoken } }
        struct Group: Decodable, Sendable, Identifiable { let title: String; let rows: [Row]; var id: String { title } }
        let shown: Bool
        let hints: [String]
        let groups: [Group]
        let note: String
        /// The sheet "Change keys" (KeyBindings.swift). A core of an earlier version does not have it.
        struct Change: Decodable, Sendable {
            /// `stays`: this one never leaves its action.
            struct Key: Decodable, Sendable, Hashable { let id, name, spoken: String; let stays: Bool }
            /// `button`: the button of the game it presses, or "LeftStick"
            struct Row: Decodable, Sendable, Identifiable { let id, text, short: String; let hold: Bool; let keys: [Key]; let changed: Bool; var button: String? }
            struct Group: Decodable, Sendable, Identifiable { let id, title: String; let rows: [Row] }
            let blocked, note, told: String         // why it is not possible here, when a change counts, and which other action has just lost a key
            let own, most: Int
            let refused: [String: String]           // keys that cannot do anything else, and why
            let groups: [Group]
        }
        var change: Change?
    }
    struct Updates: Decodable, Sendable {
        let commit, date, base, version, previous: String
        let versions: [Built]
        let original: Original
        let auto: Bool?         // does it look for updates by itself?
        let note: String?       // what going back to the version before the last update does, or that somebody went back
        let unfinished: String?         // an update was stopped before its end: says so, and "Update" finishes it. "" = no
        var earlier: Bool?      // is there a version to go back to? Which ones there are says the core when somebody asks (Back.swift)
        /// The newest one that was built here, if it was never in use
        var unused: Built? { versions.first.flatMap { [version, previous].contains($0.id) ? nil : $0 } }
    }

    let mac: Mac
    let setup: Setup
    let profile, recommended, recommendation: String
    let profiles: [Profile]
    let game: Game
    let choice: [String: Setting]
    let notes: [String]
    let options: [Option]
    let size: String
    let saves: Saves?
    let `guard`: Guard
    let start: Start
    let benchmark: Benchmark
    let blocked: String
    let running: Bool
    let logs: Logs
    let keys: Keys?
    let updates: Updates?
    var popups: Popups?         // see Popups.swift
    var controller: Controller?         // see Controller.swift

    /// What this Mac can do, in a few words
    var able: String {
        mac.missing.isEmpty ? setup.done ? "Everything available" : "This chip can do everything" : "\(mac.missing.count) not available here"
    }
    func option(_ id: String) -> Option? { options.first { $0.id == id } }
    func options(on card: String) -> [Option] { options.filter { $0.card == card } }
}

struct SessionLog: Decodable, Sendable, Identifiable {
    struct File: Decodable, Sendable, Identifiable { let name: String; let bytes: Int; var id: String { name } }
    /// `chip` and `next`: how long the graphics chip needs for a frame, and the time from one frame to the next, in ms. `rows`: for every
    /// minute the FPS, the median in ms and how busy the chip was, in %. In `text` the number that matters stands between **.
    struct Numbers: Decodable, Sendable {
        let text: String
        let chip, next: Double
        let rows: [[Double]]
    }
    struct Benchmark: Decodable, Sendable {
        struct Scene: Decodable, Sendable, Identifiable { let id, name: String }
        let reason: String      // why this session makes none, empty if it does
        let builtin: String     // the console, if this was the built-in benchmark
        let result: String      // in one line, empty if there is none
        let scenes: [Scene]
        let numbers: Numbers?   // only of the built-in benchmark, and only if it has a result
    }
    let path, name, day, version, level, note, summary: String
    let bytes, seconds: Int
    let hours: Int?             // so long after its last change it is deleted, 0 if it is not
    let fps: Double?
    let files: [File]
    let benchmark: Benchmark
    var id: String { name }
    var url: URL { URL(filePath: path) }
    var line: String {
        let minutes = seconds < 90 ? "\(seconds) seconds" : "\(Int((Double(seconds) / 60).rounded())) minutes"
        return [minutes, fps.map { $0.formatted(.number.precision(.fractionLength(1)).locale(.english)) + " FPS" }, bytes.asSize]
            .compactMap { $0 }.joined(separator: " · ")
    }
}

/// Numbers look the same everywhere in the window, whatever region the Mac is set to: the core writes them in English.
extension Locale { static let english = Locale(identifier: "en_US") }

extension Int {
    var asSize: String { Int64(self).formatted(.byteCount(style: .file).locale(.english)) }
    var asCount: String { formatted(.number.locale(.english)) }
}

/// How far the shaders of this Mac are (tools/shader-werkstatt).
struct Shaders: Decodable, Sendable {
    let ok, done, running: Bool
    let ready, total: Int
    let text: String
    /// Everything is there but a small part: the few programs with fixes of their own, or the packed file. `ready` is 0 until the workshop has counted them.
    let small: Bool?
    /// What is there fits this version, and the workshop can make some of it faster now.
    let faster: Bool?
    /// A new version has not looked into the game's shader pack yet, and may know more of them.
    let unread: Bool?
    /// The game starts only after "Make native": this version needs shaders that are not there. Only the workshop decides that. A core of an earlier version has none of these four.
    let must: Bool?
    /// Why, and how long it takes. Without `must`: why the game starts although they are not made.
    let why: String?
    /// What the player has to do before "Make native" can work: "space" on the disk, "setup" once more, or nothing.
    let fix: String?
    let popups: Status.Popups?          // see Popups.swift

    var usable: Bool { done || small == true || faster == true }
    /// A click on "Make native" is due. Not while it cannot work yet (`ok`), then `text` says why.
    var due: Bool { ok && (!done || unread == true) }
    /// Shaders are missing that this version needs, on a Mac that had them all before. Whether the game waits for them says `must`.
    var lacking: Bool { !(why ?? "").isEmpty }
    /// What there is to say below the count, nothing when everything is ready
    var hint: String { fix == "space" ? why ?? "" : done && unread != true ? "" : text }
    /// Not many are missing, and nobody has counted them yet: the few programs with fixes, or what has to be made in another way although the old ones still run.
    var butFew: Bool { small == true && ready == 0 || faster == true && lacking }
    var count: String { "\(butFew ? "All but a few" : ready.asCount) of \(total.asCount) ready for this graphics chip" }
}
