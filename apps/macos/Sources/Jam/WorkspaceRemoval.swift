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
  var batch: WorkspaceBatch?

  var deleting: Bool {
    if case .workspace(.delete) = target { return true }
    return false
  }

  func title(hasOpenWorktrees: Bool) -> String {
    if let batch {
      return deleting
        ? "Delete \(batch.members.count) checkouts?" : "Close \(batch.members.count) workspaces?"
    }
    return switch target {
    case .coordinator: "Close coordinator?"
    case .workspace(.close(group: true)):
      hasOpenWorktrees ? "Close project and its open worktrees?" : "Close project?"
    case .workspace(.close(group: false)): "Close workspace?"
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
        WorkspaceRemovalSheet(store: store, request: request) { confirmed in
          if confirmed { store.confirmedRemoval = request }
          store.removalConfirmation = nil
        }
      }
  }
}

struct WorkspaceRemovalSheet: View {
  @ObservedObject var store: Store
  let request: WorkspaceRemovalConfirmation
  let respond: (Bool) -> Void

  private func workspaceDetails(_ workspaces: [Workspace]) -> some View {
    VStack(alignment: .leading, spacing: 16) {
      if case .coordinator = request.target {
        Text("Only the coordinator session will stop.")
      } else {
        Text(
          request.deleting
            ? "Running terminals will stop and checkout files will be deleted. Branches are preserved."
            : "Running terminals will stop. Files and branches will be preserved."
        ).fixedSize(horizontal: false, vertical: true)
      }
      ScrollView {
        Grid(alignment: .topLeading, horizontalSpacing: 24, verticalSpacing: 10) {
          ForEach(workspaces) { workspace in
            let endpoint = WorkspaceSelection.endpoint(of: workspace.id)
            let machine = store.remotes.first(where: { $0.id == endpoint })?.name ?? "Local"
            GridRow {
              Text(machine).foregroundStyle(.secondary)
              VStack(alignment: .leading, spacing: 2) {
                Text(workspace.name).fontWeight(.semibold)
                Text(workspace.path).font(.caption).foregroundStyle(.secondary)
              }.frame(maxWidth: .infinity, alignment: .leading)
            }
          }
        }.textSelection(.enabled)
      }.frame(maxHeight: 280).fixedSize(horizontal: false, vertical: true)
    }
  }

  var body: some View {
    let worktrees = store.workspaces.filter { $0.parent == request.workspace.id }
    VStack(alignment: .leading, spacing: 14) {
      Text(request.title(hasOpenWorktrees: !worktrees.isEmpty)).font(.title3.weight(.semibold))
        .multilineTextAlignment(.center).frame(maxWidth: .infinity)
      if let batch = request.batch {
        workspaceDetails(batch.members)
      } else {
        switch request.target {
        case .coordinator:
          workspaceDetails([request.workspace])
        case .workspace(.close(let group)):
          workspaceDetails([request.workspace] + (group ? worktrees : []))
        case .workspace(.delete(let force)):
          workspaceDetails([request.workspace])
          if force {
            Text("Uncommitted and untracked files will be permanently lost.").fontWeight(.semibold)
          }
        }
      }
      HStack {
        Spacer()
        Button("Cancel") { respond(false) }.keyboardShortcut(.defaultAction).buttonStyle(.bordered)
          .tint(.secondary)
        Button(request.button, role: .destructive) { respond(true) }.buttonStyle(JamActionStyle())
      }
    }
    .fixedSize(horizontal: false, vertical: true)
    .padding(20).frame(width: 484)
    .onExitCommand { respond(false) }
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
    if let batch = request.batch, case .workspace(let action) = request.target {
      guard validate(batch, for: request.deleting ? .delete : .close) else { return }
      // Never pass group=true. A concurrently opened child must not be closed.
      let ordered = batch.members.sorted { $0.parent != nil && $1.parent == nil }
      var failures: [String] = []
      func remove(_ remaining: ArraySlice<Workspace>) {
        guard let next = remaining.first else {
          if !failures.isEmpty { self.error = failures.joined(separator: "\n") }
          return
        }
        let endpoint = WorkspaceSelection.endpoint(of: next.id)
        guard self.serverIncarnations[endpoint] == batch.incarnations[endpoint] else {
          failures.append("\(next.name) — Server changed during removal")
          remove(remaining.dropFirst())
          return
        }
        beginWorkspaceRemoval(
          next, action: action,
          batchResult: { failure in
            if let failure { failures.append("\(next.name) — \(failure)") }
            remove(remaining.dropFirst())
          })
      }
      remove(ordered[...])
      return
    }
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
    call: @escaping (Any, String) -> [String: Any] = { rpc($0, endpoint: $1) },
    batchResult: ((String?) -> Void)? = nil
  ) {
    let endpoint = WorkspaceSelection.endpoint(of: workspace.id)
    guard !reorderingWorkspaces, !serverBusy.contains(endpoint),
      workspaces.contains(where: {
        $0.id == workspace.id && $0.path == workspace.path && $0.parent == workspace.parent
      })
    else {
      batchResult?("Workspace changed or is unavailable")
      return
    }
    guard endpoint.isEmpty || remoteMessages[endpoint] == "Connected" else {
      if let batchResult {
        batchResult("Remote is unavailable")
        return
      }
      error = "Remote is unavailable"
      return
    }
    let ids = workspaces.filter {
      $0.id == workspace.id || (action == .close(group: true) && $0.parent == workspace.id)
    }.map(\.id)
    guard !ids.contains(where: isWorkspacePending) else {
      batchResult?("Workspace is busy")
      return
    }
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
        guard self.workspaceRemovals[workspace.id]?.token == removal.token else {
          batchResult?(failure)
          return
        }
        if let incarnation, self.serverIncarnations[endpoint] != incarnation {
          self.workspaceRemovals = self.workspaceRemovals.filter { $0.value.token != removal.token }
          self.refresh()
          batchResult?("Server changed during removal")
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
          if let batchResult {
            batchResult(failure ?? "Could not confirm workspace removal")
          } else if action == .delete(force: false), failure?.contains("local changes") == true {
            self.removeWorktree(workspace, force: true)
          } else {
            self.error = failure ?? "Could not confirm workspace removal"
          }
        } else {
          batchResult?(failure)
        }
        self.trimTerminalViews()
        self.refresh()
      }
    }
  }
}
