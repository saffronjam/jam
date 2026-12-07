import SwiftUI

enum WorkspaceRemovalAction: Equatable {
  case close(group: Bool)
  case delete(force: Bool)

  var label: String {
    switch self {
    case .close: "Closing workspace"
    case .delete: "Deleting checkout"
    }
  }

  func request(workspace: String) -> [String: Any] {
    switch self {
    case .close(let group): ["WorkspaceClose": ["workspace": workspace, "group": group]]
    case .delete(let force): ["WorktreeRemove": ["workspace": workspace, "force": force]]
    }
  }
}

struct WorkspaceRemovalConfirmation: Identifiable {
  enum Target: Equatable {
    case workspace(WorkspaceRemovalAction)
    case coordinator(pane: String)
  }
  let id = UUID()
  let workspace: Workspace
  let target: Target

  var title: String {
    switch target {
    case .coordinator: "Close coordinator?"
    case .workspace(.close(let group)):
      group ? "Close project and its open worktrees?" : "Close workspace?"
    case .workspace(.delete(let force)): force ? "Force delete checkout?" : "Delete checkout?"
    }
  }

  var button: String {
    switch target {
    case .coordinator, .workspace(.close): "Close"
    case .workspace(.delete(let force)): force ? "Force Delete" : "Delete"
    }
  }
}

struct WorkspaceDialogs: ViewModifier {
  @ObservedObject var store: Store

  func body(content: Content) -> some View {
    content
      .jamSheet(item: $store.renamingPreviewLink) { target in
        PreviewLinkRenameSheet(store: store, target: target)
      }
      .jamSheet(item: $store.directoryLocation) { location in
        WorkspaceDirectoryPicker(endpoint: location.endpoint).environmentObject(store)
      }
      .jamSheet(item: $store.regrouping) { move in
        WorktreeDestinationPicker(move: move, store: store)
      }
      .jamSheet(item: $store.removalConfirmation, onDismiss: store.finishRemovalConfirmation) {
        request in
        VStack(alignment: .leading, spacing: 14) {
          Text(request.title).font(.headline)
          switch request.target {
          case .coordinator:
            Text("This closes the coordinator session in “\(request.workspace.name)”.")
          case .workspace(.close(let group)):
            let affected =
              [request.workspace]
              + (group ? store.workspaces.filter { $0.parent == request.workspace.id } : [])
            ScrollView {
              VStack(alignment: .leading, spacing: 4) {
                ForEach(affected) { Text($0.name).textSelection(.enabled) }
              }.frame(maxWidth: .infinity, alignment: .leading)
            }.frame(height: min(CGFloat(affected.count * 22), 176))
            Text("Running terminals will stop. Checkout files and branches will be preserved.")
          case .workspace(.delete(let force)):
            Text(request.workspace.path).textSelection(.enabled)
            Text("This stops its terminals and deletes checkout files. Branches are preserved.")
            if force {
              Text("Uncommitted and untracked files will be permanently lost.")
            }
          }
          HStack {
            Spacer()
            Button("Cancel") { store.removalConfirmation = nil }.keyboardShortcut(.defaultAction)
            Button(request.button, role: .destructive) {
              store.confirmedRemoval = request
              store.removalConfirmation = nil
            }
          }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(24).frame(width: 440)
        .onExitCommand { store.removalConfirmation = nil }
      }
  }
}

struct WorkspaceRemoval {
  let token = UUID()
  let action: WorkspaceRemovalAction
  var showsSpinner = false
}

extension Store {
  func presentRemovalConfirmation(
    _ workspace: Workspace, target: WorkspaceRemovalConfirmation.Target
  ) {
    guard removalConfirmation == nil, confirmedRemoval == nil else { return }
    removalConfirmation = WorkspaceRemovalConfirmation(workspace: workspace, target: target)
  }

  // A checkout with local changes may immediately need the force-delete sheet.
  // Finish dismissing the first confirmation before starting its operation.
  func finishRemovalConfirmation() {
    guard let request = confirmedRemoval else { return }
    confirmedRemoval = nil
    guard let workspace = workspaces.first(where: { $0.id == request.workspace.id }),
      workspace.path == request.workspace.path, !isWorkspacePending(workspace.id)
    else { return }
    switch request.target {
    case .coordinator(let pane):
      guard workspace.coordinator?.pane == pane else { return }
      if selected == workspace.id && surface == .coordinator { select(workspace.id) }
      self.request(["Close": ["pane": pane]])
    case .workspace(let action):
      if case .delete = action, config?.allowWorkspaceDeletion == false { return }
      beginWorkspaceRemoval(workspace, action: action)
    }
  }

  var currentRemoval: WorkspaceRemoval? {
    guard !workspaceRemovals.isEmpty else { return nil }
    return current.flatMap { workspaceRemovals[$0.id] }
  }

  func isWorkspacePending(_ id: String) -> Bool {
    isCreatingWorkspace(id) || workspaceRemovals[id] != nil
  }

  func beginWorkspaceRemoval(
    _ workspace: Workspace, action: WorkspaceRemovalAction,
    call: @escaping (Any, String) -> [String: Any] = { rpc($0, endpoint: $1) }
  ) {
    let endpoint = WorkspaceSelection.endpoint(of: workspace.id)
    guard !reorderingWorkspaces, !serverBusy.contains(endpoint),
      workspaces.contains(where: { $0.id == workspace.id })
    else { return }
    guard endpoint.isEmpty || remoteMessages[endpoint] == "Connected" else {
      error = "Remote is unavailable"
      return
    }
    let ids = workspaces.filter {
      $0.id == workspace.id || (action == .close(group: true) && $0.parent == workspace.id)
    }.map(\.id)
    guard !ids.contains(where: isWorkspacePending) else { return }
    let incarnation = serverIncarnations[endpoint]
    let removal = WorkspaceRemoval(action: action)
    workspaceRemovals.merge(ids.map { ($0, removal) }) { _, new in new }
    DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(300)) { [weak self] in
      guard let self, self.workspaceRemovals[workspace.id]?.token == removal.token else { return }
      var loading = removal
      loading.showsSpinner = true
      self.workspaceRemovals.merge(ids.map { ($0, loading) }) { _, new in new }
    }

    DispatchQueue.global(qos: .userInitiated).async {
      var reply = call(action.request(workspace: workspace.id), endpoint)
      while let op = reply["Operation"] as? [String: Any], op["done"] as? Bool == false,
        let id = op["id"] as? String
      {
        Thread.sleep(forTimeInterval: 0.1)
        reply = call(["Operation": ["id": id]], endpoint)
      }
      let op = reply["Operation"] as? [String: Any]
      let failure = reply["error"] as? String ?? op?["error"] as? String
      let state = reply["State"] as? [String: Any]
      let latest = state ?? (call("State", endpoint)["State"] as? [String: Any])
      let confirmed = state != nil || (op?["done"] as? Bool == true && failure == nil)
      DispatchQueue.main.async {
        guard self.workspaceRemovals[workspace.id]?.token == removal.token else { return }
        if let incarnation, self.serverIncarnations[endpoint] != incarnation {
          self.workspaceRemovals = self.workspaceRemovals.filter { $0.value.token != removal.token }
          self.refresh()
          return
        }
        if let latest { self.apply(latest, endpoint: endpoint) }
        // A successful removal can also reach us first in a state poll. If its
        // snapshot is still in flight, keep the panes hidden until it arrives.
        if self.workspaces.contains(where: { $0.id == workspace.id }), !confirmed {
          self.workspaceRemovals = self.workspaceRemovals.filter { $0.value.token != removal.token }
          if ids.contains(self.selected) {
            if !self.visiblePaneIDs.contains(self.focus) {
              self.focus = self.visiblePaneIDs.first ?? ""
            }
            self.focusTerminal()
          }
          if action == .delete(force: false), failure?.contains("local changes") == true {
            self.removeWorktree(workspace, force: true)
          } else {
            self.error = failure ?? "Could not confirm workspace removal"
          }
        }
        self.trimTerminalViews()
        self.refresh()
      }
    }
  }
}
