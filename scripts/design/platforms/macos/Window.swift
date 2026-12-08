import AppKit

extension DesignCapture {
  static func openMainWindow() {
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) {
      NSApp.setActivationPolicy(.regular)
      NSApp.activate(ignoringOtherApps: true)
      guard !started else { return }
      func open(in menu: NSMenu?) -> Bool {
        guard let menu else { return false }
        for item in menu.items {
          if item.title == "Open Design Scene" {
            menu.performActionForItem(at: menu.index(of: item))
            return true
          }
          if open(in: item.submenu) { return true }
        }
        return false
      }
      _ = open(in: NSApp.mainMenu)
      DispatchQueue.main.asyncAfter(deadline: .now() + 1) {
        if !started {
          fputs(
            "No open Jam scene. Window menu: "
              + String(describing: NSApp.windowsMenu?.items.map { $0.title }) + "\n", stderr)
          exit(1)
        }
      }
    }
  }
}
