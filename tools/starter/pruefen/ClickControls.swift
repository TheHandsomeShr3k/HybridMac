// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The page Controls: whether its lines end where they say, and what the core makes of a click there. Without a window and without a controller. Click.swift calls this, in a run
// of its own. The made-up Mac has a program that knows settings of a controller and keys of one's own, and all of the core is the real one.
import SwiftUI

extension Click {
    /// What is wrong with the lines beside this controller
    @MainActor private static func faults(_ plan: PadPlan, _ spots: [PadSpot]) -> [String] {
        let art = PadArt[plan.kind], scale = plan.picture.width / PadArt.size.width
        func under(_ point: CGPoint) -> PadButton? { art.top(at: CGPoint(x: (point.x - plan.picture.minX) / scale, y: (point.y - plan.picture.minY) / scale)) }
        func lines(_ way: PadPlan.Way) -> [CGRect] { zip(way.points, way.points.dropFirst()).map { CGRect(x: min($0.x, $1.x), y: min($0.y, $1.y), width: abs($0.x - $1.x), height: abs($0.y - $1.y)) } }
        let high: Set<PadButton> = [.l1, .l2, .r1, .r2], all = CGRect(origin: .zero, size: plan.size).insetBy(dx: -0.5, dy: -0.5)
        var wrong: [String] = []
        if Set(plan.left + plan.right) != Set(spots) || plan.left.count + plan.right.count != spots.count { wrong.append("not every button has one line") }
        if !all.contains(plan.picture) { wrong.append("the drawing is cut off") }
        for (i, way) in plan.ways.enumerated() {
            let name = "\(way.spots.map { plan.kind.name($0) })"
            if lines(way).contains(where: { $0.width > 0.01 && $0.height > 0.01 }) { wrong.append("\(name) is slanted") }
            if way.points.contains(where: { !all.contains($0) }) { wrong.append("\(name) leaves the page") }
            if let end = way.points.last, way.dot {
                let aim: PadButton? = switch way.spots[0] {
                case .button(let button): button
                case .leftStick: .l3
                case .rightStick: .r3
                case .paddle: nil
                }
                let here = under(end)
                let hits = here == aim || aim.flatMap(plan.box).map { $0.insetBy(dx: -1, dy: -1).contains(end) && !high.contains(aim!) } == true
                if !hits { wrong.append("\(name) ends on \(here.map(plan.kind.label) ?? "nothing")") }
            }
            // Over a shoulder button only its own line goes. Where the two on one side are one behind the other, the front one is reached past the rim of the other
            let own = way.spots.compactMap { if case .button(let button) = $0 { button } else { nil } }
            var over: [PadButton: CGFloat] = [:]
            for (a, b) in zip(way.points, way.points.dropFirst()) {
                let far = hypot(b.x - a.x, b.y - a.y) / scale
                for part in stride(from: 0.0, to: 1, by: 1 / max(1, far)) {
                    if let other = under(CGPoint(x: a.x + (b.x - a.x) * part, y: a.y + (b.y - a.y) * part)), high.contains(other), !own.contains(other) { over[other, default: 0] += 1 }
                }
            }
            for (other, far) in over where far > ([[.l1, .l2], [.r1, .r2]].contains(Set(own + [other])) ? 20 : 0) { wrong.append("\(name) runs over \(plan.kind.label(other)) for \(Int(far))") }
            if way.dot, let end = way.points.last, let close = plan.ways[(i + 1)...].first(where: { $0.dot && hypot($0.points.last!.x - end.x, $0.points.last!.y - end.y) < 11 * scale }) {
                wrong.append("\(name) ends beside \(close.spots.map { plan.kind.name($0) })")
            }
            for other in plan.ways[(i + 1)...] where Set(other.spots).isDisjoint(with: way.spots) && !(way.stub && other.stub && plan.left.contains(way.spots[0]) == plan.left.contains(other.spots[0])) {
                if lines(way).contains(where: { one in lines(other).contains { one.insetBy(dx: -1.5, dy: -1.5).intersects($0.insetBy(dx: -1.5, dy: -1.5)) } }) {
                    wrong.append("\(name) meets \(other.spots.map { plan.kind.name($0) })")
                }
            }
        }
        return wrong
    }

    @MainActor static func controls(_ real: Core, check: (String, Bool) -> Void, wait: @MainActor (String, () -> Bool) async -> Void) async throws {
        // Which controller it is: the same as in dualsense.m
        let kinds: [(String, PadKind)] = [("DualSense", .dualsense), ("DualSense Edge", .dualsense), ("DualShock 4", .dualshock4), ("Xbox One", .xbox), ("Xbox Series X|S", .xbox), ("Switch Pro Controller", .nintendo),
                                          ("Nintendo Switch Joy-Con (L/R)", .nintendo), ("Joy-Con (L)", .nintendo), ("Stadia Controller", .other), ("Like a DualSense", .other), ("", .other)]
        check("every kind of controller by its name \(kinds.filter { PadHub.kind($0.0) != $0.1 })", kinds.allSatisfy { PadHub.kind($0.0) == $0.1 })

        // The core has everything the page needs
        let hub = PadHub(drawn: [.init(id: ObjectIdentifier(NSObject.self), kind: .dualsense, battery: 80)])
        let starter = Starter(core: Core(repo: real.repo, paths: real.paths, letters: { "{}" }), hub: hub), controls = starter.controls
        await starter.load()
        guard let status = controls.status else { return check("the core says what a controller does", false) }
        check("it can be changed here \(status.blocked)", !controls.isLocked && controls.shown == .pad(.dualsense) && status.situations.count == 9 && status.schemes.map(\.id) == ["default", "classic"])
        for kind in PadKind.allCases {
            let lost = controls.spots(kind).filter { spot in spot.id.map { status.kinds[kind.rawValue]?.buttons[$0] == nil } ?? false }
            check("\(kind.name): the core knows every button of the drawing \(lost)", lost.isEmpty && controls.spots(kind).count >= 18)
        }

        // Looking at everything writes nothing: whoever has changed nothing has no file of his own
        func written() -> [String] { ["controller.json", "tasten.json"].filter { FileManager.default.fileExists(atPath: (real.paths ?? "/").replacing("/pfade.json", with: "/") + $0) } }
        for shown in PadKind.allCases.map(Controls.Shown.pad) + [.keys] {
            for place in status.situations {
                (controls.picked, controls.situation, controls.part) = (shown, place.id, .buttons)
                _ = Lines(ControlsPage(), starter).texts
                _ = Lines.controls(starter).texts
            }
        }
        (controls.picked, controls.situation, controls.part) = (nil, "foot", .buttons)
        await starter.load()
        check("only looking at it writes nothing \(written())", controls.waiting.isEmpty && written().isEmpty)

        // The lines, for every controller, in every size, and with the small buttons that have one only if they do something
        let m = Look.Controls.self
        for kind in PadKind.allCases {
            let usual = controls.spots(kind), small = [PadSpot.button(.create), .button(.share)].filter { spot in if case .button(let button) = spot { kind.place(button) != nil && !usual.contains(spot) } else { false } }
            let sets = [usual] + small.map { usual + [$0] } + (small.count > 1 ? [usual + small] : [])
            var wrong: Set<String> = []
            for spots in sets {
                for step in [m.step, m.stepLow] {
                    for width in stride(from: 1020.0, through: 1160, by: 20) {
                        wrong.formUnion(faults(PadPlan(kind, spots, size: CGSize(width: width.pt, height: 9 * step), words: m.narrow...m.widest, gap: m.way), spots).map { "\(Int(width)): \($0)" })
                    }
                }
            }
            check("\(kind.name): every line ends on its button, and none meets another \(wrong.sorted().prefix(4))", wrong.isEmpty)
        }

        // Another button for something. The two swap
        let south = PadSpot.button(.south), east = PadSpot.button(.east), west = PadSpot.button(.west), r1 = PadSpot.button(.r1), create = PadSpot.button(.create)
        func says(_ spot: PadSpot) -> String { controls.act(spot, on: .dualsense).first }
        func changed() -> Int { controls.settings(.dualsense)?.changed ?? -1 }
        check("on foot", [south, east, west, r1].map(says) == ["Jump, climb", "Crouch", "Hit", "Cover"] && changed() == 0)
        controls.choosing = east
        check("the field has everything there is, and what the button does is one of it", controls.choices(for: east, on: .dualsense).count == 16 && controls.choices(for: east, on: .dualsense).contains { $0.act.first == "Crouch" })
        controls.give(east, "X", on: .dualsense)
        check("the field closes", controls.choosing == nil)
        await wait("the two have swapped") { says(east) == "Hit" && says(west) == "Crouch" }
        check("both have changed, and nothing is missing", controls.changed(east, on: .dualsense) && controls.changed(west, on: .dualsense) && !controls.changed(south, on: .dualsense) && controls.missing(.dualsense).isEmpty)
        check("that is written down \(written())", written() == ["controller.json"])
        controls.situation = "car"
        check("in a car as well", says(east) == "Hit" && says(west) == "Headlights")
        controls.reset(west, on: .dualsense)
        await wait("one of them back, and so is the other") { says(east) == "Headlights" && says(west) == "Hit" && !controls.changed(east, on: .dualsense) }

        // Only in vehicles, chosen while the page shows what is on foot
        controls.situation = "foot"
        controls.choosing = r1
        controls.reach = .car
        check("the field asks about vehicles then", controls.asked?.place == "car" && controls.choices(for: r1, on: .dualsense).contains { $0.act.first == "Handbrake" })
        hub.pressed?(south)                         // the wanted button on the controller itself
        await wait("only in vehicles") { controls.settings(.dualsense)?.buttons["R1"]?.car == "A" }
        check("and on foot as before", says(r1) == "Cover" && says(south) == "Jump, climb" && controls.settings(.dualsense)?.buttons["South"]?.car == "RB" && hub.pressed == nil && controls.reach == .both)
        controls.resetAll(.dualsense)
        await wait("everything as it was at first") { changed() == 0 && controls.settings(.dualsense)?.buttons["R1"]?.car == "RB" }

        // Taken back while the page shows a place where nothing was changed. The other one goes back with it
        func does(_ button: String, _ place: KeyPath<Status.Controller.Button, String>) -> String? { controls.settings(.dualsense)?.buttons[button]?[keyPath: place] }
        let l1 = PadSpot.button(.l1)
        (controls.choosing, controls.reach) = (r1, .foot)
        controls.give(r1, "LB", on: .dualsense)
        await wait("only on foot") { does("R1", \.foot) == "LB" && does("L1", \.foot) == "RB" && does("R1", \.car) == "RB" && does("L1", \.car) == "LB" }
        controls.situation = "car"
        check("in a car the line says that something is changed", controls.changed(r1, on: .dualsense) && controls.changed(l1, on: .dualsense))
        controls.reset(r1, on: .dualsense)
        await wait("the arrow works there as well, for both of them") { changed() == 0 && does("R1", \.foot) == "RB" && does("L1", \.foot) == "LB" }

        // Everywhere, after something was changed only in vehicles: in each of the two places the button swaps with the one that does it there
        (controls.choosing, controls.reach) = (r1, .car)
        controls.give(r1, "A", on: .dualsense)
        await wait("only in vehicles once more") { does("R1", \.car) == "A" && does("South", \.car) == "RB" }
        controls.situation = "foot"
        controls.give(east, "A", on: .dualsense)
        await wait("then everywhere") { does("East", \.foot) == "A" && does("East", \.car) == "A" }
        check("nothing is lost, neither on foot nor in a car \(controls.settings(.dualsense)?.missing ?? [:])", controls.settings(.dualsense)?.missing == ["foot": [], "car": []])
        controls.resetAll(.dualsense)
        await wait("all of it back") { changed() == 0 }

        // Five changes right after each other: none may undo another one
        let quick: [(PadSpot, String)] = [(east, "X"), (r1, "LB"), (.button(.up), "Down"), (.button(.left), "Right"), (.button(.l3), "RS")]
        for (spot, game) in quick { controls.give(spot, game, on: .dualsense) }
        await wait("all five count, and the five that swapped with them") { changed() == 10 && quick.allSatisfy { does($0.0.id!, \.foot) == $0.1 } }
        controls.resetAll(.dualsense)
        await wait("and all are back") { changed() == 0 }

        // A button that has done nothing yet, and one that nobody has any more
        check("the small button has no line, the touchpad does the same", !controls.spots(.dualsense).contains(create))
        controls.give(create, "", on: .dualsense)
        await wait("it does nothing now, so it has a line") { controls.spots(.dualsense).contains(create) && says(create).isEmpty }
        controls.give(south, "", on: .dualsense)
        await wait("somebody could not jump any more, and the page says so") { controls.missing(.dualsense) == ["Jump, climb"] }
        controls.resetAll(.dualsense)
        await wait("as at first") { changed() == 0 && controls.missing(.dualsense).isEmpty }

        // The other settings: at once on the page, and a moment later in the core
        controls.set("vibration", "35", on: .dualsense)
        controls.set("dead.left", "0.20", on: .dualsense)
        controls.set(light: "#2F6BFF", on: .dualsense)
        check("the page does not wait for the core", controls.number("vibration", 100, on: .dualsense) == 35 && controls.deadZone(.dualsense) == 0.2 && controls.light(.dualsense) == "#2F6BFF")
        await wait("then the core has it") { controls.waiting.isEmpty && controls.settings(.dualsense)?.vibration == 35 && controls.settings(.dualsense)?.dead.left == 0.2 && controls.settings(.dualsense)?.light == "#2F6BFF" }
        func canUndo() -> Bool { Lines(ControlsPage(), starter).all.first { $0.title == "Undo all" }?.isEnabled == true }
        check("no button does anything else, and it can be taken back all the same", changed() == 0 && canUndo())
        controls.set(light: "off", on: .dualsense)
        await wait("the light is off") { controls.waiting.isEmpty && controls.settings(.dualsense)?.light == "off" }
        check("and so it is on the controller", hub.tried[.dualsense] == [0, 0, 0])
        controls.lightBack(on: .dualsense)
        await wait("and on again as it was") { controls.waiting.isEmpty && controls.settings(.dualsense)?.light == "#2F6BFF" }
        check("on the controller too", hub.tried[.dualsense]?.map { ($0 * 255).rounded() } == [47, 107, 255])
        controls.set(light: "auto", on: .dualsense)
        check("automatic: the controller gets back the light it had", hub.tried[.dualsense] == nil)
        controls.set(light: "#FF3B4E", on: .dualsense)
        check("the sticks have something of their own", controls.hasOwnSticks(.dualsense) && !controls.hasOwnSticks(.xbox) && Lines(SticksCard(kind: .dualsense, controls: controls), starter).texts.contains("Undo"))
        controls.resetSticks(.dualsense)
        await wait("only the sticks as at first") { !controls.hasOwnSticks(.dualsense) && controls.waiting.isEmpty && controls.settings(.dualsense)?.light == "#FF3B4E" && controls.settings(.dualsense)?.vibration == 35 }
        controls.set("vibration", "55", on: .dualsense)         // a moment later the core would have got it
        controls.set("vibration", "60", on: .xbox)
        controls.resetAll(.dualsense)
        await wait("Undo all takes everything back, the slider that was moved a moment ago as well") { controls.settings(.dualsense)?.light == "auto" && controls.settings(.dualsense)?.vibration == 100 && !controls.isOwn(.dualsense) }
        await wait("and leaves the other controller alone") { controls.waiting.isEmpty && controls.settings(.xbox)?.vibration == 60 }
        check("it stays like that, and the light is as it was", !controls.isOwn(.dualsense) && hub.tried[.dualsense] == nil && !canUndo())
        controls.resetAll(.xbox)
        await wait("that one too") { !controls.isOwn(.xbox) }
        check("and then there is no file any more \(written())", written().isEmpty)
        check("another controller keeps its own", controls.settings(.xbox)?.changed == 0 && controls.settings(.xbox)?.vibration == 100)
        controls.set(asPrinted: true)
        await wait("A and B as printed on a Nintendo controller") { controls.asPrinted }
        controls.set(asPrinted: false)
        await wait("and by their place again") { !controls.asPrinted && controls.settings(.nintendo)?.changed == 0 }

        // A key of the keyboard has room for two lines with ten letters each, in the smallest window too
        func tooLong() -> [String] {
            defer { controls.situation = "foot" }
            return (controls.status?.situations ?? []).flatMap { place in
                controls.situation = place.id
                return controls.caps.values.map { KeyCap.tight($0.foot) }.filter { words in
                    let parts = words.split(separator: " ")
                    return !(1...4).contains { cut in [Array(parts.prefix(cut)), Array(parts.dropFirst(cut))].allSatisfy { $0.joined(separator: " ").count <= 10 } } || words.isEmpty
                }
            }
        }
        check("the words on the keys fit \(tooLong())", controls.caps.count > 30 && tooLong().isEmpty)

        // The control scheme of the game
        controls.set(scheme: "classic")
        await wait("the scheme Classic has other buttons") { controls.status?.scheme == "classic" && says(south) == "Run" && says(west) == "Jump, climb" }
        check("the words on the keys fit there as well \(tooLong())", tooLong().isEmpty)
        controls.set(scheme: "default")
        await wait("back to Default") { controls.status?.scheme == "default" && says(south) == "Jump, climb" }

        // Sticks that are worn out: they rest a little beside the middle and get only 80 % far to one side
        func at(_ x: Double, _ y: Double) -> PadReading { var now = PadReading(); (now.left, now.right) = (CGPoint(x: x + 0.05, y: y), CGPoint(x: x, y: y - 0.02)); return now }
        let worn = Calibration()
        check("nothing counts before the sticks have rested", !worn.heard(at(1, 0)) && worn.isResting)
        worn.rested(at: at(0, 0), before: at(0, 0.01))
        let around = (0..<64).map { step -> Bool in let a = Double(step) / 32 * .pi, far = cos(a) > 0.9 ? 0.8 : 1; return worn.heard(at(far * cos(a), far * sin(a))) }
        check("once around is enough, and less is not", around.last == true && !around[50])
        check("where they rest and how far they get \(worn.rest) \(worn.reach)", zip(worn.rest, [0.05, 0, 0, -0.02]).allSatisfy { abs($0 - $1) < 0.001 } && worn.reach.allSatisfy { abs($0 - 0.8) < 0.01 })
        let held = Calibration()
        held.rested(at: at(1, 1), before: at(1, 1))
        check("as long as somebody holds one it goes on waiting", held.isResting && held.rest == [0, 0, 0, 0])
        held.rested(at: at(0.2, 0), before: at(0.9, 0))
        check("one that is on its way back does not count either", held.isResting && held.rest == [0, 0, 0, 0])
        held.rested(at: at(0.1, 0), before: at(0.1, 0.02))
        check("then it rests", !held.isResting && zip(held.rest, [0.15, 0, 0.1, -0.02]).allSatisfy { abs($0 - $1) < 0.001 })

        // A stick that macOS makes the D-pad stays a stick, as in dualsense.m
        var thumb = Thumb()
        func put(_ sides: [Double], dpad: [Double]? = nil, _ stick: PadHub.Turned = .left) -> PadReading {
            var now = PadReading(pressed: [.south, .up], left: CGPoint(x: 0.3, y: 0), right: CGPoint(x: 0, y: -0.2))
            now.putRight(stick, of: sides, dpad: dpad, thumb: &thumb)
            return now
        }
        let steps: [(String, [Double], Set<PadButton>, CGPoint)] = [
            ("at rest", [0, 0, 0, 0], [], .zero), ("a little way", [0, 0.15, 0, 0.5], [], CGPoint(x: 0.5, y: -0.15)), ("at its end", [0, 0, 0, 1], [], CGPoint(x: 1, y: 0)),
            ("from one end to the other", [0, 0, 1, 0], [], CGPoint(x: -1, y: 0)), ("let go, a little beside the middle", [0.01, 0, 0, 0.02], [], CGPoint(x: 0.02, y: 0.01)),
            ("the D-pad", [0.01, 0, 0, 1], [.right], .zero), ("two sides of it", [1, 0, 0, 1], [.up, .right], .zero), ("the next side", [1, 0, 0, 0.02], [.up], .zero),
            ("on to the stick", [1, 0, 0, 0.4], [], CGPoint(x: 0.4, y: 1)), ("let go", [0, 0, 0, 0], [], .zero)]
        for step in steps {
            let now = put(step.1)
            check("a stick on the D-pad, \(step.0) \(now.pressed) \(now.left)", now.pressed == step.2.union([.south]) && now.left == step.3 && now.right == CGPoint(x: 0, y: -0.2))
        }
        let both = put([1, 0, 0, 0], dpad: [0, 1, 1, 0]), camera = put([0.2, 0, 0, 0.6], .right), none = put([0, 0, 0, 1], dpad: [])
        check("the two have changed places: both at once", both.pressed == [.south, .down, .left] && both.left == CGPoint(x: 0, y: 1))
        check("the right stick", camera.pressed == [.south] && camera.right == CGPoint(x: 0.6, y: 0.2) && camera.left == CGPoint(x: 0.3, y: 0))
        check("and the D-pad somewhere else", none.pressed == [.south] && none.left == CGPoint(x: 1, y: 0))
        // Only where macOS really does it. It stands where it was, or the D-pad is on it: then it does. It goes on like a stick: then it only says so
        func own(_ says: [(Double, Double)]) -> Bool {
            var stick = OwnStick(of: .left)
            for at in says { stick.says(CGPoint(x: at.0, y: at.1)) }
            return stick.goesOn
        }
        let corners = [(0.7071, 0.7071), (0, 1), (-0.7071, 0.7071), (-1, 0), (0, 0), (-0.7071, -0.7071), (0, -1), (1, 0)]
        check("a stick that stands still is on the D-pad", !own(Array(repeating: (0.3, 0), count: 50)) && !own([(0.3, 0), (0, 0)] + Array(repeating: (0, 0), count: 50)))
        check("the D-pad on it does not look like a stick", !own(corners + corners + corners))
        check("one that goes on is where it belongs", own([(0, 0), (0.15, 0), (0.3, 0.1), (0.5, 0.2), (0.8, 0.3)]) && !own([(0, 0), (0.15, 0), (0.3, 0.1), (0.5, 0.2)]))

        // What is tried on a controller ends by itself, and before that with everything that comes between
        func pad(_ kind: PadKind, _ type: AnyClass) -> PadHub.Pad { .init(id: ObjectIdentifier(type), kind: kind) }
        let first = pad(.dualsense, NSString.self)
        var ends: [String] = []
        hub.take([first])
        hub.listen(to: .dualsense)
        hub.feels(.triggers, for: .milliseconds(50)) { ends.append("by itself") }
        check("it is being tried", hub.feeling == .triggers && ends.isEmpty)
        await wait("it ends by itself") { hub.feeling == nil && ends == ["by itself"] }
        hub.feels(.triggers, for: .seconds(60)) { ends.append("something else") }
        hub.feels(.vibration, for: .seconds(60)) { ends.append("the page is closed") }
        check("something else ends it", hub.feeling == .vibration && ends.last == "something else")
        hub.listen(to: .dualsense)
        check("the same page does not", hub.feeling == .vibration)
        hub.listen(to: nil)
        check("the page is closed", hub.feeling == nil && ends.last == "the page is closed")
        hub.feels(.triggers, for: .seconds(60)) { ends.append("the controller has gone") }
        hub.take([])
        check("the controller goes", hub.feeling == nil && ends.last == "the controller has gone")
        hub.endWithTheApp()
        for name in [NSApplication.willResignActiveNotification, NSApplication.willTerminateNotification] {
            hub.feels(.triggers, for: .seconds(60)) { ends.append(name.rawValue) }
            NotificationCenter.default.post(name: name, object: nil)
            check("the app goes behind another one, or ends: \(name.rawValue)", hub.feeling == nil && ends.last == name.rawValue)
        }
        check("each of them once", ends.count == 6)
        hub.heard(PadReading(pressed: [.south], left: CGPoint(x: 0.4, y: 0)))
        NotificationCenter.default.post(name: NSApplication.willResignActiveNotification, object: nil)
        check("behind another app no button stays pressed, and no stick is where it was", hub.isBehind && hub.reading == PadReading())
        NotificationCenter.default.post(name: NSApplication.didBecomeActiveNotification, object: nil)
        check("in front again", !hub.isBehind)
        check("100 % is as hard as the game, not as hard as the controller can", [0, 50, 100, 200].map(PadHub.force) == [0, 0.1875, 0.375, 0.375])
        hub.take([.init(id: ObjectIdentifier(NSObject.self), kind: .dualsense, battery: 80)])

        // Controllers that come and go
        let second = pad(.dualsense, NSNumber.self), other = pad(.xbox, NSDate.self)
        hub.take([first])
        check("the one that has come is shown", controls.shown == .pad(.dualsense) && hub.newest == .dualsense)
        controls.calibrate(.dualsense)
        controls.choosing = south
        hub.take([first, other])
        check("another one comes: it is shown, and what was begun with the first one is over", controls.shown == .pad(.xbox) && controls.calibration == nil && hub.moved == nil && controls.choosing == nil && hub.pressed == nil)
        controls.picked = .keys
        controls.key = "W"
        hub.take([first])
        check("one goes: whoever looks at the keyboard goes on looking at it", controls.shown == .keys && controls.key == "W")
        (controls.key, controls.picked) = (nil, nil)
        controls.calibrate(.dualsense)
        hub.take([first, second])
        check("a second one of the same kind: its sticks are not those that were let go", controls.calibration == nil && controls.shown == .pad(.dualsense))
        controls.calibrate(.dualsense)
        controls.choosing = south
        hub.take([first, second, other])
        controls.picked = .pad(.dualsense)
        controls.calibrate(.dualsense)
        hub.take([first, second])
        check("one that nobody looks at goes, and the calibration goes on", controls.calibration != nil && controls.shown == .pad(.dualsense))
        hub.take([])
        check("the last one goes", controls.calibration == nil && hub.moved == nil && hub.newest == nil && controls.shown == .pad(.dualsense))
        controls.picked = nil
        hub.take([.init(id: ObjectIdentifier(NSObject.self), kind: .dualsense, battery: 80)])

        // Keyboard and mouse
        controls.picked = .keys
        let editor = controls.keys
        func does(_ key: String) -> [String] { editor.rows.filter { $0.id.hasPrefix("foot.") && $0.keys.contains { $0.id == key } }.map(\.id) }
        check("the keys on foot", controls.shown == .keys && does("R") == ["foot.hit"] && does("Q").contains("foot.cover"))
        editor.give("R", to: "foot.cover")
        await wait("the key does something else, and the two have swapped") { !editor.working && does("R") == ["foot.cover"] && does("Q").contains("foot.hit") }
        check("and nobody has lost a key", !editor.rows.contains { $0.keys.isEmpty } && starter.keyChange?.own == 2)
        editor.take("R", from: "foot.cover")
        await wait("a key that does nothing") { !editor.working && does("R").isEmpty }
        editor.reset()
        await wait("all keys as at first") { !editor.working && starter.keyChange?.own == 0 && does("R") == ["foot.hit"] }
        check("every key of an action says which button of the game it presses", !editor.rows.contains { $0.button == nil })

        // The mouse. Its sliders are options like any other
        check("three sliders, all at 1×", starter.status?.options(on: "mouse").map(\.id) == ["mouse_speed", "mouse_updown", "mouse_aim"] && starter.status?.options(on: "mouse").allSatisfy { $0.shown == "1×" && $0.range?.times == true } == true)
        starter.set("mouse_aim", to: .number(0.6))
        await wait("slower while aiming") { starter.status?.option("mouse_aim")?.shown == "0.6×" && starter.status?.option("mouse_speed")?.shown == "1×" }
        check("that is no other profile", starter.status?.profile == "standard")
        check("the drawing and what can be set are never there together", !Lines(ControlsPage(), starter).texts.contains("While aiming") && Lines(ControlsPage(), starter).all.contains { $0.title == "Settings" })
        let page = Lines.controls(starter).texts
        check("the page shows it", page.contains("While aiming") && page.contains("0.6×") && page.contains("Up and down"))
        starter.set("mouse", to: .name("off"))
        await wait("the mouse is off beside the controller") { starter.status?.option("mouse_aim")?.applies == false }
        check("and its card says so", Lines.controls(starter).texts.contains { $0.hasPrefix("The mouse is off beside your controller.") })
        starter.set("mouse", to: .name("on"))
        await wait("and on again") { starter.status?.option("mouse_aim")?.applies == true }
        controls.picked = nil
        let pad = Lines.controls(starter).texts
        check("without a choice it shows the controller that is connected", controls.shown == .pad(.dualsense) && pad.contains("Sticks") && pad.contains("Triggers and vibration") && !pad.contains("While aiming"))
        controls.picked = .pad(.xbox)
        let xbox = Lines.controls(starter).texts
        check("an Xbox controller has no light and no triggers that push back", xbox.contains("Vibration") && !xbox.contains("Light") && !xbox.contains("Triggers and vibration"))
        controls.picked = .pad(.nintendo)
        let nintendo = Lines.controls(starter).texts
        check("a Nintendo one has A and B", nintendo.contains("A and B") && !nintendo.contains("Light") && !nintendo.contains("Buttons on the back"))
        let game = Lines(GamePage(), starter).texts
        check("the page Game says what is played with", game.contains("You play with") && game.contains("Change") && game.contains("DualSense"))
        controls.calibrate(.dualsense)
        controls.part = .buttons
        check("whoever goes back to the buttons calibrates no more", controls.calibration == nil && hub.moved == nil)
        try everyController(starter.status!, check: check)
    }

    /// Both parts of the page are there completely with every controller and with the keyboard, in every window that can be set, below a message of two lines and without one.
    @MainActor private static func everyController(_ status: Status, check: (String, Bool) -> Void) throws {
        let done = try JSONDecoder().decode(Shaders.self, from: Data("{\"ok\": true, \"done\": true, \"small\": false, \"running\": false, \"ready\": 9, \"total\": 12, \"text\": \"\"}".utf8))
        let status = status.but(start: .init(ok: true, reason: ""), blocked: "")
        var cut: [String] = []
        for (name, kind) in PadKind.allCases.map({ ($0.name, Optional($0)) }) + [("keyboard", nil)] {
            for part in [Controls.Part.buttons, .settings] {
                for size in sizes {
                    for (told, isThere) in [([], true), ([long, long], true), ([], false), ([long, long], false)] where isThere || kind != nil {
                        let hub = PadHub(drawn: isThere ? kind.map { [.init(id: ObjectIdentifier(NSObject.self), kind: $0, battery: 80)] } ?? [] : [])
                        let starter = Starter(status: status, shaders: done, messages: told, hub: hub)
                        (starter.page, starter.controls.picked, starter.controls.part) = (.controls, kind.map { .pad($0) } ?? .keys, part)
                        cut += tooHigh("\(name)\(isThere ? "" : " that is not connected"), \(part)\(told.isEmpty ? "" : ", below a message")", starter, size)
                    }
                }
            }
        }
        check("nobody has to scroll on the page Controls \(cut.count): \(cut.prefix(24).joined(separator: "; "))", cut.isEmpty)
    }
}
