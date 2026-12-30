// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The window after a long session: a ticket with its time, how fast it ran and on which Mac, beside one of many pictures (TicketScenes.swift). One button opens the
// form of MetalWatch with these numbers in it. After a crash there is one too, with pictures of its own (CrashScenes.swift): its button opens a message to HybridMac
// and copies the log for it. When there is one, what stands on it and which picture it gets is up to the core (kern/popups.py).
import SwiftUI

extension Status.Popup {
    /// `now`: the title right after the game. `line`: how it ended, below the time. `what`: what happened, after a crash. `fps` is empty if nobody knows. `mac`: its memory and its macOS
    struct Ride: Decodable, Sendable { let now, picture, time, line, fps, chip, mac: String; var what: String? }
}

struct TicketSheet: View {
    @Environment(Starter.self) private var starter
    @Held private var awake = false         // as in PopupSheet: what comes sooner was meant for the window under it
    let popup: Status.Popup
    let ride: Status.Popup.Ride
    let now: Bool

    var body: some View {
        Sheet(title: now ? ride.now : popup.title, width: 700.pt) {
            Ticket(ride: ride)
            VStack(alignment: .leading, spacing: 10.pt) {
                Text(popup.text).lettering(.lead)
                if let first = popup.points.first { Text(first.together).lines(.plain) }
                VStack(alignment: .leading, spacing: 7.pt) {
                    ForEach(Array(zip(["cursorarrow.click.2", "lock.fill"], popup.points.dropFirst())), id: \.0) { sign, text in
                        HStack(alignment: .top, spacing: 9.pt) {
                            Image(systemName: sign).lettering(.symbol(12, .bold)).foregroundStyle(.on).frame(width: 18.pt, height: 18.pt).accessibilityHidden(true)
                            Text(text.together).lines(.small).foregroundStyle(.textSoft)
                        }
                    }
                }
                if let trouble = starter.trouble { Text(trouble.text.replacing("\n\n", with: " ").together).lines(.small).foregroundStyle(.text) }       // for example that something was turned off again
            }
            HStack(spacing: Look.Sheet.between) {
                if let never = button("never") {
                    Button(never.title) { starter.answer(popup, with: never) }.buttonStyle(.plain).lettering(.small).foregroundStyle(.textSoft).underline()
                }
                Spacer(minLength: 0)
                if let no = button("no") { Button(no.title) { starter.answer(popup, with: no) }.keyboardShortcut(awake ? .cancelAction : nil) }
                // Not with Return: that opens a page with the numbers of a session, and nobody does it by accident
                if let share = button("share") { Button(share.title) { starter.answer(popup, with: share) }.buttonStyle(.push(.main)) }
            }
            .allowsHitTesting(awake)
        }
        .background(NotInTheWay()).interactiveDismissDisabled()
        .task {
            try? await Task.sleep(for: .milliseconds(500))
            awake = true
        }
    }

    private func button(_ id: String) -> Status.Popup.Button? { popup.buttons.first { $0.id == id } }
}

struct Ticket: View {
    static let cut = TicketPicture.size.width, high = TicketPicture.size.height
    let ride: Status.Popup.Ride

    var body: some View {
        HStack(spacing: 0) {
            TicketPicture(name: ride.picture).frame(width: Self.cut.pt, height: Self.high.pt).overlay(alignment: .topLeading) {
                VStack(alignment: .leading, spacing: 0) {
                    Text(ride.time).lettering(Lettering(46, .black, tracking: -0.03)).monospacedDigit()
                    Text(ride.line).lettering(.strong)
                }
                .foregroundStyle(.text).padding(.leading, 20.pt).padding(.top, 6.pt).environment(\.colorScheme, TicketPicture.scheme(ride.picture))
            }
            VStack(spacing: 0) {
                if let what = ride.what {
                    Text(what).lettering(Lettering(25, .black, tracking: -0.02)).multilineTextAlignment(.center).lineLimit(2).fixedSize(horizontal: false, vertical: true)
                    if !ride.fps.isEmpty { Text("\(ride.fps) real FPS until then").lettering(.small).padding(.top, 3.pt) }
                } else {
                    Text(ride.fps).lettering(Lettering(48, .black, tracking: -0.03)).monospacedDigit()
                    Text("real FPS on average").lettering(.small)
                }
                Rectangle().fill(.ink.opacity(0.25)).frame(width: 96.pt, height: 2.pt).padding(.vertical, 12.pt)
                Text(ride.chip).lettering(Lettering(20, .black))
                Text(ride.mac).lettering(.small)
            }
            .lineLimit(1).minimumScaleFactor(0.7).padding(.horizontal, 10.pt)
            .foregroundStyle(.ink).frame(maxWidth: .infinity, maxHeight: .infinity).background(.turn)
        }
        .frame(height: Self.high.pt)
        .overlay(alignment: .leading) {
            Tear().stroke(.card, style: StrokeStyle(lineWidth: 3.pt, dash: [6.pt, 6.pt])).frame(width: 1, height: (Self.high - 38).pt).offset(x: Self.cut.pt)
        }
        .clipShape(Notched(cut: Self.cut.pt, notch: 11.pt, radius: 16.pt))
        .accessibilityElement(children: .combine)
    }

    /// Where it is torn off
    private struct Tear: Shape {
        func path(in r: CGRect) -> Path { Path { $0.addLines([CGPoint(x: r.midX, y: r.minY), CGPoint(x: r.midX, y: r.maxY)]) } }
    }

    private struct Notched: Shape {
        let cut, notch, radius: CGFloat
        func path(in r: CGRect) -> Path {
            [r.minY, r.maxY].reduce(Path(roundedRect: r, cornerRadius: radius)) { card, y in
                card.subtracting(Path(ellipseIn: CGRect(x: cut - notch, y: y - notch, width: 2 * notch, height: 2 * notch)))
            }
        }
    }
}
