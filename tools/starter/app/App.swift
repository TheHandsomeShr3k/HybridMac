// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
import SwiftUI

@main
struct WinMacHybrid: App {
    @Held private var starter = Starter(core: .find())

    var body: some Scene {
        Window("WinMac Hybrid", id: "main") {
            MainWindow().environment(starter)
                .frame(minWidth: 860, idealWidth: 960, minHeight: 560, idealHeight: 880)
        }
        .windowResizability(.contentMinSize)
        .commands {
            CommandGroup(replacing: .newItem) {
                Button("Choose Game…", action: starter.chooseGame).keyboardShortcut("o").disabled(starter.busy)
                Button("Choose Private Folder…", action: starter.choosePrivateFolder).disabled(starter.busy)
            }
            CommandGroup(replacing: .help) { GuideButton(title: "WinMac Hybrid Guide").keyboardShortcut("?") }
        }
        Window("Guide", id: "guide") { GuideWindow(repo: starter.core?.repo) }
            .defaultSize(width: 980, height: 820)
    }
}
