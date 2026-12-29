import AppKit
import SwiftUI

struct FileTextCanvas: NSViewRepresentable {
  let page: PreviewPage
  let model: FilePreview
  let expanded: Bool
  let visible: Bool
  let theme: JamTheme

  func makeCoordinator() -> Coordinator { Coordinator() }
  @Environment(\.previewFinder) private var finder
  func makeNSView(context: Context) -> NSScrollView {
    let scroll = NSTextView.scrollableTextView()
    let text = scroll.documentView as! NSTextView
    text.setAccessibilityLabel("File source")
    text.isEditable = false
    text.isSelectable = true
    text.isRichText = false
    text.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
    text.textColor = theme.foreground
    text.textContainerInset = NSSize(width: 6, height: 8)
    text.drawsBackground = false
    scroll.drawsBackground = false
    scroll.hasVerticalScroller = true
    scroll.autohidesScrollers = true
    return scroll
  }
  func updateNSView(_ scroll: NSScrollView, context: Context) {
    finder?.bind(context.coordinator)
    context.coordinator.update(self, scroll: scroll)
  }
  static func dismantleNSView(_ scroll: NSScrollView, coordinator: Coordinator) {
    coordinator.stop()
  }

  /// Each presentation owns its scroll position and a contiguous window of versioned file bytes.
  @MainActor
  final class Coordinator {
    private weak var scroll: NSScrollView?
    private weak var model: FilePreview?
    private var observer: NSObjectProtocol?
    private var fetch: Task<Void, Never>?
    private var pages: [PreviewPage] = []
    private var initialID: UUID?
    private var drawer = false
    private var visible = false
    private var positioned = false
    private var scheduled = false
    private var theme = JamTheme.midnight
    private var language: String?
    private let syntax = PreviewSyntax()
    private var text: NSTextView? { scroll?.documentView as? NSTextView }

    var window: NSWindow? { scroll?.window }
    private var hit: Range<Int>?

    func clearFind() {
      if hit != nil, let text {
        text.setSelectedRange(NSRange(location: text.selectedRange().location, length: 0))
      }
      hit = nil
    }

    func find(_ query: String, step: Int) async throws -> String {
      if step == 0 { clearFind() }
      guard !query.isEmpty, let model, let file = model.info else { return "" }
      let reader = model.reader
      let previous = hit
      let task = Task.detached(priority: .userInitiated) {
        try reader.find(query, in: file, step: step, after: previous)
      }
      let result = try await withTaskCancellationHandler {
        try await task.value
      } onCancel: {
        task.cancel()
      }
      guard !Task.isCancelled, let text, file == model.info else { return "" }
      guard let (page, bytes) = result else { return "No match" }
      hit = bytes
      fetch?.cancel()
      fetch = nil
      if let first = pages.first, let last = pages.last,
        bytes.lowerBound < first.bytes.lowerBound || bytes.upperBound > last.bytes.upperBound
      {
        syntax.reset(text)
        pages = [page]
        text.string = page.text
        if drawer { model.drawerPages = pages }
      }
      let first = pages[0].bytes.lowerBound
      let contents = text.string.utf8
      let start = String(decoding: contents.prefix(bytes.lowerBound - first), as: UTF8.self).utf16
        .count
      let length = String(
        decoding: contents.dropFirst(bytes.lowerBound - first).prefix(bytes.count), as: UTF8.self
      ).utf16.count
      let selection = NSRange(location: start, length: length)
      text.setSelectedRange(selection)
      text.scrollRangeToVisible(selection)
      schedule()
      return ""
    }

    func stop() {
      if let observer { NotificationCenter.default.removeObserver(observer) }
      observer = nil
      fetch?.cancel()
      fetch = nil
      visible = false
      initialID = nil
    }

    func update(_ canvas: FileTextCanvas, scroll: NSScrollView) {
      self.scroll = scroll
      self.model = canvas.model
      self.drawer = !canvas.expanded
      self.visible = canvas.visible
      if theme != canvas.theme { text?.textColor = canvas.theme.foreground }
      self.theme = canvas.theme
      guard initialID != canvas.page.id, let text else {
        schedule()
        return
      }
      fetch?.cancel()
      fetch = nil
      syntax.reset(text)
      initialID = canvas.page.id
      language = PreviewSyntax.language(for: canvas.model.info?.path ?? canvas.model.location.path)
      positioned = false
      let saved = canvas.model.drawerScroll
      pages = canvas.model.drawerPages.isEmpty ? [canvas.page] : canvas.model.drawerPages
      text.string = pages.map(\.text).joined()
      if observer == nil {
        scroll.contentView.postsBoundsChangedNotifications = true
        observer = NotificationCenter.default.addObserver(
          forName: NSView.boundsDidChangeNotification, object: scroll.contentView, queue: .main
        ) { [weak self] _ in MainActor.assumeIsolated { self?.schedule() } }
      }
      let id = canvas.page.id
      let anchor = canvas.page.anchor
      DispatchQueue.main.async { [weak self] in
        guard let self, self.initialID == id, let text = self.text else { return }
        if let saved {
          self.move(to: saved)
        } else {
          let target = NSRange(location: anchor, length: 0)
          text.setSelectedRange(target)
          text.scrollRangeToVisible(target)
        }
        self.positioned = true
        self.schedule()
      }
    }

    private func move(to point: CGPoint) {
      guard let scroll else { return }
      let clip = scroll.contentView
      clip.scroll(
        to: clip.constrainBoundsRect(CGRect(origin: point, size: clip.bounds.size)).origin)
      scroll.reflectScrolledClipView(clip)
    }

    private func schedule() {
      guard visible, positioned, !scheduled else { return }
      scheduled = true
      DispatchQueue.main.async { [weak self] in
        guard let self else { return }
        self.scheduled = false
        self.scrolled()
      }
    }

    private func visibleRange() -> NSRange? {
      guard let scroll, scroll.contentView.bounds.height > 0, scroll.contentView.bounds.width > 0,
        let text, let layout = text.layoutManager, let container = text.textContainer
      else { return nil }
      let rect = scroll.documentVisibleRect.offsetBy(
        dx: -text.textContainerOrigin.x, dy: -text.textContainerOrigin.y)
      let glyphs = layout.glyphRange(forBoundingRect: rect, in: container)
      return layout.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)
    }

    private func scrolled() {
      guard visible, positioned, let scroll, let text, let model, let file = model.info,
        let viewport = visibleRange(), let first = pages.first, let last = pages.last
      else { return }
      if drawer { model.drawerScroll = scroll.contentView.bounds.origin }
      syntax.update(text, visible: viewport, language: language, theme: theme)
      guard fetch == nil else { return }
      let start = first.bytes.lowerBound
      let end = last.bytes.upperBound
      let before: Bool
      let range: Range<Int>
      if start > 0 && nearEdge(before: true, viewport: viewport) {
        before = true
        range = max(0, start - PreviewReader.pageSize)..<start
      } else if end < file.size && nearEdge(before: false, viewport: viewport) {
        before = false
        range = end..<min(file.size, end + PreviewReader.pageSize)
      } else {
        return
      }
      let reader = model.reader
      let id = initialID
      fetch = Task { [weak self] in
        do {
          let next = try await Task.detached(priority: .userInitiated) {
            try reader.textPage(file, range: range)
          }.value
          guard !Task.isCancelled, let self, self.initialID == id else { return }
          self.fetch = nil
          guard self.visible else { return }
          guard before ? next.bytes.upperBound == start : next.bytes.lowerBound == end else {
            throw PreviewFailure("Invalid UTF-8 at the file boundary.")
          }
          self.insert(next, before: before)
        } catch {
          guard !Task.isCancelled, let self, self.initialID == id, self.model?.info == file else {
            return
          }
          self.fetch = nil
          self.model?.error = error.localizedDescription
        }
      }
    }

    private func nearEdge(before: Bool, viewport: NSRange) -> Bool {
      let distance =
        before ? viewport.location : (text?.textStorage?.length ?? 0) - NSMaxRange(viewport)
      return distance < max(512, viewport.length)
    }

    private func insert(_ next: PreviewPage, before: Bool) {
      guard let text, let storage = text.textStorage, let layout = text.layoutManager,
        let scroll, let viewport = visibleRange(), let container = text.textContainer
      else { return }
      guard nearEdge(before: before, viewport: viewport) else {
        // The user can reach the opposite edge while an SSH read is in flight.
        schedule()
        return
      }
      let position = scroll.contentView.bounds.origin
      let point = CGPoint(x: 0, y: max(0, position.y - text.textContainerOrigin.y + 1))
      let top = layout.characterIndexForGlyph(at: layout.glyphIndex(for: point, in: container))
      func lineY(_ index: Int) -> CGFloat {
        let glyph = layout.glyphIndexForCharacter(at: min(max(0, index), storage.length - 1))
        return layout.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil).minY
      }
      let offsetInLine = max(0, position.y - text.textContainerOrigin.y - lineY(top))
      let selection = text.selectedRange()
      let attributes = storage.attributes(at: 0, effectiveRange: nil)
      let addition = NSAttributedString(string: next.text, attributes: attributes)
      var shift = before ? addition.length : 0
      if before { pages.insert(next, at: 0) } else { pages.append(next) }
      syntax.reset(text)
      storage.beginEditing()
      if before { storage.insert(addition, at: 0) } else { storage.append(addition) }
      // Retain four adjacent chunks. Revisiting an evicted chunk reads it from the same revision.
      if pages.count > 4 {
        let removed = before ? pages.removeLast() : pages.removeFirst()
        let length = removed.text.utf16.count
        storage.deleteCharacters(
          in: NSRange(location: before ? storage.length - length : 0, length: length))
        if !before { shift -= length }
      }
      storage.endEditing()
      func clamp(_ index: Int) -> Int { min(storage.length, max(0, index + shift)) }
      let start = clamp(selection.location)
      text.setSelectedRange(NSRange(location: start, length: clamp(NSMaxRange(selection)) - start))
      layout.ensureLayout(for: container)
      move(
        to: CGPoint(x: position.x, y: text.textContainerOrigin.y + lineY(clamp(top)) + offsetInLine)
      )
      if drawer {
        model?.drawerPages = pages
        model?.drawerScroll = scroll.contentView.bounds.origin
      }
      schedule()
    }
  }
}
