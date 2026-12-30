// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// What everybody should have read once comes as a sheet of its own: a new setting for this chip, or an update. Which ones there are, what they
// say and what a button does is decided by the core. Decided here is only when there is a good moment for one.
import SwiftUI

extension Status {
    /// `wait`: so many seconds long no button works, so that it is read.
    struct Popup: Decodable, Sendable, Identifiable {
        /// Is it meant for this Mac? `level`: yes or no
        struct Advice: Decodable, Sendable { let level, text: String }
        /// `go`: where the window goes afterwards, "shaders", "native" (it makes them at once), "update", "amd", "share" and "report" (a form and a message in the browser) or nowhere
        struct Button: Decodable, Sendable, Identifiable { let id, title: String; let main: Bool; let go: String }
        let id, title, text: String
        let points: [String]
        let advice: Advice?
        let wait: Int
        let buttons: [Button]
        var log: String?        // the name of the session log it is about, if it is about one
        var shapes: Shapes?     // of the one with the screens (Shapes.swift)
        var frames: Frames?     // of the one with the dial (Dial.swift)
        var ride: Ride?         // of the ticket after a long session or a crash (Ticket.swift)
        var memory: Memory?     // of the one right before the game (Memory.swift). It never comes by itself
    }

    /// Right after an update the files are newer than the window that is still open. If it cannot read these, it goes on without them.
    struct Popups: Decodable, Sendable {
        let list: [Popup]
        init(from decoder: any Decoder) { list = (try? [Popup](from: decoder)) ?? [] }
    }
}

extension Starter {
    /// Nothing runs and nothing is open. Not before the core has answered: the game may have been started in Terminal meanwhile.
    var free: Bool {
        core != nil && popup == nil && reading == 0 && !replying && !busy && !checking && status?.running == false && installer.page == .none && openLog == nil && importing == nil
            && goingBack == nil && notice == nil && switchTo == nil && question == nil && !showingKeys && changingKeys == nil
    }

    /// The one to show next, the first of the core. None while something runs or anything else is open. One that was answered stays away for an hour, whatever the
    /// core says: if it could not write the answer down, nobody is asked again and again. Before all others comes the one about new shaders. It comes with what the core
    /// says about those, once, and not before the window of an update was opened anew. Only why that happened comes earlier still, and how the picture should fill the
    /// screen: that is said in a moment, and the shaders take long.
    /// The question about a session comes right after the game, instead of its log. Otherwise never right after another window: then only when somebody opens this window or
    /// comes back to it, with nothing else open in the minute before or since then, and not before it is known that there is no update.
    var due: Status.Popup? {
        guard free, newer == nil else { return nil }
        let calm = quiet == nil && back.timeIntervalSince(closed) > 60
        let next = status?.popups?.list.first { !$0.buttons.isEmpty && ($0.log == nil || $0.log == played || calm) && (answered[$0.id].map { Date.now.timeIntervalSince($0) > 3600 } ?? true) }
        if !["updated", "aspect"].contains(next?.id), mustPrepare, !justUpdated, let first = shaders?.popups?.list.first(where: { !$0.buttons.isEmpty && answered[$0.id] == nil }) { return first }
        return next
    }

    /// Opens it, if really nothing lies over the window: no sheet or question of a single card, no menu and no file dialog. Then is also the moment for a new window.
    func showPopup() {
        let app = NSApplication.shared, mode = RunLoop.main.currentMode
        guard mode != .eventTracking, mode != .modalPanel, app.modalWindow == nil, app.windows.allSatisfy({ $0.attachedSheet == nil }) else { return }
        if renews { renew() } else if let due { popup = due }
    }

    /// The window goes at once where the answer can be seen. The core writes it down and does what the button says.
    func answer(_ popup: Status.Popup, with button: Status.Popup.Button) {
        guard self.popup?.id == popup.id else { return }        // Return twice in a row: the second one is not meant for anything
        (self.popup, replying, answered[popup.id]) = (nil, true, .now)
        if let there = ["shaders": PageName.shaders, "native": .shaders, "update": .mac, "amd": .picture][button.go] { page = there }
        Task {
            await load(["--popup", popup.id, "--button", button.id])
            if button.go == "native" { prepareShaders(all: true) }
            if button.go == "update" { install() }
            if button.go == "amd" { getAMD() }
            if button.go == "share" { await openForm(for: popup.log) }
            if button.go == "report" { await openMessage(about: popup.log) }
            replying = false
        }
    }

    /// MetalWatch's form with the numbers of this session in it. Only once "Share my results" was clicked, and only the player can send it.
    private func openForm(for name: String?) async {
        guard let log = status?.logs.list.first(where: { $0.name == name }), let report = await report("world", "", on: log) else { return }
        installer.outside.browse(report.link)
    }

    /// The message to HybridMac about a crash. Only once "Share my log" was clicked, and only the player can send it.
    private func openMessage(about name: String?) async {
        guard let log = status?.logs.list.first(where: { $0.name == name }) else { return }
        await send(log.note, on: log)
    }

    /// May HybridMac look for updates by itself?
    func look(byItself on: Bool) async {
        guard let core else { return }
        await stopLooking()
        do {
            for await message in try core.run(.update, ["--json", "auto", on ? "on" : "off"]).1 where message.art == "error" { throw Trouble(text: message.text ?? "") }
        } catch { show("The setting was not changed", error) }
        await load()
    }
}

/// Belongs around the window: it shows what is due, as soon as the window is there and in front.
struct OpenPopup: ViewModifier {
    @Environment(Starter.self) private var starter
    @Held private var front = false         // the window itself, and not a sheet on it, a dialog or the guide
    @Held private var popover = false       // somebody is reading in one
    @Held private var room = CGFloat.infinity

    func body(content: Content) -> some View {
        let next = !front || popover ? nil : starter.renews ? "new window" : starter.due?.id
        content
            .background(InFront { (front, popover) = ($0, popover && $0) })
            .onReceive(NotificationCenter.default.publisher(for: NSPopover.willShowNotification)) { _ in popover = true }
            .onReceive(NotificationCenter.default.publisher(for: NSPopover.didCloseNotification)) { _ in popover = false }
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { room = $0 }
            .task(id: next) {
                while next != nil, !Task.isCancelled {
                    try? await Task.sleep(for: .milliseconds(300))      // first the window is there, or what was open before is gone
                    if !Task.isCancelled, NSEvent.pressedMouseButtons == 0 { starter.showPopup() }      // not into a click. Then `next` is nil, and this ends
                }
            }
            .sheet(item: Binding { starter.popup } set: { _ in }) { popup in
                PopupSheet.of(popup, room: room, played: starter.played).id(popup.id)
            }
    }
}

/// Tells whether the window it lies in is the one in front.
private struct InFront: NSViewRepresentable {
    let tell: (Bool) -> Void

    final class Place: NSView {
        var tell: (Bool) -> Void = { _ in }

        override func viewDidMoveToWindow() {
            guard let window else { return }
            for change in [NSWindow.didBecomeKeyNotification, NSWindow.didResignKeyNotification] {
                NotificationCenter.default.addObserver(self, selector: #selector(look), name: change, object: window)
            }
            look()
        }

        @objc private func look() { Task { tell(window?.isKeyWindow == true) } }        // afterwards: this may be in the middle of a layout
    }

    func makeNSView(context: Context) -> Place { Place() }
    func updateNSView(_ view: Place, context: Context) { view.tell = tell }
}

/// It is never higher than `room`, the window it lies on: a long list rolls, and its buttons are always in sight.
struct PopupSheet: View {
    @Environment(Starter.self) private var starter
    @Held private var left: Int             // seconds until the buttons work
    @Held private var awake = false         // after half a second: a Return or a click that comes sooner was meant for "Start game" under it
    let popup: Status.Popup
    let room: CGFloat

    /// The one that is drawn, or this one with words. `played`: the log of the session that has just ended
    @ViewBuilder static func of(_ popup: Status.Popup, room: CGFloat = .infinity, played: String? = nil) -> some View {
        if let shapes = popup.shapes {
            ShapeSheet(popup: popup, shapes: shapes)
        } else if let frames = popup.frames {
            FramesSheet(popup: popup, frames: frames)
        } else if let memory = popup.memory {
            MemorySheet(popup: popup, memory: memory)
        } else if let ride = popup.ride {
            TicketSheet(popup: popup, ride: ride, now: popup.log == played)
        } else {
            PopupSheet(popup: popup, room: room)
        }
    }

    init(popup: Status.Popup, room: CGFloat = .infinity) {
        (self.popup, self.room) = (popup, room)
        _left = State(initialValue: popup.wait)
    }

    var body: some View {
        Sheet(title: popup.title, width: Look.Sheet.width * 8 / 7) {        // a little wider than the others: the title names the chip
            AtMost(height: room - Seaside.Stage.sheet.height.pt - Look.Sheet.top - 2 * Look.Sheet.side) {
                VStack(alignment: .leading, spacing: Look.Sheet.gap) {
                    if !popup.text.isEmpty { Text(verbatim: popup.text.together).lines(.plain) }
                    if let advice = popup.advice { AdviceStrip(advice: advice) }
                    if !popup.points.isEmpty { Points(points: popup.points) }
                    HStack(spacing: Look.Sheet.between) {
                        Spacer(minLength: 0)
                        ForEach(popup.buttons.filter { !$0.main } + popup.buttons.filter(\.main)) { button($0) }
                    }
                    .allowsHitTesting(awake)
                }
            }
        }
        .background(NotInTheWay()).interactiveDismissDisabled()
        .task {
            try? await Task.sleep(for: .milliseconds(500))
            awake = true
        }
        .task {
            while left > 0 {
                try? await Task.sleep(for: .seconds(1))
                if Task.isCancelled { return }
                left -= 1
            }
            guard popup.wait > 0 else { return }
            var words = AttributedString("You can choose now.")
            words.accessibilitySpeechAnnouncementPriority = .low        // VoiceOver reads the rest out first
            AccessibilityNotification.Announcement(words).post()
        }
    }

    private func button(_ button: Status.Popup.Button) -> some View {
        func counted(_ seconds: Int) -> Text { Text(verbatim: seconds > 0 ? "\(button.title) (\(seconds))" : button.title) }
        return Button { starter.answer(popup, with: button) } label: {
            counted(popup.wait).hidden().overlay { counted(left).fixedSize() }          // always as wide as with the number, or it would move just before a click
        }
        .monospacedDigit()
        // What opens a form with the numbers of a session or changes the settings needs a click: nobody does that by accident, with a Return that was meant for something else
        .buttonStyle(.push(button.main ? .main : .normal)).keyboardShortcut(!awake || button.go == "share" || button.id == "use" ? nil : button.main ? .defaultAction : .cancelAction).disabled(left > 0)
        .accessibilityLabel(button.title).accessibilityHint(left > 0 ? "Please read this first. The buttons work after \(popup.wait) seconds." : "")
    }
}

/// As long as a sheet is open macOS lets nobody quit the app or shut down the Mac. This one does: it was not answered then, and comes again.
struct NotInTheWay: NSViewRepresentable {
    final class Place: NSView {
        override func viewDidMoveToWindow() { window?.preventsApplicationTerminationWhenModal = false }
    }
    func makeNSView(context: Context) -> Place { Place() }
    func updateNSView(_ view: Place, context: Context) {}
}

/// Is it for this Mac? A yes stands out, a no is quiet.
private struct AdviceStrip: View {
    let advice: Status.Popup.Advice

    var body: some View {
        let yes = advice.level == "yes"
        HStack(spacing: Look.Banner.gap) {
            Sign(yes ? .fine : .note).accessibilityHidden(true)
            Text(verbatim: advice.text).lines(yes ? .strong : .plain).foregroundStyle(yes ? .text : .textSoft)
        }
        .padding(Look.Banner.inside).frame(maxWidth: .infinity, minHeight: Look.Banner.height, alignment: .leading)
        .modifier(Cardboard(radius: Look.Banner.radius, edge: 0, paint: yes ? .chosen : .card))
    }
}

/// The points on a piece of card. Many of them stand closer together and in smaller type, and only if that is not enough they roll.
private struct Points: View {
    let points: [String]

    var body: some View {
        let shape = Look.corner(Look.Banner.radius)
        ViewThatFits(in: .vertical) {
            list(.plain, between: Look.Sheet.between)
            list(.small, between: Look.Bullet.between)
            ScrollView { list(.small, between: Look.Bullet.between) }.scrollIndicatorsFlash(onAppear: true)
        }
        .clipShape(shape)
        .modifier(Cardboard(radius: Look.Banner.radius, edge: 0))
    }

    private func list(_ kind: Lettering, between: CGFloat) -> some View {
        VStack(alignment: .leading, spacing: between) {
            ForEach(Array(points.enumerated()), id: \.offset) { point in
                HStack(alignment: .top, spacing: Look.Card.gap) {
                    Circle().fill(.ring).frame(width: Look.Bullet.size, height: Look.Bullet.size).padding(.top, Look.Bullet.down).accessibilityHidden(true)
                    Text(verbatim: point.element).lines(kind)
                }
            }
        }
        .padding(Look.Sheet.steps).frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// As high as what is in it, but not higher than `height`: then what can give way gets smaller.
struct AtMost: Layout {
    let height: CGFloat

    /// nil is as high as it likes. Its own height would not do for that: rounded to whole points it can be a little too low.
    private func room(_ width: CGFloat?, for view: LayoutSubview) -> ProposedViewSize {
        let free = ProposedViewSize(width: width, height: nil)
        return view.sizeThatFits(free).height > height ? ProposedViewSize(width: width, height: height) : free
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Void) -> CGSize { subviews[0].sizeThatFits(room(proposal.width, for: subviews[0])) }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Void) {
        subviews[0].place(at: bounds.origin, proposal: room(bounds.width, for: subviews[0]))
    }
}

/// In the card "HybridMac". A click is seen at once, and the core follows.
struct LooksByItself: View {
    @Environment(Starter.self) private var starter
    @Held private var clicked: Bool?
    let on: Bool

    var body: some View {
        Toggle("Look for updates when HybridMac opens", isOn: Binding { clicked ?? on } set: { new in
            guard clicked == nil else { return }
            clicked = new
            Task {
                await starter.look(byItself: new)
                clicked = nil
            }
        })
        .help("It asks GitHub, at most every three hours. Nothing is ever installed by itself.")
        .frame(minHeight: Look.Card.row).disabled(starter.busy)
    }
}
