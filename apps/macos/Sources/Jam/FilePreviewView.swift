import AppKit
import ImageIO
import SwiftUI

actor PreviewImage {
  private let source: CGImageSource
  let type: String
  let pixels: CGSize
  let frames: Int
  private var still: CGImage?

  init(_ data: Data, allowedTypes: Set<String>) throws {
    guard
      let source = CGImageSourceCreateWithData(
        data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary),
      let type = CGImageSourceGetType(source) as String?, allowedTypes.contains(type),
      let props = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
      let w = props[kCGImagePropertyPixelWidth] as? Int,
      let h = props[kCGImagePropertyPixelHeight] as? Int,
      w > 0, h > 0
    else { throw PreviewFailure("Unable to decode this image.") }
    guard w <= 64_000_000 / h else {
      throw PreviewFailure("Images up to 64 megapixels can be previewed.")
    }
    self.source = source
    self.type = type
    let rotated = (5...8).contains(props[kCGImagePropertyOrientation] as? Int ?? 1)
    self.pixels = CGSize(width: rotated ? h : w, height: rotated ? w : h)
    self.frames = type == "com.compuserve.gif" ? CGImageSourceGetCount(source) : 1
  }

  func frame(_ index: Int, size: Int) -> (CGImage, Double)? {
    if let still, max(still.width, still.height) >= size { return (still, 0) }
    let options: [CFString: Any] = [
      kCGImageSourceCreateThumbnailFromImageAlways: true,
      kCGImageSourceCreateThumbnailWithTransform: true, kCGImageSourceThumbnailMaxPixelSize: size,
      kCGImageSourceShouldCacheImmediately: true,
    ]
    guard let image = CGImageSourceCreateThumbnailAtIndex(source, index, options as CFDictionary)
    else {
      return nil
    }
    if frames == 1 {
      if image.width * image.height <= 4_000_000 { still = image }
      return (image, 0)
    }
    let props = CGImageSourceCopyPropertiesAtIndex(source, index, nil) as? [CFString: Any]
    let gif = props?[kCGImagePropertyGIFDictionary] as? [CFString: Any]
    let seconds =
      (gif?[kCGImagePropertyGIFUnclampedDelayTime] ?? gif?[kCGImagePropertyGIFDelayTime]) as? Double
      ?? 0.1
    return (image, max(0.02, min(60, seconds)))
  }
}

private struct FileImageCanvas: View {
  let image: PreviewImage
  let actualSize: Bool
  let model: FilePreview
  let expanded: Bool
  let visible: Bool
  @Environment(\.displayScale) private var scale
  @State private var bitmap: CGImage?
  @State private var failed = false
  @State private var windowVisible = true

  var body: some View {
    GeometryReader { g in
      let ratio =
        actualSize
        ? 1 / scale
        : min(g.size.width / image.pixels.width, g.size.height / image.pixels.height, 1 / scale)
      let size = CGSize(
        width: max(1, image.pixels.width * ratio), height: max(1, image.pixels.height * ratio))
      let dimension = max(1, Int(ceil(max(size.width, size.height) * scale)))
      Group {
        if let bitmap {
          PreviewImageViewport(
            bitmap: bitmap, size: size, viewport: g.size, model: model, expanded: expanded)
        } else if failed {
          Text("Unable to decode this image.").foregroundStyle(.secondary)
        } else {
          ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        }
      }
      .background(PreviewVisibility(visible: $windowVisible))
      .task(id: visible && windowVisible ? dimension : 0) {
        guard visible && windowVisible else { return }
        var index = 0
        repeat {
          guard !Task.isCancelled else { return }
          let decoded = await image.frame(index, size: dimension)
          guard !Task.isCancelled else { return }
          guard let (frame, delay) = decoded else {
            failed = true
            return
          }
          bitmap = frame
          if image.frames <= 1 { return }
          do { try await Task.sleep(for: .seconds(delay)) } catch { return }
          index = (index + 1) % image.frames
        } while !Task.isCancelled
      }
    }
  }
}

private struct PreviewImageViewport: NSViewRepresentable {
  let bitmap: CGImage
  let size: CGSize
  let viewport: CGSize
  let model: FilePreview
  let expanded: Bool

  final class Canvas: NSView {
    override var isFlipped: Bool { true }
    let picture = CALayer()
    var initialPosition: CGPoint?
    var drag: CGPoint?
    var observer: NSObjectProtocol?
    override init(frame: NSRect) {
      super.init(frame: frame)
      wantsLayer = true
      picture.contentsGravity = .resize
      picture.actions = ["contents": NSNull(), "position": NSNull(), "bounds": NSNull()]
      layer?.addSublayer(picture)
    }
    required init?(coder: NSCoder) { nil }
    override func mouseDown(with event: NSEvent) {
      guard let clip = enclosingScrollView?.contentView else { return }
      drag = event.locationInWindow
      initialPosition = clip.bounds.origin
    }
    override func mouseDragged(with event: NSEvent) {
      guard let drag, let initialPosition, let clip = enclosingScrollView?.contentView else {
        return
      }
      let now = event.locationInWindow
      let wanted = CGRect(
        origin: CGPoint(
          x: initialPosition.x - (now.x - drag.x), y: initialPosition.y + (now.y - drag.y)),
        size: clip.bounds.size)
      clip.scroll(to: clip.constrainBoundsRect(wanted).origin)
      enclosingScrollView?.reflectScrolledClipView(clip)
    }
    deinit { if let observer { NotificationCenter.default.removeObserver(observer) } }
  }
  func makeNSView(context: Context) -> NSScrollView {
    let scroll = NSScrollView()
    scroll.drawsBackground = false
    scroll.hasHorizontalScroller = true
    scroll.hasVerticalScroller = true
    scroll.autohidesScrollers = true
    scroll.scrollerStyle = .overlay
    let canvas = Canvas(frame: .zero)
    scroll.documentView = canvas
    let saved = model.imageOrigin
    DispatchQueue.main.async { [weak model, expanded] in
      let clip = scroll.contentView
      clip.scroll(
        to: clip.constrainBoundsRect(CGRect(origin: saved, size: clip.bounds.size)).origin)
      scroll.reflectScrolledClipView(clip)
      if !expanded {
        clip.postsBoundsChangedNotifications = true
        canvas.observer = NotificationCenter.default.addObserver(
          forName: NSView.boundsDidChangeNotification, object: clip, queue: .main
        ) { [weak model, weak clip] _ in
          if let point = clip?.bounds.origin { model?.imageOrigin = point }
        }
      }
    }
    return scroll
  }
  func updateNSView(_ scroll: NSScrollView, context: Context) {
    guard let canvas = scroll.documentView as? Canvas else { return }
    let document = CGSize(
      width: max(viewport.width, size.width), height: max(viewport.height, size.height))
    canvas.setFrameSize(document)
    canvas.picture.frame = CGRect(
      x: (document.width - size.width) / 2, y: (document.height - size.height) / 2,
      width: size.width, height: size.height)
    canvas.picture.contents = bitmap
  }
}

private struct PreviewVisibility: NSViewRepresentable {
  @Binding var visible: Bool
  final class View: NSView {
    var change: ((Bool) -> Void)?
    var observer: NSObjectProtocol?
    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      if let observer {
        NotificationCenter.default.removeObserver(observer)
        self.observer = nil
      }
      func update() { change?(window?.occlusionState.contains(.visible) == true) }
      if let window {
        observer = NotificationCenter.default.addObserver(
          forName: NSWindow.didChangeOcclusionStateNotification, object: window, queue: .main
        ) { [weak self] _ in
          self?.change?(self?.window?.occlusionState.contains(.visible) == true)
        }
      }
      update()
    }
    deinit { if let observer { NotificationCenter.default.removeObserver(observer) } }
  }
  func makeNSView(context: Context) -> View {
    let view = View()
    view.change = { value in DispatchQueue.main.async { visible = value } }
    return view
  }
  func updateNSView(_ view: View, context: Context) {}
}

// Keep the filename and actions on the first row. The mode picker can
// move below them when a narrow drawer would clip the trailing buttons.
private struct PreviewHeader: Layout {
  private func frames(_ views: Subviews, width: CGFloat) -> [CGRect] {
    let actions = views[views.count - 1].sizeThatFits(.unspecified)
    let mode = views.count == 3 ? views[1].sizeThatFits(.unspecified) : .zero
    let gap: CGFloat = 8
    let remaining = width - actions.width - gap
    let wrap = mode.width > 0 && remaining < mode.width + gap + 56
    let titleWidth = max(0, remaining - (wrap || mode.width == 0 ? 0 : mode.width + gap))
    let title = views[0].sizeThatFits(.init(width: titleWidth, height: nil))
    let height = max(title.height, actions.height, wrap ? 0 : mode.height)
    var result = [
      CGRect(x: 0, y: (height - title.height) / 2, width: titleWidth, height: title.height)
    ]
    if views.count == 3 {
      let x = wrap ? (width - mode.width) / 2 : titleWidth + gap
      let y = wrap ? height + gap : (height - mode.height) / 2
      result.append(CGRect(origin: CGPoint(x: x, y: y), size: mode))
    }
    let origin = CGPoint(x: width - actions.width, y: (height - actions.height) / 2)
    result.append(CGRect(origin: origin, size: actions))
    return result
  }

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    let width =
      proposal.width ?? subviews.reduce(0) { $0 + $1.sizeThatFits(.unspecified).width + 8 }
    return CGSize(width: width, height: frames(subviews, width: width).map(\.maxY).max() ?? 0)
  }

  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
  ) {
    for (view, frame) in zip(subviews, frames(subviews, width: bounds.width)) {
      let point = CGPoint(x: bounds.minX + frame.minX, y: bounds.minY + frame.minY)
      view.place(at: point, proposal: ProposedViewSize(frame.size))
    }
  }
}

struct FilePreviewView: View {
  @ObservedObject var model: FilePreview
  @ObservedObject var store: Store
  var expanded = false
  @StateObject private var finder = PreviewFinder()
  @State private var expandedLinks: [FilePreview] = []
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    // The drawer travels with its tab. The sheet gets a fresh history on
    // each presentation, even when both start with the same document.
    let links = expanded ? $expandedLinks : $model.drawerLinks
    let current = links.wrappedValue.last ?? model
    ZStack {
      ForEach([model] + links.wrappedValue) { page in
        FilePreviewPage(
          model: page, store: store, finder: finder, expanded: expanded, canGoBack: page !== model,
          back: {
            guard links.wrappedValue.last === page else { return }
            links.wrappedValue.removeLast().cancel()
          },
          open: { path in
            guard (links.wrappedValue.last ?? model) === page else { return }
            let next = FilePreview(reader: page.reader, location: PreviewLocation(path: path))
            links.wrappedValue.append(next)
            next.load()
          }
        )
        // Keep the underlying WKWebView, including its scroll and search state.
        .environment(\.previewFinder, page === current ? finder : nil)
        .opacity(page === current ? 1 : 0)
        .allowsHitTesting(page === current)
        .accessibilityHidden(page !== current)
      }
    }
    .background(PreviewFocusArea(finder: finder))
    .onAppear {
      if expanded { model.expandedFinder = finder } else { model.drawerFinder = finder }
    }
    .onChange(of: current.id, initial: true) { _, _ in
      finder.close()
      finder.current = current
    }
    .onChange(of: store.expandedPreview?.id) { _, _ in finder.close() }
    .onDisappear {
      finder.selected = false
      finder.close()
    }
    .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: current.id)
  }
}

private struct FilePreviewPage: View {
  @ObservedObject var model: FilePreview
  @ObservedObject var store: Store
  @ObservedObject var finder: PreviewFinder
  let expanded: Bool
  let canGoBack: Bool
  let back: () -> Void
  let open: (String) -> Void
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.previewFinder) private var activeFinder
  @State private var overlayActualSize = false
  @State private var expandedMode: DocumentMode?
  @State private var expandedTextSize: Int?
  private var textSize: Binding<Int> {
    expanded
      ? Binding(get: { expandedTextSize ?? model.drawerTextSize }, set: { expandedTextSize = $0 })
      : $model.drawerTextSize
  }
  private var showsTextSize: Bool {
    rawText && !(expanded && showingChanges && model.gitChange != .new)
  }
  @State private var showingChanges = false
  @State private var documentError: String?
  @State private var dismissedWarning: UUID?
  @State private var showBrowserLabel = false
  private var interactive: Bool {
    model.info?.documentName == "HTML" && store.config?.htmlPreviewJavaScript == true
  }
  private var browserFile: String? {
    guard canEdit, let file = model.info, file.documentName == "HTML",
      WorkspaceSelection.endpoint(of: model.reader.pane).isEmpty
    else { return nil }
    return file.path
  }

  private func openInBrowser(_ path: String) {
    // Resolve the default web browser even if an editor owns HTML files.
    let workspace = NSWorkspace.shared
    guard let browser = workspace.urlForApplication(toOpen: URL(string: "https://example.invalid")!)
    else {
      store.error = "No default web browser is configured."
      return
    }
    Task {
      do {
        _ = try await workspace.open(
          [URL(fileURLWithPath: path)], withApplicationAt: browser, configuration: .init())
      } catch {
        store.error = "Could not open the file in your browser. \(error.localizedDescription)"
      }
    }
  }

  private var actualSize: Bool { expanded ? overlayActualSize : model.drawerActualSize }
  private var documentMode: Binding<DocumentMode> {
    expanded
      ? Binding(get: { expandedMode ?? model.documentMode }, set: { expandedMode = $0 })
      : $model.documentMode
  }
  private var rawText: Bool {
    guard case .text = model.content else { return false }
    return model.info?.canFormatDocument != true || documentMode.wrappedValue == .raw
  }
  private var canExpand: Bool {
    guard !model.busy, model.error == nil, let content = model.content else { return false }
    if case .unsupported = content { return false }
    return true
  }
  private var canEdit: Bool {
    guard canExpand, case .text = model.content else { return false }
    return model.info != nil
  }
  private var gitFile: PreviewInfo? {
    rawText
      && store.capabilitiesByEndpoint[WorkspaceSelection.endpoint(of: model.reader.pane)]?.contains(
        "file_preview_git") == true
      ? model.info : nil
  }
  var body: some View {
    VStack(spacing: 0) {
      PreviewHeader {
        HStack(spacing: 8) {
          if canGoBack {
            Button(action: back) { Image(systemName: "chevron.backward") }
              .accessibilityLabel("Back").help("Back")
          } else if !expanded {
            Image(systemName: "doc").accessibilityHidden(true)
          }
          Text(((model.info?.path ?? model.location.path) as NSString).lastPathComponent)
            .fontWeight(.medium).lineLimit(1).truncationMode(.middle)
            .help(model.info?.path ?? model.location.path)
            .frame(maxWidth: .infinity, alignment: .leading)
            .overlay {
              if !expanded { PaneDragHandle(pane: PreviewDock.pane, store: store) }
            }
        }
        if case .text = model.content, let file = model.info, file.canFormatDocument,
          let name = file.documentName
        {
          Picker("\(name) view", selection: documentMode) {
            Text("Raw").tag(DocumentMode.raw)
            Text("Formatted").tag(DocumentMode.formatted)
          }.pickerStyle(.segmented).labelsHidden().fixedSize().controlSize(.small)
            .tint(Color(nsColor: store.theme.segmentFill))
        }
        HStack(spacing: 8) {
          if gitFile != nil, model.gitChange != nil {
            Button {
              if expanded {
                showingChanges.toggle()
              } else {
                model.openShowingChanges = true
                store.expandedPreview = model
              }
            } label: {
              Image(systemName: "square.split.2x1").foregroundStyle(
                expanded && showingChanges ? Color(nsColor: store.theme.accent) : .primary)
            }.accessibilityLabel(expanded && showingChanges ? "Show file" : "Show Git changes")
              .help(expanded && showingChanges ? "Show file" : "Show Git changes")
          }
          if showsTextSize {
            Menu {
              Picker("Text size", selection: textSize) {
                ForEach(12...20, id: \.self) { size in Text("\(size) px").tag(size) }
              }.pickerStyle(.inline)
            } label: {
              Text("\(textSize.wrappedValue) px").monospacedDigit()
                .padding(.horizontal, 6).padding(.vertical, 2)
                .background(Color.primary.opacity(0.08), in: RoundedRectangle(cornerRadius: 4))
            }
            .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
            .accessibilityLabel("Text size").help("Text size")
          }
          if case .image = model.content {
            Button {
              if expanded { overlayActualSize.toggle() } else { model.drawerActualSize.toggle() }
            } label: {
              Text(actualSize ? "Fit" : "100%").padding(.horizontal, 6).padding(.vertical, 2)
                .background(Color.primary.opacity(0.08), in: RoundedRectangle(cornerRadius: 4))
            }
            .help(actualSize ? "Fit image" : "View actual pixels")
          }
          if let path = browserFile {
            Button {
              openInBrowser(path)
            } label: {
              HStack(spacing: 5) {
                Image(systemName: "globe")
                if showBrowserLabel { Text("Open in browser").font(.caption) }
              }
            }
            .accessibilityLabel("Open in browser").help("Open in browser")
          }
          if canEdit || !canExpand {
            Button {
              store.editPreview(model)
            } label: {
              Image(systemName: "square.and.pencil")
            }
            .disabled(!canEdit)
            .accessibilityLabel("Edit in terminal").help("Edit in terminal")
          }
          if !expanded {
            Button {
              model.openShowingChanges = false
              store.expandedPreview = model
            } label: {
              Image(systemName: "arrow.up.left.and.arrow.down.right")
            }
            .disabled(!canExpand)
            .accessibilityLabel("Expand preview").help("Expand preview")
          }
          Button {
            if expanded { store.expandedPreview = nil } else { store.closePreview() }
          } label: {
            Image(systemName: "xmark")
          }.accessibilityLabel("Close preview").help("Close preview")
        }.fixedSize()
      }.buttonStyle(.plain).padding(.horizontal, 12).padding(.vertical, expanded ? 10 : 4)
        .frame(minHeight: 34)
        .background(expanded ? Color.clear : store.theme.paneHeader)
        .animation(
          reduceMotion ? nil : WorkspaceFinder.animation, value: model.info?.canFormatDocument
        )
        .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: showsTextSize)
        .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: browserFile)
        .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: showBrowserLabel)
        .onGeometryChange(for: Bool.self, of: { $0.size.width > 460 }) {
          showBrowserLabel = $0
        }
      Divider()
      ZStack(alignment: .topTrailing) {
        if let error = model.error {
          VStack(spacing: 8) {
            Text(error).foregroundStyle(.secondary)
            Text(model.info?.path ?? model.location.path).font(.caption).textSelection(.enabled)
            if store.capabilitiesByEndpoint[WorkspaceSelection.endpoint(of: model.reader.pane)]?
              .contains("file_preview") == true
            {
              Button("Reload") { model.load() }
            }
          }.padding().frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if let content = model.content {
          switch content {
          case .unsupported:
            Text("This binary file has no preview.").foregroundStyle(.secondary)
              .frame(maxWidth: .infinity, maxHeight: .infinity)
          case .text(let page):
            if model.info?.canFormatDocument == true, documentMode.wrappedValue == .formatted {
              if let documentError {
                Text(documentError).foregroundStyle(.secondary).padding()
                  .frame(maxWidth: .infinity, maxHeight: .infinity)
              } else if let file = model.info, file.isTable {
                if expanded || store.expandedPreview !== model {
                  PreviewStreamView(
                    model: model, file: file, expanded: expanded, table: file.documentName
                  ).id(file.version)
                } else {
                  Color.clear
                }
              } else if let file = model.info {
                PreviewMarkdown(
                  page: page, file: file, reader: model.reader, interactive: interactive,
                  openFile: open
                ) {
                  documentError = $0
                }.id(interactive)
              } else {
                Color.clear
              }
            } else if expanded && showingChanges, case .modified(let blob) = model.gitChange,
              let file = model.info
            {
              GitComparisonView(
                model: model, file: file, page: page, blob: blob, theme: store.theme)
            } else {
              if expanded && showingChanges && model.gitChange == .new {
                Text("New file").font(.caption.weight(.semibold))
                  .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 12).padding(
                    .vertical, 7)
                Divider()
              }
              FileTextCanvas(
                page: page, model: model, expanded: expanded, textSize: textSize.wrappedValue,
                visible: expanded || store.expandedPreview == nil, theme: store.theme
              )
              .overlay(alignment: .top) {
                if let file = model.info, let name = file.documentName, !file.canFormatDocument,
                  dismissedWarning != page.id
                {
                  let limit = file.formatLimit / 1024 / 1024
                  WarningToast(
                    message: "\(name) over \(limit) MiB opens in Raw view.",
                    retry: nil, dismiss: { dismissedWarning = page.id }, persistent: true
                  )
                  .padding(8)
                  .transition(.move(edge: .top).combined(with: .opacity))
                }
              }
              .animation(reduceMotion ? nil : .easeOut(duration: 0.2), value: dismissedWarning)
              .clipped()
            }
          case .image(let image):
            FileImageCanvas(
              image: image, actualSize: actualSize, model: model, expanded: expanded,
              visible: expanded || store.expandedPreview == nil
            )
            .id(ObjectIdentifier(image))
          case .pdf(let file):
            if expanded || store.expandedPreview !== model {
              PreviewStreamView(model: model, file: file, expanded: expanded, table: nil)
                .id(file.version)
            } else {
              Color.clear
            }
          case .webm(let file):
            if expanded || store.expandedPreview == nil {
              WebMPreview(model: model, file: file).id(file.version)
            } else {
              Color.clear
            }
          case .movie(let movie):
            if expanded || store.expandedPreview == nil {
              PreviewMovieView(movie: movie)
            } else {
              Color.clear
            }
          }
        } else {
          ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        if finder.open && activeFinder != nil {
          PreviewFindBar(finder: finder)
        }
      }
    }
    .background(Color(nsColor: store.theme.background))
    .task(id: gitFile?.version) { if let file = gitFile { await model.inspectGit(file) } }
    .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: finder.open)
    .onChange(of: showingChanges) { _, _ in finder.close() }
    .onChange(of: interactive) { _, _ in
      activeFinder?.close()
      documentError = nil
    }
    .onChange(of: documentMode.wrappedValue) { _, mode in
      finder.close()
      documentError = nil
      if mode == .formatted { showingChanges = false }
    }
    .onDisappear {
      if !expanded, store.expandedPreview !== model {
        if case .movie(let movie) = model.content { movie.player.pause() }
        if case .webm = model.content { model.streamView?.pauseAllMediaPlayback() }
      }
    }
    .onAppear {
      if expanded {
        expandedMode = model.documentMode
        showingChanges = model.openShowingChanges
      }
      if !expanded, model.needsRefresh {
        model.needsRefresh = false
        model.load(ifChanged: true)
      }
    }
  }
}
