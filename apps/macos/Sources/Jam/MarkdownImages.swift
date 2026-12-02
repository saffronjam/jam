import UniformTypeIdentifiers
import WebKit

/// Expose images beneath the opened document's directory. WebKit never
/// receives filesystem access to that directory, even for a preview on the local Mac.
final class MarkdownImages: NSObject, WKURLSchemeHandler {
  let reader: PreviewReader
  let directory: URL
  private let reads = OperationQueue()
  private var pending: [ObjectIdentifier: Operation] = [:]
  private final class Resource {
    let data: Data
    let mime: String
    let size: CGSize?

    init(_ data: Data, mime: String, size: CGSize? = nil) {
      self.data = data
      self.mime = mime
      self.size = size
    }
  }
  private static let cache: NSCache<NSArray, Resource> = {
    let cache = NSCache<NSArray, Resource>()
    cache.totalCostLimit = 24 * 1024 * 1024
    return cache
  }()

  init(reader: PreviewReader, document: String) {
    self.reader = reader
    directory = URL(fileURLWithPath: document).deletingLastPathComponent()
    reads.maxConcurrentOperationCount = 2
    reads.qualityOfService = .utility
  }

  private func image(_ url: URL, operation: Operation, sized: (CGSize) -> Void) throws -> Resource {
    guard
      let path = URLComponents(url: url, resolvingAgainstBaseURL: false)?
        .queryItems?.first(where: { $0.name == "path" })?.value,
      !path.isEmpty, !path.hasPrefix("/"), !path.contains("\0"),
      !path.hasPrefix("\\")
    else { throw PreviewFailure("Invalid image path.") }
    let ext = (path as NSString).pathExtension.lowercased()
    guard ext == "svg" || PreviewReader.imageExtensions.contains(ext) else {
      throw PreviewFailure("Unsupported image.")
    }
    let prefix = directory.path == "/" ? "/" : directory.path + "/"
    // Inspect resolves dots, aliases and symlinks on the pane's host.
    let file = try reader.inspect(prefix + path)
    guard file.path.hasPrefix(prefix), file.size > 0, file.size <= 8 * 1024 * 1024 else {
      throw PreviewFailure("Image unavailable.")
    }
    let key = [reader.pane, file.path, file.version, ext] as NSArray
    if let cached = Self.cache.object(forKey: key) {
      if let size = cached.size { sized(size) }
      return cached
    }
    let header = try reader.bytes(file, offset: 0, count: min(16 * 1024, file.size))
    if header.count < file.size, ext != "svg",
      let metadata = try? PreviewImage(header, allowedTypes: PreviewReader.imageTypes)
    {
      sized(metadata.pixels)
    }
    let bytes = try reader.remainingBytes(file, after: header) {
      if operation.isCancelled { throw CancellationError() }
    }
    let resource: Resource
    if ext == "svg" {
      // SVG is used solely as an img resource in WebKit's isolated image mode.
      resource = Resource(bytes, mime: "image/svg+xml")
    } else {
      let image = try PreviewImage(bytes, allowedTypes: PreviewReader.imageTypes)
      guard let mime = UTType(image.type)?.preferredMIMEType else {
        throw PreviewFailure("Unsupported image.")
      }
      resource = Resource(bytes, mime: mime, size: image.pixels)
    }
    Self.cache.setObject(resource, forKey: key, cost: bytes.count)
    return resource
  }

  func webView(_ webView: WKWebView, start urlSchemeTask: WKURLSchemeTask) {
    guard let url = urlSchemeTask.request.url else {
      urlSchemeTask.didFailWithError(PreviewFailure("Missing image URL."))
      return
    }
    let key = ObjectIdentifier(urlSchemeTask)
    let read = BlockOperation()
    pending[key] = read
    read.addExecutionBlock { [weak self, weak read] in
      guard let self, let read, !read.isCancelled else { return }
      let result = Result {
        try self.image(url, operation: read) { size in
          DispatchQueue.main.async {
            guard self.pending[key] === read else { return }
            webView.callAsyncJavaScript(
              "previewImageSize(url, width, height)",
              arguments: ["url": url.absoluteString, "width": size.width, "height": size.height],
              in: nil, in: .page, completionHandler: nil)
          }
        }
      }
      DispatchQueue.main.async {
        guard self.pending.removeValue(forKey: key) === read else { return }
        switch result {
        case .success(let image):
          urlSchemeTask.didReceive(
            URLResponse(
              url: url, mimeType: image.mime, expectedContentLength: image.data.count,
              textEncodingName: nil))
          urlSchemeTask.didReceive(image.data)
          urlSchemeTask.didFinish()
        case .failure(let error):
          urlSchemeTask.didFailWithError(error)
        }
      }
    }
    reads.addOperation(read)
  }

  func webView(_ webView: WKWebView, stop urlSchemeTask: WKURLSchemeTask) {
    pending.removeValue(forKey: ObjectIdentifier(urlSchemeTask))?.cancel()
  }
}
