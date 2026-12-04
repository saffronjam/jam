import AppKit
import CoreGraphics
import Darwin
import Foundation

// Read only the visible window geometry of this private bundle's accessory
// helper. Unlike XCTest's bundle lookup, process ownership is unambiguous.
let target = URL(fileURLWithPath: CommandLine.arguments[1]).resolvingSymlinksInPath().path
let helpers = Set(NSWorkspace.shared.runningApplications.compactMap { app -> Int32? in
  guard !app.isTerminated, kill(app.processIdentifier, 0) == 0,
    app.activationPolicy == .accessory,
    app.bundleURL?.resolvingSymlinksInPath().path == target
  else { return nil }
  return app.processIdentifier
})
guard let windows = CGWindowListCopyWindowInfo(
  [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]]
else { fatalError("The native dialog requires its graphical window-server session") }
let matches: [[String: Any]] = windows.compactMap { window in
  guard let pid = window[kCGWindowOwnerPID as String] as? Int32, helpers.contains(pid),
    let bounds = window[kCGWindowBounds as String] as? [String: Double],
    let x = bounds["X"], let y = bounds["Y"],
    let width = bounds["Width"], let height = bounds["Height"], width > 0, height > 0
  else { return nil }
  return ["pid": pid, "rect": ["x": x, "y": y, "width": width, "height": height]]
}
func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
  var value: CFTypeRef?
  return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
}

func buttonBounds(_ element: AXUIElement, named name: String) -> [[String: Double]] {
  if attribute(element, kAXRoleAttribute) as? String == kAXButtonRole,
    [kAXTitleAttribute, kAXDescriptionAttribute].contains(where: {
      attribute(element, $0) as? String == name
    }), attribute(element, kAXEnabledAttribute) as? Bool == true,
    let position = attribute(element, kAXPositionAttribute),
    let size = attribute(element, kAXSizeAttribute),
    CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID()
  {
    var p = CGPoint.zero
    var s = CGSize.zero
    if AXValueGetValue(position as! AXValue, .cgPoint, &p),
      AXValueGetValue(size as! AXValue, .cgSize, &s), s.width > 0, s.height > 0
    {
      return [["x": p.x, "y": p.y, "width": s.width, "height": s.height]]
    }
  }
  let children = attribute(element, kAXChildrenAttribute) as? [AXUIElement] ?? []
  return children.flatMap { buttonBounds($0, named: name) }
}

if CommandLine.arguments.count == 4 {
  let pid = Int32(CommandLine.arguments[2])!
  precondition(matches.count == 1 && matches[0]["pid"] as? Int32 == pid,
               "The visible prompt changed before its action")
  let app = AXUIElementCreateApplication(pid)
  let windows = attribute(app, kAXWindowsAttribute) as? [AXUIElement] ?? []
  let controls = windows.filter { attribute($0, kAXTitleAttribute) as? String == "SSH Authentication" }
    .flatMap { buttonBounds($0, named: CommandLine.arguments[3]) }
  FileHandle.standardOutput.write(try JSONSerialization.data(withJSONObject: controls))
} else {
  FileHandle.standardOutput.write(try JSONSerialization.data(withJSONObject: matches))
}
