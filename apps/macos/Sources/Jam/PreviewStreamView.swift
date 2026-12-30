import SwiftUI
import WebKit

/// Share one versioned, chunk-backed document between the drawer and sheet.
struct PreviewStreamView: NSViewRepresentable {
  let model: FilePreview
  let file: PreviewInfo
  let expanded: Bool
  let table: String?
  @Environment(\.colorScheme) private var scheme
  @Environment(\.jamTheme) private var theme

  @Environment(\.previewFinder) private var finder
  func makeNSView(context: Context) -> NSView {
    let host = NSView()
    let web: WKWebView
    if let existing = model.streamView {
      web = existing
    } else {
      let config = WKWebViewConfiguration()
      config.websiteDataStore = .nonPersistent()
      // The content controller retains the reader for the lifetime of the view.
      let reader = Reader(model: model, file: file, table: table)
      config.userContentController.add(reader, name: "previewRead")
      if table != nil {
        // The checkmark indicates selection. Keep a separate ring for keyboard focus.
        config.userContentController.addUserScript(
          WKUserScript(
            source: """
              const style = document.createElement('style');
              style.textContent = '#choices button[aria-checked=true]:focus-visible:not(:hover) { background: transparent; outline: 1px solid var(--jam-link); outline-offset: -1px; }';
              document.head.append(style);
              """, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
      }
      web = WKWebView(frame: .zero, configuration: config)
      web.setValue(false, forKey: "drawsBackground")
      web.navigationDelegate = reader
      model.streamView = web
      if let url = reader.document {
        web.loadFileURL(url, allowingReadAccessTo: url.deletingLastPathComponent())
      } else {
        reader.fail("Preview resources are missing.")
      }
    }
    web.removeFromSuperview()
    web.frame = host.bounds
    web.autoresizingMask = [.width, .height]
    host.addSubview(web)
    return host
  }

  func updateNSView(_ host: NSView, context: Context) {
    guard let web = model.streamView, web.superview === host,
      let reader = web.navigationDelegate as? Reader
    else { return }
    finder?.bind(web)
    if table == nil, reader.expanded != expanded {
      reader.expanded = expanded
      if reader.ready { web.evaluateJavaScript("setPdfExpanded(\(expanded))") }
    }
    let dark = scheme == .dark
    guard reader.dark != dark || reader.theme != theme else { return }
    reader.dark = dark
    reader.theme = theme
    if reader.ready { reader.applyColors(web) }
  }

  @MainActor final class Reader: NSObject, WKScriptMessageHandler, WKNavigationDelegate {
    weak var model: FilePreview?
    let file: PreviewInfo
    let table: String?
    var chunkSize: Int { table == nil ? PreviewReader.chunkSize : PreviewReader.pageSize }
    var document: URL? {
      PreviewMarkdown.document?.deletingLastPathComponent()
        .appendingPathComponent(table == nil ? "pdf.html" : "table.html")
    }
    let queue = OperationQueue()
    var ready = false
    var expanded = false
    var dark = false
    var theme: JamTheme = .midnight

    init(model: FilePreview, file: PreviewInfo, table: String?) {
      self.table = table
      self.model = model
      self.file = file
      super.init()
      queue.maxConcurrentOperationCount = 2
      queue.qualityOfService = .userInitiated
    }

    deinit { queue.cancelAllOperations() }

    func fail(_ message: String) {
      DispatchQueue.main.async { [weak self] in
        guard let self, let model = self.model, model.info == self.file else { return }
        model.error = message
      }
    }

    func applyColors(_ web: WKWebView) {
      NSAppearance(named: dark ? .darkAqua : .aqua)?.performAsCurrentDrawingAppearance {
        let ink = theme.foregroundOverride.flatMap(WorkspaceTint.hex)
        web.callAsyncJavaScript(
          """
          document.body.style.color = ink;
          document.body.style.setProperty('--jam-surface', surface);
          document.body.style.setProperty('--jam-link', accent);
          document.documentElement.style.colorScheme = mode;
          """,
          arguments: [
            "ink": ink ?? "", "surface": WorkspaceTint.hex(theme.background) ?? "Canvas",
            "accent": WorkspaceTint.hex(theme.accent) ?? "currentColor",
            "mode": dark ? "dark" : "light",
          ], in: nil, in: .page)
      }
    }

    func userContentController(
      _ userContentController: WKUserContentController, didReceive message: WKScriptMessage
    ) {
      guard message.frameInfo.isMainFrame, let web = message.webView, let reader = model?.reader,
        let start = message.body as? Int, start >= 0, start < file.size
      else { return }
      let file = file
      let count = min(chunkSize, file.size - start)
      queue.addOperation { [weak web] in
        let bytes = try? reader.bytes(file, offset: start, count: count)
        DispatchQueue.main.async { [weak web] in
          web?.callAsyncJavaScript(
            "previewChunk(offset, data)",
            arguments: ["offset": start, "data": bytes?.base64EncodedString() ?? ""],
            in: nil, in: .page)
        }
      }
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
      ready = true
      applyColors(webView)
      let script =
        table == nil
        ? "setPdfExpanded(\(expanded)); await renderPdf(size, chunkSize); return true"
        : "await renderTable(size, chunkSize, format); return true"
      webView.callAsyncJavaScript(
        script, arguments: ["size": file.size, "chunkSize": chunkSize, "format": table ?? ""],
        in: nil, in: .page
      ) { [weak self] result in
        if case .failure = result { self?.fail("Couldn’t open this document.") }
      }
    }

    func webView(
      _ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
      decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
    ) {
      let initial =
        !ready && action.targetFrame?.isMainFrame == true && action.request.url == document
      decisionHandler(initial ? .allow : .cancel)
    }

    func webView(
      _ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!,
      withError error: Error
    ) {
      fail(error.localizedDescription)
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
      fail("The document renderer stopped.")
    }
  }
}
