import AppKit
import SwiftUI
import WebKit

// Only the fixture host links this boundary. It has no daemon, provider or SSH implementation.
@_cdecl("design_reply")
func designReply(_ service: UnsafePointer<CChar>, _ request: UnsafePointer<CChar>)
  -> UnsafeMutablePointer<CChar>?
{
  let name = String(cString: service)
  let request = String(cString: request)
  let payload = try? JSONSerialization.jsonObject(
    with: Data(request.utf8), options: .fragmentsAllowed)
  let object = payload as? [String: Any]
  let key = object?.keys.first ?? (payload as? String) ?? request
  let replies = OfflineReplies.all
  let value: Any
  if name == "config", let template = object?["worktree_template"] as? String {
    value = ["path": template.replacingOccurrences(of: "{{repo}}", with: "jam")
      .replacingOccurrences(of: "{{worktree}}", with: "feature/login")]
  } else if let changes = object?["GitChanges"] as? [String: String] {
    if changes["path"] == nil {
      value = ["GitChanges": ["settings.swift", "src/editor.swift", "src/window.swift"]]
    } else {
      let path = URL(fileURLWithPath: ProcessInfo.processInfo.environment["DESIGN_FIXTURES"]!)
      let settings = try! Data(contentsOf: path.appendingPathComponent("settings.swift"))
      value = [
        "GitComparison": [
          "original": Data("let refreshSeconds = 10\n".utf8).base64EncodedString(),
          "working": settings.base64EncodedString(),
        ]
      ]
    }
  } else {
    value = replies[name + "." + key] ?? replies[name] ?? ["error": "Unavailable in the offline fixture"]
  }
  guard let data = try? JSONSerialization.data(withJSONObject: value) else { return nil }
  return strdup(String(decoding: data, as: UTF8.self))
}
private enum OfflineReplies {
  static let all: [String: Any] = {
    let path = URL(fileURLWithPath: ProcessInfo.processInfo.environment["DESIGN_FIXTURES"]!)
    let data = try! Data(contentsOf: path.appendingPathComponent("services.json"))
    var replies = try! JSONSerialization.jsonObject(with: data) as! [String: Any]
    var features = replies["request.Capabilities"] as! [String: [String]]
    features["Capabilities", default: []] += ["file_preview", "file_preview_git"]
    replies["request.Capabilities"] = features
    return replies
  }()
}

@MainActor enum DesignFixtures {
  static var referenceConfig: JamConfig {
    var config = JamConfig.defaults
    config.bindings = OfflineReplies.all["bindings"] as? [String: [String]] ?? [:]
    if DesignCapture.scene.actions.contains("preview-javascript") || DesignCapture.value("settings-notice") != nil {
      config.htmlPreviewJavaScript = true
    }
    return config
  }

  static func apply(_ action: String, store s: Store, window: NSWindow) async throws {
    let parts = action.split(separator: " ", maxSplits: 1).map(String.init)
    let arg = parts.count == 2 ? parts[1] : ""
    let first = "preview-a"
    let remote = s.remotes.first?.id ?? ""
    switch parts.first {
    case "popover", "reset-confirm", "warning-details", "hover", "preview-javascript", "settings-notice":
      break  // Initial state of the tagged view.
    case "creation":
      var item = WorkspaceCreation(
        endpoint: "", previous: s.selected, action: .new, name: "Atlas", path: "~/Projects/atlas")
      if arg == "error" {
        item.failure = "Could not open the checkout."
        item.canResubmit = true
      }
      s.workspaceCreations[item.id] = item
      s.select(item.id)
    case "pane-drag":
      s.canMovePanes = true
      try await Task.sleep(for: .milliseconds(300))
      func mouse(_ type: NSEvent.EventType, _ x: CGFloat, _ y: CGFloat) -> NSEvent {
        NSEvent.mouseEvent(
          with: type, location: CGPoint(x: x, y: y), modifierFlags: [], timestamp: 0,
          windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1,
          pressure: 1)!
      }
      let drag = s.paneDragController
      drag.begin(pane: first, event: mouse(.leftMouseDown, 380, 690), window: window)
      _ = drag.handle(mouse(.leftMouseDragged, 850, 390))
      try await Task.sleep(for: .milliseconds(320))
      _ = drag.handle(mouse(.leftMouseDragged, 950, 390))
      guard drag.started, drag.ghost?.superview != nil, drag.overlay?.isHidden == false else {
        throw DesignError("Pane drag did not start")
      }
    case "tab-drag":
      try await Task.sleep(for: .milliseconds(300))
      func chip(named title: String) -> TabDragView? {
        for item in window.toolbar?.visibleItems ?? [] {
          if let tab = DesignCapture.view(TabDragView.self, in: item.view, matching: {
            $0.label.stringValue == title
          }) { return tab }
        }
        return nil
      }
      guard let tab = chip(named: "Development"), let neighbor = chip(named: "Terminal 2") else {
        throw DesignError("Missing tab drag source or destination")
      }
      let targetX = neighbor.convert(neighbor.bounds, to: nil).midX + 8
      s.canMoveTabs = true
      let rect = tab.convert(tab.bounds, to: nil)
      func mouse(_ type: NSEvent.EventType, _ x: CGFloat, _ y: CGFloat) -> NSEvent {
        NSEvent.mouseEvent(
          with: type, location: CGPoint(x: x, y: y), modifierFlags: [], timestamp: 0,
          windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1,
          pressure: 1)!
      }
      tab.mouseDown(with: mouse(.leftMouseDown, rect.midX, rect.midY))
      tab.mouseDragged(with: mouse(.leftMouseDragged, targetX, rect.midY - 80))
      guard tab.ghost?.superview != nil else { throw DesignError("Tab drag did not start") }
    case "menu":
      try await Task.sleep(for: .milliseconds(300))
      try DesignCapture.menu(arg, store: s, window: window)
    case "submenu":
      guard let menu = JamContextMenu.active else { throw DesignError("No parent menu") }
      try menu.designSubmenu(arg)
    case "tint": s.localWorkspaceTints["jam"] = arg
    case "coordinator-available":
      s.workspaces[0].coordinator = nil
      s.capabilitiesByEndpoint["", default: []].insert("coordination_v1")
      s.availableAgents[""] = ["claude", "codex"]
    case "debug": s.showUIDebug = true
    case "settings":
      s.config = referenceConfig
      s.showSettings = true
    case "filter-dialogs", "collapse-panel", "scroll-panel": break  // Initial debug panel state.
    case "integrations": s.showAgentIntegrations = true
    case "palette":
      // This snapshot exercises opening a checkout while creation is unavailable.
      let repo = s.workspaces[0].path
      s.workspaces[0].context = RepositoryContext(
        path: repo, mainPath: repo, checkoutPath: repo, ready: true,
        repository: repo + "/.git", branch: "main", createDisabledReason: "Repository is read-only")
      s.config = referenceConfig
      s.showPalette = true
    case "layout":
      switch arg {
      case "empty":
        s.workspaces = []
        s.panes = [:]
        s.remotes = []
        s.agentUsage = [:]
      case "no-terminals": s.select("notes")
      case "single": s.workspaces[0].tabs[0].root = .leaf(first)
      case "stack":
        s.workspaces[0].tabs[0].root = .split(true, 0.5, .leaf(first), .leaf("preview-b"))
      case "mixed":
        s.panes["preview-c"] = Pane(
          id: "preview-c", title: "Tests", cwd: "jam", status: "idle", exited: false)
        s.workspaces[0].tabs[0].root = .split(
          false, 0.55, .leaf(first), .split(true, 0.5, .leaf("preview-b"), .leaf("preview-c")))
      default: throw DesignError("Unknown layout \(arg)")
      }
    case "tabs":
      for n in 1...(Int(arg) ?? 2) {
        s.workspaces[0].tabs.append(Tab(id: "tab-\(n)", name: "Terminal \(n)", root: .leaf(first)))
      }
    case "rename-tab": s.editingTab = "main"
    case "rename-workspace":
      guard let outline = DesignCapture.view(WorkspaceOutline.self, in: window.contentView),
        let co = outline.coordinator,
        let item = co.items.values.first(where: { $0.workspace?.id == "jam" && !$0.isCoordinator })
      else { throw DesignError("Workspace row unavailable") }
      co.beginRename(item, outline: outline)
    case "coordinator": s.select("jam", surface: .coordinator)
    case "recovery":
      s.coordinatorRecovery = CoordinatorRecovery(
        id: "jam", pane: "preview-coordinator", endpoint: "", provider: "claude")
    case "changes":
      s.workspaceChanges = WorkspaceChanges(id: "jam", name: "jam")
    case "git":
      s.gitSummaries["worktree"] = GitSummary(added: 142, removed: 28, review: nil)
      s.gitSummaries["jam"] = GitSummary(
        added: 142, removed: 28,
        review: ReviewRequest(
          provider: "github",
          number: 42, url: "https://github.com/example/atlas/pull/42", title: "Terminal navigation",
          draft: true))
    case "ssh":
      let trust = arg == "trust"
      _ = askSSH(
        prompt: trust
          ? "Trust the ED25519 host key for build.example.invalid?\nSHA256:AEhbRR3GSj/UD0l4A1kN5OOju9pztlbHXG2Wk74FadE"
          : "Password for demo@build.example.invalid:",
        confirmingHost: trust, theme: s.theme)
    case "agents":
      s.panes[first]?.agentProvider = "codex"
      s.panes[first]?.agentRole = "worker"
      s.panes[first]?.status = arg
      s.panes["preview-b"]?.agentProvider = "claude"
      s.panes["preview-b"]?.agentRole = "reviewer"
    case "progress":
      s.panes[first]?.progress = [
        ["label": "Inspect", "percent": 100], ["label": "Implement", "percent": 65],
        ["label": "Verify", "percent": 0],
      ].compactMap(PaneProgressStep.init(record:))
    case "stopped":
      let id = "fixture-stopped"
      var pane = Pane(
        id: id, title: arg == "shell" ? "zsh" : "Terminal", cwd: "~/Projects/jam", status: "stopped", exited: true)
      if arg != "shell" {
        pane.agentProvider = "codex"
        pane.agentRole = "worker"
        pane.agentResume =
          arg == "manual" ? .manual("codex resume") : .managed("fixture-session")
      }
      s.panes[id] = pane
      s.workspaces[0].tabs[0].root = .leaf(id)
      s.focus = id
    case "links":
      s.panes[first]?.links = (0..<(Int(arg) ?? 1)).compactMap { i in
        HostedLink([
          "id": "link-\(i)", "name": i == 0 ? "Preview" : "Report \(i)",
          "url": "https://example.invalid/preview/\(i)", "close": "agent",
        ])
      }
    case "rename-link":
      guard let link = s.panes[first]?.links.first else { throw DesignError("Missing hosted link") }
      s.renamingPreviewLink = PreviewLinkRename(pane: first, link: link)
    case "worktree": s.showWorktree = true
    case "open-worktree":
      s.worktreePicker = WorktreePickerContext(
        workspace: "jam", name: "jam", path: "~/Projects/jam", endpoint: "")
    case "open-folder": s.directoryLocation = WorkspaceDirectoryLocation(endpoint: remote)
    case "move-worktree":
      guard let w = s.workspaces.first(where: { $0.id == "worktree" }) else {
        throw DesignError("Missing worktree")
      }
      s.regrouping = WorktreeMove(w, workspaces: s.workspaces)
    case "confirm" where arg == "batch":
      guard let project = s.workspaces.first,
        let batch = s.workspaceBatch(["worktree", project.id, remote + "|docs"])
      else { throw DesignError("Missing workspace selection") }
      s.removalConfirmation = WorkspaceRemovalConfirmation(
        workspace: project, target: .workspace(.close(group: false)), batch: batch)
    case "confirm":
      let target: WorkspaceRemovalConfirmation.Target
      switch arg {
      case "close", "project":
        if arg == "project" { s.workspaces.removeAll { $0.parent == "jam" } }
        target = .workspace(.close(group: true))
      case "delete", "force": target = .workspace(.delete(force: arg == "force"))
      case "coordinator": target = .coordinator(pane: "preview-coordinator")
      default: throw DesignError("Unknown confirmation \(arg)")
      }
      let workspace = ["delete", "force"].contains(arg) ? s.workspaces.first { $0.id == "worktree" } : s.workspaces.first
      guard let workspace else { throw DesignError("Missing confirmation target") }
      s.presentRemovalConfirmation(workspace, target: target)
    case "inspect-machine":
      s.editingRemote = s.remotes.first
      s.inspectingRemote = true
      s.showRemote = true
    case "remote":
      if arg == "add" || arg == "edit" {
        s.editingRemote = arg == "edit" ? s.remotes.first : nil
        s.showRemote = true
      } else {
        s.loadedRemotes.remove(remote)
        s.remoteMessages[remote] = arg == "offline" ? "Connection timed out" : "Connecting…"
        s.selectedMachine = remote
        s.selected = ""
        if arg == "connecting" { s.remoteConnecting.insert(remote) }
      }
    case "server":
      let kinds: [String: ServerAction.Kind] = [
        "update": .update, "restart": .restart, "takeover": .takeover, "inspect": .inspect,
      ]
      guard let kind = kinds[arg] else { throw DesignError("Unknown server action \(arg)") }
      s.serverStatuses[""] = ServerStatus(
        running: true, compatible: kind != .takeover, build: "v0.0.17",
        availableBuild: "v0.0.18", updateAvailable: true, terminals: 2, error: nil,
        state: kind == .takeover ? "takeover_required" : nil, canTakeover: true,
        managementAvailable: true)
      s.serverAction = ServerAction(endpoint: "", name: "This Mac", kind: kind)
    case "usage": try usage(arg, s)
    case "preview": try preview(arg, s)
    case "preview-find", "preview-delimiter":
      try await DesignCapture.waitForPreview(in: window)
      guard let model = s.filePreviews["main"], let finder = model.drawerFinder,
        let web = model.streamView
      else { throw DesignError("Missing table preview") }
      if parts.first == "preview-delimiter" {
        _ = try await web.callAsyncJavaScript(
          "document.getElementById('separator').click(); return true",
          arguments: [:], contentWorld: .page)
        break
      }
      _ = try await web.callAsyncJavaScript(
        "await load(0, {sort: {column: 0, direction: 1}}); return true",
        arguments: [:], contentWorld: .page)
      finder.open = true
      finder.query = arg
      finder.run(0)
    case "upgrade": try upgrade(arg, s)
    case "warning" where arg == "settings":
      s.error = "Could not load settings: Appearance must be system, light, or dark"
    case "warning":
      s.error =
        "SSH setup check: ssh: connect to host build-server port 22:\nOperation timed out\nConnection closed."
    case "toast": s.quickToast = QuickToastMessage(text: "Copied URL")
    default: throw DesignError("Unknown scene action \(action)")
    }
  }

  static func usage(_ mode: String, _ s: Store) throws {
    let provider = mode == "codex" ? "codex" : "claude"
    let report = AgentUsageReport(
      provider: provider, profileKey: "studio", accountKey: "studio",
      accountLabel: "studio@example.invalid", activeSessions: 2,
      windows: [
        .init(key: "five_hour", label: "5h", percent: 64, resetsAt: 1_893_456_000),
        .init(key: "weekly", label: "7d", percent: 32, resetsAt: 1_893_715_200),
      ],
      extra: .init(label: "Extra usage", unit: "EUR", used: 12, limit: 50, balance: nil),
      checking: false, checkedAt: nil, lastSuccessAt: nil,
      error: mode == "keychain" ? "Keychain access is required" : nil)
    // A failed refresh retains the last report. Removing the account dismisses its popover.
    s.agentUsage[""] = [report]
    if mode == "stale" { s.usageErrors[""] = "Could not refresh usage" }
    s.usageSelection = UsageSelection(report: report, endpoint: "", machine: "This Mac")
  }

  static func preview(_ mode: String, _ s: Store) throws {
    let directory = URL(fileURLWithPath: ProcessInfo.processInfo.environment["DESIGN_FIXTURES"]!)
    let file =
      [
        "markdown": "Guide.md", "raw": "Guide.md", "html": "index.html", "pdf": "report.pdf",
        "csv": "latency.csv", "yaml": "deployment.yaml",
        "image": "signal.png", "actual-size": "signal.png", "video": "sample.mp4",
        "unsupported": "sample.bin", "error": "missing.swift",
      ][mode] ?? "settings.swift"
    let data =
      ["unsupported", "error"].contains(mode)
      ? Data([0, 1, 2, 3]) : try Data(contentsOf: directory.appendingPathComponent(file))
    let reader = PreviewReader(pane: "preview-a") { request in
      if let spec = request["FilePreview"] as? [String: Any],
        let read = spec["read"] as? [String: Any]
      {
        if let chunk = read["Chunk"] as? [String: Any], let start = chunk["offset"] as? Int,
          let length = chunk["length"] as? Int, start >= 0, start <= data.count, length >= 0
        {
          return [
            "data": data.subdata(in: start..<min(data.count, start + length)).base64EncodedString()
          ]
        }
        if read["GitBase"] != nil {
          return ["data": Data("let refreshSeconds = 10\n".utf8).base64EncodedString()]
        }
        if read["GitStatus"] != nil {
          return mode == "diff" ? ["git": ["kind": "modified", "blob": "fixture"]] : [:]
        }
      }
      throw PreviewFailure("File unavailable in this fixture.")
    }
    let model = FilePreview(
      reader: reader, location: PreviewLocation(path: "~/Projects/jam/" + file))
    let info = PreviewInfo(path: model.location.path, size: data.count, version: "fixture")
    model.info = info
    switch mode {
    case "loading": model.busy = true
    case "error":
      model.error = "File not found"
      s.capabilitiesByEndpoint["", default: []].insert("file_preview")
    case "unsupported":
      model.content = try reader.load(model.location, file: info)
    case "image", "actual-size", "video", "text", "raw", "markdown", "html", "csv", "pdf", "diff",
      "expanded", "yaml":
      model.content = try reader.load(model.location, file: info)
      model.drawerActualSize = mode == "actual-size"
      model.documentMode = ["markdown", "html", "csv"].contains(mode) ? .formatted : .raw
    default: throw DesignError("Unknown preview mode \(mode)")
    }
    if mode == "diff" {
      s.capabilitiesByEndpoint["", default: []].insert("file_preview_git")
      model.gitChange = .modified("fixture")
      model.openShowingChanges = true
    }
    s.filePreviews["main"] = model
    if mode == "expanded" || mode == "yaml" || mode == "diff" { s.expandedPreview = model }
  }

  static func upgrade(_ mode: String, _ s: Store) throws {
    let u = s.appUpgrade
    let release = AppRelease(
      schema: 1, version: "0.0.18", protocol: "1", minMacOS: "14", assets: [])
    u.managed = true
    switch mode {
    case "available": u.available = release
    case "notice": u.showCurrentVersionNotice("0.0.17")
    case "error":
      u.error = "Downloaded asset checksum differs from signed manifest"
      u.showSheet = true
    case "staging", "applying":
      u.phase = mode == "staging" ? .staging : .applying
      u.showSheet = true
    case "consent":
      if let remote = s.remotes.first?.id {
        s.loadedRemotes.remove(remote)
        s.remoteMessages[remote] = "Connection timed out"
      }
      u.recoveriesKnown = true
      u.staged = AppUpgradeStage(
        staged: .init(directory: "/fixture", release: release, archive: "Jam.zip"),
        plan: .init(
          installation: "/fixture/Jam.app", localRunning: true,
          targets: [
            .init(
              endpoint: "", name: "This Mac", panes: ["shell", "build"], sessions: [:], incarnation: "demo",
              build: "demo", version: "0.0.17")
          ],
          offline: ["Build server"], appPIDs: []))
      u.phase = .ready
      u.showSheet = true
    case "interrupted", "recover":
      let rec = AppUpgradeRecovery(
        journal: "fixture", version: "0.0.18", phase: "complete_with_pending",
        error: "Build server is offline.")
      u.pendingRecoveries = [rec]
      if mode == "recover" { u.recovery = rec }
    default: throw DesignError("Unknown upgrade state \(mode)")
    }
  }
}
