import AppKit

/// Freeze the complete set of targets while a menu, color picker or sheet is open.
struct WorkspaceBatch {
  enum Action: Hashable {
    case tint, close, delete, move, convert
    case coordinator(String)
  }
  let members: [Workspace]
  var actions: Set<Action>
  let incarnations: [String: String]
}

extension Store {
  func destinations(for batch: WorkspaceBatch) -> [Workspace] {
    workspaces.filter { destination in
      destination.parent == nil && !isWorkspacePending(destination.id)
        && batch.members.allSatisfy {
          $0.id != destination.id && $0.parent != destination.id
            && WorkspaceSelection.endpoint(of: $0.id)
              == WorkspaceSelection.endpoint(of: destination.id)
        }
    }
  }

  func workspaceBatch(_ ids: [String]) -> WorkspaceBatch? {
    guard ids.count > 1, Set(ids).count == ids.count, !reorderingWorkspaces else { return nil }
    let members = ids.compactMap { id in workspaces.first { $0.id == id } }
    guard members.count == ids.count else { return nil }
    let providers = ["claude", "codex"].filter { config?.enabledAgents.contains($0) != false }
    var actions: Set<WorkspaceBatch.Action> = [.tint, .close, .delete, .move, .convert]
    actions.formUnion(providers.map(WorkspaceBatch.Action.coordinator))
    for member in members {
      let endpoint = WorkspaceSelection.endpoint(of: member.id)
      guard !isWorkspacePending(member.id), !serverBusy.contains(endpoint),
        endpoint.isEmpty || remoteMessages[endpoint] == "Connected"
      else { return nil }
      let children = workspaces.filter { $0.parent == member.id }
      if !children.allSatisfy({ ids.contains($0.id) }) { actions.remove(.close) }
      if member.parent == nil || !children.isEmpty || member.mainPath == member.path
        || config?.allowWorkspaceDeletion == false
        || workspaces.contains(where: {
          $0.id != member.id && $0.path == member.path
            && WorkspaceSelection.endpoint(of: $0.id) == endpoint
        })
      {
        actions.remove(.delete)
      }
      let capabilities = capabilitiesByEndpoint[endpoint]
      if !member.linkedCheckout || !children.isEmpty
        || capabilities?.contains("worktree_regroup") != true
      {
        actions.subtract([.move, .convert])
      }
      if member.parent == nil { actions.remove(.convert) }
      for provider in providers
      where member.hasCoordinator
        || startingCoordinators.contains(member.id)
        || capabilities?.contains("coordination_v1") != true
        || availableAgents[endpoint]?.contains(provider) == false
      { actions.remove(.coordinator(provider)) }
    }
    var batch = WorkspaceBatch(members: members, actions: actions, incarnations: serverIncarnations)
    if actions.contains(.move), destinations(for: batch).isEmpty { batch.actions.remove(.move) }
    return batch
  }

  func validate(_ batch: WorkspaceBatch, for action: WorkspaceBatch.Action) -> Bool {
    guard batch.actions.contains(action), let current = workspaceBatch(batch.members.map(\.id)),
      current.actions.contains(action),
      zip(batch.members, current.members).allSatisfy({ old, new in
        let host = WorkspaceSelection.endpoint(of: old.id)
        return old.path == new.path && old.parent == new.parent
          && batch.incarnations[host] == current.incarnations[host]
      })
    else {
      error =
        "The selected workspaces changed or became unavailable. Review the selection and try again."
      return false
    }
    return true
  }

  func addBatchItems(to menu: NSMenu, ids: [String]) {
    guard let batch = workspaceBatch(ids), let first = batch.members.first else { return }
    let choices = NSMenu()
    choices.autoenablesItems = false
    for provider in ["claude", "codex"] where batch.actions.contains(.coordinator(provider)) {
      choices.addItem(
        SidebarMenuItem(title: AgentBrand.name(provider)) {
          guard self.validate(batch, for: .coordinator(provider)) else { return }
          for workspace in batch.members {
            self.addCoordinator(workspace.id, provider: provider, openWhenReady: false)
          }
        })
    }
    if choices.numberOfItems > 0 {
      let entry = NSMenuItem(title: "Add Coordinator", action: nil, keyEquivalent: "")
      entry.submenu = choices
      menu.addItem(entry)
    }
    menu.addItem(tintEntry(for: .batch(batch)))
    if batch.actions.contains(.move) {
      menu.addItem(
        SidebarMenuItem(title: "Move to Workspace…") {
          guard self.validate(batch, for: .move) else { return }
          var move = WorktreeMove(first, workspaces: self.workspaces)
          move.batch = batch
          self.regrouping = move
        })
    }
    if batch.actions.contains(.convert) {
      menu.addItem(
        SidebarMenuItem(title: "Convert to Workspaces") {
          guard self.validate(batch, for: .convert) else { return }
          for member in batch.members {
            self.regroup(WorktreeMove(member, workspaces: self.workspaces), into: nil)
          }
        })
    }
    if !batch.actions.isDisjoint(with: [.close, .delete]) { menu.addItem(.separator()) }
    for deleting in [false, true] {
      let action: WorkspaceBatch.Action = deleting ? .delete : .close
      guard batch.actions.contains(action) else { continue }
      let title = deleting ? "Delete Checkouts…" : "Close Workspaces…"
      menu.addItem(
        SidebarMenuItem(title: title) {
          guard self.removalConfirmation == nil, self.confirmedRemoval == nil,
            self.validate(batch, for: action)
          else { return }
          self.removalConfirmation = WorkspaceRemovalConfirmation(
            workspace: first,
            target: .workspace(deleting ? .delete(force: false) : .close(group: false)),
            batch: batch)
        })
    }
  }
}
