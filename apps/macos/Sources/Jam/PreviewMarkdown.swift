import SwiftUI
import WebKit

struct PreviewMarkdown: NSViewRepresentable {
  let page: PreviewPage
  let file: PreviewInfo
  let reader: PreviewReader
  let interactive: Bool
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

  final class Coordinator: NSObject, WKNavigationDelegate, WKUIDelegate {
    let interactive: Bool
    let document: URL?

    let reader: PreviewReader
    var file: PreviewInfo
    var transfer: Task<Void, Never>?

    init(interactive: Bool, reader: PreviewReader, file: PreviewInfo) {
      self.reader = reader
      self.file = file
      self.interactive = interactive
      document =
        interactive
        ? PreviewMarkdown.document?.deletingLastPathComponent().appendingPathComponent(
          "interactive.html")
        : PreviewMarkdown.document
    }

    var ready = false
    var page: PreviewPage?
    var dark = false
    var theme: JamTheme = .midnight
    var onError: ((String) -> Void)?
    var openFile: ((String) -> Void)?

    func render(in view: WKWebView) {
      guard ready, let page else { return }
      transfer?.cancel()
      if !file.loadsWholeDocument {
        // Keep Raw paged and push only this file's versioned chunks to the
        // trusted parent. No script message handler is available to the frame.
        transfer = Task { @MainActor [weak self, reader, file] in
          do {
            var start = 0
            while start < file.size {
              let range = start..<min(file.size, start + PreviewReader.chunkSize)
              let part = try await Task.detached(priority: .userInitiated) {
                try reader.textPage(file, range: range)
              }.value
              try Task.checkCancellation()
              guard part.bytes.lowerBound == start else {
                throw PreviewFailure("This file is not UTF-8 text.")
              }
              _ = try await view.callAsyncJavaScript(
                "window.jamHtml = first ? text : window.jamHtml + text; return true",
                arguments: ["first": start == 0, "text": part.text], contentWorld: .page)
              try Task.checkCancellation()
              start = part.bytes.upperBound
            }
            self?.display(page, in: view)
          } catch {
            if !Task.isCancelled { self?.onError?(error.localizedDescription) }
          }
        }
      } else {
        display(page, in: view)
      }
    }

    private func display(_ page: PreviewPage, in view: WKWebView) {
      var arguments: [String: Any] = interactive ? [:] : ["dark": dark, "path": file.path]
      if file.loadsWholeDocument { arguments["source"] = page.text }
      let source = file.loadsWholeDocument ? "source" : "window.jamHtml"
      view.callAsyncJavaScript(
        interactive
          ? "await renderInteractive(\(source)); return true"
          : "await renderDocument(\(source), dark, path); return true",
        arguments: arguments,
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
      if !interactive, action.navigationType == .linkActivated, let url = action.request.url {
        if let web = TerminalTarget.web(url) {
          NSWorkspace.shared.open(web)
        } else if url.scheme == "jam-file", url.host == "preview", url.path.hasPrefix("/") {
          openFile?(url.path)
        }
      }
      let initialPage =
        !ready && action.targetFrame?.isMainFrame == true
        && action.request.url == document
      let sandbox =
        interactive && ready && action.targetFrame?.isMainFrame == false
        && action.request.url?.absoluteString == "about:srcdoc"
      decisionHandler(initialPage || sandbox ? .allow : .cancel)
    }

    func webView(
      _ webView: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters,
      initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping ([URL]?) -> Void
    ) {
      completionHandler(nil)
    }
  }

  func makeCoordinator() -> Coordinator {
    Coordinator(interactive: interactive, reader: reader, file: file)
  }
  @Environment(\.previewFinder) private var finder
  func makeNSView(context: Context) -> WKWebView {
    let config = WKWebViewConfiguration()
    config.websiteDataStore = .nonPersistent()
    if !interactive {
      config.setURLSchemeHandler(
        MarkdownImages(reader: reader, document: file.path), forURLScheme: "jam-image")
    }
    let view = WKWebView(frame: .zero, configuration: config)
    view.setValue(false, forKey: "drawsBackground")
    view.navigationDelegate = context.coordinator
    view.uiDelegate = context.coordinator
    if let document = context.coordinator.document {
      let access = interactive ? document : document.deletingLastPathComponent()
      view.loadFileURL(document, allowingReadAccessTo: access)
    } else {
      DispatchQueue.main.async { onError("Document preview resources are missing.") }
    }
    return view
  }
  func updateNSView(_ view: WKWebView, context: Context) {
    finder?.bind(view, interactive: interactive)
    let state = context.coordinator
    state.onError = onError
    state.openFile = openFile
    state.file = file
    let schemeChanged = state.dark != (scheme == .dark)
    if state.theme != theme || schemeChanged {
      state.theme = theme
      state.dark = scheme == .dark
      state.applyColors(in: view)
    }
    guard state.page?.id != page.id || (schemeChanged && !interactive) else { return }
    state.page = page
    state.render(in: view)
  }
  static func dismantleNSView(_ view: WKWebView, coordinator: Coordinator) {
    coordinator.transfer?.cancel()
    coordinator.onError = nil
    coordinator.openFile = nil
    view.navigationDelegate = nil
    view.stopLoading()
  }
}
