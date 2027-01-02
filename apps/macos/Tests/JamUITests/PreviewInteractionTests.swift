import AppKit
import SwiftUI
import WebKit

extension TerminalSwitchTests {
  static func previewView<T: NSView>(_ type: T.Type, in root: NSView?) -> T? {
    guard let root, !root.isHidden else { return nil }
    if let match = root as? T, (match as? NSTextView)?.isFieldEditor != true { return match }
    for view in root.subviews { if let match = previewView(type, in: view) { return match } }
    return nil
  }

  // SwiftUI builds the options when AppKit starts tracking the menu.
  static func choosePreviewSize(_ label: String, in host: NSWindow?) throws {
    guard let button = previewView(NSPopUpButton.self, in: host?.contentView),
      let menu = button.menu
    else { throw PreviewFailure("No menu for " + label) }
    var selected = false
    var options: [String] = []
    RunLoop.current.perform(inModes: [.eventTracking]) {
      let popup = button.menu ?? menu
      options = popup.items.map(\.title).filter { $0.hasSuffix("%") || $0.hasSuffix(" px") }
      let index = popup.indexOfItem(withTitle: label)
      if index >= 0 {
        popup.performActionForItem(at: index)
        selected = true
      }
      popup.cancelTracking()
    }
    button.performClick(nil)
    let expected =
      label.hasSuffix("%")
      ? [25, 50, 67, 75, 90, 100, 110, 125, 150, 175, 200, 300].map { "\($0)%" }
      : (12...20).map { "\($0) px" }
    assert(options == expected)
    guard selected else { throw PreviewFailure("Missing option " + label) }
  }

  static func checkServicePreview(store: Store, window: NSWindow, pane: String, directory: URL)
    throws
  {
    let file = directory.appendingPathComponent("jam.service")
    let command = "/usr/bin/jam " + String(repeating: "--option=testing ", count: 10)
    let source = "[Service]\n# Run on startup\nExecStart=\(command)\nRestart=always"
    try source.write(to: file, atomically: true, encoding: .utf8)
    let original = store.appearancePreview
    defer { store.appearancePreview = original }
    for scheme in ["light", "dark"] {
      store.appearancePreview = (.midnight, scheme)
      store.preview(PreviewLocation(path: file.path), from: pane)
      let model = store.filePreviews[store.previewSurface!]!
      for expanded in [false, true] {
        if expanded { store.expandedPreview = model }
        let name = "service-\(scheme)-" + (expanded ? "expanded" : "drawer")
        try wait(name + " highlights section, comment, directive and value") {
          let host = expanded ? window.attachedSheet : window
          guard let text = previewView(SourceTextView.self, in: host?.contentView),
            text.string == source, text.firstLine == 1, let layout = text.layoutManager,
            text.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua])
              == (scheme == "dark" ? .darkAqua : .aqua)
          else { return false }
          let colors = ["Service", "# Run", "ExecStart", "/usr/bin"].compactMap {
            word -> NSColor? in
            let index = (source as NSString).range(of: word).location
            return layout.temporaryAttribute(
              .foregroundColor, atCharacterIndex: index, effectiveRange: nil) as? NSColor
          }
          return Set(colors).count == 4
        }
        try captureDialog(expanded ? window.attachedSheet : window, name: name)
      }
      store.expandedPreview = nil
      try wait("service closes") { window.attachedSheet == nil }
      store.closePreview()
      try wait("service drawer dismissed") {
        previewView(SourceTextView.self, in: window.contentView) == nil
      }
    }
  }

  // Inspect only this test process. SwiftUI's Back button isn't an NSButton.
  static func pressPreviewBack() throws {
    func attribute(_ item: AXUIElement, _ key: String) -> AnyObject? {
      var value: CFTypeRef?
      AXUIElementCopyAttributeValue(item, key as CFString, &value)
      return value
    }
    func backButton(_ item: AXUIElement) -> AXUIElement? {
      let role = attribute(item, kAXRoleAttribute) as? String
      if role == kAXButtonRole && attribute(item, kAXDescriptionAttribute) as? String == "Back" {
        return item
      }
      if role == "AXWebArea" { return nil }
      for child in attribute(item, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
        if let match = backButton(child) { return match }
      }
      return nil
    }
    let app = AXUIElementCreateApplication(getpid())
    var target: AXUIElement?
    try wait("linked image offers Back") {
      let windows = attribute(app, kAXWindowsAttribute) as? [AXUIElement] ?? []
      target = windows.lazy.compactMap(backButton).first
      return target != nil
    }
    guard AXUIElementPerformAction(target!, kAXPressAction as CFString) == .success else {
      throw PreviewFailure("Could not press Back")
    }
  }

  static func checkHTMLZoom(store: Store, window: NSWindow, pane: String, directory: URL) throws {
    let file = directory.appendingPathComponent("gallery.htm")
    try #"<h1>Gallery</h1><a href="pixel.png">Open image</a>"#
      .write(to: file, atomically: true, encoding: .utf8)
    store.preview(PreviewLocation(path: file.path), from: pane)
    let model = store.filePreviews[store.previewSurface!]!
    func web(in host: NSWindow?) -> WKWebView? {
      previewView(WKWebView.self, in: host?.contentView)
    }
    try wait("HTML drawer renders", timeout: 15) {
      web(in: window)?.url == PreviewMarkdown.document && web(in: window)?.isLoading == false
    }
    let drawer = web(in: window)!
    try captureDialog(window, name: "html-drawer")
    try MainActor.assumeIsolated {
      @MainActor func key(_ key: String, _ flags: NSEvent.ModifierFlags = .command) -> Bool {
        let host = window.attachedSheet ?? window
        let event = NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: flags,
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: host.windowNumber,
          context: nil, characters: key, charactersIgnoringModifiers: key, isARepeat: false,
          keyCode: 0)!
        return store.handleShortcut(event, keyWindow: host)
      }
      guard let finder = model.drawerFinder else { throw PreviewFailure("Missing HTML finder") }
      finder.selected = false
      _ = key("+")
      assert(drawer.pageZoom == 1)
      finder.selected = true
      guard key("+", [.command, .shift]) else {
        throw PreviewFailure("Focused HTML ignored Command-plus")
      }
      try wait("HTML zooms to 110%") { drawer.pageZoom == 1.1 }
      assert(key("="))
      try wait("HTML zooms to 125%") { drawer.pageZoom == 1.25 }
      assert(key("-"))
      try wait("HTML zooms out") { drawer.pageZoom == 1.1 }
      assert(key("0"))
      try wait("HTML resets to 100%") { drawer.pageZoom == 1 }
      try choosePreviewSize("125%", in: window)
      try wait("HTML menu zooms page") { drawer.pageZoom == 1.25 }
    }
    model.documentMode = .raw
    try wait("raw HTML shows text size instead of zoom") {
      previewView(NSPopUpButton.self, in: window.contentView)?.title == "15 px"
        && previewView(SourceTextView.self, in: window.contentView) != nil
    }
    model.documentMode = .formatted
    try wait("HTML zoom survives Raw") {
      web(in: window)?.pageZoom == 1.25 && web(in: window)?.isLoading == false
    }
    let restored = web(in: window)!
    var linkReady = false
    var checking = false
    try wait("restored HTML renders its image link") {
      if !checking && !linkReady {
        checking = true
        restored.evaluateJavaScript("document.querySelector('a')?.href") { value, _ in
          linkReady = (value as? String)?.hasPrefix("jam-file://preview/") == true
          checking = false
        }
      }
      return linkReady
    }
    var activated = false
    restored.evaluateJavaScript("document.querySelector('a').click()") { _, error in
      activated = error == nil
    }
    try wait("HTML link opens the image") {
      guard activated, case .image = model.drawerLinks.last?.content else { return false }
      return true
    }
    try pressPreviewBack()
    try wait("Back restores the zoomed page") {
      model.drawerLinks.isEmpty && web(in: window) === restored && restored.pageZoom == 1.25
        && previewView(NSPopUpButton.self, in: window.contentView)?.title == "125%"
    }
    store.expandedPreview = model
    try wait("expanded HTML starts at 100%") {
      web(in: window.attachedSheet)?.pageZoom == 1
        && web(in: window.attachedSheet)?.isLoading == false
        && previewView(NSPopUpButton.self, in: window.attachedSheet?.contentView)?.title == "100%"
    }
    try choosePreviewSize("150%", in: window.attachedSheet)
    try wait("sheet zooms independently") { web(in: window.attachedSheet)?.pageZoom == 1.5 }
    store.expandedPreview = nil
    try wait("drawer keeps its own zoom") {
      window.attachedSheet == nil && restored.pageZoom == 1.25
        && previewView(NSPopUpButton.self, in: window.contentView)?.title == "125%"
    }
    store.closePreview()
    try wait("HTML dismissed") { web(in: window) == nil }
  }
}
