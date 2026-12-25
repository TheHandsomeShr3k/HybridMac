// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The two pages of the first start: one question, then the steps with their check marks (Installer.swift does the work). Beside them
// stands a house with a floor for every step.
import AppKit
import SwiftUI

struct InstallPage: View {
    @Environment(Starter.self) private var starter

    var body: some View {
        @Bindable var installer = starter.installer
        let m = Look.Setup.self, right = m.left + m.house + m.right
        GeometryReader { window in
            let size = window.size, margin = max(0, (size.width - Look.widest) / 2), column = size.width - 2 * margin - Look.side - right
            Seaside(stage: .page) { context, width, shore in context.sun(width - margin - (width < Look.narrow ? 262 : right), shore - 22, radius: 52) }
            PageHead(title: installer.page == .question ? "Install HybridMac" : "Installing HybridMac", text: installer.summary) {
                Link(destination: URL(string: Outside.guidePage)!) { Label("Guide", systemImage: "book") }.buttonStyle(.push(.sky))
            }
            .padding(.horizontal, margin)
            VStack(spacing: 0) {
                ScrollView {
                    VStack(alignment: .leading, spacing: m.gap) {
                        if installer.page == .question { InstallQuestion(installer: installer) } else { InstallSteps(installer: installer) }
                    }
                    .frame(width: column).padding(.top, m.top - m.sky).padding(.bottom, 10).frame(maxWidth: .infinity, alignment: .leading)
                }
                .mask {
                    VStack(spacing: 0) {
                        LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom).frame(height: m.fade)
                        Color.black
                        LinearGradient(colors: [.black, .clear], startPoint: .top, endPoint: .bottom).frame(height: m.fadeFoot)
                    }
                }
                InstallFoot(installer: installer).padding(.bottom, m.below).frame(height: m.foot, alignment: .bottom).padding(.trailing, m.scroller + 4)
            }
            .frame(width: column + m.scroller).padding(.top, m.sky).padding(.leading, margin + Look.side)
            Hotel(installer: installer, floor: min(m.floor.upperBound, max(m.floor.lowerBound, (size.height - 282) / 7)), beside: margin + m.right)
                .padding(.trailing, margin + m.right).padding(.bottom, m.ground)
                .frame(width: size.width, height: size.height, alignment: .bottomTrailing)
        }
        .ignoresSafeArea(edges: .top)
        .sheet(item: $installer.openLog) { LogFileSheet(file: $0.url) }
        .modifier(Asking(question: installer.question, answer: installer.answer))
    }
}

/// The buttons at the bottom.
private struct InstallFoot: View {
    let installer: Installer

    var body: some View {
        HStack(spacing: 10) {
            if installer.page == .question {
                Button("Not now") { installer.outside.quit() }
                Spacer(minLength: 12)
                Button("Install", action: installer.agree).buttonStyle(.push(.large)).keyboardShortcut(.defaultAction).disabled(!installer.hasSpace || !installer.newEnough)
            } else {
                Button("Show log") { installer.openLog = LogFile(url: installer.log) }.buttonStyle(.textLink)
                Spacer(minLength: 12)
                if installer.stopped {
                    Caption(installer.working ? "Stopping…" : "What is finished stays.")
                    Button("Continue", action: installer.go).buttonStyle(.push(.main)).disabled(installer.working)
                } else if installer.working {
                    Button("Stop", action: installer.stop)
                }
            }
        }
    }
}

// MARK: The cards

/// A card with rows. Between two of them is a line where one has something to read.
private struct StepCard<Corner: View, Content: View>: View {
    let title: String
    var turn = false
    @ViewBuilder let corner: Corner
    @ViewBuilder let content: Content

    var body: some View {
        let m = Look.Step.self
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: m.gap) {
                Text(title).lettering(.heading).frame(maxWidth: .infinity, alignment: .leading).accessibilityAddTraits(.isHeader)
                corner
            }
            .frame(minHeight: Look.Card.title).padding(.bottom, m.belowTitle)
            Group(subviews: content) { rows in
                ForEach(Array(zip(rows.indices, rows)), id: \.1.id) { i, row in
                    let open = row.containerValues.isOpen, afterOpen = i > 0 && rows[i - 1].containerValues.isOpen
                    if i > 0, open || afterOpen { Line() }
                    row.padding(.top, afterOpen && !open ? m.after : 0)
                }
            }
        }
        .padding(m.inside).frame(maxWidth: .infinity, alignment: .leading)
        .modifier(Cardboard())
        .overlay(alignment: .topTrailing) { if turn { Sticker(text: "Your turn", turn: true).offset(x: -19.5, y: -8.5) } }
    }
}

extension StepCard where Corner == EmptyView {
    init(title: String, turn: Bool = false, @ViewBuilder content: () -> Content) { self.init(title: title, turn: turn, corner: { EmptyView() }, content: content) }
}

/// Whether a row has a sentence below its name
private struct OpenRow: ContainerValueKey { static let defaultValue = false }

extension ContainerValues {
    fileprivate var isOpen: Bool {
        get { self[OpenRow.self] }
        set { self[OpenRow.self] = newValue }
    }
}

struct InstallQuestion: View {
    let installer: Installer

    var body: some View {
        let downloads = installer.downloads, m = Look.Setup.self
        if !installer.newEnough {
            Banner(.attention, "HybridMac needs macOS \(Outside.needed). This Mac has macOS \(installer.outside.macOS). Nothing was downloaded or changed. After the update of macOS you can go on here.") {
                Button("Open Software Update", action: installer.openSoftwareUpdate)
            }
        }
        if !installer.hasSpace {
            Banner(.full, "This needs \(Int(installer.space)) GB of free space. This Mac has \(Int(installer.free)) GB. As soon as there is room, you can go on here.")
        }
        let memory = ProcessInfo.processInfo.physicalMemory >> 30
        if memory < 16 {
            Banner(.attention, "The game needs 16 GB of memory. This Mac has \(memory) GB: HybridMac can be built here, but the game will not start.")
        }
        StepCard(title: "You need") {
            if !installer.done(.homebrew) { need("lock", "The password of an administrator of this Mac, once. Apple's Installer asks for it, this app never does.") }
            if !installer.done(.toolkit) { need("person.crop.circle", "An Apple Account, for one file from Apple. A free one is enough.") }
            need("gamecontroller", "Your own copy of the game.")
        }
        StepCard(title: "This is downloaded") {
            Text("Together at most").lettering(.label).frame(height: 30)
            Text(Int(downloads.map(\.mb).reduce(0, +) * 1e6).asSize).lettering(.lead).monospacedDigit()
        } content: {
            Grid(alignment: .topLeading, horizontalSpacing: m.between, verticalSpacing: m.line) {
                ForEach(downloads) { load in
                    GridRow {
                        Text(load.kurz ?? load.was).fixedSize().help(load.was)
                        Text(load.woher).foregroundStyle(.textSoft).truncationMode(.tail).help(load.woher).frame(maxWidth: .infinity, alignment: .leading)
                        Text(load.size).fontWeight(.bold).monospacedDigit().fixedSize().gridColumnAlignment(.trailing)
                    }
                }
            }
            .lettering(.small).lineLimit(1).padding(.vertical, m.line)
            Caption("What this Mac already has is not loaded again.").padding(.top, m.above)
        }
    }

    private func need(_ symbol: String, _ text: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: symbol).lettering(.symbol(Look.Setup.symbol, .semibold)).frame(width: Look.Setup.column).accessibilityHidden(true)
            Text(text).lines(.plain)
        }
        .frame(minHeight: Look.Setup.need)
    }
}

struct InstallSteps: View {
    let installer: Installer

    var body: some View {
        StepCard(title: "Your part", turn: Installer.Step.own.contains { installer.states[$0] == .yours }) {
            row(.tools, "Apple's developer tools", tools) {
                if installer.tools == .missing { Button("Show the window again") { installer.press(.tools) }.buttonStyle(.push(.turn)) }
                if installer.tools == .old { Button("Open Software Update") { installer.press(.tools) }.buttonStyle(.push(.turn)) }
            }
            row(.rosetta, "Rosetta", "Lets Macs with Apple's chip run the game. With the button you agree to Apple's licence for it.") {
                Link("Licence", destination: URL(string: Outside.licencePage)!).buttonStyle(.textLink)
                Button("Agree and install") { installer.press(.rosetta) }.buttonStyle(.push(.turn))
            }
            row(.homebrew, "Homebrew", "Brings the build tools. Apple's Installer opens and asks for the password of an administrator of this Mac.") {
                Button("Open the installer") { installer.press(.homebrew) }.buttonStyle(.push(.turn))
            }
            row(.toolkit, "Apple's Game Porting Toolkit", toolkit) {
                Button("Choose file…", action: installer.chooseToolkit)
                Button("Open Apple's page") { installer.press(.toolkit) }.buttonStyle(.push(.turn))
            }
        }
        StepCard(title: "Goes by itself") {
            row(.files, "Source code of HybridMac", "Loading it from GitHub.") {}
            if installer.parts.isEmpty || installer.states[.setup].map(\.isFailed) == true {
                row(.setup, "Building everything", installer.saying) {}
            }
            ForEach(installer.parts) { InstallRow(title: $0.text, state: $0.state, text: installer.saying) {} }
            row(.app, "The app in Applications", "It opens by itself when it is ready.") {}
        }
    }

    private var tools: String {
        switch installer.tools {
        case .old: "The ones on this Mac are too old for this. Software Update has the new ones."
        case .licence: "Open Xcode once and agree to its licence. This goes on by itself then."
        default: "macOS shows a window: click Install, then Agree. Apple loads them, that takes a while."
        }
    }

    private var toolkit: String {
        if !installer.hint.isEmpty { return installer.hint }
        return "Load it on Apple's page and leave the file in Downloads. A free Apple Account is enough."
    }

    private func row(_ step: Installer.Step, _ title: String, _ text: String, @ViewBuilder action: () -> some View) -> some View {
        let state = installer.states[step] ?? .waiting
        return InstallRow(title: title, state: state, text: step == .homebrew && state.isWorking ? "Loading it, \(installer.loaded.asSize) of \(Outside.packageBytes.asSize)." : text) {
            if state == .yours { action() }
            if state.isFailed {
                Button("Show log") { installer.openLog = LogFile(url: installer.log) }.buttonStyle(.textLink)
                Button("Try again") { installer.again(step) }.buttonStyle(.push(.main))
            }
        }
    }
}

extension Installer {
    /// The sentence below the title: what comes now
    var summary: String {
        if page == .question { return "It is built on this Mac from its source code. That takes about 6 minutes on an M5 Pro, plus the downloads. Other Macs are not measured." }
        if stopped { return "Stopped." }
        if !working, states.values.contains(where: \.isFailed) { return "One step did not work. Try again goes on from there, what is finished stays." }
        if done(.setup) { return "Almost there." }
        let open = Step.own.filter { !done($0) }
        if open == [.toolkit], done(.files), !goesOn { return "Everything waits for Apple's Game Porting Toolkit now." }
        if open.isEmpty { return "Your part is done. The rest takes about 6 minutes on an M5 Pro, plus the downloads. Other Macs are not measured." }
        return "Do your part in any order. The rest starts by itself, and goes on next time if you close the app."
    }
}

extension Installer.Step {
    /// Those that need the user
    static let own: [Self] = [.tools, .rosetta, .homebrew, .toolkit]
}

struct InstallRow<Action: View>: View {
    let title: String
    let state: Installer.State
    let text: String
    @ViewBuilder let action: Action

    /// What waits or is done needs no more words.
    private var sentence: String {
        switch state {
        case .failed(let why): why
        case .waiting, .done: ""
        case .yours, .working: text
        }
    }

    var body: some View {
        let open = !sentence.isEmpty
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Look.Step.gap) {
                words
                end
            }
            VStack(alignment: .trailing, spacing: Look.Card.gap) {
                words
                end
            }
        }
        .padding(.vertical, open ? Look.Setup.row : 0).frame(minHeight: Look.Step.height)
        .containerValue(\.isOpen, open)
    }

    private var words: some View {
        HStack(spacing: Look.Step.gap) {
            Sign(state.sign, small: true).frame(width: Look.Step.sign)
            VStack(alignment: .leading, spacing: 0) {
                Text(title).lines([.waiting, .done].contains(state) ? .stepQuiet : .step).foregroundStyle(state == .waiting ? .textSoft : .text)
                if !sentence.isEmpty { Caption(sentence) }
            }
            .frame(minWidth: Look.Setup.words, idealWidth: Look.Setup.words, maxWidth: .infinity, alignment: .leading)
        }
        .accessibilityElement(children: .combine)
    }

    /// On the right: its buttons, or how it stands. VoiceOver has that from the sign.
    @ViewBuilder private var end: some View {
        switch state {
        case .waiting: Caption("Not started").accessibilityHidden(true)
        case .done: Caption("Done").accessibilityHidden(true)
        case .working(let since): Text(since, style: .timer).lettering(.time).monospacedDigit().fixedSize()
        case .yours, .failed: HStack(spacing: 10) { action }.fixedSize()
        }
    }
}

extension Installer.State {
    var sign: Sign.Kind {
        switch self {
        case .waiting: .open
        case .yours: .yours
        case .working: .working
        case .done: .done
        case .failed: .trouble
        }
    }
}

// MARK: The house

/// Every step has a floor, and its windows light up when the step is done. It is drawn like the hotels in Seaside.swift, only larger, and says
/// nothing that is not in the cards. `beside`: how far it is to the edge of the window.
private struct Hotel: View {
    @Environment(\.accessibilityReduceMotion) private var still
    let installer: Installer
    let floor, beside: CGFloat

    private static let floors: [(step: Installer.Step, name: String, neon: Paint)] = [
        (.app, "The app", .neonA), (.setup, "Building everything", .neonC), (.files, "Source code", .neonB), (.toolkit, "Porting toolkit", .neonA),
        (.homebrew, "Homebrew", .neonC), (.rosetta, "Rosetta", .neonB), (.tools, "Developer tools", .neonA)]

    /// Before the question is answered nothing is anybody's turn, and Setup that waits for the toolkit does not build.
    private func state(_ step: Installer.Step) -> Installer.State {
        let state = installer.states[step] ?? .waiting, rests = installer.page == .question || step == .setup && !installer.goesOn && state.isWorking
        return rests && state != .done ? .waiting : state
    }

    var body: some View {
        let width = Look.Setup.house, loaded = min(1, Double(installer.loaded) / Double(Outside.packageBytes))
        VStack(spacing: 0) {
            ForEach(Self.floors, id: \.step) { step, name, neon in
                let state = state(step)
                Floor(name: name, state: state, note: step == .homebrew ? "\(Int((100 * loaded).rounded())) %" : "", neon: neon, height: floor).animation(still ? nil : Look.light, value: state)
            }
            entrance
        }
        .frame(width: width)
        .background {
            ZStack(alignment: .top) {
                Look.corner(7).fill(.house).frame(width: 0.4 * width, height: 60).offset(y: -34)
                Look.corner(7).fill(.house).frame(width: 0.72 * width, height: 44).offset(y: -17)
                Look.corner(8).fill(.house)
            }
        }
        .background(alignment: .bottomLeading) { Palm(height: 52, lean: -3, scale: 0.8).offset(x: -59, y: 2) }
        .overlay(alignment: .bottomTrailing) { Palm(height: 96, lean: 9, scale: 0.9).offset(x: 116, y: 3) }
        .overlay(alignment: .bottomLeading) { Capsule().fill(.edge).frame(width: width + beside + 30, height: 3).offset(x: -21.5, y: 3) }
        .accessibilityHidden(true).allowsHitTesting(false)
    }

    private var entrance: some View {
        ZStack(alignment: .bottom) {
            HStack {
                Look.corner(4).fill(.housePane).frame(width: 46, height: 18)
                Spacer()
                Look.corner(4).fill(.housePane).frame(width: 46, height: 18)
            }
            .padding(.horizontal, 22).padding(.bottom, 12)
            Look.corner(4).fill(.paneLit).overlay { Rectangle().fill(.house).frame(width: 3) }.frame(width: 40, height: 32)
            Capsule().fill(.neonA).frame(width: 68, height: 9).padding(.bottom, 31)
        }
        .frame(height: 50, alignment: .bottom)
        .overlay(alignment: .top) { Ledge(paint: .houseLine) }
    }

    private struct Floor: View {
        let name: String, state: Installer.State, note: String, neon: Paint, height: CGFloat

        private var sign: String? {
            switch state {
            case .done: "checkmark.circle.fill"
            case .yours: "hand.point.up.left.fill"
            case .failed: "exclamationmark.triangle.fill"
            case .working, .waiting: nil
            }
        }

        var body: some View {
            let lit = state == .done ? 5 : state.isWorking ? 3 : 0
            VStack(alignment: .leading, spacing: 7) {
                HStack {
                    Text(name)
                    Spacer(minLength: 0)
                    if let sign { Image(systemName: sign).lettering(.symbol(15, .bold)) } else if state.isWorking { Text(note).monospacedDigit() }
                }
                .lettering(.floor).frame(height: 16)
                if height >= Look.Setup.windows {
                    HStack(spacing: 9) {
                        ForEach(0..<5) { i in Look.corner(4).fill(i < lit ? .housePaneLit : .housePane).overlay { Rectangle().fill(.house).frame(width: 2.5) } }
                    }
                }
            }
            .padding(.top, 12).padding(.bottom, 11).padding(.horizontal, 17).frame(height: height, alignment: .top)
            .overlay(alignment: .top) {
                switch state {
                case .done, .working: Ledge(paint: neon, on: true)
                case .yours: Ledge(paint: .turn, on: true)
                case .failed: Ledge(paint: .danger)
                case .waiting: Ledge(paint: .houseLine)
                }
            }
        }
    }

    /// A tube along the front, above the windows of a floor. One that is on glows at night.
    private struct Ledge: View {
        @Environment(\.colorScheme) private var scheme
        let paint: Paint
        var on = false

        var body: some View {
            Capsule().fill(paint).background { if on, scheme == .dark { Capsule().fill(paint.opacity(0.28)).padding(-4.8) } }
                .frame(height: 4).padding(.horizontal, -7).offset(y: 1)
        }
    }

    /// Its foot is in the middle of the lower edge.
    private struct Palm: View {
        let height, lean, scale: CGFloat

        var body: some View {
            Canvas { context, size in context.palm(size.width / 2, size.height, height: height, lean: lean, scale: scale) }.frame(width: 2 * height, height: 1.5 * height)
        }
    }
}

// MARK: Questions and the log

/// A yes or no from the user. Only the two buttons answer (Escape is no): closing the dialog by itself must never count as an answer.
struct Asking: ViewModifier {
    let question: Message?
    let answer: (Bool) -> Void

    func body(content: Content) -> some View {
        content.alert(question?.title ?? "May this be downloaded?", isPresented: Binding { question != nil } set: { _ in }, presenting: question) { question in
            Button(question.yes ?? "Download") { answer(true) }
            Button(question.no ?? "Don't download", role: .cancel) { answer(false) }
        } message: { Text($0.text ?? "") }
    }
}

/// The end of a log of the installation. The name of the home folder is not shown, so that a copy can be passed on.
struct LogFileSheet: View {
    @Environment(\.dismiss) private var dismiss
    let file: URL

    static func text(_ file: URL) -> String {
        guard let all = try? Data(contentsOf: file) else { return "There is no log yet." }
        return String(decoding: all.suffix(200_000), as: UTF8.self).replacing(NSHomeDirectory(), with: "~").replacing(NSUserName(), with: "me")
    }

    var body: some View {
        let text = Self.text(file)
        Sheet(title: "Log", width: 720) {
            Printout(text: text, height: 372).defaultScrollAnchor(.bottom, for: .initialOffset)
            HStack(spacing: 10) {
                Button("Copy") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(text, forType: .string)
                }
                Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([file]) }
                Spacer()
                Button("Done") { dismiss() }.buttonStyle(.push(.main)).keyboardShortcut(.defaultAction)
            }
        }
    }
}
