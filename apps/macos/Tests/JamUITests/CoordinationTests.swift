import AppKit
import SwiftUI

extension TerminalSwitchTests {
  static func checkDeliveryLabels() throws {
    let source = URL(fileURLWithPath: "e2e/task-states.json")
    let cases = try JSONSerialization.jsonObject(with: Data(contentsOf: source)) as! [[String: Any]]
    let window = NSWindow(
      contentRect: NSRect(x: -3000, y: -3000, width: 480, height: 150),
      styleMask: [.titled], backing: .buffered, defer: false)
    defer { window.orderOut(nil) }
    window.orderFront(nil)
    // SwiftUI accessibility children can be virtual nodes. Query the same
    // tree exposed to an external observer, restricted to this test process.
    let application = AXUIElementCreateApplication(getpid())
    func contains(_ view: AXUIElement, _ label: String) -> Bool {
      func attribute(_ name: String) -> CFTypeRef? {
        var result: CFTypeRef?
        AXUIElementCopyAttributeValue(view, name as CFString, &result)
        return result
      }
      if attribute(kAXValueAttribute) as? String == label { return true }
      let children = attribute(kAXChildrenAttribute) as? [AXUIElement] ?? []
      return children.contains { contains($0, label) }
    }
    for item in cases {
      let label = item["label"] as! String
      let id = item["id"] as! String
      let row = NSHostingView(rootView: CoordinationTaskRow(task: item["task"] as! [String: Any]))
      window.contentView = row
      row.layoutSubtreeIfNeeded()
      try wait("Task row displays \(label)") { contains(application, label) }
      print("Passed \(id)")
    }
  }
}
