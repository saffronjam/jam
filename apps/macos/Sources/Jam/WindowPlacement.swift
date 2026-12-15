import SwiftUI

struct WindowPlacement: Codable {
  var display: String
  var frame: CGRect
  var visible: CGRect
  var zoomed: Bool
  var fullScreen: Bool

  /// Preserve the normal size in points and the position within the available travel.
  func restoredFrame(in target: CGRect, minimum: CGSize) -> CGRect? {
    guard !frame.isEmpty, !visible.isEmpty, !target.isEmpty,
      [frame, visible, target].allSatisfy({ rect in
        [rect.minX, rect.minY, rect.maxX, rect.maxY].allSatisfy(\.isFinite)
      })
    else { return nil }
    let width = min(target.width, max(frame.width, minimum.width))
    let height = min(target.height, max(frame.height, minimum.height))
    func fraction(_ offset: CGFloat, _ travel: CGFloat) -> CGFloat {
      travel > 0 ? min(1, max(0, offset / travel)) : 0.5
    }
    let x = fraction(frame.minX - visible.minX, visible.width - frame.width)
    let y = fraction(frame.minY - visible.minY, visible.height - frame.height)
    return CGRect(
      x: target.minX + x * (target.width - width),
      y: target.minY + y * (target.height - height), width: width, height: height)
  }
}

extension NSScreen {
  fileprivate var jamDisplayID: String? {
    guard let number = deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber,
      let uuid = CGDisplayCreateUUIDFromDisplayID(number.uint32Value)?.takeRetainedValue()
    else { return nil }
    return CFUUIDCreateString(nil, uuid) as String
  }
}

/// Track only the main desktop window. Sheets and isolated gallery windows never save geometry.
struct MainWindowPlacement: NSViewRepresentable {
  func makeNSView(context: Context) -> Observer { Observer() }
  func updateNSView(_ view: Observer, context: Context) {}

  final class Observer: NSView {
    private let key = "mainWindowPlacement.v1"
    private var placement: WindowPlacement?
    private var transitioning = false
    private var deliberateMove = false
    private var pending: DispatchWorkItem?

    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      NotificationCenter.default.removeObserver(self)
      pending?.cancel()
      guard let window, !CommandLine.arguments.contains("--preview") else { return }
      DispatchQueue.main.async { [weak self, weak window] in
        guard let self, let window, self.window === window else { return }
        self.restore(window)
      }
    }

    private func restore(_ window: NSWindow) {
      let center = NotificationCenter.default
      func watch(_ name: Notification.Name, _ selector: Selector) {
        center.addObserver(self, selector: selector, name: name, object: window)
      }
      watch(NSWindow.willMoveNotification, #selector(userMoved))
      watch(NSWindow.willStartLiveResizeNotification, #selector(userMoved))
      watch(NSWindow.didMoveNotification, #selector(changed))
      watch(NSWindow.didResizeNotification, #selector(changed))
      watch(NSWindow.didChangeScreenNotification, #selector(changed))
      watch(NSWindow.willEnterFullScreenNotification, #selector(beginTransition))
      watch(NSWindow.willExitFullScreenNotification, #selector(beginTransition))
      watch(NSWindow.didEnterFullScreenNotification, #selector(endTransition))
      watch(NSWindow.didExitFullScreenNotification, #selector(endTransition))
      watch(NSWindow.willCloseNotification, #selector(save))
      center.addObserver(
        self, selector: #selector(save),
        name: NSApplication.willTerminateNotification, object: nil)
      guard let data = JamDefaults.shared.data(forKey: key),
        let saved = try? JSONDecoder().decode(WindowPlacement.self, from: data),
        let screen = NSScreen.screens.first(where: { $0.jamDisplayID == saved.display })
          ?? window.screen ?? NSScreen.main,
        let frame = saved.restoredFrame(in: screen.visibleFrame, minimum: window.minSize)
      else {
        save()
        return
      }
      placement = saved
      guard !window.styleMask.contains(.fullScreen) else { return }
      window.setFrame(frame, display: true)
      if saved.zoomed && !window.isZoomed { window.zoom(nil) }
      deliberateMove = false
      if saved.fullScreen { window.toggleFullScreen(nil) }
    }

    @objc private func userMoved() { deliberateMove = true }
    @objc private func beginTransition() {
      transitioning = true
      pending?.cancel()
    }
    @objc private func endTransition() {
      transitioning = false
      save()
    }
    @objc private func changed() {
      pending?.cancel()
      let work = DispatchWorkItem { [weak self] in self?.save() }
      pending = work
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.2, execute: work)
    }
    @objc private func save() {
      guard !transitioning, let window, !window.isMiniaturized,
        let screen = window.screen, let id = screen.jamDisplayID
      else { return }
      let full = window.styleMask.contains(.fullScreen)
      let zoomed = full ? (placement?.zoomed ?? false) : window.isZoomed
      // macOS moves windows when a display disappears. Retain the preferred
      // display until the user positions the window on its replacement.
      let fallback =
        placement.map { old in
          !deliberateMove && !NSScreen.screens.contains { $0.jamDisplayID == old.display }
        } ?? false
      var saved =
        placement
        ?? WindowPlacement(
          display: id, frame: window.frame, visible: screen.visibleFrame, zoomed: false,
          fullScreen: false)
      if !fallback {
        saved.display = id
        if !full && !zoomed {
          saved.frame = window.frame
          saved.visible = screen.visibleFrame
        }
      }
      deliberateMove = false
      saved.zoomed = zoomed
      saved.fullScreen = full
      placement = saved
      if let data = try? JSONEncoder().encode(saved) {
        JamDefaults.shared.set(data, forKey: key)
      }
    }
  }
}
