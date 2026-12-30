import AppKit
import CJam
import SwiftUI

/// UI state stays on the main thread. Native search only queues work and returns small summaries.
final class WorkspaceFinder: ObservableObject {
  weak var store: Store?
  @Published var query = ""
  @Published var count = 0
  @Published var ordinal = 0
  @Published var spinning = false
  @Published var message = ""
  private var generation: UInt64 = 0
  private var timer: Timer?
  private var pending: DispatchWorkItem?
  private var started = Date()
  private weak var view: TerminalNSView?
  private var observedRevision: Int?
  var hasSettledResults: Bool { pending == nil && settled }
  private var settled = false

  init(store: Store) { self.store = store }
  func toggle() { if store?.showFind == true { close() } else { open() } }
  func open(animated: Bool = true) {
    guard let store, let pane = store.terminalViews.existing(store.focus) else { return }
    if view !== pane { query = "" }
    view = pane
    withAnimation(animated ? Self.animation : nil) { store.showFind = true }
    timer?.invalidate()
    timer = Timer.scheduledTimer(withTimeInterval: 0.05, repeats: true) { [weak self] _ in
      self?.poll()
    }
    update()
  }
  func close(restoreFocus: Bool = true) {
    pending?.cancel()
    pending = nil
    timer?.invalidate()
    timer = nil
    _ = view?.find(["action": "cancel"])
    spinning = false
    if let store {
      withAnimation(Self.animation) { store.showFind = false }
      if restoreFocus { store.focusTerminal() }
    }
  }
  static let motionDuration = 0.2
  static let motionCurve = UnitCurve.bezier(
    startControlPoint: UnitPoint(x: 0.22, y: 1), endControlPoint: UnitPoint(x: 0.36, y: 1))
  static var animation: Animation? {
    NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
      ? nil : .timingCurve(motionCurve, duration: motionDuration)
  }
  func update() {
    pending?.cancel()
    pending = nil
    _ = view?.find(["action": "cancel"])
    settled = false
    count = 0
    ordinal = 0
    spinning = false
    message = ""
    guard store?.showFind == true, !query.isEmpty else {
      return
    }
    let item = DispatchWorkItem { [weak self] in self?.start() }
    pending = item
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.04, execute: item)
  }
  private func start() {
    pending = nil
    guard let store, store.showFind, !query.isEmpty else { return }
    generation += 1
    started = Date()
    settled = false
    spinning = false
    observedRevision = nil
    _ = view?.find(["action": "start", "id": generation, "query": query])
  }
  private func poll() {
    guard let store, store.showFind, !query.isEmpty, pending == nil, let view,
      view.pane == store.focus
    else { return }
    let result = view.find(["action": "poll"])
    let busy = result["id"] as? UInt64 != generation || result["busy"] as? Bool == true
    spinning = busy && Date().timeIntervalSince(started) > 0.12
    guard !busy else { return }
    if result["stale"] as? Bool == true {
      start()
      return
    }
    count = result["count"] as? Int ?? 0
    message = result["error"] as? String ?? ""
    if !settled {
      settled = true
      observedRevision = result["snapshot_revision"] as? Int
      if count > 0 {
        choose(min(count - 1, max(0, ordinal - 1)))
      } else {
        ordinal = 0
      }
    }
    if (result["revision"] as? Int != observedRevision || !message.isEmpty)
      && Date().timeIntervalSince(started) > 0.75
    {
      start()
    }
  }
  func next(_ direction: Int) {
    guard settled, count > 0 else { return }
    choose((max(0, ordinal - 1) + direction + count) % count)
  }
  private func choose(_ index: Int) {
    ordinal = index + 1
    _ = view?.find(["action": "select", "id": generation, "index": index])
  }
}

extension View {
  func paneFindStyle(compact: Bool = false) -> some View {
    buttonStyle(.plain).padding(.horizontal, 10).padding(.vertical, compact ? 6 : 10)
      .frame(maxWidth: 360)
      .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 10))
      .overlay(RoundedRectangle(cornerRadius: 10).stroke(.primary.opacity(0.12)))
      .shadow(color: .black.opacity(0.2), radius: 12, y: 5)
      .padding(.horizontal, 8).padding(.vertical, compact ? 2 : 8)
      .transition(.move(edge: .top).combined(with: .opacity))
  }
}

struct WorkspaceFindBar: View {
  @ObservedObject var finder: WorkspaceFinder
  @FocusState private var focused: Bool
  var body: some View {
    HStack(spacing: 9) {
      Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
      TextField("Find in pane…", text: $finder.query)
        .textFieldStyle(.plain).focused($focused)
        .accessibilityLabel("Find in pane history")
        .onChange(of: finder.query) { _, _ in finder.update() }
        .onSubmit { finder.next(1) }
      if finder.spinning { ProgressView().controlSize(.small).frame(width: 16, height: 16) }
      Text(finder.query.isEmpty ? "" : "\(finder.ordinal)/\(finder.count)")
        .font(.caption.monospacedDigit()).foregroundStyle(.secondary)
      Button {
        finder.next(-1)
      } label: {
        Image(systemName: "chevron.up")
      }
      .help("Previous match (Shift-Return)").disabled(finder.count == 0)
      Button {
        finder.next(1)
      } label: {
        Image(systemName: "chevron.down")
      }
      .help("Next match (Return)").disabled(finder.count == 0)
      Button {
        finder.close()
      } label: {
        Image(systemName: "xmark")
      }.help("Close find (Escape)")
    }
    .paneFindStyle(compact: true)
    .help(
      finder.message.isEmpty ? "Searches this pane’s history" : finder.message
    )
    .onAppear { DispatchQueue.main.async { focused = true } }
    .onExitCommand { finder.close() }
  }
}

extension TerminalNSView {
  func find(_ request: [String: Any]) -> [String: Any] {
    guard let handle, let data = try? JSONSerialization.data(withJSONObject: request),
      let json = String(data: data, encoding: .utf8)
    else { return [:] }
    let result = nativeString(jam_view_find(handle, json))
    return (try? JSONSerialization.jsonObject(with: Data(result.utf8)) as? [String: Any]) ?? [:]
  }
}
