// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// Normal macOS controls for the options. Which values exist, which are grey and why comes from the core.
import AppKit
import SwiftUI

/// `@State`, but always as the property wrapper it used to be. Since the macOS 27 SDK that name is a macro, and only Xcode has the
/// program that expands it. This way Apple's Command Line Tools are enough to build the app.
typealias Held<Value> = State<Value>

/// The segmented control of macOS. SwiftUI's version cannot grey out single values, this one can.
struct Segments: NSViewRepresentable {
    let title: String
    let values: [Status.Value]
    let selected: String
    let choose: (String) -> Void

    @MainActor final class Coordinator: NSObject {
        var choose: (Int) -> Void = { _ in }
        @objc func changed(_ control: NSSegmentedControl) { choose(control.selectedSegment) }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> NSSegmentedControl {
        let control = NSSegmentedControl(labels: values.map(\.name), trackingMode: .selectOne, target: context.coordinator,
                                         action: #selector(Coordinator.changed))
        control.setAccessibilityLabel(title)
        return control
    }

    func updateNSView(_ control: NSSegmentedControl, context: Context) {
        context.coordinator.choose = { choose(values[$0].id) }
        for (i, value) in values.enumerated() {
            control.setEnabled(value.blocked.isEmpty && context.environment.isEnabled, forSegment: i)
            control.setToolTip(value.blocked.isEmpty ? value.text : value.blocked, forSegment: i)
        }
        control.selectedSegment = values.firstIndex { $0.id == selected } ?? -1
    }
}

/// One option: name, a small "untested" where that is true, the control, and why a value is grey on this Mac.
struct OptionRow: View {
    @Environment(Starter.self) private var starter
    let option: Status.Option

    /// Of a choice between sizes only what this Mac lacks: the rest follows from the other settings. A grey switch always says why.
    private var blocked: [Status.Value] { option.values.filter { !$0.blocked.isEmpty && (!$0.rule || option.isSwitch) } }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text(option.title).fixedSize()
                Badge(option: option).fixedSize()
                Spacer(minLength: 12)
                OptionControl(option: option).fixedSize()
            }
            ForEach(blocked) { value in
                Text(option.isSwitch ? value.blocked : "\(value.name): \(value.blocked)").font(.caption).foregroundStyle(.secondary)
            }
            if !option.buttons.isEmpty {
                HStack {
                    ForEach(option.buttons) { remedy in Button(remedy.title) { starter.addFSR4(asking: remedy.folder) }.controlSize(.small) }
                }
            }
        }
        .help(option.text)
        .disabled(!option.applies)
        .opacity(option.applies ? 1 : 0.5)
    }
}

/// "untested" in small grey letters where that is true, with the reason when the pointer rests on it.
struct Badge: View {
    let option: Status.Option

    var body: some View {
        if option.applies, !option.badge.isEmpty { Text(option.badge).font(.caption).foregroundStyle(.secondary).help(option.remark) }
    }
}

struct OptionControl: View {
    @Environment(Starter.self) private var starter
    let option: Status.Option

    var body: some View {
        let value = starter.value(option)
        if let range = option.range {
            Percent(option: option, range: range, value: value)
        } else if option.isSwitch {
            Toggle(option.title, isOn: Binding { value.name == "on" } set: { starter.set(option.id, to: .name($0 ? "on" : "off")) })
                .toggleStyle(.switch).labelsHidden().controlSize(.small)
                .disabled(option.values.contains { $0.id == "on" && !$0.blocked.isEmpty })
        } else if option.values.map(\.name.count).reduce(0, +) > 28 {
            Picker(option.title, selection: Binding { value.name } set: { starter.set(option.id, to: .name($0)) }) {
                ForEach(option.values) { Text($0.name).tag($0.id).selectionDisabled(!$0.blocked.isEmpty) }
            }
            .labelsHidden()
        } else {
            Segments(title: option.title, values: option.values, selected: value.name) { starter.set(option.id, to: .name($0)) }
        }
    }
}

/// A slider in percent. Options with a named value next to the numbers ("The game's choice") get a check box above it.
struct Percent: View {
    @Environment(Starter.self) private var starter
    let option: Status.Option
    let range: Status.Span
    let value: Setting

    private var share: Double { range.high > 2 ? 1 : 100 }
    private var number: Double { value.number ?? range.low }

    var body: some View {
        VStack(alignment: .trailing, spacing: 8) {
            if let named = option.values.first {
                Toggle(named.name, isOn: Binding { value.number == nil } set: { on in
                    starter.set(option.id, to: on ? .name(named.id) : .number(range.high / 2))
                })
                .toggleStyle(.checkbox)
            }
            if value.number != nil {
                HStack(spacing: 8) {
                    Slider(value: Binding { number } set: { starter.set(option.id, to: .number(($0 / range.step).rounded() * range.step)) },
                           in: range.low...range.high) { Text(option.title) }
                        .labelsHidden().frame(width: 150)
                    Text("\(Int((number * share).rounded())) %").monospacedDigit().frame(width: 46, alignment: .trailing)
                }
            }
        }
    }
}

extension Status.Option {
    var isSwitch: Bool { values.map(\.id) == ["on", "off"] }
}

/// A group of options with a heading.
struct Card<Content: View>: View {
    let title: String
    let symbol: String
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Label(title, systemImage: symbol).font(.headline)
            content
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.background.secondary, in: .rect(cornerRadius: 10))
        .overlay { RoundedRectangle(cornerRadius: 10).strokeBorder(.separator) }
    }
}

/// A quiet sentence. Sizes like "1280 × 720" stay on one line.
struct Caption: View {
    let text: String
    init(_ text: String) { self.text = text.replacing(" × ", with: "\u{A0}×\u{A0}") }
    var body: some View { Text(text).font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true) }
}
