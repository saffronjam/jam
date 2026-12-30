import AppKit
import SwiftUI

struct PaneDragHandle: NSViewRepresentable {
  let pane: String
  let store: Store
  func makeNSView(context: Context) -> PaneHeaderDragView { PaneHeaderDragView() }
  func updateNSView(_ view: PaneHeaderDragView, context: Context) {
    view.begin = { [weak view, weak store] event in
      guard let store, let window = view?.window else { return }
      store.paneDragController.begin(pane: pane, event: event, window: window)
    }
  }
}
final class PaneHeaderDragView: NSView {
  var begin: ((NSEvent) -> Void)?
  override func mouseDown(with event: NSEvent) { begin?(event) }
  override func resetCursorRects() { addCursorRect(bounds, cursor: .openHand) }
}
struct PaneDropSurface: NSViewRepresentable {
  let pane: String
  let preview: String
  func makeNSView(context: Context) -> PaneDropView { PaneDropView() }
  func updateNSView(_ view: PaneDropView, context: Context) {
    view.pane = pane
    view.preview = preview
  }
}
final class PaneDropView: NSView {
  var pane = ""
  var preview = ""
  override func hitTest(_ point: NSPoint) -> NSView? { nil }
}
struct EmptyPaneDropSurface: NSViewRepresentable {
  let tab: String
  func makeNSView(context: Context) -> EmptyPaneDropView { EmptyPaneDropView() }
  func updateNSView(_ view: EmptyPaneDropView, context: Context) { view.tab = tab }
}
final class EmptyPaneDropView: NSView {
  var tab = ""
  override func hitTest(_ point: NSPoint) -> NSView? { nil }
}
final class FloatingPanePreview: NSView {
  var theme = JamTheme.midnight
  var title = ""
  var text = ""
  override var isFlipped: Bool { true }
  override func hitTest(_ point: NSPoint) -> NSView? { nil }
  override func draw(_ dirtyRect: NSRect) {
    let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 1, dy: 1), xRadius: 10, yRadius: 10)
    theme.menuBackground.withAlphaComponent(0.96).setFill()
    path.fill()
    theme.accent.withAlphaComponent(0.8).setStroke()
    path.lineWidth = 1
    path.stroke()
    let clip = NSBezierPath(rect: bounds.insetBy(dx: 12, dy: 10))
    clip.addClip()
    (title as NSString).draw(
      in: NSRect(x: 12, y: 10, width: bounds.width - 24, height: 20),
      withAttributes: [
        .font: NSFont.systemFont(ofSize: 11, weight: .semibold), .foregroundColor: theme.foreground,
      ])
    (text as NSString).draw(
      in: NSRect(x: 12, y: 38, width: bounds.width - 24, height: bounds.height - 48),
      withAttributes: [
        .font: NSFont.monospacedSystemFont(ofSize: 10, weight: .regular),
        .foregroundColor: theme.foreground.withAlphaComponent(0.85),
      ])
  }
}
final class PaneSnapView: NSView {
  var accent = NSColor.controlAccentColor
  override func hitTest(_ point: NSPoint) -> NSView? { nil }
  override func draw(_ dirtyRect: NSRect) {
    let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 2, dy: 2), xRadius: 8, yRadius: 8)
    accent.withAlphaComponent(0.18).setFill()
    path.fill()
    accent.withAlphaComponent(0.8).setStroke()
    path.lineWidth = 2
    path.stroke()
  }
}

/// Keep temporary AppKit drag views outside SwiftUI's own managed subviews.
struct PaneDragLayer: NSViewRepresentable {
  let controller: PaneDragController
  func makeNSView(context: Context) -> NSView { NSView() }
  func updateNSView(_ view: NSView, context: Context) { controller.layer = view }
}

final class PaneDragController {
  weak var layer: NSView?
  private struct Target {
    weak var view: NSView?
  }

  private var targets: [Target] = []

  weak var store: Store?
  weak var window: NSWindow?
  var source: String?
  var origin = NSPoint.zero
  var drag: LayoutDrag?
  var started = false
  var monitor: Any?
  var observer: Any?
  var destination: [String: Any]?
  private var previewSurface: String?
  private var previewDestination: PreviewDock?
  var overlay: PaneSnapView?
  var ghost: FloatingPanePreview?
  var ghostOffset = NSPoint.zero
  var lastPoint = NSPoint.zero
  var hoverID: String?
  var hoverWork: DispatchWorkItem?
  init(store: Store) { self.store = store }
  func begin(pane: String, event: NSEvent, window: NSWindow) {
    guard let store, !store.busy, store.panes[pane]?.agentRole != "coordinator" else { return }
    cleanup(restore: false)
    self.window = window
    source = pane
    origin = event.locationInWindow
    if pane == PreviewDock.pane {
      previewSurface = store.previewSurface
    } else {
      drag = LayoutDrag(store, id: pane)
      store.focus = pane
      store.focusTerminal()
    }
    monitor = NSEvent.addLocalMonitorForEvents(matching: [
      .leftMouseDragged, .leftMouseUp, .keyDown,
    ]) { [weak self] event in
      guard let self else { return event }
      return self.handle(event)
    }
    observer = NotificationCenter.default.addObserver(
      forName: NSWindow.didResignKeyNotification, object: window, queue: .main
    ) { [weak self] _ in
      self?.cleanup(restore: true)
    }
  }
  func handle(_ event: NSEvent) -> NSEvent? {
    guard let store, let source else { return event }
    if event.type == .keyDown {
      if event.keyCode == 53 {
        cleanup(restore: true)
        return nil
      }
      return started ? nil : event
    }
    if event.type == .leftMouseUp {
      let wasStarted = started
      if event.window === window { update(event.locationInWindow) } else { destination = nil }
      if source != PreviewDock.pane, wasStarted, event.window === window,
        let previewDestination, let tab = store.currentTab, let file = store.filePreviews[tab.id],
        let drag
      {
        if let target = destination {
          let previous = store.previewDocks[tab.id]
          store.movePane(
            source, destination: target, drag: drag,
            onSuccess: { [weak store, weak file] in
              guard let store, let file, store.filePreviews[tab.id] === file,
                store.previewDocks[tab.id] == previous
              else { return }
              store.previewDocks[tab.id] = previewDestination
            },
            completion: { [weak self] in self?.cleanup(restore: false) })
        } else {
          store.previewDocks[tab.id] = previewDestination
          cleanup(restore: false)
        }
        return nil
      }
      if source == PreviewDock.pane {
        if wasStarted, event.window === window, let previewSurface,
          store.previewSurface == previewSurface, store.filePreviews[previewSurface] != nil,
          let previewDestination
        {
          store.previewDocks[previewSurface] = previewDestination
        }
        cleanup(restore: false)
        return wasStarted ? nil : event
      }
      let target = destination
      if wasStarted, let target, let drag {
        stopTracking()
        overlay?.removeFromSuperview()
        overlay = nil
        store.movePane(source, destination: target, drag: drag) { [weak self] in
          self?.cleanup(restore: false)
        }
      } else {
        cleanup(restore: true)
      }
      return wasStarted ? nil : event
    }
    guard event.window === window else { return event }
    if !started {
      guard hypot(event.locationInWindow.x - origin.x, event.locationInWindow.y - origin.y) >= 4
      else { return event }
      guard source == PreviewDock.pane || store.canMovePanes else {
        store.error = "Moving panes requires the updated daemon. Existing shells are still running."
        cleanup(restore: false)
        return nil
      }
      started = true
      makeGhost(source: source, point: event.locationInWindow)
      store.dragGridSizes = Dictionary(
        uniqueKeysWithValues: store.visiblePaneIDs.compactMap { id in
          store.terminalViews.existing(id)?.desiredSize.map { (id, $0) }
        })
      store.draggingPane = source
      store.liftedPane = source
      lastPoint = event.locationInWindow
      let overlay = PaneSnapView(frame: .zero)
      overlay.accent = store.theme.accent
      layer?.addSubview(overlay)
      self.overlay = overlay
      if let ghost {
        layer?.addSubview(ghost)
      }
    }
    NSCursor.closedHand.set()
    update(event.locationInWindow)
    return nil
  }
  func update(_ point: NSPoint) {
    guard let store, let content = layer, let root = window?.contentView, let source else { return }
    lastPoint = point
    let cursor = content.convert(point, from: nil)
    ghost?.setFrameOrigin(NSPoint(x: cursor.x - ghostOffset.x, y: cursor.y - ghostOffset.y))
    destination = nil
    previewDestination = nil
    overlay?.isHidden = true
    func targetAtPoint() -> NSView? {
      targets.lazy.compactMap(\.view).first { view in
        view.window === self.window && !view.isHiddenOrHasHiddenAncestor
          && view.convert(view.visibleRect.intersection(view.bounds), to: nil).contains(point)
      }
    }
    var hit = targetAtPoint()
    if hit == nil {
      targets.removeAll(keepingCapacity: true)
      func collect(_ view: NSView) {
        guard !view.isHiddenOrHasHiddenAncestor else { return }
        if let pane = view as? PaneDropView, pane.pane == source { return }
        if view is PaneDropView || view is EmptyPaneDropView || view is TabDragView
          || view is WorkspaceOutline
        {
          targets.append(Target(view: view))
        }
        for child in view.subviews { collect(child) }
      }
      collect(root)
      hit = targetAtPoint()
    }
    var hover: (String, () -> Void)?
    if let pane = hit as? PaneDropView, pane.pane != source {
      let rect = pane.convert(pane.bounds, to: content)
      let local = pane.convert(point, from: nil)
      let x = local.x / max(1, pane.bounds.width)
      let y =
        pane.isFlipped
        ? local.y / max(1, pane.bounds.height) : 1 - local.y / max(1, pane.bounds.height)
      let edges: [(String, CGFloat)] = [
        ("Left", x), ("Right", 1 - x), ("Above", y), ("Below", 1 - y),
      ]
      let edge = edges.min { $0.1 < $1.1 }!
      let placement = edge.0
      let vertical = placement == "Above" || placement == "Below"
      let before = placement == "Left" || placement == "Above"
      var zone = rect
      if source == PreviewDock.pane {
        let canvas = targets.compactMap { target -> NSRect? in
          guard let view = target.view as? PaneDropView, view.window === window,
            !view.isHiddenOrHasHiddenAncestor, view.pane != PreviewDock.pane
          else { return nil }
          return view.convert(view.bounds, to: content)
        }.reduce(NSRect.null) { $0.union($1) }
        let edge = !canvas.insetBy(dx: 10, dy: 10).contains(cursor)
        if edge { zone = canvas }
        var dock = PreviewDock(target: edge ? nil : pane.pane, vertical: vertical, before: before)
        if let previewSurface, let previous = store.previewDocks[previewSurface],
          previous.target == dock.target, previous.placement == placement
        {
          dock.fraction = previous.fraction
        }
        previewDestination = dock
      } else if pane.pane == PreviewDock.pane {
        guard let tab = store.currentTab, store.filePreviews[tab.id] != nil else { return }
        let previous = store.previewDocks[tab.id] ?? PreviewDock()
        guard
          let move = previous.terminalDrop(source, in: tab.root, vertical: vertical, before: before)
        else { return }
        previewDestination = move.dock
        if let neighbour = move.neighbour {
          destination = ["Pane": ["pane": neighbour, "placement": previous.placement]]
        }
      } else {
        destination = ["Pane": ["pane": pane.pane, "placement": placement]]
      }
      switch placement {
      case "Left": zone.size.width /= 2
      case "Right":
        zone.origin.x += zone.width / 2
        zone.size.width /= 2
      case "Above":
        zone.size.height /= 2
        if !content.isFlipped { zone.origin.y += zone.height }
      case "Below":
        zone.size.height /= 2
        if content.isFlipped { zone.origin.y += zone.height }
      default: break
      }
      show(zone)
    } else if source == PreviewDock.pane {
      return
    } else if let empty = hit as? EmptyPaneDropView {
      destination = ["Tab": ["tab": empty.tab]]
      show(empty.convert(empty.bounds, to: content))
    } else if let tab = hit as? TabDragView,
      let w = store.workspaces.first(where: { $0.tabs.contains { $0.id == tab.tabID } })
    {
      let id = tab.tabID
      destination = ["Tab": ["tab": id]]
      hover = ("tab-" + id, { store.select(w.id, tab: id) })
      show(tab.convert(tab.bounds, to: content))
    } else if let outline = hit as? WorkspaceOutline {
      let row = outline.row(at: outline.convert(point, from: nil))
      if let w = outline.dropWorkspace(at: row, source: source) {
        destination = ["Workspace": ["workspace": w.id]]
        hover = ("workspace-" + w.id, { store.select(w.id) })
        show(outline.convert(outline.rect(ofRow: row), to: content))
      }
    }
    if hoverID != hover?.0 {
      hoverWork?.cancel()
      hoverWork = nil
      hoverID = hover?.0
      if let hover {
        let work = DispatchWorkItem { [weak self] in
          guard self?.started == true else { return }
          hover.1()
          self?.targets.removeAll(keepingCapacity: true)
          DispatchQueue.main.async { [weak self] in
            if let self, self.started { self.update(self.lastPoint) }
          }
        }
        hoverWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.45, execute: work)
      }
    }
  }
  func makeGhost(source: String, point: NSPoint) {
    guard let store, let content = layer, let root = window?.contentView else { return }
    var text = ""
    var rect = NSRect(x: 0, y: 0, width: 400, height: 240)
    func visit(_ view: NSView) {
      if let pane = view as? PaneDropView, pane.pane == source {
        text = pane.preview
        rect = pane.convert(pane.bounds, to: content)
      }
      for child in view.subviews { visit(child) }
    }
    visit(root)
    let size = NSSize(
      width: min(240, max(120, rect.width * 0.4)), height: min(150, max(75, rect.height * 0.4)))
    let ghost = FloatingPanePreview(frame: NSRect(origin: .zero, size: size))
    ghost.theme = store.theme
    ghost.title = store.panes[source]?.title ?? "Terminal"
    if let previewSurface, let preview = store.filePreviews[previewSurface] {
      ghost.title = (preview.location.path as NSString).lastPathComponent
      if case .text(let page) = preview.content { text = String(page.text.prefix(600)) }
    }
    ghost.text = store.terminalViews.existing(source)?.screenText ?? text
    ghost.wantsLayer = true
    ghost.shadow = NSShadow()
    ghost.shadow?.shadowBlurRadius = 14
    ghost.shadow?.shadowColor = NSColor.black.withAlphaComponent(0.4)
    let cursor = content.convert(point, from: nil)
    ghostOffset = NSPoint(
      x: min(size.width - 16, max(16, (cursor.x - rect.minX) / max(1, rect.width) * size.width)),
      y: content.isFlipped ? 16 : size.height - 16)
    ghost.setFrameOrigin(NSPoint(x: cursor.x - ghostOffset.x, y: cursor.y - ghostOffset.y))
    self.ghost = ghost
  }
  func stopTracking() {
    if let monitor { NSEvent.removeMonitor(monitor) }
    monitor = nil
    if let observer { NotificationCenter.default.removeObserver(observer) }
    observer = nil
    hoverWork?.cancel()
    hoverWork = nil
    hoverID = nil
    targets.removeAll(keepingCapacity: true)
  }
  func show(_ rect: NSRect) {
    overlay?.frame = rect
    overlay?.isHidden = false
    overlay?.needsDisplay = true
  }
  func cleanup(restore: Bool) {
    let wasStarted = started
    let previous = drag
    stopTracking()
    ghost?.removeFromSuperview()
    ghost = nil
    store?.liftedPane = nil
    overlay?.removeFromSuperview()
    overlay = nil
    source = nil
    previewSurface = nil
    previewDestination = nil
    started = false
    destination = nil
    drag = nil
    store?.dragGridSizes.removeAll()
    store?.draggingPane = nil
    NSCursor.arrow.set()
    if restore, wasStarted, let previous, let store {
      previous.restore(in: store)
    } else if wasStarted, previous != nil {
      store?.focusTerminal()
    }
  }
}
extension Store {
  func movePane(
    _ pane: String, destination: [String: Any], drag: LayoutDrag? = nil,
    onSuccess: (() -> Void)? = nil, completion: @escaping () -> Void
  ) {
    let endpoint = WorkspaceSelection.endpoint(of: pane)
    let placeholder = (endpoint.isEmpty ? "" : endpoint + "|") + "pending-tab-" + UUID().uuidString
    let removeEmptyTab = config?.closeEmptyTabs ?? true
    let accepted = submitLayout(
      ["MovePane": ["pane": pane, "destination": destination]], endpoint: endpoint, drag: drag,
      preview: { layout in
        OptimisticLayout.movePane(
          pane, to: destination, in: &layout, placeholder: placeholder,
          removeEmptyTab: removeEmptyTab)
      },
      complete: { [weak self] reply in
        guard let self, reply["error"] == nil else { return }
        onSuccess?()
        guard self.tab == placeholder, self.focus == pane,
          let target = self.current?.tabs.first(where: { $0.root.ids.contains(pane) })
        else { return }
        self.select(self.selected, tab: target.id, pane: pane)
      })
    completion()
    if accepted,
      let target = projectedWorkspaces.first(where: {
        $0.tabs.contains { $0.root.ids.contains(pane) }
      }), let tab = target.tabs.first(where: { $0.root.ids.contains(pane) })
    {
      select(target.id, tab: tab.id, pane: pane)
      drag?.recordPreview(in: self)
    } else if !accepted {
      drag?.restore(in: self)
    }
  }
}
