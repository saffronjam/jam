import SwiftUI
import WebKit

/// Share the live document and reading position, with a zoom for each host.
struct PreviewPDFView: NSViewRepresentable {
  let model: FilePreview
  let file: PreviewInfo
  let expanded: Bool
  @Environment(\.colorScheme) private var scheme
  @Environment(\.jamTheme) private var theme

  func makeNSView(context: Context) -> NSView {
    let host = NSView()
    let web: WKWebView
    if let existing = model.pdfView {
      web = existing
    } else {
      let config = WKWebViewConfiguration()
      config.websiteDataStore = .nonPersistent()
      // The content controller retains the reader for the lifetime of the view.
      let reader = Reader(model: model, file: file)
      config.userContentController.add(reader, name: "pdfRead")
      web = WKWebView(frame: .zero, configuration: config)
      web.setValue(false, forKey: "drawsBackground")
      web.navigationDelegate = reader
      model.pdfView = web
      if let url = reader.document {
        web.loadFileURL(url, allowingReadAccessTo: url.deletingLastPathComponent())
      } else {
        reader.fail("PDF preview resources are missing.")
      }
    }
    web.removeFromSuperview()
    web.frame = host.bounds
    web.autoresizingMask = [.width, .height]
    host.addSubview(web)
    return host
  }

  func updateNSView(_ host: NSView, context: Context) {
    guard let web = model.pdfView, web.superview === host,
      let reader = web.navigationDelegate as? Reader
    else { return }
    if reader.expanded != expanded {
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
    let document = PreviewMarkdown.document?.deletingLastPathComponent()
      .appendingPathComponent("pdf.html")
    let queue = OperationQueue()
    var ready = false
    var expanded = false
    var dark = false
    var theme: JamTheme = .midnight

    init(model: FilePreview, file: PreviewInfo) {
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
          "document.body.style.color = ink; document.documentElement.style.colorScheme = mode",
          arguments: ["ink": ink ?? "", "mode": dark ? "dark" : "light"], in: nil, in: .page)
      }
    }

    func userContentController(
      _ userContentController: WKUserContentController, didReceive message: WKScriptMessage
    ) {
      guard message.frameInfo.isMainFrame, let web = message.webView, let reader = model?.reader,
        let start = message.body as? Int, start >= 0, start < file.size
      else { return }
      let file = file
      queue.addOperation { [weak web] in
        let count = min(PreviewReader.chunkSize, file.size - start)
        let bytes = try? reader.bytes(file, offset: start, count: count)
        DispatchQueue.main.async { [weak web] in
          web?.callAsyncJavaScript(
            "pdfChunk(offset, data)",
            arguments: ["offset": start, "data": bytes?.base64EncodedString() ?? ""],
            in: nil, in: .page)
        }
      }
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
      ready = true
      applyColors(webView)
      webView.callAsyncJavaScript(
        "setPdfExpanded(\(expanded)); await renderPdf(size, chunkSize); return true",
        arguments: ["size": file.size, "chunkSize": PreviewReader.chunkSize], in: nil, in: .page
      ) { [weak self] result in
        if case .failure = result { self?.fail("Couldn’t open this PDF.") }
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
      fail("The PDF renderer stopped.")
    }
  }
}
