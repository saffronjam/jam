import SwiftUI
import WebKit

enum HTMLZoom {
  static let levels = [25, 50, 67, 75, 90, 100, 110, 125, 150, 175, 200, 300]

  static func shortcut(_ event: NSEvent, flags: NSEvent.ModifierFlags, zoom: Binding<Int>) -> Bool {
    let key = event.charactersIgnoringModifiers
    guard flags == .command || (key == "+" && flags == [.command, .shift]) else { return false }
    let current = zoom.wrappedValue
    let next: Int?
    switch key {
    case "+", "=": next = levels.first { $0 > current }
    case "-": next = levels.last { $0 < current }
    case "0": next = 100
    default: return false
    }
    // At either limit the shortcut still belongs to the focused page.
    if let next { zoom.wrappedValue = next }
    return true
  }
}

struct PreviewMarkdown: NSViewRepresentable {
  let page: PreviewPage
  let file: PreviewInfo
  let reader: PreviewReader
  let pageZoom: Binding<Int>?
  var openFile: (String) -> Void
  var onError: (String) -> Void
  @Environment(\.colorScheme) private var scheme
  @Environment(\.jamTheme) private var theme

  nonisolated static let document: URL? = {
    if Bundle.main.bundleURL.pathExtension == "app" {
      return Bundle.main.url(
        forResource: "preview", withExtension: "html", subdirectory: "file-preview")
    }
    var source = URL(fileURLWithPath: #filePath)
    for _ in 0..<5 { source.deleteLastPathComponent() }
    let file = source.appendingPathComponent("assets/file-preview/preview.html")
    return FileManager.default.fileExists(atPath: file.path) ? file : nil
  }()

  final class Coordinator: NSObject, WKNavigationDelegate {
    var ready = false
    var page: PreviewPage?
    var path = ""
    var dark = false
    var theme: JamTheme = .midnight
    var onError: ((String) -> Void)?
    var openFile: ((String) -> Void)?

    func render(in view: WKWebView) {
      guard ready, let page else { return }
      view.callAsyncJavaScript(
        "await renderDocument(source, dark, path); return true",
        arguments: ["source": page.text, "dark": dark, "path": path],
        in: nil, in: .page
      ) { [weak self] result in
        guard self?.page?.id == page.id else { return }
        if case .failure(let error) = result { self?.onError?(error.localizedDescription) }
      }
    }

    func applyColors(in view: WKWebView) {
      guard ready else { return }
      NSAppearance(named: dark ? .darkAqua : .aqua)?.performAsCurrentDrawingAppearance {
        let ink = theme.foregroundOverride.flatMap(WorkspaceTint.hex)
        let accent = ink == nil ? nil : WorkspaceTint.hex(theme.accent)
        view.callAsyncJavaScript(
          "document.body.style.color = ink; document.body.style.setProperty('--jam-link', accent)",
          arguments: ["ink": ink ?? "", "accent": accent ?? ""], in: nil, in: .page)
      }
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
      ready = true
      applyColors(in: webView)
      render(in: webView)
    }

    func webView(
      _ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!,
      withError error: Error
    ) {
      onError?(error.localizedDescription)
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
      onError?("The document renderer stopped.")
    }

    func webView(
      _ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
      decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
    ) {
      if action.navigationType == .linkActivated, let url = action.request.url {
        if let web = TerminalTarget.web(url) {
          NSWorkspace.shared.open(web)
        } else if url.scheme == "jam-file", url.host == "preview", url.path.hasPrefix("/") {
          openFile?(url.path)
        }
      }
      let initialPage =
        !ready && action.targetFrame?.isMainFrame == true
        && action.request.url == PreviewMarkdown.document
      decisionHandler(initialPage ? .allow : .cancel)
    }
  }

  func makeCoordinator() -> Coordinator { Coordinator() }
  @Environment(\.previewFinder) private var finder
  func makeNSView(context: Context) -> WKWebView {
    let config = WKWebViewConfiguration()
    config.websiteDataStore = .nonPersistent()
    config.setURLSchemeHandler(
      MarkdownImages(reader: reader, document: file.path), forURLScheme: "jam-image")
    let view = WKWebView(frame: .zero, configuration: config)
    view.setValue(false, forKey: "drawsBackground")
    view.navigationDelegate = context.coordinator
    if let document = Self.document {
      view.loadFileURL(document, allowingReadAccessTo: document.deletingLastPathComponent())
    } else {
      DispatchQueue.main.async { onError("Document preview resources are missing.") }
    }
    return view
  }
  func updateNSView(_ view: WKWebView, context: Context) {
    finder?.bind(view, pageZoom: pageZoom)
    let zoom = CGFloat(pageZoom?.wrappedValue ?? 100) / 100
    if view.pageZoom != zoom { view.pageZoom = zoom }
    let state = context.coordinator
    state.onError = onError
    state.openFile = openFile
    state.path = file.path
    let schemeChanged = state.dark != (scheme == .dark)
    if state.theme != theme || schemeChanged {
      state.theme = theme
      state.dark = scheme == .dark
      state.applyColors(in: view)
    }
    guard state.page?.id != page.id || schemeChanged else { return }
    state.page = page
    state.render(in: view)
  }
  static func dismantleNSView(_ view: WKWebView, coordinator: Coordinator) {
    coordinator.onError = nil
    coordinator.openFile = nil
    view.navigationDelegate = nil
    view.stopLoading()
  }
}
