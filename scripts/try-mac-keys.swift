// For scripts/try-mac.sh: presses keys as a keyboard would, and reads the text of another app.
import AppKit
let a = CommandLine.arguments
func send(_ code: Int, _ down: Bool, _ flags: CGEventFlags, change: Bool = false) {
    guard let e = CGEvent(keyboardEventSource: CGEventSource(stateID: .hidSystemState), virtualKey: CGKeyCode(code), keyDown: down) else { return }
    if change { e.type = .flagsChanged }
    e.flags = flags; e.post(tap: .cghidEventTap); usleep(40_000)
}
let mods: [String: (Int, CGEventFlags)] = ["ctrl": (59, .maskControl), "alt": (58, .maskAlternate), "cmd": (55, .maskCommand), "shift": (56, .maskShift), "fn": (63, .maskSecondaryFn)]
switch a[1] {
case "hold": // a modifier, by number, for so many seconds
    let m = mods.values.first { $0.0 == Int(a[2])! }!
    send(m.0, true, m.1, change: true); Thread.sleep(forTimeInterval: Double(a[3])!); send(m.0, false, [], change: true)
case "hold2": // two modifiers, for so many seconds
    let m = [2, 3].map { i in mods.values.first { $0.0 == Int(a[i])! }! }
    send(m[0].0, true, m[0].1, change: true); send(m[1].0, true, [m[0].1, m[1].1], change: true); Thread.sleep(forTimeInterval: Double(a[4])!)
    send(m[1].0, false, m[0].1, change: true); send(m[0].0, false, [], change: true)
case "press": // modifiers, key
    var f: CGEventFlags = []; let l = a[2].split(separator: ",").compactMap { mods[String($0)] }
    for m in l { f.insert(m.1); send(m.0, true, f, change: true) }
    send(Int(a[3])!, true, f); send(Int(a[3])!, false, f)
    for m in l.reversed() { f.remove(m.1); send(m.0, false, f, change: true) }
case "click", "drag": // the other button at x y; or the left one from x y to x y
    let n = a.dropFirst(2).map { Double($0)! }, from = CGPoint(x: n[0], y: n[1])
    func mouse(_ t: CGEventType, _ p: CGPoint, _ b: CGMouseButton) { CGEvent(mouseEventSource: CGEventSource(stateID: .hidSystemState), mouseType: t, mouseCursorPosition: p, mouseButton: b)?.post(tap: .cghidEventTap); usleep(25_000) }
    mouse(.mouseMoved, CGPoint(x: from.x + 9, y: from.y), .left); mouse(.mouseMoved, from, .left); Thread.sleep(forTimeInterval: 0.9)
    if a[1] == "click" { mouse(.rightMouseDown, from, .right); mouse(.rightMouseUp, from, .right) } else {
        mouse(.leftMouseDown, from, .left)
        for i in 1...30 { let t = Double(i) / 30; mouse(.leftMouseDragged, CGPoint(x: from.x + (n[2] - from.x) * t, y: from.y + (n[3] - from.y) * t), .left) }
        mouse(.leftMouseUp, CGPoint(x: n[2], y: n[3]), .left)
    }
case "read":
    guard AXIsProcessTrusted() else { print("not trusted"); exit(1) }
    guard let app = NSWorkspace.shared.runningApplications.first(where: { $0.localizedName == a[2] }) else { print("not running"); exit(1) }
    func get(_ e: AXUIElement, _ n: String) -> CFTypeRef? { var v: CFTypeRef?; return AXUIElementCopyAttributeValue(e, n as CFString, &v) == .success ? v : nil }
    func find(_ e: AXUIElement) -> String? {
        if get(e, "AXRole") as? String == "AXTextArea" { return get(e, "AXValue") as? String }
        for c in get(e, "AXChildren") as? [AXUIElement] ?? [] { if let t = find(c) { return t } }
        return nil
    }
    print(find(AXUIElementCreateApplication(app.processIdentifier)) ?? "no text")
case "menu": print(NSWorkspace.shared.menuBarOwningApplication?.localizedName ?? "nothing")
case "front": print(NSWorkspace.shared.frontmostApplication?.localizedName ?? "nothing")
default: print("?")
}
