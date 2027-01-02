import AppKit
import CJam
import Darwin
import Observation
import SwiftUI

func nativeString(_ p: UnsafeMutablePointer<CChar>?) -> String {
  guard let p else { return "{\"error\":\"No native response\"}" }
  defer { jam_free(p) }
  return String(cString: p)
}
func rpc(_ request: Any, endpoint: String = "", revision: UInt64? = nil) -> [String: Any] {
  do {
    var payload = request
    if let revision, var object = request as? [String: Any] {
      object["_revision"] = revision
      payload = object
    }
    let data = try JSONSerialization.data(withJSONObject: payload, options: .fragmentsAllowed)
    let text = String(decoding: data, as: UTF8.self)
    let value = try JSONSerialization.jsonObject(
      with: Data(nativeString(jam_request_endpoint(endpoint, text)).utf8),
      options: .fragmentsAllowed)
    return value as? [String: Any] ?? ["response": value]
  } catch { return ["error": error.localizedDescription] }
}
struct Pane: Identifiable {
  var id: String
  var title: String
  var cwd: String
  var status: String
  var exited: Bool
  var reports: [[String: Any]] = []
  var progress: [PaneProgressStep] = []
  var links: [HostedLink] = []
  var launchError: String? = nil
  var agentProvider: String? = nil
  var agentRole: String? = nil
  var agentResume: StoppedAgentResume?
  var needsResume: Bool { exited || status == "recovery_failed" }
  var isAIPane: Bool { agentProvider != nil || agentRole != nil }
  var activityStatus: ActivityStatus { exited ? .stopped : ActivityStatus(status) }
}
extension Store {
  func activityStatus(for tab: Tab) -> ActivityStatus? {
    let agents = tab.root.ids.compactMap { panes[$0] }.filter(\.isAIPane)
    return agents.isEmpty ? nil : ActivityStatus.aggregate(agents.map(\.activityStatus))
  }
  func activityStatus(for workspace: Workspace) -> ActivityStatus {
    ActivityStatus.aggregate(workspace.tabs.compactMap { activityStatus(for: $0) })
  }
}
struct Tab: Identifiable {
  var agentRole: String? = nil
  var tint: String? = nil
  var id: String
  var name: String
  var root: Node
}
struct WorkspaceCoordinator {
  let id: String
  let pane: String
  let provider: String
  init(id: String, pane: String, provider: String) {
    self.id = id
    self.pane = pane
    self.provider = provider
  }
  init?(_ value: [String: Any]?) {
    guard let value, let id = value["id"] as? String,
      let pane = value["pane"] as? String, let provider = value["provider"] as? String
    else { return nil }
    self.init(id: id, pane: pane, provider: provider)
  }
}
enum WorkspaceSurface { case terminals, coordinator }
struct Workspace: Identifiable {
  var id: String
  var name: String
  var path: String
  var tabs: [Tab]
  var tint: String? = nil
  var linkedCheckout = false
  var activePane: String? = nil
  var coordinator: WorkspaceCoordinator? = nil
  var hasCoordinator: Bool { coordinator != nil }
  var repository: String? = nil
  var mainPath: String? = nil
  var branch: String? = nil
  var parent: String? = nil
  var context: RepositoryContext? = nil
  var activeRepository: String? { context?.repository ?? (context == nil ? repository : nil) }
  private var sidebarContext: RepositoryContext? {
    parent == nil || context?.repository == repository ? context : nil
  }
  var sidebarBranch: String? {
    guard let sidebarContext else { return branch }
    return sidebarContext.branch
  }
  var summaryPath: String? {
    guard let sidebarContext else { return repository == nil ? nil : path }
    guard sidebarContext.repository != nil else { return nil }
    return sidebarContext.checkoutPath ?? sidebarContext.path
  }
}
struct RepositoryContext: Decodable {
  let path: String
  var mainPath: String? = nil
  let checkoutPath: String?
  let ready: Bool
  let repository: String?
  let branch: String?
  let createDisabledReason: String?
  enum CodingKeys: String, CodingKey {
    case path, ready, repository, branch
    case createDisabledReason = "create_disabled_reason"
    case checkoutPath = "checkout_path"
    case mainPath = "main_path"
  }
}
enum TerminalInputGate { static var blocked = false }

@Observable private final class PaneFocus {
  var id = JamDefaults.shared.string(forKey: "pane") ?? ""
}
final class Store: ObservableObject {
  weak var uiDebug: UIDebugControls?
  let isUIPreview: Bool
  private var persistsSession: Bool { !isUIPreview && !CommandLine.arguments.contains("--preview") }
  let appUpgrade = AppUpgradeController()
  @Published var previewDocks: [String: PreviewDock] = [:]
  @Published var filePreviews: [String: FilePreview] = [:]
  @Published var workspaceChanges: WorkspaceChanges? { didSet { updateInputGate() } }
  weak var changesFinder: PreviewFinder?
  @Published var expandedPreview: FilePreview? { didSet { updateInputGate() } }
  @Published var remotes: [RemoteMachine] = [] {
    didSet { cachedDisplayedWorkspaces = nil }
  }
  @Published var inspectingRemote = false
  @Published var editingRemote: RemoteMachine?
  var pendingRenames: [String: PendingRename] = [:]
  var pausedRemotes = Set<String>()
  @Published var startingCoordinators = Set<String>()
  @Published var surface: WorkspaceSurface =
    JamDefaults.shared.bool(forKey: "coordinatorSurface") ? .coordinator : .terminals
  {
    didSet {
      if persistsSession {
        JamDefaults.shared.set(surface == .coordinator, forKey: "coordinatorSurface")
      }
    }
  }
  @Published var coordinatorRecovery: CoordinatorRecovery? { didSet { updateInputGate() } }
  @Published var showRemote = false { didSet { updateInputGate() } }
  @Published var serverAction: ServerAction? { didSet { updateInputGate() } }
  @Published var serverActionErrors: [String: String] = [:]
  @Published var serverPhases: [String: String] = [:]
  var serverTokens: [String: String] = [:]
  @Published var serverStatuses: [String: ServerStatus] = [:] {
    didSet { clearUnavailableRestoredWorkspace() }
  }
  @Published var agentUsage: [String: [AgentUsageReport]] = [:]
  @Published var usageSelection: UsageSelection? { didSet { updateInputGate() } }
  @Published var usageErrors: [String: String] = [:]
  @Published var quickToast: QuickToastMessage?
  let usageResetCache = UsageResetCache()
  var usageLoading = Set<String>()
  var usagePolled: [String: Date] = [:]
  @Published var serverBusy = Set<String>() { didSet { updateInputGate() } }
  @Published var checkingServers = Set<String>()
  @Published var scheduledServerUpdates = Set(
    JamDefaults.shared.stringArray(forKey: "scheduledServerUpdates") ?? [])
  {
    didSet {
      if persistsSession {
        JamDefaults.shared.set(Array(scheduledServerUpdates), forKey: "scheduledServerUpdates")
      }
    }
  }
  var serverCheckDates: [String: Date] = [:]
  var serverGenerations: [String: UInt64] = [:]
  @Published var directoryLocation: WorkspaceDirectoryLocation? { didSet { updateInputGate() } }
  @Published var renamingPreviewLink: PreviewLinkRename? { didSet { updateInputGate() } }
  @Published var regrouping: WorktreeMove? { didSet { updateInputGate() } }
  @Published var removalConfirmation: WorkspaceRemovalConfirmation? { didSet { updateInputGate() } }
  var confirmedRemoval: WorkspaceRemovalConfirmation?
  @Published var remotePersistence: [String: Bool] = [:]
  var groupsMachines: Bool { !remotes.isEmpty }
  @Published var loadedRemotes = Set<String>()
  func remoteSidebarState(_ id: String) -> RemoteSidebarState {
    RemoteSidebarState.resolve(
      loaded: loadedRemotes.contains(id), loading: remoteConnecting.contains(id),
      paused: pausedRemotes.contains(id), hasResult: remoteMessages[id] != nil)
  }
  @Published var remoteMessages: [String: String] = [:] { didSet { updateInputGate() } }
  var stateRevisions: [String: UInt64] = [:]
  var remoteHomes: [String: String] = [:]
  var remoteLoading = Set<String>()
  var loggedRemoteFailures = Set<String>()
  @Published var remoteConnecting = Set<String>()
  var remoteConnectionGenerations: [String: UInt64] = [:]
  func remoteConnectionState(_ id: String) -> RemoteConnectionState {
    RemoteConnectionState.resolve(
      connected: remoteMessages[id] == "Connected", attempting: remoteConnecting.contains(id),
      paused: pausedRemotes.contains(id), hasConnected: loadedRemotes.contains(id),
      hasResult: remoteMessages[id] != nil)
  }
  var remoteNext: [String: Date] = [:]
  var remoteDelay: [String: Double] = [:]
  @Published var selectedMachine = WorkspaceSelection.restoredMachine(
    workspace: JamDefaults.shared.string(forKey: "workspace") ?? "",
    machine: JamDefaults.shared.string(forKey: "machine") ?? ""
  ) {
    didSet {
      if persistsSession && !isCreatingWorkspace(selected) {
        JamDefaults.shared.set(selectedMachine, forKey: "machine")
      }
      updateInputGate()
    }
  }
  var currentEndpoint: String { selectedMachine }
  var unavailableRestoredRemote: Bool {
    let endpoint = currentEndpoint
    guard !endpoint.isEmpty, !loadedRemotes.contains(endpoint),
      let status = serverStatuses[endpoint]
    else { return false }
    return status.blocked || status.state == "inspection_failed"
  }
  func clearUnavailableRestoredWorkspace() {
    guard unavailableRestoredRemote, !isCreatingWorkspace(selected) else { return }
    if !selected.isEmpty { selected = "" }
    if !tab.isEmpty { tab = "" }
    if !focus.isEmpty { focus = "" }
    if surface != .terminals { surface = .terminals }
  }
  var isLoadingSelectedRemote: Bool {
    let endpoint = currentEndpoint
    guard !endpoint.isEmpty else { return false }
    return remoteConnectionState(endpoint).isLoadingInitialContent(
      loaded: loadedRemotes.contains(endpoint),
      blocked: serverStatuses[endpoint]?.blocked == true
        || serverStatuses[endpoint]?.state == "inspection_failed"
        || serverActionErrors[endpoint] != nil)
  }
  @Published var workspaces: [Workspace] = [] {
    didSet {
      sharedWorkspaceTints = Dictionary(
        uniqueKeysWithValues: workspaces.compactMap { workspace in
          workspace.tint.map { (workspace.id, $0) }
        })
      invalidateLayoutProjection()
      guard !filePreviews.isEmpty else { return }
      let live = Set(
        workspaces.flatMap { $0.tabs.map(\.id) + [$0.coordinator?.pane].compactMap { $0 } })
      for key in Array(filePreviews.keys) where !live.contains(key) {
        previewDocks[key] = nil
        let removed = filePreviews.removeValue(forKey: key)
        removed?.cancel()
        if let removed, let expandedPreview,
          expandedPreview === removed
            || removed.drawerLinks.contains(where: { $0 === expandedPreview })
        {
          self.expandedPreview = nil
        }
      }
    }
  }
  @Published var pendingLayoutEdits: [LayoutEdit] = [] {
    didSet { invalidateLayoutProjection() }
  }
  var sendingLayoutEdits = Set<String>()
  // Remember the native tab that was inserted optimistically when its server ID arrives.
  var tabCreationOrigins: [String: String] = [:]
  @Published var workspaceCreations: [String: WorkspaceCreation] = [:] {
    didSet { cachedDisplayedWorkspaces = nil }
  }
  @Published var workspaceRemovals: [String: WorkspaceRemoval] = [:] {
    didSet { updateInputGate() }
  }
  @Published var awaitingCreatedFrames = Set<String>()
  @Published var pendingPaneSplits: [String: PendingPaneSplit] = [:]
  var workspaceCreationOrigins: [String: String] = [:]
  var workspaceCreationEpochs: [String: UInt64] = [:]
  var cachedProjectedWorkspaces: [Workspace]?
  private var cachedDisplayedWorkspaces: [Workspace]?

  private func invalidateLayoutProjection() {
    cachedProjectedWorkspaces = nil
    cachedDisplayedWorkspaces = nil
  }

  var displayedWorkspaces: [Workspace] {
    if let cachedDisplayedWorkspaces { return cachedDisplayedWorkspaces }
    let result = orderedDisplayWorkspaces()
    cachedDisplayedWorkspaces = result
    return result
  }

  private func orderedDisplayWorkspaces() -> [Workspace] {
    let workspaces = projectedWorkspaces
    if workspaceCreations.isEmpty {
      return WorkspaceSelection.ordered(
        workspaces, machines: [""] + remotes.map(\.id), id: { $0.id })
    }
    let represented = Set(workspaceCreations.values.map(\.proposedID))
    let visible = workspaces.filter { !represented.contains($0.id) }
    let pending = workspaceCreations.values.sorted { $0.started < $1.started }.map {
      Workspace(
        id: $0.id, name: $0.name, path: $0.path, tabs: [], repository: $0.repository,
        branch: $0.branch, parent: $0.parent)
    }
    return WorkspaceSelection.ordered(
      visible + pending, machines: [""] + remotes.map(\.id), id: { $0.id })
  }
  func isCreatingWorkspace(_ id: String) -> Bool {
    workspaceCreations[id] != nil
  }
  @Published var panes: [String: Pane] = [:]
  @Published var legacyAgentResumes: [String: StoppedAgentResume] = [:]
  var loadingLegacyAgentResumes = Set<String>()
  var legacyResumeLastRead: [String: Date] = [:]
  @Published var selected = JamDefaults.shared.string(forKey: "workspace") ?? "" {
    didSet {
      if !selected.isEmpty {
        let endpoint = WorkspaceSelection.endpoint(of: selected)
        if selectedMachine != endpoint { selectedMachine = endpoint }
      }
      if persistsSession && !isCreatingWorkspace(selected) {
        JamDefaults.shared.set(selected, forKey: "workspace")
      }
      updateInputGate()
    }
  }
  @Published var tab = JamDefaults.shared.string(forKey: "tab") ?? "" {
    didSet {
      if persistsSession && !isCreatingWorkspace(selected) && !Self.layoutPlaceholder(tab) {
        JamDefaults.shared.set(tab, forKey: "tab")
      }
    }
  }
  private let paneFocus = PaneFocus()
  @Published var lastPaneByTab: [String: String] = [:]
  func provider(for tab: Tab, in workspace: Workspace) -> String? {
    let ids = tab.root.ids
    let pane =
      [tab.id == self.tab ? focus : nil, lastPaneByTab[tab.id], workspace.activePane]
      .compactMap { $0 }.first { ids.contains($0) } ?? (ids.count == 1 ? ids.first : nil)
    return pane.flatMap { panes[$0]?.agentProvider }
  }

  func provider(for workspace: Workspace) -> String? {
    let ids = workspace.tabs.flatMap { $0.root.ids }
    let pane =
      [workspace.id == selected ? focus : nil, selections[workspace.id]?.1, workspace.activePane]
      .compactMap { $0 }.first { ids.contains($0) } ?? (ids.count == 1 ? ids.first : nil)
    return pane.flatMap { panes[$0]?.agentProvider }
  }

  var focus: String {
    get { paneFocus.id }
    set {
      guard paneFocus.id != newValue else { return }
      if showFind { finder.close(restoreFocus: false) }
      paneFocus.id = newValue
      if !newValue.isEmpty, let currentTab, currentTab.root.ids.contains(newValue),
        lastPaneByTab[currentTab.id] != newValue
      {
        lastPaneByTab[currentTab.id] = newValue
      }
      if !isUIPreview { reportFocus() }
      updateInputGate()
    }
  }
  var focusReport: DispatchWorkItem?
  var focusReportCompletions: [() -> Void] = []
  var reportingFocus = Set<String>()
  var deferredFocusReport = false
  var acknowledgingPanes = Set<String>()
  @Published var showPalette = false {
    didSet { updateInputGate() }
  }
  lazy var finder = WorkspaceFinder(store: self)
  @Published var showFind = false { didSet { updateInputGate() } }
  @Published var showUIDebug = false {
    didSet {
      updateInputGate()
      if !showUIDebug { focusTerminal() }
    }
  }
  @Published var showSettings = false {
    didSet { updateInputGate() }
  }
  @Published var showAgentIntegrations = false { didSet { updateInputGate() } }
  @Published var showWorktree = false {
    didSet { updateInputGate() }
  }
  @Published var worktreePicker: WorktreePickerContext? { didSet { updateInputGate() } }
  @Published var busy = false
  @Published var movingLayout = false
  @Published var liftedPane: String?
  var dragGridSizes: [String: CGSize] = [:]
  let terminalViews = TerminalViewPool()
  @Published var availableAgents: [String: Set<String>] = [:]
  @Published var config: JamConfig?
  var configLoadError: String?
  @Published private var savedTheme = JamTheme.saved
  @Published var appearancePreview: (theme: JamTheme, scheme: String)? {
    didSet { applyColorScheme() }
  }
  func applyColorScheme() {
    NSApp.appearance = colorScheme.flatMap { NSAppearance(named: $0 == .dark ? .darkAqua : .aqua) }
  }
  var theme: JamTheme {
    get { appearancePreview?.theme ?? savedTheme }
    set {
      savedTheme = newValue
      JamDefaults.shared.set(newValue.rawValue, forKey: "theme")
    }
  }
  var colorScheme: ColorScheme? {
    switch appearancePreview?.scheme ?? config?.appearance {
    case "dark": return .dark
    case "light": return .light
    default: return nil
    }
  }
  var monitor: Any?
  var selections: [String: (String, String)] =
    (JamDefaults.shared.dictionary(forKey: "workspaceSelections") as? [String: [String]] ?? [:])
    .compactMapValues { v in v.count == 2 ? (v[0], v[1]) : nil }
  {
    didSet {
      if persistsSession {
        JamDefaults.shared.set(
          selections.filter { !Self.layoutPlaceholder($0.value.0) }.mapValues { [$0.0, $0.1] },
          forKey: "workspaceSelections")
      }
    }
  }
  @Published var localWorkspaceTints =
    JamDefaults.shared.dictionary(forKey: "workspaceTints") as? [String: String] ?? [:]
  {
    didSet {
      if persistsSession {
        JamDefaults.shared.set(localWorkspaceTints, forKey: "workspaceTints")
      }
    }
  }
  private var sharedWorkspaceTints: [String: String] = [:]
  var workspaceTints: [String: String] {
    localWorkspaceTints.merging(sharedWorkspaceTints) { _, shared in shared }
  }
  func workspaceTintValue(_ id: String) -> String? {
    sharedWorkspaceTints[id] ?? localWorkspaceTints[id]
  }
  @Published var gitSummaries: [String: GitSummary] = [:]
  var canReadGitSummary = false
  var gitSummaryLoading = false
  var gitSummaryTime = Date.distantPast
  var tintPicker: WorkspaceTintPicker?
  @Published var paneSizes: [String: CGSize] = [:]
  var paneCanvas: (tab: String, size: CGSize)?
  @Published var restartingPanes = Set<String>()
  var serverIncarnations: [String: String] = [:]
  var pendingServerRecovery = Set<String>()
  @Published var enablingPersistence = Set<String>()
  @Published var canMoveTabs = false
  @Published var canMovePanes = false
  lazy var paneDragController = PaneDragController(store: self)
  @Published var draggingPane: String? { didSet { updateInputGate() } }
  @Published var canNameWorkspaces = false
  var canOrderWorkspaces = false
  var deferredWorkspaceCreations: [String: (WorkspaceCreation, [String: Any])] = [:]
  var reorderingWorkspaces = false {
    didSet {
      guard !reorderingWorkspaces, !deferredWorkspaceCreations.isEmpty else { return }
      let completed = deferredWorkspaceCreations.values
      deferredWorkspaceCreations.removeAll()
      for (creation, state) in completed { finishWorkspaceCreation(creation, state: state) }
    }
  }
  var workspaceOrderGeneration: UInt64 = 0
  var terminalTrimScheduled = false
  var memoryPressure: DispatchSourceMemoryPressure?
  var appliedPolls: [String: Data] = [:]
  var capabilitiesByEndpoint: [String: Set<String>] = [:]
  var capabilitiesLoading = Set<String>()
  var editingWorkspace: String? { didSet { updateInputGate() } }
  @Published var editingTab: String? { didSet { updateInputGate() } }
  func updateInputGate() {
    guard !isUIPreview else { return }
    TerminalInputGate.blocked =
      expandedPreview != nil || workspaceChanges != nil || coordinatorRecovery != nil || showPalette
      || showSettings || showUIDebug || showAgentIntegrations
      || showWorktree || showRemote || usageSelection != nil
      || renamingPreviewLink != nil || regrouping != nil || directoryLocation != nil
      || removalConfirmation != nil
      || worktreePicker != nil
      || editingWorkspace != nil
      || editingTab != nil
      || draggingPane != nil
      || isWorkspacePending(selected)
      || serverAction != nil || serverBusy.contains(currentEndpoint)
      || (!currentEndpoint.isEmpty && remoteMessages[currentEndpoint] != "Connected")
  }
  var tabDrag: LayoutDrag?
  @Published var draggingTab: String? {
    didSet { invalidateLayoutProjection() }
  }
  @Published var tabDragIndex: Int? {
    didSet { invalidateLayoutProjection() }
  }
  @Published var paneErrors: [String: String] = [:]
  @Published var error = ""
  private var dismissedConnectionWarning: String?
  func dismissWarning() {
    if error == connectionError { dismissedConnectionWarning = connectionError }
    error = ""
  }
  @Published var ready = false
  @Published var connected = false
  @Published var starting = false
  @Published var localTimeout: String?
  var connectionError = ""
  @Published var fontScale =
    JamDefaults.shared.double(forKey: "fontScale") == 0
    ? 1 : JamDefaults.shared.double(forKey: "fontScale")
  { didSet { JamDefaults.shared.set(fontScale, forKey: "fontScale") } }
  private let queue = DispatchQueue(label: "jam.control")
  private var launchDirectory: URL?
  private var openedLaunchDirectory = false
  var timer: Timer?
  var loading = false
  var current: Workspace? {
    guard !unavailableRestoredRemote else { return nil }
    return displayedWorkspaces.first { $0.id == selected }
      ?? workspaces.first { w in
        selectedMachine.isEmpty ? !w.id.contains("|") : w.id.hasPrefix(selectedMachine + "|")
      }
  }
  var currentTab: Tab? {
    guard surface == .terminals, currentRemoval == nil else { return nil }
    return current?.tabs.first { $0.id == tab } ?? current?.tabs.first
  }
  var visiblePaneIDs: [String] {
    guard currentRemoval == nil else { return [] }
    if surface == .coordinator { return current?.coordinator.map { [$0.pane] } ?? [] }
    return currentTab?.root.ids ?? []
  }
  init(isUIPreview: Bool = false) {
    self.isUIPreview = isUIPreview
    if isUIPreview {
      // No session subscriptions, shortcuts, polling, or server startup.
      surface = .terminals
      selectedMachine = ""
      selected = ""
      tab = ""
      connected = true
      return
    }
    if CommandLine.arguments.contains("--preview") {
      preview()
      return
    }
    do {
      launchDirectory = try LaunchDirectory.resolve(
        arguments: CommandLine.arguments,
        cwd: URL(fileURLWithPath: FileManager.default.currentDirectoryPath),
        home: FileManager.default.homeDirectoryForCurrentUser,
        fromTerminal: isatty(STDIN_FILENO) == 1 || isatty(STDOUT_FILENO) == 1
          || isatty(STDERR_FILENO) == 1)
      openedLaunchDirectory = launchDirectory == nil
    } catch { self.error = "\(error)" }
    appUpgrade.onServerActionRequired = { [weak self] endpoint in
      self?.showServerAction(endpoint, kind: .takeover)
    }
    reloadRemotes()
    reloadConfig()
    installShortcuts()
    let pressure = DispatchSource.makeMemoryPressureSource(
      eventMask: [.warning, .critical], queue: .main)
    pressure.setEventHandler { [weak self] in self?.trimTerminalViewsNow(keepHidden: 0) }
    memoryPressure = pressure
    pressure.resume()
    if launchDirectory != nil || openedLaunchDirectory { start() }
    timer = Timer.scheduledTimer(withTimeInterval: 0.6, repeats: true) { [weak self] _ in
      self?.refresh()
      self?.refreshRemotes()
      self?.refreshServers()
      self?.reloadConfig()
      self?.refreshGitSummaries()
      self?.refreshAgentUsage()
    }
  }
  func start() {
    guard !starting, persistsSession else { return }
    starting = true
    let bin = Bundle.main.bundleURL.appendingPathComponent("Contents/MacOS/jamd").path
    let root = ProcessInfo.processInfo.environment["JAM_DAEMON"] ?? bin
    queue.async {
      let result = nativeString(jam_start(root))
      DispatchQueue.main.async {
        if let values = try? JSONSerialization.jsonObject(with: Data(result.utf8))
          as? [String: Any], let error = values["error"] as? String
        {
          self.starting = false
          JamLog.warning("Could not open the local session", details: error)
          if values["request_timeout"] != nil { self.localTimeout = error }
          self.connectionError = error
          self.checkServer("")
          self.connected = false
        } else {
          self.refreshCapabilities(force: true)
          self.ready = true
          self.connected = true
          if self.openedLaunchDirectory {
            self.starting = false
            self.refresh()
          } else {
            self.openInitialWorkspace()
          }
        }
      }
    }
  }
  // The daemon may outlive the app. Apply the current policy before the
  // first workspace becomes interactive, including on directory launches.
  private static func configuredLocalState(_ settings: [String: Any]?) -> (
    host: [String: Any]?, agents: Set<String>?, reply: [String: Any]
  ) {
    let host = rpc("HostInfo")["HostInfo"] as? [String: Any]
    let agents = configureHost(settings, endpoint: "", incarnation: host?["incarnation"] as? String)
    return (host, agents, rpc("State"))
  }

  func openInitialWorkspace() {
    guard let directory = launchDirectory else {
      starting = false
      return
    }
    starting = true
    let settings = config?.hostSettings
    queue.async {
      let initial = Self.configuredLocalState(settings)
      var reply = initial.reply
      var targetID: String?
      if let state = reply["State"] as? [String: Any],
        let entries = state["workspaces"] as? [[String: Any]]
      {
        let existing = entries.first {
          ($0["path"] as? String).map {
            LaunchDirectory.matches($0, directory: directory)
          } ?? false
        }
        if let existing, let id = existing["id"] as? String {
          targetID = id
        } else {
          reply = rpc([
            "CreateWorkspace": ["path": directory.path, "name": ""]
          ])
          if let next = reply["State"] as? [String: Any],
            let ws = next["workspaces"] as? [[String: Any]]
          {
            targetID =
              ws.first(where: {
                ($0["path"] as? String).map { LaunchDirectory.matches($0, directory: directory) }
                  ?? false
              })?["id"] as? String
          }
        }
      }
      let result = reply
      let workspace = targetID
      DispatchQueue.main.async {
        self.starting = false
        if let message = result["error"] as? String {
          self.error = message
          return
        }
        guard let state = result["State"] as? [String: Any], let workspace else {
          self.error = "Could not open the launch directory"
          return
        }
        if let agents = initial.agents { self.availableAgents[""] = agents }
        self.apply(state)
        let saved = self.selections[workspace]
        let liveTabs =
          self.workspaces.first { $0.id == workspace }?.tabs.filter {
            $0.root.ids.contains { self.panes[$0]?.exited == false }
          } ?? []
        let targetTab =
          self.workspaces.first { $0.id == workspace }?.tabs.first { $0.id == saved?.0 }
          ?? liveTabs.first
        let livePanes = targetTab?.root.ids.filter { self.panes[$0]?.exited == false } ?? []
        let targetPane = livePanes.first { $0 == saved?.1 } ?? livePanes.first
        if self.currentEndpoint.isEmpty {
          self.select(workspace, tab: targetTab?.id, pane: targetPane)
        }
        self.openedLaunchDirectory = true
        if self.error != self.configLoadError { self.error = "" }
      }
    }
  }
  func requestEndpoint(_ value: Any) -> String {
    var localIDs = Set<String>()
    for workspace in workspaces where !workspace.id.contains("|") {
      localIDs.insert(workspace.id)
      for tab in workspace.tabs {
        localIDs.insert(tab.id)
        localIDs.formUnion(tab.root.ids)
      }
      if let coordinator = workspace.coordinator { localIDs.insert(coordinator.pane) }
    }
    return RequestRouting.endpoint(value, fallback: currentEndpoint, localIDs: localIDs)
  }
  func request(_ value: Any) {
    guard !isUIPreview else { return }
    let endpoint = requestEndpoint(value)
    guard !serverBusy.contains(endpoint) else { return }
    if !endpoint.isEmpty && remoteMessages[endpoint] != "Connected" {
      error = "Remote is unavailable" + (remoteMessages[endpoint].map { ".\n" + $0 } ?? "")
      return
    }
    let revision = stateRevisions[endpoint]
    endpointQueue(endpoint).async {
      let r = rpc(value, endpoint: endpoint, revision: revision)
      DispatchQueue.main.async {
        if let e = r["error"] as? String {
          if endpoint.isEmpty && r["request_timeout"] != nil {
            self.localTimeout = e
          } else {
            self.error = e
          }
        }
        if let state = r["State"] as? [String: Any] {
          let oldWorkspaces = Set(self.workspaces.map(\.id))
          let oldTabs = Set(self.workspaces.flatMap { $0.tabs.map(\.id) })
          let oldPanes = Set(self.panes.keys)
          let oldCount = oldPanes.lazy.filter { WorkspaceSelection.endpoint(of: $0) == endpoint }
            .count
          let newCount = (state["panes"] as? [[String: Any]])?.count ?? oldCount
          if newCount < oldCount {
            withAnimation(
              NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
                ? nil : .timingCurve(0.22, 1, 0.36, 1, duration: 0.25)
            ) {
              self.apply(state, endpoint: endpoint)
            }
          } else {
            self.apply(state, endpoint: endpoint)
          }
          if self.currentEndpoint != endpoint { return }
          if let w = self.workspaces.first(where: { !oldWorkspaces.contains($0.id) }) {
            self.select(w.id)
          }
          if let w = self.workspaces.first(where: {
            $0.tabs.contains { !oldTabs.contains($0.id) }
          }),
            let t = w.tabs.first(where: { !oldTabs.contains($0.id) })
          {
            self.select(w.id, tab: t.id)
          }
          if let pane = self.currentTab?.root.ids.first(where: { !oldPanes.contains($0) }) {
            self.focus = pane
          }
        }
        self.trimTerminalViews()
        self.refresh()
      }
    }
  }
  func refresh() {
    guard ready, !loading, !starting, !serverBusy.contains(""), draggingTab == nil,
      draggingPane == nil, !reorderingWorkspaces
    else { return }
    loading = true
    let orderGeneration = workspaceOrderGeneration
    let creationEpoch = workspaceCreationEpochs[""] ?? 0
    let settings = config?.hostSettings
    queue.async {
      let (host, agents, r) = Self.configuredLocalState(settings)
      let state = r["State"] as? [String: Any]
      let encoded = state.flatMap {
        try? JSONSerialization.data(withJSONObject: $0, options: .sortedKeys)
      }
      DispatchQueue.main.async {
        self.loading = false
        guard self.draggingTab == nil, self.draggingPane == nil, !self.reorderingWorkspaces,
          self.workspaceOrderGeneration == orderGeneration
        else {
          return
        }
        if let e = r["error"] as? String {
          self.connected = false
          if r["request_timeout"] != nil { self.localTimeout = e }
          self.connectionError = e
          self.checkServer("")
          return
        }
        if !self.connected { self.connected = true }
        if let agents, self.availableAgents[""] != agents { self.availableAgents[""] = agents }
        if self.error == self.connectionError { self.error = "" }
        self.localTimeout = nil
        self.connectionError = ""
        self.dismissedConnectionWarning = nil
        guard let state else { return }
        self.observeServer(host, endpoint: "")
        self.applyPoll(state, encoded: encoded, endpoint: "", creationEpoch: creationEpoch)
      }
    }
  }
  func applyPoll(
    _ state: [String: Any], encoded: Data?, endpoint: String, creationEpoch: UInt64
  ) {
    if let encoded, appliedPolls[endpoint] == encoded { return }
    if applyRefresh(state, endpoint: endpoint, creationEpoch: creationEpoch) {
      appliedPolls[endpoint] = encoded
    }
  }
  @discardableResult
  func applyRefresh(_ state: [String: Any], endpoint: String, creationEpoch: UInt64) -> Bool {
    guard creationEpoch == workspaceCreationEpochs[endpoint, default: 0] else { return false }
    apply(state, endpoint: endpoint)
    return true
  }
  func apply(_ s: [String: Any], endpoint supplied: String? = nil) {
    guard !reorderingWorkspaces else { return }
    let entries = s["workspaces"] as? [[String: Any]] ?? []
    let firstID = entries.first?["id"] as? String ?? ""
    let endpoint =
      supplied ?? (firstID.contains("|") ? String(firstID.split(separator: "|")[0]) : "")
    let revision = (s["revision"] as? NSNumber)?.uint64Value
    if let revision, let applied = stateRevisions[endpoint], revision < applied { return }
    stateRevisions[endpoint] = revision
    let previousVisible = visiblePaneIDs
    let previousPanes = panes.keys
    func belongs(_ id: String) -> Bool {
      endpoint.isEmpty ? !id.contains("|") : id.hasPrefix(endpoint + "|")
    }
    let previousWorkspace = belongs(selected) ? workspaces.first { $0.id == selected } : nil
    let keptPanes = panes.filter { !belongs($0.key) }
    let keptWorkspaces = workspaces.filter { !belongs($0.id) }

    let previousErrors = panes.mapValues { $0.launchError }
    let ps = s["panes"] as? [[String: Any]] ?? []
    panes = Dictionary(
      uniqueKeysWithValues: ps.compactMap { p in
        guard let id = p["id"] as? String else { return nil }
        return (
          id,
          Pane(
            id: id, title: p["title"] as? String ?? "Terminal", cwd: p["cwd"] as? String ?? "",
            status: p["status"] as? String ?? "unknown", exited: p["exited"] as? Bool ?? false,
            reports: p["reports"] as? [[String: Any]] ?? [],
            progress: (p["progress"] as? [[String: Any]] ?? []).compactMap(
              PaneProgressStep.init(record:)),
            links: (p["links"] as? [[String: Any]] ?? []).compactMap(HostedLink.init),
            launchError: p["launch_error"] as? String,
            agentProvider: p["agent_provider"] as? String, agentRole: p["agent_role"] as? String,
            agentResume: StoppedAgentResume(
              p["agent_resume"] as? [String: Any], provider: p["agent_provider"] as? String))
        )
      })
    panes.merge(keptPanes) { current, _ in current }
    if let failed = panes.values.first(where: {
      $0.status == "recovery_failed" && $0.launchError != nil
        && (previousErrors[$0.id] ?? nil) != $0.launchError
    }) {
      error = failed.launchError ?? "Could not resume interrupted work"
    }
    workspaces =
      keptWorkspaces
      + (s["workspaces"] as? [[String: Any]] ?? []).compactMap { w in
        guard let id = w["id"] as? String else { return nil }
        let coordinator = WorkspaceCoordinator(w["coordinator"] as? [String: Any])
        // Older servers can still return a coordinator inside their tab layout
        // while awaiting upgrade. Present it only once, in its dedicated child.
        let tabs = (w["tabs"] as? [[String: Any]] ?? []).compactMap { t -> Tab? in
          guard let id = t["id"] as? String, let node = Node(t["root"] as Any),
            let root = node.removing(coordinator?.pane)
          else { return nil }
          let role = t["agent_role"] as? String
          return Tab(
            agentRole: role == "coordinator" ? nil : role, tint: t["tint"] as? String, id: id,
            name: t["name"] as? String ?? "Terminal",
            root: root)
        }
        let path = w["path"] as? String ?? ""
        let active =
          (w["active_pane"] as? String).flatMap { panes[$0] }.flatMap {
            $0.agentRole == "coordinator" ? nil : $0
          }
          ?? ps.first(where: {
            $0["workspace"] as? String == id && $0["agent_role"] as? String != "coordinator"
          }).flatMap { p in
            (p["id"] as? String).flatMap { panes[$0] }
          }
        let home =
          endpoint.isEmpty
          ? FileManager.default.homeDirectoryForCurrentUser.path : remoteHomes[endpoint]
        let name = WorkspaceName.display(
          w["name"] as? String ?? "Workspace", automatic: w["auto_name"] as? Bool == true,
          directory: active?.cwd ?? (w["last_cwd"] as? String) ?? path, home: home,
          physicalHome: endpoint.isEmpty ? WorkspaceName.physicalLocalHome : nil)
        return Workspace(
          id: id, name: name, path: path,
          tabs: tabs, tint: w["tint"] as? String,
          linkedCheckout: w["linked_checkout"] as? Bool ?? false,
          activePane: w["active_pane"] as? String,
          coordinator: coordinator,
          repository: w["repository"] as? String, mainPath: w["main_path"] as? String,
          branch: w["branch"] as? String, parent: w["parent"] as? String,
          context: (w["context"] as? [String: Any]).flatMap {
            guard let data = try? JSONSerialization.data(withJSONObject: $0) else { return nil }
            return try? JSONDecoder().decode(RepositoryContext.self, from: data)
          })
      }
    // Display old servers safely while they await an explicit upgrade.
    if s["workspace_model"] == nil || (s["workspace_model"] as? Int ?? 0) == 0 {
      for index in workspaces.indices where belongs(workspaces[index].id) {
        let w = workspaces[index]
        if w.path != w.mainPath, let repository = w.repository,
          let owner = workspaces.first(where: {
            belongs($0.id) && $0.repository == repository && $0.path == w.mainPath
          })
        {
          workspaces[index].parent = owner.id
        }
      }
    }
    workspaces = WorkspaceSelection.ordered(
      workspaces, machines: [""] + remotes.map(\.id), id: { $0.id })
    if !workspaceRemovals.isEmpty {
      let live = Set(workspaces.map(\.id))
      let gone = workspaceRemovals.keys.filter { belongs($0) && !live.contains($0) }
      if !gone.isEmpty {
        for id in gone { workspaceRemovals.removeValue(forKey: id) }
      }
    }
    if !tabCreationOrigins.isEmpty {
      let liveTabs = Set(workspaces.flatMap { $0.tabs.map(\.id) })
      tabCreationOrigins = tabCreationOrigins.filter { liveTabs.contains($0.key) }
    }
    workspaceCreationOrigins = workspaceCreationOrigins.filter { origin in
      workspaces.contains { $0.id == origin.key }
    }
    let next =
      isCreatingWorkspace(selected)
      ? selected
      : WorkspaceSelection.reconcile(
        selected: selected, machine: currentEndpoint, refreshed: endpoint,
        workspaces: displayedWorkspaces.map(\.id))
    if unavailableRestoredRemote {
      clearUnavailableRestoredWorkspace()
    } else if next != selected {
      selected = next
    }
    if surface == .coordinator && current?.hasCoordinator != true {
      surface = .terminals
      if let saved = selections[selected] {
        tab = saved.0
        focus = saved.1
      }
    }
    if let previousWorkspace, surface == .terminals, currentRemoval == nil {
      selectNeighborIfTabRemoved(tab, from: previousWorkspace)
    }
    if current == nil {
      if !tab.isEmpty { tab = "" }
      if !focus.isEmpty { focus = "" }
    } else if currentRemoval == nil && !visiblePaneIDs.contains(focus) {
      focus = visiblePaneIDs.first ?? ""
    }
    if !lastPaneByTab.isEmpty {
      let live = Set(workspaces.flatMap { $0.tabs.map(\.id) })
      let kept = lastPaneByTab.filter { live.contains($0.key) && panes[$0.value] != nil }
      if kept.count != lastPaneByTab.count { lastPaneByTab = kept }
    }
    if !awaitingCreatedFrames.isEmpty { awaitingCreatedFrames.formIntersection(panes.keys) }
    if previousVisible != visiblePaneIDs || previousPanes != panes.keys {
      trimTerminalViews()
    }
    if let tab = currentTab, let split = pendingPaneSplits[tab.id],
      let pane = split.createdPane(in: tab.root),
      terminalViews.existing(pane)?.meta["ready"] as? Bool != true
    {
      awaitingCreatedFrames.insert(pane)
    }
    refreshLegacyAgentResumes(endpoint: endpoint)
    recoverVisiblePanes(endpoint: endpoint)
  }
  func openFolder() {
    directoryLocation = WorkspaceDirectoryLocation(endpoint: currentEndpoint)
  }
  func newWorkspace() {
    beginCreation(.new)
  }
  func reportFocus(completion: (() -> Void)? = nil) {
    if let completion { focusReportCompletions.append(completion) }
    focusReport?.cancel()
    let pane = focus
    let endpoint = WorkspaceSelection.endpoint(of: pane)
    let work = DispatchWorkItem { [weak self] in
      guard let self, self.focus == pane else { return }
      if !CommandLine.arguments.contains("--preview") && !self.isCreatingWorkspace(self.selected) {
        JamDefaults.shared.set(pane, forKey: "pane")
      }
      guard self.canNameWorkspaces, !pane.isEmpty, !Self.layoutPlaceholder(pane),
        !self.serverBusy.contains(endpoint),
        endpoint.isEmpty || self.remoteMessages[endpoint] == "Connected"
      else {
        let completions = self.focusReportCompletions
        self.focusReportCompletions.removeAll()
        for complete in completions { complete() }
        return
      }
      guard !self.sendingLayoutEdits.contains(endpoint),
        self.reportingFocus.insert(endpoint).inserted
      else {
        self.deferredFocusReport = true
        return
      }
      let incarnation = self.serverIncarnations[endpoint]
      let completions = self.focusReportCompletions
      self.focusReportCompletions.removeAll()
      endpointQueue(endpoint).async {
        let reply = rpc(["FocusPane": ["pane": pane]], endpoint: endpoint)
        DispatchQueue.main.async {
          self.reportingFocus.remove(endpoint)
          if self.serverIncarnations[endpoint] == incarnation,
            let state = reply["State"] as? [String: Any]
          {
            self.apply(state, endpoint: endpoint)
          }
          self.sendNextLayoutEdit(endpoint)
          self.flushDeferredFocus()
          for complete in completions { complete() }
        }
      }
    }
    focusReport = work
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.045, execute: work)
  }
  func flushDeferredFocus() {
    guard deferredFocusReport else { return }
    deferredFocusReport = false
    reportFocus()
  }
  func acknowledgePane(_ pane: String) {
    let endpoint = WorkspaceSelection.endpoint(of: pane)
    guard !serverBusy.contains(endpoint),
      endpoint.isEmpty || remoteMessages[endpoint] == "Connected",
      acknowledgingPanes.insert(pane).inserted
    else { return }
    endpointQueue(endpoint).async {
      _ = rpc(["Acknowledge": ["pane": pane]], endpoint: endpoint)
      DispatchQueue.main.async { self.acknowledgingPanes.remove(pane) }
    }
  }
  func restartPane(_ id: String, automatic: Bool = false) {
    if isUIPreview {
      uiDebug?.options.status = "Working"
      return
    }
    guard let pane = panes[id], pane.needsResume else { return }
    let endpoint = WorkspaceSelection.endpoint(of: id)
    var request: [String: Any] = ["Restart": ["pane": id]]
    if pane.agentRole != nil {
      guard !automatic, case .managed(let agent) = resumeState(for: pane) else { return }
      request = ["Coordination": ["action": "resume", "agent": agent]]
    }
    guard !serverBusy.contains(endpoint) else { return }
    guard restartingPanes.insert(id).inserted else { return }
    let generation = serverGenerations[endpoint, default: 0]
    let connection = remoteConnectionGenerations[endpoint, default: 0]
    paneErrors.removeValue(forKey: id)
    endpointQueue(endpoint).async { [request] in
      let response = rpc(request, endpoint: endpoint)
      // Coordination.Resume returns the agent record. The pane stays pending
      // until we have also read the state of the replacement terminal.
      let reply = response["Coordination"] != nil ? rpc("State", endpoint: endpoint) : response
      DispatchQueue.main.async {
        defer { self.restartingPanes.remove(id) }
        guard self.serverGenerations[endpoint, default: 0] == generation,
          self.remoteConnectionGenerations[endpoint, default: 0] == connection
        else { return }
        if let state = reply["State"] as? [String: Any] {
          self.apply(state, endpoint: endpoint)
          if let updated = self.panes[id], updated.needsResume {
            self.error =
              updated.launchError
              ?? (pane.agentRole != nil
                ? "The agent stopped during resume" : "The shell stopped during startup")
          }
        } else {
          self.error = reply["error"] as? String ?? "Could not confirm the terminal restarted"
        }
      }
    }
  }
  func newTab() {
    if isUIPreview {
      uiDebug?.options.addTab()
      return
    }
    if editingTab != nil {
      let window = terminalViews.existing(focus)?.window ?? NSApp.keyWindow
      window?.makeFirstResponder(nil)
    }
    guard let w = current, !isWorkspacePending(w.id) else { return }
    submitNewTab(workspace: w)
  }
  func canSplit(_ vertical: Bool, pane: String? = nil) -> Bool {
    if isUIPreview { return panes[pane ?? focus]?.agentRole != "coordinator" }
    guard let tab = currentTab, pendingPaneSplits[tab.id] == nil,
      !Self.layoutPlaceholder(pane ?? focus), let size = paneSizes[pane ?? focus]
    else { return false }
    return panes[pane ?? focus]?.agentRole != "coordinator"
      && SplitLayout.canSplit(size, vertical: vertical)
  }
  func split(_ vertical: Bool) {
    if isUIPreview {
      uiDebug?.options.vertical = vertical
      uiDebug?.options.split = true
      return
    }
    guard let tab = currentTab,
      let target = tab.root.ids.first(where: { $0 == focus }) ?? tab.root.ids.first
    else { return }
    guard canSplit(vertical, pane: target) else { return }
    let pending = PendingPaneSplit(
      tab: tab.id, source: target, vertical: vertical, previousPanes: tab.root.ids)
    // Publishing the layout edit can render the pane tree immediately.
    pendingPaneSplits[tab.id] = pending
    let accepted = submitLayout(
      ["Split": ["pane": target, "vertical": vertical]],
      endpoint: WorkspaceSelection.endpoint(of: target),
      preview: { layout in
        layout.lazy.flatMap(\.tabs).contains { $0.id == tab.id && $0.root.ids.contains(target) }
      },
      complete: { [weak self] reply in
        guard let self else { return }
        self.pendingPaneSplits.removeValue(forKey: tab.id)
        if reply["State"] != nil, let current = self.currentTab, current.id == tab.id,
          self.focus == target, let created = pending.createdPane(in: current.root)
        {
          self.focus = created
          self.focusTerminal()
        }
      })
    if !accepted { pendingPaneSplits.removeValue(forKey: tab.id) }
  }
  func close(_ pane: String) {
    if isUIPreview {
      if panes[pane]?.agentRole == "coordinator" {
        uiDebug?.dialog = .closeCoordinator
      } else if uiDebug?.options.split == true {
        uiDebug?.options.split = false
      } else if let currentTab {
        closeTab(currentTab)
      }
      return
    }
    guard currentRemoval == nil, !Self.layoutPlaceholder(pane) else { return }
    if let owner = workspaces.first(where: { $0.coordinator?.pane == pane }) {
      guard !isWorkspacePending(owner.id) else { return }
      presentRemovalConfirmation(owner, target: .coordinator(pane: pane))
      return
    }
    guard let target = currentTab, target.root.ids.contains(pane) else { return }
    submitClose(target, pane: pane)
  }

  func closeTab(_ target: Tab) {
    if isUIPreview {
      uiDebug?.options.closeTab(target.id)
      return
    }
    guard !Self.layoutPlaceholder(target.id) else { return }
    submitClose(target, pane: nil)
  }

  @discardableResult
  private func selectNeighborIfTabRemoved(_ id: String, from previous: Workspace) -> Bool {
    guard let workspace = current, selected == previous.id, workspace.id == previous.id,
      !workspace.tabs.contains(where: { $0.id == id }),
      let index = previous.tabs.firstIndex(where: { $0.id == id })
    else { return false }
    let next = workspace.tabs.dropFirst(index).first ?? workspace.tabs.last
    select(workspace.id, tab: next?.id ?? "")
    return true
  }

  private func submitClose(_ target: Tab, pane: String?) {
    let previous = currentTab?.id == target.id ? current : nil
    let originalFocus = focus
    let removeEmptyTab = config?.closeEmptyTabs ?? true
    var previewSelection: (tab: String, pane: String)?
    let request = pane.map { ["Close": ["pane": $0]] } ?? ["CloseTab": ["tab": target.id]]
    let accepted = submitLayout(
      request, endpoint: WorkspaceSelection.endpoint(of: target.id),
      preview: { layout in
        if let pane {
          return OptimisticLayout.removePane(pane, from: &layout, removeEmptyTab: removeEmptyTab)
        }
        guard let owner = layout.firstIndex(where: { $0.tabs.contains { $0.id == target.id } })
        else { return false }
        layout[owner].tabs.removeAll { $0.id == target.id }
        return true
      },
      complete: { [weak self] reply in
        guard let self, reply["error"] != nil, let previous, let previewSelection,
          self.selected == previous.id, self.surface == .terminals,
          self.tab == previewSelection.tab,
          previewSelection.pane.isEmpty || self.focus == previewSelection.pane,
          self.current?.tabs.contains(where: { $0.id == target.id }) == true
        else { return }
        self.select(previous.id, tab: target.id, pane: originalFocus)
      })
    guard accepted else { return }
    if editingTab == target.id && current?.tabs.contains(where: { $0.id == target.id }) != true {
      editingTab = nil
    }
    guard let previous else { return }
    if !selectNeighborIfTabRemoved(target.id, from: previous) {
      guard let pane, originalFocus == pane else { return }
      let size =
        paneCanvas.flatMap { $0.tab == target.id ? $0.size : nil } ?? target.root.minimumSize
      focus =
        PaneLayout(node: target.root, size: size).neighbor(of: pane) ?? visiblePaneIDs.first ?? ""
      focusTerminal()
    }
    previewSelection = (tab, focus)
  }
  func preview() {
    if PreviewCapture.loadStateIfRequested(into: self) { return }
    ready = false
    let p1 = Pane(
      id: "preview-a", title: "zsh", cwd: "~/Projects/jam", status: "idle", exited: false)
    let p2 = Pane(
      id: "preview-b", title: "Build", cwd: "~/Projects/jam", status: "working", exited: false)
    panes = [p1.id: p1, p2.id: p2]
    workspaces = [
      Workspace(
        id: "jam", name: "jam", path: "~/Projects/jam",
        tabs: [
          Tab(
            id: "main", name: "Development", root: .split(false, 0.54, .leaf(p1.id), .leaf(p2.id)))
        ]), Workspace(id: "notes", name: "Playground", path: "~/Projects/playground", tabs: []),
    ]
    if CommandLine.arguments.contains("--capture-demo") {
      configureDemoSidebar(for: "jam")
    }
    selected = "jam"
    tab = "main"
    focus = p1.id
  }

  func configureDemoSidebar(for workspace: String) {
    guard let index = workspaces.firstIndex(where: { $0.id == workspace }) else { return }
    connected = true
    workspaces[index].repository = "~/Projects/jam"
    workspaces[index].mainPath = "~/Projects/jam"
    workspaces[index].branch = "main"
    workspaces[index].coordinator = WorkspaceCoordinator(
      id: "preview-coordinator", pane: "preview-coordinator", provider: "claude")
    workspaces.append(
      Workspace(
        id: "worktree", name: "terminal-search", path: "~/Worktrees/jam/terminal-search",
        tabs: [],
        repository: "~/Projects/jam", mainPath: "~/Projects/jam",
        branch: "feature/terminal-search",
        parent: workspace))
    panes["preview-coordinator"] = Pane(
      id: "preview-coordinator", title: "Claude", cwd: "~/Projects/jam", status: "idle",
      exited: false, agentProvider: "claude", agentRole: "coordinator")
    configureDemoRemote()
    agentUsage[""] = [
      AgentUsageReport(
        provider: "claude", profileKey: "demo", accountKey: "demo", accountLabel: "Demo account",
        activeSessions: 1,
        windows: [
          AgentUsageWindow(key: "five_hour", label: "5h", percent: 31, resetsAt: nil),
          AgentUsageWindow(key: "weekly", label: "7d", percent: 18, resetsAt: nil),
        ], extra: nil, checking: false, checkedAt: nil, lastSuccessAt: nil, error: nil)
    ]
  }

  func configureDemoRemote() {
    let demoRemote = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"
    remotes = [
      RemoteMachine(
        id: demoRemote, name: "Build server", destination: "demo@build.example.invalid",
        os: MachineOS(platform: "linux", distro: "ubuntu", system: "Linux", arch: "x86_64"))
    ]
    remoteMessages[demoRemote] = "Connected"
    remotePersistence[demoRemote] = true
    loadedRemotes.insert(demoRemote)
    workspaces.append(
      Workspace(
        id: demoRemote + "|docs", name: "documentation", path: "~/Projects/docs", tabs: []))
  }
}
@main struct JamApp: App {
  init() {
    handleSSHAskpass()
    PreviewCapture.installIfRequested()
  }
  @StateObject var store = Store()
  var body: some Scene {
    Window("Jam", id: "main") {
      ContentView().environmentObject(store).onAppear { PreviewCapture.installIfRequested() }
        .onReceive(
          NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)
        ) { _ in InteractionTiming.event("App became active") }
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.didBecomeKeyNotification)) {
          note in
          guard let window = note.object as? NSWindow, window === NSApp.keyWindow,
            window.attachedSheet == nil, window.sheetParent == nil,
            window.firstResponder == window || window.firstResponder is TerminalNSView
          else { return }
          InteractionTiming.event("Window became key")
          store.focusTerminal()
        }
        .frame(minWidth: 800, minHeight: 520)
        .background(MainWindowPlacement())
        .background {
          GeometryReader { window in
            let size = window.size
            Color.clear.jamSheet(
              isPresented: $store.showSettings, onDismiss: store.appUpgrade.settingsDismissed
            ) {
              AppSettingsView(store: store, windowSize: size) { store.showSettings = false }
            }
          }
        }
        .jamSheet(isPresented: $store.showPalette) { CommandPalette().environmentObject(store) }
        .jamSheet(isPresented: $store.showRemote) {
          RemoteForm(remote: store.editingRemote, inspecting: store.inspectingRemote)
            .environmentObject(store)
        }
        .modifier(WorkspaceDialogs(store: store))
        .jamSheet(item: $store.coordinatorRecovery) { recovery in
          CoordinatorRecoveryView(recovery: recovery).environmentObject(store)
        }
        .jamSheet(isPresented: $store.showAgentIntegrations) { AgentIntegrations() }
        .jamSheet(isPresented: $store.showWorktree) { WorktreeForm().environmentObject(store) }
        .jamSheet(item: $store.worktreePicker) { context in
          WorktreePicker(context: context).environmentObject(store)
        }
        .jamSheet(
          item: Binding(
            get: { store.showSettings ? nil : store.serverAction },
            set: { store.serverAction = $0 })
        ) { action in
          ServerActionSheet(action: action).environmentObject(store)
        }
        .jamTheme(store.theme)
        .preferredColorScheme(store.colorScheme)
    }.defaultSize(width: 1100, height: 760).windowToolbarStyle(
      .unifiedCompact(showsTitle: false)
    ).commands {
      CommandGroup(after: .appSettings) {
        Button("Check for Updates…") { store.appUpgrade.check() }.disabled(store.showUIDebug)
        Button("Settings…") { store.execute("settings") }.disabled(store.showUIDebug)
          .keyboardShortcut(",", modifiers: .command)
        Button("Agent Integrations…") { store.execute("agent_integrations") }.disabled(
          store.showUIDebug)
      }
      CommandMenu("Terminal") {
        Button("Command Palette…") { store.execute("palette") }.keyboardShortcut(
          store.shortcut("palette"))
        Button("New Worktree…") { store.execute("new_worktree") }.disabled(
          !store.enabled("new_worktree"))
        Button("Open Worktree…") { store.execute("open_worktree") }.disabled(
          !store.enabled("open_worktree"))
        Group {
          Button("Increase Font Size") { store.fontScale = min(2, store.fontScale + 0.1) }
            .keyboardShortcut("+")
          Button("Decrease Font Size") { store.fontScale = max(0.7, store.fontScale - 0.1) }
            .keyboardShortcut("-")
          Button("Reset Font Size") { store.fontScale = 1 }.keyboardShortcut("0")
        }.disabled(store.showUIDebug)
      }
      CommandGroup(replacing: .newItem) {
        Button("New Workspace") { store.execute("new_workspace") }
        Button("Open Workspace…") { store.execute("open_workspace") }.keyboardShortcut(
          store.shortcut("open_workspace"))
        Button("New Tab") { store.execute("new_tab") }.keyboardShortcut(store.shortcut("new_tab"))
        Button("Close Pane") { store.execute("close_pane") }.keyboardShortcut(
          store.shortcut("close_pane"))
        Divider()
        Button("Split Right") { store.execute("split_right") }.keyboardShortcut(
          store.shortcut("split_right"))
        Button("Split Down") { store.execute("split_down") }.keyboardShortcut(
          store.shortcut("split_down"))
      }
    }
  }
}
struct ContentView: View {
  @EnvironmentObject var store: Store
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var windowWidth: CGFloat = 1100
  @State private var sidebarInset: CGFloat = 0
  @AppStorage("workspaceSidebarWidth", store: JamDefaults.shared) private var sidebarWidth = 236.0
  @State private var columns = NavigationSplitViewVisibility.automatic
  @State private var detailWidth: CGFloat = 540
  @State private var detailHeight: CGFloat = 600
  @State private var toolbarActionsWidth: CGFloat = 28
  private func visibleSidebarWidth(in width: CGFloat) -> CGFloat {
    min(max(196, sidebarWidth), max(196, width - SidebarGeometry.minimumDetailWidth))
  }

  var body: some View {
    if store.showUIDebug {
      UIDebugPreview { store.showUIDebug = false }
        .background(NativeContextMenus(theme: store.theme))
        .toolbarBackground(.hidden, for: .windowToolbar)
    } else {
      mainWorkspace.overlay {
        PaneDragLayer(controller: store.paneDragController).allowsHitTesting(false)
      }
    }
  }

  private var mainWorkspace: some View {
    NavigationSplitView(columnVisibility: $columns) {
      VStack(spacing: 4) {
        HStack {
          Text("WORKSPACES").font(.caption).foregroundStyle(.secondary)
          Spacer()
          Button(action: store.newWorkspace) {
            SidebarAddIcon()
          }.buttonStyle(.plain).accessibilityLabel("New Workspace").help("New Workspace")
        }.padding(.leading, 12).padding(.trailing, 4).padding(.vertical, 5)
        WorkspaceSidebar(store: store) { width, splitWidth, inset in
          // SwiftUI sizes the content, while the user's preference is the divider position.
          if sidebarInset != inset {
            sidebarInset = inset
          } else if width >= 196 && abs(width - visibleSidebarWidth(in: splitWidth)) > 0.5 {
            sidebarWidth = width.rounded()
          }
        }.frame(maxWidth: .infinity, maxHeight: .infinity)
        UsagePanel().environmentObject(store)
        MachineList().environmentObject(store)
      }
      .padding(.vertical, 4)
      .padding(.horizontal, 8)
      .padding(.top, 4)
      .padding(.bottom, 8)
      .background(Color(nsColor: store.theme.background))
      .navigationSplitViewColumnWidth(
        min: max(0, 196 - sidebarInset),
        ideal: max(0, visibleSidebarWidth(in: windowWidth) - sidebarInset),
        max: .infinity)
    } detail: {
      workspaceContent
        .background(Color(nsColor: store.theme.background), ignoresSafeAreaEdges: .top)
        .jamSheet(item: $store.workspaceChanges) { changes in
          WorkspaceChangesView(store: store, changes: changes)
            .frame(width: max(400, detailWidth * 0.9), height: max(220, detailHeight * 0.9))
        }
        .jamSheet(item: $store.expandedPreview) { model in
          FilePreviewView(model: model, store: store, expanded: true)
            .frame(
              width: max(300, detailWidth * 0.9),
              height: max(220, detailHeight * 0.9)
            )
            .onExitCommand { store.expandedPreview = nil }
        }
        .onGeometryChange(for: CGSize.self) {
          $0.size
        } action: {
          detailWidth = $0.width
          detailHeight = $0.height
        }
    }
    .navigationSplitViewStyle(.balanced)
    .onGeometryChange(for: CGFloat.self) {
      $0.size.width
    } action: {
      windowWidth = $0
    }
    .toolbar {
      if store.surface == .terminals, store.currentRemoval == nil, !store.isLoadingSelectedRemote,
        let current = store.current, !current.tabs.isEmpty
      {
        let tabs = ToolbarItem(id: "workspace-tabs", placement: .navigation) {
          WorkspaceTitleBar(
            store: store, current: current,
            tabWidthLimit: detailWidth - toolbarActionsWidth - 68
          )
          // The toolbar host otherwise animates its entire intrinsic-width change.
          .transaction { $0.animation = nil }
        }
        if #available(macOS 26, *) { tabs.sharedBackgroundVisibility(.hidden) } else { tabs }
      }
      // A standalone Spacer becomes AppKit's flexible-space item between these groups.
      ToolbarItem(placement: .primaryAction) { Spacer() }
      let actions = ToolbarItem(id: "workspace-settings", placement: .primaryAction) {
        HStack(spacing: 6) {
          UpgradeAvailableChip(controller: store.appUpgrade)
          Button(action: store.openSettings) {
            Image(systemName: "gearshape").frame(width: 28, height: 28).contentShape(Rectangle())
          }.buttonStyle(.plain).accessibilityLabel("Settings").help("Settings")
        }
        .onGeometryChange(for: CGFloat.self, of: { $0.size.width }) { toolbarActionsWidth = $0 }
      }
      if #available(macOS 26, *) {
        actions.sharedBackgroundVisibility(.hidden)
      } else {
        actions
      }
    }
    .background(WorkspaceWindowBackground(theme: store.theme))
    .background(NativeContextMenus(theme: store.theme))
    .toolbarBackground(.hidden, for: .windowToolbar)
  }

  private var selectedMachineName: String {
    store.remotes.first { $0.id == store.currentEndpoint }?.name ?? store.currentEndpoint
  }

  private var workspaceContent: some View {
    ZStack {
      if let removal = store.currentRemoval {
        ZStack {
          if removal.showsSpinner {
            ProgressView().accessibilityLabel(removal.action.label)
          }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
      } else if let creation = store.workspaceCreations[store.selected] {
        // A transport failure must leave Dismiss and Retry visible during reconnection.
        WorkspaceCreationView(creation: creation).environmentObject(store)
          .frame(maxWidth: .infinity, maxHeight: .infinity).transition(.opacity)
      } else if store.isLoadingSelectedRemote {
        ProgressView("Connecting to \(selectedMachineName)…")
          .frame(maxWidth: .infinity, maxHeight: .infinity)
          .transition(.opacity)
      } else if !store.currentEndpoint.isEmpty,
        store.remoteConnectionState(store.currentEndpoint) != .connected
          || store.serverBusy.contains(store.currentEndpoint)
      {
        let endpoint = store.currentEndpoint
        let state = store.remoteConnectionState(endpoint)
        let phase = store.serverPhases[endpoint].map { $0.hasSuffix("…") ? $0 : $0 + "…" }
        RemoteUnavailable(
          name: selectedMachineName,
          status: phase ?? (state.isAttempting ? state.label ?? "Connecting…" : "Offline"),
          canReconnect: store.machineActions(endpoint).canReconnect
            && !store.serverBusy.contains(endpoint)
        ) {
          store.reconnectMachine(endpoint)
        }
      } else {
        VStack(spacing: 0) {
          if store.displayedWorkspaces.isEmpty && store.currentEndpoint.isEmpty {
            VStack(spacing: 12) {
              if store.starting {
                ProgressView("Opening terminal…")
              } else if store.error.isEmpty {
                Button("Open Terminal") { store.openInitialWorkspace() }
              } else {
                Text("Unable to open terminal").foregroundStyle(.secondary)
              }
            }.frame(maxWidth: .infinity, maxHeight: .infinity)
          } else {
            if store.surface == .coordinator, let coordinator = store.current?.coordinator {
              PaneTree(node: .leaf(coordinator.pane), tab: coordinator.pane).padding(5)
            } else if let t = store.currentTab {
              GeometryReader { geometry in
                let viewport = CGSize(
                  width: max(0, geometry.size.width - 10),
                  height: max(0, geometry.size.height - 10))
                let canvas = SplitLayout.canvas(viewport: viewport)
                Group {
                  if t.root.ids.isEmpty && store.filePreviews[t.id] == nil {
                    VStack(spacing: 12) {
                      Text("No terminals").foregroundStyle(.secondary)
                      Button("New Terminal") { store.request(["NewPane": ["tab": t.id]]) }
                    }.frame(maxWidth: .infinity, maxHeight: .infinity)
                      .background(EmptyPaneDropSurface(tab: t.id))
                  } else {
                    PaneTree(node: t.root, tab: t.id).id(t.id)
                  }
                }.frame(width: canvas.width, height: canvas.height).padding(5).clipped()
              }
            } else {
              VStack(spacing: 12) {
                Text(
                  store.unavailableRestoredRemote
                    ? "No workspace selected"
                    : store.current == nil ? "No workspaces" : "No terminals"
                )
                .font(.title2).fontWeight(.semibold)
                if store.current == nil && !store.currentEndpoint.isEmpty
                  && !store.unavailableRestoredRemote
                {
                  Text(store.remoteMessages[store.currentEndpoint] ?? "Connecting…")
                    .foregroundStyle(.secondary).multilineTextAlignment(.center)
                }
                if store.current == nil && !store.unavailableRestoredRemote {
                  Button("New Workspace") { store.newWorkspace() }
                    .disabled(
                      !store.currentEndpoint.isEmpty
                        && store.remoteMessages[store.currentEndpoint] != "Connected")
                } else if store.current != nil {
                  Button("New Tab") { store.execute("new_tab") }
                }
              }.frame(maxWidth: .infinity, maxHeight: .infinity)
            }
          }
          if store.busy && !store.movingLayout {
            ProgressView("Working…").controlSize(.small).padding(6)
          }
        }.transition(.opacity)
      }
    }
    .animation(
      reduceMotion ? nil : .easeInOut(duration: 0.2), value: store.isLoadingSelectedRemote
    )
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    .background(Color(nsColor: store.theme.background))
    .overlay(alignment: .bottom) {
      QuickToast(message: $store.quickToast)
        .padding(.bottom, 14)
        .allowsHitTesting(false)
    }
    .overlay(alignment: .bottomTrailing) {
      AppStatusOverlay(store: store, controller: store.appUpgrade)
    }
  }
}
struct WorkspaceTitleBar: View {
  @ObservedObject var store: Store
  let current: Workspace
  let tabWidthLimit: CGFloat
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private struct Chip: Identifiable, Equatable {
    let id: String
    let tabID: String
    let name: String
    let status: ActivityStatus?
    let provider: String?
    let width: CGFloat
    let tint: String?
    let selected: Bool
  }

  var body: some View {
    let chips = current.tabs.map { tab in
      let status = store.activityStatus(for: tab)
      return Chip(
        id: store.tabCreationOrigins[tab.id] ?? tab.id, tabID: tab.id, name: tab.name,
        status: status, provider: store.provider(for: tab, in: current),
        width: TabDragView.preferredWidth(for: tab.name, showsStatus: status != nil),
        tint: tab.tint, selected: store.currentTab?.id == tab.id)
    }
    let targetWidth = max(0, chips.reduce(CGFloat(0)) { $0 + $1.width + 3 } - 3)
    let availableWidth = max(80, tabWidthLimit)
    return ChipRow(
      items: chips, spacing: 3, width: { $0.width },
      enclosingWidth: { min($0, availableWidth) + 32 }
    ) { cells, naturalWidth in
      let visibleWidth = min(naturalWidth, availableWidth)
      Color.clear.frame(width: visibleWidth + 32, height: 32)
        .overlay(alignment: .leading) {
          ScrollView(.horizontal, showsIndicators: false) {
            Color.clear.frame(width: naturalWidth, height: 32)
              .overlay(alignment: .leading) { tabStrip(cells) }
              .background {
                if let selected = cells.first(where: { $0.item.selected }),
                  naturalWidth == targetWidth, store.draggingTab == nil
                {
                  TabSelectionReveal(
                    minX: selected.x, maxX: selected.x + selected.width,
                    viewport: visibleWidth, document: naturalWidth)
                }
              }
          }
          .defaultScrollAnchor(.leading)
          .frame(width: visibleWidth)
        }
        .overlay(alignment: .leading) {
          if current.tabs.contains(where: { !$0.root.ids.isEmpty }) {
            Button(action: store.newTab) {
              Image(systemName: "plus").frame(width: 28, height: 28).contentShape(Rectangle())
            }.buttonStyle(.plain).help("New Tab").accessibilityLabel("New Tab")
              .disabled(store.isCreatingWorkspace(current.id))
              .offset(x: visibleWidth + 4)
          }
        }
    }.id(current.id)
  }

  private func tabStrip(_ cells: [PositionedChip<Chip>]) -> some View {
    ZStack(alignment: .leading) {
      ForEach(cells) { cell in
        let entry = cell.item
        let id = entry.tabID
        let selected = entry.selected
        let tint = entry.tint.flatMap(WorkspaceTint.color)
        DraggableTab(
          id: id, origin: entry.id, title: entry.name,
          selected: selected, tint: tint,
          activityStatus: entry.status, provider: entry.provider,
          editing: store.editingTab == id,
          tintMenu: { store.tintEntry(for: .tab(id)) },
          edit: { if !Store.layoutPlaceholder(id) { store.editingTab = id } },
          rename: { value in
            guard store.editingTab == id else { return }
            store.editingTab = nil
            if let name = value?.trimmingCharacters(
              in: .whitespacesAndNewlines),
              !name.isEmpty
            {
              store.rename(id, to: name)
            }
            store.focusTerminal()
          },
          click: { if let w = store.current { store.select(w.id, tab: id) } },
          close: {
            if let tab = current.tabs.first(where: { $0.id == id }) { store.closeTab(tab) }
          },
          begin: { !store.isUIPreview && store.beginTabDrag(id) }, end: { store.cancelTabDrag() },
          siblings: current.tabs.map(\.id),
          reorder: { store.previewTabMove(to: $0) },
          drop: { store.finishTabDrag() }
        )
        .frame(width: cell.width, height: 28)
        .background {
          let shape = Capsule()
          shape.fill(Color(nsColor: store.theme.tabFill(selected: selected, tint: tint)))
          if !selected {
            shape.strokeBorder(
              Color(nsColor: tint ?? store.theme.paneBorder(focused: false)), lineWidth: 1
            )
          }
        }
        .overlay {
          if store.editingTab == id {
            Capsule().strokeBorder(Color(nsColor: store.theme.accent), lineWidth: 1.5)
              .allowsHitTesting(false)
          }
        }
        .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: entry.tint)
        .opacity(store.draggingTab == id ? 0 : 1)
        .chipPosition(cell, height: 28)
        .id(entry.id).accessibilityLabel(entry.name).accessibilityValue(
          selected ? "Selected" : ""
        )
      }
    }
    .frame(width: 0, height: 32, alignment: .leading)
  }

}

struct PaneTree: View {
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @EnvironmentObject var store: Store
  let node: Node
  let tab: String
  @State private var ratios: [String: Double] = [:]
  @State private var ratioPaneIDs: [String] = []
  @State private var dividerDrag: LayoutDrag?
  var body: some View {
    let pending = store.pendingPaneSplits[tab]
    let terminals = pending?.preview(in: node) ?? node
    let lifted = store.liftedPane
    let remaining = terminals.removing(lifted) ?? .empty
    let model = store.filePreviews[tab]
    let dock = store.previewDocks[tab] ?? PreviewDock()
    GeometryReader { geometry in
      let local =
        model != nil && lifted != PreviewDock.pane
        ? dock.layout(in: remaining, width: geometry.size.width) : nil
      let preview = local?.tree ?? remaining
      let showingPreview = preview.ids.contains(where: { $0 == pending?.placeholder })
      let layout = PaneLayout(
        node: preview, size: geometry.size, ratios: ratioPaneIDs == preview.ids ? ratios : [:])
      let sizes: [String: CGSize] = Dictionary(
        uniqueKeysWithValues: layout.panes.compactMap { pane in
          pane.id == PreviewDock.pane || Store.layoutPlaceholder(pane.id)
            ? nil : (pane.id, pane.frame.size)
        })
      ZStack(alignment: .topLeading) {
        if let model {
          let rect = layout.panes.first { $0.id == PreviewDock.pane }?.frame
          FilePreviewView(model: model, store: store)
            .id(model.id)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .overlay(
              RoundedRectangle(cornerRadius: 10)
                .strokeBorder(Color(nsColor: store.theme.paneBorder(focused: false)))
                .allowsHitTesting(false)
            )
            .padding(1)
            .background(PaneDropSurface(pane: PreviewDock.pane, preview: ""))
            .frame(width: rect?.width ?? 0, height: rect?.height ?? 0)
            .clipped()
            .position(x: rect?.midX ?? 0, y: rect?.midY ?? 0)
            .opacity(rect == nil ? 0 : 1)
            .allowsHitTesting(rect != nil)
            .transition(.opacity)
        }
        ForEach(layout.panes.filter { $0.id != PreviewDock.pane }) { pane in
          let placeholder = Store.layoutPlaceholder(pane.id)
          PaneCard(id: pane.id, starting: placeholder, desiredSize: pane.frame.size)
            .frame(width: pane.frame.width, height: pane.frame.height)
            .clipped()
            .position(x: pane.frame.midX, y: pane.frame.midY)
            .zIndex(placeholder ? -1 : 0)
            .transition(.identity)
        }
        ForEach(layout.dividers) { divider in
          Rectangle().fill(Color.clear)
            .frame(width: divider.frame.width, height: divider.frame.height)
            .contentShape(Rectangle())
            .offset(x: divider.frame.minX, y: divider.frame.minY)
            .transition(.identity)
            .onHover { inside in
              if inside {
                if divider.vertical {
                  NSCursor.resizeUpDown.set()
                } else {
                  NSCursor.resizeLeftRight.set()
                }
              } else {
                NSCursor.arrow.set()
              }
            }
            .gesture(
              DragGesture(coordinateSpace: .named("pane-layout-\(tab)"))
                .onChanged { value in
                  if dividerDrag == nil { dividerDrag = LayoutDrag(store, id: tab) }
                  ratioPaneIDs = preview.ids
                  let total = divider.vertical ? divider.parent.height : divider.parent.width
                  let position =
                    divider.vertical
                    ? value.location.y - divider.parent.minY
                    : value.location.x - divider.parent.minX
                  ratios[divider.id] = min(
                    0.9, max(0.1, position / max(1, total - SplitLayout.divider)))
                }
                .onEnded { _ in
                  defer { dividerDrag = nil }
                  if let ratio = ratios[divider.id] {
                    if let path = PreviewDock.terminalPath(divider.path, dock: local?.divider) {
                      store.commitDivider(tab: tab, path: path, ratio: ratio, drag: dividerDrag)
                    } else {
                      var resized = dock
                      resized.fraction = dock.before ? ratio : 1 - ratio
                      store.previewDocks[tab] = resized
                    }
                    ratios.removeValue(forKey: divider.id)
                  }
                }
            )
            .allowsHitTesting(!showingPreview && store.liftedPane == nil)
        }
      }.coordinateSpace(name: "pane-layout-\(tab)")
        .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: preview.ids)
        .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: dock)
        .onChange(of: preview.ids) { _, _ in ratios.removeAll() }
        .onChange(of: geometry.size, initial: true) { _, size in
          if store.currentTab?.id == tab { store.paneCanvas = (tab, size) }
        }
        .onChange(of: sizes, initial: true) { _, sizes in
          let drag = store.paneDragController
          if drag.started { drag.update(drag.lastPoint) }
          if store.currentTab?.id == tab && store.paneSizes != sizes { store.paneSizes = sizes }
        }
    }.transition(.identity)
  }
}
struct PaneCard: View {
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @EnvironmentObject var store: Store
  @Environment(\.displayScale) private var displayScale
  let id: String
  var starting = false
  var desiredSize: CGSize?
  private let headerHeight: CGFloat = 34
  private let cardInset: CGFloat = 1
  private let terminalInset: CGFloat = 2
  private var dividerHeight: CGFloat { 1 / displayScale }
  private var terminalSize: CGSize? {
    desiredSize.map { size in
      let insets = 2 * (cardInset + terminalInset)
      return CGSize(
        width: max(1, size.width - insets),
        height: max(1, size.height - headerHeight - dividerHeight - insets))
    }
  }
  var pane: Pane? { store.panes[id] }
  private var paneHeaderTitle: String? {
    if pane?.agentRole == "coordinator" { return "Coordinator" }
    if pane?.agentRole == "reviewer" { return "Reviewer" }
    if let provider = pane?.agentProvider {
      return AgentBrand.image(provider) == nil ? provider : nil
    }
    return pane?.title ?? "Terminal"
  }

  private func header(width: CGFloat) -> some View {
    HStack(spacing: 8) {
      HStack(spacing: 8) {
        HStack(spacing: 8) {
          HStack(spacing: 8) {
            if let pane, pane.isAIPane {
              ActivityIndicator(status: pane.activityStatus).frame(width: 10, height: 10)
            }
            AgentBrandIcon(provider: pane?.agentProvider)
              .accessibilityLabel(pane?.agentProvider.map(AgentBrand.name) ?? "Terminal")
              .help(pane?.agentProvider.map(AgentBrand.name) ?? "Terminal")
            if let title = paneHeaderTitle {
              Text(title)
                .font(.system(size: 11, weight: .medium, design: .monospaced))
                .foregroundStyle(.primary)
                .lineLimit(1).truncationMode(.middle).layoutPriority(1)
            }
          }
          .layoutPriority(1)
          .id(pane?.agentProvider)
          .transition(.opacity)
          if let pane {
            // Remote directories are display strings. File URL inference probes the Mac filesystem.
            Text((pane.cwd as NSString).lastPathComponent)
              .font(.system(size: 10, design: .monospaced)).foregroundStyle(.secondary).lineLimit(1)
          }
        }
        .layoutPriority(1)
        .overlay {
          if !store.isUIPreview && !starting && pane?.agentRole != "coordinator" {
            PaneDragHandle(pane: id, store: store)
          }
        }
        if let pane, !starting, !pane.needsResume, !pane.progress.isEmpty,
          width >= PaneProgress.minimumPaneWidth
        {
          PaneProgress(steps: pane.progress, preview: store.uiDebug)
        }
        Spacer(minLength: 0)
          .frame(maxHeight: .infinity)
          .overlay {
            if !store.isUIPreview && !starting && pane?.agentRole != "coordinator" {
              PaneDragHandle(pane: id, store: store)
            }
          }
        if let pane, !starting, !pane.needsResume {
          PaneLinkChips(store: store, pane: pane, width: width)
        }
      }
      .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
      .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: pane?.agentProvider)
      .animation(reduceMotion ? nil : WorkspaceFinder.animation, value: pane?.progress.isEmpty)
      if let pane,
        pane.status == "recovery_failed" && !pane.exited
          && (pane.agentRole == nil || store.resumeState(for: pane)?.canResume == true)
      {
        Button("Resume") { store.restartPane(id) }
      }
      if pane?.status == "recovery_failed" {
        Text("Recovery paused").foregroundStyle(.secondary)
      }
      if !starting && pane?.agentRole != "coordinator" {
        Button {
          store.focus = id
          store.split(false)
        } label: {
          Image(systemName: "rectangle.split.2x1")
        }.accessibilityLabel("Split right")
          .help(
            store.canSplit(false, pane: id) ? "Split right" : "Not enough space to split right"
          )
          .disabled(!store.canSplit(false, pane: id))
        Button {
          store.focus = id
          store.split(true)
        } label: {
          Image(systemName: "rectangle.split.1x2")
        }.accessibilityLabel("Split down")
          .help(store.canSplit(true, pane: id) ? "Split down" : "Not enough space to split down")
          .disabled(!store.canSplit(true, pane: id))
      }
      if !starting {
        Button {
          store.close(id)
        } label: {
          Image(systemName: "xmark")
        }.help(pane?.agentRole == "coordinator" ? "Close Coordinator" : "Close terminal")
      }
    }.buttonStyle(.plain).font(.system(size: 10)).padding(.horizontal, 12)
      .frame(height: headerHeight)
      .background(store.theme.paneHeader).background(Color(nsColor: store.theme.background))
  }

  private var previewOutput: String {
    if id == "preview-c" { return "❯ cargo test\n\nrunning 3 tests\n\ntest result: ok." }
    if store.isUIPreview {
      if pane?.agentRole == "coordinator" {
        return
          "Claude · Coordinator\n\n› Review the worktree changes and assign follow-up tasks.\n\n  search    Working\n  sidebar   Blocked\n  docs      Done"
      }
      if pane?.agentProvider == nil { return "❯ " }
      if store.selected == "sample-build|build" {
        return
          "demo@build:~/Projects/release $ git status\nOn branch main\n\nNothing to commit, working tree clean."
      }
      if store.selected == "jam" {
        return "❯ git status\nOn branch main\n\nNothing to commit, working tree clean."
      }
      return
        "❯ git status\nOn branch feature/\(store.selected)\n\n❯ cargo build\n   Compiling jam-core\n   Compiling jam-render\n    Finished dev profile\n\n❯ "
    }
    if id == "preview-a" {
      return "❯ git status\nOn branch main\n\nNothing to commit, working tree clean.\n\n❯ "
    }
    return
      "❯ cargo build\n   Compiling jam-core\n   Compiling jam-render\n\n    Finished dev profile\n\nWatching for changes…"
  }

  var body: some View {
    VStack(spacing: 0) {
      GeometryReader { geometry in header(width: geometry.size.width) }
        .frame(height: headerHeight)
      Divider().frame(height: dividerHeight)
      if starting {
        ProgressView().accessibilityLabel("Starting terminal")
          .frame(maxWidth: .infinity, maxHeight: .infinity)
          .background(Color(nsColor: store.theme.terminalBackground))
      } else if store.isUIPreview ? pane?.exited != true : id.hasPrefix("preview") {
        Text(previewOutput).font(.system(size: 12, design: .monospaced)).foregroundStyle(.primary)
          .padding(16).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
          .background(Color(nsColor: store.theme.terminalBackground))
      } else if pane?.exited == true {
        Group {
          if store.restartingPanes.contains(id) {
            ProgressView(pane?.agentRole != nil ? "Resuming agent…" : "Starting shell…")
              .frame(maxWidth: .infinity, maxHeight: .infinity)
          } else {
            if pane?.agentRole != nil {
              AgentStoppedView(pane: pane!).environmentObject(store)
            } else {
              VStack(spacing: 12) {
                ContentUnavailableView(
                  "Session stopped", systemImage: "pause.circle",
                  description: Text("Start a new shell to continue in this folder."))
                Button("Start Shell") { store.restartPane(id) }
              }.frame(maxWidth: .infinity, maxHeight: .infinity)
            }
          }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background {
          StoppedPaneFocusSurface(selected: store.focus == id) { store.focus = id }
        }
      } else {
        TerminalSurface(
          pool: store.terminalViews, pane: id, fontScale: store.fontScale, theme: store.theme,
          desiredSize: store.dragGridSizes[id] ?? terminalSize,
          copyOnSelect: store.config?.copyOnSelect ?? true,
          focused: store.focus == id,
          isCurrentFocus: { store.focus == id },
          onFocus: {
            guard store.visiblePaneIDs.contains(id) else { return }
            if let surface = store.previewSurface {
              store.filePreviews[surface]?.drawerFinder?.selected = false
            }
            if store.focus != id {
              var transaction = Transaction(animation: nil)
              transaction.disablesAnimations = true
              withTransaction(transaction) { store.focus = id }
            }
            store.acknowledgePane(id)
          },
          onGeometryFocus: { ready in
            store.reportFocus(completion: ready)
          }, onError: { store.paneErrors[id] = $0 },
          onSelectionCopy: {
            store.quickToast = QuickToastMessage(text: "Copied to clipboard")
          },
          previewLocation: { store.preview($0, from: id) },
          previewCwd: pane?.cwd ?? "",
          previewSupported: store.capabilitiesByEndpoint[WorkspaceSelection.endpoint(of: id)]?
            .contains("file_preview"),
          onReady: store.awaitingCreatedFrames.contains(id)
            ? { store.awaitingCreatedFrames.remove(id) } : nil
        ).id(
          "\(id)-\(pane?.exited ?? false)"
        ).frame(maxWidth: .infinity, maxHeight: .infinity)
          .padding(terminalInset)
          .background(Color(nsColor: store.theme.terminalBackground))
          .overlay {
            if store.awaitingCreatedFrames.contains(id) && store.paneErrors[id] == nil {
              ZStack {
                Color(nsColor: store.theme.terminalBackground)
                ProgressView()
              }.transition(.opacity)
            }
          }
          .animation(
            NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
              ? nil : .easeOut(duration: 0.18),
            value: store.awaitingCreatedFrames.contains(id))
      }
    }.overlay(alignment: .topTrailing) {
      if store.showFind && store.focus == id {
        WorkspaceFindBar(finder: store.finder)
      }
    }.overlay(alignment: .bottomLeading) {
      if pane?.exited != true, let e = store.paneErrors[id] {
        Text(WarningContent(e).summary).font(.caption).padding(6).background(.regularMaterial)
      }
    }.clipShape(RoundedRectangle(cornerRadius: 10)).overlay(
      RoundedRectangle(cornerRadius: 10).strokeBorder(
        Color(nsColor: store.theme.paneBorder(focused: store.focus == id)),
        lineWidth: 1)
    ).shadow(color: .black.opacity(0.07), radius: 10, y: 4).padding(cardInset)
      .background {
        if !starting {
          PaneDropSurface(pane: id, preview: id.hasPrefix("preview") ? previewOutput : "")
        }
      }
      .opacity(store.draggingPane == id ? 0.65 : 1)
      .onTapGesture {
        if !starting && (pane?.exited == true || store.terminalViews.existing(id) == nil) {
          if store.isUIPreview { store.uiDebug?.options.secondFocused = id == "preview-c" }
          store.focus = id
        }
      }
  }
}
private struct StoppedPaneFocusSurface: NSViewRepresentable {
  let selected: Bool
  let select: () -> Void

  final class FocusView: NSView {
    var select: (() -> Void)?
    var selected = false
    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with event: NSEvent) {
      select?()
      window?.makeFirstResponder(self)
    }
    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      if selected && !TerminalInputGate.blocked { window?.makeFirstResponder(self) }
    }
  }

  func makeNSView(context: Context) -> FocusView { FocusView() }
  func updateNSView(_ view: FocusView, context: Context) {
    view.select = select
    if view.selected != selected {
      view.selected = selected
      if selected && !TerminalInputGate.blocked { view.window?.makeFirstResponder(view) }
    }
  }
}
struct TerminalSurface: NSViewRepresentable {
  let pool: TerminalViewPool
  let pane: String
  let fontScale: Double
  let theme: JamTheme
  var desiredSize: CGSize?
  let copyOnSelect: Bool
  let focused: Bool
  let isCurrentFocus: () -> Bool
  let onFocus: () -> Void
  let onGeometryFocus: (@escaping () -> Void) -> Void
  let onError: (String?) -> Void
  let onSelectionCopy: () -> Void
  var previewLocation: ((PreviewLocation) -> Void)? = nil
  var previewCwd = ""
  var previewSupported: Bool? = nil
  var onReady: (() -> Void)? = nil
  func makeNSView(context: Context) -> TerminalSurfaceHost {
    TerminalSurfaceHost(terminal: pool.view(for: pane))
  }
  func updateNSView(_ host: TerminalSurfaceHost, context: Context) {
    let v = host.terminal
    guard v.layoutHost === host else { return }
    v.previewLocation = previewLocation
    v.hover.cwd = previewCwd
    v.hover.supported = previewSupported
    v.copyOnSelect = copyOnSelect
    v.fontScale = fontScale
    v.theme = theme
    if v.desiredSize != desiredSize {
      v.desiredSize = desiredSize
      host.needsLayout = true
    }
    v.onFocus = onFocus
    v.isCurrentFocus = isCurrentFocus
    v.onGeometryFocus = onGeometryFocus
    v.onReady = onReady
    v.onError = onError
    v.onSelectionCopy = onSelectionCopy
    if v.focused != focused {
      v.focused = focused
      if focused {
        DispatchQueue.main.async { [weak v] in
          guard let v, v.isCurrentFocus?() == true, !TerminalInputGate.blocked,
            let window = v.window, window.isKeyWindow,
            window.attachedSheet == nil, !v.isHiddenOrHasHiddenAncestor
          else { return }
          if window.firstResponder !== v { window.makeFirstResponder(v) }
        }
      }
    }
  }
}
final class DisplayTarget: NSObject {
  weak var owner: TerminalNSView?
  @objc func tick() { owner?.render() }
}
final class TerminalNSView: NSView, NSTextInputClient, NSMenuItemValidation {
  let pane: String
  weak var layoutHost: TerminalSurfaceHost?
  var handle: UnsafeMutableRawPointer?
  private var retired = false
  var displayClock: CADisplayLink?
  var displayTarget: DisplayTarget?
  var occlusionObserver: NSObjectProtocol?
  var geometryObservers: [NSObjectProtocol] = []
  var ownsGeometry = false
  var geometryClaimPending = false
  var onFocus: (() -> Void)?
  var isCurrentFocus: (() -> Bool)?
  var onGeometryFocus: ((@escaping () -> Void) -> Void)?
  var marked = NSAttributedString(string: "")
  var onError: ((String?) -> Void)?
  var onSelectionCopy: (() -> Void)?
  var meta: [String: Any] = [:]
  var screenText = ""
  var onReady: (() -> Void)?
  var lastError: String?
  var receivedErrorState = false
  var fontScale: Double = 1
  var theme = JamTheme.midnight {
    didSet { if oldValue != theme { updateTerminalAppearance() } }
  }
  var desiredSize: CGSize?
  var focused = false
  var tracking: NSTrackingArea?
  var copyOnSelect = true
  var selectionOrigin: NSEvent?
  private var selectedWord = false
  var selecting = false
  var applicationDrag = false
  private var linkClick = false
  private var clickSequence: UInt = 0
  private var selectionCopyReported = false
  lazy var hover = TerminalHover(self)
  var previewLocation: ((PreviewLocation) -> Void)?
  var openWebURL: (URL) -> Bool = { NSWorkspace.shared.open($0) }
  var copyPasteboard: NSPasteboard = .general
  var scrollRemainder: Double = 0
  let composition = NSTextField(labelWithString: "")
  var cellSize: NSSize {
    let scale = window?.backingScaleFactor ?? 1
    return NSSize(
      width: (8.4 * scale * fontScale).rounded() / scale,
      height: (19 * scale * fontScale).rounded() / scale)
  }
  var cursorRect: NSRect {
    NSRect(
      x: CGFloat(meta["cursor_x"] as? Int ?? 0) * cellSize.width,
      y: bounds.height - CGFloat((meta["cursor_y"] as? Int ?? 0) + 1) * cellSize.height,
      width: cellSize.width, height: cellSize.height)
  }
  private var interpretingEvent: NSEvent?
  private var interpretedKey = false
  var activeKey = 0
  var activeModifiers = 0
  var pressed: [UInt16: (Int, String, Int)] = [:]
  let inputQueue = DispatchQueue(label: "jam.input")
  // Only the input queue reads and writes this. Suppress the matching key-up
  // only when the agent actually consumed the shortcut.
  private var imageShortcutKey: Int?
  init(pane: String) {
    self.pane = pane
    super.init(frame: .zero)
    wantsLayer = true
    layer?.backgroundColor = theme.terminalBackground.cgColor
    setAccessibilityElement(true)
    setAccessibilityRole(.textArea)
    setAccessibilityLabel("Terminal")
    setAccessibilityIdentifier("terminal.\(pane)")
    composition.font = .monospacedSystemFont(ofSize: 14, weight: .regular)
    composition.textColor = .labelColor
    composition.backgroundColor = .textBackgroundColor
    composition.drawsBackground = true
    composition.isHidden = true
  }
  required init?(coder: NSCoder) { fatalError("unsupported") }
  override var acceptsFirstResponder: Bool { true }
  override func isAccessibilityEnabled() -> Bool { !TerminalInputGate.blocked }
  override func isAccessibilityFocused() -> Bool { window?.firstResponder === self }
  override func becomeFirstResponder() -> Bool {
    let accepted = super.becomeFirstResponder()
    if accepted {
      // AppKit can hand off focus from a SwiftUI view update. Notify after
      // that update, and only if this pane still owns keyboard focus.
      DispatchQueue.main.async { [weak self] in
        guard let self, self.window?.firstResponder === self else { return }
        self.acknowledgeFocus()
      }
    }
    return accepted
  }
  func acknowledgeFocus() {
    guard window?.isKeyWindow == true, !isHiddenOrHasHiddenAncestor,
      !TerminalInputGate.blocked
    else { return }
    onFocus?()
  }
  private func focusFromInteraction() {
    guard !TerminalInputGate.blocked, let window else { return }
    InteractionTiming.event("Pane mouse down")
    if window.firstResponder === self || window.makeFirstResponder(self) {
      acknowledgeFocus()
      InteractionTiming.event("Pane responder set")
    }
  }
  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    hover.leave()
    for observer in geometryObservers { NotificationCenter.default.removeObserver(observer) }
    geometryObservers.removeAll()
    displayClock?.invalidate()
    displayClock = nil
    displayTarget = nil
    if let occlusionObserver { NotificationCenter.default.removeObserver(occlusionObserver) }
    occlusionObserver = nil
    ownsGeometry = false
    guard let window, !retired else {
      updateDisplayVisibility()
      return
    }
    let reclaim: (Notification) -> Void = { [weak self] _ in
      self?.ownsGeometry = false
      DispatchQueue.main.async { [weak self] in self?.render() }
    }
    let relinquish: (Notification) -> Void = { [weak self] _ in self?.ownsGeometry = false }
    geometryObservers = [
      NotificationCenter.default.addObserver(
        forName: NSWindow.didResignKeyNotification, object: window, queue: .main, using: relinquish),
      NotificationCenter.default.addObserver(
        forName: NSApplication.didResignActiveNotification, object: NSApplication.shared,
        queue: .main, using: relinquish),
      NotificationCenter.default.addObserver(
        forName: NSWindow.didBecomeKeyNotification, object: window, queue: .main, using: reclaim),
      NotificationCenter.default.addObserver(
        forName: NSApplication.didBecomeActiveNotification, object: NSApplication.shared,
        queue: .main, using: reclaim),
    ]
    invalidateFrame()
    prepareForDisplay()
    if focused {
      DispatchQueue.main.async { [weak self] in
        if let self, self.isCurrentFocus?() ?? self.focused, !TerminalInputGate.blocked {
          self.window?.makeFirstResponder(self)
        }
      }
    }
    let target = DisplayTarget()
    target.owner = self
    displayTarget = target
    let clock = displayLink(target: target, selector: #selector(DisplayTarget.tick))
    clock.add(to: .main, forMode: .common)
    displayClock = clock
    occlusionObserver = NotificationCenter.default.addObserver(
      forName: NSWindow.didChangeOcclusionStateNotification, object: window, queue: .main
    ) { [weak self] _ in self?.updateDisplayVisibility() }
    updateDisplayVisibility()
  }
  private func updateDisplayVisibility() {
    let visible =
      window.map {
        !retired && !isHiddenOrHasHiddenAncestor && !$0.isMiniaturized
          && (CommandLine.arguments.contains("--preview") || $0.occlusionState.contains(.visible))
      } ?? false
    if let handle { jam_view_set_visible(handle, visible) }
    if let clock = displayClock, clock.isPaused == visible {
      invalidateFrame()
      clock.isPaused = !visible
    }
  }
  override func viewDidHide() {
    super.viewDidHide()
    updateDisplayVisibility()
  }
  override func viewDidUnhide() {
    super.viewDidUnhide()
    updateDisplayVisibility()
  }
  func invalidateFrame() {
    if let handle { jam_view_invalidate(handle) }
  }
  private func claimGeometry() {
    guard focused, !geometryClaimPending, let onGeometryFocus else { return }
    geometryClaimPending = true
    logGeometry("requesting focus ownership")
    // The daemon rejects resizes from a previous client until FocusPane is
    // acknowledged. Use the store's existing endpoint queue to preserve focus
    // ordering and reassert only the selected pane, without changing selection.
    onGeometryFocus { [weak self] in
      DispatchQueue.main.async {
        guard let self else { return }
        self.geometryClaimPending = false
        guard self.focused, NSApplication.shared.isActive,
          self.window?.isKeyWindow == true, !self.isHiddenOrHasHiddenAncestor
        else { return }
        self.ownsGeometry = true
        _ = self.action("reclaim_size")
        self.render()
        self.logGeometry("focus request completed")
      }
    }
  }
  private func logGeometry(_ event: String) {
    let state =
      "\(event) pane=\(pane) window=\(window?.windowNumber ?? 0) "
      + "active=\(NSApplication.shared.isActive) key=\(window?.isKeyWindow ?? false) "
      + "visible=\(!isHiddenOrHasHiddenAncestor) owns=\(ownsGeometry) pending=\(geometryClaimPending) "
      + "bounds=\(bounds.size) "
      + "handle=\(handle != nil) frame=\(meta["cols"] as? Int ?? 0)x\(meta["rows"] as? Int ?? 0)"
    JamLog.info("Terminal geometry: \(state)")
  }
  func prepareForDisplay() {
    guard !retired, let window, bounds.width > 0, bounds.height > 0 else { return }
    if handle == nil {
      let scale = window.backingScaleFactor
      handle = jam_view_new(
        Unmanaged.passUnretained(self).toOpaque(), pane,
        UInt32(bounds.width * scale), UInt32(bounds.height * scale))
      if handle == nil {
        onError?("The terminal GPU renderer could not start. Check the app's stderr for details.")
        return
      }
      updateDisplayVisibility()
      updateTerminalAppearance()
      addSubview(composition)
    }
    // The display link submits frames outside the AppKit layout pass.
  }
  func retire() {
    // Departing AppKit/SwiftUI hosts can outlive cache eviction. Release the
    // native attachment now, before another host opens the same PTY.
    retired = true
    layoutHost = nil
    removeFromSuperview()
    if let handle {
      self.handle = nil
      jam_view_drop(handle)
    }
  }
  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    updateTerminalAppearance()
  }
  private func updateTerminalAppearance() {
    effectiveAppearance.performAsCurrentDrawingAppearance {
      guard let background = theme.terminalBackground.usingColorSpace(.sRGB),
        let foreground = theme.foreground.usingColorSpace(.sRGB)
      else { return }
      composition.textColor = theme.foreground
      layer?.backgroundColor = background.cgColor
      func rgb(_ color: NSColor) -> UInt32 {
        let r = UInt32((color.redComponent * 255).rounded())
        let g = UInt32((color.greenComponent * 255).rounded())
        let b = UInt32((color.blueComponent * 255).rounded())
        return (r << 16) | (g << 8) | b
      }
      if let handle { jam_view_set_colors(handle, rgb(foreground), rgb(background)) }
    }
  }
  func action(_ a: String, _ x: Int32 = 0, _ y: Int32 = 0) -> String {
    guard let handle else { return "{}" }
    return nativeString(jam_view_action(handle, a, x, y))
  }
  @objc func displayTick() { render() }
  func render() {
    guard let handle, let window, !isHiddenOrHasHiddenAncestor, bounds.width > 0, bounds.height > 0,
      !window.isMiniaturized,
      CommandLine.arguments.contains("--preview") || window.occlusionState.contains(.visible)
    else { return }
    // Activation notifications can arrive before AppKit finishes updating its
    // active/key-window flags. Recheck ownership on the display clock as well,
    // so an unchanged view can reclaim its PTY after another client resized it.
    let owns = NSApplication.shared.isActive && window.isKeyWindow
    if owns && !ownsGeometry {
      _ = action("reclaim_size")
      claimGeometry()
    }
    ownsGeometry = owns
    let s = window.backingScaleFactor
    let target = desiredSize ?? bounds.size
    let result = InteractionTiming.measure("Terminal display update") {
      nativeString(
        jam_view_draw(
          handle, UInt32(bounds.width * s), UInt32(bounds.height * s),
          UInt32(target.width * s), UInt32(target.height * s), Float(s * fontScale),
          owns && !geometryClaimPending))
    }
    if let values = try? JSONSerialization.jsonObject(with: Data(result.utf8)) as? [String: Any] {
      guard values["unchanged"] as? Bool != true else { return }
      if let text = values["text"] as? String { screenText = text }
      meta = values
      hover.refresh()
      if let text = values["clipboard_text"] as? String, copyOnSelect, window.isKeyWindow,
        window.firstResponder === self, !TerminalInputGate.blocked
      {
        copyText(text, automatically: true)
      }
      if values["ready"] as? Bool == true, let notify = onReady {
        onReady = nil
        DispatchQueue.main.async(execute: notify)
      }
      let error = values["error"] as? String
      if error != nil || values["ready"] as? Bool == true {
        if !receivedErrorState || lastError != error {
          receivedErrorState = true
          lastError = error
          onError?(error)
        }
      }
      if let text = values["text"] as? String, accessibilityValue() as? String != text {
        setAccessibilityValue(text)
        NSAccessibility.post(element: self, notification: .valueChanged)
      }
      if hasMarkedText() { updateComposition() }
    }
  }
  deinit {
    for observer in geometryObservers { NotificationCenter.default.removeObserver(observer) }
    displayClock?.invalidate()
    if let occlusionObserver { NotificationCenter.default.removeObserver(occlusionObserver) }
    if let handle { jam_view_drop(handle) }
  }
  func modifiers(_ event: NSEvent) -> Int {
    (event.modifierFlags.contains(.shift) ? Int(JAM_MOD_SHIFT) : 0)
      | (event.modifierFlags.contains(.control) ? Int(JAM_MOD_CONTROL) : 0)
      | (event.modifierFlags.contains(.option) ? Int(JAM_MOD_ALT) : 0)
      | (event.modifierFlags.contains(.command) ? Int(JAM_MOD_SUPER) : 0)
  }
  func mouse(_ event: NSEvent, _ action: Int, _ button: Int) {
    if applicationDrag && selecting && button == 0 && copyOnSelect {
      _ = self.action("clipboard_gesture", 1)
    }
    let p = convert(event.locationInWindow, from: nil)
    let s = window?.backingScaleFactor ?? 1
    let value: [String: Any] = [
      "Mouse": [
        "pane": pane, "action": action, "button": button, "x": max(0, p.x * s),
        "y": max(0, (bounds.height - p.y) * s), "cell_width": Int((8.4 * s * fontScale).rounded()),
        "cell_height": Int((19 * s * fontScale).rounded()), "mods": modifiers(event),
      ]
    ]
    inputQueue.async { _ = rpc(value) }
  }
  private func selectionAction(_ name: String, at event: NSEvent) {
    let point = convert(event.locationInWindow, from: nil)
    _ = action(
      name, Int32(floor(point.x / cellSize.width)),
      Int32(floor((bounds.height - point.y) / cellSize.height)))
  }
  private func openLink(at event: NSEvent) -> Bool {
    clickSequence &+= 1
    guard event.modifierFlags.contains(.control) else { return false }
    let point = convert(event.locationInWindow, from: nil)
    guard bounds.contains(point) else { return false }
    guard let target = hover.hit(point) else { return false }
    switch target.destination {
    case .web(let url): _ = openWebURL(url)
    case .file(let location):
      guard let previewLocation else { return false }
      let confirmed = hover.confirmed(location.path)
      if confirmed == true || (location.explicit && target.fallbackURL == nil) {
        previewLocation(location)
      } else if confirmed == false || hover.supported == false {
        if let url = target.fallbackURL { _ = openWebURL(url) } else { return false }
      } else {
        // A fast click may precede the hover probe. Resolve an ambiguous filename on its owner.
        let reader = PreviewReader(pane: pane)
        let sequence = clickSequence
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
          let exists = (try? reader.inspect(location.path)) != nil
          DispatchQueue.main.async { [weak self] in
            guard let self, self.clickSequence == sequence, self.window?.isKeyWindow == true,
              self.isCurrentFocus?() != false
            else { return }
            if exists {
              previewLocation(location)
            } else if let url = target.fallbackURL {
              _ = self.openWebURL(url)
            }
          }
        }
      }
    }
    return true
  }

  override func mouseDown(with event: NSEvent) {
    focusFromInteraction()
    linkClick = openLink(at: event)
    guard !linkClick else { return }
    selectionCopyReported = false
    applicationDrag = meta["mouse"] as? Bool == true && !event.modifierFlags.contains(.shift)
    selectionOrigin = event
    selectedWord = event.clickCount == 2
    selecting = selectedWord
    selectionAction(selectedWord ? "selection_word" : "selection_press", at: event)
    if applicationDrag { mouse(event, 0, 0) }
  }
  override func mouseDragged(with event: NSEvent) {
    guard !linkClick else { return }
    extendSelection(to: event)
    if applicationDrag { mouse(event, 2, 0) }
  }
  private func extendSelection(to event: NSEvent) {
    guard let origin = selectionOrigin, !applicationDrag || copyOnSelect || selectedWord else {
      return
    }
    let distance = hypot(
      event.locationInWindow.x - origin.locationInWindow.x,
      event.locationInWindow.y - origin.locationInWindow.y)
    if distance >= 3 || (selecting && !selectedWord) {
      selecting = true
      selectionAction(applicationDrag ? "selection_app_drag" : "selection_drag", at: event)
    }
  }
  override func mouseUp(with event: NSEvent) {
    if linkClick {
      linkClick = false
      return
    }
    extendSelection(to: event)
    _ = action("selection_release")
    if selecting && copyOnSelect { copyText(selectedText(), automatically: true) }
    if applicationDrag {
      mouse(event, 1, 0)
      if !selectedWord { _ = action("clear_selection") }
    }
    selectionOrigin = nil
    selecting = false
    applicationDrag = false
  }
  override func updateTrackingAreas() {
    super.updateTrackingAreas()
    if let tracking { removeTrackingArea(tracking) }
    let area = NSTrackingArea(
      rect: bounds,
      options: [
        .mouseEnteredAndExited, .mouseMoved, .activeInKeyWindow, .inVisibleRect,
        .enabledDuringMouseDrag,
      ],
      owner: self, userInfo: nil)
    addTrackingArea(area)
    tracking = area
  }
  override func mouseEntered(with event: NSEvent) { hover.track(event) }
  override func mouseExited(with event: NSEvent) { hover.leave() }
  override func mouseMoved(with event: NSEvent) {
    hover.track(event)
    if meta["mouse"] as? Bool == true { mouse(event, 2, 255) }
  }
  override func rightMouseDragged(with event: NSEvent) {
    guard !linkClick else { return }
    if meta["mouse"] as? Bool == true { mouse(event, 2, 1) }
  }
  override func rightMouseDown(with event: NSEvent) {
    linkClick = openLink(at: event)
    guard !linkClick else { return }
    if meta["mouse"] as? Bool == true && !event.modifierFlags.contains(.shift) {
      mouse(event, 0, 1)
    } else {
      focusFromInteraction()
      let menu = NSMenu()
      menu.allowsContextMenuPlugIns = false
      let item = menu.addItem(withTitle: "Copy", action: #selector(copy(_:)), keyEquivalent: "")
      item.target = self
      let pasteItem = menu.addItem(
        withTitle: "Paste", action: #selector(paste(_:)), keyEquivalent: "")
      pasteItem.target = self
      JamContextMenu.show(menu, event: event, view: self, theme: theme)
    }
  }
  override func rightMouseUp(with event: NSEvent) {
    if linkClick {
      linkClick = false
      return
    }
    if meta["mouse"] as? Bool == true && !event.modifierFlags.contains(.shift) {
      mouse(event, 1, 1)
    }
  }
  override func scrollWheel(with event: NSEvent) {
    scrollRemainder += event.scrollingDeltaY / (event.hasPreciseScrollingDeltas ? 8 : 1)
    let steps = Int(scrollRemainder)
    scrollRemainder -= Double(steps)
    guard steps != 0 else { return }
    if selectionOrigin != nil && !applicationDrag {
      selecting = true
      _ = action("scroll", 0, Int32(-steps))
    } else if applicationDrag
      || (meta["mouse"] as? Bool == true && !event.modifierFlags.contains(.shift))
    {
      for _ in 0..<min(20, abs(steps)) { mouse(event, 0, steps > 0 ? 3 : 4) }
    } else if meta["alternate"] as? Bool == true {
      for _ in 0..<min(20, abs(steps)) { key(steps > 0 ? 78 : 75) }
    } else {
      _ = action("scroll", 0, Int32(-steps))
    }
  }
  func validateMenuItem(_ menuItem: NSMenuItem) -> Bool {
    if menuItem.action == #selector(copy(_:)) { return !selectedText().isEmpty }
    if menuItem.action == #selector(paste(_:)) {
      return TerminalClipboard.hasImage(.general)
        || NSPasteboard.general.string(forType: .string) != nil
    }
    return true
  }
  func selectedText() -> String {
    let raw = action("copy")
    return ((try? JSONSerialization.jsonObject(with: Data(raw.utf8))) as? [String: Any])?["text"]
      as? String ?? ""
  }
  @objc func copy(_ sender: Any?) {
    copyText(selectedText())
  }
  private func copyText(_ text: String, automatically: Bool = false) {
    guard !text.isEmpty else { return }
    copyPasteboard.clearContents()
    if copyPasteboard.setString(text, forType: .string), automatically, !selectionCopyReported {
      selectionCopyReported = true
      onSelectionCopy?()
    }
  }
  override func resignFirstResponder() -> Bool {
    let resigned = super.resignFirstResponder()
    if resigned {
      selectionOrigin = nil
      selecting = false
      selectedWord = false
      applicationDrag = false
      _ = action("selection_release")
      _ = action("clipboard_gesture", 0)
    }
    return resigned
  }

  func send(_ text: String) {
    let data = Array(text.utf8)
    inputQueue.async { _ = rpc(["Send": ["pane": self.pane, "data": data]]) }
  }
  func key(
    _ code: Int, _ text: String = "", _ mods: Int = 0, release: Bool = false,
    imageChangeCount: Int? = nil
  ) {
    if !release { _ = action("bottom") }
    inputQueue.async {
      if self.imageShortcutKey == code {
        self.imageShortcutKey = nil
        if release { return }
      }
      if let imageChangeCount, self.handleImageShortcut(changeCount: imageChangeCount) {
        self.imageShortcutKey = code
        return
      }
      _ = rpc([
        "Key": ["pane": self.pane, "key": code, "text": text, "mods": mods, "release": release]
      ])
    }
  }
  override func keyDown(with event: NSEvent) {
    guard !TerminalInputGate.blocked else { return }
    if event.keyCode == 53 && hasMarkedText() {
      // AppKit otherwise commits a pending dead key before sending Escape.
      // Cancel the conversion session before either can reach the PTY.
      inputContext?.discardMarkedText()
      unmarkText()
      return
    }
    // AppKit hardware key codes -> libghostty-vt's pinned public Key enum.
    let special: [UInt16: Int] = [
      36: 58, 76: 58, 48: 64, 51: 53, 53: 120, 115: 71, 119: 69, 114: 72, 117: 68, 116: 74, 121: 73,
      123: 76, 124: 77, 125: 75, 126: 78, 122: 121, 120: 122, 99: 123, 118: 124, 96: 125, 97: 126,
      98: 127, 100: 128, 101: 129, 109: 130, 103: 131, 111: 132,
    ]
    activeModifiers = modifiers(event)
    let scalar = event.charactersIgnoringModifiers?.lowercased().unicodeScalars.first?.value ?? 0
    activeKey = special[event.keyCode] ?? ((97...122).contains(scalar) ? 20 + Int(scalar - 97) : 0)
    if !hasMarkedText(), activeKey != 0 {
      pressed[event.keyCode] = (activeKey, event.charactersIgnoringModifiers ?? "", activeModifiers)
    }
    defer {
      activeKey = 0
      activeModifiers = 0
    }
    if !hasMarkedText(), let code = special[event.keyCode] {
      key(code, "", modifiers(event))
      return
    }
    if !hasMarkedText(), event.modifierFlags.contains(.control),
      let text = event.charactersIgnoringModifiers, let c = text.lowercased().unicodeScalars.first,
      c.value >= 97 && c.value <= 122
    {
      let imageShortcut =
        event.modifierFlags.intersection([.control, .command, .option, .shift]) == .control
        && text.lowercased() == "v" && TerminalClipboard.hasImage(.general)
      key(
        activeKey, text, modifiers(event),
        imageChangeCount: imageShortcut ? NSPasteboard.general.changeCount : nil)
      return
    }
    let composing = hasMarkedText()
    interpretingEvent = event
    interpretedKey = false
    interpretKeyEvents([event])
    // Some AppKit bindings consume a layout-producing keystroke without an
    // insertText callback. Dead keys and IME preedit still belong to AppKit.
    if !interpretedKey && !composing && !hasMarkedText(), let text = event.characters,
      optionProduces(text, event: event)
    {
      insertText(text, replacementRange: NSRange(location: NSNotFound, length: 0))
    }
    interpretingEvent = nil
  }

  private func optionProduces(_ text: String, event: NSEvent) -> Bool {
    event.modifierFlags.contains(.option)
      && event.modifierFlags.intersection([.command, .control]).isEmpty
      && !text.isEmpty && text != event.charactersIgnoringModifiers
      && text.rangeOfCharacter(from: .controlCharacters) == nil
  }

  override func keyUp(with event: NSEvent) {
    if let (code, text, mods) = pressed.removeValue(forKey: event.keyCode) {
      key(code, text, mods, release: true)
    }
  }
  func insertText(_ string: Any, replacementRange: NSRange) {
    guard !TerminalInputGate.blocked else { return }
    let s = (string as? NSAttributedString)?.string ?? string as? String ?? ""
    marked = NSAttributedString(string: "")
    updateComposition()
    interpretedKey = true
    if let event = interpretingEvent, optionProduces(s, event: event) {
      // The Mac layout consumed Option (and possibly Shift) to create this
      // character. Forward the same text event to local and remote terminals.
      key(0, s)
      pressed[event.keyCode] = (0, s, 0)
    } else {
      key(activeKey, s, activeModifiers)
    }
  }
  override func doCommand(by selector: Selector) {
    let map: [String: Int] = [
      "insertNewline:": 58, "deleteBackward:": 53, "insertTab:": 64, "cancelOperation:": 120,
      "moveUp:": 78, "moveDown:": 75, "moveRight:": 77, "moveLeft:": 76,
      "moveToBeginningOfLine:": 71, "moveToEndOfLine:": 69, "pageUp:": 74, "pageDown:": 73,
    ]
    if let code = map[NSStringFromSelector(selector)] {
      interpretedKey = true
      key(code)
    }
  }
  @objc func paste(_ sender: Any?) {
    guard !TerminalInputGate.blocked else { return }
    do {
      if let png = try TerminalClipboard.image(.general) {
        inputQueue.async { self.sendImage(png) }
        return
      }
    } catch {
      onError?(error.localizedDescription)
      return
    }
    if let text = NSPasteboard.general.string(forType: .string) {
      inputQueue.async { _ = rpc(["Paste": ["pane": self.pane, "text": text]]) }
    }
  }
  func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
    interpretedKey = true
    marked = (string as? NSAttributedString) ?? NSAttributedString(string: string as? String ?? "")
    updateComposition()
  }
  func updateComposition() {
    composition.font = .monospacedSystemFont(ofSize: 14 * fontScale, weight: .regular)
    composition.stringValue = marked.string
    composition.isHidden = marked.length == 0
    if marked.length > 0 {
      composition.sizeToFit()
      composition.frame.origin = cursorRect.origin
    }
  }
  func unmarkText() {
    marked = NSAttributedString(string: "")
    updateComposition()
  }
  func selectedRange() -> NSRange { NSRange(location: 0, length: 0) }
  func markedRange() -> NSRange {
    NSRange(location: marked.length > 0 ? 0 : NSNotFound, length: marked.length)
  }
  func hasMarkedText() -> Bool { marked.length > 0 }
  func attributedSubstring(forProposedRange: NSRange, actualRange: NSRangePointer?)
    -> NSAttributedString?
  { nil }
  func validAttributesForMarkedText() -> [NSAttributedString.Key] { [] }
  func firstRect(forCharacterRange: NSRange, actualRange: NSRangePointer?) -> NSRect {
    window?.convertToScreen(convert(cursorRect, to: nil)) ?? .zero
  }
  func characterIndex(for: NSPoint) -> Int { 0 }
}
