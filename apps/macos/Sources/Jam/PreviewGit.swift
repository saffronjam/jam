import SwiftUI
import WebKit

enum PreviewGitChange: Equatable {
  case new
  case modified(String)
}

extension PreviewReader {
  func gitChange(_ file: PreviewInfo) throws -> PreviewGitChange? {
    let value =
      try read(file.path, ["GitStatus": ["version": file.version]])["git"] as? [String: String]
    if value?["kind"] == "new" { return .new }
    if value?["kind"] == "modified", let blob = value?["blob"] { return .modified(blob) }
    return nil
  }

  func comparison(_ file: PreviewInfo, blob: String, page: PreviewPage) throws -> GitComparison {
    guard file.size <= 16 * 1024 * 1024 else {
      throw PreviewFailure("Split comparisons support files up to 16 MiB per side.")
    }
    let base = try read(file.path, ["GitBase": ["blob": blob, "version": file.version]])
    guard let encoded = base["data"] as? String, let data = Data(base64Encoded: encoded),
      let original = String(data: data, encoding: .utf8)
    else {
      throw PreviewFailure("The committed version is not UTF-8 text.")
    }
    try Task.checkCancellation()
    let working: String
    if page.bytes == 0..<file.size {
      working = page.text
    } else {
      let bytes = try remainingBytes(file, after: Data())
      guard let decoded = String(data: bytes, encoding: .utf8) else {
        throw PreviewFailure("The working file is not UTF-8 text.")
      }
      working = decoded
    }
    return GitComparison(original: original, working: working)
  }
}

struct GitComparison {
  let id = UUID()
  let original: String
  let working: String
}

struct GitComparisonView: View {
  let model: FilePreview
  let file: PreviewInfo
  let page: PreviewPage
  let blob: String
  let theme: JamTheme
  @State private var document: GitComparison?
  @State private var error: String?
  var body: some View {
    Group {
      if let error {
        Text(error).font(.callout).foregroundStyle(.secondary).padding()
      } else if let document {
        GitComparisonCanvas(
          document: document, path: file.path, line: model.location.line, theme: theme
        ) {
          error = $0
        }
      } else {
        ProgressView("Comparing files…")
      }
    }.frame(maxWidth: .infinity, maxHeight: .infinity)
      .task(id: page.id) {
        error = nil
        document = nil
        let reader = model.reader
        let work = Task.detached(priority: .userInitiated) {
          try reader.comparison(file, blob: blob, page: page)
        }
        do {
          let result = try await withTaskCancellationHandler {
            try await work.value
          } onCancel: {
            work.cancel()
          }
          if !Task.isCancelled { document = result }
        } catch { if !Task.isCancelled { self.error = error.localizedDescription } }
      }
  }
}

private struct GitComparisonCanvas: NSViewRepresentable {
  let document: GitComparison
  let path: String
  let line: Int?
  let theme: JamTheme
  let onError: (String) -> Void
  @Environment(\.colorScheme) var scheme
  static let url = PreviewMarkdown.document?.deletingLastPathComponent().appendingPathComponent(
    "diff.html")

  final class Coordinator: NSObject, WKNavigationDelegate {
    var canvas: GitComparisonCanvas
    var ready = false
    var rendered: UUID?
    var appearance = ""
    init(_ canvas: GitComparisonCanvas) { self.canvas = canvas }
    func update(_ view: WKWebView) {
      guard ready else { return }
      let dark = canvas.scheme == .dark
      let key = canvas.theme.rawValue + (dark ? "-dark" : "-light")
      if appearance != key {
        appearance = key
        var colors: [String] = []
        var background = dark ? "#10141d" : "#f0f3fa"
        NSAppearance(named: dark ? .darkAqua : .aqua)?.performAsCurrentDrawingAppearance {
          background = WorkspaceTint.hex(canvas.theme.background) ?? background
          colors = canvas.theme.syntaxColors.map {
            guard let c = $0.usingColorSpace(.sRGB) else { return dark ? "#eeeeee" : "#222222" }
            return
              "rgba(\(Int(c.redComponent * 255)),\(Int(c.greenComponent * 255)),\(Int(c.blueComponent * 255)),\(c.alphaComponent))"
          }
        }
        view.callAsyncJavaScript(
          "applyAppearance(dark, colors, background)",
          arguments: ["dark": dark, "colors": colors, "background": background], in: nil,
          in: .page
        ) { _ in }
      }
      let doc = canvas.document
      guard rendered != doc.id else { return }
      rendered = doc.id
      view.callAsyncJavaScript(
        "renderDiff(original, working, language, line); return true",
        arguments: [
          "original": doc.original, "working": doc.working, "line": canvas.line ?? 0,
          "language": PreviewSyntax.language(for: canvas.path) ?? "",
        ], in: nil, in: .page
      ) { [weak self] result in
        if case .failure(let error) = result { self?.canvas.onError(error.localizedDescription) }
      }
    }
    func webView(_ view: WKWebView, didFinish navigation: WKNavigation!) {
      ready = true
      update(view)
    }
    func webView(
      _ view: WKWebView, decidePolicyFor action: WKNavigationAction,
      decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
    ) {
      decisionHandler(!ready && action.request.url == GitComparisonCanvas.url ? .allow : .cancel)
    }
    func webView(
      _ view: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!,
      withError error: Error
    ) {
      canvas.onError(error.localizedDescription)
    }
    func webViewWebContentProcessDidTerminate(_ view: WKWebView) {
      canvas.onError("The comparison renderer stopped.")
    }
  }
  func makeCoordinator() -> Coordinator { Coordinator(self) }
  @Environment(\.previewFinder) private var finder
  func makeNSView(context: Context) -> WKWebView {
    let config = WKWebViewConfiguration()
    config.websiteDataStore = .nonPersistent()
    let view = WKWebView(frame: .zero, configuration: config)
    view.setValue(false, forKey: "drawsBackground")
    view.navigationDelegate = context.coordinator
    if let url = Self.url {
      view.loadFileURL(url, allowingReadAccessTo: url.deletingLastPathComponent())
    } else {
      DispatchQueue.main.async { onError("Comparison resources are missing.") }
    }
    return view
  }
  func updateNSView(_ view: WKWebView, context: Context) {
    finder?.bind(view)
    context.coordinator.canvas = self
    context.coordinator.update(view)
  }
  static func dismantleNSView(_ view: WKWebView, coordinator: Coordinator) {
    view.navigationDelegate = nil
    view.stopLoading()
  }
}
