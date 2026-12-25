// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
import SwiftUI

/// Before the built-in benchmark: Series X or Series S, and what to do in the game.
struct BenchmarkSheet: View {
    @Environment(Starter.self) private var starter
    @Environment(\.dismiss) private var dismiss
    @Held private var console: String
    let benchmark: Status.Benchmark

    init(benchmark: Status.Benchmark) {
        self.benchmark = benchmark
        _console = State(initialValue: benchmark.chosen)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(alignment: .firstTextBaseline) {
                Text("Benchmark").font(.title2.bold())
                Spacer(minLength: 12)
                Text("Console")
                Segments(title: "Console", values: benchmark.values, selected: console) { console = $0 }.fixedSize()
            }
            Caption("Series X shows more detail, Series S needs less memory. Compare your result only with others of the same console.")
            ForEach(benchmark.values.filter { !$0.blocked.isEmpty }) { Caption($0.blocked) }
            VStack(alignment: .leading, spacing: 10) {
                ForEach(Array(benchmark.steps.enumerated()), id: \.offset) { number, step in
                    HStack(alignment: .firstTextBaseline, spacing: 10) {
                        Text("\(number + 1)").font(.headline).foregroundStyle(.tint).frame(width: 14)
                        Text(step).fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            .padding(14).frame(maxWidth: .infinity, alignment: .leading).background(.background.secondary, in: .rect(cornerRadius: 10))
            Caption(benchmark.settings)
            if let text = benchmark.values.first(where: { $0.id == console })?.text, !text.isEmpty { Caption("On this Mac: " + text) }
            if let shaders = starter.shaders, !shaders.usable { Banner(symbol: "exclamationmark.triangle.fill", tint: .orange, text: benchmark.shaders) }
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Start benchmark") {
                    dismiss()
                    starter.play(benchmark: console)
                }
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20).frame(width: 560)
    }
}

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
            if log.benchmark.builtin.isEmpty {
                Text("Session log ready").font(.title2.bold())
                Text(log.line).foregroundStyle(.secondary)
            } else {
                Text(log.benchmark.result.isEmpty ? "Benchmark not finished" : log.benchmark.result).font(.title2.bold())
                Text("Benchmark, \(log.benchmark.builtin)").foregroundStyle(.secondary)
                BenchmarkPart(log: log)
                Divider()
            }
            TextField("What happened? (optional)", text: $note, axis: .vertical).lineLimit(2...5).textFieldStyle(.roundedBorder)
            DisclosureGroup("What's inside") { Contents(log: log) }
            if log.benchmark.builtin.isEmpty { DisclosureGroup("Share the frame rate") { BenchmarkPart(log: log) } }
            Caption("Names, addresses, serial numbers and the place of your game are already replaced.")
            if let sent { Label(sent, systemImage: "checkmark.circle").foregroundStyle(.green) }
            HStack {
                ShareLink("Share…", item: log.url)
                Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([log.url]) }
                if starter.uploads { Button("Upload to private repo", action: upload) }
                if working { ProgressView().controlSize(.small) }
                Spacer()
                // after a benchmark the big button is the one that sends it
                Button("Done") { Task { if await saveNote() { dismiss() } } }
                    .keyboardShortcut(log.benchmark.builtin.isEmpty || log.benchmark.result.isEmpty ? .defaultAction : .cancelAction)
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

/// A short text about the speed of this session, for others to compare. Everything opens in the browser, and only the player can send it.
struct BenchmarkPart: View {
    @Environment(Starter.self) private var starter
    @Held private var scene = ""
    @Held private var what = ""
    @Held private var done: String?
    let log: SessionLog

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if log.benchmark.reason.isEmpty {
                if log.benchmark.builtin.isEmpty {
                    Picker("Scene", selection: $scene) {
                        Text("Choose where you played").tag("")
                        ForEach(log.benchmark.scenes) { Text($0.name).tag($0.id) }
                    }
                    TextField("What did you do there? (optional)", text: $what).textFieldStyle(.roundedBorder)
                }
                HStack {
                    Button("Send to HybridMac…") {
                        make { report in
                            if report.attach { NSWorkspace.shared.activateFileViewerSelecting([log.url]) }      // the file to drag into the message
                            NSWorkspace.shared.open(report.issue)
                        }
                    }
                    .buttonStyle(.borderedProminent)
                    Button("Send to MetalWatch…") { make { NSWorkspace.shared.open($0.link) } }
                    Button("Copy text") {
                        make { report in
                            NSPasteboard.general.clearContents()
                            NSPasteboard.general.setString(report.text, forType: .string)
                            done = "Copied"
                        }
                    }
                    Button("Save text…") { make(save) }
                    if let done { Image(systemName: "checkmark.circle").foregroundStyle(.green).help(done).accessibilityLabel(done) }
                }
                .disabled(log.benchmark.builtin.isEmpty && scene.isEmpty)
                Caption("“Send to HybridMac…” opens a message in your browser, filled in"
                    + (log.benchmark.builtin.isEmpty ? ". " : ", and shows the log file in Finder: drag it into the message. ")
                    + "MetalWatch compares how fast such projects run, on metalwatch-vi.github.io. Only you can send either one, with your GitHub "
                    + "account, and then everyone can read it. There are no names in it.")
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
