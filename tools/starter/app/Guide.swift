// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The guide inside the app: the steps that are left before the first game, and GUIDE.md from this repo in a window of its own.
// The window shows the very file, so there is one text to keep right.
import SwiftUI

/// What is left to do before the first game. The card is gone as soon as everything is ready.
struct StepsCard: View {
    @Environment(Starter.self) private var starter
    let status: Status

    static func needed(_ status: Status, _ shaders: Shaders?) -> Bool {
        !status.setup.done || !status.game.ok || shaders.map { !$0.usable } == true
    }

    var body: some View {
        let native = starter.shaders?.usable == true
        Card(title: "Getting started", symbol: "list.number") {
            StepRow(number: 1, title: "Set up this Mac", done: status.setup.done, next: !status.setup.done,
                    text: "Builds WinMac from this folder, about 15 minutes on an M5 Pro. It opens in Terminal and asks once, before it downloads anything.") {
                Button("Setup…", action: starter.openSetup).disabled(!status.setup.possible)
            }
            StepRow(number: 2, title: "Choose your copy of the game", done: status.game.ok, next: status.setup.done && !status.game.ok,
                    text: "Pick the .exe in its folder. Nothing in there is changed.") {
                Button("Choose game…", action: starter.chooseGame)
            }
            StepRow(number: 3, title: "Make the shaders native", done: native, next: status.setup.done && status.game.ok && !native,
                    text: "Your Mac translates the shaders of your copy for its own graphics chip. 27 minutes on an M5 Pro, once per Mac. "
                        + "You can pause and go on later. Without it the game does this work while you play, and stutters.") {
                Button("Make native") { starter.prepareShaders(all: true) }.disabled(starter.shaders?.ok != true)
            }
            StepRow(number: 4, title: "Start the game", done: false, next: status.setup.done && status.game.ok && native,
                    text: "With the button at the bottom right.") { EmptyView() }
        }
    }
}

struct StepRow<Action: View>: View {
    let number: Int
    let title: String
    let done, next: Bool
    let text: String
    @ViewBuilder let action: Action

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: done ? "checkmark.circle.fill" : next ? "\(number).circle.fill" : "\(number).circle")
                .foregroundStyle(done ? AnyShapeStyle(.green) : next ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
                .accessibilityLabel(done ? "Step \(number), done" : "Step \(number)")
            VStack(alignment: .leading, spacing: 2) {
                Text(title).fontWeight(next ? .semibold : .regular).foregroundStyle(done || next ? .primary : .secondary)
                if next { Caption(text) }
            }
            Spacer(minLength: 12)
            if next { action }
        }
    }
}

/// The part of Markdown our own texts use: headings, paragraphs, lists, tables and commands.
struct GuidePage: Sendable {
    enum Kind: Sendable {
        case heading(AttributedString), text(AttributedString), points([AttributedString]), steps([AttributedString]), table([[AttributedString]]), command(String)
    }
    struct Block: Sendable, Identifiable { let id: Int; let kind: Kind }
    struct Part: Sendable, Identifiable { let id: Int; let title: String; var blocks: [Block] = [] }
    var title = "Guide"
    var parts: [Part] = []

    init(file: URL) throws { self.init(try String(contentsOf: file, encoding: .utf8), beside: file) }

    init(_ markdown: String, beside file: URL) {
        func inline(_ text: String) -> AttributedString {
            (try? AttributedString(markdown: text, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace),
                                   baseURL: file.deletingLastPathComponent())) ?? AttributedString(text)
        }
        var count = 0, part = Part(id: 0, title: ""), all: [Part] = []
        func add(_ kind: Kind) {
            count += 1
            part.blocks.append(Block(id: count, kind: kind))
        }
        let lines = markdown.components(separatedBy: .newlines)
        var at = 0
        /// This line and the ones that belong to it, as one text: an entry of a list goes on until the next entry or an empty line.
        func rest(of first: String) -> String {
            var words = [first]
            while at < lines.count, !lines[at].trimmingCharacters(in: .whitespaces).isEmpty, Self.entry(lines[at]) == nil, !Self.starts(lines[at]) {
                words.append(lines[at].trimmingCharacters(in: .whitespaces))
                at += 1
            }
            return words.joined(separator: " ")
        }
        while at < lines.count {
            let line = lines[at]
            at += 1
            if line.trimmingCharacters(in: .whitespaces).isEmpty || line.hasPrefix("<!--") { continue }
            if line.hasPrefix("```") {
                var command: [String] = []
                while at < lines.count, !lines[at].hasPrefix("```") { command.append(lines[at]); at += 1 }
                at += 1
                add(.command(command.joined(separator: "\n")))
            } else if line.hasPrefix("# ") {
                title = String(line.dropFirst(2))
            } else if line.hasPrefix("## ") {
                if !part.title.isEmpty || !part.blocks.isEmpty { all.append(part) }
                count += 1
                part = Part(id: count, title: String(inline(String(line.dropFirst(3))).characters))
            } else if line.hasPrefix("#") {
                add(.heading(inline(String(line.drop { $0 == "#" }).trimmingCharacters(in: .whitespaces))))
            } else if line.hasPrefix("|") {
                var rows = [line]
                while at < lines.count, lines[at].hasPrefix("|") { rows.append(lines[at]); at += 1 }
                add(.table(rows.map(Self.cells).filter { !$0.allSatisfy { cell in !cell.isEmpty && cell.allSatisfy { "-: ".contains($0) } } }.map { $0.map(inline) }))
            } else if let first = Self.entry(line) {
                var entries = [inline(rest(of: first.text))]
                while at < lines.count, let next = Self.entry(lines[at]), next.numbered == first.numbered {
                    at += 1
                    entries.append(inline(rest(of: next.text)))
                }
                add(first.numbered ? .steps(entries) : .points(entries))
            } else {
                add(.text(inline(rest(of: line.trimmingCharacters(in: .whitespaces)))))
            }
        }
        all.append(part)
        parts = all
    }

    private static func starts(_ line: String) -> Bool { line.hasPrefix("#") || line.hasPrefix("|") || line.hasPrefix("```") }

    private static func entry(_ line: String) -> (text: String, numbered: Bool)? {
        if line.hasPrefix("- ") || line.hasPrefix("* ") { return (String(line.dropFirst(2)), false) }
        let digits = line.prefix { $0.isASCII && $0.isNumber }
        return digits.isEmpty || !line.dropFirst(digits.count).hasPrefix(". ") ? nil : (String(line.dropFirst(digits.count + 2)), true)
    }

    /// The cells of one table row. "\|" is a bar inside a cell.
    private static func cells(_ row: String) -> [String] {
        var inner = row.trimmingCharacters(in: .whitespaces).replacing("\\|", with: "\u{0}").dropFirst()
        if inner.last == "|" { inner = inner.dropLast() }
        return inner.split(separator: "|", omittingEmptySubsequences: false).map { $0.replacing("\u{0}", with: "|").trimmingCharacters(in: .whitespaces) }
    }
}

struct GuideButton: View {
    @Environment(\.openWindow) private var openWindow
    let title: String

    var body: some View { Button(title, systemImage: "book") { openWindow(id: "guide") } }
}

struct GuideWindow: View {
    let repo: URL?
    @Held private var file: URL?
    @Held private var page: GuidePage?
    @Held private var part: Int?

    private var guide: URL? { repo?.appending(path: "GUIDE.md") }

    var body: some View {
        NavigationSplitView {
            List(page?.parts.filter { !$0.title.isEmpty } ?? [], selection: $part) { Text($0.title) }
                .navigationSplitViewColumnWidth(min: 190, ideal: 230)
        } detail: {
            if let page {
                GuideText(page: page, part: part)
            } else {
                ContentUnavailableView("The guide was not found", systemImage: "book.closed", description: Text("It is GUIDE.md in the folder you cloned."))
            }
        }
        .navigationTitle(page?.title ?? "Guide")
        .toolbar { if file != nil { Button("Back to the guide", systemImage: "chevron.backward") { file = nil }.labelStyle(.titleAndIcon) } }
        .task(id: file) { (page, part) = ((file ?? guide).flatMap { try? GuidePage(file: $0) }, nil) }
        // Our own texts open here, everything else where macOS opens it.
        .environment(\.openURL, OpenURLAction { url in
            guard url.isFileURL, url.pathExtension == "md" else { return .systemAction }
            file = url.standardizedFileURL == guide?.standardizedFileURL ? nil : url
            return .handled
        })
    }
}

struct GuideText: View {
    let page: GuidePage
    let part: Int?

    var body: some View {
        ScrollViewReader { reader in
            ScrollView {
                VStack(alignment: .leading, spacing: 28) {
                    ForEach(page.parts) { part in
                        VStack(alignment: .leading, spacing: 12) {
                            if !part.title.isEmpty { Text(part.title).font(.title2.bold()).accessibilityAddTraits(.isHeader) }
                            ForEach(part.blocks) { GuideBlock(kind: $0.kind) }
                        }
                        .id(part.id)
                    }
                }
                .textSelection(.enabled)
                .frame(maxWidth: 720, alignment: .leading)
                .padding(24)
                .frame(maxWidth: .infinity)
            }
            .onChange(of: part) { if let part { withAnimation { reader.scrollTo(part, anchor: .top) } } }
        }
    }
}

struct GuideBlock: View {
    let kind: GuidePage.Kind

    var body: some View {
        switch kind {
        case .heading(let text): Text(text).font(.headline).accessibilityAddTraits(.isHeader)
        case .text(let text): Text(text).fixedSize(horizontal: false, vertical: true)
        case .points(let entries): GuideList(entries: entries, numbered: false)
        case .steps(let entries): GuideList(entries: entries, numbered: true)
        case .table(let rows): GuideTable(rows: rows)
        case .command(let text): GuideCommand(text: text)
        }
    }
}

struct GuideList: View {
    let entries: [AttributedString]
    let numbered: Bool

    var body: some View {
        Grid(alignment: .topLeading, horizontalSpacing: 8, verticalSpacing: 6) {
            ForEach(Array(entries.enumerated()), id: \.offset) { entry in
                GridRow {
                    Text(numbered ? "\(entry.offset + 1)." : "•").foregroundStyle(.secondary).monospacedDigit().gridColumnAlignment(.trailing)
                    Text(entry.element).fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
    }
}

/// The first row is the head of the table.
struct GuideTable: View {
    let rows: [[AttributedString]]

    var body: some View {
        Grid(alignment: .topLeading, horizontalSpacing: 16, verticalSpacing: 8) {
            ForEach(Array(rows.enumerated()), id: \.offset) { row in
                GridRow {
                    ForEach(Array(row.element.enumerated()), id: \.offset) { cell in
                        Text(cell.element).fontWeight(row.offset == 0 ? .semibold : nil)
                            .fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
                if row.offset < rows.count - 1 { Divider() }
            }
        }
        .padding(14)
        .background(.background.secondary, in: .rect(cornerRadius: 10))
        .overlay { RoundedRectangle(cornerRadius: 10).strokeBorder(.separator) }
    }
}

struct GuideCommand: View {
    let text: String

    var body: some View {
        HStack(alignment: .top) {
            // Never broken into two lines: macOS would split a long address with a hyphen that is not part of it.
            ScrollView(.horizontal) { Text(text).font(.callout.monospaced()).fixedSize() }.fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 12)
            Button("Copy", systemImage: "doc.on.doc") {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(text, forType: .string)
            }
            .labelStyle(.iconOnly).buttonStyle(.borderless).help("Copy")
        }
        .padding(12)
        .background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 8))
    }
}
