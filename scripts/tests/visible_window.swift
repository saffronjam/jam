import CoreGraphics
import Foundation

// WindowServer publishes the first window after the app process starts.
// Its owner PID and bounds are available without Accessibility or screen capture.
let pid = Int32(CommandLine.arguments[1])!
let deadline = Date().addingTimeInterval(20)
repeat {
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
        as? [[String: Any]] ?? []
    if windows.contains(where: {
        guard $0[kCGWindowOwnerPID as String] as? Int32 == pid,
            $0[kCGWindowLayer as String] as? Int == 0,
            let bounds = $0[kCGWindowBounds as String] as? [String: CGFloat]
        else { return false }
        return bounds["Width", default: 0] >= 200 && bounds["Height", default: 0] >= 100
    }) {
        exit(0)
    }
    Thread.sleep(forTimeInterval: 0.1)
} while Date() < deadline
FileHandle.standardError.write(Data("Jam PID \(pid) did not open a window\n".utf8))
exit(1)
