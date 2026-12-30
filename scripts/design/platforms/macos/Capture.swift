import AppKit
import ScreenCaptureKit
import SwiftUI

struct DesignError: LocalizedError {
  let message: String
  init(_ message: String) { self.message = message }
  var errorDescription: String? { message }
}

struct DesignScene: Decodable {
  let actions: [String]
  let width: Int
  let height: Int
  let theme: String
  let scheme: String
  let panels: Int
  let position: String
  let popover: Bool
  let sheet: Bool
}

@MainActor enum DesignCapture {
  static let scene: DesignScene = {
    let path = ProcessInfo.processInfo.environment["DESIGN_SCENE"]!
    return try! JSONDecoder().decode(
      DesignScene.self, from: Data(contentsOf: URL(fileURLWithPath: path)))
  }()
  static weak var owner: NSWindow?
  static var started = false
  static func value(_ key: String) -> String? {
    scene.actions.first(where: { $0.hasPrefix(key + " ") }).map {
      String($0.dropFirst(key.count + 1))
    }
  }

  static func start(_ store: Store) {
    guard !started else { return }
    started = true
    Task { @MainActor in
      do {
        try await Task.sleep(for: .milliseconds(200))
        guard #available(macOS 14.4, *),
          let window = NSApp.windows.first(where: { $0.canBecomeMain }),
          let display = window.screen, display.visibleFrame.width >= CGFloat(scene.width),
          display.visibleFrame.height >= CGFloat(scene.height), display.backingScaleFactor == 2,
          let theme = JamTheme(rawValue: scene.theme)
        else {
          throw DesignError(
            "A logged-in 2× display large enough for this case and macOS 14.4+ are required")
        }
        owner = window
        store.appearancePreview = (theme, scene.scheme)
        window.setFrame(
          NSRect(origin: .zero, size: CGSize(width: scene.width, height: scene.height)),
          display: true)
        let bounds = display.visibleFrame
        let y: CGFloat
        switch scene.position {
        case "top": y = bounds.maxY - window.frame.height
        case "bottom": y = bounds.minY
        default: y = bounds.midY - window.frame.height / 2
        }
        window.setFrameOrigin(
          NSPoint(x: (bounds.midX - window.frame.width / 2).rounded(), y: y.rounded()))
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        let activationDeadline = Date().addingTimeInterval(3)
        while !NSApp.isActive && Date() < activationDeadline {
          try await Task.sleep(for: .milliseconds(50))
        }
        guard NSApp.isActive else { throw DesignError("Lost window focus during capture") }
        store.config = .defaults
        store.capabilitiesByEndpoint[""] = [
          "worktree", "worktree_v2", "workspace_containers",
          "worktree_regroup", "coordination_models", "tab_appearance", "pane_move",
          "workspace_appearance",
        ]
        let repo = store.workspaces[0].path
        store.workspaces[0].context = RepositoryContext(
          path: repo, mainPath: repo, checkoutPath: repo, ready: true,
          repository: repo + "/.git", branch: "main", createDisabledReason: nil)
        if let n = store.workspaces.firstIndex(where: { $0.id == "worktree" }) {
          store.workspaces[n].linkedCheckout = true
          let checkout = store.workspaces[n].path
          store.workspaces[n].context = RepositoryContext(
            path: checkout, mainPath: repo, checkoutPath: checkout, ready: true,
            repository: repo + "/.git", branch: "feature/terminal-search", createDisabledReason: nil)
        }
        store.availableAgents[""] = ["claude", "codex"]
        for action in scene.actions {
          try await DesignFixtures.apply(action, store: store, window: window)
        }
        // SwiftUI transitions and child sheets must finish before reading their frames.
        try await Task.sleep(for: .milliseconds(850))
        window.contentView?.layoutSubtreeIfNeeded()
        if value("stopped") != nil || value("layout") == "mixed" {
          // Recovery and the nested split introduce new pane IDs without resizing
          // the canvas. Publish their final sizes so split buttons reflect the layout.
          guard let canvas = store.paneCanvas, let tab = store.currentTab, tab.id == canvas.tab
          else { throw DesignError("Pane canvas is unavailable") }
          let layout = PaneLayout(node: tab.root, size: canvas.size)
          store.paneSizes = Dictionary(
            uniqueKeysWithValues: layout.panes.map { ($0.id, $0.frame.size) })
          try await Task.sleep(for: .milliseconds(200))
        }
        try await waitForPreview(in: window)
        guard NSApp.isActive else { throw DesignError("Lost window focus during capture") }
        let sheets = window.sheets.filter(\.isVisible)
        guard sheets.count == (scene.sheet ? 1 : 0) else {
          throw DesignError("Expected sheet=\(scene.sheet), found \(sheets.count)")
        }
        let panels = JamContextMenu.active?.designPanels ?? []
        if scene.panels > 0 && panels.isEmpty { throw DesignError("Menu dismissed before capture") }
        guard panels.count == scene.panels,
          panels.allSatisfy({ $0.isVisible && $0.parent === window })
        else {
          throw DesignError("Expected \(scene.panels) menu panels, found \(panels.count)")
        }
        let popovers = NSApp.windows.filter {
          $0.isVisible
            && NSStringFromClass(type(of: $0)).localizedCaseInsensitiveContains("popover")
        }
        guard popovers.count == (scene.popover ? 1 : 0) else {
          throw DesignError(
            "Expected popover=\(scene.popover), found \(popovers.count); visible \(NSApp.windows.filter { $0.isVisible }.map { NSStringFromClass(type(of: $0)) })"
          )
        }
        let auth = (window.childWindows ?? []).filter {
          $0.isVisible && $0.title == "SSH Authentication"
        }
        guard auth.count == (value("ssh") == nil ? 0 : 1) else {
          throw DesignError("Missing SSH prompt")
        }
        let content = try await SCShareableContent.currentProcess
        let image = try await render(
          window, layers: sheets + panels + popovers + auth, content: content)
        let path = ProcessInfo.processInfo.environment["DESIGN_OUTPUT"]!
        try image.write(to: URL(fileURLWithPath: path), options: .atomic)
        exit(0)
      } catch {
        fputs("Design capture: \(error.localizedDescription)\n", stderr)
        exit(1)
      }
    }
  }

  @available(macOS 14.4, *)
  static func render(_ main: NSWindow, layers: [NSWindow], content: SCShareableContent) async throws
    -> Data
  {
    guard Int(main.frame.width) == scene.width, Int(main.frame.height) == scene.height,
      let own = content.windows.first(where: { $0.windowID == CGWindowID(main.windowNumber) })
    else { throw DesignError("Unexpected frame or missing Jam window") }
    for layer in layers {
      guard main.frame.contains(layer.frame),
        content.windows.contains(where: { $0.windowID == CGWindowID(layer.windowNumber) })
      else {
        throw DesignError("Missing or clipped child window at \(layer.frame) inside \(main.frame)")
      }
    }
    // ScreenCaptureKit composites attached sheets and NSPanel menus into the
    // desktop-independent parent. Capturing a child again can scale the entire
    // window family into that child's bounds.
    let config = SCStreamConfiguration()
    config.width = scene.width * 2
    config.height = scene.height * 2
    config.showsCursor = false
    config.includeChildWindows = true
    config.ignoreShadowsSingleWindow = true
    let image = try await SCScreenshotManager.captureImage(
      contentFilter: SCContentFilter(desktopIndependentWindow: own), configuration: config)
    guard let png = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
    else { throw DesignError("PNG encoding failed") }
    return png
  }

  static func view<T: NSView>(
    _ type: T.Type, in root: NSView?, matching predicate: (T) -> Bool = { _ in true }
  ) -> T? {
    if let match = root as? T, predicate(match) { return match }
    for child in root?.subviews ?? [] {
      if let match = view(type, in: child, matching: predicate) { return match }
    }
    return nil
  }

  static func menu(_ target: String, store: Store, window: NSWindow) throws {
    guard let outline = view(WorkspaceOutline.self, in: window.contentView),
      let coordinator = outline.coordinator
    else { throw DesignError("Workspace sidebar is unavailable") }

    func click(in view: NSView, rect: NSRect) throws -> NSEvent {
      let point = view.convert(NSPoint(x: rect.midX, y: rect.midY), to: nil)
      guard !rect.isEmpty, let event = NSEvent.mouseEvent(
        with: .rightMouseDown, location: point, modifierFlags: [], timestamp: 0,
        windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1)
      else { throw DesignError("Missing visible menu target: \(target)") }
      return event
    }
    func matchingAnchor(_ root: NSView?) -> (NSView, NSMenu)? {
      guard let root, !root.isHiddenOrHasHiddenAncestor else { return nil }
      if let anchor = root as? ContextMenuAnchor.Anchor,
        !anchor.visibleRect.isEmpty, let menu = anchor.items?(),
        target == "link" ? menu.item(withTitle: "Copy URL") != nil
          : menu.item(withTitle: "Restart Server…") != nil && menu.item(withTitle: "Edit Remote…") == nil
      { return (anchor, menu) }
      for child in root.subviews {
        if let match = matchingAnchor(child) { return match }
      }
      return nil
    }
    let menu: NSMenu
    let event: NSEvent
    switch target {
    case "background":
      let rect = outline.visibleRect
      let last = outline.numberOfRows == 0 ? rect.minY : outline.rect(ofRow: outline.numberOfRows - 1).maxY
      event = try click(in: outline, rect: NSRect(x: rect.midX, y: max(last + 4, rect.minY), width: 1, height: 1))
      menu = coordinator.menu(nil)
    case "machine", "link":
      guard let (anchor, items) = matchingAnchor(window.contentView) else {
        throw DesignError("Missing context menu anchor: \(target)")
      }
      event = try click(in: anchor, rect: anchor.bounds.intersection(anchor.visibleRect))
      menu = items
    case "tab":
      guard let tab = window.toolbar?.visibleItems?.compactMap({ view(TabDragView.self, in: $0.view) }).first
      else { throw DesignError("Missing tab") }
      event = try click(in: tab, rect: tab.bounds)
      guard let items = tab.menu(for: event) else { throw DesignError("Missing tab menu") }
      menu = items
    default:
      guard let item = coordinator.items.values.first(where: {
        target == "coordinator" ? $0.isCoordinator : $0.workspace?.id == target && !$0.isCoordinator
      }), outline.row(forItem: item) >= 0 else { throw DesignError("Missing sidebar row \(target)") }
      let row = outline.row(forItem: item)
      event = try click(in: outline, rect: outline.rect(ofRow: row))
      menu = coordinator.menu(item)
    }
    JamContextMenu.show(menu, event: event, view: outline, theme: store.theme)
  }
}
