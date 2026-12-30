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

/// After the game: what the log says, what is in it, and the ways to pass it on. Nothing is sent without a click, and a message about it only by the
/// player. If something went wrong, that stands on top. The log of a benchmark is a page of its own (Result.swift).
struct LogSheet: View {
    @Environment(Starter.self) private var starter
    @Held private var log: SessionLog
    @Held private var note: String
    @Held private var place: String             // where in the game it was
    @Held private var inside: Bool
    @Held private var sharing: Bool
    @Held private var working = false
    @Held private var sent: String?
    @Held private var refused: String?          // these words could not be saved. "Done" says so once, and then it closes all the same

    private let room: CGFloat

    /// `room`: how high the window under the sheet is. What does not fit rolls, and "Done" is always in sight.
    /// `inside`, `sharing`: what is unfolded from the beginning, for pictures of the sheet (pruefen/Picture.swift).
    init(log: SessionLog, room: CGFloat = .infinity, inside: Bool = false, sharing: Bool = false) {
        self.room = room
        let (place, note) = Self.apart(log)
        _log = State(initialValue: log)
        _note = State(initialValue: note)
        _place = State(initialValue: place)
        _inside = State(initialValue: inside)
        _sharing = State(initialValue: sharing)
    }

    var body: some View {
        Group { if log.benchmark.builtin.isEmpty { asSheet } else { asPage } }
            .task { await starter.findOutAboutUploads() }
            .task(id: whole) {      // written into the file shortly after the last key, so that every way out has it
                try? await Task.sleep(for: .milliseconds(700))
                if !Task.isCancelled { await saveNote() }
            }
    }

    private var asSheet: some View {
        Sheet(title: "Session log ready") {
            let ring = 2 * Look.focusLine           // room for the ring around what the keyboard is on
            AtMost(height: room - Seaside.Stage.sheet.height.pt - Look.Sheet.top - Look.Sheet.side) {
                VStack(alignment: .leading, spacing: Look.Sheet.gap - ring) {
                    ScrollView { parts.padding(.horizontal, Look.Sheet.side).padding(.vertical, ring) }
                        .scrollBounceBehavior(.basedOnSize).padding(.horizontal, -Look.Sheet.side).padding(.top, -ring)
                    HStack(spacing: Look.Sheet.between) {
                        if let sent { Worked(sent) }
                        Spacer(minLength: 0).overlay { if working { ProgressView() } }
                        closing
                    }
                }
            }
        }
    }

    private var parts: some View {
        VStack(alignment: .leading, spacing: Look.Sheet.gap) {
            if let trouble = starter.trouble { WentWrong(trouble) }
            if let notice = starter.notice { WentWrong(notice) }        // something here did not work. The window itself may only say so once this sheet is gone
            Text(log.line).fontWeight(.bold).monospacedDigit().padding(.top, -2.pt)
            if let photos = starter.photos, let photo = photos.photo {
                HStack {
                    Worked(photos.text)
                    Spacer()
                    Button("Show photos") { NSWorkspace.shared.activateFileViewerSelecting([photo]) }
                }
            }
            VStack(alignment: .leading, spacing: Look.Sheet.between) {
                HStack {
                    Text("Where was it?").lettering(.label).accessibilityHidden(true)
                    Spacer()
                    Segments(title: "Where was it?", values: Self.places.map { Status.Value($0, $0) }, selected: place) { place = place == $0 ? "" : $0 }.fixedSize()
                }
                field(above: Look.Field.roomy)
            }
            VStack(alignment: .leading, spacing: Look.Sheet.between) {
                Flow { ways }.disabled(working)
                Caption(about)
            }
            VStack(alignment: .leading, spacing: 0) {
                DisclosureGroup("What's inside", isExpanded: $inside) { Contents(log: log) }
                DisclosureGroup("Share the frame rate", isExpanded: $sharing) { BenchmarkPart(log: log).padding(.leading, Look.Fold.inside).padding(.bottom, 6.pt) }
            }
        }
    }

    private var asPage: some View {
        ResultPage(log: log) {
            closing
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
                Caption(log.benchmark.result.isEmpty ? about : Self.replaced)
            }
            .padding(.top, -Look.Card.gap / 2).padding(.bottom, inside || log.benchmark.result.isEmpty ? 0 : -Look.Result.end / 2)     // there is room enough above and below its words, if they are one line
            if inside { Contents(log: log) }
            if let sent { Worked(sent) }
        }
    }

    /// Return and Esc only close it, so that nobody shares by accident.
    private var closing: some View {
        Button("Done", action: done).buttonStyle(.push(.sky)).keyboardShortcut(.cancelAction).disabled(working)
            .background { Button("Done", action: done).keyboardShortcut(.defaultAction).disabled(working).hidden() }
    }

    private func field(above: CGFloat) -> some View { Entry(title: "What happened? (optional)", text: $note, lines: 2...5, above: above) }

    /// Where in the game something happened no log knows, because nobody looks into the game. It is the first word of the note in the log: "Driving: it froze"
    static let places = ["Driving", "On foot", "Cutscene", "Loading", "Menu"]
    private var whole: String { place.isEmpty ? note : note.isEmpty ? place : place + ": " + note }

    /// A benchmark is always at the same place, so its page does not ask
    static func apart(_ log: SessionLog) -> (place: String, note: String) {
        guard log.benchmark.builtin.isEmpty, let place = places.first(where: { log.note == $0 || log.note.hasPrefix($0 + ": ") }) else { return ("", log.note) }
        return (place, String(log.note.dropFirst(place.count + 2)))
    }

    private static let replaced = "Names, addresses, serial numbers and the files of your game are already replaced."
    private static let submits = " “Submit to MetalWatch” opens the form of a page that compares how fast such projects run, with the frame rate of this session in it."
    private var about: String {
        "“Share log…” opens a message in your browser, filled in, and shows the file in Finder: drag it into the message. Only you can send it, with your GitHub "
            + "account, and then everyone can read it. \(Self.replaced)" + (log.benchmark.reason.isEmpty ? Self.submits : "") + ((log.hours ?? 0) > 0 ? " The log is deleted after \(log.hours!) hours." : "")
    }

    /// The result of a finished benchmark has a button of its own. One big button at a time: while the frame rate can be shared, it is that one
    @ViewBuilder private var ways: some View {
        if log.benchmark.builtin.isEmpty || log.benchmark.result.isEmpty {
            Button("Share log…", action: share).buttonStyle(.push(sharing && log.benchmark.reason.isEmpty ? .normal : .main))
        }
        if log.benchmark.builtin.isEmpty, log.benchmark.reason.isEmpty { Button("Submit to MetalWatch", action: submit) }
        ShareLink(item: log.url) { Text("Mail, AirDrop…") }
        Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([log.url]) }
        if starter.uploads { Button("Upload to private repo", action: upload) }
    }

    /// The file to drag into the message, and the message in front of it
    private func share() {
        Task {
            working = true
            defer { working = false }
            guard let message = await starter.share(whole, on: log) else { return }
            log = message.log
            (place, note) = Self.apart(log)
            NSWorkspace.shared.activateFileViewerSelecting([log.url])
            NSWorkspace.shared.open(message.issue)
        }
    }

    /// Its form with the numbers of this session, as from the ticket (Ticket.swift). Whoever wants another scene than the open world, or writes what they did, finds that
    /// under "Share the frame rate"
    private func submit() {
        Task {
            working = true
            defer { working = false }
            if let report = await starter.report("world", "", on: log) { NSWorkspace.shared.open(report.link) }
        }
    }

    private func done() { Task { if await saveNote() || refused == whole { starter.openLog = nil } else { refused = whole } } }

    @discardableResult
    private func saveNote() async -> Bool {
        guard whole != log.note else { return true }
        working = true
        defer { working = false }
        guard let new = await starter.note(whole, on: log) else { return false }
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

/// What went wrong in the session a log is about, in the words of the core
struct WentWrong: View {
    let notice: Starter.Notice
    init(_ notice: Starter.Notice) { self.notice = notice }

    var body: some View {
        HStack(alignment: .top, spacing: Look.Banner.gap) {
            Sign(.trouble)
            VStack(alignment: .leading, spacing: 3.pt) {
                Text(notice.title).lines(.strong).accessibilityAddTraits(.isHeader)
                Text(notice.text.together).lines(.plain).fixedSize(horizontal: false, vertical: true)
            }
            .padding(.top, 3.pt)
        }
        .modifier(Strip())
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
                    Button("Submit to MetalWatch") { make { NSWorkspace.shared.open($0.link) } }.buttonStyle(.push(.main))
                    Button("Send to HybridMac…") { make { NSWorkspace.shared.open($0.issue) } }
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
                Caption("MetalWatch compares how fast such projects run on different Macs. Its form opens in your browser, filled in: tick the two boxes at the end and "
                    + "submit it with your GitHub account. “Send to HybridMac…” opens a message to this project, filled in as well. Everyone can read what you send. "
                    + "There are no names in it.")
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
