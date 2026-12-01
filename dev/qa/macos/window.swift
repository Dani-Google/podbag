import AppKit
import CoreGraphics
import Foundation
import Vision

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
if args[1] == "ocr" {
    struct TextBlock: Encodable {
        let text: String
        let x: Double
        let y: Double
        let width: Double
        let height: Double
    }
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.recognitionLanguages = ["en-US"]
    let handler = VNImageRequestHandler(url: URL(fileURLWithPath: args[2]), options: [:])
    try handler.perform([request])
    let blocks = (request.results ?? []).compactMap { observation -> TextBlock? in
        guard let text = observation.topCandidates(1).first else { return nil }
        let rect: CGRect
        if args.count > 3 {
            guard let range = text.string.range(of: args[3], options: [.caseInsensitive]),
                  let match = try? text.boundingBox(for: range) else { return nil }
            rect = match.boundingBox
        } else {
            rect = observation.boundingBox
        }
        return TextBlock(text: text.string, x: Double(rect.minX), y: 1 - Double(rect.maxY),
                         width: Double(rect.width), height: Double(rect.height))
    }
    print(String(data: try JSONEncoder().encode(blocks), encoding: .utf8)!)
    exit(0)
}
let pid = Int32(args[1])!
let app = NSRunningApplication(processIdentifier: pid)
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
    guard let app = app else { exit(3) }
    if !app.isActive {
        app.activate(options: [.activateIgnoringOtherApps])
        let deadline = Date().addingTimeInterval(3)
        while !app.isActive && Date() < deadline {
            RunLoop.current.run(until: Date().addingTimeInterval(0.05))
        }
        guard app.isActive else {
            FileHandle.standardError.write(Data("Podbag did not receive keyboard focus\n".utf8))
            exit(5)
        }
    }
    let source = CGEventSource(stateID: .hidSystemState)
    func sendKey(_ key: CGKeyCode, _ flags: CGEventFlags) {
        for pressed in [true, false] {
            let event = CGEvent(keyboardEventSource: source, virtualKey: key, keyDown: pressed)
            event?.flags = flags
            event?.post(tap: .cghidEventTap)
            if pressed { Thread.sleep(forTimeInterval: 0.06) }
        }
    }
    if args[2] == "click" {
        let point = CGPoint(x: probe.x + Double(args[3])!, y: probe.y + Double(args[4])!)
        for type: CGEventType in [.mouseMoved, .leftMouseDown, .leftMouseUp] {
            CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: point, mouseButton: .left)?.post(tap: .cghidEventTap)
            Thread.sleep(forTimeInterval: 0.06)
        }
    } else if args[2] == "key" {
        let key = CGKeyCode(args[3])!
        let flags = CGEventFlags(rawValue: UInt64(args[4])!)
        sendKey(key, flags)
    } else if args[2] == "paste" {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(args[3], forType: .string)
        sendKey(9, .maskCommand)
    }
}
print(String(data: try JSONEncoder().encode(probe), encoding: .utf8)!)
