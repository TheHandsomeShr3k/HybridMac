// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The two pages of the first start: one question, then the steps with their check marks (Installer.swift does the work).
import AppKit
import SwiftUI

struct InstallPage: View {
    @Environment(Starter.self) private var starter

    var body: some View {
        @Bindable var installer = starter.installer
        VStack(spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    if installer.page == .question { InstallQuestion(installer: installer) } else { InstallSteps(installer: installer) }
                }
                .padding(20)
            }
            Divider()
            HStack(spacing: 12) {
                if installer.page == .question {
                    Link("Guide", destination: URL(string: Outside.guidePage)!)
                    Spacer(minLength: 12)
                    Button("Not now") { installer.outside.quit() }.controlSize(.extraLarge)
                    Button("Install", action: installer.agree)
                        .buttonStyle(.borderedProminent).controlSize(.extraLarge).keyboardShortcut(.defaultAction).disabled(!installer.hasSpace)
                } else {
                    Button("Show log") { installer.openLog = LogFile(url: installer.log) }.buttonStyle(.link)
                    Link("Guide", destination: URL(string: Outside.guidePage)!)
                    Spacer(minLength: 12)
                    if installer.stopped {
                        Text(installer.working ? "Stopping…" : "What is finished stays.").foregroundStyle(.secondary)
                        Button("Continue", action: installer.go).controlSize(.extraLarge).disabled(installer.working)
                    } else if installer.working {
                        Button("Stop", action: installer.stop).controlSize(.extraLarge)
                    }
                }
            }
            .padding(.horizontal, 20).padding(.vertical, 14)
        }
        .sheet(item: $installer.openLog) { LogFileSheet(file: $0.url) }
        .modifier(Asking(question: installer.question, answer: installer.answer))
    }
}

struct InstallTitle: View {
    let title, text: String

    var body: some View {
        HStack(spacing: 14) {
            Image(nsImage: NSApplication.shared.applicationIconImage).resizable().frame(width: 56, height: 56).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(.title2.bold()).accessibilityAddTraits(.isHeader)
                Caption(text)
            }
        }
    }
}

struct InstallQuestion: View {
    let installer: Installer

    var body: some View {
        let downloads = installer.downloads
        InstallTitle(title: "Install HybridMac", text: "It is built on this Mac from its source code. That takes about 15 minutes on an M5 Pro, plus the downloads. Other Macs are not measured.")
        if !installer.hasSpace {
            Banner(symbol: "externaldrive.badge.exclamationmark", tint: .orange,
                   text: "This needs \(Int(installer.space)) GB of free space. This Mac has \(Int(installer.free)) GB. As soon as there is room, you can go on here.")
        }
        Card(title: "You need", symbol: "person") {
            if !installer.done(.homebrew) { need("lock", "The password of this Mac, once. Apple's Installer asks for it, this app never does.") }
            if !installer.done(.toolkit) { need("person.crop.circle", "An Apple Account, for one file from Apple. A free one is enough.") }
            need("gamecontroller", "Your own copy of the game.")
        }
        Card(title: "This is downloaded", symbol: "arrow.down.circle") {
            Grid(alignment: .topLeading, horizontalSpacing: 20, verticalSpacing: 6) {
                ForEach(downloads) { load in
                    GridRow {
                        Text(load.kurz ?? load.was).help(load.was).frame(maxWidth: .infinity, alignment: .leading)
                        Text(load.woher).foregroundStyle(.secondary).lineLimit(1).truncationMode(.tail).help(load.woher).frame(maxWidth: 330, alignment: .leading)
                        Text(load.size).monospacedDigit().gridColumnAlignment(.trailing).fixedSize()
                    }
                }
                Divider()
                GridRow {
                    Text("Together at most").fontWeight(.semibold)
                    Text("")
                    Text(Int(downloads.map(\.mb).reduce(0, +) * 1e6).asSize).fontWeight(.semibold).monospacedDigit().fixedSize()
                }
            }
            Caption("What this Mac already has is not loaded again."
                    + (installer.outside.macOS < 27 ? " The faster Hybrid version needs macOS 27; on this macOS you get Classic." : ""))
        }
    }

    private func need(_ symbol: String, _ text: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: symbol).frame(width: 22).accessibilityHidden(true)
            Text(text).fixedSize(horizontal: false, vertical: true)
        }
    }
}

struct InstallSteps: View {
    let installer: Installer

    var body: some View {
        InstallTitle(title: installer.page == .steps ? "Installing HybridMac" : "HybridMac", text: summary)
        Card(title: "Your part", symbol: "person") {
            row(.tools, "Apple's developer tools", tools) {
                if installer.tools == .missing { Button("Show the window again") { installer.press(.tools) } }
                if installer.tools == .old { Button("Open Software Update") { installer.press(.tools) } }
            }
            row(.rosetta, "Rosetta", "Lets Macs with Apple's chip run the game. With the button you agree to Apple's licence for it.") {
                Link("Licence", destination: URL(string: Outside.licencePage)!)
                Button("Agree and install") { installer.press(.rosetta) }
            }
            row(.homebrew, "Homebrew", "Brings the build tools. Apple's Installer opens and asks for the password of an administrator of this Mac.") {
                Button("Open the installer") { installer.press(.homebrew) }.buttonStyle(.push(.turn))
            }
            row(.toolkit, "Apple's Game Porting Toolkit", toolkit) {
                Button("Choose file…", action: installer.chooseToolkit)
                Button("Open Apple's page") { installer.press(.toolkit) }
            }
        }
        Card(title: "Goes by itself", symbol: "gearshape.2") {
            row(.files, "Source code of HybridMac", "Loading it from GitHub.") {}
            if installer.parts.isEmpty || installer.states[.setup].map(\.isFailed) == true {
                row(.setup, "Building everything", installer.saying) {}
            }
            ForEach(installer.parts) { InstallRow(title: $0.text, state: $0.state, text: installer.saying) {} }
            row(.app, "The app in Applications", "It opens by itself when it is ready.") {}
        }
    }

    private var summary: String {
        if installer.stopped { return "Stopped." }
        if !installer.working, installer.states.values.contains(where: \.isFailed) { return "One step did not work. Try again goes on from there, what is finished stays." }
        if installer.done(.setup) { return "Almost there." }
        let open = [Installer.Step.tools, .rosetta, .homebrew, .toolkit].filter { !installer.done($0) }
        if open == [.toolkit], installer.done(.files), !installer.goesOn { return "Everything waits for Apple's Game Porting Toolkit now." }
        if open.isEmpty { return "Your part is done. The rest takes about 15 minutes on an M5 Pro, plus the downloads. Other Macs are not measured." }
        return "Do your part in any order. The rest starts by itself, and goes on next time if you close the app."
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

    @ViewBuilder private func row(_ step: Installer.Step, _ title: String, _ text: String, @ViewBuilder action: () -> some View) -> some View {
        let state = installer.states[step] ?? .waiting
        InstallRow(title: title, state: state, text: step == .homebrew && state.isWorking ? "Loading it, \(installer.loaded.asSize) of \(Outside.packageBytes.asSize)." : text) {
            if state == .yours { action() }
            if state.isFailed {
                Button("Show log") { installer.openLog = LogFile(url: installer.log) }
                Button("Try again") { installer.again(step) }
            }
        }
    }
}

extension Installer.State {
    /// What VoiceOver says for the picture in front
    var name: String {
        switch self {
        case .waiting: "Not started"
        case .yours: "Your turn"
        case .working: "Working"
        case .done: "Done"
        case .failed: "Failed"
        }
    }
}

struct InstallRow<Action: View>: View {
    let title: String
    let state: Installer.State
    let text: String
    @ViewBuilder let action: Action

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            picture.frame(width: 18).accessibilityLabel(state.name)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).fontWeight(state == .done || state == .waiting ? .regular : .semibold).foregroundStyle(state == .waiting ? .secondary : .primary)
                if case .failed(let why) = state { Caption(why) } else if state != .done, state != .waiting, !text.isEmpty { Caption(text) }
            }
            Spacer(minLength: 12)
            if case .working(let since) = state { Text(since, style: .timer).monospacedDigit().foregroundStyle(.secondary) }
            action
        }
    }

    @ViewBuilder private var picture: some View {
        switch state {
        case .waiting: Image(systemName: "circle").foregroundStyle(.secondary)
        case .yours: Image(systemName: "hand.point.up.left.fill").foregroundStyle(.tint)
        case .working: ProgressView().controlSize(.small)
        case .done: Image(systemName: "checkmark.circle.fill").foregroundStyle(.green)
        case .failed: Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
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
        VStack(alignment: .leading, spacing: 14) {
            Text("Log").font(.title2.bold())
            ScrollView { Text(verbatim: text).font(.caption.monospaced()).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading).padding(8) }
                .defaultScrollAnchor(.bottom)
                .frame(height: 380).background(.background.secondary, in: .rect(cornerRadius: 6))
            HStack {
                Button("Copy") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(text, forType: .string)
                }
                Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([file]) }
                Spacer()
                Button("Done") { dismiss() }.keyboardShortcut(.defaultAction)
            }
        }
        .padding(20).frame(width: 720)
    }
}
