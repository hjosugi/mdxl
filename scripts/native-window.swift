import Foundation
import CoreGraphics

let pid = Int(CommandLine.arguments[1])!
for _ in 0..<90 {
    let windows = CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID) as? [[String: Any]] ?? []
    if windows.contains(where: { window in
        guard window[kCGWindowOwnerPID as String] as? Int == pid,
              window[kCGWindowLayer as String] as? Int == 0,
              let bounds = window[kCGWindowBounds as String] as? [String: NSNumber]
        else { return false }
        return (bounds["Width"]?.doubleValue ?? 0) > 200 && (bounds["Height"]?.doubleValue ?? 0) > 100
    }) { exit(0) }
    Thread.sleep(forTimeInterval: 0.5)
}
fputs("No editor window was found in the WindowServer session.\n", stderr)
exit(1)
