import AppKit
import ScreenCaptureKit
import SwiftUI

/// The WindowGroup supplies the same native split view, title bar and event routing as Jam.
struct SidebarInteractionTests: App {
  @StateObject private var store = Store()

  var body: some Scene {
    WindowGroup {
      ServerSheetFixture(store: store).preferredColorScheme(.dark).onAppear {
        Task { @MainActor in
          do {
            try await run()
            print(
              "Sidebar passed 612 rollback checks, multi-selection, batch tint, disclosure and divider tracking."
            )
            exit(0)
          } catch {
            print("Sidebar fixture failed: \(error.localizedDescription)")
            exit(1)
          }
        }
      }
    }.defaultSize(width: 1120, height: 550).windowToolbarStyle(.unifiedCompact(showsTitle: false))
  }

  private func failure(_ message: String) -> NSError {
    NSError(domain: "Sidebar", code: 1, userInfo: [NSLocalizedDescriptionKey: message])
  }

  private func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw failure(message) }
  }

  @MainActor private func run() async throws {
    try await Task.sleep(for: .milliseconds(150))
    guard ProcessInfo.processInfo.environment["JAM_DEFAULTS_SUITE"] != nil,
      let window = NSApp.windows.first(where: { TerminalSwitchTests.findSidebar(in: $0) != nil })
    else { throw failure("Missing isolated workspace window") }
    window.setFrameOrigin(NSPoint(x: -3000, y: -3000))
    window.setContentSize(NSSize(width: 1120, height: 550))
    store.theme = .midnight
    store.filePreviews[store.previewSurface!] = FilePreview(
      reader: PreviewReader(pane: "preview-a"),
      location: PreviewLocation(path: "WorkspaceSidebar.swift"))
    for i in 0..<18 {
      var child = Workspace(
        id: "child-\(i)", name: "Worktree \(i)", path: "/tmp/worktree-\(i)", tabs: [])
      child.parent = "jam"
      child.branch = "feature-\(i)"
      child.repository = "/repo"
      store.workspaces.append(child)
    }
    try await Task.sleep(for: .milliseconds(300))
    let outline = TerminalSwitchTests.sidebar(in: window)
    // Keep the preview independent of capabilities from the empty test daemon.
    store.capabilitiesByEndpoint[""] = ["workspace_order"]
    let parent = outline.coordinator!.items[":jam"]!
    try checkRollback(outline, parent: parent)
    try checkMultiSelection(outline, parent: parent)
    try checkScrolledSelection(outline, item: parent)
    try await Task.sleep(for: .milliseconds(300))
    try await checkGrab(outline, parent: parent)
    var ancestor: NSView? = outline
    while ancestor != nil && !(ancestor is NSSplitView) { ancestor = ancestor?.superview }
    guard let split = ancestor as? NSSplitView else {
      throw failure("Workspace split view missing")
    }
    let scroll = outline.enclosingScrollView!
    let content = window.contentView!
    func hit(_ p: NSPoint) -> NSView? { content.hitTest(content.superview!.convert(p, from: nil)) }

    // Exercise the same physical seam even when the user's last saved width was different.
    split.setPosition(280, ofDividerAt: 0)
    try await Task.sleep(for: .milliseconds(150))
    for style in [NSScroller.Style.legacy, .overlay] {
      scroll.scrollerStyle = style
      // AppKit can inset the content without moving the divider.
      split.arrangedSubviews[0].additionalSafeAreaInsets.right = style == .overlay ? 8 : 0
      scroll.layoutSubtreeIfNeeded()
      for dx: CGFloat in [64, -48] {
        let row = outline.row(forItem: parent)
        let target = outline.disclosureHitRect(atRow: row)
        let wasExpanded = outline.isItemExpanded(parent)
        for x in [target.minX + 1, target.midX, target.maxX - 1] {
          let point = outline.convert(NSPoint(x: x, y: target.midY), to: nil)
          try require(
            hit(point) === outline,
            "Scrollbar intercepted the disclosure target for style \(style.rawValue) at \(x)")
        }
        let point = outline.convert(NSPoint(x: target.midX, y: target.midY), to: nil)
        window.sendEvent(Self.event(.leftMouseDown, point, window.windowNumber))
        window.sendEvent(Self.event(.leftMouseUp, point, window.windowNumber))
        try await Task.sleep(for: .milliseconds(260))
        try require(outline.isItemExpanded(parent) != wasExpanded, "Disclosure click failed")
        let before = split.arrangedSubviews[0].frame.maxX
        let seam = split.convert(
          NSPoint(x: before + split.dividerThickness / 2, y: split.bounds.midY), to: nil)
        try require(hit(seam) === split, "Native splitter did not receive the sidebar edge")
        drag(split, at: seam, by: dx, window: window)
        try await Task.sleep(for: .milliseconds(100))
        let actual = split.arrangedSubviews[0].frame.maxX
        try require(
          abs(actual - before - dx) < 2, "Divider drag moved \(actual-before) instead of \(dx)")
        let saved = JamDefaults.shared.double(forKey: "workspaceSidebarWidth")
        try require(abs(saved - actual) < 1, "Dragged sidebar to \(actual), saved \(saved)")
      }
    }

    split.setPosition(550, ofDividerAt: 0)
    try await Task.sleep(for: .milliseconds(150))
    for (width, expected) in [(800, 440), (1120, 550)] {
      window.setContentSize(NSSize(width: width, height: 550))
      try await Task.sleep(for: .milliseconds(200))
      try require(
        abs(split.bounds.width - CGFloat(width)) < 2
          && abs(split.arrangedSubviews[0].frame.width - CGFloat(expected)) < 2,
        "Window requested \(width), split \(split.bounds.width), sidebar \(split.arrangedSubviews[0].frame.width), expected \(expected)"
      )
      try require(
        abs(JamDefaults.shared.double(forKey: "workspaceSidebarWidth") - 550) < 1,
        "Window resize overwrote the preferred divider position")
    }
    split.setPosition(280, ofDividerAt: 0)
    if #available(macOS 14.4, *) {
      store.appUpgrade.managed = true
      store.appUpgrade.available = AppRelease(
        schema: 1, version: "9.0.0", protocol: "jam/test", minMacOS: "14.0", assets: [])
      try await checkTitleBar(window)
    }
  }

  @MainActor private func checkGrab(_ outline: WorkspaceOutline, parent: WorkspaceSidebar.Item)
    async throws
  {
    let source = parent.children.filter { !$0.isCoordinator }[1]
    let index = outline.row(forItem: source)
    let rect = outline.rect(ofRow: index)
    let row = outline.rowView(atRow: index, makeIfNecessary: true) as! WorkspaceRow
    let previous = (store.selected, store.tab, store.focus, store.surface)
    defer {
      store.select(previous.0, tab: previous.1, pane: previous.2, surface: previous.3)
      outline.coordinator!.update(outline)
    }
    func mouse(_ type: NSEvent.EventType, _ y: CGFloat) -> NSEvent {
      let point = outline.convert(NSPoint(x: rect.midX, y: rect.midY + y), to: nil)
      return Self.event(type, point, outline.window!.windowNumber)
    }
    outline.mouseDown(with: mouse(.leftMouseDown, 0))
    outline.mouseDragged(with: mouse(.leftMouseDragged, 2))
    try require(!row.grabbed, "Click jitter grabbed a row")
    outline.mouseDragged(with: mouse(.leftMouseDragged, 10))
    try await Task.sleep(for: .milliseconds(200))
    try require(row.grabbed && abs(row.alphaValue - 0.75) < 0.01, "Missing grab fade")
    let distance = row.layer!.affineTransform().ty
    if NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
      try require(distance == 0, "Reduce Motion translated the row")
    } else {
      try require(
        distance > 4 && distance < 8, "Missing resistance before first reorder, got \(distance)")
    }
    outline.mouseDragged(with: mouse(.leftMouseDragged, -10))
    try require(row.layer!.affineTransform().ty == -distance, "Drag did not reverse in its slot")
    try require(
      outline.row(forItem: source) == index && outline.rect(ofRow: index) == rect,
      "Feedback moved the layout before a valid drop")
    outline.mouseUp(with: mouse(.leftMouseUp, -10))
    try require(store.pendingLayoutEdits.isEmpty, "A small drag submitted a reorder")
    try await Task.sleep(for: .milliseconds(260))
    try require(
      !row.grabbed && row.alphaValue == 1 && row.layer!.affineTransform().ty == 0,
      "Release left a dimmed or displaced row")
    try require(store.workspaces.contains { $0.id == "jam" }, "Grab replaced the test layout")
  }

  @MainActor private func checkMultiSelection(
    _ outline: WorkspaceOutline, parent: WorkspaceSidebar.Item
  )
    throws
  {
    let owner = outline.coordinator!
    let children = parent.children.filter { !$0.isCoordinator }
    let previous = (store.selected, store.tab, store.focus, store.surface)
    defer {
      store.select(previous.0, tab: previous.1, pane: previous.2, surface: previous.3)
      owner.update(outline)
    }
    func click(_ item: WorkspaceSidebar.Item, _ flags: NSEvent.ModifierFlags = []) {
      let rect = outline.rect(ofRow: outline.row(forItem: item))
      let point = outline.convert(NSPoint(x: rect.midX, y: rect.midY), to: nil)
      outline.mouseDown(
        with: NSEvent.mouseEvent(
          with: .leftMouseDown, location: point, modifierFlags: flags, timestamp: 0,
          windowNumber: outline.window!.windowNumber, context: nil, eventNumber: 1, clickCount: 1,
          pressure: 1)!)
      outline.mouseUp(with: Self.event(.leftMouseUp, point, outline.window!.windowNumber))
      owner.update(outline)
    }
    click(children[2])
    click(children[0], .shift)
    try require(outline.selectedRowIndexes.count == 3, "Reverse Shift range missed a worktree")
    let menu = owner.menu(children[1])
    try require(
      menu.item(withTitle: "Close Workspaces…") != nil
        && menu.item(withTitle: "Delete Checkouts…") != nil
        && menu.item(withTitle: "Rename") == nil, "Wrong actions for three worktrees")
    let originalCapabilities = store.capabilitiesByEndpoint[""]
    let originalProviders = store.availableAgents[""]
    store.capabilitiesByEndpoint["", default: []].insert("coordination_v1")
    store.availableAgents[""] = ["codex"]
    let providers = owner.menu(children[0]).item(withTitle: "Add Coordinator")?.submenu
    try require(
      providers?.items.map(\.title) == [AgentBrand.name("codex")],
      "Worktrees should offer the shared coordinator provider")
    store.startingCoordinators.insert(children[1].workspace!.id)
    try require(
      owner.menu(children[2]).item(withTitle: "Add Coordinator") == nil,
      "A starting coordinator should exclude the action for the whole selection")
    store.startingCoordinators.remove(children[1].workspace!.id)
    store.capabilitiesByEndpoint[""] = originalCapabilities
    store.availableAgents[""] = originalProviders
    let batch = store.workspaceBatch(children.prefix(3).map { $0.workspace!.id })!
    let stale = children[1].workspace!.id
    store.workspaceRemovals[stale] = WorkspaceRemoval(action: .close(group: false))
    try require(
      owner.menu(children[0]).items.isEmpty && !store.validate(batch, for: .close),
      "Busy worktrees must invalidate the entire menu and pending confirmation")
    store.workspaceRemovals.removeValue(forKey: stale)
    store.error = ""
    let tint = menu.item(withTitle: "Tint")!.submenu!
    tint.performActionForItem(at: tint.indexOfItem(withTitle: "Orange"))
    for (index, item) in children.enumerated() {
      try require(
        (store.workspaceTintValue(item.workspace!.id) == "#EAA45D") == (index < 3),
        "Batch tint did not match the selection")
      store.localWorkspaceTints.removeValue(forKey: item.workspace!.id)
    }
    click(children[1], .control)
    click(children[2], .control)
    click(children[0], .control)
    try require(
      outline.selectedRowIndexes.count == 1 && store.selected == children[0].workspace?.id,
      "Control-click removed the last selection or left the old workspace active")
    click(parent, .control)
    let mixed = owner.menu(parent)
    try require(
      mixed.item(withTitle: "Tint") != nil
        && mixed.item(withTitle: "Close Workspaces…") == nil
        && mixed.item(withTitle: "Delete Checkouts…") == nil,
      "Mixed selection could affect an unselected checkout")
    click(parent)
    click(children.last!, .shift)
    try require(
      owner.menu(parent).item(withTitle: "Close Workspaces…") != nil,
      "A fully selected parent and its worktrees must be closable together")
    click(parent)
    try require(outline.selectedRowIndexes.count == 1, "Plain click did not reset the selection")
  }

  @MainActor private func checkRollback(_ outline: WorkspaceOutline, parent: WorkspaceSidebar.Item)
    throws
  {
    let coordinator = outline.coordinator!
    let index = store.workspaces.firstIndex { $0.id == "jam" }!
    let original = store.workspaces[index].coordinator
    for extra in [WorkspaceCoordinator(id: "test", pane: "test-agent", provider: "codex"), nil] {
      store.workspaces[index].coordinator = extra
      coordinator.update(outline)
      outline.expandItem(parent)
      let children = parent.children
      let worktrees = children.filter { !$0.isCoordinator }
      try require(
        worktrees.count == 18 && children.count == (extra == nil ? 18 : 19),
        "Missing worktree fixture or Coordinator")
      let first = outline.row(forItem: parent) + 1
      func check(_ expected: [WorkspaceSidebar.Item]) throws {
        for (i, item) in expected.enumerated() {
          try require(
            outline.item(atRow: first + i) as? WorkspaceSidebar.Item === item
              && outline.row(forItem: item) == first + i, "Outline diverged at slot \(i)")
        }
      }
      for from in worktrees.indices {
        for to in worktrees.indices where from != to {
          let source = worktrees[from]
          coordinator.previewMove(source, to: to, outline: outline)
          var expected = worktrees
          expected.insert(expected.remove(at: from), at: to)
          try check(children.filter(\.isCoordinator) + expected)
          coordinator.finishMove(commit: false, source: source, outline: outline)
          try check(children)
        }
      }
      if extra != nil {
        try require(
          outline.dropWorkspace(at: first, source: "pane") == nil,
          "Coordinator accepted a pane drop")
      }
      try require(
        outline.dropWorkspace(at: first + 1, source: "remote|pane") == nil,
        "Cross-machine drop was accepted")
    }
    store.workspaces[index].coordinator = original
    coordinator.update(outline)
  }

  @MainActor private func checkScrolledSelection(
    _ outline: WorkspaceOutline, item: WorkspaceSidebar.Item
  ) throws {
    let scroll = outline.enclosingScrollView!
    let clip = scroll.contentView
    let origin = clip.bounds.origin
    let expanded = outline.isItemExpanded(item)
    outline.expandItem(item)
    defer {
      if !expanded { outline.collapseItem(item) }
      clip.scroll(to: origin)
      scroll.reflectScrolledClipView(clip)
    }
    let index = outline.row(forItem: item)
    let frame = outline.rect(ofRow: index)
    func scrollTo(_ y: CGFloat) {
      clip.scroll(to: NSPoint(x: origin.x, y: y))
      scroll.reflectScrolledClipView(clip)
      outline.layoutSubtreeIfNeeded()
    }
    func selectedRow() throws -> WorkspaceRow {
      guard let row = outline.rowView(atRow: index, makeIfNecessary: true) as? WorkspaceRow,
        row.isSelected
      else { throw failure("Missing selected workspace row") }
      return row
    }
    // Render just the newly exposed band, as AppKit does during incremental scrolling.
    func pixels(_ row: WorkspaceRow, in band: NSRect) -> Data {
      let bitmap = CGContext(
        data: nil, width: Int(band.width), height: Int(band.height), bitsPerComponent: 8,
        bytesPerRow: Int(band.width) * 4, space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
      bitmap.clear(CGRect(origin: .zero, size: band.size))
      bitmap.translateBy(x: -band.minX, y: -band.minY)
      NSGraphicsContext.saveGraphicsState()
      NSGraphicsContext.current = NSGraphicsContext(cgContext: bitmap, flipped: row.isFlipped)
      row.drawSelection(in: band)
      NSGraphicsContext.restoreGraphicsState()
      return Data(bytes: bitmap.data!, count: bitmap.bytesPerRow * bitmap.height)
    }

    scrollTo(frame.maxY + 10)
    try require(clip.documentVisibleRect.minY >= frame.maxY, "Workspace did not scroll out of view")
    scrollTo(floor(frame.midY))
    let partial = try selectedRow()
    let band = partial.bounds.intersection(partial.convert(clip.bounds, from: clip)).integral
    try require(
      band.height > 8 && band.height < partial.bounds.height, "Expected a partially visible row")
    let scrolled = pixels(partial, in: band)
    scrollTo(frame.minY)
    let full = try selectedRow()
    try require(clip.documentVisibleRect.contains(frame), "Workspace did not fully return to view")
    let reference = pixels(full, in: band)
    try require(
      reference.contains { $0 != 0 } && scrolled == reference,
      "Scrolling repainted the exposed selection band with different corners")
  }

  private static func event(_ type: NSEvent.EventType, _ p: NSPoint, _ window: Int) -> NSEvent {
    NSEvent.mouseEvent(
      with: type, location: p, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
      windowNumber: window, context: nil, eventNumber: 1, clickCount: 1, pressure: 1)!
  }

  @MainActor private func drag(
    _ split: NSSplitView, at start: NSPoint, by dx: CGFloat, window: NSWindow
  ) {
    // The native splitter runs a tracking loop on the main thread until mouse-up.
    let number = window.windowNumber
    DispatchQueue.global().async {
      for index in 1...5 {
        Thread.sleep(forTimeInterval: 0.018)
        let point = NSPoint(x: start.x + CGFloat(min(index, 4)) * dx / 4, y: start.y)
        NSApp.postEvent(
          Self.event(index == 5 ? .leftMouseUp : .leftMouseDragged, point, number), atStart: false)
      }
    }
    split.mouseDown(with: Self.event(.leftMouseDown, start, number))
  }

  @available(macOS 14.4, *)
  @MainActor private func checkTitleBar(_ window: NSWindow) async throws {
    // WindowGroup can reapply its system backing after the Jam view attaches.
    window.backgroundColor = .windowBackgroundColor
    try await Task.sleep(for: .milliseconds(180))
    guard
      let own = try await SCShareableContent.currentProcess.windows.first(where: {
        $0.windowID == CGWindowID(window.windowNumber)
      })
    else { throw failure("WindowServer could not capture the fixture window") }
    let config = SCStreamConfiguration()
    config.width = Int(window.frame.width)
    config.height = Int(window.frame.height)
    config.ignoreShadowsSingleWindow = true
    config.showsCursor = false
    let image = try await SCScreenshotManager.captureImage(
      contentFilter: SCContentFilter(desktopIndependentWindow: own), configuration: config)
    let bitmap = NSBitmapImageRep(cgImage: image)
    // Sample clear title-bar space over the terminal and over the drawer.
    let backdrop = bitmap.colorAt(x: Int(CGFloat(bitmap.pixelsWide) * 0.82), y: 95)!
      .usingColorSpace(.sRGB)!
    for x in [0.6, 0.82] {
      let color = bitmap.colorAt(x: Int(CGFloat(bitmap.pixelsWide) * x), y: 17)!.usingColorSpace(
        .sRGB)!
      try require(
        abs(color.redComponent - backdrop.redComponent) < 0.012
          && abs(color.greenComponent - backdrop.greenComponent) < 0.012
          && abs(color.blueComponent - backdrop.blueComponent) < 0.012,
        "Composited title bar differs from the drawer surface at \(x): \(color) vs \(backdrop)")
    }
    if let dir = ProcessInfo.processInfo.environment["JAM_MODAL_PREVIEWS"] {
      try bitmap.representation(using: .png, properties: [:])?.write(
        to: URL(fileURLWithPath: dir).appendingPathComponent("drawer-composited.png"))
    }
  }
}
