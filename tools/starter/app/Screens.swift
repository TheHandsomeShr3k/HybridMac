// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// Which screens this Mac has and how fast they are. What follows from that is decided by the core (kern/bildformat.py, kern/popups.py).
import AppKit

enum Screens {
    /// Every one that is on, as the core reads it: "built-in 1512x982;external 3440x1440;external 1920x1080 mirrored". In points: only their form counts, and a screen
    /// that stands upright is higher than it is wide. A MacBook that is closed does not name its own. May be asked from any thread.
    @Sendable static func now() -> String {
        ids().map { id in
            let size = CGDisplayBounds(id).size
            return "\(CGDisplayIsBuiltin(id) != 0 ? "built-in" : "external") \(Int(size.width))x\(Int(size.height))\(CGDisplayIsInMirrorSet(id) != 0 ? " mirrored" : "")"
        }
        .joined(separator: ";")
    }

    /// How many pictures a second the fastest one shows, "120". Empty if none of them says it. May be asked from any thread.
    @Sendable static func hz() -> String {
        let rates = ids().compactMap { CGDisplayCopyDisplayMode($0)?.refreshRate }.filter { $0 > 0 }
        return rates.max().map { "\(Int($0.rounded()))" } ?? ""
    }

    private static func ids() -> [CGDirectDisplayID] {
        var ids = [CGDirectDisplayID](repeating: 0, count: 16), count: UInt32 = 0
        return CGGetOnlineDisplayList(UInt32(ids.count), &ids, &count) == .success ? Array(ids.prefix(Int(count))) : []
    }
}
