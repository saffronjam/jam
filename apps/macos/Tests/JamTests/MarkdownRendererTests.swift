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
    rendered = nil
    view.callAsyncJavaScript(
      """
      await renderDocument(source, true, "/docs/index.HTML");
      const search = document.querySelector("input");
      search.value = "one";
      search.dispatchEvent(new Event("input"));
      return [
        document.querySelector("h1").textContent,
        document.querySelector("a").href,
        document.querySelector("img").src,
        String(document.querySelector("article:last-child").hidden),
        String(document.querySelectorAll("script,iframe,[onerror]").length)
      ];
      """,
      arguments: [
        "source": """
        <h1>Gallery</h1><a href="test file.md">Read</a>
        <img src="local.png" onerror="document.body.remove()">
        <input type="search" data-jam-filter="list">
        <main id="list"><article>One</article><article>Two</article></main>
        <script>document.body.remove()</script><iframe></iframe>
        """
      ], in: nil, in: .page
    ) { rendered = $0 }
    try wait("render a static HTML gallery") { rendered != nil }
    let html = try rendered?.get() as? [String]
    assert(
      html == [
        "Gallery", "jam-file://preview/docs/test%20file.md", "jam-image://preview/?path=local.png",
        "true", "0",
      ])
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
