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
        Sheet(title: "Benchmark") {
            VStack(alignment: .leading, spacing: Look.Card.gap) {
                HStack {
                    Text("Console").lettering(.label).accessibilityHidden(true)
                    Spacer()
                    Segments(title: "Console", values: benchmark.values, selected: console) { console = $0 }.fixedSize()
                }
                Caption("Series X shows more detail, Series S needs less memory. Compare your result only with others of the same console.")
                ForEach(benchmark.values.filter { !$0.blocked.isEmpty }) { Caption($0.blocked) }
            }
            VStack(alignment: .leading, spacing: Look.Sheet.between) {
                ForEach(Array(benchmark.steps.enumerated()), id: \.offset) { number, step in
                    HStack(alignment: .top, spacing: Look.Banner.gap) {
                        Sign(.number(number + 1))
                        Text(step).fixedSize(horizontal: false, vertical: true).padding(.top, 4.pt)
                    }
                }
            }
            .padding(Look.Sheet.steps).frame(maxWidth: .infinity, alignment: .leading)
            .modifier(Cardboard(radius: Look.Banner.radius, edge: 0))
            Caption(benchmark.settings)
            if let text = benchmark.values.first(where: { $0.id == console })?.text, !text.isEmpty { Caption("On this Mac: " + text) }
            if let shaders = starter.shaders, !shaders.usable { Banner(.attention, benchmark.shaders) }
            HStack(spacing: Look.Sheet.between) {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Start benchmark") {
                    dismiss()
                    starter.play(benchmark: console)
                }
                .buttonStyle(.push(.main)).keyboardShortcut(.defaultAction)
            }
        }
    }
}

/// After the game: what the log says, what is in it, and three ways to pass it on. Nothing is sent without a click. The log of a
/// benchmark is a page of its own (Result.swift).
struct LogSheet: View {
    @Environment(Starter.self) private var starter
    @Held private var log: SessionLog
    @Held private var note: String
    @Held private var inside: Bool
    @Held private var sharing: Bool
    @Held private var working = false
    @Held private var sent: String?

    /// `inside`, `sharing`: what is unfolded from the beginning, for pictures of the sheet (pruefen/Picture.swift).
    init(log: SessionLog, inside: Bool = false, sharing: Bool = false) {
        _log = State(initialValue: log)
        _note = State(initialValue: log.note)
        _inside = State(initialValue: inside)
        _sharing = State(initialValue: sharing)
    }

    var body: some View {
        Group { if log.benchmark.builtin.isEmpty { asSheet } else { asPage } }
            .task { await starter.findOutAboutUploads() }
            .task(id: note) {       // written into the file shortly after the last key, so that every way out has it
                try? await Task.sleep(for: .milliseconds(700))
                if !Task.isCancelled { await saveNote() }
            }
    }

    private var asSheet: some View {
        Sheet(title: "Session log ready") {
            Text(log.line).fontWeight(.bold).monospacedDigit().padding(.top, -2.pt)
            field(above: Look.Field.roomy)
            VStack(alignment: .leading, spacing: 0) {
                DisclosureGroup("What's inside", isExpanded: $inside) { Contents(log: log) }
                DisclosureGroup("Share the frame rate", isExpanded: $sharing) { BenchmarkPart(log: log).padding(.leading, Look.Fold.inside).padding(.bottom, 6.pt) }
            }
            replaced
            if let sent { Worked(sent) }
            HStack(spacing: Look.Sheet.between) {
                ways
                Spacer(minLength: 0).overlay { if working { ProgressView() } }
                // One big button at a time: while the ways to share are in sight, it is the one that sends
                Button("Done", action: done).buttonStyle(.push(sharing && log.benchmark.reason.isEmpty ? .normal : .main)).keyboardShortcut(.defaultAction)
            }
            .disabled(working)
        }
    }

    private var asPage: some View {
        ResultPage(log: log) {
            Button("Done", action: done).buttonStyle(.push(.sky)).keyboardShortcut(.cancelAction).disabled(working)
                .background {       // after a benchmark the big button is the one that sends it, but without a result there is none
                    if log.benchmark.result.isEmpty { Button("Done", action: done).keyboardShortcut(.defaultAction).disabled(working).hidden() }
                }
        } session: {
            HStack(alignment: .top, spacing: Look.Sheet.side) {
                field(above: Look.Field.above)
                Flow {
                    ways
                    if working { ProgressView().frame(minHeight: Push.Kind.normal.height.pt) }
                }
                .frame(maxWidth: .infinity, alignment: .leading).disabled(working)
            }
            HStack(spacing: 18.pt) {
                DisclosureGroup("What's inside", isExpanded: $inside) {}.fixedSize()
                replaced
            }
            .padding(.top, -Look.Card.gap / 2).padding(.bottom, inside ? 0 : -Look.Result.end / 2)     // there is room enough above and below its words
            if inside { Contents(log: log) }
            if let sent { Worked(sent) }
        }
    }

    private func field(above: CGFloat) -> some View { Entry(title: "What happened? (optional)", text: $note, lines: 2...5, above: above) }
    private var replaced: some View { Caption("Names, addresses, serial numbers and the place of your game are already replaced.") }

    @ViewBuilder private var ways: some View {
        ShareLink(item: log.url) { Text("Share…") }
        Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([log.url]) }
        if starter.uploads { Button("Upload to private repo", action: upload) }
    }

    private func done() { Task { if await saveNote() { starter.openLog = nil } } }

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

/// A word or a sentence about something that has worked
struct Worked: View {
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        HStack(spacing: 5.pt) {
            Image(systemName: "checkmark.circle.fill").lettering(.symbol(16, .bold)).accessibilityHidden(true)
            Text(text).lettering(.label).fixedSize(horizontal: false, vertical: true)
        }
        .foregroundStyle(.good)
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
        VStack(alignment: .leading, spacing: Look.Sheet.between) {
            if log.benchmark.reason.isEmpty {
                if log.benchmark.builtin.isEmpty {
                    let scenes = [Status.Value("", "Choose where you played")] + log.benchmark.scenes.map { Status.Value($0.id, $0.name) }
                    HStack {
                        Text("Scene").lettering(.label).accessibilityHidden(true)
                        Spacer()
                        PopUp(title: "Scene", values: scenes, selected: scene, short: scenes.first { $0.id == scene }?.name.beginning) { scene = $0 }
                    }
                    Entry(title: "What did you do there? (optional)", text: $what)
                }
                Flow {
                    Button("Send to HybridMac…") {
                        make { report in
                            if report.attach { NSWorkspace.shared.activateFileViewerSelecting([log.url]) }      // the file to drag into the message
                            NSWorkspace.shared.open(report.issue)
                        }
                    }
                    .buttonStyle(.push(.main))
                    Button("Send to MetalWatch…") { make { NSWorkspace.shared.open($0.link) } }
                    Button("Copy text") {
                        make { report in
                            NSPasteboard.general.clearContents()
                            NSPasteboard.general.setString(report.text, forType: .string)
                            done = "Copied"
                        }
                    }
                    Button("Save text…") { make(save) }
                    if let done { Worked(done).frame(minHeight: Push.Kind.normal.height.pt) }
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

private extension String {
    /// Of the long name of a scene: up to the first of its examples or what is said about it. Its button has no room for more.
    var beginning: String { String(prefix(upTo: [firstRange(of: " / "), firstRange(of: " (")].compactMap { $0?.lowerBound }.min() ?? endIndex)) }
}

/// The files of a log and the text of its summary.
struct Contents: View {
    let log: SessionLog

    var body: some View {
        VStack(alignment: .leading, spacing: Look.Card.gap) {
            Grid(alignment: .leading, horizontalSpacing: Look.Sheet.side, verticalSpacing: 4.pt) {
                ForEach(log.files) { file in
                    GridRow {
                        Text(file.name)
                        Text(file.bytes.asSize).monospacedDigit().foregroundStyle(.textSoft).gridColumnAlignment(.trailing)
                    }
                }
            }
            .lettering(.small).padding(.leading, Look.Fold.inside)
            Printout(text: log.summary, height: Look.Sheet.log)
        }
    }
}
