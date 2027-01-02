import AppKit
import CJam
import SwiftUI

struct JamCommand: Identifiable {
  let id: String
  let title: String
  static let all: [JamCommand] = [
    .init(id: "find", title: "Find in Pane History"),
    .init(id: "find_next", title: "Find Next"),
    .init(id: "find_previous", title: "Find Previous"),
    .init(id: "palette", title: "Command Palette"),
    .init(id: "new_workspace", title: "New Workspace"),
    .init(id: "open_workspace", title: "Open Workspace"),
    .init(id: "new_tab", title: "New Tab"), .init(id: "split_right", title: "Split Right"),
    .init(id: "split_down", title: "Split Down"),
    .init(id: "new_worktree", title: "New Worktree"),
    .init(id: "open_worktree", title: "Open Worktree"),
    .init(id: "close_pane", title: "Close Pane"),
    .init(id: "close_workspace", title: "Close Workspace"),
    .init(id: "settings", title: "Settings"),
    .init(id: "agent_integrations", title: "Agent Integrations"),
  ]
}
struct JamConfig: Codable, Equatable {
  enum CodingKeys: String, CodingKey {
    case worktreesDirectory = "worktrees_directory"
    case bindings
    case enabledAgents = "enabled_agents"
    case agentModels = "agent_models"
    case resumeInterruptedWork = "resume_interrupted_work"
    case maxAgentsPerCoordinator = "max_agents_per_coordinator"
    case appearance
    case closeEmptyWorkspaces = "close_empty_workspaces"
    case closeEmptyTabs = "close_empty_tabs"
    case allowWorkspaceDeletion = "allow_workspace_deletion"
    case copyOnSelect = "copy_on_select"
    case htmlPreviewJavaScript = "html_preview_javascript"
    case automaticCheckUpdates = "automatic_check_updates"
  }
  var worktreesDirectory: String
  var bindings: [String: [String]]
  var copyOnSelect: Bool = true
  var htmlPreviewJavaScript = false
  var automaticCheckUpdates = true
  var enabledAgents = ["claude", "codex"]
  var agentModels: [String: AgentModelSettings] = [:]
  var maxAgentsPerCoordinator = 8
  var resumeInterruptedWork = true
  var appearance = "system"
  var closeEmptyWorkspaces = false
  var closeEmptyTabs = true
  var allowWorkspaceDeletion = true
  static var defaults: JamConfig {
    (try? load("defaults"))
      ?? JamConfig(worktreesDirectory: "~/wt/{{repo}}/{{worktree}}", bindings: [:])
  }
  static func load(_ request: String = "get") throws -> JamConfig {
    let raw = nativeString(jam_config(request))
    let data = Data(raw.utf8)
    if let error = (try? JSONSerialization.jsonObject(with: data) as? [String: Any])?["error"]
      as? String
    {
      throw NSError(domain: error, code: 1)
    }
    return try JSONDecoder().decode(Self.self, from: data)
  }
  func save() throws {
    let text = String(decoding: try JSONEncoder().encode(self), as: UTF8.self)
    let raw = nativeString(jam_config(text))
    if let error = (try? JSONSerialization.jsonObject(with: Data(raw.utf8)) as? [String: Any])?[
      "error"] as? String
    {
      throw NSError(domain: error, code: 1)
    }
  }
}
extension Store {
  func selectMachine(_ endpoint: String) {
    if let workspace = displayedWorkspaces.first(where: {
      WorkspaceSelection.endpoint(of: $0.id) == endpoint
    }) {
      select(workspace.id)
      return
    }
    if !selected.isEmpty && surface == .terminals { selections[selected] = (tab, focus) }
    surface = .terminals
    selectedMachine = endpoint
    selected = ""
    tab = ""
    focus = ""
    refreshCapabilities()
    trimTerminalViews()
  }
  func select(
    _ workspace: String, tab: String? = nil, pane: String? = nil,
    surface: WorkspaceSurface = .terminals
  ) {
    if isUIPreview {
      if let tab { uiDebug?.options.selectTab(tab) }
      return
    }
    if self.surface == .terminals
      && (selections[selected]?.0 != self.tab || selections[selected]?.1 != focus)
    {
      selections[selected] = (self.tab, focus)
    }
    if selected != workspace { selected = workspace }
    self.surface = surface
    let saved = selections[workspace]
    let candidateTab = tab ?? saved?.0 ?? ""
    let targetTab =
      current?.tabs.contains(where: { $0.id == candidateTab }) == true
      ? candidateTab : current?.tabs.first?.id ?? ""
    if self.tab != targetTab { self.tab = targetTab }
    let candidate = pane ?? (tab == nil ? saved?.1 : nil) ?? ""
    let targetPane = visiblePaneIDs.contains(candidate) ? candidate : visiblePaneIDs.first ?? ""
    if focus != targetPane { focus = targetPane }
    refreshCapabilities()
    for id in visiblePaneIDs { restartPane(id, automatic: true) }
    focusTerminal()
    trimTerminalViews()
  }
  func trimTerminalViews() {
    guard !terminalTrimScheduled else { return }
    terminalTrimScheduled = true
    DispatchQueue.main.asyncAfter(deadline: .now() + 5) { [weak self] in
      self?.terminalTrimScheduled = false
      self?.trimTerminalViewsNow(keepHidden: 2)
    }
  }
  func trimTerminalViewsNow(keepHidden: Int) {
    var retained = Set(visiblePaneIDs)
    if let liftedPane { retained.insert(liftedPane) }
    terminalViews.retain(
      live: Set(panes.keys), visible: retained, capacity: retained.count + keepHidden)
  }
  func focusTerminal() {
    DispatchQueue.main.async { [weak self] in
      guard let self, MainActor.assumeIsolated({ JamContextMenu.active == nil }),
        self.editingWorkspace == nil,
        self.editingTab == nil,
        !TerminalInputGate.blocked,
        self.visiblePaneIDs.contains(self.focus),
        self.panes[self.focus]?.exited != true,
        let terminal = self.terminalViews.existing(self.focus),
        let window = terminal.window, !terminal.isHiddenOrHasHiddenAncestor,
        NSApp.keyWindow == nil || NSApp.keyWindow === window
      else { return }
      // The inline editor's owning window can temporarily stop being key when
      // its field editor closes. Use the terminal's window for the handoff.
      if window.firstResponder === terminal {
        terminal.acknowledgeFocus()
      } else {
        window.makeFirstResponder(terminal)
      }
    }
  }
  func shortcut(_ action: String) -> KeyboardShortcut? {
    guard let chord = config?.bindings[action]?.first,
      let key = chord.split(separator: "+").last?.first
    else { return nil }
    let parts = chord.split(separator: "+")
    var mods: EventModifiers = []
    if parts.contains("ctrl") { mods.insert(.control) }
    if parts.contains("shift") { mods.insert(.shift) }
    if parts.contains("alt") { mods.insert(.option) }
    if parts.contains("cmd") { mods.insert(.command) }
    return KeyboardShortcut(KeyEquivalent(key), modifiers: mods)
  }
  func execute(_ action: String) {
    if showUIDebug || (showSettings && action != "settings") { return }
    switch action {
    case "find": finder.toggle()
    case "find_next": finder.next(1)
    case "find_previous": finder.next(-1)
    case "palette": showPalette = true
    case "new_workspace": newWorkspace()
    case "open_workspace": openFolder()
    case "new_tab": newTab()
    case "split_right": split(false)
    case "split_down": split(true)
    case "new_worktree":
      if enabled(action) { showWorktree = true }
    case "open_worktree": openWorktree()
    case "close_pane":
      if !focus.isEmpty { close(focus) }
    case "close_workspace": if let w = current { closeWorkspace(w, group: w.parent == nil) }
    case "settings": openSettings()
    case "agent_integrations": showAgentIntegrations = true
    default: break
    }
  }
  func enabled(_ action: String) -> Bool {
    guard !serverBusy.contains(currentEndpoint) else { return false }
    if action == "split_right" { return !busy && canSplit(false) }
    if action == "split_down" { return !busy && canSplit(true) }
    if ["find", "find_next", "find_previous"].contains(action) { return !visiblePaneIDs.isEmpty }
    if ["palette", "new_workspace", "open_workspace", "settings", "agent_integrations"].contains(
      action)
    {
      return true
    }
    if isWorkspacePending(selected) { return false }
    if action == "new_worktree" {
      return current.map { worktreeReason($0) == nil } == true && !busy
    }
    if action == "open_worktree" {
      return current.map {
        $0.activeRepository != nil
          && capabilitiesByEndpoint[WorkspaceSelection.endpoint(of: $0.id)]?.contains(
            "workspace_containers") == true
      } == true && !busy
    }
    return current != nil && !busy
  }
  func worktreeReason(_ workspace: Workspace) -> String? {
    guard
      capabilitiesByEndpoint[WorkspaceSelection.endpoint(of: workspace.id)]?.contains(
        "workspace_containers") == true
    else {
      return "Update this machine's daemon to use workspace worktrees"
    }
    guard let context = workspace.context, context.ready else { return "Checking repository…" }
    guard context.repository != nil else { return "This folder is not a Git repository" }
    return context.createDisabledReason
  }
  func openCheckout(
    _ path: String, endpoint: String? = nil, workspace: String? = nil, branch: String? = nil
  ) {
    guard let source = workspace ?? current?.id else { return }
    beginCreation(.openWorktree(source: source, path: path), endpoint: endpoint, branch: branch)
  }
  func containerID(for workspace: String) -> String {
    workspaces.first { $0.id == workspace }?.parent ?? workspace
  }
  func openedCheckoutPaths(in workspace: String) -> Set<String> {
    let owner = containerID(for: workspace)
    var paths = Set(
      workspaces.filter { $0.parent == owner }.map { WorktreeChoices.normalized($0.path) })
    if let path = workspaces.first(where: { $0.id == owner })?.context?.checkoutPath {
      paths.insert(WorktreeChoices.normalized(path))
    }
    return paths
  }
  func openWorktree() {
    guard let w = current, w.activeRepository != nil,
      capabilitiesByEndpoint[WorkspaceSelection.endpoint(of: w.id)]?.contains(
        "workspace_containers") == true
    else { return }
    worktreePicker = WorktreePickerContext(
      workspace: w.id, name: w.name, path: w.context?.path ?? w.path,
      endpoint: WorkspaceSelection.endpoint(of: w.id))
  }
  func workspaceCloseNeedsConfirmation(_ workspace: Workspace, group: Bool) -> Bool {
    var affected: Set<String> = [workspace.id]
    if group {
      while true {
        let children = workspaces.filter { $0.parent.map(affected.contains) == true }.map(\.id)
        let previousCount = affected.count
        affected.formUnion(children)
        if affected.count == previousCount { break }
      }
    }
    let entries = workspaces.filter { affected.contains($0.id) }
    let root = entries.first { $0.id == workspace.id } ?? workspace
    let targets = [root] + entries.filter { $0.id != root.id }
    return targets.contains { target in
      var ids = target.tabs.flatMap { $0.root.ids }
      if let coordinator = target.coordinator { ids.append(coordinator.pane) }
      // Missing metadata is not evidence that a terminal has stopped.
      return ids.contains { panes[$0]?.exited != true }
    }
  }

  func closeWorkspace(_ w: Workspace, group: Bool) {
    guard !isWorkspacePending(w.id) else { return }
    if !workspaceCloseNeedsConfirmation(w, group: group) {
      beginWorkspaceRemoval(w, action: .close(group: group))
      return
    }
    presentRemovalConfirmation(w, target: .workspace(.close(group: group)))
  }
  func removeWorktree(_ w: Workspace, force: Bool = false) {
    guard config?.allowWorkspaceDeletion != false, !isWorkspacePending(w.id) else { return }
    presentRemovalConfirmation(w, target: .workspace(.delete(force: force)))
  }
  func reloadConfig() {
    do {
      let c = try JamConfig.load()
      if let configLoadError, error == configLoadError { error = "" }
      configLoadError = nil
      if c != config {
        config = c
        appUpgrade.configure(automatic: c.automaticCheckUpdates)
        applyColorScheme()
      }
    } catch {
      // Reload runs on a timer. Dismissal lasts until the error changes or clears.
      let message = "Could not load settings: \(error)"
      if configLoadError != message {
        configLoadError = message
        self.error = message
      }
      if config == nil { config = JamConfig.defaults }
    }
  }
  func installShortcuts() {
    monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .leftMouseDown]) {
      [weak self] event in
      guard let self else { return event }
      let handled = MainActor.assumeIsolated {
        if event.type == .leftMouseDown {
          if self.workspaceChanges != nil {
            if let finder = self.changesFinder { finder.selected = finder.contains(event) }
          } else if let drawer = self.previewSurface.flatMap({ self.filePreviews[$0]?.drawerFinder }
          ) {
            drawer.selected = drawer.contains(event)
            if drawer.selected && self.showFind { self.finder.close(restoreFocus: false) }
          }
          return false
        }
        return self.handleShortcut(event, keyWindow: NSApp.keyWindow)
      }
      return handled ? nil : event
    }
  }

  @MainActor func handleShortcut(_ event: NSEvent, keyWindow: NSWindow?) -> Bool {
    guard JamContextMenu.active == nil,
      self.editingWorkspace == nil,
      self.editingTab == nil, self.draggingTab == nil,
      !self.busy,
      !self.showUIDebug, !self.showSettings, !self.showAgentIntegrations, !self.showPalette,
      !self.showWorktree, self.worktreePicker == nil,
      !(event.window is NSColorPanel),
      event.window?.attachedSheet == nil, event.window == keyWindow
    else { return false }
    let flags = event.modifierFlags.intersection([.control, .shift, .option, .command])
    if usageSelection == nil, currentRemoval == nil {
      if workspaceChanges != nil {
        guard let finder = changesFinder, finder.selected else { return false }
        return finder.shortcut(event, flags: flags)
      }
      if let expandedPreview {
        return expandedPreview.expandedFinder?.shortcut(event, flags: flags) == true
      }
      if let drawer = previewSurface.flatMap({ filePreviews[$0]?.drawerFinder }), drawer.selected {
        if drawer.shortcut(event, flags: flags) { return true }
        if flags == .command && event.charactersIgnoringModifiers?.lowercased() == "f" {
          return false
        }
      }
    }
    guard event.window?.sheetParent == nil else { return false }
    // A usage popover can leave the terminal as first responder. Consume
    // Escape here before the terminal input gate discards it.
    if usageSelection != nil {
      guard event.keyCode == 53, flags.isEmpty else { return false }
      usageSelection = nil
      return true
    }
    var parts: [String] = []
    if flags.contains(.control) { parts.append("ctrl") }
    if flags.contains(.shift) { parts.append("shift") }
    if flags.contains(.option) { parts.append("alt") }
    if flags.contains(.command) { parts.append("cmd") }
    guard let key = event.charactersIgnoringModifiers?.lowercased() else { return false }
    parts.append(key)
    let keyString = parts.joined(separator: "+")
    if self.showFind {
      if event.keyCode == 53 {
        self.finder.close()
        return true
      }
      if event.keyCode == 36 || event.keyCode == 76 {
        self.finder.next(flags.contains(.shift) ? -1 : 1)
        return true
      }
      if let action = self.config?.bindings.first(where: { $0.value.contains(keyString) })?.key,
        ["find", "find_next", "find_previous"].contains(action)
      {
        self.execute(action)
        return true
      }
      return false
    }
    if let action = self.config?.bindings.first(where: { $0.value.contains(keyString) })?.key {
      if self.enabled(action) { self.execute(action) }
      return true
    }
    return false
  }
}
struct CommandPalette: View {
  @EnvironmentObject var store: Store
  @Environment(\.dismiss) var dismiss
  @State private var query = ""
  @State private var selected = 0
  @FocusState private var searching: Bool
  struct Entry: Identifiable {
    let id: String
    let title: String
    let detail: String
    let action: () -> Void
    var enabled: Bool = true
    var activity: ActivityStatus?
  }
  static func paneTitle(_ pane: Pane?) -> String {
    guard let pane else { return "Terminal" }
    let title = pane.title
    guard pane.isAIPane, let first = title.first,
      "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏⠁⠂⠄⡀⢀⠠⠐⠈✢✳✶✻✽✺✴◐◓◑◒".contains(first),
      title.dropFirst().first?.isWhitespace == true
    else { return title }
    let name = title.dropFirst().drop(while: \.isWhitespace)
    return name.isEmpty ? AgentBrand.name(pane.agentProvider ?? "") : String(name)
  }
  var entries: [Entry] {
    var all = JamCommand.all.filter { $0.id != "palette" }.map { c in
      Entry(
        id: c.id, title: c.title,
        detail: store.config?.bindings[c.id]?.joined(separator: ", ") ?? "",
        action: { store.execute(c.id) }, enabled: store.enabled(c.id))
    }
    for w in store.workspaces {
      all.append(Entry(id: w.id, title: w.name, detail: w.path, action: { store.select(w.id) }))
      if let coordinator = w.coordinator {
        all.append(
          Entry(
            id: coordinator.id, title: "Coordinator", detail: w.name,
            action: { store.openCoordinator(w.id) },
            activity: store.panes[coordinator.pane]?.activityStatus))
      }
      for t in w.tabs {
        all.append(
          Entry(id: t.id, title: t.name, detail: w.name, action: { store.select(w.id, tab: t.id) }))
        for id in t.root.ids {
          all.append(
            Entry(
              id: id, title: Self.paneTitle(store.panes[id]), detail: "\(w.name) / \(t.name)",
              action: { store.select(w.id, tab: t.id, pane: id) },
              activity: store.panes[id].flatMap { $0.isAIPane ? $0.activityStatus : nil }))
        }
      }
    }
    func matches(_ needle: String, _ haystack: String) -> Bool {
      var chars = needle.makeIterator()
      var next = chars.next()
      for c in haystack where c == next { next = chars.next() }
      return next == nil
    }
    let words = query.lowercased().split(separator: " ")
    return all.filter { e in
      let target = JamCommand.all.contains { $0.id == e.id } ? e.title : "\(e.title) \(e.detail)"
      return words.allSatisfy { matches(String($0), target.lowercased()) }
    }
  }
  func run(_ e: Entry) {
    guard e.enabled else { return }
    dismiss()
    DispatchQueue.main.async { e.action() }
  }
  var body: some View {
    VStack(spacing: 12) {
      TextField("Search commands, workspaces, tabs, and panes", text: $query)
        .focused($searching).onSubmit {
          if !entries.isEmpty { run(entries[min(selected, entries.count - 1)]) }
        }
      ScrollView {
        LazyVStack(spacing: 2) {
          ForEach(Array(entries.enumerated()), id: \.element.id) { i, e in
            Button {
              run(e)
            } label: {
              HStack {
                if let activity = e.activity {
                  ActivityIndicator(status: activity).frame(width: 10, height: 10)
                }
                Text(e.title)
                Spacer()
                Text(e.detail).font(.caption).foregroundStyle(.secondary).lineLimit(1)
              }.padding(9).contentShape(Rectangle()).background(
                i == selected ? Color(nsColor: store.theme.selectionFill) : .clear,
                in: RoundedRectangle(cornerRadius: 6))
            }.buttonStyle(.plain).disabled(!e.enabled)
          }
        }
      }
      if entries.isEmpty { Text("No matching commands").foregroundStyle(.secondary) }
    }.padding(18).frame(width: 640, height: 420).onAppear { searching = true }.onChange(of: query) {
      _, _ in selected = 0
    }.onKeyPress(.downArrow) {
      selected = min(max(0, entries.count - 1), selected + 1)
      return .handled
    }.onKeyPress(.upArrow) {
      selected = max(0, selected - 1)
      return .handled
    }.onMoveCommand { direction in
      if direction == .down {
        selected = min(max(0, entries.count - 1), selected + 1)
      } else if direction == .up {
        selected = max(0, selected - 1)
      }
    }.onExitCommand { dismiss() }
  }
}
private struct GitBranchChoice: Decodable {
  let name: String
  let reference: String
  let remote: Bool
  let checkout: String?
}

private struct WorktreeBranchPicker: NSViewRepresentable {
  @Binding var mode: WorktreeBranchMode
  @Environment(\.jamTheme) private var theme

  final class Coordinator {
    var mode: Binding<WorktreeBranchMode>

    init(_ mode: Binding<WorktreeBranchMode>) { self.mode = mode }

    @objc func selectMode(_ control: NSSegmentedControl) {
      mode.wrappedValue = control.selectedSegment == 0 ? .new : .existing
    }
  }

  func makeCoordinator() -> Coordinator { Coordinator($mode) }

  func makeNSView(context: Context) -> NSSegmentedControl {
    let control = NSSegmentedControl(
      labels: ["New branch", "Existing branch"], trackingMode: .selectOne,
      target: context.coordinator, action: #selector(Coordinator.selectMode(_:)))
    control.segmentDistribution = .fillEqually
    control.setAccessibilityLabel("Branch")
    return control
  }

  func updateNSView(_ control: NSSegmentedControl, context: Context) {
    context.coordinator.mode = $mode
    control.selectedSegment = mode == .new ? 0 : 1
    control.selectedSegmentBezelColor = theme.segmentFill
  }

  func sizeThatFits(
    _ proposal: ProposedViewSize, nsView control: NSSegmentedControl, context: Context
  )
    -> CGSize?
  {
    let ideal = control.intrinsicContentSize
    guard let width = proposal.width, width.isFinite else { return ideal }
    return CGSize(width: width, height: ideal.height)
  }
}

struct WorktreeForm: View {
  @EnvironmentObject var store: Store
  @Environment(\.dismiss) var dismiss
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var mode = WorktreeBranchMode.new
  @State private var branch = ""
  @State private var existing = ""
  @State private var base = "HEAD"
  @State private var path = ""
  @State private var branches: [GitBranchChoice] = []
  @State private var loadError: String?
  @State private var loading = false
  private var supported: Bool {
    store.capabilitiesByEndpoint[store.currentEndpoint]?.contains("worktree_branch_modes") == true
  }
  private var local: [GitBranchChoice] { branches.filter { !$0.remote } }
  private var chosen: String { mode == .new ? branch : existing }
  private var reason: String? {
    if let workspace = store.current, let reason = store.worktreeReason(workspace) { return reason }
    if mode == .new && local.contains(where: { $0.name == branch }) {
      return "This branch already exists."
    }
    if mode == .existing {
      if let loadError { return loadError }
      if !loading && local.allSatisfy({ $0.checkout != nil }) {
        return "Every local branch already has a worktree."
      }
      if let checkout = local.first(where: { $0.name == existing })?.checkout {
        return "Checked out at " + checkout
      }
    }
    return nil
  }
  private var canCreate: Bool {
    !chosen.isEmpty && reason == nil && store.enabled("new_worktree")
      && (mode == .new || local.contains { $0.name == existing && $0.checkout == nil })
  }
  var body: some View {
    VStack(alignment: .leading, spacing: 14) {
      Text("New Worktree").font(.headline)
      if supported {
        WorktreeBranchPicker(mode: $mode)
      }
      if mode == .new {
        TextField("Branch name", text: $branch)
        HStack {
          Text("Start from")
          TextField(
            "Branch, tag, or commit",
            text: Binding(
              get: {
                branches.first { $0.reference == base }?.name ?? base
              }, set: { base = $0 })
          ).accessibilityLabel("Base revision")
          if !branches.isEmpty {
            SettingsChoiceButton(
              label: "Choose base branch", selection: $base,
              options: [.init(id: "HEAD", name: "HEAD", detail: "Current checkout")]
                + branches.map {
                  .init(id: $0.reference, name: $0.name, detail: $0.remote ? "Remote branch" : nil)
                })
          }
        }
      } else {
        HStack {
          TextField("Local branch", text: $existing)
          SettingsChoiceButton(
            label: "Choose existing branch", selection: $existing,
            options: local.map {
              .init(
                id: $0.name, name: $0.name,
                detail: $0.checkout.map { "Checked out at " + $0 }, enabled: $0.checkout == nil)
            }
          )
          .disabled(local.isEmpty)
        }
      }
      TextField("Checkout path (optional)", text: $path)
      HStack {
        if let message = reason ?? loadError {
          Text(message).font(.caption).foregroundStyle(.secondary)
        }
        Spacer()
        Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
        Button("Create") {
          guard canCreate, let w = store.current else { return }
          store.beginCreation(
            .createWorktree(
              source: w.id, branch: chosen,
              base: mode == .new ? base : "", path: path.isEmpty ? nil : path,
              mode: supported ? mode : nil))
          dismiss()
        }.keyboardShortcut(.defaultAction).buttonStyle(.borderedProminent)
          .tint(Color(nsColor: store.theme.selectionFill)).disabled(!canCreate)
      }
    }.padding(24).frame(width: 480)
      .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: mode)
      .task(id: store.current?.id) {
        branches = []
        existing = ""
        loadError = nil
        guard supported, let w = store.current else { return }
        loading = true
        let endpoint = store.currentEndpoint
        let result = await Task.detached {
          rpc(["WorktreeBranches": ["workspace": w.id]], endpoint: endpoint)
        }.value
        guard !Task.isCancelled else { return }
        loading = false
        if let raw = result["WorktreeBranches"],
          let data = try? JSONSerialization.data(withJSONObject: raw),
          let decoded = try? JSONDecoder().decode([GitBranchChoice].self, from: data)
        {
          branches = decoded

        } else {
          loadError = result["error"] as? String ?? "Could not load branches."
        }
      }
  }
}
