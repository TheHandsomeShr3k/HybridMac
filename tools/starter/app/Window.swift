// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// One window: this Mac, the profile, the cards, and at the bottom the one big button.
import SwiftUI

struct MainWindow: View {
    @Environment(Starter.self) private var starter
    @Held private var dropping = false

    var body: some View {
        @Bindable var starter = starter
        VStack(spacing: 0) {
            if let status = starter.status {
                ScrollView { Cards(status: status).padding(20) }
                Divider()
                Footer(status: status)
            } else if starter.core == nil {
                ContentUnavailableView("HybridMac cannot find its files", systemImage: "folder.badge.questionmark",
                                       description: Text("The folder WinMac-Hybrid was moved or deleted. Open Start.command in it once, then this app finds it again."))
            } else {
                ProgressView("Looking at this Mac…").frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .task { await starter.open() }
        .task { await starter.loadShaders() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            if starter.status != nil, !starter.busy { Task { await starter.load() } }
        }
        .dropDestination(for: URL.self) { urls, _ in
            guard let url = urls.first, !starter.busy else { return false }
            if url.hasDirectoryPath { starter.use(privateFolder: url) } else { starter.choose(game: url) }
            return true
        } isTargeted: { dropping = $0 }
        .overlay { if dropping { RoundedRectangle(cornerRadius: 8).strokeBorder(.tint, lineWidth: 3).padding(4) } }
        .sheet(item: $starter.openLog) { LogSheet(log: $0) }
        .alert(starter.notice?.title ?? "", isPresented: Binding { starter.notice != nil } set: { if !$0 { starter.notice = nil } },
               presenting: starter.notice) { notice in
            if let session = notice.unsaved { Button("Save log") { starter.saveLog(of: session) } }
            if notice.setup { Button("Run Setup", action: starter.runSetup) }
            Button("OK", role: .cancel) {}
        } message: { Text($0.text) }
        .confirmationDialog("Switch to the new version now?", isPresented: Binding { starter.switchTo != nil } set: { if !$0 { starter.switchTo = nil } },
                            presenting: starter.switchTo) { message in
            Button("Switch now") { if let id = message.version { starter.use(version: id, agreed: true) } }
            Button("Later", role: .cancel) {}
        } message: { Text($0.text ?? "") }
        // Only the two buttons answer (Escape is "Don't download"): closing the dialog by itself must never count as an answer.
        .alert(starter.question?.title ?? "May this be downloaded?", isPresented: Binding { starter.question != nil } set: { _ in }, presenting: starter.question) { question in
            Button(question.yes ?? "Download") { starter.answer(true) }
            Button(question.no ?? "Don't download", role: .cancel) { starter.answer(false) }
        } message: { Text($0.text ?? "") }
        .confirmationDialog("Start from the copied save?", isPresented: Binding { starter.newSave != nil } set: { if !$0 { starter.newSave = nil } },
                            presenting: starter.newSave) { _ in
            Button("Start from the copied save") { starter.useSave("original") }
            Button("Keep my last session", role: .cancel) {}
        } message: { Text($0 + " If you switch, that session is not lost: it moves to “Go back…”.") }
    }
}

struct Cards: View {
    @Environment(Starter.self) private var starter
    let status: Status

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Header(status: status)
            if !status.blocked.isEmpty { Banner(symbol: "exclamationmark.triangle.fill", tint: .red, text: status.blocked) }
            if status.setup.hybrid || starter.work == .setup { SetupBanner() }
            if StepsCard.needed(status, starter.shaders) { StepsCard(status: status).disabled(starter.busy) }
            Group {
                ProfileRow(status: status)
                HStack(alignment: .top, spacing: 16) {
                    VStack(spacing: 16) {
                        GameCard(status: status).disabled(starter.busy)
                        BenchmarkCard(benchmark: status.benchmark).disabled(starter.busy || status.running || !status.blocked.isEmpty)
                        LogCard(status: status).disabled(starter.busy)
                        SetupCard(setup: status.setup).disabled(starter.busy)
                    }
                    VStack(spacing: 16) {
                        PictureCard(status: status).disabled(starter.busy)
                        ShaderCard(status: status)
                        if let updates = status.updates { UpdateCard(updates: updates) }
                    }
                }
            }
        }
    }
}

struct Header: View {
    @Held private var showing = false
    let status: Status

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(status.mac.line).font(.title3.weight(.semibold))
            Spacer(minLength: 12)
            if status.mac.missing.isEmpty {
                Label(status.setup.done ? "Everything available" : "This chip can do everything", systemImage: "checkmark.circle.fill").foregroundStyle(.green)
            } else {
                Button("\(status.mac.missing.count) not available here", systemImage: "info.circle") { showing = true }
                    .buttonStyle(.link)
                    .popover(isPresented: $showing, arrowEdge: .bottom) {
                        Grid(alignment: .topLeading, horizontalSpacing: 16, verticalSpacing: 8) {
                            ForEach(status.mac.missing, id: \.self) { missing in
                                GridRow {
                                    Text(missing.name).fontWeight(.medium)
                                    Text(missing.reason).foregroundStyle(.secondary).frame(width: 300, alignment: .leading)
                                        .fixedSize(horizontal: false, vertical: true)
                                }
                            }
                        }
                        .padding(16)
                    }
            }
            GuideButton(title: "Guide")
        }
    }
}

/// Something that needs attention before you can play.
struct Banner<Content: View>: View {
    let symbol: String
    let tint: Color
    let text: String
    @ViewBuilder var content: Content

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: symbol).foregroundStyle(tint)
            Text(text).fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 12)
            content
        }
        .padding(14)
        .background(tint.opacity(0.12), in: .rect(cornerRadius: 10))
    }
}

/// One click for a Mac that has only Classic. While Setup works, this shows how far it is.
struct SetupBanner: View {
    @Environment(Starter.self) private var starter

    var body: some View {
        if starter.work == .setup {
            Working().padding(14).background(Color.accentColor.opacity(0.12), in: .rect(cornerRadius: 10))
        } else {
            Banner(symbol: "sparkles", tint: .accentColor,
                   text: "This Mac can also run the faster Hybrid version. Setup builds it here and asks once, before it downloads anything. Classic stays as it is.") {
                Button("Add the Hybrid", action: starter.runSetup).disabled(starter.busy)
            }
        }
    }
}

extension Banner where Content == EmptyView {
    init(symbol: String, tint: Color, text: String) { self.init(symbol: symbol, tint: tint, text: text) { EmptyView() } }
}

struct ProfileRow: View {
    @Environment(Starter.self) private var starter
    let status: Status

    var body: some View {
        let current = status.profiles.first { $0.id == status.profile }
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 10) {
                Picker("Profile", selection: Binding { status.profile } set: { starter.use(profile: $0) }) {
                    ForEach(status.profiles) { Text($0.name).tag($0.id) }
                    if current == nil { Text("Custom").tag(status.profile) }
                }
                .fixedSize()
                if let current {
                    Label(current.label, systemImage: current.tested ? "checkmark.seal" : "questionmark.diamond")
                        .font(.callout).foregroundStyle(.secondary)
                }
                if status.profile != status.recommended {
                    Button("Use the recommended one") { starter.use(profile: status.recommended) }.buttonStyle(.link)
                }
            }
            .disabled(starter.busy)
            Caption(status.recommendation)
            if let current, current.id != status.recommended { Caption(current.note) }
            ForEach(status.notes, id: \.self) { Label($0, systemImage: "info.circle").font(.callout).foregroundStyle(.secondary) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct Footer: View {
    @Environment(Starter.self) private var starter
    let status: Status

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if !starter.messages.isEmpty, starter.work != .shaders { LastMessage() }
            HStack(spacing: 16) {
                if let hud = status.option("hud") {
                    HStack {
                        Text(hud.title).fixedSize()
                        OptionControl(option: hud).fixedSize()
                        Badge(option: hud)
                    }
                    .disabled(starter.busy || !hud.applies)
                }
                Label(status.guard.on ? status.guard.text : "No hang protection", systemImage: status.guard.on ? "lock.shield" : "exclamationmark.shield")
                    .foregroundStyle(status.guard.on ? .secondary : Color.orange)
                    .help(status.guard.on ? "If the graphics chip hangs, the game is closed before the whole Mac freezes. This cannot be switched off." : status.guard.text)
                Spacer(minLength: 12)
                PlayButton(status: status)
            }
        }
        .padding(.horizontal, 20).padding(.vertical, 14)
    }
}

/// What the core said last, and everything before it on a click.
struct LastMessage: View {
    @Environment(Starter.self) private var starter
    @Held private var showing = false

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(starter.messages.last?.text ?? "").font(.callout).foregroundStyle(.secondary).lineLimit(2)
            Spacer(minLength: 12)
            if starter.messages.count > 1 {
                Button("Show all") { showing = true }.buttonStyle(.link)
                    .popover(isPresented: $showing, arrowEdge: .top) {
                        ScrollView {
                            VStack(alignment: .leading, spacing: 8) {
                                ForEach(starter.messages) { Text($0.text ?? "").textSelection(.enabled) }
                            }
                            .frame(width: 440, alignment: .leading).padding(16)
                        }
                        .frame(maxHeight: 360)
                    }
            }
        }
    }
}

struct PlayButton: View {
    @Environment(Starter.self) private var starter
    let status: Status

    var body: some View {
        HStack(spacing: 14) {
            switch starter.work {
            case .playing(let since):
                HStack(spacing: 4) {
                    Text("Playing for")
                    Text(since, style: .timer).monospacedDigit()
                }
                .foregroundStyle(.secondary)
                Button("Quit game", action: starter.stop).controlSize(.extraLarge).fixedSize().disabled(starter.stopping)
            case .starting:
                ProgressView().controlSize(.small)
                Button("Stop", action: starter.stop).controlSize(.extraLarge).fixedSize().disabled(starter.stopping)
            default:
                if !reason.isEmpty { Text(reason).font(.callout).foregroundStyle(.secondary).lineLimit(3).frame(maxWidth: 260, alignment: .trailing) }
                Button(action: starter.play) { Label("Start game", systemImage: "play.fill").padding(.horizontal, 8) }
                    .buttonStyle(.borderedProminent).controlSize(.extraLarge).keyboardShortcut(.defaultAction)
                    .fixedSize()                    // in a narrow window the reason beside it gives way, not its title
                    .disabled(!reason.isEmpty)
            }
        }
    }

    private var reason: String {
        if !status.blocked.isEmpty { return "Restart your Mac first." }
        if starter.busy { return "Not while something else is running." }
        if status.running { return "The game or the shader work is running already." }
        return status.start.ok ? "" : status.start.reason
    }
}
