import SwiftUI
import WebKit

/// WebKit supports WebM independently of AVPlayer. Only the single inspected file
/// is served, including byte ranges for seeks on remote machines.
struct WebMPreview: NSViewRepresentable {
  let model: FilePreview
  let file: PreviewInfo

  @MainActor static func available() async -> Bool {
    let web = WKWebView()
    let answer = try? await web.evaluateJavaScript(
      "!!document.createElement('video').canPlayType('video/webm')")
    return answer as? Bool == true
  }

  func makeNSView(context: Context) -> NSView {
    // Reparent the existing player during expansion so we keep the playhead
    // and avoid a second set of range requests against a remote machine.
    let host = NSView()
    let web = model.streamView ?? player()
    model.streamView = web
    web.removeFromSuperview()
    web.frame = host.bounds
    web.autoresizingMask = [.width, .height]
    host.addSubview(web)
    return host
  }

  func updateNSView(_ view: NSView, context: Context) {}

  private func player() -> WKWebView {
    let configuration = WKWebViewConfiguration()
    configuration.websiteDataStore = .nonPersistent()
    configuration.setURLSchemeHandler(WebMStream(model.reader, file), forURLScheme: "jam-video")
    let view = WKWebView(frame: .zero, configuration: configuration)
    view.loadHTMLString(
      """
      <!doctype html>
      <meta http-equiv="Content-Security-Policy" content="default-src 'none'; media-src jam-video:; style-src 'unsafe-inline'; script-src 'nonce-jam'">
      <style>body{margin:0;background:#000;color:white;font:13px system-ui}
      video{width:100%;height:100vh;display:block}</style>
      <video controls playsinline preload="auto"></video>
      <script nonce="jam">
        const video = document.querySelector('video')
        video.onerror = () => document.body.textContent = 'Unable to play this WebM video.'
        video.src = 'jam-video://preview/file.webm'
      </script>
      """, baseURL: nil)
    return view
  }

}

@MainActor private final class WebMStream: NSObject, WKURLSchemeHandler {
  let reader: PreviewReader
  let file: PreviewInfo
  private var transfers: [ObjectIdentifier: Task<Void, Never>] = [:]

  init(_ reader: PreviewReader, _ file: PreviewInfo) {
    self.reader = reader
    self.file = file
  }

  func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
    let request = task.request
    guard let url = request.url, url.absoluteString == "jam-video://preview/file.webm",
      request.httpMethod == "GET" || request.httpMethod == "HEAD"
    else {
      task.didFailWithError(URLError(.unsupportedURL))
      return
    }
    let range = request.value(forHTTPHeaderField: "Range")
    guard let bytes = WebMRange.parse(range, size: file.size) else {
      task.didFailWithError(URLError(.badServerResponse))
      return
    }
    var headers = [
      "Content-Type": "video/webm", "Accept-Ranges": "bytes", "Content-Length": String(bytes.count),
    ]
    if range != nil {
      headers["Content-Range"] = "bytes \(bytes.lowerBound)-\(bytes.upperBound - 1)/\(file.size)"
    }
    let response = HTTPURLResponse(
      url: url, statusCode: range == nil ? 200 : 206,
      httpVersion: "HTTP/1.1", headerFields: headers)!
    let key = ObjectIdentifier(task)
    transfers[key] = Task { [weak self, reader, file] in
      defer { self?.transfers[key] = nil }
      guard !Task.isCancelled else { return }
      task.didReceive(response)
      var offset = bytes.lowerBound
      do {
        while request.httpMethod != "HEAD", offset < bytes.upperBound, !Task.isCancelled {
          let start = offset
          let count = min(PreviewReader.chunkSize, bytes.upperBound - start)
          let chunk = try await Task.detached(priority: .userInitiated) {
            try reader.bytes(file, offset: start, count: count)
          }.value
          guard !Task.isCancelled else { return }
          task.didReceive(chunk)
          offset += chunk.count
        }
        if !Task.isCancelled { task.didFinish() }
      } catch {
        if !Task.isCancelled { task.didFailWithError(error) }
      }
    }
  }

  func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {
    transfers.removeValue(forKey: ObjectIdentifier(task))?.cancel()
  }
}

enum WebMRange {
  static func parse(_ header: String?, size: Int) -> Range<Int>? {
    guard size > 0 else { return nil }
    guard let header else { return 0..<size }
    guard header.hasPrefix("bytes=") else { return nil }
    let bounds = header.dropFirst(6).split(separator: "-", omittingEmptySubsequences: false)
    guard bounds.count == 2 else { return nil }
    if bounds[0].isEmpty {
      guard let suffix = Int(bounds[1]), suffix > 0 else { return nil }
      return max(0, size - suffix)..<size
    }
    guard let start = Int(bounds[0]), (0..<size).contains(start) else { return nil }
    if bounds[1].isEmpty { return start..<size }
    guard let end = Int(bounds[1]), end >= start else { return nil }
    return start..<(min(end, size - 1) + 1)
  }
}
