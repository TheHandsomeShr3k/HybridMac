// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
import SwiftUI

/// After the game: what the log says, what is in it, and three ways to pass it on. Nothing is sent without a click.
struct LogSheet: View {
    @Environment(Starter.self) private var starter
    @Environment(\.dismiss) private var dismiss
    @Held private var log: SessionLog
    @Held private var note: String
    @Held private var working = false
    @Held private var sent: String?

    init(log: SessionLog) {
        _log = State(initialValue: log)
        _note = State(initialValue: log.note)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Session log ready").font(.title2.bold())
            Text(log.line).foregroundStyle(.secondary)
            TextField("What happened? (optional)", text: $note, axis: .vertical).lineLimit(2...5).textFieldStyle(.roundedBorder)
            DisclosureGroup("What's inside") { Contents(log: log) }
            DisclosureGroup("Share the frame rate") { BenchmarkPart(log: log) }
            Caption("Names, addresses, serial numbers and the place of your game are already replaced.")
            if let sent { Label(sent, systemImage: "checkmark.circle").foregroundStyle(.green) }
            HStack {
                ShareLink("Share…", item: log.url)
                Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([log.url]) }
                if starter.uploads { Button("Upload to private repo", action: upload) }
                if working { ProgressView().controlSize(.small) }
                Spacer()
                Button("Done") { Task { if await saveNote() { dismiss() } } }.keyboardShortcut(.defaultAction)
            }
            .disabled(working)
        }
        .padding(20).frame(width: 560)
        .task { await starter.findOutAboutUploads() }
        .task(id: note) {       // written into the file shortly after the last key, so that every way out has it
            try? await Task.sleep(for: .milliseconds(700))
            if !Task.isCancelled { await saveNote() }
        }
    }

    @discardableResult
    private func saveNote() async -> Bool {
        guard note != log.note else { return true }
        working = true
        defer { working = false }
        guard let new = await starter.note(note, on: log) else { return false }
        log = new
        return true
    }

    private func upload() {
        Task {
            guard await saveNote() else { return }
            working = true
            sent = await starter.upload(log)
            working = false
        }
    }
}

/// A short text about the speed of this session, for others to compare. MetalWatch's form opens in the browser, and only the player can send it.
struct BenchmarkPart: View {
    @Environment(Starter.self) private var starter
    @Held private var scene = ""
    @Held private var what = ""
    @Held private var done: String?
    let log: SessionLog

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if log.benchmark.reason.isEmpty {
                Picker("Scene", selection: $scene) {
                    Text("Choose where you played").tag("")
                    ForEach(log.benchmark.scenes) { Text($0.name).tag($0.id) }
                }
                TextField("What did you do there? (optional)", text: $what).textFieldStyle(.roundedBorder)
                HStack {
                    Button("Copy text") {
                        make { report in
                            NSPasteboard.general.clearContents()
                            NSPasteboard.general.setString(report.text, forType: .string)
                            done = "Copied"
                        }
                    }
                    Button("Save text…") { make(save) }
                    Button("Open MetalWatch's form…") { make { NSWorkspace.shared.open($0.link) } }
                    if let done { Label(done, systemImage: "checkmark.circle").foregroundStyle(.green) }
                }
                .disabled(scene.isEmpty)
                Caption("Real frames per second, the scene, this Mac and this version, without names. metalwatch-vi.github.io compares such results. "
                    + "Its form opens in your browser, filled in: only you can send it, with your GitHub account, and then everyone can read it.")
            } else {
                Caption(log.benchmark.reason)
            }
        }
        .padding(.top, 6)
        .onChange(of: [scene, what]) { done = nil }
    }

    private func make(_ then: @escaping @MainActor (Starter.Report) -> Void) {
        Task { if let report = await starter.report(scene, what, on: log) { then(report) } }
    }

    private func save(_ report: Starter.Report) {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = report.name
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            try report.text.write(to: url, atomically: true, encoding: .utf8)
            done = "Saved"
        } catch { starter.show("The text was not saved", error) }
    }
}

/// The files of a log and the text of its summary.
struct Contents: View {
    let log: SessionLog

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Grid(alignment: .leading, horizontalSpacing: 20, verticalSpacing: 2) {
                ForEach(log.files) { file in
                    GridRow {
                        Text(file.name)
                        Text(file.bytes.asSize).foregroundStyle(.secondary).gridColumnAlignment(.trailing)
                    }
                }
            }
            .font(.callout)
            ScrollView {
                Text(verbatim: log.summary).font(.caption.monospaced()).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading).padding(8)
            }
            .frame(height: 220).background(.background.secondary, in: .rect(cornerRadius: 6))
        }
        .padding(.top, 6)
    }
}
