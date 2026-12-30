// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
// The controllers that are connected right now, by Apple's GameController: which ones, what the fingers do on them, and the few things that can be tried on them at once.
// It only listens while the page Controls is open and this app is in front. The game never notices anything of it: that hears its controller by itself.
import CoreHaptics
import GameController
import SwiftUI

@MainActor @Observable
final class PadHub {
    struct Pad: Identifiable, Equatable {
        let id: ObjectIdentifier, kind: PadKind
        var battery: Int?                   // percent, nil: it does not say so
        var charging = false
    }

    private(set) var pads: [Pad] = []
    private(set) var reading = PadReading()             // of the one that is shown
    private(set) var paddles: Set<Int> = []             // on its back, 1 to 4
    private(set) var newest: PadKind?                   // the one that was connected last
    private(set) var turned: Turned?                    // macOS makes this stick of it the D-pad
    private(set) var feeling: Feel?                     // what is being tried right now
    enum Feel { case triggers, vibration }
    enum Turned: String { case left, right }

    @ObservationIgnored private var devices: [ObjectIdentifier: GCController] = [:]
    @ObservationIgnored private var watch: [NSObjectProtocol] = []
    @ObservationIgnored private var shown: PadKind?
    @ObservationIgnored private var thumb = Thumb()
    @ObservationIgnored private var own = OwnStick()
    @ObservationIgnored private var ending: Task<Void, Never>?
    @ObservationIgnored private var end: (@MainActor () -> Void)?           // takes back what is being tried
    @ObservationIgnored private var engine: CHHapticEngine?
    @ObservationIgnored private var freed = false           // the triggers, once after this app has begun
    @ObservationIgnored private(set) var isBehind = false   // another app is in front, and only that one hears the controller
    @ObservationIgnored private var lights: [ObjectIdentifier: GCColor] = [:]       // as they were before a colour was tried here
    @ObservationIgnored private(set) var tried: [PadKind: [Double]] = [:]           // and the colour that is on it now
    @ObservationIgnored var pressed: ((PadSpot) -> Void)?       // for whoever waits for a button
    @ObservationIgnored var moved: ((PadReading) -> Void)?      // and for whoever looks at the sticks
    @ObservationIgnored var changed: ((PadKind?) -> Void)?      // others are connected now, and this kind has just come. nil: one has gone

    let drawn: Bool

    init() { drawn = false }
    /// For pictures (pruefen/Picture.swift) and tests: nothing is connected, and nothing listens
    init(drawn pads: [Pad], reading: PadReading = PadReading(), turned: Turned? = nil) { (drawn, self.pads, self.reading, newest, self.turned) = (true, pads, reading, pads.last?.kind, turned) }

    func pad(_ kind: PadKind) -> Pad? { pads.last { $0.kind == kind } }

    /// Once, when the app opens. Controllers that are there already are announced as if they had just come.
    func begin() {
        guard watch.isEmpty else { return }
        for name in [Notification.Name.GCControllerDidConnect, .GCControllerDidDisconnect] {
            watch.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in MainActor.assumeIsolated { self?.look() } })
        }
        endWithTheApp()
        look()
    }

    /// Another app comes to the front, mostly the game, or this one ends: nothing that is being tried stays on the controller. This one does not hear then when a button is let
    /// go of, so none counts as pressed.
    func endWithTheApp() {
        func when(_ name: Notification.Name, _ what: @escaping @MainActor (PadHub) -> Void) {
            watch.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) { [weak self] _ in MainActor.assumeIsolated { if let self { what(self) } } })
        }
        when(NSApplication.willResignActiveNotification) {
            $0.letGo()
            ($0.reading, $0.paddles, $0.isBehind) = (PadReading(), [], true)
        }
        when(NSApplication.didBecomeActiveNotification) {
            $0.isBehind = false
            $0.listen(to: $0.shown)
        }
        when(NSApplication.willTerminateNotification) {
            guard $0.feeling != nil else { return }
            $0.letGo()
            Thread.sleep(forTimeInterval: 0.1)          // macOS passes it on to the controller, and needs a moment for that
        }
    }

    private func look() {
        let now = GCController.controllers().filter { $0.extendedGamepad != nil }
        devices = Dictionary(now.map { (ObjectIdentifier($0), $0) }) { $1 }
        lights = lights.filter { devices[$0.key] != nil }
        take(now.map(Self.described))
    }

    private static func described(_ controller: GCController) -> Pad {
        Pad(id: ObjectIdentifier(controller), kind: kind(of: controller), battery: controller.battery.map { Int(($0.batteryLevel * 100).rounded()) }, charging: controller.battery?.batteryState == .charging)
    }

    /// These are connected now. A test says so too, it has no controller.
    func take(_ now: [Pad]) {
        let before = Set(pads.map(\.id)), new = now.last { !before.contains($0.id) }?.kind
        if !before.isSubset(of: now.map(\.id)) { letGo() }
        pads = now
        newest = new ?? newest.flatMap { pad($0)?.kind } ?? now.last?.kind
        listen(to: shown)
        changed?(new)
    }

    /// The same questions in the same order as in dualsense.m (ds_kind_of): the game goes by the settings for what that says.
    static func kind(of controller: GCController) -> PadKind {
        switch controller.extendedGamepad {
        case is GCDualSenseGamepad: .dualsense
        case is GCDualShockGamepad: .dualshock4
        case is GCXboxGamepad: .xbox
        default: kind(controller.productCategory)
        }
    }

    static func kind(_ category: String) -> PadKind {
        let category = category.lowercased()
        for (word, kind) in [("dualsense", PadKind.dualsense), ("dualshock", .dualshock4), ("xbox", .xbox)] where category.hasPrefix(word) { return kind }
        return ["nintendo", "switch", "joy-con", "joycon"].contains { category.contains($0) } ? .nintendo : .other
    }

    // MARK: What the fingers do

    /// Hears only the one that is on the page. nil: none, the page is closed.
    func listen(to kind: PadKind?) {
        if kind != shown { letGo() }
        shown = kind
        guard !drawn else { return }
        for device in devices.values { device.extendedGamepad?.valueChangedHandler = nil }
        (reading, paddles, turned, thumb, own) = (PadReading(), [], nil, Thumb(), OwnStick())
        guard let kind, let pad = pad(kind), let device = devices[pad.id], let gamepad = device.extendedGamepad else { return }
        pads = pads.map { $0.id == pad.id ? Self.described(device) : $0 }         // how full its battery is now
        if !freed, feeling == nil, NSApplication.shared.isActive, let gamepad = gamepad as? GCDualSenseGamepad {       // should this app have crashed while they were being tried
            freed = true
            Self.free(gamepad)
        }
        gamepad.valueChangedHandler = { [weak self] gamepad, _ in
            MainActor.assumeIsolated { if let self { self.heard(self.read(gamepad), paddles: Self.paddles(gamepad)) } }
        }
        reading = read(gamepad)
    }

    func heard(_ now: PadReading, paddles: Set<Int> = []) {
        let new = now.pressed.subtracting(reading.pressed), behind = paddles.subtracting(self.paddles)
        (reading, self.paddles) = (now, paddles)
        moved?(now)
        if let button = PadButton.allCases.first(where: new.contains) { pressed?(.button(button)) } else if let paddle = behind.min() { pressed?(.paddle(paddle)) }
    }

    func hasPaddles(_ kind: PadKind) -> Bool { pad(kind).map { devices[$0.id]?.extendedGamepad?.buttons[GCInputXboxPaddleOne] != nil } ?? false }

    private static func paddles(_ g: GCExtendedGamepad) -> Set<Int> {
        Set([GCInputXboxPaddleOne, GCInputXboxPaddleTwo, GCInputXboxPaddleThree, GCInputXboxPaddleFour].enumerated().filter { g.buttons[$0.element]?.isPressed == true }.map { $0.offset + 1 })
    }

    private func read(_ g: GCExtendedGamepad) -> PadReading {
        var now = PadReading()
        let sony = (g as? GCDualSenseGamepad)?.touchpadButton ?? (g as? GCDualShockGamepad)?.touchpadButton
        let buttons: [(PadButton, GCControllerButtonInput?)] = [
            (.south, g.buttonA), (.east, g.buttonB), (.west, g.buttonX), (.north, g.buttonY), (.l1, g.leftShoulder), (.r1, g.rightShoulder), (.l3, g.leftThumbstickButton),
            (.r3, g.rightThumbstickButton), (.up, g.dpad.up), (.down, g.dpad.down), (.left, g.dpad.left), (.right, g.dpad.right), (.create, g.buttonOptions), (.options, g.buttonMenu),
            (.touchpad, sony), (.share, g.buttons[GCInputButtonShare])]
        now.pressed = Set(buttons.filter { $0.1?.isPressed == true }.map(\.0))
        (now.l2, now.r2) = (Double(g.leftTrigger.value), Double(g.rightTrigger.value))
        if now.l2 > 0.5 { now.pressed.insert(.l2) }
        if now.r2 > 0.5 { now.pressed.insert(.r2) }
        now.left = CGPoint(x: Double(g.leftThumbstick.xAxis.value), y: Double(g.leftThumbstick.yAxis.value))
        now.right = CGPoint(x: Double(g.rightThumbstick.xAxis.value), y: Double(g.rightThumbstick.yAxis.value))

        func lands(_ what: String, _ place: String) -> Bool { g.mappedElementAlias(forPhysicalInputName: what) == place }
        func sides(_ pad: GCControllerDirectionPad) -> [Double] { [pad.up, pad.down, pad.left, pad.right].map { Double($0.value) } }
        let new: Turned? = !g.hasRemappedElements ? nil : lands(GCInputLeftThumbstick, GCInputDirectionPad) ? .left : lands(GCInputRightThumbstick, GCInputDirectionPad) ? .right : nil
        if own.of != new { own = OwnStick(of: new) }
        if let new, !lands(new == .left ? GCInputRightThumbstick : GCInputLeftThumbstick, new == .left ? GCInputLeftThumbstick : GCInputRightThumbstick) { own.says(new == .left ? now.left : now.right) }
        let really = own.goesOn ? nil : new
        if really != turned { turned = really }
        if let new = really {
            let changed = lands(GCInputDirectionPad, new == .left ? GCInputLeftThumbstick : GCInputRightThumbstick)
            now.putRight(new, of: sides(g.dpad), dpad: lands(GCInputDirectionPad, GCInputDirectionPad) ? nil : changed ? sides(new == .left ? g.leftThumbstick : g.rightThumbstick) : [], thumb: &thumb)
        }
        return now
    }

    // MARK: To try

    /// The same as in the game: a point to push past on the right one, as when shooting, and a brake that pushes back on the left one. It goes by itself.
    func feel(triggers strength: Int, on kind: PadKind) {
        guard let pad = pad(kind), let gamepad = devices[pad.id]?.extendedGamepad as? GCDualSenseGamepad else { return }
        letGo()
        let force = Self.force(strength)
        gamepad.rightTrigger.setModeWeaponWithStartPosition(0.45, endPosition: 0.7, resistiveStrength: force)
        gamepad.leftTrigger.setModeFeedbackWithStartPosition(0.6, resistiveStrength: force)
        feels(.triggers) { Self.free(gamepad) }
    }

    /// 100 is as hard as the game asks for, and that is not all the controller can do: with a pistol in the hand it is 2 of 8 steps, and seldom more than 3.
    static func force(_ strength: Int) -> Float { Float(min(100, max(0, strength))) / 100 * 3 / 8 }

    private static func free(_ gamepad: GCDualSenseGamepad) {
        gamepad.rightTrigger.setModeOff()
        gamepad.leftTrigger.setModeOff()
    }

    func feel(vibration strength: Int, on kind: PadKind) {
        guard let pad = pad(kind), let engine = devices[pad.id]?.haptics?.createEngine(withLocality: .default) else { return }
        letGo()
        let force = CHHapticEventParameter(parameterID: .hapticIntensity, value: Float(min(100, max(0, strength))) / 100)
        guard (try? engine.start()) != nil, let pattern = try? CHHapticPattern(events: [CHHapticEvent(eventType: .hapticContinuous, parameters: [force], relativeTime: 0, duration: 0.6)], parameters: []),
              (try? engine.makePlayer(with: pattern).start(atTime: CHHapticTimeImmediate)) != nil else { return }
        self.engine = engine                // without anybody who keeps it, it ends at once
        feels(.vibration, for: .seconds(1)) { engine.stop() }
    }

    /// It goes by itself, and before that whenever something else is tried, the page is closed, the controller or this app goes: nothing ever stays on.
    func feels(_ what: Feel, for time: Duration = .seconds(4), then end: @escaping @MainActor () -> Void) {
        letGo()
        (feeling, self.end) = (what, end)
        ending = Task {
            try? await Task.sleep(for: time)
            if !Task.isCancelled { letGo() }
        }
    }

    func letGo() {
        ending?.cancel()
        let end = end
        (feeling, self.end, ending) = (nil, nil, nil)
        end?()
    }

    /// nil: as it was before somebody tried a colour here
    func shine(_ rgb: (Double, Double, Double)?, on kind: PadKind) {
        tried[kind] = rgb.map { [$0.0, $0.1, $0.2] }
        guard let pad = pad(kind), let light = devices[pad.id]?.light else { return }
        if let rgb {
            if lights[pad.id] == nil { lights[pad.id] = light.color }
            light.color = GCColor(red: Float(rgb.0), green: Float(rgb.1), blue: Float(rgb.2))
        } else if let before = lights.removeValue(forKey: pad.id) { light.color = before }
    }
}

// MARK: A stick that macOS makes the D-pad

/// System Settings, Game Controllers: a stick can act as the D-pad there, for every game at once. In the game it stays a stick, and so it does here. The same as in dualsense.m
/// (ds_sticks_stay), and there is why.
struct Thumb {
    enum Place { case off, stick, dpad }
    private(set) var place = Place.off

    /// Up, down, left and right of what both of them move. The D-pad gives all or nothing there and a stick everything in between. What the thumb has begun with counts until it lets go.
    mutating func goes(_ sides: [Double]) {
        let far = sides.filter { $0 >= 0.1 }
        if far.isEmpty { place = .off } else if far.contains(where: { $0 < 1 }) { place = .stick } else if place == .off { place = .dpad }
    }
}

/// What the stick itself says while macOS has it on the D-pad: nothing new, or all or nothing where the D-pad is on it. If it goes on like a stick, macOS says that of it and does not do it.
struct OwnStick {
    private(set) var of: PadHub.Turned?
    private var last: CGPoint?, moves = 0
    init(of stick: PadHub.Turned? = nil) { of = stick }
    var goesOn: Bool { moves > 3 }

    mutating func says(_ at: CGPoint) {
        guard !goesOn, at != last else { return }
        // 0.7071: a corner of the D-pad, on the circle
        let between = [at.x, at.y].contains { abs($0) > 0.1 && abs($0) < 0.99 && abs(abs($0) - 0.7071) > 0.01 }
        if last != nil, between { moves += 1 }
        last = at
    }
}

extension PadReading {
    /// `sides`: what is on the D-pad. `dpad`: where the D-pad itself is now, nil: still there as well, empty: nowhere here
    mutating func putRight(_ stick: PadHub.Turned, of sides: [Double], dpad: [Double]?, thumb: inout Thumb) {
        if dpad == nil { thumb.goes(sides) }
        let isDpad = dpad == nil && thumb.place == .dpad, own = isDpad ? sides : dpad ?? [], moved = isDpad ? [0, 0, 0, 0] : sides
        let all: [PadButton] = [.up, .down, .left, .right]
        pressed.subtract(all)
        pressed.formUnion(zip(all, own).filter { $0.1 > 0.5 }.map(\.0))
        let at = CGPoint(x: moved[3] - moved[2], y: moved[0] - moved[1])
        if stick == .left { left = at } else { right = at }
    }
}
