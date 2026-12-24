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
