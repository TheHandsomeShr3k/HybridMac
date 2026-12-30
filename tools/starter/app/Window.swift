// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The one window: the sky with the name, this Mac and the big button, the bar with the six tabs, and the open page. What there is to
// say stands in one strip above its cards. The cards are in Pages.swift.
import SwiftUI

/// The tabs in their order, which is also that of Command-1 to Command-6.
enum PageName: String, CaseIterable, Identifiable {
    case game, controls, picture, shaders, performance, mac
    var id: Self { self }

    var title: String {
        switch self {
        case .game: "Game"
        case .controls: "Controls"
        case .picture: "Picture"
        case .shaders: "Shaders"
        case .performance: "Performance"
        case .mac: "This Mac"
        }
    }

    var symbol: String {
        switch self {
        case .game: "play.fill"
        case .controls: "gamecontroller.fill"
        case .picture: "display"
        case .shaders: "wand.and.stars"
        case .performance: "gauge.with.needle"
        case .mac: "laptopcomputer"
        }
    }
}

struct MainWindow: View {
    @Environment(Starter.self) private var starter
    @Held private var dropping = false

    private var page: Fit.Page {
        switch starter.installer.page {
        case .question, .steps: .install
        case .looking, .none: starter.openLog?.benchmark.builtin.isEmpty == false ? .result : .tabs
        }
    }

    var body: some View {
        @Bindable var starter = starter
        Group {
            switch starter.installer.page {
            case .question, .steps: InstallPage()
            case .looking: Home(status: nil)
            case .none: Home(status: starter.status)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .onGeometryChange(for: Fit.self) { [page] in Fit(window: $0.size, page: page) } action: { Look.fit = $0 }
        .ignoresSafeArea()              // the sky goes up to the edge, behind the three buttons of the window
        .task { await starter.open() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in Task { await starter.comeBack() } }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didChangeScreenParametersNotification)) { _ in Task { await starter.screensChanged() } }
        .dropDestination(for: URL.self) { urls, _ in
            guard let url = urls.first, !starter.busy, starter.installer.page != .question else { return false }
            if starter.installer.page == .steps { starter.installer.choose(toolkit: url) } else if url.hasDirectoryPath { starter.use(privateFolder: url) } else { starter.choose(game: url) }
            return true
        } isTargeted: { dropping = $0 }
        .overlay { if dropping { Look.corner(Look.Drop.radius).strokeBorder(.on, lineWidth: Look.Drop.line).padding(Look.Drop.inside).ignoresSafeArea().allowsHitTesting(false) } }
        .modifier(OpenLog())
        .alert(starter.notice?.title ?? "", isPresented: Binding { starter.notice != nil } set: { if !$0 { starter.notice = nil } },
               presenting: starter.notice) { notice in
            if let session = notice.unsaved { Button("Save log") { starter.saveLog(of: session) } }
            if notice.setup { Button("Run Setup", action: starter.runSetup) }
            if let photo = notice.photo { Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([photo]) } }
            Button("OK", role: .cancel) {}
        } message: { Text($0.text) }
        .confirmationDialog("Switch to the new version now?", isPresented: Binding { starter.switchTo != nil } set: { if !$0 { starter.switchTo = nil } },
                            presenting: starter.switchTo) { message in
            Button("Switch now") { if let id = message.version { starter.use(version: id, agreed: true) } }
            Button("Later", role: .cancel) {}
        } message: { Text($0.text ?? "") }
        .modifier(Asking(question: starter.question, answer: starter.answer))
        .sheet(item: $starter.importing) { ImportSheet(model: $0) }
        .sheet(item: $starter.goingBack) { BackSheet(choice: $0) }
        .modifier(OpenKeys())
        .modifier(OpenPopup())
    }
}

/// The sky and the tabs stay where they are. A page scrolls only if something on it is unusually long (Fit).
private struct Home: View {
    @Environment(Starter.self) private var starter
    @Environment(\.accessibilityReduceMotion) private var still
    let status: Status?                 // nil until the core has answered

    var body: some View {
        GeometryReader { window in
            let width = min(Look.widest, window.size.width - 2 * Look.side), left = (window.size.width - width) / 2
            VStack(spacing: 0) {
                Head(status: status, width: width, spare: window.size.height - Look.fit.height * Look.zoom)
                if let status {
                    ZStack { OpenPage(page: starter.page, status: status, width: width, left: left).id(starter.page).transition(.opacity) }
                        .animation(still ? nil : Look.turnPage, value: starter.page)
                } else {
                    VStack(spacing: Look.Head.waitingGap) {
                        Ring()
                        Text("Looking at this Mac…").lettering(.lead)
                    }
                    .padding(.top, Look.Head.waiting).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                    .accessibilityElement(children: .combine)
                }
            }
            .environment(\.isLow, Look.fit.low)
        }
    }
}

// MARK: The sky

private struct Head: View {
    @Environment(Starter.self) private var starter
    let status: Status?
    let width, spare: CGFloat               // `spare`: how much higher the window is than any page needs. The sky gets it

    var body: some View {
        let at = Look.Head.self, fit = Look.fit, more = max(0, min(at.grows, spare))
        ZStack(alignment: .top) {
            Sky(stage: (fit.flat ? Seaside.Stage.flat : fit.low ? .low : .tall).grown(by: more / fit.zoom))
            // In the flat head everything stands in one row, so the big button and those on the right never lie on each other
            (fit.flat ? AnyLayout(HStackLayout(alignment: .top, spacing: at.between)) : AnyLayout(ZStackLayout(alignment: .topLeading))) {
                (fit.flat ? AnyLayout(HStackLayout(alignment: .top, spacing: at.beside)) : AnyLayout(VStackLayout(alignment: .leading, spacing: 0))) {
                    VStack(alignment: .leading, spacing: at.mac) {
                        Wordmark(text: "HybridMac").frame(height: at.nameHeight).offset(x: at.nameLeft)
                        if let status {
                            Text(status.mac.line).lettering(.below).lineLimit(1).minimumScaleFactor(0.8)
                                .frame(maxWidth: width - at.houses, minHeight: at.macHeight, alignment: .leading).offset(x: at.macLeft)
                        }
                    }
                    .fixedSize(horizontal: fit.flat, vertical: true).allowsHitTesting(false)
                    if status != nil { PlayButton().padding(.top, fit.flat ? at.startFlat : fit.low ? at.startLow : at.start) }
                }
                .padding(.top, (fit.flat ? at.nameFlat : at.name) + more / 2)
                HStack(spacing: at.between) {
                    if let status {
                        let sign = status.mac.missing.isEmpty ? "checkmark.circle.fill" : "info.circle.fill"
                        ViewThatFits(in: .horizontal) {
                            Button(status.able, systemImage: sign) { starter.page = .mac }.fixedSize()
                            Button { starter.page = .mac } label: { Label(status.able, systemImage: sign).labelStyle(.iconOnly).lettering(Push.Kind.sky.symbol) }.fixedSize()
                        }
                        .help("\(status.able). What this Mac can do is on the tab This Mac.")
                    }
                    GuideButton(title: "Guide").fixedSize()
                    DaylightButton(outside: starter.installer.outside)
                }
                .buttonStyle(.push(.sky)).frame(maxWidth: .infinity, alignment: .trailing).offset(y: at.buttons)
            }
            .frame(width: width)
            if status != nil {
                Tabs(pages: PageName.allCases.map { Tabs.Page(id: $0.rawValue, title: $0.title, symbol: $0.symbol, news: starter.news(on: $0)) }, selected: starter.page.rawValue) {
                    starter.page = PageName(rawValue: $0) ?? .game
                }
                .offset(y: (fit.flat ? at.tabsFlat : fit.low ? at.tabsLow : at.tabs) + more)
            }
        }
    }
}

/// The place, which is also what the window is moved by, so words on it let the pointer through. The sun rises while the shaders are prepared.
private struct Sky: View {
    @Environment(Starter.self) private var starter
    @Environment(\.accessibilityReduceMotion) private var still
    let stage: Seaside.Stage

    var body: some View {
        let left = starter.work == .shaders && !still ? 1 - (starter.share ?? 0) : 0
        Seaside(stage: stage, sunDown: (left * Look.Head.units.sunDown).rounded())
            .background { Color.clear.contentShape(.rect).gesture(WindowDragGesture()).allowsWindowActivationEvents() }
    }
}

/// The big button. It starts the game, and while the game starts and runs the same button ends it. If this version needs new shaders, it makes those first. While it
/// does, only the strip and the card have a "Pause": here the second half of a double-click would stop it at once. Why it is locked, and why it is not the game,
/// says the strip.
struct PlayButton: View {
    @Environment(Starter.self) private var starter

    var body: some View {
        Group {
            switch starter.work {
            case .starting:
                ending("Stop", Text("Starting…")) { Ring(size: Look.Head.ring, paint: starter.stopping ? .field : .onMain) }
            case .playing(let since):
                ending("Quit game", Text("Playing for \(Text(since, style: .timer))").monospacedDigit()) { Image(systemName: "stop.fill") }
            case _ where starter.mustPrepare:
                let why = starter.obstacle.isEmpty ? starter.shaders?.why ?? "" : starter.obstacle
                Button { starter.prepareShaders(all: true) } label: {
                    Label { Text("Make native") } icon: { if starter.work == .shaders { Ring(size: Look.Head.ring, paint: .field) } else { Image(systemName: "wand.and.stars") } }
                }
                .keyboardShortcut(.defaultAction).disabled(!starter.obstacle.isEmpty || starter.noRoom).help(why).accessibilityHint(why)
            default:
                Button("Start game", systemImage: "play.fill", action: starter.play).keyboardShortcut(.defaultAction)
                    .disabled(!starter.obstacle.isEmpty).help(starter.obstacle).accessibilityHint(starter.obstacle)
            }
        }
        .buttonStyle(.push(.start)).fixedSize()
    }

    private func ending(_ title: String, _ state: Text, @ViewBuilder icon: () -> some View) -> some View {
        Button(action: starter.stop) {
            Label {
                VStack(alignment: .leading, spacing: 0) {
                    Text(title).frame(height: Look.Head.startLine)
                    state.lettering(.startSmall).frame(height: Look.Head.startSmall)
                }
            } icon: { icon() }
        }
        .disabled(starter.stopping)
    }
}

// MARK: The page

/// Every visit begins at the top of a page, and nothing half done waits on the others.
private struct OpenPage: View {
    @Environment(Starter.self) private var starter
    @Environment(\.isLow) private var low
    @Held private var scrolled = false
    let page: PageName
    let status: Status
    let width, left: CGFloat

    var body: some View {
        ScrollView {
            VStack(spacing: low ? Look.gapLow : Look.gap) {
                StatusStrip(page: page, status: status)
                switch page {
                case .game: GamePage()
                case .controls: ControlsPage()
                case .picture: PicturePage()
                case .shaders: ShadersPage()
                case .performance: PerformancePage()
                case .mac: MacPage()
                }
            }
            .environment(\.isTold, starter.topic(on: page) != nil)
            .frame(width: width).padding(.top, low ? Look.Head.pageLow : Look.gap).padding(.bottom, low ? Look.endLow : Look.end)
            .padding(.leading, left).frame(maxWidth: .infinity, alignment: .leading)        // not in the middle: a scroll bar would push it to the left
        }
        .scrollBounceBehavior(.basedOnSize)
        .onScrollGeometryChange(for: Bool.self) { $0.contentOffset.y > 0 } action: { scrolled = $1 }
        .overlay(alignment: .top) {
            if scrolled {               // the cards go under the tabs. At the top of a page nothing covers the sticker that looks out there
                Rectangle().fill(.ground).mask { LinearGradient(colors: [.black, .clear], startPoint: .top, endPoint: .bottom) }
                    .frame(height: Look.Head.fade).allowsHitTesting(false)
            }
        }
    }
}

/// What the strip is about. Only one of these is shown, the first that applies, so this order is their rank.
enum Topic: CaseIterable { case blocked, working, locked, anyway, last }

extension Starter {
    /// Setup, an update or the shaders are at work. The game is not: the big button shows that.
    private var works: Bool { [.shaders, .updating, .setup, .saving].contains(work) }

    /// Work that no card on this page shows. The shaders and an update have a card of their own.
    func works(awayFrom page: PageName) -> Bool { works && page != (work == .shaders ? .shaders : work == .updating ? .mac : nil) }

    /// Right after an update its last sentence matters most: it says that this window is not the new one yet, and names "Make native" too.
    var justUpdated: Bool { update?.art == "done" && messages.last?.id == update?.id }

    func topic(on page: PageName) -> Topic? {
        guard let status else { return nil }
        return Topic.allCases.first { topic in
            switch topic {
            case .blocked: !status.blocked.isEmpty
            case .working: works(awayFrom: page)
            // the first of the steps says it already, with the same button
            case .locked: !busy && (!obstacle.isEmpty || mustPrepare && !justUpdated) && !(page == .game && !status.game.ok && status.start.reason == status.game.reason)
            case .anyway: !busy && !playsAnyway.isEmpty
            case .last: !works && !messages.isEmpty
            }
        }
    }

    /// What there is to do on a page, for VoiceOver. A dot on its tab shows that there is something. What is at work already is not to be done.
    func news(on page: PageName) -> String {
        guard let status else { return "" }
        return switch page {
        case .shaders where work != .shaders && shaders?.due == true: shaders?.faster == true && shaders?.lacking == false ? "Make native can make some shaders faster" : "Make native is needed"
        case .performance where !status.logs.unsaved.isEmpty: "The log of the last session is not saved"
        case .mac where work != .updating && (update?.state == "new" || status.updates?.unused != nil): "There is a new version"
        case .mac where work != .setup && needsSetup: "Setup is needed"
        default: ""
        }
    }
}

/// One message above the cards, on every page the same.
private struct StatusStrip: View {
    @Environment(Starter.self) private var starter
    let page: PageName
    let status: Status

    var body: some View {
        switch starter.topic(on: page) {
        case .blocked:
            Banner(.trouble, status.blocked.replacing("\n\n", with: "\n"))
            if starter.works(awayFrom: page) { WorkStrip() }        // whoever starts Setup all the same can stop it
        case .working: WorkStrip()
        case .locked where starter.obstacle.isEmpty:
            Banner(starter.noRoom ? .full : .attention, starter.shaders?.why ?? "") {
                if starter.shaders?.fix == "setup" { Button("Run Setup", action: starter.runSetup) } else { ShowAll() }
            }
        case .locked:
            Banner(.attention, starter.obstacle) {
                if starter.needsSetup { Button("Run Setup", action: starter.runSetup) } else if !status.game.ok { Button("Choose game…", action: starter.chooseGame) }
            }
        case .anyway: Banner(.attention, starter.playsAnyway) { ShowAll() }
        case .last: Banner(kind, starter.messages.last?.text ?? "") { ShowAll() }
        case nil: EmptyView()
        }
    }

    private var kind: Sign.Kind {
        if starter.work == .starting { return .working }
        return switch starter.messages.last?.art {
        case "done": .done
        case "error": .trouble
        case "you": .attention
        default: .note
        }
    }
}

/// How far the work is that shows no card of its own on this page.
private struct WorkStrip: View {
    @Environment(Starter.self) private var starter

    var body: some View {
        HStack(spacing: Look.Banner.gap) {
            Sign(.working)
            VStack(alignment: .leading, spacing: Look.Banner.line) {
                if let share = starter.share { ProgressView(value: share) }
                Text(starter.progress?.text ?? starter.messages.last?.text ?? "Starting…").monospacedDigit().lines(.plain)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if starter.work != .shaders { ShowAll() }
            if starter.work != .saving { Button(starter.work == .shaders ? "Pause" : "Stop", action: starter.stop).fixedSize().disabled(starter.stopping) }
        }
        .modifier(Strip())
    }
}

/// For whoever wants more than the last sentence.
private struct ShowAll: View {
    @Environment(Starter.self) private var starter
    @Held private var showing = false

    var body: some View {
        if starter.messages.count > 1 {
            Button("Show all") { showing = true }.buttonStyle(.textLink)
                .popover(isPresented: $showing, arrowEdge: .bottom) { Messages(list: starter.messages) }
        }
    }
}

/// Everything the core has said since the last click, the newest at the end.
struct Messages: View {
    let list: [Message]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: Look.Popover.gap) {
                ForEach(list) { message in
                    if message.id != list.first?.id { Line() }
                    Text(message.text ?? "").lines(.plain).textSelection(.enabled)
                }
            }
            .padding(Look.Popover.inside).frame(width: Look.Popover.width, alignment: .leading)
        }
        .defaultScrollAnchor(.bottom).frame(maxHeight: Look.Popover.height).look(on: .popover)
    }
}
