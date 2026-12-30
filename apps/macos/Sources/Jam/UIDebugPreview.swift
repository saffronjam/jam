import SwiftUI

/// An isolated workspace in the main window. The live store gates terminal input until exit.
struct UIDebugPreview: View {
  let close: () -> Void
  @StateObject private var sample = Store(isUIPreview: true)
  @StateObject private var debug = UIDebugControls()
  private var options: UIDebugOptions { debug.options }
  @State private var sidebar = true
  @State private var warning = false
  @State private var toast: QuickToastMessage?
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    GeometryReader { geometry in
      ZStack(alignment: .topLeading) {
        workspace
          .environmentObject(sample)
          .overlayPreferenceValue(DebugAnchorKey.self) { anchors in
            if let dialog = debug.dialog, dialog.isPopover {
              GeometryReader { proxy in
                let provider = options.provider == "Both" ? debug.usageProvider : options.provider
                let key =
                  dialog.isUsage
                  ? provider
                  : dialog == .local ? "local" : dialog == .machine ? "machine" : "progress"
                if let anchor = anchors[key] {
                  Color.clear.contentShape(Rectangle()).onTapGesture { debug.dialog = nil }.padding(
                    .top, 40)
                  DebugPopoverLayout(anchor: proxy[anchor], below: dialog == .progress) {
                    popover(dialog, provider: provider)
                      .id(dialog)
                      .background(Color(nsColor: sample.theme.menuBackground))
                      .clipShape(RoundedRectangle(cornerRadius: 12))
                      .overlay(
                        RoundedRectangle(cornerRadius: 12).strokeBorder(.primary.opacity(0.14))
                      )
                      .shadow(color: .black.opacity(0.24), radius: 12, y: 5)
                  }
                }
              }
              .transition(.opacity)
            }
          }
        if warning {
          WarningToast(
            message: "Could not connect to Build server.\nSSH connection timed out.", retry: nil,
            dismiss: { warning = false }
          ).padding(12)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
        }
        if let notice = debug.upgradeNotice, debug.dialog == nil {
          UpgradeNoticeToast(
            message: notice, openReleaseNotes: nil, dismiss: { debug.upgradeNotice = nil }
          ).frame(maxWidth: 360).padding(12)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
        }
        QuickToast(message: $toast).padding(14)
          .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
          .allowsHitTesting(false)
        if let dialog = debug.dialog, !dialog.isPopover {
          ZStack {
            Color.black.opacity(0.32).padding(.top, 40)
            UIDebugSheet(dialog: dialog, debug: debug, sample: sample).id(dialog)
              .padding(.horizontal, 24).padding(.vertical, 48)
          }
          .frame(maxWidth: .infinity, maxHeight: .infinity)
          .transition(.opacity)
        }
        UIDebugPanel(
          debug: debug, options: $debug.options, bounds: geometry.size,
          sidebarWidth: sidebar ? CGFloat(options.width) : 0,
          warn: { warning = true },
          confirm: { toast = QuickToastMessage(text: "Copied") },
          reset: {
            warning = false
            toast = nil
            debug.upgradeNotice = nil
            debug.dialog = nil
            debug.settingsPage = "General"
            debug.options = UIDebugOptions()
            sidebar = true
          }
        ).zIndex(1)
      }
    }
    .background(Color(nsColor: sample.theme.background))
    .jamTheme(sample.theme)
    .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: debug.dialog)
    .onChange(of: options, initial: true) { _, value in
      sample.uiDebug = debug
      value.render(in: sample)
    }
    .onChange(of: debug.dialog) { _, value in
      if let value, value.isPopover && value != .progress { sidebar = true }
    }
    .onExitCommand { debug.dialog = nil }
    .interactiveDismissDisabled()
  }

  @ViewBuilder private func popover(_ dialog: UIDebugDialog, provider: String) -> some View {
    if dialog == .progress {
      ProgressDetails(steps: sample.panes["preview-a"]?.progress ?? [])
    } else if dialog.isUsage {
      let remote = options.tree == "release"
      let selection = UsageSelection(
        report: options.report(provider), endpoint: remote ? "sample-build" : "",
        machine: remote ? "Build server" : "Local")
      UsageDetails(selection: selection, cache: sample.usageResetCache).environmentObject(sample)
    } else {
      DebugMachineMenu(store: sample, endpoint: dialog == .local ? "" : "sample-build")
        .id(options.remote)
    }
  }

  private var workspace: some View {
    HStack(spacing: 0) {
      if sidebar {
        VStack(spacing: 4) {
          HStack {
            Text("WORKSPACES").font(.caption).foregroundStyle(.secondary)
            Spacer()
            Button {
              debug.dialog = .workspace
            } label: {
              SidebarAddIcon()
            }.buttonStyle(.plain)
          }.padding(.leading, 12).padding(.trailing, 4)
          WorkspaceSidebar(store: sample).frame(maxWidth: .infinity, maxHeight: .infinity)
          UsagePanel()
          MachineList()
        }.padding(8).frame(width: CGFloat(options.width)).transition(.move(edge: .leading))
        Divider()
      }
      VStack(alignment: .leading, spacing: 4) {
        HStack(spacing: 6) {
          Button {
            debug.dialog = nil
            sidebar.toggle()
          } label: {
            Image(systemName: "sidebar.left")
          }.help("Toggle Sidebar")
          if let current = sample.current, options.tree != "Coordinator" {
            WorkspaceTitleBar(store: sample, current: current, tabWidthLimit: 200)
          }
          Spacer(minLength: 0)
          if options.stage == "Available" {
            UpgradeButton { debug.upgrade("Downloading") }
          }
          Button("Exit UI Debug", action: close).fixedSize()
            .buttonStyle(.bordered).fontWeight(.semibold)
          Button {
            debug.dialog = .settings
          } label: {
            Image(systemName: "gearshape.fill").frame(width: 28, height: 28)
          }.accessibilityLabel("Settings")
        }.buttonStyle(.plain).padding(.horizontal, 6).frame(height: 30)
          .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: options.stage)
        if options.tree == "release" && !options.connected {
          RemoteUnavailable(
            name: "Build server", status: options.remote,
            canReconnect: ["Offline", "Disconnected", "Inspection failed"].contains(options.remote)
          ) {
            debug.options.remote = "Connected"
          }
        } else {
          GeometryReader { geometry in
            let sideBySide = options.split && !options.vertical
            let stacked = options.split && options.vertical
            let width = sideBySide ? max(0, (geometry.size.width - 4) / 2) : geometry.size.width
            let height = stacked ? max(0, (geometry.size.height - 4) / 2) : geometry.size.height
            ZStack(alignment: .topLeading) {
              PaneCard(id: "preview-a", starting: options.status == "Starting").frame(
                width: width, height: height)
              if options.split {
                PaneCard(id: "preview-c").frame(width: width, height: height)
                  .offset(x: sideBySide ? width + 4 : 0, y: stacked ? height + 4 : 0).transition(
                    .opacity)
              }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: options.split)
            .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: options.vertical)
          }
        }
      }.padding(6)
    }
    .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: sidebar)
    .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: options.remote)
    .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: options.usage)
  }
}

private struct DebugAnchorKey: PreferenceKey {
  static var defaultValue: [String: Anchor<CGRect>] { [:] }
  static func reduce(
    value: inout [String: Anchor<CGRect>], nextValue: () -> [String: Anchor<CGRect>]
  ) {
    value.merge(nextValue()) { first, _ in first }
  }
}

extension View {
  func debugAnchor(_ key: String?) -> some View {
    anchorPreference(key: DebugAnchorKey.self, value: .bounds) { bounds in
      guard let key else { return [:] }
      return [key: bounds]
    }
  }
}

// Use the same content as the native popovers. Keep it inside the preview
// so the inspector remains interactive and above every presentation.
private struct DebugPopoverLayout: Layout {
  let anchor: CGRect
  let below: Bool
  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    proposal.replacingUnspecifiedDimensions()
  }
  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
  ) {
    guard let view = subviews.first else { return }
    let size = view.sizeThatFits(.unspecified)
    let x = below ? anchor.midX - size.width / 2 : anchor.maxX + 12
    let y = below ? anchor.maxY + 6 : anchor.midY - size.height / 2
    view.place(
      at: CGPoint(
        x: bounds.minX + max(8, min(x, bounds.width - size.width - 8)),
        y: bounds.minY + max(8, min(y, bounds.height - size.height - 8))), anchor: .topLeading,
      proposal: ProposedViewSize(size))
  }
}

private struct DebugMachineMenu: View {
  @StateObject private var level: JamContextMenu.Level
  let store: Store
  init(store: Store, endpoint: String) {
    self.store = store
    _level = StateObject(wrappedValue: JamContextMenu.Level(store.machineMenu(endpoint)))
  }
  var body: some View {
    MenuSurface(
      level: level, theme: store.theme,
      hover: { level.selected = level.enabled($0) ? $0 : nil },
      choose: { index in
        guard level.enabled(index) else { return }
        level.menu.performActionForItem(at: level.menu.index(of: level.items[index]))
      }
    )
    .frame(width: 235, height: level.items.reduce(CGFloat(12)) { $0 + level.height($1) })
  }
}

struct UIDebugOptions: Equatable {
  static let trees = ["search", "sidebar", "docs"]
  static let links = [
    "Preview", "Test report", "Coverage", "Storybook", "API", "Desktop", "Logs", "Benchmarks",
  ]
  private struct Page: Equatable {
    let id: String
    var name: String
    var agent: String
    var status: String
    var progress: String
    var percent: Int
    var links: Int
    var split: Bool
    var secondFocused = false
    var vertical: Bool
  }
  var workspaceNames: [String: String] = [:]
  var workspaceTints: [String: String] = [:]
  var parents: [String: String] = [:]
  mutating func regroup(_ id: String, children: [String], into parent: String?) {
    for key in [id] + children { parents[key] = parent ?? "" }
  }
  private var pages: [String: [Page]] = [:]
  private var selection: [String: String] = [:]
  private var tabID: String { selection[tree] ?? "tab-" + tree }
  private static func initialPage(_ tree: String) -> Page {
    var options = Self()
    options.tree = tree
    if tree == "sidebar" || tree == "docs" {
      options.agent = "Claude"
      options.status = tree == "sidebar" ? "Blocked" : "Done"
    }
    return options.activePage
  }
  private var activePage: Page {
    let name =
      pages[tree]?.first(where: { $0.id == tabID })?.name
      ?? (tree == "release" ? "release" : "Development")
    return Page(
      id: tabID, name: name, agent: agent, status: status, progress: progress, percent: percent,
      links: links, split: split, secondFocused: secondFocused, vertical: vertical)
  }
  private mutating func savePage() {
    guard tree != "Coordinator" else { return }
    let page = activePage
    if let index = pages[tree]?.firstIndex(where: { $0.id == page.id }) {
      pages[tree]?[index] = page
    } else {
      pages[tree, default: []].append(page)
    }
  }
  private mutating func restorePage() {
    let page = pages[tree]?.first(where: { $0.id == tabID }) ?? Self.initialPage(tree)
    agent = page.agent
    status = page.status
    progress = page.progress
    percent = page.percent
    links = page.links
    split = page.split
    secondFocused = page.secondFocused
    vertical = page.vertical
  }
  mutating func selectTab(_ id: String) {
    savePage()
    guard pages[tree]?.contains(where: { $0.id == id }) == true else { return }
    selection[tree] = id
    restorePage()
  }
  mutating func addTab() {
    guard tree != "Coordinator" else { return }
    savePage()
    let names = Set((pages[tree] ?? []).map(\.name))
    let number = (1...(names.count + 1)).first { !names.contains("Tab \($0)") }!
    let page = Page(
      id: UUID().uuidString, name: "Tab \(number)", agent: "Shell", status: "Idle",
      progress: "Hidden", percent: 0, links: 0, split: false, vertical: false)
    pages[tree, default: []].append(page)
    selection[tree] = page.id
    restorePage()
  }
  mutating func renameTab(_ id: String, to name: String) {
    savePage()
    guard !name.isEmpty, let i = pages[tree]?.firstIndex(where: { $0.id == id }) else { return }
    pages[tree]?[i].name = name
  }
  mutating func closeTab(_ id: String) {
    savePage()
    guard var tabs = pages[tree], tabs.count > 1, let i = tabs.firstIndex(where: { $0.id == id })
    else { return }
    tabs.remove(at: i)
    pages[tree] = tabs
    if tabID == id { selection[tree] = tabs[min(i, tabs.count - 1)].id }
    restorePage()
  }
  var tree = trees[0]
  var branch = true
  var longName = false
  var coordinator = true
  var operation = false
  var review = "GitHub"
  var changes = true
  var added = 128
  var removed = 24
  var agent = "Codex"
  var status = "Working"
  var progress = "Single"
  var percent = 45
  var links = 1
  var split = false {
    didSet { if !split { secondFocused = false } }
  }
  var secondFocused = false
  var width = 300
  var remote = "Connected"
  var usage = "Meters"
  var limit = 64
  var weekly = 18
  var extra = true
  var provider = "Claude"
  var stage = "Idle"
  var download = 36
  var vertical = false
  var settingsState = "Normal"
  var connected: Bool {
    ["Connected", "Update available", "Update scheduled", "Persistence warning"].contains(remote)
  }
  var hasMeters: Bool {
    !["Hidden", "Checking", "Login required", "Keychain access", "Error", "No limits"].contains(
      usage)
  }
  var selected: String {
    if tree == "Coordinator" { return "jam" }
    if tree == "release" { return "sample-build|build" }
    return tree
  }
  mutating func select(_ name: String) {
    savePage()
    if name == "Coordinator" { coordinator = true }
    if name == "release" && remote == "Hidden" { remote = "Connected" }
    tree = name
    restorePage()
  }

  var running: Bool { !["Starting", "Stopped", "Recovery paused"].contains(status) }

  private var activePane: Pane {
    let paused = status == "Recovery paused"
    var pane = Pane(
      id: "preview-a", title: "zsh", cwd: "~/Worktrees/jam/\(tree)",
      status: paused ? "recovery_failed" : status.lowercased(), exited: status == "Stopped",
      agentProvider: agent == "Shell" ? nil : agent == "Claude" ? "claude" : "codex",
      agentRole: agent == "Reviewer" ? "reviewer" : nil)
    if tree == "Coordinator" {
      pane.agentProvider = "claude"
      pane.agentRole = "coordinator"
      if pane.needsResume { pane.agentResume = .managed("sample") }
    }
    if ["Coordinator", "jam"].contains(tree) { pane.cwd = "~/Projects/jam" }
    if tree == "release" {
      pane.cwd = "~/Projects/release"
    }
    if pane.needsResume && agent != "Shell" && tree != "Coordinator" {
      pane.agentRole = agent == "Reviewer" ? "reviewer" : "worker"
      pane.agentResume = .managed("sample")
    }
    if running {
      if progress == "Steps",
        let step = PaneProgressStep(record: ["label": "Build", "percent": 100])
      {
        pane.progress.append(step)
      }
      if progress != "Hidden",
        let step = PaneProgressStep(record: ["label": "Tests", "percent": percent])
      {
        pane.progress.append(step)
      }
      pane.links = Self.links.prefix(links).compactMap { name in
        HostedLink(["id": name, "name": name, "url": "https://example.invalid"])
      }
    }
    return pane
  }

  var reports: [AgentUsageReport] {
    guard usage != "Hidden" else { return [] }
    return (provider == "Both" ? ["Codex", "Claude"] : [provider]).map(report)
  }

  func report(_ name: String) -> AgentUsageReport {
    let now = Int64(Date().timeIntervalSince1970)
    let stale = usage == "Stale"
    let error: String?
    switch usage {
    case "Login required", "Expired login": error = "Login required"
    case "Keychain access": error = "Keychain access needed"
    case "Error": error = "Could not read agent usage. Check your connection."
    case "Rate limited": error = "Usage service rate limited. Retrying later"
    default: error = nil
    }
    let windows: [AgentUsageWindow] =
      hasMeters
      ? [
        AgentUsageWindow(
          key: "five_hour", label: "5h", percent: Double(limit),
          resetsAt: now + (stale ? -3600 : 7200)),
        AgentUsageWindow(
          key: "weekly", label: "7d", percent: Double(weekly),
          resetsAt: now + (stale ? -3600 : 172800)),
      ] : []
    let extraUsage = AgentUsageExtra(
      label: "Extra usage", unit: "EUR", used: 12, limit: 50, balance: nil)
    return AgentUsageReport(
      provider: name.lowercased(), profileKey: "sample-\(name)",
      accountKey: usage == "Unknown account" ? nil : "demo",
      accountLabel: usage == "Unknown account" ? nil : "demo@example.invalid",
      activeSessions: 1, windows: windows, extra: hasMeters && extra ? extraUsage : nil,
      checking: usage == "Checking", checkedAt: now,
      lastSuccessAt: hasMeters ? now - (stale ? 86400 : 60) : nil, error: error)
  }

  func render(in sample: Store) {
    precondition(sample.isUIPreview)
    let root = "~/Projects/jam"
    var workspaces = [
      Workspace(
        id: "jam", name: "jam", path: root, tabs: [], repository: root, mainPath: root,
        branch: "main")
    ]
    var panes = ["preview-a": activePane]
    var focusedPanes = [String: String]()
    if coordinator {
      workspaces[0].coordinator = WorkspaceCoordinator(
        id: "preview-coordinator",
        pane: tree == "Coordinator" ? "preview-a" : "preview-coordinator", provider: "claude")
      panes["preview-coordinator"] = Pane(
        id: "preview-coordinator", title: "Claude", cwd: root, status: "idle", exited: false,
        agentProvider: "claude", agentRole: "coordinator")
    }
    for id in Self.trees {
      let selected = tree == id
      let name = selected && longName ? "\(id)-improve-terminal-keyboard-navigation" : id
      let path = "~/Worktrees/jam/\(id)"
      workspaces.append(
        Workspace(
          id: id, name: name, path: path, tabs: [], linkedCheckout: true,
          repository: root, mainPath: root, branch: selected && !branch ? nil : "feature/\(name)",
          parent: "jam"))
    }
    let host = "sample-build"
    if remote != "Hidden" {
      workspaces.append(
        Workspace(
          id: host + "|build", name: "release", path: "~/Projects/release", tabs: [],
          repository: "~/Projects/release", branch: "main"))
    }
    sample.remotes =
      remote == "Hidden"
      ? []
      : [
        RemoteMachine(
          id: host, name: "Build server", destination: "demo@build.example.invalid",
          os: MachineOS(platform: "linux", distro: "ubuntu", system: "Linux", arch: "x86_64"))
      ]
    sample.capabilitiesByEndpoint = [
      "": ["workspace_containers", "coordination_v1", "worktree_regroup"],
      host: ["workspace_containers", "worktree_regroup"],
    ]
    sample.localWorkspaceTints = workspaceTints
    for index in workspaces.indices {
      let w = workspaces[index]
      if let parent = parents[w.id] { workspaces[index].parent = parent.isEmpty ? nil : parent }
      workspaces[index].context = RepositoryContext(
        path: w.path, mainPath: w.mainPath, checkoutPath: w.path,
        ready: true, repository: w.repository, branch: w.branch, createDisabledReason: nil)
      if let name = workspaceNames[workspaces[index].id] { workspaces[index].name = name }
      let key = workspaces[index].id == host + "|build" ? "release" : workspaces[index].id
      let current = key == tree
      let entries =
        pages[key]
        ?? (current ? [activePage] : Self.trees.contains(key) ? [Self.initialPage(key)] : [])
      guard !entries.isEmpty else { continue }
      let active = selection[key] ?? "tab-" + key
      let path = workspaces[index].path
      workspaces[index].tabs = entries.map { saved in
        let live = current && saved.id == active
        let page = live ? activePage : saved
        let id = live ? "preview-a" : "preview-" + page.id
        if !live {
          panes[id] = Pane(
            id: id, title: "zsh", cwd: path, status: page.status.lowercased(),
            exited: page.status == "Stopped",
            agentProvider: page.agent == "Shell" ? nil : page.agent == "Claude" ? "claude" : "codex"
          )
        }
        var root = Node.leaf(id)
        var focused = id
        if page.split {
          let shell = live ? "preview-c" : id + "-build"
          panes[shell] = Pane(id: shell, title: "Build", cwd: path, status: "idle", exited: false)
          root = .split(page.vertical, 0.5, root, .leaf(shell))
          if page.secondFocused { focused = shell }
        }
        focusedPanes[page.id] = focused
        return Tab(id: page.id, name: page.name, root: root)
      }
      workspaces[index].activePane = focusedPanes[active]
    }
    sample.remoteMessages = remote == "Hidden" ? [:] : [host: connected ? "Connected" : remote]
    sample.remoteConnecting = ["Connecting…", "Reconnecting…"].contains(remote) ? [host] : []
    let serverState = [
      "Takeover required": "takeover_required", "Recovery required": "recovery_required",
      "Client too old": "client_update_required", "Inspection failed": "inspection_failed",
    ][remote]
    sample.serverStatuses =
      remote == "Hidden"
      ? [:]
      : [
        host: ServerStatus(
          running: connected, compatible: connected, build: "sample", availableBuild: "sample-next",
          updateAvailable: remote == "Update available", terminals: 2, error: nil,
          state: serverState, canTakeover: remote == "Takeover required")
      ]
    sample.serverPhases =
      ["Updating…", "Restarting…", "Verifying…", "Downloading…", "Installing…"].contains(remote)
      ? [host: String(remote.dropLast())] : [:]
    sample.loadedRemotes = ["Connecting…", "Hidden"].contains(remote) ? [] : [host]
    sample.pausedRemotes = ["Offline", "Disconnected"].contains(remote) ? [host] : []
    sample.remotePersistence = [host: remote != "Persistence warning"]
    sample.scheduledServerUpdates = remote == "Update scheduled" ? [host] : []
    sample.serverBusy = Set(sample.serverPhases.keys)
    sample.agentUsage = [tree == "release" ? host : "": reports]
    sample.panes = panes
    sample.workspaces = workspaces
    sample.surface = tree == "Coordinator" ? .coordinator : .terminals
    sample.selected = selected
    sample.tab = tabID
    sample.lastPaneByTab = focusedPanes
    sample.focus = focusedPanes[tabID] ?? "preview-a"
    sample.workspaceRemovals =
      operation
      ? [selected: WorkspaceRemoval(action: .close(group: false), showsSpinner: true)] : [:]
    sample.gitSummaries = [
      selected: GitSummary(
        added: changes ? added : 0, removed: changes ? removed : 0,
        review: review == "None"
          ? nil
          : ReviewRequest(
            provider: review.lowercased(), number: 42, url: "https://example.invalid/review/42",
            title: "Improve terminal search", draft: false))
    ]
  }
}

/// Keep native keyboard navigation while giving the five segments explicit widths.
/// SwiftUI's regular segmented picker can insist on widths wider than the inspector.
private struct DebugSections: NSViewRepresentable {
  @Environment(\.jamTheme) private var theme
  @Binding var selection: String
  private static let titles = ["Worktrees", "Panes", "Window", "Dialogs", "Upgrades"]

  final class Coordinator: NSObject {
    let selection: Binding<String>
    init(_ selection: Binding<String>) { self.selection = selection }
    @objc func selectSection(_ control: NSSegmentedControl) {
      guard titles.indices.contains(control.selectedSegment) else { return }
      selection.wrappedValue = titles[control.selectedSegment]
    }
  }

  func makeCoordinator() -> Coordinator { Coordinator($selection) }

  func makeNSView(context: Context) -> NSSegmentedControl {
    let control = NSSegmentedControl(
      labels: Self.titles, trackingMode: .selectOne,
      target: context.coordinator, action: #selector(Coordinator.selectSection(_:)))
    control.font = .systemFont(ofSize: 12, weight: .medium)
    control.segmentDistribution = .fillProportionally
    control.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    control.setContentHuggingPriority(.defaultLow, for: .horizontal)
    control.setAccessibilityLabel("Controls")
    return control
  }

  func updateNSView(_ control: NSSegmentedControl, context: Context) {
    control.selectedSegmentBezelColor = theme.selectionFill
    control.selectedSegment = Self.titles.firstIndex(of: selection) ?? 0
  }
}

private struct UIDebugPanel: View {
  @ObservedObject var debug: UIDebugControls
  @Binding var options: UIDebugOptions
  let bounds: CGSize
  let sidebarWidth: CGFloat
  let warn: () -> Void
  let confirm: () -> Void
  let reset: () -> Void
  @State private var scrollFrame = CGRect.zero
  @State private var section = "Worktrees"
  @State private var query = ""
  @State private var manuallyCollapsed = false
  @State private var expandedInTightSpace = false
  @State private var placement: PanelPlacement?
  @GestureState private var translation = CGSize.zero
  @FocusState private var filtering: Bool
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.jamTheme) private var theme

  // Leave room for all five native segments, including the control's intrinsic padding.
  private let panelWidth: CGFloat = 400

  private var tight: Bool {
    guard let dialog = debug.dialog, !dialog.isPopover else { return false }
    let width: CGFloat = dialog == .settings ? 860 : 404
    return bounds.width < width + 2 * (panelWidth + 26)
  }
  private var collapsed: Bool { manuallyCollapsed || (tight && !expandedInTightSpace) }

  // Keep the sample commands visible when the sidebar and inspector share a narrow window.
  private var defaultTop: CGFloat {
    if tight { return 42 }
    return bounds.width - sidebarWidth - panelWidth < 280 ? 240 : 88
  }

  private var size: CGSize {
    let height = min(546, max(224, bounds.height - defaultTop - 12))
    return CGSize(width: panelWidth, height: collapsed ? 52 : height)
  }

  private struct PanelPlacement {
    let right: Bool
    let inset: CGFloat
    let top: CGFloat
  }

  private func position(_ offset: CGSize) -> CGPoint {
    let place = placement ?? PanelPlacement(right: true, inset: 18, top: defaultTop)
    let available = bounds.width - size.width
    let x = place.right ? available - place.inset : place.inset
    let start = CGPoint(
      x: max(8, min(available - 8, x)), y: max(42, min(bounds.height - size.height - 8, place.top)))
    return CGPoint(
      x: max(8, min(available - 8, start.x + offset.width)),
      y: max(42, min(bounds.height - size.height - 8, start.y + offset.height)))
  }

  var body: some View {
    let point = position(translation)
    VStack(spacing: 10) {
      HStack(spacing: 12) {
        Label {
          Text("UI debug mode")
        } icon: {
          Grid(horizontalSpacing: 3, verticalSpacing: 3) {
            ForEach(0..<3, id: \.self) { _ in
              GridRow {
                Circle().frame(width: 3, height: 3)
                Circle().frame(width: 3, height: 3)
              }
            }
          }
        }
        .font(.headline).frame(maxWidth: .infinity, alignment: .leading)
        .frame(height: 28).contentShape(Rectangle())
        .gesture(
          DragGesture(minimumDistance: 1, coordinateSpace: .global)
            .updating($translation) { drag, value, _ in value = drag.translation }
            .onEnded { drag in
              let point = position(drag.translation)
              let trailing = bounds.width - size.width - point.x
              placement = PanelPlacement(
                right: trailing < point.x, inset: min(point.x, trailing), top: point.y)
            }
        ).help("Drag to move the controls")
        Button("Reset") {
          query = ""
          reset()
        }
        Button {
          let expand = collapsed
          manuallyCollapsed = !expand
          expandedInTightSpace = tight && expand
        } label: {
          Image(systemName: collapsed ? "chevron.down" : "chevron.up")
        }.accessibilityLabel(collapsed ? "Expand controls" : "Collapse controls")
      }.buttonStyle(.plain)
      if !collapsed {
        DebugSections(selection: $section).frame(height: 28)
        ScrollView {
          VStack(alignment: .leading, spacing: section == "Dialogs" ? 5 : 7) { controls }
            .font(.system(size: 13))
            .padding(4)
            .padding(.trailing, 4)
            .frame(maxWidth: .infinity)
            .onGeometryChange(for: CGRect.self) {
              $0.frame(in: .scrollView)
            } action: {
              scrollFrame = $0
            }
        }.id(section)
          .scrollIndicators(.hidden)
          .overlay(alignment: .trailing) {
            GeometryReader { proxy in
              let height = proxy.size.height
              if scrollFrame.height > height + 1 {
                let thumb = max(20, height * height / scrollFrame.height)
                let progress = min(1, max(0, -scrollFrame.minY / (scrollFrame.height - height)))
                Capsule().fill(.secondary.opacity(0.6)).frame(width: 4, height: thumb)
                  .offset(y: progress * (height - thumb))
              }
            }.frame(width: 4).allowsHitTesting(false)
          }
          .toggleStyle(.switch).controlSize(.small).transition(.opacity)
      }
    }
    .padding(12)
    .frame(width: size.width, height: size.height, alignment: .top)
    .background(Color(nsColor: theme.menuBackground), in: RoundedRectangle(cornerRadius: 16))
    .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(.primary.opacity(0.14)))
    .shadow(color: .black.opacity(0.28), radius: 14, y: 6)
    .offset(x: point.x, y: point.y)
    .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: collapsed)
    .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: section)
    .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: defaultTop)
    .onChange(of: tight) { expandedInTightSpace = false }
  }

  @ViewBuilder private var controls: some View {
    switch section {
    case "Worktrees":
      choice(
        "Selection", Binding(get: { options.tree }, set: { options.select($0) }),
        ["jam", "Coordinator"] + UIDebugOptions.trees + ["release"])
      toggle("Branch name", isOn: $options.branch)
      toggle("Long name", isOn: $options.longName)
      toggle("Coordinator", isOn: $options.coordinator).onChange(of: options.coordinator) {
        if !options.coordinator && options.tree == "Coordinator" { options.select("jam") }
      }
      toggle("Busy spinner", isOn: $options.operation)
      choice("Review", $options.review, ["None", "GitHub", "GitLab"])
      toggle("Git changes", isOn: $options.changes)
      number("Lines added", $options.added, max: 9_999_999).disabled(!options.changes)
      number("Lines removed", $options.removed, max: 9_999_999).disabled(!options.changes)
    case "Panes":
      choice("Agent", $options.agent, ["Shell", "Codex", "Claude", "Reviewer"])
      choice(
        "Activity", $options.status,
        ["Starting", "Idle", "Working", "Blocked", "Done", "Error", "Stopped", "Recovery paused"])
      choice("Progress", $options.progress, ["Hidden", "Single", "Steps"])
        .disabled(!options.running)
      slider("Tests", $options.percent, range: 0...100)
        .disabled(!options.running || options.progress == "Hidden")
      number("Preview links", $options.links, max: UIDebugOptions.links.count)
        .disabled(!options.running)
      toggle("Split pane", isOn: $options.split).disabled(options.tree == "Coordinator")
      toggle("Stack vertically", isOn: $options.vertical).disabled(!options.split)
      action("Progress details") { debug.present(.progress) }
      action("Preview links") { debug.present(.links) }
    case "Dialogs":
      choice(
        "Settings state", Binding(get: { options.settingsState }, set: debug.settings),
        [
          "Normal", "Loading", "Saving", "Conflict", "Save error", "Invalid template",
          "Models loading", "Models failed", "No agents",
        ])
      action("Settings") { debug.dialog = .settings }
      action("Dismiss dialog") { debug.dialog = nil }
      HStack {
        Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
        TextField("Filter dialogs", text: $query).textFieldStyle(.plain).focused($filtering)
        Button {
          query = ""
          filtering = true
        } label: {
          Image(systemName: "xmark.circle.fill")
        }.buttonStyle(.plain).accessibilityLabel("Clear filter")
          .disabled(query.isEmpty).opacity(query.isEmpty ? 0 : 1)
      }
      .padding(.horizontal, 8).frame(height: 28)
      .modifier(JamFieldSurface(focused: filtering))
      ForEach(UIDebugDialog.groups, id: \.title) { group in
        let matches = group.items.filter {
          query.isEmpty || (group.title + " " + $0.rawValue).localizedCaseInsensitiveContains(query)
        }
        if !matches.isEmpty {
          Text(group.title).font(.headline).frame(maxWidth: .infinity, alignment: .leading)
          ForEach(matches, id: \.self) { item in
            action(item.rawValue) { debug.present(item) }
          }
        }
      }
    case "Upgrades":
      slider("Download %", $options.download, range: 0...100)
      ForEach(UIDebugControls.stages, id: \.self) { stage in
        action(stage, selected: options.stage == stage) { debug.upgrade(stage) }
      }
    default:
      slider("Sidebar width", $options.width, range: 196...420)
      choice(
        "Build server", $options.remote,
        [
          "Hidden", "Connected", "Connecting…", "Offline", "Retrying…", "Disconnected",
          "Update available", "Update scheduled", "Updating…", "Restarting…", "Persistence warning",
          "Client too old", "Takeover required", "Recovery required", "Inspection failed",
          "Reconnecting…", "Downloading…", "Verifying…", "Installing…",
        ]
      )
      .onChange(of: options.remote) {
        if options.remote == "Hidden" && options.tree == "release" { options.select("search") }
      }
      action("Server details") { debug.present(.inspect) }
      choice("Provider", $options.provider, ["Claude", "Codex", "Both"])
      choice(
        "Usage", $options.usage,
        [
          "Hidden", "Meters", "Checking", "Login required", "Expired login", "Unknown account",
          "No limits", "Stale", "Rate limited", "Error", "Keychain access",
        ])
      slider("5h usage", $options.limit, range: 0...100).disabled(!options.hasMeters)
      slider("7d usage", $options.weekly, range: 0...100).disabled(!options.hasMeters)
      toggle("Extra usage", isOn: $options.extra).disabled(!options.hasMeters)
      action("Usage details") {
        debug.usageProvider = options.provider == "Codex" ? "Codex" : "Claude"
        debug.present(.usage)
      }
      action("Show connection warning", perform: warn)
      action("Show copy confirmation", perform: confirm)
    }
  }

  private func action(_ title: String, selected: Bool = false, perform: @escaping () -> Void)
    -> some View
  {
    Button(action: perform) {
      Text(title).frame(maxWidth: .infinity, minHeight: 22)
        .overlay(alignment: .trailing) {
          if selected { Image(systemName: "checkmark") }
        }
    }
    .controlSize(.regular)
    .accessibilityAddTraits(selected ? .isSelected : [])
  }

  private struct Row<Control: View>: View {
    @Environment(\.isEnabled) private var enabled
    let name: String
    let control: Control

    init(_ name: String, @ViewBuilder control: () -> Control) {
      self.name = name
      self.control = control()
    }

    var body: some View {
      HStack(spacing: 8) {
        Text(name).foregroundStyle(enabled ? .primary : .secondary)
        Spacer(minLength: 4)
        control.opacity(enabled ? 1 : 0.45)
      }.frame(minHeight: 26)
    }
  }

  private func toggle(_ name: String, isOn: Binding<Bool>) -> some View {
    Row(name) { Toggle(name, isOn: isOn).labelsHidden().fixedSize() }
  }

  private func choice(_ name: String, _ value: Binding<String>, _ values: [String]) -> some View {
    Row(name) {
      Picker(name, selection: value) {
        ForEach(values, id: \.self) { Text($0) }
      }.labelsHidden().fixedSize()
    }
  }

  private func slider(_ name: String, _ value: Binding<Int>, range: ClosedRange<Double>)
    -> some View
  {
    Row(name) {
      Slider(
        value: Binding(get: { Double(value.wrappedValue) }, set: { value.wrappedValue = Int($0) }),
        in: range, step: 1
      ).frame(width: 122).accessibilityLabel(name)
      Text("\(value.wrappedValue)").monospacedDigit().frame(width: 32, alignment: .trailing)
    }
  }

  private func number(_ name: String, _ value: Binding<Int>, max: Int) -> some View {
    Row(name) {
      TextField(
        name,
        value: Binding(
          get: { value.wrappedValue }, set: { value.wrappedValue = min(max, Swift.max(0, $0)) }),
        format: .number.grouping(.never)
      )
      .labelsHidden().monospacedDigit().multilineTextAlignment(.trailing).frame(width: 86)
      Stepper(name, value: value, in: 0...max).labelsHidden()
    }
  }
}
