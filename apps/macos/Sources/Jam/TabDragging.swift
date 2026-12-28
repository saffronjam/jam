import AppKit
import Combine
import SwiftUI

extension Store {
  func refreshCapabilities(force: Bool = false) {
    let endpoint = currentEndpoint
    if !force, let cached = capabilitiesByEndpoint[endpoint] {
      applyCapabilities(cached)
      return
    }
    guard capabilitiesLoading.insert(endpoint).inserted else { return }
    DispatchQueue.global().async {
      let supported = rpc("Capabilities", endpoint: endpoint)["Capabilities"] as? [String]
      DispatchQueue.main.async {
        self.capabilitiesLoading.remove(endpoint)
        if let supported { self.capabilitiesByEndpoint[endpoint] = Set(supported) }
        guard self.currentEndpoint == endpoint else { return }
        self.applyCapabilities(Set(supported ?? []))
      }
    }
  }
  private func applyCapabilities(_ supported: Set<String>) {
    let firstFocus = !canNameWorkspaces && supported.contains("workspace_names")
    if canReadGitSummary != supported.contains("git_summary") {
      canReadGitSummary = supported.contains("git_summary")
    }
    if canMoveTabs != supported.contains("move_tab") {
      canMoveTabs = supported.contains("move_tab")
    }
    if canMovePanes != supported.contains("move_pane") {
      canMovePanes = supported.contains("move_pane")
    }
    if canNameWorkspaces != supported.contains("workspace_names") {
      canNameWorkspaces = supported.contains("workspace_names")
    }
    canOrderWorkspaces = supported.contains("workspace_order")
    if firstFocus { reportFocus() }
  }
  func beginTabDrag(_ id: String) -> Bool {
    guard !busy else { return false }
    guard canMoveTabs else {
      error =
        "Tab moving requires the updated daemon. Finish active work before restarting the daemon."
      return false
    }
    tabDrag = LayoutDrag(self, id: id)
    draggingTab = id
    return true
  }
  func previewTabMove(to index: Int) {
    guard draggingTab != nil else { return }
    tabDragIndex = index  // ChipRow animates each neighbour using its Reduce Motion setting.
  }
  func cancelTabDrag() {
    tabDrag = nil
    draggingTab = nil
    tabDragIndex = nil
    focusTerminal()
  }
  func finishTabDrag() -> Bool {
    guard let id = draggingTab, let drag = tabDrag,
      let owner = projectedWorkspaces.first(where: { $0.tabs.contains { $0.id == id } }),
      let index = owner.tabs.firstIndex(where: { $0.id == id })
    else {
      cancelTabDrag()
      return false
    }
    let workspace = owner.id
    tabDrag = nil
    draggingTab = nil
    tabDragIndex = nil
    let endpoint = WorkspaceSelection.endpoint(of: id)
    guard WorkspaceSelection.endpoint(of: workspace) == endpoint else { return false }
    let accepted = submitLayout(
      ["MoveTab": ["tab": id, "workspace": workspace, "index": index]], endpoint: endpoint,
      drag: drag,
      preview: { OptimisticLayout.moveTab(id, into: workspace, at: index, in: &$0) })
    if accepted {
      select(workspace, tab: id)
      drag.recordPreview(in: self)
    }
    return accepted
  }

}

/// ChipRow positions its children with drawing offsets. Scroll to the selected
/// chip's measured interval after the document is laid out.
struct TabSelectionReveal: NSViewRepresentable, Equatable {
  let minX: CGFloat
  let maxX: CGFloat
  let viewport: CGFloat
  let document: CGFloat

  final class Anchor: NSView {
    var selection: TabSelectionReveal?
    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      if window != nil { revealAfterLayout() }
    }
    func revealAfterLayout() {
      DispatchQueue.main.async { [weak self] in
        guard let self, let selection, let scroll = enclosingScrollView else { return }
        let clip = scroll.contentView
        let visible = clip.bounds
        var left = visible.minX
        if selection.maxX > visible.maxX { left = selection.maxX - visible.width }
        if selection.minX < left { left = selection.minX }
        if abs(left - visible.minX) > 0.1 {
          let next = clip.constrainBoundsRect(visible.offsetBy(dx: left - visible.minX, dy: 0))
          clip.scroll(to: next.origin)
          scroll.reflectScrolledClipView(clip)
        }
      }
    }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
  }

  func makeNSView(context: Context) -> Anchor { Anchor() }
  func updateNSView(_ view: Anchor, context: Context) {
    if view.selection != self {
      view.selection = self
      view.revealAfterLayout()
    }
  }
}

struct DraggableTab: NSViewRepresentable {
  @Environment(\.jamTheme) private var theme
  let id: String
  let origin: String
  let title: String
  let selected: Bool
  var tint: NSColor? = nil
  var activityStatus: ActivityStatus? = nil
  var provider: String? = nil
  let editing: Bool
  var tintMenu: (() -> NSMenuItem)? = nil
  let edit: () -> Void
  let rename: (String?) -> Void
  let click: () -> Void
  let close: () -> Void
  let begin: () -> Bool
  let end: () -> Void
  let siblings: [String]
  let reorder: (Int) -> Void
  let drop: () -> Bool
  func makeNSView(context: Context) -> TabDragView { TabDragView() }
  func updateNSView(_ view: TabDragView, context: Context) {
    view.interactive = context.environment.isEnabled
    view.theme = theme
    view.selected = selected
    view.tint = tint
    view.editor?.theme = theme
    view.activityStatus = activityStatus
    view.label.stringValue = title
    view.label.textColor = selected ? .white : theme.foreground
    view.editor?.textColor = view.label.textColor
    view.icon.image =
      provider.flatMap(AgentBrand.image)
      ?? NSImage(systemSymbolName: "terminal", accessibilityDescription: nil)
    view.icon.toolTip = provider.map(AgentBrand.name)
    view.icon.contentTintColor = selected ? .white : .secondaryLabelColor
    view.setAccessibilityLabel(title)
    view.setAccessibilityValue(selected ? "Selected" : "")
    view.click = click
    view.close = close
    view.begin = begin
    view.end = end
    view.siblings = siblings
    view.reorder = reorder
    view.drop = drop
    view.tintMenu = tintMenu
    view.edit = edit
    view.bindTab(id, origin: origin)
    if editing && view.editor == nil {
      view.beginRename(rename)
    }
  }
  static func dismantleNSView(_ view: TabDragView, coordinator: ()) {
    view.dismissPendingMenu()
  }
}

final class TabDragView: NSView {
  static func preferredWidth(for title: String, showsStatus: Bool = false) -> CGFloat {
    // Measure the actual control, including NSTextField's text insets. Measuring
    // glyphs alone leaves the field too narrow and truncates even "Tab 1".
    let field = NSTextField(labelWithString: title)
    field.font = .systemFont(ofSize: 12)
    field.maximumNumberOfLines = 1
    let extra: CGFloat = showsStatus ? 14 : 0
    return min(260, max(80 + extra, ceil(field.intrinsicContentSize.width) + 40 + extra))
  }
  var tintMenu: (() -> NSMenuItem)?
  var interactive = true
  private(set) var tabID = ""
  private var pendingMenu: PassthroughSubject<NSMenu, Never>?
  var theme = JamTheme.midnight
  var selected = false
  var tint: NSColor?
  let statusIndicator = ActivityDotView()
  var activityStatus: ActivityStatus? {
    didSet {
      statusIndicator.isHidden = activityStatus == nil || editor != nil
      statusIndicator.status = activityStatus ?? .unknown
      needsLayout = true
    }
  }
  let label = NSTextField(labelWithString: "")
  let icon = NSImageView(
    image: NSImage(systemSymbolName: "terminal", accessibilityDescription: nil)!)
  var editor: InlineNameEditor?
  var edit: (() -> Void)?
  var click: (() -> Void)?
  var close: (() -> Void)?
  private var middlePressed = false
  var begin: (() -> Bool)?
  var end: (() -> Void)?
  var siblings: [String] = []
  var reorder: ((Int) -> Void)?
  var reorderSession: ReorderSession?
  weak var dragClip: NSClipView?
  var stripBounds = NSRect.zero
  var drop: (() -> Bool)?
  var ghost: DragGhost?
  private var pointerX: CGFloat = 0
  private var scrollTimer: Timer?
  private var rowY: CGFloat = 0
  var origin: NSEvent?
  var dragging = false
  var grabOffset = NSPoint.zero
  weak var previousResponder: NSResponder?
  override var acceptsFirstResponder: Bool { true }
  override var mouseDownCanMoveWindow: Bool { false }
  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
  override init(frame frameRect: NSRect) {
    super.init(frame: frameRect)
    _ = Self.toolbarMenuMonitor
    label.font = .systemFont(ofSize: 12)
    label.lineBreakMode = .byTruncatingTail
    label.isEditable = false
    label.isSelectable = false
    statusIndicator.isHidden = true
    addSubview(statusIndicator)
    addSubview(icon)
    addSubview(label)
    setAccessibilityElement(true)
    setAccessibilityRole(.button)
  }
  required init?(coder: NSCoder) { fatalError("unsupported") }
  override func layout() {
    super.layout()
    let extra: CGFloat = activityStatus == nil ? 0 : 14
    statusIndicator.frame = NSRect(x: 8, y: 9, width: 10, height: 10)
    icon.frame = NSRect(x: 10 + extra, y: 8, width: 12, height: 12)
    label.frame = NSRect(x: 28 + extra, y: 6, width: max(0, bounds.width - 36 - extra), height: 16)
    editor?.frame = editorFrame
  }
  private var editorFrame: NSRect {
    NSRect(x: 10, y: bounds.midY - 8, width: max(0, bounds.width - 20), height: 16)
  }
  override func hitTest(_ point: NSPoint) -> NSView? {
    guard interactive, bounds.contains(convert(point, from: superview)) else { return nil }
    if editor != nil { return super.hitTest(point) }
    return super.hitTest(point) == nil ? nil : self
  }
  // The tab chip keeps its identity while NewTab replaces the placeholder.
  // Rebuild an open menu only after all callbacks point to the confirmed tab.
  func bindTab(_ id: String, origin: String) {
    guard id != tabID else { return }
    let previous = tabID
    tabID = id
    guard let updates = pendingMenu else { return }
    pendingMenu = nil
    updates.send(previous == origin && interactive ? tabMenu() : NSMenu())
  }

  func dismissPendingMenu() {
    pendingMenu?.send(NSMenu())
    pendingMenu = nil
  }

  override func menu(for event: NSEvent) -> NSMenu? {
    interactive ? tabMenu() : nil
  }

  private func tabMenu() -> NSMenu {
    let menu = JamLiveMenu()
    if Store.layoutPlaceholder(tabID) {
      let updates = PassthroughSubject<NSMenu, Never>()
      pendingMenu = updates
      menu.updates = updates.receive(on: DispatchQueue.main).eraseToAnyPublisher()
    }
    menu.allowsContextMenuPlugIns = false
    menu.autoenablesItems = false
    if let edit, let close {
      menu.addItem(SidebarMenuItem(title: "Rename", action: edit))
      if let tintMenu { menu.addItem(tintMenu()) }
      menu.addItem(.separator())
      menu.addItem(SidebarMenuItem(title: "Close Tab", action: close))
      for item in menu.items where item.action != nil {
        item.isEnabled = !Store.layoutPlaceholder(tabID)
      }
    }
    return menu
  }

  override func rightMouseDown(with event: NSEvent) {
    if let menu = menu(for: event) {
      JamContextMenu.show(menu, event: event, view: self, theme: theme)
    }
  }

  // The macOS title bar intercepts secondary clicks before the tab or its name field receives them.
  private static let toolbarMenuMonitor = NSEvent.addLocalMonitorForEvents(
    matching: [.rightMouseDown, .leftMouseDown]
  ) { event in
    guard event.type == .rightMouseDown || event.modifierFlags.contains(.control),
      let window = event.window, window.attachedSheet == nil
    else { return event }
    func tab(at view: NSView) -> TabDragView? {
      guard !view.isHidden,
        view.bounds.intersection(view.visibleRect).contains(
          view.convert(event.locationInWindow, from: nil))
      else { return nil }
      if let tab = view as? TabDragView { return tab }
      for child in view.subviews.reversed() {
        if let target = tab(at: child) { return target }
      }
      return nil
    }
    for item in window.toolbar?.visibleItems ?? [] {
      if let view = item.view, let target = tab(at: view), let menu = target.menu(for: event) {
        JamContextMenu.show(menu, event: event, view: target, theme: target.theme)
        return nil
      }
    }
    return event
  }
  func beginRename(_ completion: @escaping (String?) -> Void) {
    guard editor == nil else { return }
    let field = InlineNameEditor(frame: editorFrame)
    field.theme = theme
    field.isBezeled = false
    field.drawsBackground = false
    field.focusRingType = .none
    field.textColor = label.textColor
    field.stringValue = label.stringValue
    field.setAccessibilityLabel("Tab name")
    editor = field
    label.isHidden = true
    statusIndicator.isHidden = true
    icon.isHidden = true
    field.completion = { [weak self, weak field] value in
      completion(value)
      if let name = value?.trimmingCharacters(in: .whitespacesAndNewlines), !name.isEmpty {
        self?.label.stringValue = name
      }
      field?.removeFromSuperview()
      self?.editor = nil
      self?.label.isHidden = false
      self?.statusIndicator.isHidden = self?.activityStatus == nil
      self?.icon.isHidden = false
    }
    // InlineNameEditor activates itself once it joins the window.
    addSubview(field)
  }
  override func otherMouseDown(with event: NSEvent) {
    guard event.buttonNumber == 2 else {
      super.otherMouseDown(with: event)
      return
    }
    middlePressed = !dragging
  }
  override func otherMouseUp(with event: NSEvent) {
    guard event.buttonNumber == 2 else {
      super.otherMouseUp(with: event)
      return
    }
    let shouldClose = middlePressed && bounds.contains(convert(event.locationInWindow, from: nil))
    middlePressed = false
    if shouldClose { close?() }
  }
  override func mouseDown(with event: NSEvent) {
    if event.modifierFlags.contains(.control) {
      rightMouseDown(with: event)
      return
    }
    origin = event
    dragging = false
    reorderSession = nil
    dragClip = nil
    stripBounds = .zero
  }
  override func mouseUp(with event: NSEvent) {
    guard origin != nil else { return }
    if dragging {
      if event.window === window && reorderSession != nil {
        pointerX = event.locationInWindow.x
        positionGhost()
        _ = drop?()
      }
      finishGesture()
    } else {
      if event.clickCount == 2 { edit?() } else { click?() }
    }
    if let previousResponder { window?.makeFirstResponder(previousResponder) }
    previousResponder = nil
    origin = nil
  }
  override func isAccessibilityEnabled() -> Bool { click != nil && editor == nil && !dragging }
  override func accessibilityPerformPress() -> Bool {
    guard isAccessibilityEnabled(), let click else { return false }
    click()
    return true
  }
  override func mouseDragged(with event: NSEvent) {
    guard let origin, let window else { return }
    if !dragging {
      guard
        hypot(
          event.locationInWindow.x - origin.locationInWindow.x,
          event.locationInWindow.y - origin.locationInWindow.y) >= 3,
        begin?() == true
      else { return }
      dragging = true
      NSCursor.closedHand.push()
      NotificationCenter.default.addObserver(
        self, selector: #selector(cancelGesture), name: NSWindow.didResignKeyNotification,
        object: window)
      captureReorderSession(origin: origin, window: window)
      grabOffset = convert(origin.locationInWindow, from: nil)
      rowY = convert(bounds, to: nil).minY
      previousResponder = window.firstResponder
      window.makeFirstResponder(self)
      let ghost = DragGhost(frame: bounds)
      ghost.background = theme.background
      ghost.preview.image = dragImage()
      ghost.preview.frame = ghost.bounds
      ghost.addSubview(ghost.preview)
      alphaValue = 0
      // Toolbar items live above the content view. Put the preview inside the
      // scrolling document so the clip view also clips the dragged chip.
      (dragClip?.documentView ?? superview)?.addSubview(ghost)
      ghost.preview.fadeSidebar(to: 0.75, duration: 0.12)
      self.ghost = ghost
    }
    pointerX = event.locationInWindow.x
    positionGhost()
    if scrollTimer == nil, let clip = dragClip, let document = clip.documentView,
      document.bounds.width > clip.bounds.width
    {
      let timer = Timer(timeInterval: 1.0 / 60.0, repeats: true) { [weak self] _ in
        self?.scrollAtEdge()
      }
      scrollTimer = timer
      RunLoop.main.add(timer, forMode: .common)
    }
  }
  override func keyDown(with event: NSEvent) {
    guard event.keyCode == 53, dragging else {
      super.keyDown(with: event)
      return
    }
    cancelGesture()
  }
  @objc private func cancelGesture() {
    guard dragging else { return }
    finishGesture()
    if let previousResponder { window?.makeFirstResponder(previousResponder) }
    previousResponder = nil
    origin = nil
  }
  private func finishGesture() {
    dragging = false
    NSCursor.pop()
    NotificationCenter.default.removeObserver(
      self, name: NSWindow.didResignKeyNotification, object: window)
    scrollTimer?.invalidate()
    scrollTimer = nil
    ghost?.removeFromSuperview()
    ghost = nil
    alphaValue = 0.75
    fadeSidebar(to: 1, duration: 0.18)
    end?()
  }
  override func viewWillMove(toWindow newWindow: NSWindow?) {
    if newWindow == nil && dragging {
      finishGesture()
      previousResponder = nil
      origin = nil
    }
    super.viewWillMove(toWindow: newWindow)
  }
  func captureReorderSession(origin: NSEvent, window: NSWindow) {
    guard let content = window.contentView else { return }
    dragClip = enclosingScrollView?.contentView
    let scrollOffset = dragClip?.bounds.origin.x ?? 0
    var frames: [String: NSRect] = [:]
    func collect(_ view: NSView) {
      if let tab = view as? TabDragView, siblings.contains(tab.tabID), tab.window === window {
        frames[tab.tabID] = tab.convert(tab.bounds, to: nil)
      }
      for child in view.subviews { collect(child) }
    }
    collect(content)
    // AppKit hosts toolbar items outside the window's content view.
    for item in window.toolbar?.visibleItems ?? [] {
      if let view = item.view { collect(view) }
    }
    guard let source = siblings.firstIndex(of: tabID),
      frames.count == siblings.count
    else { return }
    let rects = siblings.compactMap { frames[$0] }
    stripBounds = rects.reduce(NSRect.null) { $0.union($1) }.insetBy(dx: 0, dy: -3)
    // Use strip/document coordinates, so horizontal scrolling does not move the
    // frozen thresholds. Reordering siblings never changes these drag targets.
    reorderSession = ReorderSession(
      centers: rects.map { $0.midX + scrollOffset }, source: source,
      grabPosition: origin.locationInWindow.x + scrollOffset)
  }
  private func dragImage() -> NSImage {
    let image = NSImage(size: bounds.size)
    effectiveAppearance.performAsCurrentDrawingAppearance {
      image.lockFocus()
      let capsule = NSBezierPath(
        roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: bounds.midY, yRadius: bounds.midY)
      theme.tabFill(selected: selected, tint: tint).setFill()
      capsule.fill()
      let accent = tint ?? theme.accent
      accent.withAlphaComponent(0.18).setFill()
      capsule.fill()
      (selected ? NSColor.white : accent).withAlphaComponent(0.55).setStroke()
      capsule.stroke()
      if activityStatus != nil,
        let bitmap = statusIndicator.bitmapImageRepForCachingDisplay(in: statusIndicator.bounds)
      {
        statusIndicator.cacheDisplay(in: statusIndicator.bounds, to: bitmap)
        bitmap.draw(in: statusIndicator.frame)
      }
      if let bitmap = icon.bitmapImageRepForCachingDisplay(in: icon.bounds) {
        icon.cacheDisplay(in: icon.bounds, to: bitmap)
        bitmap.draw(in: icon.frame)
      }
      label.stringValue.draw(
        in: label.frame,
        withAttributes: [
          .font: NSFont.systemFont(ofSize: 12), .foregroundColor: label.textColor ?? .labelColor,
        ])
      image.unlockFocus()
    }
    return image
  }
  private func positionGhost() {
    guard let ghost, let host = ghost.superview else { return }
    let strip = dragClip.map { $0.convert($0.bounds, to: nil) } ?? stripBounds
    let x = max(strip.minX, min(pointerX - grabOffset.x, strip.maxX - ghost.frame.width))
    let frame = NSRect(x: x, y: rowY, width: bounds.width, height: bounds.height)
    ghost.frame = host.convert(frame, from: nil)
    if let index = reorderSession?.destination(at: pointerX + (dragClip?.bounds.origin.x ?? 0)) {
      reorder?(index)
    }
  }
  private func scrollAtEdge() {
    guard let clip = dragClip else { return }
    let viewport = clip.convert(clip.bounds, to: nil)
    let edge: CGFloat = 24
    let delta = max(0, pointerX - viewport.maxX + edge) - max(0, viewport.minX + edge - pointerX)
    guard delta != 0 else { return }
    let next = clip.constrainBoundsRect(
      clip.bounds.offsetBy(dx: max(-1, min(1, delta / edge)) * 8, dy: 0))
    guard next.origin != clip.bounds.origin else { return }
    clip.scroll(to: next.origin)
    positionGhost()
  }
}
final class DragGhost: NSView {
  let preview = NSImageView()
  var background = NSColor.windowBackgroundColor
  // Fade against the strip color so adjacent labels never show through the chip.
  override func draw(_ dirtyRect: NSRect) {
    background.setFill()
    NSBezierPath(roundedRect: bounds, xRadius: bounds.midY, yRadius: bounds.midY).fill()
  }
  override func hitTest(_ point: NSPoint) -> NSView? { nil }
}
