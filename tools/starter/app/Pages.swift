// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The five pages of the window: which card lies where. The bar with the tabs, the message above a page and the room around it belong
// to Window.swift. While something is running only the button that stops it can be used.
import SwiftUI

struct GamePage: View {
    @Environment(Starter.self) private var starter

    var body: some View {
        Page { status in
            Columns {
                GameCard(status: status)
                if let version = status.option("version"), version.values.count > 1 { VersionCard(option: version) }      // only next to the original WinMac
            } right: {
                ProfileCard(status: status)
                PlayCard(options: status.options(on: "game", but: ["version"]), fixed: status.fixed)
            }
            if !status.notes.isEmpty { NotesCard(notes: status.notes) }
        }
        .disabled(starter.busy)
    }
}

struct PicturePage: View {
    @Environment(Starter.self) private var starter
    private let world = ["draw_distance", "pedestrians", "traffic"], own = ["raytracing", "frame_rate", "frame_generation", "frame_generation_cleanup"]

    var body: some View {
        Page { status in
            Columns {
                SizeCard(status: status, options: status.options(on: "picture", but: world + own))
                if let rays = status.option("raytracing") { SwitchCard(option: rays, fixed: status.fixed) }
            } right: {
                WorldCard(options: world.compactMap(status.option), fixed: status.fixed)
                if let rate = status.option("frame_rate") { ChoiceCard(option: rate, fixed: status.fixed) }
                if let frames = status.option("frame_generation") {
                    SwitchCard(option: frames, fixed: status.fixed) {
                        if starter.value(frames).name == "on", let cleanup = status.option("frame_generation_cleanup") {
                            Line().padding(.vertical, Look.Card.part)
                            OptionRow(option: cleanup, note: cleanup.text)
                        }
                    }
                }
            }
        }
        .disabled(starter.busy)
    }
}

struct ShadersPage: View {
    @Environment(Starter.self) private var starter

    var body: some View {
        Page { status in
            ShaderCard()
            ForEach(status.options(on: "shaders")) { SwitchCard(option: $0, fixed: status.fixed) }.disabled(starter.busy)
        }
    }
}

struct PerformancePage: View {
    @Environment(Starter.self) private var starter

    var body: some View {
        Page { status in
            Columns {
                BenchmarkCard(benchmark: status.benchmark).disabled(status.running || !status.blocked.isEmpty)
                if let display = status.option("hud") { DisplayCard(option: display, fixed: status.fixed) }
            } right: {
                if let log = status.option("log") { LogCard(log: log, options: status.options(on: "log", but: ["log"]), logs: status.logs) }
                GuardCard(hangs: status.guard)
            }
        }
        .disabled(starter.busy)
    }
}

struct MacPage: View {
    @Environment(Starter.self) private var starter

    var body: some View {
        Page { status in
            Columns {
                MacCard(mac: status.mac, ready: status.setup.done)
                SetupCard(setup: status.setup).disabled(starter.busy)
            } right: {
                if let updates = status.updates { UpdateCard(updates: updates) }
            }
        }
    }
}

private extension Status {
    /// The options of a page but those with a card of their own. One that is new in the core is among them, so none is ever lost.
    func options(on card: String, but placed: [String]) -> [Option] { options(on: card).filter { !placed.contains($0.id) } }
}

/// Cards below each other, as soon as the core has answered
private struct Page<Content: View>: View {
    @Environment(Starter.self) private var starter
    @ViewBuilder let content: (Status) -> Content

    var body: some View { if let status = starter.status { Pile { content(status) } } }
}

private struct Pile<Content: View>: View {
    @Environment(\.isLow) private var low
    @ViewBuilder let content: Content

    var body: some View { VStack(spacing: low ? Look.gapLow : Look.gap) { content }.frame(maxWidth: .infinity) }
}

private struct Columns<Left: View, Right: View>: View {
    @ViewBuilder let left: Left
    @ViewBuilder let right: Right

    var body: some View {
        HStack(alignment: .top, spacing: Look.gap) {
            Pile { left }
            Pile { right }
        }
    }
}
