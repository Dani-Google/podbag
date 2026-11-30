import AppKit
import CoreGraphics
import Foundation

struct Probe: Encodable {
    let pid: Int32
    let id: Int
    let onScreen: Bool
    let x: Double
    let y: Double
    let width: Double
    let height: Double
    let canPostInput: Bool
}

let args = CommandLine.arguments
let pid = Int32(args[1])!
let app = NSRunningApplication(processIdentifier: pid)
app?.activate(options: [.activateIgnoringOtherApps])
let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
guard let info = windows.first(where: { info in
    guard (info[kCGWindowOwnerPID as String] as? Int32) == pid,
          let bounds = info[kCGWindowBounds as String] as? [String: Double] else { return false }
    return (info[kCGWindowLayer as String] as? Int) == 0 && (bounds["Width"] ?? 0) >= 240
}), let id = info[kCGWindowNumber as String] as? Int,
    let bounds = info[kCGWindowBounds as String] as? [String: Double] else {
    exit(3)
}
let canPostInput = CGPreflightPostEventAccess()
let probe = Probe(pid: pid, id: id, onScreen: true, x: bounds["X"]!, y: bounds["Y"]!,
                  width: bounds["Width"]!, height: bounds["Height"]!, canPostInput: canPostInput)
if args.count > 2 {
    guard canPostInput else { exit(4) }
    let source = CGEventSource(stateID: .hidSystemState)
    if args[2] == "click" {
        let point = CGPoint(x: probe.x + Double(args[3])!, y: probe.y + Double(args[4])!)
        for type: CGEventType in [.mouseMoved, .leftMouseDown, .leftMouseUp] {
            CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: point, mouseButton: .left)?.post(tap: .cghidEventTap)
        }
    } else if args[2] == "key" {
        let key = CGKeyCode(args[3])!
        let flags = CGEventFlags(rawValue: UInt64(args[4])!)
        for pressed in [true, false] {
            let event = CGEvent(keyboardEventSource: source, virtualKey: key, keyDown: pressed)
            event?.flags = flags
            event?.post(tap: .cghidEventTap)
        }
    }
}
print(String(data: try JSONEncoder().encode(probe), encoding: .utf8)!)
