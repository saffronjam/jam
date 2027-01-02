import AVKit
import AppKit
import CJam
import SwiftUI
import WebKit

// Off-screen CI windows cannot reliably become the active OS window. Control
// that input here while exercising the real responder and daemon paths.
final class FocusTestWindow: NSWindow {
  var keyStatus: Bool?
  override var isKeyWindow: Bool { keyStatus ?? super.isKeyWindow }
}

struct ServerSheetFixture: View {
  @ObservedObject var store: Store
  var body: some View {
    ContentView().environmentObject(store)
      // Match the minimum window size used by JamApp.
      .frame(minWidth: 800, minHeight: 520)
      .jamSheet(isPresented: $store.showSettings) {
        AppSettingsView(store: store, close: { store.showSettings = false })
      }
      .jamSheet(item: $store.serverAction) {
        ServerActionSheet(action: $0).environmentObject(store)
      }
      .modifier(WorkspaceDialogs(store: store))
      .jamTheme(store.theme)
  }
}

struct SettingsSheetFixture: View {
  @ObservedObject var store: Store
  var body: some View {
    Color.clear.jamSheet(isPresented: $store.showSettings) {
      AppSettingsView(store: store, close: { store.showSettings = false })
    }
  }
}

struct UpdateSettingsFixture: View {
  @ObservedObject var store: Store
  @ObservedObject var controller: AppUpgradeController
  var body: some View {
    AppStatusOverlay(store: store, controller: controller)
      .jamSheet(isPresented: $store.showSettings, onDismiss: controller.settingsDismissed) {
        AppUpdateSettings(store: store, controller: controller, automatic: .constant(true))
          .frame(width: 600, height: 300)
      }
  }
}

final class WorktreeListFixtureState: ObservableObject {
  @Published var checkouts: [WorktreeCheckout] = (0..<1000).map {
    WorktreeCheckout(
      path: "/remote/worktree/\($0)", branch: "feature-\($0)", main: $0 == 0, locked: false)
  }
  @Published var selection: String? = "/remote/worktree/1"
  let opened: Set<String> = ["/remote/worktree/0", "/remote/worktree/2"]
  var opens = 0
}
struct WorktreeListFixture: View {
  @ObservedObject var state: WorktreeListFixtureState
  var body: some View {
    WorktreeList(
      checkouts: state.checkouts, opened: state.opened,
      selection: $state.selection, onOpen: { state.opens += 1 })
  }
}

/// Runs against a private daemon, without launching or modifying the user's app.
@main struct TerminalSwitchTests {
  static func main() throws {
    setbuf(stdout, nil)
    let application = NSApplication.shared
    if CommandLine.arguments.contains("--sidebar-only") {
      application.setActivationPolicy(.prohibited)
      SidebarInteractionTests.main()
      return
    }
    let headerOnly = CommandLine.arguments.contains("--header-only")
    application.setActivationPolicy(headerOnly ? .prohibited : .accessory)
    application.finishLaunching()
    if headerOnly {
      try checkWorkspaceToolbar()
      try checkHostedLinks()
      try checkPaneHeaderTransition()
      return
    }
    if CommandLine.arguments.contains("--mouse-gestures") {
      try checkTerminalMouseGestures()
      return
    }
    if CommandLine.arguments.contains("--tab-strip-only") {
      _ = nativeString(jam_start(""))
      defer { _ = rpc("Stop") }
      try checkWorkspaceWindow(runPreviews: false, runWorkspaces: false)
      return
    }
    let workspaceOnly = CommandLine.arguments.contains("--workspace-only")
    let previewsOnly = CommandLine.arguments.contains("--previews-only")
    if !workspaceOnly && !previewsOnly {
      try checkGitSummaryLabels()
      try checkControls()
    }
    if !CommandLine.arguments.contains("--controls-only") {
      _ = nativeString(jam_start(""))
      defer { _ = rpc("Stop") }
      try checkWorkspaceWindow(runPreviews: !workspaceOnly, runWorkspaces: !previewsOnly)
    }
  }

  static func checkMachineConfirmation() throws {
    let running: [String: Any] = [
      "platform": "linux", "distro": "opensuse-tumbleweed", "system": "openSUSE Tumbleweed",
      "arch": "x86_64", "client_version": "1.0.0", "available_version": "1.0.0",
      "info": ["release_version": "1.0.0", "build": "aaaaaaaa0000"],
      "running": true, "terminals": 2, "workspaces": 1, "actions": ["connect", "upgrade"],
    ]
    let data = try JSONSerialization.data(withJSONObject: running)
    let os = try JSONDecoder().decode(MachineOS.self, from: data)
    assert(os.icon == "opensuse")
    let store = Store()
    let mac = MachineOS(platform: "macos", distro: "apple", system: "macOS", arch: "arm64")
    store.remotes = [RemoteMachine(id: "mac", name: "Remote Mac", destination: "dev@mac", os: mac)]
    assert(store.remoteOS("") == nil && store.remoteOS("mac")?.icon == "apple")
    assert(
      MachineOS(platform: "linux", distro: "custom", system: "Custom Linux", arch: "arm64").icon
        == "linux")
    let live = try MachineInspection.decode(data)
    assert(live.actions.first == .connect && live.actions.last?.interrupts == true)
    assert(live.serverVersion == "1.0.0 (aaaaaaaa)" && live.serverStatus == "Running")
    assert(live.explanation?.contains("Connect to the current sessions") == false)
    assert(live.explanation?.contains("2 running terminals") == true)
    let takeover = try MachineInspection.decode(
      JSONSerialization.data(withJSONObject: [
        "client_version": "1.0.0", "running": true, "actions": ["takeover"],
      ]))
    assert(
      takeover.actions.first?.title == "Take Over" && takeover.actions.first?.interrupts == true)
    assert(takeover.explanation?.contains("count is unknown") == true)
    print("Machine confirmation passed for a compatible server, takeover, and distribution logos.")
  }

  static func textField(in view: NSView?) -> NSTextField? {
    guard let view else { return nil }
    if let field = view as? NSTextField, field.isEditable { return field }
    for child in view.subviews {
      if let field = textField(in: child) { return field }
    }
    return nil
  }

  static func captureDialog(_ window: NSWindow?, name: String) throws {
    guard let directory = ProcessInfo.processInfo.environment["JAM_MODAL_PREVIEWS"],
      let view = window?.contentView
    else { return }
    RunLoop.current.run(until: Date().addingTimeInterval(0.25))
    view.layoutSubtreeIfNeeded()
    if let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds) {
      view.cacheDisplay(in: view.bounds, to: bitmap)
      try bitmap.representation(using: .png, properties: [:])?.write(
        to: URL(fileURLWithPath: directory).appendingPathComponent(name + ".png"))
    }
  }

  static func checkSSHDialog() throws {
    let host = NSWindow(
      contentRect: NSRect(x: -3000, y: -3000, width: 440, height: 190),
      styleMask: [.titled], backing: .buffered, defer: false)
    var answer: String?
    host.contentView = NSHostingView(
      rootView: SSHAuthenticationForm(
        prompt: "SSH key passphrase",
        confirmingHost: false
      ) { answer = $0 }.modifier(JamSheetSurface()).jamTheme(.midnight))
    host.orderFront(nil)
    defer { host.orderOut(nil) }
    try wait("secure SSH prompt") { textField(in: host.contentView) is NSSecureTextField }
    let field = textField(in: host.contentView)!
    host.makeFirstResponder(field)
    let editor = field.currentEditor() as! NSTextView
    editor.insertText("fixture-passphrase", replacementRange: editor.selectedRange())
    editor.doCommand(by: #selector(NSResponder.insertNewline(_:)))
    try wait("submit SSH prompt") { answer == "fixture-passphrase" }
  }

  static func checkWorkspaceDialogs() throws {
    let store = Store()
    let previousTheme = store.theme
    defer { store.theme = previousTheme }
    let workspace = Workspace(
      id: "fixture-checkout", name: "Feature checkout",
      path: "/home/dev/worktrees/feature", tabs: [])
    store.workspaces = [workspace]
    let window = NSWindow(
      contentRect: NSRect(x: -3000, y: -3000, width: 900, height: 640),
      styleMask: [.titled], backing: .buffered, defer: false)
    window.appearance = NSAppearance(named: .darkAqua)
    defer { window.orderOut(nil) }
    for theme in JamTheme.allCases {
      store.theme = theme
      window.contentView = NSHostingView(
        rootView: Color.clear
          .modifier(WorkspaceDialogs(store: store)).jamTheme(theme))
      window.orderFront(nil)
      store.removeWorktree(workspace, force: true)
      try wait("force-delete confirmation") { window.attachedSheet?.sheetParent === window }
      assert(
        store.removalConfirmation?.target == .workspace(.delete(force: true))
          && TerminalInputGate.blocked)
      try captureDialog(window.attachedSheet, name: "force-delete-" + theme.rawValue)
      window.attachedSheet?.cancelOperation(nil)
      try wait("cancel force-delete") {
        window.attachedSheet == nil && store.removalConfirmation == nil
      }
      assert(store.confirmedRemoval == nil && store.workspaceRemovals.isEmpty)
    }
    // A coordinator without regular tabs still owns a live session. It isn't a worktree.
    let agent = WorkspaceCoordinator(id: "agent", pane: "session", provider: "codex")
    let project = Workspace(
      id: "project", name: "Project", path: "/home/dev/project", tabs: [], coordinator: agent)
    store.panes[agent.pane] = Pane(
      id: agent.pane, title: "Codex", cwd: project.path, status: "working", exited: false)
    var checkout = workspace
    checkout.parent = project.id
    for grouped in [false, true] {
      store.workspaces = grouped ? [project, checkout] : [project]
      store.closeWorkspace(project, group: true)
      try wait("close confirmation for live coordinator") { window.attachedSheet != nil }
      let title = grouped ? "Close project and its open worktrees?" : "Close project?"
      assert(store.removalConfirmation?.title(hasOpenWorktrees: grouped) == title)
      try captureDialog(window.attachedSheet, name: grouped ? "close-group" : "close-project")
      window.attachedSheet?.cancelOperation(nil)
      try wait("cancel project close") {
        window.attachedSheet == nil && store.removalConfirmation == nil
      }
      assert(store.confirmedRemoval == nil && store.workspaceRemovals.isEmpty)
      assert(
        store.panes[agent.pane]?.exited == false
          && store.workspaces.first?.coordinator?.pane == agent.pane)
    }
    let projects = URL(fileURLWithPath: ProcessInfo.processInfo.environment["JAM_STATE_DIR"]!)
      .appendingPathComponent("Projects")
    for folder in [
      "Archive", "Clients", "Infrastructure", "Jam", "Notes", "Tools", "Worktrees", ".hidden",
    ] {
      try FileManager.default.createDirectory(
        at: projects.appendingPathComponent(folder), withIntermediateDirectories: true)
    }
    store.selectedMachine = ""
    for theme in JamTheme.allCases {
      store.theme = theme
      window.contentView = NSHostingView(
        rootView: Color.clear.modifier(WorkspaceDialogs(store: store)).jamTheme(theme))
      store.openFolder()
      try wait("local folder sheet") { window.attachedSheet?.sheetParent === window }
      assert(store.directoryLocation?.endpoint == "" && TerminalInputGate.blocked)
      let sheet = window.attachedSheet!
      try wait("folder path field") {
        textField(in: sheet.contentView)?.stringValue.hasPrefix("/") == true
      }
      let field = textField(in: sheet.contentView)!
      sheet.makeFirstResponder(field)
      let editor = field.currentEditor() as! NSTextView
      editor.selectAll(nil)
      editor.insertText(projects.path + "/.", replacementRange: editor.selectedRange())
      editor.doCommand(by: #selector(NSResponder.insertNewline(_:)))
      try wait(
        "open a typed folder path",
        details:
          "Field=\(field.stringValue) expected=\(projects.path) sheet=\(window.attachedSheet != nil)"
      ) {
        !field.stringValue.hasSuffix("/.")
          && FileManager.default.contentsEqual(atPath: field.stringValue, andPath: projects.path)
      }
      try captureDialog(sheet, name: "folder-picker-" + theme.rawValue)
      store.directoryLocation = nil
      try wait("cancel local folder sheet") { window.attachedSheet == nil }
    }
    store.selectedMachine = "fixture-machine"
    store.openFolder()
    store.selectedMachine = ""
    assert(store.directoryLocation?.endpoint == "fixture-machine")
    store.directoryLocation = nil
    print(
      "Workspace dialogs passed: all themes, window attachment, cancellation and folder destination."
    )
  }

  @MainActor static func checkThemedContextMenus() throws {
    let owner = NSWindow(
      contentRect: NSRect(x: -2000, y: -2000, width: 360, height: 240), styleMask: [.titled],
      backing: .buffered, defer: false)
    owner.orderFront(nil)
    defer {
      JamContextMenu.active?.dismiss()
      owner.orderOut(nil)
    }
    let event = NSEvent.mouseEvent(
      with: .rightMouseDown, location: CGPoint(x: 90, y: 120),
      modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
      windowNumber: owner.windowNumber,
      context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
    func key(_ code: UInt16) {
      NSApp.sendEvent(
        NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime,
          windowNumber: owner.windowNumber, context: nil, characters: "",
          charactersIgnoringModifiers: "", isARepeat: false, keyCode: code)!)
    }
    for theme in JamTheme.allCases {
      var called = false
      let menu = NSMenu()
      menu.autoenablesItems = false
      let off = SidebarMenuItem(title: "Unavailable") { fatalError("Disabled action invoked") }
      off.isEnabled = false
      menu.addItem(off)
      menu.addItem(.separator())
      let tint = NSMenuItem(title: "Tint", action: nil, keyEquivalent: "")
      let choices = NSMenu()
      let blue = SidebarMenuItem(title: "Blue") { called = true }
      blue.state = .on
      blue.image = WorkspaceTint.swatch(.systemBlue)
      choices.addItem(blue)
      tint.submenu = choices
      menu.addItem(tint)
      JamContextMenu.show(menu, event: event, view: owner.contentView!, theme: theme)
      key(125)
      key(124)
      try wait("themed submenu opens") { owner.childWindows?.count == 2 }
      try captureDialog(owner.childWindows?.last, name: "context-submenu-" + theme.rawValue)
      key(36)
      assert(called && JamContextMenu.active == nil)
      JamContextMenu.show(menu, event: event, view: owner.contentView!, theme: theme)
      key(53)
      assert(JamContextMenu.active == nil)
    }
    let store = Store()
    let tintID = "menu-test"
    var referenceLabels: Data?
    for (value, title) in [(nil, "Default"), ("#EAA45D", "Orange"), ("#674FA0", "Custom…")]
      as [(String?, String)]
    {
      store.localWorkspaceTints[tintID] = value
      let choices = store.tintEntry(for: .sidebar(tintID)).submenu!
      assert(choices.items.filter { $0.state == .on }.map(\.title) == [title])
      let ring = NSBitmapImageRep(
        data: choices.item(withTitle: "Default")!.image!.tiffRepresentation!)!
      let y = ring.pixelsHigh / 2
      assert(ring.colorAt(x: ring.pixelsWide / 2, y: y)!.alphaComponent < 0.1)
      assert((0..<ring.pixelsWide).contains { ring.colorAt(x: $0, y: y)!.alphaComponent > 0.5 })
      JamContextMenu.show(choices, event: event, view: owner.contentView!, theme: .midnight)
      let panel = owner.childWindows!.last!
      let content = panel.contentView!
      content.layoutSubtreeIfNeeded()
      // Compare just the labels. Moving a tick or changing a swatch must leave
      // every label, including the Custom action below the separator, in place.
      let labels = content.bounds.divided(atDistance: 52, from: .minXEdge).remainder
      let bitmap = content.bitmapImageRepForCachingDisplay(in: labels)!
      content.cacheDisplay(in: labels, to: bitmap)
      let pixels = bitmap.representation(using: .png, properties: [:])!
      if let referenceLabels {
        assert(pixels == referenceLabels, "Tint labels shifted for " + title)
      } else {
        referenceLabels = pixels
      }
      try captureDialog(panel, name: "tint-" + title)
      JamContextMenu.active?.dismiss()
    }
    store.localWorkspaceTints.removeValue(forKey: tintID)
    let endpoint = "context-test"
    store.remotes = [RemoteMachine(id: endpoint, name: "Remote", destination: "remote")]
    store.remoteMessages[endpoint] = "Connected"
    store.serverStatuses[endpoint] = ServerStatus(
      running: true, compatible: true, build: "previous", availableBuild: "current",
      updateAvailable: true, terminals: 1, error: nil)
    store.checkingServers.insert(endpoint)
    JamContextMenu.show(
      store.machineMenu(endpoint), event: event, view: owner.contentView!, theme: .midnight)
    let panel = owner.childWindows!.last!
    assert(JamContextMenu.active?.menu.item(withTitle: "Update Server…")?.isEnabled == false)
    store.checkingServers.remove(endpoint)
    try wait("the open machine menu enables the checked update") {
      JamContextMenu.active?.menu.item(withTitle: "Update Server…")?.isEnabled == true
    }
    assert(owner.childWindows?.last === panel)
    store.remotes = []
    try wait("the open menu closes when its machine is removed") { JamContextMenu.active == nil }
    let area = owner.contentView!
    let text = NSTextView(frame: area.bounds)
    text.string = "Selected native text"
    area.addSubview(text)
    let bridge = NSHostingView(rootView: NativeContextMenus(theme: .midnight))
    bridge.frame = NSRect(x: 300, y: 180, width: 30, height: 30)
    area.addSubview(bridge)
    bridge.layoutSubtreeIfNeeded()
    RunLoop.current.run(until: Date().addingTimeInterval(0.05))
    owner.makeKeyAndOrderFront(nil)
    owner.makeFirstResponder(text)
    let current = NSEvent.mouseEvent(
      with: .rightMouseDown, location: CGPoint(x: 30, y: 30),
      modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
      windowNumber: owner.windowNumber,
      context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
    // A native tracking loop must also exit if the bridge regresses.
    let unblock = NotificationCenter.default.addObserver(
      forName: NSMenu.didBeginTrackingNotification, object: nil, queue: .main
    ) { note in
      guard let native = note.object as? NSMenu else { return }
      let timer = Timer(timeInterval: 1, repeats: false) { _ in
        native.cancelTrackingWithoutAnimation()
      }
      RunLoop.main.add(timer, forMode: .eventTracking)
    }
    defer { NotificationCenter.default.removeObserver(unblock) }
    NSApp.sendEvent(current)
    try wait("native text context menu adopts the Jam surface") { JamContextMenu.active != nil }
    assert(JamContextMenu.active!.menu.items.contains { $0.action == #selector(NSText.copy(_:)) })
    JamContextMenu.active?.dismiss()
    print(
      "Jam context menus passed: all themes, disabled actions, checked tint submenu, keyboard invocation and Escape."
    )
  }

  @MainActor static func checkUIDebugPreview() {
    let keys = ["workspace", "machine", "pane", "tab", "coordinatorSurface"]
    let before = keys.map { JamDefaults.shared.string(forKey: $0) }
    let blocked = TerminalInputGate.blocked
    defer { TerminalInputGate.blocked = blocked }
    TerminalInputGate.blocked = true
    let sample = Store(isUIPreview: true)
    var options = UIDebugOptions()
    options.render(in: sample)
    assert(sample.timer == nil && sample.monitor == nil && sample.focusReport == nil)
    assert(sample.workspaces.filter(\.linkedCheckout).count == 3)
    assert(sample.current?.id == "search")
    assert(sample.gitSummaries["search"]?.review?.label == "#42")
    assert(sample.provider(for: sample.current!) == "codex")
    options.split = true
    options.secondFocused = true
    options.render(in: sample)
    assert(sample.focus == "preview-c")
    assert(sample.provider(for: sample.current!) == nil)
    assert(sample.provider(for: sample.currentTab!, in: sample.current!) == nil)
    assert(sample.activityStatus(for: sample.currentTab!) == .working)
    options.split = false
    options.render(in: sample)
    assert(sample.provider(for: sample.current!) == "codex")
    options.addTab()
    options.render(in: sample)
    assert(sample.provider(for: sample.current!) == nil)
    options.select("sidebar")
    options.render(in: sample)
    assert(sample.provider(for: sample.current!) == "claude" && options.status == "Blocked")
    options.select("search")
    options.render(in: sample)
    assert(sample.currentTab?.name == "Tab 1" && sample.provider(for: sample.current!) == nil)
    options.select("docs")
    assert(options.status == "Done")
    options.review = "GitLab"
    options.status = "Blocked"
    options.progress = "Steps"
    options.links = 8
    options.remote = "Offline"
    options.usage = "Login required"
    options.render(in: sample)
    assert(sample.current?.id == "docs")
    assert(sample.gitSummaries["docs"]?.review?.label == "!42")
    assert(sample.gitSummaries["search"] == nil)
    assert(sample.panes["preview-a"]?.progress.count == 2)
    assert(sample.panes["preview-a"]?.links.count == 8)
    assert(sample.panes["preview-a"]?.activityStatus == .blocked)
    assert(sample.agentUsage[""]?.first?.loginRequired == true)
    options.status = "Recovery paused"
    options.remote = "Hidden"
    options.coordinator = false
    options.render(in: sample)
    assert(sample.panes["preview-a"]?.links.isEmpty == true)
    assert(sample.panes["preview-coordinator"] == nil && sample.remotes.isEmpty)
    options.status = "Stopped"
    options.render(in: sample)
    assert(sample.panes["preview-a"]?.exited == true)
    assert(sample.panes["preview-a"]?.agentResume == .managed("sample"))
    let debug = UIDebugControls()
    sample.uiDebug = debug
    debug.options.render(in: sample)
    let sidebar = WorkspaceSidebar.Coordinator(sample)
    let target = sample.workspaces.first { $0.id == "sidebar" }!
    let item = WorkspaceSidebar.Item(key: target.id, workspace: target, path: target.path)
    let rootWorkspace = sample.workspaces.first { $0.id == "jam" }!
    let root = WorkspaceSidebar.Item(key: "jam", workspace: rootWorkspace, path: rootWorkspace.path)
    root.children = [item]
    sidebar.roots = [root]
    let menu = sidebar.menu(item)
    assert(menu.item(withTitle: "Rename") != nil)
    assert(menu.item(withTitle: "New Worktree…")?.isEnabled == true)
    assert(menu.item(withTitle: "Convert to Workspace") != nil)
    let tint = menu.item(withTitle: "Tint")!.submenu!
    tint.performActionForItem(at: tint.indexOfItem(withTitle: "Orange"))
    debug.options.render(in: sample)
    assert(sample.workspaceTintValue("sidebar") == "#EAA45D")
    assert(sample.workspaceTintValue("search") == nil)
    menu.performActionForItem(at: menu.indexOfItem(withTitle: "Delete Checkout…"))
    assert(debug.dialog == .delete && debug.targetWorkspace?.id == "sidebar")
    assert(sample.selected == "search")
    debug.dialog = nil
    let remote = sample.workspaces.first { $0.name == "release" }!
    let remoteItem = WorkspaceSidebar.Item(key: remote.id, workspace: remote, path: remote.path)
    debug.options.remote = "Offline"
    debug.options.render(in: sample)
    assert(!sidebar.isLive(remoteItem) && sidebar.menu(remoteItem).items.isEmpty)
    debug.select(remoteItem)
    assert(debug.options.tree == "search")
    debug.options.remote = "Connected"
    debug.options.select("Coordinator")
    debug.options.render(in: sample)
    assert(sample.surface == .coordinator && sample.current?.coordinator?.pane == "preview-a")
    sample.close("preview-a")
    assert(debug.dialog == .closeCoordinator)
    debug.options.select("release")
    debug.options.provider = "Both"
    debug.options.remote = "Update available"
    debug.options.render(in: sample)
    assert(sample.current?.name == "release")
    assert(sample.agentUsage["sample-build"]?.count == 2)
    assert(sample.serverStatuses["sample-build"]?.updateAvailable == true)
    let original = sample.tab
    sample.newTab()
    debug.options.render(in: sample)
    assert(sample.tab != original && sample.currentTab?.name == "Tab 1")
    assert(debug.dialog == .closeCoordinator || debug.dialog == nil)
    assert(sample.panes["preview-a"]?.agentProvider == nil)
    sample.rename(sample.tab, to: "Logs")
    debug.options.render(in: sample)
    assert(sample.currentTab?.name == "Logs")
    sample.select(sample.selected, tab: original)
    debug.options.render(in: sample)
    assert(sample.tab == original && sample.current?.tabs.count == 2)
    assert(sample.provider(for: sample.currentTab!, in: sample.current!) == "codex")
    for stage in UIDebugControls.stages {
      debug.upgrade(stage)
      assert(debug.options.stage == stage)
      assert(sample.appUpgrade.phase == .idle)
    }
    let draft = SettingsDraft(sampleState: "Conflict")
    assert(draft.loaded && draft.path.isEmpty && draft.conflict)
    assert(TerminalInputGate.blocked)
    assert(keys.map { JamDefaults.shared.string(forKey: $0) } == before)
  }

  @MainActor static func checkUIDebugPanel() throws {
    func picker(in view: NSView) -> NSSegmentedControl? {
      if let control = view as? NSSegmentedControl, control.segmentCount == 5 { return control }
      return view.subviews.lazy.compactMap { picker(in: $0) }.first
    }

    for size in [CGSize(width: 800, height: 520), CGSize(width: 1160, height: 676)] {
      let window = NSWindow(
        contentRect: CGRect(origin: CGPoint(x: -3000, y: -3000), size: size),
        styleMask: [.titled], backing: .buffered, defer: false)
      let host = NSHostingView(
        rootView: UIDebugPreview(close: {}).modifier(JamSheetSurface()).jamTheme(.midnight))
      window.contentView = host
      window.orderFront(nil)
      defer {
        window.contentView = nil
        window.orderOut(nil)
      }
      try wait("UI debug tabs") { picker(in: host) != nil }
      let tabs = picker(in: host)!
      let frame = tabs.convert(tabs.bounds, to: host)
      // The inspector is inset 18 points. Neither end of the selector may cross its edge.
      assert(
        frame.maxX <= host.bounds.maxX - 18 && frame.width <= 400,
        "Overflowing debug tabs: \(frame)")
      let labels = (0..<tabs.segmentCount).map { tabs.label(forSegment: $0) ?? "" }
      assert(labels == ["Worktrees", "Panes", "Window", "Dialogs", "Upgrades"])
      for index in [1, 2, 3, 4, 0] {
        tabs.selectedSegment = index
        tabs.sendAction(tabs.action, to: tabs.target)
        if index == 3 {
          try wait("debug dialog filter") {
            textField(in: host)?.placeholderString == "Filter dialogs"
          }
        } else if index == 4 {
          try wait("debug upgrade options") { textField(in: host) == nil }
        } else if index == 0 {
          try wait("debug Git counters") { textField(in: host)?.stringValue == "128" }
        }
        assert(tabs.convert(tabs.bounds, to: host) == frame)
      }
    }
  }

  static func checkControls() throws {
    try MainActor.assumeIsolated {
      checkUIDebugPreview()
      try checkUIDebugPanel()
      try checkThemedContextMenus()
    }
    checkFirstServerObservation()
    checkPersistenceObservation()
    try checkMachineConfirmation()
    try checkWorkspaceDialogs()
    try checkSSHDialog()
    for provider in ["claude", "codex"] {
      assert(AgentBrand.image(provider) != nil, "Provider vector asset is missing")
      assert(
        AgentBrand.image(provider)?.isTemplate == true,
        "Provider icons must follow system appearance")
    }
    for title in ["Tab 1", "Tab 2", "WWW", "日常", "Development", "Review notes"] {
      let tab = TabDragView(
        frame: NSRect(x: 0, y: 0, width: TabDragView.preferredWidth(for: title), height: 28))
      tab.label.stringValue = title
      tab.layout()
      assert(
        tab.label.bounds.width >= ceil(tab.label.intrinsicContentSize.width),
        "Short tab title is truncated")
      assert(tab.bounds.width >= 80 && tab.bounds.width <= 260, "Tab width is outside its limits")
      if title == "Tab 1" { assert(tab.bounds.width < 92, "Short tabs should remain compact") }
    }
    checkMiddleClick()
    try checkFilePreviews()
    try checkPreviewImages()
    try checkImageClipboard()
    try checkCoordinatorControls()
    checkActivityIndicators()
    try checkPaneProgress()
    checkEmptyWorkspaceNames()
    checkCoordinatorStateMigration()
    checkContextRequestRouting()
    try checkUpgradeConsent()
    try checkWorktreeNavigation()
    try checkWorkspaceScrollIndicator()
    _ = nativeString(jam_start(""))
    try checkTerminalMouseGestures()
    try checkOptimisticSplit()
    try checkRapidClose()
    try checkTabCloseSelection()
    try checkManagedResume()
    try checkWorkspaceRemoval()
    let store = Store()
    try checkToastTimeouts()
    try checkUpgradeChip(store: store)
    try checkUpdateSettingsControls(store: store)
    try checkSettings(store: store)
    try checkShortcutFields()
  }

  static func checkWorkspaceWindow(runPreviews: Bool, runWorkspaces: Bool) throws {
    let store = Store()
    let directory = ProcessInfo.processInfo.environment["JAM_STATE_DIR"]!
    for name in ["first", "second"] {
      let path = directory + "/" + name
      try FileManager.default.createDirectory(atPath: path, withIntermediateDirectories: true)
      apply(rpc(["CreateWorkspace": ["path": path, "name": name]]), to: store)
    }
    let first = store.workspaces[0].id
    let second = store.workspaces[1].id
    let pane = store.workspaces[0].tabs[0].root.ids[0]
    if runWorkspaces { checkTerminalEviction(pane: pane) }
    apply(rpc(["Split": ["pane": pane, "vertical": false]]), to: store)
    apply(rpc(["NewTab": ["workspace": first]]), to: store)
    let destinations = store.workspaces.flatMap { workspace in
      workspace.tabs.map { (workspace.id, $0.id, $0.root.ids) }
    }
    assert(destinations.count == 3 && first != second)
    let window = FocusTestWindow(
      contentRect: NSRect(x: -3000, y: -3000, width: 1100, height: 700),
      styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    let hosting = NSHostingController(rootView: ServerSheetFixture(store: store))
    window.titleVisibility = .hidden
    window.styleMask.insert(.fullSizeContentView)
    window.toolbarStyle = .unifiedCompact
    hosting.sceneBridgingOptions = .toolbars
    hosting.sizingOptions = []
    window.contentViewController = hosting
    window.setContentSize(NSSize(width: 1100, height: 700))
    window.toolbar?.isVisible = true
    window.makeKeyAndOrderFront(nil)
    let application = NSApplication.shared
    application.activate(ignoringOtherApps: true)
    try wait("native PTY geometry owner") { application.isActive && window.isKeyWindow }
    defer { window.orderOut(nil) }

    if runWorkspaces || CommandLine.arguments.contains("--tab-strip-only") {
      try checkTabStrip(store: store, window: window, workspace: first)
    }
    if runPreviews {
      try wait("preview fixture shell prompt") {
        (rpc(["Capture": ["pane": pane]])["Capture"] as? String)?.contains("jam-test>") == true
      }
      try checkPreviewDrawer(
        store: store, window: window, from: destinations[0], other: destinations[1])
      try checkRichPreviews(store: store, window: window, from: destinations[0])
    }
    guard runWorkspaces else { return }

    var cached: [String: (view: TerminalNSView, handle: UnsafeMutableRawPointer, bounds: NSRect)] =
      [:]
    func geometryDetails(_ ids: [String]) -> String {
      ids.map { id in
        guard let view = store.terminalViews.existing(id) else { return "missing view" }
        return
          "visible=\(view.window === window), ready=\(String(describing: view.meta["ready"])), bounds=\(view.bounds.size), cached=\(String(describing: cached[id]?.bounds.size)), grid=\(String(describing: view.meta["cols"]))x\(String(describing: view.meta["rows"])), owns=\(view.ownsGeometry), key=\(window.isKeyWindow), active=\(application.isActive)"
      }.joined(separator: " / ")
    }
    for (workspace, tab, ids) in destinations {
      store.select(workspace, tab: tab)
      try wait("first terminal layout", details: geometryDetails(ids)) {
        ids.allSatisfy { id in
          guard let view = store.terminalViews.existing(id), view.window != nil,
            view.meta["ready"] as? Bool == true
          else { return false }
          return matchesGeometry(view)
        }
      }
      for id in ids {
        let view = store.terminalViews.existing(id)!
        cached[id] = (view, view.handle!, view.bounds)
      }
    }

    // Four panes share a cache that normally keeps only two hidden renderers.
    // Exercise a real eviction even when the fixture finishes before the scheduled trim.
    store.trimTerminalViewsNow(keepHidden: 2)
    var remounted = 0
    var timings: [Double] = []
    for index in 0..<18 {
      let (workspace, tab, ids) = destinations[index % destinations.count]
      let retained = Set(ids.filter { store.terminalViews.existing($0) != nil })
      let start = Date()
      store.select(workspace, tab: tab)
      try wait("terminal layout after switching", details: geometryDetails(ids)) {
        ids.allSatisfy { id in
          guard let view = store.terminalViews.existing(id), let previous = cached[id] else {
            return false
          }
          if retained.contains(id) {
            assert(
              view === previous.view && view.handle == previous.handle,
              "Cached renderer was rebuilt")
          } else {
            assert(
              previous.view.handle == nil && view !== previous.view,
              "Evicted renderer was not retired")
          }
          return view.window === window && view.meta["ready"] as? Bool == true
            && view.bounds == previous.bounds && matchesGeometry(view)
        }
      }
      if retained.count == ids.count { timings.append(Date().timeIntervalSince(start) * 1000) }
      for id in ids where !retained.contains(id) {
        let view = store.terminalViews.existing(id)!
        cached[id] = (view, view.handle!, view.bounds)
        remounted += 1
      }
      RunLoop.current.run(until: Date().addingTimeInterval(0.03))
    }
    assert(!timings.isEmpty && remounted > 0, "Switching must exercise cache reuse and remount")
    try checkRapidFocus(store: store, window: window)
    try checkInlineRename(store: store, window: window)
    try checkAutomaticFocusAcknowledgement(store: store, window: window)
    try checkServerRecovery(store: store, destinations: destinations, window: window)
    // A departing SwiftUI host may still receive layout. It must not steal the
    // pooled view back from its new destination or resize it to stale bounds.
    let view = store.terminalViews.existing(destinations[0].2.last!)!
    let old = TerminalSurfaceHost(terminal: view)
    old.frame.size = NSSize(width: 500, height: 400)
    view.desiredSize = old.bounds.size
    old.layout()
    let current = TerminalSurfaceHost(terminal: view)
    current.frame.size = NSSize(width: 600, height: 450)
    view.desiredSize = current.bounds.size
    current.layout()
    old.layout()
    assert(view.superview === current && view.bounds.size == current.bounds.size)

    timings.sort()
    print(
      "Cached workspace/tab layout: median \(timings[timings.count / 2]) ms, p95 \(timings.last!) ms"
    )
    print(
      "Native terminal tests passed: first-frame geometry, cached renderer reuse, and reparenting.")
    try checkUsageResetCache()
    try checkUsagePanel(store: Store())
    try checkReviewBadge(store: store, window: window)
    checkEmptyGroups(store: store, window: window)
    checkReconnectingMachine(store: store, window: window)
    checkWorkspaceHandoff(store: store, window: window)
    try checkWorktreeMembership(window: window, store: store)
    store.serverStatuses[""] = ServerStatus(
      running: true, compatible: true, build: "old", availableBuild: "new", updateAvailable: true,
      terminals: 2, error: nil)
    store.serverAction = ServerAction(endpoint: "", name: "Local", kind: .restart)
    try wait("server action sheet") { window.attachedSheet != nil }
    assert(window.attachedSheet?.sheetParent === window)
    store.serverAction = nil
    RunLoop.current.run(until: Date().addingTimeInterval(0.3))
    print("Server restart confirmation is attached to the Jam window.")
    checkSidebarAlignment(window: window, store: store)
    let details = NSHostingView(
      rootView: WarningDetails(
        text:
          "SSH setup check: ssh: connect to host dev-server port 22:\nOperation timed out\nConnection closed."
      ).frame(width: 332))
    details.frame = NSRect(x: 0, y: 0, width: 332, height: 200)
    window.contentView!.addSubview(details)
    RunLoop.current.run(until: Date().addingTimeInterval(0.15))
    assert(
      details.fittingSize.height > 30 && details.fittingSize.height <= 180,
      "Warning details were clipped to height \(details.fittingSize.height)")
    details.removeFromSuperview()
    try checkStoppedPaneFocusAndResume()
  }

  static func checkWorkspaceScrollIndicator() throws {
    let scroll = WorkspaceScrollView(frame: NSRect(x: 0, y: 0, width: 200, height: 200))
    scroll.documentView = NSView(frame: NSRect(x: 0, y: 0, width: 200, height: 1000))
    scroll.layoutSubtreeIfNeeded()
    assert(scroll.verticalScroller?.alphaValue == 0, "Workspace scrollbar starts hidden")
    guard
      let wheel = CGEvent(
        scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: -24, wheel2: 0,
        wheel3: 0), let event = NSEvent(cgEvent: wheel)
    else { throw NSError(domain: "Could not create a fixture scroll event", code: 1) }
    scroll.scrollWheel(with: event)
    assert(scroll.verticalScroller?.alphaValue == 1, "User scrolling reveals the scrollbar")
    try wait("workspace scrollbar fades when scrolling stops") {
      scroll.verticalScroller?.alphaValue == 0
    }
    for style in [NSScroller.Style.legacy, .overlay] {
      scroll.scrollerStyle = style
      for height: CGFloat in [100, 1000, 100] {
        scroll.documentView!.setFrameSize(NSSize(width: 200, height: height))
        scroll.tile()
        assert(
          scroll.contentView.frame.width == scroll.bounds.width,
          "The scrollbar must never consume the disclosure column")
      }
    }
  }

  static func checkTerminalEviction(pane: String) {
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 240, height: 160), styleMask: [.borderless],
      backing: .buffered, defer: false)
    let pool = TerminalViewPool()
    let old = TerminalSurfaceHost(terminal: pool.view(for: pane))
    window.contentView = old
    old.layout()
    assert(old.terminal.handle != nil)
    pool.retain(live: [pane], visible: [], capacity: 0)
    old.layout()
    old.terminal.prepareForDisplay()
    assert(old.terminal.handle == nil && old.terminal.superview == nil)
    let current = TerminalSurfaceHost(terminal: pool.view(for: pane))
    window.contentView = current
    current.layout()
    assert(current.terminal !== old.terminal && current.terminal.handle != nil)
    pool.retain(live: [], visible: [], capacity: 0)
  }

  static func checkOptionInput(view: TerminalNSView, window: NSWindow, send: (String) -> Void)
    throws
  {
    func capture() -> String { rpc(["Capture": ["pane": view.pane]])["Capture"] as? String ?? "" }
    for (mode, enable, disable) in [("SHELL", "", ""), ("TUI", #"\x1b[>1u"#, #"\x1b[<u"#)] {
      // Split the readiness marker so the shell's echoed command cannot satisfy the wait.
      send(
        "python3 -c 'import os,tty,termios;old=termios.tcgetattr(0);tty.setraw(0);"
          + "os.write(1,b\"\(enable)\");print(\"READY\"+\"\(mode)\",flush=True);"
          + "b=os.read(0,1)+os.read(0,1);os.write(1,b\"\(disable)\");"
          + "termios.tcsetattr(0,termios.TCSANOW,old);print(\"\(mode)BYTES\"+b.hex(),flush=True)'")
      try wait("ready for Option in " + mode) { capture().contains("READY" + mode) }
      for (code, base, text) in [(UInt16(19), "2", "@"), (UInt16(26), "7", "|")] {
        for type in [NSEvent.EventType.keyDown, .keyUp] {
          let event = NSEvent.keyEvent(
            with: type, location: .zero, modifierFlags: .option,
            timestamp: 0, windowNumber: window.windowNumber, context: nil,
            characters: text, charactersIgnoringModifiers: base, isARepeat: false, keyCode: code)!
          if type == .keyDown { view.keyDown(with: event) } else { view.keyUp(with: event) }
        }
      }
      try wait("layout-generated @ and pipe reach the PTY in " + mode, details: capture()) {
        capture().contains(mode + "BYTES407c")
      }
    }
    print("Option input passed: shell and enhanced keyboard modes received literal @ and |.")
  }

  static func checkTerminalMouseGestures() throws {
    let response = rpc(["CreateWorkspace": ["path": "/tmp", "name": "Mouse gestures"]])
    guard let state = response["State"] as? [String: Any],
      let workspaces = state["workspaces"] as? [[String: Any]],
      let workspace = workspaces.last?["id"] as? String,
      let panes = state["panes"] as? [[String: Any]],
      let pane = panes.first(where: { $0["workspace"] as? String == workspace })?["id"] as? String
    else { throw NSError(domain: "Could not create gesture fixture: \(response)", code: 1) }
    defer { _ = rpc(["WorkspaceClose": ["workspace": workspace, "group": false]]) }
    let rect = NSRect(x: 0, y: 0, width: 640, height: 220)
    let window = FocusTestWindow(
      contentRect: rect, styleMask: [.borderless],
      backing: .buffered, defer: false)
    window.keyStatus = true
    window.isReleasedWhenClosed = false
    let view = TerminalNSView(pane: pane)
    view.frame = rect
    let board = NSPasteboard.withUniqueName()
    defer {
      board.releaseGlobally()
      window.close()
    }
    view.copyPasteboard = board
    var selectionCopies = 0
    view.onSelectionCopy = { selectionCopies += 1 }
    var opened: [URL] = []
    view.openWebURL = {
      opened.append($0)
      return true
    }
    window.contentView = view
    window.makeFirstResponder(view)
    // The offscreen window does not claim PTY geometry from the daemon.
    let viewportColumns = Int(view.bounds.width / view.cellSize.width)
    let viewportRows = Int(view.bounds.height / view.cellSize.height)
    _ = rpc(["Resize": ["pane": pane, "cols": viewportColumns, "rows": viewportRows]])
    try wait("gesture terminal matches its window") {
      view.prepareForDisplay()
      view.render()
      return matchesGeometry(view)
    }
    func event(
      _ type: NSEvent.EventType, _ col: Int, _ row: Int = 0,
      _ flags: NSEvent.ModifierFlags = [], clicks: Int = 1
    ) -> NSEvent {
      let point = NSPoint(
        x: (CGFloat(col) + 0.5) * view.cellSize.width,
        y: rect.height - (CGFloat(row) + 0.5) * view.cellSize.height)
      return NSEvent.mouseEvent(
        with: type, location: view.convert(point, to: nil),
        modifierFlags: flags, timestamp: 0, windowNumber: window.windowNumber, context: nil,
        eventNumber: 0, clickCount: clicks, pressure: 1)!
    }
    func send(_ command: String) {
      _ = rpc(["Send": ["pane": pane, "data": Array((command + "\r").utf8)]])
    }
    try checkOptionInput(view: view, window: window, send: send)
    let link = "https://example.org/jam"
    send(
      #"printf '\033[2J\033[Hhttps://example.org/jam\r\n\033]8;;https://example.org/review\033\\Review\033]8;;\033\\\r\n'"#
    )
    try wait("gesture fixture rendered") {
      view.prepareForDisplay()
      let bytes = Data(view.action("link", 1, 1).utf8)
      let context = try? JSONSerialization.jsonObject(with: bytes) as? [String: Any]
      return context?["url"] as? String == "https://example.org/review"
    }
    view.mouseMoved(with: event(.mouseMoved, 4, 0, .control))
    let highlights = {
      view.layer?.sublayers?.compactMap { $0 as? CAShapeLayer }.filter { $0.zPosition == 100 } ?? []
    }
    assert(highlights().first?.path?.boundingBox.width == view.cellSize.width * CGFloat(link.count))
    view.mouseMoved(with: event(.mouseMoved, 4))
    assert(highlights().isEmpty)
    view.mouseDown(with: event(.leftMouseDown, 0))
    view.mouseDragged(with: event(.leftMouseDragged, link.count - 1))
    view.mouseUp(with: event(.leftMouseUp, link.count - 1))
    assert(
      board.string(forType: .string) == link,
      "Unexpected drag selection: \(String(describing: board.string(forType: .string)))")
    assert(selectionCopies == 1, "Automatic copy should show one confirmation")
    view.copy(nil)
    assert(selectionCopies == 1, "Manual Copy should not show a confirmation")
    for enabled in [false, true] {
      view.copyOnSelect = enabled
      board.clearContents()
      board.setString("unchanged", forType: .string)
      view.mouseDown(with: event(.leftMouseDown, 3, 1, clicks: 2))
      view.mouseUp(with: event(.leftMouseUp, 3, 1, clicks: 2))
      assert(
        view.selectedText() == "Review",
        "Double-click should select the displayed word inside an OSC 8 link")
      assert(board.string(forType: .string) == (enabled ? "Review" : "unchanged"))
      assert(selectionCopies == (enabled ? 2 : 1))
    }
    view.mouseDown(with: event(.leftMouseDown, 4, 0, .control))
    view.mouseUp(with: event(.leftMouseUp, 4, 0, .control))
    view.rightMouseDown(with: event(.rightMouseDown, 1, 1, .control))
    view.rightMouseUp(with: event(.rightMouseUp, 1, 1, .control))
    assert(opened.map(\.absoluteString) == [link, "https://example.org/review"])
    assert(TerminalTarget.web(URL(string: "file:///etc/hosts")) == nil)
    var clicked: PreviewLocation?
    view.previewLocation = { clicked = $0 }
    send(#"printf '\033[2J\033[H/tmp/example.log:42:3\r\n'"#)
    try wait("file gesture fixture rendered") {
      view.hover.hit(
        NSPoint(x: view.cellSize.width * 5, y: rect.height - view.cellSize.height / 2))?.destination
        == .file(PreviewLocation(path: "/tmp/example.log", line: 42, column: 3))
    }
    view.mouseDown(with: event(.leftMouseDown, 5, 0, .control))
    view.mouseUp(with: event(.leftMouseUp, 5, 0, .control))
    assert(clicked == PreviewLocation(path: "/tmp/example.log", line: 42, column: 3))
    // A mouse-reporting app supplies different clipboard text on button release.
    // Clear scrollback too so wrapped shell input cannot extend the first word.
    let app = """
      import os, tty
      tty.setraw(0)
      def write(s): os.write(1, s.encode())
      write('\\x1b[2J\\x1b[3J\\x1b[HDrag here\\r\\n/tmp/example.log:5:2\\x1b[?1002h\\x1b[?1006h')
      for number in range(1, 4):
          while os.read(0, 1) != b'm': pass
          write('\\x1b]52;c;ZnJvbSBhcHA=\\x07\\x1b[3;1Hrelease' + str(number))
      write('\\x1b[?1002l\\x1b[?1006l\\r\\n')
      """
    let encoded = Data(app.utf8).base64EncodedString()
    send("python3 -c \"import base64; exec(base64.b64decode('\(encoded)'))\"; stty sane")
    try wait("mouse reporting enabled") {
      view.render()
      return view.meta["mouse"] as? Bool == true
    }
    clicked = nil
    view.rightMouseDown(with: event(.rightMouseDown, 5, 1, .control))
    view.rightMouseUp(with: event(.rightMouseUp, 5, 1, .control))
    assert(clicked == PreviewLocation(path: "/tmp/example.log", line: 5, column: 2))
    func line(_ row: Int = 0) -> String {
      let raw = view.action("text_at", 0, Int32(row))
      let context = try? JSONSerialization.jsonObject(with: Data(raw.utf8)) as? [String: Any]
      return context?["line"] as? String ?? ""
    }
    for (index, clicks) in [1, 2, 2].enumerated() {
      let enabled = index != 1
      view.copyOnSelect = enabled
      let confirmations = selectionCopies
      board.clearContents()
      board.setString("unchanged", forType: .string)
      view.mouseDown(with: event(.leftMouseDown, 0, clicks: clicks))
      if clicks == 1 { view.mouseDragged(with: event(.leftMouseDragged, 3)) }
      view.mouseUp(with: event(.leftMouseUp, clicks == 2 ? 0 : 3, clicks: clicks))
      try wait("application received release and replied") {
        view.render()
        return line(2).hasPrefix("release\(index + 1)")
          && board.string(forType: .string) == (enabled ? "from app" : "unchanged")
      }
      if clicks == 2 { assert(view.selectedText() == "Drag") }
      assert(selectionCopies == confirmations + (enabled ? 1 : 0))
      if index == 0 {
        view.mouseDown(with: event(.leftMouseDown, 1, 0, .shift, clicks: 2))
        view.mouseUp(with: event(.leftMouseUp, 1, 0, .shift, clicks: 2))
        assert(board.string(forType: .string) == "Drag" && view.selectedText() == "Drag")
      }
    }

    send(#"for i in $(seq 1 400); do printf 'ROW%03d payload\n' "$i"; done"#)
    func topRow() -> Int? {
      let text = line()
      return text.hasPrefix("ROW") ? Int(text.dropFirst(3).prefix(3)) : nil
    }
    try wait("numbered shell output") {
      view.render()
      return topRow() != nil && view.screenText.contains("ROW400")
    }
    func wheel(_ lines: Int32) throws {
      guard
        let scroll = CGEvent(
          scrollWheelEvent2Source: nil, units: .line, wheelCount: 1, wheel1: lines, wheel2: 0,
          wheel3: 0), let input = NSEvent(cgEvent: scroll)
      else { throw NSError(domain: "Could not create selection wheel event", code: 1) }
      view.scrollWheel(with: input)
    }
    func rowText(_ n: Int) -> String { String(format: "ROW%03d payload", n) }
    for direction: Int32 in [1, -1] {
      let start = topRow()!
      view.mouseDown(with: event(.leftMouseDown, 0, 3))
      view.mouseDragged(with: event(.leftMouseDragged, 5, 4))
      try wheel(24 * direction)
      try wait("wheel moved more than one viewport") {
        view.render()
        return topRow().map { abs($0 - start) > viewportRows } ?? false
      }
      let anchor = start + 3
      let end = topRow()! + 4
      view.mouseUp(with: event(.leftMouseUp, 5, 4))
      var rows = (min(anchor, end)...max(anchor, end)).map(rowText)
      if end < anchor {
        rows[0] = String(rows[0].dropFirst(5))
        rows[rows.count - 1] = "R"
      } else {
        rows[rows.count - 1] = String(rows.last!.prefix(6))
      }
      assert(board.string(forType: .string) == rows.joined(separator: "\n"))
    }

    let bottom = topRow()!
    try wheel(24)
    try wait("history on both sides of viewport") {
      view.render()
      return topRow().map { $0 < bottom - 4 } ?? false
    }
    for edge in [-1, viewportRows + 1] {
      let start = topRow()!
      view.mouseDown(with: event(.leftMouseDown, 0, 3))
      view.mouseDragged(with: event(.leftMouseDragged, 0, edge))
      try wait("stationary edge drag scrolls repeatedly") {
        view.render()
        guard let row = topRow() else { return false }
        return edge < 0 ? row < start - 2 : row > start + 2
      }
      view.mouseUp(with: event(.leftMouseUp, 0, edge))
      let copied = view.selectedText()
      assert(board.string(forType: .string) == copied)
      RunLoop.current.run(until: Date().addingTimeInterval(0.12))
      view.render()
      let stopped = topRow()!
      let end = edge < 0 ? stopped : stopped + viewportRows - 1
      let anchor = start + 3
      let rows = (min(anchor, end)..<max(anchor, end)).map(rowText) + ["R"]
      assert(copied == rows.joined(separator: "\n"))
      RunLoop.current.run(until: Date().addingTimeInterval(0.15))
      view.render()
      assert(topRow() == stopped, "Edge scrolling continued after release")
    }
    print("Client drag-copy, quick toast events, OSC 52 and hyperlink gestures passed")
  }

  static func checkOptimisticSplit() throws {
    let terminal = TerminalNSView(pane: "animation-fixture")
    let host = TerminalSurfaceHost(terminal: terminal)
    terminal.desiredSize = CGSize(width: 460, height: 260)
    for width in [730.0, 630.0, 530.0, 460.0] {
      host.setFrameSize(CGSize(width: width, height: 360))
      host.layout()
      assert(terminal.bounds.size == terminal.desiredSize)
      assert(terminal.frame.maxY == host.bounds.maxY)
    }

    let store = Store()
    let directory = ProcessInfo.processInfo.environment["JAM_STATE_DIR"]!
    apply(rpc(["CreateWorkspace": ["path": directory, "name": "Split fixture"]]), to: store)
    let workspace = store.workspaces.last!
    defer { _ = rpc(["WorkspaceClose": ["workspace": workspace.id, "group": false]]) }
    let tab = workspace.tabs[0]
    let source = tab.root.ids[0]
    store.select(workspace.id, tab: tab.id, pane: source)
    let window = FocusTestWindow(
      contentRect: NSRect(x: -3000, y: -3000, width: 1100, height: 700),
      styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    let hosting = NSHostingController(rootView: ServerSheetFixture(store: store))
    window.titleVisibility = .hidden
    window.styleMask.insert(.fullSizeContentView)
    window.toolbarStyle = .unifiedCompact
    hosting.sceneBridgingOptions = .toolbars
    hosting.sizingOptions = []
    window.contentViewController = hosting
    window.setContentSize(NSSize(width: 1100, height: 700))
    window.toolbar?.isVisible = true
    window.makeKeyAndOrderFront(nil)
    let application = NSApplication.shared
    application.activate(ignoringOtherApps: true)
    defer { window.orderOut(nil) }
    try wait("split fixture owns PTY geometry") { application.isActive && window.isKeyWindow }
    try wait(
      "initial terminal is wide enough to split",
      details:
        "Pane size \(String(describing: store.paneSizes[source])), window \(window.frame), "
        + "current tab \(store.tab), focus \(store.focus)"
    ) {
      guard let view = store.terminalViews.existing(source) else { return false }
      return view.desiredSize != nil && matchesGeometry(view) && store.canSplit(false, pane: source)
    }
    let view = store.terminalViews.existing(source)!
    let originalWidth = view.desiredSize!.width

    let replyGate = DispatchSemaphore(value: 0)
    var gateReleased = false
    defer { if !gateReleased { replyGate.signal() } }
    endpointQueue("").async { replyGate.wait() }
    store.split(false)
    let pending = store.pendingPaneSplits[tab.id]!
    assert(store.currentTab?.root.ids == [source])
    assert(pending.preview(in: tab.root).ids == [source, pending.placeholder])
    assert(store.focus == source && store.panes[pending.placeholder] == nil)
    store.split(true)
    assert(store.pendingPaneSplits[tab.id]?.placeholder == pending.placeholder)
    try wait("optimistic pane layout and destination terminal size") {
      guard let width = view.desiredSize?.width, width < originalWidth * 0.55 else { return false }
      return view.meta["cols"] as? Int == Int(width / view.cellSize.width)
    }
    assert(store.currentTab?.root.ids == [source], "Preview must precede server confirmation")
    assert(store.terminalViews.existing(pending.placeholder) == nil)
    replyGate.signal()
    gateReleased = true

    try wait("split confirmation") { store.pendingPaneSplits[tab.id] == nil }
    let committed = store.currentTab!.root
    let created = pending.createdPane(in: committed)!
    assert(committed.ids == [source, created] && store.focus == created)
    assert(pending.preview(in: committed).ids == committed.ids)

    // The pane visible in the client can have already been closed by a second client.
    _ = rpc(["Close": ["pane": created]])
    store.paneSizes[created] = CGSize(width: 640, height: 480)
    store.split(true)
    let rejected = store.pendingPaneSplits[tab.id]!
    assert(rejected.preview(in: committed).ids == [source, created, rejected.placeholder])
    try wait("split rejection") { store.pendingPaneSplits[tab.id] == nil }
    assert(!store.error.isEmpty && store.panes[rejected.placeholder] == nil)
    assert(store.currentTab?.root.ids.contains(rejected.placeholder) == false)

    apply(rpc(["Split": ["pane": source, "vertical": true]]), to: store)
    let middle = store.currentTab!.root.ids.last!
    apply(rpc(["Split": ["pane": middle, "vertical": true]]), to: store)
    let bottom = store.currentTab!.root.ids.last!
    store.select(workspace.id, tab: tab.id, pane: bottom)
    store.execute("close_pane")
    assert(store.focus == middle, "Closing a pane should immediately focus its closest neighbor")
    try wait("close confirmation preserves adjacent pane focus") {
      store.pendingLayoutEdits.isEmpty && store.panes[bottom] == nil && store.focus == middle
    }
    print("Optimistic split passed with a delayed reply, confirmation, and rejection.")
  }

  static func checkRapidClose() throws {
    let store = Store()
    let path = ProcessInfo.processInfo.environment["JAM_STATE_DIR"]!
    apply(rpc(["CreateWorkspace": ["path": path, "name": "Close fixture"]]), to: store)
    let workspace = store.workspaces.last!
    defer { _ = rpc(["WorkspaceClose": ["workspace": workspace.id, "group": false]]) }
    let tab = workspace.tabs[0]
    store.select(workspace.id, tab: tab.id)
    for level in 0..<5 {
      for id in store.visiblePaneIDs {
        if store.visiblePaneIDs.count == 20 { break }
        apply(rpc(["Split": ["pane": id, "vertical": level.isMultiple(of: 2)]]), to: store)
      }
    }
    let original = store.visiblePaneIDs
    assert(original.count == 20)
    store.select(workspace.id, tab: tab.id, pane: original.last!)
    let snapshot = rpc("State")
    let gate = DispatchSemaphore(value: 0)
    endpointQueue("").async { gate.wait() }
    var released = false
    defer { if !released { gate.signal() } }
    for count in (2...20).reversed() {
      store.execute("close_pane")
      let visible = store.visiblePaneIDs
      assert(visible.count == count - 1 && visible.contains(store.focus))
    }
    let survivor = store.focus
    assert(store.pendingLayoutEdits.count == 19)
    apply(snapshot, to: store)
    assert(store.visiblePaneIDs == [survivor] && store.focus == survivor)
    var visits = 0
    let probe = LayoutEdit(
      endpoint: "", request: [:], drag: nil,
      preview: { _ in
        visits += 1
        return true
      }, complete: { _ in })
    store.pendingLayoutEdits.append(probe)
    for _ in 0..<20 {
      assert(store.visiblePaneIDs == [survivor])
      _ = store.displayedWorkspaces
    }
    assert(visits == 1, "Reading the same layout must not replay every unconfirmed edit")
    store.pendingLayoutEdits.removeLast()
    gate.signal()
    released = true
    try wait("burst of closes reconciles with the daemon") {
      store.pendingLayoutEdits.isEmpty && store.visiblePaneIDs == [survivor]
        && store.focus == survivor && store.panes[original.last!] == nil
    }
    assert(store.error.isEmpty)
  }

  static func checkTabCloseSelection() throws {
    let store = Store()
    let path = ProcessInfo.processInfo.environment["JAM_STATE_DIR"]!
    apply(rpc(["CreateWorkspace": ["path": path, "name": "Tab close fixture"]]), to: store)
    let workspace = store.workspaces.last!.id
    defer { _ = rpc(["WorkspaceClose": ["workspace": workspace, "group": false]]) }
    for _ in 0..<3 { apply(rpc(["NewTab": ["workspace": workspace]]), to: store) }
    let tabs = store.workspaces.last!.tabs
    assert(tabs.count == 4)
    store.select(workspace, tab: tabs[1].id)
    let snapshot = rpc("State")
    let gate = DispatchSemaphore(value: 0)
    endpointQueue("").async { gate.wait() }
    var released = false
    defer { if !released { gate.signal() } }
    store.execute("close_pane")
    assert(store.tab == tabs[2].id && store.focus == tabs[2].root.ids.first)
    apply(snapshot, to: store)
    assert(store.tab == tabs[2].id)
    store.closeTab(tabs[0])
    assert(store.tab == tabs[2].id && store.focus == tabs[2].root.ids.first)
    store.select(workspace, tab: tabs[3].id)
    store.execute("close_pane")
    assert(store.tab == tabs[2].id && store.focus == tabs[2].root.ids.first)
    gate.signal()
    released = true
    try wait("tab selection after queued closes") { store.pendingLayoutEdits.isEmpty }
    assert(store.current?.tabs.map(\.id) == [tabs[2].id] && store.tab == tabs[2].id)
    assert(store.error.isEmpty)
  }

  static func checkWorkspaceRemoval() throws {
    let store = Store()
    let endpoint = "slow-test"
    store.remotes = [RemoteMachine(id: endpoint, name: "Remote", destination: "unused")]
    store.loadedRemotes.insert(endpoint)
    let root = endpoint + "|project"
    let child = endpoint + "|checkout"
    let pane = endpoint + "|pane"
    store.remoteMessages[endpoint] = "Connected"
    let parentRow: [String: Any] = ["id": root, "name": "Project", "tabs": []]
    let childRow: [String: Any] = [
      "id": child, "name": "Checkout", "parent": root,
      "tabs": [["id": endpoint + "|tab", "root": ["Leaf": pane]]],
    ]
    func snapshot(_ revision: Int, exited: Bool = false) -> [String: Any] {
      [
        "revision": revision, "workspaces": [parentRow, childRow],
        "panes": [["id": pane, "workspace": child, "exited": exited]],
      ]
    }
    store.apply(snapshot(1), endpoint: endpoint)
    store.select(child)
    let workspace = store.current!
    let window = NSWindow(
      contentRect: NSRect(x: -3000, y: -3000, width: 280, height: 500),
      styleMask: [.titled], backing: .buffered, defer: false)
    window.contentView = NSHostingView(rootView: WorkspaceSidebar(store: store))
    window.orderFront(nil)
    defer { window.orderOut(nil) }
    try wait("checkout row visible") { findSidebar(in: window)?.coordinator?.items[child] != nil }
    let outline = sidebar(in: window)
    func checkoutCell() -> WorkspaceCell {
      let row = outline.row(forItem: outline.coordinator!.items[child]!)
      return outline.view(atColumn: 0, row: row, makeIfNecessary: true) as! WorkspaceCell
    }
    func icon(_ cell: WorkspaceCell) -> NSImageView {
      cell.subviews.compactMap { $0 as? NSImageView }.first!
    }
    let originalIcon = icon(checkoutCell()).frame
    assert(!originalIcon.isEmpty && !icon(checkoutCell()).isHidden)
    let gate = DispatchSemaphore(value: 0)
    let final: [String: Any] = ["revision": 3, "workspaces": [parentRow], "panes": []]
    store.beginWorkspaceRemoval(workspace, action: .delete(force: false)) { request, machine in
      assert(machine == endpoint)
      if (request as? [String: Any])?["WorktreeRemove"] != nil {
        return ["Operation": ["id": "operation", "done": false]]
      }
      if (request as? [String: Any])?["Operation"] != nil {
        precondition(gate.wait(timeout: .now() + 3) == .success)
        return ["Operation": ["id": "operation", "done": true, "workspace": child]]
      }
      assert(request as? String == "State")
      return ["State": final]
    }
    assert(store.currentRemoval?.showsSpinner == false && store.visiblePaneIDs.isEmpty)
    store.beginWorkspaceRemoval(workspace, action: .delete(force: false)) { _, _ in
      fatalError("Submitted the same removal twice")
    }
    store.apply(snapshot(2, exited: true), endpoint: endpoint)
    assert(store.currentTab == nil && store.selected == child && store.focus == pane)
    RunLoop.current.run(until: Date().addingTimeInterval(0.1))
    assert(store.currentRemoval?.showsSpinner == false)
    assert(!icon(checkoutCell()).isHidden)
    try wait("delete spinner replaces the checkout icon") {
      let cell = checkoutCell()
      cell.layoutSubtreeIfNeeded()
      guard let spinner = cell.subviews.compactMap({ $0 as? NSProgressIndicator }).first else {
        return false
      }
      return icon(cell).isHidden && !spinner.isHidden && spinner.frame == originalIcon
        && spinner.accessibilityLabel() == "Deleting checkout"
    }
    let item = outline.coordinator!.items[child]!
    let row =
      outline.rowView(atRow: outline.row(forItem: item), makeIfNecessary: true) as! WorkspaceRow
    assert(row.status == store.activityStatus(for: workspace).rawValue)
    let cell = checkoutCell()
    let spinner = cell.subviews.compactMap { $0 as? NSProgressIndicator }.first!
    store.remoteMessages[endpoint] = "Disconnected"
    outline.coordinator!.update(outline)
    try wait("inactive removal fades out") {
      !row.live && row.toolTip == nil && !icon(cell).isHidden && spinner.alphaValue == 0
    }
    store.remoteMessages[endpoint] = "Connected"
    outline.coordinator!.update(outline)
    try wait("pending operation resumes in place") {
      row.live && icon(cell).isHidden && spinner.alphaValue == 1 && spinner.frame == originalIcon
    }
    assert(store.displayedWorkspaces.contains { $0.id == child })
    store.select("jam")
    assert(store.currentRemoval == nil && !store.visiblePaneIDs.isEmpty)
    gate.signal()
    try wait("remote checkout removed") { store.workspaceRemovals.isEmpty }
    assert(store.selected == "jam" && !store.displayedWorkspaces.contains { $0.id == child })
    store.apply(snapshot(2), endpoint: endpoint)
    assert(!store.workspaces.contains { $0.id == child })

    store.apply(snapshot(4), endpoint: endpoint)
    store.select(child)
    let project = store.workspaces.first { $0.id == root }!
    let rollback = snapshot(4)
    store.beginWorkspaceRemoval(project, action: .close(group: true)) { request, machine in
      assert(machine == endpoint)
      if request as? String == "State" { return ["State": rollback] }
      assert((request as? [String: [String: Any]])?["WorkspaceClose"]?["group"] as? Bool == true)
      return ["error": "Fixture close failed"]
    }
    assert(store.currentRemoval != nil && store.visiblePaneIDs.isEmpty)
    assert(store.workspaceRemovals.count == 2)
    try wait("failed group close restored") { store.workspaceRemovals.isEmpty }
    assert(store.selected == child && store.visiblePaneIDs == [pane] && store.focus == pane)
    try wait("restored checkout icon") { !icon(checkoutCell()).isHidden }
    assert(store.error == "Fixture close failed")

    let message = WarningContent(
      "Could not resume: Codex response is too large\n\u{1b}[31mwarning\u{1b}[0m")
    assert(!message.summary.contains("another saved session"))
    assert(message.details?.hasSuffix("\nwarning") == true)
    print(
      "Workspace removal passed delayed delete, duplicate click, navigation, and group rollback.")
  }

  static func checkManagedResume() throws {
    let store = Store()
    let directory = ProcessInfo.processInfo.environment["JAM_STATE_DIR"]!
    apply(rpc(["CreateWorkspace": ["path": directory, "name": "Resume fixture"]]), to: store)
    let workspace = store.workspaces.last!
    defer { _ = rpc(["WorkspaceClose": ["workspace": workspace.id, "group": false]]) }
    let response = rpc([
      "Coordination": ["action": "start", "workspace": workspace.id, "provider": "claude"]
    ])
    guard let started = (response["Coordination"] as? [String: Any])?["agent"] as? [String: Any],
      let id = started["id"] as? String, let pane = started["pane"] as? String
    else { throw NSError(domain: "Could not start fixture agent: \(response)", code: 1) }
    func screen() -> String { rpc(["Capture": ["pane": pane]])["Capture"] as? String ?? "" }
    try wait("managed agent launched", timeout: 15, details: screen()) {
      screen().contains("fixture agent ready")
    }
    assert(rpc(["Coordination": ["action": "pause", "agent": id]])["Coordination"] != nil)
    apply(rpc("State"), to: store)
    assert(store.panes[pane]?.needsResume == true)
    assert(store.panes[pane].flatMap { store.resumeState(for: $0) } == .managed(id))
    let replyGate = DispatchSemaphore(value: 0)
    endpointQueue("").async { replyGate.wait() }
    store.restartPane(pane)
    assert(store.restartingPanes.contains(pane) && store.panes[pane]?.needsResume == true)
    replyGate.signal()
    try wait("managed resume refreshes pane state without polling") {
      !store.restartingPanes.contains(pane)
    }
    assert(
      store.error.isEmpty && store.panes[pane]?.needsResume == false,
      "Managed resume failed: \(store.error), pane needs resume: \(String(describing: store.panes[pane]?.needsResume))"
    )
    print("Managed resume keeps the pane pending through the state refresh.")
  }

  static func checkStoppedPaneFocusAndResume() throws {
    let store = Store()
    let directory = ProcessInfo.processInfo.environment["JAM_STATE_DIR"]!
    apply(rpc(["NewWorkspace": ["path": directory]]), to: store)
    let workspace = store.workspaces.last!
    let stopped = workspace.tabs[0].root.ids[0]
    apply(rpc(["Split": ["pane": stopped, "vertical": false]]), to: store)
    let live = store.panes.values.first {
      $0.id != stopped && store.workspaces.last!.tabs[0].root.ids.contains($0.id)
    }!.id
    let session = UUID().uuidString.lowercased()
    let fixture = URL(fileURLWithPath: directory).appendingPathComponent("manual-claude")
    try FileManager.default.createDirectory(at: fixture, withIntermediateDirectories: true)
    let event = ["hook_event_name": "SessionStart", "session_id": session]
    try JSONSerialization.data(withJSONObject: event).write(
      to: fixture.appendingPathComponent("hook.json"))
    let script = #"""
      "${JAM_DAEMON%/*}/jam" skill context --agent claude < manual-claude/hook.json
      read -r line
      """#
    try script.write(to: fixture.appendingPathComponent("start"), atomically: true, encoding: .utf8)
    _ = rpc([
      "Send": [
        "pane": stopped,
        "data": Array("\"$JAM_FIXTURE_FOREGROUND_CLAUDE\" manual-claude/start\r".utf8),
      ]
    ])
    var agent: String?
    try wait(
      "foreground Claude session registered",
      details: rpc(["Capture": ["pane": stopped]])["Capture"] as? String ?? ""
    ) {
      let board = rpc(["Coordination": ["action": "list"]])["Coordination"] as? [String: Any]
      let agents = board?["agents"] as? [[String: Any]] ?? []
      let record = agents.first {
        $0["pane"] as? String == stopped && $0["session"] as? String == session
      }
      agent = record?["id"] as? String
      return agent != nil && record?["verified_launch"] as? Bool == false
    }
    guard let agent else { throw NSError(domain: "Missing foreground Claude session", code: 1) }
    assert(rpc(["Coordination": ["action": "pause", "agent": agent]])["error"] == nil)
    try wait("stopped agent record") {
      apply(rpc("State"), to: store)
      return store.panes[stopped]?.exited == true
    }
    assert(store.resumeState(for: store.panes[stopped]!) == .manual("claude --resume " + session))
    assert(
      StoppedAgentResume(["id": agent, "session": "--invalid"], provider: "claude")
        == .manual("claude --resume"))
    store.restartPane(stopped)
    assert(store.restartingPanes.isEmpty && store.error.isEmpty)
    store.select(workspace.id, pane: live)
    let window = FocusTestWindow(
      contentRect: NSRect(x: -3200, y: -3200, width: 800, height: 400),
      styleMask: [.titled], backing: .buffered, defer: false)
    window.keyStatus = true
    window.contentView = NSHostingView(
      rootView: HStack(spacing: 0) {
        PaneCard(id: stopped)
        PaneCard(id: live)
      }.environmentObject(store))
    window.orderFront(nil)
    defer { window.orderOut(nil) }
    try wait("live sibling attached") { store.terminalViews.existing(live)?.window === window }
    let liveView = store.terminalViews.existing(live)!
    assert(window.makeFirstResponder(liveView) && window.firstResponder === liveView)
    // Click empty space well outside the label and controls on the stopped pane.
    let click = NSPoint(x: 24, y: 45)
    assert(store.focus == live)
    let hit = window.contentView!.hitTest(window.contentView!.convert(click, from: nil))
    assert(hit != nil)
    for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
      window.sendEvent(
        NSEvent.mouseEvent(
          with: type, location: click, modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!)
    }
    try wait("stopped pane receives click and keyboard focus") {
      store.focus == stopped && window.firstResponder === hit
    }
    assert(store.enabled("close_pane"))
    store.execute("close_pane")
    try wait("close shortcut removes only the stopped pane") {
      store.panes[stopped] == nil && store.panes[live]?.exited == false
    }
    print(
      "Stopped split pane accepts focus and closes independently. Unknown launch permissions show manual resume."
    )
  }

  static func checkRapidFocus(store: Store, window: FocusTestWindow) throws {
    let workspace = store.workspaces.first { $0.tabs.contains { $0.root.ids.count == 2 } }!
    let tab = workspace.tabs.first { $0.root.ids.count == 2 }!
    let panes = tab.root.ids
    store.select(workspace.id, tab: tab.id)
    window.keyStatus = true
    defer { window.keyStatus = nil }
    try wait("two attached focus targets") {
      panes.allSatisfy { store.terminalViews.existing($0)?.window === window }
    }
    let gate = DispatchSemaphore(value: 0)
    endpointQueue("").async { gate.wait() }
    defer { gate.signal() }
    var samples: [Double] = []
    for click in 0..<80 {
      let pane = panes[click % 2]
      let terminal = store.terminalViews.existing(pane)!
      let event = NSEvent.mouseEvent(
        with: .leftMouseDown, location: terminal.convert(NSPoint(x: 12, y: 12), to: nil),
        modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
        context: nil, eventNumber: click, clickCount: 1, pressure: 1)!
      let start = ProcessInfo.processInfo.systemUptime
      terminal.mouseDown(with: event)
      assert(store.focus == pane && window.firstResponder === terminal)
      samples.append((ProcessInfo.processInfo.systemUptime - start) * 1000)
    }
    samples.sort()
    print(
      "Rapid mouse-down to local responder with stalled control RPCs: p95 \(samples[75]) ms, p99 \(samples[79]) ms."
    )
  }

  static func checkAutomaticFocusAcknowledgement(store: Store, window: NSWindow) throws {
    let focusWindow = window as! FocusTestWindow
    focusWindow.keyStatus = true
    defer { focusWindow.keyStatus = nil }
    let workspace = store.workspaces[0]
    let tab = workspace.tabs.first { $0.root.ids.count > 1 }!
    let target = tab.root.ids[0]
    let sibling = tab.root.ids[1]
    store.select(store.workspaces[1].id)
    try wait("focus away from target") { store.focus != target }
    func markDone() {
      for pane in [target, sibling] { _ = rpc(["Status": ["pane": pane, "state": "done"]]) }
      apply(rpc("State"), to: store)
    }
    func status(_ pane: String) -> String? {
      let state = rpc("State")["State"] as? [String: Any]
      return (state?["panes"] as? [[String: Any]])?.first { $0["id"] as? String == pane }?["status"]
        as? String
    }
    markDone()
    store.select(workspace.id, tab: tab.id, pane: target)
    try wait("automatic pane focus acknowledges status") { status(target) == "unknown" }
    assert(status(sibling) == "done", "Focusing one pane cleared another pane's unread status")
    markDone()
    store.select(workspace.id, tab: tab.id, pane: target)
    try wait("reselecting focused pane acknowledges status") { status(target) == "unknown" }
    assert(status(sibling) == "done")
    focusWindow.keyStatus = false
    markDone()
    store.terminalViews.existing(target)!.acknowledgeFocus()
    assert(status(target) == "done", "An inactive window cleared unread status")
    focusWindow.keyStatus = true
    store.focusTerminal()
    try wait("foreground focus acknowledges status") { status(target) == "unknown" }
    print(
      "Automatic focus acknowledges only the selected pane, including repeated workspace selection."
    )
  }

  static func checkImageClipboard() throws {
    let board = NSPasteboard(name: NSPasteboard.Name("jam.image-test.\(UUID())"))
    defer { board.releaseGlobally() }
    board.setString("plain text", forType: .string)
    assert(!TerminalClipboard.hasImage(board))
    let textOnly = try TerminalClipboard.image(board)
    assert(textOnly == nil)
    let bitmap = NSBitmapImageRep(
      bitmapDataPlanes: nil, pixelsWide: 1, pixelsHigh: 1, bitsPerSample: 8,
      samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
      colorSpaceName: .deviceRGB, bytesPerRow: 4, bitsPerPixel: 32)!
    bitmap.bitmapData!.initialize(repeating: 255, count: 4)
    let png = bitmap.representation(using: .png, properties: [:])!
    board.clearContents()
    board.setData(png, forType: .png)
    board.setString("ignored image label", forType: .string)
    assert(TerminalClipboard.hasImage(board))
    let original = try TerminalClipboard.image(board)
    assert(original == png, "Image data must take precedence over its text representation")
    board.clearContents()
    board.setData(bitmap.tiffRepresentation!, forType: .tiff)
    let converted = try TerminalClipboard.image(board)!
    assert(converted.starts(with: [137, 80, 78, 71, 13, 10, 26, 10]))
    assert(TerminalClipboard.quotedPath("/tmp/a'b.png") == "'/tmp/a'\\''b.png' ")
    board.clearContents()
    board.setData(Data(count: TerminalClipboard.maximumImageBytes + 1), forType: .png)
    do {
      _ = try TerminalClipboard.image(board)
      assertionFailure("Oversized clipboard image was accepted")
    } catch TerminalClipboard.ImageError.tooLarge {}
    print("Clipboard images passed: PNG, TIFF, text precedence, quoting, and size limit.")
  }

  static func toolbarTabs(_ window: NSWindow) -> [TabDragView] {
    func tabs(in view: NSView) -> [TabDragView] {
      if let tab = view as? TabDragView { return [tab] }
      return view.subviews.flatMap(tabs)
    }
    return window.toolbar?.visibleItems?.compactMap(\.view).flatMap(tabs) ?? []
  }

  static func checkTabStrip(store: Store, window: NSWindow, workspace: String) throws {
    let ids = store.workspaces.first { $0.id == workspace }!.tabs.map(\.id)
    store.select(workspace, tab: ids[0])
    try wait("tab strip controls") {
      toolbarTabs(window).count == 2 && store.canMoveTabs && !store.busy
    }
    func tab(_ id: String) -> TabDragView { toolbarTabs(window).first { $0.tabID == id }! }
    func frame(_ view: NSView) -> NSRect { view.convert(view.bounds, to: nil) }
    func mouse(_ type: NSEvent.EventType, _ x: CGFloat, _ y: CGFloat) -> NSEvent {
      NSEvent.mouseEvent(
        with: type, location: NSPoint(x: x, y: y), modifierFlags: [],
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
        context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
    }
    let sizes = ids.map { frame(tab($0)) }
    for id in ids.reversed() {
      let view = tab(id)
      let rect = frame(view)
      window.sendEvent(mouse(.leftMouseDown, rect.midX, rect.midY))
      window.sendEvent(mouse(.leftMouseUp, rect.midX, rect.midY))
      try wait("first click selects its tab and terminal") {
        store.tab == id && (window.firstResponder as? TerminalNSView)?.pane == store.focus
      }
      assert(ids.map { frame(tab($0)) } == sizes, "Selecting a tab shifted the row")
    }
    func moveLast(cancel: Bool) throws {
      let source = tab(ids[1])
      let from = frame(source)
      let sidebarX = sizes[0].minX - 80
      let sidebarY = from.midY - 100
      source.mouseDown(with: mouse(.leftMouseDown, from.midX, from.midY))
      source.mouseDragged(with: mouse(.leftMouseDragged, sidebarX, sidebarY))
      guard let ghost = source.ghost else {
        throw NSError(domain: "Missing tab drag preview", code: 1)
      }
      try wait("tab drag dims the preview") { abs(ghost.preview.alphaValue - 0.75) < 0.01 }
      assert(abs(frame(ghost).midY - from.midY) <= 1, "Dragged tab left the title bar")
      assert(abs(frame(ghost).minX - sizes[0].minX) <= 2, "Dragged tab left its source strip")
      assert(store.tabDragIndex == 0)
      if cancel {
        source.keyDown(
          with: NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
            windowNumber: window.windowNumber, context: nil, characters: "\u{1B}",
            charactersIgnoringModifiers: "\u{1B}", isARepeat: false, keyCode: 53)!)
      }
      source.mouseUp(with: mouse(.leftMouseUp, sidebarX, sidebarY))
      assert(source.ghost == nil && store.draggingTab == nil)
      try wait("tab opacity after drop or Escape") { source.alphaValue == 1 }
      try wait("tab reorder ends in the source workspace") {
        store.pendingLayoutEdits.isEmpty
          && store.workspaces.first { $0.id == workspace }?.tabs.map(\.id)
            == (cancel ? ids : Array(ids.reversed()))
      }
    }
    try moveLast(cancel: true)
    try moveLast(cancel: false)
    // Restore the fixture used by the remaining workspace tests.
    apply(rpc(["MoveTab": ["tab": ids[0], "workspace": workspace, "index": 0]]), to: store)
    store.select(workspace, tab: ids[0])
    if CommandLine.arguments.contains("--tab-strip-only") {
      for _ in 3...15 { apply(rpc(["NewTab": ["workspace": workspace]]), to: store) }
      func onScreen(_ tab: TabDragView) -> NSRect { tab.bounds.intersection(tab.visibleRect) }
      let many = store.workspaces.first { $0.id == workspace }!.tabs
      let last = many.last!.id
      store.select(workspace, tab: last)
      try wait("selected final tab becomes fully visible") {
        guard let view = toolbarTabs(window).first(where: { $0.tabID == last }) else {
          return false
        }
        return view.bounds.width >= 80 && onScreen(view).width >= view.bounds.width - 1
      }
      let source = tab(last)
      let clip = source.enclosingScrollView!.contentView
      try wait(
        "strip fills available title bar",
        details: "clip \(frame(clip)) window \(window.frame)"
      ) {
        let visible = frame(clip)
        return visible.width > 0.72 * (window.frame.width - visible.minX)
      }
      let visible = frame(clip)
      let partial =
        toolbarTabs(window).first {
          onScreen($0).width > 5 && onScreen($0).width < $0.bounds.width - 1
        } ?? toolbarTabs(window).first { $0.tabID != last && onScreen($0).width > 5 }!
      let click = partial.convert(onScreen(partial), to: nil)
      window.sendEvent(mouse(.leftMouseDown, click.midX, click.midY))
      window.sendEvent(mouse(.leftMouseUp, click.midX, click.midY))
      try wait("click on visible portion selects and reveals its pane") {
        store.tab == partial.tabID && onScreen(partial).width >= partial.bounds.width - 1
          && (window.firstResponder as? TerminalNSView)?.pane == store.focus
      }
      let start = frame(partial)
      partial.mouseDown(with: mouse(.leftMouseDown, start.midX, start.midY))
      partial.mouseDragged(with: mouse(.leftMouseDragged, visible.minX, start.midY - 100))
      try wait(
        "holding a dragged tab at the left edge scrolls to the first tab",
        details:
          "clip \(clip.bounds), pointer \(visible.minX), tab \(start), dragging \(partial.dragging), index \(String(describing: store.tabDragIndex)), busy \(store.busy)"
      ) {
        clip.bounds.minX < 1 && store.tabDragIndex == 0
      }
      partial.mouseUp(with: mouse(.leftMouseUp, visible.minX, start.midY - 100))
      try wait("scroll-and-drop selects the first tab") {
        store.pendingLayoutEdits.isEmpty && store.current?.tabs.first?.id == partial.tabID
      }
    }
    print(
      "Tab strip passed: stable first-click selection, row-only drag, drop, Escape and overflow.")
  }

  static func checkInlineRename(store: Store, window: NSWindow) throws {
    func mouse(_ type: NSEvent.EventType, in view: NSView, point: NSPoint) -> NSEvent {
      NSEvent.mouseEvent(
        with: type, location: view.convert(point, to: nil), modifierFlags: [],
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
        context: nil, eventNumber: 0, clickCount: 2, pressure: 1)!
    }
    func liveEditor(_ stage: String, _ field: @escaping () -> InlineNameEditor?) throws -> (
      InlineNameEditor, NSTextView
    ) {
      try wait("inline rename focus: " + stage) { field()?.currentEditor() != nil }
      let editor = field()!
      let text = editor.currentEditor() as! NSTextView
      assert(
        text.selectedTextAttributes[.backgroundColor] as? NSColor == editor.theme.textHighlight)
      assert(text.selectedTextAttributes[.foregroundColor] as? NSColor == .black)
      text.setSelectedRange(NSRange(location: 1, length: 0))
      // Additional activation must not end the session or replace its selection.
      activateInlineEditor(editor)
      activateInlineEditor(editor)
      RunLoop.current.run(until: Date().addingTimeInterval(0.15))
      assert(
        editor.window === window && editor.currentEditor() === text,
        "Inline rename ended while acquiring focus")
      assert(
        text.selectedRange() == NSRange(location: 1, length: 0),
        "Repeated activation changed the editing selection")
      return (editor, text)
    }
    func enter(_ text: NSTextView, name: String) {
      text.insertText(
        name, replacementRange: NSRange(location: 0, length: (text.string as NSString).length))
      text.doCommand(by: #selector(NSResponder.insertNewline(_:)))
    }
    func openTabMenu(_ view: TabDragView, controlClick: Bool = false, keepOpen: Bool = false) throws
      -> NSMenu
    {
      RunLoop.current.run(until: Date().addingTimeInterval(0.24))
      let point = NSPoint(x: view.bounds.midX, y: view.bounds.midY)
      let event = NSEvent.mouseEvent(
        with: controlClick ? .leftMouseDown : .rightMouseDown,
        location: view.convert(point, to: nil), modifierFlags: controlClick ? .control : [],
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
        context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
      NSApp.sendEvent(event)
      var menu: NSMenu!
      try MainActor.assumeIsolated {
        try wait("tab opens the Jam context menu") { JamContextMenu.active != nil }
        menu = JamContextMenu.active!.menu
        if !keepOpen { JamContextMenu.active!.dismiss() }
      }
      assert(menu.item(withTitle: "Rename") != nil && menu.item(withTitle: "Close Tab") != nil)
      return menu
    }
    // An inline editor should acquire focus when its view joins the window.
    let unattached = TabDragView(frame: NSRect(x: 0, y: 0, width: 120, height: 28))
    unattached.label.stringValue = "New tab"
    unattached.theme = .warm
    var prematurelyFinished = false
    unattached.beginRename { _ in prematurelyFinished = true }
    assert(unattached.editor != nil && !prematurelyFinished)
    // A real new-tab rename takes the store's input gate before attachment.
    // Keep a queued terminal responder update from the rapid-focus test out.
    store.editingTab = "unattached-rename-fixture"
    window.contentView!.addSubview(unattached)
    let (_, newText) = try liveEditor("attached standalone field") { unattached.editor }
    newText.doCommand(by: #selector(NSResponder.cancelOperation(_:)))
    unattached.removeFromSuperview()
    store.editingTab = nil
    let workspace = store.workspaces[0].id
    let tab = store.workspaces[0].tabs[0].id
    store.select(workspace, tab: tab)
    let originalSize = window.frame.size
    for width: CGFloat in [1274, 800, 1024] {
      window.setContentSize(NSSize(width: width, height: 674))
      RunLoop.current.run(until: Date().addingTimeInterval(0.1))
      try wait("visible workspace tab at width \(width)") {
        toolbarTabs(window).contains { $0.tabID == tab && $0.visibleRect.width > 0 }
      }
    }
    window.setFrame(NSRect(origin: window.frame.origin, size: originalSize), display: true)
    try wait("tab for rename") {
      toolbarTabs(window).contains { $0.tabID == tab }
    }
    // Let the preceding window resize complete before measuring tab-only motion.
    RunLoop.current.run(until: Date().addingTimeInterval(0.25))
    // Both entry points show a numbered tab while waiting for the daemon,
    // then deliver typing directly to its terminal.
    store.config = .defaults
    func tabOrigins() -> [String: CGFloat] {
      Dictionary(
        uniqueKeysWithValues: toolbarTabs(window).map {
          ($0.tabID, $0.convert(NSPoint.zero, to: nil).x)
        })
    }
    func checkStationary(
      _ expected: [String: CGFloat], changing tab: String, during operation: String
    ) {
      let end = Date().addingTimeInterval(0.27)
      var opacities = Set<Int>()
      repeat {
        RunLoop.current.run(until: Date().addingTimeInterval(0.008))
        let positions = tabOrigins()
        for (id, x) in expected {
          assert(
            positions[id].map { abs($0 - x) <= 1 } == true,
            "Unchanged tab moved during \(operation): \(id) at \(x) became \(String(describing: positions[id]))"
          )
        }
        if let moving = toolbarTabs(window).first(where: { $0.tabID == tab }) {
          opacities.insert(Int((presentationOpacity(moving) * 100).rounded()))
        }
      } while Date() < end
      if !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
        assert(
          opacities.contains { 1..<99 ~= $0 }, "Expected a visible transition during \(operation)")
      }
    }
    var created: [String] = []
    for index in 0..<2 {
      let oldTabs = Set(store.current!.tabs.map(\.id))
      let previousNames = Set(store.current!.tabs.map(\.name))
      let replyGate = DispatchSemaphore(value: 0)
      var released = false
      defer { if !released { replyGate.signal() } }
      endpointQueue("").async { replyGate.wait() }
      let origins = tabOrigins()
      if index == 0 {
        store.newTab()
      } else {
        let shortcut = NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: [.control, .shift],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, characters: "\u{14}", charactersIgnoringModifiers: "T", isARepeat: false,
          keyCode: 17)!
        assert(MainActor.assumeIsolated { store.handleShortcut(shortcut, keyWindow: window) })
      }
      checkStationary(origins, changing: store.tab, during: "opening tab \(index)")
      let placeholder = store.tab
      let initialTitle = store.currentTab!.name
      let number = (1...).first { !previousNames.contains("Tab \($0)") }!
      assert(initialTitle == "Tab \(number)" && store.editingTab == nil)
      try wait("named tab visible before the daemon replies") {
        toolbarTabs(window).contains {
          $0.tabID == placeholder && $0.label.stringValue == initialTitle
        }
      }
      let newView = toolbarTabs(window).first { $0.tabID == placeholder }!
      assert(newView.editor == nil)
      if index == 0 {
        let menu = try openTabMenu(newView, keepOpen: true)
        assert(menu.item(withTitle: "Close Tab")?.isEnabled == false)
      }
      var ahead = store.workspaces
      let owner = ahead.firstIndex { $0.id == workspace }!
      ahead[owner].tabs.append(Tab(id: "poll-tab", name: initialTitle, root: .leaf("poll-pane")))
      let preview = store.pendingLayoutEdits.last!
      assert(preview.preview(&ahead))
      assert(ahead[owner].tabs.count == oldTabs.count + 1)
      assert(ahead[owner].tabs.last?.name == initialTitle)
      replyGate.signal()
      released = true
      try wait("new tab owns keyboard focus") {
        guard let newTab = store.currentTab, newTab.id != placeholder, !oldTabs.contains(newTab.id),
          let terminal = window.firstResponder as? TerminalNSView
        else { return false }
        return newView.tabID == newTab.id && terminal.pane == newTab.root.ids.first
          && terminal.pane == store.focus
      }
      created.append(store.tab)
      if index == 0 {
        try MainActor.assumeIsolated {
          try wait("open tab menu enables Close Tab after creation") {
            JamContextMenu.active?.menu.item(withTitle: "Close Tab")?.isEnabled == true
          }
          let menu = JamContextMenu.active!.menu
          JamContextMenu.active!.dismiss()
          menu.performActionForItem(at: menu.indexOfItem(withTitle: "Rename"))
          let (_, editor) = try liveEditor("confirmed tab") { newView.editor }
          editor.doCommand(by: #selector(NSResponder.cancelOperation(_:)))
          try wait("confirmed tab regains focus after cancelling rename") {
            newView.editor == nil && store.editingTab == nil
              && (window.firstResponder as? TerminalNSView)?.pane == store.focus
          }
        }
      }
      assert(newView.editor == nil && store.editingTab == nil && !TerminalInputGate.blocked)
      assert(newView.label.stringValue == initialTitle && store.currentTab?.name == initialTitle)
      let pane = store.focus
      for (character, code) in [("j", UInt16(38)), ("a", 0), ("m", 46)] {
        window.sendEvent(
          NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
            windowNumber: window.windowNumber, context: nil, characters: character,
            charactersIgnoringModifiers: character, isARepeat: false, keyCode: code)!)
      }
      try wait("typing reaches the newly opened shell") {
        (rpc(["Capture": ["pane": pane]])["Capture"] as? String)?.contains("jam-test> jam") == true
      }
    }
    // Opening a tab also commits an explicit rename in the previous tab.
    let previousView = toolbarTabs(window).first { $0.tabID == created.last }!
    let center = NSPoint(x: previousView.bounds.midX, y: previousView.bounds.midY)
    previousView.captureReorderSession(
      origin: mouse(.leftMouseDown, in: previousView, point: center), window: window)
    assert(previousView.siblings.count > 1 && previousView.reorderSession != nil)
    let previousMenu = try openTabMenu(previousView)
    let tintMenu = previousMenu.item(withTitle: "Tint")!
    assert(tintMenu.isEnabled)
    let colors = tintMenu.submenu!
    colors.performActionForItem(at: colors.indexOfItem(withTitle: "Teal"))
    try wait("tab context menu updates the intended tab") {
      store.current?.tabs.first { $0.id == previousView.tabID }?.tint == "#71B9B4"
    }
    assert(store.tab == previousView.tabID)
    let updatedColors = try openTabMenu(previousView).item(withTitle: "Tint")!.submenu!
    assert(updatedColors.item(withTitle: "Teal")?.state == .on)
    updatedColors.performActionForItem(at: updatedColors.indexOfItem(withTitle: "Default"))
    try wait("tab tint resets to the theme") {
      store.current?.tabs.first { $0.id == previousView.tabID }?.tint == nil
    }
    previousMenu.performActionForItem(at: previousMenu.indexOfItem(withTitle: "Rename"))
    let (_, previousText) = try liveEditor("previous tab") { previousView.editor }
    previousText.insertText(
      "Manual name", replacementRange: NSRange(location: 0, length: previousText.string.utf16.count)
    )
    store.newTab()
    try wait("new tab ready for manual rename") {
      !Store.layoutPlaceholder(store.tab) && !created.contains(store.tab)
        && toolbarTabs(window).contains { $0.tabID == store.tab }
    }
    let naming = store.tab
    try wait("terminal focus after leaving an explicit rename") {
      store.current?.tabs.first { $0.id == created.last }?.name == "Manual name"
        && store.editingTab == nil
        && (window.firstResponder as? TerminalNSView)?.pane == store.focus
    }
    // Closing a tab during an explicit rename must still target the field's tab.
    let namingView = toolbarTabs(window).first { $0.tabID == naming }!
    let renameMenu = try openTabMenu(namingView)
    renameMenu.performActionForItem(at: renameMenu.indexOfItem(withTitle: "Rename"))
    try wait("new tab editor is mounted") {
      toolbarTabs(window).first { $0.tabID == naming }?.editor?.currentEditor() != nil
    }
    let namingMenu = try openTabMenu(namingView)
    let survivorOrigins = tabOrigins().filter { $0.key != naming }
    namingMenu.performActionForItem(at: namingMenu.indexOfItem(withTitle: "Close Tab"))
    checkStationary(survivorOrigins, changing: naming, during: "closing the last tab")
    assert(store.current?.tabs.contains { $0.id == naming } == false && store.tab == created.last)
    try wait("closing inline rename releases keyboard focus") {
      store.editingTab == nil && store.pendingLayoutEdits.isEmpty
    }
    for id in created {
      let view = toolbarTabs(window).first { $0.tabID == id }!
      let menu = try openTabMenu(view)
      assert(store.tab == created.last, "A secondary click must preserve the active tab")
      menu.performActionForItem(at: menu.indexOfItem(withTitle: "Close Tab"))
      assert(store.current?.tabs.contains { $0.id == id } == false)
    }
    try wait("new tab cleanup") {
      !store.workspaces.flatMap(\.tabs).contains { created.contains($0.id) }
    }
    store.select(workspace, tab: tab)
    try wait("original tab restored") { store.currentTab?.id == tab }
    let tabView = toolbarTabs(window).first { $0.tabID == tab }!
    let menu = try openTabMenu(tabView, controlClick: true)
    menu.performActionForItem(at: menu.indexOfItem(withTitle: "Rename"))
    let (_, contextText) = try liveEditor("tab context menu") { tabView.editor }
    contextText.doCommand(by: #selector(NSResponder.cancelOperation(_:)))
    try wait("tab rename cancellation") { tabView.editor == nil && store.editingTab == nil }
    let tabPoint = NSPoint(x: tabView.bounds.midX, y: tabView.bounds.midY)
    tabView.mouseDown(with: mouse(.leftMouseDown, in: tabView, point: tabPoint))
    tabView.mouseUp(with: mouse(.leftMouseUp, in: tabView, point: tabPoint))
    let (_, doubleText) = try liveEditor("tab double-click") { tabView.editor }
    let beforeTabRename = rpc("State")["State"] as! [String: Any]
    enter(doubleText, name: "Renamed tab")
    assert(
      tabView.label.stringValue == "Renamed tab", "Committing must not reveal the old native label")
    assert(
      store.projectedWorkspaces.flatMap(\.tabs).first { $0.id == tab }?.name == "Renamed tab",
      "Tab rename must be immediate")
    store.apply(beforeTabRename)
    assert(
      store.projectedWorkspaces.flatMap(\.tabs).first { $0.id == tab }?.name == "Renamed tab",
      "An in-flight poll must not undo a pending rename")
    try wait("tab rename acknowledgement") { store.pendingRenames[tab] == nil }
    store.apply(beforeTabRename)
    assert(
      store.projectedWorkspaces.flatMap(\.tabs).first { $0.id == tab }?.name == "Renamed tab",
      "A stale poll after acknowledgement must not undo the rename")
    try wait("tab rename commit") {
      store.projectedWorkspaces.flatMap(\.tabs).first { $0.id == tab }?.name == "Renamed tab"
    }
    let child = store.workspaces[1].id
    for (id, label) in [(workspace, "workspace"), (child, "worktree")] {
      if id == child, let index = store.workspaces.firstIndex(where: { $0.id == child }) {
        // Exercise the indented worktree row with its secondary branch label.
        store.workspaces[index].parent = workspace
        store.workspaces[index].branch = "feature/test"
        store.workspaces[index].repository = "rename-fixture"
      }
      let outline = sidebar(in: window)
      outline.coordinator!.update(outline)
      let item = outline.coordinator!.activeItems.first { $0.workspace?.id == id }!
      let menu = outline.coordinator!.menu(item)
      let rename = menu.items.first { $0.title == "Rename" }!
      assert(NSApp.sendAction(rename.action!, to: rename.target, from: rename))
      func field() -> InlineNameEditor? {
        outline.subviews.compactMap { $0 as? InlineNameEditor }.first
      }
      let (_, menuText) = try liveEditor(label + " context menu", field)
      menuText.doCommand(by: #selector(NSResponder.cancelOperation(_:)))
      try wait("sidebar rename cancellation") { field() == nil && store.editingWorkspace == nil }
      let row = outline.row(forItem: item)
      let rect = outline.rect(ofRow: row)
      let point = NSPoint(x: rect.midX, y: rect.midY)
      outline.mouseDown(with: mouse(.leftMouseDown, in: outline, point: point))
      outline.mouseUp(with: mouse(.leftMouseUp, in: outline, point: point))
      let (_, text) = try liveEditor(label + " double-click", field)
      let beforeRename = rpc("State")["State"] as! [String: Any]
      enter(text, name: "Renamed " + label)
      assert(
        store.projectedWorkspaces.first { $0.id == id }?.name == "Renamed " + label,
        "Sidebar rename must be immediate")
      let committedCell =
        outline.view(atColumn: 0, row: outline.row(forItem: item), makeIfNecessary: true)
        as! WorkspaceCell
      assert(
        committedCell.nameField.stringValue == "Renamed " + label,
        "The old label must not reappear after the editor closes")
      store.apply(beforeRename)
      assert(store.projectedWorkspaces.first { $0.id == id }?.name == "Renamed " + label)
      try wait("sidebar rename acknowledgement") { store.pendingRenames[id] == nil }
      store.apply(beforeRename)
      assert(store.projectedWorkspaces.first { $0.id == id }?.name == "Renamed " + label)
      try wait("sidebar rename commit") {
        store.projectedWorkspaces.first { $0.id == id }?.name == "Renamed " + label
      }
    }
    print(
      "Inline rename passed: tab/workspace/worktree double-click, context actions, focus retention, Escape and Enter."
    )
  }

  static func checkMiddleClick() {
    let tab = TabDragView(frame: NSRect(x: 0, y: 0, width: 120, height: 28))
    var closes = 0
    var selects = 0
    tab.close = { closes += 1 }
    tab.click = { selects += 1 }
    func event(_ type: CGEventType, x: CGFloat = 40) -> NSEvent {
      let cg = CGEvent(
        mouseEventSource: nil, mouseType: type,
        mouseCursorPosition: CGPoint(x: x, y: (NSScreen.screens.first?.frame.maxY ?? 0) - 14),
        mouseButton: .center)!
      return NSEvent(cgEvent: cg)!
    }
    tab.otherMouseDown(with: event(.otherMouseDown))
    assert(closes == 0)
    tab.otherMouseUp(with: event(.otherMouseUp))
    assert(closes == 1 && selects == 0, "Middle click closes without switching tabs")
    tab.otherMouseUp(with: event(.otherMouseUp))
    assert(closes == 1, "A release alone must not close a tab")
    tab.otherMouseDown(with: event(.otherMouseDown))
    tab.otherMouseUp(with: event(.otherMouseUp, x: 150))
    assert(closes == 1, "Dragging away cancels the close")
    print("Middle-click tab close passed: close on release, no selection, cancel outside.")
  }

  static func checkCoordinatorControls() throws {
    let store = Store()
    let regular = Tab(id: "regular", name: "Tab 1", root: .leaf("preview-a"))
    let other = Tab(id: "other", name: "Tab 2", root: .leaf("preview-b"))
    assert(CoordinatorMark.image.isTemplate)
    let coordinator = WorkspaceCoordinator(
      id: "agent", pane: "preview-coordinator", provider: "codex")
    let workspace = Workspace(
      id: "workspace", name: "Fixture", path: "/tmp", tabs: [regular, other],
      coordinator: coordinator)
    let worktree = Workspace(
      id: "worktree", name: "Feature", path: "/tmp/feature", tabs: [],
      coordinator: WorkspaceCoordinator(
        id: "child-agent", pane: "preview-child", provider: "claude"), parent: workspace.id)
    store.panes[coordinator.pane] = Pane(
      id: coordinator.pane, title: "Codex", cwd: "/tmp", status: "blocked", exited: false,
      agentProvider: "codex", agentRole: "coordinator")
    store.panes["preview-child"] = Pane(
      id: "preview-child", title: "Claude", cwd: "/tmp/feature", status: "working", exited: false,
      agentProvider: "claude", agentRole: "coordinator")
    store.workspaces = [workspace, worktree]
    store.setTint("#E46B6B", for: workspace.id)
    store.canMoveTabs = true
    store.capabilitiesByEndpoint[""] = ["coordination_v1", "move_tab"]
    store.availableAgents[""] = ["claude", "codex"]
    store.select(workspace.id, tab: other.id)
    let window = NSWindow(
      contentRect: NSRect(x: -3000, y: -3000, width: 1024, height: 700),
      styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    let hosting = NSHostingController(rootView: ContentView().environmentObject(store))
    window.titleVisibility = .hidden
    window.styleMask.insert(.fullSizeContentView)
    window.toolbarStyle = .unifiedCompact
    hosting.sceneBridgingOptions = .toolbars
    hosting.sizingOptions = []
    window.contentViewController = hosting
    window.setContentSize(NSSize(width: 1024, height: 700))
    window.toolbar?.isVisible = true
    window.orderFront(nil)
    defer { window.orderOut(nil) }
    try wait("selected tab visible in the compact title bar") {
      toolbarTabs(window).contains { $0.tabID == other.id }
    }
    try wait("coordinator sidebar children") {
      findSidebar(in: window)?.numberOfRows == 4
    }
    let outline = Self.sidebar(in: window)
    let sidebar = outline.coordinator!
    let item = sidebar.items[":" + workspace.id]!
    let child = sidebar.items["coordinator:" + workspace.id]!
    let nested = sidebar.items["coordinator:" + worktree.id]!
    assert(sidebar.parent(of: child) === item)
    assert(sidebar.parent(of: nested)?.workspace?.id == worktree.id)
    assert(sidebar.status(for: child) == "blocked" && sidebar.status(for: nested) == "working")
    assert(
      store.activityStatus(for: workspace) == .unknown,
      "Workspace status must only aggregate its own tabs")
    assert(
      store.activityStatus(for: worktree) == .unknown,
      "A worktree coordinator does not fill the worktree indicator")
    assert(sidebar.menu(item).item(withTitle: "Add Coordinator")?.isEnabled == false)
    assert(sidebar.menu(item).item(withTitle: "Add Coordinator")?.image == nil)
    assert(sidebar.menu(item).item(withTitle: "Open Coordinator") == nil)
    assert(sidebar.menu(item).item(withTitle: "Tasks and Agents…") == nil)
    (sidebar.menu(child).item(withTitle: "Close Coordinator") as! SidebarMenuItem).callback()
    assert(store.removalConfirmation?.target == .coordinator(pane: coordinator.pane))
    store.removalConfirmation = nil
    store.finishRemovalConfirmation()
    assert(store.panes[coordinator.pane] != nil && store.workspaceRemovals.isEmpty)
    func coordinatorRow() -> WorkspaceRow {
      outline.rowView(atRow: outline.row(forItem: child), makeIfNecessary: true) as! WorkspaceRow
    }
    let activityRow = coordinatorRow()
    let rowIndex = outline.row(forItem: child)
    let activityCell = outline.view(atColumn: 0, row: rowIndex, makeIfNecessary: true)!
    for status in ["working", "done", "unknown", "blocked"] {
      store.panes[coordinator.pane]?.status = status
      sidebar.update(outline)
      assert(coordinatorRow() === activityRow && activityRow.status == status)
      assert(outline.view(atColumn: 0, row: rowIndex, makeIfNecessary: true) === activityCell)
    }
    assert(coordinatorRow().tint == nil)
    assert(WorkspaceTint.hex(coordinatorRow().groupTint!) == "#E46B6B")
    let coordinatorIcon = activityCell.subviews.compactMap { $0 as? NSImageView }.first!
    assert(WorkspaceTint.hex(coordinatorIcon.contentTintColor!) == "#E46B6B")
    let tintChoices = sidebar.menu(child).item(withTitle: "Tint")!.submenu!
    (tintChoices.item(withTitle: "Blue") as! SidebarMenuItem).callback()
    sidebar.update(outline)
    assert(store.workspaceTints[coordinator.id] == "#6EA1E6")
    assert(store.workspaceTints[workspace.id] == "#E46B6B")
    assert(WorkspaceTint.hex(coordinatorRow().tint!) == "#6EA1E6")
    assert(WorkspaceTint.hex(coordinatorIcon.contentTintColor!) == "#6EA1E6")
    assert(WorkspaceTint.hex(coordinatorRow().groupTint!) == "#E46B6B")
    assert(coordinatorRow() === activityRow)
    assert(outline.view(atColumn: 0, row: rowIndex, makeIfNecessary: true) === activityCell)
    (tintChoices.item(withTitle: "Default") as! SidebarMenuItem).callback()
    sidebar.update(outline)
    assert(coordinatorRow().tint == nil)
    assert(WorkspaceTint.hex(coordinatorIcon.contentTintColor!) == "#E46B6B")
    assert(sidebar.menu(child).item(withTitle: "Rename") == nil)
    assert(sidebar.dragSession(child, grabY: 0, outline: outline) == nil)
    outline.selectRowIndexes(
      IndexSet(integer: outline.row(forItem: child)), byExtendingSelection: false)
    try wait("dedicated coordinator surface") {
      store.surface == .coordinator && store.focus == coordinator.pane
        && toolbarTabs(window).isEmpty
    }
    assert(store.currentTab == nil && store.visiblePaneIDs == [coordinator.pane])
    assert(store.tab == other.id && store.selections[workspace.id]?.0 == other.id)
    assert(!store.canSplit(false))
    sidebar.update(outline)
    assert(outline.item(atRow: outline.selectedRow) as? WorkspaceSidebar.Item === child)
    let cell =
      outline.view(atColumn: 0, row: outline.row(forItem: child), makeIfNecessary: true)
      as! WorkspaceCell
    assert(
      cell.nameField.stringValue == "Coordinator",
      "Coordinator row name: \(cell.nameField.stringValue)")
    assert(
      sidebar.outlineView(outline, heightOfRowByItem: child)
        == SidebarGeometry.rowHeight(hasBranch: false, isMachine: false),
      "Coordinator must use a single-line row")
    // Ordinary tabs and their selection are independent from the coordinator.
    store.select(workspace.id)
    try wait("normal tab strip returns") {
      toolbarTabs(window).contains { $0.tabID == other.id }
    }
    assert(store.currentTab?.id == other.id && store.focus == "preview-b")
    assert(store.beginTabDrag(regular.id))
    store.previewTabMove(to: 1)
    assert(store.projectedWorkspaces[0].tabs.last?.id == regular.id)
    assert(store.workspaces[0].tabs.first?.id == regular.id)
    store.cancelTabDrag()
    store.openCoordinator(worktree.id)
    assert(store.surface == .coordinator && store.visiblePaneIDs == ["preview-child"])
    // Closing/removing the coordinator falls back to the owner's normal view.
    let entry: [String: Any] = [
      "id": worktree.id, "name": "Feature", "path": worktree.path, "parent": workspace.id,
      "tabs": [],
    ]
    store.apply(["workspace_model": 1, "workspaces": [entry], "panes": []])
    assert(store.surface == .terminals && store.currentTab == nil)
    var plain = workspace
    plain.coordinator = nil
    item.workspace = plain
    assert(sidebar.menu(item).item(withTitle: "Add Coordinator")?.isEnabled == true)
    func providerEnabled(_ title: String) -> Bool {
      let submenu = sidebar.menu(item).item(withTitle: "Add Coordinator")?.submenu
      return submenu?.item(withTitle: title)?.isEnabled == true
    }
    store.availableAgents[""] = nil
    assert(
      providerEnabled("Claude") && providerEnabled("Codex"), "Pending detection blocked launch")
    store.availableAgents[""] = ["claude"]
    assert(providerEnabled("Claude") && !providerEnabled("Codex"))
    store.availableAgents[""] = []
    assert(!providerEnabled("Claude") && !providerEnabled("Codex"))
    print(
      "Coordinator surfaces passed: workspace/worktree children, attention status, no tabs, remembered terminal selection, close fallback, duplicate prevention."
    )
  }

  static func checkCoordinatorStateMigration() {
    for endpoint in ["", "fixture-remote"] {
      let store = Store()
      let prefix = endpoint.isEmpty ? "" : endpoint + "|"
      let workspace = prefix + "workspace"
      let pane = prefix + "coordinator-pane"
      let tab = prefix + "terminal-tab"
      let shell = prefix + "shell-pane"
      store.capabilitiesByEndpoint[endpoint] = []
      store.remoteMessages[endpoint] = "Connected"
      let state: [String: Any] = [
        "workspace_model": 1,
        "workspaces": [
          [
            "id": workspace, "name": "Fixture", "path": "/tmp",
            "coordinator": ["id": prefix + "agent", "pane": pane, "provider": "codex"],
            "tabs": [
              [
                "id": prefix + "legacy-tab", "name": "Coordinator", "agent_role": "coordinator",
                "root": ["Leaf": pane],
              ],
              ["id": tab, "name": "Tab 1", "root": ["Leaf": shell]],
            ],
          ]
        ],
        "panes": [
          [
            "id": pane, "workspace": workspace, "agent_provider": "codex",
            "agent_role": "coordinator", "cwd": "/tmp",
          ], ["id": shell, "workspace": workspace, "cwd": "/tmp"],
        ],
      ]
      store.apply(state, endpoint: endpoint)
      store.select(workspace, tab: tab)
      store.openCoordinator(workspace)
      for _ in 0..<2 { store.apply(state, endpoint: endpoint) }
      assert(
        store.current?.tabs.map(\.id) == [tab], "Legacy tab must appear only as a Coordinator child"
      )
      assert(store.surface == .coordinator && store.visiblePaneIDs == [pane])
      store.select(workspace)
      assert(store.currentTab?.id == tab && store.focus == shell)
    }
    print(
      "Coordinator state migration passed: legacy local/remote tab filtering, stable polls, and ordinary tab selection."
    )
  }

  static func checkAppearancePicker(store: Store) throws {
    let saved = store.theme
    let window = NSWindow(
      contentRect: NSRect(x: -3000, y: -3000, width: 860, height: 600),
      styleMask: [.titled], backing: .buffered, defer: false)
    window.contentView = NSHostingView(
      rootView:
        AppSettingsView(store: store, initialSection: "Appearance", close: {})
        .modifier(JamSheetSurface()).jamTheme(saved))
    window.orderFront(nil)
    defer {
      window.contentView = nil
      window.orderOut(nil)
    }
    func controls(_ view: NSView) -> [NSSegmentedControl] {
      if let picker = view as? NSSegmentedControl { return [picker] }
      return view.subviews.flatMap(controls)
    }
    func choose(_ label: String) throws {
      let pickers = controls(window.contentView!)
      for picker in pickers {
        if let index = (0..<picker.segmentCount).first(where: {
          picker.label(forSegment: $0) == label
        }) {
          picker.selectedSegment = index
          picker.sendAction(picker.action, to: picker.target)
          return
        }
      }
      throw PreviewFailure("Appearance picker missing option " + label)
    }
    try wait("appearance pickers ready") {
      controls(window.contentView!).filter(\.isEnabled).count == 2
    }
    for theme in [JamTheme.nightOwl, .afterglow] {
      try choose(theme.title)
      for (label, scheme) in [("Dark", ColorScheme.dark), ("Light", .light)] {
        try choose(label)
        try wait("preview " + theme.title + " in " + label) {
          store.theme == theme && store.colorScheme == scheme && JamTheme.saved == saved
        }
        try captureDialog(window, name: "appearance-" + theme.rawValue + "-" + label.lowercased())
      }
    }
  }

  static func checkSettings(store: Store) throws {
    try checkAppearancePicker(store: store)
    try wait("dismissing appearance restores the saved theme") { store.appearancePreview == nil }
    let previousTheme = store.theme
    for theme in JamTheme.allCases {
      store.theme = theme
      assert(Store().theme == theme, "\(theme.title) should survive reopening the app")
    }
    store.theme = previousTheme
    let savedScheme = store.colorScheme
    let previewTheme: JamTheme = previousTheme == .warm ? .midnight : .warm
    store.appearancePreview = (previewTheme, "light")
    assert(
      store.theme == previewTheme && store.colorScheme == .light && NSApp.appearance?.name == .aqua)
    assert(JamTheme.saved == previousTheme)
    store.appearancePreview = nil
    assert(store.theme == previousTheme && store.colorScheme == savedScheme)
    let dark = NSAppearance(named: .darkAqua)!
    dark.performAsCurrentDrawingAppearance {
      let color = JamTheme.midnight.segmentFill.usingColorSpace(.sRGB)!
      func linear(_ channel: CGFloat) -> CGFloat {
        channel <= 0.04045 ? channel / 12.92 : pow((channel + 0.055) / 1.055, 2.4)
      }
      let luminance =
        0.2126 * linear(color.redComponent) + 0.7152 * linear(color.greenComponent) + 0.0722
        * linear(color.blueComponent)
      assert(1.05 / (luminance + 0.05) >= 4.5, "White segment titles must remain legible")
      let border = JamTheme.midnight.paneBorder(focused: false).usingColorSpace(.sRGB)!
      assert(border.blueComponent > border.redComponent)
      assert(JamTheme.midnight.background != JamTheme.midnight.terminalBackground)
    }
    let configPath = ProcessInfo.processInfo.environment["XDG_CONFIG_HOME"]! + "/jam/config.toml"
    defer { try? FileManager.default.removeItem(atPath: configPath) }
    let draft = SettingsDraft()
    try wait("settings load") { draft.loaded }
    assert(draft.config.maxAgentsPerCoordinator == 8)
    assert(
      WorktreePathPreview(
        template: "~/trees/{{worktree}}/{{repo}}", repo: "jam", worktree: "feature/login",
        home: "/home/test"
      ).path == "/home/test/trees/feature-login/jam")
    assert(WorktreePathPreview(template: "~/{{unknown}}").error != nil)
    let original = draft.config
    try FileManager.default.createDirectory(
      atPath: (configPath as NSString).deletingLastPathComponent, withIntermediateDirectories: true)
    try "max_agents_per_coordinator = 3\n".write(
      toFile: configPath, atomically: true, encoding: .utf8)
    try wait("external settings change") { draft.conflict }
    var saved = false
    draft.save { saved = true }
    assert(!saved && !draft.saving, "Conflicted settings must not save")
    let reopened = SettingsDraft()
    try wait("reopened settings") { reopened.loaded }
    assert(reopened.config.maxAgentsPerCoordinator == 3)
    reopened.config = original
    reopened.config.agentModels["claude"] = AgentModelSettings(
      coordinator: "coordinator-test", worker: "worker-test", reviewer: "reviewer-test")
    reopened.save { saved = true }
    try wait("settings save") { saved }
    let persisted = try JamConfig.load()
    assert(persisted.maxAgentsPerCoordinator == 8)
    assert(persisted.agentModels["claude"]?.reviewer == "reviewer-test")
    let modelsWindow = NSWindow(
      contentRect: NSRect(x: -3000, y: -3000, width: 860, height: 600),
      styleMask: [.titled], backing: .buffered, defer: false)
    let modelsView = NSHostingView(
      rootView: AppSettingsView(store: store, initialSection: "Coordination", close: {})
        .modifier(JamSheetSurface()).jamTheme(store.theme))
    modelsWindow.contentView = modelsView
    modelsWindow.appearance = NSAppearance(named: .darkAqua)
    modelsWindow.orderFront(nil)
    func modelFields(_ view: NSView) -> [NSTextField] {
      (view as? NSTextField).map {
        $0.isEditable && $0.placeholderString?.isEmpty == false ? [$0] : []
      }
        ?? view.subviews.flatMap(modelFields)
    }
    try wait("coordination model fields") {
      modelFields(modelsView).count == 4 && modelFields(modelsView).allSatisfy(\.isEnabled)
    }
    modelsView.layoutSubtreeIfNeeded()
    for field in modelFields(modelsView) {
      assert(field.bounds.width >= 180, "Model fields need enough room for full IDs")
    }
    if let bitmap = modelsView.bitmapImageRepForCachingDisplay(in: modelsView.bounds) {
      modelsView.cacheDisplay(in: modelsView.bounds, to: bitmap)
      try bitmap.representation(using: .png, properties: [:])?.write(
        to: URL(fileURLWithPath: "/tmp/jam-coordination-settings.png"))
    }
    modelsWindow.orderOut(nil)
    print("Coordination settings passed: separate section and four readable model fields.")
    let parent = NSWindow(
      contentRect: NSRect(x: -3000, y: -3000, width: 1000, height: 750),
      styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    parent.contentView = NSHostingView(rootView: SettingsSheetFixture(store: store))
    parent.orderFront(nil)
    defer { parent.orderOut(nil) }
    store.openSettings()
    try wait("settings sheet presentation") { parent.attachedSheet != nil }
    let sheet = parent.attachedSheet!
    assert(sheet.sheetParent === parent, "Settings must be modal to its Jam window")
    assert(store.showSettings && TerminalInputGate.blocked, "Settings must block terminal input")
    if let view = sheet.contentView {
      view.layoutSubtreeIfNeeded()
      RunLoop.current.run(until: Date().addingTimeInterval(0.1))
      if let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds) {
        view.cacheDisplay(in: view.bounds, to: bitmap)
        try bitmap.representation(using: .png, properties: [:])?.write(
          to: URL(fileURLWithPath: "/tmp/jam-settings-preview.png"))
      }
    }
    store.showSettings = false
    try wait("settings sheet dismissal") { parent.attachedSheet == nil }

  }
  static func checkUsageResetCache() throws {
    let suite = "dev.saffronjam.reset-test." + UUID().uuidString
    let defaults = UserDefaults(suiteName: suite)!
    defer { defaults.removePersistentDomain(forName: suite) }
    var done = false
    Task { @MainActor in
      let id = "codex:fixture"
      var cache = UsageResetCache(defaults: defaults)
      let now = Date()
      var reads = 0
      func read() -> ResetCredits {
        reads += 1
        return ResetCredits(available: 4, credits: nil)
      }
      await cache.refresh(id, now: now) { read() }
      cache = UsageResetCache(defaults: defaults)
      assert(cache.snapshot(for: id)?.credits.available == 4)
      assert(cache.snapshot(for: "claude:fixture") == nil)
      await cache.refresh(id, now: now.addingTimeInterval(100)) { read() }
      assert(reads == 1, "Reopening a fresh cache contacted the provider")
      let later = now.addingTimeInterval(UsageResetCache.refreshInterval + 1)
      await cache.refresh(id, now: later) { throw URLError(.notConnectedToInternet) }
      assert(cache.snapshot(for: id)?.credits.available == 4 && cache.errors[id] != nil)
      await cache.refresh(id, now: later) { read() }
      assert(reads == 1, "Reopening retried a failed refresh immediately")
      var complete: CheckedContinuation<ResetCredits, Never>?
      let pending = Task { @MainActor in
        await cache.refresh(id, force: true) {
          await withCheckedContinuation { complete = $0 }
        }
      }
      while complete == nil { await Task.yield() }
      await cache.refresh(id, force: true) { fatalError("Duplicate reset lookup") }
      assert(cache.snapshot(for: id)?.credits.available == 4)
      assert(cache.beginRedemption(id) && !cache.beginRedemption(id))
      cache.finishRedemption(id, invalidate: true)
      complete!.resume(returning: read())
      await pending.value
      assert(cache.snapshot(for: id) == nil, "A pre-redemption read restored spent resets")
      await cache.refresh(id, force: true) { ResetCredits(available: 0, credits: []) }
      cache = UsageResetCache(defaults: defaults)
      assert(cache.snapshot(for: id)?.credits.available == 0, "Zero resets must also persist")
      done = true
    }
    try wait("reset cache reuse, account isolation, and redemption invalidation") { done }
  }

  static func checkUsagePanel(store: Store) throws {
    let oldUsage = store.agentUsage
    let oldConnected = store.connected
    defer {
      store.agentUsage = oldUsage
      store.connected = oldConnected
    }
    store.connected = true
    let nextRenewal = Int(Date().timeIntervalSince1970) + 7200
    let reports: [[String: Any]] = ["codex", "claude"].map { provider in
      [
        "provider": provider, "profile_key": provider, "account_key": provider + "-account",
        "account_label": "test@example.invalid", "active_sessions": 2, "checking": false,
        "last_success_at": Int(Date().timeIntervalSince1970),
        "windows": [
          ["key": "five_hour", "label": "5h", "percent": 37, "resets_at": nextRenewal],
          ["key": "weekly", "label": "7d", "percent": 68],
        ],
      ]
    }
    let data = try JSONSerialization.data(withJSONObject: reports)
    store.agentUsage = ["": try JSONDecoder().decode([AgentUsageReport].self, from: data)]
    let window = NSWindow(
      contentRect: NSRect(x: -3000, y: -3000, width: 240, height: 260),
      styleMask: [.titled], backing: .buffered, defer: false)
    window.appearance = NSAppearance(named: .darkAqua)
    let host = NSHostingView(rootView: UsagePanel().environmentObject(store))
    window.contentView = host
    window.makeKeyAndOrderFront(nil)
    defer { window.orderOut(nil) }
    try wait("usage panel layout") { host.fittingSize.height > 80 }
    assert(host.fittingSize.height < 240, "Usage panel is not compact")
    func containsScrollView(_ view: NSView) -> Bool {
      view is NSScrollView || view.subviews.contains(where: containsScrollView)
    }
    assert(!containsScrollView(host), "Usage should fit its content without a scroll view")
    let bothProviders = store.agentUsage
    let codex = bothProviders[""]!.first { $0.provider == "codex" }!
    let originalCapabilities = store.capabilitiesByEndpoint
    store.capabilitiesByEndpoint[""] = ["agent_usage", "usage_reset_credits"]
    assert(store.usageResetSource(for: codex, preferred: "legacy-proxy")?.endpoint == "")
    let claude = bothProviders[""]!.first { $0.provider == "claude" }!
    assert(store.usageResetSource(for: claude, preferred: "legacy-proxy") == nil)
    store.capabilitiesByEndpoint[""]?.insert("claude_usage_resets")
    assert(store.usageResetSource(for: claude, preferred: "legacy-proxy")?.endpoint == "")
    var signedOut = reports[1]
    signedOut["error"] = "Login required"
    let cached = try JSONDecoder().decode(
      AgentUsageReport.self, from: JSONSerialization.data(withJSONObject: signedOut))
    store.agentUsage = ["": [codex, cached]]
    assert(store.usageResetSource(for: claude, preferred: "") == nil)
    assert(store.usagePages.first?.loginRequiredOn[claude.id] == [""])
    store.agentUsage = bothProviders
    var otherLogin = reports[0]
    otherLogin["account_key"] = "different-account-same-email"
    let other = try JSONDecoder().decode(
      AgentUsageReport.self, from: JSONSerialization.data(withJSONObject: otherLogin))
    assert(store.usageResetSource(for: other, preferred: "legacy-proxy") == nil)
    store.capabilitiesByEndpoint = originalCapabilities
    for report in bothProviders[""]! {
      store.agentUsage = ["": [report]]
      try wait("single usage row layout") { host.fittingSize.height < 100 }
      window.setContentSize(NSSize(width: 240, height: ceil(host.fittingSize.height)))
      window.contentView?.layoutSubtreeIfNeeded()
      RunLoop.current.run(until: Date().addingTimeInterval(0.3))
      // The weekly percentage is the last line, just inside the panel's bottom padding.
      let point = NSPoint(
        x: window.contentLayoutRect.maxX - 25,
        y: window.contentLayoutRect.midY - host.fittingSize.height / 2 + 15)
      let existing = Set(NSApp.windows.filter(\.isVisible).map(ObjectIdentifier.init))
      for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
        window.sendEvent(
          NSEvent.mouseEvent(
            with: type, location: point, modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!)
      }
      func popover() -> NSWindow? {
        NSApp.windows.first { $0.isVisible && !existing.contains(ObjectIdentifier($0)) }
      }
      try wait("meter opens \(report.name) usage popover") { popover() != nil }
      try captureDialog(popover(), name: "usage-" + report.provider)
      let selected = store.usageSelection!
      assert(selected.report == report && selected.endpoint == "" && TerminalInputGate.blocked)
      let expectedTime = Date(timeIntervalSince1970: Double(nextRenewal)).formatted(
        date: .abbreviated, time: .shortened)
      assert(selected.report.windows[0].renewalText == "Resets " + expectedTime)
      assert(selected.report.windows[1].renewalText == "Reset time unavailable")
      store.usageSelection = nil
      try wait("usage popover dismissal") { popover() == nil }
    }
    store.agentUsage = bothProviders
    window.setContentSize(NSSize(width: 240, height: 260))
    try wait("usage panel restored") { host.fittingSize.height > 100 }
    if let path = ProcessInfo.processInfo.environment["JAM_UI_SCREENSHOT"],
      let bitmap = host.bitmapImageRepForCachingDisplay(in: host.bounds)
    {
      host.cacheDisplay(in: host.bounds, to: bitmap)
      try bitmap.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: path))
    }
    let unavailable: [String: Any] = [
      "provider": "claude", "profile_key": "keychain", "active_sessions": 1,
      "windows": [], "checking": false,
      "error": "Claude login is missing or Keychain access is unavailable",
    ]
    store.agentUsage = [
      "": [
        try JSONDecoder().decode(
          AgentUsageReport.self,
          from: JSONSerialization.data(withJSONObject: unavailable))
      ]
    ]
    try wait("usage permission action fits") { host.fittingSize.height >= 100 }
    assert(host.fittingSize.height < 180, "The permission prompt should remain compact")
    store.agentUsage = [:]
    try wait("unused providers hidden") { host.fittingSize.height < 1 }
    assert(
      (rpc("AgentUsage")["AgentUsage"] as? [Any])?.isEmpty == true,
      "Private test shells should not query any provider credentials")
    print(
      "Usage panel passed: compact bars, hidden unused providers, and nonblocking empty-agent snapshot."
    )
  }

  static func checkWorktreeNavigation() throws {
    let state = WorktreeListFixtureState()
    let window = NSWindow(
      contentRect: NSRect(x: -3000, y: -3000, width: 560, height: 300),
      styleMask: [.titled], backing: .buffered, defer: false)
    window.contentView = NSHostingView(rootView: WorktreeListFixture(state: state))
    window.orderFront(nil)
    defer { window.orderOut(nil) }
    func find(_ view: NSView) -> WorktreeTable? {
      if let table = view as? WorktreeTable { return table }
      return view.subviews.lazy.compactMap(find).first
    }
    try wait("worktree table") { find(window.contentView!)?.selectedRow == 1 }
    let table = find(window.contentView!)!
    let coordinator = table.coordinator!
    let reloads = coordinator.reloadCount
    assert(table.numberOfRows == 1000 && table.bounds.width > 500)
    let row = table.view(atColumn: 0, row: 1, makeIfNecessary: true)!
    let visible = table.visibleRect
    coordinator.move(by: 1)
    assert(table.selectedRow == 3 && state.selection == "/remote/worktree/3")
    coordinator.move(by: -1)
    assert(table.selectedRow == 1 && table.visibleRect == visible)
    RunLoop.current.run(until: Date().addingTimeInterval(0.03))
    assert(table.view(atColumn: 0, row: 1, makeIfNecessary: true) === row)
    var durations: [Double] = []
    for _ in 0..<100 {
      let start = Date()
      coordinator.move(by: 1)
      table.layoutSubtreeIfNeeded()
      durations.append(Date().timeIntervalSince(start) * 1000)
    }
    RunLoop.current.run(until: Date().addingTimeInterval(0.03))
    assert(coordinator.reloadCount == reloads, "Selection rebuilt the checkout list")
    assert(table.visibleRect.intersects(table.rect(ofRow: table.selectedRow)))
    let scroll = table.visibleRect
    coordinator.update(checkouts: state.checkouts, opened: state.opened, selection: state.selection)
    assert(coordinator.reloadCount == reloads && table.visibleRect == scroll)
    coordinator.openSelected()
    assert(state.opens == 1)
    state.selection = "/remote/worktree/150"
    state.checkouts = Array(state.checkouts[150..<182])
    try wait("filtered worktree table") { table.numberOfRows == 32 && table.selectedRow == 0 }
    assert(coordinator.reloadCount == reloads + 1)
    durations.sort()
    print(
      "Native worktree navigation: median \(durations[durations.count / 2]) ms, p95 \(durations[95]) ms; 1,000 rows, no selection reloads."
    )
  }

  static func checkGitSummaryLabels() throws {
    struct Scenario: Decodable {
      struct Summary: Decodable {
        let added: Int
        let removed: Int
        let review: ReviewRequest?
      }
      let id: String
      let summary: Summary
      let labels: [String]
    }
    let source = URL(fileURLWithPath: "e2e/git-summaries.json")
    let cases = try JSONDecoder().decode([Scenario].self, from: Data(contentsOf: source))
    for item in cases {
      let summary = item.summary
      let cell = WorkspaceCell(
        name: "Fixture", branch: "main", tint: nil, symbol: "folder",
        diff: GitSummary(added: summary.added, removed: summary.removed, review: summary.review))
      cell.setFrameSize(NSSize(width: 280, height: 36))
      cell.layoutSubtreeIfNeeded()
      let labels = cell.titleRow.subviews.compactMap { view -> String? in
        guard view !== cell.nameField, !view.isHidden, view.frame.width > 0 else { return nil }
        return (view as? NSTextField)?.stringValue ?? (view as? NSButton)?.title
      }
      assert(labels == item.labels, "Expected \(item.labels), got \(labels)")
      print("Passed \(item.id)")
    }
  }

  static func checkReviewBadge(store: Store, window: NSWindow) throws {
    let workspace = store.workspaces.first!.id
    let outline = sidebar(in: window)
    let ancestors = sequence(first: outline as NSView, next: { $0.superview })
    guard let split = ancestors.first(where: { $0 is NSSplitView }) as? NSSplitView else {
      throw NSError(domain: "Missing workspace split view", code: 1)
    }
    // Use a width that fits both the counts and the review link.
    let originalWidth = split.arrangedSubviews[0].frame.width
    split.setPosition(280, ofDividerAt: 0)
    defer { split.setPosition(originalWidth, ofDividerAt: 0) }
    func button() -> NSButton? {
      guard let item = outline.coordinator!.items[":" + workspace] else { return nil }
      let row = outline.row(forItem: item)
      guard row >= 0,
        let cell = outline.view(atColumn: 0, row: row, makeIfNecessary: true) as? WorkspaceCell
      else { return nil }
      return cell.titleRow.subviews.compactMap { $0 as? NSButton }.first
    }
    for provider in ["github", "gitlab"] {
      let review = ReviewRequest(
        provider: provider, number: 42, url: "https://example.com/review/42", title: "Review title",
        draft: true)
      store.gitSummaries[workspace] = GitSummary(added: 20000, removed: 4000, review: review)
      try wait("\(provider) review badge is visible") {
        guard let badge = button() else { return false }
        return badge.title == review.label && !badge.isHidden
      }
      let badge = button()!
      assert(badge.toolTip == review.tooltip)
      let point = outline.superview!.convert(
        NSPoint(x: badge.bounds.midX, y: badge.bounds.midY), from: badge)
      assert(
        outline.hitTest(point) === badge,
        "Review badge must receive clicks instead of starting a row drag")
    }
    store.gitSummaries.removeValue(forKey: workspace)
    try wait("review badge disappears") { button() == nil }
    print(
      "Review badges passed: GitHub/GitLab labels, row updates, tooltips, click targets, and removal."
    )
  }

  static func checkToastTimeouts() throws {
    var dismissed: [String] = []
    func toast(_ message: String) -> WarningToast {
      WarningToast(
        message: message, retry: nil, dismiss: { dismissed.append(message) },
        duration: .milliseconds(500))
    }
    let window = NSWindow(
      contentRect: NSRect(x: -3000, y: -3000, width: 400, height: 180),
      styleMask: [.titled], backing: .buffered, defer: false)
    let host = NSHostingView(rootView: toast("First warning"))
    window.contentView = host
    window.orderFront(nil)
    defer { window.orderOut(nil) }
    RunLoop.current.run(until: Date().addingTimeInterval(0.30))
    host.rootView = toast("Second warning")
    RunLoop.current.run(until: Date().addingTimeInterval(0.30))
    assert(dismissed.isEmpty, "An earlier timer dismissed a newer warning")
    try wait("warning automatically dismissed") { dismissed == ["Second warning"] }

    var copied: QuickToastMessage? = QuickToastMessage(text: "Copied to clipboard")
    let quick = QuickToast(message: Binding(get: { copied }, set: { copied = $0 }))
    window.contentView = NSHostingView(rootView: quick)
    try wait("quick toast automatically dismissed") { copied == nil }

    var upgradeDismissed = false
    let upgrade = UpgradeNoticeToast(
      message: "Upgraded to 0.0.9", openReleaseNotes: {},
      dismiss: { upgradeDismissed = true }, duration: .milliseconds(500))
    window.contentView = NSHostingView(rootView: upgrade)
    try wait("upgrade success toast automatically dismissed") { upgradeDismissed }

    let interrupted = AppUpgradeRecovery(
      journal: "interrupted", version: "0.0.9", phase: "started", error: nil)
    let controller = AppUpgradeController { _ in Data("{}".utf8) }
    controller.pendingRecoveries = [interrupted]
    let recovery = UpgradeRecoveryToast(
      recovery: interrupted, later: { controller.showRecoveryNotice = false },
      recover: { controller.recovery = interrupted }, duration: .milliseconds(500))
    window.contentView = NSHostingView(rootView: recovery)
    try wait("upgrade recovery toast automatically dismissed") { !controller.showRecoveryNotice }
    assert(controller.pendingRecoveries.first?.id == interrupted.id && controller.recovery == nil)
  }

  static func checkUpgradeChip(store: Store) throws {
    let upToDate = AppUpgradeController { _ in
      try JSONEncoder().encode(AppUpgradeCheck(current: "0.0.15", available: false, release: nil))
    }
    var feedback: AppUpgradeController.SettingsFeedback?
    upToDate.check { feedback = $0 }
    try wait("settings receives its own update result") { feedback == .current }
    assert(upToDate.notice.isEmpty && upToDate.error.isEmpty)
    upToDate.check()
    try wait("menu check still reports its result") { !upToDate.notice.isEmpty }

    let failed = AppUpgradeController { _ in throw URLError(.notConnectedToInternet) }
    failed.check { feedback = $0 }
    try wait("settings receives an inline failure") { feedback == .failed }
    assert(failed.notice.isEmpty && failed.error.isEmpty)

    let release = AppRelease(
      schema: 1, version: "9.0.0", protocol: "jam/test", minMacOS: "14.0", assets: [])
    JamDefaults.shared.removeObject(forKey: "appUpgradeState")
    let controller = AppUpgradeController { request in
      assert(request["action"] as? String == "check")
      return try JSONEncoder().encode(
        AppUpgradeCheck(current: "0.0.9", available: true, release: release))
    }
    controller.managed = true
    let previousError = store.error
    defer {
      store.error = previousError
      JamDefaults.shared.removeObject(forKey: "appUpgradeState")
    }
    let serverWarning = "incompatible jam daemon; update the server from Machines"
    store.error = ""
    let window = NSWindow(
      contentRect: NSRect(x: -3000, y: -3000, width: 700, height: 600),
      styleMask: [.titled], backing: .buffered, defer: false)
    window.appearance = NSAppearance(named: .darkAqua)
    var toolbarWidth: CGFloat = 0
    var overlayHeight: CGFloat = 0
    let anchorWidth: CGFloat = 1
    let host = NSHostingView(
      rootView: VStack(alignment: .trailing) {
        HStack(spacing: 0) {
          Color.clear.frame(width: anchorWidth, height: 24)
          UpgradeAvailableChip(controller: controller)
        }
        .fixedSize()
        .onGeometryChange(for: CGFloat.self, of: { $0.size.width }) { toolbarWidth = $0 }
        Spacer()
        AppStatusOverlay(store: store, controller: controller)
          .onGeometryChange(for: CGFloat.self, of: { $0.size.height }) { overlayHeight = $0 }
      }.padding(8).background(Color(nsColor: .windowBackgroundColor)))
    window.contentView = host
    window.orderFront(nil)
    defer { window.orderOut(nil) }
    try wait("upgrade toolbar laid out with no chip") {
      toolbarWidth == anchorWidth && overlayHeight > 0
    }
    let emptyHeight = overlayHeight
    store.error = serverWarning
    try wait("server warning occupies the overlay") { overlayHeight > emptyHeight + 30 }
    let warningHeight = overlayHeight
    controller.check()
    try wait("manual check finds update") { controller.available?.version == release.version }
    try wait("upgrade chip occupies space in the toolbar") { toolbarWidth - anchorWidth > 60 }
    RunLoop.current.run(until: Date().addingTimeInterval(0.3))
    assert(
      overlayHeight == warningHeight && store.error == serverWarning,
      "The toolbar chip must leave the server warning visible on its own")
    controller.managed = false
    controller.notice = "9.0.0 is available"
    store.error = serverWarning
    try wait("unmanaged builds leave the toolbar empty") {
      toolbarWidth == anchorWidth
    }
    RunLoop.current.run(until: Date().addingTimeInterval(0.3))
    assert(
      overlayHeight == warningHeight && store.error == serverWarning,
      "The server warning must also stay visible on its own in development builds")
    print(
      "Manual update checks show the upgrade chip alongside errors in release builds."
    )
  }

  static func checkUpdateSettingsControls(store: Store) throws {
    JamDefaults.shared.removeObject(forKey: "appUpgradeState")
    let previousSettings = store.showSettings
    defer {
      store.showSettings = previousSettings
      JamDefaults.shared.removeObject(forKey: "appUpgradeState")
    }
    let release = AppRelease(
      schema: 1, version: "9.0.0", protocol: "jam/test", minMacOS: "14.0", assets: [])
    for managed in [false, true] {
      JamDefaults.shared.removeObject(forKey: "appUpgradeState")
      let controller = AppUpgradeController { request in
        switch request["action"] as? String {
        case "eligibility":
          if !managed { throw NSError(domain: "Development build", code: 1) }
          return Data("{}".utf8)
        case "pending": return Data("[]".utf8)
        case "check":
          return try JSONEncoder().encode(
            AppUpgradeCheck(current: "0.0.3", available: true, release: release))
        case "stage":
          return try JSONEncoder().encode(
            AppUpgradeStage(
              staged: .init(
                directory: "/tmp/fixture", release: release, archive: "/tmp/fixture.zip"),
              plan: .init(
                installation: "/tmp/Jam.app", localRunning: false, targets: [], offline: [],
                appPIDs: [])))
        default: throw NSError(domain: "Unexpected settings updater action", code: 1)
        }
      }
      controller.configure(automatic: false)
      assert(!controller.canPrepareUpdate, "Upgrade was enabled before checking")
      controller.check()
      try wait("settings update check") {
        controller.settingsRelease == release && controller.managed == managed
      }
      assert(controller.canPrepareUpdate == managed)
      controller.requiredMinimum = "10.0.0"
      assert(controller.settingsRelease == nil && !controller.canPrepareUpdate)
      controller.requiredMinimum = nil
      assert(
        controller.notice.isEmpty, "The available version must not become an explanatory notice")
      if !managed {
        assert(controller.available == nil, "Development builds must not show the upgrade chip")
        controller.prepareFromSettings {
          assertionFailure("Development builds must keep Settings open")
        }
        assert(!controller.showSheet, "Development builds must not start an upgrade")
        continue
      }
      assert(controller.available == release && controller.settingsRelease == release)
      let parent = NSWindow(
        contentRect: NSRect(x: -3000, y: -3000, width: 800, height: 600),
        styleMask: [.titled], backing: .buffered, defer: false)
      store.showSettings = false
      parent.contentView = NSHostingView(
        rootView: UpdateSettingsFixture(store: store, controller: controller))
      parent.orderFront(nil)
      defer { parent.orderOut(nil) }
      store.showSettings = true
      try wait("settings sheet") { parent.attachedSheet != nil }
      let settings = parent.attachedSheet
      controller.prepareFromSettings { store.showSettings = false }
      try wait("upgrade confirmation replaces settings") {
        controller.phase == .ready && parent.attachedSheet != nil
          && parent.attachedSheet !== settings
      }
      assert(parent.attachedSheet?.sheetParent === parent)
      assert(parent.attachedSheet?.attachedSheet == nil)
      controller.cancel()
      try wait("cancel upgrade returns to the workspace") { parent.attachedSheet == nil }
      assert(!store.showSettings)
    }
    print(
      "Settings upgrade passed: development builds stay in Settings, managed upgrades return to the workspace on Cancel."
    )
  }

  static func checkPersistenceObservation() {
    let store = Store()
    let disabled = ["persistent": false]
    store.observePersistence(disabled, endpoint: "remote", previous: nil)
    let pending = store.remotePersistence["remote"]
    assert(pending == false)
    store.remotePersistence["remote"] = true
    store.observePersistence(disabled, endpoint: "remote", previous: pending)
    assert(store.remotePersistence["remote"] == true, "Ignore a poll started before enabling")
    store.observePersistence(disabled, endpoint: "remote", previous: true)
    assert(store.remotePersistence["remote"] == false, "A fresh poll must pick up external changes")
  }

  static func checkFirstServerObservation() {
    let store = Store()
    let host = ["incarnation": "first"]
    store.stateRevisions[""] = 1
    store.observeServer(host, endpoint: "")
    assert(!store.pendingServerRecovery.contains(""), "The launch workspace is already live")
    store.observeServer(["incarnation": "second"], endpoint: "")
    assert(store.pendingServerRecovery.contains(""), "A replacement daemon needs recovery")

    store.stateRevisions["remote"] = 1
    store.observeServer(host, endpoint: "remote")
    assert(store.pendingServerRecovery.contains("remote"), "A remote snapshot may be stale")
  }

  static func checkServerRecovery(
    store: Store, destinations: [(String, String, [String])], window: NSWindow
  ) throws {
    let (workspace, tab, visible) = destinations[0]
    window.makeKeyAndOrderFront(nil)
    NSApp.activate(ignoringOtherApps: true)
    store.select(workspace, tab: tab)
    func mirrorState() -> String {
      let panes = visible.map { id -> String in
        guard let view = store.terminalViews.existing(id) else { return "\(id): no view" }
        return "\(id): mounted=\(view.window === window) ready=\(view.meta["ready"] ?? false) "
          + "matchingSize=\(matchesGeometry(view)) error=\(store.paneErrors[id] ?? "none")"
      }
      return "key=\(window.isKeyWindow) active=\(NSApp.isActive) " + panes.joined(separator: ", ")
    }
    try wait("recovery fixture owns its visible terminals", details: mirrorState()) {
      NSApp.isActive && window.isKeyWindow && window.attachedSheet == nil
        && visible.allSatisfy { id in
          guard let view = store.terminalViews.existing(id) else { return false }
          return view.window === window && matchesGeometry(view)
        }
    }
    let host = rpc("HostInfo")["HostInfo"] as! [String: Any]
    store.observeServer(host, endpoint: "")
    apply(rpc("State"), to: store)
    let oldIncarnation = host["incarnation"] as! String
    let marker = "jam-recovery-must-not-replay"
    _ = rpc(["Send": ["pane": visible[0], "data": Array("printf '\(marker)\\n'\n".utf8)]])
    try wait {
      (rpc(["Capture": ["pane": visible[0]]])["Capture"] as? String ?? "").contains(marker)
    }

    // Restart only this fixture's daemon. Its socket and state live in a private
    // temporary directory, never in the user's running Jam instance.
    // Exercise the same Store action as the Machines confirmation, including
    // recovery when an incompatible initial connection never became ready.
    store.ready = false
    store.connected = false
    store.connectionError = "incompatible jam daemon; update the server from Machines"
    store.error = store.connectionError
    store.paneErrors[visible[0]] = "Reconnecting to terminal…"
    store.performServerAction("", kind: .restart, force: true, interactive: false)
    try wait("confirmed machine restart") { !store.serverBusy.contains("") }
    assert(store.ready && store.connected, "A verified update left startup blocked")
    try wait("obsolete connection warning clears") { store.error.isEmpty }
    let newHost = rpc("HostInfo")["HostInfo"] as! [String: Any]
    assert(newHost["incarnation"] as! String != oldIncarnation)
    try wait("visible panes recover after server restart") {
      visible.allSatisfy { store.panes[$0]?.exited == false && !store.restartingPanes.contains($0) }
    }
    let hidden = destinations.dropFirst().flatMap { $0.2 }
    assert(hidden.allSatisfy { store.panes[$0]?.exited == true }, "Hidden tabs started eagerly")
    try wait("terminal mirrors reattach", details: mirrorState()) {
      visible.allSatisfy { id in
        guard let view = store.terminalViews.existing(id) else { return false }
        return view.window === window && view.meta["ready"] as? Bool == true
          && store.paneErrors[id] == nil && matchesGeometry(view)
          && !(view.accessibilityValue() as? String ?? "").contains(marker)
      }
    }
    // Wait for the fresh interactive shell to finish its terminal setup before
    // sending input; its startup can flush keystrokes queued before the prompt.
    try wait("fresh shell prompt") {
      let text = rpc(["Capture": ["pane": visible[0]]])["Capture"] as? String ?? ""
      return text.contains("jam-test>")
    }
    // Exiting a shell on the same daemon must stay stopped after a routine poll
    // or transport reconnect; only a changed incarnation triggers recovery.
    let sent = rpc(["Send": ["pane": visible[0], "data": Array("exit\n".utf8)]])
    assert(sent["error"] == nil, "First input after recovery failed: \(sent)")
    try wait("shell exits") {
      apply(rpc("State"), to: store)
      return store.panes[visible[0]]?.exited == true
    }
    store.observeServer(newHost, endpoint: "")
    apply(rpc("State"), to: store)
    assert(!store.restartingPanes.contains(visible[0]))
    RunLoop.current.run(until: Date().addingTimeInterval(0.15))
    assert(store.panes[visible[0]]?.exited == true)
    assert((store.paneSizes[visible[0]]?.height ?? 0) > 500, "Stopped pane collapsed vertically")
    print(
      "Server recovery passed: visible shells restart, hidden tabs wait, mirrors reattach, intentional exits stay stopped."
    )
  }

  static func checkReconnectingMachine(store: Store, window: NSWindow) {
    let remote = "empty-test"
    store.workspaces.append(
      Workspace(id: remote + "|cached", name: "Cached", path: "/cached", tabs: []))
    store.loadedRemotes.insert(remote)
    store.remoteMessages[remote] = "Connection timed out"
    store.remoteConnecting.insert(remote)
    RunLoop.current.run(until: Date().addingTimeInterval(0.3))
    let outline = sidebar(in: window)
    let machine = outline.coordinator!.items["machine:" + remote]!
    let cached = machine.children.first { $0.workspace?.id == remote + "|cached" }!
    func cachedRow() -> WorkspaceRow {
      outline.rowView(atRow: outline.row(forItem: cached), makeIfNecessary: true) as! WorkspaceRow
    }
    assert(!cachedRow().live && cachedRow().toolTip == nil)
    let workspaceMenu = outline.coordinator!.menu(machine)
    assert(workspaceMenu.items.map(\.title) == ["New Workspace"])
    assert(!workspaceMenu.items[0].isEnabled)
    let row = outline.row(forItem: machine)
    let count = outline.numberOfRows
    let cell = outline.view(atColumn: 0, row: row, makeIfNecessary: true) as! WorkspaceCell
    assert(
      cell.titleRow.subviews.compactMap { ($0 as? NSTextField)?.stringValue }.contains(
        "Reconnecting…"))
    let connecting = cell.titleRow.subviews.compactMap { $0 as? NSTextField }.first {
      $0.stringValue == "Reconnecting…"
    }!
    assert(
      abs(connecting.frame.maxX - (cell.titleRow.bounds.maxX - 8)) < 1,
      "Connection label should be trailing-aligned")
    assert(machine.connectionAttempt && !machine.children.isEmpty)
    assert(outline.frameOfOutlineCell(atRow: row).isEmpty)
    let rowView = outline.rowView(atRow: row, makeIfNecessary: true)!
    assert(rowView.subviews.contains { $0 is NSProgressIndicator && !$0.isHidden })
    store.remoteConnecting.remove(remote)
    store.pausedRemotes.insert(remote)
    RunLoop.current.run(until: Date().addingTimeInterval(0.1))
    let offlineCell = outline.view(atColumn: 0, row: row, makeIfNecessary: true) as! WorkspaceCell
    assert(
      offlineCell.titleRow.subviews.compactMap { ($0 as? NSTextField)?.stringValue }.contains(
        "Offline"))
    assert(!machine.connectionAttempt && machine.offline)
    let selected = store.selected
    let selection = outline.selectedRowIndexes
    func clickRow(_ index: Int) {
      let rect = outline.rect(ofRow: index)
      let point = NSPoint(x: rect.midX, y: rect.midY)
      let click = NSEvent.mouseEvent(
        with: .leftMouseDown, location: outline.convert(point, to: nil), modifierFlags: [],
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
        context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
      outline.mouseDown(with: click)
    }
    let generation = store.remoteConnectionGenerations[remote, default: 0]
    clickRow(row)
    clickRow(outline.row(forItem: cached))
    assert(store.pausedRemotes.contains(remote) && !store.remoteConnecting.contains(remote))
    assert(store.remoteConnectionGenerations[remote, default: 0] == generation)
    assert(
      store.selected == selected && outline.selectedRowIndexes == selection,
      "An offline heading and its cached workspace must leave selection unchanged")

    let menu = store.machineMenu(remote)
    assert(menu.item(withTitle: "Reconnect")?.isEnabled == true)
    menu.performActionForItem(at: menu.indexOfItem(withTitle: "Reconnect"))
    assert(store.remoteConnecting.contains(remote))
    assert(store.remoteConnectionGenerations[remote, default: 0] == generation + 1)
    assert(store.machineMenu(remote).item(withTitle: "Reconnect")?.isEnabled == false)
    clickRow(row)
    assert(store.remoteConnectionGenerations[remote, default: 0] == generation + 1)
    assert(store.selected == selected && outline.selectedRowIndexes == selection)
    // Invalidate this fake remote's asynchronous completion before continuing.
    store.remoteConnectionGenerations[remote, default: 0] &+= 1
    store.remoteConnecting.remove(remote)
    store.remoteLoading.remove(remote)
    store.remoteMessages[remote] = "Connected"
    store.remoteLoading.insert(remote)  // A healthy background poll is not a reconnect.
    RunLoop.current.run(until: Date().addingTimeInterval(0.1))
    assert(outline.numberOfRows == count && !machine.connectionAttempt && !machine.offline)
    assert(cachedRow().live && cachedRow().toolTip != nil)
    assert(!outline.frameOfOutlineCell(atRow: row).isEmpty)
    assert(!rowView.subviews.contains { $0 is NSProgressIndicator && !$0.isHidden })
    store.remoteLoading.remove(remote)
    store.workspaces.removeAll { $0.id == remote + "|cached" }
    RunLoop.current.run(until: Date().addingTimeInterval(0.3))
    print(
      "Reconnect UI passed: Connecting/Offline labels, active spinner, stable cached workspaces, and quiet healthy polls."
    )
  }

  static func checkSidebarAlignment(window: NSWindow, store: Store) {
    let id = "alignment-workspace"
    let other = "alignment-other"
    func apply(branch: Bool?) {
      var workspace: [String: Any] = [
        "id": id, "name": "Project", "path": "/repo", "tabs": [], "repository": "/repo/.git",
        "branch": "main",
      ]
      if let branch {
        workspace["context"] =
          branch
          ? ["path": "/repo", "ready": true, "repository": "/repo/.git", "branch": "main"]
          : ["path": "/repo", "ready": false]
      }
      store.selected = other
      store.apply(
        [
          "workspace_model": 1, "revision": 300,
          "workspaces": [["id": other, "name": "Other", "path": "/tmp", "tabs": []], workspace],
          "panes": [],
        ],
        endpoint: "")
      RunLoop.current.run(until: Date().addingTimeInterval(0.3))
    }
    for branch in [nil, false, true, false, true] as [Bool?] {
      apply(branch: branch)
      let outline = sidebar(in: window)
      let item = outline.coordinator!.items[":" + id]!
      let row = outline.row(forItem: item)
      let rowView = outline.rowView(atRow: row, makeIfNecessary: false)!
      let cell = outline.view(atColumn: 0, row: row, makeIfNecessary: false) as! WorkspaceCell
      let icon = cell.subviews.compactMap { $0 as? NSImageView }.first!
      let center = rowView.convert(icon.bounds, from: icon).midY
      print(
        "Alignment: branch=\(String(describing: branch)), row=\(rowView.bounds.height), cell=\(cell.bounds.height), icon=\(center), expected=\(rowView.bounds.midY)"
      )
      assert(
        abs(center - rowView.bounds.midY) <= 1, "Sidebar icon is not centered before selection")
      store.select(id)
      RunLoop.current.run(until: Date().addingTimeInterval(0.05))
      assert(
        abs(rowView.convert(icon.bounds, from: icon).midY - center) <= 1,
        "Selection moved sidebar contents")
    }
    print("Sidebar alignment remains stable when repository metadata arrives after restart.")
  }

  static func checkWorktreeMembership(window: NSWindow, store: Store) throws {
    let parent = "container-test"
    let other = "other-container-test"
    func workspace(_ id: String, _ repository: String?, _ owner: String?) -> [String: Any] {
      var row: [String: Any] = ["id": id, "name": id, "path": "/" + id, "tabs": []]
      if let repository {
        row["repository"] = repository + "/.git"
        row["main_path"] = repository
        row["branch"] = "feature"
      }
      if let owner {
        row["parent"] = owner
        row["linked_checkout"] = true
      }
      return row
    }
    var roots = [workspace(parent, nil, nil), workspace(other, nil, nil)]
    var children = [
      workspace("a-worktree", "/repo-a", parent),
      workspace("other-worktree", "/repo-a", other),
    ]
    func apply() {
      store.apply(
        ["workspace_model": 1, "revision": 200, "panes": [], "workspaces": roots + children],
        endpoint: "")
      RunLoop.current.run(until: Date().addingTimeInterval(0.3))
    }
    apply()
    let outline = sidebar(in: window)
    let root = outline.coordinator!.items[":" + parent]!
    assert(root.children.count == 1 && root.children[0].workspace?.id == "a-worktree")
    assert(!root.children[0].repositoryGroup)
    let child = root.children[0]
    store.capabilitiesByEndpoint["", default: []].insert("worktree_regroup")
    let menu = outline.coordinator!.menu(child)
    assert(menu.item(withTitle: "Convert to Workspace") != nil)
    let move = menu.item(withTitle: "Move to Workspace…")!
    _ = NSApp.sendAction(move.action!, to: move.target, from: move)
    try wait("worktree destination sheet") { window.attachedSheet != nil }
    try captureDialog(window.attachedSheet, name: "worktree-destination")
    store.regrouping = nil
    try wait("dismiss worktree destination") { window.attachedSheet == nil }
    children.insert(workspace("b-worktree", "/repo-b", parent), at: 1)
    apply()
    assert(root.children.count == 2 && root.children.allSatisfy(\.repositoryGroup))
    assert(
      Set(root.children.flatMap { $0.children.compactMap { $0.workspace?.id } }) == [
        "a-worktree", "b-worktree",
      ])
    let identities = root.children
    roots[0]["name"] = "Pinned"
    roots[0]["context"] = [
      "path": "/repo-a", "ready": true, "repository": "/repo-a/.git", "branch": "main",
    ]
    apply()
    roots[0]["context"] = [
      "path": "/repo-b", "ready": true, "repository": "/repo-b/.git", "branch": "main",
    ]
    apply()
    assert(outline.coordinator!.items[":" + parent] === root)
    assert(root.workspace?.context?.repository == "/repo-b/.git")
    assert(zip(root.children, identities).allSatisfy { $0 === $1 })
    roots[0]["name"] = "~"
    roots[0]["context"] = ["path": "/home/test", "ready": true]
    apply()
    assert(root.children.count == 2)
    assert(store.openedCheckoutPaths(in: parent).contains("/a-worktree"))
    assert(!store.openedCheckoutPaths(in: other).contains("/a-worktree"))
    for group in root.children {
      let row = outline.row(forItem: group)
      outline.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
      assert(outline.selectedRow != row, "Repository headings must not select a workspace")
    }
    children.removeAll { $0["id"] as? String == "b-worktree" }
    apply()
    assert(root.children.count == 1 && root.children[0].workspace?.id == "a-worktree")
    assert(!root.children[0].repositoryGroup)
    print(
      "Workspace membership UI passed: two repositories, stable groups through cd, and independent containers."
    )
  }

  static func checkEmptyGroups(store: Store, window: NSWindow) {
    store.remotes = [RemoteMachine(id: "empty-test", name: "Empty", destination: "unused")]
    store.loadedRemotes.insert("empty-test")
    RunLoop.current.run(until: Date().addingTimeInterval(0.05))
    let outline = sidebar(in: window)
    let item = outline.coordinator!.items["machine:empty-test"]!
    func check(expandable: Bool) {
      let row = outline.row(forItem: item)
      assert(row >= 0 && outline.isExpandable(item) == expandable)
      assert(outline.frameOfOutlineCell(atRow: row).isEmpty == !expandable)
      assert(outline.disclosureHitRect(atRow: row).isEmpty == !expandable)
    }
    check(expandable: false)
    store.workspaces.append(
      Workspace(id: "empty-test|workspace", name: "Workspace", path: "/unused", tabs: []))
    RunLoop.current.run(until: Date().addingTimeInterval(0.3))
    check(expandable: true)
    let row = outline.row(forItem: item)
    let icon = outline.frameOfOutlineCell(atRow: row)
    let hit = outline.disclosureHitRect(atRow: row)
    for point in [NSPoint(x: hit.minX + 1, y: hit.midY), NSPoint(x: icon.midX, y: icon.midY)] {
      assert(outline.hitTest(outline.convert(point, to: outline.superview)) === outline)
      let wasExpanded = outline.isItemExpanded(item)
      let event = NSEvent.mouseEvent(
        with: .leftMouseDown, location: outline.convert(point, to: nil), modifierFlags: [],
        timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0,
        clickCount: 1, pressure: 1)!
      outline.mouseDown(with: event)
      RunLoop.current.run(until: Date().addingTimeInterval(0.3))
      assert(outline.isItemExpanded(item) != wasExpanded)
    }
    store.workspaces.removeAll { $0.id == "empty-test|workspace" }
    RunLoop.current.run(until: Date().addingTimeInterval(0.3))
    check(expandable: false)
    print("Native sidebar disclosure passed: empty, populated, and last workspace removed.")
  }

  static func sidebar(in window: NSWindow) -> WorkspaceOutline { findSidebar(in: window)! }

  static func findSidebar(in window: NSWindow) -> WorkspaceOutline? {
    func find(in view: NSView) -> WorkspaceOutline? {
      if let outline = view as? WorkspaceOutline { return outline }
      return view.subviews.lazy.compactMap { find(in: $0) }.first
    }
    return find(in: window.contentView!)
  }

  static func checkWorkspaceHandoff(store: Store, window: NSWindow) {
    let remote = "empty-test"
    store.remoteMessages[remote] = "Connected"
    store.capabilitiesByEndpoint[remote] = []
    var creation = WorkspaceCreation(
      endpoint: remote, previous: store.selected, action: .new, name: "~", path: "/home/test")
    store.workspaceCreations[creation.id] = creation
    store.selected = creation.id
    store.tab = ""
    store.focus = ""
    RunLoop.current.run(until: Date().addingTimeInterval(0.3))
    let outline = sidebar(in: window)
    let pending = outline.coordinator!.items[remote + ":" + creation.id]!
    let row = outline.row(forItem: pending)
    let rect = outline.rect(ofRow: row)
    let count = outline.numberOfRows
    let pollEpoch = store.workspaceCreationEpochs[remote, default: 0]
    let created = creation.proposedID
    let state: [String: Any] = [
      "revision": 100,
      "workspaces": [["id": created, "name": "~", "path": "/home/test", "tabs": []]],
      "panes": [],
    ]
    // A fast poll must not insert the real row alongside the pending one.
    assert(store.applyRefresh(state, endpoint: remote, creationEpoch: pollEpoch))
    RunLoop.current.run(until: Date().addingTimeInterval(0.05))
    assert(!store.displayedWorkspaces.contains { $0.id == created })
    assert(outline.numberOfRows == count && outline.row(forItem: pending) == row)

    creation.result = created
    store.finishWorkspaceCreation(creation, state: state)
    let deadline = Date().addingTimeInterval(0.35)
    repeat {
      RunLoop.current.run(until: Date().addingTimeInterval(0.002))
      assert(outline.numberOfRows == count, "Workspace handoff removed or duplicated a row")
      assert(outline.row(forItem: pending) == row && outline.rect(ofRow: row) == rect)
    } while Date() < deadline
    assert(outline.coordinator!.items[remote + ":" + created] === pending)
    assert(pending.workspace?.id == created && store.selected == created)
    assert(!store.isCreatingWorkspace(created))
    assert(store.displayedWorkspaces.filter { $0.id == created }.count == 1)
    // An older poll arriving after completion must not remove the new workspace.
    assert(
      !store.applyRefresh(
        ["workspaces": [], "panes": []], endpoint: remote, creationEpoch: pollEpoch))
    assert(store.workspaces.contains { $0.id == created })
    // Finish another action after navigation, while a workspace drag is active.
    var later = WorkspaceCreation(
      endpoint: remote, previous: created, action: .open("/demo"), name: "demo", path: "/demo")
    store.workspaceCreations[later.id] = later
    store.select(later.id)
    store.select(created)
    later.result = later.proposedID
    let newest: [String: Any] = [
      "revision": 101, "panes": [],
      "workspaces": [
        ["id": created, "name": "~", "path": "/home/test", "tabs": []],
        ["id": later.proposedID, "name": "demo", "path": "/demo", "tabs": []],
        ["id": remote + "|other", "name": "Other", "path": "/other", "tabs": []],
      ],
    ]
    store.reorderingWorkspaces = true
    store.finishWorkspaceCreation(later, state: newest)
    assert(store.isCreatingWorkspace(later.id))
    store.reorderingWorkspaces = false
    assert(store.selected == created && !store.isCreatingWorkspace(later.id))
    assert(store.displayedWorkspaces.contains { $0.id == remote + "|other" })

    var failed = WorkspaceCreation(
      endpoint: remote, previous: created, action: .open("/missing"), name: "missing",
      path: "/missing")
    store.workspaceCreations[failed.id] = failed
    store.select(failed.id)
    failed.failure = "ssh: connect to host fixture port 22: Connection refused"
    store.finishWorkspaceCreation(failed, state: nil)
    assert(store.selected == failed.id && store.workspaceCreations[failed.id]?.failure != nil)
    RunLoop.current.run(until: Date().addingTimeInterval(0.3))
    // The wrapped connection error must not push the sidebar out of the window.
    let ancestors = sequence(first: outline as NSView, next: { $0.superview })
    let split = ancestors.first { $0 is NSSplitView }!
    assert(split.frame.height <= window.frame.height, "Clipped workspace split: \(split.frame)")
    store.dismissCreation(failed)
    assert(store.selected == created && !store.isCreatingWorkspace(failed.id))
    print("Workspace handoff, navigation, concurrent layout, and inline failure checks passed.")
  }

  static func checkWorkspaceToolbar() throws {
    let store = Store()
    store.preview()
    store.theme = .midnight
    let preview = FilePreview(
      reader: PreviewReader(pane: "preview-a"), location: PreviewLocation(path: "preview.png"))
    let window = NSWindow(
      contentRect: NSRect(x: -3000, y: -3000, width: 1400, height: 550),
      styleMask: [.titled, .resizable, .fullSizeContentView], backing: .buffered, defer: false)
    window.titleVisibility = .hidden
    window.appearance = NSAppearance(named: .darkAqua)
    window.toolbarStyle = .unifiedCompact
    let hosting = NSHostingController(rootView: ServerSheetFixture(store: store))
    hosting.sceneBridgingOptions = .toolbars
    hosting.sizingOptions = []
    window.contentViewController = hosting
    window.orderFront(nil)
    defer { window.orderOut(nil) }
    func item(_ id: String) -> NSRect? {
      guard
        let view = window.toolbar?.visibleItems?.first(where: { $0.itemIdentifier.rawValue == id })?
          .view
      else { return nil }
      return view.convert(view.bounds, to: nil)
    }
    var plainActions: CGFloat = 0
    for (width, upgrade, drawer) in [
      (1400, false, false), (1400, true, true), (800, true, true), (800, false, true),
    ] {
      window.setContentSize(NSSize(width: width, height: 550))
      store.appUpgrade.managed = upgrade
      store.appUpgrade.available =
        upgrade
        ? AppRelease(
          schema: 1, version: "9.0.0", protocol: "jam/test", minMacOS: "14.0", assets: []) : nil
      let surface = store.previewSurface!
      store.filePreviews[surface] = drawer ? preview : nil
      try wait("tabs and settings at opposite toolbar edges (\(width) points)") {
        guard let tabs = item("workspace-tabs"), let actions = item("workspace-settings") else {
          return false
        }
        return toolbarTabs(window).contains { $0.tabID == store.tab && $0.visibleRect.width >= 60 }
          && (0...22).contains(window.frame.width - actions.maxX) && tabs.maxX < actions.minX
          && actions.width >= (upgrade ? plainActions + 60 : 1)
      }
      if !upgrade { plainActions = item("workspace-settings")!.width }
      if drawer && width == 1400 {
        // AppKit draws toolbar controls separately. Sample the window backing beneath
        // them, across the sidebar, workspace and drawer, in the same color space.
        for theme in JamTheme.allCases {
          store.theme = theme
          try wait("window adopts \(theme.title) background") {
            window.backgroundColor == theme.background && window.titlebarAppearsTransparent
          }
          RunLoop.current.run(until: Date().addingTimeInterval(0.12))
          let view = window.contentView!.superview!
          view.layoutSubtreeIfNeeded()
          // AppKit can clear parts of the frame while drawing it. Capture the
          // frame with alpha, then composite it as WindowServer would.
          let strip = NSRect(
            x: view.bounds.minX, y: view.isFlipped ? view.bounds.minY : view.bounds.maxY - 76,
            width: view.bounds.width, height: 76)
          let frame = view.bitmapImageRepForCachingDisplay(in: strip)!
          view.cacheDisplay(in: strip, to: frame)
          let context = CGContext(
            data: nil, width: frame.pixelsWide, height: frame.pixelsHigh,
            bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
          var background: NSColor = window.backgroundColor
          window.effectiveAppearance.performAsCurrentDrawingAppearance {
            background = background.usingColorSpace(.sRGB)!
          }
          let pixels = CGRect(x: 0, y: 0, width: context.width, height: context.height)
          context.setFillColor(background.cgColor)
          context.fill(pixels)
          context.draw(frame.cgImage!, in: pixels)
          let bitmap = NSBitmapImageRep(cgImage: context.makeImage()!)
          if let dir = ProcessInfo.processInfo.environment["JAM_MODAL_PREVIEWS"] {
            try bitmap.representation(using: .png, properties: [:])?.write(
              to: URL(fileURLWithPath: dir).appendingPathComponent(
                "workspace-toolbar-" + theme.rawValue + ".png"))
          }
          let expected = [
            background.redComponent, background.greenComponent, background.blueComponent,
          ]
          for x in [0.1, 0.5, 0.80] {
            var pixel = [Int](repeating: 0, count: bitmap.samplesPerPixel)
            bitmap.getPixel(
              &pixel, atX: Int(CGFloat(bitmap.pixelsWide) * x), y: 16 * bitmap.pixelsHigh / 76)
            assert(
              zip(pixel, expected).allSatisfy { abs(CGFloat($0.0) / 255 - $0.1) < 0.012 },
              "\(theme.title) toolbar at \(x): \(pixel), expected \(expected)")
          }
        }
      }
    }
    window.setContentSize(NSSize(width: 1400, height: 550))
    store.filePreviews[store.previewSurface!] = nil
    let original = store.current!.tabs[0]
    let owner = store.workspaces.firstIndex { $0.id == store.current!.id }!
    let sample = ["first", "closing", "third", "fourth"].map {
      Tab(id: $0, name: $0, root: original.root)
    }
    store.workspaces[owner].tabs = sample
    store.tab = "closing"
    try wait("four visible tabs before closing the middle one") {
      toolbarTabs(window).filter { $0.visibleRect.width >= $0.bounds.width - 1 }.count == 4
    }
    RunLoop.current.run(until: Date().addingTimeInterval(0.25))
    try checkMiddleRemoval(
      views: { Dictionary(uniqueKeysWithValues: toolbarTabs(window).map { ($0.tabID, $0) }) },
      remove: {
        store.workspaces[owner].tabs.remove(at: 1)
        store.tab = "third"
      })
    print("Workspace toolbar passed at 800 and 1400 points, with the drawer and upgrade control.")
  }

  static func checkMiddleRemoval(views: () -> [String: NSView], remove: () -> Void) throws {
    func x(_ view: NSView) -> CGFloat { view.convert(view.bounds, to: nil).minX }
    let before = views().mapValues(x)
    let target = before["closing"]!
    remove()
    var sawFade = false
    var sawSlide = false
    var lastX = before["third"]!
    let end = Date().addingTimeInterval(0.52)
    repeat {
      RunLoop.current.run(until: Date().addingTimeInterval(0.006))
      let current = views()
      for id in ["first", "third", "fourth"] {
        guard let view = current[id] else { preconditionFailure("Missing surviving item: \(id)") }
        assert(view.visibleRect.width >= view.bounds.width - 1, "Trailing item clipped: \(id)")
      }
      let third = x(current["third"]!)
      assert(abs(x(current["first"]!) - before["first"]!) <= 1, "Leading item shifted")
      assert(
        abs((x(current["fourth"]!) - third) - (before["fourth"]! - before["third"]!)) <= 1,
        "Trailing items separated")
      assert(third <= lastX + 1 && third >= target - 1, "Trailing items reversed or overshot")
      if let outgoing = current["closing"], presentationOpacity(outgoing) > 0.02 {
        assert(
          abs(x(outgoing) - target) <= 1 && abs(third - before["third"]!) <= 1,
          "The gap closed before the outgoing item faded")
        sawFade = sawFade || presentationOpacity(outgoing) < 0.98
      }
      sawSlide = sawSlide || (third < before["third"]! - 1 && third > target + 1)
      lastX = third
    } while Date() < end
    assert(abs(lastX - target) <= 1 && views()["closing"] == nil)
    assert(
      NSWorkspace.shared.accessibilityDisplayShouldReduceMotion || (sawFade && sawSlide),
      "Expected a fade followed by a slide")
  }

  static func presentationOpacity(_ view: NSView) -> Float {
    var opacity: Float = 1
    var layer = view.layer
    while let current = layer {
      opacity *= (current.presentation() ?? current).opacity
      layer = current.superlayer
    }
    return opacity
  }

  static func checkPaneHeaderTransition() throws {
    let store = Store()
    let id = "preview-a"
    store.panes[id] = Pane(id: id, title: "Terminal", cwd: "/tmp", status: "idle", exited: false)
    let window = NSWindow(
      contentRect: NSRect(x: -3000, y: -3000, width: 520, height: 140),
      styleMask: [.borderless], backing: .buffered, defer: false)
    let host = NSHostingView(rootView: PaneCard(id: id).environmentObject(store))
    window.contentView = host
    window.orderFront(nil)
    defer { window.orderOut(nil) }
    RunLoop.current.run(until: Date().addingTimeInterval(0.1))
    func indicator(_ view: NSView) -> ActivityDotView? {
      if let dot = view as? ActivityDotView { return dot }
      for child in view.subviews {
        if let dot = indicator(child) { return dot }
      }
      return nil
    }
    for provider: String? in ["claude", nil, "codex", nil] {
      store.panes[id]?.agentProvider = provider
      let end = Date().addingTimeInterval(0.32)
      var fading = false
      repeat {
        RunLoop.current.run(until: Date().addingTimeInterval(0.008))
        if let dot = indicator(host) {
          let opacity = presentationOpacity(dot)
          fading = fading || (opacity > 0.01 && opacity < 0.99)
        }
      } while Date() < end
      assert((indicator(host) != nil) == (provider != nil))
      assert(
        fading || NSWorkspace.shared.accessibilityDisplayShouldReduceMotion,
        "Pane header should crossfade when switching to \(provider ?? "shell")")
    }
    print("Pane header crossfades on Claude and Codex launch and exit.")
  }

  static func checkHostedLinks() throws {
    let store = Store()
    let response = rpc([
      "CreateWorkspace": ["path": NSTemporaryDirectory(), "name": "Preview links"]
    ])
    guard let state = response["State"] as? [String: Any],
      let workspace = (state["workspaces"] as? [[String: Any]])?.last?["id"] as? String,
      let pane = (state["panes"] as? [[String: Any]])?.first(where: {
        $0["workspace"] as? String == workspace
      })?["id"] as? String
    else { throw NSError(domain: "Could not create preview link fixture", code: 1) }
    defer { _ = rpc(["WorkspaceClose": ["workspace": workspace, "group": false]]) }
    let url = "http://localhost:8080/docs?tab=api#start"
    for (name, address) in [("Preview", url), ("API docs", "https://example.test/api")] {
      let action = ["op": "add", "name": name, "url": address]
      let result = rpc(["PaneLinks": ["pane": pane, "action": action] as [String: Any]])
      assert(result["PaneLink"] != nil, "\(result)")
    }
    func refresh() { apply(rpc("State"), to: store) }
    refresh()
    let item = store.panes[pane]!.links[0]
    func chips(_ width: CGFloat) -> PaneLinkChips {
      PaneLinkChips(store: store, pane: store.panes[pane]!, width: width)
    }
    assert(chips(640).inlineCount == 2 && chips(180).inlineCount == 0)
    let menu = chips(640).menu(item)
    assert(menu.items.map(\.title) == ["Copy URL", "Rename…", "Remove Chip"])
    let closing = HostedLink([
      "id": item.id, "name": item.name, "url": url, "close": "agent", "closing": true,
    ])!
    assert(chips(640).menu(closing).item(withTitle: "Close Preview")?.isEnabled == true)
    let stoppingProcess = HostedLink([
      "id": "process", "name": "Process", "url": "http://localhost", "close": "process",
      "closing": true,
    ])!
    assert(chips(640).menu(stoppingProcess).item(withTitle: "Close Preview")?.isEnabled == false)
    let retry = HostedLink([
      "id": item.id, "name": item.name, "url": url, "close": "agent", "error": "Timed out",
    ])!
    assert(chips(640).menu(retry).item(withTitle: "Close Preview")?.isEnabled == true)
    try checkHostedLinkMotion()
    let board = NSPasteboard.withUniqueName()
    defer { board.releaseGlobally() }
    store.openPreviewLink(item, pane: pane, copy: true, pasteboard: board)
    try wait("copy resolves the preview URL") { board.string(forType: .string) == url }
    guard let first = store.quickToast else { throw PreviewFailure("Copy feedback missing") }
    board.clearContents()
    store.openPreviewLink(item, pane: pane, copy: true, pasteboard: board)
    try wait("repeated copy refreshes the same confirmation") {
      board.string(forType: .string) == url && store.quickToast?.text == first.text
        && store.quickToast?.id != first.id
    }
    var opened: URL?
    store.openPreviewLink(
      item, pane: pane, copy: false,
      open: {
        opened = $0
        return true
      })
    try wait("open resolves the preview URL") { opened?.absoluteString == url }
    menu.performActionForItem(at: menu.indexOfItem(withTitle: "Rename…"))
    assert(store.renamingPreviewLink?.id == item.id)
    store.changePreviewLink(item.id, pane: pane, op: "rename", name: "Dashboard")
    store.renamingPreviewLink = nil
    try wait("server preserves user chip name") {
      refresh()
      return store.panes[pane]?.links.first?.name == "Dashboard"
    }
    for width: CGFloat in [640, 218] {
      let window = NSWindow(
        contentRect: NSRect(x: -3000, y: -3000, width: width, height: 36), styleMask: [.borderless],
        backing: .buffered, defer: false)
      let view = PaneCard(id: pane).environmentObject(store).frame(width: width, height: 160)
        .frame(width: width, height: 36, alignment: .top).clipped()
        .background(Color(nsColor: JamTheme.midnight.background)).jamTheme(.midnight)
      window.contentView = NSHostingView(rootView: view)
      window.orderFront(nil)
      try captureDialog(window, name: width == 640 ? "hosted-links" : "hosted-links-compact")
      window.orderOut(nil)
    }
    menu.performActionForItem(at: menu.indexOfItem(withTitle: "Remove Chip"))
    try wait("remove affects only the selected chip") {
      refresh()
      return store.panes[pane]?.links.map(\.name) == ["API docs"]
    }
    print(
      "Hosted links passed: compact layout, open, copy, rename, remove and shutdown menu states.")
  }

  static func checkHostedLinkMotion() throws {
    let store = Store()
    let id = "preview-a"
    let links = ["first", "closing", "third", "fourth"].map {
      HostedLink(["id": $0, "name": $0, "url": "https://example.test/\($0)"])!
    }
    store.panes[id] = Pane(
      id: id, title: "Terminal", cwd: "/tmp", status: "idle", exited: false,
      links: links)
    let window = NSWindow(
      contentRect: NSRect(x: -3000, y: -3000, width: 650, height: 140),
      styleMask: [.borderless], backing: .buffered, defer: false)
    let host = NSHostingView(rootView: PaneCard(id: id).environmentObject(store))
    window.contentView = host
    window.orderFront(nil)
    defer { window.orderOut(nil) }
    func anchors(_ view: NSView) -> [ContextMenuAnchor.Anchor] {
      if let anchor = view as? ContextMenuAnchor.Anchor { return [anchor] }
      return view.subviews.flatMap(anchors)
    }
    try wait("four hosted-link chips in the pane header") {
      anchors(host).filter { $0.items?().item(withTitle: "Remove Chip") != nil }.count == 4
    }
    let ordered = anchors(host).filter { $0.items?().item(withTitle: "Remove Chip") != nil }
      .sorted { $0.convert($0.bounds, to: nil).minX < $1.convert($1.bounds, to: nil).minX }
    let chips = Dictionary(uniqueKeysWithValues: zip(links.map(\.id), ordered))
    try checkMiddleRemoval(
      views: { chips.filter { $0.value.isDescendant(of: host) }.mapValues { $0 as NSView } },
      remove: { store.panes[id]?.links.remove(at: 1) })
    func verifyRestoredChip() throws {
      try wait("restored chip is the only visible, actionable link") {
        let current = anchors(host)
        guard current.count == 1, let anchor = current.first, !anchor.visibleRect.isEmpty,
          let menu = anchor.items?(), menu.item(withTitle: "Remove Chip") != nil
        else { return false }
        let rename = menu.indexOfItem(withTitle: "Rename…")
        guard rename >= 0 else { return false }
        menu.performActionForItem(at: rename)
        return store.renamingPreviewLink?.pane == id && store.renamingPreviewLink?.link == links[0]
      }
      store.renamingPreviewLink = nil
    }

    // Restore the link while its previous removal is underway.
    store.panes[id]?.links.removeFirst()
    try wait("removing link stops accepting menu actions") {
      guard let first = chips["first"] else { return false }
      return !first.isDescendant(of: host) || first.items == nil
    }
    store.panes[id]?.links = [links[0]]
    try verifyRestoredChip()

    // A later restore can legitimately mount a new native menu anchor.
    store.panes[id]?.links = []
    try wait("last link releases the pane header") { anchors(host).isEmpty }
    store.panes[id]?.links = [links[0]]
    try verifyRestoredChip()
    print("Pane links fade, slide as a group and recover from overlapping removals.")
  }

  static func checkPaneProgress() throws {
    let store = Store()
    let id = "preview-progress"
    func report(_ steps: [[String: Any]]) {
      store.apply(
        [
          "workspaces": [],
          "panes": [["id": id, "agent_provider": "codex", "status": "working", "progress": steps]],
        ], endpoint: "")
    }
    let build: [String: Any] = ["label": "Build", "percent": 100]
    let verify: [String: Any] = ["label": "Verify", "percent": 20]
    report([build, verify])
    let host = NSHostingView(rootView: PaneCard(id: id).environmentObject(store))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 580, height: 220),
      styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    window.contentView = host
    window.makeKeyAndOrderFront(nil)
    defer { window.orderOut(nil) }
    // Progress is immediately after the pane name, with drag regions on both sides.
    func dragRects(_ view: NSView) -> [NSRect] {
      if let drag = view as? PaneHeaderDragView { return [drag.convert(drag.bounds, to: nil)] }
      return view.subviews.flatMap(dragRects).sorted { $0.minX < $1.minX }
    }
    // The 128-point track has 5 points of hit padding and 8 points of header spacing per side.
    let aggregateGap: CGFloat = 128 + 2 * (5 + 8)
    func gap() -> CGFloat? {
      let rects = dragRects(host)
      guard rects.count == 2 else { return nil }
      return rects[1].minX - rects[0].maxX
    }
    func clickBar() {
      // Single-step progress adds a label before the track. Anchor to its trailing edge.
      let drag = dragRects(host)[1]
      let point = NSPoint(x: drag.minX - aggregateGap / 2, y: drag.midY)
      for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
        window.sendEvent(
          NSEvent.mouseEvent(
            with: type, location: point, modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!)
      }
    }
    try wait("progress fits between the pane name and drag space") {
      guard let width = gap() else { return false }
      return abs(width - aggregateGap) <= 1 && dragRects(host)[0].maxX < host.bounds.width / 2
    }
    assert(PaneProgress(steps: store.panes[id]!.progress).average == 60)
    let existing = Set(NSApp.windows.filter(\.isVisible).map(ObjectIdentifier.init))
    func popoverOpen() -> Bool {
      NSApp.windows.contains { $0.isVisible && !existing.contains(ObjectIdentifier($0)) }
    }
    clickBar()
    try wait("clicking aggregate progress opens details") { popoverOpen() }
    report([verify])
    try wait("single progress step dismisses details") { !popoverOpen() }
    assert(PaneProgress(steps: store.panes[id]!.progress).average == 20)
    clickBar()
    try wait("clicking single progress opens details") { popoverOpen() }
    window.setContentSize(NSSize(width: PaneProgress.minimumPaneWidth - 1, height: 220))
    try wait("narrow pane reclaims progress space") {
      guard let width = gap(), host.bounds.width < PaneProgress.minimumPaneWidth else {
        return false
      }
      return width < 16
    }
    print("Pane progress passed: aggregate, clickable breakdown, single step and narrow pane.")
  }

  static func checkActivityIndicators() {
    let store = Store()
    store.apply(
      [
        "workspaces": [],
        "panes": [
          [
            "id": "manual-codex", "title": "Confirm yes | jam", "cwd": "/tmp",
            "status": "done", "exited": false, "agent_provider": "codex",
            "agent_source": "reported",
          ]
        ],
      ], endpoint: "")
    assert(store.panes["manual-codex"]?.isAIPane == true)
    assert(store.panes["manual-codex"]?.agentRole == nil)
    assert(store.panes["manual-codex"]?.activityStatus == .done)
    let indicator = ActivityDotView(frame: NSRect(x: 0, y: 0, width: 10, height: 10))
    let indicatorWindow = NSWindow(
      contentRect: indicator.bounds, styleMask: [.borderless], backing: .buffered, defer: false)
    indicatorWindow.contentView = indicator
    indicator.status = .working
    let glyph = indicator.layer!.sublayers!.compactMap { $0 as? CAShapeLayer }.first!
    assert(glyph.strokeEnd < 1 && glyph.fillColor == nil)
    if !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
      assert(indicator.isSpinning)
      let replacement = WorkspaceRow(frame: NSRect(x: 0, y: 0, width: 150, height: 36))
      replacement.status = "working"
      indicatorWindow.contentView = replacement
      let rowDot = replacement.subviews.compactMap { $0 as? ActivityDotView }.first!
      assert(rowDot.isSpinning && !indicator.isSpinning)
      indicatorWindow.contentView = indicator
    }
    indicator.status = .done
    assert(!indicator.isSpinning && glyph.strokeEnd == 1)
    indicator.status = .unknown
    assert(glyph.fillColor == nil && !indicator.isSpinning)
    if !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
      assert(indicator.layer?.animation(forKey: kCATransition)?.duration == 0.14)
    }
    let shell = Pane(id: "shell", title: "Shell", cwd: "/tmp", status: "error", exited: false)
    var panes = (0..<11).map {
      Pane(
        id: "ai-\($0)", title: "Agent", cwd: "/tmp", status: "done", exited: false,
        agentProvider: "codex")
    }
    var titledAgent = panes[0]
    titledAgent.title = "⠋ Review docs"
    assert(CommandPalette.paneTitle(titledAgent) == "Review docs")
    var titledShell = shell
    titledShell.title = titledAgent.title
    assert(CommandPalette.paneTitle(titledShell) == titledShell.title)
    panes[10].status = "error"
    store.panes = Dictionary(uniqueKeysWithValues: ([shell] + panes).map { ($0.id, $0) })
    let tabs = panes.map { Tab(id: "tab-" + $0.id, name: "Agent", root: .leaf($0.id)) }
    let workspace = Workspace(id: "activity", name: "Activity", path: "/tmp", tabs: tabs)
    assert(store.activityStatus(for: workspace) == .error)
    assert(store.activityStatus(for: tabs[0]) == .done)
    assert(store.activityStatus(for: tabs[10]) == .error)
    store.panes["ai-10"]?.status = "blocked"
    assert(store.activityStatus(for: workspace) == .blocked)
    store.panes["ai-10"]?.status = "working"
    assert(store.activityStatus(for: workspace) == .working)
    for pane in panes { store.panes[pane.id]?.status = "idle" }
    assert(store.activityStatus(for: workspace) == .idle)
    assert(!store.activityStatus(for: workspace).filled)
    let ordinary = Tab(id: "ordinary", name: "Shell", root: .leaf("shell"))
    assert(store.activityStatus(for: ordinary) == nil)
    let mixed = Tab(
      id: "mixed", name: "Mixed", root: .split(false, 0.5, .leaf("shell"), .leaf("ai-0")))
    assert(store.activityStatus(for: mixed) == .idle)
    assert(!ActivityStatus.unknown.filled && !ActivityStatus.stopped.filled)
    for status in [ActivityStatus.done, .blocked, .working, .error, .idle] {
      let tab = TabDragView(
        frame: NSRect(
          x: 0, y: 0, width: TabDragView.preferredWidth(for: "Tab 1", showsStatus: true), height: 28
        ))
      tab.label.stringValue = "Tab 1"
      tab.activityStatus = status
      tab.layout()
      assert(!tab.statusIndicator.isHidden)
      assert(tab.statusIndicator.frame.maxX < tab.icon.frame.minX)
      assert(tab.label.bounds.width >= ceil(tab.label.intrinsicContentSize.width))
      tab.activityStatus = nil
      tab.layout()
      assert(tab.statusIndicator.isHidden)
    }
    print(
      "Activity indicators passed: pane-to-tab-to-workspace priority, hollow cleared status, mixed tabs, and label geometry."
    )
  }

  static func checkUpgradeConsent() throws {
    precondition(ProcessInfo.processInfo.environment["JAM_DEFAULTS_SUITE"] != nil)
    JamDefaults.shared.removeObject(forKey: "appUpgradeState")
    defer { JamDefaults.shared.removeObject(forKey: "appUpgradeState") }
    let lock = NSLock()
    var actions: [(String, Bool)] = []
    var interrupted = true
    let expectedSessions = ["live-pane": "generation-before-confirmation"]
    let refreshedSessions = ["live-pane": "generation-after-reopening"]
    var launchedSessions: [String: String]?
    let release = AppRelease(
      schema: 1, version: "0.0.3", protocol: "jam/test", minMacOS: "14.0", assets: [])
    func recorded(_ name: String) -> [(String, Bool)] {
      lock.lock()
      defer { lock.unlock() }
      return actions.filter { $0.0 == name }
    }
    let controller = AppUpgradeController { request in
      let action = request["action"] as? String ?? ""
      lock.lock()
      actions.append((action, request["confirmed"] as? Bool == true))
      let reopening = actions.filter { $0.0 == "stage" }.count > 1
      let pending = interrupted
      if action == "recover" { interrupted = false }
      if action == "launch" {
        let plan = request["plan"] as? [String: Any]
        let targets = plan?["targets"] as? [[String: Any]]
        launchedSessions = targets?.first?["sessions"] as? [String: String]
        assert(targets?.first?["panes"] as? [String] == ["live-pane"])
      }
      lock.unlock()
      let reply: Any
      switch action {
      case "eligibility": reply = ["installation": "/tmp/Jam.app"]
      case "check":
        reply = [
          "current": "0.0.2", "available": true,
          "release": try JSONSerialization.jsonObject(with: JSONEncoder().encode(release)),
        ]
      case "pending":
        reply =
          pending
          ? [
            ["journal": "/tmp/journal", "version": "0.0.3", "phase": "prepared", "error": NSNull()]
          ] : []
      case "recover", "launch": reply = ["journal": "/tmp/journal"]
      case "status":
        reply = [
          "version": "0.0.3", "phase": recorded("launch").isEmpty ? "recovered" : "complete",
          "error": "Local installation recovered. Remote updates require fresh confirmation.",
        ]
      case "stage":
        reply = [
          "staged": [
            "directory": "/tmp/stage", "archive": "/tmp/stage/Jam.zip",
            "release": try JSONSerialization.jsonObject(with: JSONEncoder().encode(release)),
          ],
          "plan": [
            "installation": "/tmp/Jam.app", "local_running": true,
            "targets": [
              [
                "endpoint": "", "name": "Local", "panes": ["live-pane"],
                "sessions": reopening ? refreshedSessions : expectedSessions,
                "incarnation": "fixture-incarnation",
                "build": "fixture-build", "version": "0.0.1",
              ]
            ],
            "offline": ["Build server"], "app_pids": [],
          ],
        ]
      default: throw NSError(domain: "Unexpected updater action: " + action, code: 1)
      }
      return try AppUpgradeResponse.validate(
        JSONSerialization.data(withJSONObject: reply), action: action)
    }
    controller.configure(automatic: false)
    try wait("interrupted upgrade discovery") { controller.pendingRecoveries.count == 1 }
    assert(
      recorded("recover").isEmpty && recorded("launch").isEmpty,
      "Startup discovery must never repair or interrupt")
    controller.recovery = controller.pendingRecoveries.first
    assert(recorded("recover").isEmpty, "Opening recovery details is not interruption approval")
    controller.recovery = nil
    assert(recorded("recover").isEmpty, "Cancelling recovery must leave its transaction untouched")
    controller.recovery = controller.pendingRecoveries.first
    controller.recover()
    try wait("confirmed recovery") {
      controller.phase == .idle && controller.pendingRecoveries.isEmpty
    }
    assert(
      recorded("recover").count == 1 && recorded("recover")[0].1,
      "Only the explicit recovery action sends confirmed=true")
    controller.available = release
    controller.prepare()
    try wait("verified upgrade staging") { controller.phase == .ready }
    assert(
      recorded("launch").isEmpty,
      "Downloading and displaying affected machines must not start installation")
    assert(controller.staged?.plan.offline == ["Build server"])
    assert(controller.staged?.plan.targets.first?.sessions == expectedSessions)
    controller.cancel()
    assert(recorded("launch").isEmpty, "Cancelling the staged upgrade must not launch the helper")
    controller.prepare()
    assert(
      controller.showSheet && controller.staged?.plan.targets.first?.sessions == expectedSessions)
    assert(!controller.canLaunch, "Wait for fresh terminal counts before accepting consent")
    try wait("refreshed interruption plan") { controller.phase == .ready }
    assert(controller.staged?.plan.targets.first?.sessions == refreshedSessions)
    controller.launch()
    try wait("confirmed upgrade") {
      controller.phase == .idle && !controller.notice.isEmpty && recorded("launch").count == 1
    }
    assert(recorded("launch")[0].1)
    assert(
      controller.releaseNotesURL?.absoluteString
        == "https://github.com/saffronjam/jam/releases/tag/v0.0.3")
    controller.dismissNotice()
    assert(controller.notice.isEmpty && controller.releaseNotesURL == nil)
    lock.lock()
    let preservedSessions = launchedSessions
    lock.unlock()
    assert(
      preservedSessions == refreshedSessions,
      "Confirmed launch must preserve the staged live-session identities")
    controller.requireClientUpgrade(endpoint: "newer", minimum: "0.0.10", manual: true)
    try wait("unsatisfied newer remote") { controller.phase == .idle && !controller.error.isEmpty }
    assert(controller.available == nil)
    controller.forgetRequirement(endpoint: "newer")
    assert(controller.requiredMinimum == nil && controller.error.isEmpty)
    assert(
      controller.available == release, "Removed remote must not hide an eligible cached update")

    let heldScan = DispatchSemaphore(value: 0)
    let raceStage = controller.staged!
    var raceLaunches = 0
    let racing = AppUpgradeController { request in
      switch request["action"] as? String {
      case "eligibility": return Data("{}".utf8)
      case "pending":
        guard heldScan.wait(timeout: .now() + 5) == .success else {
          throw NSError(domain: "Timed out waiting for recovery race", code: 1)
        }
        return try JSONSerialization.data(withJSONObject: [
          [
            "journal": "/tmp/earlier-cli-journal", "version": "0.0.3",
            "phase": "recovering_previous", "error": NSNull(),
          ]
        ])
      case "stage": return try JSONEncoder().encode(raceStage)
      case "launch":
        lock.lock()
        raceLaunches += 1
        lock.unlock()
        return Data("{\"journal\":\"/tmp/unexpected\"}".utf8)
      default: throw NSError(domain: "Unexpected recovery race action", code: 1)
      }
    }
    racing.configure(automatic: false)
    try wait("recovery race eligibility") { racing.managed }
    racing.available = release
    racing.prepare()
    try wait("recovery race staging") { racing.phase == .ready }
    assert(!racing.canLaunch, "Unfinished discovery must block final launch")
    heldScan.signal()
    try wait("late interrupted transaction") { racing.pendingRecoveries.count == 1 }
    assert(racing.phase == .idle && racing.staged == nil && !racing.showSheet)
    racing.launch()
    lock.lock()
    let unexpectedLaunches = raceLaunches
    lock.unlock()
    assert(
      unexpectedLaunches == 0, "Late discovery must revoke readiness and reject launch in code")
    print(
      "Upgrade consent passed: read-only crash discovery, cancel without actions, explicit recovery approval, staged-before-consent, and lossless confirmed launch with a live session."
    )
  }

  static func checkContextRequestRouting() {
    func snapshot(endpoint: String, ids: [String], coordinator: Bool, revision: Int) -> [String:
      Any]
    {
      let prefix = endpoint.isEmpty ? "" : endpoint + "|"
      var entries: [[String: Any]] = ids.map {
        ["id": prefix + $0, "name": $0, "path": "/tmp/" + $0, "tabs": [] as [Any]]
      }
      var panes: [[String: Any]] = []
      if coordinator, let first = entries.indices.first {
        entries[first]["coordinator"] = [
          "id": prefix + "agent", "pane": prefix + "coordinator-pane", "provider": "codex",
        ]
        panes = [
          [
            "id": prefix + "coordinator-pane", "workspace": prefix + ids[first],
            "agent_role": "coordinator", "agent_provider": "codex", "exited": true,
          ]
        ]
      }
      return ["workspace_model": 1, "revision": revision, "workspaces": entries, "panes": panes]
    }
    for targetEndpoint in ["remote-context", ""] {
      for closeCoordinator in [false, true] {
        let store = Store()
        store.remotes = [RemoteMachine(id: "remote-context", name: "Remote", destination: "unused")]
        store.remoteMessages["remote-context"] = "Connected"
        store.loadedRemotes.insert("remote-context")
        store.apply(
          snapshot(endpoint: "", ids: ["a", "b"], coordinator: true, revision: 10), endpoint: "")
        store.apply(
          snapshot(endpoint: "remote-context", ids: ["a", "b"], coordinator: true, revision: 10),
          endpoint: "remote-context")
        let selected = targetEndpoint.isEmpty ? "remote-context|b" : "b"
        store.select(selected)
        let prefix = targetEndpoint.isEmpty ? "" : targetEndpoint + "|"
        let request: [String: Any] =
          closeCoordinator
          ? ["Close": ["pane": prefix + "coordinator-pane"]]
          : ["WorkspaceClose": ["workspace": prefix + "a", "group": true]]
        let endpoint = store.requestEndpoint(request)
        assert(
          endpoint == targetEndpoint, "Context action must use its target, not the selected machine"
        )
        assert(
          store.requestEndpoint(["WorktreeRemove": ["workspace": prefix + "a", "force": false]])
            == targetEndpoint, "Context operation must resolve the same target endpoint")
        store.apply(
          snapshot(
            endpoint: targetEndpoint, ids: closeCoordinator ? ["a", "b"] : ["b"],
            coordinator: false, revision: 11), endpoint: endpoint)
        let ids = store.workspaces.map(\.id)
        let expected = Set(
          closeCoordinator
            ? ["a", "b", "remote-context|a", "remote-context|b"]
            : targetEndpoint.isEmpty
              ? ["b", "remote-context|a", "remote-context|b"]
              : ["a", "b", "remote-context|b"])
        assert(
          Set(ids) == expected && ids.count == expected.count,
          "Wrong machine rows changed or duplicated")
        assert(
          store.selected == selected, "A context close must preserve selection on the other machine"
        )
        if closeCoordinator {
          assert(store.workspaces.first { $0.id == prefix + "a" }?.coordinator == nil)
          assert(store.panes[prefix + "coordinator-pane"] == nil)
          let otherPrefix = targetEndpoint.isEmpty ? "remote-context|" : ""
          assert(store.workspaces.first { $0.id == otherPrefix + "a" }?.coordinator != nil)
          assert(store.panes[otherPrefix + "coordinator-pane"] != nil)
        }
        // The original regression trapped here on duplicate native sidebar keys.
        WorkspaceSidebar.Coordinator(store).update(NSOutlineView())
      }
    }
    let restored = Store()
    restored.apply(
      snapshot(endpoint: "remote-context", ids: ["a"], coordinator: false, revision: 1),
      endpoint: "remote-context")
    restored.select("remote-context|a")
    assert(restored.current != nil, "Fixture must restore the cached remote workspace")
    var unavailable = ServerStatus(
      running: true, compatible: false, build: nil, availableBuild: nil,
      updateAvailable: false, terminals: nil, error: nil)
    unavailable.state = "takeover_required"
    restored.serverStatuses["remote-context"] = unavailable
    assert(restored.selected.isEmpty && restored.current == nil && restored.visiblePaneIDs.isEmpty)
    assert(!restored.isLoadingSelectedRemote)

    let closing = Store()
    let empty = Workspace(id: "empty", name: "Empty", path: "/tmp", tabs: [])
    closing.workspaces = [empty]
    assert(!closing.workspaceCloseNeedsConfirmation(empty, group: true))
    let child = Workspace(
      id: "child", name: "Child", path: "/tmp/child",
      tabs: [Tab(id: "child-tab", name: "Terminal", root: .leaf("child-pane"))], parent: empty.id)
    closing.workspaces.append(child)
    assert(
      closing.workspaceCloseNeedsConfirmation(empty, group: true),
      "Unknown pane metadata must remain conservative")
    assert(!closing.workspaceCloseNeedsConfirmation(empty, group: false))
    closing.panes["child-pane"] = Pane(
      id: "child-pane", title: "Shell", cwd: "/tmp", status: "idle", exited: false)
    assert(
      closing.workspaceCloseNeedsConfirmation(empty, group: true),
      "Running child terminals will also close")
    closing.panes["child-pane"]?.exited = true
    assert(
      !closing.workspaceCloseNeedsConfirmation(empty, group: true),
      "Stopped panes need no confirmation")
    closing.workspaces[0].coordinator = WorkspaceCoordinator(
      id: "agent", pane: "coordinator-pane", provider: "codex")
    closing.panes["coordinator-pane"] = Pane(
      id: "coordinator-pane", title: "Codex", cwd: "/tmp", status: "idle", exited: false)
    assert(
      closing.workspaceCloseNeedsConfirmation(empty, group: true),
      "A running coordinator counts even without tabs")
    print(
      "Context routing passed: remote/local workspace and coordinator closes preserve other machine state and unique sidebar rows."
    )
  }

  static func checkEmptyWorkspaceNames() {
    let store = Store()
    func check(endpoint: String, home: String) {
      let prefix = endpoint.isEmpty ? "" : endpoint + "|"
      let workspace = prefix + "remembered-workspace"
      let pane = prefix + "remembered-pane"
      let directory = home + "/repos/demo-repo"
      var entry: [String: Any] = [
        "id": workspace, "name": "demo-repo", "auto_name": true,
        "path": home, "last_cwd": directory, "active_pane": pane,
        "tabs": [["id": prefix + "tab", "name": "Tab 1", "root": ["Leaf": pane]]],
      ]
      store.apply(
        [
          "workspace_model": 1, "workspaces": [entry],
          "panes": [["id": pane, "workspace": workspace, "cwd": directory]],
        ], endpoint: endpoint)
      assert(store.workspaces.first { $0.id == workspace }?.name == "demo-repo")
      entry["tabs"] = [] as [Any]
      entry.removeValue(forKey: "active_pane")
      for _ in 0..<2 {
        store.apply(["workspace_model": 1, "workspaces": [entry], "panes": []], endpoint: endpoint)
        assert(
          store.workspaces.first { $0.id == workspace }?.name == "demo-repo",
          "Closing the last tab must not alias the original home directory")
      }
      entry["name"] = "home"
      entry["last_cwd"] = home
      store.apply(["workspace_model": 1, "workspaces": [entry], "panes": []], endpoint: endpoint)
      assert(store.workspaces.first { $0.id == workspace }?.name == "~")
      entry["auto_name"] = false
      entry["name"] = "Custom name"
      store.apply(["workspace_model": 1, "workspaces": [entry], "panes": []], endpoint: endpoint)
      assert(store.workspaces.first { $0.id == workspace }?.name == "Custom name")
    }
    check(endpoint: "", home: FileManager.default.homeDirectoryForCurrentUser.path)
    store.remoteHomes["name-regression"] = "/home/test"
    check(endpoint: "name-regression", home: "/home/test")
    print(
      "Empty workspace names passed: remembered local/remote paths, repeated refresh, home aliases, and custom names."
    )
  }

  static func apply(_ reply: [String: Any], to store: Store) {
    guard let state = reply["State"] as? [String: Any] else {
      fatalError("Test daemon request failed: \(reply)")
    }
    store.apply(state, endpoint: "")
  }

  static func matchesGeometry(_ view: TerminalNSView) -> Bool {
    let size = view.cellSize
    return view.meta["cols"] as? Int == min(1000, max(1, Int(view.bounds.width / size.width)))
      && view.meta["rows"] as? Int == min(1000, max(1, Int(view.bounds.height / size.height)))
  }

  static func wait(
    _ stage: String = "terminal presentation", timeout: TimeInterval = 5,
    details: @autoclosure () -> String = "",
    _ condition: () -> Bool
  ) throws {
    let deadline = Date().addingTimeInterval(timeout)
    while !condition() {
      guard Date() < deadline else {
        let detail = details()
        throw NSError(
          domain: "Timed out: " + stage + (detail.isEmpty ? "" : ". " + detail), code: 1)
      }
      let application = NSApplication.shared
      if let event = application.nextEvent(
        matching: .any, until: Date().addingTimeInterval(0.002), inMode: .default, dequeue: true)
      {
        application.sendEvent(event)
      }
      application.updateWindows()
    }
  }
}

extension TerminalSwitchTests {
  static func checkFilePreviews() throws {
    assert(WebMRange.parse(nil, size: 15) == 0..<15)
    assert(WebMRange.parse("bytes=7-", size: 15) == 7..<15)
    assert(WebMRange.parse("bytes=-5", size: 15) == 10..<15)
    assert(WebMRange.parse("bytes=0-1", size: 15) == 0..<2)
    assert(WebMRange.parse("bytes=1-25", size: 15) == 1..<15)
    assert(WebMRange.parse("bytes=9-2", size: 15) == nil)
    assert(WebMRange.parse("bytes=15-", size: 15) == nil)
    assert(WebMRange.parse("bytes=0-1,4-5", size: 15) == nil)
    func hit(_ line: String, at offset: Int) -> TerminalTarget? {
      TerminalTarget.hit([
        "line": line, "offset": offset, "offsets": Array(0..<line.utf16.count), "start": 3,
        "cols": 12,
      ])
    }
    for (label, path) in [
      (#""two words.json":12:7"#, "two words.json"), (#"two\ words.json:12:7"#, "two words.json"),
      ("(./file:12:7)", "./file"),
    ] {
      let target = hit(label, at: 3)
      assert(target?.destination == .file(PreviewLocation(path: path, line: 12, column: 7)))
    }
    let full = "one🌳\ntwo\n" + String(repeating: "abcd🌳\n", count: 16000)
    let data = Data(full.utf8)
    let file = PreviewInfo(path: "/remote/notes.log", size: data.count, version: "v")
    let reader = PreviewReader(pane: "proxy|p") { req in
      let body = req["FilePreview"] as! [String: Any]
      assert(body["pane"] as? String == "proxy|p")
      if body["read"] is String {
        return ["path": file.path, "size": file.size, "version": file.version]
      }
      let operation = body["read"] as! [String: [String: Any]]
      if let chunk = operation["Chunk"] {
        let start = chunk["offset"] as! Int
        let length = chunk["length"] as! Int
        return ["data": data[start..<min(data.count, start + length)].base64EncodedString()]
      }
      assert(operation["Line"]?["number"] as? Int == 2)
      return ["offset": "one🌳\n".utf8.count]
    }
    guard
      case .text(let tail) = try reader.load(
        PreviewLocation(path: "notes.log"), file: file),
      case .text(let line) = try reader.load(
        PreviewLocation(path: "notes.log", line: 2, column: 2), file: file)
    else { fatalError("Expected text") }
    assert(
      tail.bytes.upperBound == data.count && tail.bytes.lowerBound > 0
        && tail.anchor == tail.text.utf16.count)
    assert(line.anchor == "one🌳\nt".utf16.count)
    var pos = 0
    var joined = ""
    while pos < file.size {
      let page = try reader.textPage(
        file, range: pos..<min(file.size, pos + PreviewReader.pageSize))
      assert(page.bytes.lowerBound == pos && page.bytes.upperBound > pos)
      joined += page.text
      pos = page.bytes.upperBound
    }
    assert(joined == full)
    // A slow daemon read must yield immediately. Closing it must discard its eventual reply.
    let slow = PreviewReader(pane: "proxy|p") { req in
      if (req["FilePreview"] as? [String: Any])?["read"] is String {
        Thread.sleep(forTimeInterval: 1)
      }
      return try reader.call(req)
    }
    let model = FilePreview(reader: slow, location: PreviewLocation(path: "notes.log"))
    let start = Date()
    model.load()
    assert(model.busy && Date().timeIntervalSince(start) < 0.10)
    model.cancel()
    let live = FilePreview(reader: slow, location: PreviewLocation(path: "notes.log"))
    live.load()
    try wait("file preview completes asynchronously") { live.content != nil }
    assert(model.content == nil)
    print(
      "File target detection, UTF-8 paging, line and log anchors, and delayed preview cancellation passed"
    )
  }
}

extension TerminalSwitchTests {
  static func checkPreviewImages() throws {
    let context = CGContext(
      data: nil, width: 32, height: 24, bitsPerComponent: 8,
      bytesPerRow: 128, space: CGColorSpaceCreateDeviceRGB(),
      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    context.setFillColor(NSColor.red.cgColor)
    context.fill(CGRect(x: 0, y: 0, width: 32, height: 24))
    let pixel = context.makeImage()!
    let encoders = CGImageDestinationCopyTypeIdentifiers() as! [String]
    var fixtures: [(String, Data)] = [
      (
        "webp",
        Data(
          base64Encoded:
            "UklGRjwAAABXRUJQVlA4IDAAAADQAQCdASoQABAAAgA0JaACdLoB+AADsAD+8Oj3/yC5YXXI1/8gP+MqfGVP+PIAAAA="
        )!
      ),
      (
        "gif",
        Data(
          base64Encoded:
            "R0lGODlhAQABAIABAP8AAAAAACH5BAAKAAAAIf8LTkVUU0NBUEUyLjADAQAAACwAAAAAAQABAAACAkQBACH5BAAKAAAALAAAAAABAAEAgAAAAP///wICRAEAOw=="
        )!
      ),
    ]
    for (ext, uti) in [
      ("png", "public.png"), ("jpg", "public.jpeg"), ("tiff", "public.tiff"),
      ("bmp", "com.microsoft.bmp"), ("heic", "public.heic"), ("avif", "public.avif"),
    ] where encoders.contains(uti) {
      let data = NSMutableData()
      let encoder = CGImageDestinationCreateWithData(data, uti as CFString, 1, nil)!
      CGImageDestinationAddImage(encoder, pixel, nil)
      assert(CGImageDestinationFinalize(encoder), "Encoder failed for \(ext)")
      fixtures.append((ext, data as Data))
      if ext == "heic" { fixtures.append(("heif", data as Data)) }
    }
    for (ext, data) in fixtures {
      let reader = PreviewReader(pane: "fixture") { _ in ["data": data.base64EncodedString()] }
      let file = PreviewInfo(path: "/image." + ext, size: data.count, version: "v")
      guard
        case .image(let image) = try reader.load(
          PreviewLocation(path: file.path), file: file)
      else { fatalError("Missing image for \(ext)") }
      if ext == "gif" { assert(image.frames == 2) }
      var rendered = false
      Task { @MainActor in
        let frame = await image.frame(image.frames - 1, size: 64)
        assert(frame != nil, "Cannot draw \(ext)")
        rendered = true
      }
      try wait("render \(ext)") { rendered }
    }
    print("Image previews decoded and drew " + fixtures.map(\.0).joined(separator: ", "))
  }
}

extension TerminalSwitchTests {
  static func checkPreviewDrawer(
    store: Store, window: NSWindow, from: (String, String, [String]),
    other: (String, String, [String])
  ) throws {
    let pane = from.2[0]
    store.select(from.0, tab: from.1, pane: pane)
    let file = URL(fileURLWithPath: ProcessInfo.processInfo.environment["JAM_STATE_DIR"]!)
      .appendingPathComponent("drawer fixture.txt")
    try "drawer body".write(to: file, atomically: true, encoding: .utf8)
    defer { try? FileManager.default.removeItem(at: file) }
    let cap = store.capabilitiesByEndpoint[""]
    store.capabilitiesByEndpoint[""] = []
    store.preview(PreviewLocation(path: file.path), from: pane)
    assert(store.filePreviews[from.1]?.error?.contains("Update") == true)
    store.closePreview()
    store.capabilitiesByEndpoint[""] = cap
    let normal = PreviewReader(pane: pane)
    let lock = NSLock()
    let resumeRead = DispatchSemaphore(value: 0)
    var count = 0
    let reader = PreviewReader(pane: pane) { req in
      let first = lock.withLock {
        count += 1
        return count == 1
      }
      if first { resumeRead.wait() }
      return try normal.call(req)
    }
    let model = FilePreview(reader: reader, location: PreviewLocation(path: file.path))
    store.filePreviews[from.1] = model
    model.load()
    do {
      defer { resumeRead.signal() }
      try wait("preview read started") { lock.withLock { count > 0 } }
      // Earlier keyboard checks share this shell. Discard any partial input line.
      let input = Array("\u{15}printf 'preview_%s\\n' typing\r".utf8)
      let sent = rpc(["Send": ["pane": pane, "data": input]])
      try wait(
        "input reaches the terminal during preview read",
        details: "send=\(sent), capture=\(rpc(["Capture": ["pane": pane]]))"
      ) {
        (rpc(["Capture": ["pane": pane]])["Capture"] as? String)?.contains("preview_typing") == true
      }
      assert(model.busy)
    }
    store.select(other.0, tab: other.1)
    assert(store.previewSurface == other.1 && store.filePreviews[other.1] == nil)
    store.select(from.0, tab: from.1)
    func visibleText(_ view: NSView?, _ text: String) -> Bool {
      guard let view, !view.isHidden else { return false }
      if let t = view as? NSTextView, t.string == text { return true }
      return view.subviews.contains { visibleText($0, text) }
    }
    try wait("drawer displays selectable preview") {
      visibleText(window.contentView, "drawer body")
    }
    let initialReads = lock.withLock { count }
    func dropTarget(_ view: NSView, id: String) -> PaneDropView? {
      if let target = view as? PaneDropView, target.pane == id { return target }
      return view.subviews.lazy.compactMap { dropTarget($0, id: id) }.first
    }
    guard let root = window.contentView, let target = dropTarget(root, id: pane) else {
      throw PreviewFailure("Missing preview drop target")
    }
    func event(_ type: NSEvent.EventType, _ at: CGPoint) -> NSEvent {
      NSEvent.mouseEvent(
        with: type, location: at, modifierFlags: [],
        timestamp: ProcessInfo.processInfo.systemUptime,
        windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1,
        pressure: 1)!
    }
    guard let preview = dropTarget(root, id: PreviewDock.pane) else {
      throw PreviewFailure("Missing preview divider")
    }
    try wait("preview reaches its initial width") { preview.visibleRect.width > 180 }
    // Let the tab restoration finish moving the divider before hit testing it.
    RunLoop.current.run(until: Date().addingTimeInterval(0.3))
    let frame = preview.convert(preview.bounds, to: nil)
    let handle = CGPoint(x: frame.minX - SplitLayout.divider / 2, y: frame.midY)
    let dragged = CGPoint(x: handle.x - 72, y: handle.y)
    window.sendEvent(event(.leftMouseDown, handle))
    window.sendEvent(event(.leftMouseDragged, CGPoint(x: handle.x - 16, y: handle.y)))
    window.sendEvent(event(.leftMouseDragged, dragged))
    do {
      defer { window.sendEvent(event(.leftMouseUp, dragged)) }
      try wait(
        "divider resizes the file before mouse-up", timeout: 2,
        details: "frame \(frame), current width \(preview.bounds.width)"
      ) {
        preview.bounds.width > frame.width + 30
      }
    }
    try wait("preview keeps its width after mouse-up") {
      store.previewDocks[from.1]?.fraction != nil && preview.bounds.width > frame.width + 30
    }
    let drag = store.paneDragController
    let before = store.currentTab?.root.ids
    drag.begin(pane: PreviewDock.pane, event: event(.leftMouseDown, .zero), window: window)
    let point = target.convert(CGPoint(x: 12, y: target.bounds.midY), to: nil)
    _ = drag.handle(event(.leftMouseDragged, point))
    try wait("preview drop area appears") { drag.overlay?.isHidden == false }
    _ = drag.handle(event(.leftMouseUp, point))
    try wait("file is docked to the left without moving terminals") {
      store.previewDocks[from.1]?.target == pane && store.previewDocks[from.1]?.before == true
        && store.currentTab?.root.ids == before && !TerminalInputGate.blocked
        && visibleText(window.contentView, "drawer body")
    }
    let savedDock = store.previewDocks[from.1]
    drag.begin(pane: PreviewDock.pane, event: event(.leftMouseDown, .zero), window: window)
    _ = drag.handle(event(.leftMouseDragged, point))
    drag.cleanup(restore: true)
    assert(store.previewDocks[from.1] == savedDock && !TerminalInputGate.blocked)
    // A terminal can target its own preview without passing the client-only ID to MovePane.
    guard let fileView = dropTarget(root, id: PreviewDock.pane) else {
      throw PreviewFailure("File cannot receive drops")
    }
    try wait("preview drop view is laid out") { fileView.visibleRect.width > 40 }
    let filePoint = fileView.convert(CGPoint(x: 12, y: fileView.bounds.midY), to: nil)
    drag.begin(pane: pane, event: event(.leftMouseDown, .zero), window: window)
    _ = drag.handle(event(.leftMouseDragged, filePoint))
    _ = drag.handle(event(.leftMouseUp, filePoint))
    try wait("terminal docks to the left of its preview") {
      store.previewDocks[from.1]?.before == false && store.currentTab?.root.ids == before
        && !TerminalInputGate.blocked && visibleText(window.contentView, "drawer body")
    }
    store.expandedPreview = model
    try wait("expanded sheet displays the same preview") {
      visibleText(window.attachedSheet?.contentView, "drawer body")
    }
    assert(TerminalInputGate.blocked && lock.withLock { count } == initialReads)
    store.expandedPreview = nil
    try wait("expanded preview closes") { window.attachedSheet == nil }
    assert(store.filePreviews[from.1] === model && lock.withLock { count } == initialReads)
    model.needsRefresh = true
    store.select(other.0, tab: other.1)
    try wait("drawer left") { !visibleText(window.contentView, "drawer body") }
    try "edited body".write(to: file, atomically: true, encoding: .utf8)
    store.select(from.0, tab: from.1)
    try wait("returning from an editor shows the saved file") {
      visibleText(window.contentView, "edited body")
    }
    store.closePreview()
    try wait("closing the drawer restores the terminal") {
      store.previewDocks[from.1] == nil && store.filePreviews[from.1] == nil
        && !visibleText(window.contentView, "edited body")
        && !TerminalInputGate.blocked
    }
    print(
      "Real drawer and sheet passed: concurrent input, tab restoration, zero reads on expansion, edited file refresh, old-server hint."
    )
  }
}

extension TerminalSwitchTests {
  static func checkStreamingSource(store: Store, window: NSWindow, pane: String, directory: URL)
    throws
  {
    let sourceFile = directory.appendingPathComponent("stream.rs")
    let source = (0..<11000).map { "fn line_\($0)() { let tree = \"🌳\"; }\n" }.joined()
    let bytes = Data(source.utf8)
    try bytes.write(to: sourceFile)
    store.preview(PreviewLocation(path: sourceFile.path), from: pane)
    let stream = store.filePreviews[store.previewSurface!]!
    func sourceView(_ view: NSView) -> NSTextView? {
      if let text = view as? NSTextView, text.string.contains("fn line_") { return text }
      return view.subviews.lazy.compactMap { sourceView($0) }.first
    }
    try wait("Rust keyword gets Jam’s accent in the native file view") {
      guard let text = sourceView(window.contentView!) else { return false }
      return text.layoutManager?.temporaryAttribute(
        .foregroundColor, atCharacterIndex: 0,
        effectiveRange: nil) as? NSColor == store.theme.accent
    }
    let text = sourceView(window.contentView!)!
    assert((text as? SourceTextView)?.firstLine == 1 && text.font?.pointSize == 15)
    let clip = text.enclosingScrollView!.contentView
    func displayedBytes() -> Range<Int> {
      if let first = stream.drawerPages.first, let last = stream.drawerPages.last {
        return first.bytes.lowerBound..<last.bytes.upperBound
      }
      guard case .text(let first) = stream.content else { fatalError("Missing source preview") }
      return first.bytes
    }
    func topLine() -> String {
      let layout = text.layoutManager!
      let point = CGPoint(x: 0, y: clip.bounds.minY - text.textContainerOrigin.y + 1)
      let glyph = layout.glyphIndex(for: point, in: text.textContainer!)
      let index = layout.characterIndexForGlyph(at: glyph)
      let string = text.string as NSString
      return string.substring(with: string.lineRange(for: NSRange(location: index, length: 0)))
    }
    func scrollAndRead(_ forward: Bool) throws {
      let previous = displayedBytes()
      let layout = text.layoutManager!
      layout.ensureLayout(for: text.textContainer!)
      let destination = CGPoint(x: 0, y: forward ? text.bounds.height : 0)
      clip.scroll(
        to: clip.constrainBoundsRect(CGRect(origin: destination, size: clip.bounds.size)).origin)
      text.enclosingScrollView!.reflectScrolledClipView(clip)
      // Select a whole line near the fetching edge and ensure it survives the splice.
      let value = text.string as NSString
      let line = value.lineRange(
        for: NSRange(location: forward ? value.length - 100 : 100, length: 0))
      let selection = value.substring(with: line)
      text.setSelectedRange(line)
      let visible = topLine()
      try wait("scroll fetches an adjacent source chunk") { displayedBytes() != previous }
      let loaded = displayedBytes()
      let firstLine = bytes.prefix(loaded.lowerBound).filter { $0 == 10 }.count + 1
      assert((text as? SourceTextView)?.firstLine == firstLine)
      assert(
        stream.drawerPages.count <= 4
          && text.string == String(decoding: bytes[loaded], as: UTF8.self))
      assert((text.string as NSString).substring(with: text.selectedRange()) == selection)
      // The first line of the old chunk can gain its missing prefix on prepend.
      let current = topLine().trimmingCharacters(in: .newlines)
      let old = visible.trimmingCharacters(in: .newlines)
      assert(current == old || current.hasSuffix(old), "Viewport moved from \(old) to \(current)")
    }
    while displayedBytes().upperBound < bytes.count { try scrollAndRead(true) }
    assert(displayedBytes().lowerBound > 0)
    while displayedBytes().lowerBound > 0 { try scrollAndRead(false) }
    store.closePreview()
    print(
      "Source preview passed: themed Rust tokens, continuous bidirectional reads, bounded memory, Unicode, viewport and selection."
    )
  }

  static func checkWorktreeBranchForm(repo: URL) throws {
    let store = Store()
    let reply = rpc(["NewWorkspace": ["path": repo.path]])
    guard let state = reply["State"] as? [String: Any],
      let rows = state["workspaces"] as? [[String: Any]],
      let id = rows.last?["id"] as? String
    else { throw PreviewFailure("Could not open branch fixture") }
    defer { _ = rpc(["WorkspaceClose": ["workspace": id, "group": true]]) }
    store.apply(state, endpoint: "")
    store.select(id)
    store.capabilitiesByEndpoint[""] = ["workspace_containers", "worktree_branch_modes"]
    try wait("worktree source repository ready") {
      guard let fresh = rpc("State")["State"] as? [String: Any] else { return false }
      store.apply(fresh, endpoint: "")
      return store.current?.id == id && store.enabled("new_worktree")
    }
    let owner = NSWindow(
      contentRect: NSRect(x: -3000, y: -3000, width: 480, height: 240),
      styleMask: [.titled], backing: .buffered, defer: false)
    owner.contentView = NSHostingView(
      rootView: WorktreeForm().environmentObject(store)
        .modifier(JamSheetSurface()).jamTheme(store.theme).background(
          Color(nsColor: store.theme.background)))
    owner.orderFront(nil)
    defer { owner.orderOut(nil) }
    func segmented(_ view: NSView) -> NSSegmentedControl? {
      if let control = view as? NSSegmentedControl { return control }
      return view.subviews.lazy.compactMap { segmented($0) }.first
    }
    try wait("new branch field opens") {
      textField(in: owner.contentView)?.placeholderString == "Branch name"
    }
    try captureDialog(owner, name: "worktree-new-branch")
    let control = segmented(owner.contentView!)!
    assert(control.segmentCount == 2 && control.selectedSegment == 0)
    let formWidth = owner.contentView!.bounds.width - 2 * 24
    assert(abs(control.bounds.width - formWidth) <= 4, "Branch picker should span the form")
    control.selectedSegment = 1
    control.sendAction(control.action, to: control.target)
    try wait("existing branch mode offers a local branch") {
      textField(in: owner.contentView)?.placeholderString == "Local branch"
    }
    let candidate = textField(in: owner.contentView)!
    owner.makeKeyAndOrderFront(nil)
    owner.makeFirstResponder(candidate)
    if let editor = candidate.currentEditor() {
      editor.insertText("feature/preview")
    }
    try wait("existing branch name entered") { candidate.stringValue == "feature/preview" }
    try captureDialog(owner, name: "worktree-existing-branch")
    print(
      "Worktree form passed: new branch and base revision switch to existing local branch selection."
    )
  }

  static func checkEditorTab(store: Store, model: FilePreview, file: URL) throws {
    // Hold the endpoint until the optimistic title has been checked. Start the
    // confirmation deadline after previous preview requests have left that queue.
    let gate = DispatchSemaphore(value: 0)
    var released = false
    defer { if !released { gate.signal() } }
    var endpointReady = false
    endpointQueue("").async {
      DispatchQueue.main.async { endpointReady = true }
      gate.wait()
    }
    let title = "Edit " + file.lastPathComponent
    store.editPreview(model)
    let placeholder = store.tab
    assert(Store.layoutPlaceholder(placeholder) && store.currentTab?.name == title)
    try wait("preview endpoint drains earlier requests", timeout: 10) { endpointReady }
    gate.signal()
    released = true
    try wait("editor creation reply", details: store.error) { store.pendingLayoutEdits.isEmpty }
    guard let tab = store.currentTab, tab.name == title,
      store.tabCreationOrigins[tab.id] == placeholder
    else {
      throw PreviewFailure(
        "Expected confirmed editor tab \(title), selected \(store.currentTab?.name ?? "none"). \(store.error)"
      )
    }
  }

  static func checkRichPreviews(store: Store, window: NSWindow, from: (String, String, [String]))
    throws
  {
    let pane = from.2[0]
    store.select(from.0, tab: from.1, pane: pane)
    let savedCapabilities = store.capabilitiesByEndpoint[""]
    defer { store.capabilitiesByEndpoint[""] = savedCapabilities }
    store.capabilitiesByEndpoint[""] = ["file_preview"]
    let directory = URL(fileURLWithPath: ProcessInfo.processInfo.environment["JAM_STATE_DIR"]!)
    let repo = directory.appendingPathComponent("preview-diff")
    try FileManager.default.createDirectory(at: repo, withIntermediateDirectories: true)
    func git(_ args: [String]) throws {
      let process = Process()
      process.executableURL = URL(fileURLWithPath: "/usr/bin/git")
      process.arguments =
        [
          "-C", repo.path, "-c", "user.name=Preview", "-c", "user.email=preview@example.invalid",
          "-c", "commit.gpgsign=false",
        ] + args
      try process.run()
      process.waitUntilExit()
      assert(process.terminationStatus == 0)
    }
    try git(["init", "-q"])
    let tracked = repo.appendingPathComponent("change.swift")
    let before = """
      import AppKit

      struct PreviewOptions {
          let name: String
          let enabled: Bool

          // unchanged context
          func rowHeight(for count: Int) -> Int {
              let value = 2
              return count + value
          }
      }

      """
    try before.write(to: tracked, atomically: true, encoding: .utf8)
    try git(["add", "--", tracked.lastPathComponent])
    try git(["commit", "-qm", "base"])
    try git(["branch", "feature/preview"])
    try checkWorktreeBranchForm(repo: repo)
    try before.replacingOccurrences(of: "2", with: "42").write(
      to: tracked, atomically: true, encoding: .utf8)
    store.capabilitiesByEndpoint[""] = ["file_preview", "file_preview_git"]
    store.preview(PreviewLocation(path: tracked.path), from: pane)
    let trackedModel = store.filePreviews[from.1]!
    try wait("changed Swift file becomes eligible for Git comparison") {
      trackedModel.gitChange != nil
    }
    trackedModel.openShowingChanges = true
    store.expandedPreview = trackedModel
    func comparisonWebView() -> WKWebView? {
      previewView(WKWebView.self, in: window.attachedSheet?.contentView)
    }
    let webNavigationTimeout: TimeInterval = 15
    try wait("WebKit loads the Git comparison document", timeout: webNavigationTimeout) {
      guard let web = comparisonWebView() else { return false }
      return web.url?.lastPathComponent == "diff.html" && !web.isLoading
    }
    try wait("split comparison hides the size menu") {
      previewView(NSPopUpButton.self, in: window.attachedSheet?.contentView) == nil
    }
    var checking = false
    var missingDiff = "waiting for comparison web view"
    try wait("side-by-side Git comparison", details: missingDiff) {
      if !checking, let view = comparisonWebView() {
        checking = true
        view.evaluateJavaScript(
          """
          (() => {
            const count = selector => document.querySelectorAll(selector).length;
            return Object.entries({
              editors: count('.cm-editor') === 2,
              syntax: count('.cm-merge-a .jam-token2,.cm-merge-b .jam-token2') >= 4,
              context: document.querySelector('.cm-merge-a .cm-content')?.textContent.includes('unchanged context'),
              change: document.querySelector('.cm-merge-b .cm-content')?.textContent.includes('42'),
              inline: count('.cm-changedText') > 0,
              readOnly: [...document.querySelectorAll('.cm-content')].every(e => !e.isContentEditable)
            }).filter(([, passed]) => !passed).map(([name]) => name).join(', ');
          })()
          """
        ) { result, error in
          missingDiff = result as? String ?? error?.localizedDescription ?? "no JavaScript result"
          checking = false
        }
      }
      return missingDiff.isEmpty
    }
    if let folder = ProcessInfo.processInfo.environment["JAM_MODAL_PREVIEWS"],
      let web = comparisonWebView()
    {
      var screenshot: NSImage?
      web.takeSnapshot(with: nil) { image, _ in screenshot = image }
      try wait("capture split comparison") { screenshot != nil }
      if let data = screenshot?.tiffRepresentation,
        let png = NSBitmapImageRep(data: data)?.representation(using: .png, properties: [:])
      {
        try png.write(to: URL(fileURLWithPath: folder).appendingPathComponent("git-comparison.png"))
      }
    }
    store.expandedPreview = nil
    try wait("Git comparison dismisses to the original file drawer") {
      window.attachedSheet == nil
        && previewView(NSTextView.self, in: window.contentView)?.string.contains("42") == true
    }
    store.closePreview()
    print(
      "Working tree comparison passed: full aligned, read-only Swift sources with syntax and intraline changes."
    )
    let reader = PreviewReader(pane: pane)
    try checkStreamingSource(store: store, window: window, pane: pane, directory: directory)
    let chunked = directory.appendingPathComponent("large.md")
    let firstLine = String(repeating: "a", count: PreviewReader.chunkSize + 17)
    let document = firstLine + "\n# Last heading"
    try document.write(to: chunked, atomically: true, encoding: .utf8)
    let location = PreviewLocation(path: chunked.path, line: 2)
    let info = try reader.inspect(chunked.path)
    guard case .text(let page) = try reader.load(location, file: info) else {
      fatalError("Missing Markdown source")
    }
    assert(page.text == document && page.anchor == firstLine.utf8.count + 1)
    assert(FilePreview(reader: reader, location: location).documentMode == .raw)
    for path in ["table.CSV", "table.tsv", "table.tab", "table.psv"] {
      let table = PreviewInfo(path: path, size: 5_000_000_000, version: "v")
      assert(table.canFormatDocument && table.isTable && !table.loadsWholeDocument)
    }
    for path in ["index.html", "page.HTM"] {
      let html = PreviewInfo(path: path, size: PreviewReader.documentLimit, version: "v")
      assert(html.canFormatDocument && html.documentName == "HTML")
      assert(!PreviewInfo(path: path, size: html.size + 1, version: "v").canFormatDocument)
    }
    assert(
      !PreviewInfo(path: "large.md", size: PreviewReader.documentLimit + 1, version: "v")
        .canFormatDocument)
    let file = directory.appendingPathComponent("example.MD")
    let image = Data(
      base64Encoded:
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGNYdeYdAASIAmUcjxktAAAAAElFTkSuQmCC"
    )!
    try image.write(to: directory.appendingPathComponent("pixel.png"))
    try
      #"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="6"><rect width="12" height="6"/></svg>"#
      .write(to: directory.appendingPathComponent("mark.svg"), atomically: true, encoding: .utf8)
    let source = """
      # Markdown fixture
      ![Pixel](pixel.png)
      [Movie](preview.mov)

      <p align="center"><img src="mark.svg" width="24" alt="Mark"></p>
      <h2 align="center">Section</h2>

      <sub>Use `code` here.</sub>

      | Left | Right |
      | --- | --- |
      | One | Two |

      <script>window.untrustedDocumentRan = true</script>

      ```mermaid
      flowchart LR
        A[Start] --> B[Finish]
      ```
      """
    try source.write(to: file, atomically: true, encoding: .utf8)
    // WebKit can defer lazy images in an off-screen window. Exercise the
    // same visible drawer a user sees when opening a Markdown document.
    let originalOrigin = window.frame.origin
    window.center()
    defer { window.setFrameOrigin(originalOrigin) }
    try checkServicePreview(store: store, window: window, pane: pane, directory: directory)
    try checkHTMLZoom(store: store, window: window, pane: pane, directory: directory)
    store.preview(PreviewLocation(path: file.path), from: pane)
    let model = store.filePreviews[from.1]!
    try wait("Markdown WebKit drawer appears") {
      previewView(WKWebView.self, in: window.contentView) != nil
    }
    let web = previewView(WKWebView.self, in: window.contentView)!
    try wait(
      "bundled Markdown document loads", timeout: webNavigationTimeout,
      details: model.error
        ?? "WebKit URL \(web.url?.absoluteString ?? "none"), loading \(web.isLoading)"
    ) {
      web.url == PreviewMarkdown.document && !web.isLoading
    }
    var pending = false
    var missing = "waiting for WebKit"
    try wait("formatted Markdown content", details: missing) {
      if !pending && !missing.isEmpty {
        pending = true
        web.evaluateJavaScript(
          """
          (() => {
            // WebKit versions differ on SVG intrinsic width after CSS scaling.
            const logo = document.querySelector('p[align="center"] .image-slot.ready img[alt="Mark"]');
            // WebKit pauses its animation clock when the test window is occluded.
            for (const transition of logo?.getAnimations() ?? []) {
              if (transition.transitionProperty === "opacity") transition.finish();
            }
            const bounds = logo?.getBoundingClientRect();
            return Object.entries({
              heading: document.querySelector("main h1")?.textContent === "Markdown fixture",
              png: document.querySelector("img")?.naturalWidth === 1,
              svgImage: logo?.complete && logo.naturalHeight > 0 && logo.naturalWidth === 2 * logo.naturalHeight,
              svgLayout: bounds?.width === 24 && bounds?.height === 12,
              svgVisible: logo && getComputedStyle(logo).opacity === "1",
              alignment: document.querySelector('h2[align="center"]')?.textContent === "Section",
              inlineCode: document.querySelector("sub code")?.textContent === "code",
              link: document.querySelector("main a")?.href.startsWith("jam-file://preview/"),
              table: !!document.querySelector("table td"),
              diagram: document.querySelector("figure svg")?.textContent.includes("Finish"),
              scriptBlocked: !window.untrustedDocumentRan
            }).filter(([, passed]) => !passed).map(([name]) => name).join(", ");
          })()
          """
        ) { result, error in
          missing = result as? String ?? error?.localizedDescription ?? "no JavaScript result"
          pending = false
        }
      }
      return missing.isEmpty
    }
    try MainActor.assumeIsolated {
      guard let finder = model.drawerFinder else { throw PreviewFailure("Missing preview finder") }
      let shortcut = NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: .command,
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
        context: nil, characters: "f", charactersIgnoringModifiers: "f", isARepeat: false,
        keyCode: 3)!
      assert(finder.shortcut(shortcut, flags: .command))
      try wait("preview Find opens") {
        textField(in: window.contentView)?.placeholderString == "Find in preview…"
      }
      for (query, expected) in [("Markdown fixture", "1/1"), ("absent phrase", "No match")] {
        finder.query = query
        try wait("WebKit Find returns \(expected)", details: finder.status) {
          finder.status == expected
        }
      }
      assert(finder.shortcut(shortcut, flags: .command))
      assert(!finder.open && finder.query.isEmpty && finder.status.isEmpty)
    }
    try wait("formatted Markdown hides the size menu") {
      previewView(NSPopUpButton.self, in: window.contentView) == nil
    }
    model.documentMode = .raw
    try wait("Markdown source defaults to 15 px") {
      previewView(SourceTextView.self, in: window.contentView)?.font?.pointSize == 15
        && previewView(NSPopUpButton.self, in: window.contentView)?.title == "15 px"
    }
    try choosePreviewSize("18 px", in: window)
    try wait("Markdown drawer resizes") {
      previewView(SourceTextView.self, in: window.contentView)?.font?.pointSize == 18
    }
    store.expandedPreview = model
    try wait("expanded Markdown keeps the selected raw view") {
      previewView(NSTextView.self, in: window.attachedSheet?.contentView)?.string == source
    }
    try wait("expanded Markdown inherits drawer size") {
      previewView(SourceTextView.self, in: window.attachedSheet?.contentView)?.font?.pointSize == 18
    }
    try choosePreviewSize("14 px", in: window.attachedSheet)
    try wait("expanded size is independent") {
      previewView(SourceTextView.self, in: window.attachedSheet?.contentView)?.font?.pointSize == 14
    }
    guard let picker = previewView(NSSegmentedControl.self, in: window.attachedSheet?.contentView)
    else {
      throw PreviewFailure("Expanded Markdown picker missing")
    }
    picker.selectedSegment = 1
    picker.sendAction(picker.action, to: picker.target)
    try wait("expanded formatted mode leaves the drawer in raw mode") {
      previewView(WKWebView.self, in: window.attachedSheet?.contentView) != nil
        && previewView(NSPopUpButton.self, in: window.attachedSheet?.contentView) == nil
        && model.documentMode == .raw
    }
    store.expandedPreview = nil
    try wait("return to the raw Markdown drawer") {
      window.attachedSheet == nil
        && previewView(NSTextView.self, in: window.contentView)?.string == source
        && previewView(SourceTextView.self, in: window.contentView)?.font?.pointSize == 18
    }
    try checkEditorTab(store: store, model: model, file: file)
    store.select(from.0, tab: from.1, pane: pane)
    store.closePreview()

    let fixtures = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .deletingLastPathComponent()
      .appendingPathComponent("Fixtures")
    for ext in ["mp4", "mov"] {
      store.preview(
        PreviewLocation(path: fixtures.appendingPathComponent("preview." + ext).path), from: pane)
      let model = store.filePreviews[from.1]!
      try wait("movie container opens") {
        if case .movie = model.content { return true }
        return false
      }
      guard case .movie(let movie) = model.content else { fatalError("Missing movie") }
      let player = movie.player
      try wait("AVFoundation loads " + ext) { player.currentItem?.status != .unknown }
      assert(player.currentItem?.status == .readyToPlay, movie.error ?? "Movie is not ready")
      guard let controls = previewView(AVPlayerView.self, in: window.contentView) else {
        throw PreviewFailure("Movie controls missing")
      }
      func checkSpeeds(_ controls: AVPlayerView) throws {
        assert(
          controls.controlsStyle == .inline && controls.speeds.map(\.rate) == [0.25, 0.5, 1, 2])
        for speed in controls.speeds {
          controls.selectSpeed(speed)
          assert(player.defaultRate == speed.rate && player.rate == 0)
        }
        controls.selectSpeed(controls.speeds[1])
        player.play()
        try wait("movie plays at half speed") { player.rate == 0.5 }
        player.pause()
        assert(player.rate == 0)
      }
      func seek(to seconds: Double) throws {
        var sought = false
        player.seek(
          to: CMTime(seconds: seconds, preferredTimescale: 600), toleranceBefore: .zero,
          toleranceAfter: .zero
        ) { succeeded in sought = succeeded }
        try wait("seeking succeeds") { sought && abs(player.currentTime().seconds - seconds) < 0.1 }
      }
      try checkSpeeds(controls)
      try seek(to: 0.8)
      store.expandedPreview = model
      try wait("expanded player retains the same item and playback position") {
        previewView(AVPlayerView.self, in: window.attachedSheet?.contentView)?.player === player
      }
      assert(abs(player.currentTime().seconds - 0.8) < 0.1)
      player.play()
      try wait("expanded movie plays past seek at the chosen speed") {
        player.rate == 0.5 && player.currentTime().seconds > 1.0
      }
      player.pause()
      assert(player.rate == 0)
      try checkSpeeds(previewView(AVPlayerView.self, in: window.attachedSheet?.contentView)!)
      try seek(to: 0.3)
      store.expandedPreview = nil
      try wait("player returns to drawer") {
        window.attachedSheet == nil
          && previewView(AVPlayerView.self, in: window.contentView)?.player === player
      }
      store.closePreview()
    }
    store.preview(
      PreviewLocation(path: fixtures.appendingPathComponent("preview.webm").path), from: pane)
    let webM = store.filePreviews[from.1]!
    try wait("WebM attaches to the pane") {
      webM.streamView != nil
        && previewView(WKWebView.self, in: window.contentView) === webM.streamView
    }
    guard let video = webM.streamView else { throw PreviewFailure("Missing WebM player") }
    func checkVideo(_ label: String, _ script: String) throws {
      var pending = false
      var done = false
      try wait(label, timeout: webNavigationTimeout) {
        if !pending && !done {
          pending = true
          video.evaluateJavaScript(script) { result, _ in
            done = result as? Bool == true
            pending = false
          }
        }
        return done
      }
    }
    try checkVideo("WebM decodes the fixture", "video.videoWidth === 128 && video.readyState >= 2")
    try checkVideo("WebM seeks", "video.muted = true; video.currentTime = 0.6; video.play(); true")
    try checkVideo("WebM plays past the seek", "video.currentTime > 0.7 && (video.pause(), true)")
    store.expandedPreview = webM
    try wait("WebM keeps its player when expanded") {
      previewView(WKWebView.self, in: window.attachedSheet?.contentView) === video
    }
    try checkVideo("WebM keeps the playhead", "video.currentTime > 0.7")
    store.expandedPreview = nil
    try wait("WebM returns to the pane") {
      window.attachedSheet == nil && previewView(WKWebView.self, in: window.contentView) === video
    }
    store.closePreview()
    print("WebM decoded, played, sought and retained its position across expansion.")
    print(
      "Markdown rendered a heading, table and Mermaid diagram offline; raw mode survived expansion. MP4 and MOV played and sought over the file preview RPC."
    )
  }
}
