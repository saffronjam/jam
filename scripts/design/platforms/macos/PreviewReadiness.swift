import AVKit
import AppKit
import WebKit

extension DesignCapture {
  static func waitForPreview(in window: NSWindow) async throws {
    guard let mode = scene.actions.contains("changes") ? "diff" : value("preview")
    else { return }
    let root = (window.attachedSheet ?? window).contentView
    let deadline = Date().addingTimeInterval(8)
    let syntax = PreviewSyntax()
    defer { withExtendedLifetime(syntax) {} }

    while Date() < deadline {
      var ready = false
      switch mode {
      case "text", "raw", "yaml", "expanded":
        if let text = fileSource(in: root), let layout = text.layoutManager {
          let count = min(512, (text.string as NSString).length)
          // Prism applies temporary foreground attributes after its asynchronous job.
          ready = (0..<count).contains { i in
            layout.temporaryAttribute(.foregroundColor, atCharacterIndex: i, effectiveRange: nil)
              != nil
          }
        }
        if !ready, let text = fileSource(in: root), let container = text.textContainer {
          // Complete the tagged tokenizer's first viewport pass after the
          // drawer transition, even if AppKit coalesced its bounds notification.
          text.layoutManager?.ensureLayout(for: container)
          let range = NSRange(location: 0, length: (text.string as NSString).length)
          syntax.update(
            text, visible: range, language: mode == "raw" ? "markdown" : mode == "yaml" ? "yaml" : "swift",
            theme: JamTheme(rawValue: scene.theme)!)
        }
      case "markdown", "html", "csv", "pdf", "diff":
        if let web = view(WKWebView.self, in: root), !web.isLoading {
          let selector =
            switch mode {
            case "csv": "tbody td"
            case "pdf": ".textLayer"
            case "diff": ".cm-content"
            default: "h1"
            }
          let test = "Boolean(document.querySelector('\(selector)')?.textContent?.trim())"
          ready = (try? await web.evaluateJavaScript(test)) as? Bool == true
        }
      case "video":
        // AVKit can report a playable item before it displays the first frame
        // and finishes laying out the inline playback speed button.
        if let player = view(AVPlayerView.self, in: root), player.isReadyForDisplay,
          let item = player.player?.currentItem, item.status == .readyToPlay,
          item.presentationSize.width > 0
        {
          ready = view(NSControl.self, in: player) {
            $0.accessibilityLabel() == "playback speed" && !$0.isHiddenOrHasHiddenAncestor
              && !$0.visibleRect.isEmpty
          } != nil
        }
      default: return
      }
      if ready {
        try await Task.sleep(for: .milliseconds(120))
        return
      }
      try await Task.sleep(for: .milliseconds(80))
    }
    throw DesignError("The \(mode) preview did not finish drawing its fixture")
  }
  private static func fileSource(in root: NSView?) -> NSTextView? {
    guard let root, !root.isHiddenOrHasHiddenAncestor else { return nil }
    if let text = root as? NSTextView, text.accessibilityLabel() == "File source",
      !text.string.isEmpty
    {
      return text
    }
    for child in root.subviews {
      if let text = fileSource(in: child) { return text }
    }
    return nil
  }

}
