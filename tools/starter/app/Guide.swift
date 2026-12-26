// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The guide inside the app: GUIDE.md from this repo in a window of its own. It shows the very file, so there is one text to keep right.
import SwiftUI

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

private extension AttributedString {
    /// With the type of this app for what Markdown makes bold or code, and for links. Only where a text is shown: type is as large as the window
    /// allows, and the guide is read once.
    var lettered: AttributedString {
        var words = self
        for run in runs {
            let kind = run.inlinePresentationIntent ?? []
            words[run.range].inlinePresentationIntent = nil
            if kind.contains(.code) {
                words[run.range].font = Lettering.codeInText.font
                words[run.range].swiftUI.backgroundColor = Color(.ground)
            } else if kind.contains(.stronglyEmphasized) || run.link != nil {
                words[run.range].font = Lettering.label.font
            }
            if run.link != nil { words[run.range].underlineStyle = .single }
        }
        return words
    }
}

/// Where the guide opens. It has one window, whoever opens it, so there is one of these.
@MainActor @Observable
final class GuidePlace {
    static let shared = GuidePlace()
    var part: String?                       // the heading of the part a button asked for
}

/// Opens the guide, at the part with that heading if there is one.
struct GuideButton: View {
    @Environment(\.openWindow) private var openWindow
    let title: String
    var part: String?

    var body: some View {
        Button(title, systemImage: "book") {
            GuidePlace.shared.part = part
            openWindow(id: "guide")
        }
    }
}

struct GuideWindow: View {
    let repo: URL?
    @Held private var file: URL?
    @Held private var page: GuidePage?
    @Held private var part: Int?            // the one that is in sight

    private var guide: URL? { repo?.appending(path: "GUIDE.md") }

    /// To the part a button asked for, once
    private func goThere() {
        if let there = page?.parts.first(where: { $0.title == GuidePlace.shared.part }) { part = there.id }
        GuidePlace.shared.part = nil
    }

    var body: some View {
        let m = Look.Guide.self
        VStack(spacing: 0) {
            HStack(alignment: .top) {
                Text(page?.title ?? "Guide").lettering(.sheet).lineLimit(1).frame(height: 34.pt).padding(.top, m.title).accessibilityAddTraits(.isHeader)
                Spacer(minLength: 12.pt)
                if file != nil { Button("Back to the guide", systemImage: "chevron.backward") { file = nil }.buttonStyle(.push(.sky)).padding(.top, m.corner) }
            }
            .padding(.leading, Look.titleLeft).padding(.trailing, Look.side).frame(height: Seaside.Stage.guide.height.pt, alignment: .top)
            .background { Seaside(stage: .guide) }
            if let page {
                HStack(spacing: m.gap) {
                    GuideParts(parts: page.parts.filter { !$0.title.isEmpty }, part: $part)
                    GuideText(page: page, part: $part)
                }
                .padding(.leading, m.side).padding(.trailing, m.right)
            } else {
                VStack(spacing: 10.pt) {
                    Image(systemName: "book.closed").lettering(.symbol(38, .bold)).foregroundStyle(.textSoft).accessibilityHidden(true)
                    Text("The guide was not found").lettering(.lead)
                    Text("It is GUIDE.md in the folder you cloned.").foregroundStyle(.textSoft)
                }
                .padding(.top, m.missing).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            }
        }
        .look()
        .ignoresSafeArea(edges: .top)
        .navigationTitle(page?.title ?? "Guide")
        .toolbar(removing: .title).toolbarBackgroundVisibility(.hidden, for: .windowToolbar)       // it is drawn here, on the sky
        .onChange(of: file ?? guide, initial: true) { _, file in
            (page, part) = (file.flatMap { try? GuidePage(file: $0) }, nil)
            goThere()
        }
        .onChange(of: GuidePlace.shared.part) { if file == nil { goThere() } else if GuidePlace.shared.part != nil { file = nil } }
        // Our own texts open here, everything else where macOS opens it.
        .environment(\.openURL, OpenURLAction { url in
            guard url.isFileURL, url.pathExtension == "md" else { return .systemAction }
            file = url.standardizedFileURL == guide?.standardizedFileURL ? nil : url
            return .handled
        })
    }
}

/// The list on the left. The one the text is at is chosen, also while you scroll.
private struct GuideParts: View {
    @Environment(\.accessibilityReduceMotion) private var still
    let parts: [GuidePage.Part]
    @Binding var part: Int?

    var body: some View {
        let m = Look.Guide.self, here = parts.last { $0.id <= part ?? 0 } ?? parts.first
        ScrollView {
            Choices(title: "Parts of this text", values: parts.map { Status.Value("\($0.id)", $0.title) }, selected: here.map { "\($0.id)" } ?? "", layout: AnyLayout(VStackLayout(spacing: m.between))) { id in
                withAnimation(still ? nil : .default) { part = Int(id) }
            } style: { Entry(chosen: $0.id == here.map { "\($0.id)" }) } face: { Text($0.name) }
            .padding(.vertical, m.top - Seaside.Stage.guide.height.pt)
        }
        .scrollIndicators(.never)
        .frame(width: m.list)
    }

    private struct Entry: ButtonStyle {
        let chosen: Bool
        func makeBody(configuration: Configuration) -> some View { Face(chosen: chosen, configuration: configuration) }
    }

    private struct Face: View {
        @Environment(\.accessibilityDifferentiateWithoutColor) private var needsSign
        @Held private var over = false
        let chosen: Bool
        let configuration: ButtonStyleConfiguration

        var body: some View {
            let m = Look.Guide.self, shape = Look.corner(m.entryRadius)
            configuration.label.lettering(chosen ? .partChosen : .part).underline(chosen && needsSign).lineLimit(1).minimumScaleFactor(0.9).foregroundStyle(chosen ? .onMain : .text)
                .padding(.leading, m.entrySide).padding(.trailing, m.entrySide / 2).frame(maxWidth: .infinity, alignment: .leading).frame(height: m.entry)
                .background(chosen ? AnyShapeStyle(.main) : configuration.isPressed ? AnyShapeStyle(.button) : over ? AnyShapeStyle(.hover) : AnyShapeStyle(.clear), in: shape)
                .modifier(FocusRing(radius: m.entryRadius))
                .contentShape(shape)
                .onHover { over = $0 }
        }
    }
}

struct GuideText: View {
    let page: GuidePage
    @Binding var part: Int?

    var body: some View {
        let m = Look.Guide.self, sheet = UnevenRoundedRectangle(topLeadingRadius: Look.Card.radius, topTrailingRadius: Look.Card.radius, style: .circular)
        GeometryReader { card in
            let width = min(m.widest, card.size.width - 2 * m.inside)
            ScrollViewReader { text in
                ScrollView {
                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(page.parts) { part in
                            VStack(alignment: .leading, spacing: m.block) {
                                if !part.title.isEmpty { Text(part.title).lettering(.heading).frame(minHeight: Look.Card.title).accessibilityAddTraits(.isHeader) }
                                ForEach(part.blocks) { GuideBlock(kind: $0.kind) }
                            }
                            .padding(.top, m.above)
                        }
                    }
                    .scrollTargetLayout()
                    .tint(Paint.text).textSelection(.enabled)
                    .frame(width: width, alignment: .leading).padding(.top, Look.line).padding(.bottom, m.above)
                    .padding(.leading, (card.size.width - width) / 2).frame(maxWidth: .infinity, alignment: .leading)       // a scroll bar does not move it
                }
                .scrollPosition(id: $part, anchor: .top)
                .onAppear { if let part { text.scrollTo(part, anchor: .top) } }        // it does not begin there by itself
            }
        }
        .background(.card, in: sheet).clipShape(sheet)
        .overlay { sheet.strokeBorder(.line, lineWidth: Look.line).padding(.bottom, -Look.Card.radius).clipped() }
        .padding(.top, m.top - Seaside.Stage.guide.height.pt)
    }
}

struct GuideBlock: View {
    let kind: GuidePage.Kind

    var body: some View {
        switch kind {
        case .heading(let text): Text(text.lettered).lines(.lead).accessibilityAddTraits(.isHeader)
        case .text(let text): Text(text.lettered).lines(.reading)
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
        VStack(alignment: .leading, spacing: Look.Guide.row) {
            ForEach(Array(entries.enumerated()), id: \.offset) { entry in
                HStack(alignment: .firstTextBaseline, spacing: Look.Card.gap) {
                    Text(numbered ? "\(entry.offset + 1)." : "•").lettering(.label).foregroundStyle(.textSoft).monospacedDigit().fixedSize().frame(minWidth: Look.Guide.number, alignment: .trailing)
                    Text(entry.element.lettered).lines(.reading)
                }
            }
        }
    }
}

/// The first row is the head of the table. The first column is narrow, unless whole sentences stand in it.
struct GuideTable: View {
    let rows: [[AttributedString]]

    var body: some View {
        let m = Look.Guide.self, shape = Look.corner(m.radius), sentences = rows.contains { ($0.first?.characters.count ?? 0) > 45 }
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(rows.enumerated()), id: \.offset) { row in
                if row.offset > 0 { Line() }
                HStack(alignment: .firstTextBaseline, spacing: m.radius) {
                    ForEach(Array(row.element.enumerated()), id: \.offset) { cell in
                        Text(cell.element.lettered).font(row.offset == 0 ? Lettering.label.font : Lettering.plain.font).lines(.plain)
                            .frame(maxWidth: cell.offset > 0 ? .infinity : sentences ? m.firstLong : m.first, alignment: .leading)
                    }
                }
                .padding(.vertical, m.cell)
            }
        }
        .padding(.horizontal, m.radius).padding(.top, 4.pt).padding(.bottom, 6.pt)
        .background(.ground, in: shape).overlay { shape.strokeBorder(.line, lineWidth: Look.line) }
    }
}

struct GuideCommand: View {
    @Held private var copied = false
    let text: String

    var body: some View {
        let m = Look.Guide.self, shape = Look.corner(Look.Field.radius)
        HStack(alignment: .top) {
            // Never broken into two lines: macOS would split a long address with a hyphen that is not part of it.
            ScrollView(.horizontal) { Text(text).lettering(.code).fixedSize().padding(.vertical, 9.5.pt) }.scrollIndicators(.never).fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 12.pt)
            Button {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(text, forType: .string)
                copied = true
            } label: {
                Label(copied ? "Copied" : "Copy", systemImage: copied ? "checkmark" : "doc.on.doc").labelStyle(.iconOnly).lettering(.symbol(14, .bold)).frame(width: m.copy, height: m.copy)
            }
            .buttonStyle(.textLink(underlined: false)).help("Copy")
            .task(id: copied) {
                if copied { try? await Task.sleep(for: .seconds(1.5)) }
                copied = false
            }
        }
        .padding(.leading, Look.Field.side).padding(.trailing, 6.pt).padding(.vertical, 2.pt)
        .background(.ground, in: shape).overlay { shape.strokeBorder(.line, lineWidth: Look.line) }
    }
}
