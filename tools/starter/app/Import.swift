// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// "Import a save": which ones there are, what is in them, and what should happen with one. The core finds, checks and copies them.
import AppKit
import Observation
import SwiftUI

/// What the sheet knows. Without a window it works just the same (pruefen/Click.swift).
@MainActor @Observable
final class SaveImport: Identifiable {
    struct Slot: Decodable, Sendable, Hashable { let name, label: String }
    /// `free`: how many of its slots have a place you do not use yet. `settings`: the settings of its player are in it too.
    struct Save: Decodable, Sendable, Identifiable {
        let path, port, place, label: String
        let slots: [Slot]
        let free, damaged: Int
        let settings: Bool
        var id: String { path }
    }
    struct Answer: Decodable, Sendable { let kind: String; let found: [Save] }
    enum Use: String { case play, add, keep }

    private let core: Core?
    private(set) var saves: [Save]?         // nil until the first look is over
    private(set) var kind = ""              // where the next start would begin: new, original or session
    private(set) var working = false
    private(set) var taking = false             // the save is being copied: too late for Cancel
    private(set) var trouble = ""
    private(set) var chosen: Save?
    var use = Use.play

    init(core: Core?) { self.core = core }

    /// For pictures of the sheet (pruefen/Picture.swift).
    init(_ answer: Answer) {
        core = nil
        show(answer)
    }

    private func show(_ answer: Answer) {
        kind = answer.kind
        saves = answer.found + (saves ?? []).filter { old in !answer.found.contains { $0.id == old.id } }
        if let first = saves?.first { choose(first) }
    }

    /// Slots without settings are mostly single ones from the net: they belong beside your own, if their places are free.
    func choose(_ save: Save) {
        chosen = save
        use = !save.settings && save.free == save.slots.count ? .add : .play
    }

    /// More than one: that is the question the sheet asks.
    var uses: [Use] { [.play] + ((chosen?.free ?? 0) > 0 ? [.add] : []) + (kind == "session" ? [.keep] : []) }

    var answers: [Status.Value] {
        uses.map { Status.Value($0.rawValue, $0 == .play ? "Play from this save" : $0 == .add ? "Add its slots to my save" : "Only copy it, for later") }
    }

    /// What the chosen answer means, before anything happens.
    var meaning: String {
        guard let save = chosen else { return "" }
        switch use {
        case .play:
            return "The next start begins with this save" + (save.settings ? " and its settings." : kind == "new" ? "." : ". Your settings stay.")
                + (kind == "new" ? "" : " \(kind == "session" ? "Your own progress" : "The one you copied before") is not lost: it moves to “Go back…”.")
        case .add where save.free == save.slots.count: return "It comes in beside your own slots. None of yours is replaced."
        case .add: return "\(save.free) of its \(save.slots.count) slots come in beside your own. You already use the places of the others, and none of yours is replaced."
        case .keep: return "You go on with your last session. To switch to this save later, choose “To your original save” under “Go back…”."
        }
    }

    /// Looks at every port on this Mac, or into one file or folder. What is in there comes first.
    func look(in place: URL? = nil) async {
        if let answer = await ask(["list"] + (place.map { [$0.path] } ?? []), as: Answer.self) { show(answer) } else if saves == nil { saves = [] }
    }

    /// Copies the chosen one. Returns what the core says about it, nil if it did not work.
    func take() async -> String? {
        guard let save = chosen, !working else { return nil }
        taking = true
        defer { taking = false }
        return await ask(["take", save.path] + (use == .play ? ["--play"] : use == .add ? ["--add"] : []), as: Status.Saves.self)?.note
    }

    private func ask<Reply: Decodable & Sendable>(_ words: [String], as reply: Reply.Type) async -> Reply? {
        guard let core, !working else { return nil }
        (working, trouble) = (true, "")
        defer { working = false }
        do { return try await core.ask(["saves"] + words + ["--json"], as: reply) } catch {
            trouble = error.localizedDescription
            return nil
        }
    }
}

extension Starter {
    func importSave() { importing = SaveImport(core: core) }

    /// The sheet closes when the save is there. If it did not work, it stays open and says why.
    func finish(_ model: SaveImport) async {
        guard let note = await model.take() else { return }
        importing = nil
        await load()
        notice = Notice(title: "Your save is here", text: note)
    }
}

struct ImportSheet: View {
    @Environment(Starter.self) private var starter
    @Environment(\.dismiss) private var dismiss
    @Bindable var model: SaveImport

    var body: some View {
        Sheet(title: "Import a save") {
            Caption("From WinMac or another port on this Mac, from a ZIP file or from a folder. It is copied, and the place it comes from is never changed.")
            if let saves = model.saves {
                if saves.isEmpty {
                    VStack(spacing: Look.Sheet.between) {
                        Image(systemName: "tray.fill").lettering(.symbol(30, .semibold)).foregroundStyle(.textSoft).accessibilityHidden(true)
                        Text("No save found in the usual places. HybridMac does not look in Desktop, Documents or Downloads by itself. If your port is there, choose its folder.")
                            .fontWeight(.bold).multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
                    }
                    .frame(maxWidth: .infinity).padding(.top, 30.pt).padding(.bottom, 26.pt)
                } else {        // as high as what is in it, but the sheet has to fit on a small screen
                    let ring = 2 * Look.focusLine           // room for the ring around what the keyboard is on
                    ScrollViewReader { list in
                        ScrollView { rows(saves).padding(.horizontal, ring) }.contentMargins(.vertical, ring, for: .scrollContent)
                            .frame(maxHeight: Look.Sheet.list + 2 * ring).fixedSize(horizontal: false, vertical: true)
                            .scrollIndicatorsFlash(onAppear: true).padding(-ring)
                            .onChange(of: model.chosen?.id) { _, id in if let id { list.scrollTo(id) } }        // the arrow keys can leave what is in sight
                    }
                }
            } else {
                ProgressView("Looking for saves on this Mac…").frame(minHeight: 60.pt)
            }
            if !model.trouble.isEmpty { Banner(.attention, model.trouble) }
            if model.uses.count > 1, model.chosen != nil {
                VStack(alignment: .leading, spacing: 6.pt) {
                    Text("What should happen with it?").lettering(.label).accessibilityHidden(true)
                    Choices(title: "What should happen with it?", values: model.answers, selected: model.use.rawValue, layout: AnyLayout(VStackLayout(alignment: .leading, spacing: 6.pt))) {
                        model.use = SaveImport.Use(rawValue: $0)!
                    } style: { _ in TextLink(underlined: false) } face: { answer in
                        HStack(spacing: Look.Sheet.between) {
                            Mark(chosen: answer.id == model.use.rawValue)
                            Text(answer.name).fontWeight(.bold)
                        }
                    }
                    .padding(.vertical, 3.pt)
                }
            }
            if !model.meaning.isEmpty { Caption(model.meaning).padding(.top, -4.pt) }
            HStack(spacing: Look.Sheet.between) {
                Button("Choose a file or folder…", action: pick).disabled(model.working)
                if model.working, model.saves != nil { ProgressView() }
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction).disabled(model.taking)
                Button("Import") { Task { await starter.finish(model) } }.buttonStyle(.push(.main)).keyboardShortcut(.defaultAction).disabled(model.chosen == nil || model.working)
            }
        }
        .task { await model.look() }
    }

    private func rows(_ saves: [SaveImport.Save]) -> some View {
        Choices(title: "Saves", values: saves.map { Status.Value($0.id, $0.port) }, selected: model.chosen?.id ?? "", layout: AnyLayout(VStackLayout(spacing: Look.Tile.between))) { id in
            if let save = saves.first(where: { $0.id == id }) { model.choose(save) }
        } style: { Tile(chosen: $0.id == model.chosen?.id) } face: { value in
            ImportRow(save: saves.first { $0.id == value.id }!, chosen: value.id == model.chosen?.id)
        }
    }

    private func pick() {
        let panel = NSOpenPanel()
        (panel.canChooseFiles, panel.canChooseDirectories) = (true, true)
        panel.message = "Choose a ZIP file, the folder with a save, the folder of a port you have played with, or one of the three files of a slot. It is only read, and copied."
        panel.prompt = "Choose"
        if panel.runModal() == .OK, let url = panel.url { Task { await model.look(in: url) } }
    }
}

/// One save: where it comes from and when it was played last. The chosen one lists its slots, with the names the game shows.
struct ImportRow: View {
    let save: SaveImport.Save
    let chosen: Bool

    var body: some View {
        HStack(alignment: .top, spacing: Look.Save.gap) {
            Mark(chosen: chosen)
            VStack(alignment: .leading, spacing: 1.pt) {
                HStack(alignment: .firstTextBaseline, spacing: Look.Save.place) {
                    Text(save.port).lettering(.choice).foregroundStyle(.text)
                    Text(save.place).truncationMode(.middle).frame(maxWidth: .infinity, alignment: .leading)
                    Text(save.label).monospacedDigit().fixedSize()
                }
                .lineLimit(1).frame(height: Look.Tile.ring)
                if chosen {
                    VStack(spacing: 0) {
                        ForEach(Array(save.slots.enumerated()), id: \.offset) { _, slot in
                            HStack {
                                Text(verbatim: slot.name).lineLimit(1)
                                Spacer()
                                Text(slot.label).monospacedDigit().fixedSize()
                            }
                            .frame(height: Look.Save.slot)
                        }
                    }
                } else {
                    Text(verbatim: "\(save.slots.count == 1 ? "1 slot" : "\(save.slots.count) slots"): \(save.slots.map(\.name).joined(separator: ", "))").lineLimit(1)
                }
                if save.damaged > 0 {
                    HStack(alignment: .firstTextBaseline, spacing: 6.pt) {
                        Image(systemName: "exclamationmark.triangle.fill").lettering(.symbol(12, .bold)).accessibilityHidden(true)
                        Text(save.damaged == 1 ? "One part of it is damaged and will be left out." : "\(save.damaged) parts of it are damaged and will be left out.")
                    }
                    .foregroundStyle(.danger).padding(.top, 2.pt)
                }
            }
            .lettering(.small).foregroundStyle(chosen ? .text : .textSoft).multilineTextAlignment(.leading)
        }
        .padding(.vertical, 1.pt)
    }
}
