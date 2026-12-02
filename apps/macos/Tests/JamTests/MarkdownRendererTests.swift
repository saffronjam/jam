import AppKit
import WebKit

struct MarkdownRendererTests {
  @MainActor static func run() throws {
    let configuration = WKWebViewConfiguration()
    configuration.websiteDataStore = .nonPersistent()
    let view = WKWebView(
      frame: NSRect(x: 0, y: 0, width: 800, height: 600),
      configuration: configuration)
    let document = URL(fileURLWithPath: "assets/file-preview/preview.html").standardizedFileURL
    view.loadFileURL(document, allowingReadAccessTo: document.deletingLastPathComponent())
    try wait("load the bundled Markdown renderer") { !view.isLoading && view.url == document }

    let source = """
      # Offscreen

      | Left | Right |
      | --- | --- |
      | One | Two |

      <p align="center">Caption</p>

      ```mermaid
      flowchart LR
        Start --> Finish
      ```
      """
    var rendered: Result<Any, Error>?
    view.callAsyncJavaScript(
      """
      await renderMarkdown(source, true, "/README.md");
      return [
        document.querySelector("main h1")?.textContent,
        document.querySelector("tbody td:last-child")?.textContent,
        document.querySelector('p[align="center"]')?.textContent,
        document.querySelector("figure svg")?.textContent.includes("Finish") ? "diagram" : ""
      ];
      """, arguments: ["source": source], in: nil, in: .page
    ) { rendered = $0 }
    try wait("render the Markdown document") { rendered != nil }
    let values = try rendered?.get() as? [String]
    assert(
      values == ["Offscreen", "Two", "Caption", "diagram"], "Rendered \(String(describing: values))"
    )
    assert(view.window == nil && !NSApp.isActive)
  }

  @MainActor private static func wait(_ action: String, until ready: () -> Bool) throws {
    let deadline = ProcessInfo.processInfo.systemUptime + 15
    while !ready() {
      if ProcessInfo.processInfo.systemUptime >= deadline {
        throw NSError(
          domain: "MarkdownRendererTests", code: 1,
          userInfo: [NSLocalizedDescriptionKey: "Timed out waiting to \(action)"])
      }
      RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.01))
    }
  }
}
