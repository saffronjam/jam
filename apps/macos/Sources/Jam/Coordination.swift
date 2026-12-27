import SwiftUI

extension Store {
  func addCoordinator(_ workspace: String, provider: String, openWhenReady: Bool = true) {
    guard config?.enabledAgents.contains(provider) != false,
      workspaces.first(where: { $0.id == workspace })?.hasCoordinator == false,
      startingCoordinators.insert(workspace).inserted
    else { return }
    let endpoint = WorkspaceSelection.endpoint(of: workspace)
    let settings = config?.hostSettings
    DispatchQueue.global(qos: .userInitiated).async {
      _ = configureHost(settings, endpoint: endpoint)
      let result = rpc(
        ["Coordination": ["action": "start", "workspace": workspace, "provider": provider]],
        endpoint: endpoint)
      DispatchQueue.main.async {
        self.startingCoordinators.remove(workspace)
        if let content = result["Coordination"] as? [String: Any],
          let state = content["State"] as? [String: Any]
        {
          self.apply(state, endpoint: endpoint)
          if openWhenReady { self.openCoordinator(workspace) }
        } else {
          self.error = result["error"] as? String ?? "Could not create coordinator"
        }
      }
    }
  }
}

struct CoordinatorRecovery: Identifiable {
  let id: String
  let pane: String
  let endpoint: String
  let provider: String
}
extension Store {
  func openCoordinator(_ workspace: String) {
    guard let w = workspaces.first(where: { $0.id == workspace }) else { return }
    if let coordinator = w.coordinator, panes[coordinator.pane] != nil {
      select(workspace, surface: .coordinator)
      return
    }
    let endpoint = WorkspaceSelection.endpoint(of: workspace)
    DispatchQueue.global(qos: .userInitiated).async {
      let reply = rpc(
        ["Coordination": ["action": "open", "workspace": workspace]], endpoint: endpoint)
      DispatchQueue.main.async {
        if let data = reply["Coordination"] as? [String: Any],
          let state = data["State"] as? [String: Any]
        {
          self.apply(state, endpoint: endpoint)
          self.openCoordinator(workspace)
        } else {
          self.error = reply["error"] as? String ?? "Could not open coordinator"
        }
      }
    }
  }
  func recoverCoordinator(_ pane: Pane) {
    if isUIPreview {
      uiDebug?.dialog = .recovery
      return
    }
    guard let w = workspaces.first(where: { $0.coordinator?.pane == pane.id }),
      let id = w.coordinator?.id
    else { return }
    coordinatorRecovery = CoordinatorRecovery(
      id: id, pane: pane.id,
      endpoint: WorkspaceSelection.endpoint(of: w.id), provider: pane.agentProvider ?? "codex")
  }
}
enum StoppedAgentResume: Equatable {
  case managed(String)
  case manual(String?)
  case unavailable(String)

  init?(_ record: [String: Any]?, provider: String?) {
    guard let record, let id = record["id"] as? String else { return nil }
    if record["verified_launch"] as? Bool == true {
      self = .managed(id)
      return
    }
    let command: String
    switch provider {
    case "claude": command = "claude --resume"
    case "codex": command = "codex resume"
    default:
      self = .manual(nil)
      return
    }
    let session = record["session"] as? String
    self = .manual(
      session.flatMap { UUID(uuidString: $0) == nil ? nil : command + " " + $0 } ?? command)
  }
  var canResume: Bool {
    if case .managed = self { return true }
    return false
  }
}

extension Store {
  func resumeState(for pane: Pane) -> StoppedAgentResume? {
    pane.agentResume ?? legacyAgentResumes[pane.id]
  }

  // Older daemons expose the permission record only through the coordination
  // list. Read it once per machine for all stopped panes before offering Resume.
  func refreshLegacyAgentResumes(endpoint: String) {
    let stopped = Set(
      panes.values.filter {
        WorkspaceSelection.endpoint(of: $0.id) == endpoint && $0.agentRole != nil
          && $0.needsResume && $0.agentResume == nil
      }.map(\.id))
    for id in Array(legacyAgentResumes.keys)
    where WorkspaceSelection.endpoint(of: id) == endpoint && !stopped.contains(id) {
      legacyAgentResumes.removeValue(forKey: id)
    }
    guard !stopped.isEmpty, !loadingLegacyAgentResumes.contains(endpoint) else { return }
    let hasNewPane = stopped.contains { legacyAgentResumes[$0] == nil }
    guard
      hasNewPane || Date().timeIntervalSince(legacyResumeLastRead[endpoint] ?? .distantPast) >= 30
    else { return }
    loadingLegacyAgentResumes.insert(endpoint)
    let generation = serverGenerations[endpoint, default: 0]
    DispatchQueue.global(qos: .utility).async {
      let reply = rpc(
        ["Coordination": ["action": "list", "include_archived": true]], endpoint: endpoint)
      let records = (reply["Coordination"] as? [String: Any])?["agents"] as? [[String: Any]] ?? []
      DispatchQueue.main.async {
        self.loadingLegacyAgentResumes.remove(endpoint)
        guard generation == self.serverGenerations[endpoint, default: 0] else { return }
        self.legacyResumeLastRead[endpoint] = Date()
        for id in stopped {
          guard let pane = self.panes[id], pane.needsResume, pane.agentRole != nil,
            pane.agentResume == nil
          else { continue }
          self.legacyAgentResumes[id] =
            StoppedAgentResume(
              records.first { $0["pane"] as? String == id }, provider: pane.agentProvider)
            ?? .unavailable(
              reply["error"] as? String ?? "Could not find this agent’s saved session.")
        }
      }
    }
  }
}
struct AgentStoppedView: View {
  @EnvironmentObject var store: Store
  let pane: Pane
  var body: some View {
    VStack(spacing: 16) {
      Image(systemName: "pause.circle").font(.system(size: 32)).foregroundStyle(.secondary)
      Text(pane.agentRole == "coordinator" ? "Coordinator stopped" : "Agent stopped").font(
        .title2.bold())
      let resume = store.resumeState(for: pane)
      switch resume {
      case .manual(let command):
        Text(
          "Jam didn’t record this agent’s launch permissions. Resume it in a new terminal in this folder."
        )
        .foregroundStyle(.secondary).multilineTextAlignment(.center)
        if let command {
          Text(command).font(.body.monospaced()).textSelection(.enabled)
        }
      case .unavailable(let error):
        ErrorNotice(message: error)
      case .managed:
        if let error = pane.launchError {
          ErrorNotice(message: error)
        } else {
          Text("Resume the saved conversation to continue.").foregroundStyle(.secondary)
        }
      case nil:
        ProgressView("Checking saved conversation…").controlSize(.small)
      }
      HStack {
        if pane.agentRole == "coordinator", resume?.canResume == true {
          Button("Recover Conversation…") { store.recoverCoordinator(pane) }
        }
        if resume?.canResume == true {
          Button("Resume") { store.restartPane(pane.id) }
        }
      }
    }.padding(24).frame(maxWidth: 520).frame(maxWidth: .infinity, maxHeight: .infinity)
  }
}
struct CoordinatorRecoveryView: View {
  @EnvironmentObject var store: Store
  @Environment(\.dismiss) private var dismiss
  let recovery: CoordinatorRecovery
  @State private var sessions: [[String: Any]] = []
  @State private var selected: String?
  @State private var loading = false
  @State private var busy = false
  @State private var failure = ""
  private func load() {
    guard recovery.provider == "codex" else { return }
    loading = true
    DispatchQueue.global(qos: .userInitiated).async {
      let reply = rpc(
        ["Coordination": ["action": "sessions", "agent": recovery.id]], endpoint: recovery.endpoint)
      DispatchQueue.main.async {
        loading = false
        if let value = reply["Coordination"] as? [[String: Any]] {
          sessions = value
        } else {
          failure = reply["error"] as? String ?? "Could not load saved conversations"
        }
      }
    }
  }
  private func recover(session: String?) {
    busy = true
    var request: [String: Any] = ["action": "recover", "agent": recovery.id]
    request["session"] = session.map { $0 as Any } ?? NSNull()
    DispatchQueue.global(qos: .userInitiated).async {
      let reply = rpc(["Coordination": request], endpoint: recovery.endpoint)
      DispatchQueue.main.async {
        busy = false
        if let error = reply["error"] as? String { failure = error } else { dismiss() }
      }
    }
  }
  var body: some View {
    VStack(alignment: .leading, spacing: 16) {
      Text("Recover Coordinator").font(.headline)
      Text(
        "Choose a saved conversation from this folder, or start a new one. Existing conversation history is kept."
      )
      .foregroundStyle(.secondary)
      if loading { ProgressView("Loading conversations…") }
      if recovery.provider == "codex" {
        List(selection: $selected) {
          ForEach(sessions, id: \.sessionID) { session in
            VStack(alignment: .leading, spacing: 4) {
              Text(session["name"] as? String ?? session["preview"] as? String ?? "Conversation")
                .lineLimit(2)
              Text(session.sessionID).font(.system(.caption, design: .monospaced)).foregroundStyle(
                .secondary)
            }.tag(session.sessionID)
          }
        }.frame(minHeight: 180)
      }
      if !failure.isEmpty { ErrorNotice(message: failure) }
      HStack {
        if recovery.provider == "codex" { startNewConversation }
        Spacer()
        if busy { ProgressView().controlSize(.small) }
        Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction).disabled(busy)
        if recovery.provider == "codex" {
          Button("Resume Selected") { recover(session: selected) }
            .disabled(selected == nil || busy || loading).keyboardShortcut(.defaultAction)
        } else {
          startNewConversation
        }
      }
    }.padding(22).frame(width: 590).onAppear(perform: load).interactiveDismissDisabled(busy)
  }
  private var startNewConversation: some View {
    Button("Start New Conversation") { recover(session: nil) }.disabled(busy)
  }
}
extension Dictionary where Key == String, Value == Any {
  fileprivate var sessionID: String { self["session"] as? String ?? "" }
}
