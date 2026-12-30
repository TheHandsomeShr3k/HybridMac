// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The cards of the six pages. Which one lies where stands in Pages.swift, how they look in Look.swift. What can be chosen and why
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
            if let engine = status.option("engine"), engine.applies {
                VStack(alignment: .leading, spacing: Look.Card.after) {
                    OptionRow(option: engine, reasons: false)
                    if let reason = engine.values.first(where: { $0.id == "arm64ec" })?.blocked, !reason.isEmpty {
                        Caption(reason)
                        if status.setup.done {
                            Button("Set up ARM64EC", action: starter.setUpARM64EC).disabled(!status.setup.possible)
                        }
                    }
                }
                .padding(.top, Look.Card.after)
            }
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
    var isWide = false      // as wide as the page, with two columns
    var isBrief = false     // for a page with less room, beside the original WinMac or below a message: the lines are closer together then, and what else there is to say stands behind the question marks

    static let explained = ["controller", "input_guide", "button_symbols", "first_person"]
    /// Why a look of the symbols is grey, once for all of them: they lack the same
    private var lacking: [String] {
        options.filter { $0.applies && $0.id == "button_symbols" }.flatMap(\.values).map(\.blocked).reduce(into: []) { if !$1.isEmpty, !$0.contains($1) { $0.append($1) } }
    }

    var body: some View {
        Card(title: "Play with") {} content: {
            let first = isWide ? 2 : options.count
            VStack(alignment: .leading, spacing: isBrief ? Look.Card.gap / 4 : Look.Card.gap) {
                if !options.contains(where: { $0.id == "controller" }), starter.status?.option("controller") != nil { PlaysWith(isBrief: isBrief) }
                HStack(alignment: .top, spacing: Look.Controls.apart) {
                    rows(Array(options.prefix(first)))
                    if isWide { rows(Array(options.dropFirst(first))) }
                }
            }
            if !fixed.isEmpty { Caption(fixed) }
        }
    }

    private func rows(_ options: [Status.Option]) -> some View {
        VStack(alignment: .leading, spacing: isBrief ? Look.Card.gap / 4 : Look.Card.gap) {
            ForEach(options) { option in
                OptionRow(option: option, note: option.id == "controller" && !isBrief ? option.text(of: starter.value(option)) : "", reasons: option.id != "button_symbols" && !(isBrief && option.id == "first_person"), explained: Self.explained.contains(option.id))
                if option.id == "button_symbols" { ForEach(lacking, id: \.self) { Caption($0) } }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// What somebody plays with, on the page Game: only which it is, and the way to everything about it.
struct PlaysWith: View {
    @Environment(Starter.self) private var starter
    var isBrief = false     // in one line

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Look.Card.part) {
            Text("You play with").lettering(.label)
            Text(name).lettering(.small).foregroundStyle(.textSoft).lineLimit(isBrief ? 1 : 2)
            Spacer(minLength: 0)
            Button("Change") { starter.page = .controls }.buttonStyle(.textLink).accessibilityHint("Opens the page Controls")
        }
        .frame(minHeight: Look.Card.row)
    }

    private var name: String {
        guard let option = starter.status?.option("controller") else { return "" }
        let chosen = starter.value(option).name, pad = starter.hub.newest.map(\.name)
        return chosen == Starter.keyboard ? "Keyboard and mouse" : chosen == "xbox" ? "\(pad ?? "Controller") (backup)" : pad ?? (isBrief ? "Controller" : "Controller, none is connected")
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
        // The shape of the picture stands beside the title, like the menu of the frame generation: every size below goes with it, and a small window has no room for one more row
        let shape = options.first { $0.id == "aspect" }
        Card(title: "Size and sharpness") {
            if let shape {
                Spacer(minLength: Look.Card.gap)
                OptionControl(option: shape, saysWhy: true).disabled(!shape.applies).fixedSize().help(shape.text)
            }
        } content: {
            if !status.fixed.isEmpty { Caption(status.fixed) }
            if let shape, shape.applies {
                let words = shape.isFixed ? shape.values.first { !$0.blocked.isEmpty }?.blocked ?? "" : shape.text(of: starter.value(shape))
                if !words.isEmpty { Caption(words) }
            }
            VStack(alignment: .leading, spacing: Look.Card.gap) {
                // The faster MetalFX has its line only while MetalFX draws. With FSR 4 it would be one grey line more in a small window
                ForEach(options.filter { $0.id != "aspect" && ($0.id != "metalfx_direct" || $0.applies) }) { OptionRow(option: $0, note: $0.id == "inner" ? $0.isFixed ? "" : status.size : $0.text(of: starter.value($0)), explained: $0.id == "metalfx_direct") }
            }
            .padding(.top, shape == nil ? 0 : Look.Card.after)          // the menu is a little higher than the title
        }
    }
}

struct WorldCard: View {
    @Environment(Starter.self) private var starter
    let options: [Status.Option]
    let effects: [Status.Option]
    let fixed: String
    /// The sentence below has one line, so what the full distance brings and costs takes its place while it is chosen
    private var allTheWay: Bool { options.contains { $0.id == "draw_distance" && starter.value($0).number ?? 0 >= 1 } }

    var body: some View {
        Card(title: "World") {
            Effects(options: effects)
        } content: {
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
            Caption(!fixed.isEmpty ? fixed : allTheWay ? "Far houses are finer at 100 %, for about 4 % graphics time." : "The mark is the game's value. Crowds and cars cost CPU time.")
                .padding(.top, options.last?.badge.isEmpty == false ? Look.Card.part : 0)        // or "untested" would read like its first word
        }
    }
}

/// What the game does to the finished picture: a switch each for what it draws soft, a slider for how dark it makes the corners. The page has no
/// line left for them, so a button beside a title shows them. The question mark says what each of them is.
struct Effects: View {
    @Held private var showing = false
    let options: [Status.Option]

    var body: some View {
        if !options.isEmpty {
            Spacer(minLength: 0)
            Explained(options: options)
            Button("Effects") { showing = true }
                .disabled(!options.contains(where: \.applies)).fixedSize()
                .popover(isPresented: $showing, arrowEdge: .bottom) { EffectsPanel(options: options) }
        }
    }
}

struct EffectsPanel: View {
    let options: [Status.Option]
    /// Why a line is grey, once for all of them: mostly they lack the same
    private var reasons: [String] {
        options.filter(\.applies).flatMap(\.values).map(\.blocked).reduce(into: []) { if !$1.isEmpty, !$0.contains($1) { $0.append($1) } }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Look.Card.gap) {
            ForEach(options) { OptionRow(option: $0, reasons: false).disabled($0.isFixed) }
            ForEach(reasons, id: \.self) { Caption($0) }
        }
        .padding(Look.Popover.inside).frame(width: Look.Popover.width, alignment: .leading)
        .look(on: .popover).presentationBackground(.popover)
    }
}

/// An option with a card of its own: the switch, or the menu where it has more to choose than on and off, stands beside the title, and below it what
/// it does, or why it is not possible.
struct SwitchCard: View {
    @Environment(Starter.self) private var starter
    let option: Status.Option
    var fixed = ""
    var below: Status.Option?       // a switch that belongs to the chosen value: the page has no line left for it, so it is in the menu, and the question mark in the last line says what it is
    var more: Status.Option?        // belongs to it: at the end of the last line, while it does something
    var small: Status.Option?       // a switch that begins this line, whatever the option above says

    var body: some View {
        let reason = option.isFixed ? option.values.first { !$0.blocked.isEmpty }?.blocked : nil
        // Beside a menu there is no room for "untested" either, so the text says it in full
        let text = option.text + (option.isSwitch || option.remark.isEmpty ? "" : " " + option.remark)
        Card(title: option.title) {
            // A long title leaves no room for "untested" in a narrow card. Half of the word would help nobody, and the text below says it too
            ViewThatFits(in: .horizontal) {
                if option.isSwitch { Badge(option: option).fixedSize() }
                Color.clear.frame(width: 0, height: 0)
            }
            .layoutPriority(1)
            Spacer(minLength: Look.Card.gap)
            OptionControl(option: option, saysWhy: true, below: below.flatMap { $0.applies ? $0 : nil }).disabled(!option.applies).fixedSize()
        } content: {
            Caption(fixed.isEmpty ? reason ?? text : fixed)
            GetButton(option: option)
            LastLine(small: small.flatMap { $0.applies ? $0 : nil }, more: more.flatMap { $0.applies ? $0 : nil }, inMenu: below.flatMap { $0.applies ? $0 : nil })
        }
        .help(option.text)
    }
}

/// Anti-lag and the limit of the generated pictures. The page has no room for a line each, and in this card the limit needs only half of its name.
private struct LastLine: View {
    let small, more, inMenu: Status.Option?

    var body: some View {
        if small != nil || more != nil {
            HStack(spacing: Look.Card.gap) {
                if let small {
                    Text(small.title).lettering(.label).foregroundStyle(.text)
                    Explained(options: [small] + [inMenu].compactMap(\.self))
                    OptionControl(option: small).fixedSize()
                }
                Spacer(minLength: Look.Card.beside)
                if let more {
                    Text("Limit").lettering(.label).foregroundStyle(.text).help(more.text)
                    OptionControl(option: more, saysWhy: true).fixedSize()
                }
            }
            .lineLimit(1)
            .frame(minHeight: Look.Card.row)
            ForEach(small?.values.filter { !$0.blocked.isEmpty } ?? []) { Caption($0.blocked) }
            if let more, !more.remark.isEmpty { Caption(more.remark) }
        }
    }
}

/// The same for a choice of several values. Beside the title there is no room for them, so they stand below it.
struct ChoiceCard: View {
    let option: Status.Option
    let fixed: String

    var body: some View {
        Card(title: option.title) { Badge(option: option) } content: {
            OptionControl(option: option).fixedSize().frame(minHeight: Look.Card.row).disabled(!option.applies)
            Caption(fixed.isEmpty ? option.values.first { !$0.blocked.isEmpty }?.blocked ?? option.text : fixed)
            GetButton(option: option)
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
                    Fact(kind: done || shaders.faster == true && !shaders.butFew ? .fine : .waiting, text: shaders.count).frame(minHeight: Look.Card.row)
                    // An empty bar would say the opposite of "All but a few", and a full one that nothing is missing.
                    if !shaders.butFew { bar(Double(done ? shaders.total : shaders.ready) / Double(shaders.total)) }
                }
                if let shaders, !shaders.hint.isEmpty, !starter.mustPrepare { Caption(shaders.hint) }       // then the strip says it
                Line().padding(.vertical, Look.Card.note)
                HStack(alignment: .top, spacing: Look.Card.columns) {
                    work("Translates the shaders of your own copy of the game for exactly this graphics chip. Nothing leaves this Mac.") {
                        Button("Make native") { starter.prepareShaders(all: true) }.buttonStyle(.push(done ? .normal : .main))
                    }
                    work("Only builds the pipelines again, for example after an update of macOS.") {
                        Button("Prewarm") { starter.prepareShaders(all: false) }
                    }
                }
                .disabled(shaders?.ok != true || starter.busy || starter.noRoom)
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
    @Environment(Starter.self) private var starter
    @Held private var asking = false
    let benchmark: Status.Benchmark

    var body: some View {
        let reason = benchmark.reason.isEmpty && starter.mustPrepare ? "Please click \"Make native\" first." : benchmark.reason
        Card(title: "Benchmark") {
            Caption("How fast is this Mac? 4 minutes with a save and settings that are the same for everyone, so the numbers can be compared.")
            HStack(spacing: Look.Card.gap) {
                Button("Benchmark…", systemImage: "stopwatch") { asking = true }.fixedSize().disabled(!reason.isEmpty)
                if !reason.isEmpty { Caption(reason) }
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
                let news = log.text(of: starter.value(log))         // only once per Mac: that it is on now
                ForEach(options) { OptionRow(option: $0, note: $0.text(of: starter.value($0))) }
                Caption(news.isEmpty ? "After a game you can share the log with one click. It is deleted after 72 hours." : news)
            } else {
                Caption("Records how a session ran, as one ZIP file to look at, or to share with one click. Nothing is sent by itself. It is deleted after 72 hours.")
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
            if let on = mac.hanglog, !on.isEmpty { Caption(on) }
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
                if let amd = setup.amd {
                    Button(amd.title) { starter.getAMD(again: amd.again) }.disabled(!setup.possible)
                        .help((amd.again ? "If one of them does not work as it should. " : "") + "It asks before it downloads anything.")
                }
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
                if isNew || unused != nil || updates.earlier == true {
                    Flow {
                        if isNew { Button("Update", action: starter.install).buttonStyle(.push(.main)) }
                        if let unused { Button("Use the new version") { starter.use(version: unused.id) }.help("Built \(unused.built), not in use yet") }
                        if updates.earlier == true { Button("Go back to previous version…", action: starter.chooseVersion) }
                    }
                    .padding(.top, Look.Card.part)
                }
                if updates.previous.isEmpty, let note = updates.note, !note.isEmpty { Caption(note).padding(.top, Look.Card.note) }      // of a version before the sheet says it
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
