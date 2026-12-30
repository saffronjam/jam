import SwiftUI

/// The preview has no transport. These actions only change its in-memory model.
final class UIDebugControls: ObservableObject {
  @Published var upgradeNotice: String?
  @Published var dialog: UIDebugDialog?
  @Published var options = UIDebugOptions()
  var settingsPage = "General"
  var usageProvider = "Claude"
  var localServer = false

  func toggle(_ item: UIDebugDialog) {
    dialog = dialog == item ? nil : item
  }
  var targetWorkspace: Workspace?
  func present(_ item: UIDebugDialog, workspace: Workspace? = nil) {
    targetWorkspace = workspace
    localServer = item == .local
    if item == .progress {
      if !options.running { options.status = "Working" }
      if options.progress == "Hidden" { options.progress = "Steps" }
    }
    if item == .machine && options.remote == "Hidden" { options.remote = "Connected" }
    if item.isUsage {
      if options.usage == "Hidden" || item != .usage { options.usage = "Meters" }
      if item == .keychain { options.usage = "Keychain access" }
    }
    dialog = item
  }

  static let stages = [
    "Idle", "Checking", "Up to date", "Available", "Required", "Staging", "Downloading",
    "Verifying", "Ready",
    "Applying", "Complete", "Error", "Interrupted", "Recovery",
    "Recovering",
    "Recovered",
  ]

  @MainActor func select(_ item: WorkspaceSidebar.Item) {
    if let id = item.workspace?.id, id != "sample-build|build" || options.connected {
      options.select(
        item.isCoordinator ? "Coordinator" : id == "sample-build|build" ? "release" : id)
    }
  }

  func settings(_ state: String) {
    options.settingsState = state
    switch state {
    case "Models loading", "Models failed": settingsPage = "Coordination"
    case "No agents": settingsPage = "Agents"
    default: settingsPage = "General"
    }
    dialog = .settings
  }

  func upgrade(_ stage: String) {
    upgradeNotice = nil
    options.stage = stage
    switch stage {
    case "Idle", "Available": dialog = nil
    case "Complete", "Recovered":
      dialog = nil
      upgradeNotice =
        stage == "Complete"
        ? UpgradeNoticeToast.completed("9.0.0") : "The interrupted upgrade was recovered."
    case "Checking", "Up to date":
      settingsPage = "General"
      dialog = .settings
    default: dialog = .upgrade
    }
  }

}

enum UIDebugDialog: String {
  case settings = "Settings"
  case upgrade = "Upgrade Jam"
  case usage = "Usage details"
  case keychain = "Keychain access"
  case reset = "Confirm reset"
  case resetting = "Reset in progress"
  case resetDone = "Reset complete"
  case resetUsed = "Reset already used"
  case resetError = "Reset failed"
  case local = "Local menu"
  case machine = "Build server menu"
  case addMachine = "Add Machine"
  case editMachine = "Edit Machine"
  case inspect = "SSH inspection"
  case trust = "Trust SSH host key?"
  case password = "SSH password"
  case persistence = "Session persistence"
  case restart = "Restart server?"
  case serverUpdate = "Update server?"
  case takeover = "Take over server?"
  case removeMachine = "Remove machine?"
  case integrations = "Agent Integrations"
  case recovery = "Coordinator recovery"
  case closeCoordinator = "Close coordinator?"
  case workspace = "New Workspace"
  case folder = "Open Workspace"
  case worktree = "New Worktree"
  case openTree = "Open Worktree"
  case move = "Move Worktree"
  case creationError = "Could not create workspace"
  case tint = "Workspace tint"
  case closeWorkspace = "Close workspace?"
  case closeGroup = "Close project and its open worktrees?"
  case delete = "Delete checkout?"
  case force = "Force delete checkout?"
  case palette = "Command Palette"
  case find = "Find in Pane History"
  case progress = "Task progress"
  case links = "Preview links"
  case renameLink = "Rename link"
  case file = "File preview"

  var isUsage: Bool {
    [UIDebugDialog.usage, .reset, .resetting, .resetDone, .resetUsed, .resetError, .keychain]
      .contains(self)
  }
  var isPopover: Bool { isUsage || self == .progress || self == .machine || self == .local }

  struct Group {
    let title: String
    let items: [UIDebugDialog]
    init(_ title: String, _ items: [UIDebugDialog]) {
      self.title = title
      self.items = items
    }
  }
  static let groups: [Group] = [
    Group("Usage", [.usage, .keychain, .reset, .resetting, .resetError, .resetDone, .resetUsed]),
    Group(
      "Machines",
      [
        .local, .machine, .addMachine, .editMachine, .inspect, .trust, .password, .persistence,
        .serverUpdate, .restart, .takeover, .removeMachine,
      ]),
    Group("Agents", [.integrations, .recovery, .closeCoordinator]),
    Group(
      "Workspaces",
      [
        .workspace, .folder, .worktree, .openTree, .move, .creationError,
        .tint, .closeWorkspace, .closeGroup, .delete, .force,
      ]),
    Group("Tools", [.palette, .find, .progress, .links, .renameLink, .file]),
  ]
}

struct UIDebugSheet: View {
  let dialog: UIDebugDialog
  @ObservedObject var debug: UIDebugControls
  @ObservedObject var sample: Store
  private var options: UIDebugOptions { debug.options }
  @State private var input = ""
  @State private var destination = "demo@build.example.invalid"
  @State private var checked = false
  @State private var tint = "Default"
  @State private var password = ""

  private var target: Workspace? {
    if let selected = debug.targetWorkspace { return selected }
    if dialog == .closeGroup || dialog == .closeCoordinator {
      return sample.workspaces.first { $0.id == "jam" }
    }
    return sample.workspaces.first { $0.id == options.selected && $0.linkedCheckout }
      ?? sample.workspaces.first { $0.linkedCheckout }
  }
  private var removal: WorkspaceRemovalConfirmation? {
    guard let target else { return nil }
    let action: WorkspaceRemovalConfirmation.Target
    switch dialog {
    case .closeCoordinator:
      action = .coordinator(pane: target.coordinator?.pane ?? "preview-coordinator")
    case .closeGroup, .closeWorkspace: action = .workspace(.close(group: dialog == .closeGroup))
    case .delete, .force: action = .workspace(.delete(force: dialog == .force))
    default: return nil
    }
    return WorkspaceRemovalConfirmation(workspace: target, target: action)
  }

  var body: some View {
    Group {
      if dialog == .settings {
        AnyView(
          AppSettingsView(store: sample, initialSection: debug.settingsPage) { debug.dialog = nil }
        )
        .id(options.settingsState + options.stage)
        .frame(maxWidth: 860, maxHeight: 820)
      } else if dialog == .upgrade,
        ["Staging", "Downloading", "Verifying", "Ready", "Applying", "Error"].contains(
          options.stage)
      {
        UpgradeSheetContent(
          applying: options.stage == "Applying",
          canLaunch: options.stage == "Ready" || options.stage == "Error",
          retry: options.stage == "Error",
          cancel: { debug.upgrade("Idle") },
          launch: { debug.upgrade(options.stage == "Error" ? "Downloading" : "Applying") }
        ) {
          upgrade
        }
      } else if let removal {
        WorkspaceRemovalSheet(store: sample, request: removal) { confirmed in
          if confirmed && dialog == .closeCoordinator {
            if debug.options.tree == "Coordinator" { debug.options.select("jam") }
            debug.options.coordinator = false
          }
          debug.dialog = nil
        }
      } else if dialog == .move, let target {
        WorktreeDestinationPicker(
          move: WorktreeMove(target, workspaces: sample.workspaces), store: sample)
      } else {
        VStack(alignment: .leading, spacing: 14) {
          Text(dialog.rawValue).font(.title3.weight(.semibold))
          content
          Divider()
          HStack {
            Spacer()
            Button("Done") { debug.dialog = nil }.keyboardShortcut(.cancelAction)
          }
        }.padding(20).frame(width: 404)
      }
    }
    .background(Color(nsColor: sample.theme.background), in: RoundedRectangle(cornerRadius: 16))
    .overlay(
      RoundedRectangle(cornerRadius: 16).strokeBorder(.primary.opacity(0.16)).allowsHitTesting(
        false)
    )
    .shadow(color: .black.opacity(0.28), radius: 14, y: 6)
  }

  private func open(_ item: UIDebugDialog) -> some View {
    Button(item.rawValue) { debug.dialog = item }
  }

  @ViewBuilder private var content: some View {
    switch dialog {
    case .settings: EmptyView()
    case .upgrade: upgrade
    case .usage, .reset, .resetting, .resetDone, .resetUsed, .resetError, .keychain, .progress,
      .machine,
      .local:
      EmptyView()
    case .addMachine, .editMachine, .inspect, .trust, .password, .persistence,
      .restart, .serverUpdate, .takeover, .removeMachine:
      machine
    case .integrations:
      Toggle("Claude · Skill installed · Hooks enabled", isOn: $checked)
      Text("Codex · Skill missing · Hooks disabled")
    case .recovery:
      Text("Jam could not resume the saved coordinator conversation.")
      Button("Resume") {
        debug.options.status = "Working"
        debug.dialog = nil
      }
    case .closeCoordinator: EmptyView()
    case .palette:
      TextField("Search commands", text: $input)
      ForEach(
        [UIDebugDialog.workspace, .openTree, .addMachine, .settings].filter {
          input.isEmpty || $0.rawValue.localizedCaseInsensitiveContains(input)
        }, id: \.self
      ) { item in open(item) }
    case .find:
      TextField("Find in Pane History", text: $input)
      Text(
        input.isEmpty
          ? "Enter a search term" : "cargo".contains(input) ? "1 of 2 matches" : "No results")
      Text("❯ cargo build\n❯ cargo test").font(.body.monospaced())
    case .file:
      Text("README.md  ·  ~/Projects/jam").foregroundStyle(.secondary)
      Divider()
      Text("Jam").font(.title)
      Text("Build the desktop with cargo build.\nRun the test suite with cargo test.")
    default: workspaces
    }
  }

  @ViewBuilder private var machine: some View {
    switch dialog {
    case .addMachine, .editMachine:
      TextField("Name", text: $input)
      if dialog == .editMachine {
        Text("SSH destination").font(.caption).foregroundStyle(.secondary)
        Text(destination).monospaced().textSelection(.enabled)
      } else {
        TextField("SSH destination", text: $destination)
      }
      Button("Continue") { debug.dialog = .inspect }
    case .inspect:
      Text(destination)
      LabeledContent("System", value: "Ubuntu 24.04 (x86_64)")
      LabeledContent("Status", value: "Jam server running")
      LabeledContent("Running terminals", value: "2")
      open(.trust)
      open(.password)
    case .trust:
      Text("The authenticity of build.example.invalid cannot be established.")
      Text("ED25519 key fingerprint\nSHA256:sample-host-key-for-preview-only").font(
        .body.monospaced())
      Button("Trust") { debug.dialog = .password }
    case .password:
      Text(destination)
      SecureField("Sample password", text: $password)
      Button("Continue") { debug.dialog = .inspect }
    case .persistence: Text("Sessions may stop when the last connection to Build server closes.")
    case .removeMachine:
      Text(
        "Disconnect Build server and remove it from Machines. Files on the server will be preserved."
      )
      Button("Remove", role: .destructive) { debug.dialog = nil }.buttonStyle(JamActionStyle())
    default:
      Text(debug.localServer ? "Local" : "Build server").fontWeight(.medium)
      LabeledContent("Running terminals", value: debug.localServer ? "1" : "2")
      Text(
        "Running shell jobs may stop. Saved workspaces and agent conversations will be preserved.")
      if dialog == .serverUpdate { Toggle("Wait until all sessions end", isOn: $checked) }
      Button("Continue") {
        if debug.localServer {
          debug.dialog = nil
          return
        }
        debug.options.remote =
          dialog == .restart ? "Restarting…" : dialog == .serverUpdate ? "Updating…" : "Connecting…"
        debug.dialog = nil
      }
    }
  }

  @ViewBuilder private var workspaces: some View {
    switch dialog {
    case .workspace, .folder, .worktree:
      TextField("Name", text: $input)
      TextField("~/Projects/jam", text: $destination).onAppear { destination = "~/Projects/jam" }
      if dialog == .workspace {
        open(.folder)
        open(.worktree)
      }
      if dialog == .worktree { Text("Base branch · main") }
      Button(dialog == .folder ? "Open" : "Create") { debug.dialog = nil }
    case .openTree:
      ForEach(UIDebugOptions.trees, id: \.self) { tree in
        Button(tree) {
          debug.options.select(tree)
          debug.dialog = nil
        }
      }
    case .creationError:
      Text("The destination already exists. Choose another directory.")
      Button("Try again") { debug.dialog = .workspace }
    case .links:
      ForEach(UIDebugOptions.links, id: \.self) { name in
        Label(name, systemImage: "link").frame(maxWidth: .infinity, alignment: .leading)
      }
      Button("Show all in pane") {
        debug.options.links = UIDebugOptions.links.count
        debug.dialog = nil
      }
    case .renameLink:
      TextField("Name", text: $input).onAppear {
        input =
          "Preview"
      }
      Button("Rename") { debug.dialog = nil }
    case .tint:
      Picker("Tint", selection: $tint) {
        ForEach(["Default", "Blue", "Orange", "Purple", "Green"], id: \.self) { Text($0) }
      }
    default: EmptyView()
    }
  }

  private var targets: [UpgradeConsent.Target] {
    var items = [UpgradeConsent.Target(id: "", name: "Local", count: 1)]
    if options.connected { items.append(.init(id: "sample-build", name: "Build server", count: 2)) }
    return items
  }

  @ViewBuilder private var upgrade: some View {
    switch options.stage {
    case "Required":
      Text("Build server requires a newer Jam client. Upgrade to reconnect.")
      Button("Upgrade…") { debug.upgrade("Downloading") }
    case "Downloading", "Staging": UpgradeDownloadBar(percent: options.download)
    case "Verifying": UpgradeProgress(message: "Verifying the update…")
    case "Ready":
      UpgradeConsent(
        targets: targets,
        offline: !options.connected && options.remote != "Hidden" ? ["Build server"] : [])
    case "Applying": UpgradeProgress(message: "Installing the update and restarting Jam…")
    case "Error":
      UpgradeFailure(error: "Downloaded asset checksum differs from signed manifest")
    case "Interrupted":
      Text("A Jam upgrade was interrupted")
      Text("Recover the installation before starting another upgrade.")
      Button("Recover…") { debug.upgrade("Recovery") }
    case "Recovery":
      Text(
        "The upgrade did not finish. Recovery will verify and repair the local installation, then relaunch Jam if needed. Workspace layouts and saved conversations are preserved."
      )
      Button("Recover") { debug.upgrade("Recovering") }
    case "Recovering": UpgradeProgress(message: "Recovering the installation…")
    default: Text("The interrupted upgrade was recovered.")
    }
  }
}
