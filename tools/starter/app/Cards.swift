// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The cards of the five pages. Which one lies where stands in Pages.swift, how they look in Look.swift. What can be chosen and why
// something is not possible comes from the core.
import SwiftUI

extension Status {
    /// Why most options are grey with the unchanged version. Empty with the others.
    var fixed: String { size.isEmpty ? "Original uses its own settings." : "" }
}

// MARK: Game

/// Your copy of the game, and which save the next start uses.
struct GameCard: View {
    @Environment(Starter.self) private var starter
    let status: Status

    var body: some View {
        let game = status.game, saves = status.saves, chosen = !game.folder.isEmpty
        Card(title: "Your game", stacked: saves?.goesBack == true) {
            HStack(alignment: .top, spacing: 0) {
                Fact(kind: game.ok ? .fine : .unknown, text: chosen ? game.folder : game.reason,
                     more: [chosen ? game.reason : "", saves?.text ?? ""].filter { !$0.isEmpty }, lines: chosen ? 1 : nil)
                Spacer(minLength: Look.Card.gap)
                Button(chosen ? "Change…" : "Choose game…", action: starter.chooseGame).fixedSize()
            }
            if let saves { SavesPart(saves: saves) }
        }
    }
}

extension Status.Saves {
    var goesBack: Bool { kind == "session" || !earlier.isEmpty }
    /// The save of another port, as long as nobody has played here
    var found: Status.Offer? { kind == "session" ? nil : offer }
}

/// The game always plays on a copy of a save, so there is always a way back.
struct SavesPart: View {
    @Environment(Starter.self) private var starter
    let saves: Status.Saves

    var body: some View {
        let offer = saves.found
        if let offer { Caption("Your \(offer.port) has a save from \(offer.label.unbroken).").padding(.top, Look.Card.after) }
        Flow {
            if let offer { Button("Use this save") { starter.take(save: offer.path) } }
            if saves.goesBack {
                Menu("Go back…") {
                    if saves.kind == "session" { Button(saves.original ? "To your original save" : "To a new game") { starter.useSave("original") } }
                    if !saves.earlier.isEmpty {
                        Section("Earlier") {
                            ForEach(saves.earlier) { earlier in Button(earlier.label) { starter.useSave("restore", earlier.id) } }
                        }
                    }
                }
            }
            Button("Import save…", action: starter.importSave)
                .help("Shows the saves other ports have on this Mac, and opens a ZIP file or a folder with one. It is copied, and the place it comes from is never changed.")
        }
        .frame(minHeight: Look.Card.row).padding(.top, Look.Card.after)
    }
}

struct VersionCard: View {
    @Environment(Starter.self) private var starter
    let option: Status.Option

    var body: some View {
        Card(title: option.title) { Badge(option: option) } content: {
            Tiles(title: option.title, values: option.values, selected: starter.value(option).name) { starter.set(option.id, to: .name($0)) }
        }
        .help(option.text)
    }
}

struct ProfileCard: View {
    @Environment(Starter.self) private var starter
    let status: Status

    var body: some View {
        let current = status.profiles.first { $0.id == status.profile }, own = current == nil ? [Status.Value(status.profile, "Custom")] : []
        Card(title: "Profile", sticker: current.map { Sticker(text: $0.label, symbol: $0.tested ? "checkmark.seal.fill" : "questionmark.diamond.fill") }) {
            PopUp(title: "Profile", values: status.profiles.map { Status.Value($0.id, $0.name) } + own, selected: status.profile, kind: .wide) { starter.use(profile: $0) }
                .frame(minHeight: Look.Card.row)
            Caption(status.recommendation)
            if status.profile != status.recommended {
                // With a save that was found, or the original beside HybridMac, the page has more on it. Then the recommendation has to be enough
                if let current, status.saves?.found == nil, status.option("version")?.values.count ?? 1 == 1 { Caption(current.note) }
                Button("Use the recommended one") { starter.use(profile: status.recommended) }.buttonStyle(.textLink)
            }
        }
    }
}

struct PlayCard: View {
    @Environment(Starter.self) private var starter
    let options: [Status.Option]
    let fixed: String
    let brief: Bool         // beside the original WinMac the page has one more card, and no room for the sentence about the controller

    var body: some View {
        Card(title: "Play with") {
            ForEach(options) { option in
                if option.id == "controller", let layout = options.first(where: { $0.id == "button_layout" }) {
                    ViewThatFits(in: .horizontal) {
                        HStack(alignment: .top, spacing: Look.Card.beside) {
                            compact(option)
                            compact(layout)
                        }
                        VStack(alignment: .leading, spacing: Look.Card.note) {
                            OptionRow(option: option, note: note(for: option))
                            OptionRow(option: layout)
                        }
                    }
                } else if option.id != "button_layout" {
                    OptionRow(option: option, note: note(for: option))
                }
            }
            if !fixed.isEmpty { Caption(fixed) }
        }
    }

    private func compact(_ option: Status.Option) -> some View {
        let note = note(for: option)
        return VStack(alignment: .leading, spacing: Look.Card.after) {
            HStack(spacing: Look.Card.gap) {
                Text(option.title).lettering(.label).foregroundStyle(option.applies ? .text : .field)
                Badge(option: option)
            }
            OptionControl(option: option)
            if !note.isEmpty { Caption(note) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .disabled(!option.applies)
        .help(option.text)
    }

    private func note(for option: Status.Option) -> String {
        option.id == "controller" && !brief ? option.text(of: starter.value(option)) : ""
    }
}

/// What is different on this Mac. Of a long list there are as many as fit into a small window, and a link shows all of them.
struct NotesCard: View {
    let notes: [String]

    var body: some View {
        Card(title: "Good to know") {
            Within(height: Look.Card.notes) {
                ViewThatFits(in: .vertical) {
                    list(notes.count)
                    ForEach((1..<max(2, notes.count)).reversed(), id: \.self) { some in
                        VStack(alignment: .leading, spacing: Look.Card.gap) {
                            list(some)
                            NotesLink(title: "Show all", notes: notes).padding(.top, Look.Card.part)
                        }
                    }
                }
            }
        }
    }

    private func list(_ first: Int) -> some View {
        VStack(alignment: .leading, spacing: Look.Card.gap) {
            ForEach(notes.prefix(first), id: \.self) { note in
                HStack(alignment: .top, spacing: Look.Card.gap) {
                    Image(systemName: "info.circle").lettering(.symbol(15, .bold)).foregroundStyle(.textSoft).accessibilityHidden(true)
                    Caption(note)
                }
            }
        }
    }
}

/// All of them in a popover. As long as the first steps need the place of the card, this is all there is.
struct NotesLink: View {
    @Held private var showing = false
    var title = "Good to know"
    let notes: [String]

    var body: some View {
        Button(title) { showing = true }.buttonStyle(.textLink)
            .popover(isPresented: $showing, arrowEdge: .bottom) { Messages(list: notes.map { Message(text: $0) }) }
    }
}

// MARK: Picture

struct SizeCard: View {
    @Environment(Starter.self) private var starter
    let status: Status
    let options: [Status.Option]

    var body: some View {
        Card(title: "Size and sharpness") {
            if !status.fixed.isEmpty { Caption(status.fixed) }
            ForEach(options) { OptionRow(option: $0, note: $0.id == "inner" ? $0.isFixed ? "" : status.size : $0.text(of: starter.value($0))) }
        }
    }
}

struct WorldCard: View {
    let options: [Status.Option]
    let fixed: String

    var body: some View {
        Card(title: "World") {
            Grid(alignment: .leading, horizontalSpacing: Look.Card.beside, verticalSpacing: Look.Card.gap) {
                ForEach(options) { option in
                    GridRow {
                        // "untested" hangs below the name: beside it, the slider would get shorter while it is dragged
                        Text(option.title).lettering(.label).foregroundStyle(option.applies ? .text : .field).fixedSize()
                            .overlay(alignment: .bottomLeading) { Badge(option: option).fixedSize().alignmentGuide(.bottom) { $0[.top] } }
                        Percent(option: option, longest: .infinity)
                    }
                    .help(option.text).disabled(!option.applies)
                }
            }
            Caption(fixed.isEmpty ? "The mark is the game's value. Crowds and cars cost CPU time." : fixed)
                .padding(.top, options.last?.badge.isEmpty == false ? Look.Card.part : 0)        // or "untested" would read like its first word
        }
    }
}

/// An option with a card of its own: the switch stands beside the title, and below it what it does, or why it is not possible.
struct SwitchCard<More: View>: View {
    let option: Status.Option
    var fixed = ""
    @ViewBuilder let more: More

    var body: some View {
        let reason = option.values.first { !$0.blocked.isEmpty }?.blocked
        Card(title: option.title) {
            // A long title leaves no room for "untested" in a narrow card. Half of the word would help nobody, and the text below says it too
            ViewThatFits(in: .horizontal) {
                Badge(option: option).fixedSize()
                Color.clear.frame(width: 0, height: 0)
            }
            .layoutPriority(1)
            Spacer(minLength: Look.Card.gap)
            OptionControl(option: option).disabled(!option.applies).fixedSize()
        } content: {
            Caption(fixed.isEmpty ? reason ?? option.text : fixed)
            more
        }
        .help(option.text)
    }
}

extension SwitchCard where More == EmptyView {
    init(option: Status.Option, fixed: String = "") { self.init(option: option, fixed: fixed) { EmptyView() } }
}

/// The same for a choice of several values. Beside the title there is no room for them, so they stand below it.
struct ChoiceCard: View {
    let option: Status.Option
    let fixed: String

    var body: some View {
        Card(title: option.title) { Badge(option: option) } content: {
            OptionControl(option: option).fixedSize().frame(minHeight: Look.Card.row).disabled(!option.applies)
            Caption(fixed.isEmpty ? option.values.first { !$0.blocked.isEmpty }?.blocked ?? option.text : fixed)
        }
        .help(option.text)
    }
}

// MARK: Shaders

struct ShaderCard: View {
    @Environment(Starter.self) private var starter

    var body: some View {
        Card(title: "Shaders for this Mac") {
            if starter.work == .shaders {
                Fact(kind: .working, text: starter.said).frame(minHeight: Look.Card.row)
                if let share = starter.share { bar(share) }
                HStack(spacing: Look.Card.beside) {
                    Button("Pause", systemImage: "pause.fill", action: starter.stop).disabled(starter.stopping)
                    Caption("What is finished stays. You can go on later.")
                }
                .frame(minHeight: Look.Card.row)
            } else {
                let shaders = starter.shaders, done = shaders?.done == true
                if let shaders, shaders.total > 0 {
                    Fact(kind: done ? .fine : .waiting, text: shaders.count).frame(minHeight: Look.Card.row)
                    // "All but a few" are not counted yet, and an empty bar would say the opposite.
                    if shaders.ready > 0 || shaders.small != true { bar(Double(done ? shaders.total : shaders.ready) / Double(shaders.total)) }
                }
                if let shaders, !shaders.hint.isEmpty { Caption(shaders.hint) }
                Line().padding(.vertical, Look.Card.note)
                HStack(alignment: .top, spacing: Look.Card.columns) {
                    work("Translates the shaders of your own copy of the game for exactly this graphics chip. Nothing leaves this Mac.") {
                        Button("Make native") { starter.prepareShaders(all: true) }.buttonStyle(.push(done ? .normal : .main))
                    }
                    work("Only builds the pipelines again, for example after an update of macOS.") {
                        Button("Prewarm") { starter.prepareShaders(all: false) }
                    }
                }
                .disabled(shaders?.ok != true || starter.busy)
            }
        }
        .monospacedDigit()
    }

    private func bar(_ share: Double) -> some View { ProgressView(value: share) { Text("Shaders") }.progressViewStyle(Still(height: Look.Bar.thick)) }

    private func work(_ text: String, @ViewBuilder button: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: Look.Card.gap) {
            button().help(text)
            Caption(text)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

// MARK: Performance

struct BenchmarkCard: View {
    @Held private var asking = false
    let benchmark: Status.Benchmark

    var body: some View {
        Card(title: "Benchmark") {
            Caption("How fast is this Mac? 4 minutes with a save and settings that are the same for everyone, so the numbers can be compared.")
            HStack(spacing: Look.Card.gap) {
                Button("Benchmark…", systemImage: "stopwatch") { asking = true }.fixedSize().disabled(!benchmark.reason.isEmpty)
                if !benchmark.reason.isEmpty { Caption(benchmark.reason) }
            }
            .frame(minHeight: Look.Card.row).padding(.top, Look.Card.part)
        }
        .sheet(isPresented: $asking) { BenchmarkSheet(benchmark: benchmark) }
    }
}

struct DisplayCard: View {
    let option: Status.Option
    let fixed: String

    var body: some View {
        Card(title: option.title) { Badge(option: option) } content: {
            OptionControl(option: option).disabled(!option.applies)
            Caption(fixed.isEmpty ? option.text : fixed)
        }
    }
}

struct GuardCard: View {
    let hangs: Status.Guard

    var body: some View {
        Card(title: "Hang protection") {
            if hangs.on {
                Fact(kind: .guarded, text: "Always on", more: ["If the graphics chip hangs, the game is closed before the whole Mac freezes. This cannot be switched off."])
            } else {
                Fact(kind: .unguarded, text: "No hang protection", more: [hangs.text])
            }
        }
    }
}

struct LogCard: View {
    @Environment(Starter.self) private var starter
    @Held private var deleting = false
    let log: Status.Option
    let options: [Status.Option]
    let logs: Status.Logs

    var body: some View {
        Card(title: log.title) {
            Spacer(minLength: Look.Card.gap)
            OptionControl(option: log)
        } content: {
            if starter.value(log).name == "on" {
                ForEach(options) { OptionRow(option: $0, note: $0.text(of: starter.value($0))) }
            } else {
                Caption("Records how a session ran, as one ZIP file to look at or to share. Nothing is sent by itself.")
            }
            Badge(option: log)                      // a whole sentence, too long to stand beside the title
            if !logs.unsaved.isEmpty || !logs.list.isEmpty {
                Flow {
                    if !logs.unsaved.isEmpty { Button("Save log of the last session") { starter.saveLog(of: logs.unsaved) } }
                    if !logs.list.isEmpty {
                        Menu("\(logs.list.count == 1 ? "1 log" : "\(logs.list.count) logs"), \(logs.bytes.asSize)") {
                            ForEach(logs.list) { log in
                                Button("\(log.day) · \(log.benchmark.builtin.isEmpty ? "" : "Benchmark · ")\(log.version) · \(log.line)") { starter.openLog = log }
                            }
                            Divider()
                            Button("Delete logs…", role: .destructive) { deleting = true }
                        }
                    }
                }
                .padding(.top, Look.Card.part)
            }
        }
        .help(log.text)
        .confirmationDialog("Delete all session logs?", isPresented: $deleting) {
            Button("Delete logs", role: .destructive, action: starter.deleteLogs)
        } message: { Text("They cannot be brought back.") }
    }
}

// MARK: This Mac

struct MacCard: View {
    let mac: Status.Mac
    let ready: Bool

    var body: some View {
        let parts = mac.line.components(separatedBy: " · "), missing = mac.missing
        Card(title: "This Mac") {
            Fact(kind: missing.isEmpty ? .fine : .note, text: parts.prefix(2).joined(separator: ", "), more: [parts.dropFirst(2).joined(separator: " · ")], middle: true)
                .frame(minHeight: Look.Card.fact)
            if missing.isEmpty {
                Text(ready ? "Everything available" : "This chip can do everything").lines(.strong)
            } else {
                Line().padding(.vertical, Look.Card.part)
                Text("\(missing.count) not available here").lines(.strong)
                ViewThatFits(in: .horizontal) {
                    Grid(alignment: .topLeading, horizontalSpacing: Look.gap, verticalSpacing: Look.Card.gap) {
                        ForEach(missing, id: \.self) { part in
                            GridRow {
                                Text(part.name).lettering(.label)
                                Caption(part.reason).frame(minWidth: Look.Card.reason, idealWidth: Look.Card.reason, maxWidth: .infinity, alignment: .leading)
                            }
                        }
                    }
                    VStack(alignment: .leading, spacing: Look.Card.gap) {
                        ForEach(missing, id: \.self) { part in
                            VStack(alignment: .leading, spacing: 0) {
                                Text(part.name).lettering(.label)
                                Caption(part.reason)
                            }
                        }
                    }
                }
            }
        }
    }
}

struct SetupCard: View {
    @Environment(Starter.self) private var starter
    let setup: Status.Setup

    var body: some View {
        let what = "Checks this Mac and builds what is missing. It asks before it downloads anything."
        Card(title: "Setup") {
            Caption(what)
            Flow {
                Button("Run Setup", action: starter.runSetup).disabled(!setup.possible).help(what)
                Button("Private folder…", action: starter.choosePrivateFolder)
                    .help("Choose the folder nur-lokal from your other Mac, or a folder around it. It is copied; nothing here is overwritten or deleted.")
            }
            .padding(.vertical, Look.Card.part)
            Caption(setup.own.isEmpty ? "Coming from another Mac? Its private folder can bring FSR 4 and finer settings. Most people have none and need none."
                    : "Your private folder has: \(setup.own).")
        }
    }
}

/// Which version of the project this is, and how to get another one
struct UpdateCard: View {
    @Environment(Starter.self) private var starter
    let updates: Status.Updates

    var body: some View {
        let unfinished = updates.unfinished ?? "", isNew = starter.update?.state == "new" || !unfinished.isEmpty
        let unused = !unfinished.isEmpty ? nil : updates.versions.first.flatMap { [updates.version, updates.previous].contains($0.id) ? nil : $0 }
        Card(title: "HybridMac") {
            HStack(spacing: 0) {
                if !updates.commit.isEmpty {
                    ViewThatFits(in: .horizontal) {
                        Text("\(updates.commit) · \(updates.date.asDay)").lettering(.lead)
                        VStack(alignment: .leading, spacing: 0) {
                            Text(updates.commit).lettering(.lead)
                            Caption(updates.date.asDay)
                        }
                    }
                    .monospacedDigit().lineLimit(1)
                }
                Spacer(minLength: Look.Card.gap)
                Button("Check for updates", action: starter.checkForUpdates).fixedSize().disabled(starter.busy)
            }
            .frame(minHeight: Look.Card.row)
            if starter.work == .updating { Working().padding(.top, Look.Card.note) } else {
                if !unfinished.isEmpty { Text(unfinished).lines(.strong) }
                if let update = starter.update, unfinished.isEmpty || update.state != "new" { Findings(message: update) }
                if isNew || unused != nil || !updates.previous.isEmpty {
                    Flow {
                        if isNew { Button("Update", action: starter.install).buttonStyle(.push(.main)) }
                        if let unused { Button("Use the new version") { starter.use(version: unused.id) }.help("Built \(unused.built), not in use yet") }
                        if !updates.previous.isEmpty { Button("Go back to previous version", action: starter.goBack) }
                    }
                    .padding(.top, Look.Card.part)
                }
                if let note = updates.note, !note.isEmpty { Caption(note).padding(.top, Look.Card.note) }
            }
            if let auto = updates.auto { LooksByItself(on: auto) }
            Line().padding(.top, Look.Card.gap).padding(.bottom, Look.Card.part)
            Caption("Made by bobaknabe, based on WinMac \(updates.base) by sahib453 and contributors."
                    + (updates.original.ready ? " The original \(updates.original.tag) is installed alongside: choose it under Version on the tab Game." : ""))
        }
        .disabled(starter.busy && starter.work != .updating || starter.checking)
    }
}

/// What an update check found. The text comes from GitHub and is only shown, links in it are not opened.
struct Findings: View {
    let message: Message

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if message.state == "new" { Text(message.text ?? "").lines(.strong) } else { Caption(message.text ?? "") }
            if let subjects = message.subjects, !subjects.isEmpty {
                DisclosureGroup("What's new") {
                    ScrollView {
                        VStack(alignment: .leading, spacing: Look.Bullet.between) {
                            ForEach(Array(subjects.enumerated()), id: \.offset) { subject in
                                HStack(alignment: .top, spacing: Look.Card.gap) {
                                    Circle().fill(.ring).frame(width: Look.Bullet.size, height: Look.Bullet.size).padding(.top, Look.Bullet.down).accessibilityHidden(true)
                                    Text(verbatim: subject.element).lines(.small).foregroundStyle(.textSoft)
                                }
                            }
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .scrollBounceBehavior(.basedOnSize)
                    .frame(maxHeight: Look.Card.list).fixedSize(horizontal: false, vertical: true)      // as high as its lines, and only a long list scrolls
                }
            }
        }
    }
}

// MARK: Work

private extension Starter {
    /// What the running work said last
    var said: String { progress?.text ?? messages.last?.text ?? "Starting…" }
}

/// How far an update is. Stopping it leaves the version in use as it is.
struct Working: View {
    @Environment(Starter.self) private var starter

    var body: some View {
        VStack(alignment: .leading, spacing: Look.Card.note) {
            if let share = starter.share { ProgressView(value: share) { Text("Progress") } }
            HStack(spacing: Look.Card.beside) {
                if starter.share == nil { Sign(.working) }
                Caption(starter.said).monospacedDigit().frame(maxWidth: .infinity, alignment: .leading)
                Button("Stop", action: starter.stop).fixedSize().disabled(starter.stopping)
            }
            .frame(minHeight: Look.Card.row)
        }
    }
}

private extension String {
    /// "2026-12-25" the way all other dates in the window are written. Anything else stays as it is.
    var asDay: String {
        let day = try? Date.ISO8601FormatStyle(timeZone: .current).year().month().day().parse(self)
        return day?.formatted(.dateTime.day().month(.abbreviated).year().locale(Locale(identifier: "en_GB"))).unbroken ?? self
    }
    /// A date stays on one line.
    var unbroken: String { replacing(" ", with: "\u{A0}") }
}
