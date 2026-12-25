// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
import SwiftUI

struct GameCard: View {
    @Environment(Starter.self) private var starter
    let status: Status

    var body: some View {
        Card(title: "Game", symbol: "gamecontroller") {
            HStack(spacing: 8) {
                Image(systemName: status.game.ok ? "checkmark.circle.fill" : "questionmark.circle")
                    .foregroundStyle(status.game.ok ? AnyShapeStyle(.green) : AnyShapeStyle(.secondary))
                VStack(alignment: .leading, spacing: 2) {
                    if !status.game.folder.isEmpty { Text(status.game.folder).lineLimit(1).truncationMode(.middle) }
                    if !status.game.ok { Caption(status.game.reason) }
                }
                Spacer(minLength: 12)
                Button(status.game.folder.isEmpty ? "Choose game…" : "Change…", action: starter.chooseGame)
            }
            if let saves = status.saves { SavesRow(saves: saves) }
            Divider()
            ForEach(status.options(on: "game")) { option in
                OptionRow(option: option)
                if ["version", "controller"].contains(option.id), let text = option.values.first(where: { $0.id == starter.value(option).name })?.text { Caption(text) }
            }
        }
    }
}

/// Which save the next start uses. The game always plays on a copy.
struct SavesRow: View {
    @Environment(Starter.self) private var starter
    let saves: Status.Saves

    var body: some View {
        let back = saves.kind == "session" || !saves.earlier.isEmpty
        if back { Caption(saves.text) }                              // beside two buttons it would become a narrow column
        HStack {
            if back {
                Menu("Go back…") {
                    if saves.kind == "session" { Button(saves.original ? "To your original save" : "To a new game") { starter.useSave("original") } }
                    if saves.kind == "session", let offer = saves.offer { Button("To the save of your WinMac, \(offer.label)") { starter.take(save: offer.path) } }
                    if !saves.earlier.isEmpty {
                        Section("Before the session of") {
                            ForEach(saves.earlier) { earlier in Button(earlier.label) { starter.useSave("restore", earlier.id) } }
                        }
                    }
                }
                .fixedSize()
            } else {
                Caption(saves.text)
            }
            Spacer(minLength: 12)
            Button("Choose save…", action: starter.chooseSave)
                .help("Takes over a save you already have, for example from WinMac. It is copied, and the folder you choose is never changed.")
        }
        if saves.kind != "session", let offer = saves.offer {
            HStack {
                Caption("Your WinMac has a save from \(offer.label).")
                Spacer(minLength: 12)
                Button("Use this save") { starter.take(save: offer.path) }
            }
        }
    }
}

struct PictureCard: View {
    let status: Status

    var body: some View {
        Card(title: "Picture", symbol: "display") {
            if status.size.isEmpty { Caption("Original uses its own settings.") }
            ForEach(status.options(on: "picture")) { OptionRow(option: $0) }
            if !status.size.isEmpty { Caption(status.size + ". Never below 1280 × 720.") }
        }
    }
}

struct ShaderCard: View {
    @Environment(Starter.self) private var starter
    let status: Status

    var body: some View {
        let shaders = starter.shaders, working = starter.work == .shaders
        Card(title: "Shaders", symbol: "wand.and.stars") {
            if working {
                ProgressLine()
            } else if let shaders, shaders.total > 0 {
                HStack {
                    Image(systemName: shaders.done ? "checkmark.circle.fill" : "clock").foregroundStyle(shaders.done ? .green : .secondary)
                    Text(shaders.count)
                }
            }
            if !working, let shaders, !shaders.hint.isEmpty { Caption(shaders.hint) }
            HStack {
                if working {
                    Button("Pause", action: starter.stop).disabled(starter.stopping)
                    Caption("What is finished stays. You can go on later.")
                } else {
                    Button("Make native") { starter.prepareShaders(all: true) }
                        .help("Translates the shaders of your own copy of the game for exactly this graphics chip. Nothing leaves this Mac.")
                    Button("Prewarm") { starter.prepareShaders(all: false) }
                        .help("Only builds the pipelines again, for example after an update of macOS.")
                }
            }
            .disabled(shaders?.ok != true || starter.busy && !working)
            ForEach(status.options(on: "shaders")) { OptionRow(option: $0) }.disabled(starter.busy)
        }
    }
}

/// The progress line of whatever is running.
struct ProgressLine: View {
    @Environment(Starter.self) private var starter

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if let now = starter.progress, let ready = now.fertig, let total = now.gesamt, total > 0 {
                ProgressView(value: Double(min(ready, total)), total: Double(total))
            } else {
                ProgressView().progressViewStyle(.linear)
            }
            Caption(starter.progress?.text ?? starter.messages.last?.text ?? "Starting…").monospacedDigit()
        }
    }
}

struct BenchmarkCard: View {
    @Held private var asking = false
    let benchmark: Status.Benchmark

    var body: some View {
        Card(title: "Benchmark", symbol: "speedometer") {
            Caption("How fast is this Mac? 4 minutes with a save and settings that are the same for everyone, so the numbers can be compared.")
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Button("Benchmark…") { asking = true }.fixedSize().disabled(!benchmark.reason.isEmpty)
                if !benchmark.reason.isEmpty { Caption(benchmark.reason) }
            }
        }
        .sheet(isPresented: $asking) { BenchmarkSheet(benchmark: benchmark) }
    }
}

struct LogCard: View {
    @Environment(Starter.self) private var starter
    @Held private var deleting = false
    let status: Status

    var body: some View {
        let options = status.options(on: "log"), on = options.first.map { starter.value($0).name == "on" } ?? false
        Card(title: "Session log", symbol: "doc.text.magnifyingglass") {
            ForEach(options.filter { on || $0.id == "log" }) { option in
                OptionRow(option: option)
                if option.id == "log_level", let text = option.values.first(where: { $0.id == starter.value(option).name })?.text { Caption(text) }
            }
            if !on { Caption("Records how a session ran, as one ZIP file to look at or to share. Nothing is sent by itself.") }
            HStack {
                if !status.logs.unsaved.isEmpty {
                    Button("Save log of the last session") { starter.saveLog(of: status.logs.unsaved) }
                }
                if !status.logs.list.isEmpty {
                    Menu("\(status.logs.list.count == 1 ? "1 log" : "\(status.logs.list.count) logs"), \(status.logs.bytes.asSize)") {
                        ForEach(status.logs.list) { log in
                            Button("\(log.day) · \(log.benchmark.builtin.isEmpty ? "" : "Benchmark · ")\(log.version) · \(log.line)") { starter.openLog = log }
                        }
                        Divider()
                        Button("Delete logs…", role: .destructive) { deleting = true }
                    }
                    .fixedSize()
                }
            }
            .disabled(starter.busy)
        }
        .confirmationDialog("Delete all session logs?", isPresented: $deleting) {
            Button("Delete logs", role: .destructive, action: starter.deleteLogs)
        } message: { Text("They cannot be brought back.") }
    }
}

struct SetupCard: View {
    @Environment(Starter.self) private var starter
    let setup: Status.Setup

    var body: some View {
        Card(title: "Setup", symbol: "wrench.and.screwdriver") {
            HStack {
                Button("Private folder…", action: starter.choosePrivateFolder)
                    .help("Choose the folder nur-lokal from your other Mac, or a folder around it. It is copied; nothing here is overwritten or deleted.")
                Button("Setup…", action: starter.openSetup).disabled(!setup.possible)
                    .help("Checks this Mac and builds what is missing. It opens in Terminal and asks before it downloads anything.")
            }
            Caption(setup.own.isEmpty ? "Coming from another Mac? Its private folder can bring FSR 4 and finer settings. Most people have none and need none."
                    : "Your private folder has: \(setup.own).")
        }
    }
}

struct UpdateCard: View {
    @Environment(Starter.self) private var starter
    let updates: Status.Updates

    var body: some View {
        let isNew = starter.update?.state == "new", unused = updates.versions.first.flatMap { [updates.version, updates.previous].contains($0.id) ? nil : $0 }
        Card(title: "Updates", symbol: "arrow.down.circle") {
            HStack {
                Text("HybridMac")
                if !updates.commit.isEmpty { Text("\(updates.commit) · \(updates.date)").font(.callout).foregroundStyle(.secondary).lineLimit(1) }
                Spacer(minLength: 12)
                Button("Check for updates", action: starter.checkForUpdates).disabled(starter.busy)
            }
            if starter.work == .updating { Working() } else {
                if let update = starter.update { Findings(message: update) }
                if isNew || unused != nil || !updates.previous.isEmpty {
                    HStack {
                        if isNew { Button("Update", action: starter.install) }
                        if let unused { Button("Use the new version", action: { starter.use(version: unused.id) }).help("Built \(unused.built), not in use yet") }
                        if !updates.previous.isEmpty { Button("Go back to previous version", action: starter.goBack) }
                    }
                }
            }
            Caption("Made by bobaknabe, based on WinMac \(updates.base) by sahib453 and contributors."
                    + (updates.original.ready ? " The original \(updates.original.tag) is installed alongside: choose it under Version." : ""))
        }
        .disabled(starter.busy && starter.work != .updating || starter.checking)
    }
}

/// An update at work. Stopping it leaves the version in use as it is.
struct Working: View {
    @Environment(Starter.self) private var starter

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            ProgressLine()
            Button("Stop", action: starter.stop).disabled(starter.stopping)
        }
    }
}

/// What an update check found. The text comes from GitHub and is only shown, links in it are not opened.
struct Findings: View {
    let message: Message

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Caption(message.text ?? "")
            if let subjects = message.subjects, !subjects.isEmpty {
                DisclosureGroup("What's new") {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 2) {
                            ForEach(Array(subjects.enumerated()), id: \.offset) { Text(verbatim: "• " + $0.element) }
                        }
                        .font(.callout).frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .frame(maxHeight: 140)
                }
            }
        }
    }
}
