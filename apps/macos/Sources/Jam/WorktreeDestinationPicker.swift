import SwiftUI

struct WorktreeMove: Identifiable {
  let source: Workspace
  let children: [Workspace]
  var batch: WorkspaceBatch?
  var id: String { source.id }

  init(_ workspace: Workspace, workspaces: [Workspace]) {
    source = workspace
    children = workspaces.filter { $0.parent == workspace.id }
  }
}

extension Store {
  func regroup(_ move: WorktreeMove, into parent: String?) {
    if isUIPreview {
      uiDebug?.options.regroup(move.source.id, children: move.children.map(\.id), into: parent)
      return
    }
    if let batch = move.batch {
      guard let parent, validate(batch, for: .move),
        destinations(for: batch).contains(where: { $0.id == parent })
      else { return }
      for member in batch.members {
        regroup(WorktreeMove(member, workspaces: workspaces), into: parent)
      }
      return
    }
    let endpoint = WorkspaceSelection.endpoint(of: move.id)
    guard capabilitiesByEndpoint[endpoint]?.contains("worktree_regroup") == true,
      parent.map({ WorkspaceSelection.endpoint(of: $0) == endpoint }) != false
    else { return }
    request([
      "RegroupWorktree": [
        "workspace": move.id, "parent": parent as Any, "from": move.source.parent as Any,
        "children": move.children.map(\.id),
      ]
    ])
  }
}

struct WorktreeDestinationPicker: View {
  let move: WorktreeMove
  @ObservedObject var store: Store
  @State private var selection: String?
  @Environment(\.dismiss) private var dismiss
  private func close() {
    if store.isUIPreview { store.uiDebug?.dialog = nil } else { dismiss() }
  }
  private var destinations: [Workspace] {
    if let batch = move.batch { return store.destinations(for: batch) }
    let machine = WorkspaceSelection.endpoint(of: move.id)
    return store.workspaces.filter {
      $0.parent == nil && $0.id != move.id && $0.id != move.source.parent
        && WorkspaceSelection.endpoint(of: $0.id) == machine && !store.isWorkspacePending($0.id)
    }
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      Text("Move to Workspace").font(.headline)
      ScrollView {
        VStack(alignment: .leading, spacing: 3) {
          ForEach(move.batch?.members ?? ([move.source] + move.children)) {
            Text($0.name).textSelection(.enabled)
          }
        }.frame(maxWidth: .infinity, alignment: .leading)
      }.frame(
        height: min(CGFloat(22 * (move.batch?.members.count ?? (1 + move.children.count))), 110))
      if destinations.isEmpty {
        Text("No other workspaces on this machine.").foregroundStyle(.secondary)
      } else {
        ScrollView {
          LazyVStack(spacing: 2) {
            ForEach(destinations) { workspace in
              Button {
                selection = workspace.id
              } label: {
                HStack {
                  Image(systemName: "folder")
                  VStack(alignment: .leading) {
                    Text(workspace.name)
                    Text(workspace.path).font(.caption).foregroundStyle(.secondary)
                  }.lineLimit(1).truncationMode(.middle)
                  Spacer()
                  if selection == workspace.id { Image(systemName: "checkmark") }
                }
                .padding(8).contentShape(Rectangle())
                .background(
                  selection == workspace.id
                    ? Color(nsColor: store.theme.accent).opacity(0.18) : .clear,
                  in: RoundedRectangle(cornerRadius: 5))
              }.buttonStyle(.plain)
                .accessibilityAddTraits(selection == workspace.id ? .isSelected : [])
            }
          }.padding(4)
        }.frame(height: min(CGFloat(destinations.count * 48 + 8), 260))
          .background(
            destinations.count > 1 ? Color(nsColor: store.theme.terminalBackground) : .clear,
            in: RoundedRectangle(cornerRadius: 7))
      }
      HStack {
        Spacer()
        Button("Cancel") { close() }.keyboardShortcut(.cancelAction)
        Button("Move") {
          guard let selection else { return }
          store.regroup(move, into: selection)
          close()
        }.keyboardShortcut(.defaultAction)
          .disabled(!destinations.contains { $0.id == selection })
      }
    }.padding(22).frame(width: 420)
      .onChange(of: destinations.map(\.id), initial: true) { _, ids in
        if let selection, ids.contains(selection) { return }
        selection = ids.count == 1 ? ids.first : nil
      }
  }
}
