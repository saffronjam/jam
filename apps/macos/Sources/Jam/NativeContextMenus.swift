import AVKit
import AppKit
import SwiftUI
import WebKit

/// TextKit, WebKit and the video player build contextual actions for the exact
/// word, link, or control clicked. Present that validated menu with Jam's surface.
struct NativeContextMenus: NSViewRepresentable {
  let theme: JamTheme
  final class Bridge: NSView {
    var theme = JamTheme.midnight
    private var monitor: Any?
    private var observer: NSObjectProtocol?
    private var pending: NSEvent?
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      if let monitor {
        NSEvent.removeMonitor(monitor)
        self.monitor = nil
      }
      if let observer {
        NotificationCenter.default.removeObserver(observer)
        self.observer = nil
      }
      pending = nil
      guard window != nil else { return }
      monitor = NSEvent.addLocalMonitorForEvents(matching: [
        .leftMouseDown, .rightMouseDown, .keyDown,
      ]) { [weak self] event in
        guard let self else { return event }
        self.pending = nil
        guard event.window === self.window, self.window?.attachedSheet == nil,
          event.type == .rightMouseDown
            || (event.type == .leftMouseDown && event.modifierFlags.contains(.control)),
          let content = self.window?.contentView
        else { return event }
        var hit = content.hitTest(
          content.superview?.convert(event.locationInWindow, from: nil) ?? event.locationInWindow)
        while let view = hit {
          var editor = view as? NSTextView
          if editor == nil, let field = view as? NSTextField, field.isEditable {
            self.window?.makeFirstResponder(field)
            editor = field.currentEditor() as? NSTextView
          }
          if let editor, let menu = editor.menu(for: event), !menu.items.isEmpty {
            self.window?.makeFirstResponder(editor)
            editor.willOpenMenu(menu, with: event)
            JamContextMenu.show(
              menu, event: event, view: editor, theme: self.theme,
              onClose: { [weak editor] in editor?.didCloseMenu(menu, with: nil) })
            return nil
          }
          if view is WKWebView || view is AVPlayerView {
            self.pending = event
            break
          }
          hit = view.superview
        }
        return event
      }
      observer = NotificationCenter.default.addObserver(
        forName: NSMenu.didBeginTrackingNotification, object: nil, queue: .main
      ) { [weak self] note in
        MainActor.assumeIsolated {
          guard let self, let event = self.pending, let menu = note.object as? NSMenu,
            menu.supermenu == nil, !menu.items.isEmpty, self.window === event.window,
            ProcessInfo.processInfo.systemUptime - event.timestamp < 2
          else { return }
          self.pending = nil
          // Keep action targets alive until the themed menu has completed its action.
          let targets = menu.items.compactMap(\.target)
          RunLoop.main.perform(inModes: [.eventTracking, .default]) { [weak self] in
            menu.cancelTrackingWithoutAnimation()
            RunLoop.main.perform(inModes: [.default]) { [weak self] in
              guard let self, let window = self.window, window.isVisible, !menu.items.isEmpty else {
                return
              }
              MainActor.assumeIsolated {
                JamContextMenu.show(
                  menu, event: event, view: self, theme: self.theme, retaining: targets)
              }
            }
          }
        }
      }
    }
    deinit {
      if let monitor { NSEvent.removeMonitor(monitor) }
      if let observer { NotificationCenter.default.removeObserver(observer) }
    }
  }
  func makeNSView(context: Context) -> Bridge { Bridge() }
  func updateNSView(_ view: Bridge, context: Context) { view.theme = theme }
}
