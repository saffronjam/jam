import AppKit
import QuartzCore
import SwiftUI

struct WorkspaceSidebar: NSViewRepresentable {
  @ObservedObject var store: Store
  var onColumnResize: ((CGFloat, CGFloat, CGFloat) -> Void)?
  func makeCoordinator() -> Coordinator { Coordinator(store) }
  func makeNSView(context: Context) -> NSScrollView {
    let scroll = WorkspaceScrollView(frame: .zero)
    scroll.contentView = WorkspaceClipView()
    scroll.contentView.drawsBackground = false
    scroll.horizontalScrollElasticity = .none
    let outline = WorkspaceOutline()
    let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("workspace"))
    outline.addTableColumn(column)
    outline.outlineTableColumn = column
    outline.columnAutoresizingStyle = .lastColumnOnlyAutoresizingStyle
    column.resizingMask = .autoresizingMask
    column.minWidth = 60
    outline.headerView = nil
    outline.style = .plain
    outline.allowsMultipleSelection = true
    outline.backgroundColor = .clear
    outline.rowSizeStyle = .custom
    outline.intercellSpacing = NSSize(width: 0, height: 3)
    outline.indentationPerLevel = 20
    outline.focusRingType = .none
    outline.dataSource = context.coordinator
    outline.delegate = context.coordinator
    outline.coordinator = context.coordinator
    context.coordinator.outline = outline
    scroll.documentView = outline
    scroll.drawsBackground = false
    updateNSView(scroll, context: context)
    return scroll
  }
  func updateNSView(_ view: NSScrollView, context: Context) {
    guard let outline = view.documentView as? WorkspaceOutline else { return }
    (view as? WorkspaceScrollView)?.onColumnResize = onColumnResize
    context.coordinator.store = store
    context.coordinator.update(outline)
    if context.coordinator.lastTheme != store.theme {
      context.coordinator.lastTheme = store.theme
      for case let editor as InlineNameEditor in outline.subviews { editor.theme = store.theme }
      outline.enumerateAvailableRowViews { row, index in
        row.needsDisplay = true
        if let item = outline.item(atRow: index) as? Item, item.workspace != nil,
          let cell = outline.view(atColumn: 0, row: index, makeIfNecessary: false) as? WorkspaceCell
        {
          cell.nameField.textColor = store.theme.foreground
        }
      }
    }
  }
  final class Item {
    let key: String
    var machine: String?
    var repositoryGroup = false
    var isCoordinator = false
    var loading = false
    var connectionAttempt = false
    var offline = false
    var machineLabel: String?
    var topInset: CGFloat = 0
    var workspace: Workspace?
    var path: String
    var children: [Item] = []
    var tintID: String? { isCoordinator ? workspace?.coordinator?.id : workspace?.id }
    var displayName: String {
      if isCoordinator { return "Coordinator" }
      if machine != nil { return path }
      return workspace?.name ?? (path as NSString).lastPathComponent
    }
    init(key: String, workspace: Workspace?, path: String) {
      self.key = key
      self.workspace = workspace
      self.path = path
    }
  }
  final class Coordinator: NSObject, NSOutlineViewDataSource, NSOutlineViewDelegate {
    var store: Store
    weak var outline: NSOutlineView?
    var roots: [Item] = []
    var items: [String: Item] = [:]
    var signature = ""
    var rowSignatures: [String: [String]] = [:]
    var rowHeights: [String: CGFloat] = [:]
    var updating = false
    var lastSelected = ""
    var selection = Set<String>()
    var lastTints: [String: String] = [:]
    var lastTheme: JamTheme?
    var editing: String?
    init(_ store: Store) { self.store = store }
    var activeItems: [Item] {
      func flatten(_ item: Item) -> [Item] { [item] + item.children.flatMap(flatten) }
      return roots.flatMap(flatten)
    }
    func parent(of item: Item) -> Item? {
      activeItems.first { $0.children.contains { $0 === item } }
    }
    private func item(key: String, workspace: Workspace?, path: String) -> Item {
      if let existing = items[key] { return existing }
      if let workspace, let origin = store.workspaceCreationOrigins[workspace.id],
        let pending = items.removeValue(forKey: origin)
          ?? items.removeValue(
            forKey: WorkspaceSelection.endpoint(of: origin) + ":" + origin)
      {
        // Preserve the native row and its stable key when its server ID arrives.
        items[key] = pending
        return pending
      }
      let item = Item(key: key, workspace: workspace, path: path)
      items[key] = item
      return item
    }
    private func workspaceSignature(_ workspace: Workspace) -> String {
      let coordinator = workspace.coordinator
      let context = workspace.context
      let summary = store.gitSummaries[workspace.id]
      let fields: [String] = [
        workspace.id, store.workspaceCreations[workspace.id]?.failure ?? "", workspace.parent ?? "",
        workspace.repository ?? "", workspace.name, String(workspace.linkedCheckout),
        store.provider(for: workspace) ?? "",
        store.workspaceRemovals[workspace.id].map { "\($0.action.label) \($0.showsSpinner)" } ?? "",
        coordinator?.id ?? "", coordinator?.pane ?? "", workspace.sidebarBranch ?? "",
        context?.path ?? "", context?.repository ?? "", String(context?.ready ?? false),
        context?.createDisabledReason ?? "", String(summary?.added ?? 0),
        String(summary?.removed ?? 0), summary?.review?.displaySignature ?? "",
      ]
      return fields.joined(separator: "|")
    }
    private func workspaceProvider(_ item: Item) -> String? {
      guard !item.isCoordinator, !item.repositoryGroup, let workspace = item.workspace else {
        return nil
      }
      return store.provider(for: workspace)
    }
    private func rowSignature(for item: Item) -> (String, [String]) {
      let workspace = item.workspace
      let parentItem = parent(of: item)
      let summary: GitSummary? =
        item.isCoordinator ? nil : workspace.flatMap { store.gitSummaries[$0.id] }
      let branch: String = item.isCoordinator ? "" : (workspace?.sidebarBranch ?? "")
      let fields: [String] = [
        item.path, item.machineLabel ?? "", String(item.loading), String(item.connectionAttempt),
        String(item.offline),
        "\(item.topInset)", workspace?.name ?? "", branch, String(!item.children.isEmpty),
        String(summary?.added ?? 0), String(summary?.removed ?? 0),
        summary?.review?.displaySignature ?? "",
        parentItem?.key ?? "",
        iconLoadingLabel(for: item) ?? "", workspaceProvider(item) ?? "",
        item.machine.flatMap { store.remoteMessages[$0] } ?? "",
        item.machine.flatMap { store.remoteOS($0)?.icon } ?? "",
      ]
      return (item.key, fields)
    }
    private func iconLoadingLabel(for item: Item) -> String? {
      guard !item.isCoordinator, let id = item.workspace?.id else { return nil }
      if let removal = store.workspaceRemovals[id], removal.showsSpinner {
        return removal.action.label
      }
      if let creation = store.workspaceCreations[id], creation.failure == nil {
        return creation.action.opensExisting ? "Opening workspace" : "Creating workspace"
      }
      return nil
    }
    func update(_ outline: NSOutlineView) {
      guard editing == nil, !store.reorderingWorkspaces else { return }
      let remoteSignatures: [String] = store.remotes.map { remote -> String in
        let message: String = store.remoteMessages[remote.id] ?? ""
        let state: String =
          "\(store.remoteSidebarState(remote.id))|\(store.remoteConnectionState(remote.id))"
        let presentation = store.machinePresentation(remote.id)
        return [
          remote.id, remote.name, remote.os?.icon ?? "", message, state, presentation.label ?? "",
          String(presentation.isAttempting), String(presentation.warning),
        ].joined(separator: "|")
      }
      let workspaceSignatures: [String] = store.displayedWorkspaces.map(workspaceSignature)
      let paneSignatures: [String] = store.panes.values.map { pane -> String in
        "\(pane.id):\(pane.status):\(pane.exited):\(pane.agentProvider ?? ""):\(pane.agentRole ?? "")"
      }
      let next: String = [
        "\(store.groupsMachines)|", remoteSignatures.joined(),
        String(describing: store.machinePresentation("")),
        workspaceSignatures.joined(separator: ";"), paneSignatures.sorted().joined(separator: ";"),
      ].joined()
      updating = true
      defer { updating = false }
      if signature != next {
        let previousKeys = Set(activeItems.map(\.key))
        let previousRoots = roots
        let previousChildren = Dictionary(
          uniqueKeysWithValues: activeItems.map { ($0.key, $0.children) })
        let expanded = Set(activeItems.filter { outline.isItemExpanded($0) }.map(\.key))
        let initial = signature.isEmpty
        signature = next
        roots = []
        let workspaces = store.displayedWorkspaces
        for workspace in workspaces
        where workspace.parent == nil || !workspaces.contains(where: { $0.id == workspace.parent })
        {
          let endpoint = WorkspaceSelection.endpoint(of: workspace.id)
          let root = item(
            key: endpoint + ":" + workspace.id, workspace: workspace, path: workspace.path)
          root.workspace = workspace
          root.path = workspace.path
          var repositories: [String: [Workspace]] = [:]
          var order: [String] = []
          for child in workspaces where child.parent == workspace.id {
            let repository = child.repository ?? child.path
            if repositories[repository] == nil { order.append(repository) }
            repositories[repository, default: []].append(child)
          }
          func coordinatorRows(_ owner: Workspace) -> [Item] {
            guard owner.hasCoordinator else { return [] }
            let row = item(key: "coordinator:" + owner.id, workspace: owner, path: owner.path)
            row.isCoordinator = true
            row.workspace = owner
            row.path = owner.path
            row.children = []
            return [row]
          }
          func checkoutRows(_ children: [Workspace]) -> [Item] {
            children.map { child in
              let row = item(key: child.id, workspace: child, path: child.path)
              row.workspace = child
              row.path = child.path
              row.children = coordinatorRows(child)
              return row
            }
          }
          root.children =
            order.count <= 1
            ? checkoutRows(order.first.flatMap { repositories[$0] } ?? [])
            : order.map { repository in
              let children = repositories[repository]!
              let path = children[0].mainPath ?? children[0].path
              let group = item(
                key: "repository:" + workspace.id + ":" + repository, workspace: nil, path: path)
              group.repositoryGroup = true
              group.path = path
              group.children = checkoutRows(children)
              return group
            }
          root.children.insert(contentsOf: coordinatorRows(workspace), at: 0)
          roots.append(root)
        }
        let workspaceGroups = roots
        if store.groupsMachines {
          roots = []
          for endpoint in [""] + store.remotes.map(\.id) {
            let key = "machine:" + endpoint
            let label =
              endpoint.isEmpty
              ? "Local" : store.remotes.first { $0.id == endpoint }?.name ?? endpoint
            let machine = items[key] ?? Item(key: key, workspace: nil, path: label)
            machine.machine = endpoint
            let presentation = store.machinePresentation(endpoint)
            machine.machineLabel = presentation.label
            let state =
              endpoint.isEmpty ? RemoteSidebarState.ready : store.remoteSidebarState(endpoint)
            machine.loading = state == .loading
            machine.connectionAttempt = presentation.isAttempting
            machine.offline = presentation.label == "Offline"
            machine.topInset = roots.isEmpty ? 0 : 12
            machine.path = label
            machine.children =
              state != .ready
              ? []
              : workspaceGroups.filter {
                let id = $0.workspace?.id ?? $0.children.first?.workspace?.id ?? ""
                return endpoint.isEmpty ? !id.contains("|") : id.hasPrefix(endpoint + "|")
              }
            items[key] = machine
            roots.append(machine)
          }
        }
        let desiredRoots = roots
        let desiredItems = activeItems
        let desiredChildren = Dictionary(
          uniqueKeysWithValues: desiredItems.map { ($0.key, $0.children) })
        let rowEntries: [(String, [String])] = desiredItems.map { rowSignature(for: $0) }
        let nextRowSignatures: [String: [String]] = Dictionary(uniqueKeysWithValues: rowEntries)
        let heightEntries: [(String, CGFloat)] = desiredItems.map { item -> (String, CGFloat) in
          let height: CGFloat =
            item.repositoryGroup
            ? 26
            : SidebarGeometry.rowHeight(
              hasBranch: !item.isCoordinator && item.workspace?.sidebarBranch != nil,
              isMachine: item.machine != nil)
          return (item.key, height + item.topInset)
        }
        let nextRowHeights: [String: CGFloat] = Dictionary(uniqueKeysWithValues: heightEntries)
        if initial {
          outline.reloadData()
        } else {
          // Restore the old model, then apply matching AppKit edits. reloadData()
          // discards every row and cannot animate a remote group appearing.
          roots = previousRoots
          for item in desiredItems { item.children = previousChildren[item.key] ?? [] }
          NSAnimationContext.runAnimationGroup { context in
            context.duration = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion ? 0 : 0.22
            context.timingFunction = CAMediaTimingFunction(controlPoints: 0.22, 1, 0.36, 1)
            outline.beginUpdates()
            reconcile(desiredRoots, children: desiredChildren, parent: nil, outline: outline)
            outline.endUpdates()
            for item in desiredItems
            where !item.children.isEmpty
              && (expanded.contains(item.key) || !previousKeys.contains(item.key)
                || previousChildren[item.key]?.isEmpty == true)
            { outline.animator().expandItem(item) }
          }
          verifyRows(in: outline, expanded: expanded)
          // Git metadata can change a row from one line to two after restart.
          // Resolve its new height before creating the replacement cell. Metadata
          // updates must not inherit the insertion/reordering animation above.
          NSAnimationContext.runAnimationGroup { context in
            context.duration = 0
            context.allowsImplicitAnimation = false
            let changed = desiredItems.filter {
              previousKeys.contains($0.key) && rowSignatures[$0.key] != nextRowSignatures[$0.key]
            }
            let resized = IndexSet(
              changed.compactMap { item -> Int? in
                let row = outline.row(forItem: item)
                return row >= 0 && rowHeights[item.key] != nextRowHeights[item.key] ? row : nil
              })
            if !resized.isEmpty { outline.noteHeightOfRows(withIndexesChanged: resized) }
            for item in changed { outline.reloadItem(item) }
          }
        }
        if initial {
          for item in desiredItems where !item.children.isEmpty { outline.expandItem(item) }
        }
        rowSignatures = nextRowSignatures
        rowHeights = nextRowHeights
        for row in 0..<outline.numberOfRows {
          if let view = outline.rowView(atRow: row, makeIfNecessary: false) as? WorkspaceRow,
            let item = outline.item(atRow: row) as? Item
          {
            configure(view, for: item)
            let cell = outline.view(atColumn: 0, row: row, makeIfNecessary: false) as? WorkspaceCell
            cell?.setLive(isLive(item))
            view.needsDisplay = true
          }
        }
      }
      let currentTints = store.workspaceTints
      if lastTints != currentTints {
        for index in 0..<outline.numberOfRows {
          guard let row = outline.rowView(atRow: index, makeIfNecessary: false) as? WorkspaceRow,
            let item = row.item
          else { continue }
          let own = item.tintID ?? ""
          let root = row.group?.workspace?.id ?? ""
          guard
            lastTints[own] != currentTints[own]
              || lastTints[root] != currentTints[root]
          else { continue }
          if row.window != nil && !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
            row.wantsLayer = true
            let fade = CATransition()
            fade.type = .fade
            fade.duration = 0.20
            fade.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
            row.layer?.add(fade, forKey: "workspaceTint")
          }
          configure(row, for: item)
          let cell = outline.view(atColumn: 0, row: index, makeIfNecessary: false) as? WorkspaceCell
          cell?.updateTint(store.tint(for: own) ?? store.tint(for: root))
          row.needsDisplay = true
        }
        lastTints = currentTints
      }
      let selectionKey =
        store.selected.isEmpty
        ? "machine:" + store.currentEndpoint : "\(store.selected):\(store.surface)"
      if lastSelected != selectionKey {
        if let selectedItem = items.values.first(where: {
          $0.workspace?.id == store.selected && !store.selected.isEmpty
            && $0.isCoordinator == (store.surface == .coordinator)
        }) {
          var child = selectedItem
          while let parent = self.parent(of: child) {
            outline.expandItem(parent)
            child = parent
          }
          if store.workspaceCreations[store.selected] != nil {
            let row = outline.row(forItem: selectedItem)
            if row >= 0 { outline.scrollRowToVisible(row) }
          }
        }
        lastSelected = selectionKey
      }
      if let row = (0..<outline.numberOfRows).first(where: {
        guard let item = outline.item(atRow: $0) as? Item else { return false }
        return !store.selected.isEmpty && item.workspace?.id == store.selected
          && item.isCoordinator == (store.surface == .coordinator)
      }) {
        if store.surface == .coordinator {
          selection.removeAll()
          outline.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
        } else {
          if !selection.contains(store.selected) { selection = [store.selected] }
          applySelection(outline)
        }
      } else {
        selection.removeAll()
        outline.deselectAll(nil)
      }
    }
    private func visibleWorkspaces(_ outline: NSOutlineView) -> [(Int, String)] {
      (0..<outline.numberOfRows).compactMap { row in
        guard let item = outline.item(atRow: row) as? Item, !item.isCoordinator,
          let workspace = item.workspace, isLive(item) || workspace.id == store.selected
        else { return nil }
        return (row, workspace.id)
      }
    }

    private func applySelection(_ outline: NSOutlineView) {
      let visible = visibleWorkspaces(outline).filter { selection.contains($0.1) }
      selection = Set(visible.map { $0.1 })
      outline.selectRowIndexes(IndexSet(visible.map { $0.0 }), byExtendingSelection: false)
    }

    func extendSelection(_ id: String, range: Bool, in outline: NSOutlineView) {
      let visible = visibleWorkspaces(outline).map { $0.1 }
      guard let target = visible.firstIndex(of: id) else { return }
      if store.surface == .terminals, let anchor = visible.firstIndex(of: store.selected) {
        if range {
          selection = Set(visible[min(anchor, target)...max(anchor, target)])
        } else {
          selection.insert(store.selected)
          if selection.contains(id) {
            guard selection.count > 1 else { return }
            selection.remove(id)
          } else {
            selection.insert(id)
          }
        }
      } else {
        selection = [id]
      }
      updating = true
      defer { updating = false }
      applySelection(outline)
      if store.surface != .terminals || !selection.contains(store.selected),
        let next = visible.first(where: selection.contains)
      {
        store.select(next)
      }
    }

    /// Only reload a branch if the native outline lost track of an item during
    /// a sequence of animated updates. Selection is reapplied by update(_:).
    private func verifyRows(in outline: NSOutlineView, expanded: Set<String>) {
      var index = 0
      var damaged: [Item] = []
      func visit(_ children: [Item]) -> Bool {
        for child in children {
          guard index < outline.numberOfRows, outline.item(atRow: index) as? Item === child else {
            return false
          }
          index += 1
          if outline.isItemExpanded(child) {
            damaged.append(child)
            if !visit(child.children) { return false }
            damaged.removeLast()
          }
        }
        return true
      }
      guard !visit(roots) || index != outline.numberOfRows else { return }
      let origin = outline.visibleRect.origin
      if let branch = damaged.last {
        outline.reloadItem(branch, reloadChildren: true)
      } else {
        outline.reloadData()
      }
      for item in activeItems where expanded.contains(item.key) && !item.children.isEmpty {
        outline.expandItem(item)
      }
      outline.scroll(origin)
    }

    private func reconcile(
      _ desired: [Item], children: [String: [Item]], parent: Item?, outline: NSOutlineView
    ) {
      var current = parent?.children ?? roots
      for edit in SidebarEdit.between(current.map(\.key), desired.map(\.key)) {
        switch edit {
        case .remove(let index):
          current.remove(at: index)
        case .insert(let index):
          current.insert(desired[index], at: index)
        case .move(let from, let to):
          current.insert(current.remove(at: from), at: to)
        }
        if let parent { parent.children = current } else { roots = current }
        switch edit {
        case .remove(let index):
          outline.removeItems(
            at: IndexSet(integer: index), inParent: parent, withAnimation: [.effectFade, .slideUp])
        case .insert(let index):
          outline.insertItems(
            at: IndexSet(integer: index), inParent: parent,
            withAnimation: [.effectFade, .slideDown])
        case .move(let from, let to):
          // Unlike the drag preview, these edits already include the Coordinator row.
          outline.moveItem(at: from, inParent: parent, to: to, inParent: parent)
        }
      }
      for item in desired {
        reconcile(children[item.key] ?? [], children: children, parent: item, outline: outline)
      }
    }
    func outlineView(_ outlineView: NSOutlineView, numberOfChildrenOfItem item: Any?) -> Int {
      (item as? Item)?.children.count ?? roots.count
    }
    func outlineView(_ outlineView: NSOutlineView, child index: Int, ofItem item: Any?) -> Any {
      (item as? Item)?.children[index] ?? roots[index]
    }
    func outlineView(_ outlineView: NSOutlineView, isItemExpandable item: Any) -> Bool {
      let item = item as! Item
      return !item.loading && !item.children.isEmpty
    }
    func outlineView(_ outlineView: NSOutlineView, shouldSelectItem item: Any) -> Bool {
      guard let item = item as? Item else { return false }
      return item.workspace != nil && isLive(item)
    }
    func outlineView(_ outlineView: NSOutlineView, heightOfRowByItem item: Any) -> CGFloat {
      let item = item as! Item
      return
        (item.repositoryGroup
        ? 26
        : SidebarGeometry.rowHeight(
          hasBranch: !item.isCoordinator && item.workspace?.sidebarBranch != nil,
          isMachine: item.machine != nil))
        + item.topInset
    }
    func outlineView(_ outlineView: NSOutlineView, rowViewForItem item: Any) -> NSTableRowView? {
      let row = WorkspaceRow()
      let item = item as! Item
      configure(row, for: item)
      return row
    }
    func rowOwner(of item: Item) -> Item? {
      var owner = item.machine == nil ? item : nil
      while let ancestor = owner.flatMap({ self.parent(of: $0) }), ancestor.machine == nil {
        owner = ancestor
      }
      return owner
    }
    private func configure(_ row: WorkspaceRow, for item: Item) {
      let parent = parent(of: item)
      var root: Item? = item.machine == nil ? item : nil
      while let ancestor = root.flatMap({ self.parent(of: $0) }), ancestor.machine == nil {
        root = ancestor
      }
      row.group = root
      row.treeParent = parent?.machine == nil ? parent : nil
      row.item = item
      row.loading = item.connectionAttempt
      let activity = status(for: item)
      let removal = item.workspace.flatMap { store.workspaceRemovals[$0.id] }
      row.status = item.workspace != nil ? activity : ""
      let tip =
        item.machine == nil
        ? "\(item.displayName) — \(activity == "unknown" ? "No reported activity" : activity)" : nil
      row.live = isLive(item)
      row.toolTip = row.live ? (removal?.action.label ?? tip) : nil
      row.groupTint = store.tint(for: row.group?.workspace?.id)
      row.tint = parent == nil || parent?.machine != nil ? nil : store.tint(for: item.tintID)
    }
    func outlineView(_ outlineView: NSOutlineView, viewFor tableColumn: NSTableColumn?, item: Any)
      -> NSView?
    {
      let item = item as! Item
      let w = item.workspace
      let parent = parent(of: item)
      let cell = WorkspaceCell(
        name: item.displayName, branch: item.isCoordinator ? nil : w?.sidebarBranch,
        tint: store.tint(for: item.tintID) ?? store.tint(for: rowOwner(of: item)?.workspace?.id),
        symbol: item.isCoordinator
          ? "person.2"
          : item.machine != nil
            ? "desktopcomputer"
            : (item.repositoryGroup || parent == nil || parent?.machine != nil
              ? "folder" : "arrow.triangle.branch"),
        diff: item.isCoordinator ? nil : w.flatMap { store.gitSummaries[$0.id] },
        loadingLabel: iconLoadingLabel(for: item),
        leadingInset: parent != nil && parent?.machine == nil
          ? SidebarGeometry.worktreeIconInset : 0,
        detail: item.machineLabel,
        image: item.isCoordinator
          ? CoordinatorMark.image
          : workspaceProvider(item).flatMap(AgentBrand.image)
            ?? item.machine.flatMap { MachineIcon.image(for: store.remoteOS($0)) })
      if let w, !item.isCoordinator {
        cell.showChanges = { [weak store] in
          store?.workspaceChanges = WorkspaceChanges(id: w.id, name: w.name)
        }
      }
      cell.nameField.textColor =
        item.workspace == nil ? .secondaryLabelColor : store.theme.foreground
      cell.setLive(isLive(item))
      return cell
    }
    func isLive(_ item: Item) -> Bool {
      guard item.machine == nil, let owner = item.workspace ?? item.children.first?.workspace
      else { return true }
      let endpoint = WorkspaceSelection.endpoint(of: owner.id)
      return endpoint.isEmpty
        || (store.remoteConnectionState(endpoint) == .connected
          && !store.serverBusy.contains(endpoint))
    }
    func status(for item: Item) -> String {
      if let endpoint = item.machine {
        return endpoint.isEmpty || store.remoteMessages[endpoint] == "Connected"
          ? "done" : "stopped"
      }
      if item.isCoordinator {
        return item.workspace?.coordinator.flatMap { store.panes[$0.pane] }?.activityStatus.rawValue
          ?? "unknown"
      }
      return item.workspace.map { store.activityStatus(for: $0).rawValue } ?? "unknown"
    }
    func outlineViewSelectionDidChange(_ notification: Notification) {
      guard !updating, let outline = notification.object as? NSOutlineView,
        let item = outline.item(atRow: outline.selectedRow) as? Item, isLive(item)
      else { return }
      if let preview = store.uiDebug {
        preview.select(item)
        return
      }
      guard item.machine == nil else { return }
      selection = Set(
        visibleWorkspaces(outline).filter {
          outline.selectedRowIndexes.contains($0.0)
        }.map { $0.1 })
      if let w = item.workspace {
        store.select(w.id, surface: item.isCoordinator ? .coordinator : .terminals)
      } else {
        store.openCheckout(item.path)
      }
    }
    func dragSession(_ source: Item, grabY: CGFloat, outline: NSOutlineView) -> ReorderSession? {
      guard source.workspace != nil, !source.isCoordinator, isLive(source),
        store.workspaceCreations.isEmpty,
        store.workspaceRemovals.isEmpty
      else {
        return nil
      }
      let parent = parent(of: source)
      let siblings = (parent?.children ?? roots).filter { !$0.isCoordinator }
      guard let index = siblings.firstIndex(where: { $0 === source }) else { return nil }
      let centers = siblings.map { item -> CGFloat in
        var rect = outline.rect(ofRow: outline.row(forItem: item))
        if parent == nil || parent?.machine != nil, outline.isItemExpanded(item),
          let last = item.children.last
        {
          let lastRow = outline.row(forItem: last)
          if lastRow >= 0 { rect = rect.union(outline.rect(ofRow: lastRow)) }
        }
        return rect.midY
      }
      return ReorderSession(centers: centers, source: index, grabPosition: grabY)
    }
    func previewMove(_ source: Item, to: Int, outline: NSOutlineView) {
      let parent = parent(of: source)
      let siblings = (parent?.children ?? roots).filter { !$0.isCoordinator }
      guard siblings.indices.contains(to),
        let from = siblings.firstIndex(where: { $0 === source }), from != to
      else { return }
      updating = true
      NSAnimationContext.runAnimationGroup { context in
        context.duration = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion ? 0 : 0.22
        context.timingFunction = CAMediaTimingFunction(controlPoints: 0.22, 1, 0.36, 1)
        outline.beginUpdates()
        if let parent {
          let item = parent.children.remove(
            at: parent.children.firstIndex(where: { $0 === source })!)
          parent.children.insert(item, at: to + parent.children.filter(\.isCoordinator).count)
        } else {
          let item = roots.remove(at: from)
          roots.insert(item, at: to)
        }
        let offset = parent?.children.filter(\.isCoordinator).count ?? 0
        outline.moveItem(at: from + offset, inParent: parent, to: to + offset, inParent: parent)
        outline.endUpdates()
      }
      updating = false
    }
    func finishMove(commit: Bool, source: Item?, outline: WorkspaceOutline) {
      let ids = activeItems.filter { !$0.isCoordinator }.compactMap { $0.workspace?.id }
      guard commit, let drag = outline.drag, let sourceID = source?.workspace?.id
      else {
        store.reorderingWorkspaces = false
        store.workspaceOrderGeneration &+= 1
        outline.drag?.restore(in: store)
        signature = "<cancelled-drag>"
        update(outline)
        return
      }
      let original = store.projectedWorkspaces
      let order = ids + original.map(\.id).filter { !ids.contains($0) }
      let endpoint = WorkspaceSelection.endpoint(of: sourceID)
      let ordered = order.filter { WorkspaceSelection.endpoint(of: $0) == endpoint }
      store.reorderingWorkspaces = false
      store.workspaceOrderGeneration &+= 1
      signature = "<moved>"
      // Flattening a grouped sidebar can change server order even without a move.
      if outline.reorderSession?.moved == false
        || ordered == original.map(\.id).filter({ WorkspaceSelection.endpoint(of: $0) == endpoint })
      {
        update(outline)
        return
      }
      let accepted = store.submitLayout(
        ["ReorderWorkspaces": ["workspaces": ordered]], endpoint: endpoint, drag: drag,
        preview: { layout in
          let current = layout.filter { WorkspaceSelection.endpoint(of: $0.id) == endpoint }
          guard Set(current.map(\.id)) == Set(ordered) else { return false }
          let byID = Dictionary(uniqueKeysWithValues: current.map { ($0.id, $0) })
          var reordered = ordered.compactMap { byID[$0] }.makeIterator()
          for index in layout.indices
          where
            WorkspaceSelection.endpoint(of: layout[index].id) == endpoint
          {
            if let workspace = reordered.next() { layout[index] = workspace }
          }
          return true
        })
      if !accepted {
        drag.restore(in: store)
        update(outline)
      }
    }
    func beginRename(_ item: Item, outline: NSOutlineView) {
      guard editing == nil, !item.isCoordinator, isLive(item), let workspace = item.workspace,
        !store.isWorkspacePending(workspace.id)
      else { return }
      let row = outline.row(forItem: item)
      guard row >= 0,
        let cell = outline.view(atColumn: 0, row: row, makeIfNecessary: true) as? WorkspaceCell
      else { return }
      editing = workspace.id
      store.editingWorkspace = workspace.id
      let nameRect = cell.nameField.convert(cell.nameField.bounds, to: outline)
      let editor = InlineNameEditor(
        frame: NSRect(
          x: nameRect.minX - 2, y: nameRect.minY - 5,
          width: max(40, outline.frameOfCell(atColumn: 0, row: row).maxX - nameRect.minX),
          height: nameRect.height + 6))
      editor.focusRingType = .none
      editor.autoresizingMask = [.width]
      editor.theme = store.theme
      editor.setAccessibilityLabel("Workspace name")
      editor.stringValue = workspace.name
      // Preserve the stack's layout and branch label while hiding the old name.
      cell.titleRow.alphaValue = 0
      editor.completion = { [weak self, weak outline, weak editor, weak cell] value in
        guard let self, let outline else { return }
        if let value {
          self.store.rename(workspace.id, to: value)
          cell?.nameField.stringValue =
            self.store.projectedWorkspaces.first(where: { $0.id == workspace.id })?.name
            ?? workspace.name
        }
        cell?.titleRow.alphaValue = 1
        editor?.removeFromSuperview()
        self.editing = nil
        self.store.editingWorkspace = nil
        self.signature = "<rename-finished>"
        self.update(outline)
        self.store.focusTerminal()
      }
      // InlineNameEditor activates itself once it joins the window.
      outline.addSubview(editor)
    }
    func menu(_ item: Item?) -> NSMenu {
      let menu = NSMenu()
      menu.allowsContextMenuPlugIns = false
      menu.autoenablesItems = false
      func entry(
        _ title: String, preview: @escaping (UIDebugControls) -> Void,
        _ live: @escaping () -> Void
      ) -> NSMenuItem {
        SidebarMenuItem(title: title) { [weak self] in
          guard let self else { return }
          if self.store.isUIPreview {
            if let controls = self.store.uiDebug { preview(controls) }
            return
          }
          live()
        }
      }
      guard let item else {
        menu.addItem(
          entry("New Workspace", preview: { $0.present(.workspace) }) { self.store.newWorkspace() })
        menu.addItem(
          entry("Open Workspace…", preview: { $0.present(.folder) }) { self.store.openFolder() })
        return menu
      }
      if let endpoint = item.machine {
        let create = entry(
          "New Workspace", preview: { $0.present(.workspace) },
          { self.store.beginCreation(.new, endpoint: endpoint) })
        let state = store.machineActions(endpoint)
        create.isEnabled = state.connected && !state.busy
        menu.addItem(create)
        return menu
      }
      guard let w = item.workspace, isLive(item) else { return menu }
      if !store.isUIPreview, !item.isCoordinator, selection.count > 1, selection.contains(w.id),
        let outline
      {
        let ids = visibleWorkspaces(outline).map { $0.1 }.filter(selection.contains)
        if ids.count == selection.count { store.addBatchItems(to: menu, ids: ids) }
        return menu
      }
      guard !store.isWorkspacePending(w.id) else { return menu }
      if item.isCoordinator {
        if let pane = w.coordinator?.pane {
          let resume = entry(
            "Resume", preview: { $0.options.status = "Working" }, { self.store.restartPane(pane) })
          resume.isEnabled =
            store.panes[pane].map {
              $0.needsResume && store.resumeState(for: $0)?.canResume == true
            } ?? false
          menu.addItem(resume)
          if let id = item.tintID { menu.addItem(store.tintEntry(for: .sidebar(id))) }
          menu.addItem(.separator())
          menu.addItem(
            entry("Close Coordinator", preview: { $0.present(.closeCoordinator) }) {
              self.store.close(pane)
            })
        }
        return menu
      }
      menu.addItem(
        SidebarMenuItem(title: "Rename") { [weak self] in
          guard let self, let outline = self.outline else { return }
          DispatchQueue.main.async { self.beginRename(item, outline: outline) }
        })
      let coordinator = NSMenuItem(title: "Add Coordinator", action: nil, keyEquivalent: "")
      let choices = NSMenu()
      choices.autoenablesItems = false
      let endpoint = WorkspaceSelection.endpoint(of: w.id)
      for provider in ["claude", "codex"]
      where store.config?.enabledAgents.contains(provider) != false {
        let choice = entry(
          AgentBrand.name(provider),
          preview: {
            $0.options.coordinator = true
            $0.options.select("Coordinator")
            $0.options.agent = AgentBrand.name(provider)
          },
          { self.store.addCoordinator(w.id, provider: provider) }
        )
        choice.image = AgentBrand.image(provider)
        // The menu can open before the first host poll. Until detection
        // finishes, let the selected machine check the provider at launch.
        if let detected = store.availableAgents[endpoint], !detected.contains(provider) {
          choice.isEnabled = false
          choice.toolTip = "Not detected on this machine"
        }
        choices.addItem(choice)
      }
      coordinator.isEnabled =
        store.capabilitiesByEndpoint[WorkspaceSelection.endpoint(of: w.id)]?.contains(
          "coordination_v1") == true && !w.hasCoordinator
        && !store.startingCoordinators.contains(w.id) && choices.items.contains(where: \.isEnabled)
      if coordinator.isEnabled { coordinator.submenu = choices }
      menu.addItem(coordinator)
      menu.addItem(store.tintEntry(for: .sidebar(w.id)))
      if w.activeRepository != nil {
        let reason = store.worktreeReason(w)
        let create = entry(
          "New Worktree…", preview: { $0.present(.worktree) },
          {
            self.store.select(w.id)
            self.store.execute("new_worktree")
          })
        create.isEnabled = reason == nil && !store.busy
        create.toolTip = reason
        menu.addItem(create)
        if let reason {
          let explanation = NSMenuItem(title: reason, action: nil, keyEquivalent: "")
          explanation.isEnabled = false
          explanation.indentationLevel = 1
          menu.addItem(explanation)
        }
        let open = entry(
          "Open Worktree…", preview: { $0.present(.openTree) },
          {
            self.store.select(w.id)
            self.store.openWorktree()
          })
        open.isEnabled =
          store.capabilitiesByEndpoint[WorkspaceSelection.endpoint(of: w.id)]?.contains(
            "workspace_containers") == true && !store.busy
        menu.addItem(open)
      }
      if w.linkedCheckout
        && store.capabilitiesByEndpoint[endpoint]?.contains("worktree_regroup") == true
      {
        menu.addItem(.separator())
        menu.addItem(
          entry("Move to Workspace…", preview: { $0.present(.move, workspace: w) }) {
            self.store.regrouping = WorktreeMove(w, workspaces: self.store.workspaces)
          })
        if w.parent != nil {
          menu.addItem(
            entry(
              "Convert to Workspace", preview: { $0.options.regroup(w.id, children: [], into: nil) }
            ) {
              self.store.regroup(WorktreeMove(w, workspaces: self.store.workspaces), into: nil)
            })
        }
      }
      let root = parent(of: item) == nil || parent(of: item)?.machine != nil
      menu.addItem(.separator())
      menu.addItem(
        entry(
          "Close Workspace",
          preview: {
            $0.present(root ? .closeGroup : .closeWorkspace, workspace: w)
          }
        ) { self.store.closeWorkspace(w, group: root) })
      if !root && store.config?.allowWorkspaceDeletion != false {
        menu.addItem(
          entry("Delete Checkout…", preview: { $0.present(.delete, workspace: w) }) {
            self.store.removeWorktree(w)
          })
      }
      return menu
    }
  }
}
final class WorkspaceOutline: NSOutlineView {
  weak var coordinator: WorkspaceSidebar.Coordinator?
  var drag: LayoutDrag?
  var dragOrigin: NSEvent?

  func dropWorkspace(at row: Int, source: String) -> Workspace? {
    guard row >= 0, row < numberOfRows, let store = coordinator?.store,
      let item = item(atRow: row) as? WorkspaceSidebar.Item, !item.isCoordinator,
      let id = item.workspace?.id, !store.isWorkspacePending(id),
      WorkspaceSelection.endpoint(of: source) == WorkspaceSelection.endpoint(of: id)
    else { return nil }
    return store.projectedWorkspaces.first { $0.id == id }
  }

  var draggedItem: WorkspaceSidebar.Item?
  var isReordering = false
  var reorderSession: ReorderSession?
  // Overlay scrollers intercept mouse events outside their visible thumb. Keep
  // the entire disclosure target to their left, even while the scroller is hidden.
  static let scrollerGutter = max(
    NSScroller.scrollerWidth(for: .regular, scrollerStyle: .legacy),
    NSScroller.scrollerWidth(for: .regular, scrollerStyle: .overlay))
  static let disclosureWidth: CGFloat = 28

  override func frameOfCell(atColumn column: Int, row: Int) -> NSRect {
    var frame = super.frameOfCell(atColumn: column, row: row)
    let inset = (item(atRow: row) as? WorkspaceSidebar.Item)?.topInset ?? 0
    frame.origin.y += inset
    frame.size.height = max(0, frame.height - inset)
    if (item(atRow: row) as? WorkspaceSidebar.Item)?.machine != nil {
      frame.origin.x = visibleRect.minX + SidebarGeometry.machineLeading
    } else {
      frame.origin.x += SidebarGeometry.workspaceContentInset
      // Machine headings group the list without adding workspace indentation.
      if coordinator?.roots.contains(where: { $0.machine != nil }) == true {
        frame.origin.x -= indentationPerLevel
      }
    }
    let trailing: CGFloat =
      item(atRow: row).map { isExpandable($0) } == true
        || (item(atRow: row) as? WorkspaceSidebar.Item)?.loading == true
        || (item(atRow: row) as? WorkspaceSidebar.Item)?.connectionAttempt == true
      ? Self.disclosureWidth : 0
    let right = min(frame.maxX, visibleRect.maxX - Self.scrollerGutter - trailing)
    frame.size.width = max(0, right - frame.minX)
    return frame
  }
  override func frameOfOutlineCell(atRow row: Int) -> NSRect {
    guard row >= 0, row < numberOfRows, let entry = item(atRow: row), isExpandable(entry),
      (entry as? WorkspaceSidebar.Item)?.connectionAttempt != true
    else {
      return .zero
    }
    var frame = super.frameOfOutlineCell(atRow: row)
    frame.origin.x =
      visibleRect.maxX - Self.scrollerGutter - (Self.disclosureWidth + frame.width) / 2
    let inset = (item(atRow: row) as? WorkspaceSidebar.Item)?.topInset ?? 0
    frame.origin.y = rect(ofRow: row).midY + inset / 2 - frame.height / 2
    return frame
  }
  func disclosureHitRect(atRow row: Int) -> NSRect {
    let icon = frameOfOutlineCell(atRow: row)
    guard !icon.isEmpty else { return .zero }
    let size = Self.disclosureWidth
    return NSRect(x: icon.midX - size / 2, y: icon.midY - size / 2, width: size, height: size)
      .intersection(rect(ofRow: row)).intersection(visibleRect)
  }
  override func hitTest(_ point: NSPoint) -> NSView? {
    guard let hit = super.hitTest(point) else { return nil }
    let local = convert(point, from: superview)
    let row = row(at: local)
    if coordinator?.store.isUIPreview == true && coordinator?.editing == nil { return self }
    if row >= 0, disclosureHitRect(atRow: row).contains(local) { return self }
    return hit
  }
  override func selectRowIndexes(_ indexes: IndexSet, byExtendingSelection extend: Bool) {
    // Programmatic selection (including AppKit collapse handling) bypasses the
    // delegate. Keep group headings out here as well as in mouseDown.
    let selectable = IndexSet(
      indexes.filter {
        guard $0 >= 0, $0 < numberOfRows,
          let item = item(atRow: $0) as? WorkspaceSidebar.Item
        else { return false }
        return item.workspace != nil
          && (coordinator?.isLive(item) == true
            || item.workspace?.id == coordinator?.store.selected)
      })
    guard indexes.isEmpty || !selectable.isEmpty else { return }
    super.selectRowIndexes(selectable, byExtendingSelection: extend)
  }
  override func mouseDown(with event: NSEvent) {
    let point = convert(event.locationInWindow, from: nil)
    let row = self.row(at: point)
    guard row >= 0, let item = item(atRow: row) as? WorkspaceSidebar.Item else {
      // Empty-space clicks must not clear selection until the next store refresh.
      dragOrigin = nil
      draggedItem = nil
      reorderSession = nil
      return
    }
    guard coordinator?.editing == nil else {
      super.mouseDown(with: event)
      return
    }
    if isExpandable(item), disclosureHitRect(atRow: row).contains(point) {
      dragOrigin = nil
      draggedItem = nil
      reorderSession = nil
      NSAnimationContext.runAnimationGroup { context in
        context.duration = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion ? 0 : 0.22
        context.timingFunction = CAMediaTimingFunction(controlPoints: 0.22, 1, 0.36, 1)
        if isItemExpanded(item) {
          animator().collapseItem(item)
        } else {
          animator().expandItem(item)
        }
      }
      return
    }
    if item.workspace == nil {
      dragOrigin = nil
      draggedItem = nil
      reorderSession = nil
      return
    }
    guard coordinator?.isLive(item) == true else { return }
    if let preview = coordinator?.store.uiDebug {
      if event.clickCount == 2, !item.isCoordinator {
        coordinator?.beginRename(item, outline: self)
      } else {
        preview.select(item)
      }
      return
    }
    if !item.isCoordinator, let id = item.workspace?.id,
      !event.modifierFlags.intersection([.control, .command, .shift]).isEmpty
    {
      endDrag(commit: false)
      coordinator?.extendSelection(id, range: event.modifierFlags.contains(.shift), in: self)
      return
    }
    coordinator?.selection.removeAll()
    if !item.isCoordinator && event.clickCount == 2 {
      dragOrigin = nil
      draggedItem = nil
      coordinator?.beginRename(item, outline: self)
      return
    }
    reorderSession = nil
    if let store = coordinator?.store, let workspace = item.workspace {
      drag = LayoutDrag(store, id: workspace.id)
    }
    dragOrigin = item.isCoordinator ? nil : event
    draggedItem = item.isCoordinator ? nil : item
    if selectedRowIndexes == IndexSet(integer: row), let workspace = item.workspace {
      coordinator?.store.select(
        workspace.id, surface: item.isCoordinator ? .coordinator : .terminals)
    } else {
      selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
    }
  }
  private var escapeMonitor: Any?
  private weak var grabbedRow: WorkspaceRow?
  private var grabInset: CGFloat = 0
  override func viewWillMove(toWindow newWindow: NSWindow?) {
    if newWindow == nil { endDrag(commit: false) }
    super.viewWillMove(toWindow: newWindow)
  }
  @objc private func cancelDrag() { endDrag(commit: false) }
  override func mouseDragged(with event: NSEvent) {
    guard let coordinator, let origin = dragOrigin, let source = draggedItem else { return }
    if !isReordering {
      guard
        hypot(
          event.locationInWindow.x - origin.locationInWindow.x,
          event.locationInWindow.y - origin.locationInWindow.y) >= 4
      else { return }
      guard coordinator.store.canOrderWorkspaces else {
        coordinator.store.error =
          "Workspace reordering requires the updated daemon. Existing shells are still running."
        return
      }
      let startY = convert(origin.locationInWindow, from: nil).y
      let sourceRow = row(forItem: source)
      guard sourceRow >= 0 else { return }
      reorderSession = coordinator.dragSession(source, grabY: startY, outline: self)
      guard reorderSession != nil else { return }
      grabInset = startY - rect(ofRow: sourceRow).minY
      NSCursor.closedHand.push()
      coordinator.store.reorderingWorkspaces = true
      coordinator.store.workspaceOrderGeneration &+= 1
      isReordering = true
      drag?.recordPreview(in: coordinator.store)
      NotificationCenter.default.addObserver(
        self, selector: #selector(cancelDrag), name: NSWindow.didResignKeyNotification,
        object: window)
      escapeMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
        guard event.keyCode == 53 else { return event }
        self?.cancelDrag()
        return nil
      }
    }
    let y = convert(event.locationInWindow, from: nil).y
    if let destination = reorderSession?.destination(at: y) {
      coordinator.previewMove(source, to: destination, outline: self)
    }
    // A native move can replace the row view. Follow the item, never a row index.
    let index = row(forItem: source)
    guard index >= 0 else { return cancelDrag() }
    let row = rowView(atRow: index, makeIfNecessary: false) as? WorkspaceRow
    if grabbedRow !== row {
      grabbedRow?.releaseGrab()
      grabbedRow = row
    }
    row?.trackGrab(distance: y - rect(ofRow: index).minY - grabInset)
  }
  override func mouseUp(with event: NSEvent) {
    endDrag(commit: visibleRect.contains(convert(event.locationInWindow, from: nil)))
  }
  private func endDrag(commit: Bool) {
    if let escapeMonitor { NSEvent.removeMonitor(escapeMonitor) }
    escapeMonitor = nil
    if isReordering {
      isReordering = false
      NSCursor.pop()
      grabbedRow?.releaseGrab()
      grabbedRow = nil
      NotificationCenter.default.removeObserver(
        self, name: NSWindow.didResignKeyNotification, object: window)
      coordinator?.finishMove(commit: commit, source: draggedItem, outline: self)
    }
    drag = nil
    reorderSession = nil
    dragOrigin = nil
    draggedItem = nil
  }
  override func rightMouseDown(with event: NSEvent) {
    // AppKit can route Control-primary-click through the contextual event path.
    if event.buttonNumber == 0 && event.modifierFlags.contains(.control) {
      mouseDown(with: event)
      return
    }
    let row = row(at: convert(event.locationInWindow, from: nil))
    let item = row >= 0 ? item(atRow: row) as? WorkspaceSidebar.Item : nil
    guard let menu = coordinator?.menu(item), !menu.items.isEmpty else { return }
    JamContextMenu.show(menu, event: event, view: self, theme: coordinator?.store.theme ?? .saved)
  }
}
final class WorkspaceRow: NSTableRowView {
  var tint: NSColor?
  var groupTint: NSColor?
  weak var group: WorkspaceSidebar.Item?
  weak var treeParent: WorkspaceSidebar.Item?
  weak var item: WorkspaceSidebar.Item?
  private let activityIndicator = ActivityDotView()
  var live: Bool {
    get { activityIndicator.live }
    set { activityIndicator.live = newValue }
  }
  var status = "" {
    didSet {
      activityIndicator.isHidden = status.isEmpty
      activityIndicator.status = ActivityStatus(status)
    }
  }
  private let loadingSpinner = NSProgressIndicator()
  var loading = false {
    didSet {
      guard loading != oldValue else { return }
      if loading { loadingSpinner.startAnimation(nil) } else { loadingSpinner.stopAnimation(nil) }
      loadingSpinner.isHidden = !loading
    }
  }
  override init(frame frameRect: NSRect) {
    super.init(frame: frameRect)
    loadingSpinner.style = .spinning
    loadingSpinner.controlSize = .small
    loadingSpinner.isIndeterminate = true
    loadingSpinner.isDisplayedWhenStopped = false
    loadingSpinner.isHidden = true
    loadingSpinner.setAccessibilityLabel("Loading remote workspaces")
    addSubview(loadingSpinner)
    activityIndicator.isHidden = true
    addSubview(activityIndicator)
    addTrackingArea(
      NSTrackingArea(
        rect: .zero, options: [.inVisibleRect, .mouseEnteredAndExited, .activeInKeyWindow],
        owner: self))
  }
  private(set) var grabbed = false
  func trackGrab(distance: CGFloat) {
    if !grabbed {
      grabbed = true
      wantsLayer = true
      layer?.removeAnimation(forKey: "releaseGrab")
      needsDisplay = true
      fadeSidebar(to: 0.75, duration: 0.12)
    }
    guard let layer else { return }
    let offset =
      NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
      ? 0 : ReorderSession.resistedOffset(distance)
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    layer.setAffineTransform(CGAffineTransform(translationX: 0, y: offset))
    CATransaction.commit()
  }
  func releaseGrab() {
    guard grabbed else { return }
    grabbed = false
    needsDisplay = true
    fadeSidebar(to: 1, duration: 0.18)
    guard let layer else { return }
    let offset = layer.affineTransform().ty
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    layer.setAffineTransform(.identity)
    if offset != 0 && !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
      let settle = CABasicAnimation(keyPath: "transform.translation.y")
      settle.fromValue = offset
      settle.toValue = 0
      settle.duration = 0.18
      settle.timingFunction = CAMediaTimingFunction(controlPoints: 0.22, 1, 0.36, 1)
      layer.add(settle, forKey: "releaseGrab")
    }
    CATransaction.commit()
  }
  private var isMouseInside = false
  override func mouseEntered(with event: NSEvent) {
    guard item?.machine == nil else { return }
    isMouseInside = true
    if tint != nil { needsDisplay = true }
  }
  override func mouseExited(with event: NSEvent) {
    isMouseInside = false
    if tint != nil { needsDisplay = true }
  }
  required init?(coder: NSCoder) { fatalError("unsupported") }
  override func layout() {
    super.layout()
    let viewport = enclosingScrollView?.contentView
    let visible = viewport.map { convert($0.bounds, from: $0) } ?? bounds
    activityIndicator.frame = NSRect(
      x: visible.minX + SidebarGeometry.statusLeading + SidebarGeometry.statusSize / 2 - 5,
      y: bounds.midY - 5, width: 10, height: 10)
    loadingSpinner.frame = NSRect(
      x: visible.maxX - WorkspaceOutline.scrollerGutter - WorkspaceOutline.disclosureWidth / 2 - 7,
      y: bounds.midY + (item?.topInset ?? 0) / 2 - 7,
      width: 14, height: 14)
  }
  override var interiorBackgroundStyle: NSView.BackgroundStyle { .normal }
  private func fill(_ color: NSColor, opacity: CGFloat) {
    color.withAlphaComponent(opacity).setFill()
    let viewport = enclosingScrollView?.contentView
    let visible = viewport.map { convert($0.bounds, from: $0) } ?? bounds
    var leading: CGFloat = item?.machine != nil ? 4 : SidebarGeometry.workspaceHighlightLeading
    if let item, let group, item !== group,
      let outline = enclosingScrollView?.documentView as? WorkspaceOutline
    {
      let row = outline.row(forItem: item)
      if row >= 0 {
        // Pad the icon while keeping the connector outside the highlight.
        leading =
          convert(outline.frameOfCell(atColumn: 0, row: row), from: outline).minX
          + SidebarGeometry.worktreeIconInset - SidebarGeometry.selectionPadding
      }
    }
    let left = max(leading, max(bounds.minX, visible.minX) + 4)
    let right = min(bounds.maxX, visible.maxX) - 4
    guard right > left else { return }
    // AppKit clips each exposed band during scrolling. Keep the corners at the row's ends.
    // Keep adjacent highlights distinct without changing the row's hit area.
    let rect = NSRect(
      x: left, y: bounds.minY, width: right - left, height: max(0, bounds.height - 1))
    if grabbed {
      let path = NSBezierPath(roundedRect: rect.insetBy(dx: 0.5, dy: 0.5), xRadius: 7, yRadius: 7)
      color.withAlphaComponent(0.23).setFill()
      path.fill()
      color.withAlphaComponent(0.65).setStroke()
      path.stroke()
    } else {
      NSBezierPath(roundedRect: rect, xRadius: 7, yRadius: 7).fill()
    }
  }
  override func drawBackground(in dirtyRect: NSRect) {
    super.drawBackground(in: dirtyRect)
    if let groupTint, let group,
      let outline = enclosingScrollView?.documentView as? WorkspaceOutline
    {
      let first = outline.row(forItem: group)
      func lastVisible(_ node: WorkspaceSidebar.Item) -> Int {
        max(outline.row(forItem: node), node.children.map(lastVisible).max() ?? -1)
      }
      let last = lastVisible(group)
      if first >= 0 {
        let rect = outline.rect(ofRow: first).union(outline.rect(ofRow: max(first, last)))
        var local = convert(rect, from: outline)
        local.origin.x = SidebarGeometry.workspaceHighlightLeading
        local.size.width = bounds.width - SidebarGeometry.workspaceHighlightLeading - 4
        NSGraphicsContext.saveGraphicsState()
        bounds.clip()
        groupTint.withAlphaComponent(0.035).setFill()
        NSBezierPath(roundedRect: local.insetBy(dx: 0, dy: 1), xRadius: 7, yRadius: 7).fill()
        NSGraphicsContext.restoreGraphicsState()
      }
    }
    if !isSelected, let tint { fill(tint, opacity: isMouseInside ? 0.085 : 0.06) }
    if !isSelected { drawTree() }
  }
  private func drawTree() {
    if let outline = enclosingScrollView?.documentView as? WorkspaceOutline, let item {
      let tree = NSBezierPath()
      let myRow = outline.row(forItem: item)
      let cell = convert(outline.frameOfCell(atColumn: 0, row: myRow), from: outline)
      var child = item
      var ancestor = treeParent
      var direct = true
      while let parent = ancestor, parent.machine == nil {
        let row = outline.row(forItem: parent)
        let parentCell = convert(outline.frameOfCell(atColumn: 0, row: row), from: outline)
        let x = parentCell.minX + 6
        let last = parent.children.last === child
        if direct || !last {
          tree.move(to: NSPoint(x: x, y: bounds.minY - 2))
          tree.line(to: NSPoint(x: x, y: direct && last ? bounds.midY : bounds.maxY + 2))
        }
        if direct {
          tree.move(to: NSPoint(x: x, y: bounds.midY))
          tree.line(to: NSPoint(x: cell.minX - 4, y: bounds.midY))
        }
        direct = false
        child = parent
        ancestor = outline.coordinator?.parent(of: parent)
      }
      if item.machine == nil, outline.isItemExpanded(item), !item.children.isEmpty {
        let x = cell.minX + 6
        tree.move(to: NSPoint(x: x, y: bounds.midY + 11))
        tree.line(to: NSPoint(x: x, y: bounds.maxY + 2))
      }
      NSColor.secondaryLabelColor.withAlphaComponent(0.25).setStroke()
      tree.lineWidth = 1
      tree.stroke()
    }
  }
  override func drawSelection(in dirtyRect: NSRect) {
    let outline = enclosingScrollView?.documentView as? WorkspaceOutline
    fill(
      tint ?? groupTint ?? outline?.coordinator?.store.theme.accent ?? .controlAccentColor,
      opacity: tint == nil ? 0.10 : 0.12)
    drawTree()
  }
}
final class SidebarMenuItem: NSMenuItem {
  let callback: () -> Void
  init(title: String, action: @escaping () -> Void) {
    callback = action
    super.init(title: title, action: #selector(invoke), keyEquivalent: "")
    target = self
  }
  required init(coder: NSCoder) { fatalError("unsupported") }
  @objc func invoke() { callback() }
}

/// Hiding a scroller does not stop trackpad gestures from changing the clip's x offset.
final class WorkspaceClipView: NSClipView {
  override func constrainBoundsRect(_ proposedBounds: NSRect) -> NSRect {
    var result = super.constrainBoundsRect(proposedBounds)
    result.origin.x = 0
    return result
  }
}

final class WorkspaceScrollView: NSScrollView {
  private var scrollerTimer: Timer?

  override init(frame frameRect: NSRect) {
    super.init(frame: frameRect)
    hasVerticalScroller = true
    hasHorizontalScroller = false
    scrollerStyle = .overlay
    autohidesScrollers = true
    if scrollerStyle == .overlay { verticalScroller?.alphaValue = 0 }
  }
  required init?(coder: NSCoder) { fatalError("unsupported") }

  deinit {
    scrollerTimer?.invalidate()
  }

  var onColumnResize: ((CGFloat, CGFloat, CGFloat) -> Void)?
  private var measurementPending = false
  private weak var dividerLimit: NSLayoutConstraint?

  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    if window == nil {
      dividerLimit?.isActive = false
      dividerLimit = nil
    }
  }

  override func setFrameSize(_ newSize: NSSize) {
    super.setFrameSize(newSize)
    guard window != nil, onColumnResize != nil, !measurementPending else { return }
    measurementPending = true
    DispatchQueue.main.async { [weak self] in
      guard let self else { return }
      measurementPending = false
      guard window != nil else { return }
      var ancestor = superview
      while let view = ancestor {
        if let split = view as? NSSplitView, let column = split.arrangedSubviews.first,
          split.isVertical, isDescendant(of: column), !split.isSubviewCollapsed(column)
        {
          if dividerLimit?.firstItem !== column || dividerLimit?.secondItem !== split {
            dividerLimit?.isActive = false
            // Constrain the actual divider, including any chrome outside the SwiftUI content.
            let limit = column.widthAnchor.constraint(
              lessThanOrEqualTo: split.widthAnchor, constant: -SidebarGeometry.minimumDetailWidth)
            limit.priority = .init(999)
            limit.isActive = true
            dividerLimit = limit
          }
          let insets = column.safeAreaInsets
          onColumnResize?(column.frame.width, split.bounds.width, insets.left + insets.right)
          return
        }
        ancestor = view.superview
      }
    }
  }

  override func scrollWheel(with event: NSEvent) {
    if scrollerStyle == .overlay, event.scrollingDeltaY != 0,
      let documentView, documentView.frame.height > contentView.bounds.height
    {
      verticalScroller?.alphaValue = 1
      scrollerTimer?.invalidate()
      scrollerTimer = Timer.scheduledTimer(withTimeInterval: 0.75, repeats: false) {
        [weak self] _ in
        NSAnimationContext.runAnimationGroup { context in
          context.duration = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion ? 0 : 0.2
          self?.verticalScroller?.animator().alphaValue = 0
        }
      }
    }
    super.scrollWheel(with: event)
  }

  override func tile() {
    super.tile()
    // AppKit may choose a legacy scroller when the user requests Always.
    // Keep its native thumb and hit testing, but lay it over the clip view.
    if contentView.frame.width != bounds.width {
      var frame = contentView.frame
      frame.origin.x = bounds.minX
      frame.size.width = bounds.width
      contentView.frame = frame
    }
  }

  override func rightMouseDown(with event: NSEvent) {
    guard let outline = documentView as? WorkspaceOutline,
      let menu = outline.coordinator?.menu(nil)
    else { return }
    JamContextMenu.show(
      menu, event: event, view: self, theme: outline.coordinator?.store.theme ?? .saved)
  }
  override func layout() {
    super.layout()
    guard let outline = documentView as? NSOutlineView else { return }
    let width = contentView.bounds.width
    if outline.frame.width != width {
      outline.setFrameSize(NSSize(width: width, height: outline.frame.height))
    }
    if let column = outline.tableColumns.first, column.width != width { column.width = width }
    if contentView.bounds.origin.x != 0 {
      contentView.scroll(to: NSPoint(x: 0, y: contentView.bounds.origin.y))
    }
  }
}
