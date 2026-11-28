import Foundation
import CoreGraphics

let pid = Int(CommandLine.arguments[1])!
for _ in 0..<90 {
    let windows = CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID) as? [[String: Any]] ?? []
    if let window = windows.first(where: { window in
        guard window[kCGWindowOwnerPID as String] as? Int == pid,
              window[kCGWindowLayer as String] as? Int == 0,
              let bounds = window[kCGWindowBounds as String] as? [String: NSNumber]
        else { return false }
        return (bounds["Width"]?.doubleValue ?? 0) > 200 && (bounds["Height"]?.doubleValue ?? 0) > 100
    }), let number = window[kCGWindowNumber as String] as? NSNumber {
        // WindowServer can report visible windows even when screen capture is restricted.
        print(CGPreflightScreenCaptureAccess() ? number.intValue : 0)
        exit(0)
    }
    Thread.sleep(forTimeInterval: 0.5)
}
fputs("No editor window was found in the WindowServer session.\n", stderr)
exit(1)
