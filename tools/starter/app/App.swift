// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
import SwiftUI

@main
struct HybridMac: App {
    @NSApplicationDelegateAdaptor private var closing: Closing
    @Held private var starter = Starter(core: .find())
    /// How large the first window is. macOS remembers how it was left.
    private static let first = Fit.first(on: NSScreen.main?.visibleFrame.size ?? Fit.least)

    var body: some Scene {
        Window("HybridMac", id: "main") {
            MainWindow().look().environment(starter)
                .frame(minWidth: min(Fit.least.width, Self.first.width), idealWidth: Self.first.width,
                       minHeight: min(Fit.least.height, Self.first.height) - Look.titleBar, idealHeight: Self.first.height - Look.titleBar)
                .onAppear { closing.installer = starter.installer }
        }
        .windowStyle(.hiddenTitleBar)
        .windowResizability(.contentMinSize)
        .commands {
            CommandGroup(replacing: .newItem) {
                Button("Choose Game…", action: starter.chooseGame).keyboardShortcut("o").disabled(starter.busy || starter.installer.page != .none)
                Button("Import Save…", action: starter.importSave).disabled(starter.busy || starter.installer.page != .none || starter.status?.saves == nil)
                Button("Choose Private Folder…", action: starter.choosePrivateFolder).disabled(starter.busy || starter.installer.page != .none)
            }
            CommandGroup(before: .toolbar) {        // in the menu View
                ForEach(Array(PageName.allCases.enumerated()), id: \.element) { at, page in
                    Toggle(page.title, isOn: Binding { starter.page == page } set: { _ in starter.page = page })
                        .keyboardShortcut(KeyEquivalent(Character("\(at + 1)")))
                }
                .disabled(starter.installer.page != .none || starter.status == nil)
                Divider()
            }
            CommandGroup(replacing: .help) { GuideButton(title: "HybridMac Guide").keyboardShortcut("?").disabled(starter.core == nil) }
        }
        Window("Guide", id: "guide") { GuideWindow(repo: starter.core?.repo) }
            .defaultSize(width: 980.pt, height: 820.pt)       // as large as everything else
    }
}
