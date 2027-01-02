import SwiftUI
import WebKit

private struct PreviewFinderKey: EnvironmentKey {
  static let defaultValue: PreviewFinder? = nil
}

extension EnvironmentValues {
  var previewFinder: PreviewFinder? {
    get { self[PreviewFinderKey.self] }
    set { self[PreviewFinderKey.self] = newValue }
  }
}

// Include the header and blank space as well as native content. Some AppKit
// controls never take first responder on click.
struct PreviewFocusArea: NSViewRepresentable {
  let finder: PreviewFinder

  func makeNSView(context: Context) -> NSView {
    let area = NSView()
    finder.area = area
    return area
  }
  func updateNSView(_ view: NSView, context: Context) {}
}

/// One finder per navigation stack. A covered page cannot claim the search field.
@MainActor final class PreviewFinder: ObservableObject {
  @Published var open = false
  @Published var query = ""
  @Published var status = ""
  @Published var focus = 0
  weak var current: FilePreview?
  weak var area: NSView?
  var selected = false

  func contains(_ event: NSEvent) -> Bool {
    guard let area, area.window === event.window else { return false }
    return area.bounds.contains(area.convert(event.locationInWindow, from: nil))
  }
  private weak var web: WKWebView?
  private var interactive = false
  private weak var source: FileTextCanvas.Coordinator?
  private var search: Task<Void, Never>?

  func bind(_ view: WKWebView, interactive: Bool = false) {
    web = view
    self.interactive = interactive
    source = nil
  }

  func bind(_ view: FileTextCanvas.Coordinator) {
    source = view
    web = nil
  }

  func shortcut(_ event: NSEvent, flags: NSEvent.ModifierFlags) -> Bool {
    switch current?.content {
    case .text, .pdf: break
    case nil where web != nil: break  // Workspace comparison
    default: return false
    }
    guard let window = web?.window ?? source?.window, event.window === window else { return false }
    if flags == .command && event.charactersIgnoringModifiers?.lowercased() == "f" {
      if open {
        close()
      } else {
        open = true
        focus += 1
      }
      return true
    }
    guard open else { return false }
    if event.keyCode == 53 && flags.isEmpty {
      close()
      return true
    }
    if (event.keyCode == 36 || event.keyCode == 76) && (flags.isEmpty || flags == .shift) {
      run(flags == .shift ? -1 : 1)
      return true
    }
    return false
  }

  func close() {
    guard open else { return }
    search?.cancel()
    open = false
    query = ""
    status = ""
    if interactive {
      web?.find("") { _ in }
    } else {
      web?.evaluateJavaScript("findPreview('', 0)")
    }
    source?.clearFind()
  }

  func run(_ step: Int) {
    guard open else { return }
    search?.cancel()
    status = query.isEmpty ? "" : "…"
    search = Task { [weak self, query] in
      do {
        if step == 0 && !query.isEmpty { try await Task.sleep(for: .milliseconds(100)) }
        guard let self, !Task.isCancelled else { return }
        let result: String
        if let web, interactive {
          // Use native search across the sandbox boundary.
          let options = WKFindConfiguration()
          options.backwards = step < 0
          options.wraps = true
          let match = try await web.find(query, configuration: options)
          result = query.isEmpty ? "" : (match.matchFound ? "Found" : "No match")
        } else if let web {
          let value = try await web.callAsyncJavaScript(
            "return await findPreview(query, step)", arguments: ["query": query, "step": step],
            contentWorld: .page)
          result = value as? String ?? ""
        } else if let source {
          result = try await source.find(query, step: step)
        } else {
          return
        }
        if !Task.isCancelled { status = result }
      } catch {
        if !Task.isCancelled { self?.status = "Find failed" }
      }
    }
  }
}

struct PreviewFindBar: View {
  @ObservedObject var finder: PreviewFinder
  @FocusState private var focused: Bool
  var body: some View {
    HStack(spacing: 8) {
      Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
      TextField("Find in preview…", text: $finder.query)
        .textFieldStyle(.plain).focused($focused)
        .accessibilityLabel("Find in preview")
        .onChange(of: finder.query) { _, _ in finder.run(0) }
      Text(finder.status).lineLimit(1).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
      Button {
        finder.run(-1)
      } label: {
        Image(systemName: "chevron.up")
      }
      .help("Previous match (Shift-Return)")
      Button {
        finder.run(1)
      } label: {
        Image(systemName: "chevron.down")
      }
      .help("Next match (Return)")
      Button {
        finder.close()
      } label: {
        Image(systemName: "xmark")
      }
      .accessibilityLabel("Close preview find").help("Close find (Escape)")
    }
    .paneFindStyle()
    .onChange(of: finder.focus, initial: true) { _, _ in focused = true }
    .onExitCommand { finder.close() }
  }
}

extension PreviewReader {
  // Adjacent reads overlap enough to include a UTF-8 match starting at the last byte.
  func find(_ query: String, in file: PreviewInfo, step: Int, after previous: Range<Int>?) throws
    -> (PreviewPage, Range<Int>)?
  {
    guard query.utf8.count <= 4096 else { throw PreviewFailure("Search query too long.") }
    let reverse = step < 0
    let pivot =
      reverse ? previous?.lowerBound ?? file.size : (step > 0 ? previous?.upperBound ?? 0 : 0)
    let ranges = reverse ? [0..<pivot, pivot..<file.size] : [pivot..<file.size, 0..<pivot]
    for var range in ranges {
      while !range.isEmpty {
        try Task.checkCancellation()
        let lo =
          reverse ? max(range.lowerBound, range.upperBound - Self.pageSize) : range.lowerBound
        let hi = reverse ? range.upperBound : min(range.upperBound, lo + Self.pageSize)
        let page = try textPage(file, range: lo..<min(file.size, hi + query.utf8.count * 4))
        let text = page.text
        var end = text.endIndex
        while let found = text.range(
          of: query, options: reverse ? [.caseInsensitive, .backwards] : [.caseInsensitive],
          range: text.startIndex..<end)
        {
          let start = page.bytes.lowerBound + text[..<found.lowerBound].utf8.count
          if start < hi { return (page, start..<(start + text[found].utf8.count)) }
          if !reverse || found.isEmpty { break }
          end = found.lowerBound
        }
        range = reverse ? range.lowerBound..<lo : hi..<range.upperBound
      }
    }
    return nil
  }
}
