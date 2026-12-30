import AppKit
import Combine
import SwiftUI

final class JamLiveMenu: NSMenu {
  var updates: AnyPublisher<NSMenu, Never>?
}

/// NSMenu remains the action model. A nonactivating child panel keeps the clicked
/// window's first responder intact for Copy, Paste and inline rename.
@MainActor
final class JamContextMenu {
  static private(set) var active: JamContextMenu?
  private(set) var menu: NSMenu
  private weak var owner: NSWindow?
  private let theme: JamTheme
  private var levels: [Level] = []
  private var onClose: (() -> Void)?
  private var retainedTargets: [AnyObject] = []
  private var monitor: Any?
  private var subscription: AnyCancellable?
  private var notifications: [NSObjectProtocol] = []
  private var hoverTask: Task<Void, Never>?
  private var prefix = ""
  private var lastKey = Date.distantPast

  @MainActor final class Level: ObservableObject {
    private(set) var menu: NSMenu
    @Published private(set) var items: [NSMenuItem]
    let panel: NSPanel
    @Published var selected: Int?
    init(_ menu: NSMenu) {
      self.menu = menu
      if menu.autoenablesItems { menu.update() }
      items = menu.items.filter { !$0.isHidden }
      panel = NSPanel(
        contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel],
        backing: .buffered, defer: false)
      panel.isOpaque = false
      panel.backgroundColor = .clear
      panel.hasShadow = true
      panel.isReleasedWhenClosed = false
      panel.hidesOnDeactivate = false
      panel.level = .popUpMenu
      panel.isFloatingPanel = true
    }
    func enabled(_ index: Int) -> Bool {
      enabled(items[index])
    }
    func enabled(_ item: NSMenuItem) -> Bool {
      item.isEnabled && !item.isSeparatorItem && (item.action != nil || item.hasSubmenu)
    }
    var hasImages: Bool { items.contains { $0.image != nil } }
    var hasCheckmarks: Bool { items.contains { $0.state != .off } }
    var selectedItem: NSMenuItem? {
      selected.flatMap { items.indices.contains($0) ? items[$0] : nil }
    }
    func replace(with next: NSMenu) {
      let selectedTitle = selectedItem?.title
      if next.autoenablesItems { next.update() }
      menu = next
      items = next.items.filter { !$0.isHidden }
      selected = items.indices.first { items[$0].title == selectedTitle && enabled($0) }
    }
    func height(_ item: NSMenuItem) -> CGFloat { item.isSeparatorItem ? 9 : 30 }
  }

  private init(menu: NSMenu, owner: NSWindow, theme: JamTheme) {
    self.menu = menu
    self.owner = owner
    self.theme = theme
  }
  static func show(
    _ menu: NSMenu, event: NSEvent, view: NSView, theme: JamTheme,
    retaining targets: [AnyObject] = [], onClose: (() -> Void)? = nil
  ) {
    active?.dismiss()
    guard let window = view.window, menu.items.contains(where: { !$0.isHidden }) else { return }
    let session = JamContextMenu(menu: menu, owner: window, theme: theme)
    session.onClose = onClose
    session.retainedTargets = targets
    active = session
    let pointer = window.convertPoint(toScreen: event.locationInWindow)
    let point = CGPoint(x: pointer.x + 10, y: pointer.y - 10)
    session.open(menu, at: point)
    session.subscription = (menu as? JamLiveMenu)?.updates?.sink { [weak session] next in
      guard let session, let level = session.levels.first, let owner = session.owner else { return }
      guard next.items.contains(where: { !$0.isHidden }) else {
        session.dismiss()
        return
      }
      session.hoverTask?.cancel()
      session.trim(to: 1)
      session.menu = next
      level.replace(with: next)
      level.panel.setFrame(session.frame(level, at: point, owner: owner), display: true)
      NSAccessibility.post(element: level.panel, notification: .layoutChanged)
    }
    session.monitor = NSEvent.addLocalMonitorForEvents(matching: [
      .keyDown, .leftMouseDown, .rightMouseDown, .otherMouseDown,
    ]) { [weak session] e in
      guard let session else { return e }
      if e.type == .keyDown {
        if e.modifierFlags.contains(.command) {
          session.dismiss()
          return e
        }
        session.key(e)
        return nil
      }
      if !session.levels.contains(where: { $0.panel == e.window }) { session.dismiss() }
      return e
    }
    for (name, object) in [
      (NSApplication.didResignActiveNotification, NSApp as AnyObject),
      (NSWindow.willCloseNotification, window as AnyObject),
    ] {
      session.notifications.append(
        NotificationCenter.default.addObserver(forName: name, object: object, queue: .main) {
          [weak session] _ in
          MainActor.assumeIsolated { session?.dismiss() }
        })
    }
  }

  func dismiss() {
    subscription = nil
    hoverTask?.cancel()
    if let monitor {
      NSEvent.removeMonitor(monitor)
      self.monitor = nil
    }
    for token in notifications { NotificationCenter.default.removeObserver(token) }
    notifications.removeAll()
    trim(to: 0)
    if Self.active === self { Self.active = nil }
    let complete = onClose
    onClose = nil
    complete?()
  }
  private func trim(to count: Int) {
    while levels.count > count {
      let panel = levels.removeLast().panel
      owner?.removeChildWindow(panel)
      panel.orderOut(nil)
      panel.contentView = nil
    }
  }
  private func frame(_ level: Level, at point: CGPoint, owner: NSWindow, parentFrame: CGRect? = nil)
    -> CGRect
  {
    let screen =
      (NSScreen.screens.first { $0.frame.contains(point) } ?? owner.screen ?? .main)?.visibleFrame
      ?? owner.frame
    let font = NSFont.systemFont(ofSize: 12, weight: .medium)
    let secondColumn: CGFloat = level.hasCheckmarks && level.hasImages ? 20 : 0
    let width = min(
      screen.width,
      max(
        125,
        min(
          440,
          level.items.reduce(CGFloat.zero) { w, item in
            max(
              w,
              ceil((item.title as NSString).size(withAttributes: [.font: font]).width) + 77
                + secondColumn)
          })))
    let height = min(screen.height, level.items.reduce(CGFloat(12)) { $0 + level.height($1) })
    let x =
      point.x + width > screen.maxX && parentFrame != nil ? parentFrame!.minX - width + 2 : point.x
    let opensUp =
      parentFrame == nil && point.y - height < screen.minY && point.y + height + 20 <= screen.maxY
    let origin = CGPoint(
      x: min(max(screen.minX, x), screen.maxX - width),
      y: min(max(screen.minY, opensUp ? point.y + 20 : point.y - height), screen.maxY - height))
    return CGRect(origin: origin, size: CGSize(width: width, height: height))
  }
  private func open(_ menu: NSMenu, at point: CGPoint, parentFrame: CGRect? = nil) {
    guard let owner else {
      dismiss()
      return
    }
    let level = Level(menu)
    level.panel.appearance = owner.effectiveAppearance
    level.panel.contentView = NSHostingView(
      rootView: MenuSurface(
        level: level, theme: theme,
        hover: { [weak self, weak level] i in if let level { self?.hover(i, in: level) } },
        choose: { [weak self, weak level] i in if let level { self?.choose(i, in: level) } }))
    level.panel.setFrame(
      frame(level, at: point, owner: owner, parentFrame: parentFrame), display: true)
    levels.append(level)
    owner.addChildWindow(level.panel, ordered: .above)
    level.panel.orderFrontRegardless()
    NSAccessibility.post(element: level.panel, notification: .created)
  }
  private func submenu(_ level: Level, index: Int) {
    guard let sub = level.items[index].submenu,
      let depth = levels.firstIndex(where: { $0 === level })
    else { return }
    if levels.count > depth + 1 && levels[depth + 1].menu === sub { return }
    trim(to: depth + 1)
    let frame = level.panel.frame
    let offset = level.items.prefix(index).reduce(CGFloat.zero) { $0 + level.height($1) }
    open(sub, at: CGPoint(x: frame.maxX - 3, y: frame.maxY - offset), parentFrame: frame)
  }
  private func hover(_ i: Int, in level: Level) {
    guard let depth = levels.firstIndex(where: { $0 === level }) else { return }
    hoverTask?.cancel()
    level.selected = level.enabled(i) ? i : nil
    hoverTask = Task { [weak self] in
      try? await Task.sleep(for: .milliseconds(150))
      guard !Task.isCancelled, let self else { return }
      if level.enabled(i) && level.items[i].hasSubmenu {
        submenu(level, index: i)
      } else {
        trim(to: depth + 1)
      }
    }
  }
  private func choose(_ index: Int, in level: Level) {
    guard level.enabled(index) else { return }
    hoverTask?.cancel()
    level.selected = index
    let item = level.items[index]
    if item.hasSubmenu {
      submenu(level, index: index)
      return
    }
    let menu = level.menu
    let index = menu.index(of: item)
    let complete = onClose
    onClose = nil
    dismiss()
    if index >= 0 { menu.performActionForItem(at: index) }
    complete?()
  }
  private func key(_ event: NSEvent) {
    guard let level = levels.last else { return }
    hoverTask?.cancel()
    let enabled = level.items.indices.filter(level.enabled)
    switch event.keyCode {
    case 53: if levels.count == 1 { dismiss() } else { trim(to: levels.count - 1) }
    case 123: if levels.count > 1 { trim(to: levels.count - 1) }
    case 124:
      if let i = level.selected, level.items[i].hasSubmenu {
        submenu(level, index: i)
        if let child = levels.last {
          child.selected = child.items.indices.first(where: child.enabled)
        }
      }
    case 36, 76, 49: if let i = level.selected { choose(i, in: level) }
    case 125, 126, 48:
      guard !enabled.isEmpty else { return }
      let down =
        event.keyCode == 125 || (event.keyCode == 48 && !event.modifierFlags.contains(.shift))
      let current = level.selected.flatMap(enabled.firstIndex(of:)) ?? (down ? -1 : 0)
      level.selected = enabled[(current + (down ? 1 : -1) + enabled.count) % enabled.count]
    default:
      guard let s = event.characters, !s.isEmpty else { return }
      prefix = Date().timeIntervalSince(lastKey) < 0.7 ? prefix + s : s
      lastKey = Date()
      if let i = enabled.first(where: {
        level.items[$0].title.localizedLowercase.hasPrefix(prefix.localizedLowercase)
      }) {
        level.selected = i
      }
    }
  }
}

struct MenuSurface: View {
  @ObservedObject var level: JamContextMenu.Level
  let theme: JamTheme
  let hover: (Int) -> Void
  let choose: (Int) -> Void
  var body: some View {
    let hasImages = level.hasImages
    let reserveCheck = level.hasCheckmarks || !hasImages
    ScrollViewReader { reader in
      ScrollView {
        VStack(spacing: 0) {
          ForEach(level.items, id: \.self) { item in
            if item.isSeparatorItem {
              Divider().padding(.horizontal, 6).frame(height: 9)
            } else {
              Button {
                if let i = level.items.firstIndex(of: item) { choose(i) }
              } label: {
                HStack(spacing: 6) {
                  if reserveCheck {
                    Color.clear.frame(width: 14, height: 14).overlay {
                      if item.state != .off {
                        Image(systemName: item.state == .mixed ? "minus" : "checkmark")
                      }
                    }
                  }
                  if hasImages {
                    Color.clear.frame(width: 14, height: 14).overlay {
                      if let image = item.image {
                        Image(nsImage: image).resizable().scaledToFit()
                      }
                    }
                  }
                  Text(item.title).lineLimit(1).truncationMode(.tail)
                  Spacer(minLength: 2)
                  if item.hasSubmenu {
                    Image(systemName: "chevron.right").font(.system(size: 9, weight: .semibold))
                  }
                }.padding(.horizontal, 10).frame(height: level.height(item))
                  .background(
                    RoundedRectangle(cornerRadius: 5).fill(
                      level.selectedItem === item
                        ? Color(nsColor: theme.accent).opacity(0.19) : .clear)
                  )
                  .contentShape(Rectangle())
              }.buttonStyle(.plain).disabled(!level.enabled(item))
                .accessibilityIdentifier("context-menu." + item.title)
                .accessibilityLabel(item.title).accessibilityAddTraits(
                  item.state == .on ? .isSelected : []
                )
                .help(item.toolTip ?? item.title).onHover { inside in
                  if inside, let i = level.items.firstIndex(of: item) { hover(i) }
                }
            }
          }
        }
      }.scrollBounceBehavior(.basedOnSize)
        .onChange(of: level.selected) { _, _ in
          if let item = level.selectedItem { reader.scrollTo(item) }
        }
    }.font(.system(size: 12, weight: .medium)).padding(6).jamTheme(theme)
      .background(RoundedRectangle(cornerRadius: 9).fill(Color(nsColor: theme.menuBackground)))
      .overlay(
        RoundedRectangle(cornerRadius: 9).strokeBorder(
          Color(nsColor: theme.paneBorder(focused: false))))
  }
}

extension View {
  func jamContextMenu(enabled: Bool = true, _ items: @escaping () -> NSMenu) -> some View {
    background(ContextMenuAnchor(items: enabled ? items : nil))
  }
}

struct ContextMenuAnchor: NSViewRepresentable {
  let items: (() -> NSMenu)?
  @Environment(\.jamTheme) var theme
  final class Anchor: NSView {
    var items: (() -> NSMenu)?
    var theme = JamTheme.midnight
    private var monitor: Any?
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      if let monitor {
        NSEvent.removeMonitor(monitor)
        self.monitor = nil
      }
      guard window != nil else { return }
      monitor = NSEvent.addLocalMonitorForEvents(matching: [.rightMouseDown, .leftMouseDown]) {
        [weak self] event in
        guard let self, event.type == .rightMouseDown || event.modifierFlags.contains(.control),
          event.window === self.window, self.window?.attachedSheet == nil,
          !self.isHiddenOrHasHiddenAncestor,
          // A SwiftUI scroll row's visibleRect can extend into adjacent rows.
          self.bounds.intersection(self.visibleRect).contains(
            self.convert(event.locationInWindow, from: nil)),
          let menu = self.items?()
        else { return event }
        JamContextMenu.show(menu, event: event, view: self, theme: self.theme)
        return nil
      }
    }
    deinit { if let monitor { NSEvent.removeMonitor(monitor) } }
  }
  func makeNSView(context: Context) -> Anchor { Anchor() }
  func updateNSView(_ view: Anchor, context: Context) {
    view.items = items
    view.theme = theme
  }
}
