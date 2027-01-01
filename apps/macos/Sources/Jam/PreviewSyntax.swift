import AppKit
import CJam
import JavaScriptCore

/// Tokenize a bounded excerpt off the UI thread. Prism and NSTextStorage both index UTF-16.
private actor PreviewTokenizer {
  static let shared = PreviewTokenizer()
  private lazy var tokenize: JSValue? = {
    guard
      let url = PreviewMarkdown.document?.deletingLastPathComponent()
        .appendingPathComponent("prism.min.js"),
      let script = try? String(contentsOf: url, encoding: .utf8), let context = JSContext()
    else { return nil }
    context.evaluateScript(script)
    guard
      let bridge = try? String(
        contentsOf: url.deletingLastPathComponent().appendingPathComponent("syntax.js"),
        encoding: .utf8)
    else { return nil }
    context.evaluateScript(bridge)
    return context.objectForKeyedSubscript("previewSyntaxRanges")
  }()

  struct Paint: Sendable {
    var spans: [Int] = []
    var guides: [Int: UInt64] = [:]
  }

  func ranges(_ source: String, language: String) -> Paint {
    guard !Task.isCancelled else { return Paint() }
    var paint = Paint()
    paint.spans = tokenize?.call(withArguments: [source, language])?.toArray() as? [Int] ?? []
    // Rust visits this bounded excerpt synchronously on the tokenizer queue.
    withUnsafeMutablePointer(to: &paint) { pointer in
      jam_source_layout(language, source, pointer) { context, offset, mask, length in
        let output = context!.assumingMemoryBound(to: Paint.self)
        if length > 0 {
          output.pointee.spans.append(contentsOf: [Int(offset), Int(length), 6])
        } else {
          output.pointee.guides[Int(offset)] = mask
        }
      }
    }
    return paint
  }
}

@MainActor
final class PreviewSyntax {
  private static let languages = [
    "md": "markdown", "markdown": "markdown", "rs": "rust", "ts": "typescript", "mts": "typescript",
    "cts": "typescript", "tsx": "tsx",
    "js": "javascript", "mjs": "javascript", "cjs": "javascript", "jsx": "jsx",
    "json": "json", "jsonc": "json", "ipynb": "json", "toml": "toml", "yaml": "yaml",
    "yml": "yaml", "ini": "ini", "cfg": "ini", "service": "ini", "py": "python", "pyi": "python",
    "sh": "bash", "bash": "bash", "zsh": "bash", "go": "go", "swift": "swift", "c": "c",
    "h": "c", "cc": "cpp", "cpp": "cpp", "hpp": "cpp", "java": "java", "rb": "ruby",
    "sql": "sql", "css": "css", "html": "markup", "htm": "markup", "xml": "markup",
    "svg": "markup", "plist": "markup", "diff": "diff", "patch": "diff", "mk": "makefile",
  ]
  static func language(for path: String) -> String? {
    let name = (path as NSString).lastPathComponent.lowercased()
    if name == "dockerfile" || name.hasPrefix("dockerfile.") { return "docker" }
    if ["makefile", "gnumakefile"].contains(name) { return "makefile" }
    if name == "cargo.lock" { return "toml" }
    if name == ".gitconfig" || name == ".editorconfig" { return "ini" }
    if [".bashrc", ".bash_profile", ".zshrc", ".env"].contains(name) || name.hasPrefix(".env.") {
      return "bash"
    }
    return languages[(name as NSString).pathExtension]
  }

  private var job: Task<Void, Never>?
  private var covered = NSRange()
  private var applied = NSRange()
  private var theme: JamTheme?
  deinit { job?.cancel() }

  func reset(_ text: NSTextView) {
    job?.cancel()
    (text as? SourceTextView)?.guides = [:]
    covered = NSRange()
    applied = NSRange()
    text.layoutManager?.removeTemporaryAttribute(
      .foregroundColor,
      forCharacterRange: NSRange(location: 0, length: text.textStorage?.length ?? 0))
  }

  func update(_ text: NSTextView, visible: NSRange, language: String?, theme: JamTheme) {
    guard let language, visible.length > 0 else { return }
    if self.theme == theme && NSIntersectionRange(covered, visible) == visible { return }
    job?.cancel()
    self.theme = theme
    let string = text.string as NSString
    // Keep painting ahead of the viewport, with extra lexical context for multiline constructs.
    func padded(_ range: NSRange, by padding: Int) -> NSRange {
      let start = max(0, range.location - padding)
      let end = min(string.length, NSMaxRange(range) + padding)
      return string.rangeOfComposedCharacterSequences(
        for: NSRange(location: start, length: end - start))
    }
    let paint = padded(visible, by: 4096)
    covered = paint
    let context = padded(paint, by: 16384)
    let source = string.substring(with: context)
    job = Task { [weak self, weak text] in
      let result = await PreviewTokenizer.shared.ranges(source, language: language)
      guard !Task.isCancelled, let self, let layout = text?.layoutManager else { return }
      layout.removeTemporaryAttribute(.foregroundColor, forCharacterRange: self.applied)
      (text as? SourceTextView)?.guides = Dictionary(
        uniqueKeysWithValues: result.guides.map { (context.location + $0.key, $0.value) })
      let spans = result.spans
      let colors = theme.syntaxColors
      for i in stride(from: 0, to: spans.count, by: 3) {
        let span = NSRange(location: context.location + spans[i], length: spans[i + 1])
        let range = NSIntersectionRange(span, paint)
        if range.length > 0 {
          layout.addTemporaryAttribute(
            .foregroundColor, value: colors[spans[i + 2]], forCharacterRange: range)
        }
      }
      self.applied = paint
    }
  }
}
