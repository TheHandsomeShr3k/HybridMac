// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// What is left to do before the first game.
import SwiftUI

/// Three steps, one after the other. The card is gone as soon as everything is ready.
struct StepsCard: View {
    @Environment(Starter.self) private var starter
    @Environment(\.isLow) private var low
    let status: Status

    static func needed(_ status: Status, _ shaders: Shaders?) -> Bool { !status.game.ok || shaders.map { !$0.usable } == true }

    var body: some View {
        let native = starter.shaders?.usable == true
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: Look.Card.gap) {
                Text("Getting started").lettering(.heading).frame(maxWidth: .infinity, alignment: .leading).accessibilityAddTraits(.isHeader)
                if !status.notes.isEmpty { NotesLink(notes: status.notes) }
            }
            .frame(height: Look.Card.title).padding(.bottom, Look.Step.belowTitle)
            StepRow(number: 1, title: "Choose your copy of the game", done: status.game.ok, next: !status.game.ok,
                    text: "Pick the .exe in its folder. Nothing in there is changed.") {
                Button("Choose game…", action: starter.chooseGame)
            }
            StepRow(number: 2, title: "Make the shaders native", done: native, next: status.game.ok && !native,
                    text: "Your Mac translates the shaders of your copy for its own graphics chip. 27 minutes on an M5 Pro, once per Mac. "
                        + "You can pause and go on later. Without it the game does this work while you play, and stutters.") {
                Button("Make native") { starter.prepareShaders(all: true) }.disabled(starter.shaders?.ok != true)
            }
            StepRow(number: 3, title: "Start the game", done: false, next: status.game.ok && native,
                    text: "With the big button at the top.") { EmptyView() }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(.top, (low ? Look.Card.insideLow : Look.Card.inside).top)             // its title is on one line with those beside it
        .padding(.horizontal, Look.Step.inside.leading).padding(.bottom, Look.Step.inside.bottom)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).modifier(Cardboard())
    }
}

/// One step. Only the next one says what to do and has its button, between two lines.
struct StepRow<Action: View>: View {
    let number: Int
    let title: String
    let done, next: Bool
    let text: String
    @ViewBuilder let action: Action

    var body: some View {
        let m = Look.Step.self
        VStack(spacing: 0) {
            if next, number > 1 { Line() }
            ViewThatFits(in: .horizontal) {
                HStack(spacing: m.gap) {
                    words
                    if next { action.buttonStyle(.push(.main)) }
                }
                VStack(alignment: .trailing, spacing: Look.Card.gap) {
                    words
                    if next { action.buttonStyle(.push(.main)) }
                }
            }
            .frame(minHeight: m.height).padding(.vertical, next ? m.around : 0)
            if next, number < 3 { Line().padding(.bottom, m.after) }
        }
    }

    private var words: some View {
        HStack(alignment: next ? .top : .center, spacing: Look.Step.gap) {
            sign.frame(width: Look.Step.sign, height: Look.Step.sign)
            VStack(alignment: .leading, spacing: 0) {
                Text(title).lines(next ? .step : .stepQuiet).foregroundStyle(done || next ? .text : .textSoft)
                if next { Caption(text) }
            }
            .frame(minWidth: Look.Step.words, idealWidth: Look.Step.words, maxWidth: .infinity, alignment: .leading)
        }
        .accessibilityElement(children: .combine)
    }

    private var sign: some View {
        ZStack {
            if done {
                Image(systemName: "checkmark.circle.fill").lettering(Look.Step.tick).foregroundStyle(.good)
            } else {
                Text("\(number)").lettering(.marker).foregroundStyle(next ? .text : .textSoft)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background { if next { Circle().fill(.chosen) } else { Circle().strokeBorder(.ring, lineWidth: Look.chosenLine) } }
            }
        }
        .accessibilityElement().accessibilityLabel(done ? "Step \(number), done" : "Step \(number)")
    }
}
