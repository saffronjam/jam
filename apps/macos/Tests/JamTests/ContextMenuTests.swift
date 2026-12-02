import AppKit
import SwiftUI

struct ContextMenuTests {
  @MainActor static func run() throws {
    var clicked: [String] = []
    let rows = ScrollView {
      VStack(spacing: 0) {
        ForEach(["Local", "Remote"], id: \.self) { name in
          Text(name).frame(maxWidth: .infinity).frame(height: 30)
            .jamContextMenu {
              clicked.append(name)
              return NSMenu()
            }
        }
      }
    }
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 220, height: 60), styleMask: [.borderless],
      backing: .buffered, defer: false)
    let host = NSHostingView(rootView: rows)
    window.contentView = host
    host.layoutSubtreeIfNeeded()
    // AppKit window coordinates start at the bottom. Send events only to this hidden window.
    for y in [45, 15] {
      let event = NSEvent.mouseEvent(
        with: .rightMouseDown, location: CGPoint(x: 110, y: y), modifierFlags: [],
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
        context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
      NSApp.sendEvent(event)
    }
    assert(clicked == ["Local", "Remote"], "Wrong machine menus: \(clicked)")
    assert(!window.isVisible && !NSApp.isActive)
  }
}
