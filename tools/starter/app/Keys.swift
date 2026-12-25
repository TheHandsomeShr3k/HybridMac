// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The most important keys, in a popover beside the choice of the controller. It opens by itself when somebody chooses the keyboard there
// for the first time (Starter.set), later with the question mark on the corner. What it says comes from the core (kern/tasten.py).
import SwiftUI

extension View {
    /// For the field of the option "Controller". As long as the keyboard is not chosen there is nothing to see of it.
    func keysHelp(_ option: Status.Option) -> some View { modifier(KeysHelp(option: option)) }
}

private struct KeysHelp: ViewModifier {
    @Environment(Starter.self) private var starter
    let option: Status.Option

    func body(content: Content) -> some View {
        let chosen = option.applies && starter.value(option).name == Starter.keyboard, keys = chosen ? starter.status?.keys : nil
        let room = keys == nil ? 0 : Look.Keys.room
        content
            .popover(isPresented: Binding { keys != nil && starter.showingKeys } set: { starter.showingKeys = $0 }, arrowEdge: .leading) {
                if let keys { KeysPanel(title: option.values.first { $0.id == Starter.keyboard }?.name ?? "", keys: keys).environment(\.isEnabled, true) }
            }
            .overlay(alignment: .topTrailing) {
                if keys != nil {
                    Button { starter.showingKeys = true } label: { Text("?") }
                        .buttonStyle(Single(style: QuestionMark())).environment(\.isEnabled, true)     // while the game runs too, when everything around it is off
                        .help("Show the keys").accessibilityLabel("Show the keys")
                        .offset(x: Look.Keys.click / 2 + 1, y: -Look.Keys.click / 2)
                }
            }
            .frame(minHeight: Look.Card.row).padding(.top, room)
            .alignmentGuide(VerticalAlignment.center) { ($0.height + room) / 2 }            // the name of the option stays beside the field
    }
}

/// A round sign on the corner of a field. What can be clicked is a little bigger.
struct QuestionMark: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View { Face(down: configuration.isPressed, label: configuration.label) }

    private struct Face<Label: View>: View {
        @Environment(\.accessibilityReduceMotion) private var still
        @Held private var over = false
        let down: Bool
        let label: Label

        var body: some View {
            let m = Look.Keys.self, strong = over || down
            label.lettering(.marker).foregroundStyle(strong ? .card : .text)
                .frame(width: m.mark, height: m.mark)
                .background(strong ? .text : .chosen, in: .circle)
                .background { Circle().fill(.card).padding(-Look.chosenLine) }              // parts it from the field
                .modifier(FocusRing(radius: m.mark / 2))
                .scaleEffect(down && !still ? m.pressed : 1)
                .frame(width: m.click, height: m.click).contentShape(.circle)
                .onHover { over = $0 }
                .animation(Look.quick, value: strong)
        }
    }
}

/// What stands in the popover. It never scrolls: a popover is a window of its own and may stick out of ours.
struct KeysPanel: View {
    @Environment(Starter.self) private var starter
    @Environment(\.openWindow) private var openWindow
    @FocusState private var ready: Bool
    let title: String
    let keys: Status.Keys

    var body: some View {
        let m = Look.Keys.self
        VStack(alignment: .leading, spacing: 0) {
            Text(title).lettering(.heading).frame(height: Look.Card.title).accessibilityAddTraits(.isHeader)
            VStack(alignment: .leading, spacing: m.below) {
                ForEach(keys.hints, id: \.self) { Text(Self.marked($0)).fixedSize(horizontal: false, vertical: true) }
            }
            .lettering(.small).padding(.top, m.below)
            Line().padding(.vertical, m.line)
            HStack(alignment: .top, spacing: m.between) {
                Column(groups: keys.groups.prefix(1), width: m.left, keys: m.leftKeys)
                Column(groups: keys.groups.dropFirst(), width: m.right, keys: m.rightKeys)
            }
            HStack(spacing: m.between) {
                Caption(keys.note).frame(width: m.note, alignment: .leading)
                Spacer(minLength: 0)
                Button("Open the guide") {
                    starter.showingKeys = false
                    GuidePlace.shared.part = title
                    openWindow(id: "guide")
                }
                .buttonStyle(.textLink)
                Button("Got it") { starter.showingKeys = false }.buttonStyle(.push(.main)).keyboardShortcut(.defaultAction).focused($ready)
            }
            .padding(.top, m.foot)
        }
        .padding(m.inside).frame(width: m.width)
        .look(on: .popover).presentationBackground(.popover)
        .defaultFocus($ready, true)
        .background { Button("") { starter.showingKeys = false }.keyboardShortcut(.cancelAction).hidden() }           // Esc
    }

    /// "**F8**" stands out more than Markdown makes it, and does not stand alone at the end of a line.
    private static func marked(_ hint: String) -> AttributedString {
        var text = (try? AttributedString(markdown: hint.replacing("** ", with: "**\u{a0}"))) ?? AttributedString(hint)
        for run in text.runs where run.inlinePresentationIntent != nil {
            text[run.range].inlinePresentationIntent = nil
            text[run.range].font = Lettering.marker.font
        }
        return text
    }

    private struct Column: View {
        let groups: ArraySlice<Status.Keys.Group>
        let width, keys: CGFloat

        var body: some View {
            let m = Look.Keys.self
            VStack(alignment: .leading, spacing: m.groups) {
                ForEach(groups) { group in
                    VStack(alignment: .leading, spacing: m.rows) {
                        Text(group.title).lettering(.marker).frame(height: m.title).padding(.bottom, m.below - m.rows).accessibilityAddTraits(.isHeader)
                        ForEach(group.rows) { row in
                            HStack(spacing: m.text) {
                                HStack(spacing: m.next) {
                                    ForEach(row.keys, id: \.self) { Key(name: $0) }
                                    if row.hold { Text("hold").foregroundStyle(.textSoft).padding(.leading, m.next) }
                                }
                                .frame(width: keys, alignment: .leading)
                                Text(row.text).fixedSize(horizontal: false, vertical: true)
                            }
                            .lettering(.key).frame(minHeight: m.height)
                            .accessibilityElement().accessibilityLabel(row.spoken).accessibilityAddTraits(.isStaticText)
                        }
                    }
                }
            }
            .frame(width: width, alignment: .leading)
        }
    }
}

/// A key as it looks on a keyboard. It is no button, so it does not react to anything.
private struct Key: View {
    let name: String

    var body: some View {
        let m = Look.Keys.self
        Group {
            if name == "↑" { Image(systemName: "arrow.up").lettering(.symbol(m.arrow)) } else { Text(name).lettering(.symbol(m.letters)).fixedSize() }
        }
        .padding(.horizontal, name.count == 1 ? 0 : m.side).frame(minWidth: m.letter)
        .padding(.bottom, m.depth).frame(height: m.height)
        .background {
            Look.corner(m.radius).fill(.field)
            Look.corner(m.radius - Look.line).fill(.card).padding(Look.line).padding(.bottom, m.depth)
        }
    }
}
